import { Marked } from 'marked';
import { splitChatActivity } from '../chat-activity';
import type { ChatMessage } from '../chats';
import { validArxivId } from '../components/library/reader/reader-state';
import { splitChatAttachments, type ChatPaper } from './chat-paper-context';
import type { DetailResource } from './chat-reader';

export function officialFigure(href: string, label: string): string | undefined {
 if (!/^arXiv 원문 그림 \d{1,3}$/.test(label)) return;
 try {
  const url = new URL(href);
  if (url.origin === 'https://arxiv.org' && !url.username && !url.password && !url.search && !url.hash && /^\/html\/[A-Za-z0-9._/-]+\.(?:png|jpe?g|webp)$/i.test(url.pathname)) return url.href;
 } catch { /* Ignore unsupported image URLs. */ }
}
function paperId(href: string) {
 try {
  const url = new URL(href);
  if (url.protocol !== 'https:' || url.username || url.password || url.port || !['arxiv.org','www.arxiv.org','alphaxiv.org','www.alphaxiv.org'].includes(url.hostname)) return;
  const id = /^\/(?:abs|pdf|overview)\/([^/]+)$/.exec(url.pathname)?.[1].replace(/\.pdf$/,'');
  if (id && validArxivId(id)) return id;
 } catch { /* Not an arXiv result. */ }
}
const figures = new Marked();
export function chatResources(messages: readonly ChatMessage[]) {
 const papers = new Map<string,ChatPaper>();
 const images = new Map<string,DetailResource & {kind:'image'}>();
 const files: (DetailResource & {kind:'file'; key:string})[] = [];
 function addPaper(arxivId: string, title: string) {
  const old = papers.get(arxivId);
  if (!old || /^arxiv\s/i.test(old.title) && !/^arxiv\s/i.test(title)) papers.set(arxivId,{arxivId,title});
 }
 for (const message of messages) {
  const attachments = splitChatAttachments(message.textFiles);
  for (const paper of attachments.papers) addPaper(paper.arxivId,paper.title);
  attachments.attachments.forEach((file,i) => files.push({kind:'file',title:file.name,text:file.text,key:`${message.messageId}:${i}`}));
  if (message.role !== 'assistant') continue;
  const activity = splitChatActivity(message.text);
  for (const source of activity.sources) {
   const id = paperId(source.url);
   if (id) addPaper(id,source.title);
  }
  if (!activity.text.includes('arXiv 원문 그림')) continue;
  figures.walkTokens(figures.lexer(activity.text), token => {
   if (token.type !== 'image') return;
   const url = officialFigure(token.href,token.text);
   if (url) images.set(url,{kind:'image',title:token.text,url});
  });
 }
 return {papers:[...papers.values()].reverse(), images:[...images.values()].reverse(), files:files.reverse()};
}
