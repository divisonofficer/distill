<script lang="ts">
 import type { ChatMessage } from '$lib/chats';
 import { chatResources } from '$lib/library/chat-resources';
 import { showChatPaperReference, showChatResource } from '$lib/library/chat-reader';
 import { authorLine, ensurePaperMetadata, ensureVenues, metaYear, paperMeta, paperVenues } from '$lib/library/paper-metadata';
 let {messages, older, loading, onolder}: {messages:ChatMessage[]; older:boolean; loading:boolean; onolder:()=>void} = $props();
 const items = $derived(chatResources(messages));
 const ids = $derived(items.papers.map(paper => paper.arxivId));
 $effect(() => { const list = ids; if (list.length) void ensurePaperMetadata(list).then(() => ensureVenues(list)); });
</script>
<section aria-label="채팅 리소스" class="min-h-0 flex-1 overflow-auto">
 <div class="mx-auto max-w-3xl space-y-6 p-5">
  <header><h2 class="text-lg font-semibold">리소스</h2><p class="mt-1 text-sm text-neutral-500">이 채팅의 첨부파일, 이미지, 탐색한 논문이에요.</p></header>
  {#if older}<button type="button" class="rounded-lg border border-neutral-200 px-3 py-2 text-sm dark:border-neutral-700" disabled={loading} onclick={onolder}>{loading ? '불러오는 중…' : '이전 기록 리소스 더 보기'}</button>{/if}
  {#if !items.papers.length && !items.images.length && !items.files.length}<p class="text-sm text-neutral-500">아직 표시할 리소스가 없어요.</p>{/if}
  {#if items.papers.length}
   <div><h3 class="mb-2 text-sm font-semibold">논문 <span class="text-neutral-500">{items.papers.length}</span></h3>
    {#each items.papers as paper (paper.arxivId)}
     {@const meta = $paperMeta[paper.arxivId]}
     {@const venue = $paperVenues[paper.arxivId]}
     {@const title = meta?.title ?? paper.title}
     <button type="button" class="resource-row" onclick={() => showChatPaperReference({arxivId:paper.arxivId,title})}>
      <span class="min-w-0 break-words">
       {#if !meta && /^arxiv\s/i.test(paper.title)}<span class="title-loading" aria-label="제목을 불러오는 중">arXiv {paper.arxivId}</span>{:else}{title}{/if}
       <small>{[meta ? authorLine(meta.authors) : '', metaYear(meta), `arXiv ${paper.arxivId}`].filter(Boolean).join(' · ')}</small>
       {#if venue}<small class="venue" class:preprint={venue.preprint} title={venue.source}>{venue.label}<span> · {venue.source}</span></small>{/if}
      </span><span aria-hidden="true">↗</span>
     </button>
    {/each}
   </div>
  {/if}
  {#if items.images.length}
   <div><h3 class="mb-2 text-sm font-semibold">이미지 <span class="text-neutral-500">{items.images.length}</span></h3>
    <div class="grid grid-cols-[repeat(auto-fill,minmax(120px,1fr))] gap-2">
     {#each items.images as image (image.url)}
      <button type="button" class="rounded-lg border border-neutral-200 p-2 text-left text-xs hover:bg-neutral-100 dark:border-neutral-800 dark:hover:bg-neutral-800" onclick={() => showChatResource(image)}><img src={image.url} alt="" loading="lazy" decoding="async" referrerpolicy="no-referrer" class="mb-2 h-24 w-full rounded object-contain" />{image.title} ↗</button>
     {/each}
    </div>
   </div>
  {/if}
  {#if items.files.length}
   <div><h3 class="mb-2 text-sm font-semibold">첨부파일 <span class="text-neutral-500">{items.files.length}</span></h3>
    {#each items.files as file (file.key)}
     <button type="button" class="resource-row" onclick={() => showChatResource(file)}><span class="min-w-0 break-all">{file.title}</span><span aria-hidden="true">↗</span></button>
    {/each}
   </div>
  {/if}
 </div>
</section>
<style>
 .resource-row { display:flex; width:100%; justify-content:space-between; align-items:center; gap:8px; margin:4px 0; padding:9px 12px; border:1px solid #e4e4e7; border-radius:9px; text-align:left; font-size:13px; }
 .resource-row:hover { background:#f4f6fa; }
 .resource-row small { display:block; color:#71717a; }
 .resource-row .venue { color:#1f48a3; font-weight:600; }
 .resource-row .venue span { color:#8a8a90; font-weight:400; }
 .resource-row .venue.preprint { color:#71717a; font-weight:400; }
 .title-loading { color:#8a8a90; }
 :global(.dark) .resource-row { border-color:#3f3f46; }
 :global(.dark) .resource-row:hover { background:#27272a; }
 :global(.dark) .resource-row .venue { color:#a9c2ff; }
</style>
