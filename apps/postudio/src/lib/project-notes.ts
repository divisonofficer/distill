// Project notes (ideas, questions, decisions) and the project memory. Local to this host; see
// plan/research-base/PROJECTS-BACKEND.md. A ticket is work to finish; a note is something to keep.
import type { Ticket } from './project-tickets';

export const NOTE_KINDS = ['idea', 'question', 'decision'] as const;
export type NoteKind = (typeof NOTE_KINDS)[number];
export const NOTE_KIND_LABEL: Record<NoteKind, string> = { idea: '💡 아이디어', question: '? 질문', decision: '✓ 결정' };
export const NOTE_KIND_SHORT: Record<NoteKind, string> = { idea: '아이디어', question: '질문', decision: '결정' };
export const NOTE_KIND_HINT: Record<NoteKind, string> = {
	idea: '가설, 방법·실험 아이디어. 씨앗에서 채택까지 키워요.',
	question: '아직 답을 못 찾은 것. 답을 찾으면 한 줄로 남겨요.',
	decision: '무엇을 왜 골랐는지(다른 선택지 포함). 기록하면 고치지 않고, 바뀌면 새 결정으로 대체해요.'
};
export const NOTE_KIND_CLASS: Record<NoteKind, string> = { idea: 'bg-amber-100 text-amber-900', question: 'bg-blue-100 text-blue-800', decision: 'bg-teal-100 text-teal-800' };
export const NOTE_STATUSES: Record<NoteKind, readonly string[]> = {
	idea: ['seed', 'review', 'adopted', 'parked', 'dropped'], question: ['open', 'answered'], decision: ['active', 'superseded']
};
export const NOTE_STATUS_LABEL: Record<string, string> = {
	seed: '씨앗', review: '검토 중', adopted: '채택', parked: '보류', dropped: '버림', open: '열림', answered: '답 찾음', active: '유효', superseded: '대체됨'
};
export const NOTE_STATUS_DOT: Record<string, string> = {
	seed: '#c4c4ca', review: '#c98a00', adopted: '#2fa35f', parked: '#8a8a90', dropped: '#b3261e', open: '#2b59c3', answered: '#2fa35f', active: '#12827a', superseded: '#8a8a90'
};
export type NoteLinkKind = 'claim' | 'evidence' | 'ticket' | 'chat' | 'note';
export interface NoteLink { kind: NoteLinkKind; ref: string }
export interface NoteOrigin { kind: 'quick' | 'chat' | 'evidence' | 'ticket' | 'note'; ref?: string; how?: string }
export interface Note {
	id: string; seq: number; kind: NoteKind; no: number | null; title: string; body: string; status: string; answer: string | null; date: string | null;
	ticketId: string | null; supersededBy: string | null; origin: NoteOrigin | null; links: NoteLink[]; createdAt: number; updatedAt: number; version: number;
}
export interface LinkRow { kind: NoteLinkKind; ref: string; how: string }
export interface MemoryLine { id: string; label: string; text: string; updatedAt: number }
export const MEMORY_LABELS = ['셋업', '데이터', '제약', '용어', '사람', '기타'] as const;
export const MEMORY_MAX = 30;
export const TYPO_WINDOW_MS = 24 * 60 * 60 * 1000;
export interface NoteChatDraft { chips: { kind: string; key: string; label: string }[]; files: { name: string; text: string }[]; prompt: string; truncated: boolean }

const messages: Record<string, string> = {
	invalid_kind: '노트 종류가 맞지 않아요.', invalid_title: '제목은 1–200자로 써 주세요.', invalid_body: '내용이 너무 길어요 (20,000자까지).', invalid_status: '이 종류에서는 쓸 수 없는 상태예요.',
	invalid_date: '날짜 형식이 맞지 않아요.', invalid_link: '연결할 대상을 찾을 수 없어요.', invalid_origin: '출처를 확인할 수 없어요.', invalid_answer: '답은 질문 노트에만 500자까지 쓸 수 있어요.',
	too_many_links: '연결은 40개까지예요.', note_limit: '노트는 프로젝트당 1000개까지예요.', note_not_found: '노트를 찾을 수 없어요 (다른 곳에서 지웠을 수 있어요).',
	decision_immutable: '결정은 기록한 뒤 고치지 않아요 (24시간 안의 오타 수정만 돼요). 바뀌었다면 [새 결정으로 바꾸기]를 써 주세요.', not_supersedable: '유효한 결정만 대체할 수 있어요.',
	already_promoted: '이미 티켓으로 만들었어요.', project_not_found: '프로젝트를 찾을 수 없어요.', invalid_label: '메모리 종류가 맞지 않아요.', invalid_text: '한 줄(200자 이하)로 써 주세요.',
	memory_full: `메모리는 ${MEMORY_MAX}줄까지예요. 줄이거나 지운 뒤 추가해 주세요.`, memory_line_not_found: '메모리 줄을 찾을 수 없어요.'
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
const base = (project: string) => `/api/projects/${encodeURIComponent(project)}`;
const nb = (project: string, id: string) => `${base(project)}/notes/${encodeURIComponent(id)}`;

export const notesApi = {
	list: (project: string) => call<{ notes: Note[] }>(`${base(project)}/notes`, { cache: 'no-store' }).then((r) => r.notes),
	create: (project: string, input: { kind: NoteKind; title: string; body?: string; status?: string; links?: NoteLink[]; origin?: NoteOrigin }) => call<Note>(`${base(project)}/notes`, json('POST', input)),
	patch: (project: string, id: string, patch: { title?: string; body?: string; status?: string; answer?: string; links?: NoteLink[] }, version?: number) =>
		call<Note>(nb(project, id), json('PATCH', patch, version === undefined ? {} : { 'If-Match': String(version) })),
	remove: (project: string, id: string) => call<void>(nb(project, id), json('DELETE')),
	promote: (project: string, id: string, kind?: string) => call<{ note: Note; ticket: Ticket }>(`${nb(project, id)}/ticket`, json('POST', kind ? { kind } : {})),
	supersede: (project: string, id: string, input: { title: string; body?: string }) => call<{ note: Note; superseded: Note }>(`${nb(project, id)}/supersede`, json('POST', input)),
	links: (project: string, id: string) => call<{ out: LinkRow[]; in: LinkRow[] }>(`${nb(project, id)}/links`, { cache: 'no-store' }),
	trace: (project: string, id: string) => call<{ path: { kind: NoteLinkKind; ref: string; how: string }[]; origin: NoteOrigin | null }>(`${nb(project, id)}/trace`, { cache: 'no-store' }),
	chatDraft: (project: string, id: string, include: string[]) => call<NoteChatDraft>(`${nb(project, id)}/chat-draft`, json('POST', { include }))
};
export const memoryApi = {
	list: (project: string) => call<{ lines: MemoryLine[] }>(`${base(project)}/memory`, { cache: 'no-store' }).then((r) => r.lines),
	add: (project: string, input: { label?: string; text: string }) => call<MemoryLine>(`${base(project)}/memory`, json('POST', input)),
	change: (project: string, id: string, input: { label?: string; text?: string }) => call<MemoryLine>(`${base(project)}/memory/${encodeURIComponent(id)}`, json('PATCH', input)),
	remove: (project: string, id: string) => call<void>(`${base(project)}/memory/${encodeURIComponent(id)}`, json('DELETE')),
	history: (project: string) => call<{ history: { action: string; label: string; text: string; at: number }[] }>(`${base(project)}/memory/history`, { cache: 'no-store' }).then((r) => r.history)
};

export const noteCounts = (notes: Note[]): Record<NoteKind | 'all', number> => {
	const counts = { all: 0, idea: 0, question: 0, decision: 0 };
	for (const note of notes) if (note.status !== 'dropped' && note.status !== 'superseded') { counts.all++; counts[note.kind]++; }
	return counts;
};
export type NoteGroup = 'now' | 'seed' | 'decision' | 'done';
export const NOTE_GROUP_LABEL: Record<NoteGroup, string> = { now: '지금 다룰 것', seed: '씨앗', decision: '결정', done: '정리됨' };
/** Where a note sits in the list: what needs attention first, then seeds, decisions, and settled ones. */
export function groupOf(note: Note): NoteGroup {
	if (note.status === 'review' || note.status === 'open') return 'now';
	if (note.status === 'seed') return 'seed';
	if (note.kind === 'decision' && note.status === 'active') return 'decision';
	return 'done';
}
export const isGone = (note: Note) => note.status === 'dropped' || note.status === 'superseded';
export const label = (note: Note) => (note.kind === 'decision' && note.no ? `결정 #${note.no}` : note.title.length > 18 ? `${note.title.slice(0, 18)}…` : note.title);
/** A decision can still be corrected for typos for a day. */
export const canEditText = (note: Note, now = Date.now()) => note.kind !== 'decision' || now - note.createdAt <= TYPO_WINDOW_MS;
