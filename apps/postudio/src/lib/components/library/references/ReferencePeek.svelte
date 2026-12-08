<script lang="ts">
 import { pdfUrl, resolveReference, type ReferenceResolution } from '$lib/library/client';
 import type { PaperSelectionAnchor } from '../reader/reader-state';
 import { untrack } from 'svelte';
 import { identifierSuggestions, manualIdentifierMessage, parseManualIdentifier } from './selection-reference.js';
 import { prepareReferenceSearchDraft, type ReferenceSearchDraft } from './reference-draft.js';
 import ChatDraftReview from './ChatDraftReview.svelte';
 let { anchor, linkedDoi, onopen, onopenarxiv, oncontinuechat }: { anchor: PaperSelectionAnchor; linkedDoi?: string; onopen?: (id: string) => void; onopenarxiv?: (paper: {arxivId: string; title: string}) => void; oncontinuechat?: (draft: ReferenceSearchDraft) => void } = $props();
 type Meta = { title: string; authors: string[]; venue?: string | null; year: number | null; provider: string; arxivId?: string | null };
 let metadata = $state.raw<Meta | null>(null), local = $state.raw<ReferenceResolution | null>(null);
 let checking = $state(false), metadataPending = $state(false), metadataFailed = $state(false);
 let expanded = $state(false), draft = $state.raw<ReferenceSearchDraft | null>(null);
 const suggested = $derived(identifierSuggestions(anchor.text));
 type Identified = { doi: string; title: string; authors: string[]; venue: string | null; year: number | null };
 let identified = $state.raw<Identified | null>(null), identifying = $state(false), identifyResult = $state<'none' | 'multiple' | 'unavailable' | null>(null);
 // Rows without DOI/arXiv: ask the registry, accept only a server-verified single match.
 $effect(() => {
  const text = anchor.text, explicit = linkedDoi || suggested.doi || suggested.arxivId || suggested.multiple;
  identified = null; identifyResult = null; identifying = false;
  if (explicit || text.length < 24) return;
  let cancelled = false;
  identifying = true;
  void fetch('/api/library/references/identify', {method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify({text:text.slice(0,2000)}), signal:AbortSignal.timeout(20000)})
   .then(async res => {
    if (!res.ok) throw new Error('identify');
    const data = await res.json() as {status:string; candidates:Identified[]};
    if (cancelled) return;
    if (data.status === 'matched' && data.candidates.length === 1) identified = data.candidates[0];
    else identifyResult = data.status === 'multiple' ? 'multiple' : data.status === 'none' ? 'none' : 'unavailable';
   })
   .catch(() => { if (!cancelled) identifyResult = 'unavailable'; })
   .finally(() => { if (!cancelled) identifying = false; });
  return () => { cancelled = true; };
 });
 // An identifier the owner pasted overrides anything guessed from the reference text.
 let manualText = $state(''), manual = $state.raw<{ doi?: string; arxivId?: string } | null>(null), manualError = $state('');
 function applyManual(event: SubmitEvent) {
  event.preventDefault();
  const parsed = parseManualIdentifier(manualText);
  if (parsed.error) { manualError = manualIdentifierMessage[parsed.error]; return; }
  manualError = ''; manual = parsed;
 }
 function clearManual() { manual = null; manualText = ''; manualError = ''; }
 $effect(() => { void anchor; untrack(clearManual); });
 const doi = $derived(manual ? (manual.doi ?? null) : (linkedDoi || (!suggested.multiple ? suggested.doi : '') || identified?.doi || null));
 const explicitArxiv = $derived(manual ? (manual.arxivId ?? null) : (!suggested.multiple ? suggested.arxivId || null : null));
 // A DOI-only reference may have an arXiv copy (verified server-side) that the viewer can open.
 const arxivId = $derived(explicitArxiv ?? metadata?.arxivId ?? null);
 let saving = $state(false), savedPaperId = $state<string | null>(null), saveFailed = $state(false);
 async function saveToLibrary() {
  if (saving || savedPaperId) return;
  saving = true; saveFailed = false;
  try {
   const response = await fetch('/api/library/references/save', {method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify({doi, arxivId})});
   if (!response.ok) throw new Error('save');
   savedPaperId = (await response.json()).paperId;
  } catch { saveFailed = true; }
  finally { saving = false; }
 }
 function openViewer() {
  if (!arxivId) return;
  const paper = {arxivId, title: title || `arXiv ${arxivId}`};
  if (onopenarxiv) onopenarxiv(paper); else location.assign(`/library?arxiv=${encodeURIComponent(arxivId)}`);
 }
 const match = $derived(local?.status === 'found' ? local.candidates.find(c => c.paper.paperId === local?.targetPaperId && c.evidence.some(e => e === 'exact_doi' || e === 'exact_arxiv'))?.paper : undefined);
 const title = $derived(metadata?.title || match?.title || '');
 const authors = $derived(metadata?.authors.length ? metadata.authors : match?.authors ?? []);
 const publicQuery = $derived(doi || arxivId || title || anchor.text.replace(/^\s*\[[^\]]{1,40}\]\s*/, '').slice(0, 250));
 const doiLink = $derived(doi ? `https://doi.org/${doi.split('/').map(encodeURIComponent).join('/')}` : null);
 const officialLink = $derived(doiLink ?? (arxivId ? `https://arxiv.org/abs/${arxivId}` : null));
 const search = $derived(prepareReferenceSearchDraft({ title: title || null, authors, doi, arxivId, year:metadata?.year?.toString() ?? null }));
 $effect(() => {
  const source = anchor, knownDoi = doi, knownArxiv = explicitArxiv, key = suggested.citationKey;
  savedPaperId = null; saveFailed = false;
  let cancelled = false;
  const abort = new AbortController();
  local = null; metadata = null; checking = false; metadataPending = false; metadataFailed = false;
  if (!knownDoi && !knownArxiv) return;
  checking = true; metadataPending = true;
  void resolveReference({sourcePaperVersionId:`arxiv:${source.arxivId}:${source.pdfFingerprint}`, citationKey:key, rawText:'', pageIndex:source.page-1, title:null, authors:[], year:null, doi:knownDoi, arxivId:knownArxiv})
   .then(result => { if (!cancelled) local = result; })
   .catch(() => { if (!cancelled) local = {status:'unavailable',targetPaperId:null,candidates:[],reason:'lookup_failed',candidatesTruncated:false}; })
   .finally(() => { if (!cancelled) checking = false; });
  const path = knownDoi ? `/api/library/doi/metadata?${new URLSearchParams({doi:knownDoi})}` : `/api/library/arxiv/${encodeURIComponent(knownArxiv!)}/metadata`;
  void fetch(path, {signal:abort.signal})
   .then(async res => {
    if (!res.ok) throw new Error('metadata unavailable');
    const data = await res.json();
    if (!cancelled) metadata = {title:data.title, authors:data.authors, venue:data.venue, year:data.year ?? (Number(data.submittedDate?.slice(0,4)) || null), provider:knownDoi ? 'Crossref' : 'arXiv', arxivId: typeof data.arxivId === 'string' ? data.arxivId : null};
   })
   .catch(() => { if (!cancelled) metadataFailed = true; })
   .finally(() => { if (!cancelled) metadataPending = false; });
  return () => { cancelled = true; abort.abort(); };
 });
</script>

{#if title}
 <p class="paper-title">{title}</p>
 {#if authors.length || metadata?.venue || metadata?.year}<p class="byline">{[authors.slice(0,3).join(', ') + (authors.length > 3 ? ' 외' : ''), metadata?.venue, metadata?.year].filter(Boolean).join(' · ')}</p>{/if}
{:else}
 <p class="raw-entry">{anchor.text}</p>
{/if}
<div class="status" role="status">
 {#if match || savedPaperId}<span class="saved">서재에 있음</span>{:else if checking}<span>서재 확인 중…</span>{:else if local?.status === 'unavailable'}<span>서재 조회 불가</span>{:else if local?.status === 'ambiguous'}<span>일치하는 항목을 확정할 수 없음</span>{:else if local?.status === 'not_found'}<span>서재에 없음</span>{:else if identifying}<span>Crossref에서 문헌 찾는 중…</span>{:else if identifyResult === 'multiple'}<span>후보가 여러 개라 확정하지 않았어요</span>{:else if identifyResult === 'none'}<span>일치하는 등록 문헌이 없어요</span>{:else if identifyResult === 'unavailable'}<span>문헌 조회 불가</span>{:else}<span>식별자를 확인하지 못했어요</span>{/if}
 {#if identified}<span class="provider" title="제목·저자·연도가 이 참고문헌 행과 일치">Crossref 참고문헌 일치</span>{/if}
 {#if metadataPending}<span>서지 정보 확인 중…</span>{:else if metadata && !identified}<span class="provider">{metadata.provider}</span>{:else if metadataFailed}<span>외부 서지 조회 불가</span>{/if}
</div>
 {#if manual}
 <p class="manual-note">직접 입력한 {manual.doi ? `DOI ${manual.doi}` : `arXiv ${manual.arxivId}`}로 확인했어요. <button type="button" class="link" onclick={clearManual}>되돌리기</button></p>
 {:else if !doi && !explicitArxiv && !checking && !identifying}
 <form class="manual" onsubmit={applyManual}>
  <label for="manual-id">직접 찾았다면 DOI나 링크를 붙여넣어요</label>
  <div class="manual-row"><input id="manual-id" type="text" inputmode="url" autocomplete="off" spellcheck="false" placeholder="10.1109/… · https://doi.org/… · arXiv 링크" bind:value={manualText} /><button type="submit" disabled={!manualText.trim()}>확인</button></div>
  {#if manualError}<p class="manual-error" role="alert">{manualError}</p>{/if}
 </form>
 {/if}
<div class="actions">
 {#if arxivId}<button type="button" class="primary" onclick={openViewer} title={explicitArxiv ? undefined : 'OpenAlex에서 확인한 arXiv 사본'}>뷰어로 열기</button>{/if}
 {#if arxivId && pdfUrl(arxivId)}<a href={pdfUrl(arxivId)} target="_blank" rel="noopener noreferrer" title="이 앱을 거쳐 PDF를 브라우저 새 탭에서 열어요">PDF 새 탭 ↗</a>{/if}
 {#if match && onopen}<button type="button" onclick={() => onopen?.(match!.paperId)}>서재에서 보기</button>
 {:else if savedPaperId}{#if onopen}<button type="button" onclick={() => onopen?.(savedPaperId!)}>서재에 추가됨 · 보기</button>{:else}<span class="done">서재에 추가됨</span>{/if}
 {:else if (doi || arxivId) && !checking}<button type="button" disabled={saving} onclick={saveToLibrary}>{saving ? '추가 중…' : saveFailed ? '다시 시도' : '서재에 추가'}</button>{/if}
 {#if officialLink}<a href={officialLink} target="_blank" rel="noopener noreferrer">공식 원문 ↗</a>{/if}
 {#if search}<button type="button" onclick={() => oncontinuechat ? oncontinuechat(search!) : draft = search}>채팅에서 검색</button>{/if}
 {#if publicQuery}<a href={`https://scholar.google.com/scholar?${new URLSearchParams({q:publicQuery})}`} target="_blank" rel="noopener noreferrer">Google Scholar ↗</a>{/if}
 {#if title || doi || arxivId}<button type="button" aria-expanded={expanded} onclick={() => expanded = !expanded}>서지 정보</button>{/if}
</div>
{#if expanded}
 <dl><dt>원문 참고문헌</dt><dd>{anchor.text}</dd>{#if authors.length}<dt>저자</dt><dd>{authors.join(' · ')}</dd>{/if}{#if doi}<dt>DOI</dt><dd>{doi}</dd>{/if}{#if arxivId}<dt>arXiv</dt><dd>{arxivId}</dd>{/if}</dl>
{/if}
{#if draft}<ChatDraftReview {draft} oncancel={() => draft = null} />{/if}
<style>
 .manual { margin:8px 0 2px; } .manual label { display:block; font-size:12px; font-weight:600; color:#3a3a3e; margin-bottom:4px; }
 .manual-row { display:flex; gap:6px; } .manual-row input { flex:1; min-width:0; height:30px; padding:0 8px; border:1px solid #dcdce0; border-radius:8px; font:12.5px/1 ui-monospace,monospace; }
 .manual-row button { height:30px; padding:0 12px; border:1px solid #dcdce0; border-radius:8px; background:#fff; font-weight:600; }
 .manual-row button:disabled { opacity:.45; } .manual-error { margin:4px 0 0; font-size:12px; color:#b3261e; }
 .manual-note { margin:6px 0 0; font-size:12px; color:#3a3a3e; } .manual-note .link { border:0; background:none; padding:0; color:#1f48a3; text-decoration:underline; cursor:pointer; font:inherit; }
 .paper-title { font-size:15px; font-weight:700; line-height:1.36; margin:0 0 4px; overflow-wrap:anywhere; }
 .byline,.status { font-size:12px; color:#55555a; margin:4px 0 9px; }
 .raw-entry { font-size:13px; line-height:1.5; overflow-wrap:anywhere; margin:0 0 8px; }
 .status,.actions { display:flex; flex-wrap:wrap; align-items:center; gap:5px; }
 .status span { background:#f4f4f5; border-radius:5px; padding:2px 6px; }
 .actions .done { font-size:11.5px; color:#17693f; }
 .actions button:disabled { opacity:.6; cursor:default; }
 .status .saved { color:#17693f; background:#e6f4ec; } .status .provider { color:#1f48a3; background:#e8eefc; }
 .actions :is(a,button) { display:inline-flex; align-items:center; padding:0 8px; min-height:28px; border:1px solid #e6e6e8; border-radius:7px; background:#fff; color:#3a3a3e; font:600 11.5px system-ui,sans-serif; text-decoration:none; cursor:pointer; }
 .actions .primary { color:#1f48a3; background:#f3f6fe; border-color:#d7e2fa; }
 .actions :is(a,button):hover { background:#e8eefc; }
 .actions :is(a,button):focus-visible { outline:2px solid #2b59c3; outline-offset:2px; }
 dl { display:grid; grid-template-columns:max-content minmax(0,1fr); gap:6px 8px; margin-top:10px; font-size:12px; } dt { font-weight:600; } dd { margin:0; overflow-wrap:anywhere; }
</style>
