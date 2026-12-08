import test from 'node:test';
import assert from 'node:assert/strict';
import { highlightRects, simplify, hitAnnotation, transition, tombstone } from './annotations.ts';

const memo = (fields) => ({ memo: { id: 'a', arxivId: '1', fingerprint: 'f', page: 1, x: 0, y: 0, text: '', deleted: false, revision: 4, ...fields }, editable: true });

test('highlight rects are clamped to the page and stored in 0..10000 units', () => {
 assert.deepEqual(highlightRects([{ x: .1, y: .2, width: .3, height: .02 }, { x: .95, y: .5, width: .2, height: .01 }, { x: .5, y: .5, width: 0, height: .01 }]), [[1000, 2000, 3000, 200], [9500, 5000, 500, 100]]);
});

test('ink simplification drops jitter, keeps the end point, and bounds size', () => {
 const points = [[0,0,500],[1,1,500],[2,2,500],[50,50,500],[52,51,500]];
 // The final sample replaces a nearby kept point so the stroke ends where the pen lifted.
 assert.deepEqual(simplify(points), [[0,0,500],[52,51,500]]);
 assert.equal(simplify(Array.from({length: 5000}, (_, i) => [i * 2 % 10000, i, 500])).length, 1500);
});

test('hit testing finds the highlight box or the stroke near the pointer', () => {
 const views = [memo({ id: 'h', kind: 'highlight', rects: [[1000, 1000, 2000, 300]] }), memo({ id: 'i', kind: 'ink', points: [[5000, 5000, 500], [6000, 5000, 500]] })];
 assert.equal(hitAnnotation(views, 1, 1500, 1100)?.memo.id, 'h');
 assert.equal(hitAnnotation(views, 1, 5500, 5050)?.memo.id, 'i');
 assert.equal(hitAnnotation(views, 1, 5500, 5300), undefined);
 assert.equal(hitAnnotation(views, 2, 1500, 1100), undefined);
});

test('undo/redo transitions use the server revision and strip tombstone payloads', () => {
 const stroke = memo({ kind: 'ink', color: 'red', width: 2, points: [[0,0,1],[1,1,1]] }).memo;
 assert.deepEqual(transition({ ...stroke, revision: 9 }, null), { ...tombstone({ ...stroke, revision: 9 }) });
 assert.equal(transition({ ...stroke, revision: 9 }, null).points, undefined);
 assert.equal(transition({ ...tombstone(stroke), revision: 10 }, stroke).revision, 10);
 assert.equal(transition(null, stroke).revision, 0);
 assert.equal(transition(null, null), null);
});
