// Research projects (phase 1): named containers of evidence. Local to this host; see plan/research-base/PROJECTS.md.
import { get, writable } from 'svelte/store';
import type { PaperSelectionAnchor } from './components/library/reader/reader-state';

export type EvidenceOrigin = 'reader' | 'chat' | 'library';
export interface PaperRef { libraryPaperId?: string; arxivId?: string; uploadPaperId?: string; doi?: string; title: string }
export interface Evidence {
	id: string; paper: PaperRef; page?: number; quote?: string; pdfFingerprint?: string; pdfSha256?: string; note?: string;
	origin: EvidenceOrigin; chatId?: string; messageId?: string; claimId?: string; addedAtUnixMs: number;
}
export interface Claim { id: string; title: string; order: number }
export type ProjectStatus = 'active' | 'archived';
export interface Project {
	id: string; name: string; createdAtUnixMs: number; updatedAtUnixMs: number; lastUsedAtUnixMs: number;
	question: string; status: ProjectStatus; claims: Claim[]; evidence: Evidence[];
}
export interface ProjectSummary {
	id: string; name: string; question: string; status: ProjectStatus; evidenceCount: number; claimCount: number;
	updatedAtUnixMs: number; lastUsedAtUnixMs: number;
}
export interface PaperProject { projectId: string; name: string; evidenceCount: number; items: { id: string; page?: number; quote?: string }[] }
export type EvidenceInput = {
	paper: { arxivId?: string; uploadPaperId?: string; doi?: string; title: string };
	page?: number; quote?: string; pdfFingerprint?: string; pdfSha256?: string; note?: string;
	origin: EvidenceOrigin; chatId?: string; messageId?: string; claimId?: string;
};

const messages: Record<string, string> = {
	invalid_name: '프로젝트 이름은 1–120자로 써 주세요.', project_limit: '프로젝트는 200개까지 만들 수 있어요.',
	project_not_found: '프로젝트를 찾을 수 없어요.', evidence_limit: '이 프로젝트의 근거가 한도(2000개)에 도달했어요.',
	invalid_paper: '이 논문은 근거로 저장할 수 없어요 (식별자가 필요해요).', invalid_quote: '인용문이 너무 길거나 비어 있어요.',
	invalid_note: '메모는 2000자까지예요.', invalid_claim: '주장은 1–200자로 써 주세요.', claim_limit: '주장은 50개까지 만들 수 있어요.',
	claim_not_found: '주장을 찾을 수 없어요.', invalid_question: '연구 질문은 500자까지예요.', invalid_patch: '바꿀 내용이 없어요.', projects_unavailable: '프로젝트 저장소를 쓸 수 없어요.'
};
async function call<T>(path: string, init?: RequestInit): Promise<T> {
	const response = await fetch(path, init);
	if (!response.ok) {
		const code = await response.json().then((body: { error?: string }) => body.error).catch(() => undefined);
		throw new Error(messages[code ?? ''] ?? `요청을 처리하지 못했어요 (${response.status}).`);
	}
	return response.status === 204 ? (undefined as T) : ((await response.json()) as T);
}
const json = (method: string, body?: unknown): RequestInit => ({ method, headers: { 'Content-Type': 'application/json' }, ...(body === undefined ? {} : { body: JSON.stringify(body) }) });
const path = (id: string) => `/api/projects/${encodeURIComponent(id)}`;

export const projectsApi = {
	list: () => call<ProjectSummary[]>('/api/projects', { cache: 'no-store' }),
	create: (name: string) => call<Project>('/api/projects', json('POST', { name })),
	get: (id: string) => call<Project>(path(id), { cache: 'no-store' }),
	rename: (id: string, name: string) => call<Project>(path(id), json('PUT', { name })),
	patch: (id: string, patch: { name?: string; question?: string; status?: ProjectStatus }) => call<Project>(path(id), json('PUT', patch)),
	addClaim: (id: string, title: string) => call<Claim>(`${path(id)}/claims`, json('POST', { title })),
	renameClaim: (id: string, claimId: string, title: string) => call<Claim>(`${path(id)}/claims/${encodeURIComponent(claimId)}`, json('PUT', { title })),
	removeClaim: (id: string, claimId: string) => call<void>(`${path(id)}/claims/${encodeURIComponent(claimId)}`, json('DELETE')),
	byPaper: (query: { arxivId?: string; doi?: string; paperId?: string }) => call<PaperProject[]>(`/api/projects/by-paper?${new URLSearchParams(Object.entries(query).filter((entry): entry is [string, string] => !!entry[1]))}`, { cache: 'no-store' }),
	remove: (id: string) => call<void>(path(id), json('DELETE')),
	/** `created` is false when the same paper/page/quote was already in the project. */
	addEvidence: async (id: string, input: EvidenceInput): Promise<{ evidence: Evidence; created: boolean }> => {
		const response = await fetch(`${path(id)}/evidence`, json('POST', input));
		if (!response.ok) {
			const code = await response.json().then((body: { error?: string }) => body.error).catch(() => undefined);
			throw new Error(messages[code ?? ''] ?? `요청을 처리하지 못했어요 (${response.status}).`);
		}
		return { evidence: (await response.json()) as Evidence, created: response.status === 201 };
	},
	setNote: (id: string, evidenceId: string, note: string | null) => call<Evidence>(`${path(id)}/evidence/${encodeURIComponent(evidenceId)}`, json('PUT', { note })),
	/** `claimId: null` makes the evidence unsorted; leaving a field out leaves it alone. */
	patchEvidence: (id: string, evidenceId: string, patch: { note?: string | null; claimId?: string | null }) => call<Evidence>(`${path(id)}/evidence/${encodeURIComponent(evidenceId)}`, json('PUT', patch)),
	removeEvidence: (id: string, evidenceId: string) => call<void>(`${path(id)}/evidence/${encodeURIComponent(evidenceId)}`, json('DELETE'))
};

/** The project new evidence goes to by default. Per browser; the server never needs to know. */
const KEY = 'postudio.project.current';
const read = () => { try { return localStorage.getItem(KEY); } catch { return null; } };
export const currentProjectId = writable<string | null>(typeof localStorage === 'undefined' ? null : read());
currentProjectId.subscribe((id) => { try { if (id) localStorage.setItem(KEY, id); } catch { /* optional */ } });
export const rememberProject = (id: string) => {
	currentProjectId.set(id);
	// The server keeps the same "last opened" so a chat that is bound to no project assumes it too.
	void fetch(`/api/projects/${encodeURIComponent(id)}/touch`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{}' }).catch(() => undefined);
};
export const currentProject = () => get(currentProjectId);

/** A reader text selection becomes evidence. An uploaded PDF's document key is `upload:<paperId>`. */
export function evidenceFromAnchor(anchor: PaperSelectionAnchor, title: string): EvidenceInput {
	const upload = anchor.arxivId.startsWith('upload:');
	return {
		paper: { ...(upload ? { uploadPaperId: anchor.arxivId.slice('upload:'.length) } : { arxivId: anchor.arxivId }), title },
		page: anchor.page, quote: anchor.text.slice(0, 4000),
		...(anchor.pdfFingerprint ? { pdfFingerprint: anchor.pdfFingerprint } : {}), origin: 'reader'
	};
}
/** Where an evidence record opens: the library reader for uploads, the paper's arXiv reader otherwise. */
export function evidenceHref(projectId: string, e: Evidence): string | null {
	const place = e.page || e.quote ? `&project=${encodeURIComponent(projectId)}&evidence=${encodeURIComponent(e.id)}` : '';
	if (e.paper.uploadPaperId) return `/library?paper=${encodeURIComponent(e.paper.libraryPaperId ?? e.paper.uploadPaperId)}${place}`;
	if (e.paper.arxivId) return `/library?arxiv=${encodeURIComponent(e.paper.arxivId)}${place}`;
	if (e.paper.libraryPaperId) return `/library?paper=${encodeURIComponent(e.paper.libraryPaperId)}${place}`;
	return null;
}

/** A short message with actions, shown by one toast in the root layout so it outlives the popover that raised it. */
export interface ProjectToast { message: string; actions: { label: string; href?: string; run?: () => void | Promise<void> }[]; at: number }
export const projectToast = writable<ProjectToast | null>(null);
export const showProjectToast = (message: string, actions: ProjectToast['actions'] = []) => projectToast.set({ message, actions, at: Date.now() });

/** Bumped after any change so open lists (the sidebar of the projects workspace) reload. */
export const projectsRevision = writable(0);
