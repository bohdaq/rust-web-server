#!/usr/bin/env bash
# Graceful shutdown keeps downloads that are in flight (#75): a 64 MB file
# fetched at 16 MB/s (about 4 s), SIGTERM half a second in. rws must keep
# sending through shutdown_delay_secs and the drain (up to
# shutdown_timeout_secs), so curl gets the whole file and both exit 0 — once
# over HTTP/1.1 (sendfile) and once over h2c (HTTP/2 DATA frames). It used to
# exit when the delay ended, cutting the body off (curl exit 18).
#
#   ci/e2e/shutdown_drain.sh <path-to-rws>
set -euo pipefail

RWS="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
WORK="$(mktemp -d)"
PID=""
cleanup() {
  [ -n "$PID" ] && kill "$PID" 2>/dev/null || true
  wait 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT
fail() { echo "FAIL: $*"; tail -30 "$WORK"/rws-*.log 2>/dev/null || true; exit 1; }
pass() { echo "ok: $*"; }

SIZE=$((64 * 1024 * 1024))
mkdir "$WORK/www"
head -c "$SIZE" /dev/zero > "$WORK/www/big.bin"

download_across_sigterm() {
  local name=$1 port=$2; shift 2
  (cd "$WORK/www" && exec env RWS_CONFIG_PORT="$port" RWS_CONFIG_LOG_FORMAT=off \
    RWS_CONFIG_SHUTDOWN_DELAY_SECS=1 RWS_CONFIG_SHUTDOWN_TIMEOUT_SECS=25 \
    "$RWS" >"$WORK/rws-$name.log" 2>&1) &
  PID=$!
  for _ in $(seq 1 100); do curl -sf -o /dev/null "http://127.0.0.1:$port/healthz" && break; sleep 0.1; done
  curl -sf -o /dev/null "http://127.0.0.1:$port/healthz" || fail "$name: rws didn't start"

  curl -s "$@" --limit-rate 16M -o "$WORK/got-$name.bin" \
    -w '%{http_code} %{http_version} %{size_download} %{exitcode}\n' \
    "http://127.0.0.1:$port/big.bin" > "$WORK/curl-$name.txt" &
  local curl_pid=$!
  sleep 0.5
  kill -TERM "$PID"
  local started=$SECONDS
  wait "$curl_pid" || true
  local rws_status=0
  wait "$PID" || rws_status=$?
  PID=""

  read -r code version bytes exit_code < "$WORK/curl-$name.txt"
  [ "$code" = 200 ] || fail "$name: status $code"
  [ "$exit_code" = 0 ] || fail "$name: curl exit $exit_code after $bytes of $SIZE bytes — cut off at shutdown"
  [ "$bytes" = "$SIZE" ] || fail "$name: $bytes of $SIZE bytes"
  cmp -s "$WORK/got-$name.bin" "$WORK/www/big.bin" || fail "$name: the file differs"
  [ "$rws_status" = 0 ] || fail "$name: rws exited $rws_status"
  [ $((SECONDS - started)) -lt 25 ] || fail "$name: shutdown took past shutdown_timeout_secs"
  grep -q "draining in 1 s" "$WORK/rws-$name.log" || fail "$name: no shutdown_delay_secs line"
  pass "$name (HTTP/$version): the whole file across SIGTERM, rws exited 0"
}

download_across_sigterm http1 18751 --http1.1
download_across_sigterm h2c 18752 --http2-prior-knowledge

echo "graceful shutdown keeps in-flight downloads"
