//! Admin UI sessions for LDAP sign-in (18.41.0, #105): a cookie holding
//! who signed in, their grants and when it ends, HMAC-SHA256-signed with
//! `[admin] session_secret_env` (else a key made at start, so sign-ins end
//! when rws restarts) — nothing stored on the server. With SCIM on, each
//! request also checks the user is still provisioned and active, so a
//! session doesn't outlive deprovisioning.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use super::scope::{Grant, Grants};
use crate::request::Request;

pub const COOKIE: &str = "rws_admin_session";
/// How long a sign-in lasts.
pub const TTL_SECS: u64 = 8 * 3600;
pub const RWS_CONFIG_ADMIN_SESSION_SECRET_ENV: &str = "RWS_CONFIG_ADMIN_SESSION_SECRET_ENV";
/// Failed sign-ins allowed per user name, and per address, in [`FAILURE_WINDOW_SECS`].
pub const MAX_FAILURES_PER_USER: u32 = 5;
pub const MAX_FAILURES_PER_ADDRESS: u32 = 20;
pub const FAILURE_WINDOW_SECS: u64 = 300;

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// `n` random bytes: `/dev/urandom`, else hashed time and a counter.
pub fn random_bytes(n: usize) -> Vec<u8> {
    use std::io::Read;
    let mut out = vec![0u8; n];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut out)).is_ok() {
        return out;
    }
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut seed = Vec::new();
    for chunk in out.chunks_mut(32) {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        seed.extend_from_slice(&nanos.to_le_bytes());
        seed.extend_from_slice(&COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed).to_le_bytes());
        seed.extend_from_slice(&(chunk.as_ptr() as usize).to_le_bytes());
        let hash = crate::core::sha256::sha256(&seed);
        chunk.copy_from_slice(&hash[..chunk.len()]);
    }
    out
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

/// A signed-in user, from a cookie.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub user: String,
    pub grants: Grants,
    pub expires: u64,
}

/// Signs and checks session cookies.
pub struct Sessions {
    key: Vec<u8>,
}

impl Sessions {
    /// With `secret` (≥ 32 characters), or a random key.
    pub fn new(secret: Option<&str>) -> Result<Sessions, String> {
        match secret.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) if s.len() < 32 => Err("[admin] session_secret_env: the secret is shorter than 32 characters".to_string()),
            Some(s) => Ok(Sessions { key: s.as_bytes().to_vec() }),
            None => Ok(Sessions { key: random_bytes(32) }),
        }
    }

    /// The cookie value for `user` with `grants`, valid until `expires`.
    pub fn issue(&self, user: &str, grants: &Grants, expires: u64) -> String {
        let labels: Vec<String> = grants.0.iter().map(Grant::label).collect();
        let payload = format!("1\n{expires}\n{user}\n{}", labels.join(" "));
        let mac = crate::core::sha256::hmac_sha256(&self.key, payload.as_bytes());
        format!("{}.{}", hex(payload.as_bytes()), hex(&mac))
    }

    /// The session in `value`, if it's ours, intact and not expired at `now`.
    pub fn verify(&self, value: &str, now: u64) -> Option<Session> {
        let (payload, mac) = value.split_once('.')?;
        let payload = unhex(payload)?;
        if !crate::core::sha256::verify(&self.key, &payload, &unhex(mac)?) {
            return None;
        }
        let payload = String::from_utf8(payload).ok()?;
        let mut lines = payload.splitn(4, '\n');
        if lines.next()? != "1" {
            return None;
        }
        let expires: u64 = lines.next()?.parse().ok()?;
        let user = lines.next()?.to_string();
        let grants = lines.next()?.split(' ').filter(|l| !l.is_empty()).map(|l| Grant::parse(l, "session")).collect::<Result<Vec<_>, _>>().ok()?;
        (now < expires && !user.is_empty()).then_some(Session { user, grants: Grants(grants), expires })
    }

    /// The session the request's cookie holds.
    pub fn from_request(&self, request: &Request, now: u64) -> Option<Session> {
        self.verify(&cookie(request, COOKIE)?, now)
    }
}

/// The value of cookie `name`.
pub fn cookie(request: &Request, name: &str) -> Option<String> {
    request
        .headers
        .iter()
        .filter(|h| h.name.eq_ignore_ascii_case("cookie"))
        .flat_map(|h| h.value.split(';'))
        .find_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            (k.trim() == name && !v.trim().is_empty()).then(|| v.trim().to_string())
        })
}

/// `Set-Cookie` for a new session (the admin listener is plain HTTP, so no
/// `Secure`: a TLS proxy in front adds nothing it needs).
pub fn set_cookie(value: &str) -> String {
    format!("{COOKIE}={value}; Path=/admin; HttpOnly; SameSite=Strict; Max-Age={TTL_SECS}")
}

pub fn clear_cookie() -> String {
    format!("{COOKIE}=; Path=/admin; HttpOnly; SameSite=Strict; Max-Age=0")
}

/// Failed sign-ins, to slow down password guessing.
#[derive(Default)]
pub struct Throttle {
    failures: Mutex<HashMap<String, (u32, u64)>>,
}

impl Throttle {
    fn count(map: &HashMap<String, (u32, u64)>, key: &str, now: u64) -> u32 {
        map.get(key).filter(|(_, since)| now < since + FAILURE_WINDOW_SECS).map_or(0, |(n, _)| *n)
    }

    /// Whether another attempt for `user` from `address` may be tried now.
    pub fn allowed(&self, user: &str, address: &str, now: u64) -> bool {
        let map = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        Self::count(&map, &format!("u:{}", user.to_lowercase()), now) < MAX_FAILURES_PER_USER && Self::count(&map, &format!("a:{address}"), now) < MAX_FAILURES_PER_ADDRESS
    }

    pub fn failed(&self, user: &str, address: &str, now: u64) {
        let mut map = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 10_000 {
            map.retain(|_, (_, since)| now < *since + FAILURE_WINDOW_SECS);
        }
        for key in [format!("u:{}", user.to_lowercase()), format!("a:{address}")] {
            let entry = map.entry(key).or_insert((0, now));
            if now >= entry.1 + FAILURE_WINDOW_SECS {
                *entry = (0, now);
            }
            entry.0 += 1;
        }
    }

    /// A success clears the user's count (not the address's).
    pub fn succeeded(&self, user: &str) {
        self.failures.lock().unwrap_or_else(|e| e.into_inner()).remove(&format!("u:{}", user.to_lowercase()));
    }
}

#[cfg(test)]
mod tests;
