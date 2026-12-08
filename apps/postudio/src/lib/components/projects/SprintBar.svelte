<script lang="ts">
	import { showProjectToast } from '$lib/projects';
	import { currentSprint, nextSprintDraft, overdueSprint, shortDate, SprintOverlap, sprintProgress, ticketsApi, daysBetween, type Sprint, type Ticket } from '$lib/project-tickets';

	let { projectId, tickets, sprints, today, onchange }: {
		projectId: string; tickets: Ticket[]; sprints: Sprint[]; today: string; onchange: () => Promise<void> | void;
	} = $props();

	const running = $derived(currentSprint(sprints, today)), late = $derived(overdueSprint(sprints, today));
	let starting = $state(false), closing = $state(false), busy = $state(false), error = $state('');
	let draft = $state({ name: '', start: '', end: '', goal: '' }), carry = $state<'next' | 'backlog' | 'keep'>('next');
	const progress = $derived(running ? sprintProgress(tickets, running.id) : null);
	const lateProgress = $derived(late ? sprintProgress(tickets, late.id) : null);

	function openStart() { draft = { ...nextSprintDraft(sprints, today), goal: '' }; error = ''; starting = true; closing = false; }
	async function start(event: SubmitEvent) {
		event.preventDefault(); busy = true; error = '';
		try { await ticketsApi.createSprint(projectId, { name: draft.name, start: draft.start, end: draft.end, ...(draft.goal.trim() ? { goal: draft.goal.trim() } : {}) }); starting = false; await onchange(); }
		catch (cause) { error = cause instanceof SprintOverlap ? `${cause.withName}와 기간이 겹쳐요.` : cause instanceof Error ? cause.message : '스프린트를 만들지 못했어요.'; }
		finally { busy = false; }
	}
	async function close(sprint: Sprint) {
		busy = true; error = '';
		try {
			const result = await ticketsApi.closeSprint(projectId, sprint.id, carry);
			closing = false; await onchange();
			showProjectToast(`${sprint.name}을(를) 끝냈어요 · 완료 ${result.done}개${carry === 'keep' ? '' : ` · 미완료 ${result.carried}개를 ${carry === 'next' ? '다음 스프린트로 옮겼어요' : '백로그로 돌려보냈어요'}`}`);
		} catch (cause) { error = cause instanceof Error ? cause.message : '스프린트를 끝내지 못했어요.'; }
		finally { busy = false; }
	}
	const box = 'flex flex-wrap items-center gap-3 rounded-xl border px-3.5 py-2.5 text-[13px]';
</script>

{#if late}
	<div class={[box, 'border-amber-200 bg-amber-50']}>
		<b>{late.name}</b><span class="font-semibold text-amber-900">{daysBetween(late.end, today) === 1 ? '어제' : `${shortDate(late.end)}에`} 끝났어요 · 미완료 {lateProgress ? lateProgress.total - lateProgress.done : 0}개</span>
		<span class="flex-1"></span><button type="button" class="h-8 rounded-lg bg-neutral-900 px-3 text-xs font-semibold text-white" onclick={() => { closing = true; starting = false; error = ''; }}>스프린트 끝내기</button>
	</div>
{:else if running && progress}
	<div class={[box, 'border-neutral-200 bg-white']}>
		<b>{running.name}</b><span class="text-neutral-500">{shortDate(running.start)}–{shortDate(running.end)} · D-{Math.max(0, daysBetween(today, running.end))}</span>
		<span class="h-1 w-32 overflow-hidden rounded bg-neutral-200"><i class="block h-full bg-green-600" style:width={`${progress.total ? Math.round((progress.done / progress.total) * 100) : 0}%`}></i></span><b>{progress.done}/{progress.total}</b>
		<span class="flex-1"></span>
		<button type="button" class="h-8 rounded-lg border border-neutral-300 px-3 text-xs font-semibold" onclick={() => { closing = true; starting = false; error = ''; }}>스프린트 끝내기</button>
		<button type="button" class="h-8 rounded-lg border border-neutral-300 px-3 text-xs font-semibold" onclick={openStart}>＋ 스프린트</button>
	</div>
{:else}
	<div class={[box, 'border-neutral-200 bg-white text-neutral-500']}>진행 중인 스프린트가 없어요<span class="flex-1"></span><button type="button" class="h-8 rounded-lg border border-neutral-300 px-3 text-xs font-semibold text-neutral-900" onclick={openStart}>＋ 스프린트 시작</button></div>
{/if}

{#if starting}
	<form class="mt-2 flex flex-col gap-3 rounded-xl border border-neutral-200 bg-white p-4 sm:max-w-md" onsubmit={start}>
		<h3 class="text-base font-bold">스프린트 시작</h3>
		<label class="flex flex-col gap-1 text-xs font-semibold text-neutral-500">이름<input bind:value={draft.name} maxlength="80" required class="h-9 rounded-lg border border-neutral-300 px-2.5 text-sm font-normal text-neutral-900" /></label>
		<div class="grid grid-cols-2 gap-2.5">
			<label class="flex flex-col gap-1 text-xs font-semibold text-neutral-500">시작<input type="date" bind:value={draft.start} required class="h-9 rounded-lg border border-neutral-300 px-2 text-sm font-normal text-neutral-900" /></label>
			<label class="flex flex-col gap-1 text-xs font-semibold text-neutral-500">끝<input type="date" bind:value={draft.end} required class="h-9 rounded-lg border border-neutral-300 px-2 text-sm font-normal text-neutral-900" /></label>
		</div>
		<label class="flex flex-col gap-1 text-xs font-semibold text-neutral-500">목표 (선택)<input bind:value={draft.goal} maxlength="200" placeholder="이번 2주에 끝낼 한 가지" class="h-9 rounded-lg border border-neutral-300 px-2.5 text-sm font-normal text-neutral-900" /></label>
		{#if error}<p role="alert" class="text-xs text-red-700">{error}</p>{/if}
		<div class="flex justify-end gap-2"><button type="button" class="h-9 rounded-lg border border-neutral-300 px-3 text-xs font-semibold" onclick={() => (starting = false)}>취소</button><button type="submit" disabled={busy} class="h-9 rounded-lg bg-neutral-900 px-4 text-xs font-semibold text-white disabled:opacity-50">시작</button></div>
	</form>
{/if}

{#if closing && (late ?? running)}
	{@const sprint = (late ?? running)!}
	{@const p = sprintProgress(tickets, sprint.id)}
	<div class="mt-2 flex flex-col gap-3 rounded-xl border border-neutral-200 bg-white p-4 sm:max-w-md" role="group" aria-label={`${sprint.name} 끝내기`}>
		<h3 class="text-base font-bold">{sprint.name} 끝내기</h3>
		<p class="text-[13px] text-neutral-600">완료 {p.done}개 · 미완료 {p.total - p.done}개. 미완료 티켓을 어떻게 할까요?</p>
		{#each [['next', '다음 스프린트로 옮기기', '기간이 바로 이어지는 다음 스프린트가 있어야 해요'], ['backlog', '백로그로 돌려보내기', '스프린트 없는 티켓이 돼요'], ['keep', '그대로 두기', '끝난 스프린트에 남겨요(기록용)']] as [value, label, hint] (value)}
			<label class={['flex cursor-pointer gap-2.5 rounded-[10px] border p-2.5 text-[13px]', carry === value ? 'border-neutral-900 bg-neutral-50' : 'border-neutral-200']}><input type="radio" name="carry" {value} checked={carry === value} onchange={() => (carry = value as typeof carry)} class="mt-0.5 accent-neutral-900" /><span>{label}<small class="block text-xs text-neutral-500">{hint}</small></span></label>
		{/each}
		{#if error}<p role="alert" class="text-xs text-red-700">{error}</p>{/if}
		<div class="flex justify-end gap-2"><button type="button" class="h-9 rounded-lg border border-neutral-300 px-3 text-xs font-semibold" onclick={() => (closing = false)}>취소</button><button type="button" disabled={busy} class="h-9 rounded-lg bg-neutral-900 px-4 text-xs font-semibold text-white disabled:opacity-50" onclick={() => close(sprint)}>끝내기</button></div>
	</div>
{/if}
