/**
 * StreamController — 네트워크 델타를 버퍼에 쌓고, 화면 프레임마다 일정한 속도로 꺼내 블록/세그먼트로 그려요.
 * Svelte 5 runes. 컴포넌트는 ctl.blocks / ctl.caret / ctl.phase 만 읽어요.
 */
import { Splitter, type BlockKind, type Unit } from './md-splitter';

export type Phase = 'idle' | 'thinking' | 'streaming' | 'done' | 'stopped';
export type CaretMode = 'flow' | 'wait' | 'long' | 'slow';
export interface TextSeg { k: 'text'; id: number; v: string; bold: boolean; code: boolean }
export interface CiteSeg { k: 'cite'; id: number; ref: string; state: 'pending' | 'ok' | 'gone'; label?: string; kind?: string }
export interface LinkSeg { k: 'link'; id: number; text: string; href: string }
export type Seg = TextSeg | CiteSeg | LinkSeg;
export interface Block { id: number; kind: BlockKind; level?: number; lang?: string; segs: Seg[]; raw: string; closed: boolean; html?: string }
export interface CiteResult { ok: boolean; label?: string; kind?: 'ref' | 'dec' | 'tk' | string }

export interface StreamOptions {
  baseCps?: number; // 버퍼가 얕을 때 최소 속도(자/초) — 60
  catchUp?: number; // 밀린 글자 × catchUp 자/초 — 6 (≈170ms 안에 따라잡음)
  idle?: { wait: number; long: number; slow: number }; // 300 / 1500 / 8000 ms
  highlight?: (code: string, lang?: string) => string | Promise<string>; // 코드 블록이 닫힐 때 한 번
  now?: () => number;
  raf?: (cb: (t: number) => void) => number;
  caf?: (id: number) => void;
}

/** 스트림이 끝난 뒤에도 근거 확정을 기다리는 시간 */
export const CITE_GRACE_MS = 3000;
const DEF = { baseCps: 60, catchUp: 6, idle: { wait: 300, long: 1500, slow: 8000 } };

export class StreamController {
  blocks = $state<Block[]>([]);
  phase = $state<Phase>('idle');
  caret = $state<CaretMode>('flow');
  reason = $state<string | null>(null);
  /** 프레임마다 그린 게 있으면 +1 — 자동 스크롤 $effect 트리거용 */
  tick = $state(0);
  live = $derived(this.phase === 'thinking' || this.phase === 'streaming');
  /** 마지막 블록이 닫혔는데(코드 블록 등) 아직 스트리밍 중 — 캐럿을 블록 밖 다음 줄에 */
  caretAfter = $derived(this.phase === 'streaming' && this.blocks.length > 0 && this.blocks[this.blocks.length - 1].closed);
  tailId = $derived(this.blocks.length ? this.blocks[this.blocks.length - 1].id : -1);
  citeCount = $derived(this.blocks.reduce((n, b) => n + b.segs.filter((s) => s.k === 'cite' && s.state === 'ok').length, 0));
  elapsed = $state(0);

  #o: Required<Omit<StreamOptions, 'highlight'>> & Pick<StreamOptions, 'highlight'>;
  #sp = new Splitter();
  #q: Unit[] = [];
  #ended = false;
  #acc = 0;
  #last = 0;
  #lastVis = 0;
  #t0 = 0;
  #raf = 0;
  #seq = 0;
  #bold = false;
  #icode = false;
  #cur: TextSeg | null = null;
  #cites = new Map<string, CiteResult>();
  #onVis = () => {
    if (document.visibilityState === 'visible' && this.#q.length) this.#emit(Infinity); // 숨겨진 동안 밀린 것 한 번에
  };

  constructor(opts: StreamOptions = {}) {
    this.#o = {
      baseCps: opts.baseCps ?? DEF.baseCps,
      catchUp: opts.catchUp ?? DEF.catchUp,
      idle: opts.idle ?? DEF.idle,
      highlight: opts.highlight,
      now: opts.now ?? (() => performance.now()),
      raf: opts.raf ?? ((cb) => requestAnimationFrame(cb)),
      caf: opts.caf ?? ((id) => cancelAnimationFrame(id))
    };
  }

  /** 보내기 직후 호출 — '생각 중' 표시 시작 */
  begin() {
    this.blocks = [];
    this.#q = [];
    this.#sp = new Splitter();
    this.#ended = false;
    this.#acc = 0;
    this.#cur = null;
    this.#bold = this.#icode = false;
    this.#cites.clear();
    this.reason = null;
    this.caret = 'flow';
    this.phase = 'thinking';
    this.#t0 = this.#last = this.#lastVis = this.#o.now();
    if (typeof document !== 'undefined') document.addEventListener('visibilitychange', this.#onVis);
    this.#raf = this.#o.raf(this.#frame);
  }
  /** 서버 텍스트 델타 */
  push(delta: string) {
    this.#q.push(...this.#sp.feed(delta));
  }
  /** 서버 상태 이벤트(도구 호출 · 근거 확인 등) — 그리지 않고 멈춤 문구로만 */
  status(text: string) {
    this.#q.push({ t: 'status', v: text });
  }
  /** 근거 확정/실패 — 마커가 아직 안 그려졌어도 미리 받아 둠 */
  cite(ref: string, r: CiteResult) {
    this.#cites.set(ref, r);
    for (const b of this.blocks) for (const s of b.segs) if (s.k === 'cite' && s.ref === ref && s.state === 'pending') this.#apply(s, r);
  }
  /** 서버 스트림 끝 */
  end() {
    this.#q.push(...this.#sp.end());
    this.#ended = true;
  }
  /** 사용자 중지 — 받은 건 즉시 다 그리고 끝 */
  stop() {
    if (!this.live) return;
    this.#q.push(...this.#sp.end());
    this.#emit(Infinity);
    this.#finish('stopped');
  }
  destroy() {
    this.#o.caf(this.#raf);
    if (typeof document !== 'undefined') document.removeEventListener('visibilitychange', this.#onVis);
  }

  #frame = (now: number) => {
    if (!this.live) return;
    const dt = Math.min(0.1, (now - this.#last) / 1000);
    this.#last = now;
    const backlog = this.#backlog();
    if (this.#q.length) {
      const cps = Math.max(this.#o.baseCps, backlog * this.#o.catchUp);
      this.#acc += cps * dt;
      let n = Math.floor(this.#acc);
      this.#acc -= n;
      if (this.#ended) n = Math.max(n, Math.ceil(backlog / 8)); // 스트림이 끝났으면 8프레임 안에 털기
      if (n > 0 || this.#q[0]?.t !== 'text') this.#emit(n);
    }
    if (this.phase === 'streaming') {
      const idle = now - this.#lastVis, t = this.#o.idle;
      const m: CaretMode = idle < t.wait ? 'flow' : idle < t.long ? 'wait' : idle < t.slow ? 'long' : 'slow';
      if (m !== this.caret) this.caret = m;
    }
    if (this.#ended && !this.#q.length) return this.#finish('done');
    this.#raf = this.#o.raf(this.#frame);
  };

  #backlog() {
    let n = 0;
    for (const u of this.#q) n += u.t === 'text' ? u.v.length : 0;
    return n;
  }

  /** 버퍼에서 글자 budget개(구조 단위는 0개로 셈)를 꺼내 그림 — 이번 프레임 글자는 세그먼트 하나로 */
  #emit(budget: number) {
    this.#cur = null;
    let vis = false;
    let reason = this.reason; // 순서대로: status는 이유를 세우고, 다음에 그린 글자가 지움
    while (this.#q.length) {
      const u = this.#q[0];
      if (u.t === 'text' && budget <= 0) break;
      this.#q.shift();
      switch (u.t) {
        case 'status':
          reason = u.v;
          continue;
        case 'block':
          this.#close();
          this.blocks.push({ id: ++this.#seq, kind: u.kind, level: u.level, lang: u.lang, segs: [], raw: '', closed: false });
          this.#bold = this.#icode = false;
          this.#cur = null;
          vis = true;
          reason = null;
          continue;
        case 'close':
          this.#close();
          continue;
        case 'bold':
          this.#bold = !this.#bold;
          this.#cur = null;
          continue;
        case 'icode':
          this.#icode = !this.#icode;
          this.#cur = null;
          continue;
        case 'cite': {
          // A pending evidence slot the server put on a line of its own belongs to the paragraph before it.
          const prev = this.blocks[this.blocks.length - 1];
          if (prev && prev.segs.length === 0 && prev.kind === 'p' && !prev.closed && this.blocks.length > 1) {
            const before = this.blocks[this.blocks.length - 2];
            if (before.kind === 'p' || before.kind === 'li' || before.kind === 'oli') { this.blocks.pop(); before.closed = false; }
          }
          const b = this.#tail();
          const s: CiteSeg = { k: 'cite', id: ++this.#seq, ref: u.ref, state: 'pending' };
          b.segs.push(s);
          const r = this.#cites.get(u.ref);
          if (r) this.#apply(b.segs[b.segs.length - 1] as CiteSeg, r);
          this.#cur = null;
          vis = true;
          reason = null;
          continue;
        }
        case 'link': {
          const b = this.#tail();
          b.segs.push({ k: 'link', id: ++this.#seq, text: u.text, href: u.href });
          b.raw += `[${u.text}](${u.href})`;
          this.#cur = null;
          vis = true;
          reason = null;
          continue;
        }
        case 'text': {
          const take = u.v.length > budget ? u.v.slice(0, budget) : u.v;
          if (take.length < u.v.length) this.#q.unshift({ t: 'text', v: u.v.slice(take.length) });
          budget -= take.length;
          const b = this.#tail();
          b.raw += take;
          if (!this.#cur) {
            const last = b.segs[b.segs.length - 1];
            // 인라인 코드는 배경 상자가 쪼개지지 않게 같은 세그먼트에 이어 붙임(페이드는 첫 프레임만)
            if (this.#icode && last?.k === 'text' && last.code) this.#cur = last;
            else {
              b.segs.push({ k: 'text', id: ++this.#seq, v: '', bold: this.#bold, code: this.#icode });
              this.#cur = b.segs[b.segs.length - 1] as TextSeg; // 프록시를 잡아야 반응함
            }
          }
          this.#cur.v += take;
          vis = true;
          reason = null;
        }
      }
    }
    if (reason !== this.reason) this.reason = reason;
    if (vis) {
      this.#lastVis = this.#o.now();
      if (this.phase === 'thinking') this.phase = 'streaming';
      this.caret = 'flow';
      this.tick++;
    }
  }

  #tail(): Block {
    if (!this.blocks.length || this.blocks[this.blocks.length - 1].closed) {
      this.blocks.push({ id: ++this.#seq, kind: 'p', segs: [], raw: '', closed: false });
    }
    return this.blocks[this.blocks.length - 1];
  }

  #close() {
    const b = this.blocks[this.blocks.length - 1];
    if (!b || b.closed) return;
    b.closed = true;
    if (b.kind === 'code' && this.#o.highlight) {
      const id = b.id;
      Promise.resolve(this.#o.highlight(b.raw, b.lang)).then((html) => {
        const t = this.blocks.find((x) => x.id === id);
        if (t) t.html = html;
      });
    }
  }

  #apply(s: CiteSeg, r: CiteResult) {
    s.state = r.ok ? 'ok' : 'gone';
    s.label = r.label;
    s.kind = r.kind;
  }

  #finish(p: 'done' | 'stopped') {
    this.#close();
    // 중지면 남은 근거 자리를 바로 접고, 정상 종료면 확정 이벤트를 조금 더 기다림
    const sweep = () => { for (const b of this.blocks) for (const s of b.segs) if (s.k === 'cite' && s.state === 'pending') s.state = 'gone'; };
    if (p === 'stopped') sweep();
    else setTimeout(sweep, CITE_GRACE_MS);
    this.#q = [];
    this.reason = null;
    this.caret = 'flow';
    this.elapsed = (this.#o.now() - this.#t0) / 1000;
    this.phase = p;
    this.tick++;
    this.destroy();
  }
}
