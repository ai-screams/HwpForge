#![cfg(feature = "ops-md")]
#[allow(dead_code)]
#[path = "support/md_cases.rs"]
mod cases;
#[path = "../../hwpforge-smithy-hwpx/tests/support/package.rs"]
mod package;
#[path = "../../hwpforge-smithy-hwpx/tests/support/xml.rs"]
mod xml;
use hwpforge::blueprint::{
    builtins::{builtin_default, builtin_gov_proposal},
    template::Template,
};
use hwpforge::core::ImageStore;
use hwpforge::hwpx::{
    HancomStyleSet, HwpxDecoder, HwpxEncoder, HwpxRegistryBridge, HwpxStyleLookup,
};
use hwpforge::md::{MdDecoder, MdEncoder, MdWarning};
use xml::Element;

fn wire(md: &str, template: &Template, set: HancomStyleSet) -> Vec<u8> {
    let read = MdDecoder::decode(md, template).unwrap();
    let bridge = HwpxRegistryBridge::from_registry_with(&read.style_registry, set).unwrap();
    let doc = bridge.rebind_draft_document(read.document).unwrap().validate().unwrap();
    HwpxEncoder::encode(&doc, bridge.style_store(), &ImageStore::new()).unwrap()
}
fn views(bytes: &[u8]) -> [(String, Vec<MdWarning>); 2] {
    let read = HwpxDecoder::decode(bytes).unwrap();
    let lookup = HwpxStyleLookup::new(&read.style_store, &read.image_store);
    let doc = read.document.validate().unwrap();
    let styled = MdEncoder::encode_styled(&doc, &lookup);
    [
        (styled.markdown, styled.warnings),
        MdEncoder::encode_lossy_with_styles(&doc, &lookup).unwrap(),
    ]
}
// Exercise the template reference space before rebinding, then styled output
// both before serialization and after decoding actual HWPX bytes.
fn registry_views(
    read: hwpforge::md::MdDocument,
    template: &Template,
) -> Vec<(&'static str, String, Vec<MdWarning>)> {
    let (md, warnings) =
        MdEncoder::encode_with_report(&read.document.clone().validate().unwrap(), template)
            .unwrap();
    let bridge =
        HwpxRegistryBridge::from_registry_with(&read.style_registry, HancomStyleSet::Modern)
            .unwrap();
    let document = bridge.rebind_draft_document(read.document).unwrap().validate().unwrap();
    let mut images = ImageStore::new();
    images.insert("image.png", cases::PNG.to_vec());
    let lookup = HwpxStyleLookup::new(bridge.style_store(), &images);
    let styled = MdEncoder::encode_styled(&document, &lookup);
    let bytes = HwpxEncoder::encode(&document, bridge.style_store(), &images).unwrap();
    let mut results = vec![
        ("template/lossy", md, warnings),
        ("registry/styled", styled.markdown, styled.warnings),
    ];
    results.extend(
        views(&bytes)
            .into_iter()
            .zip(["file/styled", "file/lossy"])
            .map(|((md, warnings), path)| (path, md, warnings)),
    );
    results
}

fn measure(w: &[MdWarning], field: &str) -> bool {
    w.iter().any(|w| matches!(w, MdWarning::ParagraphMeasureLost { field: f, .. } if f == field))
}
fn quote_shapes(
    bytes: &[u8],
) -> (hwpforge::hwpx::style_store::HwpxParaShape, hwpforge::hwpx::style_store::HwpxCharShape) {
    let head = Element::parse(&package::part(bytes, "Contents/header.xml"));
    let sec = Element::parse(&package::section_xml(bytes));
    let p = sec
        .descendants("hp:p")
        .into_iter()
        .find(|p| {
            p.children
                .iter()
                .filter(|r| r.name == "hp:run")
                .any(|r| r.children.iter().any(|t| t.name == "hp:t" && t.text == "QUOTE"))
        })
        .unwrap();
    let para = head
        .descendants("hh:paraPr")
        .into_iter()
        .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
        .unwrap();
    let run = p
        .children
        .iter()
        .find(|r| {
            r.name == "hp:run" && r.children.iter().any(|t| t.name == "hp:t" && t.text == "QUOTE")
        })
        .unwrap();
    let char = head
        .descendants("hh:charPr")
        .into_iter()
        .find(|s| s.attr("id") == run.attr("charPrIDRef"))
        .unwrap();
    let style = head
        .descendants("hh:style")
        .into_iter()
        .find(|s| s.attr("id") == p.attr("styleIDRef"))
        .unwrap();
    assert_eq!(style.attr("name"), Some("blockquote"));
    assert_eq!(para.find("hp:case").find("hc:left").attr("value"), Some("2000"));
    assert_eq!(para.find("hp:default").find("hc:left").attr("value"), Some("4000"));
    assert_eq!(para.find("hp:case").find("hc:left").attr("unit"), Some("HWPUNIT"));
    assert_eq!(char.attr("height"), Some("1000"));
    assert_eq!(char.attr("textColor"), Some("#555555"));
    assert_eq!(char.descendants("hh:italic").len(), 1);
    let file = HwpxDecoder::decode(bytes).unwrap();
    let paragraph = &file.document.sections()[0].paragraphs[0];
    (
        file.style_store.para_shape(paragraph.para_shape_id).unwrap().clone(),
        file.style_store.char_shape(paragraph.runs[0].char_shape_id).unwrap().clone(),
    )
}

// 이것을 실패시키는 것: 어느 쓰기의 인용 분기 또는 Held 기록 제거, 기본 강조 다시 쓰기.
#[test]
fn body_quotes_survive_file_style_numbers() {
    for set in [HancomStyleSet::Classic, HancomStyleSet::Modern, HancomStyleSet::Latest] {
        let template = builtin_default().unwrap();
        let bytes = wire("> QUOTE\n\nBODY", &template, set);
        let shapes = quote_shapes(&bytes);
        for (md, warnings) in views(&bytes) {
            assert_eq!(md.trim(), "> QUOTE\n\nBODY");
            assert!(!measure(&warnings, "margin_left"), "{warnings:?}");
            assert_eq!(quote_shapes(&wire(&md, &template, set)), shapes);
        }
    }
}

// 이것을 실패시키는 것: 부분 이름·대소문자 무시·별칭 허용 또는 para_style_name 조회.
#[test]
fn quote_identity_uses_the_referenced_style_name() {
    let bytes = wire("> QUOTE\n\nBODY", &builtin_default().unwrap(), HancomStyleSet::Modern);
    for name in [
        "BlockQuote",
        "my_blockquote",
        "Quote",
        "Intense Quote",
        "인용",
        "citation",
        "body",
        "__hwpforge_md_footnote_blockquote",
        "__hwpforge_md_endnote_blockquote",
    ] {
        let renamed = package::splice_part(
            &bytes,
            "Contents/header.xml",
            "name=\"blockquote\"",
            &format!("name=\"{name}\""),
        );
        for (md, warnings) in views(&renamed) {
            assert!(!md.lines().any(|l| l.starts_with('>')), "{name}: {md}");
            assert!(measure(&warnings, "margin_left"));
        }
    }
    let read = HwpxDecoder::decode(&bytes).unwrap();
    let mut doc = read.document;
    let body_ref = doc.sections()[0].paragraphs[1].style_ref;
    // The quote shape remains shared; only the paragraph's actual style changes.
    doc.sections_mut()[0].paragraphs[0].style_ref = body_ref;
    let bytes = HwpxEncoder::encode(&doc.validate().unwrap(), &read.style_store, &read.image_store)
        .unwrap();
    for (md, warnings) in views(&bytes) {
        assert!(!md.starts_with('>'));
        assert!(measure(&warnings, "margin_left"));
    }
}

// 이것을 실패시키는 것: 템플릿 인용 이름 고정 또는 본문 공유 이름 배제 제거, 상속 생략.
#[test]
fn template_quotes_use_the_resolved_role_in_the_same_registry() {
    let mut template = builtin_default().unwrap();
    let quote = template.styles.shift_remove("blockquote").unwrap();
    template.styles.insert("citation".into(), quote);
    template.markdown_mapping.as_mut().unwrap().blockquote = Some("citation".into());
    let read = MdDecoder::decode("> QUOTE", &template).unwrap();
    let md = MdEncoder::encode(&read.document.validate().unwrap(), &template).unwrap();
    assert!(md.lines().any(|l| l == "> QUOTE"), "{md}");
    template.markdown_mapping.as_mut().unwrap().blockquote = Some("body".into());
    let read = MdDecoder::decode("BODY\n\n> QUOTE", &template).unwrap();
    let md = MdEncoder::encode(&read.document.validate().unwrap(), &template).unwrap();
    assert!(!md.lines().any(|l| l.starts_with('>')), "{md}");
    let gov = builtin_gov_proposal().unwrap();
    assert_eq!(
        hwpforge::blueprint::markdown::resolve_markdown_style_names(&gov)
            .unwrap()
            .blockquote
            .as_deref(),
        Some("body")
    );
    for (md, _) in views(&wire("> QUOTE", &gov, HancomStyleSet::Modern)) {
        assert_eq!(md.trim(), "> QUOTE");
    }
}

// 이것을 실패시키는 것: 인용의 추가 강조 제거 또는 charPr 번호 차이를 강조로 간주.
#[test]
fn quote_emphasis_is_relative_to_the_style() {
    let bytes = wire(
        "> **BOLD** [LINK](https://example.invalid/)\n\n> *EM* PLAIN",
        &builtin_default().unwrap(),
        HancomStyleSet::Modern,
    );
    let (md, _) = &views(&bytes)[0];
    assert!(md.contains("> **BOLD** [LINK](https://example.invalid/)"), "{md}");
    assert!(md.contains("> EM PLAIN"), "{md}");
    let mut template = builtin_default().unwrap();
    template.styles.get_mut("blockquote").unwrap().char_shape.as_mut().unwrap().italic =
        Some(false);
    let bytes = wire("> *EM*", &template, HancomStyleSet::Modern);
    assert_eq!(views(&bytes)[0].0.trim(), "> *EM*");
}

// 이것을 실패시키는 것: 문단 참조 대신 파일 스타일 번호·템플릿 모양 번호로 판별.
#[test]
fn file_style_order_and_shape_collisions_do_not_define_quotes() {
    let bytes = wire("> QUOTE\n\nBODY", &builtin_default().unwrap(), HancomStyleSet::Modern);
    let head = package::part(&bytes, "Contents/header.xml");
    let tree = Element::parse(&head);
    let styles = tree.descendants("hh:style");
    let quote = styles.iter().position(|s| s.attr("name") == Some("blockquote")).unwrap();
    let body = styles.iter().position(|s| s.attr("name") == Some("body")).unwrap();
    let swap = |id: usize| {
        if id == quote {
            body
        } else if id == body {
            quote
        } else {
            id
        }
    };
    let start = head.find("<hh:styles ").unwrap();
    let content = start + head[start..].find('>').unwrap() + 1;
    let end = content + head[content..].find("</hh:styles>").unwrap();
    let parts: Vec<_> = head[content..end].split_inclusive("/>").collect();
    let mut reordered = parts.clone();
    reordered.swap(quote, body);
    let mut header = head[..content].to_owned();
    for (id, style) in reordered.iter().enumerate() {
        let old = styles[swap(id)].attr("id").unwrap();
        header.push_str(&style.replacen(&format!("id=\"{old}\""), &format!("id=\"{id}\""), 1));
    }
    header.push_str(&head[end..]);
    // Next-style references and the document references move with the entries.
    {
        let attr = "nextStyleIDRef";
        header = header
            .replace(&format!("{attr}=\"{quote}\""), &format!("{attr}=\"TEMP\""))
            .replace(&format!("{attr}=\"{body}\""), &format!("{attr}=\"{quote}\""))
            .replace(&format!("{attr}=\"TEMP\""), &format!("{attr}=\"{body}\""));
    }
    let mut section = package::section_xml(&bytes);
    section = section
        .replace(&format!("styleIDRef=\"{quote}\""), "styleIDRef=\"TEMP\"")
        .replace(&format!("styleIDRef=\"{body}\""), &format!("styleIDRef=\"{quote}\""))
        .replace("styleIDRef=\"TEMP\"", &format!("styleIDRef=\"{body}\""));
    let renumbered = package::splice_part(&bytes, "Contents/header.xml", &head, &header);
    let renumbered = package::with_section(&renumbered, &section);
    for (md, _) in views(&renumbered) {
        assert_eq!(md.trim(), "> QUOTE\n\nBODY");
    }
    let mut read = HwpxDecoder::decode(&bytes).unwrap();
    let seed = MdDecoder::decode_with_default("> X").unwrap();
    let quote_shape = seed.style_registry.get_style("blockquote").unwrap().para_shape_id;
    read.document.sections_mut()[0].paragraphs.remove(0);
    read.document.sections_mut()[0].paragraphs[0].para_shape_id = quote_shape;
    let doc = read.document.validate().unwrap();
    let lookup = HwpxStyleLookup::new(&read.style_store, &read.image_store);
    assert!(!MdEncoder::encode_lossy_with_styles(&doc, &lookup).unwrap().0.starts_with('>'));
}

// 이것을 실패시키는 것: 여백 값 비교 생략 또는 첫 줄 들여쓰기까지 면제.
#[test]
fn quote_margins_are_exempt_only_at_the_default_value() {
    use hwpforge::core::ParagraphMeasure;
    use hwpforge::foundation::HwpUnit;
    let bytes = wire("> QUOTE", &builtin_default().unwrap(), HancomStyleSet::Modern);
    for (left, indent) in [(2100, 0), (2000, 100)] {
        let mut read = HwpxDecoder::decode(&bytes).unwrap();
        let id = read.document.sections()[0].paragraphs[0].para_shape_id;
        let shape = read.style_store.para_shape_mut(id).unwrap();
        shape.margin_left = ParagraphMeasure::HwpUnit(HwpUnit::new(left).unwrap());
        shape.indent = ParagraphMeasure::HwpUnit(HwpUnit::new(indent).unwrap());
        let bytes = HwpxEncoder::encode(
            &read.document.validate().unwrap(),
            &read.style_store,
            &read.image_store,
        )
        .unwrap();
        for (_, warnings) in views(&bytes) {
            assert_eq!(measure(&warnings, "margin_left"), left != 2000);
            assert_eq!(measure(&warnings, "indent"), indent != 0);
        }
    }
}

// 이것을 실패시키는 것: 인용보다 코드 글꼴을 우선하거나 실제 제목·목록보다 인용을 우선.
#[test]
fn actual_structure_precedes_quote_and_quote_precedes_font_guessing() {
    let bytes = wire(
        "> QUOTE\n\n# HEADING\n\n- ITEM\n\n```\nCODE\n```",
        &builtin_default().unwrap(),
        HancomStyleSet::Modern,
    );
    for index in [1, 2, 3] {
        let mut read = HwpxDecoder::decode(&bytes).unwrap();
        let quote = read.document.sections()[0].paragraphs[0].clone();
        let ps = &mut read.document.sections_mut()[0].paragraphs;
        if index == 3 {
            ps[0].runs[0].char_shape_id = ps[3].runs[0].char_shape_id;
            ps.truncate(1);
        } else {
            ps[index].style_ref = quote.style_ref;
            let selected = ps[index].clone();
            *ps = vec![selected];
        }
        let bytes = HwpxEncoder::encode(
            &read.document.validate().unwrap(),
            &read.style_store,
            &read.image_store,
        )
        .unwrap();
        let (md, _) = &views(&bytes)[0];
        assert!(
            md.starts_with(match index {
                1 => "# ",
                2 => "- ITEM",
                _ => "> QUOTE",
            }),
            "{md}"
        );
    }
}

// 이것을 실패시키는 것: 예약 이름 등록 제거, 주석 인용을 일반 인라인으로 배치,
// 주석 기본 charPr 연결 또는 주석 여백까지 면제.
#[test]
fn note_quotes_survive_bytes_in_first_and_later_blocks() {
    for (label, name, definition) in [
        ("a", "__hwpforge_md_footnote_blockquote", "[^1]"),
        ("e1", "__hwpforge_md_endnote_blockquote", "[^e1]"),
    ] {
        for first in [true, false] {
            let input = format!(
                "BODY[^{label}]\n\n[^{label}]: {}> QUOTE\n\n    TAIL\n\n    > **BOLD**",
                if first { "" } else { "NOTE\n\n    " }
            );
            let bytes = wire(&input, &builtin_default().unwrap(), HancomStyleSet::Modern);
            let head = Element::parse(&package::part(&bytes, "Contents/header.xml"));
            let sec = Element::parse(&package::section_xml(&bytes));
            let p =
                sec.descendants("hp:p")
                    .into_iter()
                    .find(|p| {
                        p.children.iter().filter(|r| r.name == "hp:run").any(|r| {
                            r.children.iter().any(|t| t.name == "hp:t" && t.text == "QUOTE")
                        })
                    })
                    .unwrap();
            let style = head
                .descendants("hh:style")
                .into_iter()
                .find(|s| s.attr("id") == p.attr("styleIDRef"))
                .unwrap();
            assert_eq!(style.attr("name"), Some(name));
            assert_eq!(style.attr("engName"), Some(name));
            assert_eq!(style.attr("type"), Some("PARA"));
            let para = head
                .descendants("hh:paraPr")
                .into_iter()
                .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
                .unwrap();
            for (branch, left, intent) in
                [("hp:case", "2000", "-655"), ("hp:default", "4000", "-1310")]
            {
                let margin = para.find(branch).child("hh:margin");
                assert_eq!(
                    margin.child_names(),
                    ["hc:intent", "hc:left", "hc:right", "hc:prev", "hc:next"]
                );
                assert_eq!(margin.child("hc:left").attr("value"), Some(left));
                assert_eq!(margin.child("hc:intent").attr("value"), Some(intent));
                assert_eq!(margin.child("hc:intent").attr("unit"), Some("HWPUNIT"));
            }
            let run = p
                .children
                .iter()
                .find(|r| {
                    r.name == "hp:run"
                        && r.children.iter().any(|t| t.name == "hp:t" && t.text == "QUOTE")
                })
                .unwrap();
            let char = head
                .descendants("hh:charPr")
                .into_iter()
                .find(|s| s.attr("id") == run.attr("charPrIDRef"))
                .unwrap();
            assert_eq!(char.attr("height"), Some("900"));
            assert_eq!(char.attr("textColor"), Some("#555555"));
            assert_eq!(char.descendants("hh:italic").len(), 1);
            assert_eq!(style.attr("charPrIDRef"), run.attr("charPrIDRef"));
            let (md, warnings) = &views(&bytes)[0];
            assert!(
                md.contains(&if first {
                    format!("{definition}: > QUOTE")
                } else {
                    "    > QUOTE".into()
                }),
                "{md}"
            );
            assert!(md.contains("    > **BOLD**"), "{md}");
            assert!(measure(warnings, "margin_left"));
            assert!(measure(warnings, "indent"));
            let again = wire(md, &builtin_default().unwrap(), HancomStyleSet::Modern);
            assert_eq!(views(&again)[0].0, *md);
            let lossy = &views(&bytes)[1];
            assert!(!lossy.0.contains(definition));
            assert!(lossy.0.contains(if label == "a" { "(footnote:" } else { "(endnote:" }));
            assert!(measure(&lossy.1, "margin_left"));
            assert!(measure(&lossy.1, "indent"));
        }
    }
}

// 이것을 실패시키는 것: 실제 소속 역할 대신 이름만으로 인용을 인정.
#[test]
fn note_quote_names_are_valid_only_in_their_own_flow() {
    for (label, expected, wrong) in [
        ("a", "__hwpforge_md_footnote_blockquote", "__hwpforge_md_endnote_blockquote"),
        ("e1", "__hwpforge_md_endnote_blockquote", "__hwpforge_md_footnote_blockquote"),
    ] {
        let input = format!("BODY[^{label}]\n\n[^{label}]: > QUOTE");
        let bytes = wire(&input, &builtin_default().unwrap(), HancomStyleSet::Modern);
        for name in [wrong, "blockquote", "citation", "footnote", "endnote"] {
            let bytes = package::splice_part(
                &bytes,
                "Contents/header.xml",
                &format!("name=\"{expected}\""),
                &format!("name=\"{name}\""),
            );
            let (md, warnings) = &views(&bytes)[0];
            assert!(
                !md.lines().any(|l| l.trim_start().starts_with('>')) && !md.contains(": >"),
                "{md}"
            );
            assert!(measure(warnings, "margin_left"));
        }
    }
}

// 이것을 실패시키는 것: GFM·HTML 칸 인용 경고 누락, 바깥 경로 사용 또는 주석 역할 누락.
// 인용인 한 개짜리 표 문단의 손실 기록을 지워도 실패한다.
#[test]
fn inline_table_quotes_report_the_cell_in_the_correct_flow() {
    use hwpforge::core::{Control, RunContent};
    for note in [false, true] {
        for merged in [false, true] {
            let input = if note { "BODY[^a]\n\n[^a]: > QUOTE" } else { "> QUOTE\n\nBODY" };
            let bytes = wire(input, &builtin_default().unwrap(), HancomStyleSet::Modern);
            let mut read = HwpxDecoder::decode(&bytes).unwrap();
            let expected = if note {
                let c = read.document.sections_mut()[0].paragraphs[0]
                    .runs
                    .iter_mut()
                    .find_map(|r| match &mut r.content {
                        RunContent::Control(c) if c.is_footnote() => Some(c),
                        _ => None,
                    })
                    .unwrap();
                let Control::Footnote { paragraphs, .. } = c.as_mut() else { unreachable!() };
                let mut table = cases::table(&paragraphs[0], "QUOTE");
                let RunContent::Table(t) = &mut table.content else { unreachable!() };
                if merged {
                    t.rows[0].cells[0].col_span = 2;
                }
                paragraphs[0].runs = vec![table];
                "paragraphs[0].runs[1].control.footnote.paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0]"
            } else {
                let quote = read.document.sections()[0].paragraphs[0].clone();
                let mut host = read.document.sections()[0].paragraphs[1].clone();
                let mut table = cases::table(&quote, "QUOTE");
                let RunContent::Table(t) = &mut table.content else { unreachable!() };
                if merged {
                    t.rows[0].cells[0].col_span = 2;
                }
                host.runs = vec![table];
                read.document.sections_mut()[0].paragraphs = vec![host];
                "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0]"
            };
            let bytes = HwpxEncoder::encode(
                &read.document.validate().unwrap(),
                &read.style_store,
                &read.image_store,
            )
            .unwrap();
            if note {
                let moved = package::splice_part(
                    &bytes,
                    "Contents/header.xml",
                    "name=\"__hwpforge_md_footnote_blockquote\"",
                    "name=\"blockquote\"",
                );
                for (_, warnings) in views(&moved) {
                    assert!(!warnings.iter().any(|w| matches!(
                        w,
                        MdWarning::RepresentationLost { kind: "blockquote", .. }
                    )));
                }
            }
            for (index, (md, warnings)) in views(&bytes).into_iter().enumerate() {
                let quote_losses: Vec<_> = warnings
                    .iter()
                    .filter(|w| {
                        matches!(w, MdWarning::RepresentationLost { kind: "blockquote", .. })
                    })
                    .collect();
                if index == 1 && note {
                    assert!(quote_losses.is_empty());
                    continue;
                }
                let mut paths = vec![hwpforge::core::node_path::CorePath::new(0, expected)];
                if note {
                    paths.push(hwpforge::core::node_path::CorePath::new(
                        0,
                        "paragraphs[0].runs[1].control.footnote.paragraphs[0]",
                    ));
                }
                assert_eq!(
                    quote_losses,
                    [&MdWarning::RepresentationLost {
                        kind: "blockquote",
                        reason: "container_flattened",
                        paths,
                        range: None,
                    }]
                );
                assert!(!md.contains("> QUOTE"), "{md}");
                assert!(measure(&warnings, "margin_left"));
            }
        }
    }
}

// 이것을 실패시키는 것: 유효한 이어짐보다 인용 이름을 우선(본문 또는 표 칸).
#[test]
fn continuation_membership_precedes_the_quote_name() {
    use hwpforge::core::RunContent;
    let template = builtin_default().unwrap();
    let mut failures = Vec::new();
    for merged in [false, true] {
        let mut read = MdDecoder::decode(
            "> QUOTE\n\n- ITEM\n\n  TAIL\n\n  ```\n  CODE\n  ```\n\nBODY",
            &template,
        )
        .unwrap();
        let ps = &mut read.document.sections_mut()[0].paragraphs;
        let quote_ref = ps[0].style_ref;
        for p in &mut ps[2..4] {
            p.style_ref = quote_ref;
        }
        let continuations = ps[2..4].to_vec();
        let host = ps.last_mut().unwrap();
        host.runs = vec![cases::table(&continuations[0], "")];
        let RunContent::Table(table) = &mut host.runs[0].content else { unreachable!() };
        table.rows[0].cells[0].paragraphs = continuations;
        table.rows[0].cells[0].col_span = if merged { 2 } else { 1 };
        ps.remove(0);
        for (path, md, warnings) in registry_views(read, &template) {
            if md.lines().any(|l| l.trim_start().starts_with('>'))
                || warnings
                    .iter()
                    .any(|w| matches!(w, MdWarning::RepresentationLost { kind: "blockquote", .. }))
            {
                failures.push(format!("{path}/merged={merged}: {md:?} {warnings:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// 이것을 실패시키는 것: 일반 본문의 인용 표지 보호를 제거하거나 인용을 Body로 보고.
#[test]
fn literal_quote_markers_and_intended_quote_markup_stay_distinct() {
    let bytes = wire(
        "\\> TEXT\n\n> **BOLD** [LINK](https://example.invalid/)",
        &builtin_default().unwrap(),
        HancomStyleSet::Modern,
    );
    let (md, warnings) = &views(&bytes)[0];
    assert!(md.starts_with("&gt; TEXT"), "{md}");
    assert!(md.contains("> **BOLD** [LINK](https://example.invalid/)"), "{md}");
    assert!(!warnings.iter().any(|w| matches!(w, MdWarning::MarkupWrittenAsText { .. })));
    let read = MdDecoder::decode_with_default(md).unwrap();
    assert_eq!(read.document.sections()[0].paragraphs[0].text_content(), "> TEXT");
    assert_eq!(
        read.document.sections()[0].paragraphs[0].style_ref,
        Some(read.style_registry.get_style("body").unwrap().style_ref())
    );
}

fn quote_case(label: Option<&str>, case: &str, first: bool) -> Vec<u8> {
    use hwpforge::core::{Control, Run, RunContent};
    let input = match label {
        Some(label) if !first => format!("R[^{label}]\n\n[^{label}]: BEFORE\n\n    > QUOTE"),
        Some(label) => format!("R[^{label}]\n\n[^{label}]: > QUOTE"),
        None => "> QUOTE\n\nBODY".into(),
    };
    let bytes = wire(&input, &builtin_default().unwrap(), HancomStyleSet::Modern);
    let mut read = HwpxDecoder::decode(&bytes).unwrap();
    read.image_store.insert("image.png", cases::PNG.to_vec());
    let body = read.document.sections()[0].paragraphs.last().unwrap().clone();
    let host = &mut read.document.sections_mut()[0].paragraphs[0];
    let p = if label.is_some() { note_paragraphs(host).last_mut().unwrap() } else { host };
    let cs = p.runs[0].char_shape_id;
    match case {
        "table" | "caption" | "only_table" => {
            let mut t = cases::table(&body, "CELL");
            if case == "caption" {
                let RunContent::Table(table) = &mut t.content else { unreachable!() };
                table.caption = Some(hwpforge::core::caption::Caption::new(
                    vec![cases::text(&body, "CAPTION")],
                    hwpforge::core::caption::CaptionSide::Bottom,
                ));
            }
            if case == "only_table" {
                p.runs.clear();
            }
            p.runs.push(t);
        }
        "picture"
        | "only_picture"
        | "caption_picture"
        | "only_caption_picture"
        | "empty_caption_picture" => {
            if case.starts_with("only_") {
                p.runs.clear();
            }
            let mut picture = cases::picture(&body);
            if case.contains("caption") {
                let RunContent::Image(image) = &mut picture.content else { unreachable!() };
                image.caption = Some(hwpforge::core::caption::Caption::new(
                    vec![cases::text(
                        &body,
                        if case == "empty_caption_picture" { "" } else { "CAPTION" },
                    )],
                    hwpforge::core::caption::CaptionSide::Bottom,
                ));
            }
            p.runs.push(picture);
        }
        "alert" => p.runs = vec![Run::text("[!NOTE]\n본문", cs)],
        "equation_blank" | "note_equation_blank" => {
            p.runs = vec![
                Run::control(
                    Control::Equation {
                        script: "a $ b".into(),
                        width: hwpforge::foundation::HwpUnit::from_mm(30.0).unwrap(),
                        height: hwpforge::foundation::HwpUnit::from_mm(10.0).unwrap(),
                        base_line: 70,
                        text_color: hwpforge::foundation::Color::BLACK,
                        font: "HancomEQN".into(),
                        inst_id: None,
                    },
                    cs,
                ),
                Run::text("\n\nB", cs),
            ];
            if case == "note_equation_blank" {
                let mut shape = read.style_store.char_shape(cs).unwrap().clone();
                shape.underline_type = hwpforge::foundation::UnderlineType::Bottom;
                let underlined = read.style_store.push_char_shape(shape);
                let mut paragraphs = vec![
                    cases::text(&body, "BEFORE"),
                    cases::text(&body, "A\n\nB"),
                    cases::text(&body, "AFTER"),
                ];
                paragraphs[1].runs = vec![Run::text("A\n\nB", underlined)];
                paragraphs[2].runs = vec![p.runs[0].clone()];
                for note in [
                    Control::Footnote { inst_id: None, paragraphs: paragraphs.clone() },
                    Control::Endnote { inst_id: None, paragraphs },
                ] {
                    p.runs.push(Run::control(note, cs));
                }
            }
        }
        "empty" => p.runs = vec![Run::text("", cs)],
        "whitespace" => p.runs = vec![Run::text(" \t ", cs)],
        "indented" => p.runs = vec![Run::text("A\n\n    B", cs)],
        "tabbed" => p.runs = vec![Run::text("A\n\n\tB", cs)],
        "comment" => p.runs = vec![Run::text("A\n<!-- memo -->B", cs)],
        "bare_line" | "bare_rect" => {
            let shape = if case == "bare_line" { "Line" } else { "Rect" };
            let (_, mut payload, _) =
                cases::control_payloads().into_iter().find(|(name, _, _)| *name == shape).unwrap();
            payload[shape].as_object_mut().unwrap().remove("caption");
            p.runs.push(Run::control(serde_json::from_value(payload).unwrap(), cs));
        }
        "blank" | "spaced_blank" => {
            // The empty line crosses run boundaries, including whitespace.
            p.runs = vec![
                Run::text("A\n", cs),
                Run::text(if case == "blank" { "\nB" } else { " \nB" }, cs),
            ];
        }
        "tag_blank" => {
            let mut shape = read.style_store.char_shape(cs).unwrap().clone();
            shape.underline_type = hwpforge::foundation::UnderlineType::Bottom;
            let cs = read.style_store.push_char_shape(shape);
            p.runs = vec![Run::text("A\n\nB", cs)];
        }
        shape => {
            let (_, mut payload, _) =
                cases::control_payloads().into_iter().find(|(name, _, _)| *name == shape).unwrap();
            // A real block in the shape caption, not merely a caption's presence.
            let mut content = body.clone();
            content.runs = vec![cases::table(&body, "CELL")];
            payload[shape]["caption"] =
                serde_json::to_value(hwpforge::core::caption::Caption::new(
                    vec![content],
                    hwpforge::core::caption::CaptionSide::Bottom,
                ))
                .unwrap();
            let control: Control = serde_json::from_value(payload).unwrap();
            p.runs.push(Run::control(control, cs));
        }
    }
    if label.is_none() {
        read.document.sections_mut()[0].paragraphs.truncate(1);
    }
    HwpxEncoder::encode(&read.document.validate().unwrap(), &read.style_store, &read.image_store)
        .unwrap()
}

fn note_paragraphs(p: &mut hwpforge::core::Paragraph) -> &mut Vec<hwpforge::core::Paragraph> {
    use hwpforge::core::{Control, RunContent};
    p.runs
        .iter_mut()
        .find_map(|r| match &mut r.content {
            RunContent::Control(c) => match c.as_mut() {
                Control::Footnote { paragraphs, .. } | Control::Endnote { paragraphs, .. } => {
                    Some(paragraphs)
                }
                _ => None,
            },
            _ => None,
        })
        .unwrap()
}

// 이것을 실패시키는 것: 두 쓰기의 인라인 제한·빈 줄 제한 또는 원래 경로의 인용 손실 기록 제거.
// 이것을 실패시키는 것: 실제 인용 구조 대신 문단 수만 검사하거나 캡션 그림을 허용하기.
#[test]
fn non_inline_or_split_quotes_warn_in_their_original_flow() {
    for label in [None, Some("a"), Some("e1")] {
        for case in [
            "table",
            "caption",
            "caption_picture",
            "empty_caption_picture",
            "only_table",
            "only_caption_picture",
            "TextBox",
            "Ellipse",
            "Polygon",
            "Line",
            "Rect",
            "Arc",
            "Curve",
            "ConnectLine",
            "blank",
            "spaced_blank",
            "indented",
            "tabbed",
        ] {
            let bytes = quote_case(label, case, true);
            for (view, (md, warnings)) in views(&bytes).into_iter().enumerate() {
                assert!(
                    !md.lines().any(|line| line.trim_start().starts_with('>'))
                        && !md.contains(": >"),
                    "{label:?}/{case}/{view}: {md}"
                );
                let mut again = MdDecoder::decode_with_default(&md)
                    .unwrap_or_else(|e| panic!("{label:?}/{case}/{view}: {e}: {md}"));
                let paragraphs = if label.is_some() && view == 0 {
                    note_paragraphs(&mut again.document.sections_mut()[0].paragraphs[0]).as_slice()
                } else {
                    &again.document.sections()[0].paragraphs
                };
                assert!(
                    paragraphs.iter().all(|p| p.style_ref
                        != again
                            .style_registry
                            .get_style(if label.is_some() {
                                if label == Some("a") {
                                    "__hwpforge_md_footnote_blockquote"
                                } else {
                                    "__hwpforge_md_endnote_blockquote"
                                }
                            } else {
                                "blockquote"
                            })
                            .map(|s| s.style_ref())),
                    "{label:?}/{case}/{view}: {md}"
                );
                let losses: Vec<_> = warnings
                    .iter()
                    .filter(|w| {
                        matches!(w, MdWarning::RepresentationLost { kind: "blockquote", .. })
                    })
                    .collect();
                if label.is_some() && view == 1 {
                    assert!(losses.is_empty(), "{warnings:?}");
                } else {
                    let path = match label {
                        Some("a") => "paragraphs[0].runs[1].control.footnote.paragraphs[0]",
                        Some(_) => "paragraphs[0].runs[1].control.endnote.paragraphs[0]",
                        None => "paragraphs[0]",
                    };
                    assert_eq!(
                        losses,
                        [&MdWarning::RepresentationLost {
                            kind: "blockquote",
                            reason: "container_flattened",
                            paths: vec![hwpforge::core::node_path::CorePath::new(0, path)],
                            range: None
                        }],
                        "{label:?}/{case}/{view}: {md}"
                    );
                    assert!(measure(&warnings, "margin_left"), "{warnings:?}");
                }
            }
        }
    }
}

// 이것을 실패시키는 것: 주석 대체 글의 인용 표지 제거 또는 인용을 되읽기 검사에서 제외하기.
#[test]
fn note_quote_read_fallback_keeps_the_marker() {
    for label in ["a", "e1"] {
        for first in [false, true] {
            let bytes = quote_case(Some(label), "tag_blank", first);
            let (md, warnings) = &views(&bytes)[0];
            assert!(md.contains(if first { ": > A  B" } else { "    > A  B" }), "{md}");
            assert_eq!(
                warnings
                    .iter()
                    .filter(|w| matches!(w, MdWarning::MarkupWrittenAsText { .. }))
                    .count(),
                1
            );
            assert!(
                !warnings
                    .iter()
                    .any(|w| matches!(w, MdWarning::RepresentationLost { kind: "blockquote", .. })),
                "{warnings:?}"
            );
            let mut again = MdDecoder::decode_with_default(md).unwrap();
            let paragraphs = note_paragraphs(&mut again.document.sections_mut()[0].paragraphs[0]);
            let p = paragraphs.last().unwrap();
            assert_eq!(p.text_content(), "A  B");
            let name = if label == "a" {
                "__hwpforge_md_footnote_blockquote"
            } else {
                "__hwpforge_md_endnote_blockquote"
            };
            assert_eq!(
                p.style_ref,
                Some(again.style_registry.get_style(name).unwrap().style_ref())
            );
            let again = wire(md, &builtin_default().unwrap(), HancomStyleSet::Modern);
            assert_eq!(views(&again)[0].0, *md);
        }
    }
}

// 이것을 실패시키는 것: styled의 빈 주석 생략 또는 lossy의 주석 운반체 손실 기록 제거.
#[test]
fn omitted_note_quotes_are_accounted_for_by_the_note() {
    for (label, kind, path) in
        [("a", "footnote", "paragraphs[0].runs[1]"), ("e1", "endnote", "paragraphs[0].runs[1]")]
    {
        let bytes = quote_case(Some(label), "empty", true);
        for (view, (md, warnings)) in views(&bytes).into_iter().enumerate() {
            assert_eq!(md, if view == 0 { "R".to_string() } else { format!("R({kind}: )") });
            let losses: Vec<_> = warnings
                .iter()
                .filter(|w| matches!(w, MdWarning::RepresentationLost { .. }))
                .collect();
            assert_eq!(
                losses,
                [&MdWarning::RepresentationLost {
                    kind,
                    reason: if view == 0 { "empty_note" } else { "container_flattened" },
                    paths: vec![hwpforge::core::node_path::CorePath::new(0, path)],
                    range: None,
                }]
            );
        }
    }
}

// 이것을 실패시키는 것: 출력 유무 검사 제거 또는 렌더 전에 칸 인용 손실 기록.
#[test]
fn empty_quotes_have_no_quote_loss_in_any_flow() {
    check_projected_quote_content(&["", " \t "]);
}

// 이것을 실패시키는 것: 렌더 조각 대신 text_content()로 인용 손실 기록을 거르기.
#[test]
fn nontext_cell_quotes_report_the_rendered_projection() {
    check_projected_quote_content(&["picture", "control"]);
}

// 칸에 쓰인 줄 끝은 `<br>` 로 보이므로 그 칸 문단의 인용 손실이 정확히 한 번 남는다.
// 이것을 실패시키는 것: styled GFM 칸의 출력 유무를 칸 변환 전 글의 공백 여부로 판단하기
// (본문 보호 표, 이어짐 안의 표 각각) · 칸 변환에서 줄 끝 처리 삭제(`<br>` 단언).
#[test]
fn line_ending_cell_quotes_report_the_written_break() {
    check_projected_quote_content(&["\n", "\r", "\r\n"]);
}

type Loss = (&'static str, &'static str, Vec<String>);

/// The paths of each quote loss among `losses`.
fn quote_losses(losses: &[Loss]) -> Vec<&[String]> {
    losses
        .iter()
        .filter(|(kind, reason, _)| (*kind, *reason) == ("blockquote", "container_flattened"))
        .map(|(.., paths)| paths.as_slice())
        .collect()
}

/// One guarded GFM cell written by the styled encoder, before serialization
/// and after decoding HWPX bytes: its row and the losses recorded, in the
/// order the warnings give them.
/// `cell` gets the quote paragraph, a plain one, and paragraphs written
/// bold, bold italic and italic.
fn styled_quote_cell(
    cell: impl Fn(
        &hwpforge::core::Paragraph,
        &hwpforge::core::Paragraph,
        &[hwpforge::core::Paragraph],
    ) -> Vec<hwpforge::core::Paragraph>,
) -> Vec<(&'static str, String, Vec<Loss>)> {
    use hwpforge::core::RunContent;
    let template = builtin_default().unwrap();
    let mut read =
        MdDecoder::decode("> QUOTE\n\n**B**\n\n***BI***\n\n*I*\n\nBODY", &template).unwrap();
    let ps = &mut read.document.sections_mut()[0].paragraphs;
    let mut host = ps[4].clone();
    host.runs = vec![cases::table(&ps[4], "")];
    let RunContent::Table(t) = &mut host.runs[0].content else { unreachable!() };
    t.rows[0].cells[0].paragraphs = cell(&ps[0], &ps[4], &ps[1..4]);
    *ps = vec![host];
    registry_views(read, &template)
        .into_iter()
        .filter(|(path, ..)| path.ends_with("styled"))
        .map(|(path, md, warnings)| {
            let row = md.lines().find(|l| l.starts_with("| ")).unwrap().to_string();
            let losses = warnings
                .iter()
                .filter_map(|w| match w {
                    MdWarning::RepresentationLost { kind, reason, paths, .. } => Some((
                        *kind,
                        *reason,
                        paths.iter().map(|p| p.relative().to_string()).collect(),
                    )),
                    _ => None,
                })
                .collect();
            (path, row, losses)
        })
        .collect()
}

// 인용 문단이 칸에 남긴 것은 칸에 실제로 쓰인 바이트에서 읽는다. 다른 문단의 교차 강조로
// 칸 전체가 태그로 쓰이면 글상자의 줄 끝이 `<br>` 로 남고, 평문 옆에서는 남지 않는다.
// 이것을 실패시키는 것: 인용 문단만 따로 그린 결과로 출력 유무 판단하기(교차 강조 칸의 손실 0개).
#[test]
fn cell_quote_loss_follows_the_written_cell() {
    use hwpforge::core::{Control, Run};
    let size = hwpforge::foundation::HwpUnit::new(5000).unwrap();
    let quote = |quote: &hwpforge::core::Paragraph, body: &hwpforge::core::Paragraph| {
        let shape = body.runs[0].char_shape_id;
        let mut p = quote.clone();
        p.runs = vec![
            Run::control(Control::text_box(vec![cases::text(body, "\n")], size, size), shape),
            Run::text(" ", shape),
        ];
        p
    };
    let crossing = styled_quote_cell(|q, body, formats| {
        let mut p = body.clone();
        p.runs = ["a", "b", "c"]
            .iter()
            .zip(formats)
            .map(|(text, format)| Run::text(*text, format.runs[0].char_shape_id))
            .collect();
        vec![p, quote(q, body)]
    });
    let plain = styled_quote_cell(|q, body, _| vec![cases::text(body, "abc"), quote(q, body)]);
    assert_eq!(crossing.len(), 2);
    assert_eq!(plain.len(), 2);
    for (path, row, losses) in crossing {
        assert_eq!(
            row, "| <strong>a</strong><em><strong>b</strong></em><em>c</em><br><br>  |",
            "{path}"
        );
        let at = "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[1]";
        assert_eq!(quote_losses(&losses), [[at]], "{path}");
    }
    for (path, row, losses) in plain {
        assert_eq!(row, "| abc<br>  |", "{path}");
        assert!(quote_losses(&losses).is_empty(), "{path}: {losses:?}");
    }
}

// 빈 문단은 칸에 조각을 남기지 않으므로 문단 번호와 칸 조각 번호가 어긋난다.
// 이것을 실패시키는 것: 문단 번호를 조각 번호로 바로 쓰기(빈 문단 뒤 인용의 손실이 빠지고,
// 빈 인용이 다음 문단의 출력을 제 것으로 읽는다).
#[test]
fn cell_quote_loss_skips_empty_paragraphs() {
    let after_empty =
        styled_quote_cell(|q, body, _| vec![cases::text(body, ""), cases::text(q, "QUOTE")]);
    let empty_quote =
        styled_quote_cell(|q, body, _| vec![cases::text(q, ""), cases::text(body, "x")]);
    assert_eq!(after_empty.len(), 2);
    assert_eq!(empty_quote.len(), 2);
    for (path, row, losses) in after_empty {
        assert_eq!(row, "| <br>QUOTE |", "{path}");
        let at = "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[1]";
        assert_eq!(quote_losses(&losses), [[at]], "{path}");
    }
    for (path, row, losses) in empty_quote {
        assert_eq!(row, "| <br>x |", "{path}");
        assert!(quote_losses(&losses).is_empty(), "{path}: {losses:?}");
    }
}

// 칸을 다 쓴 뒤에야 정해지는 인용 손실도 그 문단을 그린 자리의 순서를 갖는다: 그 문단이
// 잃은 것 뒤, 다음 문단이 잃은 것 앞. 출력이 없어 기록하지 않은 인용은 순서에 남지 않는다.
// 이것을 실패시키는 것: 칸을 쓴 뒤의 자리에 기록하기(첫째·둘째 칸) · 경로를 늘 묶음 끝에
// 넣기(둘째 칸) · 앞당겨진 묶음을 옮기지 않기(둘째 칸) · 새 묶음을 늘 끝에 만들기(첫째 칸) ·
// 문단을 그릴 때 묶음부터 만들고 출력이 없으면 경로만 지우기(셋째 칸).
#[test]
fn cell_quote_losses_keep_the_rendering_order() {
    use hwpforge::core::{Control, Paragraph, Run};
    let size = hwpforge::foundation::HwpUnit::new(5000).unwrap();
    let boxed = |body: &Paragraph, inner: Paragraph| {
        let mut p = body.clone();
        p.runs = vec![Run::control(
            Control::text_box(vec![inner], size, size),
            body.runs[0].char_shape_id,
        )];
        p
    };
    // A paragraph that loses a text box, then one whose table holds a quote.
    let nested = |q: &Paragraph, body: &Paragraph| {
        let mut inner = body.clone();
        inner.runs = vec![cases::table(q, "B")];
        let mut p = boxed(body, cases::text(body, "X"));
        p.runs.extend(boxed(body, inner).runs.iter().cloned());
        p
    };
    let cell = "paragraphs[0].runs[0].table.rows[0].cells[0]";
    let own = format!("{cell}.paragraphs[0]");
    let shape = format!("{cell}.paragraphs[1].runs[0]");
    let second = format!("{cell}.paragraphs[1].runs[1]");
    let inner = format!(
        "{second}.control.textbox.paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0]"
    );
    let quote = ("blockquote", "container_flattened");
    let text_box = ("text_box", "container_flattened");
    // A quote, then a paragraph that loses a text box.
    let after = styled_quote_cell(|q, body, _| {
        vec![cases::text(q, "Q"), boxed(body, cases::text(body, "X"))]
    });
    // A quote, then the paragraph holding a quote after a text box.
    let both = styled_quote_cell(|q, body, _| vec![cases::text(q, "A"), nested(q, body)]);
    // The same with the first quote empty: it writes nothing.
    let unwritten = styled_quote_cell(|q, body, _| vec![cases::text(q, ""), nested(q, body)]);
    let boxes = vec![shape.clone(), second];
    let expected = [
        (after, vec![(quote, vec![own.clone()]), (text_box, vec![shape])]),
        (both, vec![(quote, vec![own, inner.clone()]), (text_box, boxes.clone())]),
        (unwritten, vec![(text_box, boxes), (quote, vec![inner])]),
    ];
    for (views, expected) in expected {
        assert_eq!(views.len(), 2);
        for (path, row, losses) in views {
            let losses: Vec<_> =
                losses.into_iter().map(|(kind, reason, paths)| ((kind, reason), paths)).collect();
            assert_eq!(losses, expected, "{path}: {row}");
        }
    }
}

fn check_projected_quote_content(contents: &[&str]) {
    use hwpforge::core::{Control, Run, RunContent};
    let template = builtin_default().unwrap();
    let mut failures = Vec::new();
    for label in [None, Some("a"), Some("e1")] {
        for container in ["body", "gfm", "html", "gfm_continuation"] {
            for content in contents {
                let input = match label {
                    None => "> QUOTE\n\nBODY".to_string(),
                    Some(label) => format!("R[^{label}]\n\n[^{label}]: > QUOTE\n\n    BODY"),
                };
                let input = if container == "gfm_continuation" {
                    input
                        .replace("BODY", "- ITEM\n\n  TAIL")
                        .replace("    - ITEM\n\n  TAIL", "    - ITEM\n\n      TAIL")
                } else {
                    input
                };
                let mut read = MdDecoder::decode(&input, &template).unwrap();
                let ps = &mut read.document.sections_mut()[0].paragraphs;
                let ps = if label.is_some() { note_paragraphs(&mut ps[0]) } else { ps };
                let mut quote = ps[0].clone();
                quote.runs = match *content {
                    "picture" => vec![cases::picture(&quote)],
                    "control" => vec![Run::control(
                        Control::Hyperlink {
                            text: "LINK".into(),
                            url: "https://example.invalid/".into(),
                        },
                        quote.runs[0].char_shape_id,
                    )],
                    text => vec![Run::text(text, quote.runs[0].char_shape_id)],
                };
                if container == "body" {
                    *ps = vec![quote];
                } else {
                    let mut host = ps.last().unwrap().clone();
                    host.runs = vec![cases::table(&quote, "")];
                    let RunContent::Table(t) = &mut host.runs[0].content else { unreachable!() };
                    t.rows[0].cells[0].paragraphs = vec![quote];
                    t.rows[0].cells[0].col_span = if container == "html" { 2 } else { 1 };
                    *ps = if container == "gfm_continuation" {
                        vec![ps[1].clone(), host]
                    } else {
                        vec![host]
                    };
                }
                for (path, md, warnings) in registry_views(read, &template) {
                    let losses: Vec<_> = warnings
                        .iter()
                        .filter(|w| {
                            matches!(w, MdWarning::RepresentationLost { kind: "blockquote", .. })
                        })
                        .collect();
                    let rendered = matches!(*content, "picture" | "control");
                    let line_end = matches!(*content, "\n" | "\r" | "\r\n");
                    if line_end && container != "body" && !md.contains("<br>") {
                        failures.push(format!(
                            "{label:?}/{container}/{content:?}/{path}: no <br> in {md:?}"
                        ));
                    }
                    let expected = if (rendered || line_end)
                        && container != "body"
                        && !(label.is_some() && path.ends_with("lossy"))
                    {
                        let index = if container == "gfm_continuation" { 1 } else { 0 };
                        let prefix = match label {
                            None => format!("paragraphs[{index}]"),
                            Some("a") => format!(
                                "paragraphs[0].runs[1].control.footnote.paragraphs[{index}]"
                            ),
                            Some(_) => {
                                format!("paragraphs[0].runs[1].control.endnote.paragraphs[{index}]")
                            }
                        };
                        vec![MdWarning::RepresentationLost {
                            kind: "blockquote",
                            reason: "container_flattened",
                            paths: vec![hwpforge::core::node_path::CorePath::new(
                                0,
                                format!("{prefix}.runs[0].table.rows[0].cells[0].paragraphs[0]"),
                            )],
                            range: None,
                        }]
                    } else {
                        vec![]
                    };
                    if losses != expected.iter().collect::<Vec<_>>() {
                        failures.push(format!(
                            "{label:?}/{container}/{content:?}/{path}: {md:?} {losses:?}"
                        ));
                    }
                    if !rendered
                        && label.is_none()
                        && container == "body"
                        && path != "template/lossy"
                    {
                        assert!(md.is_empty(), "{path}: {md:?}");
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// 이것을 실패시키는 것: 캡션 없는 그림·Line·Rect를 블록 운반체로 제외하거나 단일 그림을 먼저 반환하기.
#[test]
fn inline_pictures_and_empty_shapes_keep_quotes() {
    for label in [None, Some("a"), Some("e1")] {
        for case in ["picture", "only_picture", "bare_line", "bare_rect"] {
            for (view, (md, warnings)) in
                views(&quote_case(label, case, true)).into_iter().enumerate()
            {
                if label.is_some() && view == 1 {
                    continue;
                }
                assert!(
                    md.starts_with('>') || md.contains(": > "),
                    "{label:?}/{case}/{view}: {md}"
                );
                assert!(
                    !warnings.iter().any(|w| matches!(
                        w,
                        MdWarning::RepresentationLost { kind: "blockquote", .. }
                    )),
                    "{warnings:?}"
                );
                let mut read = MdDecoder::decode_with_default(&md).unwrap();
                let ps = if label.is_some() {
                    note_paragraphs(&mut read.document.sections_mut()[0].paragraphs[0])
                } else {
                    &mut read.document.sections_mut()[0].paragraphs
                };
                assert_eq!(ps.len(), 1, "{md}");
                if case.contains("picture") {
                    assert!(
                        ps[0]
                            .runs
                            .iter()
                            .any(|r| matches!(r.content, hwpforge::core::RunContent::Image(_))),
                        "{md}"
                    );
                } else {
                    assert_eq!(ps[0].text_content(), "QUOTE");
                }
            }
        }
    }
}

// 이것을 실패시키는 것: 탈락한 인용의 접두사만 떼고 비인용 주석의 되읽기 검사를 건너뛰기.
#[test]
fn rejected_note_quotes_use_the_plain_note_path() {
    for label in ["a", "e1"] {
        for first in [true, false] {
            let bytes = quote_case(Some(label), "blank", first);
            let name = if label == "a" { "footnote" } else { "endnote" };
            let plain = package::splice_part(
                &bytes,
                "Contents/header.xml",
                &format!("name=\"__hwpforge_md_{name}_blockquote\""),
                &format!("name=\"{name}\""),
            );
            for ((md, _), (expected, _)) in views(&bytes).into_iter().zip(views(&plain)) {
                assert_eq!(md, expected, "{label}/{first}");
                MdDecoder::decode_with_default(&md).unwrap();
            }
        }
    }
}

// 이것을 실패시키는 것: 인용 문단을 전부 거부하거나 인용 글의 HTML 이스케이프 제거.
#[test]
fn literal_comments_remain_quote_text() {
    for (md, warnings) in views(&quote_case(None, "comment", true)) {
        assert!(md.starts_with("> A"), "{md}");
        let read = MdDecoder::decode_with_default(&md).unwrap();
        assert_eq!(read.document.sections()[0].paragraphs.len(), 1);
        assert_eq!(read.document.sections()[0].paragraphs[0].text_content(), "A <!-- memo -->B");
        assert!(
            !warnings
                .iter()
                .any(|w| matches!(w, MdWarning::RepresentationLost { kind: "blockquote", .. })),
            "{warnings:?}"
        );
    }
}

// 이것을 실패시키는 것: 캡션 없는 그림을 인용에서 제외하기.
#[test]
fn markdown_inline_picture_survives_file_roundtrip() {
    let template = builtin_default().unwrap();
    let read = MdDecoder::decode("> 설명 ![fig](a.png)", &template).unwrap();
    let bridge =
        HwpxRegistryBridge::from_registry_with(&read.style_registry, HancomStyleSet::Modern)
            .unwrap();
    let doc = bridge.rebind_draft_document(read.document).unwrap().validate().unwrap();
    let mut images = ImageStore::new();
    images.insert("a.png", cases::PNG.to_vec());
    let bytes = HwpxEncoder::encode(&doc, bridge.style_store(), &images).unwrap();
    for (md, warnings) in views(&bytes) {
        assert!(md.starts_with("> 설명 ") && md.contains("![a]("), "{md}");
        let read = MdDecoder::decode_with_default(&md).unwrap();
        assert_eq!(read.document.sections()[0].paragraphs.len(), 1);
        assert!(read.document.sections()[0].paragraphs[0]
            .runs
            .iter()
            .any(|r| matches!(r.content, hwpforge::core::RunContent::Image(_))));
        assert!(
            !warnings
                .iter()
                .any(|w| matches!(w, MdWarning::RepresentationLost { kind: "blockquote", .. })),
            "{warnings:?}"
        );
    }
}

// 이것을 실패시키는 것: 알림 종류가 있는 인용도 허용하기.
#[test]
fn alert_shaped_text_survives_file_roundtrip() {
    for (view, (md, warnings)) in views(&quote_case(None, "alert", true)).into_iter().enumerate() {
        let read = MdDecoder::decode_with_default(&md).unwrap();
        let ps = &read.document.sections()[0].paragraphs;
        assert_eq!(ps.len(), 1);
        assert_eq!(ps[0].text_content(), "[!NOTE] 본문", "{view}: {md}");
        assert_eq!(
            warnings
                .iter()
                .filter(|w| matches!(w, MdWarning::RepresentationLost { kind: "blockquote", .. }))
                .count(),
            usize::from(view == 1),
            "{view}: {warnings:?}"
        );
    }
}

// 이것을 실패시키는 것: 탈락한 첫 렌더의 경고를 재시도 전에 남겨 두기.
#[test]
fn rejected_quote_reports_equation_fallback_once() {
    for label in [None, Some("a"), Some("e1")] {
        let (md, warnings) = &views(&quote_case(label, "equation_blank", true))[0];
        assert_eq!(
            warnings
                .iter()
                .filter(|w| matches!(w, MdWarning::EquationAsText { section: 0, paragraph: 0 }))
                .count(),
            1,
            "{label:?}: {md}: {warnings:?}"
        );
        MdDecoder::decode_with_default(md).unwrap();
    }
}

// 이것을 실패시키는 것: 경고 중복 방지 기록·새 각주/미주 정의·참조를 재시도 전에 복원하지 않기.
#[test]
fn rejected_quote_replays_note_registrations() {
    for label in [None, Some("a"), Some("e1")] {
        let bytes = quote_case(label, "note_equation_blank", true);
        let name = match label {
            None => "blockquote",
            Some("a") => "__hwpforge_md_footnote_blockquote",
            _ => "__hwpforge_md_endnote_blockquote",
        };
        let plain = package::splice_part(
            &bytes,
            "Contents/header.xml",
            &format!("name=\"{name}\""),
            "name=\"ordinary\"",
        );
        let (md, warnings) = &views(&bytes)[0];
        let (expected, expected_warnings) = &views(&plain)[0];
        assert_eq!(md, expected, "{label:?}");
        assert_eq!(
            warnings.iter().filter(|w| matches!(w, MdWarning::EquationAsText { .. })).count(),
            3,
            "{warnings:?}"
        );
        assert_eq!(
            warnings.iter().filter(|w| matches!(w, MdWarning::MarkupWrittenAsText { .. })).count(),
            1,
            "{warnings:?}"
        );
        let ordinary = warnings
            .iter()
            .filter(|w| !matches!(w, MdWarning::RepresentationLost { kind: "blockquote", .. }))
            .collect::<Vec<_>>();
        assert_eq!(ordinary, expected_warnings.iter().collect::<Vec<_>>(), "{label:?}");
        MdDecoder::decode_with_default(md).unwrap();
    }
}

// 이것을 실패시키는 것: 탈락한 인용 시도에서 빈 문단이 기존 목록을 닫게 두기.
#[test]
fn empty_rejected_quote_keeps_the_open_list() {
    let bytes =
        wire("- ITEM\n\n  TAIL\n\n> QUOTE", &builtin_default().unwrap(), HancomStyleSet::Modern);
    let mut read = HwpxDecoder::decode(&bytes).unwrap();
    let ps = &mut read.document.sections_mut()[0].paragraphs;
    let mut quote = ps.pop().unwrap();
    quote.runs = vec![hwpforge::core::Run::text(" \t ", quote.runs[0].char_shape_id)];
    ps.insert(1, quote);
    let bytes = HwpxEncoder::encode(
        &read.document.validate().unwrap(),
        &read.style_store,
        &read.image_store,
    )
    .unwrap();
    let plain = package::splice_part(
        &bytes,
        "Contents/header.xml",
        "name=\"blockquote\"",
        "name=\"ordinary\"",
    );
    for ((md, _), (expected, _)) in views(&bytes).into_iter().zip(views(&plain)) {
        assert_eq!(expected, "- ITEM\n\n  TAIL");
        assert_eq!(md, expected);
    }
}
