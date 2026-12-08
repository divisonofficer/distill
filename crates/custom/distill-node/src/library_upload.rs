//! PDFs the owner attaches to an existing library paper, for papers the server cannot fetch
//! itself (paywalled, no arXiv copy). Merge `router` inside the trusted owner/Origin guard and
//! never on the untrusted listener.
//!
//! Local only: bytes live in `<library dir>/pdfs/<sha256>.pdf` and the paper→file link in
//! `pdfs/index.json`. Neither is part of the library snapshot or the peer-sync wire, so an
//! upload (and the fact that it exists) never reaches another node.
//!
//! Uploads travel as base64 inside JSON: the guard requires `application/json` on every write,
//! and that rule is the CSRF defence, so it is deliberately not relaxed for this route.
use crate::library::{LibraryStore, notes::{Memo, View}};
use crate::library_pdf::{error, pdf_response, range_error};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};
use tokio::sync::Mutex;

/// Raw PDF bytes. As base64 JSON this is ~53 MB, which is already a multi-copy memory spike.
const MAX_UPLOAD: usize = 40 * 1024 * 1024;
const BODY_LIMIT: usize = MAX_UPLOAD / 3 * 4 + 64 * 1024;
const MAX_TOTAL: u64 = 2 * 1024 * 1024 * 1024;
const MAX_FILES: usize = 400;
const INDEX_FILE: &str = "index.json";

#[derive(Clone)]
struct UploadState {
    library: LibraryStore,
    dir: Arc<PathBuf>,
    // Serializes index read-modify-write and quota checks.
    lock: Arc<Mutex<()>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Entry {
    sha256: String,
    size: u64,
}
type Index = BTreeMap<String, Entry>;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PutBody {
    data_base64: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    has_pdf: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<u64>,
}

/// `library_dir` is the directory the library snapshot lives in; PDFs go in `pdfs/` below it.
pub fn router(library: LibraryStore, library_dir: PathBuf) -> Router {
    let state = UploadState {
        library,
        dir: Arc::new(library_dir.join("pdfs")),
        lock: Arc::new(Mutex::new(())),
    };
    Router::new()
        .route(
            "/api/library/papers/{paper_id}/pdf",
            get(get_pdf)
                .put(put_pdf)
                .delete(delete_pdf)
                .layer(DefaultBodyLimit::max(BODY_LIMIT)),
        )
        .route("/api/library/papers/{paper_id}/pdf-status", get(status))
        .route(
            "/api/library/papers/{paper_id}/pdf-notes",
            get(get_notes).put(put_note).layer(DefaultBodyLimit::max(96 * 1024)),
        )
        .with_state(state)
}

fn valid_paper_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.'))
}
fn valid_sha(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    digest.as_ref().iter().fold(String::with_capacity(64), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}
fn unavailable() -> Response {
    error(StatusCode::SERVICE_UNAVAILABLE, "pdf_store_unavailable")
}

impl UploadState {
    /// The library's canonical id for `id` (aliases and redirects resolve), or a ready response.
    async fn canonical(&self, id: &str) -> Result<String, Response> {
        if !valid_paper_id(id) {
            return Err(error(StatusCode::BAD_REQUEST, "invalid_paper_id"));
        }
        let library = self.library.clone();
        let id = id.to_owned();
        match tokio::task::spawn_blocking(move || library.detail(&id)).await {
            Ok(Ok(detail)) => Ok(detail.paper.paper_id),
            Ok(Err(_)) => Err(error(StatusCode::NOT_FOUND, "paper_not_found")),
            Err(_) => Err(unavailable()),
        }
    }
    async fn read_index(&self) -> Result<Index, Response> {
        match tokio::fs::read(self.dir.join(INDEX_FILE)).await {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| unavailable()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Index::new()),
            Err(_) => Err(unavailable()),
        }
    }
    async fn write_index(&self, index: &Index) -> Result<(), Response> {
        let bytes = serde_json::to_vec(index).map_err(|_| unavailable())?;
        self.write_atomic(INDEX_FILE, bytes).await
    }
    async fn ensure_dir(&self) -> Result<(), Response> {
        let dir = self.dir.clone();
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt as _;
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(&*dir)
            }
            #[cfg(not(unix))]
            {
                std::fs::create_dir_all(&*dir)
            }
        })
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())
    }
    /// write + fsync + rename, owner-only permissions.
    async fn write_atomic(&self, name: &str, bytes: Vec<u8>) -> Result<(), Response> {
        let dir = self.dir.clone();
        let name = name.to_owned();
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            use std::io::Write as _;
            let tmp = dir.join(format!(".{name}.tmp"));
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
            std::fs::rename(&tmp, dir.join(&name))
        })
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())
    }
}

async fn status(State(state): State<UploadState>, Path(id): Path<String>) -> Response {
    let id = match state.canonical(&id).await {
        Ok(id) => id,
        Err(response) => return response,
    };
    match state.read_index().await {
        Ok(index) => {
            let entry = index.get(&id);
            Json(Status { has_pdf: entry.is_some(), size: entry.map(|e| e.size) }).into_response()
        }
        Err(response) => response,
    }
}

async fn put_pdf(
    State(state): State<UploadState>,
    Path(id): Path<String>,
    Json(body): Json<PutBody>,
) -> Response {
    let id = match state.canonical(&id).await {
        Ok(id) => id,
        Err(response) => return response,
    };
    // Reject by encoded length first so an oversized body is never decoded.
    if body.data_base64.len() > MAX_UPLOAD / 3 * 4 + 8 {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "pdf_too_large");
    }
    let Ok(bytes) = STANDARD.decode(body.data_base64.as_bytes()) else {
        return error(StatusCode::BAD_REQUEST, "invalid_base64");
    };
    drop(body);
    if bytes.len() > MAX_UPLOAD {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "pdf_too_large");
    }
    if !bytes.starts_with(b"%PDF-") {
        return error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "not_a_pdf");
    }
    let sha = sha256_hex(&bytes);
    let size = bytes.len() as u64;
    let _guard = state.lock.lock().await;
    if let Err(response) = state.ensure_dir().await {
        return response;
    }
    let mut index = match state.read_index().await {
        Ok(index) => index,
        Err(response) => return response,
    };
    let mut others: BTreeMap<&str, u64> = BTreeMap::new();
    for (paper, entry) in &index {
        if paper != &id {
            others.insert(entry.sha256.as_str(), entry.size);
        }
    }
    if !others.contains_key(sha.as_str())
        && (others.len() >= MAX_FILES || others.values().sum::<u64>() + size > MAX_TOTAL)
    {
        return error(StatusCode::INSUFFICIENT_STORAGE, "pdf_quota_exceeded");
    }
    let file = format!("{sha}.pdf");
    if tokio::fs::metadata(state.dir.join(&file)).await.is_err()
        && let Err(response) = state.write_atomic(&file, bytes).await
    {
        return response;
    }
    index.insert(id.clone(), Entry { sha256: sha, size });
    if let Err(response) = state.write_index(&index).await {
        return response;
    }
    Json(Status { has_pdf: true, size: Some(size) }).into_response()
}

async fn get_pdf(
    State(state): State<UploadState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if headers.get_all(header::RANGE).iter().count() > 1 {
        return range_error(None);
    }
    let range = match headers.get(header::RANGE).map(|v| v.to_str()) {
        Some(Ok(value)) => Some(value),
        Some(Err(_)) => return range_error(None),
        None => None,
    };
    let id = match state.canonical(&id).await {
        Ok(id) => id,
        Err(response) => return response,
    };
    let entry = match state.read_index().await {
        Ok(index) => index.get(&id).cloned(),
        Err(response) => return response,
    };
    let Some(entry) = entry.filter(|entry| valid_sha(&entry.sha256)) else {
        return error(StatusCode::NOT_FOUND, "pdf_unavailable");
    };
    match tokio::fs::read(state.dir.join(format!("{}.pdf", entry.sha256))).await {
        Ok(bytes) if bytes.starts_with(b"%PDF-") => pdf_response(Bytes::from(bytes), range),
        Ok(_) => error(StatusCode::NOT_FOUND, "pdf_unavailable"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            error(StatusCode::NOT_FOUND, "pdf_unavailable")
        }
        Err(_) => unavailable(),
    }
}

async fn delete_pdf(State(state): State<UploadState>, Path(id): Path<String>) -> Response {
    let id = match state.canonical(&id).await {
        Ok(id) => id,
        Err(response) => return response,
    };
    let _guard = state.lock.lock().await;
    let mut index = match state.read_index().await {
        Ok(index) => index,
        Err(response) => return response,
    };
    let Some(entry) = index.remove(&id) else {
        return error(StatusCode::NOT_FOUND, "pdf_unavailable");
    };
    if let Err(response) = state.write_index(&index).await {
        return response;
    }
    // Shared content (the same file attached to two papers) stays until its last link goes.
    if valid_sha(&entry.sha256) && !index.values().any(|other| other.sha256 == entry.sha256) {
        let _ = tokio::fs::remove_file(state.dir.join(format!("{}.pdf", entry.sha256))).await;
    }
    Json(Status { has_pdf: false, size: None }).into_response()
}


/// Annotations on an uploaded PDF. Deliberately NOT the library's reader-notes store: that store is
/// replicated to peers (and rejects non-arXiv keys), while these quote paywalled text and stay local.
#[derive(Default, Serialize, Deserialize)]
struct NoteFile {
    counter: u64,
    notes: BTreeMap<String, Memo>,
}
const MAX_NOTES: usize = 10_000;

/// Same revision rules as the library's own notes: create at revision 0, change or revive a note only
/// from its current revision with unchanged identity fields, otherwise a conflict.
fn apply_note(file: &mut NoteFile, memo: Memo) -> Result<Memo, &'static str> {
    match file.notes.get(&memo.id) {
        Some(old)
            if old.revision == memo.revision
                && old.kind == memo.kind
                && old.fingerprint == memo.fingerprint
                && old.page == memo.page
                && old.x == memo.x
                && old.y == memo.y => {}
        None if memo.revision == 0 && !memo.deleted && file.notes.len() < MAX_NOTES => {}
        _ => return Err("request_conflict"),
    }
    file.counter = file.counter.checked_add(1).ok_or("library_unavailable")?;
    let saved = Memo { revision: file.counter, ..memo };
    file.notes.insert(saved.id.clone(), saved.clone());
    Ok(saved)
}

impl UploadState {
    fn notes_name(canonical: &str) -> String {
        format!("notes-{}.json", sha256_hex(canonical.as_bytes()))
    }
    async fn read_notes(&self, canonical: &str) -> Result<NoteFile, Response> {
        match tokio::fs::read(self.dir.join(Self::notes_name(canonical))).await {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| unavailable()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(NoteFile::default()),
            Err(_) => Err(unavailable()),
        }
    }
}

async fn get_notes(State(state): State<UploadState>, Path(id): Path<String>) -> Response {
    let canonical = match state.canonical(&id).await {
        Ok(id) => id,
        Err(response) => return response,
    };
    let file = match state.read_notes(&canonical).await {
        Ok(file) => file,
        Err(response) => return response,
    };
    // Notes are addressed by the id the reader opened the paper with.
    let document = format!("upload:{id}");
    let views: Vec<View> = file
        .notes
        .values()
        .filter(|memo| !memo.deleted)
        .map(|memo| View { memo: Memo { arxiv_id: document.clone(), ..memo.clone() }, editable: true })
        .collect();
    Json(views).into_response()
}

async fn put_note(
    State(state): State<UploadState>,
    Path(id): Path<String>,
    Json(memo): Json<Memo>,
) -> Response {
    let document = format!("upload:{id}");
    if !memo.valid_for_document(&document) {
        return error(StatusCode::BAD_REQUEST, "invalid_reader_note");
    }
    let canonical = match state.canonical(&id).await {
        Ok(id) => id,
        Err(response) => return response,
    };
    let _guard = state.lock.lock().await;
    if let Err(response) = state.ensure_dir().await {
        return response;
    }
    let mut file = match state.read_notes(&canonical).await {
        Ok(file) => file,
        Err(response) => return response,
    };
    let saved = match apply_note(&mut file, memo) {
        Ok(saved) => saved,
        Err("request_conflict") => return error(StatusCode::CONFLICT, "request_conflict"),
        Err(_) => return unavailable(),
    };
    let Ok(bytes) = serde_json::to_vec(&file) else {
        return unavailable();
    };
    if let Err(response) = state.write_atomic(&UploadState::notes_name(&canonical), bytes).await {
        return response;
    }
    Json(saved).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_hashes_are_never_paths() {
        assert!(valid_paper_id("paper:abc-123_x.y"));
        for id in ["", "../x", "a/b", "a\\b", "a b", "a?b", &"x".repeat(201)] {
            assert!(!valid_paper_id(id), "{id}");
        }
        assert!(valid_sha(&sha256_hex(b"x")));
        assert!(!valid_sha("../../etc/passwd"));
        assert!(!valid_sha(&"A".repeat(64)));
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn body_limit_fits_the_largest_encoded_upload() {
        let encoded = MAX_UPLOAD.div_ceil(3) * 4;
        assert!(BODY_LIMIT > encoded);
        assert!(MAX_UPLOAD / 3 * 4 + 8 >= encoded - 4);
    }

    fn memo(id: &str, revision: u64) -> Memo {
        Memo {
            id: id.into(),
            arxiv_id: "upload:paper_x".into(),
            fingerprint: "abcdef0123".into(),
            page: 1,
            x: 10,
            y: 20,
            text: "note".into(),
            deleted: false,
            revision,
            kind: Default::default(),
            color: None,
            rects: vec![],
            points: vec![],
            width: None,
        }
    }

    #[test]
    fn upload_notes_follow_the_library_revision_rules() {
        let mut file = NoteFile::default();
        let id = "11111111-1111-4111-8111-111111111111";
        let first = apply_note(&mut file, memo(id, 0)).unwrap();
        assert_eq!(first.revision, 1);
        assert_eq!(apply_note(&mut file, memo(id, 0)), Err("request_conflict"), "stale revision");
        let edited = apply_note(&mut file, Memo { text: "changed".into(), ..memo(id, 1) }).unwrap();
        assert_eq!(edited.revision, 2);
        let moved = Memo { x: 99, ..memo(id, 2) };
        assert_eq!(apply_note(&mut file, moved), Err("request_conflict"), "identity fields are fixed");
        let tombstone = Memo { deleted: true, text: String::new(), ..memo(id, 2) };
        assert_eq!(apply_note(&mut file, tombstone).unwrap().revision, 3);
        let other = "22222222-2222-4222-8222-222222222222";
        let deleted_new = Memo { deleted: true, text: String::new(), ..memo(other, 0) };
        assert_eq!(apply_note(&mut file, deleted_new), Err("request_conflict"), "no creating tombstones");
    }

    #[test]
    fn upload_notes_are_keyed_by_the_upload_document_not_an_arxiv_id() {
        let id = "11111111-1111-4111-8111-111111111111";
        assert!(memo(id, 0).valid_for_document("upload:paper_x"));
        assert!(!memo(id, 0).valid_for_document("upload:paper_y"));
        assert!(!memo(id, 0).valid_for_document("2501.12345"));
    }
}
