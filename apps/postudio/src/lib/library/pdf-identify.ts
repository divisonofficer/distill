/** Finds the identifier a library paper needs (arXiv ID or DOI) in text taken from a PDF's first pages. */
export type PdfIdentifier = { arxivId?: string; doi?: string };

const ARXIV_STAMP = /arxiv\s*:\s*(\d{4}\.\d{4,5})(v\d{1,3})?/i;
const ARXIV_BARE = /^\s*(?:arxiv\s*:\s*)?(\d{4}\.\d{4,5})(v\d{1,3})?\s*$/i;
const ARXIV_URL = /arxiv\.org\/(?:abs|pdf)\/(\d{4}\.\d{4,5})(v\d{1,3})?/i;
const DOI = /\b(10\.\d{4,9}\/[^\s"<>]+)/i;

function cleanDoi(raw: string): string {
	return raw.replace(/[).,;:\]}'"]+$/, '').replace(/^doi\.org\//i, '');
}

/** `loose` also accepts a bare arXiv number, for text the owner typed on purpose. */
export function findIdentifiers(text: string, loose = false): PdfIdentifier {
	const arxiv = text.match(ARXIV_STAMP) ?? text.match(ARXIV_URL) ?? (loose ? text.match(ARXIV_BARE) : null);
	if (arxiv) return { arxivId: `${arxiv[1]}${arxiv[2] ?? ''}` };
	const doi = text.match(DOI);
	return doi ? { doi: cleanDoi(doi[1]) } : {};
}

export const hasIdentifier = (id: PdfIdentifier): boolean => Boolean(id.arxivId || id.doi);
