# Worker E: actual snapshot-store atomic capture sync

## Capture-only peer transport

`chat_sync/library_peer.rs` now mounts an owner/Origin-guarded `GET`/`PUT /api/library/sharing` and a paired-bearer-authenticated `POST /api/library-peer/pull`. Shipping defaults to disabled. Both owners must explicitly configure the same opaque logical `libraryId` and list the other already-paired node ID with the same nonzero approval epoch, e.g. `{ "libraryId":"<common-random-id>", "enabled":true, "approvedPeers":{"<other-node-id>":1} }`. GET reports opt-in state and durable frontiers, not a claim that restore has completed. Disable using `enabled:false`; revoke by omitting the peer and use a strictly greater epoch on both hosts to reapprove. Peer bearer credential rotation remains part of chat pairing; an approval epoch is not a replacement for rotating a compromised bearer. Setup is currently API-only.

Each enabled node pulls one bounded page per approved peer per background round over the configured peer transport. The authenticated respondent must be the direct origin; no relaying. The next pull starts from the last committed frontier. A chat-unpair or sharing policy change prevents subsequent exchange; already copied captures are not erased. Two-node loopback HTTP coverage verifies separate opt-in, actual capture transfer, deduplication, and disabling. Tailnet testing, browser settings, read/write tools on remote model accounts, and synchronization of saved flags, notes, deletes, PDF bytes or reading positions are **not** included.

The sections below document the underlying atomic-store increment and remaining full-library work; any older reference to capture transport being unimplemented is superseded by the paragraph above.

## Implemented against the actual library

`LibraryStore` now implements `sync::Backend` using the existing process mutex, OS `flock`, typed snapshot replacement, file fsync, rename and parent-directory fsync. Journal, policy, actual paper projection and contiguous receive frontiers are in **the same `library-v1.json` snapshot**, not a sidecar or shadow store. Temporary projection wrappers borrow that database and never call independently committing public store methods.

- `LibraryStore::capture_activity` is unchanged for unprovisioned libraries. Once provisioned, that same public API (including D's existing local capture path) atomically applies the capture, allocates the configured local origin's sequence, stores the immutable event and commits the journal/projection together. Stable producer-ID retries reuse the original sequence; changed payloads conflict. No separate adapter hook or second write is needed.
- `sync::ingest(&store, &authorization, &page)` applies the entire page and advances the journal/cursor in one locked snapshot transaction. A bad suffix, unsupported mutation or precommit IO failure preserves the prior snapshot and returns no successful ack. Exact prefix replay is a no-op; gaps, reorderings and changed payloads conflict/reject rather than skip.
- `sync::export(&store, ...)` uses a locked **read-only** snapshot transaction. It does not rewrite the snapshot. Limits remain 50 events, 256 KiB/page, 24 KiB/event, with byte-aware page trimming. Raw transport frame caps must still apply before deserialization.
- Per-origin contiguous journals are retained in full. A cursor is a committed prefix, not a high-water mark seen on the network. `through` is informational; it is not evidence that every origin or the full product library has been restored.
- All reads/writes check authenticated-input owner/library/peer, durable approval epoch, server-clock expiry, sharing toggle, allowed origins and durable origin admission. Approval and revocation updates serialize against ingest. Durable maximum peer epochs survive removal, so reapproval cannot reuse an old epoch.
- Loaded journal structure, sequence continuity, duplicate producer IDs, mutation validation and journal-to-stored-event/activity/alias correspondence are checked before use. Corrupt/incompatible snapshots fail closed instead of emitting a successful cursor. This is not a cryptographic authenticity check on disk contents.

## Migration, provisioning and restore safety

The top-level snapshot schema is **2**, at the existing filename. `LibraryStore::open` atomically migrates schema 1 to 2 with `sync: null`, which means **unprovisioned and sharing disabled**. A v2 snapshot must explicitly contain `sync` even when null; a missing envelope is not silently treated as a disabled library. Unknown schema versions and malformed snapshots are rejected. Old schema-1-only executables must not be used to write schema 2; there is no downgrade conversion.

Trusted, owner-authenticated setup APIs (not endpoints):

```rust
store.provision_sync(policy_with_sharing_disabled, local_origin)?;
store.update_sync_policy(explicitly_approved_policy)?; // may enable sharing
let status = store.sync_status()?; // None before provisioning; capture_only=true afterward
```

`provision_sync` validates and persists the caller-provisioned same-owner logical library ID/local origin exactly once, and backfills **all** existing local capture events into that origin's journal in the same transaction. It verifies each legacy paper/activity has matching durable event history, validates/rekeys captures, rebuilds their deterministic projection, preserves local saved flags/notes/batch receipts/old paper links, and only then stores the envelope. Missing history, invalid metadata or a legacy event exceeding the wire bound aborts provisioning without dropping records or partially enabling sharing. Such a library requires an explicit migration/remediation decision, never a silent skip.

Re-running setup for the same identity is idempotent and cannot reset a revoked policy/frontier. A different owner/library/local origin conflicts. `update_sync_policy` cannot rebind identity, remove the local origin, decrease an epoch or reapprove a removed peer at its old epoch. It may revoke remote origin admission while retaining already downloaded historical records. Local collection continues journaling while sharing is disabled; collection opt-out is a separate product control.

Backfill intentionally rekeys legacy activity receipts into `(origin,event_id)`-scoped identities and adds `PaperActivity.originNodeId`; old **paper** identifiers and archive response receipts remain resolvable. Current notes do not reference activity IDs. Future activity-ID-dependent features need a migration map before assuming old activity IDs remain stable.

Restore is currently **capture-only**, explicitly exposed as `Status.capture_only = true`: metadata and capture activities are reconstructed; saved flags, private notes, batch UI responses and future reader/reference state are **not advertised as restored**. Local-only fields survive setup and subsequent capture reprojection but are not included in outgoing capture pages. Product UI/consent must state this scope, not claim the release plan's full-library sync. There is no full-restore-complete API or inferred synchronization status.

## Deterministic cross-origin capture projection

Provisioned libraries materialize from the immutable capture-event union, independent of arrival order:

1. Build connected components using exact normalized arXiv/DOI aliases. An event containing both identifiers supplies the bridge; titles never cause a merge.
2. Choose the lexicographically minimum SHA-256-derived alias paper ID for each complete component. This can retarget a provisional canonical ID after a new alias arrives; known former IDs **and every alias-derived ID** redirect directly to the final component, avoiding dangling older links or redirect chains.
3. Sort events by `(activity timestamp, origin-namespaced receipt key)` for a deterministic total order. Latest title wins; each other rich metadata field takes the last nonmissing/nonempty value. An older late event cannot overwrite a newer field, and a newer missing field cannot erase a known one. Time is not treated as proof of source authority; this is a defined deterministic merge rule, not a conflict UI or source-ranking system.
4. Union distinct origin-scoped activities. `originNodeId` remains on projected activities, so a remote `chatId/messageId` must not be interpreted as a local chat link. Actual remote-chat authorization/navigation is still unwired.
5. Preserve local saved state and notes while rebuilding captures. Those user-owned fields are deliberately outside the convergence claim.

Three actual stores with different arrival orders, DOI/arXiv-only records plus a bridging event, missing fields, timestamp ties and late older captures converge to equal metadata, canonical paper IDs and activity sets; they remain equal after replay/reopen. Captures with the same producer ID on different origins remain distinct activities. All event variants remain available for future provenance/conflict inspection, but there is no metadata conflict display yet.

### Explicit archive gate

The actual store's `Projection` rejects `Mutation::Archive` with `sync::Error::Unsupported`. A page with a valid capture followed by archive rolls back **both**, leaving no advanced cursor. The generic protocol fixture can still roundtrip the typed variant to validate its wire shape; that is not evidence of production archive support.

The original local `archive_batch` API, per-item saved/already-saved/failed behavior, idempotent UI receipt and failure replay semantics remain unchanged. It does **not** emit a sync event. A later capture or alias bridge preserves local saved state. Before enabling archive sync, define an identifier-based durable save intent, cross-origin capture dependency handling (retry or durable pending intent), immutable UI batch receipts and the semantics of archived objects whose canonical IDs are retargeted. Never interpret the current per-item `paper_not_found` as a successfully replicated save.

## Exact safe next wiring (coordinator-owned)

1. Keep default `sync: null`. Add owner-authenticated setup/consent for **capture-only** scope and a securely provisioned common logical library ID, unique local origins, explicit approved peer epochs and verified origin inventory. Do not derive library ownership from the account execution host or automatically enable sharing through chat pairing.
2. Use the **existing same `LibraryStore` instance/path** already serving UI and D captures. Do not instantiate another user's/model-host store, wrap capture with a second journal write, or create a parallel sync-only store. Current local capture already journals atomically after provisioning.
3. Add a reviewed authenticated peer verifier which constructs non-deserializable `Authorization` from trusted state (including server time, expiry and explicit allowed-origin relay grants). Never copy these fields from `Page`; reject missing/out-of-scope owner/library authority. Approved relays are not cryptographic proof of origin authorship: either explicitly trust scoped relays or add verified origin signatures. Do not let a peer invent events for the receiver's own origin.
4. Enforce raw frame/JSON byte caps **before** parsing, timeouts, rate/concurrency limits, protocol negotiation and safe errors. Call `sync::export`/`ingest` directly with the actual store. Return an authenticated ack only after ingest returns; bind the wire ack to owner/library/origin/request/event digest and committed cursor. An unauthenticated `Ack` struct alone is not delivery proof.
5. Resume restore from each receiver's durable per-origin frontier; retry exact pages after disconnect/restart. Obtain an approved origin inventory independently; one origin's `through` cannot prove completeness. Do not compact journals/tombstones or delete sender state based solely on a received high-water mark.
6. D's same-machine bridge remains unchanged. **Never forward its loopback capability.** Account-host work needs a separately reviewed expiring owner-issued request delegation and a durable producer outbox. Capture into the request-owner library (not the model-host library), and clear outbox items only after verifying that owner's exact durable ack. Persist producer IDs/payload/timestamps across retry. Expiry/revocation requires explicit renewal or failure, not silent authority extension. Final reply success/progress text is not capture acknowledgment.
7. Cross-host library reads still require explicit authorized request-owner routing and offline-copy labels. There is no fallback to another host's library, no silent remote read, and no last-active-client routing shortcut.

## Remaining convergence and release gates

- Capture metadata/activities now converge for an equal admitted event set. **Archive, notes, deletes, reading positions, reference relationships and full-library restore do not.** There is no full sync release claim.
- Notes need independent IDs plus base revisions/version vectors, retaining both texts on concurrent same-note edits. Deletes need causally scoped tombstones and anti-resurrection rules; no tombstone GC before all currently approved replicas cover the frontier. Unknown delete/edit operations fail decoding instead of pretending to be applied.
- Remote-chat links must check `originNodeId` and actual chat read permission, showing pending/not-local where appropriate. Projector provenance does not authorize a chat read.
- Deterministic metadata selection uses supplied timestamps and a stable key tie-breaker, not trusted source ranking or causal clocks. Contradictory alias evidence is retained and deterministically joined; untrusted peers must not be allowed to manufacture it. Source trust/conflict resolution requires further policy.
- Rebuilding the capture projection scans the whole event union for every new capture (including each event in a page), and loaded-state checks scan the retained journal. This favors auditability over large-library throughput. There is no compaction/checkpoint scheme or production-scale benchmark.
- Precommit failures are tested. Rename/directory-fsync failure can mean **unknown durable outcome**, not guaranteed rollback; callers must replay the same IDs/page. No power-loss/kill-at-rename simulator was run. Existing lock semantics are tested with two independent handles in threads, not a multi-machine filesystem.
- No authenticated network transport, origin signatures, request-owner outbox/ack routing, peer login, cross-host test, deployment or full integrated application build was performed by this worker.

## Tests actually run

Focused rustc builds resolve the checkout's existing dependency fingerprints and write only to default `target/debug/`; no Cargo dependency rebuild, custom target or profile/RUSTFLAGS change. `rustfmt --config skip_children=true` and `git diff --check` are also run.

- `tests/library_sync_core.rs`: **9/9** offline protocol/fixture tests passed.
- `tests/library_sync_store.rs`: **12/12** actual-store tests passed: v1/default-disabled migration; all-history backfill; private saved/note/receipt preservation; three-store cross-order alias convergence/reopen/replay; timestamp ties and late-old fields; atomic invalid suffix; actual pending-file IO failure for local append and remote ingest; explicit archive gate; immutable provisioning and durable epoch revocation; interrupted bounded restore; corrupt/missing history rejection; revoked-origin historical retention; oversized legacy event rollback; independent-handle OS lock and gap-free sequences.
- Existing `tests/library_store.rs`: **7/7** tests passed unchanged, including local archive/route/alias behavior.
- Existing D standalone tests initially failed to compile because they directly include `store.rs` without a sibling `sync` module; the coordinator added those three fixture module registrations and reported normal Cargo adapter/bridge results **6/6 + 4/4**; this worker subsequently reran the adapter's focused build with **6/6** passing. That registration is fixture-only and outside this worker's edits.

Normal coordinator verification commands (reuse default target):

```sh
CARGO_INCREMENTAL=0 cargo test -p distill-node --test library_sync_core --test library_sync_store --test library_store
```

No new production routes are necessary to run these tests. The older generic fixture remains explicitly scoped; actual-store tests use only the real `LibraryStore` and its one snapshot.
