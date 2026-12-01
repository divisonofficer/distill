<script lang="ts">
	import { prepareReferenceSearchDraft, type PublicCitation, type ReferenceSearchDraft } from './reference-draft.js';

	type Candidate = {
		paper: { paperId: string; title: string; authors: string[]; doi?: string | null; arxivId?: string | null };
		evidence: ('exact_doi' | 'exact_arxiv' | 'possible_metadata')[];
	};
	type Resolution = {
		status: 'found' | 'not_found' | 'ambiguous' | 'unavailable';
		targetPaperId: string | null;
		candidates: Candidate[];
		reason: string;
		candidatesTruncated?: boolean;
	};
	let { citationKey, rawText, citation, resolution, onOpenInLibrary, onPrepareChatSearch }: {
		citationKey: string;
		/** Already extracted/explicitly selected citation, not a fabricated PDF extraction. */
		rawText?: string;
		citation: PublicCitation;
		/** Caller performs the authenticated local-only resolve request. Null means not checked. */
		resolution: Resolution | null;
		onOpenInLibrary?: (paperId: string) => void;
		/** Prepares composer state only; must not send or trigger external search. */
		onPrepareChatSearch?: (draft: ReferenceSearchDraft) => void;
	} = $props();
	let draft = $derived(prepareReferenceSearchDraft(citation));
	let verified = $derived(resolution?.status === 'found' && !!resolution.targetPaperId
		&& resolution.candidates.some((c) => c.paper.paperId === resolution.targetPaperId
			&& c.evidence.some((e) => e === 'exact_doi' || e === 'exact_arxiv')));
	let status = $derived(verified ? 'In your library · verified identifier'
		: resolution?.status === 'not_found' ? 'Not found in this local library'
		: resolution?.status === 'ambiguous' ? 'Possible matches · confirmation needed'
		: resolution?.status === 'unavailable' ? 'Library lookup unavailable · not evidence of absence'
		: 'Not checked');
</script>

<section class="reference-card" aria-label={`Reference ${citationKey}`}>
	<h3>Reference [{citationKey}]</h3>
	{#if citation.title}<p class="title">{citation.title}</p>{/if}
	{#if citation.authors?.length || citation.year}
		<p>{citation.authors?.join(', ')} {citation.year ?? ''}</p>
	{/if}
	{#if citation.doi}<p>DOI: {citation.doi}</p>{/if}
	{#if citation.arxivId}<p>arXiv: {citation.arxivId}</p>{/if}
	{#if rawText}<details><summary>Original citation / selected text</summary><p class="raw">{rawText}</p></details>{/if}
	<p role="status">{status}</p>
	{#if verified && resolution?.targetPaperId}
		<button type="button" disabled={!onOpenInLibrary} onclick={() => {
			if (resolution?.targetPaperId) onOpenInLibrary?.(resolution.targetPaperId);
		}}>Open in library</button>
	{:else}
		{#if resolution?.candidates.length}
			<ul aria-label="Possible reference matches">
				{#each resolution.candidates as candidate (candidate.paper.paperId)}
					<li>
						<span>{candidate.paper.title} — {candidate.paper.authors.join(', ')}</span>
						<small>Possible candidate; not linked automatically</small>
						<button type="button" disabled={!onOpenInLibrary} onclick={() => onOpenInLibrary?.(candidate.paper.paperId)}
							aria-label={`Inspect possible match: ${candidate.paper.title}`}>Inspect in library</button>
					</li>
				{/each}
			</ul>
			{#if resolution.candidatesTruncated}<p>More candidates exist; refine the citation before linking.</p>{/if}
		{/if}
		<button type="button" disabled={!draft || !onPrepareChatSearch} onclick={() => {
			if (draft) onPrepareChatSearch?.(draft);
		}}>Prepare chat search draft</button>
		<p class="hint">Draft only. Review and send in chat to search externally. No PDF text, original selection, private notes or chat context is attached.</p>
		{#if !draft}<p>Provide public citation metadata first. Raw selected text is not automatically sent.</p>{/if}
	{/if}
</section>

<style>
	.reference-card { padding: 1rem; border: 1px solid var(--border, #737373); border-radius: .5rem; overflow-wrap: anywhere; }
	h3 { margin: 0 0 .5rem; font-size: 1rem; }
	p { margin: .5rem 0; }
	.title { font-weight: 600; }
	.raw { white-space: pre-wrap; }
	li { margin-block: .75rem; }
	small { display: block; }
	button { padding: .5rem .75rem; border: 1px solid currentColor; border-radius: .25rem; cursor: pointer; font: inherit; background: transparent; color: inherit; }
	button:focus-visible, summary:focus-visible { outline: 2px solid currentColor; outline-offset: 3px; }
	button:disabled { opacity: .5; cursor: not-allowed; }
	.hint { font-size: .875rem; }
</style>
