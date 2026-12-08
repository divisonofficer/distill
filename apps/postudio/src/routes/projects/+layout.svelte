<script lang="ts">
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { projectsApi, projectsRevision, type ProjectSummary } from '$lib/projects';

	let { children } = $props();
	let projects = $state.raw<ProjectSummary[]>([]), error = $state(''), creating = $state(false), name = $state(''), question = $state(''), busy = $state(false);
	const openId = $derived(page.params.id ?? null);
	const active = $derived(projects.filter((p) => p.status === 'active'));
	const archived = $derived(projects.filter((p) => p.status === 'archived'));

	async function load() {
		try { projects = await projectsApi.list(); error = ''; }
		catch (cause) { error = cause instanceof Error ? cause.message : '프로젝트를 불러오지 못했어요.'; }
	}
	async function create(event: SubmitEvent) {
		event.preventDefault();
		if (busy || !name.trim()) return;
		busy = true;
		try {
			const project = await projectsApi.create(name);
			if (question.trim()) await projectsApi.patch(project.id, { question });
			name = ''; question = ''; creating = false;
			projectsRevision.update((n) => n + 1);
			location.assign(`/projects/${project.id}`);
		} catch (cause) { error = cause instanceof Error ? cause.message : '프로젝트를 만들지 못했어요.'; }
		finally { busy = false; }
	}
	onMount(load);
	$effect(() => { void $projectsRevision; void load(); });
</script>

<svelte:head><title>연구 프로젝트 · Postudio</title></svelte:head>
<div class="flex min-h-0 min-w-0 flex-1">
	<aside aria-label="프로젝트 목록" class={['w-full shrink-0 flex-col overflow-y-auto border-r border-neutral-200 bg-neutral-50 md:flex md:w-60 dark:border-neutral-800 dark:bg-neutral-900', openId ? 'hidden' : 'flex']}>
		<div class="flex h-13 items-center gap-1 px-4 pr-2"><h1 class="flex-1 text-[15px] font-bold">연구 프로젝트</h1><button type="button" class="size-8 rounded-lg text-lg hover:bg-neutral-200/70 dark:hover:bg-neutral-800" aria-label="새 프로젝트" aria-expanded={creating} onclick={() => (creating = !creating)}>＋</button></div>
		{#if creating}
			<form onsubmit={create} class="mx-3 mb-2 flex flex-col gap-2 rounded-xl border border-neutral-200 bg-white p-3 dark:border-neutral-700 dark:bg-neutral-950">
				<input type="text" bind:value={name} maxlength="120" placeholder="프로젝트 이름" aria-label="프로젝트 이름" class="h-9 rounded-lg border border-neutral-300 px-2 text-sm dark:border-neutral-700 dark:bg-neutral-900" />
				<input type="text" bind:value={question} maxlength="500" placeholder="연구 질문 한 줄 (선택)" aria-label="연구 질문" class="h-9 rounded-lg border border-neutral-300 px-2 text-sm dark:border-neutral-700 dark:bg-neutral-900" />
				<button type="submit" disabled={busy || !name.trim()} class="h-9 rounded-lg bg-neutral-900 text-sm font-semibold text-white disabled:opacity-40 dark:bg-neutral-100 dark:text-neutral-900">만들기</button>
			</form>
		{/if}
		{#if error}<p role="alert" class="px-4 text-sm text-red-700">{error}</p>{/if}
		{#snippet group(title: string, list: ProjectSummary[])}
			{#if list.length}
				<p class="px-4 pt-3 pb-1 text-[11.5px] font-bold text-neutral-500">{title}</p>
				{#each list as project (project.id)}
					<a href={`/projects/${project.id}`} aria-current={openId === project.id ? 'page' : undefined} class={['mx-2 flex flex-col gap-0.5 rounded-xl px-3 py-2 hover:bg-neutral-200/60 dark:hover:bg-neutral-800', openId === project.id && 'bg-white shadow-[0_0_0_1px_#e6e6e8] dark:bg-neutral-800', project.status === 'archived' && 'opacity-60']}>
						<b class="truncate text-[13.5px] font-semibold">{project.name}</b>
						<small class="text-[11.5px] text-neutral-500">근거 {project.evidenceCount}{project.claimCount ? ` · 주장 ${project.claimCount}` : ''}</small>
					</a>
				{/each}
			{/if}
		{/snippet}
		{@render group('진행 중', active)}
		{@render group('보관됨', archived)}
		{#if !projects.length && !error}<p class="px-4 py-3 text-sm text-neutral-500">아직 프로젝트가 없어요. ＋를 눌러 만들어 보세요.</p>{/if}
	</aside>
	<main class={['min-w-0 flex-1 flex-col overflow-hidden md:flex', openId ? 'flex' : 'hidden']}>{@render children()}</main>
</div>
