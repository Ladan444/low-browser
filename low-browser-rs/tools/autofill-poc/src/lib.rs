//! Test-only state machine. This crate is not linked into LOW Browser and
//! has no vault, password, ordinary IPC, runtime settings or release entrypoint.
#![cfg(test)]
use std::time::{Duration, Instant};
use url::Url;

fn exact_https_origin(raw: &str) -> Option<String> {
    if raw.len() > 2048 || raw.chars().any(|c| c.is_control()) {
        return None;
    }
    let u = Url::parse(raw).ok()?;
    // Refuse ambiguous empty or nonempty userinfo, not merely nonempty username.
    let authority = raw.split_once("://")?.1.split(['/', '?', '#']).next()?;
    let host = u.host_str()?;
    if u.scheme() != "https"
        || authority.contains('@')
        || !u.username().is_empty()
        || u.password().is_some()
        || host.starts_with("low.")
        || host.ends_with(".")
    {
        return None;
    }
    Some(u.origin().ascii_serialization())
}

#[derive(Clone, Debug)]
struct BoundDocument<'a> {
    profile: &'a str,
    temporary: bool,
    instance: u64,
    document: u64,
    full_url: &'a str,
    active: bool,
    loading: bool,
    valid_tls: bool,
    top_frame: bool,
    proven_isolated_world: bool,
}
impl BoundDocument<'_> {
    fn eligible(&self) -> bool {
        !self.temporary
            && !self.loading
            && !self.profile.is_empty()
            && self.active
            && self.valid_tls
            && self.top_frame
            && self.proven_isolated_world
            && exact_https_origin(self.full_url).is_some()
    }
}

// These values must come from the trusted host/native engine, NOT page IPC.
struct MarkerAttempt {
    profile: String,
    instance: u64,
    document: u64,
    full_url: String,
    origin: String,
    token: [u8; 16],
    expires: Instant,
}
impl MarkerAttempt {
    fn prepare(doc: &BoundDocument<'_>, explicit_chrome_gesture: bool) -> Option<Self> {
        if !doc.eligible() || !explicit_chrome_gesture {
            return None;
        }
        let mut token = [0; 16];
        getrandom::fill(&mut token).ok()?;
        Some(Self {
            profile: doc.profile.to_owned(),
            instance: doc.instance,
            document: doc.document,
            full_url: doc.full_url.to_owned(),
            origin: exact_https_origin(doc.full_url)?,
            token,
            expires: Instant::now() + Duration::from_secs(15),
        })
    }

    // One-shot attempt is consumed even on a wrong token, mismatch, cancellation,
    // or expiry. Host must drop it on navigation/tab/profile events and never
    // recreate it without another explicit chrome user action.
    fn consume(
        self,
        current: &BoundDocument<'_>,
        token: [u8; 16],
        selected_saved_origin: &str,
        confirmed_chrome_gesture: bool,
        now: Instant,
    ) -> bool {
        confirmed_chrome_gesture
            && now < self.expires
            && token == self.token
            && current.eligible()
            && current.profile == self.profile
            && current.instance == self.instance
            && current.document == self.document
            && current.full_url == self.full_url
            && exact_https_origin(current.full_url).as_deref() == Some(&self.origin)
            && exact_https_origin(selected_saved_origin).as_deref() == Some(&self.origin)
    }
}

fn document() -> BoundDocument<'static> {
    BoundDocument {
        profile: "synthetic-a",
        temporary: false,
        instance: 1,
        document: 2,
        full_url: "https://example.test:444/login",
        active: true,
        loading: false,
        valid_tls: true,
        top_frame: true,
        proven_isolated_world: true,
    }
}

#[test]
fn exact_scheme_host_port() {
    assert_eq!(
        exact_https_origin("https://example.test:443/login").as_deref(),
        Some("https://example.test")
    );
    for bad in [
        "http://example.test",
        "https://@example.test",
        "https://a@example.test",
        "https://low.settings",
        "https://example.test.",
        "file:///tmp/fixture",
        "data:text/html,test",
        "https://example.test/\n",
    ] {
        assert_eq!(exact_https_origin(bad), None, "{bad:?}");
    }
}

#[test]
fn exact_matching_explicit_one_shot() {
    let d = document();
    assert!(MarkerAttempt::prepare(&d, false).is_none());
    let a = MarkerAttempt::prepare(&d, true).unwrap();
    let token = a.token;
    assert!(a.consume(
        &d,
        token,
        "https://example.test:444/elsewhere",
        true,
        Instant::now()
    ));
    for selected in [
        "http://example.test:444",
        "https://example.test",
        "https://other.example.test:444",
        "https://evil.test:444",
        "https://user@example.test:444",
    ] {
        let a = MarkerAttempt::prepare(&d, true).unwrap();
        let token = a.token;
        assert!(!a.consume(&d, token, selected, true, Instant::now()));
    }
}

#[test]
fn race_and_eligibility_fail_closed() {
    let d = document();
    for changed in [
        BoundDocument {
            profile: "synthetic-b",
            ..d.clone()
        },
        BoundDocument {
            temporary: true,
            ..d.clone()
        },
        BoundDocument {
            instance: 3,
            ..d.clone()
        },
        BoundDocument {
            document: 4,
            ..d.clone()
        },
        BoundDocument {
            full_url: "https://example.test:444/another",
            ..d.clone()
        },
        BoundDocument {
            active: false,
            ..d.clone()
        },
        BoundDocument {
            loading: true,
            ..d.clone()
        },
        BoundDocument {
            valid_tls: false,
            ..d.clone()
        },
        BoundDocument {
            top_frame: false,
            ..d.clone()
        },
        BoundDocument {
            proven_isolated_world: false,
            ..d.clone()
        },
    ] {
        let a = MarkerAttempt::prepare(&d, true).unwrap();
        let token = a.token;
        assert!(!a.consume(&changed, token, d.full_url, true, Instant::now()));
    }
    let a = MarkerAttempt::prepare(&d, true).unwrap();
    let token = a.token;
    assert!(!a.consume(&d, token, d.full_url, false, Instant::now()));
    let a = MarkerAttempt::prepare(&d, true).unwrap();
    let token = a.token;
    let expiry = a.expires;
    assert!(!a.consume(&d, token, d.full_url, true, expiry));
    let a = MarkerAttempt::prepare(&d, true).unwrap();
    let mut token = a.token;
    token[0] ^= 0xff;
    assert!(!a.consume(&d, token, d.full_url, true, Instant::now()));
}
