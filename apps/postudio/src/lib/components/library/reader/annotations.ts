import type { Memo, NoteView } from './reader-notes';
import type { SelectionRect } from './reader-state';

export type Tool = 'select' | 'highlight' | 'pen' | 'erase' | 'note';
export const HIGHLIGHT_COLORS = ['yellow', 'green', 'pink', 'blue'] as const;
export const PEN_COLORS = ['black', 'red', 'blue', 'green', 'yellow', 'pink'] as const;
export const COLOR_VALUES: Record<string, string> = {
 yellow: '#ffeb3b', green: '#76dd8c', pink: '#ff80ab', blue: '#64b5f6', black: '#1a1a1c', red: '#d32f2f',
};
/** Pen widths in PDF points, so strokes keep their relative weight at any zoom. */
export const PEN_WIDTHS: Record<number, number> = { 1: 0.8, 2: 1.6, 3: 3 };
export const kindOf = (memo: Memo) => memo.kind ?? 'memo';
const unit = (v: number) => Math.max(0, Math.min(10000, Math.round(v * 10000)));

export function highlightRects(rects: SelectionRect[]): [number, number, number, number][] {
 const result: [number, number, number, number][] = [];
 for (const r of rects) {
  const x = unit(r.x), y = unit(r.y);
  const w = Math.min(unit(r.width), 10000 - x), h = Math.min(unit(r.height), 10000 - y);
  if (w > 0 && h > 0) result.push([x, y, w, h]);
 }
 return result.slice(0, 64);
}

/** Drops samples closer than `gap` units to keep strokes small enough to sync. */
export function simplify(points: [number, number, number][], gap = 6): [number, number, number][] {
 const kept: [number, number, number][] = [];
 for (const point of points) {
  const last = kept.at(-1);
  if (!last || Math.hypot(point[0] - last[0], point[1] - last[1]) >= gap) kept.push(point);
 }
 const final = points.at(-1);
 if (final && kept.at(-1) !== final && kept.length > 1) kept[kept.length - 1] = final;
 if (kept.length > 1500) { const step = kept.length / 1500; return Array.from({length: 1500}, (_, i) => kept[Math.floor(i * step)]); }
 return kept;
}

function segmentDistance(px: number, py: number, a: number[], b: number[]) {
 const dx = b[0] - a[0], dy = b[1] - a[1];
 const t = dx || dy ? Math.max(0, Math.min(1, ((px - a[0]) * dx + (py - a[1]) * dy) / (dx * dx + dy * dy))) : 0;
 return Math.hypot(px - (a[0] + t * dx), py - (a[1] + t * dy));
}

/** Topmost own annotation under a page point (0..10000). Memos are excluded; they have pins. */
export function hitAnnotation(views: NoteView[], page: number, x: number, y: number, tolerance = 90): NoteView | undefined {
 for (const view of [...views].reverse()) {
  const m = view.memo;
  if (m.page !== page) continue;
  if (kindOf(m) === 'highlight' && m.rects?.some(([rx, ry, rw, rh]) => x >= rx && x <= rx + rw && y >= ry - 20 && y <= ry + rh + 20)) return view;
  if (kindOf(m) === 'ink' && m.points?.some((p, i) => i > 0 && segmentDistance(x, y, m.points![i - 1], p) <= tolerance)) return view;
 }
}

/** Saved form of the target state given the server's current record, for undo/redo. */
export function transition(current: Memo | null, target: Memo | null): Memo | null {
 if (!current && !target) return null;
 if (!target) return current && !current.deleted ? tombstone(current) : null;
 return { ...target, deleted: false, revision: current?.revision ?? 0 };
}
export function tombstone(memo: Memo): Memo {
 const { color: _c, rects: _r, points: _p, width: _w, ...rest } = memo;
 return { ...rest, text: '', deleted: true };
}
