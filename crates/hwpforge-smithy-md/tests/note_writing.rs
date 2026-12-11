//! Note definitions retain their ownership across reference hosts.
#[path = "support/document.rs"]
mod document;
use document::{para, text, u};
use hwpforge_core::{Control, Paragraph, Run, RunContent, StyleLookup, Table, TableCell, TableRow};
use hwpforge_foundation::CharShapeIndex;
use hwpforge_smithy_md::{MdDecoder, MdEncoder, MdOutput};

struct Plain;
impl StyleLookup for Plain {}
fn table() -> Run {
    Run::table(
        Table::new(vec![TableRow::new(vec![TableCell::new(
            vec![para(vec![text("CELL")])],
            u(8000),
        )])]),
        CharShapeIndex::new(0),
    )
}
fn write(ps: Vec<Paragraph>, end: bool, host: usize) -> MdOutput {
    let note = if end { Control::endnote(ps) } else { Control::footnote(ps) };
    let p = para(vec![text("BEFORE"), Run::control(note, CharShapeIndex::new(0)), text("AFTER")]);
    let runs = if host == 0 {
        p.runs.clone()
    } else {
        let mut t = table();
        let RunContent::Table(inner) = &mut t.content else { unreachable!() };
        inner.rows[0].cells[0].paragraphs = vec![p];
        if host == 2 {
            inner.rows[0].cells[0].col_span = 2;
        }
        vec![t]
    };
    MdEncoder::encode_styled(&document::doc(runs).validate().unwrap(), &Plain)
}

// 이것을 실패시키는 것: 미주 정의의 참조 접두사 e를 비우기.
#[test]
fn plain_note_definitions_keep_reference_hosts() {
    for end in [false, true] {
        for host in 0..3 {
            let out = write(vec![para(vec![text("FIRST")]), para(vec![text("SECOND")])], end, host);
            let label = if end { "e1" } else { "1" };
            assert!(out.markdown.ends_with(&format!("[^{label}]: FIRST\n\n    SECOND")));
            assert!(out.warnings.is_empty());
            assert!(MdDecoder::decode_with_default(&out.markdown).is_ok());
        }
    }
}

// 이것을 실패시키는 것: 정의의 표를 그리는 비보호 경로에서 표 출력을 비우기.
#[test]
fn note_first_blocks_keep_existing_layout() {
    for end in [false, true] {
        for second in [false, true] {
            for host in 0..3 {
                for (runs, expected) in [
                    (vec![table()], "| CELL |\n| --- |"),
                    (vec![text("A\n\nB"), table()], "A\n\nB\n| CELL |\n| --- |"),
                    (vec![table(), text("TAIL")], "| CELL |\n| --- |TAIL"),
                    (vec![text("\n"), table()], "| CELL |\n| --- |"),
                ] {
                    let mut ps = vec![para(runs)];
                    if second {
                        ps.insert(0, para(vec![text("FIRST")]));
                    }
                    let out = write(ps, end, host);
                    let label = if end { "e1" } else { "1" };
                    let body = if second {
                        format!("FIRST\n\n    {}", expected.replace('\n', "\n    "))
                    } else {
                        expected.into()
                    };
                    assert!(
                        out.markdown.ends_with(&format!("[^{label}]: {body}")),
                        "{}",
                        out.markdown
                    );
                    assert!(out.warnings.is_empty());
                    assert!(MdDecoder::decode_with_default(&out.markdown).is_ok());
                }
            }
        }
    }
}

// 이것을 실패시키는 것: 첫 정의 문단의 빈 줄 뒤에 네 칸을 붙이기.
#[test]
fn first_note_blank_lines_keep_existing_projection() {
    for raw in ["a\n\nb", "a\n \nb", "a\n\t\nb"] {
        let out = write(vec![para(vec![text(raw)])], false, 0);
        assert_eq!(out.markdown, format!("BEFORE[^1]AFTER\n\n[^1]: {raw}"));
        let decoded = MdDecoder::decode_with_default(&out.markdown).unwrap();
        assert_eq!(decoded.document.sections()[0].paragraphs[1].text_content(), "b");
        assert!(out.warnings.is_empty());
    }
}

// 이것을 실패시키는 것: 문단 목록 끝의 보류 코드 내보내기를 지우기.
#[test]
fn code_buffers_finish_each_section() {
    use hwpforge_core::{Document, PageSettings, Section};
    use hwpforge_smithy_hwpx::{HwpxRegistryBridge, HwpxStyleLookup};
    let decoded = MdDecoder::decode_with_default("```\nCODE\n```").unwrap();
    let bridge = HwpxRegistryBridge::from_registry(&decoded.style_registry).unwrap();
    let rebound = bridge.rebind_draft_document(decoded.document).unwrap();
    let mut doc = Document::new();
    for _ in 0..2 {
        doc.add_section(Section::with_paragraphs(
            rebound.sections()[0].paragraphs.clone(),
            PageSettings::a4(),
        ));
    }
    let images = hwpforge_core::ImageStore::new();
    let out = MdEncoder::encode_styled(
        &doc.validate().unwrap(),
        &HwpxStyleLookup::new(bridge.style_store(), &images),
    );
    assert_eq!(out.markdown, "```\nCODE\n```\n\n<!-- hwpforge:section -->\n\n```\nCODE\n```");
    assert!(out.warnings.is_empty());
    let read = MdDecoder::decode_with_default(&out.markdown).unwrap();
    assert_eq!(read.document.sections().len(), 2);
    assert!(read.document.sections().iter().all(|s| s.paragraphs[0].text_content() == "CODE"));
}
