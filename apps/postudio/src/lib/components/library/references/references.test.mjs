import assert from 'node:assert/strict';
import { test, before } from 'node:test';
import { mkdtemp, writeFile, rm } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';
import { build } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { JSDOM } from 'jsdom';
import { prepareReferenceSearchDraft } from './reference-draft.js';
import { identifierSuggestions } from './selection-reference.js';

const directory = fileURLToPath(new URL('.', import.meta.url));
const root = resolve(directory, '../../../../..');
let bundle;
before(async () => {
 const temp = await mkdtemp(resolve(directory, '.reference-test-'));
 try {
  const entry = resolve(temp, 'entry.js');
  await writeFile(entry, `export { mount, unmount, flushSync } from 'svelte';
 export { default as Card } from '${resolve(directory, 'ReferenceCard.svelte')}';
 export { default as Lookup } from '${resolve(directory, 'ReferenceLookup.svelte')}';
 export { default as Review } from '${resolve(directory, 'ChatDraftReview.svelte')}';
 export { getChatDraftSnapshot, setChatDraft } from '${resolve(root, 'src/lib/chats.ts')}';
 export { appendReferenceDraft } from '${resolve(root, 'src/lib/library/reference-chat-draft.ts')}';
 export { pushReader, backReader, navigationSnapshot, readNavigation } from '${resolve(root, 'src/lib/library/reference-navigation.ts')}';
 export { resolveReference } from '${resolve(root, 'src/lib/library/client.ts')}';`);
  const result = await build({ root, configFile: false, plugins: [svelte()], resolve: { alias: { $lib: resolve(root, 'src/lib') } }, define: { 'import.meta.env.VITE_MOCK': 'false' }, logLevel: 'error', build: { write: false, minify: false, lib: { entry, name: 'ReferenceTest', formats: ['iife'] } } });
  bundle = (Array.isArray(result) ? result[0] : result).output.find((o) => o.type === 'chunk').code;
 } finally { await rm(temp, { recursive: true, force: true }); }
});

test('identifier suggestions never invent a title or resolve a citation number', () => {
 assert.deepEqual(identifierSuggestions('[12]'), { doi: '', arxivId: '', multiple: false, citationKey: '12' });
 assert.equal(identifierSuggestions('arXiv:2401.12345v2').arxivId, '2401.12345v2');
 assert.equal(identifierSuggestions('https://arxiv.org/abs/2401.12345').arxivId, '2401.12345');
 assert.equal(identifierSuggestions('https://evil.test/abs/2401.12345').arxivId, '');
 assert.equal(identifierSuggestions('2401.12345 is just a number').arxivId, '');
 assert.equal(identifierSuggestions('DOI 10.1234/ABC').doi, '10.1234/abc');
 assert.equal(identifierSuggestions('DOI 10.1234/ABC.').doi, '', 'ambiguous terminal punctuation requires correction');
 assert.equal(identifierSuggestions('10.1234/a 10.1234/b').multiple, true);
 assert.equal(identifierSuggestions('10.1234/a 10.1234/b').doi, '');
});

test('public search draft is an explicit metadata allowlist, not a selection/context serialization', () => {
 const draft = prepareReferenceSearchDraft({ title: 'Public title', authors: ['Public Author'], year: '2024', doi: 'https://doi.org/10.1234/ABC',
  rawText: 'PRIVATE SELECTION', note: 'PRIVATE NOTE', chatTitle: 'PRIVATE CHAT', surroundingText: 'PRIVATE PDF', sourcePaperVersionId: 'PRIVATE SOURCE', citationKey: 'PRIVATE KEY', context: { secret: 'PRIVATE CONTEXT' } });
 assert.equal(draft.requiresExplicitSend, true);
 assert.equal(draft.kind, 'reference_search_draft');
 assert.equal(draft.citation.doi, '10.1234/abc');
 assert.doesNotMatch(JSON.stringify(draft), /PRIVATE/);
 assert.equal(prepareReferenceSearchDraft({ rawText: 'private-only selection' }), null);
 assert.equal(prepareReferenceSearchDraft({ doi: 'not a DOI', arxivId: '2400.12345' }), null);
});

function mount(props, name = 'Card', fetcher = async () => { throw new Error('unexpected network'); }) {
 const dom = new JSDOM('<!doctype html><div id="root"></div>', { runScripts: 'outside-only', pretendToBeVisual: true });
 dom.window.fetch = fetcher;
 dom.window.AbortSignal.timeout = () => undefined;
 dom.window.eval(bundle);
 const api = dom.window.ReferenceTest;
 let component;
 api.flushSync(() => { component = api.mount(api[name], { target: dom.window.document.querySelector('#root'), props }); });
 return { dom, api, document: dom.window.document, close() { api.unmount(component); dom.window.close(); } };
}
const paper = { paperId: 'paper-one', title: 'Shared title', authors: ['Ada'] };

test('verified card opens via callback only on explicit click and escapes extraction', () => {
 const opens = []; const drafts = [];
 const ui = mount({ citationKey: '12', rawText: '<script>private()</script>', citation: { title: 'Shared title' }, resolution: { status: 'found', targetPaperId: paper.paperId, candidates: [{ paper, evidence: ['exact_doi'] }], reason: 'verified_identifier' }, onOpenInLibrary: (id) => opens.push(id), onPrepareChatSearch: (draft) => drafts.push(draft) });
 try {
  assert.deepEqual(opens, []); assert.deepEqual(drafts, []);
  assert.equal(ui.document.querySelector('script'), null);
  assert.match(ui.document.querySelector('[role="status"]').textContent, /verified/);
  const button = ui.document.querySelector('button');
  assert.equal(button.type, 'button'); button.click();
  assert.deepEqual(opens, ['paper-one']); assert.deepEqual(drafts, []);
 } finally { ui.close(); }
});

test('ambiguous card labels possible matches and prepares a draft without sending or linking', () => {
 const drafts = []; const opens = [];
 const ui = mount({ citationKey: '7', rawText: 'PRIVATE NOTE', citation: { title: 'Shared title' }, resolution: { status: 'ambiguous', targetPaperId: null, candidates: [{ paper, evidence: ['possible_metadata'] }], reason: 'confirmation_required' }, onOpenInLibrary: (id) => opens.push(id), onPrepareChatSearch: (draft) => drafts.push(draft) });
 try {
  assert.match(ui.document.body.textContent, /not linked automatically/);
  assert.equal(drafts.length, 0);
  [...ui.document.querySelectorAll('button')].find((b) => /Prepare/.test(b.textContent)).click();
  assert.equal(drafts.length, 1); assert.equal(drafts[0].requiresExplicitSend, true);
  assert.doesNotMatch(JSON.stringify(drafts), /PRIVATE/); assert.deepEqual(opens, []);
 } finally { ui.close(); }
});

test('local resolver client posts only to the owner endpoint and distinguishes transport failure', async () => {
 const ui = mount({ citationKey: '1', citation: {}, resolution: null });
 try {
  const calls = [];
  const occurrence = { sourcePaperVersionId: 'version', citationKey: '1', rawText: 'private selected row', pageIndex: 2, title: null, authors: [], year: null, doi: '10.1234/a', arxivId: null };
  const result = await ui.api.resolveReference(occurrence, async (path, options) => { calls.push({ path, options }); return { ok: true, json: async () => ({ status: 'not_found' }) }; });
  assert.equal(result.status, 'not_found');
  assert.equal(calls[0].path, '/api/library/references/resolve');
  assert.equal(calls[0].options.credentials, 'same-origin');
  assert.equal(calls[0].options.method, 'POST');
  assert.deepEqual(JSON.parse(calls[0].options.body), occurrence);
  await assert.rejects(ui.api.resolveReference(occurrence, async () => ({ ok: false, status: 403 })), /reference_lookup_failed/);
 } finally { ui.close(); }
});

test('draft append preserves existing text, requires consent and rejects stale review', () => {
 const ui = mount({ citationKey: '1', citation: {}, resolution: null });
 try {
  const draft = prepareReferenceSearchDraft({ title: 'Public reference' });
  ui.api.setChatDraft('existing', 'PRIVATE EXISTING DRAFT');
  const snapshot = ui.api.getChatDraftSnapshot('existing');
  assert.equal(ui.api.appendReferenceDraft('existing', draft, snapshot, false), 'consent_required');
  assert.equal(ui.api.getChatDraftSnapshot('existing').text, 'PRIVATE EXISTING DRAFT');
  ui.api.setChatDraft('existing', 'CHANGED WHILE REVIEWING');
  assert.equal(ui.api.appendReferenceDraft('existing', draft, snapshot, true), 'changed');
  const fresh = ui.api.getChatDraftSnapshot('existing');
  assert.equal(ui.api.appendReferenceDraft('existing', draft, fresh, true), 'prepared');
  assert.match(ui.api.getChatDraftSnapshot('existing').text, /^CHANGED WHILE REVIEWING\n\nFind this reference/);
  assert.equal(ui.api.getChatDraftSnapshot('other').text, '');
 } finally { ui.close(); }
});

test('return stack preserves source fingerprint, page, zoom, scroll and mobile panel, without private context', () => {
 const ui = mount({ citationKey: '1', citation: {}, resolution: null });
 try {
  const location = { arxivId: '2401.12345', pdfFingerprint: 'version-one', page: 7, zoom: 1.5, scrollTop: 321 };
  const source = { paper: { ...paper, paperId: 'source' }, location, rawText: 'PRIVATE' };
  const frames = ui.api.pushReader([source], { ...paper, paperId: 'target' });
  const back = ui.api.backReader(frames);
  assert.equal(back[0].location, location);
  const serialized = JSON.stringify(ui.api.navigationSnapshot(frames, 'paper'));
  assert.doesNotMatch(serialized, /PRIVATE|Shared title/);
  const restored = ui.api.readNavigation(JSON.parse(serialized));
  assert.equal(restored.mobilePanel, 'paper');
  assert.equal(restored.frames[0].location.page, 7);
  assert.equal(restored.frames[0].location.pdfFingerprint, 'version-one');
  assert.equal(restored.frames[0].location.scrollTop, 321);
 } finally { ui.close(); }
});

test('selected citation number alone cannot call resolver; corrected metadata is reviewed locally', async () => {
 const requests = [];
 const selection = { arxivId: '2401.12345', pdfFingerprint: 'version-one', page: 5, text: '[12]', coordinateSpace: 'viewport-normalized', rects: [] };
 const ui = mount({ selection, onopen: () => {}, onclose: () => {} }, 'Lookup', async (path, options) => {
  requests.push({ path, options });
  return { ok: true, json: async () => ({ status: 'not_found', targetPaperId: null, candidates: [], reason: 'no_local_match', candidatesTruncated: false }) };
 });
 try {
  assert.equal(ui.document.querySelector('button[type="submit"]').disabled, true);
  assert.equal(requests.length, 0);
  const title = [...ui.document.querySelectorAll('label')].find((l) => l.textContent.startsWith('Public title')).querySelector('input');
  ui.api.flushSync(() => { title.value = 'Reviewed public title'; title.dispatchEvent(new ui.dom.window.Event('input', { bubbles: true })); });
  assert.equal(ui.document.querySelector('button[type="submit"]').disabled, false);
  ui.document.querySelector('form').dispatchEvent(new ui.dom.window.Event('submit', { bubbles: true, cancelable: true }));
  await new Promise((r) => setTimeout(r, 0)); ui.api.flushSync();
  assert.equal(requests.length, 1);
  assert.equal(requests[0].path, '/api/library/references/resolve');
  const occurrence = JSON.parse(requests[0].options.body);
  assert.equal(occurrence.title, 'Reviewed public title');
  assert.equal(occurrence.pageIndex, 4);
  assert.equal(occurrence.rawText, '[12]');
  assert.match(ui.document.querySelector('[role="status"]').textContent, /Not found/);
 } finally { ui.close(); }
});

test('draft review chooses an existing chat and changes composer only after consent', async () => {
 const requests = [];
 const ui = mount({ draft: prepareReferenceSearchDraft({ title: 'Public title' }), oncancel: () => {} }, 'Review', async (path, options) => {
  requests.push({ path, options });
  return { ok: true, text: async () => JSON.stringify({ chats: [{ chatId: 'chat-one', title: 'Private chat label' }] }) };
 });
 try {
  await new Promise((r) => setTimeout(r, 0)); ui.api.flushSync();
  ui.api.setChatDraft('chat-one', 'Existing words');
  const select = ui.document.querySelector('select');
  ui.api.flushSync(() => { select.value = 'chat-one'; select.dispatchEvent(new ui.dom.window.Event('change', { bubbles: true })); });
  const prepare = [...ui.document.querySelectorAll('button')].find((b) => b.textContent.startsWith('Prepare in'));
  assert.equal(prepare.disabled, true);
  const consent = ui.document.querySelector('input[type="checkbox"]');
  assert.ok(consent);
  ui.api.flushSync(() => consent.click());
  assert.equal(prepare.disabled, false);
  ui.api.flushSync(() => prepare.click());
  const text = ui.api.getChatDraftSnapshot('chat-one').text;
  assert.match(text, /^Existing words/); assert.match(text, /Public title/); assert.doesNotMatch(text, /Private chat label/);
  assert.match(ui.document.querySelector('[role="status"]').textContent, /not sent/);
  assert.equal(ui.document.querySelector('a').getAttribute('href'), '/c/chat-one');
  assert.equal(requests.length, 1); assert.equal(requests[0].path, '/api/chats'); assert.equal(requests[0].options.method, 'GET');
 } finally { ui.close(); }
});

test('unavailable and absent are distinct and a raw-only selection cannot become a public query', () => {
 for (const status of ['not_found', 'unavailable']) {
  const ui = mount({ citationKey: '1', rawText: 'PRIVATE RAW', citation: {}, resolution: { status, targetPaperId: null, candidates: [], reason: 'local' }, onPrepareChatSearch: () => assert.fail('no public metadata') });
  try {
   assert.match(ui.document.querySelector('[role="status"]').textContent, status === 'unavailable' ? /unavailable/ : /Not found/);
   assert.equal(ui.document.querySelector('button').disabled, true);
  } finally { ui.close(); }
 }
});
