---
title: Migrating from actix-web
description: Move an actix-web service to rust-web-server — what maps to what (route macros, extractors, app data, errors, middleware, tests), and an incremental port with rws in front of the actix-web process.
---

actix-web and rws handlers read almost the same: both have `#[get("/path")]` route macros on `async fn`s, typed `Path`, `Query`, `Json` and `Form` extractors, and shared data passed in by type. What changes is mostly names, plus what rws does without extra crates:

- **TLS, HTTP/3, automatic certificates and the reverse proxy are built in.** actix-web serves TLS with certificates you bring (its `rustls` or `openssl` features); rws can order and renew them itself ([Automatic HTTPS](/features/acme/)), and serves HTTP/3.
- **CORS, compression, the access log and static files are built in**, where actix-web uses `actix-cors`, `middleware::Compress`, `middleware::Logger` and `actix-files`.
- **Middleware is a synchronous trait**, not actix's `Transform`/`Service` pair.

## What maps to what

| actix-web | rws |
|---|---|
| `#[get("/todos/{id}")] async fn show(…)` | the same: `rust_web_server::get` (`macros` feature) |
| `App::new().app_data(web::Data::new(store)).service(show)` | `App::with_async_state(store).route(show)` |
| `web::Data<Store>` | `State<Store>` (an `Arc<Store>` inside; the state type must be `Clone`) |
| `web::Path<u64>` / `path.into_inner()` | `Path(id): Path<u64>` |
| `web::Json<T>`, `web::Query<T>`, `web::Form<T>` | `Json<T>`, `Query<T>`, `Form<T>` from `rust_web_server::handler` (`serde` feature) |
| `HttpRequest` | `handler::RequestHeaders`, or a classic handler's `&Request` |
| `impl Responder` | `impl IntoResponse` (`error::IntoResponse`) |
| `HttpResponse::Ok().json(t)` | `Json(t)` |
| `HttpResponse::Created().json(t)` | `(STATUS_CODE_REASON_PHRASE.n201_created, Json(t))` |
| `HttpResponse::NoContent().finish()` | `Response::with_status(STATUS_CODE_REASON_PHRASE.n204_no_content)` |
| `impl ResponseError for MyError` | `impl IntoResponse for MyError`, and return `Result<T, MyError>` |
| `web::scope("/api").service(…)` | `.group("/api", \|g\| g.route(…))` |
| `.wrap(mw)` — the **last** registered runs first | `.wrap(layer)` — the **first** registered runs first |
| `actix_files::Files::new("/", "./static")` | built in: requests no route matches are served from the working directory ([Static files](/features/static-files/)) |
| `actix_cors::Cors` | built in: `RWS_CONFIG_CORS_*` ([CORS](/features/cors-security/)) |
| `middleware::Compress` / `middleware::Logger` | built in: compression and the access log ([Compression](/features/compression/)) |
| `HttpServer::new(…).workers(n).bind(addr)?.run()` | `Server::setup()` + `Server::run_tls(listener, pool, app)`; address from `--ip`/`--port`, threads from `TOKIO_WORKER_THREADS` |
| `.bind_rustls_0_23(addr, config)` | `--tls-cert-file`/`--tls-key-file`, or `[acme]` for automatic certificates |
| `actix_web::test::init_service` + `call_service` | `TestClient::new(app).get("/…").send()` ([Test client](/testing/test-client/)) |
| `actix-ws` | `WebSocket::upgrade` / `.websocket(path, handler)` ([WebSocket](/features/websocket/)) |

## Handlers

```rust title="Before: actix-web"
#[get("/notes/{id}")]
async fn show(path: web::Path<u64>, data: web::Data<Store>) -> Result<HttpResponse, NoteError> {
    let id = path.into_inner();
    let note = data.get(id).ok_or(NoteError::NotFound(id))?;
    Ok(HttpResponse::Ok().json(note))
}

App::new().app_data(web::Data::new(store)).service(show)
```

```rust title="After: rws"
#[get("/notes/{id}")]
async fn show(Path(id): Path<u64>, State(store): State<Store>) -> Result<Json<Note>, NoteError> {
    store.get(id).map(Json).ok_or(NoteError::NotFound(id))
}

App::with_async_state(store).route(show)
```

The route's parameters are checked against the `Path` argument at compile time. An extractor that fails answers before the handler runs, as in actix-web: `400` for a path or query that doesn't parse, `415`/`422` for a body.

## Errors

`ResponseError` becomes `IntoResponse`:

```rust title="Before: actix-web"
impl ResponseError for NoteError {
    fn error_response(&self) -> HttpResponse {
        match self {
            NoteError::NotFound(id) => HttpResponse::NotFound().body(format!("no note {id}")),
        }
    }
}
```

```rust title="After: rws"
impl IntoResponse for NoteError {
    fn into_response(self) -> Response {
        match self {
            NoteError::NotFound(id) => Response::text(STATUS_CODE_REASON_PHRASE.n404_not_found, &format!("no note {id}")),
        }
    }
}
```

`error::AppError` covers the common statuses and answers `application/problem+json` ([Error handling](/building-apps/error-handling/)).

## Middleware

An actix-web middleware is a `Transform` that builds a `Service`, or a `from_fn` closure. In rws it's one trait with one method; `next` is the rest of the stack:

```rust title="After: rws"
struct RequireKey;

impl Middleware for RequireKey {
    fn handle(&self, request: &Request, connection: &ConnectionInfo, next: &dyn Application) -> Result<Response, String> {
        match request.header("x-api-key") {
            Some(key) if &*key.value == "secret" => next.execute(request, connection),
            _ => Ok(Response::text(STATUS_CODE_REASON_PHRASE.n401_unauthorized, "missing or wrong X-Api-Key")),
        }
    }
}
```

Mind the order when you move several: actix-web runs the last `.wrap` first, rws the first. Rate limits, JWT and basic auth, request IDs, caching and CSRF are built-in layers ([Middleware](/building-apps/middleware/)).

## A port, step by step

actix-web isn't built on Tower, so its routes can't be mounted inside an rws app the way an [axum router can](/reference/migrating-from-axum/#a-port-step-by-step). Run rws in front instead: it answers the routes ported so far and forwards the rest to the actix-web process with [`ReverseProxy`](/proxy/reverse-proxy/). Move routes over one at a time; when nothing is forwarded any more, retire the old process. CI builds this section as written (`ci/e2e/doc_walkthrough.py`).

<!-- ci:walkthrough -->

### 1. Dependencies

```bash
cargo new notes
cd notes
cargo add rust-web-server --features macros,serde
cargo add tokio --features rt-multi-thread,macros
cargo add serde --features derive
```

### 2. The ported routes

The notes service, now in rws. A note is created from an HTML form (`Form`), listed as JSON with a `Query` filter, and fetched by id; everything under `/legacy/` still goes to the actix-web process, at `LEGACY_URL` (default `http://127.0.0.1:8080`):

```rust title="src/lib.rs"
use std::sync::{Arc, Mutex};

use rust_web_server::async_state::AsyncAppWithState;
use rust_web_server::error::IntoResponse;
use rust_web_server::handler::{Form, Json, Path, Query, State};
use rust_web_server::middleware::WithMiddleware;
use rust_web_server::prelude::*;
use rust_web_server::proxy::ReverseProxy;
use rust_web_server::response::StatusCodeReasonPhrase;
use rust_web_server::{get, post};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize)]
pub struct Note {
    pub id: u64,
    pub text: String,
    pub pinned: bool,
}

/// The form `<form method="post" action="/notes">` sends.
#[derive(Deserialize)]
pub struct NewNote {
    pub text: String,
    pub pinned: Option<bool>,
}

/// `?pinned=true` lists only pinned notes.
#[derive(Deserialize)]
pub struct Filter {
    pub pinned: Option<bool>,
}

/// What `web::Data<Store>` held: cloned per worker, so the data sits behind an `Arc`.
#[derive(Clone, Default)]
pub struct Store {
    notes: Arc<Mutex<Vec<Note>>>,
}

pub enum NoteError {
    NotFound(u64),
    Empty,
}

impl IntoResponse for NoteError {
    fn into_response(self) -> Response {
        match self {
            NoteError::NotFound(id) => Response::text(STATUS_CODE_REASON_PHRASE.n404_not_found, &format!("no note {id}")),
            NoteError::Empty => Response::text(STATUS_CODE_REASON_PHRASE.n422_unprocessable_entity, "the note is empty"),
        }
    }
}

#[get("/notes")]
pub async fn list(State(store): State<Store>, Query(filter): Query<Filter>) -> Json<Vec<Note>> {
    let notes = store.notes.lock().unwrap();
    Json(notes.iter().filter(|n| filter.pinned.is_none_or(|p| n.pinned == p)).cloned().collect())
}

#[get("/notes/{id}")]
pub async fn show(Path(id): Path<u64>, State(store): State<Store>) -> Result<Json<Note>, NoteError> {
    let notes = store.notes.lock().unwrap();
    notes.iter().find(|n| n.id == id).cloned().map(Json).ok_or(NoteError::NotFound(id))
}

#[post("/notes")]
pub async fn create(State(store): State<Store>, Form(new): Form<NewNote>) -> Result<(&'static StatusCodeReasonPhrase, Json<Note>), NoteError> {
    if new.text.trim().is_empty() {
        return Err(NoteError::Empty);
    }
    let mut notes = store.notes.lock().unwrap();
    let note = Note { id: notes.len() as u64 + 1, text: new.text, pinned: new.pinned.unwrap_or(false) };
    notes.push(note.clone());
    Ok((STATUS_CODE_REASON_PHRASE.n201_created, Json(note)))
}

/// The ported routes, with `/legacy/…` forwarded to the actix-web process.
pub fn app(legacy_url: &str) -> WithMiddleware<AsyncAppWithState<Store>> {
    let routes = App::with_async_state(Store::default())
        .route(list)
        .route(show)
        .route(create);
    WithMiddleware::new(routes).wrap(ReverseProxy::new([legacy_url]).path_prefix("/legacy"))
}
```

```rust title="src/main.rs"
use rust_web_server::server::Server;

#[tokio::main]
async fn main() {
    let legacy = std::env::var("LEGACY_URL").unwrap_or_else(|_| "http://127.0.0.1:8080".to_string());
    let (listener, pool) = Server::setup().expect("server setup");
    Server::run_tls(listener, pool, notes::app(&legacy)).await;
}
```

Start it on the port actix-web had, move actix-web to `LEGACY_URL`, and the clients don't notice:

```bash
cargo run
curl -X POST http://localhost:7878/notes -d 'text=ship the port&pinned=true'
curl 'http://localhost:7878/notes?pinned=true'
```

```text title="Output"
{"id":1,"text":"ship the port","pinned":true}
[{"id":1,"text":"ship the port","pinned":true}]
```

### 3. Tests

`TestClient` replaces `actix_web::test::init_service` and `call_service`; requests go straight to the app:

```rust title="tests/notes.rs"
use rust_web_server::test_client::TestClient;

#[test]
fn a_form_creates_a_note() {
    let client = TestClient::new(notes::app("http://127.0.0.1:9"));

    let created = client
        .post("/notes")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body_text("text=hello")
        .send();
    assert_eq!(201, created.status());

    let note = client.get("/notes/1").send();
    assert_eq!(r#"{"id":1,"text":"hello","pinned":false}"#, note.body_text());
}

#[test]
fn an_empty_note_is_refused() {
    let client = TestClient::new(notes::app("http://127.0.0.1:9"));
    let response = client
        .post("/notes")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body_text("text=")
        .send();
    assert_eq!(422, response.status());
}

#[test]
fn a_path_that_is_not_a_number_is_400() {
    let client = TestClient::new(notes::app("http://127.0.0.1:9"));
    assert_eq!(400, client.get("/notes/abc").send().status());
}
```

```bash
cargo test
```

<!-- /ci:walkthrough -->

When the last route is ported, remove the `ReverseProxy` layer and the old process. To keep the forwarding in configuration instead of code while you migrate, the same split works with the `rws` binary and a `[[route]]` per prefix ([Config-driven proxy](/proxy/config-driven/)).

See also [rws vs axum or actix-web](/reference/compare/#rws-vs-axum-or-actix-web) and [Migrating from axum](/reference/migrating-from-axum/).
