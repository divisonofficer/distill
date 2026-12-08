<script lang="ts">
import { onDestroy, untrack } from 'svelte';
import { StreamController } from '$lib/stream/stream.svelte';
import StreamMessage from '$lib/stream/StreamMessage.svelte';

// The answer as it is written. The page gives the whole draft each time it changes; only the part that
// is new is handed to the stream controller, which paces it frame by frame, fades the new text in,
// opens blocks as they start and shows the caret (flowing, pausing, slow). Tables and formulas are
// shown as written until they close and are then drawn by the ordinary Markdown renderer.
let { text, pageLinks = false, onpagejump, reason = '' }: { text: string; pageLinks?: boolean; onpagejump?: (page: number) => void; reason?: string } = $props();

const ctl = new StreamController();
let sent = '', started = false;

$effect(() => {
	const next = text;
	untrack(() => {
		if (!started) { ctl.begin(); started = true; }
		if (next.startsWith(sent)) {
			const delta = next.slice(sent.length);
			if (delta) ctl.push(delta);
		} else { ctl.begin(); ctl.push(next); } // the draft was rewritten: start over
		sent = next;
	});
});
$effect(() => { const why = reason; if (why) untrack(() => ctl.status(why)); });
onDestroy(() => ctl.destroy());
</script>

<div class="streaming"><StreamMessage {ctl} {pageLinks} {onpagejump} /></div>
