export interface ReaderPosition { page: number; zoom: number }
/** Local return navigation only. Fingerprint prevents reattaching to a changed PDF. */
export interface ReaderLocation extends ReaderPosition {
 arxivId: string; pdfFingerprint: string; scrollTop: number;
 layout?: 'one' | 'two'; fit?: boolean; scrollRatio?: number;
}
export interface SelectionRect { x: number; y: number; width: number; height: number }
export interface PaperSelectionAnchor {
 arxivId: string;
 /** PDF.js document fingerprint, including for unversioned (latest) URLs. */
 pdfFingerprint: string | null;
 page: number;
 text: string;
 /** Browser text rectangles, not PDF user-space or semantic figure coordinates. */
 coordinateSpace: 'viewport-normalized';
 rects: SelectionRect[];
}
export function validArxivId(id: string): boolean {
 const match = /^(\d{2})(\d{2})\.(\d{4,5})(?:v([1-9]\d{0,5}))?$/.exec(id);
 if (!match || match[0] !== id) return false;
 const year = Number(match[1]), month = Number(match[2]);
 return year >= 7 && month >= 1 && month <= 12 && !(year === 7 && month < 4)
  && match[3].length === (year < 15 ? 4 : 5) && Number(match[3]) > 0;
}
export function pdfPath(id: string): string {
 if (!validArxivId(id)) throw new Error('invalid_arxiv_id');
 return `/api/library/pdf/arxiv/${encodeURIComponent(id)}`;
}
export function positionKey(id: string, fingerprint: string): string {
 return `postudio:pdf-reader:${id}:${fingerprint}`;
}
export function boundedPosition(value: unknown, pages: number): ReaderPosition {
 const item = value && typeof value === 'object' ? value as Partial<ReaderPosition> : {};
 return {
  page: typeof item.page === 'number' && Number.isFinite(item.page) ? Math.max(1, Math.min(Math.max(1, pages), Math.round(item.page))) : 1,
  zoom: typeof item.zoom === 'number' && Number.isFinite(item.zoom) ? Math.max(0.5, Math.min(3, item.zoom)) : 1,
 };
}
export function selectionRects(rects: Iterable<Pick<DOMRect, 'left'|'top'|'right'|'bottom'>>, bounds: Pick<DOMRect, 'left'|'top'|'width'|'height'>): SelectionRect[] {
 if (bounds.width <= 0 || bounds.height <= 0) return [];
 const result: SelectionRect[] = [];
 for (const rect of rects) {
  const x = Math.max(0, (rect.left - bounds.left) / bounds.width);
  const y = Math.max(0, (rect.top - bounds.top) / bounds.height);
  const right = Math.min(1, (rect.right - bounds.left) / bounds.width);
  const bottom = Math.min(1, (rect.bottom - bounds.top) / bounds.height);
  if (right > x && bottom > y) result.push({ x, y, width: right - x, height: bottom - y });
  if (result.length >= 200) break;
 }
 return result;
}
