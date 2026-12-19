//! `luma-image://` 自定义协议：只按不透明 cache key 解析本地图片。
//!
//! - key 必须是 32 位小写十六进制，不允许任何路径分隔符或 `..`；
//! - 解析失败一律 404，不回显任何路径或内部错误；
//! - 响应头固定 `Cache-Control: private`，不跨会话共享。

use crate::state::AppState;
use luma_adapters::sniff_content_type;
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, Manager};

fn not_found() -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Vec::new())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn valid_key(key: &str) -> bool {
    key.len() == 32
        && key
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

pub async fn handle(app: AppHandle, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    let path = request.uri().path();
    let key = percent_decode(path.trim_start_matches('/'));
    if !valid_key(&key) {
        return not_found();
    }

    let state = app.state::<AppState>();
    let relative = match state.ports.images.resolve(&key).await {
        Ok(Some(relative)) => relative,
        _ => return not_found(),
    };
    let full = state.data_dir.join(&relative);
    let bytes = match tokio::fs::read(&full).await {
        Ok(bytes) if !bytes.is_empty() => bytes,
        _ => return not_found(),
    };
    let _ = state.ports.images.touch(&key).await;

    let content_type = sniff_content_type(&bytes);
    if content_type == "application/octet-stream" {
        return not_found();
    }
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "private, max-age=86400")
        .header("X-Content-Type-Options", "nosniff")
        .body(bytes)
        .unwrap_or_else(|_| not_found())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_key_paths() {
        assert!(!valid_key("..%2f..%2fetc"));
        assert!(!valid_key("abc"));
        assert!(valid_key("0123456789abcdef0123456789abcdef"));
    }

    #[test]
    fn decodes_percent_sequences() {
        assert_eq!(percent_decode("%2e%2e%2f"), "../");
        assert_eq!(percent_decode("plain"), "plain");
    }
}
