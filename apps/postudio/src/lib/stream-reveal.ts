// Smooths bursty streamed text. The chat poller replaces the whole draft every ~250ms, so
// everything that arrived in that window would pop in at once. The visible length chases the
// received length with a speed proportional to the backlog (an exponential approach): text keeps
// moving at about the rate it arrives, with no stop-and-go, and lags the server by roughly TAU_MS.
// Steps end at word boundaries so the page is re-rendered per word rather than per character.
const TAU_MS = 420;
const MIN_CPS = 28;
const SNAP_BACKLOG = 4000;
const WORD_LOOKAHEAD = 6;

/** Next visible length (in UTF-16 units) after `dtMs`, given what is shown and what has arrived. */
export function nextRevealLength(text: string, shown: number, dtMs: number): number {
	const target = text.length;
	if (shown >= target) return target;
	const backlog = target - shown;
	if (backlog > SNAP_BACKLOG) return target - SNAP_BACKLOG / 2;
	const cps = Math.max(MIN_CPS, (backlog * 1000) / TAU_MS);
	let next = Math.min(target, shown + Math.max(1, Math.round((cps * Math.max(0, dtMs)) / 1000)));
	// Finish the word being revealed when its end is just ahead.
	for (let i = next; i < Math.min(target, next + WORD_LOOKAHEAD); i++) {
		const c = text.charCodeAt(i);
		if (c === 32 || c === 10) { next = i + 1; break; }
	}
	// Never end between the two halves of a surrogate pair.
	const last = text.charCodeAt(next - 1);
	if (next < target && last >= 0xd800 && last <= 0xdbff) next += 1;
	return next;
}
