// Smooths bursty streamed text. The chat poller replaces the whole draft every ~250ms, so
// everything that arrived in that window would pop in at once. Instead the visible length
// chases the received length: it drains the backlog in roughly CATCH_UP_MS, never slower
// than MIN_CPS, so text keeps flowing and never lags far behind the server.
const CATCH_UP_MS = 320;
const MIN_CPS = 45;
const SNAP_BACKLOG = 4000;

/** Next visible length (in UTF-16 units) after `dtMs`, given what is shown and what has arrived. */
export function nextRevealLength(text: string, shown: number, dtMs: number): number {
	const target = text.length;
	if (shown >= target) return target;
	const backlog = target - shown;
	if (backlog > SNAP_BACKLOG) return target - SNAP_BACKLOG / 2;
	const cps = Math.max(MIN_CPS, (backlog * 1000) / CATCH_UP_MS);
	let next = Math.min(target, shown + Math.max(1, Math.round((cps * Math.max(0, dtMs)) / 1000)));
	// Never end between the two halves of a surrogate pair.
	const last = text.charCodeAt(next - 1);
	if (next < target && last >= 0xd800 && last <= 0xdbff) next += 1;
	return next;
}
