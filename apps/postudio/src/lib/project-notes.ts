// Project notes: ideas, open questions, recorded decisions and pinned memory. Local to this host;
// see plan/research-base/PROJECTS-BACKEND.md. A ticket is work to finish; a note is something to keep.
import type { Ticket } from './project-tickets';

export const NOTE_KINDS = ['idea', 'question', 'decision', 'memory'] as const;
export type NoteKind = (typeof NOTE_KINDS)[number];
export const NOTE_KIND_LABEL: Record<NoteKind, string> = { idea: '아이디어', question: '질문', decision: '결정', memory: '메모리' };
export const NOTE_KIND_HINT: Record<NoteKind, string> = {
	idea: '가설, 방법·실험 아이디어. 씨앗에서 채택까지 키워요.',
	question: '아직 답을 못 찾은 것.',
	decision: '무엇을 왜 골랐는지(대안 포함). 한 번 기록하면 고치지 않고, 바뀌면 새 결정을 써요.',
	memory: '항상 참이어야 하는 사실(셋업, 데이터셋, 제약, 용어). 이 프로젝트의 모든 채팅에 자동으로 붙어요.'
};
export const NOTE_KIND_CLASS: Record<NoteKind, string> = {
	idea: 'bg-amber-100 text-amber-900', question: 'bg-blue-100 text-blue-800', decision: 'bg-violet-100 text-violet-800', memory: 'bg-green-100 text-green-800'
};
export const NOTE_STATUSES: Record<NoteKind, readonly string[]> = {
	idea: ['seed', 'review', 'adopted', 'hold', 'dropped'], question: ['open', 'answered'], decision: ['recorded'], memory: ['current']
};
export const NOTE_STATUS_LABEL: Record<string, string> = {
	seed: '씨앗', review: '검토 중', adopted: '채택', hold: '보류', dropped: '버림', open: '열림', answered: '답 찾음', recorded: '기록됨', current: '현재'
};
export type NoteLinkKind = 'claim' | 'evidence' | 'ticket' | 'chat' | 'note';
export interface NoteLink { kind: NoteLinkKind; ref: string }
export interface Note {
	id: string; seq: number; kind: NoteKind; title: string; body: string; status: string; pinned: boolean; date: string | null; ticketId: string | null;
	links: NoteLink[]; createdAt: number; updatedAt: number; version: number;
}

const messages: Record<string, string> = {
	invalid_kind: '노트 종류가 맞지 않아요.', invalid_title: '제목은 1–200자로 써 주세요.', invalid_body: '내용이 너무 길어요 (20,000자까지).', invalid_status: '이 종류에서는 쓸 수 없는 상태예요.',
	invalid_date: '날짜 형식이 맞지 않아요.', invalid_link: '연결할 대상을 찾을 수 없어요.', too_many_links: '연결은 40개까지예요.', note_limit: '노트는 프로젝트당 1000개까지예요.',
	note_not_found: '노트를 찾을 수 없어요 (다른 곳에서 지웠을 수 있어요).', decision_immutable: '결정은 기록한 뒤 고치지 않아요. 바뀌었다면 새 결정을 써 주세요.',
	already_promoted: '이미 티켓으로 만들었어요.', not_promotable: '메모리 노트는 티켓으로 만들 수 없어요.', project_not_found: '프로젝트를 찾을 수 없어요.'
};
export class NoteConflict extends Error { constructor(public current: Note) { super('다른 곳에서 바뀌었어요.'); } }
async function call<T>(path: string, init?: RequestInit): Promise<T> {
	const response = await fetch(path, init);
	if (!response.ok) {
		const body = (await response.json().catch(() => ({}))) as { error?: string; code?: string; current?: unknown };
		if (response.status === 409 && body.code === 'VERSION_CONFLICT') throw new NoteConflict(body.current as Note);
		throw new Error(messages[body.error ?? ''] ?? `요청을 처리하지 못했어요 (${response.status}).`);
	}
	return response.status === 204 ? (undefined as T) : ((await response.json()) as T);
}
const json = (method: string, body?: unknown, headers: Record<string, string> = {}): RequestInit => ({ method, headers: { 'Content-Type': 'application/json', ...headers }, ...(body === undefined ? {} : { body: JSON.stringify(body) }) });
const base = (project: string) => `/api/projects/${encodeURIComponent(project)}/notes`;

export const notesApi = {
	list: (project: string) => call<{ notes: Note[] }>(base(project), { cache: 'no-store' }).then((r) => r.notes),
	create: (project: string, input: { kind: NoteKind; title: string; body?: string; status?: string; date?: string; links?: NoteLink[] }) => call<Note>(base(project), json('POST', input)),
	patch: (project: string, id: string, patch: { title?: string; body?: string; status?: string; date?: string; links?: NoteLink[] }, version?: number) =>
		call<Note>(`${base(project)}/${encodeURIComponent(id)}`, json('PATCH', patch, version === undefined ? {} : { 'If-Match': String(version) })),
	remove: (project: string, id: string) => call<void>(`${base(project)}/${encodeURIComponent(id)}`, json('DELETE')),
	promote: (project: string, id: string, kind?: string) => call<{ note: Note; ticket: Ticket }>(`${base(project)}/${encodeURIComponent(id)}/ticket`, json('POST', kind ? { kind } : {}))
};

export const noteCounts = (notes: Note[]): Record<NoteKind | 'all', number> => {
	const counts = { all: notes.length, idea: 0, question: 0, decision: 0, memory: 0 };
	for (const note of notes) counts[note.kind]++;
	return counts;
};
/** The text a link chip shows; unknown targets keep their raw reference. */
export function linkLabel(link: NoteLink, lookup: { claims: Record<string, string>; evidence: Record<string, string> }): string {
	if (link.kind === 'claim') return `주장 · ${lookup.claims[link.ref] ?? '삭제된 주장'}`;
	if (link.kind === 'evidence') return `근거 · ${lookup.evidence[link.ref] ?? '삭제된 근거'}`;
	if (link.kind === 'chat') return '채팅';
	return link.ref;
}
