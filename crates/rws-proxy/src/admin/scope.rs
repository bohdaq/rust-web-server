//! Admin roles limited to hosts (18.41.0, #105): `operator@shop.example.com`.
//!
//! Wherever a role is given — `[admin] users`, `oidc_roles`, `ldap_roles`,
//! `scim_roles` — it may name the hosts it applies to after `@`, separated
//! by `|`: `operator@shop.example.com|www.shop.example.com`, or
//! `viewer@*.example.com` for every subdomain. A user's grants are every
//! entry that matched them; an unscoped grant applies everywhere.
//!
//! A request needs a grant with the role it needs ([`super::access::required_role`])
//! for what it acts on ([`Target`]): traffic with `?host=`, a route's cache,
//! an upstream's backends act on the hosts of the routes they belong to
//! ([`set_routes`], from the compiled configuration); everything else —
//! reload, maintenance, the blocklist, settings — is global and needs an
//! unscoped grant. A host-scoped user reads the cache and upstream lists
//! filtered to their hosts, `/whoami` and `/status`, and nothing else.

use std::sync::{OnceLock, RwLock};

use super::access::Role;

/// One role, for some hosts (`hosts` empty: every host).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub role: Role,
    pub hosts: Vec<String>,
}

impl Grant {
    /// Every host.
    pub fn global(role: Role) -> Grant {
        Grant { role, hosts: Vec::new() }
    }

    /// `role` or `role@host|host…`; `setting` names where it came from in errors.
    pub fn parse(text: &str, setting: &str) -> Result<Grant, String> {
        let (role_text, hosts_text) = match text.split_once('@') {
            Some((role, hosts)) => (role, Some(hosts)),
            None => (text, None),
        };
        let role = Role::parse(role_text).ok_or_else(|| format!("{setting}: {text:?}: role must be viewer, operator or admin (optionally @host|host…)"))?;
        let mut hosts = Vec::new();
        if let Some(list) = hosts_text {
            for host in list.split('|').map(normalize_host) {
                if !valid_pattern(&host) {
                    return Err(format!("{setting}: {text:?}: {host:?} is not a host name or *.domain"));
                }
                hosts.push(host);
            }
        }
        Ok(Grant { role, hosts })
    }

    /// `operator` or `operator@a.example|b.example`.
    pub fn label(&self) -> String {
        if self.hosts.is_empty() {
            self.role.as_str().to_string()
        } else {
            format!("{}@{}", self.role.as_str(), self.hosts.join("|"))
        }
    }

    /// Whether it applies to `host` (a name, or a route's `*.domain` pattern).
    pub fn covers(&self, host: &str) -> bool {
        let host = normalize_host(host);
        self.hosts.is_empty() || self.hosts.iter().any(|pattern| *pattern == host || host_matches(pattern, &host))
    }
}

/// Lower case, without a port or a trailing dot.
pub(crate) fn normalize_host(host: &str) -> String {
    let host = host.trim();
    let host = match host.rsplit_once(':') {
        Some((name, port)) if !name.contains(':') && port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    host.trim_end_matches('.').to_ascii_lowercase()
}

fn valid_pattern(host: &str) -> bool {
    let name = host.strip_prefix("*.").unwrap_or(host);
    !name.is_empty() && !name.contains('*') && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') && !name.starts_with('.') && !name.ends_with('.')
}

/// `pattern` (`example.com` or `*.example.com`) matches `host`. A wildcard
/// matches any depth of subdomain, not the domain itself.
pub(crate) fn host_matches(pattern: &str, host: &str) -> bool {
    match pattern.strip_prefix("*.") {
        Some(domain) => host.len() > domain.len() + 1 && host.ends_with(domain) && host.as_bytes()[host.len() - domain.len() - 1] == b'.',
        None => pattern == host,
    }
}

/// What a request acts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Nothing host-specific a signed-in user can't see: `/whoami`, `/status`.
    Any,
    /// The whole server.
    Global,
    /// These hosts (or patterns); every one must be covered.
    Hosts(Vec<String>),
}

/// Every grant that applied to a user.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Grants(pub Vec<Grant>);

impl Grants {
    pub fn one(grant: Grant) -> Grants {
        Grants(vec![grant])
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The highest role that applies everywhere.
    pub fn global_role(&self) -> Option<Role> {
        self.0.iter().filter(|g| g.hosts.is_empty()).map(|g| g.role).max()
    }

    /// The highest role held anywhere (what a principal is shown as).
    pub fn top_role(&self) -> Role {
        self.0.iter().map(|g| g.role).max().unwrap_or(Role::Viewer)
    }

    /// Only host-scoped grants.
    pub fn scoped(&self) -> bool {
        !self.0.is_empty() && self.global_role().is_none()
    }

    /// `admin`, or `viewer, operator@shop.example.com`: the global role
    /// first, then each scoped grant above it.
    pub fn label(&self) -> String {
        let global = self.global_role();
        let mut parts: Vec<String> = global.map(|r| r.as_str().to_string()).into_iter().collect();
        for grant in self.0.iter().filter(|g| !g.hosts.is_empty() && global.is_none_or(|r| g.role > r)) {
            let label = grant.label();
            if !parts.contains(&label) {
                parts.push(label);
            }
        }
        parts.join(", ")
    }

    /// The hosts of the scoped grants, for `/whoami`.
    pub fn hosts(&self) -> Vec<String> {
        let mut hosts: Vec<String> = Vec::new();
        for host in self.0.iter().flat_map(|g| g.hosts.iter()) {
            if !hosts.contains(host) {
                hosts.push(host.clone());
            }
        }
        hosts
    }

    /// Whether a request needing `needed` on `target` is allowed.
    pub fn allows(&self, needed: Role, target: &Target) -> bool {
        if self.global_role().is_some_and(|r| r >= needed) {
            return true;
        }
        match target {
            Target::Any => !self.is_empty() && self.top_role() >= needed,
            Target::Global => false,
            Target::Hosts(hosts) if hosts.is_empty() => false,
            Target::Hosts(hosts) => hosts.iter().all(|h| self.0.iter().any(|g| g.role >= needed && !g.hosts.is_empty() && g.covers(h))),
        }
    }

    /// Whether this user may read what belongs to `hosts` (a list filter).
    pub fn may_read(&self, hosts: &Target) -> bool {
        self.allows(Role::Viewer, hosts)
    }
}

/// `who=grant` entries (comma-separated), `who` being a group, an email
/// address or `*`.
pub(crate) fn parse_grant_map(list: &str, setting: &str) -> Result<Vec<(String, Grant)>, String> {
    list.split(',')
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(|entry| {
            // The grant has no `=`; the group name may.
            let (who, grant) = entry.rsplit_once('=').ok_or_else(|| format!("{setting}: {entry:?} is not group=role"))?;
            Ok((who.trim().to_string(), Grant::parse(grant.trim(), setting)?))
        })
        .collect()
}

/// Every grant `map` gives a user with `email` and `groups` (group names
/// compared case-insensitively).
pub(crate) fn grants_for(map: &[(String, Grant)], email: Option<&str>, groups: &[String]) -> Grants {
    Grants(
        map.iter()
            .filter(|(who, _)| who == "*" || groups.iter().any(|g| g.eq_ignore_ascii_case(who)) || email.is_some_and(|e| who.contains('@') && who.eq_ignore_ascii_case(e)))
            .map(|(_, grant)| grant.clone())
            .collect(),
    )
}

// ── Which hosts a cache or an upstream serves ─────────────────────────────────

/// A compiled route, as far as scoping goes.
#[derive(Debug, Clone, PartialEq, Eq)]
#[doc(hidden)]
pub struct RouteScope {
    /// Its cache's registry name (`route:<name>`).
    pub cache: String,
    /// Its `match.host`; `None` serves every host.
    pub host: Option<String>,
    /// The upstream it proxies to, if any.
    pub upstream: Option<String>,
}

fn routes() -> &'static RwLock<Vec<RouteScope>> {
    static ROUTES: OnceLock<RwLock<Vec<RouteScope>>> = OnceLock::new();
    ROUTES.get_or_init(|| RwLock::new(Vec::new()))
}

/// The routes of the configuration just compiled.
#[doc(hidden)]
pub fn set_routes(list: Vec<RouteScope>) {
    *routes().write().unwrap_or_else(|e| e.into_inner()) = list;
}

/// The hosts of the `routes` `pick` selects: [`Target::Global`] when one of
/// them serves every host, or none is selected.
pub(crate) fn hosts_where(routes: &[RouteScope], pick: impl Fn(&RouteScope) -> bool) -> Target {
    let mut hosts = Vec::new();
    for route in routes.iter().filter(|r| pick(r)) {
        match &route.host {
            // A route for every host makes the thing global.
            None => return Target::Global,
            Some(host) => {
                let host = normalize_host(host);
                if !hosts.contains(&host) {
                    hosts.push(host);
                }
            }
        }
    }
    if hosts.is_empty() { Target::Global } else { Target::Hosts(hosts) }
}

/// The hosts whose routes use the cache named `name`.
pub(crate) fn cache_target(name: &str) -> Target {
    hosts_where(&routes().read().unwrap_or_else(|e| e.into_inner()), |r| r.cache == name)
}

/// The hosts whose routes proxy to `upstream`.
pub(crate) fn upstream_target(upstream: &str) -> Target {
    hosts_where(&routes().read().unwrap_or_else(|e| e.into_inner()), |r| r.upstream.as_deref() == Some(upstream))
}

#[cfg(test)]
mod tests;
