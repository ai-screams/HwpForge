# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.21.0](https://github.com/ai-screams/HwpForge/compare/v0.20.4...v0.21.0) - 2027-01-02

### Added

- *(docx)* import Word documents as HWPX ([#421](https://github.com/ai-screams/HwpForge/pull/421))

- *(stamp)* stamp Hancom-saved documents by editing their source ([#419](https://github.com/ai-screams/HwpForge/pull/419))

- *(edit)* insert paragraphs next to content a round trip cannot keep ([#415](https://github.com/ai-screams/HwpForge/pull/415))

- *(md)* **BREAKING** carry full note content through the Markdown bridge ([#405](https://github.com/ai-screams/HwpForge/pull/405))

- *(hwpx)* **BREAKING** report why a source-preserving delete was refused ([#411](https://github.com/ai-screams/HwpForge/pull/411))

- *(core)* carry each object's stacking order through HWP5, HWPX and lossless Markdown ([#404](https://github.com/ai-screams/HwpForge/pull/404))

- *(hwpx)* warn when a picture reference resolves to no image on read ([#402](https://github.com/ai-screams/HwpForge/pull/402))

- *(core)* **BREAKING** carry each section's outline numbering selection ([#400](https://github.com/ai-screams/HwpForge/pull/400))


### Fixed

- *(hwpx)* stop inventing a font classification ([#420](https://github.com/ai-screams/HwpForge/pull/420))

- *(hwpx)* preserve legacy headers and reject lossy unversioned patches ([#392](https://github.com/ai-screams/HwpForge/pull/392))

- *(hwpx)* refuse a patch or fill whose header rewrite would drop unread content ([#389](https://github.com/ai-screams/HwpForge/pull/389))


### Documentation

- Documented explicit Word import across CLI, MCP and Python, its feature flags, warning reports and current preservation limits.

### Changed

- Word 가져오기가 글자별 선택 글꼴을 HWPX 언어별 칸에 반영하고 안전한 경계에서 텍스트를 나눈다. 줄 높이·문단 끝 표시·번호 표식도 실제 배치 글꼴을 사용하므로 Cambria 등으로 옮겨진 기호가 있는 줄의 줄 간격 값이 바뀔 수 있다. 교정하지 못한 위치의 `CONTENT_LOST`(`font_split_unsafe`·`font_slot_unverified`)를 변환 경고에 전달한다.

- DOCX 본문·표 칸의 단순 외부 텍스트 링크를 HWPX로 보존하고 대상 손실 경고를 줄인다. 링크가 있는 영문 문단도 기존 Word 가져오기 줄 간격 보정을 유지한다.

### Added

- 최소 줄 간격 근사의 `CONTENT_LOST`에 문단 위치와 `atleast_minimum/replace_with_percentage` 편집 손실 context를 전달한다.

- Python `hwpforge.convert_docx(data: bytes)` returns a `DocumentResult[ImportReport]` with the generated HWPX document and ordered conversion warnings.

- MCP `hwpforge_convert_docx` imports DOCX files to HWPX and reports conversion losses with their source context and occurrence counts.

- DOCX 구역의 default 머리말·꼬리말 텍스트와 서식을 가져오고, 참조 생략의 상속과 명시 빈 part·미해결 참조의 빈 해제를 보존한다. 활성 첫 쪽·짝홀 구분, 부속 표·그림·목록 표지는 제외 경고로 알리며 부속 목록은 본문 번호 진행을 바꾸지 않는다. 부속 나누기는 `header_footer_break/split`으로, 별도 쪽 구분은 `header_footer_first_page`·`header_footer_even_odd`로, 표와 목록 표지 제외는 `header_footer_table`·`header_footer_numbering`으로 진단한다.
- 선택한 머리말·꼬리말의 잠기지 않은 단순 PAGE 필드를 현재 쪽 번호로 변환한다. 선택적인 MERGEFORMAT 하나를 허용하며, 중첩·복잡하거나 혼합 모양인 결과와 지원 밖 구역 쪽 번호 설정은 저장 결과와 기존 필드 경고를 유지한다. 변환된 PAGE에는 필드 손실 경고를 내지 않는다.

- DOCX 본문과 표 칸의 내부 PNG·JPEG 인라인 그림을 원본 바이트와 명시 크기로 보존한다. 그림의 서명·선언 형식·참조·크기 손실과 효과 근사를 사용 위치에서 진단하며, 본문이 참조하지 않는 그림 관계에는 제외 경고를 내지 않는다. 편집 잠금·확장 ID·비표시 속성 아래 확장과 그림 경로의 알려진 useLocalDpi 확장은 표시 손실로 진단하지 않으며, 그림 경로의 그 밖의 확장은 원본 그림을 보존하고 효과 근사로 알린다. 표시 크기 요소가 없으면 해당 그림만 크기 손실로 제외한다.

- DOCX import exposes ParagraphEndMarkReplaced through OpsWarning::Encode with hwpx/encode context, the first affected paragraph and the affected paragraph count. CLI JSON and shared Python metadata preserve the diagnostic. Core retains the source paragraph-end formatting even when HWPX output replaces it. Numbered, bulleted and outline paragraphs retain their source end marks in output. Equal-size end marks do not block eligible Latin percentage-spacing correction when they use the body's Latin font family. Smaller end marks are also retained and do not block it when their fonts and conservative layout attributes match the final nonempty text run.

- TableBorderSpaceApproximated is exposed through OpsWarning::Encode with hwpx/encode context, loss/action derived from the warning kind and reason, first table location and table count. CLI JSON and shared Python metadata preserve this context without reaggregation.

- DOCX 변환에서 공유 번호 카운터와 복합·법률식 표식을 보존하고, 번호 정의 분리와 남은 번호 근사 진단을 변환 결과에 전달한다.

- 변환 결과에 목록 출력 정의 분리 경고 `LIST_NUMBERING_SPLIT`을 전달합니다. 이 경고만으로 의미 손실 거부가 발생하지 않습니다.

- 문서 JSON과 스키마에 선택 필드 `layout_profile`(`hancom`·`word_compatible`)을 추가한다. 기본값 `hancom`은 생략되어 기존 JSON은 그대로이고, DOCX 가져오기 결과는 `word_compatible`이다. `--base`를 준 편집에서 JSON의 프로필이 base와 다르면 거부한다.

- 걸침 0인 Word 목록은 지원 decimal·Symbol 표지에 기본 탭 설정을 적용한다. 가져오기는 최종 Word left와 signed first를 유지하고 문단별 intent로 목록 후속 줄 위치를 보존한다. 양수 intent는 미측정 경고를 전달한다. 새 HWPX 생성은 정확히 보존할 수 있는 head 차이를 정의 분리로 표현한다. 원본 보존 편집과 미지원 입력의 공유 정의 충돌은 첫 사용처의 head와 상대 margin 이동을 선택하고, head나 상대 margin 이동이 실제로 다를 때만 `list_marker_conflict` 의미 손실을 전달한다.

- DOCX 가져오기가 문단별 자동 간격(`autoSpaceDE`·`autoSpaceDN`)의 유효값을 꺼짐까지 그대로 옮긴다. 기본 스타일이 자동 간격을 끈 문서에서 한글과 숫자·영문 사이가 벌어지던 출력이 Word와 같아진다.

- Word 목록의 정렬·suffix·수준 번호 탭·번호 전용 문자 모양 및 Wingdings 원형·사각형을 가져온다. 공백 폭·줄 높이·불확실한 칸 넘침·미지원 공유 head 충돌은 진단으로 전달하며, 의미 손실이 있는 원본 보존 편집은 실패한다.

### Fixed

- DOCX 표 칸의 인라인 그림 높이를 줄별 최소 높이와 세로 병합 높이에 반영한다. 쪽 나누기 앞뒤 조각을 포함한 원본 문단에서 exact 줄 간격 또는 exact 행 높이가 그림보다 작을 때만 `image_line_height` 근사 경고를 내고 고정 간격은 유지한다.

- DOCX 변환에서 표 주변과 표 칸 안의 번호 값을 보존하고, 고정 시작 구간으로 나눈 경우 번호 정의 분리 진단을 전달한다. 같은 구간 내부의 자동 번호는 유지되지만 구간을 넘는 편집은 뒤 시작값에 자동 반영되지 않는다.

## [0.20.4](https://github.com/ai-screams/HwpForge/compare/v0.20.3...v0.20.4) - 2026-12-03

### Added

- 이중 물결 밑줄을 보존한다. HWPX `DOUBLEWAVE`와 `.hwp`의 활성 밑줄(위치 아래·위) 선 값 12를 `DoubleWave`로 읽고, HWPX에는 `DOUBLEWAVE`로 쓴다. 0.20.3은 실선으로 바꿨다. `to-json`·`from-json`의 `underline_shape`에는 `"DoubleWave"`가 쓰인다 ([#373](https://github.com/ai-screams/HwpForge/pull/373))

### Changed

- CLI `hwpforge schema`가 내는 JSON schema에서 줄 번호 `restart_type`의 `description`이 한컴 값의 뜻(1 쪽마다, 2 구역마다, 3 앞 번호에 이어서)으로 바뀌었다. schema의 구조와 타입은 그대로다 ([#373](https://github.com/ai-screams/HwpForge/pull/373))

### Fixed

- `.hwp`에서 짝수 쪽만·홀수 쪽만 쓰는 바탕쪽(구역 정의의 범위 값 2·4)을 그 범위의 바탕쪽으로 옮긴다. 0.20.3은 미확인 범위로 보고 바탕쪽을 버리며 `DROPPED_CONTROL` 경고를 냈다. 범위 값 3·5·7은 한컴 저장본에서 확인하지 못해 전처럼 버리고 경고한다 ([#373](https://github.com/ai-screams/HwpForge/pull/373))
- `.hwp` 개체 정렬의 세로 가운데·아래와 가로 안쪽·바깥쪽에서 `PROJECTION_FALLBACK` 경고(`object_placement.align_unverified`)를 더 내지 않는다. 읽는 값은 0.20.3과 같다. 세로 안쪽·바깥쪽은 계속 경고한다 ([#373](https://github.com/ai-screams/HwpForge/pull/373))
- `.hwp`를 HWPX로 바꿀 때 글자 밑줄·취소선의 파선과 점선이 서로 바뀌어 그려지던 문제를 고쳤다. 한컴은 HWPX `DOT`을 파선, `DASH`를 점선으로 그리는데, 0.20.3은 파선(`Dash`)을 `DASH`로 썼다. 이제 공유 값 `Dash`·`Dot`이 이름대로 그려지는 철자로 쓰인다 ([#373](https://github.com/ai-screams/HwpForge/pull/373))
- 세 겹 밑줄·취소선을 한컴 철자 `SLIM_THICK_SLIM`으로 읽고 쓴다. 0.20.3은 이 철자의 밑줄을 실선, 취소선을 없음으로 읽었고, `.hwp` 변환과 HWPX 다시 쓰기에서 `THICK_SLIM_THICK`을 썼다. 세 겹 취소선이 있는 HWPX의 styled `to-md`에도 이제 취소선이 나온다 ([#373](https://github.com/ai-screams/HwpForge/pull/373))
- HWPX 줄 번호 `restartType`이 `u8`로 읽히는 숫자(한컴의 3 = 앞 번호에 이어서 등)면 다시 쓴 뒤에도 그 값이 남는다. 0.20.3은 1·2가 아닌 숫자를 0으로 바꿨다. 비어 있지 않은 값이 이름도 `u8` 숫자도 아니면 전처럼 0으로 읽되 `UNKNOWN_ENUM_VALUE` 경고를 내고, 속성이 없거나 비어 있으면 경고 없이 0이다. 이 경고는 디코더 경고라 `from-json --base` 결과의 경고에는 전달되지 않는다 ([#373](https://github.com/ai-screams/HwpForge/pull/373))
- Python `hwpforge`의 `.hwp`·HWPX 읽기와 HWPX 쓰기도 같은 변환을 거치므로 위 변경이 같이 적용된다 ([#373](https://github.com/ai-screams/HwpForge/pull/373))

### 업그레이드 주의

- JSON(`to-json`·`from-json`)의 `underline_shape`·`strikeout_shape`에서 한컴 HWPX를 읽은 `Dash`·`Dot`이 0.20.3과 반대로 나온다. 밑줄 `type="NONE"`인 글자 모양에 저장된 모양도 같다. 예전 대응에 맞춰 값을 반대로 넣던 경우 그 보정을 빼야 한다.
- 0.20.3 이하의 출력에서 이미 빠진 정보는 새 버전으로 다시 읽어도 돌아오지 않는다. `.hwp` 변환에서 버려진 짝수 쪽만·홀수 쪽만 바탕쪽, 실선으로 바뀐 이중 물결 밑줄, `SLIM_THICK_SLIM`을 읽어 실선·없음으로 저장한 세 겹 선, 0으로 바뀐 `restartType`이 그렇다. 0.20.3 이하가 만든 JSON의 `Dash`·`Dot`과 `.hwp`에서 변환한 HWPX의 파선·점선도 어느 대응으로 쓰였는지 자동으로 가릴 수 없다(이전 출력의 `shape="DASH"`는 이제 `Dot`으로 읽힌다). 원래 모양이 필요하면 원본에서 다시 변환한다.
- `"DoubleWave"`가 든 JSON·YAML은 0.20.3 이하가 읽지 못하고, 0.20.3 이하의 HWPX 디코더는 `DOUBLEWAVE`를 실선으로 읽는다.
- 원본을 보존하는 편집(`--base`의 무변경 경로, 원문 조각을 복사하는 경로)은 원본 바이트를 그대로 두고, 다시 인코딩하는 부분에만 새 대응을 쓴다.
- 같은 입력이라도 HWPX 출력, `to-json` 결과, `.hwp` 변환 경고가 달라질 수 있으므로 이 출력을 고정한 시험은 갱신해야 한다.


## [0.20.3](https://github.com/ai-screams/HwpForge/compare/v0.20.2...v0.20.3) - 2026-12-01

### Changed

- `.hwp`를 읽을 때 구역 정의의 시작 번호 비트 20–21이 0이 아니면 내는 `PROJECTION_FALLBACK` 경고의 사유 문구가 `secd property bits 20-21 = … are unverified; continuing page numbering instead of restarting (…)`로 바뀌었다. Python `hwpforge.convert_hwp5`가 돌려주는 경고 메시지(`section.begin_num: …`)와 CLI `convert-hwp5 --json`의 `warning_details`에 이 문구가 들어간다. 경고가 나는 조건과 쪽 번호를 이어 매기는 동작은 그대로다 ([#370](https://github.com/ai-screams/HwpForge/pull/370))
- CLI `hwpforge schema`가 내는 JSON schema의 `description` 일부가 Core 타입의 rustdoc을 따라 바뀌었다. schema의 구조와 타입은 그대로다 ([#370](https://github.com/ai-screams/HwpForge/pull/370))

### Fixed

- Markdown을 HWPX로 바꾼 문서(`ops::convert_md`)에서 한컴 기본 스타일(바탕글·본문·개요·각주·미주 등)이 템플릿 본문 글꼴을 쓴다. 0.20.2 출력에서는 이 스타일들이 두 번째 글꼴 칸(기본 템플릿에서는 코드용 D2Coding)을 가리켜, 한컴에서 Enter로 새로 쓴 문단과 새로 넣은 각주가 D2Coding으로 보였다 ([#367](https://github.com/ai-screams/HwpForge/pull/367))
- 이 문서를 한컴에서 고칠 때 제목 끝에 Enter를 치면 본문 스타일이 이어지고(제목이 코드·목록 같은 이어지는 역할이나 Markdown 예약 스타일과 같은 스타일을 쓰면 그 스타일), 본문·목록·코드 문단 끝에 Enter를 치면 같은 스타일이 이어진다. 0.20.2는 템플릿 스타일이 모두 바탕글로 이어졌고, 한컴에서 새로 쓴 문단을 다시 Markdown으로 바꾸면 코드 블록이 됐다 ([#367](https://github.com/ai-screams/HwpForge/pull/367))
- Python `hwpforge.convert_md`도 같은 변환을 거치므로 같은 수정이 적용된다 ([#367](https://github.com/ai-screams/HwpForge/pull/367))
- 한컴이 저장한 HWP 문서(`.hwp`)를 HWPX로 바꿀 때, 취소선을 쓰지 않은 글자에 한컴이 기록해 두는 취소선 모양 15를 실선 취소선으로 읽던 문제를 고쳤다. 이 값은 한컴이 같은 문서를 HWPX로 저장할 때 쓰는 `3D`와 같으므로, 이제 취소선 없음으로 읽고 취소선 색도 남기지 않는다. 0.20.2에서는 변환한 문서를 한컴에서 열면 원본에 없던 취소선이 본문에 그어졌고, styled `to-md`·`to-json` 결과에도 취소선이 실렸다. 실선·이중선처럼 실제로 그은 취소선은 그대로다. `.hwp`를 읽는 CLI 명령(`convert-hwp5`, `to-md`, `to-json` 등)과 Python(`hwpforge.convert_hwp5`, `.hwp` 입력)에 적용된다 ([#369](https://github.com/ai-screams/HwpForge/pull/369))

### 업그레이드 주의

- 같은 Markdown과 템플릿이라도 HWPX 출력의 `header.xml`이 달라진다. 바뀌는 곳은 기본 글자 모양 0·3의 글꼴 칸과 스타일의 `nextStyleIDRef`다. 출력 바이트를 고정한 시험은 갱신해야 한다.
- 취소선 모양 15를 쓰는 `.hwp`를 변환하거나 읽은 결과가 달라진다. HWPX `header.xml`의 취소선 모양(원래 색이 검정이 아니면 색도), `to-json`의 글자 모양, styled `to-md`의 `~~`·`<del>`가 바뀌므로 이 출력을 고정한 시험은 갱신해야 한다.
- 위 `PROJECTION_FALLBACK` 경고 문구를 문자열로 비교하던 코드는 갱신해야 한다.

## [0.20.2](https://github.com/ai-screams/HwpForge/compare/v0.20.1...v0.20.2) - 2026-11-23

### Added

- `ops::delete_para`의 원문 보존 삭제가 옛 한컴의 직접 문단 치수·탭 정의 꼴 header를 가진 HWPX를 받는다. header는 입력 바이트 그대로 남는다. 허용하는 꼴과 거부 규칙은 `hwpforge-smithy-hwpx`를 따르며, 공개 시그니처는 바뀌지 않는다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#359](https://github.com/ai-screams/HwpForge/pull/359))

### 업그레이드 주의

- 0.20.1이 admission 오류로 거부하던 일부 `delete_para` 요청이 성공하고, `PARAGRAPH_MEASURE_NORMALIZED` 같은 입력 경고를 함께 돌려줄 수 있다.

## [0.20.1](https://github.com/ai-screams/HwpForge/compare/v0.20.0...v0.20.1) - 2026-11-16

한컴오피스가 저장한 HWPX에서 `delete_para`와 `set_cell`이 열리는 릴리스다. 조건과 거부 규칙은 `hwpforge-smithy-hwpx`를 따른다.

### Added

- `ops::delete_para`가 한컴이 저장한 HWPX의 평문·빈 문단을 지운다. 일반 경로의 admission에서 떨어진 요청을 원문 보존 삭제로 한 번 더 처리하고, 검증하지 못하면 처음의 admission 오류를 그대로 돌려준다. 성공한 삭제는 입력 디코드 경고(`CONTENT_LOST` 포함)를 돌려주고, 기존 미리보기가 있었으면 `PREVIEW_REMOVED`도 낸다. 새 공개 API, 오류, 경고는 없다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#343](https://github.com/ai-screams/HwpForge/pull/343), [#345](https://github.com/ai-screams/HwpForge/pull/345))
- `ops::set_cell`이 한컴이 저장한 HWPX의 본문 직속 표의 한 문단·한 Text run 칸을 원문 보존으로 고친다. 입력 디코드는 한 번만 보고하고, 경고는 글자 정리, 편집 진단, 값이 바뀌었고 기존 미리보기가 있을 때의 `PREVIEW_REMOVED` 하나 순서다. 정리 뒤 값이 같으면 원본을 그대로 돌려준다. 칸 하나라도 범위 밖이거나 원문 위치·치환을 검증하지 못하면 요청 전체가 기존 admission과 재인코드 경로를 탄다. 공개 시그니처와 요청·결과 JSON은 바뀌지 않는다 ([#337](https://github.com/ai-screams/HwpForge/issues/337), [#354](https://github.com/ai-screams/HwpForge/pull/354))

### 업그레이드 주의

- 한컴 저장 문서에서 `set_cell`의 주소 오류(없는 라벨, 표 번호 등)는 admission보다 먼저 돌려주므로, 전에 `INPUT_NOT_ROUNDTRIP_SAFE`로 나오던 요청이 `CELL_NOT_FOUND` 등으로 바뀐다.
- 미리보기가 있는 문서에서 `delete_para`가 성공하거나 `set_cell`이 값을 실제로 바꾸면 출력에서 미리보기가 빠지고 `PREVIEW_REMOVED` 경고가 나온다.

## [0.20.0](https://github.com/ai-screams/HwpForge/compare/v0.19.1...v0.20.0) - 2026-11-07

HWPX 편집이 서명·암호화 문서를 거부하고, 내용을 바꾼 편집이 낡은 한컴 미리보기를 지우도록 바뀐 릴리스다. 자세한 내용과 업그레이드 주의는 `hwpforge-smithy-hwpx`를 따른다.

### Added

- 문서 전체를 다시 인코드하지 않는 `patch`·`fill`이 미리보기가 있는 문서의 내용을 바꾸면 미리보기를 지우고 `PREVIEW_REMOVED` 경고를 낸다. ops delete는 decode, encode, 구조 편집 경고를 이 순서로 합친다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#333](https://github.com/ai-screams/HwpForge/pull/333))

### Fixed

- 서명·암호화 표지가 있는 패키지는 편집 진입점과 `restyle`, `from-json --base`가 거부한다(빈 구조 편집 요청은 원본 반환) ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#330](https://github.com/ai-screams/HwpForge/pull/330))
- 구조 편집이 끊기는 참조와 문단 id 참조를 거부한다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#331](https://github.com/ai-screams/HwpForge/pull/331))
- 편집이 선언한 패키지 항목만 바꿨는지 검사한다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#318](https://github.com/ai-screams/HwpForge/pull/318))

## [0.19.1](https://github.com/ai-screams/HwpForge/compare/v0.19.0...v0.19.1) - 2026-11-03

HWPX 본문의 CR·LF를 캐시 없는 문서의 한컴 표시와 같게 읽도록 고친 패치 릴리스다. 공개 Rust API는 바뀌지 않는다. 출력이 바뀌는 경우는 아래 "업그레이드 주의"에 모았다.

### Fixed

- HWPX 본문 글자(`<hp:t>`) 안의 CR과 LF를 표기와 관계없이 각각 줄바꿈 하나로 읽는다. 날 바이트, 문자 참조(`&#13;`·`&#10;`), CDATA가 모두 같다. 줄 조판 캐시가 없는 문서에서 한컴(macOS 12.30)은 이런 CR과 LF를 각각 줄바꿈으로 보여 주고, 저장한 캐시에서도 각각 한 글자로 센다. 전에는 날 바이트 CRLF(`\r\n`)만 줄바꿈 하나로 접혀 한컴보다 줄이 하나 적었고, 연속 CR(`\r\r\n`)도 한 글자 적게 읽었다. 그 뒤의 캐시 좌표는 범위 안에서는 경고 없이 다른 글자를 가리켰고, 범위를 벗어나면 `LAYOUT_CACHE_DROPPED` 경고와 함께 버려졌다. 문단에 캐시가 있으면 한컴은 저장된 줄 나눔을 따르므로 표시가 다를 수 있다. 관찰한 한컴 저장본에서는 본문 CR이 지워져, 영향을 받는 것은 다른 도구가 만든 HWPX다. Core·`patch`·`fill` 값으로 준 CRLF를 한 조각 안에서 줄바꿈 하나로 쓰는 쓰기 규칙은 그대로다 ([#207](https://github.com/ai-screams/HwpForge/issues/207), [#316](https://github.com/ai-screams/HwpForge/pull/316))

### 업그레이드 주의

- 본문 날 CRLF는 디코드한 글과 `to-json` 결과에서 LF 둘이 된다. Markdown 출력(`to-md`, Python 포함)은 자리에 따라 빈 줄, 공백(styled 제목), `<br>` 둘(표 칸)로 나타난다. 그 글을 다시 인코드하면 `<hp:lineBreak/>` 둘로 쓰고, 보존 `patch`가 고치지 않은 슬롯은 원본 바이트를 유지한다.
- 그런 문서를 0.19.0 이하로 내보낸 section JSON(`to-json --section`)은 보존 메타데이터가 달라 `patch`가 재-export를 요구하며 거부한다. 0.19.1로 다시 내보낸 뒤 고친다.

## [0.19.0](https://github.com/ai-screams/HwpForge/compare/v0.18.0...v0.19.0) - 2026-11-02

### Changed (BREAKING)

- CLI 명령과 Python API가 `.hwp`(HWP5) 입력을 받는다. 입력은 확장자가 아니라 내용으로 판별하고, 메모리에서 HWPX로 변환해 기존 연산에 넘긴다. 읽기 명령은 변환 경고를 `conversion` 필드로 보고만 한다. 편집 5개 명령(`fill`, `set-cell`, `insert-para`, `delete-para`, `stamp`)은 변환에서 의미 손실이 생기면 쓰기 전에 `HWP5_CONVERSION_LOSS`로 거부하고, `--accept-conversion-loss`(Python은 `accept_conversion_loss=True`)로 허용한다. 이 옵션은 변환 손실만 허용하며 편집 자체의 admission과 `ENCODE_SEMANTIC_LOSS` 거부는 그대로 적용된다. 결과는 `.hwpx`로만 저장한다. 출력 경로가 `.hwp`이면 `INVALID_EXTENSION`으로, 이미 있는 출력이 입력과 같은 파일이면 쓰기 전에 `INVALID_OUTPUT_PATH`로 거부한다(파일 정체성으로 비교하므로 링크와 대소문자 별칭도 잡는다). 이행:
  - CLI 편집 5개 명령과 Python `Document.save()`는 HWPX 입력에서도 `.hwp` 출력 경로를 대소문자 구분 없이 `INVALID_EXTENSION`으로 거부한다.
  - Python `Document.save(path, accept_conversion_loss=False)`도 원본이 HWP5이면 변환하고 의미 손실은 기본 거부한다. 변환 경고는 파일을 저장한 뒤 `UserWarning`으로 알리므로, 경고를 예외로 다루는 호출은 파일이 써진 뒤 예외를 받는다. `to_bytes()`는 들고 있는 바이트를 변환 없이 돌려준다.
  - HWPX만 받는 Rust ops 함수에 HWP5 입력이 들어오면 `DECODE_FAILED` 대신 `OpsError::Hwp5Input`(코드 `HWP5_INPUT`)를 반환한다. `hwpforge` 크레이트는 자동 변환을 하지 않으므로 먼저 `convert_hwp5`로 변환한다. 원래 디코드 오류는 source로 남는다.
  - CLI에서 `.hwp` 입력의 변환 실패는 `HWP5_DECODE_FAILED`, `HWP5_CONVERT_FAILED`, `VALIDATION_FAILED`, `ENCODE_FAILED` 중 하나로 나오고, 변환 뒤에 검사하는 인자 오류보다 먼저 보고된다. 변환 전에 검사하는 인자(`fill`의 `--set`, `read`의 대상 조합, `to-json`의 출력 확장자 등)는 전과 같은 순서다.
  - `from-json --base`, `patch`, Python `from_json(base=...)`·`patch`·`restyle`, MCP는 자동 변환하지 않고 `HWP5_INPUT`을 보고한다. ([#310](https://github.com/ai-screams/HwpForge/pull/310))
- 문단 스타일 참조(`StyleIndex`, `Paragraph.style_id`)가 `StyleRef`와 `style_ref`로, 목록 조회가 `ParagraphListRef` 하나로 바뀐다. JSON 교환 형식은 v3이고 v2 입력은 v3로 이행해 읽는다. 스타일 없이 내보낸(`to-json --no-styles`) v3 문서는 `from-json`으로 되돌아가지 않는다. 자세한 이행은 `hwpforge-core`, `hwpforge-blueprint`, `hwpforge-smithy-hwpx` 항목을 본다. ([#295](https://github.com/ai-screams/HwpForge/pull/295), [#301](https://github.com/ai-screams/HwpForge/pull/301))
- `convert`가 Markdown 목록을 한컴 글머리표·번호·체크 문단으로 쓰고, 변환 결과의 문단이 템플릿 스타일을 가리킨다. 같은 Markdown의 HWPX 출력이 달라진다. 자세한 내용은 `hwpforge-smithy-md` 항목을 본다. ([#303](https://github.com/ai-screams/HwpForge/pull/303), [#295](https://github.com/ai-screams/HwpForge/pull/295))

### Added

- `to-md`가 쓴 HTML(styled의 `<strong>`·`<em>`·`<u>`와 HTML 표, lossy의 표 칸 `<br>`)을 `convert`가 다시 읽는다. ([#298](https://github.com/ai-screams/HwpForge/pull/298))
- 목록 의미가 Markdown에 담기지 않는 곳을 알리는 ops 경고 코드 `LIST_SEMANTICS_LOST`, `LIST_DEFINITION_MISSING`, `LIST_LEVEL_CLAMPED`, `LIST_START_NORMALIZED`, `NUMBERING_PRESENTATION_LOST`를 더한다. lossy `to-md`(CLI·Python)가 디코드한 HWPX 스타일을 받아 목록·제목·체크 상태가 원본 문단 모양을 따른다. ([#301](https://github.com/ai-screams/HwpForge/pull/301), [#303](https://github.com/ai-screams/HwpForge/pull/303))

### Fixed

- `set-cell`로 표 칸을 고칠 때, 편집 뒤에도 한 줄임이 입증된 칸은 뒤 문단의 줄 조판 캐시를 유지한다. 한컴에서 편집하지 않은 문단의 줄바꿈이 원본과 같게 열린다. 한계: 한 줄짜리 칸에만 적용하고, 폭 판정이 글꼴을 보지 않으므로 칸 폭에 가까운 넓은 글꼴 값은 뒤 문단과 겹칠 수 있다. ([#314](https://github.com/ai-screams/HwpForge/pull/314))
- `to-md`가 Markdown 목록의 왼쪽 여백·첫 줄 들여쓰기를 `PARAGRAPH_MEASURE_LOST` 손실로 잘못 보고하던 것을 고친다. 번호 목록의 둘째 문단과 코드 아래 빈 줄, 표 아래 간격 같은 외형도 바로잡는다. 목록 기호 폭은 20pt 고정이며 글자 크기 10pt인 기본 템플릿에만 맞춰 있다. ([#312](https://github.com/ai-screams/HwpForge/pull/312), [#313](https://github.com/ai-screams/HwpForge/pull/313))
- `to-md --mode lossless` 출력을 `convert`에 넣으면 원인 없이 `raw HTML` 오류로 실패하던 것을, 원인과 대안(`to-json`/`from-json`)을 알려 주며 거부하도록 바꾼다. lossless는 보존 범위를 확인하는 기계용 보기이며 왕복 형식이 아니다. ([#299](https://github.com/ai-screams/HwpForge/pull/299))
- HWPX 메타데이터의 값 하나가 크기 한도를 넘거나 풀 수 없는 XML 참조를 담았을 때 메타데이터 전체를 경고 없이 잃던 것을, 문제의 값 하나만 버리고 `CONTENT_LOST`로 알리도록 고친다. 이 경고가 있는 문서는 `stamp`·`restyle`이 거부한다. ([#287](https://github.com/ai-screams/HwpForge/pull/287))

## [0.18.0](https://github.com/ai-screams/HwpForge/compare/v0.17.1...v0.18.0) - 2026-10-25

### Changed (BREAKING)

- cell·stamp·structural 편집기의 입력 decode는 `DECODE_FAILED`, no-op validate·encode·재decode는 `INPUT_NOT_ROUNDTRIP_SAFE`, 편집 문서 검증은 `VALIDATION_FAILED`, 출력 생성은 `ENCODE_FAILED`, 산출물 검증은 `SELF_VERIFY_FAILED`로 분류한다. 보호 필드 침범은 `PROTECTED_FIELD_RANGE`, source-map·provenance 불변식은 `INTERNAL_INVARIANT`다. CLI·MCP·Python이 같은 코드를 반환한다.
- stamp의 delta 검증 코드는 `SELF_VERIFY_FAILED`, 같은 셀 중복 지정은 `CELL_TARGET_DUPLICATE`로 통일한다.
- CLI 종료 상태는 명령과 비공개 typed 코드로 결정하며, 같은 명령·코드의 종료 값은 오류 payload나 발생 경로에 따라 달라지지 않는다. 아래 네 편집기 변경군과 뒤의 I/O 두 변경군, validate 한 변경군(모두 일곱 변경군)을 적용한다.

| 명령·실패                                                      | 이전 종료 | 0.18 종료 |
| -------------------------------------------------------------- | --------: | --------: |
| delete-para·insert-para: no-op validate·encode·재decode        |         2 |         1 |
| stamp: no-op validate·encode·재decode                          |         2 |         1 |
| set-cell: 입력 decode·원본 패키지 읽기                         |         1 |         2 |
| delete-para·insert-para: 출력 decode·산출물 읽기·fragment 파싱 |         2 |         1 |

- Draft `apply_set_cells` 깊이 초과는 `CellEditError::NestingTooDeep { section: usize, reason }`이며 Display는 `nesting depth exceeds the limit: {reason}`다. 바이트 입력은 decode 관문에서 먼저 거부한다.

- `to_json` 은 파서는 통과하지만 Core 중첩 깊이 32단계를 넘는 HWPX 입력에서 `GRID_ADDR_PROJECTION_FAILED` 대신 읽기 단계의 `DECODE_FAILED` 를 반환한다.
- `stamp-plan` 은 이전에 성공하던 같은 깊이 초과 입력을 읽기 단계에서 `DECODE_FAILED` 로 거부한다.
- `fill`·`stamp`·`insert-para`·`delete-para`·`set-cell`·`patch` 는 같은 깊이 초과 입력에서 이제 decode 단계에서 실패하고, 메시지는 `Core error:` 를 포함한 깊이 초과 진단으로 바뀐다. 여섯 편집기 모두 아래 단계 분류에 따라 `DECODE_FAILED` 를 반환한다.
- CLI·MCP는 공통 `OpsCode::as_str()`를 출력한다. `DECODE_ERROR`, `UNKNOWN_PRESET`, `INDEX_OUT_OF_RANGE` 등의 창구별 별명은 제거한다. 정밀한 기존 도메인 코드와 의미 손실 코드도 그대로 전달한다.
- read의 구역·표·필드 부재는 `SECTION_OUT_OF_RANGE`, `TABLE_NOT_FOUND`, `FIELD_NOT_FOUND`로 통합한다. 관련 read variant 3개와 소비자가 없어진 `SectionWorkflowFailed`, `SetCellFailed`, `StampFailed`, `StructuralEditFailed` 및 옛 lookup을 삭제한다.
- 입력 부재/기타 읽기/크기 상한/출력 I/O는 `FILE_NOT_FOUND`/`FILE_READ_FAILED`/`INPUT_TOO_LARGE`/`FILE_WRITE_FAILED`이다. MCP 출력 경로 정책 거부는 `INVALID_OUTPUT_PATH`이다.
- `INVALID_SET`·`DUPLICATE_SET`과 진단용 네 코드, 총 여섯 CLI 전용 코드는 CLI 안에서 유지한다. 입력 부재·읽기 실패는 to-md·convert-hwp5 2, 나머지 1이며 출력 I/O는 구조 편집·convert-hwp5 2, 나머지 1이다. `INPUT_TOO_LARGE`는 일반 파일 사전 검사·FIFO 모두 1, convert-hwp5의 `FILE_WRITE_FAILED`는 쓰기·후속 stat 실패 모두 2이다.
- Python 파일 I/O는 `HwpForgeError`+`OSError` 계층과 입력 부재 하위 클래스를 사용한다. 광역 catch·OS 필드·copy·pickle을 보존하며 정확한 타입 비교·`PermissionError` 포착에는 변경이 있다. 부모 디렉터리가 없는 `Document.save`는 `FileNotFoundError` 대신 `HwpForgeIOError`로 포착해야 한다.
- to-pdf·convert-hwp5의 HWP5 디코드 실패는 `HWP5_CONVERT_FAILED` 대신 `HWP5_DECODE_FAILED`를 출력한다. convert-hwp5 출력 쓰기 실패는 `FILE_WRITE_FAILED`, to-md 입력 실패는 `FILE_NOT_FOUND`·`FILE_READ_FAILED`·`INPUT_TOO_LARGE`로 구분한다. 아래 두 I/O 변경군 외의 종료 값은 유지한다.
- MCP 직렬화 실패 `SERIALIZE_ERROR`·`STAMP_MANIFEST_SERIALIZE`는 `JSON_SERIALIZE_FAILED`로 통합한다.
- CLI 구조 편집의 `UNCARRIED_ZIP_ENTRIES`는 `INPUT_ENTRIES_NOT_CARRIED`, `STRUCTURAL_EDIT_FAILED`는 구체 도메인 코드 또는 `UPSTREAM_UNMAPPED`로 전달한다.
- set-cell·stamp의 의미 손실은 `SET_CELL_CODEC_FAILED`·`STAMP_CODEC_FAILED` 대신 `ENCODE_SEMANTIC_LOSS`이다.
- `patch`·`fill` 의 오류를 실패 단계와 원인으로 나눈다. 입구 검사를 통과한 뒤 원본을 읽거나 decode 하지 못하면 `PATCH_FAILED`·`FILL_FAILED` 대신 `DECODE_FAILED` 다. 편집한 문서의 검증 실패는 `VALIDATION_FAILED`, 출력 작성 실패는 `ENCODE_FAILED`, 보호 필드의 값·범위 변경은 `PROTECTED_FIELD_RANGE`, 내부 source map·위치 불변식 파손은 `INTERNAL_INVARIANT` 다. `PATCH_FAILED` 는 보존 patch 가 받지 않는 변경과 metadata 부재·불일치에만, `FILL_FAILED` 는 필드 목록 진단에만 남는다.
- `fill` 은 내부 patch 의 원인을 그대로 전달하므로 `PATCH_FAILED` 도 낼 수 있다(예: 다시 만들 수 없는 인라인 표지가 든 칸). 검사 순서는 그대로라 metadata 가 없고 XML 도 손상된 patch 는 계속 `PATCH_FAILED` 다. CLI 종료 값은 두 명령 모두 바뀐 코드에서도 이전 `PATCH_FAILED`·`FILL_FAILED` 와 같은 2 다(patch 의 구역 범위 거부 `SECTION_OUT_OF_RANGE` 1 은 그대로).
- `convert-hwp5`·`to-pdf`(CLI)와 Python `convert_hwp5`·`to_pdf` 의 HWP5 변환 실패도 단계별 코드를 낸다. 읽은 문서의 Core 검증 실패는 `VALIDATION_FAILED`, HWPX 출력 생성 실패는 `ENCODE_FAILED` 이고, 디코더가 스스로 거부한 스타일·테두리 참조(예: 정의가 없는 표 테두리 번호)는 `HWP5_CONVERT_FAILED` 대신 `HWP5_DECODE_FAILED` 다. `HWP5_CONVERT_FAILED` 는 생성한 패키지에 줄 배치 정보를 다시 입히는 단계에만 남는다. 두 CLI 명령의 종료 값은 바뀐 코드에서도 이전과 같은 2 이고, 힌트도 그대로다. Python `convert_hwp5`·`Document.to_pdf` 에서는 디코더가 거부한 참조의 힌트가 코드를 따라 `Check that the source is a supported HWP5 document` 에서 `Check that the file is a valid HWP5 document` 로 바뀐다(검증·출력 생성 실패의 힌트는 그대로).

I/O와 validate의 종료 값 변경은 다음과 같다. 편집기의 네 변경군은 위 표에 적었다.

| 명령·실패                                       | 이전 코드·종료                           | 0.18 코드·종료              |
| ----------------------------------------------- | ---------------------------------------- | --------------------------- |
| to-md·convert-hwp5의 크기 한도를 넘는 FIFO 입력 | `DECODE_FAILED`·`HWP5_DECODE_FAILED` / 2 | `INPUT_TOO_LARGE` / **1**   |
| convert-hwp5의 쓰기 성공 직후 stat 실패         | `FILE_WRITE_FAILED` / 1                  | `FILE_WRITE_FAILED` / **2** |
| validate: 파서는 통과하고 Core 중첩 깊이가 32 를 넘는 HWPX | 판정(`valid:false`) / 3 | `DECODE_FAILED` / **2** |

- `validate` 는 파서는 통과하지만 Core 중첩 깊이가 32 를 넘는 HWPX 에서 판정(`valid:false`) 대신 `DECODE_FAILED` 로 실패한다. HWPX decode 진입점이 이 깊이를 거부하기 때문이며(오류 E4008), 파서 한도(표 중첩·XML 예산)에 걸린 문서는 0.17.1 에서도 `DECODE_FAILED` 였으므로 그대로다. 이행: Rust ops 의 `validate` 는 `Ok(ValidateOutput { ok: false, .. })` 대신 `Err` 를 반환하고, MCP `hwpforge_validate` 는 `valid:false` 데이터 대신 도구 오류를 반환하며, Python `Document.validate()` 는 `ok: False` 를 돌려주지 않고 코드 `DECODE_FAILED` 의 `HwpForgeError` 를 일으킨다. CLI 는 stdout 판정과 종료 3 대신 stderr 의 `DECODE_FAILED` 와 종료 2 를 낸다. 깊이 초과를 판정으로 받던 호출부는 오류 경로에서 처리한다.
- HWPX에서 읽은 본문의 CR이 `\r` 대신 `\n`으로 나온다(to-json, Python, MCP, 무손실 Markdown). 이행: `\r`에 기대던 코드를 고치고, 0.17에서 내보낸 보존 metadata 중 CR이 든 칸이 있으면 다시 내보낸 뒤 patch한다. 자세한 것은 `hwpforge-smithy-hwpx` 항목을 본다.

### Changed

- `hwpforge-*` 크레이트끼리의 의존 요구가 `"0"`(0.x 아무 버전) 대신 릴리스 버전(예: `"0.18.0"`)을 최소 버전으로 요구한다. 그래서 cargo 가 이 의존에 다른 `hwpforge-*` 크레이트의 이전 minor 를 고르지 않는다. `hwpforge-*` 를 직접 여러 개 의존한다면 함께 올린다.
- `INPUT_NOT_ROUNDTRIP_SAFE` 힌트는 코덱 갭 수정 대기 안내 대신 원본을 보존하는 텍스트 `to-json(section) → patch`·누름틀 `fill` 경로를 안내한다. MCP stamp도 해당 도구 이름으로 같은 안내를 제공한다.

### Fixed

- `convert`(CLI·MCP·Python `convert_md`)가 Markdown 의 대상이 빈 이미지(`![x]()`)를 0.17.0 처럼 `IMAGE_EMBED_SKIPPED` 경고와 함께 뺀다. 0.17.1 에서는 경고 없이 50×30mm 빈 그림 틀로 남았다. 한컴이 자산을 잃은 채 저장한 그림 틀(#266)은 그대로 남는다.
- HWPX 구역(`<hs:sec>`) 바로 아래에 놓여 읽지 못하는 글·요소·`<hp:t>` 를 `CONTENT_LOST (section_content)` 경고로 알리고, `restyle`·`set-cell`·`stamp` 는 그런 문서를 거부한다. 전에는 경고 없이 그 글을 뺐다. 자세한 것은 `hwpforge-smithy-hwpx` 항목을 본다.
- HWP 묶음 안 그림의 테두리 손실 경고가 손실을 판정한 선 종류를 함께 적는다(`border: line type 2, thickness 0`). 전에는 두께만 적어, 두께 0 인 테두리가 왜 손실인지 보이지 않았다(#256 후속).

### 업그레이드 주의

- **HWP 변환의 깊이 초과**: HWP5 디코더는 컨테이너마다 깊이를 1씩 세어 32에서 멈추지만 Core 는 캡션·묶음 안 도형을 한 겹에 2 이상으로 센다. 그래서 디코더 상한 안의 HWP 문서도 Core 깊이 32단계를 넘으면 `convert-hwp5`·`to-pdf` 와 Python `convert_hwp5` 가 `VALIDATION_FAILED` 로 실패할 수 있다. 0.17.1 의 깊이 한도(#267)가 HWP 변환에도 걸린다는 뜻이다. 실제 HWP 문서에서 이렇게 실패하는 경우는 측정하지 않았다.
- **스킬 위치 (#270, 0.17.1)**: 저장소의 에이전트 스킬이 `.claude/skills/` 에서 `skills/` 로 옮겨졌다. 0.17.1 CHANGELOG 에 빠졌던 항목이다.

## [0.17.1](https://github.com/ai-screams/HwpForge/compare/v0.17.0...v0.17.1) - 2026-10-24

0.17.0 뒤에 나온 결함 수정과 입력 한도를 모은 패치 릴리스다. 공개 Rust API 는 바뀌지 않고, `Section::check_nesting_depth()` 하나가 더해진다. 새로 거부하는 입력과 출력이 바뀌는 경우는 아래 "업그레이드 주의" 에 모았다.

### Changed

- HWPX 파트를 읽을 때 XML 이벤트 재생 버퍼가 65,536 이벤트를 넘게 필요하면 한도를 밝힌 오류로 거부한다. 측정한 실제 HWPX 문서 중 해당하는 문서는 없다 (#254, #205)
- `Document::validate` 와 사용자 `Section` 을 받는 편집 입구(보존형 patch·preservation export·`set-cell`·provenance·JSON `from-json`·`patch`)가 중첩 깊이 32단계를 넘는 문서를 기존 오류로 거부한다. 전에는 아주 깊게 중첩한 값에서 스택이 넘쳐 프로세스가 죽을 수 있었다 (#267)
- HWP 파일의 다각형·곡선 레코드 하나가 점을 1,048,576개 넘게 선언하면 메모리를 잡기 전에 그 도형을 거부하고 기존 경고를 낸다. 실제 문서에서 측정한 최대는 33점이다 (#265)

### Fixed

- 이미지 자산을 잃은 채 저장된 그림(`binaryItemIDRef=""`)이 변환·재저장 뒤에도 빈 그림 틀로 남고 `inspect` 의 그림 수에 잡힌다. Markdown 은 빈 링크 없이 캡션만 쓰고, `to-pdf` 는 그 자리만 차지한 채 그리지 않는다 (#266)
- 문단 직속에 놓여 읽지 못하는 글·요소를 `CONTENT_LOST` 경고로 알린다. `validate`·`inspect`·`read`·`to-md`·`to-json` 이 그런 문서에서 경고를 함께 내고, `restyle`·`set-cell`·`stamp` 는 의미 손상으로 보고 `INPUT_NOT_ROUNDTRIP_SAFE` 로 거부한다. 전에는 그 글을 뺀 채 다시 썼다 (#263)
- HWP 를 HWPX 로 바꿀 때 여러 문단에 걸친 누름틀이 첫 문단 끝에서 닫히지 않고 끝까지 이어진다. 뒷 문단 글자가 누름틀 밖으로 빠지던 문제다. 표 칸의 계산식 필드는 여전히 변환에서 빠지고 경고만 남는다 (#258)
- HWP 의 묶음 안 그림이 테두리를 잃는다고 잘못 경고하던 문제를 고친다. 이 거짓 경고 때문에 그런 문서의 `stamp`·`set-cell` 이 거부됐다 (#256)
- 글꼴 하나짜리 템플릿 인코드, run 없는 빈 문단이 있는 section 의 보존형 `patch`, 본문 CR 표기 통일은 `hwpforge-smithy-hwpx` 항목을 따른다 (#255, #260, #262)

### 업그레이드 주의

- **새로 거부하는 입력**: XML 이벤트를 65,536개 넘게 버퍼링해야 읽히는 HWPX 파트(#254), 중첩 깊이 32단계를 넘는 문서(#267), 점 1,048,576개를 넘게 선언한 HWP 다각형·곡선(#265). 측정한 실제 문서에는 셋 다 해당하지 않는다.
- **`CONTENT_LOST` 증가 (#263)**: run 밖 글·요소가 문단 바로 아래에 있는 문서는 `CONTENT_LOST (paragraph_content)` 경고를 내고, `restyle`·`set-cell`·`stamp` 는 그 문서를 거부한다. 읽은 내용은 그대로다.
- **출력 바이트 변화**: 본문 CR 은 모든 경로에서 `&#13;` 로 나간다(#262). HWP→HWPX 변환에서 여러 문단 누름틀의 범위와 줄 캐시가 바뀐다(측정한 문서 중 일부, #258). 자산 없는 그림이 출력에 남는다(#266). 한컴이 다시 저장할 때 CR 을 지우는 문제(#207)는 다음 minor 에서 다룬다.
- **MCP 입력 상한 (#264)**: `hwpforge-bindings-mcp` 항목을 본다.

### Tests

- 템플릿 여백과 BorderFill 길이 수정을 끝에서 끝까지 고정하는 시험을 더한다 (#253). 공백·CR 하나만 든 run 의 보존형 patch 회귀 시험을 더한다 (#257, Closes #206)

## [0.17.0](https://github.com/ai-screams/HwpForge/compare/v0.16.11...v0.17.0) - 2026-10-23

한컴이 저장한 HWPX 와 HWP5 문서를 변환하고 다시 쓸 때 조용히 사라지거나 바뀌던 값을 Core 에 담아 보존한다. 손실이 남는 자리는 경고(`CONTENT_LOST` 등)로 드러내고, 다시 쓰는 편집 명령은 그런 입력을 거부한다. 공개 Rust 타입이 여럿 바뀌므로 breaking 릴리스다 (#249).

### Changed (BREAKING)

- **Core 개체**: 그리기 개체 열 가지(TextBox, Line, Ellipse, Rect, Polygon, Arc, Curve, ConnectLine, Group, TextArt)와 `Image`·`Table` 에 `frame: ObjectFrame`(원본 크기, 크기 잠금)이 생겼다. `Image::original_size` 는 `Image::frame.original_size` 로 옮겼다. `Control::Group::children` 이 `Vec<GroupChild>` 가 되었고, `Control::Arc` 에 `definition: ArcDefinition` 이 생겼다.
- **Core 구조**: `LineSeg`(`Copy` 도 아님, `boundary` 추가)·`Caption`(`full_size`, `last_width`)·`ObjectPlacement`(정렬, `affect_line_spacing`, `hold_anchor_and_so`)·`MasterPage`(범위·겹침·앞쪽 표시·본문 영역)가 `#[non_exhaustive]` 가 되었다. `Paragraph::end_char_shape`, `TextBox::text_margin`, `ShapeStyle::corner_ratio`(0–50, 넘으면 검증 오류), `Fill::Gradient` 의 중심·단계, `HeaderFooter::anchor_paragraph`, `Table::placement` 가 생겼다. `CoreErrorCode` 에 새 코드가 늘어 전수 매칭에는 와일드카드가 필요하다.
- **글자 그림자**: `HwpxCharShape.shadow_type` 과 Blueprint `shadow` 가 종류·색·오프셋을 담는 `CharShadow` 가 되었다. 색을 주지 않은 그림자의 기본 색이 `#B2B2B2` 에서 한컴 새 문서와 같은 `#C0C0C0` 으로 바뀐다.
- **헤더 참조**: 정의의 `id` 속성이 아니라 목록 위치로 해석한다(한컴 방식). 글자 모양·문단 모양·탭·스타일·글꼴은 0부터, 테두리/배경·번호 매기기·글머리표는 1부터 센다. `push_border_fill` 의 반환값과 `border_fill` 의 인자가 1부터 세는 위치로 바뀌었고 글자·문단 모양의 `source_id` 가 없어졌다. 범위를 벗어난 참조는 오류다.
- **문단 여백·탭 단위**: 문단 여백 다섯 가지와 `TabStop.position` 이 `ParagraphMeasure`(HWPUNIT 또는 1/500 글자)가 되어 원래 단위를 잃지 않는다. `hwp5_style_store_to_hwpx` 는 `Result` 를 반환한다.
- **JSON**: 문서·구역·스타일 JSON 이 `"format_version": 2` 를 쓰고 여백·탭을 `{"unit", "value"}` 로 쓴다. 버전 없는 이전 JSON 은 여백은 `LEGACY_PARAGRAPH_MEASURES` 경고와 함께 읽고, 탭 위치가 들어 있으면 `LEGACY_JSON_TABS` 로 거부한다.
- **HWP5 변환 기본값**: `convert-hwp5`, `ConvertOptions`/`ConvertHwp5Options`, Python `convert_hwp5` 가 줄 배치 캐시를 기본으로 옮긴다. 이전 출력은 `--no-layout-cache`, `with_carry_layout_cache(false)`, `carry_layout_cache=False` 로 얻는다.
- **Markdown·PDF 타입**: `MdOutput` 에 `warnings` 가 생겨 `#[non_exhaustive]` 가 되었다(`MdWarning::ContainerTooDeep`). smithy-pdf 의 `LineImage`·`LaidAnchoredImage` 에 `crop` 이 생겼다.

### Migration

- 구조체 리터럴로 만들던 코드는 생성자와 `with_*` 빌더를 쓰거나 새 필드를 넣고, 패턴에는 `..` 를 붙인다. 예전 JSON 의 개체·그룹·바탕쪽·그림자는 그대로 읽힌다.
- 묶음 자식은 도형을 `GroupChild::Shape(..)` 로 감싸 만들고, 읽을 때는 `GroupChild` 가 non-exhaustive 이므로 와일드카드 팔을 둔다.
- `hwp5_style_store_to_hwpx` 와 `hwp5_style_store_to_hwpx_with_bin_data` 가 반환하는 `Result` 를 처리한다. 선언하지 않은 정의를 가리키는 저장소는 채워 주지 않고 거부한다.
- 그림자의 이전 색이 필요하면 `shadow: {kind: drop, color: '#B2B2B2'}` 처럼 색을 적는다.
- 버전 없는 JSON 으로 편집하던 흐름은 원본 HWPX/HWP5 에서 `to-json` 을 다시 실행한다.
- 테두리/배경을 위치로 조회할 때는 `push_border_fill` 의 반환값을 그대로 쓴다.

### Changed

- **새로 거부하는 입력**: 물리 줄 간격이 홀수인 고정 줄 간격(정확히 쓸 수 없음), 범위 밖 style 을 참조하는 본문, 잘렸거나 모순된 HWP5 IdMappings, 중복되거나 비정상인 ZIP 항목 이름, 한컴의 이름 변환을 거치면 다른 부품을 가리키게 되는 이름, 대소문자만 다른 항목이 둘 이상인 패키지. 다음 스타일이 범위 밖이면 거부하지 않고 자기 자신을 가리키게 하며 손실 경고를 낸다.
- **한컴이 여는 패키지를 받아들임**: 끝 레코드 뒤에 바이트가 붙은 ZIP, `application/hwp+zip` 으로 시작하는 mimetype, UTF-16 으로 쓴 `container.xml`·`content.hpf`, 쓰이지 않는 비정형 항목(바이트 그대로 옮기고, 그 항목을 버리게 되는 저장은 거부).
- **편집 표면**: `restyle`, `set-cell`, `stamp` 는 디코드가 내용을 잃은 입력(`CONTENT_LOST`)을 거부한다. `fill`, `patch`, `insert-para`, `set-cell`, `stamp` 는 XML 1.0 이 쓸 수 없는 문자를 제거하고 `XML_FORBIDDEN_CHARS_REMOVED` 로 알린다. 현재 값과 같은 값의 `fill` 은 변경 없음으로 처리한다.
- **새 경고**: 같은 id 를 쓰는 개체(`OBJECT_ID_CONFLICT`), 같은 manifest id 를 쓰는 항목(`PACKAGE_ID_CONFLICT`), 풀리지 않는 그림 참조(`IMAGE_REFERENCE_UNRESOLVED`), 쪽 시작 번호 0 을 1로 고쳐 씀(`BEGIN_NUM_REPAIRED`), 줄 시작을 정확히 옮길 수 없어 버린 줄 캐시(`LAYOUT_CACHE_DROPPED`).
- **출력이 바뀌는 경우**: 머리말·꼬리말이 컨트롤이 놓인 본문 문단에 고정되고 PDF 도 그 문단의 쪽부터 적용한다. 재인코딩한 HWPX 의 쪽 시작 번호를 1로 쓴다(0 이면 한컴이 0쪽부터 세고 홀짝 바탕쪽을 맞바꿨다). 인코딩에 현재 시각을 쓰지 않고 개체 id 를 1부터 매겨 같은 문서는 같은 바이트로 나온다. 의미가 같은 탭 정의를 내용으로 비교해 무편집 왕복이 원본 바이트를 돌려주는 범위가 넓어졌다. 선 화살표와 호 정의를 보존하므로 이런 선과 호가 든 문서는 JSON·Markdown·HWPX 출력이 달라진다.
- **읽기용 Markdown**: CommonMark 가 마크업으로 읽을 글자만 이스케이프하고, 표 칸 결합 전에 원문을 한 번 이스케이프해 표 칸 안 `<`·`~` 앞에 역슬래시가 붙는 문서가 많다. 링크는 `http://`, `https://`, `mailto:` 만 링크로 쓰고 나머지는 글자만 남긴다. 글상자·각주·도형 안의 표와 그림, 묶음, 표·그림 캡션, 한컴이 저장한 필드의 표시값이 새로 나온다. 표가 8겹을 넘으면 `(중첩 표 생략)` 으로 쓰고 `CONTAINER_TOO_DEEP` 로 알린다. 컨테이너가 32겹을 넘으면 읽기용 출력은 오류로 거부하고, 스타일 출력은 그 아래를 생략하며 같은 경고를 낸다.
- **무손실 Markdown**: 묶음과 그 그림, 글상자·선·타원·다각형·사각형·호·곡선·연결선, 본문 그림의 배치와 캡션, 개체 틀, 표 캡션 속성·셀 구역·고정 셀 크기·셀 줄 바꿈, 그림 하이퍼링크를 왕복한다. 이전에는 이런 문서를 거부했다.
- **PDF**: 자른 그림을 잘라 그리고, 기본 흐름 표의 캡션과 셀 구역 배경을 그린다. 둥근 모서리 글상자, 칠할 수 없는 글상자 채우기, 캡션 번호, 묶음이 든 문단, 위/왼쪽 정렬이 아닌 앵커 그림은 새로 거부한다.

### Fixed

- **HWP5 변환**:
  - 표 캡션, 셀 구역, 고정 셀 크기, 표 여백과 배치, 셀 줄 바꿈을 옮긴다. 이전에는 표 캡션이 경고 없이 사라졌다.
  - 머리말·꼬리말과 그 안의 표·도형, 표 셀 안 머리말·꼬리말을 읽는다. 셀·캡션·글상자·도형·묶음·메모·머리말·각주 안의 컨트롤이 본문과 같은 경로로 읽힌다(묶음 글상자 글자 소실, 쪽 번호가 엉뚱한 문단으로 옮겨져 쪽이 밀리던 문제, 셀 안 겹글자 소실).
  - 도형의 선·채우기(검은 실선과 흰 채우기 대신 원본 값), 선 화살표 모양과 크기, 묶음 자식의 선·채우기·모서리 곡률, 호 종류(NORMAL·PIE·CHORD)와 호 정의 방식을 옮긴다.
  - 묶음이 아닌 도형·그림의 회전과 대칭, 묶음 배치(글자처럼·감싸기·기준·오프셋), 묶음 자식 그림 채우기의 원본 상자를 옮긴다.
  - 개체 원본 크기·크기 잠금, 그림 자르기(이전에는 자른 그림이 전체 이미지로 나왔다), 둥근 모서리, 그러데이션 단계, 글자 그림자, 문단 끝 표시의 글자 모양, 글꼴 종류·대체 글꼴, 단일 줄 입력 모드, 글머리표 너비 조정을 옮긴다.
  - 바탕쪽이 첫 본문 문단을 덮어쓰지 않고 구역의 바탕쪽이 된다. 짧은 색 채우기 형식의 테두리/배경, 구형 14바이트와 체크 글리프 없는 23바이트 글머리표 레코드를 읽는다.
  - 글자 모양 경계를 텍스트 위치로 읽어 탭·개체 뒤 글자가 엉뚱한 모양을 받던 문제, 개체 감싸기 값을 공개 스펙 순서로 읽던 문제, 요약 정보의 생성 시각과 마지막 저장 시각이 뒤바뀐 문제를 고친다.
  - 장식 글자를 포함해 세 글자 이상인 글자 겹치기가 통째로 빠지던 문제를 고친다.
  - 클릭 필드(누름틀)의 채워진 본문과 필드 안 글자 모양들을 유지한다.
- **HWPX**:
  - 필드 시작과 같은 run 의 글자가 필드 본문으로 접혀 사라지던 문제를 고친다. 필드 범위를 한 곳에서 계산해 `fill`·`patch`·`stamp`·Markdown·PDF 가 같은 범위를 쓴다.
  - 상호참조의 표시 본문, run 사이 공백, 표 구역·`noAdjust`·표 배치, 캡션 번호와 속성, 글꼴 종류, 그림 하이퍼링크와 자르기, 개체 틀, 묶음 안 그림·글맵시·글상자 속 표와 그림을 읽고 쓴다.
  - 묶음 도형을 행렬 체인으로 디코드하고, 회전과 대칭이 함께 있는 도형을 한컴 방식으로 쓴다. 바탕쪽을 문단 디코더·인코더로 읽고 쓰며 범위·겹침·본문 영역을 보존한다.
  - 표 머리말 행의 셀별 제목 셀 표시를 읽는다(이전에는 그런 문서가 열리지 않았다). 모양 없음 도형·그림으로 채운 도형이 흰색으로 바뀌던 문제, 두께 0 선이 두꺼워지던 문제를 고친다.
  - `from-json --base` 가 변경하지 않은 문단의 줄 캐시를 유지하고, `fill`·`patch`·`set-cell`·`stamp` 는 편집이 움직인 문단의 캐시를 함께 버린다.
  - Core 가 담지 못하는 값(내장 글꼴, 글맵시 윤곽·그림자, 묶음 하이퍼링크, 묶음 안 수식·차트 등)은 `CONTENT_LOST` 로 알린다.
- **Markdown**: 읽기용 출력의 이스케이프를 하나의 계층으로 모으고 최종 출력을 다시 파싱해 확인한다. 중첩 표 출력이 층마다 두 배로 불어나던 문제와 묶음 안 그림 링크·캡션 그림 바이트가 빠지던 문제를 고친다.
- **PDF**: 머리말·꼬리말이 앵커 문단의 쪽부터 시작하고, 쪽마다 머리말·꼬리말 선택이 선형이 된다.
- **성능**: 글자 모양 경계, OLE 검사, 이미지 자산 복사, 줄 경계 조회, `fill` 캐시 무효화, 중첩 묶음 디코드가 이차 비용에서 선형이 되었다.

### Security

- zip 9 로 올려 zip 8 의 보안 권고 RUSTSEC-2026-0367, -0368, -0369 를 해소한다. 권고는 추출 경로에 있고 이 워크스페이스는 그 경로를 호출하지 않지만 의존성 감사가 실패했다.
- 패키지 읽기를 하나의 검사된 진입점으로 통일한다(이전에는 `patch`·`stamp` 와 레이아웃 힌트 패처가 검사를 건너뛰었다). 실패한 읽기의 바이트도 누적 상한에 센다. 바탕쪽을 디코드 크기 예산에 센다.
- HWP5 채우기 길이를 할당 전에 검사하고(수 바이트 레코드가 기가바이트를 요청하던 문제), 도형 안 도형을 16단계, 표 레코드가 선언한 셀 수를 예산으로 제한한다. 잘못된 입력에서 패닉하던 묶음 자식 비교를 고친다.

### Known limitations

- 패키지의 manifest 연결을 부품 찾기가 따르지 않는 경우가 있고, 대소문자만 다른 항목은 거부한다. 한컴과 같은 항목을 고르는 지원은 다음 판에서 다룬다.
- HWP5 변환이 여러 문단에 걸친 누름틀을 첫 문단 끝에서 닫는다. 화면은 같지만 필드 범위가 줄어든다.
- 서식이 섞인 누름틀(본문 run 이 둘 이상)은 `fill` 이 거부한다.
- `to-json` 다음 `from-json` 은 그림 채우기의 이미지를 패키지로 옮기지 않아 경고와 함께 그림이 빠진다.
- 내장 글꼴과 그림 글머리표의 이미지는 옮기지 않고 경고로 알린다. 묶음 안 차트와 글맵시는 원본 배치 속성을 따르지 않는다.
- 무손실 Markdown 은 안쪽 여백이 기본값(283)이 아닌 글상자, 둥근 모서리 글상자, 캡션 번호, 문단이 없는 글상자, 점이 세 개 미만인 다각형, 32겹을 넘는 컨테이너를 거부한다.
- 무손실 Markdown 은 이전 판이 읽지 못하는 요소를 쓰고, 머리말·꼬리말처럼 다루는 범위 밖의 값을 오류 없이 뺀다. `Unknown` 컨트롤은 바탕쪽 문단과 메모 앵커 run 에서 경고 없이 빠진다.
- 표 제목 칸 테두리 일부, 기울이기 개체, 일부 문서의 줄바꿈 위치와 쪽 번호 높이가 한컴 결과와 다르다.

## [0.16.11](https://github.com/ai-screams/HwpForge/compare/v0.16.10...v0.16.11) - 2026-10-13

### Fixed

- *(bindings)* MCP 서버가 `initialize` 응답에 알리는 제목을 패키지 설명과 같은 이름 `Vise — HwpForge MCP Server` 로 바꾼다(시작 로그도 같음). 식별자 `hwpforge-mcp` 는 그대로다. Python `help(hwpforge)` 첫 줄은 `Tongs — …` 로 시작한다 (#234)

### Documentation

- 한컴이 HWP 문서 파일 공개 문서를 이용할 때 요구하는 표기("본 제품은 한컴의 HWP 문서 파일(.hwp) 공개 문서를 참고하여 개발하였습니다.")를 README, 문서 사이트, `hwpforge --help`, MCP 서버 정보, Python README, HWP5 크레이트 rustdoc 에 넣는다 (#232)

- 계층과 창구의 대장간 비유 이름을 하나로 정한다. Core = Anvil(모루), CLI = Hammer, MCP 서버 = **Vise**(예전 Anvil), Python = Tongs. 패키지·바이너리 이름은 바뀌지 않고 crates.io·npm·PyPI 설명 문구만 바뀐다. 정본은 `branding/BRANDING.md` 의 "대장간 이름 체계" (#233)

## [0.16.10](https://github.com/ai-screams/HwpForge/compare/v0.16.9...v0.16.10) - 2026-10-04

### Fixed

- *(hwpx)* 편집 경로(`fill`·`patch`·`insert-para`·`delete-para`·`set-cell`·`stamp`·섹션 export)가 HWPX 엔트리를 크기 제한 없이 풀던 문제를 고친다. 디코더와 같은 한도(엔트리 50 MiB, 전체 500 MiB)를 적용하고, ZIP 헤더에 적힌 크기로 메모리를 미리 잡지 않는다. 편집 경로는 디코더가 읽지 않는 엔트리까지 모두 세므로, 50 MiB 를 넘는 엔트리가 있는 패키지는 편집이 거부된다(일반 읽기에는 영향 없음)

- *(hwp5)* HWP 를 HWPX 로 바꿀 때 차트 데이터를 제한 없이 풀던 문제를 고친다. 차트는 다른 HWP5 스트림과 같은 한도(스트림 500 MB, 압축비 100배)를 따르고, 이미지·차트 해제는 모두 문서 전체 예산(2 GiB)에 합산된다(이미지는 압축비 제외 — 정상 BMP 가 93배까지 나옴). 한도를 넘은 차트는 `DroppedControl` 경고와 함께 빠지고, 예산을 넘으면 문서 변환이 실패한다. 예전에 빠지던 zlib 형식 차트는 이제 변환되고, 손상된 차트의 경고 문구에 `Record parse error at offset 0: decompression failed:` 가 붙는다

- *(md)* `to-md` 의 수식 변환이 깊게 중첩된 수식에서 스택을 넘쳐 프로세스가 죽던 문제를 고친다. 중첩 32단에서 멈추고, 그보다 깊은 수식은 `[수식 변환 생략: 중첩 깊이 초과] ` 뒤에 공백을 접은 원문을 그 자리의 일반 텍스트처럼 이스케이프해 쓴다. 실제 문서 수식(측정한 문서에서 최대 3단)의 출력은 그대로다


## [0.16.9](https://github.com/ai-screams/HwpForge/compare/v0.16.8...v0.16.9) - 2026-10-03

### Fixed

- *(hwpx)* HWP 를 HWPX 로 변환할 때 여러 줄 글맵시(TextArt)의 줄바꿈이 공백으로 합쳐지던 문제를 고친다. 줄바꿈은 한컴처럼 `␍␊`(U+240D U+240A)로 쓰고 읽을 때 `\r\n` 으로 푼다. 이전 버전이 만든 HWPX 는 줄바꿈이 이미 공백으로 저장돼 있으므로 원본 HWP 에서 다시 변환해야 한다 (#199)

- *(hwpx)* `to-json`·MCP·Python 에서 한컴 HWPX 의 글맵시 `text` 가 `␍␊` 대신 `\r\n` 으로 보인다. 예전 JSON 의 `␍␊` 도 계속 줄바꿈으로 읽는다 (#199)

### Changed

- 워크스페이스 MSRV 를 Rust 1.89 로 올린다. 간접 의존성 `uuid` 1.27 이 rustc 1.89 를 요구한다 (krilla 경로의 네 크레이트는 그대로 1.92)


## [0.16.8](https://github.com/ai-screams/HwpForge/compare/v0.16.7...v0.16.8) - 2026-10-01

### Fixed

- *(hwpx)* 메모 본문·묶음 글상자 안의 탭·줄바꿈·하이퍼링크가 내부 치환 문자열로 저장되던 문제를 고친다 (#195)

- *(hwpx)* HWPX 를 쓸 때 XML 이 금지하는 제어 문자를 지우고 `XML_FORBIDDEN_CHARS_REMOVED` 경고를 낸다 (#198)

- *(hwpx)* 33겹 이상 중첩된 묶음 도형은 조용히 사라지지 않고 `InvalidStructure` 로 거부된다. 그런 문서는 편집 명령도 거부한다 (#196)

- *(md)* 무손실 Markdown 왕복에서 `&`·`<`·`>`·따옴표가 사라지던 문제를 고친다 (#197)

- *(core)* 이미지가 여럿인 문서도 HWPX 출력 바이트가 실행마다 같다 (#200)

- *(cli)* `census-hwp5 --companion` 이 깨진 section XML 에서 잘린 목록을 `status: ok` 로 돌려주던 것을 `HWPX_CENSUS_FAILED` 로 끝낸다. `inspect` 도 그런 section 에서 실패할 수 있다 (#201)


## [0.16.7](https://github.com/ai-screams/HwpForge/compare/v0.16.6...v0.16.7) - 2026-10-01

### Changed

- *(hwpx)* HWPX 의 `header.xml`·`section*.xml` 이 XML 224 단계보다 깊게 중첩되거나 namespace 바인딩이 128개를 넘으면 `DECODE_FAILED` 로 거부한다 (224 는 잠정값, 표·글상자 32겹은 계속 읽힌다). 최적화 빌드의 디코드 스레드 스택은 2 MiB 를 권장한다


### Documentation

- *(readme)* link the docs site from the root and MCP crate READMEs


### Fixed

- *(hwpx)* quick-xml 0.42 로 올리면서 한컴이 읽는 결과는 0.41 과 같게 맞춘다 — 속성 값의 탭·줄바꿈·CR 은 공백으로 쓴다

- *(hwpx)* 공백 문자 참조 (`&#13;` 등) 만 든 텍스트 run 이 읽을 때 사라지지 않고, 공백만 든 run 이 서식 run 사이에 있는 문단의 줄 조판 캐시가 유지된다

- *(hwpx)* 글꼴 이름은 읽고 쓸 때 제어 문자를 지우고 앞뒤 ASCII 공백을 자른다 (끝에 공백이 남으면 한컴이 글꼴을 찾지 못한다)


## [0.16.6](https://github.com/ai-screams/HwpForge/compare/v0.16.5...v0.16.6) - 2026-09-22

### Added

- *(bindings-cli)* `validate` 명령 신설 — MCP·Python 에만 있던 검증 연산을 CLI 에도

- *(hwpforge)* from_json 이 입력 JSON 의 layout_cache 를 버릴 때 LAYOUT_CACHE_DROPPED 경고를 낸다

- *(hwpforge)* ops 가 세 창구의 정보를 전부 담도록 — 프리셋 균일 적용, inspect 얕은 계수, from_json 기본 레지스트리, stamp·restyle·convert 상세


### Changed

- *(hwpforge,bindings-mcp,bindings-py,bindings-cli)* InspectSection 의 미릴리스 계수 필드 이름이 스코프를 말하게 한다

- *(bindings-mcp,hwpforge)* MCP 요청 스키마가 smithy-hwpx 의 serde 타입을 직접 노출하지 않는다

- *(hwpforge,bindings-cli,bindings-mcp,bindings-py)* 세 창구가 각자 갖던 크기 게이트·경고 DTO·매니페스트 경로 규칙을 ops 로 올린다

- *(hwpforge,bindings-cli)* inspect 가 디코드를 한 번만 한다 — CLI 전용 심층 계수를 ops 로 올린다


### Documentation

- PDF 렌더의 전제를 "한컴 저장본" 이 아니라 "조판 캐시" 로 적는다

- README 퀵스타트와 Rust 예시가 적힌 그대로 실행되게 한다

- *(hwpforge,bindings-cli,bindings-mcp)* 문서가 재는 것과 한도를 정확히 말한다

- *(python)* Python 바인딩 0.16.5 첫 wheel 배포를 문서에 반영


### Fixed

- *(hwpforge,bindings-cli)* 힌트가 실제로 되는 길을 말하게 하고 대체 기록 체계를 둔다

- *(hwpforge,bindings-cli)* read 거부 문구가 창구 공통 인자 이름을 쓰게 한다

- *(hwpforge,bindings-mcp)* 진단 정확화 — 거짓 NOTE 제거, Io 힌트 함정 수리, read 죽은 reason 단일화

- *(hwpforge)* 공유 입력 게이트 fs·OpsError::Io 를 ops-hwpx 에서 쓸 수 있게

- *(hwpforge)* read_bounded 의 상한 덧셈을 포화시켜 u64::MAX 상한에서 오버플로하지 않는다

- *(hwpforge,bindings-cli)* CLI 심층 계수는 raw 스캔으로 통일, 창구 합의 테스트를 도구별로, 순회 하나로

- *(bindings-cli)* validate 의 무효 문서를 종료코드 3 으로 분리, to_pdf 경고 렌더를 ops 에서 가져온다

- *(hwpforge,bindings-mcp)* restyle 가 디코드 경고를 잇고, MCP 구조 편집 도구가 디코드 경고를 걸러내지 않는다

- *(hwpforge,bindings-mcp)* 메모 anchor_runs 캐시 탐지 복원, 그룹 자식 번호를 인코더 기준으로, 테스트 잠금

- *(hwpforge,bindings-mcp)* 캡션 캐시 탐지, 경고 경로 모양, 인라인 크기 게이트, 직렬화 단언

- *(hwpforge)* 새로 더한 Meta 필드에 serde 기본값 — 0.16.5 가 쓴 JSON 을 계속 읽는다


## [0.16.5](https://github.com/ai-screams/HwpForge/compare/v0.16.4...v0.16.5) - 2026-09-17

### Added

- *(smithy-hwpx)* fill·insert·delete 진단 쌍둥이, stamp 의 코덱 양방향 경고, umbrella 배선

- *(hwpforge)* ops 스타일·마크다운·스키마 작업 — templates·restyle·validate·to_md·convert_md·decode_md·schema

- *(hwpforge)* ops 편집·스탬프 작업 — fill·set_cell·insert_para·delete_para·stamp_plan·stamp

- *(hwpforge)* ops 조회·교환 작업 — outline·read·fields·to_json·export_section·from_json·patch·diff·InspectMeta

- *(hwpforge)* ops 오류 모델을 단계 구분으로 — Decode/Encode·MdDecode/MdEncode, 의미 손상 봉투, 인자 거부 코드

- *(hwpforge)* ops 층 골격 — 오류·경고 모델, feature, 파일 해석 헬퍼, inspect, 인벤토리 테스트


### Documentation

- 릴리스 이력 포인터·architecture mermaid·MSRV 예외 정정

- 공개 문서를 0.16.4 실측에 맞게 정정 — CLI 22·MCP 19·smithy-pdf·설치 명령·정책 문서


### Fixed

- *(hwpforge)* `fields` 의 wire 응답에 admission 디코더 경고를 싣는다

- *(hwpforge)* ops 가 성공 경로의 경고를 버리지 않도록 진단 보존 API 에 배선, Meta non_exhaustive, 인벤토리 정밀화


## [0.5.0](https://github.com/ai-screams/HwpForge/compare/v0.4.0...v0.5.0) - 2026-03-22

### Added

- *(list)* **BREAKING** add shared list semantics


### Documentation

- refresh readme and fix docs lint


### Fixed

- *(hwpx)* bridge registry-local style ids


## [0.4.0](https://github.com/ai-screams/HwpForge/compare/v0.3.0...v0.4.0) - 2026-03-20

### Changed

- Promote the workspace release line to `0.4.0` for the breaking tab semantics contract added across `hwpforge-core` and `hwpforge-blueprint`.
- Preserve explicit tab definitions and paragraph tab references through the HWP5/HWPX conversion path.

### Migration

- Downstream code constructing `hwpforge_core::TabDef` with struct literals must initialize the new `stops` field.
- Downstream code constructing blueprint templates or paragraph shapes with struct literals must initialize the new tab-related fields.
- Consumers matching exhaustively on `hwpforge_blueprint::BlueprintErrorCode` should handle the new tab error variants.

## [0.3.0](https://github.com/ai-screams/HwpForge/compare/v0.2.1...v0.3.0) - 2026-03-19

### Changed

- Promote the workspace release line to `0.3.0` to reflect the breaking `ExportedSection` contract in the HWPX section editing workflow.
- Align the preserving section export/patch path across CLI and MCP, including explicit warnings and stricter section edit validation.

### Migration

- Any downstream Rust code constructing `hwpforge_smithy_hwpx::ExportedSection` via struct literals must add the `preservation` field.
- Section editing clients should refresh their `to-json --section` exports before patching; stale and legacy preservation metadata is rejected by design.

## [0.2.1](https://github.com/ai-screams/HwpForge/compare/v0.2.0...v0.2.1) - 2026-03-17

### Fixed

- *(docs)* unescape HTML entities in details/summary tags


## [0.2.0](https://github.com/ai-screams/HwpForge/compare/v0.1.5...v0.2.0) - 2026-03-17

### Changed

- Adopt the `hwpforge-core` v0.2.0 contract for richer table and image semantics across the umbrella crate feature surface.
- Align workspace crate versions on the `0.2.0` release line.

### Migration

- Downstream code should stop constructing `Table`, `TableRow`, `TableCell`, and `Image` with struct literals and move to constructors/builders.
- Consumers that inspect validation codes should handle `CoreErrorCode::NonLeadingTableHeaderRow`.

## [0.1.5](https://github.com/ai-screams/HwpForge/compare/v0.1.4...v0.1.5) - 2026-03-10

### Fixed

- *(dist)* improve user experience for npm installation


## [0.1.3](https://github.com/ai-screams/HwpForge/compare/v0.1.2...v0.1.3) - 2026-03-09

### Added

- *(examples)* reorganize examples and add 16 HWPX showcase files


## [0.1.1](https://github.com/ai-screams/HwpForge/compare/v0.1.0...v0.1.1) - 2026-03-07

### Documentation

- *(readme)* add supported Hancom versions table and cargo install instructions

- update LICENSE-APACHE to full text and add README badges


### Fixed

- *(readme)* replace broken Buy Me a Coffee button with stable CDN image

- use absolute URLs for README images (crates.io compatibility)
