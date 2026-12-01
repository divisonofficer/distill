# Shared bibliography — Phase 1 implementation interface

Product scope: [BIBLIOGRAPHY.md](BIBLIOGRAPHY.md). This is the local development slice; do not label it a synced library until peer tests pass. All JSON fields below use camelCase. IDs are opaque except the explicit `arxivId`/`doi` fields. Errors are JSON `{error: string}` with stable codes, no private paths or upstream bodies. Existing Postudio owner/Origin guard applies; no peer routes in this slice.

## Library

- `GET /api/library/papers?q=&state=discovered|saved&limit=25&cursor=` → `{papers: PaperSummary[], nextCursor: string|null}`. `state=discovered` means all collected papers, including saved. `saved` filters to explicit archives. `q` matches title/authors/normalized identifiers. Allow 1–50 results and stable ordering by most recent activity then ID. Unrecognized cursor → `400`.
- `GET /api/library/papers/{paperId}` → `{paper: PaperSummary, activities: PaperActivity[], notes: PaperNote[]}`; no raw chat text. Unknown/unauthorized → `404`. Bound linked activity and note results and report omissions in the worker report pending pagination.
- `POST /api/library/archive-batches` with `{requestId, paperIds}` → `{requestId, results:[{paperId,status,error?}]}`. `status`: `saved | already_saved | failed`; maximum 50 IDs, unique in submitted order. Same request ID and canonical selection return same original result across restart; changed selection with same ID → `409`. Failed unknown IDs do not block valid IDs. No external network or PDF downloads.
- `PaperSummary`: `{paperId,title,authors:string[],arxivId:string|null,doi:string|null,publishedAt:string|null,venue:string|null,sourceUrl:string|null,saved:boolean,lastActivityAtUnixMs:number}`.
- `PaperActivity`: `{activityId,kind,chatId:string|null,messageId:string|null,atUnixMs:number}`. `kind`: `discovered | body_read | opened | cited`. Event idempotency is required; use a validated tool result envelope later, not answer text. `PaperNote`: `{noteId,text,atUnixMs,updatedAtUnixMs}` in the read envelope; no model-initiated mutation in Phase 1.

## PDF component boundary

- `GET /api/library/pdf/arxiv/{arxivId}` serves the validated public arXiv PDF behind owner/Origin guard, with a bounded cache and single byte-range support where practical. Responses: `200/206` PDF; `404 pdf_unavailable`, `400 invalid_arxiv_id`, `413 pdf_too_large`, `416` unsatisfiable range. Modern arXiv IDs with an optional version first; do not bypass access controls or accept client URLs. Serve no original HTML. Keep PDF bytes out of chat and library sync.
- Reader component module: `apps/postudio/src/lib/components/library/reader/PaperReader.svelte`. Suggested props `{arxivId:string, title:string, onclose?:()=>void, onselect?:(anchor:{page:number,text:string})=>void}`. Parent integration by coordinator. Reader renders in its own container, not a route or root layout. Local page/zoom persistence keyed by version; first-pass text selection must not claim accurate region mapping when absent. No remote scripts or CDN workers; coordinator owns npm manifests.

## Integration gates

1. Worker A storage fixture and worker C mock UI agree on the contract; worker B PDF handler and reader pass isolated tests. No production writes or deployed changes.
2. Coordinator registers guarded routes and navigation, supplies committed dependency changes, and runs type checks and selected Rust/frontend tests. A real paper record enters via a structured tool event in Phase 2; do not fake that Phase 1 manual fixtures are real event capture.
3. After local slice is verified, begin D/E, then F and Q as defined in the execution plan. No `main` merge or deployment before integration review.
