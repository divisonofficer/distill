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
        .route(
            "/api/library/arxiv/{id}/notes",
            get(list_notes)
                .put(save_note)
                .layer(DefaultBodyLimit::max(96 * 1024)),
        )
        .route(
            "/api/library/note-sharing",
            get(note_sharing)
                .put(set_note_sharing)
                .layer(DefaultBodyLimit::max(1024)),
        )
        .route("/api/library/papers/{paper_id}", get(detail))
        .route("/api/library/arxiv/{id}/metadata", get(arxiv_metadata))
        .route("/api/library/doi/metadata", get(doi_metadata))
        .route("/api/library/arxiv/{id}/publication", get(publication))
        .route("/api/library/arxiv-batch", get(arxiv_batch))
        .route(
            "/api/library/references/save",
            post(save_reference).layer(DefaultBodyLimit::max(2048)),
        )
        .route(
            "/api/library/references/identify",
            post(identify_reference).layer(DefaultBodyLimit::max(8 * 1024)),
        )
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
async fn list_notes(
    State(store): State<LibraryStore>,
    Path(id): Path<String>,
) -> Result<Json<Vec<super::store::notes::View>>, LibraryError> {
    Ok(Json(
        tokio::task::spawn_blocking(move || store.reader_notes(&id))
            .await
            .map_err(|_| LibraryError("library_unavailable"))??,
    ))
}
async fn save_note(
    State(store): State<LibraryStore>,
    Path(id): Path<String>,
    Json(memo): Json<super::store::notes::Memo>,
) -> Result<Json<super::store::notes::Memo>, LibraryError> {
    if id != memo.arxiv_id {
        return Err(LibraryError("invalid_reader_note"));
    }
    Ok(Json(
        tokio::task::spawn_blocking(move || store.save_reader_note(memo))
            .await
            .map_err(|_| LibraryError("library_unavailable"))??,
    ))
}
#[derive(serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteSharing {
    enabled: bool,
}
async fn note_sharing(
    State(store): State<LibraryStore>,
) -> Result<Json<NoteSharing>, LibraryError> {
    let enabled = tokio::task::spawn_blocking(move || store.reader_note_sharing())
        .await
        .map_err(|_| LibraryError("library_unavailable"))??;
    Ok(Json(NoteSharing { enabled }))
}
async fn set_note_sharing(
    State(store): State<LibraryStore>,
    Json(settings): Json<NoteSharing>,
) -> Result<StatusCode, LibraryError> {
    tokio::task::spawn_blocking(move || store.set_reader_note_sharing(settings.enabled))
        .await
        .map_err(|_| LibraryError("library_unavailable"))??;
    Ok(StatusCode::NO_CONTENT)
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
#[derive(Deserialize)]
struct DoiQuery {
    doi: String,
}

async fn doi_metadata(Query(query): Query<DoiQuery>) -> Result<Response, LibraryError> {
    let doi = super::normalize_doi(&query.doi)?;
    let metadata = super::crossref::lookup(&doi)
        .await
        .ok_or(LibraryError("library_unavailable"))?;
    let arxiv_id = super::openalex::arxiv_copy(&metadata.title, &metadata.authors).await;
    let mut value =
        serde_json::to_value(&metadata).map_err(|_| LibraryError("library_unavailable"))?;
    value["arxivId"] = serde_json::json!(arxiv_id);
    Ok(Json(value).into_response())
}

async fn arxiv_metadata(Path(id): Path<String>) -> Result<Response, LibraryError> {
    super::normalize_arxiv_id(&id)?;
    let metadata = super::arxiv_metadata::metadata(&id)
        .await
        .ok_or(LibraryError("library_unavailable"))?;
    Ok(Json(metadata).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SaveReference {
    doi: Option<String>,
    arxiv_id: Option<String>,
}
/// Explicit owner action from a reference card. Metadata is fetched again server-side from
/// arXiv or Crossref; titles/authors from the browser are never trusted.
async fn save_reference(
    State(store): State<LibraryStore>,
    Json(request): Json<SaveReference>,
) -> Result<Response, LibraryError> {
    let paper = if let Some(id) = request.arxiv_id.as_deref() {
        let id = super::normalize_arxiv_id(id)?;
        let meta = super::arxiv_metadata::metadata(&id)
            .await
            .ok_or(LibraryError("library_unavailable"))?;
        super::ToolPaper {
            title: meta.title().to_owned(),
            authors: meta.authors().to_vec(),
            arxiv_id: Some(id.clone()),
            doi: meta.doi().map(str::to_owned).or(request
                .doi
                .as_deref()
                .and_then(|d| super::normalize_doi(d).ok())),
            published_at: None,
            venue: meta.journal_ref().map(str::to_owned),
            source_url: Some(format!("https://arxiv.org/abs/{id}")),
        }
    } else {
        let doi = super::normalize_doi(
            request
                .doi
                .as_deref()
                .ok_or(LibraryError("invalid_reference"))?,
        )?;
        let meta = super::crossref::lookup(&doi)
            .await
            .ok_or(LibraryError("library_unavailable"))?;
        super::ToolPaper {
            title: meta.title.clone(),
            authors: meta.authors.clone(),
            arxiv_id: None,
            doi: Some(doi.clone()),
            published_at: meta.year.map(|y| y.to_string()),
            venue: meta.venue.clone(),
            source_url: Some(format!("https://doi.org/{doi}")),
        }
    };
    let key = paper
        .arxiv_id
        .clone()
        .map(|id| format!("arxiv:{id}"))
        .or_else(|| paper.doi.clone().map(|d| format!("doi:{d}")))
        .unwrap_or_default();
    let digest = ring::digest::digest(&ring::digest::SHA256, key.as_bytes());
    let suffix: String = digest.as_ref()[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| LibraryError("library_unavailable"))?
        .as_millis() as u64;
    let (wanted_arxiv, wanted_doi) = (paper.arxiv_id.clone(), paper.doi.clone());
    let identifier = wanted_arxiv
        .clone()
        .or_else(|| wanted_doi.clone())
        .unwrap_or_default();
    let result = tokio::task::spawn_blocking(move || {
        // Deterministic event ID: saving the same work twice is idempotent.
        let event = super::ValidatedActivity::new(
            format!("reference-save:{suffix}"),
            paper,
            super::ActivityKind::Cited,
            None,
            None,
            now,
        )?;
        let summary = match store.capture_activity(event) {
            Ok(summary) => summary,
            // Already saved earlier (different timestamp): reuse the record for that identifier.
            Err(LibraryError("event_conflict")) => store
                .list(&identifier, false, 20, None)?
                .papers
                .into_iter()
                .find(|p| {
                    p.arxiv_id.as_deref() == wanted_arxiv.as_deref()
                        && (wanted_arxiv.is_some() || p.doi.as_deref() == wanted_doi.as_deref())
                })
                .ok_or(LibraryError("request_conflict"))?,
            Err(error) => return Err(error),
        };
        store.archive_batch(ArchiveRequest {
            request_id: format!("reference-save:{suffix}"),
            paper_ids: vec![summary.paper_id.clone()],
        })?;
        Ok(summary)
    })
    .await
    .map_err(|_| LibraryError("library_unavailable"))??;
    Ok(
        Json(serde_json::json!({"paperId": result.paper_id, "arxivId": result.arxiv_id}))
            .into_response(),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdentifyRequest {
    text: String,
}
/// Only bibliography text from the open public PDF is sent; never notes or chat text.
async fn identify_reference(
    Json(request): Json<IdentifyRequest>,
) -> Result<Response, LibraryError> {
    let found = super::crossref::identify_reference(&request.text).await;
    let status = match &found {
        None => "unavailable",
        Some(list) if list.is_empty() => "none",
        Some(list) if list.len() == 1 => "matched",
        Some(_) => "multiple",
    };
    Ok(
        Json(serde_json::json!({"status": status, "candidates": found.unwrap_or_default()}))
            .into_response(),
    )
}

#[derive(Deserialize)]
struct BatchQuery {
    ids: String,
}
async fn arxiv_batch(Query(query): Query<BatchQuery>) -> Result<Response, LibraryError> {
    let mut ids = Vec::new();
    for id in query.ids.split(',').filter(|id| !id.is_empty()) {
        if ids.len() == 40 || !super::exact_arxiv_id(id) {
            return Err(LibraryError("invalid_arxiv_id"));
        }
        if !ids.iter().any(|seen| seen == id) {
            ids.push(id.to_owned());
        }
    }
    let (papers, pending) = super::arxiv_metadata::batch(ids).await;
    Ok(Json(serde_json::json!({"papers": papers, "pending": pending})).into_response())
}

/// Formal venue evidence for an arXiv preprint. Each value keeps its source;
/// a title search can suggest candidates but cannot replace an author statement.
async fn publication(Path(id): Path<String>) -> Result<Response, LibraryError> {
    super::normalize_arxiv_id(&id)?;
    let metadata = super::arxiv_metadata::metadata(&id)
        .await
        .ok_or(LibraryError("library_unavailable"))?;
    let doi_record = match metadata.doi() {
        Some(doi) => super::crossref::lookup(doi)
            .await
            .map(|record| serde_json::json!({"doi":doi,"record":record})),
        None => None,
    };
    let families: Vec<String> = metadata
        .authors()
        .iter()
        .filter_map(|name| match name.split_once(',') {
            Some((family, _)) => Some(family.trim().to_owned()),
            None => name.split_whitespace().last().map(str::to_owned),
        })
        .filter(|family| !family.is_empty())
        .collect();
    let search = super::crossref::published_versions(metadata.title(), &families).await;
    let status = match &search {
        None => "unavailable",
        Some(found) if found.is_empty() => "none",
        Some(found) if found.len() == 1 => "matched",
        Some(_) => "multiple",
    };
    let mut scholar =
        reqwest::Url::parse("https://scholar.google.com/scholar").expect("static URL");
    scholar
        .query_pairs_mut()
        .append_pair("q", &format!("\"{}\"", metadata.title()));
    Ok(Json(serde_json::json!({
        "journalRef": metadata.journal_ref(),
        "arxivDoi": doi_record,
        "search": {"status": status, "candidates": search.unwrap_or_default()},
        "scholarUrl": scholar.as_str(),
    }))
    .into_response())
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
