# Reference frontend integration (local increment)

## User path now mounted

1. Open a real library paper from `/library` using **PDF 열기**.
2. Select the actual bibliography row in its PDF text layer and click
   **참고문헌 행으로 검토**. On narrow screens this switches to **서재 / 참고문헌**;
   the reader is hidden, not destroyed. A selected in-text `[12]` is not a bibliography:
   it yields no invented metadata, and cannot initiate lookup without user-entered metadata.
3. Review the selected row and correct public title/authors/year/DOI/arXiv fields.
   Exact identifier suggestions are conservative, never full reference extraction. Unmarked
   numeric arXiv-like strings are not assumed to be IDs; multiple IDs and ambiguous terminal
   DOI punctuation require correction. Raw selection is displayed and sent only to the local
   authenticated resolver, not copied to a public search draft.
4. **Check local library** calls the registered same-origin
   `POST /api/library/references/resolve`. Errors say unavailable, not absent. Editing any
   field invalidates an older resolution; stale async responses are discarded.
5. A verified identifier opens the actual authorized `client.detail(paperId)` result in the
   reader. Possible candidates say **Inspect in library**, never create a relationship.
   Metadata-only targets have a no-supported-PDF detail panel rather than a fabricated PDF.
6. **Previous paper** returns along a bounded 30-frame stack. Each frame keeps exact PDF
   fingerprint, page, zoom and vertical scroll; the reader applies a return location only
   when the loaded fingerprint matches. Local session storage keeps only opaque paper IDs,
   reader positions and mobile panel (not raw selections, notes or chat context). Returning
   after chat navigation reauthorizes saved IDs through the real library detail endpoint.
7. Unknown/possible/unavailable references can prepare an explicit, reviewable external-search
   draft. The reviewer loads **existing chats only**, lets the user choose one, and appends
   public metadata to that chat's existing composer via `setChatDraft`. Existing text is never
   replaced, nonempty drafts require explicit append consent, stale draft snapshots are
   rejected, and active edit/fork composer modes are blocked. The preparation action performs
   no chat POST, message save, model invocation or external search. A separate link opens the
   selected chat for the user to review and explicitly send.

## Files and integration contracts

- `src/routes/library/+page.svelte`: mounts selection editor, reader stack, mobile switches,
  authenticated target lookup and tab-local navigation restoration.
- `reader/PaperReader.svelte`: existing `onselect` now has a bibliography-review action;
  new `initialLocation?: ReaderLocation|null` and `onposition?: (ReaderLocation)=>void` props.
  Return location is `{arxivId,pdfFingerprint,page,zoom,scrollTop}`. Page is one-based here;
  resolver occurrence `pageIndex` is converted to zero-based.
- `src/lib/library/client.ts`: exported `ReferenceOccurrence`, `ReferenceResolution`, and
  `resolveReference(occurrence, fetcher?)`. Existing fixture client deliberately does not
  pretend to implement resolver results.
- `ReferenceLookup.svelte`: keyed per real PDF selection, public metadata review and local
  resolve. Source occurrence key uses arXiv + actual PDF fingerprint, not an invented version.
- `ChatDraftReview.svelte` and `src/lib/library/reference-chat-draft.ts`: explicit review and
  compare-and-swap append to selected existing chat. No changes to existing chat route needed.
- `src/lib/library/reference-navigation.ts`: bounded frame stack and allowlisted local
  snapshot. Reader draft selection text is never persisted in this snapshot.

Public title/authors must contain public bibliography, not private context. The metadata
allowlist prevents accidental inclusion of extra note/chat/selection fields; it cannot classify
or redact a private sentence that a user deliberately enters as a title. The draft preview
makes that boundary explicit. Ordinary chat text attachments and selected branch are untouched.

## Verification performed

From `apps/postudio`:

- `node --test src/lib/components/library/references/references.test.mjs`: 10 passed.
- `node --test src/lib/components/library/references/reference-route.test.mjs`: 1 passed.
- `node --test src/lib/components/library/reader/reader.test.mjs tests/library.test.mjs`:
  14 passed (6 reader, 8 library).
- `npm run check`: 0 errors, 0 warnings.

The route test mounts the real library page, editor, HTTP client and reference card in jsdom;
only library-list fixture button and PDF rendering are stubbed. It exercises actual selection
callback → local resolver POST → verified target detail GET → target reader → Back, and checks
source fingerprint/page/zoom/scroll, selected mobile panel, and no selected text in navigation
storage. Other tests cover invalid/numeric-only extraction, metadata correction, draft privacy,
existing draft consent and concurrent edits, selected chat composer state, and no automatic send.

## Remaining gaps (not claimed complete)

- No automatic bibliography-section extraction, in-text-number → bibliography mapping,
  extraction confidence model, or automatic title/author/year parsing. Selection/manual review
  is the only real entry path. No persistent reference relation or sync mutation is produced.
- A bounded Back stack is implemented, not multi-document reader tabs. The source selection
  editor survives responsive toggles but is intentionally not restored after a full reload.
- Library/reader split exists; the selected chat is still opened by navigation, not a shared
  live chat/reader split. Its draft uses the existing in-memory chat store: same-tab SPA
  navigation preserves it, a full reload/new tab does not promise durable draft restoration.
- No resizable 45/55 chat-reader boundary, actual 390px/1440px browser viewport verification,
  PDF rendering/scroll visual integration test, or real PDF selection smoke was performed.
  CSS hides panels without destroying reader state; jsdom verifies state wiring, not geometry.
- No region-image questions, selection-question chips, saved notes, source return highlights,
  full PDF text extraction, authentication end-to-end test, or cross-device navigation sync.
- If any persisted navigation target becomes unavailable, restoration is abandoned rather
  than silently substituting another paper. Current live route state is never overwritten
  by a delayed restore after the user has opened another document.

No Rust changes, new dependencies, server deployments, commits or pushes in this increment.
