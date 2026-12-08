/** Conservative suggestions only, never full bibliography extraction or identity verification.
 * @param {string} text
 */
export function identifierSuggestions(text) {
 const dois = [...new Set((text.match(/\b10\.\d{4,9}\/[^\s<>"']+/gi) ?? [])
  // Citation punctuation is ambiguous: leave correction to the user rather than silently trim it.
  .filter((id) => !/[.,;)]$/.test(id)).map((id) => id.toLowerCase()))];
 const arxivs = [...new Set([...text.matchAll(/(?:\barXiv:\s*|\bCoRR,\s*abs\/|https:\/\/arxiv\.org\/(?:abs|pdf)\/)(\d{2}(?:0[1-9]|1[0-2])\.\d{4,5}(?:v[1-9]\d*)?)(?=$|[\s.,;)\]])/gi)].map((m) => m[1]))];
 return {
  doi: dois.length === 1 ? dois[0] : '', arxivId: arxivs.length === 1 ? arxivs[0] : '',
  multiple: dois.length > 1 || arxivs.length > 1,
  citationKey: /^\s*\[([\w+.-]{1,40})\]/.exec(text)?.[1] ?? 'selected',
 };
}

const DOI = /10\.\d{4,9}\/[^\s<>"'?#]+/i;
/** @param {string} value */
const trimPunctuation = (value) => value.replace(/[.,;:)\]}>]+$/u, '');
/**
 * A link or identifier the owner pasted for a reference Crossref could not resolve. Returns an
 * identifier the server can fetch metadata for (DOI or arXiv ID), or an `error` that says why not.
 * The URL itself is never fetched or trusted: only the identifier inside it is used.
 * @param {unknown} input
 * @returns {{ doi?: string; arxivId?: string; error?: 'empty' | 'ieee' | 'no-identifier-in-link' | 'unrecognized' }}
 */
export function parseManualIdentifier(input) {
 const text = String(input ?? '').trim();
 if (!text || text.length > 600) return { error: 'empty' };
 let decoded = text;
 try { decoded = decodeURIComponent(text); } catch { /* keep the raw text */ }
 const arxiv = /(?:arxiv(?:\.org\/(?:abs|pdf)\/|:\s*)|alphaxiv\.org\/(?:abs|pdf)\/|^)(\d{2}(?:0[1-9]|1[0-2])\.\d{4,5}(?:v[1-9]\d*)?)(?:\.pdf)?(?=$|[\s/?#.,;)\]])/i.exec(decoded);
 if (arxiv) return { arxivId: arxiv[1] };
 const doi = DOI.exec(decoded);
 if (doi) return { doi: trimPunctuation(doi[0]).toLowerCase() };
 if (/ieeexplore\.ieee\.org\/(?:abstract\/)?(?:document|abs)\/\d+/i.test(text)) return { error: 'ieee' };
 return { error: /^https?:\/\//i.test(text) ? 'no-identifier-in-link' : 'unrecognized' };
}
/** @type {Record<'empty' | 'ieee' | 'no-identifier-in-link' | 'unrecognized', string>} */
export const manualIdentifierMessage = {
 ieee: 'IEEE 링크에는 DOI가 들어 있지 않아요. 논문 페이지에 적힌 DOI(10.1109/…)를 붙여넣어 주세요.',
 'no-identifier-in-link': '이 링크에서 DOI나 arXiv ID를 찾지 못했어요. 논문 페이지에 적힌 DOI를 붙여넣어 주세요.',
 unrecognized: 'DOI(10.xxxx/…)나 arXiv ID·링크를 붙여넣어 주세요.',
 empty: 'DOI(10.xxxx/…)나 arXiv ID·링크를 붙여넣어 주세요.'
};
