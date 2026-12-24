//! Import explicit user-selected Chrome/Firefox password CSV exports in memory.
//! No filesystem APIs, network APIs, logging, or live browser-profile reads.
use crate::vault::{Item, Vault, VaultError};
use serde::Serialize;
use zeroize::Zeroize;

pub const MAX_CSV: usize = 256 * 1024;
const MAX_ROWS: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsvError {
    Format,
    TooLarge,
    TooMany,
    Capacity,
    Backend(VaultError),
}
impl CsvError {
    pub fn message(self) -> &'static str {
        match self{
            Self::Format=>"Неподдерживаемый CSV. Нужны столбцы url, username, password; файл должен быть UTF-8.",
            Self::TooLarge=>"CSV превышает лимит 256 КиБ.",
            Self::TooMany=>"CSV содержит более 512 строк; импорт не начат.",
            Self::Capacity=>"В хранилище недостаточно места (до 128 записей на профиль). Ничего не сохранено.",
            Self::Backend(error)=>error.message(),
        }
    }
}

// Intentionally no Debug/Serialize for imported plaintext.
struct Candidate {
    origin: String,
    username: String,
    password: String,
}
impl Drop for Candidate {
    fn drop(&mut self) {
        self.origin.zeroize();
        self.username.zeroize();
        self.password.zeroize();
    }
}
pub struct Plan {
    additions: Vec<Candidate>,
    duplicates: usize,
    skipped: usize,
}
#[derive(Serialize)]
pub struct Preview {
    pub additions: usize,
    pub duplicates: usize,
    pub skipped: usize,
}
#[derive(Serialize)]
pub struct ResultSummary {
    imported: usize,
    duplicates: usize,
    skipped: usize,
    unconfirmed: usize,
    not_attempted: usize,
    error: Option<&'static str>,
}

impl Plan {
    pub fn preview(&self) -> Preview {
        Preview {
            additions: self.additions.len(),
            duplicates: self.duplicates,
            skipped: self.skipped,
        }
    }
    pub fn apply(self, vault: &mut Vault) -> ResultSummary {
        let mut result = ResultSummary {
            imported: 0,
            duplicates: self.duplicates,
            skipped: self.skipped,
            unconfirmed: 0,
            not_attempted: 0,
            error: None,
        };
        let count = self.additions.len();
        let existing = match vault.list() {
            Ok(items) => items,
            Err(error) => {
                result.not_attempted = count;
                result.error = Some(error.message());
                return result;
            }
        };
        let count_new = self
            .additions
            .iter()
            .filter(|row| !is_duplicate(row, &existing))
            .count();
        if count_new > vault.remaining() {
            result.not_attempted = count;
            result.error = Some(CsvError::Capacity.message());
            return result;
        }
        // OS credential writes are not a cross-record transaction. Stop on
        // the first unconfirmed write; show exactly what was / wasn't tried.
        for (index, row) in self.additions.into_iter().enumerate() {
            if is_duplicate(&row, &existing) {
                result.duplicates += 1;
                continue;
            }
            match vault.add(&row.origin, &row.username, &row.password) {
                Ok(_) => result.imported += 1,
                Err(error) => {
                    result.unconfirmed = 1;
                    result.not_attempted = count - index - 1;
                    result.error = Some(error.message());
                    break;
                }
            }
        }
        result
    }
}
fn is_duplicate(row: &Candidate, existing: &[Item]) -> bool {
    existing.iter().any(|entry| {
        entry.available && entry.origin == row.origin && entry.username == row.username
    })
}

pub fn prepare(csv_text: &str, vault: &Vault) -> Result<Plan, CsvError> {
    // Check bounds before accessing the OS store.
    if csv_text.len() > MAX_CSV {
        return Err(CsvError::TooLarge);
    }
    let existing = vault.list().map_err(CsvError::Backend)?;
    parse(
        csv_text,
        &existing,
        vault.remaining(),
        |url, user, password| vault.validate_candidate(url, user, password),
    )
}

fn parse(
    csv_text: &str,
    existing: &[Item],
    remaining: usize,
    validate: impl Fn(&str, &str, &str) -> Result<String, VaultError>,
) -> Result<Plan, CsvError> {
    if csv_text.len() > MAX_CSV {
        return Err(CsvError::TooLarge);
    }
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .trim(csv::Trim::Headers)
        .from_reader(csv_text.as_bytes());
    let headers = reader.headers().map_err(|_| CsvError::Format)?;
    if headers.len() > 32 {
        return Err(CsvError::Format);
    }
    fn column(headers: &csv::StringRecord, key: &str) -> Result<usize, CsvError> {
        let mut found = headers.iter().enumerate().filter(|(_, name)| {
            name.trim_start_matches('\u{feff}')
                .eq_ignore_ascii_case(key)
        });
        let index = found.next().ok_or(CsvError::Format)?.0;
        if found.next().is_some() {
            return Err(CsvError::Format);
        }
        Ok(index)
    }
    let url = column(headers, "url")?;
    let username = column(headers, "username")?;
    let password = column(headers, "password")?;
    let mut plan = Plan {
        additions: Vec::new(),
        duplicates: 0,
        skipped: 0,
    };
    for (index, result) in reader.records().enumerate() {
        if index >= MAX_ROWS {
            return Err(CsvError::TooMany);
        }
        let row = result.map_err(|_| CsvError::Format)?;
        let url = row.get(url).ok_or(CsvError::Format)?;
        let username = row.get(username).ok_or(CsvError::Format)?;
        let password = row.get(password).ok_or(CsvError::Format)?;
        let origin = match validate(url, username, password) {
            Ok(origin) => origin,
            Err(VaultError::Invalid) => {
                plan.skipped += 1;
                continue;
            }
            Err(error) => return Err(CsvError::Backend(error)),
        };
        let candidate = Candidate {
            origin,
            username: username.into(),
            password: password.into(),
        };
        if is_duplicate(&candidate, existing)
            || plan
                .additions
                .iter()
                .any(|old| old.origin == candidate.origin && old.username == candidate.username)
        {
            plan.duplicates += 1;
            continue;
        }
        plan.additions.push(candidate);
    }
    if plan.additions.len() > remaining {
        return Err(CsvError::Capacity);
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn valid(url: &str, user: &str, password: &str) -> Result<String, VaultError> {
        if user.len() > 512 || password.is_empty() || password.len() > 1024 {
            return Err(VaultError::Invalid);
        }
        crate::vault::normalize_origin(url)
    }
    #[test]
    fn chrome_and_firefox_csv_synthetic_quotes_duplicates_and_invalid() {
        let chrome="name,url,username,password,note\r\nOne,https://fixture.invalid/path,user,\"quoted,fixture\",ignored\r\nTwo,https://fixture.invalid/other,user,duplicate,ignored\r\nThree,https://fixture.invalid,second,\"  exact  \",ignored\r\nBad,file:///tmp/file,user,synthetic,ignored\r\n";
        let result = parse(chrome, &[], 128, valid).unwrap();
        assert_eq!(result.preview().additions, 2);
        assert_eq!(result.preview().duplicates, 1);
        assert_eq!(result.preview().skipped, 1);
        assert!(result.additions[0].password == "quoted,fixture");
        assert!(result.additions[1].password == "  exact  ");
        let ff="\u{feff}\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\"\r\n\"https://other.invalid\",\"fixture-user\",\"line1\nline2\",,,synthetic,0\r\n";
        let p = parse(ff, &[], 128, valid).unwrap();
        assert_eq!(p.preview().additions, 1);
        assert!(p.additions[0].password == "line1\nline2");
        assert_eq!(parse(chrome, &[], 1, valid).err(), Some(CsvError::Capacity));
    }
    #[test]
    fn malformed_csv_and_size_fail_before_any_write() {
        let invalid = [
            "url,username\nhttps://fixture.invalid,user",
            "url,username,password,password\nhttps://fixture.invalid,user,one,two",
            "url,username,password\nhttps://fixture.invalid,user",
        ];
        for file in invalid {
            assert_eq!(parse(file, &[], 128, valid).err(), Some(CsvError::Format));
        }
        assert_eq!(
            parse(&"x".repeat(MAX_CSV + 1), &[], 128, valid).err(),
            Some(CsvError::TooLarge)
        );
        let many = format!(
            "url,username,password\n{}",
            "https://fixture.invalid,user,synthetic\n".repeat(MAX_ROWS + 1)
        );
        assert_eq!(parse(&many, &[], 128, valid).err(), Some(CsvError::TooMany));
    }
}
