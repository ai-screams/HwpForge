# 변환과 내보내기

## `convert_md` — Markdown에서 문서 만들기

```python
import hwpforge

source = """---
title: 보고서
---

# 개요

본문입니다.

| 항목 | 값 |
| -- | -- |
| 예산 | 1,000 |
"""
result = hwpforge.convert_md(source, preset="classic")
print(result.report["sections"], result.report["paragraphs"])
print(result.document.inspect()["metadata"]["title"])     # 보고서
result.document.save("report.hwpx")
```

- Markdown은 GFM이고, 맨 앞의 YAML frontmatter가 문서 메타데이터와 스타일을 정합니다(`title` 등). 스타일 문법은 [Markdown에서 HWPX 로](../markdown-bridge.md)를 보세요.
- `preset`은 `hwpforge.templates()`가 나열하는 이름 중 하나입니다(`default`·`modern`·`classic`·`latest`). 없는 이름은 `PRESET_NOT_FOUND`.
- 이미지 `![…](path)`는 `base_dir`를 기준으로 읽습니다. `base_dir`를 주지 않으면 파일 이미지는 **버려지고** 보고서에 남습니다. `base_dir` 밖의 경로는 읽지 않습니다.

```python
result = hwpforge.convert_md("# 그림\n\n![도표](chart.png)\n")     # base_dir 없음
print(result.report["assets"])
# [{'kind': 'dropped', 'occurrence': {'paragraph': 1, 'run': 0}, 'reason': 'no_base_dir'}]
print([w["code"] for w in result.report["warnings"]])              # ['IMAGE_EMBED_SKIPPED']
```

`assets`의 각 항목은 `kind`로 구분됩니다: `embedded`(`key`·`format` 포함), `dropped`(`reason` 포함), `remote`(URL은 내려받지 않습니다).

`convert_md`가 허용하지 않는 링크 주소를 버리면 report의 `warnings`에 `REPRESENTATION_LOST`와 원문 UTF-8 바이트 범위가 남습니다.

일반 HTML 주석은 본문, 각주 정의, HTML 표 칸 안에서는 버리고 `REPRESENTATION_LOST`(`html_comment` / `comment_discarded`) 경고에 원문 바이트 범위를 남깁니다. HTML 표의 칸 사이에 놓인 주석은 오류입니다.

`convert_md`는 각주·미주 정의 안의 제목·목록·인용·코드·구분선·GFM/허용 HTML 표와 Markdown·HTML 링크·그림을 읽습니다. 반복·유한 중첩 참조의 내용도 전개하며, 정의 안 참조의 배치 비호환은 report의 `warnings`에 `PLACEMENT_INCOMPATIBLE`로 알립니다. 참조 사슬 32개 초과·순환·문서당 8 MiB 전개 예산 초과는 `MD_DECODE_FAILED`입니다. 예산에는 글·구조·복제 문자열이 포함됩니다. [정의 예시와 읽기·쓰기 범위](../markdown-bridge.md#markdown-안의-html) 및 [경고와 오류](results-and-errors.md)를 참고하세요.

## `to_md` — 문서를 Markdown으로

`doc.to_md()`의 `.text`는 Markdown, `.report["warnings"]`는 경고 목록입니다. styled·lossy는 종류·소속·생략 손실을 `REPRESENTATION_LOST`와 원래 Core 위치를 담은 전체 메시지로 보고합니다. styled는 원래 빈 일반 각주·미주를 참조·정의 없이 생략하고 번호를 소비하지 않으며, lossy는 빈 주석도 인라인으로 씁니다. 자세한 조건은 [Markdown 쓰기 손실 경고](../markdown-bridge.md#markdown-쓰기-손실-경고), 코드 해석은 [경고 안내](results-and-errors.md)를 참고하세요.

styled 쓰기는 각주·미주의 실제 목록·이어지는 문단·제목·코드·표·그림을 정의 안에 보존합니다. 메모 밖 중첩 주석은 별도 참조·정의로 쓰고, 보존한 중첩 발생처마다 `PLACEMENT_INCOMPATIBLE`을 냅니다. 다만 원래 빈 주석은 생략하며, 원래 빈 주석은 아니지만 그린 본문이 빈 중첩 주석(LF·CR·비분리 공백·책갈피만 있는 경우 등)은 `(주: …)` 인라인 표현으로 쓰고 `REPRESENTATION_LOST`의 `container_flattened`를 냅니다. 쓰기 경고는 원래 Core run 경로를 가리키며 Rust에서는 `path: Some(…)`, `range: None`입니다. 메모 본문 안 주석은 기존 `(주: …)` 표현을 유지합니다. `.report["warnings"]`의 기존 형식은 유지됩니다.

```python
doc = hwpforge.Document.open("hancom.hwpx")
styled = doc.to_md()                       # mode="styled": 스타일 frontmatter 유지
lossy = doc.to_md(mode="lossy")            # Markdown 이 못 담는 것은 버리고 warnings 로 알림
print(lossy.text[:200])
print(styled.report["warnings"], lossy.report["warnings"])
print(lossy.report["mode"], list(lossy.report["images"].keys()))
```

- `mode="lossless"`는 [보존 범위](../markdown-bridge.md#lossless-보존-범위)의 보존 목록은 보존하고, 거부 목록에 든 개체가 있으면 `ENCODE_FAILED`로 거부하며, 그 밖의 값(문단 스타일, 머리말 등)은 거부 없이 빠질 수 있습니다. 이 출력은 보존 범위를 확인하는 기계용 보기라 `convert_md`가 `MD_DECODE_FAILED`로 거부하므로, 왕복 편집에는 `to_json`/`from_json`을 사용하세요.
- 보고서의 `images`는 문서가 참조한 이미지의 `{키: 바이트}`입니다. Markdown 텍스트가 그 키를 가리키므로, 파일로 저장할 때 같은 이름으로 옆에 써 두면 됩니다.

## `to_json` · `from_json` — 전체 문서를 JSON으로

```python
import json

exported = doc.to_json()                            # styles=True 가 기본
document = json.loads(exported.text)                # 키: format_version, document, styles
print(exported.report["document"] == document)      # 같은 내용을 dict 로도 줍니다

rebuilt = hwpforge.from_json(exported.text, base=doc)
print(rebuilt.report["paragraphs"], [w["code"] for w in rebuilt.report["warnings"]])
# 3 []
```

- `to_json`의 JSON은 문서 전체와 style store이며, 표 셀에 격자 주소가 붙어 있습니다. `styles=False`는 구조만 내보냅니다.
- `from_json`은 그 JSON을 **다시 인코드**해 새 문서를 만듭니다. `base`를 주면 이미지 바이너리와, 바뀌지 않은 문단의 줄 조판 캐시를 그 문서에서 가져옵니다. `base` 없이 이미지가 있는 문서를 재구성하면 이미지가 빠집니다. 스타일은 `base`에서 오지 않습니다. 값이 있는 `style_ref`가 하나라도 있으면 JSON의 `styles`가 필요해서 `styles=False`로 내보낸 JSON은 `base`를 줘도 거부됩니다. 모든 `style_ref`가 `null`이면 기본 프리셋으로 재구성합니다.
- 원본 호환 플래그 보존은 base 포함 경로를 사용합니다. base 없이 WordCompatible JSON을 복원하면 원본의 빈·부분 플래그가 생성용 35개 묶음으로 바뀝니다. base 포함 편집에서는 JSON 모드가 base와 다르면 거부하며, Word base에 모드가 누락된 JSON도 거부합니다.
- 새 HWPX 생성이나 DOCX 변환은 항목별 번호·글머리표 표현을 보존하려고 출력 정의를 나눌 수 있습니다. `result.report["warnings"]`의 `LIST_NUMBERING_SPLIT`은 현재 번호와 표현이 보존된 성공 결과에도 나타납니다. 번호 목록의 나뉜 구간은 시작값이 고정되므로 앞 구간을 편집한 뒤 뒤 구간 번호를 확인하십시오. `base`를 사용하는 원본 보존 편집은 분리를 적용하지 않으며, 표현 충돌은 기존 의미 손실 정책을 따릅니다.

  `result.report["warnings"]`의 `LIST_NUMBERING_SPLIT`은 HWPX 출력 단계의 표현 분리이고, `DOCX_VALUE_APPROXIMATED`의 `context.loss="list_numbering_split"`은 Word 목록을 가져오는 단계의 번호 정의 분리입니다. 법률식 번호, 표 주변의 번호, 14개마다 처음으로 돌아가는 가나다 번호의 값을 보존하는 데 필요한 경우 번호 정의를 나누며, 나뉜 구간의 시작값은 고정됩니다. 같은 구간 안에서는 항목을 삽입·삭제하면 뒤 번호가 진행하지만, 한 구간의 편집이 다른 구간의 시작값에 자동 반영되지는 않습니다. 편집 뒤 번호를 확인하십시오. 수정한 원본 DOCX를 다시 가져오면 원본 순서에서 번호 값을 새로 계산합니다.

- base 모드 불일치는 거부합니다. 그 밖의 생성은 fail-closed가 아닙니다: 의미가 손실돼도 거부하지 않고 `warnings`에 실어 돌려줍니다. 위 예제는 내용을 바꾸지 않아 `base` 바이트가 그대로 돌아오므로 경고가 없습니다. 내용을 바꾸면 줄 조판 캐시를 잃은 문단마다 `LAYOUT_CACHE_DROPPED`가 나옵니다(한컴에서 다시 저장하면 복원). `base`가 없으면 캐시를 싣지 않습니다.
- 내용이 바뀌면 한컴 저장 문서의 `Preview/*`·`container.rdf` 엔트리는 `base`를 줘도 승계되지 않습니다(경고 없음). 텍스트만 바꿀 거라면 `export_section` → `patch`로 관련 없는 내용을 유지할 수 있습니다. 기존 한컴 미리보기가 있던 문서에서 내용을 실제로 바꾸면 미리보기와 그 연결 정보가 제거되고 `PREVIEW_REMOVED`가 나옵니다. 머리글 정규화 등 문서 재인코드가 필요한 경우는 이 보장 밖입니다.
- JSON이 문서가 아니면 `JSON_PARSE_FAILED`. 스키마는 `hwpforge.schema(kind="exported-document")`.
- JSON 에 `"format_version": 3` 가 붙고 문단 여백과 탭 위치는 `{"unit": "hwpunit" | "char", "value": 정수}` 입니다. 이전 판이 내보낸 버전 없는 JSON 은 탭 위치가 있으면 `LEGACY_JSON_TABS` 로 거부되고, 없으면 여백을 풀어 읽으며 `LEGACY_PARAGRAPH_MEASURES` 경고를 냅니다. 원본에서 `to_json` 을 다시 실행하십시오. 자세한 규칙은 CLI 레퍼런스의 `to-json` 절에 있습니다.

전체 JSON(`document`/`styles`)과 구역 JSON(`section_index`/`section`/`styles`/`preservation`)은 서로 다른 스키마입니다 — 전자는 `from_json`, 후자는 `patch`가 읽습니다.

## `convert_docx` — Word 최소 줄 간격

`CONTENT_LOST` / `atleast_minimum` / `replace_with_percentage`: 최소 줄 간격을 백분율로 바꿔 원래 최소 높이를 잃습니다. [최소 줄 간격 안내](../docx-import.md#최소-줄-간격)를 확인합니다.

## `convert_hwp5` — 옛 `.hwp`를 HWPX로

```python
with open("old.hwp", "rb") as handle:
    converted = hwpforge.convert_hwp5(handle.read())
print(len(converted.document), [w["code"] for w in converted.report["warnings"]])
converted.document.save("old.hwpx")
```

- `convert_hwp5`의 인자는 파일 경로가 아니라 **바이트**입니다. 지원 읽기·편집 연산은 `Document.open("old.hwp")`으로 연 입력도 자동 변환합니다. HWP5 디코드 실패는 `HWP5_DECODE_FAILED`입니다.
- 보고서의 `warnings`에 HWP5가 가졌지만 HWPX로 옮기지 못한 것이 전부 나옵니다.
- 기본값(`carry_layout_cache=True`)은 한컴이 계산해 둔 줄 조판 캐시를 함께 옮깁니다. 결과가 원본의 줄 나눔 자리를 담고, PDF 렌더는 이 캐시를 재생합니다(아래). 줄 시작 자리를 정확히 옮길 수 없는 문단은 캐시를 버리고 `LAYOUT_CACHE_DROPPED`로 알립니다. 캐시 없이 쓰려면 `carry_layout_cache=False`를 줍니다.

## `convert_docx` — Word DOCX 가져오기

```python
from pathlib import Path
import hwpforge

result = hwpforge.convert_docx(Path("report.docx").read_bytes())
for warning in result.report["warnings"]:
    print(warning["code"], warning["message"], warning.get("context"))
result.document.save("report.hwpx")
```

`convert_docx(data: bytes) -> DocumentResult[ImportReport]`는 HWPX 문서와 `sections`, `paragraphs`, `warnings` 보고서를 돌려줍니다. 문단 수는 모든 구역의 최상위 본문 문단 합입니다. 빈 경고도 `[]`로 존재합니다. 디코드·투영·출력 순서와 경고 발생 수를 유지합니다. 입력 오류는 `DOCX_DECODE_FAILED`이며 `hint`를 확인합니다.

바이트 입력에는 원본 파일 정체성이 없으므로 다른 경로에 저장합니다. `accept_conversion_loss`는 이 함수의 인자가 아닙니다. [보존 범위와 손실](../docx-import.md)을 확인합니다. DOCX 변환 결과의 PDF 출력을 보장하지 않습니다.

## `to_pdf` — PDF 렌더

렌더는 문서에 저장된 조판을 **재생**합니다(다시 계산하지 않습니다). 그래서 조판 캐시가 있는 문서만 렌더 대상입니다: 한컴이 저장한 HWPX, 그리고 `convert_hwp5`로 캐시를 옮긴 HWPX(기본값). Markdown이나 `base` 없는 JSON에서 생성한 문서는 캐시가 없어 `PDF_RENDER_FAILED`입니다.

캐시가 있어도 아직 재생하지 못하는 내용이 있습니다. 한컴이 저장한 문서라도 아래 경우는 실패하고, **한컴에서 다시 저장해도 풀리지 않습니다.**

| `cause["code"]`       | 언제                                                                                                                                                         | 예                                     |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------- |
| `INVALID_CACHE`       | 문단 안에 재생하지 못하는 요소(각주·수식·상호참조 등 일부 필드·차트·도형 등)가 있음. 누름틀·하이퍼링크는 저장 방식에 따라 다르고, 메모만으로는 거부되지 않음 | 상호참조·각주·수식이 든 문단           |
| `UNSUPPORTED_CONTENT` | 아직 지원하지 않는 배치 — `cause["kind"]`가 무엇인지 말함                                                                                                    | `kind == "non-default table position"` |

이 경우에 걸리는 문서는 한컴에서 PDF로 저장하세요.

```python
with open("old.hwp", "rb") as handle:
    carried = hwpforge.convert_hwp5(handle.read()).document

try:
    pdf = carried.to_pdf(font_dirs=["/Library/Fonts/Hancom"])
    print(pdf.report["pages"])
    with open("old.pdf", "wb") as out:
        out.write(pdf.data)
except hwpforge.HwpForgeError as exc:
    print(exc.code, exc.cause)
    # PDF_RENDER_FAILED {'stage': 'render', 'code': 'FONT_UNRESOLVED'}      ← 글꼴을 못 찾음
    # PDF_RENDER_FAILED {'stage': 'render', 'code': 'NO_RENDERABLE_CACHE', 'location': 's0'}  ← 캐시 없음
    # PDF_RENDER_FAILED {'stage': 'render', 'code': 'INVALID_CACHE'}        ← 재생할 수 없는 요소가 든 문단
```

- 글꼴은 기본 fail-closed입니다: 문서가 이름 붙인 글꼴 face를 `font_dirs` 안에서 찾지 못하면 추측하지 않고 실패합니다(`cause["code"] == "FONT_UNRESOLVED"`). `degraded=True`는 대체 글꼴로 렌더하며, 결과의 모양이 달라집니다.
- `discovery`는 `font_dirs` 밖을 더 볼지의 선택입니다: `"explicit"`(기본, 결정적) · `"hancom"`(한컴 설치 글꼴 위치) · `"platform"`(OS 글꼴).
- `font_dirs`는 시퀀스여야 합니다. 문자열 하나를 주면 한 글자짜리 디렉터리들로 읽히는 대신 `TypeError`로 거부됩니다.
- `partial_cache_reject=True`는 캐시가 일부만 있는 문서를 다시 배치하지 않고 거부합니다.
- 실패의 두 번째 분류는 `exc.cause`에 옵니다(`stage`·`code`·`kind`·`location`). `exc.hint`는 캐시가 없는 경우(`NO_RENDERABLE_CACHE`·`MISSING_LAYOUT_CACHE`, 한컴 재저장), 지원하지 않는 내용(`UNSUPPORTED_CONTENT`, 한컴에서 PDF 저장), 캐시가 재생과 맞지 않는 경우(`INVALID_CACHE`, 재저장 또는 메시지가 가리키는 내용에 따라 한컴 PDF 저장)만 가르고 그 밖에는 같은 문장이므로, 무엇을 할지는 `cause["code"]`로 가르세요: `FONT_UNRESOLVED`는 `font_dirs`·`discovery`, `NO_RENDERABLE_CACHE`·`MISSING_LAYOUT_CACHE`는 한컴에서 다시 저장, `INVALID_CACHE`·`UNSUPPORTED_CONTENT`는 위 표.

## `templates` · `schema`

```python
for preset in hwpforge.templates()["presets"]:
    print(preset["name"], preset["description"], preset["font"], preset["page_size"])

schema = hwpforge.schema(kind="exported-section")   # "document" | "exported-document" | "exported-section"
print(schema["title"], list(schema["properties"])[:4])
```

두 함수의 결과에는 `warnings`가 없습니다. `schema`는 JSON Schema `dict`이며 키는 스키마 자신의 것입니다.

스타일 참조는 `style_ref`와 `styles.style_positions`를 함께 보존하세요. styles 없는 독립 import에서 non-null 참조는 오류입니다. 명시 v2 입력은 위치 의미로 v3에 이행합니다.

Word 목록은 정렬, 번호 뒤 탭·공백·없음, 수준 번호 탭과 번호 전용 문자 서식을 전달합니다. 공백 폭은 측정 비율로 근사합니다. 번호 글꼴·크기 때문에 Word의 첫 줄이 높아지면 그 차이를 문단 앞 간격으로 근사하고 본문 줄 높이는 바꾸지 않습니다(`list_marker_line_height` 경고). 후속 줄 위치는 Word의 왼쪽 들여쓰기로 보존합니다. 후속 줄이 번호 칸의 왼쪽 끝보다 왼쪽이면 표시 동작이 미측정이라 `list_marker_continuation` 손실 경고를 냅니다. 고정 칸을 넘는 번호와 같은 번호 수준의 문단별 배치 충돌도 경고를 확인하세요. 걸침 0의 decimal 숫자·점과 Symbol 글머리는 기본 탭 설정을 적용하며, 글꼴별 폭·셀·다단 원점·가운데 정렬은 근사입니다. 오른쪽 정렬은 anchor를 탭 후보로 사용합니다. 새 HWPX 생성은 보존 가능한 head 차이를 정의 분리로 표현합니다. 원본 보존 편집과 나눌 수 없는 정의는 문서 첫 사용처의 head와 상대 margin 이동량을 적용하며, head나 상대 margin 이동이 실제로 다를 때만 `list_marker_conflict` 의미 손실을 보고합니다. 의미 손실이 있는 원본 보존 편집은 거부됩니다.

정의 상한으로 추가 분리를 못 하면 기존 활성 정의를 유지하고 남는 값·형식 차이를 `list_numbering_budget`으로 알립니다. 필요한 사본을 얻지 못한 법률식 문단이 원래 참조 형식으로 나갈 때는 `list_number_legal`도 알립니다. 복합·비십진 번호의 0값 근사는 `list_number_zero`로 알립니다. `list_numbering_budget`은 그룹당 한 번 기록하므로 경고 횟수로 영향 문단 수를 알 수는 없습니다.
