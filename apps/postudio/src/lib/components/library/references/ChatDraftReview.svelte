<script lang="ts">
 import { onMount } from 'svelte';
 import { getJson } from '$lib/api';
 import { parseChatList, chatDisplayTitle, getChatDraftSnapshot, type ChatSummary, type ChatDraftSnapshot } from '$lib/chats';
 import { appendReferenceDraft, referenceDraftText } from '$lib/library/reference-chat-draft';
 import type { ReferenceSearchDraft } from './reference-draft.js';
 let { draft, oncancel }: { draft: ReferenceSearchDraft; oncancel: () => void } = $props();
 let chats = $state.raw<ChatSummary[]>([]), loading = $state(true), error = $state('');
 let selected = $state(''), snapshot = $state.raw<ChatDraftSnapshot | null>(null);
 let consent = $state(false), preparedChat = $state('');
 onMount(() => {
  let cancelled = false;
  void getJson<unknown>('/api/chats').then((value) => { if (!cancelled) chats = parseChatList(value); })
   .catch(() => { if (!cancelled) error = 'Could not load existing chats. No draft was changed.'; })
   .finally(() => { if (!cancelled) loading = false; });
  return () => { cancelled = true; };
 });
 function choose() {
  snapshot = selected ? getChatDraftSnapshot(selected) : null;
  consent = false; preparedChat = ''; error = '';
 }
 function prepare() {
  if (!snapshot || !chats.some((c) => c.chatId === selected)) return;
  const result = appendReferenceDraft(selected, draft, snapshot, consent);
  if (result === 'prepared') { preparedChat = selected; snapshot = null; }
  else {
   error = result === 'changed' ? 'The chat draft changed during review. Review its current text and consent again.'
    : result === 'editing' ? 'Finish or cancel the existing edit/fork in this chat first. No draft was changed.'
    : 'Consent is required to append to the existing draft.';
   snapshot = getChatDraftSnapshot(selected); consent = false;
  }
 }
</script>
<section aria-label="Review external-search draft" class="draft-review">
 <h3>Review external-search draft</h3>
 <p>This changes only the selected chat composer. Nothing is sent and no external search runs until you send in chat. Public metadata only; source selection and private notes are excluded.</p>
 <label>Draft preview<textarea readonly rows="7" value={referenceDraftText(draft)}></textarea></label>
 <label>Existing chat<select bind:value={selected} onchange={choose} disabled={loading || !!preparedChat}>
  <option value="">{loading ? 'Loading chats…' : 'Choose an existing chat'}</option>
  {#each chats as chat (chat.chatId)}<option value={chat.chatId}>{chatDisplayTitle(chat)}</option>{/each}
 </select></label>
 {#if !loading && !chats.length}<p>No existing chats available. Create a chat separately, then try again.</p>{/if}
 {#if snapshot?.text}
  <label>Existing draft (kept unchanged)<textarea readonly rows="3" value={snapshot.text}></textarea></label>
  <label class="consent"><input type="checkbox" bind:checked={consent} />Append this reference-search draft after my existing draft; do not replace it.</label>
 {/if}
 {#if error}<p role="alert">{error}</p>{/if}
 {#if preparedChat}
  <p role="status">Draft prepared, not sent. Your reader stays open here until you navigate.</p>
  <a href={`/c/${encodeURIComponent(preparedChat)}`}>Open selected chat to review and send</a>
 {:else}
  <button type="button" disabled={!selected || !snapshot || (!!snapshot.text.trim() && !consent)} onclick={prepare}>Prepare in selected chat · do not send</button>
 {/if}
 <button type="button" onclick={oncancel}>Close draft review</button>
</section>
<style>
 .draft-review { margin-block: 1rem; padding: .75rem; border: 1px solid #888; border-radius: .25rem; }
 h3 { font-weight: 600; } p { margin-block: .5rem; } label { display: grid; gap: .25rem; margin-block: .5rem; }
 textarea, select, button { width: 100%; padding: .5rem; border: 1px solid #888; border-radius: .25rem; background: transparent; font: inherit; }
 .consent { display: flex; align-items: start; gap: .5rem; } .consent input { margin-top: .2rem; }
 button { margin-block: .25rem; cursor: pointer; } button:disabled { opacity: .5; cursor: not-allowed; }
 :is(textarea,select,button,a,input):focus-visible { outline: 2px solid #2b59c3; outline-offset: 2px; }
</style>
