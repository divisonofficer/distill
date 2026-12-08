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
