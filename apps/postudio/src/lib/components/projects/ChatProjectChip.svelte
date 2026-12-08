<script lang="ts">
	import { onMount } from 'svelte';
	import Icon from '$lib/components/Icon.svelte';
	import { currentProjectId, projectsApi, projectsRevision, showProjectToast, type ProjectSummary } from '$lib/projects';

	// Shows which research project this chat is about: the one it is bound to, or else the most recently
	// used one (what the model assumes). Choosing another binds the chat to it.
	let { chatId }: { chatId: string } = $props();
	let link = $state<{ projectId: string | null; ticketId: string | null; noteId: string | null; purpose?: string | null } | null>(null), projects = $state.raw<ProjectSummary[]>([]), open = $state(false), busy = $state(false);

	async function load() {
		try {
			const [l, list] = await Promise.all([
				fetch(`/api/chats/${encodeURIComponent(chatId)}/project`, { cache: 'no-store' }).then((r) => (r.ok ? r.json() : null)),
				projectsApi.list()
			]);
			link = l; projects = list.filter((p) => p.status === 'active');
		} catch { link = null; }
	}
	let shownChat = '';
	$effect(() => { if (chatId !== shownChat) { shownChat = chatId; open = false; void load(); } });
	onMount(() => projectsRevision.subscribe(() => void load()));

	const byId = (id: string | null) => projects.find((p) => p.id === id);
	const bound = $derived(byId(link?.projectId ?? null));
	const recent = $derived(byId($currentProjectId) ?? [...projects].sort((a, b) => Math.max(b.lastUsedAtUnixMs, b.updatedAtUnixMs) - Math.max(a.lastUsedAtUnixMs, a.updatedAtUnixMs))[0]);
	const shown = $derived(bound ?? recent);

	async function bind(projectId: string | null) {
		busy = true;
		try {
			const response = await fetch(`/api/chats/${encodeURIComponent(chatId)}/project`, projectId
				? { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ projectId }) }
				: { method: 'DELETE', headers: { 'Content-Type': 'application/json' } });
			if (!response.ok) throw new Error('프로젝트를 바꾸지 못했어요.');
			if (projectId) currentProjectId.set(projectId);
			open = false; await load();
		} catch (cause) { showProjectToast(cause instanceof Error ? cause.message : '프로젝트를 바꾸지 못했어요.'); }
		finally { busy = false; }
	}
</script>

<svelte:window onclick={(event) => { if (open && !(event.target as HTMLElement).closest('[data-chat-project]')) open = false; }} />
{#if shown}
	<div class="relative inline-flex" data-chat-project>
		<button type="button" aria-haspopup="menu" aria-expanded={open}
			class={['inline-flex h-[26px] max-w-full items-center gap-1.5 rounded-full border px-2.5 text-xs', bound ? 'border-[#d7e2fa] bg-[#f3f6fe] text-[#1f48a3]' : 'border-neutral-200 text-neutral-600 dark:border-neutral-700 dark:text-neutral-300']}
			title={bound ? '이 채팅은 이 연구 프로젝트에 묶여 있어요. 모델이 이 프로젝트의 티켓·노트·메모리를 기본으로 봐요.' : '묶인 프로젝트가 없어서 가장 최근에 쓴 프로젝트를 기본으로 봐요. 눌러서 정할 수 있어요.'}
			onclick={() => (open = !open)}>
			<Icon name="folder" class="size-3 shrink-0" /><span class="truncate font-semibold">{shown.name}</span>
			{#if bound && link?.ticketId}<span class="shrink-0 font-mono text-[11px]">· {link.ticketId}</span>{/if}
			{#if bound && link?.noteId}<span class="shrink-0 font-mono text-[11px]">· {link.noteId}</span>{/if}
			{#if bound && link?.purpose === 'memory'}<span class="shrink-0">· 📌 메모리 관리</span>{/if}
			{#if !bound}<span class="shrink-0 text-neutral-400">· 자동</span>{/if}
		</button>
		{#if open}
			<div role="menu" class="absolute bottom-8 left-0 z-30 flex max-h-72 w-64 flex-col gap-0.5 overflow-auto rounded-xl border border-neutral-200 bg-white p-1.5 shadow-lg dark:border-neutral-700 dark:bg-neutral-900">
				<p class="px-2 pb-1 pt-1 text-[11px] font-bold text-neutral-400">이 채팅의 연구 프로젝트</p>
				{#each projects as p (p.id)}
					<button type="button" role="menuitemradio" aria-checked={bound?.id === p.id} disabled={busy} class={['flex h-9 items-center gap-2 rounded-lg px-2 text-left text-[13px] hover:bg-neutral-100 disabled:opacity-50 dark:hover:bg-neutral-800', bound?.id === p.id && 'font-semibold']} onclick={() => bind(p.id)}>
						<span class="w-3 shrink-0 text-blue-700">{bound?.id === p.id ? '✓' : ''}</span><span class="truncate">{p.name}</span></button>
				{/each}
				{#if bound}<button type="button" role="menuitem" disabled={busy} class="h-9 rounded-lg px-2 text-left text-[13px] text-neutral-600 hover:bg-neutral-100 dark:hover:bg-neutral-800" onclick={() => bind(null)}>묶지 않기 (최근 프로젝트 자동)</button>{/if}
				<a href={`/projects/${shown.id}`} class="flex h-9 items-center rounded-lg px-2 text-[13px] text-blue-700 hover:bg-neutral-100 dark:hover:bg-neutral-800">프로젝트 열기 →</a>
			</div>
		{/if}
	</div>
{/if}
