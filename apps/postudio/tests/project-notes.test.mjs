import test from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'vite';

const P = '0123456789abcdef0123456789abcdef';
const vite = await createServer({ server: { middlewareMode: true }, appType: 'custom', logLevel: 'error' });
const notes = await vite.ssrLoadModule('/src/lib/project-notes.ts');
const proposals = await vite.ssrLoadModule('/src/lib/project-proposals.ts');

test('counts, statuses and link labels', () => {
	const list = [{ kind: 'idea' }, { kind: 'idea' }, { kind: 'decision' }];
	assert.deepEqual(notes.noteCounts(list), { all: 3, idea: 2, question: 0, decision: 1, memory: 0 });
	assert.deepEqual([...notes.NOTE_STATUSES.decision], ['recorded']);
	const lookup = { claims: { c1: '주장' }, evidence: { e1: 'RoboCloth p.3' } };
	assert.equal(notes.linkLabel({ kind: 'claim', ref: 'c1' }, lookup), '주장 · 주장');
	assert.equal(notes.linkLabel({ kind: 'evidence', ref: 'gone' }, lookup), '근거 · 삭제된 근거');
	assert.equal(notes.linkLabel({ kind: 'ticket', ref: 'T-5' }, lookup), 'T-5');
});

test('note proposals are re-validated in the browser and applied only on approval', async () => {
	const ok = proposals.readProposal({ op: 'create_note', project: P, kind: 'decision', title: ' 외부 카메라 기본 ', body: '이유', links: [{ kind: 'ticket', ref: 'T-5' }, { kind: 'chat', ref: 'abcdefgh' }, { kind: 'evidence', ref: 'nope' }] });
	assert.equal(ok.title, '외부 카메라 기본');
	assert.deepEqual(ok.links, [{ kind: 'ticket', ref: 'T-5' }], 'only valid link shapes survive');
	for (const bad of [{ op: 'create_note', project: P, kind: 'todo', title: 'x' }, { op: 'create_note', project: P, kind: 'idea', title: '' }, { op: 'update_note', project: P, note: 'N-1' }, { op: 'update_note', project: P, note: '1', title: 'x' }]) assert.equal(proposals.readProposal(bad), null, JSON.stringify(bad));
	assert.equal(proposals.readProposal({ op: 'create_note', project: P, kind: 'decision', title: 'x', status: 'seed' }).status, undefined, 'a status that does not fit the kind is dropped');

	const calls = [];
	const e = 'e'.repeat(32);
	const api = { get: async () => ({ id: P, name: 'p', claims: [], evidence: [{ id: e }] }) };
	const store = { create: async (project, input) => { calls.push(input); return { id: 'N-7', title: input.title }; }, patch: async (project, id, patch) => { calls.push([id, patch]); return { id, title: 'x' }; } };
	const made = await proposals.applyProposal({ op: 'create_note', project: P, kind: 'idea', title: '그림자 보정', links: [{ kind: 'evidence', ref: e }, { kind: 'evidence', ref: 'f'.repeat(32) }, { kind: 'ticket', ref: 'T-1' }] }, { api, notes: store });
	assert.match(made.summary, /N-7 “그림자 보정”을\(를\) 아이디어로 남겼어요/);
	assert.deepEqual(calls[0].links.map((l) => l.ref), [e, 'T-1'], 'links to evidence that is gone are dropped');
	const edited = await proposals.applyProposal({ op: 'update_note', project: P, note: 'N-7', status: 'review' }, { api, notes: store });
	assert.equal(edited.noteId, 'N-7');
	assert.deepEqual(calls[1], ['N-7', { status: 'review' }]);
});
await vite.close();
