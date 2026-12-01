import { LibraryError, archiveRequest, type LibraryClient, type PaperSummary, type PaperDetail, type ArchiveResponse } from './client';

/** Synthetic, local-only development data. Never fallback to this on an API error. */
export const fixturePapers: PaperSummary[] = [
 { paperId: 'fixture-attention', title: 'Attention Is All You Need', authors: ['Ashish Vaswani', 'Noam Shazeer'], arxivId: '1706.03762', doi: null, publishedAt: '2017-06-12', venue: 'NeurIPS', sourceUrl: 'https://arxiv.org/abs/1706.03762', saved: false, lastActivityAtUnixMs: 1710000000000 },
 { paperId: 'fixture-saved', title: 'A synthetic saved reference', authors: ['Fixture Author'], arxivId: null, doi: '10.0000/fixture', publishedAt: null, venue: null, sourceUrl: null, saved: true, lastActivityAtUnixMs: 1709000000000 },
 { paperId: 'fixture-failure', title: 'Synthetic archive failure', authors: ['Test Author'], arxivId: null, doi: null, publishedAt: null, venue: null, sourceUrl: null, saved: false, lastActivityAtUnixMs: 1708000000000 }
];
export function fixtureLibraryClient(): LibraryClient {
 const papers = structuredClone(fixturePapers);
 const batches = new Map<string, { selection: string; response: ArchiveResponse }>();
 return {
  async list(options = {}) {
   const limit = options.limit ?? 25;
   if (!Number.isInteger(limit) || limit < 1 || limit > 50) throw new LibraryError(400, 'invalid_limit');
   const q = (options.q ?? '').trim().toLowerCase();
   const rows = papers.filter((p) => (options.state !== 'saved' || p.saved) && [p.title, ...p.authors, p.arxivId, p.doi].join(' ').toLowerCase().includes(q))
    .sort((a, b) => b.lastActivityAtUnixMs - a.lastActivityAtUnixMs || a.paperId.localeCompare(b.paperId));
   let offset = 0;
   if (options.cursor) {
    const index = rows.findIndex((p) => `after:${p.paperId}` === options.cursor);
    if (index < 0) throw new LibraryError(400, 'invalid_cursor');
    offset = index + 1;
   }
   const page = rows.slice(offset, offset + limit);
   return structuredClone({ papers: page, nextCursor: offset + limit < rows.length ? `after:${page.at(-1)!.paperId}` : null });
  },
  async detail(paperId) {
   const paper = papers.find((p) => p.paperId === paperId);
   if (!paper) throw new LibraryError(404, 'paper_not_found');
   const detail: PaperDetail = { paper, activities: [{ activityId: `fixture-event:${paperId}`, kind: 'discovered', chatId: null, messageId: null, atUnixMs: paper.lastActivityAtUnixMs }], notes: paperId === 'fixture-attention' ? [{ noteId: 'fixture-note', text: '예시 메모입니다. 실제 채팅이나 동기화 기록이 아닙니다.', atUnixMs: 1710000000000, updatedAtUnixMs: 1710000000000 }] : [] };
   return structuredClone(detail);
  },
  async archive(request) {
   const normalized = archiveRequest(request.paperIds, request.requestId);
   const selection = JSON.stringify([...normalized.paperIds].sort());
   const prior = batches.get(request.requestId);
   if (prior) {
    if (selection !== prior.selection) throw new LibraryError(409, 'request_id_conflict');
    return structuredClone(prior.response);
   }
   const response: ArchiveResponse = { requestId: request.requestId, results: normalized.paperIds.map((paperId) => {
    const paper = papers.find((p) => p.paperId === paperId);
    if (!paper || paperId === 'fixture-failure') return { paperId, status: 'failed', error: paper ? 'fixture_failure' : 'paper_not_found' };
    const status = paper.saved ? 'already_saved' : 'saved';
    paper.saved = true;
    return { paperId, status };
   }) };
   batches.set(request.requestId, { selection, response: structuredClone(response) });
   return structuredClone(response);
  }
 };
}
