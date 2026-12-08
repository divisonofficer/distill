import { selectionRects, type SelectionRect } from './reader-state';

export const normalizePdfQuote = (s: string) => s.normalize('NFKC').replace(/[\s\u00ad\u200b]/gu, '');

/** No fuzzy guesses: only highlight one exact normalized occurrence in the page. */
export function quoteRects(layer: HTMLElement, sheet: HTMLElement, quote: string, ignorePunctuation = false): SelectionRect[] {
 const normalize = ignorePunctuation ? (s:string) => s.normalize('NFKC').toLowerCase().replace(/[^\p{L}\p{N}]/gu,'') : normalizePdfQuote;
 const needle = normalize(quote);
 if (needle.length < 4 || needle.length > 12000) return [];
 const walker = layer.ownerDocument.createTreeWalker(layer, NodeFilter.SHOW_TEXT);
 const text: string[] = [];
 const offsets: { node: Node; start: number; end: number }[] = [];
 for (let node = walker.nextNode(); node; node = walker.nextNode()) {
  let start = 0;
  for (const char of node.textContent ?? '') {
   const end = start + char.length;
   for (const unit of normalize(char).split('')) {
    text.push(unit); offsets.push({node,start,end});
    if (text.length > 160_000) return [];
   }
   start = end;
  }
 }
 const haystack = text.join('');
 const index = haystack.indexOf(needle);
 if (index < 0 || haystack.indexOf(needle,index+1) >= 0) return [];
 const start = offsets[index], end = offsets[index + needle.length - 1];
 const range = layer.ownerDocument.createRange();
 range.setStart(start.node,start.start); range.setEnd(end.node,end.end);
 return selectionRects(range.getClientRects(),sheet.getBoundingClientRect());
}
