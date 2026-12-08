// Fade-in for text that just appeared. The rendered Markdown is replaced on every frame, so the
// characters shown in the last few frames are wrapped again each time, with a negative animation delay
// equal to their age: they continue their fade where they were instead of restarting or popping.
const SKIP = 'pre, .katex, .math-block, button, svg, .code-block, .table-wrap th';

/** Wraps the characters from visible offset `from` to `to` (offsets into `root.textContent`) in `.tk` spans. */
export function wrapFresh(root: HTMLElement, from: number, to: number, ageMs: number): void {
	if (to <= from) return;
	const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
	const nodes: { node: Text; start: number }[] = [];
	let offset = 0;
	for (let n = walker.nextNode(); n; n = walker.nextNode()) {
		const node = n as Text;
		if (offset + node.length > from && offset < to) nodes.push({ node, start: offset });
		offset += node.length;
		if (offset >= to) break;
	}
	for (const { node, start } of nodes) {
		if (node.parentElement?.closest(SKIP)) continue;
		const a = Math.max(0, from - start), b = Math.min(node.length, to - start);
		if (b <= a) continue;
		let target = node;
		if (a > 0) target = node.splitText(a);
		if (b - a < target.length) target.splitText(b - a);
		const span = document.createElement('span');
		span.className = 'tk';
		span.style.animationDelay = `-${Math.round(ageMs)}ms`;
		target.replaceWith(span);
		span.appendChild(target);
	}
}
