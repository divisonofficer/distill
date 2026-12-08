<script lang="ts">
 import type { BodyEvidence, PaperEvidence } from '$lib/library/chat-paper-context';
 let { passage, cited, quotes = [], active, onshow, onshowquote, onhide }: {passage: PaperEvidence | null; cited: boolean; quotes?: BodyEvidence[]; active: boolean; onshow: () => void; onshowquote: (quote: BodyEvidence, number: number) => void; onhide: () => void} = $props();
</script>

<details class="scope" class:active>
 <summary><span>참조한 범위</span><span class="scope-count">{passage ? `PDF ${passage.page}쪽 · 선택 1` : '논문 본문 발췌'}{cited || quotes.length ? ` · 근거 ${Number(cited) + quotes.length}곳` : ''}</span></summary>
 {#if passage}<div class="scope-body">
  <button type="button" class="sheet-preview" class:cited title={`PDF ${passage.page}쪽으로 이동`} onclick={onshow}>
   <span class="sheet-mark" aria-hidden="true"></span><small>p.{passage.page}</small>
  </button>
  <div class="scope-quote">
   <div class="scope-labels"><span class="selection-label">선택한 발췌</span>{#if cited}<span class="evidence-label">답변 근거</span>{/if}</div>
   <button type="button" class="quote" onclick={onshow}><q>{passage.quote.slice(0,220)}{passage.quote.length > 220 ? '…' : ''}</q><span>p.{passage.page} ↗</span></button>
  </div>
 </div>{/if}
 {#if quotes.length}
  <ul class="read-quotes" aria-label="논문 본문 발췌 근거">
   {#each quotes as quote, index (`${quote.arxivId}:${quote.quote}`)}
    <li><button type="button" class="quote" data-evidence-number={index + 1 + Number(cited)} onclick={() => onshowquote(quote,index + 1 + Number(cited))}><b>{index + 1 + Number(cited)}</b><span class="body-quote"><small>{quote.title} · 본문 발췌</small><q>{quote.quote}</q></span><span>PDF에서 찾기 ↗</span></button></li>
   {/each}
  </ul>
 {/if}
 <div class="scope-footer"><span>{quotes.length ? '쪽 번호는 PDF에서 확인된 경우만 표시해요.' : '질문에 첨부된 PDF 문장 기준'}</span>{#if passage}<label class="toggle"><input type="checkbox" role="switch" checked={active} onchange={(event) => event.currentTarget.checked ? onshow() : onhide()} />리더에 표시</label>{:else if active}<button type="button" onclick={onhide}>리더 표시 끄기</button>{/if}</div>
</details>

<style>
 .scope { margin-top:12px; border:1px solid #e6e6e8; border-radius:12px; background:#fafafb; color:#3a3a3e; font-size:12px; overflow:hidden; }
 .scope.active { border-color:#b7ccf4; }
 summary { cursor:pointer; padding:8px 12px; font-weight:650; }
 summary span:first-child { margin-inline-end:8px; }
 .scope-count { color:#66666b; font-weight:500; }
 .scope-body { display:flex; align-items:center; gap:10px; padding:2px 12px 8px; }
 .sheet-preview { display:flex; flex-direction:column; align-items:center; padding:4px 3px; width:30px; flex:none; color:#1f48a3; cursor:pointer; }
 .sheet-mark { display:block; width:22px; height:29px; border:1px solid #ccd5e7; border-radius:3px; background:#fff; position:relative; }
 .sheet-mark::after { content:''; position:absolute; left:3px; right:3px; top:8px; height:6px; border:1px solid #2b59c3; border-radius:1px; }
 .cited .sheet-mark::after { border-bottom:3px solid #e0a800; }
 small { font:10px ui-monospace,monospace; margin-top:3px; }
 .scope-quote { min-width:0; flex:1; }
 .scope-labels { display:flex; flex-wrap:wrap; gap:4px; }
 .scope-labels span { border-radius:5px; padding:1px 5px; font-weight:600; font-size:10px; }
 .selection-label { background:#e8eefc; color:#1f48a3; }
 .evidence-label { background:#fff4e0; color:#7a5200; }
 .quote { display:flex; width:100%; align-items:baseline; gap:6px; text-align:left; cursor:pointer; }
 q { min-width:0; flex:1; font:italic 13px/1.45 Georgia,serif; overflow-wrap:anywhere; }
 .quote span { color:#1f48a3; font-size:11px; white-space:nowrap; }
 .read-quotes { margin:0; padding:2px 12px 8px; list-style:none; }
 .read-quotes li { padding:4px 0; }
 .read-quotes b { background:#e0a800; color:white; width:16px; height:16px; flex:none; display:grid; place-items:center; border-radius:50%; font-size:10px; }
 .quote .body-quote { min-width:0; flex:1; display:flex; flex-direction:column; color:inherit; white-space:normal; }
 .body-quote small { overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
 .scope-footer { display:flex; align-items:center; justify-content:space-between; flex-wrap:wrap; padding:6px 12px; gap:6px; border-top:1px solid #ececef; color:#66666b; font-size:11px; }
 .toggle { display:inline-flex; align-items:center; gap:5px; cursor:pointer; }
 .toggle input { accent-color:#2b59c3; }
 :is(summary,button,input):focus-visible { outline:2px solid #2b59c3; outline-offset:1px; }
 :global(.dark) .scope { background:#18181b; color:#e4e4e7; border-color:#38383d; }
 :global(.dark) .scope-count,:global(.dark) .scope-footer { color:#b4b4bb; }
 :global(.dark) .scope-footer { border-color:#38383d; }
 :global(.dark) .quote span { color:#a2baf4; }
</style>
