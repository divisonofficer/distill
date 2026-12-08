use super::sync;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const SCHEMA: u32 = 2;
pub const DETAIL_LIMIT: usize = 200;

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct LibraryError(pub &'static str);
type Result<T> = std::result::Result<T, LibraryError>;
fn io(_: impl std::fmt::Debug) -> LibraryError {
    LibraryError("library_unavailable")
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PaperSummary {
    pub paper_id: String,
    pub title: String,
    pub authors: Vec<String>,
    pub arxiv_id: Option<String>,
    pub doi: Option<String>,
    pub published_at: Option<String>,
    pub venue: Option<String>,
    pub source_url: Option<String>,
    pub saved: bool,
    pub last_activity_at_unix_ms: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    Discovered,
    BodyRead,
    Opened,
    Cited,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PaperActivity {
    pub activity_id: String,
    /// Remote chat/message IDs are scoped to this node, never blindly local links.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_node_id: Option<String>,
    pub kind: ActivityKind,
    pub chat_id: Option<String>,
    pub message_id: Option<String>,
    pub at_unix_ms: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperNote {
    pub note_id: String,
    pub text: String,
    pub at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperDetail {
    pub paper: PaperSummary,
    pub activities: Vec<PaperActivity>,
    pub notes: Vec<PaperNote>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperPage {
    pub papers: Vec<PaperSummary>,
    pub next_cursor: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveStatus {
    Saved,
    AlreadySaved,
    Failed,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveResult {
    pub paper_id: String,
    pub status: ArchiveStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveResponse {
    pub request_id: String,
    pub results: Vec<ArchiveResult>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArchiveRequest {
    pub request_id: String,
    pub paper_ids: Vec<String>,
}

/// Internal adapter input only: the adapter must authenticate/authorize the tool execution
/// and validate its structured result, never extract papers from assistant answer text.
/// Constructor enforces the local metadata boundary; this is NOT exposed as an HTTP route.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolPaper {
    pub title: String,
    pub authors: Vec<String>,
    pub arxiv_id: Option<String>,
    pub doi: Option<String>,
    pub published_at: Option<String>,
    pub venue: Option<String>,
    pub source_url: Option<String>,
}
#[derive(Clone, Debug)]
pub struct ValidatedActivity {
    event_id: String,
    paper: ToolPaper,
    activity: PaperActivity,
}
impl ValidatedActivity {
    pub fn new(
        event_id: String,
        mut paper: ToolPaper,
        kind: ActivityKind,
        chat_id: Option<String>,
        message_id: Option<String>,
        at_unix_ms: u64,
    ) -> Result<Self> {
        token(&event_id)?;
        for id in [&chat_id, &message_id].into_iter().flatten() {
            token(id)?;
        }
        paper.title = paper.title.trim().to_owned();
        if paper.title.is_empty()
            || paper.title.len() > 4096
            || paper.authors.len() > 200
            || paper.authors.iter().any(|s| s.len() > 512)
            || at_unix_ms > i64::MAX as u64
        {
            return Err(LibraryError("invalid_activity"));
        }
        paper.arxiv_id = paper
            .arxiv_id
            .as_deref()
            .map(normalize_arxiv_id)
            .transpose()?;
        paper.doi = paper.doi.as_deref().map(normalize_doi).transpose()?;
        if paper.arxiv_id.is_none() && paper.doi.is_none() {
            return Err(LibraryError("missing_identifier"));
        }
        if [&paper.published_at, &paper.venue]
            .into_iter()
            .flatten()
            .any(|s| s.len() > 512)
        {
            return Err(LibraryError("invalid_activity"));
        }
        if let Some(source) = &paper.source_url {
            let url = url::Url::parse(source).map_err(|_| LibraryError("invalid_source_url"))?;
            if source.len() > 4096
                || !matches!(url.scheme(), "https" | "http")
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err(LibraryError("invalid_source_url"));
            }
        }
        Ok(Self {
            activity: PaperActivity {
                activity_id: digest("activity", &event_id),
                origin_node_id: None,
                kind,
                chat_id,
                message_id,
                at_unix_ms,
            },
            event_id,
            paper,
        })
    }
    pub(crate) fn with_origin(mut self, origin: String) -> Self {
        self.activity.origin_node_id = Some(origin);
        self
    }
}
fn token(s: &str) -> Result<()> {
    if s.is_empty() || s.len() > 512 || s.chars().any(char::is_control) {
        Err(LibraryError("invalid_id"))
    } else {
        Ok(())
    }
}
/// A canonical arXiv identifier as stored (no `arXiv:` prefix or padding), optionally versioned.
/// Kept inside the library module so integration tests that include it compile standalone.
pub fn exact_arxiv_id(id: &str) -> bool {
    id.len() <= 32 && id.trim() == id && !id.starts_with("arXiv:") && normalize_arxiv_id(id).is_ok()
}
pub fn normalize_arxiv_id(input: &str) -> Result<String> {
    let s = input.trim().strip_prefix("arXiv:").unwrap_or(input.trim());
    let base = if let Some((base, version)) = s.rsplit_once('v') {
        if version.is_empty()
            || !version.bytes().all(|b| b.is_ascii_digit())
            || version.parse::<u32>().ok().filter(|v| *v > 0).is_none()
        {
            return Err(LibraryError("invalid_arxiv_id"));
        }
        base
    } else {
        s
    };
    let valid = base
        .split_once('.')
        .map(|(a, b)| {
            a.len() == 4
                && (b.len() == 4 || b.len() == 5)
                && a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit())
                && a[2..].parse::<u8>().is_ok_and(|m| (1..=12).contains(&m))
        })
        .unwrap_or(false);
    if !valid {
        return Err(LibraryError("invalid_arxiv_id"));
    }
    Ok(base.to_owned())
}
pub fn normalize_doi(input: &str) -> Result<String> {
    let lowered = input.trim().to_lowercase();
    let s = lowered
        .strip_prefix("https://doi.org/")
        .or_else(|| lowered.strip_prefix("http://doi.org/"))
        .or_else(|| lowered.strip_prefix("doi:"))
        .unwrap_or(&lowered)
        .trim();
    let valid = s
        .split_once('/')
        .map(|(a, b)| {
            a.strip_prefix("10.").is_some_and(|n| {
                (4..=9).contains(&n.len()) && n.bytes().all(|c| c.is_ascii_digit())
            }) && !b.is_empty()
        })
        .unwrap_or(false);
    if !valid || s.len() > 2048 || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(LibraryError("invalid_doi"));
    }
    Ok(s.to_owned())
}
fn digest(namespace: &str, s: &str) -> String {
    let bytes = ring::digest::digest(&ring::digest::SHA256, format!("{namespace}:{s}").as_bytes());
    format!(
        "{namespace}_{}",
        bytes
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct Record {
    paper: Option<PaperSummary>,
    activities: Vec<PaperActivity>,
    notes: Vec<PaperNote>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Receipt {
    selection: Vec<String>,
    response: ArchiveResponse,
}
#[derive(Clone, Serialize, Deserialize)]
struct Event {
    paper_id: String,
    metadata: ToolPaper,
    activity: PaperActivity,
}
#[derive(Clone, Serialize, Deserialize)]
struct Database {
    #[serde(default)]
    reader_notes: notes::Notes,
    schema: u32,
    papers: BTreeMap<String, Record>,
    aliases: BTreeMap<String, String>,
    redirects: BTreeMap<String, String>,
    events: BTreeMap<String, Event>,
    batches: BTreeMap<String, Receipt>,
    /// Missing in v1: no provisioning, no sharing, no assumed full-library restore.
    #[serde(default)]
    sync: Option<sync::Envelope>,
}
impl Default for Database {
    fn default() -> Self {
        Self {
            reader_notes: notes::Notes::default(),
            schema: SCHEMA,
            papers: BTreeMap::new(),
            aliases: BTreeMap::new(),
            redirects: BTreeMap::new(),
            events: BTreeMap::new(),
            batches: BTreeMap::new(),
            sync: None,
        }
    }
}

#[path = "reader_notes.rs"]
pub mod notes;

#[derive(Clone)]
pub struct LibraryStore {
    path: PathBuf,
    mutex: Arc<Mutex<()>>,
}
impl LibraryStore {
    /// Dedicated directory only; never point at existing chat or production storage.
    pub fn open(directory: impl AsRef<Path>) -> Result<Self> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(directory.as_ref()).map_err(io)?;
        let store = Self {
            path: directory.as_ref().join("library-v1.json"),
            mutex: Arc::new(Mutex::new(())),
        };
        // Atomically persist v1 -> v2, with sharing unprovisioned/disabled by default.
        store.transaction(true, |_| Ok(()))?;
        Ok(store)
    }
    fn transaction<T>(&self, write: bool, f: impl FnOnce(&mut Database) -> Result<T>) -> Result<T> {
        let _guard = self.mutex.lock().map_err(io)?;
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock = options.open(self.path.with_extension("lock")).map_err(io)?;
        let _lock = FileLock::acquire(lock)?;
        let mut db: Database = match fs::read(&self.path) {
            Ok(bytes) => {
                let value: serde_json::Value =
                    serde_json::from_slice(&bytes).map_err(|_| LibraryError("library_corrupt"))?;
                // v2 snapshots explicitly declare sync, even when null. Only v1 may
                // omit it; never interpret a truncated v2 envelope as disabled sharing.
                if value.get("schema").and_then(serde_json::Value::as_u64) == Some(2)
                    && value.get("sync").is_none()
                {
                    return Err(LibraryError("library_corrupt"));
                }
                // Keep typed deserialization from the original bytes so duplicate
                // fields are rejected rather than normalized away by Value.
                serde_json::from_slice(&bytes).map_err(|_| LibraryError("library_corrupt"))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Database::default(),
            Err(e) => return Err(io(e)),
        };
        if db.schema == 1 && db.sync.is_none() {
            db.schema = SCHEMA;
        }
        if db.schema != SCHEMA {
            return Err(LibraryError("unsupported_library_schema"));
        }
        validate_sync_snapshot(&db)?;
        let result = f(&mut db)?;
        validate_sync_snapshot(&db)?;
        if write {
            let bytes = serde_json::to_vec(&db).map_err(io)?;
            let temp = self.path.with_extension("pending");
            let mut options = OpenOptions::new();
            options.create(true).truncate(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&temp).map_err(io)?;
            file.write_all(&bytes).map_err(io)?;
            file.sync_all().map_err(io)?;
            fs::rename(&temp, &self.path).map_err(io)?;
            File::open(
                self.path
                    .parent()
                    .ok_or(LibraryError("library_unavailable"))?,
            )
            .map_err(io)?
            .sync_all()
            .map_err(io)?;
        }
        Ok(result)
    }
    pub fn capture_activity(&self, event: ValidatedActivity) -> Result<PaperSummary> {
        self.transaction(true, |db| {
            if db.sync.is_some() {
                return capture_journaled_in(db, event);
            }
            if let Some(old) = db.events.get(&event.event_id) {
                if old.metadata != event.paper || old.activity != event.activity { return Err(LibraryError("event_conflict")); }
                return paper(db, &old.paper_id).cloned().ok_or(LibraryError("library_corrupt"));
            }
            let aliases: Vec<String> = event.paper.arxiv_id.iter().map(|s| format!("arxiv:{s}")).chain(event.paper.doi.iter().map(|s| format!("doi:{s}"))).collect();
            let existing: BTreeSet<String> = aliases.iter().filter_map(|a| db.aliases.get(a).cloned()).collect();
            let id = existing.iter().next().cloned().unwrap_or_else(|| digest("paper", &aliases[0]));
            // A validated bridging result can unite previously separate DOI/arXiv records.
            for other in existing.iter().filter(|other| **other != id) {
                if let Some(mut record) = db.papers.remove(other) {
                    let target = db.papers.get_mut(&id).ok_or(LibraryError("library_corrupt"))?;
                    if let (Some(dst), Some(src)) = (&mut target.paper, record.paper.take()) { merge_summary(dst, &src); }
                    target.activities.extend(record.activities); target.notes.extend(record.notes);
                    for value in db.aliases.values_mut() { if value == other { *value = id.clone(); } }
                    for value in db.redirects.values_mut() { if value == other { *value = id.clone(); } }
                    db.redirects.insert(other.clone(), id.clone());
                }
            }
            let record = db.papers.entry(id.clone()).or_default();
            let p = record.paper.get_or_insert_with(|| PaperSummary { paper_id: id.clone(), title: event.paper.title.clone(), authors: vec![], arxiv_id: None, doi: None, published_at: None, venue: None, source_url: None, saved: false, last_activity_at_unix_ms: 0 });
            // Missing fields never erase known metadata; newer validated results replace rich fields.
            if event.activity.at_unix_ms >= p.last_activity_at_unix_ms { p.title = event.paper.title.clone(); if !event.paper.authors.is_empty() { p.authors = event.paper.authors.clone(); } }
            macro_rules! fill { ($($field:ident),*) => { $(if event.paper.$field.is_some() { p.$field = event.paper.$field.clone(); })* }; }
            fill!(arxiv_id, doi, published_at, venue, source_url);
            p.last_activity_at_unix_ms = p.last_activity_at_unix_ms.max(event.activity.at_unix_ms);
            let result = p.clone(); record.activities.push(event.activity.clone());
            for alias in aliases { db.aliases.insert(alias, id.clone()); }
            db.events.insert(event.event_id, Event { paper_id: id, metadata: event.paper, activity: event.activity });
            Ok(result)
        })
    }
    /// Owner-authenticated setup seam, NOT an endpoint. Initial policy MUST be disabled;
    /// an explicit later update enables sharing after the capture-only scope is accepted.
    /// Backfills every legacy capture and rekeys its receipt in this same transaction.
    pub fn provision_sync(&self, policy: sync::Policy, local_origin: String) -> sync::Result<()> {
        self.transaction(true, |db| {
            policy.validate().map_err(sync_library_error)?;
            token(&local_origin)?;
            if policy.sharing_enabled || !policy.origins.contains(&local_origin) {
                return Err(sync_library_error(sync::Error::Invalid));
            }
            if let Some(existing) = &db.sync {
                return if existing.local_origin == local_origin
                    && existing.state.policy.owner == policy.owner
                    && existing.state.policy.library_id == policy.library_id
                {
                    // Idempotent setup never resets epochs, policy, or origin frontiers.
                    Ok(())
                } else {
                    Err(sync_library_error(sync::Error::Conflict))
                };
            }
            let mut state = sync::State::new(policy.clone()).map_err(sync_library_error)?;
            validate_legacy_backfill(db)?;
            let legacy = std::mem::take(&mut db.events);
            for (id, old) in legacy {
                let validated = ValidatedActivity::new(
                    id.clone(),
                    old.metadata,
                    old.activity.kind.clone(),
                    old.activity.chat_id.clone(),
                    old.activity.message_id.clone(),
                    old.activity.at_unix_ms,
                )?;
                if validated.activity != old.activity {
                    return Err(LibraryError("library_corrupt"));
                }
                let mutation = capture_mutation(&validated);
                sync::append_in(
                    &mut state,
                    &mut StoreProjection { db, rebuild: false },
                    &local_origin,
                    &id,
                    mutation,
                )
                .map_err(sync_library_error)?;
            }
            // Refuses orphan records/activities instead of falsely claiming full backfill.
            rebuild_capture_projection(db)?;
            db.sync = Some(sync::Envelope {
                version: 1,
                local_origin,
                max_peer_epochs: policy.approved_peers.clone(),
                state,
            });
            Ok(())
        })
        .map_err(library_sync_error)
    }

    /// Owner-authenticated policy update, serialized against every ingest. Immutable
    /// identity and epoch high-water marks prevent silent rebinding/stale reapproval.
    pub fn update_sync_policy(&self, policy: sync::Policy) -> sync::Result<()> {
        self.transaction(true, |db| {
            policy.validate().map_err(sync_library_error)?;
            let envelope = db
                .sync
                .as_mut()
                .ok_or_else(|| sync_library_error(sync::Error::Unprovisioned))?;
            let old = &envelope.state.policy;
            if old.owner != policy.owner
                || old.library_id != policy.library_id
                || !policy.origins.contains(&envelope.local_origin)
            {
                return Err(sync_library_error(sync::Error::Conflict));
            }
            for (peer, epoch) in &policy.approved_peers {
                let maximum = envelope.max_peer_epochs.get(peer).copied().unwrap_or(0);
                if *epoch < maximum
                    || (*epoch == maximum && old.approved_peers.get(peer) != Some(epoch))
                {
                    return Err(sync_library_error(sync::Error::Conflict));
                }
                envelope.max_peer_epochs.insert(peer.clone(), *epoch);
            }
            envelope.state.policy = policy;
            Ok(())
        })
        .map_err(library_sync_error)
    }

    /// Trusted local status, not proof that every remote origin has finished restore.
    pub fn sync_status(&self) -> sync::Result<Option<sync::Status>> {
        self.transaction(false, |db| {
            Ok(db.sync.as_ref().map(|envelope| sync::Status {
                policy: envelope.state.policy.clone(),
                local_origin: envelope.local_origin.clone(),
                frontiers: envelope.state.frontiers(),
                capture_only: true,
            }))
        })
        .map_err(library_sync_error)
    }

    pub fn list(
        &self,
        query: &str,
        saved_only: bool,
        limit: usize,
        cursor: Option<&str>,
    ) -> Result<PaperPage> {
        if !(1..=50).contains(&limit) || query.len() > 4096 {
            return Err(LibraryError("invalid_query"));
        }
        self.transaction(false, |db| {
            let query = query.trim().to_lowercase();
            let mut papers: Vec<_> = db
                .papers
                .values()
                .filter_map(|r| r.paper.clone())
                .filter(|p| {
                    (!saved_only || p.saved)
                        && (query.is_empty()
                            || format!(
                                "{} {} {} {}",
                                p.title,
                                p.authors.join(" "),
                                p.arxiv_id.as_deref().unwrap_or(""),
                                p.doi.as_deref().unwrap_or("")
                            )
                            .to_lowercase()
                            .contains(&query))
                })
                .collect();
            papers.sort_by(|a, b| {
                b.last_activity_at_unix_ms
                    .cmp(&a.last_activity_at_unix_ms)
                    .then_with(|| a.paper_id.cmp(&b.paper_id))
            });
            let key = |p: &PaperSummary| {
                digest(
                    "cursor",
                    &format!(
                        "{}:{saved_only}:{}:{}",
                        query, p.last_activity_at_unix_ms, p.paper_id
                    ),
                )
            };
            let start = match cursor {
                None => 0,
                Some(c) => {
                    papers
                        .iter()
                        .position(|p| key(p) == c)
                        .ok_or(LibraryError("invalid_cursor"))?
                        + 1
                }
            };
            let end = (start + limit).min(papers.len());
            let next_cursor = if end < papers.len() {
                Some(key(&papers[end - 1]))
            } else {
                None
            };
            Ok(PaperPage {
                papers: papers[start..end].to_vec(),
                next_cursor,
            })
        })
    }
    /// Resolve normalized aliases from the same snapshot without paging through papers.
    pub(super) fn exact_reference_aliases(
        &self,
        doi: Option<&str>,
        arxiv: Option<&str>,
    ) -> Result<(Option<PaperSummary>, Option<PaperSummary>)> {
        self.transaction(false, |db| {
            let lookup = |id: Option<&str>, prefix: &str| {
                id.and_then(|id| db.aliases.get(&format!("{prefix}:{id}")))
                    .and_then(|key| db.papers.get(resolve(db, key)))
                    .and_then(|record| record.paper.clone())
            };
            Ok((lookup(doi, "doi"), lookup(arxiv, "arxiv")))
        })
    }

    pub fn detail(&self, id: &str) -> Result<PaperDetail> {
        self.transaction(false, |db| {
            let record = db
                .papers
                .get(resolve(db, id))
                .ok_or(LibraryError("paper_not_found"))?;
            let mut activities = record.activities.clone();
            activities.sort_by(|a, b| {
                b.at_unix_ms
                    .cmp(&a.at_unix_ms)
                    .then_with(|| a.activity_id.cmp(&b.activity_id))
            });
            activities.truncate(DETAIL_LIMIT);
            let mut notes = record.notes.clone();
            notes.sort_by(|a, b| {
                b.updated_at_unix_ms
                    .cmp(&a.updated_at_unix_ms)
                    .then_with(|| a.note_id.cmp(&b.note_id))
            });
            notes.truncate(DETAIL_LIMIT);
            Ok(PaperDetail {
                paper: record
                    .paper
                    .clone()
                    .ok_or(LibraryError("library_corrupt"))?,
                activities,
                notes,
            })
        })
    }
    pub fn archive_batch(&self, request: ArchiveRequest) -> Result<ArchiveResponse> {
        token(&request.request_id)?;
        if request.paper_ids.is_empty() || request.paper_ids.len() > 50 {
            return Err(LibraryError("invalid_selection"));
        }
        let mut seen = BTreeSet::new();
        let mut selection = Vec::new();
        for id in request.paper_ids {
            token(&id)?;
            if seen.insert(id.clone()) {
                selection.push(id);
            }
        }
        self.transaction(true, |db| {
            if let Some(old) = db.batches.get(&request.request_id) {
                return if old.selection == selection {
                    Ok(old.response.clone())
                } else {
                    Err(LibraryError("request_conflict"))
                };
            }
            let results = selection
                .iter()
                .map(|id| {
                    let canonical = resolve(db, id).to_owned();
                    match db.papers.get_mut(&canonical).and_then(|r| r.paper.as_mut()) {
                        Some(p) => {
                            let status = if p.saved {
                                ArchiveStatus::AlreadySaved
                            } else {
                                p.saved = true;
                                ArchiveStatus::Saved
                            };
                            ArchiveResult {
                                paper_id: id.clone(),
                                status,
                                error: None,
                            }
                        }
                        None => ArchiveResult {
                            paper_id: id.clone(),
                            status: ArchiveStatus::Failed,
                            error: Some("paper_not_found".into()),
                        },
                    }
                })
                .collect();
            let response = ArchiveResponse {
                request_id: request.request_id.clone(),
                results,
            };
            db.batches.insert(
                request.request_id,
                Receipt {
                    selection,
                    response: response.clone(),
                },
            );
            Ok(response)
        })
    }
}
// All sync errors cross the existing locked snapshot transaction without exposing IO details.
fn sync_library_error(error: sync::Error) -> LibraryError {
    LibraryError(match error {
        sync::Error::Unauthorized => "sync_unauthorized",
        sync::Error::Invalid => "sync_invalid",
        sync::Error::Gap => "sync_gap",
        sync::Error::Conflict => "sync_conflict",
        sync::Error::Unavailable => "sync_unavailable",
        sync::Error::Unprovisioned => "sync_unprovisioned",
        sync::Error::Unsupported => "sync_unsupported_mutation",
        sync::Error::Corrupt => "sync_corrupt",
    })
}
fn library_sync_error(error: LibraryError) -> sync::Error {
    match error.0 {
        "sync_unauthorized" => sync::Error::Unauthorized,
        "sync_invalid" | "invalid_id" | "invalid_activity" => sync::Error::Invalid,
        "sync_gap" => sync::Error::Gap,
        "sync_conflict" | "event_conflict" => sync::Error::Conflict,
        "sync_unprovisioned" => sync::Error::Unprovisioned,
        "sync_unsupported_mutation" => sync::Error::Unsupported,
        "sync_corrupt"
        | "library_corrupt"
        | "sync_backfill_incomplete"
        | "unsupported_library_schema" => sync::Error::Corrupt,
        _ => sync::Error::Unavailable,
    }
}
fn capture_mutation(event: &ValidatedActivity) -> sync::Mutation {
    sync::Mutation::Capture {
        paper: event.paper.clone(),
        activity: event.activity.kind.clone(),
        chat_id: event.activity.chat_id.clone(),
        message_id: event.activity.message_id.clone(),
        at_unix_ms: event.activity.at_unix_ms,
    }
}

/// A temporary split borrow of the SAME database; never calls public Store methods.
struct StoreProjection<'a> {
    db: &'a mut Database,
    rebuild: bool,
}
impl sync::Projection for StoreProjection<'_> {
    fn apply(&mut self, wire: &sync::Event) -> sync::Result<()> {
        // Archive remains local-only: receipt/identity/dependency semantics need a v2 intent.
        if !matches!(wire.mutation, sync::Mutation::Capture { .. }) {
            return Err(sync::Error::Unsupported);
        }
        let event = wire.validated_activity()?;
        if let Some(old) = self.db.events.get(&event.event_id) {
            return if old.metadata == event.paper && old.activity == event.activity {
                Ok(())
            } else {
                Err(sync::Error::Conflict)
            };
        }
        self.db.events.insert(
            event.event_id,
            Event {
                paper_id: String::new(),
                metadata: event.paper,
                activity: event.activity,
            },
        );
        if self.rebuild {
            rebuild_capture_projection(self.db).map_err(library_sync_error)?;
        }
        Ok(())
    }
}
fn with_sync_in<T>(
    db: &mut Database,
    operation: impl FnOnce(&mut sync::State, &mut dyn sync::Projection) -> sync::Result<T>,
) -> sync::Result<T> {
    let mut envelope = db.sync.take().ok_or(sync::Error::Unprovisioned)?;
    let result = operation(
        &mut envelope.state,
        &mut StoreProjection { db, rebuild: true },
    );
    db.sync = Some(envelope);
    result
}
impl sync::Backend for LibraryStore {
    fn transaction<T>(
        &self,
        operation: impl FnOnce(&mut sync::State, &mut dyn sync::Projection) -> sync::Result<T>,
    ) -> sync::Result<T> {
        self.transaction(true, |db| {
            with_sync_in(db, operation).map_err(sync_library_error)
        })
        .map_err(library_sync_error)
    }
    fn read<T>(&self, operation: impl FnOnce(&sync::State) -> sync::Result<T>) -> sync::Result<T> {
        self.transaction(false, |db| {
            let envelope = db
                .sync
                .as_ref()
                .ok_or_else(|| sync_library_error(sync::Error::Unprovisioned))?;
            operation(&envelope.state).map_err(sync_library_error)
        })
        .map_err(library_sync_error)
    }
}
fn capture_journaled_in(db: &mut Database, event: ValidatedActivity) -> Result<PaperSummary> {
    let origin = db
        .sync
        .as_ref()
        .ok_or(LibraryError("sync_unprovisioned"))?
        .local_origin
        .clone();
    let mutation = capture_mutation(&event);
    let wire = with_sync_in(db, |state, projection| {
        sync::append_in(state, projection, &origin, &event.event_id, mutation)
    })
    .map_err(sync_library_error)?;
    let stored = db
        .events
        .get(&wire.receipt_key())
        .ok_or(LibraryError("library_corrupt"))?;
    paper(db, &stored.paper_id)
        .cloned()
        .ok_or(LibraryError("library_corrupt"))
}

fn validate_sync_snapshot(db: &Database) -> Result<()> {
    let Some(envelope) = &db.sync else {
        return Ok(());
    };
    if envelope.version != 1
        || token(&envelope.local_origin).is_err()
        || !envelope
            .state
            .policy
            .origins
            .contains(&envelope.local_origin)
        || envelope
            .state
            .policy
            .approved_peers
            .iter()
            .any(|(peer, epoch)| envelope.max_peer_epochs.get(peer) != Some(epoch))
    {
        return Err(LibraryError("sync_corrupt"));
    }
    envelope
        .state
        .validate_loaded()
        .map_err(sync_library_error)?;
    let mut count = 0;
    for event in envelope.state.events() {
        if !matches!(event.mutation, sync::Mutation::Capture { .. }) {
            return Err(LibraryError("sync_corrupt"));
        }
        let expected = event.validated_activity().map_err(sync_library_error)?;
        let stored = db
            .events
            .get(&expected.event_id)
            .ok_or(LibraryError("sync_corrupt"))?;
        if stored.metadata != expected.paper || stored.activity != expected.activity {
            return Err(LibraryError("sync_corrupt"));
        }
        let record = db
            .papers
            .get(resolve(db, &stored.paper_id))
            .ok_or(LibraryError("sync_corrupt"))?;
        if record.paper.is_none()
            || !record.activities.contains(&stored.activity)
            || metadata_aliases(&stored.metadata).iter().any(|alias| {
                db.aliases.get(alias).map(String::as_str) != Some(stored.paper_id.as_str())
            })
        {
            return Err(LibraryError("sync_corrupt"));
        }
        count += 1;
    }
    if count != db.events.len() {
        return Err(LibraryError("sync_corrupt"));
    }
    Ok(())
}
fn validate_legacy_backfill(db: &Database) -> Result<()> {
    let mut expected: BTreeMap<String, Vec<&PaperActivity>> = BTreeMap::new();
    for event in db.events.values() {
        let id = resolve(db, &event.paper_id);
        if !db.papers.contains_key(id) {
            return Err(LibraryError("sync_backfill_incomplete"));
        }
        expected
            .entry(id.to_owned())
            .or_default()
            .push(&event.activity);
    }
    for (id, record) in &db.papers {
        let mut actual: Vec<_> = record.activities.iter().collect();
        let mut known = expected.remove(id).unwrap_or_default();
        actual.sort_by_key(|a| &a.activity_id);
        known.sort_by_key(|a| &a.activity_id);
        if record.paper.is_none() || known.is_empty() || actual != known {
            return Err(LibraryError("sync_backfill_incomplete"));
        }
    }
    Ok(())
}
fn metadata_aliases(paper: &ToolPaper) -> Vec<String> {
    paper
        .arxiv_id
        .iter()
        .map(|s| format!("arxiv:{s}"))
        .chain(paper.doi.iter().map(|s| format!("doi:{s}")))
        .collect()
}
fn root(parent: &BTreeMap<String, String>, alias: &str) -> String {
    let mut current = alias;
    while let Some(next) = parent.get(current) {
        if next == current {
            break;
        }
        current = next;
    }
    current.to_owned()
}

/// Deterministic capture-only materialization from the immutable event union.
/// Union by verified identifier edges, canonical min alias hash, and per-field
/// (timestamp, origin-namespaced receipt key) order. User-local saved/notes survive.
fn rebuild_capture_projection(db: &mut Database) -> Result<()> {
    let mut parent = BTreeMap::<String, String>::new();
    for event in db.events.values() {
        let aliases = metadata_aliases(&event.metadata);
        if aliases.is_empty() {
            return Err(LibraryError("library_corrupt"));
        }
        for alias in &aliases {
            parent.entry(alias.clone()).or_insert_with(|| alias.clone());
        }
        let roots: BTreeSet<_> = aliases.iter().map(|alias| root(&parent, alias)).collect();
        let first = roots
            .first()
            .ok_or(LibraryError("library_corrupt"))?
            .clone();
        for other in roots {
            parent.insert(other, first.clone());
        }
    }
    let mut canonical = BTreeMap::<String, String>::new();
    for alias in parent.keys() {
        let candidate = digest("paper", alias);
        canonical
            .entry(root(&parent, alias))
            .and_modify(|id| {
                if candidate < *id {
                    *id = candidate.clone();
                }
            })
            .or_insert(candidate);
    }
    let aliases: BTreeMap<String, String> = parent
        .keys()
        .map(|alias| (alias.clone(), canonical[&root(&parent, alias)].clone()))
        .collect();
    let mut records = BTreeMap::<String, Record>::new();
    let mut ordered: Vec<_> = db.events.iter_mut().collect();
    ordered.sort_by(|(ka, a), (kb, b)| {
        a.activity
            .at_unix_ms
            .cmp(&b.activity.at_unix_ms)
            .then_with(|| ka.cmp(kb))
    });
    for (_, event) in ordered {
        let event_aliases = metadata_aliases(&event.metadata);
        let id = &aliases[&event_aliases[0]];
        event.paper_id = id.clone();
        let record = records.entry(id.clone()).or_default();
        let p = record.paper.get_or_insert_with(|| PaperSummary {
            paper_id: id.clone(),
            title: String::new(),
            authors: vec![],
            arxiv_id: None,
            doi: None,
            published_at: None,
            venue: None,
            source_url: None,
            saved: false,
            last_activity_at_unix_ms: 0,
        });
        p.title = event.metadata.title.clone();
        if !event.metadata.authors.is_empty() {
            p.authors = event.metadata.authors.clone();
        }
        macro_rules! fill { ($($field:ident),*) => { $(if event.metadata.$field.is_some() { p.$field = event.metadata.$field.clone(); })* }; }
        fill!(arxiv_id, doi, published_at, venue, source_url);
        p.last_activity_at_unix_ms = event.activity.at_unix_ms;
        record.activities.push(event.activity.clone());
    }
    // Preserve user state and all old IDs. New bridging aliases may retarget canonical
    // IDs; every known former ID/alias hash remains a direct redirect, never a chain.
    let old_aliases = std::mem::take(&mut db.aliases);
    let old_records = std::mem::take(&mut db.papers);
    let mut remap = BTreeMap::<String, String>::new();
    for (alias, old_id) in old_aliases {
        let id = aliases
            .get(&alias)
            .ok_or(LibraryError("sync_backfill_incomplete"))?;
        if remap
            .insert(old_id.clone(), id.clone())
            .is_some_and(|old| old != *id)
        {
            return Err(LibraryError("library_corrupt"));
        }
    }
    for (old_id, record) in old_records {
        let id = remap
            .get(&old_id)
            .ok_or(LibraryError("sync_backfill_incomplete"))?;
        let target = records.get_mut(id).ok_or(LibraryError("library_corrupt"))?;
        if let Some(p) = record.paper {
            target
                .paper
                .as_mut()
                .ok_or(LibraryError("library_corrupt"))?
                .saved |= p.saved;
        }
        target.notes.extend(record.notes);
    }
    for target in db.redirects.values_mut() {
        if let Some(id) = remap.get(target) {
            *target = id.clone();
        }
    }
    for (old, new) in remap {
        if old != new {
            db.redirects.insert(old, new);
        }
    }
    for (alias, id) in &aliases {
        let alias_id = digest("paper", alias);
        if alias_id != *id {
            db.redirects.insert(alias_id, id.clone());
        }
    }
    for id in records.keys() {
        db.redirects.remove(id);
    }
    db.papers = records;
    db.aliases = aliases;
    Ok(())
}

fn resolve<'a>(db: &'a Database, id: &'a str) -> &'a str {
    db.redirects.get(id).map(String::as_str).unwrap_or(id)
}
fn paper<'a>(db: &'a Database, id: &str) -> Option<&'a PaperSummary> {
    db.papers.get(resolve(db, id))?.paper.as_ref()
}
fn merge_summary(dst: &mut PaperSummary, src: &PaperSummary) {
    dst.saved |= src.saved;
    dst.last_activity_at_unix_ms = dst
        .last_activity_at_unix_ms
        .max(src.last_activity_at_unix_ms);
    if dst.arxiv_id.is_none() {
        dst.arxiv_id = src.arxiv_id.clone();
    }
    if dst.doi.is_none() {
        dst.doi = src.doi.clone();
    }
    if dst.authors.is_empty() {
        dst.authors = src.authors.clone();
    }
    if dst.venue.is_none() {
        dst.venue = src.venue.clone();
    }
    if dst.published_at.is_none() {
        dst.published_at = src.published_at.clone();
    }
    if dst.source_url.is_none() {
        dst.source_url = src.source_url.clone();
    }
}
struct FileLock(File);
impl FileLock {
    fn acquire(file: File) -> Result<Self> {
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
                return Err(LibraryError("library_unavailable"));
            }
            Ok(Self(file))
        }
        #[cfg(not(unix))]
        {
            let _ = file;
            Err(LibraryError("unsupported_library_platform"))
        }
    }
}
impl Drop for FileLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            unsafe {
                libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
            }
        }
    }
}
