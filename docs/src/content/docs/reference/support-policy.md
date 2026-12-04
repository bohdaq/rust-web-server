---
title: Support policy
description: Which rws releases get fixes and for how long, the long-term-support (LTS) lines, how deprecations work, security response targets and how fixes are released.
---

## Release lines

rws follows [semver](https://semver.org/). Minor releases (18.21, 18.22, …)
are additive: a configuration and an app that work on one 18.x work on
every later 18.x. Breaking changes wait for a major release and are listed
on a migration page ([Migrating to 18](/reference/migrating-18/)).

| Line | Gets | For how long |
|---|---|---|
| **Current** — the newest minor | every fix | until the next minor |
| **LTS** — one minor every six months | security fixes and critical bug fixes | 12 months from its release |
| Everything else | nothing | — |

LTS lines so far:

| Line | Released | Supported until | Branch |
|---|---|---|---|
| 18.20 | 2026-11-01 | 2027-11-01 | `18.20.x` |

"Critical" means data loss, a crash or hang reachable by clients, a
regression that stops a documented configuration from working, or a broken
certificate renewal. New features never go to an LTS line.

## Deprecations

Deprecating something announces that it will go in a future major version;
until then it keeps working exactly as before. This covers everything a
user can depend on:

- the Rust API (public items of `rust-web-server` and its workspace crates),
- settings (`RWS_CONFIG_*` variables, `rws.config.toml` keys and tables,
  command-line flags),
- the admin API, the built-in MCP tools, metric and log field names, and
  documented HTTP behaviour.

It covers [production](/reference/maturity/) modules. **Preview** modules
can change incompatibly in a minor release, without a deprecation period;
every such change is listed under **Changed** in the changelog with what to
do.
**How it's announced.** Every deprecation is listed under **Deprecated** in
the [changelog](https://github.com/bohdaq/rust-web-server/blob/main/CHANGELOG.md)
of the release that makes it, with the replacement, and on the next major
version's migration page. A Rust item gets `#[deprecated(since = "…", note =
"use …")]`, so the compiler names the replacement; a setting gets a warning
at startup and from `rws --check`; an admin API endpoint or MCP tool says so
in its description.

**How long it stays.** A deprecated item, setting or endpoint keeps working
for the rest of its major version, and is removed no sooner than **six
months** after the release that deprecated it — **twelve months** when
that release is (or is older than) a supported LTS line, so an LTS user
always sees the warning for a whole LTS period before the removal reaches
them. Removal happens only in a major release.

**What it needs.** Nothing is deprecated without a working replacement in
the same release, except where the feature itself has to go: a protocol
or standard rws implements dropped it, or it can't be kept secure.

**Exceptions.** A security fix may change behaviour in a minor or patch
release when keeping the old behaviour would leave users exposed; it is
listed under **Security** in the changelog with what to change. Features
of an outside specification (MCP, ACME, Gateway API) follow that
specification's own schedule: for example, the MCP features deprecated by
the 2026-07-28 revision stay until their twelve-month runway ends in July
2027, and go no earlier than rws 19.0.

## Security fixes

Reports go through GitHub's private advisories (see
[SECURITY.md](https://github.com/bohdaq/rust-web-server/blob/main/SECURITY.md)).
Targets: an answer within 3 working days, an assessment within 7 days, and
fixed releases for critical and high issues within 14 days — on the current
line and every supported LTS line at once — published with a GitHub
security advisory and a CVE.

## Upgrading

Within a major version, upgrade to the newest minor: read the changelog's
**Changed** and **Security** entries, run `rws --check` on your
configuration with the new binary, then replace it (the
[packages](/deployment/systemd/) and the container images make this one
step; with several replicas, one at a time — the
[upgrade runbook](/deployment/upgrades/)). Staying on an LTS line trades features for fewer changes: patch
releases on it (`18.20.1`, `18.20.2`) contain only fixes.

## Verifying what you run

Release binaries have build-provenance attestations, container images are
signed with Sigstore cosign, and each release ships a CycloneDX SBOM — see
[Installation](/getting-started/installation/) for the commands.
