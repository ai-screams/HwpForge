//! 공개 encode→decode→encode 왕복에서 각주 번호 연속성 검증 (반례 잠금).
//!
//! `<hp:startNum>` 에는 각주/미주 속성이 없어 디코더가 `BeginNum{footnote:1}`
//! 을 **합성**한다 — 이 합성값을 카운터 재시작 신호로 읽으면 재인코드에서
//! 후속 섹션 번호가 1 로 리셋된다 (1,2,3 → 1,2,1). 이 게이트가 그 회귀를
//! 공개 API 경로 그대로 잠근다.

#[path = "support/encoding.rs"]
mod encoding;
#[path = "support/package.rs"]
mod package;
use encoding::minimal_store;
use hwpforge_core::control::Control;
use hwpforge_core::image::ImageStore;
use hwpforge_core::paragraph::Paragraph;
use hwpforge_core::run::Run;
use hwpforge_core::section::Section;
use hwpforge_core::{Document, PageSettings};
use hwpforge_foundation::{CharShapeIndex, ParaShapeIndex};
use hwpforge_smithy_hwpx::{EncodeWarning, HwpxDecoder, HwpxEncoder};

fn note_section(bodies: &[&str]) -> Section {
    let runs = bodies
        .iter()
        .map(|b| {
            Run::control(
                Control::footnote(vec![Paragraph::with_runs(
                    vec![Run::text(*b, CharShapeIndex::new(0))],
                    ParaShapeIndex::new(0),
                )]),
                CharShapeIndex::new(0),
            )
        })
        .collect();
    Section::with_paragraphs(
        vec![Paragraph::with_runs(runs, ParaShapeIndex::new(0))],
        PageSettings::a4(),
    )
}

/// ZIP 산출물에서 섹션 XML 을 꺼낸다.
fn section_xml(bytes: &[u8], index: usize) -> String {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut xml = String::new();
    z.by_name(&format!("Contents/section{index}.xml"))
        .expect("section entry")
        .read_to_string(&mut xml)
        .expect("read");
    xml
}

/// 문서 순서의 FOOTNOTE autoNum `num` 시퀀스.
fn footnote_autonum_sequence(xml: &str) -> Vec<u32> {
    xml.split(r#"<hp:autoNum num=""#)
        .skip(1)
        .filter_map(|rest| {
            let (num, tail) = rest.split_once('"')?;
            tail.starts_with(r#" numType="FOOTNOTE""#).then(|| num.parse().ok())?
        })
        .collect()
}

#[test]
fn public_roundtrip_keeps_note_numbers_across_sections() {
    let store = minimal_store();
    let images = ImageStore::new();

    let mut doc = Document::new();
    doc.add_section(note_section(&["하나", "둘"]));
    doc.add_section(note_section(&["셋"]));
    let validated = doc.validate().expect("validate");

    let first = HwpxEncoder::encode(&validated, &store, &images).expect("encode 1");
    assert_eq!(footnote_autonum_sequence(&section_xml(&first, 0)), vec![1, 2]);
    assert_eq!(footnote_autonum_sequence(&section_xml(&first, 1)), vec![3], "첫 인코드 s2=3");

    // 공개 왕복: decode 가 합성 begin_num 을 만들어도 번호는 유지돼야 한다.
    let decoded = HwpxDecoder::decode(&first).expect("decode");
    let revalidated = decoded.document.validate().expect("re-validate");
    let second = HwpxEncoder::encode(&revalidated, &decoded.style_store, &decoded.image_store)
        .expect("encode 2");
    assert_eq!(footnote_autonum_sequence(&section_xml(&second, 0)), vec![1, 2]);
    assert_eq!(
        footnote_autonum_sequence(&section_xml(&second, 1)),
        vec![3],
        "재인코드에서 s2 가 1 로 리셋되면 번호 연속성 회귀"
    );
}

/// 첫 섹션의 **명시적** `begin_num`(= header
/// `<hh:beginNum>` 실값)은 문서 시작에서 반영돼야 하며 공개 왕복에서
/// 유지돼야 한다 — 전부 무시하면 사용자/한컴의 시작번호 7 이 손실된다.
#[test]
fn public_roundtrip_keeps_explicit_document_begin_num() {
    use hwpforge_core::section::BeginNum;

    let store = minimal_store();
    let images = ImageStore::new();

    let mut s1 = note_section(&["하나", "둘"]);
    s1.begin_num = Some(BeginNum { footnote: 7, ..Default::default() });
    let mut doc = Document::new();
    doc.add_section(s1);
    doc.add_section(note_section(&["셋"]));
    let validated = doc.validate().expect("validate");

    let first = HwpxEncoder::encode(&validated, &store, &images).expect("encode 1");
    assert_eq!(footnote_autonum_sequence(&section_xml(&first, 0)), vec![7, 8]);
    assert_eq!(footnote_autonum_sequence(&section_xml(&first, 1)), vec![9], "연속 유지");

    // header <hh:beginNum footnote="7"> 왕복 → 재인코드에서도 7,8,9 유지.
    let decoded = HwpxDecoder::decode(&first).expect("decode");
    let revalidated = decoded.document.validate().expect("re-validate");
    let second = HwpxEncoder::encode(&revalidated, &decoded.style_store, &decoded.image_store)
        .expect("encode 2");
    assert_eq!(footnote_autonum_sequence(&section_xml(&second, 0)), vec![7, 8]);
    assert_eq!(
        footnote_autonum_sequence(&section_xml(&second, 1)),
        vec![9],
        "명시적 시작번호가 왕복에서 손실되면 시작번호 회귀"
    );
}

/// 기존 입력에서도 재현됨: heading 문단의 첫 run 이
/// 하이퍼링크(전체-run 치환 placeholder)이면 titleMark 후주입이 치환 키를
/// 어긋내 내부 마커(`__HWPHL_*`)가 최종 XML 로 유출됐다. titleMark 부착을
/// 보류(경고)하고 마커는 절대 유출되지 않아야 한다.
#[test]
fn heading_hyperlink_first_run_must_not_leak_markers() {
    let store = minimal_store();
    let images = ImageStore::new();

    let plain = Paragraph::with_runs(
        vec![Run::text("첫 문단", CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    let mut heading = Paragraph::with_runs(
        vec![Run::control(
            Control::Hyperlink { text: "링크".into(), url: "https://example.com".into() },
            CharShapeIndex::new(0),
        )],
        ParaShapeIndex::new(0),
    );
    heading.heading_level = Some(1);

    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(vec![plain, heading], PageSettings::a4()));
    let validated = doc.validate().expect("validate");

    let bytes = HwpxEncoder::encode(&validated, &store, &images).expect("encode");
    let xml = section_xml(&bytes, 0);
    assert!(!xml.contains("__HWP"), "내부 치환 마커 유출: {xml}");
    assert!(xml.contains("fieldBegin"), "하이퍼링크 치환 자체는 실행돼야 함: {xml}");
}

/// 가드는 Hyperlink 만이 아니라 전체-run 치환 키를
/// 쓰는 **모든** 마커를 덮어야 한다 (등록 키 대조 방식) — Bookmark(Span)
/// 생성처는 Hyperlink 와 다른 코드 경로다.
#[test]
fn heading_bookmark_first_run_must_not_leak_markers() {
    use hwpforge_foundation::BookmarkType;

    let store = minimal_store();
    let images = ImageStore::new();

    let plain = Paragraph::with_runs(
        vec![Run::text("첫 문단", CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    let mut heading = Paragraph::with_runs(
        vec![
            Run::control(
                Control::Bookmark { name: "표식".into(), bookmark_type: BookmarkType::SpanStart },
                CharShapeIndex::new(0),
            ),
            Run::text("제목", CharShapeIndex::new(0)),
            Run::control(
                Control::Bookmark { name: "표식".into(), bookmark_type: BookmarkType::SpanEnd },
                CharShapeIndex::new(0),
            ),
        ],
        ParaShapeIndex::new(0),
    );
    heading.heading_level = Some(1);

    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(vec![plain, heading], PageSettings::a4()));
    let validated = doc.validate().expect("validate");

    let bytes = HwpxEncoder::encode(&validated, &store, &images).expect("encode");
    let xml = section_xml(&bytes, 0);
    assert!(!xml.contains("__HWP"), "Bookmark 마커 유출: {xml}");
    // 마커 부재만으로는 치환 run 이 통째 사라져도 통과한다 —
    // 실제 bookmark 필드 전개까지 확인.
    assert!(
        xml.contains("bookmark") || xml.contains("BOOKMARK"),
        "치환이 실행되어 bookmark 필드가 전개돼야 함: {xml}"
    );
}

/// 정상 heading 텍스트 `"0"`·`"hp"` 는 치환 키 XML 과
/// substring 이 겹치더라도 marker run 이 아니다 — titleMark 를 오삭제하면
/// TOC 의미 손실 (정확 일치 가드가 이를 막는다).
#[test]
fn short_heading_text_keeps_title_mark() {
    let store = minimal_store();
    let images = ImageStore::new();

    for text in ["0", "hp"] {
        let plain = Paragraph::with_runs(
            vec![Run::text("첫 문단", CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        );
        // 같은 문단 뒤에 하이퍼링크 → charPrIDRef="0" 키가 등록되어
        // substring 대조라면 "0"/"hp" 가 오탐하는 구성.
        let mut heading = Paragraph::with_runs(
            vec![
                Run::text(text, CharShapeIndex::new(0)),
                Run::control(
                    Control::Hyperlink { text: "링크".into(), url: "https://example.com".into() },
                    CharShapeIndex::new(0),
                ),
            ],
            ParaShapeIndex::new(0),
        );
        heading.heading_level = Some(1);

        let mut doc = Document::new();
        doc.add_section(Section::with_paragraphs(vec![plain, heading], PageSettings::a4()));
        let validated = doc.validate().expect("validate");
        let bytes = HwpxEncoder::encode(&validated, &store, &images).expect("encode");
        let xml = section_xml(&bytes, 0);
        assert!(
            xml.contains("<hp:titleMark"),
            "정상 heading `{text}` 의 titleMark 가 오삭제됨: {xml}"
        );
        assert!(!xml.contains("__HWP"), "마커 유출: {xml}");
    }
}

/// Missing image assets must be refused at the final encode without output.
// 이것을 실패시키는 것: ImageReferenceUnresolved 의미 손상 분류를 false로 변경.
#[test]
fn stamper_rejects_unresolved_image_reference() {
    // 이것을 실패시키는 것: ImageReferenceUnresolved 의미 손상 분류를 false로 변경.
    use hwpforge_smithy_hwpx::stamp::{HwpxStamper, StamperError};

    let store = minimal_store();
    let picture = hwpforge_core::Image::from_path(
        "BinData/missing.png",
        hwpforge_foundation::HwpUnit::new(1000).unwrap(),
        hwpforge_foundation::HwpUnit::new(1000).unwrap(),
    );
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![
            Paragraph::with_runs(
                vec![Run::text("( )", CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            ),
            Paragraph::with_runs(
                vec![Run::image(picture, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            ),
        ],
        PageSettings::a4(),
    ));
    let validated = doc.validate().expect("validate");
    let outcome = HwpxEncoder::encode_with_diagnostics(
        &validated,
        &store,
        &ImageStore::new(),
        hwpforge_smithy_hwpx::EncodeOptions::default(),
    )
    .unwrap();
    assert!(outcome.warnings.iter().any(|w| matches!(w, hwpforge_smithy_hwpx::EncodeWarning::ImageReferenceUnresolved { reference, .. } if reference == "missing")));
    let base = outcome.bytes;

    assert_eq!(HwpxStamper::stamp(&base, &[]).unwrap_err().to_string(), "stamp preflight: unguarded candidate \"( )\" (section 0, paragraphs[0].runs[0].text [0..3]) has no spec — name it or ignore it explicitly");
    let base = package::splice(&base, "<hp:t>( )</hp:t>", "<hp:t><![CDATA[( )]]></hp:t>");
    let specs = HwpxStamper::plan_bytes(&base)
        .unwrap()
        .into_iter()
        .map(|c| hwpforge_smithy_hwpx::stamp::StampSpec {
            section: c.section,
            path: c.path,
            span: c.span,
            marker: c.marker,
            action: hwpforge_smithy_hwpx::stamp::StampAction::Field {
                name: "target".into(),
                hint: None,
            },
        })
        .collect::<Vec<_>>();
    let err = HwpxStamper::stamp(&base, &specs).expect_err("누락 그림 참조를 무음 반환하면 안 됨");

    // `Codec(String)` 이 아니라 typed 경고를 실은 변형이어야 한다.
    let StamperError::SemanticLoss { warnings, others } = &err else {
        panic!("다른 오류: {err:?}");
    };
    assert!(warnings.iter().all(|w| w.code() == "IMAGE_REFERENCE_UNRESOLVED"));
    assert!(!warnings.is_empty(), "의미 손상 경고가 비었다: {err:?}");
    assert!(
        warnings.iter().all(EncodeWarning::is_semantic_loss),
        "warnings 에 비-의미 손상이 섞였다: {warnings:?}"
    );
    assert!(
        !others.iter().any(EncodeWarning::is_semantic_loss),
        "others 에 의미 손상이 샜다: {others:?}"
    );
    // 프론트엔드(CLI/MCP stamp)가 찍는 문자열은 이 리팩터로 바뀌면 안 된다.
    assert!(
        err.to_string().starts_with("encode produced a semantic-loss warning (fail-closed): "),
        "Display 문자열이 드리프트했다: {err}"
    );
}

// 이것을 실패시키는 것: placeholder에도 titleMark 강제 부착 또는 spacer 본문 병합.
#[test]
fn hyperlink_heading_notes_keep_fields_and_number_heads() {
    for end in [false, true] {
        let mut heading = Paragraph::with_runs(
            vec![Run::control(
                Control::Hyperlink {
                    text: "링크".into(), url: "https://example.invalid/".into()
                },
                CharShapeIndex::new(0),
            )],
            ParaShapeIndex::new(0),
        );
        heading.heading_level = Some(1);
        let ctrl =
            if end { Control::endnote(vec![heading]) } else { Control::footnote(vec![heading]) };
        let mut doc = Document::new();
        doc.add_section(Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        ));
        let out = HwpxEncoder::encode_with_diagnostics(
            &doc.validate().unwrap(),
            &minimal_store(),
            &ImageStore::new(),
            hwpforge_smithy_hwpx::EncodeOptions::default(),
        )
        .unwrap();
        assert_eq!(
            out.warnings.iter().map(EncodeWarning::code).collect::<Vec<_>>(),
            ["TITLE_MARK_SKIPPED"]
        );
        let xml = section_xml(&out.bytes, 0);
        let root = note_xml::Element::parse(&xml);
        let note = root.find(if end { "hp:endNote" } else { "hp:footNote" });
        assert_eq!(note.descendants("hp:autoNum").len(), 1);
        assert_eq!(note.descendants("hp:fieldBegin").len(), 1);
        assert_eq!(note.descendants("hp:fieldEnd").len(), 1);
        assert!(note.descendants("hp:t").iter().any(|t| t.text == "링크"));
        assert!(!xml.contains("__HWP"));
        let read = HwpxDecoder::decode(&out.bytes).unwrap();
        let ctrl = read.document.sections()[0].paragraphs[0].runs[0].content.as_control().unwrap();
        let ps = match ctrl {
            Control::Footnote { paragraphs, .. } | Control::Endnote { paragraphs, .. } => {
                paragraphs
            }
            _ => panic!("note"),
        };
        assert!(
            matches!(ps[0].runs[0].content.as_control(), Some(Control::Hyperlink { text, .. }) if text == "링크")
        );
    }
}
#[path = "support/xml.rs"]
mod note_xml;
