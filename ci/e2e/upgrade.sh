#!/usr/bin/env bash
# Upgrade from the previous release to this build, and roll back — the
# runbook on deployment/upgrades.md, against two real binaries:
#
#   1. both versions accept the same configuration (`rws --check`);
#   2. the previous release serves static files, a proxied route and the
#      admin API, writing an audit log;
#   3. this build starts beside it on the same files (a rolling upgrade has
#      both versions serving at once) and answers exactly the same;
#   4. the previous release gets SIGTERM with a request in flight: /readyz
#      turns 503, the request finishes, the process exits 0;
#   5. this build reads and extends the audit log the previous one wrote,
#      and the previous one still verifies it afterwards;
#   6. rollback: the previous release starts again on the state this build
#      wrote and answers as before.
#
#   ci/e2e/upgrade.sh <previous-rws> <current-rws>
set -euo pipefail

abs() { echo "$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"; }
PREV=$(abs "$1")
CUR=$(abs "$2")
WORK="$(mktemp -d)"
PIDS=()
cleanup() {
  for pid in "${PIDS[@]}"; do kill "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT
fail() { echo "FAIL: $*"; tail -20 "$WORK"/*.log 2>/dev/null || true; exit 1; }
pass() { echo "ok: $*"; }
cd "$WORK"

echo "previous: $("$PREV" --version)"
echo "current:  $("$CUR" --version)"

BACKEND=18613
cat > backend.py <<'PY'
import http.server, sys, time
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.endswith("/slow"):
            time.sleep(3)
        body = ("backend " + self.path + "\n").encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a):
        pass
http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
PY
python3 backend.py "$BACKEND" & PIDS+=($!)

mkdir www && echo "hello from the upgrade test" > www/index.html
config() { # <port> <admin port>
  cat <<TOML
port = $1
shutdown_delay_secs = 1
shutdown_timeout_secs = 10

[admin]
listen = "127.0.0.1:$2"
token_env = "E2E_ADMIN_TOKEN"
audit_log = "$WORK/audit.log"

[[upstream]]
name = "app"
backends = ["127.0.0.1:$BACKEND"]

[[route]]
  [route.match]
  path = "/api/*"

  [route.action]
  type = "proxy"
  upstream = "app"
TOML
}
config 18611 18612 > a.toml   # replica A
config 18621 18622 > b.toml   # replica B
export E2E_ADMIN_TOKEN="e2e-$RANDOM-token"

# ── 1. the same configuration on both versions ──────────────────────────────
"$PREV" --check=a.toml >check-prev.log 2>&1 || fail "the previous release rejects the config: $(cat check-prev.log)"
"$CUR" --check=a.toml >check-cur.log 2>&1 || fail "this build rejects a config the previous release accepts: $(cat check-cur.log)"
pass "rws --check: both versions accept the configuration"

start() { # <binary> <config> <log>
  (cd www && exec env RWS_CONFIG_FILE="../$2" "$1" >"../$3" 2>&1) & PIDS+=($!)
  local port
  port=$(sed -n 's/^port = //p' "$2")
  for _ in $(seq 1 100); do
    curl -sf -o /dev/null "http://127.0.0.1:$port/readyz" && return 0
    sleep 0.1
  done
  fail "$1 didn't become ready on $port"
}
answers() { # <port>: what clients see, status and body
  for path in / /index.html /api/hello /api/v1/items?x=1 /missing /healthz; do
    printf '%s ' "$path"
    curl -s -w ' %{http_code}\n' "http://127.0.0.1:$1$path"
  done
}
admin() { # <admin port> <method> <path> [body]
  curl -sf -X "$2" -H "Authorization: Bearer $E2E_ADMIN_TOKEN" ${4:+-d "$4"} \
    "http://127.0.0.1:$1/admin/api/v1$3"
}

# ── 2. the previous release serves ──────────────────────────────────────────
start "$PREV" a.toml prev.log
PREV_PID=${PIDS[-1]}
answers 18611 > before.txt
grep -q "^/ hello from the upgrade test" before.txt || fail "static file: $(cat before.txt)"
grep -q "^/api/hello backend /api/hello" before.txt || fail "proxy route: $(cat before.txt)"
admin 18612 PUT /maintenance '{"active":true}' >/dev/null || fail "admin API on the previous release"
admin 18612 PUT /maintenance '{"active":false}' >/dev/null
[ -s audit.log ] || fail "the previous release wrote no audit log"
pass "the previous release serves static files, the proxy route and the admin API"

# ── 3. both versions at once, same answers ──────────────────────────────────
start "$CUR" b.toml cur.log
CUR_PID=${PIDS[-1]}
answers 18621 > during.txt
diff before.txt during.txt || fail "this build answers differently from the previous release"
answers 18611 | diff before.txt - || fail "the previous release changed while this build ran beside it"
admin 18622 PUT /maintenance '{"active":true}' >/dev/null || fail "admin API on this build"
admin 18622 PUT /maintenance '{"active":false}' >/dev/null
pass "mixed versions: both serve, identically, on the same files"

# ── 4. the previous release drains ──────────────────────────────────────────
curl -s -o slow.txt -w '%{http_code}' http://127.0.0.1:18611/api/slow > slow.code &
SLOW=$!
sleep 0.5
kill -TERM "$PREV_PID"
sleep 0.3
[ "$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18611/readyz)" = 503 ] \
  || fail "/readyz didn't turn 503 after SIGTERM"
wait "$SLOW" || true
[ "$(cat slow.code)" = 200 ] && grep -q "backend /api/slow" slow.txt \
  || fail "the request in flight at SIGTERM didn't finish: $(cat slow.code) $(cat slow.txt)"
rc=0; wait "$PREV_PID" || rc=$?
[ "$rc" = 0 ] || fail "the previous release exited $rc on SIGTERM"
answers 18621 | diff before.txt - || fail "this build changed after the previous one stopped"
pass "SIGTERM: not ready, the request in flight finished, exit 0; this build serves on"

# ── 5. state written by one version, read by the other ──────────────────────
"$CUR" ctl audit --verify "$WORK/audit.log" > verify-cur.txt || fail "this build can't verify the audit log: $(cat verify-cur.txt)"
grep -q "intact — 4 entries" verify-cur.txt || fail "audit log: $(cat verify-cur.txt)"
"$PREV" ctl audit --verify "$WORK/audit.log" > verify-prev.txt || fail "the previous release can't verify the log this build extended: $(cat verify-prev.txt)"
pass "audit log: one hash chain across both versions, verified by each"

# ── 6. rollback ─────────────────────────────────────────────────────────────
kill -TERM "$CUR_PID"; wait "$CUR_PID" || fail "this build exited non-zero on SIGTERM"
start "$PREV" a.toml prev-again.log
answers 18611 | diff before.txt - || fail "the previous release answers differently after rolling back"
admin 18612 GET /audit/verify | grep -q '"ok":true' || fail "after rollback the audit log doesn't verify"
pass "rollback: the previous release runs again on the state this build left"

echo "upgrade $("$PREV" --version) → $("$CUR" --version) and back: ok"
