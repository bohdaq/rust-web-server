//! The listeners and connection loops.
//!
//! [`Server::setup`] binds the listener (and, in the `http1` build, creates the
//! thread pool); then [`Server::run`] (`http1`), `run_tls` (TLS with HTTP/2 via
//! ALPN, or plain HTTP/1.1 without a certificate), `run_quic` (HTTP/3) and
//! `run_redirect` (HTTP → HTTPS) accept connections, parse requests and hand
//! them to your [`Application`](crate::application::Application).
//! [`ConnectionInfo`] carries the client and server addresses and the TLS SNI
//! name. Examples: `src/server/example/`.

#[cfg(all(test, not(target_arch = "wasm32")))]
pub mod tests;
/// Test helpers the facade's tests use too (feature `test-support`).
#[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
#[doc(hidden)]
pub mod test_support {
    use std::cmp::min;
    use std::io::{Read, Write};

    pub struct MockTcpStream {
        pub read_data: Vec<u8>,
        pub write_data: Vec<u8>,
    }

    impl Read for MockTcpStream {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let size : usize = min(self.read_data.len(), buf.len());
            buf[..size].copy_from_slice(&self.read_data[..size]);
            Ok(size)
        }
    }

    impl Write for MockTcpStream {

        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.write_data = Vec::from(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Unpin for MockTcpStream {}
}
#[cfg(all(test, not(target_arch = "wasm32")))]
mod example;
#[cfg(feature = "http2")]
#[doc(hidden)]
pub mod http1_async;
mod chunked_decoder;
#[cfg(feature = "http2")]
#[doc(hidden)]
pub mod body_stream;
#[cfg(feature = "http2")]
pub(crate) mod body_pump;
#[cfg(feature = "http2")]
pub(crate) mod sendfile;
#[cfg(feature = "http2")]
pub mod per_core;
#[cfg(feature = "http2")]
#[doc(hidden)]
pub mod alt_svc;
#[doc(hidden)]
pub mod framing;
pub(crate) mod sync_shutdown;
pub mod proxy_protocol;
pub mod tls_tunnel;

// The TCP/thread-pool accept loop below (`Server::setup`/`run`/`process`/…) needs
// `std::net::TcpListener` and OS threads, neither available on `wasm32-wasip2`.
// `ConnectionInfo`/`Address` further down have no socket dependency and stay
// compiled on every target — see spec/WASM_SHIM.md for the guest-adapter that
// replaces this accept loop under WASI.
#[cfg(not(target_arch = "wasm32"))]
use std::io::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use std::borrow::Borrow;
#[cfg(not(target_arch = "wasm32"))]
use std::net::{IpAddr, SocketAddr, TcpListener};
#[cfg(not(target_arch = "wasm32"))]
use std::str::FromStr;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

#[cfg(not(target_arch = "wasm32"))]
use crate::request::{METHOD, Request};
#[cfg(not(target_arch = "wasm32"))]
use crate::response::{Response, STATUS_CODE_REASON_PHRASE};
#[cfg(not(target_arch = "wasm32"))]
use crate::app::App;
#[cfg(not(target_arch = "wasm32"))]
use crate::application::Application;
#[cfg(not(target_arch = "wasm32"))]
use crate::entry_point::{bootstrap, get_ip_port_thread_count, get_request_allocation_size, set_default_values};
#[cfg(not(target_arch = "wasm32"))]
use crate::header::Header;
#[cfg(not(target_arch = "wasm32"))]
use crate::log::Log;
#[cfg(not(target_arch = "wasm32"))]
use crate::symbol::SYMBOL;
#[cfg(not(target_arch = "wasm32"))]
use crate::thread_pool::ThreadPool;

#[cfg(not(target_arch = "wasm32"))]
/// Longest time from the first byte of a request head to its end (nginx's
/// `client_header_timeout`). The idle timeout alone restarts on every read,
/// so a client sending one byte every few seconds could hold a connection
/// for weeks with a 64 KiB head.
pub const REQUEST_HEAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Largest read (and write) [`Server::pipe_stream`] makes. It was 8 KiB with
/// three writes per chunk: over HTTP/1.1 a proxied 55 MB download ran at
/// 1.8 MB/s against 90 MB/s over HTTP/2.
#[doc(hidden)]
pub const PIPE_CHUNK: usize = 64 * 1024;

/// The response's `Content-Length`, when it has exactly one valid value
/// (repeats of the same value count as one). `None` for none, an invalid
/// value, or conflicting values: the body is then sent chunked.
#[cfg(not(target_arch = "wasm32"))]
fn single_content_length(response: &Response) -> Option<u64> {
    let mut found: Option<u64> = None;
    for h in response.headers.iter().filter(|h| h.name.eq_ignore_ascii_case("content-length")) {
        let value = h.value.trim();
        if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let len: u64 = value.parse().ok()?;
        match found {
            Some(prev) if prev != len => return None,
            _ => found = Some(len),
        }
    }
    found
}

pub struct Server {}
#[cfg(not(target_arch = "wasm32"))]
impl Server {
    pub fn process_request(mut stream: impl Read + Write + Unpin, peer_addr: SocketAddr) -> Vec<u8> {
        let request_allocation_size = get_request_allocation_size();
        let mut buffer = vec![0; request_allocation_size as usize];
        let boxed_read = stream.read(&mut buffer);
        if boxed_read.is_err() {
            let message = boxed_read.err().unwrap().to_string();
            eprintln!("unable to read TCP stream {}", &message);

            let raw_response = Server::bad_request_response(message);
            let boxed_stream = stream.write(raw_response.borrow());
            if boxed_stream.is_ok() {
                stream.flush().unwrap();
            };
            return raw_response;
        }

        boxed_read.unwrap();
        let request : &[u8] = &buffer;

        // let raw_request = String::from_utf8(Vec::from(request)).unwrap();
        // println!("\n\n______{}______\n\n", raw_request);


        let boxed_request = Request::parse_request(request);
        if boxed_request.is_err() {
            let message = boxed_request.err().unwrap();
            eprintln!("unable to parse request: {}", &message);

            let raw_response = Server::bad_request_response(message);
            let boxed_stream = stream.write(raw_response.borrow());
            if boxed_stream.is_ok() {
                stream.flush().unwrap();
            };
            return raw_response;
        }


        let request: Request = boxed_request.unwrap();
        let (response, request) = App::handle_request(request);


        let log_request_response = Log::combined(&request, &response, &peer_addr);
        println!("{}", log_request_response);
        let raw_response = Response::generate_response(response, request);

        let boxed_stream = stream.write(raw_response.borrow());
        if boxed_stream.is_ok() {
            stream.flush().unwrap();
        };

        raw_response
    }

    pub fn bad_request_response(message: String) -> Vec<u8> {
        let error_request = Request {
            method: METHOD.get.to_string(),
            request_uri: "".to_string(),
            http_version: "".to_string(),
            headers: vec![],
            body: Default::default(),
        };

        let (body, content_type) = crate::error::problem::from_text(STATUS_CODE_REASON_PHRASE.n400_bad_request, &message);
        let content_range = crate::range::Range::get_content_range(body, content_type.to_string());

        let header_list = Header::get_header_list(&error_request);
        let error_response: Response = Response::get_response(
            STATUS_CODE_REASON_PHRASE.n400_bad_request,
            Some(header_list),
            Some(vec![content_range])
        );

        let response = Response::generate_response(error_response, error_request);
        return response;
    }

    /// Builds a `413 Payload Too Large` raw response for a request whose declared
    /// `Content-Length` exceeds `RWS_CONFIG_MAX_BODY_SIZE_IN_BYTES`. The connection
    /// is always closed after this is sent (see [`Server::process`]) — the client's
    /// unread body bytes are still queued on the socket, so keep-alive framing
    /// can't be trusted.
    pub fn payload_too_large_response(message: String) -> Vec<u8> {
        let error_request = Request {
            method: METHOD.get.to_string(),
            request_uri: "".to_string(),
            http_version: "".to_string(),
            headers: vec![],
            body: Default::default(),
        };

        let (body, content_type) = crate::error::problem::from_text(STATUS_CODE_REASON_PHRASE.n413_payload_too_large, &message);
        let content_range = crate::range::Range::get_content_range(body, content_type.to_string());

        let mut header_list = Header::get_header_list(&error_request);
        header_list.push(Header { name: Header::_CONNECTION.into(), value: "close".into() });
        let error_response: Response = Response::get_response(
            STATUS_CODE_REASON_PHRASE.n413_payload_too_large,
            Some(header_list),
            Some(vec![content_range])
        );

        Response::generate_response(error_response, error_request)
    }

    /// Builds a `431 Request Header Fields Too Large` raw response for a
    /// request head longer than [`framing::MAX_HEAD_SIZE`]. The connection is
    /// closed after it: the rest of the oversized head is still unread.
    pub fn header_fields_too_large_response() -> Vec<u8> {
        Server::closing_error_response(
            STATUS_CODE_REASON_PHRASE.n431_request_header_fields_too_large,
            format!("431 Request Header Fields Too Large: the request head exceeds {} bytes", framing::MAX_HEAD_SIZE),
        )
    }

    /// Builds a `408 Request Timeout` raw response for a client that started
    /// a request head but didn't finish it within [`REQUEST_HEAD_TIMEOUT`].
    /// The connection is closed after it.
    pub fn request_timeout_response() -> Vec<u8> {
        Server::closing_error_response(
            STATUS_CODE_REASON_PHRASE.n408_request_timeout,
            format!("408 Request Timeout: the request head took longer than {} s", REQUEST_HEAD_TIMEOUT.as_secs()),
        )
    }

    /// A plain-text error response with `Connection: close`.
    fn closing_error_response(status: &'static crate::response::StatusCodeReasonPhrase, message: String) -> Vec<u8> {
        let error_request = Request {
            method: METHOD.get.to_string(),
            request_uri: "".to_string(),
            http_version: "".to_string(),
            headers: vec![],
            body: Default::default(),
        };

        let (body, content_type) = crate::error::problem::from_text(status, &message);
        let content_range = crate::range::Range::get_content_range(body, content_type.to_string());

        let mut header_list = Header::get_header_list(&error_request);
        header_list.push(Header { name: Header::_CONNECTION.into(), value: "close".into() });
        let error_response: Response = Response::get_response(status, Some(header_list), Some(vec![content_range]));

        Response::generate_response(error_response, error_request)
    }

    /// Builds the `100 Continue` interim response (RFC 9110 §15.2.1) — no
    /// headers, no body, just the status line. Sent immediately after parsing
    /// a request with `Expect: 100-continue`, before reading its body, so the
    /// client (which is waiting for this before it uploads the body) doesn't
    /// stall or time out. See [`Server::process`] for where this is sent from.
    pub fn continue_response() -> Vec<u8> {
        let dummy_request = Request {
            method: METHOD.get.to_string(),
            request_uri: "".to_string(),
            http_version: "".to_string(),
            headers: vec![],
            body: Default::default(),
        };
        let response = Response::get_response(STATUS_CODE_REASON_PHRASE.n100_continue, None, None);
        Response::generate_response(response, dummy_request)
    }

    /// Builds a `417 Expectation Failed` raw response for an `Expect` header
    /// value other than `100-continue` (RFC 9110 §10.1.1) — the only
    /// expectation this server understands. Sent instead of reading the
    /// request body, since the expectation can't be met either way.
    pub fn expectation_failed_response(message: String) -> Vec<u8> {
        let error_request = Request {
            method: METHOD.get.to_string(),
            request_uri: "".to_string(),
            http_version: "".to_string(),
            headers: vec![],
            body: Default::default(),
        };

        let (body, content_type) = crate::error::problem::from_text(STATUS_CODE_REASON_PHRASE.n417_expectation_failed, &message);
        let content_range = crate::range::Range::get_content_range(body, content_type.to_string());

        let mut header_list = Header::get_header_list(&error_request);
        header_list.push(Header { name: Header::_CONNECTION.into(), value: "close".into() });
        let error_response: Response = Response::get_response(
            STATUS_CODE_REASON_PHRASE.n417_expectation_failed,
            Some(header_list),
            Some(vec![content_range])
        );

        Response::generate_response(error_response, error_request)
    }

    pub fn process(stream: impl Read + Write + Unpin,
                   connection: ConnectionInfo,
                   app: impl Application) -> Result<(), String> {
        // Without an owned socket a WebSocket upgrade can't be handed over.
        Self::process_upgradable(stream, connection, app, |_| None)
    }

    /// [`Self::process`], with `split` giving an upgraded connection
    /// (`WebSocket::upgrade`) its own reader and writer — `None` when this
    /// stream can't be handed over (the upgrade is refused with a 500).
    fn process_upgradable<S: Read + Write + Unpin>(
        mut stream: S,
        connection: ConnectionInfo,
        app: impl Application,
        split: impl Fn(&mut S) -> Option<(Box<dyn Read + Send>, Box<dyn Write + Send>)>,
    ) -> Result<(), String> {

        let request_allocation_size = connection.request_size;
        let client = connection.client.clone();
        let client_addr = SocketAddr::new(IpAddr::from_str(client.ip.as_str()).unwrap(), client.port as u16);

        let max_body_size = crate::entry_point::get_max_body_size();

        // Bytes read from the connection but not consumed yet: the rest of a
        // request head, a body, or the next pipelined request.
        let mut pending: Vec<u8> = Vec::new();
        let mut read_buffer = vec![0u8; request_allocation_size as usize];

        'session: loop {
            // Read until the request head is complete — it may span several
            // reads, but must finish within REQUEST_HEAD_TIMEOUT of its first
            // byte (checked after each read; every read is itself bounded by
            // the socket's read timeout).
            let mut head_started: Option<std::time::Instant> = None;
            let head_len = loop {
                framing::skip_leading_empty_lines(&mut pending);
                match framing::scan_head(&pending) {
                    framing::HeadScan::Complete(n) => break Some(n),
                    framing::HeadScan::TooLarge => {
                        let _ = stream.write_all(&Server::header_fields_too_large_response());
                        let _ = stream.flush();
                        return Err("request head too large".to_string());
                    }
                    framing::HeadScan::Incomplete => {}
                }
                if !pending.is_empty() && head_started.is_none() {
                    head_started = Some(std::time::Instant::now());
                }
                match stream.read(&mut read_buffer) {
                    // timeout or client closed — normal end of keep-alive session
                    Ok(0) | Err(_) => break None,
                    Ok(n) => pending.extend_from_slice(&read_buffer[..n]),
                }
                let started = *head_started.get_or_insert_with(std::time::Instant::now);
                if started.elapsed() > REQUEST_HEAD_TIMEOUT && framing::scan_head(&pending) == framing::HeadScan::Incomplete {
                    let _ = stream.write_all(&Server::request_timeout_response());
                    let _ = stream.flush();
                    return Err("request head timed out".to_string());
                }
            };
            let Some(head_len) = head_len else { break };

            let parsed = Request::parse(&pending[..head_len])
                .and_then(|request| framing::validate_head(&pending[..head_len], &request).map(|_| request))
                .and_then(|request| framing::body_framing(&request).map(|f| (request, f)));
            pending.drain(..head_len);
            let (mut request, body_framing) = match parsed {
                Ok(parsed) => parsed,
                Err(message) => {
                    let _ = stream.write_all(&Server::bad_request_response(message.clone()));
                    let _ = stream.flush();
                    return Err(message);
                }
            };

            // RFC 9110 §10.1.1 `Expect` — the only expectation this server
            // understands is `100-continue`; anything else fails fast with a
            // final status instead of reading a body we can't act on.
            let expects_continue = match request.header(Header::_EXPECT) {
                Some(h) if h.value.trim().eq_ignore_ascii_case("100-continue") => true,
                Some(h) => {
                    let raw_response = Server::expectation_failed_response(format!(
                        "417 Expectation Failed: unsupported Expect value '{}'", h.value.trim()
                    ));
                    let _ = stream.write_all(&raw_response);
                    let _ = stream.flush();
                    break;
                }
                None => false,
            };

            match body_framing {
                framing::BodyFraming::None => {}
                framing::BodyFraming::Length(declared_len) => {
                    if max_body_size > 0 && declared_len > max_body_size {
                        let raw_response = Server::payload_too_large_response(format!(
                            "413 Payload Too Large: declared Content-Length {} exceeds the {} byte limit",
                            declared_len, max_body_size
                        ));
                        let _ = stream.write_all(&raw_response);
                        let _ = stream.flush();
                        break;
                    }

                    // Tell the client to go ahead and send the body now, before we
                    // block waiting for it below.
                    if expects_continue && (pending.len() as u64) < declared_len {
                        if stream.write_all(&Server::continue_response()).and_then(|_| stream.flush()).is_err() {
                            break;
                        }
                    }

                    while (pending.len() as u64) < declared_len {
                        match stream.read(&mut read_buffer) {
                            Ok(0) | Err(_) => break 'session, // closed or stalled mid-body
                            Ok(k) => pending.extend_from_slice(&read_buffer[..k]),
                        }
                    }
                    request.body = pending.drain(..declared_len as usize).collect::<Vec<u8>>().into();
                }
                framing::BodyFraming::Chunked => {
                    if expects_continue && pending.is_empty() {
                        if stream.write_all(&Server::continue_response()).and_then(|_| stream.flush()).is_err() {
                            break;
                        }
                    }

                    let mut decoder = framing::ChunkedBody::new(max_body_size);
                    loop {
                        match decoder.feed(&pending) {
                            Ok((consumed, done)) => {
                                pending.drain(..consumed);
                                if done { break; }
                            }
                            Err(framing::ChunkError::TooLarge) => {
                                let raw_response = Server::payload_too_large_response(format!(
                                    "413 Payload Too Large: chunked body exceeds the {} byte limit", max_body_size
                                ));
                                let _ = stream.write_all(&raw_response);
                                let _ = stream.flush();
                                break 'session;
                            }
                            Err(framing::ChunkError::Malformed(message)) => {
                                let _ = stream.write_all(&Server::bad_request_response(message.clone()));
                                let _ = stream.flush();
                                return Err(message);
                            }
                        }
                        match stream.read(&mut read_buffer) {
                            Ok(0) | Err(_) => break 'session,
                            Ok(k) => pending.extend_from_slice(&read_buffer[..k]),
                        }
                    }
                    request.body = decoder.body.into();
                }
            }

            // After the accept loop has stopped, a connection closes after
            // this response rather than wait for another request.
            let keep_alive = framing::keep_alive(&request) && !sync_shutdown::stopping();

            // Counted until the response is written: a graceful shutdown
            // waits for it (`sync_shutdown::drain`).
            let _in_flight = crate::metrics::InFlight::start();
            let started = std::time::Instant::now();
            // The handler runs on this thread, which owns the socket: its
            // `103`s are written once it returns, before the response.
            let result = if crate::early_hints::http1_wanted(&request) {
                let hints: std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>> = Default::default();
                let queue = std::sync::Arc::clone(&hints);
                let sink = crate::early_hints::Sink::new(move |links| queue.lock().unwrap_or_else(|e| e.into_inner()).push(links));
                let result = crate::early_hints::with_sink(Some(sink), || app.execute(&request, &connection));
                for links in std::mem::take(&mut *hints.lock().unwrap_or_else(|e| e.into_inner())) {
                    if stream.write_all(&crate::early_hints::http1_head(&links)).is_err() {
                        return Err("client closed the connection".to_string());
                    }
                }
                result
            } else {
                app.execute(&request, &connection)
            };
            let mut response = match result {
                Ok(r) => r,
                Err(message) => {
                    crate::metrics::http::observe(&request.method, 400, false, &request.http_version, started);
                    crate::metrics::hosts::observe_request(&request, 400);
                    let raw_response = Server::bad_request_response(message.clone());
                    let boxed_stream = stream.write(raw_response.borrow());
                    if boxed_stream.is_ok() { stream.flush().unwrap(); }
                    return Err(message);
                }
            };

            crate::metrics::record_request();
            crate::metrics::http::observe(&request.method, response.status_code, false, &request.http_version, started);
            crate::metrics::hosts::observe_request(&request, response.status_code);
            // A WebSocket upgrade: send the 101, then the connection is the
            // handler's, on a thread of its own.
            if let Some(upgrade) = crate::websocket::take_upgrade(&mut response) {
                let Some((reader, writer)) = split(&mut stream) else {
                    let _ = stream.write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    let _ = stream.flush();
                    return Err("WebSocket upgrade on a connection that can't be handed over".to_string());
                };
                Log::log_served(&request, &mut response, &client_addr);
                stream.write_all(&crate::websocket::upgrade_head(&response)).and_then(|_| stream.flush()).map_err(|e| e.to_string())?;
                let reader = std::io::Cursor::new(std::mem::take(&mut pending)).chain(reader);
                std::thread::spawn(move || upgrade.run(Box::new(reader), writer));
                return Ok(());
            }
            crate::compression::apply_compression(&request, &mut response);
            response.drop_content_for_status();

            response.headers.push(Header {
                name: Header::_CONNECTION.into(),
                value: if keep_alive { "keep-alive".into() } else { "close".into() },
            });

            Log::log_served(&request, &mut response, &client_addr);

            if let Some(reader) = response.stream_pipe.take() {
                if let Err(e) = Server::pipe_stream(&mut stream, response, request, reader) {
                    return Err(e);
                }
            } else if let Some(ref filepath) = response.stream_file.clone() {
                if let Err(e) = Server::write_chunked_file(&mut stream, response, request, filepath) {
                    return Err(e);
                }
            } else {
                let raw_response = Response::generate_response(response, request);
                // write_all: a single write() may accept only part of a large response.
                if let Err(e) = stream.write_all(raw_response.borrow()) {
                    return Err(e.to_string());
                }
                stream.flush().unwrap();
            }

            if !keep_alive { break; }
        }

        Ok(())
    }

    /// Streams a file to `stream` using HTTP/1.1 chunked transfer encoding.
    /// The response headers are written first, then the file is read and written in 64 KB chunks.
    #[doc(hidden)]
    pub fn write_chunked_file(
        stream: &mut impl Write,
        response: Response,
        request: Request,
        filepath: &str,
    ) -> Result<(), String> {
        use std::fs::File;
        use std::io::Read as _;

        let (head, chunked) = Server::stream_file_head(response);
        stream.write_all(&head).map_err(|e| e.to_string())?;

        if request.method != METHOD.head {
            let mut file = File::open(filepath).map_err(|e| e.to_string())?;
            let mut buf = vec![0u8; 65536];
            loop {
                let n = file.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 { break; }
                if chunked {
                    // chunk header: hex size + CRLF
                    stream.write_all(format!("{:x}\r\n", n).as_bytes()).map_err(|e| e.to_string())?;
                    stream.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                    stream.write_all(b"\r\n").map_err(|e| e.to_string())?;
                } else {
                    stream.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                }
            }
            if chunked {
                // terminal chunk
                stream.write_all(b"0\r\n\r\n").map_err(|e| e.to_string())?;
            }
        }

        stream.flush().map_err(|e| e.to_string())
    }

    /// The status line and headers of a `stream_file` response, and whether
    /// its body is sent chunked. With a known Content-Length (static files
    /// set it) the body goes out as-is; Transfer-Encoding: chunked is only
    /// for an unknown length. Sending both is forbidden (RFC 9112 §6.1) —
    /// mismatched handling of the two by intermediaries is how request
    /// smuggling happens.
    #[doc(hidden)]
    pub fn stream_file_head(mut response: Response) -> (Vec<u8>, bool) {
        let chunked = !response.headers.iter().any(|h| h.name.eq_ignore_ascii_case(Header::_CONTENT_LENGTH));
        if chunked {
            response.headers.push(Header {
                name: Header::_TRANSFER_ENCODING.into(),
                value: "chunked".into(),
            });
        }

        // build status line + headers (no body)
        let status = [
            response.http_version.clone(),
            response.status_code.to_string(),
            Header::single_line(&response.reason_phrase).into_owned(),
        ].join(SYMBOL.whitespace);

        let mut headers_str = SYMBOL.new_line_carriage_return.to_string();
        for header in &response.headers {
            headers_str.push_str(&Header::single_line(&header.name));
            headers_str.push_str(Header::NAME_VALUE_SEPARATOR);
            headers_str.push_str(&Header::single_line(&header.value));
            headers_str.push_str(SYMBOL.new_line_carriage_return);
        }
        let head = format!("{}{}{}", status, headers_str, SYMBOL.new_line_carriage_return);
        (head.into_bytes(), chunked)
    }

    /// Streams a `Read` source to `stream` over HTTP/1.1.
    ///
    /// Called when `response.stream_pipe` is set (proxy passthrough for SSE, AI token
    /// streams, and large downloads). The framing follows the response's headers:
    /// - `Transfer-Encoding: chunked` (a chunked upstream): decoded and framed again, so
    ///   the body ends at the upstream's last chunk, not when its connection closes;
    /// - one valid `Content-Length` (a large upstream download): kept, and exactly that
    ///   many bytes are copied, so the client can tell a complete body from a cut one;
    /// - neither (SSE, a pipe of unknown length): wrapped in chunked framing here.
    ///
    /// A read error, or a body shorter than its `Content-Length`, returns `Err` without
    /// ending the body (no terminating chunk), and the caller closes the connection:
    /// the client sees a broken transfer, never a truncated body that looks complete.
    /// Reads are up to [`PIPE_CHUNK`] bytes and each becomes one write.
    #[doc(hidden)]
    pub fn pipe_stream(
        stream: &mut impl Write,
        mut response: Response,
        request: Request,
        mut reader: Box<dyn std::io::Read + Send>,
    ) -> Result<(), String> {
        let backend_is_chunked = response.headers.iter().any(|h| {
            h.name.eq_ignore_ascii_case("transfer-encoding")
                && h.value.to_lowercase().contains("chunked")
        });
        let declared_length = if backend_is_chunked { None } else { single_content_length(&response) };

        response.headers.retain(|h| !h.name.eq_ignore_ascii_case("content-length"));
        if let Some(len) = declared_length {
            response.headers.push(Header { name: Header::_CONTENT_LENGTH.into(), value: len.to_string().into() });
        } else if !backend_is_chunked {
            response.headers.push(Header {
                name: Header::_TRANSFER_ENCODING.into(),
                value: "chunked".into(),
            });
        }

        let status = [
            response.http_version.clone(),
            response.status_code.to_string(),
            Header::single_line(&response.reason_phrase).into_owned(),
        ].join(SYMBOL.whitespace);

        let mut head = format!("{}\r\n", status);
        for header in &response.headers {
            head.push_str(&Header::single_line(&header.name));
            head.push_str(Header::NAME_VALUE_SEPARATOR);
            head.push_str(&Header::single_line(&header.value));
            head.push_str(SYMBOL.new_line_carriage_return);
        }
        head.push_str(SYMBOL.new_line_carriage_return);
        stream.write_all(head.as_bytes()).map_err(|e| e.to_string())?;

        if request.method != METHOD.head {
            // Room for a chunk-size line in front and the CRLF behind, so a
            // re-encoded chunk is one write too.
            const FRAME_ROOM: usize = 16;
            let mut buf = vec![0u8; FRAME_ROOM + PIPE_CHUNK + 2];
            let read_failed = |e: std::io::Error| format!("upstream body read failed: {}", e);
            if backend_is_chunked {
                // Copying the raw frames read past the last chunk into the
                // upstream's idle keep-alive connection, until its read
                // timeout: decode (which stops at the last chunk), frame again
                // below. Upstream trailers are not forwarded over HTTP/1.1.
                reader = Box::new(chunked_decoder::ChunkedDecoder::new(reader));
            }
            if let Some(len) = declared_length {
                // Known length: copy exactly that many bytes, unframed.
                let mut remaining = len;
                while remaining > 0 {
                    let want = remaining.min(PIPE_CHUNK as u64) as usize;
                    let n = reader.read(&mut buf[..want]).map_err(read_failed)?;
                    if n == 0 {
                        return Err(format!("upstream body ended after {} of {} bytes", len - remaining, len));
                    }
                    stream.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                    remaining -= n as u64;
                }
            } else {
                // Re-encode: wrap the raw byte stream in chunked framing so
                // the client receives each fragment as it arrives (SSE).
                loop {
                    let n = reader.read(&mut buf[FRAME_ROOM..FRAME_ROOM + PIPE_CHUNK]).map_err(read_failed)?;
                    if n == 0 {
                        break;
                    }
                    let size_line = format!("{:x}\r\n", n);
                    let start = FRAME_ROOM - size_line.len();
                    buf[start..FRAME_ROOM].copy_from_slice(size_line.as_bytes());
                    let end = FRAME_ROOM + n;
                    buf[end..end + 2].copy_from_slice(b"\r\n");
                    stream.write_all(&buf[start..end + 2]).map_err(|e| e.to_string())?;
                    stream.flush().map_err(|e| e.to_string())?;
                }
                stream.write_all(b"0\r\n\r\n").map_err(|e| e.to_string())?;
            }
        }

        stream.flush().map_err(|e| e.to_string())
    }

    /// Reads configuration (IP, port, thread count, TLS paths) from the layered config system
    /// and returns a bound `TcpListener` and a sized `ThreadPool`. Call once at startup.
    pub fn setup() -> Result<(TcpListener, ThreadPool), String> {
        let verbose = crate::entry_point::verbose();
        if verbose {
            let info = Log::info("Rust Web Server");
            println!("{}", info);
            // Not the whole usage text on every start (it was ~150 lines ahead
            // of the lines that matter); `rws --help` prints it.
            println!("Every setting: rws --help, or https://rws8.tech/docs/configuration/env-vars/\n");
            println!("RWS Configuration Start: \n");
        }

        set_default_values();
        bootstrap();

        #[cfg(feature = "secrets")]
        crate::secrets::resolve_env_vars().map_err(|e| e.to_string())?;

        if verbose {
            println!("\nRWS Configuration End\n\n");
        }


        let (ip, port, thread_count) = get_ip_port_thread_count();


        let mut ip_readable = ip.to_string();

        if ip.contains(":") {
            ip_readable = [SYMBOL.opening_square_bracket, &ip, SYMBOL.closing_square_bracket].join("");
        }

        let bind_addr = [ip_readable, SYMBOL.colon.to_string(), port.to_string()].join(SYMBOL.empty_string);

        let protocol = if tls_expected() { "https" } else { "http" };

        crate::entry_point::note(&format!("Setting up {}://{}...", protocol, bind_addr));

        // A socket systemd passed (socket activation), else our own.
        #[cfg(all(unix, any(feature = "http1", feature = "http2")))]
        let inherited = bind_addr.parse::<std::net::SocketAddr>().ok().and_then(|addr| crate::systemd::tcp(addr, Some(protocol)));
        #[cfg(not(all(unix, any(feature = "http1", feature = "http2"))))]
        let inherited: Option<TcpListener> = None;
        let boxed_listener = match inherited {
            Some(listener) => Ok(listener),
            None => TcpListener::bind(&bind_addr),
        };
        if let Err(e) = &boxed_listener {
            return Err(bind_error_message(&bind_addr, e));
        }

        let listener = boxed_listener.unwrap();
        let pool = ThreadPool::new(thread_count as usize);

        if verbose {
            let server_url_thread_count = Log::server_url_thread_count(protocol, &bind_addr, thread_count);
            println!("{}", server_url_thread_count);
        } else {
            print!("{}", startup_summary(protocol, &ip, port));
        }

        Ok((listener, pool))
    }

    /// Accepts TCP connections in a loop and dispatches each to the thread pool.
    ///
    /// When built with the `http1` feature, SIGTERM and SIGINT (Ctrl+C) stop
    /// the server gracefully, as in the async builds (since 18.41.0 for
    /// SIGTERM): after a SIGTERM `/readyz` answers `503` at once while the loop
    /// keeps accepting for `shutdown_delay_secs`; then it stops accepting and
    /// waits up to `shutdown_timeout_secs` for handlers that are still running
    /// before returning. SIGINT skips the delay and the wait. Idle keep-alive
    /// connections don't hold it up; open ones get `Connection: close` on
    /// their next response. SIGHUP reloads the configuration.
    ///
    /// For TLS/HTTP2/HTTP3 use [`Server::run_tls`].
    pub fn run(listener: TcpListener,
               pool: ThreadPool,
               app: impl Application + Send + 'static + Clone) {
        #[cfg(feature = "http1")]
        {
            use std::sync::atomic::Ordering;
            use sync_shutdown::{Shutdown, Signal, Step};

            // Handlers first: a SIGTERM that arrives once `/readyz` says 200
            // must find them in place.
            sync_shutdown::install();
            crate::config_reload::install_sighup_handler();
            mark_serving();
            if let Err(e) = listener.set_nonblocking(true) {
                eprintln!("unable to set non-blocking listener: {}", e);
            }

            let config = crate::server_config::ServerConfig::current();
            let mut shutdown = Shutdown::new(Duration::from_secs(config.shutdown_delay_secs));
            let timeout = Duration::from_secs(config.shutdown_timeout_secs);
            let stopped_by = loop {
                match shutdown.step(sync_shutdown::received(), std::time::Instant::now()) {
                    Step::Serve => {}
                    Step::NotReady(delay) => {
                        crate::metrics::SERVER_READY.store(false, Ordering::SeqCst);
                        #[cfg(unix)]
                        crate::systemd::stopping();
                        println!("SIGTERM: not ready; draining in {} s (shutdown_delay_secs)", delay.as_secs());
                    }
                    Step::Stop(signal) => break Some(signal),
                }
                if crate::config_reload::RELOAD_REQUESTED
                    .compare_exchange(true, false, Ordering::SeqCst, Ordering::Relaxed)
                    .is_ok()
                {
                    crate::config_reload::reload();
                }
                match listener.accept() {
                    Ok((stream, peer_addr)) => {
                        // The listener is non-blocking; connections must not be.
                        let _ = stream.set_nonblocking(false);
                        Server::dispatch_connection(stream, peer_addr, &pool, app.clone());
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(e) => {
                        eprintln!("accept error: {}", e);
                        break None;
                    }
                }
            };

            drop(listener);
            sync_shutdown::set_stopping();
            crate::metrics::SERVER_READY.store(false, Ordering::SeqCst);
            #[cfg(unix)]
            crate::systemd::stopping();
            match stopped_by {
                Some(Signal::Interrupt) => println!("\nShutting down gracefully (SIGINT)."),
                Some(Signal::Terminate) => {
                    println!("\nShutting down gracefully (SIGTERM).");
                    sync_shutdown::drain(timeout);
                }
                None => {
                    sync_shutdown::drain(timeout);
                }
            }
            // Not `pool.join()`: a worker waiting on an idle keep-alive
            // connection would hold the exit up for its 30 s read timeout.
            // Dropping the pool detaches its workers; they end with the process.
            drop(pool);
            println!("Server stopped");
        }

        #[cfg(not(feature = "http1"))]
        {
            mark_serving();
            for boxed_stream in listener.incoming() {
                match boxed_stream {
                    Err(e) => {
                        eprintln!("unable to get TCP stream: {}", e);
                        return;
                    }
                    Ok(stream) => {
                        let peer_addr = match stream.peer_addr() {
                            Ok(a) => a,
                            Err(e) => {
                                eprintln!("unable to read peer addr: {}", e);
                                return;
                            }
                        };
                        Server::dispatch_connection(stream, peer_addr, &pool, app.clone());
                    }
                }
            }
        }
    }

    fn dispatch_connection(
        stream: std::net::TcpStream,
        peer_addr: std::net::SocketAddr,
        pool: &ThreadPool,
        app: impl Application + Send + 'static + Clone,
    ) {
        print!("Connection established, ");
        if let Ok(local) = stream.local_addr() {
            print!("local addr: {}", local);
        }
        println!(", peer addr: {}", peer_addr);

        let (server_ip, server_port, _thread_count) = get_ip_port_thread_count();
        let connection = ConnectionInfo {
            client: Address {
                ip: peer_addr.ip().to_string(),
                port: peer_addr.port() as i32,
            },
            server: Address {
                ip: server_ip,
                port: server_port,
            },
            request_size: get_request_allocation_size(),
            sni_hostname: None,
            tls: false,
        };

        if let Err(e) = stream.set_read_timeout(Some(Duration::from_secs(30))) {
            eprintln!("failed to set read timeout: {}", e);
        }

        pool.execute(move || {
            let mut stream = stream;
            let mut connection = connection;
            if proxy_protocol::enabled() {
                // Read on the worker: a slow load balancer mustn't hold the accept loop.
                match proxy_protocol::read_blocking(&mut stream) {
                    Ok(Some(source)) => {
                        connection.client = Address { ip: source.ip().to_string(), port: source.port() as i32 };
                    }
                    Ok(None) => {}
                    Err(e) => {
                        eprintln!("PROXY protocol header from {}: {}", peer_addr, e);
                        return;
                    }
                }
            }
            crate::metrics::connection_open();
            let result = Server::process_upgradable(stream, connection, app, |stream| {
                let reader = stream.try_clone().ok()?;
                let writer = stream.try_clone().ok()?;
                // The 30 s request read timeout doesn't apply to a WebSocket.
                let _ = reader.set_read_timeout(None);
                Some((Box::new(reader) as Box<dyn Read + Send>, Box::new(writer) as Box<dyn Write + Send>))
            });
            crate::metrics::connection_close();
            if let Err(msg) = result {
                crate::metrics::record_error();
                eprintln!("{}", msg);
            }
        });
    }

}

/// Network context for the current connection, passed into every [`Controller`](crate::controller::Controller).
#[derive(Clone)]
pub struct ConnectionInfo {
    /// Client (peer) address.
    pub client: Address,
    /// Server (local) address.
    pub server: Address,
    /// Bytes allocated for reading the request.
    pub request_size: i64,
    /// SNI hostname sent by the client during the TLS handshake, if any.
    /// `None` for plain-HTTP connections or when the client omits SNI.
    pub sni_hostname: Option<String>,
    /// The client connected over TLS (HTTPS, HTTP/2 over TLS, HTTP/3).
    /// Proxies send it on as `X-Forwarded-Proto` (18.9.0).
    pub tls: bool,
}

impl Default for ConnectionInfo {
    /// Unknown addresses (`0.0.0.0:0`), no SNI, not TLS: for building one
    /// with `..Default::default()` in tests and adapters.
    fn default() -> Self {
        let unknown = Address { ip: "0.0.0.0".to_string(), port: 0 };
        ConnectionInfo { client: unknown.clone(), server: unknown, request_size: 0, sni_hostname: None, tls: false }
    }
}

/// IP address and port pair.
#[derive(Clone)]
pub struct Address {
    pub ip: String,
    pub port: i32
}

impl ConnectionInfo {
    /// A connection from `client` to `server`; plain (not TLS), no SNI, the
    /// default request allocation size. Set `tls`/`sni_hostname` after.
    pub fn new(client: Address, server: Address) -> Self {
        ConnectionInfo { client, server, request_size: 0, sni_hostname: None, tls: false }
    }

    /// Parse the client address into a [`std::net::SocketAddr`], if the stored
    /// IP and port are valid. Returns `None` if parsing fails.
    pub fn peer_addr(&self) -> Option<std::net::SocketAddr> {
        self.client.to_socket_addr()
    }
}

impl Address {
    /// Parse this address into a [`std::net::SocketAddr`]. Returns `None` if
    /// the IP string or port value cannot be converted.
    pub fn to_socket_addr(&self) -> Option<std::net::SocketAddr> {
        let ip: std::net::IpAddr = self.ip.parse().ok()?;
        let port = u16::try_from(self.port).ok()?;
        Some(std::net::SocketAddr::new(ip, port))
    }
}

/// One accepted TLS connection: handshake (bounded by
/// `TLS_HANDSHAKE_TIMEOUT`), then HTTP/2 or HTTP/1.1 by ALPN.
#[cfg(feature = "http2")]
#[doc(hidden)]
pub async fn serve_tls_connection(
    mut tcp_stream: tokio::net::TcpStream,
    peer_addr: std::net::SocketAddr,
    acceptor: tokio_rustls::TlsAcceptor,
    app: impl Application + Send + 'static + Clone,
) {
    let _ = tcp_stream.set_nodelay(true);
    let Some(peer_addr) = client_address(&mut tcp_stream, peer_addr).await else { return };
    let timed_out = || std::io::Error::from(std::io::ErrorKind::TimedOut);
    let handshake = async {
        if let Some(acme) = crate::tls::acme_hooks().filter(|acme| (acme.on_demand_enabled)()) {
            // On-demand TLS: read the ClientHello, get a certificate for
            // its name if it should have one (bounded by
            // `on_demand::HANDSHAKE_WAIT`), then finish the handshake.
            let lazy = tokio_rustls::LazyConfigAcceptor::new(rustls::server::Acceptor::default(), tcp_stream);
            let start = tokio::time::timeout(http1_async::TLS_HANDSHAKE_TIMEOUT, lazy).await.map_err(|_| timed_out())??;
            let hello = start.client_hello();
            let name = hello.server_name().filter(|_| !(acme.is_challenge)(&hello)).map(str::to_string);
            if let Some(name) = name {
                (acme.on_demand_ensure)(&name).await;
            }
            let finish = start.into_stream(acceptor.config().clone());
            return tokio::time::timeout(http1_async::TLS_HANDSHAKE_TIMEOUT, finish).await.map_err(|_| timed_out())?;
        }
        tokio::time::timeout(http1_async::TLS_HANDSHAKE_TIMEOUT, acceptor.accept(tcp_stream)).await.map_err(|_| timed_out())?
    };
    match handshake.await {
        Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {} // client never finished the handshake
        // A client that hangs up mid-handshake — a port scanner, a probe
        // reading only the certificate, a browser cancelling a speculative
        // connection — is not a server error (#70): counted, printed only
        // with --verbose.
        Err(e) if client_hung_up(&e) => {
            crate::metrics::tls::record_handshake_failure();
            if crate::entry_point::verbose() {
                eprintln!("TLS handshake from {peer_addr} ended by the client: {e}");
            }
        }
        Err(e) => {
            crate::metrics::tls::record_handshake_failure();
            eprintln!("TLS handshake with {peer_addr} failed: {}", e)
        }
        Ok(tls_stream) => {
            let server_conn = tls_stream.get_ref().1;
            crate::metrics::tls::record_rustls(server_conn);
            let sni = server_conn.server_name().map(|s| s.to_string());
            let protocol = server_conn.alpn_protocol().map(|p| p.to_vec());

            // A name configured as a TLS tunnel (`tls_tunnels`) is not HTTP:
            // its bytes go to the tunnel's local target, whatever ALPN said
            // (a TLS-ALPN-01 validation excepted).
            if protocol.as_deref() != Some(crate::tls::ACME_TLS_ALPN) {
                if let Some(target) = tls_tunnel::target(sni.as_deref()) {
                    return tls_tunnel::run(tls_stream, target, peer_addr).await;
                }
            }

            match protocol.as_deref() {
                // A TLS-ALPN-01 validation: the handshake was the answer.
                Some(crate::tls::ACME_TLS_ALPN) => {}
                Some(b"h2") => {
                    if let Err(e) = crate::h2_server::handle_connection(tls_stream, peer_addr, sni, app).await {
                        eprintln!("H2 connection error: {}", e);
                    }
                }
                _ => {
                    crate::metrics::connection_open();
                    let result = http1_async::serve(tls_stream, peer_addr, sni, true, app).await;
                    crate::metrics::connection_close();
                    if let Err(e) = result {
                        crate::metrics::record_error();
                        eprintln!("H1 TLS error: {}", e);
                    }
                }
            }
        }
    }
}

/// One accepted plain-HTTP connection.
#[cfg(feature = "http2")]
#[doc(hidden)]
pub async fn serve_plain_connection(
    tcp_stream: tokio::net::TcpStream,
    peer_addr: std::net::SocketAddr,
    app: impl Application + Send + 'static + Clone,
) {
    // Head and body go out as separate writes: don't let Nagle hold the
    // body back waiting for an ACK.
    let mut tcp_stream = tcp_stream;
    let _ = tcp_stream.set_nodelay(true);
    let Some(peer_addr) = client_address(&mut tcp_stream, peer_addr).await else { return };
    if starts_with_h2_preface(&tcp_stream).await {
        if let Err(e) = crate::h2_server::serve(tcp_stream, peer_addr, None, false, app).await {
            eprintln!("H2C connection error: {}", e);
        }
        return;
    }
    crate::metrics::connection_open();
    let result = http1_async::serve(tcp_stream, peer_addr, None, false, app).await;
    crate::metrics::connection_close();
    if let Err(e) = result {
        crate::metrics::record_error();
        eprintln!("{}", e);
    }
}

/// The client's address: the peer's, or with `proxy_protocol = true` the one
/// in the PROXY protocol header the connection starts with. `None`: no valid
/// header (in time) — close the connection.
#[cfg(feature = "http2")]
async fn client_address(tcp_stream: &mut tokio::net::TcpStream, peer_addr: std::net::SocketAddr) -> Option<std::net::SocketAddr> {
    if !proxy_protocol::enabled() {
        return Some(peer_addr);
    }
    match tokio::time::timeout(http1_async::TLS_HANDSHAKE_TIMEOUT, proxy_protocol::read_async(tcp_stream)).await {
        Ok(Ok(source)) => Some(source.unwrap_or(peer_addr)),
        Ok(Err(e)) => {
            eprintln!("PROXY protocol header from {}: {}", peer_addr, e);
            None
        }
        Err(_) => None,
    }
}

/// Whether a plain connection opens with the HTTP/2 connection preface —
/// cleartext HTTP/2 with prior knowledge (h2c), as `grpcurl -plaintext` and
/// gRPC clients without TLS speak it. Looks without consuming; an HTTP/1.1
/// request differs within its first two bytes.
#[cfg(feature = "http2")]
async fn starts_with_h2_preface(tcp_stream: &tokio::net::TcpStream) -> bool {
    const PREFACE: &[u8; 24] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
    let mut seen = [0u8; 24];
    let deadline = tokio::time::Instant::now() + http1_async::READ_TIMEOUT;
    loop {
        let n = match tokio::time::timeout_at(deadline, tcp_stream.peek(&mut seen)).await {
            Ok(Ok(n)) => n,
            _ => return false,
        };
        if n == 0 || seen[..n] != PREFACE[..n] {
            return false;
        }
        if n == PREFACE.len() {
            return true;
        }
        // A preface arriving in pieces: look again shortly.
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
}

/// An accept error (e.g. out of file descriptors): report it and back off
/// briefly instead of ending the loop.
#[cfg(feature = "http2")]
async fn accept_backoff(e: std::io::Error) {
    eprintln!("TCP accept error: {}", e);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
}

/// Set once by [`request_shutdown`]; every receiver sees it, however late.
#[cfg(feature = "http2")]
fn shutdown_requests() -> &'static tokio::sync::watch::Sender<bool> {
    static REQUESTS: std::sync::OnceLock<tokio::sync::watch::Sender<bool>> = std::sync::OnceLock::new();
    REQUESTS.get_or_init(|| tokio::sync::watch::channel(false).0)
}

/// Shut the server down gracefully, as SIGTERM does — for hosts that stop a
/// process some other way (a Windows service's Stop control). The accept
/// loops of `run_tls`, `run_plain`, `run_quic` and `run_redirect` end.
#[cfg(feature = "http2")]
pub fn request_shutdown() {
    shutdown_requests().send_replace(true);
}

/// Resolves when SIGTERM is received (Unix) or [`request_shutdown`] is
/// called. Enables a single `select!` branch to handle both, beside Ctrl+C.
///
/// After a SIGTERM (since 18.27.0) `/readyz` answers `503` at once, but this
/// resolves only `shutdown_delay_secs` later: the accept loops keep serving
/// while the load balancer notices and takes the pod out, then drain. The
/// deadline is shared, so a loop's `select!` dropping and re-creating this
/// future (on every accepted connection) keeps the same one.
#[cfg(feature = "http2")]
async fn sigterm() {
    static DEADLINE: std::sync::OnceLock<tokio::time::Instant> = std::sync::OnceLock::new();
    if let Some(deadline) = DEADLINE.get() {
        return tokio::time::sleep_until(*deadline).await;
    }
    if terminate_or_requested().await {
        let delay = std::time::Duration::from_secs(crate::server_config::ServerConfig::current().shutdown_delay_secs);
        let mut first = false;
        let deadline = *DEADLINE.get_or_init(|| {
            first = true;
            tokio::time::Instant::now() + delay
        });
        crate::metrics::SERVER_READY.store(false, std::sync::atomic::Ordering::SeqCst);
        #[cfg(unix)]
        crate::systemd::stopping();
        if first && !delay.is_zero() {
            println!("SIGTERM: not ready; draining in {} s (shutdown_delay_secs)", delay.as_secs());
        }
        tokio::time::sleep_until(deadline).await;
    } else {
        #[cfg(unix)]
        crate::systemd::stopping();
    }
}

/// `/readyz` answers `200` (with its checks passing) from here on: the
/// accept loops call it as they start (18.35.0). Before, only the `rws`
/// binary set it, so a library app's `/readyz` answered `503` for good.
fn mark_serving() {
    crate::metrics::SERVER_READY.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Wait until no request is being handled (`metrics::REQUESTS_IN_FLIGHT`),
/// at most `shutdown_timeout_secs` (18.35.0). The accept loops call it
/// after they stop accepting, so handlers that started finish before the
/// process exits. Returns how many were still running at the deadline.
#[cfg(feature = "http2")]
pub async fn drain_requests() -> i64 {
    let timeout = std::time::Duration::from_secs(crate::server_config::ServerConfig::current().shutdown_timeout_secs);
    drain_requests_within(timeout).await
}

#[cfg(feature = "http2")]
pub(crate) async fn drain_requests_within(timeout: std::time::Duration) -> i64 {
    use std::sync::atomic::Ordering;
    let deadline = tokio::time::Instant::now() + timeout;
    let mut announced = false;
    loop {
        let running = crate::metrics::REQUESTS_IN_FLIGHT.load(Ordering::SeqCst);
        if running <= 0 {
            return 0;
        }
        if tokio::time::Instant::now() >= deadline {
            eprintln!("Shutdown: {running} request(s) still running after {} s (shutdown_timeout_secs)", timeout.as_secs());
            return running;
        }
        if !announced {
            println!("Shutdown: waiting for {running} request(s) to finish");
            announced = true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

/// `true` for a SIGTERM, `false` for [`request_shutdown`] (no delay: no load
/// balancer is waiting on that path).
#[cfg(feature = "http2")]
async fn terminate_or_requested() -> bool {
    let requested = async {
        let mut requests = shutdown_requests().subscribe();
        let _ = requests.wait_for(|stop| *stop).await;
    };
    #[cfg(unix)]
    {
        if let Ok(mut s) = tokio::signal::unix::signal(
            tokio::signal::unix::SignalKind::terminate()
        ) {
            tokio::select! {
                _ = s.recv() => true,
                _ = requested => false,
            }
        } else {
            requested.await;
            false
        }
    }
    #[cfg(not(unix))]
    {
        requested.await;
        false
    }
}

/// Returns a stream that fires on each SIGHUP on Unix; never fires elsewhere.
#[cfg(feature = "http2")]
async fn sighup() {
    #[cfg(unix)]
    {
        if let Ok(mut s) = tokio::signal::unix::signal(
            tokio::signal::unix::SignalKind::hangup()
        ) {
            crate::config_reload::note_sighup_handled();
            s.recv().await;
        } else {
            std::future::pending::<()>().await
        }
    }
    #[cfg(not(unix))]
    std::future::pending::<()>().await
}

/// Bind `port` for both IPv4 and IPv6 when `ip` is the wildcard `0.0.0.0`
/// (otherwise just `ip`). Let's Encrypt validates HTTP-01 over IPv6 when a
/// domain has an AAAA record, so a v4-only challenge/redirect listener fails
/// validation on dual-stack hosts. On Linux/macOS `[::]` already accepts
/// IPv4 too and the second bind reports "address in use", which is fine; on
/// Windows (`IPV6_V6ONLY` by default) both binds succeed.
#[cfg(feature = "http2")]
#[doc(hidden)]
pub async fn bind_all_families(ip: &str, port: u16) -> Result<Vec<tokio::net::TcpListener>, String> {
    use tokio::net::TcpListener;
    #[cfg(unix)]
    {
        let wanted = if ip.contains(':') { format!("[{ip}]:{port}") } else { format!("{ip}:{port}") };
        if let Some(listener) = wanted.parse().ok().and_then(|addr| crate::systemd::tcp(addr, Some("redirect"))) {
            listener.set_nonblocking(true).map_err(|e| e.to_string())?;
            return TcpListener::from_std(listener).map(|l| vec![l]).map_err(|e| e.to_string());
        }
    }
    if ip != "0.0.0.0" {
        let addr = if ip.contains(':') { format!("[{ip}]:{port}") } else { format!("{ip}:{port}") };
        return TcpListener::bind(&addr).await.map(|l| vec![l]).map_err(|e| format!("{addr}: {e}"));
    }
    let mut listeners = Vec::new();
    let mut errors = Vec::new();
    for addr in [format!("[::]:{port}"), format!("0.0.0.0:{port}")] {
        match TcpListener::bind(&addr).await {
            Ok(l) => listeners.push(l),
            Err(e) => errors.push(format!("{addr}: {e}")),
        }
    }
    if listeners.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(listeners)
}

#[cfg(feature = "http2")]
impl Server {
    pub async fn run_tls(
        listener: TcpListener,
        pool: ThreadPool,
        app: impl Application + Send + 'static + Clone,
    ) {
        use crate::tls::create_tls_acceptor_from_vhosts;

        let cert_path = std::env::var(crate::entry_point::Config::RWS_CONFIG_TLS_CERT_FILE)
            .unwrap_or_default();
        let key_path = std::env::var(crate::entry_point::Config::RWS_CONFIG_TLS_KEY_FILE)
            .unwrap_or_default();

        if cert_path.is_empty() || key_path.is_empty() {
            println!("No TLS certificate configured — serving plain HTTP/1.1.");
            drop(pool);
            Server::run_plain(listener, app).await;
            return;
        }

        let vhosts = crate::entry_point::get_virtual_hosts();
        let mut tls_acceptor = match create_tls_acceptor_from_vhosts(&vhosts, &cert_path, &key_path) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("TLS setup failed: {}", e);
                return;
            }
        };
        mark_serving();
        // From now on this listener answers TLS-ALPN-01 challenges itself.
        if let Some(acme) = crate::tls::acme_hooks() {
            (acme.note_tls_listener)();
        }

        #[cfg(unix)]
        if per_core::enabled() {
            println!("Listening for TLS connections (HTTP/1.1 + HTTP/2), per-core runtimes...");
            let (acceptor_tx, acceptor_rx) = tokio::sync::watch::channel(tls_acceptor);
            let accept_loop = move |listener: tokio::net::TcpListener, mut stop: tokio::sync::watch::Receiver<bool>| {
                let app = app.clone();
                let acceptor_rx = acceptor_rx.clone();
                async move {
                    loop {
                        tokio::select! {
                            result = listener.accept() => match result {
                                Ok((tcp_stream, peer_addr)) => {
                                    let acceptor = acceptor_rx.borrow().clone();
                                    tokio::spawn(serve_tls_connection(tcp_stream, peer_addr, acceptor, app.clone()));
                                }
                                Err(e) => accept_backoff(e).await,
                            },
                            _ = per_core::stopped(&mut stop) => {
                                drain_requests().await;
                                break;
                            }
                        }
                    }
                }
            };
            Server::run_per_core(listener, accept_loop, move || {
                let vhosts = crate::entry_point::get_virtual_hosts();
                if let Ok(new_acceptor) = create_tls_acceptor_from_vhosts(&vhosts, &cert_path, &key_path) {
                    let _ = acceptor_tx.send(new_acceptor);
                    println!("[TLS] Certificates reloaded ({} virtual hosts).", vhosts.len());
                }
            })
            .await;
            return;
        }

        listener
            .set_nonblocking(true)
            .expect("failed to set TCP listener to non-blocking");
        let tokio_listener = tokio::net::TcpListener::from_std(listener)
            .expect("failed to convert TCP listener to tokio");

        println!("Listening for TLS connections (HTTP/1.1 + HTTP/2)...");

        loop {
            tokio::select! {
                result = tokio_listener.accept() => {
                    match result {
                        Ok((tcp_stream, peer_addr)) => {
                            tokio::spawn(serve_tls_connection(tcp_stream, peer_addr, tls_acceptor.clone(), app.clone()));
                        }
                        Err(e) => eprintln!("TCP accept error: {}", e),
                    }
                }
                _ = tokio::signal::ctrl_c() => {
                    crate::metrics::SERVER_READY.store(false, std::sync::atomic::Ordering::SeqCst);
                    println!("\nShutting down gracefully (SIGINT).");
                    break;
                }
                _ = sigterm() => {
                    crate::metrics::SERVER_READY.store(false, std::sync::atomic::Ordering::SeqCst);
                    println!("\nShutting down gracefully (SIGTERM).");
                    drain_requests().await;
                    break;
                }
                _ = sighup() => {
                    crate::config_reload::reload();
                    let vhosts = crate::entry_point::get_virtual_hosts();
                    if let Ok(new_acceptor) = create_tls_acceptor_from_vhosts(&vhosts, &cert_path, &key_path) {
                        tls_acceptor = new_acceptor;
                        println!("[TLS] Certificates reloaded ({} virtual hosts).", vhosts.len());
                    }
                }
            }
        }
    }

    /// Plain-HTTP accept loop of the async builds (used by `run_tls` when no
    /// certificate is configured): one tokio task per connection via
    /// `http1_async::serve`, so idle or slow clients can't exhaust a thread
    /// pool. An accept error (e.g. out of file descriptors) backs off briefly
    /// and keeps serving instead of ending the loop.
    pub async fn run_plain(listener: TcpListener, app: impl Application + Send + 'static + Clone) {
        mark_serving();
        #[cfg(unix)]
        if per_core::enabled() {
            let accept_loop = move |listener: tokio::net::TcpListener, mut stop: tokio::sync::watch::Receiver<bool>| {
                let app = app.clone();
                async move {
                    loop {
                        tokio::select! {
                            result = listener.accept() => match result {
                                Ok((tcp_stream, peer_addr)) => {
                                    tokio::spawn(serve_plain_connection(tcp_stream, peer_addr, app.clone()));
                                }
                                Err(e) => accept_backoff(e).await,
                            },
                            _ = per_core::stopped(&mut stop) => {
                                drain_requests().await;
                                break;
                            }
                        }
                    }
                }
            };
            Server::run_per_core(listener, accept_loop, || {}).await;
            return;
        }

        listener
            .set_nonblocking(true)
            .expect("failed to set TCP listener to non-blocking");
        let tokio_listener = tokio::net::TcpListener::from_std(listener)
            .expect("failed to convert TCP listener to tokio");

        loop {
            tokio::select! {
                result = tokio_listener.accept() => {
                    match result {
                        Ok((tcp_stream, peer_addr)) => {
                            tokio::spawn(serve_plain_connection(tcp_stream, peer_addr, app.clone()));
                        }
                        Err(e) => accept_backoff(e).await,
                    }
                }
                _ = tokio::signal::ctrl_c() => {
                    crate::metrics::SERVER_READY.store(false, std::sync::atomic::Ordering::SeqCst);
                    println!("\nShutting down gracefully (SIGINT).");
                    break;
                }
                _ = sigterm() => {
                    crate::metrics::SERVER_READY.store(false, std::sync::atomic::Ordering::SeqCst);
                    println!("\nShutting down gracefully (SIGTERM).");
                    drain_requests().await;
                    break;
                }
                _ = sighup() => {
                    crate::config_reload::reload();
                }
            }
        }
    }

    /// Per-core mode of `run_tls`/`run_plain` ([`per_core`]): rebinds
    /// `listener`'s address as one `SO_REUSEPORT` socket per runtime, runs
    /// `accept_loop` on each, and handles the signals here — SIGINT/SIGTERM
    /// stop every loop, SIGHUP reloads the config and calls `on_reload`.
    #[cfg(unix)]
    async fn run_per_core<F, Fut>(listener: TcpListener, accept_loop: F, on_reload: impl Fn())
    where
        F: Fn(tokio::net::TcpListener, tokio::sync::watch::Receiver<bool>) -> Fut + Send + Clone + 'static,
        Fut: std::future::Future<Output = ()>,
    {
        let addr = match listener.local_addr() {
            Ok(a) => a,
            Err(e) => return eprintln!("per-core runtimes: {}", e),
        };
        // The setup listener has no SO_REUSEPORT, so it can't share the port.
        drop(listener);
        let count = per_core::runtime_count();
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let handles = per_core::spawn(addr, count, stop_rx, accept_loop);
        println!("Started {} per-core runtimes on {}.", handles.len(), addr);

        loop {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {
                    crate::metrics::SERVER_READY.store(false, std::sync::atomic::Ordering::SeqCst);
                    println!("\nShutting down gracefully (SIGINT).");
                    break;
                }
                _ = sigterm() => {
                    crate::metrics::SERVER_READY.store(false, std::sync::atomic::Ordering::SeqCst);
                    println!("\nShutting down gracefully (SIGTERM).");
                    break;
                }
                _ = sighup() => {
                    crate::config_reload::reload();
                    on_reload();
                }
            }
        }
        let _ = stop_tx.send(true);
        let _ = tokio::task::spawn_blocking(move || {
            for h in handles {
                let _ = h.join();
            }
        })
        .await;
    }

    /// Binds a plain-HTTP listener on the port in `RWS_CONFIG_HTTP_REDIRECT_PORT` and sends
    /// `301 Moved Permanently` to the HTTPS equivalent of every incoming URL.
    /// Returns immediately if TLS is not configured or the redirect port is not set.
    pub async fn run_redirect() {
        use std::env;

        let cert_path = env::var(crate::entry_point::Config::RWS_CONFIG_TLS_CERT_FILE)
            .unwrap_or_default();
        if cert_path.is_empty() {
            return;
        }

        let redirect_port_str = env::var(crate::entry_point::Config::RWS_CONFIG_HTTP_REDIRECT_PORT)
            .unwrap_or_default();
        if redirect_port_str.is_empty() {
            return;
        }

        let redirect_port: u16 = match redirect_port_str.parse() {
            Ok(p) => p,
            Err(_) => {
                eprintln!("Invalid RWS_CONFIG_HTTP_REDIRECT_PORT: {}", redirect_port_str);
                return;
            }
        };

        let (server_ip, server_port, _) = get_ip_port_thread_count();
        let listeners = match bind_all_families(&server_ip, redirect_port).await {
            Ok(l) => l,
            Err(e) => {
                eprintln!("HTTP redirect listener error on port {}: {}", redirect_port, e);
                return;
            }
        };

        println!("HTTP→HTTPS redirect listening on http://{}:{}", server_ip, redirect_port);
        if let Some(acme) = crate::tls::acme_hooks() {
            (acme.note_redirect_listener)(redirect_port);
        }

        for listener in listeners {
            tokio::spawn(async move {
                loop {
                    match listener.accept().await {
                        Ok((stream, _peer)) => {
                            tokio::spawn(Server::handle_redirect_connection(stream, server_port));
                        }
                        Err(e) => eprintln!("HTTP redirect accept error: {}", e),
                    }
                }
            });
        }

        loop {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {
                    println!("\nShutting down HTTP redirect listener (SIGINT).");
                    break;
                }
                _ = sigterm() => {
                    println!("\nShutting down HTTP redirect listener (SIGTERM).");
                    break;
                }
                _ = sighup() => {
                    crate::config_reload::reload();
                }
            }
        }
    }

    /// One redirect-listener connection: answer a pending ACME HTTP-01
    /// challenge, or `301` to the HTTPS equivalent of the requested URL.
    #[doc(hidden)]
    pub async fn handle_redirect_connection(mut stream: tokio::net::TcpStream, https_port: i32) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut buf = vec![0u8; 4096];
        let n = match stream.read(&mut buf).await {
            Ok(n) => n,
            Err(_) => return,
        };
        let text = String::from_utf8_lossy(&buf[..n]);

        let uri = text.lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or("/")
            .to_string();

        // ACME HTTP-01 challenges must be answered over
        // plain HTTP, not redirected.
        let challenge = match crate::tls::acme_hooks() {
            Some(acme) => (acme.http_challenge)(&uri).await,
            None => None,
        };
        if let Some(challenge) = challenge {
            let _ = stream.write_all(challenge.as_bytes()).await;
            return;
        }

        let host_header = text.lines()
            .find(|l| l.to_lowercase().starts_with("host:"))
            .map(|l| l[5..].trim().to_string());

        let location = match host_header {
            Some(h) => {
                // strip existing port from Host header
                let h_no_port = if h.starts_with('[') {
                    // IPv6: [::1] or [::1]:port
                    h.find(']')
                        .map(|i| h[..=i].to_string())
                        .unwrap_or(h.clone())
                } else {
                    h.rfind(':')
                        .map(|i| h[..i].to_string())
                        .unwrap_or(h.clone())
                };
                if https_port == 443 {
                    format!("https://{}{}", h_no_port, uri)
                } else {
                    format!("https://{}:{}{}", h_no_port, https_port, uri)
                }
            }
            None => format!("https://localhost:{}{}", https_port, uri),
        };

        let response = format!(
            "HTTP/1.1 301 Moved Permanently\r\nLocation: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            location
        );
        let _ = stream.write_all(response.as_bytes()).await;
    }

}

#[cfg(feature = "http3")]
impl Server {
    pub async fn run_quic(
        app: impl Application + Send + 'static + Clone,
    ) {
        use crate::tls::create_quinn_server_config_from_vhosts;
        use crate::h3_handler;

        let cert_path = std::env::var(crate::entry_point::Config::RWS_CONFIG_TLS_CERT_FILE)
            .unwrap_or_default();
        let key_path = std::env::var(crate::entry_point::Config::RWS_CONFIG_TLS_KEY_FILE)
            .unwrap_or_default();

        if cert_path.is_empty() || key_path.is_empty() {
            return;
        }

        let vhosts = crate::entry_point::get_virtual_hosts();
        let server_config = match create_quinn_server_config_from_vhosts(&vhosts, &cert_path, &key_path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("QUIC TLS setup failed: {}", e);
                return;
            }
        };

        let (server_ip, server_port, _) = get_ip_port_thread_count();
        let bind_addr = format!("{}:{}", server_ip, server_port);
        let addr: std::net::SocketAddr = match bind_addr.parse() {
            Ok(a) => a,
            Err(e) => {
                eprintln!("Invalid QUIC bind address '{}': {}", bind_addr, e);
                return;
            }
        };

        // A UDP socket systemd passed, else bind one.
        #[cfg(unix)]
        let inherited = crate::systemd::udp(addr, Some("quic"));
        #[cfg(not(unix))]
        let inherited: Option<std::net::UdpSocket> = None;
        let endpoint = match inherited {
            Some(socket) => quinn::Endpoint::new(quinn::EndpointConfig::default(), Some(server_config), socket, std::sync::Arc::new(quinn::TokioRuntime)),
            None => quinn::Endpoint::server(server_config, addr),
        };
        let endpoint = match endpoint {
            Ok(e) => e,
            Err(e) => {
                eprintln!("QUIC endpoint error: {}", e);
                return;
            }
        };

        println!("Listening for QUIC/HTTP3 on UDP {}:{}", server_ip, server_port);
        // HTTP/1.1 and HTTP/2 responses over TLS advertise it from here on (#77).
        alt_svc::note_h3_listening(endpoint.local_addr().map(|a| a.port()).unwrap_or(server_port as u16));

        loop {
            tokio::select! {
                maybe = endpoint.accept() => {
                    match maybe {
                        Some(incoming) => {
                            let app = app.clone();
                            tokio::spawn(async move {
                                match incoming.await {
                                    Ok(conn) => {
                                        let peer_addr = conn.remote_address();
                                        if let Err(e) = h3_handler::handle_connection(conn, peer_addr, app).await {
                                            eprintln!("{}", e);
                                        }
                                    }
                                    // A client that gives up during the QUIC handshake (#78).
                                    Err(e) if h3_handler::quic_closed_normally(&e) => {
                                        if crate::entry_point::verbose() {
                                            eprintln!("QUIC handshake ended by the client: {e}");
                                        }
                                    }
                                    Err(e) => eprintln!("QUIC connection error: {}", e),
                                }
                            });
                        }
                        None => break,
                    }
                }
                _ = tokio::signal::ctrl_c() => {
                    crate::metrics::SERVER_READY.store(false, std::sync::atomic::Ordering::SeqCst);
                    println!("\nShutting down QUIC (SIGINT).");
                    endpoint.close(0u32.into(), b"shutdown");
                    break;
                }
                _ = sigterm() => {
                    crate::metrics::SERVER_READY.store(false, std::sync::atomic::Ordering::SeqCst);
                    println!("\nShutting down QUIC (SIGTERM).");
                    drain_requests().await;
                    endpoint.close(0u32.into(), b"shutdown");
                    break;
                }
                _ = sighup() => {
                    crate::config_reload::reload();
                }
            }
        }
        alt_svc::note_h3_stopped();
    }
}




/// Whether a TLS handshake error is the client hanging up (#70): the
/// connection reset, aborted or closed before the handshake finished. A
/// refused handshake (no shared protocol or cipher, a bad client
/// certificate) is a rustls error of another kind and stays an error.
#[cfg(feature = "http2")]
pub(crate) fn client_hung_up(e: &std::io::Error) -> bool {
    use std::io::ErrorKind;
    matches!(
        e.kind(),
        ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof | ErrorKind::NotConnected
    )
}

/// The message for a listener that can't be bound: one line naming the
/// address and what to do, instead of a panic (18.37.0).
pub fn bind_error_message(bind_addr: &str, e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::AddrInUse => format!(
            "rws: {bind_addr} is already in use: another program (or another rws) listens there.\n\
             Stop it, or pick another port: rws --port=8080 (or port = 8080 in rws.config.toml)."
        ),
        std::io::ErrorKind::PermissionDenied => format!(
            "rws: no permission to listen on {bind_addr}: ports below 1024 need root or CAP_NET_BIND_SERVICE.\n\
             Pick a port from 1024 up: rws --port=8080."
        ),
        std::io::ErrorKind::AddrNotAvailable => format!(
            "rws: {bind_addr} is not an address of this machine. Use --ip=0.0.0.0 (all interfaces) or --ip=127.0.0.1."
        ),
        _ => format!("rws: unable to listen on {bind_addr}: {e}"),
    }
}

/// Whether the server will serve TLS on its listener, known before the
/// certificate exists (#60): `setup` binds and prints the banner before
/// `tls = "internal"` issues its certificate and before ACME provisions one,
/// so a configured certificate file alone isn't enough to tell.
fn tls_expected() -> bool {
    if !cfg!(feature = "http2") {
        return false;
    }
    let configured = |name: &str| std::env::var(name).is_ok_and(|v| !v.trim().is_empty());
    configured(crate::entry_point::Config::RWS_CONFIG_TLS_CERT_FILE)
        || tls_internal_expected()
        || (cfg!(feature = "acme") && configured(crate::entry_point::Config::RWS_CONFIG_ACME_DOMAINS))
}

#[cfg(feature = "http2")]
fn tls_internal_expected() -> bool {
    crate::tls::internal::enabled()
}

#[cfg(not(feature = "http2"))]
fn tls_internal_expected() -> bool {
    false
}

/// The first ACME domain that is a host name (not a `*.` wildcard), for the
/// banner's URL; empty without ACME (or in a build without it).
fn acme_banner_domain() -> String {
    if !cfg!(feature = "acme") {
        return String::new();
    }
    std::env::var(crate::entry_point::Config::RWS_CONFIG_ACME_DOMAINS)
        .unwrap_or_default()
        .split(',')
        .map(|d| d.trim().trim_matches(|c| c == '"' || c == '\'' || c == '[' || c == ']').trim())
        .find(|d| !d.is_empty() && !d.starts_with('*'))
        .unwrap_or_default()
        .to_string()
}

/// The URL the banner prints (#60): the scheme the listener speaks, the
/// first ACME domain when there is one (else `localhost` for all
/// interfaces, else the address), and the port unless it is the scheme's
/// default — so it works when clicked or copied.
fn banner_url(protocol: &str, ip: &str, port: i32) -> String {
    let all = ip == "0.0.0.0" || ip == "::";
    let domain = if protocol == "https" { acme_banner_domain() } else { String::new() };
    let host = if !domain.is_empty() {
        domain
    } else if all {
        "localhost".to_string()
    } else if ip.contains(':') {
        format!("[{ip}]")
    } else {
        ip.to_string()
    };
    let default_port = (protocol == "https" && port == 443) || (protocol == "http" && port == 80);
    if default_port { format!("{protocol}://{host}") } else { format!("{protocol}://{host}:{port}") }
}

/// The few lines a start prints without `--verbose`: version, where the
/// configuration came from, what is served and where.
pub fn startup_summary(protocol: &str, ip: &str, port: i32) -> String {
    let config = match crate::entry_point::config_source() {
        Some(path) => format!("config {path}"),
        None => "no rws.config.toml: defaults, environment and flags".to_string(),
    };
    let proxy = std::env::var("RWS_CONFIG_FILE").is_ok() || crate::entry_point::config_source().is_some_and(|p| {
        std::fs::read_to_string(p).is_ok_and(|c| c.contains("[[route]]") || c.contains("[[upstream]]"))
    });
    let dir = crate::app::controller::static_resource::working_directory().to_string();
    let serving = if proxy { "reverse proxy (routes from the config)".to_string() } else { format!("files from {dir}") };
    let all = ip == "0.0.0.0" || ip == "::";
    let mut out = format!("rws {} · {config}\nServing {serving}\n", env!("CARGO_PKG_VERSION"));
    out.push_str(&format!("Server is up and running at: {}\n", banner_url(protocol, ip, port)));
    if all {
        out.push_str(&format!("  Listening on all interfaces ({ip}:{port}): other machines on the network can reach it.\n"));
        if !proxy && crate::server_config::ServerConfig::current().directory_listing {
            out.push_str("  Directory listing is on, so they can browse this folder. Local only: --ip=127.0.0.1; no listing: directory_listing = false.\n");
        }
    }
    out.push_str("Ctrl+C stops it · --verbose prints every setting\n");
    out
}
