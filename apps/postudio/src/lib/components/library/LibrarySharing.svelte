<script lang="ts">
 import { onMount } from 'svelte';
 import { getJson } from '$lib/api';
 import { makeSharingCode, parseSharingCode, sharingPeers, sharingUpdate, type SharingStatus, type LibraryPeer } from '$lib/library/sharing';

 let status = $state.raw<SharingStatus | null>(null);
 let peers = $state.raw<LibraryPeer[]>([]);
 let open = $state(false), busy = $state(false), readFailed = $state(false), error = $state(''), note = $state('');
 let peerId = $state(''), code = $state('');
 const parsed = $derived(parseSharingCode(code));
 const valid = $derived(status && parsed ? sharingUpdate(status, peers, peerId, parsed) : null);
 const approved = $derived(peers.filter(peer => !!status?.approvedPeers?.[peer.nodeId]));
 const received = $derived(Object.entries(status?.frontiers ?? {}).reduce((sum,[id,n]) => sum + (id !== status?.localOrigin ? n : 0), 0));
 let revision = 0;
 async function refresh() {
  const request = ++revision;
  try {
   const [sharing, connections] = await Promise.all([getJson<SharingStatus>('/api/library/sharing', undefined, 6000),getJson<unknown>('/api/connections', undefined, 6000)]);
   if (request !== revision) return;
   if (sharing.scope !== 'captures_only' || typeof sharing.enabled !== 'boolean') throw new Error('Unknown sharing status');
   status = sharing; peers = sharingPeers(connections); readFailed = false;
   if (!peers.some(peer => peer.nodeId === peerId)) peerId = peers.length === 1 ? peers[0].nodeId : '';
  } catch { if (request === revision) readFailed = true; }
 }
 onMount(() => {
  void refresh();
  const poll = window.setInterval(() => { if (open && !busy && !document.hidden) void refresh(); }, 15000);
  return () => { window.clearInterval(poll); revision++; };
 });
 function generate() {
  if (!status || busy || readFailed) return;
  code = makeSharingCode(status.libraryId || crypto.randomUUID(), Date.now());
  error = ''; note = '같은 코드를 상대 기기에서도 입력해 주세요.';
 }
 async function copy() {
  try { await navigator.clipboard.writeText(code); note = '서재 코드를 복사했어요.'; }
  catch { note = '코드 입력칸의 내용을 직접 복사해 주세요.'; }
 }
 async function change(value: {libraryId:string; enabled:boolean; approvedPeers:Record<string,number>}, success: string) {
  if (busy || readFailed) return;
  busy = true; error = ''; note = '';
  try {
   const result = await fetch('/api/library/sharing', {method:'PUT', credentials:'same-origin', headers:{'Content-Type':'application/json'}, body:JSON.stringify(value), signal:AbortSignal.timeout(9000)});
   if (!result.ok) { error = result.status === 409 ? '이미 연결된 서재이거나 지난 승인 코드예요. 같은 서재의 새 코드로 확인해 주세요.' : '공유 설정을 저장하지 못했어요.'; return; }
   note = success;
  } catch { error = '저장 결과를 확인하지 못했어요. 상태를 다시 확인해 주세요.'; }
  finally { await refresh(); busy = false; }
 }
 function updatePeer(value: LibraryPeer, revoke = false) {
  if (!status?.libraryId || !status.approvedPeers?.[value.nodeId]) return;
  const approvals = Object.fromEntries(approved.flatMap(p => !revoke || p.nodeId !== value.nodeId ? [[p.nodeId,status?.approvedPeers?.[p.nodeId] ?? 0]] : []));
  void change({libraryId:status.libraryId,enabled:status.enabled && Object.keys(approvals).length > 0,approvedPeers:approvals}, '이 기기의 서재 공유 승인을 해제했어요. 이미 받은 기록은 남습니다.');
 }
 function pause() {
  if (!status?.libraryId) return;
  const approvals = Object.fromEntries(approved.map(p => [p.nodeId,status?.approvedPeers?.[p.nodeId] ?? 0]));
  void change({libraryId:status.libraryId,enabled:!status.enabled,approvedPeers:approvals}, status.enabled ? '서재 공유를 일시정지했어요.' : '서재 공유를 다시 켰어요.');
 }
</script>

<details class="sharing" bind:open>
 <summary><span>서재 동기화</span><span class="status" class:enabled={!!status?.enabled && !readFailed}>{readFailed ? '상태 확인 불가' : !status ? '확인 중' : status.enabled ? '공유 켜짐' : '이 기기에만 저장'}</span></summary>
 <div class="body">
  <p>논문 정보와 수집 기록만 공유합니다. PDF, 보관 상태, 메모, 읽던 위치는 아직 공유하지 않아요.</p>
  {#if readFailed}<p role="status">서재 공유 상태를 확인할 수 없어요.</p><button type="button" onclick={refresh}>다시 확인</button>
  {:else if status}
   {#if !peers.length}<p>먼저 연결 설정에서 공유할 기기를 페어링해 주세요.</p><a href="/settings">연결 설정</a>
   {:else}
    {#if approved.length}
     <ul class="approved" aria-label="승인된 기기">
      {#each approved as peer (peer.nodeId)}
       <li><span title={peer.origin}>{new URL(peer.origin).host}</span><button type="button" disabled={busy} onclick={() => updatePeer(peer, true)}>승인 해제</button></li>
      {/each}
     </ul>
     <p class="received">다른 기기에서 받은 수집 기록 {received}건. 두 기기가 모두 승인해야 새 기록이 들어옵니다.</p>
     <button type="button" disabled={busy} onclick={pause}>{status.enabled ? '공유 일시정지' : '공유 다시 켜기'}</button>
    {/if}
    <form onsubmit={(event) => { event.preventDefault(); if (valid) void change(valid, '이 기기에서 승인했어요. 상대 기기에서도 같은 코드로 승인해 주세요.'); }}>
     <label>공유할 기기<select bind:value={peerId} disabled={busy}><option value="">기기 선택</option>{#each peers as peer (peer.nodeId)}<option value={peer.nodeId}>{new URL(peer.origin).host}</option>{/each}</select></label>
     <label>서재 코드<input bind:value={code} placeholder="상대 기기의 코드를 붙여넣기" maxlength="170" disabled={busy} autocomplete="off" /></label>
     <div class="actions"><button type="button" disabled={busy} onclick={generate}>코드 만들기</button><button type="button" disabled={!parsed || busy} onclick={copy}>복사</button><button type="submit" class="primary" disabled={!valid || busy}>{busy ? '저장 중…' : '이 기기에서 공유 승인'}</button></div>
     {#if parsed && status.libraryId && parsed.libraryId !== status.libraryId}<p role="status">이미 등록된 공유 서재의 코드와 달라요. 기존 공유 서재에서 만든 코드를 사용해 주세요.</p>{/if}
    </form>
   {/if}
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if note}<p role="status">{note}</p>{/if}
 </div>
</details>

<style>
 .sharing { border:1px solid #e6e6e8; border-radius:10px; margin-block:.65rem; font-size:13px; }
 summary { cursor:pointer; padding:7px 10px; font-weight:650; }
 .status { display:inline-flex; margin-inline-start:8px; border-radius:6px; padding:1px 6px; background:#f4f4f5; color:#55555a; font-size:11px; }
 .status.enabled { background:#e6f4ec; color:#17693f; }
 .body { padding:2px 10px 10px; }
 p { margin:5px 0; }
 .received { color:#61616a; }
 .approved { margin:6px 0; list-style:none; padding:0; }
 .approved li { display:flex; align-items:center; justify-content:space-between; gap:5px; }
 .approved span { min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
 form { display:grid; gap:6px; border-top:1px solid #e6e6e8; margin-top:8px; padding-top:8px; }
 label { display:grid; gap:3px; font-weight:600; }
 input,select,button { border:1px solid #dcdce0; border-radius:6px; padding:4px 8px; color:inherit; background:transparent; min-width:0; }
 .actions { display:flex; flex-wrap:wrap; gap:5px; }
 .primary { background:#e8eefc; color:#1f48a3; }
 button:disabled { opacity:.5; }
 .error { color:#a32727; }
 a { color:#1f48a3; text-decoration:underline; }
 :global(.dark) .sharing,:global(.dark) form,:global(.dark) :is(input,select,button) { border-color:#3f3f46; }
 :global(.dark) .received { color:#a1a1aa; }
 :global(.dark) .error { color:#fca5a5; }
 :global(.dark) a { color:#a4baf0; }
</style>
