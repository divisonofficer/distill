<script lang="ts">
	import { onMount } from 'svelte';
	import { projectsApi, projectsRevision, rememberProject, type Evidence, type Project } from '$lib/projects';
	import { applyProposal, proposalUnit, type Proposal } from '$lib/project-proposals';
	import { KIND_LABEL, STATUS_LABEL } from '$lib/project-tickets';
	import { memoryApi, NOTE_KIND_LABEL, NOTE_STATUS_LABEL } from '$lib/project-notes';

	// Approval cards for project changes the model proposed. Nothing runs until the owner presses 적용.
	let { proposals, chatId, messageId }: { proposals: Proposal[]; chatId?: string; messageId: string } = $props();
	type Saved = { status: 'applied' | 'dismissed'; summary?: string; projectId?: string; ticketId?: string; noteId?: string; memory?: boolean };
	let saved = $state<Record<number, Saved>>({}), busy = $state<number | null>(null), errors = $state<Record<number, string>>({});
	let memories = $state<Record<string, { id: string; label: string; text: string }[]>>({}), names = $state<Record<string, string>>({}), details = $state<Record<string, Project | null>>({}), titles = $state<Record<string, string>>({});
	const key = (index: number) => `postudio.proposal.${messageId}.${index}`;

	async function fetchTitle(arxivId: string): Promise<string | null> {
		if (titles[arxivId]) return titles[arxivId];
		try {
			const response = await fetch(`/api/library/arxiv/${encodeURIComponent(arxivId)}/metadata`, { signal: AbortSignal.timeout(10000) });
			if (!response.ok) return null;
			const title = ((await response.json()) as { title?: string }).title?.trim();
			if (title) titles[arxivId] = title;
			return title ?? null;
		} catch { return null; }
	}
	onMount(() => {
		saved = Object.fromEntries(proposals.map((_, index) => { try { const raw = localStorage.getItem(key(index)); return [index, raw ? (JSON.parse(raw) as Saved) : undefined]; } catch { return [index, undefined]; } }).filter(([, value]) => value));
		void (async () => {
			try { names = Object.fromEntries((await projectsApi.list()).map((p) => [p.id, p.name])); } catch { /* names are a nicety */ }
			for (const proposal of proposals) {
				if ((proposal.op === 'update_memory' || proposal.op === 'remove_memory') && !(proposal.project in memories)) { try { memories[proposal.project] = await memoryApi.list(proposal.project); } catch { memories[proposal.project] = []; } }
				if (proposal.op === 'add_evidence') {
					for (const paper of proposal.papers) if (!paper.title) void fetchTitle(paper.arxivId);
				} else if (!(proposal.project in details)) {
					try { details[proposal.project] = await projectsApi.get(proposal.project); } catch { details[proposal.project] = null; }
				}
			}
		})();
	});
	const remember = (index: number, value: Saved) => { saved[index] = value; try { localStorage.setItem(key(index), JSON.stringify(value)); } catch { /* optional */ } };
	const evidenceOf = (proposal: Extract<Proposal, { op: 'move_evidence' | 'remove_evidence' }>): (Evidence | undefined)[] => proposal.evidence.map((id) => details[proposal.project]?.evidence.find((e) => e.id === id));

	async function apply(index: number) {
		if (busy !== null) return;
		busy = index; delete errors[index];
		try {
			const result = await applyProposal(proposals[index], { api: projectsApi, fetchTitle, chatId, messageId });
			rememberProject(result.projectId); projectsRevision.update((n) => n + 1);
			remember(index, { status: 'applied', summary: result.summary, projectId: result.projectId, ...(result.ticketId ? { ticketId: result.ticketId } : {}), ...(result.noteId ? { noteId: result.noteId } : {}), ...(result.memory ? { memory: true } : {}) });
		} catch (cause) { errors[index] = cause instanceof Error ? cause.message : '적용하지 못했어요.'; }
		finally { busy = null; }
	}
</script>

<div class="proposals" aria-label="프로젝트 변경 제안">
	{#each proposals as proposal, index (index)}
		{@const state = saved[index]}
		<section class={['card', state?.status === 'applied' && 'done', proposal.op === 'remove_evidence' && 'danger']} aria-label="제안 {index + 1}">
			<header>
				<span class="kind">{proposal.op === 'add_evidence' ? '추가 제안' : proposal.op === 'move_evidence' ? '이동 제안' : proposal.op === 'update_memory' ? '메모리 수정 제안' : proposal.op === 'remove_memory' ? '메모리 삭제 제안' : proposal.op === 'add_memory' ? '메모리 제안' : proposal.op === 'create_note' ? '노트 제안' : proposal.op === 'update_note' ? '노트 수정 제안' : proposal.op === 'create_ticket' ? '티켓 제안' : proposal.op === 'update_ticket' ? '티켓 수정 제안' : proposal.op === 'move_ticket' ? '티켓 이동 제안' : '삭제 제안'}</span>
				<b>
					{#if proposal.op === 'update_memory'}프로젝트 “{names[proposal.project] ?? '…'}”의 메모리 한 줄 고치기
					{:else if proposal.op === 'remove_memory'}프로젝트 “{names[proposal.project] ?? '…'}”의 메모리 한 줄 지우기
					{:else if proposal.op === 'add_memory'}프로젝트 “{names[proposal.project] ?? '…'}”의 메모리에 한 줄 추가
					{:else if proposal.op === 'create_note'}프로젝트 “{names[proposal.project] ?? '…'}”에 {NOTE_KIND_LABEL[proposal.kind]} 남기기: {proposal.title}
					{:else if proposal.op === 'update_note'}“{names[proposal.project] ?? '…'}”의 {proposal.note} 고치기
					{:else if proposal.op === 'create_ticket'}프로젝트 “{names[proposal.project] ?? '…'}”에 티켓 만들기: {proposal.title}
					{:else if proposal.op === 'update_ticket'}“{names[proposal.project] ?? '…'}”의 {proposal.ticket} 고치기
					{:else if proposal.op === 'move_ticket'}“{names[proposal.project] ?? '…'}”의 {proposal.ticket}을(를) {STATUS_LABEL[proposal.status]}(으)로 옮기기
					{:else if proposal.op === 'add_evidence'}{proposal.newProject ? `새 프로젝트 “${proposal.newProject.name}”를 만들고` : `프로젝트 “${names[proposal.project!] ?? '…'}”에`} {proposalUnit(proposal.papers).noun} {proposal.papers.length}{proposalUnit(proposal.papers).counter} 담기{proposal.claim ? ` · 주장 “${proposal.claim}”` : ''}
					{:else if proposal.op === 'move_evidence'}“{names[proposal.project] ?? '…'}”의 근거 {proposal.evidence.length}개를 {proposal.claim ? `주장 “${proposal.claim}”으로` : '미분류로'} 옮기기
					{:else}“{names[proposal.project] ?? '…'}”의 근거 {proposal.evidence.length}개 지우기{/if}
				</b>
			</header>
			<ul>
				{#if proposal.op === 'update_memory' || proposal.op === 'remove_memory'}
					{@const before = memories[proposal.project]?.find((l) => l.id === proposal.line)}
					<li>{#if before}<span class="t" style="color:#8a8a90;text-decoration:line-through">{before.label}: {before.text}</span>{:else}<span class="t missing">이미 없거나 바뀐 줄이에요</span>{/if}
						{#if proposal.op === 'update_memory'}<span class="t">→ {proposal.label ?? before?.label ?? '기타'}: {proposal.text ?? before?.text}</span>{/if}</li>
				{:else if proposal.op === 'add_memory'}
					<li><span class="t">{proposal.text}</span><small>{proposal.label ?? '기타'} · 모든 채팅에 늘 함께 들어가요</small></li>
				{:else if proposal.op === 'create_note'}
					<li><span class="t">{proposal.title}</span><small>{NOTE_KIND_LABEL[proposal.kind]}{proposal.status ? ` · ${NOTE_STATUS_LABEL[proposal.status] ?? proposal.status}` : ''}{proposal.links?.length ? ` · 연결 ${proposal.links.length}` : ''}</small>
						{#if proposal.body}<q class="body">{proposal.body.slice(0, 400)}{proposal.body.length > 400 ? '…' : ''}</q>{/if}</li>
				{:else if proposal.op === 'update_note'}
					<li>{#if proposal.title}<span class="t">제목 → {proposal.title}</span>{/if}{#if proposal.status}<small>상태 → {NOTE_STATUS_LABEL[proposal.status] ?? proposal.status}</small>{/if}{#if proposal.body}<q class="body">{proposal.body.slice(0, 400)}{proposal.body.length > 400 ? '…' : ''}</q>{/if}</li>
				{:else if proposal.op === 'create_ticket'}
					<li><span class="t">{proposal.title}</span><small>{[proposal.kind ? KIND_LABEL[proposal.kind] : '읽기', proposal.status ? STATUS_LABEL[proposal.status] : '할 일', proposal.due ? `마감 ${proposal.due}` : '', proposal.claim ? `주장 “${proposal.claim}”` : '', proposal.evidence?.length ? `근거 ${proposal.evidence.length}건 연결` : ''].filter(Boolean).join(' · ')}</small>
						{#if proposal.body}<q class="body">{proposal.body.slice(0, 400)}{proposal.body.length > 400 ? '…' : ''}</q>{/if}
						{#each proposal.checklist ?? [] as item (item)}<small class="check">☐ {item}</small>{/each}</li>
				{:else if proposal.op === 'update_ticket'}
					<li>{#if proposal.title}<span class="t">제목 → {proposal.title}</span>{/if}{#if proposal.kind}<small>종류 → {KIND_LABEL[proposal.kind]}</small>{/if}{#if proposal.due !== undefined}<small>마감 → {proposal.due || '없음'}</small>{/if}{#if proposal.body}<q class="body">{proposal.body.slice(0, 400)}{proposal.body.length > 400 ? '…' : ''}</q>{/if}</li>
				{:else if proposal.op === 'move_ticket'}
					<li><span class="t">{proposal.ticket}</span><small>→ {STATUS_LABEL[proposal.status]}</small></li>
				{:else if proposal.op === 'add_evidence'}
					{#each proposal.papers as paper (paper.arxivId + (paper.page ?? '') + (paper.quote ?? ''))}
						<li><span class="t">{paper.title ?? titles[paper.arxivId] ?? `arXiv ${paper.arxivId}`}</span><small>{paper.arxivId}{paper.page ? ` · p.${paper.page}` : ''}</small>{#if paper.quote}<q>{paper.quote.slice(0, 140)}{paper.quote.length > 140 ? '…' : ''}</q>{/if}</li>
					{/each}
				{:else}
					{#each evidenceOf(proposal) as evidence, i (proposal.evidence[i])}
						<li>{#if evidence}<span class="t">{evidence.paper.title}</span><small>{evidence.page ? `p.${evidence.page}` : '논문 전체'}</small>{#if evidence.quote}<q>{evidence.quote.slice(0, 140)}</q>{/if}{:else}<span class="t missing">{details[proposal.project] === undefined ? '불러오는 중…' : '찾을 수 없는 근거예요'}</span>{/if}</li>
					{/each}
				{/if}
			</ul>
			{#if state?.status === 'applied'}
				<p class="ok" role="status">✓ {state.summary}{#if state.projectId} · <a href={state.ticketId ? `/projects/${state.projectId}?tab=tickets&ticket=${state.ticketId}` : state.noteId || state.memory ? `/projects/${state.projectId}?tab=notes` : `/projects/${state.projectId}`}>{state.ticketId ? '티켓 보기' : state.noteId || state.memory ? '노트 보기' : '프로젝트 보기'}</a>{/if}</p>
			{:else if state?.status === 'dismissed'}
				<p class="muted">무시했어요</p>
			{:else}
				{#if errors[index]}<p class="err" role="alert">{errors[index]}</p>{/if}
				<footer>
					<button type="button" class="go" disabled={busy !== null} onclick={() => apply(index)}>{busy === index ? '적용하는 중…' : proposal.op === 'remove_evidence' ? '삭제 적용' : '적용'}</button>
					<button type="button" class="skip" disabled={busy !== null} onclick={() => remember(index, { status: 'dismissed' })}>무시</button>
					<small>승인하기 전에는 아무것도 바뀌지 않아요</small>
				</footer>
			{/if}
		</section>
	{/each}
</div>

<style>
	.proposals { display:flex; flex-direction:column; gap:10px; margin-top:12px; }
	.card { border:1px solid #d7e2fa; background:#f3f6fe; border-radius:14px; padding:12px 14px; display:flex; flex-direction:column; gap:8px; font-size:13.5px; }
	.card.done { border-color:#bfe3cd; background:#f1faf5; }
	.card.danger { border-color:#f0c9c5; background:#fdf3f2; }
	header { display:flex; flex-wrap:wrap; align-items:center; gap:8px; }
	.kind { height:22px; display:inline-flex; align-items:center; padding:0 8px; border-radius:11px; background:#e8eefc; color:#1f48a3; font-size:11.5px; font-weight:700; }
	.danger .kind { background:#fdecea; color:#b3261e; }
	b { font-weight:600; min-width:0; overflow-wrap:anywhere; }
	ul { list-style:none; margin:0; padding:0; display:flex; flex-direction:column; gap:6px; }
	li { display:flex; flex-wrap:wrap; gap:2px 8px; padding:6px 9px; border-radius:9px; background:#fff; border:1px solid #e6e6e8; }
	.t { font-weight:600; min-width:0; overflow-wrap:anywhere; } .missing { color:#b3261e; font-weight:500; }
	small { color:#8a8a90; font-size:11.5px; }
	q.body { font-style:normal; font-family:inherit; white-space:pre-wrap; border-left-color:#c4c4ca; }
	.check { flex-basis:100%; }
	q { flex-basis:100%; font-family:Georgia,'Times New Roman',serif; font-style:italic; font-size:12.5px; color:#3a3a3e; border-left:3px solid #e0a800; padding-left:8px; }
	footer { display:flex; flex-wrap:wrap; align-items:center; gap:8px; }
	.go { height:32px; padding:0 14px; border:0; border-radius:8px; background:#1a1a1c; color:#fff; font:inherit; font-weight:600; cursor:pointer; }
	.danger .go { background:#b3261e; }
	.go:disabled, .skip:disabled { opacity:.5; cursor:default; }
	.skip { height:32px; padding:0 12px; border:1px solid #dcdce0; border-radius:8px; background:#fff; font:inherit; font-weight:600; cursor:pointer; }
	.ok { margin:0; color:#17693f; font-weight:600; } .ok a { color:#1f48a3; }
	.muted { margin:0; color:#8a8a90; } .err { margin:0; color:#b3261e; }
</style>
