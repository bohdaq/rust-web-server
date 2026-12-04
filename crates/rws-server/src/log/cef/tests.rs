use std::net::SocketAddr;
use crate::core::New;
use crate::header::Header;
use crate::http::VERSION;
use crate::mime_type::MimeType;
use crate::range::Range;
use crate::request::Request;
use crate::response::{Response, STATUS_CODE_REASON_PHRASE};
use crate::server_config::log_privacy::{AnonymizeIp, LogPrivacy};
use super::{push_extension_value, push_header_field, severity, write};

fn request(uri: &str, headers: Vec<Header>) -> Request {
    Request { method: "GET".to_string(), request_uri: uri.to_string(), http_version: VERSION.http_1_1.to_string(), headers, body: Default::default() }
}

fn response(status: &crate::response::StatusCodeReasonPhrase, body: &[u8]) -> Response {
    let mut r = Response::new();
    r.status_code = *status.status_code;
    r.reason_phrase = status.reason_phrase.to_string();
    r.content_range_list = vec![Range::get_content_range(body.to_vec(), MimeType::TEXT_PLAIN.to_string())];
    r
}

fn line(request: &Request, response: &Response, peer: &str, privacy: &LogPrivacy) -> String {
    let mut out = Vec::new();
    write(&mut out, request, response, &peer.parse::<SocketAddr>().unwrap(), privacy, 1764849600123);
    String::from_utf8(out).unwrap()
}

#[test]
fn a_request_is_one_cef_line_with_dictionary_keys() {
    let request = request("/missing", vec![
        Header::new("Host", "example.com".to_string()),
        Header::new("User-Agent", "curl/8.5.0".to_string()),
        Header::new("Authorization", "Bearer secret".to_string()),
    ]);
    let got = line(&request, &response(STATUS_CODE_REASON_PHRASE.n404_not_found, b"not found"), "203.0.113.9:4000", &LogPrivacy::default());
    assert_eq!(
        format!(
            "CEF:0|rws|rws|{}|404|Not Found|5|rt=1764849600123 src=203.0.113.9 requestMethod=GET request=/missing app=HTTP/1.1 outcome=404 out=9 dhost=example.com requestClientApplication=curl/8.5.0",
            env!("CARGO_PKG_VERSION")
        ),
        got
    );
    assert!(!got.contains("secret"), "Authorization is never logged: {got}");
}

#[test]
fn severity_follows_the_status_class() {
    assert_eq!((3, 3, 5, 5, 7), (severity(200), severity(304), severity(401), severity(404), severity(503)));
}

#[test]
fn prefix_fields_and_extension_values_are_escaped() {
    let mut out = Vec::new();
    push_header_field(&mut out, "a|b\\c\nd");
    assert_eq!(r"a\|b\\c d", String::from_utf8(out).unwrap());
    let mut out = Vec::new();
    push_extension_value(&mut out, "a=b\\c\nd\re|f");
    assert_eq!(r"a\=b\\c\nd\re|f", String::from_utf8(out).unwrap());
    // A request target can't smuggle a second key or line in.
    let got = line(&request("/p?x=1 src=10.0.0.1", vec![]), &response(STATUS_CODE_REASON_PHRASE.n200_ok, b""), "198.51.100.1:1", &LogPrivacy::default());
    assert!(got.contains(r"request=/p?x\=1 src\=10.0.0.1 app="), "{got}");
    assert_eq!(1, got.matches(" src=").count(), "{got}");
}

#[test]
fn privacy_settings_apply() {
    let request = request("/login?user=ann&token=t0k", vec![
        Header::new("Referer", "https://example.com/?api_key=k".to_string()),
        Header::new("User-Agent", "curl/8".to_string()),
    ]);
    let ok = response(STATUS_CODE_REASON_PHRASE.n200_ok, b"hi");
    let truncate = LogPrivacy { anonymize_ip: AnonymizeIp::Truncate, redact_query: vec!["token".into(), "api_key".into()], redact_headers: vec!["user-agent".into()], ..LogPrivacy::default() };
    let got = line(&request, &ok, "203.0.113.77:1", &truncate);
    assert!(got.contains(" src=203.0.113.0 "), "{got}");
    assert!(got.contains(r" request=/login?user\=ann&token\=REDACTED "), "{got}");
    assert!(got.contains(" requestClientApplication=REDACTED"), "{got}");
    assert!(got.ends_with(r" requestContext=https://example.com/?api_key\=REDACTED"), "{got}");
    // A hashed address isn't an IP, so it doesn't go in src.
    let hash = LogPrivacy { anonymize_ip: AnonymizeIp::Hash, ip_hash_key: b"key".as_slice().into(), ..LogPrivacy::default() };
    let got = line(&request, &ok, "203.0.113.77:1", &hash);
    assert!(!got.contains(" src="), "{got}");
    assert!(got.contains(&format!(" cs1Label=clientIpHash cs1={} ", hash.ip_string("203.0.113.77".parse().unwrap()))), "{got}");
}

#[test]
fn a_status_without_a_reason_phrase_is_named_by_its_code() {
    let mut r = response(STATUS_CODE_REASON_PHRASE.n200_ok, b"");
    r.status_code = 599;
    r.reason_phrase = String::new();
    let got = line(&request("/", vec![]), &r, "[2001:db8::1]:1", &LogPrivacy::default());
    assert!(got.contains("|599|HTTP 599|7|"), "{got}");
    assert!(got.contains(" src=2001:db8::1 "), "{got}");
}
