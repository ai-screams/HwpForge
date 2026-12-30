//! Supported blocks keep their note ownership and role shapes.
use hwpforge_core::{Control, Paragraph, ParagraphListRef, RunContent};
use hwpforge_smithy_md::{MdDecoder, MdDocument, MdWarning};
fn note(md: &MdDocument) -> &[Paragraph] {
    md.document.sections()[0]
        .paragraphs
        .iter()
        .flat_map(|p| &p.runs)
        .find_map(|r| match &r.content {
            RunContent::Control(c) => match c.as_ref() {
                Control::Footnote { paragraphs, .. } | Control::Endnote { paragraphs, .. } => {
                    Some(paragraphs.as_slice())
                }
                _ => None,
            },
            _ => None,
        })
        .unwrap()
}
fn input(label: &str, block: &str, after: bool) -> String {
    format!(
        "R[^{label}]\n\n[^{label}]: {}\n{}",
        if after { "BEFORE\n" } else { "" },
        block.lines().map(|line| format!("    {line}\n")).collect::<String>()
    )
}
fn size(md: &MdDocument, p: &Paragraph) -> i32 {
    md.style_registry.char_shape(p.runs[0].char_shape_id).unwrap().size.as_i32()
}
// 이것을 실패시키는 것: 공용 블록 이벤트를 정의 안에서 다시 거부하기.
#[test]
fn note_definitions_accept_supported_blocks() {
    for label in ["a", "e1"] {
        for after in [false, true] {
            for (block, text) in [
                ("# H", "H"),
                ("- ITEM", "ITEM"),
                ("1. ONE", "ONE"),
                ("- [x] CHECK", "CHECK"),
                ("> QUOTE", "QUOTE"),
                ("```\nA\nB\n```", "A\nB"),
                ("    CODE", "CODE"),
                ("---", "---"),
            ] {
                let md = MdDecoder::decode_with_default(&input(label, block, after)).unwrap();
                let ps = note(&md);
                assert_eq!(ps.len(), if after { 2 } else { 1 }, "{block}");
                assert_eq!(ps[usize::from(after)].text_content(), text, "{block}");
                assert_eq!(md.document.sections()[0].paragraphs.len(), 1);
                md.document.validate().unwrap();
            }
        }
    }
}
// 이것을 실패시키는 것: 제목 시작의 주석 역할 파생 호출 한 줄 삭제하기.
#[test]
fn note_headings_use_actual_heading_shapes() {
    for label in ["a", "e1"] {
        let md = MdDecoder::decode_with_default(&input(label, "# H", false)).unwrap();
        let p = &note(&md)[0];
        assert_eq!(p.heading_level, Some(1));
        assert_eq!(p.style_ref.unwrap().get(), if label == "a" { 33 } else { 34 });
        assert_eq!(size(&md, p), 900);
        assert!(md.style_registry.char_shape(p.runs[0].char_shape_id).unwrap().bold);
        assert_eq!(
            md.style_registry.para_shape(p.para_shape_id).unwrap().list,
            Some(ParagraphListRef::Outline { level: 0 })
        );
    }
}
// 이것을 실패시키는 것: 실제 번호 그룹 반환 직전의 주석 역할 파생 호출 한 줄 삭제하기.
#[test]
fn note_numbered_items_keep_restarted_groups() {
    let md = MdDecoder::decode_with_default(&input("a", "1. ONE\n\nGAP\n\n1. TWO", false)).unwrap();
    let ps = note(&md);
    assert_eq!(ps.len(), 3);
    let mut ids = Vec::new();
    for p in [&ps[0], &ps[2]] {
        assert_eq!(size(&md, p), 900);
        assert_eq!(p.style_ref.unwrap().get(), 33);
        let shape = md.style_registry.para_shape(p.para_shape_id).unwrap();
        assert_eq!(shape.indent_first_line.as_i32(), 0);
        let Some(ParagraphListRef::Number { numbering_id, level: 0 }) = shape.list else {
            panic!("{shape:?}")
        };
        ids.push(numbering_id);
        assert_eq!(md.style_registry.numbering(numbering_id).unwrap().levels[0].start, 1);
    }
    assert_ne!(ids[0], ids[1]);
}
// 이것을 실패시키는 것: 항목·이어쓰기 스타일 선택 뒤 주석 역할 파생 호출 한 줄 삭제하기.
#[test]
fn note_items_keep_kind_and_continuation() {
    let md = MdDecoder::decode_with_default(&input("a", "- [x] YES\n- [ ] NO\n\n    MORE", false))
        .unwrap();
    let ps = note(&md);
    assert_eq!(ps.iter().map(Paragraph::text_content).collect::<Vec<_>>(), ["YES", "NO", "MORE"]);
    for p in ps {
        assert_eq!(size(&md, p), 900);
    }
    assert!(matches!(
        md.style_registry.para_shape(ps[0].para_shape_id).unwrap().list,
        Some(ParagraphListRef::CheckBullet { checked: true, level: 0, .. })
    ));
    assert!(matches!(
        md.style_registry.para_shape(ps[1].para_shape_id).unwrap().list,
        Some(ParagraphListRef::CheckBullet { checked: false, level: 0, .. })
    ));
    assert!(md.style_registry.para_shape(ps[2].para_shape_id).unwrap().list.is_none());
    let template=hwpforge_blueprint::template::Template::from_yaml("meta: {name: plain}\nstyles:\n  body: {char_shape: {font: Test, size: 10pt}}\n  list_item: {char_shape: {font: Test, size: 10pt}}\n").unwrap();
    let plain = MdDecoder::decode(&input("a", "- ITEM", false), &template).unwrap();
    assert_eq!(size(&plain, &note(&plain)[0]), 900);
    assert!(plain.style_registry.para_shape(note(&plain)[0].para_shape_id).unwrap().list.is_none());
}
// 이것을 실패시키는 것: 코드 시작의 주석 역할 파생 호출 한 줄 삭제하기.
#[test]
fn note_code_blocks_keep_note_identity() {
    for block in ["```\nA\nB\n```", "- ITEM\n\n    ```\n    A\n    B\n    ```"] {
        let md = MdDecoder::decode_with_default(&input("a", block, false)).unwrap();
        let p = note(&md).last().unwrap();
        assert_eq!(p.text_content(), "A\nB");
        let identity = if block.starts_with("- ") {
            md.style_registry
                .get_style("__hwpforge_md_footnote_code_continuation_level_0")
                .unwrap()
                .style_ref()
        } else {
            hwpforge_foundation::StyleRef::new(33)
        };
        assert_eq!(p.style_ref, Some(identity));
        assert_eq!(size(&md, p), 900);
        assert!(md.style_registry.para_shape(p.para_shape_id).unwrap().list.is_none());
    }
}
// 이것을 실패시키는 것: 지연 문단의 인용 문맥에서 주석 역할 파생 호출 또는 예약 이름 등록 삭제.
#[test]
fn note_quotes_and_lazy_content_use_note_styles() {
    for block in ["> QUOTE", "> [LINK](https://example.invalid/)", "> ![PIC](p.png)"] {
        let md = MdDecoder::decode_with_default(&input("a", block, false)).unwrap();
        let p = &note(&md)[0];
        assert_eq!(size(&md, p), 900);
        assert_eq!(
            p.style_ref,
            Some(
                md.style_registry
                    .get_style("__hwpforge_md_footnote_blockquote")
                    .unwrap()
                    .style_ref()
            )
        );
    }
}
// 이것을 실패시키는 것: 표 문단의 주석 파생 호출 한 줄 삭제하기 또는 표 칸 기본형을 주석으로 바꾸기.
#[test]
fn note_tables_keep_body_cells_and_note_containers() {
    for label in ["a", "e1"] {
        for after in [false, true] {
            for block in [
                "| CELL |\n| --- |",
                "<table><tbody><tr><td>CELL</td></tr></tbody></table>",
                "- ITEM\n\n    | CELL |\n    | --- |",
            ] {
                let md = MdDecoder::decode_with_default(&input(label, block, after)).unwrap();
                let p = note(&md).last().unwrap();
                let identity = if block.starts_with("- ") {
                    md.style_registry
                        .get_style(if label == "a" {
                            "__hwpforge_md_footnote_list_continuation_level_0"
                        } else {
                            "__hwpforge_md_endnote_list_continuation_level_0"
                        })
                        .unwrap()
                        .style_ref()
                } else {
                    hwpforge_foundation::StyleRef::new(if label == "a" { 33 } else { 34 })
                };
                assert_eq!(p.style_ref, Some(identity));
                assert_eq!(size(&md, p), 900);
                let RunContent::Table(table) = &p.runs[0].content else { panic!("table") };
                let cell = &table.rows[0].cells[0].paragraphs[0];
                assert_eq!(cell.text_content(), "CELL");
                assert_eq!(size(&md, cell), 1000);
                assert_eq!(cell.style_ref.unwrap().get(), 0);
            }
        }
    }
}
// 이것을 실패시키는 것: Markdown 또는 HTML 링크·그림 진입의 정의 금지를 복원하기.
#[test]
fn note_links_and_images_use_common_paths() {
    for label in ["a", "e1"] {
        for after in [false, true] {
            for block in [
                "[LINK](https://example.invalid/)",
                "<a href=\"https://example.invalid/\">LINK</a>",
            ] {
                let md = MdDecoder::decode_with_default(&input(label, block, after)).unwrap();
                let p = note(&md).last().unwrap();
                assert!(p.runs.iter().any(|r| matches!(&r.content,RunContent::Control(c) if matches!(c.as_ref(),Control::Hyperlink{text,url} if text=="LINK" && url=="https://example.invalid/"))));
                assert!(md.warnings.is_empty());
            }
            for block in ["![PIC](p.png)", "<img src=\"p.png\" alt=\"PIC\"/>"] {
                let md = MdDecoder::decode_with_default(&input(label, block, after)).unwrap();
                let p = note(&md).last().unwrap();
                assert!(p
                    .runs
                    .iter()
                    .any(|r| matches!(&r.content,RunContent::Image(image) if image.path=="p.png")));
                assert!(md.warnings.is_empty());
            }
        }
    }
}
// 이것을 실패시키는 것: 빈 대상 그림 생략의 활성 frame 기록 삭제하기 또는 생략 블록 자리 보존을 삭제하기.
#[test]
fn omitted_note_blocks_and_images_keep_their_place() {
    for block in ["![PIC]()", "<img src=\"\" alt=\"PIC\"/>"] {
        let md = MdDecoder::decode_with_default(&input("a", block, false)).unwrap();
        assert_eq!(note(&md).iter().map(Paragraph::text_content).collect::<Vec<_>>(), [""]);
        assert_eq!(md.warnings.len(), 1);
        assert!(matches!(md.warnings[0], MdWarning::ImageEmbedSkipped { .. }));
    }
    for comment in ["<!-- chart -->", "<!-- memo: M -->", "<!-- ordinary -->"] {
        let md =
            MdDecoder::decode_with_default(&input("a", &format!("A\n\n{comment}\n\nB"), false))
                .unwrap();
        assert_eq!(
            note(&md).iter().map(Paragraph::text_content).collect::<Vec<_>>(),
            ["A", "", "B"]
        );
        assert_eq!(md.warnings.len(), 1);
    }
    let inline = MdDecoder::decode_with_default("R[^a]\n\n[^a]: A<!-- chart -->B\n").unwrap();
    assert_eq!(note(&inline).iter().map(Paragraph::text_content).collect::<Vec<_>>(), ["AB"]);
}
// 이것을 실패시키는 것: 정의의 목록 분리 위치를 본문 전역 기록에 넣기.
#[test]
fn note_list_detachment_reports_nested_paths() {
    let md =
        MdDecoder::decode_with_default(&input("a", "- ITEM\n\n    # H\n\n    ---", false)).unwrap();
    let warnings = md
        .warnings
        .iter()
        .filter_map(|w| match w {
            MdWarning::ListSemanticsLost { section, path, reason, .. } => {
                Some((*section, path.as_str(), *reason))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        warnings,
        [
            (0, "paragraphs[0].runs[1].control.footnote.paragraphs[1]", "item_block_detached"),
            (0, "paragraphs[0].runs[1].control.footnote.paragraphs[2]", "item_block_detached"),
        ]
    );
}
// 이것을 실패시키는 것: 표 칸의 글 비용을 전개 예산에서 제외하기.
#[test]
fn large_note_table_copies_exceed_budget() {
    let started = std::time::Instant::now();
    let source = format!(
        "{}\n\n[^a]:\n    <table><tbody><tr><td>{}</td></tr></tbody></table>\n",
        "R[^a]".repeat(90),
        "x".repeat(100_000)
    );
    let err = MdDecoder::decode_with_default(&source).unwrap_err();
    assert_eq!(err.code() as u32, 6016);
    assert!(matches!(
        err,
        hwpforge_smithy_md::MdError::NoteExpansionBudgetExceeded { budget: 8_388_608 }
    ));
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
}
// 이것을 실패시키는 것: 가공한 HTML 칸 위치를 원문 범위로 사용하기 또는 엔티티 복원 뒤 참조 찾기.
#[test]
fn html_cell_nested_references_keep_original_ranges() {
    let input="\u{feff}---\r\ntitle: T\r\n---\r\n\r\nR[^a]\r\n\r\n[^a]:\r\n    <table>\r\n    <tbody><tr>\r\n      <td>&amp; X[^b]\r\n        Y[^b] &#91;^b]</td>\r\n    </tr></tbody></table>\r\n\r\n[^b]: B\r\n";
    let md = MdDecoder::decode_with_default(input).unwrap();
    assert_eq!(
        md.warnings,
        [
            MdWarning::PlacementIncompatible {
                construct: "nested_note",
                path: None,
                range: Some(88..92)
            },
            MdWarning::PlacementIncompatible {
                construct: "nested_note",
                path: None,
                range: Some(103..107)
            },
        ]
    );
    let p = &note(&md)[0];
    let RunContent::Table(t) = &p.runs[0].content else { panic!("table") };
    let cell = &t.rows[0].cells[0].paragraphs[0];
    assert_eq!(cell.text_content(), "& X Y [^b]");
    assert_eq!(
        cell.runs
            .iter()
            .filter(|r| matches!(&r.content,RunContent::Control(c) if c.is_footnote()))
            .count(),
        2
    );
}
// 이것을 실패시키는 것: HTML 칸의 엔티티로 쓴 대괄호를 참조로 등록하기.
#[test]
fn escaped_html_note_marks_remain_text() {
    let input = "R[^a]\n\n[^a]:\n    <table><tbody><tr><td>&#91;^b]</td></tr></tbody></table>\n";
    let md = MdDecoder::decode_with_default(input).unwrap();
    assert!(md.warnings.is_empty());
    let p = &note(&md)[0];
    let RunContent::Table(t) = &p.runs[0].content else { panic!("table") };
    assert_eq!(t.rows[0].cells[0].paragraphs[0].text_content(), "[^b]");
}
// 이것을 실패시키는 것: HTML 칸의 빈 참조 자리를 평문으로 처리하거나 다른 컨테이너 큐를 사용하기.
#[test]
fn html_cell_note_references_use_the_same_definitions() {
    let input="R[^a]\n\n| S[^a] |\n| --- |\n\n<table><tbody><tr><td>T[^a]</td></tr></tbody></table>\n\n[^a]:\n    <table><tbody><tr><td>CELL[^b]</td></tr></tbody></table>\n\n[^b]: INNER\n";
    let md = MdDecoder::decode_with_default(input).unwrap();
    fn visit(ps: &[Paragraph], texts: &mut Vec<String>) {
        for p in ps {
            for r in &p.runs {
                match &r.content {
                    RunContent::Table(t) => {
                        for row in &t.rows {
                            for c in &row.cells {
                                visit(&c.paragraphs, texts)
                            }
                        }
                    }
                    RunContent::Control(c) => {
                        if let Control::Footnote { paragraphs, .. } = c.as_ref() {
                            texts.push(paragraphs[0].text_content());
                            visit(paragraphs, texts)
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let mut texts = Vec::new();
    visit(&md.document.sections()[0].paragraphs, &mut texts);
    assert_eq!(texts, ["", "INNER", "", "INNER", "", "INNER"]);
    assert_eq!(md.warnings.len(), 1);
}

// 이것을 실패시키는 것: 주석 목록의 표 폭에서 본문 목록 여백을 빼기.
#[test]
fn note_list_table_width_uses_the_derived_paragraph_margin() {
    let template = hwpforge_blueprint::template::Template::from_yaml(concat!(
        "meta: {name: note_margin}\n",
        "page: {width: 100pt, margin_left: 0pt, margin_right: 0pt}\n",
        "styles:\n",
        "  body: {char_shape: {font: Arial, size: 12pt}}\n",
        "  note_text:\n",
        "    char_shape: {font: Arial, size: 9pt}\n",
        "    para_shape: {indent: {left: 7pt, first_line: -6.55pt}}\n",
        "markdown_mapping: {footnote: note_text, endnote: note_text}\n",
    ))
    .unwrap();
    for label in ["a", "e1"] {
        let md = MdDecoder::decode(
            &input(label, "- OUTER\n    - INNER\n\n        | CELL |\n        | --- |", false),
            &template,
        )
        .unwrap();
        let p = note(&md).last().unwrap();
        let shape = md.style_registry.para_shape(p.para_shape_id).unwrap();
        assert_eq!(shape.indent_left.as_i32(), 2700);
        let RunContent::Table(table) = &p.runs[0].content else { panic!("table") };
        // 쪽 폭 100pt - (주석 기본 7pt + 수준 1 연속 여백 20pt) = 73pt.
        assert_eq!(table.rows[0].cells[0].width.as_i32(), 7300);
    }
}

// 이것을 실패시키는 것: 표 칸 번호를 잘못 기록하거나 구역 안 뿌리 문단 번호를 다시 매기지 않기.
#[test]
fn detached_note_paths_follow_cells_nested_notes_and_sections() {
    let md = MdDecoder::decode_with_default(concat!(
        "BEFORE\n\n<!-- hwpforge:section -->\n\n",
        "<table><tbody><tr><td>R[^a]</td></tr></tbody></table>\n\n",
        "[^a]: A[^e1]\n\n[^e1]:\n    - ITEM\n\n        # H\n",
    ))
    .unwrap();
    let warnings: Vec<_> = md
        .warnings
        .iter()
        .filter_map(|w| match w {
            MdWarning::ListSemanticsLost { section, path, reason, .. } => {
                Some((*section, path.as_str(), *reason))
            }
            _ => None,
        })
        .collect();
    assert_eq!(warnings, [(1, "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[1].control.footnote.paragraphs[0].runs[1].control.endnote.paragraphs[1]", "item_block_detached")]);
}

// 이것을 실패시키는 것: 중첩 경고 제거·깊이 1에 경고 또는 정의 전개 때 경고 복제.
#[test]
fn flattened_quote_nesting_warns_at_its_original_source_once() {
    for (input, range) in [
        ("\u{feff}---\ntitle: T\n---\n> A\n>\n> > B", 28..31),
        ("R[^a][^a]\n\n[^a]: > A\n    >\n    > > B", 33..36),
    ] {
        let md = MdDecoder::decode_with_default(input).unwrap();
        assert_eq!(
            md.warnings,
            [MdWarning::RepresentationLost {
                kind: "blockquote",
                reason: "nesting_flattened",
                paths: vec![],
                range: Some(range),
            }]
        );
    }
    assert!(MdDecoder::decode_with_default("> ONE").unwrap().warnings.is_empty());
}

// 이것을 실패시키는 것: 목록 안 인용 경고 제거 또는 목록 소속을 인용으로 덮기.
#[test]
fn flattened_quotes_keep_list_membership_and_report_the_source() {
    let md = MdDecoder::decode_with_default("- ITEM\n\n  > QUOTE").unwrap();
    assert_eq!(
        md.warnings,
        [MdWarning::RepresentationLost {
            kind: "blockquote",
            reason: "container_flattened",
            paths: vec![],
            range: Some(10..17),
        }]
    );
    let ps = &md.document.sections()[0].paragraphs;
    assert_eq!(ps.iter().map(Paragraph::text_content).collect::<Vec<_>>(), ["ITEM", "QUOTE"]);
    let name = md
        .style_registry
        .style_entries()
        .iter()
        .find(|(_, e)| Some(e.style_ref()) == ps[1].style_ref)
        .unwrap()
        .0;
    assert_eq!(name, "__hwpforge_md_list_continuation_level_0");
}
