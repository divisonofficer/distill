/**
 * 스트리밍 Markdown 분할기 — 델타 문자열을 "그릴 단위"로 바꿔요.
 * 전체 Markdown을 다시 파싱하지 않고, 판단이 안 서는 꼬리(줄머리 '-', '**' 앞의 '*', '[[cite:' 앞부분, 닫는 ``` 후보)만 잠깐 붙잡아 둬요.
 * 지원: 문단 · 제목(#) · 목록(- / 1.) · 인용(>) · 코드 펜스(```lang) · **굵게** · `인라인 코드` · [[cite:ID]] 근거 마커
 * Postudio 추가: [글](주소) 링크 · [[POSTUDIO_…]] 근거 자리 · 표(| …)와 수식($$ … $$)은 'raw' 블록 —
 *   열려 있는 동안은 줄 그대로 보여 주고, 닫히면 화면이 전체 Markdown 렌더러로 그려요(표·수식을 흉내 내지 않음).
 */
export type BlockKind = 'p' | 'h' | 'li' | 'oli' | 'quote' | 'code' | 'raw';
export type Unit =
  | { t: 'text'; v: string }
  | { t: 'block'; kind: BlockKind; level?: number; lang?: string }
  | { t: 'close' } // 블록이 닫힘(코드 펜스 끝 · 스트림 끝)
  | { t: 'bold' }
  | { t: 'icode' }
  | { t: 'cite'; ref: string }
  | { t: 'link'; text: string; href: string }
  | { t: 'status'; v: string }; // 분할기는 만들지 않음 — 컨트롤러가 서버 status 이벤트로 넣어요

const CITE = '[[cite:';
const LINE = /^(#{1,6}) |^([-*+]) |^(\d+)[.)] |^> |^```([\w+-]*)\n/;
const LINE_PREFIX = /^(#{1,6}|[-*+]|\d+[.)]?|>|`{1,3}[\w+-]*|\$)$/;
const POSTUDIO = '[[POSTUDIO_';
const MAX_HOLD = 600; // 링크 · 마커를 기다리는 최대 길이 — 넘으면 그냥 글자로

export class Splitter {
  #buf = '';
  #lineStart = true;
  #blank = true;
  #prev: BlockKind | null = null;
  #inCode = false;
  #codeLineStart = true;
  #pendingNL = false;
  #ended = false;
  #raw: 'table' | 'math' | null = null;
  #rawFirst = false;
  #rawLine = ''; // the raw line being written, so a closing $$ is recognised even when it arrives in pieces

  feed(s: string): Unit[] {
    this.#buf += s;
    return this.#run();
  }

  end(): Unit[] {
    this.#ended = true;
    const out = this.#run();
    if (this.#prev && (this.#inCode || this.#prev !== 'code')) out.push({ t: 'close' });
    this.#inCode = false;
    return out;
  }

  #run(): Unit[] {
    const out: Unit[] = [];
    let text = '';
    const flush = () => {
      if (text) out.push({ t: 'text', v: text });
      text = '';
    };
    const open = (u: Extract<Unit, { t: 'block' }>) => {
      flush();
      out.push(u);
      this.#prev = u.kind;
      this.#blank = false;
    };

    while (this.#buf.length) {
      const b = this.#buf;

      // ── 코드 블록 안: 줄 단위, 닫는 펜스만 확인
      if (this.#inCode) {
        const nl = b.indexOf('\n');
        const line = nl < 0 ? b : b.slice(0, nl);
        if (this.#codeLineStart) {
          if (/^\s*```\s*$/.test(line) && (nl >= 0 || this.#ended)) {
            flush();
            out.push({ t: 'close' });
            this.#inCode = false;
            this.#pendingNL = false;
            this.#lineStart = true;
            this.#blank = true;
            this.#buf = nl < 0 ? '' : b.slice(nl + 1);
            continue;
          }
          if (nl < 0 && !this.#ended && /^\s*`{0,3}\s*$/.test(line)) break; // 닫는 펜스일 수도 — 기다림
          if (this.#pendingNL) text += '\n';
          this.#pendingNL = false;
        }
        if (nl < 0) {
          text += b;
          this.#buf = '';
          this.#codeLineStart = false;
        } else {
          text += line; // 줄바꿈은 다음 줄이 펜스가 아닐 때만 붙임(끝에 빈 줄 안 생기게)
          this.#pendingNL = true;
          this.#codeLineStart = true;
          this.#buf = b.slice(nl + 1);
        }
        continue;
      }

      // ── 표 · 수식 블록 안: 줄 그대로 흘려 보냄 (표는 빈 줄에서, 수식은 닫는 $$ 줄에서 닫힘)
      if (this.#raw) {
        if (this.#raw === 'table' && this.#lineStart) {
          if (b[0] === '\n') {
            flush();
            out.push({ t: 'close' });
            this.#raw = null;
            this.#blank = true;
            this.#buf = b.slice(1);
            continue;
          }
        }
        const nl = b.indexOf('\n');
        if (nl < 0 && !this.#ended) {
          text += b; // 줄이 끝나기 전에도 글자는 흘려 보냄
          this.#rawLine += b;
          this.#buf = '';
          this.#lineStart = false;
          continue;
        }
        const line = nl < 0 ? b : b.slice(0, nl + 1);
        text += line;
        const whole = this.#rawLine + line;
        this.#rawLine = '';
        this.#buf = b.slice(line.length);
        this.#lineStart = true;
        if (this.#raw === 'math') {
          const t = whole.trim();
          const closes = this.#rawFirst ? t.length > 3 && t.endsWith('$$') : t.endsWith('$$');
          this.#rawFirst = false;
          if (closes) {
            flush();
            out.push({ t: 'close' });
            this.#raw = null;
            this.#blank = true;
          }
        }
        continue;
      }

      // ── 줄머리: 블록 종류 판단
      if (this.#lineStart) {
        if (b[0] === '\n') {
          this.#blank = true;
          this.#buf = b.slice(1);
          continue;
        }
        if (b[0] === '|') {
          open({ t: 'block', kind: 'raw' });
          this.#raw = 'table';
          this.#lineStart = false; // 이 줄의 글자부터 raw로 흘림
          continue;
        }
        if (b.startsWith('$$')) {
          open({ t: 'block', kind: 'raw' });
          this.#raw = 'math';
          this.#rawFirst = true;
          this.#rawLine = '';
          this.#lineStart = false;
          continue;
        }
        const m = LINE.exec(b);
        if (!m) {
          if (!this.#ended && LINE_PREFIX.test(b)) break; // '-' '1.' '#' '``' … 아직 모름
          const cont = !this.#blank && (this.#prev === 'p' || this.#prev === 'li' || this.#prev === 'oli' || this.#prev === 'quote');
          if (cont) text += ' '; // 같은 문단의 다음 줄 = 띄어쓰기
          else open({ t: 'block', kind: 'p' });
          this.#lineStart = false;
          continue;
        }
        if (m[1]) open({ t: 'block', kind: 'h', level: m[1].length });
        else if (m[2]) open({ t: 'block', kind: 'li' });
        else if (m[3]) open({ t: 'block', kind: 'oli' });
        else if (m[0].startsWith('>')) open({ t: 'block', kind: 'quote' });
        else {
          open({ t: 'block', kind: 'code', lang: m[4] || undefined });
          this.#inCode = true;
          this.#codeLineStart = true;
          this.#pendingNL = false;
        }
        this.#lineStart = false;
        this.#buf = b.slice(m[0].length);
        continue;
      }

      // ── 줄 안: 인라인
      const c = b[0];
      if (c === '\n') {
        flush();
        this.#lineStart = true;
        this.#buf = b.slice(1);
        continue;
      }
      if (c === '*') {
        if (b.length < 2 && !this.#ended) break;
        if (b[1] === '*') {
          flush();
          out.push({ t: 'bold' });
          this.#buf = b.slice(2);
          continue;
        }
      }
      if (c === '`') {
        flush();
        out.push({ t: 'icode' });
        this.#buf = b.slice(1);
        continue;
      }
      if (c === '[') {
        if (b.startsWith(CITE)) {
          const e = b.indexOf(']]');
          if (e >= 0) {
            flush();
            out.push({ t: 'cite', ref: b.slice(CITE.length, e) });
            this.#buf = b.slice(e + 2);
            continue;
          }
          if (!this.#ended && b.length < 64) break;
        } else if (b.startsWith(POSTUDIO)) {
          // 서버가 근거 자리로 넣는 마커: 확정되기 전까지 shimmer 자리
          const e = b.indexOf(']]');
          if (e >= 0) {
            flush();
            out.push({ t: 'cite', ref: 'page' });
            this.#buf = b.slice(e + 2);
            continue;
          }
          if (!this.#ended && b.length < 96) break;
        } else if (!this.#ended && (CITE.startsWith(b) || POSTUDIO.startsWith(b))) break; // '[[ci' 까지만 옴
        else if (b[1] !== '[' && b.length > 0) {
          // [글](주소) — 닫는 ')'까지 한 줄 안에서 기다림. 링크가 아니면 '['는 그냥 글자
          const nl = b.indexOf('\n');
          const line = nl < 0 ? b : b.slice(0, nl);
          const close = line.indexOf(']');
          if (close < 0) {
            if (nl < 0 && !this.#ended && b.length < MAX_HOLD) break;
          } else if (close + 1 >= line.length) {
            if (nl < 0 && !this.#ended && b.length < MAX_HOLD) break;
          } else if (line[close + 1] === '(') {
            const end = line.indexOf(')', close + 2);
            if (end >= 0) {
              flush();
              out.push({ t: 'link', text: line.slice(1, close), href: line.slice(close + 2, end) });
              this.#buf = b.slice(end + 1);
              continue;
            }
            if (nl < 0 && !this.#ended && b.length < MAX_HOLD) break;
          }
          text += '[';
          this.#buf = b.slice(1);
          continue;
        }
      }
      // 평문: 다음 특수 문자 전까지 한 번에
      let i = 1;
      while (i < b.length && !'\n*`['.includes(b[i])) i++;
      text += b.slice(0, i);
      this.#buf = b.slice(i);
    }
    flush();
    return out;
  }
}

/** 텍스트 단위를 이어 붙여 비교하기 쉽게 (테스트용) */
export function mergeText(units: Unit[]): Unit[] {
  const out: Unit[] = [];
  for (const u of units) {
    const last = out[out.length - 1];
    if (u.t === 'text' && last?.t === 'text') out[out.length - 1] = { t: 'text', v: last.v + u.v };
    else out.push(u);
  }
  return out;
}
