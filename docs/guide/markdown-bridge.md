# Markdown에서 HWPX로

HwpForge는 Markdown을 HWPX로 변환하는 완전한 파이프라인을 제공합니다. LLM이 Markdown을 생성하면 HwpForge가 이를 한글 문서로 자동 변환합니다.

## MD → Core → HWPX 파이프라인

Markdown 경고의 `REPRESENTATION_LOST`는 버린 표현과 원래 위치를 전달합니다. 쓰기 결과와 위치·묶음 규칙은 [Markdown 쓰기 손실 경고](#markdown-쓰기-손실-경고)를 참고하세요. 읽기 위치는 API에 전달한 원문 전체의 UTF-8 바이트 범위이며 메시지는 모든 위치를 담습니다. `PLACEMENT_INCOMPATIBLE`은 내용은 유지했지만 한컴 주석 배치와 호환되지 않는 구조를 알립니다. 읽기는 정의 안의 중첩 주석 참조에서, styled 쓰기는 보존한 중첩 주석에서 이 경고를 냅니다.

```text
Markdown 문자열
    |
    v (MdDecoder::decode)
Document<Draft> + StyleRegistry
    |
    v (doc.validate())
Document<Validated>
    |
    v (HwpxEncoder::encode)
HWPX 바이트 → .hwpx 파일
```

각 단계는 독립적이므로, 중간 Core DOM을 직접 조작하거나 검사할 수 있습니다.

## MdDecoder::decode() 사용법

```rust,no_run
use hwpforge::md::{MdDecoder, MdDocument};

let markdown = r#"
---
title: 사업 제안서
author: 홍길동
date: 2026-03-06
---

# 개요

본 제안서는 신규 사업 기회를 설명합니다.

## 배경

시장 분석에 따르면 성장 가능성이 높습니다.
"#;

let MdDocument { document, style_registry, .. } = MdDecoder::decode_with_default(markdown).unwrap();

println!("섹션 수: {}", document.sections().len());
```

`MdDocument`에는 `document: Document<Draft>`, `style_registry: StyleRegistry`, `warnings: Vec<MdWarning>`이 포함됩니다. `warnings`에는 대상이 빈 이미지(`![x]()`)처럼 문서에 넣지 않은 것과 Markdown·HTML 링크에서 버린 허용하지 않는 URL이 남습니다. 일반 HTML 주석의 생략도 경고로 남습니다. URL 손실은 `REPRESENTATION_LOST`(`hyperlink` / `url_not_allowed`)이며 원문 전체의 UTF-8 바이트 범위를 메시지에 담습니다. 필드가 늘 수 있으므로 구조 분해에는 `..`을 붙입니다.

## YAML Frontmatter

Markdown 파일 상단에 `---` 블록으로 문서 메타데이터를 지정합니다.

```yaml
---
title: 문서 제목          # Metadata.title
author: 작성자 이름        # Metadata.author
date: 2026-03-06          # Metadata.created (ISO 8601)
template: government      # 파싱되지만 스타일 선택에는 쓰이지 않습니다 (inert)
metadata:                 # 아래 하위 필드를 담는 중첩 맵
  subject: 신규 사업 제안   # Metadata.subject
  keywords:                # Metadata.keywords (YAML 배열)
    - 사업
    - 제안
  modified: 2026-03-10     # Metadata.modified (ISO 8601)
---
```

최상위 필드:

| 필드       | Metadata 필드 | 설명                                              |
| ---------- | ------------- | ------------------------------------------------- |
| `title`    | `title`       | 문서 제목                                         |
| `author`   | `author`      | 작성자                                            |
| `date`     | `created`     | 작성일 (ISO 8601)                                 |
| `template` | _(없음)_      | 파싱되지만 스타일 선택에는 쓰이지 않습니다(inert) |
| `metadata` | _(중첩 맵)_   | 아래 하위 필드를 담는 컨테이너                    |

`metadata:` 아래의 하위 필드:

| 하위 필드  | Metadata 필드 | 설명                                                            |
| ---------- | ------------- | --------------------------------------------------------------- |
| `subject`  | `subject`     | 주제/설명                                                       |
| `keywords` | `keywords`    | 검색 키워드 (YAML 배열)                                         |
| `modified` | `modified`    | 수정일 (ISO 8601)                                               |
| `format`   | _(없음)_      | 값이 `lossless` 이면 lossless 출력 표식이라 디코드가 거부합니다 |

`subject`/`keywords`/`modified`는 반드시 `metadata:` 아래에 중첩해야 합니다 — 최상위에 쓰면 조용히 무시됩니다(`Frontmatter` 구조체가 이 키들을 최상위 필드로 갖지 않고, 모르는 키를 에러로 거부하지도 않기 때문입니다).

Frontmatter 없이도 디코딩이 가능하며, 메타데이터 필드는 빈 값으로 처리됩니다.

### 디코딩 후 메타데이터 확인

```rust,no_run
use hwpforge::md::{MdDecoder, MdDocument};

let markdown = "---\ntitle: 보고서\nauthor: 홍길동\ndate: 2026-03-06\n---\n\n# 본문\n";
let MdDocument { document, .. } = MdDecoder::decode_with_default(markdown).unwrap();

let meta = document.metadata();
assert_eq!(meta.title.as_deref(), Some("보고서"));
assert_eq!(meta.author.as_deref(), Some("홍길동"));
assert_eq!(meta.created.as_deref(), Some("2026-03-06"));
```

전체 메타데이터 필드와 프로그래밍 설정 방법은 [메타데이터 가이드](./metadata.md)를 참고하세요.

## 섹션 마커

`<!-- hwpforge:section -->` 주석으로 HWPX 섹션을 분리합니다. 한 Markdown 파일에서 여러 섹션(페이지 설정이 다른 구역)을 만들 때 유용합니다.

```markdown
# 1장 개요

첫 번째 섹션 내용.

<!-- hwpforge:section -->

# 2장 본론

두 번째 섹션 — 다른 페이지 설정 가능.
```

## 각주 (Footnote) / 미주 (Endnote)

GFM 각주 문법으로 각주와 미주를 표현합니다.

```markdown
본문에 각주를 답니다.[^1] 미주도 답니다.[^e1]

[^1]: 각주 본문입니다.

[^e1]: 미주 본문입니다.
```

- `[^라벨]`: 각주 — 관례적으로 숫자를 씁니다(`[^1]`), 하지만 규칙 자체는 아래 미주 형태(`e[0-9]+`)가 아니면 어떤 라벨도 각주로 인정됩니다(예: `[^note]`도 유효한 각주 라벨입니다).
- `[^eN]` (`e` + 숫자 1개 이상): 미주 — HwpForge dialect의 예약 네임스페이스입니다. 각주 의도로 `[^e1]`을 써도 미주로 정규화됩니다 (lossy 변환입니다).
- 정의는 여러 문단으로 이어갈 수 있습니다. 첫 문단 다음에 빈 줄을 두고, 이어지는 문단의 모든 줄을 4-space 들여씁니다.

```markdown
[^1]: 첫 번째 문단.

    두 번째 문단 (4-space 들여쓰기).
```

`hwpforge to-md`의 기본 `styled` 모드는 일반 각주·미주를 각각 `[^N]`·`[^eN]` 참조와 정의로 씁니다. 원래 문단이 빈 글·ASCII 공백·탭뿐인 일반 주석은 참조·정의 없이 생략하고 번호를 소비하지 않습니다. 빈 각주를 사이에 둔 글은 `BEFOREAFTER`가 되며, 뒤의 일반 각주는 `[^1]`, 미주는 `[^e1]`부터 시작합니다. 정확한 적용·제외 조건은 [Markdown 쓰기 손실 경고](#markdown-쓰기-손실-경고)를 참고하세요. `lossy`는 빈 주석도 `(footnote: ...)`·`(endnote: ...)` 인라인 텍스트로 펼치고 소속 손실을 보고합니다. 메모 밖 중첩 주석도 원래 빈 주석이면 생략합니다. 원래 빈 주석이 아니지만 그린 본문이 빈 중첩 주석은 `(주: …)` 인라인 표현과 `container_flattened`를 냅니다. 메모 본문 안 주석은 일반 빈 주석 생략의 대상에서 제외됩니다.

각주·미주의 본문 스타일은 명시 `markdown_mapping.footnote`·`endnote` → 공개 이름 `footnote`·`endnote` → 이전 예약 이름 → 자동 기본형 순으로 선택합니다. 자동 각주는 본문 모양에서 9pt·첫 줄 −6.55pt·130%로 만들고 목록 의미를 제거하며, 자동 미주는 선택한 각주 모양을 따르고 목록 의미를 제거합니다. 사용자 기본형의 크기·여백은 자동 값으로 덮지 않습니다. 매핑과 완결된 YAML 예시는 [주석 스타일 선택](./style-templates.md#markdown-주석-스타일-선택)을 참고하세요.

기존에 다른 용도로 `footnote`·`endnote`를 선언했다면 그 선언이 주석 기본형으로 선택되므로, 종전 용도를 유지하려면 별도의 주석 스타일을 명시 매핑하세요. 자동 스타일 이름은 주석 없는 변환에서도 바뀌며 기본 입력의 기존 등록 슬롯은 유지합니다. 한컴은 자동 `footnote`·`endnote`와 내장 `각주`·`미주` 스타일을 서로 다른 스타일로 둡니다. 경고 없이 열리고, 한컴에서 다시 저장해도 네 스타일의 이름이 그대로 남습니다(macOS 한컴오피스에서 확인).

주석 정의 안에서는 여러 문단·인라인 서식과 제목·목록·인용·코드·구분선·표·링크·그림을 읽습니다. 반복·유한 중첩 참조도 전개하되 배치 비호환을 경고합니다. [정의 예시와 안전 제한](#markdown-안의-html)을 참고하세요.

## 표 (Table)

GFM 표 문법을 지원합니다.

```markdown
| 항목 | 값     |
| ---- | ------ |
| 이름 | 홍길동 |
| 부서 | 기획팀 |
```

표 셀 안에는 링크, 이미지, 각주/미주 참조 등 인라인 요소도 담을 수 있습니다. 셀 안의 `<br>` 는 셀 문단을 나눕니다.

## Markdown 안의 HTML

디코더는 `to-md` 의 styled·lossy 보기가 쓰는 HTML을 읽고, 완결된 일반 HTML 주석은 아래 허용 자리에서 경고와 함께 생략합니다(읽기 보기가 쓰는 HTML 의 목록은 아래 "읽기 보기(styled·lossy)가 escape 하는 것과 쓰는 HTML" 절). 그 밖의 HTML, 대문자 태그, 표에 없는 속성은 `MD_DECODE_FAILED` 오류입니다.

아래 표의 태그 이름은 문법 개요입니다. 실제 입력은 보기가 쓰는 모양 그대로여야 합니다. 태그 이름은 소문자로 쓰고, 속성 값은 큰따옴표로 감싸며, `<br>` 는 닫지 않고, `<img>` 는 `/>` 로 끝냅니다. 예: `<a href="https://example.com">링크</a>`, `<img src="images/a.png" alt="a"/>`, `<td colspan="2">칸</td>`.

| HTML                                              | 읽는 방식                                                                                                                                                                                                                              |
| ------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `<strong>`·`<em>`·`<del>`·`<u>`·`<sup>`·`<sub>`   | 글자 모양(굵게·기울임·취소선·밑줄·위첨자·아래첨자). 열고 닫는 순서가 맞아야 하고, 문단·셀 안에서 닫혀야 합니다. 위첨자와 아래첨자를 함께 쓰면 오류입니다                                                                               |
| `<a href>`·`<img src alt>`                        | Markdown 링크·그림과 같습니다. 거부한 링크 URL은 `REPRESENTATION_LOST`와 여는 토큰의 원문 바이트 범위로 보고합니다(그림 파일 규칙은 동일)                                                                                              |
| `<br>`                                            | 본문·각주에서는 줄바꿈, 표 셀에서는 셀 문단 경계, 링크 안에서는 링크 글의 줄바꿈                                                                                                                                                       |
| `<table>`·`<tbody>`·`<tr>`·`<td colspan rowspan>` | 표. `<table><tbody>` 안에 `<tr>` 행과 `<td>` 셀이 오는 순서를 지켜야 합니다. 셀 안에는 글·서식·링크·그림·`<br>`·주석과 표(32단계까지)가 옵니다. span 은 1–65535 입니다. 행과 셀은 쓴 그대로 읽고, 표가 맞는지는 문서 검증이 판정합니다 |
| `<!-- hwpforge:section -->`                       | 구역 경계(본문에서만)                                                                                                                                                                                                                  |
| `<!-- chart -->`·`<!-- memo: … -->`               | 읽지 않고 건너뜁니다. 주석마다 경고 `CONTENT_LOST`(`MdWarning::ContentLost`)가 하나씩 나옵니다                                                                                                                                         |
| `<!-- 일반 주석 -->`                              | 본문 블록·인라인, 정의 안, HTML 칸 안에서 생략하며 `REPRESENTATION_LOST`(`html_comment` / `comment_discarded`)와 원문 바이트 범위를 보고합니다. 표 구조 사이의 칸 밖에서는 오류입니다                                                  |

주석 정의 안의 HTML 서식 태그는 정의 안에서 열고 닫아야 하며, 본문에서 연 태그는 정의가 닫을 수 없고 정의 글에 적용되지 않습니다.

각주·미주 정의 안에서는 문단·제목·글머리표/번호/체크 목록·인용·울타리/들여쓴 코드·구분선·GFM 표와 허용 HTML 표를 읽습니다. HTML 표는 본문과 같은 문법으로 `<tbody>`를 갖춰야 합니다. Markdown·HTML 링크와 그림도 본문의 URL·자산 정책을 따릅니다. 블록을 담는 문단은 주석 기본 스타일을 바탕으로 하고 표 칸은 본문 기본 스타일을 씁니다. 구역 표지와 정의 안의 정의 선언은 지원하지 않습니다.

```markdown
본문[^a]

[^a]: 첫 문단

    ## 주석 제목

    - 항목과 [링크](https://example.invalid/)

    | 항목 | 값 |
    | ---- | -- |
    | A    | B  |

    다음 주석[^b]과 반복 참조[^b]

[^b]: 안쪽 내용
```

반복·유한 중첩 참조는 각 사용처에 내용을 전개합니다. 정의 안 참조는 한컴의 중첩 주석 배치와 호환되지 않으므로 `PLACEMENT_INCOMPATIBLE` 경고가 납니다. 경고는 원문 사용처마다 하나이며 정의의 복제 횟수만큼 늘지 않습니다. Rust의 `PlacementIncompatible`은 `construct: "nested_note"`, `path: None`, `range: Some(…)`로 원문 전체의 UTF-8 바이트 범위를 가리킵니다(BOM·frontmatter 포함). HTML 칸의 날 참조에도 같은 규칙을 적용합니다.

참조 사슬은 바깥 주석을 포함해 32개까지 읽고, Core 구조 깊이 검증도 별도로 적용합니다. 순환·참조 깊이 초과는 Rust `E6003`, 문서 전체의 8 MiB 전개 예산 초과는 `E6016`입니다. 예산은 글뿐 아니라 복제되는 구조와 링크·그림 경로 같은 문자열도 셉니다. CLI·MCP·Python의 실패 코드는 `MD_DECODE_FAILED`입니다. 공개 오류 값 `E6015`는 호환을 위해 남지만 일반 정의 안 참조를 거부하는 데 쓰지 않습니다.

`<br>`·서식과 chart·memo 주석도 읽고 일반 HTML 주석은 경고와 함께 생략합니다. chart·memo 생략만 남은 정의에는 `CONTENT_LOST`, 일반 주석만 남은 정의에는 `REPRESENTATION_LOST`가 나옵니다. 빈 대상 그림은 `IMAGE_EMBED_SKIPPED`와 함께 생략합니다. 글 뒤의 생략한 독립 블록은 빈 문단 자리로 남고 인라인 생략은 새 문단을 만들지 않습니다. 남은 문단은 빈 서식 문단까지 유지하며, 문단이 없으면 빈 문단 하나를 남깁니다. 원래 빈 정의·공백뿐인 정의·`<br>`뿐인 정의는 계속 `EmptyNoteDefinition` 오류입니다.

styled 쓰기는 각주·미주의 실제 목록·이어지는 문단·제목·코드·식별 가능한 인용·표·그림을 정의 안에 보존합니다. 메모 밖 중첩 주석은 별도 참조·정의로 쓰고, 보존한 중첩 발생처마다 `PLACEMENT_INCOMPATIBLE`을 냅니다. 다만 원래 빈 주석은 생략하며, 원래 빈 주석은 아니지만 그린 본문이 빈 중첩 주석(LF·CR·비분리 공백·책갈피만 있는 경우 등)은 `(주: …)` 인라인 표현으로 쓰고 `REPRESENTATION_LOST`의 `container_flattened`를 냅니다. 쓰기 경고는 원래 Core run 경로를 가리키며 Rust에서는 `path: Some(…)`, `range: None`입니다. 메모 본문 안 주석은 기존 `(주: …)` 표현을 유지합니다.

````markdown
본문[^1]

[^1]: - 항목

      이어지는 글

      ```text
      코드
      ```

    | 칸 |
    | -- |

    ![그림](images/image.png)

    > 주석 인용

    안쪽 주석[^e1]

[^e1]: 미주 내용
````

정의의 뒤 문단과 실제 블록의 뒤 줄에는 네 칸을 붙이고, 목록의 이어지는 블록은 목록 내부 들여쓰기도 더합니다. 첫 글 문단의 빈 줄(공백·탭뿐인 줄 포함) 뒤 글도 정의 안에 남깁니다. 실제 목록으로 보존된 문단에는 `LIST_SEMANTICS_LOST`를 내지 않지만, 표 칸·캡션·글상자 안에서 글로 투영한 목록과 평문 대체로 목록을 잃은 문단에는 유지합니다. 새 블록·중첩 참조 출력은 이전 디코더에서 거부될 수 있습니다.

수식은 표시 결과만 남고 Equation 종류는 복원되지 않습니다. 표식 없는 인용 구조의 역추론, 중첩 깊이·목록 안 인용 구조·기본 기울임에 합쳐진 명시적 강조의 복구, 공유 번호의 화면 일치, LF만 있는 주석과 선행 LF 보존, 메모 안 주석의 새 표현은 지원 범위가 아닙니다.

파일 스타일 조회를 사용하는 styled·lossy는 본문 문단의 스타일 참조 이름이 정확히 `blockquote`이고, 실제 `>` 출력이 인용 블록 하나 안의 문단 하나로 되읽힐 때 복구합니다. 강조·링크·줄바꿈·캡션 없는 인라인 그림은 허용합니다. 표·캡션 있는 그림·내용이나 캡션이 블록을 내는 도형은 제외하며, 글 자체가 인용 안에서 코드·HTML 등 별도 블록을 만들어도 기존 비인용 경로로 씁니다. 이 출력 판정은 styled 주석 인용에도 적용합니다. 빈 출력에는 인용 손실 경고를 내지 않습니다. 실제 제목·목록·유효한 이어짐을 우선하며, 모양 번호·여백·기울임만으로 인용을 추정하지 않습니다. styled 주석 인용은 각주 역할의 `__hwpforge_md_footnote_blockquote`, 미주 역할의 `__hwpforge_md_endnote_blockquote`만 복구합니다. 다른 역할로 옮긴 이름과 표식 없는 이전 주석 파일은 자동 복구하지 않습니다. lossy 주석은 기존 한 줄 투영을 유지합니다.

`REPRESENTATION_LOST`의 `blockquote` / `nesting_flattened`는 중첩 깊이를 한 수준으로 읽은 손실, `blockquote` / `container_flattened`는 목록 소속을 유지하며 인용을 평탄화한 읽기 손실 또는 식별한 인용을 표 칸의 인라인 내용으로 쓰거나, 바깥 문단을 위 출력 조건에 따라 비인용 경로로 쓴 손실입니다. 읽기는 원문 전체의 UTF-8 바이트 범위, 쓰기는 실제 손실 문단(표 칸 또는 바깥 문단)의 Core 경로를 보고합니다. 정의를 여러 번 전개해도 읽기 경고는 원문 발생 수만큼만 나옵니다. lossy 주석의 기존 컨테이너 손실에 인용 손실을 중복 보고하지 않습니다.

실제로 복구된 본문 인용은 왼쪽 여백이 기본 템플릿의 20pt와 정확히 같고 같은 모양의 모든 사용처가 그 여백을 돌려받을 때만 `PARAGRAPH_MEASURE_LOST`의 `margin_left`를 면제합니다. 다른 여백·미복구 공유 사용처·안전 검사 후 평문 대체에는 경고가 남습니다. 첫 줄 `indent`와 각주·미주의 여백·들여쓰기 경고도 유지합니다.

HTML 표 안의 글은 HTML 글로 한 번만 읽습니다. `**굵게**` 같은 Markdown 은 셀 안에서 글자 그대로 남습니다. 예외는 각주·미주 참조 하나입니다. styled 보기는 셀 글의 `[` 를 `&#91;` 로 쓰므로, 셀 안의 날 `[^1]` 은 보기가 쓴 참조이고 문서 끝 정의와 이어집니다. `&#91;^1]` 은 글자 `[^1]` 입니다.

## 이미지

```markdown
![대체 텍스트](images/photo.png)
```

- 지원 포맷: PNG, JPEG, GIF, BMP, WMF, EMF (SVG는 지원하지 않습니다) — 확장자가 아니라 실제 바이트를 스니핑해 포맷을 확인합니다.
- 경로(상대·절대 모두)는 정규화한 뒤 **Markdown 파일이 있는 디렉터리 하위에 있는지** 검사합니다. `../`로 그 디렉터리를 벗어나는 경로는 거부되지만, 그 디렉터리 안을 가리키는 절대 경로는 허용됩니다 — 거부되는 것은 "절대 경로"가 아니라 "벗어나는 경로"입니다.
- `data:` URI(base64)도 지원합니다 — 네트워크 접근 없이 로컬에서 바로 디코드됩니다. 기준 디렉터리가 없는 인라인 텍스트/stdin 입력에서는 `data:` URI만 임베드할 수 있습니다.
- `http(s)` 원격 URL은 네트워크 접근을 금지하는 정책상 거부됩니다.
- 실패한 참조(파일 없음·경로 탈출·원격 URL·미지 포맷 등)는 경고와 함께 이미지 run이 드롭됩니다 — 결과 문서에 깨진 참조가 남지 않습니다.
- 파일 크기 상한은 50MB입니다.

## 구분선과 섹션 구분자

Markdown의 `---`(frontmatter 블록 밖에서 단독으로 쓴 thematic break)는 리터럴 `"---"` 문단으로 변환됩니다 — 페이지나 섹션을 나누는 구분자가 아닙니다. HWPX 섹션(다른 페이지 설정 구역)을 나누려면 반드시 `<!-- hwpforge:section -->` 주석을 사용하세요 (앞의 [섹션 마커](#섹션-마커) 참고).

## H1-H6 → 개요 1-6 자동 매핑

Markdown 헤딩은 한글의 개요 스타일로 자동 변환됩니다.

| Markdown    | 한글 스타일         |
| ----------- | ------------------- |
| `# H1`      | 개요 1 (style ID 2) |
| `## H2`     | 개요 2 (style ID 3) |
| `### H3`    | 개요 3 (style ID 4) |
| `#### H4`   | 개요 4 (style ID 5) |
| `##### H5`  | 개요 5 (style ID 6) |
| `###### H6` | 개요 6 (style ID 7) |
| 일반 문단   | 본문 (style ID 0)   |

## 목록 → 한컴 글머리표·번호 문단

Markdown 목록은 한컴의 글머리표·번호·체크 문단으로 바뀝니다. 표지(`-`, `1.`, `[x]`)는 글자로 남지 않고 문단 모양의 목록 설정이 됩니다. 한컴에서 문단을 고치면 기호와 번호가 그 설정대로 따라옵니다.

| Markdown                      | 한컴 문단(기본 템플릿)                                                                                    |
| ----------------------------- | --------------------------------------------------------------------------------------------------------- |
| `- 항목`                      | 글머리표 문단. 수준 0·1·2 의 기호는 `•`·`◦`·`▪`, 그 뒤 수준은 이 셋을 되풀이                              |
| `1. 항목`                     | 번호 문단. 수준 0–5 는 `1.`·`가.`·`1)`·`가)`·`(1)`·`(가)`, 수준 6·7 은 원문자 숫자·한글, 수준 8·9 는 `1.` |
| `- [ ] 할 일`·`- [x] 끝난 일` | 체크 문단(`☐`·`☑`). 번호 목록 안의 체크 항목(`1. [x] …`)도 체크 문단                                      |

- **수준**: 중첩 깊이가 수준입니다(0부터). 수준마다 왼쪽 여백이 20pt 씩 깊어지고, 첫 줄 내어쓰기는 없습니다(한컴이 둘째 줄을 기호 뒤 글이 시작하는 자리에 맞춥니다). 9 보다 깊은 목록은 수준 9 로 쓰고 `LIST_LEVEL_CLAMPED` 를 냅니다.
- **번호 형식과 Markdown**: 번호 형식은 한컴에서 보이는 모양입니다. HWPX 를 Markdown 으로 다시 쓰면 번호 형식과 상관없이 `1.` 표지로 나오고, 나란히 놓인 두 번호 목록을 가를 때만 `1)` 을 씁니다.
- **항목 안의 블록**: 항목의 둘째 문단, 항목 안의 표·코드 블록은 그 항목의 이어지는 문단(기호 없음, 왼쪽 여백은 항목 여백에 기호 폭 20pt 를 더한 값)입니다. 한컴에서 기호 폭은 번호 값과 상관없이 글자 크기의 2배로 고정해 쓰므로, 기본 글자 크기 10pt 에서는 항목 글과 이어지는 문단이 같은 자리에서 시작합니다. 글자 크기가 다르면 항목 글과 어긋날 수 있습니다. 기호 폭 고정은 그 수준의 숫자·한글·원문자 번호 하나에 ASCII 문자만 붙고 글자 크기의 2배 안에 드는 번호 형식에만 적용하고, 그 밖의 형식은 번호 값을 따릅니다. 표는 항목 글이 시작하는 자리에서 시작하고, 본문 표처럼 오른쪽 여백에서 끝나도록 열 폭을 그만큼 줄입니다. 항목 여백이 쪽 폭을 다 차지해 남는 폭이 없으면 열마다 최대 40mm 로 써서 오른쪽 여백을 넘을 수 있습니다. Markdown 표는 본문과 항목 안 모두 다음 줄과 붙어 보이지 않도록 아래에 10pt 를 비웁니다. 코드는 공백·탭·빈 줄을 그대로 두고, 마지막 줄 끝의 줄바꿈 하나만 뺍니다. 그래서 빈 줄 하나뿐인 코드 블록은 빈 코드 블록과 같은 문단이 됩니다. 글이 없는 항목(`-` 만 있는 줄, 표나 하위 목록으로 시작하는 항목)도 기호만 있는 빈 문단으로 남습니다.
- **항목 안의 제목·구분선**: 항목 밖의 제목·`---` 문단이 됩니다(항목 머리는 남음). 문단마다 `LIST_SEMANTICS_LOST` 를 냅니다.
- **번호 목록마다 다시 시작**: 번호 목록 하나(같은 `Start(List)` 의 항목들)마다 번호 정의를 하나씩 씁니다. 본문 뒤의 두 번째 `1.` 목록, 같은 부모 아래 나란히 놓인 두 하위 목록(`1.` 다음 `1)`)은 각각 1 부터 다시 셉니다. 한컴도 번호를 다시 시작할 때 새 번호 정의를 만듭니다. 한 문서는 번호 정의를 1024 번까지 복제합니다. 첫 번호 목록은 템플릿의 번호 정의가 Markdown 처럼 시작하면(번호 정의의 시작 0, 모든 수준의 시작 1. 기본 템플릿이 그렇습니다) 그 정의를 그대로 쓰므로, 1025 번째 목록까지 각자 셉니다. 그렇지 않은 템플릿은 첫 목록부터 복제하므로 1024 번째 목록까지입니다. 그 뒤의 목록은 템플릿의 번호 정의를 함께 써서 번호가 이어질 수 있고, `NUMBERING_PRESENTATION_LOST` 를 한 번 냅니다.
- **시작 번호**: 1 이 아닌 수로 시작하는 목록(`3. 항목`)은 1 부터 쓰고 `LIST_START_NORMALIZED` 를 냅니다(한컴이 시작 번호를 어느 값으로 보이는지 아직 확인하지 않았습니다). 체크 항목만 있는 목록은 번호를 쓰지 않으므로 경고가 없습니다.
- **상위 수준 번호를 쓰는 서식**: 템플릿의 번호 서식이 더 얕은 수준의 번호를 가리키면(`^1.^2`), 하위 목록은 자기 번호 정의 안의 그 수준을 세므로 바깥 목록의 번호가 보이지 않습니다. 그 정의에 `NUMBERING_PRESENTATION_LOST` 를 한 번 냅니다. 자기 수준만 쓰는 서식(`(^2)`)은 그대로 됩니다.
- **목록 정의가 없는 템플릿**: 템플릿에 그 종류의 목록 역할이 없으면([스타일 템플릿](./style-templates.md#markdown-목록-역할)) 그 항목은 목록이 아닌 문단으로 글과 순서만 남고, 종류마다 `LIST_DEFINITION_MISSING` 을 한 번 냅니다.

반대로 HWPX 를 Markdown 으로 읽을 때(styled·lossy)는 한컴의 글머리표·번호·체크 문단을 `-`, `1.`, `- [x]` 항목으로 씁니다. 번호는 늘 `1.` 로 시작합니다(한컴이 계산한 번호를 다시 세지 않습니다). 나란히 놓인 서로 다른 번호 정의의 목록은 `1.` 와 `1)` 를 번갈아 써서 따로 읽히게 합니다. 항목의 코드 문단에 한컴에서 표·그림·컨트롤을 넣으면 그 문단은 코드 블록으로 쓸 수 없어 항목의 일반 이어지는 문단으로 쓰고, 코드의 공백 보존은 적용되지 않습니다. 한컴 문서에서 같은 번호 정의가 다른 블록 뒤에서 이어지면 Markdown 은 다시 1 부터 쓰므로 `NUMBERING_PRESENTATION_LOST` 를 냅니다. 표 칸·글상자·캡션 안에서 글로 투영한 목록과 lossy의 주석 목록은 문단마다 `LIST_SEMANTICS_LOST`를 냅니다. styled 주석 정의의 실제 목록으로 남은 문단은 이 경고에서 제외합니다. lossy 보기가 원본 목록을 읽으려면 원본 스타일이 필요합니다. CLI 의 `to-md`, Python 의 `to_md`, MCP 의 `hwpforge_to_md`(styled 만)는 늘 원본 스타일로 읽습니다. Rust 에서 lossy 로 읽을 때는 `MdEncoder::encode_lossy_with_styles` 가 그 경로이고, 스타일을 받지 않는 `encode_lossy` 는 목록을 알지 못합니다. 머리말·꼬리말·바탕쪽 내부와 lossy 메모 본문의 목록은 전체 생략 경고로 대표하고 `container_projection`을 따로 보고하지 않습니다. [쓰기 손실 표](#markdown-쓰기-손실-경고)를 참고하세요.

styled 는 본문·목록 항목·목록의 이어지는 문단에서 표 바로 뒤의 공백·탭(Unicode 공백 포함)을 쓰지 않습니다. 이 공백 때문에 표의 마지막 행이 일반 글로 읽히는 일을 막습니다. 줄바꿈이 섞인 공백은 그대로 쓰며, 표·그림 등 개체 사이를 나누는 공백과 빈 줄은 유지합니다. 각주·미주 정의 안의 표에도 같은 규칙을 적용합니다.

lossy 보기는 본문 글자 `1. 항목` 을 escape 하지 않습니다(아래 "읽기 보기가 escape 하는 것" 절). 그래서 lossy Markdown 을 다시 `convert` 하면 그런 본문 문단이 번호 문단이 됩니다. 시작 번호가 1 이 아니면 `LIST_START_NORMALIZED` 가 그 사실을 알립니다.

## MdEncoder — Core → Markdown

반대 방향(HWPX → Markdown) 변환도 지원합니다. styled·lossy·lossless 보기를 제공합니다.

```rust,no_run
use hwpforge::md::MdEncoder;
use hwpforge::hwpx::HwpxDecoder;

let result = HwpxDecoder::decode_file("document.hwpx").unwrap();
let validated = result.document.validate().unwrap();

// Lossy 모드: 읽기 좋은 GFM (표, 이미지 등 일부 정보 손실)
let gfm = MdEncoder::encode_lossy(&validated).unwrap();

// Lossless 모드: YAML frontmatter + HTML-like 마크업 (보존 범위 확인용 기계 보기)
let lossless = MdEncoder::encode_lossless(&validated).unwrap();
```

| 모드              | 특징                                       | 용도                        |
| ----------------- | ------------------------------------------ | --------------------------- |
| `encode_styled`   | 스타일을 반영한 Markdown과 이미지·경고     | 문서 읽기와 손실 확인       |
| `encode_lossy`    | 읽기 좋은 GFM                              | 사람이 읽는 문서 미리보기   |
| `encode_lossless` | 아래 보존 범위 안에서 보존, 못 담으면 거부 | 보존 범위 확인(기계용 보기) |

### Markdown 쓰기 손실 경고

styled·lossy는 표시 글이 남더라도 원래 개체 종류·소속이 사라지거나 개체를 생략하면 `REPRESENTATION_LOST`를 보고합니다. Rust의 styled 결과는 `MdOutput::warnings`, lossy 결과는 `encode_lossy_with_report`·`encode_lossy_with_styles`·`encode_with_report`가 돌려주는 경고 목록에서 확인합니다. `encode_lossy`·`encode`는 문자열만 반환하므로 경고가 필요하면 해당 보고서 반환 함수를 사용하세요.

| 대상·kind                                                                         | styled의 reason                                                                   | lossy의 reason                       | 발생 조건                                                                                                                               |
| --------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- | ------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------- |
| 표 칸 또는 출력 조건을 충족하지 못한 바깥 인용 `blockquote`                       | `container_flattened`                                                             | `container_flattened`                | 실제 손실 문단 경로. 빈 출력에는 인용 손실 없음. lossy 주석 컨테이너 손실에는 중복 추가하지 않음                                        |
| 링크 `hyperlink`                                                                  | `url_not_allowed`                                                                 | `url_not_allowed`                    | 허용하지 않는 목적지를 버리고 표시 글만 씀. 메모 본문 내부는 제외                                                                       |
| 원래 빈 일반 각주·미주 `footnote`·`endnote`                                       | `empty_note`                                                                      | `container_flattened`                | styled는 아래 조건의 일반 참조·정의를 생략. lossy는 빈 주석도 인라인 출력                                                               |
| 그 밖의 일반 각주·미주 `footnote`·`endnote`                                       | 없음                                                                              | `container_flattened`                | styled 일반 참조·정의는 유지하고 lossy는 인라인으로 펼침                                                                                |
| 메모 밖 중첩 각주·미주 `footnote`·`endnote`                                       | 보존 시 없음; 원래 빈 주석은 `empty_note`; 그린 본문이 비면 `container_flattened` | `container_flattened`                | styled는 참조·정의 보존 시 `PLACEMENT_INCOMPATIBLE`로 원래 Core 경로를 보고. 원래 빈 주석은 생략하고, 그린 본문만 비면 `(주: …)`로 출력 |
| 주석 문단의 쪽 나누기 `page_break`                                                | `omitted`                                                                         | `omitted`                            | 각주·미주 소유 문단의 쪽 속성. 다른 컨테이너 문단의 쪽 속성까지 진단하지 않음                                                           |
| 수식 `equation`                                                                   | `kind_projected_to_text`                                                          | `omitted`                            | styled의 LaTeX·안전 표시·깊은 수식의 글자 표시 모두 수식 종류를 잃음                                                                    |
| 알 수 없는 컨트롤 `unknown_control`                                               | `kind_projected_to_text`                                                          | `kind_projected_to_text`             | 태그·표시 글이 비어 있어도 종류 손실                                                                                                    |
| 덧말·겹치기·상호 참조 `dutmal`·`compose`·`cross_ref`                              | `kind_projected_to_text`                                                          | `kind_projected_to_text`             | 표시 글을 씀. 표시 글이 비어도 진단                                                                                                     |
| 단일·경로·요약·날짜 필드 `field`·`path_field`·`unknown_summary`·`date_code_field` | `kind_projected_to_text`                                                          | `kind_projected_to_text`             | 표시 글을 쓰며 원래 필드 기능은 남지 않음. 빈 표시 글도 포함                                                                            |
| 일반 범위 필드 `field_boundary`                                                   | `kind_projected_to_text`                                                          | `kind_projected_to_text`             | annotation 없는 시작 경계에 한 번 보고. 끝 경계에는 추가하지 않음                                                                       |
| 글맵시 `text_art`                                                                 | `kind_projected_to_text`                                                          | `omitted`                            | styled는 표시 글만 쓰고 lossy는 생략                                                                                                    |
| 글상자·타원·다각형 `text_box`·`ellipse`·`polygon`                                 | `container_flattened` 또는 `omitted`                                              | `container_flattened` 또는 `omitted` | 실제 본문·캡션 출력이 있으면 styled 평탄화. lossy는 본문 출력 여부로 결정하고 캡션만 있으면 전체 생략                                   |
| 묶음 `group`                                                                      | `container_flattened` 또는 `omitted`                                              | `container_flattened` 또는 `omitted` | 자식이 있으면 펼침, 자식이 없으면 생략. 자식의 출력 유무와 구별                                                                         |
| 표·그림 캡션 `table_caption`·`image_caption`                                      | `container_flattened`                                                             | `container_flattened`                | 문단이 있는 캡션을 출력하며 원래 소속이 빠짐. 문단 0개 캡션은 제외                                                                      |
| 도형 캡션 `shape_caption`                                                         | `container_flattened`                                                             | `omitted`                            | styled는 캡션을 출력. lossy는 도형 본문을 출력할 때 캡션 생략을 보고하고, 도형 전체 생략이면 도형 경고로 대표                           |
| 선·사각형·호·곡선·연결선 `line`·`rect`·`arc`·`curve`·`connect_line`               | `omitted`                                                                         | `omitted`                            | 도형 자체를 생략. styled가 캡션을 쓰면 캡션 소속 손실도 별도로 보고                                                                     |
| 책갈피·찾아보기 `bookmark`·`index_mark`                                           | `omitted`                                                                         | `omitted`                            | 원래 개체를 생략                                                                                                                        |
| 쪽 번호·인라인 쪽 번호 `page_number`·`inline_page_number`                         | `omitted`                                                                         | `omitted`                            | 원래 번호 개체를 생략                                                                                                                   |
| 번호 다시 시작·감추기 `new_number`·`page_hiding`                                  | `omitted`                                                                         | `omitted`                            | 원래 개체를 생략                                                                                                                        |
| 자동 번호 `auto_number`                                                           | `kind_projected_to_text`                                                          | `kind_projected_to_text`             | 숫자·접두·접미 표시만 남음                                                                                                              |
| 내장 차트 `embedded_chart`                                                        | `omitted`                                                                         | `omitted`                            | 일반 차트와 구별하여 생략                                                                                                               |
| 일반 차트 `chart`                                                                 | 새 쓰기 경고 없음                                                                 | `omitted`                            | styled는 차트 주석으로 쓰고, 이를 다시 읽을 때 `CONTENT_LOST`를 받음                                                                    |
| 메모·annotation `memo`                                                            | 새 쓰기 경고 없음                                                                 | `omitted`                            | styled는 메모 주석을 쓰고, lossy는 내용을 생략. 밖에 출력한 anchor는 별도로 진단                                                        |
| 머리말·꼬리말·바탕쪽 `header`·`footer`·`master_page`                              | `container_omitted`                                                               | `container_omitted`                  | 내용이 비어도 존재하는 운반체 하나마다 전체 생략을 보고                                                                                 |

메시지는 `kind`·`reason`과 입력 Core의 원래 구역·경로를 모두 담습니다. 같은 구역·최상위 문단·종류·이유의 손실은 위치 목록 하나로 묶이며, 위치는 실제 출력에서 처음 기록한 순서로 남습니다. 서로 다른 문단·구역은 합치지 않고, 같은 구역의 본문 묶음 뒤에 머리말·꼬리말·바탕쪽을 원래 순서로 보고합니다. 경고 객체 수와 손실 발생처 수는 다를 수 있습니다.

전체 생략한 운반체·도형의 내부 세부 손실은 대표 경고로 묶습니다. 머리말·꼬리말·바탕쪽 내부와 lossy 메모·annotation 본문의 목록에는 `LIST_SEMANTICS_LOST`의 `container_projection`을 따로 보고하지 않습니다. 평탄화 뒤 실제 출력되는 자식의 손실은 별도로 보고합니다. styled 메모 주석 내부에는 새 세부 쓰기 손실을 더하지 않습니다. 차트·메모 주석을 읽을 때의 `CONTENT_LOST`는 읽기 경고입니다.

`EQUATION_AS_TEXT`는 수식을 Markdown에 안전한 글자로 표시한 사실을, `equation/kind_projected_to_text`는 원래 수식 종류가 사라진 사실을 알리므로 두 경고를 함께 받을 수 있습니다. HTML 칸이나 깊은 수식에 `EQUATION_AS_TEXT`가 추가되는 것은 아닙니다.

styled는 원래 주석 문단이 하나 이상 있고, 모든 문단에 쪽·단 나누기가 없으며, 모든 run이 빈 문자열·ASCII 공백·탭만 가진 `Text`·`InlineText` 또는 재귀적으로 같은 조건을 만족하는 빈 각주·미주인 주석을 참조·정의 없이 생략합니다. 빈 run 문단과 서식만 있는 빈 문단도 포함하며 번호를 소비하지 않습니다. 예를 들어 빈 각주 뒤에 `NOTE` 각주가 있는 결과는 다음과 같습니다.

```markdown
BEFORE[^1]AFTER

[^1]: NOTE
```

미주만 있다면 같은 자리에 `[^e1]`·`[^e1]: NOTE`가 나오며, 각주·미주는 독립적으로 셉니다. 빈 주석만 사이에 있다면 결과는 `BEFOREAFTER`입니다. 빈 자식만 가진 부모도 생략하며, 생략한 부모 내부의 자식 손실은 중복 보고하지 않습니다. LF·CR·비분리 공백, 표·그림·빈 주석 이외의 Control, 자식의 쪽·단 나누기가 있으면 출력이 비어도 이 규칙으로 생략하지 않습니다. lossy 인라인 주석과 메모 본문 안 주석은 적용 대상이 아닙니다. 문단 없는 주석의 Core 오류와 읽기의 `EmptyNoteDefinition` 거부는 별개입니다. 일반 HTML 주석만 든 정의를 읽으면 빈 Core 주석이 남고, 이를 다음 쓰기 호출에 넘겨 위 조건을 만족하면 생략됩니다.

Markdown으로 HWPX를 재생성할 때 원본 패키지의 서명·암호화 상태는 승계되지 않습니다.

Lossless 출력은 Markdown 변환의 입력이 아닙니다. 프론트매터에 늘 `metadata.format: lossless` 를 담고, 일반 Markdown 디코드(CLI·MCP 의 `convert`, Python `convert_md`, Rust `MdDecoder::decode`)는 이 표식을 보면 `MD_DECODE_FAILED`(Rust 는 `MdError::UnsupportedStructure`)로 거부합니다. 문서를 고쳐 다시 HWPX 로 만들려면 [JSON 왕복](../reference/cli.md#to-json)(`to-json` → 편집 → `from-json`)을 사용하세요. JSON 은 이미지를 담지 않으므로, `from-json --base` 로 기준 HWPX 의 이미지를 물려받습니다.

## 전체 파이프라인 예제 (MD string → HWPX file)

```rust,no_run
use hwpforge::md::{MdDecoder, MdDocument};
use hwpforge::hwpx::{HwpxEncoder, HwpxStyleStore};

fn markdown_to_hwpx(markdown: &str, output_path: &str) {
    // 1. Markdown 파싱 → Core DOM
    let MdDocument { document, .. } = MdDecoder::decode_with_default(markdown).unwrap();

    // 2. 문서 검증
    let validated = document.validate().unwrap();

    // 3. 한컴 기본 스타일 적용 후 HWPX 인코딩
    let style_store = HwpxStyleStore::with_default_fonts("함초롬바탕");
    let image_store = Default::default();
    let bytes = HwpxEncoder::encode(&validated, &style_store, &image_store).unwrap();

    // 4. 파일 저장
    std::fs::write(output_path, &bytes).unwrap();
    println!("저장 완료: {output_path}");
}

fn main() {
    let md = r#"
---
title: AI 활용 정책 제안서
author: 정책팀
date: 2026-03-06
---

# 제안 배경

인공지능 기술의 급속한 발전에 대응하여 정책 수립이 필요합니다.

## 현황 분석

국내외 AI 활용 사례를 분석하였습니다.

## 정책 방향

단계적 도입과 윤리적 기준 마련을 제안합니다.
"#;

    markdown_to_hwpx(md, "proposal.hwpx");
}
```

## HWPX → Markdown 변환 (RAG/LLM 활용)

HWPX 문서를 Markdown으로 변환하면 LLM이나 RAG(Retrieval-Augmented Generation) 시스템에서 직접 활용할 수 있습니다.

### 의존성 설정

`Cargo.toml`에 `md` 기능을 활성화합니다:

```toml
[dependencies]
hwpforge = { version = "0.20", features = ["md"] }
```

### Lossy vs Lossless 모드 선택

| 기준          | Lossy (`encode_lossy`)      | Lossless (`encode_lossless`)                 |
| ------------- | --------------------------- | -------------------------------------------- |
| **출력 형식** | 표준 GFM Markdown           | YAML frontmatter + HTML 마크업               |
| **가독성**    | 높음 (사람/LLM 모두)        | 낮음 (기계 파싱용)                           |
| **정보 손실** | 스타일/레이아웃 일부 손실   | [보존 범위](#lossless-보존-범위) 안에서 보존 |
| **RAG 추천**  | **추천** — 청크 분할에 적합 | 쓰지 않음                                    |
| **LLM 추천**  | **추천** — 토큰 효율적      | 보존 범위 확인 시(편집은 JSON 왕복)          |

Lossless 모드는 그림·도형·묶음의 개체 틀(원래 크기와 크기 고정)을 `data-original-width-unit`·`data-original-height-unit`·`data-size-protect` 속성으로, 표의 크기 고정을 `data-size-protect` 로 담고, Rust `MdDecoder::decode_lossless` 가 이를 되읽습니다(표에는 원래 크기가 없습니다). 이전 버전의 디코더가 이 속성들을 어떻게 읽는지는 아래 버전·도구 사이의 호환 표를 보세요.

### Lossless 보존 범위

Lossless 모드는 표 칸·행의 제목 속성(아래 문법)과 아래 "보존하는 것"을 Rust `MdDecoder::decode_lossless` 가 그대로 되읽을 수 있게 쓰고, "거부하는 것"이 있으면 일부를 버리는 대신 문서 전체를 거부합니다(`ENCODE_FAILED`, Rust 는 `MdError::UnsupportedStructure`). **두 목록 밖의 값은 모두 거부 없이 빠집니다.**

| 구분                    | 내용                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| ----------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 보존하는 것             | 구역의 쪽 크기·여백, 문단·run 구조와 글자, 문단 모양·글자 모양 번호(`para_shape_id`·`char_shape_id` — 문단 스타일 `style_ref` 는 아님), 표의 행·칸(병합·너비·배경·줄 나눔 방식)·행 높이·표 너비·크기 고정·칸 크기 고정·셀 영역, 표의 배치와 위치(바깥 여백 제외), 표 캡션의 글자·위치(측)·전체 폭 여부·저장된 너비, 링크(글자 링크와 그림 링크), 각주 본문, 그림·도형의 개체 틀(원래 크기·크기 고정), **그림**(본문·묶음 안 모두: 배치와 위치·바깥 여백, 크기, 자르기, 이미지 크기, 링크, 개체 번호, 그림 형식 이름 원문)과 본문 그림의 캡션(위치·간격·너비·전체 폭 여부·저장된 너비와 문단), **도형**(글상자·선·타원·다각형·사각형·호·곡선·연결선, 본문·묶음 안 모두: 정의점, 크기, 배치와 위치·바깥 여백, 선 색·두께·종류, 채우기(단색·그러데이션·무늬·없음), 회전·뒤집기·화살표·문단 첫 글자 장식·둥근 모서리, 글자의 세로 정렬, 글상자 안쪽 여백, 안의 문단), **묶음 개체**와 중첩 묶음, 그림·도형·묶음·표의 쌓임 순서(겹친 개체를 그리는 순서) |
| 빠지는 것(예)           | 문단의 쪽·단 나눔·개요 수준·`style_ref`·줄 배치 캐시, 탭 정보, 칸 여백·칸 세로 정렬, 표의 바깥 여백, 표 캡션의 간격·너비와 글자가 아닌 내용, 구역의 단·쪽 번호 등 쪽 설정 밖의 값, 머리말·꼬리말·바탕쪽과 그 안의 개체, 각주·미주 번호                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| 거부하는 것             | 묶음 안의 수식·차트·글맵시, 도형의 캡션, 그림 채우기, 예약 비트가 켜진 도형 색·칸 배경색, 문단 없는 글상자·점 세 개 미만 다각형(어디에 있든), 32 겹을 넘는 중첩, 회전값 NaN·무한대, 묶음 안 그림의 캡션, 표 캡션 안의 그림·묶음·도형, 그림 캡션과 도형 글 안의 내용이 빈 문단·표·칸·각주, 그 밖에 이 형식이 표현하지 못하는 컨트롤                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| 쓰지만 되읽지 못하는 것 | `<endnote>`·`<dutmal>`·`<compose>` — 이 요소가 든 Markdown 은 `decode_lossless` 가 오류를 냅니다                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| 되읽기                  | Rust API `MdDecoder::decode_lossless` 만 읽습니다. CLI·MCP 의 `convert`·Python `convert_md` 는 프론트매터의 `metadata.format: lossless` 표식을 보고 `MD_DECODE_FAILED` 로 거부합니다                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |

`<group>`·`<img>`·`<caption>` 과 도형 요소(`<textbox>`·`<line>`·`<ellipse>`·`<polygon>`·`<rect>`·`<arc>`·`<curve>`·`<connectline>`)는 정해진 속성만 받습니다 — 모르는 속성이나 같은 속성이 두 번 나오면 디코드가 실패합니다. 속성 값 안의 제어 문자(탭·줄바꿈 등)는 `&#9;` 같은 문자 참조로 써서 그대로 되읽습니다.

그림·도형·묶음과 표의 배치는 같은 속성(`data-treat-as-char`·`data-text-wrap` 등 13개)으로 쓰고 같은 규칙으로 되읽습니다. 이 13개는 모두 있거나 모두 없어야 하며, 일부만 있거나 값이 잘못되면 디코드가 실패합니다. 함께 쓰는 `data-vert-offset-mm`·`data-horz-offset-mm` 은 사람이 읽으라고 둔 값이라 되읽지 않고, 빠지거나 틀려도 오류가 아닙니다. 쌓임 순서는 0 이 아닐 때만 `data-z-order`(부호 있는 32비트 정수)로 쓰고, 배치 속성과 함께 있을 때만 받습니다. `<table>` 은 배치 밖의 모르는 속성을 전처럼 무시하며, 표의 바깥 여백 속성은 쓰지도 읽지도 않습니다.

표의 제목 속성은 `<td data-header="true|false">`와 `<tr data-is-header="true|false">`로 보존합니다. 값은 소문자 `true` 또는 `false`만 허용하며 잘못된 값·중복 속성은 오류입니다.

- `td`의 `data-header="true"`·`"false"`는 칸의 명시값(`Some`)입니다. 생략하면 `None`으로 행 값을 상속합니다. 명시적 `false`를 생략하면 의미가 바뀔 수 있습니다.
- `tr`의 `data-is-header`는 옛 문서·생성 코드의 상속 기준이자 파생된 제목행 편의값입니다. 생략은 `false`이고 출력도 `false`를 생략합니다. 모든 칸의 실효값이 참인 비어 있지 않은 선두 연속 행만 제목행입니다. 빈 물리 행은 rowspan으로 덮여 있어도 이 블록을 끝냅니다.
- 검증 시 칸 실효값에서 행 값을 정규화합니다. 행 값이 바뀌면 그 행의 `None` 칸은 **이전 실효값의 명시값으로** 고정합니다. 따라서 `encode_lossless` → `decode_lossless` 는 검증된 문서의 `None`/`Some`을 보존하며, 검증 전의 모순된 행 플래그를 그대로 보존하는 계약은 아닙니다.
- 두 속성을 모르는 이전 lossless 독자는 속성을 무시하므로 칸·행 제목 정보가 사라집니다. 일반 Markdown 독자는 HTML 사용자 정의 속성을 화면에 표시하지 않습니다. styled·lossy는 기존처럼 첫 물리 행을 GFM 머리 행으로 쓰며 칸별 제목값을 보존하지 않습니다.
- PDF는 공용 제목행 규칙과 표의 `repeat_header`가 참일 때만 선두 블록을 반복합니다. 혼합 행의 일부 제목칸·비선두 제목칸은 보존되지만 반복 대상으로 승격되지 않습니다. 제목행 경계를 가로지르는 rowspan은 PDF에서 거부합니다. 혼합 제목칸의 한컴 반복 배치와 같다는 보장은 없습니다.

컨테이너(표·묶음·그림·캡션·도형·각주)는 32 겹까지 중첩할 수 있습니다. 더 깊은 문서는 인코드가, 더 깊은 Markdown 은 디코드가 오류로 거부합니다.

필드 경계는 본문 run 사이의 `<field-start>`·`<field-end/>`로 보존합니다. 시작·끝 ID, 종류, 이름, 플래그의 원문 문자열, 파라미터의 종류·순서·이름·값·공백 속성은 정확히 되읽습니다. 주석 문단은 시작 요소의 `<field-annotation>` 안에 담으며, 그 안의 문단·표에는 위의 투영 범위가 적용됩니다. `None`과 빈 주석 목록, 파라미터 그룹 이름 없음과 빈 이름은 구별합니다. 원문에 끝이 없는 시작은 `data-unclosed="true"`로 명시합니다(생략 또는 `false`는 일반 범위이며, 다른 표기는 거부합니다). 끝 경계를 만들지 않으며, Core 검증은 이를 경고로 허용합니다. 표시 없이 짝이 깨지거나 미종결 표시와 끝 경계가 함께 있으면 오류입니다. 미종결 범위의 시작부터 해당 독립 흐름 끝까지는 편집할 수 없습니다. 기존 접힌 `Control::Field`·`Control::Memo`에는 별도의 lossless 문법이 없습니다. lossy·styled는 경계를 표시하지 않고 일반 본문을 씁니다. 일반 시작 경계의 종류 손실과 메모 annotation의 처리는 [쓰기 손실 표](#markdown-쓰기-손실-경고)를 참고하세요.

| 요소                 | 허용 속성                                                                                                                                                                                 | 부모·자식·빈 형식                                                                                 |
| -------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| `<field-start>`      | `data-char-shape`, `data-id`, `data-kind`, `data-name`, `data-editable`, `data-dirty`, `data-z-order`, `data-field-id`, `data-meta-tag` 필수; `data-parameter-name`, `data-unclosed` 선택 | 부모 `p`. `field-param` 0개 이상 다음 `field-annotation` 0–1개. 자식 없으면 `/>` 또는 명시적 닫기 |
| `<field-end/>`       | `data-char-shape`, `data-begin-id`, `data-field-id` 필수                                                                                                                                  | 부모 `p`. 빈 요소만 허용                                                                          |
| `<field-param/>`     | `data-kind`(`String`·`Integer`·`Boolean`), `data-name`, `data-value` 필수. `data-xml-space`는 `String`에만 필수, 나머지에는 금지                                                          | 부모 `field-start`. 빈 요소만 허용. 숫자·불리언 값도 원문 문자열로 운반                           |
| `<field-annotation>` | 없음                                                                                                                                                                                      | 부모 `field-start`. `p` 0개 이상. `/>`도 허용                                                     |

이 네 요소는 모르는 속성·중복 속성·잘못된 부모·자식·중복 주석을 거부합니다. 속성은 공통 `escape_attr` 규칙을 따릅니다. `field-start`는 깊이 한도에서 한 겹이며, 파라미터·주석 래퍼는 추가 깊이로 세지 않습니다. 복구 표시 없이 짝이 깨진 범위는 Core 검증에서 거부하므로 lossless 인코드 입력으로 사용할 수 없습니다. 표 캡션처럼 경계를 버리는 경로도 인코드가 거부합니다.

#### 버전·도구 사이의 호환

이 형식은 보존 범위를 확인하는 기계용 보기이고, 되읽는 것은 Rust `MdDecoder::decode_lossless` 뿐입니다. 일반 Markdown 미리보기나 HTML 렌더러에서는 구조가 다르게 보일 수 있습니다.

| 이 버전이 쓴 것                                                                               | 이전 버전(v0.16.10) 디코더                                                             | 일반 HTML 렌더러                                                                                                                |
| --------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| 캡션 없는 `<img … />`(배치·개체 번호·자르기 등 속성이 늘어남)                                 | 읽지만 새 속성은 무시해 그 값을 잃음                                                   | 그림으로 보임                                                                                                                   |
| 캡션 있는 `<img …><caption>…</caption></img>`                                                 | 오류                                                                                   | `<img>` 는 자식을 가질 수 없어 캡션이 그림 밖으로 나옴. 표 칸 안이면 `<caption>` 이 칸을 닫아 바깥 표의 캡션으로 옮겨질 수 있음 |
| `<group>`·`<rect>`·`<arc>`·`<curve>`·`<connectline>`, 그리고 `<line>`·`<ellipse>`·`<polygon>` | 오류(`<line>`·`<ellipse>`·`<polygon>` 은 이전 버전이 쓰기는 했으나 읽지 못하던 태그)   | 모르는 요소로 다룸                                                                                                              |
| `<textbox>` 의 새 속성(스타일·배치·세로 정렬·안쪽 여백)                                       | 읽지만 새 속성은 무시해 그 값을 잃음                                                   | —                                                                                                                               |
| `<table>` 의 배치 속성(`data-treat-as-char` 등)                                               | 무시해 기본 배치가 됨                                                                  | —                                                                                                                               |
| 그림·도형·묶음의 `data-z-order`(쌓임 순서가 0 이 아닐 때만 씀)                                | `<img>`·`<textbox>` 는 무시해 쌓임 순서를 잃음(다른 도형·묶음 태그는 위 줄대로 오류)   | —                                                                                                                               |
| `<td data-line-wrap>`                                                                         | 무시해 기본 줄 나눔이 됨                                                               | —                                                                                                                               |
| `<field-start>`·`<field-end/>`·`<field-param/>`·`<field-annotation>`                          | 오류(필드 문법 도입 전 디코더는 모르는 태그를 거부)                                    | 모르는 요소로 다루며 주석 글자가 본문에 보일 수 있음                                                                            |
| `<field-start data-unclosed="true">`                                                          | 필드 문법 도입 전에는 모르는 태그 오류; 미종결 속성 도입 전에는 허용 목록 밖 속성 오류 | 속성을 무시하고 본문 글자를 표시                                                                                                |
| 속성 값의 `&#9;` 같은 문자 참조                                                               | 원래 글자로 읽음                                                                       | 원래 글자로 읽음                                                                                                                |

직전 배포판(0.20.4)의 디코더는 이 표와 다르게, 쌓임 순서가 든 `<img>`·도형·`<group>` 을 허용 목록 밖 속성(`data-z-order`)으로 거부하고 `<table>` 의 배치 속성은 무시합니다.

반대 방향으로, 이전 버전이 쓴 lossless Markdown 은 이 버전이 읽을 수 있는 범위에서 그대로 읽습니다 — 이전 출력의 속성은 모두 새 디코더가 받는 속성 목록에 들어 있습니다. 다만 `<endnote>`·`<dutmal>`·`<compose>` 는 여전히 읽지 못하고, 컨테이너가 32 겹을 넘게 중첩된 파일은 새 깊이 한도로 이제 오류가 납니다.

묶음 개체는 lossy·styled 모두 자식을 본문과 같은 방식으로 그 자리에 그립니다(그림은 링크, 글상자는 그 글). lossy 는 글상자·도형·각주 글자 안의 그림과 묶음을 그리지 않습니다(그 글은 평문). styled 는 쓴 그림 링크마다 그 그림 파일을 `images` 에 함께 내며, 메모(`<!-- memo: … -->`) 안의 그림은 링크 글자만 씁니다. 병합 칸(HTML 표) 안의 글상자 글은 HTML 서식(`<strong>` 등)으로 씁니다. HTML 표 칸의 메모 내용은 `<!-- memo: … -->` 주석으로 남아 화면에 표시되지 않습니다. 메모가 붙은 글은 그대로 보입니다. 다시 읽으면 메모 내용은 빠지고 메모 하나마다 `CONTENT_LOST` 경고가 나옵니다. 메모 본문 안의 각주·미주는 `(주: …)`로 넣고, 메모 밖 주석 안의 주석은 참조·정의로 보존합니다. 다만 원래 빈 주석은 생략하고, 원래 빈 주석이 아니지만 그린 본문이 비면 `(주: …)` 인라인 표현으로 쓰며 `container_flattened`를 냅니다. 중첩 깊이는 보기마다 세는 법이 다릅니다. lossless 와 lossy 는 문서 구조의 깊이를 lossless 디코더와 같은 방식으로 셉니다 — 표·그림(캡션은 한 겹 더)·묶음·도형·각주·메모가 한 겹씩이고, 32 겹을 넘으면 오류를 냅니다. styled 는 그리면서 들어가는 깊이를 셉니다 — 표·캡션·도형 글·각주·메모만 한 겹씩이고 묶음과 그림 자체는 세지 않으므로, 같은 문서라도 lossless·lossy 가 거부하는 깊이를 styled 는 그릴 수 있습니다(예: 묶음 → 글상자 17번 반복은 구조 깊이 34 라 lossy 는 거부, styled 는 글상자 17 겹이라 그림). styled 는 32 겹을 넘는 자리에 오류 대신 `(중첩 깊이 초과로 생략)` 을 씁니다. lossy 는 표 안의 표가 8 단계를 넘으면 그 자리에 `(중첩 표 생략)` 을 씁니다. 생략한 자리는 경고로 알립니다 — Rust 는 `MdOutput::warnings`·`encode_lossy_with_report` 의 `MdWarning::ContainerTooDeep`, CLI·MCP·Python 은 경고 코드 `CONTAINER_TOO_DEEP`. styled 는 수식을 `$…$` LaTeX 로 쓰되 Markdown 글에서는 `<`·`>` 를 `\lt`·`\gt` 로 바꾸고, LaTeX 에 `$`·`](` 가 있거나 `\` 로 끝나면 수식 스크립트를 일반 글자로 쓴 뒤 `MdWarning::EquationAsText`(경고 코드 `EQUATION_AS_TEXT`)로 알립니다.

styled 에서는 글맵시와 경로·요약·날짜 코드 필드의 표시 글이 일반 글자로 보입니다. 도형·글상자 캡션은 도형 글 뒤에 공백으로 이어집니다. 다시 읽으면 글맵시의 외형, 필드 기능과 캡션의 소속은 복원되지 않으며, 이 종류·소속 손실을 `REPRESENTATION_LOST`로 보고합니다. 종류·이유는 [쓰기 손실 표](#markdown-쓰기-손실-경고)를 참고하세요.

styled 는 각주·미주 글의 줄 머리에 `1.`·`1)` 다음 공백이나 줄 끝이 오면 구두점 앞에 `\` 를 넣어 `1\.`·`1\)` 로 씁니다. 다시 읽으면 숫자와 구두점이 글자로 남습니다. 글뿐인 주석 문단의 출력이 제목·목록·코드·표 같은 블록으로 읽히거나 다시 읽을 수 없는 경우(서식 태그가 빈 줄을 넘는 꼴 등)에는 평문으로 다시 쓰고 `MARKUP_WRITTEN_AS_TEXT`로 알립니다. 다만 블록으로 읽히지 않는 글이 평문으로 써도 다시 읽을 수 없으면(예: 주석 글이 전개 예산을 넘을 때) 원래 출력을 유지하고 이 경고를 내지 않습니다. 실제 표·그림은 구조로 쓰며, 혼합 문단의 일반 글 구간도 구조를 만들어 내지 않도록 검사합니다.

styled 캡션의 `- x`·`1. x`·`1) x`는 목록으로 바뀌지 않고 기호와 숫자가 글자로 남습니다. 캡션 글에서 구분 행처럼 보이는 줄과 끝의 `&`도 글자로 읽히도록 escape 합니다.

#### styled 의 글자 서식과 문단 스타일

styled 는 글자의 굵게·기울임·취소선·밑줄·위 첨자·아래 첨자를 그 문단 스타일의 기본 글자 모양과 비교해, 스타일이 이미 주는 서식은 강조로 쓰지 않습니다. 굵은 개요 스타일의 제목은 `# **제목**` 이 아니라 `# 제목` 으로 씁니다. 비교는 글자 모양 번호가 아니라 이 여섯 속성의 값으로 합니다(글꼴·크기·색은 보지 않습니다). 스타일이 주지 않는 서식만 씁니다. 굵은 제목 안의 기울임은 `# *제목*` 입니다.

글 사이의 공백만 있는 밑줄도 `<u>     </u>`처럼 남습니다. 문단·각주·글상자의 맨 앞과 맨 뒤 공백, 표 바로 뒤의 공백에는 밑줄이 남지 않으며, 공백만 있는 굵게·기울임·취소선은 보존하지 않습니다. 병합 칸처럼 HTML 로 쓰는 표 칸 안에서는 맨 앞과 맨 뒤의 공백, 공백만 있는 글에도 밑줄이 남습니다. 줄바꿈만 있는 글에는 밑줄 태그를 붙이지 않습니다.

다음 경우에는 전처럼 글자의 서식을 그대로 씁니다.

- 문단에 스타일이 없거나, 스타일의 기본 글자 모양을 알 수 없을 때. Rust 에서 직접 만든 `StyleLookup` 은 `style_char_shape` 를 구현해야 이 비교가 적용됩니다(기본 구현은 `None`).
- 문단 안에 스타일 서식을 끈 글자가 있을 때(굵은 스타일 문단의 굵지 않은 글자). Markdown 에는 강조를 끄는 표기가 없으므로, 그 문단은 글자끼리의 대비를 지키도록 절대 서식으로 씁니다.

이 출력은 외형을 보존하는 계약이 아닙니다. 문단 스타일 자체는 Markdown 에 남지 않으므로, convert 하면 스타일이 주던 서식은 쓰는 템플릿의 것이 됩니다. 예를 들어 한컴의 굵지 않은 개요 스타일에 굵은 글자로 쓴 제목은 `# **제목**` 으로 나옵니다. 이것을 기본 템플릿(굵은 제목)으로 convert 한 뒤 다시 읽으면 `# 제목` 입니다. 같은 템플릿으로 만든 문서는 두 번째 읽기부터 결과가 같습니다. 스타일과 같은 서식을 원문에서 일부러 표시했는지(`# **제목**`)는 문서에 남지 않으므로 구별하지 않습니다.

코드 글꼴 문단을 코드 블록으로 쓰는 판정은 위 비교와 따로입니다. styled 는 모든 글 run 이 코드 글꼴일 때, 문단 스타일 이름이 정확히 `code` 이거나(대소문자 구분, 별칭 없음) 각 run 의 글꼴이 문단 스타일의 기본 글꼴과 다른 경우에만 코드 블록으로 씁니다. 스타일의 기본 글꼴을 조회할 수 없으면 전처럼 글꼴만으로 판정하며, 이 규칙은 본문·각주·미주에 같습니다. 그래서 코드 역할을 `code` 가 아닌 이름의 스타일에 맞춘 템플릿이나, 한컴에서 코드 글꼴을 기본 글꼴로 정한 사용자 스타일의 문단은 그 스타일의 기본 글꼴을 그대로 쓰면 코드 블록이 아닌 일반 글로 나옵니다.

styled 는 본문·GFM 표 칸·제목·표/그림 캡션·일반 각주·미주 정의의 강조가 `**`·`*` 같은 글자로 드러나지 않도록, 필요한 문단에 `<strong>`·`<em>` 등의 태그를 씁니다. 정상적으로 강조되는 Markdown 표기는 유지합니다. 메모 본문·칸 안 캡션은 이 대상에서 제외됩니다.

본문의 줄바꿈은 Markdown 줄바꿈으로, GFM 표 칸의 줄바꿈은 `<br>`로 남습니다. 본문의 빈 줄은 문단을 나누며 강조가 다음 문단의 다른 글에 번지지 않습니다.

다만 캡션·주석의 강조할 글 자체에 줄바꿈이 있으면 강조 표지가 글자로 보일 수 있습니다. 줄바꿈이 한 번뿐이어도 이런 일이 생길 수 있으며, 주석 정의의 빈 줄 뒤 글은 네 칸 들여써 정의 안에 남깁니다. 제목의 줄바꿈은 공백으로 바뀌어 한 줄로 보입니다. 여러 문단으로 된 캡션은 문단별로 강조 표기가 정해집니다.

#### 읽기 보기(styled·lossy)가 escape 하는 것과 쓰는 HTML

문서 글자는 그 글자가 놓이는 자리(Markdown 글, GFM 표 칸, HTML 칸, 코드)에 맞게 한 번만 escape 해서 씁니다. 두 보기 모두 다음은 같습니다.

- **줄 끝:** Core 문자열을 Markdown으로 쓸 때 CRLF 쌍, 단독 CR, 단독 LF 는 각각 LF 하나로 정규화합니다. HWPX 본문을 읽을 때는 날 문자·문자 참조·CDATA의 CR과 LF를 각각 LF 하나로 읽습니다. 실제 `to-md` 의 styled·lossy 출력에서 본문 문단의 `a\r\nb` 는 `a\n\nb` 가 되며, Markdown 글에서는 빈 줄로 문단을 나눕니다. styled 제목은 한 줄이라 줄 끝이 공백이 됩니다. GFM 칸과 HTML 칸에서는 각 줄 끝을 `<br>` 로 씁니다. Core·patch·fill 값으로 직접 준 CRLF는 한 글 조각 안에서 줄바꿈 하나로 쓰는 기존 계약을 유지합니다.
- **링크:** 주소가 `http://`·`https://`·`mailto:`(대소문자 무관)이거나 비어 있고, 공백·제어 문자가 없을 때만 링크로 씁니다. 상대 경로, `#앵커`, 그 밖의 스킴은 표시 글자만 쓰고 `REPRESENTATION_LOST`(`hyperlink` / `url_not_allowed`)를 보고합니다. 메모 본문 안의 링크는 이 경고의 대상이 아닙니다. 공통 위치·묶음 규칙은 [쓰기 손실 경고](#markdown-쓰기-손실-경고)를 참고하세요.
- **링크 주소·그림 경로:** 다시 읽었을 때 원래 값과 같도록 씁니다. `\`·`(`·`)`·`<`·`>`, 그리고 엔티티 앞의 `&` 는 앞에 `\` 를 붙입니다. 공백이 있으면 `<…>` 형식으로 씁니다. 줄 끝은 주소 안에 둘 수 없어서 `%0A`·`%0D` 로 씁니다. 링크 글자와 그림 대체 글자 안의 줄 끝은 공백으로 씁니다.
- **코드:** 코드 블록과 코드 스팬의 울타리는 내용에 있는 가장 긴 백틱 연속보다 깁니다. 그래서 내용이 울타리를 닫지 못합니다.

styled 는 글자에 Markdown escape 를 적용합니다. `*`·`_`·`` ` ``·`[`·`]`·`~`·`\`·`#` 앞에 `\` 를 붙이고, `<`·`>` 는 `&lt;`·`&gt;`, 엔티티 앞의 `&` 는 `\&` 로 씁니다. 서식 태그(`<u>` 등) 안의 글자도 같은 방식으로 escape 합니다. Markdown 렌더러는 인라인 HTML 태그 안의 Markdown 도 해석하기 때문입니다. HTML 칸의 글자는 HTML escape 합니다.

수식은 `$…$` LaTeX 로 씁니다. 이때 보장하는 범위는 실행 가능한 HTML 과 검사하지 않은 링크를 만들지 않는 것까지입니다. `<`·`>` 는 `\lt`·`\gt` 로 바꿉니다. LaTeX 에 `$`·`](` 가 있거나 `\` 로 끝나면 수식 스크립트를 글자로 쓰고 `EQUATION_AS_TEXT` 로 알립니다. `$` 안의 다른 Markdown(`*x*` 등)은 수식 렌더러가 먼저 읽는다고 보고 글자로 바꾸지 않습니다. 중첩이 너무 깊어 변환하지 못한 수식도 글자로 쓰고 수식 종류 손실을 `REPRESENTATION_LOST`로 보고합니다. 안전한 글자 표시 경고와 종류 손실의 관계는 [쓰기 손실 경고](#markdown-쓰기-손실-경고)를 참고하세요.

lossy 는 문서 글자를 거의 그대로 씁니다. CommonMark 가 글자가 아닌 마크업으로 읽는 자리에만 앞에 `\` 를 붙입니다. 판정은 문단 전체를 한 번에, 인코더가 만든 마크업(링크·그림·표)까지 문맥으로 넣어서 합니다. 그래서 여러 run 에 걸친 시퀀스(`[a]` 다음 run 의 `(…)`), 링크 양옆의 원문이 함께 만드는 태그(`<img title='` · 링크 · `' onerror=…>`), 원문과 마크업이 맞닿아 생기는 문법(원문 `!` 바로 뒤의 링크, 원문 끝의 `\` 바로 뒤의 링크)도 잡습니다.

| escape 하는 것                                                                                                                                                               | 예                                                  |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------- |
| raw HTML 을 여는 `<` — 완전한 여는 태그(이름, 속성, `>`·`/>`), 닫는 태그, 주석, `<?`, 선언, CDATA, HTML 블록을 여는 태그 이름(`div`·`table`·`script` 등 뒤에 공백·`>`·줄 끝) | `<b>`, `</b>`, `<The Pulse>`, `<!-- -->`, `<div 가` |
| 자동 링크를 여는 `<`                                                                                                                                                         | `<https://…>`, `<a@b>`                              |
| 엔티티·문자 참조를 여는 `&`                                                                                                                                                  | `&amp;`, `&#60;`                                    |
| 인라인 링크·그림 이름을 닫는 `]`(뒤에 `(`)                                                                                                                                   | `[현재단계](기관)`                                  |
| 링크 참조 정의를 여는 `[` — 줄 머리, 인용문 `>`·목록 표지 뒤 포함, 라벨이 여러 줄이어도                                                                                      | `[a]: …`, `> [a]: …`, `- [a]: …`                    |
| 마크업 앞의 백틱(코드 스팬이 링크를 삼키지 않게), 줄 머리의 코드 울타리(`` ``` ``·`~~~` 세 개 이상)                                                                          | —                                                   |
| 링크 글자·그림 대체 글자의 `\`·`[`·`]`·`` ` ``                                                                                                                               | —                                                   |

위에 해당하지 않는 글자는 그대로 둡니다. 예를 들어 `<붙임>`, `<표 1>`, `<AI가 바꾼 것>`, `a < b`, `[참고]`, `AT&T`, `*강조*`, `# 제목`, `1. 항목` 은 그대로 씁니다. 그래서 `*`·`_`·`#`·`-`·숫자 목록은 Markdown 서식으로 보일 수 있습니다. lossy 는 읽기 위한 보기라서 이 차이는 받아들였습니다. escape 하는 글자 바로 앞에 원래 있던 역슬래시는 두 배로 써서 글자로 남깁니다.

마지막으로 두 보기 모두 완성된 Markdown 을 다시 파싱해 검사합니다. 인코더가 쓰지 않는 마크업 — 아래 목록 밖의 HTML, 인코더가 만들지 않은 링크·그림, 링크 참조 정의 — 이 나오면, 그 최상위 문단을 모든 구두점을 escape 한 평문으로 다시 쓰고 `MdWarning::MarkupWrittenAsText`(경고 코드 `MARKUP_WRITTEN_AS_TEXT`)로 알립니다. 문단 하나로는 문제가 없는데 문단끼리 작용해 생긴 경우(다른 문단의 참조 정의 등)에는 모든 문단을 평문으로 씁니다. 글뿐인 주석 문단이 블록으로 읽히거나 서식 태그가 빈 줄을 넘는 등 다시 읽을 수 없는 경우에도 평문으로 쓰고 이 경고를 냅니다. 다만 블록으로 읽히지 않는 글이 평문으로 써도 다시 읽을 수 없으면(예: 주석 글이 전개 예산을 넘을 때) 원래 출력을 유지하고 이 경고를 내지 않습니다. 측정한 한컴 HWPX·HWP5 문서에서는 나오지 않았습니다.

두 보기가 직접 쓰는 HTML 은 아래 것뿐입니다. 이 밖의 HTML 은 문서 글자에서 생기지 않습니다(`src/encoder/markup_safety_tests.rs` 가 공격 문자열을 모든 자리에 넣고 출력을 파싱해 확인합니다).

| HTML                                                            | 쓰는 곳                                                                                                                                                         |
| --------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `<br>`                                                          | 표 칸 안 줄바꿈(GFM 칸·HTML 칸), HTML 칸 캡션                                                                                                                   |
| `<table>`·`<tbody>`·`<tr>`·`<td colspan rowspan>`               | styled 병합 칸·표 안 표                                                                                                                                         |
| `<strong>`·`<em>`·`<del>`·`<u>`·`<sup>`·`<sub>`                 | styled 서식                                                                                                                                                     |
| `<a href>`·`<img src alt>`                                      | styled HTML 칸 링크·그림(속성은 HTML escape, 줄 끝은 문자 참조)                                                                                                 |
| `<!-- hwpforge:section -->`·`<!-- chart -->`·`<!-- memo: … -->` | 구역 경계·차트 자리·메모(HTML 칸 포함, 내용은 화면에 숨김; 되읽으면 메모 하나마다 `CONTENT_LOST` 경고와 함께 내용 생략; 메모 내용의 줄바꿈은 공백, `-` 는 `\-`) |

styled 의 결과 `MdOutput` 에는 `markdown`·`images`·`warnings` 세 필드가 있습니다. `#[non_exhaustive]` 구조체라서 크레이트 밖에서는 구조체 리터럴로 만들 수 없고, `MdEncoder::encode_styled` 로만 만듭니다. `warnings`에서 [종류·소속·생략 손실](#markdown-쓰기-손실-경고)을 확인하세요. 필드를 읽거나 `let MdOutput { markdown, images, .. } = out;` 처럼 `..` 를 넣어 분해합니다.

`encode_lossy`는 문자열만 반환합니다. 손실도 확인하려면 `encode_lossy_with_report`를, 원본 스타일의 목록 의미도 읽으려면 `encode_lossy_with_styles`를 사용하세요.

**RAG 시스템에서는 `encode_lossy`를 권장합니다.** 표준 GFM으로 출력되어 청크 분할기(text splitter)와 호환성이 높고, 불필요한 마크업이 없어 토큰을 절약합니다.

### 완전한 HWPX → Markdown 예제 (에러 처리 포함)

아래 문자열 반환 예제에서 경고까지 받으려면 `encode_lossy_with_report`가 반환하는 `(markdown, warnings)`를 사용하세요. [쓰기 손실 경고](#markdown-쓰기-손실-경고)에서 각 결과를 확인할 수 있습니다.

```rust,no_run
use hwpforge::hwpx::HwpxDecoder;
use hwpforge::md::MdEncoder;
use std::path::Path;

fn hwpx_to_markdown(input_path: &str) -> Result<String, Box<dyn std::error::Error>> {
    // 1. 파일 존재 여부 확인
    let path = Path::new(input_path);
    if !path.exists() {
        return Err(format!("파일을 찾을 수 없습니다: {}", input_path).into());
    }

    // 2. HWPX 디코딩
    let result = HwpxDecoder::decode_file(input_path)
        .map_err(|e| format!("HWPX 디코딩 실패: {e}"))?;

    // 3. 메타데이터 확인 (선택)
    let meta = result.document.metadata();
    if let Some(title) = &meta.title {
        eprintln!("문서 제목: {}", title);
    }

    // 4. Draft → Validated 상태 전이
    let validated = result.document.validate()
        .map_err(|e| format!("문서 검증 실패: {e}"))?;

    // 5. Markdown 변환 (RAG용 lossy 모드)
    let markdown = MdEncoder::encode_lossy(&validated)
        .map_err(|e| format!("Markdown 인코딩 실패: {e}"))?;

    Ok(markdown)
}

fn main() {
    match hwpx_to_markdown("document.hwpx") {
        Ok(md) => {
            std::fs::write("output.md", &md).expect("파일 저장 실패");
            println!("변환 완료: {} bytes", md.len());
        }
        Err(e) => eprintln!("오류: {e}"),
    }
}
```

### 대량 파일 변환

여러 HWPX 파일을 Markdown으로 일괄 변환합니다. 손실을 기록하려면 아래의 문자열 반환 호출을 `encode_lossy_with_report`로 바꾸어 파일별 경고도 확인하세요:

```rust,no_run
use hwpforge::hwpx::HwpxDecoder;
use hwpforge::md::MdEncoder;
use std::path::Path;

fn batch_convert(input_dir: &str, output_dir: &str) -> Result<usize, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(output_dir)?;
    let mut count = 0;

    for entry in std::fs::read_dir(input_dir)? {
        let entry = entry?;
        let path = entry.path();

        if path.extension().is_some_and(|ext| ext == "hwpx") {
            let result = HwpxDecoder::decode_file(&path)?;
            let validated = result.document.validate()?;
            let markdown = MdEncoder::encode_lossy(&validated)?;

            let out_name = path.file_stem().unwrap().to_string_lossy();
            let out_path = Path::new(output_dir).join(format!("{}.md", out_name));
            std::fs::write(&out_path, &markdown)?;

            eprintln!("변환: {} → {}", path.display(), out_path.display());
            count += 1;
        }
    }

    Ok(count)
}
```

### CLI로 변환

`to-md`는 [CLI 경고 채널](../reference/cli.md#to-md)로 쓰기 손실과 빈 일반 주석 생략을 보고합니다.

```bash
# Markdown → HWPX
hwpforge convert report.md -o report.hwpx

# HWPX → Markdown
hwpforge to-md report.hwpx -o report.md

# 변환 모드 선택 (기본값: styled)
hwpforge to-md report.hwpx -o report.md --mode lossy
hwpforge to-md report.hwpx -o report.md --mode lossless

# HWPX 구조 확인 후 JSON으로 추출 (Markdown 변환 대안)
hwpforge inspect document.hwpx --json
hwpforge to-json document.hwpx -o document.json
```

> **참고**: CLI의 `convert` 명령은 Markdown → HWPX 방향만 지원합니다. HWPX → Markdown 변환은 `hwpforge to-md` 명령(모드 `styled`/`lossy`/`lossless`) 또는 Rust API(`MdEncoder`)를 사용하세요. `lossless` 출력은 `convert` 입력으로 쓸 수 없으므로, 왕복 편집에는 `to-json`/`from-json` 을 사용하세요.
