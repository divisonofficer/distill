<script lang="ts">
 import { afterNavigate } from '$app/navigation';
 import { page } from '$app/state';
 import { onMount, tick, type Snippet } from 'svelte';
 import PaperReader from '$lib/components/library/reader/PaperReader.svelte';
 import type { PaperSelectionAnchor } from '$lib/components/library/reader/reader-state';
 import { goto } from '$app/navigation';
 import { libraryClient } from '$lib/library/client';
 import { chatReader, chatSection, closeChatPaper, closeChatResource, moveChatReaderToChat, persistChatReader, readerEvidence, retryPageEvidenceSource, showChatPaper, showChatPaperReference, trackChatPaper } from '$lib/library/chat-reader';
 import { ensurePaperMetadata, paperMeta } from '$lib/library/paper-metadata';
 import { continueReferenceInChat } from '$lib/library/reference-chat-draft';
 import type { ReferenceSearchDraft } from '$lib/components/library/references/reference-draft.js';
 let { children }: { children: Snippet } = $props();
 const paper = $derived($chatReader.paper);
 const resource = $derived($chatReader.resource);
 const hasDetail = $derived(!!paper || !!resource);
 // Placeholder titles ("arXiv 1707.06347") are replaced once official metadata arrives.
 $effect(() => { const ids = $chatReader.tabs.filter(tab => /^arxiv\s/i.test(tab.paper.title)).map(tab => tab.paper.arxivId); if (ids.length) void ensurePaperMetadata(ids); });
 const tabTitle = (id: string, title: string) => $paperMeta[id]?.title ?? title;
 let resident = $state.raw<string[]>([]);
 $effect(() => {
  const id = paper?.arxivId;
  const open = new Set($chatReader.tabs.map(tab => tab.paper.arxivId));
  const next = resident.filter(key => open.has(key));
  if (id && !next.includes(id)) next.push(id);
  if (next.length !== resident.length || next.some((key,index) => key !== resident[index])) resident = next;
 });
 let split = $state(46), splitWidth = $state(0), dragging = $state(false);
 let splitArea: HTMLDivElement;
 const limit = (value: number) => {
  const min = Math.min(45, Math.max(25, 32000 / Math.max(1, splitWidth)));
  return Math.round(Math.max(min, Math.min(100 - min, value)));
 };
 const chatWidth = $derived(limit(split));
 function resize(event: PointerEvent) {
  if (!dragging) return;
  const area = splitArea.getBoundingClientRect();
  if (area.width) split = limit(((event.clientX - area.left) / area.width) * 100);
 }
 function startResize(event: PointerEvent) {
  if (event.button !== 0) return;
  event.preventDefault();
  const handle = event.currentTarget as HTMLElement;
  handle.focus({preventScroll:true});
  handle.setPointerCapture(event.pointerId);
  dragging = true;
 }
 function resizeKeys(event: KeyboardEvent) {
  if (!['ArrowLeft','ArrowRight','Home','End'].includes(event.key)) return;
  event.preventDefault();
  split = limit(event.key === 'Home' ? 0 : event.key === 'End' ? 100 : chatWidth + (event.key === 'ArrowRight' ? 3 : -3));
 }
 function panel(value: 'chat' | 'paper') { chatReader.update(state => ({ ...state, panel: value })); }
 onMount(() => persistChatReader(window));
 afterNavigate(({from, to}) => {
  if (from?.url && to?.url && from.url.pathname !== to.url.pathname) moveChatReaderToChat();
 });
 async function openReference(id: string) {
  const source = paper?.arxivId;
  try {
   const { paper: target } = await libraryClient().detail(id);
   if (paper?.arxivId !== source) return;
   if (target.arxivId) showChatPaperReference({ arxivId: target.arxivId, title: target.title });
   else await goto(`/library?paper=${encodeURIComponent(id)}`);
  } catch { if (paper?.arxivId === source) await goto(`/library?paper=${encodeURIComponent(id)}`); }
 }
 async function returnToEvidenceAnswer() {
  const current = $readerEvidence;
  if (!current) return;
  panel('chat');
  chatSection.set('chat');
  await tick();
  const answer = document.getElementById(`paper-evidence-answer-${current.messageId}`);
  if (current.kind === 'body') answer?.querySelector('details')?.setAttribute('open','');
  const chip = answer?.querySelector<HTMLButtonElement>(current.kind === 'body' ? `[data-evidence-number="${current.number}"]` : current.kind === 'page' ? `[data-page-evidence="${current.number}"]` : '[data-paper-evidence]');
  chip?.focus({preventScroll:true});
  chip?.scrollIntoView({block:'center',behavior:window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth'});
 }
 let referenceNotice = $state('');
 /** Puts the reference question into this chat's composer; the user still sends it. */
 async function continueInChat(draft: ReferenceSearchDraft) {
  const chatId = page.params.id;
  if (!chatId) return;
  if (continueReferenceInChat(chatId, draft) === 'editing') { referenceNotice = '메시지 수정을 마친 뒤 다시 눌러 주세요.'; return; }
  referenceNotice = '';
  panel('chat');
  chatSection.set('chat');
  await tick();
  const composer = document.getElementById('chat-message') as HTMLTextAreaElement | null;
  composer?.focus({preventScroll:true});
  composer?.setSelectionRange(composer.value.length, composer.value.length);
  composer?.scrollIntoView({block:'nearest'});
 }
 function select(anchor: PaperSelectionAnchor) {
  const chatId = page.params.id;
  if (!chatId || paper?.arxivId !== anchor.arxivId) return;
  chatReader.update(state => ({ ...state, selection: { chatId, anchor }, excludedChat: null }));
 }
</script>

{#if referenceNotice}<p role="alert" class="px-4 py-1 text-xs text-amber-800 dark:text-amber-200">{referenceNotice}</p>{/if}
{#if hasDetail}
 <nav aria-label="채팅과 상세보기" class="flex gap-2 border-b border-neutral-200 px-3 py-1 lg:hidden dark:border-neutral-800">
  <button type="button" aria-pressed={$chatReader.panel === 'chat'} class="min-h-10 rounded px-3 aria-pressed:bg-neutral-200 dark:aria-pressed:bg-neutral-800" onclick={() => panel('chat')}>{$chatSection === 'resources' ? '리소스' : '채팅'}</button>
  <button type="button" aria-pressed={$chatReader.panel === 'paper'} class="min-h-10 rounded px-3 aria-pressed:bg-neutral-200 dark:aria-pressed:bg-neutral-800" onclick={() => panel('paper')}>{resource ? '상세보기' : '논문'}</button>
 </nav>
{/if}
<div class="split-area flex min-h-0 min-w-0 flex-1" class:with-paper={hasDetail} class:dragging bind:this={splitArea} bind:clientWidth={splitWidth} style:--chat-share={`${chatWidth}%`}>
 <div id="chat-split-pane" class={['chat-pane min-h-0 min-w-0 flex-1 flex-col', hasDetail && $chatReader.panel === 'paper' ? 'hidden lg:flex' : 'flex']}>
  {@render children()}
 </div>
 {#if hasDetail}
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions (Focusable window splitter per ARIA APG.) -->
  <div class="split-handle hidden lg:block" role="separator" tabindex="0" aria-label="채팅과 논문 너비 조절" aria-orientation="vertical" aria-controls="chat-split-pane" aria-valuemin={limit(0)} aria-valuemax={limit(100)} aria-valuenow={chatWidth}
   onpointerdown={startResize} onpointermove={resize} onlostpointercapture={() => dragging = false} onpointercancel={() => dragging = false} onkeydown={resizeKeys}></div>
  <aside aria-label="리소스 상세보기" class={['reader-pane min-h-0 min-w-0 w-full flex-col', $chatReader.panel !== 'paper' ? 'hidden lg:flex' : 'flex']}>
   {#if $chatReader.tabs.length > 1 || resource}
    <nav aria-label="열린 논문" class="reader-tabs">
     {#each $chatReader.tabs as tab (tab.paper.arxivId)}
      <div class="reader-tab" class:active={!resource && paper?.arxivId === tab.paper.arxivId}>
       <button type="button" aria-pressed={!resource && paper?.arxivId === tab.paper.arxivId} title={tabTitle(tab.paper.arxivId, tab.paper.title)} onclick={() => showChatPaper(tab.paper)}>{tabTitle(tab.paper.arxivId, tab.paper.title)}</button>
       <button type="button" aria-label={`${tabTitle(tab.paper.arxivId, tab.paper.title)} 탭 닫기`} onclick={() => closeChatPaper(tab.paper.arxivId)}>×</button>
      </div>
     {/each}
     {#if resource}<div class="reader-tab active"><span title={resource.title}>{resource.title}</span><button type="button" aria-label="상세보기 닫기" onclick={closeChatResource}>×</button></div>{/if}
    </nav>
   {/if}
   {#if paper}
    <div class={['reader-documents relative min-h-0 flex-1', resource ? 'hidden' : 'block']}>
     {#each $chatReader.tabs as tab (tab.paper.arxivId)}
      {@const active = !resource && tab.paper.arxivId === paper.arxivId}
      {#if active || resident.includes(tab.paper.arxivId)}
       <div class="reader-document absolute inset-0" class:inactive-document={!active} inert={!active} aria-hidden={active ? undefined : true}>
        <PaperReader arxivId={tab.paper.arxivId} title={tabTitle(tab.paper.arxivId, tab.paper.title)} bare={$chatReader.tabs.length > 1} initialLocation={tab.location} enabled={active} onposition={trackChatPaper} onclose={$chatReader.tabs.length === 1 ? () => closeChatPaper() : undefined} onopenreference={openReference} onopenarxiv={showChatPaperReference} oncontinuechat={page.params.id ? continueInChat : undefined} onselect={page.params.id ? select : undefined} selectionMode="draft" resizing={dragging} evidence={active ? $readerEvidence : null} onEvidenceVersionMismatch={retryPageEvidenceSource} onclearEvidence={() => readerEvidence.set(null)} onEvidenceReturn={returnToEvidenceAnswer} />
       </div>
      {/if}
     {/each}
    </div>
   {/if}
   {#if resource}
    <div class="min-h-0 flex-1 overflow-auto bg-neutral-50 p-4 dark:bg-neutral-900" aria-label={resource.title}>
     {#if resource.kind === 'image'}<img class="mx-auto max-w-full" src={resource.url} alt={resource.title} referrerpolicy="no-referrer" />
     {:else}<pre class="whitespace-pre-wrap break-all text-sm">{resource.text}</pre>{/if}
    </div>
   {/if}
  </aside>
 {/if}
</div>

<style>
 .inactive-document { visibility:hidden; pointer-events:none; }
 .reader-tabs { display:flex; flex:none; min-width:0; overflow-x:auto; border-bottom:1px solid #e6e6e8; }
 .reader-tab { display:flex; align-items:center; flex:none; max-width:min(72%,16rem); gap:3px; padding:0 6px 0 10px; border-bottom:2px solid transparent; font-size:13px; }
 .reader-tab.active { border-color:#2b59c3; font-weight:650; }
 .reader-tab > :first-child { min-width:0; overflow:hidden; white-space:nowrap; text-overflow:ellipsis; }
 .reader-tab button { min-height:38px; }
 .reader-tab button:last-child { width:25px; flex:none; }
 .reader-tab button:hover { color:#2b59c3; }
 @media (min-width:1024px) {
  .with-paper .chat-pane { flex:0 0 var(--chat-share); }
  .reader-pane { flex:1; }
  .split-handle { flex:0 0 7px; cursor:col-resize; touch-action:none; border-inline:1px solid #e6e6e8; background:#f7f7f8; }
  .split-handle:is(:hover,:focus-visible), .dragging .split-handle { background:#d7e2fa; }
  .dragging { cursor:col-resize; user-select:none; }
 }
 :global(.dark) .split-handle { border-color:#38383d; background:#252528; }
</style>
