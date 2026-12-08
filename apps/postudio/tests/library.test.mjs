import assert from 'node:assert/strict';
import { before, after, test } from 'node:test';
import { mkdtemp, writeFile, rm } from 'node:fs/promises';
import { resolve } from 'node:path';
import { createRequire } from 'node:module';
import { JSDOM } from 'jsdom';
const require = createRequire(new URL('../package.json', import.meta.url));
const { createServer, build } = require('vite');
const { svelte } = require('@sveltejs/vite-plugin-svelte');
const root = new URL('..', import.meta.url).pathname;
let vite, api, fixtures, bundle, paperContext, reader, sharing, resources;
before(async () => {
 vite = await createServer({ root, configFile: false, plugins: [svelte()], server: { middlewareMode: true }, appType: 'custom' });
 api = await vite.ssrLoadModule('/src/lib/library/client.ts');
 paperContext = await vite.ssrLoadModule('/src/lib/library/chat-paper-context.ts');
 reader = await vite.ssrLoadModule('/src/lib/library/chat-reader.ts');
 resources = await vite.ssrLoadModule('/src/lib/library/chat-resources.ts');
 sharing = await vite.ssrLoadModule('/src/lib/library/sharing.ts');
 fixtures = await vite.ssrLoadModule('/src/lib/library/fixture.ts');
 const temp = await mkdtemp(resolve(root, 'tests/.library-test-'));
 try {
  const entry = resolve(temp, 'entry.js');
  await writeFile(entry, `export { mount, unmount, flushSync } from 'svelte';\nexport { default as Browser } from '${resolve(root, 'src/lib/components/library/LibraryBrowser.svelte')}';\nexport { fixtureLibraryClient } from '${resolve(root, 'src/lib/library/fixture.ts')}';`);
  const result = await build({ root, configFile: false, plugins: [svelte()], resolve: { alias: { $lib: resolve(root, 'src/lib') } }, logLevel: 'error', build: { write: false, minify: false, lib: { entry, name: 'LibraryTest', formats: ['iife'] } } });
  bundle = (Array.isArray(result) ? result[0] : result).output.find((item) => item.type === 'chunk').code;
 } finally { await rm(temp, { recursive: true, force: true }); }
});
after(async () => { await vite?.close(); });

test('library sharing codes require an existing paired peer and preserve other approvals', () => {
 const [a,b,c] = ['a','b','c'].map(n => n.repeat(64));
 const peers = sharing.sharingPeers({peers:[{nodeId:a,origin:'https://a.ts.net'},{nodeId:b,origin:'https://b.ts.net'}]});
 const code = sharing.parseSharingCode(sharing.makeSharingCode('library-1', 42));
 assert.deepEqual(code, {libraryId:'library-1',epoch:42});
 assert.equal(sharing.parseSharingCode('postudio-library:library-1:0'), null);
 assert.equal(sharing.parseSharingCode('https://outside.example'), null);
 const status = {libraryId:'library-1',enabled:false,scope:'captures_only',approvedPeers:{[b]:2,[c]:7}};
 assert.deepEqual(sharing.sharingUpdate(status, peers, a, code), {libraryId:'library-1',enabled:true,approvedPeers:{[a]:42,[b]:2}});
 assert.equal(sharing.sharingUpdate(status, peers, c, code), null);
 assert.equal(sharing.sharingUpdate(status, peers, a, {...code, libraryId:'other'}), null);
});

test('chat viewer persists only validated per-tab document and position on refresh', () => {
 const contents = new Map();
 const tab = Object.assign(new EventTarget(), { sessionStorage: {
  getItem: key => contents.get(key) ?? null,
  setItem: (key, value) => contents.set(key, value),
  removeItem: key => contents.delete(key),
 }});
 const paper = { arxivId: '2511.04831', title: 'Isaac Lab' };
 const location = {...paper, pdfFingerprint:'0123456789abcdef', page:6, zoom:1.4, scrollTop:250, layout:'two', fit:false, scrollRatio:.4};
 const dispose = reader.persistChatReader(tab);
 reader.showChatPaper(paper, 'paper', location);
 reader.chatReader.update(state => ({...state, selection:{chatId:'chat-id', anchor:{text:'private excerpt'}}}));
 tab.dispatchEvent(new Event('pagehide'));
 assert.doesNotMatch([...contents.values()][0], /private excerpt|chat-id/);
 dispose();
 reader.closeChatPaper();
 const stop = reader.persistChatReader(tab);
 let restored;
 const unsubscribe = reader.chatReader.subscribe(value => { restored = value; });
 assert.equal(restored.panel, 'paper');
 assert.equal(restored.location.page, 6);
 assert.equal(restored.location.scrollRatio, .4);
 assert.equal(restored.selection, null);
 assert.equal(reader.readChatReaderSnapshot({paper:{...paper, arxivId:'https://example.com'}}), null);
 reader.closeChatPaper();
 stop(); unsubscribe();
 assert.equal(contents.size, 0);
});

test('paper tabs restore their positions and attachments do not clear the open papers', () => {
 const a = {arxivId:'2511.04831',title:'Isaac Lab'}, b = {arxivId:'1707.06347',title:'PPO'};
 let state;
 const stop = reader.chatReader.subscribe(next => state = next);
 reader.showChatPaper(a);
 reader.trackChatPaper({arxivId:a.arxivId,pdfFingerprint:'12345678',page:4,zoom:1,scrollTop:20});
 reader.showChatPaper(b);
 reader.showChatResource({kind:'file',title:'test.txt',text:'private'});
 assert.equal(state.tabs.length,2);
 reader.showChatPaper(a);
 assert.equal(state.resource,null);
 assert.equal(state.location.page,4);
 reader.closeChatPaper(a.arxivId);
 assert.equal(state.paper.arxivId,b.arxivId);
 reader.closeChatPaper(); stop();
});

test('same-work evidence reuses an open alias and falls back only on a matching version failure', () => {
 const first = {arxivId:'1707.06347v2',title:'PPO'};
 const second = {arxivId:'2611.05738',title:'OdorSpaces'};
 const cite = {arxivId:'1707.06347',page:5,sha256:'a'.repeat(64),quote:null};
 let state, evidence;
 const stop = reader.chatReader.subscribe(v => state=v);
 const stopEvidence = reader.readerEvidence.subscribe(v => evidence=v);
 reader.showChatPaper(first);
 reader.showChatPaper(second);
 reader.showPageEvidence(cite,'answer-id',1);
 assert.equal(state.paper.arxivId,first.arxivId);
 assert.equal(state.tabs.length,2);
 assert.equal(evidence.sourceArxivId,cite.arxivId);
 reader.retryPageEvidenceSource(first.arxivId,'b'.repeat(64));
 assert.equal(state.tabs.length,2);
 reader.retryPageEvidenceSource(first.arxivId,cite.sha256);
 assert.equal(state.paper.arxivId,cite.arxivId);
 assert.equal(state.tabs.length,3);
 for (const tab of state.tabs) reader.closeChatPaper(tab.paper.arxivId);
 stopEvidence(); stop();
});

test('venue labels keep their source and never upgrade a search hit to an author statement', async () => {
 const meta = await vite.ssrLoadModule('/src/lib/library/paper-metadata.ts');
 const base = {journalRef:null, arxivDoi:null, search:{status:'none', candidates:[]}};
 assert.deepEqual(meta.venueFromPublication({...base, journalRef:'Phys.Rev.D76'}), {label:'Phys.Rev.D76', source:'arXiv 저자 기재'});
 assert.equal(meta.venueFromPublication({...base, search:{status:'matched', candidates:[{venue:'CVPR', year:2016}]}}).source, 'Crossref 제목·저자 일치');
 assert.equal(meta.venueFromPublication({...base, search:{status:'multiple', candidates:[{venue:'A',year:1},{venue:'B',year:2}]}}).label, '게재 후보 2건');
 assert.equal(meta.venueFromPublication(base).preprint, true);
 assert.equal(meta.venueFromPublication({...base, search:{status:'unavailable', candidates:[]}}), null);
 assert.equal(meta.authorLine(['Schulman, John','Wolski, Filip']), 'Schulman 외 1명');
 const calls = [];
 const fake = async url => { calls.push(url); return new Response(JSON.stringify({papers:{'1707.06347':{title:'PPO',authors:['Schulman, John'],submittedDate:'2017/07/20',doi:null,journalRef:null}, '0704.0001':{title:''}}, pending:[]})); };
 await meta.ensurePaperMetadata(['1707.06347','1707.06347','not-an-id'], fake);
 let state; const stop = meta.paperMeta.subscribe(v => state = v);
 assert.equal(state['1707.06347'].title, 'PPO');
 assert.equal(state['0704.0001'], undefined);
 assert.equal(calls.length, 1);
 stop();
});

test('resources distinguish real attachments, paper receipts and allowlisted figures', () => {
 const paper = {arxivId:'1707.06347',title:'PPO'};
 const items = resources.chatResources([
  {messageId:'u',role:'user',text:'',textFiles:[{name:'test.txt',text:'file'},paperContext.chatPaperAttachment(paper,null)]},
  {messageId:'a',role:'assistant',textFiles:[],text:'![arXiv 원문 그림 1](https://arxiv.org/html/1707.06347v1/x.png)\n\n![arXiv 원문 그림 2](https://bad.example/x.png)\n\n```md\n![arXiv 원문 그림 3](https://arxiv.org/html/1707.06347v1/y.png)\n```\n\n---\n\n**alphaXiv 논문 검색: 결과 1건**\n- [Isaac Lab](<https://alphaxiv.org/overview/2511.04831>)'},
 ]);
 assert.deepEqual(items.papers.map(x => x.title),['Isaac Lab','PPO']);
 assert.deepEqual(items.images.map(x => x.title),['arXiv 원문 그림 1']);
 assert.deepEqual(items.files.map(x => x.title),['test.txt']);
});

test('viewer context includes the current arXiv ID and only matching selected text', () => {
 const paper = { arxivId: '2511.04831', title: 'Isaac Lab' };
 const selected = { arxivId: paper.arxivId, page: 4, pdfFingerprint: '0123456789abcdef', text: 'This experiment uses a real robot.' };
 const context = paperContext.chatPaperAttachment(paper, selected);
 assert.match(context.text, /arXiv ID: 2511\.04831/);
 assert.match(context.text, /POSTUDIO_PDF_SELECTION_V1 4/);
 assert.deepEqual(paperContext.selectedPaperEvidence([context]), { ...paper, page: 4, fingerprint: selected.pdfFingerprint, quote: selected.text });
 assert.deepEqual(paperContext.splitPaperEvidence('답변\n[[POSTUDIO_PDF_EVIDENCE_1]]\n다음 문장'), {body:'답변\n다음 문장', used:true});
 assert.equal(paperContext.selectedPaperEvidence([{...context, name:'unrelated.txt'}]), null);
 const ordinary = {name:context.name,text:'ordinary user-uploaded file'};
 const legacy = paperContext.chatPaperAttachment(paper, {...selected,pdfFingerprint:null});
 const metadata = paperContext.chatPaperAttachment(paper,null);
 const previews = paperContext.splitChatAttachments([ordinary,context,legacy,metadata]);
 assert.deepEqual(previews.attachments,[ordinary]);
 assert.deepEqual(previews.papers.map(p => [p.page, !!p.evidence]), [[4,true],[4,false],[null,false]]);
 assert.equal(previews.papers[0].quote, selected.text);
 const marker = (quote, arxivId = paper.arxivId) => `[[POSTUDIO_BODY_EVIDENCE_V1 ${JSON.stringify({arxivId,title:paper.title,quote})}]]`;
 const q1 = 'This experiment uses a real robot.';
 const q2 = 'A second experiment evaluates more than one simulation policy.';
 assert.deepEqual(paperContext.splitBodyEvidence(['Answer',marker(q1),marker(q2),marker(q1),marker(q2,'javascript:invalid')].join('\n')), {body:'Answer',quotes:[{...paper,quote:q1},{...paper,quote:q2}]});
 assert.match(context.text, /does not provide the full PDF/);
 assert.doesNotMatch(paperContext.chatPaperAttachment(paper, { ...selected, arxivId: '1706.03762' }).text, /real robot/);
 assert.doesNotMatch(paperContext.chatPaperAttachment(paper, null).text, /PDF page 4/);
 assert.equal(paperContext.chatPaperAttachment({ ...paper, arxivId: 'https://elsewhere.example' }, null), null);
});

test('official paper citations open the app reader without creating a record', async () => {
 assert.equal(api.paperViewerLink('https://www.alphaxiv.org/abs/1706.03762v2?from=chat'), '/library?arxiv=1706.03762v2');
 assert.equal(api.paperViewerLink('https://arxiv.org/pdf/1706.03762.pdf'), '/library?arxiv=1706.03762');
 assert.equal(api.paperViewerLink('https://arxiv.org.example.com/abs/1706.03762'), undefined);
 assert.equal(api.paperViewerLink('https://arxiv.org/abs/not-an-id'), undefined);
 const local = await api.paperForViewer(fixtures.fixtureLibraryClient(), '1706.03762v2');
 assert.equal(local.paperId, 'fixture-attention');
 assert.equal(local.arxivId, '1706.03762v2');
 const preview = await api.paperForViewer(fixtures.fixtureLibraryClient(), '2511.04831');
 assert.equal(preview.paperId, 'preview:2511.04831');
 assert.equal(preview.saved, false);
});

test('real client uses guarded same-origin contract, opaque IDs, query/cursor and ordered unique batch', async () => {
 const calls = [];
 const client = api.libraryClient(async (path, options) => { calls.push({ path, options }); return new Response(JSON.stringify({ papers: [], nextCursor: null })); });
 await client.list({ q: '저자 & DOI', state: 'saved', limit: 50, cursor: 'opaque+/=' });
 const url = new URL(calls[0].path, 'https://owner.test');
 assert.equal(url.pathname, '/api/library/papers');
 assert.equal(url.searchParams.get('q'), '저자 & DOI');
 assert.equal(url.searchParams.get('cursor'), 'opaque+/=');
 assert.equal(url.searchParams.get('state'), 'saved');
 assert.equal(calls[0].options.credentials, 'same-origin');
 await client.detail('paper/a?');
 assert.equal(calls[1].path, '/api/library/papers/paper%2Fa%3F');
 await client.archive({ requestId: 'stable-id', paperIds: ['b', 'a', 'b'] });
 assert.deepEqual(JSON.parse(calls[2].options.body), { requestId: 'stable-id', paperIds: ['b', 'a'] });
 assert.equal(calls[2].options.method, 'POST');
 assert.equal(calls[2].options.headers['Content-Type'], 'application/json');
 assert.throws(() => client.list({ limit: 51 }), /invalid_limit/);
 assert.throws(() => api.archiveRequest(Array.from({ length: 51 }, (_, i) => String(i)), 'id'), /invalid_batch_size/);
 assert.throws(() => api.archiveRequest([], 'id'), /invalid_batch_size/);
});

test('errors preserve stable codes but never render upstream HTML; PDF/source/chat links are bounded', async () => {
 const denied = api.libraryClient(async () => new Response('{"error":"not_authorized"}', { status: 403 }));
 await assert.rejects(denied.detail('x'), (e) => e.status === 403 && /권한/.test(api.errorMessage(e)));
 const broken = api.libraryClient(async () => new Response('<html>private path</html>', { status: 500 }));
 await assert.rejects(broken.detail('x'), (e) => e.code === 'library_request_failed' && !e.message.includes('private'));
 assert.equal(api.pdfUrl('1706.03762v2'), '/api/library/pdf/arxiv/1706.03762v2');
 for (const id of [null, '../x', 'https://evil.test', 'hep-th/1234567', '1706.03762v0']) assert.equal(api.pdfUrl(id), null);
 assert.equal(api.safeSourceUrl('javascript:alert(1)'), null);
 assert.equal(api.safeSourceUrl('https://user:pass@example.org'), null);
 assert.equal(api.activityUrl({ chatId: 'chat/a', messageId: 'message' }), '/c/chat%2Fa');
});

test('synthetic fixture implements search, saved subset, stable pagination, missing detail and partial batch idempotency', async () => {
 const client = fixtures.fixtureLibraryClient();
 assert.equal((await client.list()).papers.length, 3);
 assert.equal((await client.list({ state: 'saved' })).papers.length, 1);
 for (const q of ['Vaswani', '1706.03762', 'attention']) assert.equal((await client.list({ q })).papers[0].paperId, 'fixture-attention');
 const first = await client.list({ limit: 1 });
 assert.equal(first.nextCursor, 'after:fixture-attention');
 assert.equal((await client.list({ limit: 1, cursor: first.nextCursor })).papers[0].paperId, 'fixture-saved');
 await assert.rejects(client.list({ cursor: 'bad' }), (e) => e.status === 400);
 await assert.rejects(client.detail('missing'), (e) => e.status === 404);
 assert.equal((await client.detail('fixture-attention')).notes.length, 1);
 const request = { requestId: 'idempotent', paperIds: ['fixture-attention', 'fixture-saved', 'missing', 'fixture-failure'] };
 const result = await client.archive(request);
 assert.deepEqual(result.results.map((r) => r.status), ['saved', 'already_saved', 'failed', 'failed']);
 assert.deepEqual(await client.archive(request), result);
 // Canonical selection ignores order for conflict detection while replay returns original order.
 assert.deepEqual(await client.archive({ ...request, paperIds: [...request.paperIds].reverse() }), result);
 await assert.rejects(client.archive({ ...request, paperIds: ['fixture-saved'] }), (e) => e.status === 409);
 assert.equal((await client.list({ state: 'saved' })).papers.length, 2);
});

function ui(props = {}) {
 const dom = new JSDOM('<main></main>', { url: 'http://localhost/library', runScripts: 'dangerously', pretendToBeVisual: true });
 dom.window.structuredClone = structuredClone;
 dom.window.eval(bundle);
 const runtime = dom.window.LibraryTest;
 const component = runtime.mount(runtime.Browser, { target: dom.window.document.querySelector('main'), props: { client: runtime.fixtureLibraryClient(), fixture: true, ...(typeof props === 'function' ? props(runtime) : props) } });
 const document = dom.window.document;
 const settle = async () => { await new Promise((r) => setTimeout(r, 0)); runtime.flushSync(); };
 const button = (label) => [...document.querySelectorAll('button')].find((item) => item.textContent.trim() === label);
 return { document, button, settle, close: async () => { await runtime.unmount(component); dom.window.close(); } };
}

test('browser renders local fixture notice, removable batch confirmation, partial results and saved listing', async () => {
 const view = ui();
 try {
  await view.settle();
  assert.match(view.document.body.textContent, /예시 데이터/);
  assert.match(view.document.body.textContent, /제목·저자·식별자로 검색/);
  assert.equal(view.document.querySelectorAll('.papers li').length, 3);
  for (const input of view.document.querySelectorAll('.papers input')) input.click();
  await view.settle();
  view.document.querySelector('[aria-label="A synthetic saved reference 선택 제외"]').click();
  await view.settle();
  view.button('선택한 2편 보관 검토').click(); await view.settle();
  assert.match(view.document.body.textContent, /선택한 2편을 로컬 보관함에 보관할까요/);
  view.button('보관 확정').click(); await view.settle();
  assert.match(view.document.querySelector('.batch').textContent, /보관 완료/);
  assert.match(view.document.querySelector('.batch').textContent, /실패 \(fixture_failure\)/);
  assert.match(view.document.querySelector('.batch h2').textContent, /1편/);
  view.button('보관함').click(); await view.settle();
  assert.equal(view.document.querySelectorAll('.papers li').length, 2);
 } finally { await view.close(); }
});

test('browser shows activity, read-only escaped notes, PDF callback and unsupported PDF', async () => {
 let opened;
 const view = ui((runtime) => {
  const client = runtime.fixtureLibraryClient();
  return { onopenpdf: (paper) => { opened = paper; }, client: { ...client, detail: async (id) => { const detail = await client.detail(id); if (detail.notes.length) detail.notes[0].text = '예시 메모입니다 <script>unsafe()</script>'; return detail; } } };
 });
 try {
  await view.settle(); view.button('Attention Is All You Need').click(); await view.settle();
  assert.match(view.document.querySelector('.detail').textContent, /예시 메모입니다/);
  assert.match(view.document.querySelector('.detail').textContent, /읽기 전용/);
  assert.match(view.document.querySelector('.note').textContent, /<script>unsafe\(\)<\/script>/);
  assert.equal(view.document.querySelector('.note script'), null);
  view.button('PDF 열기').click(); assert.equal(opened.paperId, 'fixture-attention');
  view.button('A synthetic saved reference').click(); await view.settle();
  assert.match(view.document.querySelector('.detail').textContent, /PDF 미지원/);
  const input = view.document.querySelector('#library-query');
  input.value = 'no such paper'; input.dispatchEvent(new view.document.defaultView.Event('input', { bubbles: true }));
  view.document.querySelector('form').dispatchEvent(new view.document.defaultView.Event('submit', { bubbles: true, cancelable: true }));
  await view.settle(); assert.match(view.document.querySelector('.empty').textContent, /검색 결과가 없어요/);
 } finally { await view.close(); }
});

test('uncertain archive response freezes selection and reuses original request on retry', async () => {
 const base = fixtures.fixtureLibraryClient(); const requests = [];
 const view = ui({ fixture: false, client: { ...base, archive: async (request) => { requests.push(structuredClone(request)); if (requests.length === 1) throw new TypeError('offline'); return base.archive(request); } } });
 try {
  await view.settle(); assert.match(view.document.body.textContent, /이 기기의 로컬 서재/);
  view.document.querySelector('.papers input').click(); await view.settle();
  view.button('선택한 1편 보관 검토').click(); await view.settle();
  view.button('보관 확정').click(); await view.settle();
  assert.match(view.document.querySelector('.batch').textContent, /결과가 불확실/);
  assert.ok(view.document.querySelector('.papers input').disabled);
  view.button('동일 요청으로 다시 확인').click(); await view.settle();
  assert.deepEqual(requests[0], requests[1]);
  assert.match(view.document.querySelector('.batch').textContent, /보관 완료/);
 } finally { await view.close(); }
});

test('missing paper detail and connection error are explicit without fixture fallback', async () => {
 const view = ui((runtime) => ({ fixture: false, initialPaperId: 'missing', client: { ...runtime.fixtureLibraryClient(), list: async () => { throw new TypeError('offline'); } } }));
 try {
  await view.settle();
  assert.match(view.document.body.textContent, /서재에 연결할 수 없어요/);
  assert.match(view.document.querySelector('.detail').textContent, /문헌을 찾을 수 없거나/);
  assert.equal(view.document.querySelectorAll('.papers li').length, 0);
  assert.doesNotMatch(view.document.body.textContent, /예시 데이터/);
 } finally { await view.close(); }
});

test('stale list/detail responses cannot replace newer user choices', async () => {
 let resolveList, resolveDetail;
 let listCalls = 0;
 const base = fixtures.fixtureLibraryClient();
 const view = ui({ client: {
  ...base,
  list: (options) => ++listCalls === 1 ? new Promise((resolve) => { resolveList = resolve; }) : base.list(options),
  detail: (id) => id === 'fixture-attention' ? new Promise((resolve) => { resolveDetail = resolve; }) : base.detail(id)
 } });
 try {
  await view.settle();
  view.button('보관함').click(); await view.settle();
  resolveList(await base.list()); await view.settle();
  assert.equal(view.document.querySelectorAll('.papers li').length, 1);
  assert.match(view.document.querySelector('.papers').textContent, /synthetic saved/);
  view.button('최근 발견 · 전체').click(); await view.settle();
  view.button('Attention Is All You Need').click(); await view.settle();
  view.button('A synthetic saved reference').click(); await view.settle();
  resolveDetail(await base.detail('fixture-attention')); await view.settle();
  assert.match(view.document.querySelector('.detail').textContent, /A synthetic saved reference/);
  assert.doesNotMatch(view.document.querySelector('.detail').textContent, /Attention Is All/);
 } finally { await view.close(); }
});

test('reference question appends to the current chat draft once and never sends', async () => {
 const mod = await vite.ssrLoadModule('/src/lib/library/reference-chat-draft.ts');
 const chats = await vite.ssrLoadModule('/src/lib/chats.ts');
 const draft = {kind:'reference_search_draft', query:'', requiresExplicitSend:true, citation:{title:'Probabilistic robotics', authors:['Sebastian Thrun'], year:'2002', doi:'10.1145/504729.504754'}};
 chats.setChatDraft('chat-ref', '기존 메모');
 assert.equal(mod.continueReferenceInChat('chat-ref', draft), 'prepared');
 assert.equal(mod.continueReferenceInChat('chat-ref', draft), 'prepared');
 const text = chats.getChatDraft('chat-ref');
 assert.ok(text.startsWith('기존 메모\n\n참고문헌 「Probabilistic robotics」(Sebastian Thrun · 2002 · DOI 10.1145/504729.504754)'));
 assert.equal(text.split('참고문헌 「').length, 2);
});
