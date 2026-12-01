use super::{ArchiveRequest, LibraryError, LibraryStore, references};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;

/// Returns a state-satisfied router. The caller MUST merge this inside the existing
/// authenticated owner/Origin guard, not into the public static/peer router.
/// Blocking filesystem and OS locks are always executed off the async executor.
pub fn router(store: LibraryStore) -> Router {
    Router::new()
        .route("/api/library/papers", get(list))
        .route("/api/library/papers/{paper_id}", get(detail))
        .route("/api/library/arxiv/{id}/metadata", get(arxiv_metadata))
        .route("/api/library/archive-batches", post(archive))
        .route(
            "/api/library/references/resolve",
            post(resolve_reference).layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .with_state(store)
}
impl IntoResponse for LibraryError {
    fn into_response(self) -> Response {
        let status = match self.0 {
            "paper_not_found" => StatusCode::NOT_FOUND,
            "request_conflict" | "event_conflict" => StatusCode::CONFLICT,
            "library_unavailable"
            | "library_corrupt"
            | "unsupported_library_schema"
            | "unsupported_library_platform" => StatusCode::SERVICE_UNAVAILABLE,
            _ => StatusCode::BAD_REQUEST,
        };
        (status, Json(serde_json::json!({"error": self.0}))).into_response()
    }
}
#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    q: String,
    state: Option<String>,
    limit: Option<usize>,
    cursor: Option<String>,
}
async fn list(
    State(store): State<LibraryStore>,
    query: std::result::Result<Query<ListQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Response, LibraryError> {
    let Query(query) = query.map_err(|_| LibraryError("invalid_query"))?;
    let saved = match query.state.as_deref() {
        None | Some("discovered") => false,
        Some("saved") => true,
        _ => return Err(LibraryError("invalid_state")),
    };
    let page = tokio::task::spawn_blocking(move || {
        store.list(
            &query.q,
            saved,
            query.limit.unwrap_or(25),
            query.cursor.as_deref().filter(|s| !s.is_empty()),
        )
    })
    .await
    .map_err(|_| LibraryError("library_unavailable"))??;
    Ok(Json(page).into_response())
}
async fn detail(
    State(store): State<LibraryStore>,
    Path(id): Path<String>,
) -> Result<Response, LibraryError> {
    let mut detail = tokio::task::spawn_blocking(move || store.detail(&id))
        .await
        .map_err(|_| LibraryError("library_unavailable"))??;
    if detail.paper.authors.is_empty()
        && let Some(arxiv_id) = &detail.paper.arxiv_id
        && let Some(authors) = super::arxiv_metadata::authors(arxiv_id).await
    {
        detail.paper.authors = authors;
    }
    Ok(Json(detail).into_response())
}
async fn arxiv_metadata(Path(id): Path<String>) -> Result<Response, LibraryError> {
    super::normalize_arxiv_id(&id)?;
    let metadata = super::arxiv_metadata::metadata(&id)
        .await
        .ok_or(LibraryError("library_unavailable"))?;
    Ok(Json(metadata).into_response())
}

async fn resolve_reference(
    State(store): State<LibraryStore>,
    body: std::result::Result<
        Json<references::ReferenceOccurrence>,
        axum::extract::rejection::JsonRejection,
    >,
) -> Result<Response, LibraryError> {
    let Json(occurrence) = body.map_err(|_| LibraryError("invalid_reference_request"))?;
    // The source fields are hints only. This endpoint never dereferences the source
    // paper or records a relationship, so only the owner-authorized library is read.
    let resolution =
        tokio::task::spawn_blocking(move || references::resolve_reference(&store, &occurrence))
            .await
            .map_err(|_| LibraryError("library_unavailable"))?;
    Ok(Json(resolution).into_response())
}

async fn archive(
    State(store): State<LibraryStore>,
    body: std::result::Result<Json<ArchiveRequest>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, LibraryError> {
    let Json(request) = body.map_err(|_| LibraryError("invalid_archive_request"))?;
    let response = tokio::task::spawn_blocking(move || store.archive_batch(request))
        .await
        .map_err(|_| LibraryError("library_unavailable"))??;
    Ok(Json(response).into_response())
}
