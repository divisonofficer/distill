<script lang="ts">
	import { showProjectToast } from '$lib/projects';
	import {
		applyMove, column, currentSprint, DUE_CLASS, dueLabel, dueState, KIND_CLASS, KIND_LABEL, KINDS, STATUS_DOT, STATUS_LABEL, STATUSES, ticketsApi,
		VersionConflict, type Sprint, type Ticket, type TicketKind, type TicketStatus
	} from '$lib/project-tickets';

	let { projectId, tickets, sprints, today, openId, onopen, onupdate }: {
		projectId: string; tickets: Ticket[]; sprints: Sprint[]; today: string; openId: string | null;
		onopen: (id: string) => void; onupdate: (next: Ticket[]) => void;
	} = $props();

	let scope = $state<'current' | 'backlog' | 'all'>('all'), kind = $state<TicketKind | 'all'>('all'), lateOnly = $state(false);
	let dragId = $state<string | null>(null), hover = $state<{ status: TicketStatus; before: string | null } | null>(null);
	let held = $state<string | null>(null), announce = $state('');
	let quickStatus = $state<TicketStatus | null>(null), quickTitle = $state('');

	const sprint = $derived(currentSprint(sprints, today));
	// A running sprint is what the owner usually wants to see; otherwise everything.
	let scopeChosen = false;
	$effect(() => { if (!scopeChosen && sprint) { scope = 'current'; scopeChosen = true; } });
	const visible = $derived(tickets.filter((t) =>
		(kind === 'all' || t.kind === kind)
		&& (scope === 'all' || (scope === 'backlog' ? !t.sprintId : !!sprint && t.sprintId === sprint.id))
		&& (!lateOnly || dueState(t.due, t.status, today) === 'late')));
	const lateCount = $derived(tickets.filter((t) => dueState(t.due, t.status, today) === 'late').length);
	const shown = (status: TicketStatus) => { const list = column(visible, status); return status === 'done' && !expandDone ? list.slice(-10) : list; };
	let expandDone = $state(false);

	const swap = (list: Ticket[], saved: Ticket) => list.map((t) => (t.id === saved.id ? saved : t));
	const fail = (cause: unknown) => showProjectToast(cause instanceof Error ? cause.message : '저장하지 못했어요.');

	async function move(id: string, status: TicketStatus, before: string | null, after: string | null = null) {
		const current = tickets.find((t) => t.id === id);
		if (!current) return;
		const previous = tickets;
		onupdate(applyMove(tickets, id, status, before));
		try {
			const saved = await ticketsApi.move(projectId, id, { status, ...(before ? { beforeId: before } : {}), ...(after ? { afterId: after } : {}) }, current.version);
			onupdate(swap(tickets, saved));
			if (status === 'done' && current.status !== 'done') {
				const sp = saved.sprintId ? sprints.find((s) => s.id === saved.sprintId) : null;
				const mine = sp ? tickets.filter((t) => t.sprintId === sp.id) : [];
				showProjectToast(`${id} 완료${sp ? ` · ${sp.name} ${mine.filter((t) => t.status === 'done' || t.id === id).length}/${mine.length}` : ''}`);
			}
		} catch (cause) {
			if (cause instanceof VersionConflict) { onupdate(swap(previous, cause.current)); showProjectToast('다른 곳에서 바뀌었어요. 최신 상태로 보여 드려요.'); }
			else { onupdate(previous); fail(cause); }
		}
	}

	function over(event: DragEvent, status: TicketStatus, card?: Ticket) {
		event.preventDefault();
		if (!dragId) return;
		let before: string | null = null;
		if (card) {
			const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
			const list = shown(status).filter((t) => t.id !== dragId);
			const at = list.findIndex((t) => t.id === card.id);
			before = event.clientY < box.top + box.height / 2 ? card.id : (list[at + 1]?.id ?? null);
		}
		hover = { status, before };
	}
	function drop(event: DragEvent, status: TicketStatus) {
		event.preventDefault();
		const id = dragId, target = hover && hover.status === status ? hover.before : null;
		dragId = null; hover = null;
		if (id) void move(id, status, target);
	}

	function key(event: KeyboardEvent, t: Ticket) {
		if (event.target !== event.currentTarget) return;
		const col = STATUSES.indexOf(t.status), list = shown(t.status), at = list.findIndex((x) => x.id === t.id);
		const say = (status: TicketStatus, n: number) => { announce = `${t.id}, ${STATUS_LABEL[status]} 열 ${n}번째`; };
		if (event.key === 'Enter') { onopen(t.id); return; }
		if (/^[1-4]$/.test(event.key)) { const status = STATUSES[Number(event.key) - 1]; void move(t.id, status, null); say(status, column(visible, status).length + 1); return; }
		if (event.key === ' ') { event.preventDefault(); held = held === t.id ? null : t.id; announce = held ? `${t.id} 들었어요. 방향키로 옮기고 스페이스로 놓아요` : `${t.id} 놓았어요`; return; }
		if (event.key === 'Escape') { held = null; return; }
		if (held !== t.id) return;
		if (event.key === 'ArrowRight' || event.key === 'ArrowLeft') {
			event.preventDefault();
			const next = STATUSES[col + (event.key === 'ArrowRight' ? 1 : -1)];
			if (next) { void move(t.id, next, null); say(next, column(visible, next).length + 1); }
		} else if (event.key === 'ArrowUp' && at > 0) {
			event.preventDefault(); void move(t.id, t.status, list[at - 1].id); say(t.status, at);
		} else if (event.key === 'ArrowDown' && at >= 0 && at < list.length - 1) {
			event.preventDefault(); void move(t.id, t.status, list[at + 2]?.id ?? null, list[at + 2] ? null : list[at + 1].id); say(t.status, at + 2);
		}
	}

	async function quickAdd(event: SubmitEvent, status: TicketStatus) {
		event.preventDefault();
		const title = quickTitle.trim();
		if (!title) return;
		quickTitle = '';
		try {
			const created = await ticketsApi.create(projectId, { title, status, ...(scope === 'current' && sprint ? { sprintId: sprint.id } : {}) });
			onupdate([...tickets.filter((t) => t.id !== created.id), created].sort((a, b) => STATUSES.indexOf(a.status) - STATUSES.indexOf(b.status) || tickets.findIndex((t) => t.id === a.id) - tickets.findIndex((t) => t.id === b.id)));
		} catch (cause) { fail(cause); }
	}
	const openAdd = (status: TicketStatus) => { quickStatus = quickStatus === status ? null : status; quickTitle = ''; };
	const seg = (on: boolean) => ['h-7 rounded-md px-2.5 text-xs font-semibold', on ? 'bg-white text-neutral-900 shadow-sm' : 'text-neutral-500'];
</script>

<div class="flex flex-wrap items-center gap-2 pb-3">
	<div class="inline-flex rounded-lg bg-neutral-100 p-0.5" role="group" aria-label="범위">
		{#if sprint}<button type="button" class={seg(scope === 'current')} aria-pressed={scope === 'current'} onclick={() => (scope = 'current')}>{sprint.name}</button>{/if}
		<button type="button" class={seg(scope === 'backlog')} aria-pressed={scope === 'backlog'} onclick={() => (scope = 'backlog')}>백로그</button>
		<button type="button" class={seg(scope === 'all')} aria-pressed={scope === 'all'} onclick={() => (scope = 'all')}>전체</button>
	</div>
	<label class="sr-only" for="kind-filter">종류</label>
	<select id="kind-filter" bind:value={kind} class="h-7 rounded-full border border-neutral-200 bg-white px-2 text-xs font-semibold text-neutral-600">
		<option value="all">종류: 전체</option>
		{#each KINDS as k (k)}<option value={k}>{KIND_LABEL[k]}</option>{/each}
	</select>
	{#if lateCount > 0}<button type="button" aria-pressed={lateOnly} class={['h-7 rounded-full border px-3 text-xs font-semibold', lateOnly ? 'border-neutral-900 bg-neutral-900 text-white' : 'border-neutral-200 bg-white text-neutral-600']} onclick={() => (lateOnly = !lateOnly)}>마감 지남 {lateCount}</button>{/if}
	<span class="flex-1"></span>
	<button type="button" class="h-8 rounded-lg bg-neutral-900 px-3 text-xs font-semibold text-white" onclick={() => openAdd('todo')}>＋ 티켓</button>
</div>

{#if tickets.length === 0}
	<p class="rounded-xl border border-dashed border-neutral-300 p-6 text-sm text-neutral-600">아직 티켓이 없어요. 참고자료 탭의 카드에서 [티켓 만들기]로 시작하거나, 위의 ＋ 티켓으로 만들어 보세요.</p>
{/if}

<div class="overflow-x-auto">
	<div class="grid min-w-[860px] grid-cols-4 items-start gap-2.5">
		{#each STATUSES as status (status)}
			{@const list = shown(status)}
			<section aria-label={STATUS_LABEL[status]} class={['flex min-h-72 flex-col gap-1.5 rounded-xl bg-neutral-50 p-2 transition-colors', hover?.status === status && 'bg-blue-50']} ondragover={(e) => over(e, status)} ondrop={(e) => drop(e, status)}>
				<div class="flex items-center gap-1.5 px-1.5 pb-1 text-[12.5px] font-bold text-neutral-600">
					<i class="size-2 rounded-full" style:background={STATUS_DOT[status]}></i>{STATUS_LABEL[status]}<small class="font-medium text-neutral-400">{column(visible, status).length}</small>
					<button type="button" class="ml-auto size-6 rounded-md text-neutral-500 hover:bg-white" aria-label={`${STATUS_LABEL[status]}에 티켓 추가`} onclick={() => openAdd(status)}>＋</button>
				</div>
				{#if quickStatus === status}
					<form class="rounded-[10px] border border-dashed border-neutral-300 bg-white p-1.5" onsubmit={(e) => quickAdd(e, status)}>
						<!-- svelte-ignore a11y_autofocus -->
						<input autofocus bind:value={quickTitle} aria-label="새 티켓 제목" placeholder="제목 입력 후 Enter" class="w-full border-0 px-1 py-1 text-[13px] outline-none" onkeydown={(e) => { if (e.key === 'Escape') quickStatus = null; }} />
						<small class="px-1 text-[11px] text-neutral-400">Enter 저장 · Esc 닫기 · 종류 읽기{scope === 'current' && sprint ? ` · ${sprint.name}` : ''}</small>
					</form>
				{/if}
				{#each list as t (t.id)}
					{#if hover && hover.status === status && hover.before === t.id && dragId !== t.id}<div class="-my-0.5 mx-0.5 h-[3px] rounded bg-blue-600"></div>{/if}
					<div
						role="button" tabindex="0" draggable="true" aria-roledescription="끌 수 있는 티켓" aria-label={`${t.id} ${t.title}`}
						class={['flex cursor-grab flex-col gap-1.5 rounded-[10px] border bg-white p-2.5 text-left outline-none focus-visible:ring-2 focus-visible:ring-blue-600', openId === t.id ? 'ring-2 ring-blue-600' : 'border-neutral-200 hover:border-neutral-300', dragId === t.id && 'opacity-35', held === t.id && 'rotate-[-1deg] ring-2 ring-blue-600']}
						ondragstart={(e) => { dragId = t.id; e.dataTransfer?.setData('text/plain', t.id); if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move'; }}
						ondragend={() => { dragId = null; hover = null; }}
						ondragover={(e) => { e.stopPropagation(); over(e, status, t); }}
						onclick={() => onopen(t.id)} onkeydown={(e) => key(e, t)}
					>
						<span class={['text-[13px] font-semibold leading-snug', t.status === 'done' && 'text-neutral-500']}>{t.title}</span>
						<span class="flex flex-wrap items-center gap-1.5 text-[11.5px] text-neutral-500">
							<span class="font-mono text-[10.5px] text-neutral-400">{t.id}</span>
							<span class={['inline-flex h-5 items-center rounded-full px-2 text-[11px] font-bold', KIND_CLASS[t.kind]]}>{KIND_LABEL[t.kind]}</span>
							{#if t.evidenceIds.length}<span title="연결된 참고자료">❝ {t.evidenceIds.length}</span>{/if}
							{#if t.chatIds.length}<span title="연결된 채팅">💬 {t.chatIds.length}</span>{/if}
							{#if t.checklist.length}<span title="할 일">☑ {t.checklist.filter((c) => c.done).length}/{t.checklist.length}</span>{/if}
							<span class={['ml-auto', DUE_CLASS[dueState(t.due, t.status, today)]]}>{dueLabel(t.due, t.status, today)}</span>
						</span>
					</div>
				{/each}
				{#if hover && hover.status === status && hover.before === null && dragId}<div class="mx-0.5 h-[3px] rounded bg-blue-600"></div>{/if}
				{#if list.length === 0 && quickStatus !== status}<p class="rounded-[10px] border-[1.5px] border-dashed border-neutral-200 px-2 py-4 text-center text-xs text-neutral-400">여기로 끌어 놓기</p>{/if}
				{#if status === 'done' && column(visible, 'done').length > 10}
					<button type="button" class="px-1 text-left text-xs font-semibold text-neutral-500" onclick={() => (expandDone = !expandDone)}>{expandDone ? '최근 10개만 보기' : `완료 ${column(visible, 'done').length}개 모두 보기`}</button>
				{/if}
			</section>
		{/each}
	</div>
</div>
<p class="mt-2.5 text-xs text-neutral-500">
	<kbd class="rounded border border-b-2 border-neutral-300 bg-white px-1 font-mono text-[11px]">Space</kbd> 들기/놓기 ·
	<kbd class="rounded border border-b-2 border-neutral-300 bg-white px-1 font-mono text-[11px]">←→</kbd> 열 · <kbd class="rounded border border-b-2 border-neutral-300 bg-white px-1 font-mono text-[11px]">↑↓</kbd> 순서 ·
	<kbd class="rounded border border-b-2 border-neutral-300 bg-white px-1 font-mono text-[11px]">Enter</kbd> 열기 · <kbd class="rounded border border-b-2 border-neutral-300 bg-white px-1 font-mono text-[11px]">1–4</kbd> 상태 바로 바꾸기
</p>
<div class="sr-only" aria-live="assertive">{announce}</div>
