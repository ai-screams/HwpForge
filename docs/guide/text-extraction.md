# 텍스트 추출 (Text Extraction)

HwpForge의 Core DOM을 활용하여 문서에서 텍스트를 추출하고, 문서 구조(섹션, 문단, 표, 각주 등)를 보존하는 방법을 설명합니다.

> **포맷 지원 현황**: CLI·Python의 지원 읽기 연산은 HWPX(`.hwpx`)와 HWP5(`.hwp`) 입력을 받습니다. HWP5는 메모리에서 HWPX로 자동 변환하며 변환 경고를 보고합니다. 아래 Rust 예제는 HWPX·Markdown 경로를 사용하며, HWP5의 전용 디코더 예제는 [레거시 파일 처리](#레거시-hwp5-파일-처리)에 있습니다.

## 문서 구조 개요

HwpForge 문서는 다음과 같은 트리 구조를 가집니다:

```text
Document
├── Metadata (title, author, created, ...)
├── Section 0
│   ├── PageSettings (용지 크기, 여백)
│   ├── headers / footers (Vec, 비어 있을 수 있음) / PageNumber (선택)
│   ├── Paragraph 0
│   │   ├── para_shape (문단 스타일 인덱스)
│   │   └── Run[]
│   │       ├── Run { content: Text("본문 텍스트"), char_shape }
│       ├── Run { content: InlineText(...), char_shape }   (탭 등 속성이 있는 텍스트)
│   │       ├── Run { content: Table(...), char_shape }
│   │       ├── Run { content: Image(...), char_shape }
│   │       └── Run { content: Control(Footnote/TextBox/...), char_shape }
│   ├── Paragraph 1
│   │   └── ...
│   └── ...
├── Section 1
│   └── ...
└── ...
```

`RunContent`는 `#[non_exhaustive]`라서 `match`에는 마지막에 `_ => {}` 팔이 필요합니다. 텍스트만 필요하다면 `Text`와 `InlineText`를 모두 처리하는 `run.content.plain_text()`(`Option<Cow<str>>`) 또는 문단 단위의 `paragraph.text_content()`를 쓰는 것이 안전합니다. `RunContent::Text`만 읽으면 `InlineText` 런의 텍스트가 조용히 빠집니다.

핵심 타입:

| 타입                                 | 설명                                                  |
| ------------------------------------ | ----------------------------------------------------- |
| `RunContent::Text(String)`           | 일반 텍스트                                           |
| `RunContent::InlineText(InlineText)` | 탭처럼 속성이 있는 텍스트 (`plain_text()`로 문자열화) |
| `RunContent::Table(Box<Table>)`      | 인라인 표                                             |
| `RunContent::Image(Image)`           | 인라인 이미지                                         |
| `RunContent::Control(Box<Control>)`  | 컨트롤 (글상자, 하이퍼링크, 각주, 도형 등)            |

## 기본 텍스트 추출

가장 간단한 패턴: 모든 섹션의 모든 문단에서 텍스트만 추출합니다.

```rust,no_run
use hwpforge::hwpx::HwpxDecoder;

let result = HwpxDecoder::decode_file("document.hwpx").unwrap();
let doc = &result.document;

for section in doc.sections() {
    for paragraph in &section.paragraphs {
        // Text 와 InlineText 런의 텍스트를 이어 붙인 문자열
        println!("{}", paragraph.text_content());
    }
}
```

## 구조 보존 텍스트 추출

문서 구조(섹션, 문단, 표, 각주 등)를 보존하면서 텍스트를 추출합니다.

```rust,no_run
use hwpforge::hwpx::HwpxDecoder;
use hwpforge::core::run::RunContent;
use hwpforge::core::control::Control;
use hwpforge::core::paragraph::Paragraph;

let result = HwpxDecoder::decode_file("document.hwpx").unwrap();
let doc = &result.document;

// 메타데이터 출력
let meta = doc.metadata();
if let Some(title) = &meta.title {
    println!("=== {} ===", title);
}

for (sec_idx, section) in doc.sections().iter().enumerate() {
    println!("\n--- 섹션 {} ---", sec_idx + 1);

    // 머리글 텍스트 (적용 쪽 종류별로 여러 개일 수 있음)
    for header in &section.headers {
        print!("[머리글] ");
        extract_paragraphs(&header.paragraphs);
        println!();
    }

    // 본문 문단
    for paragraph in &section.paragraphs {
        extract_paragraph(paragraph, 0);
    }

    // 바닥글 텍스트
    for footer in &section.footers {
        print!("[바닥글] ");
        extract_paragraphs(&footer.paragraphs);
        println!();
    }
}

/// 단일 문단에서 텍스트 추출 (들여쓰기 레벨 지원)
fn extract_paragraph(para: &Paragraph, indent: usize) {
    let prefix = "  ".repeat(indent);
    print!("{}", prefix);

    for run in &para.runs {
        match &run.content {
            RunContent::Text(text) => print!("{}", text),
            RunContent::InlineText(inline) => print!("{}", inline.plain_text()),
            RunContent::Table(table) => {
                println!("\n{}[표 {}x{}]", prefix, table.row_count(), table.col_count());
                for (r, row) in table.rows.iter().enumerate() {
                    for (c, cell) in row.cells.iter().enumerate() {
                        print!("{}  [{},{}] ", prefix, r, c);
                        extract_paragraphs(&cell.paragraphs);
                    }
                }
            }
            RunContent::Image(img) => {
                print!("[이미지: {}]", img.path);
            }
            RunContent::Control(ctrl) => {
                extract_control(ctrl);
            }
            // RunContent 는 #[non_exhaustive] — 이후 추가될 변형은 건너뜀
            _ => {}
        }
    }
    println!();
}

/// 컨트롤 요소에서 텍스트 추출
fn extract_control(ctrl: &Control) {
    match ctrl {
        Control::TextBox { paragraphs, .. } => {
            print!("[글상자] ");
            extract_paragraphs(paragraphs);
        }
        Control::Hyperlink { text, url, .. } => {
            print!("[링크: {} → {}]", text, url);
        }
        Control::Footnote { paragraphs, .. } => {
            print!("[각주: ");
            extract_paragraphs(paragraphs);
            print!("]");
        }
        Control::Endnote { paragraphs, .. } => {
            print!("[미주: ");
            extract_paragraphs(paragraphs);
            print!("]");
        }
        // 도형 (Line, Ellipse, Polygon 등)은 텍스트 없음 — 건너뜀
        _ => {}
    }
}

/// 문단 목록에서 텍스트 추출 (헬퍼)
fn extract_paragraphs(paragraphs: &[Paragraph]) {
    for para in paragraphs {
        print!("{}", para.text_content());
    }
}
```

## 콘텐츠 요약 (빠른 분석)

문서의 구조적 특성을 빠르게 파악하려면 `content_counts()`를 사용합니다.

```rust,no_run
use hwpforge::hwpx::HwpxDecoder;

let result = HwpxDecoder::decode_file("document.hwpx").unwrap();

for (i, section) in result.document.sections().iter().enumerate() {
    let counts = section.content_counts();
    println!(
        "섹션 {}: {} 문단, {} 표, {} 이미지, {} 차트",
        i, section.paragraphs.len(), counts.tables, counts.images, counts.charts
    );
    println!(
        "  머리글={}개 바닥글={}개 쪽번호={}",
        section.headers.len(),
        section.footers.len(),
        section.page_number.is_some()
    );
}
```

## CLI로 텍스트 추출

### inspect — 구조 요약

```bash
hwpforge inspect document.hwpx --json
```

### to-json — 전체 DOM을 JSON으로 내보내기

JSON 출력에는 모든 텍스트와 구조 정보가 포함됩니다.

```bash
hwpforge to-json document.hwpx -o doc.json
```

### Markdown 변환 — 읽기 쉬운 텍스트 추출

Rust API를 통해 HWPX를 Markdown으로 변환하면 구조를 보존한 텍스트를 얻을 수 있습니다.

```rust,no_run
use hwpforge::hwpx::HwpxDecoder;
use hwpforge::md::MdEncoder;

let result = HwpxDecoder::decode_file("document.hwpx").unwrap();
let validated = result.document.validate().unwrap();

// 사람이 읽기 좋은 GFM (헤딩, 표, 목록 구조 보존)
let markdown = MdEncoder::encode_lossy(&validated).unwrap();
println!("{}", markdown);
```

이 방법은 헤딩 계층·표·목록을 Markdown으로 표현합니다. 파일 스타일 조회를 사용하는 styled·lossy는 본문 문단의 스타일 참조 이름이 정확히 `blockquote`이고, 실제 `>` 출력이 인용 블록 하나 안의 문단 하나로 되읽힐 때 복구합니다. 강조·링크·줄바꿈·캡션 없는 인라인 그림은 허용합니다. 표·캡션 있는 그림·내용이나 캡션이 블록을 내는 도형은 제외하며, 글 자체가 인용 안에서 코드·HTML 등 별도 블록을 만들어도 기존 비인용 경로로 씁니다. 이 출력 판정은 styled 주석 인용에도 적용합니다. 빈 출력에는 인용 손실 경고를 내지 않습니다. 실제 제목·목록·유효한 이어짐을 우선하며, 모양 번호·여백·기울임만으로 인용을 추정하지 않습니다. styled 주석 인용은 각주 역할의 `__hwpforge_md_footnote_blockquote`, 미주 역할의 `__hwpforge_md_endnote_blockquote`만 복구합니다. 다른 역할로 옮긴 이름과 표식 없는 이전 주석 파일은 자동 복구하지 않습니다. lossy 주석은 기존 한 줄 투영을 유지합니다. 중첩 깊이·목록 안 인용·표 칸의 인용 블록은 평탄화하며 손실을 경고합니다.

## 레거시 HWP5 파일 처리

CLI에서는 `hwpforge read legacy.hwp --section 0`, `hwpforge to-md legacy.hwp -o extracted`처럼 HWP5를 직접 전달합니다. Python에서도 `Document.open("legacy.hwp").read(section=0)`으로 읽습니다. 자동 변환 경고와 보류 연산은 [입력 정책](../reference/cli.md#hwp-입력과-hwpx-출력)을 참고합니다.

현재 선택지는 이렇습니다.

1. **CLI·Python 자동 변환**: `outline`, `read`, `to-md`, `to-json` 등 지원 연산에 HWP5를 직접 전달합니다
2. **전용 crate 사용**: `hwpforge-smithy-hwp5`의 `Hwp5Decoder`
3. **HWPX로 재출력 후 기존 guide 재사용**: 변환 결과를 HWPX guide와 같은 방식으로 처리

전용 crate 경로 예시는 다음과 같습니다.

```rust,no_run
use hwpforge_smithy_hwp5::Hwp5Decoder;

let result = Hwp5Decoder::decode_file("legacy.hwp").unwrap();
let doc = &result.document;

for section in doc.sections() {
    for paragraph in &section.paragraphs {
        println!("{}", paragraph.text_content());
    }
}
```

주의:

- HWP5 경로는 warning-first가 기본입니다.
- visual parity나 layout fidelity는 HWPX path보다 더 까다롭습니다.
- Rust의 `hwpforge::ops`와 MCP는 HWP5를 자동 변환하지 않습니다. 전용 디코더를 사용하거나 명시적으로 변환한 HWPX를 전달합니다.
