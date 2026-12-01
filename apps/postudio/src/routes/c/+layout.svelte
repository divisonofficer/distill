<script lang="ts">
 import { afterNavigate } from '$app/navigation';
 import { page } from '$app/state';
 import { onMount, type Snippet } from 'svelte';
 import PaperReader from '$lib/components/library/reader/PaperReader.svelte';
 import type { PaperSelectionAnchor } from '$lib/components/library/reader/reader-state';
 import { goto } from '$app/navigation';
 import { libraryClient } from '$lib/library/client';
 import { chatReader, closeChatPaper, moveChatReaderToChat, persistChatReader, readerEvidence, showChatPaper, trackChatPaper } from '$lib/library/chat-reader';
 let { children }: { children: Snippet } = $props();
 const paper = $derived($chatReader.paper);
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
  if (from && to && from.url.pathname !== to.url.pathname) moveChatReaderToChat();
 });
 async function openReference(id: string) {
  const source = paper?.arxivId;
  try {
   const { paper: target } = await libraryClient().detail(id);
   if (paper?.arxivId !== source) return;
   if (target.arxivId) showChatPaper({ arxivId: target.arxivId, title: target.title });
   else await goto(`/library?paper=${encodeURIComponent(id)}`);
  } catch { if (paper?.arxivId === source) await goto(`/library?paper=${encodeURIComponent(id)}`); }
 }
 function select(anchor: PaperSelectionAnchor) {
  const chatId = page.params.id;
  if (!chatId || paper?.arxivId !== anchor.arxivId) return;
  chatReader.update(state => ({ ...state, selection: { chatId, anchor }, excludedChat: null }));
 }
</script>

{#if paper}
 <nav aria-label="채팅과 논문" class="flex gap-2 border-b border-neutral-200 px-3 py-1 lg:hidden dark:border-neutral-800">
  <button type="button" aria-pressed={$chatReader.panel === 'chat'} class="min-h-10 rounded px-3 aria-pressed:bg-neutral-200 dark:aria-pressed:bg-neutral-800" onclick={() => panel('chat')}>채팅</button>
  <button type="button" aria-pressed={$chatReader.panel === 'paper'} class="min-h-10 rounded px-3 aria-pressed:bg-neutral-200 dark:aria-pressed:bg-neutral-800" onclick={() => panel('paper')}>논문</button>
 </nav>
{/if}
<div class="split-area flex min-h-0 min-w-0 flex-1" class:with-paper={!!paper} class:dragging bind:this={splitArea} bind:clientWidth={splitWidth} style:--chat-share={`${chatWidth}%`}>
 <div id="chat-split-pane" class={['chat-pane min-h-0 min-w-0 flex-1 flex-col', paper && $chatReader.panel === 'paper' ? 'hidden lg:flex' : 'flex']}>
  {@render children()}
 </div>
 {#if paper}
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions (Focusable window splitter per ARIA APG.) -->
  <div class="split-handle hidden lg:block" role="separator" tabindex="0" aria-label="채팅과 논문 너비 조절" aria-orientation="vertical" aria-controls="chat-split-pane" aria-valuemin={limit(0)} aria-valuemax={limit(100)} aria-valuenow={chatWidth}
   onpointerdown={startResize} onpointermove={resize} onlostpointercapture={() => dragging = false} onpointercancel={() => dragging = false} onkeydown={resizeKeys}></div>
  <aside aria-label="논문 PDF 뷰어" class={['reader-pane min-h-0 min-w-0 w-full', $chatReader.panel !== 'paper' && 'hidden lg:block']}>
   {#key paper.arxivId}<PaperReader arxivId={paper.arxivId} title={paper.title} initialLocation={$chatReader.location} onposition={trackChatPaper} onclose={closeChatPaper} onopenreference={openReference} onselect={page.params.id ? select : undefined} selectionMode="draft" resizing={dragging} evidence={$readerEvidence} onclearEvidence={() => readerEvidence.set(null)} />{/key}
  </aside>
 {/if}
</div>

<style>
 @media (min-width:1024px) {
  .with-paper .chat-pane { flex:0 0 var(--chat-share); }
  .reader-pane { flex:1; }
  .split-handle { flex:0 0 7px; cursor:col-resize; touch-action:none; border-inline:1px solid #e6e6e8; background:#f7f7f8; }
  .split-handle:is(:hover,:focus-visible), .dragging .split-handle { background:#d7e2fa; }
  .dragging { cursor:col-resize; user-select:none; }
 }
 :global(.dark) .split-handle { border-color:#38383d; background:#252528; }
</style>
