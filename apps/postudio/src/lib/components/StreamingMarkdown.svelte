<script lang="ts">
import { untrack } from 'svelte';
import Markdown from '$lib/components/Markdown.svelte';
import { nextRevealLength } from '$lib/stream-reveal';
import { idleState, type IdleState } from '$lib/stream-idle';
import { wrapFresh } from '$lib/stream-decorate';

// Shows `text` as a continuous stream even though it arrives in bursts: the visible length chases the
// received length every frame, the characters that just appeared fade in (blur to sharp, 320 ms), new
// blocks rise a little, and a caret at the end of the text shows whether the answer is flowing,
// pausing or taking long. Reduced motion shows the text as received, with a still caret.
let { text, pageLinks = false, onpagejump, reason = '' }: { text: string; pageLinks?: boolean; onpagejump?: (page: number) => void; reason?: string } = $props();
let shown = $state(0), idle = $state<IdleState>('flow');
let box = $state<HTMLElement>();
const reduced = typeof window !== 'undefined' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
const FADE_MS = 320, RISE_MS = 240;
let lastReveal = performance.now();

$effect(() => {
	const target = text;
	if (typeof window === 'undefined' || reduced) { shown = target.length; return; }
	if (shown > target.length) shown = target.length;
	let frame = 0, last = performance.now(), current = shown;
	const tick = (now: number) => {
		// A long answer is re-parsed less often so the page stays smooth.
		const step = target.length > 8000 ? 66 : 33;
		if (current < target.length && now - last >= step) {
			current = nextRevealLength(target, current, now - last);
			last = now;
			shown = current; lastReveal = now;
		}
		const state = current < target.length ? 'flow' : idleState(now - lastReveal);
		if (state !== idle) idle = state;
		frame = requestAnimationFrame(tick);
	};
	frame = requestAnimationFrame(tick);
	return () => cancelAnimationFrame(frame);
});

// What the page showed after the last render: how long the visible text was, and when blocks appeared.
const marks: { from: number; to: number; at: number }[] = [];
const births: number[] = [];
let measured = 0, decoratedShown = -1;

function decorate() {
	const root = box?.querySelector<HTMLElement>('.md');
	if (!root || !box) return;
	box.querySelectorAll('.caret').forEach((n) => n.remove());
	const now = performance.now();
	if (!reduced && shown !== decoratedShown) {
		decoratedShown = shown;
		const length = root.textContent?.length ?? 0;
		if (length > measured) marks.push({ from: measured, to: length, at: now });
		measured = length;
		while (marks.length && now - marks[0].at > FADE_MS) marks.shift();
		for (const m of marks) wrapFresh(root, m.from, m.to, now - m.at);
		const blocks = [...root.querySelectorAll<HTMLElement>(':scope > *:not(ul):not(ol), :scope > ul > li, :scope > ol > li')];
		while (births.length < blocks.length) births.push(now);
		blocks.forEach((b, i) => { const age = now - births[i]; if (age < RISE_MS && i > 0) { b.classList.add('blk-in'); b.style.animationDelay = `-${Math.round(age)}ms`; } });
	}
	const caret = document.createElement('span');
	caret.className = `caret${idle !== 'flow' ? ' caret--wait' : ''}${idle === 'long' || idle === 'slow' ? ' caret--long' : ''}${idle === 'slow' ? ' caret--slow' : ''}${reduced ? ' caret--still' : ''}`;
	const label = idle === 'slow' ? '조금 오래 걸려요 · 멈추려면 ■를 누르세요' : (reason || '이어서 쓰는 중');
	caret.innerHTML = '<b></b><b></b><b></b><em></em>';
	caret.lastElementChild!.textContent = label;
	const texts = root.querySelectorAll<HTMLElement>('p, h1, h2, h3, h4, li');
	const lastText = texts.length ? texts[texts.length - 1] : null;
	const tail = root.lastElementChild;
	if (lastText && (tail === lastText || tail?.contains(lastText))) lastText.appendChild(caret); else root.appendChild(caret);
}
$effect(() => {
	shown; idle; reason;
	untrack(decorate);
});
</script>

<div bind:this={box} class="streaming" aria-busy="true"><Markdown text={text.slice(0, shown)} {pageLinks} {onpagejump} /></div>

<style>
	.streaming :global(.tk) { animation: tk 320ms cubic-bezier(.2, .7, .2, 1) both; }
	@keyframes -global-tk { from { opacity: 0; filter: blur(3px); } to { opacity: 1; filter: blur(0); } }
	.streaming :global(.blk-in) { animation: rise 240ms cubic-bezier(.2, .7, .2, 1) both; }
	@keyframes -global-rise { from { opacity: 0; transform: translateY(4px); } to { opacity: 1; transform: none; } }
	.streaming :global(.caret) { display: inline-flex; align-items: center; height: 17px; margin-left: 3px; vertical-align: -3px; white-space: nowrap; }
	.streaming :global(.caret b) { display: block; flex-shrink: 0; width: 8px; height: 17px; border-radius: 2px; background: currentColor; transition: width .22s cubic-bezier(.2,.7,.2,1), height .22s cubic-bezier(.2,.7,.2,1), border-radius .22s, margin .22s, opacity .2s; animation: caret-breathe 1s ease-in-out infinite; }
	.streaming :global(.caret b + b) { width: 0; height: 6px; opacity: 0; margin-left: 0; animation: none; }
	@keyframes -global-caret-breathe { 50% { opacity: .35; } }
	/* Pausing: the bar becomes three dots that keep moving, so a pause reads as "working", not "stuck". */
	.streaming :global(.caret--wait b) { width: 6px; height: 6px; border-radius: 50%; color: #66666b; background: #66666b; animation: caret-wave 1.1s ease-in-out infinite; }
	.streaming :global(.caret--wait b + b) { width: 6px; opacity: 1; margin-left: 3px; }
	.streaming :global(.caret--wait b:nth-child(2)) { animation-delay: .15s; }
	.streaming :global(.caret--wait b:nth-child(3)) { animation-delay: .3s; }
	@keyframes -global-caret-wave { 0%, 60%, 100% { transform: translateY(0); opacity: .4; } 30% { transform: translateY(-3px); opacity: 1; } }
	.streaming :global(.caret em) { font-style: normal; font-size: 12.5px; font-weight: 500; max-width: 0; opacity: 0; margin-left: 0; overflow: hidden; transition: max-width .35s cubic-bezier(.2,.7,.2,1), opacity .3s, margin .3s; background: linear-gradient(90deg, #8a8a90 0%, #8a8a90 40%, #d0d0d6 50%, #8a8a90 60%, #8a8a90 100%) 0 0 / 250% 100%; -webkit-background-clip: text; background-clip: text; color: transparent; animation: caret-shimmer 1.8s linear infinite; }
	.streaming :global(.caret--long em) { max-width: 300px; opacity: 1; margin-left: 9px; }
	.streaming :global(.caret--slow b) { background: #c98a00; }
	.streaming :global(.caret--slow em) { background-image: linear-gradient(90deg, #a06a00 0%, #a06a00 40%, #e8c77a 50%, #a06a00 60%, #a06a00 100%); }
	@keyframes -global-caret-shimmer { from { background-position: 100% 0; } to { background-position: -150% 0; } }
	.streaming :global(.caret--still b), .streaming :global(.caret--still em) { animation: none; }
	@media (prefers-reduced-motion: reduce) { .streaming :global(.tk), .streaming :global(.blk-in), .streaming :global(.caret b), .streaming :global(.caret em) { animation: none; } }
</style>
