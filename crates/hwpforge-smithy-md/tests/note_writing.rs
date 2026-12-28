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
    let out = MdEncoder::encode_styled(&document::doc(runs).validate().unwrap(), &Plain);
    assert_output(&out);
    out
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

// 이것을 실패시키는 것: 읽은 주석 표를 글로 바꾸거나 문단 순서를
// 뒤집기.
#[test]
fn note_first_blocks_keep_their_container() {
    for end in [false, true] {
        for second in [false, true] {
            for host in 0..3 {
                for (runs, expected, texts) in [
                    (vec![table()], "| CELL |\n| --- |", vec![""]),
                    (
                        vec![text("A\n\nB"), table()],
                        "A\n\nB\n| CELL |\n| --- |",
                        vec!["A", "B", ""],
                    ),
                    (vec![table(), text("TAIL")], "| CELL |\n| --- |\n\nTAIL", vec!["", "TAIL"]),
                    (vec![text("\n"), table()], "| CELL |\n| --- |", vec![""]),
                ] {
                    let mut ps = vec![para(runs)];
                    if second {
                        ps.insert(0, para(vec![text("FIRST")]));
                    }
                    let out = write(ps, end, host);
                    let label = if end { "e1" } else { "1" };
                    let body = if second {
                        format!(
                            "FIRST\n\n{}",
                            expected
                                .split('\n')
                                .map(|line| if line.is_empty() {
                                    String::new()
                                } else {
                                    format!("    {line}")
                                })
                                .collect::<Vec<_>>()
                                .join("\n")
                        )
                    } else {
                        expected
                            .split('\n')
                            .map(|line| {
                                if line.is_empty() {
                                    String::new()
                                } else {
                                    format!("    {line}")
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                            .strip_prefix("    ")
                            .unwrap()
                            .to_string()
                    };
                    assert!(
                        out.markdown.ends_with(&format!("[^{label}]: {body}")),
                        "{}",
                        out.markdown
                    );
                    assert!(out.warnings.is_empty());
                    let decoded = MdDecoder::decode_with_default(&out.markdown).unwrap();
                    let note = find_note(&decoded.document.sections()[0].paragraphs).unwrap();
                    assert_eq!(
                        note.iter().flat_map(|p| &p.runs).filter(|r| r.content.is_table()).count(),
                        1
                    );
                    let mut expected_texts = texts;
                    if second {
                        expected_texts.insert(0, "FIRST");
                    }
                    assert_eq!(
                        note.iter().map(Paragraph::text_content).collect::<Vec<_>>(),
                        expected_texts
                    );
                }
            }
        }
    }
}

// 이것을 실패시키는 것: 공백·탭뿐인 줄을 빈 줄 판정에서 빼기.
#[test]
fn first_note_blank_lines_stay_inside_the_definition() {
    for raw in ["a\n\nb", "a\n \nb", "a\n\t\nb"] {
        let out = write(vec![para(vec![text(raw)])], false, 0);
        assert_eq!(
            out.markdown,
            format!("BEFORE[^1]AFTER\n\n[^1]: {}", raw.replace("\nb", "\n    b"))
        );
        let decoded = MdDecoder::decode_with_default(&out.markdown).unwrap();
        assert_eq!(decoded.document.sections()[0].paragraphs.len(), 1);
        assert_eq!(
            find_note(&decoded.document.sections()[0].paragraphs)
                .unwrap()
                .iter()
                .map(Paragraph::text_content)
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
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

fn assert_output(out: &MdOutput) {
    use std::collections::BTreeSet;
    let mut references = BTreeSet::new();
    let mut definitions = BTreeSet::new();
    for part in out.markdown.split("[^").skip(1) {
        let (label, tail) = part.split_once(']').unwrap();
        if tail.starts_with(':') {
            definitions.insert(label);
        } else {
            references.insert(label);
        }
    }
    assert_eq!(references, definitions, "{}", out.markdown);
    MdDecoder::decode_with_default(&out.markdown).unwrap();
}
fn find_note(ps: &[Paragraph]) -> Option<&[Paragraph]> {
    for p in ps {
        for run in &p.runs {
            match &run.content {
                RunContent::Control(c) => match c.as_ref() {
                    Control::Footnote { paragraphs, .. } | Control::Endnote { paragraphs, .. } => {
                        return Some(paragraphs)
                    }
                    _ => {}
                },
                RunContent::Table(t) => {
                    for row in &t.rows {
                        for cell in &row.cells {
                            if let Some(note) = find_note(&cell.paragraphs) {
                                return Some(note);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    None
}

fn write_markdown(input: &str, host: usize) -> MdOutput {
    use hwpforge_smithy_hwpx::{HwpxDecoder, HwpxEncoder, HwpxRegistryBridge, HwpxStyleLookup};
    let decoded = MdDecoder::decode_with_default(input).unwrap();
    let bridge = HwpxRegistryBridge::from_registry(&decoded.style_registry).unwrap();
    let mut doc = bridge.rebind_draft_document(decoded.document).unwrap();
    if host != 0 {
        let mut t = table();
        let RunContent::Table(inner) = &mut t.content else { unreachable!() };
        inner.rows[0].cells[0].paragraphs = doc.sections()[0].paragraphs.clone();
        if host == 2 {
            inner.rows[0].cells[0].col_span = 2;
        }
        doc.sections_mut()[0].paragraphs = vec![para(vec![t])];
    }
    let images = hwpforge_core::ImageStore::new();
    let bytes =
        HwpxEncoder::encode(&doc.validate().unwrap(), bridge.style_store(), &images).unwrap();
    let read = HwpxDecoder::decode(&bytes).unwrap();
    let out = MdEncoder::encode_styled(
        &read.document.validate().unwrap(),
        &HwpxStyleLookup::new(&read.style_store, &read.image_store),
    );
    assert_output(&out);
    out
}

// 이것을 실패시키는 것: 주석 역할 대신 본문 역할로 목록 연속 이름을
// 해석하기.
#[test]
fn note_list_continuations_keep_their_role() {
    for label in ["1", "e1"] {
        for host in 0..3 {
            for block in ["- ITEM\n\n  TAIL", "1. OUTER\n   - [x] INNER\n\n     TAIL"] {
                let input = format!("R[^{label}]\n\n[^{label}]: {}", block.replace('\n', "\n    "));
                let out = write_markdown(&input, host);
                let read = MdDecoder::decode_with_default(&out.markdown).unwrap();
                let ps = find_note(&read.document.sections()[0].paragraphs).unwrap();
                let last = ps.last().unwrap();
                assert_eq!(last.text_content(), "TAIL");
                let name = match (label, block.starts_with('1')) {
                    ("1", false) => "__hwpforge_md_footnote_list_continuation_level_0",
                    ("e1", false) => "__hwpforge_md_endnote_list_continuation_level_0",
                    ("1", true) => "__hwpforge_md_footnote_list_continuation_level_1",
                    _ => "__hwpforge_md_endnote_list_continuation_level_1",
                };
                assert_eq!(
                    last.para_shape_id,
                    read.style_registry.get_style(name).unwrap().para_shape_id
                );
                assert!(!out
                    .warnings
                    .iter()
                    .any(|w| matches!(w, hwpforge_smithy_md::MdWarning::ListSemanticsLost { .. })));
            }
        }
    }
}

// 이것을 실패시키는 것: 코드 연속 이름 해석에서 주석 역할을 비우기.
#[test]
fn note_code_continuations_keep_their_role() {
    for label in ["1", "e1"] {
        let input =
            format!("R[^{label}]\n\n[^{label}]: - ITEM\n\n      ```\n       CODE\n      ```");
        let out = write_markdown(&input, 0);
        assert!(out.markdown.contains("\n      ```\n       CODE\n      ```"), "{}", out.markdown);
        let read = MdDecoder::decode_with_default(&out.markdown).unwrap();
        let ps = find_note(&read.document.sections()[0].paragraphs).unwrap();
        assert_eq!(ps.last().unwrap().text_content(), " CODE");
        assert_eq!(
            ps.last().unwrap().para_shape_id,
            read.style_registry
                .get_style(if label == "1" {
                    "__hwpforge_md_footnote_code_continuation_level_0"
                } else {
                    "__hwpforge_md_endnote_code_continuation_level_0"
                })
                .unwrap()
                .para_shape_id
        );
    }
}

// 이것을 실패시키는 것: 주석 경로 안의 모든 목록 손실 경고를 지우기.
#[test]
fn note_lists_report_only_actual_projection() {
    let out = write_markdown("R[^1]\n\n[^1]: - ITEM\n\n    | CELL |\n    | --- |", 0);
    assert!(!out
        .warnings
        .iter()
        .any(|w| matches!(w, hwpforge_smithy_md::MdWarning::ListSemanticsLost { .. })));
    let decoded = MdDecoder::decode_with_default("R[^1]\n\n[^1]: | CELL |\n    | --- |").unwrap();
    let bridge =
        hwpforge_smithy_hwpx::HwpxRegistryBridge::from_registry(&decoded.style_registry).unwrap();
    let mut doc = bridge.rebind_draft_document(decoded.document).unwrap();
    let mut list_seed = MdDecoder::decode_with_default("- ITEM").unwrap();
    let list_bridge =
        hwpforge_smithy_hwpx::HwpxRegistryBridge::from_registry(&list_seed.style_registry).unwrap();
    let list_doc =
        list_bridge.rebind_draft_document(std::mem::take(&mut list_seed.document)).unwrap();
    // The seed registrations for body/list styles are identical in both registries.
    let RunContent::Control(c) = &mut doc.sections_mut()[0].paragraphs[0].runs[1].content else {
        panic!()
    };
    let Control::Footnote { paragraphs, .. } = c.as_mut() else { panic!() };
    let RunContent::Table(t) = &mut paragraphs[0].runs[0].content else { panic!() };
    t.rows[0].cells[0].paragraphs = list_doc.sections()[0].paragraphs.clone();
    let images = hwpforge_core::ImageStore::new();
    let out = MdEncoder::encode_styled(
        &doc.validate().unwrap(),
        &hwpforge_smithy_hwpx::HwpxStyleLookup::new(bridge.style_store(), &images),
    );
    assert_output(&out);
    let losses: Vec<_> = out
        .warnings
        .iter()
        .filter_map(|w| match w {
            hwpforge_smithy_md::MdWarning::ListSemanticsLost { path, .. } => Some(path.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        losses,
        [concat!(
            "paragraphs[0].runs[1].control.footnote.paragraphs[0].runs[0]",
            ".table.rows[0].cells[0].paragraphs[0]",
        )]
    );
}

// 이것을 실패시키는 것: 정의의 실제 블록 사이 글 검사 호출을 지우기.
#[test]
fn note_text_between_blocks_cannot_create_a_list() {
    use hwpforge_core::control::{AutoNumberFormat, AutoNumberKind};
    let number = Run::control(
        Control::AutoNumber {
            kind: AutoNumberKind::Table,
            num: 1,
            format: AutoNumberFormat::default(),
        },
        CharShapeIndex::new(0),
    );
    let out = write(vec![para(vec![table(), number, text(". ITEM")])], false, 0);
    let read = MdDecoder::decode_with_default(&out.markdown).unwrap();
    let ps = find_note(&read.document.sections()[0].paragraphs).unwrap();
    assert_eq!(ps.len(), 2);
    assert!(ps[0].runs[0].content.is_table());
    assert_eq!(ps[1].text_content(), "1. ITEM");
    assert!(read.style_registry.para_shape(ps[1].para_shape_id).unwrap().list.is_none());
    assert_eq!(
        out.warnings
            .iter()
            .filter(|w| matches!(w, hwpforge_smithy_md::MdWarning::MarkupWrittenAsText { .. }))
            .count(),
        1
    );
}

// 이것을 실패시키는 것: 코드 연속 문단의 글만 있다는 조건을 지워 표도
// 코드로 처리하기.
#[test]
fn note_code_continuations_keep_objects() {
    for label in ["1", "e1"] {
        let read = MdDecoder::decode_with_default(&format!(
            "R[^{label}]\n\n[^{label}]: - ITEM\n\n      ```\n      CODE\n      ```"
        ))
        .unwrap();
        let bridge =
            hwpforge_smithy_hwpx::HwpxRegistryBridge::from_registry(&read.style_registry).unwrap();
        let mut doc = bridge.rebind_draft_document(read.document).unwrap();
        let RunContent::Control(c) = &mut doc.sections_mut()[0].paragraphs[0].runs[1].content
        else {
            panic!()
        };
        let (Control::Footnote { paragraphs, .. } | Control::Endnote { paragraphs, .. }) =
            c.as_mut()
        else {
            panic!()
        };
        paragraphs.last_mut().unwrap().runs.push(table());
        let images = hwpforge_core::ImageStore::new();
        let out = MdEncoder::encode_styled(
            &doc.validate().unwrap(),
            &hwpforge_smithy_hwpx::HwpxStyleLookup::new(bridge.style_store(), &images),
        );
        assert_output(&out);
        let read = MdDecoder::decode_with_default(&out.markdown).unwrap();
        let ps = find_note(&read.document.sections()[0].paragraphs).unwrap();
        assert_eq!(ps.iter().flat_map(|p| &p.runs).filter(|r| r.content.is_table()).count(), 1);
        assert!(out.markdown.contains("\n      | CELL |\n      | --- |"));
    }
}

// 이것을 실패시키는 것: 목록 문단마다 전체 원본 위치 색인을 다시
// 만들기.
#[test]
#[cfg_attr(coverage, ignore = "timing bound; the coverage build is instrumented")]
fn large_note_lists_finish_with_linear_growth() {
    use std::time::{Duration, Instant};
    // Alternate sizes and compare medians to spread transient load over both.
    let mut elapsed = [Vec::new(), Vec::new()];
    for index in [0, 1, 0, 1, 0, 1] {
        let n = [2_000, 8_000][index];
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let seed = MdDecoder::decode_with_default("- ITEM").unwrap();
            let bridge =
                hwpforge_smithy_hwpx::HwpxRegistryBridge::from_registry(&seed.style_registry)
                    .unwrap();
            let doc = bridge.rebind_draft_document(seed.document).unwrap();
            let ps = vec![doc.sections()[0].paragraphs[0].clone(); n];
            let input =
                document::doc(vec![Run::control(Control::footnote(ps), CharShapeIndex::new(0))])
                    .validate()
                    .unwrap();
            let images = hwpforge_core::ImageStore::new();
            let start = Instant::now();
            let out = MdEncoder::encode_styled(
                &input,
                &hwpforge_smithy_hwpx::HwpxStyleLookup::new(bridge.style_store(), &images),
            );
            let duration = start.elapsed();
            assert_output(&out);
            let read = MdDecoder::decode_with_default(&out.markdown).unwrap();
            assert_eq!(find_note(&read.document.sections()[0].paragraphs).unwrap().len(), n);
            sender.send(duration).unwrap();
        });
        elapsed[index].push(
            receiver
                .recv_timeout(Duration::from_secs(20))
                .expect("note list rendering exceeded its time bound"),
        );
    }
    elapsed.iter_mut().for_each(|times| times.sort());
    assert!(
        elapsed[1][1].as_secs_f64() < 8.0 * elapsed[0][1].as_secs_f64().max(1e-3),
        "{elapsed:?}"
    );
}

// 이것을 실패시키는 것: 글 문단마다 원본 위치 색인을 다시 만들기.
#[test]
#[cfg_attr(coverage, ignore = "timing bound; the coverage build is instrumented")]
fn large_note_text_finishes_with_linear_growth() {
    use std::time::{Duration, Instant};
    let mut elapsed = [Vec::new(), Vec::new()];
    for index in [0, 1, 0, 1, 0, 1] {
        let n = [2_000, 8_000][index];
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let input = document::doc(vec![Run::control(
                Control::footnote(vec![para(vec![text("TEXT")]); n]),
                CharShapeIndex::new(0),
            )])
            .validate()
            .unwrap();
            let start = Instant::now();
            let out = MdEncoder::encode_styled(&input, &Plain);
            let duration = start.elapsed();
            assert_output(&out);
            let read = MdDecoder::decode_with_default(&out.markdown).unwrap();
            assert_eq!(find_note(&read.document.sections()[0].paragraphs).unwrap().len(), n);
            assert!(out.warnings.is_empty());
            sender.send(duration).unwrap();
        });
        elapsed[index].push(
            receiver
                .recv_timeout(Duration::from_secs(20))
                .expect("note text rendering exceeded its time bound"),
        );
    }
    elapsed.iter_mut().for_each(|times| times.sort());
    assert!(
        elapsed[1][1].as_secs_f64() < 8.0 * elapsed[0][1].as_secs_f64().max(1e-3),
        "{elapsed:?}"
    );
}

// 이것을 실패시키는 것: 첫 빈 줄 뒤 줄의 앞 공백·탭 벗기기를 지우기.
#[test]
fn note_continuations_replace_leading_whitespace() {
    // These are the paragraph texts read from the previous definition layout.
    let expected = ["- x", "[r]: /u"];
    for indent in ["", " ", "    ", "        ", "\t"] {
        for end in [false, true] {
            for host in 0..3 {
                let out =
                    write(vec![para(vec![text(&format!("- x\n\n{indent}[r]: /u"))])], end, host);
                assert!(out.warnings.is_empty(), "{:?}", out.warnings);
                let decoded = MdDecoder::decode_with_default(&out.markdown).unwrap();
                assert!(decoded.warnings.is_empty());
                let actual: Vec<_> = find_note(&decoded.document.sections()[0].paragraphs)
                    .unwrap()
                    .iter()
                    .map(Paragraph::text_content)
                    .collect();
                assert_eq!(actual, expected);
                assert_eq!(decoded.document.sections()[0].paragraphs.len(), 1);
            }
        }
    }
}

// 이것을 실패시키는 것: 평탄화된 글상자·도형을 실제 블록으로
// 분류하기.
#[test]
fn flattened_note_shapes_keep_plain_text_line_layout() {
    use hwpforge_core::caption::{Caption, CaptionSide};
    use hwpforge_core::control::ShapePoint;
    for raw in ["a\nb", "a\rb", "a\r\nb", "a\n\nb", "a\n \nb"] {
        let ps = vec![para(vec![text(raw)])];
        let mut polygon = Control::polygon(vec![
            ShapePoint::new(0, 0),
            ShapePoint::new(1000, 0),
            ShapePoint::new(0, 1000),
        ])
        .unwrap();
        if let Control::Polygon { paragraphs, .. } = &mut polygon {
            *paragraphs = ps.clone();
        }
        let mut caption = Control::rect(u(1000), u(1000)).unwrap();
        if let Control::Rect { caption, .. } = &mut caption {
            *caption = Some(Caption::new(ps.clone(), CaptionSide::Bottom));
        }
        for control in [
            Control::text_box(ps.clone(), u(1000), u(1000)),
            Control::ellipse_with_text(u(1000), u(1000), ps),
            polygon,
            caption,
        ] {
            for end in [false, true] {
                for host in 0..3 {
                    let out = write(
                        vec![para(vec![Run::control(control.clone(), CharShapeIndex::new(0))])],
                        end,
                        host,
                    );
                    let expected = match raw {
                        "a\n\nb" => "a\n\n    b",
                        "a\n \nb" => "a\n \n    b",
                        _ => "a\nb",
                    };
                    let label = if end { "e1" } else { "1" };
                    assert!(
                        out.markdown.ends_with(&format!("[^{label}]: {expected}")),
                        "{}",
                        out.markdown
                    );
                    assert!(!out.warnings.iter().any(|w| matches!(
                        w,
                        hwpforge_smithy_md::MdWarning::MarkupWrittenAsText { .. }
                    )));
                    let decoded = MdDecoder::decode_with_default(&out.markdown).unwrap();
                    let ps = &decoded.document.sections()[0].paragraphs;
                    assert_eq!(ps.len(), 1);
                    let note = find_note(ps).unwrap();
                    assert_eq!(
                        note.iter().map(Paragraph::text_content).collect::<Vec<_>>(),
                        if raw.contains("\n\n") || raw.contains("\n \n") {
                            vec!["a", "b"]
                        } else {
                            vec!["a b"]
                        }
                    );
                }
            }
        }
    }
}

fn note_run(end: bool, ps: Vec<Paragraph>) -> Run {
    Run::control(
        if end { Control::endnote(ps) } else { Control::footnote(ps) },
        CharShapeIndex::new(0),
    )
}

// 이것을 실패시키는 것: 부모 자리 예약을 자식 렌더 뒤로 옮기거나 자식
// 정의 채우기를 생략하기.
#[test]
fn nested_notes_keep_references_and_definition_order() {
    let b = note_run(false, vec![para(vec![text("B")])]);
    let e = note_run(true, vec![para(vec![text("E"), b])]);
    let a = note_run(false, vec![para(vec![text("A"), e])]);
    let c = note_run(false, vec![para(vec![text("C")])]);
    let out =
        MdEncoder::encode_styled(&document::doc(vec![text("R"), a, c]).validate().unwrap(), &Plain);
    assert_output(&out);
    assert_eq!(out.markdown, "R[^1][^3]\n\n[^1]: A[^e1]\n\n[^2]: B\n\n[^3]: C\n\n[^e1]: E[^2]");
    let read = MdDecoder::decode_with_default(&out.markdown).unwrap();
    let a = find_note(&read.document.sections()[0].paragraphs).unwrap();
    assert_eq!(a[0].text_content(), "A");
    let e = find_note(a).unwrap();
    assert_eq!(e[0].text_content(), "E");
    assert!(matches!(a[0].runs[1].content.as_control(), Some(Control::Endnote { .. })));
    assert_eq!(find_note(e).unwrap()[0].text_content(), "B");
}

// 이것을 실패시키는 것: 배치 경고를 바깥 문단 경로로 축약하거나 자식
// 완료 순서로 추가하기.
#[test]
fn nested_note_warnings_keep_original_paths_and_order() {
    use hwpforge_smithy_md::MdWarning;
    let child =
        note_run(true, vec![para(vec![text("E"), note_run(false, vec![para(vec![text("B")])])])]);
    let sibling = note_run(true, vec![para(vec![text("S")])]);
    for host in 0..3 {
        let out = write(vec![para(vec![text("A"), child.clone(), sibling.clone()])], false, host);
        let prefix = if host == 0 {
            "paragraphs[0].runs[1]"
        } else {
            "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[1]"
        };
        let paths = [
            format!("{prefix}.control.footnote.paragraphs[0].runs[1]"),
            format!(
                concat!(
                    "{}",
                    ".control.footnote.paragraphs[0].runs[1]",
                    ".control.endnote.paragraphs[0].runs[1]"
                ),
                prefix,
            ),
            format!("{prefix}.control.footnote.paragraphs[0].runs[2]"),
        ];
        let actual: Vec<_> = out
            .warnings
            .iter()
            .map(|w| match w {
                MdWarning::PlacementIncompatible {
                    construct: "nested_note",
                    path: Some(path),
                    range: None,
                } => {
                    assert_eq!(path.section(), 0);
                    path.relative().to_string()
                }
                _ => panic!("unexpected warning: {w:?}"),
            })
            .collect();
        assert_eq!(actual, paths);
    }
}

// 이것을 실패시키는 것: 본문·GFM 칸·HTML 칸 중 한 진입의 주석 등록
// 호출을 지우기.
#[test]
fn nested_note_definitions_match_across_reference_hosts() {
    for outer_end in [false, true] {
        for inner_end in [false, true] {
            for inner_host in 0..3 {
                let child = note_run(inner_end, vec![para(vec![text("CHILD")])]);
                let payload = if inner_host == 0 {
                    child
                } else {
                    let mut t = table();
                    let RunContent::Table(value) = &mut t.content else { unreachable!() };
                    value.rows[0].cells[0].paragraphs = vec![para(vec![child])];
                    if inner_host == 2 {
                        value.rows[0].cells[0].col_span = 2;
                    }
                    t
                };
                let mut expected = None;
                for host in 0..3 {
                    let out =
                        write(vec![para(vec![text("PARENT"), payload.clone()])], outer_end, host);
                    let definition = out.markdown.split_once("\n\n[^").unwrap().1.to_string();
                    if let Some(expected) = &expected {
                        assert_eq!(&definition, expected);
                    } else {
                        expected = Some(definition);
                    }
                    let read = MdDecoder::decode_with_default(&out.markdown).unwrap();
                    let parent = find_note(&read.document.sections()[0].paragraphs).unwrap();
                    assert_eq!(find_note(parent).unwrap()[0].text_content(), "CHILD");
                }
            }
        }
    }
}

// 이것을 실패시키는 것: 빈 자식만 가진 부모의 재귀 빈 판정을 지우거나
// 생략 전에 번호를 예약하기.
#[test]
fn recursively_empty_notes_skip_parent_and_keep_numbers() {
    use hwpforge_smithy_md::MdWarning;
    for end in [false, true] {
        let blank = note_run(!end, vec![para(vec![text(" \t")])]);
        let parent = note_run(end, vec![para(vec![text(" "), blank])]);
        let next = note_run(end, vec![para(vec![text("NEXT")])]);
        let out = MdEncoder::encode_styled(
            &document::doc(vec![text("R"), parent, next]).validate().unwrap(),
            &Plain,
        );
        assert_output(&out);
        let label = if end { "e1" } else { "1" };
        assert_eq!(out.markdown, format!("R[^{label}]\n\n[^{label}]: NEXT"));
        assert_eq!(out.warnings.len(), 1);
        assert!(matches!(
            &out.warnings[0],
            MdWarning::RepresentationLost { kind, reason: "empty_note", paths, range: None }
            if *kind == if end { "endnote" } else { "footnote" }
                && paths.len() == 1 && paths[0].relative() == "paragraphs[0].runs[1]"
        ));
        let out = write(
            vec![para(vec![
                text("A"),
                note_run(end, vec![para(vec![])]),
                note_run(end, vec![para(vec![text("B")])]),
            ])],
            end,
            0,
        );
        assert_output(&out);
        assert!(out.markdown.contains(if end { "A[^e2]" } else { "A[^2]" }));
    }
}

// 이것을 실패시키는 것: 평문 대체에서 등록한 자식 참조 조회를 없애기.
#[test]
fn note_fallback_reuses_registered_occurrences() {
    let out = write(
        vec![para(vec![text("A\n---\n"), note_run(false, vec![para(vec![text("CHILD")])])])],
        false,
        0,
    );
    assert_output(&out);
    assert_eq!(out.markdown, "BEFORE[^1]AFTER\n\n[^1]: A \\-\\-\\- [^2]\n\n[^2]: CHILD");
    assert_eq!(
        out.warnings
            .iter()
            .filter(|w| matches!(w, hwpforge_smithy_md::MdWarning::PlacementIncompatible { .. }))
            .count(),
        1
    );
    assert_eq!(
        out.warnings
            .iter()
            .filter(|w| matches!(w, hwpforge_smithy_md::MdWarning::MarkupWrittenAsText { .. }))
            .count(),
        1
    );
}

// 이것을 실패시키는 것: 열린 목록의 이어쓰기 판정을 끄기.
#[test]
fn body_and_nested_note_lists_keep_independent_continuations() {
    let input = concat!(
        "- OUTER[^a]\n\n  TAIL\n\n[^a]: - INNER[^b]\n\n      NOTE TAIL",
        "\n\n[^b]: - CHILD\n\n      CHILD TAIL",
    );
    let out = write_markdown(input, 0);
    let read = MdDecoder::decode_with_default(&out.markdown).unwrap();
    let ps = &read.document.sections()[0].paragraphs;
    assert_eq!(ps[1].text_content(), "TAIL");
    let note = find_note(ps).unwrap();
    assert_eq!(note[1].text_content(), "NOTE TAIL");
    let child = find_note(note).unwrap();
    assert_eq!(child[1].text_content(), "CHILD TAIL");
    for (p, name) in [
        (&ps[1], "__hwpforge_md_list_continuation_level_0"),
        (&note[1], "__hwpforge_md_footnote_list_continuation_level_0"),
        (&child[1], "__hwpforge_md_footnote_list_continuation_level_0"),
    ] {
        assert_eq!(p.para_shape_id, read.style_registry.get_style(name).unwrap().para_shape_id);
    }
}

// 이것을 실패시키는 것: 복제 별칭을 원본 Control 주소로 풀지 않기.
#[test]
fn memo_anchor_nested_notes_keep_original_warning_paths() {
    let child = note_run(true, vec![para(vec![text("CHILD")])]);
    let parent = note_run(false, vec![para(vec![text("PARENT"), child])]);
    let memo = Run::control(
        Control::memo_with_anchor(vec![para(vec![text("MEMO")])], vec![parent]),
        CharShapeIndex::new(0),
    );
    let out = MdEncoder::encode_styled(&document::doc(vec![memo]).validate().unwrap(), &Plain);
    assert_output(&out);
    let warnings: Vec<_> = out
        .warnings
        .iter()
        .filter_map(|w| match w {
            hwpforge_smithy_md::MdWarning::PlacementIncompatible {
                path: Some(p),
                range: None,
                ..
            } => Some(p.relative()),
            _ => None,
        })
        .collect();
    assert_eq!(
        warnings,
        [concat!(
            "paragraphs[0].runs[0].control.memo.anchor[0].runs[0]",
            ".control.footnote.paragraphs[0].runs[1]",
        )]
    );
}

// 이것을 실패시키는 것: 가장 깊은 주석 정의 채우기를 빼거나
// 같은 내용의 발생처를 하나로 합치기.
#[test]
fn sibling_and_deep_notes_keep_each_occurrence() {
    let children = (0..512).map(|_| note_run(false, vec![para(vec![text("SAME")])])).collect();
    let out = write(vec![para(children)], false, 0);
    assert_eq!(
        out.warnings
            .iter()
            .filter(|w| matches!(w, hwpforge_smithy_md::MdWarning::PlacementIncompatible { .. }))
            .count(),
        512
    );
    assert!(out.markdown.ends_with("[^513]: SAME"));
    let mut child = note_run(false, vec![para(vec![text("LAST")])]);
    // Each note consumes one Core nesting level; 32 is the accepted boundary.
    for _ in 1..hwpforge_core::MAX_NESTING_DEPTH {
        child = note_run(false, vec![para(vec![text("N"), child])]);
    }
    let out = MdEncoder::encode_styled(&document::doc(vec![child]).validate().unwrap(), &Plain);
    assert_output(&out);
    assert_eq!(out.warnings.len(), 31);
    assert!(out.markdown.ends_with("[^32]: LAST"));
}

// 이것을 실패시키는 것: 평문 후보의 되읽기 검사를 지우기.
#[test]
fn unreadable_plain_note_keeps_original_formatting() {
    use hwpforge_foundation::UnderlineType;
    use hwpforge_smithy_md::MdError;
    struct Underlined;
    impl StyleLookup for Underlined {
        fn char_underline(&self, id: CharShapeIndex) -> Option<UnderlineType> {
            (id.get() == 1).then_some(UnderlineType::Bottom)
        }
    }
    let raw = "x".repeat(8_388_609);
    let input = document::doc(vec![
        text("R"),
        Run::control(
            Control::footnote(vec![para(vec![Run::text(&raw, CharShapeIndex::new(1))])]),
            CharShapeIndex::new(0),
        ),
    ])
    .validate()
    .unwrap();
    let out = MdEncoder::encode_styled(&input, &Underlined);
    assert!(out.markdown == format!("R[^1]\n\n[^1]: <u>{}</u>", "x".repeat(8_388_609)));
    assert_eq!(out.warnings, []);
    for markdown in [&out.markdown, &format!("R[^1]\n\n[^1]: {}", "x".repeat(8_388_609))] {
        assert!(matches!(
            MdDecoder::decode_with_default(markdown),
            Err(MdError::NoteExpansionBudgetExceeded { budget: 8_388_608 })
        ));
    }
}

// 이것을 실패시키는 것: 블록으로 읽히는 글에도 원래 출력을 유지하기.
#[test]
fn unreadable_block_note_text_is_still_plain() {
    use hwpforge_smithy_md::MdWarning;
    let raw = format!("{}\n---", "x".repeat(8_388_609));
    let input = document::doc(vec![
        text("R"),
        Run::control(Control::footnote(vec![para(vec![text(&raw)])]), CharShapeIndex::new(0)),
    ])
    .validate()
    .unwrap();
    let out = MdEncoder::encode_styled(&input, &Plain);
    assert!(out.markdown == format!("R[^1]\n\n[^1]: {} \\-\\-\\-", "x".repeat(8_388_609)));
    assert_eq!(out.warnings, [MdWarning::MarkupWrittenAsText { section: 0, paragraph: 0 }]);
}

// 이것을 실패시키는 것: 글 문단 후보의 되읽기 오류 조건을 지우기.
#[test]
fn note_formatting_across_blank_lines_falls_back_to_text() {
    use hwpforge_foundation::UnderlineType;
    use hwpforge_smithy_md::MdWarning;
    struct Formatted;
    impl StyleLookup for Formatted {
        fn char_underline(&self, id: CharShapeIndex) -> Option<UnderlineType> {
            (id.get() == 1).then_some(UnderlineType::Bottom)
        }
        fn char_bold(&self, id: CharShapeIndex) -> Option<bool> {
            Some(id.get() == 3)
        }
    }
    for (raw, id, split, expected) in [
        ("a\n\nb", 1, false, "a  b"),
        ("a\n\nb", 1, true, "a  b"),
        ("a\r\rb", 1, false, "a  b"),
        ("a\r\rb", 1, true, "a  b"),
        ("a\n \n[x](javascript:z)", 1, false, "a   \\[x\\]\\(javascript\\:z\\)"),
        ("a\n \n[x](javascript:z)", 3, false, "a   \\[x\\]\\(javascript\\:z\\)"),
        ("a\n \n[x](javascript:z)", 1, true, "a   \\[x\\]\\(javascript\\:z\\)"),
    ] {
        let mut runs = Vec::new();
        if split {
            runs.push(text(""));
        }
        runs.push(Run::text(raw, CharShapeIndex::new(id)));
        let input = document::doc(vec![
            text("R"),
            Run::control(Control::footnote(vec![para(runs)]), CharShapeIndex::new(0)),
        ])
        .validate()
        .unwrap();
        let out = MdEncoder::encode_styled(&input, &Formatted);
        assert_output(&out);
        assert_eq!(out.markdown, format!("R[^1]\n\n[^1]: {expected}"));
        assert_eq!(out.warnings, [MdWarning::MarkupWrittenAsText { section: 0, paragraph: 0 }]);
    }
}

// 이것을 실패시키는 것: Body && !continuation 만 검사하기 · 대체 글의 항목 표지 제거.
#[test]
fn note_list_formatting_across_blank_lines_falls_back_inside_its_item() {
    use hwpforge_core::ParagraphListRef;
    use hwpforge_smithy_hwpx::{HwpxRegistryBridge, HwpxStyleLookup};
    use hwpforge_smithy_md::MdWarning;
    let mut failures = Vec::new();
    for label in ["a", "e1"] {
        for (place, prefix) in [
            ("bullet", "- "),
            ("number", "1. "),
            ("check", "- [x] "),
            ("continuation", "- HEAD\n\n      "),
        ] {
            for tag in ["u", "sup", "sub"] {
                let input = format!("R[^{label}]\n\n[^{label}]: {prefix}<{tag}>A<br><br>B</{tag}>");
                let read = MdDecoder::decode_with_default(&input).unwrap();
                let bridge = HwpxRegistryBridge::from_registry(&read.style_registry).unwrap();
                let doc = bridge.rebind_draft_document(read.document).unwrap().validate().unwrap();
                let images = hwpforge_core::ImageStore::new();
                let out = MdEncoder::encode_styled(
                    &doc,
                    &HwpxStyleLookup::new(bridge.style_store(), &images),
                );
                let case = format!("{label}/{place}/{tag}");
                let again = match MdDecoder::decode_with_default(&out.markdown) {
                    Ok(again) => again,
                    Err(error) => {
                        failures.push(format!("{case}: {error}; {:?}", out.markdown));
                        continue;
                    }
                };
                let ps = find_note(&again.document.sections()[0].paragraphs).unwrap();
                let texts: Vec<_> = ps.iter().map(Paragraph::text_content).collect();
                let expected =
                    if place == "continuation" { vec!["HEAD", "A  B"] } else { vec!["A  B"] };
                assert_eq!(texts, expected, "{case}");
                let list = again.style_registry.para_shape(ps[0].para_shape_id).unwrap().list;
                assert!(
                    match place {
                        "number" => matches!(list, Some(ParagraphListRef::Number { level: 0, .. })),
                        "check" => matches!(
                            list,
                            Some(ParagraphListRef::CheckBullet { level: 0, checked: true, .. })
                        ),
                        _ => matches!(list, Some(ParagraphListRef::Bullet { level: 0, .. })),
                    },
                    "{case}: {list:?}"
                );
                if place == "continuation" {
                    let name = if label == "a" {
                        "__hwpforge_md_footnote_list_continuation_level_0"
                    } else {
                        "__hwpforge_md_endnote_list_continuation_level_0"
                    };
                    assert_eq!(
                        ps[1].para_shape_id,
                        again.style_registry.get_style(name).unwrap().para_shape_id,
                        "{case}"
                    );
                }
                assert_eq!(
                    out.warnings
                        .iter()
                        .filter(|w| matches!(
                            w,
                            MdWarning::MarkupWrittenAsText { section: 0, paragraph: 0 }
                        ))
                        .count(),
                    1,
                    "{case}"
                );
                assert_eq!(
                    out.warnings.len(),
                    if place == "continuation" { 2 } else { 1 },
                    "{case}: {:?}",
                    out.warnings
                );
                if place == "continuation" {
                    assert!(
                        matches!(&out.warnings[1], MdWarning::ParagraphMeasureLost { field, .. } if field == "margin_left"),
                        "{case}"
                    );
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// 이것을 실패시키는 것: 검사 후보의 열린 목록 문맥을 비우기,
// 대체 글에서 항목 표지·들여쓰기를 버리기.
#[test]
fn nested_note_list_fallback_keeps_ancestors_and_markers() {
    use hwpforge_core::ParagraphListRef;
    for label in ["1", "e1"] {
        for marker in ["- ", "1. ", "- [ ] "] {
            for continuation in [false, true] {
                let tail = if continuation {
                    format!("HEAD\n\n{}", " ".repeat(if marker == "1. " { 10 } else { 9 }))
                } else {
                    String::new()
                };
                let out = write_markdown(
                    &format!(
                    "R[^{label}]\n\n[^{label}]: 1. PARENT\n       {marker}{tail}<u>A<br><br>B</u>"
                ),
                    0,
                );
                let read = MdDecoder::decode_with_default(&out.markdown).unwrap();
                let ps = find_note(&read.document.sections()[0].paragraphs).unwrap();
                assert_eq!(ps.last().unwrap().text_content(), "A  B");
                if continuation {
                    let name = if label == "1" {
                        "__hwpforge_md_footnote_list_continuation_level_1"
                    } else {
                        "__hwpforge_md_endnote_list_continuation_level_1"
                    };
                    assert_eq!(
                        ps.last().unwrap().para_shape_id,
                        read.style_registry.get_style(name).unwrap().para_shape_id
                    );
                }
                let child = read.style_registry.para_shape(ps[1].para_shape_id).unwrap().list;
                assert!(
                    match marker {
                        "1. " => matches!(child, Some(ParagraphListRef::Number { level: 1, .. })),
                        "- [ ] " => matches!(
                            child,
                            Some(ParagraphListRef::CheckBullet { level: 1, checked: false, .. })
                        ),
                        _ => matches!(child, Some(ParagraphListRef::Bullet { level: 1, .. })),
                    },
                    "{child:?}: {}",
                    out.markdown
                );
                assert_eq!(
                    out.warnings
                        .iter()
                        .filter(|w| matches!(
                            w,
                            hwpforge_smithy_md::MdWarning::MarkupWrittenAsText { .. }
                        ))
                        .count(),
                    1
                );
            }
        }
    }
}

// 이것을 실패시키는 것: 의도한 블록 사이 글 또는 캡션을 되읽기 검사에서 빼기.
#[test]
fn note_block_fragments_and_captions_use_the_text_fallback() {
    use hwpforge_foundation::UnderlineType;
    struct Formatted;
    impl StyleLookup for Formatted {
        fn char_underline(&self, id: CharShapeIndex) -> Option<UnderlineType> {
            (id.get() == 1).then_some(UnderlineType::Bottom)
        }
        fn char_superscript(&self, id: CharShapeIndex) -> Option<bool> {
            Some(id.get() == 2)
        }
        fn char_subscript(&self, id: CharShapeIndex) -> Option<bool> {
            Some(id.get() == 3)
        }
    }
    for end in [false, true] {
        for id in 1..=3 {
            let formatted = || Run::text("A\n\nB", CharShapeIndex::new(id));
            let mut captioned = table();
            let RunContent::Table(t) = &mut captioned.content else { unreachable!() };
            t.caption = Some(hwpforge_core::caption::Caption::new(
                vec![para(vec![formatted()])],
                hwpforge_core::caption::CaptionSide::Bottom,
            ));
            let shape = Run::control(
                Control::text_box(vec![para(vec![formatted()])], u(1000), u(1000)),
                CharShapeIndex::new(0),
            );
            for (place, runs) in [
                ("after_table", vec![table(), formatted()]),
                ("before_table", vec![formatted(), table()]),
                ("shape", vec![shape]),
                ("caption", vec![captioned]),
            ] {
                let input = document::doc(vec![text("R"), note_run(end, vec![para(runs)])])
                    .validate()
                    .unwrap();
                let out = MdEncoder::encode_styled(&input, &Formatted);
                let read = MdDecoder::decode_with_default(&out.markdown)
                    .unwrap_or_else(|e| panic!("{end}/{id}/{place}: {e}: {}", out.markdown));
                let ps = find_note(&read.document.sections()[0].paragraphs).unwrap();
                assert!(
                    ps.iter().any(|p| p.text_content() == "A  B"),
                    "{end}/{id}/{place}: {}",
                    out.markdown
                );
                let mut tables = 0;
                for p in ps {
                    p.for_each_table(|_| tables += 1);
                }
                assert_eq!(tables, usize::from(place != "shape"));
                assert_eq!(
                    out.warnings
                        .iter()
                        .filter(|w| matches!(
                            w,
                            hwpforge_smithy_md::MdWarning::MarkupWrittenAsText { .. }
                        ))
                        .count(),
                    1,
                    "{end}/{id}/{place}"
                );
            }
        }
    }
}

// 이것을 실패시키는 것: 빈 중첩 주석의 인라인 복귀·예약 회수를 지우기,
// 내부 손실보다 뒤에 경고를 넣기, 빈 문단까지 되읽기 검사하기,
// 본문·GFM 칸·HTML 칸 중 한 진입의 등록 호출을 지우기.
#[test]
fn empty_rendered_nested_notes_keep_inline_loss_and_release_numbers() {
    use hwpforge_smithy_md::MdWarning;
    for host in 0..3 {
        for child in [
            text("\n"),
            text("\r"),
            text("\u{a0}"),
            Run::control(Control::bookmark("b"), CharShapeIndex::new(0)),
        ] {
            let bookmark = matches!(&child.content, RunContent::Control(c) if c.is_bookmark());
            let runs = vec![
                text("R"),
                note_run(
                    false,
                    vec![para(vec![text("P"), note_run(false, vec![para(vec![child])])])],
                ),
                note_run(false, vec![para(vec![text("NEXT")])]),
            ];
            let runs = if host == 0 {
                runs
            } else {
                let mut t = table();
                let RunContent::Table(inner) = &mut t.content else { unreachable!() };
                inner.rows[0].cells[0].paragraphs = vec![para(runs)];
                if host == 2 {
                    inner.rows[0].cells[0].col_span = 2;
                }
                vec![t]
            };
            let input = document::doc(runs).validate().unwrap();
            let out = MdEncoder::encode_styled(&input, &Plain);
            assert_output(&out);
            let expected = [
                "R[^1][^2]\n\n[^1]: P(주: )\n\n[^2]: NEXT",
                concat!(
                    "| R[^1][^2] |\n",
                    "| --- |\n",
                    "\n",
                    "[^1]: P(주: )\n",
                    "\n",
                    "[^2]: NEXT",
                ),
                concat!(
                    "<table>\n",
                    "<tbody>\n",
                    "<tr>\n",
                    "  <td colspan=\"2\">R[^1][^2]</td>\n",
                    "</tr>\n",
                    "</tbody>\n",
                    "</table>\n",
                    "\n",
                    "[^1]: P(주: )\n",
                    "\n",
                    "[^2]: NEXT",
                ),
            ];
            assert_eq!(out.markdown, expected[host]);
            let nested_path = [
                "paragraphs[0].runs[1].control.footnote.paragraphs[0].runs[1]",
                concat!(
                    "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0]",
                    ".runs[1].control.footnote.paragraphs[0].runs[1]",
                ),
                concat!(
                    "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0]",
                    ".runs[1].control.footnote.paragraphs[0].runs[1]",
                ),
            ][host];
            assert_eq!(out.warnings.len(), if bookmark { 2 } else { 1 });
            let MdWarning::RepresentationLost { kind, reason, paths, range } = &out.warnings[0]
            else {
                panic!("{:?}", out.warnings);
            };
            assert_eq!((*kind, *reason, range.as_ref()), ("footnote", "container_flattened", None));
            assert_eq!(paths.iter().map(|p| p.relative()).collect::<Vec<_>>(), [nested_path]);
            if bookmark {
                let MdWarning::RepresentationLost { kind, reason, paths, range } = &out.warnings[1]
                else {
                    panic!("{:?}", out.warnings);
                };
                assert_eq!((*kind, *reason, range.as_ref()), ("bookmark", "omitted", None));
                assert_eq!(
                    paths.iter().map(|p| p.relative()).collect::<Vec<_>>(),
                    [format!("{nested_path}.control.footnote.paragraphs[0].runs[0]")]
                );
            }
        }
    }
}

// 이것을 실패시키는 것: 제목 note 주입 가드 복원, 디코더 쌍 제거 중단.
#[test]
fn heading_notes_roundtrip_without_number_text_or_spaces() {
    use hwpforge_smithy_hwpx::{HwpxDecoder, HwpxEncoder, HwpxRegistryBridge, HwpxStyleLookup};
    for label in ["1", "e1"] {
        let input = format!("본문[^{label}]\n\n[^{label}]:\n    # 제목\n\n    글");
        let mut markdown = input;
        for _ in 0..3 {
            let decoded = MdDecoder::decode_with_default(&markdown).unwrap();
            let bridge = HwpxRegistryBridge::from_registry(&decoded.style_registry).unwrap();
            let doc = bridge.rebind_draft_document(decoded.document).unwrap().validate().unwrap();
            let bytes =
                HwpxEncoder::encode(&doc, bridge.style_store(), &hwpforge_core::ImageStore::new())
                    .unwrap();
            let root = note_xml::Element::parse(&note_package::section_xml(&bytes));
            let note = root.find(if label == "e1" { "hp:endNote" } else { "hp:footNote" });
            assert_eq!(note.find("hp:p").descendants("hp:autoNum").len(), 1);
            let read = HwpxDecoder::decode(&bytes).unwrap();
            let ps = find_note(&read.document.sections()[0].paragraphs).unwrap();
            assert_eq!(ps.len(), 2);
            assert_eq!(ps[0].heading_level, Some(1));
            assert_eq!(ps.iter().map(Paragraph::text_content).collect::<Vec<_>>(), ["제목", "글"]);
            assert_eq!(ps[0].runs.len(), 1);
            let out = MdEncoder::encode_styled(
                &read.document.validate().unwrap(),
                &HwpxStyleLookup::new(&read.style_store, &read.image_store),
            );
            assert!(!out.markdown.contains("1)"));
            let again = MdDecoder::decode_with_default(&out.markdown).unwrap();
            let ps = find_note(&again.document.sections()[0].paragraphs).unwrap();
            assert_eq!(ps[0].heading_level, Some(1));
            assert_eq!(ps.iter().map(Paragraph::text_content).collect::<Vec<_>>(), ["제목", "글"]);
            markdown = out.markdown;
        }
    }
}
#[path = "../../hwpforge-smithy-hwpx/tests/support/package.rs"]
mod note_package;
#[path = "../../hwpforge-smithy-hwpx/tests/support/xml.rs"]
mod note_xml;

// 이것을 실패시키는 것: 제목 대체에서 렌더러가 고른 표지를 빼거나 수준을 3으로 고정하기.
#[test]
fn note_heading_fallback_keeps_its_level() {
    use hwpforge_core::ParagraphListRef;
    use hwpforge_smithy_md::MdWarning;
    // The input fits the note budget. Moving the underlined leading space
    // outside its tags adds a decoded run, so only the styled candidate fails.
    // The length is tied to the note expansion budget (8,388,608): if that
    // budget changes, resize the text so the styled candidate still fails.
    let raw = "x".repeat(8_388_400);
    for (label, level) in [("1", 1), ("e1", 3), ("1", 6)] {
        let marker = "#".repeat(level as usize);
        let input = format!("R[^{label}]\n\n[^{label}]: {marker} {raw}<u> A</u>");
        let out = write_markdown(&input, 0);
        assert!(out.markdown.starts_with(&format!("R[^{label}]\n\n[^{label}]: {marker} ")));
        assert!(out.markdown.ends_with(" A"));
        let read = MdDecoder::decode_with_default(&out.markdown).unwrap();
        let ps = find_note(&read.document.sections()[0].paragraphs).unwrap();
        assert_eq!(ps.len(), 1);
        let text = ps[0].text_content();
        assert_eq!(text.len(), raw.len() + 2);
        assert!(text.ends_with(" A"));
        assert!(text.bytes().take(raw.len()).all(|b| b == b'x'));
        assert_eq!(
            read.style_registry.para_shape(ps[0].para_shape_id).unwrap().list,
            Some(ParagraphListRef::Outline { level: level - 1 })
        );
        assert_eq!(
            out.warnings
                .iter()
                .filter(|w| matches!(w, MdWarning::MarkupWrittenAsText { .. }))
                .count(),
            1
        );
    }
}

// 이것을 실패시키는 것: 메모가 든 캡션의 되읽기 검사·평문 대체를 빼기.
#[test]
fn note_caption_with_memo_falls_back_to_text() {
    use hwpforge_foundation::UnderlineType;
    struct Underlined;
    impl StyleLookup for Underlined {
        fn char_underline(&self, id: CharShapeIndex) -> Option<UnderlineType> {
            (id.get() == 1).then_some(UnderlineType::Bottom)
        }
    }
    for end in [false, true] {
        let mut captioned = table();
        let RunContent::Table(t) = &mut captioned.content else { unreachable!() };
        t.caption = Some(hwpforge_core::caption::Caption::new(
            vec![para(vec![
                Run::control(Control::memo(vec![para(vec![text("M")])]), CharShapeIndex::new(0)),
                Run::text("A\n\nB", CharShapeIndex::new(1)),
            ])],
            Default::default(),
        ));
        let input = document::doc(vec![text("R"), note_run(end, vec![para(vec![captioned])])])
            .validate()
            .unwrap();
        let out = MdEncoder::encode_styled(&input, &Underlined);
        let read = MdDecoder::decode_with_default(&out.markdown).unwrap();
        let ps = find_note(&read.document.sections()[0].paragraphs).unwrap();
        assert!(ps.iter().any(|p| p.text_content() == "MA  B"), "{}", out.markdown);
        let mut tables = 0;
        for p in ps {
            p.for_each_table(|_| tables += 1);
        }
        assert_eq!(tables, 1);
        assert_eq!(
            out.warnings
                .iter()
                .filter(|w| matches!(w, hwpforge_smithy_md::MdWarning::MarkupWrittenAsText { .. }))
                .count(),
            1
        );
    }
}
