<script lang="ts">
	import { currentProjectId, projectsApi, rememberProject, type EvidenceInput, type ProjectSummary } from '$lib/projects';

	// A button that keeps the owner's pick as evidence in a research project. `build` runs on the first
	// press, so a text selection is captured before the popover takes focus and clears it.
	let { build, label = '프로젝트에 근거로', up = false }: { build: () => EvidenceInput | null; label?: string; up?: boolean } = $props();
	let open = $state(false), busy = $state(false), error = $state(''), done = $state<{ id: string; name: string; created: boolean } | null>(null);
	let pending = $state.raw<EvidenceInput | null>(null), projects = $state.raw<ProjectSummary[]>([]), loaded = $state(false), newName = $state('');

	async function show() {
		if (open) { open = false; return; }
		const input = build();
		if (!input) return;
		pending = input; open = true; error = ''; done = null; loaded = false;
		try { projects = await projectsApi.list(); } catch (cause) { error = cause instanceof Error ? cause.message : '프로젝트 목록을 불러오지 못했어요.'; }
		finally { loaded = true; }
	}
	async function addTo(id: string, name: string) {
		if (!pending || busy) return;
		busy = true; error = '';
		try {
			const { created } = await projectsApi.addEvidence(id, pending);
			rememberProject(id); done = { id, name, created };
		} catch (cause) { error = cause instanceof Error ? cause.message : '추가하지 못했어요.'; }
		finally { busy = false; }
	}
	async function createAndAdd(event: SubmitEvent) {
		event.preventDefault();
		if (busy || !newName.trim()) return;
		busy = true; error = '';
		try {
			const project = await projectsApi.create(newName);
			busy = false; newName = '';
			await addTo(project.id, project.name);
		} catch (cause) { error = cause instanceof Error ? cause.message : '프로젝트를 만들지 못했어요.'; busy = false; }
	}
	const sorted = $derived([...projects].sort((a, b) => (a.id === $currentProjectId ? -1 : b.id === $currentProjectId ? 1 : 0)));
</script>

<span class="add-project">
	<button type="button" class="trigger" aria-haspopup="dialog" aria-expanded={open} onmousedown={(event) => event.preventDefault()} onclick={show}>{label}</button>
	{#if open}
		<div class={['pop', up && 'up']} role="dialog" aria-label="프로젝트 선택" tabindex="-1" onkeydown={(event) => { if (event.key === 'Escape') { event.stopPropagation(); open = false; } }}>
			{#if done}
				<p class="ok" role="status">{done.created ? '추가했어요' : '이미 들어 있어요'} · <a href={`/projects/${done.id}`}>{done.name}</a></p>
				<button type="button" class="plain" onclick={() => (open = false)}>닫기</button>
			{:else}
				{#if pending?.quote}<p class="what">p.{pending.page ?? '?'} · “{pending.quote.slice(0, 60)}{pending.quote.length > 60 ? '…' : ''}”</p>{:else}<p class="what">{pending?.paper.title}</p>{/if}
				{#if !loaded}<p class="muted">프로젝트를 불러오는 중…</p>
				{:else if sorted.length}
					<ul>{#each sorted as project (project.id)}<li><button type="button" disabled={busy} onclick={() => addTo(project.id, project.name)}><span class="name">{project.name}</span><small>{project.evidenceCount}개</small>{#if project.id === $currentProjectId}<em>현재</em>{/if}</button></li>{/each}</ul>
				{/if}
				<form onsubmit={createAndAdd}>
					<input type="text" bind:value={newName} placeholder="새 프로젝트 이름" aria-label="새 프로젝트 이름" maxlength="120" />
					<button type="submit" disabled={busy || !newName.trim()}>만들고 추가</button>
				</form>
				{#if error}<p class="err" role="alert">{error}</p>{/if}
			{/if}
		</div>
	{/if}
</span>

<style>
	.add-project { position:relative; display:inline-flex; }
	.trigger { background:#2b59c3; color:#fff; border:0; border-radius:6px; padding:3px 9px; font:inherit; font-size:12px; cursor:pointer; }
	.pop { position:absolute; left:0; top:calc(100% + 6px); z-index:60; width:280px; max-width:calc(100vw - 24px); padding:10px; border-radius:12px; background:#fff; color:#1a1a1c; border:1px solid #e0e0e3; box-shadow:0 10px 30px rgba(20,20,30,.18); font-size:12.5px; text-align:left; display:flex; flex-direction:column; gap:8px; }
	.pop.up { top:auto; bottom:calc(100% + 6px); }
	.what { margin:0; color:#55555a; overflow-wrap:anywhere; }
	.muted { margin:0; color:#8a8a90; }
	ul { list-style:none; margin:0; padding:0; max-height:180px; overflow:auto; display:flex; flex-direction:column; gap:2px; }
	li button { width:100%; display:flex; align-items:center; gap:8px; padding:6px 8px; border:0; border-radius:8px; background:transparent; color:inherit; font:inherit; cursor:pointer; text-align:left; }
	li button:hover:not(:disabled) { background:#f1f1f3; }
	.name { flex:1; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-weight:600; }
	small { color:#8a8a90; } em { font-style:normal; font-size:11px; color:#1f48a3; background:#e8eefc; border-radius:8px; padding:1px 6px; }
	form { display:flex; gap:6px; } input { flex:1; min-width:0; height:30px; padding:0 8px; border:1px solid #dcdce0; border-radius:8px; font:inherit; }
	form button, .plain { height:30px; padding:0 10px; border:1px solid #dcdce0; border-radius:8px; background:#fff; color:inherit; font:inherit; font-weight:600; cursor:pointer; }
	form button:disabled { opacity:.45; }
	.ok { margin:0; font-weight:600; color:#17693f; } .ok a { color:#1f48a3; } .err { margin:0; color:#b3261e; }
</style>
