<script lang="ts">
	import { onMount } from 'svelte';
	import { evidenceHref, showProjectToast, type Project } from '$lib/projects';
	import { STATUS_LABEL, type Ticket } from '$lib/project-tickets';
	import {
		linkLabel, NOTE_KIND_CLASS, NOTE_KIND_HINT, NOTE_KIND_LABEL, NOTE_KINDS, NOTE_STATUS_LABEL, NOTE_STATUSES, noteCounts, NoteConflict, notesApi,
		type Note, type NoteKind, type NoteLink
	} from '$lib/project-notes';

	let { project, tickets, onticket, ontickets }: { project: Project; tickets: Ticket[]; onticket: (id: string) => void; ontickets: () => void } = $props();

	let notes = $state.raw<Note[]>([]), filter = $state<NoteKind | 'all'>('all'), search = $state(''), selectedId = $state<string | null>(null), loadError = $state('');
	let creating = $state(false), draft = $state({ kind: 'idea' as NoteKind, title: '', body: '' });
	let titleDraft = $state(''), bodyDraft = $state(''), statusDraft = $state(''), busy = $state(false), conflict = $state(false), linkPick = $state('');
	const counts = $derived(noteCounts(notes));
	const selected = $derived(notes.find((n) => n.id === selectedId) ?? null);
	const shown = $derived.by(() => {
		const needle = search.trim().toLowerCase();
		return notes.filter((n) => (filter === 'all' || n.kind === filter) && (!needle || n.title.toLowerCase().includes(needle) || n.body.toLowerCase().includes(needle)));
	});
	const lookup = $derived({
		claims: Object.fromEntries(project.claims.map((c) => [c.id, c.title])),
		evidence: Object.fromEntries(project.evidence.map((e) => [e.id, `${e.paper.title.split(':')[0].slice(0, 36)}${e.page ? ` p.${e.page}` : ''}`]))
	});
	const ticketOf = (id: string | null) => (id ? tickets.find((t) => t.id === id) : undefined);
	const fail = (cause: unknown, fallback: string) => showProjectToast(cause instanceof Error ? cause.message : fallback);

	async function load() { try { notes = await notesApi.list(project.id); loadError = ''; } catch (cause) { loadError = cause instanceof Error ? cause.message : '노트를 불러오지 못했어요.'; } }
	onMount(() => void load());

	let shownId = '';
	$effect(() => {
		const note = selected;
		if (note && (note.id !== shownId || note.version)) { if (note.id !== shownId) { conflict = false; linkPick = ''; } shownId = note.id; titleDraft = note.title; bodyDraft = note.body; statusDraft = note.status; }
		if (!note) shownId = '';
	});

	const upsert = (saved: Note) => { notes = notes.some((n) => n.id === saved.id) ? notes.map((n) => (n.id === saved.id ? saved : n)) : [saved, ...notes]; };
	async function create(event: SubmitEvent) {
		event.preventDefault();
		if (!draft.title.trim() || busy) return;
		busy = true;
		try { const made = await notesApi.create(project.id, { kind: draft.kind, title: draft.title.trim(), ...(draft.body.trim() ? { body: draft.body } : {}) }); upsert(made); creating = false; draft = { kind: draft.kind, title: '', body: '' }; selectedId = made.id; filter = 'all'; }
		catch (cause) { fail(cause, '노트를 만들지 못했어요.'); } finally { busy = false; }
	}
	async function save(patch: { title?: string; body?: string; status?: string; links?: NoteLink[] }) {
		if (!selected || busy) return;
		busy = true;
		try { upsert(await notesApi.patch(project.id, selected.id, patch, selected.version)); conflict = false; }
		catch (cause) { if (cause instanceof NoteConflict) { conflict = true; upsert(cause.current); } else fail(cause, '저장하지 못했어요.'); }
		finally { busy = false; }
	}
	const saveText = () => { if (!selected || selected.kind === 'decision') return; const patch: { title?: string; body?: string } = {}; if (titleDraft.trim() && titleDraft.trim() !== selected.title) patch.title = titleDraft.trim(); if (bodyDraft !== selected.body) patch.body = bodyDraft; if (Object.keys(patch).length) void save(patch); };
	const dropLink = (link: NoteLink) => selected && void save({ links: selected.links.filter((l) => !(l.kind === link.kind && l.ref === link.ref)) });
	function addLink() {
		const [kind, ref] = linkPick.split('|') as [NoteLinkKind, string];
		linkPick = '';
		if (!selected || !kind || !ref || selected.links.some((l) => l.kind === kind && l.ref === ref)) return;
		void save({ links: [...selected.links, { kind, ref }] });
	}
	type NoteLinkKind = NoteLink['kind'];
	async function promote() {
		if (!selected || busy) return;
		busy = true;
		try { const result = await notesApi.promote(project.id, selected.id); upsert(result.note); ontickets(); showProjectToast(`${result.ticket.id} 티켓을 만들었어요`, [{ label: '열기', run: () => onticket(result.ticket.id) }]); }
		catch (cause) { fail(cause, '티켓을 만들지 못했어요.'); } finally { busy = false; }
	}
	async function remove() {
		if (!selected || !confirm(`${selected.id} “${selected.title}” 노트를 지울까요?${selected.kind === 'decision' ? '\n(결정은 기록이에요. 바뀐 거라면 지우지 말고 새 결정을 쓰는 게 좋아요.)' : ''}`)) return;
		try { await notesApi.remove(project.id, selected.id); notes = notes.filter((n) => n.id !== selected!.id); selectedId = null; } catch (cause) { fail(cause, '지우지 못했어요.'); }
	}
	const seg = (on: boolean) => ['h-7 rounded-md px-2.5 text-xs font-semibold', on ? 'bg-white text-neutral-900 shadow-sm' : 'text-neutral-500'];
	const field = 'w-full rounded-lg border border-neutral-300 bg-white px-2.5 text-sm';
</script>

<div class="flex flex-wrap items-center gap-2 pb-3">
	<span class="inline-flex flex-wrap rounded-lg bg-neutral-100 p-0.5" role="group" aria-label="종류">
		<button type="button" class={seg(filter === 'all')} aria-pressed={filter === 'all'} onclick={() => (filter = 'all')}>전체 {counts.all}</button>
		{#each NOTE_KINDS as kind (kind)}<button type="button" class={seg(filter === kind)} aria-pressed={filter === kind} onclick={() => (filter = kind)}>{NOTE_KIND_LABEL[kind]} {counts[kind]}</button>{/each}
	</span>
	<input type="search" bind:value={search} placeholder="제목 · 내용 검색" aria-label="노트 검색" class="h-8 w-52 rounded-lg border border-neutral-200 px-3 text-sm" />
	<span class="flex-1"></span>
	<button type="button" class="h-8 rounded-lg bg-neutral-900 px-3 text-xs font-semibold text-white" onclick={() => { creating = !creating; if (creating && filter !== 'all') draft.kind = filter; }}>＋ 노트</button>
</div>
{#if loadError}<p role="alert" class="mb-3 text-sm text-red-700">{loadError}</p>{/if}

{#if creating}
	<form class="mb-4 flex flex-col gap-2.5 rounded-xl border border-neutral-200 bg-white p-4 md:max-w-xl" onsubmit={create}>
		<div class="flex flex-wrap gap-1.5" role="radiogroup" aria-label="노트 종류">
			{#each NOTE_KINDS as kind (kind)}<label class={['inline-flex h-8 cursor-pointer items-center rounded-lg border px-3 text-xs font-semibold', draft.kind === kind ? 'border-neutral-900 bg-neutral-50' : 'border-neutral-300 text-neutral-600']}><input type="radio" class="sr-only" name="note-kind" checked={draft.kind === kind} onchange={() => (draft.kind = kind)} />{NOTE_KIND_LABEL[kind]}</label>{/each}
		</div>
		<p class="text-xs text-neutral-500">{NOTE_KIND_HINT[draft.kind]}</p>
		<!-- svelte-ignore a11y_autofocus -->
		<input autofocus bind:value={draft.title} maxlength="200" required placeholder="제목" aria-label="노트 제목" class={[field, 'h-9']} />
		<textarea bind:value={draft.body} rows="5" placeholder="내용 (Markdown). 왜 그렇게 생각했는지, 어떤 근거가 있는지 적어 두세요." aria-label="노트 내용" class={[field, 'py-2 font-mono text-[12.5px] leading-relaxed']}></textarea>
		<div class="flex justify-end gap-2"><button type="button" class="h-8 rounded-lg border border-neutral-300 px-3 text-xs font-semibold" onclick={() => (creating = false)}>취소</button><button type="submit" disabled={busy || !draft.title.trim()} class="h-8 rounded-lg bg-neutral-900 px-4 text-xs font-semibold text-white disabled:opacity-50">남기기</button></div>
	</form>
{/if}

<div class="grid items-start gap-4 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.1fr)]">
	<ul class="flex flex-col gap-2">
		{#each shown as note (note.id)}
			{@const ticket = ticketOf(note.ticketId)}
			<li><button type="button" class={['flex w-full flex-col gap-1.5 rounded-xl border bg-white p-3 text-left hover:border-neutral-300', selectedId === note.id ? 'border-blue-500 ring-1 ring-blue-500' : 'border-neutral-200']} aria-pressed={selectedId === note.id} onclick={() => (selectedId = selectedId === note.id ? null : note.id)}>
				<span class="flex flex-wrap items-center gap-1.5"><span class={['inline-flex h-5 items-center rounded-full px-2 text-[11px] font-bold', NOTE_KIND_CLASS[note.kind]]}>{NOTE_KIND_LABEL[note.kind]}</span>
					{#if note.kind === 'idea' || note.kind === 'question'}<span class="text-[11.5px] font-semibold text-neutral-500">{NOTE_STATUS_LABEL[note.status]}</span>{/if}
					<span class="font-mono text-[10.5px] text-neutral-400">{note.id}</span>{#if note.date}<span class="ml-auto text-[11.5px] text-neutral-400">{note.date}</span>{/if}</span>
				<span class="text-[14px] font-semibold leading-snug">{note.title}</span>
				{#if note.body.trim()}<span class="line-clamp-2 text-[12.5px] leading-snug text-neutral-500">{note.body}</span>{/if}
				{#if note.ticketId}<span class="text-xs font-semibold text-blue-700">결과: {note.ticketId}{ticket ? ` · ${STATUS_LABEL[ticket.status]}` : ''}</span>{/if}
				{#if note.links.length}<span class="text-[11.5px] text-neutral-400">연결 {note.links.length}</span>{/if}
			</button></li>
		{:else}
			<li class="rounded-xl border border-dashed border-neutral-300 p-6 text-sm text-neutral-500">{notes.length ? '조건에 맞는 노트가 없어요.' : '아직 노트가 없어요. 아이디어, 열린 질문, 결정, 항상 참이어야 하는 사실을 남겨 보세요. 채팅에서 “이거 아이디어로 남겨줘”라고 해도 돼요.'}</li>
		{/each}
	</ul>

	{#if selected}
		<section class="flex flex-col gap-3 rounded-xl border border-neutral-200 bg-white p-4" aria-label={`노트 ${selected.id}`}>
			{#if conflict}<p role="alert" class="rounded-lg border border-amber-200 bg-amber-50 px-3 py-2 text-[13px] text-amber-900">다른 곳에서 바뀌었어요. 최신 내용으로 바꿔 놓았어요.</p>{/if}
			<div class="flex flex-wrap items-center gap-2"><span class={['inline-flex h-5 items-center rounded-full px-2 text-[11px] font-bold', NOTE_KIND_CLASS[selected.kind]]}>{NOTE_KIND_LABEL[selected.kind]}</span><span class="font-mono text-xs text-neutral-400">{selected.id}</span>
				{#if selected.kind === 'idea' || selected.kind === 'question'}
					<select aria-label="상태" bind:value={statusDraft} onchange={() => save({ status: statusDraft })} class="h-7 rounded-lg border border-neutral-200 bg-white px-2 text-xs font-semibold">{#each NOTE_STATUSES[selected.kind] as st (st)}<option value={st}>{NOTE_STATUS_LABEL[st]}</option>{/each}</select>
				{/if}
				<span class="flex-1"></span><button type="button" class="h-7 rounded-lg px-2 text-xs text-red-700 hover:bg-red-50" onclick={remove}>지우기</button></div>
			{#if selected.kind === 'decision'}<p class="rounded-lg bg-violet-50 px-3 py-2 text-xs text-violet-900">결정은 기록이라 {selected.date}의 내용 그대로 남아요. 바뀌었다면 새 결정을 쓰고 이 결정에 연결하세요.</p>{/if}
			<input bind:value={titleDraft} maxlength="200" aria-label="제목" readonly={selected.kind === 'decision'} onblur={saveText} class={[field, 'h-9 text-base font-bold', selected.kind === 'decision' && 'bg-neutral-50']} />
			<textarea bind:value={bodyDraft} rows="10" aria-label="내용" readonly={selected.kind === 'decision'} onblur={saveText} placeholder="내용 (Markdown)" class={[field, 'py-2 font-mono text-[12.5px] leading-relaxed', selected.kind === 'decision' && 'bg-neutral-50']}></textarea>

			<div class="flex flex-col gap-1.5">
				<h3 class="text-xs font-bold text-neutral-500">연결</h3>
				<div class="flex flex-wrap gap-1.5">
					{#each selected.links as link (link.kind + link.ref)}
						{@const evidence = link.kind === 'evidence' ? project.evidence.find((e) => e.id === link.ref) : undefined}
						{@const href = evidence ? evidenceHref(project.id, evidence) : null}
						<span class="inline-flex h-7 max-w-full items-center gap-1 rounded-full border border-neutral-200 bg-neutral-50 pl-2.5 pr-1 text-xs font-semibold">
							{#if link.kind === 'ticket'}<button type="button" class="truncate text-blue-700" onclick={() => onticket(link.ref)}>{link.ref}{ticketOf(link.ref) ? ` · ${ticketOf(link.ref)!.title.slice(0, 24)}` : ''}</button>
							{:else if href}<a class="truncate" {href}>{linkLabel(link, lookup)}</a>
							{:else}<span class="truncate">{linkLabel(link, lookup)}</span>{/if}
							<button type="button" class="size-5 rounded-full text-neutral-400 hover:bg-neutral-200" aria-label="연결 끊기" onclick={() => dropLink(link)}>✕</button></span>
					{:else}<span class="text-xs text-neutral-400">연결한 주장·근거·티켓·노트가 없어요.</span>{/each}
				</div>
				<label class="sr-only" for="link-pick">연결 추가</label>
				<select id="link-pick" bind:value={linkPick} onchange={addLink} class="h-8 max-w-xs rounded-lg border border-neutral-200 bg-white px-2 text-xs font-semibold text-blue-700">
					<option value="">＋ 연결 추가</option>
					{#if project.claims.length}<optgroup label="주장">{#each project.claims as c (c.id)}<option value={`claim|${c.id}`}>{c.title}</option>{/each}</optgroup>{/if}
					{#if project.evidence.length}<optgroup label="근거">{#each project.evidence as e (e.id)}<option value={`evidence|${e.id}`}>{lookup.evidence[e.id]} · {(e.quote ?? '').slice(0, 24)}</option>{/each}</optgroup>{/if}
					{#if tickets.length}<optgroup label="티켓">{#each tickets as t (t.id)}<option value={`ticket|${t.id}`}>{t.id} {t.title.slice(0, 30)}</option>{/each}</optgroup>{/if}
					{#if notes.length > 1}<optgroup label="노트">{#each notes.filter((n) => n.id !== selected.id) as n (n.id)}<option value={`note|${n.id}`}>{n.id} {n.title.slice(0, 30)}</option>{/each}</optgroup>{/if}
				</select>
			</div>

			{#if selected.ticketId}
				{@const ticket = ticketOf(selected.ticketId)}
				<button type="button" class="self-start rounded-lg bg-blue-50 px-3 py-2 text-left text-[13px] font-semibold text-blue-800" onclick={() => onticket(selected.ticketId!)}>결과: {selected.ticketId}{ticket ? ` ${STATUS_LABEL[ticket.status]} · ${ticket.title}` : ''} →</button>
			{:else if selected.kind !== 'memory'}
				<button type="button" disabled={busy} class="h-8 self-start rounded-lg border border-neutral-300 px-3 text-xs font-semibold disabled:opacity-50" onclick={promote} title="실제로 할 일이 되면 티켓으로 만들어요. 노트는 결과 기록으로 남아요.">티켓으로 만들기</button>
			{/if}
		</section>
	{/if}
</div>
