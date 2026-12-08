//! Research projects, phase 1: a project is a named container of evidence (a paper, optionally a
//! page and a quote) the owner chose to keep. See `plan/research-base/PROJECTS.md`.
//!
//! Local only: one JSON file per project under `<state>/projects/`. Nothing here enters the
//! library snapshot or the peer-sync wire. Merge `router` inside the trusted owner/Origin guard.
use crate::library::{LibraryStore, exact_arxiv_id, normalize_doi};
use crate::library_pdf::error;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::Mutex;

const MAX_PROJECTS: usize = 200;
const MAX_EVIDENCE: usize = 2000;
const MAX_NAME: usize = 120;
const MAX_TITLE: usize = 500;
const MAX_QUOTE: usize = 4000;
const MAX_NOTE: usize = 2000;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Reader,
    Chat,
    Library,
}

/// What the owner pointed at. `library_paper_id` is resolved here, never trusted from the browser.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PaperRef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library_paper_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arxiv_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload_paper_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doi: Option<String>,
    pub title: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub id: String,
    pub paper: PaperRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub origin: Origin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    pub added_at_unix_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
    #[serde(default)]
    pub evidence: Vec<Evidence>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PaperInput {
    arxiv_id: Option<String>,
    upload_paper_id: Option<String>,
    doi: Option<String>,
    title: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EvidenceInput {
    paper: PaperInput,
    page: Option<u32>,
    quote: Option<String>,
    pdf_fingerprint: Option<String>,
    pdf_sha256: Option<String>,
    note: Option<String>,
    origin: Origin,
    chat_id: Option<String>,
    message_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameInput {
    name: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteInput {
    note: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    id: String,
    name: String,
    evidence_count: usize,
    updated_at_unix_ms: u64,
}

#[derive(Clone)]
struct State_ {
    library: LibraryStore,
    dir: Arc<PathBuf>,
    // Serializes every read-modify-write, including the quota checks.
    lock: Arc<Mutex<()>>,
}

pub fn router(library: LibraryStore, dir: PathBuf) -> Router {
    let state = State_ { library, dir: Arc::new(dir), lock: Arc::new(Mutex::new(())) };
    Router::new()
        .route(
            "/api/projects",
            get(list_projects).post(create_project).layer(DefaultBodyLimit::max(2 * 1024)),
        )
        .route(
            "/api/projects/{id}",
            get(get_project)
                .put(rename_project)
                .delete(delete_project)
                .layer(DefaultBodyLimit::max(2 * 1024)),
        )
        .route(
            "/api/projects/{id}/evidence",
            axum::routing::post(add_evidence).layer(DefaultBodyLimit::max(32 * 1024)),
        )
        .route(
            "/api/projects/{id}/evidence/{evidence_id}",
            axum::routing::put(set_note)
                .delete(delete_evidence)
                .layer(DefaultBodyLimit::max(8 * 1024)),
        )
        .with_state(state)
}

// ---- pure rules (unit-tested) -------------------------------------------------------------

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
fn safe_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 200
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.'))
}
fn hex_between(value: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_hexdigit())
}
fn clean(value: &str, max: usize) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty() && trimmed.chars().count() <= max).then(|| trimmed.to_owned())
}
fn clean_name(name: &str) -> Result<String, &'static str> {
    clean(name, MAX_NAME).ok_or("invalid_name")
}

/// Validates browser input and returns the stored shape (library id still unresolved).
fn evidence_from(input: EvidenceInput, id: String, now: u64) -> Result<Evidence, &'static str> {
    let title = clean(&input.paper.title, MAX_TITLE).ok_or("invalid_paper")?;
    let arxiv_id = match input.paper.arxiv_id {
        Some(id) if exact_arxiv_id(&id) => Some(id),
        Some(_) => return Err("invalid_paper"),
        None => None,
    };
    let upload_paper_id = match input.paper.upload_paper_id {
        Some(id) if safe_token(&id) => Some(id),
        Some(_) => return Err("invalid_paper"),
        None => None,
    };
    let doi = match input.paper.doi {
        Some(doi) => Some(normalize_doi(&doi).map_err(|_| "invalid_paper")?),
        None => None,
    };
    if arxiv_id.is_none() && upload_paper_id.is_none() && doi.is_none() {
        return Err("invalid_paper");
    }
    if input.page.is_some_and(|page| !(1..=100_000).contains(&page)) {
        return Err("invalid_page");
    }
    let quote = match input.quote {
        Some(quote) => Some(clean(&quote, MAX_QUOTE).ok_or("invalid_quote")?),
        None => None,
    };
    let note = match input.note {
        Some(note) if note.trim().is_empty() => None,
        Some(note) => Some(clean(&note, MAX_NOTE).ok_or("invalid_note")?),
        None => None,
    };
    if input.pdf_fingerprint.as_deref().is_some_and(|v| !hex_between(v, 8, 128))
        || input.pdf_sha256.as_deref().is_some_and(|v| !hex_between(v, 64, 64))
        || input.chat_id.as_deref().is_some_and(|v| !safe_token(v))
        || input.message_id.as_deref().is_some_and(|v| !safe_token(v))
    {
        return Err("invalid_anchor");
    }
    Ok(Evidence {
        id,
        paper: PaperRef { library_paper_id: None, arxiv_id, upload_paper_id, doi, title },
        page: input.page,
        quote,
        pdf_fingerprint: input.pdf_fingerprint.map(|v| v.to_lowercase()),
        pdf_sha256: input.pdf_sha256.map(|v| v.to_lowercase()),
        note,
        origin: input.origin,
        chat_id: input.chat_id,
        message_id: input.message_id,
        added_at_unix_ms: now,
    })
}

/// Same paper, same page, same quote is the same evidence.
fn same_evidence(a: &Evidence, b: &Evidence) -> bool {
    let paper = |e: &Evidence| {
        e.paper
            .arxiv_id
            .as_deref()
            .map(|id| format!("arxiv:{}", id.split('v').next().unwrap_or(id)))
            .or_else(|| e.paper.upload_paper_id.as_ref().map(|id| format!("upload:{id}")))
            .or_else(|| e.paper.doi.as_ref().map(|doi| format!("doi:{doi}")))
    };
    let normal = |q: &Option<String>| q.as_deref().map(|q| q.split_whitespace().collect::<Vec<_>>().join(" "));
    paper(a) == paper(b) && a.page == b.page && normal(&a.quote) == normal(&b.quote)
}

/// Adds evidence unless it already exists. Returns the stored record and whether it was new.
fn add_to(project: &mut Project, evidence: Evidence) -> Result<(Evidence, bool), &'static str> {
    if let Some(existing) = project.evidence.iter().find(|e| same_evidence(e, &evidence)) {
        return Ok((existing.clone(), false));
    }
    if project.evidence.len() >= MAX_EVIDENCE {
        return Err("evidence_limit");
    }
    project.updated_at_unix_ms = evidence.added_at_unix_ms;
    project.evidence.push(evidence.clone());
    Ok((evidence, true))
}

// ---- storage ------------------------------------------------------------------------------

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
fn new_id() -> Option<String> {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0u8; 16];
    SystemRandom::new().fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
fn unavailable() -> Response {
    error(StatusCode::SERVICE_UNAVAILABLE, "projects_unavailable")
}

impl State_ {
    fn file(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }
    async fn ensure_dir(&self) -> Result<(), Response> {
        let dir = self.dir.clone();
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt as _;
                std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&*dir)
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
    async fn read(&self, id: &str) -> Result<Project, Response> {
        if !valid_id(id) {
            return Err(error(StatusCode::BAD_REQUEST, "invalid_project_id"));
        }
        match tokio::fs::read(self.file(id)).await {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| unavailable()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err(error(StatusCode::NOT_FOUND, "project_not_found"))
            }
            Err(_) => Err(unavailable()),
        }
    }
    /// write + fsync + rename, owner-only permissions.
    async fn write(&self, project: &Project) -> Result<(), Response> {
        let bytes = serde_json::to_vec(project).map_err(|_| unavailable())?;
        let (dir, name) = (self.dir.clone(), format!("{}.json", project.id));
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
    async fn all(&self) -> Result<Vec<Project>, Response> {
        let mut entries = match tokio::fs::read_dir(&*self.dir).await {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(_) => return Err(unavailable()),
        };
        let mut projects = Vec::new();
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".json").filter(|id| valid_id(id)) else { continue };
            if let Ok(bytes) = tokio::fs::read(entry.path()).await
                && let Ok(project) = serde_json::from_slice::<Project>(&bytes)
                && project.id == id
            {
                projects.push(project);
            }
        }
        Ok(projects)
    }
    /// The library's own id for this paper if it is already saved there; never creates a record.
    async fn library_id(&self, paper: &PaperRef) -> Option<String> {
        let library = self.library.clone();
        let (arxiv, doi, upload) = (paper.arxiv_id.clone(), paper.doi.clone(), paper.upload_paper_id.clone());
        tokio::task::spawn_blocking(move || {
            if let Some(id) = upload {
                return library.detail(&id).ok().map(|d| d.paper.paper_id);
            }
            let (query, by_arxiv) = arxiv.as_ref().map(|a| (a.clone(), true)).or_else(|| doi.clone().map(|d| (d, false)))?;
            library
                .list(&query, false, 20, None)
                .ok()?
                .papers
                .into_iter()
                .find(|p| {
                    if by_arxiv {
                        p.arxiv_id.as_deref().map(|a| a.split('v').next().unwrap_or(a))
                            == Some(query.split('v').next().unwrap_or(&query))
                    } else {
                        p.doi.as_deref() == Some(query.as_str())
                    }
                })
                .map(|p| p.paper_id)
        })
        .await
        .ok()
        .flatten()
    }
}

// ---- handlers -----------------------------------------------------------------------------

async fn list_projects(State(state): State<State_>) -> Response {
    let mut projects = match state.all().await {
        Ok(projects) => projects,
        Err(response) => return response,
    };
    projects.sort_by(|a, b| b.updated_at_unix_ms.cmp(&a.updated_at_unix_ms).then_with(|| a.id.cmp(&b.id)));
    let summaries: Vec<Summary> = projects
        .into_iter()
        .map(|p| Summary { id: p.id, name: p.name, evidence_count: p.evidence.len(), updated_at_unix_ms: p.updated_at_unix_ms })
        .collect();
    Json(summaries).into_response()
}

async fn create_project(State(state): State<State_>, Json(input): Json<NameInput>) -> Response {
    let Ok(name) = clean_name(&input.name) else {
        return error(StatusCode::BAD_REQUEST, "invalid_name");
    };
    let _guard = state.lock.lock().await;
    if let Err(response) = state.ensure_dir().await {
        return response;
    }
    match state.all().await {
        Ok(all) if all.len() >= MAX_PROJECTS => return error(StatusCode::CONFLICT, "project_limit"),
        Ok(_) => {}
        Err(response) => return response,
    }
    let Some(id) = new_id() else { return unavailable() };
    let now = now_ms();
    let project = Project { id, name, created_at_unix_ms: now, updated_at_unix_ms: now, evidence: Vec::new() };
    if let Err(response) = state.write(&project).await {
        return response;
    }
    (StatusCode::CREATED, Json(project)).into_response()
}

async fn get_project(State(state): State<State_>, Path(id): Path<String>) -> Response {
    match state.read(&id).await {
        Ok(project) => Json(project).into_response(),
        Err(response) => response,
    }
}

async fn rename_project(State(state): State<State_>, Path(id): Path<String>, Json(input): Json<NameInput>) -> Response {
    let Ok(name) = clean_name(&input.name) else {
        return error(StatusCode::BAD_REQUEST, "invalid_name");
    };
    let _guard = state.lock.lock().await;
    let mut project = match state.read(&id).await {
        Ok(project) => project,
        Err(response) => return response,
    };
    project.name = name;
    project.updated_at_unix_ms = now_ms();
    match state.write(&project).await {
        Ok(()) => Json(project).into_response(),
        Err(response) => response,
    }
}

async fn delete_project(State(state): State<State_>, Path(id): Path<String>) -> Response {
    if !valid_id(&id) {
        return error(StatusCode::BAD_REQUEST, "invalid_project_id");
    }
    let _guard = state.lock.lock().await;
    match tokio::fs::remove_file(state.file(&id)).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => error(StatusCode::NOT_FOUND, "project_not_found"),
        Err(_) => unavailable(),
    }
}

async fn add_evidence(State(state): State<State_>, Path(id): Path<String>, Json(input): Json<EvidenceInput>) -> Response {
    let Some(evidence_id) = new_id() else { return unavailable() };
    let mut evidence = match evidence_from(input, evidence_id, now_ms()) {
        Ok(evidence) => evidence,
        Err(code) => return error(StatusCode::BAD_REQUEST, code),
    };
    evidence.paper.library_paper_id = state.library_id(&evidence.paper).await;
    let _guard = state.lock.lock().await;
    let mut project = match state.read(&id).await {
        Ok(project) => project,
        Err(response) => return response,
    };
    let (stored, created) = match add_to(&mut project, evidence) {
        Ok(result) => result,
        Err(code) => return error(StatusCode::CONFLICT, code),
    };
    if created && let Err(response) = state.write(&project).await {
        return response;
    }
    (if created { StatusCode::CREATED } else { StatusCode::OK }, Json(stored)).into_response()
}

async fn set_note(
    State(state): State<State_>,
    Path((id, evidence_id)): Path<(String, String)>,
    Json(input): Json<NoteInput>,
) -> Response {
    let note = match input.note.as_deref() {
        None => None,
        Some(note) if note.trim().is_empty() => None,
        Some(note) => match clean(note, MAX_NOTE) {
            Some(note) => Some(note),
            None => return error(StatusCode::BAD_REQUEST, "invalid_note"),
        },
    };
    let _guard = state.lock.lock().await;
    let mut project = match state.read(&id).await {
        Ok(project) => project,
        Err(response) => return response,
    };
    let Some(evidence) = project.evidence.iter_mut().find(|e| e.id == evidence_id) else {
        return error(StatusCode::NOT_FOUND, "evidence_not_found");
    };
    evidence.note = note;
    let stored = evidence.clone();
    project.updated_at_unix_ms = now_ms();
    match state.write(&project).await {
        Ok(()) => Json(stored).into_response(),
        Err(response) => response,
    }
}

async fn delete_evidence(State(state): State<State_>, Path((id, evidence_id)): Path<(String, String)>) -> Response {
    let _guard = state.lock.lock().await;
    let mut project = match state.read(&id).await {
        Ok(project) => project,
        Err(response) => return response,
    };
    let before = project.evidence.len();
    project.evidence.retain(|e| e.id != evidence_id);
    if project.evidence.len() == before {
        return error(StatusCode::NOT_FOUND, "evidence_not_found");
    }
    project.updated_at_unix_ms = now_ms();
    match state.write(&project).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(response) => response,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(arxiv: Option<&str>, page: Option<u32>, quote: Option<&str>) -> EvidenceInput {
        EvidenceInput {
            paper: PaperInput { arxiv_id: arxiv.map(Into::into), upload_paper_id: None, doi: None, title: "A paper".into() },
            page,
            quote: quote.map(Into::into),
            pdf_fingerprint: Some("abcdef0123".into()),
            pdf_sha256: None,
            note: None,
            origin: Origin::Reader,
            chat_id: None,
            message_id: None,
        }
    }
    fn project() -> Project {
        Project { id: "0".repeat(32), name: "p".into(), created_at_unix_ms: 1, updated_at_unix_ms: 1, evidence: vec![] }
    }

    #[test]
    fn input_is_validated_and_normalized() {
        let ok = evidence_from(input(Some("2501.12345"), Some(3), Some("  a quote  ")), "i".into(), 5).unwrap();
        assert_eq!(ok.quote.as_deref(), Some("a quote"));
        assert_eq!(ok.paper.library_paper_id, None, "the browser never supplies the library id");
        for bad in [
            input(None, Some(3), None),
            input(Some("not-an-id"), None, None),
            input(Some("2501.12345"), Some(0), None),
            input(Some("2501.12345"), Some(100_001), None),
            input(Some("2501.12345"), None, Some("   ")),
            input(Some("2501.12345"), None, Some(&"x".repeat(MAX_QUOTE + 1))),
        ] {
            assert!(evidence_from(bad, "i".into(), 5).is_err());
        }
        let mut anchored = input(Some("2501.12345"), None, None);
        anchored.pdf_fingerprint = Some("../etc".into());
        assert_eq!(evidence_from(anchored, "i".into(), 5).err(), Some("invalid_anchor"));
        let mut doi = input(None, None, None);
        doi.paper.doi = Some("https://doi.org/10.1080/01691864.2015.1095653".into());
        assert_eq!(evidence_from(doi, "i".into(), 5).unwrap().paper.doi.as_deref(), Some("10.1080/01691864.2015.1095653"));
    }

    #[test]
    fn the_same_paper_page_and_quote_is_stored_once() {
        let mut project = project();
        let first = evidence_from(input(Some("2501.12345"), Some(3), Some("the   quote")), "a".into(), 10).unwrap();
        let (_, created) = add_to(&mut project, first).unwrap();
        assert!(created);
        let again = evidence_from(input(Some("2501.12345v2"), Some(3), Some("the quote")), "b".into(), 20).unwrap();
        let (existing, created) = add_to(&mut project, again).unwrap();
        assert!(!created, "a new version and different spacing are the same evidence");
        assert_eq!(existing.id, "a");
        let other_page = evidence_from(input(Some("2501.12345"), Some(4), Some("the quote")), "c".into(), 30).unwrap();
        assert!(add_to(&mut project, other_page).unwrap().1);
        assert_eq!(project.evidence.len(), 2);
        assert_eq!(project.updated_at_unix_ms, 30);
    }

    #[test]
    fn evidence_is_capped() {
        let mut project = project();
        for n in 0..MAX_EVIDENCE {
            let e = evidence_from(input(Some("2501.12345"), Some(1), Some(&format!("quote {n}"))), n.to_string(), 1).unwrap();
            add_to(&mut project, e).unwrap();
        }
        let extra = evidence_from(input(Some("2501.12345"), Some(1), Some("one more")), "z".into(), 1).unwrap();
        assert_eq!(add_to(&mut project, extra).err(), Some("evidence_limit"));
    }

    #[test]
    fn ids_and_names_are_bounded() {
        assert!(valid_id(&"a".repeat(32)));
        for id in ["", "../x", &"A".repeat(32), &"a".repeat(31)] {
            assert!(!valid_id(id), "{id}");
        }
        assert_eq!(clean_name("  Tactile survey  "), Ok("Tactile survey".to_owned()));
        assert!(clean_name("   ").is_err());
        assert!(clean_name(&"x".repeat(MAX_NAME + 1)).is_err());
    }
}
