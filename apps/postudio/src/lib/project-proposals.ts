// Project changes the chat model proposes. The model cannot change anything: the server turns its
// proposal lines into receipts, the answer shows them as approval cards, and only the owner's click
// runs `applyProposal` against the owner-guarded project API.
import type { Claim, EvidenceInput, Evidence, Project, ProjectSummary } from './projects';
import { KINDS, STATUSES, STATUS_LABEL, ticketsApi, type TicketKind, type TicketStatus } from './project-tickets';
import { MEMORY_LABELS, memoryApi, NOTE_KINDS, NOTE_STATUSES, notesApi, type NoteKind, type NoteLink } from './project-notes';

/** Quotes and pages are evidence items (건); a bare paper is a paper (편). */
export function proposalUnit(papers: { page?: number; quote?: string }[]): { noun: string; counter: string } {
	return papers.some((paper) => paper.page || paper.quote) ? { noun: '근거', counter: '건' } : { noun: '논문', counter: '편' };
}
export type ProposalPaper = { arxivId: string; title?: string; page?: number; quote?: string; note?: string };
export type Proposal =
	| { op: 'add_evidence'; project?: string; newProject?: { name: string; question?: string }; claim?: string; papers: ProposalPaper[] }
	| { op: 'move_evidence'; project: string; evidence: string[]; claim?: string | null }
	| { op: 'remove_evidence'; project: string; evidence: string[] }
	| { op: 'create_ticket'; project: string; title: string; kind?: TicketKind; status?: TicketStatus; due?: string; claim?: string; body?: string; checklist?: string[]; evidence?: string[] }
	| { op: 'update_ticket'; project: string; ticket: string; title?: string; kind?: TicketKind; due?: string; body?: string }
	| { op: 'move_ticket'; project: string; ticket: string; status: TicketStatus }
	| { op: 'create_note'; project: string; kind: NoteKind; title: string; body?: string; status?: string; links?: NoteLink[] }
	| { op: 'update_note'; project: string; note: string; title?: string; body?: string; status?: string }
	| { op: 'add_memory'; project: string; label?: string; text: string }
	| { op: 'update_memory'; project: string; line: string; label?: string; text?: string }
	| { op: 'remove_memory'; project: string; line: string };
export const isTicketOp = (proposal: Proposal): proposal is Extract<Proposal, { op: 'create_ticket' | 'update_ticket' | 'move_ticket' }> => proposal.op.endsWith('_ticket');
export const isNoteOp = (proposal: Proposal): proposal is Extract<Proposal, { op: 'create_note' | 'update_note' | 'add_memory' | 'update_memory' | 'remove_memory' }> => proposal.op.endsWith('_note') || proposal.op.endsWith('_memory');

const RECEIPT = '[[POSTUDIO_PROJECT_PROPOSAL_V1 ';
const hex32 = (value: unknown): value is string => typeof value === 'string' && /^[0-9a-f]{32}$/.test(value);
const text = (value: unknown, max: number): value is string => typeof value === 'string' && value.trim().length > 0 && value.length <= max * 4;
const arxiv = (value: unknown): value is string => typeof value === 'string' && /^\d{4}\.\d{4,5}(?:v[1-9]\d{0,2})?$/.test(value);

/** The browser checks the same shape again: a receipt is data, even though the server wrote it. */
export function readProposal(value: unknown): Proposal | null {
	if (!value || typeof value !== 'object') return null;
	const p = value as Record<string, any>;
	const ids = (list: unknown): list is string[] => Array.isArray(list) && list.length >= 1 && list.length <= 50 && list.every(hex32);
	if (p.op === 'add_evidence') {
		const papers = Array.isArray(p.papers) ? p.papers : [];
		const target = (hex32(p.project) && !p.newProject) || (!p.project && text(p.newProject?.name, 120));
		if (!target || papers.length < 1 || papers.length > 12 || !papers.every((paper: any) => arxiv(paper?.arxivId))) return null;
		return {
			op: 'add_evidence', ...(p.project ? { project: p.project } : {}),
			...(p.newProject ? { newProject: { name: String(p.newProject.name).trim(), ...(text(p.newProject.question, 500) ? { question: String(p.newProject.question).trim() } : {}) } } : {}),
			...(text(p.claim, 200) ? { claim: String(p.claim).trim() } : {}),
			papers: papers.map((paper: any) => ({
				arxivId: paper.arxivId,
				...(text(paper.title, 500) ? { title: String(paper.title).trim() } : {}),
				...(Number.isInteger(paper.page) && paper.page >= 1 && paper.page <= 100000 ? { page: paper.page } : {}),
				...(text(paper.quote, 1000) ? { quote: String(paper.quote).trim() } : {}),
				...(text(paper.note, 500) ? { note: String(paper.note).trim() } : {})
			}))
		};
	}
	const ticketRef = (value: unknown): value is string => typeof value === 'string' && /^T-[1-9]\d{0,8}$/.test(value);
	const day = (value: unknown): value is string => typeof value === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(value);
	const oneOf = <T extends string>(list: readonly T[], value: unknown): value is T => typeof value === 'string' && (list as readonly string[]).includes(value);
	if (p.op === 'create_ticket' && hex32(p.project) && text(p.title, 200)) {
		return {
			op: 'create_ticket', project: p.project, title: String(p.title).trim(),
			...(oneOf(KINDS, p.kind) ? { kind: p.kind } : {}), ...(oneOf(STATUSES, p.status) ? { status: p.status } : {}), ...(day(p.due) ? { due: p.due } : {}),
			...(text(p.claim, 200) ? { claim: String(p.claim).trim() } : {}), ...(text(p.body, 6000) ? { body: String(p.body).trim() } : {}),
			...(Array.isArray(p.checklist) && p.checklist.length <= 20 && p.checklist.every((i: unknown) => text(i, 200)) && p.checklist.length ? { checklist: p.checklist.map((i: string) => i.trim()) } : {}),
			...(Array.isArray(p.evidence) && p.evidence.length <= 20 && p.evidence.every(hex32) && p.evidence.length ? { evidence: p.evidence } : {})
		};
	}
	if (p.op === 'update_ticket' && hex32(p.project) && ticketRef(p.ticket) && (p.title !== undefined || p.kind !== undefined || p.due !== undefined || p.body !== undefined)) {
		return {
			op: 'update_ticket', project: p.project, ticket: p.ticket,
			...(text(p.title, 200) ? { title: String(p.title).trim() } : {}), ...(oneOf(KINDS, p.kind) ? { kind: p.kind } : {}),
			...(p.due === '' || day(p.due) ? { due: p.due } : {}), ...(text(p.body, 6000) ? { body: String(p.body).trim() } : {})
		};
	}
	if (p.op === 'move_ticket' && hex32(p.project) && ticketRef(p.ticket) && oneOf(STATUSES, p.status)) return { op: 'move_ticket', project: p.project, ticket: p.ticket, status: p.status };
	if (p.op === 'create_note' && hex32(p.project) && oneOf(NOTE_KINDS, p.kind) && text(p.title, 200)) {
		const status = typeof p.status === 'string' && (NOTE_STATUSES[p.kind as NoteKind] as readonly string[]).includes(p.status) ? p.status : undefined;
		const links = Array.isArray(p.links) && p.links.length <= 10 ? p.links.filter((l: any) => (l?.kind === 'evidence' || l?.kind === 'claim' ? hex32(l.ref) : l?.kind === 'ticket' ? ticketRef(l.ref) : l?.kind === 'note' ? /^N-[1-9]\d{0,8}$/.test(l.ref) : false)).map((l: any) => ({ kind: l.kind, ref: l.ref })) : [];
		return { op: 'create_note', project: p.project, kind: p.kind, title: String(p.title).trim(), ...(text(p.body, 6000) ? { body: String(p.body).trim() } : {}), ...(status ? { status } : {}), ...(links.length ? { links } : {}) };
	}
	if (p.op === 'add_memory' && hex32(p.project) && text(p.text, 200)) return { op: 'add_memory', project: p.project, ...(typeof p.label === 'string' && (MEMORY_LABELS as readonly string[]).includes(p.label) ? { label: p.label } : {}), text: String(p.text).trim() };
	if (p.op === 'update_memory' && hex32(p.project) && hex32(p.line) && (text(p.text, 200) || p.label !== undefined)) {
		return { op: 'update_memory', project: p.project, line: p.line, ...(typeof p.label === 'string' && (MEMORY_LABELS as readonly string[]).includes(p.label) ? { label: p.label } : {}), ...(text(p.text, 200) ? { text: String(p.text).trim() } : {}) };
	}
	if (p.op === 'remove_memory' && hex32(p.project) && hex32(p.line)) return { op: 'remove_memory', project: p.project, line: p.line };
	if (p.op === 'update_note' && hex32(p.project) && typeof p.note === 'string' && /^N-[1-9]\d{0,8}$/.test(p.note) && (p.title !== undefined || p.body !== undefined || p.status !== undefined)) {
		return { op: 'update_note', project: p.project, note: p.note, ...(text(p.title, 200) ? { title: String(p.title).trim() } : {}), ...(text(p.body, 6000) ? { body: String(p.body).trim() } : {}), ...(typeof p.status === 'string' && /^[a-z]{1,16}$/.test(p.status) ? { status: p.status } : {}) };
	}
	if (p.op === 'move_evidence' && hex32(p.project) && ids(p.evidence)) return { op: 'move_evidence', project: p.project, evidence: p.evidence, claim: text(p.claim, 200) ? String(p.claim).trim() : null };
	if (p.op === 'remove_evidence' && hex32(p.project) && ids(p.evidence)) return { op: 'remove_evidence', project: p.project, evidence: p.evidence };
	return null;
}

/** Takes the proposal receipts out of an answer (they are never shown as text). */
export function splitProjectProposals(value: string): { text: string; proposals: Proposal[] } {
	if (!value.includes(RECEIPT)) return { text: value, proposals: [] };
	const proposals: Proposal[] = [];
	const kept: string[] = [];
	for (const line of value.split('\n')) {
		const trimmed = line.trim();
		if (!trimmed.startsWith(RECEIPT)) { kept.push(line); continue; }
		try {
			const proposal = trimmed.endsWith(']]') ? readProposal(JSON.parse(trimmed.slice(RECEIPT.length, -2))) : null;
			if (proposal && proposals.length < 8) proposals.push(proposal);
		} catch { /* A malformed receipt is dropped. */ }
	}
	return { text: kept.join('\n').replace(/\n{3,}/g, '\n\n').trimEnd(), proposals };
}

export interface ProposalApi {
	list(): Promise<ProjectSummary[]>;
	get(id: string): Promise<Project>;
	create(name: string): Promise<Project>;
	patch(id: string, patch: { question?: string }): Promise<Project>;
	addClaim(id: string, title: string): Promise<Claim>;
	addEvidence(id: string, input: EvidenceInput): Promise<{ evidence: Evidence; created: boolean }>;
	patchEvidence(id: string, evidenceId: string, patch: { claimId?: string | null }): Promise<Evidence>;
	removeEvidence(id: string, evidenceId: string): Promise<void>;
}
export type ApplyContext = { tickets?: Pick<typeof ticketsApi, 'create' | 'patch' | 'move'>; notes?: Pick<typeof notesApi, 'create' | 'patch'>; memory?: Pick<typeof memoryApi, 'add' | 'change' | 'remove'>; api: ProposalApi; fetchTitle: (arxivId: string) => Promise<string | null>; chatId?: string; messageId?: string };
export type ApplyResult = { projectId: string; summary: string; ticketId?: string; noteId?: string; memory?: boolean };

async function claimId(api: ProposalApi, project: Project, title: string | null | undefined): Promise<string | null> {
	if (!title) return null;
	const found = project.claims.find((claim) => claim.title.trim().toLowerCase() === title.trim().toLowerCase());
	if (found) return found.id;
	const created = await api.addClaim(project.id, title);
	project.claims = [...project.claims, created];
	return created.id;
}

export async function applyProposal(proposal: Proposal, ctx: ApplyContext): Promise<ApplyResult> {
	const { api } = ctx;
	if (proposal.op === 'add_evidence') {
		let project: Project;
		if (proposal.project) project = await api.get(proposal.project);
		else {
			project = await api.create(proposal.newProject!.name);
			if (proposal.newProject!.question) project = await api.patch(project.id, { question: proposal.newProject!.question });
		}
		const claim = await claimId(api, project, proposal.claim);
		let added = 0, existing = 0;
		const unit = proposalUnit(proposal.papers);
		for (const paper of proposal.papers) {
			const title = paper.title ?? (await ctx.fetchTitle(paper.arxivId)) ?? `arXiv ${paper.arxivId}`;
			const { created } = await api.addEvidence(project.id, {
				paper: { arxivId: paper.arxivId, title },
				...(paper.page ? { page: paper.page } : {}), ...(paper.quote ? { quote: paper.quote } : {}), ...(paper.note ? { note: paper.note } : {}),
				origin: 'chat', ...(ctx.chatId ? { chatId: ctx.chatId } : {}), ...(ctx.messageId ? { messageId: ctx.messageId } : {}), ...(claim ? { claimId: claim } : {})
			});
			if (created) added++; else existing++;
		}
		return { projectId: project.id, summary: `“${project.name}”에 ${unit.noun} ${added}${unit.counter}을 담았어요${existing ? ` · ${existing}${unit.counter}은 이미 있었어요` : ''}` };
	}
	if (isTicketOp(proposal)) return applyTicketProposal(proposal, ctx);
	if (isNoteOp(proposal)) return applyNoteProposal(proposal, ctx);
	const project = await api.get(proposal.project);
	const known = new Set(project.evidence.map((e) => e.id));
	const missing = proposal.evidence.filter((id) => !known.has(id));
	if (missing.length) throw new Error(`근거 ${missing.length}개를 찾을 수 없어요. 프로젝트가 바뀌었을 수 있어요.`);
	if (proposal.op === 'move_evidence') {
		const target = await claimId(api, project, proposal.claim);
		for (const id of proposal.evidence) await api.patchEvidence(project.id, id, { claimId: target });
		return { projectId: project.id, summary: `근거 ${proposal.evidence.length}개를 ${proposal.claim ? `“${proposal.claim}”` : '미분류'}로 옮겼어요` };
	}
	for (const id of proposal.evidence) await api.removeEvidence(project.id, id);
	return { projectId: project.id, summary: `근거 ${proposal.evidence.length}개를 지웠어요` };
}

async function applyTicketProposal(proposal: Extract<Proposal, { op: 'create_ticket' | 'update_ticket' | 'move_ticket' }>, ctx: ApplyContext): Promise<ApplyResult> {
	const tickets = ctx.tickets ?? ticketsApi;
	if (proposal.op === 'move_ticket') {
		const moved = await tickets.move(proposal.project, proposal.ticket, { status: proposal.status });
		return { projectId: proposal.project, ticketId: moved.id, summary: `${moved.id}을(를) ${STATUS_LABEL[proposal.status]}(으)로 옮겼어요` };
	}
	if (proposal.op === 'update_ticket') {
		const saved = await tickets.patch(proposal.project, proposal.ticket, {
			...(proposal.title ? { title: proposal.title } : {}), ...(proposal.kind ? { kind: proposal.kind } : {}), ...(proposal.body !== undefined ? { body: proposal.body } : {}),
			...(proposal.due !== undefined ? { due: proposal.due === '' ? null : proposal.due } : {})
		});
		return { projectId: proposal.project, ticketId: saved.id, summary: `${saved.id} “${saved.title}”을(를) 고쳤어요` };
	}
	const project = await ctx.api.get(proposal.project);
	const claim = await claimId(ctx.api, project, proposal.claim);
	const known = new Set(project.evidence.map((e) => e.id));
	const evidenceIds = (proposal.evidence ?? []).filter((id) => known.has(id));
	const made = await tickets.create(proposal.project, {
		title: proposal.title, ...(proposal.kind ? { kind: proposal.kind } : {}), ...(proposal.status ? { status: proposal.status } : {}), ...(proposal.due ? { due: proposal.due } : {}),
		...(claim ? { claimId: claim } : {}), ...(proposal.body ? { body: proposal.body } : {}), ...(evidenceIds.length ? { evidenceIds } : {}),
		...(ctx.chatId ? { chatId: ctx.chatId } : {})
	});
	if (proposal.checklist?.length) await tickets.patch(proposal.project, made.id, { checklist: proposal.checklist.map((text) => ({ text, done: false })) });
	return { projectId: proposal.project, ticketId: made.id, summary: `${made.id} “${made.title}” 티켓을 만들었어요` };
}

async function applyNoteProposal(proposal: Extract<Proposal, { op: 'create_note' | 'update_note' | 'add_memory' | 'update_memory' | 'remove_memory' }>, ctx: ApplyContext): Promise<ApplyResult> {
	const notes = ctx.notes ?? notesApi;
	if (proposal.op === 'update_memory') {
		const line = await (ctx.memory ?? memoryApi).change(proposal.project, proposal.line, { ...(proposal.label ? { label: proposal.label } : {}), ...(proposal.text ? { text: proposal.text } : {}) });
		return { projectId: proposal.project, memory: true, summary: `메모리를 고쳤어요 · ${line.label}: ${line.text}` };
	}
	if (proposal.op === 'remove_memory') {
		await (ctx.memory ?? memoryApi).remove(proposal.project, proposal.line);
		return { projectId: proposal.project, memory: true, summary: '메모리에서 한 줄을 지웠어요 · 기록에 남아요' };
	}
	if (proposal.op === 'add_memory') {
		const line = await (ctx.memory ?? memoryApi).add(proposal.project, { ...(proposal.label ? { label: proposal.label } : {}), text: proposal.text });
		return { projectId: proposal.project, memory: true, summary: `메모리에 추가했어요 · ${line.label}: ${line.text}` };
	}
	if (proposal.op === 'update_note') {
		const saved = await notes.patch(proposal.project, proposal.note, {
			...(proposal.title ? { title: proposal.title } : {}), ...(proposal.body !== undefined ? { body: proposal.body } : {}), ...(proposal.status ? { status: proposal.status } : {})
		});
		return { projectId: proposal.project, noteId: saved.id, summary: `${saved.id} “${saved.title}” 노트를 고쳤어요` };
	}
	// Links to evidence and claims that no longer exist are dropped instead of failing the whole note.
	const project = await ctx.api.get(proposal.project);
	const links = (proposal.links ?? []).filter((link) => (link.kind === 'evidence' ? project.evidence.some((e) => e.id === link.ref) : link.kind === 'claim' ? project.claims.some((c) => c.id === link.ref) : true));
	const made = await notes.create(proposal.project, { kind: proposal.kind, title: proposal.title, ...(ctx.chatId ? { origin: { kind: 'chat' as const, ref: ctx.chatId, how: '여기서 남김' } } : {}), ...(proposal.body ? { body: proposal.body } : {}), ...(proposal.status ? { status: proposal.status } : {}), ...(links.length ? { links } : {}) });
	return { projectId: proposal.project, noteId: made.id, summary: `${made.id} “${made.title}”을(를) ${({ idea: '아이디어', question: '질문', decision: '결정' } as const)[proposal.kind]}로 남겼어요` };
}
