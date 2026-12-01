// Path inclusion keeps this isolated module testable before coordinator registration in lib.rs.
#[path = "../src/library/mod.rs"]
mod library;
use library::*;

fn metadata(arxiv: Option<&str>, doi: Option<&str>) -> ToolPaper {
    ToolPaper {
        title: "A Paper".into(),
        authors: vec!["Ada Example".into()],
        arxiv_id: arxiv.map(str::to_owned),
        doi: doi.map(str::to_owned),
        published_at: None,
        venue: None,
        source_url: Some("https://arxiv.org/abs/2401.12345".into()),
    }
}
fn event(id: &str, metadata: ToolPaper, at: u64) -> ValidatedActivity {
    ValidatedActivity::new(
        id.into(),
        metadata,
        ActivityKind::Discovered,
        Some("chat-1".into()),
        Some("message-1".into()),
        at,
    )
    .unwrap()
}
fn request(id: &str, papers: &[&str]) -> ArchiveRequest {
    ArchiveRequest {
        request_id: id.into(),
        paper_ids: papers.iter().map(|s| (*s).into()).collect(),
    }
}

#[test]
fn identifiers_validation_and_metadata_merge() {
    assert_eq!(
        normalize_arxiv_id("arXiv:2401.12345v2").unwrap(),
        "2401.12345"
    );
    for bad in [
        "../../2401.12345",
        "2400.12345",
        "2401.12345v0",
        "2401.12345v",
        "https://arxiv.org/abs/2401.12345",
    ] {
        assert!(normalize_arxiv_id(bad).is_err());
    }
    assert_eq!(
        normalize_doi("https://doi.org/10.1234/ABC").unwrap(),
        "10.1234/abc"
    );
    assert!(normalize_doi("10.1234/no whitespace").is_err());
    let temp = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(temp.path()).unwrap();
    let first = store
        .capture_activity(event("one", metadata(Some("2401.12345v1"), None), 1))
        .unwrap();
    let mut richer = metadata(Some("2401.12345v2"), Some("10.1234/ABC"));
    richer.venue = Some("Venue".into());
    let second = store.capture_activity(event("two", richer, 2)).unwrap();
    assert_eq!(first.paper_id, second.paper_id);
    assert_eq!(second.venue.as_deref(), Some("Venue"));
    assert_eq!(
        store
            .list("10.1234/abc", false, 25, None)
            .unwrap()
            .papers
            .len(),
        1
    );
    assert_eq!(store.list("ada", false, 25, None).unwrap().papers.len(), 1);
    assert!(
        ValidatedActivity::new(
            "x".into(),
            metadata(None, None),
            ActivityKind::Cited,
            None,
            None,
            0
        )
        .is_err()
    );
}
#[test]
fn event_and_batch_idempotency_survive_restart_with_partial_outcomes() {
    let temp = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(temp.path()).unwrap();
    let input = event("event", metadata(Some("2401.12345"), None), 1);
    let paper = store.capture_activity(input.clone()).unwrap();
    store.capture_activity(input).unwrap();
    assert_eq!(store.detail(&paper.paper_id).unwrap().activities.len(), 1);
    assert_eq!(
        store
            .capture_activity(event("event", metadata(Some("2401.12345"), None), 2))
            .unwrap_err()
            .0,
        "event_conflict"
    );
    let req = request("batch", &[&paper.paper_id, "missing", &paper.paper_id]);
    let response = store.archive_batch(req.clone()).unwrap();
    assert_eq!(response.results.len(), 2);
    assert_eq!(response.results[0].status, ArchiveStatus::Saved);
    assert_eq!(response.results[1].status, ArchiveStatus::Failed);
    drop(store);
    let store = LibraryStore::open(temp.path()).unwrap();
    assert_eq!(store.archive_batch(req).unwrap(), response);
    assert_eq!(
        store
            .archive_batch(request("batch", &["missing", &paper.paper_id]))
            .unwrap_err()
            .0,
        "request_conflict"
    );
    assert_eq!(
        store
            .archive_batch(request("new", &[&paper.paper_id]))
            .unwrap()
            .results[0]
            .status,
        ArchiveStatus::AlreadySaved
    );
    assert_eq!(store.list("", true, 25, None).unwrap().papers.len(), 1);
    assert!(
        store
            .archive_batch(ArchiveRequest {
                request_id: "too-many".into(),
                paper_ids: vec!["missing".into(); 51]
            })
            .is_err()
    );
    assert!(store.archive_batch(request("empty", &[])).is_err());
}
#[test]
fn original_failure_remains_after_paper_arrives_and_pending_is_ignored() {
    let temp = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(temp.path()).unwrap();
    let other = tempfile::tempdir().unwrap();
    let preview = LibraryStore::open(other.path()).unwrap();
    let p = preview
        .capture_activity(event("one", metadata(Some("2401.12345"), None), 1))
        .unwrap();
    let request = request("early", &[&p.paper_id]);
    let receipt = store.archive_batch(request.clone()).unwrap();
    assert_eq!(receipt.results[0].status, ArchiveStatus::Failed);
    store
        .capture_activity(event("one", metadata(Some("2401.12345"), None), 1))
        .unwrap();
    std::fs::write(temp.path().join("library-v1.pending"), b"incomplete-write").unwrap();
    drop(store);
    let store = LibraryStore::open(temp.path()).unwrap();
    assert_eq!(store.archive_batch(request).unwrap(), receipt);
    assert!(!store.detail(&p.paper_id).unwrap().paper.saved);
}
#[test]
fn bridging_aliases_preserves_old_ids_saved_state_and_receipts() {
    let temp = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(temp.path()).unwrap();
    let a = store
        .capture_activity(event("a", metadata(Some("2401.12345"), None), 1))
        .unwrap();
    let b = store
        .capture_activity(event("b", metadata(None, Some("10.1234/abc")), 2))
        .unwrap();
    let receipt = store
        .archive_batch(request("archive", &[&b.paper_id]))
        .unwrap();
    store
        .capture_activity(event(
            "bridge",
            metadata(Some("2401.12345"), Some("10.1234/abc")),
            3,
        ))
        .unwrap();
    assert_eq!(store.list("", false, 50, None).unwrap().papers.len(), 1);
    assert!(store.detail(&a.paper_id).unwrap().paper.saved);
    assert_eq!(store.detail(&b.paper_id).unwrap().activities.len(), 3);
    assert_eq!(
        store
            .archive_batch(request("archive", &[&b.paper_id]))
            .unwrap(),
        receipt
    );
    assert!(
        store
            .capture_activity(event("b", metadata(None, Some("10.1234/abc")), 2))
            .is_ok()
    );
}
#[test]
fn paging_bounds_unknown_cursor_and_schema_safety() {
    let temp = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(temp.path()).unwrap();
    for (i, id) in ["2401.00001", "2401.00002", "2401.00003"]
        .iter()
        .enumerate()
    {
        store
            .capture_activity(event(&format!("e{i}"), metadata(Some(id), None), i as u64))
            .unwrap();
    }
    let page = store.list("", false, 2, None).unwrap();
    assert_eq!(page.papers.len(), 2);
    let next = store
        .list("", false, 2, page.next_cursor.as_deref())
        .unwrap();
    assert_eq!(next.papers.len(), 1);
    assert!(next.next_cursor.is_none());
    assert_eq!(
        store.list("", false, 2, Some("nonsense")).unwrap_err().0,
        "invalid_cursor"
    );
    assert!(store.list("", false, 0, None).is_err());
    assert!(store.list("", false, 51, None).is_err());
    assert_eq!(store.detail("missing").unwrap_err().0, "paper_not_found");
    std::fs::write(
        temp.path().join("library-v1.json"),
        br#"{"schema":2,"papers":{},"aliases":{},"redirects":{},"events":{},"batches":{}}"#,
    )
    .unwrap();
    assert!(LibraryStore::open(temp.path()).is_err());
    std::fs::write(temp.path().join("library-v1.json"), b"broken").unwrap();
    assert!(LibraryStore::open(temp.path()).is_err());
}
#[test]
fn independent_handles_serialize_and_detail_is_bounded() {
    let temp = tempfile::tempdir().unwrap();
    let a = LibraryStore::open(temp.path()).unwrap();
    let b = LibraryStore::open(temp.path()).unwrap();
    let thread = std::thread::spawn(move || {
        for i in 0..110 {
            a.capture_activity(event(
                &format!("a{i}"),
                metadata(Some("2401.12345"), None),
                i,
            ))
            .unwrap();
        }
    });
    for i in 0..110 {
        b.capture_activity(event(
            &format!("b{i}"),
            metadata(Some("2401.12345"), None),
            i,
        ))
        .unwrap();
    }
    thread.join().unwrap();
    let p = b.list("", false, 25, None).unwrap().papers.remove(0);
    let detail = b.detail(&p.paper_id).unwrap();
    assert_eq!(detail.activities.len(), DETAIL_LIMIT);
    assert!(detail.notes.is_empty());
}
#[tokio::test]
async fn route_contract_and_stable_errors() {
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;
    let temp = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(temp.path()).unwrap();
    let paper = store
        .capture_activity(event("one", metadata(Some("2401.12345"), None), 1))
        .unwrap();
    let app = router(store);
    for (uri, status, error) in [
        (
            "/api/library/papers?state=invalid",
            StatusCode::BAD_REQUEST,
            "invalid_state",
        ),
        (
            "/api/library/papers?limit=no",
            StatusCode::BAD_REQUEST,
            "invalid_query",
        ),
        (
            "/api/library/papers?cursor=bogus",
            StatusCode::BAD_REQUEST,
            "invalid_cursor",
        ),
        (
            "/api/library/papers/missing",
            StatusCode::NOT_FOUND,
            "paper_not_found",
        ),
    ] {
        let res = app
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), status);
        let body: serde_json::Value =
            serde_json::from_slice(&to_bytes(res.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(body["error"], error);
    }
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/library/papers")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body: serde_json::Value =
        serde_json::from_slice(&to_bytes(res.into_body(), 16384).await.unwrap()).unwrap();
    assert_eq!(body["papers"][0]["paperId"], paper.paper_id);
    assert!(body["nextCursor"].is_null());
    let archive_body = serde_json::to_vec(
        &serde_json::json!({"requestId":"http-batch","paperIds":[paper.paper_id,"missing"]}),
    )
    .unwrap();
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/library/archive-batches")
                .header("content-type", "application/json")
                .body(Body::from(archive_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body: serde_json::Value =
        serde_json::from_slice(&to_bytes(res.into_body(), 16384).await.unwrap()).unwrap();
    assert_eq!(body["results"][0]["status"], "saved");
    assert_eq!(body["results"][1]["status"], "failed");
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/library/archive-batches")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"requestId":"http-batch","paperIds":["different"]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/library/archive-batches")
                .header("content-type", "application/json")
                .body(Body::from("{bad}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}
