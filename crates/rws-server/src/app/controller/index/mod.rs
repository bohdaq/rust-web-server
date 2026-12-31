#[cfg(test)]
mod tests;

use file_ext::FileExt;
use crate::app::controller::static_resource::StaticResourceController;
use crate::controller::Controller;
use crate::mime_type::MimeType;
use crate::range::Range;
use crate::request::{METHOD, Request};
use crate::response::{Response, STATUS_CODE_REASON_PHRASE};
use crate::server::ConnectionInfo;
use crate::server_config::ServerConfig;
use crate::symbol::SYMBOL;

pub struct IndexController;

impl Controller for IndexController {
    fn is_matching(request: &Request, _connection: &ConnectionInfo) -> bool {
        request.request_uri == SYMBOL.slash
    }

    fn process(request: &Request, mut response: Response, _connection: &ConnectionInfo) -> Response {
        // The site's own index.html is a static file: a GET/HEAD of `/` is
        // served exactly as a direct request for `/index.html` — the same
        // validators, `304`, byte ranges, HEAD headers and compression (#63).
        // Without ./index.html the embedded page below stays the home page.
        if (request.method == METHOD.get || request.method == METHOD.head)
            && request.request_uri == SYMBOL.slash
            && FileExt::does_file_exist(IndexController::INDEX_FILEPATH)
        {
            let config = ServerConfig::current();
            let mut index_request = request.clone();
            index_request.request_uri = format!("/{}", IndexController::INDEX_FILEPATH);
            if let Some(served) = StaticResourceController::serve_regular_file(&index_request, &mut response, &config) {
                return served;
            }
            return StaticResourceController::process_general(&index_request, response, &config);
        }

        response.status_code = *STATUS_CODE_REASON_PHRASE.n200_ok.status_code;
        response.reason_phrase = STATUS_CODE_REASON_PHRASE.n200_ok.reason_phrase.to_string();


        if FileExt::does_file_exist(IndexController::INDEX_FILEPATH) {
            let boxed_content_range =
                Range::get_content_range_of_a_file(IndexController::INDEX_FILEPATH);

            if boxed_content_range.is_ok() {
                let content_range = boxed_content_range.unwrap();
                let content_range_list = vec![content_range];
                response.content_range_list = content_range_list;
            } else {
                let error = boxed_content_range.err().unwrap();
                let mime_type = MimeType::TEXT_HTML.to_string();
                let content_range = Range::get_content_range(
                    Vec::from(error.as_bytes()),
                    mime_type
                );

                let content_range_list = vec![content_range];
                response.content_range_list = content_range_list;
                response.status_code = *STATUS_CODE_REASON_PHRASE.n500_internal_server_error.status_code;
                response.reason_phrase = STATUS_CODE_REASON_PHRASE.n500_internal_server_error.reason_phrase.to_string();
            }
        } else {
            let index_file = include_bytes!("index.html");

            let content_range =
                Range::get_content_range(index_file.to_vec(), MimeType::TEXT_HTML.to_string());


            let content_range_list = vec![content_range];
            response.content_range_list = content_range_list;

        }

        response
    }
}

impl IndexController {
    pub const INDEX_FILEPATH: &'static str = "index.html";

    pub fn is_matching_request(request: &Request) -> bool {
        request.request_uri == SYMBOL.slash
    }

    pub fn process_request(_request: &Request, mut response: Response) -> Response {
        response.status_code = *STATUS_CODE_REASON_PHRASE.n200_ok.status_code;
        response.reason_phrase = STATUS_CODE_REASON_PHRASE.n200_ok.reason_phrase.to_string();


        if FileExt::does_file_exist(IndexController::INDEX_FILEPATH) {
            let boxed_content_range =
                Range::get_content_range_of_a_file(IndexController::INDEX_FILEPATH);

            if boxed_content_range.is_ok() {
                let content_range = boxed_content_range.unwrap();
                let content_range_list = vec![content_range];
                response.content_range_list = content_range_list;
            } else {
                let error = boxed_content_range.err().unwrap();
                let mime_type = MimeType::TEXT_HTML.to_string();
                let content_range = Range::get_content_range(
                    Vec::from(error.as_bytes()),
                    mime_type
                );

                let content_range_list = vec![content_range];
                response.content_range_list = content_range_list;
                response.status_code = *STATUS_CODE_REASON_PHRASE.n500_internal_server_error.status_code;
                response.reason_phrase = STATUS_CODE_REASON_PHRASE.n500_internal_server_error.reason_phrase.to_string();
            }
        } else {
            let index_file = include_bytes!("index.html");

            let content_range =
                Range::get_content_range(index_file.to_vec(), MimeType::TEXT_HTML.to_string());


            let content_range_list = vec![content_range];
            response.content_range_list = content_range_list;

        }

        response
    }
}
