<script lang="ts">
	import { showProjectToast } from '$lib/projects';
	import {
		addDays, currentSprint, KIND_CLASS, monthWeeks, mondayOf, parseDate, shortDate, ticketsApi, VersionConflict, weeksGrid, weekday,
		type Deadline, type Sprint, type Ticket
	} from '$lib/project-tickets';

	let { projectId, tickets, sprints, deadlines, today, onopen, onupdate, ondeadlines }: {
		projectId: string; tickets: Ticket[]; sprints: Sprint[]; deadlines: Deadline[]; today: string;
		onopen: (id: string) => void; onupdate: (next: Ticket[]) => void; ondeadlines: (next: Deadline[]) => void;
	} = $props();

	let mode = $state<'2w' | 'month'>('2w'), moved = $state<string | null>(null), dragId = $state<string | null>(null), over = $state<string | null>(null), overTray = $state(false);
	let adding = $state(false), dlName = $state(''), dlTouched = $state<string | null>(null), dlTz = $state('AoE'), expanded = $state<string | null>(null), busy = $state(false);

	const anchor = $derived(moved ?? today);
	const dlAt = $derived(dlTouched ?? `${today}T23:59`);
	const grid = $derived.by(() => {
		if (mode === '2w') return weeksGrid(mondayOf(anchor), 2);
		const { start, weeks } = monthWeeks(anchor);
		return weeksGrid(start, weeks);
	});
	const first = $derived(grid[0][0]), last = $derived(grid[grid.length - 1][6]);
	const month = (date: string) => Number(date.slice(5, 7));
	const title = $derived(mode === '2w' ? `${month(first)}월 ${Number(first.slice(8))}일 – ${month(last) === month(first) ? '' : `${month(last)}월 `}${Number(last.slice(8))}일` : `${anchor.slice(0, 4)}년 ${month(anchor)}월`);
	const names = ['월', '화', '수', '목', '금', '토', '일'];
	const step = (dir: -1 | 1) => { moved = mode === '2w' ? addDays(anchor, 14 * dir) : (() => { const p = parseDate(anchor)!; const m = p.m + dir; return `${p.y + Math.floor((m - 1) / 12)}-${String(((m - 1 + 12) % 12) + 1).padStart(2, '0')}-01`; })(); };
	const dueOn = (date: string) => tickets.filter((t) => t.due === date);
	const deadlinesOn = (date: string) => deadlines.filter((d) => d.at.slice(0, 10) === date);
	const undated = $derived(tickets.filter((t) => !t.due && t.status !== 'done').slice(0, 14));
	const sprintsOf = (week: string[]) => sprints.filter((s) => s.start <= week[6] && s.end >= week[0]);
	const running = $derived(currentSprint(sprints, today));
	const swap = (saved: Ticket) => tickets.map((t) => (t.id === saved.id ? saved : t));

	async function setDue(id: string, due: string | null) {
		const t = tickets.find((x) => x.id === id);
		if (!t || t.due === due) return;
		const before = t.due, version = t.version;
		onupdate(tickets.map((x) => (x.id === id ? { ...x, due } : x)));
		try {
			const saved = await ticketsApi.patch(projectId, id, { due }, version);
			onupdate(swap(saved));
			const sp = saved.sprintId ? sprints.find((s) => s.id === saved.sprintId) : null;
			const outside = due && sp && (due < sp.start || due > sp.end);
			showProjectToast(due ? `${id} 마감을 ${shortDate(due)}로 ${before ? '옮겼어요' : '정했어요'}${outside ? ` · ${sp!.name} 기간 밖이에요` : ''}` : `${id} 마감을 지웠어요`, [{ label: '되돌리기', run: async () => { onupdate(swap(await ticketsApi.patch(projectId, id, { due: before }))); } }]);
		} catch (cause) {
			onupdate(tickets.map((x) => (x.id === id ? { ...x, due: before } : x)));
			showProjectToast(cause instanceof VersionConflict ? '다른 곳에서 바뀌었어요. 다시 불러와 주세요.' : cause instanceof Error ? cause.message : '저장하지 못했어요.');
		}
	}
	function drop(event: DragEvent, date: string | null) { event.preventDefault(); const id = dragId; dragId = null; over = null; overTray = false; if (id) void setDue(id, date); }

	async function addDeadline(event: SubmitEvent) {
		event.preventDefault();
		if (!dlName.trim() || busy) return;
		busy = true;
		try { const made = await ticketsApi.createDeadline(projectId, { name: dlName.trim(), at: dlAt, tz: dlTz }); ondeadlines([...deadlines, made].sort((a, b) => (a.at < b.at ? -1 : 1))); dlName = ''; adding = false; }
		catch (cause) { showProjectToast(cause instanceof Error ? cause.message : '마감을 추가하지 못했어요.'); }
		finally { busy = false; }
	}
	async function removeDeadline(d: Deadline) {
		if (!confirm(`마감 “${d.name}”을(를) 지울까요?`)) return;
		try { await ticketsApi.removeDeadline(projectId, d.id); ondeadlines(deadlines.filter((x) => x.id !== d.id)); } catch (cause) { showProjectToast(cause instanceof Error ? cause.message : '지우지 못했어요.'); }
	}
	const btn = 'h-7 rounded-lg border border-neutral-300 bg-white px-2.5 text-xs font-semibold';
</script>

<div class="flex flex-wrap items-center gap-2 pb-3">
	<button type="button" class={btn} aria-label="이전" onclick={() => step(-1)}>‹</button>
	<button type="button" class={btn} onclick={() => (moved = null)}>오늘</button>
	<button type="button" class={btn} aria-label="다음" onclick={() => step(1)}>›</button>
	<b class="text-sm">{title}</b>
	<span class="flex-1"></span>
	<span class="inline-flex rounded-lg bg-neutral-100 p-0.5" role="group" aria-label="보기">
		{#each [['2w', '2주'], ['month', '월']] as [value, label] (value)}<button type="button" aria-pressed={mode === value} class={['h-7 rounded-md px-2.5 text-xs font-semibold', mode === value ? 'bg-white shadow-sm' : 'text-neutral-500']} onclick={() => (mode = value as '2w' | 'month')}>{label}</button>{/each}
	</span>
	<button type="button" class={btn} onclick={() => (adding = !adding)}>＋ 마감</button>
	<a class={[btn, 'inline-flex items-center']} href={ticketsApi.icsHref(projectId)} download>.ics</a>
</div>

{#if adding}
	<form class="mb-3 flex flex-wrap items-end gap-2 rounded-xl border border-neutral-200 bg-white p-3" onsubmit={addDeadline}>
		<label class="flex flex-col gap-1 text-xs font-semibold text-neutral-500">이름<input bind:value={dlName} maxlength="120" required class="h-8 w-52 rounded-lg border border-neutral-300 px-2 text-sm font-normal text-neutral-900" /></label>
		<label class="flex flex-col gap-1 text-xs font-semibold text-neutral-500">날짜 · 시각<input type="datetime-local" value={dlAt} oninput={(e) => (dlTouched = e.currentTarget.value)} required class="h-8 rounded-lg border border-neutral-300 px-2 text-sm font-normal text-neutral-900" /></label>
		<label class="flex flex-col gap-1 text-xs font-semibold text-neutral-500">시간대<select bind:value={dlTz} class="h-8 rounded-lg border border-neutral-300 bg-white px-2 text-sm font-normal text-neutral-900"><option value="AoE">AoE (UTC−12)</option><option value="Asia/Seoul">Asia/Seoul</option><option value="UTC">UTC</option><option value="UTC-8">UTC−8</option><option value="UTC+1">UTC+1</option></select></label>
		<button type="submit" disabled={busy} class="h-8 rounded-lg bg-neutral-900 px-3 text-xs font-semibold text-white disabled:opacity-50">추가</button>
		<button type="button" class="h-8 rounded-lg px-2 text-xs" onclick={() => (adding = false)}>취소</button>
	</form>
{/if}

<div class="flex items-start gap-3">
	<div class="min-w-0 flex-1 overflow-x-auto">
		<div class="min-w-[640px] overflow-hidden rounded-xl border border-neutral-200 bg-white">
			<div class="grid grid-cols-7">{#each names as n (n)}<div class="border-b border-neutral-100 px-2 py-1.5 text-[11.5px] font-bold text-neutral-400">{n}</div>{/each}</div>
			{#each grid as week (week[0])}
				{#each sprintsOf(week) as s (s.id)}
					<div class={['border-b border-neutral-100 px-2.5 py-0.5 text-[11px] font-bold', s.closedAt ? 'bg-neutral-100 text-neutral-500' : 'bg-blue-50 text-blue-800']}>{s.name}{s.goal ? ` · ${s.goal}` : ''} <span class="font-medium opacity-70">{shortDate(s.start)}–{shortDate(s.end)}{s.closedAt ? ' · 끝남' : ''}</span></div>
				{/each}
				<div class="grid grid-cols-7">
					{#each week as date, i (date)}
						{@const items = dueOn(date)}
						<section aria-label={`${month(date)}월 ${Number(date.slice(8))}일`} class={['flex min-h-[104px] flex-col gap-0.5 border-b border-r border-neutral-100 p-1 transition-colors last:border-r-0', i >= 5 && 'bg-neutral-50', over === date && 'bg-blue-50 shadow-[inset_0_0_0_2px_#d7e2fa]', mode === 'month' && month(date) !== month(anchor) && 'opacity-60']} ondragover={(e) => { e.preventDefault(); over = date; }} ondragleave={() => { if (over === date) over = null; }} ondrop={(e) => drop(e, date)}>
							<span class="flex h-5 items-center px-0.5 text-[11.5px] font-semibold text-neutral-500">{#if date === today}<b class="rounded-full bg-neutral-900 px-1.5 text-white">{Number(date.slice(8))}</b>{:else}{Number(date.slice(8))}{/if}</span>
							{#each deadlinesOn(date) as d (d.id)}
								<span class="group flex items-center gap-1 truncate rounded-md bg-red-50 px-1.5 py-0.5 text-[11.5px] font-semibold text-red-700" title={`${d.name} ${d.at.slice(11)} ${d.tz}`}>⚑ <span class="truncate">{d.name} {d.at.slice(11)} {d.tz}</span><button type="button" class="invisible ml-auto text-red-400 group-hover:visible focus:visible" aria-label={`${d.name} 마감 지우기`} onclick={() => removeDeadline(d)}>✕</button></span>
							{/each}
							{#each expanded === date ? items : items.slice(0, 3) as t (t.id)}
								<button type="button" draggable="true" class={['block max-w-full cursor-grab truncate rounded-md px-1.5 py-0.5 text-left text-[11.5px] font-semibold', KIND_CLASS[t.kind], t.status === 'done' && 'line-through opacity-50']} title={`${t.id} ${t.title}`} ondragstart={(e) => { dragId = t.id; e.dataTransfer?.setData('text/plain', t.id); }} ondragend={() => { dragId = null; over = null; }} onclick={() => onopen(t.id)}>{t.title}</button>
							{/each}
							{#if items.length > 3 && expanded !== date}<button type="button" class="px-1.5 text-left text-[11px] font-semibold text-neutral-500" onclick={() => (expanded = date)}>+{items.length - 3}</button>{/if}
						</section>
					{/each}
				</div>
			{/each}
		</div>
	</div>
	<aside class={['hidden w-52 shrink-0 flex-col gap-1.5 rounded-xl border bg-white p-2.5 lg:flex', overTray ? 'border-blue-400 bg-blue-50' : 'border-neutral-200']} aria-label="마감 없는 티켓" ondragover={(e) => { e.preventDefault(); overTray = true; }} ondragleave={() => (overTray = false)} ondrop={(e) => drop(e, null)}>
		<span class="text-xs font-bold text-neutral-500">마감 없음</span><small class="text-[11px] text-neutral-400">날짜로 끌어 놓으면 마감이 생겨요</small>
		{#each undated as t (t.id)}<button type="button" draggable="true" class="block max-w-full cursor-grab truncate rounded-md bg-neutral-100 px-1.5 py-1 text-left text-[11.5px] font-semibold text-neutral-700" title={`${t.id} ${t.title}`} ondragstart={(e) => { dragId = t.id; e.dataTransfer?.setData('text/plain', t.id); }} ondragend={() => { dragId = null; overTray = false; }} onclick={() => onopen(t.id)}>{t.title}</button>{/each}
		{#if running}<small class="text-[11px] text-neutral-400">지금 스프린트: {running.name}</small>{/if}
	</aside>
</div>

<!-- Narrow screens: the same days as a list, starting today. -->
<div class="mt-3 flex flex-col gap-2 lg:hidden">
	{#each grid.flat().filter((d) => d >= today && (dueOn(d).length || deadlinesOn(d).length)) as date (date)}
		<div class="rounded-xl border border-neutral-200 bg-white p-2.5"><b class="text-xs text-neutral-500">{month(date)}/{Number(date.slice(8))} {names[weekday(date)]}</b>
			{#each deadlinesOn(date) as d (d.id)}<p class="mt-1 text-[12.5px] font-semibold text-red-700">⚑ {d.name} {d.at.slice(11)} {d.tz}</p>{/each}
			{#each dueOn(date) as t (t.id)}<button type="button" class="mt-1 block w-full truncate rounded-md px-1.5 py-1 text-left text-[12.5px] font-semibold {KIND_CLASS[t.kind]}" onclick={() => onopen(t.id)}>{t.id} {t.title}</button>{/each}</div>
	{/each}
</div>
