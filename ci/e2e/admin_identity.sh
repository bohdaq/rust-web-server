#!/usr/bin/env bash
# Admin identity (18.41.0, #105) against the rws binary: LDAP sign-in over
# ldaps:// against a real OpenLDAP (private CA, memberOf overlay, a service
# account and a group search), Basic auth for scripts, wrong passwords and
# users without a group, roles scoped to hosts (purge one route's cache,
# not another's); then SCIM: the scim2-tester conformance checks, and a
# sign-in refused until the user is provisioned and again once deactivated.
#
#   ci/e2e/admin_identity.sh <path-to-rws> [slapd] [scim2]
#
# Needs slapd and ldap-utils (apt), openssl, curl, python3, and scim2 from
# scim2-cli (pip install scim2-cli==0.8.0 scim2-tester==0.6.6).
set -euo pipefail

RWS="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
SLAPD="${2:-$(command -v slapd || echo /usr/sbin/slapd)}"
SCIM2="${3:-$(command -v scim2 || true)}"
WORK="$(mktemp -d)"
PIDS=()
cleanup() {
  for pid in "${PIDS[@]}"; do kill "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  [ -n "${KEEP:-}" ] || rm -rf "$WORK"
}
trap cleanup EXIT
fail() { echo "FAIL: $*"; tail -30 "$WORK"/*.log 2>/dev/null || true; exit 1; }
pass() { echo "ok: $*"; }
cd "$WORK"

wait_for() { # <url>
  for _ in $(seq 1 100); do curl -s -o /dev/null "$1" && return 0; sleep 0.1; done
  return 1
}

# ── OpenLDAP with ldaps:// from a private CA ──────────────────────────────────
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=e2e CA" -keyout ca.key -out ca.pem >/dev/null 2>&1
openssl req -newkey rsa:2048 -nodes -subj "/CN=127.0.0.1" -keyout server.key -out server.csr >/dev/null 2>&1
printf 'subjectAltName=IP:127.0.0.1,DNS:localhost\n' > san.ext
openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -CAcreateserial -days 2 -extfile san.ext -out server.pem >/dev/null 2>&1
mkdir db
# A copy of slapd: Ubuntu's AppArmor profile confines /usr/sbin/slapd to /etc/ldap and /var/lib/ldap.
cp "$SLAPD" ./slapd
cat > slapd.conf <<CONF
include /etc/ldap/schema/core.schema
include /etc/ldap/schema/cosine.schema
include /etc/ldap/schema/inetorgperson.schema
modulepath /usr/lib/ldap
moduleload back_mdb
moduleload memberof
pidfile $WORK/slapd.pid
TLSCACertificateFile $WORK/ca.pem
TLSCertificateFile $WORK/server.pem
TLSCertificateKeyFile $WORK/server.key
database mdb
suffix "dc=example,dc=test"
rootdn "cn=admin,dc=example,dc=test"
rootpw admin-secret
directory $WORK/db
overlay memberof
CONF
./slapd -f slapd.conf -h "ldap://127.0.0.1:18389/ ldaps://127.0.0.1:18636/" -d 0 >slapd.log 2>&1 &
PIDS+=($!)
for _ in $(seq 1 100); do ldapsearch -x -H ldap://127.0.0.1:18389 -b "" -s base >/dev/null 2>&1 && break; sleep 0.1; done
ldapadd -x -H ldap://127.0.0.1:18389 -D "cn=admin,dc=example,dc=test" -w admin-secret >ldapadd.log 2>&1 <<'LDIF' || fail "ldapadd: $(cat ldapadd.log)"
dn: dc=example,dc=test
objectClass: dcObject
objectClass: organization
o: e2e
dc: example

dn: ou=people,dc=example,dc=test
objectClass: organizationalUnit
ou: people

dn: ou=groups,dc=example,dc=test
objectClass: organizationalUnit
ou: groups

dn: uid=ann,ou=people,dc=example,dc=test
objectClass: inetOrgPerson
uid: ann
cn: Ann
sn: Admin
mail: ann@example.test
userPassword: ann-password

dn: uid=carol,ou=people,dc=example,dc=test
objectClass: inetOrgPerson
uid: carol
cn: Carol
sn: Shop
mail: carol@example.test
userPassword: carol-password

dn: uid=bob,ou=people,dc=example,dc=test
objectClass: inetOrgPerson
uid: bob
cn: Bob
sn: Nobody
userPassword: bob-password

dn: cn=rws-ops,ou=groups,dc=example,dc=test
objectClass: groupOfNames
cn: rws-ops
member: uid=ann,ou=people,dc=example,dc=test

dn: cn=shop-team,ou=groups,dc=example,dc=test
objectClass: groupOfNames
cn: shop-team
member: uid=carol,ou=people,dc=example,dc=test
LDIF
ldapsearch -x -H ldaps://127.0.0.1:18636 -b "uid=ann,ou=people,dc=example,dc=test" memberOf 2>/dev/null | grep -q "memberOf: cn=rws-ops" \
  || LDAPTLS_CACERT="$WORK/ca.pem" ldapsearch -x -H ldaps://127.0.0.1:18636 -b "uid=ann,ou=people,dc=example,dc=test" memberOf | grep -q "memberOf: cn=rws-ops" \
  || fail "OpenLDAP didn't set memberOf"
pass "OpenLDAP serves ldaps:// with memberOf"

# ── rws: LDAP sign-in, scoped roles ───────────────────────────────────────────
export E2E_ADMIN_TOKEN="admin-token-0123456789"
export E2E_LDAP_BIND_PASSWORD="admin-secret"
export E2E_SESSION_SECRET="session-secret-0123456789-0123456789"
export E2E_SCIM_TOKEN="scim-token-0123456789-0123456789-0123"
ADMIN=http://127.0.0.1:18462
API=$ADMIN/admin/api/v1

write_config() { # <extra [admin] lines>
  cat > rws.config.toml <<TOML
port = 18461
[admin]
listen = "127.0.0.1:18462"
token_env = "E2E_ADMIN_TOKEN"
ldap_url = "ldaps://127.0.0.1:18636"
ldap_ca_file = "$WORK/ca.pem"
ldap_bind_dn = "cn=admin,dc=example,dc=test"
ldap_bind_password_env = "E2E_LDAP_BIND_PASSWORD"
ldap_user_base = "ou=people,dc=example,dc=test"
ldap_group_base = "ou=groups,dc=example,dc=test"
ldap_roles = ["rws-ops=operator", "shop-team=operator@shop.example.com"]
session_secret_env = "E2E_SESSION_SECRET"
$1

[[route]]
name = "shop"
[route.match]
host = "shop.example.com"
path = "/*"
[route.action]
type = "respond"
[route.action.respond]
status = 200
body = "shop"
[route.middleware.cache]
ttl_secs = 60

[[route]]
name = "blog"
[route.match]
host = "blog.example.com"
path = "/*"
[route.action]
type = "respond"
[route.action.respond]
status = 200
body = "blog"
[route.middleware.cache]
ttl_secs = 60
TOML
}

start_rws() { # <log>
  "$RWS" >"$1" 2>&1 &
  PIDS+=($!)
  RWS_PID=$!
  wait_for "$API/auth" || fail "the admin listener didn't start"
}

write_config ""
"$RWS" --check=rws.config.toml >check.log 2>&1 || fail "rws --check: $(cat check.log)"
pass "rws --check accepts the LDAP settings"
start_rws rws.log

curl -s "$API/auth" | grep -q '"ldap":true' || fail "/auth doesn't offer LDAP"
sign_in() { # <user> <password> → status; cookie jar cookies-<user>
  curl -s -o "signin-$1.json" -w '%{http_code}' -c "cookies-$1" -H 'Content-Type: application/json' \
    -d "{\"username\":\"$1\",\"password\":\"$2\"}" "$ADMIN/admin/auth/ldap"
}
[ "$(sign_in ann ann-password)" = 200 ] || fail "ann couldn't sign in: $(cat signin-ann.json)"
grep -q '"role":"operator"' signin-ann.json || fail "ann's role: $(cat signin-ann.json)"
curl -s -b cookies-ann "$API/whoami" | grep -q '"user":"ann".*"via":"ldap"' || fail "the session cookie doesn't sign ann in"
[ "$(curl -s -o /dev/null -w '%{http_code}' -b cookies-ann -X PUT -d '{"active":false}' "$API/maintenance")" = 403 ] || fail "a cookie change without X-Rws-Admin passed"
[ "$(curl -s -o /dev/null -w '%{http_code}' -b cookies-ann -H 'X-Rws-Admin: 1' -X PUT -d '{"active":false}' "$API/maintenance")" = 200 ] || fail "ann (operator) couldn't switch maintenance"
pass "LDAP sign-in: a session cookie, CSRF header for changes"

[ "$(curl -s -o /dev/null -w '%{http_code}' -u ann:ann-password "$API/whoami")" = 200 ] || fail "Basic auth with directory credentials"
[ "$(curl -s -o /dev/null -w '%{http_code}' -u ann:wrong "$API/whoami")" = 401 ] || fail "a wrong password over Basic"
[ "$(sign_in ann wrong)" = 401 ] || fail "a wrong password signed in"
[ "$(sign_in nobody x)" = 401 ] || fail "an unknown user signed in"
[ "$(sign_in 'a*' x)" = 401 ] || fail "a wildcard user name signed in"
[ "$(sign_in bob bob-password)" = 403 ] || fail "bob (no group) wasn't refused: $(cat signin-bob.json)"
grep -q "ldap_roles" signin-bob.json || fail "bob's refusal doesn't say why: $(cat signin-bob.json)"
pass "wrong passwords, unknown users, a user without a role: refused"

[ "$(sign_in carol carol-password)" = 200 ] || fail "carol couldn't sign in: $(cat signin-carol.json)"
grep -q '"role":"operator@shop.example.com"' signin-carol.json || fail "carol's grants: $(cat signin-carol.json)"
carol() { curl -s -o carol.json -w '%{http_code}' -b cookies-carol -H 'X-Rws-Admin: 1' "$@"; }
[ "$(carol -X DELETE "$API/caches/route:shop")" = 200 ] || fail "carol couldn't purge the shop's cache: $(cat carol.json)"
[ "$(carol -X DELETE "$API/caches/route:blog")" = 403 ] || fail "carol purged the blog's cache"
grep -q "for blog.example.com" carol.json || fail "the refusal doesn't name the host: $(cat carol.json)"
[ "$(carol -X PUT -d '{"active":true}' "$API/maintenance")" = 403 ] || fail "carol switched maintenance for the whole server"
[ "$(carol "$API/caches")" = 200 ] && grep -q 'route:shop' carol.json && ! grep -q 'route:blog' carol.json || fail "carol's cache list: $(cat carol.json)"
pass "a role scoped to shop.example.com: the shop's cache, not the blog's, nothing global"

curl -s -H "Authorization: Bearer $E2E_ADMIN_TOKEN" "$API/audit?n=50" | grep -q '"user":"carol","role":"operator@shop.example.com","via":"ldap"' || fail "carol isn't in the audit log with her grants"
pass "the audit log records grants"

# A short burst of wrong passwords is throttled.
for _ in 1 2 3 4 5; do sign_in carol wrong >/dev/null; done
[ "$(sign_in carol carol-password)" = 429 ] || fail "failed sign-ins aren't throttled"
pass "failed sign-ins are throttled"
kill "$RWS_PID"; wait "$RWS_PID" 2>/dev/null || true

# ── SCIM ──────────────────────────────────────────────────────────────────────
write_config "scim_token_env = \"E2E_SCIM_TOKEN\"
scim_store = \"$WORK/scim-store.json\""
start_rws rws-scim.log
SCIM=$ADMIN/admin/scim/v2
if [ -n "$SCIM2" ]; then
  "$SCIM2" --url "$SCIM" -h "Authorization: Bearer $E2E_SCIM_TOKEN" test --check-status-code --check-content-type --strict --format jsonl >scim-test.jsonl 2>scim-test.log \
    || true
  python3 - scim-test.jsonl <<'PY' || fail "scim2-tester: $(grep -v '"SUCCESS"' scim-test.jsonl | head -20) $(cat scim-test.log)"
import json, sys, collections
counts, bad = collections.Counter(), []
for line in open(sys.argv[1]):
    try:
        result = json.loads(line)
    except ValueError:
        continue
    counts[result.get("status")] += 1
    if result.get("status") not in ("SUCCESS", "SKIPPED"):
        bad.append(result)
print(dict(counts))
# The skipped checks are POST .search, which rws doesn't offer.
sys.exit(1 if bad or counts["SUCCESS"] < 140 or counts["SKIPPED"] > 4 else 0)
PY
  pass "scim2-tester: every check passes (strict)"
else
  echo "skip: scim2 not installed"
fi

scim() { curl -s -o scim.json -w '%{http_code}' -H "Authorization: Bearer $E2E_SCIM_TOKEN" -H 'Content-Type: application/scim+json' "$@"; }
[ "$(sign_in ann ann-password)" = 403 ] && grep -q "isn't provisioned" signin-ann.json || fail "an unprovisioned user signed in: $(cat signin-ann.json)"
[ "$(scim -X POST -d '{"schemas":["urn:ietf:params:scim:schemas:core:2.0:User"],"userName":"ann@example.test","active":true}' "$SCIM/Users")" = 201 ] || fail "provisioning: $(cat scim.json)"
ANN_ID=$(python3 -c 'import json,sys; print(json.load(open("scim.json"))["id"])')
[ "$(sign_in ann ann-password)" = 200 ] || fail "a provisioned user couldn't sign in: $(cat signin-ann.json)"
curl -s -b cookies-ann "$API/whoami" | grep -q '"user":"ann@example.test"' || fail "the provisioned name isn't the session's"
[ "$(scim -X PATCH -d '{"schemas":["urn:ietf:params:scim:api:messages:2.0:PatchOp"],"Operations":[{"op":"Replace","path":"active","value":"False"}]}' "$SCIM/Users/$ANN_ID")" = 200 ] || fail "deactivating: $(cat scim.json)"
[ "$(curl -s -o whoami.json -w '%{http_code}' -b cookies-ann "$API/whoami")" = 403 ] && grep -q deactivated whoami.json || fail "a deactivated user's session still works: $(cat whoami.json)"
[ "$(curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $E2E_SCIM_TOKEN" "$API/status")" = 401 ] || fail "the SCIM token opened the admin API"
[ "$(curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $E2E_ADMIN_TOKEN" "$SCIM/Users")" = 401 ] || fail "an admin token opened SCIM"
curl -s -H "Authorization: Bearer $E2E_ADMIN_TOKEN" "$API/audit?n=50" | grep -q 'active true → false' || fail "the deactivation isn't audited"
pass "SCIM: provisioned, signed in, deactivated, refused at once; audited"

kill "$RWS_PID"; wait "$RWS_PID" 2>/dev/null || true
start_rws rws-scim2.log
[ "$(scim "$SCIM/Users?filter=userName%20eq%20%22ann@example.test%22")" = 200 ] && grep -q '"totalResults":1' scim.json || fail "the SCIM store didn't survive a restart: $(cat scim.json)"
pass "SCIM users survive a restart"
echo "admin identity: all checks passed"
