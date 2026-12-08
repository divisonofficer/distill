import assert from 'node:assert/strict';
import { test } from 'node:test';
import { JSDOM } from 'jsdom';
import { createServer } from 'vite';

function page(lines) {
 const dom = new JSDOM('<div class="sheet"><div class="textLayer"></div></div>');
 const { document, Range } = dom.window;
 globalThis.NodeFilter = dom.window.NodeFilter;
 Range.prototype.getClientRects = function () { return [{ left: 10, top: 10, right: 90, bottom: 20 }]; };
 const sheet = document.querySelector('.sheet'), layer = document.querySelector('.textLayer');
 sheet.getBoundingClientRect = () => ({ left: 0, top: 0, width: 100, height: 100 });
 for (const line of lines) { const span = document.createElement('span'); span.textContent = line; layer.append(span); }
 return { sheet, layer };
}

test('quotes are located exactly, through hyphenation, or by unique runs, and never by guessing', async () => {
 const vite = await createServer({ server: { middlewareMode: true }, appType: 'custom', logLevel: 'silent' });
 try {
  const { locateQuote } = await vite.ssrLoadModule('/src/lib/components/library/reader/pdf-evidence.ts');
  const lines = ['approaches across grasping, dexterous in-hand manipulation, non-', 'prehensile manipulation, deformable and articulated object', 'Unrelated column text that sits between the two quoted runs of the page here.', 'combining visuo-tactile point-cloud registration, non-linear state estimation'];
  const { sheet, layer } = page(lines);
  assert.equal(locateQuote(layer, sheet, 'dexterous in-hand manipulation, non-').coverage, 1, 'exact text');
  const hyphen = locateQuote(layer, sheet, 'dexterous in-hand manipulation, nonprehensile manipulation, deformable and articulated object');
  assert.equal(hyphen.coverage, 1, 'a line-break hyphen in the PDF does not break the match');
  assert.ok(hyphen.rects.length > 0);
  const crossed = locateQuote(layer, sheet, 'dexterous in-hand manipulation, nonprehensile manipulation, deformable and articulated object. The extractor then jumped columns and invented words that are not on this page at all. combining visuo-tactile point-cloud registration, non-linear state estimation');
  assert.ok(crossed.rects.length > 0 && crossed.coverage < 1, 'unique runs are highlighted and reported as partial');
  assert.deepEqual(locateQuote(layer, sheet, 'nothing in this sentence appears anywhere on the page whatsoever').rects, [], 'no match means no highlight');
  const twice = page(['the quick brown fox jumps over the lazy dog today', 'the quick brown fox jumps over the lazy dog today']);
  assert.deepEqual(locateQuote(twice.layer, twice.sheet, 'the quick brown fox jumps over the lazy dog today').rects, [], 'an ambiguous quote is not guessed');
 } finally { await vite.close(); }
});
