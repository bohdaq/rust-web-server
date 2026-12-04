---
title: Migrating from nginx or Caddy
description: Translate an nginx server block or a Caddyfile into rws.config.toml — static sites, reverse proxies, load balancing, redirects, TLS, auth, rate limits, PHP — directive by directive.
---

An nginx `server` block or a Caddyfile site becomes one `rws.config.toml`: top-level settings for the listener, TLS and logs, and a `[[route]]` per `location` (nginx) or matcher (Caddy). Routes are tried in the order they're written and the first match wins, so put the specific paths first.

Every configuration on this page is checked by the test suite with the same checks as `rws --check`. Check yours the same way before switching traffic:

```bash
rws --check            # exits 1 on errors, like nginx -t / caddy validate
```

## Static site with HTTPS

nginx:

```nginx title="Before: nginx"
server {
    listen 80;
    server_name example.com;
    return 301 https://$host$request_uri;
}
server {
    listen 443 ssl http2;
    server_name example.com;
    ssl_certificate     /etc/letsencrypt/live/example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/example.com/privkey.pem;
    root /var/www/example;
    index index.html;
    gzip on;
    location / { try_files $uri $uri/ /index.html; }
}
```

Caddy:

```text title="Before: Caddyfile"
example.com {
    root * /var/www/example
    encode zstd gzip
    try_files {path} /index.html
    file_server
}
```

rws, with certificates from Let's Encrypt (no certbot), HTTP → HTTPS redirects, and HTTP/3:

```toml title="rws.config.toml"
port               = 443
http_redirect_port = 80          # 301 to HTTPS, and the HTTP-01 challenge
spa_fallback       = "index.html" # try_files … /index.html

[acme]
domains = ["example.com"]
email   = "ops@example.com"
```

Start it in the site's directory (`cd /var/www/example && rws`); in Docker, mount the site at `/srv`. Compression (gzip, br, zstd), `index.html` for directories, `ETag`/`Last-Modified` and `304`s are on by default. With certificates you already have, use `tls_cert_file`/`tls_key_file` instead of `[acme]`.

## Reverse proxy

```nginx title="Before: nginx"
upstream api {
    server 10.0.0.1:3000 weight=3;
    server 10.0.0.2:3000;
}
server {
    listen 443 ssl;
    server_name api.example.com;
    location /api/ {
        proxy_pass http://api/;
        proxy_set_header X-Forwarded-Proto https;
        proxy_read_timeout 60s;
        client_max_body_size 10m;
    }
}
```

```text title="Before: Caddyfile"
api.example.com {
    handle_path /api/* {
        reverse_proxy 10.0.0.1:3000 10.0.0.2:3000 {
            lb_policy weighted_round_robin 3 1
            health_uri /healthz
        }
    }
}
```

```toml title="rws.config.toml"
port                   = 443
http_redirect_port     = 80
max_body_size_in_bytes = 10485760    # client_max_body_size 10m (here for every route)

[acme]
domains = ["api.example.com"]
email   = "ops@example.com"

[[upstream]]
name     = "api"
backends = ["10.0.0.1:3000", "10.0.0.2:3000"]
weights  = [3, 1]

[upstream.health_check]
path          = "/healthz"
interval_secs = 10

[[route]]
name = "api"

[route.match]
host = "api.example.com"
path = "/api/*"

[route.action]
type = "proxy"

[route.action.proxy]
upstream          = "api"
strip_path_prefix = "/api"           # proxy_pass http://api/;  /  handle_path
read_timeout_ms   = 60000            # proxy_read_timeout 60s
```

rws sets `X-Forwarded-For`, `X-Forwarded-Proto` and `X-Forwarded-Host` itself. WebSocket upgrades go through the same route, with no `proxy_set_header Upgrade` lines. Keep-alive connections to the backends are pooled.

## Directive by directive

| nginx | Caddy | rws.config.toml |
|---|---|---|
| `listen 443 ssl` | (automatic) | `port = 443` and a certificate (`[acme]` or `tls_cert_file`) |
| `listen 80` + `return 301 https://…` | (automatic) | `http_redirect_port = 80` |
| `ssl_certificate` / `ssl_certificate_key` | `tls cert.pem key.pem` | `tls_cert_file` / `tls_key_file` |
| certbot | (automatic) | `[acme] domains`, `email` ([Automatic HTTPS](/features/acme/)) |
| — | `tls internal` | `tls = "internal"` |
| — | `on_demand_tls` | `[acme] on_demand = true`, `on_demand_ask` |
| `server_name a.com` + its own cert | one site block per name | `[[virtual_host]] domain`, `cert_file`, `key_file`; `[route.match] host` ([Virtual hosting](/features/virtual-hosting/)) |
| `root` + `location /` | `root` + `file_server` | the working directory, or `type = "static"` with `root` |
| `try_files $uri /index.html` | `try_files {path} /index.html` | `spa_fallback = "index.html"` |
| `autoindex on` | `file_server browse` | `directory_listing = true` |
| `gzip on` / `brotli on` | `encode zstd gzip` | on by default |
| `expires` / `add_header Cache-Control` on static files | `header Cache-Control` | `static_cache_control` |
| `location /api/ { proxy_pass … }` | `reverse_proxy /api/*` | `[[route]]` with `path = "/api/*"` and `type = "proxy"` |
| `proxy_pass http://up/;` (strips the prefix) | `handle_path` | `strip_path_prefix` |
| `upstream { server … weight=3; }` | `lb_policy` | `[[upstream]] backends`, `weights`, `strategy` |
| `ip_hash` | `lb_policy ip_hash` | `strategy = "ip_hash"` |
| `least_conn` | `lb_policy least_conn` | `strategy = "least_connections"` |
| `max_fails` / `fail_timeout` | `health_uri`, passive health | `[upstream.health_check]`, `[upstream.circuit_breaker]` |
| `proxy_next_upstream` | `lb_retries` | `[upstream.retry]` |
| `proxy_connect_timeout` / `proxy_read_timeout` | `transport http { dial_timeout … }` | `connect_timeout_ms` / `read_timeout_ms` |
| `proxy_set_header` | `header_up` | `[[route.middleware.rewrite.request]]` `type = "header_set"` |
| `add_header` | `header` | `[[route.middleware.rewrite.response]]` `type = "header_set"` |
| `sub_filter` | `replace` (plugin) | `type = "body_replace"` |
| `return 301 https://other/$request_uri` | `redir` | `type = "redirect"`, `location = "https://other$path"` |
| `return 200 'ok'` | `respond` | `type = "respond"` |
| `client_max_body_size` | `request_body max_size` | `max_body_size_in_bytes` (all routes) or the route's own limit |
| `limit_req` | `rate_limit` (plugin) | `[route.middleware.rate_limit]` |
| `allow` / `deny` | `remote_ip` matcher | `[route.middleware.ip_filter]` |
| `auth_basic` + `auth_basic_user_file` | `basic_auth` | `[route.middleware.auth] type = "basic"`, `htpasswd_file` (plain or `{SHA256}` entries, not bcrypt) |
| `auth_request` | `forward_auth` | `ForwardAuthLayer` ([Auth](/features/auth/)) |
| `fastcgi_pass` + `fastcgi_param` | `php_fastcgi` | `type = "fastcgi"` |
| `grpc_pass` | `reverse_proxy h2c://` | `type = "grpc"` |
| `proxy_cache` | `cache` (plugin) | `[route.middleware.cache]` |
| `access_log` | `log` | `access_log`, `log_format` |
| `set_real_ip_from` + `real_ip_header` | `trusted_proxies` | `trusted_proxies` |
| `proxy_protocol` on `listen` | `proxy_protocol` listener wrapper | `proxy_protocol = true` |
| `stream { … }` | `layer4` (plugin) | `[[tcp_proxy]]`, `[[udp_proxy]]` |
| `nginx -t` | `caddy validate` | `rws --check` |
| `nginx -s reload` | `caddy reload` | `kill -HUP`, or `watch = true` |

## Several sites in one file

```nginx title="Before: nginx"
server {
    server_name www.example.com;
    return 301 https://example.com$request_uri;
}
server {
    server_name example.com;
    root /var/www/example;
}
server {
    server_name admin.example.com;
    allow 10.0.0.0/8;
    deny all;
    auth_basic "admin";
    auth_basic_user_file /etc/rws/admin.htpasswd;
    location / { proxy_pass http://127.0.0.1:9000; }
}
```

```toml title="rws.config.toml"
port               = 443
http_redirect_port = 80

[acme]
domains = ["example.com", "www.example.com", "admin.example.com"]
email   = "ops@example.com"

[[upstream]]
name     = "admin"
backends = ["127.0.0.1:9000"]

[[route]]
name = "www-redirect"
[route.match]
host = "www.example.com"
[route.action]
type     = "redirect"
location = "https://example.com$path"
status   = 301

[[route]]
name = "admin"
[route.match]
host = "admin.example.com"
[route.action]
type     = "proxy"
upstream = "admin"
[route.middleware.ip_filter]
allow = ["10.0.0.0/8"]
[route.middleware.auth]
type          = "basic"
htpasswd_file = "/etc/rws/admin.htpasswd"

[[route]]
name = "site"
[route.match]
host = "example.com"
[route.action]
type = "static"
root = "/var/www/example"
```

One certificate covers the three names. For a certificate per name — or names that point at you from other domains — use `[[virtual_host]]` blocks or on-demand TLS.

## PHP

```nginx title="Before: nginx"
server {
    server_name shop.example.com;
    root /var/www/shop/public;
    index index.php;
    location / { try_files $uri $uri/ /index.php?$query_string; }
    location ~ \.php$ {
        fastcgi_pass unix:/run/php/php8.3-fpm.sock;
        include fastcgi_params;
    }
}
```

```text title="Before: Caddyfile"
shop.example.com {
    root * /var/www/shop/public
    php_fastcgi unix//run/php/php8.3-fpm.sock
    file_server
}
```

```toml title="rws.config.toml"
port               = 443
http_redirect_port = 80

[acme]
domains = ["shop.example.com"]
email   = "ops@example.com"

[[route]]
name = "shop"
[route.match]
host = "shop.example.com"
path = "/*"
[route.action]
type             = "fastcgi"
address          = "unix:/run/php/php8.3-fpm.sock"
root             = "/var/www/shop/public"
front_controller = "index.php"
```

Static files under `root` are served directly and everything else goes to `index.php`, as `try_files` does for Laravel, Symfony or WordPress. See [PHP apps](/cookbook/php/).

## Rate limits, headers and a maintenance page

```nginx title="Before: nginx"
limit_req_zone $binary_remote_addr zone=api:10m rate=100r/m;
server {
    location /api/ {
        limit_req zone=api;
        add_header Cache-Control "no-store";
        proxy_set_header X-Env production;
        proxy_pass http://127.0.0.1:3000;
    }
    location = /healthz { return 200 'ok'; }
}
```

```toml title="rws.config.toml"
[[upstream]]
name     = "api"
backends = ["127.0.0.1:3000"]

[[route]]
name = "health"
[route.match]
path = "/healthz"
[route.action]
type         = "respond"
status       = 200
body         = "ok"
content_type = "text/plain"

[[route]]
name = "api"
[route.match]
path = "/api/*"
[route.action]
type     = "proxy"
upstream = "api"
[route.middleware]
rate_limit = { max_requests = 100, window_secs = 60 }

[[route.middleware.rewrite.request]]
type  = "header_set"
name  = "X-Env"
value = "production"

[[route.middleware.rewrite.response]]
type  = "header_set"
name  = "Cache-Control"
value = "no-store"
```

nginx's `limit_req` counts per client address, and so does rws. rws already answers `/healthz` and `/readyz` itself; the `respond` route above shows the directive, not something you need.

## What changes in operation

- **Reload**: `kill -HUP <pid>` re-reads the file and certificates, or set `watch = true` to reload when they change. A file with errors is refused and the running config stays ([Hot reload](/features/hot-reload/)).
- **Logs**: one JSON line per request on stdout by default (`log_format = "combined"` for nginx's format, `access_log` for a file with rotation).
- **Metrics**: `/metrics` in Prometheus format, with request durations and per-upstream counters — nginx needs the stub_status or VTS module for less.
- **One process**: there are no worker processes to size; rws uses one runtime per CPU core.

More: [Config-driven proxy](/proxy/config-driven/) has every route key, [Config file](/configuration/config-file/) every setting, and [the comparison](/reference/compare/) what rws doesn't do that nginx and Caddy do.
