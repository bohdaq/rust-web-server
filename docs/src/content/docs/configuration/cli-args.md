---
title: CLI Arguments
description: All command-line flags accepted by rust-web-server, with types, defaults, and examples.
---

Command-line arguments are the highest-priority configuration layer — they
override defaults, system environment variables, and `rws.config.toml`. Every
flag maps directly to a `RWS_CONFIG_*` environment variable; setting the flag is
exactly equivalent to setting that variable before the process starts.

Flags use the `--long-form=value` syntax. A single-character short form is also
supported with `-x=value`.

```bash
rws [--flag=value ...]
```

## Server

| Flag | Short | Type | Default | Maps to |
|------|-------|------|---------|---------|
| `--ip=<addr>` | `-i` | string | `0.0.0.0` | `RWS_CONFIG_IP` |
| `--port=<n>` | `-p` | integer | `7878` | `RWS_CONFIG_PORT` |
| `--thread-count=<n>` | `-t` | integer | `200` | `RWS_CONFIG_THREAD_COUNT` |
| `--request-allocation-size-in-bytes=<n>` | `-r` | integer | `10000` | `RWS_CONFIG_REQUEST_ALLOCATION_SIZE_IN_BYTES` |

```bash
# Listen on all interfaces on port 443 with 500 worker threads
rws --ip=0.0.0.0 --port=443 --thread-count=500
```

## TLS

| Flag | Short | Type | Default | Maps to |
|------|-------|------|---------|---------|
| `--tls-cert-file=<path>` | `-s` | path | `` (empty) | `RWS_CONFIG_TLS_CERT_FILE` |
| `--tls-key-file=<path>` | `-k` | path | `` (empty) | `RWS_CONFIG_TLS_KEY_FILE` |

Setting both `--tls-cert-file` and `--tls-key-file` enables HTTPS, HTTP/2, and
HTTP/3. The server falls back to plain HTTP/1.1 when either flag is absent.

```bash
rws --tls-cert-file=cert.pem --tls-key-file=key.pem
```

| Flag | Short | Type | Default | Maps to |
|------|-------|------|---------|---------|
| `--http-redirect-port=<n>` | — | integer | `` (empty) | `RWS_CONFIG_HTTP_REDIRECT_PORT` |
| `--tls=internal` | — | string | `` (empty) | `RWS_CONFIG_TLS` |

`--tls=internal` serves HTTPS with a certificate from rws's own local CA for
development — see [Local HTTPS](/features/https-tls/).

:::note[mTLS]
`RWS_CONFIG_TLS_CLIENT_CA_FILE` has no CLI flag. Set it via the environment
variable or `tls_client_ca_file` in `rws.config.toml`.
:::

## ACME

Long form only (`acme` feature). See [Automatic HTTPS](/features/acme/).

| Flag | Type | Default | Maps to |
|------|------|---------|---------|
| `--acme-domains=<list>` | string | `` (empty) | `RWS_CONFIG_ACME_DOMAINS` |
| `--acme-email=<addr>` | string | `` (empty) | `RWS_CONFIG_ACME_EMAIL` |
| `--acme-staging=<bool>` | bool | `false` | `RWS_CONFIG_ACME_STAGING` |
| `--acme-directory=<url>` | string | `` (empty) | `RWS_CONFIG_ACME_DIRECTORY` |
| `--acme-ca-file=<path>` | path | `` (empty) | `RWS_CONFIG_ACME_CA_FILE` |
| `--acme-challenge-port=<n>` | integer | `80` | `RWS_CONFIG_ACME_CHALLENGE_PORT` |
| `--acme-cert-path=<path>` | path | `` (empty) | `RWS_CONFIG_ACME_CERT_PATH` |
| `--acme-key-path=<path>` | path | `` (empty) | `RWS_CONFIG_ACME_KEY_PATH` |
| `--acme-profile=<name>` | string | `` (empty) | `RWS_CONFIG_ACME_PROFILE` |
| `--acme-challenge=<type>` | string | `http-01` | `RWS_CONFIG_ACME_CHALLENGE` |
| `--acme-dns-provider=<name>` | string | `` (empty) | `RWS_CONFIG_ACME_DNS_PROVIDER` |
| `--acme-dns-server=<host[:port]>` | string | `` (empty) | `RWS_CONFIG_ACME_DNS_SERVER` |
| `--acme-dns-zone=<zone>` | string | `` (empty) | `RWS_CONFIG_ACME_DNS_ZONE` |
| `--acme-dns-tsig-key=<name>` | string | `` (empty) | `RWS_CONFIG_ACME_DNS_TSIG_KEY` |
| `--acme-dns-tsig-algorithm=<alg>` | string | `hmac-sha256` | `RWS_CONFIG_ACME_DNS_TSIG_ALGORITHM` |
| `--acme-dns-exec=<program>` | path | `` (empty) | `RWS_CONFIG_ACME_DNS_EXEC` |
| `--acme-dns-propagation-secs=<n>` | integer | `120` | `RWS_CONFIG_ACME_DNS_PROPAGATION_SECS` |
| `--acme-dns-api-url=<url>` | string | `` (empty) | `RWS_CONFIG_ACME_DNS_API_URL` |
| `--acme-dns-zone-id=<id>` | string | `` (empty) | `RWS_CONFIG_ACME_DNS_ZONE_ID` |
| `--acme-redis=<host:port>` | string | `` (empty) | `RWS_CONFIG_ACME_REDIS` |
| `--acme-redis-prefix=<prefix>` | string | `rws:acme` | `RWS_CONFIG_ACME_REDIS_PREFIX` |
| `--acme-on-demand=<bool>` | bool | `false` | `RWS_CONFIG_ACME_ON_DEMAND` |
| `--acme-on-demand-ask=<url>` | string | `` (empty) | `RWS_CONFIG_ACME_ON_DEMAND_ASK` |

Secrets (`RWS_CONFIG_ACME_DNS_TSIG_SECRET`, `RWS_CONFIG_ACME_DNS_API_TOKEN`)
have no flag, so they don't end up in the process list.

## Static files

| Flag | Type | Default | Maps to |
|------|------|---------|---------|
| `--spa-fallback=<file>` | path | `` (empty) | `RWS_CONFIG_SPA_FALLBACK` |
| `--directory-listing=<bool>` | bool | `true` | `RWS_CONFIG_DIRECTORY_LISTING` |

`--spa-fallback=index.html` serves `index.html` for paths that match no file,
so a single-page app's deep links load (since 18.41.0). `--directory-listing=false`
answers `404` for a directory without an `index.html` instead of listing it.
The rest of the SPA settings (`spa_fallback_routes`,
`spa_fallback_exclude_prefixes`) have no flag — see
[Static files](/features/static-files/).

```bash
cd dist && rws --spa-fallback=index.html --directory-listing=false
```

## Settings without a flag

Most settings have no flag: set them in `rws.config.toml` or as `RWS_CONFIG_*`
environment variables — [Environment variables](/configuration/env-vars/) lists
every one. `rws --help` and an unknown-argument error say so too.

## CORS

| Flag | Short | Type | Default | Maps to |
|------|-------|------|---------|---------|
| `--cors-allow-all=<bool>` | `-a` | bool | `false` | `RWS_CONFIG_CORS_ALLOW_ALL` |
| `--cors-allow-origins=<list>` | `-o` | string | `` (empty) | `RWS_CONFIG_CORS_ALLOW_ORIGINS` |
| `--cors-allow-methods=<list>` | `-m` | string | `` (empty) | `RWS_CONFIG_CORS_ALLOW_METHODS` |
| `--cors-allow-headers=<list>` | `-h` | string | `` (empty) | `RWS_CONFIG_CORS_ALLOW_HEADERS` |
| `--cors-allow-credentials=<bool>` | `-c` | bool | `` (empty) | `RWS_CONFIG_CORS_ALLOW_CREDENTIALS` |
| `--cors-expose-headers=<list>` | `-e` | string | `` (empty) | `RWS_CONFIG_CORS_EXPOSE_HEADERS` |
| `--cors-max-age=<seconds>` | `-g` | integer | `86400` | `RWS_CONFIG_CORS_MAX_AGE` |

`<list>` values are comma-separated strings. Header name lists should be
lowercase.

```bash
# Disable the allow-all default and restrict to specific origins
rws \
  --cors-allow-all=false \
  --cors-allow-origins=https://app.example.com,https://admin.example.com \
  --cors-allow-methods=GET,POST,PUT,DELETE \
  --cors-allow-headers=content-type,authorization \
  --cors-allow-credentials=true \
  --cors-expose-headers=x-request-id \
  --cors-max-age=3600
```

:::caution[allow-all takes precedence]
When `--cors-allow-all=true`, the specific `--cors-allow-origins`,
`--cors-allow-methods`, and `--cors-allow-headers` flags are ignored. Set
`--cors-allow-all=false` to activate fine-grained CORS control.
:::

## Informational flags

These print and exit without starting the server.

| Flag | What it does |
|------|--------------|
| `--version`, `-V` | Print `rws <version>` |
| `--help` | Print usage and every flag with its environment variable |
| `--check[=<file>]` | Validate the config file (default: `RWS_CONFIG_FILE`, else `./rws.config.toml`); exit `0` if no errors, `1` otherwise |
| `--format=json` | With `--check`, print the report as JSON |

`--windows-service=<directory>` (Windows) runs rws as a service of the Service Control Manager, serving `<directory>` — see [Windows](/deployment/windows/).

## Quick-start examples

### Development server (HTTP only)

```bash
cargo run -- --ip=127.0.0.1 --port=7878
```

### HTTPS with HTTP/2 and HTTP/3

```bash
cargo run -- --tls-cert-file=cert.pem --tls-key-file=key.pem
```

### Locked-down CORS for production

```bash
rws \
  --port=443 \
  --tls-cert-file=/etc/ssl/server.pem \
  --tls-key-file=/etc/ssl/server.key \
  --cors-allow-all=false \
  --cors-allow-origins=https://app.example.com \
  --cors-allow-methods=GET,POST \
  --cors-allow-headers=content-type,authorization \
  --request-allocation-size-in-bytes=65536
```

### Override a single value from the config file

CLI flags always win over `rws.config.toml`. Use this pattern to temporarily
change a setting without editing the file:

```bash
# rws.config.toml has port = 7878; override to 9090 for this run only
rws --port=9090
```

## Full flag reference

`rws --help` prints every flag with its environment variable and a one-line
description, grouped as above. The tables on this page list the same flags;
a test (`cli_args_page_lists_every_flag`) fails when the two differ.
