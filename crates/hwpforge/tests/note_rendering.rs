#![cfg(feature = "ops-md")]
#[path = "support/md_cases.rs"]
mod cases;
#[path = "../../hwpforge-smithy-hwpx/tests/support/package.rs"]
mod package;
#[path = "../../hwpforge-smithy-hwpx/tests/support/xml.rs"]
mod xml;
use hwpforge::core::{
    classify_paragraph, Control, ImageStore, ParaKind, Paragraph, Run, RunContent, StyleLookup,
};
use hwpforge::hwpx::{
    HancomStyleSet, HwpxDecoder, HwpxEncoder, HwpxRegistryBridge, HwpxStyleLookup,
};
use hwpforge::md::{MdDecoder, MdEncoder, MdWarning};

const SAMPLES: &[(&str, &str)] = &[
    ("note-defaults", "BEFORE[^a]AFTER[^e1]\n\n[^a]: NOTE\n\n    SECOND\n\n[^e1]: END"),
    (
        "note-defaults-custom",
        concat!(
            "BEFORE[^a]AFTER[^e1]",
            "\n\n[^a]: CUSTOM NOTE",
            "\n\n    SECOND",
            "\n\n[^e1]: CUSTOM END",
        ),
    ),
    (
        "note-lists",
        concat!(
            "BODY[^a][^e1]\n\n[^a]: 1. ",
            "긴 번호 항목의 줄바꿈과 들여쓰기 위치를 ",
            "확인하는 합성 문장입니다. ",
            "같은 항목에 이어지는 긴 문장을 한 번 더 씁니다.\n",
            "       - BULLET\n         - [x] CHECK\n\n",
            "[^e1]: - END ITEM\n      - LEVEL ONE\n        - LEVEL TWO",
        ),
    ),
    (
        "note-continuations",
        concat!(
            "BODY[^a]\n\n[^a]: - ITEM\n\n      TAIL\n\n",
            "      ```\n       CODE\n      ```\n\n",
            "      | CELL |\n      | --- |\n\n",
            "      ![image](image.png)\n\n",
            "    -\n\n      | EMPTY ITEM CELL |\n      | --- |",
        ),
    ),
    (
        "note-tables",
        concat!(
            "BODY[^a][^b][^c]\n\n[^a]: | FIRST |\n    | --- |\n\n    TAIL\n\n",
            "[^b]: FIRST PARAGRAPH\n\n    ",
            "<table><tbody><tr><td colspan=\"2\">MERGED</td>",
            "</tr></tbody></table>\n\n    AFTER MERGED\n\n[^c]: MIXED",
        ),
    ),
    (
        "note-links",
        concat!(
            "BODY[^a][^e1]\n\n[^a]: **BOLD** [LINK](https://example.invalid/)",
            "\n\n[^e1]: *ITALIC* [END LINK](https://example.invalid/end)",
        ),
    ),
    (
        "note-pictures",
        concat!(
            "BODY[^a][^e1]\n\n[^a]: TEXT ![image](image.png)\n\n",
            "[^e1]: | CELL |\n    | --- |\n\n",
            "    ![image](image.png)",
        ),
    ),
    ("note-numbering", ""),
    ("note-reference-hosts", "BODY[^a]\n\n[^a]: CONTENT [LINK](https://example.invalid/)"),
    ("note-nested-references", "BODY[^a]\n\n[^a]: PARENT[^e1]\n\n[^e1]: CHILD[^b]\n\n[^b]: LAST"),
    (
        "note-heading-code-quote",
        concat!(
            "BODY[^a]\n\n[^a]: ## HEADING\n\n",
            "    ```\n    CODE\n    ```\n\n",
            "    > QUOTE",
        ),
    ),
    ("note-equation-display", "BODY[^a]\n\n[^a]: BEFORE [LINK](https://example.invalid/) AFTER"),
];

fn note_mut(ps: &mut [Paragraph], nth: usize) -> &mut Vec<Paragraph> {
    let c = ps
        .iter_mut()
        .flat_map(|p| &mut p.runs)
        .filter_map(|r| match &mut r.content {
            RunContent::Control(c) if c.is_footnote() || c.is_endnote() => Some(c.as_mut()),
            _ => None,
        })
        .nth(nth)
        .unwrap();
    match c {
        Control::Footnote { paragraphs, .. } | Control::Endnote { paragraphs, .. } => paragraphs,
        _ => unreachable!(),
    }
}

fn trace(ps: &[Paragraph], styles: &dyn StyleLookup) -> Vec<String> {
    fn flush(text: &mut String, out: &mut Vec<String>) {
        let value = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !value.is_empty() {
            out.push(format!("text:{value}"));
        }
        text.clear();
    }
    let mut result = Vec::new();
    let mut text = String::new();
    for p in ps {
        if let Some(name) = styles.para_style_name(p.para_shape_id).filter(|name| {
            name.starts_with("__hwpforge_md_") && name.contains("continuation_level_")
        }) {
            flush(&mut text, &mut result);
            result.push(format!("continuation:{name}"));
        }
        match classify_paragraph(p, styles) {
            ParaKind::Heading { level, .. } => {
                flush(&mut text, &mut result);
                result.push(format!("heading:{level}"));
            }
            ParaKind::ListItem { kind, level, checked, .. } => {
                flush(&mut text, &mut result);
                result.push(format!("list:{kind:?}:{level}:{checked:?}"));
            }
            ParaKind::Body => {}
        }
        for r in &p.runs {
            match &r.content {
                RunContent::Text(value) => text.push_str(value),
                RunContent::InlineText(value) => text.push_str(&value.plain_text()),
                RunContent::Table(t) => {
                    flush(&mut text, &mut result);
                    result.push("table".into());
                    for row in &t.rows {
                        for cell in &row.cells {
                            result.push(format!("cell:{}:{}", cell.row_span, cell.col_span));
                            result.extend(trace(&cell.paragraphs, styles));
                        }
                    }
                    result.push("/table".into());
                }
                RunContent::Image(i) => {
                    flush(&mut text, &mut result);
                    assert_eq!(styles.image_data(&i.path), Some(cases::PNG));
                    result.push("picture".into());
                }
                RunContent::Control(c) => match c.as_ref() {
                    Control::Footnote { paragraphs, .. } | Control::Endnote { paragraphs, .. } => {
                        flush(&mut text, &mut result);
                        result.push(c.kind_name().into());
                        result.extend(trace(paragraphs, styles));
                        result.push(format!("/{}", c.kind_name()));
                    }
                    Control::Hyperlink { text: label, url } => {
                        flush(&mut text, &mut result);
                        result.push(format!("link:{label}:{url}"));
                    }
                    Control::Equation { .. } => {}
                    _ => panic!("unexpected control: {c:?}"),
                },
                _ => panic!("unexpected run: {:?}", r.content),
            }
        }
        text.push(' ');
    }
    flush(&mut text, &mut result);
    result
}

fn check_xml(
    bytes: &[u8],
    expected_notes: usize,
    expected_tables: usize,
    expected_pictures: usize,
) {
    let root = xml::Element::parse(&package::section_xml(bytes));
    let notes: Vec<_> =
        root.descendants("hp:footNote").into_iter().chain(root.descendants("hp:endNote")).collect();
    assert_eq!(notes.len(), expected_notes);
    for note in &notes {
        assert!(!note.child("hp:subList").children.is_empty());
    }
    assert_eq!(notes.iter().map(|n| n.descendants("hp:tbl").len()).sum::<usize>(), expected_tables);
    assert_eq!(
        notes.iter().map(|n| n.descendants("hp:pic").len()).sum::<usize>(),
        expected_pictures
    );
    for table in notes.iter().flat_map(|n| n.descendants("hp:tbl")) {
        for cell in table.descendants("hp:tc") {
            assert_eq!(
                cell.find("hp:p").attr("styleIDRef"),
                root.descendants("hp:p")[0].attr("styleIDRef")
            );
        }
    }
    for picture in notes.iter().flat_map(|n| n.descendants("hp:pic")) {
        assert_eq!(picture.find("hp:pos").attr("treatAsChar"), Some("1"));
    }
}

// 이것을 실패시키는 것: 정의 들여쓰기·목록 역할·코드
// 울타리·그림·링크·제목·중첩 정의 중 보존할 출력을 빼기.
#[test]
fn generates_note_review_artifacts() {
    use std::collections::BTreeSet;
    let review = std::env::var_os("HWPFORGE_REVIEW_DIR").map(std::path::PathBuf::from);
    for &(name, input) in SAMPLES {
        let (mut doc, store, mut images) = if name == "note-numbering" {
            cases::styled_seed()
        } else {
            let decoded = if name == "note-defaults-custom" {
                let template = hwpforge::blueprint::template::Template::from_yaml(concat!(
                    "meta: {name: note_defaults}\nstyles:\n",
                    "  body: {char_shape: {font: Arial, size: 12pt}}\n",
                    "  note_text: {char_shape: {font: Arial, size: 9pt}, ",
                    "para_shape: {indent: {left: 7pt, first_line: -6.55pt}}}\n",
                    "markdown_mapping: {footnote: note_text, endnote: note_text}\n"
                ))
                .unwrap();
                MdDecoder::decode(input, &template).unwrap()
            } else {
                MdDecoder::decode_with_default(input).unwrap()
            };
            let bridge = HwpxRegistryBridge::from_registry_with(
                &decoded.style_registry,
                HancomStyleSet::Modern,
            )
            .unwrap();
            (
                bridge.rebind_draft_document(decoded.document).unwrap(),
                bridge.into_style_store(),
                ImageStore::new(),
            )
        };
        if input.contains("image.png") {
            images.insert("image.png", cases::PNG.to_vec());
        }
        if name == "note-tables" {
            let cell_template = doc.sections()[0].paragraphs[0].clone();
            let note = note_mut(&mut doc.sections_mut()[0].paragraphs, 2);
            let body = note[0].clone();
            note[0].runs = vec![
                Run::text("A\n\nB", body.runs[0].char_shape_id),
                cases::table(&cell_template, "MIXED CELL"),
                Run::text("TAIL", body.runs[0].char_shape_id),
            ];
        }
        if name == "note-equation-display" {
            let note = note_mut(&mut doc.sections_mut()[0].paragraphs, 0);
            let cs = note[0].runs[0].char_shape_id;
            note[0].runs.insert(1, Run::control(Control::equation("x"), cs));
        }
        if name == "note-numbering" {
            let template = doc.sections()[0].paragraphs[2].clone();
            let mut host = cases::text(&template, "BODY");
            for value in ["FIRST", "SECOND"] {
                host.runs.push(Run::control(
                    Control::footnote(vec![cases::text(&template, value)]),
                    template.runs[0].char_shape_id,
                ));
            }
            doc.sections_mut()[0].paragraphs = vec![host];
        }
        if matches!(name, "note-reference-hosts" | "note-links") {
            let source = doc.sections()[0].paragraphs[0].clone();
            for merged in [false, true] {
                let mut table = cases::table(&source, "HOST");
                let RunContent::Table(t) = &mut table.content else { unreachable!() };
                t.rows[0].cells[0].paragraphs = vec![source.clone()];
                if merged {
                    t.rows[0].cells[0].col_span = 2;
                }
                let mut p = cases::text(&source, "");
                p.runs = vec![table];
                doc.sections_mut()[0].paragraphs.push(p);
            }
        }
        let doc = doc.validate().unwrap();
        let lookup = HwpxStyleLookup::new(&store, &images);
        let original = HwpxEncoder::encode(&doc, &store, &images).unwrap();
        let file = HwpxDecoder::decode(&original).unwrap();
        let file_lookup = HwpxStyleLookup::new(&file.style_store, &file.image_store);
        let file_doc = file.document.validate().unwrap();
        let out = MdEncoder::encode_styled(&file_doc, &file_lookup);
        let mut references = BTreeSet::new();
        let mut definitions = BTreeSet::new();
        for fragment in out.markdown.split("[^").skip(1) {
            let (label, tail) = fragment.split_once(']').unwrap();
            if tail.starts_with(':') {
                definitions.insert(label);
            } else {
                references.insert(label);
            }
        }
        assert_eq!(references, definitions, "{name}");
        if name == "note-heading-code-quote" {
            assert!(out.markdown.contains("```\n    CODE\n    ```"));
            // 이것을 실패시키는 것: 인용을 일반 주석 인라인으로 쓰기.
            assert!(out.markdown.contains("\n    > QUOTE"));
        }
        if name == "note-continuations" {
            assert!(out.markdown.contains("\n      ```\n       CODE\n      ```"));
        }
        let read = MdDecoder::decode_with_default(&out.markdown).unwrap();
        let read_bridge =
            HwpxRegistryBridge::from_registry_with(&read.style_registry, HancomStyleSet::Modern)
                .unwrap();
        let rebound = read_bridge.rebind_draft_document(read.document).unwrap().validate().unwrap();
        let mut read_images = ImageStore::new();
        for (key, value) in &out.images {
            read_images.insert(key.clone(), value.clone());
        }
        let read_lookup = HwpxStyleLookup::new(read_bridge.style_store(), &read_images);
        if name != "note-equation-display" {
            assert_eq!(
                trace(&doc.sections()[0].paragraphs, &lookup),
                trace(&rebound.sections()[0].paragraphs, &read_lookup),
                "{name}"
            );
        } else {
            assert!(out.markdown.contains("$x$"));
            assert_eq!(
                xml::Element::parse(&package::section_xml(&original))
                    .descendants("hp:equation")
                    .len(),
                1
            );
        }
        let roundtrip =
            HwpxEncoder::encode(&rebound, read_bridge.style_store(), &read_images).unwrap();
        let roundtrip_read = HwpxDecoder::decode(&roundtrip).unwrap();
        assert_eq!(
            trace(&rebound.sections()[0].paragraphs, &read_lookup),
            trace(
                &roundtrip_read.document.sections()[0].paragraphs,
                &HwpxStyleLookup::new(&roundtrip_read.style_store, &roundtrip_read.image_store)
            ),
            "{name} HWPX"
        );
        if name == "note-heading-code-quote" {
            // 이것을 실패시키는 것: 예약 인용 파생 또는 쓰기의 인용 문맥 제거.
            let properties =
                |ps: &[Paragraph], store: &hwpforge::hwpx::style_store::HwpxStyleStore| {
                    let paragraphs = ps
                        .iter()
                        .flat_map(|p| &p.runs)
                        .find_map(|r| match &r.content {
                            RunContent::Control(c) => match c.as_ref() {
                                Control::Footnote { paragraphs, .. } => Some(paragraphs),
                                _ => None,
                            },
                            _ => None,
                        })
                        .unwrap();
                    let quote = paragraphs.iter().find(|p| p.text_content() == "QUOTE").unwrap();
                    (
                        store.para_shape(quote.para_shape_id).unwrap().clone(),
                        store.char_shape(quote.runs[0].char_shape_id).unwrap().clone(),
                    )
                };
            assert_eq!(
                properties(&file_doc.sections()[0].paragraphs, &file.style_store),
                properties(
                    &roundtrip_read.document.sections()[0].paragraphs,
                    &roundtrip_read.style_store
                )
            );
        }
        let nested = out
            .warnings
            .iter()
            .filter(|w| {
                matches!(w, MdWarning::PlacementIncompatible { construct: "nested_note", .. })
            })
            .count();
        assert_eq!(nested, if name == "note-nested-references" { 2 } else { 0 });
        let tree = xml::Element::parse(&package::section_xml(&original));
        let notes = tree.descendants("hp:footNote").len() + tree.descendants("hp:endNote").len();
        let tables = match name {
            "note-tables" => 3,
            "note-continuations" => 2,
            "note-pictures" => 1,
            _ => 0,
        };
        let pictures = match name {
            "note-continuations" => 1,
            "note-pictures" => 2,
            _ => 0,
        };
        check_xml(&original, notes, tables, pictures);
        check_xml(&roundtrip, notes, tables, pictures);
        if let Some(root) = &review {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("original.hwpx"), original).unwrap();
            std::fs::write(dir.join("styled.md"), &out.markdown).unwrap();
            std::fs::write(dir.join("roundtrip.hwpx"), roundtrip).unwrap();
            for (key, value) in &out.images {
                let file = dir.join(key);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, value).unwrap();
            }
            let summary = serde_json::json!({
                "name": name,
                "notes": notes,
                "tables": tables,
                "pictures": pictures,
                "nested_placement_incompatible": nested > 0,
                "write_warnings": out.warnings.iter()
                    .map(|w| format!("{w:?}")).collect::<Vec<_>>(),
                "read_warnings": read.warnings.iter()
                    .map(|w| format!("{w:?}")).collect::<Vec<_>>(),
                "limitations": match name {
                    "note-equation-display" => concat!(
                        "수식 표시만 확인하며 ", "Equation 복원은 제외"
                    ),
                    "note-heading-code-quote" => "인용 구조·모양은 자동 시험하며 한컴 표시·재저장·외형은 별도 확인",
                    "note-numbering" => "공유 번호 화면 일치는 제외",
                    _ => "",
                },
            });
            std::fs::write(
                dir.join("structure.json"),
                serde_json::to_vec_pretty(&summary).unwrap(),
            )
            .unwrap();
        }
    }
}
