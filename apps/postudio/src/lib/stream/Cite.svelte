<!-- 근거 칩 — pending: 칩 폭만큼 shimmer 자리 / ok: 칩으로 채움(pop) / gone: 자리가 접혀 사라짐 -->
<script lang="ts">
  import type { CiteSeg } from './stream.svelte';
  let { seg, onopen }: { seg: CiteSeg; onopen?: (ref: string) => void } = $props();
  const ICON: Record<string, string> = { ref: '❝', dec: '✓', tk: '🎫' };
</script>

{#if seg.state === 'ok'}
  <button type="button" class="ev ok {seg.kind ?? 'ref'}" aria-label="근거 {seg.label}" onclick={() => onopen?.(seg.ref)}><i>{ICON[seg.kind ?? 'ref'] ?? '❝'}</i>{seg.label}</button>
{:else}
  <span class="ev ph" class:gone={seg.state === 'gone'} role="status" aria-label={seg.state === 'gone' ? undefined : '근거 확인 중'}></span>
{/if}

<style>
  .ev { display: inline-flex; align-items: center; gap: 4px; height: 21px; padding: 0 7px 0 4px; margin-left: 3px; border: 0; border-radius: 6px; font: 600 12px/1 var(--font-sans, system-ui, sans-serif); vertical-align: 2px; white-space: nowrap; overflow: hidden; cursor: pointer; }
  i { font-style: normal; width: 15px; height: 15px; border-radius: 4px; background: rgba(255,255,255,.8); display: inline-flex; align-items: center; justify-content: center; font-size: 9px; }
  .ph { width: 74px; cursor: default; background: linear-gradient(90deg, #f1f1f3 0%, #e6e6ea 50%, #f1f1f3 100%); background-size: 200% 100%; animation: ph 1.1s linear infinite;
        transition: width .25s var(--ease, cubic-bezier(.2,.7,.2,1)), opacity .25s, margin .25s, padding .25s; }
  .ph.gone { width: 0; opacity: 0; margin-left: 0; padding: 0; }
  .ok { animation: pop .3s var(--ease, cubic-bezier(.2,.7,.2,1)) both; }
  .ref { background: #fffaeb; color: #7a5200; box-shadow: inset 0 0 0 1px #f0dcb4; }
  .dec { background: #e3f4f2; color: #0d6b64; }
  .tk { background: #e8eefc; color: #1f48a3; }
  @keyframes ph { from { background-position: 100% 0; } to { background-position: -100% 0; } }
  @keyframes pop { from { opacity: 0; transform: scale(.85); } to { opacity: 1; transform: none; } }
  @media (prefers-reduced-motion: reduce) { .ok { animation-name: fade; } }
  @keyframes fade { from { opacity: 0; } to { opacity: 1; } }
</style>
