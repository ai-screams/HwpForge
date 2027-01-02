# HWP5와 HWPX: 이중 포맷 파이프라인

HwpForge는 한국의 두 가지 주요 문서 포맷 — 바이너리 OLE 기반 **HWP5**와 XML 기반 **HWPX** — 을 하나의 통합 파이프라인으로 처리할 수 있도록 설계되었습니다.

## 포맷 비교

| 특성              | HWP5 (`.hwp`)                                   | HWPX (`.hwpx`)                                                |
| ----------------- | ----------------------------------------------- | ------------------------------------------------------------- |
| **컨테이너**      | OLE2/CFB (Compound File Binary)                 | ZIP                                                           |
| **내부 데이터**   | 바이너리 레코드 스트림                          | XML 파일 (KS X 6101 OWPML)                                    |
| **표준**          | 한컴 독자 포맷 (공개 스펙)                      | 국가 표준 KS X 6101                                           |
| **역사**          | 1990년대~현재 (레거시)                          | 2014년~ (현대)                                                |
| **파일 시그니처** | `D0 CF 11 E0 A1 B1 1A E1` (OLE)                 | `50 4B 03 04` (ZIP/PK)                                        |
| **스트림 구조**   | `FileHeader`, `DocInfo`, `BodyText/Section0` 등 | `mimetype`, `Contents/header.xml`, `Contents/section0.xml` 등 |
| **압축**          | zlib (스트림 단위)                              | ZIP deflate (파일 단위)                                       |
| **암호화**        | 지원 (스트림 암호화)                            | 지원 (ZIP 암호화)                                             |
| **한글 호환성**   | 한글 97~최신                                    | 한글 2014~최신                                                |

## Core DOM: 포맷 독립 중간 표현 (IR)

HwpForge의 핵심 설계 원칙은 **Core DOM이 포맷에 독립적**이라는 것입니다. `Document<Draft>`는 HWP5든 HWPX든 Markdown이든 동일한 구조체로 표현됩니다.

```text
┌─────────────┐     ┌─────────────┐     ┌─────────────┐
│  HWP5 파일  │     │  HWPX 파일  │     │  Markdown   │
│ (OLE/CFB)   │     │ (ZIP/XML)   │     │ (GFM+YAML)  │
└──────┬──────┘     └──────┬──────┘     └──────┬──────┘
       │ decode            │ decode            │ decode
       ▼                   ▼                   ▼
┌──────────────────────────────────────────────────────┐
│              Document<Draft>  (Core DOM)              │
│  ┌──────────────────────────────────────────────┐    │
│  │ Sections → Paragraphs → Runs → Text/Control  │    │
│  │ + Metadata (title, author, created, ...)      │    │
│  │ + Tables, Images, Shapes, Charts, ...         │    │
│  └──────────────────────────────────────────────┘    │
│              포맷 독립 중간 표현 (IR)                  │
└──────────┬───────────────┬───────────────┬───────────┘
           │ encode        │ encode        │ encode
           ▼               ▼               ▼
    ┌──────────┐    ┌──────────┐    ┌──────────┐
    │ HWP5     │    │ HWPX     │    │ Markdown │
    │ 미지원   │    │ ✅ 구현   │    │ ✅ 구현   │
    └──────────┘    └──────────┘    └──────────┘
```

이 설계 덕분에:

- **하나의 문서 모델**로 모든 포맷을 처리합니다
- 포맷 간 **변환**이 Core DOM을 경유하여 자연스럽게 이루어집니다
- 새 포맷 추가 시 기존 코드 수정 없이 **Smithy 크레이트만 추가**하면 됩니다
- 비즈니스 로직은 **Core DOM에만 의존**하므로 포맷 변경에 영향을 받지 않습니다

## 포맷 감지

다음은 매직 바이트로 후보 형식을 분류하는 단순 예제입니다. CLI·Python의 자동 입력 변환은 확장자를 사용하지 않으며, CFB 시그니처가 있어도 정상 ZIP으로 열리면 HWPX로 처리합니다. 이 예제는 그 입력 판별 계약을 대체하지 않습니다.

```rust,no_run
/// 파일 포맷 감지
enum DocumentFormat {
    Hwp5,     // OLE2/CFB 바이너리
    Hwpx,     // ZIP + XML
    Markdown, // 텍스트
    Unknown,
}

fn detect_format(bytes: &[u8]) -> DocumentFormat {
    if bytes.len() < 4 {
        return DocumentFormat::Unknown;
    }

    // OLE2 Compound File Binary: D0 CF 11 E0
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return DocumentFormat::Hwp5;
    }

    // ZIP (PK\x03\x04)
    if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
        return DocumentFormat::Hwpx;
    }

    // UTF-8 텍스트로 시작하면 Markdown 후보
    if std::str::from_utf8(bytes).is_ok() {
        return DocumentFormat::Markdown;
    }

    DocumentFormat::Unknown
}
```

## 포맷 독립 문서 처리

Core DOM을 활용하면 입력 포맷에 관계없이 동일한 코드로 문서를 처리할 수 있습니다.

### 현재 지원되는 파이프라인

```rust,no_run
use hwpforge::hwpx::{HwpxDecoder, HwpxEncoder, HwpxRegistryBridge};
use hwpforge::md::{MdDecoder, MdDocument, MdEncoder};
use hwpforge::core::{Document, Draft, ImageStore};

// === 1. HWPX → Core DOM ===
let hwpx_result = HwpxDecoder::decode_file("input.hwpx").unwrap();
let doc_from_hwpx: Document<Draft> = hwpx_result.document;

// === 2. Markdown → Core DOM ===
let markdown = "# 제목\n\n본문 내용입니다.";
let MdDocument { document: doc_from_md, style_registry, .. } =
    MdDecoder::decode_with_default(markdown).unwrap();

// === 3. 포맷 독립 처리 (어느 소스에서 왔든 동일) ===
fn process_document(doc: &Document<Draft>) {
    // 메타데이터 접근
    let meta = doc.metadata();
    println!("제목: {:?}", meta.title);
    println!("작성자: {:?}", meta.author);

    // 섹션/문단 순회
    for section in doc.sections() {
        println!("문단 수: {}", section.paragraphs.len());
        let counts = section.content_counts();
        println!("표: {}, 이미지: {}", counts.tables, counts.images);
    }
}

process_document(&doc_from_hwpx);
process_document(&doc_from_md);

// === 4. Core DOM → 다른 포맷으로 출력 ===
// HWPX로 저장
let bridge = HwpxRegistryBridge::from_registry(&style_registry).unwrap();
let rebound = bridge.rebind_draft_document(doc_from_md).unwrap();
let validated = rebound.validate().unwrap();
let bytes = HwpxEncoder::encode(&validated, bridge.style_store(), &ImageStore::new()).unwrap();
std::fs::write("output.hwpx", &bytes).unwrap();

// Markdown으로 저장
let markdown_out = MdEncoder::encode_lossy(&validated).unwrap();
std::fs::write("output.md", &markdown_out).unwrap();
```

### HWP5 입력 경로

```rust,no_run
use hwpforge_smithy_hwp5::Hwp5Decoder;
use hwpforge::hwpx::{HwpxEncoder, HwpxStyleStore};
use hwpforge::core::{Document, Draft, ImageStore};

let hwp5_result = Hwp5Decoder::decode_file("legacy.hwp").unwrap();
let doc: Document<Draft> = hwp5_result.document;

// Core DOM을 경유하여 HWP5 → HWPX 변환
let validated = doc.validate().unwrap();
let style_store = HwpxStyleStore::with_default_fonts("함초롬바탕");
let bytes = HwpxEncoder::encode(&validated, &style_store, &ImageStore::new()).unwrap();
std::fs::write("converted.hwpx", &bytes).unwrap();
```

CLI만 필요하다면 전용 명령도 이미 있습니다.

```bash
hwpforge convert-hwp5 legacy.hwp -o converted.hwpx
hwpforge audit-hwp5 legacy.hwp converted.hwpx
hwpforge census-hwp5 legacy.hwp --json
```

## CLI에서 포맷 처리

CLI(`hwpforge`)는 변환·검사·편집·검증용 24개 명령을 제공합니다. 전체 목록은 `hwpforge --help`로 확인하세요. 이 장에서 다루는 포맷 변환 명령은 다음과 같습니다.

```bash
# Markdown → HWPX 변환
hwpforge convert report.md -o report.hwpx

# HWPX 문서 검사 (메타데이터 포함)
hwpforge inspect report.hwpx --json

# HWPX → JSON → 편집 → HWPX 라운드트립
hwpforge to-json report.hwpx -o report.json
# (AI 에이전트가 JSON 편집)
hwpforge from-json report.json --base report.hwpx -o updated.hwpx

# HWPX → Markdown (읽기용)
hwpforge to-md report.hwpx

# HWPX/HWP5 → PDF
hwpforge to-pdf report.hwpx -o report.pdf
```

`from-json --base`는 원본 이미지와 미편집 문단의 줄 캐시를 보존합니다. base가 편집 가능 검사를 통과하고 캐시를 제외한 Core 문서 전체와 스타일·이미지 바이트가 모두 원본과 같으면 원본 ZIP을 바이트 그대로 반환합니다. Core에 표현되지 않는 내용도 함께 유지하며, 원본 캐시의 유효성을 새로 인증하거나 수리하는 동작은 아닙니다. 실제 편집으로 문서를 재생성할 때에는 다음의 지문·흐름 검증을 적용합니다. Core의 문단 내용·참조 스타일·쪽/컨테이너 설정이 바뀌면 해당 문단과 같은 흐름의 후속 문단, 이를 담는 host 사슬의 캐시를 무효화합니다. 스타일은 명시적 ID로 해석하며 미해결·중복 참조는 보존하지 않습니다. 각주·미주·개요/목록·캡션 자동 번호가 있는 문서의 편집과 시작 번호 변경은 뒤 구역까지 보수적으로 무효화합니다. 쪽 번호·전체 쪽 수·상호참조가 있으면 앞 구역도 영향받을 수 있어 문서 전체를 무효화합니다. 떠 있는 개체가 있는 구역의 편집은 앞 문단에 미치는 영향을 계산할 수 없으므로 구역 전체를 무효화합니다. 배치가 생략된 표도 떠 있는 개체입니다. 문단 추가·삭제 시에는 영향받은 목록에서 동일한 앞부분만 대응시키며, 재배열된 문단을 텍스트로 찾아 다시 연결하지 않습니다. JSON의 `layout_cache`를 직접 수정하거나 삭제해도 그 값을 신뢰하지 않고 base 캐시를 사용합니다. 대응 불가·의도적 무효화·좌표 검증 실패는 각각 경고로 보고합니다. `--base`가 없으면 기존처럼 캐시를 생략하고 경고합니다.

HWPX → Markdown은 Rust API(`MdEncoder::encode_lossy(&validated)`)로도 할 수 있습니다.

## 크레이트 역할 분담

| 크레이트                                 | 역할                                                            | 포맷 의존성                                                                             |
| ---------------------------------------- | --------------------------------------------------------------- | --------------------------------------------------------------------------------------- |
| `hwpforge-foundation`                    | 원시 타입 (HwpUnit, Color, Index)                               | 없음                                                                                    |
| `hwpforge-core`                          | 포맷 독립 문서 모델 (IR)                                        | 없음                                                                                    |
| `hwpforge-blueprint`                     | YAML 스타일 템플릿                                              | 없음                                                                                    |
| `hwpforge-smithy-hwpx`                   | HWPX ↔ Core 코덱                                                | HWPX (ZIP+XML)                                                                          |
| `hwpforge-smithy-hwp5`                   | HWP5 decode/projection                                          | HWP5 (OLE/CFB)                                                                          |
| `hwpforge-smithy-md`                     | Markdown ↔ Core 코덱                                            | Markdown (텍스트)                                                                       |
| `hwpforge-smithy-pdf`                    | PDF 렌더러 (쓰기 전용, 코덱 아님)                               | PDF (출력만)                                                                            |
| `hwpforge-smithy-docx`                   | Word DOCX → Core 입력 디코더 (쓰기 없음)                        | DOCX (ZIP+XML, 입력만)                                                                  |
| `hwpforge-convert`                       | HWP5 → HWPX 변환 오케스트레이터 + audit helpers + PDF 렌더 연산 | HWP5 + HWPX + PDF (smithy 경유)                                                         |
| `hwpforge-bindings-cli` / `-mcp` / `-py` | CLI / MCP / Python 진입점 (공유 연산 계층 `hwpforge::ops` 호출) | 직접 의존: CLI는 smithy 4종, MCP는 smithy-hwpx·smithy-md, Python은 smithy-pdf와 convert |

**핵심 원칙**: Core 이하 계층은 어떤 파일 포맷도 모릅니다. 특정 포맷을 이해하는 것은 Smithy 계층이고(바인딩 크레이트는 그 Smithy에 직접 의존하기도 합니다), `convert`는 두 Smithy를 엮어 포맷 간 변환을 지휘합니다(자체 포맷 파싱 없음).

## HWP5 포맷 구조 (참고)

HWP5 파일은 OLE2 Compound File Binary (CFB) 컨테이너 안에 바이너리 레코드 스트림을 저장합니다.

```text
HWP5 파일 (OLE2 CFB)
├── FileHeader          — 파일 인식 정보, 버전, 플래그
├── DocInfo             — 문서 설정 (스타일, 폰트, 탭, 번호)
├── BodyText/
│   ├── Section0        — 첫 번째 섹션 (바이너리 레코드)
│   ├── Section1        — 두 번째 섹션
│   └── ...
├── BinData/            — 이미지 등 바이너리 데이터
├── DocOptions/         — 추가 옵션
├── Scripts/            — 매크로 스크립트
└── PrvText             — 미리보기 텍스트
```

각 섹션은 **Tag-Length-Value (TLV)** 구조의 레코드 체인으로 구성됩니다:

```text
레코드 = TagID (10bit) + Level (10bit) + Size (12bit) + Data (Size bytes)
```

> **주의**: HWP5의 TagID에는 +16 오프셋이 있습니다. `PARA_HEADER` = 0x42 (66), 공식 스펙의 0x32 (50)가 아닙니다.

## 현재 지원 상태

| 기능                | HWPX                 | HWP5                                           | Markdown            | DOCX                      |
| ------------------- | -------------------- | ---------------------------------------------- | ------------------- | ------------------------- |
| **읽기 (Decode)**   | ✅ 완전 지원         | 🟡 CLI·Python 자동 변환 / 전용 crate           | ✅ 완전 지원        | 전용 가져오기             |
| **쓰기 (Encode)**   | ✅ 완전 지원         | —                                              | ✅ 완전 지원        | —                         |
| **메타데이터 추출** | ✅ Core DOM          | 🟡 inspect/census summary                      | ✅ YAML Frontmatter | —                         |
| **이미지 추출**     | ✅ ImageStore        | 🟡 decode/projection path                      | —                   | 인라인 PNG/JPEG           |
| **스타일 보존**     | ✅ HwpxStyleStore    | 🟡 warning-first projection + HWPX re-emission | ✅ StyleRegistry    | 유효 StyleRegistry + 경고 |
| **JSON 라운드트립** | ✅ to-json/from-json | —                                              | —                   | —                         |

CLI·Python의 지원 읽기·편집 연산은 HWP5를 HWPX로 자동 변환합니다. 편집 결과는 `.hwpx`이며 `.hwp` 저장은 지원하지 않습니다. 의미 손실은 기본 거부하며 CLI `--accept-conversion-loss` 또는 Python `accept_conversion_loss=True`로 변환 손실만 허용합니다. MCP와 Rust의 `hwpforge::ops`는 자동 변환하지 않습니다. 대상 연산과 보류 경로는 [CLI 입력 정책](../reference/cli.md#hwp-입력과-hwpx-출력)을 참고합니다.

## Word DOCX 입력

```text
DOCX → smithy-docx → Core + Blueprint registry → HWPX
```

| 기능           | DOCX                                                                   |
| -------------- | ---------------------------------------------------------------------- |
| 읽기           | 전용 `decode_docx`, 유효 스타일과 손실 경고                            |
| HWPX 변환      | CLI `convert-docx`, Python `convert_docx`, MCP `hwpforge_convert_docx` |
| 쓰기           | 지원하지 않습니다                                                      |
| 읽기·편집 연산 | 변환한 HWPX에 적용하며 각 연산의 입력 검사를 따릅니다                  |

`hwpforge-smithy-docx`는 입력 디코더이며 `hwpforge::ops::convert_docx`는 `ops-docx` feature에서 HWPX 출력을 만듭니다. `hwpforge-convert`의 HWP5 변환 경로와 별개입니다. [보존 범위와 손실](docx-import.md)을 확인합니다. ODT 가져오기는 지원하지 않습니다.
