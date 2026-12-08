<script lang="ts">
 import { tick, untrack } from 'svelte';
 import ReferenceLookup from '../references/ReferenceLookup.svelte';
 import ReferencePeek from '../references/ReferencePeek.svelte';
 import { locateQuote, normalizePdfQuote, type QuoteMatch } from './pdf-evidence';
 import type { PaperEvidence } from '$lib/library/chat-paper-context';
 import { loadNotes, memoSharing, saveMemo, type Memo, type NoteView } from './reader-notes';
 import SheetAnnotations from './SheetAnnotations.svelte';
 import { COLOR_VALUES, HIGHLIGHT_COLORS, PEN_COLORS, hitAnnotation, highlightRects, kindOf, transition, type Tool } from './annotations';
 import { bibliographyLabel, citationLabels, isCitationDestination, isInternalDestination, referenceAt, referenceDoi } from './pdf-references';
 import type { PDFDocumentProxy, PDFDocumentLoadingTask, RenderTask, TextLayer } from 'pdfjs-dist';
 import { readerJump } from '$lib/library/chat-reader';
 import AddToProject from '$lib/components/projects/AddToProject.svelte';
 import { evidenceFromAnchor, projectsApi, projectsRevision } from '$lib/projects';
 import { boundedPosition, pdfPath, positionKey, selectionRects, validArxivId, type PaperSelectionAnchor, type ReaderLocation } from './reader-state';

 let { arxivId, title, uploadedPaperId, bare = false, focus = null, onclose, onselect, selectionMode = 'manual', selectionLabel = '참고문헌 행으로 검토', initialLocation, onposition, onopenreference, onopenarxiv, oncontinuechat, resizing = false, enabled = true, evidence, onclearEvidence, onEvidenceReturn, onEvidenceVersionMismatch }: {
  arxivId: string; title: string; onclose?: () => void;
  /** A PDF the owner uploaded for a library paper: loaded by paperId; notes go to a local-only store. `arxivId` is then the document key `upload:<paperId>`. */
  uploadedPaperId?: string;
  /** "Show me this place" (a saved project evidence): go to the page and mark the quote if it is found. Not version-bound: only exact text is ever marked. */
  focus?: { page: number; quote?: string } | null;
  /** The host already shows a tab for this paper: drop the title bar and keep its id/link in the control row. */
  bare?: boolean;
  initialLocation?: ReaderLocation | null;
  onposition?: (location: ReaderLocation) => void;
  /** Explicit user action only; parent prepares a draft, never auto-sends. */
  onselect?: (anchor: PaperSelectionAnchor) => void;
  selectionLabel?: string;
  selectionMode?: 'manual' | 'draft';
  onopenreference?: (paperId: string) => void;
  onopenarxiv?: (paper: {arxivId: string; title: string}) => void;
  oncontinuechat?: (draft: import('../references/reference-draft.js').ReferenceSearchDraft) => void;
  resizing?: boolean;
  enabled?: boolean;
  onEvidenceVersionMismatch?: (arxivId:string,sha256:string) => void;
  evidence?: (PaperEvidence & { kind?: 'evidence' | 'selection' | 'body' | 'page'; number?: number; sha256?:string }) | null;
  onclearEvidence?: () => void;
  onEvidenceReturn?: () => void;
 } = $props();
 // Tabs replace their position records on scroll; only a different ID may reload the PDF.
 const documentId = $derived(arxivId);
 const uploaded = $derived(!!uploadedPaperId);
 let pdf = $state.raw<PDFDocumentProxy | null>(null);
 let page = $state(1), zoom = $state(1), retry = $state(0);
 let layout = $state<'one' | 'two'>('one'), fit = $state(true);
 let paneWidth = $state(0), settledWidth = $state(0), showPageHint = $state(false);
 $effect(() => { if (!resizing && paneWidth > 0) settledWidth = paneWidth; });
 let hintTimer: ReturnType<typeof setTimeout> | undefined;
 const twoAvailable = $derived(settledWidth >= 760);
 const two = $derived(layout === 'two' && twoAvailable);
 const actualZoom = $derived(fit && settledWidth ? Math.max(0.1, Math.min(900, (settledWidth - (two ? 46 : 32)) / (two ? 2 : 1)) / size(1).width) : zoom);
 let loading = $state(true), failure = $state('');
 let download = $state({ received: 0, total: 0 });
 let prepared = $state(false);
 const mib = (bytes: number) => `${(bytes / 1048576).toFixed(1)} MiB`;
 let selection = $state.raw<PaperSelectionAnchor | null>(null);
 let citation = $state.raw<{ target?: number; offset?: number; anchor?: PaperSelectionAnchor; doi?: string; pending: boolean } | null>(null);
 let reviewCitation = $state(false);
 let readerRoot: HTMLElement;
 let dockOpen = $state(false), paletteOpen = $state(false), modeTip = $state(''), scrolling = $state(false);
 let tipTimer: ReturnType<typeof setTimeout> | undefined, scrollTimer: ReturnType<typeof setTimeout> | undefined;
 const DOCK_TOOLS: [Tool, string, string, string][] = [
  ['select','선택','V','M5 3l14 8-6 2-2 6z'], ['highlight','형광펜','H','M9 11l-5 5v3h3l5-5M9 11l6-6 4 4-6 6M9 11l4 4'],
  ['pen','펜','P','M16.5 3.5a2.1 2.1 0 013 3L7 19l-4 1 1-4z'], ['erase','지우개','E','M20 20H9L4 15a2 2 0 010-2.8L13.2 3a2 2 0 012.8 0L21 8a2 2 0 010 2.8L12 20M7 11l6 6'],
  ['note','메모','N','M4 4h16v11l-5 5H4zM15 20v-5h5']
 ];
 function showTip(next: Tool) {
  clearTimeout(tipTimer);
  modeTip = next === 'select' ? '' : `${toolHints[next]} · Esc로 끝내기`;
  tipTimer = setTimeout(() => (modeTip = ''), 1800);
 }
 function setTool(next: Tool) { dockOpen = true; paletteOpen = false; highlightMenu = null; tool = next; showTip(next); }
 function closeDock() { clearTimeout(tipTimer); modeTip = ''; paletteOpen = false; tool = 'select'; dockOpen = false; }
 function dimDock() { scrolling = true; clearTimeout(scrollTimer); scrollTimer = setTimeout(() => (scrolling = false), 350); }
 let tool = $state<Tool>('select'), notesOpen = $state(false), noteBusy = $state(false), noteError = $state('');
 const noteMode = $derived(tool === 'note');
 let highlightColor = $state<string>('yellow'), penColor = $state<string>('black'), penWidth = $state(2);
 /** One stack for every annotation change; cleared when another document opens. */
 let history = $state.raw<{before: Memo | null; after: Memo | null}[]>([]), future = $state.raw<{before: Memo | null; after: Memo | null}[]>([]);
 let toast = $state(''), toastTimer: ReturnType<typeof setTimeout> | undefined;
 let highlightMenu = $state.raw<{view: NoteView; left: number; top: number} | null>(null);
 let writeQueue: Promise<unknown> = Promise.resolve();
 const toolHints: Record<Tool, string> = { select: '', highlight: '형광펜 · 드래그하면 바로 칠해져요', pen: '펜 · 쪽 위에 그려요 · 휠로 스크롤', erase: '지우개 · 획이나 형광펜을 눌러 지워요', note: '메모 · 쪽을 누르면 포스트잇을 붙여요' };
 let notes = $state.raw<NoteView[]>([]), editingNote = $state<NoteView | null>(null), noteText = $state('');
 let sharingNotes = $state<boolean | null>(null), confirmSharing = $state(false);
 let refreshNotes: () => Promise<void> = async () => {};
 const versionNotes = $derived(notes.filter(({memo}) => memo.fingerprint === pdf?.fingerprints[0]).sort((a,b) => a.memo.page-b.memo.page));
 $effect(() => {
  const id = documentId, abort = new AbortController();
  notes = []; editingNote = null; tool = 'select'; dockOpen = false; paletteOpen = false; modeTip = ''; history = []; future = []; lastSaved = new Map(); highlightMenu = null; noteError = ''; sharingNotes = null; confirmSharing = false; notesOpen = false;
  let request = 0;
  refreshNotes = async () => {
   const sequence = ++request;
   try { const result = await loadNotes(id,abort.signal); if (!abort.signal.aborted && sequence === request) notes = result; }
   catch { if (!abort.signal.aborted && sequence === request && !notes.length) noteError = '메모를 불러오지 못했어요.'; }
  };
  void refreshNotes();
  const timer = setInterval(() => { if (enabled && window.document.visibilityState === 'visible') void refreshNotes(); }, 12000);
  return () => { abort.abort(); clearInterval(timer); };
 });
 // Deleted records are not listed, but undo needs their latest revision to revive them.
 let lastSaved = new Map<string, Memo>();
 const serverMemo = (id: string) => notes.find(view => view.editable && view.memo.id === id)?.memo ?? lastSaved.get(id) ?? null;
 function showToast(text: string) { toast = text; clearTimeout(toastTimer); toastTimer = setTimeout(() => toast = '', 4000); }
 /** Serialized so rapid strokes/undo never race on the same record's revision. */
 function persist(before: Memo | null, after: Memo | null, record = true) {
  const run = writeQueue.then(async () => {
   const id = (after ?? before)?.id;
   const saved = id ? transition(serverMemo(id), after) : null;
   if (!saved) return;
   try {
    lastSaved.set(saved.id, await saveMemo(saved));
    if (record) { history = [...history.slice(-99), {before, after}]; future = []; }
    await refreshNotes();
   } catch (error) {
    noteError = (error as Error).message === 'conflict' ? '다른 창에서 필기가 바뀌었어요. 다시 시도해 주세요.' : '필기를 저장하지 못했어요.';
    await refreshNotes();
    throw error;
   }
  });
  writeQueue = run.catch(() => {});
  return run;
 }
 async function undo() {
  const op = history.at(-1);
  if (!op) return;
  history = history.slice(0, -1);
  try { await persist(op.after, op.before, false); future = [...future, op]; } catch { history = [...history, op]; }
 }
 async function redo() {
  const op = future.at(-1);
  if (!op) return;
  future = future.slice(0, -1);
  try { await persist(op.before, op.after, false); history = [...history, op]; } catch { future = [...future, op]; }
 }
 function newAnnotation(page: number, fields: Partial<Memo>): Memo | null {
  const fingerprint = pdf?.fingerprints[0];
  if (!fingerprint) return null;
  return { id: crypto.randomUUID(), arxivId, fingerprint, page, x: 0, y: 0, text: '', deleted: false, revision: 0, ...fields };
 }
 function commitInk(page: number, points: [number, number, number][]) {
  const memo = newAnnotation(page, { kind: 'ink', color: penColor, width: penWidth, points, x: points[0][0], y: points[0][1] });
  if (memo) void persist(null, memo).catch(() => {});
 }
 let erasedInGesture = new Set<string>();
 function eraseAt(page: number, x: number, y: number) {
  const hit = hitAnnotation(versionNotes.filter(view => view.editable), page, x, y);
  if (!hit || erasedInGesture.has(hit.memo.id)) return;
  erasedInGesture.add(hit.memo.id);
  setTimeout(() => erasedInGesture.delete(hit.memo.id), 1500);
  void persist(hit.memo, null).then(() => showToast(kindOf(hit.memo) === 'ink' ? '필기를 지웠어요' : '형광펜을 지웠어요')).catch(() => {});
 }
 function highlightSelection() {
  const anchor = selectedAnchor();
  if (!anchor) return false;
  const rects = highlightRects(anchor.rects);
  const memo = rects.length ? newAnnotation(anchor.page, { kind: 'highlight', color: highlightColor, rects, text: anchor.text.slice(0, 4000), x: rects[0][0], y: rects[0][1] }) : null;
  window.getSelection()?.removeAllRanges();
  if (memo) void persist(null, memo).catch(() => {});
  return true;
 }
 function sheetClick(event: MouseEvent, page: number) {
  if (tool !== 'select' && tool !== 'highlight') return;
  if (!window.getSelection()?.isCollapsed || !(event.target instanceof Element) || event.target.closest('button,a')) return;
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  const x = (event.clientX - box.left) / box.width * 10000, y = (event.clientY - box.top) / box.height * 10000;
  const hit = hitAnnotation(versionNotes.filter(view => kindOf(view.memo) === 'highlight'), page, x, y, 0);
  if (!hit) { highlightMenu = null; return; }
  const root = readerRoot.getBoundingClientRect();
  highlightMenu = { view: hit, left: Math.max(8, Math.min(root.width - 260, event.clientX - root.left - 20)), top: Math.max(98, event.clientY - root.top + 14) };
 }
 function recolor(view: NoteView, color: string) {
  highlightMenu = null;
  if (view.editable && view.memo.color !== color) void persist(view.memo, { ...view.memo, color }).catch(() => {});
 }
 function askAboutHighlight(view: NoteView) {
  highlightMenu = null;
  const m = view.memo;
  onselect?.({ arxivId, pdfFingerprint: m.fingerprint, page: m.page, text: m.text, coordinateSpace: 'viewport-normalized', rects: (m.rects ?? []).map(([x, y, width, height]) => ({ x: x / 10000, y: y / 10000, width: width / 10000, height: height / 10000 })) });
 }
 function memoOnHighlight(view: NoteView) {
  highlightMenu = null;
  const memo = newAnnotation(view.memo.page, { x: view.memo.x, y: Math.max(0, view.memo.y - 150) });
  if (memo) editMemo({ editable: true, memo });
 }
 function shortcut(event: KeyboardEvent) {
  if (!enabled || !pdf) return;
  const target = event.target as HTMLElement | null;
  if (target?.closest('input,textarea,select,[contenteditable="true"]')) return;
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'z') {
   if (!readerRoot.contains(target) && target !== window.document.body) return;
   event.preventDefault();
   void (event.shiftKey ? redo() : undo());
   return;
  }
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  if (event.key === 'Escape' && !citation) {
   if (paletteOpen) { paletteOpen = false; return; }
   if (tool !== 'select') { tool = 'select'; return; }
   if (dockOpen) { closeDock(); return; }
  }
  const next = ({ v: 'select', h: 'highlight', p: 'pen', e: 'erase', n: 'note' } as Record<string, Tool>)[event.key.toLowerCase()];
  if (next && readerRoot.contains(target) && (next !== 'select' || dockOpen)) { setTool(next); event.preventDefault(); }
 }
 let appliedJump = 0;
 // "12쪽" in an answer asks this reader to show a page; it is applied once, when the PDF is ready.
 $effect(() => {
  const jump = $readerJump;
  if (!jump || !pdf || jump.arxivId !== documentId || jump.nonce === appliedJump || Date.now() - jump.nonce > 15000) return;
  appliedJump = jump.nonce;
  const target = Math.min(jump.page, pdf.numPages);
  untrack(() => changePage(target));
 });
 function editMemo(view: NoteView) { editingNote = view; noteText = view.memo.text; noteError = ''; }
 function placeMemo(event: MouseEvent, number: number) {
  const fingerprint = pdf?.fingerprints[0];
  if (!fingerprint || noteBusy) return;
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  const coord = (v:number) => Math.max(0,Math.min(10000,Math.round(v*10000)));
  editMemo({editable:true,memo:{id:crypto.randomUUID(),arxivId,fingerprint,page:number,x:coord(event.detail ? (event.clientX-box.left)/box.width : .5),y:coord(event.detail ? (event.clientY-box.top)/box.height : .5),text:'',revision:0,deleted:false}});
 }
 async function writeMemo(deleted = false) {
  const current = editingNote, text = noteText.trim();
  if (!current?.editable || noteBusy || (!deleted && !text)) return;
  noteBusy = true; noteError = '';
  const before = current.memo.revision ? current.memo : null;
  try {
   await persist(before, deleted ? null : {...current.memo, text});
   if (editingNote?.memo.id === current.memo.id) editingNote = null;
  } catch { /* persist reports the error. */ } finally { noteBusy = false; }
 }
 async function toggleNotes() {
  notesOpen = !notesOpen;
  if (!notesOpen) return;
  if (uploaded) { sharingNotes = null; return; }
  try { sharingNotes = await memoSharing(); } catch { sharingNotes = null; }
 }
 async function changeNoteSharing(enabled: boolean) {
  try { sharingNotes = await memoSharing(enabled); confirmSharing = false; }
  catch { noteError = '공유 설정을 저장하지 못했어요.'; }
 }
 let citationPosition = $state({left:12, top:98});
 let citationTrigger: HTMLElement | null = null;
 let citationRevision = 0;
 type Metadata = { title: string; authors: string[]; submittedDate: string | null; doi: string | null; revisions: {version: string; date: string}[] };
 let info = $state.raw<Metadata | null>(null), infoOpen = $state(false), infoBusy = $state(false), infoError = $state(false);
 let infoRevision = 0;
 const displayTitle = $derived(info?.title || title);
 function openInfo() {
  if (infoOpen) { infoOpen = false; return; }
  closeCitation(); infoOpen = true;
  void loadInfo(arxivId);
  void loadPublication(arxivId);
 }
 type Venue = { venue: string; year: number | null; doi: string; kind: string };
 type Publication = { journalRef: string | null; arxivDoi: { doi: string; record: { venue: string | null; year: number | null } } | null; search: { status: 'matched' | 'multiple' | 'none' | 'unavailable'; candidates: Venue[] }; scholarUrl: string };
 let publication = $state.raw<Publication | null>(null), publicationBusy = $state(false), publicationFailed = $state(false);
 async function loadPublication(id: string) {
  if (publication || publicationBusy) return;
  publicationBusy = true; publicationFailed = false;
  try {
   const response = await fetch(`/api/library/arxiv/${encodeURIComponent(id)}/publication`, {signal:AbortSignal.timeout(12000)});
   if (!response.ok) throw new Error('publication');
   const data = await response.json() as Publication;
   if (id === documentId) publication = data;
  } catch { if (id === documentId) publicationFailed = true; }
  finally { if (id === documentId) publicationBusy = false; }
 }
 const kindLabel = (kind: string) => kind === 'journal-article' ? '저널' : kind === 'proceedings-article' ? '학술대회' : '도서';
 async function loadInfo(id: string) {
  if (info || infoBusy) return;
  const revision = ++infoRevision;
  infoBusy = true; infoError = false;
  try {
   const response = await fetch(`/api/library/arxiv/${encodeURIComponent(id)}/metadata`, {signal:AbortSignal.timeout(8000)});
   if (!response.ok) throw new Error('Metadata unavailable');
   const data = await response.json() as Metadata;
   if (revision === infoRevision) info = data;
  } catch { if (revision === infoRevision) infoError = true; }
  finally { if (revision === infoRevision) infoBusy = false; }
 }
 function closeCitation() { citationRevision++; citation = null; reviewCitation = false; citationTrigger = null; }
 function dismissOutside(event: PointerEvent) {
  if (citation && event.target instanceof Element && !event.target.closest('.citation-peek,.pdf-citation')) closeCitation();
 }
 let scrollContainer: HTMLDivElement;
 let stack = $state<HTMLDivElement>();
 let pageSizes = $state.raw<Record<number, { width: number; height: number }>>({});
 let scrollFrame = 0;
 let saveTimer: ReturnType<typeof setTimeout> | undefined;
 const pageNumbers = $derived(Array.from({length: pdf?.numPages ?? 0}, (_, index) => index + 1));
 const nearPage = (number: number, current: number) => Math.abs(number - current) <= 2;
 function size(number: number) { return pageSizes[number] ?? pageSizes[1] ?? { width: 612, height: 792 }; }
 const pages = $derived(pdf?.numPages ?? 0);
 const sourceUrl = $derived(validArxivId(arxivId) ? `https://arxiv.org/abs/${arxivId}` : null);

 $effect(() => {
  const id = documentId;
  void retry;
  let cancelled = false;
  const request = new AbortController();
  let task: PDFDocumentLoadingTask | undefined;
  pdf = null; loading = true; failure = ''; selection = null; pageSizes = {}; closeCitation(); infoRevision++; info = null; infoOpen = false; infoError = false; infoBusy = false; publication = null; publicationBusy = false; publicationFailed = false;
  download = { received: 0, total: 0 }; prepared = false;
  if (validArxivId(id)) void untrack(() => loadInfo(id));
  async function load() {
   try {
    const path = uploadedPaperId ? `/api/library/papers/${encodeURIComponent(uploadedPaperId)}/pdf` : pdfPath(id);
    // PDF.js may hide HTTP details after worker transport. Read one byte first
    // so an API size limit or unavailable file can be reported accurately.
    const response = await fetch(path, { headers: { Range: 'bytes=0-0' }, signal: request.signal });
    await response.body?.cancel();
    if (!response.ok) throw { status: response.status };
    if (cancelled) return;
    const declared = Number(response.headers.get('Content-Range')?.split('/').at(-1));
    const expected = Number.isSafeInteger(declared) && declared > 0 ? declared : 0;
    download = { received: 0, total: expected };
    prepared = true;
    // Dynamic import keeps browser-only PDF.js APIs out of SSR. No CDN scripts.
    const [pdfjs, worker] = await Promise.all([import('pdfjs-dist'), import('pdfjs-dist/build/pdf.worker.min.mjs?url')]);
    if (cancelled) return;
    // The first deployment served this asset with the wrong MIME type. Use a
    // fresh URL so cached octet-stream responses cannot break the reader.
    const workerUrl = new URL(worker.default, window.location.origin);
    workerUrl.searchParams.set('serve', 'module');
    pdfjs.GlobalWorkerOptions.workerSrc = workerUrl.href;
    task = pdfjs.getDocument({ url: path, withCredentials: true,
     // No XFA, annotation/action layer, attachment handlers, or scripting manager.
     enableXfa: false, useWasm: false, useSystemFonts: true,
     maxImageSize: 16_777_216, disableAutoFetch: true, disableStream: true,
    });
    task.onProgress = ({ loaded, total }: { loaded: number; total: number }) => {
     if (cancelled || !Number.isFinite(loaded)) return;
     const size = expected || (Number.isFinite(total) && total > 0 ? total : 0);
     const received = Math.max(download.received, loaded);
     download = { received: size ? Math.min(size, received) : received, total: size };
    };
    const document = await task.promise;
    if (cancelled) { await task.destroy(); return; }
    let stored: unknown;
    const fingerprint = document.fingerprints[0];
    try { if (fingerprint) stored = JSON.parse(localStorage.getItem(positionKey(id, fingerprint)) ?? 'null'); } catch { /* Storage may be disabled. */ }
    const initial = untrack(() => initialLocation);
    const compatible = initial?.arxivId === id && initial.pdfFingerprint === fingerprint;
    const position = boundedPosition(compatible ? initial : stored, document.numPages);
    const local = compatible ? initial : stored as Partial<ReaderLocation> | null;
    layout = local?.layout === 'two' ? 'two' : 'one';
    fit = local?.fit !== false;
    const restoreScroll = typeof local?.scrollTop === 'number' && Number.isFinite(local.scrollTop) ? Math.max(0, local.scrollTop) : 0;
    const firstPage = await document.getPage(1);
    if (cancelled) return;
    const base = firstPage.getViewport({scale: 1});
    pageSizes = { 1: { width: base.width, height: base.height } };
    page = position.page; zoom = position.zoom; pdf = document; loading = false;
    await tick();
    if (!cancelled) {
     const ratio = local?.scrollRatio;
     jump(position.page, typeof ratio === 'number' && ratio >= 0 && ratio <= 1 ? ratio * (sheet(position.page)?.offsetHeight ?? 0) : restoreScroll);
    }
   } catch (error) {
    if (!cancelled) {
     const status = (error as { status?: number })?.status;
     failure = uploadedPaperId ? (status === 404 ? '올린 PDF를 찾을 수 없어요. 서재에서 다시 올려 주세요.' : 'PDF를 가져오지 못했어요. 연결을 확인한 뒤 다시 시도하세요.') : !validArxivId(id) ? '잘못된 arXiv 식별자예요.' : status === 404 ? '공개 PDF 없음 · 유료·접근 제한 논문은 우회해서 받지 않아요.' : status === 413 ? 'PDF가 용량 제한(64 MiB)을 초과했어요.' : 'PDF를 가져오지 못했어요. 연결이나 arXiv 응답을 확인한 뒤 다시 시도하세요.';
    }
   } finally { if (!cancelled) loading = false; }
  }
  void load();
  return () => { cancelled = true; request.abort(); cancelAnimationFrame(scrollFrame); scrollFrame = 0; clearTimeout(saveTimer); clearTimeout(hintTimer); showPageHint = false; void task?.destroy(); };
 });

 function renderSheet(node: HTMLDivElement, { document, number, scale }: { document: PDFDocumentProxy; number: number; scale: number }) {
  const canvas = node.querySelector('canvas')!;
  const container = node.querySelector<HTMLDivElement>('.textLayer')!;
  let cancelled = false;
  let render: RenderTask | undefined;
  let text: TextLayer | undefined;
  async function draw() {
   try {
    const pdfPage = await document.getPage(number);
    if (cancelled) return;
    const base = pdfPage.getViewport({ scale: 1 });
    const known = pageSizes[number];
    if (known?.width !== base.width || known.height !== base.height) {
     pageSizes = { ...pageSizes, [number]: { width: base.width, height: base.height } };
    }
    const viewport = pdfPage.getViewport({ scale });
    const ratio = Math.min(window.devicePixelRatio || 1, 2, Math.sqrt(4_194_304 / (viewport.width * viewport.height)));
    canvas.width = Math.max(1, Math.floor(viewport.width * ratio));
    canvas.height = Math.max(1, Math.floor(viewport.height * ratio));
    node.style.setProperty('--total-scale-factor', String(viewport.scale * viewport.userUnit));
    render = pdfPage.render({ canvas, viewport, transform: ratio === 1 ? undefined : [ratio, 0, 0, ratio, 0, 0] });
    await render.promise;
    if (cancelled) return;
    const { TextLayer } = await import('pdfjs-dist');
    if (cancelled) return;
    text = new TextLayer({ textContentSource: pdfPage.streamTextContent(), container, viewport });
    await text.render();
    if (cancelled) return;
    container.dataset.ready = 'true';
    highlightIfReady(number);
    focusIfReady(number);
    computeProjectMarks(number);
    const annotations = await pdfPage.getAnnotations({intent: 'display'});
    if (cancelled) return;
    const overlay = node.querySelector('.citation-links');
    for (const data of annotations.slice(0, 500)) {
     if (data.subtype !== 'Link' || !isInternalDestination(data.dest) || !Array.isArray(data.rect) || data.rect.length !== 4 || !data.rect.every(Number.isFinite)) continue;
     const [a,b,c,d,e,f] = viewport.transform;
     const [x,y,X,Y] = data.rect as number[];
     const [x1,y1,x2,y2] = [a*x+c*y+e, b*x+d*y+f, a*X+c*Y+e, b*X+d*Y+f];
     const left = Math.min(x1,x2), upper = Math.min(y1,y2), width = Math.abs(x2-x1), height = Math.abs(y2-y1);
     if (left < 0 || upper < 0 || width < 1 || height < 1 || left + width > viewport.width + 1 || upper+height > viewport.height+1 || width > 180 * scale || height > 36 * scale) continue;
     const button = window.document.createElement('button');
     const citationLink = isCitationDestination(data.dest);
     button.type = 'button'; button.className = 'pdf-citation'; button.setAttribute('aria-label', citationLink ? '참고 문헌 보기' : 'PDF 내부 참조로 이동');
     Object.assign(button.style, {left:`${left}px`,top:`${upper}px`,width:`${width}px`,height:`${height}px`});
     const key = data.dest;
     button.addEventListener('click', () => {
      if (isCitationDestination(key)) void openCitation(document, key, button);
      else void openInternalLink(document, key);
     });
     overlay?.append(button);
    }
    // Some public PDFs color their bibliography labels but omit link annotations.
    // Only labels with exactly one row in this PDF's bibliography become buttons.
    if (overlay && !annotations.some(item => isInternalDestination(item.dest))) {
     const index = await referenceIndex(document);
     if (cancelled || !index.size) return;
     const bounds = overlay.getBoundingClientRect();
     let count = 0;
     for (const span of container.querySelectorAll('span[role="presentation"]')) {
      const child = span.firstChild;
      if (child?.nodeType !== Node.TEXT_NODE || !child.textContent) continue;
      for (const cite of citationLabels(child.textContent)) {
       if (count >= 150) break;
       if (!index.get(cite.label)) continue;
       const range = window.document.createRange();
       range.setStart(child,cite.start); range.setEnd(child,cite.end);
       const rect = range.getBoundingClientRect();
       if (!rect.width || !rect.height) continue;
       const button = window.document.createElement('button');
       button.type = 'button'; button.className = 'pdf-citation'; button.setAttribute('aria-label', `참고 문헌 [${cite.label}] 보기`);
       Object.assign(button.style,{left:`${rect.left-bounds.left}px`,top:`${rect.top-bounds.top}px`,width:`${rect.width}px`,height:`${rect.height}px`});
       button.onclick = () => void openLabelCitation(document,cite.label,button);
       overlay.append(button); count++;
      }
     }
    }
   } catch (error) {
    if (!cancelled && (error as { name?: string })?.name !== 'RenderingCancelledException') {
     node.querySelector<HTMLElement>('.sheet-error')?.removeAttribute('hidden');
    }
   }
  }
  void draw();
  return { destroy() { cancelled = true; render?.cancel(); text?.cancel(); } };
 }

 async function openInternalLink(document: PDFDocumentProxy, key: string | unknown[]) {
  closeCitation();
  const revision = citationRevision;
  try {
   const dest = typeof key === 'string' ? await document.getDestination(key) : key;
   if (!Array.isArray(dest) || !isInternalDestination(dest)) return;
   const ref = dest[0];
   const target = (typeof ref === 'number' ? ref : await document.getPageIndex(ref as Parameters<PDFDocumentProxy['getPageIndex']>[0])) + 1;
   if (target < 1 || target > document.numPages) return;
   const targetPage = await document.getPage(target);
   if (pdf !== document || revision !== citationRevision) return;
   const mode = (dest[1] as {name:string}).name;
   const x = mode === 'XYZ' || mode === 'FitR' || mode === 'FitV' || mode === 'FitBV' ? dest[2] : null;
   const y = mode === 'XYZ' ? dest[3] : mode === 'FitH' || mode === 'FitBH' ? dest[2] : mode === 'FitR' ? dest[5] : null;
   const viewport = targetPage.getViewport({scale:actualZoom});
   const [, offset] = viewport.convertToViewportPoint(typeof x === 'number' ? x : targetPage.view[0], typeof y === 'number' ? y : targetPage.view[3]);
   changePage(target);
   jump(target, Math.max(0, offset - 16));
  } catch { /* Broken internal destinations do not initiate any external action. */ }
 }

 type IndexedReference = {target:number; offset:number; text:string};
 const referenceIndexes = new WeakMap<PDFDocumentProxy,Promise<Map<string,IndexedReference|null>>>();
 async function indexReferences(document: PDFDocumentProxy) {
  const index = new Map<string,IndexedReference|null>();
  if (document.numPages > 64) return index;
  let inReferences = false;
  for (let number=1; number<=document.numPages; number++) {
   const pdfPage = await document.getPage(number);
   if (pdf !== document) return new Map<string,IndexedReference|null>();
   const items = (await pdfPage.getTextContent()).items.filter(item => 'str' in item).slice(0,12000);
   const middle = pdfPage.view[2] / 2;
   for (const [position,item] of items.entries()) {
    // Small caps headings are split into separate items ("R" + "EFERENCES").
    const line = items.slice(position, position + 4).filter(other => Math.abs(other.transform[5] - item.transform[5]) < 1.5).map(other => other.str).join('').replace(/\s+/g,'');
    if (/^(?:\d+\.?|[IVX]+\.?)?(?:references|bibliography)$/i.test(line)) { inReferences = true; continue; }
    if (/^\s*(?:appendix\b|[A-Z]\s+(?:Appendix|Supplementary)\b)/i.test(item.str)) inReferences = false;
    if (!inReferences) continue;
    const label = bibliographyLabel.exec(item.str)?.[1];
    const y = item.transform[5];
    if (!label || pdfPage.rotate !== 0) continue;
    // Two-column bibliographies share baselines; keep this label's column only.
    const left = item.transform[4] < middle;
    const column = items.filter(other => left ? other.transform[4] < middle - 4 : other.transform[4] >= middle - 12);
    const row = referenceAt(column,y-2);
    if (!row || bibliographyLabel.exec(row.text)?.[1] !== label || row.text.replace(bibliographyLabel,'').trim().length < 12) continue;
    index.set(label,index.has(label) ? null : {target:number,offset:Math.max(0,pdfPage.view[3]-y-14),text:row.text});
   }
  }
  return index;
 }
 function referenceIndex(document: PDFDocumentProxy) {
  let pending = referenceIndexes.get(document);
  if (!pending) { pending = indexReferences(document).catch(() => new Map()); referenceIndexes.set(document,pending); }
  return pending;
 }
 async function openLabelCitation(document: PDFDocumentProxy, label: string, trigger: HTMLElement) {
  const revision = beginCitation(trigger);
  try {
   const row = (await referenceIndex(document)).get(label);
   if (revision !== citationRevision || pdf !== document) return;
   citation = row ? {target:row.target,offset:row.offset,pending:false,anchor:{arxivId,pdfFingerprint:document.fingerprints[0],page:row.target,text:row.text,coordinateSpace:'viewport-normalized',rects:[]}} : {pending:false};
  } catch { if (revision === citationRevision) citation = {pending:false}; }
 }
 function beginCitation(trigger: HTMLElement) {
  citationTrigger = trigger;
  const bounds = readerRoot.getBoundingClientRect(), point = trigger.getBoundingClientRect();
  citationPosition = {left:Math.max(12, Math.min(bounds.width - 392, point.left - bounds.left)), top:Math.max(98, Math.min(bounds.height - 250, point.bottom - bounds.top + 8))};
  const revision = ++citationRevision;
  reviewCitation = false; infoOpen = false;
  citation = {pending:true};
  return revision;
 }
 async function openCitation(document: PDFDocumentProxy, key: string, trigger: HTMLElement) {
  const revision = beginCitation(trigger);
  try {
   const dest = await document.getDestination(key);
   if (!dest?.length) throw new Error('Missing citation destination');
   const target = (typeof dest[0] === 'number' ? dest[0] : await document.getPageIndex(dest[0])) + 1;
   if (!Number.isInteger(target) || target < 1 || target > document.numPages) throw new Error('Invalid citation page');
   const targetPage = await document.getPage(target);
   const y = dest[1]?.name === 'FitH' ? dest[2] : dest[1]?.name === 'XYZ' ? dest[3] : null;
   const row = typeof y === 'number' && targetPage.rotate === 0 ? referenceAt((await targetPage.getTextContent()).items.filter(item => 'str' in item), y) : null;
   const doi = row ? referenceDoi(await targetPage.getAnnotations({intent:'display'}), row) : undefined;
   const offset = typeof y === 'number' && Number.isFinite(y) ? Math.max(0, targetPage.view[3] - y) : 0;
   if (revision !== citationRevision) return;
   citation = { target, offset, doi, pending:false, anchor: row ? {arxivId, pdfFingerprint:document.fingerprints[0], page:target, text:row.text, coordinateSpace:'viewport-normalized', rects:[]} : undefined };
  } catch { if (revision === citationRevision) citation = {pending:false}; }
 }

 function sheet(number: number) { return stack?.children[number - 1] as HTMLElement | undefined; }
 function top(target: HTMLElement) { return target.offsetTop; }
 function jump(number: number, offset = 0) {
  const target = sheet(number);
  if (!target || !scrollContainer) return;
  scrollContainer.scrollTop = top(target) + Math.min(offset, Math.max(0, target.offsetHeight - 1));
  reportPosition();
 }
 function reportPosition() {
  const fingerprint = pdf?.fingerprints[0];
  const target = sheet(page);
  if (!fingerprint || !scrollContainer || !target) return;
  const scrollTop = Math.max(0, scrollContainer.scrollTop - top(target));
  const scrollRatio = Math.min(1, scrollTop / Math.max(1, target.offsetHeight));
  const value = { page, zoom, scrollTop, layout, fit, scrollRatio };
  untrack(() => onposition?.({ arxivId, pdfFingerprint: fingerprint, ...value }));
  const key = positionKey(arxivId, fingerprint);
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => { try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* Best effort. */ } }, 150);
 }
 function updateScroll() {
  if (!enabled) return;
  if (scrollFrame) return;
  scrollFrame = requestAnimationFrame(() => {
   scrollFrame = 0;
   if (!stack || !scrollContainer || !pages || !scrollContainer.clientHeight) return;
   const at = scrollContainer.scrollTop + scrollContainer.clientHeight * 0.4;
   let low = 1, high = pages;
   while (low < high) {
    const mid = Math.ceil((low + high) / 2);
    const target = sheet(mid);
    if (target && top(target) <= at) low = mid;
    else high = mid - 1;
   }
   const rowStart = two ? low - (low + 1) % 2 : low;
   page = two && page >= rowStart && page <= rowStart + 1 ? page : rowStart;
   reportPosition();
   showPageHint = true;
   clearTimeout(hintTimer);
   hintTimer = setTimeout(() => showPageHint = false, 1000);
  });
 }
 function changePage(next: number) {
  selection = null; page = boundedPosition({ page: next, zoom }, pages).page; jump(page);
 }
 async function configureView(next: {zoom?: number; fit?: boolean; layout?: 'one' | 'two'}) {
  const number = page, target = sheet(number);
  const ratio = target ? Math.min(1, Math.max(0, scrollContainer.scrollTop - top(target)) / Math.max(1, target.offsetHeight)) : 0;
  selection = null;
  if (next.zoom !== undefined) zoom = boundedPosition({page, zoom:next.zoom}, pages).zoom;
  if (next.fit !== undefined) fit = next.fit;
  if (next.layout) layout = next.layout;
  await tick();
  jump(number, ratio * (sheet(number)?.offsetHeight ?? 0));
 }
 function changeZoom(next: number) { return configureView({zoom:next, fit:false}); }
 // Ctrl+wheel (and trackpad pinch, which arrives as ctrlKey wheel) zooms the PDF instead of the browser page.
 // Svelte's `onwheel` is passive, so preventDefault needs a non-passive listener. Deltas are coalesced per frame.
 function ctrlWheelZoom(node: HTMLElement) {
  let delta = 0, frame = 0;
  const flush = () => { frame = 0; const factor = Math.exp(-delta * 0.002); delta = 0; if (pdf) void changeZoom(Math.min(3, Math.max(0.5, actualZoom * factor))); };
  const onWheel = (event: WheelEvent) => {
   if (!event.ctrlKey) return;
   event.preventDefault();
   if (!pdf) return;
   delta += event.deltaMode === 1 ? event.deltaY * 16 : event.deltaY;
   frame ||= requestAnimationFrame(flush);
  };
  node.addEventListener('wheel', onWheel, { passive: false });
  return { destroy() { node.removeEventListener('wheel', onWheel); if (frame) cancelAnimationFrame(frame); } };
 }
 let foundBodyPage = $state.raw<{ source: NonNullable<typeof evidence>; page: number; fingerprint: string } | null>(null);
 let bodyLookup = $state<'checking' | 'missing' | 'too_long'>('checking');
 const verifiedBytes = new WeakMap<PDFDocumentProxy,Promise<string>>();
 let pageProof = $state.raw<{ source:NonNullable<typeof evidence>; fingerprint:string } | null>(null);
 let pageMismatch = $state(false);
 $effect(() => {
  const requested = evidence, document = pdf;
  pageProof = null; pageMismatch = false;
  if (requested?.kind !== 'page' || !document) return;
  const fingerprint = document.fingerprints[0];
  if (requested.arxivId !== documentId || requested.page < 1 || requested.page > document.numPages || !fingerprint) {pageMismatch=true;return;}
  let cancelled = false;
  let pending = verifiedBytes.get(document);
  if (!pending) {
   pending = document.getData().then(bytes => crypto.subtle.digest('SHA-256', new Uint8Array(bytes))).then(hash => Array.from(new Uint8Array(hash),b => b.toString(16).padStart(2,'0')).join(''));
   verifiedBytes.set(document,pending);
  }
  void pending.then(digest => {
   if (cancelled) return;
   if (digest === requested.sha256) pageProof = {source:requested,fingerprint};
   else {
    pageMismatch = true;
    if (requested.sha256) onEvidenceVersionMismatch?.(requested.arxivId,requested.sha256);
   }
  }, () => {if (!cancelled) pageMismatch = true;});
  return () => {cancelled=true;};
 });
 const activeEvidence = $derived(evidence?.kind === 'page'
  ? pageProof && pageProof.source === evidence ? {...evidence,fingerprint:pageProof.fingerprint} : null
  : evidence?.kind === 'body'
  ? foundBodyPage && foundBodyPage.source === evidence ? { ...evidence, page:foundBodyPage.page, fingerprint:foundBodyPage.fingerprint } : null
  : evidence);
 $effect(() => {
  const requested = evidence, document = pdf;
  foundBodyPage = null; bodyLookup = 'checking';
  if (!requested || requested.kind !== 'body' || requested.arxivId !== documentId || !document) return;
  if (document.numPages > 64) { bodyLookup = 'too_long'; return; }
  let cancelled = false;
  async function find() {
   const needle = normalizePdfQuote(requested!.quote);
   let matched = 0;
   for (let number = 1; number <= document!.numPages; number++) {
    const contents = await (await document!.getPage(number)).getTextContent();
    if (cancelled) return;
    const chunks = contents.items.filter(item => 'str' in item).map(item => item.str);
    if (chunks.reduce((n,s) => n+s.length,0) > 160000) { bodyLookup = 'too_long'; return; }
    const text = normalizePdfQuote(chunks.join(''));
    const index = text.indexOf(needle);
    if (index < 0) continue;
    if (matched || text.indexOf(needle,index+1) >= 0) { bodyLookup = 'missing'; return; }
    matched = number;
   }
   if (cancelled) return;
   if (matched && document!.fingerprints[0]) foundBodyPage = {source:requested!,page:matched,fingerprint:document!.fingerprints[0]};
   else bodyLookup = 'missing';
  }
  void find().catch(() => { if (!cancelled) bodyLookup = 'missing'; });
  return () => { cancelled = true; };
 });
 let focusMarks = $state.raw<QuoteMatch['rects']>([]), focusState = $state<'idle' | 'found' | 'missing'>('idle'), focusBandClosed = $state(false);
 let focusTimer: ReturnType<typeof setTimeout> | undefined;
 function focusIfReady(number: number) {
  if (!focus || number !== focus.page) return;
  const target = sheet(number), layer = target?.querySelector<HTMLElement>('.textLayer[data-ready]');
  if (!target || !layer) return;
  if (!focus.quote) { focusMarks = []; focusState = 'missing'; return; }
  const found = locateQuote(layer, target, focus.quote);
  focusMarks = found.rects; focusState = found.rects.length ? 'found' : 'missing';
  clearTimeout(focusTimer);
  // The yellow mark says "here" and then gets out of the way.
  if (found.rects.length) focusTimer = setTimeout(() => { focusMarks = []; }, 2600);
  if (found.rects.length) jump(number, Math.max(0, found.rects[0].y * target.offsetHeight - 30));
 }
 $effect(() => {
  const wanted = focus;
  focusMarks = []; focusState = 'idle'; focusBandClosed = false; clearTimeout(focusTimer);
  if (!wanted || !pdf) return;
  const target = Math.min(Math.max(1, wanted.page), pdf.numPages);
  untrack(() => changePage(target));
  void tick().then(() => focusIfReady(target));
 });
 let marks = $state.raw<QuoteMatch['rects']>([]);
 let evidenceState = $state<'checking' | 'found' | 'missing' | 'different'>('checking');
 let evidenceCoverage = $state(1);
 let evidenceJump = 0;
 function highlightIfReady(number: number) {
  const anchor = activeEvidence;
  if (!pdf || !anchor || number !== anchor.page || anchor.arxivId !== arxivId || pdf.fingerprints[0] !== anchor.fingerprint) return;
  const target = sheet(number), layer = target?.querySelector<HTMLElement>('.textLayer[data-ready]');
  if (anchor.kind === 'page' && !anchor.quote) { evidenceState = 'missing'; return; }
  if (!target || !layer) return;
  const found = locateQuote(layer, target, anchor.quote);
  marks = found.rects; evidenceCoverage = found.coverage;
  evidenceState = marks.length ? 'found' : 'missing';
  if (marks.length && evidenceJump) { evidenceJump = 0; jump(number, Math.max(0, marks[0].y * target.offsetHeight - 30)); }
 }
 $effect(() => {
  const requested = activeEvidence, document = pdf, targetStack = stack, scale = actualZoom;
  void scale;
  marks = []; evidenceState = 'checking';
  if (!requested || !document || !targetStack) return;
  if (requested.arxivId !== documentId || requested.fingerprint !== document.fingerprints[0] || requested.page > document.numPages) { evidenceState = 'different'; return; }
  let cancelled = false;
  void tick().then(() => {
   if (cancelled) return;
   evidenceJump = 1;
   changePage(requested.page);
   highlightIfReady(requested.page);
  });
  return () => { cancelled = true; evidenceJump = 0; };
 });
 let selectingWithPointer = false;
 function selectedAnchor(): PaperSelectionAnchor | null {
  const selected = window.getSelection();
  if (!pdf || !selected || selected.isCollapsed || !selected.rangeCount) return null;
  const range = selected.getRangeAt(0);
  const start = range.commonAncestorContainer;
  const parent = start instanceof Element ? start : start.parentElement;
  const target = parent?.closest<HTMLElement>('.textLayer')?.closest<HTMLElement>('.sheet');
  const number = Number(target?.dataset.page);
  if (!target || !stack?.contains(target) || !Number.isSafeInteger(number)) return null;
  const text = selected.toString().trim().slice(0, 8000);
  if (text.length < 4) return null;
  return { arxivId, pdfFingerprint: pdf.fingerprints[0], page: number, text,
   coordinateSpace: 'viewport-normalized', rects: selectionRects(Array.from(range.getClientRects()), target.getBoundingClientRect()) };
 }
 // The reader clips its descendants, so overlays that must not be cut off are drawn from <body>.
 function portal(node: HTMLElement) { window.document.body.appendChild(node); return { destroy() { node.remove(); } }; }
 let projectAnchor = $state.raw<PaperSelectionAnchor | null>(null);
 let selectionBox = $state.raw<{ left: number; top: number; right: number; bottom: number } | null>(null);
 function currentSelectionBox() {
  const selected = window.getSelection();
  if (!selected?.rangeCount || selected.isCollapsed) return null;
  const rect = selected.getRangeAt(0).getBoundingClientRect();
  return rect.width || rect.height ? { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom } : null;
 }
 /** Floating actions sit just above the selection (below it when there is no room), clamped to the window. */
 const overlayStyle = $derived.by(() => {
  const box = selectionBox;
  if (!box) return '';
  const width = 400;
  const left = Math.max(8, Math.min((box.left + box.right) / 2 - width / 2, window.innerWidth - width - 8));
  return `left:${left}px;top:${box.top >= 64 ? box.top - 46 : box.bottom + 10}px`;
 });
 // Evidence the owner already added to a project is marked on the page again after every reload.
 let projectEvidence = $state.raw<{ id: string; projectId: string; name: string; page: number; quote: string }[]>([]);
 let projectMarks = $state.raw<Record<number, { id: string; projectId: string; name: string; rects: QuoteMatch['rects'] }[]>>({});
 function computeProjectMarks(number: number) {
  const target = sheet(number), layer = target?.querySelector<HTMLElement>('.textLayer[data-ready]');
  if (!target || !layer) return;
  const marks = projectEvidence.filter((e) => e.page === number).map((e) => ({ id: e.id, projectId: e.projectId, name: e.name, rects: locateQuote(layer, target, e.quote).rects })).filter((mark) => mark.rects.length);
  projectMarks = { ...projectMarks, [number]: marks };
 }
 $effect(() => {
  void $projectsRevision;
  const document = pdf, key = documentId;
  if (!document || (!uploadedPaperId && !validArxivId(key))) { projectEvidence = []; return; }
  let cancelled = false;
  void projectsApi.byPaper(uploadedPaperId ? { paperId: uploadedPaperId } : { arxivId: key })
   .then((found) => { if (!cancelled) projectEvidence = found.flatMap((p) => p.items.filter((i) => i.page && i.quote).map((i) => ({ id: i.id, projectId: p.projectId, name: p.name, page: i.page!, quote: i.quote! }))); })
   .catch(() => { if (!cancelled) projectEvidence = []; });
  return () => { cancelled = true; };
 });
 $effect(() => {
  void projectEvidence;
  untrack(() => {
   projectMarks = {};
   if (!stack) return;
   for (const element of stack.querySelectorAll<HTMLElement>('.sheet[data-page]')) computeProjectMarks(Number(element.dataset.page));
  });
 });
 async function copySelection() {
  const text = (selection ?? projectAnchor)?.text;
  if (text) { try { await navigator.clipboard.writeText(text); } catch { /* clipboard may be blocked */ } }
  selection = null; projectAnchor = null; selectionBox = null; window.getSelection()?.removeAllRanges();
 }
 function useHighlight(color: string) {
  highlightColor = color;
  highlightSelection();
  selection = null; projectAnchor = null; selectionBox = null;
 }
 function captureSelection() {
  // Using the add-to-project popover moves focus and collapses the text selection; keep the overlay until it is closed.
  if (window.document.activeElement?.closest('.selection-overlay, .add-project-pop')) return;
  if (tool === 'select') { projectAnchor = selectedAnchor(); selectionBox = projectAnchor ? currentSelectionBox() : null; }
  else { projectAnchor = null; selectionBox = null; }
  if (selectionMode === 'manual' && tool === 'select') selection = selectedAnchor();
 }
 function commitDraftSelection() {
  // In the chat a selection is attached only when the owner picks "채팅에 질문" on the overlay.
  if (tool === 'highlight') highlightSelection();
 }
 function beginPointerSelection(event: PointerEvent) {
  selectingWithPointer = (selectionMode === 'draft' || tool === 'highlight') && event.button === 0 && event.target instanceof Element && !!stack?.contains(event.target) && !!event.target.closest('.textLayer');
 }
 function endPointerSelection() {
  if (!selectingWithPointer) return;
  selectingWithPointer = false;
  requestAnimationFrame(commitDraftSelection);
 }
</script>

<svelte:document onselectionchange={() => {if (enabled) captureSelection();}}
 onpointerdown={(event) => { if (enabled) {dismissOutside(event); beginPointerSelection(event);} }} onpointerup={() => {if (enabled) endPointerSelection();}} onpointercancel={() => selectingWithPointer = false}
 onkeyup={(event) => { if (enabled && (event.key === 'Shift' || (event.shiftKey && event.key.startsWith('Arrow')))) commitDraftSelection(); }}
 onkeydown={(event) => { shortcut(event); if (enabled && citation && event.key === 'Escape') { const trigger = citationTrigger; closeCitation(); trigger?.focus({preventScroll:true}); } }} />

<aside class="paper-reader" bind:this={readerRoot} use:ctrlWheelZoom aria-label="논문 PDF 리더">
 {#if !bare}
 <header class="reader-bar">
  <div class="reader-title" title={uploaded ? displayTitle : `${displayTitle} · arXiv ${arxivId}`}>
   <strong>{displayTitle}</strong>
   {#if onclose}<button class="icon tab-close" type="button" title="리더 닫기" aria-label="리더 닫기" onclick={onclose}>×</button>{/if}
  </div>
  <div class="reader-header-actions">
   <span class="reader-id">{uploaded ? '올린 PDF' : `arXiv ${arxivId}`}</span>
   {#if sourceUrl}<a class="icon" href={sourceUrl} target="_blank" rel="noopener noreferrer" aria-label="공식 원문 열기" title="공식 원문 열기">↗</a>{/if}
  </div>
 </header>
 {/if}
 <nav class="reader-controls" aria-label="PDF 쪽과 배율">
  <div class="control-group">
   <button class="icon" type="button" aria-label="이전 쪽" disabled={!pdf || page <= 1} onclick={() => changePage(page - 1)}>‹</button>
   <label class="page-number"><input aria-label="PDF 쪽" type="number" min="1" max={pages || 1} value={page} disabled={!pdf} onchange={(event) => changePage(Number(event.currentTarget.value))} /> / {pages || '–'}</label>
   <button class="icon" type="button" aria-label="다음 쪽" disabled={!pdf || page >= pages} onclick={() => changePage(page + 1)}>›</button>
  </div>
  <div class="control-group zoom">
   <button class="icon" type="button" aria-label="축소" disabled={!pdf || actualZoom <= 0.5} onclick={() => changeZoom(actualZoom - 0.1)}>−</button>
   <button class="fit-button" type="button" aria-label="폭 맞춤" title={`폭 맞춤 · ${Math.round(actualZoom * 100)}%`} aria-pressed={fit} onclick={() => configureView({fit:true})}>{fit ? '폭' : `${Math.round(actualZoom * 100)}%`}</button>
   <button class="icon" type="button" aria-label="확대" disabled={!pdf || actualZoom >= 3} onclick={() => changeZoom(actualZoom + 0.1)}>+</button>
  </div>
  <div class="view-modes" aria-label="페이지 배치" role="group">
   <button type="button" aria-pressed={!two} onclick={() => configureView({layout:'one'})}><span class="layout-glyph" aria-hidden="true">▯</span>한 쪽</button>
   <button type="button" aria-pressed={two} disabled={!twoAvailable} title={twoAvailable ? '두 쪽씩 나란히 보기' : '리더를 넓히면 쓸 수 있어요'} onclick={() => configureView({layout:'two'})}><span class="layout-glyph" aria-hidden="true">▯▯</span>두 쪽</button>
  </div>
  {#if uploaded}
   <span class="upload-note" role="note" title="올린 PDF와 그 필기는 이 기기에만 저장되고 공유되지 않아요">올린 PDF · 이 기기에만 저장</span>
  {/if}
  <div class="reader-actions">
   {#if bare}
    <span class="reader-id">{uploaded ? '올린 PDF' : `arXiv ${arxivId}`}</span>
    {#if sourceUrl}<a class="icon" href={sourceUrl} target="_blank" rel="noopener noreferrer" aria-label="공식 원문 열기" title="공식 원문 열기">↗</a>{/if}
   {/if}
   {#if evidence}
    <div class="evidence-nav" class:selection-evidence={evidence.kind === 'selection'} title={evidenceState === 'different' ? 'PDF 버전이 달라 위치를 표시할 수 없어요' : evidenceState === 'missing' ? '정확한 문장을 찾지 못해 쪽만 표시했어요' : ''}>
     <span class="evidence-label" role="status">{evidence.kind === 'page' && !activeEvidence ? (pageMismatch ? '인용한 PDF 버전과 달라요' : '인용한 PDF 버전 확인 중…') : evidence.kind === 'body' && !activeEvidence ? (bodyLookup === 'too_long' ? 'PDF 검색 범위 초과' : bodyLookup === 'missing' ? 'PDF에서 정확한 위치를 못 찾았어요' : 'PDF에서 원문 찾는 중…') : evidenceState === 'found' ? `${evidence.kind === 'selection' ? '선택' : '근거'} · PDF ${activeEvidence?.page}쪽` : evidenceState === 'missing' ? `PDF ${activeEvidence?.page}쪽${evidence.kind === 'page' && !evidence.quote ? ' · 페이지 참조' : ' · 위치 미확인'}` : evidenceState === 'different' ? '버전 다름' : '근거 확인 중…'}</span>
     {#if evidence.kind === 'page' && onEvidenceReturn && evidenceState !== 'found'}<button type="button" aria-label="답변의 인용으로 돌아가기" onclick={onEvidenceReturn}>↩</button>{/if}
     {#if activeEvidence && evidence.quote}<AddToProject label="프로젝트에" build={() => ({ paper: { arxivId: evidence.arxivId, title: displayTitle }, page: evidence.page, quote: evidence.quote.slice(0, 4000), ...(evidence.fingerprint ? { pdfFingerprint: evidence.fingerprint } : {}), ...(evidence.sha256 ? { pdfSha256: evidence.sha256 } : {}), origin: 'chat' })} />{/if}
     {#if onclearEvidence}<button type="button" aria-label="근거 표시 닫기" onclick={onclearEvidence}>×</button>{/if}
    </div>
   {/if}
   <button type="button" class="list-button" aria-expanded={notesOpen} onclick={toggleNotes}>필기 <b>{versionNotes.length || 0}</b></button>
   {#if sourceUrl}<button class="icon" type="button" aria-label="논문 정보" title="논문 정보" aria-expanded={infoOpen} onclick={openInfo}>ⓘ</button>{/if}
  </div>
 </nav>
 {#if focus?.quote && focusState === 'missing' && !focusBandClosed}
  <details class="evidence-excerpt" open>
   <summary>PDF {focus.page}쪽 · 저장한 구절의 위치를 찾지 못했어요 <button type="button" class="band-close" aria-label="닫기" onclick={(event) => { event.preventDefault(); focusBandClosed = true; }}>닫기</button></summary>
   <blockquote>{focus.quote}</blockquote>
  </details>
 {/if}
 {#if activeEvidence?.quote && evidenceState === 'found' && evidenceCoverage < 1}
  <details class="evidence-excerpt">
   <summary>PDF {activeEvidence.page}쪽 원문 발췌 · 찾은 문장만 표시했어요 ({Math.round(evidenceCoverage * 100)}%)</summary>
   <blockquote>{activeEvidence.quote}</blockquote>
  </details>
 {/if}
 {#if activeEvidence?.kind === 'page' && evidenceState === 'missing' && activeEvidence.quote}
  <details class="evidence-excerpt" open>
   <summary>PDF {activeEvidence.page}쪽 원문 발췌 · 줄 위치를 맞추지 못했어요</summary>
   <blockquote>{activeEvidence.quote}</blockquote>
  </details>
 {/if}

 {#if pdf}
  {#if !dockOpen}
   <div class="dock dock-mini" class:dock-dim={scrolling}><button type="button" class="dock-pill" onclick={() => setTool('highlight')}><svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 20h9M16.5 3.5a2.1 2.1 0 013 3L7 19l-4 1 1-4z"/></svg>필기<kbd>H</kbd></button></div>
  {:else}
   <div class="dock" class:dock-dim={scrolling} role="toolbar" aria-label="필기 도구">
    {#each DOCK_TOOLS as [id, label, key, path] (id)}
     <button type="button" class="dk" aria-pressed={tool === id} title={`${label} ${key}`} aria-label={label} onclick={() => setTool(id)}>
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={path} /></svg>
      {#if id === 'highlight' || id === 'pen'}<span class="dk-bar" style:--c={COLOR_VALUES[id === 'highlight' ? highlightColor : penColor]}></span>{/if}
     </button>
    {/each}
    {#if tool === 'highlight' || tool === 'pen'}
     <span class="dsep" aria-hidden="true"></span>
     <button type="button" class="dock-swatch" aria-haspopup="dialog" aria-expanded={paletteOpen} aria-label="색과 굵기" title="색과 굵기" onclick={() => (paletteOpen = !paletteOpen)}><i style:--c={COLOR_VALUES[tool === 'highlight' ? highlightColor : penColor]}></i></button>
    {/if}
    <span class="dsep" aria-hidden="true"></span>
    <button type="button" class="dk" aria-label="실행 취소" title="실행 취소 ⌘Z" disabled={!history.length} onclick={undo}><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 14L4 9l5-5M4 9h10a6 6 0 010 12h-3" /></svg></button>
    <button type="button" class="dk" aria-label="다시 실행" title="다시 실행 ⇧⌘Z" disabled={!future.length} onclick={redo}><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M15 14l5-5-5-5M20 9H10a6 6 0 000 12h3" /></svg></button>
    <span class="dsep" aria-hidden="true"></span>
    <button type="button" class="dk" aria-label="필기 끝내기" title="필기 끝내기 Esc" onclick={closeDock}><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg></button>
   </div>
   {#if paletteOpen && (tool === 'highlight' || tool === 'pen')}
    <div class="pal" role="dialog" aria-label="색과 굵기">
     <div class="pal-row">
      {#each tool === 'highlight' ? HIGHLIGHT_COLORS : PEN_COLORS as color (color)}
       <button type="button" class="cdot" aria-label={`색 ${color}`} aria-pressed={(tool === 'highlight' ? highlightColor : penColor) === color} style:--c={COLOR_VALUES[color]} onclick={() => { if (tool === 'highlight') highlightColor = color; else penColor = color; paletteOpen = false; }}></button>
      {/each}
     </div>
     {#if tool === 'pen'}
      <div class="pal-row"><span class="pal-label">굵기</span>{#each [1,2,3] as w (w)}<button type="button" class="wd" aria-label={`굵기 ${w}`} aria-pressed={penWidth === w} onclick={() => { penWidth = w; paletteOpen = false; }}><i style:height={`${w + 1}px`}></i></button>{/each}</div>
     {/if}
    </div>
   {/if}
  {/if}
  {#if modeTip}<div class="modetip" role="status">{modeTip}</div>{/if}
 {/if}
 {#if toast}<div class="annotation-toast" role="status">{toast}<button type="button" onclick={() => { toast = ''; void undo(); }}>되돌리기</button></div>{/if}
 {#if highlightMenu}
  {@const view = highlightMenu.view}
  <div class="highlight-menu" role="dialog" aria-label="형광펜" style:left={`${highlightMenu.left}px`} style:top={`${highlightMenu.top}px`}>
   {#if view.editable}{#each HIGHLIGHT_COLORS as color (color)}<button type="button" class="swatch" aria-label={`색 ${color}`} aria-pressed={view.memo.color === color} style:--swatch={COLOR_VALUES[color]} onclick={() => recolor(view, color)}></button>{/each}{/if}
   {#if onselect}<button type="button" onclick={() => askAboutHighlight(view)}>이 부분 질문</button>{/if}
   {#if view.editable}<button type="button" onclick={() => memoOnHighlight(view)}>메모 달기</button><button type="button" onclick={() => { highlightMenu = null; void persist(view.memo, null).then(() => showToast('형광펜을 지웠어요')).catch(() => {}); }}>지우기</button>{/if}
   <button type="button" aria-label="닫기" onclick={() => highlightMenu = null}>×</button>
  </div>
 {/if}
 {#if noteError}<div class="memo-hint" role="alert">{noteError}</div>{/if}
 {#if notesOpen}
  <section class="memo-panel" aria-label="이 논문의 메모">
   <header><strong>이 논문의 메모</strong><button type="button" onclick={() => {notesOpen=false;confirmSharing=false;}}>닫기</button></header>
   {#if !versionNotes.length}<p>이 PDF에 저장된 필기가 없어요.</p>{/if}
   {#each versionNotes.filter(view => kindOf(view.memo) !== 'ink') as view (`${view.memo.id}:${view.editable}`)}
    <button class="memo-list-item" type="button" onclick={() => {changePage(view.memo.page); jump(view.memo.page,Math.max(0,(sheet(view.memo.page)?.offsetHeight ?? 0)*view.memo.y/10000-60)); if (kindOf(view.memo) === 'memo') editMemo(view);}}>PDF {view.memo.page}쪽 · {kindOf(view.memo) === 'highlight' ? '형광펜' : '메모'}{view.editable ? '' : ' · 다른 호스트'}<span class:quote-line={kindOf(view.memo) === 'highlight'} style:--mark={kindOf(view.memo) === 'highlight' ? COLOR_VALUES[view.memo.color ?? 'yellow'] : undefined}>{view.memo.text}</span></button>
   {/each}
   {#each [...new Set(versionNotes.filter(view => kindOf(view.memo) === 'ink').map(view => view.memo.page))] as inkPage (inkPage)}
    <button class="memo-list-item" type="button" onclick={() => changePage(inkPage)}>PDF {inkPage}쪽 · 펜 필기 {versionNotes.filter(view => kindOf(view.memo) === 'ink' && view.memo.page === inkPage).length}획<span>p.{inkPage} 열기</span></button>
   {/each}
   <div class="memo-sharing">
    {#if uploaded}<p>올린 PDF의 필기는 이 기기에만 저장되고 호스트 간에 공유되지 않아요.</p>{/if}
    {#if sharingNotes === true}<button type="button" onclick={() => changeNoteSharing(false)}>메모 공유 중지</button>
    {:else if sharingNotes === false && !confirmSharing}<button type="button" onclick={() => confirmSharing=true}>호스트 간 메모 공유 설정</button>{/if}
    {#if confirmSharing}<p>양쪽 호스트에서 이 설정과 서재 공유를 켜면, 승인된 호스트에 이전 메모와 새 메모가 전송돼요. 이미 받은 사본은 공유를 꺼도 남아요.</p><button type="button" onclick={() => changeNoteSharing(true)}>동의하고 공유 켜기</button> <button type="button" onclick={() => confirmSharing=false}>취소</button>{/if}
   </div>
  </section>
 {/if}
 {#if editingNote}
  <div class="memo-editor" role="dialog" aria-label="PDF 메모">
   <strong>메모 · PDF {editingNote.memo.page}쪽</strong>
   <textarea aria-label="메모 내용" placeholder="생각을 적어 두세요" maxlength="2000" bind:value={noteText} readonly={!editingNote.editable || noteBusy}></textarea>
   <div class="memo-buttons">
    {#if editingNote.editable && editingNote.memo.revision}<button type="button" disabled={noteBusy} onclick={() => writeMemo(true)}>삭제</button>{/if}
    <button type="button" disabled={noteBusy} onclick={() => editingNote=null}>닫기</button>
    {#if editingNote.editable}<button type="button" class="memo-save" disabled={noteBusy || !noteText.trim()} onclick={() => writeMemo()}>저장</button>{/if}
   </div>
  </div>
 {/if}
 {#if projectAnchor && selectionBox}
  <div class="selection-overlay" use:portal style={overlayStyle} role="toolbar" aria-label="선택한 문장">
   <span class="ov-colors" role="group" aria-label="형광펜">
    {#each HIGHLIGHT_COLORS as color (color)}<button type="button" class="ov-swatch" style:--swatch={COLOR_VALUES[color]} aria-label={`형광펜 ${color}`} title="형광펜" onmousedown={(event) => event.preventDefault()} onclick={() => useHighlight(color)}></button>{/each}
   </span>
   <span class="ov-sep" aria-hidden="true"></span>
   <AddToProject build={() => { const anchor = selection ?? projectAnchor; return anchor ? evidenceFromAnchor(anchor, displayTitle) : null; }} />
   {#if onselect}<button type="button" class="ov-act" onmousedown={(event) => event.preventDefault()} onclick={() => { const anchor = selection ?? projectAnchor; if (anchor) onselect?.(anchor); }}>{selectionMode === 'draft' ? '채팅에 질문' : selectionLabel}</button>{/if}
   <button type="button" class="ov-act" onmousedown={(event) => event.preventDefault()} onclick={copySelection}>복사</button>
   <button type="button" class="ov-x" aria-label="선택 닫기" onmousedown={(event) => event.preventDefault()} onclick={() => { selection = null; projectAnchor = null; selectionBox = null; window.getSelection()?.removeAllRanges(); }}>×</button>
  </div>
 {/if}
 {#if infoOpen}
  <section class="citation-card metadata-panel" aria-label="논문 정보">
   <header><strong>논문 정보 <span class="source-badge">arXiv</span></strong><button type="button" aria-label="논문 정보 닫기" onclick={() => infoOpen = false}>×</button></header>
   {#if infoBusy}<p role="status">arXiv에서 서지 정보를 확인하고 있어요.</p>
   {:else if infoError}<p role="status">arXiv 서지 정보를 가져오지 못했어요.</p><button type="button" onclick={() => { infoOpen = false; void openInfo(); }}>다시 시도</button>
   {:else if info}
    <p><strong>{info.title}</strong></p>
    <dl>
     <dt>저자</dt><dd>{info.authors.join(' · ') || '미기재'}</dd>
     <dt>제출일</dt><dd>{info.submittedDate ?? '미기재'}</dd>
     <dt>DOI</dt><dd>{info.doi ?? '미기재'}</dd>
     <dt>제출·개정 이력</dt><dd>{#if info.revisions.length}<ul>{#each info.revisions as item}<li>{item.version} · {item.date}</li>{/each}</ul>{:else}확인된 버전 이력이 없어요.{/if}</dd>
     <dt>게재처</dt>
     <dd class="publication">
      {#if publicationBusy}<span role="status">출판 기록을 찾고 있어요…</span>
      {:else if publicationFailed}확인하지 못했어요.
      {:else if publication}
       {#if publication.journalRef}<p>{publication.journalRef}<small>arXiv 저자 기재</small></p>{/if}
       {#if publication.arxivDoi?.record.venue}<p>{publication.arxivDoi.record.venue}{publication.arxivDoi.record.year ? ` · ${publication.arxivDoi.record.year}` : ''}<small>arXiv에 등록된 DOI · <a href={`https://doi.org/${publication.arxivDoi.doi}`} target="_blank" rel="noopener noreferrer">{publication.arxivDoi.doi}</a></small></p>{/if}
       {#each publication.search.candidates as item (item.doi)}
        {#if item.doi !== publication.arxivDoi?.doi}<p>{item.venue}{item.year ? ` · ${item.year}` : ''} · {kindLabel(item.kind)}<small>{publication.search.status === 'multiple' ? '후보 · ' : ''}Crossref 제목·저자 일치 · <a href={`https://doi.org/${item.doi}`} target="_blank" rel="noopener noreferrer">{item.doi}</a></small></p>{/if}
       {/each}
       {#if !publication.journalRef && !publication.arxivDoi?.record.venue && !publication.search.candidates.length}<p>{publication.search.status === 'unavailable' ? 'Crossref를 조회하지 못했어요.' : '확인된 게재 기록이 없어요. 아직 프리프린트일 수 있어요.'}</p>{/if}
       <a href={publication.scholarUrl} target="_blank" rel="noopener noreferrer">Google Scholar에서 직접 확인 ↗</a>
      {/if}
     </dd>
    </dl>
   {/if}
   {#if sourceUrl}<a href={sourceUrl} target="_blank" rel="noopener noreferrer">공식 arXiv 서지 페이지 ↗</a>{/if}
  </section>
 {/if}
 {#if citation}
  <section class="citation-card citation-peek" aria-label="참고 문헌" style:--peek-left={`${citationPosition.left}px`} style:--peek-top={`${citationPosition.top}px`}>
   <header><strong>참고 문헌 {#if citation.target}<span class="source-badge">PDF {citation.target}쪽</span>{/if}</strong><button type="button" aria-label="참고 문헌 닫기" onclick={closeCitation}>×</button></header>
   {#if citation.pending}<p role="status">참고문헌을 찾는 중이에요.</p>
   {:else}
    {#if citation.anchor}
     {#key citation.anchor}<ReferencePeek anchor={citation.anchor} linkedDoi={citation.doi} onopen={onopenreference ? (id) => { onopenreference?.(id); closeCitation(); } : undefined} onopenarxiv={onopenarxiv ? (paper) => { onopenarxiv?.(paper); closeCitation(); } : undefined} oncontinuechat={oncontinuechat ? (draft) => { oncontinuechat?.(draft); closeCitation(); } : undefined} />{/key}
    {:else}<p>이 링크가 가리키는 참고문헌 문구를 확인하지 못했어요.</p>{/if}
    <div class="control-group peek-secondary">
     {#if citation.target}<button type="button" onclick={() => { const target = citation?.target; const offset = citation?.offset ?? 0; if (target) { changePage(target); jump(target, offset * actualZoom); closeCitation(); } }}>PDF {citation.target}쪽으로 이동</button>{/if}
     {#if citation.anchor && onopenreference}<button type="button" onclick={() => reviewCitation = !reviewCitation}>{reviewCitation ? '편집 닫기' : '인용 정보 직접 확인'}</button>{/if}
    </div>
    {#if citation.anchor && reviewCitation && onopenreference}
     <ReferenceLookup selection={citation.anchor} linkedDoi={citation.doi} onopen={(id) => { onopenreference?.(id); closeCitation(); }} onclose={() => reviewCitation = false} />
    {/if}
   {/if}
  </section>
 {/if}
 <div class="reader-pages" aria-busy={loading} bind:this={scrollContainer} bind:clientWidth={paneWidth} onscroll={() => { updateScroll(); dimDock(); if (projectAnchor) selectionBox = currentSelectionBox(); }}>
  {#if loading}
   <div class="reader-status">
    <div class="skeleton" aria-hidden="true"></div>
    <span role="status">{prepared ? 'PDF를 불러오고 있어요' : 'PDF를 준비하고 있어요 · arXiv에서 받는 중'}</span>
    {#if prepared && download.total > 0}
     <progress class="download-progress" aria-label="브라우저에서 받은 PDF 용량" value={download.received} max={download.total}></progress>
     <span class="download-size">{mib(download.received)} / {mib(download.total)}</span>
    {:else}
     <progress class="download-progress" aria-label="PDF 불러오는 중"></progress>
     {#if download.received}<span class="download-size">{mib(download.received)} 받음</span>{/if}
    {/if}
   </div>
  {:else if failure}
   <div class="reader-status" role="alert"><strong>{failure}</strong><button type="button" onclick={() => retry++}>다시 시도</button>{#if sourceUrl}<a href={sourceUrl} target="_blank" rel="noopener noreferrer">공식 원문 페이지 열기 ↗</a>{/if}</div>
  {/if}
  {#if pdf && !failure}
   <div class="sheet-stack" class:two bind:this={stack}>
    {#each pageNumbers as number (number)}
     {@const dimensions = size(number)}
     <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions (Highlight menu: pointer shortcut; the list offers the same actions.) -->
     <section class="sheet" data-page={number} aria-label="PDF {number}쪽" style:width="{dimensions.width * actualZoom}px" style:height="{dimensions.height * actualZoom}px" onclick={(event) => sheetClick(event, number)}>
      {#if noteMode && nearPage(number,page)}<button class="memo-place" type="button" aria-label={`PDF ${number}쪽에 메모 붙이기`} onclick={(event) => placeMemo(event,number)}></button>{/if}
      {#if enabled && (nearPage(number, page) || (two && Math.abs(number - page) <= 4))}
       <SheetAnnotations page={number} widthPt={dimensions.width} heightPt={dimensions.height} views={versionNotes.filter(({memo}) => memo.page === number && kindOf(memo) !== 'memo')} {tool} {penColor} {penWidth} oncommit={(points) => commitInk(number, points)} onerase={(x, y) => eraseAt(number, x, y)} />
      {/if}
      {#each versionNotes.filter(({memo}) => memo.page === number && kindOf(memo) === 'memo') as view (`${view.memo.id}:${view.editable}`)}
       <button class="memo-pin" type="button" style:left={`${view.memo.x/100}%`} style:top={`${view.memo.y/100}%`} aria-label={`PDF ${number}쪽 메모 열기`} onclick={() => editMemo(view)}>✎</button>
      {/each}
      {#if enabled && (nearPage(number, page) || (two && Math.abs(number - page) <= 4))}
       {#key actualZoom}
        <div class="sheet-content" use:renderSheet={{document: pdf, number, scale: actualZoom}}>
         <canvas aria-label="PDF {number}쪽"></canvas>
         <div class="textLayer"></div>
         <div class="citation-links"></div>
         {#if projectMarks[number]?.length}
          <div class="project-layer">{#each projectMarks[number] as mark (mark.id)}{#each mark.rects as rect}<span class="project-mark" aria-hidden="true" style:left={`${rect.x * 100}%`} style:top={`${rect.y * 100}%`} style:width={`${rect.width * 100}%`} style:height={`${rect.height * 100}%`}></span>{/each}<a class="project-pin" href={`/projects/${mark.projectId}`} title={`프로젝트에 담은 근거 · ${mark.name}`} aria-label={`프로젝트에 담은 근거 · ${mark.name}`} style:top={`${mark.rects[0].y * 100}%`}>✓</a>{/each}</div>
         {/if}
         {#if focus?.page === number && focusMarks.length}
          <div class="evidence-layer selection-evidence focus-layer">{#each focusMarks as mark}<span aria-hidden="true" class="evidence-mark" style:left={`${mark.x * 100}%`} style:top={`${mark.y * 100}%`} style:width={`${mark.width * 100}%`} style:height={`${mark.height * 100}%`}></span>{/each}</div>
         {/if}
         {#if activeEvidence?.page === number && marks.length}
          <div class="evidence-layer" class:selection-evidence={activeEvidence.kind === 'selection'}>
           {#each marks as mark}<span aria-hidden="true" class="evidence-mark" style:left={`${mark.x * 100}%`} style:top={`${mark.y * 100}%`} style:width={`${mark.width * 100}%`} style:height={`${mark.height * 100}%`}></span>{/each}
           {#if activeEvidence.kind !== 'selection'}
            {#if onEvidenceReturn}<button class="evidence-number" type="button" title="답변의 근거로 이동" aria-label="답변의 근거로 이동" style:top={`${marks[0].y * 100}%`} onclick={onEvidenceReturn}>{activeEvidence.number ?? 1}</button>
            {:else}<span class="evidence-number" aria-hidden="true" style:top={`${marks[0].y * 100}%`}>1</span>{/if}
           {/if}
          </div>
         {/if}
         <p class="sheet-error" role="alert" hidden>이 쪽을 표시하지 못했어요.</p>
        </div>
       {/key}
      {/if}
     </section>
    {/each}
   </div>
  {/if}
 </div>
 {#if showPageHint && pdf}<div class="page-hint" aria-hidden="true">{page} / {pages}</div>{/if}
</aside>

<style>
 .paper-reader { position:relative; display:flex; flex-direction:column; min-width:0; min-height:0; height:100%; background:#e9e9ec; color:#1a1a1c; overflow:hidden; container:reader / inline-size; }
 .reader-bar { display:flex; align-items:stretch; gap:8px; height:52px; flex:none; background:#fff; border-bottom:1px solid #ececef; }
 .reader-title { min-width:0; max-width:min(72%, 36rem); display:flex; align-items:center; gap:5px; padding:0 8px 0 14px; box-shadow:inset 0 -2px #2b59c3; }
 .reader-title strong { min-width:0; font-size:13px; font-weight:600; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
 .reader-bar .tab-close { width:22px; height:24px; font-size:16px; flex:none; }
 .reader-header-actions { margin-inline-start:auto; flex:none; display:flex; align-items:center; gap:6px; padding:0 8px; }
 .reader-id { font-size:11px; color:#66666b; white-space:nowrap; }
 .reader-controls { display:flex; align-items:center; flex:none; flex-wrap:wrap; min-height:42px; gap:4px; padding:0 8px 0 12px; background:#fff; border-bottom:1px solid #e6e6e8; font-size:12px; color:#3a3a3e; }
 .control-group { display:flex; align-items:center; gap:3px; font-size:12px; font-family:ui-monospace,monospace; }
 button { font:inherit; cursor:pointer; border:1px solid #dcdce0; border-radius:8px; padding:5px 9px; background:#fff; color:inherit; }
 .icon { display:inline-flex; align-items:center; justify-content:center; width:30px; height:30px; padding:0; border:0; border-radius:8px; color:#55555a; background:transparent; font-size:16px; }
 a.icon:hover { background:#f1f1f3; }
 .reader-controls .icon { width:24px; height:28px; }
 .memo-panel button,.memo-editor button { border:1px solid #dedee3; border-radius:6px; padding:4px 8px; background:white; color:#353538; }
 .publication p { margin:0 0 4px; }
 .publication small { display:block; color:#71717a; font-size:11px; }
 .evidence-excerpt { flex:none; padding:6px 12px; border-bottom:1px solid #e6e6e8; font-size:12px; }
 .evidence-excerpt summary { cursor:pointer; }
 .evidence-excerpt blockquote { margin:6px 0; border-left:2px solid #e0a800; padding-left:9px; max-height:5.5em; overflow:auto; }
 .memo-hint { padding:5px 12px; font-size:12px; color:#6c4c13; background:#fff4df; }
 .memo-panel,.memo-editor { position:absolute; right:12px; top:100px; z-index:30; width:min(calc(100% - 24px),320px); max-height:65%; overflow:auto; background:#fff9e9; border:1px solid #e6ce92; border-radius:12px; box-shadow:0 8px 28px #0003; padding:12px; color:#443617; font-size:13px; }
 .memo-editor { z-index:31; }
 .memo-panel header,.memo-buttons { display:flex; justify-content:space-between; gap:6px; align-items:center; }
 .swatch { width:20px !important; min-width:20px !important; height:20px !important; padding:0 !important; border-radius:50% !important; background:var(--swatch) !important; border:2px solid #fff !important; box-shadow:0 0 0 1px #c8c8cd; }
 .swatch[aria-pressed=true] { box-shadow:0 0 0 2px #262627; }
 .annotation-toast { position:absolute; left:50%; bottom:20px; transform:translateX(-50%); z-index:40; display:flex; gap:10px; align-items:center; padding:7px 12px; border-radius:9px; background:#1f1f23; color:#fff; font-size:12.5px; }
 .annotation-toast button { color:#a9c2ff; font-weight:650; }
 .highlight-menu { position:absolute; z-index:35; display:flex; flex-wrap:wrap; gap:5px; align-items:center; max-width:260px; padding:7px; border-radius:10px; border:1px solid #e0e0e3; background:#fff; box-shadow:0 6px 22px #0002; font-size:12px; }
 .highlight-menu button:not(.swatch) { padding:3px 7px; border-radius:6px; border:1px solid #e0e0e3; background:#fff; }
 .memo-list-item .quote-line { border-left:3px solid var(--mark); padding-left:6px; }
 .memo-list-item { display:block; width:100%; text-align:left; margin-top:6px; }
 .memo-list-item span { display:block; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
 .memo-sharing { margin-top:10px; border-top:1px solid #e6ce92; padding-top:8px; }
 .memo-editor textarea { display:block; width:100%; min-height:90px; border:1px solid #e6ce92; border-radius:6px; padding:8px; margin:8px 0; background:#fffcf3; color:#332812; }
 .memo-editor .memo-save { background:#f8df93; border-color:#d5b65d; }
 .memo-place { position:absolute; inset:0; z-index:12; cursor:crosshair; background:transparent; }
 .memo-pin { position:absolute; z-index:13; width:26px; height:26px; transform:translate(-50%,-50%); border-radius:5px; background:#ffe082; color:#473506; border:1px solid #d4a943; box-shadow:0 2px 5px #0003; }
 .reader-actions .icon { width:28px; }
 .reader-actions .icon[aria-expanded=true] { background:#e8eefc; color:#1f48a3; }
 button:hover:not(:disabled) { background:#f1f1f3; }
 button:disabled { opacity:.4; cursor:default; }
 button:focus-visible, a:focus-visible, input:focus-visible { outline:2px solid #2b59c3; outline-offset:2px; }
 .page-number { white-space:nowrap; }
 .page-number input { width:34px; height:26px; font:inherit; border:1px solid #dcdce0; border-radius:6px; text-align:center; padding:0; color:inherit; background:#fff; appearance:textfield; }
 .page-number input::-webkit-inner-spin-button { appearance:none; }

 .reader-actions .list-button { height:28px; display:inline-flex; align-items:center; gap:6px; padding:0 9px; border:0; border-radius:7px; background:transparent; font-size:12.5px; font-weight:600; color:#3a3a3e; }
 .reader-actions .list-button:hover { background:#f1f1f3; }
 .reader-actions .list-button b { min-width:18px; height:18px; padding:0 5px; border-radius:9px; background:#f4f4f5; font-size:11px; display:inline-flex; align-items:center; justify-content:center; }
 .dock { position:absolute; left:50%; bottom:16px; transform:translateX(-50%); z-index:20; max-width:calc(100% - 16px); overflow-x:auto; display:flex; align-items:center; gap:2px; padding:5px; border-radius:16px; background:rgba(255,255,255,.92); backdrop-filter:blur(12px) saturate(1.4); border:1px solid rgba(0,0,0,.07); box-shadow:0 10px 30px rgba(20,20,30,.16),0 2px 6px rgba(20,20,30,.08); animation:dock-rise .24s cubic-bezier(.2,.7,.2,1) both; transition:opacity .2s; }
 .dock-dim { opacity:.5; }
 .dock-mini { padding:4px; border-radius:22px; }
 .dock-pill { height:40px; display:inline-flex; align-items:center; gap:8px; padding:0 16px 0 12px; border:0; border-radius:20px; background:transparent; font-size:13.5px; font-weight:600; color:#3a3a3e; }
 .dock-pill:hover { background:#f1f1f3; }
 .dock-pill kbd { font:11px ui-monospace,monospace; color:#8a8a90; border:1px solid #ececef; border-radius:4px; padding:0 4px; }
 .dk { position:relative; flex:none; width:38px; height:38px; border:0; border-radius:11px; background:transparent; color:#55555a; display:flex; align-items:center; justify-content:center; transition:background .15s,color .15s,transform .15s; }
 .dk:hover:not(:disabled) { background:#f1f1f3; color:#1a1a1c; }
 .dk:active:not(:disabled) { transform:scale(.94); }
 .dk[aria-pressed=true] { background:#1a1a1c; color:#fff; }
 .dk:disabled { color:#c4c4ca; cursor:default; }
 .dk svg { width:20px; height:20px; }
 .dk-bar { position:absolute; bottom:3px; left:50%; width:14px; height:3px; margin-left:-7px; border-radius:2px; background:var(--c); }
 .dsep { flex:none; width:1px; height:22px; background:#e6e6e8; margin:0 4px; }
 .dock-swatch { flex:none; width:38px; height:38px; border:0; border-radius:11px; background:transparent; display:flex; align-items:center; justify-content:center; }
 .dock-swatch:hover { background:#f1f1f3; }
 .dock-swatch i { width:20px; height:20px; border-radius:50%; background:var(--c); box-shadow:0 0 0 2px #fff,0 0 0 3px rgba(0,0,0,.15); display:block; }
 .pal { position:absolute; left:50%; bottom:72px; transform:translateX(-50%); z-index:21; padding:10px; border-radius:14px; background:#fff; border:1px solid rgba(0,0,0,.07); box-shadow:0 10px 30px rgba(20,20,30,.16); display:flex; flex-direction:column; gap:10px; animation:dock-pop .16s cubic-bezier(.2,.7,.2,1) both; }
 .pal-row { display:flex; gap:6px; align-items:center; }
 .pal-label { width:30px; font-size:11px; font-weight:700; color:#8a8a90; }
 .cdot { width:26px; height:26px; border-radius:50%; border:0; padding:0; background:var(--c); box-shadow:inset 0 0 0 1px rgba(0,0,0,.1); transition:transform .12s; }
 .cdot:hover { transform:scale(1.1); }
 .cdot[aria-pressed=true] { box-shadow:0 0 0 2px #fff,0 0 0 4px #1a1a1c; }
 .wd { width:40px; height:28px; border:0; border-radius:7px; background:#f4f4f5; display:flex; align-items:center; justify-content:center; }
 .wd i { width:18px; border-radius:3px; background:#3a3a3e; display:block; }
 .wd[aria-pressed=true] { background:#1a1a1c; }
 .wd[aria-pressed=true] i { background:#fff; }
 .modetip { position:absolute; left:50%; bottom:72px; transform:translateX(-50%); z-index:19; padding:6px 11px; border-radius:9px; background:rgba(31,31,35,.88); color:#fff; font-size:12px; white-space:nowrap; pointer-events:none; animation:dock-pop .16s cubic-bezier(.2,.7,.2,1) both,dock-fade 1.8s .1s forwards; }
 @keyframes dock-rise { from { opacity:0; transform:translate(-50%,8px) scale(.98); } to { opacity:1; transform:translate(-50%,0); } }
 @keyframes dock-pop { from { opacity:0; transform:translate(-50%,6px) scale(.96); } to { opacity:1; transform:translate(-50%,0) scale(1); } }
 @keyframes dock-fade { 0%,70% { opacity:1; } 100% { opacity:0; } }
 @media (prefers-reduced-motion: reduce) { .dock,.pal,.modetip { animation:none; transition:none; } .modetip { animation:none; } }
 /* Narrow reader (<520px): the dock sits at the bottom-right, stacked vertically, so it never covers the page centre. */
 @keyframes dock-rise-side { from { opacity:0; transform:translateY(8px) scale(.98); } to { opacity:1; transform:none; } }
 @keyframes dock-pop-side { from { opacity:0; transform:translateY(6px) scale(.96); } to { opacity:1; transform:none; } }
 @container reader (max-width:520px) {
  .dock { left:auto; right:10px; bottom:12px; transform:none; max-width:none; max-height:calc(100% - 24px); overflow-x:visible; overflow-y:auto; animation-name:dock-rise-side; }
  .dock:not(.dock-mini) { flex-direction:column; border-radius:16px; }
  .dock-mini { border-radius:22px; }
  .dsep { width:22px; height:1px; margin:4px 0; }
  .pal { left:auto; right:64px; bottom:12px; transform:none; animation-name:dock-pop-side; }
  .modetip { left:auto; right:64px; bottom:12px; transform:none; animation-name:dock-pop-side,dock-fade; }
 }
 .focus-layer { animation:focus-fade 2.6s ease forwards; }
 @keyframes focus-fade { 0%,75% { opacity:1; } 100% { opacity:0; } }
 @media (prefers-reduced-motion: reduce) { .focus-layer { animation:none; } }
 .band-close { margin-left:8px; border:0; background:transparent; color:#1f48a3; font:inherit; font-size:12px; font-weight:600; text-decoration:underline; cursor:pointer; }
 .upload-note { font-size:12px; font-weight:600; color:#55555a; padding:0 8px; white-space:nowrap; }
 .zoom { position:relative; padding-inline:5px 4px; }
 .zoom::before { content:''; position:absolute; inset:5px auto 5px 0; border-left:1px solid #e6e6e8; }
 a { color:#1f48a3; font-size:12px; text-decoration:none; }
 .reader-actions { margin-inline-start:auto; display:flex; align-items:center; gap:4px; }
 .view-modes { display:inline-flex; padding:2px; border-radius:8px; background:#f4f4f5; }
 .view-modes button, .fit-button { display:inline-flex; align-items:center; justify-content:center; height:26px; border:0; background:transparent; padding:0 8px; border-radius:6px; color:#55555a; font:600 12px system-ui,sans-serif; white-space:nowrap; }
 .view-modes button[aria-pressed=true] { background:#fff; color:#1a1a1c; box-shadow:0 1px 2px #0002; }
 .fit-button { min-width:26px; padding:0 4px; }
 .layout-glyph { font-size:10px; margin-inline-end:4px; }
 @container reader (max-width:430px) { .reader-id,.layout-glyph { display:none; } .reader-title { max-width:88%; } .reader-controls { padding-inline:6px; } .view-modes button { padding-inline:5px; } }
 @media (pointer:coarse) { .reader-controls .icon { height:36px; } }
 .page-hint { position:absolute; z-index:4; bottom:14px; left:50%; transform:translateX(-50%); padding:5px 10px; border-radius:999px; background:#1f1f23e8; color:#fff; font:12px ui-monospace,monospace; pointer-events:none; }
 .reader-pages { flex:1; min-height:0; overflow:auto; padding:16px 16px 96px; }
 .sheet-stack { position:relative; display:flex; flex-direction:column; gap:14px; }
 .sheet-stack.two { display:grid; grid-template-columns:repeat(2,max-content); justify-content:safe center; align-items:start; }
 .sheet { position:relative; flex:none; margin-inline:auto; background:#fff; box-shadow:0 1px 3px #0000001f,0 4px 16px #0000000f; }
 .sheet-content { position:relative; width:100%; height:100%; }
 .evidence-nav { display:inline-flex; align-items:center; gap:4px; height:28px; padding:0 4px 0 8px; border-radius:7px; border:1px solid #f0dcb4; background:#fffaeb; color:#7a5200; }
 .evidence-label { font-size:11px; font-weight:600; white-space:nowrap; }
 .evidence-nav button { width:22px; height:22px; padding:0; border:0; border-radius:5px; background:transparent; color:inherit; }
 .evidence-nav.selection-evidence { color:#1f48a3; border-color:#d7e2fa; background:#f3f6fe; }
 .evidence-number { position:absolute; right:7px; width:18px; height:18px; display:grid; place-items:center; border-radius:50%; background:#e0a800; color:#fff; padding:0; border:0; font:700 10px system-ui,sans-serif; }
 button.evidence-number { pointer-events:auto; }
 button.evidence-number:hover:not(:disabled) { background:#9e6b00; }
 .selection-evidence .evidence-mark { background:#2b59c30a; border:1.5px solid #2b59c3; }
 .evidence-layer { position:absolute; z-index:1; inset:0; pointer-events:none; }
 .evidence-mark { position:absolute; background:#ffd66670; border-bottom:2px solid #e0a800; }
 .citation-links { position:absolute; z-index:2; inset:0; pointer-events:none; }
 .sheet-content :global(button.pdf-citation) { position:absolute; pointer-events:auto; padding:0; background:#1f48a31a; border:0; border-radius:2px; cursor:pointer; }
 .sheet-content :global(button.pdf-citation:hover), .sheet-content :global(button.pdf-citation:focus-visible) { outline:2px solid #2b59c3; background:#b9cdf877; }
 .citation-card { z-index:5; position:absolute; right:12px; top:98px; width:min(380px, calc(100% - 24px)); max-height:calc(100% - 116px); overflow:auto; background:#fff; border:1px solid #e0e0e4; border-radius:14px; padding:12px; box-shadow:0 8px 28px #0003; }
 .metadata-panel { width:min(360px, calc(100% - 24px)); }
 .source-badge { display:inline-flex; padding:1px 6px; margin-inline-start:4px; border-radius:5px; color:#1f48a3; background:#e8eefc; font-size:11px; font-weight:600; }
 .citation-peek { inset:auto; left:var(--peek-left); top:var(--peek-top); max-height:calc(100% - var(--peek-top) - 12px); }
 .peek-secondary { flex-wrap:wrap; margin-top:9px; }
 .peek-secondary button { font:600 11px system-ui,sans-serif; color:#55555a; border:0; padding:4px 5px; }
 @container reader (max-width:480px) { .citation-peek { left:8px; right:8px; top:auto; bottom:8px; width:auto; max-height:65%; } }
 .citation-card header { display:flex; align-items:center; justify-content:space-between; margin-bottom:8px; }
 .citation-card dl { display:grid; grid-template-columns:max-content minmax(0, 1fr); gap:8px 12px; margin-block:8px 12px; font-size:.8rem; }
 .citation-card dt { font-weight:600; }
 .citation-card dd { margin:0; overflow-wrap:anywhere; }
 .citation-card p { font-size:.875rem; margin-bottom:8px; overflow-wrap:anywhere; }
 .sheet-error { position:absolute; inset:1rem auto auto 1rem; margin:0; }
 canvas { display:block; width:100%; height:100%; }
 .download-progress { width:min(16rem, 80%); height:8px; accent-color:#2563eb; }
 .download-size { font-variant-numeric:tabular-nums; }
 .reader-status { min-height:200px; display:flex; flex-direction:column; align-items:center; justify-content:center; gap:14px; padding:20px; text-align:center; font-size:13px; }
 .skeleton { width:180px; height:160px; background:linear-gradient(#fff 0 15%,#f4f4f5 15% 18%,#fff 18% 30%,#f4f4f5 30% 33%,#fff 33%); box-shadow:0 1px 3px #0002; }
 .selection-overlay { position:fixed; z-index:250; width:400px; max-width:calc(100vw - 16px); display:flex; align-items:center; gap:4px; padding:5px 6px; border-radius:12px; background:#1f1f23; color:#fff; box-shadow:0 10px 30px rgba(0,0,0,.3); animation:overlay-in .12s ease both; }
 .ov-colors { display:flex; gap:4px; padding:0 2px; }
 .ov-swatch { width:20px; height:20px; border-radius:50%; border:2px solid rgba(255,255,255,.85); background:var(--swatch); padding:0; cursor:pointer; }
 .ov-swatch:hover { transform:scale(1.12); }
 .ov-sep { width:1px; height:20px; background:rgba(255,255,255,.2); margin:0 2px; }
 .ov-act, .ov-x { height:28px; padding:0 8px; border:0; border-radius:7px; background:transparent; color:#fff; font:inherit; font-size:12px; font-weight:600; white-space:nowrap; cursor:pointer; }
 .ov-act:hover, .ov-x:hover { background:rgba(255,255,255,.14); }
 .ov-x { margin-left:auto; padding:0 9px; font-size:15px; }
 @keyframes overlay-in { from { opacity:0; transform:translateY(4px); } to { opacity:1; transform:none; } }
 @media (prefers-reduced-motion: reduce) { .selection-overlay { animation:none; } }
 .project-layer { position:absolute; inset:0; pointer-events:none; }
 .project-mark { position:absolute; background:rgba(47,163,95,.16); border-bottom:2px solid #2fa35f; border-radius:2px; }
 .project-pin { position:absolute; right:8px; width:18px; height:18px; border-radius:50%; background:#2fa35f; color:#fff; font:700 11px/18px system-ui,sans-serif; text-align:center; text-decoration:none; pointer-events:auto; box-shadow:0 1px 3px rgba(0,0,0,.25); }
 .textLayer { position:absolute; inset:0; overflow:clip; line-height:1; text-align:initial; letter-spacing:normal; word-spacing:normal; text-size-adjust:none; forced-color-adjust:none; transform-origin:0 0; --min-font-size:1; --text-scale-factor:calc(var(--total-scale-factor) * var(--min-font-size)); --min-font-size-inv:calc(1 / var(--min-font-size)); }
 .textLayer :global(:is(span,br)) { color:transparent; position:absolute; white-space:pre; cursor:text; transform-origin:0 0; user-select:text; }
 .textLayer :global(> :not(.markedContent)), .textLayer :global(.markedContent span:not(.markedContent)) { z-index:1; --font-height:0; font-size:calc(var(--text-scale-factor) * var(--font-height)); --scale-x:1; --rotate:0deg; transform:rotate(var(--rotate)) scaleX(var(--scale-x)) scale(var(--min-font-size-inv)); }
 .textLayer :global(.markedContent) { display:contents; }
 .textLayer :global(::selection) { background:#2b59c34d; }
</style>
