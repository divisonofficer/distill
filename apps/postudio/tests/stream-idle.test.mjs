import test from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'vite';

const vite = await createServer({ server: { middlewareMode: true }, appType: 'custom', logLevel: 'error' });
const { idleState } = await vite.ssrLoadModule('/src/lib/stream-idle.ts');
test('a pause grows from flowing to waiting, long and slow', () => {
	assert.equal(idleState(0), 'flow');
	assert.equal(idleState(299), 'flow');
	assert.equal(idleState(300), 'wait');
	assert.equal(idleState(1499), 'wait');
	assert.equal(idleState(1500), 'long');
	assert.equal(idleState(7999), 'long');
	assert.equal(idleState(8000), 'slow');
});
await vite.close();
