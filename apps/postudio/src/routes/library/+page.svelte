<script lang="ts">
 import { onMount } from 'svelte';
 import { page } from '$app/state';
 import LibraryBrowser from '$lib/components/library/LibraryBrowser.svelte';
 import LibrarySharing from '$lib/components/library/LibrarySharing.svelte';
 import { projectsApi } from '$lib/projects';
 import { deletePaperPdf, libraryClient, paperForViewer, paperPdfStatus, safeSourceUrl, uploadPaperPdf, type PaperSummary } from '$lib/library/client';
 import PaperReader from '$lib/components/library/reader/PaperReader.svelte';
 import ReferenceLookup from '$lib/components/library/references/ReferenceLookup.svelte';
 import type { PaperSelectionAnchor, ReaderLocation } from '$lib/components/library/reader/reader-state';
 import { pushReader, backReader, navigationSnapshot, readNavigation, type ReaderFrame } from '$lib/library/reference-navigation';
 import { fixtureLibraryClient } from '$lib/library/fixture';
 import { closeChatPaper, showChatPaper, trackChatPaper } from '$lib/library/chat-reader';
 let frames = $state.raw<ReaderFrame[]>([]);
 const openedPaper = $derived(frames.at(-1)?.paper ?? null);
 const currentLocation = $derived(frames.at(-1)?.location ?? null);
 let mobilePanel = $state<'library' | 'paper'>('library');
 let selection = $state.raw<PaperSelectionAnchor | null>(null);
 let openError = $state(''), opening = $state(false), restored = $state(false);
 let navigationRevision = 0;
 // A saved project evidence asks the reader to show its page and quote.
 let focus = $state.raw<{ page: number; quote?: string } | null>(null);
 async function loadFocus() {
  const project = page.url.searchParams.get('project'), evidenceId = page.url.searchParams.get('evidence');
  if (!project || !evidenceId) return;
  try {
   const evidence = (await projectsApi.get(project)).evidence.find((e) => e.id === evidenceId);
   if (evidence?.page || evidence?.quote) focus = { page: evidence.page ?? 1, ...(evidence.quote ? { quote: evidence.quote } : {}) };
  } catch { /* The paper still opens; only the place is lost. */ }
 }
 // Papers without a public arXiv copy: the owner can attach a PDF they downloaded themselves.
 let uploadedFor = $state<string | null>(null), uploadBusy = $state(false), uploadError = $state('');
 $effect(() => {
  const paper = openedPaper;
  uploadedFor = null; uploadError = '';
  if (!paper || paper.arxivId || fixture || paper.paperId.startsWith('preview:')) return;
  const abort = new AbortController();
  paperPdfStatus(paper.paperId, abort.signal).then((status) => { if (!abort.signal.aborted && status.hasPdf) uploadedFor = paper.paperId; }).catch(() => {});
  return () => abort.abort();
 });
 async function pickPdf(paper: PaperSummary, input: HTMLInputElement) {
  const file = input.files?.[0];
  input.value = '';
  if (!file) return;
  uploadBusy = true; uploadError = '';
  try { await uploadPaperPdf(paper.paperId, file); if (openedPaper?.paperId === paper.paperId) uploadedFor = paper.paperId; }
  catch (error) { uploadError = error instanceof Error ? error.message : 'PDF를 올리지 못했어요.'; }
  finally { uploadBusy = false; }
 }
 async function removePdf(paper: PaperSummary) {
  uploadBusy = true; uploadError = '';
  try { await deletePaperPdf(paper.paperId); if (openedPaper?.paperId === paper.paperId) uploadedFor = null; }
  catch (error) { uploadError = error instanceof Error ? error.message : 'PDF를 지우지 못했어요.'; }
  finally { uploadBusy = false; }
 }
 // Fixtures require an explicit development URL; API failures never switch data sources.
 const fixture = $derived(import.meta.env.DEV && page.url.searchParams.get('fixture') === '1');
 const client = $derived(fixture ? fixtureLibraryClient() : libraryClient());
 const storageKey = 'postudio:library-reference-navigation:v1';
 function pinFrame(frame: ReaderFrame | undefined) {
  if (!fixture && frame?.paper.arxivId) showChatPaper({ arxivId: frame.paper.arxivId, title: frame.paper.title }, 'chat', frame.location);
 }
 function openPdf(paper: PaperSummary) { navigationRevision++; frames = pushReader(frames, paper); pinFrame(frames.at(-1)); mobilePanel = 'paper'; openError = ''; }
 function closePdf() {
  const id = openedPaper?.arxivId;
  if (id) closeChatPaper(id);
  navigationRevision++; frames = []; selection = null; mobilePanel = 'library';
 }
 function goBack() { navigationRevision++; frames = backReader(frames); pinFrame(frames.at(-1)); mobilePanel = frames.length ? 'paper' : 'library'; }
 function trackPosition(location: ReaderLocation) {
  const frame = frames.at(-1);
  if (!frame || frame.paper.arxivId !== location.arxivId) return;
  frames = [...frames.slice(0, -1), { paper: frame.paper, location }];
  if (!fixture) trackChatPaper(location);
 }
 function selectedReference(anchor: PaperSelectionAnchor) { selection = anchor; mobilePanel = 'library'; }
 async function openReference(paperId: string) {
  const revision = ++navigationRevision;
  opening = true; openError = '';
  try {
   const detail = await client.detail(paperId);
   if (revision === navigationRevision) openPdf(detail.paper);
  } catch { if (revision === navigationRevision) openError = 'Could not open this local reference. Your source reader was kept unchanged.'; }
  finally { opening = false; }
 }
 onMount(() => {
  let cancelled = false;
  const revision = navigationRevision;
  async function restore() {
   try {
    const arxiv = page.url.searchParams.get('arxiv');
    if (!fixture && arxiv) {
     opening = true;
     const paper = await paperForViewer(client, arxiv);
     if (!cancelled && revision === navigationRevision) {
      if (paper) { openPdf(paper); await loadFocus(); }
      else openError = '이 arXiv 식별자는 PDF 뷰어에서 열 수 없어요.';
     }
     return;
    }
    const savedPaper = page.url.searchParams.get('paper');
    if (!fixture && savedPaper && page.url.searchParams.get('evidence')) {
     opening = true;
     const detail = await client.detail(savedPaper);
     if (!cancelled && revision === navigationRevision) { openPdf(detail.paper); await loadFocus(); }
     return;
    }
    const saved = readNavigation(JSON.parse(sessionStorage.getItem(storageKey) ?? 'null'));
    if (!fixture && saved?.frames.length) {
     // Reauthorize every persisted opaque ID; never trust persisted bibliographic labels.
     const details = await Promise.all(saved.frames.map(async (frame) => ({ paper: (await client.detail(frame.paperId)).paper, location: frame.location })));
     if (!cancelled && revision === navigationRevision) { frames = details; mobilePanel = saved.mobilePanel; }
    }
   } catch { /* Missing/unauthorized records or disabled session storage: keep the live library. */ }
   finally { if (!cancelled) { opening = false; restored = true; } }
  }
  void restore();
  return () => { cancelled = true; };
 });
 $effect(() => {
  if (!restored || fixture || frames.some(({ paper }) => paper.paperId.startsWith('preview:'))) return;
  try { sessionStorage.setItem(storageKey, JSON.stringify(navigationSnapshot(frames, mobilePanel))); } catch { /* Best effort, this tab only. */ }
 });
</script>

<svelte:head><title>논문 서재 · Postudio</title></svelte:head>
<div class="flex min-h-0 min-w-0 flex-1 flex-col">
 {#if openedPaper}
  <nav aria-label="논문 뷰어 이동" class="flex flex-wrap items-center gap-2 border-b border-neutral-200 px-3 py-1 dark:border-neutral-800">
   {#if frames.length > 1}<button type="button" disabled={opening} class="min-h-10 shrink-0 rounded border px-3 disabled:opacity-40" onclick={goBack}>← 이전 논문</button>{/if}
   <span class="min-w-0 flex-1 truncate text-sm font-semibold" title={openedPaper.title}>{openedPaper.title}</span>
   <button type="button" class="size-8 shrink-0 rounded-lg text-lg hover:bg-neutral-200/70 dark:hover:bg-neutral-800" aria-label="PDF 닫기" title="PDF 닫기" onclick={closePdf}>×</button>
   <div class="flex gap-2 lg:hidden">
    <button type="button" aria-pressed={mobilePanel === 'library'} class="min-h-10 rounded px-3 aria-pressed:bg-neutral-200 dark:aria-pressed:bg-neutral-800" onclick={() => (mobilePanel = 'library')}>서재 / 참고문헌</button>
    <button type="button" aria-pressed={mobilePanel === 'paper'} class="min-h-10 rounded px-3 aria-pressed:bg-neutral-200 dark:aria-pressed:bg-neutral-800" onclick={() => (mobilePanel = 'paper')}>논문</button>
   </div>
  </nav>
 {/if}
 {#if opening && !openedPaper}<p role="status" class="p-3">논문을 여는 중이에요.</p>{/if}
 {#if openError}<p role="alert" class="p-3">{openError}</p>{/if}
 <div class="flex min-h-0 min-w-0 flex-1">
  <div class={['min-h-0 min-w-0 flex-1 overflow-y-auto', openedPaper && mobilePanel === 'paper' && 'hidden lg:block']}>
   {#if selection}
    {#key selection}<ReferenceLookup {selection} onopen={openReference} onclose={() => selection = null} />{/key}
   {:else if openedPaper}
    <p class="border-b p-3 text-sm">PDF에서 실제 참고문헌 행을 선택한 뒤 ‘참고문헌 행으로 검토’를 누르세요. 본문의 인용 번호만으로 문헌을 추측하지 않아요.</p>
   {/if}
   {#key client}<LibraryBrowser {client} {fixture} initialPaperId={page.url.searchParams.get('paper')} onopenpdf={fixture ? undefined : openPdf}>{#snippet sharing()}<LibrarySharing />{/snippet}</LibraryBrowser>{/key}
  </div>
  {#if openedPaper}
   <div class={['min-h-0 min-w-0 w-full border-l border-neutral-200 lg:w-[55%] dark:border-neutral-800', mobilePanel !== 'paper' && 'hidden lg:block']}>
    {#key openedPaper.paperId}
     {#if openedPaper.arxivId}
      <PaperReader arxivId={openedPaper.arxivId} title={openedPaper.title} bare {focus} initialLocation={currentLocation} onposition={trackPosition} onselect={selectedReference} onopenreference={openReference} onclose={closePdf} />
     {:else if uploadedFor === openedPaper.paperId}
      <div class="flex h-full min-h-0 flex-col">
       <div class="flex items-center gap-2 border-b border-neutral-200 px-3 py-1.5 text-sm dark:border-neutral-800"><span class="min-w-0 flex-1 truncate">내가 올린 PDF · 이 기기에만 저장돼요</span><button type="button" disabled={uploadBusy} title="PDF 파일만 지워요. 그동안 한 필기는 남아 있고, 같은 PDF를 다시 올리면 이어서 보여요." class="rounded border px-2 py-1 text-xs disabled:opacity-40" onclick={() => removePdf(openedPaper!)}>올린 PDF 지우기</button></div>
       {#if uploadError}<p role="alert" class="px-3 py-1 text-sm text-red-700">{uploadError}</p>{/if}
       <div class="min-h-0 flex-1"><PaperReader arxivId={`upload:${openedPaper.paperId}`} uploadedPaperId={openedPaper.paperId} title={openedPaper.title} bare {focus} onclose={closePdf} /></div>
      </div>
     {:else}
      <section aria-label="PDF 없는 논문" class="space-y-3 p-4">
       <h2 class="font-semibold">{openedPaper.title}</h2><p>{openedPaper.authors.join(', ')}</p>
       <p class="text-sm">공개 arXiv PDF가 없는 논문이에요. 출처에서 PDF를 받았다면 여기에 올려서 바로 읽을 수 있어요. 파일은 이 기기에만 저장되고 동기화·공유되지 않아요.</p>
       {#if !fixture && !openedPaper.paperId.startsWith('preview:')}
        <label class="inline-flex min-h-10 cursor-pointer items-center rounded border px-3 font-semibold aria-disabled:opacity-40" aria-disabled={uploadBusy}>
         {uploadBusy ? '올리는 중…' : 'PDF 올려서 보기'}
         <input type="file" accept="application/pdf,.pdf" class="sr-only" disabled={uploadBusy} onchange={(event) => pickPdf(openedPaper!, event.currentTarget)} />
        </label>
        <p class="text-xs text-neutral-600">PDF 파일만, 최대 40 MiB. 형광펜·펜·메모는 쓸 수 있고 이 기기에만 저장돼요. 채팅 근거 연결은 arXiv 논문에서만 돼요.</p>
       {/if}
       {#if uploadError}<p role="alert" class="text-sm text-red-700">{uploadError}</p>{/if}
       {#if safeSourceUrl(openedPaper.sourceUrl)}<p><a class="underline" href={safeSourceUrl(openedPaper.sourceUrl)!} target="_blank" rel="noopener noreferrer">출처 링크 ↗</a></p>{/if}
       <button type="button" class="rounded border p-2" onclick={closePdf}>리더 닫기</button>
      </section>
     {/if}
    {/key}
   </div>
  {/if}
 </div>
</div>
