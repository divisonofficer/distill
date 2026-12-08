/** Only inspect inert PDF link destinations explicitly named as citations. */
export function isCitationDestination(value: unknown): value is string {
 return typeof value === 'string' && /^cite\.[^\s\u0000-\u001f]{1,200}$/.test(value);
}

export function isInternalDestination(value: unknown): value is string | unknown[] {
 if (typeof value === 'string') return /^[^\u0000-\u001f\u007f]{1,200}$/.test(value);
 if (!Array.isArray(value) || value.length < 2 || value.length > 6) return false;
 const [page, mode, ...coords] = value;
 return (Number.isInteger(page) && page >= 0 || page && Number.isInteger(page.num) && page.num > 0 && Number.isInteger(page.gen) && page.gen >= 0)
  && ['XYZ','Fit','FitH','FitV','FitR','FitB','FitBH','FitBV'].includes(mode?.name)
  && coords.every(n => n === null || Number.isFinite(n));
}

export const bibliographyLabel = /^\s*\[((?:\d{1,4}|[A-Za-z][A-Za-z0-9+.-]{0,23}\d[A-Za-z0-9]{0,5}))\]/;

const citationToken = /[A-Za-z][A-Za-z0-9+.-]{0,23}\d[a-z]?|\d{1,4}/g;
const citationGroup = /^\s*(?:[A-Za-z][A-Za-z0-9+.-]{0,23}\d[a-z]?|\d{1,4})(?:\s*[,;–-]\s*(?:[A-Za-z][A-Za-z0-9+.-]{0,23}\d[a-z]?|\d{1,4}))*\s*$/;

/** Labels inside bracketed citations: `[4]`, `[8][9]`, `[4, 5]`, `[Sch+15b]`. Ranges keep only their endpoints. */
export function citationLabels(text: string): {label: string; start: number; end: number}[] {
 const result: {label: string; start: number; end: number}[] = [];
 for (const group of text.matchAll(/\[([^\[\]]{1,60})\]/g)) {
  // `[0, 1]` is an interval; bibliography numbering starts at 1.
  if (!citationGroup.test(group[1]) || /(?:^|[^\d.])0(?!\d)/.test(group[1])) continue;
  const offset = group.index + 1;
  for (const token of group[1].matchAll(citationToken)) result.push({label:token[0], start:offset + token.index, end:offset + token.index + token[0].length});
 }
 return result;
}

type TextItem = { str?: string; transform?: number[]; hasEOL?: boolean };

/** A verified destination still needs a nearby labeled bibliography row. */
export function referenceAt(items: readonly TextItem[], y: number): {text: string; top: number; bottom: number} | null {
 if (!Number.isFinite(y)) return null;
 const rows: { y: number; text: string }[] = [];
 let row: { y: number; text: string } | null = null;
 for (const item of items.slice(0, 12000)) {
  const dy = item.transform?.[5];
  if (typeof item.str !== 'string' || !item.str.trim() && !row || typeof dy !== 'number') continue;
  if (row && Math.abs(row.y - dy) > 2) { rows.push(row); row = null; }
  row ??= { y: dy, text: '' };
  row.text += item.str;
  // A separately emitted label and its bibliography text can share a baseline.
 }
 if (row) rows.push(row);
 const start = rows.findIndex(row => row.y <= y + 2 && row.y >= y - 28 && bibliographyLabel.test(row.text));
 if (start < 0) return null;
 const result = [rows[start].text.trim()];
 let bottom = rows[start].y;
 for (const row of rows.slice(start + 1, start + 7)) {
  if (bibliographyLabel.test(row.text) || row.y >= rows[start].y || row.y < rows[start].y - 85 || /^\d+\s*$/.test(row.text)) break;
  if (row.text.trim()) { result.push(row.text.trim()); bottom = row.y; }
 }
 return {text:result.join(' ').replace(/([\p{L}])-\s+([\p{L}])/gu, '$1$2').slice(0, 4000), top:rows[start].y, bottom};
}

export function referenceDoi(links: readonly {url?: string; rect?: number[]}[], row: {text: string; top: number; bottom: number}): string | undefined {
 const exact = new Set<string>();
 for (const link of links.slice(0, 500)) {
  if (!link.rect || !link.url || link.rect[1] < row.bottom - 5 || link.rect[3] > row.top + 14) continue;
  try {
   const url = new URL(link.url);
   if (!['doi.org', 'dx.doi.org'].includes(url.hostname) || !['https:', 'http:'].includes(url.protocol) || url.username || url.password || url.port) continue;
   const doi = decodeURIComponent(url.pathname.slice(1)).toLowerCase();
   if (/^10\.\d{4,9}\/[^\s<>"']{1,250}$/.test(doi) && row.text.toLowerCase().includes(doi)) exact.add(doi);
  } catch { /* Non-DOI link. */ }
 }
 return exact.size === 1 ? [...exact][0] : undefined;
}
