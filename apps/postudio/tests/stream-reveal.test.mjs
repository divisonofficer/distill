import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createServer } from 'vite';

test('streamed text reveals smoothly, catches up, and never splits a surrogate pair', async () => {
 const vite = await createServer({ server: { middlewareMode: true }, appType: 'custom', logLevel: 'silent' });
 try {
  const { nextRevealLength } = await vite.ssrLoadModule('/src/lib/stream-reveal.ts');
  const burst = 'x'.repeat(300);
  const first = nextRevealLength(burst, 0, 50);
  assert.ok(first > 0 && first < burst.length, 'a burst is spread over several frames, not shown at once');
  let shown = 0, frames = 0, at10 = 0;
  while (shown < burst.length && frames < 200) { shown = nextRevealLength(burst, shown, 50); frames += 1; if (frames === 10) at10 = shown; }
  assert.equal(shown, burst.length);
  assert.ok(at10 > burst.length * 0.5, 'a burst is mostly out within half a second');
  assert.ok(frames <= 120, 'the tail still finishes');
  assert.ok(nextRevealLength('hello world again', 0, 100) === 6, 'a step ends at the word boundary just ahead');
  assert.equal(nextRevealLength('abc', 3, 50), 3, 'nothing to reveal');
  assert.equal(nextRevealLength('abc', 5, 50), 3, 'a shorter text clamps');
  assert.ok(nextRevealLength('a', 0, 0) >= 1, 'always progresses');
  const emoji = '😀'.repeat(40);
  for (let shown = 0, n = 0; shown < emoji.length && n < 200; n++) {
   shown = nextRevealLength(emoji, shown, 16);
   const code = emoji.charCodeAt(shown - 1);
   assert.ok(shown >= emoji.length || !(code >= 0xd800 && code <= 0xdbff), 'no lone high surrogate');
  }
  const huge = 'y'.repeat(20000);
  assert.ok(nextRevealLength(huge, 0, 16) > 10000, 'a huge backlog snaps close to the end');
 } finally { await vite.close(); }
});
