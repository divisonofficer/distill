<script lang="ts">
	import { onMount } from 'svelte';
	import { projectsApi, type ProjectSummary } from '$lib/projects';

	let projects = $state.raw<ProjectSummary[]>([]), loading = $state(true), error = $state(''), name = $state(''), creating = $state(false);
	const when = (ms: number) => new Date(ms).toLocaleString('ko-KR', { dateStyle: 'medium', timeStyle: 'short' });
	async function load() {
		try { projects = await projectsApi.list(); error = ''; }
		catch (cause) { error = cause instanceof Error ? cause.message : '프로젝트를 불러오지 못했어요.'; }
		finally { loading = false; }
	}
	async function create(event: SubmitEvent) {
		event.preventDefault();
		if (creating || !name.trim()) return;
		creating = true;
		try { const project = await projectsApi.create(name); name = ''; location.assign(`/projects/${project.id}`); }
		catch (cause) { error = cause instanceof Error ? cause.message : '프로젝트를 만들지 못했어요.'; creating = false; }
	}
	onMount(load);
</script>

<svelte:head><title>연구 프로젝트 · Postudio</title></svelte:head>
<div class="mx-auto flex w-full max-w-3xl flex-col gap-5 overflow-y-auto p-5">
	<header>
		<h1 class="text-xl font-bold">연구 프로젝트</h1>
		<p class="mt-1 text-sm text-neutral-600 dark:text-neutral-300">읽다가 근거로 삼을 문장을 프로젝트에 모아 두세요. 논문 리더에서 문장을 선택하면 <b>프로젝트에 근거로</b> 버튼이 나와요. 프로젝트는 이 기기에만 저장돼요.</p>
	</header>
	<form onsubmit={create} class="flex gap-2">
		<input type="text" bind:value={name} maxlength="120" placeholder="새 프로젝트 이름 (예: 촉각 기반 물성 추정)" aria-label="새 프로젝트 이름" class="h-10 min-w-0 flex-1 rounded-lg border border-neutral-300 px-3 dark:border-neutral-700 dark:bg-neutral-900" />
		<button type="submit" disabled={creating || !name.trim()} class="h-10 rounded-lg bg-neutral-900 px-4 text-sm font-semibold text-white disabled:opacity-40 dark:bg-neutral-100 dark:text-neutral-900">만들기</button>
	</form>
	{#if error}<p role="alert" class="text-sm text-red-700">{error}</p>{/if}
	{#if loading}<p role="status" class="text-sm text-neutral-500">불러오는 중…</p>
	{:else if !projects.length}<p class="rounded-lg border border-dashed border-neutral-300 p-6 text-center text-sm text-neutral-500 dark:border-neutral-700">아직 프로젝트가 없어요. 위에서 하나 만들어 보세요.</p>
	{:else}
		<ul class="flex flex-col gap-2">
			{#each projects as project (project.id)}
				<li><a href={`/projects/${project.id}`} class="flex items-center gap-3 rounded-xl border border-neutral-200 p-4 hover:bg-neutral-50 dark:border-neutral-800 dark:hover:bg-neutral-900">
					<span class="min-w-0 flex-1 truncate font-semibold">{project.name}</span>
					<span class="shrink-0 text-xs text-neutral-500">근거 {project.evidenceCount}개 · {when(project.updatedAtUnixMs)}</span>
				</a></li>
			{/each}
		</ul>
	{/if}
</div>
