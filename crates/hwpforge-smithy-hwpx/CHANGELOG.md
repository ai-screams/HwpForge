# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.21.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.20.4...hwpforge-smithy-hwpx-v0.21.0) - 2027-01-02

### Added

- *(docx)* import Word documents as HWPX ([#421](https://github.com/ai-screams/HwpForge/pull/421))

- *(stamp)* stamp Hancom-saved documents by editing their source ([#419](https://github.com/ai-screams/HwpForge/pull/419))

- *(edit)* insert paragraphs next to content a round trip cannot keep ([#415](https://github.com/ai-screams/HwpForge/pull/415))

- *(md)* **BREAKING** carry full note content through the Markdown bridge ([#405](https://github.com/ai-screams/HwpForge/pull/405))

- *(hwpx)* **BREAKING** report why a source-preserving delete was refused ([#411](https://github.com/ai-screams/HwpForge/pull/411))

- *(core)* carry each object's stacking order through HWP5, HWPX and lossless Markdown ([#404](https://github.com/ai-screams/HwpForge/pull/404))

- *(hwpx)* warn when a picture reference resolves to no image on read ([#402](https://github.com/ai-screams/HwpForge/pull/402))

- *(core)* **BREAKING** carry each section's outline numbering selection ([#400](https://github.com/ai-screams/HwpForge/pull/400))


### Documentation

- state what the read projection leaves out and record HWP5 form objects ([#380](https://github.com/ai-screams/HwpForge/pull/380))


### Fixed

- *(hwpx)* stop inventing a font classification ([#420](https://github.com/ai-screams/HwpForge/pull/420))

- *(hwpx)* keep the stored placement of inline objects and write pictures the way Hancom does ([#403](https://github.com/ai-screams/HwpForge/pull/403))

- *(hwpx)* preserve legacy headers and reject lossy unversioned patches ([#392](https://github.com/ai-screams/HwpForge/pull/392))

- *(hwpx)* refuse a patch or fill whose header rewrite would drop unread content ([#389](https://github.com/ai-screams/HwpForge/pull/389))


### Added

- 가져온 비번호 영문 최소 줄 간격 중 자격 있는 문단을 측정 백분율로 근사하고 원래 최소 높이 소실과 글꼴 축소 시 간격도 줄어드는 편집 제약을 문단마다 알린다.

- 한글 자모 번호 표지의 명목 폭에 두 반 칸을 사용해 고정 칸의 폭과 미측정 경고를 바로잡는다.

- 글자 범위의 요청 글꼴을 한글의 언어별 글꼴 칸에 반영하고 같은 칸에 다른 글꼴이 필요하면 안전한 경계에서 텍스트를 나눈다. 나누면 글자 모양이 깨질 수 있는 경우 원래 글꼴을 유지하고 `CONTENT_LOST`(`font_split_unsafe`)를, 출력 칸이 확인되지 않아 교정하지 못한 경우 `CONTENT_LOST`(`font_slot_unverified`)를 위치마다 알린다. 링크·필드의 표시 글자는 하나의 글자 모양으로 표현할 수 있을 때만 교정한다.

- Eligible imported Latin paragraphs select measured vertical alignment to reduce baseline differences. Number markers use matching glyph offsets, and eligible oversized single-digit markers with one-em nominal width at output spacing below 100% are compressed while retaining their effective size and requested slot. Shared unsupported list definitions retain their existing projection. Unselected paragraphs retain their original formatting through separately derived output styles. Percentage-spacing and alignment eligibility now includes printable ASCII, LF, and Latin-1 letters in U+00C0–U+00D6, U+00D8–U+00F6, and U+00F8–U+00FF. Eligible numbered paragraphs use the same text fact when checking unused font slots, so paragraph-end replacement can also become eligible. Other character ranges retain their previous eligibility rules. Distinct source ascii/hAnsi fonts can use separate output character styles at safe boundaries; unsafe boundaries retain the existing Latin slot and report font_split_unsafe. The importer's script-format approximation warning remains. Eligible unnumbered imported Latin paragraphs with non-text content limited to leading block tables followed by non-whitespace text now receive supported spacing and alignment corrections. Measurements in Hancom show that the font and size of those table-carrying runs do not contribute to the text line's height or baseline.

- Explicit import-bridge encoding of WordCompatible documents replaces eligible oversized paragraph-end marks with the final text run's existing character shape in every emitted paragraph container. Empty or ambiguous endings and differences that do not require size replacement retain their source marks. Bulleted and outline paragraphs retain their source marks. An eligible numbered paragraph in the body or a table cell replaces its oversized end mark with the body character shape. Eligibility uses the assigned digit format and its single own-level reference, the original percentage of at least 100, an explicit marker character shape, and uniform measured body text. The rise supplied by the replaced mark is added to output space before, less the height Hancom adds for the marker itself at the output percentage. The Hancom line heights were measured with fonts shipped with Hancom on macOS; other font versions can give a different numbered-line height. EncodeWarning::ParagraphEndMarkReplaced { path, count } reports the loss of original output editing formatting. Latin percentage-spacing eligibility uses the emitted mark. Equal-size marks qualify when they use the body's Latin font family; smaller marks also qualify when their fonts and conservative layout attributes match the final nonempty text run, including bold or italic differences. Actual output changes suppress requested layout caches through the existing document-wide policy. Import state is not serialized and is ignored by base encoding.

- The import bridge projects eligible Word table-border space into output cell margins using the current table structure. Stroke thickness, table offsets, column widths and pagination policy are unchanged. Tables with nonzero cell spacing or cell-zone definitions retain their margins. Import state is not serialized, is absent after HWPX decoding, and is ignored by base encoding. Repeated encoding does not accumulate spacing.

- EncodeWarning::TableBorderSpaceApproximated { path, reason, count } reports retained table margins or projection with an unmeasured uniform border width. It is a non-semantic warning grouped by reason per encode, with the first affected table location and the affected table count.

- 항목별 번호·글머리표 표현을 보존하기 위해 출력 정의를 나누면 `EncodeWarning::ListNumberingSplit`(`LIST_NUMBERING_SPLIT`)을 제공합니다. 현재 번호와 표현은 보존되므로 의미 손실로 분류하지 않습니다.

- 디코드가 `header.xml`의 `compatibleDocument`에서 조판 프로필을 읽어 `Document::layout_profile()`에 싣는다. 원본이 없는 `WordCompatible` 문서에는 Word 호환 플래그 묶음을 쓴다.

- Blueprint 문단에 명시한 자동 간격을 출력 paraPr의 `autoSpacing`으로 쓴다. 지정하지 않은 문단은 원본 값과 요소 부재를 보존하거나 조판 프로필 기본값을 쓴다.

- 목록 anchor와 본문 거리·문자 모양을 번호 및 글머리 paraHead로 투영합니다. 새 생성은 정확히 보존할 수 있는 head 차이를 정의 분리로 표현하고 문단별 여백을 유지합니다. 원본 보존 편집과 미지원 자리·범위 밖 수준·0 시작·상한 초과 정의는 첫 사용처의 head와 상대 margin 이동을 유지하며 head나 상대 margin 이동이 실제로 다를 때만 `list_marker_conflict` 의미 손실을 보고합니다. 양수 intent, 실폭 Right/Center의 Left 근사 등 미측정 배치 진단은 유지합니다. Word 호환 자동 간격은 1/1이며 원본의 값과 요소 부재를 보존합니다.

### Changed

- Word 가져오기의 줄 높이·문단 끝 표시·번호 표식이 실제 배치된 글꼴을 읽는다. 측정된 보통체의 지원 글자와 기존 배치 조건을 만족할 때 적용하며, Cambria로 옮겨진 기호가 있는 줄의 줄 간격 값도 바뀔 수 있다.

- Word 가져오기 문단의 링크 표시 글자를 일반 글자와 같이 판정하여 기존 줄 간격·문단 끝·번호 표지 보정을 유지한다.

- 중간 수준을 건너뛰거나 깊은 수준에서 시작하는 번호 목록도 상위 사용 상태를 이어 정의를 나눕니다. 로마·라틴 번호와 복합 번호의 명목 폭을 참조 수준의 형식으로 계산하며, 긴 번호 글의 명목 폭도 칸 수에 비례해 계산합니다.

- 새 HWPX 생성은 최종 XML 문단 순서로 목록 표현을 배정하고 수준별 시작값을 이어 씁니다. 문단 모양과 정의 사본의 자동 간격·head 부가 정보를 보존합니다. 맑은 고딕 보통체의 측정 가능한 오른쪽 정렬 십진 번호는 칸을 넓힌 뒤 여백을 다시 계산합니다. 나뉜 번호 구간의 시작값은 고정되므로 앞 구간을 편집한 뒤 뒤 구간 번호를 확인해야 합니다.

- 프로필을 바꾸지 않고 다시 인코드하면 원본의 호환 설정을 그대로 쓴다. 요소가 없거나 일부 플래그만 있는 원본도 그 상태로 남으므로, 기존 재인코드 결과와 출력 바이트가 달라질 수 있다.
- 원본을 보존하는 편집(`HwpxEncoder::encode_with_base`, `from-json --base`, 스탬핑, 구조 편집)이 base와 조판 프로필이 다른 문서를 거부한다. 오류는 기존 `InvalidStructure`(`/layout_profile`) 또는 `NotRoundTripSafe`(`diff_path`가 `/layout_profile`)다. base 없이 인코드할 때 디코드한 문서의 프로필을 바꾸면 줄 조판 캐시를 쓰지 않는다.
- `patch`·`fill`·`set-cell`이 줄 조판 캐시를 남길 때 쓰는 한 줄 폭 입증을 `Hancom` 프로필이면서 호환 설정이 한컴 표준인 문서로 제한한다. Word 호환 문서와 호환 설정이 표준과 다른 문서는 이 입증으로 캐시를 남기지 않는다.

### Fixed

- 하이퍼링크 주소의 `mailto:`를 대소문자 구분 없이 이메일 종류로 쓴다. `MAILTO:` 주소는 그동안 웹 주소 종류로 나갔다. 주소 글자는 그대로 둔다.

- Improve percentage spacing for eligible imported unnumbered mixed text using measured regular fonts and bounded output widths. Explicit line fragments must require the same ratio; BASELINE alignment is retained. Omitted source width or layout effects can leave different line counts that this correction does not restore. Height changes across fragments add together, baseline and pagination differences can remain, and editing text, fonts or cell widths can invalidate eligibility.

- 가져온 번호 없는 auto 문단 중 원래 배수가 100% 이상이고 같은 측정 Latin 글꼴의 보통체 크기만 섞인 일부 문단의 백분율 줄 간격을 보정하고 BASELINE 정렬을 유지한다.

- 공개 registry bridge로 문서 참조를 다시 매길 때 메모 표시 대상 run과 글자겹침 참조도 store 번호로 바꾼다. 글자겹침에 store 번호를 직접 넣던 호출자는 registry 번호를 넣어야 하며, 출력 대상의 번호가 registry 범위를 벗어나면 기존 `IndexOutOfBounds`로 거부한다.

- import bridge에서 base 없이 직접 인코드하는 WordCompatible 본문·표 칸의 Cambria·Calibri Percentage 줄 간격을 비례 보정한다. 대상은 한 Latin 글꼴·한 크기의 ASCII 인쇄 문자와 줄바꿈이며 en dash·굽은 따옴표는 제외한다. 같은 글꼴이 높이를 정하는 빈 문단과 빈 줄(줄바꿈으로 끝나는 문단, 이어진 줄바꿈)도 보정한다. 자격은 실제 출력 끝 표시로 판단하며 같은 크기 끝 표시는 본문과 Latin 글꼴이 같으면 보정을 막지 않는다. 작은 끝 표시는 마지막 비빈 본문 run과 전 언어 칸 글꼴·보수 배치 속성이 같으면 굵게·기울임 차이와 관계없이 보정을 막지 않는다. 마지막 줄이 빈 줄이면 끝 표시는 본문과 Latin 글꼴이 같으면 크기와 관계없이 보정을 막지 않는다. 글머리표·개요 문단은 끝 표시 원본을 유지한다. 가져온 백분율 줄 간격의 영문 보정은 본문과 표 칸의 자격 있는 숫자 번호 문단에도 적용한다. 본문은 한 측정 Latin 글꼴·한 크기의 인쇄 가능한 ASCII와 줄바꿈으로 이루어져야 하며, 번호 문단은 글자가 있고 마지막 줄이 비어 있지 않아야 한다. 실제 배정된 숫자 표지의 자기 수준 참조와 명시된 보통체 표지 배치 요청을 확인하며, 원본 백분율이 100 이상인 문단에서 출력 끝 표시·백분율·앞 간격 가산을 함께 결정한다. 표지 배치 요청이 없는 번호 문단은 이 보정에서 제외한다. 끝 표시를 치환할 때는 출력 백분율을 적용한 번호 상자 성장분을 가산에서 빼고, 가산을 표현할 수 없으면 치환과 백분율 보정을 함께 취소한다. 보정은 측정한 macOS 한컴 글꼴 판을 기준으로 하며 다른 글꼴 판에서는 Word보다 좁아질 수 있다. 큰 번호 상자가 우세한 항목의 국소 기준선 차이는 남을 수 있고, 끝 표시 치환이 없는 큰 표지에는 항목마다 반복되는 진행 차이가 남을 수 있다. 빈 번호 문단·줄바꿈만 있는 번호 문단·빈 마지막 줄의 번호 문단, 글머리표·개요·atLeast·exact·ASCII 밖 글자의 기존 동작은 유지한다. 원래 배수 상태는 JSON으로 전달하지 않고 base 인코드에서 무시하므로 재인코드·편집은 출력 간격을 유지한다. 보정 때문에 요청된 줄 캐시를 억제하면 기존 캐시 폐기 경고로 보고한다. 이 백분율 줄 간격 보정은 macOS 한컴에서 측정한 글꼴 판에 맞춘 값이며, 다른 글꼴 판에서는 줄 간격이 Word보다 좁아질 수 있다. 보정한 빈 문단에 나중에 한글을 입력하면 그 줄도 Word보다 좁아질 수 있다.

## [0.20.4](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.20.3...hwpforge-smithy-hwpx-v0.20.4) - 2026-12-03

한컴이 저장한 HWPX의 글자 선 모양과 줄 번호 값을 한컴이 그리는 모양·저장하는 값에 맞춰 읽고 쓰는 릴리스다. 새 공개 API는 없고, 기존 디코더 경고를 한 자리에서 새로 낸다.

### Added

- HWPX 이중 물결 밑줄 `DOUBLEWAVE`를 `UnderlineShape::DoubleWave`로 읽고, 쓸 때도 `DOUBLEWAVE`로 쓴다. 0.20.3은 이 철자를 실선(`Solid`)으로 읽었다. 취소선의 이중 물결은 한컴 저장본에서 확인하지 못해 더하지 않았다 ([#373](https://github.com/ai-screams/HwpForge/pull/373))

### Changed

- 글자 밑줄·취소선의 HWPX `DOT`을 `Dash`로, `DASH`를 `Dot`으로 읽고, 쓸 때도 `Dash`는 `DOT`, `Dot`은 `DASH`로 쓴다. 한컴은 `DOT`을 긴 파선으로, `DASH`를 짧은 점선으로 그리므로 이제 공유 값이 이름대로 그려진다. 0.20.3은 철자 이름대로 대응해, 한컴 HWPX를 읽은 값이 그려진 모양과 반대였다. 테두리·탭 채움선·도형 선의 대응은 그대로다 ([#373](https://github.com/ai-screams/HwpForge/pull/373))

### Fixed

- 세 겹 밑줄·취소선의 한컴 철자 `SLIM_THICK_SLIM`을 `ThickSlimThick`으로 읽고, 쓸 때도 이 철자를 쓴다. 0.20.3은 이 철자의 밑줄을 실선, 취소선을 없음으로 읽었고, `ThickSlimThick`을 한컴이 쓰지 않는 `THICK_SLIM_THICK`으로 썼다. `THICK_SLIM_THICK` 입력도 계속 받는다 ([#373](https://github.com/ai-screams/HwpForge/pull/373))
- 줄 번호 `hp:lineNumberShape@restartType`이 `u8`로 읽히는 숫자면 그 값대로 읽어 다시 쓴다. 한컴은 1(쪽마다)·2(구역마다)·3(앞 번호에 이어서)을 숫자로 쓰는데, 0.20.3은 1·2가 아닌 숫자를 0으로 읽었다. 원문 문자열은 보존하지 않으므로 `+3`·`007`은 `3`·`7`로 쓴다. `PAGE`·`SECTION`·`CONTINUOUS` 이름은 전과 같이 1·2·0으로 읽는다 ([#373](https://github.com/ai-screams/HwpForge/pull/373))
- 비어 있지 않은 `restartType`이 위 이름도 `u8` 숫자도 아니면 전처럼 0으로 읽되 `DecodeWarning::UnknownEnumValue`(`attribute` = `hp:lineNumberShape@restartType`)를 낸다. 0.20.3은 경고 없이 0으로 바꿨다. 속성이 없거나 비어 있으면 경고 없이 0이다 ([#373](https://github.com/ai-screams/HwpForge/pull/373))

### 업그레이드 주의

- 한컴 HWPX를 읽은 글자 모양의 `underline_shape`·`strikeout_shape`에서 `Dash`·`Dot`이 0.20.3과 반대로 나온다. 밑줄 `type="NONE"`인 글자 모양에 저장된 모양도 같다. 이전 대응에 맞춰 값을 반대로 넣던 코드는 그 보정을 빼야 한다. 0.20.3 이하가 쓴 HWPX의 `shape="DASH"`는 이제 `Dot`으로 읽힌다.
- 0.20.3 이하의 디코더는 `DOUBLEWAVE`를 실선으로 읽는다.
- 같은 입력이라도 `header.xml`의 글자 선 철자와 구역 XML의 `restartType`이 달라질 수 있으므로, 출력 바이트를 고정한 시험은 갱신해야 한다.


## [0.20.3](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.20.2...hwpforge-smithy-hwpx-v0.20.3) - 2026-12-01

`HwpxStyleStore::from_registry`가 레지스트리의 본문 글꼴과 다음 스타일을 따르는 릴리스다. 새 공개 API와 새 오류 종류는 없다.

### Fixed

- 레지스트리가 본문 스타일을 알려 주면(`StyleRegistry::body_style()`), 한컴 기본 스타일(바탕글·본문·개요·각주·미주 등)이 쓰는 기본 글자 모양 0·3이 본문 스타일과 같은 글꼴 칸을 쓴다. 0.20.2는 글꼴이 둘 이상인 레지스트리에서 이 자리에 칸 1을 썼다. 기본 템플릿의 Markdown 출력에서는 칸 1이 코드용 D2Coding이라, 한컴에서 새로 쓴 문단과 새로 넣은 각주가 D2Coding으로 보였다. 본문 표시가 없으면 이 글꼴 칸은 전과 같다 ([#367](https://github.com/ai-screams/HwpForge/pull/367))
- 레지스트리에 등록된 스타일의 `nextStyleIDRef`에 레지스트리의 다음 스타일 위치를 쓰고, 다음 스타일이 없으면 그 스타일 자신을 쓴다. 0.20.2는 모두 0(바탕글)이었다. 이 변경은 본문 표시가 없는 레지스트리에도 적용되고, 스타일을 등록하지 않는 프리셋 store의 출력은 그대로다. 한컴은 문단 끝에서 Enter를 칠 때 이 값으로 새 문단의 스타일을 정한다. 문단 가운데에서 나눌 때는 원래 스타일이 앞뒤에 그대로 남는다 ([#367](https://github.com/ai-screams/HwpForge/pull/367))
- `body_style`·`next_style`이 레지스트리에 없는 스타일을 가리키면 기존 오류로 거부한다. 0.20.2가 만든 JSON에는 이 두 칸이 없고, 두 칸이 없는 입력에는 이 검사가 적용되지 않는다. 0.20.2는 이 이름의 칸이 있어도 무시했다 ([#367](https://github.com/ai-screams/HwpForge/pull/367))

## [0.20.2](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.20.1...hwpforge-smithy-hwpx-v0.20.2) - 2026-11-23

한컴오피스가 저장한 HWPX의 원문 보존 `delete-para`가 옛 한컴의 header 꼴을 받는 릴리스다. 새 공개 API, 오류, 경고는 없다.

### Added

- 원문 보존 삭제가 `header.xml`이 아래 세 꼴로만 인코더 꼴과 다른 문서를 받는다. 문단 여백과 줄 간격이 둘 다 `hp:switch` 없이 직접 있는 문단 모양, `hp:switch` 없이 직접 있는 탭 항목, 위치 0인 탭에서 default 항목의 단위가 `CHAR`인 꼴이다. 다른 삭제 검사를 모두 통과해야 하고, 출력의 `header.xml`은 입력 바이트 그대로다. 정의 번호를 다시 매겨야 하는 문서, 문단 치수 출력 검증에 실패하는 문서, 그 밖의 차이가 있는 문서는 전처럼 처음의 admission 오류로 거부한다. 일반 삭제, `insert-para`, `set-cell`, `patch` 등 다른 경로의 header 판정은 바뀌지 않는다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#359](https://github.com/ai-screams/HwpForge/pull/359))

### Fixed

- 예제 `tab_edge_cases`와 `text_direction_and_dropcap`이 정의되지 않은 탭·테두리 번호를 참조해 실행 중 panic하던 문제를 고쳤다. 기본 정의를 먼저 넣는다 ([#361](https://github.com/ai-screams/HwpForge/pull/361))
- 예제 `hwpx_json_roundtrip`이 없어진 입력 경로 때문에 panic하던 문제를 고쳤다. 저장소 체크아웃의 쇼케이스 파일을 읽고 실행한 폴더의 `temp/hwpx_json_roundtrip/`에 쓴다 ([#362](https://github.com/ai-screams/HwpForge/pull/362))

### 업그레이드 주의

- 위 세 꼴 때문에 0.20.1이 거부하던 `delete-para` 요청이 성공할 수 있다. 이때도 입력을 읽으며 나온 `PARAGRAPH_MEASURE_NORMALIZED` 경고는 그대로 돌려주지만, header는 다시 쓰지 않는다.

## [0.20.1](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.20.0...hwpforge-smithy-hwpx-v0.20.1) - 2026-11-16

한컴오피스가 저장한 HWPX의 `delete-para`와 `set-cell`을 원문 XML을 그대로 두는 방식으로 열고, 줄 조판 캐시를 남기는 범위를 바로잡은 릴리스다. 새로 거부되는 입력과 달라지는 출력은 "업그레이드 주의"에 모았다.

### Added

- `delete-para`가 한컴이 저장한 HWPX를 지운다. 문서를 다시 인코드하면 원본과 같아지는지 보는 admission 검사의 비교나 ZIP 항목 이월 단계에서 떨어진 삭제 요청은 이제 한 번 더 원문 보존 삭제로 처리한다. 원본 section XML에서 지울 문단의 바이트만 잘라 내고, 남는 문단의 줄 조판 캐시·표 저장 높이·문단 id와 `header.xml`을 포함한 나머지 항목은 원문 그대로 둔다. 기존 미리보기가 있으면 그 항목과 연결을 지우고 `PREVIEW_REMOVED` 경고를 낸다. 검증하지 못하는 요청은 처음 받은 admission 오류 그대로 거부하고 출력을 만들지 않는다. 새 공개 API, 오류, 경고는 없다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#343](https://github.com/ai-screams/HwpForge/pull/343), [#355](https://github.com/ai-screams/HwpForge/pull/355))
- 원문 보존 삭제가 받는 요청은 한 번에 문단 하나이고, 그 문단은 section 바로 아래의 평문 또는 빈 문단이다. 지울 문단 안에는 문단·run·글자·줄 캐시 요소만 있어야 하고 속성도 해석할 수 있는 것만 허용한다. 표, 그림, 각주, 필드, 책갈피, 모르는 요소·속성, 다른 namespace가 섞인 문단과 개요·번호·글머리표 문단(직접 지정한 문단 모양과 스타일의 문단 모양 모두 해당)은 거부한다. 문단 id를 가리키는 참조가 있는 문서도 이전처럼 거부한다. `header.xml`의 문단·탭 정의를 다시 써야 하는 문서도 거부한다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#343](https://github.com/ai-screams/HwpForge/pull/343), [#355](https://github.com/ai-screams/HwpForge/pull/355))
- 입력을 읽을 때 `CONTENT_LOST` 손실이 나온 한컴 문서도, 손실이 원문 XML에 그대로 남고 삭제 판정에 쓰이지 않음을 증명할 수 있는 종류에서는 삭제를 허용한다. 글자 모양의 언어별 장평·자간·상대 크기·위치 값, 도형·그림의 그리기 크기, 묶음 그림의 테두리·효과(회전·뒤집기는 계속 거부), 인라인 글자 스타일, 읽기 순서 손실(header의 `linear="no"`, 한컴이 spine에 넣는 `Scripts/headerScripts.js`·`Scripts/sourceScripts.js` 항목, section이 하나뿐인 문서의 그 section `linear="no"`), 손실이 있는 구역을 편집하지 않고 지울 문단이 모두 평문일 때 다른 구역이 고른 개요 번호 모양(`outlineShapeIDRef` 2 이상)이다. 경고마다 원인이 정확히 하나 대응해야 하고, 그 밖의 손실이 하나라도 있으면 거부한다. 성공한 삭제는 입력 디코드 경고를 원래 순서와 횟수 그대로 돌려준다. 공개 decode 결과와 경고는 바뀌지 않는다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#345](https://github.com/ai-screams/HwpForge/pull/345), [#349](https://github.com/ai-screams/HwpForge/pull/349), [#350](https://github.com/ai-screams/HwpForge/pull/350), [#351](https://github.com/ai-screams/HwpForge/pull/351))
- 지운 문단 뒤에서 낡을 수 있는 저장값은 삭제마다 판정한다. 편집하는 구역의 XML과 모든 바탕쪽 XML에서 남는 줄의 폭이 문단의 세로 위치에 따라 달라질 수 있으면 거부한다. 해당하는 경우는 옆으로 글이 흐르는 개체(`textWrap`이 `SQUARE`·`TIGHT`·`THROUGH`이고 `hp:pos`가 정확히 하나이며 `treatAsChar`가 `1`인 개체는 제외), 배치를 확인할 수 없는 개체(감싸기 개체가 올 수 있는 자리의 모르는 요소, `hp:pos`가 둘 이상, 감싸기 값이 없거나 알 수 없음, 글맵시·OLE·동영상·양식 컨트롤), 다단과 세로쓰기 구역 본문, `secPr`·`pagePr`가 정확히 하나가 아닌 구역이다. 쪽 번호 표시(`PAGE`, `TOTAL_PAGE`)와 표시 글자가 있는 쪽 번호 상호 참조도 거부하고, 등록된 구역의 꼬리말에 직접 있는 `PAGE` 중 기존 형식 검사와 쪽 번호 재시작 검사를 통과하는 것만 허용한다. 머리말의 `PAGE`, 꼬리말의 `TOTAL_PAGE`, 꼬리말 표 칸 안의 `PAGE`는 거부한다. 이 배치 검사가 읽는 XML 한 part에 namespace 선언이 64개를 넘거나 열린 요소가 디코더의 재귀 상한보다 깊어도 거부한다. 표 모양은 거부 사유가 아니다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#341](https://github.com/ai-screams/HwpForge/pull/341), [#355](https://github.com/ai-screams/HwpForge/pull/355))
- 위 거부 조건을 모두 지나 성공한 삭제는 출력이 원본 section XML에서 대상 문단 바이트만 뺀 것이다. 그 밖에는 기존 미리보기 항목과 그 연결만 지우며, 연결이 있는 곳에 따라 `META-INF/container.xml`과 `Contents/content.hpf`가 바뀐다. macOS 한컴오피스에서 같은 문단을 직접 지운 결과와 쪽마다 PDF로 대조했을 때, 확인한 문서에서는 손대지 않은 문단의 줄 나눔이 같았다. Windows 한컴오피스의 표시와 확인하지 않은 문서의 모든 조판 조합은 확인하지 않았다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#355](https://github.com/ai-screams/HwpForge/pull/355))
- `set-cell`이 한컴이 저장한 HWPX의 표 칸을 원문 XML 그대로 고친다. 요청한 칸이 모두 본문에 바로 놓인 표의 한 문단·한 Text run 칸(빈 run 포함)이고 원문 위치와 글자 치환을 검증할 수 있으면 그 run의 글자만 바꾸고, 문단·표 속성과 모델이 담지 않는 원문은 그대로 둔다. 같은 편집을 `to-json --section`과 `patch`로 한 결과와 바이트까지 같다. 글자 정리와 줄바꿈 정규화 뒤 값이 같으면 원본을 그대로 돌려주고, 값이 바뀌었고 기존 미리보기가 있으면 미리보기를 지우고 `PREVIEW_REMOVED`를 낸다. 입력 디코드 경고와 함께 성공한다. 칸 하나라도 범위 밖(여러 문단·여러 run·중첩 표·머리말·각주·글상자 안 표 등)이거나, 원문 위치·치환을 검증하지 못하거나, `header.xml`을 다시 써야 하는 문서이면 요청 전체를 기존 재인코드 경로로 처리하고 그 경로의 거부 규칙을 따른다. 공개 시그니처와 요청·결과 JSON은 바뀌지 않는다 ([#337](https://github.com/ai-screams/HwpForge/issues/337), [#354](https://github.com/ai-screams/HwpForge/pull/354))

### Changed

- 원문 보존 삭제 코드의 큰 파일과 함수를 나눴다. 구조 편집기·원문 보존 셀 편집의 인라인 시험을 별도 파일로 옮기고 보존 손실 시험 파일을 주제별로 나눴으며, 삭제 범위의 허용 규칙과 파생 값 읽기를 이름 있는 단계 함수로 뽑았다. 동작·출력·공개 API는 바뀌지 않는다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#356](https://github.com/ai-screams/HwpForge/pull/356))

- 도형 행렬 계수, 정수 회전각, 글맵시 점, 채우기 표기, 각주·미주 구조 같은 HWPX wire 값을 인코더 안의 한 곳으로 모았다. 레포 예제가 만드는 HWPX 바이트는 바뀌지 않고 공개 API도 바뀌지 않는다 ([#280](https://github.com/ai-screams/HwpForge/issues/280), [#334](https://github.com/ai-screams/HwpForge/pull/334))

### Fixed

- 구역 순서(`content.hpf` spine)가 파일 이름 순서와 다른 HWPX를 `set-cell`이나 `stamp`로 고칠 때, 편집하지 않은 구역의 줄 조판 캐시가 사라지던 문제를 고쳤다. 캐시를 옮길 때 원본 구역을 출력 파일 이름으로 찾던 것을 읽기 순서의 같은 번호 구역으로 찾는다. 구역 순서와 파일 이름 순서가 같은 문서의 동작은 바뀌지 않는다. 출력 구역에 대응하는 원본 구역이 없으면 같은 이름의 원본 캐시를 대신 쓰지 않고 캐시 운반을 건너뛴다 ([#340](https://github.com/ai-screams/HwpForge/issues/340), [#342](https://github.com/ai-screams/HwpForge/pull/342))
- 한 줄 편집으로 줄 조판 캐시를 남기는 판정이 글꼴을 보지 않고 글자 폭을 추정하던 문제를 고쳤다. `set-cell`·`fill`·보존 `patch`는 원본 `hh:font`의 이름과 형식이 정확히 `맑은 고딕`/`TTF` 또는 `돋움체`/`TTF`이고, 글자 모양의 일곱 언어 슬롯이 모두 그 같은 글꼴을 가리키며, 그 글꼴에 대체 글꼴(`substFont`)이나 내장(`isEmbedded`) 표시가 없을 때만 한 줄 판정을 통과시킨다. 나머지는 캐시를 지우는 기존 경로로 가고 편집 결과, 글자, 경고, 실패 계약은 바뀌지 않는다. 글꼴 검사를 건너뛰던 보존 `patch`·`fill` 경로도 막았다. 보장 범위는 측정한 글꼴 기준이며 런타임에 글꼴 파일을 읽지 않는다 ([#339](https://github.com/ai-screams/HwpForge/issues/339), [#344](https://github.com/ai-screams/HwpForge/pull/344))
- `fill`과 보존 `patch`가 편집 전후 모두 한 줄임이 입증된 문단의 줄 조판 캐시를 남기는 범위를 본문 표 안의 한 단계 중첩 표 칸까지 넓혔다. 기존의 한 줄 입증, 글꼴·글자 모양 검사, 구역 검사는 그대로 통과해야 한다. 글상자·각주·미주·머리말·꼬리말 안의 표와 세 단계 이상의 중첩은 전처럼 캐시를 지운다 ([#338](https://github.com/ai-screams/HwpForge/issues/338), [#352](https://github.com/ai-screams/HwpForge/pull/352))

### 업그레이드 주의

- 한컴이 저장한 HWPX의 `delete-para`가 위 조건에서 성공한다. 이전 버전이 거부하던 요청이 열리는 변화이고, 0.20.0에서 성공하던 삭제(admission을 통과하는 문서)의 출력은 바이트까지 같다. 한컴 저장 문서의 `insert-para`는 전처럼 거부한다.
- 원문 보존 삭제는 기존 미리보기가 있으면 지우고 `PREVIEW_REMOVED`를 낸다. 한컴에서 다시 저장하면 미리보기가 새로 만들어진다.
- 원문 보존 삭제로 처리되지 않는 삭제(위 거부 조건)는 admission 오류가 이전과 같다.
- 한컴이 저장한 문서에서 주소가 틀린 `set-cell`은 전에는 `INPUT_NOT_ROUNDTRIP_SAFE` 등으로 거부했고, 이제 `CELL_NOT_FOUND`(후보 라벨 포함) 같은 주소 오류를 돌려준다.
- `set-cell`이 원문 보존으로 처리되는 요청은 칸 문단의 속성이 원본대로 남는다. 범위 밖 칸과 함께 요청하면 전처럼 새 문단으로 초기화한다.
- `set-cell`·`fill`·보존 `patch`는 허용 글꼴(`맑은 고딕`·`돋움체` TTF) 밖의 글꼴을 쓰는 문단을 한 줄 편집한 뒤 줄 조판 캐시를 남기지 않는다. 한컴이 그 문단을 다시 조판한다. 이전에는 고정 가중치 추정이 통과하면 남았다.
- 구역 읽기 순서가 파일 이름 순서와 다른 문서의 `set-cell`·`stamp`와, 본문 표 안 한 단계 중첩 표 칸의 한 줄로 입증된 `fill`·보존 `patch`는 전에 지우던 줄 조판 캐시를 남긴다.
- `set-cell`이 원문 보존으로 처리되면 재인코드 경로에서 나오던 `LAYOUT_CACHE_DROPPED` 경고가 나오지 않을 수 있다.

## [0.20.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.19.1...hwpforge-smithy-hwpx-v0.20.0) - 2026-11-07

HWPX 편집 경로(`patch`, `fill`, `set-cell`, `stamp`, `insert-para`, `delete-para`, `restyle`)가 문서를 더 보수적으로 다루도록 고친 릴리스다. 출력·캐시·경고의 변화와 새로 거부되는 입력은 아래와 "업그레이드 주의"에 모았다.

### Added

- 문서 전체를 다시 인코드하지 않는 보존 `patch`·`fill`이 내용을 실제로 바꾸면, 한컴 미리보기(`Preview/PrvText.txt`, `Preview/PrvImage.png`)와 `META-INF/container.xml`의 미리보기 줄을 지우고 의미 손실이 아닌 경고 `PREVIEW_REMOVED`를 문서당 한 번 낸다. 낡은 미리보기가 문서에 없는 내용을 보여 주는 일을 막는다. 이 처리는 내용 변경과 기존 미리보기가 함께 있을 때만 적용된다. 고쳐야 하는 설명 파일이 UTF-16이거나, 미리보기 구성·참조·설명 파일 값을 안전하게 해석하고 지울 수 없으면 결과 없이 거부한다. `header.xml` 정규화 등으로 `patch`가 문서 전체를 다시 인코드하는 경우는 이 처리를 거치지 않는다. ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#333](https://github.com/ai-screams/HwpForge/pull/333))

- 공개 API: `EncodeWarning::PreviewRemoved { parts }`(`EncodeWarning`은 `#[non_exhaustive]`), `HwpxStructuralEditor::delete_paragraphs_with_codec_diagnostics`(insert 에 있던 codec 진단 메서드의 delete 짝) ([#333](https://github.com/ai-screams/HwpForge/pull/333))

### Fixed

- 서명(`META-INF/signatures*.xml`, XML 서명 선언)이나 암호화(`encryption.xml`, 암호화 선언, ZIP 암호화 플래그) 표지가 있는 패키지는 편집 진입점이 거부한다. 빈 구조 편집 요청은 전처럼 원본을 돌려준다. 전에는 서명이 원문과 맞지 않거나 암호화가 빠진 출력을 성공으로 돌려줬다. 오류는 기존 `InvalidStructure`이고 ops와 바인딩에서는 `DECODE_FAILED`로 보고된다. `restyle`, `HwpxEncoder::encode_with_base`, `from-json --base`도 같다. 읽기·검사·내보내기는 그대로다. 판정을 위해 `HwpxEditBase::read`와 이를 쓰는 편집은 디코더가 쓰지 않는 ZIP 항목까지 크기 제한 안에서 읽는다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#330](https://github.com/ai-screams/HwpForge/pull/330))
- `insert-para`·`delete-para`가 치환 범위의 겹침을 검사하고, 출력 section이 계획한 치환 밖에서 원본과 같은지 확인한다. 지운 문단 안의 표·필드·책갈피를 남은 참조(상호참조, 하이퍼링크 등)가 가리키거나 문단 id를 가리키는 참조(개요 상호참조, 개요 하이퍼링크 등)가 있으면 거부한다. 해석할 수 없는 참조·필드 표현도 거부하고, 참조 검사 대상 XML이 검사 조건이나 깊이 한도를 넘어도 거부한다. 지금 성공하는 생성 문서 편집의 출력은 바이트까지 같다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#331](https://github.com/ai-screams/HwpForge/pull/331))
- 편집이 선언한 패키지 항목만 바꿨는지 출력 쪽에서 검사한다. 전에는 입력 항목의 이름이 출력에 있는지만 봐서 같은 이름의 이미지나 RDF 내용이 바뀌어도 통과했다. 편집 결과로 ZIP을 다시 쓸 때 `mimetype`을 형식에 맞게 압축 없이 저장한다. 내용이 같아 원본 bytes를 돌려주는 경우에는 원래 압축 상태가 남는다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#318](https://github.com/ai-screams/HwpForge/pull/318))
- `fill`·보존 `patch`가 줄 조판 캐시(`<hp:linesegarray>`)를 남기는 범위를 넓혔다. 한컴은 저장된 줄 나눔을 따르므로, 편집하지 않은 문단의 줄바꿈이 원본과 달라지는 일이 줄어든다. 모두 구역 검사를 통과하고 다른 제거 원인이 없을 때만 적용된다.
  - 뒤 문단: 한 줄로 입증되지 않은 본문 편집 뒤에서도 글자와 누름틀만 있는 문단은 캐시를 남긴다. 개체, 누름틀이 아닌 필드, 쪽 번호가 있는 첫 문단부터는 전처럼 지운다 ([#311](https://github.com/ai-screams/HwpForge/issues/311), [#323](https://github.com/ai-screams/HwpForge/pull/323))
  - 편집한 본문 문단: 편집 전후 모두 한 줄임을 입증할 수 있으면 자기 캐시를 남긴다 ([#311](https://github.com/ai-screams/HwpForge/issues/311), [#326](https://github.com/ai-screams/HwpForge/pull/326))
  - 본문 문단이나 본문에 바로 놓인 표의 칸 문단을 편집한 경우, 편집 전후 모두 한 줄임이 입증되면 뒤 표·필드를 포함해 캐시 제거를 시작하지 않는다 ([#311](https://github.com/ai-screams/HwpForge/issues/311), [#328](https://github.com/ai-screams/HwpForge/pull/328))
- 한 줄 입증이 원문의 문단·글자 참조, 글자 높이와 위치, 줄 격자, namespace 별칭을 함께 확인한다. 원문 증거가 디코드 결과와 어긋나는 입력은 캐시를 남기지 않는다. `set-cell`은 입증 조건이 강해져, 글자 효과·커닝·강조점·글꼴 공백 설정이 있거나 언어별 글꼴이 다른 칸에서는 전에 남기던 캐시를 지울 수 있다 ([#143](https://github.com/ai-screams/HwpForge/issues/143), [#326](https://github.com/ai-screams/HwpForge/pull/326), [#329](https://github.com/ai-screams/HwpForge/pull/329))

### Documentation

- 편집 기반 오류의 rustdoc 링크 경로를 고쳤다 ([#332](https://github.com/ai-screams/HwpForge/pull/332))

### 업그레이드 주의

- 서명·암호화 표지가 있는 HWPX의 편집, `restyle`, `from-json --base`는 이제 거부된다. 이전에 성공하던 호출이 `DECODE_FAILED`로 바뀐다.
- 편집 입구가 쓰지 않는 ZIP 항목까지 읽으므로, 보호 표지가 없어도 그런 항목이 손상됐거나 크기 제한을 넘으면 거부될 수 있다.
- 문단 id 참조, 지운 내용을 가리키는 참조, 해석할 수 없는 참조·필드 표현이 있거나 참조 검사 대상 XML이 깊이 한도를 넘는 문서의 `insert-para`·`delete-para`는 이제 거부된다.
- 미리보기가 있는 문서에 내용을 바꾸는 보존 `patch`·`fill`을 하면 출력에서 미리보기 항목이 빠지고 `PREVIEW_REMOVED` 경고가 나온다. 한컴은 미리보기 없는 파일을 정상으로 열고 다시 저장하면 새로 만든다. 고쳐야 하는 설명 파일이 UTF-16이거나 미리보기를 안전하게 지울 수 없는 문서는 거부된다.
- 두 차트를 이름 순서와 다르게 참조하는 문서의 재인코드 편집은 이제 거부된다.
- 편집 결과로 ZIP을 다시 쓸 때는 압축된 `mimetype`을 압축 없이 저장한다. 내용이 같아 원본 bytes를 돌려주면 원래 압축 상태가 남는다.
- `set-cell`은 위 조건의 칸에서 전에 남기던 줄 조판 캐시를 지울 수 있다.

## [0.19.1](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.19.0...hwpforge-smithy-hwpx-v0.19.1) - 2026-11-03

### Fixed

- HWPX 본문 글자(`<hp:t>`) 안의 CR과 LF를 표기와 관계없이 각각 줄바꿈 하나로 읽는다. 날 바이트, 문자 참조(`&#13;`·`&#10;`), CDATA가 모두 같다. 줄 조판 캐시가 없는 문서에서 한컴(macOS 12.30)은 이런 CR과 LF를 각각 줄바꿈으로 보여 주고, 저장한 캐시에서도 각각 한 글자로 센다. 전에는 날 바이트 CRLF(`\r\n`)만 줄바꿈 하나로 접혀 한컴보다 줄이 하나 적었고, 연속 CR(`\r\r\n`)도 한 글자 적게 읽었다. 그 뒤의 캐시 좌표는 범위 안에서는 경고 없이 다른 글자를 가리켰고, 범위를 벗어나면 `LAYOUT_CACHE_DROPPED` 경고와 함께 버려졌다. 문단에 캐시가 있으면 한컴은 저장된 줄 나눔을 따르므로 표시가 다를 수 있다. 관찰한 한컴 저장본에서는 본문 CR이 지워져, 영향을 받는 것은 다른 도구가 만든 HWPX다. Core·`patch`·`fill` 값으로 준 CRLF를 한 조각 안에서 줄바꿈 하나로 쓰는 쓰기 규칙은 그대로다 ([#207](https://github.com/ai-screams/HwpForge/issues/207), [#316](https://github.com/ai-screams/HwpForge/pull/316))

### 업그레이드 주의

- 본문 날 CRLF는 디코드한 글과 `to-json` 결과에서 LF 둘이 된다. Markdown 출력(`to-md`, Python 포함)은 자리에 따라 빈 줄, 공백(styled 제목), `<br>` 둘(표 칸)로 나타난다. 그 글을 다시 인코드하면 `<hp:lineBreak/>` 둘로 쓰고, 보존 `patch`가 고치지 않은 슬롯은 원본 바이트를 유지한다.
- 그런 문서를 0.19.0 이하로 내보낸 section JSON(`to-json --section`)은 보존 메타데이터가 달라 `patch`가 재-export를 요구하며 거부한다. 0.19.1로 다시 내보낸 뒤 고친다.


## [0.19.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.18.0...hwpforge-smithy-hwpx-v0.19.0) - 2026-11-02

### Changed (BREAKING)

- 문단 스타일 참조(`StyleRef`)를 HWPX 스타일 저장소만 출력 번호로 바꾼다. 인코더가 한컴 기본 스타일 묶음(Classic 18개, Modern 22개, Latest 23개)을 먼저 깔고 레지스트리 항목이 놓인 위치를 기록하므로, 변환한 문서를 한컴에서 열면 문단이 `바탕글`·`개요 N` 대신 템플릿 스타일 이름(`body`, `heading1` 등)으로 보이고, 한컴에서 `heading1` 스타일을 고치면 H1 문단만 함께 바뀐다. 저장소에 `style_position`, `effective_style_position`, `style_ref_at`을 더한다. 디코드한 문서는 원래 header 순서(0번 스타일 포함)를 유지한다. ([#295](https://github.com/ai-screams/HwpForge/pull/295))
- JSON 교환 형식이 v3(`FORMAT_VERSION` 3)이다. 문단은 `style_ref`, 스타일 저장소는 `style_positions`를 쓴다. 새 진입점 `read_exchange`가 버전을 가려 v2 입력을 v3로 한 방향 이행해 읽고, `read_exchange_v2`는 호환용으로 남아 `read_exchange`를 부른다. 스타일 없이 내보낸 v3 문서(`to-json --no-styles`)를 다시 읽을 때 null이 아닌 스타일 참조는 거절하므로, 그 출력은 `from-json`으로 되돌아가지 않는다. 이행: 출력은 v3로 받고, 스타일이 필요하면 `--no-styles` 없이 내보낸다. ([#295](https://github.com/ai-screams/HwpForge/pull/295))
- 문단의 목록 정보를 `ParagraphListRef` 하나로 읽는다. HWPX의 heading 종류·정의 번호·수준을 형식 중립 참조로 되돌리는 역방향 변환을 더했고, 쓰기 쪽과 수준 검사를 공유한다. 알 수 없는 종류, 정의를 가리키지 않는 번호, 범위 밖 수준은 글머리표나 H6 제목으로 읽지 않고 본문으로 읽으며 `CONTENT_LOST`(`list_semantics`) 경고를 낸다. 이 경고가 있는 문서는 내용 손실을 거부하는 편집(`fill`, `set-cell` 등)이 거절하고, 레이아웃 편집은 줄 배치 캐시를 다시 계산한다. 한계: 원본의 알 수 없는 heading 종류는 보존하지 않으며 다시 쓰면 `NONE`이다. ([#301](https://github.com/ai-screams/HwpForge/pull/301))

### Changed

- 반복되는 HWPX wire 값(`dropcapstyle`, 필드 종류별 `fieldid`, 차트 계열 이름 형식, 개요 문단 모양 번호, 자리 표시 run 키)을 빌더마다 적던 것을 한 곳에서 정의한다. 출력 바이트와 공개 API는 그대로다. ([#292](https://github.com/ai-screams/HwpForge/pull/292))
- 실제 디코드 경로에서 한 번도 실행되지 않던 `MAX_STYLE_INDEX` 검사 네 곳을 지운다. 스타일 번호의 실제 상한은 헤더에 정의된 `charPr`·`paraPr` 개수이며, 이 개수 이상의 번호는 전과 같이 디코드가 실패한다. 동작은 바뀌지 않는다. ([#290](https://github.com/ai-screams/HwpForge/pull/290))

### Fixed

- `Contents/content.hpf` 메타데이터에서 값 하나가 65,536바이트를 넘거나 `<opf:meta>`의 `name`이 넘치면 제목·작성자를 포함한 메타데이터 전체가 경고 없이 기본값이 되던 것을 고친다. 이제 문제가 된 값 하나만 버리고 `CONTENT_LOST` 경고를 낸다. 값의 `&amp;`·`&#xAC00;` 같은 XML 참조는 원래 글자로 읽는다(전에는 `A &amp; B`가 `A  B`로 읽혔다). 이런 입력을 `stamp`·`restyle`이 손실로 보고 거부하므로, 전에 성공하던 입력이 거부될 수 있다. 깊이·요소 수·DTD·이름공간 거부는 전과 같이 파서 전체 오류다. ([#287](https://github.com/ai-screams/HwpForge/pull/287))
- 차트 파트의 값에 XML 참조가 있으면 값이 경고 없이 바뀌던 것을 고친다. 계열 이름 `R &amp; D`는 `D`로, 숫자 `1&#50;3`은 한 점 `123` 대신 `1`·`3` 두 점으로 읽혔고, CLI 경로 분석기의 텍스트 기록도 `A &amp; B`를 두 조각으로 남겼다. 값 하나의 경계 안에서 글자와 참조를 모은 뒤 한 번에 값을 정한다. 값의 앞뒤는 XML 공백(space·tab·CR·LF)만 자르므로 전각 공백은 내용으로 남는다. 정의되지 않은 엔티티(`&foo;`)가 든 차트는 다른 디코드 경로처럼 디코드 오류가 된다. ([#289](https://github.com/ai-screams/HwpForge/pull/289))
- Markdown에서 만든 번호·글머리표 항목의 이어지는 문단이 항목 글과 어긋나던 것을 고친다. 번호 정의 수준마다 표지 폭을 고정(`useInstWidth=0`에 `textOffset`을 형식에 맞춰 지정)해 표지에서 글까지가 글자 크기 10pt에서 20pt가 된다. 고정은 템플릿으로 만드는 스타일 저장소에만 적용하며 HWPX 디코드, HWP5 변환, 스타일 포함 JSON, 스탬프·편집 경로는 지나지 않는다. 한계: 20pt는 글자 크기 10pt인 기본 템플릿 기준이다. 그 수준의 번호 하나만 쓰고 표지가 2칸 안에 드는 형식만 고정하며, 나머지는 번호 값을 따르는 기존 머리로 둔다. ([#313](https://github.com/ai-screams/HwpForge/pull/313))
- `set-cell`로 표 칸을 고치면 같은 흐름의 뒤 문단이 줄 조판 캐시를 잃어, 한컴에서 편집하지 않은 문단의 줄바꿈이 원본과 달라지던 것을 고친다. 편집 뒤에도 한 줄임이 보수적으로 입증된 칸은 뒤 문단의 캐시를 유지한다. 입증하지 못한 값은 전과 같이 동작한다. 한계 1: 캐시 유지는 한 줄짜리 칸에만 적용한다. 한계 2: 폭 판정이 글꼴을 보지 않으므로, 측정한 상한보다 넓은 글꼴이나 측정하지 못한 글꼴을 칸 폭 가까이에서 쓰면 실제 줄 수와 유지한 캐시가 어긋나 뒤 문단과 겹칠 수 있다. 입력 문서의 줄 폭 값이 낡았어도 판정이 틀릴 수 있다. `fill`, `patch`, `insert-para`, `delete-para`와 줄 수가 바뀔 수 있는 값은 이 변경에 들어 있지 않다. ([#314](https://github.com/ai-screams/HwpForge/pull/314))

## [0.18.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.17.1...hwpforge-smithy-hwpx-v0.18.0) - 2026-10-25

### Changed (BREAKING)

- `CellEditError`·`StamperError`·`StructuralEditError`의 `Codec(String)`을 `Codec(CodecFailure)`로 바꾼다. stage·leaf code·detail을 보존하고 기존 Clone/Eq를 유지한다. 세 enum에 `Invariant { detail }`, 구조 편집에 `ProtectedFieldRange { section, index, detail }`를 추가한다.
- preserve-first patch 의 오류 타입 `PatchError` 를 새로 둔다. variant 는 `Codec(CodecFailure)`·`Rejected(HwpxError)`·`SectionOutOfRange`·`ProtectedFieldRange`·`Invariant` 이고 `#[non_exhaustive]` 다. `patch_section_preserving`·`patch_section_preserving_with_diagnostics`·`patch_section_preserving_with_codec_diagnostics`·`export_section_preservation` 의 오류 반환형이 `HwpxError` 에서 `PatchError` 로 바뀌고, `SectionWorkflowError::PreservingPatch` 는 `PatchError` 를 담는다. `Codec` 은 실패 단계(`CodecStage`)와 원래 오류의 코드·메시지만 담고 원래 오류의 source chain 은 담지 않는다.
- `FillError` 에 `Codec(CodecFailure)`·`Patch(PatchError)`·`Invariant { detail }` 을 더하고 `From<HwpxError> for FillError` 를 지운다. 입력 decode 실패는 `Codec`, 섹션 patch 실패는 `Patch`, 필드 목록 진단은 계속 `Workflow` 다. `FillError` 는 계속 exhaustive 다.

- 본문의 CR(`\r`)을 줄바꿈으로 다룬다. 한컴은 본문의 CR을 줄바꿈으로 보여 주지만 다시 저장하면 지워 앞뒤 글을 붙인다. 인코더는 CR을 `<hp:lineBreak/>`로 쓰고 한 글 조각 안의 CRLF는 줄바꿈 하나로 접으며, HWPX 디코더는 CR 참조를 LF 하나로 읽는다. 수식 스크립트·글맵시·속성값은 기존 규칙을 유지한다. CRLF를 접느라 줄 배치 위치가 어긋나는 문단은 줄 배치 캐시를 버리고 `LayoutCacheDropped` 경고로 알린다. `fill`과 보존 `patch`는 같은 접기를 거친 값으로 비교하므로 같은 CR 글을 두 번 써도 바뀌지 않는다. 이행: HWPX에서 읽은 본문이 `\r` 대신 `\n`을 돌려주므로 `\r`에 기대던 코드를 고치고, 0.17에서 내보낸 보존 metadata 중 CR이 든 칸이 있으면 다시 내보낸 뒤 patch한다.

### Changed

- stamp·cell 코덱 오류 메시지에서 `output decode:`, `fixed-point decode:`, `reference decode:`, `layout carry:`, `zip:` 같은 호출 문맥 접두를 제거한다. `CodecFailure.detail`은 원래 오류의 문자열을 한 번만 보존하며 실패 단계는 `stage`로 구분한다.

- Draft 셀 편집 깊이 초과는 `NestingTooDeep { section: usize, reason }`로 반환하며 모든 구역을 편집 전에 검사한다. Display는 `nesting depth exceeds the limit: {reason}`다. 입력 바이트의 깊이 초과는 decode 단계다.
- admission helper는 호출 목적에 따라 validate·encode 오류를 구분한다. layout carry는 최종 ZIP 작성만 Encode, 기존 나머지 오류는 Verification이며 기존 MissingFile·텍스트 읽기·정렬 실패의 무음 복구 정책을 유지한다.

- 공개 decode는 구역 조립 직후 본문·머리말·꼬리말·바탕쪽의 Core 깊이를 검사하고 32 초과를 `HwpxError::Core`(E4008, `nesting_depth`)로 거절한다. 파서가 통과하던 묶음·글상자 및 그림 캡션 경로도 포함하며, 이런 입력의 stamp-plan도 이제 실패한다. 다른 Core 구조 검증은 수행하지 않는다.
- 표·subList·묶음 파서 가드(E4006)는 열려던 층을 1부터 세고 실제 part 경로를 메시지에 포함한다. 파서 가드(E4006)·XML(E4003) leaf는 유지하며 편집기에서도 연산 코드는 `DECODE_FAILED`다.
- 줄바꿈·묶음 빈칸·고정폭 빈칸이 든 글 칸을 `patch`·`fill`로 고칠 수 있다. 한컴에서 Tab 키로 넣은 탭은 너비 정보가 있어 계속 거부한다.
- 본문 run, 글 칸(`<hp:t>`), 컨트롤(`<hp:ctrl>`), `<hp:subList>` 안에서 읽지 못해 조용히 버리던 내용을 `CONTENT_LOST` 경고로 알린다. 종류는 OLE 개체 `ole`, 모르는 요소 `unknown_element`, 차트가 아닌 `switch`, 되살리지 못한 차트 `chart`(차트 XML 이 없는 본문 차트 포함), run 바로 아래 글 `run_text`, 글 칸 안 모르는 요소 `inline_element`, 컨트롤 안 모르는 내용 `ctrl_content`, subList 안 문단 아닌 내용 `sublist_content` 다. 본문 최상위뿐 아니라 머리말·꼬리말·표 칸·각주·미주·글상자에서도 알린다. 미지 내용 때문에 각주·미주 번호 머리 인식에서 빠진 경우(이때 번호 뒤 간격 글이 남는다)를 제외하면 읽은 문서 내용은 같다.
- 이 경고가 있는 문서는 내용을 다시 쓰는 편집(`restyle`·`set-cell`·`stamp`)이 문서 전체를 거부한다. 원문을 보존하는 `fill`·`patch` 와 `insert-para`·`delete-para` 는 전과 같다. 측정한 HWPX 문서 가운데 새 경고가 생긴 문서는 드물고(`ole`, `unknown_element`), 그중 일부만 새로 거부된다.
- patch 의 깊이 거부·보호 필드 거부 메시지에서 앞에 붙던 `Invalid HWPX structure:` 가 빠지고, 내부 불변식 실패 메시지는 `internal invariant violated:` 로 시작한다. 그 밖의 거부·decode 메시지는 그대로다.
- 구역(`<hs:sec>`) 바로 아래의 글·모르는 요소·`<hp:t>` 처럼 문단이 아닌 내용도 `CONTENT_LOST` 경고(종류 `section_content`, 위치는 그 구역)로 알리고, 위 편집기들은 그런 문서를 거부한다. 문단 사이의 들여쓰기 공백은 알리지 않는다. 측정한 HWPX 문서 중 이 경고가 새로 생긴 문서는 없다.
- 각주·미주 첫 문단의 번호 머리 run 에 위 내용이 섞이면 번호 머리로 보고 떼어 내지 않고, 경고와 함께 일반 run 으로 읽는다. 형광펜·제목 표지만 섞인 번호 머리는 전처럼 떼어 낸다.

- stamp `apply`·`apply_cells`, 격자 주소 함수 네 개, registry rebind는 중첩이 32단계를 넘는 문서를 순회하기 전에 기존 오류 variant로 거부한다. 오류를 반환할 수 없는 `stamp::plan`은 대신 반복 방식으로 순회한다.

### Added

- 편집기 오류가 싣는 `CodecStage`(`Decode`·`Admission`·`Validation`·`Encode`·`Verification`)와 `CodecFailure`(`stage`·`code`·`detail`)를 공개한다. `CodecStage`는 일부러 `#[non_exhaustive]`가 아니어서 단계를 더하면 breaking이다.

## [0.17.1](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.17.0...hwpforge-smithy-hwpx-v0.17.1) - 2026-10-24

### Changed

- HWPX 파트(`header.xml`·`section*.xml`)를 읽을 때 XML 이벤트 재생 버퍼가 65,536 이벤트를 넘게 필요하면 `more than 65536 buffered XML events; HwpForge does not read documents that require more` 로 거부한다. 흩어진 목록 항목을 모으느라 쌓는 버퍼에 한도가 없어, 조작한 파트 하나가 디코드 한 번에 이벤트 수백만 개를 붙잡을 수 있었다. 측정한 실제 HWPX 문서 중 가장 많이 필요한 문서가 90 이벤트라 해당하는 문서는 없다. 보존형 `patch` 경로는 기존 오류 코드 `PATCH_FAILED` 를 낸다 (#254, #205)
- 보존형 patch, preservation export, 셀 편집(`apply_set_cells`), provenance 확인·복원이 사용자가 넘긴 `Section` 의 중첩 깊이를 먼저 검사해 32단계를 넘으면 각 입구의 기존 오류로 거부한다. 전에는 수천 단계 이상 중첩한 값에서 스택이 넘쳐 프로세스가 죽을 수 있었다 (#267)

### Fixed

- 이미지 자산을 잃은 채 저장된 그림(`binaryItemIDRef=""`)을 버리지 않고 빈 그림 틀로 읽고 다시 쓴다. 한컴은 이런 그림을 원래 크기의 빈 틀로 보여 준다. 크기·위치·감싸기·자르기 같은 틀 속성은 그대로이고, 매니페스트에 가짜 항목을 만들지 않으며, 새 경고도 없다. `<hc:img>` 자체가 없는 그림과 비어 있지 않은 끊긴 참조는 전과 같다 (#266)
- 글꼴을 하나만 등록한 템플릿으로 HWPX 를 만들면 기본 글자 모양이 존재하지 않는 글꼴 슬롯 1을 가리켜 인코드가 멈추던 문제를 고친다. 글꼴이 하나뿐이면 그 글꼴을 쓴다. 글꼴이 둘 이상인 템플릿과 프리셋의 출력은 바이트까지 그대로다 (#255)
- `<hp:p>` 바로 아래에 `<hp:run>` 밖으로 놓인 `<hp:t>`·글·모르는 요소를 조용히 버리던 것을 `CONTENT_LOST` (`paragraph_content`) 경고로 알린다. 읽은 문서 내용은 바뀌지 않고, 버려진 글을 추측해 읽지도 않는다. 측정한 HWPX 문서에는 새 경고가 생긴 문서가 없다 (#263)
- `<hp:run>`·`<hp:t>` 없이 줄 조판 정보(`<hp:linesegarray>`)만 든 빈 문단이 있는 section 도 보존형 `patch` 로 편집할 수 있다. 전에는 `to-json --section` 이 "no original slot" 경고를 내고 그 section 전체에서 보존형 patch 를 쓸 수 없었다. 편집하지 않은 patch 는 패키지를 바이트 그대로 돌려주고, 다른 문단을 고치면 빈 문단의 줄 캐시도 함께 지워 자식 없는 `<hp:p ...></hp:p>` 로 나간다. 그런 빈 문단에 글자를 넣는 편집은 구조 변경이라 기존 `InvalidStructure` 로 거부한다 (#260)
- 본문 글자의 CR(`\r`)을 모든 text 경로에서 `&#13;` 로 쓴다. 탭·줄바꿈이 섞인 run, InlineText 조각, 필드·메모 본문, `patch` 로 고친 칸이 쓰던 공유 경로는 날 CR 바이트를 써서, 읽을 때 LF 로 바뀌어 같은 글자가 경로에 따라 `\r` 또는 `\n` 으로 돌아왔다. 이 때문에 한 run 에 CR 과 탭이 함께 든 문서를 `set-cell` 이 거부하던 문제도 풀린다. 편집하지 않은 칸은 원본 바이트를 그대로 둔다 (#262, Refs #207)

### Tests

- 공백 하나나 CR 하나만 든 run 이 있어도 보존형 `patch` 가 원본 바이트를 지키는 동작을 회귀 시험으로 고정한다. 0.17.0 에서 이미 고쳐졌고 제품 코드는 바뀌지 않는다 (#257, Closes #206)

## [0.17.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.16.11...hwpforge-smithy-hwpx-v0.17.0) - 2026-10-23

### Changed (BREAKING)

- 헤더 참조를 정의의 `id` 가 아니라 목록 위치로 해석한다(한컴 방식). `push_border_fill` 의 반환값과 `border_fill` 의 인자가 1부터 세는 위치가 되었고, 글자·문단 모양의 `source_id` 가 없어졌다. 인코더는 빈칸 없이 다시 번호를 매긴다.
- `HwpxCharShape.shadow_type` 이 `shadow: CharShadow` 가 되었다. 이전 `shadow_type` JSON 은 계속 읽힌다.
- 문단 여백과 탭을 단위 그대로(`ParagraphMeasure`) 읽고 쓴다. 물리 줄 간격이 홀수인 고정 줄 간격은 쓸 때 오류다.
- 교환 JSON(`exchange`)이 `format_version: 2` 와 `{"unit", "value"}` 여백·탭을 쓴다. 버전 없는 JSON 은 탭 위치가 있으면 `LegacyJsonTabs` 로 거부하고, 없으면 여백을 풀어 읽으며 경고한다.

### Changed

- 패키지 읽기를 하나의 검사된 진입점으로 통일했다. 중복·비정상 이름, 한컴 이름 변환으로 바뀌는 이름, 대소문자만 다른 항목 둘 이상을 거부하고, 한컴이 여는 패키지(끝 레코드 뒤 바이트, `application/hwp+zip` 접두 mimetype, UTF-16 패키지 XML, 쓰이지 않는 비정형 항목)는 받아들인다.
- 새 경고: `CONTENT_LOST`(디코드·인코드), 개체·manifest id 충돌, 풀리지 않는 그림 참조, 쪽 시작 번호 보정. 편집 표면은 XML 1.0 금지 문자를 제거하고 알린다.
- 쪽 시작 번호를 1로 쓰고, 인코딩에 현재 시각을 쓰지 않으며 개체 id 를 1부터 매긴다.

### Fixed

- 필드 시작과 같은 run 의 글자가 필드 본문으로 접혀 사라지던 문제, 상호참조 표시 본문, run 사이 공백.
- 표 구역·`noAdjust`·배치, 캡션 번호와 속성, 글꼴 종류, 글자 그림자, 그림 하이퍼링크와 자르기, 개체 틀, 묶음 안 그림·글맵시·글상자 속 표와 그림, 표 머리말 행의 셀별 제목 셀 표시.
- 묶음 도형의 행렬 체인 디코드, 회전과 대칭이 함께 있는 도형, 바탕쪽의 범위·겹침·본문 영역, 모양 없음 도형과 두께 0 선.
- `from-json --base` 가 변경하지 않은 문단의 줄 캐시를 유지하고, 편집 명령은 움직인 문단의 캐시를 함께 버린다. 의미가 같은 탭 정의를 내용으로 비교한다.
- zip 9 로 올려 RUSTSEC-2026-0367, -0368, -0369 를 해소한다.

## [0.16.10](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.16.9...hwpforge-smithy-hwpx-v0.16.10) - 2026-10-04

### Documentation

- correct the statements a fact check found wrong

- *(readme)* match the READMEs to the code and drop volatile counts


### Fixed

- *(hwpx)* 편집 경로(`fill`·`patch`·`insert-para`·`delete-para`·`set-cell`·`stamp`·섹션 export)가 HWPX 엔트리를 크기 제한 없이 풀던 문제를 고친다. 디코더와 같은 한도(엔트리 50 MiB, 전체 500 MiB)를 적용하고, ZIP 헤더에 적힌 크기로 메모리를 미리 잡지 않는다. 편집 경로는 디코더가 읽지 않는 엔트리까지 모두 세므로, 50 MiB 를 넘는 엔트리가 있는 패키지는 편집이 거부된다(일반 읽기에는 영향 없음)


## [0.16.9](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.16.8...hwpforge-smithy-hwpx-v0.16.9) - 2026-10-03

### Fixed

- *(hwpx)* HWP 를 HWPX 로 변환할 때 여러 줄 글맵시(TextArt)의 줄바꿈이 공백으로 합쳐지던 문제를 고친다. 줄바꿈은 한컴처럼 `␍␊`(U+240D U+240A)로 쓰고 읽을 때 `\r\n` 으로 푼다. 이전 버전이 만든 HWPX 는 줄바꿈이 이미 공백으로 저장돼 있으므로 원본 HWP 에서 다시 변환해야 한다 (#199)

- *(hwpx)* `to-json`·MCP·Python 에서 한컴 HWPX 의 글맵시 `text` 가 `␍␊` 대신 `\r\n` 으로 보인다. 예전 JSON 의 `␍␊` 도 계속 줄바꿈으로 읽는다 (#199)

- *(hwpx)* 다른 도구가 글맵시 줄바꿈을 `&#10;`·`&#13;` 로 쓴 HWPX 도 `\r\n` 으로 읽어, 다시 쓰고 읽어도 글자가 바뀌지 않는다 (#199)


## [0.16.8](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.16.7...hwpforge-smithy-hwpx-v0.16.8) - 2026-10-01

### Fixed

- *(hwpx)* 메모 본문·묶음 도형 글상자 안의 탭·줄바꿈·하이퍼링크가 내부 치환 문자열(`__HWPTXT_…`)로 바뀌어 저장되던 문제를 고친다. 중첩된 치환을 끝까지 풀고, 그래도 남으면 깨진 파일 대신 `InvalidStructure` 오류로 멈춘다 (#195)

- *(hwpx)* serde 로 쓰는 part(`header.xml`·`section*.xml`)에서 XML 1.0 이 금지하는 제어 문자(U+0001 등)를 지우고 `XML_FORBIDDEN_CHARS_REMOVED` 경고를 낸다. 이전에는 표준 XML parser 가 거부하는 파일이 경고 없이 나왔다. TAB·LF·CR 은 그대로 (#198)

- *(hwpx)* 묶음 도형이 33겹 이상 중첩되면 묶음 전체가 경고 없이 사라지던 것을, 표와 같이 `InvalidStructure` (`group nesting depth 32 exceeds limit of 32`) 로 거부한다 (#196)


## [0.16.7](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.16.6...hwpforge-smithy-hwpx-v0.16.7) - 2026-10-01

### Changed

- *(hwpx)* `header.xml`·`section*.xml` 이 XML 224 단계보다 깊게 중첩되거나 한 지점에서 namespace 바인딩이 128개를 넘으면 `DECODE_FAILED` 로 거부한다. 224 는 잠정값이고, 표·글상자 32겹은 계속 읽힌다. namespace 한도를 넘으면 HwpForge 의 한도라고 알리는 문장으로 오류를 낸다

- *(hwpx)* 최적화 빌드에서 디코드 스레드의 스택은 2 MiB 를 권장한다 (잰 최소값 1 MiB)


### Documentation

- *(readme)* link the docs site from the root and MCP crate READMEs


### Fixed

- *(hwpx)* quick-xml 0.42 로 올린다. 한컴이 읽는 결과가 0.41 과 같도록 아래 셋을 맞춘다

- *(hwpx)* 속성 값의 탭·줄바꿈·CR 은 공백으로 쓴다. 0.42 는 이를 `&#9;`·`&#10;`·`&#13;` 로 써서 한컴에서 스타일 이름이 잘렸다. 0.41 출력을 XML 파서가 읽은 값과 같다

- *(hwpx)* 공백 문자 참조 (`&#13;` 등) 만 든 텍스트 run 을 읽을 때 버리지 않는다. 0.42 는 CR 하나를 이렇게 쓴다. 공백만 든 run 이 서식 run 사이에 있는 문단의 줄 조판 캐시도 이제 유지한다 (이전에는 `LAYOUT_CACHE_DROPPED` 와 함께 버려졌다)

- *(hwpx)* 글꼴 이름 (`hh:font@face`, 수식 글꼴 `hp:equation@font`) 은 쓸 때와 읽을 때 모두 제어 문자를 지우고 앞뒤 ASCII 공백을 자른다. 가운데 공백은 지킨다. 경고는 내지 않는다


## [0.16.6](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.16.5...hwpforge-smithy-hwpx-v0.16.6) - 2026-09-22

### Added

- *(bindings-cli)* `validate` 명령 신설 — MCP·Python 에만 있던 검증 연산을 CLI 에도


### Documentation

- PDF 렌더의 전제를 "한컴 저장본" 이 아니라 "조판 캐시" 로 적는다

- README 퀵스타트와 Rust 예시가 적힌 그대로 실행되게 한다

- *(python)* Python 바인딩 0.16.5 첫 wheel 배포를 문서에 반영


## [0.16.5](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.16.4...hwpforge-smithy-hwpx-v0.16.5) - 2026-09-17

### Added

- *(smithy-hwpx)* fill·insert·delete 진단 쌍둥이, stamp 의 코덱 양방향 경고, umbrella 배선

- *(smithy-hwpx)* 진단 보존 진입점 — 성공 경로의 인코더·디코더 경고를 돌려주는 *_with_diagnostics 쌍둥이

- *(smithy-hwpx)* partition_semantic_loss 공개, PresetInfo 에 Deserialize·JsonSchema 파생

- *(smithy-hwpx)* 의미 손상 fail-closed 를 typed SemanticLoss 오류로 표면화

- *(smithy-hwpx)* EncodeWarning::is_semantic_loss 를 fail-closed 집합의 단일 정의로


### Documentation

- 릴리스 이력 포인터·architecture mermaid·MSRV 예외 정정

- 공개 문서를 0.16.4 실측에 맞게 정정 — CLI 22·MCP 19·smithy-pdf·설치 명령·정책 문서


## [0.16.4](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.16.3...hwpforge-smithy-hwpx-v0.16.4) - 2026-08-28

### Added

- *(smithy-hwpx)* 각주/미주 본문 autoNum 번호 머리 방출


### Fixed

- *(smithy-hwpx)* 각주 번호부여 — 편집기 의미 손상 fail-closed

- *(smithy-hwpx)* 각주 번호부여 — 정확 일치 가드·경고 표면 확대

- *(smithy-hwpx)* 각주 번호부여 — 마커 가드 전종화·경고 관통

- *(smithy-hwpx)* 각주 번호부여 — 마커 유출 차단·주입 안전화

- *(smithy-hwpx)* 각주 번호부여 — 명시적 시작번호 보존

- *(smithy-hwpx)* 각주 번호부여 — 합성 begin_num 오독 제거

- *(smithy-hwpx)* 각주 번호 머리 주입 수정 7건

- *(smithy-hwpx)* 공백 전용 <hp:t> run 무음 소실 수정


## [0.16.1](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.16.0...hwpforge-smithy-hwpx-v0.16.1) - 2026-08-26

### Fixed

- *(smithy-hwpx)* 문단부호 sentinel(wire끝+1) lineseg 좌표 수용


## [0.15.2](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.15.1...hwpforge-smithy-hwpx-v0.15.2) - 2026-08-18

### Fixed

- *(hwpx)* wire 축약점 to_wire 를 earliest-preimage 로 정정


## [0.15.1](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.15.0...hwpforge-smithy-hwpx-v0.15.1) - 2026-08-18

### Added

- *(smithy-pdf)* 렌더러 이미지 배관 — Paint Image·스니퍼·preflight·브리지 결선


### Fixed

- *(smithy-hwpx)* pic 표시 크기를 sz-우선 선택으로 — 재저장 curSz=(0,0) 관례 반영


## [0.15.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.14.0...hwpforge-smithy-hwpx-v0.15.0) - 2026-08-14

### Added

- *(smithy-hwpx)* **BREAKING** wire↔Core 좌표 ledger — 3경계 정규화·allowlist·진단 전파

- HxRun 자식 문서 순서 보존 — 순서 사이드카 + 디코더·patch 동시 전환


### Fixed

- *(smithy-hwpx)* folded field tab 폭·절대값 oracle·미래 variant 방어


## [0.14.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.13.1...hwpforge-smithy-hwpx-v0.14.0) - 2026-08-13

### Added

- pghd 감추기 carry + 명시적 쪽나눔 렌더 존중

- nwno 새 번호 지정 carry — HWP5→Core→HWPX→PDF 전 구간


### Fixed

- marker 큐 정렬·이벤트 유실·secPr 계약


## [0.13.1](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.13.0...hwpforge-smithy-hwpx-v0.13.1) - 2026-08-12

### Added

- *(core)* 쪽번호 전용 CHAR 스타일 조회 char_style_shape 추가

- *(smithy-hwpx)* char_shape_mut 추가 + 머리말·쪽번호 확인용 예제


## [0.13.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.12.1...hwpforge-smithy-hwpx-v0.13.0) - 2026-08-09

### Added

- *(core)* **BREAKING** 머리말/꼬리말 subList 기하 승격 — vertAlign·textWidth·textHeight

- *(smithy-hwpx)* 디코드 경고 채널 — 미지 enum 폴백 표면화

- *(core)* **BREAKING** pageStartsOn 승격 — 스키마 폐기 교정 + 인코더 BOTH 고정 제거

- *(smithy-hwpx)* **BREAKING** 다중 머리말/꼬리말 cardinality 보존 — first-wins 무음 폐기 제거

- *(smithy-pdf)* 스타일 선택·언어축 검사 — 기본 fatal + Degraded 옵트인

- *(smithy-pdf)* 표 배치소스 — 검증된 프로파일 재생 + 계산 페이지네이션 이중 검산

- *(core)* StyleLookup borderFill 렌더 표면 + HWPX 브리지

- *(smithy-hwpx)* 표 margin 원본값 왕복 + hasMargin 기반 셀 margin 승격

- *(core)* 표 outMargin/inMargin 구조 승격 + sz height decode-only 캐시


## [0.12.1](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.12.0...hwpforge-smithy-hwpx-v0.12.1) - 2026-08-06

### Added

- *(smithy-pdf)* 렌더 파이프라인 + krilla 백엔드 — bbox 게이트 전축 100%


### Fixed

- *(smithy-pdf)* 선행 컨트롤 가드·정규화 정밀화·왕복 대칭


## [0.12.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.11.7...hwpforge-smithy-hwpx-v0.12.0) - 2026-08-05

### Added

- *(smithy-hwpx)* 인코더 opt-in emit_layout_cache (기본 off, PDF 재생 파이프라인 전용)

- *(core)* **BREAKING** 줄 조판 캐시 LayoutCache 승격(decode-only) + HWPX 디코더 승격·admission 캐시 정규화


## [0.11.7](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.11.6...hwpforge-smithy-hwpx-v0.11.7) - 2026-07-25

### Added

- 문단 배치 삽입 insert_paragraphs + 삭제 경고 스캔 scan_delete_warnings


### Fixed

- lenient 격자 배치에 span-폭주 사전 가드


## [0.11.6](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.11.5...hwpforge-smithy-hwpx-v0.11.6) - 2026-07-24

### Added

- *(hwpx)* 문단 insert + linesegarray 처리

- *(hwpx)* 문단 delete (바이트 스플라이스 + reverse-delta 검증)

- *(hwpx)* 문단 참조 스캔 + 최상위 span 스캐너 승격


### Changed

- refactor(hwpx)+test: 구조 편집 admission/self-verify DRY + 안전망 커버


### Fixed

- *(hwpx)* 문단 id 재번호 + strip depth-aware 외


## [0.11.5](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.11.4...hwpforge-smithy-hwpx-v0.11.5) - 2026-07-23

### Added

- *(hwpx)* HwpxDiffer — 두 문서 diff (semantic+package 2채널)

- *(hwpx)* read 부분 projection — 문단범위/표격자/필드

- *(hwpx)* outline 항법 지도 projection (HwpxReader)


### Fixed

- *(hwpx)* diff 필드 스트립을 field 축 커버리지로 한정

- *(hwpx)* outline 섹션 요약 표 카운트를 ordinal 목록과 정합


## [0.11.4](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.11.3...hwpforge-smithy-hwpx-v0.11.4) - 2026-07-22

### Added

- *(cli,mcp)* stamp v2 배선 — 셀 후보 plan·v2 맵·클래스-B 스탬핑 표면

- *(smithy-hwpx)* 클래스-B 셀 스탬핑 apply + stamp_v2 (통합 preflight·역치환 delta·manifest v2)

- *(smithy-hwpx)* 클래스-B 셀 후보 탐지 plan_cells (+stampable-empty 실측 확장)

- *(smithy-hwpx)* stamp map v2 versioned envelope (+클래스-B 셀 스펙 계약)

- *(smithy-hwpx)* 클래스-B 셀 스탬핑 기본 술어 (canonical-empty + shared-boundary 인접)


### Fixed

- *(smithy-hwpx)* 미편집 문단의 linesegarray(줄 조판 캐시) 선별 보존

- *(smithy-hwpx)* 빈 문단 placeholder 가 authored charPrIDRef 를 보존하도록 수정


## [0.11.3](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.11.2...hwpforge-smithy-hwpx-v0.11.3) - 2026-07-21

### Added

- set-cell — 논리 격자 주소 기반 표 셀 편집

- JSON export 에 표 셀 논리 격자 주소(addr) 노출 + import 검증-후-폐기


### Changed

- 표 셀 주소 occupancy 계산 2중복을 core grid_placements 로 통합


### Fixed

- 완전 피복 빈 표 행을 진실하게 수용하고 HWP5 유령 셀 폴백 제거


## [0.11.2](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.11.1...hwpforge-smithy-hwpx-v0.11.2) - 2026-07-21

### Added

- MCP hwpforge_stamp_plan/hwpforge_stamp + 스킬 STAMP 경로

- CLI stamp-plan/stamp — 스탬핑 커맨드 + 게이트 fixture

- HwpxStamper — admission 게이트 + manifest (fail-closed bytes 파사드)

- 스탬핑 apply 단계 — 전량 preflight + run 분할 승격 (all-or-nothing)

- 스탬핑 plan 단계 — patch 슬롯 워커 재사용 + 문단·셀 스코프 가드

- 스탬핑 클래스-A 마커 탐지기 — 닫힌 패턴 리스트 + 안내문 가드


### Fixed

- MCP escape 일관성·manifest 경로 충돌 가드

- 탐지기 O(n²) DoS·부분 산출물·엔트리명 escape

- CrossRef RefPath envelope 언랩 — 왕복 누적 발산·Object 승격 불발 수정


## [0.11.1](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.11.0...hwpforge-smithy-hwpx-v0.11.1) - 2026-07-13

### Added

- *(hwpx)* 이름 기반 누름틀 채우기 델타 API (HwpxFiller)


## [0.11.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.10.0...hwpforge-smithy-hwpx-v0.11.0) - 2026-07-12

### Added

- *(hwpx)* 누름틀 본문을 preserve-first 텍스트 슬롯으로 등록

- *(core)* **BREAKING** 누름틀 display_text 가 채워진 본문을 보존하도록 의미 변경

- *(hwpx)* 누름틀 본문에 채워진 값을 인코딩


### Fixed

- *(hwpx)* 병합-run 누름틀 본문은 미채움으로 다운그레이드 (무모호 게이트)


## [0.10.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.9.0...hwpforge-smithy-hwpx-v0.10.0) - 2026-07-02

### Added

- *(core)* **BREAKING** carry multi-column separator line (colLine)


### Documentation

- reconcile README/CLAUDE.md/CHANGELOG with 0.9.0 workspace state


## [0.9.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.8.0...hwpforge-smithy-hwpx-v0.9.0) - 2026-06-28

### Changed

- *(core)* **BREAKING** link cross-ref to target via shared ObjectId


## [0.8.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.7.0...hwpforge-smithy-hwpx-v0.8.0) - 2026-06-27

### Added

- *(core)* **BREAKING** shape text vertical alignment (ellipse/polygon/textbox)


### Changed

- *(core)* **BREAKING** rename Summery typo to Summary in IR identifiers


### Documentation

- *(example)* author footnote/endnote inline in full_report

- sync README/mdbook/CLAUDE for hwpforge-convert + refresh metrics


### Performance

- *(hwpx)* single-allocation marker substitution

- *(hwpx)* single-pass enrich_sec_pr splice

- *(hwpx)* collect section results in one move-pass, drop clones


## [0.7.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.6.0...hwpforge-smithy-hwpx-v0.7.0) - 2026-06-19

### Added

- *(hwp5)* TextArt (글맵시 / <hp:textart>) carry — HWP5↔HWPX

- *(hwp5)* nested group ($con-in-$con) recursive carry

- *(hwp5)* carry group/묶음 객체 (<hp:container>) HWP5↔HWPX (flat)

- *(hwpx)* HWPX encoder emit inst_id 를 id/instId attribute 로

- *(core)* **BREAKING** Core breaking: Image/Table/Equation 에 inst_id (cross-ref target carry)

- *(hwp5)* **BREAKING** Control::CrossRef vertical slice

- *(core)* **BREAKING** foundation/core API breaking (RefType + RefContentType + RefTarget + Control::CrossRef target)

- *(hwpx)* **BREAKING** %pat PATH 필드 lossless HWPX carry (복구 경고의 주된 원인 해소)

- *(hwpx)* **BREAKING** content.hpf metadata decoder + XXE/DoS 방어

- *(hwpx)* **BREAKING** content.hpf metadata emit (Document.metadata → <opf:metadata>)

- *(core)* **BREAKING** Metadata에 description/last_saved_by/extras + non_exhaustive

- *(core)* **BREAKING** 자동 필드 의미 분할 + HWPX carry

- *(hwp5)* **BREAKING** 누름틀(ClickHere) carry + name 메타 carry

- *(hwp5)* **BREAKING** 글자겹침(compose) carry + char_pr_ids fidelity + packed-variant 지원

- *(hwp5)* **BREAKING** 덧말(dutmal) option carry + flat-path control_iter 필터

- *(hwp5)* **BREAKING** 메모 anchor 위치 수정 + 7 parameters wire 메타 carry 완성

- *(hwp5)* **BREAKING** 메모 본문 carry + 본문 텍스트 덮어쓰기 버그 수정


### Changed

- *(hwpx)* remove orphaned days_to_ymd date-synthesis helper

- *(hwpx)* split section_pr/header_footer out of encoder/section.rs

- *(hwpx)* split field family out of encoder/section.rs

- *(hwpx)* split memo/picture out of encoder/section.rs

- *(hwpx)* split equation/typography/chart out of encoder/section.rs


### Documentation

- *(refactor)* module-layout doc + CHANGELOG + CLAUDE.md sync

- *(metadata)* CHANGELOG update

- 문서 현황 갱신 (README 등)


### Fixed

- *(blueprint)* **BREAKING** non_exhaustive on ParaShape/PartialParaShape/PartialStyle (B)

- *(blueprint)* carry underline_shape through Blueprint char styles

- *(hwp5)* carry SUMMERY/PATH field cached value to close 한컴 recovery warning

- *(hwpx)* chart custom title mirrors 한컴-native form

- *(hwp5)* carry dutmal sz_ratio + align from pinned tail offsets

- *(hwp5)* apply outline level overrides from Style 개요 N

- *(hwpx)* SUMMERY editable per FieldType

- *(foundation)* **BREAKING** RefContentType::BookmarkName 부활 + Bookmark N2 매핑 native 일치 (regression 수정)

- *(hwpx)* **BREAKING** fieldid `%xrf` magic + RefContentType::BookmarkName 폐기 (시각 검증 통과)

- *(hwpx)* hardening — escape_xml에 C0/illegal-char strip 통합

- *(hwpx)* SUMMERY body 빈 emit (한컴 "복구" 경고 우회)

- *(hwpx)* fieldBegin/fieldEnd trailing <hp:t/> 추가

- *(metadata)* 문서 메타데이터 carry 보강 4건 (summary 경계 검사, date extras 왕복, decode metadata 전달, namespace guard)

- *(hwpx)* floating ellipse/arc/curve/connectLine use shared positioning


## [0.5.2](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.5.1...hwpforge-smithy-hwpx-v0.5.2) - 2026-05-13

### Added

- *(hwp5)* preserve fields and checkable state in hwpx projection


## [0.5.1](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.5.0...hwpforge-smithy-hwpx-v0.5.1) - 2026-03-24

### Added

- *(hwpx)* preserve relief and vertical char effects

- *(hwp5)* improve style fidelity bridge


### Documentation

- refresh public docs and doc tooling


### Fixed

- *(style)* warn on conflicting vertical position bits

- *(hwp5)* preserve paragraph layout hints


## [0.5.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.4.0...hwpforge-smithy-hwpx-v0.5.0) - 2026-03-22

### Added

- *(list)* **BREAKING** add checkable bullet semantics

- *(list)* **BREAKING** add shared list semantics


### Documentation

- refresh readme and fix docs lint


### Fixed

- *(md)* preserve task list continuations

- *(list)* restore markdown task lists and tighten bullet semantics

- *(hwpx)* bridge registry-local style ids


## [0.4.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.3.0...hwpforge-smithy-hwpx-v0.4.0) - 2026-03-19

### Added

- *(tab)* **BREAKING** implement shared tab semantics across hwpx and hwp5


### Changed

- *(tab)* tighten tab semantics and shared encoder helpers


### Chore

- *(release)* **BREAKING** prepare v0.4.0 for tab semantics


## [0.3.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.2.1...hwpforge-smithy-hwpx-v0.3.0) - 2026-03-19

### Changed

- Add preservation metadata to `ExportedSection` so section JSON exports can drive byte-preserving patch workflows across CLI and MCP.
- Harden preserving section patching with canonical preservation validation, stale metadata rejection, and explicit mixed-content fail-fast behavior.

### Migration

- Downstream code that constructs `ExportedSection` with a struct literal must initialize the new `preservation` field.
- Consumers should re-export section JSON with the current `to-json --section` flow before patching; legacy exports are intentionally rejected.

## [0.2.1](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.2.0...hwpforge-smithy-hwpx-v0.2.1) - 2026-03-17

### Fixed

- *(docs)* unescape HTML entities in details/summary tags


## [0.2.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.1.7...hwpforge-smithy-hwpx-v0.2.0) - 2026-03-17

### Changed

- Align the HWPX codec crate with the workspace-wide `0.2.0` release line.
- Update internal table and image construction to the `hwpforge-core` `0.2.0` builder-based contract.

## [0.1.7](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.1.6...hwpforge-smithy-hwpx-v0.1.7) - 2026-03-12

### Added

- HWPX→Markdown styled conversion pipeline


### Documentation

- update HWPX→MD examples and README with to-md/from-json CLI commands


## [0.1.6](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.1.5...hwpforge-smithy-hwpx-v0.1.6) - 2026-03-10

### Added

- *(mcp)* MCP Extended — 3 tools + 4 resources + 3 prompts


### Documentation

- *(readme)* update stats and MCP tool list

- *(readme)* simplify MCP setup and update AI tool list


### Fixed

- *(mcp)* fix restyle index mismatch and convert font override bugs


## [0.1.5](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.1.4...hwpforge-smithy-hwpx-v0.1.5) - 2026-03-10

### Fixed

- *(dist)* improve user experience for npm installation


## [0.1.4](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.1.3...hwpforge-smithy-hwpx-v0.1.4) - 2026-03-09

### Changed

- extract shared types into smithy-hwpx to eliminate CLI/MCP duplication


### Documentation

- change Anvil emoji from ⚒️ to ⚙️ for better semantic match

- add Bindings branding (Hammer/Anvil/Tongs), MCP multi-platform install guide, SKILL.md agent rules

- update README with MCP server section, badges, and project stats


## [0.1.3](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.1.2...hwpforge-smithy-hwpx-v0.1.3) - 2026-03-09

### Added

- *(examples)* add hwpx_complete_guide to JSON round-trip

- *(examples)* add HWPX↔JSON round-trip examples

- *(examples)* reorganize examples and add 16 HWPX showcase files

- *(smithy-hwpx)* add gradient fill support for shapes


### Fixed

- *(smithy-hwpx)* fix JSON round-trip crash and improve codec fidelity

- *(encoder)* use DrawingML namespace for chart title

- *(encoder)* add pattern fill (hatchStyle) support and fix BACK_SLASH/SLASH swap

- *(encoder)* fix rotation encoding to match 한글 convention

- *(encoder)* encode flip in rotMatrix instead of scaMatrix

- *(encoder)* apply scaMatrix + transMatrix for shape flip rendering

- *(encoder)* add unique id to fieldBegin and fix table cellAddr for merged cells


## [0.1.2](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.1.1...hwpforge-smithy-hwpx-v0.1.2) - 2026-03-08

### Added

- *(cli)* implement AI-first CLI with 7 commands


### Documentation

- *(readme)* add CLI quick start section and update project stats


## [0.1.1](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-hwpx-v0.1.0...hwpforge-smithy-hwpx-v0.1.1) - 2026-03-07

### Documentation

- *(readme)* add supported Hancom versions table and cargo install instructions

- update LICENSE-APACHE to full text and add README badges


### Fixed

- *(readme)* replace broken Buy Me a Coffee button with stable CDN image

- use absolute URLs for README images (crates.io compatibility)
