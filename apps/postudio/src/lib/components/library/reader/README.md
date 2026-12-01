# Worker B — integration and verification

## Exports

- `crates/custom/distill-node/src/library_pdf.rs`: `PdfService::new() -> Result<PdfService, reqwest::Error>`, cloneable service; `router(service) -> axum::Router`; `valid_arxiv_id(&str) -> bool`.
- Coordinator must declare `pub mod library_pdf;` and merge `library_pdf::router(library_pdf::PdfService::new()?)` **inside the existing trusted owner/Origin guard**, never into the untrusted listener. The module intentionally does not install authentication itself.
- Route: `GET /api/library/pdf/arxiv/{arxiv_id}`. Strict modern IDs only: April 2007 onward, four serial digits through 2014 and five afterward, optional positive version up to six digits. Older archive-style IDs are unsupported.
- `PaperReader.svelte`: props `{arxivId: string, title: string, onclose?: () => void, onselect?: (anchor: PaperSelectionAnchor) => void}`. Parent provides a bounded-height container. No route/layout/shared router edits were made by this worker.
- `reader-state.ts`: `PaperSelectionAnchor`, `SelectionRect`, `ReaderPosition`, and pure validation, path, position, rectangle helpers. Anchor includes one-based `page`, selected `text` (4–8,000 characters), `arxivId`, nullable `pdfFingerprint`, `coordinateSpace: 'viewport-normalized'`, and up to 200 clipped rectangles. These are browser text boxes, **not** PDF user-space coordinates, semantic figure regions, SHA-256, or a verified resolved arXiv version.
- Selection callback is emitted only by the explicit “선택 문장 사용” button; it does not submit messages, write notes, or claim model integration. Parent must keep any subsequent draft user-confirmed.

## Security and bounds

- Upstream URL is constructed only as `https://arxiv.org/pdf/{strict_id}`. No caller-supplied URLs, no redirects, no upstream cookies or authorization forwarding. Accept only HTTP 200 + PDF content type + `%PDF-` signature; never return upstream HTML or bodies as errors.
- Download: 32 MiB max (declared and streamed size), 10-second connect / 45-second total timeout. Downloads serialized; queue wait limited to 50 seconds.
- Cache: process memory only, 64 MiB / eight entries / one-hour TTL, LRU eviction. Versioned IDs remain separate; unversioned latest refreshes after TTL. No PDF bytes enter persistent library storage or sync. Outstanding response bodies can retain evicted bytes until transfer completes.
- Single ranges support `bytes=start-end`, `bytes=start-`, and `bytes=-suffix`, including clipping. Multiple/malformed/unsatisfiable ranges return 416; known-size failures include `Content-Range: bytes */size`. Responses include PDF MIME, nosniff, private cache, sandbox CSP, and Accept-Ranges.
- Reader uses pinned coordinator-installed `pdfjs-dist` and Vite-bundled `pdf.worker.min.mjs?url`; no remote scripts/CDN worker, scripting manager, annotation/action layer, attachments, XFA, HTML injection, or PDF JavaScript execution hooks. Canvas is limited to ~16 million device pixels and individual decoded images to 16 million pixels. Disables WASM fetching and uses system fonts.
- Local page/zoom persistence is keyed by requested ID **and** PDF.js fingerprint, so latest-ID content changes do not silently restore against a different fingerprint; skip persistence if fingerprint is null. Fingerprint is not a cryptographic anchor contract.

## Commands and evidence

Run from repository root:

```sh
node --test apps/postudio/src/lib/components/library/reader/reader.test.mjs
rustfmt --edition 2024 --check crates/custom/distill-node/src/library_pdf.rs
(cd apps/postudio && npm run check)
```

The dedicated reader suite has six passing tests (strict identifiers/API paths, bounded/corrupt positions, version/content isolation, normalized/clipped rectangles, browser+SSR compilation, and execution-surface assertions). Frontend `npm run check` passed with zero errors/warnings. Rust module contains five fixture tests for IDs, single ranges, PDF/HTML/oversize payloads, router response statuses/headers, and cache hits without network; **not run by this worker**, per no-full-Rust-build instruction. Once the coordinator registers the module, run:

```sh
CARGO_INCREMENTAL=0 cargo test -p distill-node library_pdf::tests --lib
```

## Remaining gates / deliberate first-slice limitations

- Coordinator must register guarded router and mount component; live arXiv networking, authentication/Origin behavior, real browser canvas rendering/worker loading, selection gestures, mobile layout, teardown/race behavior and persistence reload still require integration smoke tests. No deployment, commits, staging, or full Rust builds performed.
- PDF.js auxiliary CMaps/standard-font data/ICC assets are not configured/copied. Typical PDFs with embedded fonts should work; CJK/non-embedded fonts and special color profiles require fixture/browser checks and potentially coordinator-owned static-asset integration. WASM codecs are disabled; some image formats may not render.
- Reader currently displays **one page at a time**, navigated through page controls (50–300% zoom), not continuous multi-page scrolling/scroll-derived page tracking or fit-to-width. Page labels are PDF indices, not printed page numbers.
- Applied supplied guide's light-gray viewer background, white sheet/shadow, compact title/identifier header, page/zoom controls, close action, dark selection bar, and separate preparation/failure UI. No fake tabs, saved/read badges, memo counts, image-region tools, highlights/pins/threads, copy-to-clipboard, chat draft chips, or jump-back links were added without backend support.
- API contract maps all upstream/network unavailability to `404 pdf_unavailable`, so UI cannot reliably distinguish “no public PDF” from upstream timeout without a future error-contract extension. Reader generic failures still offer retry and fixed official abstract link.
- Shared-library sync and version/SHA-backed persisted selection anchors remain later release requirements, not implemented or claimed here.
