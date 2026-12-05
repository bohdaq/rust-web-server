//! SIGTERM stops the `http1`-only server gracefully (18.41.0): before, the
//! sync accept loop handled only SIGINT and SIGTERM killed the process at
//! once (exit 143). A test binary of its own: the second test sends SIGTERM
//! to this process, and the server's stop can't be undone.
#![cfg(all(unix, feature = "http1", not(feature = "http2")))]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rust_web_server::app::App;
use rust_web_server::response::{Response, STATUS_CODE_REASON_PHRASE};
use rust_web_server::server::Server;
use rust_web_server::thread_pool::ThreadPool;

fn get(addr: SocketAddr, path: &str) -> Option<String> {
    let mut stream = TcpStream::connect(addr).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    stream.write_all(format!("GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n").as_bytes()).ok()?;
    let mut reply = String::new();
    let _ = stream.read_to_string(&mut reply);
    Some(reply)
}

fn status(addr: SocketAddr, path: &str) -> Option<u16> {
    get(addr, path)?.get(9..12)?.parse().ok()
}

fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn signal(pid: u32, signal: libc::c_int) {
    // SAFETY: kill(2) with a pid we own and a valid signal number.
    assert_eq!(0, unsafe { libc::kill(pid as libc::pid_t, signal) });
}

#[test]
fn the_binary_exits_0_on_sigterm_after_the_delay_and_keeps_sighup_for_reload() {
    let dir = std::env::temp_dir().join(format!("rws-sigterm-http1-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.html"), "hello").unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_rws"))
        .current_dir(&dir)
        .env("RWS_CONFIG_IP", "127.0.0.1")
        .env("RWS_CONFIG_PORT", port.to_string())
        .env("RWS_CONFIG_SHUTDOWN_DELAY_SECS", "1")
        .env("RWS_CONFIG_LOG_FORMAT", "off")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_for("/healthz", || status(addr, "/healthz") == Some(200));
    assert_eq!(Some(200), status(addr, "/readyz"));

    // SIGHUP reloads; it must not stop the server.
    signal(child.id(), libc::SIGHUP);
    std::thread::sleep(Duration::from_millis(300));
    assert!(child.try_wait().unwrap().is_none(), "SIGHUP ended the process");
    assert_eq!(Some(200), status(addr, "/healthz"));

    let sent = Instant::now();
    signal(child.id(), libc::SIGTERM);
    // Not ready at once, yet still serving during shutdown_delay_secs.
    wait_for("/readyz 503", || status(addr, "/readyz") == Some(503));
    assert_eq!(Some(200), status(addr, "/healthz"));

    let exit = loop {
        if let Some(exit) = child.try_wait().unwrap() {
            break exit;
        }
        if sent.elapsed() > Duration::from_secs(15) {
            let _ = child.kill();
            panic!("rws still running 15 s after SIGTERM");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(Some(0), exit.code(), "{exit:?}");
    assert!(sent.elapsed() >= Duration::from_millis(900), "it kept serving for the delay: {:?}", sent.elapsed());
}

#[test]
fn a_request_in_flight_at_sigterm_finishes_before_run_returns() {
    // No delay: the request is still running when the loop stops accepting,
    // so `run` returning after it shows the drain waited for it.
    std::env::set_var("RWS_CONFIG_SHUTDOWN_DELAY_SECS", "0");
    rust_web_server::server_config::invalidate();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let app = App::with_state(()).get("/slow", |_, _, _, _| {
        std::thread::sleep(Duration::from_millis(1000));
        Response::text(STATUS_CODE_REASON_PHRASE.n200_ok, "done")
    });
    let server = std::thread::spawn(move || Server::run(listener, ThreadPool::new(4), app));
    // `run` installs its handlers before `/readyz` says 200, so the SIGTERM
    // below can't kill this test process.
    wait_for("/readyz", || status(addr, "/readyz") == Some(200));

    let slow = std::thread::spawn(move || get(addr, "/slow"));
    std::thread::sleep(Duration::from_millis(200));
    let sent = Instant::now();
    signal(std::process::id(), libc::SIGTERM);

    let deadline = Instant::now() + Duration::from_secs(20);
    while !server.is_finished() {
        assert!(Instant::now() < deadline, "Server::run didn't return after SIGTERM");
        std::thread::sleep(Duration::from_millis(25));
    }
    server.join().unwrap();
    assert!(sent.elapsed() >= Duration::from_millis(600), "it waited for the handler: {:?}", sent.elapsed());
    let reply = slow.join().unwrap().expect("the slow request was answered");
    assert!(reply.starts_with("HTTP/1.1 200") && reply.ends_with("done"), "{reply}");
    assert!(TcpStream::connect(addr).is_err(), "the listener is closed");
}
