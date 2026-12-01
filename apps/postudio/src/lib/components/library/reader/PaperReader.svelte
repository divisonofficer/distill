<script lang="ts">
 import { tick, untrack } from 'svelte';
 import ReferenceLookup from '../references/ReferenceLookup.svelte';
 import { quoteRects } from './pdf-evidence';
 import type { PaperEvidence } from '$lib/library/chat-paper-context';
 import { isCitationDestination, referenceAt, referenceDoi } from './pdf-references';
 import type { PDFDocumentProxy, PDFDocumentLoadingTask, RenderTask, TextLayer } from 'pdfjs-dist';
 import { boundedPosition, pdfPath, positionKey, selectionRects, validArxivId, type PaperSelectionAnchor, type ReaderLocation } from './reader-state';

 let { arxivId, title, onclose, onselect, selectionMode = 'manual', selectionLabel = '참고문헌 행으로 검토', initialLocation, onposition, onopenreference, resizing = false, evidence, onclearEvidence }: {
  arxivId: string; title: string; onclose?: () => void;
  initialLocation?: ReaderLocation | null;
  onposition?: (location: ReaderLocation) => void;
  /** Explicit user action only; parent prepares a draft, never auto-sends. */
  onselect?: (anchor: PaperSelectionAnchor) => void;
  selectionLabel?: string;
  selectionMode?: 'manual' | 'draft';
  onopenreference?: (paperId: string) => void;
  resizing?: boolean;
  evidence?: PaperEvidence | null;
  onclearEvidence?: () => void;
 } = $props();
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
 let citationRevision = 0;
 type Metadata = { title: string; authors: string[]; submittedDate: string | null; doi: string | null; revisions: {version: string; date: string}[] };
 let info = $state.raw<Metadata | null>(null), infoOpen = $state(false), infoBusy = $state(false), infoError = $state(false);
 let infoRevision = 0;
 async function openInfo() {
  if (infoOpen) { infoOpen = false; return; }
  closeCitation(); infoOpen = true;
  if (info || infoBusy) return;
  const revision = ++infoRevision;
  infoBusy = true; infoError = false;
  try {
   const response = await fetch(`/api/library/arxiv/${encodeURIComponent(arxivId)}/metadata`, {signal:AbortSignal.timeout(8000)});
   if (!response.ok) throw new Error('Metadata unavailable');
   const data = await response.json() as Metadata;
   if (revision === infoRevision) info = data;
  } catch { if (revision === infoRevision) infoError = true; }
  finally { if (revision === infoRevision) infoBusy = false; }
 }
 function closeCitation() { citationRevision++; citation = null; reviewCitation = false; }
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
  const id = arxivId;
  void retry;
  let cancelled = false;
  const request = new AbortController();
  let task: PDFDocumentLoadingTask | undefined;
  pdf = null; loading = true; failure = ''; selection = null; pageSizes = {}; closeCitation(); infoRevision++; info = null; infoOpen = false; infoError = false; infoBusy = false;
  download = { received: 0, total: 0 }; prepared = false;
  async function load() {
   try {
    const path = pdfPath(id);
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
     failure = !validArxivId(id) ? '잘못된 arXiv 식별자예요.' : status === 404 ? '공개 PDF 없음 · 유료·접근 제한 논문은 우회해서 받지 않아요.' : status === 413 ? 'PDF가 용량 제한(64 MiB)을 초과했어요.' : 'PDF를 가져오지 못했어요. 연결이나 arXiv 응답을 확인한 뒤 다시 시도하세요.';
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
    const annotations = await pdfPage.getAnnotations({intent: 'display'});
    if (cancelled) return;
    const overlay = node.querySelector('.citation-links');
    for (const data of annotations.slice(0, 500)) {
     if (data.subtype !== 'Link' || !isCitationDestination(data.dest) || !Array.isArray(data.rect) || data.rect.length !== 4 || !data.rect.every(Number.isFinite)) continue;
     const [a,b,c,d,e,f] = viewport.transform;
     const [x,y,X,Y] = data.rect as number[];
     const [x1,y1,x2,y2] = [a*x+c*y+e, b*x+d*y+f, a*X+c*Y+e, b*X+d*Y+f];
     const left = Math.min(x1,x2), upper = Math.min(y1,y2), width = Math.abs(x2-x1), height = Math.abs(y2-y1);
     if (left < 0 || upper < 0 || width < 1 || height < 1 || left + width > viewport.width + 1 || upper+height > viewport.height+1 || width > 180 * scale || height > 36 * scale) continue;
     const button = window.document.createElement('button');
     button.type = 'button'; button.className = 'pdf-citation'; button.setAttribute('aria-label', '참고 문헌 보기');
     Object.assign(button.style, {left:`${left}px`,top:`${upper}px`,width:`${width}px`,height:`${height}px`});
     const key = data.dest;
     button.addEventListener('click', () => void openCitation(document, key));
     overlay?.append(button);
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

 async function openCitation(document: PDFDocumentProxy, key: string) {
  const revision = ++citationRevision;
  reviewCitation = false; infoOpen = false;
  citation = {pending:true};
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
 let marks = $state.raw<ReturnType<typeof quoteRects>>([]);
 let evidenceState = $state<'checking' | 'found' | 'missing' | 'different'>('checking');
 let evidenceJump = 0;
 function highlightIfReady(number: number) {
  if (!pdf || !evidence || number !== evidence.page || evidence.arxivId !== arxivId || pdf.fingerprints[0] !== evidence.fingerprint) return;
  const target = sheet(number), layer = target?.querySelector<HTMLElement>('.textLayer[data-ready]');
  if (!target || !layer) return;
  marks = quoteRects(layer, target, evidence.quote);
  evidenceState = marks.length ? 'found' : 'missing';
  if (marks.length && evidenceJump) { evidenceJump = 0; jump(number, Math.max(0, marks[0].y * target.offsetHeight - 30)); }
 }
 $effect(() => {
  const requested = evidence, document = pdf, targetStack = stack, scale = actualZoom;
  void scale;
  marks = []; evidenceState = 'checking';
  if (!requested || !document || !targetStack) return;
  if (requested.arxivId !== arxivId || requested.fingerprint !== document.fingerprints[0] || requested.page > document.numPages) { evidenceState = 'different'; return; }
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
 function captureSelection() {
  if (selectionMode === 'manual') selection = selectedAnchor();
 }
 function commitDraftSelection() {
  if (selectionMode !== 'draft' || !onselect) return;
  const anchor = selectedAnchor();
  if (anchor) onselect(anchor);
 }
 function beginPointerSelection(event: PointerEvent) {
  selectingWithPointer = selectionMode === 'draft' && event.button === 0 && event.target instanceof Element && !!stack?.contains(event.target) && !!event.target.closest('.textLayer');
 }
 function endPointerSelection() {
  if (!selectingWithPointer) return;
  selectingWithPointer = false;
  requestAnimationFrame(commitDraftSelection);
 }
</script>

<svelte:document onselectionchange={captureSelection}
 onpointerdown={beginPointerSelection} onpointerup={endPointerSelection} onpointercancel={() => selectingWithPointer = false}
 onkeyup={(event) => { if (event.key === 'Shift' || (event.shiftKey && event.key.startsWith('Arrow'))) commitDraftSelection(); }}
 onkeydown={(event) => { if (citation && event.key === 'Escape') closeCitation(); }} />

<aside class="paper-reader" aria-label="논문 PDF 리더">
 <header class="reader-bar">
  <div class="reader-title" title={`${title} · arXiv ${arxivId}`}>
   <strong>{title}</strong>
   {#if onclose}<button class="icon tab-close" type="button" title="리더 닫기" aria-label="리더 닫기" onclick={onclose}>×</button>{/if}
  </div>
  <div class="reader-header-actions">
   <span class="reader-id">arXiv {arxivId}</span>
   {#if sourceUrl}<a class="icon" href={sourceUrl} target="_blank" rel="noopener noreferrer" aria-label="공식 원문 열기" title="공식 원문 열기">↗</a>{/if}
  </div>
 </header>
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
  <div class="reader-actions">
   {#if evidence}
    <div class="evidence-nav" title={evidenceState === 'different' ? 'PDF 버전이 달라 위치를 표시할 수 없어요' : evidenceState === 'missing' ? '정확한 문장을 찾지 못해 쪽만 표시했어요' : ''}>
     <span class="evidence-label" role="status">{evidenceState === 'found' ? `근거 · PDF ${evidence.page}쪽` : evidenceState === 'missing' ? '쪽만 표시' : evidenceState === 'different' ? '버전 다름' : '근거 확인 중…'}</span>
     {#if onclearEvidence}<button type="button" aria-label="근거 표시 닫기" onclick={onclearEvidence}>×</button>{/if}
    </div>
   {/if}
   {#if sourceUrl}<button class="icon" type="button" aria-label="논문 정보" title="논문 정보" aria-expanded={infoOpen} onclick={openInfo}>ⓘ</button>{/if}
  </div>
 </nav>
 {#if selectionMode === 'manual' && selection && onselect}
  <div class="selection-tool" role="group" aria-label="선택한 문장">
   <span>p.{selection.page} · {selection.text.length}자 선택</span>
   <button type="button" onmousedown={(event) => event.preventDefault()} onclick={() => { if (selection) onselect?.(selection); }}>{selectionLabel}</button>
   <button type="button" aria-label="선택 닫기" onclick={() => { selection = null; window.getSelection()?.removeAllRanges(); }}>×</button>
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
    </dl>
   {/if}
   {#if sourceUrl}<a href={sourceUrl} target="_blank" rel="noopener noreferrer">공식 arXiv 서지 페이지 ↗</a>{/if}
  </section>
 {/if}
 {#if citation}
  <section class="citation-card" aria-label="참고 문헌">
   <header><strong>참고 문헌 {#if citation.target}<span class="source-badge">PDF {citation.target}쪽</span>{/if}</strong><button type="button" aria-label="참고 문헌 닫기" onclick={closeCitation}>×</button></header>
   {#if citation.pending}<p role="status">참고문헌을 찾는 중이에요.</p>
   {:else}
    <p>{citation.anchor?.text ?? '이 링크가 가리키는 참고문헌 문구를 확인하지 못했어요.'}</p>
    {#if citation.doi}<p>DOI: {citation.doi}</p>{/if}
    <div class="control-group">
     {#if citation.target}<button type="button" onclick={() => { const target = citation?.target; const offset = citation?.offset ?? 0; if (target) { changePage(target); jump(target, offset * actualZoom); closeCitation(); } }}>PDF {citation.target}쪽으로 이동</button>{/if}
     {#if citation.anchor && onopenreference}<button type="button" class="primary-action" onclick={() => reviewCitation = !reviewCitation}>{reviewCitation ? '서지 확인 접기' : '서재에서 확인 · 검색'}</button>{/if}
    </div>
    {#if citation.anchor && reviewCitation && onopenreference}
     <ReferenceLookup selection={citation.anchor} linkedDoi={citation.doi} onopen={(id) => { onopenreference?.(id); closeCitation(); }} onclose={() => reviewCitation = false} />
    {/if}
   {/if}
  </section>
 {/if}
 <div class="reader-pages" aria-busy={loading} bind:this={scrollContainer} bind:clientWidth={paneWidth} onscroll={updateScroll}>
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
     <section class="sheet" data-page={number} aria-label="PDF {number}쪽" style:width="{dimensions.width * actualZoom}px" style:height="{dimensions.height * actualZoom}px">
      {#if nearPage(number, page) || (two && Math.abs(number - page) <= 4)}
       {#key actualZoom}
        <div class="sheet-content" use:renderSheet={{document: pdf, number, scale: actualZoom}}>
         <canvas aria-label="PDF {number}쪽"></canvas>
         <div class="textLayer"></div>
         <div class="citation-links"></div>
         {#if evidence?.page === number && marks.length}
          <div class="evidence-layer" aria-hidden="true">
           {#each marks as mark}<span class="evidence-mark" style:left={`${mark.x * 100}%`} style:top={`${mark.y * 100}%`} style:width={`${mark.width * 100}%`} style:height={`${mark.height * 100}%`}></span>{/each}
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
 .reader-actions .icon { width:28px; }
 .reader-actions .icon[aria-expanded=true] { background:#e8eefc; color:#1f48a3; }
 button:hover:not(:disabled) { background:#f1f1f3; }
 button:disabled { opacity:.4; cursor:default; }
 button:focus-visible, a:focus-visible, input:focus-visible { outline:2px solid #2b59c3; outline-offset:2px; }
 .page-number { white-space:nowrap; }
 .page-number input { width:34px; height:26px; font:inherit; border:1px solid #dcdce0; border-radius:6px; text-align:center; padding:0; color:inherit; background:#fff; appearance:textfield; }
 .page-number input::-webkit-inner-spin-button { appearance:none; }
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
 .reader-pages { flex:1; min-height:0; overflow:auto; padding:16px; }
 .sheet-stack { position:relative; display:flex; flex-direction:column; gap:14px; }
 .sheet-stack.two { display:grid; grid-template-columns:repeat(2,max-content); justify-content:safe center; align-items:start; }
 .sheet { position:relative; flex:none; margin-inline:auto; background:#fff; box-shadow:0 1px 3px #0000001f,0 4px 16px #0000000f; }
 .sheet-content { position:relative; width:100%; height:100%; }
 .evidence-nav { display:inline-flex; align-items:center; gap:4px; height:28px; padding:0 4px 0 8px; border-radius:7px; border:1px solid #f0dcb4; background:#fffaeb; color:#7a5200; }
 .evidence-label { font-size:11px; font-weight:600; white-space:nowrap; }
 .evidence-nav button { width:22px; height:22px; padding:0; border:0; border-radius:5px; background:transparent; color:inherit; }
 .evidence-layer { position:absolute; z-index:1; inset:0; pointer-events:none; }
 .evidence-mark { position:absolute; background:#ffd66670; border-bottom:2px solid #e0a800; }
 .citation-links { position:absolute; z-index:2; inset:0; pointer-events:none; }
 .sheet-content :global(button.pdf-citation) { position:absolute; pointer-events:auto; padding:0; background:#1f48a31a; border:0; border-radius:2px; cursor:pointer; }
 .sheet-content :global(button.pdf-citation:hover), .sheet-content :global(button.pdf-citation:focus-visible) { outline:2px solid #2b59c3; background:#b9cdf877; }
 .citation-card { z-index:5; position:absolute; right:12px; top:98px; width:min(380px, calc(100% - 24px)); max-height:calc(100% - 116px); overflow:auto; background:#fff; border:1px solid #e0e0e4; border-radius:14px; padding:12px; box-shadow:0 8px 28px #0003; }
 .metadata-panel { width:min(360px, calc(100% - 24px)); }
 .source-badge { display:inline-flex; padding:1px 6px; margin-inline-start:4px; border-radius:5px; color:#1f48a3; background:#e8eefc; font-size:11px; font-weight:600; }
 .primary-action { color:#fff; background:#2b59c3; }
 .primary-action:hover { color:#1f48a3; }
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
 .selection-tool { display:flex; flex-wrap:wrap; align-items:center; justify-content:center; gap:8px; padding:6px; background:#1f1f23; color:#fff; font-size:12px; }
 .selection-tool button { background:#2b59c3; color:#fff; border:0; }
 .textLayer { position:absolute; inset:0; overflow:clip; line-height:1; text-align:initial; letter-spacing:normal; word-spacing:normal; text-size-adjust:none; forced-color-adjust:none; transform-origin:0 0; --min-font-size:1; --text-scale-factor:calc(var(--total-scale-factor) * var(--min-font-size)); --min-font-size-inv:calc(1 / var(--min-font-size)); }
 .textLayer :global(:is(span,br)) { color:transparent; position:absolute; white-space:pre; cursor:text; transform-origin:0 0; user-select:text; }
 .textLayer :global(> :not(.markedContent)), .textLayer :global(.markedContent span:not(.markedContent)) { z-index:1; --font-height:0; font-size:calc(var(--text-scale-factor) * var(--font-height)); --scale-x:1; --rotate:0deg; transform:rotate(var(--rotate)) scaleX(var(--scale-x)) scale(var(--min-font-size-inv)); }
 .textLayer :global(.markedContent) { display:contents; }
 .textLayer :global(::selection) { background:#2b59c34d; }
</style>
