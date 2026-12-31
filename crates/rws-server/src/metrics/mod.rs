//! Server-wide and per-route Prometheus metrics.
//!
//! **Server-wide counters** (`REQUESTS_TOTAL`, `ERRORS_TOTAL`,
//! `ACTIVE_CONNECTIONS`) are updated by the server core automatically.
//!
//! **Per-route metrics** are opt-in: wrap your application with
//! [`MetricsLayer`] and each request will be attributed to its
//! `(method, path)` pair, emitting:
//! - `rws_route_requests_total{method,path,status}` — request counts
//! - `rws_route_duration_seconds{method,path}` — latency histogram
//!
//! **HTTP server duration** — `http_server_request_duration_seconds`, the
//! OpenTelemetry `http.server.request.duration` metric, recorded by the server
//! core for every request ([`http`]); native-histogram buckets are served in
//! the protobuf format ([`exposition`]) to a scraper that asks for it.
//!
//! **Circuit breaker state** — `rws_circuit_breaker_state{backend}` (gauge,
//! `0`=closed, `1`=half_open, `2`=open) is emitted automatically for every
//! backend known to [`crate::circuit_breaker::global`], with no opt-in layer
//! needed — see [`crate::circuit_breaker`] and
//! `proxy::ReverseProxy::with_circuit_breaker`.
//!
//! # Example
//!
//! ```rust,no_run
//! # extern crate rws_server as rust_web_server;
//! use rust_web_server::app::App;
//! use rust_web_server::core::New;
//! use rust_web_server::metrics::MetricsLayer;
//!
//! let app = App::new().wrap(MetricsLayer);
//! ```

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::application::Application;
use crate::middleware::Middleware;
use crate::request::Request;
use crate::response::Response;
use crate::server::ConnectionInfo;

pub mod exposition;
#[doc(hidden)]
pub mod hosts;
pub mod http;
#[cfg(not(target_arch = "wasm32"))]
pub mod llm;
pub mod tls;

// ── server-wide atomics ───────────────────────────────────────────────────────

/// Set to `true` after [`crate::server::Server::setup`] completes.
/// The `/readyz` controller returns `503` until this is `true`.
/// Set back to `false` when a shutdown signal is received so that
/// Kubernetes stops routing traffic before the pod exits.
pub static SERVER_READY: AtomicBool = AtomicBool::new(false);

/// Total HTTP requests handled across all connections and protocols.
pub static REQUESTS_TOTAL: AtomicU64 = AtomicU64::new(0);

/// Requests that caused an application-level error (app.execute returned Err).
pub static ERRORS_TOTAL: AtomicU64 = AtomicU64::new(0);

/// Number of currently open TCP/QUIC connections.
pub static ACTIVE_CONNECTIONS: AtomicI64 = AtomicI64::new(0);

/// Requests being handled (18.35.0): from the parsed request until its
/// response is completely written — `sendfile` and streamed bodies included
/// (#75) — on HTTP/1.1, HTTP/2 and HTTP/3. What a graceful shutdown waits for
/// (`server::drain_requests`).
pub static REQUESTS_IN_FLIGHT: AtomicI64 = AtomicI64::new(0);

/// Counts one request in [`REQUESTS_IN_FLIGHT`] until dropped.
pub struct InFlight(());

impl InFlight {
    pub fn start() -> Self {
        REQUESTS_IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
        InFlight(())
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        REQUESTS_IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Jobs queued in the thread pool waiting for a free worker.
pub static THREAD_POOL_QUEUED: AtomicI64 = AtomicI64::new(0);

thread_local! {
    static UNCOUNTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Requests served on this thread are left out of the counters and the
/// access log while `true`: the admin listener sets it on its connection
/// threads, so the admin UI's own polling doesn't show up as traffic
/// (18.37.0; `[admin] count_own_requests = true` keeps counting them).
#[doc(hidden)]
pub fn set_thread_uncounted(uncounted: bool) {
    UNCOUNTED.with(|u| u.set(uncounted));
}

/// See [`set_thread_uncounted`].
#[doc(hidden)]
pub fn thread_uncounted() -> bool {
    UNCOUNTED.with(|u| u.get())
}

pub fn record_request() {
    if thread_uncounted() {
        return;
    }
    REQUESTS_TOTAL.fetch_add(1, Ordering::Relaxed);
}

pub fn record_error() {
    if thread_uncounted() {
        return;
    }
    ERRORS_TOTAL.fetch_add(1, Ordering::Relaxed);
}

pub fn connection_open() {
    ACTIVE_CONNECTIONS.fetch_add(1, Ordering::Relaxed);
}

pub fn connection_close() {
    ACTIVE_CONNECTIONS.fetch_sub(1, Ordering::Relaxed);
}

// ── per-route store ───────────────────────────────────────────────────────────

/// Histogram bucket upper bounds (seconds). Matches the default Prometheus
/// buckets used by `prometheus_client` and most Go instrumentation libraries.
const BUCKET_BOUNDS: [f64; 11] = [0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0];

struct HistogramEntry {
    /// `buckets[i]` = cumulative count of observations where duration ≤ `BUCKET_BOUNDS[i]`.
    buckets: [u64; 11],
    sum: f64,
    count: u64,
}

impl HistogramEntry {
    fn new() -> Self {
        HistogramEntry { buckets: [0; 11], sum: 0.0, count: 0 }
    }

    fn observe(&mut self, secs: f64) {
        for (i, &upper) in BUCKET_BOUNDS.iter().enumerate() {
            if secs <= upper {
                self.buckets[i] += 1;
            }
        }
        self.sum += secs;
        self.count += 1;
    }
}

struct RouteEntry {
    counts: HashMap<i16, u64>,
    latency: HistogramEntry,
}

impl RouteEntry {
    fn new() -> Self {
        RouteEntry { counts: HashMap::new(), latency: HistogramEntry::new() }
    }
}

struct RouteStore {
    /// Key: `(method, path)` — path has query string stripped.
    entries: HashMap<(String, String), RouteEntry>,
}

static ROUTE_STORE: OnceLock<Mutex<RouteStore>> = OnceLock::new();

fn route_store() -> &'static Mutex<RouteStore> {
    ROUTE_STORE.get_or_init(|| Mutex::new(RouteStore { entries: HashMap::new() }))
}

/// Record a completed request in the per-route store.
///
/// `path` must have the query string already stripped. Called automatically by
/// [`MetricsLayer`]; exposed publicly for testing and custom instrumentation.
pub fn record_route(method: &str, path: &str, status: i16, elapsed_secs: f64) {
    let key = (method.to_string(), path.to_string());
    let mut guard = route_store().lock().unwrap();
    let entry = guard.entries.entry(key).or_insert_with(RouteEntry::new);
    *entry.counts.entry(status).or_insert(0) += 1;
    entry.latency.observe(elapsed_secs);
}

/// Strip query string from a URI so `/users?page=2` → `/users`.
fn strip_query(uri: &str) -> &str {
    match uri.find('?') {
        Some(i) => &uri[..i],
        None => uri,
    }
}

// ── MetricsLayer middleware ───────────────────────────────────────────────────

/// Middleware that records per-route request counts and latency histograms.
///
/// Wrap any application with this layer once at startup; the data is collected
/// into a global store and emitted via `GET /metrics`.
///
/// ```rust,no_run
/// # extern crate rws_server as rust_web_server;
/// use rust_web_server::app::App;
/// use rust_web_server::core::New;
/// use rust_web_server::metrics::MetricsLayer;
///
/// let app = App::new().wrap(MetricsLayer);
/// ```
pub struct MetricsLayer;

impl Middleware for MetricsLayer {
    /// Headers only: a streamed body passes through untouched.
    fn accepts_streamed_body(&self, _request: &Request, _connection: &ConnectionInfo) -> bool {
        true
    }


    fn handle(
        &self,
        request: &Request,
        connection: &ConnectionInfo,
        next: &dyn Application,
    ) -> Result<Response, String> {
        let start = Instant::now();
        let result = next.execute(request, connection);
        let elapsed = start.elapsed().as_secs_f64();

        let path = strip_query(&request.request_uri).to_string();
        let status = match &result {
            Ok(r) => r.status_code,
            Err(_) => 500,
        };
        record_route(&request.method, &path, status, elapsed);

        result
    }

    /// In-memory only: safe on the event loop.
    fn runs_inline(&self, _request: &Request, _connection: &ConnectionInfo) -> bool {
        true
    }
}

// ── prometheus output ─────────────────────────────────────────────────────────

#[cfg(test)]
mod tests;

/// Returns a Prometheus text-format snapshot of all server-wide and per-route metrics.
pub fn prometheus_text() -> String {
    let mut out = prometheus_text_without_http();
    let http_text = http::prometheus_text();
    if !http_text.is_empty() {
        out.push('\n');
        out.push_str(&http_text);
    }
    out
}

/// Everything but `http_server_request_duration_seconds` (which the protobuf
/// format builds itself, with its native buckets).
fn prometheus_text_without_http() -> String {
    let requests = REQUESTS_TOTAL.load(Ordering::Relaxed);
    let errors   = ERRORS_TOTAL.load(Ordering::Relaxed);
    let active   = ACTIVE_CONNECTIONS.load(Ordering::Relaxed);

    let mut out = format!(
        "# HELP rws_requests_total Total HTTP requests handled\n\
         # TYPE rws_requests_total counter\n\
         rws_requests_total {}\n\n\
         # HELP rws_errors_total HTTP requests that returned an application error\n\
         # TYPE rws_errors_total counter\n\
         rws_errors_total {}\n\n\
         # HELP rws_active_connections Currently open connections\n\
         # TYPE rws_active_connections gauge\n\
         rws_active_connections {}\n",
        requests, errors, active
    );

    // Sections in a fixed order: this layer's own, and those subsystems
    // above it registered (`register_section`) when first used.
    let mut sections: Vec<(u16, fn() -> String)> = vec![
        (section::ROUTES, route_prometheus_text),
        (section::DISK, crate::disk_guard::prometheus_text),
        (section::EARLY_HINTS, crate::early_hints::prometheus_text),
        (section::TLS, tls::prometheus_text),
        (section::CIRCUIT_BREAKER, circuit_breaker_prometheus_text),
    ];
    #[cfg(not(target_arch = "wasm32"))]
    sections.push((section::LLM, llm::prometheus_text));
    sections.extend(registered_sections());
    sections.sort_by_key(|(order, _)| *order);
    for (_, text) in sections {
        let text = text();
        if !text.is_empty() {
            out.push('\n');
            out.push_str(&text);
        }
    }

    out
}

/// Where each section of [`prometheus_text`] goes; subsystems above this
/// layer pass theirs to [`register_section`]. The order is the output order.
#[doc(hidden)]
pub mod section {
    pub const ROUTES: u16 = 10;
    pub const UPSTREAMS: u16 = 20;
    pub const WAF: u16 = 30;
    pub const MIRROR: u16 = 40;
    pub const DISK: u16 = 50;
    pub const EARLY_HINTS: u16 = 60;
    pub const WASM_PLUGINS: u16 = 70;
    pub const LLM: u16 = 80;
    pub const TLS: u16 = 90;
    pub const CIRCUIT_BREAKER: u16 = 100;
 /// Kubernetes controllers (`k8s::controller`, 18.35.0).
 pub const CONTROLLERS: u16 = 110;
}

static SECTIONS: std::sync::Mutex<Vec<(u16, fn() -> String)>> = std::sync::Mutex::new(Vec::new());

/// Add a subsystem's series to [`prometheus_text`] at `order` (a
/// [`section`] constant). Called when the subsystem is first used — its
/// section is empty before that anyway; registering twice is a no-op.
#[doc(hidden)]
pub fn register_section(order: u16, text: fn() -> String) {
    let mut sections = SECTIONS.lock().unwrap_or_else(|e| e.into_inner());
    if !sections.iter().any(|(o, _)| *o == order) {
        sections.push((order, text));
    }
}

fn registered_sections() -> Vec<(u16, fn() -> String)> {
    SECTIONS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// `rws_circuit_breaker_state{backend}` — the state of every backend known to
/// the process-wide [`crate::circuit_breaker::global`] breaker, encoded as
/// `0` (Closed/healthy), `1` (HalfOpen/probing), or `2` (Open/unhealthy).
///
/// Only the in-memory global breaker is covered — `RedisCircuitBreaker`
/// state can't be enumerated here (no `SCAN`/`KEYS` support in the minimal
/// hand-rolled RESP client; see [`crate::circuit_breaker::CircuitBreaker::all_states`]
/// docs). A backend never seen by the global breaker (e.g. one whose
/// `ReverseProxy` was wired to a different, non-global breaker instance)
/// emits no line rather than a synthetic `0` — there's nothing to report.
// `circuit_breaker` is native-only (backed by `redis_protocol`'s `TcpStream`)
// — see spec/WASM_SHIM.md. No breaker state exists to report under wasm32.
#[cfg(target_arch = "wasm32")]
fn circuit_breaker_prometheus_text() -> String {
    String::new()
}

#[cfg(not(target_arch = "wasm32"))]
fn circuit_breaker_prometheus_text() -> String {
    let mut states = crate::circuit_breaker::global().lock().unwrap().all_states();
    if states.is_empty() {
        return String::new();
    }
    states.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = String::new();
    out.push_str("# HELP rws_circuit_breaker_state Circuit breaker state per backend (0=closed, 1=half_open, 2=open)\n");
    out.push_str("# TYPE rws_circuit_breaker_state gauge\n");
    for (backend, state) in states {
        let value = match state {
            crate::circuit_breaker::BreakerState::Closed => 0,
            crate::circuit_breaker::BreakerState::HalfOpen => 1,
            crate::circuit_breaker::BreakerState::Open => 2,
        };
        out.push_str(&format!("rws_circuit_breaker_state{{backend=\"{}\"}} {}\n", backend, value));
    }
    out
}

fn route_prometheus_text() -> String {
    let guard = route_store().lock().unwrap();
    if guard.entries.is_empty() {
        return String::new();
    }

    // Sort for deterministic output.
    let mut keys: Vec<&(String, String)> = guard.entries.keys().collect();
    keys.sort();

    let mut out = String::new();

    // ── rws_route_requests_total ──────────────────────────────────────────────
    out.push_str("# HELP rws_route_requests_total Total requests handled per route\n");
    out.push_str("# TYPE rws_route_requests_total counter\n");
    for key in &keys {
        let entry = &guard.entries[*key];
        let (method, path) = key;
        let mut statuses: Vec<i16> = entry.counts.keys().cloned().collect();
        statuses.sort();
        for status in statuses {
            let count = entry.counts[&status];
            out.push_str(&format!(
                "rws_route_requests_total{{method=\"{}\",path=\"{}\",status=\"{}\"}} {}\n",
                method, path, status, count,
            ));
        }
    }

    // ── rws_route_duration_seconds histogram ──────────────────────────────────
    out.push('\n');
    out.push_str("# HELP rws_route_duration_seconds Request duration in seconds per route\n");
    out.push_str("# TYPE rws_route_duration_seconds histogram\n");
    for key in &keys {
        let entry = &guard.entries[*key];
        let (method, path) = key;
        let lat = &entry.latency;

        for (i, &upper) in BUCKET_BOUNDS.iter().enumerate() {
            out.push_str(&format!(
                "rws_route_duration_seconds_bucket{{method=\"{}\",path=\"{}\",le=\"{}\"}} {}\n",
                method, path, upper, lat.buckets[i],
            ));
        }
        out.push_str(&format!(
            "rws_route_duration_seconds_bucket{{method=\"{}\",path=\"{}\",le=\"+Inf\"}} {}\n",
            method, path, lat.count,
        ));
        out.push_str(&format!(
            "rws_route_duration_seconds_sum{{method=\"{}\",path=\"{}\"}} {:.9}\n",
            method, path, lat.sum,
        ));
        out.push_str(&format!(
            "rws_route_duration_seconds_count{{method=\"{}\",path=\"{}\"}} {}\n",
            method, path, lat.count,
        ));
    }

    out
}
