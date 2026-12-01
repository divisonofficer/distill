<script lang="ts">
 import { untrack } from 'svelte';
 import ReferenceCard from './ReferenceCard.svelte';
 import ChatDraftReview from './ChatDraftReview.svelte';
 import { identifierSuggestions } from './selection-reference.js';
 import { resolveReference, type ReferenceResolution } from '$lib/library/client';
 import type { PaperSelectionAnchor } from '../reader/reader-state';
 import type { ReferenceSearchDraft } from './reference-draft.js';
 let { selection, linkedDoi, onopen, onclose }: { selection: PaperSelectionAnchor; linkedDoi?: string; onopen: (paperId: string) => void; onclose: () => void } = $props();
 // Parent keys this editor by selection: each new selection is a fresh, explicit review.
 const suggested = untrack(() => identifierSuggestions(selection.text));
 let raw = $state(untrack(() => selection.text)), citationKey = $state(suggested.citationKey);
 let doi = $state(untrack(() => linkedDoi ?? suggested.doi)), arxivId = $state(suggested.arxivId);
 let title = $state(''), authors = $state(''), year = $state('');
 let resolution = $state.raw<ReferenceResolution | null>(null), busy = $state(false), error = $state('');
 let draft = $state.raw<ReferenceSearchDraft | null>(null);
 let revision = 0;
 let citation = $derived({ title: title.trim() || null, authors: authors.split(';').map((a) => a.trim()).filter(Boolean), year: year.trim() || null, doi: doi.trim() || null, arxivId: arxivId.trim() || null });
 let hasMetadata = $derived(!!(citation.doi || citation.arxivId || citation.title || (citation.authors.length && citation.year)));
 function invalidate() { revision++; resolution = null; draft = null; error = ''; busy = false; }
 async function lookup() {
  const request = ++revision;
  busy = true; error = ''; resolution = null; draft = null;
  try {
   const result = await resolveReference({
    sourcePaperVersionId: `arxiv:${selection.arxivId}:${selection.pdfFingerprint}`,
    citationKey: citationKey.trim() || 'selected', rawText: raw, pageIndex: selection.page - 1, ...citation,
   });
   if (request === revision) resolution = result;
  } catch { if (request === revision) error = 'Local lookup unavailable. This does not mean the reference is absent.'; }
  finally { if (request === revision) busy = false; }
 }
</script>
<section class="lookup" aria-label="Review selected bibliography entry">
 <header><h2>Selected bibliography entry · p.{selection.page}</h2><button type="button" onclick={onclose}>Close reference</button></header>
 <p>Select the actual bibliography row, not just an in-text number. Only identifier suggestions are extracted; title, authors and year require your review. No external search runs here.</p>
 {#if suggested.multiple}<p role="alert">Multiple identifiers were selected. Narrow the selection or enter the intended identifier manually.</p>{/if}
 <form onsubmit={(e) => { e.preventDefault(); void lookup(); }} oninput={invalidate}>
  <label>Original selected citation (local only)<textarea bind:value={raw} maxlength="8000" rows="3"></textarea></label>
  <label>Citation label<input bind:value={citationKey} maxlength="100" /></label>
  <label>Public title<input bind:value={title} maxlength="1000" placeholder="Enter only the cited paper title, not surrounding text" /></label>
  <label>Public authors (separate with semicolons)<input bind:value={authors} maxlength="2000" /></label>
  <label>Year<input bind:value={year} maxlength="4" inputmode="numeric" /></label>
  <label>DOI (review/correct suggestion)<input bind:value={doi} maxlength="2048" /></label>
  <label>arXiv ID (review/correct suggestion)<input bind:value={arxivId} maxlength="100" /></label>
  <p>Trailing citation punctuation is not guessed away. Correct identifiers before checking. Public fields alone may later be attached to a search draft.</p>
  <button type="submit" disabled={busy || !hasMetadata || !selection.pdfFingerprint}>{busy ? 'Checking local library…' : 'Check local library'}</button>
  {#if !hasMetadata}<p>A citation number or raw text alone is not enough. Enter public metadata or an exact identifier.</p>{/if}
 </form>
 {#if error}<p role="alert">{error}</p>{/if}
 {#if resolution}
  <ReferenceCard {citationKey} rawText={raw} {citation} {resolution} onOpenInLibrary={onopen} onPrepareChatSearch={(value) => draft = value} />
 {/if}
 {#if draft}<ChatDraftReview {draft} oncancel={() => draft = null} />{/if}
</section>
<style>
 .lookup { padding: 1rem; border-block: 1px solid #aaa; font-size: .875rem; }
 header { display: flex; gap: .5rem; align-items: center; justify-content: space-between; } h2 { font-size: 1rem; font-weight: 600; }
 form { display: grid; gap: .5rem; margin-block: .75rem; } label { display: grid; gap: .25rem; }
 input, textarea, button { border: 1px solid #888; border-radius: .25rem; padding: .5rem; font: inherit; }
 input, textarea { width: 100%; background: transparent; } button { cursor: pointer; } button:disabled { opacity: .5; cursor: not-allowed; }
 p { margin-block: .5rem; } :is(input,textarea,button):focus-visible { outline: 2px solid #2b59c3; outline-offset: 2px; }
</style>
