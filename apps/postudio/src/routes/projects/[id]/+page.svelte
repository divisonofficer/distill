<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import NotesPanel from '$lib/components/projects/NotesPanel.svelte';
	import ProjectCalendar from '$lib/components/projects/ProjectCalendar.svelte';
	import SprintBar from '$lib/components/projects/SprintBar.svelte';
	import TicketBoard from '$lib/components/projects/TicketBoard.svelte';
	import TicketDrawer from '$lib/components/projects/TicketDrawer.svelte';
	import { shortDate, ticketsApi, todayLocal, type Deadline, type Sprint, type Ticket } from '$lib/project-tickets';
	import { evidenceHref, projectsApi, projectsRevision, rememberProject, type Claim, type Evidence, type Project } from '$lib/projects';

	const id = $derived(page.params.id ?? '');
	let project = $state.raw<Project | null>(null), loading = $state(true), error = $state('');
	const TABS = ['overview', 'evidence', 'notes', 'tickets', 'calendar'] as const;
	type Tab = (typeof TABS)[number];
	const urlTab = page.url.searchParams.get('tab');
	let tab = $state<Tab>(TABS.find((t) => t === urlTab) ?? (page.url.searchParams.get('ticket') ? 'tickets' : 'evidence')), view = $state<'claim' | 'paper' | 'none'>('claim'), search = $state('');
	let renaming = $state(false), nameDraft = $state(''), questionDraft = $state(''), editingQuestion = $state(false), newClaim = $state(''), addingClaim = $state(false);
	let notes = $state<Record<string, string>>({}), savingLibrary = $state<string | null>(null), dragOver = $state<string | null>(null);
	const origin = { reader: '리더', chat: '채팅', library: '서재' } as const;
	const when = (ms: number) => new Date(ms).toLocaleString('ko-KR', { dateStyle: 'medium', timeStyle: 'short' });
	const fail = (cause: unknown, fallback: string) => { error = cause instanceof Error ? cause.message : fallback; };
	const changed = () => projectsRevision.update((n) => n + 1);
	const shortPaper = (e: Evidence) => e.paper.title.split(':')[0].slice(0, 60);

	const matches = $derived.by(() => {
		const needle = search.trim().toLowerCase();
		const list = project?.evidence ?? [];
		if (!needle) return list;
		return list.filter((e) => [e.quote, e.note, e.paper.title].some((text) => text?.toLowerCase().includes(needle)));
	});
	const groups = $derived.by((): { key: string; claimId: string | null; title: string; list: Evidence[] }[] => {
		if (!project) return [];
		if (view === 'none') return [{ key: 'none', claimId: null, title: '미분류', list: matches.filter((e) => !e.claimId) }];
		if (view === 'paper') {
			const by = new Map<string, Evidence[]>();
			for (const e of matches) { const key = e.paper.title; by.set(key, [...(by.get(key) ?? []), e]); }
			return [...by].map(([title, list]) => ({ key: `paper:${title}`, claimId: null, title, list }));
		}
		const claimed = project.claims.map((c: Claim) => ({ key: c.id, claimId: c.id, title: c.title, list: matches.filter((e) => e.claimId === c.id) }));
		return [...claimed, { key: 'none', claimId: null, title: '미분류', list: matches.filter((e) => !e.claimId || !project!.claims.some((c) => c.id === e.claimId)) }];
	});

	async function load() {
		try {
			project = await projectsApi.get(id); error = '';
			notes = Object.fromEntries(project.evidence.map((e) => [e.id, e.note ?? '']));
			questionDraft = project.question; rememberProject(id);
		} catch (cause) { fail(cause, '프로젝트를 불러오지 못했어요.'); }
		finally { loading = false; }
	}
	async function patch(change: { name?: string; question?: string; status?: 'active' | 'archived' }) {
		if (!project) return;
		try { project = await projectsApi.patch(project.id, change); changed(); renaming = false; editingQuestion = false; } catch (cause) { fail(cause, '저장하지 못했어요.'); }
	}
	async function removeProject() {
		if (!project || !confirm(`"${project.name}" 프로젝트와 근거 ${project.evidence.length}개를 지울까요? 논문과 서재는 그대로예요.${project.status === 'active' ? '\n(지우기 전에 보관해 둘 수도 있어요.)' : ''}`)) return;
		try { await projectsApi.remove(project.id); changed(); location.assign('/projects'); } catch (cause) { fail(cause, '프로젝트를 지우지 못했어요.'); }
	}
	async function addClaim(event: SubmitEvent) {
		event.preventDefault();
		if (!project || !newClaim.trim()) return;
		try { const claim = await projectsApi.addClaim(project.id, newClaim); project = { ...project, claims: [...project.claims, claim] }; newClaim = ''; addingClaim = false; changed(); } catch (cause) { fail(cause, '주장을 만들지 못했어요.'); }
	}
	async function renameClaim(claim: Claim) {
		const title = prompt('주장 이름', claim.title)?.trim();
		if (!project || !title || title === claim.title) return;
		try { const saved = await projectsApi.renameClaim(project.id, claim.id, title); project = { ...project, claims: project.claims.map((c) => (c.id === saved.id ? saved : c)) }; } catch (cause) { fail(cause, '이름을 바꾸지 못했어요.'); }
	}
	async function removeClaim(claim: Claim) {
		if (!project || !confirm(`"${claim.title}" 주장을 지울까요? 근거는 미분류로 남아요.`)) return;
		try { await projectsApi.removeClaim(project.id, claim.id); project = { ...project, claims: project.claims.filter((c) => c.id !== claim.id), evidence: project.evidence.map((e) => (e.claimId === claim.id ? { ...e, claimId: undefined } : e)) }; changed(); } catch (cause) { fail(cause, '주장을 지우지 못했어요.'); }
	}
	async function moveEvidence(evidenceId: string, claimId: string | null) {
		if (!project) return;
		const current = project.evidence.find((e) => e.id === evidenceId);
		if (!current || (current.claimId ?? null) === claimId) return;
		try {
			const saved = await projectsApi.patchEvidence(project.id, evidenceId, { claimId });
			project = { ...project, evidence: project.evidence.map((e) => (e.id === saved.id ? { ...saved, claimId: saved.claimId } : e)) };
			changed();
		} catch (cause) { fail(cause, '옮기지 못했어요.'); }
	}
	async function saveNote(evidence: Evidence) {
		const next = (notes[evidence.id] ?? '').trim();
		if (!project || next === (evidence.note ?? '')) return;
		try {
			const saved = await projectsApi.setNote(project.id, evidence.id, next || null);
			project = { ...project, evidence: project.evidence.map((e) => (e.id === saved.id ? saved : e)) };
		} catch (cause) { fail(cause, '메모를 저장하지 못했어요.'); }
	}
	async function removeEvidence(evidence: Evidence) {
		if (!project) return;
		try { await projectsApi.removeEvidence(project.id, evidence.id); project = { ...project, evidence: project.evidence.filter((e) => e.id !== evidence.id) }; changed(); }
		catch (cause) { fail(cause, '근거를 지우지 못했어요.'); }
	}
	/** Saves the paper to the library (explicit owner action), then the next read fills its library id. */
	async function saveToLibrary(evidence: Evidence) {
		savingLibrary = evidence.id;
		try {
			const response = await fetch('/api/library/references/save', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ ...(evidence.paper.arxivId ? { arxivId: evidence.paper.arxivId } : {}), ...(evidence.paper.doi ? { doi: evidence.paper.doi } : {}) }) });
			if (!response.ok) throw new Error('서재에 추가하지 못했어요.');
			await load();
		} catch (cause) { fail(cause, '서재에 추가하지 못했어요.'); }
		finally { savingLibrary = null; }
	}

	// ---- tickets and schedule ----
	const today = todayLocal();
	let tickets = $state.raw<Ticket[]>([]), sprints = $state.raw<Sprint[]>([]), deadlines = $state.raw<Deadline[]>([]), scheduleError = $state('');
	const openTicketId = $derived(page.url.searchParams.get('ticket'));
	const openTicket = $derived(tickets.find((t) => t.id === openTicketId) ?? null);
	async function loadSchedule() {
		try {
			[tickets, sprints, deadlines] = await Promise.all([ticketsApi.list(id), ticketsApi.sprints(id), ticketsApi.deadlines(id)]);
			scheduleError = '';
		} catch (cause) { scheduleError = cause instanceof Error ? cause.message : '티켓을 불러오지 못했어요.'; }
	}
	function go(next: { tab?: Tab; ticket?: string | null }) {
		const query = new URLSearchParams(page.url.searchParams);
		if (next.tab) query.set('tab', next.tab);
		if (next.ticket === null) query.delete('ticket'); else if (next.ticket) query.set('ticket', next.ticket);
		void goto(`?${query}`, { replaceState: next.ticket === null, noScroll: true, keepFocus: true });
	}
	function setTab(next: Tab) { tab = next; go({ tab: next, ticket: null }); }
	const upsertTicket = (saved: Ticket) => { tickets = tickets.map((t) => (t.id === saved.id ? saved : t)); };
	function stepTicket(delta: number) {
		const at = tickets.findIndex((t) => t.id === openTicketId);
		if (at >= 0 && tickets.length) go({ ticket: tickets[(at + delta + tickets.length) % tickets.length].id });
	}
	const upcoming = $derived.by(() => {
		const rows = [
			...tickets.filter((t) => t.due && t.status !== 'done').map((t) => ({ key: t.id, date: t.due!, title: t.title, tag: 'ticket' as const, id: t.id })),
			...deadlines.filter((d) => d.at.slice(0, 10) >= today).map((d) => ({ key: d.id, date: d.at.slice(0, 10), title: d.name, tag: 'deadline' as const, id: d.id }))
		].sort((a, b) => (a.date < b.date ? -1 : 1));
		return rows.slice(0, 5);
	});
	onMount(() => { void load(); void loadSchedule(); });
</script>

<svelte:head><title>{project?.name ?? '연구 프로젝트'} · Postudio</title></svelte:head>
<div class="flex min-h-0 flex-1 flex-col">
	{#if error}<p role="alert" class="px-5 pt-3 text-sm text-red-700">{error}</p>{/if}
	{#if loading}<p role="status" class="p-5 text-sm text-neutral-500">불러오는 중…</p>
	{:else if project}
		<header class="flex flex-col gap-2 border-b border-neutral-200 px-5 pt-3 dark:border-neutral-800">
			<a href="/projects" class="text-xs text-neutral-500 underline md:hidden">← 프로젝트 목록</a>
			<div class="flex flex-wrap items-center gap-2">
				{#if renaming}
					<form onsubmit={(event) => { event.preventDefault(); void patch({ name: nameDraft }); }} class="flex min-w-0 flex-1 gap-2"><input type="text" bind:value={nameDraft} maxlength="120" aria-label="프로젝트 이름" class="h-9 min-w-0 flex-1 rounded-lg border border-neutral-300 px-3 dark:border-neutral-700 dark:bg-neutral-900" /><button type="submit" class="h-9 rounded-lg border px-3 text-sm font-semibold">저장</button><button type="button" class="h-9 px-2 text-sm" onclick={() => (renaming = false)}>취소</button></form>
				{:else}
					<h2 class="min-w-0 flex-1 truncate text-xl font-bold">{project.name}<span class="ml-2 inline-flex h-[22px] items-center rounded-full bg-neutral-100 px-2 align-middle text-[11px] font-semibold text-neutral-500 dark:bg-neutral-800" title="이 프로젝트는 이 기기에만 저장돼요">{location.hostname.split('.')[0]}</span>{#if project.status === 'archived'} <span class="ml-1 rounded-full bg-neutral-200 px-2 text-xs font-semibold text-neutral-600 dark:bg-neutral-800">보관됨</span>{/if}</h2>
					<button type="button" class="h-8 rounded-lg border px-3 text-xs" onclick={() => { nameDraft = project!.name; renaming = true; }}>이름 바꾸기</button>
					<button type="button" class="h-8 rounded-lg border px-3 text-xs" onclick={() => patch({ status: project!.status === 'active' ? 'archived' : 'active' })}>{project.status === 'active' ? '보관' : '보관 해제'}</button>
					<button type="button" class="h-8 rounded-lg border px-3 text-xs text-red-700" onclick={removeProject}>지우기</button>
				{/if}
			</div>
			{#if editingQuestion}
				<form onsubmit={(event) => { event.preventDefault(); void patch({ question: questionDraft }); }} class="flex gap-2"><input type="text" bind:value={questionDraft} maxlength="500" aria-label="연구 질문" placeholder="연구 질문 한 줄" class="h-9 min-w-0 flex-1 rounded-lg border border-neutral-300 px-3 text-sm dark:border-neutral-700 dark:bg-neutral-900" /><button type="submit" class="h-9 rounded-lg border px-3 text-sm font-semibold">저장</button><button type="button" class="h-9 px-2 text-sm" onclick={() => { editingQuestion = false; questionDraft = project!.question; }}>취소</button></form>
			{:else}
				<button type="button" class="flex items-center gap-2 text-left text-sm text-neutral-600 hover:text-neutral-900 dark:text-neutral-300" onclick={() => (editingQuestion = true)} aria-label="연구 질문 편집"><b class="shrink-0 font-semibold text-neutral-700 dark:text-neutral-200">연구 질문</b><span class="min-w-0 truncate">{project.question || '눌러서 연구 질문을 적어 두세요'}</span></button>
			{/if}
			<div role="tablist" class="flex gap-0.5 overflow-x-auto">
				<button type="button" role="tab" aria-selected={tab === 'overview'} class={['h-10 shrink-0 px-3 text-[13.5px] font-semibold', tab === 'overview' ? 'text-neutral-900 shadow-[inset_0_-2px_0_#1a1a1c] dark:text-white dark:shadow-[inset_0_-2px_0_#fff]' : 'text-neutral-500']} onclick={() => setTab('overview')}>개요</button>
				<button type="button" role="tab" aria-selected={tab === 'evidence'} class={['h-10 shrink-0 px-3 text-[13.5px] font-semibold', tab === 'evidence' ? 'text-neutral-900 shadow-[inset_0_-2px_0_#1a1a1c] dark:text-white dark:shadow-[inset_0_-2px_0_#fff]' : 'text-neutral-500']} onclick={() => setTab('evidence')}>근거 <small class="ml-1 rounded-full bg-neutral-100 px-1.5 text-[11px] dark:bg-neutral-800">{project.evidence.length}</small></button>
				<button type="button" role="tab" aria-selected={tab === 'notes'} class={['h-10 shrink-0 px-3 text-[13.5px] font-semibold', tab === 'notes' ? 'text-neutral-900 shadow-[inset_0_-2px_0_#1a1a1c] dark:text-white dark:shadow-[inset_0_-2px_0_#fff]' : 'text-neutral-500']} onclick={() => setTab('notes')}>노트</button>
				<button type="button" role="tab" aria-selected={tab === 'tickets'} class={['h-10 shrink-0 px-3 text-[13.5px] font-semibold', tab === 'tickets' ? 'text-neutral-900 shadow-[inset_0_-2px_0_#1a1a1c] dark:text-white dark:shadow-[inset_0_-2px_0_#fff]' : 'text-neutral-500']} onclick={() => setTab('tickets')}>티켓 <small class="ml-0.5 rounded-full bg-neutral-100 px-1.5 text-[11px] text-neutral-500">{tickets.length}</small></button>
				<button type="button" role="tab" aria-selected={tab === 'calendar'} class={['h-10 shrink-0 px-3 text-[13.5px] font-semibold', tab === 'calendar' ? 'text-neutral-900 shadow-[inset_0_-2px_0_#1a1a1c] dark:text-white dark:shadow-[inset_0_-2px_0_#fff]' : 'text-neutral-500']} onclick={() => setTab('calendar')}>일정</button>
				{#each ['원고', '실험'] as soon (soon)}<button type="button" role="tab" disabled aria-selected="false" title="준비 중" class="h-10 shrink-0 px-3 text-[13.5px] font-semibold text-neutral-300 dark:text-neutral-600">{soon} <small class="text-[10.5px] font-semibold">준비 중</small></button>{/each}
			</div>
		</header>
		<div class="relative flex min-h-0 flex-1 flex-col">
		<div class="min-h-0 flex-1 overflow-y-auto p-5">
			{#if tab === 'overview'}
				<div class="grid gap-4 lg:grid-cols-[1.3fr_1fr]">
					<section class="flex flex-col gap-3 rounded-2xl border border-neutral-200 p-4 dark:border-neutral-800">
						<h3 class="text-xs font-bold text-neutral-500">연구 질문</h3>
						<p class="text-[15.5px] font-semibold leading-snug">{project.question || '아직 적지 않았어요.'}</p>
						<h3 class="mt-1 flex items-center text-xs font-bold text-neutral-500">주장과 근거<button type="button" class="ml-auto text-xs font-semibold text-blue-700" onclick={() => (tab = 'evidence')}>근거 보기 →</button></h3>
						<ul class="flex flex-col gap-1.5">
							{#each project.claims as claim (claim.id)}
								{@const count = project.evidence.filter((e) => e.claimId === claim.id).length}
								<li class="flex items-center gap-2 rounded-lg bg-neutral-50 px-3 py-2 text-sm dark:bg-neutral-900"><span class="min-w-0 flex-1">{claim.title}</span><span class={['rounded-full px-2 text-[11.5px] font-bold', count ? 'bg-green-100 text-green-800' : 'bg-amber-100 text-amber-800']}>근거 {count}</span></li>
							{/each}
							{#if !project.claims.length}<li class="text-sm text-neutral-500">주장을 만들어 근거를 묶어 보세요.</li>{/if}
						</ul>
						{#if addingClaim}<form onsubmit={addClaim} class="flex gap-2"><input type="text" bind:value={newClaim} maxlength="200" placeholder="예: 촉각만으로는 질량 직접 측정이 어렵다" aria-label="새 주장" class="h-9 min-w-0 flex-1 rounded-lg border border-neutral-300 px-3 text-sm dark:border-neutral-700 dark:bg-neutral-900" /><button type="submit" disabled={!newClaim.trim()} class="h-9 rounded-lg border px-3 text-sm font-semibold disabled:opacity-40">추가</button></form>
						{:else}<button type="button" class="self-start rounded-lg border border-dashed px-3 py-1.5 text-sm text-neutral-600" onclick={() => (addingClaim = true)}>＋ 주장 추가</button>{/if}
					</section>
					<section class="flex flex-col gap-2 rounded-2xl border border-neutral-200 p-4 dark:border-neutral-800">
						<h3 class="flex items-center text-xs font-bold text-neutral-500">다가오는 마감<button type="button" class="ml-auto text-xs font-semibold text-blue-700" onclick={() => setTab('calendar')}>일정 →</button></h3>
						{#each upcoming as row (row.key)}
							<p class="flex items-center gap-2 text-[13px]"><b class={['w-12 shrink-0 text-xs', row.date <= today ? 'text-red-700' : 'text-neutral-500']}>{row.date === today ? '오늘' : shortDate(row.date)}</b><span class="min-w-0 flex-1 truncate">{row.title}</span>{#if row.tag === 'deadline'}<span class="rounded-full bg-red-50 px-2 text-[11px] font-bold text-red-700">마감</span>{:else}<button type="button" class="font-mono text-[11px] text-neutral-400 hover:text-blue-700" onclick={() => go({ tab: 'tickets', ticket: row.id })}>{row.id}</button>{/if}</p>
						{:else}<p class="text-sm text-neutral-500">마감이 있는 티켓이 없어요.</p>{/each}
					</section>
					<section class="flex flex-col gap-2 rounded-2xl border border-neutral-200 p-4 dark:border-neutral-800">
						<h3 class="text-xs font-bold text-neutral-500">최근 활동</h3>
						{#each [...project.evidence].sort((a, b) => b.addedAtUnixMs - a.addedAtUnixMs).slice(0, 8) as e (e.id)}
							<p class="flex gap-2 text-[12.5px] text-neutral-600 dark:text-neutral-300"><b class="shrink-0 font-semibold">근거 추가</b><span class="min-w-0 truncate">{shortPaper(e)}{e.page ? ` p.${e.page}` : ''} · {origin[e.origin]}</span><time class="ml-auto shrink-0 text-[11.5px] text-neutral-400">{when(e.addedAtUnixMs)}</time></p>
						{:else}<p class="text-sm text-neutral-500">아직 활동이 없어요.</p>{/each}
					</section>
				</div>
			{:else if tab === 'notes'}
				<NotesPanel {project} {tickets} onticket={(ticketId) => go({ tab: 'tickets', ticket: ticketId })} ontickets={loadSchedule} />
			{:else if tab === 'tickets'}
				{#if scheduleError}<p role="alert" class="mb-3 text-sm text-red-700">{scheduleError}</p>{/if}
				<div class="mb-3"><SprintBar projectId={project.id} {tickets} {sprints} {today} onchange={loadSchedule} /></div>
				<TicketBoard projectId={project.id} {tickets} {sprints} {today} openId={openTicketId} onopen={(ticketId) => go({ ticket: ticketId })} onupdate={(next) => (tickets = next)} />
			{:else if tab === 'calendar'}
				{#if scheduleError}<p role="alert" class="mb-3 text-sm text-red-700">{scheduleError}</p>{/if}
				<ProjectCalendar projectId={project.id} {tickets} {sprints} {deadlines} {today} onopen={(ticketId) => go({ tab: 'tickets', ticket: ticketId })} onupdate={(next) => (tickets = next)} ondeadlines={(next) => (deadlines = next)} />
			{:else}
				<div class="mb-4 flex flex-wrap items-center gap-2">
					<span class="inline-flex rounded-lg bg-neutral-100 p-0.5 dark:bg-neutral-800" role="group" aria-label="보기">
						{#each [['claim', '주장별'], ['paper', '논문별'], ['none', `미분류 ${project.evidence.filter((e) => !e.claimId).length}`]] as [key, label] (key)}
							<button type="button" aria-pressed={view === key} class={['h-7 rounded-md px-2.5 text-[12.5px] font-semibold', view === key ? 'bg-white text-neutral-900 shadow-sm dark:bg-neutral-950 dark:text-white' : 'text-neutral-500']} onclick={() => (view = key as typeof view)}>{label}</button>
						{/each}
					</span>
					<input type="search" bind:value={search} placeholder="인용문 · 논문 · 메모 검색" aria-label="근거 검색" class="h-8 w-56 rounded-lg border border-neutral-300 px-3 text-sm dark:border-neutral-700 dark:bg-neutral-900" />
					<span class="flex-1"></span>
					<button type="button" class="h-8 rounded-lg border px-3 text-xs font-semibold" onclick={() => (addingClaim = !addingClaim)}>＋ 주장</button>
				</div>
				{#if addingClaim}<form onsubmit={addClaim} class="mb-4 flex gap-2"><input type="text" bind:value={newClaim} maxlength="200" placeholder="새 주장" aria-label="새 주장" class="h-9 min-w-0 flex-1 rounded-lg border border-neutral-300 px-3 text-sm dark:border-neutral-700 dark:bg-neutral-900" /><button type="submit" disabled={!newClaim.trim()} class="h-9 rounded-lg border px-3 text-sm font-semibold disabled:opacity-40">추가</button></form>{/if}
				{#if !project.evidence.length}
					<p class="rounded-xl border border-dashed border-neutral-300 p-6 text-center text-sm text-neutral-500 dark:border-neutral-700">아직 근거가 없어요. 논문 리더에서 문장을 선택하고 <b>프로젝트에 근거로</b>를 눌러 보세요. 채팅에서 "이 논문들을 프로젝트에 추가해 줘"라고 부탁할 수도 있어요.</p>
				{/if}
				<div class="flex flex-col gap-5">
					{#each groups as group (group.key)}
						{@const claim = project.claims.find((c) => c.id === group.claimId)}
						<section aria-label={group.title} ondragover={(event) => { if (view === 'claim') { event.preventDefault(); dragOver = group.key; } }} ondragleave={() => (dragOver = null)} ondrop={(event) => { event.preventDefault(); dragOver = null; const dragged = event.dataTransfer?.getData('text/plain'); if (view === 'claim' && dragged) void moveEvidence(dragged, group.claimId); }} class={['rounded-xl', dragOver === group.key && 'bg-blue-50 dark:bg-blue-950/30']}>
							<h3 class="mb-2 flex items-center gap-2 text-[13.5px] font-bold">{#if view === 'claim' && group.claimId}<span class="size-2 rounded-sm bg-amber-400"></span>{/if}{group.title}<small class="font-medium text-neutral-400">{group.list.length}</small>
								{#if claim}<button type="button" class="ml-auto text-xs font-normal text-neutral-500 underline" onclick={() => renameClaim(claim)}>이름 바꾸기</button><button type="button" class="text-xs font-normal text-red-700 underline" onclick={() => removeClaim(claim)}>지우기</button>{/if}
							</h3>
							<div class="grid grid-cols-[repeat(auto-fill,minmax(min(100%,300px),1fr))] gap-2.5">
								{#each group.list as evidence (evidence.id)}
									{@const href = evidenceHref(project.id, evidence)}
									<article draggable="true" ondragstart={(event) => event.dataTransfer?.setData('text/plain', evidence.id)} class="group flex cursor-grab flex-col gap-2 rounded-xl border border-neutral-200 bg-white p-3 hover:border-neutral-300 dark:border-neutral-800 dark:bg-neutral-950">
										{#if evidence.quote}<blockquote class="border-l-[3px] border-amber-400 pl-2.5 font-serif text-[14px] leading-snug">“{evidence.quote}”</blockquote>{/if}
										<p class="flex min-w-0 items-center gap-1.5 text-xs text-neutral-500"><span class="min-w-0 truncate">{evidence.paper.title}</span>{#if evidence.page}<span class="shrink-0 font-mono text-[11.5px] text-blue-700">p.{evidence.page}</span>{/if}</p>
										<textarea rows="1" bind:value={notes[evidence.id]} onblur={() => saveNote(evidence)} placeholder="메모" aria-label="근거 메모" class="resize-none rounded-lg bg-neutral-50 px-2 py-1.5 text-[12.5px] dark:bg-neutral-900"></textarea>
										<div class="flex flex-wrap items-center gap-1.5 text-[11.5px] text-neutral-500">
											<span class="rounded-full bg-neutral-100 px-2 py-0.5 font-semibold dark:bg-neutral-800">{origin[evidence.origin]}</span>
											{#if !evidence.paper.libraryPaperId && (evidence.paper.arxivId || evidence.paper.doi)}<span class="rounded-full bg-amber-100 px-2 py-0.5 font-semibold text-amber-800">서재에 없음</span><button type="button" class="font-semibold text-blue-700 underline disabled:opacity-40" disabled={savingLibrary === evidence.id} onclick={() => saveToLibrary(evidence)}>서재에 추가</button>{/if}
											<span class="ml-auto flex gap-2">
												{#if href}<a class="font-semibold text-blue-700 underline" {href}>논문 열기</a>{/if}
												{#if project.claims.length}<select aria-label="주장 옮기기" class="max-w-28 rounded bg-transparent text-[11.5px]" value={evidence.claimId ?? ''} onchange={(event) => moveEvidence(evidence.id, event.currentTarget.value || null)}><option value="">미분류</option>{#each project.claims as c (c.id)}<option value={c.id}>{c.title.slice(0, 20)}</option>{/each}</select>{/if}
												<button type="button" class="text-red-700" onclick={() => removeEvidence(evidence)}>지우기</button>
											</span>
										</div>
									</article>
								{:else}
									{#if view === 'claim' && group.claimId}<p class="rounded-xl border border-dashed border-neutral-300 p-4 text-center text-xs text-neutral-500 dark:border-neutral-700">근거를 여기로 끌어 놓으세요</p>{/if}
								{/each}
							</div>
						</section>
					{/each}
				</div>
			{/if}
		</div>
		{#if openTicket}<TicketDrawer {project} ticket={openTicket} {sprints} {today} onupdate={upsertTicket} onremove={(removed) => { tickets = tickets.filter((t) => t.id !== removed); go({ ticket: null }); }} onclose={() => go({ ticket: null })} onnav={stepTicket} />{/if}
		</div>
	{/if}
</div>
