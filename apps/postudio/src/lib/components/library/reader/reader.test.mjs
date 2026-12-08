import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';
import { compile } from 'svelte/compiler';

const root = fileURLToPath(new URL('../../../../..', import.meta.url));
let vite, reader;
before(async () => {
 vite = await createServer({ root, configFile: false, server: { middlewareMode: true }, appType: 'custom', logLevel: 'silent' });
 reader = await vite.ssrLoadModule('/src/lib/components/library/reader/reader-state.ts');
});
after(async () => { await vite?.close(); });

test('strict modern IDs and fixed authenticated API path', () => {
 for (const id of ['0704.0001', '1412.1234v2', '2501.12345v12']) {
  assert.equal(reader.validArxivId(id), true);
  assert.equal(reader.pdfPath(id), `/api/library/pdf/arxiv/${id}`);
 }
 for (const id of ['https://evil.test/a.pdf', '../2501.12345', '2501.12345.pdf', '2501.12345?x', '2513.12345', '2501.00000', '2501.12345v0', '2501.12345v01', '0703.1234', '2501.1234', '2501.12345\n']) {
  assert.equal(reader.validArxivId(id), false, id);
  assert.throws(() => reader.pdfPath(id), /invalid_arxiv_id/);
 }
});

test('page and zoom restoration is bounded and handles corrupt stored values', () => {
 assert.deepEqual(reader.boundedPosition(null, 20), { page: 1, zoom: 1 });
 assert.deepEqual(reader.boundedPosition({ page: 90, zoom: 9 }, 20), { page: 20, zoom: 3 });
 assert.deepEqual(reader.boundedPosition({ page: -1, zoom: 0 }, 20), { page: 1, zoom: .5 });
 assert.deepEqual(reader.boundedPosition({ page: NaN, zoom: Infinity }, 20), { page: 1, zoom: 1 });
 assert.deepEqual(reader.boundedPosition({ page: '3', zoom: '2' }, 20), { page: 1, zoom: 1 });
});

test('positions separate explicit versions and changed latest PDFs', () => {
 assert.notEqual(reader.positionKey('2501.12345v1', 'abc'), reader.positionKey('2501.12345v2', 'abc'));
 assert.notEqual(reader.positionKey('2501.12345', 'abc'), reader.positionKey('2501.12345', 'def'));
});

test('selection rectangles are normalized, clipped and bounded, not claimed as PDF coordinates', () => {
 const bounds = { left: 10, top: 20, width: 100, height: 200 };
 assert.deepEqual(reader.selectionRects([{ left: 0, top: 10, right: 60, bottom: 120 }], bounds), [{ x: 0, y: 0, width: .5, height: .5 }]);
 assert.deepEqual(reader.selectionRects([{ left: 200, top: 300, right: 220, bottom: 330 }], bounds), []);
 assert.deepEqual(reader.selectionRects([], { ...bounds, width: 0 }), []);
 assert.equal(reader.selectionRects(Array(250).fill({ left: 10, top: 20, right: 60, bottom: 120 }), bounds).length, 200);
});

test('reader compiles for browser and SSR without accessibility warnings', async () => {
 const source = await readFile(new URL('./PaperReader.svelte', import.meta.url), 'utf8');
 for (const generate of ['client', 'server']) {
  const result = compile(source, { filename: 'PaperReader.svelte', generate });
  assert.deepEqual(result.warnings, []);
 }
});

test('reader has local worker and no scripting, annotation, or HTML execution surface', async () => {
 const source = await readFile(new URL('./PaperReader.svelte', import.meta.url), 'utf8');
 assert.match(source, /pdf\.worker\.min\.mjs\?url/);
 assert.match(source, /enableXfa: false/);
 assert.match(source, /withCredentials: true/);
 assert.doesNotMatch(source, /getJSActions|getJavaScript|AnnotationLayer|PDFScriptingManager|\{@html|eval\(/);
 assert.doesNotMatch(source, /https?:\/\/.*(?:\.js|\.mjs)/);
 assert.match(source, /onselect\?\.\(anchor\)/); // a selection is handed to the host only from an explicit overlay button
});
