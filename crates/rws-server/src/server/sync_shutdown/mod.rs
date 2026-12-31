//! SIGINT/SIGTERM for the synchronous accept loop ([`Server::run`](super::Server::run)
//! on the `http1` build), matching the async servers since 18.41.0.
//!
//! Before, the loop relied on `ctrlc`, which handles SIGTERM only with its
//! `termination` feature — off, so SIGTERM killed the process at once (exit
//! 143). That feature would also take SIGHUP, which must keep meaning
//! reload (`config_reload::install_sighup_handler`), so on Unix the handlers
//! are installed here with `sigaction`; elsewhere `ctrlc` still reports Ctrl+C.
//!
//! The handlers only store into an atomic; the loop polls [`received`] and
//! drives a [`Shutdown`]: SIGTERM clears readiness and keeps serving for
//! `shutdown_delay_secs`, then the loop stops accepting and [`drain`] waits
//! up to `shutdown_timeout_secs` for running handlers. SIGINT stops at once.

#![cfg_attr(not(feature = "http1"), allow(dead_code))]

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

const NONE: u8 = 0;
const TERMINATE: u8 = 1;
// Higher than TERMINATE: a Ctrl+C after a SIGTERM skips the rest of the delay.
const INTERRUPT: u8 = 2;

static RECEIVED: AtomicU8 = AtomicU8::new(NONE);
static STOPPING: AtomicBool = AtomicBool::new(false);

/// The signal that asked the server to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Signal {
    /// SIGINT (Ctrl+C): stop at once, no delay, no drain.
    Interrupt,
    /// SIGTERM: delay, then drain.
    Terminate,
}

/// What the accept loop does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Keep accepting.
    Serve,
    /// SIGTERM just arrived: clear readiness, keep accepting until the delay ends.
    NotReady(Duration),
    /// Stop accepting.
    Stop(Signal),
}

/// The accept loop's shutdown state: when a SIGTERM's delay ends.
pub(crate) struct Shutdown {
    delay: Duration,
    deadline: Option<Instant>,
}

impl Shutdown {
    pub(crate) fn new(delay: Duration) -> Self {
        Shutdown { delay, deadline: None }
    }

    /// Advance with the signal received so far (if any) at `now`.
    pub(crate) fn step(&mut self, signal: Option<Signal>, now: Instant) -> Step {
        match signal {
            None => Step::Serve,
            Some(Signal::Interrupt) => Step::Stop(Signal::Interrupt),
            Some(Signal::Terminate) => match self.deadline {
                None if self.delay.is_zero() => Step::Stop(Signal::Terminate),
                None => {
                    self.deadline = Some(now + self.delay);
                    Step::NotReady(self.delay)
                }
                Some(deadline) if now >= deadline => Step::Stop(Signal::Terminate),
                Some(_) => Step::Serve,
            },
        }
    }
}

fn record(code: u8) {
    // Async-signal-safe: one atomic RMW, no allocation, no locks.
    RECEIVED.fetch_max(code, Ordering::SeqCst);
}

/// The strongest stop signal received since the process started.
pub(crate) fn received() -> Option<Signal> {
    match RECEIVED.load(Ordering::SeqCst) {
        NONE => None,
        TERMINATE => Some(Signal::Terminate),
        _ => Some(Signal::Interrupt),
    }
}

/// Set once the accept loop has stopped: connections still open answer
/// their next request with `Connection: close` instead of waiting for more.
pub(crate) fn stopping() -> bool {
    STOPPING.load(Ordering::Relaxed)
}

pub(crate) fn set_stopping() {
    STOPPING.store(true, Ordering::SeqCst);
}

/// Install the SIGINT and SIGTERM handlers. SIGHUP is left alone.
#[cfg(feature = "http1")]
pub(crate) fn install() {
    #[cfg(unix)]
    for signal in [libc::SIGINT, libc::SIGTERM] {
        // SAFETY: the handler only performs an atomic store (`record`);
        // `sigaction` is given a zeroed, then filled, struct it only reads.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_signal as *const () as libc::sighandler_t;
            action.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            if libc::sigaction(signal, &action, std::ptr::null_mut()) != 0 {
                eprintln!("unable to install the handler for signal {}: {}", signal, std::io::Error::last_os_error());
            }
        }
    }
    #[cfg(not(unix))]
    if let Err(e) = ctrlc::set_handler(|| record(INTERRUPT)) {
        eprintln!("unable to install signal handler: {}", e);
    }
}

#[cfg(all(unix, feature = "http1"))]
extern "C" fn on_signal(signal: libc::c_int) {
    record(if signal == libc::SIGINT { INTERRUPT } else { TERMINATE });
}

/// Wait until no handler is running (`metrics::REQUESTS_IN_FLIGHT`), at most
/// `timeout`. Returns how many were still running at the deadline — the
/// blocking counterpart of `server::drain_requests`.
pub(crate) fn drain(timeout: Duration) -> i64 {
    let deadline = Instant::now() + timeout;
    let mut announced = false;
    loop {
        let running = crate::metrics::REQUESTS_IN_FLIGHT.load(Ordering::SeqCst);
        if running <= 0 {
            return 0;
        }
        if Instant::now() >= deadline {
            eprintln!("Shutdown: {running} request(s) still running after {} s (shutdown_timeout_secs)", timeout.as_secs());
            return running;
        }
        if !announced {
            println!("Shutdown: waiting for {running} request(s) to finish");
            announced = true;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}
