# 연구 프로젝트 백엔드 설계 (티켓 · 일정 · 채팅 연결 · 모델 도구)

`PROJECTS.md`의 후속. 1~1.5단계(참고자료·주장)는 프로젝트마다 JSON 파일 한 개로 만들었다. 티켓·스프린트·마감·활동 기록·채팅 연결이 들어오면 그 방식은 한계가 있어서 저장 구조부터 바꾼다.

## 0. 원칙 (바뀌지 않는 것)

- 이 기기 전용. 라이브러리 스냅샷·채팅 동기화 와이어에 넣지 않는다.
- 신뢰 리스너(소유자·Origin 가드) 안에서만, 쓰기는 JSON 전용, 라우트마다 본문 한도.
- **모델은 프로젝트에 쓰지 않는다.** 모델은 제안만 하고, 소유자가 승인 카드에서 누른 뒤에만 같은 REST로 반영된다.
- 채팅 이벤트(서명·해시 체인·동기화 대상)에는 프로젝트 필드를 넣지 않는다. 채팅↔프로젝트 연결은 프로젝트 저장소에만 둔다.

## 1. 저장소: SQLite

`<state>/projects/projects.db` 하나. `rusqlite 0.37`(bundled)은 이미 `distill-memory`·`distill-dashboard-store`가 쓰고 있어 새 의존성이 아니다.

| | 프로젝트별 JSON (지금) | SQLite (제안) |
|---|---|---|
| 쓰기 | 티켓 하나 바꿔도 프로젝트 전체를 다시 씀 | 행 단위, 트랜잭션 |
| 끌어 놓기 | 순서·상태·활동·스프린트 집계를 한 번에 맞추기 어려움 | 한 트랜잭션 |
| 조회 | 전체를 읽어 걸러 냄 | 인덱스: 달력 범위, 상태별, 논문별, 연결 티켓 |
| 검색 | 없음 | FTS5(참고자료 인용문·메모·티켓 제목·설명) |
| 동시 편집 | 마지막 저장이 이김 | 행마다 `rev`로 `If-Match` |
| 장애 | tmp+rename | WAL, 쓰는 중 종료돼도 일관 |

- 연결: `Mutex<rusqlite::Connection>` 하나(쓰기·읽기 모두 짧음), 모든 호출은 `spawn_blocking`. WAL, `foreign_keys=ON`, `busy_timeout=5000`.
- 파일 권한 0600, 폴더 0700. `PRAGMA user_version`으로 마이그레이션 번호를 관리하고, 올라가는 순서의 SQL 조각을 코드에 둔다.
- **JSON → SQLite 이전**: 첫 실행에서 `<id>.json`이 있으면 한 트랜잭션으로 읽어 넣고 파일을 `<id>.json.migrated`로 바꾼다(삭제하지 않음). 같은 입력은 두 번 넣어도 같은 결과(멱등). 현재 API 모양은 그대로 유지한다.

## 2. 스키마

```sql
CREATE TABLE project (
  id TEXT PRIMARY KEY,            -- 32 hex
  name TEXT NOT NULL, question TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','archived')),
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, last_used_at INTEGER NOT NULL,
  ticket_seq INTEGER NOT NULL DEFAULT 0,      -- T-1, T-2 … 프로젝트 안에서 증가
  rev INTEGER NOT NULL DEFAULT 1              -- 자식이 바뀔 때마다 증가(목록 새로고침 판단)
);
CREATE TABLE claim (
  id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  title TEXT NOT NULL, ord INTEGER NOT NULL, rev INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE evidence (                       -- 화면 용어는 "참고자료", 저장 이름은 그대로
  id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  claim_id TEXT REFERENCES claim(id) ON DELETE SET NULL,
  arxiv_id TEXT, upload_paper_id TEXT, doi TEXT, library_paper_id TEXT, title TEXT NOT NULL,
  page INTEGER, quote TEXT, quote_norm TEXT,  -- 공백 정규화한 인용문(멱등 키)
  pdf_fingerprint TEXT, pdf_sha256 TEXT, note TEXT,
  origin TEXT NOT NULL CHECK (origin IN ('reader','chat','library')),
  chat_id TEXT, message_id TEXT, created_at INTEGER NOT NULL, rev INTEGER NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX evidence_once ON evidence(project_id, COALESCE(arxiv_base, upload_paper_id, doi, ''), COALESCE(page,0), COALESCE(quote_norm,''));
CREATE INDEX evidence_paper ON evidence(arxiv_id); CREATE INDEX evidence_claim ON evidence(claim_id);

CREATE TABLE ticket (
  id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,                       -- 화면 번호 T-<seq>
  title TEXT NOT NULL, body TEXT NOT NULL DEFAULT '',
  kind TEXT NOT NULL CHECK (kind IN ('read','experiment','analysis','write')),
  status TEXT NOT NULL CHECK (status IN ('todo','doing','review','done')),
  rank TEXT NOT NULL,                         -- 열 안 순서(분수 인덱스, §4)
  due TEXT,                                   -- 'YYYY-MM-DD' (소유자의 달력 날짜)
  sprint_id TEXT REFERENCES sprint(id) ON DELETE SET NULL,
  claim_id TEXT REFERENCES claim(id) ON DELETE SET NULL,
  from_evidence_id TEXT REFERENCES evidence(id) ON DELETE SET NULL,   -- "참고자료에서 만듦"
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, done_at INTEGER,
  rev INTEGER NOT NULL DEFAULT 1, UNIQUE (project_id, seq)
);
CREATE INDEX ticket_board ON ticket(project_id, status, rank);
CREATE INDEX ticket_due ON ticket(project_id, due) WHERE due IS NOT NULL;
CREATE INDEX ticket_sprint ON ticket(sprint_id);
CREATE TABLE ticket_check (
  id TEXT PRIMARY KEY, ticket_id TEXT NOT NULL REFERENCES ticket(id) ON DELETE CASCADE,
  text TEXT NOT NULL, done INTEGER NOT NULL DEFAULT 0, ord INTEGER NOT NULL
);
CREATE TABLE ticket_evidence (                -- 티켓 ↔ 참고자료 (연결만 끊고 참고자료는 남음)
  ticket_id TEXT NOT NULL REFERENCES ticket(id) ON DELETE CASCADE,
  evidence_id TEXT NOT NULL REFERENCES evidence(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL, PRIMARY KEY (ticket_id, evidence_id)
);

CREATE TABLE sprint (
  id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  name TEXT NOT NULL, start_date TEXT NOT NULL, end_date TEXT NOT NULL, goal TEXT NOT NULL DEFAULT '',
  closed_at INTEGER, rev INTEGER NOT NULL DEFAULT 1, CHECK (end_date >= start_date)
);
CREATE TABLE sprint_snapshot (                -- 종료 시점 기록: 이후 티켓 이동으로 바뀌지 않음
  sprint_id TEXT PRIMARY KEY REFERENCES sprint(id) ON DELETE CASCADE,
  total INTEGER NOT NULL, done INTEGER NOT NULL, ticket_ids TEXT NOT NULL, closed_note TEXT
);
CREATE TABLE deadline (
  id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  name TEXT NOT NULL, at TEXT NOT NULL, tz TEXT NOT NULL, rev INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE chat_link (                      -- 채팅 이벤트가 아니라 여기에만 둠
  chat_id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  ticket_id TEXT REFERENCES ticket(id) ON DELETE SET NULL, created_at INTEGER NOT NULL
);
CREATE TABLE activity (                       -- 추가만 가능, 사람이 한 일만
  id INTEGER PRIMARY KEY AUTOINCREMENT, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  entity TEXT NOT NULL, entity_id TEXT NOT NULL, kind TEXT NOT NULL, detail TEXT NOT NULL,   -- JSON
  actor TEXT NOT NULL CHECK (actor IN ('owner','chat_approval')), chat_id TEXT, message_id TEXT, at INTEGER NOT NULL
);
CREATE INDEX activity_recent ON activity(project_id, id DESC);
CREATE TABLE applied_proposal (               -- 승인 카드를 두 번 눌러도 한 번만 반영
  chat_id TEXT NOT NULL, message_id TEXT NOT NULL, idx INTEGER NOT NULL, project_id TEXT NOT NULL,
  applied_at INTEGER NOT NULL, PRIMARY KEY (chat_id, message_id, idx)
);
CREATE VIRTUAL TABLE evidence_fts USING fts5(quote, note, title, content='evidence', content_rowid='rowid');
CREATE VIRTUAL TABLE ticket_fts   USING fts5(title, body, content='ticket', content_rowid='rowid');
```

규칙: 주장 삭제 → 참고자료 `claim_id`가 NULL(미분류). 티켓 삭제 → 연결·체크리스트만 사라지고 참고자료·채팅은 남음. 참고자료 삭제 → `ticket_evidence` 연결 삭제(원고 단계에서는 "삭제된 참고자료" 표시). 프로젝트 삭제 → 모두 CASCADE(UI가 먼저 개수를 보여 주고 보관을 권함).

## 3. 동시 편집: `rev`와 `If-Match`

- 가변 행마다 `rev`. 모든 쓰기 응답은 **갱신된 행과 새 `rev`** 를 돌려준다(지금 응답이 프로젝트 전체 시각을 못 줘서 `If-Match`를 보류했던 이유 해소).
- `PATCH`/`DELETE`는 `If-Match: <rev>`를 받는다. 다르면 `412 stale` + 최신 행. 화면은 "다른 곳에서 바뀌었어요 · 다시 불러오기".
- 같은 탭의 연속 저장은 응답의 새 `rev`를 이어 쓰므로 가짜 충돌이 없다.
- `project.rev`는 자식이 바뀔 때마다 오르고 `GET /api/projects`와 `GET …/overview`의 `ETag`가 된다(목록 새로고침 판단).

## 4. 순서: 분수 인덱스

칸반 열 안 순서는 `rank` 문자열(사전순). 끌어 놓기는 `{status, before?, after?}` 한 요청이고, 서버가 이웃 둘 사이의 새 `rank`를 만든다. 전부 다시 번호를 매기지 않으므로 한 행만 갱신된다. 간격이 소진되면(드묾) 그 열만 한 트랜잭션으로 재배정한다. 체크리스트·주장은 개수가 작아 정수 `ord`.

## 5. API (기존 규칙: JSON, 라우트별 한도, 소유자 가드)

기존 라우트는 그대로 유지하고 아래를 추가한다.

| 라우트 | 동작 · 규칙 |
|---|---|
| `GET /projects/{id}/overview` | 주장별 참고자료 수, 다가오는 마감·티켓 5개, 최근 활동 10개, 현재 스프린트 진행. `ETag=project.rev` |
| `GET/POST /projects/{id}/tickets` | 목록 필터 `status`·`sprint`·`due_from/to`·`claim`·`q`(FTS). 만들기는 제목+종류만 필수. 한도 2000개 |
| `GET/PATCH/DELETE …/tickets/{tid}` | `PATCH {title?, body?, kind?, due?, sprintId?, claimId?}` + `If-Match` |
| `POST …/tickets/{tid}/move` | `{status, before?, after?, sprintId?}`. 완료로 가면 `done_at` 기록, 활동 기록 |
| `POST/PATCH/DELETE …/tickets/{tid}/checklist[/{cid}]` | 항목 추가·수정·체크·순서. 한 티켓 50개 |
| `POST/DELETE …/tickets/{tid}/links/{evidenceId}` | 참고자료 연결·해제 |
| `POST …/evidence/{eid}/ticket` | 참고자료에서 티켓 만들기: 제목 기본 "논문 p.N 확인", 종류 `read`, 연결·`from_evidence_id` 자동 |
| `GET/POST/PATCH/DELETE …/sprints[/{sid}]` | 기간이 겹치면 `409 overlap`. `PATCH`로 날짜 변경도 같은 검사 |
| `POST …/sprints/{sid}/close` | `{carryOver:'next'\|'backlog'\|{ticketId:…}}`: 한 트랜잭션에서 미완료 티켓 이월 + `sprint_snapshot` 기록 + `closed_at`. 이후 그 스프린트의 기록은 바뀌지 않음 |
| `GET/POST/PATCH/DELETE …/deadlines[/{did}]` | 이름·날짜·시간대 |
| `GET …/calendar?from=&to=` | 구간의 `{tickets(due), sprints(span), deadlines}`를 한 번에(범위 인덱스 조회). 최대 62일 |
| `GET …/calendar.ics` | 마감·티켓 마감(종일 이벤트)·스프린트 기간. 외부 캘린더 쓰기는 하지 않음 |
| `GET …/activity?before=&limit=` | 최근순 |
| `GET …/search?q=` | 참고자료+티켓 FTS(각 최대 20) |
| `POST /projects/{id}/batch` | `{proposalKey?:{chatId,messageId,idx}, ops:[…]}`: 아래 §7의 연산을 **하나의 트랜잭션**으로(전부 반영 또는 전부 취소). `applied_proposal`로 같은 제안은 두 번 반영되지 않음. 활동 `actor='chat_approval'` |
| `POST/DELETE /chats/{chatId}/project` | `{projectId, ticketId?}` 채팅 묶기·풀기 |
| `GET /projects/{id}/chats` · `GET …/tickets/{tid}/chats` | 묶인 채팅 목록(제목·마지막 메시지는 채팅 저장소에서 읽음) |
| `POST …/tickets/{tid}/chat-draft` | §6 |

## 6. 티켓으로 채팅하기

서랍의 "이 티켓으로 채팅 시작"은 **초안만 만든다. 채팅도, 전송도 없다.**

1. 화면이 `POST …/chat-draft {include:['project','ticket','evidence:<id>',…]}`를 부른다.
2. 서버는 DB에서 최신 내용을 읽어 `ChatDraft`를 돌려준다: `chips`(표시용: 📁·🎫·❝ 목록), `textFiles`(이름·본문), `prompt`(입력창 초기 문장). 참고자료는 **인용문과 쪽만**, 논문 전문은 넣지 않는다(채팅이 필요할 때 읽음). 상한 12 KB, 초과하면 칩에 "일부만 포함" 표시.
3. 화면이 새 채팅을 열고 `textFiles`를 첨부 칩으로 붙인다. 소유자가 **첫 메시지를 보내는 순간** 화면이 `POST /chats/{chatId}/project {projectId, ticketId}`를 부른다. 그래서 보내기 전에 닫으면 아무 기록도 남지 않는다.
4. 묶인 채팅은 **매 응답마다** 노드가 `chat_link`를 보고 프로젝트·티켓 맥락을 DB에서 새로 만들어 모델에 준다(저장하지 않으므로 티켓이 바뀌면 다음 응답에 반영). 사용자가 볼 수 있는 첨부는 첫 메시지의 텍스트 파일뿐이라 채팅 기록에 무엇이 붙었는지 남는다.
5. 묶인 채팅에서 담는 참고자료는 그 프로젝트가 기본값이고, 승인 카드의 대상 프로젝트도 묶인 프로젝트가 기본이다.

## 7. 모델 도구 호환

세 층으로 나눈다. **읽기는 가볍게, 쓰기는 항상 승인.**

**(1) 맥락(항상, 제한적).** 지금의 프로젝트 맥락 프롬프트를 확장: 묶인 채팅이면 티켓 요약(제목·상태·마감·체크리스트·연결 참고자료 인용), 현재 스프린트, 다가오는 마감 5개. 상한 14 KB, 모든 문자열은 마커(`[[`)와 태그를 무력화해서 넣는다(논문·메모가 모델을 속이는 것 방지).

**(2) 읽기 도구(필요할 때).** 이미 있는 `library_search` 방식 그대로: 셸에 도구 명세만 두고 노드의 같은 호스트 실행기가 SQLite를 **읽기 전용 연결**로 조회한다.

| 도구 | 반환 |
|---|---|
| `project_search {query, kind?: 'evidence'\|'ticket'}` | 최대 12건, 문자열 잘림, id 포함 |
| `ticket_get {ticketId}` | 티켓 한 건 + 체크리스트 + 연결 참고자료 요약 |
| `calendar_list {from, to}` | 구간의 마감·티켓 마감·스프린트 |
| `project_overview {projectId?}` | 묶인 프로젝트(없으면 최근 사용) 개요 |

모델이 넘긴 id는 신뢰하지 않고 존재·소속을 서버가 확인한다. 소유자 가드·경로 인자 없음(경로·호스트를 모델이 고를 수 없음)을 `library_tools`와 같게 지킨다.

**(3) 쓰기 = 제안만.** `[[POSTUDIO_PROJECT_ACTION {json}]]` 표식 체계를 연산 단위로 넓힌다(지금 `add_evidence`·`move_evidence`·`remove_evidence`).

| 연산 | 비고 |
|---|---|
| `create_ticket {project, title, kind, due?, claim?, body?, evidence?[]}` | 한 제안에 최대 8개 |
| `update_ticket {ticket, title?, body?, due?, kind?}` | 상태 외 필드 |
| `move_ticket {ticket, status}` | 끌어 놓기와 같은 규칙 |
| `add_checklist {ticket, items[]}` | |
| `link_evidence` / `unlink_evidence {ticket, evidence[]}` | |
| `create_sprint {project, name, start, end, goal?}` | 겹침이면 카드가 오류 표시 |
| `create_deadline {project, name, at, tz}` | |
| 기존 3종 | 참고자료 추가·이동·삭제 |

- **삭제 제안은 참고자료와 연결 해제만.** 티켓·스프린트·프로젝트 삭제와 스프린트 종료는 채팅으로 제안할 수 없다.
- 셸이 모양·한도를 검증해 영수증으로 만들고, 화면이 한 번 더 검증한다(지금 방식). 카드에 [적용]을 누르면 `POST /batch`에 `proposalKey={chatId,messageId,idx}`로 한 번에 반영하고 하나라도 실패하면 전부 취소된다.
- 반영 결과(생성된 id)는 카드에 "T-12 만들었어요 · 열기"로 표시한다.

## 8. 코드 구조 (노드)

```
projects/            (지금 projects.rs를 폴더로)
  mod.rs        라우터, 상태, 가드
  db.rs         연결, 마이그레이션, 트랜잭션 헬퍼
  migrate.rs    JSON → SQLite
  model.rs      행 타입, 검증(순수 함수)
  rank.rs       분수 인덱스
  tickets.rs · sprints.rs · calendar.rs(ics 포함) · evidence.rs · chat.rs · batch.rs · context.rs · tools.rs
```

순수 규칙(검증·rank·스프린트 겹침·종료 이월·ics 생성·맥락 상한)은 DB 없이 단위 테스트. 저장소는 임시 디렉터리 SQLite 통합 테스트.

## 9. 단계

| 단계 | 내용 | 통과 기준 |
|---|---|---|
| A | SQLite 저장소 + JSON 이전 + 기존 API 동일 동작 + `rev`/`If-Match` | 기존 요청 시험이 그대로 통과, 이전 두 번 해도 같은 결과 |
| B | 티켓·체크리스트·연결·활동·칸반 이동·서랍 | 끌어 놓기 후 새로고침 유지, 완료 시 활동, 동시 편집 412 |
| C | 스프린트·마감·달력·.ics·종료 이월 | 겹침 거부, 종료 후 기록 불변, .ics 가져오기 |
| D | 티켓 채팅 초안 + 묶인 채팅 맥락 | 보내기 전 닫으면 기록 없음, 티켓 수정이 다음 응답에 반영 |
| E | 읽기 도구 + 제안 연산 확장 + `/batch` | 같은 제안 두 번 눌러도 한 번, 일부 실패 시 전부 취소 |

## 10. 정해야 할 것

1. 저장소를 SQLite로 갈지(권장) 그대로 JSON을 쓸지.
2. 티켓 번호는 프로젝트 안 `T-n`(권장). 마감은 날짜(`YYYY-MM-DD`)로 두고 시각은 프로젝트 마감에만 둔다.
3. 스프린트 종료의 기본 이월은 "다음 스프린트로 옮길지 한 번 묻기"(권장, 자동 이월 없음).
4. "소모해서 채팅하기"를 §6의 "티켓 맥락을 붙여 채팅 시작"으로 이해했다. 다른 뜻이면 알려 달라.
