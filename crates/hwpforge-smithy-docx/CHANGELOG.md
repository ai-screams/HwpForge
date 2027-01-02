# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.21.0](https://github.com/ai-screams/HwpForge/compare/hwpforge-smithy-docx-v0.20.4...hwpforge-smithy-docx-v0.21.0) - 2027-01-02

### Added

- *(docx)* import Word documents as HWPX ([#421](https://github.com/ai-screams/HwpForge/pull/421))


### Added

- Import document titles and authors, and report omitted document properties and picture descriptions.

- Preserve character width scaling, rounded character spacing and size-dependent kerning in effective character styles.
  Word's fixed character spacing is converted to an integer percentage of the final font size. Hancom applies that percentage to each character's own advance: full-width Hangul matches Word within rounding error, while narrow Latin letters and digits expand or contract less, in the same direction. Lines with many Latin letters or digits can differ from Word in length and wrapping.

### Documentation

- Prepared the crate README, package metadata and public API guidance for first publication; documented current image, hyperlink and header/footer import limits.

### Added

- 가나다·ㄱㄴㄷ 번호 목록을 보존하고, 가나다의 14개 주기마다 고정 시작값 정의를 나눈다. 구간 사이 한컴 편집은 번호를 자동으로 잇지 않는다.

- Word 가져오기가 rFonts의 ascii·hAnsi·eastAsia·cs, hint·언어·cs/rtl에 따른 글자별 글꼴 선택을 `CharShape.font_ranges`에 기록한다. 해석하지 못한 선택은 범위표에 확정하지 않으며, 선택한 가족을 HWPX 글꼴 목록과 언어별 칸에 반영한다.

- 줄 높이와 번호 표식의 높이 계산에 글자별 선택 글꼴을 사용한다. 측정된 보통체의 지원 글자에만 적용하며 크기·효과가 일치하지 않거나 글꼴을 확인하지 못하면 기존 판정을 유지한다.

- DOCX 구역의 default 머리말·꼬리말 텍스트와 서식을 가져오고, 참조 생략의 상속과 명시 빈 part·미해결 참조의 빈 해제를 보존한다. 활성 첫 쪽·짝홀 구분, 부속 표·그림·목록 표지는 제외 경고로 알리며 부속 목록은 본문 번호 진행을 바꾸지 않는다. 부속 나누기는 `header_footer_break/split`으로, 별도 쪽 구분은 `header_footer_first_page`·`header_footer_even_odd`로, 표와 목록 표지 제외는 `header_footer_table`·`header_footer_numbering`으로 진단한다.
- 선택한 머리말·꼬리말의 잠기지 않은 단순 PAGE 필드를 현재 쪽 번호로 변환한다. 선택적인 MERGEFORMAT 하나를 허용하며, 중첩·복잡하거나 혼합 모양인 결과와 지원 밖 구역 쪽 번호 설정은 저장 결과와 기존 필드 경고를 유지한다. 변환된 PAGE에는 필드 손실 경고를 내지 않는다.

- DOCX 본문과 표 칸의 내부 PNG·JPEG 인라인 그림을 원본 바이트와 명시 크기로 보존한다. 그림의 서명·선언 형식·참조·크기 손실과 효과 근사를 사용 위치에서 진단하며, 본문이 참조하지 않는 그림 관계에는 제외 경고를 내지 않는다. 편집 잠금·확장 ID·비표시 속성 아래 확장과 그림 경로의 알려진 useLocalDpi 확장은 표시 손실로 진단하지 않으며, 그림 경로의 그 밖의 확장은 원본 그림을 보존하고 효과 근사로 알린다. 표시 크기 요소가 없으면 해당 그림만 크기 손실로 제외한다.

- DocxDecoded.registry includes original positive solid border widths with explicit source sizes in the supported range for source-admitted tables. Tables with positive exact rows, unsupported source formatting or boundaries that cannot be represented by four sides omit widths and report the existing DOCX table-border warning. Source uncertainty follows the selected style inheritance chain, including unhandled row formatting, and table/row/cell properties. Omitted internal cell borders retain unsupported source attributes in the admission decision. Unsupported direction, placement values, unknown measurement/layout values and unresolved style links defer admission even when later properties override them. Pagination-only options and ignored header-cell associations do not affect admission. Known preferred-width approximations, vertical content alignment and background paint retain admission. Core cell margins remain source values; row minima use the Word content-height calculation and the existing border budget. Width-bearing and widthless definitions with the same appearance are distinct.

- 숫자 번호 표지가 본문보다 위로 올라가는 몫을 문단 앞 간격에 더한다. 문단 구조와 번호 정의가 정해진 뒤 번호를 가진 조각의 첫 논리 줄과 실제 끝 표시를 기준으로 계산한다. 배수 줄 간격 100% 이상이고 배정된 번호가 자기 수준만 참조하는 숫자 형식이며 본문이 맑은 고딕·Cambria·Calibri 한 크기이면 ascent 차이만 쓰고 배수를 곱하지 않는다. 표 칸 최소 높이는 끝 표시가 맡은 몫까지 포함한 전체 ascent 차이를 한 번만 더한 뒤 행 최소와 병합 높이를 적용한다. 글자 없는 최종 번호 조각과 자격 밖 목록은 기존 높이 규칙을 유지한다. 양수 첫 줄 들여쓰기·폭 0 칸처럼 배치가 미지원인 목록도 높이 보정과 기존 진단을 적용하되 출력에 쓰이지 않는 번호 글자 모양은 등록하지 않는다.

- 단일·이중 바이트 폭 균형 호환 설정이 켜진 DOCX는 모든 글자 모양에서 반각 공백을 사용하고, 꺼지거나 생략되면 글꼴 공백 폭을 유지한다.

- 유효 문단 자동 간격을 독립적으로 상속하고 출력에 전달하며, 정확히 보존되는 꺼짐 설정의 근사 경고를 제거한다.

- 걸침 0·번호 뒤 탭인 목록은 설정의 기본 탭 간격(생략 시 720twip)을 적용한다. 자기 수준 decimal 토큰과 숫자·점 리터럴, 원본 Symbol 글머리만 측정 비율로 추정한다. 오른쪽 정렬은 anchor도 탭 후보로 사용하므로 거리가 0이다.
- 폭은 글꼴·굵기·기울임에 같은 비율을 재사용하며 셀·다단의 로컬 원점과 걸침 0 가운데 정렬은 미측정 근사다. 경계 위험을 진단한다. 명시적 목록 배치는 해석 완료된 원래 left와 first를 보존하며 후속 줄 손실을 선제 경고하지 않는다. 걸침 0 경로의 미지원 문자와 활성 수준 번호 탭은 기존 정책을 유지하며 일반 본문 탭 위치는 적용하지 않는다.

- 문단에 직접 번호가 지정되면 번호 수준과 재정의의 들여쓰기를 문단 스타일보다 우선한다. 직접 문단 들여쓰기는 최우선이며, 스타일에서 상속된 번호와 들여쓰기 밖의 속성 순서는 유지한다.

### Fixed

- User-defined Word bookmarks, which are not imported, are now reported as `DOCX_CONTENT_OMITTED` with `bookmark`/`omit`. Names starting with `_`, which Word creates itself, are not reported, and the marked text is retained as before.

- Word's setting to keep a row together (`cantSplit`) is not preserved in HWPX, so rows can split across pages. `DOCX_UNSUPPORTED_ATTRIBUTE` with `row_cant_split`/`omit` reports this loss; the occurrence count is the number of output rows whose effective setting is enabled after table style inheritance and direct overrides. Conditional table styles are not applied and retain their separate existing warnings.

- 첫 쪽·짝홀 머리말·꼬리말 구분 경고는 활성 참조나 유효한 default가 있는 구역에서만 낸다. 참조 없이 플래그만 켜진 구역은 표시 손실로 진단하지 않는다.

- DOCX 표 칸의 인라인 그림 높이를 줄별 최소 높이와 세로 병합 높이에 반영한다. 쪽 나누기 앞뒤 조각을 포함한 원본 문단에서 exact 줄 간격 또는 exact 행 높이가 그림보다 작을 때만 `image_line_height` 근사 경고를 내고 고정 간격은 유지한다.

- Cell content minima use logical lines across run boundaries, combining each font's ascent and descent contributions before taking their maxima. Malgun Gothic contributes its expanded height even on Latin-only lines. Measured empty-line fonts use the supplying run or paragraph mark's output Latin font; unmeasured empty-line fonts retain their existing selection and fallback. Paragraph atLeast spacing preserves the source minimum. Populated lines exclude paragraph-end marks from their height, while empty final lines remain. Core retains source paragraph-end formatting, and numbering-marker layout is unchanged.

- 미지 폭 종류와 pct의 기존 근사를 유지하고, 완전한 grid를 가진 중첩 dxa·auto·nil 및 폭 미지정 표의 원본 열 너비를 유지한다. 실제 grid를 사용하는 경우 컨테이너 근사 진단을 내지 않는다.

- 확인된 Word 호환 모드의 표 맞춤·들여쓰기·첫 칸 왼쪽 여백 배치를 보존하며, 모드 미지원에는 기존 배치와 진단을 유지한다. 모드 누락은 최상위 표가 있는 문서에서 한 번 진단한다.

- 표 앞뒤와 표 칸 안에 이어지는 Word 번호 목록의 값을 보존한다. 표를 품은 문단과 칸의 출력 순서에 맞춰 필요한 번호 정의를 나누고 `list_numbering_split`으로 알린다. 나뉜 구간의 시작값은 고정되므로 앞 구간의 항목 삽입·삭제가 뒤 구간에 자동 전파되지 않는다.

- Word 목록의 공유 카운터, 수준별 첫 시작값 덮어쓰기와 재시작을 보존한다. 십진 자기 번호의 생략되거나 0인 시작값은 고정 리터럴 표식으로 가져오며, 필요한 경우 시작값이 고정된 번호 정의로 나누고 `DOCX_VALUE_APPROXIMATED`의 `list_numbering_split`으로 알린다.
- 상위 수준을 참조하는 복합 번호와 법률식 번호를 보존한다. 법률식 번호는 참조 형식을 십진으로 바꾼 정의 사본을 사용한다. 정의 상한으로 추가 분리가 불가능하면 활성 정의를 유지하고 남는 값·형식 차이를 `list_numbering_budget`으로 알린다. 필요한 사본을 얻지 못한 법률식 문단이 원래 참조 형식으로 나갈 때만 `list_number_legal`도 알린다. 복합·비십진 번호의 0값 근사는 `list_number_zero`로 알린다.
- `list_numbering_budget`은 추가 분리가 중지된 그룹당 한 번 기록한다. 경고 횟수로 영향 문단 수를 알 수는 없다.

- 양수 걸침 칸이 있는 LEFT·Tab 목록에서 유효 Latin 글꼴이 맑은 고딕(Malgun Gothic)·Cambria·Calibri 보통체이고 표식이 십진 숫자·마침표이면, 칸을 확실히 넘는 번호의 본문을 다음 기본 탭으로 이동합니다. 원래 후속 줄 위치는 유지합니다. 측정 오차 띠 안이거나 다음 탭 경계가 위험하면 기존 칸과 `list_marker_overflow` 경고를 유지합니다. 측정하지 못하는 글꼴·서식은 기존 명목 폭 판정을 따릅니다.

### Changed

- DOCX 본문·표 칸의 단일 유효 글자 모양을 가진 외부 http/https/mailto 텍스트 링크를 보존한다. Word가 나눠 저장한 외부 http/https 주소의 위치(#…)도 대상에 기존 fragment가 없고 anchor에 #이 없으며 합친 주소가 기존 대상 검사를 통과하면 그대로 합쳐 보존한다. 빈 anchor는 없는 것과 같이 다룬다. 보존된 링크와 사용하지 않는 정상 링크 관계에는 대상·미해석 part 손실 경고를 내지 않는다.
- 보존된 링크의 비어 있지 않은 `tooltip`·`tgtFrame`에는 `DOCX_ATTRIBUTE_OMITTED`를 내며 `history`는 중립으로 처리하고, 혼합 서식·복잡한 내용·내부 책갈피 대상·상대 주소·부적격 관계·머리말·꼬리말 등 보존하지 못한 링크에는 `DOCX_LINK_TARGET_OMITTED`를 유지한다.

- 가져온 문서의 조판 프로필을 `WordCompatible`로 정한다. 백분율 줄 간격은 글꼴 줄 높이의 배수 그대로 전달하고, 세로 정렬을 정하지 않은 셀은 Word 기본값인 위쪽 정렬로 쓴다. 표는 원본 순서에서 뒤따르는 문단에 붙인다.
- 모든 행의 높이가 exact인 표는 표 크기를 고정해 행 높이를 재현한다. 이때 한컴에서 표 크기 조절과 행 자동 확장이 잠기고 넘치는 글은 Word처럼 잘린다. exact 행과 다른 행이 섞인 표는 전처럼 exact 높이를 최소 높이로 근사한다. 두 경우 모두 `row_height` 진단으로 알린다.
