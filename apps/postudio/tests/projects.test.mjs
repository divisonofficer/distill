import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createServer } from 'vite';

test('reader selections become evidence, and evidence opens through its own path', async () => {
 const vite = await createServer({ server: { middlewareMode: true }, appType: 'custom', logLevel: 'silent' });
 try {
  const { evidenceFromAnchor, evidenceHref } = await vite.ssrLoadModule('/src/lib/projects.ts');
  const anchor = { arxivId: '2612.00432', pdfFingerprint: 'abcdef0123', page: 3, text: 'x'.repeat(5000), coordinateSpace: 'viewport-normalized', rects: [{ x: 0, y: 0, width: 1, height: 1 }] };
  const arxiv = evidenceFromAnchor(anchor, 'A paper');
  assert.deepEqual(arxiv.paper, { arxivId: '2612.00432', title: 'A paper' });
  assert.equal(arxiv.page, 3);
  assert.equal(arxiv.quote.length, 4000, 'the quote is capped to what the server accepts');
  assert.equal(arxiv.pdfFingerprint, 'abcdef0123');
  assert.equal(arxiv.origin, 'reader');
  assert.ok(!('rects' in arxiv), 'rectangles are never stored; the quote is located again on return');
  const upload = evidenceFromAnchor({ ...anchor, arxivId: 'upload:paper_abc', pdfFingerprint: null }, 'Uploaded');
  assert.deepEqual(upload.paper, { uploadPaperId: 'paper_abc', title: 'Uploaded' });
  assert.ok(!('pdfFingerprint' in upload));
  const base = { id: 'e1', addedAtUnixMs: 1, origin: 'reader', page: 3, quote: 'q' };
  assert.equal(evidenceHref('p1', { ...base, paper: { arxivId: '2612.00432', title: 't' } }), '/library?arxiv=2612.00432&project=p1&evidence=e1');
  assert.equal(evidenceHref('p1', { ...base, paper: { uploadPaperId: 'paper_abc', libraryPaperId: 'paper_lib', title: 't' } }), '/library?paper=paper_lib&project=p1&evidence=e1');
  assert.equal(evidenceHref('p1', { id: 'e2', addedAtUnixMs: 1, origin: 'library', paper: { arxivId: '2612.00432', title: 't' } }), '/library?arxiv=2612.00432', 'a paper-level evidence has no place to go to');
  assert.equal(evidenceHref('p1', { ...base, paper: { doi: '10.1000/x', title: 't' } }), null);
 } finally { await vite.close(); }
});
