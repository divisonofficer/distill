<script lang="ts">
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { evidenceHref, projectsApi, rememberProject, type Evidence, type Project } from '$lib/projects';

	const id = $derived(page.params.id ?? '');
	let project = $state.raw<Project | null>(null), loading = $state(true), error = $state(''), renaming = $state(false), nameDraft = $state('');
	let notes = $state<Record<string, string>>({}), saving = $state<string | null>(null);
	const origin = { reader: '리더', chat: '채팅', library: '서재' } as const;
	const when = (ms: number) => new Date(ms).toLocaleString('ko-KR', { dateStyle: 'medium', timeStyle: 'short' });
	const fail = (cause: unknown, fallback: string) => { error = cause instanceof Error ? cause.message : fallback; };

	async function load() {
		try {
			project = await projectsApi.get(id); error = '';
			notes = Object.fromEntries(project.evidence.map((e) => [e.id, e.note ?? '']));
			rememberProject(id);
		} catch (cause) { fail(cause, '프로젝트를 불러오지 못했어요.'); }
		finally { loading = false; }
	}
	async function rename(event: SubmitEvent) {
		event.preventDefault();
		if (!project || !nameDraft.trim()) return;
		try { project = await projectsApi.rename(project.id, nameDraft); renaming = false; } catch (cause) { fail(cause, '이름을 바꾸지 못했어요.'); }
	}
	async function removeProject() {
		if (!project || !confirm(`"${project.name}" 프로젝트와 근거 ${project.evidence.length}개를 지울까요? 논문과 서재는 그대로예요.`)) return;
		try { await projectsApi.remove(project.id); location.assign('/projects'); } catch (cause) { fail(cause, '프로젝트를 지우지 못했어요.'); }
	}
	async function saveNote(evidence: Evidence) {
		const next = (notes[evidence.id] ?? '').trim();
		if (!project || next === (evidence.note ?? '')) return;
		saving = evidence.id;
		try {
			const saved = await projectsApi.setNote(project.id, evidence.id, next || null);
			project = { ...project, evidence: project.evidence.map((e) => (e.id === saved.id ? saved : e)) };
		} catch (cause) { fail(cause, '메모를 저장하지 못했어요.'); }
		finally { saving = null; }
	}
	async function removeEvidence(evidence: Evidence) {
		if (!project) return;
		try { await projectsApi.removeEvidence(project.id, evidence.id); project = { ...project, evidence: project.evidence.filter((e) => e.id !== evidence.id) }; }
		catch (cause) { fail(cause, '근거를 지우지 못했어요.'); }
	}
	onMount(load);
</script>

<svelte:head><title>{project?.name ?? '연구 프로젝트'} · Postudio</title></svelte:head>
<div class="mx-auto flex w-full max-w-3xl flex-col gap-4 overflow-y-auto p-5">
	<a href="/projects" class="text-sm text-neutral-600 underline dark:text-neutral-300">← 연구 프로젝트</a>
	{#if error}<p role="alert" class="text-sm text-red-700">{error}</p>{/if}
	{#if loading}<p role="status" class="text-sm text-neutral-500">불러오는 중…</p>
	{:else if project}
		<header class="flex flex-wrap items-center gap-2">
			{#if renaming}
				<form onsubmit={rename} class="flex min-w-0 flex-1 gap-2"><input type="text" bind:value={nameDraft} maxlength="120" aria-label="프로젝트 이름" class="h-10 min-w-0 flex-1 rounded-lg border border-neutral-300 px-3 dark:border-neutral-700 dark:bg-neutral-900" /><button type="submit" class="h-10 rounded-lg border px-3 text-sm font-semibold">저장</button><button type="button" class="h-10 rounded-lg px-3 text-sm" onclick={() => (renaming = false)}>취소</button></form>
			{:else}
				<h1 class="min-w-0 flex-1 truncate text-xl font-bold">{project.name}</h1>
				<button type="button" class="h-9 rounded-lg border px-3 text-sm" onclick={() => { nameDraft = project!.name; renaming = true; }}>이름 바꾸기</button>
				<button type="button" class="h-9 rounded-lg border px-3 text-sm text-red-700" onclick={removeProject}>프로젝트 지우기</button>
			{/if}
		</header>
		<p class="text-sm text-neutral-600 dark:text-neutral-300">근거 {project.evidence.length}개 · 만든 날 {when(project.createdAtUnixMs)}</p>
		{#if !project.evidence.length}
			<p class="rounded-lg border border-dashed border-neutral-300 p-6 text-center text-sm text-neutral-500 dark:border-neutral-700">아직 근거가 없어요. 논문 리더에서 문장을 선택하고 <b>프로젝트에 근거로</b>를 눌러 보세요.</p>
		{:else}
			<ol class="flex flex-col gap-3">
				{#each [...project.evidence].reverse() as evidence (evidence.id)}
					{@const href = evidenceHref(project.id, evidence)}
					<li class="flex flex-col gap-2 rounded-xl border border-neutral-200 p-4 dark:border-neutral-800">
						<div class="flex flex-wrap items-baseline gap-x-2 text-sm"><strong class="min-w-0 flex-1">{evidence.paper.title}</strong>{#if evidence.page}<span class="rounded-full bg-neutral-100 px-2 text-xs font-semibold dark:bg-neutral-800">p.{evidence.page}</span>{/if}</div>
						{#if evidence.quote}<blockquote class="border-l-2 border-amber-400 pl-3 text-sm italic text-neutral-700 dark:text-neutral-200">“{evidence.quote}”</blockquote>{/if}
						<textarea rows="2" bind:value={notes[evidence.id]} onblur={() => saveNote(evidence)} placeholder="이 근거에 붙일 메모" aria-label="근거 메모" class="rounded-lg border border-neutral-200 p-2 text-sm dark:border-neutral-700 dark:bg-neutral-900"></textarea>
						<div class="flex flex-wrap items-center gap-3 text-xs text-neutral-500">
							<span>{origin[evidence.origin]}에서 · {when(evidence.addedAtUnixMs)}{#if saving === evidence.id} · 저장 중…{/if}</span>
							{#if href}<a class="font-semibold text-blue-700 underline" {href}>논문 열기</a>{/if}
							<button type="button" class="ml-auto text-red-700" onclick={() => removeEvidence(evidence)}>근거 지우기</button>
						</div>
					</li>
				{/each}
			</ol>
		{/if}
	{/if}
</div>
