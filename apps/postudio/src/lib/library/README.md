# Phase 1 local library UI

Contract: `plan/research-base/BIBLIOGRAPHY-API.md` (camelCase envelopes).

## Integration

- `/library` uses a real same-origin client. It deliberately does not follow board/remote-host or `host=` query parameters: the guarded local owner API is the only destination. It never silently falls back to fixtures on an API failure.
- `/library?paper=<encoded-paperId>` opens a detail alongside the list. `LibraryBrowser.svelte` accepts `client: LibraryClient`, `fixture?: boolean`, `initialPaperId?: string | null`, and `onopenpdf?: (paper: PaperSummary) => void`. Change the paper prop to open another detail; keep the supplied client stable for a mounted browser.
- Coordinator can add navigation pointing at `/library` without changing any library component. No sidebar/layout/chat/API helper or reader files were edited by Worker C.
- PDF callback is the reader integration seam. Mount Worker B's `PaperReader` from the parent and pass `paper.arxivId` and `paper.title`; this module intentionally does not import or own the reader. Without a callback, the UI opens the guarded `/api/library/pdf/arxiv/{validatedModernArxivId}` in a new tab. The link is not proof of availability or an `opened` activity event; PDF fetch errors remain handled by that endpoint/browser until reader integration. DOI-only/old-style arXiv papers show PDF unsupported rather than an arbitrary URL fetch.
- Activity links point to existing `/c/{encodedChatId}`. No invented message-anchor query is emitted. `messageId` is retained in the client contract for coordinator follow-up; exact branch/message jump needs an existing chat integration contract.
- Notes are plain escaped text and read-only. Detail displays only returned activities/notes and explicitly states that the server bounds them. There are no model writes or raw chat reads.
- A batch is reviewed with individual exclusions, then explicitly confirmed. Selection caps at 50; server results distinguish saved/already-saved/failed. Successes leave selection and failures remain for a new explicit request. Network/HTTP errors retain and freeze the original selection and request ID for retry; retry never generates a new ID. Pending request IDs are in component memory, not durable browser storage, so keep the page open until an uncertain response is resolved.

## Synthetic fixture

Development only: `/library?fixture=1` or `/library?fixture=1&paper=fixture-attention`. The badge always says these are synthetic data, not real capture/sync. Production ignores this flag. `fixtureLibraryClient()` is per-instance, memory-only and resets on reload; it exposes known PDF metadata, saved/unsaved, notes, missing paper, cursor validation, idempotency and partial archive failure (`fixture-failure`). It makes no network requests; clicking a PDF link explicitly can request the local PDF endpoint.

## Design scope

Applied the supplied bibliography guide's two-column desktop list/detail layout, 760px single-column breakpoint, rounded 12px paper cards, pill filters/status badges, blue active outline/soft fill, 14px detail panel and yellow memo cards, with inherited font and dark-mode tokens. No remote font/style/script dependencies. The current contract lacks counts, seen/hidden state, project membership, read/note filters, PDF cache/version metadata, BibTeX, mutations, note anchors and exact message jumps; those demo controls are omitted, not simulated. Shared library sync, automatic tool capture and chat-side split-reader composition remain release/integration work, not claims made by this local screen.

## Verification

From `apps/postudio`:

```sh
npm run check
node --test tests/library.test.mjs
```

Focused tests build the actual browser component with existing Vite/Svelte and run it in jsdom; client/fixture tests use Vite SSR modules. They cover contract URLs and bounded selection, safe links/errors, search/pagination, missing records, activity/notes/PDF affordances, batch confirmation/exclusion/partial results, and preserving an uncertain batch ID across retry. No production calls or additional dependencies are required. Real API/PDF integration, screenshots at 1440px/390px and multi-peer release tests must be run by the coordinator after the other workers are integrated.
