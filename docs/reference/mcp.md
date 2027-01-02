# MCP 서버 레퍼런스

`hwpforge-mcp`는 HwpForge의 [MCP](https://modelcontextprotocol.io/) 서버입니다. MCP 지원 AI 도구가 한글 문서를 직접 만들고 읽고 편집할 수 있도록 도구 20개, 리소스 4개, 프롬프트 3개를 노출합니다.

모든 도구는 `{ data, summary, next }` 3층 출력 형식을 씁니다. 파일은 대부분 경로로 주고받으며(예외: `hwpforge_convert`는 `is_file: false`로 Markdown을 인라인으로 받고, `hwpforge_to_json`은 `output_path` 없이 JSON을 인라인으로 돌려주고, `hwpforge_diff`는 `output_path` 없이 보고서를 인라인으로 돌려주며, `hwpforge_from_json`은 JSON을 `structure` 문자열로 받습니다), 실패는 오류 응답(`CallToolResult::error`)으로 돌아옵니다.

## 등록

### npm (권장, Rust 툴체인 불필요)

`npx -y`가 플랫폼에 맞는 바이너리를 내려받습니다.

```console
# 현재 프로젝트에서만
claude mcp add hwpforge -- npx -y @hwpforge/mcp

# 모든 프로젝트에서 (user 범위)
claude mcp add --scope user hwpforge -- npx -y @hwpforge/mcp
```

프로젝트 루트의 `.mcp.json`에 직접 적어도 됩니다.

```json
{
  "mcpServers": {
    "hwpforge": {
      "command": "npx",
      "args": ["-y", "@hwpforge/mcp"]
    }
  }
}
```

Claude Code의 MCP 서버는 `claude mcp add` 또는 `.mcp.json`으로 등록합니다. `.claude/settings.json`에 적어도 MCP 서버로 읽히지 않습니다.

### Cargo

```console
cargo install hwpforge-bindings-mcp
claude mcp add hwpforge hwpforge-mcp
```

crates.io 패키지 이름은 `hwpforge-bindings-mcp`이고 설치되는 바이너리 이름은 `hwpforge-mcp`입니다(`[[bin]] name = "hwpforge-mcp"`).

### npm 패키지 구성

`@hwpforge/mcp`는 플랫폼별 패키지를 optionalDependencies로 가진 기본 패키지입니다. 플랫폼 패키지는 `.github/workflows/npm-publish.yml`의 빌드 매트릭스와 같은 다섯 개입니다.

| 플랫폼 패키지 접미사 | Rust 타깃                   |
| -------------------- | --------------------------- |
| `darwin-arm64`       | `aarch64-apple-darwin`      |
| `darwin-x64`         | `x86_64-apple-darwin`       |
| `linux-x64`          | `x86_64-unknown-linux-gnu`  |
| `linux-arm64`        | `aarch64-unknown-linux-gnu` |
| `win32-x64`          | `x86_64-pc-windows-msvc`    |

패키지 이름은 `@hwpforge/mcp-<접미사>` 형태입니다. 게시는 npm Trusted Publishing(OIDC)만 씁니다.

## 도구

표의 `(.hwpx)`는 그 `output_path`가 `.hwpx`로 끝나야 한다는 표시입니다. 이 확장자 검사는 `hwpforge_convert_docx`·`hwpforge_convert`·`hwpforge_from_json`·`hwpforge_restyle`·`hwpforge_fill`·`hwpforge_set_cell`·`hwpforge_patch`·`hwpforge_stamp`에 있고, `hwpforge_insert_para`·`hwpforge_delete_para`에는 없습니다. `hwpforge_to_json`의 `output_path`는 `.json`으로 끝나야 합니다.

### 만들기 · 변환

| 도구                 | 용도                                                     | 매개변수                                                                                                                |
| -------------------- | -------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| `hwpforge_convert`   | Markdown을 HWPX로 변환합니다                             | `markdown`(파일 경로 또는 인라인 내용), `is_file`(기본 `true`), `output_path`(.hwpx), `preset`(기본 `default`)          |
| `hwpforge_to_json`   | HWPX를 편집용 JSON으로 내보냅니다                        | `file_path`, `section`(선택, 0부터), `output_path`(선택, `.json`으로 끝나야 함, 없으면 JSON을 응답에 인라인으로 돌려줌) |
| `hwpforge_from_json` | JSON(`ExportedDocument` 스키마)으로 HWPX를 직접 만듭니다 | `structure`(JSON 문자열), `output_path`(.hwpx)                                                                          |
| `hwpforge_to_md`     | HWPX를 Markdown으로 변환합니다                           | `file_path`, `output_dir`(선택, 기본값은 입력과 같은 디렉터리)                                                          |
| `hwpforge_restyle`   | 기존 HWPX에 다른 스타일 프리셋을 적용합니다              | `file_path`, `preset`, `output_path`(.hwpx)                                                                             |
| `hwpforge_templates` | 스타일 프리셋 목록을 돌려줍니다                          | `name`(선택, 프리셋 이름 필터)                                                                                          |

#### hwpforge_to_md

이 도구는 styled Markdown을 씁니다. 종류·소속·생략 손실은 `data.warnings`의 `{code,message,hint?}` 객체에서 `REPRESENTATION_LOST`와 원래 Core 위치를 담은 메시지로 받습니다. 원래 빈 일반 각주·미주는 참조·정의 없이 생략하고 번호를 소비하지 않습니다. 종류·이유와 적용 조건은 [Markdown 쓰기 손실 경고](../guide/markdown-bridge.md#markdown-쓰기-손실-경고)를 참고하세요.

styled 쓰기는 각주·미주의 실제 목록·이어지는 문단·제목·코드·표·그림을 정의 안에 보존합니다. 메모 밖 중첩 주석은 별도 참조·정의로 쓰고, 보존한 중첩 발생처마다 `PLACEMENT_INCOMPATIBLE`을 냅니다. 다만 원래 빈 주석은 생략하며, 원래 빈 주석은 아니지만 그린 본문이 빈 중첩 주석(LF·CR·비분리 공백·책갈피만 있는 경우 등)은 `(주: …)` 인라인 표현으로 쓰고 `REPRESENTATION_LOST`의 `container_flattened`를 냅니다. 쓰기 경고는 원래 Core run 경로를 가리키며 Rust에서는 `path: Some(…)`, `range: None`입니다. 메모 본문 안 주석은 기존 `(주: …)` 표현을 유지합니다. 경고는 기존 순서와 `data.warnings`의 `{code,message,hint?}` 형식을 유지합니다.

#### hwpforge_convert

`hwpforge_convert`가 Markdown을 읽으면서 허용하지 않는 링크 주소를 버리면 같은 경고 객체에 `REPRESENTATION_LOST`와 원문 UTF-8 바이트 범위가 남습니다.

일반 HTML 주석은 본문, 각주 정의, HTML 표 칸 안에서는 버리고 `REPRESENTATION_LOST`(`html_comment` / `comment_discarded`) 경고에 원문 바이트 범위를 남깁니다. HTML 표의 칸 사이에 놓인 주석은 오류입니다.

`hwpforge_convert`는 각주·미주 정의의 블록·링크·그림·표와 반복·유한 중첩 참조를 읽습니다. 정의 안 참조는 원문 사용처마다 `data.warnings`의 `{code,message,hint?}` 객체로 `PLACEMENT_INCOMPATIBLE`을 알립니다. 메시지 범위는 BOM·frontmatter를 포함한 전체 원문의 UTF-8 바이트이고 정의 복제로 늘지 않습니다. 경고의 기존 순서를 유지합니다. 순환·참조 사슬 32개 초과(Rust `E6003`)와 글·구조·복제 문자열을 센 문서당 8 MiB 예산 초과(`E6016`)는 기존 `MD_DECODE_FAILED`로 실패합니다. [지원 블록과 쓰기 제한](../guide/markdown-bridge.md#markdown-안의-html)을 참고하세요.

#### hwpforge_to_json

`hwpforge_to_json`의 인라인 응답은 직렬화된 응답이 1 MB 미만일 때만 가능하며, 더 큰 내보내기는 `OUTPUT_TOO_LARGE`로 거부되므로 `output_path`를 주세요. 전체 문서 내보내기는 `hwpforge_from_json`이, `section`을 준 내보내기는 `hwpforge_patch`가 읽습니다.

MCP `hwpforge_from_json`이나 Markdown으로 HWPX를 재생성할 때 원본 패키지의 서명·암호화 상태는 승계되지 않습니다.

### Word DOCX 가져오기

`hwpforge_convert_docx`는 필수 `file_path`(DOCX 경로), `output_path`(다른 `.hwpx` 경로)만 받습니다. Markdown 변환은 기존 `hwpforge_convert`를 사용합니다.

```json
{ "file_path": "report.docx", "output_path": "report.hwpx" }
```

`data`는 `output_path`, `size_bytes`, `sections`, `paragraphs`와 경고가 있을 때 `warnings`를 담습니다. `paragraphs`는 모든 구역의 최상위 본문 문단 합입니다. 경고 예시는 다음과 같으며 실제 `message`와 위치는 입력에 따라 달라집니다.

```json
{
  "code": "DOCX_LINK_TARGET_OMITTED",
  "message": "Hyperlink target discarded; run text retained (total 2 occurrences; first example only; subsequent locations omitted)",
  "context": {
    "format": "docx",
    "stage": "decode",
    "part": "body.xml",
    "location": "hyperlink#4",
    "loss": "hyperlink_target",
    "action": "keep_text",
    "count": 2
  }
}
```

`summary`에도 대표 경고를 알리고 `next`에 후속 검사 도구를 안내합니다. 디코드 경고의 `count`는 발생 수이며 첫 위치만 남깁니다. 글자별 글꼴을 언어 칸에 반영할 때 안전하게 나누지 못하면 원래 글꼴을 유지하고 `CONTENT_LOST`(`font_split_unsafe`)를, 출력 칸을 확인하지 못해 교정할 수 없으면 원래 칸을 유지하고 `CONTENT_LOST`(`font_slot_unverified`)를 위치마다 기록합니다. 복합 문자용 크기·효과의 차이는 `DOCX_SCRIPT_FORMAT_COLLAPSED`를 확인합니다. DOCX 거부는 `DOCX_DECODE_FAILED`로 전달합니다. [보존 범위와 손실](../guide/docx-import.md)을 확인합니다.

`CONTENT_LOST` / `atleast_minimum` / `replace_with_percentage`: 최소 줄 간격을 백분율로 바꿔 원래 최소 높이를 잃습니다. [최소 줄 간격 안내](../guide/docx-import.md#최소-줄-간격)를 확인합니다.

### 읽기 · 검사

| 도구                | 용도                                                                          | 매개변수                                                                                                    |
| ------------------- | ----------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| `hwpforge_inspect`  | 섹션·문단·표·이미지·차트·머리글/바닥글·쪽번호 개수와 디코드 경고를 돌려줍니다 | `file_path`, `styles`(예약 필드, 현재 무시됨)                                                               |
| `hwpforge_outline`  | 제목, 표, 이름 있는 누름틀, 책갈피의 내비게이션 맵                            | `file_path`                                                                                                 |
| `hwpforge_fields`   | 누름틀의 이름, 힌트, 현재 값, 채울 수 있는지 여부                             | `file_path`                                                                                                 |
| `hwpforge_read`     | 문단 범위, 표 격자, 필드 중 하나만 텍스트로 읽습니다                          | `file_path`, `section`, `paras`(`"A..B"` 또는 `"N"`), `table`, `field` — section/table/field 중 정확히 하나 |
| `hwpforge_diff`     | 두 HWPX를 semantic·package 두 채널로 비교합니다                               | `base_path`, `revised_path`, `output_path`(선택, 보고서가 인라인 1 MB를 넘으면 필수)                        |
| `hwpforge_validate` | HWPX 구조와 무결성을 검사합니다                                               | `file_path`                                                                                                 |

`hwpforge_validate`는 디코드할 수 없는 HWPX를 "유효하지 않은 문서" 판정이 아니라 `DECODE_FAILED` 오류로 알립니다. HWP5(.hwp)는 `HWP5_INPUT`입니다. MCP는 자동 변환하지 않으므로 CLI `hwpforge convert-hwp5 <in.hwp> -o <out.hwpx>` 또는 Python `convert_hwp5`로 먼저 변환하세요.

### 편집

| 도구                   | 용도                                                                  | 매개변수                                                                                                                                                        |
| ---------------------- | --------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `hwpforge_fill`        | 이름 있는 누름틀을 이름→값 맵으로 채웁니다(전부 성공하거나 전부 취소) | `file_path`, `values`(이름→값 맵), `output_path`(.hwpx)                                                                                                         |
| `hwpforge_set_cell`    | 표 셀을 논리 격자 주소로 편집합니다                                   | `file_path`, `specs`(셀 명세 배열: 표 순번 + `at {row,col}` / `right_of` / `below` + `text`), `output_path`(.hwpx)                                              |
| `hwpforge_patch`       | 섹션 하나를 편집한 JSON으로 교체합니다(텍스트 전용)                   | `base_path`, `section`, `section_json_path`, `output_path`(.hwpx)                                                                                               |
| `hwpforge_insert_para` | 기준 문단 앞뒤에 새 최상위 문단을 삽입합니다                          | `file_path`, `section`, `anchor`, `before`(기본 `false`), `text` 또는 `texts` 중 정확히 하나, `output_path`                                                     |
| `hwpforge_delete_para` | 최상위 본문 문단을 인덱스로 삭제합니다                                | `file_path`, `section`, `indices`, `output_path`                                                                                                                |
| `hwpforge_stamp_plan`  | 자리표시자 후보를 찾습니다                                            | `file_path`                                                                                                                                                     |
| `hwpforge_stamp`       | 승인된 명세로 자리표시자를 누름틀로 승격합니다                        | `file_path`, `specs`(텍스트 명세), `cells`(셀 명세), `source_sha256`(`cells`를 쓰면 필수), `output_path`(.hwpx), `manifest_path`(기본 `<output>.manifest.json`) |

전자서명·암호화 표지가 있는 문서는 편집할 수 없으며, 이 거부 오류는 decode 단계의 `DECODE_FAILED`로 보고됩니다.

편집 도구의 동작 규칙은 [CLI 레퍼런스](./cli.md)의 대응하는 명령(예: `hwpforge_insert_para`는 `insert-para`)과 같습니다. 주의할 점은 다음과 같습니다.

- 원문 보존 patch·fill과 원문 보존 경로로 처리되는 set-cell은, header가 옛 한컴의 직접 문단 치수·탭 정의 꼴로만 다르면 문서 전체를 다시 쓰지 않고 header를 바이트 그대로 둡니다. 이때도 입력을 읽으며 PARAGRAPH_MEASURE_NORMALIZED·CONTENT_LOST 경고가 날 수 있지만 출력에서 그 내용이 빠진다는 뜻은 아닙니다. 정의 번호를 다시 매겨야 하거나 그 밖의 header 차이가 있어 문서 전체를 다시 써야 하는 patch·fill은, 다시 쓰면 읽지 못한 내용을 잃게 되면 결과를 만들지 않고 `ENCODE_SEMANTIC_LOSS`로 거부합니다. 텍스트를 바꾸지 않은 patch도 이 경우 거부됩니다. `format_version`이 없는 이전 판 JSON으로 hwpforge_patch하면 문서 전체를 다시 쓰며, 입력에 읽지 못한 내용(CONTENT_LOST 등)이 있으면 결과를 만들지 않고 `ENCODE_SEMANTIC_LOSS`로 거부합니다. 구역을 다시 내보내 hwpforge_patch하세요.
- `hwpforge_patch`는 문단 구조를 바꾸지 못합니다. 의미 텍스트 슬롯의 개수나 경로가 다르면 거부되며, 문단 추가·삭제는 `hwpforge_insert_para`·`hwpforge_delete_para`, 표 셀은 `hwpforge_set_cell`, 구조가 바뀐 문서 재구성은 `hwpforge_from_json`을 씁니다.
- `hwpforge_delete_para`: 한컴 저장 HWPX에서도 검증 가능한 최상위 본문 평문·빈 문단을 삭제할 수 있습니다. 문단 번호는 입력 문서의 위치 기준입니다. 원문 보존 경로는 한 요청에 한 문단을 받아 대상 문단만 제거하며, 생존 문단의 줄 조판 캐시·표 높이·ID와 관련 없는 부속 데이터를 유지합니다. 위치에 따라 줄 폭이 바뀔 수 있어 남는 줄 조판 캐시의 안전성을 증명할 수 없는 문서는 원문 보존 삭제를 거부합니다. header가 옛 한컴의 직접 문단 치수·탭 정의 꼴로만 다른 문서도 이 경로로 지울 수 있습니다. header는 바이트 그대로 남고, 입력을 읽을 때 생긴 `PARAGRAPH_MEASURE_NORMALIZED` 경고는 그대로 보고될 수 있습니다. 기존 Preview와 관련 연결은 제거하고 `PREVIEW_REMOVED`를 알립니다. 한컴에서 다시 저장하면 미리보기가 만들어집니다. 무변경 왕복 비교 또는 ZIP carry 검사에 실패한 뒤 원문 보존 삭제가 거부되면, 도달한 문단·요청 규칙(범위 밖 구역·문단, 중복 대상, 참조, 보호 필드, 쪽·단 나누기, 빈 구역, 구역 속성 문단)의 코드를 반환합니다. 나머지 거부는 admission 코드(`INPUT_NOT_ROUNDTRIP_SAFE`, `INPUT_ENTRIES_NOT_CARRIED` 또는 해당 admission의 codec 코드)를 유지하고 메시지 끝에 `; source-preserving deletion: <사유>`를 붙입니다. 문서·구역 단위 한계가 먼저 발견될 수 있으므로 같은 쪽 나누기 문단도 문서에 따라 규칙 코드나 admission 코드로 거부될 수 있습니다. 다른 문단이 같은 사유로 거부된다고 보장하지 않습니다. 실패하면 출력 파일이 없으며, CLI 종료 코드는 보호 필드 거부가 2, 나머지 삭제 거부가 1입니다. 사유가 붙은 거부에는 삭제 전용 안내 하나만 제공하며 미리보기 후첨은 붙이지 않습니다.
- `hwpforge_insert_para`: 무변경 왕복 비교 또는 ZIP carry 검사만 실패하면 원문 보존 삽입을 시도합니다. 기존 문단은 유지하고 새 문단에 줄 조판 캐시를 넣지 않습니다. 거부 조건과 규칙 오류 예외는 [CLI 삽입 규칙](cli.md#insert-para)에서 확인합니다.
- 보존 범위 밖 `hwpforge_set_cell`은 왕복 안전한 입력만 편집합니다. 인코더가 ZIP 엔트리를 모두 실어 보낼 수 없는 문서, 곧 한컴이 저장하며 `Preview/*`와 `META-INF/container.rdf`를 더한 문서는 거부됩니다. 이런 문서에도 `hwpforge_to_json` + `hwpforge_patch`(텍스트)와 `hwpforge_fill`(누름틀)은 쓸 수 있습니다.
- `hwpforge_stamp`: 한컴에서 저장한 문서도 원문을 안전하게 고칠 수 있으면 stamp할 수 있습니다. 바꾸는 자리 밖의 본문 바이트와 header는 그대로 두고, 바꾼 문단과 영향을 받는 뒤 문단의 줄 배치 기록 및 기존 미리보기(Preview)는 지우며 `PREVIEW_REMOVED`를 알립니다. 원문을 안전하게 고칠 수 없으면 기존 입장 검사를 거쳐 문서 전체를 다시 씁니다. 그것도 안 되면 거부하고 입장 오류와 원문 보존이 안 되는 사유를 함께 알립니다. 읽지 못한 내용이 원문에 남는다고 확인할 수 없는 문서, 쪽 번호나 계산식처럼 저장된 값이 틀려질 수 있는 문서, 형광펜 안의 표시 등이 거부될 수 있습니다. 모든 후보를 `ignore`로 지정하면 원본과 같은 바이트를 냅니다.
- `hwpforge_stamp_plan`: 후보 목록은 `hwpforge_stamp`가 성공한다는 뜻이 아닙니다. 묶음 개체, 메모, 필드 주석, 바탕쪽 안의 표시는 후보에 나오지 않습니다.
- `hwpforge_stamp`는 `hwpforge_stamp_plan`이 준 후보 객체를 그대로 복사해 `action`(`{"field":{"name":"…"}}` 또는 `"ignore"`)만 더합니다. 지침 문맥의 후보는 자동 적용되지 않습니다.

산문 누름틀의 `hint`를 생략하면 누름틀 이름이 안내문이 되고, 원래 표시 글자는 내용으로 남습니다. 산문·칸의 안내문에서 이어진 CRLF·LF·CR과 앞뒤 ASCII 공백은 공백 하나로 바꾸며, 그 밖의 맨 앞·맨 뒤 공백과 탭·NBSP는 유지합니다. 고정폭 빈칸(U+001F)은 보통 공백으로 바꿉니다. 정리 뒤 XML 공백뿐인 산문 안내문은 빈 안내문으로 처리하고, 빈 칸 안내문은 거부합니다. 칸의 `hint`는 필수이며 `suggested_hint`는 공백을 정리한 라벨입니다.

요청한 모든 칸이 본문 직속 표의 한 문단·한 텍스트 run(빈 run 포함)이고 원문 위치와 header 보존을 확인할 수 있으면 텍스트 슬롯만 바꿉니다. 문단·표 속성과 슬롯 밖 미해석 원문은 유지합니다. 실제 값이 바뀌면 기존 Preview와 연결을 제거하고 `PREVIEW_REMOVED`를 알리며, 같은 값은 원본 바이트를 반환합니다. 입력 경고는 한 번 남으며 header 수선을 뜻하지 않습니다. 한 칸이라도 이 범위 밖이거나 텍스트 치환을 지원하지 않으면 파일 전체에 기존 왕복 안전성·패키지 보존 검사와 재인코드를 적용합니다. 주소 오류와 검증 실패는 오류로 끝납니다.

## 리소스

스타일 템플릿을 YAML(`application/x-yaml`)로 읽는 리소스 4개입니다. 프리셋 이름과 일치합니다(`crates/hwpforge-bindings-mcp/src/resources/mod.rs`).

| URI                            | 이름             |
| ------------------------------ | ---------------- |
| `hwpforge://templates/default` | Default Template |
| `hwpforge://templates/modern`  | Modern Template  |
| `hwpforge://templates/classic` | Classic Template |
| `hwpforge://templates/latest`  | Latest Template  |

## 프롬프트

워크플로 안내 프롬프트 3개입니다(`crates/hwpforge-bindings-mcp/src/prompts/mod.rs`).

| 이름                 | 제목                 | 인자                                                                                              |
| -------------------- | -------------------- | ------------------------------------------------------------------------------------------------- |
| `generate_proposal`  | 정부 제안서 생성     | `topic`(필수), `organization`(선택), `deadline`(선택, YYYY-MM-DD)                                 |
| `generate_report`    | 보고서 생성          | `topic`(필수), `author`(선택), `report_type`(선택: research / progress / analysis, 기본 research) |
| `convert_and_review` | 문서 편집 워크플로우 | `file_path`(필수), `edit_instructions`(선택)                                                      |

## 참고

- MCP 서버는 베타이며 HWP5 경로는 MCP가 아니라 CLI(`convert-hwp5`, `audit-hwp5`, `to-pdf`)를 우선합니다. 이 서버의 20개 도구에는 HWP5와 PDF 관련 도구가 없습니다.
- CLI 명령은 [CLI 레퍼런스](./cli.md), Python 사용법은 [Python 가이드](../guide/python.md)를 보세요.
