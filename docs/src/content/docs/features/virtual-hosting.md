---
title: Virtual Hosting
description: Serve multiple domains from a single server instance, each with its own TLS certificate, using SNI-based routing.
---

## Overview

A single `rust-web-server` instance can host multiple domains simultaneously.
At the TLS handshake, the client sends its target hostname via SNI (Server Name
Indication). `SniCertResolver` reads that hostname and selects the matching
certificate before any HTTP traffic is exchanged. The negotiated hostname is
then available in every request handler as `ConnectionInfo::sni_hostname`.

Virtual hosting requires the `http2` or `http3` (default) feature for TLS
support.

## Configuring virtual hosts in `rws.config.toml`

Add one `[[virtual_host]]` block per domain. The top-level `tls_cert_file` /
`tls_key_file` pair is used as a fallback when no SNI hostname matches (or when
the client sends no SNI):

```toml
# Default certificate — used when no virtual host matches
tls_cert_file = "/etc/ssl/default.pem"
tls_key_file  = "/etc/ssl/default.key"

[[virtual_host]]
domain    = "example.com"
cert_file = "/etc/ssl/example.pem"
key_file  = "/etc/ssl/example.key"

[[virtual_host]]
domain    = "api.example.com"
cert_file = "/etc/ssl/api-example.pem"
key_file  = "/etc/ssl/api-example.key"
```

### Wildcards

A `domain` of `*.example.com` (since 18.40.0) serves every name one label
in front of `example.com` — `a.example.com`, not `example.com` or
`a.b.example.com`, as browsers accept a wildcard certificate. A name with
a `[[virtual_host]]` of its own wins over the wildcard.

### A certificate rws orders for a virtual host

`acme` (since 18.40.0) makes rws order and renew the virtual host's
certificate itself, with its own challenge, beside the `[acme]` one: the
shared certificate stays on HTTP-01 while a wildcard is proven by DNS-01.
The CA, account, email and DNS provider are the `[acme]` section's
(which needs `domains` of its own); `cert_file` and `key_file` say where
the certificate is kept, and need not exist yet — until the first order
the name gets the default certificate, and once it is in place rws
reloads.

```toml
[acme]
domains      = ["example.com", "www.example.com"]   # HTTP-01, the default
email        = "ops@example.com"
dns_provider = "cloudflare"          # used by the virtual host's DNS-01
# dns_api_token in RWS_CONFIG_ACME_DNS_API_TOKEN

[[virtual_host]]
domain    = "*.example.com"
cert_file = "/var/lib/rws/wildcard/cert.pem"
key_file  = "/var/lib/rws/wildcard/key.pem"
acme      = "dns-01"                 # or http-01, tls-alpn-01, dns-persist-01
```

A route can match the same names with `host = "*.example.com"` (see
[route.match](/configuration/config-file/#routematch)).

## Configuring virtual hosts via environment variables

The same configuration is available through numbered environment variables,
which is convenient in container environments:

```bash
RWS_CONFIG_VIRTUAL_HOST_0_DOMAIN=example.com
RWS_CONFIG_VIRTUAL_HOST_0_CERT_FILE=/etc/ssl/example.pem
RWS_CONFIG_VIRTUAL_HOST_0_KEY_FILE=/etc/ssl/example.key

RWS_CONFIG_VIRTUAL_HOST_1_DOMAIN=api.example.com
RWS_CONFIG_VIRTUAL_HOST_1_CERT_FILE=/etc/ssl/api-example.pem
RWS_CONFIG_VIRTUAL_HOST_1_KEY_FILE=/etc/ssl/api-example.key
RWS_CONFIG_VIRTUAL_HOST_1_ACME=http-01     # optional: rws orders it
```

## How SNI resolution works

`SniCertResolver` implements `rustls::server::ResolvesServerCert`. It holds a
`HashMap<String, Arc<CertifiedKey>>` keyed by the SNI hostname (lower case),
plus an optional default; a name without its own entry gets the `*.` entry
for its parent, if there is one. The resolver is built once at startup (or after SIGHUP) by
`create_tls_acceptor_from_vhosts()`:

```rust
// crates/rws-server/src/tls/mod.rs (simplified)
pub fn create_tls_acceptor_from_vhosts(
    vhosts: &[VirtualHostConfig],
    default_cert: &str,
    default_key: &str,
) -> Result<TlsAcceptor, String>
```

HTTP/3 (QUIC) uses the same `SniCertResolver` via
`create_quinn_server_config_from_vhosts()`, so virtual hosting works
transparently across all protocols.

## Reading the SNI hostname in handlers

After the TLS handshake, `ConnectionInfo::sni_hostname` carries the negotiated
hostname as `Option<String>`. For plain HTTP/1.1 connections (no TLS) this
field is `None` and the `Host` header should be used instead.

```rust
fn process(&self, request: &Request, response: Response, connection: &ConnectionInfo) -> Response {
    match &connection.sni_hostname {
        Some(host) => println!("Serving request for: {}", host),
        None       => println!("No SNI — plain HTTP or no matching vhost"),
    }
    response
}
```

## Host-restricted routing with `Router`

Call `.with_host("hostname")` before registering routes to restrict a `Router`
to requests for that host: their `Host` header (`:authority` over HTTP/2 and
HTTP/3), or the SNI hostname when there is none. Case and a port the hostname
doesn't name are ignored. The `Host` header wins because browsers reuse one TLS
connection for every name its certificate covers, so the SNI hostname is the
connection's first request's host, not necessarily this one's. Config-file
routes match `[route.match] host` the same way.

```rust
use rust_web_server::router::Router;

let api_router = Router::new()
    .with_host("api.example.com")
    .get("/v1/users", |_req, _params, _conn| { /* ... */ });

let www_router = Router::new()
    .with_host("example.com")
    .get("/", |_req, _params, _conn| { /* ... */ });
```

`router.handle(request, connection)` returns `None` when the host or path
doesn't match, so an `Application` can try each domain's router in turn and
fall through to the built-in `App` (static files, `/healthz`, …):

```rust
use rust_web_server::app::App;
use rust_web_server::application::Application;
use rust_web_server::core::New;
use rust_web_server::request::Request;
use rust_web_server::response::{Response, STATUS_CODE_REASON_PHRASE};
use rust_web_server::router::Router;
use rust_web_server::server::ConnectionInfo;

pub struct VhostApp {
    example: Router,
    other: Router,
    fallback: App,
}

impl VhostApp {
    pub fn new() -> Self {
        VhostApp {
            example: Router::new().with_host("example.com").get("/", |_req, _p, _c| {
                Response::text(STATUS_CODE_REASON_PHRASE.n200_ok, "example.com home")
            }),
            other: Router::new().with_host("other.com").get("/", |_req, _p, _c| {
                Response::text(STATUS_CODE_REASON_PHRASE.n200_ok, "other.com home")
            }),
            fallback: App::new(),
        }
    }
}

impl Application for VhostApp {
    fn execute(&self, request: &Request, connection: &ConnectionInfo) -> Result<Response, String> {
        if let Some(r) = self.example.handle(request, connection) { return Ok(r); }
        if let Some(r) = self.other.handle(request, connection)   { return Ok(r); }
        self.fallback.execute(request, connection)
    }
}
```

## Hot reload

Send `SIGHUP` (or `POST /admin/config/reload`) to hot-reload all virtual host
certificates from disk without restarting the server:

```bash
kill -HUP $(pidof rws)
```

`Server::run_tls` rebuilds `TlsAcceptor` with updated certificates for all
virtual hosts on every SIGHUP. New connections immediately use the refreshed
certificates; existing connections are not interrupted.
