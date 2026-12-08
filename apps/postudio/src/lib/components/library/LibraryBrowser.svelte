<script lang="ts">
 import { onMount, type Snippet } from 'svelte';
 import { activityUrl, archiveRequest, errorMessage, pdfUrl, safeSourceUrl, type LibraryClient, type PaperSummary, type PaperDetail, type ArchiveRequest, type ArchiveResponse } from '$lib/library/client';
 let { client, fixture = false, initialPaperId = null, onopenpdf, sharing }: { client: LibraryClient; fixture?: boolean; initialPaperId?: string | null; onopenpdf?: (paper: PaperSummary) => void; sharing?: Snippet } = $props();
 import { ensurePaperMetadata, paperMeta, type PaperMeta } from '$lib/library/paper-metadata';
 import AddToProject from '$lib/components/projects/AddToProject.svelte';
 import { projectsApi, type PaperProject } from '$lib/projects';
 let inProjects = $state.raw<PaperProject[]>([]);
 $effect(() => {
  const paper = detail?.paper;
  inProjects = [];
  if (!paper) return;
  let cancelled = false;
  void projectsApi.byPaper({ arxivId: paper.arxivId ?? undefined, doi: paper.doi ?? undefined, paperId: paper.paperId }).then((found) => { if (!cancelled) inProjects = found; }).catch(() => {});
  return () => { cancelled = true; };
 });
 // Records captured from tool activity can lack a title/authors; the reader tab fills them from arXiv, so the list does too.
 const metaFor = (paper: PaperSummary): PaperMeta | undefined => paper.arxivId ? ($paperMeta[paper.arxivId] ?? $paperMeta[paper.arxivId.replace(/v[1-9]\d*$/, '')]) : undefined;
 const needsMeta = (paper: PaperSummary) => !!paper.arxivId && (!paper.authors.length || /^arXiv[\s:]?\d{4}\.\d{4,5}/i.test(paper.title.trim()));
 const titleOf = (paper: PaperSummary) => (needsMeta(paper) && metaFor(paper)?.title) || paper.title;
 const authorsOf = (paper: PaperSummary) => paper.authors.length ? paper.authors : metaFor(paper)?.authors ?? [];
 let papers = $state.raw<PaperSummary[]>([]);
 let nextCursor = $state<string | null>(null);
 let query = $state('');
 let appliedQuery = $state('');
 let viewState = $state<'discovered' | 'saved'>('discovered');
 let loading = $state(false);
 let listError = $state('');
 let detail = $state.raw<PaperDetail | null>(null);
 $effect(() => {
  const ids = [...papers, ...(detail ? [detail.paper] : [])].filter((paper) => needsMeta(paper) && !metaFor(paper)).map((paper) => paper.arxivId!);
  if (ids.length) void ensurePaperMetadata(ids);
 });
 let detailLoading = $state(false);
 let detailError = $state('');
 let activeId = $state<string | null>(null);
 let selected = $state.raw<PaperSummary[]>([]);
 let confirming = $state(false);
 let pending = $state.raw<ArchiveRequest | null>(null);
 let results = $state.raw<ArchiveResponse | null>(null);
 let archiving = $state(false);
 let archiveError = $state('');
 let listGeneration = 0;
 let detailGeneration = 0;
 const selectionLocked = $derived(archiving || pending !== null);
 const labels = { discovered: '발견', body_read: '본문 읽기', opened: '열기', cited: '인용' };
 function date(value: number) { return new Date(value).toLocaleString('ko-KR'); }
 async function load(more = false) {
  const generation = ++listGeneration;
  loading = true; listError = '';
  if (!more) { papers = []; nextCursor = null; }
  try {
   const response = await client.list({ q: appliedQuery, state: viewState, limit: 25, cursor: more ? nextCursor ?? undefined : undefined });
   if (generation !== listGeneration) return;
   papers = more ? [...papers, ...response.papers.filter((p) => !papers.some((old) => old.paperId === p.paperId))] : response.papers;
   nextCursor = response.nextCursor;
  } catch (error) { if (generation === listGeneration) listError = errorMessage(error); }
  finally { if (generation === listGeneration) loading = false; }
 }
 function search(event: SubmitEvent) { event.preventDefault(); appliedQuery = query.trim(); void load(); }
 function changeState(value: 'discovered' | 'saved') { viewState = value; void load(); }
 async function openDetail(paperId: string) {
  const generation = ++detailGeneration;
  activeId = paperId; detail = null; detailError = ''; detailLoading = true;
  try { const response = await client.detail(paperId); if (generation === detailGeneration) detail = response; }
  catch (error) { if (generation === detailGeneration) detailError = errorMessage(error); }
  finally { if (generation === detailGeneration) detailLoading = false; }
 }
 function toggle(paper: PaperSummary) {
  if (selectionLocked) return;
  results = null; confirming = false; archiveError = '';
  selected = selected.some((p) => p.paperId === paper.paperId) ? selected.filter((p) => p.paperId !== paper.paperId) : selected.length < 50 ? [...selected, paper] : selected;
 }
 async function archive() {
  if (archiving || !selected.length) return;
  pending ??= archiveRequest(selected.map((p) => p.paperId));
  archiving = true; archiveError = '';
  try {
   const response = await client.archive(pending);
   results = response; pending = null; confirming = false;
   const saved = new Set(response.results.filter((r) => r.status !== 'failed').map((r) => r.paperId));
   selected = selected.filter((p) => !saved.has(p.paperId));
   if (detail && saved.has(detail.paper.paperId)) detail = { ...detail, paper: { ...detail.paper, saved: true } };
   await load();
  } catch (error) { archiveError = `${errorMessage(error)} 결과가 불확실해요. 같은 요청 ID와 선택으로 다시 확인할 수 있어요.`; }
  finally { archiving = false; }
 }
 $effect(() => { if (initialPaperId) void openDetail(initialPaperId); });
 onMount(() => {
  void load();
  return () => { listGeneration++; detailGeneration++; };
 });
</script>

<div class="library">
 <header>
  <p class="eyebrow">Postudio · 서재</p><h1>논문 서재</h1>
  {#if fixture}<p class="notice">예시 데이터 · 메모리에서만 동작하며 새로고침하면 초기화됩니다.</p>{:else if sharing}{@render sharing()}{:else}<p class="notice">이 기기의 로컬 서재</p>{/if}
  <p class="muted">채팅에서 찾은 논문을 모아 보고, 제목·저자·식별자로 검색할 수 있어요.</p>
 </header>
 <div class="library-grid">
 <div class="library-main">
 <section aria-label="문헌 목록" class="listing">
  <div class="toolbar">
   <div class="tabs" aria-label="목록 범위">
    <button aria-pressed={viewState === 'discovered'} onclick={() => changeState('discovered')}>최근 발견 · 전체</button>
    <button aria-pressed={viewState === 'saved'} onclick={() => changeState('saved')}>보관함</button>
   </div>
   <button disabled={loading} onclick={() => void load()}>새로고침</button>
  </div>
  <form onsubmit={search} class="search">
   <label for="library-query">제목 · 저자 · DOI · arXiv ID 검색</label>
   <div><input id="library-query" type="search" bind:value={query} placeholder="로컬 서재에서 검색" /><button type="submit">검색</button></div>
  </form>
  {#if listError}<p role="alert">{listError} <button onclick={() => void load()}>다시 시도</button></p>{/if}
  {#if loading && !papers.length}<p role="status">문헌을 불러오는 중…</p>{/if}
  {#if !loading && !listError && !papers.length}<p class="empty">{appliedQuery ? '검색 결과가 없어요. 다른 제목이나 식별자로 검색해 보세요.' : viewState === 'saved' ? '아직 보관한 문헌이 없어요. 최근 발견에서 선택해 보관하세요.' : '아직 모인 논문이 없어요. 채팅에서 논문을 검색해 보세요.'}</p>{/if}
  <ul class="papers">
   {#each papers as paper (paper.paperId)}
    <li class:active={activeId === paper.paperId}>
     <input type="checkbox" aria-label={`${titleOf(paper)} 보관 선택`} checked={selected.some((p) => p.paperId === paper.paperId)} disabled={selectionLocked || (selected.length >= 50 && !selected.some((p) => p.paperId === paper.paperId))} onchange={() => toggle(paper)} />
     <div class="paper-copy"><button class="title" onclick={() => void openDetail(paper.paperId)}>{titleOf(paper)}</button><p>{authorsOf(paper).join(', ') || '저자 정보 없음'}</p><p class="muted">{paper.arxivId ? `arXiv:${paper.arxivId}` : paper.doi ?? '식별자 없음'} · <span class="badge" class:saved={paper.saved}>{paper.saved ? '보관됨' : '발견됨'}</span> · 최근 활동 {date(paper.lastActivityAtUnixMs)}</p></div>
    </li>
   {/each}
  </ul>
  {#if nextCursor}<button disabled={loading} onclick={() => void load(true)}>{loading ? '불러오는 중…' : '더 보기'}</button>{/if}
 </section>

 {#if selected.length || results || pending}
  <section class="batch" aria-label="보관 선택 확인">
   <h2>{selected.length}편 보관 선택 <span class="muted">/ 최대 50편</span></h2>
   <p>명시적으로 보관한 문헌만 보관함에 표시됩니다. PDF 다운로드나 공유는 하지 않아요.</p>
   <ul>{#each selected as paper (paper.paperId)}<li>{paper.title} <button disabled={selectionLocked} aria-label={`${paper.title} 선택 제외`} onclick={() => toggle(paper)}>제외</button></li>{/each}</ul>
   {#if archiveError}<p role="alert">{archiveError}</p>{/if}
   {#if pending}<p class="muted">요청 ID: {pending.requestId} · 확인 전까지 선택을 유지합니다.</p>{/if}
   {#if selected.length}
    {#if confirming || pending}<p>선택한 {selected.length}편을 로컬 보관함에 보관할까요?</p><button disabled={archiving} onclick={() => void archive()}>{archiving ? '보관 결과 확인 중…' : pending ? '동일 요청으로 다시 확인' : '보관 확정'}</button>{#if !pending}<button disabled={archiving} onclick={() => confirming = false}>취소</button>{/if}
    {:else}<button onclick={() => confirming = true}>선택한 {selected.length}편 보관 검토</button>{/if}
   {/if}
   {#if results}
    <div role="status"><h3>보관 결과</h3><ul>{#each results.results as result (result.paperId)}<li>{papers.find((p) => p.paperId === result.paperId)?.title ?? result.paperId}: {result.status === 'saved' ? '보관 완료' : result.status === 'already_saved' ? '이미 보관됨' : `실패 (${result.error ?? 'unknown_error'})`}</li>{/each}</ul><p class="muted">실패 항목은 선택에 남아 있어요. 다시 검토하면 새 요청으로 시도합니다.</p></div>
   {/if}
  </section>
 {/if}

 </div>
 {#if activeId}
  <section class="detail" aria-label="문헌 상세" aria-busy={detailLoading}>
   <div class="toolbar"><h2>문헌 상세</h2><button onclick={() => { activeId = null; detail = null; detailGeneration++; detailLoading = false; }}>상세 닫기</button></div>
   {#if detailLoading}<p role="status">상세 정보를 불러오는 중…</p>{/if}
   {#if detailError}<p role="alert">{detailError}</p><button onclick={() => activeId && void openDetail(activeId)}>상세 다시 불러오기</button>{/if}
   {#if detail}
    <h3>{titleOf(detail.paper)}</h3><p>{authorsOf(detail.paper).join(', ') || '저자 정보 없음'}</p>
    <p>{detail.paper.saved ? '보관됨' : '발견됨'} · {detail.paper.venue ?? '발행처 정보 없음'} · {detail.paper.publishedAt ?? '발행일 정보 없음'}</p>
    <p class="muted">{detail.paper.arxivId ? `arXiv:${detail.paper.arxivId}` : ''} {detail.paper.doi ? `DOI:${detail.paper.doi}` : ''}</p>
    {#if inProjects.length}<p class="project-chips">{#each inProjects as found (found.projectId)}<a class="project-chip" href={`/projects/${found.projectId}`}>프로젝트: {found.name} · 근거 {found.evidenceCount}</a>{/each}</p>{/if}
    {#if detail.paper.arxivId || detail.paper.doi}<p><AddToProject label="프로젝트에 근거로 추가" build={() => ({ paper: { ...(detail!.paper.arxivId ? { arxivId: detail!.paper.arxivId } : {}), ...(detail!.paper.doi ? { doi: detail!.paper.doi } : {}), title: titleOf(detail!.paper) }, origin: 'library' })} /></p>{/if}
    <div class="toolbar">
     <button disabled={selectionLocked || (!selected.some((p) => p.paperId === detail?.paper.paperId) && selected.length >= 50)} onclick={() => detail && toggle(detail.paper)}>{selected.some((p) => p.paperId === detail?.paper.paperId) ? '보관 선택 제외' : detail.paper.saved ? '보관함에 있음 · 다시 선택' : '보관 선택'}</button>
     {#if pdfUrl(detail.paper.arxivId)}
      {#if onopenpdf}<button onclick={() => detail && onopenpdf?.(detail.paper)}>PDF 열기</button>
      {:else}<a href={pdfUrl(detail.paper.arxivId)!} target="_blank" rel="noopener noreferrer">PDF 열기 (새 탭)</a>{/if}
      <span class="muted">공개 arXiv PDF · 제공되지 않을 수 있어요.</span>
     {:else}<p class="muted">PDF 미지원 · 현재는 유효한 최신 형식의 arXiv ID만 지원합니다.</p>{/if}
     {#if safeSourceUrl(detail.paper.sourceUrl)}<a href={safeSourceUrl(detail.paper.sourceUrl)!} target="_blank" rel="noopener noreferrer">출처 보기</a>{/if}
    </div>
    <h3>관련 활동과 채팅</h3>
    {#if !detail.activities.length}<p class="muted">연결된 활동이 없어요.</p>{/if}
    <ul>{#each detail.activities as activity (activity.activityId)}<li>{labels[activity.kind]} · {date(activity.atUnixMs)} {#if activityUrl(activity)}<a href={activityUrl(activity)!}>관련 채팅 열기</a>{:else}<span class="muted">채팅 연결 없음</span>{/if}</li>{/each}</ul>
    <h3>메모</h3><p class="muted">Phase 1 메모는 읽기 전용입니다. 활동과 메모는 서버가 반환한 범위만 표시합니다.</p>
    {#if !detail.notes.length}<p>메모가 없어요.</p>{/if}
    {#each detail.notes as note (note.noteId)}<article class="note"><p>{note.text}</p><small>수정 {date(note.updatedAtUnixMs)}</small></article>{/each}
   {/if}
  </section>
 {:else}<aside class="detail-placeholder">문헌을 선택하면 서지 정보, 관련 채팅과 메모를 확인할 수 있어요.</aside>{/if}
 </div>
</div>

<style>
 .library { --lib-line: #e6e6e8; --lib-blue: #2b59c3; --lib-blue-soft: #f3f6fe; --lib-bg: #fff; --lib-memo: #fffbea; --lib-memo-line: #f3e7b8; max-width: 72rem; margin: 0 auto; padding: 1.5rem; font-size: .9rem; line-height: 1.6; }
 :global(.dark) .library { --lib-line: #38383d; --lib-blue: #8aaaff; --lib-blue-soft: #242c42; --lib-bg: #18181b; --lib-memo: #312c1c; --lib-memo-line: #62562e; }
 .library { container: library / inline-size; }
 .library-grid { display: grid; grid-template-columns: minmax(0, 1fr); gap: 16px; align-items: start; }
 .detail-placeholder { display: none; }
 @container library (min-width: 720px) {
  .library-grid { grid-template-columns: minmax(0, 1fr) minmax(300px, 380px); }
  .detail-placeholder { display: block; }
 }
 @container library (max-width: 719px) {
  .detail { grid-row: 1; }
 }
 .library-main { min-width: 0; } .detail-placeholder { border: 1px dashed var(--lib-line); border-radius: 14px; padding: 24px; margin-top: 1rem; opacity: .65; font-size: 13px; }
 .badge { display: inline-flex; border-radius: 10px; padding: 0 7px; background: var(--lib-blue-soft); color: var(--lib-blue); font-size: 11px; font-weight: 600; } .badge.saved { background: #2fa35f18; color: #24824c; }
 .detail { background: var(--lib-bg); border-radius: 14px; padding: 18px; } .detail h3 { font-size: 14px; } .detail li { border: 1px solid var(--lib-line); padding: 8px 10px; border-radius: 10px; }
 .detail ul { list-style: none; padding: 0; }
 h1 { font-size: 1.75rem; font-weight: 650; } h2 { font-size: 1.1rem; font-weight: 600; } h3 { font-weight: 600; margin-top: 1rem; }
 .eyebrow,.muted,small { opacity: .7; font-size: .8rem; } .notice { background: #c48b1920; border: 1px solid #c48b1960; padding: .6rem .8rem; border-radius: .5rem; margin: .7rem 0; }
 section { border: 1px solid var(--lib-line); border-radius: .7rem; padding: 1rem; margin-top: 1rem; min-width: 0; }
 .toolbar,.tabs,.search div { display: flex; flex-wrap: wrap; gap: .5rem; align-items: center; } .toolbar { justify-content: space-between; }
 button,a { border-radius: .35rem; } button { border: 1px solid #8886; padding: .35rem .65rem; cursor: pointer; } button:hover,a:hover { background: #8882; } button:disabled { opacity: .45; cursor: not-allowed; }
 .tabs button { border-radius: 15px; font-size: 12.5px; font-weight: 600; } button[aria-pressed=true] { background: #1a1a1c; color: #fff; border-color: #1a1a1c; font-weight: 600; } a { color: var(--lib-blue); text-decoration: underline; padding: .2rem; }
 .search { margin: 1rem 0; } .search label { display: block; margin-bottom: .3rem; } input[type=search] { border: 1px solid #8886; border-radius: .35rem; padding: .4rem .6rem; min-width: 0; flex: 1; background: transparent; }
 .papers { list-style: none; padding: 0; } .papers li { display: flex; gap: .7rem; border: 1px solid var(--lib-line); border-radius: 12px; padding: 12px 14px; margin-bottom: 6px; align-items: start; background: var(--lib-bg); } .papers input { margin-top: .5rem; } .papers li.active { background: var(--lib-blue-soft); border-color: var(--lib-blue); }
 .paper-copy { min-width: 0; } .title { text-align: left; border: 0; padding: 0; font-weight: 600; font-size: 14px; line-height: 1.4; } p,li { overflow-wrap: anywhere; } .empty { padding: 2rem .5rem; } .note { padding: 10px 12px; border: 1px solid var(--lib-memo-line); border-radius: 10px; background: var(--lib-memo); margin-top: .7rem; } .note p { white-space: pre-wrap; }
 [role=alert] { color: #c74848; margin: .8rem 0; } .batch li,.detail li { margin: .5rem 0; } button:focus-visible,a:focus-visible,input:focus-visible { outline: 2px solid #4383dc; outline-offset: 3px; }
 @media (max-width: 480px) { .library { padding: .8rem; } section { padding: .7rem; } }
 .project-chips { display:flex; flex-wrap:wrap; gap:6px; margin:6px 0; }
 .project-chip { display:inline-flex; align-items:center; height:24px; padding:0 9px; border-radius:12px; background:#e8eefc; color:#1f48a3; font-size:12px; font-weight:600; text-decoration:none; }
</style>
