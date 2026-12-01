// Real LibraryStore integration: all projection, journal and policy data share the
// same library-v1.json and OS lock; no alternate/shadow implementation is involved.
#[allow(dead_code)]
#[path = "../src/library/store.rs"]
mod store;
#[allow(dead_code)]
#[path = "../src/library/sync/mod.rs"]
mod sync;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
use store::*;
use sync::{Authorization, Error, Mutation, Policy};

fn policy() -> Policy {
    Policy {
        owner: "same-owner".into(),
        library_id: "provisioned-library".into(),
        sharing_enabled: false,
        approved_peers: BTreeMap::from([("transport-peer".into(), 1)]),
        origins: BTreeSet::from(["mac".into(), "lab".into(), "third".into()]),
    }
}
fn auth(origins: &BTreeSet<String>) -> Authorization<'_> {
    Authorization {
        owner: "same-owner",
        library_id: "provisioned-library",
        peer: "transport-peer",
        allowed_origins: origins,
        epoch: 1,
        expires_at: 100,
        now: 90,
    }
}
fn setup(path: &Path, origin: &str) -> LibraryStore {
    let store = LibraryStore::open(path).unwrap();
    store.provision_sync(policy(), origin.into()).unwrap();
    let mut enabled = policy();
    enabled.sharing_enabled = true;
    store.update_sync_policy(enabled).unwrap();
    store
}
fn paper(arxiv: bool, doi: bool, title: &str) -> ToolPaper {
    ToolPaper {
        title: title.into(),
        authors: vec!["Ada".into()],
        arxiv_id: arxiv.then(|| "2401.12345".into()),
        doi: doi.then(|| "10.1234/example".into()),
        published_at: None,
        venue: None,
        source_url: Some("https://arxiv.org/abs/2401.12345".into()),
    }
}
fn capture(store: &LibraryStore, id: &str, paper: ToolPaper, time: u64) -> PaperSummary {
    store.capture_activity(input(id, paper, time)).unwrap()
}
fn input(id: &str, paper: ToolPaper, time: u64) -> ValidatedActivity {
    ValidatedActivity::new(
        id.into(),
        paper,
        ActivityKind::Discovered,
        Some("owner-chat".into()),
        Some("owner-user-message".into()),
        time,
    )
    .unwrap()
}
fn snapshot(path: &Path) -> Vec<u8> {
    fs::read(path.join("library-v1.json")).unwrap()
}
fn view(store: &LibraryStore) -> serde_json::Value {
    let papers = store.list("", false, 50, None).unwrap().papers;
    serde_json::to_value(
        papers
            .iter()
            .map(|p| store.detail(&p.paper_id).unwrap())
            .collect::<Vec<_>>(),
    )
    .unwrap()
}

#[test]
fn direct_export_is_bounded_and_requires_current_library_approval() {
    use sync::peer_export::{VerifiedPeer, pull_local_page};
    let dir = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(dir.path()).unwrap();
    let mut peer = VerifiedPeer {
        owner: "same-owner",
        library_id: "provisioned-library",
        peer_id: "transport-peer",
        approval_epoch: 1,
        expires_at: 100,
        now: 90,
    };
    let first = br#"{"after":0,"limit":1}"#;
    assert_eq!(
        pull_local_page(&store, &peer, first).unwrap_err(),
        Error::Unauthorized
    );
    store.provision_sync(policy(), "mac".into()).unwrap();
    assert_eq!(
        pull_local_page(&store, &peer, first).unwrap_err(),
        Error::Unauthorized
    );
    let mut enabled = policy();
    enabled.sharing_enabled = true;
    store.update_sync_policy(enabled.clone()).unwrap();
    capture(&store, "first", paper(true, false, "First"), 1);
    capture(&store, "second", paper(true, false, "Second"), 2);
    let page = pull_local_page(&store, &peer, first).unwrap();
    assert_eq!(
        (page.origin.as_str(), page.next, page.through),
        ("mac", 1, 2)
    );
    let page = pull_local_page(&store, &peer, br#"{"after":1,"limit":1}"#).unwrap();
    assert_eq!((page.next, page.through), (2, 2));
    for invalid in [
        br#"{"after":0,"limit":1,"origin":"lab"}"#.as_slice(),
        br#"{"after":0,"limit":51}"#,
    ] {
        assert_eq!(
            pull_local_page(&store, &peer, invalid).unwrap_err(),
            Error::Invalid
        );
    }
    assert_eq!(
        pull_local_page(&store, &peer, &[b' '; 1025]).unwrap_err(),
        Error::Invalid
    );
    peer.now = peer.expires_at;
    assert_eq!(
        pull_local_page(&store, &peer, first).unwrap_err(),
        Error::Unauthorized
    );
    peer.now -= 1;
    enabled.approved_peers.clear();
    store.update_sync_policy(enabled).unwrap();
    assert_eq!(
        pull_local_page(&store, &peer, first).unwrap_err(),
        Error::Unauthorized
    );
}

#[test]
fn v1_migrates_disabled_and_backfills_capture_history_without_losing_local_fields() {
    let dir = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(dir.path()).unwrap();
    let first = capture(&store, "legacy-one", paper(true, false, "Legacy"), 1);
    capture(&store, "legacy-two", paper(true, false, "Legacy newer"), 2);
    let archive = ArchiveRequest {
        request_id: "ui-request".into(),
        paper_ids: vec![first.paper_id.clone()],
    };
    let response = store.archive_batch(archive).unwrap();
    // A genuine legacy schema shape, including a private note not covered by capture sync.
    let mut legacy: serde_json::Value = serde_json::from_slice(&snapshot(dir.path())).unwrap();
    legacy["schema"] = 1.into();
    legacy.as_object_mut().unwrap().remove("sync");
    legacy["papers"][&first.paper_id]["notes"] = serde_json::json!([{
        "noteId":"private-note", "text":"local only", "atUnixMs":1, "updatedAtUnixMs":1
    }]);
    fs::write(
        dir.path().join("library-v1.json"),
        serde_json::to_vec(&legacy).unwrap(),
    )
    .unwrap();
    drop(store);
    let store = LibraryStore::open(dir.path()).unwrap();
    assert!(store.sync_status().unwrap().is_none());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&snapshot(dir.path())).unwrap()["schema"],
        2
    );
    store.provision_sync(policy(), "mac".into()).unwrap();
    let status = store.sync_status().unwrap().unwrap();
    assert!(!status.policy.sharing_enabled);
    assert!(status.capture_only);
    assert_eq!(status.local_origin, "mac");
    assert_eq!(status.frontiers["mac"], 2);
    let detail = store.detail(&first.paper_id).unwrap();
    assert!(detail.paper.saved);
    assert_eq!(detail.notes[0].text, "local only");
    assert_eq!(detail.activities.len(), 2);
    let replay = store
        .archive_batch(ArchiveRequest {
            request_id: "ui-request".into(),
            paper_ids: vec![first.paper_id.clone()],
        })
        .unwrap();
    assert_eq!(response, replay);
    // Producer retries from before setup stay idempotent after receipt rekeying.
    capture(&store, "legacy-one", paper(true, false, "Legacy"), 1);
    assert_eq!(store.detail(&first.paper_id).unwrap().activities.len(), 2);
    assert_eq!(store.sync_status().unwrap().unwrap().frontiers["mac"], 2);
    let origins = policy().origins;
    let auth = auth(&origins);
    assert_eq!(
        sync::export(&store, &auth, "mac", 0, 50).unwrap_err(),
        Error::Unauthorized
    );
    let mut enabled = policy();
    enabled.sharing_enabled = true;
    store.update_sync_policy(enabled).unwrap();
    let page = sync::export(&store, &auth, "mac", 0, 50).unwrap();
    let target_dir = tempfile::tempdir().unwrap();
    let target = setup(target_dir.path(), "lab");
    sync::ingest(&target, &auth, &page).unwrap();
    let target_detail = target.detail(&detail.paper.paper_id).unwrap();
    assert!(!target_detail.paper.saved);
    assert!(target_detail.notes.is_empty());
    assert_eq!(target_detail.activities.len(), 2);
    drop(store);
    let store = LibraryStore::open(dir.path()).unwrap();
    assert_eq!(store.sync_status().unwrap().unwrap().frontiers["mac"], 2);
    assert!(store.detail(&first.paper_id).unwrap().paper.saved);
}

#[test]
fn three_real_stores_converge_under_alias_bridging_and_different_arrival_orders() {
    let da = tempfile::tempdir().unwrap();
    let db = tempfile::tempdir().unwrap();
    let dc = tempfile::tempdir().unwrap();
    let a = setup(da.path(), "mac");
    let b = setup(db.path(), "lab");
    let c = setup(dc.path(), "third");
    let mut old = paper(true, false, "Old");
    old.venue = Some("old venue".into());
    let first_a = capture(&a, "same-producer-id", old, 100);
    let mut newer = paper(false, true, "Newest title");
    newer.authors.clear();
    let first_b = capture(&b, "same-producer-id", newer, 200);
    let mut bridge = paper(true, true, "Bridge");
    bridge.venue = Some("middle venue".into());
    capture(&c, "bridge", bridge, 150);
    let origins = policy().origins;
    let auth = auth(&origins);
    let pa = sync::export(&a, &auth, "mac", 0, 50).unwrap();
    let pb = sync::export(&b, &auth, "lab", 0, 50).unwrap();
    let pc = sync::export(&c, &auth, "third", 0, 50).unwrap();
    for (store, pages) in [(&a, [&pc, &pb]), (&b, [&pa, &pc]), (&c, [&pb, &pa])] {
        for page in pages {
            sync::ingest(store, &auth, page).unwrap();
        }
    }
    assert_eq!(view(&a), view(&b));
    assert_eq!(view(&b), view(&c));
    let summary = a.list("", false, 50, None).unwrap().papers.remove(0);
    assert_eq!(summary.title, "Newest title");
    assert_eq!(summary.venue.as_deref(), Some("middle venue"));
    assert_eq!(summary.authors, ["Ada"]);
    assert_eq!(summary.last_activity_at_unix_ms, 200);
    assert_eq!(
        a.detail(&first_a.paper_id).unwrap().paper.paper_id,
        summary.paper_id
    );
    assert_eq!(
        b.detail(&first_b.paper_id).unwrap().paper.paper_id,
        summary.paper_id
    );
    let activities = a.detail(&summary.paper_id).unwrap().activities;
    assert_eq!(activities.len(), 3);
    assert_eq!(
        activities
            .iter()
            .filter_map(|a| a.origin_node_id.clone())
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["mac".into(), "lab".into(), "third".into()])
    );
    for store in [&a, &b, &c] {
        for page in [&pa, &pb, &pc] {
            assert_eq!(sync::ingest(store, &auth, page).unwrap().applied, 0);
        }
        let state = store.sync_status().unwrap().unwrap();
        for origin in ["mac", "lab", "third"] {
            assert_eq!(state.frontiers[origin], 1);
        }
    }
    drop((a, b, c));
    let a = LibraryStore::open(da.path()).unwrap();
    let b = LibraryStore::open(db.path()).unwrap();
    let c = LibraryStore::open(dc.path()).unwrap();
    assert_eq!(view(&a), view(&b));
    assert_eq!(view(&b), view(&c));
}

#[test]
fn equal_timestamps_have_a_total_order_and_older_partial_metadata_cannot_erase() {
    let da = tempfile::tempdir().unwrap();
    let db = tempfile::tempdir().unwrap();
    let a = setup(da.path(), "mac");
    let b = setup(db.path(), "lab");
    capture(&a, "tie", paper(true, false, "Alpha"), 42);
    capture(&b, "tie", paper(true, false, "Beta"), 42);
    let origins = policy().origins;
    let auth = auth(&origins);
    let pa = sync::export(&a, &auth, "mac", 0, 50).unwrap();
    let pb = sync::export(&b, &auth, "lab", 0, 50).unwrap();
    sync::ingest(&a, &auth, &pb).unwrap();
    sync::ingest(&b, &auth, &pa).unwrap();
    assert_eq!(view(&a), view(&b));
    let expected = if pa.events[0].receipt_key() > pb.events[0].receipt_key() {
        "Alpha"
    } else {
        "Beta"
    };
    assert_eq!(
        a.list("", false, 50, None).unwrap().papers[0].title,
        expected
    );
    capture(&a, "late-old", paper(true, false, "Too old"), 1);
    sync::ingest(&b, &auth, &sync::export(&a, &auth, "mac", 1, 50).unwrap()).unwrap();
    assert_eq!(view(&a), view(&b));
    assert_eq!(
        a.list("", false, 50, None).unwrap().papers[0].title,
        expected
    );
}

#[test]
fn invalid_suffix_rolls_back_real_projection_and_journal_as_one_snapshot() {
    let da = tempfile::tempdir().unwrap();
    let db = tempfile::tempdir().unwrap();
    let a = setup(da.path(), "mac");
    let b = setup(db.path(), "lab");
    capture(&a, "one", paper(true, false, "One"), 1);
    capture(&a, "two", paper(true, false, "Two"), 2);
    let origins = policy().origins;
    let auth = auth(&origins);
    let mut page = sync::export(&a, &auth, "mac", 0, 50).unwrap();
    page.events[1].event_id.clear();
    let before = snapshot(db.path());
    assert_eq!(sync::ingest(&b, &auth, &page).unwrap_err(), Error::Invalid);
    assert_eq!(snapshot(db.path()), before);
    assert!(b.list("", false, 50, None).unwrap().papers.is_empty());
    assert!(
        !b.sync_status()
            .unwrap()
            .unwrap()
            .frontiers
            .contains_key("mac")
    );
    let page = sync::export(&a, &auth, "mac", 0, 50).unwrap();
    assert_eq!(sync::ingest(&b, &auth, &page).unwrap().applied, 2);
    assert_eq!(sync::ingest(&b, &auth, &page).unwrap().applied, 0);
    drop(b);
    let b = LibraryStore::open(db.path()).unwrap();
    assert_eq!(view(&a), view(&b));
}

#[test]
fn real_precommit_io_failure_does_not_ack_or_skip_a_local_or_remote_sequence() {
    let da = tempfile::tempdir().unwrap();
    let db = tempfile::tempdir().unwrap();
    let a = setup(da.path(), "mac");
    let b = setup(db.path(), "lab");
    let before = snapshot(da.path());
    fs::create_dir(da.path().join("library-v1.pending")).unwrap();
    assert_eq!(
        a.capture_activity(input("retry", paper(true, false, "Retry"), 1))
            .unwrap_err()
            .0,
        "library_unavailable"
    );
    assert_eq!(snapshot(da.path()), before);
    fs::remove_dir(da.path().join("library-v1.pending")).unwrap();
    capture(&a, "retry", paper(true, false, "Retry"), 1);
    let origins = policy().origins;
    let auth = auth(&origins);
    let page = sync::export(&a, &auth, "mac", 0, 50).unwrap();
    assert_eq!(page.events[0].sequence, 1);
    let before = snapshot(db.path());
    fs::create_dir(db.path().join("library-v1.pending")).unwrap();
    assert_eq!(
        sync::ingest(&b, &auth, &page).unwrap_err(),
        Error::Unavailable
    );
    assert_eq!(snapshot(db.path()), before);
    fs::remove_dir(db.path().join("library-v1.pending")).unwrap();
    assert_eq!(sync::ingest(&b, &auth, &page).unwrap().applied, 1);
    assert_eq!(sync::ingest(&b, &auth, &page).unwrap().applied, 0);
    drop(b);
    let b = LibraryStore::open(db.path()).unwrap();
    assert_eq!(view(&a), view(&b));
}

#[test]
fn local_archive_stays_local_and_remote_archive_is_atomically_gated() {
    let da = tempfile::tempdir().unwrap();
    let db = tempfile::tempdir().unwrap();
    let a = setup(da.path(), "mac");
    let b = setup(db.path(), "lab");
    let p = capture(&a, "one", paper(true, false, "One"), 1);
    let response = a
        .archive_batch(ArchiveRequest {
            request_id: "save".into(),
            paper_ids: vec![p.paper_id.clone(), "missing".into()],
        })
        .unwrap();
    assert_eq!(response.results[0].status, ArchiveStatus::Saved);
    assert_eq!(response.results[1].status, ArchiveStatus::Failed);
    assert_eq!(a.sync_status().unwrap().unwrap().frontiers["mac"], 1);
    let origins = policy().origins;
    let auth = auth(&origins);
    let mut page = sync::export(&a, &auth, "mac", 0, 50).unwrap();
    let mut archive = page.events[0].clone();
    archive.sequence = 2;
    archive.event_id = "archive".into();
    archive.mutation = Mutation::Archive {
        request_id: "save".into(),
        paper_ids: vec![p.paper_id.clone()],
    };
    page.events.push(archive);
    page.next = 2;
    page.through = 2;
    let before = snapshot(db.path());
    assert_eq!(
        sync::ingest(&b, &auth, &page).unwrap_err(),
        Error::Unsupported
    );
    assert_eq!(snapshot(db.path()), before);
    assert_eq!(
        sync::append_local(
            &a,
            "mac",
            "no-archive-sync",
            Mutation::Archive {
                request_id: "save".into(),
                paper_ids: vec![p.paper_id.clone()]
            }
        )
        .unwrap_err(),
        Error::Unsupported
    );
    sync::ingest(&b, &auth, &sync::export(&a, &auth, "mac", 0, 50).unwrap()).unwrap();
    assert!(a.detail(&p.paper_id).unwrap().paper.saved);
    assert!(!b.detail(&p.paper_id).unwrap().paper.saved);
    capture(&a, "later", paper(true, false, "Later"), 2);
    assert!(a.detail(&p.paper_id).unwrap().paper.saved);
    assert_eq!(
        a.archive_batch(ArchiveRequest {
            request_id: "save".into(),
            paper_ids: vec![p.paper_id, "missing".into()]
        })
        .unwrap(),
        response
    );
}

#[test]
fn provisioned_identity_survives_reopen_and_policy_revocation_uses_durable_epochs() {
    let dir = tempfile::tempdir().unwrap();
    let store = setup(dir.path(), "mac");
    capture(&store, "one", paper(true, false, "One"), 1);
    let origins = policy().origins;
    let mut auth = auth(&origins);
    let page = sync::export(&store, &auth, "mac", 0, 50).unwrap();
    let mut revoked = store.sync_status().unwrap().unwrap().policy;
    revoked.approved_peers.clear();
    store.update_sync_policy(revoked.clone()).unwrap();
    drop(store);
    let store = LibraryStore::open(dir.path()).unwrap();
    store.provision_sync(policy(), "mac".into()).unwrap(); // Cannot reset a revoked policy.
    assert_eq!(
        sync::ingest(&store, &auth, &page).unwrap_err(),
        Error::Unauthorized
    );
    revoked.approved_peers.insert("transport-peer".into(), 1);
    assert_eq!(
        store.update_sync_policy(revoked.clone()).unwrap_err(),
        Error::Conflict
    );
    revoked.approved_peers.insert("transport-peer".into(), 2);
    store.update_sync_policy(revoked).unwrap();
    assert_eq!(
        sync::export(&store, &auth, "mac", 0, 50).unwrap_err(),
        Error::Unauthorized
    );
    auth.epoch = 2;
    assert_eq!(
        sync::export(&store, &auth, "mac", 0, 50)
            .unwrap()
            .events
            .len(),
        1
    );
    auth.now = 100;
    assert_eq!(
        sync::ingest(&store, &auth, &page).unwrap_err(),
        Error::Unauthorized
    );
    let mut other = policy();
    other.library_id = "different".into();
    assert_eq!(
        store.provision_sync(other, "mac".into()).unwrap_err(),
        Error::Conflict
    );
    assert_eq!(
        store.provision_sync(policy(), "lab".into()).unwrap_err(),
        Error::Conflict
    );
}

#[test]
fn interrupted_bounded_restore_continues_after_reopen_and_local_capture_while_disabled() {
    let da = tempfile::tempdir().unwrap();
    let db = tempfile::tempdir().unwrap();
    let a = setup(da.path(), "mac");
    let b = setup(db.path(), "lab");
    let mut disabled = a.sync_status().unwrap().unwrap().policy;
    disabled.sharing_enabled = false;
    a.update_sync_policy(disabled).unwrap();
    for i in 0..7 {
        capture(
            &a,
            &format!("event-{i}"),
            paper(true, false, &format!("Title {i}")),
            i,
        );
    }
    assert_eq!(a.sync_status().unwrap().unwrap().frontiers["mac"], 7);
    let mut enabled = a.sync_status().unwrap().unwrap().policy;
    enabled.sharing_enabled = true;
    a.update_sync_policy(enabled).unwrap();
    let origins = policy().origins;
    let auth = auth(&origins);
    let first = sync::export(&a, &auth, "mac", 0, 2).unwrap();
    sync::ingest(&b, &auth, &first).unwrap();
    drop(b);
    let b = LibraryStore::open(db.path()).unwrap();
    let mut cursor = b.sync_status().unwrap().unwrap().frontiers["mac"];
    while cursor < 7 {
        let page = sync::export(&a, &auth, "mac", cursor, 2).unwrap();
        assert!(page.events.len() <= 2);
        assert!(serde_json::to_vec(&page).unwrap().len() <= sync::MAX_PAGE_BYTES);
        cursor = sync::ingest(&b, &auth, &page).unwrap().cursor;
    }
    assert_eq!(view(&a), view(&b));
}

#[test]
fn incomplete_legacy_history_and_corrupted_journal_fail_closed_without_replacing_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(dir.path()).unwrap();
    capture(&store, "one", paper(true, false, "One"), 1);
    let mut value: serde_json::Value = serde_json::from_slice(&snapshot(dir.path())).unwrap();
    value["events"] = serde_json::json!({});
    fs::write(
        dir.path().join("library-v1.json"),
        serde_json::to_vec(&value).unwrap(),
    )
    .unwrap();
    let before = snapshot(dir.path());
    assert_eq!(
        store.provision_sync(policy(), "mac".into()).unwrap_err(),
        Error::Corrupt
    );
    assert_eq!(snapshot(dir.path()), before);
    let valid_dir = tempfile::tempdir().unwrap();
    let valid = setup(valid_dir.path(), "mac");
    capture(&valid, "one", paper(true, false, "One"), 1);
    let mut value: serde_json::Value = serde_json::from_slice(&snapshot(valid_dir.path())).unwrap();
    value["sync"]["state"]["journals"]["mac"][0]["sequence"] = 3.into();
    fs::write(
        valid_dir.path().join("library-v1.json"),
        serde_json::to_vec(&value).unwrap(),
    )
    .unwrap();
    let before = snapshot(valid_dir.path());
    assert!(LibraryStore::open(valid_dir.path()).is_err());
    assert_eq!(snapshot(valid_dir.path()), before);
}

#[test]
fn revoked_origin_history_survives_but_new_pages_and_duplicate_relay_are_denied() {
    let da = tempfile::tempdir().unwrap();
    let db = tempfile::tempdir().unwrap();
    let a = setup(da.path(), "mac");
    let b = setup(db.path(), "lab");
    let p = capture(&a, "one", paper(true, false, "One"), 1);
    let origins = policy().origins;
    let auth = auth(&origins);
    let page = sync::export(&a, &auth, "mac", 0, 50).unwrap();
    sync::ingest(&b, &auth, &page).unwrap();
    let mut revoked = b.sync_status().unwrap().unwrap().policy;
    revoked.origins.remove("mac");
    b.update_sync_policy(revoked).unwrap();
    drop(b);
    let b = LibraryStore::open(db.path()).unwrap();
    assert_eq!(b.detail(&p.paper_id).unwrap().paper.title, "One");
    assert_eq!(
        sync::ingest(&b, &auth, &page).unwrap_err(),
        Error::Unauthorized
    );
    assert_eq!(
        sync::export(&b, &auth, "mac", 0, 50).unwrap_err(),
        Error::Unauthorized
    );
    assert_eq!(b.sync_status().unwrap().unwrap().frontiers["mac"], 1);
}

#[test]
fn oversized_legacy_event_cannot_partially_provision_or_drop_captures() {
    let dir = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(dir.path()).unwrap();
    capture(&store, "one", paper(true, false, "One"), 1);
    let mut large = paper(true, false, "Valid local but too large for sync");
    large.authors = vec!["x".repeat(500); 100];
    capture(&store, "two", large, 2);
    let before = snapshot(dir.path());
    assert_eq!(
        store.provision_sync(policy(), "mac".into()).unwrap_err(),
        Error::Invalid
    );
    assert_eq!(snapshot(dir.path()), before);
    assert!(store.sync_status().unwrap().is_none());
    let id = store.list("", false, 50, None).unwrap().papers[0]
        .paper_id
        .clone();
    assert_eq!(store.detail(&id).unwrap().activities.len(), 2);
}

#[test]
fn actual_os_lock_serializes_independent_handles_and_sequences_are_gap_free() {
    let dir = tempfile::tempdir().unwrap();
    let store = setup(dir.path(), "mac");
    let second = LibraryStore::open(dir.path()).unwrap();
    let t = std::thread::spawn(move || {
        for i in 0..8 {
            capture(&second, &format!("b-{i}"), paper(true, false, "B"), i);
        }
    });
    for i in 0..8 {
        capture(&store, &format!("a-{i}"), paper(true, false, "A"), i);
    }
    t.join().unwrap();
    let origins = policy().origins;
    let auth = auth(&origins);
    let page = sync::export(&store, &auth, "mac", 0, 50).unwrap();
    assert_eq!(page.events.len(), 16);
    for (i, event) in page.events.iter().enumerate() {
        assert_eq!(event.sequence, i as u64 + 1);
    }
    assert_eq!(store.list("", false, 50, None).unwrap().papers.len(), 1);
    let id = &store.list("", false, 50, None).unwrap().papers[0].paper_id;
    assert_eq!(store.detail(id).unwrap().activities.len(), 16);
}
