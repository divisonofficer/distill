// How a pause in a streamed answer is shown. The caret is a breathing bar while text flows; when it
// stops it turns into three moving dots (so a pause looks like work, not a stall); later it says what
// is being waited for; much later it says it is slow and that the owner may stop it.
export type IdleState = 'flow' | 'wait' | 'long' | 'slow';
export const WAIT_MS = 300, LONG_MS = 1500, SLOW_MS = 8000;
export function idleState(idleMs: number): IdleState {
	return idleMs < WAIT_MS ? 'flow' : idleMs < LONG_MS ? 'wait' : idleMs < SLOW_MS ? 'long' : 'slow';
}
