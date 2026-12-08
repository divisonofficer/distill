import test from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'vite';

const P = '0123456789abcdef0123456789abcdef';
const vite = await createServer({ server: { middlewareMode: true }, appType: 'custom', logLevel: 'error' });
const notes = await vite.ssrLoadModule('/src/lib/project-notes.ts');
const proposals = await vite.ssrLoadModule('/src/lib/project-proposals.ts');

test('counts, statuses and link labels', () => {
	const list = [{ kind: 'idea' }, { kind: 'idea' }, { kind: 'decision' }];
	assert.deepEqual(notes.noteCounts(list.map((n) => ({ ...n, status: 'seed' }))), { all: 3, idea: 2, question: 0, decision: 1 });
	assert.deepEqual([...notes.NOTE_STATUSES.decision], ['active', 'superseded']);
	assert.equal(notes.noteCounts([{ kind: 'idea', status: 'dropped' }, { kind: 'decision', status: 'superseded' }]).all, 0, 'dropped and superseded notes are not counted');
	assert.equal(notes.groupOf({ kind: 'idea', status: 'review' }), 'now');
	assert.equal(notes.groupOf({ kind: 'question', status: 'open' }), 'now');
	assert.equal(notes.groupOf({ kind: 'decision', status: 'active' }), 'decision');
	assert.equal(notes.groupOf({ kind: 'idea', status: 'dropped' }), 'done');
	assert.equal(notes.canEditText({ kind: 'decision', createdAt: 0 }, 1000), true);
	assert.equal(notes.canEditText({ kind: 'decision', createdAt: 0 }, 25 * 3600 * 1000), false, 'a decision is fixed after a day');
	assert.equal(notes.canEditText({ kind: 'idea', createdAt: 0 }, 99 * 3600 * 1000), true);
});

test('note proposals are re-validated in the browser and applied only on approval', async () => {
	const ok = proposals.readProposal({ op: 'create_note', project: P, kind: 'decision', title: ' 외부 카메라 기본 ', body: '이유', links: [{ kind: 'ticket', ref: 'T-5' }, { kind: 'chat', ref: 'abcdefgh' }, { kind: 'evidence', ref: 'nope' }] });
	assert.equal(ok.title, '외부 카메라 기본');
	assert.deepEqual(ok.links, [{ kind: 'ticket', ref: 'T-5' }], 'only valid link shapes survive');
	for (const bad of [{ op: 'create_note', project: P, kind: 'memory', title: 'x' }, { op: 'add_memory', project: P, text: '' }, { op: 'create_note', project: P, kind: 'idea', title: '' }, { op: 'update_note', project: P, note: 'N-1' }, { op: 'update_note', project: P, note: '1', title: 'x' }]) assert.equal(proposals.readProposal(bad), null, JSON.stringify(bad));
	assert.equal(proposals.readProposal({ op: 'create_note', project: P, kind: 'decision', title: 'x', status: 'seed' }).status, undefined, 'a status that does not fit the kind is dropped');

	const calls = [];
	const e = 'e'.repeat(32);
	const api = { get: async () => ({ id: P, name: 'p', claims: [], evidence: [{ id: e }] }) };
	const store = { create: async (project, input) => { calls.push(input); return { id: 'N-7', title: input.title }; }, patch: async (project, id, patch) => { calls.push([id, patch]); return { id, title: 'x' }; } };
	const made = await proposals.applyProposal({ op: 'create_note', project: P, kind: 'idea', title: '그림자 보정', links: [{ kind: 'evidence', ref: e }, { kind: 'evidence', ref: 'f'.repeat(32) }, { kind: 'ticket', ref: 'T-1' }] }, { api, notes: store });
	assert.match(made.summary, /N-7 “그림자 보정”을\(를\) 아이디어로 남겼어요/);
	assert.deepEqual(calls[0].links.map((l) => l.ref), [e, 'T-1'], 'links to evidence that is gone are dropped');
	const mem = [];
	const line = await proposals.applyProposal({ op: 'add_memory', project: P, label: '셋업', text: 'Piper 팔' }, { api, memory: { add: async (project, input) => { mem.push(input); return { label: input.label ?? '기타', text: input.text }; } } });
	assert.match(line.summary, /메모리에 추가했어요 · 셋업: Piper 팔/);
	assert.equal(proposals.readProposal({ op: 'add_memory', project: P, label: '비밀', text: 'x' }).label, undefined);
	const L = 'b'.repeat(32), ops = [];
	const store2 = { add: async () => ({}), change: async (project, id, input) => { ops.push(['change', id, input]); return { label: input.label ?? '셋업', text: input.text }; }, remove: async (project, id) => { ops.push(['remove', id]); } };
	assert.equal(proposals.readProposal({ op: 'update_memory', project: P, line: L }), null, 'an edit needs a change');
	assert.equal(proposals.readProposal({ op: 'remove_memory', project: P, line: 'nope' }), null);
	const fixed = await proposals.applyProposal({ op: 'update_memory', project: P, line: L, text: '손목 F/T 6축' }, { api, memory: store2 });
	assert.match(fixed.summary, /메모리를 고쳤어요 · 셋업: 손목 F\/T 6축/);
	await proposals.applyProposal({ op: 'remove_memory', project: P, line: L }, { api, memory: store2 });
	assert.deepEqual(ops, [['change', L, { text: '손목 F/T 6축' }], ['remove', L]]);
	const edited = await proposals.applyProposal({ op: 'update_note', project: P, note: 'N-7', status: 'review' }, { api, notes: store });
	assert.equal(edited.noteId, 'N-7');
	assert.deepEqual(calls[1], ['N-7', { status: 'review' }]);
});
await vite.close();
