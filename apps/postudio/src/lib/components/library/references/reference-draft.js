/** @typedef {{title?: string|null, authors?: string[], year?: string|null, doi?: string|null, arxivId?: string|null}} PublicCitation */
/** @typedef {{kind: 'reference_search_draft', query: string, citation: PublicCitation, requiresExplicitSend: true}} ReferenceSearchDraft */

/** A closed allowlist: never spread the extraction, raw selection, PDF text, notes,
 * source/version IDs, anchors or chat context into a public-search draft.
 * The caller must supply only public bibliographic fields, not private context in title/authors.
 * @param {PublicCitation} input
 * @returns {ReferenceSearchDraft|null}
 */
export function prepareReferenceSearchDraft(input) {
	/** @param {unknown} value @param {number} limit */
	const text = (value, limit) => typeof value === 'string'
		? value.replace(/[\u0000-\u001f\u007f]/g, ' ').trim().slice(0, limit) : '';
	/** @type {PublicCitation} */
	const citation = {};
	const title = text(input.title, 1000);
	if (title) citation.title = title;
	const authors = Array.isArray(input.authors) ? input.authors.slice(0, 20).map((a) => text(a, 200)).filter(Boolean) : [];
	if (authors.length) citation.authors = authors;
	const year = text(input.year, 8);
	if (/^\d{4}$/.test(year)) citation.year = year;
	const doi = text(input.doi, 2048).replace(/^(?:https?:\/\/doi\.org\/|doi:)\s*/i, '').toLowerCase();
	if (/^10\.\d{4,9}\/[^\s]+$/.test(doi)) citation.doi = doi;
	const arxiv = text(input.arxivId, 100).replace(/^arXiv:/, '');
	if (/^\d{2}(?:0[1-9]|1[0-2])\.\d{4,5}(?:v[1-9]\d*)?$/.test(arxiv)) citation.arxivId = arxiv;
	const query = [citation.doi, citation.arxivId, citation.title, ...(citation.authors ?? []), citation.year].filter(Boolean).join(' · ');
	if (!query) return null;
	return { kind: 'reference_search_draft', query, citation, requiresExplicitSend: true };
}
