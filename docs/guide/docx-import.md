# Word DOCX 가져오기

Word의 `.docx` 문서를 본문 재편집용 `.hwpx`로 가져옵니다. DOCX는 전용 변환으로 HWPX를 만든 뒤 읽기·편집 연산에 전달합니다. DOCX 저장과 ODT 가져오기는 지원하지 않습니다.

DOCX 가져오기(`convert-docx`, Python `convert_docx`, MCP `hwpforge_convert_docx`)는 이 기능이 포함된 릴리스에서 쓸 수 있습니다. 명령·함수·도구가 없으면 `hwpforge --version`으로 버전을 확인하고 업그레이드합니다.

## CLI

```console
hwpforge --json convert-docx report.docx -o report.hwpx
hwpforge inspect report.hwpx
```

문서 내용으로 입력 형식을 확인합니다. 결과는 HWPX이며 원본과 다른 경로에 저장합니다. `--json` 성공 결과는 `sections`, `paragraphs`, `warnings`를 담습니다. `paragraphs`는 모든 구역의 최상위 본문 문단 합이며 표 셀과 머리말·꼬리말 문단을 포함하지 않습니다. 변환 뒤의 편집에는 각 연산의 입력 검사와 손실 정책이 그대로 적용됩니다.

## Python

```python
from pathlib import Path
import hwpforge

result = hwpforge.convert_docx(Path("report.docx").read_bytes())
for warning in result.report["warnings"]:
    print(warning["code"], warning["message"], warning.get("context"))
result.document.save("report.hwpx")
```

`convert_docx(data: bytes)`는 `DocumentResult[ImportReport]`를 돌려줍니다. 보고서는 `sections`, `paragraphs`, `warnings`를 담으며 경고가 없으면 `warnings`는 빈 배열입니다. 바이트 입력에는 원본 파일 정체성이 없으므로 호출자가 출력 경로를 구분합니다. `accept_conversion_loss`는 HWP5 편집의 옵션이며 DOCX 가져오기 옵션이 아닙니다.

## MCP

도구 `hwpforge_convert_docx`에 필수 입력 `file_path`와 `output_path`를 전달합니다. 출력 경로는 `.hwpx`로 끝나야 합니다.

```json
{
  "file_path": "report.docx",
  "output_path": "report.hwpx"
}
```

응답의 `data`에는 `output_path`, `size_bytes`, `sections`, `paragraphs`와 경고가 있을 때 `warnings`가 들어갑니다. `summary`는 변환과 경고를 요약하고 `next`는 후속 읽기·검사 도구를 안내합니다. 경고의 순서와 문맥은 CLI·Python과 같습니다.

## 보존·근사·제외·거부

| 구분 | 범위                                                                                                                          |
| ---- | ----------------------------------------------------------------------------------------------------------------------------- |
| 보존 | 문단·글자 모양·지원 목록·표·쪽 설정, 문서 내부 PNG/JPEG 인라인 그림, 기본(default) 머리말·꼬리말 텍스트                       |
| 보존 | 본문·표 셀의 한 문단 조각에서 표시 글자의 유효 모양이 하나이고 대상이 절대 http·https·mailto 주소인 단순 링크                 |
| 근사 | 자격 있는 영문 최소 줄 간격의 백분율 출력, 지원 밖 표 테두리, 첫 쪽·짝홀 머리말 구분, 지원 밖 그림 효과 등 경고에 명시된 항목 |
| 제외 | 표·셀 배경, 머리말·꼬리말의 표·그림·번호 표지, 떠 있는 그림·외부 그림·지원하지 않는 그림 형식                                 |
| 거부 | 변경 추적이 남은 문서, 암호화·Strict DOCX, 잘못된 패키지·XML, 자원 한도 초과                                                  |

원본과 조판·쪽 수가 같다고 보장하지 않습니다. PDF 출력도 보장하지 않습니다. 변환 결과의 경고에서 바뀌거나 제외된 내용을 확인합니다.

### 제목·표·목록

개요 수준과 번호가 함께 지정된 제목은 개요 수준을 유지하고 번호를 빼며 `DOCX_HEADING_NUMBER_LOST`를 알립니다.

가나다(`ganada`)와 ㄱㄴㄷ(`chosung`) 번호 목록을 가져옵니다. Word의 가나다 번호는 14번째 `하` 다음에 다시 `가`부터 시작하고, 한컴의 가나다 번호는 `하` 다음에 `거`로 이어집니다. 그래서 다시 시작하는 자리마다 시작값이 고정된 별도 번호 정의로 나눕니다. `DOCX_VALUE_APPROXIMATED`의 `list_numbering_split` 경고로 이 편집 제약을 알립니다. 한컴에서 한 구간의 항목을 추가하거나 지워도 다른 구간의 번호는 자동으로 이어지지 않습니다. ㄱㄴㄷ 번호는 한컴의 진행을 그대로 쓰고 나누지 않습니다.

`koreanDigital`·`koreanCounting`·`koreanLegal`·`koreanDigital2` 등 지원하지 않는 번호 형식은 본문을 남기고 번호를 제외하며 `DOCX_LIST_NUMBERING_LOST`로 알립니다. 값 0의 가나다·ㄱㄴㄷ는 기존 비십진 번호와 같이 양수 출력으로 근사하고 `list_number_zero` 경고를 냅니다.

표의 테두리 없음은 유지합니다. 지원 범위를 벗어난 테두리는 기본 선으로 근사하고 `DOCX_TABLE_BORDER_APPROXIMATED`를 알립니다. 표·셀 배경은 제외하고 `DOCX_CONTENT_LOST`를 알립니다. 표와 목록을 편집한 뒤에는 번호 진행과 배치를 확인합니다.

### 링크

보존되는 단순 외부 링크에는 주소의 `#위치`도 포함합니다. Word가 http·https 외부 주소와 위치를 나눠 저장한 경우에도 합쳐 보존합니다. 별도 위치를 합칠 때 주소에 이미 위치가 있거나 합친 주소에 공백·제어 문자·역슬래시가 있거나 별도 위치에 `#`가 있으면 대상을 제외합니다.

유효 모양이 다른 혼합 서식 링크·문서 안 책갈피 이동·상대 주소는 글자를 유지하고 `DOCX_LINK_TARGET_OMITTED`를 알립니다. 그림 링크는 그림 처리 결과와 별개로 링크 대상 손실을 알립니다. 머리말·꼬리말 링크도 표시 글자만 유지합니다. 링크 주소를 방문하거나 외부 그림을 내려받지 않습니다.

### 머리말·꼬리말과 쪽 번호

기본(default) 머리말·꼬리말을 가져옵니다. 참조가 생략된 구역은 앞 구역의 기본 내용을 상속하며, 명시한 빈 내용은 비웁니다. 활성 첫 쪽·짝홀 구분은 기본 내용을 모든 쪽에 적용하는 방식으로 근사하며 `DOCX_PAGE_LAYOUT_APPROXIMATED`를 알립니다. 기본 내용이 없으면 첫 쪽·짝수 쪽 내용을 대신 만들지 않습니다.

머리말·꼬리말의 표·그림·번호 표지는 제외합니다. 기본 머리말·꼬리말의 단순 PAGE는 다음 조건을 만족하면 자동 쪽 번호로 옮깁니다.

| 조건                                                                                                                         | 처리                                                                                    |
| ---------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------- |
| `PAGE` 또는 `PAGE \* MERGEFORMAT` 하나, 잠금·중첩 없음, 지원되는 구역 쪽 번호 설정, 저장 결과가 숫자·공백이며 유효 모양 하나 | 자동 현재 쪽 번호                                                                       |
| 전체 쪽 수(`NUMPAGES`), 지정 시작 번호·다른 번호 형식, 잠금·중첩·복잡한 필드, 혼합 모양                                      | 저장 결과와 필드 경고                                                                   |
| 저장 결과 없음                                                                                                               | 허용되는 단순 PAGE는 자동 쪽 번호, 그 밖의 필드는 빈 글자와 `DOCX_FIELD_RESULT_MISSING` |

### 그림·필드·내용 컨트롤

문서 내부 PNG/JPEG 인라인 그림을 가져옵니다. 떠 있는 그림·외부 그림·지원하지 않는 형식은 제외하며, 지원하지 않는 효과는 원래 그림 상자에 근사하고 경고합니다.

필드의 저장 결과와 내용 컨트롤의 표시 내용은 남기며, 계산·잠금·바인딩·체크 동작은 복원하지 않습니다. 단순 PAGE는 위 조건의 예외입니다. 대체 본문(`AlternateContent`)은 첫 Fallback을 선택하고 `DOCX_ALTERNATE_CONTENT_SELECTED`를 알립니다.

### 자동 줄 간격

가져온 번호 없는 자동 줄 간격 문단 중 원래 배수가 100% 이상이고 모든 글자 run이 영문 글자이고 같은 측정 영문 글꼴(Cambria·Calibri)의 보통체로 크기만 다르며 빈 논리 줄이 없고 끝 표시가 마지막 글자와 같은 모양인 일부 문단의 줄 높이를 백분율로 근사합니다. 다른 글꼴이 섞인 문단은 원래 줄 간격을 유지합니다. 저장 후 글꼴을 바꾸거나 지원 범위 밖의 내용을 추가하면 Word와 줄 높이가 달라질 수 있습니다.

### 최소 줄 간격

일부 비번호 Cambria·Calibri 영문 최소 줄 간격은 가져오기 직후 줄 진행을 근사하기 위해 백분율로 출력합니다. `CONTENT_LOST`의 `context.loss="atleast_minimum"`·`action="replace_with_percentage"` 경고가 있는 문단은 HWPX에서 원래 최소 높이를 유지하지 않으며, 글꼴 크기를 줄이면 줄 간격도 줄어듭니다. 번호·혼합 글꼴·빈 논리 줄·측정하지 않은 글꼴 등 제외된 문단과 개선 조건을 만족하지 않는 문단은 원래 줄 간격 규칙을 유지합니다. 저장된 HWPX를 다시 읽어 편집하면 출력 백분율을 유지하며 이 가져오기 보정과 최소값 손실 경고는 반복하지 않습니다.

경고는 변경 문단마다 `format="hwpx"`, `stage="encode"`, `part`, `location`을 담습니다. 각 경고의 논리 발생 수는 1이며 JSON의 `count` 키는 생략됩니다.

### 글꼴 선택

Word가 글자마다 고른 글꼴을 한글의 언어별 글꼴 칸에 반영합니다. 같은 칸에 다른 글꼴이 필요하면 안전한 경계에서 텍스트 조각을 나눕니다. 예를 들어 `ascii=Arial`, `hAnsi=Cambria`, `eastAsia=맑은 고딕`이고 hint가 없는 `Abc é 한`은 `Abc`를 Arial, `é`를 Cambria, `한`을 맑은 고딕으로 옮깁니다.

다음 경우에는 원래 출력을 유지하거나 Word와 표시가 다를 수 있습니다.

- 나누면 글자 모양이 깨질 수 있는 경계에서는 나누지 않고 원래 글꼴을 유지하며 `CONTENT_LOST`(`font_split_unsafe`)를 알립니다. 다른 문자 체계의 글자, 결합 부호, 이체 선택자 등과 붙은 자리가 여기에 해당합니다. `ascii`와 `hAnsi`가 달라도 나눌 수 없는 자리에서는 원래 영문 칸의 글꼴을 유지합니다.
- 한글의 어느 언어 칸으로 그려지는지 확인하지 않은 글자는 원래 칸을 유지합니다. 요청 글꼴을 반영하려면 칸을 바꿔야 하는 경우 `CONTENT_LOST`(`font_slot_unverified`)를 알립니다.
- 복합 문자 글꼴을 강제한 run(`cs`·`rtl`)은 Word에서 run 전체를 복합 문자 글꼴로 그립니다. 복합 문자용 크기·굵기·기울임이 일반 글자와 다르면 이를 한글에 옮기지 못해 원래 출력을 유지하고 `DOCX_SCRIPT_FORMAT_COLLAPSED`를 알립니다. 복합 문자용 크기가 없으면 일반 크기를 대신 쓰지 않으므로 이 경우에도 글꼴 교정을 적용하지 못할 수 있습니다. 오른쪽에서 왼쪽으로 쓰는 순서는 지원하지 않습니다.
- 요청한 글꼴에 글자가 없을 때 쓰는 대체 글꼴은 Word와 한글이 서로 다르게 고르므로 맞추지 않습니다.

하이퍼링크의 글꼴은 표시 글자 전체를 하나의 글자 모양으로 표현할 수 있을 때만 바꿉니다. 여러 글자 모양이 필요하면 원래 글꼴을 유지합니다.

### 거부된 입력

변경 추적이 남은 문서는 `DOCX_DECODE_FAILED`로 거부합니다. Word에서 변경 내용을 수락한 뒤 다시 시도합니다. 오류의 `hint`에서 복구 방법을 확인합니다.

## 경고 읽는 법

경고에는 `code`, `message`와 선택적인 `hint`, `context`가 있습니다. DOCX 디코드 경고의 `context`에는 `format: "docx"`, `stage: "decode"`, 첫 `part`·`location`, `loss`·`action`이 들어갑니다. 같은 경고가 여러 번 나오면 총 발생 수 `count`가 들어가며, 한 번이면 `count` 키가 생략됩니다(키가 없으면 1회). 위치를 모르면 해당 키는 생략됩니다. 같은 코드·손실·처리의 반복은 첫 위치와 총수로 묶으므로 경고 배열 길이가 발생 수는 아닙니다. 투영·HWPX 출력 경고도 이어서 확인합니다.

글꼴 투영의 `CONTENT_LOST`는 위치마다 기록하며 `context`가 없습니다. `message`가 `font_split_unsafe lost at …`로 시작하면 안전하게 나눌 수 없어 원래 글꼴을 유지한 것이고, `font_slot_unverified lost at …`로 시작하면 출력 언어 칸이 확인되지 않아 원래 칸을 유지한 것입니다. 디코드 단계의 `DOCX_SCRIPT_FORMAT_COLLAPSED`는 서로 다른 문자별 글꼴·크기·효과를 사용 가능한 칸으로 줄였다는 알림이며, 뒤의 글꼴 투영에서 교정할 수 있는 글자도 포함할 수 있습니다.

Rust에서는 `ops-docx` feature의 `hwpforge::ops::convert_docx(&bytes)`를 사용합니다. 반환된 `ImportOutput.bytes`를 저장하고 `meta()`로 바이트 없는 `ImportMeta`를 얻습니다. `full`에는 `ops-docx`가 포함되지 않습니다.
