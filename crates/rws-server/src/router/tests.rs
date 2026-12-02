use crate::core::New;
use crate::http::VERSION;
use crate::mime_type::MimeType;
use crate::range::Range;
use crate::request::{METHOD, Request};
use crate::response::{Response, STATUS_CODE_REASON_PHRASE};
use crate::router::Router;
use crate::server::{Address, ConnectionInfo};

fn conn() -> ConnectionInfo {
    ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 9000 },
        server: Address { ip: "127.0.0.1".to_string(), port: 7878 },
        request_size: 4096,
    sni_hostname: None,
    tls: false,
    }
}

fn get(uri: &str) -> Request {
    Request {
        method: METHOD.get.to_string(),
        request_uri: uri.to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    }
}

fn post(uri: &str) -> Request {
    Request {
        method: METHOD.post.to_string(),
        request_uri: uri.to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    }
}

fn ok_response(body: &str) -> Response {
    let mut r = Response::new();
    r.status_code = *STATUS_CODE_REASON_PHRASE.n200_ok.status_code;
    r.reason_phrase = STATUS_CODE_REASON_PHRASE.n200_ok.reason_phrase.to_string();
    r.content_range_list = vec![
        Range::get_content_range(body.as_bytes().to_vec(), MimeType::TEXT_PLAIN.to_string())
    ];
    r
}

#[test]
fn literal_route_matches() {
    let router = Router::new().get("/hello", |_req, _params, _conn| ok_response("hi"));
    let res = router.handle(&get("/hello"), &conn());
    assert!(res.is_some());
    assert_eq!(*STATUS_CODE_REASON_PHRASE.n200_ok.status_code, res.unwrap().status_code);
}

#[test]
fn literal_route_no_match_different_path() {
    let router = Router::new().get("/hello", |_req, _params, _conn| ok_response("hi"));
    assert!(router.handle(&get("/world"), &conn()).is_none());
}

#[test]
fn method_mismatch_returns_none() {
    let router = Router::new().get("/hello", |_req, _params, _conn| ok_response("hi"));
    assert!(router.handle(&post("/hello"), &conn()).is_none());
}

#[test]
fn path_param_is_extracted() {
    let router = Router::new().get("/users/:id", |_req, params, _conn| {
        let id = params.get("id").unwrap_or("missing").to_string();
        ok_response(&id)
    });
    let res = router.handle(&get("/users/42"), &conn()).unwrap();
    let body = String::from_utf8(res.content_range_list[0].body.clone()).unwrap();
    assert_eq!("42", body);
}

#[test]
fn multiple_path_params_are_extracted() {
    let router = Router::new().get("/users/:user_id/posts/:post_id", |_req, params, _conn| {
        let uid = params.get("user_id").unwrap_or("").to_string();
        let pid = params.get("post_id").unwrap_or("").to_string();
        ok_response(&format!("{}-{}", uid, pid))
    });
    let res = router.handle(&get("/users/7/posts/99"), &conn()).unwrap();
    let body = String::from_utf8(res.content_range_list[0].body.clone()).unwrap();
    assert_eq!("7-99", body);
}

#[test]
fn wildcard_captures_remainder() {
    let router = Router::new().get("/files/*path", |_req, params, _conn| {
        let p = params.get("path").unwrap_or("").to_string();
        ok_response(&p)
    });
    let res = router.handle(&get("/files/a/b/c.txt"), &conn()).unwrap();
    let body = String::from_utf8(res.content_range_list[0].body.clone()).unwrap();
    assert_eq!("a/b/c.txt", body);
}

#[test]
fn root_route_matches_slash() {
    let router = Router::new().get("/", |_req, _params, _conn| ok_response("root"));
    let res = router.handle(&get("/"), &conn());
    assert!(res.is_some());
}

#[test]
fn query_string_is_ignored_during_matching() {
    let router = Router::new().get("/search", |_req, _params, _conn| ok_response("found"));
    let res = router.handle(&get("/search?q=rust&page=2"), &conn());
    assert!(res.is_some());
}

#[test]
fn first_matching_route_wins() {
    let router = Router::new()
        .get("/users/:id", |_req, _params, _conn| ok_response("first"))
        .get("/users/:id", |_req, _params, _conn| ok_response("second"));
    let res = router.handle(&get("/users/1"), &conn()).unwrap();
    let body = String::from_utf8(res.content_range_list[0].body.clone()).unwrap();
    assert_eq!("first", body);
}

#[test]
fn post_route_registered_with_post_method() {
    let router = Router::new().post("/items", |_req, _params, _conn| ok_response("created"));
    assert!(router.handle(&post("/items"), &conn()).is_some());
    assert!(router.handle(&get("/items"), &conn()).is_none());
}

#[test]
fn no_routes_returns_none() {
    let router = Router::new();
    assert!(router.handle(&get("/anything"), &conn()).is_none());
}

#[test]
fn partial_path_does_not_match() {
    let router = Router::new().get("/users/:id/profile", |_req, _params, _conn| ok_response("ok"));
    assert!(router.handle(&get("/users/42"), &conn()).is_none());
}

fn body_of(router: &Router, uri: &str) -> Option<String> {
    router.handle(&get(uri), &conn()).map(|r| String::from_utf8(r.content_range_list[0].body.clone()).unwrap())
}

#[test]
fn brace_params_match_like_colon_params() {
    let router = Router::new()
        .get("/users/{id}/posts/{post}", |_req, params, _conn| {
            ok_response(&format!("{}/{}", params.get("id").unwrap_or("-"), params.get("post").unwrap_or("-")))
        })
        .get("/files/{*path}", |_req, params, _conn| ok_response(params.get("path").unwrap_or("-")));
    assert_eq!(Some("7/hello".to_string()), body_of(&router, "/users/7/posts/hello"));
    assert_eq!(Some("a/b/c.txt".to_string()), body_of(&router, "/files/a/b/c.txt"));
    assert_eq!(None, body_of(&router, "/users/7"));
}

#[test]
fn double_braces_are_literal_and_partial_braces_are_not_params() {
    let router = Router::new()
        .get("/raw/{{id}}", |_req, _params, _conn| ok_response("literal"))
        .get("/v/file.{ext}", |_req, _params, _conn| ok_response("not a param"));
    assert_eq!(Some("literal".to_string()), body_of(&router, "/raw/{id}"));
    assert_eq!(None, body_of(&router, "/raw/42"));
    assert_eq!(Some("not a param".to_string()), body_of(&router, "/v/file.{ext}"));
    assert_eq!(None, body_of(&router, "/v/file.txt"));
}

#[test]
fn both_syntaxes_list_the_same_route_entry() {
    let router = Router::new().get("/a/{id}", |_r, _p, _c| ok_response("")).get("/b/:id", |_r, _p, _c| ok_response(""));
    let patterns: Vec<String> = router.route_entries().into_iter().map(|r| r.pattern).collect();
    assert_eq!(vec!["/a/:id".to_string(), "/b/:id".to_string()], patterns);
}

#[test]
fn with_host_matches_the_host_header_before_sni() {
    let router = Router::new().with_host("git.example.com").get("/", |_, _, _| Response::text(STATUS_CODE_REASON_PHRASE.n200_ok, "git"));
    let mut c = conn();
    // A browser reusing its git.example.com connection for www.example.com.
    c.sni_hostname = Some("git.example.com".to_string());
    let mut req = get("/");
    req.headers.push(crate::header::Header { name: "Host".into(), value: "www.example.com".to_string().into() });
    assert!(router.handle(&req, &c).is_none());

    // The other way round, and the port and case don't matter.
    c.sni_hostname = Some("www.example.com".to_string());
    req.headers[0].value = "GIT.example.com:443".to_string().into();
    assert!(router.handle(&req, &c).is_some());

    // Without a Host header, SNI decides.
    c.sni_hostname = Some("git.example.com".to_string());
    assert!(router.handle(&get("/"), &c).is_some());
}

// ── Route conflicts (18.28.0) ────────────────────────────────────────────────

use crate::router::{RouteConflict, RouteConflictKind};

fn ok(_: &Request, _: &crate::router::PathParams, _: &ConnectionInfo) -> Response {
    Response::new()
}

fn conflict(method: &str, pattern: &str, earlier: &str, kind: RouteConflictKind) -> RouteConflict {
    RouteConflict { method: method.to_string(), pattern: pattern.to_string(), earlier: earlier.to_string(), kind }
}

#[test]
fn equivalent_patterns_are_duplicates_whatever_the_parameter_names() {
    let router = Router::new()
        .get("/users/:id", ok)
        .get("/users/{uid}", ok)
        .get("/files/*rest", ok)
        .get("/files/{*path}", ok);
    assert_eq!(
        vec![
            conflict("GET", "/users/:uid", "/users/:id", RouteConflictKind::Duplicate),
            conflict("GET", "/files/*path", "/files/*rest", RouteConflictKind::Duplicate),
        ],
        router.route_conflicts()
    );
    assert_eq!(
        "route GET /users/:uid is registered twice (first as GET /users/:id); the second never runs",
        router.route_conflicts()[0].to_string()
    );
}

#[test]
fn a_more_general_earlier_route_shadows_a_later_one() {
    let router = Router::new()
        .get("/users/:id", ok)
        .get("/users/me", ok)
        .get("/static/*rest", ok)
        .get("/static/css/:file", ok)
        .get("/static", ok);
    let conflicts = router.route_conflicts();
    assert_eq!(
        vec![
            conflict("GET", "/users/me", "/users/:id", RouteConflictKind::Shadowed),
            conflict("GET", "/static/css/:file", "/static/*rest", RouteConflictKind::Shadowed),
            // A wildcard matches an empty rest too.
            conflict("GET", "/static", "/static/*rest", RouteConflictKind::Shadowed),
        ],
        conflicts
    );
    assert!(conflicts[0].to_string().contains("never runs: GET /users/:id, registered before it"));
}

#[test]
fn routes_that_only_overlap_or_differ_in_method_are_not_conflicts() {
    let router = Router::new()
        .get("/users/me", ok) // specific first: fine
        .get("/users/:id", ok)
        .post("/users/:id", ok) // other method
        .get("/a/:x", ok)
        .get("/:y/b", ok) // overlap on /a/b only
        .get("/files/:name", ok)
        .get("/files/*rest", ok) // matches more than the earlier one
        .get("/x/*rest/y", ok) // a wildcard that isn't last never matches
        .get("/x/*rest/y", ok);
    assert_eq!(Vec::<RouteConflict>::new(), router.route_conflicts());
}

#[test]
fn conflicts_do_not_change_dispatch() {
    // Warning only: the first route still answers, the app still builds.
    let router = Router::new()
        .get("/users/:id", |_, _, _| Response::text(STATUS_CODE_REASON_PHRASE.n200_ok, "first"))
        .get("/users/:id", |_, _, _| Response::text(STATUS_CODE_REASON_PHRASE.n200_ok, "second"));
    let r = router.handle(&get("/users/1"), &conn()).unwrap();
    assert_eq!(b"first".to_vec(), r.content_range_list[0].body);
    assert_eq!(1, router.route_conflicts().len());
}

#[test]
fn a_wildcard_route_host_matches_one_label_in_front() {
    use super::host_matches;
    for (actual, want) in [
        ("a.example.com", true),
        ("A.Example.COM", true),
        ("a.example.com:443", true),
        ("example.com", false),
        ("a.b.example.com", false),
        (".example.com", false),
        ("aexample.com", false),
        ("a.example.com.evil.test", false),
        ("a.other.com", false),
    ] {
        assert_eq!(want, host_matches("*.example.com", actual), "{actual}");
    }
    // A route host without a wildcard stays exact.
    assert!(!host_matches("example.com", "a.example.com"));
}
