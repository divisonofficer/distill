<!--
  캐럿 — 흐를 땐 막대, 멈추면 점 3개 물결, 길어지면 이유 한 줄, 아주 길면 호박색 안내.
  mode: 'flow' | 'wait' | 'long' | 'slow'   reason: 서버 status 문구(이모지 금지 — 빛 지나가는 글자에서 깨짐)
-->
<script lang="ts">
  import type { CaretMode } from './stream.svelte';
  let { mode, reason = null }: { mode: CaretMode; reason?: string | null } = $props();
  const text = $derived(mode === 'slow' ? '조금 오래 걸려요 · ■로 멈출 수 있어요' : (reason ?? '이어서 쓰는 중'));
</script>

<span
  class="caret"
  class:wait={mode !== 'flow'}
  class:long={mode === 'long' || mode === 'slow'}
  class:slow={mode === 'slow'}
  aria-hidden="true"><b></b><b></b><b></b><em>{text}</em></span>

<style>
  .caret { display: inline-flex; align-items: center; height: 17px; margin-left: 3px; vertical-align: -3px; white-space: nowrap; font-family: var(--font-sans, system-ui, sans-serif); }
  b { display: block; flex-shrink: 0; width: 8px; height: 17px; border-radius: 2px; background: var(--text, #1a1a1c); animation: breathe 1s ease-in-out infinite;
      transition: width .22s var(--ease, cubic-bezier(.2,.7,.2,1)), height .22s var(--ease, cubic-bezier(.2,.7,.2,1)), border-radius .22s, background .3s, margin .22s, opacity .2s; }
  b + b { width: 0; height: 6px; opacity: 0; margin-left: 0; animation: none; }
  .wait b { width: 6px; height: 6px; border-radius: 50%; background: var(--text-4, #66666b); animation: wave 1.1s ease-in-out infinite; }
  .wait b + b { width: 6px; opacity: 1; margin-left: 3px; }
  .wait b:nth-child(2) { animation-delay: .15s; }
  .wait b:nth-child(3) { animation-delay: .3s; }
  em { font-style: normal; font-size: 12.5px; font-weight: 500; max-width: 0; opacity: 0; margin-left: 0; overflow: hidden;
       transition: max-width .35s var(--ease, cubic-bezier(.2,.7,.2,1)), opacity .3s, margin .3s;
       background: linear-gradient(90deg, #8a8a90 0%, #8a8a90 40%, #d0d0d6 50%, #8a8a90 60%, #8a8a90 100%); background-size: 250% 100%;
       -webkit-background-clip: text; background-clip: text; color: transparent; animation: shimmer 1.8s linear infinite; }
  .long em { max-width: 260px; opacity: 1; margin-left: 9px; }
  .slow b { background: #c98a00; }
  .slow em { background-image: linear-gradient(90deg, #a06a00 0%, #a06a00 40%, #e8c77a 50%, #a06a00 60%, #a06a00 100%); }
  @keyframes breathe { 50% { opacity: .35; } }
  @keyframes wave { 0%, 60%, 100% { transform: translateY(0); opacity: .4; } 30% { transform: translateY(-3px); opacity: 1; } }
  @keyframes shimmer { from { background-position: 100% 0; } to { background-position: -150% 0; } }
  /* Reduced motion: the bar and dots pulse in opacity instead of moving; the reason is plain text. */
  @media (prefers-reduced-motion: reduce) { .wait b { animation-name: pulse; } em { animation: none; background: none; -webkit-text-fill-color: currentColor; color: #66666b; } }
  @keyframes pulse { 0%, 100% { opacity: .35; } 50% { opacity: 1; } }
</style>
