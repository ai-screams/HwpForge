# 스타일 템플릿 (YAML)

## Blueprint 개념: 구조와 스타일 분리

HwpForge는 HTML+CSS와 동일한 철학으로 **구조(Core)**와 **스타일(Blueprint)**을 분리합니다.

```text
Core (Document, Section, Paragraph, Run)
    = HTML — "무엇이 있는가"

Blueprint (Template, StyleRegistry, CharShape, ParaShape)
    = CSS  — "어떻게 보이는가"
```

Core의 문단과 런은 스타일 인덱스(`ParaShapeIndex`, `CharShapeIndex`)만 참조합니다. 실제 폰트 이름이나 크기는 Blueprint에 정의됩니다. 덕분에 동일한 문서 구조에 다른 템플릿을 적용해 전혀 다른 외관의 HWPX를 생성할 수 있습니다.

## Template YAML 구조

```yaml
meta:
  name: my-template
  version: "1.0"
  description: "커스텀 스타일 템플릿"

styles:
  body:
    char_shape:
      font: "한컴바탕"
      size: 10pt
    para_shape:
      line_spacing: { value: '160%' }
      alignment: Justify

  heading1:
    based_on: body
    char_shape:
      font: "한컴고딕"
      size: 16pt
      bold: true

  heading2:
    based_on: heading1
    char_shape:
      size: 14pt
```

`char_shape`에 글자 모양을, `para_shape`에 문단 모양을 적습니다. 제목 스타일의 `based_on`은 다음 절처럼 부모 스타일의 모양을 물려받습니다.

### 스타일 모양 상속 (`based_on`)

```yaml
meta:
  name: sample

styles:
  child:
    based_on: parent
    char_shape:
      size: 9pt
      bold: false
    para_shape:
      spacing:
        after: 0pt

  parent:
    char_shape:
      font: Arial
      size: 12pt
      bold: true
    para_shape:
      alignment: Center
      spacing:
        before: 2pt
        after: 4pt
```

`based_on`에 부모 스타일 이름을 적으면 부모의 글자·문단 모양을 물려받고 자식이 명시한 필드만 덮어씁니다. 위 `child`의 결과는 Arial·9pt·굵게 해제·가운데 정렬·문단 앞 2pt·뒤 0pt입니다. `false`와 0도 명시값이며, 그림자·줄 간격·문단 간격·들여쓰기도 각 필드별로 합칩니다.

부모가 뒤에 선언되어 있어도 조회할 수 있습니다. 등록 순서는 선언 순서 그대로이므로 위 예에서는 `child`가 먼저, `parent`가 다음입니다. 이름·스타일 정체·이어쓰기(`next_style`)·문서 본문 역할은 부모에서 물려받지 않습니다. 부모의 목록 의미도 물려받고 자식에서 끌 수 없으니, 목록 없는 모양만 쓰려면 목록 없는 스타일을 부모로 고릅니다.

부모 이름이 없거나 연결이 순환하면 `BlueprintError::StyleResolution`과 Blueprint 코드 `E3006`으로 거절합니다. 부모 이름은 공백 제거 없이 그대로 조회합니다. `based_on` 생략과 `null`은 같은 이름의 상위 선언에 있던 연결을 지우지 않습니다.

예전 안내서 예시의 `inherits`는 효과가 없던 키였고 상속은 `based_on`으로 씁니다. `inherits`는 별칭으로 지원하지 않습니다. `based_on`이 없는 기존 템플릿의 결과는 유지합니다. 과거에 알 수 없는 키로 무시되던 `based_on`은 이제 상속 또는 오류로 해석됩니다.

### 글자 그림자 (`shadow`)

`char_shape.shadow` 는 종류만 적는 문자열이나, 종류·색·간격을 적는 맵으로 씁니다. 간격은 글자 크기 대비 % 로 −100 이상 100 이하, 색은 `"#RRGGBB"` 또는 색 없음 `none` 입니다.

```yaml
# parent.yaml
meta:
  name: parent
styles:
  heading1:
    char_shape:
      font: 한컴바탕
      size: 16pt
      shadow:                 # 맵: 종류·색·간격
        kind: continuous
        color: '#123456'
        offset_x: -3
        offset_y: 4
  body:
    char_shape:
      font: 한컴바탕
      size: 10pt
      shadow: drop            # 문자열: 종류만 (drop · continuous · none)

# child.yaml
meta:
  name: child
  extends: parent
styles:
  heading1:
    char_shape:
      shadow: { color: '#00FF00' }   # 색만 바꿈 — 종류·간격은 parent 의 것
```

`extends`로 이어진 같은 이름 선언의 병합과 `based_on`으로 물려받는 모양은 모두 필드별로 합칩니다. 자식이 `shadow: { color: '#00FF00' }` 만 적으면 부모의 종류·간격은 그대로이고 색만 바뀝니다(위 예의 child heading1 = 연속 `#00FF00` −3·4). `color: none` 은 색을 지우는 명시 값이고, 키를 적지 않으면 부모 값을 물려받습니다. 끝까지 정해지지 않은 칸은 한컴 새 문서의 값(종류 없음·`#C0C0C0`·10·10)이 됩니다 — 위 예의 body 는 비연속 `#C0C0C0` 10·10. `color: null`, 모르는 키, 범위 밖 간격은 오류입니다.

옛 템플릿의 `shadow: drop` 은 그대로 읽힙니다. 다만 색을 적지 않고 그림자를 켜면 0.17.0 부터 한컴 새 문서와 같은 `#C0C0C0` 으로 그려져, 이전(`#B2B2B2`)보다 밝게 보입니다. 이전 색이 필요하면 `shadow: {kind: drop, color: '#B2B2B2'}` 처럼 색을 적습니다.

Rust API 에서 결정값 `CharShape.shadow` 는 `ShadowType` 이 아니라 `hwpforge_foundation::CharShadow`(종류·색·간격), 부분값 `PartialCharShape.shadow` 는 `Option<PartialCharShadow>` 입니다(0.17.0 breaking).

### 다단 템플릿 상속의 우선순위

`extends` 체인은 root → parent → leaf 순서로 병합합니다. 같은 필드나 `markdown_mapping` 키를 여러 조상이 정의하면 가장 가까운 명시값이 이기며, leaf가 적은 값은 항상 우선합니다. root의 글자 크기가 12pt, parent가 20pt이고 leaf가 생략하면 결과는 20pt입니다.

스타일의 `based_on`은 `extends`의 선언을 모두 합친 뒤 최종 부모를 조회합니다. 상위 템플릿의 `caption`이 `body`를 부모로 삼고 하위 템플릿이 `body`를 14pt로 바꾸면 `caption`도 14pt를 받습니다. 상위에 없던 부모를 하위가 추가해도 연결할 수 있습니다. 같은 이름 선언에서 하위가 새 `based_on` 문자열을 적으면 연결을 바꾸고, 생략하거나 `null`을 적으면 기존 연결을 유지합니다.

`resolve_template`을 마친 템플릿은 `based_on`이 이미 값으로 굳어 있으므로, 그것을 다른 템플릿의 `extends` 부모로 쓰면 부모 쪽 연결이 하위 템플릿의 최종 값을 따르지 않습니다. 하위의 최종 값을 따르게 하려면 해석 전 선언을 부모로 제공하세요.

이 동작은 먼 조상의 값이 먼저 채워지던 이전 다단 상속 결과를 교정합니다. 이전 결과가 필요하면 leaf에 크기와 mapping을 명시하세요. 스타일 entry도 root의 선언 순서부터 누적하므로 첫 entry를 쓰던 본문 폴백 결과가 달라질 수 있습니다. 종전 선택을 유지하려면 `markdown_mapping.body`를 명시하세요.

## Markdown 목록 역할

Markdown 목록([Markdown에서 HWPX로](./markdown-bridge.md)의 "목록 → 한컴 글머리표·번호 문단" 절)은 `markdown_mapping` 의 목록 역할이 가리키는 스타일과 템플릿의 `numberings`·`bullets` 정의로 씁니다. 내장 `default` 템플릿(과 그것을 상속하는 `gov_proposal`)의 선언은 다음과 같습니다(글자·여백 외형은 줄였습니다).

```yaml
styles:
  list_item:      # 글머리표 항목, 그리고 모든 목록의 공통 여백
    para_shape:
      indent: { left: 20pt }
      list: { kind: bullet, bullet_id: 1, level: 0 }
  numbered_item:  # 번호 항목
    para_shape:
      list: { kind: number, numbering_id: 2, level: 0 }
  check_item:     # 체크 항목
    para_shape:
      list: { kind: check_bullet, bullet_id: 11, level: 0, checked: false }

numberings:
  - id: 1         # 첫 번호 정의 = 제목(개요)용
    start: 0
    levels: [...]  # 수준 1–10
  - id: 2         # 번호 항목용: 수준 1–8 은 한컴 기본 형식, 수준 9·10 은 Digit '^9.'·'^:.'
    start: 0
    levels: [...]

bullets:          # id 1–10: 수준 0–9 의 기호(• ◦ ▪ 되풀이), id 11: ☐/☑
  - { id: 1, bullet_char: '•', use_image: false, para_head: { start: 0, level: 1, num_format: Digit, text: '', checkable: false } }
  # …
  - { id: 11, bullet_char: '☐', checked_char: '☑', use_image: false, para_head: { start: 0, level: 1, num_format: Digit, text: '', checkable: true } }

markdown_mapping:
  list_item: list_item
  numbered_item: numbered_item
  check_item: check_item
  bullet_levels: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
```

| 키              | 뜻                                                                                                                                                                                                                                               |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `list_item`     | 모든 목록의 공통 외형. 수준 `n` 의 왼쪽 여백은 이 스타일의 왼쪽 여백 + `n` × 한 단계(이 스타일의 왼쪽 여백, 없으면 20pt), 첫 줄 내어쓰기는 이 스타일의 값. 이 스타일에 글머리표 목록(`kind: bullet`)이 있으면 글머리표 항목도 이 스타일로 씁니다 |
| `numbered_item` | 번호 항목. 번호 목록(`kind: number`)이 있어야 하고, 그 번호 정의는 첫 번호 정의(제목이 쓰는 개요)가 아니어야 하며, 수준 1–10 을 차례대로 모두 선언해야 합니다                                                                                    |
| `check_item`    | 체크 항목. 체크 글머리표 목록(`kind: check_bullet`, `checked_char` 와 `checkable: true` 를 가진 정의)이 있어야 합니다                                                                                                                            |
| `bullet_levels` | 수준 0–9 의 글머리표 정의 id 10 개(체크 글머리표는 안 됨). 없으면 `list_item` 의 글머리표를 모든 수준에서 씁니다                                                                                                                                 |

내장 템플릿의 목록 스타일은 첫 줄 내어쓰기를 두지 않습니다. 한컴이 항목의 둘째 줄을 기호 뒤 글이 시작하는 자리에 맞추고 내어쓰기를 그 위에 더하므로, 음수를 주면 둘째 줄이 그만큼 글 시작보다 오른쪽으로 갑니다. 템플릿이 `list_item` 에 `first_line` 을 적으면 모든 목록 항목에 그 값을 그대로 씁니다.

`numbered_item`·`check_item` 은 이름을 적었거나 같은 이름의 스타일이 있을 때만 정해집니다. 다른 스타일로 대신하지 않으므로, 둘 다 없는 템플릿은 번호·체크 항목을 목록이 아닌 문단으로 쓰고 `LIST_DEFINITION_MISSING` 을 냅니다. 정의 id 는 YAML 의 숫자 그대로가 아니라, 상속을 합친 뒤 그 id 의 정의가 놓인 자리로 찾습니다.

다음 경우는 템플릿 오류(`BlueprintError::StyleResolution`·`InvalidListReference`·`InvalidPlainBulletDefinition`)로 거절합니다.

- `numbered_item` 에 번호 목록이 없거나, 첫 번호 정의를 가리키거나, 그 번호 정의가 수준 1–10 을 차례대로 갖지 않을 때
- `check_item` 에 체크 글머리표 목록이 없을 때
- `bullet_levels` 가 10 개가 아니거나, 없는 id·체크 글머리표 id 를 담을 때
- `bullet_levels` 가 있는데 `list_item` 에 글머리표 목록이 없을 때

마지막 규칙은 상속에도 적용됩니다. 자식 템플릿이 `bullet_levels` 를 적지 않으면 부모의 값을 물려받고(빈 배열로 끌 수 없습니다), 자식의 값은 배열 전체를 바꿉니다. 그래서 `default` 를 상속하면서 `list_item` 을 글머리표 목록이 없는 스타일로 바꾸면, 물려받은 `bullet_levels` 때문에 템플릿이 거절됩니다. 그 스타일에 `list: { kind: bullet, … }` 를 더하세요.

## Markdown 주석 스타일 선택

각주와 미주의 본문 스타일은 각각 다음 순서로 고릅니다.

1. `markdown_mapping.footnote`·`endnote`에 지정한 스타일
2. 공개 이름 `footnote`·`endnote`의 선언
3. 이전 예약 이름 `__hwpforge_md_footnote`·`__hwpforge_md_endnote`의 선언
4. 앞의 후보가 없을 때 자동 기본형

없는 스타일을 명시하면 Blueprint 오류 `E3010`입니다. 빈 문자열도 명시값이며 대체 선택을 하지 않습니다. 매핑을 상속할 때 자식의 명시값이 우선하고, 생략·`null`은 부모 매핑을 유지합니다.

자동 각주는 선택한 본문의 실제 모양을 이어받아 크기 9pt, 첫 줄 −6.55pt, 줄 간격 130%로 만들고 목록 의미를 제거합니다. 자동 미주는 선택한 각주 기본형의 모양을 이어받고 목록 의미를 제거합니다. 사용자 선언에는 이 자동 값을 강제하지 않습니다. 각주만 11pt로 선언하고 미주를 생략하면 자동 미주도 11pt입니다. 일반 `based_on`의 목록 상속은 그대로이며 `list: null`은 부모 목록을 지우는 문법이 아닙니다.

`resolve_template`과 `StyleRegistry::from_template`만 호출하면 자동 주석 스타일을 등록하지 않습니다. MD 변환은 기존 제목·목록 스타일 뒤에서 필요한 기본형을 보충합니다. `resolve_markdown_style_names`의 각주·미주는 자동 보충이 필요하면 `None`입니다. 본문·제목·코드·인용·일반 목록의 대체 선택은 유지하며, 번호·체크 목록과 `bullet_levels`는 여전히 선택적입니다.

기존에 다른 용도로 선언한 `footnote`·`endnote`도 이제 주석 기본형으로 선택됩니다. 그 이름을 그대로 두고 다른 주석 스타일을 쓰려면 다음처럼 명시 매핑을 추가하세요. 이 예시의 각주는 Arial 11pt, 미주는 Arial 12pt입니다.

```yaml
meta:
  name: note_styles
styles:
  body:
    char_shape: {font: Arial, size: 10pt}
  footnote:
    char_shape: {font: Arial, size: 17pt}
  endnote:
    char_shape: {font: Arial, size: 18pt}
  note_text:
    based_on: body
    char_shape: {size: 11pt}
  end_text:
    based_on: body
    char_shape: {size: 12pt}
markdown_mapping:
  footnote: note_text
  endnote: end_text
```

자동 이름은 이전 예약 이름에서 `footnote`·`endnote`로 바뀌며, 주석이 없는 MD 변환 결과의 HWPX 머리글에도 이 이름이 들어갑니다. 기본 입력의 기존 스타일 등록 순서와 기본 두 슬롯은 유지합니다. 예약 이름을 직접 선언한 입력에는 공개 이름 별칭을 추가하지 않습니다. 각주만 선언한 입력의 자동 미주는 그 각주 모양을 재사용하므로 이후에 등록하는 모양 ID는 달라질 수 있습니다.

자동 이름과 한컴 내장 `각주`/`Footnote`·`미주`/`Endnote` 이름이 함께 있어도 한컴은 경고 없이 열고, 스타일 목록에 둘을 따로 보이며, 다시 저장한 문서에도 네 스타일의 이름과 번호를 그대로 둡니다(macOS 한컴오피스에서 확인). Markdown 디코더는 주석 안 제목·목록·인용·코드·표를 해당 주석 역할로 읽습니다. 표 칸은 본문 기본형을 사용합니다. [정의 안 블록과 참조 제한](./markdown-bridge.md#markdown-안의-html)에서 읽기 범위와 현재 쓰기의 제한을 확인하세요.

인용을 실제로 읽을 때만 해당 주석 역할의 `__hwpforge_md_footnote_blockquote`·`__hwpforge_md_endnote_blockquote`를 이름 있는 파생 스타일로 등록합니다. 반복 인용은 이름을 재사용하고 같은 이름이 이미 있으면 기존 참조·모양을 유지합니다. 새 예약 스타일의 한컴 표시·재저장은 별도 확인이 필요합니다.

`MdEncoder::encode`·`encode_with_report`는 문서가 해당 템플릿 등록부와 같은 번호 공간에 있을 때 사용합니다. 같은 템플릿으로 Markdown을 읽은 직후에는 `citation` 같은 사용자 인용 이름도 해석합니다. 파일 스타일로 재결합하거나 파일에서 읽은 문서는 짝이 맞는 스타일 조회를 `encode_styled`·`encode_lossy_with_styles`에 전달하세요. 파일 조회는 임의 사용자 본문 인용 이름을 자동 복구하지 않습니다. 파일 문서를 템플릿 쓰기에 섞으면 번호 충돌로 오인할 수 있으며 자동 재결합하지 않습니다.

`gov_proposal`은 정상 읽기에서 `default`의 인용 역할을 상속합니다. 상속 전 원본만 이름 해석하면 본문으로 대체될 수 있습니다. 인용 역할을 본문과 명시적으로 공유하는 템플릿도 일반 본문을 인용으로 판별하지 않습니다.

### Rust 호출 이전

`MarkdownMapping`은 `#[non_exhaustive]`이므로 외부 크레이트에서는 구조체 리터럴 대신 `default()` 뒤 필드를 대입합니다. 연속 이름 함수 네 개는 담는 곳 인자를 받습니다. 본문은 `None`, 각주·미주는 각각 `Some("footnote")`·`Some("endnote")`입니다. 생산 함수는 이제 `BlueprintResult<String>`을 반환하므로 `?` 등으로 오류를 처리하세요. 수준 0–9 밖이나 다른 역할은 `E3006`이며, 해석 함수는 다른 문맥의 이름과 `07`·`+1` 같은 비정규 수준을 `None`으로 돌려줍니다.

```rust
use hwpforge_blueprint::error::BlueprintError;
use hwpforge_blueprint::markdown::{
    code_continuation_style_name, list_continuation_style_name,
    parse_code_continuation_style_name, parse_list_continuation_style_name,
};
use hwpforge_blueprint::template::MarkdownMapping;

let mut mapping = MarkdownMapping::default();
mapping.footnote = Some("note_text".into());
mapping.endnote = Some("end_text".into());
assert_eq!(mapping.footnote.as_deref(), Some("note_text"));
assert_eq!(mapping.endnote.as_deref(), Some("end_text"));

let list = list_continuation_style_name(1, None)?;
let code = code_continuation_style_name(1, None)?;
let foot_code = code_continuation_style_name(1, Some("footnote"))?;
assert_eq!(list, "__hwpforge_md_list_continuation_level_1");
assert_eq!(code, "__hwpforge_md_code_continuation_level_1");
assert_eq!(foot_code, "__hwpforge_md_footnote_code_continuation_level_1");
assert_eq!(parse_list_continuation_style_name(&list, None), Some(1));
assert_eq!(parse_code_continuation_style_name(&code, None), Some(1));
assert_eq!(parse_code_continuation_style_name(&foot_code, Some("footnote")), Some(1));
# Ok::<(), BlueprintError>(())
```

`derive_markdown_note_style`은 이미 선택한 실제 `StyleEntry`의 글자·문단 모양을 주석 기본형에 결합합니다. 제목 적용에서 받은 문단 ID나 번호 재시작에서 받은 목록 참조를 그대로 전달하세요. 일반 역할은 주석의 크기·정체를 유지하고, 인용 스타일은 해당 문맥의 이름으로, 목록 연속 스타일은 해당 문맥·수준의 이름으로 필요할 때 등록합니다. 이 API는 Markdown 주석 정의가 받아들이는 블록의 범위를 바꾸지 않습니다. 미주 목록, 깊은 수준의 주석 목록, 연속 문단 정렬과 제목·인용·코드의 화면 외형은 한컴에서 **확인하지 않았습니다**.

## StyleRegistry: from_template() 사용법

`resolve_template`은 다른 템플릿의 선언을 `extends`로 합친 뒤 스타일 모양을 해석합니다. `StyleRegistry::from_template`을 직접 호출하면 입력 안의 로컬 `based_on`을 해석하며, `meta.extends`를 조회할 provider는 사용하지 않습니다. 다른 템플릿의 선언이 필요하면 먼저 `resolve_template`을 호출하세요. 두 진입점 모두 호출자의 템플릿을 바꾸지 않습니다. `resolve_template`의 반환 템플릿에서는 `based_on`이 제거되며 다시 해석해도 결과가 같습니다.

```rust,no_run
use hwpforge_blueprint::template::Template;
use hwpforge_blueprint::registry::StyleRegistry;

let yaml = r#"
meta:
  name: custom
  version: "1.0"
styles:
  body:
    char_shape:
      font: "나눔명조"
      size: 11pt
"#;

// YAML → Template → StyleRegistry
let template = Template::from_yaml(yaml).unwrap();
let registry = StyleRegistry::from_template(&template).unwrap();

// 인덱스 기반 접근 (브랜드 타입으로 혼용 방지)
let body_entry = registry.get_style("body").unwrap();
let char_shape = registry.char_shape(body_entry.char_shape_id).unwrap();
println!("폰트: {}", char_shape.font);       // "나눔명조"
println!("크기: {:?}", char_shape.size);     // HwpUnit
```

## 내장 템플릿: builtin_default()

별도 YAML 없이 즉시 사용 가능한 기본 템플릿입니다.

```rust,no_run
use hwpforge_blueprint::builtins::builtin_default;
use hwpforge_blueprint::registry::StyleRegistry;

let template = builtin_default().unwrap();
assert_eq!(template.meta.name, "default");

let registry = StyleRegistry::from_template(&template).unwrap();
let body = registry.get_style("body").unwrap();
let cs = registry.char_shape(body.char_shape_id).unwrap();
assert_eq!(cs.font, "한컴바탕");
```

## HwpxRegistryBridge 변환: from_registry()

Blueprint의 `StyleRegistry`를 HWPX 인코더 경계에서 안전하게 쓰기 위한 bridge를 만듭니다.
이 bridge는 두 가지를 함께 맡습니다.

- `HwpxStyleStore` 생성
- registry-local `CharShapeIndex` / `ParaShapeIndex`를 store-local HWPX id로 rebinding

```rust,no_run
use hwpforge_blueprint::builtins::builtin_default;
use hwpforge_blueprint::registry::StyleRegistry;
use hwpforge_smithy_hwpx::HwpxRegistryBridge;

let template = builtin_default().unwrap();
let registry = StyleRegistry::from_template(&template).unwrap();

// Blueprint StyleRegistry → HWPX encode bridge
let bridge = HwpxRegistryBridge::from_registry(&registry).unwrap();
let style_store = bridge.style_store();
```

## 한컴 스타일셋: Classic / Modern / Latest

한글 프로그램은 버전에 따라 다른 기본 스타일 구성을 사용합니다.

| 스타일셋  | 스타일 수 | 설명                        |
| --------- | --------- | --------------------------- |
| `Classic` | 18개      | 한글 2014–2020              |
| `Modern`  | 22개      | **기본값** (한글 2022 이후) |
| `Latest`  | 23개      | 한글 2025 이후              |

`Modern`은 개요 8/9/10을 스타일 ID 9-11에 삽입하므로 인덱스가 Classic과 다릅니다.

```rust,no_run
use hwpforge_smithy_hwpx::{HwpxStyleStore, HancomStyleSet};

// 기본값 (간단한 방법)
let modern = HwpxStyleStore::with_default_fonts("함초롬바탕");

// 특정 스타일셋 지정
// from_registry_with()로 커스텀 레지스트리 + 스타일셋 조합 가능
```

## 예제: 커스텀 스타일로 문서 생성

```rust,no_run
use hwpforge_blueprint::template::Template;
use hwpforge_blueprint::registry::StyleRegistry;
use hwpforge_smithy_hwpx::{HwpxEncoder, HwpxRegistryBridge};
use hwpforge_core::{Document, Section, Paragraph, PageSettings};
use hwpforge_core::run::Run;

let yaml = r#"
meta:
  name: report
  version: "1.0"
styles:
  body:
    char_shape:
      font: "맑은 고딕"
      size: 10pt
    para_shape:
      line_spacing: {value: '150%'}
  title:
    based_on: body
    char_shape:
      size: 20pt
      bold: true
    para_shape:
      alignment: Center
"#;

// 스타일 빌드
let template = Template::from_yaml(yaml).unwrap();
let registry = StyleRegistry::from_template(&template).unwrap();
let bridge = HwpxRegistryBridge::from_registry(&registry).unwrap();

// 문서 구성 (스타일 인덱스는 레지스트리에서 조회)
let title = registry.get_style("title").unwrap();
let body = registry.get_style("body").unwrap();
let mut doc = Document::new();
doc.add_section(Section::with_paragraphs(
    vec![
        // 제목 문단
        Paragraph::with_runs(
            vec![Run::text("분기 보고서", title.char_shape_id)],
            title.para_shape_id,
        ),
        // 본문 문단
        Paragraph::with_runs(
            vec![Run::text("1분기 실적은 목표를 초과 달성했습니다.", body.char_shape_id)],
            body.para_shape_id,
        ),
    ],
    PageSettings::a4(),
));

let rebound = bridge.rebind_draft_document(doc).unwrap();
let validated = rebound.validate().unwrap();
let image_store = Default::default();
let bytes = HwpxEncoder::encode(&validated, bridge.style_store(), &image_store).unwrap();
std::fs::write("report.hwpx", &bytes).unwrap();
```
