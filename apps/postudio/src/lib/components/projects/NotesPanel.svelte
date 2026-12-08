<script lang="ts">
	import { goto } from '$app/navigation';
	import { onMount } from 'svelte';
	import { postJson } from '$lib/api';
	import { chatTextFilesStore, parseCreatedChat, setChatDraft, setChatTextFiles } from '$lib/chats';
	import { evidenceHref, showProjectToast, type Project } from '$lib/projects';
	import { stashChatLink, STATUS_LABEL, type Ticket } from '$lib/project-tickets';
	import {
		canEditText, groupOf, isGone, label as noteLabel, MEMORY_LABELS, MEMORY_MAX, memoryApi, NOTE_GROUP_LABEL, NOTE_KIND_CLASS, NOTE_KIND_HINT, NOTE_KIND_LABEL, NOTE_KIND_SHORT, NOTE_KINDS,
		NOTE_STATUS_DOT, NOTE_STATUS_LABEL, NOTE_STATUSES, noteCounts, NoteConflict, notesApi, type LinkRow, type MemoryLine, type Note, type NoteChatDraft, type NoteGroup, type NoteKind, type NoteLink
	} from '$lib/project-notes';

	let { project, tickets, onticket, ontickets }: { project: Project; tickets: Ticket[]; onticket: (id: string) => void; ontickets: () => void } = $props();

	let notes = $state.raw<Note[]>([]), memory = $state.raw<MemoryLine[]>([]), filter = $state<NoteKind | 'all'>('all'), withGone = $state(false), selectedId = $state<string | null>(null);
	let loadError = $state(''), busy = $state(false), conflict = $state(false), saved = $state<'idle' | 'saving' | 'saved'>('idle');
	let capText = $state(''), capKind = $state<NoteKind>('idea'), newId = $state<string | null>(null);
	let memText = $state(''), memLabel = $state<string>('셋업'), memHistory = $state<{ action: string; label: string; text: string; at: number }[] | null>(null);
	let titleDraft = $state(''), bodyDraft = $state(''), answerDraft = $state(''), linkPick = $state('');
	let linksOut = $state.raw<LinkRow[]>([]), linksIn = $state.raw<LinkRow[]>([]), trail = $state.raw<{ kind: string; ref: string; how: string }[]>([]);
	let superseding = $state(false), supTitle = $state(''), supBody = $state('');
	let chatOpen = $state(false), draft = $state.raw<NoteChatDraft | null>(null), off = $state<string[]>([]), starting = $state(false);
	let timer: ReturnType<typeof setTimeout> | undefined, savedTimer: ReturnType<typeof setTimeout> | undefined;

	const counts = $derived(noteCounts(notes));
	const selected = $derived(notes.find((n) => n.id === selectedId) ?? null);
	const visible = $derived(notes.filter((n) => (filter === 'all' || n.kind === filter) && (withGone || !isGone(n))));
	const groups = $derived((['now', 'seed', 'decision', 'done'] as NoteGroup[]).map((g) => ({ key: g, list: visible.filter((n) => groupOf(n) === g) })).filter((g) => g.list.length));
	const lookup = $derived({
		claims: Object.fromEntries(project.claims.map((c) => [c.id, c.title])),
		evidence: Object.fromEntries(project.evidence.map((e) => [e.id, `${e.paper.title.split(':')[0].slice(0, 28)}${e.page ? ` p.${e.page}` : ''}`]))
	});
	const ticketOf = (id: string | null) => (id ? tickets.find((t) => t.id === id) : undefined);
	const noteOf = (id: string | null) => (id ? notes.find((n) => n.id === id) : undefined);
	const fail = (cause: unknown, fallback: string) => showProjectToast(cause instanceof Error ? cause.message : fallback);

	async function load() {
		try { [notes, memory] = await Promise.all([notesApi.list(project.id), memoryApi.list(project.id)]); loadError = ''; }
		catch (cause) { loadError = cause instanceof Error ? cause.message : '노트를 불러오지 못했어요.'; }
	}
	onMount(() => void load());

	// What the selected note points at, what points at it, and where it came from.
	async function loadConnections(id: string) {
		try {
			const [links, route] = await Promise.all([notesApi.links(project.id, id), notesApi.trace(project.id, id)]);
			if (selectedId !== id) return;
			linksOut = links.out; linksIn = links.in; trail = route.path;
		} catch { linksOut = []; linksIn = []; trail = []; }
	}
	let shownKey = '';
	$effect(() => {
		const note = selected;
		if (!note) { shownKey = ''; return; }
		const key = `${note.id}:${note.version}`;
		if (key === shownKey) return;
		const changedNote = !shownKey.startsWith(`${note.id}:`);
		shownKey = key;
		titleDraft = note.title; bodyDraft = note.body; answerDraft = note.answer ?? '';
		if (changedNote) { conflict = false; linkPick = ''; superseding = false; chatOpen = false; off = []; }
		void loadConnections(note.id);
	});

	const upsert = (note: Note) => { notes = notes.some((n) => n.id === note.id) ? notes.map((n) => (n.id === note.id ? note : n)) : [note, ...notes]; };

	// ---- memory ----
	async function addMemory(event: SubmitEvent) {
		event.preventDefault();
		if (!memText.trim() || busy) return;
		busy = true;
		try { const line = await memoryApi.add(project.id, { label: memLabel, text: memText.trim() }); memory = [...memory, line]; memText = ''; memHistory = null; }
		catch (cause) { fail(cause, '메모리에 추가하지 못했어요.'); } finally { busy = false; }
	}
	async function removeMemory(line: MemoryLine) {
		try { await memoryApi.remove(project.id, line.id); memory = memory.filter((l) => l.id !== line.id); memHistory = null; showProjectToast('메모리에서 지웠어요 · 기록에 남아요', [{ label: '되돌리기', run: async () => { memory = [...memory, await memoryApi.add(project.id, { label: line.label, text: line.text })]; } }]); }
		catch (cause) { fail(cause, '지우지 못했어요.'); }
	}
	// A chat of its own for keeping the memory current, one per project; the model sees every line with its id.
	let openingMemoryChat = $state(false);
	async function memoryChat() {
		if (openingMemoryChat) return;
		openingMemoryChat = true;
		try {
			const existing = await fetch(`/api/projects/${encodeURIComponent(project.id)}/memory/chat`, { cache: 'no-store' }).then((r) => (r.ok ? r.json() : { chatId: null })) as { chatId: string | null };
			if (existing.chatId) { await goto(`/c/${encodeURIComponent(existing.chatId)}`); return; }
			const chat = parseCreatedChat(await postJson<unknown>('/api/chats', {}));
			const linked = await fetch(`/api/chats/${encodeURIComponent(chat.chatId)}/project`, { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ projectId: project.id, purpose: 'memory' }) });
			if (!linked.ok) throw new Error('메모리 채팅을 만들지 못했어요.');
			setChatDraft(chat.chatId, memory.length ? '프로젝트 메모리를 같이 정리하자. 지금 줄들을 보고 오래됐거나 겹치는 건 없는지, 빠진 사실은 없는지 짚어 줘.' : '이 프로젝트의 메모리를 같이 채우자. 셋업, 데이터, 제약, 용어를 하나씩 물어봐 줘.');
			await goto(`/c/${encodeURIComponent(chat.chatId)}`);
		} catch (cause) { fail(cause, '메모리 채팅을 열지 못했어요.'); } finally { openingMemoryChat = false; }
	}
	async function toggleHistory() { if (memHistory) { memHistory = null; return; } try { memHistory = await memoryApi.history(project.id); } catch (cause) { fail(cause, '기록을 불러오지 못했어요.'); } }

	// ---- quick capture and notes ----
	async function capture() {
		const lines = capText.trim().split('\n');
		const title = lines[0]?.trim();
		if (!title || busy) return;
		busy = true;
		try {
			const made = await notesApi.create(project.id, { kind: capKind, title: title.slice(0, 200), ...(lines.length > 1 ? { body: lines.slice(1).join('\n').trim() } : {}), origin: { kind: 'quick' } });
			upsert(made); capText = ''; selectedId = made.id; newId = made.id; filter = 'all'; setTimeout(() => (newId = null), 1300);
		} catch (cause) { fail(cause, '노트를 만들지 못했어요.'); } finally { busy = false; }
	}
	async function save(patch: { title?: string; body?: string; status?: string; answer?: string; links?: NoteLink[] }) {
		if (!selected) return;
		saved = 'saving';
		try { upsert(await notesApi.patch(project.id, selected.id, patch, selected.version)); conflict = false; saved = 'saved'; clearTimeout(savedTimer); savedTimer = setTimeout(() => (saved = 'idle'), 1000); }
		catch (cause) { saved = 'idle'; if (cause instanceof NoteConflict) { conflict = true; upsert(cause.current); } else fail(cause, '저장하지 못했어요.'); }
	}
	function typing() {
		clearTimeout(timer);
		timer = setTimeout(() => {
			if (!selected || !canEditText(selected)) return;
			const patch: { title?: string; body?: string } = {};
			if (titleDraft.trim() && titleDraft.trim() !== selected.title) patch.title = titleDraft.trim();
			if (bodyDraft !== selected.body) patch.body = bodyDraft;
			if (Object.keys(patch).length) void save(patch);
		}, 600);
	}
	const setStatus = (status: string) => { if (selected && status !== selected.status) void save({ status, ...(status === 'answered' && answerDraft.trim() ? { answer: answerDraft.trim() } : {}) }); };
	const saveAnswer = () => { if (selected?.kind === 'question' && answerDraft.trim() !== (selected.answer ?? '')) void save({ answer: answerDraft.trim() }); };
	const dropLink = (link: LinkRow) => { if (selected) void save({ links: selected.links.filter((l) => !(l.kind === link.kind && l.ref === link.ref)) }); };
	function addLink() {
		const [kind, ref] = linkPick.split('|') as [NoteLink['kind'], string];
		linkPick = '';
		if (!selected || !kind || !ref || selected.links.some((l) => l.kind === kind && l.ref === ref)) return;
		void save({ links: [...selected.links, { kind, ref }] });
	}
	async function promote() {
		if (!selected || busy) return;
		busy = true;
		try { const result = await notesApi.promote(project.id, selected.id); upsert(result.note); ontickets(); showProjectToast(`${result.ticket.id} 티켓을 만들었어요 · 노트와 근거가 함께 붙었어요`, [{ label: '열기', run: () => onticket(result.ticket.id) }]); }
		catch (cause) { fail(cause, '티켓을 만들지 못했어요.'); } finally { busy = false; }
	}
	async function supersede(event: SubmitEvent) {
		event.preventDefault();
		if (!selected || !supTitle.trim() || busy) return;
		busy = true;
		try { const result = await notesApi.supersede(project.id, selected.id, { title: supTitle.trim(), ...(supBody.trim() ? { body: supBody } : {}) }); upsert(result.superseded); upsert(result.note); selectedId = result.note.id; superseding = false; supTitle = ''; supBody = ''; showProjectToast(`결정 #${result.note.no}을 만들었어요 · #${result.superseded.no}은 대체됨으로 남았어요`); }
		catch (cause) { fail(cause, '새 결정을 만들지 못했어요.'); } finally { busy = false; }
	}
	async function remove() {
		if (!selected || !confirm(`${noteLabel(selected)} “${selected.title}” 노트를 지울까요?${selected.kind === 'decision' ? '\n(결정은 기록이에요. 바뀐 거라면 지우지 말고 [새 결정으로 바꾸기]를 쓰는 게 좋아요.)' : ''}`)) return;
		try { await notesApi.remove(project.id, selected.id); await load(); selectedId = null; } catch (cause) { fail(cause, '지우지 못했어요.'); }
	}

	// ---- a new chat that starts from this note ----
	const contextKeys = $derived(draft ? draft.chips.map((c) => c.key) : []);
	async function openChat() {
		if (!selected) return;
		chatOpen = true; off = [];
		try { draft = await notesApi.chatDraft(project.id, selected.id, []); } catch (cause) { fail(cause, '맥락을 만들지 못했어요.'); chatOpen = false; }
	}
	async function startChat() {
		if (!selected) return;
		starting = true;
		try {
			const final = await notesApi.chatDraft(project.id, selected.id, contextKeys.filter((k) => !off.includes(k)));
			const chat = parseCreatedChat(await postJson<unknown>('/api/chats', {}));
			let existing: { name: string; text: string }[] = [];
			chatTextFilesStore(chat.chatId).subscribe((v) => (existing = v))();
			setChatTextFiles(chat.chatId, [...existing, ...final.files]);
			setChatDraft(chat.chatId, final.prompt);
			stashChatLink(chat.chatId, project.id, null, selected.id);
			await goto(`/c/${encodeURIComponent(chat.chatId)}`);
		} catch (cause) { fail(cause, '채팅을 열지 못했어요.'); } finally { starting = false; }
	}

	// ---- chips ----
	type Chip = { text: string; cls: string; icon: string; action?: () => void; href?: string | null; gone?: boolean };
	function chip(kind: string, ref: string): Chip {
		if (kind === 'note') {
			const n = noteOf(ref);
			if (!n) return { text: '삭제됨', cls: 'bg-neutral-100 text-neutral-400 line-through', icon: '·' };
			const cls = n.kind === 'decision' ? 'bg-teal-100 text-teal-800' : n.kind === 'question' ? 'bg-blue-50 text-blue-800' : 'bg-amber-100 text-amber-900';
			return { text: noteLabel(n), cls: cls + (isGone(n) ? ' opacity-60 line-through' : ''), icon: n.kind === 'decision' ? '✓' : n.kind === 'question' ? '?' : '💡', action: () => (selectedId = n.id) };
		}
		if (kind === 'ticket') { const t = ticketOf(ref); return { text: t ? `${t.id} ${t.title.slice(0, 18)}` : ref, cls: 'bg-blue-100 text-blue-800', icon: '🎫', action: () => onticket(ref) }; }
		if (kind === 'evidence') { const e = project.evidence.find((x) => x.id === ref); return e ? { text: lookup.evidence[ref], cls: 'bg-amber-50 text-amber-900 ring-1 ring-amber-200', icon: '❝', href: evidenceHref(project.id, e) } : { text: '삭제됨', cls: 'bg-neutral-100 text-neutral-400 line-through', icon: '·' }; }
		if (kind === 'claim') return { text: lookup.claims[ref] ?? '삭제된 주장', cls: 'bg-stone-100 text-stone-700', icon: '◆' };
		return { text: '채팅', cls: 'bg-neutral-100 text-neutral-600', icon: '💬', href: `/c/${encodeURIComponent(ref)}` };
	}
	const ORDER = ['evidence', 'note', 'ticket', 'chat', 'claim'];
	const sorted = (rows: LinkRow[]) => [...rows].sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind));
	const chipBase = 'inline-flex h-6 max-w-full items-center gap-1 rounded-md px-1.5 text-xs font-semibold';
	const seg = (on: boolean) => ['h-7 rounded-md px-2.5 text-xs font-semibold', on ? 'bg-white text-neutral-900 shadow-sm' : 'text-neutral-500'];
	const field = 'w-full rounded-lg border border-neutral-300 bg-white px-2.5 text-sm';
	const ago = (ms: number) => { const m = Math.floor((Date.now() - ms) / 60000); return m < 1 ? '방금' : m < 60 ? `${m}분 전` : m < 1440 ? `${Math.floor(m / 60)}시간 전` : `${Math.floor(m / 1440)}일 전`; };
</script>

{#snippet chipEl(kind: string, ref: string)}
	{@const c = chip(kind, ref)}
	{#if c.href}<a href={c.href} class={[chipBase, c.cls]}><span aria-hidden="true">{c.icon}</span><span class="truncate">{c.text}</span></a>
	{:else if c.action}<button type="button" class={[chipBase, c.cls]} onclick={c.action}><span aria-hidden="true">{c.icon}</span><span class="truncate">{c.text}</span></button>
	{:else}<span class={[chipBase, c.cls]}><span aria-hidden="true">{c.icon}</span><span class="truncate">{c.text}</span></span>{/if}
{/snippet}

{#if loadError}<p role="alert" class="mb-3 text-sm text-red-700">{loadError}</p>{/if}
<div class="grid items-start gap-5 lg:grid-cols-[minmax(0,26rem)_minmax(0,1fr)]">
	<div class="flex min-w-0 flex-col gap-3">
		<section class="flex flex-col gap-1.5 rounded-xl border border-violet-200 bg-violet-50/40 p-3" aria-label="프로젝트 메모리">
			<h3 class="flex items-center gap-1.5 text-[12.5px] font-bold text-violet-800">📌 프로젝트 메모리<small class="font-medium text-neutral-400">· 채팅에 늘 함께 들어가요 · {memory.length}/{MEMORY_MAX}줄</small><button type="button" class="ml-auto rounded px-1 text-xs font-semibold" onclick={memoryChat} disabled={openingMemoryChat} title="메모리를 대화로 정리해요. 모델이 줄을 추가·수정·삭제하자고 제안하면 하나씩 승인해요.">💬 메모리 정리 채팅</button><button type="button" class="rounded px-1 text-xs font-semibold" onclick={toggleHistory}>기록</button></h3>
			<ul class="flex flex-col gap-0.5">
				{#each memory as line (line.id)}
					<li class="group flex items-baseline gap-2 text-[12.5px] leading-snug"><b class="w-11 shrink-0 text-[11.5px] text-neutral-400">{line.label}</b><span class="min-w-0 flex-1">{line.text}</span>
						<button type="button" class="invisible px-1 text-neutral-400 hover:text-red-700 group-hover:visible focus:visible" aria-label={`${line.text} 지우기`} onclick={() => removeMemory(line)}>✕</button></li>
				{:else}<li class="text-xs text-neutral-400">셋업, 데이터, 제약, 용어처럼 항상 참이어야 하는 사실을 한 줄씩 적어 두세요.</li>{/each}
			</ul>
			{#if memHistory}<ul class="rounded-lg bg-white p-2 text-[11.5px] text-neutral-500">{#each memHistory.slice(0, 8) as h (h.at + h.text)}<li>{ago(h.at)} · {h.action === 'add' ? '추가' : h.action === 'remove' ? '지움' : '바꾸기 전'} · {h.label} {h.text}</li>{:else}<li>기록이 없어요.</li>{/each}</ul>{/if}
			<form class="flex gap-1.5" onsubmit={addMemory}>
				<label class="sr-only" for="mem-label">종류</label>
				<select id="mem-label" bind:value={memLabel} class="h-7 rounded-md border border-violet-200 bg-white px-1 text-xs">{#each MEMORY_LABELS as l (l)}<option value={l}>{l}</option>{/each}</select>
				<input bind:value={memText} maxlength="200" placeholder="＋ 늘 알아야 할 사실 한 줄 (Enter)" aria-label="메모리 줄 추가" class="h-7 min-w-0 flex-1 rounded-md border border-dashed border-violet-300 bg-white px-2 text-xs outline-none" />
			</form>
		</section>

		<form class="flex flex-col gap-1.5 rounded-xl border border-neutral-300 bg-white p-2 pl-2.5 focus-within:border-blue-500 focus-within:ring-2 focus-within:ring-blue-100" onsubmit={(e) => { e.preventDefault(); void capture(); }}>
			<textarea bind:value={capText} rows="2" placeholder="떠오른 생각을 바로 적어요. 첫 줄이 제목이 돼요" aria-label="빠른 적기" class="resize-none border-0 text-[13.5px] leading-snug outline-none" onkeydown={(e) => { if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) { e.preventDefault(); void capture(); } }}></textarea>
			<div class="flex items-center gap-1.5"><span class="inline-flex gap-0.5 rounded-lg bg-neutral-100 p-0.5" role="group" aria-label="종류">{#each NOTE_KINDS as k (k)}<button type="button" aria-pressed={capKind === k} class={['h-6 rounded-md px-2 text-[11.5px] font-bold', capKind === k ? NOTE_KIND_CLASS[k] : 'text-neutral-500']} onclick={() => (capKind = k)}>{NOTE_KIND_SHORT[k]}</button>{/each}</span>
				<small class="ml-auto text-[11px] text-neutral-400">Ctrl/⌘ + Enter 저장</small><button type="submit" disabled={busy || !capText.trim()} class="h-6 rounded-md bg-neutral-900 px-2.5 text-[11.5px] font-semibold text-white disabled:opacity-40">저장</button></div>
		</form>

		<div class="flex flex-wrap items-center gap-1.5">
			<button type="button" aria-pressed={filter === 'all'} class={['h-[26px] rounded-full border px-2.5 text-xs font-semibold', filter === 'all' ? 'border-neutral-900 bg-neutral-900 text-white' : 'border-neutral-200 bg-white text-neutral-600']} onclick={() => (filter = 'all')}>전체 {counts.all}</button>
			{#each NOTE_KINDS as k (k)}<button type="button" aria-pressed={filter === k} class={['h-[26px] rounded-full border px-2.5 text-xs font-semibold', filter === k ? 'border-neutral-900 bg-neutral-900 text-white' : 'border-neutral-200 bg-white text-neutral-600']} onclick={() => (filter = k)}>{NOTE_KIND_SHORT[k]} {counts[k]}</button>{/each}
			<button type="button" aria-pressed={withGone} class={['h-[26px] rounded-full border px-2.5 text-xs font-semibold', withGone ? 'border-neutral-900 bg-neutral-900 text-white' : 'border-neutral-200 bg-white text-neutral-500']} onclick={() => (withGone = !withGone)}>버림·대체 포함</button>
		</div>

		<div class="flex flex-col">
			{#each groups as group (group.key)}
				<h4 class="px-2 pb-1 pt-3 text-[11.5px] font-bold text-neutral-400">{NOTE_GROUP_LABEL[group.key]} · {group.list.length}</h4>
				{#each group.list as note (note.id)}
					{@const incoming = notes.filter((n) => n.id !== note.id && n.links.some((l) => l.kind === 'note' && l.ref === note.id)).length}
					<button type="button" aria-pressed={selectedId === note.id} class={['flex flex-col gap-1 rounded-[10px] py-2.5 pl-3 pr-2.5 text-left hover:bg-neutral-50', selectedId === note.id && 'bg-blue-50 shadow-[inset_3px_0_0_#2b59c3]', newId === note.id && 'ring-2 ring-blue-300']} onclick={() => (selectedId = selectedId === note.id ? null : note.id)}>
						<span class={['line-clamp-2 text-[13.5px] font-semibold leading-snug', isGone(note) && 'text-neutral-400 line-through']}>{note.title}</span>
						<span class="flex flex-wrap items-center gap-1.5 text-[11.5px] text-neutral-400">
							<span class={['inline-flex h-5 items-center rounded-full px-2 text-[11px] font-bold', NOTE_KIND_CLASS[note.kind]]}>{note.kind === 'decision' && note.no ? `✓ 결정 #${note.no}` : NOTE_KIND_LABEL[note.kind]}</span>
							<span class="inline-flex items-center gap-1 font-semibold text-neutral-500"><i class="size-[7px] rounded-full" style:background={NOTE_STATUS_DOT[note.status]}></i>{NOTE_STATUS_LABEL[note.status]}</span>
							{#if note.links.some((l) => l.kind === 'evidence')}<span title="참고자료">❝ {note.links.filter((l) => l.kind === 'evidence').length}</span>{/if}
							{#if note.ticketId}<span title="티켓">🎫 1</span>{/if}
							{#if incoming}<span class="font-semibold" title="이 노트를 가리키는 노트">← {incoming}</span>{/if}
							<span class="ml-auto">{ago(note.updatedAt)}</span></span>
					</button>
				{/each}
			{:else}
				<p class="rounded-xl border border-dashed border-neutral-300 p-6 text-sm text-neutral-500">{notes.length ? '조건에 맞는 노트가 없어요.' : '아직 노트가 없어요. 위 칸에 떠오른 생각을 적어 보세요. 채팅에서 “이거 아이디어로 남겨줘”라고 해도 돼요.'}</p>
			{/each}
		</div>
	</div>

	{#if selected}
		{@const editable = canEditText(selected)}
		<section class="flex min-w-0 flex-col gap-4 rounded-xl border border-neutral-200 bg-white p-5" aria-label={`노트 ${selected.id}`}>
			<div class="flex flex-wrap items-center gap-2">
				<span class={['inline-flex h-5 items-center rounded-full px-2 text-[11px] font-bold', NOTE_KIND_CLASS[selected.kind]]}>{selected.kind === 'decision' && selected.no ? `✓ 결정 #${selected.no}` : NOTE_KIND_LABEL[selected.kind]}</span>
				{#if selected.kind === 'decision'}<span class="inline-flex items-center gap-1.5 text-[12.5px] font-semibold"><i class="size-[7px] rounded-full" style:background={NOTE_STATUS_DOT[selected.status]}></i>{NOTE_STATUS_LABEL[selected.status]}</span>
				{:else}<span class="inline-flex rounded-[9px] bg-neutral-100 p-0.5" role="group" aria-label="상태">{#each NOTE_STATUSES[selected.kind] as st (st)}<button type="button" aria-pressed={selected.status === st} class={['inline-flex h-[26px] items-center gap-1.5 rounded-[7px] px-2 text-xs font-semibold', selected.status === st ? 'bg-white text-neutral-900 shadow-sm' : 'text-neutral-500']} onclick={() => setStatus(st)}><i class="size-[7px] rounded-full" style:background={NOTE_STATUS_DOT[st]}></i>{NOTE_STATUS_LABEL[st]}</button>{/each}</span>{/if}
				<span class="ml-auto text-xs text-neutral-400" role="status">{saved === 'saving' ? '저장 중…' : saved === 'saved' ? '저장됨' : ''}</span>
				<button type="button" class="h-7 rounded-lg border border-neutral-300 px-2.5 text-xs font-semibold" onclick={openChat}>💬 이 노트로 채팅</button>
				<button type="button" class="h-7 rounded-lg px-2 text-xs text-red-700 hover:bg-red-50" onclick={remove}>지우기</button>
			</div>
			{#if conflict}<p role="alert" class="rounded-lg border border-amber-200 bg-amber-50 px-3 py-2 text-[13px] text-amber-900">다른 곳에서 바뀌었어요. 최신 내용으로 바꿔 놓았어요.</p>{/if}

			{#if chatOpen}
				<div class="flex flex-col gap-2 rounded-xl border border-blue-200 bg-blue-50 p-3" role="group" aria-label="새 채팅에 붙일 맥락">
					<span class="text-[12.5px] font-bold text-blue-800">새 채팅에 붙일 맥락</span>
					<div class="flex flex-wrap gap-1.5">{#each draft?.chips ?? [] as c (c.key)}<span class={['inline-flex h-7 max-w-full items-center gap-1 rounded-full border border-blue-200 bg-white pl-2.5 pr-1 text-xs font-semibold', off.includes(c.key) && 'line-through opacity-45']}><span class="max-w-56 truncate">{c.kind === 'memory' ? '📌' : c.kind === 'note' ? '💡' : c.kind === 'evidence' ? '❝' : c.kind === 'ticket' ? '🎫' : c.kind === 'decision' ? '✓' : '📁'} {c.label}</span><button type="button" class="size-5 rounded-full text-neutral-500" aria-label={off.includes(c.key) ? '다시 넣기' : '빼기'} onclick={() => (off = off.includes(c.key) ? off.filter((k) => k !== c.key) : [...off, c.key])}>{off.includes(c.key) ? '↺' : '×'}</button></span>{/each}</div>
					<ul class="list-disc pl-4 text-xs leading-relaxed text-neutral-600"><li>노트가 가리키는 근거·티켓·유효한 결정까지 <b>한 단계만</b> 붙어요. 첫 메시지를 보내기 전에는 아무것도 전송되지 않아요.</li><li>이 채팅은 이 노트의 “들어오는 연결”에 추가돼요.</li></ul>
					<div class="flex gap-1.5"><button type="button" disabled={starting || !draft} class="h-8 rounded-lg bg-neutral-900 px-3 text-xs font-semibold text-white disabled:opacity-50" onclick={startChat}>{starting ? '여는 중…' : '채팅 시작'}</button><button type="button" class="h-8 rounded-lg border border-neutral-300 bg-white px-3 text-xs font-semibold" onclick={() => (chatOpen = false)}>취소</button></div>
				</div>
			{/if}

			{#if selected.kind === 'idea' && selected.status === 'adopted' && !selected.ticketId}
				<div class="flex flex-wrap items-center gap-3 rounded-xl border border-amber-200 bg-amber-50/60 p-3"><p class="min-w-0 flex-1 text-[13px] leading-snug text-amber-950"><b>채택했어요.</b> 해야 할 일이 됐나요? 티켓을 만들면 이 노트와 연결된 채로 생기고, 노트가 가리키는 근거도 함께 붙어요.</p><button type="button" disabled={busy} class="h-8 rounded-lg bg-neutral-900 px-3 text-xs font-semibold text-white disabled:opacity-50" onclick={promote}>🎫 티켓으로 만들기</button></div>
			{/if}
			{#if selected.ticketId}
				{@const t = ticketOf(selected.ticketId)}
				<button type="button" class={['flex items-center gap-2 rounded-xl px-3 py-2.5 text-left text-[13px] font-semibold', t?.status === 'done' ? 'bg-green-50 text-green-800' : 'bg-blue-50 text-blue-800']} onclick={() => onticket(selected.ticketId!)}>{t?.status === 'done' ? '✓ 결과' : '진행'}: {selected.ticketId}{t ? ` · ${STATUS_LABEL[t.status]} · ${t.title}` : ''} →</button>
			{/if}
			{#if selected.kind === 'question' && selected.status === 'open'}
				<p class="rounded-xl border border-blue-200 bg-blue-50/60 px-3 py-2.5 text-[13px] text-blue-900">답을 찾으면 <b>답 찾음</b>으로 바꾸고 한 줄로 남겨요.</p>
			{/if}
			{#if selected.kind === 'question' && (selected.status === 'answered' || answerDraft)}
				<label class="flex flex-col gap-1 text-xs font-bold text-green-800">✓ 답<input bind:value={answerDraft} maxlength="500" onblur={saveAnswer} placeholder="답 한 줄 (출처는 아래 연결에 추가)" class={[field, 'h-9 font-normal']} /></label>
			{/if}
			{#if selected.status === 'superseded' && selected.supersededBy}
				<div class="flex items-center gap-2.5 rounded-xl bg-neutral-100 px-3 py-2.5 text-[13px] text-neutral-600">이 결정은 {@render chipEl('note', selected.supersededBy)}(으)로 대체됐어요</div>
			{/if}

			<input bind:value={titleDraft} maxlength="200" aria-label="제목" readonly={!editable} oninput={typing} class={[field, 'h-10 text-lg font-bold', !editable && 'bg-neutral-50']} />

			<div class="flex flex-wrap items-center gap-1.5 text-xs text-neutral-400" aria-label="출처 줄">
				<span class="inline-flex h-5 items-center rounded border border-neutral-200 px-1.5 text-[11px] font-bold text-neutral-500">출처</span>
				{#if trail.length}{#each trail as step, i (step.kind + step.ref)}{#if i > 0}<span>←</span>{/if}<span title={step.how}>{@render chipEl(step.kind, step.ref)}</span>{/each}
				{:else}<span>{selected.origin?.kind === 'quick' || !selected.origin ? '빠른 적기 · 처음 생각한 곳' : (selected.origin.how ?? '')}</span>{/if}
				<span class="ml-1">{ago(selected.createdAt)}{selected.origin?.how && trail.length ? ` · ${selected.origin.how}` : ''}</span>
			</div>

			{#if selected.kind === 'decision' && selected.status === 'active'}
				<div class="flex flex-wrap items-center gap-2 rounded-xl bg-teal-50 px-3 py-2 text-xs text-teal-900">🔒 결정은 기록이라 본문을 고치지 않아요{editable ? ' (24시간 안에는 오타를 고칠 수 있어요)' : ''}. 바뀌었으면 새 결정으로 남겨요.<button type="button" class="ml-auto h-7 rounded-lg border border-teal-300 bg-white px-2.5 font-semibold" onclick={() => { superseding = !superseding; supTitle = selected.title; supBody = ''; }}>새 결정으로 바꾸기</button></div>
				{#if superseding}
					<form class="flex flex-col gap-2 rounded-xl border border-teal-200 p-3" onsubmit={supersede}>
						<input bind:value={supTitle} maxlength="200" aria-label="새 결정 제목" class={[field, 'h-9 font-semibold']} />
						<textarea bind:value={supBody} rows="4" aria-label="새 결정 내용" placeholder="무엇을 · 다른 선택지 · 바뀐 이유" class={[field, 'py-2 font-mono text-[12.5px]']}></textarea>
						<div class="flex justify-end gap-2"><button type="button" class="h-8 rounded-lg border border-neutral-300 px-3 text-xs font-semibold" onclick={() => (superseding = false)}>취소</button><button type="submit" disabled={busy || !supTitle.trim()} class="h-8 rounded-lg bg-neutral-900 px-3 text-xs font-semibold text-white disabled:opacity-50">새 결정 만들기</button></div>
					</form>
				{/if}
			{/if}

			<textarea bind:value={bodyDraft} rows="12" aria-label="내용" readonly={!editable} oninput={typing} placeholder={selected.kind === 'decision' ? '무엇을 · 다른 선택지 · 이유' : '내용 (Markdown). 왜 그렇게 생각했는지, 어떤 근거가 있는지 적어 두세요.'} class={[field, 'py-2 font-mono text-[12.5px] leading-relaxed', !editable && 'bg-neutral-50']}></textarea>

			<div class="grid gap-5 border-t border-neutral-100 pt-4 md:grid-cols-2">
				<div class="flex min-w-0 flex-col gap-2">
					<h3 class="flex items-center gap-2 text-xs font-bold text-neutral-500">나가는 연결 {linksOut.length}</h3>
					{#each sorted(linksOut) as row (row.kind + row.ref)}<div class="flex min-w-0 items-center gap-1.5">{@render chipEl(row.kind, row.ref)}<small class="truncate text-[11.5px] text-neutral-400">{row.how}</small>
						{#if editable || selected.kind !== 'decision'}<button type="button" class="ml-auto shrink-0 rounded px-1 text-xs text-neutral-300 hover:text-neutral-700" aria-label="연결 끊기" onclick={() => dropLink(row)}>✕</button>{/if}</div>
					{:else}<span class="text-xs text-neutral-400">참고자료 · 티켓 · 주장 · 노트를 가리켜요</span>{/each}
					<label class="sr-only" for="link-pick">연결 추가</label>
					<select id="link-pick" bind:value={linkPick} onchange={addLink} class="h-8 max-w-xs rounded-lg border border-neutral-200 bg-white px-2 text-xs font-semibold text-blue-700">
						<option value="">＋ 연결 추가</option>
						{#if project.claims.length}<optgroup label="주장">{#each project.claims as c (c.id)}<option value={`claim|${c.id}`}>{c.title}</option>{/each}</optgroup>{/if}
						{#if project.evidence.length}<optgroup label="참고자료">{#each project.evidence as e (e.id)}<option value={`evidence|${e.id}`}>{lookup.evidence[e.id]} · {(e.quote ?? '').slice(0, 24)}</option>{/each}</optgroup>{/if}
						{#if tickets.length}<optgroup label="티켓">{#each tickets as t (t.id)}<option value={`ticket|${t.id}`}>{t.id} {t.title.slice(0, 30)}</option>{/each}</optgroup>{/if}
						{#if notes.length > 1}<optgroup label="노트">{#each notes.filter((n) => n.id !== selected.id) as n (n.id)}<option value={`note|${n.id}`}>{noteLabel(n)} {n.kind === 'decision' ? n.title.slice(0, 24) : ''}</option>{/each}</optgroup>{/if}
					</select>
				</div>
				<div class="flex min-w-0 flex-col gap-2">
					<h3 class="text-xs font-bold text-neutral-500">들어오는 연결 {linksIn.length}</h3>
					{#each sorted(linksIn) as row (row.kind + row.ref + row.how)}<div class="flex min-w-0 items-center gap-1.5">{@render chipEl(row.kind, row.ref)}<small class="truncate text-[11.5px] text-neutral-400">{row.how}</small></div>
					{:else}<span class="text-xs text-neutral-400">아직 이 노트를 가리키는 곳이 없어요</span>{/each}
				</div>
			</div>
		</section>
	{:else}
		<p class="hidden rounded-xl border border-dashed border-neutral-200 p-8 text-sm text-neutral-400 lg:block">왼쪽에서 노트를 고르면 여기에 크게 보여요. {NOTE_KIND_HINT[capKind]}</p>
	{/if}
</div>
