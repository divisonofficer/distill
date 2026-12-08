<script lang="ts">
 import Icon from '$lib/components/Icon.svelte';
 import type { PaperContextPreview } from '$lib/library/chat-paper-context';
 let { paper, onopen }: {paper: PaperContextPreview; onopen: () => void} = $props();
</script>
<button type="button" class="paper-reference" onclick={onopen} title={paper.evidence ? 'PDF 발췌 위치 열기' : 'PDF 열기'}>
 <span class="paper-reference-icon"><Icon name="book" class="size-4" /></span>
 <span class="paper-reference-copy">
  <span class="paper-reference-meta">{paper.quote ? '논문 발췌' : '참조 논문'}{paper.page ? ` · PDF ${paper.page}쪽` : ''}</span>
  <span class="paper-reference-title">{paper.title}</span>
  {#if paper.quote}<q>{paper.quote}</q>{/if}
 </span>
 <span class="paper-reference-open" aria-hidden="true">↗</span>
</button>
<style>
 .paper-reference { display:flex; align-items:flex-start; gap:8px; width:min(100%,28rem); min-width:0; text-align:left; padding:8px 10px; border:1px solid #d7e2fa; border-radius:11px; background:#f7f9fe; color:#1f48a3; cursor:pointer; }
 .paper-reference:hover { background:#e8eefc; }
 .paper-reference:focus-visible { outline:2px solid #2b59c3; outline-offset:2px; }
 .paper-reference-icon { display:grid; flex:none; place-items:center; width:26px; height:26px; background:#e8eefc; border-radius:6px; }
 .paper-reference-copy { min-width:0; flex:1; display:flex; flex-direction:column; gap:2px; }
 .paper-reference-meta { font-size:10.5px; font-weight:650; }
 .paper-reference-title { display:-webkit-box; -webkit-line-clamp:2; line-clamp:2; -webkit-box-orient:vertical; overflow:hidden; font-size:12px; font-weight:650; line-height:1.35; overflow-wrap:anywhere; }
 q { display:-webkit-box; -webkit-box-orient:vertical; -webkit-line-clamp:2; line-clamp:2; overflow:hidden; font:italic 12px/1.45 Georgia,serif; color:#52525b; overflow-wrap:anywhere; }
 .paper-reference-open { font-size:13px; }
 :global(.dark) .paper-reference { background:#172038; color:#c5d6ff; border-color:#273a65; }
 :global(.dark) .paper-reference:hover,:global(.dark) .paper-reference-icon { background:#243555; }
 :global(.dark) q { color:#b4bfd4; }
</style>
