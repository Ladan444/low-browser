//! Generate uniformly sampled ASCII passwords using the OS CSPRNG.
//! The caller owns a zeroizing buffer; no settings, storage, logs or network.
use serde::Deserialize;
use zeroize::Zeroizing;

const MIN: usize = 12;
const MAX: usize = 128;
const MAX_ATTEMPTS: usize = 256;
const MAX_DRAWS: usize = 512;
const SETS: [&[u8]; 4] = [
    b"abcdefghijklmnopqrstuvwxyz",
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZ",
    b"0123456789",
    b"!#$%&()*+,-./:;<=>?@[]^_{|}~",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub length: usize,
    pub lower: bool,
    pub upper: bool,
    pub digits: bool,
    pub symbols: bool,
}

impl Options {
    fn enabled(&self) -> [bool; 4] {
        [self.lower, self.upper, self.digits, self.symbols]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidOptions,
    RandomUnavailable,
}

impl Error {
    pub fn message(self) -> &'static str {
        match self {
            Self::InvalidOptions => "Выберите хотя бы один набор и длину от 12 до 128.",
            Self::RandomUnavailable => "Не удалось получить безопасную случайность.",
        }
    }
}

// Rejection sampling: the accepted interval contains exactly floor(256/n)
// copies of every residue. Fail closed even if the RNG repeatedly rejects.
fn sample(n: usize, rng: &mut impl FnMut(&mut [u8]) -> Result<(), ()>) -> Result<usize, Error> {
    let limit = 256 / n * n;
    let mut draw = Zeroizing::new([0u8; 1]);
    for _ in 0..MAX_DRAWS {
        rng(&mut *draw).map_err(|_| Error::RandomUnavailable)?;
        let value = usize::from(draw[0]);
        if value < limit {
            return Ok(value % n);
        }
    }
    Err(Error::RandomUnavailable)
}

fn generate_with(
    opt: &Options,
    mut rng: impl FnMut(&mut [u8]) -> Result<(), ()>,
) -> Result<Zeroizing<String>, Error> {
    let enabled = opt.enabled();
    if !(MIN..=MAX).contains(&opt.length) || !enabled.iter().any(|&v| v) {
        return Err(Error::InvalidOptions);
    }
    let alphabet: Vec<(u8, usize)> = SETS
        .iter()
        .enumerate()
        .filter(|(index, _)| enabled[*index])
        .flat_map(|(index, set)| set.iter().map(move |&b| (b, index)))
        .collect();
    // Reject complete draws missing an enabled set. Uniformly sampling from
    // the whole alphabet and conditioning on this requirement is uniform
    // over the valid passwords, unlike forcing a character into each set.
    for _ in 0..MAX_ATTEMPTS {
        let mut password = Zeroizing::new(String::with_capacity(opt.length));
        let mut seen = [false; 4];
        for _ in 0..opt.length {
            let (byte, set) = alphabet[sample(alphabet.len(), &mut rng)?];
            password.push(char::from(byte));
            seen[set] = true;
        }
        if enabled
            .iter()
            .zip(seen)
            .all(|(&required, present)| !required || present)
        {
            return Ok(password);
        }
    }
    Err(Error::RandomUnavailable)
}

pub fn generate(opt: &Options) -> Result<Zeroizing<String>, Error> {
    generate_with(opt, |bytes| getrandom::fill(bytes).map_err(|_| ()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(length: usize, mask: u8) -> Options {
        Options {
            length,
            lower: mask & 1 != 0,
            upper: mask & 2 != 0,
            digits: mask & 4 != 0,
            symbols: mask & 8 != 0,
        }
    }

    #[test]
    fn boundaries_and_every_enabled_set() {
        for mask in 1..16 {
            for length in [12, 20, 128] {
                let password = generate(&settings(length, mask)).expect("OS RNG");
                assert!(password.len() == length);
                for (i, set) in SETS.iter().enumerate() {
                    let allowed = mask & (1 << i) != 0;
                    assert!(password.bytes().any(|b| set.contains(&b)) == allowed);
                }
                assert!(password.bytes().all(|b| SETS
                    .iter()
                    .enumerate()
                    .any(|(i, set)| mask & (1 << i) != 0 && set.contains(&b))));
            }
        }
        for length in [0, 11, 129, usize::MAX] {
            assert!(matches!(
                generate(&settings(length, 15)),
                Err(Error::InvalidOptions)
            ));
        }
        assert!(matches!(
            generate(&settings(20, 0)),
            Err(Error::InvalidOptions)
        ));
    }

    #[test]
    fn rejects_biased_tail_and_rng_failures() {
        let mut draws = [255, 250, 249].into_iter();
        assert_eq!(
            sample(10, &mut |out| {
                out[0] = draws.next().ok_or(())?;
                Ok(())
            }),
            Ok(9)
        );
        assert!(matches!(
            generate_with(&settings(20, 15), |_| Err(())),
            Err(Error::RandomUnavailable)
        ));
        assert_eq!(
            sample(10, &mut |out| {
                out[0] = 255;
                Ok(())
            }),
            Err(Error::RandomUnavailable)
        );
        assert!(matches!(
            generate_with(&settings(20, 15), |out| {
                out[0] = 0;
                Ok(())
            }),
            Err(Error::RandomUnavailable)
        ));
    }

    #[test]
    fn request_options_are_strict() {
        assert!(serde_json::from_str::<Options>(
            r#"{"length":20,"lower":true,"upper":true,"digits":true,"symbols":true}"#
        )
        .is_ok());
        for malformed in [
            r#"{"length":20,"lower":true,"upper":true,"digits":true}"#,
            r#"{"length":20,"lower":true,"upper":true,"digits":true,"symbols":true,"extra":false}"#,
            r#"{"length":-1,"lower":true,"upper":true,"digits":true,"symbols":true}"#,
            r#"{"length":20.5,"lower":true,"upper":true,"digits":true,"symbols":true}"#,
            r#"{"length":20,"lower":"true","upper":true,"digits":true,"symbols":true}"#,
        ] {
            assert!(serde_json::from_str::<Options>(malformed).is_err());
        }
    }
}
