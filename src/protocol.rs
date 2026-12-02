use std::borrow::Cow;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use url::Url;
use wry::http::{header, Request, Response, StatusCode};

use crate::player::PLAYER_HTML;
use crate::ui;

/// Custom `owpe://` protocol handler shared by both the Studio preview and WorkerW wallpaper windows.
/// Supports:
/// - `owpe://localhost/studio` -> OWPE Studio UI HTML
/// - `owpe://localhost/player` -> live wallpaper runtime HTML
/// - `owpe://localhost/media?path=<percent_encoded_path>` -> streaming local video/image with HTTP Range (206)
/// - `owpe://localhost/html?path=<percent_encoded_path>` -> local HTML file
pub fn handle_owpe_protocol(request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let uri_str = request.uri().to_string();
    let parsed = match Url::parse(&uri_str) {
        Ok(u) => u,
        Err(_) => return text_response(StatusCode::BAD_REQUEST, "Invalid URI"),
    };

    let path = parsed.path();
    if path == "/studio" {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .body(Cow::Owned(ui::studio_html().into_bytes()))
            .unwrap();
    }

    if path == "/player" || path == "/" {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(Cow::Borrowed(PLAYER_HTML.as_bytes()))
            .unwrap();
    }

    if path == "/media" || path == "/html" {
        let file_path_str = parsed
            .query_pairs()
            .find(|(k, _)| k == "path")
            .map(|(_, v)| v.into_owned());

        let Some(file_path_str) = file_path_str else {
            return text_response(StatusCode::BAD_REQUEST, "Missing path query parameter");
        };

        let file_path = PathBuf::from(&file_path_str);
        if !file_path.exists() || !file_path.is_file() {
            return text_response(StatusCode::NOT_FOUND, "File not found");
        }

        return serve_file_with_range(&file_path, &request);
    }

    text_response(StatusCode::NOT_FOUND, "Unknown OWPE route")
}

fn serve_file_with_range(
    path: &PathBuf,
    request: &Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(_) => return text_response(StatusCode::FORBIDDEN, "Cannot open file"),
    };

    let metadata = match file.metadata() {
        Ok(m) => m,
        Err(_) => return text_response(StatusCode::INTERNAL_SERVER_ERROR, "Metadata error"),
    };
    let total_len = metadata.len();

    let mime = mime_guess::from_path(path)
        .first_or_octet_stream()
        .essence_str()
        .to_string();

    if let Some(range_val) = request.headers().get(header::RANGE).and_then(|v| v.to_str().ok()) {
        if let Some((start, end)) = parse_byte_range(range_val, total_len) {
            let chunk_len = (end - start + 1).min(4 * 1024 * 1024); // Cap single range chunk to 4MB
            let actual_end = start + chunk_len - 1;
            let mut buf = vec![0u8; chunk_len as usize];

            if file.seek(SeekFrom::Start(start)).is_ok() && file.read_exact(&mut buf).is_ok() {
                return Response::builder()
                    .status(StatusCode::PARTIAL_CONTENT)
                    .header(header::CONTENT_TYPE, mime)
                    .header(header::ACCEPT_RANGES, "bytes")
                    .header(
                        header::CONTENT_RANGE,
                        format!("bytes {}-{}/{}", start, actual_end, total_len),
                    )
                    .header(header::CONTENT_LENGTH, chunk_len.to_string())
                    .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                    .body(Cow::Owned(buf))
                    .unwrap();
            }
        }
    }

    let mut buf = Vec::with_capacity(total_len.min(32 * 1024 * 1024) as usize);
    if file.read_to_end(&mut buf).is_err() {
        return text_response(StatusCode::INTERNAL_SERVER_ERROR, "Failed to read file");
    }

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, buf.len().to_string())
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(Cow::Owned(buf))
        .unwrap()
}

fn parse_byte_range(header_val: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let range = header_val.strip_prefix("bytes=")?;
    let first = range.split(',').next()?.trim();
    let (start_s, end_s) = first.split_once('-')?;

    if start_s.is_empty() {
        let suffix: u64 = end_s.parse().ok()?;
        let start = total_len.saturating_sub(suffix);
        return Some((start, total_len - 1));
    }

    let start: u64 = start_s.parse().ok()?;
    if start >= total_len {
        return None;
    }

    let end = if end_s.is_empty() {
        total_len - 1
    } else {
        end_s.parse::<u64>().ok()?.min(total_len - 1)
    };

    if end < start {
        return None;
    }
    Some((start, end))
}

fn text_response(status: StatusCode, msg: &str) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Cow::Owned(msg.as_bytes().to_vec()))
        .unwrap()
}
