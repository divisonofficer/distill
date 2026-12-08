import { writable, get } from 'svelte/store';
import { validArxivId } from '../components/library/reader/reader-state';

export interface PaperMeta { title: string; authors: string[]; submittedDate: string | null; doi: string | null; journalRef: string | null }
/** Every venue label keeps its source so a search match is never shown as an author statement. */
export interface Venue { label: string; source: string; preprint?: boolean }

export const paperMeta = writable<Record<string, PaperMeta>>({});
export const paperVenues = writable<Record<string, Venue | null>>({});

const requested = new Set<string>();
const venueRequested = new Set<string>();
const venueQueue: string[] = [];
let venueRunning = false;

const workId = (id: string) => id.replace(/v[1-9]\d*$/, '');

/** Batches of 40, with two delayed retries for IDs the server could not finish in time. */
export async function ensurePaperMetadata(ids: string[], fetcher: typeof fetch = fetch) {
 let missing = [...new Set(ids)].filter(id => validArxivId(id) && !requested.has(id));
 missing.forEach(id => requested.add(id));
 for (let attempt = 0; missing.length && attempt < 3; attempt++) {
  if (attempt) await new Promise(resolve => setTimeout(resolve, 4000 * attempt));
  const pending: string[] = [];
  for (let start = 0; start < missing.length; start += 40) {
   const chunk = missing.slice(start, start + 40);
   try {
    const response = await fetcher(`/api/library/arxiv-batch?ids=${chunk.map(encodeURIComponent).join(',')}`);
    if (!response.ok) throw new Error('batch');
    const data = await response.json() as { papers: Record<string, PaperMeta>; pending: string[] };
    const valid = Object.fromEntries(Object.entries(data.papers ?? {}).filter(([id, meta]) => chunk.includes(id) && typeof meta?.title === 'string' && meta.title.trim() && Array.isArray(meta.authors)));
    paperMeta.update(state => ({ ...state, ...valid }));
    pending.push(...chunk.filter(id => !valid[id]));
   } catch { pending.push(...chunk); }
  }
  missing = pending;
 }
 // Allow a later view to try again rather than caching a failure for the whole session.
 missing.forEach(id => requested.delete(id));
}

type Publication = {
 journalRef: string | null;
 arxivDoi: { doi: string; record: { venue: string | null; year: number | null } } | null;
 search: { status: 'matched' | 'multiple' | 'none' | 'unavailable'; candidates: { venue: string; year: number | null }[] };
};
export function venueFromPublication(data: Publication): Venue | null {
 if (data.journalRef) return { label: data.journalRef, source: 'arXiv 저자 기재' };
 const record = data.arxivDoi?.record;
 if (record?.venue) return { label: `${record.venue}${record.year ? ` · ${record.year}` : ''}`, source: 'arXiv 등록 DOI' };
 const [first] = data.search.candidates;
 if (data.search.status === 'matched' && first) return { label: `${first.venue}${first.year ? ` · ${first.year}` : ''}`, source: 'Crossref 제목·저자 일치' };
 if (data.search.status === 'multiple') return { label: `게재 후보 ${data.search.candidates.length}건`, source: 'Crossref · 논문 정보에서 확인' };
 if (data.search.status === 'none') return { label: '게재 기록 없음', source: 'arXiv 프리프린트일 수 있어요', preprint: true };
 return null;
}

/** One request at a time: the public registry rate-limits bursts. */
export function ensureVenues(ids: string[], fetcher: typeof fetch = fetch) {
 for (const id of ids) {
  if (!validArxivId(id) || venueRequested.has(id)) continue;
  const known = get(paperMeta)[id];
  if (known?.journalRef) { paperVenues.update(state => ({ ...state, [id]: { label: known.journalRef!, source: 'arXiv 저자 기재' } })); continue; }
  venueRequested.add(id); venueQueue.push(id);
 }
 if (venueRunning) return;
 venueRunning = true;
 void (async () => {
  while (venueQueue.length) {
   const id = venueQueue.shift()!;
   try {
    const response = await fetcher(`/api/library/arxiv/${encodeURIComponent(id)}/publication`);
    if (!response.ok) throw new Error('publication');
    const venue = venueFromPublication(await response.json());
    if (venue) paperVenues.update(state => ({ ...state, [id]: venue }));
    else venueRequested.delete(id);
   } catch { venueRequested.delete(id); }
  }
  venueRunning = false;
 })();
}

export function authorLine(authors: string[]) {
 if (!authors.length) return '';
 const name = authors[0].includes(',') ? authors[0].split(',')[0].trim() : authors[0].split(/\s+/).at(-1) ?? authors[0];
 return authors.length > 1 ? `${name} 외 ${authors.length - 1}명` : name;
}
export const metaYear = (meta?: PaperMeta) => meta?.submittedDate?.match(/^(\d{4})/)?.[1] ?? '';
export const metaTitle = (id: string, fallback: string) => get(paperMeta)[id]?.title ?? get(paperMeta)[workId(id)]?.title ?? fallback;
