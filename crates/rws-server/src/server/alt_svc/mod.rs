//! The `Alt-Svc` header on responses over TLS (#77).
//!
//! Browsers reach a site over HTTP/2 (ALPN on the first TLS connection) and
//! learn that HTTP/3 is there only from `Alt-Svc` on those responses (or an
//! HTTPS DNS record). So HTTP/1.1 and HTTP/2 responses over TLS advertise
//! `h3=":<port>"` — but only while the QUIC listener is actually accepting:
//! [`Server::run_quic`](crate::server::Server) calls [`note_h3_listening`]
//! once its endpoint is bound and [`note_h3_stopped`] when it closes, so a
//! UDP port that couldn't be bound is never advertised.
//!
//! Reading it is two relaxed atomic loads, no lock and no allocation: it runs
//! for every response.

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

/// Held by tests that change or read the process-wide state.
#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// `h3=":<port>"`, formatted once when the listener first binds.
static H3_VALUE: OnceLock<&'static str> = OnceLock::new();
static H3_UP: AtomicBool = AtomicBool::new(false);

/// The QUIC listener accepts on UDP `port`: TLS responses advertise it from
/// now on. The port is the one bound first; the server binds HTTP/3 once.
pub fn note_h3_listening(port: u16) {
    H3_VALUE.get_or_init(|| Box::leak(format!("h3=\":{port}\"").into_boxed_str()));
    H3_UP.store(true, Ordering::Relaxed);
}

/// The QUIC listener closed (shutdown): stop advertising it.
pub fn note_h3_stopped() {
    H3_UP.store(false, Ordering::Relaxed);
}

/// The `Alt-Svc` value for HTTP/3 while its listener is up, else `None`.
pub fn h3() -> Option<&'static str> {
    if H3_UP.load(Ordering::Relaxed) {
        H3_VALUE.get().copied()
    } else {
        None
    }
}
