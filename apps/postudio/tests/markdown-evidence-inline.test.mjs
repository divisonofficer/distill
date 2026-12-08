import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createServer } from 'vite';

test('page-citation chips flow at the end of the sentence they support', async () => {
 const vite = await createServer({ server: { middlewareMode: true }, appType: 'custom', logLevel: 'silent' });
 try {
  const { inlineEvidenceChips } = await vite.ssrLoadModule('/src/lib/markdown.ts');
  const chip = (n) => `<button type="button" data-page-evidence="${n}" class="paper-evidence-inline"><span>${n}</span> p.3</button>`;
  const two = inlineEvidenceChips(`<p>본문입니다.</p>\n<p>${chip(1)}</p>\n<p>${chip(2)}</p>\n<p>다음 문단</p>\n`);
  assert.equal(two, `<p>본문입니다. ${chip(1)} ${chip(2)}</p>\n<p>다음 문단</p>\n`, 'consecutive chips join the previous paragraph');
  const list = inlineEvidenceChips(`<ol>\n<li>첫째 항목</li>\n</ol>\n<p>${chip(3)}</p>\n<ol start="2">\n<li>둘째</li>\n</ol>\n`);
  assert.equal(list, `<ol>\n<li>첫째 항목 ${chip(3)}</li>\n</ol>\n<ol start="2">\n<li>둘째</li>\n</ol>\n`, 'a chip after a list item stays on that item');
  const equation = `<p><span class="katex-display">x</span></p>\n<p>${chip(4)}</p>\n`;
  assert.equal(inlineEvidenceChips(equation), equation, 'display math keeps the chip on its own row');
  const lone = `<p>${chip(5)}</p>\n`;
  assert.equal(inlineEvidenceChips(lone), lone, 'a chip with nothing before it is untouched');
  const pending = '<span class="paper-evidence-inline paper-evidence-pending" role="img" aria-label="근거 확인 중">· · ·</span>';
  assert.equal(inlineEvidenceChips(`<p>스트리밍 중인 문장.</p>\n<p>${pending}</p>\n<p>${pending}</p>\n`), `<p>스트리밍 중인 문장. ${pending} ${pending}</p>\n`, 'pending chips take the place the real chips will');
  assert.equal(inlineEvidenceChips('<p>no chips</p>\n'), '<p>no chips</p>\n');
 } finally { await vite.close(); }
});
