<script lang="ts">
import { afterNavigate, goto } from '$app/navigation';
import { page } from '$app/state';
import { onMount } from 'svelte';
import { getJson, postJson } from '$lib/api';
import Badge from '$lib/components/Badge.svelte';
import Icon from '$lib/components/Icon.svelte';
import AccountSummary from '$lib/components/AccountSummary.svelte';
import { activityBadge } from '$lib/format';
import { pairedHostOrigins, sessionOrigin } from '$lib/fleet';
import { board, sortRows } from '$lib/board.svelte';
import { groupWorkspaceRows, hostWorkspaceRows, isTemporaryWorkspace, visibleWorkspaceRows, workspaceActivity, workspaceSessionHref, type WorkspaceHost, type WorkspaceSession } from '$lib/workspaces';
import { chatDisplayTitle, chatPreviewTitles, chatTitleOverrides, parseChatList, parseCreatedChat, type ChatSummary } from '$lib/chats';
import { ui } from '$lib/ui.svelte';
import type { BoardRow } from '$lib/types';

let { compact = false }: { compact?: boolean } = $props();
const railControl = 'grid size-9 place-items-center rounded-[9px] text-neutral-700 hover:bg-neutral-200/80 focus-visible:outline-2 focus-visible:outline-sky-700 dark:text-neutral-200 dark:hover:bg-neutral-800';
const chatMode = $derived(page.url.pathname === '/c' || page.url.pathname.startsWith('/c/') || page.url.pathname === '/library' || page.url.pathname.startsWith('/projects'));
const researchMode = $derived(page.url.pathname.startsWith('/research'));
let workspaceHosts = $state.raw<WorkspaceHost[]>([]);
const pairedHosts = $derived(workspaceHosts.filter((host) => host.origin !== page.url.origin));
const boardRows = $derived(sortRows(board.rows));
const rows = $derived.by(() => {
const currentHostAllowed = board.origin === page.url.origin || pairedHosts.some((host) => host.origin === board.origin);
const liveOrigin = board.connected && currentHostAllowed ? board.origin : '';
const roster = workspaceHosts.filter((host) => host.origin !== liveOrigin).flatMap((host) => host.rows);
return sortRows(liveOrigin ? [...roster, ...boardRows] : roster);
});
const activeHost = $derived.by(() => {
try { return page.url.pathname.startsWith('/s/') ? sessionOrigin(page.url.search) ?? page.url.origin : board.origin; }
catch { return ''; }
});
let pinnedRow = $state.raw<BoardRow | undefined>();
let pinnedHostResponding = $state(false);
let peerRosterUnavailable = $state(false);
let refreshingPeers = false;
let workspaceRosterLoaded = $state(false);
const selectedRow = $derived(boardRows.find((row) => row.sessionId === page.params.id && rowOrigin(row) === activeHost) ?? (pinnedRow && pinnedRow.sessionId === page.params.id && pinnedRow.apiOrigin === activeHost ? pinnedRow : undefined));
const selectedWorkspaceName = $derived(selectedRow?.cwd?.split(/[\\/]/).filter(Boolean).at(-1) || (page.url.pathname === '/new' ? '새 작업' : page.url.pathname.startsWith('/s/') ? '작업공간' : 'Postudio'));
const selectedHostConnected = $derived(activeHost === board.origin ? board.connected : !!pinnedRow && pinnedRow.apiOrigin === activeHost && pinnedRow.sessionId === page.params.id && pinnedHostResponding);
$effect(() => {
const sid = page.url.pathname.startsWith('/s/') ? page.params.id : undefined;
const host = activeHost;
pinnedRow = undefined; pinnedHostResponding = false;
if (!sid || !host || host === board.origin) return;
let current = true;
const refresh = async () => {
try {
const result = await getJson<{ sessions: BoardRow[] }>('/api/sessions', host);
if (!current) return;
const selected = result.sessions.find((item) => item.sessionId === sid);
pinnedRow = selected ? { ...selected, apiOrigin: host } : undefined;
pinnedHostResponding = true;
} catch { if (current) pinnedHostResponding = false; }
};
void refresh();
const timer = setInterval(() => void refresh(), 2000);
return () => { current = false; clearInterval(timer); };
});
let showTemporary = $state(false);
const temporaryRows = $derived(groupWorkspaceRows(rows)
.filter((group) => isTemporaryWorkspace(group.cwd ?? ''))
.flatMap((group) => group.rows));
const visibleRows = $derived(visibleWorkspaceRows(rows, showTemporary, page.params.id, activeHost, board.origin));
const groups = $derived(groupWorkspaceRows(visibleRows));
let openGroups = $state<Record<string, boolean>>({});
let chats = $state.raw<ChatSummary[]>([]);
let chatListLoading = $state(true);
let chatListLoaded = $state(false);
let chatListError = $state('');
let createError = $state('');
let creatingChat = $state(false);
let chatRequestId = 0;

const activeGroupId = $derived(groups.find((group) => group.rows.some((row) => page.params.id === row.sessionId && rowOrigin(row) === activeHost))?.id);
$effect(() => {
const activeId = page.params.id;
const groupId = activeGroupId;
if (activeId && groupId) openGroups[groupId] = true;
});

async function refreshChatList() {
const request = ++chatRequestId;
if (!chatListLoaded) chatListLoading = true;
try {
const next = parseChatList(await getJson<unknown>('/api/chats'));
if (request !== chatRequestId) return;
chats = next;
chatListLoaded = true;
chatListError = '';
} catch (cause) {
if (request === chatRequestId) chatListError = cause instanceof Error ? cause.message : '알 수 없는 오류';
} finally {
if (request === chatRequestId) chatListLoading = false;
}
}

async function createChat() {
if (creatingChat) return;
creatingChat = true;
createError = '';
try {
const chat = parseCreatedChat(await postJson<unknown>('/api/chats', {}));
await goto(`/c/${encodeURIComponent(chat.chatId)}`);
} catch (cause) {
createError = cause instanceof Error ? cause.message : '알 수 없는 오류';
} finally {
creatingChat = false;
}
}

async function refreshPairedHosts() {
if (chatMode || refreshingPeers) return;
refreshingPeers = true;
const local = page.url.origin;
try {
const [roster, localSessions] = await Promise.allSettled([
getJson<unknown>('/api/connections').then((result) => pairedHostOrigins(result, local)),
fetchWorkspaceHost(local, local)
]);
const origins = roster.status === 'fulfilled' ? roster.value : [];
peerRosterUnavailable = roster.status === 'rejected';
const cached = new Map(workspaceHosts.map((host) => [host.origin, host]));
const peerRows = roster.status === 'fulfilled'
? await Promise.all(origins.map((origin) => fetchWorkspaceHost(origin, local)))
: [...cached.values()].filter((host) => host.origin !== local).map((host) => ({ ...host, online: false }));
workspaceHosts = [localSessions.status === 'fulfilled' ? localSessions.value : { origin: local, online: false, rows: cached.get(local)?.rows ?? [] }, ...peerRows];
workspaceRosterLoaded = true;
} finally {
refreshingPeers = false;
}
}

async function fetchWorkspaceHost(origin: string, local: string): Promise<WorkspaceHost> {
try {
const rows = hostWorkspaceRows(await getJson<unknown>('/api/sessions', origin === local ? undefined : origin), origin);
return { origin, online: true, rows };
} catch {
return { origin, online: false, rows: workspaceHosts.find((host) => host.origin === origin)?.rows ?? [] };
}
}

function isWorkspaceHostOnline(origin: string): boolean {
return (board.connected && board.origin === origin) || workspaceHosts.find((host) => host.origin === origin)?.online === true;
}

function workspaceHref(row: BoardRow): string | undefined {
return workspaceSessionHref(row.sessionId, rowOrigin(row), page.url.origin);
}

afterNavigate(() => {
void refreshChatList();
void refreshPairedHosts();
});
onMount(() => {
const chatTimer = window.setInterval(() => void refreshChatList(), 15000);
const fleetTimer = window.setInterval(() => {
if (!document.hidden) void refreshPairedHosts();
}, 5000);
return () => { window.clearInterval(chatTimer); window.clearInterval(fleetTimer); };
});

function setGroupOpen(id: string, event: Event) {
openGroups[id] = (event.currentTarget as HTMLDetailsElement).open;
}

function close() {
ui.drawerOpen = false;
}

function rowOrigin(row: typeof board.rows[number]): string {
return row.apiOrigin ?? board.origin;
}

function containsActiveSession(item: WorkspaceSession): boolean {
return (item.row.sessionId === page.params.id && rowOrigin(item.row) === activeHost)
|| item.children.some(containsActiveSession);
}

function hostLabel(origin: string): string {
try { return new URL(origin).host; } catch { return '호스트 확인 필요'; }
}
const selectedHostState = $derived(selectedHostConnected ? '연결됨' : !workspaceRosterLoaded || isWorkspaceHostOnline(activeHost) ? '대기' : '끊김');

function portsHref(): string {
const origin = board.origin;
return origin && origin !== (typeof location === 'undefined' ? '' : location.origin) ? `/ports?host=${encodeURIComponent(origin)}` : '/ports';
}
</script>

{#snippet sessionItem(item: WorkspaceSession)}
{@const row = item.row}
{@const active = page.params.id === row.sessionId && rowOrigin(row) === activeHost}
{@const badge = activityBadge(row.activity)}
<div class="flex flex-col gap-0.5">
<a href={workspaceHref(row)} onclick={close} aria-current={active ? 'page' : undefined} class={['flex min-h-9 flex-col justify-center gap-1 rounded-lg px-3 py-1.5 text-neutral-800 hover:bg-neutral-200/70 dark:text-neutral-200 dark:hover:bg-neutral-800', active && 'bg-neutral-200 dark:bg-neutral-800']}>
<span class="flex items-center gap-2"><span class="min-w-0 flex-1 truncate text-sm">{row.title || '제목 없는 작업'}</span>{#if row.isWorktree}<span class="rounded px-1 text-[10px] text-neutral-600 ring-1 ring-neutral-300 dark:text-neutral-300 dark:ring-neutral-700" title="worktree">WT</span>{/if}</span>
<span class="flex items-center gap-2"><span title={!isWorkspaceHostOnline(rowOrigin(row)) ? '마지막으로 확인된 상태' : row.activity === 'dormant' ? '저장된 작업이며 현재 실행 프로세스가 없습니다.' : row.activity === 'idle' ? '상주 프로세스가 있으나 실행 중인 턴이 없습니다.' : row.activity === 'needs_input' ? '권한·질문·계획 응답 대기' : undefined}><Badge label={badge.label} tone={badge.tone} /></span>{#if Number.isFinite(row.lastChangeUnixMs) && row.lastChangeUnixMs > 0}<time class="ml-auto text-[11px] text-neutral-600 dark:text-neutral-300" datetime={new Date(row.lastChangeUnixMs).toISOString()} title={new Date(row.lastChangeUnixMs).toLocaleString('ko-KR')}>{new Date(row.lastChangeUnixMs).toLocaleString('ko-KR', { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' })}</time>{/if}</span>
</a>
{#if item.children.length}
<details open={item.children.some(containsActiveSession)} class="ml-3 rounded-lg px-2 text-xs text-neutral-600 dark:text-neutral-300">
<summary class="min-h-8 cursor-pointer content-center">하위 에이전트 · {item.children.length}</summary>
<div class="flex flex-col gap-0.5 border-l border-neutral-200 pl-1 dark:border-neutral-700">
{#each item.children as child (JSON.stringify([rowOrigin(child.row), child.row.sessionId]))}{@render sessionItem(child)}{/each}
</div>
</details>
{/if}
</div>
{/snippet}

<svelte:window onfocus={() => { void refreshChatList(); void refreshPairedHosts(); }} />

{#if compact}
<nav aria-label="빠른 메뉴" class="flex h-full flex-col items-center gap-1.5 border-r border-neutral-200 bg-[#f7f7f8] py-3 dark:border-neutral-800 dark:bg-neutral-900">
 <button type="button" class={railControl} aria-label="사이드바 펼치기" title="사이드바 펼치기" onclick={() => ui.toggleSidebar()}><Icon name="sidebar" class="size-[18px]" /></button>
 {#if chatMode}
 <button type="button" class={railControl} aria-label="새 채팅" title="새 채팅" disabled={creatingChat} onclick={createChat}><Icon name="new" class="size-[18px]" /></button>
 <a href="/c" class={railControl} aria-label="채팅 목록" title="채팅 목록"><Icon name="list" class="size-[18px]" /></a>
 <a href="/library" class={railControl} aria-label="논문 서재" title="논문 서재"><Icon name="book" class="size-[18px]" /></a>
 <a href="/projects" class={railControl} aria-label="연구 프로젝트" title="연구 프로젝트"><Icon name="project" class="size-[18px]" /></a>
 {#if createError}<span class="sr-only" role="alert">채팅을 만들지 못했어요. {createError}</span>{/if}
 <a href="/new" class={railControl} aria-label="작업" title="작업"><Icon name="terminal" class="size-[18px]" /></a>
 {:else}
 <a href="/new" class={railControl} aria-label="새 작업" title="새 작업"><Icon name="new" class="size-[18px]" /></a>
 <a href="/research" class={railControl} aria-label="연구 워크스페이스" title="연구 워크스페이스"><Icon name="book" class="size-[18px]" /></a>
 <a href="/c" class={railControl} aria-label="채팅" title="채팅"><Icon name="chat" class="size-[18px]" /></a>
 {/if}
 <a href="/settings" class={`${railControl} mt-auto`} aria-label="설정" title="설정"><Icon name="settings" class="size-[18px]" /></a>
</nav>
{:else}
<header class="flex min-h-[60px] shrink-0 items-center justify-between gap-2 px-3">
{#if chatMode}<span class="text-base font-bold">AI 채팅</span>{:else}<div class="min-w-0 flex-1"><div class="flex min-w-0 items-center gap-2 text-sm font-semibold"><svg class="size-4 shrink-0" aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M3 6h7l2 2h9v11H3z" /></svg><span class="truncate" title={selectedRow?.cwd ?? selectedWorkspaceName}>{selectedWorkspaceName}</span>{#if selectedRow?.activity === 'working'}<span class="size-3 shrink-0 animate-spin rounded-full border-2 border-neutral-400 border-t-neutral-800 motion-reduce:animate-none" role="img" aria-label="작업 실행 중"></span>{/if}</div><div class="mt-1 truncate pl-6 text-[11.5px] text-neutral-500 dark:text-neutral-400" title={selectedRow ? rowOrigin(selectedRow) : activeHost}><span class="mr-1 inline-block size-[7px] rounded-full" class:bg-green-600={selectedHostState === '연결됨'} class:bg-amber-500={selectedHostState === '대기'} class:bg-neutral-400={selectedHostState === '끊김'}></span>{hostLabel(selectedRow ? rowOrigin(selectedRow) : activeHost)} · {selectedHostState}</div></div>{/if}
{#if !chatMode && page.url.pathname.startsWith('/s/') && selectedRow && activeHost}
<a href="/s/{encodeURIComponent(selectedRow.sessionId)}/artifacts{page.url.search}" onclick={close} class="shrink-0 rounded-lg px-2 py-1.5 text-xs text-neutral-600 hover:bg-neutral-200/70 dark:text-neutral-300 dark:hover:bg-neutral-800">아티팩트</a>
{/if}
<button type="button" class="hidden size-9 shrink-0 items-center justify-center rounded-lg text-neutral-600 hover:bg-neutral-200/70 focus-visible:outline-2 focus-visible:outline-neutral-500 lg:flex dark:hover:bg-neutral-800" aria-label="사이드바 줄이기" title="사이드바 줄이기" onclick={() => ui.toggleSidebar()}><Icon name="sidebar" class="size-[18px]" /></button>
</header>

<nav aria-label="작업 모드" class="mx-3 flex h-10 shrink-0 gap-[2px] rounded-[11px] bg-[#e8e8eb] p-[3px] dark:bg-neutral-800">
<a href="/c" onclick={close} aria-current={chatMode ? 'page' : undefined} class={['flex flex-1 items-center justify-center gap-2 rounded-lg text-[13.5px] focus-visible:outline-2 focus-visible:outline-neutral-500', chatMode ? 'bg-white font-semibold text-neutral-900 shadow-sm dark:bg-neutral-950 dark:text-white' : 'font-medium text-neutral-600 dark:text-neutral-300']}><Icon name="chat" class="size-4" />채팅</a>
<a href="/new" onclick={close} aria-current={!chatMode && !researchMode ? 'page' : undefined} class={['flex flex-1 items-center justify-center gap-2 rounded-lg text-[13.5px] focus-visible:outline-2 focus-visible:outline-neutral-500', !chatMode && !researchMode ? 'bg-white font-semibold text-neutral-900 shadow-sm dark:bg-neutral-950 dark:text-white' : 'font-medium text-neutral-600 dark:text-neutral-300']}><Icon name="terminal" class="size-4" />작업</a>
</nav>

<div class="flex shrink-0 items-center gap-1 px-3 pt-2">
<button type="button" disabled={chatMode && creatingChat} class="flex h-9 flex-1 items-center gap-2 rounded-[10px] border border-neutral-200 bg-white px-3 text-left text-[13.5px] font-semibold hover:bg-neutral-200/70 focus-visible:outline-2 focus-visible:outline-neutral-500 disabled:opacity-50 dark:hover:bg-neutral-800" onclick={() => chatMode ? createChat() : goto('/new')}><Icon name="new" class="size-4" />{chatMode ? (creatingChat ? '채팅 만드는 중…' : '새 채팅') : '새 작업'}</button>
<button type="button" class="flex size-9 items-center justify-center rounded-lg hover:bg-neutral-200/70 focus-visible:outline-2 focus-visible:outline-neutral-500 lg:hidden dark:hover:bg-neutral-800" aria-label="메뉴 닫기" onclick={close}><Icon name="close" /></button>
</div>

{#if chatMode}
<nav aria-label="채팅 목록" class="flex shrink-0 flex-col px-3 pt-1">
<a href="/c" onclick={close} aria-current={page.route.id === '/c' || page.route.id === '/c/[id]' ? 'page' : undefined} class="flex h-9 items-center gap-2 rounded-lg px-3 text-sm text-neutral-700 hover:bg-neutral-200/70 focus-visible:outline-2 focus-visible:outline-neutral-500 dark:text-neutral-300 dark:hover:bg-neutral-800"><Icon name="list" class="size-4" />채팅 목록</a>
<a href="/library" onclick={close} aria-current={page.url.pathname === '/library' ? 'page' : undefined} class={['flex h-9 items-center gap-2 rounded-lg px-3 text-sm text-neutral-700 hover:bg-neutral-200/70 focus-visible:outline-2 focus-visible:outline-neutral-500 dark:text-neutral-300 dark:hover:bg-neutral-800', page.url.pathname === '/library' && 'bg-neutral-200 dark:bg-neutral-800']}><Icon name="book" class="size-4 shrink-0" />논문 서재</a>
<a href="/projects" onclick={close} aria-current={page.url.pathname === '/projects' ? 'page' : undefined} class={['flex h-9 items-center gap-2 rounded-lg px-3 text-sm text-neutral-700 hover:bg-neutral-200/70 focus-visible:outline-2 focus-visible:outline-neutral-500 dark:text-neutral-300 dark:hover:bg-neutral-800', page.url.pathname === '/projects' && 'bg-neutral-200 dark:bg-neutral-800']}><Icon name="project" class="size-4 shrink-0" />연구 프로젝트</a>
</nav>
{:else}
<section aria-label="연구" class="flex shrink-0 flex-col px-3 pt-2">
<h2 class="px-2 py-1 text-xs font-semibold text-neutral-500">연구</h2>
<a href="/research{board.origin ? `?host=${encodeURIComponent(board.origin)}` : ''}" onclick={close} aria-current={page.url.pathname.startsWith('/research') ? 'page' : undefined} class={['flex h-9 items-center gap-2 rounded-lg px-3 text-sm text-neutral-700 hover:bg-neutral-200/70 focus-visible:outline-2 focus-visible:outline-neutral-500 dark:text-neutral-300 dark:hover:bg-neutral-800', page.url.pathname.startsWith('/research') && 'bg-neutral-200 dark:bg-neutral-800']}><Icon name="book" class="size-4 shrink-0" />연구 워크스페이스</a>
</section>
{/if}

<div class="flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto px-3 pb-2 pt-2">
{#if chatMode}
<section aria-labelledby="chat-list-heading" class="flex flex-col gap-0.5">
<div class="flex h-9 items-center justify-between gap-2 px-2">
<h2 id="chat-list-heading" class="text-xs font-semibold text-neutral-600 dark:text-neutral-300">최근 채팅</h2>
<a href="/c" onclick={close} class="rounded px-1 py-1 text-xs text-neutral-600 hover:bg-neutral-200/70 focus-visible:outline-2 focus-visible:outline-neutral-500 dark:text-neutral-300 dark:hover:bg-neutral-800">모두 보기</a>
</div>
{#if chatListLoading && !chatListLoaded}<p role="status" class="px-3 py-1 text-xs text-neutral-600 dark:text-neutral-300">채팅 목록을 불러오는 중입니다.</p>{:else if chatListLoaded && chats.length === 0}<p class="px-3 py-1 text-xs text-neutral-600 dark:text-neutral-300">채팅이 없습니다.</p>{/if}
{#if chatListError}<div class="mx-2 rounded-lg bg-red-50 px-3 py-2 text-xs text-red-800 dark:bg-red-950 dark:text-red-200"><p role="alert">채팅 목록을 불러오지 못했습니다.</p><button type="button" class="min-h-8 underline underline-offset-4" onclick={() => void refreshChatList()}>다시 시도</button></div>{/if}
{#if createError}<p role="alert" class="mx-2 rounded-lg bg-red-50 px-3 py-2 text-xs text-red-800 dark:bg-red-950 dark:text-red-200">채팅을 만들지 못했습니다. {createError}</p>{/if}
{#each chats as chat (chat.chatId)}<a href="/c/{encodeURIComponent(chat.chatId)}" onclick={close} aria-current={page.route.id === '/c/[id]' && page.params.id === chat.chatId ? 'page' : undefined} class={['flex h-9 items-center gap-2 rounded-lg px-3 text-sm text-neutral-700 hover:bg-neutral-200/70 focus-visible:outline-2 focus-visible:outline-neutral-500 dark:text-neutral-300 dark:hover:bg-neutral-800', page.route.id === '/c/[id]' && page.params.id === chat.chatId && 'bg-neutral-200 dark:bg-neutral-800']}><Icon name="chat" class="size-4 shrink-0 text-neutral-500" /><span class="min-w-0 flex-1 truncate">{chatDisplayTitle(chat, [], $chatPreviewTitles, $chatTitleOverrides)}</span></a>{/each}
</section>
{:else}
<section aria-label="원격 연결" class="mb-3 flex flex-col gap-2 px-2 pt-2">
<h2 class="text-xs font-semibold text-neutral-500">원격 연결</h2>
<div class="flex min-w-0 items-center gap-2 text-xs"><Icon name="server" class="size-4 shrink-0" /><span class="min-w-0 flex-1 truncate" title={activeHost}>활성 호스트: {hostLabel(activeHost)}</span><span class="shrink-0" class:text-green-700={selectedHostConnected}>{selectedHostState}</span></div>
{#if pairedHosts.length}
<ul aria-label="페어링된 호스트" class="flex flex-col gap-0.5">
{#each pairedHosts as peer (peer.origin)}
<li>
<a href={`${peer.origin}/new`} onclick={close} title={peer.origin} class="flex min-h-9 min-w-0 items-center gap-2 rounded-lg px-2 text-xs hover:bg-neutral-200/70 focus-visible:outline-2 focus-visible:outline-neutral-500 dark:hover:bg-neutral-800">
<span class="size-[7px] shrink-0 rounded-full" class:bg-green-600={isWorkspaceHostOnline(peer.origin)} class:bg-neutral-400={!isWorkspaceHostOnline(peer.origin)}></span><span class="min-w-0 flex-1 truncate">{new URL(peer.origin).host}</span><span class="shrink-0" class:text-green-700={isWorkspaceHostOnline(peer.origin)}>{isWorkspaceHostOnline(peer.origin) ? '연결됨' : '끊김'}</span>
</a>
</li>
{/each}
</ul>
{/if}
{#if peerRosterUnavailable}<p class="text-xs text-neutral-500">페어링된 호스트 목록을 확인하지 못했습니다.</p>{/if}
</section>
<section aria-labelledby="coding-workspace-heading" class="flex flex-col gap-0.5">
<div class="flex h-9 items-center justify-between gap-2 px-2"><h2 id="coding-workspace-heading" class="text-xs font-semibold text-neutral-600 dark:text-neutral-300">워크스페이스</h2><a href={portsHref()} onclick={close} class="rounded px-1 py-1 text-xs text-neutral-600 hover:bg-neutral-200/70 focus-visible:outline-2 focus-visible:outline-neutral-500 dark:text-neutral-300 dark:hover:bg-neutral-800">포트</a></div>
{#if !workspaceRosterLoaded && !rows.length}<p role="status" class="px-2 text-xs text-neutral-600 dark:text-neutral-300">호스트별 작업을 불러오는 중입니다.</p>{:else if rows.length === 0 && workspaceHosts.some((host) => isWorkspaceHostOnline(host.origin))}<p class="px-2 text-xs text-neutral-600 dark:text-neutral-300">접속 가능한 호스트에 코딩 작업이 없습니다.</p>{:else if rows.length === 0}<p class="px-2 text-xs text-neutral-600 dark:text-neutral-300">작업 목록에 접속할 수 없습니다.</p>{/if}
{#if temporaryRows.length}<button type="button" class="min-h-9 rounded-lg px-3 text-left text-xs text-neutral-600 hover:bg-neutral-200/70 dark:text-neutral-300" aria-expanded={showTemporary} onclick={() => (showTemporary = !showTemporary)}>{showTemporary ? '임시 작업 숨기기' : '임시 작업 보기'} · {temporaryRows.length}</button>{/if}
{#each groups as group (group.id)}
{@const badge = activityBadge(workspaceActivity(group.rows))}
{@const groupRow = group.rows.find((row) => row.sessionId === page.params.id && rowOrigin(row) === activeHost) ?? group.rows[0]}
<div class="mt-1 rounded-lg border border-neutral-200/80 dark:border-neutral-800">
<a href={groupRow && workspaceHref(groupRow)} onclick={close} class="flex min-h-9 min-w-0 items-center gap-2 rounded-lg px-2 text-xs font-medium hover:bg-neutral-200/70 focus-visible:outline-2 focus-visible:outline-neutral-500 dark:hover:bg-neutral-800" title={group.title}>
<span class="min-w-0 flex-1 truncate">{group.label}</span>
{#if isWorkspaceHostOnline(group.host)}<Badge label={badge.label} tone={badge.tone} />{:else}<Badge label="접속 확인 실패" tone="off" />{/if}
</a>
<div class="flex min-w-0 items-center gap-1 px-2 text-[10px] text-neutral-500 dark:text-neutral-400"><span class="min-w-0 truncate" title={group.host}>{group.host === page.url.origin ? '현재 호스트' : group.host.replace(/^https?:\/\//, '')}</span>{#if group.secondary && group.secondary !== group.host}<span class="truncate" title={group.title}>· {group.secondary}</span>{/if}</div>
<details class="group/workspace" open={openGroups[group.id] ?? !isTemporaryWorkspace(group.cwd ?? '')} ontoggle={(event) => setGroupOpen(group.id, event)}>
<summary class="flex min-h-8 cursor-pointer select-none items-center gap-2 rounded-lg px-2 text-xs text-neutral-600 hover:bg-neutral-200/70 dark:text-neutral-300 dark:hover:bg-neutral-800"><Icon name="chevron" class="size-3 shrink-0 transition-transform group-open/workspace:rotate-90" />작업 {group.rows.length}개{#if !isWorkspaceHostOnline(group.host)} · 마지막 확인 기록{/if}</summary>
{#if group.cwd && isTemporaryWorkspace(group.cwd)}<details class="mx-2 rounded-lg px-2 text-xs text-neutral-600 dark:text-neutral-300"><summary class="min-h-8 cursor-pointer content-center underline underline-offset-4">임시 작업공간의 실제 경로</summary><code class="block overflow-x-auto py-1 font-mono">{group.cwd}</code></details>{/if}
{#each group.sessions as item (JSON.stringify([rowOrigin(item.row), item.row.sessionId]))}{@render sessionItem(item)}{/each}
{#if group.orphanSessions.length}
<details open={group.orphanSessions.some(containsActiveSession)} class="ml-3 rounded-lg px-2 text-xs text-neutral-600 dark:text-neutral-300">
<summary class="min-h-8 cursor-pointer content-center">부모 미확인 하위 작업 · {group.orphanSessions.length}</summary>
{#each group.orphanSessions as item (JSON.stringify([rowOrigin(item.row), item.row.sessionId]))}{@render sessionItem(item)}{/each}
</details>
{/if}</details></div>{/each}
</section>
{/if}
</div>

<footer class="flex shrink-0 items-center gap-2 border-t border-neutral-200 px-3 py-2 dark:border-neutral-800">
<AccountSummary />
<a href="/settings" onclick={close} aria-label="설정" title="설정" class="flex size-9 items-center justify-center rounded-lg text-neutral-600 hover:bg-neutral-200/70 focus-visible:outline-2 focus-visible:outline-neutral-500 dark:text-neutral-300 dark:hover:bg-neutral-800"><Icon name="settings" class="size-4" /></a>
</footer>
{/if}
