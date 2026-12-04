use super::*;
use crate::admin::access::Role;
use crate::test_env::TempPath;

const TOKEN: &str = "scim-token-0123456789-0123456789-xyz";

fn config(store: &str) -> ScimConfig {
    ScimConfig { token: TOKEN.to_string(), store: store.to_string(), roles: scope::parse_grant_map("Shop Team=operator@shop.example.com, rws-admins=admin", "t").unwrap() }
}

fn call(scim: &Scim, method: &str, target: &str, body: &str) -> (Response, Option<Change>) {
    let raw = format!("{method} {target} HTTP/1.1\r\nHost: rws.example:9901\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/scim+json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    let request = Request::parse(raw.as_bytes()).unwrap();
    let path = crate::url::URL::request_target_path(&request.request_uri).unwrap_or_default().to_string();
    scim.handle(&request, &path)
}

fn send(scim: &Scim, method: &str, target: &str, body: &str) -> (u16, JsonValue) {
    let (response, _) = call(scim, method, target, body);
    let text = response.content_range_list.first().map(|p| String::from_utf8_lossy(&p.body).to_string()).unwrap_or_default();
    if !text.is_empty() {
        assert_eq!(response.content_range_list[0].content_type, CONTENT_TYPE, "{text}");
    }
    (response.status_code as u16, if text.is_empty() { JsonValue::Null } else { json_lite::parse(&text).unwrap() })
}

fn text<'a>(value: &'a JsonValue, path: &[&str]) -> Option<&'a str> {
    let mut v = value;
    for key in path {
        v = filter::get(v, key)?;
    }
    v.as_str()
}

fn create_user(scim: &Scim, name: &str) -> String {
    let (status, user) = send(scim, "POST", "/admin/scim/v2/Users", &format!(r#"{{"schemas":["{USER_SCHEMA}"],"userName":"{name}","active":true,"emails":[{{"value":"{name}@example.com","type":"work","primary":true}}]}}"#));
    assert_eq!(status, 201, "{user:?}");
    text(&user, &["id"]).unwrap().to_string()
}

#[test]
fn settings() {
    let get = |values: &'static [(&'static str, &'static str)]| move |k: &str| values.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
    let env = |k: &str| match k {
        "SCIM_TOKEN" => Some(TOKEN.to_string()),
        "SHORT" => Some("short".to_string()),
        _ => None,
    };
    assert_eq!(ScimConfig::from(&get(&[]), &env), Ok(None));
    let found = ScimConfig::from(&get(&[(RWS_CONFIG_ADMIN_SCIM_TOKEN_ENV, "SCIM_TOKEN"), (RWS_CONFIG_ADMIN_SCIM_ROLES, "a=viewer")]), &env).unwrap().unwrap();
    assert_eq!((found.token.as_str(), found.roles.len()), (TOKEN, 1));
    assert!(!format!("{found:?}").contains(TOKEN), "the token isn't printed");
    assert!(ScimConfig::from(&get(&[(RWS_CONFIG_ADMIN_SCIM_TOKEN_ENV, "SHORT")]), &env).unwrap_err().contains("shorter than 32"));
    assert!(ScimConfig::from(&get(&[(RWS_CONFIG_ADMIN_SCIM_TOKEN_ENV, "UNSET")]), &env).unwrap_err().contains("unset"));
    assert!(ScimConfig::from(&get(&[(RWS_CONFIG_ADMIN_SCIM_TOKEN_ENV, "SCIM_TOKEN"), (RWS_CONFIG_ADMIN_SCIM_ROLES, "a=root")]), &env).is_err());
}

#[test]
fn the_token_is_required() {
    let scim = Scim::open(&config("")).unwrap();
    for auth in ["", "Authorization: Bearer wrong\r\n", "Authorization: Basic eDp5\r\n"] {
        let raw = format!("GET /admin/scim/v2/Users HTTP/1.1\r\nHost: x\r\n{auth}\r\n");
        let (response, change) = scim.handle(&Request::parse(raw.as_bytes()).unwrap(), "/admin/scim/v2/Users");
        assert_eq!((response.status_code, change), (401, None), "{auth:?}");
    }
}

#[test]
fn discovery_documents() {
    let scim = Scim::open(&config("")).unwrap();
    let (status, spc) = send(&scim, "GET", "/admin/scim/v2/ServiceProviderConfig", "");
    assert_eq!(status, 200);
    assert_eq!(filter::get(filter::get(&spc, "patch").unwrap(), "supported"), Some(&JsonValue::Bool(true)));
    assert_eq!(filter::get(filter::get(&spc, "bulk").unwrap(), "supported"), Some(&JsonValue::Bool(false)));
    let (_, types) = send(&scim, "GET", "/admin/scim/v2/ResourceTypes", "");
    assert_eq!(filter::get(&types, "totalResults"), Some(&JsonValue::Number(2.0)));
    let (status, user) = send(&scim, "GET", "/admin/scim/v2/ResourceTypes/User", "");
    assert_eq!((status, text(&user, &["endpoint"])), (200, Some("/Users")));
    let (_, schemas) = send(&scim, "GET", "/admin/scim/v2/Schemas", "");
    assert_eq!(filter::get(&schemas, "totalResults"), Some(&JsonValue::Number(2.0)));
    let (status, schema) = send(&scim, "GET", &format!("/admin/scim/v2/Schemas/{USER_SCHEMA}"), "");
    assert_eq!((status, text(&schema, &["name"])), (200, Some("User")));
    assert!(json_lite::to_text(&schema).contains(r#""name":"userName""#));
    assert_eq!(send(&scim, "GET", "/admin/scim/v2/Schemas/urn:nope", "").0, 404);
    assert_eq!(send(&scim, "POST", "/admin/scim/v2/Bulk", "{}").0, 501);
    assert_eq!(send(&scim, "DELETE", "/admin/scim/v2/Users", "").0, 405);
    assert_eq!(send(&scim, "GET", "/admin/scim/v2/Nothing", "").0, 404);
    assert_eq!(send(&scim, "PUT", "/admin/scim/v2/ResourceTypes/User", "{}").0, 405);
    assert_eq!(send(&scim, "DELETE", &format!("/admin/scim/v2/Schemas/{GROUP_SCHEMA}"), "").0, 405);
    assert_eq!(send(&scim, "GET", "/admin/scim/v2/ResourceTypes/Nope", "").0, 404);
}

#[test]
fn users_are_created_read_listed_and_unique() {
    let scim = Scim::open(&config("")).unwrap();
    let (response, change) = call(&scim, "POST", "/admin/scim/v2/Users", r#"{"schemas":["urn:ietf:params:scim:schemas:core:2.0:User"],"userName":"ann","id":"chosen","meta":{"x":1},"groups":[{"value":"g"}],"name":{"givenName":"Ann"}}"#);
    assert_eq!(response.status_code, 201);
    let change = change.unwrap();
    assert_eq!((change.method.as_str(), change.detail.as_str(), change.status), ("POST", "user ann created", 201));
    let location = response.headers.iter().find(|h| h.name == "Location").unwrap().value.to_string();
    assert!(location.starts_with("http://rws.example:9901/admin/scim/v2/Users/"), "{location}");
    let id = location.rsplit('/').next().unwrap().to_string();
    assert_ne!(id, "chosen", "the server picks the id");

    let (status, user) = send(&scim, "GET", &format!("/admin/scim/v2/Users/{id}"), "");
    assert_eq!(status, 200);
    assert_eq!(text(&user, &["name", "givenName"]), Some("Ann"));
    assert_eq!(text(&user, &["meta", "resourceType"]), Some("User"));
    assert_eq!(text(&user, &["meta", "version"]), Some("W/\"1\""));
    assert!(filter::get(&user, "groups").is_none(), "groups is read-only and computed");

    let (status, err) = send(&scim, "POST", "/admin/scim/v2/Users", r#"{"userName":"ANN"}"#);
    assert_eq!((status, text(&err, &["scimType"]), text(&err, &["status"])), (409, Some("uniqueness"), Some("409")));
    assert_eq!(send(&scim, "POST", "/admin/scim/v2/Users", r#"{"displayName":"no name"}"#).0, 400);
    assert_eq!(send(&scim, "POST", "/admin/scim/v2/Users", r#"{"userName":"x","active":"maybe"}"#).0, 400);
    assert_eq!(send(&scim, "POST", "/admin/scim/v2/Users", r#"{"userName":"x","emails":"x@y"}"#).0, 400, "emails is a list");
    assert_eq!(send(&scim, "POST", "/admin/scim/v2/Users", "not json").0, 400);
    assert_eq!(send(&scim, "GET", "/admin/scim/v2/Users/nope", "").0, 404);

    create_user(&scim, "bob");
    create_user(&scim, "cat");
    let (_, all) = send(&scim, "GET", "/admin/scim/v2/Users", "");
    assert_eq!(filter::get(&all, "totalResults"), Some(&JsonValue::Number(3.0)));
    let (_, found) = send(&scim, "GET", "/admin/scim/v2/Users?filter=userName%20eq%20%22Bob%22", "");
    assert_eq!(filter::get(&found, "totalResults"), Some(&JsonValue::Number(1.0)));
    let (_, found) = send(&scim, "GET", "/admin/scim/v2/Users?filter=emails%5Btype%20eq%20%22work%22%5D", "");
    assert_eq!(filter::get(&found, "totalResults"), Some(&JsonValue::Number(2.0)));
    let (_, page) = send(&scim, "GET", "/admin/scim/v2/Users?startIndex=2&count=1&attributes=userName", "");
    assert_eq!((filter::get(&page, "totalResults"), filter::get(&page, "itemsPerPage")), (Some(&JsonValue::Number(3.0)), Some(&JsonValue::Number(1.0))));
    let first = &filter::get(&page, "Resources").unwrap().as_array().unwrap()[0];
    assert_eq!(text(first, &["userName"]), Some("bob"));
    assert!(filter::get(first, "emails").is_none() && filter::get(first, "id").is_some(), "projected, id kept");
    let (_, excluded) = send(&scim, "GET", "/admin/scim/v2/Users?excludedAttributes=emails", "");
    assert!(filter::get(&filter::get(&excluded, "Resources").unwrap().as_array().unwrap()[1], "emails").is_none());
    let (status, err) = send(&scim, "GET", "/admin/scim/v2/Users?filter=userName%20eq", "");
    assert_eq!((status, text(&err, &["scimType"])), (400, Some("invalidFilter")));
}

#[test]
fn groups_give_grants_and_follow_their_members() {
    let scim = Scim::open(&config("")).unwrap();
    let ann = create_user(&scim, "ann");
    let bob = create_user(&scim, "bob");
    let (status, group) = send(&scim, "POST", "/admin/scim/v2/Groups", &format!(r#"{{"displayName":"Shop Team","members":[{{"value":"{ann}"}}]}}"#));
    assert_eq!(status, 201);
    let gid = text(&group, &["id"]).unwrap().to_string();
    let member = &filter::get(&group, "members").unwrap().as_array().unwrap()[0];
    assert_eq!((text(member, &["display"]), text(member, &["type"])), (Some("ann"), Some("User")));
    let (_, user) = send(&scim, "GET", &format!("/admin/scim/v2/Users/{ann}"), "");
    assert_eq!(text(&filter::get(&user, "groups").unwrap().as_array().unwrap()[0], &["display"]), Some("Shop Team"));

    let account = scim.account(&["ANN@example.com"]).unwrap();
    assert_eq!((account.user_name.as_str(), account.active, account.groups.clone()), ("ann", true, vec!["Shop Team".to_string()]));
    let grants = scim.grants(&account).unwrap();
    assert_eq!(grants.label(), "operator@shop.example.com");
    assert!(grants.allows(Role::Operator, &scope::Target::Hosts(vec!["shop.example.com".into()])));
    assert!(scim.grants(&scim.account(&["bob"]).unwrap()).unwrap().is_empty());
    assert_eq!(scim.account(&["nobody"]), None);

    // Entra adds and removes members with PATCH.
    let patch = |ops: &str| format!(r#"{{"schemas":["{PATCH_SCHEMA}"],"Operations":{ops}}}"#);
    let (status, _) = send(&scim, "PATCH", &format!("/admin/scim/v2/Groups/{gid}"), &patch(&format!(r#"[{{"op":"Add","path":"members","value":[{{"value":"{bob}"}},{{"value":"{ann}"}}]}}]"#)));
    assert_eq!(status, 200);
    assert_eq!(scim.account(&["bob"]).unwrap().groups, ["Shop Team"]);
    let (_, change) = call(&scim, "PATCH", &format!("/admin/scim/v2/Groups/{gid}"), &patch(&format!(r#"[{{"op":"Remove","path":"members","value":[{{"value":"{ann}"}}]}}]"#)));
    assert_eq!(change.unwrap().detail, "group Shop Team: members +0 −1");
    assert!(scim.account(&["ann"]).unwrap().groups.is_empty());
    send(&scim, "PATCH", &format!("/admin/scim/v2/Groups/{gid}"), &patch(&format!(r#"[{{"op":"remove","path":"members[value eq \"{bob}\"]"}}]"#)));
    assert!(scim.account(&["bob"]).unwrap().groups.is_empty());
    assert_eq!(send(&scim, "POST", "/admin/scim/v2/Groups", r#"{"members":[]}"#).0, 400, "displayName is required");
    assert_eq!(send(&scim, "POST", "/admin/scim/v2/Groups", r#"{"displayName":"x","members":[{"display":"no value"}]}"#).0, 400);

    // A deleted user leaves their groups.
    send(&scim, "PATCH", &format!("/admin/scim/v2/Groups/{gid}"), &patch(&format!(r#"[{{"op":"add","value":{{"members":[{{"value":"{bob}"}}]}}}}]"#)));
    let (response, change) = call(&scim, "DELETE", &format!("/admin/scim/v2/Users/{bob}"), "");
    assert_eq!((response.status_code, change.unwrap().detail), (204, "user bob deleted".to_string()));
    let (_, group) = send(&scim, "GET", &format!("/admin/scim/v2/Groups/{gid}"), "");
    assert_eq!(filter::get(&group, "members").and_then(JsonValue::as_array).map(<[JsonValue]>::len), Some(0));
    assert_eq!(send(&scim, "DELETE", &format!("/admin/scim/v2/Users/{bob}"), "").0, 404);
}

#[test]
fn patch_and_put_change_users() {
    let scim = Scim::open(&config("")).unwrap();
    let ann = create_user(&scim, "ann");
    let url = format!("/admin/scim/v2/Users/{ann}");
    let patch = |ops: &str| format!(r#"{{"schemas":["{PATCH_SCHEMA}"],"Operations":{ops}}}"#);
    // Entra deactivates with a string.
    let (response, change) = call(&scim, "PATCH", &url, &patch(r#"[{"op":"Replace","path":"active","value":"False"}]"#));
    assert_eq!(response.status_code, 200);
    assert_eq!(change.unwrap().detail, "user ann: active true → false");
    assert!(!scim.account(&["ann"]).unwrap().active);
    // Pathless replace with dotted keys, and a filtered path that creates its element.
    send(&scim, "PATCH", &url, &patch(r#"[{"op":"replace","value":{"active":true,"name.familyName":"Smith"}},{"op":"replace","path":"emails[type eq \"home\"].value","value":"ann@home.example"}]"#));
    let (_, user) = send(&scim, "GET", &url, "");
    assert_eq!(filter::get(&user, "active"), Some(&JsonValue::Bool(true)));
    assert_eq!(text(&user, &["name", "familyName"]), Some("Smith"));
    assert_eq!(filter::get(&user, "emails").unwrap().as_array().unwrap().len(), 2);
    assert_eq!(text(&user, &["meta", "version"]), Some("W/\"3\""));
    assert_eq!(scim.account(&["ann@home.example"]).unwrap().user_name, "ann");
    // Remove an element and an attribute.
    send(&scim, "PATCH", &url, &patch(r#"[{"op":"remove","path":"emails[type eq \"work\"]"},{"op":"remove","path":"name.familyName"}]"#));
    let (_, user) = send(&scim, "GET", &url, "");
    assert_eq!(filter::get(&user, "emails").unwrap().as_array().unwrap().len(), 1);
    assert_eq!(text(&user, &["name", "familyName"]), None);
    // Refused.
    for (ops, scim_type) in [
        (r#"[{"op":"replace","path":"id","value":"x"}]"#, "mutability"),
        (r#"[{"op":"replace","path":"groups","value":[]}]"#, "mutability"),
        (r#"[{"op":"remove"}]"#, "noTarget"),
        (r#"[{"op":"replace","path":"emails[value co \"zzz\"].type","value":"y"}]"#, "noTarget"),
        (r#"[{"op":"move","path":"active","value":true}]"#, "invalidSyntax"),
        (r#"[{"op":"replace","path":"emails[","value":1}]"#, "invalidPath"),
        (r#"[{"op":"remove","path":"userName"}]"#, "mutability"),
        (r#"[{"op":"replace","path":"userName","value":""}]"#, "invalidValue"),
    ] {
        let (status, err) = send(&scim, "PATCH", &url, &patch(ops));
        assert_eq!((status, text(&err, &["scimType"])), (400, Some(scim_type)), "{ops}");
    }
    assert_eq!(send(&scim, "PATCH", &url, r#"{"Operations":[]}"#).0, 400, "schemas required");
    assert_eq!(send(&scim, "PATCH", "/admin/scim/v2/Users/nope", &patch("[]")).0, 404);
    // PUT replaces everything writable.
    let (status, user) = send(&scim, "PUT", &url, r#"{"userName":"ann","displayName":"Ann S."}"#);
    assert_eq!((status, text(&user, &["displayName"]), filter::get(&user, "emails")), (200, Some("Ann S."), None));
    create_user(&scim, "bob");
    assert_eq!(send(&scim, "PUT", &url, r#"{"userName":"bob"}"#).0, 409);
}

#[test]
fn the_store_survives_a_restart() {
    let file = TempPath::new("scim_store.json");
    let scim = Scim::open(&config(file.as_str())).unwrap();
    let ann = create_user(&scim, "ann");
    send(&scim, "POST", "/admin/scim/v2/Groups", &format!(r#"{{"displayName":"rws-admins","members":[{{"value":"{ann}"}}]}}"#));
    drop(scim);
    let reopened = Scim::open(&config(file.as_str())).unwrap();
    let account = reopened.account(&["ann"]).unwrap();
    assert_eq!(reopened.grants(&account).unwrap().label(), "admin");
    std::fs::write(&*file, "{\"users\":[{\"attributes\":{}}]}").unwrap();
    assert!(Scim::open(&config(file.as_str())).unwrap_err().contains("without an id"));
}

#[test]
fn without_scim_roles_the_sign_in_keeps_its_grants() {
    let scim = Scim::open(&ScimConfig { roles: Vec::new(), ..config("") }).unwrap();
    create_user(&scim, "ann");
    assert_eq!(scim.grants(&scim.account(&["ann"]).unwrap()), None);
}

#[test]
fn filters() {
    let user = json_lite::parse(r#"{"id":"AbC","userName":"Ann","active":true,"emails":[{"value":"a@x.io","type":"work"},{"value":"a@home.io","type":"home"}],"meta":{"lastModified":"2026-12-04T10:00:00Z"}}"#).unwrap();
    for (f, want) in [
        ("userName eq \"ann\"", true),
        ("id eq \"abc\"", false),
        ("id eq \"AbC\"", true),
        ("userName sw \"A\" and active eq true", true),
        ("not (active eq true) or userName ew \"nn\"", true),
        ("emails[type eq \"home\" and value co \"home\"]", true),
        ("emails.value ew \"@x.io\"", true),
        ("emails.type eq \"other\"", false),
        ("title pr", false),
        ("emails pr", true),
        ("urn:ietf:params:scim:schemas:core:2.0:User:userName eq \"Ann\"", true),
        ("meta.lastModified gt \"2026-01-01T00:00:00Z\"", true),
        ("userName ne \"bob\"", true),
        ("USERNAME EQ \"ANN\"", true),
    ] {
        assert_eq!(filter::matches(&filter::parse(f).unwrap(), &user), want, "{f}");
    }
    for bad in ["", "userName", "userName eq", "userName eq bob", "(userName eq \"a\"", "userName xx \"a\"", "emails[type eq \"a\"", "userName eq \"a\" and"] {
        assert!(filter::parse(bad).is_err(), "{bad:?}");
    }
    let deep = format!("{}userName eq \"a\"{}", "(".repeat(filter::MAX_DEPTH + 1), ")".repeat(filter::MAX_DEPTH + 1));
    assert!(filter::parse(&deep).is_err(), "nesting is capped");
    let nots = format!("{}userName eq \"a\"", "not (".repeat(1000));
    assert!(filter::parse(&nots).is_err());
    let chain = vec!["userName eq \"a\""; filter::MAX_TERMS + 1].join(" and ");
    assert!(filter::parse(&chain).unwrap_err().contains("terms") || filter::parse(&chain).is_err());
    let path = filter::parse_path("emails[type eq \"work\"].value").unwrap();
    assert_eq!((path.attr.as_str(), path.sub.as_deref(), path.filter.is_some()), ("emails", Some("value"), true));
    assert!(filter::parse_path("emails[type eq \"work\"").is_err());
}

#[test]
fn timestamps() {
    assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
    assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(rfc3339(1_796_388_645), "2026-12-04T12:50:45Z");
}
