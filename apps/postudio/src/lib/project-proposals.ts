// Project changes the chat model proposes. The model cannot change anything: the server turns its
// proposal lines into receipts, the answer shows them as approval cards, and only the owner's click
// runs `applyProposal` against the owner-guarded project API.
import type { Claim, EvidenceInput, Evidence, Project, ProjectSummary } from './projects';

/** Quotes and pages are evidence items (건); a bare paper is a paper (편). */
export function proposalUnit(papers: { page?: number; quote?: string }[]): { noun: string; counter: string } {
	return papers.some((paper) => paper.page || paper.quote) ? { noun: '근거', counter: '건' } : { noun: '논문', counter: '편' };
}
export type ProposalPaper = { arxivId: string; title?: string; page?: number; quote?: string; note?: string };
export type Proposal =
	| { op: 'add_evidence'; project?: string; newProject?: { name: string; question?: string }; claim?: string; papers: ProposalPaper[] }
	| { op: 'move_evidence'; project: string; evidence: string[]; claim?: string | null }
	| { op: 'remove_evidence'; project: string; evidence: string[] };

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
export type ApplyContext = { api: ProposalApi; fetchTitle: (arxivId: string) => Promise<string | null>; chatId?: string; messageId?: string };
export type ApplyResult = { projectId: string; summary: string };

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
