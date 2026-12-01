#[path = "../src/library/mod.rs"]
mod library;
use library::*;
#[path = "../src/library/references/mod.rs"]
mod references;
use references::*;

fn reference() -> ReferenceOccurrence {
    ReferenceOccurrence {
        source_paper_version_id: "source-v2".into(),
        citation_key: "12".into(),
        raw_text: "[12] A shared title".into(),
        page_index: Some(4),
        title: Some("A shared title".into()),
        authors: vec!["Ada".into()],
        year: Some("2024".into()),
        doi: None,
        arxiv_id: None,
    }
}
fn capture(store: &LibraryStore, id: &str, doi: &str, arxiv: Option<&str>) -> PaperSummary {
    store
        .capture_activity(
            ValidatedActivity::new(
                id.into(),
                ToolPaper {
                    title: "A shared title".into(),
                    authors: vec!["Ada".into()],
                    arxiv_id: arxiv.map(str::to_owned),
                    doi: Some(doi.into()),
                    published_at: Some("2024-01-01".into()),
                    venue: None,
                    source_url: None,
                },
                ActivityKind::Discovered,
                None,
                None,
                1,
            )
            .unwrap(),
        )
        .unwrap()
}
#[test]
fn exact_normalized_identifiers_and_lookup_does_not_mutate_store() {
    let temp = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(temp.path()).unwrap();
    let paper = capture(&store, "one", "10.1234/ABC", Some("2401.12345v1"));
    // A substring hit must not become a false exact match.
    capture(&store, "two", "10.1234/ABC-extra", None);
    let before = std::fs::read(temp.path().join("library-v1.json")).unwrap();
    let mut r = reference();
    r.doi = Some("https://doi.org/10.1234/ABC".into());
    let result = resolve_reference(&store, &r);
    assert_eq!(result.status, ResolutionStatus::Found);
    assert_eq!(
        result.target_paper_id.as_deref(),
        Some(paper.paper_id.as_str())
    );
    assert_eq!(result.candidates[0].evidence, vec![MatchEvidence::ExactDoi]);
    r.doi = None;
    r.arxiv_id = Some("arXiv:2401.12345v9".into());
    assert_eq!(
        resolve_reference(&store, &r).target_paper_id,
        Some(paper.paper_id)
    );
    assert_eq!(
        before,
        std::fs::read(temp.path().join("library-v1.json")).unwrap()
    );
}
#[test]
fn title_only_is_possible_even_when_unique_and_conflicting_ids_never_link() {
    let temp = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(temp.path()).unwrap();
    capture(&store, "one", "10.1234/one", Some("2401.12345"));
    let mut r = reference();
    let unique = resolve_reference(&store, &r);
    assert_eq!(unique.status, ResolutionStatus::Ambiguous);
    assert_eq!(
        unique.candidates[0].evidence,
        vec![MatchEvidence::PossibleMetadata]
    );
    assert!(unique.target_paper_id.is_none());
    capture(&store, "two", "10.1234/two", Some("2401.12346"));
    assert_eq!(resolve_reference(&store, &r).candidates.len(), 2);
    r.doi = Some("10.1234/one".into());
    r.arxiv_id = Some("2401.12346".into());
    let conflicting = resolve_reference(&store, &r);
    assert_eq!(conflicting.status, ResolutionStatus::Ambiguous);
    assert!(conflicting.target_paper_id.is_none());
}
#[test]
fn absence_unavailability_and_malformed_extractions_are_distinct() {
    let temp = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(temp.path()).unwrap();
    assert_eq!(
        resolve_reference(&store, &reference()).status,
        ResolutionStatus::NotFound
    );
    for bad in ["../../10.1234/a", "not-a-doi", "10.1234/a b", ""] {
        let mut r = reference();
        r.doi = Some(bad.into());
        let result = resolve_reference(&store, &r);
        assert_eq!(result.status, ResolutionStatus::Unavailable);
        assert_eq!(result.reason, "invalid_identifier");
    }
    for bad in ["2400.12345", "2401.12345v0", "https://evil.test/2401.12345"] {
        let mut r = reference();
        r.arxiv_id = Some(bad.into());
        assert_eq!(
            resolve_reference(&store, &r).status,
            ResolutionStatus::Unavailable
        );
    }
    let mut raw_only = reference();
    raw_only.title = None;
    raw_only.authors.clear();
    assert_eq!(
        resolve_reference(&store, &raw_only).reason,
        "insufficient_metadata"
    );
    std::fs::write(temp.path().join("library-v1.json"), "invalid").unwrap();
    let result = resolve_reference(&store, &reference());
    assert_eq!(result.status, ResolutionStatus::Unavailable);
    assert_eq!(result.reason, "library_unavailable");
    assert!(result.candidates.is_empty());
}
#[test]
fn exact_lookup_scans_beyond_first_page() {
    let temp = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(temp.path()).unwrap();
    for i in 0..51 {
        capture(
            &store,
            &format!("event-{i}"),
            &format!("10.1234/paper-{i}"),
            None,
        );
    }
    let papers = store.list("", false, 50, None).unwrap();
    let last = store
        .list("", false, 50, papers.next_cursor.as_deref())
        .unwrap()
        .papers
        .remove(0);
    let mut r = reference();
    r.doi = last.doi.clone();
    assert_eq!(
        resolve_reference(&store, &r).target_paper_id,
        Some(last.paper_id)
    );
}
