<script lang="ts">
	import { currentProjectId, projectsApi, projectsRevision, rememberProject, showProjectToast, type Claim, type EvidenceInput, type ProjectSummary } from '$lib/projects';

	// A button that keeps the owner's pick as evidence in a research project. `build` runs on the first
	// press, so a text selection is captured before the popover takes focus and clears it.
	// Enter adds to the highlighted (last used) project at once.
	let { build, label = '프로젝트에 근거로' }: { build: () => EvidenceInput | null; label?: string } = $props();
	let open = $state(false), busy = $state(false), error = $state(''), loaded = $state(false);
	let pending = $state.raw<EvidenceInput | null>(null), projects = $state.raw<ProjectSummary[]>([]);
	// The reader clips and contains its descendants (overflow + container query), so the popover is drawn
	// from <body> and placed against the viewport.
	function portal(node: HTMLElement) {
		document.body.appendChild(node);
		return { destroy() { node.remove(); } };
	}
	let trigger = $state<HTMLButtonElement | null>(null), popStyle = $state('');
	const WIDTH = 300;
	function place() {
		if (!trigger) return;
		const rect = trigger.getBoundingClientRect();
		const left = Math.max(8, Math.min(rect.left, window.innerWidth - WIDTH - 8));
		const below = window.innerHeight - rect.bottom;
		// Open downward unless there is clearly more room above.
		popStyle = below >= 330 || below >= rect.top
			? `left:${left}px;top:${rect.bottom + 6}px;max-height:${Math.max(200, below - 14)}px`
			: `left:${left}px;bottom:${window.innerHeight - rect.top + 6}px;max-height:${Math.max(200, rect.top - 14)}px`;
	}
	$effect(() => {
		if (!open) return;
		place();
		const close = (event: MouseEvent) => { if (event.target instanceof Node && !trigger?.contains(event.target) && !document.querySelector('.add-project-pop')?.contains(event.target)) open = false; };
		window.addEventListener('resize', place); window.addEventListener('scroll', place, true); document.addEventListener('mousedown', close);
		return () => { window.removeEventListener('resize', place); window.removeEventListener('scroll', place, true); document.removeEventListener('mousedown', close); };
	});
	let selected = $state<string>('new'), claims = $state.raw<Claim[]>([]), claimId = $state(''), memo = $state(''), newName = $state('');

	const recent = $derived(projects.filter((p) => p.status === 'active').slice(0, 3));

	async function show() {
		if (open) { open = false; return; }
		const input = build();
		if (!input) return;
		pending = input; open = true; error = ''; loaded = false; memo = ''; claimId = ''; newName = '';
		try {
			projects = await projectsApi.list();
			const active = projects.filter((p) => p.status === 'active');
			const last = active.find((p) => p.id === $currentProjectId) ?? active[0];
			await choose(last?.id ?? 'new');
		} catch (cause) { error = cause instanceof Error ? cause.message : '프로젝트 목록을 불러오지 못했어요.'; }
		finally { loaded = true; }
	}
	async function choose(id: string) {
		selected = id; claimId = ''; claims = [];
		if (id !== 'new') { try { claims = (await projectsApi.get(id)).claims; } catch { /* the claim picker is optional */ } }
	}
	async function add() {
		if (!pending || busy) return;
		busy = true; error = '';
		try {
			let id = selected, name = projects.find((p) => p.id === selected)?.name ?? '';
			if (selected === 'new') {
				if (!newName.trim()) { error = '새 프로젝트 이름을 써 주세요.'; return; }
				const project = await projectsApi.create(newName);
				id = project.id; name = project.name;
			}
			const input: EvidenceInput = { ...pending, ...(memo.trim() ? { note: memo.trim() } : {}), ...(claimId ? { claimId } : {}) };
			const { evidence, created } = await projectsApi.addEvidence(id, input);
			rememberProject(id); open = false; projectsRevision.update((n) => n + 1);
			showProjectToast(created ? `“${name}”에 담았어요` : `이미 “${name}”에 들어 있어요`, [
				{ label: '보기', href: `/projects/${id}` },
				...(created ? [{ label: '되돌리기', run: async () => { try { await projectsApi.removeEvidence(id, evidence.id); projectsRevision.update((n) => n + 1); showProjectToast('되돌렸어요'); } catch { showProjectToast('되돌리지 못했어요'); } } }] : [])
			]);
		} catch (cause) { error = cause instanceof Error ? cause.message : '추가하지 못했어요.'; }
		finally { busy = false; }
	}
	function keys(event: KeyboardEvent) {
		if (event.key === 'Escape') { event.stopPropagation(); open = false; }
		else if (event.key === 'Enter' && !event.shiftKey && !event.isComposing && !(event.target instanceof HTMLButtonElement)) { event.preventDefault(); void add(); }
	}
</script>

<span class="add-project">
	<button type="button" class="trigger" bind:this={trigger} aria-haspopup="dialog" aria-expanded={open} onmousedown={(event) => event.preventDefault()} onclick={show}>{label}</button>
	{#if open}
		<div class="pop add-project-pop" style={popStyle} use:portal role="dialog" aria-label="프로젝트에 근거로 담기" tabindex="-1" onkeydown={keys}>
			<p class="head">프로젝트에 근거로 담기</p>
			{#if pending?.quote}<p class="what">“{pending.quote.slice(0, 90)}{pending.quote.length > 90 ? '…' : ''}”{#if pending.page} · p.{pending.page}{/if}</p>{:else}<p class="what">{pending?.paper.title}</p>{/if}
			{#if !loaded}<p class="muted">프로젝트를 불러오는 중…</p>
			{:else}
				<div class="list" role="radiogroup" aria-label="프로젝트">
					{#each recent as project, index (project.id)}
						<button type="button" role="radio" aria-checked={selected === project.id} class={['row', selected === project.id && 'on']} onclick={() => choose(project.id)}>
							<span class="name">{project.name}</span><small>{index === 0 && project.id === $currentProjectId ? '마지막 사용 · Enter' : `근거 ${project.evidenceCount}`}</small>
						</button>
					{/each}
					<button type="button" role="radio" aria-checked={selected === 'new'} class={['row', 'newrow', selected === 'new' && 'on']} onclick={() => choose('new')}>＋ 새 프로젝트</button>
				</div>
				{#if selected === 'new'}<input type="text" class="field" bind:value={newName} placeholder="새 프로젝트 이름" aria-label="새 프로젝트 이름" maxlength="120" />{/if}
				{#if claims.length}
					<select class="field" bind:value={claimId} aria-label="주장">
						<option value="">주장 고르기 (선택)</option>
						{#each claims as claim (claim.id)}<option value={claim.id}>{claim.title}</option>{/each}
					</select>
				{/if}
				<input type="text" class="field" bind:value={memo} placeholder="메모 한 줄 (선택)" aria-label="메모" maxlength="2000" />
				{#if error}<p class="err" role="alert">{error}</p>{/if}
				<button type="button" class="go" disabled={busy || (selected === 'new' && !newName.trim())} onclick={add}>{busy ? '담는 중…' : '담기'}</button>
			{/if}
			{#if error && !loaded}<p class="err" role="alert">{error}</p>{/if}
		</div>
	{/if}
</span>

<style>
	.add-project { position:relative; display:inline-flex; }
	.trigger { background:#2b59c3; color:#fff; border:0; border-radius:6px; padding:3px 9px; font:inherit; font-size:12px; cursor:pointer; }
	.pop { position:fixed; z-index:300; width:300px; max-width:calc(100vw - 16px); overflow-y:auto; padding:10px; border-radius:14px; background:#fff; color:#1a1a1c; border:1px solid #e0e0e3; box-shadow:0 12px 36px rgba(20,20,30,.2); font-size:12.5px; text-align:left; display:flex; flex-direction:column; gap:8px; }
	.head { margin:0; font-size:12px; font-weight:700; color:#66666b; }
	.what { margin:0; padding:6px 8px; border-left:3px solid #e0a800; background:#fafafb; border-radius:0 6px 6px 0; color:#3a3a3e; font-style:italic; overflow-wrap:anywhere; }
	.muted { margin:0; color:#8a8a90; }
	.list { display:flex; flex-direction:column; gap:2px; }
	.row { display:flex; align-items:center; gap:8px; padding:7px 9px; border:0; border-radius:8px; background:transparent; color:inherit; font:inherit; font-size:13px; text-align:left; cursor:pointer; }
	.row:hover, .row.on { background:#f1f1f3; }
	.row.on { box-shadow:inset 0 0 0 1.5px #1a1a1c; }
	.name { flex:1; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-weight:600; }
	small { color:#8a8a90; font-size:11.5px; white-space:nowrap; }
	.newrow { color:#1f48a3; font-weight:600; }
	.field { height:30px; padding:0 9px; border:1px solid #dcdce0; border-radius:8px; font:inherit; font-size:12.5px; }
	.go { height:34px; border:0; border-radius:8px; background:#1a1a1c; color:#fff; font:inherit; font-weight:600; cursor:pointer; }
	.go:disabled { opacity:.45; cursor:default; }
	.err { margin:0; color:#b3261e; }
</style>
