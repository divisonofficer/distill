//! Capture-only library pulls over the already-paired HTTPS peer channel.
use super::*;
use crate::library::sync as library;
use axum::{Json, routing::get};
use std::collections::BTreeSet;

#[cfg(test)]
#[path = "library_peer_tests.rs"]
mod tests;

const PATH: &str = "/api/library-peer/pull";
const MAX_PULL: usize = 1024;
// Authorization is locally minted and consumed synchronously under the peer
// lock. No timestamp or lease from the HTTP caller is trusted.
const REQUEST_NOW: u64 = 0;
const REQUEST_EXPIRES: u64 = 1;

#[derive(Clone)]
struct Service {
    peers: PeerSync,
    store: LibraryStore,
    permits: Arc<tokio::sync::Semaphore>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Sharing {
    library_id: String,
    enabled: bool,
    /// Same value on both directly approved hosts; increase after revocation.
    approved_peers: BTreeMap<String, u64>,
}

impl PeerSync {
    pub(crate) fn library_routes(&self, store: LibraryStore) -> (Router, Router) {
        let service = Service {
            peers: self.clone(),
            store,
            permits: Arc::new(tokio::sync::Semaphore::new(2)),
        };
        let owner = Router::new()
            .route("/api/library/sharing", get(status).put(configure))
            .layer(DefaultBodyLimit::max(4096))
            .with_state(service.clone());
        let peer = Router::new()
            .route(PATH, post(serve))
            .layer(DefaultBodyLimit::max(MAX_PULL))
            .with_state(service);
        (owner, peer)
    }

    pub(crate) async fn run_library_sync(
        &self,
        store: LibraryStore,
        mut shutdown: tokio::sync::watch::Receiver<bool>,
    ) {
        let mut timer = tokio::time::interval(SYNC_INTERVAL);
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = timer.tick() => {
                    tokio::select! {
                        _ = self.pull_library_round(&store) => {},
                        _ = shutdown.changed() => return,
                    }
                }
                _ = shutdown.changed() => return,
            }
        }
    }

    async fn pull_library_round(&self, store: &LibraryStore) {
        let local = store.clone();
        let Ok(Ok(Some(status))) = tokio::task::spawn_blocking(move || local.sync_status()).await
        else {
            return;
        };
        if !status.policy.sharing_enabled {
            return;
        }
        let local = store.clone();
        let notes_enabled = tokio::task::spawn_blocking(move || local.reader_note_sharing())
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or(false);
        let snapshot = self.snapshot();
        let mut changes = self.inner.changes.subscribe();
        if !Arc::ptr_eq(&snapshot, &self.snapshot()) {
            return;
        }
        for peer in &snapshot.peers {
            let Some(epoch) = status.policy.approved_peers.get(&peer.node_id).copied() else {
                continue;
            };
            let after = status.frontiers.get(&peer.node_id).copied().unwrap_or(0);
            let response = tokio::select! {
                biased;
                _ = changes.changed() => return,
                result = self.pull_library_page(peer, &status.policy.library_id, epoch, after) => result,
            };
            let Ok(page) = response else {
                continue;
            };
            if page.origin != peer.node_id || page.after != after {
                continue;
            }
            let notes = if notes_enabled {
                let local = store.clone();
                let id = peer.node_id.clone();
                let Ok(Ok(after)) =
                    tokio::task::spawn_blocking(move || local.reader_notes_cursor(&id)).await
                else {
                    continue;
                };
                let result = tokio::select! {
                    biased;
                    _ = changes.changed() => return,
                    result = self.pull_library_payload::<Vec<crate::library::notes::Memo>>(peer, &status.policy.library_id, epoch, after, true) => result,
                };
                result
                    .ok()
                    .filter(|rows| !rows.is_empty())
                    .map(|rows| (after, rows))
            } else {
                None
            };
            let local = store.clone();
            let peers = self.clone();
            let snapshot = snapshot.clone();
            let policy = status.policy.clone();
            let peer_id = peer.node_id.clone();
            let _ = tokio::task::spawn_blocking(move || {
                // Serialize the paired-peer check against revocation while committing the page.
                let current = peers
                    .inner
                    .snapshot
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if !Arc::ptr_eq(&snapshot, &current) {
                    return Err(library::Error::Unauthorized);
                }
                let origins = BTreeSet::from([peer_id.clone()]);
                if let Some((after, rows)) = notes {
                    let _ =
                        local.ingest_reader_notes(&policy.library_id, &peer_id, epoch, after, rows);
                }
                library::ingest(
                    &local,
                    &library::Authorization {
                        owner: &policy.owner,
                        library_id: &policy.library_id,
                        peer: &peer_id,
                        allowed_origins: &origins,
                        epoch,
                        now: REQUEST_NOW,
                        expires_at: REQUEST_EXPIRES,
                    },
                    &page,
                )
            })
            .await;
        }
    }

    async fn pull_library_page(
        &self,
        peer: &Peer,
        library_id: &str,
        epoch: u64,
        after: u64,
    ) -> Result<library::Page> {
        self.pull_library_payload(peer, library_id, epoch, after, false)
            .await
    }

    async fn pull_library_payload<T: serde::de::DeserializeOwned>(
        &self,
        peer: &Peer,
        library_id: &str,
        epoch: u64,
        after: u64,
        notes: bool,
    ) -> Result<T> {
        let mut url = peer.outgoing_url.clone();
        url.set_path(PATH);
        let response = self
            .inner
            .client
            .post(url)
            .bearer_auth(&peer.outgoing_token)
            .header("x-postudio-library", library_id)
            .header("x-postudio-library-epoch", epoch.to_string())
            .header(
                "x-postudio-library-content",
                if notes {
                    "reader_notes_v1"
                } else {
                    "captures_v1"
                },
            )
            .timeout(PEER_TIMEOUT)
            .json(&serde_json::json!({"after":after,"limit":library::MAX_EVENTS}))
            .send()
            .await?;
        if response.status() != StatusCode::OK {
            bail!("library peer pull failed");
        }
        let mut bytes = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            if bytes.len().saturating_add(chunk.len()) > library::MAX_PAGE_BYTES {
                bail!("oversized library page");
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(serde_json::from_slice(&bytes)?)
    }
}

async fn status(State(service): State<Service>) -> Response {
    match tokio::task::spawn_blocking(move || service.store.sync_status()).await {
        Ok(Ok(Some(s))) => Json(serde_json::json!({"libraryId":s.policy.library_id,"enabled":s.policy.sharing_enabled,"approvedPeers":s.policy.approved_peers,"localOrigin":s.local_origin,"frontiers":s.frontiers,"scope":"captures_only"})).into_response(),
        Ok(Ok(None)) => Json(serde_json::json!({"enabled":false,"scope":"captures_only"})).into_response(),
        _ => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

async fn configure(State(service): State<Service>, Json(request): Json<Sharing>) -> Response {
    let result = tokio::task::spawn_blocking(move || {
        let snapshot = service.peers.snapshot();
        if request.approved_peers.len() > 16
            || request
                .approved_peers
                .keys()
                .any(|id| !snapshot.peers.iter().any(|p| p.node_id == *id))
        {
            return Err(library::Error::Invalid);
        }
        let local = service.peers.inner.store.identity().node_id;
        let origins = request
            .approved_peers
            .keys()
            .cloned()
            .chain([local.clone()])
            .collect();
        let mut policy = library::Policy {
            owner: request.library_id.clone(),
            library_id: request.library_id,
            sharing_enabled: request.enabled,
            approved_peers: request.approved_peers,
            origins,
        };
        if service.store.sync_status()?.is_none() {
            let enabled = policy.sharing_enabled;
            policy.sharing_enabled = false;
            service.store.provision_sync(policy.clone(), local)?;
            policy.sharing_enabled = enabled;
        }
        service.store.update_sync_policy(policy)
    })
    .await;
    match result {
        Ok(Ok(())) => StatusCode::NO_CONTENT,
        Ok(Err(library::Error::Conflict)) => StatusCode::CONFLICT,
        Ok(Err(library::Error::Invalid)) => StatusCode::BAD_REQUEST,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    }
    .into_response()
}

async fn serve(State(service): State<Service>, headers: HeaderMap, body: Bytes) -> Response {
    if headers.contains_key(ORIGIN) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(permit) = service.permits.clone().try_acquire_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let result = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let current = service
            .peers
            .inner
            .snapshot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let peer =
            PeerSync::authenticated_peer(&current, &headers).ok_or(library::Error::Unauthorized)?;
        let status = service
            .store
            .sync_status()?
            .ok_or(library::Error::Unauthorized)?;
        let library_id = headers
            .get("x-postudio-library")
            .and_then(|v| v.to_str().ok())
            .ok_or(library::Error::Unauthorized)?;
        let epoch = headers
            .get("x-postudio-library-epoch")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
            .ok_or(library::Error::Unauthorized)?;
        if headers
            .get("x-postudio-library-content")
            .is_some_and(|v| v == "reader_notes_v1")
        {
            let after = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v["after"].as_u64())
                .ok_or(library::Error::Invalid)?;
            let notes =
                service
                    .store
                    .reader_notes_after(library_id, &peer.node_id, epoch, after)?;
            return Ok(Json(notes).into_response());
        }
        library::peer_export::pull_local_page(
            &service.store,
            &library::peer_export::VerifiedPeer {
                owner: &status.policy.owner,
                library_id,
                peer_id: &peer.node_id,
                approval_epoch: epoch,
                now: REQUEST_NOW,
                expires_at: REQUEST_EXPIRES,
            },
            &body,
        )
        .map(|page| Json(page).into_response())
    })
    .await;
    match result {
        Ok(Ok(response)) => response,
        Ok(Err(library::Error::Unauthorized)) => StatusCode::UNAUTHORIZED.into_response(),
        Ok(Err(library::Error::Invalid | library::Error::Gap)) => {
            StatusCode::BAD_REQUEST.into_response()
        }
        _ => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}
