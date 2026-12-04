---
title: Library Quick Start
description: Build a web app with rust-web-server as a library in five steps — cargo add, a route, an SQLite database, an HTML template and a test.
---

This page builds a small notes app with rws as a Rust library: one dependency, a typed route, a table in SQLite, an HTML page rendered with Tera, and tests that need no socket. It takes about ten minutes, most of it the first compile.

CI builds this page as written: `ci/e2e/doc_walkthrough.py` takes every file and command below, builds after each step, runs the `curl` lines against the running app and runs the tests. If a step here stops working, CI fails.

You need Rust 1.99 or newer ([rustup](https://rustup.rs)) and a C compiler (`cc`; on Debian/Ubuntu `build-essential`, on macOS the Xcode command-line tools).

## 1. Create the project

```bash
cargo new hello
cd hello
cargo add rust-web-server --features web
cargo add tokio --features rt-multi-thread,macros
cargo add serde --features derive
```

`web` is a [preset](/getting-started/installation/#presets): templates, cookies and CSRF, password hashing, the SQLite ORM, jobs and mail. The default features (HTTP/3, HTTP/2, TLS, compression) stay on.

## 2. A route

The app goes in `src/lib.rs`, so tests can build it; `src/main.rs` only serves it.

```rust title="src/lib.rs"
use rust_web_server::async_state::AsyncAppWithState;
use rust_web_server::get;
use rust_web_server::handler::Path;
use rust_web_server::prelude::*;

/// `{name}` is the path segment; `Path` hands it over as a `String`.
#[get("/hello/{name}")]
pub async fn hello(Path(name): Path<String>) -> String {
    format!("Hello, {name}!")
}

pub fn app() -> AsyncAppWithState<()> {
    App::with_async_state(()).route(hello)
}
```

```rust title="src/main.rs"
use rust_web_server::server::Server;

#[tokio::main]
async fn main() {
    let (listener, pool) = Server::setup().expect("server setup");
    Server::run_tls(listener, pool, hello::app()).await;
}
```

Run it, and from a second terminal ask for a page:

```bash
cargo run
curl http://localhost:7878/hello/rws
```

```text title="Output"
Hello, rws!
```

Without a certificate `run_tls` serves plain HTTP/1.1 on port 7878; give it `--tls-cert-file` and `--tls-key-file` and the same app answers HTTPS and HTTP/2 (run `Server::run_quic(app)` beside it for HTTP/3). Requests no route matches fall through to static files in the working directory. Stop the server with Ctrl+C.

## 3. A database

A migration creates the table:

```sql title="migrations/0001_create_notes.sql"
CREATE TABLE notes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    text TEXT NOT NULL
);
```

`#[derive(Model)]` maps a struct onto it, and `Note::repository(&db)` reads and writes rows. The handlers get the database from the app's state through `State`, and JSON bodies through `Json`:

```rust title="src/notes.rs"
use rust_web_server::error::AppError;
use rust_web_server::handler::{Json, State};
use rust_web_server::model::Repository;
use rust_web_server::{get, post, Model};
use serde::{Deserialize, Serialize};

use crate::Site;

#[derive(Clone, Debug, Serialize, Deserialize, Model)]
#[table(name = "notes")]
pub struct Note {
    #[primary_key(auto_increment)]
    pub id: i64,
    pub text: String,
}

/// The body of `POST /api/notes`. Anything else is answered `400` by `Json`.
#[derive(Deserialize)]
pub struct NewNote {
    pub text: String,
}

#[get("/api/notes")]
pub async fn list(State(site): State<Site>) -> Result<Json<Vec<Note>>, AppError> {
    let notes = Note::repository(&site.db).find_all().await.map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(Json(notes))
}

#[post("/api/notes")]
pub async fn create(State(site): State<Site>, Json(new): Json<NewNote>) -> Result<Json<Note>, AppError> {
    if new.text.trim().is_empty() {
        return Err(AppError::BadRequest("the note is empty".into()));
    }
    let note = Note { id: 0, text: new.text };
    let note = Note::repository(&site.db).save(&note).await.map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(Json(note))
}
```

The state is a `Site` holding the pool; `app` now takes the database, so a test can hand it its own:

```rust title="src/lib.rs"
pub mod notes;

use rust_web_server::async_state::AsyncAppWithState;
use rust_web_server::get;
use rust_web_server::handler::Path;
use rust_web_server::model::DbPool;
use rust_web_server::prelude::*;

/// Shared by every handler. `DbPool` is a cheap handle to the pool.
#[derive(Clone)]
pub struct Site {
    pub db: DbPool,
}

#[get("/hello/{name}")]
pub async fn hello(Path(name): Path<String>) -> String {
    format!("Hello, {name}!")
}

pub fn app(db: DbPool) -> AsyncAppWithState<Site> {
    App::with_async_state(Site { db })
        .route(hello)
        .route(notes::list)
        .route(notes::create)
}
```

`main` opens `notes.db` (created when missing) and applies the migrations that haven't run yet:

```rust title="src/main.rs"
use rust_web_server::model::DbPool;
use rust_web_server::server::Server;

#[tokio::main]
async fn main() {
    let db = DbPool::connect("sqlite:notes.db?mode=rwc").await.expect("database");
    db.migrate("migrations").await.expect("migrations");
    let (listener, pool) = Server::setup().expect("server setup");
    Server::run_tls(listener, pool, hello::app(db)).await;
}
```

```bash
cargo run
curl -X POST http://localhost:7878/api/notes -H 'Content-Type: application/json' -d '{"text":"buy milk"}'
curl http://localhost:7878/api/notes
```

```text title="Output"
{"id":1,"text":"buy milk"}
[{"id":1,"text":"buy milk"}]
```

PostgreSQL and MySQL work the same way: the `model-postgres` or `model-mysql` feature and a `postgres://…` or `mysql://…` URL. More in [Database](/database/overview/); `rws gen model` writes the model and its migration for you ([Generators](/building-apps/generators/)).

## 4. An HTML page

Templates are [Tera](/building-apps/templates/) (Jinja-like). Put them in `templates/`:

```html title="templates/notes.html"
<!doctype html>
<title>Notes</title>
<h1>Notes</h1>
<ul>
{% for note in notes %}  <li>{{ note.text }}</li>
{% else %}  <li>No notes yet.</li>
{% endfor %}</ul>
```

A handler renders it with the notes as context:

```rust title="src/pages.rs"
use rust_web_server::error::AppError;
use rust_web_server::get;
use rust_web_server::handler::State;
use rust_web_server::model::Repository;
use rust_web_server::response::Response;
use rust_web_server::template::Context;

use crate::notes::Note;
use crate::Site;

#[get("/")]
pub async fn home(State(site): State<Site>) -> Result<Response, AppError> {
    let notes = Note::repository(&site.db).find_all().await.map_err(|e| AppError::Internal(e.to_string()))?;
    let mut ctx = Context::new();
    ctx.insert("notes", &notes);
    site.pages.response("notes.html", &ctx).map_err(AppError::Internal)
}
```

The template engine goes into `Site` beside the pool, loaded once when the app is built:

```rust title="src/lib.rs"
pub mod notes;
pub mod pages;

use std::sync::Arc;

use rust_web_server::async_state::AsyncAppWithState;
use rust_web_server::get;
use rust_web_server::handler::Path;
use rust_web_server::model::DbPool;
use rust_web_server::prelude::*;
use rust_web_server::template::TeraEngine;

/// Shared by every handler. `DbPool` is a cheap handle to the pool.
#[derive(Clone)]
pub struct Site {
    pub db: DbPool,
    pub pages: Arc<TeraEngine>,
}

#[get("/hello/{name}")]
pub async fn hello(Path(name): Path<String>) -> String {
    format!("Hello, {name}!")
}

pub fn app(db: DbPool) -> AsyncAppWithState<Site> {
    let pages = TeraEngine::from_dir("templates").expect("templates");
    App::with_async_state(Site { db, pages: Arc::new(pages) })
        .route(hello)
        .route(notes::list)
        .route(notes::create)
        .route(pages::home)
}
```

```bash
cargo run
curl http://localhost:7878/
```

```text title="Output"
<!doctype html>
<title>Notes</title>
<h1>Notes</h1>
<ul>
  <li>buy milk</li>
</ul>
```

## 5. A test

`TestDb::sqlite()` is a fresh in-memory database per test with the migrations applied, and `TestClient` sends requests straight to the app, with no socket:

```rust title="tests/notes.rs"
use rust_web_server::test_client::{TestClient, TestDb};

#[tokio::test]
async fn a_note_shows_up_on_the_page() {
    let db = TestDb::sqlite().migrations("migrations").await.unwrap();
    let client = TestClient::new(hello::app(db.pool()));

    let created = client.post("/api/notes").body_json(r#"{"text":"buy milk"}"#).send_async().await;
    assert_eq!(200, created.status());

    let page = client.get("/").send_async().await;
    assert_eq!(200, page.status());
    assert!(page.body_text().contains("<li>buy milk</li>"));
}

#[tokio::test]
async fn an_empty_note_is_refused() {
    let db = TestDb::sqlite().migrations("migrations").await.unwrap();
    let client = TestClient::new(hello::app(db.pool()));

    let response = client.post("/api/notes").body_json(r#"{"text":" "}"#).send_async().await;
    assert_eq!(400, response.status());
}
```

```bash
cargo test
```

```text title="Output"
running 2 tests
test an_empty_note_is_refused ... ok
test a_note_shows_up_on_the_page ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

## Next

- [Project layout](/building-apps/project-layout/): where routes, models and tests go as the app grows; `rws gen` writes them.
- [Routing](/building-apps/routing/) and [extractors](/building-apps/extractors/): path parameters, query strings, forms, headers.
- [Error handling](/building-apps/error-handling/): `AppError` answers `application/problem+json`.
- [Auth flows](/features/auth-flows/): sign-up, login and password reset in front of the same app.
- [Starters](/getting-started/ai-agents/#start-from-a-starter): `cargo generate` a full project (API, full-stack, MCP server, operator) with this layout.
- [Docker](/deployment/docker/): ship it.
