// Isolated protocol fixture, NOT a replacement user's LibraryStore or production adapter.
// Both journal and a deliberately trivial applied-event projection live in ONE snapshot.
#[allow(dead_code)]
#[path = "../src/library/store.rs"]
mod store;
#[path = "../src/library/sync/mod.rs"]
mod sync;
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use sync::*;

#[derive(Clone, Serialize, Deserialize, Default)]
struct FixtureProjection {
    applied: Vec<Event>,
}
impl Projection for FixtureProjection {
    fn apply(&mut self, event: &Event) -> Result<()> {
        // Exercise the SAME typed input validation expected of the real transaction hook.
        match event.mutation {
            Mutation::Capture { .. } => {
                event.validated_activity()?;
            }
            Mutation::Archive { .. } => {
                event.archive_request()?;
            }
        }
        self.applied.push(event.clone());
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize)]
struct Snapshot {
    state: State,
    projection: FixtureProjection,
}
struct Fixture {
    path: PathBuf,
    // Failure after projection changes but BEFORE durable commit.
    fail_commit: RefCell<bool>,
    // Failure after the first event applied inside an ingest transaction.
    fail_at: RefCell<Option<usize>>,
}
impl Fixture {
    fn open(root: &Path) -> Self {
        let result = Self {
            path: root.join("explicit-sync-fixture.json"),
            fail_commit: RefCell::new(false),
            fail_at: RefCell::new(None),
        };
        if !result.path.exists() {
            result.save(&Snapshot {
                state: State::new(policy()).unwrap(),
                projection: FixtureProjection::default(),
            });
        }
        result
    }
    fn read(&self) -> Snapshot {
        serde_json::from_slice(&fs::read(&self.path).unwrap()).unwrap()
    }
    fn save(&self, snapshot: &Snapshot) {
        use std::io::Write;
        let pending = self.path.with_extension("pending");
        let mut f = fs::File::create(&pending).unwrap();
        f.write_all(&serde_json::to_vec(snapshot).unwrap()).unwrap();
        f.sync_all().unwrap();
        fs::rename(pending, &self.path).unwrap();
        fs::File::open(self.path.parent().unwrap())
            .unwrap()
            .sync_all()
            .unwrap();
    }
    fn policy(&self, f: impl FnOnce(&mut Policy)) {
        self.transaction(|state, _| {
            f(&mut state.policy);
            Ok(())
        })
        .unwrap();
    }
}
struct FailingProjection<'a> {
    inner: &'a mut FixtureProjection,
    fail_at: Option<usize>,
    count: usize,
}
impl Projection for FailingProjection<'_> {
    fn apply(&mut self, event: &Event) -> Result<()> {
        self.count += 1;
        if self.fail_at == Some(self.count) {
            return Err(Error::Unavailable);
        }
        self.inner.apply(event)
    }
}
impl Backend for Fixture {
    fn transaction<T>(
        &self,
        operation: impl FnOnce(&mut State, &mut dyn Projection) -> Result<T>,
    ) -> Result<T> {
        // Single-threaded TEST backend only; production MUST lock across read/commit.
        let mut snapshot = self.read();
        let mut projection = FailingProjection {
            inner: &mut snapshot.projection,
            fail_at: *self.fail_at.borrow(),
            count: 0,
        };
        let value = operation(&mut snapshot.state, &mut projection)?;
        if *self.fail_commit.borrow() {
            return Err(Error::Unavailable);
        }
        self.save(&snapshot);
        Ok(value)
    }
}
fn policy() -> Policy {
    Policy {
        owner: "owner".into(),
        library_id: "logical-library".into(),
        sharing_enabled: true,
        approved_peers: BTreeMap::from([("peer".into(), 7)]),
        origins: BTreeSet::from(["mac".into(), "lab".into(), "third".into()]),
    }
}
fn auth(origins: &BTreeSet<String>) -> Authorization<'_> {
    Authorization {
        owner: "owner",
        library_id: "logical-library",
        peer: "peer",
        allowed_origins: origins,
        epoch: 7,
        expires_at: 100,
        now: 99,
    }
}
fn mutation(i: usize) -> Mutation {
    Mutation::Capture {
        paper: store::ToolPaper {
            title: format!("Paper {i}"),
            authors: vec!["Ada".into()],
            arxiv_id: Some("2401.12345".into()),
            doi: None,
            published_at: None,
            venue: None,
            source_url: Some("https://arxiv.org/abs/2401.12345".into()),
        },
        activity: store::ActivityKind::Discovered,
        chat_id: Some("owner-chat".into()),
        message_id: Some("owner-question".into()),
        at_unix_ms: i as u64,
    }
}
fn append(f: &Fixture, origin: &str, count: usize) {
    for i in 0..count {
        append_local(f, origin, &format!("event-{i}"), mutation(i)).unwrap();
    }
}
#[test]
fn three_nodes_restore_relay_restart_replay_and_incremental() {
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    let c_dir = tempfile::tempdir().unwrap();
    let a = Fixture::open(a_dir.path());
    let b = Fixture::open(b_dir.path());
    let c = Fixture::open(c_dir.path());
    let origins = policy().origins;
    let auth = auth(&origins);
    append(&a, "mac", 5);
    append(&b, "lab", 2);
    let first = export(&a, &auth, "mac", 0, 2).unwrap();
    assert_eq!(ingest(&b, &auth, &first).unwrap().applied, 2);
    assert_eq!(ingest(&b, &auth, &first).unwrap().applied, 0);
    drop(b);
    let b = Fixture::open(b_dir.path());
    let mut cursor = 2;
    while cursor < 5 {
        let page = export(&a, &auth, "mac", cursor, 2).unwrap();
        cursor = ingest(&b, &auth, &page).unwrap().cursor;
    }
    for origin in ["mac", "lab"] {
        let page = export(&b, &auth, origin, 0, 50).unwrap();
        ingest(&c, &auth, &page).unwrap();
        ingest(&a, &auth, &page).unwrap();
    }
    append_local(&a, "mac", "next", mutation(8)).unwrap();
    let page = export(&a, &auth, "mac", 5, 50).unwrap();
    ingest(&b, &auth, &page).unwrap();
    ingest(&c, &auth, &page).unwrap();
    for f in [&a, &b, &c] {
        let snapshot = f.read();
        assert_eq!(snapshot.state.cursor("mac"), 6);
        assert_eq!(snapshot.state.cursor("lab"), 2);
        assert_eq!(snapshot.projection.applied.len(), 8);
    }
}
#[test]
fn atomic_projection_and_commit_failures_do_not_ack_or_advance() {
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    let a = Fixture::open(a_dir.path());
    let b = Fixture::open(b_dir.path());
    let origins = policy().origins;
    let auth = auth(&origins);
    append(&a, "mac", 3);
    let page = export(&a, &auth, "mac", 0, 50).unwrap();
    *b.fail_at.borrow_mut() = Some(2);
    assert_eq!(ingest(&b, &auth, &page).unwrap_err(), Error::Unavailable);
    assert_eq!(b.read().state.cursor("mac"), 0);
    assert!(b.read().projection.applied.is_empty());
    *b.fail_at.borrow_mut() = None;
    *b.fail_commit.borrow_mut() = true;
    assert_eq!(ingest(&b, &auth, &page).unwrap_err(), Error::Unavailable);
    assert_eq!(b.read().state.cursor("mac"), 0);
    assert!(b.read().projection.applied.is_empty());
    drop(b);
    let b = Fixture::open(b_dir.path());
    assert_eq!(ingest(&b, &auth, &page).unwrap().applied, 3);
    assert_eq!(ingest(&b, &auth, &page).unwrap().applied, 0);
}
#[test]
fn authorization_is_rechecked_for_reads_and_duplicate_replays() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::open(dir.path());
    append(&f, "mac", 1);
    let origins = policy().origins;
    let mut auth = auth(&origins);
    let page = export(&f, &auth, "mac", 0, 50).unwrap();
    for field in 0..5 {
        match field {
            0 => auth.owner = "other",
            1 => auth.library_id = "other",
            2 => auth.peer = "stranger",
            3 => auth.epoch = 6,
            _ => auth.now = 100,
        }
        assert_eq!(
            export(&f, &auth, "mac", 0, 1).unwrap_err(),
            Error::Unauthorized
        );
        assert_eq!(ingest(&f, &auth, &page).unwrap_err(), Error::Unauthorized);
        auth = crate::auth(&origins);
    }
    let none = BTreeSet::new();
    auth.allowed_origins = &none;
    assert_eq!(ingest(&f, &auth, &page).unwrap_err(), Error::Unauthorized);
    auth.allowed_origins = &origins;
    f.policy(|p| {
        p.approved_peers.remove("peer");
    });
    assert_eq!(ingest(&f, &auth, &page).unwrap_err(), Error::Unauthorized);
    f.policy(|p| {
        p.approved_peers.insert("peer".into(), 8);
    });
    assert_eq!(
        export(&f, &auth, "mac", 0, 1).unwrap_err(),
        Error::Unauthorized
    );
    auth.epoch = 8;
    f.policy(|p| p.sharing_enabled = false);
    assert_eq!(ingest(&f, &auth, &page).unwrap_err(), Error::Unauthorized);
}
#[test]
fn gaps_reordering_wrong_library_and_changed_replays_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::open(dir.path());
    append(&f, "mac", 3);
    let origins = policy().origins;
    let auth = auth(&origins);
    let good = export(&f, &auth, "mac", 0, 50).unwrap();
    let mut bad = good.clone();
    bad.events.swap(0, 1);
    assert_eq!(ingest(&f, &auth, &bad).unwrap_err(), Error::Gap);
    let mut bad = good.clone();
    bad.events[0].mutation = mutation(999);
    assert_eq!(ingest(&f, &auth, &bad).unwrap_err(), Error::Conflict);
    let mut bad = good.clone();
    bad.library_id = "other".into();
    assert_eq!(ingest(&f, &auth, &bad).unwrap_err(), Error::Unauthorized);
    let mut bad = good.clone();
    bad.events[0].library_id = "other".into();
    assert_eq!(ingest(&f, &auth, &bad).unwrap_err(), Error::Unauthorized);
    let mut bad = good.clone();
    bad.events[0].origin = "lab".into();
    assert_eq!(ingest(&f, &auth, &bad).unwrap_err(), Error::Gap);
    let empty_dir = tempfile::tempdir().unwrap();
    let empty = Fixture::open(empty_dir.path());
    let later = export(&f, &auth, "mac", 1, 50).unwrap();
    assert_eq!(ingest(&empty, &auth, &later).unwrap_err(), Error::Gap);
    assert_eq!(export(&f, &auth, "mac", 4, 1).unwrap_err(), Error::Gap);
    assert_eq!(empty.read().state.cursor("mac"), 0);
}
#[test]
fn producer_ids_are_idempotent_per_origin_not_per_relay() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::open(dir.path());
    let first = append_local(&f, "mac", "one", mutation(1)).unwrap();
    assert_eq!(append_local(&f, "mac", "one", mutation(1)).unwrap(), first);
    assert_eq!(
        append_local(&f, "mac", "one", mutation(2)).unwrap_err(),
        Error::Conflict
    );
    let other = append_local(&f, "lab", "one", mutation(1)).unwrap();
    assert_ne!(first.receipt_key(), other.receipt_key());
    let origins = policy().origins;
    let auth = auth(&origins);
    let duplicate_at_next = Event {
        sequence: 2,
        ..first.clone()
    };
    let page = Page {
        library_id: "logical-library".into(),
        origin: "mac".into(),
        after: 1,
        next: 2,
        through: 2,
        events: vec![duplicate_at_next],
    };
    assert_eq!(ingest(&f, &auth, &page).unwrap_err(), Error::Conflict);
    assert_eq!(f.read().projection.applied.len(), 2);
}
#[test]
fn bounded_pages_validation_and_no_pdf_or_unrecognized_mutations() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::open(dir.path());
    let origins = policy().origins;
    let auth = auth(&origins);
    for i in 0..51 {
        let mut m = mutation(i);
        if let Mutation::Capture { ref mut paper, .. } = m {
            paper.authors = vec!["a".repeat(500); 20];
        }
        append_local(&f, "mac", &format!("{i}"), m).unwrap();
    }
    let page = export(&f, &auth, "mac", 0, 50).unwrap();
    assert!(page.events.len() < 50);
    assert!(!page.events.is_empty());
    assert!(serde_json::to_vec(&page).unwrap().len() <= MAX_PAGE_BYTES);
    for limit in [0, 51, usize::MAX] {
        assert_eq!(
            export(&f, &auth, "mac", 0, limit).unwrap_err(),
            Error::Invalid
        );
    }
    let mut too_many = page.clone();
    too_many.events = vec![page.events[0].clone(); 51];
    assert_eq!(ingest(&f, &auth, &too_many).unwrap_err(), Error::Invalid);
    let mut invalid = mutation(1);
    if let Mutation::Capture { ref mut paper, .. } = invalid {
        paper.arxiv_id = Some("../../bad".into());
    }
    assert_eq!(
        append_local(&f, "mac", "bad", invalid).unwrap_err(),
        Error::Invalid
    );
    let mut oversized = mutation(1);
    if let Mutation::Capture { ref mut paper, .. } = oversized {
        paper.authors = vec!["x".repeat(500); 100];
    }
    assert_eq!(
        append_local(&f, "mac", "large", oversized).unwrap_err(),
        Error::Invalid
    );
    let mut wire = serde_json::to_value(&page).unwrap();
    wire["events"][0]["mutation"]["pdf_bytes"] = "not allowed".into();
    assert!(serde_json::from_value::<Page>(wire).is_err());
    assert!(serde_json::from_str::<Mutation>(r#"{"kind":"delete","paper_id":"p"}"#).is_err());
}
#[test]
fn overlapping_replay_and_invalid_suffix_roll_back_the_entire_page() {
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    let a = Fixture::open(a_dir.path());
    let b = Fixture::open(b_dir.path());
    let origins = policy().origins;
    let auth = auth(&origins);
    append(&a, "mac", 4);
    ingest(&b, &auth, &export(&a, &auth, "mac", 0, 1).unwrap()).unwrap();
    let mut page = export(&a, &auth, "mac", 0, 50).unwrap();
    // First old event matches, two new events would apply, then the final one fails.
    page.events[3].event_id.clear();
    assert_eq!(ingest(&b, &auth, &page).unwrap_err(), Error::Invalid);
    assert_eq!(b.read().state.cursor("mac"), 1);
    assert_eq!(b.read().projection.applied.len(), 1);
    let page = export(&a, &auth, "mac", 0, 50).unwrap();
    let ack = ingest(&b, &auth, &page).unwrap();
    assert_eq!(ack.applied, 3);
    assert_eq!(ack.cursor, 4);
    assert_eq!(b.read().projection.applied.len(), 4);
}

#[test]
fn failed_local_commit_has_no_sequence_gap_and_oversize_input_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::open(dir.path());
    *f.fail_commit.borrow_mut() = true;
    assert_eq!(
        append_local(&f, "mac", "retry", mutation(1)).unwrap_err(),
        Error::Unavailable
    );
    assert_eq!(f.read().state.cursor("mac"), 0);
    *f.fail_commit.borrow_mut() = false;
    let event = append_local(&f, "mac", "retry", mutation(1)).unwrap();
    assert_eq!(event.sequence, 1);
    let origins = policy().origins;
    let auth = auth(&origins);
    let mut page = export(&f, &auth, "mac", 0, 1).unwrap();
    // Count is legal, but the raw serialized bytes exceed the page bound.
    page.events = vec![page.events[0].clone(); 50];
    for event in &mut page.events {
        if let Mutation::Capture { ref mut paper, .. } = event.mutation {
            paper.title = "x".repeat(6000);
        }
    }
    assert_eq!(ingest(&f, &auth, &page).unwrap_err(), Error::Invalid);
    assert_eq!(f.read().state.cursor("mac"), 1);
}

#[test]
fn archive_metadata_operation_roundtrips_without_pdf_or_network() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::open(dir.path());
    let mutation = Mutation::Archive {
        request_id: "ui-request".into(),
        paper_ids: vec!["paper-id".into()],
    };
    let event = append_local(&f, "mac", "archive-ui-request", mutation).unwrap();
    assert_eq!(event.archive_request().unwrap().paper_ids, ["paper-id"]);
    assert_eq!(
        event.archive_request().unwrap().request_id,
        event.receipt_key()
    );
    let bad = Mutation::Archive {
        request_id: "bad".into(),
        paper_ids: vec![],
    };
    assert_eq!(
        append_local(&f, "mac", "empty", bad).unwrap_err(),
        Error::Invalid
    );
}
