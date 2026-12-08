import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createServer } from 'vite';

const P = '0123456789abcdef0123456789abcdef';
const receipt = (json) => `[[POSTUDIO_PROJECT_PROPOSAL_V1 ${JSON.stringify(json)}]]`;

test('proposal receipts are read, validated again and removed from the visible answer', async () => {
 const vite = await createServer({ server: { middlewareMode: true }, appType: 'custom', logLevel: 'silent' });
 try {
  const { splitProjectProposals, readProposal } = await vite.ssrLoadModule('/src/lib/project-proposals.ts');
  const add = { op: 'add_evidence', project: P, papers: [{ arxivId: '2610.21090', title: 'RoboCloth' }, { arxivId: '2607.09329' }] };
  const text = `두 논문을 추가하자는 제안이에요.\n\n${receipt(add)}\n\n${receipt({ op: 'remove_evidence', project: P, evidence: [P] })}`;
  const { text: shown, proposals } = splitProjectProposals(text);
  assert.equal(shown, '두 논문을 추가하자는 제안이에요.');
  assert.equal(proposals.length, 2);
  assert.equal(proposals[0].papers.length, 2);
  for (const bad of [{ op: 'add_evidence', project: 'x', papers: [{ arxivId: '2610.21090' }] }, { op: 'add_evidence', project: P, papers: [] }, { op: 'add_evidence', project: P, papers: [{ arxivId: 'nope' }] }, { op: 'drop_project', project: P }, { op: 'remove_evidence', project: P, evidence: ['zz'] }, null, 'x']) assert.equal(readProposal(bad), null, JSON.stringify(bad));
  assert.equal(splitProjectProposals('[[POSTUDIO_PROJECT_PROPOSAL_V1 not json]]\n끝').proposals.length, 0);
  assert.equal(splitProjectProposals('그냥 답변').text, '그냥 답변');
 } finally { await vite.close(); }
});

test('applying a proposal changes only what it names, creating a project or claim when asked', async () => {
 const vite = await createServer({ server: { middlewareMode: true }, appType: 'custom', logLevel: 'silent' });
 try {
  const { applyProposal, readProposal } = await vite.ssrLoadModule('/src/lib/project-proposals.ts');
  const calls = [];
  const project = { id: P, name: '촉각', claims: [{ id: 'c'.repeat(32), title: '기존 주장', order: 0 }], evidence: [{ id: 'e'.repeat(32) }, { id: 'f'.repeat(32) }] };
  const api = {
   list: async () => [], get: async () => structuredClone(project),
   create: async (name) => { calls.push(['create', name]); return { ...structuredClone(project), id: 'a'.repeat(32), name, claims: [], evidence: [] }; },
   patch: async (id, patch) => { calls.push(['patch', patch]); return { ...structuredClone(project), id, name: '새 프로젝트', claims: [], evidence: [] }; },
   addClaim: async (id, title) => { calls.push(['claim', title]); return { id: 'd'.repeat(32), title, order: 1 }; },
   addEvidence: async (id, input) => { calls.push(['add', input.paper.arxivId, input.paper.title, input.claimId, input.origin, input.chatId]); return { evidence: {}, created: input.paper.arxivId !== '2607.09329' }; },
   patchEvidence: async (id, eid, patch) => { calls.push(['move', eid.slice(0, 1), patch.claimId]); return {}; },
   removeEvidence: async (id, eid) => { calls.push(['remove', eid.slice(0, 1)]); }
  };
  const ctx = { api, fetchTitle: async (id) => (id === '2607.09329' ? 'Dynamic Inverse Rendering' : null), chatId: 'chat1', messageId: 'm1' };
  const added = await applyProposal({ op: 'add_evidence', project: P, claim: '기존 주장', papers: [{ arxivId: '2610.21090' }, { arxivId: '2607.09329' }] }, ctx);
  assert.deepEqual(calls.splice(0), [['add', '2610.21090', 'arXiv 2610.21090', 'c'.repeat(32), 'chat', 'chat1'], ['add', '2607.09329', 'Dynamic Inverse Rendering', 'c'.repeat(32), 'chat', 'chat1']]);
  assert.match(added.summary, /1편을 담았어요 · 1편은 이미 있었어요|근거 1건을 담았어요 · 1건은 이미 있었어요/);
  const quoted = await applyProposal({ op: 'add_evidence', project: P, papers: [{ arxivId: '2610.21090', page: 3, quote: 'a quote' }, { arxivId: '2610.21090', page: 5, quote: 'b' }] }, ctx);
  assert.match(quoted.summary, /근거 2건을 담았어요/, 'quotes are evidence items, not papers');
  calls.splice(0);
  await applyProposal({ op: 'add_evidence', newProject: { name: '새 연구', question: '질문?' }, claim: '새 주장', papers: [{ arxivId: '2610.21090', title: 'T' }] }, ctx);
  assert.deepEqual(calls.splice(0).map((c) => c[0]), ['create', 'patch', 'claim', 'add']);
  const made = [];
  const tickets = { create: async (project, input) => { made.push(['create', input]); return { id: 'T-7', title: input.title }; }, patch: async (project, id, patch) => { made.push(['patch', id, patch]); return { id, title: 'x' }; }, move: async (project, id, input) => { made.push(['move', id, input.status]); return { id }; } };
  const ticket = await applyProposal({ op: 'create_ticket', project: P, title: '프로젝트 제안 완성', kind: 'write', due: '2026-12-24', body: '긴 설명', claim: '기존 주장', checklist: ['a', 'b'], evidence: ['e'.repeat(32), 'a'.repeat(32)] }, { ...ctx, tickets });
  assert.match(ticket.summary, /T-7 “프로젝트 제안 완성” 티켓을 만들었어요/);
  assert.equal(ticket.ticketId, 'T-7');
  assert.deepEqual(made[0][1].evidenceIds, ['e'.repeat(32)], 'only evidence that exists in the project is linked');
  assert.equal(made[0][1].claimId, 'c'.repeat(32));
  assert.deepEqual(made[1], ['patch', 'T-7', { checklist: [{ text: 'a', done: false }, { text: 'b', done: false }] }]);
  assert.equal(readProposal({ op: 'update_ticket', project: P, ticket: 'T-5' }), null, 'an update needs a change');
  assert.equal(readProposal({ op: 'move_ticket', project: P, ticket: 'T-5', status: 'archived' }), null);
  assert.equal(readProposal({ op: 'create_ticket', project: P, title: 'x', due: '2026-12-24' }).due, '2026-12-24');
  const moved = await applyProposal({ op: 'move_evidence', project: P, evidence: ['e'.repeat(32)], claim: null }, ctx);
  assert.deepEqual(calls.splice(0), [['move', 'e', null]]);
  assert.match(moved.summary, /미분류/);
  await assert.rejects(applyProposal({ op: 'remove_evidence', project: P, evidence: ['9'.repeat(32)] }, ctx), /찾을 수 없어요/);
  assert.deepEqual(calls, [], 'nothing is removed when an id is unknown');
  await applyProposal({ op: 'remove_evidence', project: P, evidence: ['e'.repeat(32), 'f'.repeat(32)] }, ctx);
  assert.deepEqual(calls.splice(0), [['remove', 'e'], ['remove', 'f']]);
 } finally { await vite.close(); }
});
