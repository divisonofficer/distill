<script lang="ts">
 import { onMount } from 'svelte';
 import { page } from '$app/state';
 import LibraryBrowser from '$lib/components/library/LibraryBrowser.svelte';
 import { libraryClient, safeSourceUrl, type PaperSummary } from '$lib/library/client';
 import PaperReader from '$lib/components/library/reader/PaperReader.svelte';
 import ReferenceLookup from '$lib/components/library/references/ReferenceLookup.svelte';
 import type { PaperSelectionAnchor, ReaderLocation } from '$lib/components/library/reader/reader-state';
 import { pushReader, backReader, navigationSnapshot, readNavigation, type ReaderFrame } from '$lib/library/reference-navigation';
 import { fixtureLibraryClient } from '$lib/library/fixture';
 let frames = $state.raw<ReaderFrame[]>([]);
 const openedPaper = $derived(frames.at(-1)?.paper ?? null);
 const currentLocation = $derived(frames.at(-1)?.location ?? null);
 let mobilePanel = $state<'library' | 'paper'>('library');
 let selection = $state.raw<PaperSelectionAnchor | null>(null);
 let openError = $state(''), opening = $state(false), restored = $state(false);
 let navigationRevision = 0;
 // Fixtures require an explicit development URL; API failures never switch data sources.
 const fixture = $derived(import.meta.env.DEV && page.url.searchParams.get('fixture') === '1');
 const client = $derived(fixture ? fixtureLibraryClient() : libraryClient());
 const storageKey = 'postudio:library-reference-navigation:v1';
 function openPdf(paper: PaperSummary) { navigationRevision++; frames = pushReader(frames, paper); mobilePanel = 'paper'; openError = ''; }
 function closePdf() { navigationRevision++; frames = []; selection = null; mobilePanel = 'library'; }
 function goBack() { navigationRevision++; frames = backReader(frames); mobilePanel = frames.length ? 'paper' : 'library'; }
 function trackPosition(location: ReaderLocation) {
  const frame = frames.at(-1);
  if (!frame || frame.paper.arxivId !== location.arxivId) return;
  frames = [...frames.slice(0, -1), { paper: frame.paper, location }];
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
    const saved = readNavigation(JSON.parse(sessionStorage.getItem(storageKey) ?? 'null'));
    if (!fixture && saved?.frames.length) {
     // Reauthorize every persisted opaque ID; never trust persisted bibliographic labels.
     const details = await Promise.all(saved.frames.map(async (frame) => ({ paper: (await client.detail(frame.paperId)).paper, location: frame.location })));
     if (!cancelled && revision === navigationRevision) { frames = details; mobilePanel = saved.mobilePanel; }
    }
   } catch { /* Missing/unauthorized records or disabled session storage: keep the live library. */ }
   finally { if (!cancelled) restored = true; }
  }
  void restore();
  return () => { cancelled = true; };
 });
 $effect(() => {
  if (!restored || fixture) return;
  try { sessionStorage.setItem(storageKey, JSON.stringify(navigationSnapshot(frames, mobilePanel))); } catch { /* Best effort, this tab only. */ }
 });
</script>

<svelte:head><title>논문 서재 · Postudio</title></svelte:head>
<div class="flex min-h-0 min-w-0 flex-1 flex-col">
 {#if openedPaper}
  <nav aria-label="Reference reader navigation" class="flex flex-wrap items-center gap-2 border-b border-neutral-200 px-3 py-1 dark:border-neutral-800">
   <button type="button" disabled={frames.length < 2 || opening} class="min-h-10 rounded border px-3 disabled:opacity-40" onclick={goBack}>← Previous paper ({Math.max(0, frames.length - 1)})</button>
   <span class="min-w-0 flex-1 truncate text-sm">{openedPaper.title}</span>
   <div class="flex gap-2 lg:hidden">
    <button type="button" aria-pressed={mobilePanel === 'library'} class="min-h-10 rounded px-3 aria-pressed:bg-neutral-200 dark:aria-pressed:bg-neutral-800" onclick={() => (mobilePanel = 'library')}>서재 / 참고문헌</button>
    <button type="button" aria-pressed={mobilePanel === 'paper'} class="min-h-10 rounded px-3 aria-pressed:bg-neutral-200 dark:aria-pressed:bg-neutral-800" onclick={() => (mobilePanel = 'paper')}>논문</button>
   </div>
  </nav>
 {/if}
 {#if openError}<p role="alert" class="p-3">{openError}</p>{/if}
 <div class="flex min-h-0 min-w-0 flex-1">
  <div class={['min-h-0 min-w-0 flex-1 overflow-y-auto', openedPaper && mobilePanel === 'paper' && 'hidden lg:block']}>
   {#if selection}
    {#key selection}<ReferenceLookup {selection} onopen={openReference} onclose={() => selection = null} />{/key}
   {:else if openedPaper}
    <p class="border-b p-3 text-sm">PDF에서 실제 참고문헌 행을 선택한 뒤 ‘참고문헌 행으로 검토’를 누르세요. 본문의 인용 번호만으로 문헌을 추측하지 않아요.</p>
   {/if}
   {#key client}<LibraryBrowser {client} {fixture} initialPaperId={page.url.searchParams.get('paper')} onopenpdf={fixture ? undefined : openPdf} />{/key}
  </div>
  {#if openedPaper}
   <div class={['min-h-0 min-w-0 w-full border-l border-neutral-200 lg:w-[55%] dark:border-neutral-800', mobilePanel !== 'paper' && 'hidden lg:block']}>
    {#key openedPaper.paperId}
     {#if openedPaper.arxivId}
      <PaperReader arxivId={openedPaper.arxivId} title={openedPaper.title} initialLocation={currentLocation} onposition={trackPosition} onselect={selectedReference} onclose={closePdf} />
     {:else}
      <section aria-label="Reference metadata without PDF" class="p-4">
       <h2 class="font-semibold">{openedPaper.title}</h2><p>{openedPaper.authors.join(', ')}</p>
       <p>No supported public arXiv PDF. This is metadata, not an extracted full text.</p>
       {#if safeSourceUrl(openedPaper.sourceUrl)}<a class="underline" href={safeSourceUrl(openedPaper.sourceUrl)!} target="_blank" rel="noopener noreferrer">Source link ↗</a>{/if}
       <button type="button" class="m-2 rounded border p-2" onclick={closePdf}>Close reader</button>
      </section>
     {/if}
    {/key}
   </div>
  {/if}
 </div>
</div>
