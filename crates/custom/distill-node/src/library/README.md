# Phase 1 local library backend

## Coordinator integration (not performed here)

1. Declare `pub mod library;` in `src/lib.rs`.
2. Open `library::LibraryStore::open(dedicated_library_directory)` once during node setup. Use a dedicated local development/state directory, **not** a chat directory or a production fixture. Initialization/read/write calls are blocking; run on startup or `spawn_blocking`.
3. Merge `library::router(store.clone())` into the existing authenticated owner/Origin-guarded router **before its guard is applied**. The returned `axum::Router` already contains state. It exposes only the three `/api/library` routes frozen in `BIBLIOGRAPHY-API.md`; it must not be mounted on public or peer routers. The guard, owner identity, and source-chat authorization remain coordinator responsibilities. This store is single-owner, not a multi-tenant database.
4. In Phase 2, the trusted tool adapter authenticates and authorizes the structured tool execution, validates its result schema and source, constructs `ValidatedActivity::new(...)`, and invokes `store.capture_activity(...)` off the async executor. No HTTP capture route is supplied. Never feed answer text or client-authored metadata into this entry point. An event ID must be globally unique in this owner's library (e.g. execution/result-slot/event-kind); reusing it with different normalized metadata or activity returns `event_conflict`. An activity is durable independently of answer completion.

## Exports

- `router(LibraryStore) -> axum::Router`
- `LibraryStore::open(directory) -> Result<LibraryStore, LibraryError>`
- `LibraryStore::capture_activity(ValidatedActivity) -> Result<PaperSummary, LibraryError>`
- `LibraryStore::list(query, saved_only, limit, cursor) -> Result<PaperPage, LibraryError>`
- `LibraryStore::detail(paper_id) -> Result<PaperDetail, LibraryError>`
- `LibraryStore::archive_batch(ArchiveRequest) -> Result<ArchiveResponse, LibraryError>`
- `ValidatedActivity::new(event_id, ToolPaper, ActivityKind, chat_id, message_id, at_unix_ms)`
- `normalize_arxiv_id`, `normalize_doi`, `DETAIL_LIMIT` (200)
- Typed camelCase wire models `PaperSummary`, `PaperActivity`, `PaperNote`, `PaperDetail`, `PaperPage`, `ArchiveRequest`, `ArchiveResponse`, `ArchiveResult`, plus enums `ActivityKind`, `ArchiveStatus`, `ToolPaper`, and stable-code `LibraryError`.

## Persistence and identity

No dependency changes. Uses existing serde/serde_json, ring SHA-256, libc, axum/tokio and url. A versioned typed JSON snapshot (`library-v1.json`) contains papers, normalized aliases, old-paper-ID redirects, activities, notes, normalized event receipts and archive receipts. A Unix advisory lock serializes independent handles/processes; clone handles additionally share a mutex. All reads reload under the lock; writes publish a complete snapshot by write + file fsync + atomic rename + directory fsync. State and receipt are in the **same** snapshot. A leftover `.pending` file is not authoritative and is ignored on restart. Newly created directories/files use 0700/0600. Unsupported platforms fail closed rather than pretend to provide cross-process atomicity. Directory must be on a local filesystem that supports advisory locks and atomic rename, under the owner's control.

New snapshots initialize schema 1; unknown schemas/corrupt JSON fail closed without overwriting data. No destructive migration, SQL, interpolation or unsafe deserialization is used. IDs are digest-based opaque strings. Modern arXiv versions resolve to the unversioned paper identity; DOI prefixes/case normalize. A trusted result containing both identifiers joins records, preserves saved state/activities/notes and redirects old paper IDs. Existing batch responses remain byte-semantically original even after identity joins. Missing metadata does not erase known metadata; title/authors update only from non-older events. A bridge is a trusted identity assertion: source verification is the Phase 2 adapter's job.

Archive selection is canonicalized by exact-ID deduplication, preserving submitted order; raw selection must contain 1–50 IDs. Same request ID + same canonical ordered selection returns the original result, including original unknown-ID failures, across restart. Reordering a selection conflicts (the ordered response itself is part of the contract). Unknown IDs fail individually and do not block known ones. Archiving does not synthesize discovery/open/read/citation activities.

## Bounds and deliberate gaps

- Detail returns latest **200 activities and 200 notes**, newest-first with ID tie breaks; extra entries are omitted. The frozen envelope has no truncation flag/pagination. This is the explicit pending-pagination limitation.
- Notes are typed persisted/read relationships only; no note-mutation endpoint or model mutation exists in Phase 1. No raw chat content is stored/returned.
- Schema initialization is present; upgrades beyond schema 1 need a future explicit migration.
- JSON snapshots and retained event/batch receipts grow without pruning. Each mutation rewrites the snapshot; suitable for this local development slice, not large-scale deployment. Do not prune receipts without defining a new idempotency lifetime contract.
- A cursor binds query/state and last activity/ID. Unknown/changed-result cursors fail 400. Concurrent mutations can invalidate pagination; no cross-request read snapshot is claimed.
- Activity timestamps are caller-supplied unsigned safe integers bounded by i64::MAX; IDs/metadata are bounded. Published dates are source strings, not inferred dates. Modern arXiv only (no legacy archive IDs or PDF/version records yet).
- Guard integration, chat authorization, real structured tool adapters, sync/outbox/tombstones, PDF caching and deployed tests are intentionally absent. Phase 2 can extend schema with a transactional outbox in the same snapshot; current event receipts are dedup evidence, **not** a peer protocol.
- No crash/power-loss fault injection was run; durability is established structurally and by restart/independent-handle tests, not claimed as exhaustive filesystem proof. After a directory-fsync error, the operation may already be visible: callers retry the same request/event ID, never invent a replacement ID.

## Verification

`CARGO_INCREMENTAL=0 cargo test -p distill-node --test library_store`

The integration test includes the module by path so it compiles before `lib.rs` registration. It uses only temporary directories and network-free fixtures. It exercises normalized identities, merged metadata, bridging records, old IDs, event conflicts/idempotency, partial archive outcomes, durable receipts/restart, changed selections, selection limits, queries/paging, corruption/schema rejection, independent store handles, detail bounds and route JSON/error contracts. After registration it can continue path inclusion or coordinator can change it to `use distill_node::library::*`.
