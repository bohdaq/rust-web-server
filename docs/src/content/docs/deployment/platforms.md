---
title: Fly.io, Cloud Run, Railway, Render
description: Ship an app built on the rws library to a hosting platform — one Dockerfile, and the config file each platform reads.
---

An app built on the library (the [Library Quick Start](/getting-started/library-quick-start/), a [starter](/getting-started/ai-agents/#start-from-a-starter)) is one binary plus the files it reads at run time: templates, migrations, static files. One Dockerfile builds it into an image every platform below runs. The `rws` server itself already has an image, `bohdaq/rws` — see [Docker](/deployment/docker/).

Every platform sets `PORT` to the port it sends traffic to, and rws listens there when `RWS_CONFIG_PORT` isn't set (since 18.41.0; `RWS_CONFIG_PORT`, the config file and `--port` still win). The platforms also end TLS for you: the app serves plain HTTP inside the container, and needs no certificate.

<!-- ci:walkthrough -->

## The Dockerfile

### A project to ship

Any app works the same way; this one has a single route:

```bash
cargo new hello
cd hello
cargo add rust-web-server --features web
cargo add tokio --features macros,rt-multi-thread
```

```rust title="src/lib.rs"
use rust_web_server::async_state::AsyncAppWithState;
use rust_web_server::get;
use rust_web_server::handler::Path;
use rust_web_server::prelude::*;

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

### The image

Put this `Dockerfile` next to `Cargo.toml`. It needs no edits for another app: it builds whatever binary the package has, and copies `templates/`, `migrations/` and `static/` when they exist.

```dockerfile title="Dockerfile"
# syntax=docker/dockerfile:1
FROM rust:1.99-bookworm AS build
WORKDIR /src
COPY . .
# The cache mounts keep crates and compiled dependencies between builds.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo install --locked --path . --root /out --target-dir /src/target \
 && mv /out/bin/* /out/server \
 && mkdir -p /out/app \
 && for dir in templates migrations static; do \
      if [ -d "$dir" ]; then cp -r "$dir" /out/app/; fi; \
    done

# Distroless: glibc and CA certificates, no shell, runs as a non-root user.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /out/server /usr/local/bin/server
WORKDIR /app
COPY --from=build /out/app /app
ENV PORT=8080
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/server"]
```

```text title=".dockerignore"
target
.git
*.db
```

Build it and run it:

```bash
docker build -t hello .
docker run -d -p 8080:8080 hello
curl http://localhost:8080/hello/rws
curl http://localhost:8080/healthz
```

```text title="Output"
Hello, rws!
OK
```

<!-- /ci:walkthrough -->

A few things the image decides for you:

- **The working directory is served.** Requests no route matches fall through to static files in `/app`, so the image puts only `templates/`, `migrations/` and `static/` there, and the binary in `/usr/local/bin`. Keep anything private out of those three directories.
- **`/app` is read-only for the app** (it belongs to root; the app runs as `nonroot`). Anything the app writes — a SQLite database, uploads — goes on a volume; see [State](#state-sqlite-and-uploads) below.
- **`PORT=8080`** is the default the platforms below use; each one can change it.
- **`/healthz`** answers `OK` while the server runs, and `/readyz` until shutdown begins — point the platform's health check at one of them.
- **Several binaries in one package:** `cargo install` builds them all and `mv` fails. Add `--bin <name>` after `--path .`.

## Fly.io

```toml title="fly.toml"
app = "hello"
primary_region = "ams"

[build]
  dockerfile = "Dockerfile"

[env]
  PORT = "8080"

[http_service]
  internal_port = 8080
  force_https = true
  auto_stop_machines = "stop"
  auto_start_machines = true
  min_machines_running = 0

  [[http_service.checks]]
    method = "GET"
    path = "/healthz"
    interval = "30s"
    timeout = "5s"
    grace_period = "10s"
```

```bash
fly launch --no-deploy   # creates the app; keep the fly.toml above
fly deploy
```

`internal_port` and `PORT` must agree. For a SQLite database, create a volume (`fly volumes create data --size 1`), mount it with `[mounts]` `source = "data"`, `destination = "/data"`, and keep the app on one machine — SQLite isn't shared between machines.

## Google Cloud Run

Cloud Run builds the image from the Dockerfile with Cloud Build and sets `PORT` (8080 unless you pass `--port`):

```bash
gcloud run deploy hello --source . --region europe-west1 --allow-unauthenticated
```

To have Cloud Run speak HTTP/2 to the container (needed for gRPC and for streaming request bodies), add `--use-http2`: Cloud Run then sends h2c, which rws answers on the same plain port. Instances are stopped when idle and their disk is temporary, so keep data in a database server (Cloud SQL for PostgreSQL or MySQL — the `model-postgres` / `model-mysql` features) or Cloud Storage (the `storage-gcs` feature), not in SQLite.

## Railway

```json title="railway.json"
{
  "$schema": "https://railway.com/railway.schema.json",
  "build": {
    "builder": "DOCKERFILE",
    "dockerfilePath": "Dockerfile"
  },
  "deploy": {
    "healthcheckPath": "/healthz",
    "healthcheckTimeout": 100,
    "restartPolicyType": "ON_FAILURE"
  }
}
```

```bash
railway init
railway up
railway domain
```

Railway sets `PORT` itself and routes the domain to it. For SQLite, attach a volume to the service (mount path `/data`).

## Render

```yaml title="render.yaml"
services:
  - type: web
    name: hello
    runtime: docker
    dockerfilePath: ./Dockerfile
    healthCheckPath: /healthz
    envVars:
      - key: PORT
        value: "8080"
```

Commit `render.yaml` and create a Blueprint from the repository in the Render dashboard; each push deploys. Render sends traffic to `PORT` (10000 when you don't set it). For SQLite, add a persistent disk mounted at `/data` (paid instance types).

## State: SQLite and uploads

The image's file system is replaced on every deploy. Give anything the app writes a volume at `/data`, and take the path from the environment so the same binary runs locally:

```rust
let url = std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite:notes.db?mode=rwc".into());
let db = DbPool::connect(&url).await.expect("database");
db.migrate("migrations").await.expect("migrations");
```

and set `DATABASE_URL=sqlite:/data/notes.db?mode=rwc` on the platform. With more than one instance, use PostgreSQL or MySQL instead (`postgres://…`, `mysql://…`) — every platform above offers one.

## Behind the platform's proxy

- **Client addresses.** The platforms' proxies send `X-Forwarded-For`. rws keeps it from peers in loopback and private ranges (`RWS_CONFIG_TRUSTED_PROXIES`); if logs show the proxy's address as the client, add the proxy's range there. See [Reverse proxy](/proxy/reverse-proxy/).
- **Shutdown.** Platforms stop an instance with `SIGTERM`; rws stops accepting, `/readyz` turns `503`, and in-flight requests finish ([graceful shutdown](/deployment/kubernetes/#graceful-shutdown)).
- **Logs.** Access logs go to stdout as JSON (`RWS_CONFIG_LOG_FORMAT`), which every platform's log viewer collects; `off` if the platform already logs requests.
