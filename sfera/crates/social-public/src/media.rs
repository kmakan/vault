//! Файлы публичных каналов: содержимое адресуется SHA-256, без ключей.
//!
//! Загрузка только с Bearer-токеном владельца upload. Метаданные и байты
//! должны совпасть; `..`, произвольные пути и HTML/SVG как активный документ
//! не принимаются. Чтение доступно по точному id, размер известен заранее.

use std::path::Path;
use axum::body::Bytes;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use crate::attachment::{PublicAttachment, MAX_PUBLIC_MEDIA_BYTES};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaReceipt {
    pub blob_id: String,
    pub size: u64,
    pub mime: String,
}

pub fn metadata(state_root: &Path, id: &str) -> Option<PublicAttachment> {
    if !valid_id(id) { return None; }
    let path = state_root.join("media").join(format!("{id}.json"));
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub fn get(state_root: &Path, id: &str) -> Response {
    get_with_range(state_root, id, None)
}

pub fn get_with_range(state_root: &Path, id: &str, range: Option<&str>) -> Response {
    let Some(attachment) = metadata(state_root, id) else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    let path = state_root.join("media").join(format!("{id}.bin"));
    let Ok(bytes) = std::fs::read(path) else {
        return (StatusCode::SERVICE_UNAVAILABLE, "media unavailable").into_response();
    };
    if attachment.verify(&bytes).is_err() {
        return (StatusCode::SERVICE_UNAVAILABLE, "media integrity failure").into_response();
    }
    let (status, start, end) = match range {
        None => (StatusCode::OK, 0, bytes.len()),
        Some(value) => match parse_range(value, bytes.len()) {
            Some((start, end)) => (StatusCode::PARTIAL_CONTENT, start, end),
            None => {
                let mut response = (StatusCode::RANGE_NOT_SATISFIABLE).into_response();
                response.headers_mut().insert(
                    header::CONTENT_RANGE,
                    HeaderValue::from_str(&format!("bytes */{}", bytes.len())).unwrap(),
                );
                return response;
            }
        },
    };
    let mut response = (status, bytes[start..end].to_vec()).into_response();
    let Ok(mime) = HeaderValue::from_str(&attachment.mime) else {
        return (StatusCode::SERVICE_UNAVAILABLE, "media metadata failure").into_response();
    };
    response.headers_mut().insert(header::CONTENT_TYPE, mime);
    response.headers_mut().insert(header::CONTENT_LENGTH, HeaderValue::from(end - start));
    response.headers_mut().insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if status == StatusCode::PARTIAL_CONTENT {
        response.headers_mut().insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {start}-{}/{}", end - 1, bytes.len())).unwrap(),
        );
    }
    response.headers_mut().insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=31536000, immutable"));
    response
}

/// Один байтовый диапазон. Несколько ranges и multipart не нужны плееру и не
/// расширяют атаку на память. start/end — half-open; suffix bytes=-N учтён.
fn parse_range(value: &str, size: usize) -> Option<(usize, usize)> {
    let spec = value.strip_prefix("bytes=")?;
    if spec.contains(',') || size == 0 { return None; }
    let (start, end) = spec.split_once('-')?;
    if start.is_empty() {
        let suffix = end.parse::<usize>().ok()?;
        if suffix == 0 { return None; }
        let start = size.saturating_sub(suffix);
        return Some((start, size));
    }
    let start = start.parse::<usize>().ok()?;
    let end = if end.is_empty() { size - 1 } else { end.parse::<usize>().ok()? };
    if start >= size || start > end { return None; }
    Some((start, (end + 1).min(size)))
}

pub fn put(state_root: &Path, metadata: PublicAttachment, bytes: Bytes) -> Result<MediaReceipt, StatusCode> {
    if bytes.len() as u64 > MAX_PUBLIC_MEDIA_BYTES || metadata.verify(&bytes).is_err() {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let root = state_root.join("media");
    std::fs::create_dir_all(&root).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let bin = root.join(format!("{}.bin", metadata.blob_id));
    let meta = root.join(format!("{}.json", metadata.blob_id));
    // Content-addressed id: identical bytes are an idempotent retry. Existing
    // different metadata is not silently replaced.
    if let Some(previous) = self::metadata(state_root, &metadata.blob_id) {
        if previous != metadata { return Err(StatusCode::CONFLICT); }
    }
    if !bin.exists() {
        write_new(&bin, &bytes)?;
    }
    if !meta.exists() {
        let encoded = serde_json::to_vec(&metadata).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        write_new(&meta, &encoded)?;
    }
    Ok(MediaReceipt { blob_id: metadata.blob_id, size: metadata.size, mime: metadata.mime })
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), StatusCode> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true).create_new(true).open(path).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    file.write_all(bytes).and_then(|()| file.sync_all()).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

fn valid_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_roundtrip_is_content_addressed_and_immutable() {
        let dir = tempfile::tempdir().unwrap();
        let metadata = PublicAttachment::from_plaintext("image/png", b"public image").unwrap();
        let first = put(dir.path(), metadata.clone(), Bytes::from_static(b"public image")).unwrap();
        assert_eq!(first.size, 12);
        put(dir.path(), metadata.clone(), Bytes::from_static(b"public image")).unwrap();
        assert_eq!(put(dir.path(), metadata.clone(), Bytes::from_static(b"changed image")), Err(StatusCode::UNPROCESSABLE_ENTITY));
        assert_eq!(get(dir.path(), "../secret").status(), StatusCode::NOT_FOUND);
        assert_eq!(get(dir.path(), &metadata.blob_id).status(), StatusCode::OK);
        assert!(super::metadata(dir.path(), &metadata.blob_id).unwrap().verify(b"public image").is_ok());
    }

    #[test]
    fn range_returns_requested_slice_and_rejects_invalid_ranges() {
        let dir = tempfile::tempdir().unwrap();
        let metadata = PublicAttachment::from_plaintext("video/mp4", b"0123456789").unwrap();
        put(dir.path(), metadata.clone(), Bytes::from_static(b"0123456789")).unwrap();
        let response = get_with_range(dir.path(), &metadata.blob_id, Some("bytes=2-5"));
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 2-5/10");
        assert_eq!(response.headers()[header::ACCEPT_RANGES], "bytes");
        let response = get_with_range(dir.path(), &metadata.blob_id, Some("bytes=-3"));
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 7-9/10");
        assert_eq!(get_with_range(dir.path(), &metadata.blob_id, Some("bytes=20-")).status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(get_with_range(dir.path(), &metadata.blob_id, Some("bytes=0-1,4-5")).status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(get_with_range(dir.path(), &metadata.blob_id, Some("bytes=6-3")).status(), StatusCode::RANGE_NOT_SATISFIABLE);
    }
}
