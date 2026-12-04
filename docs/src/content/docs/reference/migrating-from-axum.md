---
title: Migrating from axum
description: Move an axum service to rust-web-server — what maps to what (routes, extractors, state, errors, middleware, tests), and an incremental port that serves the not-yet-ported axum routes from the same process.
---

An axum app and an rws app look alike: handlers are `async fn`s whose arguments are extractors, they return anything that implements `IntoResponse`, and shared state comes in through `State`. Most of a port is changing imports and how routes are registered. The differences are underneath:

- **No hyper or Tower in the request path.** rws has its own HTTP/1.1 parser, HTTP/2 server and HTTP/3 (quinn), and its own `Middleware` trait. Tower layers and services still work through the [`tower` feature](/features/tower/), which is also how you port gradually (below).
- **TLS, HTTP/3, ACME and the reverse proxy are built in.** An axum service usually runs behind nginx or Caddy for certificates; an rws one can serve HTTPS itself ([Automatic HTTPS](/features/acme/)).
- **CORS, compression, the access log, request size limits and static files are server settings**, not layers you add.

## What maps to what

| axum | rws |
|---|---|
| `Router::new().route("/todos/{id}", get(show))` | `#[get("/todos/{id}")] async fn show(…)` and `App::with_async_state(state).route(show)` |
| `axum::extract::{Path, Query, Json, Form, State}` | `rust_web_server::handler::{Path, Query, Json, Form, State}` — same shapes: `Path(id): Path<u64>`, `Query(q): Query<T>`, `Json(body): Json<T>` |
| `HeaderMap` | `handler::RequestHeaders` (`get(name)`, case-insensitive) |
| `State<AppState>` (state is `Clone`) | `State<S>` holds an `Arc<S>`; the state type must be `Clone` to serve, like axum's |
| `impl IntoResponse` | `error::IntoResponse` (`fn into_response(self) -> Response`); implemented for `Result<T, E>`, `Json<T>`, `String`, `&'static str`, `Response` and `(&StatusCodeReasonPhrase, T)` |
| `(StatusCode::CREATED, Json(t))` | `(STATUS_CODE_REASON_PHRASE.n201_created, Json(t))` |
| `Router::nest("/api", api)` | `.group("/api", \|g\| g.route(…))` — groups nest, and take guards |
| `.layer(layer)` — the **last** added runs first | `.wrap(layer)` — the **first** added runs first |
| `middleware::from_fn(f)` | `impl Middleware for …` (below) |
| `tower_http::cors::CorsLayer` | built in: `RWS_CONFIG_CORS_*` ([CORS](/features/cors-security/)) |
| `tower_http::compression::CompressionLayer` | built in: gzip, br, zstd ([Compression](/features/compression/)) |
| `tower_http::services::ServeDir` | built in: requests no route matches are served from the working directory ([Static files](/features/static-files/)) |
| `tower_http::trace::TraceLayer` | the access log is on by default; spans with `OtelLayer` ([Tracing](/features/tracing/)) |
| `tower_http::timeout::TimeoutLayer` | `TimeoutLayer`, or `with_timeout_async` for async handlers ([Timeouts](/features/timeouts/)) |
| `axum::extract::ws::WebSocketUpgrade` | `WebSocket::upgrade` / `.websocket(path, handler)` ([WebSocket](/features/websocket/)) |
| `axum::response::sse::Sse` | `sse::Sse` ([Server-Sent Events](/features/sse/)) |
| `axum::serve(listener, app)` | `Server::setup()` then `Server::run_tls(listener, pool, app)` — plain HTTP without a certificate |
| `app.oneshot(request)` in tests | `TestClient::new(app).get("/…").send()` ([Test client](/testing/test-client/)) |

## Handlers

Before, in axum:

```rust title="Before: axum"
async fn show(State(store): State<Store>, Path(id): Path<u64>) -> Result<Json<Todo>, ApiError> {
    store.get(id).map(Json).ok_or(ApiError::NotFound(id))
}

let app = Router::new().route("/todos/{id}", get(show)).with_state(store);
```

After, in rws — the method and path move onto the function:

```rust title="After: rws"
#[get("/todos/{id}")]
async fn show(State(store): State<Store>, Path(id): Path<u64>) -> Result<Json<Todo>, ApiError> {
    store.get(id).map(Json).ok_or(ApiError::NotFound(id))
}

let app = App::with_async_state(store).route(show);
```

The route attribute needs the `macros` feature (and `serde` for `Json`, `Query` and `Form`). It checks the path's parameters against the `Path` argument at compile time: `#[get("/todos/{id}")]` with `Path(todo_id)` doesn't compile. axum 0.8's `{id}` syntax works as is; `:id` does too.

## Errors

The trait has the same name and the same method; the response is built differently:

```rust title="After: rws"
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            ApiError::NotFound(id) => Response::text(STATUS_CODE_REASON_PHRASE.n404_not_found, &format!("no todo {id}")),
        }
    }
}
```

`error::AppError` has the common cases (`BadRequest`, `NotFound`, `Unauthorized`, …) and answers them as `application/problem+json` — often a port can drop its own error enum. See [Error handling](/building-apps/error-handling/).

## Middleware

An axum `from_fn` middleware is an async function given `next`. rws middleware is a type implementing `Middleware`; it is synchronous and gets the next layer as `&dyn Application`:

```rust title="Before: axum"
async fn require_key(request: Request, next: Next) -> Response {
    match request.headers().get("x-api-key") {
        Some(key) if key == "secret" => next.run(request).await,
        _ => (StatusCode::UNAUTHORIZED, "missing or wrong X-Api-Key").into_response(),
    }
}
```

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

Wrap an async app with `WithMiddleware::new(app).wrap(RequireKey)`. Order is the other way round from axum: the first `.wrap` is the outermost layer. Middleware that waits on I/O (a database, another service) is better as an async handler or a route guard, since `handle` is synchronous. Existing Tower layers can be used as they are with [`TowerLayer`](/features/tower/#tower-http-layers). Many layers are built in: rate limits, JWT and basic auth, request IDs, caching, CSRF ([Middleware](/building-apps/middleware/)).

## A port, step by step

This port keeps the axum service running while you move it: the routes ported so far are rws handlers, and the rest of the axum `Router` is mounted into the same app with the [`tower` feature](/features/tower/), so one process answers both. CI builds this section as written (`ci/e2e/doc_walkthrough.py`).

<!-- ci:walkthrough -->

### 1. Dependencies

```bash
cargo new todos
cd todos
cargo add rust-web-server --features macros,serde,tower
cargo add axum@0.8
cargo add tokio --features rt-multi-thread,macros
cargo add serde --features derive
```

`axum` stays a dependency only until the last route is ported; so does the `tower` feature.

### 2. The ported routes

The to-do API, now in rws:

```rust title="src/lib.rs"
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rust_web_server::application::Application;
use rust_web_server::async_state::AsyncAppWithState;
use rust_web_server::error::IntoResponse;
use rust_web_server::handler::{Json, Path, Query, State};
use rust_web_server::middleware::{Middleware, WithMiddleware};
use rust_web_server::prelude::*;
use rust_web_server::response::StatusCodeReasonPhrase;
use rust_web_server::{delete, get, post};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize)]
pub struct Todo {
    pub id: u64,
    pub title: String,
    pub done: bool,
}

#[derive(Deserialize)]
pub struct NewTodo {
    pub title: String,
}

/// `?done=true` or `?done=false`; no `done` lists everything.
#[derive(Deserialize)]
pub struct Filter {
    pub done: Option<bool>,
}

/// The app's state: cloned per worker, so the data sits behind an `Arc`.
#[derive(Clone, Default)]
pub struct Store {
    todos: Arc<Mutex<BTreeMap<u64, Todo>>>,
}

pub enum ApiError {
    NotFound(u64),
    Empty,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            ApiError::NotFound(id) => Response::text(STATUS_CODE_REASON_PHRASE.n404_not_found, &format!("no todo {id}")),
            ApiError::Empty => Response::text(STATUS_CODE_REASON_PHRASE.n422_unprocessable_entity, "the title is empty"),
        }
    }
}

#[get("/todos")]
pub async fn list(State(store): State<Store>, Query(filter): Query<Filter>) -> Json<Vec<Todo>> {
    let todos = store.todos.lock().unwrap();
    Json(todos.values().filter(|t| filter.done.is_none_or(|done| t.done == done)).cloned().collect())
}

#[get("/todos/{id}")]
pub async fn show(State(store): State<Store>, Path(id): Path<u64>) -> Result<Json<Todo>, ApiError> {
    store.todos.lock().unwrap().get(&id).cloned().map(Json).ok_or(ApiError::NotFound(id))
}

#[post("/todos")]
pub async fn create(State(store): State<Store>, Json(new): Json<NewTodo>) -> Result<(&'static StatusCodeReasonPhrase, Json<Todo>), ApiError> {
    if new.title.trim().is_empty() {
        return Err(ApiError::Empty);
    }
    let mut todos = store.todos.lock().unwrap();
    let id = todos.keys().next_back().map_or(1, |last| last + 1);
    let todo = Todo { id, title: new.title, done: false };
    todos.insert(id, todo.clone());
    Ok((STATUS_CODE_REASON_PHRASE.n201_created, Json(todo)))
}

#[delete("/todos/{id}")]
pub async fn remove(State(store): State<Store>, Path(id): Path<u64>) -> Result<Response, ApiError> {
    match store.todos.lock().unwrap().remove(&id) {
        Some(_) => Ok(Response::with_status(STATUS_CODE_REASON_PHRASE.n204_no_content)),
        None => Err(ApiError::NotFound(id)),
    }
}

/// `401` without `X-Api-Key: secret`.
pub struct RequireKey;

impl Middleware for RequireKey {
    fn handle(&self, request: &Request, connection: &ConnectionInfo, next: &dyn Application) -> Result<Response, String> {
        match request.header("x-api-key") {
            Some(key) if &*key.value == "secret" => next.execute(request, connection),
            _ => Ok(Response::text(STATUS_CODE_REASON_PHRASE.n401_unauthorized, "missing or wrong X-Api-Key")),
        }
    }
}

pub fn app() -> WithMiddleware<AsyncAppWithState<Store>> {
    let routes = App::with_async_state(Store::default())
        .route(list)
        .route(show)
        .route(create)
        .route(remove);
    WithMiddleware::new(routes).wrap(RequireKey)
}
```

`main` serves it, with what's left of the axum `Router` — here a `/reports` endpoint not ported yet — mounted in front of it: requests under `/reports/` go to axum, everything else to rws.

```rust title="src/main.rs"
use axum::routing::get;
use rust_web_server::server::Server;
use rust_web_server::tower::mount;

/// Still axum: ported later.
async fn report() -> &'static str {
    "0 overdue"
}

#[tokio::main]
async fn main() {
    let legacy = axum::Router::new().route("/reports/overdue", get(report));
    let app = mount("/reports/", legacy, todos::app());
    let (listener, pool) = Server::setup().expect("server setup");
    Server::run_tls(listener, pool, app).await;
}
```

```bash
cargo run
curl -X POST http://localhost:7878/todos -H 'X-Api-Key: secret' -H 'Content-Type: application/json' -d '{"title":"port the reports"}'
curl 'http://localhost:7878/todos?done=false' -H 'X-Api-Key: secret'
curl http://localhost:7878/reports/overdue
```

```text title="Output"
{"id":1,"title":"port the reports","done":false}
[{"id":1,"title":"port the reports","done":false}]
0 overdue
```

The mounted router isn't behind `RequireKey`: it keeps whatever axum layers it had. When its last route is ported, drop `mount`, the `axum` dependency and the `tower` feature.

### 3. Tests

`TestClient` replaces `tower::ServiceExt::oneshot`; it sends requests straight to the app, with no socket:

```rust title="tests/todos.rs"
use rust_web_server::test_client::TestClient;

#[test]
fn creates_and_reads_a_todo() {
    let client = TestClient::new(todos::app());

    let created = client.post("/todos").header("X-Api-Key", "secret").body_json(r#"{"title":"write docs"}"#).send();
    assert_eq!(201, created.status());

    let todo = client.get("/todos/1").header("X-Api-Key", "secret").send();
    assert_eq!(r#"{"id":1,"title":"write docs","done":false}"#, todo.body_text());
}

#[test]
fn a_missing_todo_is_404() {
    let client = TestClient::new(todos::app());
    assert_eq!(404, client.get("/todos/7").header("X-Api-Key", "secret").send().status());
}

#[test]
fn refuses_a_request_without_the_key() {
    let client = TestClient::new(todos::app());
    assert_eq!(401, client.get("/todos").send().status());
}
```

```bash
cargo test
```

<!-- /ci:walkthrough -->

## What you can drop

Once the port is done, the deployment usually gets simpler:

- **The proxy in front.** rws serves HTTPS, HTTP/2 and HTTP/3 itself, with certificates from Let's Encrypt ([Automatic HTTPS](/features/acme/)). Behind a load balancer, keep it and read the client address from `X-Forwarded-For` or the PROXY protocol ([Behind an L4 load balancer](/proxy/overview/#behind-an-l4-load-balancer-proxy-protocol)).
- **tower-http layers** for CORS, compression, static files, request IDs and timeouts: they are settings or built-in layers.
- **Health endpoints**: `/healthz` and `/readyz` are built in.

See also [rws vs axum or actix-web](/reference/compare/#rws-vs-axum-or-actix-web) and [Migrating from actix-web](/reference/migrating-from-actix/).
