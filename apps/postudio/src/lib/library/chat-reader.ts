import { get, writable } from 'svelte/store';
import { validArxivId, type PaperSelectionAnchor, type ReaderLocation } from '../components/library/reader/reader-state';
import type { ChatPaper, PaperEvidence } from './chat-paper-context';

export const chatReader = writable<{
 paper: ChatPaper | null;
 location: ReaderLocation | null;
 panel: 'chat' | 'paper';
 excludedChat: string | null;
 selection: { chatId: string; anchor: PaperSelectionAnchor } | null;
}>({paper:null, location:null, panel:'chat', excludedChat:null, selection:null});

const TAB_KEY = 'postudio:chat-reader:v1';

type ReaderSnapshot = { paper: ChatPaper; location: ReaderLocation | null; panel: 'chat' | 'paper' };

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
  const saved = readChatReaderSnapshot(JSON.parse(storage.getItem(TAB_KEY) ?? 'null'));
  if (saved && !get(chatReader).paper) chatReader.set({ ...saved, excludedChat:null, selection:null });
 } catch { return () => {}; }
 let timer: ReturnType<typeof setTimeout> | undefined;
 const flush = () => {
  clearTimeout(timer);
  try {
   const {paper,location,panel} = get(chatReader);
   if (paper) storage.setItem(TAB_KEY, JSON.stringify({paper,location,panel}));
   else storage.removeItem(TAB_KEY);
  } catch { /* Storage can be restricted. */ }
 };
 const unsubscribe = chatReader.subscribe(() => { clearTimeout(timer); timer = setTimeout(flush, 150); });
 tab.addEventListener('pagehide', flush);
 return () => { flush(); unsubscribe(); tab.removeEventListener('pagehide', flush); };
}

export const readerEvidence = writable<(PaperEvidence & { messageId: string }) | null>(null);

export function showPaperEvidence(evidence: PaperEvidence, messageId: string) {
 showChatPaper(evidence);
 readerEvidence.set({ ...evidence, messageId });
}

export function showChatPaper(paper: ChatPaper, panel: 'chat' | 'paper' = 'paper', location?: ReaderLocation | null) {
 readerEvidence.set(null);
 chatReader.update(state => state.paper?.arxivId === paper.arxivId
  ? { ...state, paper, panel, location: location ?? state.location }
  : { paper, location: location ?? null, panel, excludedChat:null, selection:null });
}
export function closeChatPaper() {
 readerEvidence.set(null);
 chatReader.set({paper:null, location:null, panel:'chat', excludedChat:null, selection:null});
}
export function trackChatPaper(location: ReaderLocation) {
 chatReader.update(state => state.paper?.arxivId === location.arxivId ? { ...state, location } : state);
}
export function moveChatReaderToChat() {
 readerEvidence.set(null);
 chatReader.update(state => ({...state, panel:'chat', selection:null, excludedChat:null}));
}
