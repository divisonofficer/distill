import type { TextFileIn } from './types';

// General chat's wire format only carries text files. A PDF is read in the browser (the reader's own
// PDF.js) and sent as page-marked text, so it needs no server support and the file itself never leaves.
export const CHAT_ATTACHMENT_HELP = 'TXT · MD · PDF(텍스트 추출) · 최대 10개 · 텍스트 전체 1 MiB';
export const CHAT_MAX_FILES = 10;
export const CHAT_MAX_BYTES = 1024 * 1024;
export const CHAT_MAX_PDF_BYTES = 40 * 1024 * 1024;

/** One string per page (index 0 = page 1), stopping early once `maxBytes` of text is exceeded. */
export type PdfPageReader = (file: File, maxBytes: number) => Promise<{ pages: string[]; pageCount: number }>;

/** Page markers let the model cite a page; the header says the text was extracted, not typed. */
export function pdfPagesToText(name: string, pages: string[], pageCount = pages.length): string {
 const body = pages.map((page, index) => `[${index + 1}쪽]\n${page}`).join('\n\n');
 return `[PDF에서 추출한 텍스트: ${name} · ${pageCount}쪽. 표·수식·그림은 글자로만 남아요.]\n\n${body}\n`;
}

export const readPdfPages: PdfPageReader = async (file, maxBytes) => {
 // Dynamic imports keep browser-only PDF.js out of SSR and out of the initial bundle.
 const [pdfjs, worker] = await Promise.all([import('pdfjs-dist'), import('pdfjs-dist/build/pdf.worker.min.mjs?url')]);
 const workerUrl = new URL(worker.default, window.location.origin);
 workerUrl.searchParams.set('serve', 'module');
 pdfjs.GlobalWorkerOptions.workerSrc = workerUrl.href;
 const task = pdfjs.getDocument({ data: new Uint8Array(await file.arrayBuffer()), enableXfa: false, useWasm: false, useSystemFonts: true });
 try {
  const document = await task.promise;
  const pages: string[] = [];
  let bytes = 0;
  for (let number = 1; number <= document.numPages; number++) {
   const content = await (await document.getPage(number)).getTextContent();
   let text = '';
   for (const item of content.items) if ('str' in item) text += item.str + (item.hasEOL ? '\n' : '');
   text = text.replace(/[ \t]+\n/g, '\n').replace(/\n{3,}/g, '\n\n').trim();
   pages.push(text);
   bytes += new TextEncoder().encode(text).byteLength;
   if (bytes > maxBytes) break;
  }
  return { pages, pageCount: document.numPages };
 } finally { void task.destroy(); }
};

export async function readChatTextFiles(files: File[], current: TextFileIn[], pdfReader: PdfPageReader = readPdfPages): Promise<{ files: TextFileIn[]; error: string }> {
 const accepted = [...current];
 const errors: string[] = [];
 let total = accepted.reduce((sum, file) => sum + new TextEncoder().encode(file.text).byteLength, 0);
 for (const file of files) {
  try {
   const isPdf = /\.pdf$/i.test(file.name);
   if (!isPdf && !/\.(txt|md)$/i.test(file.name)) throw new Error('지원하지 않는 형식이에요. TXT/MD/PDF 파일만 첨부할 수 있어요.');
   if (accepted.length >= CHAT_MAX_FILES) throw new Error('최대 10개까지 첨부할 수 있어요.');
   if (isPdf) {
    if (file.size > CHAT_MAX_PDF_BYTES) throw new Error('PDF는 40 MiB까지 첨부할 수 있어요.');
    const room = CHAT_MAX_BYTES - total;
    const { pages, pageCount } = await pdfReader(file, room);
    if (!pages.some((page) => page.trim())) throw new Error('글자를 읽을 수 없는 PDF예요. 스캔본이면 텍스트로 변환한 뒤 첨부해 주세요.');
    const text = pdfPagesToText(file.name, pages, pageCount);
    const bytes = new TextEncoder().encode(text).byteLength;
    if (pages.length < pageCount || bytes > room) throw new Error(`텍스트가 첨부 한도(1 MiB)를 넘어요 (${Math.min(pages.length, pageCount)}/${pageCount}쪽에서 초과). 필요한 쪽만 나눠서 첨부해 주세요.`);
    accepted.push({ name: `${file.name}.txt`, text });
    total += bytes;
    continue;
   }
   if (file.size > CHAT_MAX_BYTES || total + file.size > CHAT_MAX_BYTES) throw new Error('첨부 전체 크기는 1 MiB까지예요.');
   const text = await file.text();
   const bytes = new TextEncoder().encode(text).byteLength;
   if (total + bytes > CHAT_MAX_BYTES) throw new Error('첨부 전체 크기는 1 MiB까지예요.');
   if (text.includes('\0') || text.includes('�')) throw new Error('UTF-8 텍스트로 읽을 수 없어요. 파일 인코딩을 확인해 주세요.');
   accepted.push({ name: file.name, text });
   total += bytes;
  } catch (cause) {
   errors.push(`${file.name}: ${cause instanceof Error ? cause.message : '파일을 읽지 못했어요.'}`);
  }
 }
 return { files: accepted, error: errors.join(' ') };
}
