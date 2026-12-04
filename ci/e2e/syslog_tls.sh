#!/usr/bin/env bash
# Access-log lines in Common Event Format, over syslog over TLS (RFC 5425),
# into a real rsyslog (imtcp with the gtls stream driver, client
# certificates required):
#
#   1. rws with the private CA and a client certificate: every request
#      arrives as one RFC 5424 message whose MSG is a CEF line;
#   2. without a client certificate rsyslog refuses the handshake and rws
#      says so, without failing a request;
#   3. a CA that didn't sign rsyslog's certificate: rws refuses the server.
#
#   ci/e2e/syslog_tls.sh <rws> [rsyslogd]
#
# Needs openssl and rsyslog with rsyslog-gnutls (apt-get install rsyslog
# rsyslog-gnutls).
set -euo pipefail
RWS=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
RSYSLOGD=${2:-$(command -v rsyslogd || echo /usr/sbin/rsyslogd)}
WORK="$(mktemp -d)"
PIDS=()
cleanup() {
  for pid in "${PIDS[@]}"; do kill "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT
fail() { echo "FAIL: $*"; for f in "$WORK"/*.log "$WORK"/received.txt; do [ -f "$f" ] && { echo "== $f"; tail -20 "$f"; }; done; exit 1; }
pass() { echo "ok: $*"; }
cd "$WORK"
# A copy, outside the AppArmor profile Ubuntu attaches to /usr/sbin/rsyslogd
# (it would refuse this directory's files), as ci/e2e/acme_dns01.sh does for BIND.
cp "$RSYSLOGD" "$WORK/rsyslogd"
RSYSLOGD="$WORK/rsyslogd"

# ── a private CA, rsyslog's certificate, rws's client certificate ───────────
cert() { # <name> <subject> [<san>]
  openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj "/CN=$2" \
    -keyout "$1.key" -out "$1.csr" 2>/dev/null
  printf 'basicConstraints=CA:FALSE\n%s\n' "${3:+subjectAltName=$3}" > "$1.ext"
  openssl x509 -req -in "$1.csr" -CA ca.pem -CAkey ca.key -CAcreateserial -days 2 \
    -extfile "$1.ext" -out "$1.pem" 2>/dev/null
}
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj "/CN=e2e syslog CA" \
  -keyout ca.key -out ca.pem -days 2 2>/dev/null
cert server localhost "DNS:localhost"
cert client web-1
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj "/CN=another CA" \
  -keyout other-ca.key -out other-ca.pem -days 2 2>/dev/null

# ── rsyslog: TLS on 16514, client certificates from the CA required ─────────
SYSLOG_PORT=16514
cat > rsyslog.conf <<CONF
global(workDirectory="$WORK"
       DefaultNetstreamDriver="gtls"
       DefaultNetstreamDriverCAFile="$WORK/ca.pem"
       DefaultNetstreamDriverCertFile="$WORK/server.pem"
       DefaultNetstreamDriverKeyFile="$WORK/server.key")
module(load="imtcp" StreamDriver.Name="gtls" StreamDriver.Mode="1" StreamDriver.AuthMode="x509/certvalid")
input(type="imtcp" port="$SYSLOG_PORT")
template(name="raw" type="string" string="%rawmsg%\n")
action(type="omfile" file="$WORK/received.txt" template="raw")
CONF
"$RSYSLOGD" -N1 -f rsyslog.conf > rsyslog-check.log 2>&1 || fail "rsyslog rejects its config: $(cat rsyslog-check.log)"
"$RSYSLOGD" -n -f rsyslog.conf -i "$WORK/rsyslog.pid" > rsyslog.log 2>&1 & PIDS+=($!)
for _ in $(seq 1 50); do
  (exec 3<>/dev/tcp/127.0.0.1/$SYSLOG_PORT) 2>/dev/null && break
  sleep 0.1
done

mkdir www && echo "hello" > www/index.html
start_rws() { # <port> <log> <extra toml>
  cat > "rws-$1.toml" <<TOML
port = $1
log_format = "cef"
access_log_syslog = "tls://localhost:$SYSLOG_PORT"
$3
TOML
  (cd www && exec env RWS_CONFIG_FILE="../rws-$1.toml" HOSTNAME=e2e-web "$RWS" >"../$2" 2>&1) & PIDS+=($!)
  for _ in $(seq 1 100); do
    curl -sf -o /dev/null "http://127.0.0.1:$1/healthz" && return 0
    sleep 0.1
  done
  fail "rws didn't start on $1"
}
wait_for() { # <pattern> <seconds>
  for _ in $(seq 1 $(($2 * 10))); do
    grep -q "$1" received.txt 2>/dev/null && return 0
    sleep 0.1
  done
  return 1
}

# ── 1. mutual TLS: CEF lines arrive ─────────────────────────────────────────
cat > check.toml <<TOML
log_format = "cef"
access_log_syslog = "tls://localhost:$SYSLOG_PORT"
access_log_syslog_ca_file = "$WORK/ca.pem"
access_log_syslog_client_cert_file = "$WORK/client.pem"
access_log_syslog_client_key_file = "$WORK/client.key"
TOML
"$RWS" --check=check.toml > check.log 2>&1 || fail "rws --check refuses the settings: $(cat check.log)"
start_rws 18631 rws-mtls.log "access_log_syslog_ca_file = \"$WORK/ca.pem\"
access_log_syslog_client_cert_file = \"$WORK/client.pem\"
access_log_syslog_client_key_file = \"$WORK/client.key\""
curl -s -o /dev/null -A "e2e-agent/1.0" http://127.0.0.1:18631/
curl -s -o /dev/null "http://127.0.0.1:18631/missing?token=x%3Dy"
wait_for "requestMethod=GET request=/missing" 10 || fail "no CEF line for /missing reached rsyslog"
line=$(grep "request=/missing" received.txt | head -1)
echo "$line"
case "$line" in
  "<134>1 "*" e2e-web rws "*" access - CEF:0|rws|rws|"*"|404|Not Found|5|rt="*) ;;
  *) fail "not an RFC 5424 message carrying a CEF line: $line" ;;
esac
echo "$line" | grep -q " src=127.0.0.1 requestMethod=GET request=/missing?token\\\\=x%3Dy app=HTTP/1.1 outcome=404 " \
  || fail "CEF extension: $line"
grep "request=/ " received.txt | grep -q "outcome=200 .*requestClientApplication=e2e-agent/1.0" \
  || fail "the 200 with its user agent: $(cat received.txt)"
pass "mutual TLS: RFC 5424 messages with CEF lines in rsyslog"

# ── 2. no client certificate: refused, requests still served ────────────────
before=$(wc -l < received.txt)
start_rws 18632 rws-anon.log "access_log_syslog_ca_file = \"$WORK/ca.pem\""
[ "$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18632/)" = 200 ] || fail "a request failed while syslog refuses"
for _ in $(seq 1 50); do grep -q "syslog" rws-anon.log && break; sleep 0.1; done
grep -q "access log: syslog" rws-anon.log || fail "rws didn't report the refused connection: $(cat rws-anon.log)"
sleep 1
[ "$(wc -l < received.txt)" = "$before" ] || fail "rsyslog accepted lines from a client without a certificate"
pass "without a client certificate rsyslog refuses; rws says so and keeps serving"

# ── 3. the wrong CA: rws refuses the server ─────────────────────────────────
start_rws 18633 rws-wrong-ca.log "access_log_syslog_ca_file = \"$WORK/other-ca.pem\"
access_log_syslog_client_cert_file = \"$WORK/client.pem\"
access_log_syslog_client_key_file = \"$WORK/client.key\""
curl -s -o /dev/null "http://127.0.0.1:18633/wrong-ca"
for _ in $(seq 1 50); do grep -q "syslog" rws-wrong-ca.log && break; sleep 0.1; done
grep -qi "access log: syslog.*certificate\|access log: syslog.*UnknownIssuer" rws-wrong-ca.log \
  || fail "rws didn't refuse a server certificate from another CA: $(cat rws-wrong-ca.log)"
sleep 1
! grep -q "request=/wrong-ca" received.txt || fail "a line reached a server rws shouldn't trust"
pass "a server certificate from another CA is refused"

echo "syslog over TLS with CEF lines: ok"
