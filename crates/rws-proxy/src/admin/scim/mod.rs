//! SCIM 2.0 provisioning of admin users (18.41.0, #105; RFC 7643, 7644).
//!
//! ```toml
//! [admin]
//! scim_token_env = "RWS_SCIM_TOKEN"               # the bearer token your IdP sends
//! scim_store     = "/data/scim.json"              # users and groups survive restarts
//! scim_roles     = ["rws-admins=admin", "shop-team=operator@shop.example.com"]
//! ```
//!
//! Okta, Microsoft Entra ID, OneLogin, JumpCloud and others push users and
//! groups to `/admin/scim/v2/Users` and `/Groups` on the admin listener.
//! With SCIM on, a person signing in with OIDC or LDAP must be a
//! provisioned, active SCIM user (matched by `userName` or an email
//! address), and their grants come from their SCIM groups through
//! `scim_roles` — or, when `scim_roles` is empty, from the sign-in's own
//! group mapping. It's checked on every request, so deactivating or
//! deleting the user in the IdP ends their access at once, cookies
//! included. Bearer tokens (`[admin] users`) aren't affected.
//!
//! Supported: `ServiceProviderConfig`, `ResourceTypes`, `Schemas`; list
//! with `filter` ([`filter`]), `startIndex`, `count`, `attributes`,
//! `excludedAttributes`; `POST`, `GET`, `PUT`, `PATCH` (add, replace,
//! remove, with value paths) and `DELETE`. Not supported: bulk, sorting,
//! ETags, `/Me`, password changes. Every change is in the audit log as
//! user `scim`.

pub mod filter;
mod patch;
mod schemas;

/// One PATCH operation on a resource's attributes (for the fuzz target).
#[doc(hidden)]
pub fn patch_apply(attrs: &mut JsonValue, op: &JsonValue) -> Result<(), String> {
    patch::apply(attrs, op).map_err(|(scim_type, detail)| format!("{scim_type}: {detail}"))
}

use std::path::PathBuf;
use std::sync::Mutex;

use super::scope::{self, Grant, Grants};
use crate::request::Request;
use crate::response::{Response, StatusCodeReasonPhrase, STATUS_CODE_REASON_PHRASE};
use crate::service_discovery::json_lite::{self, JsonValue};

pub const PREFIX: &str = "/admin/scim/v2";
pub const RWS_CONFIG_ADMIN_SCIM_TOKEN_ENV: &str = "RWS_CONFIG_ADMIN_SCIM_TOKEN_ENV";
pub const RWS_CONFIG_ADMIN_SCIM_STORE: &str = "RWS_CONFIG_ADMIN_SCIM_STORE";
pub const RWS_CONFIG_ADMIN_SCIM_ROLES: &str = "RWS_CONFIG_ADMIN_SCIM_ROLES";

pub const USER_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:User";
pub const GROUP_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:Group";
const LIST_SCHEMA: &str = "urn:ietf:params:scim:api:messages:2.0:ListResponse";
const ERROR_SCHEMA: &str = "urn:ietf:params:scim:api:messages:2.0:Error";
const PATCH_SCHEMA: &str = "urn:ietf:params:scim:api:messages:2.0:PatchOp";
pub const CONTENT_TYPE: &str = "application/scim+json";
/// The most resources one list returns.
pub const MAX_RESULTS: usize = 1000;
/// The most users or groups kept (each kind).
pub const MAX_RESOURCES: usize = 100_000;

/// `[admin] scim_*`.
#[derive(Clone, PartialEq)]
pub struct ScimConfig {
    pub token: String,
    pub store: String,
    pub roles: Vec<(String, Grant)>,
}

impl std::fmt::Debug for ScimConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScimConfig").field("token", &"(hidden)").field("store", &self.store).field("roles", &self.roles).finish()
    }
}

impl ScimConfig {
    /// `Ok(None)` when `scim_token_env` is unset.
    pub fn from(get: &dyn Fn(&str) -> Option<String>, env: &dyn Fn(&str) -> Option<String>) -> Result<Option<ScimConfig>, String> {
        let read = |key: &str| get(key).unwrap_or_default().trim().to_string();
        let token_env = read(RWS_CONFIG_ADMIN_SCIM_TOKEN_ENV);
        if token_env.is_empty() {
            return Ok(None);
        }
        let token = env(&token_env).map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).ok_or_else(|| format!("[admin] scim_token_env: {token_env} is unset or empty"))?;
        if token.len() < 32 {
            return Err(format!("[admin] scim_token_env: the token in {token_env} is shorter than 32 characters"));
        }
        Ok(Some(ScimConfig { token, store: read(RWS_CONFIG_ADMIN_SCIM_STORE), roles: scope::parse_grant_map(&read(RWS_CONFIG_ADMIN_SCIM_ROLES), "[admin] scim_roles")? }))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    User,
    Group,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::User => "User",
            Kind::Group => "Group",
        }
    }

    fn endpoint(self) -> &'static str {
        match self {
            Kind::User => "Users",
            Kind::Group => "Groups",
        }
    }

    fn schema(self) -> &'static str {
        match self {
            Kind::User => USER_SCHEMA,
            Kind::Group => GROUP_SCHEMA,
        }
    }
}

/// A stored user or group: its writable attributes (`attrs`, a JSON
/// object without `id`, `schemas`, `meta` or a user's `groups`).
#[derive(Debug, Clone, PartialEq)]
struct Resource {
    id: String,
    created: u64,
    modified: u64,
    version: u64,
    attrs: JsonValue,
}

impl Resource {
    fn attr(&self, name: &str) -> Option<&JsonValue> {
        filter::get(&self.attrs, name)
    }

    fn text(&self, name: &str) -> Option<&str> {
        self.attr(name).and_then(JsonValue::as_str)
    }
}

#[derive(Debug, Default)]
struct Store {
    users: Vec<Resource>,
    groups: Vec<Resource>,
}

impl Store {
    fn list(&self, kind: Kind) -> &Vec<Resource> {
        match kind {
            Kind::User => &self.users,
            Kind::Group => &self.groups,
        }
    }

    fn list_mut(&mut self, kind: Kind) -> &mut Vec<Resource> {
        match kind {
            Kind::User => &mut self.users,
            Kind::Group => &mut self.groups,
        }
    }

    /// The groups `user_id` is a member of.
    fn groups_of(&self, user_id: &str) -> Vec<&Resource> {
        self.groups.iter().filter(|g| members(&g.attrs).iter().any(|m| m == user_id)).collect()
    }
}

/// The member ids of a group's `members`.
fn members(attrs: &JsonValue) -> Vec<String> {
    match filter::get(attrs, "members") {
        Some(JsonValue::Array(items)) => items.iter().filter_map(|m| filter::get(m, "value").and_then(JsonValue::as_str).map(str::to_string)).collect(),
        _ => Vec::new(),
    }
}

/// A provisioned person, as sign-in sees them.
#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub user_name: String,
    pub active: bool,
    /// Their groups' `displayName`s.
    pub groups: Vec<String>,
}

/// What a change did, for the audit log.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub method: String,
    pub path: String,
    /// `userName` or `displayName` and what changed.
    pub detail: String,
    pub status: u16,
}

/// The SCIM service: the token, the store and the role map.
pub struct Scim {
    token: String,
    path: Option<PathBuf>,
    roles: Vec<(String, Grant)>,
    store: Mutex<Store>,
}

impl std::fmt::Debug for Scim {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scim").field("path", &self.path).finish_non_exhaustive()
    }
}

fn now() -> u64 {
    super::session::now()
}

fn new_id() -> String {
    let b = super::session::random_bytes(16);
    let h = super::session::hex(&b);
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

impl Scim {
    /// The service `config` describes, with the users and groups in its
    /// store file (created on the first change).
    pub fn open(config: &ScimConfig) -> Result<Scim, String> {
        let path = Some(PathBuf::from(config.store.trim())).filter(|p| !p.as_os_str().is_empty());
        let store = match &path {
            Some(p) if p.exists() => load(&std::fs::read_to_string(p).map_err(|e| format!("[admin] scim_store {}: {e}", p.display()))?).map_err(|e| format!("[admin] scim_store {}: {e}", p.display()))?,
            _ => Store::default(),
        };
        Ok(Scim { token: config.token.clone(), path, roles: config.roles.clone(), store: Mutex::new(store) })
    }

    /// The provisioned user named `names` (a user name or email address,
    /// tried in order).
    pub fn account(&self, names: &[&str]) -> Option<Account> {
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let names: Vec<String> = names.iter().map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()).collect();
        let user = store.users.iter().find(|u| u.text("userName").is_some_and(|n| names.contains(&n.to_lowercase()))).or_else(|| {
            store.users.iter().find(|u| match u.attr("emails") {
                Some(JsonValue::Array(emails)) => emails.iter().any(|e| filter::get(e, "value").and_then(JsonValue::as_str).is_some_and(|v| names.contains(&v.to_lowercase()))),
                _ => false,
            })
        })?;
        Some(Account {
            user_name: user.text("userName").unwrap_or_default().to_string(),
            active: !matches!(user.attr("active"), Some(JsonValue::Bool(false))),
            groups: store.groups_of(&user.id).iter().filter_map(|g| g.text("displayName").map(str::to_string)).collect(),
        })
    }

    /// The grants an account gets: through `scim_roles`, else `None` (the
    /// sign-in's own mapping applies).
    pub fn grants(&self, account: &Account) -> Option<Grants> {
        if self.roles.is_empty() {
            return None;
        }
        let email = account.user_name.contains('@').then_some(account.user_name.as_str());
        Some(scope::grants_for(&self.roles, email, &account.groups))
    }

    /// Whether the request carries the SCIM token.
    pub fn authorized(&self, request: &Request) -> bool {
        request
            .header("Authorization")
            .and_then(|h| h.value.strip_prefix("Bearer ").map(str::trim))
            .is_some_and(|sent| crate::core::constant_time_eq(sent.as_bytes(), self.token.as_bytes()))
    }

    /// Answer a request under [`PREFIX`]; `Some(Change)` when it changed something.
    pub fn handle(&self, request: &Request, path: &str) -> (Response, Option<Change>) {
        if !self.authorized(request) {
            let mut response = error(401, None, "missing or wrong SCIM bearer token");
            response.headers.push(crate::header::Header::new("WWW-Authenticate", r#"Bearer realm="rws scim""#));
            return (response, None);
        }
        let route = path.strip_prefix(PREFIX).unwrap_or("").trim_end_matches('/');
        let base = base_url(request);
        let method = request.method.as_str();
        let (kind, id) = match route.trim_start_matches('/').split_once('/') {
            Some(("Users", id)) => (Some(Kind::User), Some(id)),
            Some(("Groups", id)) => (Some(Kind::Group), Some(id)),
            None if route == "/Users" => (Some(Kind::User), None),
            None if route == "/Groups" => (Some(Kind::Group), None),
            _ => (None, None),
        };
        let response = match (method, route, kind, id) {
            ("GET", "/ServiceProviderConfig", _, _) => ok(schemas::service_provider_config(&base)),
            ("GET", "/ResourceTypes", _, _) => ok(schemas::list(&schemas::resource_types(&base))),
            ("GET", "/ResourceTypes/User", _, _) => ok(schemas::resource_types(&base).swap_remove(0)),
            ("GET", "/ResourceTypes/Group", _, _) => ok(schemas::resource_types(&base).swap_remove(1)),
            ("GET", "/Schemas", _, _) => ok(schemas::list(&schemas::schemas(&base))),
            ("GET", r, _, _) if r.starts_with("/Schemas/") => {
                let wanted = crate::url::URL::percent_decode(&r["/Schemas/".len()..]);
                match schemas::schemas(&base).into_iter().find(|s| s.contains(&format!("\"id\":{}", json_lite::quote(&wanted)))) {
                    Some(schema) => ok(schema),
                    None => error(404, None, &format!("no schema {wanted:?}")),
                }
            }
            ("GET", _, Some(kind), None) => self.list(kind, request, &base),
            ("POST", "/.search", _, _) | ("POST", "/Users/.search", _, _) | ("POST", "/Groups/.search", _, _) => error(501, None, "POST .search isn't supported; use GET with filter"),
            ("POST", _, Some(kind), None) => return self.create(kind, request, &base),
            ("GET", _, Some(kind), Some(id)) => self.get(kind, id, request, &base),
            ("PUT", _, Some(kind), Some(id)) => return self.replace(kind, id, request, &base),
            ("PATCH", _, Some(kind), Some(id)) => return self.patch(kind, id, request, &base),
            ("DELETE", _, Some(kind), Some(id)) => return self.delete(kind, id, request),
            (m, r, _, _) if m != "GET" && (r.starts_with("/ResourceTypes/") || r.starts_with("/Schemas/")) => error(405, None, &format!("{method} isn't allowed here")),
            (_, "/Bulk", _, _) => error(501, None, "bulk operations aren't supported"),
            (_, "/Me", _, _) => error(501, None, "/Me isn't supported"),
            (_, _, Some(_), _) | (_, "/ServiceProviderConfig" | "/ResourceTypes" | "/Schemas", _, _) => error(405, None, &format!("{method} isn't allowed here")),
            _ => error(404, None, "not found"),
        };
        (response, None)
    }

    fn render(&self, store: &Store, kind: Kind, resource: &Resource, base: &str) -> JsonValue {
        let mut pairs = vec![("schemas".to_string(), JsonValue::Array(vec![JsonValue::String(kind.schema().to_string())])), ("id".to_string(), JsonValue::String(resource.id.clone()))];
        if let JsonValue::Object(attrs) = &resource.attrs {
            for (k, v) in attrs {
                let v = if kind == Kind::Group && k.eq_ignore_ascii_case("members") { with_member_refs(store, v, base) } else { v.clone() };
                pairs.push((k.clone(), v));
            }
        }
        if kind == Kind::User {
            let groups: Vec<JsonValue> = store
                .groups_of(&resource.id)
                .iter()
                .map(|g| {
                    JsonValue::Object(vec![
                        ("value".to_string(), JsonValue::String(g.id.clone())),
                        ("$ref".to_string(), JsonValue::String(format!("{base}/Groups/{}", g.id))),
                        ("display".to_string(), JsonValue::String(g.text("displayName").unwrap_or_default().to_string())),
                        ("type".to_string(), JsonValue::String("direct".to_string())),
                    ])
                })
                .collect();
            if !groups.is_empty() {
                pairs.push(("groups".to_string(), JsonValue::Array(groups)));
            }
        }
        pairs.push((
            "meta".to_string(),
            JsonValue::Object(vec![
                ("resourceType".to_string(), JsonValue::String(kind.name().to_string())),
                ("created".to_string(), JsonValue::String(rfc3339(resource.created))),
                ("lastModified".to_string(), JsonValue::String(rfc3339(resource.modified))),
                ("location".to_string(), JsonValue::String(format!("{base}/{}/{}", kind.endpoint(), resource.id))),
                ("version".to_string(), JsonValue::String(format!("W/\"{}\"", resource.version))),
            ]),
        ));
        JsonValue::Object(pairs)
    }

    fn list(&self, kind: Kind, request: &Request, base: &str) -> Response {
        let filter = match query(request, "filter").filter(|f| !f.trim().is_empty()) {
            Some(text) => match filter::parse(&text) {
                Ok(f) => Some(f),
                Err(e) => return error(400, Some("invalidFilter"), &e),
            },
            None => None,
        };
        let start = query(request, "startIndex").and_then(|s| s.parse::<i64>().ok()).unwrap_or(1).max(1) as usize;
        let count = query(request, "count").and_then(|s| s.parse::<i64>().ok()).map(|c| c.max(0) as usize).unwrap_or(MAX_RESULTS).min(MAX_RESULTS);
        let projection = Projection::from(request);
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let rendered: Vec<JsonValue> = store.list(kind).iter().map(|r| self.render(&store, kind, r, base)).filter(|r| filter.as_ref().is_none_or(|f| filter::matches(f, r))).collect();
        let total = rendered.len();
        let page: Vec<JsonValue> = rendered.into_iter().skip(start - 1).take(count).map(|r| projection.apply(r)).collect();
        ok(JsonValue::Object(vec![
            ("schemas".to_string(), JsonValue::Array(vec![JsonValue::String(LIST_SCHEMA.to_string())])),
            ("totalResults".to_string(), JsonValue::Number(total as f64)),
            ("startIndex".to_string(), JsonValue::Number(start as f64)),
            ("itemsPerPage".to_string(), JsonValue::Number(page.len() as f64)),
            ("Resources".to_string(), JsonValue::Array(page)),
        ]))
    }

    fn get(&self, kind: Kind, id: &str, request: &Request, base: &str) -> Response {
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        match store.list(kind).iter().find(|r| r.id == id) {
            Some(resource) => ok(Projection::from(request).apply(self.render(&store, kind, resource, base))),
            None => error(404, None, &format!("no {} {id:?}", kind.name())),
        }
    }

    fn create(&self, kind: Kind, request: &Request, base: &str) -> (Response, Option<Change>) {
        let attrs = match body_object(request).and_then(|body| clean(kind, body)) {
            Ok(attrs) => attrs,
            Err(response) => return (response, None),
        };
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        if store.list(kind).len() >= MAX_RESOURCES {
            return (error(400, Some("tooMany"), &format!("at most {MAX_RESOURCES} {}s", kind.name())), None);
        }
        if let Err(response) = validate(&store, kind, &attrs, None) {
            return (response, None);
        }
        let at = now();
        let resource = Resource { id: new_id(), created: at, modified: at, version: 1, attrs };
        let detail = describe(kind, &resource.attrs, "created");
        let rendered = self.render(&store, kind, &resource, base);
        store.list_mut(kind).push(resource);
        let response = match self.save(&store) {
            Ok(()) => created(rendered),
            Err(e) => error(500, None, &e),
        };
        let status = response.status_code as u16;
        (response, Some(Change { method: "POST".into(), path: format!("{PREFIX}/{}", kind.endpoint()), detail, status }))
    }

    fn replace(&self, kind: Kind, id: &str, request: &Request, base: &str) -> (Response, Option<Change>) {
        let attrs = match body_object(request).and_then(|body| clean(kind, body)) {
            Ok(attrs) => attrs,
            Err(response) => return (response, None),
        };
        self.update(kind, id, request, base, "PUT", |_| Ok(attrs))
    }

    fn patch(&self, kind: Kind, id: &str, request: &Request, base: &str) -> (Response, Option<Change>) {
        let body = match body_object(request) {
            Ok(body) => body,
            Err(response) => return (response, None),
        };
        let schemas_ok = matches!(filter::get(&body, "schemas"), Some(JsonValue::Array(s)) if s.iter().any(|v| v.as_str() == Some(PATCH_SCHEMA)));
        let Some(JsonValue::Array(operations)) = filter::get(&body, "Operations").cloned() else {
            return (error(400, Some("invalidSyntax"), "a PATCH needs Operations"), None);
        };
        if !schemas_ok {
            return (error(400, Some("invalidSyntax"), &format!("a PATCH needs schemas [\"{PATCH_SCHEMA}\"]")), None);
        }
        self.update(kind, id, request, base, "PATCH", move |attrs| {
            let mut attrs = attrs.clone();
            for op in &operations {
                // A required attribute can't be removed (RFC 7644 §3.5.2.2).
                let removes = filter::get(op, "op").and_then(JsonValue::as_str).is_some_and(|o| o.eq_ignore_ascii_case("remove"));
                let path = filter::get(op, "path").and_then(JsonValue::as_str).and_then(|p| filter::parse_path(p).ok());
                let required = if kind == Kind::User { "userName" } else { "displayName" };
                if removes && path.is_some_and(|p| p.filter.is_none() && p.sub.is_none() && p.attr.eq_ignore_ascii_case(required)) {
                    return Err(error(400, Some("mutability"), &format!("{required} is required and can't be removed")));
                }
                patch::apply(&mut attrs, op).map_err(|(scim_type, detail)| error(400, Some(scim_type), &detail))?;
            }
            clean(kind, attrs)
        })
    }

    fn update(&self, kind: Kind, id: &str, request: &Request, base: &str, method: &str, change: impl FnOnce(&JsonValue) -> Result<JsonValue, Response>) -> (Response, Option<Change>) {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let Some(index) = store.list(kind).iter().position(|r| r.id == id) else {
            return (error(404, None, &format!("no {} {id:?}", kind.name())), None);
        };
        let before = store.list(kind)[index].attrs.clone();
        let attrs = match change(&before) {
            Ok(attrs) => attrs,
            Err(response) => return (response, None),
        };
        if let Err(response) = validate(&store, kind, &attrs, Some(id)) {
            return (response, None);
        }
        let detail = describe_change(kind, &before, &attrs);
        let resource = &mut store.list_mut(kind)[index];
        if resource.attrs != attrs {
            resource.attrs = attrs;
            resource.modified = now();
            resource.version += 1;
        }
        let rendered = Projection::from(request).apply(self.render(&store, kind, &store.list(kind)[index], base));
        let response = match self.save(&store) {
            Ok(()) => ok(rendered),
            Err(e) => error(500, None, &e),
        };
        let status = response.status_code as u16;
        (response, Some(Change { method: method.into(), path: format!("{PREFIX}/{}/{id}", kind.endpoint()), detail, status }))
    }

    fn delete(&self, kind: Kind, id: &str, _request: &Request) -> (Response, Option<Change>) {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let Some(index) = store.list(kind).iter().position(|r| r.id == id) else {
            return (error(404, None, &format!("no {} {id:?}", kind.name())), None);
        };
        let removed = store.list_mut(kind).remove(index);
        // A deleted user leaves every group.
        if kind == Kind::User {
            for group in &mut store.groups {
                if members(&group.attrs).iter().any(|m| m == id) {
                    patch::remove_member(&mut group.attrs, id);
                    group.modified = now();
                    group.version += 1;
                }
            }
        }
        let response = match self.save(&store) {
            Ok(()) => Response::get_response(STATUS_CODE_REASON_PHRASE.n204_no_content, None, None),
            Err(e) => error(500, None, &e),
        };
        let status = response.status_code as u16;
        (response, Some(Change { method: "DELETE".into(), path: format!("{PREFIX}/{}/{id}", kind.endpoint()), detail: describe(kind, &removed.attrs, "deleted"), status }))
    }

    /// Write the store file (a temporary file, then a rename).
    fn save(&self, store: &Store) -> Result<(), String> {
        let Some(path) = &self.path else { return Ok(()) };
        let resource = |r: &Resource| {
            JsonValue::Object(vec![
                ("id".to_string(), JsonValue::String(r.id.clone())),
                ("created".to_string(), JsonValue::Number(r.created as f64)),
                ("modified".to_string(), JsonValue::Number(r.modified as f64)),
                ("version".to_string(), JsonValue::Number(r.version as f64)),
                ("attributes".to_string(), r.attrs.clone()),
            ])
        };
        let doc = JsonValue::Object(vec![
            ("version".to_string(), JsonValue::Number(1.0)),
            ("users".to_string(), JsonValue::Array(store.users.iter().map(resource).collect())),
            ("groups".to_string(), JsonValue::Array(store.groups.iter().map(resource).collect())),
        ]);
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, json_lite::to_text(&doc)).and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| format!("can't write the SCIM store {}: {e}", path.display()))
    }
}

/// The store file's contents.
fn load(text: &str) -> Result<Store, String> {
    let doc = json_lite::parse(text)?;
    let read = |key: &str| -> Result<Vec<Resource>, String> {
        let Some(items) = doc.get(key).and_then(JsonValue::as_array) else { return Ok(Vec::new()) };
        items
            .iter()
            .map(|item| {
                let number = |k: &str| item.get(k).and_then(JsonValue::as_f64).unwrap_or(0.0) as u64;
                Ok(Resource {
                    id: item.get("id").and_then(JsonValue::as_str).ok_or("an entry without an id")?.to_string(),
                    created: number("created"),
                    modified: number("modified"),
                    version: number("version").max(1),
                    attrs: item.get("attributes").cloned().filter(|a| matches!(a, JsonValue::Object(_))).ok_or("an entry without attributes")?,
                })
            })
            .collect()
    };
    Ok(Store { users: read("users")?, groups: read("groups")? })
}

/// `scheme://host/admin/scim/v2`, as the client reached it.
fn base_url(request: &Request) -> String {
    let host = request.header("Host").map(|h| h.value.trim().to_string()).filter(|h| !h.is_empty()).unwrap_or_else(|| "localhost".to_string());
    let scheme = request.header("X-Forwarded-Proto").map(|h| h.value.trim().to_ascii_lowercase()).filter(|p| p == "https").unwrap_or_else(|| "http".to_string());
    format!("{scheme}://{host}{PREFIX}")
}

fn query(request: &Request, key: &str) -> Option<String> {
    let (_, query) = request.request_uri.split_once('?')?;
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        (k == key).then(|| crate::url::URL::percent_decode(&v.replace('+', " ")))
    })
}

/// `attributes` / `excludedAttributes` (top-level names, or `name.sub`).
struct Projection {
    include: Vec<String>,
    exclude: Vec<String>,
}

impl Projection {
    fn from(request: &Request) -> Projection {
        let list = |key: &str| -> Vec<String> {
            query(request, key)
                .unwrap_or_default()
                .split(',')
                .map(|a| {
                    let a = a.trim().to_ascii_lowercase();
                    URN_PREFIXES.iter().find_map(|p| a.strip_prefix(p).map(str::to_string)).unwrap_or(a)
                })
                .filter(|a| !a.is_empty())
                .collect()
        };
        Projection { include: list("attributes"), exclude: list("excludedAttributes") }
    }

    fn apply(&self, resource: JsonValue) -> JsonValue {
        if self.include.is_empty() && self.exclude.is_empty() {
            return resource;
        }
        let JsonValue::Object(pairs) = resource else { return resource };
        // Returned always (RFC 7643 §7): schemas, id; meta is kept too.
        let always = |k: &str| ["schemas", "id", "meta"].iter().any(|a| a.eq_ignore_ascii_case(k));
        let kept = pairs
            .into_iter()
            .filter_map(|(k, v)| {
                let key = k.to_ascii_lowercase();
                if always(&key) {
                    return Some((k, v));
                }
                if !self.include.is_empty() {
                    if self.include.contains(&key) {
                        return Some((k, v));
                    }
                    let subs: Vec<&str> = self.include.iter().filter_map(|a| a.strip_prefix(&format!("{key}."))).collect();
                    if subs.is_empty() {
                        return None;
                    }
                    return Some((k, keep_subs(v, &subs)));
                }
                if self.exclude.contains(&key) {
                    return None;
                }
                Some((k, v))
            })
            .collect();
        JsonValue::Object(kept)
    }
}

const URN_PREFIXES: [&str; 2] = ["urn:ietf:params:scim:schemas:core:2.0:user:", "urn:ietf:params:scim:schemas:core:2.0:group:"];

fn keep_subs(value: JsonValue, subs: &[&str]) -> JsonValue {
    match value {
        JsonValue::Object(pairs) => JsonValue::Object(pairs.into_iter().filter(|(k, _)| subs.iter().any(|s| s.eq_ignore_ascii_case(k))).collect()),
        JsonValue::Array(items) => JsonValue::Array(items.into_iter().map(|i| keep_subs(i, subs)).collect()),
        other => other,
    }
}

/// A group's members with `$ref` and `display` filled in from the store.
fn with_member_refs(store: &Store, members: &JsonValue, base: &str) -> JsonValue {
    let JsonValue::Array(items) = members else { return members.clone() };
    JsonValue::Array(
        items
            .iter()
            .map(|m| {
                let mut pairs = match m {
                    JsonValue::Object(p) => p.clone(),
                    _ => return m.clone(),
                };
                let id = filter::get(m, "value").and_then(JsonValue::as_str).unwrap_or_default().to_string();
                let (kind, found) = match store.users.iter().find(|u| u.id == id) {
                    Some(u) => (Kind::User, Some(u)),
                    None => (Kind::Group, store.groups.iter().find(|g| g.id == id)),
                };
                if let Some(found) = found {
                    if filter::get(m, "$ref").is_none() {
                        pairs.push(("$ref".to_string(), JsonValue::String(format!("{base}/{}/{id}", kind.endpoint()))));
                    }
                    if filter::get(m, "type").is_none() {
                        pairs.push(("type".to_string(), JsonValue::String(kind.name().to_string())));
                    }
                    if filter::get(m, "display").is_none() {
                        let display = if kind == Kind::User { found.text("displayName").or_else(|| found.text("userName")) } else { found.text("displayName") };
                        if let Some(display) = display {
                            pairs.push(("display".to_string(), JsonValue::String(display.to_string())));
                        }
                    }
                }
                JsonValue::Object(pairs)
            })
            .collect(),
    )
}

/// The request body as a JSON object.
fn body_object(request: &Request) -> Result<JsonValue, Response> {
    let text = std::str::from_utf8(&request.body).map_err(|_| error(400, Some("invalidSyntax"), "the body isn't UTF-8"))?;
    match json_lite::parse(text) {
        Ok(value @ JsonValue::Object(_)) => Ok(value),
        Ok(_) => Err(error(400, Some("invalidSyntax"), "the body isn't a JSON object")),
        Err(e) => Err(error(400, Some("invalidSyntax"), &format!("the body isn't JSON: {e}"))),
    }
}

/// The writable attributes of `body`: server-set ones dropped, known names
/// in their schema spelling, Entra-style `"True"`/`"False"` made booleans.
fn clean(kind: Kind, body: JsonValue) -> Result<JsonValue, Response> {
    let JsonValue::Object(pairs) = body else { return Err(error(400, Some("invalidSyntax"), "expected an object")) };
    let mut out: Vec<(String, JsonValue)> = Vec::new();
    for (key, value) in pairs {
        let key = URN_PREFIXES.iter().find_map(|p| key.to_ascii_lowercase().strip_prefix(p).map(|_| key[p.len()..].to_string())).unwrap_or(key);
        let lower = key.to_ascii_lowercase();
        if matches!(lower.as_str(), "schemas" | "id" | "meta") || (kind == Kind::User && lower == "groups") || lower.starts_with("urn:") {
            continue;
        }
        let name = schemas::canonical(kind, &key).unwrap_or(&key).to_string();
        let value = match (name.as_str(), value) {
            ("active", JsonValue::String(s)) if s.eq_ignore_ascii_case("true") => JsonValue::Bool(true),
            ("active", JsonValue::String(s)) if s.eq_ignore_ascii_case("false") => JsonValue::Bool(false),
            ("primary", JsonValue::String(s)) => JsonValue::Bool(s.eq_ignore_ascii_case("true")),
            (_, JsonValue::Null) => continue,
            (_, v) => v,
        };
        out.retain(|(k, _)| !k.eq_ignore_ascii_case(&name));
        out.push((name, value));
    }
    Ok(JsonValue::Object(out))
}

/// Required attributes and their types, and `userName` uniqueness.
fn validate(store: &Store, kind: Kind, attrs: &JsonValue, id: Option<&str>) -> Result<(), Response> {
    let text = |name: &str| filter::get(attrs, name).and_then(JsonValue::as_str).map(str::trim).filter(|s| !s.is_empty());
    match kind {
        Kind::User => {
            let Some(user_name) = text("userName") else {
                return Err(error(400, Some("invalidValue"), "userName is required"));
            };
            if user_name.len() > 256 || user_name.chars().any(char::is_control) {
                return Err(error(400, Some("invalidValue"), "userName is too long or has control characters"));
            }
            if store.users.iter().any(|u| Some(u.id.as_str()) != id && u.text("userName").is_some_and(|n| n.eq_ignore_ascii_case(user_name))) {
                return Err(error(409, Some("uniqueness"), &format!("userName {user_name:?} is taken")));
            }
            if let Some(active) = filter::get(attrs, "active") {
                if !matches!(active, JsonValue::Bool(_)) {
                    return Err(error(400, Some("invalidValue"), "active must be true or false"));
                }
            }
        }
        Kind::Group => {
            if text("displayName").is_none() {
                return Err(error(400, Some("invalidValue"), "displayName is required"));
            }
            if let Some(members) = filter::get(attrs, "members") {
                let JsonValue::Array(items) = members else {
                    return Err(error(400, Some("invalidValue"), "members must be a list"));
                };
                if items.iter().any(|m| filter::get(m, "value").and_then(JsonValue::as_str).is_none_or(str::is_empty)) {
                    return Err(error(400, Some("invalidValue"), "each member needs a value (the member's id)"));
                }
            }
        }
    }
    for (name, multi) in schemas::multi_valued(kind) {
        if let Some(value) = filter::get(attrs, name) {
            if *multi != matches!(value, JsonValue::Array(_)) {
                return Err(error(400, Some("invalidValue"), &format!("{name} must {}be a list", if *multi { "" } else { "not " })));
            }
        }
    }
    Ok(())
}

fn label(kind: Kind, attrs: &JsonValue) -> String {
    let name = if kind == Kind::User { "userName" } else { "displayName" };
    format!("{} {}", kind.name().to_lowercase(), filter::get(attrs, name).and_then(JsonValue::as_str).unwrap_or("?"))
}

fn describe(kind: Kind, attrs: &JsonValue, what: &str) -> String {
    format!("{} {what}", label(kind, attrs))
}

/// `user ann: active true → false; members +2 −1`.
fn describe_change(kind: Kind, before: &JsonValue, after: &JsonValue) -> String {
    let mut parts = Vec::new();
    let active = |v: &JsonValue| !matches!(filter::get(v, "active"), Some(JsonValue::Bool(false)));
    if kind == Kind::User && active(before) != active(after) {
        parts.push(format!("active {} → {}", active(before), active(after)));
    }
    if kind == Kind::Group {
        let (b, a) = (members(before), members(after));
        let added = a.iter().filter(|m| !b.contains(m)).count();
        let removed = b.iter().filter(|m| !a.contains(m)).count();
        if added + removed > 0 {
            parts.push(format!("members +{added} −{removed}"));
        }
    }
    let name = if kind == Kind::User { "userName" } else { "displayName" };
    let text = |v: &JsonValue| filter::get(v, name).and_then(JsonValue::as_str).unwrap_or("").to_string();
    if text(before) != text(after) {
        parts.push(format!("renamed from {:?}", text(before)));
    }
    if parts.is_empty() {
        parts.push("updated".to_string());
    }
    format!("{}: {}", label(kind, after), parts.join("; "))
}

/// `2026-12-04T10:00:00Z`.
fn rfc3339(secs: u64) -> String {
    let days = secs / 86_400;
    let rem = secs % 86_400;
    // Civil from days (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn status(code: u16) -> &'static StatusCodeReasonPhrase {
    let s = &STATUS_CODE_REASON_PHRASE;
    match code {
        200 => s.n200_ok,
        201 => s.n201_created,
        204 => s.n204_no_content,
        401 => s.n401_unauthorized,
        403 => s.n403_forbidden,
        404 => s.n404_not_found,
        405 => s.n405_method_not_allowed,
        409 => s.n409_conflict,
        500 => s.n500_internal_server_error,
        501 => s.n501_not_implemented,
        _ => s.n400_bad_request,
    }
}

fn respond(code: u16, body: String) -> Response {
    let range = crate::range::Range::get_content_range(body.into_bytes(), CONTENT_TYPE.to_string());
    let mut response = Response::get_response(status(code), None, Some(vec![range]));
    response.headers.push(crate::header::Header::new("Cache-Control", "no-store"));
    response
}

fn ok(body: impl Into<Body>) -> Response {
    respond(200, body.into().0)
}

fn created(body: JsonValue) -> Response {
    let location = filter::get(&body, "meta").and_then(|m| filter::get(m, "location")).and_then(JsonValue::as_str).map(str::to_string);
    let mut response = respond(201, json_lite::to_text(&body));
    if let Some(location) = location {
        response.headers.push(crate::header::Header::new("Location", location));
    }
    response
}

/// A SCIM error (RFC 7644 §3.12).
pub fn error(code: u16, scim_type: Option<&str>, detail: &str) -> Response {
    let scim_type = scim_type.map_or(String::new(), |t| format!(r#","scimType":{}"#, json_lite::quote(t)));
    respond(code, format!(r#"{{"schemas":["{ERROR_SCHEMA}"],"status":"{code}"{scim_type},"detail":{}}}"#, json_lite::quote(detail)))
}

/// JSON text, from a value or already rendered.
struct Body(String);

impl From<JsonValue> for Body {
    fn from(value: JsonValue) -> Body {
        Body(json_lite::to_text(&value))
    }
}

impl From<String> for Body {
    fn from(text: String) -> Body {
        Body(text)
    }
}

#[cfg(test)]
mod tests;
