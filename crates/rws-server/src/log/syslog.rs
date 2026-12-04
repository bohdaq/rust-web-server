//! Access-log lines to a syslog server (18.28.0, #102): RFC 5424 messages
//! over UDP, TCP (octet-counting framing, RFC 6587 §3.4.1), TLS (RFC 5425,
//! since 18.41.0) or a Unix datagram socket such as `/dev/log`.
//!
//! `RWS_CONFIG_ACCESS_LOG_SYSLOG` = `udp://host:514`, `tcp://host:514`,
//! `tls://host:6514` or `unix:///dev/log`;
//! `RWS_CONFIG_ACCESS_LOG_SYSLOG_FACILITY` = `local0`
//! (default) … `local7`, or another facility name or number. Read once, at
//! the first access-log line. Lines go to syslog **as well as** stdout or
//! the access-log file, in the configured `RWS_CONFIG_LOG_FORMAT` (JSON is
//! what SIEMs parse best), severity `info`, APP-NAME `rws`, MSGID `access`.
//!
//! Nothing is sent from the request path: the access-log sink hands each
//! flushed batch (every 100 ms) to a queue that the thread `rws-syslog`
//! sends. While the server is unreachable batches wait up to
//! [`MAX_QUEUED`] bytes, then are dropped (counted by [`dropped_lines`]);
//! a TCP connection is re-made on the next batch.
//!
//! TLS (builds with the `http2` feature, the default): the server's
//! certificate is checked against the WebPKI roots, or the PEM roots in
//! `RWS_CONFIG_ACCESS_LOG_SYSLOG_CA_FILE` (usual for a log collector with a
//! private CA), for the host name in the URL;
//! `RWS_CONFIG_ACCESS_LOG_SYSLOG_CLIENT_CERT_FILE` and `…_CLIENT_KEY_FILE`
//! present a client certificate to servers that require one (rsyslog's
//! `StreamDriver.Mode="1"` with `x509/certvalid` or `x509/name`). Frames are
//! octet-counted, as RFC 5425 requires.

use std::collections::VecDeque;
use std::io::Write;
use std::net::{TcpStream, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

/// `RWS_CONFIG_ACCESS_LOG_SYSLOG`: where to send access-log lines.
pub const RWS_CONFIG_ACCESS_LOG_SYSLOG: &str = "RWS_CONFIG_ACCESS_LOG_SYSLOG";
/// `RWS_CONFIG_ACCESS_LOG_SYSLOG_FACILITY`: the syslog facility (default `local0`).
pub const RWS_CONFIG_ACCESS_LOG_SYSLOG_FACILITY: &str = "RWS_CONFIG_ACCESS_LOG_SYSLOG_FACILITY";
/// `RWS_CONFIG_ACCESS_LOG_SYSLOG_CA_FILE`: PEM roots for a `tls://` server's
/// certificate, instead of the WebPKI roots (18.41.0).
pub const RWS_CONFIG_ACCESS_LOG_SYSLOG_CA_FILE: &str = "RWS_CONFIG_ACCESS_LOG_SYSLOG_CA_FILE";
/// `RWS_CONFIG_ACCESS_LOG_SYSLOG_CLIENT_CERT_FILE`: a client certificate
/// chain (PEM) for `tls://` servers that ask for one (18.41.0).
pub const RWS_CONFIG_ACCESS_LOG_SYSLOG_CLIENT_CERT_FILE: &str = "RWS_CONFIG_ACCESS_LOG_SYSLOG_CLIENT_CERT_FILE";
/// `RWS_CONFIG_ACCESS_LOG_SYSLOG_CLIENT_KEY_FILE`: that certificate's key (PEM).
pub const RWS_CONFIG_ACCESS_LOG_SYSLOG_CLIENT_KEY_FILE: &str = "RWS_CONFIG_ACCESS_LOG_SYSLOG_CLIENT_KEY_FILE";

/// Bytes of unsent lines kept while the server is unreachable.
pub const MAX_QUEUED: usize = 8 << 20;
/// Severity of every access-log message: informational.
const SEVERITY_INFO: u8 = 6;

static DROPPED: AtomicU64 = AtomicU64::new(0);

/// Lines dropped because the queue was full.
pub fn dropped_lines() -> u64 {
    DROPPED.load(Ordering::Relaxed)
}

/// Where messages go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// `udp://host:port`: one datagram per line.
    Udp(String),
    /// `tcp://host:port`: octet-counted frames on one connection.
    Tcp(String),
    /// `tls://host:port` (RFC 5425): the same frames over TLS.
    Tls(String),
    /// `unix:///path`: one datagram per line to a Unix socket.
    Unix(std::path::PathBuf),
}

impl Target {
    /// `udp://host:port`, `tcp://host:port` (port 514 when left out),
    /// `tls://host:port` (port 6514 when left out; needs the `http2`
    /// feature) or `unix:///path`.
    pub fn parse(value: &str) -> Result<Target, String> {
        let value = value.trim();
        let with_port = |rest: &str, default: u16| -> Result<String, String> {
            let rest = rest.trim_end_matches('/');
            if rest.is_empty() {
                return Err(format!("{value}: no host"));
            }
            // `[::1]:514`, `host:514`, or a host alone.
            let has_port = match rest.rfind(':') {
                Some(i) => rest[i + 1..].parse::<u16>().is_ok() && (!rest.starts_with('[') || rest[..i].ends_with(']')),
                None => false,
            };
            Ok(if has_port { rest.to_string() } else { format!("{rest}:{default}") })
        };
        if let Some(rest) = value.strip_prefix("udp://") {
            Ok(Target::Udp(with_port(rest, 514)?))
        } else if let Some(rest) = value.strip_prefix("tcp://") {
            Ok(Target::Tcp(with_port(rest, 514)?))
        } else if let Some(rest) = value.strip_prefix("tls://") {
            if cfg!(feature = "http2") {
                Ok(Target::Tls(with_port(rest, 6514)?))
            } else {
                Err(format!("{value}: tls:// needs a build with TLS (the http2 feature)"))
            }
        } else if let Some(path) = value.strip_prefix("unix://") {
            if !path.starts_with('/') {
                return Err(format!("{value}: the socket path must be absolute (unix:///dev/log)"));
            }
            Ok(Target::Unix(path.into()))
        } else {
            Err(format!("{value}: expected udp://host:port, tcp://host:port, tls://host:port or unix:///path"))
        }
    }
}

/// A facility name (`kern`, `user`, … `local0`–`local7`) or number 0–23.
pub fn parse_facility(value: &str) -> Result<u8, String> {
    const NAMES: [&str; 24] = [
        "kern", "user", "mail", "daemon", "auth", "syslog", "lpr", "news", "uucp", "cron", "authpriv", "ftp", "ntp", "audit", "alert", "clock",
        "local0", "local1", "local2", "local3", "local4", "local5", "local6", "local7",
    ];
    let value = value.trim().to_ascii_lowercase();
    if value.is_empty() {
        return Ok(16);
    }
    if let Ok(n) = value.parse::<u8>() {
        return if n < 24 { Ok(n) } else { Err(format!("syslog facility {n}: must be 0–23")) };
    }
    NAMES.iter().position(|n| *n == value).map(|n| n as u8).ok_or_else(|| format!("unknown syslog facility {value}"))
}

/// Append one RFC 5424 message for `line` to `out`:
/// `<PRI>1 TIMESTAMP HOSTNAME rws PROCID access - LINE`.
pub fn message(out: &mut Vec<u8>, pri: u8, timestamp: &str, hostname: &str, pid: u32, line: &[u8]) {
    let _ = write!(out, "<{pri}>1 {timestamp} {hostname} rws {pid} access - ");
    out.extend_from_slice(line);
}

/// This host's name as RFC 5424 allows it (printable ASCII, no spaces,
/// at most 255 bytes), else `-`.
fn hostname() -> String {
    let name = std::env::var("HOSTNAME")
        .ok()
        .filter(|h| !h.trim().is_empty())
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .unwrap_or_default();
    let name: String = name.trim().chars().filter(|c| c.is_ascii_graphic()).take(255).collect();
    if name.is_empty() { "-".to_string() } else { name }
}

/// Connect to `address`, trying each address it resolves to in turn
/// (`localhost` may give `::1` before `127.0.0.1`).
fn connect_tcp(address: &str) -> std::io::Result<TcpStream> {
    let mut last = std::io::Error::other(format!("{address}: no address"));
    for remote in std::net::ToSocketAddrs::to_socket_addrs(address)? {
        match TcpStream::connect_timeout(&remote, Duration::from_secs(5)) {
            Ok(stream) => return Ok(stream),
            Err(e) => last = e,
        }
    }
    Err(last)
}

enum Connection {
    None,
    Udp(UdpSocket),
    Tcp(TcpStream),
    #[cfg(feature = "http2")]
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
    #[cfg(unix)]
    Unix(std::os::unix::net::UnixDatagram),
}

/// The TLS client settings for `tls://` targets: `ca_file` (PEM roots;
/// empty: the WebPKI roots) and an optional client certificate and key.
#[cfg(feature = "http2")]
#[doc(hidden)]
pub fn tls_config(ca_file: &str, client_cert_file: &str, client_key_file: &str) -> Result<std::sync::Arc<rustls::ClientConfig>, String> {
    let roots = if ca_file.trim().is_empty() {
        rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned())
    } else {
        let mut roots = rustls::RootCertStore::empty();
        for cert in crate::tls::load_certs(ca_file.trim())? {
            roots.add(cert).map_err(|e| format!("invalid CA certificate in '{}': {e}", ca_file.trim()))?;
        }
        if roots.is_empty() {
            return Err(format!("no certificates in '{}'", ca_file.trim()));
        }
        roots
    };
    let builder = crate::tls_client_builder().with_root_certificates(roots);
    let config = match (client_cert_file.trim(), client_key_file.trim()) {
        ("", "") => builder.with_no_client_auth(),
        ("", _) | (_, "") => return Err("a client certificate needs both its certificate and key file".to_string()),
        (cert, key) => builder
            .with_client_auth_cert(crate::tls::load_certs(cert)?, crate::tls::load_key(key)?)
            .map_err(|e| format!("client certificate '{cert}': {e}"))?,
    };
    Ok(std::sync::Arc::new(config))
}

/// The host part of `host:port` / `[v6]:port`, for the TLS server name.
#[cfg(feature = "http2")]
fn server_name(address: &str) -> std::io::Result<rustls::pki_types::ServerName<'static>> {
    let host = address.rsplit_once(':').map_or(address, |(host, _)| host);
    let host = host.trim_start_matches('[').trim_end_matches(']');
    rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|e| std::io::Error::other(format!("{host}: {e}")))
}

#[derive(Default)]
struct Queue {
    batches: VecDeque<Vec<u8>>,
    bytes: usize,
}

/// Sends access-log batches to one syslog [`Target`].
pub struct Sender {
    target: Target,
    pri: u8,
    hostname: String,
    queue: Mutex<Queue>,
    wake: Condvar,
    connection: Mutex<Connection>,
    #[cfg(feature = "http2")]
    // `AssertUnwindSafe`: the config is only read after it's set, so a
    // panic elsewhere can't leave it half-changed.
    tls: Option<std::panic::AssertUnwindSafe<std::sync::Arc<rustls::ClientConfig>>>,
}

impl Sender {
    /// A sender for `target` with `facility`; nothing is connected or
    /// started until something is sent.
    pub fn new(target: Target, facility: u8) -> Sender {
        Sender {
            target,
            pri: facility * 8 + SEVERITY_INFO,
            hostname: hostname(),
            queue: Mutex::new(Queue::default()),
            wake: Condvar::new(),
            connection: Mutex::new(Connection::None),
            #[cfg(feature = "http2")]
            tls: None,
        }
    }

    /// The TLS settings for a `tls://` target (without them it trusts the
    /// WebPKI roots and presents no certificate).
    #[cfg(feature = "http2")]
    #[doc(hidden)]
    pub fn with_tls(mut self, config: std::sync::Arc<rustls::ClientConfig>) -> Sender {
        self.tls = Some(std::panic::AssertUnwindSafe(config));
        self
    }

    /// Queue a batch of newline-terminated lines (no network I/O here).
    pub fn enqueue(&self, lines: &[u8]) {
        if lines.is_empty() {
            return;
        }
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if queue.bytes + lines.len() > MAX_QUEUED {
            DROPPED.fetch_add(memchr::memchr_iter(b'\n', lines).count() as u64, Ordering::Relaxed);
            return;
        }
        queue.bytes += lines.len();
        queue.batches.push_back(lines.to_vec());
        drop(queue);
        self.wake.notify_one();
    }

    /// Send everything queued now, on this thread.
    pub fn send_pending(&self) {
        let batches = {
            let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            queue.bytes = 0;
            std::mem::take(&mut queue.batches)
        };
        if batches.is_empty() {
            return;
        }
        let mut connection = self.connection.lock().unwrap_or_else(|e| e.into_inner());
        let mut timestamp = String::new();
        super::iso8601_now(|now| timestamp.push_str(now));
        let pid = std::process::id();
        let lines = || batches.iter().flat_map(|b| b.split(|c| *c == b'\n')).filter(|l| !l.is_empty());
        let result = match self.target {
            Target::Tcp(_) | Target::Tls(_) => {
                let mut frames = Vec::new();
                let mut msg = Vec::new();
                for line in lines() {
                    msg.clear();
                    message(&mut msg, self.pri, &timestamp, &self.hostname, pid, line);
                    let _ = write!(frames, "{} ", msg.len());
                    frames.extend_from_slice(&msg);
                }
                // A connection that died since the last batch fails here;
                // one more try on a new one.
                self.send(&mut connection, &frames).or_else(|_| {
                    *connection = Connection::None;
                    self.send(&mut connection, &frames)
                })
            }
            _ => {
                let mut msg = Vec::new();
                let mut result = Ok(());
                for line in lines() {
                    msg.clear();
                    message(&mut msg, self.pri, &timestamp, &self.hostname, pid, line);
                    if let Err(e) = self.send(&mut connection, &msg) {
                        result = Err(e);
                        *connection = Connection::None;
                    }
                }
                result
            }
        };
        if let Err(e) = result {
            *connection = Connection::None;
            complain(&self.target, &e);
        }
    }

    /// Send one datagram, or bytes on the stream, connecting first if needed.
    fn send(&self, connection: &mut Connection, bytes: &[u8]) -> std::io::Result<()> {
        if matches!(connection, Connection::None) {
            *connection = self.connect()?;
        }
        match connection {
            Connection::None => Ok(()),
            Connection::Udp(socket) => socket.send(bytes).map(|_| ()),
            Connection::Tcp(stream) => stream.write_all(bytes),
            #[cfg(feature = "http2")]
            Connection::Tls(stream) => stream.write_all(bytes).and_then(|_| stream.flush()),
            #[cfg(unix)]
            Connection::Unix(socket) => match &self.target {
                Target::Unix(path) => socket.send_to(bytes, path).map(|_| ()),
                _ => Ok(()),
            },
        }
    }

    fn connect(&self) -> std::io::Result<Connection> {
        match &self.target {
            Target::Udp(address) => {
                let remote = std::net::ToSocketAddrs::to_socket_addrs(address.as_str())?
                    .next()
                    .ok_or_else(|| std::io::Error::other(format!("{address}: no address")))?;
                let local = if remote.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
                let socket = UdpSocket::bind(local)?;
                socket.connect(remote)?;
                Ok(Connection::Udp(socket))
            }
            Target::Tcp(address) => {
                let stream = connect_tcp(address)?;
                stream.set_write_timeout(Some(Duration::from_secs(10)))?;
                Ok(Connection::Tcp(stream))
            }
            #[cfg(feature = "http2")]
            Target::Tls(address) => {
                let config = match &self.tls {
                    Some(config) => config.0.clone(),
                    None => tls_config("", "", "").map_err(std::io::Error::other)?,
                };
                let tls = rustls::ClientConnection::new(config, server_name(address)?).map_err(std::io::Error::other)?;
                let stream = connect_tcp(address)?;
                stream.set_write_timeout(Some(Duration::from_secs(10)))?;
                // The handshake reads; a server that never answers mustn't hang the thread.
                stream.set_read_timeout(Some(Duration::from_secs(10)))?;
                let mut stream = rustls::StreamOwned::new(tls, stream);
                // Handshake now, so a refused certificate is this batch's error.
                while stream.conn.is_handshaking() {
                    stream.conn.complete_io(&mut stream.sock)?;
                }
                // Under TLS 1.3 a server refuses the client's certificate (or
                // its absence) only after the client's side of the handshake
                // is done. Wait briefly for that alert, so the refusal is this
                // batch's error rather than writes into a dead connection. A
                // syslog server sends nothing else; a session ticket is read
                // and ignored.
                stream.sock.set_read_timeout(Some(Duration::from_millis(300)))?;
                let mut probe = [0u8; 1];
                match std::io::Read::read(&mut stream, &mut probe) {
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                    Ok(0) => return Err(std::io::Error::other("the server closed the connection after the TLS handshake")),
                    Ok(_) => {}
                    Err(e) => return Err(e),
                }
                Ok(Connection::Tls(Box::new(stream)))
            }
            #[cfg(not(feature = "http2"))]
            Target::Tls(_) => Err(std::io::Error::other("tls:// syslog targets need the http2 feature")),
            #[cfg(unix)]
            Target::Unix(_) => Ok(Connection::Unix(std::os::unix::net::UnixDatagram::unbound()?)),
            #[cfg(not(unix))]
            Target::Unix(_) => Err(std::io::Error::other("unix:// syslog targets need a Unix system")),
        }
    }

    /// Send queued batches until the process ends (the `rws-syslog` thread).
    fn run(&self) {
        loop {
            {
                let queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
                let _ = self.wake.wait_timeout_while(queue, Duration::from_secs(1), |q| q.batches.is_empty());
            }
            self.send_pending();
        }
    }
}

/// At most one error line a minute.
fn complain(target: &Target, error: &std::io::Error) {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_none_or(|at| at.elapsed() >= Duration::from_secs(60)) {
        *last = Some(std::time::Instant::now());
        eprintln!("access log: syslog {target:?}: {error} (further errors within a minute aren't shown)");
    }
}

/// The configured sender, if `RWS_CONFIG_ACCESS_LOG_SYSLOG` is set; its
/// thread starts with the first call.
pub fn sender() -> Option<&'static Sender> {
    static SENDER: OnceLock<Option<Sender>> = OnceLock::new();
    let sender = SENDER.get_or_init(|| {
        let value = std::env::var(RWS_CONFIG_ACCESS_LOG_SYSLOG).unwrap_or_default();
        if value.trim().is_empty() {
            return None;
        }
        let configured = Target::parse(&value).and_then(|target| {
            let facility = parse_facility(&std::env::var(RWS_CONFIG_ACCESS_LOG_SYSLOG_FACILITY).unwrap_or_default())?;
            #[cfg(feature = "http2")]
            if matches!(target, Target::Tls(_)) {
                let read = |key: &str| std::env::var(key).unwrap_or_default();
                let tls = tls_config(
                    &read(RWS_CONFIG_ACCESS_LOG_SYSLOG_CA_FILE),
                    &read(RWS_CONFIG_ACCESS_LOG_SYSLOG_CLIENT_CERT_FILE),
                    &read(RWS_CONFIG_ACCESS_LOG_SYSLOG_CLIENT_KEY_FILE),
                )?;
                return Ok(Sender::new(target, facility).with_tls(tls));
            }
            Ok(Sender::new(target, facility))
        });
        match configured {
            Ok(sender) => Some(sender),
            Err(e) => {
                eprintln!("access log: {RWS_CONFIG_ACCESS_LOG_SYSLOG}: {e}; not sending to syslog");
                None
            }
        }
    });
    let sender = sender.as_ref()?;
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let spawned = std::thread::Builder::new().name("rws-syslog".to_string()).spawn(move || sender.run());
        if spawned.is_err() {
            eprintln!("access log: no syslog thread; lines are sent at exit only");
        }
    });
    Some(sender)
}

/// Send what is queued now, on this thread (at process exit).
pub fn flush_now() {
    if std::env::var(RWS_CONFIG_ACCESS_LOG_SYSLOG).is_ok_and(|v| !v.trim().is_empty()) {
        if let Some(sender) = sender() {
            sender.send_pending();
        }
    }
}

#[cfg(test)]
mod tests;
