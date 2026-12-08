<script module lang="ts">
type Provider = 'chatgpt' | 'claude' | 'grok' | 'openrouter';

export function newProviderAccountId(provider: Provider): string {
	const random = crypto.getRandomValues(new Uint8Array(12));
	return `${provider}-${Array.from(random, (byte) => byte.toString(16).padStart(2, '0')).join('')}`;
}

export type LoginStatus = 'starting' | 'pending' | 'completed' | 'failed' | 'cancelled' | 'expired';
export type LoginStart = { jobId: string; status: 'starting'; callbackMode: 'host_loopback' };
export type LoginPoll = { status: LoginStatus; authorizationUrl?: string };

const LOGIN_STATUSES: LoginStatus[] = ['starting', 'pending', 'completed', 'failed', 'cancelled', 'expired'];

export function isLocalLoginHost(hostname: string): boolean {
	const host = hostname.toLowerCase();
	return host === 'localhost' || host === '127.0.0.1' || host === '::1' || host === '[::1]';
}

export function isWebLoginPage(protocol: string, hostname: string): boolean {
	return protocol === 'https:' || (protocol === 'http:' && isLocalLoginHost(hostname));
}

export function safeAuthorizationHref(value?: string): string | null {
	if (!value) return null;
	try {
		const url = new URL(value);
		const provider = ['auth.openai.com', 'claude.ai', 'openrouter.ai', 'auth.x.ai', 'accounts.x.ai'].includes(url.hostname);
		return url.protocol === 'https:' && provider && !url.username && !url.password && !url.port && !url.hash ? url.href : null;
	} catch {
		return null;
	}
}

export function loginCallbackAddress(authorizationHref: string): string | null {
	try {
		if (!safeAuthorizationHref(authorizationHref)) return null;
		const authorization = new URL(authorizationHref);
		const redirects = authorization.searchParams.getAll(authorization.hostname === 'openrouter.ai' ? 'callback_url' : 'redirect_uri');
		if (redirects.length !== 1) return null;
		const url = new URL(redirects[0]);
		return url.protocol === 'http:' && isLocalLoginHost(url.hostname) && url.port && !url.username && !url.password && !url.search && !url.hash ? url.href : null;
	} catch { return null; }
}

export function parseLoginStart(value: unknown): LoginStart {
	if (!value || typeof value !== 'object') throw new Error('Invalid login response.');
	const response = value as Record<string, unknown>;
	if (typeof response.jobId !== 'string' || !response.jobId || response.status !== 'starting' || response.callbackMode !== 'host_loopback') {
		throw new Error('Invalid login response.');
	}
	return { jobId: response.jobId, status: 'starting', callbackMode: 'host_loopback' };
}

export function parseLoginPoll(value: unknown): LoginPoll {
	if (!value || typeof value !== 'object') throw new Error('Invalid login status response.');
	const response = value as Record<string, unknown>;
	if (!LOGIN_STATUSES.includes(response.status as LoginStatus) || (response.authorizationUrl !== undefined && typeof response.authorizationUrl !== 'string')) {
		throw new Error('Invalid login status response.');
	}
	return {
		status: response.status as LoginStatus,
		...(response.authorizationUrl === undefined ? {} : { authorizationUrl: response.authorizationUrl })
	};
}
</script>

<script lang="ts">
import { onMount } from 'svelte';
import { getJson, postJson } from '$lib/api';
import { ui } from '$lib/ui.svelte';
import AccountRouting from '$lib/components/AccountRouting.svelte';

type Quota = {
account_id: string;
checked_at: string;
fetched_at: string | null;
status: 'available' | 'unavailable' | 'unsupported';
remaining_percent: number | null;
};
type Account = {
id: string;
provider: Provider;
label: string;
legacy: boolean;
connected: boolean;
email: string | null;
connection_error: 'unreadable' | 'configuration_required' | null;
quota: Quota | null;
};
type AccountLogin = {
jobId: string;
status: LoginStatus;
authorizationUrl?: string;
message?: string;
canceling?: boolean;
startedAt: number;
};
const LOGIN_TIMEOUT_MS = 5 * 60 * 1000;

const PROVIDERS: Provider[] = ['chatgpt', 'claude', 'grok', 'openrouter'];
const PROVIDER_LABEL: Record<Provider, string> = {
chatgpt: 'ChatGPT',
claude: 'Claude',
grok: 'Grok',
openrouter: 'OpenRouter'
};

let accounts = $state<Account[]>([]);
let addingProvider = $state<Provider | null>(null);
let label = $state('');
let editingId = $state('');
let renameLabel = $state('');
let usageById = $state<Record<string, Quota>>({});
let usageOpen = $state<Record<string, boolean>>({});
let loading = $state(false);
let busy = $state(false);
let error = $state('');
let localBrowser = $state(false);
let secureLoginPage = $state(false);
let submittingCallback = $state(false);
let loginJobs = $state<Record<string, AccountLogin>>({});
let loginTimers = new Map<string, ReturnType<typeof setTimeout>>();
let mounted = false;

onMount(() => {
mounted = true;
localBrowser = isLocalLoginHost(window.location.hostname);
secureLoginPage = isWebLoginPage(window.location.protocol, window.location.hostname);
void refresh();
return () => {
mounted = false;
for (const timer of loginTimers.values()) clearTimeout(timer);
loginTimers.clear();
};
});

async function loadAccounts(): Promise<boolean> {
loading = true;
try {
accounts = await getJson<Account[]>('/api/accounts');
return true;
} catch {
accounts = [];
error = '이 서버에서 계정 관리 API를 사용할 수 없습니다. 지원되는 Postudio node에서 다시 열어 주세요.';
return false;
} finally {
loading = false;
}
}

async function refresh(announce = false) {
if (busy) return;
busy = true;
error = '';
const loaded = await loadAccounts();
if (announce) ui.notify(loaded ? '계정 목록을 새로고침했습니다.' : '계정 목록을 새로고침하지 못했습니다.', loaded ? 'success' : 'error');
busy = false;
}

function setLoginJob(accountId: string, job: AccountLogin) {
loginJobs = { ...loginJobs, [accountId]: job };
}

function stopLoginTimer(accountId: string) {
const timer = loginTimers.get(accountId);
if (timer !== undefined) clearTimeout(timer);
loginTimers.delete(accountId);
}

function isActiveLogin(accountId: string): boolean {
const status = loginJobs[accountId]?.status;
return status === 'starting' || status === 'pending';
}

function canStartWebLogin(): boolean {
return secureLoginPage;
}

function scheduleLoginPoll(accountId: string, jobId: string, delay: number) {
stopLoginTimer(accountId);
loginTimers.set(accountId, setTimeout(() => {
loginTimers.delete(accountId);
void pollLogin(accountId, jobId);
}, delay));
}

async function startLogin(account: Account) {
if (!canStartWebLogin() || isActiveLogin(account.id)) return;
stopLoginTimer(account.id);
const startedAt = Date.now();
try {
const response = parseLoginStart(await postJson<unknown>('/api/accounts/login', { id: account.id }));
if (!mounted) return;
setLoginJob(account.id, { jobId: response.jobId, status: response.status, startedAt });
scheduleLoginPoll(account.id, response.jobId, 1000);
} catch (cause) {
if (!mounted) return;
ui.notify('로그인 요청을 시작하지 못했습니다.', 'error');
setLoginJob(account.id, {
jobId: '',
status: 'failed',
message: cause instanceof Error ? cause.message : '로그인 요청을 시작하지 못했습니다.',
startedAt
});
}
}

async function pollLogin(accountId: string, jobId: string) {
const current = loginJobs[accountId];
if (!mounted || !current || current.jobId !== jobId || !isActiveLogin(accountId)) return;
if (Date.now() - current.startedAt >= LOGIN_TIMEOUT_MS) {
setLoginJob(accountId, { ...current, status: 'expired', message: '로그인 대기 시간이 초과되었습니다. 다시 시도해 주세요.' });
ui.notify('로그인이 만료되었습니다.', 'error');
return;
}
try {
const response = parseLoginPoll(await getJson<unknown>(`/api/accounts/login/${encodeURIComponent(jobId)}`));
if (!mounted) return;
const latest = loginJobs[accountId];
if (!latest || latest.jobId !== jobId || !isActiveLogin(accountId)) return;
const next = { ...latest, status: response.status, authorizationUrl: response.authorizationUrl, message: undefined };
setLoginJob(accountId, next);
if (response.status !== latest.status) {
if (response.status === 'completed') ui.notify('로그인이 완료되었습니다.');
else if (response.status === 'failed') ui.notify('로그인에 실패했습니다.', 'error');
else if (response.status === 'expired') ui.notify('로그인이 만료되었습니다.', 'error');
else if (response.status === 'cancelled') ui.notify('로그인이 취소되었습니다.', 'error');
}
if (response.status === 'completed') {
stopLoginTimer(accountId);
await loadAccounts();
} else if (response.status === 'starting' || response.status === 'pending') {
scheduleLoginPoll(accountId, jobId, 1500);
} else {
stopLoginTimer(accountId);
}
} catch (cause) {
if (!mounted) return;
const latest = loginJobs[accountId];
if (!latest || latest.jobId !== jobId || !isActiveLogin(accountId)) return;
setLoginJob(accountId, { ...latest, message: cause instanceof Error ? `로그인 상태를 확인하지 못했습니다. ${cause.message}` : '로그인 상태를 확인하지 못했습니다.' });
scheduleLoginPoll(accountId, jobId, 3000);
}
}

async function cancelLogin(accountId: string) {
const current = loginJobs[accountId];
if (!current || !isActiveLogin(accountId) || current.canceling) return;
stopLoginTimer(accountId);
setLoginJob(accountId, { ...current, canceling: true, message: undefined });
try {
await postJson<unknown>(`/api/accounts/login/${encodeURIComponent(current.jobId)}/cancel`, {});
if (!mounted) return;
const latest = loginJobs[accountId];
if (latest?.jobId === current.jobId) {
setLoginJob(accountId, { ...latest, status: 'cancelled', canceling: false });
if (latest.status !== 'cancelled') ui.notify('로그인이 취소되었습니다.', 'error');
}
} catch (cause) {
if (!mounted) return;
const latest = loginJobs[accountId];
if (latest?.jobId === current.jobId) {
setLoginJob(accountId, { ...latest, canceling: false, message: cause instanceof Error ? `취소 요청에 실패했습니다. ${cause.message}` : '취소 요청에 실패했습니다.' });
ui.notify('로그인 취소 요청에 실패했습니다.', 'error');
scheduleLoginPoll(accountId, current.jobId, 1500);
}
}
}

async function submitCallback(event: SubmitEvent, accountId: string) {
event.preventDefault();
const form = event.currentTarget;
const job = loginJobs[accountId];
if (!(form instanceof HTMLFormElement) || !job || job.status !== 'pending' || submittingCallback) return;
const callbackUrl = new FormData(form).get('callbackUrl');
if (typeof callbackUrl !== 'string' || !callbackUrl.trim()) return;
submittingCallback = true;
try {
await postJson(`/api/accounts/login/${encodeURIComponent(job.jobId)}/callback`, { callbackUrl: callbackUrl.trim() });
form.reset();
} catch {
ui.notify('이 로그인에 해당하는 localhost 주소인지 확인해 주세요.', 'error');
} finally {
submittingCallback = false;
}
}

async function mutate(path: string, body: unknown, operation: string) {
if (busy) return;
busy = true;
error = '';
try {
await postJson<{ ok: boolean }>(path, body);
await loadAccounts();
if (!error) ui.notify(`${operation} 완료`);
} catch {
error = '계정 작업을 완료하지 못했습니다. 호스트의 계정 상태와 입력을 확인해 주세요.';
ui.notify(`${operation} 실패`, 'error');
} finally {
busy = false;
}
}

function openAccountForm(provider: Provider | null) {
if (busy) return;
addingProvider = provider;
label = '';
}

async function addAccount(event: SubmitEvent, provider: Provider) {
event.preventDefault();
const nickname = label.trim();
if (busy || addingProvider !== provider || !nickname) return;
const addedId = newProviderAccountId(provider);
await mutate('/api/accounts/add', { id: addedId, provider, label: nickname }, '계정 추가');
if (!error) {
openAccountForm(null);
const added = accounts.find((account) => account.id === addedId);
if (mounted && added && canStartWebLogin()) await startLogin(added);
}
}

function beginRename(account: Account) {
editingId = account.id;
renameLabel = account.label;
}

async function saveRename(event: SubmitEvent, id: string) {
event.preventDefault();
await mutate('/api/accounts/rename', { id, label: renameLabel }, '계정 이름 변경');
if (!error) editingId = '';
}

async function logout(account: Account) {
if (!window.confirm(`“${account.label}” 계정에서 로그아웃할까요?`)) return;
await mutate('/api/accounts/logout', { id: account.id }, '로그아웃');
}

async function remove(account: Account) {
if (!window.confirm(`“${account.label}” 계정을 제거할까요? 이 작업은 되돌릴 수 없습니다.`)) return;
await mutate('/api/accounts/remove', { id: account.id }, '계정 제거');
}

function loginStatusText(status: LoginStatus): string {
switch (status) {
case 'starting': return '로그인 요청을 시작했습니다.';
case 'pending': return '인증을 기다리는 중입니다.';
case 'completed': return '로그인이 완료되었습니다.';
case 'failed': return '로그인에 실패했습니다.';
case 'cancelled': return '로그인이 취소되었습니다.';
case 'expired': return '로그인이 만료되었습니다.';
}
}

let lastLoaded = $state(0), now = $state(Date.now()), menuId = $state(''), host = $state('');
const AVATAR: Record<Provider, { color: string; letter: string; how: string }> = {
chatgpt: { color: '#3a3a3e', letter: 'G', how: '브라우저 로그인' },
claude: { color: '#b8663f', letter: 'C', how: '브라우저 로그인' },
grok: { color: '#55555a', letter: 'X', how: '브라우저 로그인' },
openrouter: { color: '#5b5fc7', letter: 'O', how: 'API 키' }
};
onMount(() => {
host = window.location.hostname.split('.')[0];
const tick = window.setInterval(() => (now = Date.now()), 30_000);
const reload = window.setInterval(() => { if (!busy) void loadAccounts(); }, 5 * 60_000);
return () => { window.clearInterval(tick); window.clearInterval(reload); };
});
$effect(() => { if (!loading && accounts.length >= 0 && !error) lastLoaded = Date.now(); });
const agoText = $derived(((minutes) => (minutes < 1 ? '방금 갱신' : `${minutes}분 전 갱신`))(Math.floor(Math.max(0, now - lastLoaded) / 60_000)));
const percentOf = (account: Account) => (account.quota?.remaining_percent == null ? null : Math.max(0, Math.min(100, Math.round(account.quota.remaining_percent))));
type Tone = 'ok' | 'low' | 'out' | 'login' | 'pending';
function toneOf(account: Account): Tone {
if (isActiveLogin(account.id)) return 'pending';
if (!account.connected || account.connection_error) return 'login';
const percent = percentOf(account);
return percent === null || percent >= 30 ? 'ok' : percent > 0 ? 'low' : 'out';
}
const DOT: Record<Tone, string> = { ok: '#2fa35f', low: '#c98a00', out: '#d93a2f', login: '#d93a2f', pending: '#2b59c3' };
const listed = $derived(accounts);
const unconnectedProviders = $derived(PROVIDERS.filter((provider) => !accounts.some((account) => account.provider === provider)));
const warning = $derived(accounts.map((account) => ({ account, tone: toneOf(account) })).find((entry) => entry.tone === 'login' || (entry.tone === 'low' && (percentOf(entry.account) ?? 100) < 15) || entry.tone === 'out'));
async function quickAdd(provider: Provider) {
if (busy) return;
const nickname = accounts.some((account) => account.provider === provider) ? `${PROVIDER_LABEL[provider]} ${accounts.filter((account) => account.provider === provider).length + 1}` : PROVIDER_LABEL[provider];
const addedId = newProviderAccountId(provider);
await mutate('/api/accounts/add', { id: addedId, provider, label: nickname }, '계정 추가');
if (!error) {
const added = accounts.find((account) => account.id === addedId);
if (mounted && added && canStartWebLogin()) await startLogin(added);
}
}
const toneLabel = (tone: Tone) => (tone === 'low' ? '부족' : tone === 'out' ? '소진' : tone === 'login' ? '로그인 필요' : '');

async function toggleUsage(id: string) {
if (Object.hasOwn(usageOpen, id) && usageOpen[id]) {
usageOpen = { ...usageOpen, [id]: false };
return;
}
if (busy) return;
busy = true;
error = '';
try {
usageById = { ...usageById, [id]: await postJson<Quota>('/api/accounts/usage', { id }) };
usageOpen = { ...usageOpen, [id]: true };
} catch {
error = '사용량 정보를 불러오지 못했습니다. 호스트 계정 API를 확인해 주세요.';
} finally {
busy = false;
}
}
</script>

<svelte:window onclick={(event) => { if (menuId && !(event.target as HTMLElement).closest('[data-account-menu]')) menuId = ''; }} />

<section id="accounts-h" class="settings-card flex flex-col gap-6 rounded-2xl border border-neutral-200 bg-white p-5 dark:border-neutral-800 dark:bg-neutral-950 sm:p-7" aria-labelledby="accounts-title">
<header class="flex flex-wrap items-start gap-3">
<div class="min-w-0 flex-1">
<h2 id="accounts-title" class="text-[22px] font-semibold tracking-tight">계정</h2>
<p class="mt-1 text-[13.5px] text-neutral-500">모델 제공자 계정을 연결하고 주간 사용량을 확인해요.</p>
<span class="mt-2 inline-flex items-center gap-1.5 text-xs text-neutral-500" title="연결 정보는 이 호스트의 Distill에만 저장돼요. 로그인은 제공자 화면에서 직접 승인해요."><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 5h18v11H3zM8 20h8M12 16v4"/></svg><span><b class="font-semibold text-neutral-700">{host || '이 호스트'}</b>의 Distill에 저장 · 다른 기기와 공유하지 않아요</span></span>
</div>
<div class="flex items-center gap-2 text-xs text-neutral-400"><span role="status">{agoText}</span>
<button type="button" disabled={busy} class="inline-flex size-8 items-center justify-center rounded-lg text-neutral-600 hover:bg-neutral-100 disabled:opacity-40 dark:hover:bg-neutral-800" aria-label="계정과 사용량 새로고침" title="새로고침" onclick={() => void refresh(true)}><svg class={busy ? 'animate-spin' : ''} width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12a9 9 0 11-3-6.7L21 8M21 3v5h-5"/></svg></button></div>
</header>
{#if !secureLoginPage}<p class="text-sm text-amber-700 dark:text-amber-300">브라우저에서 계정을 연결하려면 HTTPS 또는 localhost로 접속하세요.</p>{/if}
{#if error}<p role="alert" class="text-sm text-red-700 dark:text-red-300">{error}</p>{/if}
{#if warning}
<div class={['flex flex-wrap items-center gap-2 rounded-xl border px-3 py-2.5 text-[13px]', warning.tone === 'low' ? 'border-amber-200 bg-amber-50 text-amber-950' : 'border-red-200 bg-red-50 text-red-950']} role={warning.tone === 'low' ? 'status' : 'alert'}>
<span><b>{warning.account.label}</b> {warning.tone === 'login' ? '로그인이 끝났어요. 다시 로그인하기 전까지 라우팅에서 건너뛰어요.' : warning.tone === 'out' ? '사용량을 모두 썼어요. 초기화되기 전에는 라우팅의 다음 계정을 써요.' : `사용량이 ${percentOf(warning.account)}% 남았어요. 그 전에는 라우팅의 다음 계정을 써요.`}</span>
{#if warning.tone === 'login'}<button type="button" disabled={busy || !canStartWebLogin() || isActiveLogin(warning.account.id)} class="ml-auto h-8 rounded-lg bg-neutral-900 px-3 text-xs font-semibold text-white disabled:opacity-40" onclick={() => void startLogin(warning.account)}>다시 로그인</button>{:else}<a href="#routing-h" class="ml-auto h-8 content-center rounded-lg border border-amber-300 bg-white px-3 text-xs font-semibold">라우팅 보기</a>{/if}
</div>
{/if}

<div class="flex flex-col gap-2.5">
<div class="flex items-center gap-2 text-[13px] font-bold text-neutral-600 dark:text-neutral-300">연결된 계정 <small class="font-medium text-neutral-400">{listed.length ? `${listed.length}개` : ''}</small><span class="flex-1"></span>
<button type="button" disabled={busy || loading} aria-expanded={addingProvider !== null} class="h-8 rounded-lg border border-neutral-300 bg-white px-3 text-xs font-semibold hover:bg-neutral-50 disabled:opacity-40 dark:border-neutral-700 dark:bg-transparent" onclick={() => openAccountForm(addingProvider ? null : 'chatgpt')}>＋ 계정 추가</button></div>
{#if addingProvider}
<form class="flex flex-wrap items-end gap-2 rounded-xl bg-neutral-100 p-3 dark:bg-neutral-900" onsubmit={(event) => addAccount(event, addingProvider!)}>
<fieldset class="flex flex-wrap gap-1.5"><legend class="sr-only">제공자</legend>
{#each PROVIDERS as provider (provider)}<label class={['inline-flex h-9 cursor-pointer items-center gap-2 rounded-lg border px-3 text-sm', addingProvider === provider ? 'border-neutral-900 bg-white font-semibold' : 'border-neutral-300']}><input type="radio" name="add-provider" class="sr-only" checked={addingProvider === provider} onchange={() => (addingProvider = provider)} />{PROVIDER_LABEL[provider]}</label>{/each}
</fieldset>
<label class="flex min-w-0 flex-1 basis-48 flex-col gap-1 text-xs font-semibold text-neutral-500"><span>계정 별명</span><input bind:value={label} required maxlength="120" autocomplete="off" placeholder="예: 개인용, 연구실용" class="min-h-9 rounded-lg border border-neutral-300 bg-white px-3 text-sm font-normal text-neutral-900 dark:border-neutral-700 dark:bg-transparent" /></label>
<button type="submit" disabled={busy || !label.trim()} class="h-9 rounded-lg bg-neutral-900 px-3 text-sm font-semibold text-white disabled:opacity-40">{secureLoginPage ? '추가 및 로그인' : '추가'}</button>
<button type="button" disabled={busy} class="h-9 rounded-lg border border-neutral-300 px-3 text-sm" onclick={() => openAccountForm(null)}>취소</button>
</form>
{/if}
{#if loading && !accounts.length}<p role="status" class="text-sm text-neutral-500">계정 목록을 불러오는 중이에요.</p>{/if}
{#if listed.length}
<ul class="rounded-2xl border border-neutral-200 dark:border-neutral-800 [&>li:first-child>div:first-child]:rounded-t-2xl [&>li:last-child>div:first-child]:rounded-b-2xl">
{#each listed as account (account.id)}
{@const tone = toneOf(account)}
{@const percent = percentOf(account)}
{@const open = Object.hasOwn(usageOpen, account.id) && usageOpen[account.id]}
<li class="relative border-b border-neutral-100 last:border-b-0 dark:border-neutral-900">
<div class={['flex flex-wrap items-center gap-3.5 py-3.5 pl-4 pr-3.5', open && 'bg-neutral-50 dark:bg-neutral-900']}>
<button type="button" class="flex min-w-0 flex-1 items-center gap-3.5 text-left" aria-expanded={open} aria-label={`${account.label} 사용량 자세히`} onclick={() => toggleUsage(account.id)}>
<span class="relative flex size-9 shrink-0 items-center justify-center rounded-[10px] text-[15px] font-bold text-white" style:background={AVATAR[account.provider].color} aria-hidden="true">{AVATAR[account.provider].letter}<i class={['absolute -bottom-[3px] -right-[3px] size-3 rounded-full border-2 border-white', tone === 'pending' && 'animate-pulse']} style:background={DOT[tone]}></i></span>
<span class="flex min-w-0 flex-col gap-0.5">
<span class="flex items-center gap-1.5 text-sm font-semibold" title={account.id}><span class="truncate">{editingId === account.id ? '' : account.label}</span>
{#if account.legacy}<span class="inline-flex h-5 shrink-0 items-center rounded-full bg-blue-100 px-2 text-[11px] font-bold text-blue-800">기본</span>{/if}
{#if toneLabel(tone)}<span class={['inline-flex h-5 shrink-0 items-center rounded-full px-2 text-[11px] font-bold', tone === 'low' ? 'bg-amber-100 text-amber-900' : 'bg-red-100 text-red-800']}>{toneLabel(tone)}</span>{/if}</span>
<span class="truncate text-[12.5px] text-neutral-500">{tone === 'pending' ? '제공자 화면에서 승인을 기다리는 중…' : account.connection_error === 'unreadable' ? '저장된 연결 정보를 읽을 수 없어요' : account.connection_error === 'configuration_required' ? '호스트에 계정 설정이 필요해요' : `${account.connected ? (account.email ?? PROVIDER_LABEL[account.provider]) : '로그인이 필요해요'}`}</span>
</span>
</button>
{#if tone !== 'pending'}
<span class="flex w-52 shrink-0 flex-col gap-1.5 max-sm:order-3 max-sm:w-full max-sm:pl-[50px]">
{#if !account.connected}<span class="text-xs text-red-700">로그인이 끝났어요</span>
{:else if percent === null}<span class="text-xs text-neutral-400">사용량 정보 없음</span>
{:else}<span class="flex items-baseline justify-between text-xs text-neutral-500"><span>주간 남음 <b class="text-[13px] tabular-nums text-neutral-900 dark:text-neutral-100">{percent}%</b></span></span>
<span class="h-1.5 overflow-hidden rounded-full bg-neutral-100 dark:bg-neutral-800"><i class="block h-full rounded-full transition-[width] duration-500" style:width={`${Math.max(percent, 2)}%`} style:background={DOT[tone]}></i></span>{/if}
</span>
{/if}
<span class="flex shrink-0 items-center gap-1" data-account-menu>
{#if tone === 'login'}<button type="button" disabled={busy || !canStartWebLogin() || isActiveLogin(account.id)} class="h-8 rounded-lg bg-neutral-900 px-3 text-xs font-semibold text-white disabled:opacity-40" onclick={() => void startLogin(account)}>{account.connected ? '다시 로그인' : '로그인'}</button>
{:else if tone === 'pending'}<button type="button" disabled={loginJobs[account.id]?.canceling} class="h-8 rounded-lg border border-neutral-300 px-3 text-xs font-semibold disabled:opacity-40" onclick={() => void cancelLogin(account.id)}>{loginJobs[account.id]?.canceling ? '취소 중…' : '취소'}</button>{/if}
<button type="button" class="inline-flex size-8 items-center justify-center rounded-lg text-neutral-600 hover:bg-neutral-100 dark:hover:bg-neutral-800" aria-label={`${account.label} 메뉴`} aria-haspopup="menu" aria-expanded={menuId === account.id} onclick={() => (menuId = menuId === account.id ? '' : account.id)}><svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><circle cx="5" cy="12" r="1.8"/><circle cx="12" cy="12" r="1.8"/><circle cx="19" cy="12" r="1.8"/></svg></button>
{#if menuId === account.id}
<div role="menu" class="absolute right-3.5 top-12 z-30 flex w-48 flex-col gap-0.5 rounded-xl border border-neutral-200 bg-white p-1.5 shadow-lg dark:border-neutral-700 dark:bg-neutral-900">
<button type="button" role="menuitem" class="h-9 rounded-lg px-2.5 text-left text-[13px] hover:bg-neutral-100 dark:hover:bg-neutral-800" onclick={() => { menuId = ''; beginRename(account); }}>이름 변경</button>
<button type="button" role="menuitem" class="h-9 rounded-lg px-2.5 text-left text-[13px] hover:bg-neutral-100 disabled:opacity-40 dark:hover:bg-neutral-800" disabled={busy || !canStartWebLogin() || isActiveLogin(account.id)} onclick={() => { menuId = ''; void startLogin(account); }}>다시 로그인</button>
<button type="button" role="menuitem" class="h-9 rounded-lg px-2.5 text-left text-[13px] hover:bg-neutral-100 dark:hover:bg-neutral-800" onclick={() => { menuId = ''; void logout(account); }}>로그아웃</button>
<div class="mx-1.5 my-1 h-px bg-neutral-100 dark:bg-neutral-800"></div>
<button type="button" role="menuitem" disabled={busy || account.legacy} title={account.legacy ? '기본 계정은 제거할 수 없어요.' : undefined} class="h-9 rounded-lg px-2.5 text-left text-[13px] text-red-700 hover:bg-red-50 disabled:opacity-40" onclick={() => { menuId = ''; void remove(account); }}>제거</button>
</div>
{/if}
</span>
</div>
{#if editingId === account.id}
<form class="flex flex-wrap gap-2 px-4 pb-3" onsubmit={(event) => saveRename(event, account.id)}>
<label class="sr-only" for="rename-{account.id}">표시 이름</label>
<!-- svelte-ignore a11y_autofocus -->
<input id="rename-{account.id}" autofocus bind:value={renameLabel} required maxlength="120" class="min-h-9 min-w-0 flex-1 rounded-lg border border-neutral-300 bg-transparent px-3 text-sm dark:border-neutral-700" onkeydown={(event) => { if (event.key === 'Escape') editingId = ''; }} />
<button type="submit" disabled={busy} class="h-9 rounded-lg bg-neutral-900 px-3 text-xs font-semibold text-white disabled:opacity-40">저장</button>
<button type="button" disabled={busy} class="h-9 rounded-lg border border-neutral-300 px-3 text-xs disabled:opacity-40" onclick={() => (editingId = '')}>취소</button>
</form>
{/if}
{#if loginJobs[account.id]}
{@const job = loginJobs[account.id]!}
<div class="mx-4 mb-3 flex flex-col gap-2 rounded-xl bg-neutral-100 p-3 dark:bg-neutral-900">
<p role="status" class="text-sm">{loginStatusText(job.status)} {job.message ?? ''}</p>
{#if isActiveLogin(account.id)}
{@const authorizationHref = safeAuthorizationHref(job.authorizationUrl)}
{#if authorizationHref}
{@const callbackAddress = loginCallbackAddress(authorizationHref)}
<a href={authorizationHref} target="_blank" rel="noopener noreferrer" class="min-h-9 self-start content-center rounded-lg border border-neutral-300 bg-white px-3 text-sm font-semibold underline">제공자 로그인 열기 ↗</a>
{#if callbackAddress}<p class="break-all text-xs text-neutral-600 dark:text-neutral-400">콜백 주소: <code>{callbackAddress}</code></p>{/if}
<form class="flex flex-wrap items-end gap-2" onsubmit={(event) => submitCallback(event, account.id)}>
<label class="flex min-w-0 flex-1 flex-col gap-1 text-sm"><span>{localBrowser ? '인증 후 자동으로 연결되지 않으면 인증 탭의 localhost 주소를 붙여넣으세요.' : '인증 후 localhost 페이지가 열리지 않으면, 인증 탭 주소창의 전체 주소를 복사해 여기에 붙여넣으세요.'}</span>
<input name="callbackUrl" type="password" required maxlength="8192" autocomplete="off" spellcheck={false} placeholder="http://localhost:…" class="min-h-9 rounded-lg border border-neutral-300 bg-white px-3 dark:border-neutral-700 dark:bg-transparent" /></label>
<button type="submit" disabled={submittingCallback || job.canceling} class="h-9 rounded-lg border border-neutral-300 bg-white px-3 text-sm font-semibold disabled:opacity-40">인증 완료</button>
</form>
{:else if job.status === 'pending'}<p class="text-sm text-neutral-600 dark:text-neutral-400">안전한 HTTPS 인증 링크를 기다리는 중이에요.</p>{/if}
{/if}
</div>
{/if}
{#if open && Object.hasOwn(usageById, account.id)}
{@const usage = usageById[account.id]}
<dl class="mx-4 mb-3.5 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 rounded-xl bg-neutral-50 p-3 text-[12.5px] dark:bg-neutral-900">
<dt class="text-neutral-500">상태</dt><dd>{usage.status === 'available' ? '사용량을 확인했어요' : usage.status === 'unsupported' ? '이 제공자는 사용량을 조회할 수 없어요' : '지금은 사용량을 가져오지 못했어요'}</dd>
<dt class="text-neutral-500">남은 사용량</dt><dd>{usage.remaining_percent == null ? '—' : `${Math.round(usage.remaining_percent)}%`}</dd>
<dt class="text-neutral-500">확인한 시각</dt><dd>{new Date(usage.fetched_at ?? usage.checked_at).toLocaleString('ko-KR', { dateStyle: 'medium', timeStyle: 'short' })}</dd>
</dl>
{/if}
</li>
{/each}
</ul>
{:else if !loading && !error}<p class="text-sm text-neutral-500">연결된 계정이 없어요. 아래에서 연결해 보세요.</p>{/if}
</div>

{#if unconnectedProviders.length}
<div class="flex flex-col gap-2.5">
<div class="text-[13px] font-bold text-neutral-600 dark:text-neutral-300">연결할 수 있어요</div>
<div class="grid grid-cols-[repeat(auto-fill,minmax(230px,1fr))] gap-2.5">
{#each unconnectedProviders as provider (provider)}
<div class="flex items-center gap-3 rounded-xl border border-dashed border-neutral-300 bg-white py-3 pl-3.5 pr-3 hover:border-solid hover:bg-neutral-50 dark:border-neutral-700 dark:bg-transparent">
<span class="flex size-8 shrink-0 items-center justify-center rounded-[10px] text-[13px] font-bold text-white opacity-85" style:background={AVATAR[provider].color} aria-hidden="true">{AVATAR[provider].letter}</span>
<span class="min-w-0"><b class="block text-[13.5px]">{PROVIDER_LABEL[provider]}</b><small class="block text-xs text-neutral-500">{AVATAR[provider].how}</small></span>
<button type="button" disabled={busy} class="ml-auto h-8 rounded-lg border border-neutral-300 bg-white px-3 text-xs font-semibold hover:bg-neutral-50 disabled:opacity-40 dark:border-neutral-700 dark:bg-transparent" aria-label={`${PROVIDER_LABEL[provider]} 연결`} onclick={() => void quickAdd(provider)}>연결</button>
</div>
{/each}
</div>
</div>
{/if}
<p class="flex items-start gap-2 text-xs leading-relaxed text-neutral-500"><svg class="mt-0.5 shrink-0" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" aria-hidden="true"><path d="M12 21a9 9 0 100-18 9 9 0 000 18zM12 11v5M12 8h.01"/></svg><span>사용량이 부족하거나 로그인이 끝난 계정은 <a href="#routing-h" class="font-semibold text-blue-700 underline">모델 라우팅</a>에서 다음 순서의 계정으로 자동으로 넘어가요. 같은 공급자에 계정을 여러 개 연결할 수 있어요.</span></p>
</section>
<AccountRouting {accounts} />
