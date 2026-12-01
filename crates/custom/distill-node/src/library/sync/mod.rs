//! Peer-independent protocol core and actual snapshot-store integration; see README.md.
//! `Backend` MUST commit the journal, cursors, authorization policy and actual library
//! projection in one durable transaction. A separate journal beside LibraryStore is unsafe.
use super::store::{ActivityKind, ArchiveRequest, ToolPaper, ValidatedActivity};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_EVENTS: usize = 50;
pub const MAX_PAGE_BYTES: usize = 256 * 1024;
pub const MAX_EVENT_BYTES: usize = 24 * 1024;
pub mod peer_export;

pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("sync_unauthorized")]
    Unauthorized,
    #[error("sync_invalid")]
    Invalid,
    #[error("sync_gap")]
    Gap,
    #[error("sync_conflict")]
    Conflict,
    #[error("sync_unavailable")]
    Unavailable,
    #[error("sync_unprovisioned")]
    Unprovisioned,
    #[error("sync_unsupported_mutation")]
    Unsupported,
    #[error("sync_corrupt")]
    Corrupt,
}

/// Trusted ingress input, NOT wire-deserializable and NOT authentication itself.
/// Construct only after authenticating the peer and validating a scoped delegation.
/// `now` is supplied by the server clock, never by the remote request.
pub struct Authorization<'a> {
    pub owner: &'a str,
    pub library_id: &'a str,
    pub peer: &'a str,
    /// Origins this authenticated peer/delegation may relay; never copied from a page.
    pub allowed_origins: &'a BTreeSet<String>,
    pub epoch: u64,
    pub expires_at: u64,
    pub now: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub owner: String,
    /// Stable same-owner ID provisioned by explicit join; never a machine/account ID.
    pub library_id: String,
    pub sharing_enabled: bool,
    /// A revoked/re-approved device must get a fresh epoch.
    pub approved_peers: BTreeMap<String, u64>,
    /// Authorized event origins, independent of relay peer identity.
    pub origins: BTreeSet<String>,
}
impl Policy {
    pub(crate) fn validate(&self) -> Result<()> {
        if !token(&self.owner)
            || !token(&self.library_id)
            || self.origins.iter().any(|s| !token(s))
            || self
                .approved_peers
                .iter()
                .any(|(peer, epoch)| !token(peer) || *epoch == 0)
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    fn authorize(&self, auth: &Authorization<'_>) -> Result<()> {
        if !self.sharing_enabled
            || self.owner != auth.owner
            || self.library_id != auth.library_id
            || auth.now >= auth.expires_at
            || self.approved_peers.get(auth.peer) != Some(&auth.epoch)
        {
            return Err(Error::Unauthorized);
        }
        Ok(())
    }
}

/// Metadata-only v1 operations. Notes/deletes/read positions intentionally unsupported.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Mutation {
    Capture {
        paper: ToolPaper,
        activity: ActivityKind,
        chat_id: Option<String>,
        message_id: Option<String>,
        at_unix_ms: u64,
    },
    Archive {
        request_id: String,
        paper_ids: Vec<String>,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub library_id: String,
    pub origin: String,
    pub sequence: u64,
    /// Stable producer id; retries MUST reuse both this id and the identical payload.
    pub event_id: String,
    pub mutation: Mutation,
}
fn token(s: &str) -> bool {
    !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control)
}
impl Event {
    /// Collision-free store receipt key, namespaced by origin, not by relay peer.
    pub fn receipt_key(&self) -> String {
        // The store's token limit is 512; hashing also bounds long origin/event IDs.
        let bytes = serde_json::to_vec(&(&self.origin, &self.event_id)).expect("strings serialize");
        let hash = ring::digest::digest(&ring::digest::SHA256, &bytes);
        format!(
            "library-sync-v1:{}",
            hash.as_ref()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )
    }
    pub fn validated_activity(&self) -> Result<ValidatedActivity> {
        match &self.mutation {
            Mutation::Capture {
                paper,
                activity,
                chat_id,
                message_id,
                at_unix_ms,
            } => ValidatedActivity::new(
                self.receipt_key(),
                paper.clone(),
                activity.clone(),
                chat_id.clone(),
                message_id.clone(),
                *at_unix_ms,
            )
            .map(|event| event.with_origin(self.origin.clone()))
            .map_err(|_| Error::Invalid),
            _ => Err(Error::Invalid),
        }
    }
    pub fn archive_request(&self) -> Result<ArchiveRequest> {
        match &self.mutation {
            Mutation::Archive { paper_ids, .. } => Ok(ArchiveRequest {
                request_id: self.receipt_key(),
                paper_ids: paper_ids.clone(),
            }),
            _ => Err(Error::Invalid),
        }
    }
    fn validate(&self, policy: &Policy) -> Result<()> {
        if self.library_id != policy.library_id || !policy.origins.contains(&self.origin) {
            return Err(Error::Unauthorized);
        }
        if self.sequence == 0
            || !token(&self.origin)
            || !token(&self.event_id)
            || serde_json::to_vec(self).map_err(|_| Error::Invalid)?.len() > MAX_EVENT_BYTES
        {
            return Err(Error::Invalid);
        }
        match &self.mutation {
            Mutation::Capture { .. } => {
                self.validated_activity()?;
            }
            Mutation::Archive {
                request_id,
                paper_ids,
            } => {
                if !token(request_id)
                    || paper_ids.is_empty()
                    || paper_ids.len() > 50
                    || paper_ids.iter().any(|s| !token(s))
                {
                    return Err(Error::Invalid);
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub policy: Policy,
    /// Full per-origin prefix retained for restore and replay/conflict detection.
    journals: BTreeMap<String, Vec<Event>>,
}
impl State {
    pub fn new(policy: Policy) -> Result<Self> {
        policy.validate()?;
        Ok(Self {
            policy,
            journals: BTreeMap::new(),
        })
    }
    pub fn cursor(&self, origin: &str) -> u64 {
        self.journals.get(origin).map_or(0, |v| v.len() as u64)
    }
    pub fn frontiers(&self) -> BTreeMap<String, u64> {
        self.journals
            .iter()
            .map(|(origin, events)| (origin.clone(), events.len() as u64))
            .collect()
    }
    pub(crate) fn events(&self) -> impl Iterator<Item = &Event> {
        self.journals.values().flatten()
    }
    /// Fail closed on corrupted/incompatible durable journals before any read or ack.
    /// Historical events from revoked origins remain valid history, not new authority.
    pub(crate) fn validate_loaded(&self) -> Result<()> {
        self.policy.validate().map_err(|_| Error::Corrupt)?;
        for (origin, journal) in &self.journals {
            let mut historical = self.policy.clone();
            historical.origins.insert(origin.clone());
            let mut ids = BTreeSet::new();
            for (index, event) in journal.iter().enumerate() {
                if event.origin != *origin
                    || event.sequence != index as u64 + 1
                    || !ids.insert(&event.event_id)
                {
                    return Err(Error::Corrupt);
                }
                event.validate(&historical).map_err(|_| Error::Corrupt)?;
            }
        }
        Ok(())
    }
}

/// Persisted in the real library snapshot, never a sidecar or incoming policy page.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Envelope {
    pub version: u32,
    pub local_origin: String,
    pub state: State,
    pub max_peer_epochs: BTreeMap<String, u64>,
}

/// Internal status: capture-only does NOT imply archive/notes/reader-state restore.
#[derive(Clone, Debug)]
pub struct Status {
    pub policy: Policy,
    pub local_origin: String,
    pub frontiers: BTreeMap<String, u64>,
    pub capture_only: bool,
}

/// Apply directly to the transaction's real library Database, not LibraryStore public
/// methods (which would nest locks/commit independently). No network or PDF IO here.
pub trait Projection {
    fn apply(&mut self, event: &Event) -> Result<()>;
}
/// On any error roll back ALL projection/policy/journal changes. Serialize concurrent
/// transactions and re-read policy under that lock. Return Ok only after durable commit.
/// Reads may use the same transaction seam without performing a disk rewrite.
pub trait Backend {
    fn transaction<T>(
        &self,
        operation: impl FnOnce(&mut State, &mut dyn Projection) -> Result<T>,
    ) -> Result<T>;
    fn read<T>(&self, operation: impl FnOnce(&State) -> Result<T>) -> Result<T> {
        self.transaction(|state, _| operation(state))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub library_id: String,
    pub origin: String,
    pub after: u64,
    pub events: Vec<Event>,
    pub next: u64,
    /// Snapshot high-water mark; new appends can be fetched on the next exchange.
    pub through: u64,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Ack {
    pub origin: String,
    pub cursor: u64,
    pub applied: usize,
}

/// Acknowledgment is produced only after Backend's durable transaction returns.
pub fn ingest(backend: &impl Backend, auth: &Authorization<'_>, page: &Page) -> Result<Ack> {
    if page.events.len() > MAX_EVENTS
        || serde_json::to_vec(page).map_err(|_| Error::Invalid)?.len() > MAX_PAGE_BYTES
    {
        return Err(Error::Invalid);
    }
    backend.transaction(|state, projection| {
        state.policy.authorize(auth)?;
        if page.library_id != state.policy.library_id
            || !state.policy.origins.contains(&page.origin)
            || !auth.allowed_origins.contains(&page.origin)
        {
            return Err(Error::Unauthorized);
        }
        let next = page
            .after
            .checked_add(page.events.len() as u64)
            .ok_or(Error::Invalid)?;
        if page.next != next || next > page.through || page.after > state.cursor(&page.origin) {
            return Err(Error::Gap);
        }
        let mut applied = 0;
        for (index, event) in page.events.iter().enumerate() {
            if event.origin != page.origin || event.sequence != page.after + index as u64 + 1 {
                return Err(Error::Gap);
            }
            event.validate(&state.policy)?;
            let journal = state.journals.entry(page.origin.clone()).or_default();
            if event.sequence <= journal.len() as u64 {
                if journal[(event.sequence - 1) as usize] != *event {
                    return Err(Error::Conflict);
                }
                continue;
            }
            if journal.iter().any(|old| old.event_id == event.event_id) {
                return Err(Error::Conflict);
            }
            projection.apply(event)?;
            journal.push(event.clone());
            applied += 1;
        }
        Ok(Ack {
            origin: page.origin.clone(),
            cursor: state.cursor(&page.origin),
            applied,
        })
    })
}

/// Called by the owner's LOCAL mutation transaction, never an arbitrary peer RPC.
/// The actual store adapter must authorize the local user before entering this seam.
pub fn append_local(
    backend: &impl Backend,
    origin: &str,
    event_id: &str,
    mutation: Mutation,
) -> Result<Event> {
    backend
        .transaction(|state, projection| append_in(state, projection, origin, event_id, mutation))
}

pub(crate) fn append_in(
    state: &mut State,
    projection: &mut dyn Projection,
    origin: &str,
    event_id: &str,
    mutation: Mutation,
) -> Result<Event> {
    // Validate admission even for an exact local retry after origin revocation.
    if !state.policy.origins.contains(origin) {
        return Err(Error::Unauthorized);
    }
    let journal = state.journals.entry(origin.to_owned()).or_default();
    if let Some(old) = journal.iter().find(|e| e.event_id == event_id) {
        return if old.mutation == mutation {
            Ok(old.clone())
        } else {
            Err(Error::Conflict)
        };
    }
    let event = Event {
        library_id: state.policy.library_id.clone(),
        origin: origin.to_owned(),
        sequence: journal.len() as u64 + 1,
        event_id: event_id.to_owned(),
        mutation,
    };
    event.validate(&state.policy)?;
    projection.apply(&event)?;
    state
        .journals
        .entry(origin.to_owned())
        .or_default()
        .push(event.clone());
    Ok(event)
}

pub fn export(
    backend: &impl Backend,
    auth: &Authorization<'_>,
    origin: &str,
    after: u64,
    limit: usize,
) -> Result<Page> {
    if !(1..=MAX_EVENTS).contains(&limit) {
        return Err(Error::Invalid);
    }
    backend.read(|state| {
        state.policy.authorize(auth)?;
        if !state.policy.origins.contains(origin) || !auth.allowed_origins.contains(origin) {
            return Err(Error::Unauthorized);
        }
        let through = state.cursor(origin);
        if after > through {
            return Err(Error::Gap);
        }
        let events = state
            .journals
            .get(origin)
            .map(|v| v[after as usize..].iter().take(limit).cloned().collect())
            .unwrap_or_default();
        let mut page = Page {
            library_id: state.policy.library_id.clone(),
            origin: origin.to_owned(),
            after,
            events,
            next: after,
            through,
        };
        loop {
            page.next = after + page.events.len() as u64;
            if serde_json::to_vec(&page).map_err(|_| Error::Invalid)?.len() <= MAX_PAGE_BYTES {
                break;
            }
            if page.events.pop().is_none() {
                return Err(Error::Invalid);
            }
        }
        Ok(page)
    })
}
