---
title: High availability and upgrades
description: Run rws without a single point of failure, know where its state lives and how to back it up, and upgrade or roll back one replica at a time.
---

This page is the runbook: how many replicas, what each one keeps on disk or
in memory, how to restore it after losing a machine, and how to upgrade
(and roll back) without dropping requests. Every step of the upgrade
section is checked in CI against the latest published release
(`ci/e2e/upgrade.sh`, see [below](#what-ci-checks)).

## Topologies

| Setup | Survives | Shared state |
|---|---|---|
| One process, systemd or a container restart policy | a crash (restarted in about a second) | none needed |
| Two or more replicas behind a load balancer | a machine, a zone, a rolling upgrade | the same config file; Redis for runtime changes |
| Replicas in several regions behind DNS or anycast | a region | one Redis per region, or none (see below) |

rws replicas don't talk to each other. They agree because they run the same
config file, and — when you add one Redis — because runtime changes and
certificates go through it:

- [`[cluster] redis`](/deployment/cluster/): the IP blocklist, maintenance
  mode, drained backends, feature flags and cache purges reach every
  replica within a second.
- [`[acme] redis`](/features/acme/): one certificate order per name, shared
  by every replica, and challenges answered by whichever replica the CA
  reaches.
- [`RedisSessionStore`](/features/sessions/) for apps that keep sessions;
  the in-memory `SessionStore` loses them on restart and isn't shared.

Redis is never on the request path: if it goes away, every replica keeps
serving with what it has and logs the error, and picks up again when Redis
returns. So it doesn't need to be highly available for rws to be, only for
runtime changes to propagate while it's down. Across regions, either give
each region its own Redis (changes made in one region stay there) or run
without one and make runtime changes through the config file, which a
[fleet](/deployment/fleet/) or your deploy tool rolls out everywhere.

Load balancer health checks go to `/readyz` (not ready while starting and
while shutting down) and liveness to `/healthz`; see
[Kubernetes](/deployment/kubernetes/#health-endpoints).

## Where state lives

| State | Where | Lost on restart? | Back up? |
|---|---|---|---|
| Configuration | `rws.config.toml` (`RWS_CONFIG_FILE`), environment, flags | no | yes — keep it in version control |
| TLS certificates and keys you provide | `tls_cert_file`, `tls_key_file`, `[[virtual_host]]` files | no | yes, with the key's secrecy |
| ACME account key, certificates | `.rws/acme/` (the image: `/data`), or Redis with `[acme] redis` | no | the account key; certificates are re-issued if lost, within rate limits |
| Admin audit log | `[admin] audit_log` | no | yes — it's a hash chain, append-only, verify copies with `rws ctl audit --verify FILE` |
| Access log | `access_log` file, or stdout | no | as your log retention requires |
| Blocklist, maintenance, drained backends, flags | memory, and Redis with `[cluster] redis` | yes, without Redis | the Redis key `<prefix>state` |
| Rate-limit counters, response caches in memory, open-file cache | memory | yes | no — they rebuild |
| `CacheLayer::disk` | its directory | no | no — it's a cache |
| Your app's database | wherever `RWS_DB_*` points | no | yes, with the database's own tooling |

A replica holds nothing that another replica can't rebuild from the config
file, the certificates and Redis, so restoring one is: a new machine, the
same binary version, the same files, started.

## Backup and restore

What to copy, and how often:

1. **The config file and certificates** — with every change. They're the
   whole definition of a replica.
2. **`/data` (or `.rws/acme/`)** — after each renewal, or daily. Restoring
   the account key keeps the ACME account (and its rate-limit history);
   without it rws registers a new one on the next start.
3. **The audit log** — rotate and archive it like any log; check each
   archived copy with `rws ctl audit --verify FILE` before you rely on it.
4. **Redis**, if you use it — RDB snapshots or AOF. Losing it costs only
   runtime changes made since the config file was last deployed; replicas
   recreate their heartbeats and ACME state.

Restore drill (worth running once a quarter): start a fresh machine or
container from your image, put the backed-up config, certificates and
`/data` in place, run `rws --check`, start it, and check that `/readyz`
answers `200` and that `rws ctl --admin <host>:<port> status` shows the
replica in the cluster.

## Rolling upgrade

Within a major version a configuration that works on one release works on
the next (the [support policy](/reference/support-policy/)), so replicas of
two adjacent releases can serve side by side while you roll.

1. **Read the changelog** for every release between yours and the target:
   **Changed**, **Deprecated** and **Security** entries. A deprecated
   setting keeps working for the rest of the major version
   ([deprecations](/reference/support-policy/#deprecations)).
2. **Check the config with the new binary**, before anything runs it:

   ```sh
   rws --check=rws.config.toml        # exit 0: ok · 1: errors
   ```

3. **Upgrade one replica.** Send `SIGTERM` (systemd `stop`, Kubernetes pod
   deletion). The replica answers `/readyz` with `503` at once and keeps
   serving for `shutdown_delay_secs` (default 5) so the load balancer
   notices, then stops accepting and waits up to `shutdown_timeout_secs`
   (default 25) for requests still running. Start the new binary on the same
   files.
4. **Watch it** for a few minutes — `/readyz`, the error rate in
   [`/metrics`](/features/metrics/) (`http_server_request_duration_seconds`
   by status), the access log — before the next replica.
5. **Repeat** for the remaining replicas. Kubernetes does steps 3–5 with a
   `RollingUpdate` and a [PodDisruptionBudget](/deployment/kubernetes/#poddisruptionbudget);
   keep `terminationGracePeriodSeconds` at least the delay plus the timeout.

On a single machine, an upgrade is a stop and a start: a few seconds of
refused connections. To avoid even that, put a second replica behind the
load balancer for the duration.

### Version skew

While the roll is under way two releases serve at once. What they share is
designed for that:

- The config file — an older release warns about top-level settings it
  doesn't know and ignores them, and reports unknown keys in proxy tables
  (`[[route]]`, `[[upstream]]`, …) as errors, which make `rws --check` and a
  reload fail. Add settings a release introduces only after every replica
  runs it.
- The audit log — both append to the same hash chain and both verify it.
- Redis (`[cluster]`, `[acme]`) — runtime changes and certificates written
  by one release are read by the other.

Run mixed versions for the length of a rollout, not as a steady state. CI
checks the pair that matters most — the latest release beside the next
one; for a jump across several minors, roll to the target in one step
rather than through every release between, after `rws --check`.

## Rollback

Rolling back is the same procedure with the previous binary: `SIGTERM`,
start the old version on the same files. Nothing rws writes is migrated
when it starts, so the previous release reads what the new one wrote. Two
exceptions to check before you roll back:

- **Settings you added for the new release** — remove them first: the
  older binary ignores top-level settings it doesn't know (and with them
  whatever they turned on) and refuses unknown keys in proxy tables. Run
  `rws --check` with the old binary on the config you roll back to.
- **Your app's database migrations** — rws runs only the migrations you ship;
  roll them back with `rollback_last` (a `.down.sql` per migration) before
  the binary, or ship migrations that the previous release tolerates
  (add columns before using them, drop them a release later).

## Disaster recovery

| Lost | Recover by |
|---|---|
| One replica | Nothing: the others serve. Replace it from the image and backed-up files. |
| All replicas in a region | DNS or anycast steers clients to another region; rebuild from the image. |
| Redis | Replicas keep serving. Restore from a snapshot, or start an empty Redis and re-apply runtime changes (`rws ctl block …`, maintenance) — or put them in the config file. |
| ACME state and Redis | rws orders new certificates at start; mind the CA's rate limits (Let's Encrypt: 5 duplicate certificates a week), so keep the `/data` backup. |
| The config file | Version control. A running replica's effective settings: `GET /admin/api/v1/config`. |

## What CI checks

`ci/e2e/upgrade.sh <previous-rws> <current-rws>` runs on every pull request
against the latest published release's Linux binary:

1. both releases accept the same configuration (`rws --check`);
2. the previous release serves static files, a proxied route and the admin
   API, writing an audit log;
3. the new build starts beside it on the same files and answers every probe
   identically, with both running;
4. the previous release gets `SIGTERM` with a slow request in flight:
   `/readyz` turns `503`, the request finishes with `200`, the process exits
   `0`, and the new build serves on;
5. each release verifies the audit log both have written to;
6. rollback: the previous release starts again on the state the new build
   left and answers as before.
