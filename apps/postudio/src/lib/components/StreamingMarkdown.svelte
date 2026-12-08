<script lang="ts">
import Markdown from '$lib/components/Markdown.svelte';
import { nextRevealLength } from '$lib/stream-reveal';

// Shows `text` as a continuous stream even when it arrives in bursts. Reduced motion shows it as received.
let { text, pageLinks = false, onpagejump }: { text: string; pageLinks?: boolean; onpagejump?: (page: number) => void } = $props();
let shown = $state(0);
const FRAME_MS = 33;

$effect(() => {
	const target = text;
	if (typeof window === 'undefined' || window.matchMedia('(prefers-reduced-motion: reduce)').matches) { shown = target.length; return; }
	if (shown > target.length) shown = target.length;
	if (shown === target.length) return;
	let frame = 0, last = performance.now(), current = shown;
	const tick = (now: number) => {
		if (now - last >= FRAME_MS) {
			current = nextRevealLength(target, current, now - last);
			last = now;
			shown = current;
		}
		if (current < target.length) frame = requestAnimationFrame(tick);
	};
	frame = requestAnimationFrame(tick);
	return () => cancelAnimationFrame(frame);
});
</script>

<Markdown text={text.slice(0, shown)} {pageLinks} {onpagejump} />
