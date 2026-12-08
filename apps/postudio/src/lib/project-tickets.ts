// Tickets, sprints, deadlines and the calendar of a research project. Local to this host;
// see plan/research-base/PROJECTS-BACKEND.md. Dates are plain `YYYY-MM-DD` strings (the owner's
// calendar day), never JavaScript Dates, so time zones cannot shift a due date.
export const STATUSES = ['todo', 'doing', 'review', 'done'] as const;
export const KINDS = ['read', 'experiment', 'analysis', 'write'] as const;
export type TicketStatus = (typeof STATUSES)[number];
export type TicketKind = (typeof KINDS)[number];
export const STATUS_LABEL: Record<TicketStatus, string> = { todo: '할 일', doing: '진행 중', review: '검토', done: '완료' };
export const STATUS_DOT: Record<TicketStatus, string> = { todo: '#c4c4ca', doing: '#2b59c3', review: '#c98a00', done: '#2fa35f' };
export const KIND_LABEL: Record<TicketKind, string> = { read: '읽기', experiment: '실험', analysis: '분석', write: '집필' };
export const KIND_CLASS: Record<TicketKind, string> = {
	read: 'bg-green-100 text-green-800', experiment: 'bg-amber-100 text-amber-900', analysis: 'bg-blue-100 text-blue-800', write: 'bg-violet-100 text-violet-800'
};

export interface Check { id: string; text: string; done: boolean }
export interface Ticket {
	id: string; seq: number; title: string; body: string; kind: TicketKind; status: TicketStatus; due: string | null; sprintId: string | null; claimId: string | null;
	checklist: Check[]; evidenceIds: string[]; chatIds: string[]; createdAt: number; updatedAt: number; doneAt: number | null; version: number;
}
export interface Sprint { id: string; name: string; start: string; end: string; goal: string; closedAt: number | null; version: number }
export interface Deadline { id: string; name: string; at: string; tz: string }
export interface ActivityItem { id: number; ticketId: string | null; kind: string; detail: string; at: number }
export interface Calendar { tickets: Ticket[]; sprints: Sprint[]; deadlines: Deadline[] }
export interface ChatDraft { chips: { kind: string; label: string; id?: string }[]; files: { name: string; text: string }[]; prompt: string; truncated: boolean }

// ---- dates ------------------------------------------------------------------------------------

const DAYS = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const leap = (y: number) => (y % 4 === 0 && y % 100 !== 0) || y % 400 === 0;
const monthDays = (y: number, m: number) => (m === 2 && leap(y) ? 29 : DAYS[m - 1]);
export function parseDate(date: string): { y: number; m: number; d: number } | null {
	const hit = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
	if (!hit) return null;
	const [y, m, d] = [Number(hit[1]), Number(hit[2]), Number(hit[3])];
	return y >= 2000 && y <= 2100 && m >= 1 && m <= 12 && d >= 1 && d <= monthDays(y, m) ? { y, m, d } : null;
}
export const fmtDate = (y: number, m: number, d: number) => `${String(y).padStart(4, '0')}-${String(m).padStart(2, '0')}-${String(d).padStart(2, '0')}`;
/** Days since 2000-01-01. */
export function dayNumber(date: string): number {
	const p = parseDate(date);
	if (!p) return NaN;
	let n = 0;
	for (let y = 2000; y < p.y; y++) n += leap(y) ? 366 : 365;
	for (let m = 1; m < p.m; m++) n += monthDays(p.y, m);
	return n + p.d - 1;
}
export function addDays(date: string, days: number): string {
	const p = parseDate(date);
	if (!p) return date;
	let { y, m, d } = p;
	for (let left = days; left > 0; left--) { d++; if (d > monthDays(y, m)) { d = 1; m++; if (m > 12) { m = 1; y++; } } }
	for (let left = days; left < 0; left++) { if (d === 1) { m--; if (m < 1) { m = 12; y--; } d = monthDays(y, m); } else d--; }
	return fmtDate(y, m, d);
}
/** 0 = Monday … 6 = Sunday (2000-01-01 was a Saturday). */
export const weekday = (date: string) => (dayNumber(date) + 5) % 7;
export const mondayOf = (date: string) => addDays(date, -weekday(date));
export function todayLocal(now = new Date()): string { return fmtDate(now.getFullYear(), now.getMonth() + 1, now.getDate()); }
export const shortDate = (date: string) => { const p = parseDate(date); return p ? `${p.m}/${p.d}` : date; };
export const daysBetween = (from: string, to: string) => dayNumber(to) - dayNumber(from);

export type DueState = 'none' | 'done' | 'late' | 'today' | 'soon' | 'later';
export function dueState(due: string | null, status: TicketStatus, today: string): DueState {
	if (!due) return 'none';
	if (status === 'done') return 'done';
	const left = daysBetween(today, due);
	return left < 0 ? 'late' : left === 0 ? 'today' : left <= 3 ? 'soon' : 'later';
}
export function dueLabel(due: string | null, status: TicketStatus, today: string): string {
	const state = dueState(due, status, today);
	if (!due || state === 'none') return '';
	return state === 'late' ? `지남 ${shortDate(due)}` : state === 'today' ? '오늘' : shortDate(due);
}
export const DUE_CLASS: Record<DueState, string> = { none: '', done: 'text-neutral-400', late: 'text-red-700 font-semibold', today: 'text-red-700 font-semibold', soon: 'text-amber-800 font-semibold', later: 'text-neutral-500' };

// ---- board and sprint helpers -----------------------------------------------------------------

export function column(tickets: Ticket[], status: TicketStatus): Ticket[] { return tickets.filter((t) => t.status === status); }

/** The board after dropping `id` into `status` before `beforeId` (end of the column when omitted); shown before the server confirms. */
export function applyMove(tickets: Ticket[], id: string, status: TicketStatus, beforeId?: string | null): Ticket[] {
	const moved = tickets.find((t) => t.id === id);
	if (!moved) return tickets;
	const rest = tickets.filter((t) => t.id !== id);
	const next = { ...moved, status };
	const at = beforeId ? rest.findIndex((t) => t.id === beforeId) : -1;
	if (at >= 0) return [...rest.slice(0, at), next, ...rest.slice(at)];
	let last = -1;
	rest.forEach((t, i) => { if (t.status === status) last = i; });
	if (last >= 0) return [...rest.slice(0, last + 1), next, ...rest.slice(last + 1)];
	const order = STATUSES.indexOf(status);
	const firstLater = rest.findIndex((t) => STATUSES.indexOf(t.status) > order);
	return firstLater < 0 ? [...rest, next] : [...rest.slice(0, firstLater), next, ...rest.slice(firstLater)];
}

export const currentSprint = (sprints: Sprint[], today: string): Sprint | null =>
	sprints.find((s) => !s.closedAt && s.start <= today && s.end >= today) ?? null;
/** A sprint whose end date has passed but was never closed. */
export const overdueSprint = (sprints: Sprint[], today: string): Sprint | null => sprints.find((s) => !s.closedAt && s.end < today) ?? null;
export function sprintProgress(tickets: Ticket[], sprintId: string): { done: number; total: number } {
	const mine = tickets.filter((t) => t.sprintId === sprintId);
	return { done: mine.filter((t) => t.status === 'done').length, total: mine.length };
}
/** Next default sprint: two weeks starting the day after the last one ends (or today). */
export function nextSprintDraft(sprints: Sprint[], today: string): { name: string; start: string; end: string } {
	const last = [...sprints].sort((a, b) => (a.end < b.end ? 1 : -1))[0];
	const start = last && last.end >= today ? addDays(last.end, 1) : today;
	return { name: `스프린트 ${sprints.length + 1}`, start, end: addDays(start, 13) };
}

/** Rows of 7 days from `start` (a Monday) for the calendar. */
export function weeksGrid(start: string, weeks: number): string[][] {
	return Array.from({ length: weeks }, (_, w) => Array.from({ length: 7 }, (_, d) => addDays(start, w * 7 + d)));
}
export function monthWeeks(date: string): { start: string; weeks: number } {
	const p = parseDate(date)!;
	const first = fmtDate(p.y, p.m, 1);
	const start = mondayOf(first);
	const lastDay = fmtDate(p.y, p.m, monthDays(p.y, p.m));
	return { start, weeks: Math.floor(daysBetween(start, lastDay) / 7) + 1 };
}

// ---- API --------------------------------------------------------------------------------------

export class VersionConflict extends Error { constructor(public current: Ticket) { super('다른 곳에서 바뀌었어요.'); } }
const messages: Record<string, string> = {
	invalid_title: '제목은 1–200자로 써 주세요.', invalid_body: '설명이 너무 길어요 (20,000자까지).', invalid_due: '날짜 형식이 맞지 않아요.', invalid_date: '날짜 형식이 맞지 않아요.',
	invalid_kind: '종류가 맞지 않아요.', invalid_status: '상태가 맞지 않아요.', ticket_limit: '티켓은 프로젝트당 2000개까지예요.', too_many_checks: '할 일은 50개까지예요.',
	too_many_links: '연결한 참고자료가 너무 많아요.', unknown_sprint: '스프린트를 찾을 수 없어요.', unknown_claim: '주장을 찾을 수 없어요.', unknown_evidence: '참고자료를 찾을 수 없어요.',
	ticket_not_found: '티켓을 찾을 수 없어요 (다른 곳에서 지웠을 수 있어요).', sprint_not_found: '스프린트를 찾을 수 없어요.', no_next_sprint: '다음 스프린트가 없어요. 먼저 새 스프린트를 만들어 주세요.',
	already_closed: '이미 끝낸 스프린트예요.', invalid_timezone: '시간대는 AoE, UTC, Asia/Seoul, UTC±N 중에서 골라 주세요.', invalid_range: '날짜 범위가 맞지 않아요 (최대 62일).',
	project_not_found: '프로젝트를 찾을 수 없어요.', projects_unavailable: '프로젝트 저장소를 쓸 수 없어요.', invalid_name: '이름은 1–120자로 써 주세요.', invalid_check: '할 일은 1–200자로 써 주세요.'
};
export class SprintOverlap extends Error { constructor(public withName: string) { super(`${withName}와 기간이 겹쳐요.`); } }

async function call<T>(path: string, init?: RequestInit): Promise<T> {
	const response = await fetch(path, init);
	if (!response.ok) {
		const body = (await response.json().catch(() => ({}))) as { error?: string; code?: string; current?: unknown };
		if (response.status === 409 && body.code === 'VERSION_CONFLICT') throw new VersionConflict(body.current as Ticket);
		if (response.status === 409 && body.code === 'SPRINT_OVERLAP') throw new SprintOverlap(String((body.current as { with?: string })?.with ?? '다른 스프린트'));
		throw new Error(messages[body.error ?? ''] ?? `요청을 처리하지 못했어요 (${response.status}).`);
	}
	return response.status === 204 ? (undefined as T) : ((await response.json()) as T);
}
const json = (method: string, body?: unknown, headers: Record<string, string> = {}): RequestInit => ({ method, headers: { 'Content-Type': 'application/json', ...headers }, ...(body === undefined ? {} : { body: JSON.stringify(body) }) });
const base = (project: string) => `/api/projects/${encodeURIComponent(project)}`;
const tk = (project: string, id: string) => `${base(project)}/tickets/${encodeURIComponent(id)}`;

export type TicketPatch = { title?: string; body?: string; kind?: TicketKind; due?: string | null; sprintId?: string | null; claimId?: string | null; checklist?: { id?: string; text: string; done: boolean }[] };
export const ticketsApi = {
	list: (project: string) => call<{ tickets: Ticket[] }>(`${base(project)}/tickets`, { cache: 'no-store' }).then((r) => r.tickets),
	create: (project: string, input: { title: string; kind?: TicketKind; status?: TicketStatus; due?: string; sprintId?: string; claimId?: string; body?: string; evidenceIds?: string[]; afterId?: string; chatId?: string }) => call<Ticket>(`${base(project)}/tickets`, json('POST', input)),
	patch: (project: string, id: string, patch: TicketPatch, version?: number) => call<Ticket>(tk(project, id), json('PATCH', patch, version === undefined ? {} : { 'If-Match': String(version) })),
	move: (project: string, id: string, move: { status: TicketStatus; beforeId?: string; afterId?: string; sprintId?: string | null }, version?: number) => call<Ticket>(`${tk(project, id)}/move`, json('POST', move, version === undefined ? {} : { 'If-Match': String(version) })),
	remove: (project: string, id: string) => call<void>(tk(project, id), json('DELETE')),
	link: (project: string, id: string, evidenceId: string) => call<Ticket>(`${tk(project, id)}/links`, json('POST', { evidenceId })),
	unlink: (project: string, id: string, evidenceId: string) => call<Ticket>(`${tk(project, id)}/links/${encodeURIComponent(evidenceId)}`, json('DELETE')),
	chatDraft: (project: string, id: string, include: string[]) => call<ChatDraft>(`${tk(project, id)}/chat-draft`, json('POST', { include })),
	activity: (project: string) => call<{ activity: ActivityItem[] }>(`${base(project)}/activity?limit=40`, { cache: 'no-store' }).then((r) => r.activity),
	sprints: (project: string) => call<{ sprints: Sprint[] }>(`${base(project)}/sprints`, { cache: 'no-store' }).then((r) => r.sprints),
	createSprint: (project: string, input: { name: string; start: string; end: string; goal?: string }) => call<Sprint>(`${base(project)}/sprints`, json('POST', input)),
	patchSprint: (project: string, id: string, input: { name?: string; start?: string; end?: string; goal?: string }) => call<Sprint>(`${base(project)}/sprints/${encodeURIComponent(id)}`, json('PATCH', input)),
	closeSprint: (project: string, id: string, carry: 'next' | 'backlog' | 'keep', nextSprintId?: string) => call<{ done: number; carried: number }>(`${base(project)}/sprints/${encodeURIComponent(id)}/close`, json('POST', { carry, ...(nextSprintId ? { nextSprintId } : {}) })),
	deadlines: (project: string) => call<{ deadlines: Deadline[] }>(`${base(project)}/deadlines`, { cache: 'no-store' }).then((r) => r.deadlines),
	createDeadline: (project: string, input: { name: string; at: string; tz: string }) => call<Deadline>(`${base(project)}/deadlines`, json('POST', input)),
	removeDeadline: (project: string, id: string) => call<void>(`${base(project)}/deadlines/${encodeURIComponent(id)}`, json('DELETE')),
	icsHref: (project: string) => `${base(project)}/calendar.ics`
};

// ---- starting a chat from a ticket ------------------------------------------------------------
// The chat is bound to the project and ticket only when its first message is sent, so closing the
// chat unsent leaves no trace.
const PENDING = 'postudio.chat-link.';
export function stashChatLink(chatId: string, projectId: string, ticketId: string | null, noteId: string | null = null): void {
	try { sessionStorage.setItem(PENDING + chatId, JSON.stringify({ projectId, ticketId, noteId })); } catch { /* optional */ }
}
export async function flushChatLink(chatId: string): Promise<void> {
	let raw: string | null = null;
	try { raw = sessionStorage.getItem(PENDING + chatId); } catch { return; }
	if (!raw) return;
	try {
		const link = JSON.parse(raw) as { projectId: string; ticketId: string | null; noteId?: string | null };
		const response = await fetch(`/api/chats/${encodeURIComponent(chatId)}/project`, json('PUT', link));
		if (response.ok) sessionStorage.removeItem(PENDING + chatId);
	} catch { /* kept for the next send */ }
}
