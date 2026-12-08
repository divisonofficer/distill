//! Images attached to chat messages, stored on this device only. A message carries a small
//! placeholder text file named `postudio-image-<id>` (so the signed, synced chat event format is
//! unchanged); the bytes live here, content-addressed, and are sent to the model for the latest
//! message only. Merge `router` inside the trusted owner/Origin guard.
use crate::library_pdf::error;
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};

pub(crate) const MAX_IMAGE: usize = 8 * 1024 * 1024;
const BODY_LIMIT: usize = MAX_IMAGE / 3 * 4 + 64 * 1024;
pub(crate) const PLACEHOLDER_PREFIX: &str = "postudio-image-";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PutBody {
    mime: String,
    data_base64: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    id: String,
    mime: &'static str,
    size: usize,
}

/// `(extension, mime)` when the bytes really are that image type; the claimed mime must agree.
fn sniff(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("png", "image/png"))
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some(("jpg", "image/jpeg"))
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(("gif", "image/gif"))
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(("webp", "image/webp"))
    } else {
        None
    }
}
pub(crate) fn mime_of_ext(ext: &str) -> Option<&'static str> {
    match ext {
        "png" => Some("image/png"),
        "jpg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}
/// `<64 hex>.<png|jpg|gif|webp>`
pub(crate) fn valid_id(id: &str) -> bool {
    id.split_once('.').is_some_and(|(sha, ext)| {
        sha.len() == 64 && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) && mime_of_ext(ext).is_some()
    })
}
/// The image id a placeholder file name points at, if it is one.
pub(crate) fn placeholder_id(file_name: &str) -> Option<&str> {
    file_name.strip_prefix(PLACEHOLDER_PREFIX).filter(|id| valid_id(id))
}
fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    ring::digest::digest(&ring::digest::SHA256, bytes).as_ref().iter().fold(String::with_capacity(64), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

pub fn router(dir: PathBuf) -> Router {
    Router::new()
        .route("/api/chats/images", axum::routing::put(put_image).layer(DefaultBodyLimit::max(BODY_LIMIT)))
        .route("/api/chats/images/{id}", get(get_image))
        .with_state(Arc::new(dir))
}

fn unavailable() -> Response {
    error(StatusCode::SERVICE_UNAVAILABLE, "image_store_unavailable")
}

async fn put_image(State(dir): State<Arc<PathBuf>>, Json(body): Json<PutBody>) -> Response {
    if body.data_base64.len() > MAX_IMAGE / 3 * 4 + 8 {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "image_too_large");
    }
    let Ok(bytes) = STANDARD.decode(body.data_base64.as_bytes()) else {
        return error(StatusCode::BAD_REQUEST, "invalid_base64");
    };
    if bytes.len() > MAX_IMAGE {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "image_too_large");
    }
    let Some((ext, mime)) = sniff(&bytes) else {
        return error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "not_an_image");
    };
    if body.mime != mime && !(body.mime == "image/jpg" && mime == "image/jpeg") {
        return error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "mime_mismatch");
    }
    let id = format!("{}.{ext}", sha256_hex(&bytes));
    let size = bytes.len();
    let path = dir.join(&id);
    let dir2 = dir.clone();
    let written = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        use std::io::Write as _;
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&*dir2)?;
        }
        #[cfg(not(unix))]
        std::fs::create_dir_all(&*dir2)?;
        if path.exists() {
            return Ok(());
        }
        let tmp = dir2.join(format!(".{}.tmp", path.file_name().unwrap().to_string_lossy()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, &path)
    })
    .await;
    match written {
        Ok(Ok(())) => Json(Stored { id, mime, size }).into_response(),
        _ => unavailable(),
    }
}

async fn get_image(State(dir): State<Arc<PathBuf>>, Path(id): Path<String>) -> Response {
    if !valid_id(&id) {
        return error(StatusCode::BAD_REQUEST, "invalid_image_id");
    }
    let Some(mime) = id.rsplit('.').next().and_then(mime_of_ext) else {
        return error(StatusCode::BAD_REQUEST, "invalid_image_id");
    };
    match tokio::fs::read(dir.join(&id)).await {
        Ok(bytes) => {
            let mut response = Response::new(Body::from(bytes));
            let headers = response.headers_mut();
            headers.insert(header::CONTENT_TYPE, mime.parse().unwrap());
            headers.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
            headers.insert(header::CONTENT_SECURITY_POLICY, "sandbox; default-src 'none'".parse().unwrap());
            // Content-addressed: the bytes behind an id never change.
            headers.insert(header::CACHE_CONTROL, "private, max-age=31536000, immutable".parse().unwrap());
            response
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => error(StatusCode::NOT_FOUND, "image_not_found"),
        Err(_) => unavailable(),
    }
}

/// `(mime, base64)` for the model, or None if this device does not have it.
pub(crate) async fn load_for_model(dir: &std::path::Path, id: &str) -> Option<(&'static str, String)> {
    if !valid_id(id) {
        return None;
    }
    let mime = id.rsplit('.').next().and_then(mime_of_ext)?;
    let bytes = tokio::fs::read(dir.join(id)).await.ok()?;
    (bytes.len() <= MAX_IMAGE).then(|| (mime, STANDARD.encode(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_images_are_recognised_by_their_bytes() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n....").map(|s| s.0), Some("png"));
        assert_eq!(sniff(b"\xff\xd8\xff\xe0....").map(|s| s.0), Some("jpg"));
        assert_eq!(sniff(b"GIF89a....").map(|s| s.0), Some("gif"));
        assert_eq!(sniff(b"RIFF\x00\x00\x00\x00WEBPVP8 ").map(|s| s.0), Some("webp"));
        for not in [&b"%PDF-1.4"[..], b"<svg xmlns=", b"<html>", b"", b"RIFF\x00\x00\x00\x00WAVEfmt "] {
            assert!(sniff(not).is_none());
        }
    }

    #[test]
    fn ids_and_placeholders_are_never_paths() {
        let sha = "a".repeat(64);
        assert!(valid_id(&format!("{sha}.png")));
        assert!(valid_id(&format!("{sha}.webp")));
        for bad in [format!("{sha}.svg"), format!("{sha}"), format!("../{sha}.png"), format!("{}.png", "A".repeat(64)), format!("{}.png", "a".repeat(63)), "x.png".to_string()] {
            assert!(!valid_id(&bad), "{bad}");
        }
        assert_eq!(placeholder_id(&format!("postudio-image-{sha}.png")), Some(format!("{sha}.png").as_str()));
        assert_eq!(placeholder_id("notes.txt"), None);
        assert_eq!(placeholder_id("postudio-image-../x.png"), None);
        assert!(BODY_LIMIT > MAX_IMAGE / 3 * 4);
    }
}
