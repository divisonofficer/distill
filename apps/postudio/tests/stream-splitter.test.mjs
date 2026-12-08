import test from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'vite';

const vite = await createServer({ server: { middlewareMode: true }, appType: 'custom', logLevel: 'error' });
const { Splitter } = await vite.ssrLoadModule('/src/lib/stream/md-splitter.ts');

const MD = `Hyland 방식은 기울이며 무게중심을 추정해요.[[cite:e1]] 우리 셋업에 옮기려면
두 가지를 바꿔야 해요. 자세한 건 [논문 원문](https://arxiv.org/abs/2607.09329)을 보세요.

## 바꿔야 할 것
- **기울임 범위** — 0–30°를 5° 간격으로.[[cite:n3]]
- **미끄러짐 보정** — \`shear\`가 튀는 구간은 버려요.
1. 먼저 3종
2. 그다음 12종

| 축 | 값 |
|---|---|
| 각도 | 5° |

$$
\\tau = r \\times F
$$

\`\`\`python
def f(x):
    return x * 2
\`\`\`
근거를 확인하는 중이에요 [[POSTUDIO_PAGE_LINK_PENDING]]
대괄호 [그냥] 글자와 [끝나지 않은 링크(
마지막 문단.`;

function all(chunks) {
	const s = new Splitter();
	const out = [];
	for (const c of chunks) out.push(...s.feed(c));
	out.push(...s.end());
	const merged = [];
	for (const u of out) { const last = merged[merged.length - 1]; if (u.t === 'text' && last?.t === 'text') merged[merged.length - 1] = { t: 'text', v: last.v + u.v }; else merged.push(u); }
	return merged;
}
const whole = all([MD]);

test('blocks, inline marks, links, server markers and raw blocks are recognised', () => {
	const kinds = whole.filter((u) => u.t === 'block').map((u) => u.kind);
	assert.deepEqual(kinds, ['p', 'h', 'li', 'li', 'oli', 'oli', 'raw', 'raw', 'code', 'p']);
	assert.deepEqual(whole.filter((u) => u.t === 'cite').map((u) => u.ref), ['e1', 'n3', 'page']);
	assert.deepEqual(whole.filter((u) => u.t === 'link'), [{ t: 'link', text: '논문 원문', href: 'https://arxiv.org/abs/2607.09329' }]);
	const raws = whole.map((u, i) => (u.t === 'block' && u.kind === 'raw' ? whole[i + 1].v : null)).filter(Boolean);
	assert.ok(raws[0].startsWith('| 축 | 값 |') && raws[0].includes('| 각도 | 5° |'), 'a table is kept as written');
	assert.ok(raws[1].includes('\\tau = r \\times F') && raws[1].trim().endsWith('$$'), 'a formula block runs to its closing $$');
	assert.ok(whole.some((u) => u.t === 'text' && u.v.includes('[그냥]')), 'brackets that are not a link stay text');
	assert.ok(whole.some((u) => u.t === 'text' && u.v.includes('[끝나지 않은 링크(')), 'an unfinished link on its own line becomes text');
	assert.ok(!whole.some((u) => u.t === 'text' && (u.v.includes('**') || u.v.includes('[[cite') || u.v.includes('POSTUDIO'))));
});

test('cutting the stream anywhere gives the same result', () => {
	for (let i = 1; i < MD.length; i++) assert.deepEqual(all([MD.slice(0, i), MD.slice(i)]), whole, `cut at ${i}`);
});

test('random 1–14 character chunks, 200 times, and one character at a time', () => {
	for (let k = 0; k < 200; k++) {
		const chunks = [];
		for (let i = 0; i < MD.length; ) { const n = 1 + Math.floor(Math.random() * 14); chunks.push(MD.slice(i, i + n)); i += n; }
		assert.deepEqual(all(chunks), whole);
	}
	assert.deepEqual(all([...MD]), whole);
});

await vite.close();
