//! The owner's Brave Search API key, kept on this device. The browser can set, test and remove
//! it but never read it back (only "configured" and the last four characters). The key is passed to
//! the model host only for owner-validated local completions. Merge `router` inside the trusted
//! owner/Origin guard.
use crate::library_pdf::error;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::json;
use std::{path::PathBuf, sync::Arc, time::Duration};

const FILE: &str = "brave-search.key";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct KeyBody {
    api_key: String,
}

/// Brave keys are short ASCII tokens; anything else is a paste mistake.
pub(crate) fn valid_key(key: &str) -> bool {
    (16..=128).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn path(dir: &std::path::Path) -> PathBuf {
    dir.join("secrets").join(FILE)
}

pub(crate) async fn load(state_dir: &std::path::Path) -> Option<String> {
    let key = tokio::fs::read_to_string(path(state_dir)).await.ok()?;
    let key = key.trim().to_owned();
    valid_key(&key).then_some(key)
}

pub fn router(state_dir: PathBuf) -> Router {
    Router::new()
        .route(
            "/api/settings/web-search",
            get(status).put(save).delete(remove).layer(DefaultBodyLimit::max(1024)),
        )
        .route("/api/settings/web-search/test", post(test).layer(DefaultBodyLimit::max(1024)))
        .with_state(Arc::new(state_dir))
}

async fn status(State(dir): State<Arc<PathBuf>>) -> Response {
    match load(&dir).await {
        Some(key) => Json(json!({"configured": true, "last4": &key[key.len() - 4..]})).into_response(),
        None => Json(json!({"configured": false})).into_response(),
    }
}

async fn save(State(dir): State<Arc<PathBuf>>, Json(body): Json<KeyBody>) -> Response {
    let key = body.api_key.trim().to_owned();
    if !valid_key(&key) {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_key");
    }
    let target = path(&dir);
    let last4 = key[key.len() - 4..].to_owned();
    let written = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        use std::io::Write as _;
        let parent = target.parent().expect("secrets dir");
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(parent)?;
        }
        #[cfg(not(unix))]
        std::fs::create_dir_all(parent)?;
        let temp = target.with_extension("tmp");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        file.write_all(key.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&temp, &target)
    })
    .await;
    match written {
        Ok(Ok(())) => Json(json!({"configured": true, "last4": last4})).into_response(),
        _ => error(StatusCode::SERVICE_UNAVAILABLE, "key_store_unavailable"),
    }
}

async fn remove(State(dir): State<Arc<PathBuf>>) -> Response {
    match tokio::fs::remove_file(path(&dir)).await {
        Ok(()) => Json(json!({"configured": false})).into_response(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Json(json!({"configured": false})).into_response(),
        Err(_) => error(StatusCode::SERVICE_UNAVAILABLE, "key_store_unavailable"),
    }
}

/// One real search request so the owner learns right away whether the key works.
async fn test(State(dir): State<Arc<PathBuf>>) -> Response {
    let Some(key) = load(&dir).await else {
        return error(StatusCode::CONFLICT, "no_key");
    };
    let client = match reqwest::Client::builder().timeout(Duration::from_secs(10)).redirect(reqwest::redirect::Policy::none()).build() {
        Ok(client) => client,
        Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "client_unavailable"),
    };
    let result = client
        .get("https://api.search.brave.com/res/v1/web/search")
        .header("X-Subscription-Token", key)
        .query(&[("q", "postudio"), ("count", "1")])
        .send()
        .await;
    match result {
        Ok(response) if response.status().is_success() => Json(json!({"ok": true})).into_response(),
        Ok(response) if matches!(response.status().as_u16(), 401 | 403 | 422) => {
            Json(json!({"ok": false, "reason": "rejected"})).into_response()
        }
        Ok(response) if response.status().as_u16() == 429 => Json(json!({"ok": false, "reason": "rate_limited"})).into_response(),
        _ => Json(json!({"ok": false, "reason": "unreachable"})).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plausible_keys_are_stored() {
        assert!(valid_key("BSAabcdEFGH1234_-xyzQRST"));
        for bad in ["", "short", "has space in the middle of it", "key\nwith-newline-0000000", &"a".repeat(129), "한글키한글키한글키한글키한글키"] {
            assert!(!valid_key(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn the_key_round_trips_privately_and_can_be_removed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).await.is_none());
        let state = State(Arc::new(dir.path().to_path_buf()));
        let saved = save(state.clone(), Json(KeyBody { api_key: "  BSAabcdEFGH1234_-xyzQRST ".into() })).await;
        assert_eq!(saved.status(), StatusCode::OK);
        assert_eq!(load(dir.path()).await.as_deref(), Some("BSAabcdEFGH1234_-xyzQRST"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(path(dir.path())).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let body = axum::body::to_bytes(status(state.clone()).await.into_body(), 4096).await.unwrap();
        let text = String::from_utf8(body.to_vec()).unwrap();
        assert!(text.contains("xyzQRST".get(3..).unwrap()) && !text.contains("BSAabcd"), "{text}");
        assert_eq!(save(state.clone(), Json(KeyBody { api_key: "bad key".into() })).await.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(remove(state.clone()).await.status(), StatusCode::OK);
        assert!(load(dir.path()).await.is_none());
        assert_eq!(remove(state).await.status(), StatusCode::OK, "removing twice is fine");
    }
}
