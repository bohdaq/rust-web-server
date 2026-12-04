use super::*;
use crate::admin::access::Role;

fn grants() -> Grants {
    Grants(vec![Grant::global(Role::Viewer), Grant::parse("operator@shop.example.com|www.shop.example.com", "t").unwrap()])
}

#[test]
fn a_session_round_trips_until_it_expires() {
    let sessions = Sessions::new(Some("0123456789abcdef0123456789abcdef")).unwrap();
    let value = sessions.issue("ann", &grants(), 1000);
    let session = sessions.verify(&value, 999).unwrap();
    assert_eq!((session.user.as_str(), session.expires), ("ann", 1000));
    assert_eq!(session.grants, grants());
    assert_eq!(sessions.verify(&value, 1000), None, "expired");
}

#[test]
fn a_changed_or_foreign_cookie_is_refused() {
    let sessions = Sessions::new(Some("0123456789abcdef0123456789abcdef")).unwrap();
    let value = sessions.issue("ann", &grants(), 1000);
    let (payload, mac) = value.split_once('.').unwrap();
    // Another user, signed with the old MAC.
    let forged = format!("{}.{mac}", hex(String::from_utf8(unhex(payload).unwrap()).unwrap().replace("ann", "bob").as_bytes()));
    assert_eq!(sessions.verify(&forged, 1), None);
    // An admin grant added.
    let escalated = format!("{}.{mac}", hex(format!("1\n1000\nann\nadmin").as_bytes()));
    assert_eq!(sessions.verify(&escalated, 1), None);
    // Another key.
    let other = Sessions::new(None).unwrap();
    assert_eq!(other.verify(&value, 1), None);
    for junk in ["", ".", "zz.zz", "abc", &format!("{payload}.")] {
        assert_eq!(sessions.verify(junk, 1), None, "{junk:?}");
    }
}

#[test]
fn a_short_secret_is_refused() {
    assert!(Sessions::new(Some("short")).is_err());
    assert!(Sessions::new(Some("   ")).is_ok(), "blank means: a random key");
}

#[test]
fn the_cookie_is_read_from_the_request() {
    let sessions = Sessions::new(None).unwrap();
    let value = sessions.issue("ann", &grants(), u64::MAX);
    let raw = format!("GET /admin HTTP/1.1\r\nHost: x\r\nCookie: theme=dark; {COOKIE}={value}; x=y\r\n\r\n");
    let request = Request::parse(raw.as_bytes()).unwrap();
    assert_eq!(sessions.from_request(&request, 1).unwrap().user, "ann");
    let bare = Request::parse(b"GET /admin HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    assert_eq!(sessions.from_request(&bare, 1), None);
    assert!(set_cookie(&value).contains("HttpOnly; SameSite=Strict"));
    assert!(clear_cookie().contains("Max-Age=0"));
}

#[test]
fn failed_sign_ins_are_throttled_per_user_and_per_address() {
    let throttle = Throttle::default();
    for _ in 0..MAX_FAILURES_PER_USER {
        assert!(throttle.allowed("Ann", "10.0.0.1", 100));
        throttle.failed("Ann", "10.0.0.1", 100);
    }
    assert!(!throttle.allowed("ann", "10.0.0.2", 101), "per user, whatever the case or address");
    assert!(throttle.allowed("bob", "10.0.0.1", 101));
    assert!(throttle.allowed("ann", "10.0.0.1", 100 + FAILURE_WINDOW_SECS), "the window passes");
    throttle.succeeded("ann");
    assert!(throttle.allowed("ann", "10.0.0.1", 101));
    for i in 0..MAX_FAILURES_PER_ADDRESS {
        throttle.failed(&format!("user{i}"), "10.0.0.9", 200);
    }
    assert!(!throttle.allowed("someone-new", "10.0.0.9", 201), "per address");
}

#[test]
fn random_bytes_differ() {
    assert_eq!(random_bytes(40).len(), 40);
    assert_ne!(random_bytes(16), random_bytes(16));
}
