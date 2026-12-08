import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createServer } from 'vite';

test('page mentions in prose become jump buttons, and nothing else is touched', async () => {
 const vite = await createServer({ server: { middlewareMode: true }, appType: 'custom', logLevel: 'silent' });
 try {
  const { linkPageMentions, renderMarkdown } = await vite.ssrLoadModule('/src/lib/markdown.ts');
  const jump = (n, text) => `<button type="button" class="page-link" data-page-jump="${n}">${text}</button>`;
  assert.equal(linkPageMentions('<p>12쪽, 부록 B절을 보세요.</p>'), `<p>${jump(12, '12쪽')}, 부록 B절을 보세요.</p>`);
  assert.equal(linkPageMentions('<p>3–4쪽, IV-A</p>'), `<p>${jump(3, '3–4쪽')}, IV-A</p>`, 'a range links to its first page');
  assert.equal(linkPageMentions('<p>PDF 13쪽에서 4쪽까지</p>'), `<p>PDF ${jump(13, '13쪽')}에서 ${jump(4, '4쪽')}까지</p>`);
  for (const same of ['<p>한 쪽씩 보기, 두 쪽 나란히</p>', '<p>버전 1.2쪽</p>', '<p><code>12쪽</code></p>', '<p><a href="/x">12쪽</a></p>', '<pre>3쪽</pre>', '<p>no mention</p>', '<p><button type="button">3쪽</button></p>']) {
   assert.equal(linkPageMentions(same), same, same);
  }
  const list = linkPageMentions('<ol>\n<li><strong>3–4쪽</strong> — 기본이에요.</li>\n<li>12쪽 부록</li>\n</ol>');
  assert.match(list, /data-page-jump="3"/);
  assert.match(list, /data-page-jump="12"/);
  assert.equal(typeof renderMarkdown, 'function');
 } finally { await vite.close(); }
});

test('arXiv links resolve to a paper id so they can open in the PDF viewer', async () => {
 const vite = await createServer({ server: { middlewareMode: true }, appType: 'custom', logLevel: 'silent' });
 try {
  const { arxivIdFromUrl } = await vite.ssrLoadModule('/src/lib/markdown.ts');
  assert.equal(arxivIdFromUrl('https://arxiv.org/abs/2610.21090'), '2610.21090');
  assert.equal(arxivIdFromUrl('https://arxiv.org/pdf/2607.09329v1.pdf'), '2607.09329v1');
  assert.equal(arxivIdFromUrl('https://www.alphaxiv.org/abs/2607.09329'), '2607.09329');
  for (const other of ['https://example.com/abs/2610.21090', 'http://arxiv.org/abs/2610.21090', 'https://arxiv.org/abs/hep-th/9901001', 'https://arxiv.org:8080/abs/2610.21090', 'not a url', 'https://user@arxiv.org/abs/2610.21090']) assert.equal(arxivIdFromUrl(other), undefined, other);
 } finally { await vite.close(); }
});
