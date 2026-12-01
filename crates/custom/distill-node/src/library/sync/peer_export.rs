//! Direct-origin export adapter. Not a route or a peer authenticator.
use super::super::store::LibraryStore;
use super::{Authorization, Error, Page, Result, export};
use serde::Deserialize;
use std::collections::BTreeSet;

const MAX_REQUEST_BYTES: usize = 1024;

/// Construct only from verified peer identity, separate library consent and the
/// local server clock. Never deserialize these fields from the pull request.
pub struct VerifiedPeer<'a> {
    pub owner: &'a str,
    pub library_id: &'a str,
    pub peer_id: &'a str,
    pub approval_epoch: u64,
    pub expires_at: u64,
    pub now: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Pull {
    after: u64,
    limit: usize,
}

/// Serves only this store's own origin. Peers cannot choose a library, origin,
/// or approval epoch in the body. The caller must enforce the raw body limit
/// at ingress as well, before allocating the full body.
pub fn pull_local_page(store: &LibraryStore, peer: &VerifiedPeer<'_>, body: &[u8]) -> Result<Page> {
    if body.len() > MAX_REQUEST_BYTES {
        return Err(Error::Invalid);
    }
    let pull: Pull = serde_json::from_slice(body).map_err(|_| Error::Invalid)?;
    let origin = store
        .sync_status()?
        .ok_or(Error::Unauthorized)?
        .local_origin;
    let origins = BTreeSet::from([origin.clone()]);
    let auth = Authorization {
        owner: peer.owner,
        library_id: peer.library_id,
        peer: peer.peer_id,
        allowed_origins: &origins,
        epoch: peer.approval_epoch,
        expires_at: peer.expires_at,
        now: peer.now,
    };
    // export rechecks current sharing/epoch under the store lock. Local origin
    // is immutable after provisioning, including when policy changes.
    export(store, &auth, &origin, pull.after, pull.limit)
}
