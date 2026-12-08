# alphaXiv형 참고문헌 엔진: 실측, 대안, 구현 계획

## 무엇을 복제하고 무엇은 추측하지 않는가

**실측(Chrome, 비로그인):** [alphaXiv OdorSpaces PDF](https://www.alphaxiv.org/pdf/2611.05738)에서 첫 페이지 `[1]` 내부 링크는 DOM에서 `.annotationLayer a[href="#cite.chem"]`였다. 클릭하면 페이지를 유지한 채 `참고 문헌` 카드에 `[1] L. Buck and R. Axel … Cell … Apr 1991. doi:10.1016/0092-8674(91)90418-X.`라는 원문 참고문헌 행이 뜬다. 카드의 원문 링크는 `https://doi.org/10.1016/0092-8674(91)90418-X`이고, `페이지로 이동 10` 버튼이 별도로 있다. 별도의 제목/저자 구조화 카드, 전역 인용 그래프, GROBID나 특정 외부 API 사용은 이 동작만으로 확인할 수 없다. [Attention Is All You Need PDF](https://www.alphaxiv.org/pdf/1706.03762)에서도 `#cite.*` 링크는 확인됐지만, 시도한 첫 링크에서는 같은 카드 동작을 확인하지 못했다. 이 차이를 원인이나 서비스 전체의 보장으로 해석하지 않는다.

**같은 PDF의 재현:** PDF.js에서 `cite.chem` 목적지는 PDF 10쪽 `FitH 608.104`. 첫 줄 기준선 596.149, 다음 줄 584.194에 참고문헌 `[1]`이 있으며 둘째 줄에는 DOI 링크 주석이 있다. 따라서 이 사례는 `PDF 링크 → 목적지 좌표 → 참고문헌 행 → DOI`만으로 재현 가능하다. PDF.js 배포본의 [API](https://mozilla.github.io/pdf.js/api/)에서 링크·목적지·페이지·텍스트 API를 사용한다. 일반 AnnotationLayer나 PDF 액션 실행을 켤 필요는 없다.

**Postudio 현황:** `pdf-references.ts`는 `cite.*` 문자열 목적지, 가까운 `[n]` 행·DOI 링크만 인식한다. `PaperReader.svelte`는 해당 페이지를 클릭할 때 추출하고 상단 우측 고정 카드에 띄운다. `ReferenceLookup.svelte`에서 사용자가 필드를 검토한 뒤 조회한다. 서버 `library/references`의 정확 ID 검사는 최대 10,000개 서재 행을 페이지로 읽어 비교한다. 현재 Gap은 클릭 검출 그 자체보다 **참고문헌 행 매핑의 커버리지 · 클릭 즉시 카드 · 사용자의 다음 행동**이다.

## 소스 실측과 역할 분담

서지 본문 수치를 평가한 것이 아니라 각 버전의 공식 HTML을 받아 DOM 상태를 세었다. `인용 래퍼`는 `ltx_cite`, `항목`은 `ltx_bibitem`, `링크`는 `href="#bib.…"`의 실제 앵커 수. arXiv HTML에는 탐색 링크도 포함될 수 있으므로 논문별 재현율로 해석하면 안 된다.

| 공식 arXiv HTML | 인용 래퍼 | 참고문헌 항목 | 내부 bib 링크 |
|---|---:|---:|---:|
| [OdorSpaces v1](https://arxiv.org/html/2611.05738v1) | 52 | 73 | 109 |
| [Attention v7](https://arxiv.org/html/1706.03762v7) | 63 | 40 | 76 |
| [Isaac Lab v1](https://arxiv.org/html/2511.04831v1) | 155 | 118 | 177 |

| 소스 | 사용 목적 | 제한 / 사용하면 안 되는 추론 |
|---|---|---|
| PDF 명시적 링크 + 텍스트 레이어 | 정확한 클릭 영역, PDF 페이지·위치, 원래 인용 문구 | 링크가 없거나 다른 이름/직접 목적지일 수 있다. 좌표 하나로 다른 열의 행이나 인접 숫자를 고르면 안 된다. |
| [버전 일치 arXiv HTML](https://info.arxiv.org/about/accessible_HTML.html) | 구조화된 인용→bibliography 매핑, 분리된 제목·식별자 후보 | HTML의 label·id는 PDF 물리 위치가 아니다. 버전 확인, 주변 텍스트 정렬과 고유 매치가 필요. HTML 미지원/변환 실패를 정상 상태로 다룬다. |
| [GROBID](https://grobid.readthedocs.io/en/latest/Grobid-service/), [PDF 좌표](https://grobid.readthedocs.io/en/latest/Coordinates-in-PDF/) | PDF-only 문헌에서 `processFulltextDocument`, TEI `ref`/`biblStruct`, 참고문헌과 본문 표식의 연결 후보, 요청 시 좌표 | 우리 데이터 성능은 미측정. 별도 자원·운영 필요. 파일·페이지·동시 작업 제한, 격리 로컬 워커, `consolidateCitations=0`부터 검증. OCR 또는 모든 논문 지원을 약속하지 않는다. `processReferences`만 쓰면 본문 클릭 좌표가 완성되는 것은 아니다. |
| [Crossref REST](https://www.crossref.org/documentation/retrieve-metadata/rest-api/), [OpenAlex Works](https://help.openalex.org/data/works/attributes/), [Semantic Scholar API](https://www.semanticscholar.org/product/api) | DOI/아카이브 식별자의 서지 보강, 제목·저자·연도 후보 탐색 | 같은 예제 DOI 조회에서 Crossref·OpenAlex는 성공했고 Semantic Scholar는 429였다. 속도·범위 우열의 일반화가 아니라 실패/캐시/폴백 필요성의 증거. 인용 그래프의 `referenced_works`는 개별 PDF 본문 인용과 위치의 대응표가 아니며 자동 번호 매핑에 쓰지 않는다. |

DOI 예제: [Crossref 레코드](https://api.crossref.org/works/10.1016%2F0092-8674%2891%2990418-X)에서 제목, Buck/Axel, Cell, 1991 확인. ISO 날짜와 정규화 DOI 등 필드별 출처를 보존한다. 공급자 이용 조건과 저장 범위는 별도로 점검한다. 원문에 접근 제한이 있으면 출판사 페이지 링크를 제공하고 우회하지 않는다.

## 추천 구조: 위치·문구·대상 문헌의 세 가지 증명을 분리

- `SourceVersionKey = (canonicalPaperId, declaredVersion, sha256(pdfBytes))`를 인덱스 키로 쓴다. 브라우저 PDF fingerprint는 현재 뷰의 호환성 확인용이지 장기 해시 대체물이 아니다.
- `CitationMention { versionKey, pageIndex, rects[], refKeys[], detection, confidence }`를 본문 클릭에 사용한다. PDF 좌표→viewport 변환 및 회전/zoom 후에도 읽던 위치가 맞아야 한다.
- `BibliographyEntry { versionKey, refKey, rawText, bibliographyAnchor?, fields[], extractedBy }`에 원문과 필드 출처를 저장한다. `ResolvedWork { canonicalIds, metadata, openTarget, resolution, provenance }`에는 **별도** 검증 상태를 둔다. PDF에 실제로 없던 필드를 참고문헌 인용문인 것처럼 채우지 않는다.
- `locateMention` 우선순위: PDF 링크 주석(명시 목적지/직접 목적지)을 먼저 받아 목적지가 확인된 참고문헌 섹션 안인지 검증 → 동일 버전 HTML과 본문 주변 구절이 유일하게 일치하면 언링크 표식 발견 → PDF-only에서는 GROBID 연결이나 검증된 숫자/저자·연도 매핑. `[3,7]`은 멀티 탭, `[3–7]`은 범위가 검증된 항목만 노출. `Figure 1`, 식 번호, 목록 인덱스는 citation overlay로 만들지 않는다.
- `extractEntry`는 섹션·열·행의 경계를 먼저 잡는다. 목적지 Y 근처 첫 `[n]` 규칙은 개선 대상: 수평 좌표, 다음 항목 경계, 다단/회전, 줄바꿈·하이픈을 적용한다. 추출 범위가 애매하면 클릭 시 문구 대신 페이지 이동만 제공한다.
- `resolveWork`는 로컬 서재 canonical DOI·arXiv alias exact index → 같은 DOI를 공식 레코드에서 확인 → identifier가 없으면 제목·첫 저자·연도로 외부 후보를 구한다. 후보 둘 이상/판본 충돌/동명 논문은 선택 화면에서 비교하고 자동 연결 금지. DOI 끝의 괄호·구두점은 정규화 과정에서 무조건 자르지 않고 PDF 주석과 대조한다. 저널 DOI와 arXiv 프리프린트는 같다는 근거가 있을 때만 연결하고, 버전과 접근 URL을 보존한다.

## 카드 흐름과 성능

1. 클릭 프레임에서 실제 인용 위치 가까이에 카드(데스크톱) 또는 하단 시트(모바일)를 표시한다. 원래 PDF와 채팅은 이동하지 않는다. 첫 프레임에 로컬 원문/상태를 표시하고, 보강 메타는 준비되는 대로 채운다. Escape·바깥 클릭·문서 전환으로 닫고, 트리거로 포커스를 돌려준다. 바깥 클릭 대상도 반드시 사용자 읽기/드래그를 막지 않는다.
2. 기본 액션은 **참고문헌 위치**, **리더에서 열기**(서재에 있는 논문 또는 검증된 공개 PDF), **채팅에서 검색**(확인된 공개 필드만 초안에 추가, 자동 전송 없음), **메타데이터**. 저장은 별도 승인 액션으로 유지한다. `확인 중 / 원문만 있음 / 정확 매칭 / 여러 후보 / 조회 불가`를 구분한다. 공식 링크가 있을 때만 `공식 페이지`를 노출한다.
3. 첫 열기 시 PDF 문서 인덱스 작업을 백그라운드로 한 번 예약하고 현재 페이지를 우선한다. 추출 결과는 PDF 해시와 엔진 버전으로 캐시하고, 대상 논문 서지 캐시는 DOI/arXiv로 분리한다. 외부 API는 전체 참고문헌을 열 때마다 호출하지 않고 클릭 시 누락 메타만 fetch하며 동시 요청 dedupe, 429 backoff, TTL을 둔다. 라이브러리에서 exact alias 조회는 같은 DB 스냅샷에서 결과를 반환하게 바꾼다. 카드 로컬 응답 목표 p95 100ms, 외부 응답은 별도 계측; 현재 실측 결과가 아닌 목표다.
4. **보안·범위:** PDF JS/폼/첨부 액션 미실행. 검증된 식별자로 공식 API 요청을 구성하며 PDF 주석 URL을 서버 fetch 대상으로 쓰지 않는다. 외부 보강에는 DOI/arXiv ID나 확인된 공개 제목만 넘기고 메모·질문·PDF 파일·임의 주변 문장을 보내지 않는다. 내부 페이지 위치와 보강 메타는 분리 저장하고 장치 간에 PDF 바이트를 복제하지 않는다.

## 실행 순서와 평가

1. **alphaXiv 사례와 동작 맞추기:** PDF 링크 목적지+서지 영역 검증, 클릭 위치 카드, 페이지+행 이동, exact DOI 조회, ‘서재 확인’의 수동 서식은 미확인/교정용으로 이동. 동일 문헌에 대해 최초/재클릭 지연을 측정한다. 로컬 exact alias 조회를 개선한다.
2. **arXiv 확대:** 버전 일치 HTML 파서, `id`/`href` 기반 매핑, HTML–PDF 주변 문구 정렬. HTML 없는 PDF와 회전·다단·컴파일러가 다른 PDF를 분리해서 평가한다.
3. **PDF-only 실험:** GROBID를 분리 워커로 검증한다. 같은 수작업 정답으로 브라우저 규칙과 비교해서 precision·coverage·지연·메모리 이점이 있는 클래스에서만 활성화한다. OCR은 별도 트랙.
4. **정답셋 제안**: 초기 20~30문서 / 150~250 mentions. OdorSpaces/Isaac Lab/Attention + 회전·두 열·그룹/범위·저자-연도·스캔·표/그림/수식 오탐·v1/v2 번호 변경·DOI만 있는 레퍼런스. (a) 클릭 표식→entry precision/coverage, (b) entry→canonical work precision/coverage, (c) 점프 쪽·행 정확도, (d) 첫/캐시 클릭 지연과 API 실패율을 **따로** 집계. 초기 승인 조건은 지정 golden fixture의 틀린 자동 연결 0건, 무응답/모호 상태의 정직한 대체 동작, Mac·LabPC에서 1440/390 브라우저 재현. 표본이 작으므로 전체 문헌 정확도를 의미하지 않는다.

참고문헌 그래프는 ‘이 논문이 어떤 논문을 언급했나’, 답변 근거 하이라이트는 ‘이 답변이 이 PDF의 어느 구절을 썼나’에 답한다. 같은 PDF 앵커 규격을 공유하더라도 두 이벤트와 UI를 혼동하지 않는다.
