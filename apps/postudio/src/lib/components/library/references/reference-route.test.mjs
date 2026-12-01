import assert from 'node:assert/strict';
import { test } from 'node:test';
import { mkdtemp, writeFile, rm } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';
import { build } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { JSDOM } from 'jsdom';
const directory = fileURLToPath(new URL('.', import.meta.url));
const root = resolve(directory, '../../../../..');
const paper = (paperId, arxivId) => ({ paperId, arxivId, title: paperId, authors: ['Author'], doi: null, publishedAt: null, venue: null, sourceUrl: null, saved: false, lastActivityAtUnixMs: 0 });

test('mounted library wires selection → local resolve → target → Back, retaining source position and mobile panel', async () => {
 const temp = await mkdtemp(resolve(directory, '.reference-route-test-'));
 let dom;
 try {
  await writeFile(resolve(temp, 'state.js'), `export const page = {url:new URL('https://owner.test/library')};`);
  await writeFile(resolve(temp, 'Browser.svelte'), `<script>let {onopenpdf}=$props(); const source=${JSON.stringify(paper('source', '2401.12345'))};</script><button onclick={()=>onopenpdf(source)}>Open source fixture</button>`);
  // Stub only PDF rendering. Route, editor, resolver HTTP client and reference card are real.
  await writeFile(resolve(temp, 'Reader.svelte'), `<script>
   import {onMount} from 'svelte';
   let {arxivId,title,initialLocation,onposition,onselect}=$props();
   onMount(()=>onposition({arxivId,pdfFingerprint:'fingerprint-'+arxivId,page:arxivId==='2401.12345'?7:1,zoom:1.5,scrollTop:321}));
  </script><div aria-label="Reader test surface" data-paper={title} data-initial={JSON.stringify(initialLocation)}>
   <button onclick={()=>onselect({arxivId,pdfFingerprint:'fingerprint-'+arxivId,page:7,text:'[12] DOI 10.1234/target',coordinateSpace:'viewport-normalized',rects:[]})}>Select actual bibliography row</button></div>`);
  const entry = resolve(temp, 'entry.js');
  await writeFile(entry, `export {mount,unmount,flushSync} from 'svelte'; export {default as Route} from '${resolve(root, 'src/routes/library/+page.svelte')}';`);
  const result = await build({ root, configFile: false, plugins: [svelte()], resolve: { alias: [
   { find: '$app/state', replacement: resolve(temp, 'state.js') },
   { find: '$lib/components/library/LibraryBrowser.svelte', replacement: resolve(temp, 'Browser.svelte') },
   { find: '$lib/components/library/reader/PaperReader.svelte', replacement: resolve(temp, 'Reader.svelte') },
   { find: '$lib', replacement: resolve(root, 'src/lib') },
  ] }, define: { 'import.meta.env.VITE_MOCK': 'false' }, logLevel: 'error', build: { write: false, minify: false, lib: { entry, name: 'RouteTest', formats: ['iife'] } } });
  const bundle = (Array.isArray(result) ? result[0] : result).output.find((o) => o.type === 'chunk').code;
  dom = new JSDOM('<!doctype html><div id="root"></div>', { runScripts: 'outside-only', pretendToBeVisual: true, url: 'https://owner.test/library' });
  const requests = [];
  dom.window.AbortSignal.timeout = () => undefined;
  dom.window.fetch = async (path, options) => {
   requests.push({ path, options });
   if (path === '/api/library/references/resolve') return { ok: true, json: async () => ({ status: 'found', targetPaperId: 'target', candidates: [{ paper: paper('target', '2401.12346'), evidence: ['exact_doi'] }], reason: 'verified_identifier', candidatesTruncated: false }) };
   if (path === '/api/library/papers/target') return { ok: true, json: async () => ({ paper: paper('target', '2401.12346'), activities: [], notes: [] }) };
   throw new Error(`Unexpected request ${path}`);
  };
  dom.window.eval(bundle);
  const api = dom.window.RouteTest;
  let component;
  api.flushSync(() => { component = api.mount(api.Route, { target: dom.window.document.querySelector('#root') }); });
  const settle = async () => { await new Promise((r) => setTimeout(r, 0)); api.flushSync(); };
  const click = (label) => {
   const button = [...dom.window.document.querySelectorAll('button')].find((b) => b.textContent.includes(label));
   assert.ok(button, `missing ${label}`); api.flushSync(() => button.click());
  };
  await settle();
  click('Open source fixture'); await settle();
  click('Select actual bibliography row'); await settle();
  assert.equal([...dom.window.document.querySelectorAll('button')].find((b) => b.textContent === '서재 / 참고문헌').getAttribute('aria-pressed'), 'true');
  assert.match(dom.window.document.body.textContent, /Selected bibliography entry · p.7/);
  const form = dom.window.document.querySelector('form');
  api.flushSync(() => form.dispatchEvent(new dom.window.Event('submit', { bubbles: true, cancelable: true })));
  await settle();
  click('Open in library'); await settle();
  assert.equal(dom.window.document.querySelector('[aria-label="Reader test surface"]').dataset.paper, 'target');
  click('Previous paper'); await settle();
  const source = dom.window.document.querySelector('[aria-label="Reader test surface"]');
  assert.equal(source.dataset.paper, 'source');
  assert.deepEqual(JSON.parse(source.dataset.initial), { arxivId: '2401.12345', pdfFingerprint: 'fingerprint-2401.12345', page: 7, zoom: 1.5, scrollTop: 321 });
  const saved = JSON.parse(dom.window.sessionStorage.getItem('postudio:library-reference-navigation:v1'));
  assert.equal(saved.mobilePanel, 'paper'); assert.equal(saved.frames[0].location.page, 7);
  assert.doesNotMatch(JSON.stringify(saved), /DOI|\[12\]/);
  assert.equal(requests.length, 2);
  assert.equal(requests[0].path, '/api/library/references/resolve');
  assert.equal(requests[1].path, '/api/library/papers/target');
  api.unmount(component);
 } finally { dom?.window.close(); await rm(temp, { recursive: true, force: true }); }
});
