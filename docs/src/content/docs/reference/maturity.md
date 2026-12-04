---
title: Module maturity
description: Which parts of rws are production and which are preview, and what checks each one in CI — conformance suites, real implementations, end-to-end tests.
---

Every module is **production** or **preview**. Production modules are
covered in full by the [support policy](/reference/support-policy/): no
breaking change within a major version, and the deprecation runway before
anything goes. Preview modules work and are tested, but their API and
settings can still change in a minor release — each change listed under
**Changed** in the changelog with what to do, without a deprecation period.
A module moves to production once it's checked against an outside
implementation or conformance suite and its interface has held for a
release or two.

| Module | Tier | What checks it in CI |
|---|---|---|
| HTTP/1.1 server, static files, compression, range requests | Production | Every parser on a 256 KB stack and under a fuzz target; 1000 idle clients (`slow_clients.sh`) |
| HTTP/2 | Production | **h2spec 146/146**, nothing skipped |
| HTTP/3 (QUIC) | Production | The protocol is the `quinn` and `h3` crates; requests through them end to end (`h3_upstream.sh`); no outside client in CI yet |
| TLS, SNI, mTLS with CRLs, PKCS#11 keys, FIPS build | Production | curl and openssl clients (`mtls_crl.sh`, `fips.sh`); SoftHSM2 (`pkcs11.sh`) |
| ACME: HTTP-01, TLS-ALPN-01, DNS-01, on-demand, shared through Redis | Production | **Pebble**, Let's Encrypt's test CA, with BIND for DNS (`acme_*.sh`) |
| Reverse proxy, upstream policies, health checks, PROXY protocol, WebSocket proxying | Production | Real backends; behind **HAProxy** (`proxy_policies.sh`, `proxy_protocol.sh`, `ws_upgrade.sh`) |
| gRPC and gRPC-Web proxying | Production | **tonic** client and server, every call type; Chromium for gRPC-Web (`grpc.sh`, `grpc_web.sh`) |
| FastCGI | Production | **php-fpm** (`fastcgi.sh`) |
| Kubernetes Gateway API controller | Production | **Gateway API v1.7.0 conformance**, standard channel, all five profiles with every extended feature (`gateway-api.yml`) |
| Gateway API experimental-channel features | Preview | The same suite's experimental features; the channel itself can change |
| Admin API, `rws ctl`, admin UI, audit log | Production | The binary end to end; headless Chromium for the UI (`admin.sh`, `admin_ui.sh`) |
| Admin sign-in with LDAP, SCIM provisioning, roles scoped to hosts | Production | **OpenLDAP** over `ldaps://`; the **scim2-tester** conformance checks, strict (`admin_identity.sh`) |
| Replicas through Redis (`[cluster]`), fleet config pull | Production | A real Redis; signed configs over HTTP (`cluster.sh`, `fleet.sh`) |
| Upgrades and rollback | Production | The latest release beside this build (`upgrade.sh`) |
| Metrics, OTLP metrics, traces and logs | Production | **Prometheus 3** scraping native histograms; the **OpenTelemetry Collector**, and its Datadog, Splunk, Elastic and New Relic exporters against stand-in APIs (`native_histograms.sh`, `otlp.sh`, `observability_recipes.py`) |
| Access log, syslog (UDP, TCP, TLS), CEF | Production | logrotate-style reopen and rotation; **rsyslog** over TLS with client certificates (`access_log.sh`, `syslog_tls.sh`) |
| WAF, rate limits, IP filters, request mirroring, authorization (relationships) | Production | Attacks and policies against the binary (`waf.sh`, `mirror.sh`, `authz.sh`) |
| OIDC sign-in, forward-auth, JWT and basic auth | Production | **Keycloak** (`oidc.sh`) |
| SAML 2.0 service provider, OAuth authorization server | Preview | Unit tests against signed fixtures; no IdP or client in CI yet |
| MCP server, 2024-11-05 to 2025-11-25 | Production | **Official MCP conformance suite**: every scenario but the three elicitation ones (not implemented; `mcp-conformance.yml`) |
| MCP 2026-07-28 (stateless) and the Tasks extension | Preview | The suite's 2026 scenarios (0.2.0-alpha); the revision is new and the suite still alpha |
| MCP gateway | Preview | Two stand-in upstream servers, one per protocol revision (`mcp_gateway.sh`) |
| A2A agents | Production | **A2A TCK**, every MUST-level test (`a2a-tck.yml`) |
| LLM proxy | Preview | Stand-in OpenAI-compatible providers (`llm_proxy.sh`); no real provider in CI |
| Library: routing, extractors, middleware, state, async handlers, WebSocket, SSE, templates, sessions, OpenAPI | Production | Unit and `TestClient` tests; Node clients for WebSocket and SSE (`realtime.sh`); **openapi-spec-validator** (`openapi.sh`); the quick start built as written |
| Database: `#[derive(Model)]`, queries, migrations, transactions, jobs, model admin | Production | **SQLite, PostgreSQL 16 and MySQL 8.4** in CI |
| Tower interop | Production | **tonic-health** over h2c, grpcurl (`tower.sh`) |
| Storage backends: S3, Azure Blob, Google Cloud Storage | Preview | Unit tests of request signing and responses; no live or emulated service in CI |
| Mailer, scheduler, channels, events, i18n, webhooks | Preview | Unit tests |
| WASM plugins (`[route.middleware.wasm]`) | Preview | Wasmtime with the example plugin (`wasm_plugin.sh`); the plugin interface may still change |
| rws as a `wasi:http` component | Preview | `wasmtime serve` (`wasm_shim.sh`) |
| Kubernetes operator framework, mesh, API helpers (`k8s`) | Preview | A kind cluster: the operator starter's webhooks, CRDs and reconcile loop (`operator.sh`) |
| Kubernetes Ingress watcher | Preview | Unit tests of rule parsing and routing; no cluster in CI |
| Windows service | Production | Install, start and stop under the Service Control Manager (`packaging.yml`) |

Scripts named here are under
[`ci/e2e/`](https://github.com/bohdaq/rust-web-server/tree/main/ci/e2e),
workflows under `.github/workflows/`; each runs on every pull request
unless its workflow says otherwise.

## How a module becomes production

1. An outside implementation or conformance suite checks it in CI — a real
   client, server, CA or collector, not only rws talking to itself.
2. Its Rust API and settings haven't changed incompatibly for at least one
   minor release.
3. Its page documents every setting and its failure behaviour.

The move is listed under **Changed** in the changelog and on this page.
A production module doesn't go back to preview; a part of one that needs
to change goes through a deprecation.
