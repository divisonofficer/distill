import { selectionRects, type SelectionRect } from './reader-state';

export const normalizePdfQuote = (s: string) => s.normalize('NFKC').replace(/[\s­​]/gu, '');
/** Case, punctuation and hyphen insensitive: survives line-break hyphenation and re-extracted text. */
export const normalizeLooseQuote = (s: string) => s.normalize('NFKC').toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');

type Index = { haystack: string; offsets: { node: Node; start: number; end: number }[] };
export type QuoteMatch = { rects: SelectionRect[]; /** Share of the quote that was located exactly (1 = all of it). */ coverage: number };

function buildIndex(layer: HTMLElement, normalize: (s: string) => string): Index | null {
 const walker = layer.ownerDocument.createTreeWalker(layer, NodeFilter.SHOW_TEXT);
 const text: string[] = [];
 const offsets: Index['offsets'] = [];
 for (let node = walker.nextNode(); node; node = walker.nextNode()) {
  let start = 0;
  for (const char of node.textContent ?? '') {
   const end = start + char.length;
   for (const unit of normalize(char).split('')) {
    text.push(unit); offsets.push({ node, start, end });
    if (text.length > 160_000) return null;
   }
   start = end;
  }
 }
 return { haystack: text.join(''), offsets };
}

function uniqueIndex(haystack: string, needle: string): number {
 const index = haystack.indexOf(needle);
 return index < 0 || haystack.indexOf(needle, index + 1) >= 0 ? -1 : index;
}

function rangeRects(layer: HTMLElement, sheet: HTMLElement, index: Index, from: number, length: number): SelectionRect[] {
 const start = index.offsets[from], end = index.offsets[from + length - 1];
 if (!start || !end) return [];
 const range = layer.ownerDocument.createRange();
 range.setStart(start.node, start.start); range.setEnd(end.node, end.end);
 return selectionRects(range.getClientRects(), sheet.getBoundingClientRect());
}

/** No fuzzy guesses: only highlight one exact normalized occurrence in the page. */
export function quoteRects(layer: HTMLElement, sheet: HTMLElement, quote: string, ignorePunctuation = false): SelectionRect[] {
 const normalize = ignorePunctuation ? normalizeLooseQuote : normalizePdfQuote;
 const needle = normalize(quote);
 if (needle.length < 4 || needle.length > 12000) return [];
 const index = buildIndex(layer, normalize);
 if (!index) return [];
 const at = uniqueIndex(index.haystack, needle);
 return at < 0 ? [] : rangeRects(layer, sheet, index, at, needle.length);
}

const CHUNK_WORDS = 7;
const MIN_CHUNK = 20;
const MIN_COVERAGE = 0.4;

/**
 * Finds where a quote sits on a page, still without guessing. Tries, in order:
 * the exact text; the text ignoring punctuation/hyphens/case (line-break hyphenation,
 * re-extracted text); then runs of the quote's own words, each of which must occur exactly
 * once on the page. The last step is what rescues quotes that crossed a column break or lost
 * words in extraction, and it reports how much of the quote it found so the UI can say so.
 */
export function locateQuote(layer: HTMLElement, sheet: HTMLElement, quote: string): QuoteMatch {
 const none: QuoteMatch = { rects: [], coverage: 0 };
 const exact = quoteRects(layer, sheet, quote);
 if (exact.length) return { rects: exact, coverage: 1 };
 const loose = quoteRects(layer, sheet, quote, true);
 if (loose.length) return { rects: loose, coverage: 1 };
 const total = normalizeLooseQuote(quote).length;
 if (total < MIN_CHUNK) return none;
 const index = buildIndex(layer, normalizeLooseQuote);
 if (!index) return none;
 const words = quote.split(/\s+/).filter(Boolean);
 const ranges: { at: number; length: number }[] = [];
 for (let i = 0; i < words.length; i += CHUNK_WORDS) {
  // A trailing remainder joins the previous chunk instead of becoming a too-short, ambiguous one.
  const take = words.length - (i + CHUNK_WORDS) < CHUNK_WORDS / 2 ? words.length - i : CHUNK_WORDS;
  const chunk = normalizeLooseQuote(words.slice(i, i + take).join(' '));
  if (chunk.length >= MIN_CHUNK) {
   const at = uniqueIndex(index.haystack, chunk);
   if (at >= 0) ranges.push({ at, length: chunk.length });
  }
  i += take - CHUNK_WORDS;
 }
 const covered = ranges.reduce((sum, range) => sum + range.length, 0);
 if (!ranges.length || covered / total < MIN_COVERAGE) return none;
 const rects = ranges.flatMap((range) => rangeRects(layer, sheet, index, range.at, range.length));
 return rects.length ? { rects, coverage: Math.min(1, covered / total) } : none;
}
