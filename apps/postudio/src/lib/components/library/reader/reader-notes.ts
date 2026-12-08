export type AnnotationKind = 'memo' | 'highlight' | 'ink';
export interface Memo {
 id: string; arxivId: string; fingerprint: string; page: number;
 x: number; y: number; text: string; deleted: boolean; revision: number;
 /** Omitted for plain memos. Coordinates are page-relative 0..10000. */
 kind?: AnnotationKind; color?: string; rects?: [number, number, number, number][];
 points?: [number, number, number][]; width?: number;
}
export interface NoteView { memo: Memo; editable: boolean }
// An uploaded PDF's document id is `upload:<paperId>`; its notes live in a separate, local-only store.
const path = (id: string) => id.startsWith('upload:')
 ? `/api/library/papers/${encodeURIComponent(id.slice('upload:'.length))}/pdf-notes`
 : `/api/library/arxiv/${encodeURIComponent(id)}/notes`;
export async function loadNotes(id: string, signal: AbortSignal): Promise<NoteView[]> {
 const response = await fetch(path(id), {signal, cache:'no-store'});
 if (!response.ok) throw new Error('load-notes');
 return response.json();
}
export async function saveMemo(memo: Memo): Promise<Memo> {
 const response = await fetch(path(memo.arxivId), {method:'PUT', headers:{'Content-Type':'application/json'}, body:JSON.stringify(memo)});
 if (!response.ok) throw new Error(response.status === 409 ? 'conflict' : 'save-note');
 return response.json();
}
export async function memoSharing(enabled?: boolean): Promise<boolean> {
 const response = await fetch('/api/library/note-sharing', enabled === undefined ? {cache:'no-store'} : {method:'PUT',headers:{'Content-Type':'application/json'},body:JSON.stringify({enabled})});
 if (!response.ok) throw new Error('note-sharing');
 return enabled ?? (await response.json()).enabled;
}
