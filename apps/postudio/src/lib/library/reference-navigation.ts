import type { PaperSummary } from './client';
import type { ReaderLocation } from '$lib/components/library/reader/reader-state';
export interface ReaderFrame { paper: PaperSummary; location: ReaderLocation | null }
export function pushReader(frames: ReaderFrame[], paper: PaperSummary): ReaderFrame[] {
 if (frames.at(-1)?.paper.paperId === paper.paperId) return frames;
 return [...frames, { paper, location: null }].slice(-30);
}
export function backReader(frames: ReaderFrame[]): ReaderFrame[] { return frames.slice(0, -1); }
/** Persistence is local navigation only: never selection text, PDF context or citation metadata. */
export function navigationSnapshot(frames: ReaderFrame[], mobilePanel: 'library' | 'paper') {
 return { mobilePanel, frames: frames.map(({ paper, location }) => ({ paperId: paper.paperId, location: location ? {
  arxivId: location.arxivId, pdfFingerprint: location.pdfFingerprint, page: location.page,
  zoom: location.zoom, scrollTop: location.scrollTop,
  layout: location.layout, fit: location.fit, scrollRatio: location.scrollRatio,
 } : null })) };
}
export function readNavigation(value: unknown): { mobilePanel: 'library' | 'paper'; frames: { paperId: string; location: ReaderLocation | null }[] } | null {
 if (!value || typeof value !== 'object') return null;
 const raw = value as Record<string, unknown>;
 if (!Array.isArray(raw.frames) || raw.frames.length > 30 || !['library', 'paper'].includes(String(raw.mobilePanel))) return null;
 const frames = [];
 for (const item of raw.frames) {
  if (!item || typeof item.paperId !== 'string' || !item.paperId || item.paperId.length > 512) return null;
  const p = item.location;
  let location: ReaderLocation | null = null;
  if (p && typeof p.arxivId === 'string' && p.arxivId.length < 100 && typeof p.pdfFingerprint === 'string' && p.pdfFingerprint.length < 512
   && Number.isInteger(p.page) && p.page >= 1 && Number.isFinite(p.zoom) && p.zoom >= .5 && p.zoom <= 3 && Number.isFinite(p.scrollTop) && p.scrollTop >= 0) {
   location = { arxivId: p.arxivId, pdfFingerprint: p.pdfFingerprint, page: p.page, zoom: p.zoom, scrollTop: p.scrollTop,
    ...(p.layout === 'one' || p.layout === 'two' ? {layout:p.layout} : {}),
    ...(typeof p.fit === 'boolean' ? {fit:p.fit} : {}),
    ...(Number.isFinite(p.scrollRatio) && p.scrollRatio >= 0 && p.scrollRatio <= 1 ? {scrollRatio:p.scrollRatio} : {}),
   };
  }
  frames.push({ paperId: item.paperId, location });
 }
 return { mobilePanel: raw.mobilePanel as 'library' | 'paper', frames };
}
