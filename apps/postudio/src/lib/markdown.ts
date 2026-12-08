import DOMPurify from 'dompurify';
import { Marked, type MarkedExtension } from 'marked';
import markedCjkFriendly from 'marked-cjk-friendly';
import { escapeHtml as esc, mathExtension } from './markdown-math';
import { renderCodeBlock } from './markdown-code';

const options: MarkedExtension = {
	gfm: true,
	breaks: true,
	renderer: {
		image({ href, text }) {
			if (!/^arXiv 원문 그림 \d{1,3}$/.test(text)) return false;
			try {
				const url = new URL(href);
				if (url.origin !== 'https://arxiv.org' || url.username || url.password || url.search || url.hash || !/^\/html\/[A-Za-z0-9._/-]+\.(?:png|jpe?g|webp)$/i.test(url.pathname)) return '';
				return `<img src="${esc(url.href)}" alt="${esc(text)}" loading="lazy" decoding="async" referrerpolicy="no-referrer">`;
			} catch { return ''; }
		},
		table({ header, rows, align }) {
			const numeric = header.map((_, index) => {
				const values = rows.map((row) => row[index]?.text.trim() ?? '').filter(Boolean);
				return align[index] === 'right' || (align[index] == null && values.length > 0 && values.every((value) => /^[+−-]?(?:\d{1,3}(?:,\d{3})+|\d+)(?:\.\d+)?(?:%|°)?$/.test(value)));
			});
			const rowHtml = (cells: typeof header, head = false) => `<tr>${cells.map((cell, index) => {
				const tag = head ? 'th' : 'td';
				const alignment = numeric[index] ? 'num' : align[index] === 'center' ? 'center' : '';
				return `<${tag}${head ? ' scope="col"' : ''}${alignment ? ` class="${alignment}"` : ''}>${this.parser.parseInline(cell.tokens)}</${tag}>`;
			}).join('')}</tr>`;
			return `<div class="table-wrap" role="region" aria-label="표" tabindex="0"><table><thead>${rowHtml(header, true)}</thead><tbody>${rows.map((row) => rowHtml(row)).join('')}</tbody></table></div>\n`;
		},
		code(token) { return renderCodeBlock(token); },
		html({ text }) { return esc(text); },
		link({ href, title, tokens }) {
			const inner = this.parser.parseInline(tokens);
			// A paper link goes to the in-app PDF viewer first; the original web page stays one small click away.
			const arxivId = arxivIdFromUrl(href);
			if (arxivId) return `<a href="/library?arxiv=${encodeURIComponent(arxivId)}" data-paper-arxiv="${arxivId}" title="PDF 뷰어에서 열기"${title ? ` data-title="${esc(title)}"` : ''}>${inner}</a><a class="paper-web" href="${esc(href)}" target="_blank" rel="noopener noreferrer" aria-label="원문 웹페이지 열기" title="원문 웹페이지 ${esc(href)}">↗</a>`;
			return `<a href="${esc(href)}"${title ? ` title="${esc(title)}"` : ''} rel="noopener noreferrer">${inner}</a>`;
		}
	}
};
const md = new Marked(options, markedCjkFriendly(), mathExtension());

/** The arXiv ID in an arxiv.org / alphaxiv.org abstract, PDF or HTML link, else undefined. */
export function arxivIdFromUrl(value: string): string | undefined {
	try {
		const url = new URL(value);
		if (url.protocol !== 'https:' || url.username || url.password || url.port || !['arxiv.org', 'www.arxiv.org', 'alphaxiv.org', 'www.alphaxiv.org'].includes(url.hostname)) return;
		return /^\/(?:abs|pdf|html)\/(\d{4}\.\d{4,5}(?:v[1-9]\d*)?)(?:\.pdf)?\/?$/.exec(url.pathname)?.[1];
	} catch { return; }
}

export function citationUrlKey(value: string): string | undefined {
	try {
		const url = new URL(value);
		if (!['https:', 'http:'].includes(url.protocol) || url.username || url.password) return;
		if (['arxiv.org', 'www.arxiv.org', 'alphaxiv.org', 'www.alphaxiv.org'].includes(url.hostname)) {
			const paper = url.pathname.match(/^\/(?:abs|pdf|overview)\/([\w./-]+)$/)?.[1];
			if (paper) return `arxiv:${paper.replace(/\.pdf$/, '').replace(/v\d+$/, '')}`;
		}
		url.hash = '';
		return url.href;
	} catch { /* Not an absolute public URL. */ }
}


const PENDING_CHIP = '[[POSTUDIO_PAGE_LINK_PENDING]]';
// The server stores each page citation on its own line so it cannot break a table/list/equation,
// which renders as one paragraph per chip. Reading flow wants them at the end of the sentence they
// support: move chip-only paragraphs into the preceding text block (paragraph or list item).
const CHIP_ONLY = /<p>((?:(?:<button type="button" data-page-evidence="\d+"[\s\S]*?<\/button>|<span class="paper-evidence-inline paper-evidence-pending"[^>]*>[^<]*<\/span>)\s*)+)<\/p>\n?/g;
const LIST_ENDS = ['</p>\n</li>\n</ol>\n', '</p>\n</li>\n</ul>\n', '</li>\n</ol>\n', '</li>\n</ul>\n'];
export function inlineEvidenceChips(html: string): string {
	if (!html.includes('data-page-evidence') && !html.includes('paper-evidence-pending')) return html;
	let out = '';
	let last = 0;
	for (const match of html.matchAll(CHIP_ONLY)) {
		out += html.slice(last, match.index);
		last = match.index + match[0].length;
		const chips = ` ${match[1].trim()}`;
		const listEnd = LIST_ENDS.find((end) => out.endsWith(end));
		if (listEnd) {
			const tail = listEnd.startsWith('</p>') ? listEnd.slice(4) : listEnd;
			const body = out.slice(0, out.length - listEnd.length);
			out = listEnd.startsWith('</p>') ? `${body}${chips}</p>${tail}` : `${body}${chips}${listEnd}`;
		} else if (out.endsWith('</p>\n') && !out.slice(out.lastIndexOf('<p>')).includes('katex-display')) {
			out = `${out.slice(0, -'</p>\n'.length)}${chips}</p>\n`;
		} else out += match[0];
	}
	return out + html.slice(last);
}
// "12쪽" / "3–4쪽" in prose become buttons that show that page of the open paper. Only plain text is
// touched: never link text, code, existing buttons (citation chips) or math.
const PAGE_MENTION = /(?<![\d.])(\d{1,3})(?:\s*[–—~-]\s*\d{1,3})?\s*쪽/g;
const SKIP_TAGS = new Set(['a', 'button', 'code', 'pre', 'script', 'style', 'svg', 'math']);
export function linkPageMentions(html: string): string {
	if (!html.includes('쪽')) return html;
	let skip = 0;
	return html.split(/(<[^>]*>)/).map((part) => {
		if (part.startsWith('<')) {
			const tag = /^<\/?([a-z0-9]+)/i.exec(part)?.[1]?.toLowerCase();
			if (tag && SKIP_TAGS.has(tag) && !part.endsWith('/>')) skip += part.startsWith('</') ? -1 : 1;
			if (part.includes('class="katex')) skip += part.startsWith('</') ? 0 : 1000;
			return part;
		}
		if (skip > 0 || !part.includes('쪽')) return part;
		return part.replace(PAGE_MENTION, (match, page: string) => `<button type="button" class="page-link" data-page-jump="${Number(page)}">${match}</button>`);
	}).join('');
}

/** Markdown to HTML. Output is always sanitized before it reaches `{@html}`. */
export function renderMarkdown(src: string, citations: readonly { url: string }[] = [], evidencePage?: number, pageCitations: readonly {page:number;quote:string|null}[] = [], pageLinks = false): string {
	const indices = new Map(citations.map((source, index) => [citationUrlKey(source.url), index + 1]));
	const pending = src.includes(PENDING_CHIP);
	const parser = citations.length || evidencePage || pageCitations.length || pending ? new Marked(options, markedCjkFriendly(), mathExtension(), { renderer: {
		link({ href, text, tokens }) {
			const key = citationUrlKey(href);
			const number = key && indices.get(key);
			if (!number) return false;
			const label = /^(?:논문 보기|원문 보기|출처|\[?\d+\]?)$/.test(text.trim()) ? '' : this.parser.parseInline(tokens);
			return `${label}<button type="button" data-citation="${number}" class="chat-citation" aria-label="출처 ${number}">${number}</button>`;
		}
	}, extensions: [...(pending ? [{
  name:'postudioPagePending', level:'inline' as const,
  start(source:string) { const i=source.indexOf(PENDING_CHIP); return i < 0 ? undefined : i; },
  tokenizer(source:string) { return source.startsWith(PENDING_CHIP) ? {type:'postudioPagePending',raw:PENDING_CHIP} : undefined; },
  renderer() { return '<span class="paper-evidence-inline paper-evidence-pending" role="img" aria-label="근거 확인 중">· · ·</span>'; }
 }] : []), ...(pageCitations.length ? [{
  name:'postudioPageLink', level:'inline' as const,
  start(source:string) { const i=source.indexOf('[[POSTUDIO_PAGE_LINK_'); return i < 0 ? undefined : i; },
  tokenizer(source:string) {
   const match=/^\[\[POSTUDIO_PAGE_LINK_([1-6])\]\]/.exec(source);
   return match ? {type:'postudioPageLink',raw:match[0],number:Number(match[1])} : undefined;
  },
  renderer(token:import('marked').Tokens.Generic) {
   const item=pageCitations[token.number-1];
   if (!item || !Number.isInteger(item.page) || item.page<1 || item.page>64) return '';
   return `<button type="button" data-page-evidence="${token.number}" class="paper-evidence-inline${item.quote ? '' : ' paper-page-only'}" aria-label="PDF ${item.page}쪽 ${item.quote ? '근거' : '참조'}"${item.quote ? '' : ' title="페이지 링크만 있어요. 강조할 원문은 저장되지 않았어요."'}><span aria-hidden="true">${token.number}</span> p.${item.page}${item.quote ? '' : ' · 쪽만'}</button>`;
  }
 }] : []), ...(evidencePage && Number.isSafeInteger(evidencePage) && evidencePage > 0 ? [{
		name: 'postudioEvidence', level: 'inline' as const,
		start(source: string) { const i = source.indexOf('[[POSTUDIO_PDF_EVIDENCE_1]]'); return i === -1 ? undefined : i; },
		tokenizer(source: string) {
			const raw = '[[POSTUDIO_PDF_EVIDENCE_1]]';
			return source.startsWith(raw) ? { type:'postudioEvidence', raw } : undefined;
		},
		renderer() { return `<button type="button" data-paper-evidence="1" class="paper-evidence-inline" aria-label="논문 근거 PDF ${evidencePage}쪽"><span aria-hidden="true">1</span> p.${evidencePage}</button>`; },
	}] : [])] }) : md;
	const parsed = inlineEvidenceChips(parser.parse(src, { async: false }) as string);
	return DOMPurify.sanitize(pageLinks ? linkPageMentions(parsed) : parsed);
}
