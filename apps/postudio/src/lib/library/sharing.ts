export interface SharingStatus {
 enabled: boolean;
 scope: 'captures_only';
 libraryId?: string;
 localOrigin?: string;
 approvedPeers?: Record<string, number>;
 frontiers?: Record<string, number>;
}
export interface LibraryPeer { nodeId: string; origin: string }
export interface SharingCode { libraryId: string; epoch: number }
const idPattern = /^[a-zA-Z0-9_-]{1,128}$/;
const nodePattern = /^[a-f0-9]{64}$/;

export function parseSharingCode(value: string): SharingCode | null {
 const match = /^postudio-library:([a-zA-Z0-9_-]{1,128}):([1-9]\d{0,14})$/.exec(value.trim());
 if (!match) return null;
 return { libraryId:match[1], epoch:Number(match[2]) };
}
export function makeSharingCode(libraryId: string, epoch = 1): string {
 if (!idPattern.test(libraryId) || !Number.isSafeInteger(epoch) || epoch < 1 || epoch >= 1e15) return '';
 return `postudio-library:${libraryId}:${epoch}`;
}
export function sharingPeers(value: unknown): LibraryPeer[] {
 if (!value || typeof value !== 'object' || !('peers' in value) || !Array.isArray(value.peers)) return [];
 return value.peers.flatMap(peer => {
  if (!peer || typeof peer.nodeId !== 'string' || !nodePattern.test(peer.nodeId) || typeof peer.origin !== 'string') return [];
  try { return [{nodeId:peer.nodeId, origin:new URL(peer.origin).origin}]; } catch { return []; }
 });
}
export function sharingUpdate(status: SharingStatus, peers: LibraryPeer[], peerId: string, code: SharingCode) {
 if (!peers.some(peer => peer.nodeId === peerId) || !makeSharingCode(code.libraryId,code.epoch) || (status.libraryId && status.libraryId !== code.libraryId)) return null;
 const approvals = Object.fromEntries(peers.flatMap(({nodeId}) => {
  const epoch = status.approvedPeers?.[nodeId];
  return epoch ? [[nodeId,epoch]] : [];
 }));
 return { libraryId:code.libraryId, enabled:true, approvedPeers:{...approvals,[peerId]:code.epoch} };
}
