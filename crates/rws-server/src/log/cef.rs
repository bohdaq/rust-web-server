//! The access log in ArcSight Common Event Format (`RWS_CONFIG_LOG_FORMAT=cef`,
//! since 18.41.0, #102): one line per request that SIEMs (ArcSight, Splunk,
//! QRadar, Sentinel, Elastic) parse without a custom parser, on stdout, in
//! the access-log file or, typically, over [syslog](super::syslog).
//!
//! ```text
//! CEF:0|rws|rws|18.41.0|404|Not Found|5|rt=1764849600123 src=203.0.113.9 requestMethod=GET request=/missing app=HTTP/1.1 outcome=404 out=9 dhost=example.com requestClientApplication=curl/8.5.0
//! ```
//!
//! Signature ID is the status code and Name its reason phrase; Severity is 3
//! below 400, 5 for 4xx and 7 for 5xx. Extension keys are CEF's own
//! dictionary names: `rt` (epoch milliseconds), `src` (the client, after
//! `access_log_anonymize_ip`; a hashed address isn't an IP, so it goes in
//! `cs1` with `cs1Label=clientIpHash` instead), `requestMethod`, `request`
//! (the target, query values redacted as configured), `app` (the protocol),
//! `outcome` (the status), `out` (response body bytes), and when the request
//! has them `dhost` (Host), `requestClientApplication` (User-Agent) and
//! `requestContext` (Referer) — header redaction applies to each.

use std::net::SocketAddr;
use crate::request::Request;
use crate::response::Response;
use crate::server_config::log_privacy::{self, AnonymizeIp, LogPrivacy};

/// The Device Vendor and Device Product fields.
const VENDOR_PRODUCT: &str = "rws|rws|";

/// CEF severity (0–10) for a status code.
pub fn severity(status: i16) -> u8 {
    match status {
        500.. => 7,
        400..=499 => 5,
        _ => 3,
    }
}

/// Escape a prefix field: `\` and `|` get a backslash, line breaks become spaces.
pub fn push_header_field(out: &mut Vec<u8>, s: &str) {
    for b in s.bytes() {
        match b {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'|' => out.extend_from_slice(b"\\|"),
            b'\n' | b'\r' => out.push(b' '),
            _ => out.push(b),
        }
    }
}

/// Escape an extension value: `\` and `=` get a backslash, line breaks are
/// written as `\n` and `\r`.
pub fn push_extension_value(out: &mut Vec<u8>, s: &str) {
    for b in s.bytes() {
        match b {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'=' => out.extend_from_slice(b"\\="),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            _ => out.push(b),
        }
    }
}

/// Append the CEF line for one request to `out` (no newline), at time
/// `rt_millis`.
pub fn write(out: &mut Vec<u8>, request: &Request, response: &Response, peer_addr: &SocketAddr, privacy: &LogPrivacy, rt_millis: u128) {
    use std::io::Write;
    let body_size: usize = response.content_range_list.iter().map(|cr| cr.body.len()).sum();
    out.extend_from_slice(b"CEF:0|");
    out.extend_from_slice(VENDOR_PRODUCT.as_bytes());
    push_header_field(out, env!("CARGO_PKG_VERSION"));
    let _ = write!(out, "|{}|", response.status_code);
    if response.reason_phrase.trim().is_empty() {
        let _ = write!(out, "HTTP {}", response.status_code);
    } else {
        push_header_field(out, &response.reason_phrase);
    }
    let _ = write!(out, "|{}|rt={}", severity(response.status_code), rt_millis);
    let mut client = Vec::with_capacity(40);
    privacy.write_ip(&mut client, peer_addr.ip());
    let hashed = privacy.anonymize_ip == AnonymizeIp::Hash && !privacy.ip_hash_key.is_empty();
    out.extend_from_slice(if hashed { b" cs1Label=clientIpHash cs1=" } else { b" src=" });
    out.extend_from_slice(&client);
    out.extend_from_slice(b" requestMethod=");
    push_extension_value(out, &request.method);
    out.extend_from_slice(b" request=");
    privacy.redact_target(&request.request_uri, |piece| push_extension_value(out, piece));
    out.extend_from_slice(b" app=");
    push_extension_value(out, &request.http_version);
    let _ = write!(out, " outcome={}", response.status_code);
    out.extend_from_slice(b" out=");
    out.extend_from_slice(crate::ext::decimal::Decimal::new(body_size as u128).as_str().as_bytes());
    for (key, name) in [(&b" dhost="[..], "host"), (&b" requestClientApplication="[..], "user-agent"), (&b" requestContext="[..], "referer")] {
        if let Some(header) = request.header(name).filter(|h| !h.value.is_empty()) {
            out.extend_from_slice(key);
            if privacy.redacts_header(name) {
                out.extend_from_slice(log_privacy::REDACTED.as_bytes());
            } else if name == "referer" {
                privacy.redact_target(&header.value, |piece| push_extension_value(out, piece));
            } else {
                push_extension_value(out, &header.value);
            }
        }
    }
}

/// Milliseconds since the Unix epoch, for `rt`.
pub fn now_millis() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis()
}

#[cfg(test)]
mod tests;
