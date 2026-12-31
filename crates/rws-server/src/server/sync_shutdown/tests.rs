use super::*;
use std::time::{Duration, Instant};

#[test]
fn no_signal_keeps_serving() {
    let mut shutdown = Shutdown::new(Duration::from_secs(5));
    assert_eq!(Step::Serve, shutdown.step(None, Instant::now()));
}

#[test]
fn sigterm_clears_readiness_then_stops_after_the_delay() {
    let start = Instant::now();
    let mut shutdown = Shutdown::new(Duration::from_secs(5));
    assert_eq!(Step::NotReady(Duration::from_secs(5)), shutdown.step(Some(Signal::Terminate), start));
    assert_eq!(Step::Serve, shutdown.step(Some(Signal::Terminate), start + Duration::from_secs(4)));
    assert_eq!(Step::Stop(Signal::Terminate), shutdown.step(Some(Signal::Terminate), start + Duration::from_secs(5)));
}

#[test]
fn sigterm_without_a_delay_stops_at_once() {
    let mut shutdown = Shutdown::new(Duration::ZERO);
    assert_eq!(Step::Stop(Signal::Terminate), shutdown.step(Some(Signal::Terminate), Instant::now()));
}

#[test]
fn sigint_skips_the_delay_even_during_one() {
    let start = Instant::now();
    let mut shutdown = Shutdown::new(Duration::from_secs(5));
    assert_eq!(Step::Stop(Signal::Interrupt), shutdown.step(Some(Signal::Interrupt), start));
    let mut shutdown = Shutdown::new(Duration::from_secs(5));
    shutdown.step(Some(Signal::Terminate), start);
    assert_eq!(Step::Stop(Signal::Interrupt), shutdown.step(Some(Signal::Interrupt), start + Duration::from_secs(1)));
}

// The counter is process-wide: other tests' requests may be running, so
// only the zero-timeout case (returns at once either way) is asserted
// exactly; the drain itself is covered end to end by tests/sigterm_http1.rs.
#[test]
fn drain_with_no_time_left_returns_without_waiting() {
    let _running = crate::metrics::InFlight::start();
    let started = Instant::now();
    assert!(drain(Duration::ZERO) >= 1);
    assert!(started.elapsed() < Duration::from_secs(1));
}
