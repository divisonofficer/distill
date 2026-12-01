# Worker D: structured tool capture and local metadata tools

> Historical pre-integration report. The current live local implementation, wiring, verified final-provider-failure behavior and remaining peer/outbox limitations are documented in [LIVE.md](LIVE.md); statements below that delivery is not implemented describe the earlier phase only.

## Implemented boundaries

- `wire::capture_result(ExecutionContext, tool_name, raw_executor_result)` accepts **only** the successful JSON shapes currently returned by shell `chat_tools::execute` for `search_papers` and `get_paper`. It never reads assistant messages, rendered receipts, Markdown citations, figure results, or final response text.
- Input size <=96 KiB; search <=6 results, matching `count`, query <=512 bytes, excerpt <=1,200 characters; body excerpt 1..12,000 characters, offset <=500,000, consistent total/nextOffset, exact `alphaXiv extracted full text` source, exactly one result. JSON unknown fields, errors, unsupported tool names, malformed/oversized batches fail closed before writes.
- Captured identifiers currently support the store's **modern numeric arXiv IDs only**, including positive `vN` versions; DOI-only and legacy `hep-th/…` results are rejected, not guessed. URLs must exactly match `https://arxiv.org/abs/{id}`, `https://alphaxiv.org/abs/{id}`, or `https://www.alphaxiv.org/abs/{id}`. Other upstream link variants are rejected even if potentially legitimate. Stored source URLs are canonical arXiv URLs.
- Wire `CaptureEvent` uses camelCase fields: `schemaVersion:1`, `context:{requestId,toolCallId,chatId,messageId,atUnixMs}`, `tool:"search_papers"|"get_paper"`, `papers:[{title,arxivId,publishedAt}]`. There are **no bodies, excerpts, queries, notes, authors guessed from titles, or arbitrary URLs** in this transport. All contexts must originate from trusted execution/request state, not model arguments.
- `persist_capture(&LibraryStore, &expected_registered_context, &event)` revalidates the whole event/context and constructs `ValidatedActivity` records, with `discovered`/`body_read` kinds and chat/message provenance. Node authorization must precede it; matching context strings alone are **not authentication**. Timestamp and call IDs must be retained on replay.
- Per-paper tool-event ID is `tool_` + SHA-256 of the JSON tuple `("library-tool-v1",requestId,chatId,messageId,toolCallId,resultIndex)`. It intentionally excludes metadata/timestamp/tool name so conflicting replays reach `LibraryStore`'s `event_conflict` check, rather than minting a second record. One request must never reuse a call ID for another actual execution. Stable result order is required on replay.
- Validation is all-or-nothing, **storage is per paper**, not an atomic six-paper batch. Storage failure can leave a committed prefix; retry the exact event to complete it idempotently. There is no batch envelope receipt detecting shortened replays or durable transport outbox in this module. Never regenerate result ordering/timestamps to retry.
- `local_tools::execute(&store,name,arguments)` implements `library_search` (`query`, optional `limit` 1..6/default6, `savedOnly`/defaultfalse, `cursor`) and `library_get_paper` (`paperId`). Max arguments 8 KiB, query/cursor/ID <=512 bytes, unknown fields rejected. Output is bounded metadata only: title <=512 characters, <=20 author names each <=100 characters, venue <=256, publishedAt <=64, normalized identifiers and saved status. No notes, activities, chat IDs/text, PDF/body bytes, model writes, save, or related-chats tool. The authenticated node supplies the store; model arguments cannot choose owner/host/path.

## Exact coordinator wiring (NOT performed by this worker)

1. Add `pub mod chat_adapter;` to `distill-node/src/library/mod.rs`; no new dependencies. Existing store types are already re-exported by that module.
2. Add `mod library_capture; mod library_tools;` beside `mod chat_tools;` in shell `extensions/mod.rs`. `library_capture.rs` path-includes the metadata-only `wire.rs` above, so shell/node use one schema without introducing a shell→node crate dependency. Keep that source path when packaging this workspace (or later move it into a shared contracts crate).
3. In `chat_complete.rs`, immediately after the bounded `ChatTools::execute` result is available, **before receipts and the next sampling request**, call `library_capture::capture_result(registered_context, &call.name, &result.text)` for the two external paper tools. Do not capture failed budget/timeouts; parser rejects their error JSON. Allocate the stable request ID, preallocated assistant message ID, timestamp and call ID through trusted request/dispatcher state. Do not populate them from user/model parameters. Register expected tool name as well as context in the request execution registry, and check the event tool against it on receipt.
4. Add an explicit authenticated tool-event request/ack channel between shell completion execution and its request-owning node. This worker did **not** alter `ChatCompleteRequest`, `Output`, account RPCs, peer RPCs, or response schemas. A final-response `toolEvents` field alone is insufficient: `complete()` currently uses `?` on later sampling failure, so that field would never arrive in the failure case. Do not piggyback durable events on existing rendered `x.ai/chat/progress` notifications (best-effort UI strings).
5. On the receiving owner node, look up the original pending request/actual executor call, verify chat/account ownership and (for peers) current delegation/pairing/expiry and allowed tool, obtain expected context independently, then call `persist_capture`. Send durable acknowledgment **after** store commit, not after UI display. Incoming payload limit should be <=32 KiB (six titles <=4096 bytes plus bounded fields/context); limit before JSON deserialization. Never expose this as an unauthenticated model-write route.
6. For local library tools, extend specs with `library_tools::specs()` only when an authorized same-host read handler exists. Dispatch these two names to `library::chat_adapter::local_tools::execute` on the owner node and return only its metadata projection. Do not call the owner-facing library detail HTTP route and forward its full response: it includes private notes/provenance. No related-chats/selection tool until permission checks exist. Saving remains owner-confirmed UI only.

## Failure-safe delivery outline (not implemented or proven end-to-end)

- **Same-host/account:** register request/executions before running tools; after execution create the projection, put it in a durable producer outbox, deliver to the owning node and await its durable acknowledgment before the next sampling round. Retain event/call context until acknowledged. Provider failure/disconnect must not delete unacknowledged outbox entries. A process crash between raw tool success and durable enqueue remains a gap unless execution completion and enqueue are journaled together (or raw execution results can be safely recovered).
- **Peer execution (e.g. LabPC answering a Mac chat):** events belong to the Mac/request owner, not the responding machine's general library. Bind the envelope to the original request, tool call, account, chat and current delegation. Deliver incrementally with durable peer outbox + owner acknowledgment; replay exact envelopes after reconnect. Reject expired/revoked delegation; never replay using newly invented authorization. Keep authorization/tombstone decisions outside `persist_capture`. Do not replicate PDFs or paper bodies.
- Do not claim “capture survives final failure” for the current live account or peer path. Only an adapter-level fixture proves persistence performed **before a simulated later error** survives reopening. No execution transport/outbox exists yet. Full-process termination, cancellation during enqueue, partial batch IO failure, account forwarding, expired peer authority, and final-provider-failure integration remain coordinator/E test obligations.

## Verification performed (no Cargo/full Rust builds, production calls, staging, deployment or pushes)

`rustfmt --edition 2024` was run only on owned Rust files. The node standalone test uses path-included production store/adapter sources and pre-existing checkout `target/debug/deps` artifacts:

```sh
rustc --edition=2024 --test crates/custom/distill-node/tests/library_chat_adapter.rs \
  -L dependency=target/debug/deps -o target/debug/library_chat_adapter_unit \
  --extern serde=target/debug/deps/libserde-a17fdb748c5f6f4c.rlib \
  --extern serde_json=target/debug/deps/libserde_json-6195627666953d47.rlib \
  --extern ring=target/debug/deps/libring-f269f3c4959349f3.rlib \
  --extern url=target/debug/deps/liburl-b466586d8ee5733b.rlib \
  --extern thiserror=target/debug/deps/libthiserror-f20c1e95d24589bd.rlib \
  --extern libc=target/debug/deps/liblibc-b754a1ecf3c27cc1.rlib \
  --extern tempfile=target/debug/deps/libtempfile-acfcbab6aa515120.rlib
target/debug/library_chat_adapter_unit --nocapture
```

**6/6 passed:** durable replay, changed-result conflict, search→body activity, metadata-only transport, malformed/error/Markdown/unknown/oversized rejection, offsets/identifiers, mismatched context/no invalid-batch writes, local metadata privacy/limits/read-only behavior, and explicit persistence before a simulated later failure.

Shell dedicated contract tests are `crates/codegen/distill-shell/tests/library_tools.rs`. The cached `distill_sampling_types-a34a43d4e7bb32df` was built with panic=abort and depends on serde `10734860aceeac98`/serde_json `78e07d6791d4140e`, **not** the newer node-test variants. Initial direct `rustc --test` encountered artifact-type mismatch, then incompatible test panic strategy; no production dependency changes were made to work around either. A temporary `target/debug/library_tools_smoke.rs` contains the exact two test functions with test attributes removed, absolute path inclusions and a `main` invoking both, permitting real cached workspace types with matching panic strategy:

```sh
rustc --edition=2024 -C panic=abort target/debug/library_tools_smoke.rs \
  -L dependency=target/debug/deps -o target/debug/library_tools_smoke \
  --extern serde=target/debug/deps/libserde-10734860aceeac98.rlib \
  --extern serde_json=target/debug/deps/libserde_json-78e07d6791d4140e.rlib \
  --extern distill_sampling_types=target/debug/deps/libdistill_sampling_types-a34a43d4e7bb32df.rlib
target/debug/library_tools_smoke
```

**2/2 shell smoke checks passed:** real ToolSpec names/read-only schemas/limits and shared body-result projection without body leakage. Coordinator should run the two actual Cargo test targets during its one integrated build after registration. No live completion transport, account/peer failure survival, or full-workspace compile was tested.
