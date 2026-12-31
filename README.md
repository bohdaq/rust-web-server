# rws

[![CI](https://github.com/bohdaq/rust-web-server/actions/workflows/ci.yml/badge.svg)](https://github.com/bohdaq/rust-web-server/actions/workflows/ci.yml)
[![Crates.io](https://img.shields.io/crates/v/rust-web-server.svg)](https://crates.io/crates/rust-web-server)
[![docs.rs](https://docs.rs/rust-web-server/badge.svg)](https://docs.rs/rust-web-server)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![MSRV: 1.99](https://img.shields.io/badge/rust-1.99%2B-blue.svg)](https://www.rust-lang.org)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/bohdaq/rust-web-server/badge)](https://scorecard.dev/viewer/?uri=github.com/bohdaq/rust-web-server)

**A Rust web framework and a single-binary web server, on one engine.** Build an app with typed routes, an async ORM, templates, auth, jobs and an MCP server — or run the `rws` binary as a static server and reverse proxy with automatic HTTPS, HTTP/3 and load balancing, configured in one TOML file. Moving between the two doesn't mean switching tools.

**Website:** [rws8.tech](https://rws8.tech/)

---

## Build an app

```bash
cargo new hello && cd hello
cargo add rust-web-server --features web
cargo add tokio --features macros,rt-multi-thread
```

```rust,no_run
use rust_web_server::get;
use rust_web_server::handler::Path;
use rust_web_server::prelude::*;

#[get("/hello/{name}")]
async fn hello(Path(name): Path<String>) -> String {
    format!("Hello, {name}!")
}

#[tokio::main]
async fn main() {
    let app = App::with_async_state(()).route(hello);
    let (listener, pool) = Server::setup().unwrap();
    Server::run_tls(listener, pool, app).await;
}
```

`cargo run`, then `curl localhost:7878/hello/rws`. With a certificate (`--tls-cert-file`, `--tls-key-file`) the same app serves HTTPS and HTTP/2, and HTTP/3 with `Server::run_quic` beside it.

The `web` preset brings typed extractors (`Path`, `Query`, `Json`, `Form`, `State`), an async ORM with migrations (SQLite, PostgreSQL, MySQL), Tera templates, sessions, CSRF, auth flows, background jobs and mail; one `Middleware` trait covers auth, rate limits, caching, tracing and the reverse proxy itself. Also in the crate: WebSocket, SSE, an MCP server, OpenAPI, OAuth/OIDC/SAML login, object storage and Kubernetes operators.

- **[Library Quick Start](https://rws8.tech/docs/getting-started/library-quick-start/)** — route → database → template → tests in five steps, built by CI exactly as written.
- **Coming from another framework:** [from axum](https://rws8.tech/docs/reference/migrating-from-axum/) (mount your axum router and port route by route) · [from actix-web](https://rws8.tech/docs/reference/migrating-from-actix/).
- **Ship it:** [Fly.io, Cloud Run, Railway, Render](https://rws8.tech/docs/deployment/platforms/) — one Dockerfile for any app · [Kubernetes](https://rws8.tech/docs/deployment/kubernetes/).
- [Feature presets](https://rws8.tech/docs/getting-started/installation/) (`web`, `api`, `proxy`, `full`) · [all features](https://rws8.tech/docs/getting-started/features/) · [building apps](https://rws8.tech/docs/building-apps/overview/) · API on [docs.rs](https://docs.rs/rust-web-server).

## Run the server

No code needed: the same engine as a single binary.

```bash
brew tap bohdaq/tap && brew trust bohdaq/tap && brew install bohdaq/tap/rws   # macOS / Linux — or: cargo binstall rust-web-server
docker run -p 7878:7878 -v "$PWD:/srv" bohdaq/rws
```

Prebuilt binaries for Linux (static, any distro), macOS, and Windows are on [GitHub Releases](https://github.com/bohdaq/rust-web-server/releases/latest). Coming from nginx or Caddy? [Their configuration, mapped to `rws.config.toml`](https://rws8.tech/docs/reference/migrating-from-nginx-caddy/).

### Serve a folder

```bash
cd my-site && rws
```

Serves the current directory on `http://localhost:7878` — `index.html`, directory listings, ETags and browser caching (`304` revalidation), gzip, byte ranges (video seeking, resumable downloads), and an optional SPA fallback for client-side routers. `rws --help` lists every option.

### Automatic HTTPS

```toml
# rws.config.toml
port               = 443
http_redirect_port = 80

[acme]
domains = ["example.com", "www.example.com"]
email   = "you@example.com"
```

`rws` gets certificates from Let's Encrypt on first start, serves HTTPS with HTTP/2 and HTTP/3, redirects HTTP to HTTPS, and renews in the background with zero-downtime reloads. Retries until DNS is ready, IPv4 and IPv6, private ACME CAs supported. → [Automatic HTTPS](https://rws8.tech/docs/features/acme/)

### Reverse proxy

```toml
[[upstream]]
name     = "app"
backends = ["10.0.0.10:8080", "10.0.0.11:8080"]
strategy = "least_connections"

  [upstream.health_check]
  path = "/healthz"

[[route]]
  [route.match]
  host = "api.example.com"
  path = "/v1/*"

  [route.action]
  type     = "proxy"
  upstream = "app"

  [route.middleware]
  rate_limit = { max_requests = 500, window_secs = 60 }
  auth       = { type = "bearer", token_env = "API_TOKEN" }
```

Load balancing (round-robin, least-connections, random, IP hash), active health checks, bearer / JWT / basic auth, rate limits, caching, IP allow/deny lists, header and URL rewrites, per-route timeouts and body limits — plus TCP, UDP, WebSocket, and gRPC proxying. Misconfigured auth fails closed. Weighted splits, sticky sessions, retries and circuit breakers are in the config file too; forward auth and service discovery are available from the library. Combine with `[acme]` for HTTPS in front of your apps. → [Config-driven proxy](https://rws8.tech/docs/proxy/config-driven/) · [full config reference](https://rws8.tech/docs/configuration/config-file/)

### Kubernetes Gateway API

Built with the `gateway-api` feature, rws is a [Gateway API](https://gateway-api.sigs.k8s.io) controller and data plane in one binary: HTTPRoute, GRPCRoute, TLSRoute, TCPRoute and UDPRoute, passing the Gateway API v1.7.0 conformance suite in CI (listed upstream at v1.6.3; all five Gateway profiles, every standard-channel extended feature), installed with the Helm chart (`gatewayAPI.enabled=true`). See [Kubernetes Gateway API](https://rws8.tech/docs/deployment/kubernetes-gateway-api/).

## Why rws

- **One binary, one file.** Static site, HTTPS, reverse proxy, and gateway features in a single executable configured by one `rws.config.toml` — no separate certbot, cron job, or proxy process.
- **No hyper, no Tower, no Axum.** HTTP/1.1 parsing, routing, middleware, WebSocket, SSE, CORS, range requests, JWT, and the ACME client are implemented in this crate. The HTTP/2 server is rws's own too (checked with h2spec and fuzzing); HTTP/3 uses the widely deployed `quinn`/`h3` crates, and TLS uses `rustls` — no OpenSSL.
- **Config and code share one engine.** Everything the TOML file does is a type you can use from Rust: start with the binary and add code when you need it, or put the proxy in front of your app with the same middleware.
- **Tested against the real world.** CI fuzzes every parser that sees untrusted input, checks HTTP/2 conformance with h2spec, and runs the ACME flow end to end against Let's Encrypt's test CA on every push. Report vulnerabilities privately — see [SECURITY.md](SECURITY.md).
- **Fast.** Up to 5× faster than Caddy, and less CPU per request than nginx in every scenario of the published benchmark (results vary by hardware) — see [Performance](#performance).
- **SemVer.** Breaking changes only in a major version — see the [CHANGELOG](CHANGELOG.md).

## Performance

Requests per second (p99 latency), on one 4-CPU GitHub Actions runner with
the load generator on the same machine: `oha`, 64 keep-alive connections,
20 s per scenario, no compression, access logs off; nginx with
`open_file_cache`.

| Scenario | rws | Caddy 2.11 | nginx |
|---|---:|---:|---:|
| Static file, 1 KiB | **96,670** (**1.7 ms**) | 18,592 (13.5 ms) | 81,161 (3.1 ms) |
| Static file, 1 MiB | 9,511 (**14.0 ms**) | 2,398 (124 ms) | **9,767** (14.1 ms) |
| Reverse proxy, 1 KiB | **34,260** (**3.9 ms**) | 13,402 (14.2 ms) | 33,942 (4.5 ms) |
| HTTP/2, 1 KiB | **66,141** (**2.4 ms**) | 13,604 (14.2 ms) | 51,416 (4.5 ms) |
| 1 MiB over HTTPS | **1,602** (**49 ms**) | 1,460 (108 ms) | 1,311 (101 ms) |
| CPU per request (1 KiB / 1 MiB / proxy / HTTP/2 / 1 MiB HTTPS) | **16.9** / **210** / **44.6** / **27.4** / **924** µs | 154 / 1,195 / 191 / 216 / 1,484 µs | 25.1 / 216 / 47.1 / 37.9 / 1,640 µs |
| Peak memory | 34–66 MiB | 66–109 MiB | **23–42 MiB** |

`rws` is 2.6–5.2× faster than Caddy (1.1× for large files over HTTPS) and has the lowest p99 of the three in
every scenario. It needs less CPU per request than nginx in every scenario:
small files −33%, large files −3%, proxying −5%, HTTP/2 −28%, HTTPS −23%,
large files over HTTPS −44%, access-logged traffic −29%, gzip a hundredth —
and serves more requests per second in all but large plain files (−3%).
That's on the AMD EPYC runners; on the fastest (Intel) runner type nginx
keeps a few percent on plain-HTTP throughput, which the opt-in
`RWS_CONFIG_RUNTIME=per-core` narrows. Release builds use the mimalloc
allocator: less CPU, but more memory than nginx (build without the
`mimalloc` feature for ~9 MiB) — see the
[benchmarks page](https://rws8.tech/docs/reference/benchmarks/). Shared CI runners are noisy, so
compare servers within a run, not across runs. Reproduce it with
[`bench/run.sh`](bench/run.sh) or the manual
[Benchmark workflow](.github/workflows/bench.yml).

## Documentation

Everything is on **[rws8.tech](https://rws8.tech/)** (source: [`docs/`](docs/src/content/docs/)):

- [Library Quick Start](https://rws8.tech/docs/getting-started/library-quick-start/) · [Server quick start](https://rws8.tech/docs/getting-started/quick-start/) · [Installation and feature flags](https://rws8.tech/docs/getting-started/installation/) · [All features](https://rws8.tech/docs/getting-started/features/)
- [Configuration](https://rws8.tech/docs/configuration/overview/) — environment variables, `rws.config.toml`, CLI flags
- [Building apps](https://rws8.tech/docs/building-apps/overview/) — routing, state, extractors, middleware, templates, the ORM
- [Proxy](https://rws8.tech/docs/proxy/overview/) · [MCP server](https://rws8.tech/docs/mcp/overview/) · [Deployment](https://rws8.tech/docs/deployment/docker/)
- [Architecture](https://rws8.tech/docs/reference/architecture/) · [Troubleshooting](https://rws8.tech/docs/reference/troubleshooting/) · [Migrating to 18.0](https://rws8.tech/docs/reference/migrating-18/) · [Support and deprecation policy](https://rws8.tech/docs/reference/support-policy/)
- API reference: [docs.rs/rust-web-server](https://docs.rs/rust-web-server) · Changes: [CHANGELOG.md](CHANGELOG.md)

## Building apps with AI

`rws` is easy for coding assistants to get right: one routing pattern, one
`Middleware` trait for everything, and no hyper/Tower/Axum types to confuse
with this crate's own. Point your assistant at:

- **[llms.txt](llms.txt)** — an index of the docs with a one-line summary per page;
  raw: `https://raw.githubusercontent.com/bohdaq/rust-web-server/main/llms.txt`
- **[llms-full.txt](llms-full.txt)** — every docs page in one file, for pasting into a chat or system prompt
- **[CLAUDE.md](CLAUDE.md)** — architecture and conventions; Claude Code reads it automatically inside this repo

```text
I'm building on the rust-web-server (rws) crate. Read
https://raw.githubusercontent.com/bohdaq/rust-web-server/main/llms-full.txt
then build a REST API with GET/POST /todos backed by SQLite (model-sqlite),
JWT auth on POST (auth), and per-IP rate limiting on every route.
```

To make your app a tool that Claude, Cursor and other MCP clients can call,
see the [MCP server](https://rws8.tech/docs/mcp/overview/).

## Build from source

```bash
git clone https://github.com/bohdaq/rust-web-server.git
cd rust-web-server
cargo build --release      # target/release/rws; MSRV 1.99
```

`--no-default-features --features http2` drops HTTP/3; `--features http1`
builds a plain HTTP/1.1 server with no TLS and no async runtime. Contributor
guide: [DEVELOPER.md](DEVELOPER.md).

## Contributing

Issues labelled [good first issue](https://github.com/bohdaq/rust-web-server/labels/good%20first%20issue) are a good place to start; questions go to [Discussions](https://github.com/bohdaq/rust-web-server/discussions). See [CONTRIBUTING.md](CONTRIBUTING.md) for how to build, test and send a change.

## License

MIT
