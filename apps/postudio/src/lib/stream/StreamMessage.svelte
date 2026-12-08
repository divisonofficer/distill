<!--
  스트리밍 답변 본문. ctl.blocks를 그대로 그려요.
  · 열린 블록: 세그먼트(프레임마다 하나)에 .tk 애니메이션 — 새 노드만 애니메이션되고 기존 글자는 다시 안 그림
  · 닫힌 코드 블록: highlight 결과를 {@html}로 교체 + [복사]
  · 표 · 수식('raw' 블록): 열려 있는 동안은 줄 그대로, 닫히면 전체 Markdown 렌더러로 그림
  · 주의: {#each} 사이 공백이 글자 사이 띄어쓰기가 되므로 세그먼트 줄은 한 줄로 유지
-->
<script lang="ts">
  import Markdown from '$lib/components/Markdown.svelte';
  import type { Block, StreamController } from './stream.svelte';
  import Caret from './Caret.svelte';
  import Cite from './Cite.svelte';

  let { ctl, onopencite, pageLinks = false, onpagejump }: { ctl: StreamController; onopencite?: (ref: string) => void; pageLinks?: boolean; onpagejump?: (page: number) => void } = $props();

  type Group = { id: number; list: 'ul' | 'ol' | null; items: Block[] };
  // 연속된 li/oli를 목록 하나로 묶음 (키는 첫 블록 id라 DOM 재사용)
  const groups = $derived.by(() => {
    const out: Group[] = [];
    for (const b of ctl.blocks) {
      const list = b.kind === 'li' ? 'ul' : b.kind === 'oli' ? 'ol' : null;
      const last = out[out.length - 1];
      if (list && last?.list === list) last.items.push(b);
      else out.push({ id: b.id, list, items: [b] });
    }
    return out;
  });

  let copied = $state<number | null>(null);
  function copy(b: Block) {
    navigator.clipboard?.writeText(b.raw);
    copied = b.id;
    setTimeout(() => (copied = null), 1200);
  }
  /** 링크는 http(s)와 사이트 안 경로만 — 그 밖의 주소는 글자로만 */
  const safe = (href: string) => (/^https?:\/\//i.test(href) || href.startsWith('/')) ? href : null;
</script>

{#snippet segs(b: Block)}{#each b.segs as s (s.id)}{#if s.k === 'text'}<span class="tk" class:settled={b.closed}>{#if s.bold}<strong>{s.v}</strong>{:else if s.code}<code class="ic">{s.v}</code>{:else}{s.v}{/if}</span>{:else if s.k === 'link'}<span class="tk" class:settled={b.closed}>{#if safe(s.href)}<a href={safe(s.href)} target={s.href.startsWith('/') ? undefined : '_blank'} rel="noopener noreferrer">{s.text}</a>{:else}{s.text}{/if}</span>{:else}<Cite seg={s} onopen={onopencite} />{/if}{/each}{#if ctl.phase === 'streaming' && b.id === ctl.tailId && !b.closed}<Caret mode={ctl.caret} reason={ctl.reason} />{/if}{/snippet}

{#snippet block(b: Block)}
  {#if b.kind === 'code'}
    <div class="code in" class:done={b.closed}>
      <div class="code__h">{b.lang ?? 'text'}{#if b.closed}<button type="button" onclick={() => copy(b)}>{copied === b.id ? '복사됨' : '복사'}</button>{/if}</div>
      <pre><code class:hl={!!b.html}>{#if b.html}{@html b.html}{:else}{@render segs(b)}{/if}</code></pre>
    </div>
  {:else if b.kind === 'raw'}
    {#if b.closed}
      <div class="in"><Markdown text={b.raw} {pageLinks} {onpagejump} lineHeight="inherit" /></div>
    {:else}
      <div class="raw in">{@render segs(b)}</div>
    {/if}
  {:else if b.kind === 'h'}
    <svelte:element this={`h${Math.min(4, Math.max(1, b.level ?? 3))}`} class="in">{@render segs(b)}</svelte:element>
  {:else if b.kind === 'quote'}
    <blockquote class="in">{@render segs(b)}</blockquote>
  {:else if b.kind === 'li' || b.kind === 'oli'}
    <li class="in">{@render segs(b)}</li>
  {:else}
    <p class="in">{@render segs(b)}</p>
  {/if}
{/snippet}

<div class="ans" aria-busy={ctl.live}>
  {#each groups as g (g.id)}
    {#if g.list === 'ul'}
      <ul>{#each g.items as b (b.id)}{@render block(b)}{/each}</ul>
    {:else if g.list === 'ol'}
      <ol>{#each g.items as b (b.id)}{@render block(b)}{/each}</ol>
    {:else}
      {@render block(g.items[0])}
    {/if}
  {/each}
  {#if ctl.caretAfter}<div class="caretline"><Caret mode={ctl.caret} reason={ctl.reason} /></div>{/if}
</div>
<div class="sr-only" aria-live="polite">{ctl.phase === 'done' ? `응답 완료, 근거 ${ctl.citeCount}개` : ctl.phase === 'stopped' ? '응답을 중지했어요' : ''}</div>

<style>
  /* Same rhythm as the finished message (Markdown.svelte), so nothing shifts when it is swapped in. */
  .ans { font-size: 15.5px; line-height: inherit; color: inherit; word-break: keep-all; overflow-wrap: anywhere; }
  .ans > :global(* + *) { margin-top: 14px; }
  p, h1, h2, h3, h4, blockquote, ul, ol { margin: 0; }
  p { text-wrap: pretty; }
  h1, h2, h3, h4 { font-weight: 700; line-height: 1.4; letter-spacing: -.01em; }
  h1 { font-size: 20px; } h2 { font-size: 17.5px; } h3 { font-size: 15.5px; } h4 { font-size: 14px; color: #55555a; }
  .ans > :global(* + h1), .ans > :global(* + h2) { margin-top: 28px; }
  .ans > :global(* + h3), .ans > :global(* + h4) { margin-top: 22px; }
  .ans > :global(h1 + *), .ans > :global(h2 + *), .ans > :global(h3 + *), .ans > :global(h4 + *) { margin-top: 8px; }
  ul, ol { padding-left: 1.4em; }
  ul { list-style: disc; } ol { list-style: decimal; }
  li { padding-left: .2em; }
  li + li { margin-top: 6px; }
  li::marker { color: #8a8a90; }
  blockquote { padding: 2px 0 2px 14px; border-left: 3px solid #dcdce0; color: inherit; }
  a { color: #1f48a3; text-decoration: none; border-bottom: 1px solid #d7e2fa; }
  .ic { font: .86em ui-monospace, monospace; padding: 1px 5px; border: 1px solid #e8e8eb; border-radius: 5px; background: #f6f6f7; white-space: break-spaces; }
  .raw { font: 13px/1.6 ui-monospace, monospace; white-space: pre-wrap; color: #55555a; overflow-x: auto; }
  .code { border: 1px solid #e8e8eb; border-radius: 12px; overflow: hidden; background: #f6f6f7; }
  .code__h { height: 36px; display: flex; align-items: center; padding: 0 6px 0 12px; font: 600 12px ui-monospace, monospace; color: #66666b; border-bottom: 1px solid #e8e8eb; }
  .code__h button { margin-left: auto; height: 26px; padding: 0 8px; border: 0; border-radius: 6px; background: transparent; font: 600 12px/1 system-ui, sans-serif; color: #66666b; cursor: pointer; animation: rise .2s ease both; }
  pre { margin: 0; padding: 12px 14px; font: 13px/1.65 ui-monospace, monospace; overflow-x: auto; white-space: pre; }
  .in { animation: rise .24s cubic-bezier(.2, .7, .2, 1) both; }
  .tk { animation: tok .32s cubic-bezier(.2, .7, .2, 1) both; }
  .tk.settled { animation: none; }
  code.hl { animation: hl .35s ease both; }
  .caretline { height: 1.75em; margin: 0 0 0 -3px; }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
  @keyframes tok { from { opacity: 0; filter: blur(3px); } to { opacity: 1; filter: blur(0); } }
  @keyframes rise { from { opacity: 0; transform: translateY(4px); } to { opacity: 1; transform: none; } }
  @keyframes hl { from { opacity: .7; } to { opacity: 1; } }
  /* Reduced motion: no blur, nothing travels; the text still fades in so a stream is still visible as one. */
  @media (prefers-reduced-motion: reduce) { .tk { animation-name: tok-soft; } .in { animation-name: soft; } }
  @keyframes tok-soft { from { opacity: 0; } to { opacity: 1; } }
  @keyframes soft { from { opacity: 0; } to { opacity: 1; } }
</style>
