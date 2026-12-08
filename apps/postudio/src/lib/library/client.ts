/** Frozen Phase 1 library contract. Requests always target the current owner origin. */
export interface PaperSummary {
 paperId: string; title: string; authors: string[]; arxivId: string | null; doi: string | null;
 publishedAt: string | null; venue: string | null; sourceUrl: string | null;
 saved: boolean; lastActivityAtUnixMs: number;
}
export interface PaperActivity { activityId: string; kind: 'discovered' | 'body_read' | 'opened' | 'cited'; chatId: string | null; messageId: string | null; atUnixMs: number; }
export interface PaperNote { noteId: string; text: string; atUnixMs: number; updatedAtUnixMs: number; }
export interface PaperDetail { paper: PaperSummary; activities: PaperActivity[]; notes: PaperNote[]; }
export interface PaperList { papers: PaperSummary[]; nextCursor: string | null; }
export interface ListOptions { q?: string; state?: 'discovered' | 'saved'; limit?: number; cursor?: string; }
export interface ArchiveRequest { requestId: string; paperIds: string[]; }
export interface ArchiveResult { paperId: string; status: 'saved' | 'already_saved' | 'failed'; error?: string; }
export interface ArchiveResponse { requestId: string; results: ArchiveResult[]; }
export interface LibraryClient {
 list(options?: ListOptions): Promise<PaperList>;
 detail(paperId: string): Promise<PaperDetail>;
 archive(request: ArchiveRequest): Promise<ArchiveResponse>;
}
export interface ReferenceOccurrence {
 sourcePaperVersionId: string; citationKey: string; rawText: string; pageIndex: number | null;
 title: string | null; authors: string[]; year: string | null; doi: string | null; arxivId: string | null;
}
export interface ReferenceResolution {
 status: 'found' | 'not_found' | 'ambiguous' | 'unavailable'; targetPaperId: string | null;
 candidates: { paper: PaperSummary; evidence: ('exact_doi' | 'exact_arxiv' | 'possible_metadata')[] }[];
 reason: string; candidatesTruncated: boolean;
}
/** Separate from fixture LibraryClient: fixtures never simulate successful reference extraction. */
export async function resolveReference(occurrence: ReferenceOccurrence, fetcher: typeof fetch = fetch): Promise<ReferenceResolution> {
 const response = await fetcher('/api/library/references/resolve', {
  method: 'POST', credentials: 'same-origin', headers: { 'Content-Type': 'application/json' },
  body: JSON.stringify(occurrence), signal: AbortSignal.timeout(20_000)
 });
 if (!response.ok) throw new LibraryError(response.status, 'reference_lookup_failed');
 return response.json() as Promise<ReferenceResolution>;
}
export class LibraryError extends Error {
 constructor(public status: number, public code: string) { super(code); this.name = 'LibraryError'; }
}
export function archiveRequest(paperIds: string[], requestId: string = crypto.randomUUID()): ArchiveRequest {
 const unique = [...new Set(paperIds)];
 if (!unique.length || unique.length > 50) throw new LibraryError(400, 'invalid_batch_size');
 return { requestId, paperIds: unique };
}
export function libraryClient(fetcher: typeof fetch = fetch): LibraryClient {
 async function request<T>(path: string, body?: ArchiveRequest): Promise<T> {
  const response = await fetcher(path, {
   method: body ? 'POST' : 'GET', credentials: 'same-origin',
   headers: body ? { 'Content-Type': 'application/json' } : undefined,
   body: body ? JSON.stringify(body) : undefined, signal: AbortSignal.timeout(20_000)
  });
  if (!response.ok) {
   let code = 'library_request_failed';
   try { const data = await response.json(); if (typeof data.error === 'string') code = data.error; } catch { /* Never expose upstream HTML. */ }
   throw new LibraryError(response.status, code);
  }
  return response.json() as Promise<T>;
 }
 return {
  list(options = {}) {
   const limit = options.limit ?? 25;
   if (!Number.isInteger(limit) || limit < 1 || limit > 50) throw new LibraryError(400, 'invalid_limit');
   const query = new URLSearchParams({ state: options.state ?? 'discovered', limit: String(limit) });
   if (options.q) query.set('q', options.q);
   if (options.cursor) query.set('cursor', options.cursor);
   return request<PaperList>(`/api/library/papers?${query}`);
  },
  detail: (paperId) => request<PaperDetail>(`/api/library/papers/${encodeURIComponent(paperId)}`),
  archive: (body) => {
   const normalized = archiveRequest(body.paperIds, body.requestId);
   return request<ArchiveResponse>('/api/library/archive-batches', normalized);
  }
 };
}
export function pdfUrl(arxivId: string | null): string | null {
 return arxivId && /^\d{4}\.\d{4,5}(?:v[1-9]\d*)?$/.test(arxivId)
  ? `/api/library/pdf/arxiv/${encodeURIComponent(arxivId)}` : null;
}
export function paperViewerLink(value: string): string | undefined {
 try {
  const url = new URL(value);
  if (url.protocol !== 'https:' || url.username || url.password || url.port || !['arxiv.org', 'www.arxiv.org', 'alphaxiv.org', 'www.alphaxiv.org'].includes(url.hostname)) return;
  const id = /^\/(?:abs|pdf|html)\/(\d{4}\.\d{4,5}(?:v[1-9]\d*)?)(?:\.pdf)?\/?$/.exec(url.pathname)?.[1];
  if (id && id.length <= 32) return `/library?arxiv=${encodeURIComponent(id)}`;
 } catch { /* Leave non-paper links unchanged. */ }
}

/** Opening an older chat citation must not create an unverified library record. */
export async function paperForViewer(client: LibraryClient, id: string): Promise<PaperSummary | null> {
 if (!pdfUrl(id) || id.length > 32) return null;
 const canonical = id.replace(/v[1-9]\d*$/, '');
 try {
  const { papers } = await client.list({ q: canonical, limit: 50 });
  const match = papers.find((paper) => paper.arxivId?.replace(/v[1-9]\d*$/, '') === canonical);
  if (match) return { ...match, arxivId: id };
 } catch { /* The verified public-ID reader can still try the same-origin PDF endpoint. */ }
 return { paperId: `preview:${id}`, title: `arXiv ${id}`, arxivId: id, authors: [], doi: null, publishedAt: null, venue: null, sourceUrl: `https://arxiv.org/abs/${id}`, saved: false, lastActivityAtUnixMs: 0 };
}

export function safeSourceUrl(value: string | null): string | null {
 if (!value) return null;
 try { const url = new URL(value); return url.protocol === 'https:' && !url.username && !url.password ? url.href : null; } catch { return null; }
}
export function activityUrl(activity: PaperActivity): string | null {
 // The existing chat route has no stable message-anchor contract yet.
 return activity.chatId ? `/c/${encodeURIComponent(activity.chatId)}` : null;
}
export function errorMessage(error: unknown): string {
 if (error instanceof LibraryError) {
  if (error.status === 404) return '문헌을 찾을 수 없거나 접근 권한이 없어요.';
  if (error.status === 401 || error.status === 403) return '이 기기의 서재 접근 권한을 확인해 주세요.';
  if (error.status === 409) return '이 요청 ID의 선택 항목이 달라졌어요. 기존 결과를 확인해 주세요.';
  return `서재 요청 실패 (${error.code})`;
 }
 return '서재에 연결할 수 없어요. 로컬 서버 연결을 확인하고 다시 시도해 주세요.';
}

/** PDFs the owner uploads for papers the server cannot fetch (paywalled, no arXiv copy). Local only. */
export const MAX_UPLOAD_PDF = 40 * 1024 * 1024;
export type UploadedPdf = { hasPdf: boolean; size?: number };
const paperPdfPath = (paperId: string) => `/api/library/papers/${encodeURIComponent(paperId)}`;
async function uploadError(response: Response): Promise<Error> {
	const code = await response.json().then((body: { error?: string }) => body.error).catch(() => undefined);
	const messages: Record<string, string> = {
		not_a_pdf: 'PDF 파일이 아니에요.', pdf_too_large: 'PDF가 40 MiB를 넘어요.', pdf_quota_exceeded: '올린 PDF 저장 한도에 도달했어요.',
		paper_not_found: '서재에서 이 논문을 찾을 수 없어요.', invalid_base64: '파일을 읽지 못했어요.'
	};
	return new Error(messages[code ?? ''] ?? `PDF를 처리하지 못했어요 (${response.status}).`);
}
export async function paperPdfStatus(paperId: string, signal?: AbortSignal): Promise<UploadedPdf> {
	const response = await fetch(`${paperPdfPath(paperId)}/pdf-status`, { signal });
	if (!response.ok) throw await uploadError(response);
	return (await response.json()) as UploadedPdf;
}
function base64Of(file: Blob): Promise<string> {
	return new Promise((resolve, reject) => {
		const reader = new FileReader();
		reader.onerror = () => reject(new Error('파일을 읽지 못했어요.'));
		reader.onload = () => resolve(String(reader.result).slice(String(reader.result).indexOf(',') + 1));
		reader.readAsDataURL(file);
	});
}
export async function uploadPaperPdf(paperId: string, file: File): Promise<UploadedPdf> {
	if (file.size > MAX_UPLOAD_PDF) throw new Error('PDF가 40 MiB를 넘어요.');
	const head = new TextDecoder().decode(await file.slice(0, 5).arrayBuffer());
	if (head !== '%PDF-') throw new Error('PDF 파일이 아니에요.');
	const response = await fetch(`${paperPdfPath(paperId)}/pdf`, {
		method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ dataBase64: await base64Of(file) })
	});
	if (!response.ok) throw await uploadError(response);
	return (await response.json()) as UploadedPdf;
}
export async function deletePaperPdf(paperId: string): Promise<void> {
	const response = await fetch(`${paperPdfPath(paperId)}/pdf`, { method: 'DELETE', headers: { 'Content-Type': 'application/json' } });
	if (!response.ok && response.status !== 404) throw await uploadError(response);
}
