import { get, writable } from 'svelte/store';
import { validArxivId, type PaperSelectionAnchor, type ReaderLocation } from '../components/library/reader/reader-state';
import type { BodyEvidence, ChatPaper, PageEvidence, PaperEvidence } from './chat-paper-context';

export type DetailResource = { kind:'file'; title:string; text:string } | { kind:'image'; title:string; url:string };
export const chatSection = writable<'chat' | 'resources'>('chat');
export const chatReader = writable<{
 tabs: PaperTab[];
 resource: DetailResource | null;
 paper: ChatPaper | null;
 location: ReaderLocation | null;
 panel: 'chat' | 'paper';
 excludedChat: string | null;
 selection: { chatId: string; anchor: PaperSelectionAnchor } | null;
}>({tabs:[], resource:null, paper:null, location:null, panel:'chat', excludedChat:null, selection:null});

const TAB_KEY = 'postudio:chat-reader:v1';

type ReaderSnapshot = { paper: ChatPaper; location: ReaderLocation | null; panel: 'chat' | 'paper' };
type PaperTab = Pick<ReaderSnapshot, 'paper' | 'location'>;
const MAX_TABS = 20;

export function readChatReaderSnapshot(value: unknown): ReaderSnapshot | null {
 if (!value || typeof value !== 'object') return null;
 const raw = value as { paper?: Partial<ChatPaper>; location?: Partial<ReaderLocation>; panel?: unknown };
 const paper = raw.paper;
 if (!paper || typeof paper.arxivId !== 'string' || !validArxivId(paper.arxivId) || typeof paper.title !== 'string' || !paper.title.trim() || paper.title.length > 1000) return null;
 const p = raw.location;
 let location: ReaderLocation | null = null;
 if (p?.arxivId === paper.arxivId && typeof p.pdfFingerprint === 'string' && /^[a-f0-9]{8,128}$/i.test(p.pdfFingerprint)
  && typeof p.page === 'number' && Number.isSafeInteger(p.page) && p.page >= 1 && p.page <= 100000
  && typeof p.zoom === 'number' && Number.isFinite(p.zoom) && p.zoom >= 0.5 && p.zoom <= 3
  && typeof p.scrollTop === 'number' && Number.isFinite(p.scrollTop) && p.scrollTop >= 0 && p.scrollTop <= 100000) {
  location = { arxivId:paper.arxivId, pdfFingerprint:p.pdfFingerprint, page:p.page, zoom:p.zoom, scrollTop:p.scrollTop,
   ...(p.layout === 'one' || p.layout === 'two' ? {layout:p.layout} : {}),
   ...(typeof p.fit === 'boolean' ? {fit:p.fit} : {}),
   ...(typeof p.scrollRatio === 'number' && p.scrollRatio >= 0 && p.scrollRatio <= 1 ? {scrollRatio:p.scrollRatio} : {}),
  };
 }
 return { paper:{arxivId:paper.arxivId,title:paper.title}, panel:raw.panel === 'paper' ? 'paper' : 'chat', location };
}

/** Store only view state in this browser tab. No draft evidence, quotes or PDF bytes. */
export function persistChatReader(tab: Window): () => void {
 let storage: Storage;
 try {
  storage = tab.sessionStorage;
  const raw = JSON.parse(storage.getItem(TAB_KEY) ?? 'null');
  const saved = readChatReaderSnapshot(raw);
  if (saved && !get(chatReader).paper) {
   const seen = new Map<string,PaperTab>();
   if (Array.isArray(raw?.tabs)) for (const item of raw.tabs.slice(0,MAX_TABS)) {
    const tab = readChatReaderSnapshot(item);
    if (tab && !seen.has(tab.paper.arxivId)) seen.set(tab.paper.arxivId, {paper:tab.paper,location:tab.location});
   }
   seen.set(saved.paper.arxivId,{paper:saved.paper,location:saved.location});
   chatReader.set({ ...saved, tabs:[...seen.values()], resource:null, excludedChat:null, selection:null });
  }
 } catch { return () => {}; }
 let timer: ReturnType<typeof setTimeout> | undefined;
 const flush = () => {
  clearTimeout(timer);
  try {
   const {paper,location,panel,tabs,resource} = get(chatReader);
   if (paper) storage.setItem(TAB_KEY, JSON.stringify({paper,location,panel:resource ? 'chat' : panel,tabs}));
   else storage.removeItem(TAB_KEY);
  } catch { /* Storage can be restricted. */ }
 };
 const unsubscribe = chatReader.subscribe(() => { clearTimeout(timer); timer = setTimeout(flush, 150); });
 tab.addEventListener('pagehide', flush);
 return () => { flush(); unsubscribe(); tab.removeEventListener('pagehide', flush); };
}

export type ReaderEvidence = PaperEvidence & { messageId: string; kind: 'evidence' | 'selection' | 'body' | 'page'; number: number; sha256?:string; sourceArxivId?:string };
export const readerEvidence = writable<ReaderEvidence | null>(null);

export function showPaperEvidence(evidence: PaperEvidence, messageId: string, kind: ReaderEvidence['kind'] = 'evidence', number = 1) {
 const state = get(chatReader);
 const same = state.tabs.filter(tab => workId(tab.paper.arxivId) === workId(evidence.arxivId));
 const compatible = kind === 'body' && !isVersioned(evidence.arxivId)
  ? same.find(tab => tab.paper.arxivId === state.paper?.arxivId) ?? (same.length === 1 ? same[0] : undefined)
  : same.find(tab => tab.location?.pdfFingerprint === evidence.fingerprint);
 const target = compatible?.paper ?? state.tabs.find(tab => tab.paper.arxivId === evidence.arxivId)?.paper ?? evidence;
 showChatPaper(target);
 readerEvidence.set({...evidence,arxivId:target.arxivId,messageId,kind,number});
}

const workId = (id:string) => id.replace(/v[1-9]\d*$/,'');
const isVersioned = (id:string) => workId(id) !== id;
export function showPageEvidence(evidence: PageEvidence, messageId: string, number:number) {
 const {paper,tabs} = get(chatReader);
 const compatible = tabs.filter(tab => workId(tab.paper.arxivId) === workId(evidence.arxivId) && (!isVersioned(tab.paper.arxivId) || !isVersioned(evidence.arxivId)));
 const target = tabs.find(tab => tab.paper.arxivId === evidence.arxivId)?.paper
  ?? compatible.find(tab => tab.paper.arxivId === paper?.arxivId)?.paper
  ?? (compatible.length === 1 ? compatible[0].paper : {arxivId:evidence.arxivId,title:`arXiv ${evidence.arxivId}`});
 showChatPaper(target);
 readerEvidence.set({...evidence,arxivId:target.arxivId,sourceArxivId:evidence.arxivId,title:target.title,quote:evidence.quote ?? '',fingerprint:'',kind:'page',messageId,number});
}

/** A same-work alias is only accepted after byte verification. Try the explicit source once. */
export function retryPageEvidenceSource(viewId:string, sha256:string) {
 const current = get(readerEvidence);
 if (current?.kind !== 'page' || current.arxivId !== viewId || current.sha256 !== sha256 || !current.sourceArxivId || current.arxivId === current.sourceArxivId) return;
 const arxivId = current.sourceArxivId;
 showChatPaper({arxivId,title:current.title});
 readerEvidence.set({...current,arxivId});
}

export function showBodyEvidence(evidence: BodyEvidence, messageId: string, number: number) {
 showPaperEvidence({ ...evidence, page:0, fingerprint:'' }, messageId, 'body', number);
}

export function showChatPaperReference(paper:ChatPaper) {
 const state = get(chatReader);
 const same = state.tabs.filter(tab => workId(tab.paper.arxivId) === workId(paper.arxivId));
 const exact = same.find(tab => tab.paper.arxivId === paper.arxivId);
 // An unversioned link does not require a separate tab when this work is already open.
 const reusable = exact ?? (!isVersioned(paper.arxivId) ? same.find(tab => tab.paper.arxivId === state.paper?.arxivId) ?? (same.length === 1 ? same[0] : undefined) : undefined);
 showChatPaper(reusable?.paper ?? paper);
}

export function showChatPaper(paper: ChatPaper, panel: 'chat' | 'paper' = 'paper', location?: ReaderLocation | null) {
 readerEvidence.set(null);
 chatReader.update(state => {
  const index = state.tabs.findIndex(tab => tab.paper.arxivId === paper.arxivId);
  const previous = state.tabs[index];
  if (previous && /^arxiv\s/i.test(paper.title) && !/^arxiv\s/i.test(previous.paper.title)) paper = previous.paper;
  const tab = {paper,location:location ?? previous?.location ?? null};
  const tabs = index < 0 ? [...state.tabs.slice(1-MAX_TABS),tab] : state.tabs.map((item,i) => i === index ? tab : item);
  return {...state,...tab,tabs,resource:null,panel,...(state.paper?.arxivId !== paper.arxivId ? {excludedChat:null,selection:null} : {})};
 });
}
/** A request to show a page of an open paper, e.g. from "12쪽" in an answer. The reader applies it once its PDF is ready. */
export const readerJump = writable<{ arxivId: string; page: number; nonce: number } | null>(null);
export function jumpChatPaperPage(page: number) {
 const paper = get(chatReader).paper;
 if (!paper || !Number.isSafeInteger(page) || page < 1) return;
 showChatPaper(paper, 'paper');
 readerJump.set({ arxivId: paper.arxivId, page, nonce: Date.now() });
}
export function closeChatPaper(id?: string) {
 const current = get(chatReader);
 const key = id ?? current.paper?.arxivId;
 if (!key) return;
 if (current.paper?.arxivId === key && !current.resource) readerEvidence.set(null);
 chatReader.update(state => {
  const index = state.tabs.findIndex(tab => tab.paper.arxivId === key);
  if (index < 0) return state;
  const tabs = state.tabs.filter(tab => tab.paper.arxivId !== key);
  if (state.paper?.arxivId !== key) return {...state,tabs};
  const next = tabs[Math.min(index,tabs.length-1)];
  return {...state,tabs,paper:next?.paper ?? null,location:next?.location ?? null,panel:next || state.resource ? state.panel : 'chat',excludedChat:null,selection:null};
 });
}
export function trackChatPaper(location: ReaderLocation) {
 chatReader.update(state => ({...state,
  location:state.paper?.arxivId === location.arxivId ? location : state.location,
  tabs:state.tabs.map(tab => tab.paper.arxivId === location.arxivId ? {...tab,location} : tab),
 }));
}
export function showChatResource(resource: DetailResource) {
 readerEvidence.set(null);
 chatReader.update(state => ({...state,resource,panel:'paper',selection:null}));
}
export function closeChatResource() {
 chatReader.update(state => ({...state,resource:null,panel:state.paper ? state.panel : 'chat'}));
}
export function moveChatReaderToChat() {
 readerEvidence.set(null);
 chatSection.set('chat');
 chatReader.update(state => ({...state, resource:null, panel:'chat', selection:null, excludedChat:null}));
}
