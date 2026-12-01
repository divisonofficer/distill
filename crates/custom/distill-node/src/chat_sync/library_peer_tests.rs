use super::*;
use crate::library::{ActivityKind, ToolPaper, ValidatedActivity};
use axum::{body::Body, http::Request};
use tower::ServiceExt as _;

#[tokio::test]
async fn paired_pull_requires_separate_consent_and_commits_only_once() {
    let temp = tempfile::tempdir().unwrap();
    let a = Store::open(&temp.path().join("a-chat")).unwrap();
    let b = Store::open(&temp.path().join("b-chat")).unwrap();
    let ai = a.identity();
    let bi = b.identity();
    let a = PeerSync::empty(a).unwrap();
    let b = PeerSync::empty(b).unwrap();
    let la = LibraryStore::open(temp.path().join("a-library")).unwrap();
    let lb = LibraryStore::open(temp.path().join("b-library")).unwrap();
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/api/chat-sync", socket.local_addr().unwrap());
    let ab = "a-to-b-0000000000000000000000000000";
    let ba = "b-to-a-0000000000000000000000000000";
    a.replace_peers(vec![PeerConfig {
        node_id: bi.node_id.clone(),
        public_key: bi.public_key,
        incoming_token: ba.into(),
        outgoing_url: url.clone(),
        outgoing_token: ab.into(),
    }])
    .unwrap();
    b.replace_peers(vec![PeerConfig {
        node_id: ai.node_id.clone(),
        public_key: ai.public_key,
        incoming_token: ab.into(),
        outgoing_url: url,
        outgoing_token: ba.into(),
    }])
    .unwrap();
    let (owner_a, _) = a.library_routes(la.clone());
    let (owner_b, peer_b) = b.library_routes(lb.clone());
    let configure = |peer: &str, enabled: bool| {
        Request::builder().method("PUT").uri("/api/library/sharing")
        .header("content-type", "application/json").body(Body::from(serde_json::json!({"libraryId":"test-library", "enabled":enabled, "approvedPeers":{(peer):1}}).to_string())).unwrap()
    };
    assert_eq!(
        owner_a
            .oneshot(configure(&bi.node_id, true))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    let server = tokio::spawn(async move {
        axum::serve(socket, peer_b).await.unwrap();
    });
    lb.capture_activity(
        ValidatedActivity::new(
            "test-event".into(),
            ToolPaper {
                title: "Demo paper".into(),
                authors: vec![],
                arxiv_id: Some("2401.12345".into()),
                doi: None,
                published_at: None,
                venue: None,
                source_url: None,
            },
            ActivityKind::Discovered,
            None,
            None,
            10,
        )
        .unwrap(),
    )
    .unwrap();
    a.pull_library_round(&la).await;
    assert!(la.list("", false, 10, None).unwrap().papers.is_empty());
    assert_eq!(
        owner_b
            .clone()
            .oneshot(configure(&ai.node_id, true))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    a.pull_library_round(&la).await;
    a.pull_library_round(&la).await;
    let papers = la.list("", false, 10, None).unwrap().papers;
    assert_eq!(papers.len(), 1);
    assert_eq!(la.detail(&papers[0].paper_id).unwrap().activities.len(), 1);
    assert_eq!(la.sync_status().unwrap().unwrap().frontiers[&bi.node_id], 1);
    assert_eq!(
        owner_b
            .oneshot(configure(&ai.node_id, false))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    let snapshot = a.snapshot();
    assert!(
        a.pull_library_page(&snapshot.peers[0], "test-library", 1, 1)
            .await
            .is_err()
    );
    server.abort();
}
