<script lang="ts">
	import { goto } from '$app/navigation';
	import { onDestroy } from 'svelte';
	import { postJson } from '$lib/api';
	import { chatTextFilesStore, parseCreatedChat, setChatDraft, setChatTextFiles } from '$lib/chats';
	import { evidenceHref, showProjectToast, type Project } from '$lib/projects';
	import {
		DUE_CLASS, dueLabel, dueState, KIND_LABEL, KINDS, shortDate, STATUS_DOT, STATUS_LABEL, STATUSES, stashChatLink, ticketsApi, VersionConflict,
		type ActivityItem, type ChatDraft, type Sprint, type Ticket, type TicketPatch, type TicketStatus
	} from '$lib/project-tickets';

	let { project, ticket, sprints, today, onupdate, onremove, onclose, onnav }: {
		project: Project; ticket: Ticket; sprints: Sprint[]; today: string;
		onupdate: (next: Ticket) => void; onremove: (id: string) => void; onclose: () => void; onnav: (delta: number) => void;
	} = $props();

	let titleDraft = $state(''), bodyDraft = $state(''), editingBody = $state(false), newCheck = $state('');
	let saving = $state<'idle' | 'saving' | 'saved'>('idle'), conflict = $state(false), menuOpen = $state(false), pickEvidence = $state('');
	let activity = $state.raw<ActivityItem[]>([]), starting = $state(false), draftOpen = $state(false), off = $state<string[]>([]);
	let timer: ReturnType<typeof setTimeout> | undefined, savedTimer: ReturnType<typeof setTimeout> | undefined, root: HTMLElement | undefined;

	// A different ticket (or a newer version from elsewhere) resets what is being edited.
	let shownId = '';
	$effect(() => {
		if (ticket.id !== shownId) { shownId = ticket.id; titleDraft = ticket.title; bodyDraft = ticket.body; editingBody = false; draftOpen = false; off = []; conflict = false; void loadActivity(); queueMicrotask(() => root?.querySelector<HTMLElement>('textarea')?.focus()); }
		else if (!timer) { titleDraft = ticket.title; if (!editingBody) bodyDraft = ticket.body; }
	});
	async function loadActivity() { try { activity = (await ticketsApi.activity(project.id)).filter((a) => a.ticketId === ticket.id).slice(0, 8); } catch { activity = []; } }
	onDestroy(() => { clearTimeout(timer); clearTimeout(savedTimer); });

	async function save(patch: TicketPatch) {
		saving = 'saving';
		try {
			const saved = await ticketsApi.patch(project.id, ticket.id, patch, ticket.version);
			onupdate(saved); saving = 'saved'; conflict = false;
			clearTimeout(savedTimer); savedTimer = setTimeout(() => (saving = 'idle'), 1000);
			void loadActivity();
		} catch (cause) {
			saving = 'idle';
			if (cause instanceof VersionConflict) { conflict = true; onupdate(cause.current); }
			else showProjectToast(cause instanceof Error ? cause.message : '저장하지 못했어요.');
		}
	}
	function typeTitle() { clearTimeout(timer); timer = setTimeout(() => { timer = undefined; const title = titleDraft.trim(); if (title && title !== ticket.title) void save({ title }); }, 500); }
	async function setStatus(status: TicketStatus) {
		if (status === ticket.status) return;
		saving = 'saving';
		try { onupdate(await ticketsApi.move(project.id, ticket.id, { status }, ticket.version)); saving = 'saved'; void loadActivity(); savedTimer = setTimeout(() => (saving = 'idle'), 1000); }
		catch (cause) { saving = 'idle'; if (cause instanceof VersionConflict) { conflict = true; onupdate(cause.current); } else showProjectToast(cause instanceof Error ? cause.message : '저장하지 못했어요.'); }
	}
	const saveBody = () => { editingBody = false; if (bodyDraft !== ticket.body) void save({ body: bodyDraft }); };
	const checks = () => ticket.checklist.map((c) => ({ id: c.id, text: c.text, done: c.done }));
	const toggleCheck = (id: string) => void save({ checklist: checks().map((c) => (c.id === id ? { ...c, done: !c.done } : c)) });
	function addCheck(event: SubmitEvent) { event.preventDefault(); const text = newCheck.trim(); if (!text) return; newCheck = ''; void save({ checklist: [...checks(), { text, done: false }] }); }
	const dropCheck = (id: string) => void save({ checklist: checks().filter((c) => c.id !== id) });

	const linked = $derived(project.evidence.filter((e) => ticket.evidenceIds.includes(e.id)));
	const linkable = $derived(project.evidence.filter((e) => !ticket.evidenceIds.includes(e.id)));
	async function link(id: string) { pickEvidence = ''; if (!id) return; try { onupdate(await ticketsApi.link(project.id, ticket.id, id)); } catch (cause) { showProjectToast(cause instanceof Error ? cause.message : '연결하지 못했어요.'); } }
	async function unlink(id: string) {
		try { onupdate(await ticketsApi.unlink(project.id, ticket.id, id)); showProjectToast('연결을 끊었어요 · 참고자료는 그대로예요', [{ label: '되돌리기', run: async () => { onupdate(await ticketsApi.link(project.id, ticket.id, id)); } }]); }
		catch (cause) { showProjectToast(cause instanceof Error ? cause.message : '연결을 끊지 못했어요.'); }
	}
	async function remove() {
		menuOpen = false;
		if (!confirm(`${ticket.id} “${ticket.title}”을(를) 지울까요? 참고자료와 채팅은 남고 연결만 사라져요.`)) return;
		try { await ticketsApi.remove(project.id, ticket.id); onremove(ticket.id); } catch (cause) { showProjectToast(cause instanceof Error ? cause.message : '지우지 못했어요.'); }
	}

	// What a new chat would start with: the project, this ticket, and each linked quote. Nothing is sent until the first message.
	const contextItems = $derived([
		{ key: 'project', label: `📁 ${project.name}` }, { key: 'ticket', label: `🎫 ${ticket.id} ${ticket.title}` },
		...linked.map((e) => ({ key: `evidence:${e.id}`, label: `❝ ${e.paper.title.split(':')[0].slice(0, 40)}${e.page ? ` p.${e.page}` : ''}` }))
	]);
	async function startChat() {
		starting = true;
		try {
			const draft: ChatDraft = await ticketsApi.chatDraft(project.id, ticket.id, contextItems.map((i) => i.key).filter((k) => !off.includes(k)));
			const chat = parseCreatedChat(await postJson<unknown>('/api/chats', {}));
			setChatTextFiles(chat.chatId, [...chatTextFilesStoreValue(chat.chatId), ...draft.files]);
			setChatDraft(chat.chatId, draft.prompt);
			stashChatLink(chat.chatId, project.id, ticket.id);
			await goto(`/c/${encodeURIComponent(chat.chatId)}`);
		} catch (cause) { showProjectToast(cause instanceof Error ? cause.message : '채팅을 열지 못했어요.'); }
		finally { starting = false; }
	}
	function chatTextFilesStoreValue(chatId: string) { let value: { name: string; text: string }[] = []; chatTextFilesStore(chatId).subscribe((v) => (value = v))(); return value; }

	const KIND_PLACEHOLDER = '설명을 적어 두세요.';
	const label = 'text-xs font-bold text-neutral-500';
	function keydown(event: KeyboardEvent) {
		if (event.key === 'Escape') { onclose(); return; }
		const typing = (event.target as HTMLElement).closest('input, textarea, select');
		if (typing) return;
		if (event.key === 'j') onnav(1);
		if (event.key === 'k') onnav(-1);
	}
</script>

<svelte:window onkeydown={keydown} />
<div bind:this={root} role="dialog" aria-label={`티켓 ${ticket.id}`} class="absolute inset-y-0 right-0 z-30 flex w-full max-w-[460px] flex-col border-l border-neutral-200 bg-white shadow-[-12px_0_32px_rgba(20,20,30,.12)]">
	<div class="flex h-12 shrink-0 items-center gap-1.5 border-b border-neutral-100 pl-4 pr-2">
		<span class="font-mono text-xs text-neutral-500">{ticket.id}</span>
		{#if ticket.sprintId}<span class="text-xs text-neutral-400">· {sprints.find((s) => s.id === ticket.sprintId)?.name ?? ''}</span>{/if}
		<span class="flex-1 text-right text-xs text-neutral-400" role="status">{saving === 'saving' ? '저장 중…' : saving === 'saved' ? '저장됨' : ''}</span>
		<button type="button" class="size-8 rounded-lg text-neutral-600 hover:bg-neutral-100" aria-label="이전 티켓" title="이전 티켓  K" onclick={() => onnav(-1)}>↑</button>
		<button type="button" class="size-8 rounded-lg text-neutral-600 hover:bg-neutral-100" aria-label="다음 티켓" title="다음 티켓  J" onclick={() => onnav(1)}>↓</button>
		<div class="relative">
			<button type="button" class="size-8 rounded-lg text-neutral-600 hover:bg-neutral-100" aria-label="더 보기" aria-haspopup="menu" aria-expanded={menuOpen} onclick={() => (menuOpen = !menuOpen)}>⋯</button>
			{#if menuOpen}<div role="menu" class="absolute right-0 top-9 z-10 w-36 rounded-xl border border-neutral-200 bg-white p-1 shadow-lg"><button type="button" role="menuitem" class="h-9 w-full rounded-lg px-3 text-left text-sm text-red-700 hover:bg-neutral-100" onclick={remove}>티켓 지우기</button></div>{/if}
		</div>
		<button type="button" class="size-8 rounded-lg text-neutral-600 hover:bg-neutral-100" aria-label="닫기" title="닫기  Esc" onclick={onclose}>✕</button>
	</div>

	<div class="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto px-[18px] pb-6 pt-4">
		{#if conflict}<p role="alert" class="rounded-lg border border-amber-200 bg-amber-50 px-3 py-2 text-[13px] text-amber-900">다른 곳에서 바뀌었어요. 최신 내용으로 바꿔 놓았으니 다시 한 번 확인해 주세요.</p>{/if}
		<textarea rows="1" aria-label="티켓 제목" bind:value={titleDraft} oninput={typeTitle} class="w-full resize-none rounded-lg border-0 px-1.5 py-1 text-[19px] font-bold leading-snug outline-none hover:bg-neutral-50 focus:ring-2 focus:ring-blue-200"></textarea>

		<dl class="grid grid-cols-[76px_1fr] items-center gap-x-3 gap-y-2 text-[13px]">
			<dt class={label}>상태</dt>
			<dd class="flex"><span class="inline-flex rounded-[9px] bg-neutral-100 p-0.5" role="group" aria-label="상태">
				{#each STATUSES as s (s)}<button type="button" aria-pressed={ticket.status === s} class={['inline-flex h-[26px] items-center gap-1.5 rounded-[7px] px-2 text-xs font-semibold', ticket.status === s ? 'bg-white text-neutral-900 shadow-sm' : 'text-neutral-500']} onclick={() => setStatus(s)}><i class="size-[7px] rounded-full" style:background={STATUS_DOT[s]}></i>{STATUS_LABEL[s]}</button>{/each}
			</span></dd>
			<dt class={label}>종류</dt>
			<dd><select aria-label="종류" value={ticket.kind} class="h-8 rounded-lg border border-neutral-200 bg-white px-2 text-[13px]" onchange={(e) => save({ kind: e.currentTarget.value as (typeof KINDS)[number] })}>{#each KINDS as k (k)}<option value={k}>{KIND_LABEL[k]}</option>{/each}</select></dd>
			<dt class={label}>마감</dt>
			<dd class="flex items-center gap-2">
				<input type="date" aria-label="마감" value={ticket.due ?? ''} min="2000-01-01" max="2100-12-31" class="h-8 rounded-lg border border-neutral-200 px-2 text-[13px]" onchange={(e) => save({ due: e.currentTarget.value || null })} />
				{#if ticket.due}<span class={['text-xs', DUE_CLASS[dueState(ticket.due, ticket.status, today)]]}>{dueLabel(ticket.due, ticket.status, today)}</span>{/if}
			</dd>
			<dt class={label}>스프린트</dt>
			<dd><select aria-label="스프린트" value={ticket.sprintId ?? ''} class="h-8 max-w-full rounded-lg border border-neutral-200 bg-white px-2 text-[13px]" onchange={(e) => save({ sprintId: e.currentTarget.value || null })}>
				<option value="">백로그 (없음)</option>{#each sprints as s (s.id)}<option value={s.id}>{s.name} · {shortDate(s.start)}–{shortDate(s.end)}{s.closedAt ? ' (끝남)' : ''}</option>{/each}</select></dd>
			<dt class={label}>주장</dt>
			<dd><select aria-label="주장" value={ticket.claimId ?? ''} class="h-8 max-w-full rounded-lg border border-neutral-200 bg-white px-2 text-[13px]" onchange={(e) => save({ claimId: e.currentTarget.value || null })}>
				<option value="">연결 안 함</option>{#each project.claims as c (c.id)}<option value={c.id}>{c.title}</option>{/each}</select></dd>
		</dl>

		<section class="flex flex-col gap-2" aria-label="설명">
			<h3 class={label}>설명</h3>
			{#if editingBody}
				<textarea aria-label="설명 편집" rows="6" bind:value={bodyDraft} onblur={saveBody} class="min-h-28 w-full rounded-lg border border-blue-200 p-2 font-mono text-[12.5px] leading-relaxed outline-none"></textarea>
			{:else}
				<button type="button" class="whitespace-pre-wrap rounded-lg px-2.5 py-2 text-left text-[13.5px] leading-relaxed text-neutral-700 hover:bg-neutral-50" onclick={() => (editingBody = true)}>{ticket.body.trim() ? ticket.body : KIND_PLACEHOLDER}</button>
			{/if}
		</section>

		<section class="flex flex-col gap-2" aria-label="할 일">
			<h3 class={label}>할 일 {#if ticket.checklist.length}<span class="font-medium text-neutral-400">{ticket.checklist.filter((c) => c.done).length}/{ticket.checklist.length}</span>{/if}</h3>
			{#if ticket.checklist.length}<div class="h-1 overflow-hidden rounded bg-neutral-200"><i class="block h-full bg-green-600" style:width={`${Math.round((ticket.checklist.filter((c) => c.done).length / ticket.checklist.length) * 100)}%`}></i></div>{/if}
			<ul class="flex flex-col">
				{#each ticket.checklist as c (c.id)}
					<li class="group flex min-h-8 items-center gap-2 rounded-md px-1.5 hover:bg-neutral-50">
						<input type="checkbox" checked={c.done} aria-label={c.text} class="size-4 accent-green-600" onchange={() => toggleCheck(c.id)} />
						<span class={['flex-1 text-[13.5px]', c.done && 'text-neutral-400 line-through']}>{c.text}</span>
						<button type="button" class="invisible size-6 rounded text-neutral-400 hover:bg-neutral-200 group-hover:visible group-focus-within:visible" aria-label={`${c.text} 지우기`} onclick={() => dropCheck(c.id)}>✕</button>
					</li>
				{/each}
			</ul>
			<form onsubmit={addCheck}><input bind:value={newCheck} aria-label="할 일 추가" placeholder="＋ 할 일 추가 (Enter)" maxlength="200" class="w-full rounded-lg px-2 py-1.5 text-[13.5px] outline-none focus:bg-neutral-50" /></form>
		</section>

		<section class="flex flex-col gap-2" aria-label="참고자료">
			<h3 class={['flex items-center', label]}>참고자료 {linked.length}
				{#if linkable.length}<span class="ml-auto"><label class="sr-only" for="link-evidence">참고자료 연결</label>
					<select id="link-evidence" bind:value={pickEvidence} onchange={() => link(pickEvidence)} class="h-7 max-w-52 rounded-lg border border-neutral-200 bg-white px-1.5 text-xs font-semibold text-blue-700"><option value="">＋ 연결</option>{#each linkable as e (e.id)}<option value={e.id}>{e.paper.title.split(':')[0].slice(0, 30)}{e.page ? ` p.${e.page}` : ''} · {(e.quote ?? '').slice(0, 24)}</option>{/each}</select></span>{/if}
			</h3>
			{#each linked as e (e.id)}
				{@const href = evidenceHref(project.id, e)}
				<div class="flex flex-col gap-1.5 rounded-[10px] border border-neutral-100 p-2.5">
					{#if e.quote}<q class="line-clamp-2 border-l-[3px] border-amber-500 pl-2 font-serif text-[13px] leading-snug">{e.quote}</q>{/if}
					<div class="flex items-center gap-1.5 text-[11.5px] text-neutral-500"><span class="min-w-0 truncate">{e.paper.title.split(':')[0]}</span>{#if e.page}<span class="font-mono text-blue-700">p.{e.page}</span>{/if}
						<span class="ml-auto flex shrink-0 gap-0.5">{#if href}<a class="rounded-md px-2 py-1 font-semibold text-neutral-700 hover:bg-neutral-100" {href}>논문 열기</a>{/if}<button type="button" class="rounded-md px-2 py-1 hover:bg-neutral-100" aria-label="연결 끊기" title="연결 끊기 (참고자료는 남아요)" onclick={() => unlink(e.id)}>✕</button></span></div>
				</div>
			{:else}<p class="text-[12.5px] text-neutral-400">연결한 참고자료가 없어요.</p>{/each}
		</section>

		<section class="flex flex-col gap-2" aria-label="채팅">
			<h3 class={label}>채팅 {ticket.chatIds.length}</h3>
			{#each ticket.chatIds as chatId (chatId)}<a class="flex items-center gap-2 rounded-[10px] border border-neutral-100 px-3 py-2 text-[13px] font-semibold hover:border-neutral-300" href={`/c/${encodeURIComponent(chatId)}`}>💬 채팅 {chatId.slice(0, 6)}… <span class="ml-auto text-xs text-blue-700">열기 →</span></a>{/each}
			{#if draftOpen}
				<div class="flex flex-col gap-2 rounded-xl border border-blue-200 bg-blue-50 p-3">
					<span class="text-[12.5px] font-bold text-blue-800">새 채팅에 붙일 맥락</span>
					<div class="flex flex-wrap gap-1.5">
						{#each contextItems as item (item.key)}<span class={['inline-flex h-7 max-w-full items-center gap-1 rounded-full border border-blue-200 bg-white pl-2.5 pr-1 text-xs font-semibold', off.includes(item.key) && 'line-through opacity-45']}><span class="max-w-56 truncate">{item.label}</span><button type="button" class="size-5 rounded-full text-neutral-500" aria-label={off.includes(item.key) ? '다시 넣기' : '빼기'} onclick={() => (off = off.includes(item.key) ? off.filter((k) => k !== item.key) : [...off, item.key])}>{off.includes(item.key) ? '↺' : '×'}</button></span>{/each}
					</div>
					<span class="text-xs text-neutral-600">참고자료는 인용문과 쪽만 붙고, 논문 전문은 채팅이 필요할 때 읽어요. 첫 메시지를 보내기 전에는 아무것도 전송되지 않아요.</span>
					<div class="flex gap-1.5"><button type="button" disabled={starting} class="h-8 rounded-lg bg-neutral-900 px-3 text-xs font-semibold text-white disabled:opacity-50" onclick={startChat}>{starting ? '여는 중…' : '채팅 열기'}</button><button type="button" class="h-8 rounded-lg border border-neutral-300 bg-white px-3 text-xs font-semibold" onclick={() => (draftOpen = false)}>취소</button></div>
				</div>
			{/if}
		</section>

		<section class="flex flex-col gap-2" aria-label="활동">
			<h3 class={label}>활동</h3>
			<ul class="ml-1 flex flex-col gap-1.5 border-l-[1.5px] border-neutral-200 pl-3">
				{#each activity as a (a.id)}<li class="text-xs text-neutral-500">{a.kind === 'status' ? `상태 ${a.detail.split('→').map((s) => STATUS_LABEL[s as TicketStatus] ?? s).join(' → ')}` : a.kind === 'created' ? '만듦' : a.kind === 'due' ? `마감 ${a.detail}` : a.kind === 'link' ? '참고자료 연결' : a.kind === 'unlink' ? '참고자료 연결 끊음' : a.kind === 'chat' ? '채팅 연결' : a.kind === 'sprint' ? `스프린트 ${a.detail}` : '수정'}<time class="ml-1.5 text-neutral-400">{new Date(a.at).toLocaleString('ko-KR', { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' })}</time></li>{/each}
			</ul>
		</section>
	</div>

	<div class="flex shrink-0 gap-2 border-t border-neutral-100 bg-white px-3.5 py-2.5">
		<button type="button" class="h-9 flex-1 rounded-lg bg-neutral-900 text-[12.5px] font-semibold text-white" onclick={() => (draftOpen = true)}>💬 이 티켓으로 채팅 시작</button>
		<button type="button" class="h-9 flex-1 rounded-lg border border-neutral-300 text-[12.5px] font-semibold" onclick={() => setStatus(ticket.status === 'done' ? 'doing' : 'done')}>{ticket.status === 'done' ? '다시 열기' : '✓ 완료로 표시'}</button>
	</div>
</div>
