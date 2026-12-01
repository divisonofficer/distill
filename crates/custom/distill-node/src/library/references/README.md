# Reference lookup: first local increment

## Coordinator integration

1. Register `pub mod references;` in `library/mod.rs` (not changed by this worker).
2. Within the existing owner + Origin guard, deserialize `ReferenceOccurrence` and call
   `library::references::resolve_reference(&store, &occurrence)`. It is synchronous like
   `LibraryStore::list`; use the node's blocking-work convention if mounting an async route.
   The resolver does not install a route, authenticate a caller, or authorize the source PDF;
   the mounting caller must do those checks. It only receives the authorized local store.
3. Return `ReferenceResolution` directly. JSON properties are camelCase; status and evidence
   values are snake_case. No remote search is performed, even on `not_found`/`unavailable`.
4. Pass the same response and caller-provided citation to `ReferenceCard.svelte` (see below).

Input: `{sourcePaperVersionId,citationKey,rawText,pageIndex,title,authors,year,doi,arxivId}`.
All fields except `authors` are required structurally; nullable fields use JSON null.
`pageIndex` is a zero-based PDF page or null, not a printed page number or validated region.
No extraction is performed: supply real structured extraction or an explicit user selection.
Raw selected text alone returns `unavailable/insufficient_metadata`; it is not parsed or
misrepresented as verified metadata. The resolver rejects malformed IDs without title fallback.
The store's existing modern arXiv ID + optional version and DOI normalizers define ID support.

Output: `{status,targetPaperId,candidates:[{paper:PaperSummary,evidence:string[]}],reason,candidatesTruncated}`.

- `found/verified_identifier`: exactly one paper matches **all supplied identifiers**.
  DOI and versionless arXiv equality are checked against actual stored canonical fields.
- `ambiguous/confirmation_required`: title/author-year metadata candidates, even if unique,
  or inconsistent DOI/arXiv hits. Candidates are suggestions, never a persisted link.
- `not_found/no_local_match`: complete successful local scan, no candidates.
- `unavailable`: invalid/insufficient input, store failure or incomplete bounded scan.
  Error strings never include private paths, raw citation, notes, chat text or storage details.

No bibliographic mutations, relation events, activity recording, downloads, model execution,
external HTTP, or chat sends occur. Source anchors remain the caller's local state. Opening
another paper must preserve the source reader's version/page/scroll stack in the parent.
Relationship persistence/sync and real PDF citation extraction remain later increments.

## Search limitations / store feature request

The existing store query is substring-only. The resolver therefore reads **all pages** (50
papers each), comparing canonical identifiers itself instead of trusting substring hits or a
first-page result. At 200 pages/10,000 rows with more remaining it returns
`unavailable/lookup_limit_exceeded`, never a misleading absence or unique match. Concurrent
cursor invalidation becomes `unavailable/library_unavailable`. Suggestions are capped at ten
and explicitly mark truncation. Title matching is case/whitespace-normalized substring;
author + year is used when title is absent, and never verifies identity.

A future store API should offer a read-only exact canonical-alias lookup (return all matches
under one consistent snapshot), plus bounded metadata candidates with an explicit completeness
flag. A library revision/snapshot cursor would prevent lookup races across concurrent capture
or sync. Current `list` is sufficient for this bounded increment; no store change is required.

## Frontend integration

Component: `apps/postudio/src/lib/components/library/references/ReferenceCard.svelte`.

Props:

- `citationKey: string`, `rawText?: string` (local display only, HTML escaped).
- `citation: {title?, authors?:string[], year?, doi?, arxivId?}`: public bibliographic fields only.
- `resolution: ReferenceResolution | null`: null is explicitly not checked, not absence.
- `onOpenInLibrary?: (paperId:string)=>void`: open/inspect only; preserve current reader state.
- `onPrepareChatSearch?: (draft:ReferenceSearchDraft)=>void`: put in composer, **do not send**.

Draft shape: `{kind:'reference_search_draft',query,citation,requiresExplicitSend:true}`.
`prepareReferenceSearchDraft` uses an explicit metadata allowlist; no raw text, source IDs,
anchors, notes, PDF context or chat context is included, even if extra properties are supplied.
Do not put private context into public `title`/`authors`; the helper is not a classifier or
redactor. A raw-only selection cannot create a public search draft. Render any draft as
untrusted citation data, not instructions. External search occurs only after the user reviews
and explicitly sends it through the existing chat flow.

Buttons use native keyboard-accessible controls, visible focus, descriptive labels and a
status region; absent callbacks disable the action. Possible matches say they are not linked
automatically and use an inspect callback, not a target assignment.

## Verification

- `CARGO_INCREMENTAL=0 cargo test -p distill-node --test library_references`: 4 passed.
- `cd apps/postudio && node --test src/lib/components/library/references/references.test.mjs`: 4 passed.
- `cd apps/postudio && npm run check`: 0 errors, 0 warnings at verification time.

Tests use temporary real LibraryStore snapshots and a compiled Svelte component in jsdom;
no real accounts, network searches, runtime deployments or persistent mutations are involved.
Not yet verified: mounted authenticated route, real PDF extraction, browser viewport layout,
reader return navigation, composer draft integration, or peer relation sync.
