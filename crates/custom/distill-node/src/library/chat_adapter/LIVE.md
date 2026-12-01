# Worker D local completion integration (current report)

This supersedes the pre-integration status in `README.md`. No production calls, deployment, push, staging, new dependencies, Cargo build, profile/RUSTFLAGS change, or task-specific target directory was used.

## Actual local path now implemented

1. Owner-guarded `chats::complete_message` already verifies the chat, locally authored target user message and completion claim. The **local account branch only** now calls `ChatCompleter::complete_local_account_with_library(request, progress, chat_id, target_user_message_id)`.
2. `AcpChatCompleter::with_library` receives the same `LibraryStore` used by the UI. Its local branch creates a completion-scoped `LocalBridge`; account-only/peer methods explicitly pass **no local provenance**, so a configured model-host library alone never creates a capability. Unscoped/legacy completion is unchanged.
3. `libraryBridge` is carried in the local ACP account request, separate from provider `messages` and `ConversationRequest`. It contains a random 256-bit token, an ephemeral IPv4-loopback port and node-generated request/chat/target-user-message/timestamp context. The capability deliberately has **no Debug implementation**. Worker-side errors are fixed strings and never interpolate credentials or request objects.
4. Shell `chat_complete::handle` validates the capability, rejects it on non-account completion, resolves the requested account as before, and delegates to the extracted **production** `chat_completion_loop::run`. The loop offers `library_search`/`library_get_paper` only when a capability is present.
5. After successful `search_papers`/`get_paper` executor output and **before receipts or the next sampling call**, shell `library_capture::persist_result` parses the typed bounded result, registers the actual tool-call ID/type at the bridge, sends the metadata projection, and **awaits the node's post-commit acknowledgment**. A later provider error returns normally through the existing completion-failure path without rolling back library activity. Retrieval-error JSON is not evidence and is not captured; malformed/unsupported successful paper payloads fail closed rather than silently claiming capture.
6. Local library reads use the same authenticated bridge to the request-owner node's metadata-only `local_tools::execute`; the executor has no fallback to a model-host store or owner-facing detail route. The capability, request IDs and transport responses never become provider input. Only the deliberate bounded metadata projection does.
7. Returning/canceling/timing out the completion drops the bridge guard, clears its active flag and aborts its listener task. Already acknowledged records remain in the store. Captured `messageId` points to the **existing target user question**, not a fabricated assistant message ID: final assistant IDs are allocated by the existing code only on successful final persistence.

## Why this bridge rather than a new ACP reverse request

The actual node request is `AgentHandle::request_with_timeout_classified("_x.ai/chat/complete-account", ...)` over the Keeper's long-lived leader connection. Node `agent.rs` does support responding to reverse JSON-RPC requests, and shell gateway supports `ext_method`; neither alone establishes the correct request-owner route.

Shell `leader/server.rs` has explicit request-ID correlation/rewrite/unicast support only for `x.ai/chat/complete`, `complete-account`, and **progress notifications** (`extract_chat_completion_request_id`, `extract_chat_progress_request_id`, `rewrite_chat_request_id`). A sessionless new reverse method otherwise reaches **last_active_client fallback** around the end of the outbound routing loop, not necessarily the requesting Postudio node. Relying on it could leak records to another local client or hang acknowledgment. Existing progress is best-effort rendered UI text and is not an acknowledgment channel.

The bridge avoids changing that shared leader boundary: a private, per-completion loopback TCP listener with unguessable authorization, not an HTTP/public router. It uses one bounded length-prefixed JSON request/response per connection. Destination is constructed as `127.0.0.1:port` (no user/model URL, DNS, redirects, proxy, socket path, or arbitrary remote host). This is intentionally **same machine only**. No keeper, chat sync, peer, or general leader routing changes were made.

## Transport contract and limits

- `BridgeCapability`: camelCase `{port,token,context}`, with `context` matching the existing wire `ExecutionContext`; template `toolCallId` is exactly `pending`. Token is exactly 64 hex characters from 32 OS-random bytes, checked by constant-work byte comparison after length validation. Request ownership comes from who receives this capability, not from trusting event IDs.
- `BridgeRequest`: `{token,operation}`; operation is a serde tagged enum with `operation:"register"|"capture"|"read"` and its typed fields. Unknown fields are rejected. Registration binds a tool-call ID to `PaperTool`; capture must match the registered type and the independently retained request/chat/message/timestamp context. This transport trusts the actual local shell executor process, not the model.
- `BridgeResponse`: `{result:Value|null,error:string|null}`; client accepts only result-without-error, and exposes generic fixed errors otherwise. Capture result is `{captured:N}` **after durable `LibraryStore` commit**; no stored private detail is returned. Local reads return the existing metadata-only projection.
- Request <=32 KiB, response <=128 KiB, connection frame read/write <=2 seconds, total client exchange <=10 seconds, bridge lifetime <=300 seconds, <=16 distinct external tool registrations, <=16 local read operations. Loop tool budget remains 16. Length is checked **before allocation/deserialization**. Socket requests are serialized; store IO runs in `spawn_blocking`.
- Capture remains per-paper idempotent, not a transactional whole-result envelope. Stable key is SHA-256 of `(library-tool-v1,requestId,chatId,messageId,toolCallId,resultIndex)`; changed metadata/activity under the same key produces `event_conflict`. Exact event replay is safe after a partial prefix commit. Empty search results create no paper records.
- Existing metadata boundary remains: <=96 KiB successful raw result, <=6 papers, <=12,000-character body excerpt validated then discarded, modern numeric arXiv IDs only, exact approved arXiv/alphaXiv URLs, no rendered Markdown capture, no bodies/PDFs/notes/general chat text sent through the bridge. `get_paper` may include an official bounded `citation` receipt field: now accepted (<=4096 bytes) and discarded, fixing compatibility with the current executor's metadata-enriched result.

## Wiring and ownership

Worker changed:

- Node `src/chats.rs` (new local-only trait entrypoint, optional store injection, scoped bridge lifetime).
- Node `library/chat_adapter/{bridge,bridge_wire,wire,mod}.rs` and dedicated tests/support fixtures.
- Shell `extensions/{mod,chat_complete,chat_completion_loop,chat_tools,library_capture}.rs`; `ChatTools::configured` provides pure executor configuration for fixtures without mutating global env.

Coordinator-owned wiring was requested and the coordinator confirmed it is in place:

```rust
// library/mod.rs
pub mod chat_adapter;
// lib.rs, before constructing completion
let library_store = library::LibraryStore::open(cfg.state_dir.join("library"))?;
let completion = Arc::new(
    chats::AcpChatCompleter::new(keeper.clone()).with_library(library_store.clone())
);
// WebConfig receives library_store (same store, not another host's library).
```

No more shared-file wiring is required for this local slice. Existing account-only callers/peer paths intentionally retain `complete_account_with_progress`/`complete_for_account`, which pass `None` provenance and never mint a host capability. Peer routing must not be switched to the new local-only trait method.

## Verification actually executed

Reproducible focused runner (no Cargo; requires existing checkout cache):

```sh
python3 crates/custom/distill-node/tests/support/verify_library_completion.py
```

The runner resolves exact dependency fingerprints from pre-existing node/shell artifacts, compiles only focused fixture sources with `rustc` into the default `target/debug/`, and uses panic=abort only for the standalone shell fixture to **match the already-built shell libraries**, without rebuilding any dependencies or changing workspace profiles.

Results:

- `library_chat_adapter.rs`: **6/6 passed**, including structured-only capture, durable replay/conflicts, metadata/privacy/read-only boundaries, malformed/oversized/error rejection, body offset/ID validation, and newly covered optional citation acceptance/discard/limit.
- `library_chat_bridge.rs`: **4/4 passed**, including actual shell client→node bridge JSON interoperability, durable acknowledgment before the next-round boundary, retained activity after bridge teardown/reopen, local provenance, wrong token/unregistered tool/tool-type/context rejection, no invalid writes, bounded framing/read budget, and **no capability for peer/account-only calls despite a configured host store**.
- `tests/support/library_completion_fixture.rs`: **passed** using the actual production sampling/tool loop, actual cached workspace sampler, actual `ChatTools` external CLI adapter with a temporary offline CLI fixture, actual shell capture client and actual node bridge/store. Mock provider round 1 requests `search_papers`; before round 2 is accepted the fixture reopens/reads the durable activity and verifies owner chat/user-message provenance; rounds 2 and 3 request and receive actual local `library_search` then `library_get_paper`; round 4 returns deterministic HTTP 400 final-provider failure. All provider requests are checked to exclude the token and `libraryBridge`; local outputs exclude private activity; the returned error excludes token/provider body; reopening the store after failure retains exactly one activity. A second mock provider run with **no capability** verifies local specs are absent and a hallucinated local-read call fails without host fallback.
- Metadata-only `rustc --emit=metadata` type-check of the **current whole node crate**, including real `chats.rs` and coordinator wiring, succeeded using exact cached dependency fingerprints; no codegen or Cargo build was run.
- `rustfmt --config skip_children=true` on owned files and `git diff --check` passed. An initial fixture SSE parse failure was traced to missing required `created` metadata and fixed in the mock fixture; production errors remained sanitized. The macOS fixture's accepted sockets were explicitly restored to blocking mode after confirming they inherited nonblocking mode; the final failure fixture subsequently passed three consecutive extra runs. Earlier standalone enum argument typing was corrected from cached real `Arc<str>` to explicit `to_string`.

Actual focused log: `target/debug/library-live-verification.log` (ignored build output, not a committed report artifact).

## Honest remaining limits

- This proves the **production local tool loop's** final-provider-failure behavior, not a production-account end-to-end login/HTTP→leader→account-credential test. Account resolution still uses the existing code. The whole shell agent crate/glue was not rebuilt/type-checked as a unit in this worker; the changed loop/tool modules were compiled from source against real workspace types, and the whole node was metadata-checked. Coordinator should perform its single integrated build/check.
- No durable producer outbox exists. A process crash after successful retrieval but before node commit, bridge disconnect/timeout before acknowledgment, or owner-node crash can leave unacknowledged/unreported work. Capture failures abort before the next sampling round; they do not imply retry-safe full completion. Already committed paper-prefix records survive and exact replay is idempotent, but prefix IO-failure injection was not performed.
- Canceling an already authorized `spawn_blocking` store write cannot interrupt it; it may finish after listener teardown without an acknowledgment. This is an unknown outcome, not false success. No automatic completion retry or new timestamps are synthesized.
- No peer event transport, approval/expiry delegation, peer outbox, cross-node capability forwarding, or model-host library fallback was added. **Never forward this loopback capability to a peer.** Phase E requires a reviewed authenticated request-owner route and durable delivery/ack semantics.
- Legacy/DOI-only external results and unapproved upstream URL variants still fail closed rather than being guessed. Related chats, selection context, user-confirmed saving, and PDFs are not exposed by these model tools.
