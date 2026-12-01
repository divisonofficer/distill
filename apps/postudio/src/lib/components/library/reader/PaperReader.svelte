<script lang="ts">
 import { untrack } from 'svelte';
 import type { PDFDocumentProxy, PDFDocumentLoadingTask, RenderTask, TextLayer } from 'pdfjs-dist';
 import { boundedPosition, pdfPath, positionKey, selectionRects, validArxivId, type PaperSelectionAnchor, type ReaderLocation } from './reader-state';

 let { arxivId, title, onclose, onselect, initialLocation, onposition }: {
  arxivId: string; title: string; onclose?: () => void;
  initialLocation?: ReaderLocation | null;
  onposition?: (location: ReaderLocation) => void;
  /** Explicit user action only; parent prepares a draft, never auto-sends. */
  onselect?: (anchor: PaperSelectionAnchor) => void;
 } = $props();
 let pdf = $state.raw<PDFDocumentProxy | null>(null);
 let page = $state(1), zoom = $state(1), retry = $state(0);
 let loading = $state(true), rendering = $state(false), failure = $state('');
 let selection = $state.raw<PaperSelectionAnchor | null>(null);
 let canvas: HTMLCanvasElement;
 let textContainer: HTMLDivElement;
 let pageContainer: HTMLDivElement;
 let scrollContainer: HTMLDivElement;
 let restoreScroll = 0;
 let restorePending = false;
 let width = $state(612), height = $state(792);
 const pages = $derived(pdf?.numPages ?? 0);
 const sourceUrl = $derived(validArxivId(arxivId) ? `https://arxiv.org/abs/${arxivId}` : null);

 $effect(() => {
  const id = arxivId;
  void retry;
  let cancelled = false;
  let task: PDFDocumentLoadingTask | undefined;
  pdf = null; loading = true; failure = ''; selection = null;
  async function load() {
   try {
    const path = pdfPath(id);
    // Dynamic import keeps browser-only PDF.js APIs out of SSR. No CDN scripts.
    const [pdfjs, worker] = await Promise.all([import('pdfjs-dist'), import('pdfjs-dist/build/pdf.worker.min.mjs?url')]);
    if (cancelled) return;
    pdfjs.GlobalWorkerOptions.workerSrc = worker.default;
    task = pdfjs.getDocument({ url: path, withCredentials: true,
     // No XFA, annotation/action layer, attachment handlers, or scripting manager.
     enableXfa: false, useWasm: false, useSystemFonts: true,
     maxImageSize: 16_777_216, disableAutoFetch: true, disableStream: true,
    });
    const document = await task.promise;
    if (cancelled) { await task.destroy(); return; }
    let stored: unknown;
    const fingerprint = document.fingerprints[0];
    try { if (fingerprint) stored = JSON.parse(localStorage.getItem(positionKey(id, fingerprint)) ?? 'null'); } catch { /* Storage may be disabled. */ }
    const initial = untrack(() => initialLocation);
    const compatible = initial?.arxivId === id && initial.pdfFingerprint === fingerprint;
    const position = boundedPosition(compatible ? initial : stored, document.numPages);
    restoreScroll = compatible && Number.isFinite(initial.scrollTop) ? Math.max(0, initial.scrollTop) : 0;
    restorePending = true;
    page = position.page; zoom = position.zoom; pdf = document;
   } catch (error) {
    if (!cancelled) {
     const status = (error as { status?: number })?.status;
     failure = !validArxivId(id) ? '잘못된 arXiv 식별자예요.' : status === 404 ? '공개 PDF 없음 · 유료·접근 제한 논문은 우회해서 받지 않아요.' : status === 413 ? 'PDF가 용량 제한(32 MiB)을 초과했어요.' : 'PDF를 가져오지 못했어요. 연결이나 arXiv 응답을 확인한 뒤 다시 시도하세요.';
    }
   } finally { if (!cancelled) loading = false; }
  }
  void load();
  return () => { cancelled = true; void task?.destroy(); };
 });

 $effect(() => {
  const document = pdf, currentPage = page, currentZoom = zoom, id = arxivId;
  if (!document || !canvas || !textContainer || !pageContainer) return;
  const targetCanvas = canvas, targetText = textContainer;
  let cancelled = false;
  let render: RenderTask | undefined;
  let text: TextLayer | undefined;
  rendering = true; selection = null;
  async function draw() {
   try {
    const pdfPage = await document!.getPage(currentPage);
    if (cancelled) return;
    const viewport = pdfPage.getViewport({ scale: currentZoom });
    width = viewport.width; height = viewport.height;
    // Bound canvas memory independently of the document's requested page size.
    const pixelRatio = Math.min(window.devicePixelRatio || 1, 2, Math.sqrt(16_777_216 / (viewport.width * viewport.height)));
    targetCanvas.width = Math.floor(viewport.width * pixelRatio);
    targetCanvas.height = Math.floor(viewport.height * pixelRatio);
    targetText.replaceChildren();
    pageContainer.style.setProperty('--total-scale-factor', String(viewport.scale * viewport.userUnit));
    render = pdfPage.render({ canvas: targetCanvas, viewport,
     transform: pixelRatio === 1 ? undefined : [pixelRatio, 0, 0, pixelRatio, 0, 0] });
    await render.promise;
    if (cancelled) return;
    const { TextLayer } = await import('pdfjs-dist');
    if (cancelled) return;
    text = new TextLayer({ textContentSource: pdfPage.streamTextContent(), container: targetText, viewport });
    await text.render();
    if (cancelled) return;
    if (scrollContainer) scrollContainer.scrollTop = restorePending ? restoreScroll : 0;
    restorePending = false;
    reportPosition();
    const fingerprint = document!.fingerprints[0];
    try { if (fingerprint) localStorage.setItem(positionKey(id, fingerprint), JSON.stringify({ page: currentPage, zoom: currentZoom })); } catch { /* Best effort, local device only. */ }
   } catch (error) {
    if (!cancelled && (error as { name?: string })?.name !== 'RenderingCancelledException') failure = '이 쪽을 표시하지 못했어요. 다시 시도하세요.';
   } finally { if (!cancelled) rendering = false; }
  }
  void draw();
  return () => { cancelled = true; render?.cancel(); text?.cancel(); };
 });

 function reportPosition() {
  const fingerprint = pdf?.fingerprints[0];
  if (!fingerprint || !scrollContainer) return;
  untrack(() => onposition?.({ arxivId, pdfFingerprint: fingerprint, page, zoom, scrollTop: scrollContainer.scrollTop }));
 }
 function changePage(next: number) { selection = null; page = boundedPosition({ page: next, zoom }, pages).page; }
 function changeZoom(next: number) { selection = null; zoom = boundedPosition({ page, zoom: next }, pages).zoom; }
 function captureSelection() {
  const selected = window.getSelection();
  if (!pdf || rendering || !selected || selected.isCollapsed || !selected.rangeCount || !textContainer) { selection = null; return; }
  const range = selected.getRangeAt(0);
  if (!textContainer.contains(range.commonAncestorContainer)) { selection = null; return; }
  const text = selected.toString().trim().slice(0, 8000);
  if (text.length < 4) { selection = null; return; }
  selection = { arxivId, pdfFingerprint: pdf.fingerprints[0], page, text,
   coordinateSpace: 'viewport-normalized', rects: selectionRects(Array.from(range.getClientRects()), pageContainer.getBoundingClientRect()) };
 }
</script>

<svelte:document onselectionchange={captureSelection} />

<aside class="paper-reader" aria-label="논문 PDF 리더">
 <header class="reader-bar">
  <div class="reader-title"><strong>{title}</strong><span>arXiv {arxivId} · 로컬 읽기 위치</span></div>
  {#if onclose}<button class="icon" type="button" aria-label="리더 닫기" onclick={onclose}>×</button>{/if}
 </header>
 <nav class="reader-controls" aria-label="PDF 쪽과 배율">
  <div class="control-group">
   <button class="icon" type="button" aria-label="이전 쪽" disabled={!pdf || page <= 1} onclick={() => changePage(page - 1)}>‹</button>
   <label class="page-number"><input aria-label="PDF 쪽" type="number" min="1" max={pages || 1} value={page} disabled={!pdf} onchange={(event) => changePage(Number(event.currentTarget.value))} /> / {pages || '–'}</label>
   <button class="icon" type="button" aria-label="다음 쪽" disabled={!pdf || page >= pages} onclick={() => changePage(page + 1)}>›</button>
  </div>
  <div class="control-group zoom">
   <button class="icon" type="button" aria-label="축소" disabled={!pdf || zoom <= 0.5} onclick={() => changeZoom(zoom - 0.1)}>−</button>
   <span>{Math.round(zoom * 100)}%</span>
   <button class="icon" type="button" aria-label="확대" disabled={!pdf || zoom >= 3} onclick={() => changeZoom(zoom + 0.1)}>+</button>
  </div>
  {#if sourceUrl}<a href={sourceUrl} target="_blank" rel="noopener noreferrer">원문 ↗</a>{/if}
 </nav>
 {#if selection && onselect}
  <div class="selection-tool" role="group" aria-label="선택한 문장">
   <span>p.{selection.page} · {selection.text.length}자 선택</span>
   <button type="button" onmousedown={(event) => event.preventDefault()} onclick={() => { if (selection) onselect?.(selection); }}>참고문헌 행으로 검토</button>
   <button type="button" aria-label="선택 닫기" onclick={() => { selection = null; window.getSelection()?.removeAllRanges(); }}>×</button>
  </div>
 {/if}
 <div class="reader-pages" aria-busy={loading || rendering} bind:this={scrollContainer} onscroll={reportPosition}>
  {#if loading}
   <div class="reader-status" role="status"><div class="skeleton"></div>PDF를 준비하고 있어요 · arXiv에서 받는 중</div>
  {:else if failure}
   <div class="reader-status" role="alert"><strong>{failure}</strong><button type="button" onclick={() => retry++}>다시 시도</button>{#if sourceUrl}<a href={sourceUrl} target="_blank" rel="noopener noreferrer">공식 원문 페이지 열기 ↗</a>{/if}</div>
  {/if}
  <div class="sheet" class:concealed={!pdf || !!failure} bind:this={pageContainer} style:width="{width}px" style:height="{height}px">
   <canvas bind:this={canvas} style:width="{width}px" style:height="{height}px" aria-label="PDF {page}쪽"></canvas>
   <div class="textLayer" bind:this={textContainer}></div>
  </div>
 </div>
 <footer>텍스트 선택만 지원해요. 선택 좌표는 화면 기준이며 그림·표 영역이나 메모 저장은 아직 지원하지 않아요.</footer>
</aside>

<style>
 .paper-reader { display:flex; flex-direction:column; min-width:0; min-height:0; height:100%; background:#eeeef0; color:#1a1a1c; border:1px solid #e6e6e8; overflow:hidden; }
 .reader-bar { display:flex; align-items:center; gap:8px; min-height:48px; padding:6px 10px 6px 14px; background:#fff; border-bottom:1px solid #e6e6e8; }
 .reader-title { flex:1; min-width:0; display:flex; flex-direction:column; gap:2px; }
 .reader-title strong { font-size:13.5px; font-weight:600; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
 .reader-title span { font-size:11.5px; color:#66666b; }
 .reader-controls { display:flex; align-items:center; flex-wrap:wrap; gap:8px; padding:4px 10px; background:#fff; border-bottom:1px solid #e6e6e8; }
 .control-group { display:flex; align-items:center; gap:3px; font-size:12px; font-family:ui-monospace,monospace; }
 button { font:inherit; cursor:pointer; border:1px solid #dcdce0; border-radius:8px; padding:5px 9px; background:#fff; color:inherit; }
 button.icon { display:inline-flex; align-items:center; justify-content:center; width:30px; height:30px; padding:0; border:0; font-size:20px; }
 button:hover:not(:disabled) { background:#f1f1f3; }
 button:disabled { opacity:.4; cursor:default; }
 button:focus-visible, a:focus-visible, input:focus-visible { outline:2px solid #2b59c3; outline-offset:2px; }
 .page-number input { width:42px; font:inherit; border:1px solid #e6e6e8; border-radius:4px; padding:3px; color:inherit; background:#fff; }
 .zoom { border-left:1px solid #e6e6e8; padding-left:6px; }
 a { color:#1f48a3; font-size:12px; text-decoration:none; }
 .reader-controls > a { margin-left:auto; }
 .reader-pages { flex:1; min-height:0; overflow:auto; padding:16px; }
 .sheet { position:relative; margin:0 auto; background:#fff; box-shadow:0 1px 3px #0000001f,0 4px 16px #0000000f; }
 .concealed { display:none; }
 canvas { display:block; }
 .reader-status { min-height:200px; display:flex; flex-direction:column; align-items:center; justify-content:center; gap:14px; padding:20px; text-align:center; font-size:13px; }
 .skeleton { width:180px; height:160px; background:linear-gradient(#fff 0 15%,#f4f4f5 15% 18%,#fff 18% 30%,#f4f4f5 30% 33%,#fff 33%); box-shadow:0 1px 3px #0002; }
 footer { background:#fafafb; border-top:1px solid #e6e6e8; padding:7px 12px; color:#66666b; font-size:11px; }
 .selection-tool { display:flex; flex-wrap:wrap; align-items:center; justify-content:center; gap:8px; padding:6px; background:#1f1f23; color:#fff; font-size:12px; }
 .selection-tool button { background:#2b59c3; color:#fff; border:0; }
 .textLayer { position:absolute; inset:0; overflow:clip; line-height:1; text-align:initial; letter-spacing:normal; word-spacing:normal; text-size-adjust:none; forced-color-adjust:none; transform-origin:0 0; --min-font-size:1; --text-scale-factor:calc(var(--total-scale-factor) * var(--min-font-size)); --min-font-size-inv:calc(1 / var(--min-font-size)); }
 .textLayer :global(:is(span,br)) { color:transparent; position:absolute; white-space:pre; cursor:text; transform-origin:0 0; user-select:text; }
 .textLayer :global(> :not(.markedContent)), .textLayer :global(.markedContent span:not(.markedContent)) { z-index:1; --font-height:0; font-size:calc(var(--text-scale-factor) * var(--font-height)); --scale-x:1; --rotate:0deg; transform:rotate(var(--rotate)) scaleX(var(--scale-x)) scale(var(--min-font-size-inv)); }
 .textLayer :global(.markedContent) { display:contents; }
 .textLayer :global(::selection) { background:#2b59c34d; }
</style>
