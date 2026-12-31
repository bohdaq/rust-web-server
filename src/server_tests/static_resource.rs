//! Tests of rws-server's `app::controller::static_resource` that read repository fixtures (`static/`,
//! `index.html`): a crate's tests run in the crate's directory.
#![allow(unused_imports, dead_code)]

use file_ext::FileExt;
use crate::app::controller::static_resource::StaticResourceController;
use crate::controller::Controller;
use crate::core::New;
use crate::header::Header;
use crate::http::VERSION;
use crate::request::{METHOD, Request};
use crate::response::{Response, STATUS_CODE_REASON_PHRASE};
use crate::server::{Address, ConnectionInfo};

fn spa_request(path: &str) -> (Request, ConnectionInfo) {
    let request = Request {
        method: METHOD.get.to_string(),
        request_uri: path.to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };
    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
        sni_hostname: None,
        tls: false,
    };
    (request, connection_info)
}

/// A file under `target/` (inside the working directory, so the static
/// controller serves it), deleted on drop.
struct ServedFile(String);

impl ServedFile {
    fn new(name: &str, len: usize) -> Self {
        let url = format!("/target/rws_static_test_{}_{}", std::process::id(), name);
        let fs = format!("{}{}", crate::app::controller::static_resource::working_directory(), url);
        std::fs::write(&fs, vec![b'x'; len]).unwrap();
        ServedFile(url)
    }
}

impl Drop for ServedFile {
    fn drop(&mut self) {
        let fs = format!("{}{}", crate::app::controller::static_resource::working_directory(), self.0);
        let _ = std::fs::remove_file(fs);
    }
}

fn static_request(method: &str, uri: &str, headers: Vec<Header>) -> Request {
    Request { method: method.to_string(), request_uri: uri.to_string(), http_version: VERSION.http_1_1.to_string(), headers, body: Default::default() }
}

fn served_with_mtime(name: &str, mtime_secs: u64) -> ServedFile {
    let file = ServedFile::new(name, 100);
    let fs = format!("{}{}", crate::app::controller::static_resource::working_directory(), file.0);
    std::fs::File::options().write(true).open(&fs).unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(mtime_secs)).unwrap();
    file
}

fn via_app(request: &Request, config: crate::server_config::ServerConfig) -> Response {
    use crate::application::Application;
    let conn = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
        sni_hostname: None,
        tls: false,
    };
    crate::app::App::with_config(config).execute(request, &conn).unwrap()
}

fn static_status(uri: &str) -> i16 {
    use crate::application::Application;
    let request = Request { method: "GET".into(), request_uri: uri.to_string(), http_version: "HTTP/1.1".into(), headers: vec![], body: Default::default() };
    let conn = ConnectionInfo { client: Address { ip: "127.0.0.1".into(), port: 1 }, server: Address { ip: "127.0.0.1".into(), port: 2 }, request_size: 0, sni_hostname: None, tls: false };
    crate::app::App::new().execute(&request, &conn).unwrap().status_code
}

fn get_with(uri: &str, headers: Vec<(&str, &str)>) -> Response {
    use crate::application::Application;
    let request = Request { method: "GET".into(), request_uri: uri.to_string(), http_version: "HTTP/1.1".into(),
        headers: headers.into_iter().map(|(n, v)| Header { name: n.to_string().into(), value: v.to_string().into() }).collect(), body: Default::default() };
    let conn = ConnectionInfo { client: Address { ip: "127.0.0.1".into(), port: 1 }, server: Address { ip: "127.0.0.1".into(), port: 2 }, request_size: 0, sni_hostname: None, tls: false };
    crate::app::App::new().execute(&request, &conn).unwrap()
}

fn etag_of(response: &Response) -> String {
    response.headers.iter().find(|h| h.name == Header::_ETAG).map(|h| h.value.to_string()).expect("no ETag")
}

#[test]
fn directory_index_html() {
    let path = "/static/";

    let request = Request {
        method: METHOD.get.to_string(),
        request_uri: path.to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };

    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
    sni_hostname: None,
    tls: false,
    };

    let is_matching = StaticResourceController::is_matching(&request, &connection_info);
    assert!(is_matching);

    let mut response = Response::new();
    response = StaticResourceController::process(&request, response, &connection_info);


    let path_array = vec!["static", "index.html"];
    let path = FileExt::build_path(&path_array);
    let expected_text = FileExt::read_file(path.as_str()).unwrap();

    let actual_text = response.content_range_list.get(0).unwrap().body.to_vec();
    assert_eq!(actual_text, expected_text);
}

#[test]
fn directory_index_html_no_slash() {
    let path = "/static";

    let request = Request {
        method: METHOD.get.to_string(),
        request_uri: path.to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };

    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
    sni_hostname: None,
    tls: false,
    };

    let is_matching = StaticResourceController::is_matching(&request, &connection_info);
    assert!(is_matching);

    let mut response = Response::new();
    response = StaticResourceController::process(&request, response, &connection_info);


    let path_array = vec!["static", "index.html"];
    let path = FileExt::build_path(&path_array);
    let expected_text = FileExt::read_file(path.as_str()).unwrap();

    let actual_text = response.content_range_list.get(0).unwrap().body.to_vec();
    assert_eq!(actual_text, expected_text);
}

#[test]
fn directory_index_html_no_slash_and_query() {
    let path = "/static?param=1234";

    let request = Request {
        method: METHOD.get.to_string(),
        request_uri: path.to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };

    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
    sni_hostname: None,
    tls: false,
    };

    let is_matching = StaticResourceController::is_matching(&request, &connection_info);
    assert!(is_matching);

    let mut response = Response::new();
    response = StaticResourceController::process(&request, response, &connection_info);


    let path_array = vec!["static", "index.html"];
    let path = FileExt::build_path(&path_array);
    let expected_text = FileExt::read_file(path.as_str()).unwrap();

    let actual_text = response.content_range_list.get(0).unwrap().body.to_vec();
    assert_eq!(actual_text, expected_text);
}

#[test]
fn directory_index_html_with_query() {
    let path = "/static/?param=1234";

    let request = Request {
        method: METHOD.get.to_string(),
        request_uri: path.to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };

    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
    sni_hostname: None,
    tls: false,
    };

    let is_matching = StaticResourceController::is_matching(&request, &connection_info);
    assert!(is_matching);

    let mut response = Response::new();
    response = StaticResourceController::process(&request, response, &connection_info);


    let path_array = vec!["static", "index.html"];
    let path = FileExt::build_path(&path_array);
    let expected_text = FileExt::read_file(path.as_str()).unwrap();

    let actual_text = response.content_range_list.get(0).unwrap().body.to_vec();
    assert_eq!(actual_text, expected_text);
}

#[test]
fn directory_listing_can_be_turned_off() {
    use crate::server_config::ServerConfig;
    let get = |uri: &str| Request {
        method: METHOD.get.to_string(),
        request_uri: uri.to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };
    let listing = via_app(&get("/static/no_index/"), ServerConfig::default());
    assert_eq!(*STATUS_CODE_REASON_PHRASE.n200_ok.status_code, listing.status_code, "listed by default");

    let off = ServerConfig { directory_listing: false, ..ServerConfig::default() };
    assert_eq!(*STATUS_CODE_REASON_PHRASE.n404_not_found.status_code, via_app(&get("/static/no_index/"), off.clone()).status_code);
    // A directory with an index.html, and plain files, are unaffected.
    assert_eq!(*STATUS_CODE_REASON_PHRASE.n200_ok.status_code, via_app(&get("/static/"), off.clone()).status_code);
    assert_eq!(*STATUS_CODE_REASON_PHRASE.n200_ok.status_code, via_app(&get("/static/test.json"), off).status_code);
}

#[test]
fn directory_listing_escapes_display_name_and_percent_encodes_href() {
    let path_array = vec!["static", "no_index"];
    let fs_path = FileExt::build_path(&path_array);

    let html = StaticResourceController::render_directory_listing(&fs_path, "/static/no_index");

    // display text is HTML-escaped ("a & b.txt" -> "a &amp; b.txt")...
    assert!(html.contains("a &amp; b.txt"));
    // ...but the href is percent-encoded, not HTML-escaped, so the raw name never
    // appears unescaped inside an href attribute
    assert!(html.contains("href=\"/static/no_index/a%20%26%20b.txt\""));
    assert!(!html.contains("href=\"/static/no_index/a & b.txt\""));
}

#[test]
fn directory_without_index_html_matches_and_renders_listing() {
    let path = "/static/no_index/";

    let request = Request {
        method: METHOD.get.to_string(),
        request_uri: path.to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };

    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
        sni_hostname: None,
        tls: false,
    };

    assert!(StaticResourceController::is_matching(&request, &connection_info));

    let response = StaticResourceController::process(&request, Response::new(), &connection_info);

    assert_eq!(response.status_code, *STATUS_CODE_REASON_PHRASE.n200_ok.status_code);
    let body = String::from_utf8(response.content_range_list.get(0).unwrap().body.to_vec()).unwrap();
    assert!(body.starts_with("<!DOCTYPE html>"));
    assert!(body.contains("alpha.txt"));
    assert!(body.contains("beta.json"));
    assert!(body.contains("nested/"));
}

#[test]
fn directory_without_index_html_matches_head_and_options() {
    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
        sni_hostname: None,
        tls: false,
    };

    let head_request = Request {
        method: METHOD.head.to_string(),
        request_uri: "/static/no_index/".to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };
    assert!(StaticResourceController::is_matching(&head_request, &connection_info));

    let options_request = Request {
        method: METHOD.options.to_string(),
        request_uri: "/static/no_index/".to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };
    assert!(StaticResourceController::is_matching(&options_request, &connection_info));
}

#[test]
fn fast_path_declines_directories_and_options() {
    let dir = static_request(METHOD.get, "/src/", vec![]);
    let mut response = Response::new();
    assert!(StaticResourceController::serve_regular_file(&dir, &mut response, &crate::server_config::ServerConfig::default()).is_none());
    let file = ServedFile::new("opts.txt", 10);
    assert!(StaticResourceController::serve_regular_file(&static_request(METHOD.options, &file.0, vec![]), &mut Response::new(), &crate::server_config::ServerConfig::default()).is_none());
}

#[test]
fn fast_path_matches_the_general_path() {
    // Same file through the fast path (GET) and the general path (a Range
    // covering the whole file): same bytes and same type.
    let file = ServedFile::new("same.css", 700);
    let fast = StaticResourceController::process_request(&static_request(METHOD.get, &file.0, vec![]), Response::new());
    let general = StaticResourceController::process_static_resources(&static_request(METHOD.get, &file.0, vec![])).unwrap();
    assert_eq!(general[0].body, fast.content_range_list[0].body);
    assert_eq!(general[0].content_type, fast.content_range_list[0].content_type);
}

#[test]
fn file_response_includes_etag_header() {
    let request = Request {
        method: METHOD.get.to_string(),
        request_uri: "/static/test.txt".to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };

    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
    sni_hostname: None,
    tls: false,
    };

    let response = StaticResourceController::process(&request, Response::new(), &connection_info);

    assert_eq!(response.status_code, *STATUS_CODE_REASON_PHRASE.n200_ok.status_code);

    let etag = response._get_header(Header::_ETAG.to_string());
    assert!(etag.is_some(), "ETag header should be present");

    let etag_value = &etag.unwrap().value;
    assert!(etag_value.starts_with('"'), "ETag should be quoted: {}", etag_value);
    assert!(etag_value.ends_with('"'), "ETag should be quoted: {}", etag_value);
    assert!(etag_value.contains('-'), "ETag should contain mtime-size separator: {}", etag_value);
}

#[test]
fn file_retrieval() {
    let path = "/static/test.txt";

    let request = Request {
        method: METHOD.get.to_string(),
        request_uri: path.to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };

    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
    sni_hostname: None,
    tls: false,
    };

    let is_matching = StaticResourceController::is_matching(&request, &connection_info);
    assert!(is_matching);

    let mut response = Response::new();
    response = StaticResourceController::process(&request, response, &connection_info);


    let path_array = vec!["static", "test.txt"];
    let path = FileExt::build_path(&path_array);
    let expected_text = FileExt::read_file(path.as_str()).unwrap();

    let actual_text = response.content_range_list.get(0).unwrap().body.to_vec();
    assert_eq!(actual_text, expected_text);
}

#[test]
fn file_retrieval_no_html_suffix() {
    let request_uri = "/configure";

    let request = Request {
        method: METHOD.get.to_string(),
        request_uri: request_uri.to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };

    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
    sni_hostname: None,
    tls: false,
    };

    let is_matching = StaticResourceController::is_matching(&request, &connection_info);
    assert!(is_matching);

    let mut response = Response::new();
    response = StaticResourceController::process(&request, response, &connection_info);


    let path_array = vec!["configure.html"];
    let path = FileExt::build_path(&path_array);
    let expected_text = FileExt::read_file(path.as_str()).unwrap();

    let actual_text = response.content_range_list.get(0).unwrap().body.to_vec();
    assert_eq!(actual_text, expected_text);
}

#[test]
fn file_retrieval_no_html_suffix_with_query_params() {
    let request_uri = "/configure?param1=some_param&another";

    let request = Request {
        method: METHOD.get.to_string(),
        request_uri: request_uri.to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };

    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
    sni_hostname: None,
    tls: false,
    };

    let is_matching = StaticResourceController::is_matching(&request, &connection_info);
    assert!(is_matching);

    let mut response = Response::new();
    response = StaticResourceController::process(&request, response, &connection_info);


    let path_array = vec!["configure.html"];
    let path = FileExt::build_path(&path_array);
    let expected_text = FileExt::read_file(path.as_str()).unwrap();

    let actual_text = response.content_range_list.get(0).unwrap().body.to_vec();
    assert_eq!(actual_text, expected_text);
}

#[test]
fn file_retrieval_with_query_params() {
    let request_uri = "/static/test.txt?param=as%20df&another_param=1234";

    let request = Request {
        method: METHOD.get.to_string(),
        request_uri: request_uri.to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };

    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
    sni_hostname: None,
    tls: false,
    };

    let is_matching = StaticResourceController::is_matching(&request, &connection_info);
    assert!(is_matching);

    let mut response = Response::new();
    response = StaticResourceController::process(&request, response, &connection_info);


    let path_array = vec!["static", "test.txt"];
    let path = FileExt::build_path(&path_array);
    let expected_text = FileExt::read_file(path.as_str()).unwrap();

    let actual_text = response.content_range_list.get(0).unwrap().body.to_vec();
    assert_eq!(actual_text, expected_text);
}

#[test]
fn if_modified_since_answers_304_unless_if_none_match_is_present() {
    use crate::server_config::ServerConfig;
    let file = served_with_mtime("ims.txt", 1_767_222_000);
    let get = |headers: Vec<Header>| via_app(&static_request(METHOD.get, &file.0, headers), ServerConfig::default()).status_code;
    let ims = |v: &str| Header::new(Header::_IF_MODIFIED_SINCE, v.to_string());
    assert_eq!(304, get(vec![ims("Wed, 31 Dec 2025 23:00:00 GMT")]), "same second");
    assert_eq!(304, get(vec![ims("Fri, 01 Jan 2027 00:00:00 GMT")]), "later");
    assert_eq!(200, get(vec![ims("Wed, 31 Dec 2025 22:59:59 GMT")]), "earlier");
    assert_eq!(200, get(vec![ims("yesterday")]), "unparseable is ignored");
    // If-None-Match decides when present (RFC 9110 §13.1.3).
    assert_eq!(200, get(vec![ims("Fri, 01 Jan 2027 00:00:00 GMT"), Header::new(Header::_IF_NONE_MATCH, "\"nope\"")]));
    assert_eq!(304, get(vec![ims("Wed, 31 Dec 2025 22:00:00 GMT"), Header::new(Header::_IF_NONE_MATCH, "*")]));
    // The general path (a range request) evaluates it the same way.
    assert_eq!(304, get(vec![ims("Fri, 01 Jan 2027 00:00:00 GMT"), Header::new(Header::_RANGE, "bytes=0-9")]));
    // Only GET and HEAD.
    let options = via_app(&static_request(METHOD.options, &file.0, vec![ims("Fri, 01 Jan 2027 00:00:00 GMT")]), ServerConfig::default());
    assert_eq!(204, options.status_code);
}

#[test]
fn if_none_match_returns_304_not_modified() {
    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
    sni_hostname: None,
    tls: false,
    };

    // First request — get the ETag
    let request1 = Request {
        method: METHOD.get.to_string(),
        request_uri: "/static/test.txt".to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };

    let response1 = StaticResourceController::process(&request1, Response::new(), &connection_info);
    assert_eq!(response1.status_code, *STATUS_CODE_REASON_PHRASE.n200_ok.status_code);
    assert!(!response1.content_range_list.is_empty());

    let etag = response1._get_header(Header::_ETAG.to_string()).unwrap().value.clone();

    // Second request — send matching If-None-Match
    let request2 = Request {
        method: METHOD.get.to_string(),
        request_uri: "/static/test.txt".to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![Header { name: Header::_IF_NONE_MATCH.into(), value: etag.clone() }],
        body: Default::default(),
    };

    let response2 = StaticResourceController::process(&request2, Response::new(), &connection_info);

    assert_eq!(response2.status_code, *STATUS_CODE_REASON_PHRASE.n304_not_modified.status_code);
    assert_eq!(response2.reason_phrase, STATUS_CODE_REASON_PHRASE.n304_not_modified.reason_phrase);
    assert!(response2.content_range_list.is_empty(), "304 response must have no body");

    // ETag should still be present in the 304
    let etag304 = response2._get_header(Header::_ETAG.to_string());
    assert!(etag304.is_some(), "ETag should be present in 304 response");
    assert_eq!(etag304.unwrap().value, etag);
}

#[test]
fn if_none_match_star_returns_304() {
    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
    sni_hostname: None,
    tls: false,
    };

    let request = Request {
        method: METHOD.get.to_string(),
        request_uri: "/static/test.txt".to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![Header { name: Header::_IF_NONE_MATCH.into(), value: "*".into() }],
        body: Default::default(),
    };

    let response = StaticResourceController::process(&request, Response::new(), &connection_info);

    assert_eq!(response.status_code, *STATUS_CODE_REASON_PHRASE.n304_not_modified.status_code);
    assert!(response.content_range_list.is_empty(), "304 response must have no body");
}

#[test]
fn is_matching_only_for_get_head_options_on_origin_form_targets() {
    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
        sni_hostname: None,
        tls: false,
    };
    let request = |method: &str, uri: &str| Request {
        method: method.to_string(),
        request_uri: uri.to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![],
        body: Default::default(),
    };

    for method in [METHOD.get, METHOD.head, METHOD.options] {
        assert!(StaticResourceController::is_matching(&request(method, "/static/test.json"), &connection_info), "{}", method);
        assert!(StaticResourceController::is_matching(&request(method, "/static/test.json?x=1#f"), &connection_info), "{}", method);
    }
    for method in [METHOD.post, METHOD.put, METHOD.delete] {
        assert!(!StaticResourceController::is_matching(&request(method, "/static/test.json"), &connection_info), "{}", method);
    }
    assert!(!StaticResourceController::is_matching(&request(METHOD.get, "/"), &connection_info));
    assert!(!StaticResourceController::is_matching(&request(METHOD.options, "*"), &connection_info));
    assert!(!StaticResourceController::is_matching(&request(METHOD.get, "/static/no-such-file.json"), &connection_info));
}

#[test]
fn large_compressible_file_is_gzipped_for_gzip_clients_and_streamed_otherwise() {
    use crate::server_config::ServerConfig;
    let file = ServedFile::new("large.js", (StaticResourceController::STREAM_THRESHOLD + 10_000) as usize);
    let fs = format!("{}{}", crate::app::controller::static_resource::working_directory(), file.0);
    std::fs::File::options().write(true).open(&fs).unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_767_222_000)).unwrap();

    let gzip = via_app(&static_request(METHOD.get, &file.0, vec![Header::new(Header::_ACCEPT_ENCODING, "gzip")]), ServerConfig::default());
    assert_eq!(200, gzip.status_code);
    assert!(gzip.stream_file.is_none());
    assert_eq!("gzip", gzip.header(Header::_CONTENT_ENCODING).unwrap().value);
    let plain = std::fs::read(&fs).unwrap();
    assert_eq!(crate::compression::gzip(&plain).unwrap(), gzip.content_range_list[0].body);

    let identity = via_app(&static_request(METHOD.get, &file.0, vec![]), ServerConfig::default());
    assert!(identity.stream_file.is_some(), "no gzip: sendfile as before");
    assert!(identity.header(Header::_CONTENT_ENCODING).is_none());
}

#[test]
fn large_file_honours_if_none_match() {
    let file = ServedFile::new("etag.bin", (StaticResourceController::STREAM_THRESHOLD + 1) as usize);
    let first = StaticResourceController::process_request(&static_request(METHOD.get, &file.0, vec![]), Response::new());
    let etag = first.headers.iter().find(|h| h.name == Header::_ETAG).unwrap().value.clone();
    let second = StaticResourceController::process_request(
        &static_request(METHOD.get, &file.0, vec![Header { name: Header::_IF_NONE_MATCH.into(), value: etag }]),
        Response::new(),
    );
    assert_eq!(304, second.status_code);
    assert!(second.stream_file.is_none());
}

#[test]
fn large_file_is_streamed_without_being_read() {
    let file = ServedFile::new("large.bin", (StaticResourceController::STREAM_THRESHOLD + 1) as usize);
    let response = StaticResourceController::process_request(&static_request(METHOD.get, &file.0, vec![]), Response::new());
    assert_eq!(200, response.status_code);
    assert!(response.stream_file.is_some(), "large file must stream");
    assert!(response.content_range_list.is_empty(), "and must not be loaded into memory");
    let length = response.headers.iter().find(|h| h.name == Header::_CONTENT_LENGTH).map(|h| h.value.clone());
    assert_eq!(Some((StaticResourceController::STREAM_THRESHOLD + 1).to_string()), length.map(|v| v.into_owned()));
}

#[test]
fn last_modified_nanos_is_opt_in() {
    use crate::server_config::ServerConfig;
    let file = served_with_mtime("nanos.txt", 1_767_222_000);
    // Fast path (plain GET) and general path (Range).
    for headers in [vec![], vec![Header::new(Header::_RANGE, "bytes=0-9")]] {
        let response = via_app(&static_request(METHOD.get, &file.0, headers.clone()), ServerConfig::default());
        assert!(response.header(Header::_LAST_MODIFIED_UNIX_EPOCH_NANOS).is_none(), "{headers:?}");
        assert!(response.header(Header::_LAST_MODIFIED).is_some());

        let nanos = ServerConfig { nanos_headers: true, ..ServerConfig::default() };
        let response = via_app(&static_request(METHOD.get, &file.0, headers.clone()), nanos);
        assert_eq!("1767222000000000000", response.header(Header::_LAST_MODIFIED_UNIX_EPOCH_NANOS).unwrap().value, "{headers:?}");
        assert!(response.header(Header::_DATE_UNIX_EPOCH_NANOS).is_some());
    }
}

#[test]
fn small_file_fast_path_serves_body_type_and_etag() {
    let file = ServedFile::new("fast.txt", 300);
    let response = StaticResourceController::process_request(&static_request(METHOD.get, &file.0, vec![]), Response::new());
    assert_eq!(200, response.status_code);
    assert_eq!(1, response.content_range_list.len());
    assert_eq!(vec![b'x'; 300], response.content_range_list[0].body);
    assert_eq!(crate::mime_type::MimeType::TEXT_PLAIN, response.content_range_list[0].content_type);
    let etag = response.headers.iter().find(|h| h.name == Header::_ETAG).expect("ETag").value.clone();
    assert!(etag.ends_with("-300\""), "{etag}");

    let cached = StaticResourceController::process_request(
        &static_request(METHOD.get, &file.0, vec![Header { name: Header::_IF_NONE_MATCH.into(), value: etag }]),
        Response::new(),
    );
    assert_eq!(304, cached.status_code);
    assert!(cached.content_range_list.is_empty());
}

#[test]
fn small_files_and_ranges_take_the_regular_path() {
    let small = ServedFile::new("small.bin", 1024);
    let response = StaticResourceController::process_request(&static_request(METHOD.get, &small.0, vec![]), Response::new());
    assert!(response.stream_file.is_none());
    assert_eq!(1024, response.content_range_list.iter().map(|c| c.body.len()).sum::<usize>());

    let large = ServedFile::new("ranged.bin", (StaticResourceController::STREAM_THRESHOLD + 1) as usize);
    let ranged = StaticResourceController::process_request(
        &static_request(METHOD.get, &large.0, vec![Header { name: Header::_RANGE.into(), value: "bytes=0-9".into() }]),
        Response::new(),
    );
    assert_eq!(206, ranged.status_code);
    assert_eq!(10, ranged.content_range_list[0].body.len());
}

#[test]
fn spa_fallback_respects_exclude_prefixes() {
    let _g = crate::test_env::lock();
    std::env::set_var("RWS_CONFIG_SPA_FALLBACK", "static/index.html");
    std::env::set_var("RWS_CONFIG_SPA_FALLBACK_EXCLUDE_PREFIXES", "/api,/healthz");

    let (request, connection_info) = spa_request("/api/users/999");
    assert!(
        !StaticResourceController::is_matching(&request, &connection_info),
        "an excluded prefix should still 404 rather than fall back"
    );

    // A path outside the excluded prefixes still gets the fallback.
    let (request2, connection_info2) = spa_request("/dashboard/settings");
    assert!(StaticResourceController::is_matching(&request2, &connection_info2));

    std::env::remove_var("RWS_CONFIG_SPA_FALLBACK");
    std::env::remove_var("RWS_CONFIG_SPA_FALLBACK_EXCLUDE_PREFIXES");
}

#[test]
fn spa_fallback_serves_configured_file_for_unmatched_route() {
    let _g = crate::test_env::lock();
    std::env::set_var("RWS_CONFIG_SPA_FALLBACK", "static/index.html");
    std::env::remove_var("RWS_CONFIG_SPA_FALLBACK_EXCLUDE_PREFIXES");

    let (request, connection_info) = spa_request("/dashboard/settings");
    assert!(StaticResourceController::is_matching(&request, &connection_info));

    let response = StaticResourceController::process(&request, Response::new(), &connection_info);
    assert_eq!(*STATUS_CODE_REASON_PHRASE.n200_ok.status_code, response.status_code);

    let expected = FileExt::read_file(FileExt::build_path(&["static", "index.html"]).as_str()).unwrap();
    let actual = response.content_range_list.get(0).unwrap().body.to_vec();
    assert_eq!(expected, actual);

    std::env::remove_var("RWS_CONFIG_SPA_FALLBACK");
}

#[test]
fn spa_fallback_still_serves_a_real_file_directly_when_one_exists() {
    let _g = crate::test_env::lock();
    std::env::set_var("RWS_CONFIG_SPA_FALLBACK", "static/index.html");
    std::env::remove_var("RWS_CONFIG_SPA_FALLBACK_EXCLUDE_PREFIXES");

    // /static/test.txt is a real file — must be served as itself, not the fallback.
    let (request, connection_info) = spa_request("/static/test.txt");
    let response = StaticResourceController::process(&request, Response::new(), &connection_info);
    let expected = FileExt::read_file(FileExt::build_path(&["static", "test.txt"]).as_str()).unwrap();
    let actual = response.content_range_list.get(0).unwrap().body.to_vec();
    assert_eq!(expected, actual);

    std::env::remove_var("RWS_CONFIG_SPA_FALLBACK");
}

fn spa_body(path: &str) -> Option<Vec<u8>> {
    let (request, connection_info) = spa_request(path);
    if !StaticResourceController::is_matching(&request, &connection_info) {
        return None;
    }
    let response = StaticResourceController::process(&request, Response::new(), &connection_info);
    Some(response.content_range_list.get(0).unwrap().body.to_vec())
}

fn static_file(parts: &[&str]) -> Vec<u8> {
    FileExt::read_file(FileExt::build_path(parts).as_str()).unwrap()
}

#[test]
fn spa_fallback_routes_serve_each_prefix_its_own_file() {
    let _g = crate::test_env::lock();
    std::env::remove_var("RWS_CONFIG_SPA_FALLBACK");
    std::env::remove_var("RWS_CONFIG_SPA_FALLBACK_EXCLUDE_PREFIXES");
    std::env::set_var("RWS_CONFIG_SPA_FALLBACK_ROUTES", "/app=static/index.html, /app/admin=static/file.html");

    let index = static_file(&["static", "index.html"]);
    let admin = static_file(&["static", "file.html"]);
    assert_eq!(spa_body("/app"), Some(index.clone()), "the prefix itself");
    assert_eq!(spa_body("/app/orgs/acme/plan"), Some(index));
    assert_eq!(spa_body("/app/admin/users"), Some(admin), "the longest prefix wins");
    assert_eq!(spa_body("/apples"), None, "a sibling path isn't under /app");
    assert_eq!(spa_body("/elsewhere/page"), None, "no server-wide fallback: other misses stay 404");
    assert_eq!(spa_body("/app/missing.js"), None, "a missed asset still 404s");

    std::env::remove_var("RWS_CONFIG_SPA_FALLBACK_ROUTES");
}

#[test]
fn spa_fallback_routes_come_before_the_server_wide_fallback_and_respect_exclusions() {
    let _g = crate::test_env::lock();
    std::env::set_var("RWS_CONFIG_SPA_FALLBACK", "static/index.html");
    std::env::set_var("RWS_CONFIG_SPA_FALLBACK_ROUTES", "/portal=static/file.html");
    std::env::set_var("RWS_CONFIG_SPA_FALLBACK_EXCLUDE_PREFIXES", "/portal/api");

    assert_eq!(spa_body("/portal/members"), Some(static_file(&["static", "file.html"])));
    assert_eq!(spa_body("/dashboard"), Some(static_file(&["static", "index.html"])));
    assert_eq!(spa_body("/portal/api/v1/orgs"), None, "excluded prefixes keep their 404s");

    std::env::remove_var("RWS_CONFIG_SPA_FALLBACK");
    std::env::remove_var("RWS_CONFIG_SPA_FALLBACK_ROUTES");
    std::env::remove_var("RWS_CONFIG_SPA_FALLBACK_EXCLUDE_PREFIXES");
}

#[test]
fn spa_fallback_routes_skip_a_file_that_does_not_exist() {
    let _g = crate::test_env::lock();
    std::env::remove_var("RWS_CONFIG_SPA_FALLBACK");
    std::env::remove_var("RWS_CONFIG_SPA_FALLBACK_EXCLUDE_PREFIXES");
    std::env::set_var("RWS_CONFIG_SPA_FALLBACK_ROUTES", "/app=static/nope.html");
    assert_eq!(spa_body("/app/page"), None);
    std::env::remove_var("RWS_CONFIG_SPA_FALLBACK_ROUTES");
}

#[test]
fn stale_etag_returns_200_with_body() {
    let connection_info = ConnectionInfo {
        client: Address { ip: "127.0.0.1".to_string(), port: 0 },
        server: Address { ip: "127.0.0.1".to_string(), port: 0 },
        request_size: 0,
    sni_hostname: None,
    tls: false,
    };

    let request = Request {
        method: METHOD.get.to_string(),
        request_uri: "/static/test.txt".to_string(),
        http_version: VERSION.http_1_1.to_string(),
        headers: vec![Header {
            name: Header::_IF_NONE_MATCH.into(),
            value: "\"outdated-etag-value\"".into(),
        }],
        body: Default::default(),
    };

    let response = StaticResourceController::process(&request, Response::new(), &connection_info);

    assert_eq!(response.status_code, *STATUS_CODE_REASON_PHRASE.n200_ok.status_code);
    assert!(!response.content_range_list.is_empty(), "200 response must include file body");
}

#[test]
fn static_files_are_revalidated_not_uncacheable() {
    use crate::server_config::ServerConfig;
    let file = served_with_mtime("cache.txt", 1_767_222_000);
    // Range goes through the general path, plain GET through the fast path.
    for headers in [vec![], vec![Header::new(Header::_RANGE, "bytes=0-9")]] {
        let response = via_app(&static_request(METHOD.get, &file.0, headers.clone()), ServerConfig::default());
        assert_eq!("no-cache", response.header(Header::_CACHE_CONTROL).unwrap().value, "{headers:?}");
        assert_eq!("Wed, 31 Dec 2025 23:00:00 GMT", response.header(Header::_LAST_MODIFIED).unwrap().value);

        let custom = ServerConfig { static_cache_control: "public, max-age=60".to_string(), ..ServerConfig::default() };
        let response = via_app(&static_request(METHOD.get, &file.0, headers.clone()), custom);
        assert_eq!("public, max-age=60", response.header(Header::_CACHE_CONTROL).unwrap().value);

        let unset = ServerConfig { static_cache_control: String::new(), ..ServerConfig::default() };
        let response = via_app(&static_request(METHOD.get, &file.0, headers), unset);
        assert_eq!(Header::_DO_NOT_STORE_CACHE, response.header(Header::_CACHE_CONTROL).unwrap().value);
    }
    // Other responses keep no-store.
    let health = via_app(&static_request(METHOD.get, "/healthz", vec![]), ServerConfig::default());
    assert_eq!(Header::_DO_NOT_STORE_CACHE, health.header(Header::_CACHE_CONTROL).unwrap().value);
}

// ── #63: directory URLs serve the index file's validators ────────────────────

fn header_value(response: &Response, name: &str) -> String {
    response
        .headers
        .iter()
        .find(|h| h.name == name)
        .map(|h| h.value.to_string())
        .unwrap_or_else(|| panic!("no {name} header in {:?}", response.headers))
}

fn served_index_dir(name: &str, body: &[u8]) -> (crate::test_env::TempPath, String, String) {
    let dir = crate::test_env::TempPath::new_in_cwd(name);
    std::fs::create_dir(&*dir).unwrap();
    std::fs::write(dir.join("index.html"), body).unwrap();
    let dir_name = dir.file_name().unwrap().to_string_lossy().to_string();
    (dir, format!("/{dir_name}/"), format!("/{dir_name}/index.html"))
}

fn default_app(method: &str, uri: &str, headers: Vec<Header>) -> Response {
    via_app(&static_request(method, uri, headers), crate::server_config::ServerConfig::default())
}

#[test]
fn a_directory_url_carries_its_index_files_validators_and_honours_conditions() {
    // Over the compression threshold (512 B) so an encoded representation is compared too.
    let body = b"<!DOCTYPE html><html><body><h1>directory index</h1><p>some more bytes for a range</p></body></html>".repeat(8);
    let (_dir, dir_url, file_url) = served_index_dir("dir_validators", &body);
    let dir_no_slash = dir_url.trim_end_matches('/').to_string();
    let get = |uri: &str, headers: Vec<Header>| default_app(METHOD.get, uri, headers);
    let head = |uri: &str, headers: Vec<Header>| default_app(METHOD.head, uri, headers);

    let direct = get(&file_url, vec![]);
    assert_eq!(200, direct.status_code);
    let etag = etag_of(&direct);
    let last_modified = header_value(&direct, Header::_LAST_MODIFIED);

    // HEAD: the directory URL reports the same validators as the file itself.
    let direct_head = head(&file_url, vec![]);
    assert_eq!(etag, etag_of(&direct_head));
    for url in [&dir_url, &dir_no_slash] {
        let response = head(url, vec![]);
        assert_eq!(200, response.status_code, "{url}");
        assert_eq!(etag, etag_of(&response), "ETag of {url}");
        assert_eq!(last_modified, header_value(&response, Header::_LAST_MODIFIED), "Last-Modified of {url}");
    }

    // GET: same bytes, type and validators as the file.
    for url in [&dir_url, &dir_no_slash] {
        let response = get(url, vec![]);
        assert_eq!(200, response.status_code, "{url}");
        assert_eq!(body.to_vec(), response.content_range_list[0].body, "{url}");
        assert_eq!(crate::mime_type::MimeType::TEXT_HTML, response.content_range_list[0].content_type, "{url}");
        assert_eq!(etag, etag_of(&response), "ETag of {url}");
        assert_eq!(last_modified, header_value(&response, Header::_LAST_MODIFIED), "Last-Modified of {url}");
        assert_eq!("no-cache", header_value(&response, Header::_CACHE_CONTROL), "{url}");
    }

    // If-None-Match: the file's ETag (alone, weak, in a list, or `*`) revalidates the directory URL.
    for url in [&dir_url, &dir_no_slash, &file_url] {
        for value in [etag.clone(), format!("W/{etag}"), format!("\"other\", {etag}"), "*".to_string()] {
            let response = get(url, vec![Header::new(Header::_IF_NONE_MATCH, value.clone())]);
            assert_eq!(304, response.status_code, "{url} If-None-Match: {value}");
            assert_eq!(etag, etag_of(&response), "{url} 304 ETag");
            assert_eq!(last_modified, header_value(&response, Header::_LAST_MODIFIED), "{url} 304 Last-Modified");
        }
        let stale = get(url, vec![Header::new(Header::_IF_NONE_MATCH, "\"stale\"".to_string())]);
        assert_eq!(200, stale.status_code, "{url} stale If-None-Match");
        assert_eq!(body.to_vec(), stale.content_range_list[0].body, "{url}");
        let head_304 = head(url, vec![Header::new(Header::_IF_NONE_MATCH, etag.clone())]);
        assert_eq!(304, head_304.status_code, "{url} HEAD If-None-Match");
    }

    // If-Modified-Since: the file's Last-Modified answers 304; an earlier date does not.
    for url in [&dir_url, &dir_no_slash, &file_url] {
        let response = get(url, vec![Header::new(Header::_IF_MODIFIED_SINCE, last_modified.clone())]);
        assert_eq!(304, response.status_code, "{url} If-Modified-Since");
        assert_eq!(etag, etag_of(&response), "{url} If-Modified-Since 304 ETag");
        let earlier = get(url, vec![Header::new(Header::_IF_MODIFIED_SINCE, "Thu, 01 Jan 1970 00:00:00 GMT".to_string())]);
        assert_eq!(200, earlier.status_code, "{url} earlier If-Modified-Since");
        // If-None-Match decides when both are present (RFC 9110 §13.1.3).
        let both = get(url, vec![
            Header::new(Header::_IF_MODIFIED_SINCE, "Thu, 01 Jan 1970 00:00:00 GMT".to_string()),
            Header::new(Header::_IF_NONE_MATCH, etag.clone()),
        ]);
        assert_eq!(304, both.status_code, "{url} If-None-Match wins");
    }

    // Range: a partial response of the index file, with the same validators as the file.
    let direct_range = get(&file_url, vec![Header::new(Header::_RANGE, "bytes=0-9".to_string())]);
    assert_eq!(206, direct_range.status_code);
    assert_eq!(body[..10].to_vec(), direct_range.content_range_list[0].body);
    for url in [&dir_url, &dir_no_slash] {
        let response = get(url, vec![Header::new(Header::_RANGE, "bytes=0-9".to_string())]);
        assert_eq!(206, response.status_code, "{url} Range");
        assert_eq!(body[..10].to_vec(), response.content_range_list[0].body, "{url} Range body");
        assert_eq!(
            Some(format!("bytes 0-9/{}", body.len())),
            crate::response::content_range_header_value(response.status_code, &response.content_range_list[0]),
            "{url} Content-Range"
        );
        assert_eq!(etag, etag_of(&response), "{url} Range ETag");
        assert_eq!(last_modified, header_value(&response, Header::_LAST_MODIFIED), "{url} Range Last-Modified");
        // A current If-Range keeps the range, like a direct request.
        let if_range = get(url, vec![
            Header::new(Header::_RANGE, "bytes=0-9".to_string()),
            Header::new(Header::_IF_RANGE, etag.clone()),
        ]);
        assert_eq!(206, if_range.status_code, "{url} Range + If-Range");
        assert_eq!(body[..10].to_vec(), if_range.content_range_list[0].body, "{url} If-Range body");
    }

    // An unsatisfiable range still names the length.
    let too_large = get(&dir_url, vec![Header::new(Header::_RANGE, "bytes=99999999-".to_string())]);
    assert_eq!(416, too_large.status_code);
    assert_eq!(format!("bytes */{}", body.len()), header_value(&too_large, Header::_CONTENT_RANGE));

    // A compressed representation is the index file's too: same body, ETag and coding as the direct URL.
    let gzip = Header::new(Header::_ACCEPT_ENCODING, "gzip".to_string());
    let dir_gzip = get(&dir_url, vec![gzip.clone()]);
    let file_gzip = get(&file_url, vec![gzip.clone()]);
    assert_eq!(200, dir_gzip.status_code);
    assert_eq!("gzip", header_value(&dir_gzip, Header::_CONTENT_ENCODING));
    assert_eq!(header_value(&file_gzip, Header::_ETAG), header_value(&dir_gzip, Header::_ETAG));
    assert_eq!(file_gzip.content_range_list[0].body, dir_gzip.content_range_list[0].body);
    assert!(dir_gzip.content_range_list[0].body.len() < body.len(), "gzip shrinks the HTML");
    assert_eq!(304, get(&dir_url, vec![gzip, Header::new(Header::_IF_NONE_MATCH, header_value(&dir_gzip, Header::_ETAG))]).status_code);
}

#[test]
fn the_root_url_serves_index_html_with_the_files_validators_and_ranges() {
    // Reads ./index.html (moved by app_index::file_retrieval under this lock).
    let _g = crate::test_env::lock();
    assert!(std::path::Path::new("index.html").is_file(), "run from the crate root, where ./index.html is the site's home page");
    let body = std::fs::read("index.html").unwrap();
    assert!(body.len() >= 10);
    let get = |uri: &str, headers: Vec<Header>| default_app(METHOD.get, uri, headers);
    let head = |uri: &str, headers: Vec<Header>| default_app(METHOD.head, uri, headers);

    let direct = get("/index.html", vec![]);
    assert_eq!(200, direct.status_code);
    let etag = etag_of(&direct);
    let last_modified = header_value(&direct, Header::_LAST_MODIFIED);

    // GET and HEAD of "/" are the file's: same bytes, type, Cache-Control and validators.
    for response in [get("/", vec![]), get("/index.html", vec![])] {
        assert_eq!(200, response.status_code);
        assert_eq!(body, response.content_range_list[0].body);
        assert_eq!(crate::mime_type::MimeType::TEXT_HTML, response.content_range_list[0].content_type);
        assert_eq!(etag, etag_of(&response));
        assert_eq!(last_modified, header_value(&response, Header::_LAST_MODIFIED));
        assert_eq!("no-cache", header_value(&response, Header::_CACHE_CONTROL));
    }
    let root_head = head("/", vec![]);
    assert_eq!(200, root_head.status_code);
    assert_eq!(etag, etag_of(&root_head));
    assert_eq!(last_modified, header_value(&root_head, Header::_LAST_MODIFIED));

    // The direct file request's ETag and Last-Modified revalidate "/".
    let root_304 = get("/", vec![Header::new(Header::_IF_NONE_MATCH, etag.clone())]);
    assert_eq!(304, root_304.status_code);
    assert_eq!(etag, etag_of(&root_304));
    assert_eq!(last_modified, header_value(&root_304, Header::_LAST_MODIFIED));
    assert_eq!(200, get("/", vec![Header::new(Header::_IF_NONE_MATCH, "\"stale\"".to_string())]).status_code);
    assert_eq!(304, head("/", vec![Header::new(Header::_IF_NONE_MATCH, etag.clone())]).status_code);
    let root_ims = get("/", vec![Header::new(Header::_IF_MODIFIED_SINCE, last_modified.clone())]);
    assert_eq!(304, root_ims.status_code);
    assert_eq!(200, get("/", vec![Header::new(Header::_IF_MODIFIED_SINCE, "Thu, 01 Jan 1970 00:00:00 GMT".to_string())]).status_code);

    // Range on "/" is the same partial response as on /index.html, validators included.
    let direct_range = get("/index.html", vec![Header::new(Header::_RANGE, "bytes=0-9".to_string())]);
    let root_range = get("/", vec![Header::new(Header::_RANGE, "bytes=0-9".to_string())]);
    assert_eq!(206, root_range.status_code);
    assert_eq!(direct_range.status_code, root_range.status_code);
    assert_eq!(direct_range.content_range_list[0].body, root_range.content_range_list[0].body);
    assert_eq!(body[..10].to_vec(), root_range.content_range_list[0].body);
    assert_eq!(
        Some(format!("bytes 0-9/{}", body.len())),
        crate::response::content_range_header_value(root_range.status_code, &root_range.content_range_list[0])
    );
    assert_eq!(etag, etag_of(&root_range));
    assert_eq!(last_modified, header_value(&root_range, Header::_LAST_MODIFIED));
    let root_if_range = get("/", vec![
        Header::new(Header::_RANGE, "bytes=0-9".to_string()),
        Header::new(Header::_IF_RANGE, etag.clone()),
    ]);
    assert_eq!(206, root_if_range.status_code);
    assert_eq!(body[..10].to_vec(), root_if_range.content_range_list[0].body);

    // An App pinned to an explicit config applies it to "/" just as it does to "/index.html".
    let pinned = crate::server_config::ServerConfig {
        static_cache_control: "public, max-age=60".to_string(),
        nanos_headers: true,
        ..crate::server_config::ServerConfig::default()
    };
    for url in ["/", "/index.html"] {
        let cached = via_app(&static_request(METHOD.get, url, vec![Header::new(Header::_IF_NONE_MATCH, etag.clone())]), pinned.clone());
        assert_eq!(304, cached.status_code, "{url} with the pinned config");
        assert_eq!("public, max-age=60", header_value(&cached, Header::_CACHE_CONTROL), "{url}");
        assert!(cached.headers.iter().any(|h| h.name == Header::_LAST_MODIFIED_UNIX_EPOCH_NANOS), "{url} nanos");
    }
}

#[test]
fn ordinary_files_and_missing_paths_keep_their_behavior() {
    // A plain file still revalidates and ranges as before.
    let file = default_app(METHOD.get, "/static/test.txt", vec![]);
    assert_eq!(200, file.status_code);
    let etag = etag_of(&file);
    let last_modified = header_value(&file, Header::_LAST_MODIFIED);
    assert_eq!(304, default_app(METHOD.get, "/static/test.txt", vec![Header::new(Header::_IF_NONE_MATCH, etag)]).status_code);
    assert_eq!(304, default_app(METHOD.head, "/static/test.txt", vec![Header::new(Header::_IF_MODIFIED_SINCE, last_modified)]).status_code);
    let range = default_app(METHOD.get, "/static/test.txt", vec![Header::new(Header::_RANGE, "bytes=0-4".to_string())]);
    assert_eq!(206, range.status_code);
    assert_eq!(5, range.content_range_list[0].body.len());

    // A missing path is still a 404.
    assert_eq!(404, default_app(METHOD.get, "/rws-test-no-such-dir-63/", vec![]).status_code);
    assert_eq!(404, default_app(METHOD.head, "/rws-test-no-such-file-63.txt", vec![]).status_code);

    // A directory without an index.html still renders the listing.
    let dir = crate::test_env::TempPath::new_in_cwd("dir_listing_still_rendered");
    std::fs::create_dir(&*dir).unwrap();
    std::fs::write(dir.join("entry.txt"), "x").unwrap();
    let name = dir.file_name().unwrap().to_string_lossy().to_string();
    let listing = default_app(METHOD.get, &format!("/{name}/"), vec![]);
    assert_eq!(200, listing.status_code);
    let html = String::from_utf8_lossy(&listing.content_range_list[0].body);
    assert!(html.starts_with("<!DOCTYPE html>"), "still a directory listing");
    assert!(html.contains("entry.txt"));
}

#[test]
fn options_on_a_directory_index_stays_204_without_a_body() {
    let (_dir, dir_url, _file_url) = served_index_dir("options_index_dir", b"<h1>options</h1>");
    let dir_no_slash = dir_url.trim_end_matches('/').to_string();

    // The directory-index fast path in process_general is GET/HEAD only:
    // OPTIONS goes through the general path and keeps its 204 (#82 review of #86).
    for url in [dir_url.as_str(), dir_no_slash.as_str()] {
        let response = default_app(METHOD.options, url, vec![]);
        assert_eq!(204, response.status_code, "OPTIONS {url}");
        let raw = Response::generate_response(response, static_request(METHOD.options, url, vec![]));
        let head = String::from_utf8_lossy(&raw).to_ascii_lowercase();
        assert!(raw.ends_with(b"\r\n\r\n"), "OPTIONS {url} must end at its head: {head}");
        assert!(!head.contains("content-length:"), "a 204 has no Content-Length: {head}");
        assert!(!head.contains("content-type:"), "a 204 has no Content-Type: {head}");
    }
    // GET and HEAD still answer from the index file with its validators.
    for method in [METHOD.get, METHOD.head] {
        let response = default_app(method, &dir_url, vec![]);
        assert_eq!(200, response.status_code, "{method} {dir_url}");
        assert!(response.headers.iter().any(|h| h.name == Header::_ETAG), "{method} {dir_url} keeps its ETag");
    }

    // `/` is IndexController's route (not the directory resolver), so OPTIONS
    // there keeps its pre-existing answer: 200 with the home page.
    let root = default_app(METHOD.options, "/", vec![]);
    assert_eq!(200, root.status_code, "OPTIONS / keeps its pre-existing IndexController response");
    assert!(!root.content_range_list.is_empty(), "OPTIONS / still carries the home page");

    // A directory without an index.html keeps its 204 too (and no body).
    let dir = crate::test_env::TempPath::new_in_cwd("options_no_index_dir");
    std::fs::create_dir(&*dir).unwrap();
    std::fs::write(dir.join("entry.txt"), "x").unwrap();
    let dir_name = dir.file_name().unwrap().to_string_lossy().to_string();
    for url in [format!("/{dir_name}/"), format!("/{dir_name}")] {
        let response = default_app(METHOD.options, &url, vec![]);
        assert_eq!(204, response.status_code, "OPTIONS {url} without an index");
        let raw = Response::generate_response(response, static_request(METHOD.options, &url, vec![]));
        assert!(raw.ends_with(b"\r\n\r\n"), "OPTIONS {url} without an index must end at its head");
    }
}

#[test]
fn cors_preflight_to_a_directory_index_stays_204_with_cors_headers() {
    let config = crate::server_config::ServerConfig {
        cors_allow_all: false,
        cors_allow_origins: "https://app.example.com".to_string(),
        cors_allow_methods: "GET, POST".to_string(),
        cors_allow_headers: "content-type, x-custom-header".to_string(),
        cors_allow_credentials: "true".to_string(),
        cors_max_age: "86400".to_string(),
        ..crate::server_config::ServerConfig::default()
    };
    let headers = vec![
        Header::new(Header::_ORIGIN, "https://app.example.com".to_string()),
        Header::new(Header::_ACCESS_CONTROL_REQUEST_METHOD, "POST".to_string()),
        Header::new(Header::_ACCESS_CONTROL_REQUEST_HEADERS, "content-type".to_string()),
    ];
    let (_dir, dir_url, _file_url) = served_index_dir("options_index_cors", b"<h1>cors</h1>");
    let dir_no_slash = dir_url.trim_end_matches('/').to_string();
    for url in [dir_url.as_str(), dir_no_slash.as_str()] {
        let request = static_request(METHOD.options, url, headers.clone());
        let response = via_app(&request, config.clone());
        assert_eq!(204, response.status_code, "preflight {url}");
        assert_eq!(Some("https://app.example.com"), response.header(Header::_ACCESS_CONTROL_ALLOW_ORIGIN).map(|h| h.value.as_ref()));
        assert_eq!(Some("GET, POST"), response.header(Header::_ACCESS_CONTROL_ALLOW_METHODS).map(|h| h.value.as_ref()));
        assert_eq!(Some("content-type, x-custom-header"), response.header(Header::_ACCESS_CONTROL_ALLOW_HEADERS).map(|h| h.value.as_ref()));
        assert_eq!(Some("true"), response.header(Header::_ACCESS_CONTROL_ALLOW_CREDENTIALS).map(|h| h.value.as_ref()));
        assert_eq!(Some("86400"), response.header(Header::_ACCESS_CONTROL_MAX_AGE).map(|h| h.value.as_ref()));
        let raw = Response::generate_response(response, request);
        let head = String::from_utf8_lossy(&raw).to_ascii_lowercase();
        assert!(raw.ends_with(b"\r\n\r\n"), "preflight {url} must end at its head: {head}");
        assert!(!head.contains("content-length:"), "preflight {url} has no Content-Length: {head}");
        assert!(!head.contains("content-type:"), "preflight {url} has no Content-Type: {head}");
    }
}
