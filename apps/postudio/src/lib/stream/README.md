# 스트리밍 응답 — Svelte 5 구현

`postudio-streaming.html` 디자인의 실제 구현이에요. Svelte 5(runes) 기준, 외부 의존성 없음.
`svelte-check` 오류 0 · 경고 0, `vitest` 9개 통과.

## 파일

| 파일 | 역할 |
|---|---|
| `md-splitter.ts` | 델타 문자열 → 그릴 단위(text · block · close · bold · icode · cite). 판단 안 되는 꼬리만 잠깐 붙잡음. 순수 함수라 서버/클라 어디서든 테스트 가능 |
| `stream.svelte.ts` | `StreamController` — 버퍼 + rAF 배출(최소 60자/초, 밀리면 밀린 글자×6/초), 블록/세그먼트 상태, 멈춤 단계, 근거 확정, 중지 |
| `StreamMessage.svelte` | 블록 렌더(문단 · 제목 · 목록 · 인용 · 코드), 세그먼트 페이드, 캐럿 위치, 완료 알림(aria-live) |
| `Caret.svelte` | flow(막대) → wait(점 3개 물결) → long(이유 문구) → slow(호박색 안내) |
| `Cite.svelte` | 근거 자리(shimmer) → 칩(pop) / 실패 시 접힘 |
| `follow.svelte.ts` | 자동 따라가기 + [↓ 새 내용] 알약 |
| `SendButton.svelte` | 보내기 ↔ 중지(파란 호 · slow면 호박색) |
| `fake-stream.ts` | 개발용 가짜 스트림(덩어리 1–14자, 랜덤 멈춤, `⟪ms|이유⟫` 의도된 멈춤) |
| `ChatTurn.example.svelte` | NDJSON 스트림 연결 예 |
| `*.test.ts` | 분할기(모든 위치에서 잘라도 결과 동일), 컨트롤러(속도 · 멈춤 단계 · 근거 · 중지 · 하이라이트) |

## 연결

```ts
const ctl = new StreamController({ highlight: (code, lang) => shiki.codeToHtml(code, { lang, theme, structure: 'inline' }) });
ctl.begin();                    // 보내자마자 — '생각 중'
ctl.push(delta);                // 텍스트 델타 (Markdown 그대로)
ctl.status('T-5 · 결정 #3 확인 중');   // 도구 호출·근거 확인 등 — 그리지 않고 멈춤 문구로만 (이모지 금지)
ctl.cite('e1', { ok: true, label: 'Hyland p.3', kind: 'ref' });   // 마커보다 먼저 와도 됨
ctl.end();                      // 스트림 끝
ctl.stop();                     // 사용자 중지 — 받은 건 즉시 다 그림. 서버 요청은 AbortController로 따로 끊기
```

```svelte
<div class="scroller" use:follow.action>
  <StreamMessage {ctl} onopencite={openRef} />
</div>
<SendButton live={ctl.live} slow={ctl.caret === 'slow'} onsend={send} onstop={stop} />
<script>$effect(() => { ctl.tick; follow.update(ctl.live); });</script>
```

## 서버 쪽 약속

- 근거 마커는 본문 안에 `[[cite:ID]]`로. 확정은 별도 이벤트 `{type:'cite', ref, ok, label, kind}` (kind: `ref` 참고자료 · `dec` 결정 · `tk` 티켓)
- 멈춤 이유는 `{type:'status', text}` — 짧게, 이모지 없이
- 끝나고 3초(`CITE_GRACE_MS`) 안에 안 온 근거는 자리가 접혀요

## 지키면 좋은 것

- `{#each}` 세그먼트 줄은 한 줄로 유지 — 줄바꿈/공백이 글자 사이 띄어쓰기가 됨(`StreamMessage.svelte`의 `segs` 스니펫)
- 블록이 닫혀도 세그먼트를 합치지 않음(합치면 노드가 새로 생겨 페이드가 다시 돎). 대신 `.settled`로 애니메이션만 끔
- 탭이 숨겨졌다 돌아오면 밀린 버퍼를 한 번에(컨트롤러가 처리)
- `prefers-reduced-motion`이면 페이드 · 물결 · shimmer 없이 글자만

## 실행

```
npx vitest run src/lib/stream
npx svelte-check
```
