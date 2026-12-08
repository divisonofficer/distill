<script lang="ts">
import { page } from '$app/state';
import { afterNavigate } from '$app/navigation';
import { onMount, tick } from 'svelte';
import { loadChatFleet, type ChatAccountRoute, type ChatFleet } from '$lib/chat-fleet';
import { isNearBottom } from '$lib/task-history-scroll';
import { getJson, postJson } from '$lib/api';
import {
advanceChatParentIfUnchanged,
beginChatOperation,
bindChatOperationMessage,
cancelChatComposerMode,
chatAncestry,
chatComposerModeStore,
chatBusyStore,
chatChildren,
chatDisplayTitle,
chatHistoryPath,
chatDraftStore,
chatTitleOverrides,
chatMessagePreview,
chatOperationKey,
chatOperationStore,
chatRoots,
classifyCompletionFailure,
clearChatDraftIfUnchanged,
clearChatTextFilesIfUnchanged,
chatTextFilesStore,
getChatTextFiles,
setChatTextFiles,
finishChatOperation,
getChatOperation,
rememberChatCompletion,
readChatCompletion,
forgetChatCompletion,
finishChatComposerMode,
getChatComposerMode,
getChatDraftSnapshot,
mergeChatHistory,
parseChatCapabilities,
parseChatHistory,
parseCreatedChat,
parseCompletedMessage,
parseSavedMessage,
canSaveChatTextFiles,
savedTextFilesMatch,
restoreChatParent,
setChatDraft,
setChatParent,
setChatTitleOverride,
startChatEdit,
startChatFork,
startChatProgressPolling,
updateChatOperation,
type ChatCapabilities,
type ChatHistory,
type ChatMessage,
type ChatOperation
} from '$lib/chats';
import Icon from '$lib/components/Icon.svelte';
import AttachmentPreview from '$lib/components/AttachmentPreview.svelte';
import { readChatTextFiles, CHAT_ATTACHMENT_HELP } from '$lib/chat-attachments';
import type { TextFileIn } from '$lib/types';
import HistorySkeleton from '$lib/components/HistorySkeleton.svelte';
import Markdown from '$lib/components/Markdown.svelte';
import StreamingMarkdown from '$lib/components/StreamingMarkdown.svelte';
import ChatProjectChip from '$lib/components/projects/ChatProjectChip.svelte';
import ProjectProposals from '$lib/components/projects/ProjectProposals.svelte';
import { splitProjectProposals } from '$lib/project-proposals';
import { flushChatLink } from '$lib/project-tickets';
import ChatToolActivity from '$lib/components/ChatToolActivity.svelte';
import { splitChatActivity, splitLiveChatProgress } from '$lib/chat-activity';
import ChatPaperReference from '$lib/components/library/reader/ChatPaperReference.svelte';
import PaperReferenceScope from '$lib/components/library/reader/PaperReferenceScope.svelte';
import { chatPaperAttachment, selectedPaperEvidence, splitChatAttachments, splitBodyEvidence, splitPageEvidence, splitPaperEvidence, withInlinePaperEvidence } from '$lib/library/chat-paper-context';
import ChatResources from '$lib/components/library/ChatResources.svelte';
import { chatReader, chatSection, jumpChatPaperPage, readerEvidence, showBodyEvidence, showChatPaperReference, showPageEvidence, showPaperEvidence } from '$lib/library/chat-reader';
import ModelSelect from '$lib/components/ModelSelect.svelte';
import SpeechDictation from '$lib/components/SpeechDictation.svelte';
import { appendDictationText, stopActiveSpeechDictation } from '$lib/speech-dictation.js';
import { ui } from '$lib/ui.svelte';

let activeChatId = $state<string>(page.params.id ?? '');
let history = $state.raw<ChatHistory | null>(null);
let selectedLeafId = $state('');
let draft = $state('');
const activePaper = $derived($chatReader.resource ? null : $chatReader.paper);
const paperContext = $derived($chatReader.excludedChat !== activeChatId);
const paperSelection = $derived($chatReader.selection?.chatId === activeChatId ? $chatReader.selection.anchor : null);
function openChatPaper(source: { title: string }, arxivId: string) {
 showChatPaperReference({ arxivId, title: source.title });
}
function togglePaperContext() {
 chatReader.update(state => ({ ...state, excludedChat: paperContext ? activeChatId : null, selection: paperContext ? null : state.selection }));
}
let modelId = $state('');
let highlightedCitation = $state<{ messageId: string; number: number } | null>(null);
let citationTimer: ReturnType<typeof setTimeout> | undefined;

async function jumpToCitation(messageId: string, number: number) {
window.clearTimeout(citationTimer);
highlightedCitation = { messageId, number };
await tick();
const card = document.getElementById(`${messageId}-source-${number}`);
card?.focus({ preventScroll: true });
card?.scrollIntoView({ behavior: window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth', block: 'nearest' });
citationTimer = setTimeout(() => { highlightedCitation = null; }, 2000);
}

async function copyAnswer(text: string) {
try { await navigator.clipboard.writeText(text); ui.notify('답변을 복사했어요.'); }
catch { ui.notify('답변을 복사하지 못했어요.', 'error'); }
}
let fleet = $state.raw<ChatFleet>({ accounts: [], models: [], preferred: '', unreachable: 0 });
let fleetLoading = $state(true);
let selectedAccount = $state('');
let refreshingFleet = false;
const modelAccounts = $derived(fleet.accounts.filter((account) => account.models.some((model) => model.modelId === modelId)));
const chatAccount = $derived(selectedAccount ? modelAccounts.find((account) => account.key === selectedAccount) : modelAccounts[0]);

async function refreshChatFleet() {
if (refreshingFleet) return;
refreshingFleet = true;
try {
const next = await loadChatFleet(window.location.origin);
fleet = next;
if (!modelId) modelId = next.preferred;
} finally {
refreshingFleet = false;
fleetLoading = false;
}
}

function routeForSend(): ChatAccountRoute | undefined {
return chatAccount ? { accountId: chatAccount.accountId, ...(chatAccount.peerNodeId ? { peerNodeId: chatAccount.peerNodeId } : {}) } : undefined;
}
let capabilities = $state<ChatCapabilities | null>(null);
let capabilityLoading = $state(true);
let capabilityError = $state('');
let loading = $state(true);
let notFound = $state(false);
let historyError = $state('');
let saveError = $state('');
let titleEditing = $state(false);
let titleDraft = $state('');
let titleSaving = $state(false);
let titleError = $state('');
let titleInput = $state<HTMLInputElement>();
let composerMenu = $state<HTMLDivElement>();
let actionMenu = $state<HTMLDivElement>();
let composerTrigger = $state<HTMLButtonElement>();
let fileInput = $state<HTMLInputElement>();
let textFiles = $state<TextFileIn[]>([]);
let readingFiles = $state(false);
let fileError = $state('');
let fileReadToken = 0;
let actionTrigger = $state<HTMLButtonElement>();
let composerMenuOpen = $state(false);
let actionMenuOpen = $state(false);
let requestId = 0;
let messageScroller = $state<HTMLDivElement>();
let messageContent = $state<HTMLDivElement>();
let olderCursor = $state<string | null>(null);
let hasOlderMessages = $state(false);
let olderLoading = $state(false);
let olderError = $state('');
let olderRequestId = 0;
let newestPageFingerprint = '';
let followLatest = $state(true);
let unreadAnswers = $state(0);
let dragDepth = $state(0);
let offline = $state(false);
let connectionFailures = $state(0);
let retrySeconds = $state(0);
let checkingConnection = $state(false);
let connectionNotice = $state(false);
let connectionTimer: ReturnType<typeof setTimeout> | undefined;
let connectionNoticeTimer: ReturnType<typeof setTimeout> | undefined;
const readOnlyConnection = $derived(offline || connectionFailures > 0 || checkingConnection);
const retryDelays = [1, 2, 4, 8, 15];

function clearConnectionRetry() {
window.clearTimeout(connectionTimer);
retrySeconds = 0;
}
function historyConnectionFailed() {
connectionFailures++;
if (connectionFailures === 1) connectionNoticeTimer = setTimeout(() => { connectionNotice = true; }, 2000);
clearConnectionRetry();
if (offline || connectionFailures >= 5) return;
retrySeconds = retryDelays[connectionFailures - 1];
function countdown() {
connectionTimer = setTimeout(() => {
retrySeconds--;
if (retrySeconds > 0) countdown();
else void checkConnection();
}, 1000);
}
countdown();
}
async function checkConnection() {
if (checkingConnection || offline) return;
clearConnectionRetry();
checkingConnection = true;
try { await refreshHistory(activeChatId, false); }
finally { checkingConnection = false; }
}
function onOffline() { offline = true; connectionNotice = true; clearConnectionRetry(); }
function onOnline() { offline = false; void checkConnection(); }
function handleHistoryScroll() {
if (!messageScroller) return;
followLatest = messageScroller.scrollHeight - messageScroller.clientHeight - messageScroller.scrollTop <= 160;
if (followLatest) unreadAnswers = 0;
if (messageScroller.scrollTop < 300 && hasOlderMessages && !olderLoading && !olderError) void loadOlderHistory();
}
function handleDragEnter(event: DragEvent) {
if (!event.dataTransfer?.types.includes('Files')) return;
event.preventDefault(); dragDepth++;
}
function handleDragOver(event: DragEvent) {
if (!event.dataTransfer?.types.includes('Files')) return;
event.preventDefault();
event.dataTransfer.dropEffect = capabilities?.textAttachments?.supported && !saving && !readingFiles ? 'copy' : 'none';
}
function handleDragLeave(event: DragEvent) {
if (event.dataTransfer?.types.includes('Files')) dragDepth = Math.max(0, dragDepth - 1);
}
function handleDrop(event: DragEvent) {
if (!event.dataTransfer?.types.includes('Files')) return;
event.preventDefault(); dragDepth = 0;
void addChatFiles(Array.from(event.dataTransfer.files));
}
function handlePaste(event: ClipboardEvent) {
if (!event.clipboardData?.files.length) return;
event.preventDefault();
void addChatFiles(Array.from(event.clipboardData.files));
}

async function scrollToLatest(id: string, force = false) {
if (id !== activeChatId || (!force && !followLatest)) return;
if (force) { followLatest = true; unreadAnswers = 0; }
await tick();
if (id === activeChatId && followLatest && messageScroller) messageScroller.scrollTop = messageScroller.scrollHeight;
}

$effect(() => {
const content = messageContent;
if (!content) return;
const observer = new ResizeObserver(() => { void scrollToLatest(activeChatId); });
observer.observe(content);
return () => observer.disconnect();
});
let entranceTimer: ReturnType<typeof setTimeout> | undefined;
let enteringMessageId = $state('');
let unsubscribeDraft = () => {};
let unsubscribeTextFiles = () => {};
const textFileKeys = new WeakMap<TextFileIn, number>();
let nextTextFileKey = 0;
function textFileKey(file: TextFileIn): number { let key = textFileKeys.get(file); if (key === undefined) { key = ++nextTextFileKey; textFileKeys.set(file, key); } return key; }
const composerMode = $derived($chatComposerModeStore[activeChatId]);
const ancestry = $derived(history ? chatAncestry(history.messages, composerMode?.kind === 'edit' ? composerMode.messageId : selectedLeafId) : []);
const roots = $derived(history ? chatRoots(history.messages) : []);
const selectedParentMissing = $derived(Boolean(selectedLeafId && !history?.messages.some((message) => message.messageId === selectedLeafId)));
const saving = $derived($chatBusyStore[activeChatId] ?? false);
const completionConfigured = $derived(capabilities?.completion.configured === true);

async function refreshCapabilities() {
capabilityLoading = true;
capabilityError = '';
try {
capabilities = parseChatCapabilities(await getJson<unknown>('/api/chats/capabilities'));
} catch (cause) {
capabilities = null;
capabilityError = cause instanceof Error ? cause.message : '알 수 없는 오류';
} finally {
capabilityLoading = false;
}
}

function pageFingerprint(page: ChatHistory): string {
return JSON.stringify([page.hasMore, page.nextCursor, page.messages.map((message) => [message.messageId, message.parentId, message.author, message.seq, message.text, message.model])]);
}

async function refreshHistory(id: string, restartTraversal = true) {
if (!id) return;
const request = ++requestId;
olderRequestId++;
olderLoading = false;
if (history?.chatId !== id) loading = true;
try {
const next = parseChatHistory(await getJson<unknown>(chatHistoryPath(id)));
if (request !== requestId || id !== activeChatId) return;
if (!followLatest && history) unreadAnswers += next.messages.filter((message) => message.role === 'assistant' && !history!.messages.some((old) => old.messageId === message.messageId)).length;
history = mergeChatHistory(history, next);
clearConnectionRetry();
window.clearTimeout(connectionNoticeTimer);
connectionFailures = 0;
connectionNotice = false;
for (const message of next.messages) {
if (message.role !== 'assistant' || !message.parentId) continue;
const operation = getChatOperation(id, message.parentId);
if (!operation || !['unknown', 'pending', 'observing'].includes(operation.status) || (operation.modelId && message.model !== operation.modelId)) continue;
forgetChatCompletion(id, message.parentId);
advanceChatParentIfUnchanged(id, message.parentId, message.messageId);
updateChatOperation(id, message.parentId, { status: 'completed', error: undefined, progress: undefined });
}
const nextFingerprint = pageFingerprint(next);
if (restartTraversal || !newestPageFingerprint || nextFingerprint !== newestPageFingerprint) {
olderCursor = next.nextCursor;
hasOlderMessages = next.hasMore;
}
newestPageFingerprint = nextFingerprint;
olderError = '';
loading = false;
notFound = false;
historyError = '';
selectedLeafId = restoreChatParent(id, history.messages);
void recoverChatCompletion(id, history);
void scrollToLatest(id);
} catch (cause) {
if (request !== requestId || id !== activeChatId) return;
loading = false;
const detail = cause instanceof Error ? cause.message : '알 수 없는 오류';
if (/: 404(?:\s|$)/.test(detail)) {
history = null;
notFound = true;
historyError = '';
} else {
historyError = `채팅 기록을 불러오지 못했습니다. ${detail}`;
historyConnectionFailed();
}
}
}

function refreshCurrent() {
void refreshHistory(activeChatId);
}

let activeMenu: 'composer' | 'actions' | null = null;
let menuPositionCleanup: (() => void) | undefined;
function placeMenu(menu: HTMLDivElement, trigger: HTMLButtonElement) {
const rect = trigger.getBoundingClientRect();
const gap = 8;
const width = menu.getBoundingClientRect().width;
const height = menu.getBoundingClientRect().height;
menu.style.left = `${Math.max(12, Math.min(rect.left, window.innerWidth - width - 12))}px`;
menu.style.top = `${Math.max(12, rect.top - height - gap)}px`;
}
function stopMenuPositionTracking() {
menuPositionCleanup?.(); menuPositionCleanup = undefined;
}
function closeMenu(which: 'composer' | 'actions', restore = false) {
const menu = which === 'composer' ? composerMenu : actionMenu;
menu?.hidePopover();
if (activeMenu === which) { activeMenu = null; stopMenuPositionTracking(); }
if (restore) (which === 'composer' ? composerTrigger : actionTrigger)?.focus();
}
function handleMenuToggle(which: 'composer' | 'actions', event: ToggleEvent) {
const menu = which === 'composer' ? composerMenu : actionMenu;
const isOpen = event.newState === 'open';
if (which === 'composer') composerMenuOpen = isOpen;
else actionMenuOpen = isOpen;
if (!isOpen) {
if (activeMenu === which) { activeMenu = null; stopMenuPositionTracking(); }
return;
}
stopMenuPositionTracking();
activeMenu = which;
const trigger = which === 'composer' ? composerTrigger : actionTrigger;
if (!menu || !trigger) return;
menu.style.margin = '0'; menu.style.inset = 'auto';
placeMenu(menu, trigger);
if (which === 'actions') menu.querySelector<HTMLButtonElement>('button:not(:disabled)')?.focus();
const reposition = () => { if (activeMenu === which) placeMenu(menu, trigger); };
window.addEventListener('resize', reposition);
window.addEventListener('scroll', reposition, true);
menuPositionCleanup = () => { window.removeEventListener('resize', reposition); window.removeEventListener('scroll', reposition, true); };
}
function handleMenuKeydown(event: KeyboardEvent, which: 'composer' | 'actions') {
if (event.key === 'Escape') { event.preventDefault(); closeMenu(which, true); return; }
if (which !== 'actions') return;
const menu = actionMenu; if (!menu) return;
const items = [...menu.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')];
const index = items.indexOf(document.activeElement as HTMLButtonElement);
let next = index;
if (event.key === 'ArrowDown') next = (index + 1) % items.length;
else if (event.key === 'ArrowUp') next = (index - 1 + items.length) % items.length;
else if (event.key === 'Home') next = 0;
else if (event.key === 'End') next = items.length - 1;
else return;
event.preventDefault(); items[next]?.focus();
}

function beginTitleEdit() {
if (!history || titleSaving) return;
titleDraft = history.title;
titleError = '';
titleEditing = true;
void tick().then(() => titleInput?.focus());
}

function cancelTitleEdit() {
if (titleSaving) return;
titleEditing = false;
titleError = '';
titleDraft = history?.title ?? '';
}

function handleTitleKeydown(event: KeyboardEvent) {
if (event.isComposing || event.keyCode === 229) return;
if (event.key === 'Enter') {
event.preventDefault();
void saveChatTitle();
} else if (event.key === 'Escape') {
event.preventDefault();
cancelTitleEdit();
}
}

async function saveChatTitle() {
if (readOnlyConnection) { titleError = '연결 확인 후 제목을 저장할 수 있어요.'; return; }
const id = activeChatId;
if (!history || history.chatId !== id || titleSaving) return;
const title = titleDraft.trim();
if (!title) {
titleError = '제목을 입력하세요.';
return;
}
if (new TextEncoder().encode(title).length > 300) {
titleError = '제목은 300 UTF-8 바이트 이하여야 합니다.';
return;
}
titleSaving = true;
titleError = '';
try {
const saved = parseCreatedChat(await postJson<unknown>(`/api/chats/${encodeURIComponent(id)}/title`, { title }));
if (saved.chatId !== id) throw new Error('저장한 채팅 제목이 일치하지 않습니다.');
setChatTitleOverride(id, saved.title);
if (activeChatId !== id || history?.chatId !== id) return;
history = { ...history, title: saved.title };
titleDraft = saved.title;
titleEditing = false;
ui.notify('채팅 제목을 저장했습니다.');
} catch (cause) {
if (activeChatId === id) {
titleError = cause instanceof Error ? cause.message : '제목을 저장하지 못했습니다.';
ui.notify('채팅 제목을 저장하지 못했습니다.', 'error');
}
} finally {
if (activeChatId === id) titleSaving = false;
}
}

async function loadOlderHistory() {
const id = activeChatId;
const cursor = olderCursor;
const scroller = messageScroller;
if (!id || !cursor || !history || history.chatId !== id || olderLoading) return;
const request = ++olderRequestId;
const beforeHeight = scroller?.scrollHeight ?? 0;
const beforeTop = scroller?.scrollTop ?? 0;
followLatest = false;
olderLoading = true;
olderError = '';
try {
const older = parseChatHistory(await getJson<unknown>(chatHistoryPath(id, cursor)));
if (request !== olderRequestId || id !== activeChatId || cursor !== olderCursor) return;
history = mergeChatHistory(history, older);
olderCursor = older.nextCursor;
hasOlderMessages = older.hasMore;
selectedLeafId = restoreChatParent(id, history.messages);
await tick();
if (id === activeChatId && messageScroller) {
messageScroller.scrollTop = beforeTop + (messageScroller.scrollHeight - beforeHeight);
followLatest = isNearBottom(messageScroller);
}
} catch (cause) {
if (request !== olderRequestId || id !== activeChatId || cursor !== olderCursor) return;
const detail = cause instanceof Error ? cause.message : '알 수 없는 오류';
olderError = `이전 기록을 불러오지 못했습니다. ${detail}`;
} finally {
if (request === olderRequestId && id === activeChatId) olderLoading = false;
}
}

function watchDraft(chatId: string) {
unsubscribeDraft();
unsubscribeTextFiles();
fileReadToken++; readingFiles = false;
if (!chatId) return;
unsubscribeDraft = chatDraftStore(chatId).subscribe((value) => (draft = value));
unsubscribeTextFiles = chatTextFilesStore(chatId).subscribe((value) => (textFiles = value));
}

function afterRouteNavigation() {
if (activeMenu) closeMenu(activeMenu);
const nextId = page.params.id ?? '';
if (nextId !== activeChatId) {
stopActiveSpeechDictation();
if (entranceTimer !== undefined) window.clearTimeout(entranceTimer);
entranceTimer = undefined;
enteringMessageId = '';
requestId++;
olderRequestId++;
activeChatId = nextId;
followLatest = true;
history = null;
selectedLeafId = '';
olderCursor = null;
hasOlderMessages = false;
newestPageFingerprint = '';
olderLoading = false;
olderError = '';
loading = true;
notFound = false;
historyError = '';
saveError = '';
titleEditing = false;
titleError = '';
titleDraft = '';
watchDraft(nextId);
fileError = ''; dragDepth = 0; unreadAnswers = 0;
clearConnectionRetry(); window.clearTimeout(connectionNoticeTimer);
connectionFailures = 0; connectionNotice = false;
selectedLeafId = '';
}
void refreshHistory(nextId);
}

afterNavigate(afterRouteNavigation);
onMount(() => {
watchDraft(activeChatId);
void refreshCapabilities();
void refreshChatFleet();
offline = !navigator.onLine;
const timer = window.setInterval(() => { if (!offline && !connectionFailures && !checkingConnection) void refreshHistory(activeChatId, false); }, 15000);
const fleetTimer = window.setInterval(() => void refreshChatFleet(), 30000);
return () => {
stopActiveSpeechDictation();
window.clearInterval(timer);
window.clearInterval(fleetTimer);
clearConnectionRetry();
window.clearTimeout(connectionNoticeTimer);
window.clearTimeout(citationTimer);
if (entranceTimer !== undefined) window.clearTimeout(entranceTimer);
if (activeMenu) closeMenu(activeMenu);
stopMenuPositionTracking();
unsubscribeDraft();
unsubscribeTextFiles();
fileReadToken++; readingFiles = false;
};
});

function updateDraft(event: Event) {
draft = (event.currentTarget as HTMLTextAreaElement).value;
setChatDraft(activeChatId, draft);
saveError = '';
}

let voicePreview = $state('');

function appendDictation(sentence: string) {
draft = appendDictationText(draft, sentence);
setChatDraft(activeChatId, draft);
saveError = '';
}

function chooseParent(messageId: string) {
selectedLeafId = messageId;
setChatParent(activeChatId, messageId);
}

function clearParent() {
selectedLeafId = '';
setChatParent(activeChatId, null);
}

async function focusComposer(id: string) {
await tick();
if (activeChatId === id) document.getElementById('chat-message')?.focus();
}

function forkFromMessage(message: ChatMessage) {
const id = activeChatId;
const mode = startChatFork(id, message.messageId, selectedLeafId || null);
selectedLeafId = mode.parentId ?? '';
void focusComposer(id);
}

function editMessage(message: ChatMessage) {
if (message.parentId && !history?.messages.some((candidate) => candidate.messageId === message.parentId)) return;
const id = activeChatId;
const mode = startChatEdit(id, message, selectedLeafId || null);
selectedLeafId = mode.parentId ?? '';
void tick().then(() => document.getElementById('chat-edit-text')?.focus());
}

function cancelComposerMode() {
const mode = cancelChatComposerMode(activeChatId);
if (mode) {
selectedLeafId = mode.previousParentId ?? '';
if (mode.kind === 'edit') void tick().then(() => document.getElementById(`chat-edit-${mode.messageId}`)?.focus());
}
}

function cancelInlineEdit() {
if (saving) return;
cancelComposerMode();
}

function onInlineEditKeydown(event: KeyboardEvent) {
if (event.key === 'Escape') { event.preventDefault(); cancelInlineEdit(); }
}

function selectBranch(message: ChatMessage) {
selectedLeafId = message.messageId;
setChatParent(activeChatId, message.messageId);
}

function moveSibling(messages: ChatMessage[], selectedId: string | undefined, delta: number) {
if (messages.length < 2) return;
const current = messages.findIndex((message) => message.messageId === selectedId);
const next = current < 0 ? (delta > 0 ? 0 : messages.length - 1) : (current + delta + messages.length) % messages.length;
selectBranch(messages[next]);
}

function applyHistoryRecord(id: string, next: ChatHistory) {
if (id !== activeChatId || next.chatId !== id) return;
olderRequestId++;
olderLoading = false;
history = mergeChatHistory(history, next);
olderCursor = next.nextCursor;
hasOlderMessages = next.hasMore;
newestPageFingerprint = pageFingerprint(next);
olderError = '';
loading = false;
notFound = false;
historyError = '';
selectedLeafId = restoreChatParent(id, history.messages);
}

function appendMessage(id: string, message: ChatMessage) {
if (id !== activeChatId || history?.chatId !== id) return;
const isNew = !history.messages.some((current) => current.messageId === message.messageId);
const messages = [...history.messages.filter((current) => current.messageId !== message.messageId), message];
history = { ...history, messages };
selectedLeafId = restoreChatParent(id, messages);
if (isNew) {
enteringMessageId = message.messageId;
if (entranceTimer !== undefined) window.clearTimeout(entranceTimer);
entranceTimer = window.setTimeout(() => {
if (enteringMessageId === message.messageId) enteringMessageId = '';
}, 350);
}
}

function assistantReply(messages: ChatMessage[], userMessageId: string): ChatMessage | undefined {
return chatChildren(messages, userMessageId).find((message) => message.role === 'assistant');
}

function acceptAssistant(id: string, userMessageId: string, assistant: ChatMessage, next?: ChatHistory) {
if (id === activeChatId && !followLatest && !history?.messages.some((message) => message.messageId === assistant.messageId)) unreadAnswers++;
forgetChatCompletion(id, userMessageId);
advanceChatParentIfUnchanged(id, userMessageId, assistant.messageId);
updateChatOperation(id, userMessageId, { status: 'completed', error: undefined, progress: undefined });
if (next) applyHistoryRecord(id, next);
else appendMessage(id, assistant);
if (!next && id === activeChatId) void refreshHistory(id);
}

async function recoverChatCompletion(id: string, snapshot: ChatHistory) {
const saved = readChatCompletion(id);
if (!saved || getChatOperation(id, saved.userMessageId)) return;
const existing = snapshot.messages.find((message) => message.role === 'assistant' && message.parentId === saved.userMessageId && message.model === saved.modelId);
if (existing) {
forgetChatCompletion(id, saved.userMessageId);
advanceChatParentIfUnchanged(id, saved.userMessageId, existing.messageId);
selectedLeafId = restoreChatParent(id, snapshot.messages);
return;
}
if (!beginChatOperation(id, saved.userMessageId, saved.modelId, 'generating')) return;
const stop = startChatProgressPolling(id, saved.userMessageId, saved.modelId, (path) => getJson<unknown>(path));
try {
const observed = await pollCompletion(id, saved.userMessageId, saved.expiresAt, saved.modelId);
if (observed.message) acceptAssistant(id, saved.userMessageId, observed.message, observed.next);
else updateChatOperation(id, saved.userMessageId, { status: 'unknown', progress: undefined, error: '저장된 응답을 아직 확인하지 못했습니다. 요청을 다시 보내지 않았습니다.' });
} finally {
stop();
finishChatOperation(id);
}
}

async function pollCompletion(id: string, userMessageId: string, deadline = Date.now() + 20_000, modelId?: string): Promise<{ message?: ChatMessage; next?: ChatHistory; error?: string }> {
let lastError: string | undefined;
while (Date.now() < deadline) {
await new Promise((resolve) => window.setTimeout(resolve, 1000));
try {
const next = parseChatHistory(await getJson<unknown>(chatHistoryPath(id)));
const assistant = modelId ? next.messages.find((message) => message.role === 'assistant' && message.parentId === userMessageId && message.model === modelId) : assistantReply(next.messages, userMessageId);
if (assistant) return { message: assistant, next };
if (id === activeChatId) applyHistoryRecord(id, next);
lastError = undefined;
} catch (cause) {
lastError = cause instanceof Error ? cause.message : '알 수 없는 오류';
}
}
return { error: lastError };
}

async function requestCompletion(id: string, userMessageId: string, requestedModelId: string, route: ChatAccountRoute | undefined) {
updateChatOperation(id, userMessageId, { status: 'generating', error: undefined, progress: undefined, route });
rememberChatCompletion(id, userMessageId, requestedModelId);
const completionRequest = postJson<unknown>(
`/api/chats/${encodeURIComponent(id)}/messages/${encodeURIComponent(userMessageId)}/completion`,
{ modelId: requestedModelId, ...route },
undefined,
330_000 // The peer completion deadline is 315 seconds.
);
const stopProgressPolling = startChatProgressPolling(id, userMessageId, requestedModelId, (path) => getJson<unknown>(path));
try {
const assistant = parseCompletedMessage(await completionRequest);
stopProgressPolling();
if (assistant.parentId !== userMessageId) throw new Error('응답 메시지 부모가 올바르지 않습니다.');
acceptAssistant(id, userMessageId, assistant);
} catch (cause) {
stopProgressPolling();
const detail = cause instanceof Error ? cause.message : '알 수 없는 오류';
const disposition = classifyCompletionFailure(cause);
if (disposition === 'pending' || disposition === 'unknown') {
updateChatOperation(id, userMessageId, { status: 'observing', error: '', progress: undefined });
const observed = await pollCompletion(id, userMessageId, undefined, requestedModelId);
if (observed.message) {
acceptAssistant(id, userMessageId, observed.message, 'next' in observed ? observed.next : undefined);
} else if (getChatOperation(id, userMessageId)?.status !== 'completed') {
updateChatOperation(id, userMessageId, {
status: disposition,
error: observed.error ? `기록을 확인하지 못했습니다. ${observed.error}` : '아직 저장된 응답을 확인하지 못했습니다. 자동 재요청 없이 기록을 계속 확인합니다.'
});
}
} else {
forgetChatCompletion(id, userMessageId);
updateChatOperation(id, userMessageId, {
status: disposition,
progress: undefined,
error: detail
});
}
}
}

async function saveMessage(generate: boolean) {
if (readOnlyConnection) { saveError = '연결을 확인한 뒤 보낼 수 있어요. 입력한 내용은 이 화면에 남겨 둡니다. 자동으로 보내지 않아요.'; return; }
if (fileError) { saveError = '첨부 오류를 확인한 뒤 다시 보내 주세요.'; return; }
if (voicePreview.trim()) return;
stopActiveSpeechDictation();
const id = activeChatId;
const text = draft;
const submittedFiles = getChatTextFiles(activeChatId);
const requestedModelId = generate ? modelId : '';
const route = generate ? routeForSend() : undefined;
const submittedMode = getChatComposerMode(id);
if (!history || history.chatId !== id || saving || readingFiles) return;
const baseFiles = submittedMode?.kind === 'edit' ? (history?.messages.find((m) => m.messageId === submittedMode.messageId)?.textFiles ?? []) : submittedFiles;
if (!text.trim() && baseFiles.length === 0) return;
const context = generate && submittedMode?.kind !== 'edit' && activePaper && paperContext && capabilities?.textAttachments?.supported
 ? chatPaperAttachment(activePaper, paperSelection) : null;
const originalFiles = context ? [...baseFiles, context] : baseFiles;
if (!canSaveChatTextFiles(capabilities, capabilityError || (capabilityLoading ? 'loading' : ''), originalFiles)) { saveError = '텍스트 첨부 기능을 확인할 수 없어 파일을 저장하지 않았습니다.'; ui.notify('텍스트 첨부 기능을 확인할 수 없어 저장하지 않았습니다.', 'error'); return; }
if (originalFiles.length > 10 || originalFiles.reduce((n, f) => n + new TextEncoder().encode(f.text).byteLength, 0) > 1048576) { saveError = '첨부는 최대 10개, 전체 1 MiB까지 가능합니다.'; return; }

if (submittedMode?.kind === 'edit' && submittedMode.parentId && !history.messages.some((message) => message.messageId === submittedMode.parentId)) {
saveError = '선택한 부모 메시지를 불러온 뒤 저장할 수 있습니다. 이전 기록을 불러오세요.';
return;
}
if (selectedParentMissing && submittedMode?.kind !== 'edit') {
saveError = '선택한 부모 메시지를 불러온 뒤 저장할 수 있습니다. 이전 기록을 불러오세요.';
return;
}
if (generate && (!completionConfigured || !requestedModelId || !route)) return;
const parentId = submittedMode?.kind === 'edit' ? submittedMode.parentId : selectedLeafId || null;
const submittedDraft = getChatDraftSnapshot(id);
if (!beginChatOperation(id, null, requestedModelId, 'saving')) return;
saveError = '';
try {
let saved: ChatMessage;
try {
saved = parseSavedMessage(await postJson<unknown>(`/api/chats/${encodeURIComponent(id)}/messages`, { text, parentId, ...(originalFiles.length ? { textFiles: originalFiles } : {}) }));
// A chat started from a ticket is bound to its project and ticket when the first message is sent.
void flushChatLink(id);
} catch (cause) {
const detail = cause instanceof Error ? cause.message : '알 수 없는 오류';
updateChatOperation(id, null, { status: 'save-failed', error: detail });
if (id === activeChatId) {
saveError = `메시지를 저장하지 못했습니다. ${detail}`;
ui.notify('메시지를 저장하지 못했습니다.', 'error');
}
return;
}
if (!savedTextFilesMatch(saved.textFiles, originalFiles)) {
updateChatOperation(id, null, { status: 'save-failed', error: '서버가 첨부 파일을 보존하지 않았습니다.' });
if (id === activeChatId) {
saveError = '서버가 첨부 파일을 보존하지 않아 초안을 유지했습니다.';
ui.notify('서버가 첨부 파일을 보존하지 않아 저장하지 않았습니다.', 'error');
}
return;
}
const submittedContextStillCurrent = submittedMode
? finishChatComposerMode(id, submittedMode)
: !getChatComposerMode(id);
if (submittedContextStillCurrent) {
clearChatDraftIfUnchanged(id, submittedDraft);
if (submittedMode?.kind !== 'edit') clearChatTextFilesIfUnchanged(id, submittedFiles);
advanceChatParentIfUnchanged(id, parentId, saved.messageId);
}
bindChatOperationMessage(id, requestedModelId, saved.messageId, generate ? 'generating' : 'saved-only');
appendMessage(id, saved);
if (id === activeChatId && !generate) ui.notify(submittedMode?.kind === 'edit' ? '메시지를 새 분기로 저장했습니다.' : '메시지를 저장했습니다.');
if (submittedContextStillCurrent) void scrollToLatest(id, true);
if (generate) await requestCompletion(id, saved.messageId, requestedModelId, route);
else if (id === activeChatId) void refreshHistory(id);
} finally {
finishChatOperation(id);
}
}

async function sendMessage(event: SubmitEvent) {
event.preventDefault();
await saveMessage(true);
}

async function readSelectedFiles(event: Event) {
const input = event.currentTarget as HTMLInputElement;
const files = Array.from(input.files ?? []);
input.value = '';
await addChatFiles(files);
}
async function addChatFiles(files: File[]) {
if (!files.length) return;
if (!capabilities?.textAttachments?.supported || saving || readingFiles || composerMode?.kind === 'edit') {
fileError = '지금은 첨부할 수 없어요. 서버의 첨부 지원 상태와 진행 중인 작업을 확인해 주세요.';
return;
}
const id = activeChatId, token = ++fileReadToken;
readingFiles = true; fileError = '';
try {
const result = await readChatTextFiles(files, getChatTextFiles(id));
if (token !== fileReadToken || id !== activeChatId) return;
fileError = result.error;
setChatTextFiles(id, result.files);
} finally { if (token === fileReadToken && id === activeChatId) readingFiles = false; }
}

function removeTextFile(key: number | string) {
setChatTextFiles(activeChatId, textFiles.filter((file) => textFileKey(file) !== key));
}

function saveOnlyMessage() {
void saveMessage(false);
}

function onComposerKeydown(event: KeyboardEvent) {
if (event.key !== 'Enter' || event.shiftKey || event.isComposing || event.keyCode === 229) return;
event.preventDefault();
(event.currentTarget as HTMLTextAreaElement).form?.requestSubmit();
}

async function generateForMessage(userMessageId: string) {
if (readOnlyConnection) return;
if (getChatComposerMode(activeChatId)?.kind === 'edit') return;
const id = activeChatId;
const requestedModelId = modelId;
const route = routeForSend();
if (!completionConfigured || !requestedModelId || !route || saving) return;
chooseParent(userMessageId);
if (!beginChatOperation(id, userMessageId, requestedModelId, 'generating')) return;
try {
await requestCompletion(id, userMessageId, requestedModelId, route);
} finally {
finishChatOperation(id);
}
}

async function regenerateAnswer(answer: ChatMessage) {
if (readOnlyConnection) return;
const id = activeChatId;
const route = routeForSend();
const requestedModelId = modelId;
const source = history?.messages.find((message) => message.messageId === answer.parentId && message.role === 'user');
if (!source || !route || !requestedModelId || !completionConfigured || saving || !beginChatOperation(id, null, requestedModelId, 'saving')) return;
try {
const saved = parseSavedMessage(await postJson<unknown>(`/api/chats/${encodeURIComponent(id)}/messages`, {
text: source.text, parentId: source.parentId, ...(source.textFiles.length ? { textFiles: source.textFiles } : {})
}));
if (!savedTextFilesMatch(saved.textFiles, source.textFiles)) throw new Error('Attachments not preserved');
bindChatOperationMessage(id, requestedModelId, saved.messageId, 'generating');
appendMessage(id, saved);
if (id === activeChatId) selectBranch(saved);
await requestCompletion(id, saved.messageId, requestedModelId, route);
} catch { if (id === activeChatId) ui.notify('다시 생성할 메시지를 저장하지 못했어요.', 'error'); }
finally { finishChatOperation(id); }
}

async function retryCompletion(operation: ChatOperation) {
if (readOnlyConnection) return;
if (getChatComposerMode(activeChatId)?.kind === 'edit') return;
if (!operation.userMessageId || !operation.modelId || saving) return;
if (!beginChatOperation(operation.chatId, operation.userMessageId, operation.modelId, 'generating')) return;
try {
await requestCompletion(operation.chatId, operation.userMessageId, operation.modelId, operation.route);
} finally {
finishChatOperation(operation.chatId);
}
}

async function refreshOperationHistory(operation: ChatOperation) {
if (!operation.userMessageId) return;
try {
const next = parseChatHistory(await getJson<unknown>(`/api/chats/${encodeURIComponent(operation.chatId)}`));
const assistant = assistantReply(next.messages, operation.userMessageId);
if (assistant) acceptAssistant(operation.chatId, operation.userMessageId, assistant, next);
else if (operation.chatId === activeChatId) applyHistoryRecord(operation.chatId, next);
} catch (cause) {
const detail = cause instanceof Error ? cause.message : '알 수 없는 오류';
updateChatOperation(operation.chatId, operation.userMessageId, { error: `기록을 새로고침하지 못했습니다. ${detail}` });
}
}

function dismissMessageActions(event: MouseEvent | FocusEvent | KeyboardEvent) {
if (event instanceof KeyboardEvent && event.key !== 'Escape') return;
for (const menu of document.querySelectorAll<HTMLDetailsElement>('details.message-actions[open]')) {
if (event instanceof KeyboardEvent) {
if (!menu.contains(document.activeElement)) continue;
event.preventDefault();
menu.open = false;
menu.querySelector('summary')?.focus();
} else if (!menu.contains(event.target as Node | null)) menu.open = false;
}
}

function toggleDrawer() {
ui.drawerOpen = true;
}
</script>

<svelte:head>
<title>{history ? chatDisplayTitle(history, history.messages, {}, $chatTitleOverrides) : '새 채팅'} · Postudio</title>
</svelte:head>

<svelte:window onfocus={() => { refreshCurrent(); void refreshChatFleet(); }} onoffline={onOffline} ononline={onOnline} ondragenter={handleDragEnter} ondragover={handleDragOver} ondragleave={handleDragLeave} ondrop={handleDrop} ondragend={() => { dragDepth = 0; }} onclick={dismissMessageActions} onfocusin={dismissMessageActions} onkeydown={dismissMessageActions} />

{#snippet branchPicker(messages: ChatMessage[], selectedId: string | undefined, label: string)}
<div class="branch-picker my-1 flex min-h-11 max-w-full items-center justify-between gap-3 border-l-2 border-[#d0d0d4] pl-2 text-neutral-600 dark:text-neutral-300" aria-label={label + ' 탐색'}>
<div class="flex min-w-0 items-center gap-1">
<button type="button" aria-label={'이전 ' + label} disabled={messages.length < 2 || composerMode?.kind === 'edit'} class="flex size-11 shrink-0 items-center justify-center rounded-lg hover:bg-neutral-100 focus-visible:outline-2 focus-visible:outline-sky-700 disabled:opacity-30 dark:hover:bg-neutral-800" onclick={() => moveSibling(messages, selectedId, -1)}><Icon name="chevron" class="size-3 rotate-180" /></button>
<span class="min-w-[72px] text-center text-[13px] font-semibold tabular-nums">{Math.max(0, messages.findIndex((message) => message.messageId === selectedId) + 1)} / {messages.length}</span>
<button type="button" aria-label={'다음 ' + label} disabled={messages.length < 2 || composerMode?.kind === 'edit'} class="flex size-11 shrink-0 items-center justify-center rounded-lg hover:bg-neutral-100 focus-visible:outline-2 focus-visible:outline-sky-700 disabled:opacity-30 dark:hover:bg-neutral-800" onclick={() => moveSibling(messages, selectedId, 1)}><Icon name="chevron" class="size-3" /></button>
</div>
<details class="message-actions relative shrink-0">
<summary aria-label={label + ' 목록 열기'} class="flex min-h-10 cursor-pointer list-none items-center gap-2 rounded-lg px-3 text-xs hover:bg-neutral-100 focus-visible:outline-2 focus-visible:outline-sky-700 dark:hover:bg-neutral-800"><Icon name="chevron" class="size-3 rotate-90" />목록</summary>
<div class="absolute right-0 top-10 z-20 max-h-56 w-72 max-w-[min(80vw,22rem)] overflow-y-auto rounded-[14px] border border-neutral-200 bg-neutral-50 p-1.5 shadow-lg dark:border-neutral-700 dark:bg-neutral-900">
{#each messages as message, index (message.messageId)}
<button type="button" disabled={composerMode?.kind === 'edit'} aria-pressed={selectedId === message.messageId} aria-current={selectedId === message.messageId ? 'true' : undefined} class="flex min-h-11 w-full items-center gap-3 rounded-[10px] px-2 text-left text-[13px] hover:bg-neutral-100 focus-visible:outline-2 focus-visible:outline-sky-700 aria-pressed:bg-neutral-100 dark:hover:bg-neutral-800 dark:aria-pressed:bg-neutral-800" onclick={(event) => { selectBranch(message); const menu = event.currentTarget.closest('details'); if (menu) { menu.open = false; menu.querySelector('summary')?.focus(); } }}><span class="flex size-[26px] shrink-0 items-center justify-center rounded-lg bg-neutral-200 text-xs font-semibold dark:bg-neutral-700">{index + 1}</span><span class="truncate">{chatMessagePreview(message)}</span></button>
{/each}
</div>
</details>
</div>
{/snippet}

<div class="flex min-h-0 min-w-0 flex-1 flex-col">
<header class="flex min-h-14 shrink-0 items-center justify-between gap-3 border-b border-neutral-200 bg-white px-4 pt-[env(safe-area-inset-top)] dark:border-neutral-800 dark:bg-neutral-950 sm:px-6">
<div class="flex min-w-0 items-center gap-2">
<button type="button" class="flex size-9 shrink-0 items-center justify-center rounded-lg hover:bg-neutral-100 lg:hidden" aria-label="메뉴 열기" onclick={toggleDrawer}><Icon name="menu" class="size-4" /></button>
<div class="flex min-w-0 flex-1 items-center gap-2">
{#if titleEditing && history}
<form class="flex min-w-0 items-center gap-1" onsubmit={(event) => { event.preventDefault(); void saveChatTitle(); }}>
<input bind:this={titleInput} bind:value={titleDraft} aria-label="채팅 제목" aria-describedby={titleError ? 'chat-title-error' : undefined} maxlength="300" class="min-w-0 w-36 rounded-lg border border-neutral-300 bg-white px-2 py-1.5 text-sm outline-none focus:border-sky-600 focus:ring-2 focus:ring-sky-200 sm:w-56 dark:border-neutral-700 dark:bg-neutral-900" disabled={titleSaving} onkeydown={handleTitleKeydown} />
<button type="submit" class="min-h-9 rounded-lg px-2 text-xs font-medium text-sky-700 hover:bg-sky-50 disabled:opacity-50 dark:text-sky-300 dark:hover:bg-sky-950" disabled={titleSaving}>저장</button>
<button type="button" class="min-h-9 rounded-lg px-2 text-xs text-neutral-600 hover:bg-neutral-100 disabled:opacity-50 dark:text-neutral-300 dark:hover:bg-neutral-800" disabled={titleSaving} onclick={cancelTitleEdit}>취소</button>
</form>
{:else}
<h1 class="min-w-0 max-w-[48vw] truncate text-sm font-medium text-neutral-800 dark:text-neutral-100">{history ? chatDisplayTitle(history, history.messages, {}, $chatTitleOverrides) : '새 채팅'}</h1>
{#if history}<button type="button" class="flex size-9 shrink-0 items-center justify-center rounded-lg text-neutral-600 hover:bg-neutral-100 focus-visible:outline-2 focus-visible:outline-sky-700 dark:text-neutral-300 dark:hover:bg-neutral-800" aria-label="채팅 제목 수정" title="채팅 제목 수정" onclick={beginTitleEdit}><Icon name="edit" class="size-4" /></button>{/if}
{/if}
</div>
</div>
<div class="flex shrink-0 items-center gap-2">
<details class="relative shrink-0">
<summary class="flex size-9 cursor-pointer list-none items-center justify-center rounded-full text-neutral-600 hover:bg-neutral-100 focus-visible:outline-2 focus-visible:outline-neutral-500 dark:hover:bg-neutral-800" aria-label="대화 옵션"><Icon name="sliders" /></summary>
<div class="absolute right-0 top-10 z-20 w-72 rounded-xl border border-neutral-200 bg-white p-3 text-xs text-neutral-700 shadow-lg dark:border-neutral-700 dark:bg-neutral-900 dark:text-neutral-200">
<div class="flex flex-col gap-2"><button type="button" class="min-h-9 text-left underline underline-offset-4" onclick={refreshCurrent}>대화 기록 새로고침</button>
{#if capabilityLoading}<span role="status">채팅 기능 상태 확인 중</span>{:else if capabilityError}<span role="alert">기능 상태 확인 실패 · {capabilityError}</span>{:else if capabilities}<span>AI 응답 {capabilities.completion.configured ? '사용 가능' : '사용 불가'} · 서버 간 동기화 {capabilities.sync.available ? `가능 · 피어 ${capabilities.sync.peerCount}` : '사용 불가'}</span>{/if}
<button type="button" class="min-h-9 text-left underline underline-offset-4" onclick={refreshCapabilities}>기능 상태 새로고침</button>
{#if capabilities?.sync.lastError}<span role="alert">최근 동기화 오류 · {capabilities.sync.lastError}</span>{/if}
</div></div>
</details>
</div>
</header>
<nav aria-label="채팅 화면" class="flex shrink-0 gap-3 border-b border-neutral-200 px-4 text-sm dark:border-neutral-800 sm:px-6">
 <button type="button" class="chat-section-tab" aria-pressed={$chatSection === 'chat'} onclick={() => chatSection.set('chat')}>대화</button>
 <button type="button" class="chat-section-tab" aria-pressed={$chatSection === 'resources'} onclick={() => chatSection.set('resources')}>리소스</button>
</nav>
{#if $chatSection === 'resources'}
 <ChatResources messages={history?.messages ?? []} older={hasOlderMessages} loading={olderLoading} onolder={loadOlderHistory} />
{/if}
<div class={['min-h-0 min-w-0 flex-1 flex-col', $chatSection === 'chat' ? 'flex' : 'hidden']}>
{#if offline || (connectionNotice && connectionFailures > 0)}
<div role={connectionFailures >= 5 ? 'alert' : 'status'} class={['flex min-h-10 flex-wrap items-center gap-2 border-b px-4 py-2 text-[13px]', offline ? 'border-neutral-200 bg-neutral-100 text-neutral-700 dark:border-neutral-700 dark:bg-neutral-800 dark:text-neutral-200' : connectionFailures >= 5 ? 'border-red-200 bg-red-50 text-red-900 dark:border-red-900 dark:bg-red-950 dark:text-red-100' : 'border-amber-200 bg-amber-50 text-amber-900 dark:border-amber-900 dark:bg-amber-950 dark:text-amber-100']}>
<span class="min-w-0 flex-1"><b>{offline ? '인터넷에 연결되어 있지 않아요' : connectionFailures >= 5 ? '서버의 대화 기록에 연결할 수 없어요' : '대화 기록 연결을 확인하고 있어요'}</b> · {offline ? '연결되면 기록만 다시 확인해요.' : checkingConnection ? '기록 확인 중…' : retrySeconds > 0 ? `${retrySeconds}초 뒤 기록을 다시 확인해요.` : `${connectionFailures}번 확인하지 못했어요.`} 입력한 메시지는 자동 전송하지 않아요. 서버 작업은 계속될 수 있어요.</span>
<button type="button" class="min-h-9 shrink-0 rounded-lg border border-current px-3 text-xs disabled:opacity-50" disabled={offline || checkingConnection} onclick={() => { connectionFailures = 0; void checkConnection(); }}>기록 다시 확인</button>
<a href="/settings" class="min-h-9 content-center underline underline-offset-4">연결 설정</a>
</div>
{/if}
{#if titleError}<p id="chat-title-error" role="alert" class="mx-auto w-full max-w-3xl px-4 pt-2 text-sm text-red-700 dark:text-red-300">{titleError}</p>{/if}

{#if notFound}
<section class="mx-auto flex w-full max-w-3xl flex-1 flex-col items-center justify-center gap-3 px-4 text-center">
<h2 class="text-lg font-semibold">채팅을 찾을 수 없습니다.</h2>
<p class="text-sm text-neutral-600 dark:text-neutral-300">채팅이 삭제되었거나 주소가 올바르지 않습니다.</p>
<a href="/c" class="min-h-11 content-center rounded-xl border border-neutral-300 px-4 text-sm font-medium hover:bg-neutral-100 dark:border-neutral-700 dark:hover:bg-neutral-800">채팅 목록으로</a>
</section>
{:else}
{#if historyError}
<div role="alert" class="mx-auto mt-3 flex w-full max-w-3xl flex-wrap items-center justify-between gap-2 px-4 text-sm text-red-700 dark:text-red-300">
<span>{historyError}</span>
<button type="button" class="min-h-10 rounded-lg px-3 font-medium underline underline-offset-4" onclick={refreshCurrent}>다시 시도</button>
</div>
{/if}

{#if loading && !history}
<div class="mx-auto w-full max-w-3xl px-4 py-6"><HistorySkeleton variant="chat" /></div>
{:else if history}
<div bind:this={messageScroller} onscroll={handleHistoryScroll} class="min-h-0 flex-1 overflow-y-auto">
<div bind:this={messageContent} class="mx-auto flex w-full max-w-[808px] flex-col gap-8 px-4 py-6 sm:px-6">
{#if hasOlderMessages || olderLoading || olderError}
<div class="flex flex-col items-center gap-2">
<button type="button" class="min-h-11 rounded-full border border-neutral-300 px-4 text-sm font-medium hover:bg-neutral-100 focus-visible:outline-2 focus-visible:outline-sky-700 disabled:opacity-50 dark:border-neutral-700 dark:hover:bg-neutral-800" disabled={!hasOlderMessages || olderLoading} onclick={loadOlderHistory}>
{olderLoading ? '이전 기록을 불러오는 중입니다.' : olderError ? '이전 기록 다시 불러오기' : '이전 메시지 불러오기'}
</button>
{#if olderLoading}<div class="w-full" aria-label="이전 메시지를 불러오는 중"><HistorySkeleton variant="chat" /></div>{/if}
{#if olderError}<p role="alert" class="text-center text-sm text-red-700 dark:text-red-300">{olderError}</p>{/if}
</div>
{/if}
{#if selectedParentMissing}
<p role="note" class="text-center text-xs text-amber-800 dark:text-amber-200">저장된 부모 메시지가 아직 불러온 기록에 없습니다. 이전 기록을 불러와 분기 연결을 복구하세요.</p>
{:else if ancestry.length > 0 && ancestry[0].parentId !== null}
<p role="note" class="text-center text-xs text-neutral-600 dark:text-neutral-300">이 대화 위쪽에 이전 부모 메시지가 더 있습니다. 분기 흐름은 이전 기록을 불러오면 이어집니다.</p>
{/if}
{#if roots.length > 1}
{@render branchPicker(roots, ancestry[0]?.messageId, '시작 분기')}
{/if}

{#if ancestry.length === 0 && !selectedLeafId}
<section class="flex flex-col items-center gap-4 py-12 text-center">
<h2 class="text-[28px] font-semibold tracking-tight">무엇을 할까요?</h2>
<p class="text-sm text-neutral-600 dark:text-neutral-300">질문이나 TXT/MD 파일로 첫 대화를 시작해 보세요.</p>
{#if !fleetLoading && !fleet.models.length}<div class="max-w-sm rounded-xl bg-neutral-100 p-4 text-sm dark:bg-neutral-800"><p class="font-semibold">{fleet.unreachable ? '모델 계정에 연결할 수 없어요' : '연결된 모델 계정이 없어요'}</p><p class="mt-1 text-neutral-600 dark:text-neutral-300">설정에서 연결 상태를 확인하거나 모델 계정을 연결해 주세요.</p><a href="/settings" class="mt-3 inline-flex min-h-10 items-center rounded-lg border border-neutral-300 px-3 font-medium dark:border-neutral-600">계정 연결 설정</a></div>{/if}
<div class="grid w-full grid-cols-1 gap-2 sm:grid-cols-2">
{#each [{ title: '논문 찾기', text: '연구 주제와 검색 키워드를 함께 정리해 줘.' }, { title: '원고 다듬기', text: '다음 문단의 논리와 표현을 다듬어 줘.\n' }, { title: '실험 결과 정리', text: '다음 실험 결과를 표와 설명으로 정리해 줘.\n' }, { title: '미팅 준비', text: '이번 주 연구 진행 상황을 미팅용 개요로 정리해 줘.\n' }] as example (example.title)}
<button type="button" class="min-h-16 rounded-xl border border-neutral-200 px-3 py-2 text-left text-sm hover:bg-neutral-50 focus-visible:outline-2 focus-visible:outline-neutral-500 dark:border-neutral-700 dark:hover:bg-neutral-800" onclick={() => { setChatDraft(activeChatId, example.text); document.getElementById('chat-message')?.focus(); }}><b class="block text-[13px] font-semibold">{example.title}</b><span class="text-xs text-neutral-500">{example.text}</span></button>
{/each}
</div>
</section>
{/if}

{#each ancestry as message, index (message.messageId)}
{@const children = chatChildren(history.messages, message.messageId)}
{@const selectedChildIndex = children.findIndex((child) => child.messageId === ancestry[index + 1]?.messageId)}
{@const operation = $chatOperationStore[chatOperationKey(activeChatId, message.messageId)]}
{@const hasAssistant = children.some((child) => child.role === 'assistant')}
{@const projectSplit = message.role === 'assistant' ? splitProjectProposals(message.text) : { text: message.text, proposals: [] }}
{@const activity = message.role === 'assistant' ? splitChatActivity(projectSplit.text) : null}
{@const pageEvidence = activity ? splitPageEvidence(activity.text) : null}
{@const bodyEvidence = pageEvidence ? splitBodyEvidence(pageEvidence.body) : null}
{@const evidenceBody = bodyEvidence ? splitPaperEvidence(bodyEvidence.body) : null}
{@const passage = activity ? selectedPaperEvidence(history.messages.find(item => item.role === 'user' && item.messageId === message.parentId)?.textFiles ?? []) : null}
{@const evidence = evidenceBody?.used ? passage : null}
{@const quotes = bodyEvidence?.quotes.filter(quote => !evidence || evidence.arxivId !== quote.arxivId || evidence.quote.replace(/\s+/g,' ').trim() !== quote.quote) ?? []}
{@const savedAttachments = splitChatAttachments(message.textFiles)}
{#snippet savedFiles()}
 {#if savedAttachments.papers.length}
  <div class="flex min-w-0 flex-col items-end gap-1.5">
   {#each savedAttachments.papers as paper}<ChatPaperReference {paper} onopen={() => paper.evidence ? showPaperEvidence(paper.evidence, message.messageId, 'selection') : showChatPaperReference(paper)} />{/each}
  </div>
 {/if}
 {#if savedAttachments.attachments.length}<AttachmentPreview items={savedAttachments.attachments.map((attachment, fileIndex) => ({ key: `${message.messageId}-${fileIndex}`, attachment: { kind: 'text', ...attachment } }))} />{/if}
{/snippet}
<article class={['group relative max-w-full py-0', message.role === 'user' ? 'ml-auto w-full' : 'mr-auto w-full pl-11 text-neutral-900 dark:text-neutral-100', enteringMessageId === message.messageId && 'chat-message-enter']}>
{#if message.role === 'assistant'}<span aria-hidden="true" class="absolute left-0 top-1 flex size-8 items-center justify-center rounded-full border border-neutral-200 text-sm">✦</span>{/if}
{#if message.role === 'assistant'}
<header class="mb-2 text-[13px] text-neutral-600 dark:text-neutral-300"><span class="font-medium" title={message.model ?? undefined}>{fleet.models.find((model) => model.modelId === message.model)?.name ?? message.model ?? 'AI 응답'}</span></header>
{/if}
{#if composerMode?.kind === 'edit' && composerMode.messageId === message.messageId}
<form class="flex flex-col gap-3 rounded-[14px] border border-[#2b59c3] bg-[#f8faff] p-4 dark:border-[#7395e8] dark:bg-[#151b2a]" onsubmit={(event) => { event.preventDefault(); void saveMessage(false); }}>
<label for="chat-edit-text" class="text-xs font-medium text-[#2b59c3] dark:text-[#9db5ff]">내 메시지 수정</label>
<textarea id="chat-edit-text" aria-label="메시지 수정" value={draft} oninput={updateDraft} onkeydown={onInlineEditKeydown} disabled={saving || selectedParentMissing} rows="3" class="w-full resize-y border-0 bg-transparent p-0 text-[15.5px] leading-[1.6] outline-none focus-visible:ring-0 disabled:opacity-60"></textarea>
{@render savedFiles()}<p class="text-xs text-neutral-600 dark:text-neutral-300">수정한 내용은 원본을 바꾸지 않고 새 분기로 저장됩니다.</p>
{#if saveError}<p role="alert" class="text-sm text-red-700 dark:text-red-300">{saveError}</p>{/if}
<div class="flex justify-end gap-2"><button type="button" class="h-9 min-h-9 rounded-lg px-3 text-sm hover:bg-neutral-100 disabled:opacity-50 dark:hover:bg-neutral-800" disabled={saving} onclick={cancelInlineEdit}>취소</button><button type="submit" class="h-9 min-h-9 rounded-lg bg-[#2b59c3] px-4 text-sm font-medium text-white disabled:opacity-40 dark:bg-[#7395e8] dark:text-[#101522]" disabled={saving || selectedParentMissing || readingFiles || (!draft.trim() && !(history.messages.find((m) => m.messageId === message.messageId)?.textFiles.length))}>{saving ? '저장 중…' : '새 분기로 저장'}</button></div>
</form>
{:else}
{#if activity?.calls.length}<ChatToolActivity calls={activity.calls} sources={activity.sources} onopenpaper={openChatPaper} />{/if}
<div id={evidence || quotes.length || pageEvidence?.pages.length ? `paper-evidence-answer-${message.messageId}` : undefined} class={message.role === 'user' ? "ml-auto w-fit max-w-[80%] rounded-[20px] bg-[#f0f0f2] px-[18px] py-[11px] text-[15.5px] leading-[1.65] text-neutral-900 dark:bg-neutral-800 dark:text-neutral-100" : "break-words text-[15.5px] leading-[1.75]"}>
{#if passage || quotes.length}<PaperReferenceScope {passage} cited={!!evidence} {quotes} active={$readerEvidence?.messageId === message.messageId} onshow={() => {if (passage) showPaperEvidence(passage, message.messageId, evidence ? 'evidence' : 'selection');}} onshowquote={(quote, number) => showBodyEvidence(quote,message.messageId,number)} onhide={() => readerEvidence.set(null)} />{/if}
<Markdown text={evidence && bodyEvidence ? withInlinePaperEvidence(bodyEvidence.body) : (evidenceBody?.body ?? projectSplit.text)} lineHeight="inherit" citations={activity?.sources} oncitation={(number) => jumpToCitation(message.messageId, number)} pageCitations={pageEvidence?.pages} onpagecitation={(number) => {const item = pageEvidence?.pages[number-1]; if (item) showPageEvidence(item,message.messageId,number);}} evidencePage={evidence?.page} onevidence={evidence ? () => showPaperEvidence(evidence, message.messageId) : undefined}  pageLinks={message.role !== 'user' && !!$chatReader.paper} onpagejump={jumpChatPaperPage} />
{#if projectSplit.proposals.length}<ProjectProposals proposals={projectSplit.proposals} chatId={activeChatId} messageId={message.messageId} />{/if}
</div>
{#if activity?.sources.length}<ChatToolActivity calls={activity.calls} sources={activity.sources} showSources onopenpaper={openChatPaper} sourceScope={message.messageId} highlighted={highlightedCitation?.messageId === message.messageId ? highlightedCitation.number : 0} />{/if}
{/if}
{@render savedFiles()}
{#if message.role === 'user'}
{#if operation?.status === 'observing'}
<p role="status" class="mt-2 inline-flex items-center gap-2 text-xs text-neutral-700 dark:text-neutral-300"><span class="pending-dots" aria-hidden="true"><span></span><span></span><span></span></span>앞서 보낸 메시지의 답변을 확인하고 있어요. 다시 보내지 않아도 돼요.</p>
{:else if operation?.status === 'pending'}
<div class="mt-2 flex flex-wrap items-center gap-2 text-xs text-amber-800 dark:text-amber-200">
<span>{operation.error || '응답이 아직 기록되지 않았습니다.'} 재요청하지 않았습니다.</span>
<button type="button" class="min-h-8 underline underline-offset-4" onclick={() => refreshOperationHistory(operation)}>기록 새로고침</button>
</div>
{:else if operation?.status === 'unknown'}
<div role="alert" class="mt-2 flex flex-wrap items-center gap-2 text-xs text-amber-800 dark:text-amber-200">
<span>{operation.error || '응답 요청 결과를 확인할 수 없습니다.'} 기록만 새로고침하세요.</span>
<button type="button" class="min-h-8 underline underline-offset-4" onclick={() => refreshOperationHistory(operation)}>기록 새로고침</button>
</div>
{:else if operation?.status === 'failed'}
<div role="alert" class="mt-2 flex flex-wrap items-center gap-2 text-xs text-red-700 dark:text-red-300">
<span>AI 응답 생성 실패 · {operation.error}</span>
{#if composerMode?.kind !== 'edit'}<button type="button" class="min-h-8 underline underline-offset-4" disabled={readOnlyConnection || saving} onclick={() => retryCompletion(operation)}>같은 저장 메시지와 {operation.modelId} 모델로 다시 시도</button>{/if}
</div>
{:else if operation?.status === 'completed'}
<p role="status" class="sr-only">AI 응답 완료</p>
{:else if operation?.status === 'saved-only'}
<p class="mt-2 text-xs text-neutral-700 dark:text-neutral-300">메시지만 저장했습니다. AI 응답은 요청하지 않았습니다.</p>
{:else if !operation && !hasAssistant && capabilities && !completionConfigured}
<p class="mt-2 text-xs text-neutral-600 dark:text-neutral-300">이 메시지에 AI 응답이 없습니다. 서버에서 응답 생성을 사용할 수 없습니다.</p>
{/if}
{/if}
{#if composerMode?.kind !== 'edit'}
<div class="message-action-chips flex flex-wrap items-center gap-x-1 gap-y-1 text-[12.5px] text-neutral-600 dark:text-neutral-400" class:justify-end={message.role === 'user'}>
{#if message.role === 'user'}
<button type="button" aria-label="수정" id={`chat-edit-${message.messageId}`} disabled={saving || Boolean(message.parentId && !history.messages.some((parent) => parent.messageId === message.parentId))} title={message.parentId && !history.messages.some((parent) => parent.messageId === message.parentId) ? '이전 부모 메시지를 불러온 뒤 수정할 수 있습니다.' : undefined} class="inline-flex min-h-11 items-center gap-1.5 rounded-lg px-2 hover:bg-neutral-100 focus-visible:outline-2 focus-visible:outline-sky-700 disabled:opacity-40 dark:hover:bg-neutral-800" onclick={() => editMessage(message)}><Icon name="edit" class="size-3.5" /><span>수정</span></button>
{#if message.parentId && !history.messages.some((parent) => parent.messageId === message.parentId)}<span class="self-center text-xs text-amber-800 dark:text-amber-200">수정하려면 이전 부모 메시지를 불러오세요.</span>{/if}
{:else}
<button type="button" class="inline-flex min-h-9 items-center gap-1.5 rounded-lg px-2 hover:bg-neutral-100 dark:hover:bg-neutral-800" onclick={() => copyAnswer(activity?.text ?? projectSplit.text)}><Icon name="copy" class="size-3.5" />복사</button>
<button type="button" disabled={readOnlyConnection || saving || !completionConfigured || !chatAccount || !history.messages.some((item) => item.messageId === message.parentId && item.role === 'user')} class="min-h-9 rounded-lg px-2 hover:bg-neutral-100 disabled:opacity-40 dark:hover:bg-neutral-800" title="같은 질문을 새 분기에서 다시 생성" onclick={() => regenerateAnswer(message)}>다시 생성</button>
{/if}
<button type="button" aria-label="여기서 포크하기" disabled={saving} class="inline-flex min-h-11 items-center gap-1.5 rounded-lg px-2 hover:bg-neutral-100 focus-visible:outline-2 focus-visible:outline-sky-700 disabled:opacity-40 dark:hover:bg-neutral-800" onclick={() => forkFromMessage(message)}><Icon name="fork" class="size-3.5" /><span>여기서 포크하기</span></button>
</div>
{/if}
{#if composerMode?.kind !== 'edit' && message.role === 'user' && !hasAssistant && completionConfigured && modelId && chatAccount && (!operation || operation.status === 'saved-only')}
<details class="message-actions absolute right-0 top-full z-10 w-fit text-neutral-500">
<summary aria-label="추가 생성 작업" class="flex size-8 cursor-pointer list-none items-center justify-center rounded-md text-lg hover:bg-neutral-100 focus-visible:outline-2 focus-visible:outline-sky-700 dark:hover:bg-neutral-800">⋯</summary>
<div class="absolute right-0 top-8 z-20 w-52 rounded-xl border border-neutral-200 bg-white p-1 shadow-sm dark:border-neutral-700 dark:bg-neutral-900">
<button type="button" class="min-h-10 w-full rounded-lg px-3 text-left text-xs text-neutral-700 hover:bg-neutral-100 disabled:opacity-50 dark:text-neutral-200 dark:hover:bg-neutral-800" disabled={readOnlyConnection || !modelId || saving} onclick={(event) => { const menu = event.currentTarget.closest('details'); if (menu) { menu.open = false; menu.querySelector('summary')?.focus(); } void generateForMessage(message.messageId); }}>AI 응답 생성</button>
</div>
</details>
{/if}
</article>
{#if message.role === 'user' && operation?.status === 'generating' && !hasAssistant}
<article class="group relative mr-auto w-full max-w-full pl-11 text-neutral-900 dark:text-neutral-100 chat-message-enter" aria-label="AI 응답 생성 중">
<span aria-hidden="true" class="absolute left-0 top-1 flex size-8 items-center justify-center rounded-full border border-neutral-200 text-sm">✦</span>
<header class="mb-2 text-[13px] text-neutral-600 dark:text-neutral-300"><span class="font-medium">{operation.modelId}</span></header>
{#if operation.progress?.status === 'failed'}
<p role="status" class="mt-2 text-xs text-red-700 dark:text-red-300">응답 생성 실패 · 요청 결과를 확인하고 있어요.</p>
{:else if operation.progress?.status === 'completed'}
<p role="status" class="mt-2 text-xs text-neutral-600 dark:text-neutral-300">작성 완료 · 저장된 답변을 확인하고 있어요.</p>
{:else}
{@const live = splitLiveChatProgress(operation.progress?.text ?? '')}
{#if live.activity.calls.length}
<ChatToolActivity calls={live.activity.calls} sources={live.activity.sources} onopenpaper={openChatPaper} live writing={live.activity.writing} />
{:else if !live.draft.trim()}
<div role="status" class="mt-2 flex items-center gap-2 text-sm font-medium text-neutral-600 dark:text-neutral-300"><span class="pending-dots" aria-hidden="true"><span></span><span></span><span></span></span><span class="think-shimmer">{live.phase === 'pdf' ? '논문 페이지 준비 중' : live.phase === 'writing' ? '답변 작성 중' : '응답 준비 중'}</span></div>
{/if}
{#if live.draft.trim()}
<div class="stream-live break-words text-[15.5px] leading-7" aria-label="작성 중인 답변"><StreamingMarkdown text={live.draft} pageLinks={!!$chatReader.paper} onpagejump={jumpChatPaperPage} /></div>
{/if}
{/if}
</article>
{/if}
{#if children.length > 1 || (children.length === 1 && selectedChildIndex < 0)}
{@render branchPicker(children, ancestry[index + 1]?.messageId, '분기')}
{/if}
{/each}
</div>
</div>
{/if}

{#if history && composerMode?.kind !== 'edit'}
<footer class="mx-auto w-full max-w-[808px] shrink-0 bg-white px-4 pb-3 pt-2 sm:px-6 dark:bg-neutral-950">
{#if !followLatest}<div class="mb-3 flex justify-center"><button type="button" class="min-h-9 rounded-full border border-neutral-200 bg-white px-4 text-[13px] font-semibold shadow-lg focus-visible:outline-2 focus-visible:outline-sky-700 dark:border-neutral-700 dark:bg-neutral-900" onclick={() => void scrollToLatest(activeChatId, true)}>↓ {unreadAnswers ? `새 답변 · ${unreadAnswers}` : saving ? '답변 쓰는 중 · 맨 아래로' : '맨 아래로'}</button></div>{/if}
{#if selectedLeafId}
{@const selectedParent = history.messages.find((message) => message.messageId === selectedLeafId)}
<div class="sr-only" aria-live="polite">
<span class="min-w-0 flex-1 truncate">부모 메시지 · {selectedParent ? chatMessagePreview(selectedParent) : '이전 부모 메시지를 불러오세요'}</span>
</div>
{:else}
<p class="sr-only">새 시작 분기로 저장합니다.</p>
{/if}
{#if selectedParentMissing}
<p role="status" class="mb-2 flex flex-wrap items-center justify-between gap-2 text-sm text-amber-800 dark:text-amber-200">
<span>선택한 부모 메시지가 기록에 없습니다. 부모를 불러올 때까지 메시지 저장과 수정은 잠깁니다.</span>
{#if hasOlderMessages}
<button type="button" class="min-h-10 rounded-lg px-3 font-medium underline underline-offset-4" disabled={olderLoading} onclick={loadOlderHistory}>{olderError ? '이전 기록 다시 불러오기' : '이전 기록 불러오기'}</button>
{:else}
<button type="button" class="min-h-10 rounded-lg px-3 font-medium underline underline-offset-4" onclick={refreshCurrent}>최신 기록에서 이전 부모 다시 찾기</button>
{/if}
</p>
{/if}
{#if saveError}
<p role="alert" class="mb-2 text-sm text-red-700 dark:text-red-300">{saveError}</p>
{/if}
{#if $chatComposerModeStore[activeChatId]}
{@const mode = $chatComposerModeStore[activeChatId]}
{@const target = history.messages.find((message) => message.messageId === mode.messageId)}
<div role="status" class="mb-2 flex min-h-11 items-center justify-between gap-3 rounded-[14px] bg-[#f0f0f2] px-3 text-sm text-neutral-800 dark:bg-neutral-800 dark:text-neutral-100">
<div class="flex min-w-0 items-center gap-2">
{#if mode.kind === 'fork'}<Icon name="fork" class="size-4 shrink-0" />{/if}
<span class="shrink-0">{#if mode.kind === 'edit'}메시지 수정 중{:else}선택한 메시지에서 이어쓰기{/if}</span>
<span class="max-w-[min(45vw,28rem)] truncate rounded-full border border-neutral-300 px-3 py-1 text-xs dark:border-neutral-600">{target ? chatMessagePreview(target) || '원본 메시지' : '선택한 메시지'}</span>
</div>
<button type="button" class="min-h-11 shrink-0 rounded-lg px-3 font-medium hover:bg-white focus-visible:outline-2 focus-visible:outline-sky-700 dark:hover:bg-neutral-700" onclick={cancelComposerMode}>취소</button>
</div>
{/if}
<form class="relative flex flex-col gap-1.5 rounded-[20px] border border-neutral-300 bg-white px-3 pb-2 pt-2.5 shadow-[0_2px_10px_rgba(20,20,30,0.06)] focus-within:border-neutral-500 dark:border-neutral-700 dark:bg-neutral-900" onsubmit={sendMessage}>
{#if dragDepth > 0}<div class="pointer-events-none absolute inset-0 z-10 flex flex-col items-center justify-center gap-1 rounded-[26px] border-2 border-dashed border-[#2b59c3] bg-blue-50/95 p-4 text-center text-sm font-semibold text-[#1f48a3] dark:bg-slate-900/95 dark:text-blue-200" role="status">{capabilities?.textAttachments?.supported && !saving && !readingFiles ? '여기에 놓으면 첨부돼요' : '지금은 파일을 첨부할 수 없어요'}<small class="text-xs font-normal">{CHAT_ATTACHMENT_HELP}</small></div>{/if}
<div class="flex min-w-0 flex-wrap items-center gap-1.5 text-xs"><ChatProjectChip chatId={activeChatId} /></div>
{#if activePaper}
 <div class="flex min-w-0 flex-wrap items-center gap-1.5 text-xs">
  <button type="button" class="inline-flex h-[26px] min-w-0 max-w-full items-center gap-1.5 rounded-full border border-neutral-200 px-2.5 text-neutral-600 aria-pressed:border-[#d7e2fa] aria-pressed:bg-[#f3f6fe] aria-pressed:text-[#1f48a3] dark:border-neutral-700 dark:text-neutral-300 dark:aria-pressed:border-blue-900 dark:aria-pressed:bg-blue-950 dark:aria-pressed:text-blue-200" aria-label={paperContext ? '논문 문맥 포함' : '논문 문맥 제외'} aria-pressed={paperContext && !!capabilities?.textAttachments?.supported} disabled={!capabilities?.textAttachments?.supported} onclick={togglePaperContext} title={activePaper.title}>
   <Icon name="book" class="size-3 shrink-0" /><span class="truncate font-semibold">{activePaper.title}</span><span class="shrink-0">· {paperContext && capabilities?.textAttachments?.supported ? '보는 중' : '문맥 제외'}</span>
  </button>
  {#if paperContext && paperSelection}<button type="button" class="max-w-full truncate rounded-full bg-amber-100 px-2 py-1 dark:bg-amber-950" onclick={() => chatReader.update(state => ({ ...state, selection: null }))} title={paperSelection.text}>PDF {paperSelection.page}쪽 · {paperSelection.text.slice(0, 75)} ×</button>{/if}
 </div>
{/if}
{#if textFiles.length}<AttachmentPreview items={textFiles.map((attachment) => ({ key: textFileKey(attachment), attachment: { kind: 'text', ...attachment }, size: new TextEncoder().encode(attachment.text).byteLength }))} removable={!saving && !readingFiles} onremove={removeTextFile} />{/if}
<label for="chat-message" class="sr-only">메시지</label>
<textarea
 id="chat-message"
 onpaste={handlePaste}
 value={draft}
 oninput={updateDraft}
 onkeydown={onComposerKeydown}
 disabled={selectedParentMissing}
 rows="1"
 placeholder={selectedParentMissing ? '이전 메시지를 먼저 불러와 주세요' : readOnlyConnection ? '연결 확인 중' : saving ? '답변 작성 중…' : activePaper && paperContext ? '이 논문에 대해 물어보세요' : '메시지를 입력하세요'}
 class="max-h-48 w-full resize-none rounded-xl bg-transparent [field-sizing:content] p-0 text-[15.5px] leading-[1.6] outline-none placeholder:text-neutral-600 dark:placeholder:text-neutral-300 disabled:opacity-60"
></textarea>
{#if voicePreview.trim()}<p class="break-words border-l-2 border-blue-300 px-2 py-1 text-sm text-neutral-600 dark:text-neutral-300"><span class="mr-2 text-xs font-medium">음성 인식 중</span>{voicePreview}</p>{/if}

{#if readingFiles}<p role="status" class="px-1 text-xs">파일을 읽는 중이에요. 다 읽은 뒤 보낼 수 있어요.</p>{/if}{#if fileError}<div role="alert" class="rounded-lg border border-red-200 bg-red-50 p-2 text-xs text-red-800 dark:border-red-900 dark:bg-red-950 dark:text-red-200"><p>{fileError}</p><button type="button" class="mt-1 min-h-9 underline underline-offset-4" onclick={() => { fileError = ''; saveError = ''; }}>확인 · 실패한 파일은 제외하기</button></div>{/if}<div class="flex min-w-0 flex-wrap items-center justify-between gap-2 px-1">
<div class="flex min-w-0 flex-1 items-center gap-2">
<button type="button" aria-label="첨부 및 도구" aria-haspopup="dialog" aria-expanded={composerMenuOpen} bind:this={composerTrigger} popovertarget="chat-composer-menu" onkeydown={(event) => handleMenuKeydown(event, 'composer')} class="flex size-9 shrink-0 items-center justify-center rounded-full border border-neutral-200 text-lg hover:bg-neutral-100 focus-visible:outline-2 focus-visible:outline-neutral-500 dark:border-neutral-700 dark:hover:bg-neutral-800">+</button>
<div id="chat-composer-menu" bind:this={composerMenu} popover="auto" role="dialog" tabindex="-1" aria-label="첨부 및 도구" onkeydown={(event) => handleMenuKeydown(event, 'composer')} ontoggle={(event) => handleMenuToggle('composer', event)} class="fixed inset-auto m-0 max-h-[min(70vh,32rem)] overflow-y-auto left-0 top-0 z-50 w-72 max-w-[calc(100vw-2rem)] rounded-[14px] border border-neutral-200 bg-white p-3 text-sm shadow-lg dark:border-neutral-700 dark:bg-neutral-900"><button type="button" disabled={!capabilities?.textAttachments?.supported || saving || readingFiles} class="min-h-11 w-full text-left disabled:opacity-50" onclick={() => { closeMenu('composer'); fileInput?.click(); }}>파일 첨부</button><p class="text-xs text-neutral-600 dark:text-neutral-300">{capabilities?.textAttachments?.supported ? 'TXT·MD · 최대 10개, 총 1 MiB' : '이 서버는 파일 첨부를 지원하지 않아요.'}</p><input bind:this={fileInput} class="sr-only" type="file" accept=".txt,.md,.pdf,text/plain,text/markdown,application/pdf" multiple disabled={!capabilities?.textAttachments?.supported || saving || readingFiles} onchange={readSelectedFiles} /></div>
<div class="min-w-0"><ModelSelect id="chat-response-model" bind:value={modelId} label="응답 모델" compact modelOptions={fleet.models} onselect={() => (selectedAccount = '')} disabled={saving || fleetLoading}>
{#snippet menuFooter()}
{#if modelAccounts.length || selectedAccount}
<label class="block text-xs text-neutral-600 dark:text-neutral-300" for="chat-response-account">응답 계정</label>
<select id="chat-response-account" aria-label="채팅 응답 계정" title={chatAccount ? `${chatAccount.label} · ${chatAccount.host}` : '선택한 계정에 접속할 수 없습니다'} class="min-h-8 w-full rounded-lg bg-transparent text-xs text-neutral-700 dark:text-neutral-200" value={chatAccount?.key ?? ''} disabled={saving} onchange={(event) => (selectedAccount = event.currentTarget.value)}>
{#if !chatAccount}<option value="" disabled>계정에 연결할 수 없음</option>{/if}
{#each modelAccounts as account (account.key)}<option value={account.key}>{account.label} · {account.host}</option>{/each}
</select>
{/if}
{/snippet}
</ModelSelect></div>
{#if !fleetLoading && !fleet.models.length}<span class="text-xs text-neutral-500">{fleet.unreachable ? '접속 가능한 호스트에 연결된 계정이 없습니다.' : '설정에서 모델 계정을 연결해 주세요.'}</span>{/if}
<button type="button" aria-label="메시지 작업" aria-haspopup="menu" aria-expanded={actionMenuOpen} bind:this={actionTrigger} popovertarget="chat-action-menu" class="flex size-9 shrink-0 items-center justify-center rounded-full hover:bg-neutral-100 focus-visible:outline-2 focus-visible:outline-neutral-500 dark:hover:bg-neutral-800">⋯</button>
<div id="chat-action-menu" bind:this={actionMenu} popover="auto" role="menu" tabindex="-1" aria-label="메시지 작업" onkeydown={(event) => handleMenuKeydown(event, 'actions')} ontoggle={(event) => handleMenuToggle('actions', event)} class="fixed inset-auto m-0 max-h-[min(70vh,32rem)] overflow-y-auto left-0 top-0 z-50 w-64 max-w-[calc(100vw-2rem)] rounded-[14px] border border-neutral-200 bg-white p-1.5 shadow-lg dark:border-neutral-700 dark:bg-neutral-900"><button type="button" role="menuitem" disabled={readOnlyConnection || !!fileError || saving || selectedParentMissing || readingFiles || (!draft.trim() && !textFiles.length)} onclick={() => { closeMenu('actions', true); saveOnlyMessage(); }} class="min-h-11 w-full rounded-[10px] px-3 text-left text-sm hover:bg-neutral-100 disabled:opacity-40 dark:hover:bg-neutral-800">메시지만 저장</button>{#if selectedLeafId}<button type="button" role="menuitem" onclick={() => { closeMenu('actions', true); clearParent(); }} class="min-h-11 w-full rounded-[10px] px-3 text-left text-sm hover:bg-neutral-100 dark:hover:bg-neutral-800">새 시작 분기</button>{/if}</div>

</div>
<div class="flex items-center gap-2">
<SpeechDictation id={`chat-speech-${encodeURIComponent(activeChatId)}`} disabled={saving || selectedParentMissing} onappend={appendDictation} onpreview={(text) => (voicePreview = text)} />
{#if saving && !draft.trim() && !textFiles.length}
<button type="button" disabled aria-label="응답 생성 중 · 이 서버는 중지를 지원하지 않아요" title="이 서버는 응답 중지를 지원하지 않아요" class="flex size-9 items-center justify-center rounded-full bg-neutral-500 text-white"><span aria-hidden="true" class="size-4 rounded-full border-2 border-white/40 border-t-white animate-spin motion-reduce:[animation-duration:2.4s]"></span></button>
{:else}
<button
 type="submit"
 disabled={readOnlyConnection || !!fileError || saving || selectedParentMissing || readingFiles || !!voicePreview.trim() || (!draft.trim() && !textFiles.length) || !completionConfigured || !modelId || !chatAccount}
 title={voicePreview.trim() ? '음성 입력을 마친 뒤 보내세요' : readOnlyConnection ? '연결 확인 후 보낼 수 있어요' : readingFiles ? '첨부를 읽는 중이에요' : fileError ? '첨부 오류를 확인해 주세요' : '전송'}
 class="flex size-9 items-center justify-center rounded-full bg-black text-sm font-medium text-white enabled:hover:bg-neutral-800 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-neutral-500 disabled:bg-[#e6e6e8] disabled:text-neutral-500 dark:bg-white dark:text-black dark:disabled:bg-neutral-800 dark:disabled:text-neutral-400"
>
{#if saving}<span class="sr-only">생성 중</span>{:else if capabilityLoading}<span class="sr-only">상태 확인 중</span>{:else if capabilityError}<span class="sr-only">AI 상태 확인 필요</span>{:else if !completionConfigured}<span class="sr-only">AI 응답 사용 불가</span>{:else if !modelId || !chatAccount}<span class="sr-only">모델과 계정 선택 필요</span>{:else}<span class="sr-only">전송</span>{/if}<Icon name="chevron" class="size-4 -rotate-90" />
</button>
{/if}
</div>
</div>
{#if !saving && !capabilityLoading && (capabilityError || !completionConfigured)}
<p role="status" class="px-1 text-xs text-neutral-600 dark:text-neutral-300">{capabilityError ? '채팅 연결 상태를 확인할 수 없어요.' : '현재 답변을 받을 수 없어요.'}</p>
{/if}
</form>
</footer>
{/if}
{/if}
</div>
</div>

<style>
.chat-section-tab { min-height:38px; padding:0 3px; border-bottom:2px solid transparent; color:#71717a; }
.chat-section-tab[aria-pressed=true] { border-color:#2b59c3; color:inherit; font-weight:650; }
.chat-message-enter { animation: chat-message-enter 0.3s ease both; }

@keyframes chat-message-enter {
from { opacity: 0; transform: translateY(6px); }
to { opacity: 1; transform: none; }
}

.pending-dots { display: inline-flex; align-items: center; gap: 4px; }
.pending-dots > span {
width: 6px;
height: 6px;
border-radius: 9999px;
background: currentColor;
animation: pending-dot 1.1s ease-in-out infinite;
}
.think-shimmer { background: linear-gradient(90deg, #66666b 0%, #66666b 40%, #c4c4ca 50%, #66666b 60%, #66666b 100%) 0 0 / 250% 100%; -webkit-background-clip: text; background-clip: text; color: transparent; animation: think-shimmer 1.6s linear infinite; }
@keyframes think-shimmer { from { background-position: 100% 0; } to { background-position: -150% 0; } }
@media (prefers-reduced-motion: reduce) { .think-shimmer { animation: none; color: #66666b; background: none; } }
.pending-dots > span:nth-child(2) { animation-delay: 0.15s; }
.pending-dots > span:nth-child(3) { animation-delay: 0.3s; }

@keyframes pending-dot {
0%, 80%, 100% { opacity: 0.25; transform: translateY(0); }
40% { opacity: 1; transform: translateY(-3px); }
}



@media (hover: hover) and (pointer: fine) {
article .message-action-chips, article .message-actions { opacity: 0; pointer-events: none; }
article:hover .message-action-chips, article:focus-within .message-action-chips,
article:hover .message-actions, article:focus-within .message-actions,
article .message-actions:focus-within, article .message-actions[open] { opacity: 1; pointer-events: auto; }
}

@media (prefers-reduced-motion: reduce) {
.chat-message-enter { animation: none; }
.pending-dots > span { animation-name: pending-dot-fade; animation-duration: 1.6s; }
@keyframes pending-dot-fade { 0%, 80%, 100% { opacity: 0.25; } 40% { opacity: 1; } }
}
</style>
