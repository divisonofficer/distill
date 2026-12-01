/** Only inspect inert PDF link destinations explicitly named as citations. */
export function isCitationDestination(value: unknown): value is string {
 return typeof value === 'string' && /^cite\.[^\s\u0000-\u001f]{1,200}$/.test(value);
}

type TextItem = { str?: string; transform?: number[]; hasEOL?: boolean };

/** A verified destination still needs a nearby numbered bibliography row. */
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
  if (item.hasEOL) { rows.push(row); row = null; }
 }
 if (row) rows.push(row);
 const label = /^\s*\[\d{1,4}\]\s+\S/;
 const start = rows.findIndex(row => row.y <= y + 2 && row.y >= y - 28 && label.test(row.text));
 if (start < 0) return null;
 const result = [rows[start].text.trim()];
 let bottom = rows[start].y;
 for (const row of rows.slice(start + 1, start + 7)) {
  if (label.test(row.text) || row.y >= rows[start].y || row.y < rows[start].y - 85 || /^\d+\s*$/.test(row.text)) break;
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
