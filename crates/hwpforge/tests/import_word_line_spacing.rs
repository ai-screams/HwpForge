#![cfg(feature = "ops-docx")]
use hwpforge::ops::convert_docx;
#[path = "support/docx.rs"]
mod docx;
#[path = "../../hwpforge-smithy-hwpx/tests/support/xml.rs"]
mod xml;
use std::io::{Cursor, Read, Write};
fn input(text: &str, hint: &str, font: &str, effects: &str) -> Vec<u8> {
    let props=format!("<w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='{font}' {hint}/><w:sz w:val='22'/>{effects}");
    let body=format!("<w:p><w:pPr><w:pStyle w:val='named'/><w:spacing w:line='240'/><w:rPr>{props}</w:rPr></w:pPr><w:r><w:rPr>{props}</w:rPr><w:t xml:space='preserve'>{text}</w:t></w:r></w:p>");
    let bytes = docx::package_with_defaults(&body, "");
    let mut source = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..source.len() {
        let mut f = source.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut text = String::new();
        f.read_to_string(&mut text).unwrap();
        if name == "styles.xml" {
            text=text.replace("함초롬바탕","맑은 고딕").replace("</w:styles>","<w:style w:type='paragraph' w:styleId='named'><w:name w:val='Named'/><w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/></w:rPr></w:style></w:styles>");
        }
        out.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        out.write_all(text.as_bytes()).unwrap();
    }
    out.finish().unwrap().into_inner()
}
fn tree(bytes: &[u8], name: &str) -> xml::Element {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    z.by_name(name).unwrap().read_to_string(&mut text).unwrap();
    xml::Element::parse(&text)
}
fn fonts(h: &xml::Element, id: &str) -> Vec<String> {
    let c = h
        .descendants("hh:charPr")
        .into_iter()
        .find(|c| c.attr("id") == Some(id))
        .unwrap()
        .child("hh:fontRef");
    ["hangul", "latin", "hanja", "japanese", "other", "symbol", "user"]
        .iter()
        .map(|slot| {
            let group = slot.to_uppercase();
            let face = h
                .descendants("hh:fontface")
                .into_iter()
                .find(|f| f.attr("lang") == Some(group.as_str()))
                .unwrap();
            face.children
                .iter()
                .find(|f| f.attr("id") == c.attr(slot))
                .unwrap()
                .attr("face")
                .unwrap()
                .to_owned()
        })
        .collect()
}
fn styles(h: &xml::Element) -> Vec<(Vec<(String, String)>, Vec<String>)> {
    h.descendants("hh:style")
        .iter()
        .map(|s| {
            (
                s.attributes.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                fonts(h, s.attr("charPrIDRef").unwrap()),
            )
        })
        .collect()
}
// 이것을 실패시키는 것: 기호 칸 교정이나 안전한 따옴표 분리를 생략하거나 기본 모양·named style을 바꾸기.
#[test]
fn import_word_line_spacing_keeps_fonts_runs_and_named_styles() {
    for font in ["맑은 고딕", "바탕"] {
        let plain = convert_docx(&input("ASCII", "", font, "")).unwrap();
        let baseline = tree(&plain.bytes, "Contents/header.xml");
        for (text, expected) in [
            ("2009–2013", "87"),
            ("don’t", "100"),
            ("‘single’", "100"),
            ("“double”", "100"),
            ("·", "100"),
            ("날짜", "100"),
            ("ABC", "87"),
            ("'single' &quot;double&quot;", "87"),
        ] {
            for hint in
                ["", "w:hint='default'", "w:hint='eastAsia'", "w:hint='cs'", "w:hint='unknown'"]
            {
                for unresolved in [false, true] {
                    if unresolved && text != "2009–2013" {
                        continue;
                    }
                    // cs 강제와 서로 다른 sz/szCs는 요청 가족을 미확인으로 남긴다.
                    // 이것을 실패시키는 것: 미확인 효과를 확정하거나 기존 Latin 선택 집합에 en dash를 넣어 100을 87로 보정.
                    let effects = if unresolved { "<w:cs/><w:szCs w:val='24'/>" } else { "" };
                    let out = convert_docx(&input(text, hint, font, effects)).unwrap();
                    let h = tree(&out.bytes, "Contents/header.xml");
                    let s = tree(&out.bytes, "Contents/section0.xml");
                    let p = s.child("hp:p");
                    let shape = h
                        .descendants("hh:paraPr")
                        .into_iter()
                        .find(|d| d.attr("id") == p.attr("paraPrIDRef"))
                        .unwrap();
                    // 이것을 실패시키는 것: 적용된 Cambria en dash의 자격을 버려 87을 100으로 복원.
                    let expected =
                        if text == "2009–2013" && (unresolved || hint == "w:hint='eastAsia'") {
                            "100"
                        } else {
                            expected
                        };
                    for line in shape.descendants("hh:lineSpacing") {
                        assert_eq!(line.attr("type"), Some("PERCENT"));
                        assert_eq!(
                            line.attr("value"),
                            Some(expected),
                            "{text}/{hint}/{unresolved}/{font}"
                        );
                    }
                    assert_eq!(styles(&h), styles(&baseline));
                    assert_eq!(fonts(&h, "0"), vec![font; 7]);
                    assert_eq!(fonts(&h, "3"), vec![font; 7]);
                    let text_runs: Vec<_> = p
                        .children
                        .iter()
                        .filter(|r| {
                            r.name == "hp:run"
                                && r.children.iter().any(|c| c.name == "hp:t" && !c.text.is_empty())
                        })
                        .collect();
                    let east_hint = hint == "w:hint='eastAsia'";
                    let expected_fragments: Vec<String> = match (east_hint, text) {
                        (true, "don’t") => vec!["don".into(), "’".into(), "t".into()],
                        (true, "‘single’") => vec!["‘".into(), "single".into(), "’".into()],
                        (true, "“double”") => vec!["“".into(), "double".into(), "”".into()],
                        _ => vec![text.replace("&quot;", "\"")],
                    };
                    assert_eq!(text_runs.len(), expected_fragments.len(), "{text}/{hint}");
                    for (run, fragment) in text_runs.iter().zip(&expected_fragments) {
                        assert_eq!(&run.child("hp:t").text, fragment);
                        let latin = if east_hint
                            && matches!(fragment.as_str(), "‘" | "’" | "“" | "”" | "·")
                        {
                            font
                        } else {
                            "Cambria"
                        };
                        let symbol = if text == "2009–2013" && !east_hint && !unresolved {
                            "Cambria"
                        } else {
                            font
                        };
                        let mut expected_fonts = vec![font; 7];
                        expected_fonts[1] = latin;
                        expected_fonts[5] = symbol;
                        assert_eq!(
                            fonts(&h, run.attr("charPrIDRef").unwrap()),
                            expected_fonts,
                            "{text}/{hint}"
                        );
                    }
                    let corrected = (text == "2009–2013" && !east_hint && !unresolved)
                        || (east_hint && matches!(text, "don’t" | "‘single’" | "“double”" | "·"));
                    let original_shapes = baseline.descendants("hh:charPr");
                    let output_shapes = h.descendants("hh:charPr");
                    assert_eq!(output_shapes.len(), original_shapes.len() + usize::from(corrected));
                    assert_eq!(&output_shapes[..original_shapes.len()], original_shapes.as_slice());
                }
            }
        }
    }
}

// 이것을 실패시키는 것: 문단/명명 스타일을 자연 최소값으로 올리거나 물리 간격의 두 분기 단위를 바꿈.
#[test]
fn minimum_spacing_preserves_source_in_referenced_xml_shapes() {
    for (line, case_value, default_value) in
        [(0, "0", "0"), (160, "800", "1600"), (360, "1800", "3600")]
    {
        let body = format!("<w:p><w:pPr><w:pStyle w:val='minimum'/></w:pPr></w:p><w:p><w:pPr><w:pStyle w:val='minimum'/></w:pPr><w:r><w:t>A</w:t></w:r></w:p><w:p><w:pPr><w:spacing w:line='{line}' w:lineRule='atLeast'/></w:pPr><w:r><w:t>A</w:t></w:r></w:p>");
        let source = docx::package_with_defaults(&body, "");
        let mut source = zip::ZipArchive::new(Cursor::new(source)).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..source.len() {
            let mut f = source.by_index(i).unwrap();
            let name = f.name().unwrap().to_string();
            let mut content = String::new();
            f.read_to_string(&mut content).unwrap();
            if name == "styles.xml" {
                content = content.replace("</w:styles>", &format!("<w:style w:type='paragraph' w:styleId='minimum'><w:name w:val='Minimum'/><w:pPr><w:spacing w:line='{line}' w:lineRule='atLeast'/></w:pPr></w:style></w:styles>"));
            }
            out.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            out.write_all(content.as_bytes()).unwrap();
        }
        let result = convert_docx(&out.finish().unwrap().into_inner()).unwrap();
        let header = tree(&result.bytes, "Contents/header.xml");
        let section = tree(&result.bytes, "Contents/section0.xml");
        let refs: Vec<_> = section
            .children
            .iter()
            .filter(|p| p.name == "hp:p")
            .map(|p| p.attr("paraPrIDRef").unwrap())
            .chain(
                header
                    .descendants("hh:style")
                    .into_iter()
                    .filter(|s| {
                        s.attr("id")
                            == section
                                .children
                                .iter()
                                .find(|p| p.name == "hp:p")
                                .unwrap()
                                .attr("styleIDRef")
                    })
                    .map(|s| s.attr("paraPrIDRef").unwrap()),
            )
            .collect();
        assert_eq!(refs.len(), 4);
        for reference in refs {
            let shape = header
                .descendants("hh:paraPr")
                .into_iter()
                .find(|p| p.attr("id") == Some(reference))
                .unwrap();
            let switch = shape.child("hp:switch");
            assert_eq!(switch.children.len(), 2);
            for (branch, expected) in [("hp:case", case_value), ("hp:default", default_value)] {
                let spacing = switch.child(branch).child("hh:lineSpacing");
                assert_eq!(spacing.attr("type"), Some("AT_LEAST"));
                assert_eq!(spacing.attr("value"), Some(expected));
            }
        }
    }
}

// 이것을 실패시키는 것: 쪽/단 경계 전달 누락, 원본 간격 선투영, 조각의 백분율 투영 또는 최소값 손실 경고 삭제, 다른 CONTENT_LOST까지 세도록 손실 이름 필터 제거.
#[test]
fn split_fragments_approximate_minimum_while_mixed_sizes_keep_source() {
    for (separator, mixed, paragraphs, kind, case_value, default_value, losses) in [
        ("", 1, 1, "AT_LEAST", "800", "1600", 0),
        ("<w:br w:type='page'/>", 0, 3, "PERCENT", "87", "87", 3),
        ("<w:br w:type='column'/>", 0, 3, "PERCENT", "87", "87", 3),
    ] {
        let runs: String = [(22, "A"), (32, "B"), (40, "C")].into_iter().enumerate().map(|(i, (size, text))| format!("<w:r><w:rPr><w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='Cambria'/><w:sz w:val='{size}'/></w:rPr>{}<w:t>{text}</w:t></w:r>", if i == 0 { "" } else { separator })).collect();
        let bytes = docx::package(&format!(
            "<w:p><w:pPr><w:spacing w:line='160' w:lineRule='atLeast'/></w:pPr>{runs}</w:p><w:p><w:r><w:rPr><w:rFonts w:ascii='Cambria' w:hAnsi='Calibri'/><w:sz w:val='22'/></w:rPr><w:t>Aé</w:t></w:r></w:p>"
        ));
        let source = hwpforge::docx::decode_docx(&bytes).unwrap();
        assert_eq!(
            source
                .warnings
                .iter()
                .filter(|w| w.loss() == "mixed_font_line_height")
                .map(|w| w.count())
                .sum::<u64>(),
            mixed
        );
        for section in source.document.sections() {
            for p in section.paragraphs.iter().take(paragraphs) {
                assert_eq!(
                    source.registry.para_shapes[p.para_shape_id.get()].line_spacing_value,
                    1600.0
                );
            }
        }
        let result = convert_docx(&bytes).unwrap();
        assert!(result.meta().warnings.iter().any(
            |w| w.code == "CONTENT_LOST" && w.message.starts_with("font_split_unsafe lost at ")
        ));
        // 최소값 전용 ops context가 없어도 손실 kind를 보존하는 메시지는 사용할 수 있다.
        assert_eq!(
            result
                .meta()
                .warnings
                .iter()
                .filter(|w| w.code == "CONTENT_LOST"
                    && w.message.starts_with("atleast_minimum lost at "))
                .count(),
            losses
        );
        let header = tree(&result.bytes, "Contents/header.xml");
        let section = tree(&result.bytes, "Contents/section0.xml");
        let ps: Vec<_> = section.children.iter().filter(|p| p.name == "hp:p").collect();
        assert_eq!(ps.len(), paragraphs + 1);
        for p in ps.into_iter().take(paragraphs) {
            let shape = header
                .descendants("hh:paraPr")
                .into_iter()
                .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
                .unwrap();
            for (branch, expected) in [("hp:case", case_value), ("hp:default", default_value)] {
                let spacing = shape.child("hp:switch").child(branch).child("hh:lineSpacing");
                assert_eq!(spacing.attr("type"), Some(kind));
                assert_eq!(spacing.attr("value"), Some(expected));
            }
        }
    }
}

// 이것을 실패시키는 것: import에서 빈 문단/빈 마지막 줄 탈락, 원본 끝 표시 치환.
#[test]
fn imported_empty_lines_follow_docx_marks() {
    let props = |size| {
        format!("<w:rPr><w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='Cambria'/><w:sz w:val='{size}'/></w:rPr>")
    };
    let empty = format!(
        "<w:p><w:pPr><w:spacing w:line='240' w:lineRule='auto'/>{}</w:pPr></w:p>",
        props(22)
    );
    let trailing = format!("<w:p><w:pPr><w:spacing w:line='240' w:lineRule='auto'/>{}</w:pPr><w:r>{}<w:t>A</w:t><w:br/></w:r></w:p>",props(40),props(22));
    let source = docx::package(&format!("{empty}{trailing}<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w='3000'/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w='3000' w:type='dxa'/></w:tcPr>{empty}{trailing}</w:tc></w:tr></w:tbl>"));
    let out = convert_docx(&source).unwrap();
    assert!(!out.meta().warnings.iter().any(|w| w.code == "PARAGRAPH_END_MARK_REPLACED"));
    let header = tree(&out.bytes, "Contents/header.xml");
    let section = tree(&out.bytes, "Contents/section0.xml");
    let ps = section.descendants("hp:p");
    assert_eq!(ps.len(), 5);
    for (index, height) in [(0, "1100"), (1, "2000"), (3, "1100"), (4, "2000")] {
        let p = ps[index];
        let shape = header
            .descendants("hh:paraPr")
            .into_iter()
            .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        for branch in ["hp:case", "hp:default"] {
            let spacing = shape.child("hp:switch").child(branch).child("hh:lineSpacing");
            assert_eq!(spacing.attr("type"), Some("PERCENT"));
            assert_eq!(spacing.attr("value"), Some("87"));
        }
        let end = p.children.iter().rev().find(|r| r.name == "hp:run").unwrap();
        let mark = header
            .descendants("hh:charPr")
            .into_iter()
            .find(|c| c.attr("id") == end.attr("charPrIDRef"))
            .unwrap();
        assert_eq!(mark.attr("height"), Some(height));
        assert_eq!(fonts(&header, end.attr("charPrIDRef").unwrap()), vec!["Cambria"; 7]);
    }
}

// 이것을 실패시키는 것: 치환 없는 숫자 목록에서 표지 자격 생략, spacing 최종 위치 대신 원본 위치로 장부 기록.
#[test]
fn default_digit_lists_correct_spacing_only_with_explicit_marker_layout() {
    let numbering = "<w:abstractNum w:abstractNumId='7'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/><w:pPr><w:tabs><w:tab w:val='num' w:pos='360'/></w:tabs><w:ind w:left='360' w:hanging='360'/></w:pPr></w:lvl></w:abstractNum><w:num w:numId='5'><w:abstractNumId w:val='7'/></w:num>";
    for supported in [true, false] {
        let body = format!(
            "<w:p><w:pPr><w:pStyle w:val='ListNumber'/>{}<w:rPr><w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='Cambria'/><w:sz w:val='22'/></w:rPr></w:pPr><w:r><w:t>ASCII</w:t></w:r></w:p>",
            if supported { "" } else { "<w:ind w:left='360' w:firstLine='120'/>" }
        );
        let source = docx::package_with_numbering(&body, numbering);
        let mut input = zip::ZipArchive::new(Cursor::new(source)).unwrap();
        let mut package = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..input.len() {
            let mut part = input.by_index(i).unwrap();
            let name = part.name().unwrap().to_string();
            let mut content = String::new();
            part.read_to_string(&mut content).unwrap();
            if name == "[Content_Types].xml" {
                content = content.replace("</Types>", "<Override PartName='/styles.xml' ContentType='application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml'/></Types>");
            }
            if name == "_rels/body.xml.rels" {
                content = content.replace("</Relationships>", "<Relationship Id='styles' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles' Target='styles.xml'/></Relationships>");
            }
            package.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            package.write_all(content.as_bytes()).unwrap();
        }
        package.start_file("styles.xml", zip::write::SimpleFileOptions::default()).unwrap();
        package.write_all(b"<w:styles xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='Cambria'/><w:sz w:val='22'/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:before='0' w:after='0' w:line='240' w:lineRule='auto'/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type='paragraph' w:styleId='ListNumber'><w:name w:val='List Number'/><w:pPr><w:numPr><w:ilvl w:val='0'/><w:numId w:val='5'/></w:numPr></w:pPr></w:style></w:styles>").unwrap();
        let bytes = package.finish().unwrap().into_inner();
        let imported = hwpforge::docx::decode_docx(&bytes).unwrap();
        let original = &imported.document.sections()[0].paragraphs[0];
        let para = &imported.registry.para_shapes[original.para_shape_id.get()];
        assert_eq!(para.list_marker.is_some(), supported);
        if !supported {
            assert!(para.list_marker.is_none());
        }
        assert_eq!(para.line_spacing_value, 100.);
        assert_eq!(para.space_before.as_i32(), 0);
        let output = convert_docx(&bytes).unwrap();
        let h = tree(&output.bytes, "Contents/header.xml");
        let s = tree(&output.bytes, "Contents/section0.xml");
        let p = s.child("hp:p");
        let shape = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|d| d.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        for branch in ["hp:case", "hp:default"] {
            let branch = shape.child("hp:switch").child(branch);
            assert_eq!(branch.child("hh:lineSpacing").attr("type"), Some("PERCENT"));
            assert_eq!(
                branch.child("hh:lineSpacing").attr("value"),
                Some(if supported { "87" } else { "100" })
            );
            assert_eq!(branch.child("hh:margin").child("hc:prev").attr("value"), Some("0"));
            assert_eq!(branch.child("hh:margin").child("hc:prev").attr("unit"), Some("HWPUNIT"));
        }
        let last = p.children.iter().rfind(|r| r.name == "hp:run").unwrap();
        let end = original.end_char_shape.expect("imported end mark");
        let original_end = &imported.registry.char_shapes[end.get()];
        let emitted_end = h
            .descendants("hh:charPr")
            .into_iter()
            .find(|c| c.attr("id") == last.attr("charPrIDRef"))
            .unwrap();
        assert_eq!(
            emitted_end.attr("height"),
            Some(original_end.size.as_i32().to_string().as_str())
        );
        assert_eq!(fonts(&h, last.attr("charPrIDRef").unwrap())[1], "Cambria");
        assert!(!output.warnings.iter().any(|w| w.info().code == "PARAGRAPH_END_MARK_REPLACED"));
    }
}

fn latin_source(ascii: &str, hansi: &str, texts: &[&str]) -> Vec<u8> {
    let props = format!(
        "<w:rFonts w:ascii='{ascii}' w:hAnsi='{hansi}' w:eastAsia='{hansi}'/><w:sz w:val='22'/>"
    );
    let body: String = texts.iter().map(|text| format!("<w:p><w:pPr><w:spacing w:before='0' w:line='360' w:lineRule='auto'/><w:rPr>{props}</w:rPr></w:pPr><w:r><w:rPr>{props}</w:rPr><w:t>{text}</w:t></w:r></w:p>")).collect();
    docx::package_with_defaults(&body, "")
}
fn latin_output(bytes: &[u8], expected: &[(&str, &str)], expected_fonts: &[&str]) {
    let h = tree(bytes, "Contents/header.xml");
    let s = tree(bytes, "Contents/section0.xml");
    let ps = s.descendants("hp:p");
    assert_eq!(ps.len(), expected.len());
    for (p, &(q, vertical)) in ps.iter().zip(expected) {
        let shape = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|n| n.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        assert_eq!(shape.child("hh:align").attr("vertical"), Some(vertical));
        for branch in ["hp:case", "hp:default"] {
            let b = shape.child("hp:switch").child(branch);
            assert_eq!(b.child("hh:lineSpacing").attr("type"), Some("PERCENT"));
            assert_eq!(b.child("hh:lineSpacing").attr("value"), Some(q));
            assert_eq!(b.child("hh:margin").child("hc:prev").attr("value"), Some("0"));
        }
        let last = p.children.iter().rfind(|r| r.name == "hp:run").unwrap();
        let c = h
            .descendants("hh:charPr")
            .into_iter()
            .find(|c| c.attr("id") == last.attr("charPrIDRef"))
            .unwrap();
        assert_eq!(c.attr("height"), Some("1100"));
        assert_eq!(c.child("hh:relSz").attr("latin"), Some("100"));
        assert_eq!(c.child("hh:offset").attr("latin"), Some("0"));
        let runs: Vec<_> = p
            .children
            .iter()
            .filter(|r| r.name == "hp:run" && !r.descendants("hp:t").is_empty())
            .collect();
        assert_eq!(runs.len(), expected_fonts.len());
        for (r, font) in runs.iter().zip(expected_fonts.iter()) {
            let c = h
                .descendants("hh:charPr")
                .into_iter()
                .find(|c| c.attr("id") == r.attr("charPrIDRef"))
                .unwrap();
            assert_eq!(c.attr("height"), Some("1100"));
            assert_eq!(c.child("hh:relSz").attr("latin"), Some("100"));
            assert_eq!(c.child("hh:offset").attr("latin"), Some("0"));
            assert_eq!(fonts(&h, r.attr("charPrIDRef").unwrap())[1], *font);
        }
    }
}
// 이것을 실패시키는 것: candidate에서 승인된 알파벳 대신 ASCII만 허용.
#[test]
fn latin_letters_share_spacing_and_alignment() {
    use hwpforge_smithy_docx::decode_docx;
    use hwpforge_smithy_hwpx::{HwpxEncoder, HwpxRegistryBridge};
    let bytes = latin_source("Cambria", "Cambria", &["Selected ASCII", "Refé", "Ref×"]);
    let imported = decode_docx(&bytes).unwrap();
    let registry = imported.registry.clone();
    let bridge =
        HwpxRegistryBridge::from_registry_for_import(&registry, Default::default()).unwrap().value;
    let store = bridge.style_store().clone();
    let doc = bridge.rebind_draft_document(imported.document).unwrap().validate().unwrap();
    let a = HwpxEncoder::encode(&doc, &store, &imported.image_store).unwrap();
    let b = HwpxEncoder::encode(&doc, &store, &imported.image_store).unwrap();
    assert_eq!(a, b);
    assert_eq!(registry, imported.registry);
    assert_eq!(store, *bridge.style_store());
    latin_output(&a, &[("131", "BOTTOM"), ("131", "BOTTOM"), ("150", "BASELINE")], &["Cambria"]);
    let s = tree(&a, "Contents/section0.xml");
    for (p, text) in s.descendants("hp:p").iter().zip(["Selected ASCII", "Refé", "Ref×"]) {
        assert_eq!(p.descendants("hp:t")[0].text, text);
    }
}
// 이것을 실패시키는 것: 단일 identity 수집에서 서로 다른 본문 글꼴을 무시하거나 폭 제한 혼합 후보를 생략.
#[test]
fn latin_letters_keep_uniform_identity() {
    let base = latin_source("Cambria", "Cambria", &["Ref"]);
    let mut z = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut body = String::new();
    z.by_name("body.xml").unwrap().read_to_string(&mut body).unwrap();
    let extra = "<w:r><w:rPr><w:rFonts w:ascii='Calibri' w:hAnsi='Calibri' w:eastAsia='Calibri'/><w:sz w:val='22'/></w:rPr><w:t>é</w:t></w:r>";
    let body = body
        .split("<w:body>")
        .nth(1)
        .unwrap()
        .split("</w:body>")
        .next()
        .unwrap()
        .replace("</w:p>", &format!("{extra}</w:p>"));
    let out = convert_docx(&docx::package_with_defaults(&body, "")).unwrap();
    latin_output(&out.bytes, &[("127", "BASELINE")], &["Cambria", "Calibri"]);
    let s = tree(&out.bytes, "Contents/section0.xml");
    let runs = s.child("hp:p").descendants("hp:t");
    assert_eq!(runs[0].text, "Ref");
    assert_eq!(runs[1].text, "é");
}
fn collapsed_warning(out: &hwpforge::ops::ImportOutput) {
    let warnings: Vec<_> = out
        .warnings
        .iter()
        .filter_map(|w| match w {
            hwpforge::ops::OpsWarning::Docx(w) if w.code() == "DOCX_SCRIPT_FORMAT_COLLAPSED" => {
                Some(w)
            }
            _ => None,
        })
        .collect();
    assert!(!warnings.is_empty());
    for w in warnings {
        assert_eq!(w.loss(), "script_format");
        assert_eq!(w.action(), "select_supported_slots");
    }
}
// 이것을 실패시키는 것: DOCX의 script-format 접힘 경고 방출 삭제.
#[test]
fn latin_hansi_projection_reports_collapsed_ascii() {
    // 혼합 Refé 행은 기존 근사를 고정하는 시험이다. Word의 실제 글꼴 일치를 보증하지 않는다.
    for text in ["é", "Refé"] {
        let out = convert_docx(&latin_source("Calibri", "Cambria", &[text])).unwrap();
        latin_output(&out.bytes, &[("131", "BOTTOM")], &["Cambria"]);
        collapsed_warning(&out);
    }
}
// 이것을 실패시키는 것: line_fonts를 ascii 우선으로 변경.
#[test]
fn latin_hansi_precedence_keeps_unmeasured_text() {
    let out = convert_docx(&latin_source("Cambria", "Unmeasured Latin", &["Refé"])).unwrap();
    latin_output(&out.bytes, &[("150", "BASELINE")], &["Unmeasured Latin"]);
    collapsed_warning(&out);
}

// 이것을 실패시키는 것: candidate의 선행 블록 표 허용 제거, 표 정렬 전에 반환, 표 q를 87로 고정.
#[test]
fn leading_block_table_import() {
    for (family, line, q, vertical) in [
        ("Cambria", "240", "87", "BASELINE"),
        ("Cambria", "276", "100", "BOTTOM"),
        ("Calibri", "240", "85", "BASELINE"),
    ] {
        let props = format!("<w:rFonts w:ascii='{family}' w:hAnsi='{family}'/><w:sz w:val='22'/>");
        let paragraph = |text: &str| {
            format!("<w:p><w:pPr><w:spacing w:line='{line}'/><w:rPr>{props}</w:rPr></w:pPr><w:r><w:rPr>{props}</w:rPr><w:t>{text}</w:t></w:r></w:p>")
        };
        let table = |text: &str| {
            format!("<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w='2000'/></w:tblGrid><w:tr><w:tc>{}</w:tc></w:tr></w:tbl>", paragraph(text))
        };
        let body = format!("{}{}{}", table("FIRST"), table("SECOND"), paragraph("END"));
        let source = docx::package_with_defaults(&body, "");
        let imported = hwpforge_smithy_docx::decode_docx(&source).unwrap();
        let bridge = hwpforge_smithy_hwpx::HwpxRegistryBridge::from_registry_for_import(
            &imported.registry,
            Default::default(),
        )
        .unwrap()
        .value;
        let doc = bridge.rebind_draft_document(imported.document).unwrap().validate().unwrap();
        let holder = &doc.sections()[0].paragraphs[0];
        assert_eq!(
            holder
                .runs
                .iter()
                .filter(|r| matches!(r.content, hwpforge_core::RunContent::Table(_)))
                .count(),
            2
        );
        let out = convert_docx(&source).unwrap();
        let h = tree(&out.bytes, "Contents/header.xml");
        let section = tree(&out.bytes, "Contents/section0.xml");
        let holders: Vec<_> = section.children.iter().filter(|p| p.name == "hp:p").collect();
        assert_eq!(holders.len(), 1);
        let p = holders[0];
        let shape = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        assert_eq!(shape.child("hh:align").attr("vertical"), Some(vertical));
        for branch in ["hp:case", "hp:default"] {
            let b = shape.child("hp:switch").child(branch);
            assert_eq!(b.child("hh:lineSpacing").attr("type"), Some("PERCENT"));
            assert_eq!(b.child("hh:lineSpacing").attr("unit"), Some("HWPUNIT"));
            assert_eq!(b.child("hh:lineSpacing").attr("value"), Some(q));
            assert_eq!(b.child("hh:margin").child("hc:prev").attr("value"), Some("0"));
        }
        let tables: Vec<_> =
            p.children.iter().filter(|r| !r.descendants("hp:tbl").is_empty()).collect();
        assert_eq!(tables.len(), 2);
        for ((r, original), text) in tables
            .iter()
            .zip(
                holder
                    .runs
                    .iter()
                    .filter(|r| matches!(r.content, hwpforge_core::RunContent::Table(_))),
            )
            .zip(["FIRST", "SECOND"])
        {
            let table = r.child("hp:tbl");
            assert_eq!(table.attr("textWrap"), Some("TOP_AND_BOTTOM"));
            assert_eq!(table.child("hp:pos").attr("treatAsChar"), Some("0"));
            assert_eq!(table.descendants("hp:t")[0].text, text);
            let cp = h
                .descendants("hh:charPr")
                .into_iter()
                .find(|c| c.attr("id") == r.attr("charPrIDRef"))
                .unwrap();
            let original = bridge.style_store().char_shape(original.char_shape_id).unwrap();
            assert_eq!(cp.attr("height"), Some("1000"));
            assert_eq!(original.height.as_i32(), 1000);
            let cell = table.descendants("hp:p")[0];
            let shape = h
                .descendants("hh:paraPr")
                .into_iter()
                .find(|s| s.attr("id") == cell.attr("paraPrIDRef"))
                .unwrap();
            for branch in ["hp:case", "hp:default"] {
                assert_eq!(
                    shape.child("hp:switch").child(branch).child("hh:lineSpacing").attr("value"),
                    Some(q)
                );
            }
        }
    }
}

// 이것을 실패시키는 것: 표 셀 글자를 바깥 text로 연결.
#[test]
fn nested_block_table_import() {
    let props = "<w:rFonts w:ascii='Cambria' w:hAnsi='Cambria'/><w:sz w:val='22'/>";
    let paragraph = |text: &str| {
        format!("<w:p><w:pPr><w:spacing w:line='240'/><w:rPr>{props}</w:rPr></w:pPr><w:r><w:rPr>{props}</w:rPr><w:t>{text}</w:t></w:r></w:p>")
    };
    let table = |body: &str| {
        format!("<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w='2000'/></w:tblGrid><w:tr><w:tc>{body}</w:tc></w:tr></w:tbl>")
    };
    let body = table(&format!("{}{}", table(&paragraph("×")), paragraph("END")));
    let out = convert_docx(&docx::package_with_defaults(&body, "")).unwrap();
    let h = tree(&out.bytes, "Contents/header.xml");
    let section = tree(&out.bytes, "Contents/section0.xml");
    let holders: Vec<_> = section.children.iter().filter(|p| p.name == "hp:p").collect();
    assert_eq!(holders.len(), 1);
    let ps = holders[0].descendants("hp:p");
    assert_eq!(ps.len(), 3);
    for (p, q) in ps.into_iter().zip(["100", "87", "100"]) {
        let shape = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        assert_eq!(shape.child("hh:align").attr("vertical"), Some("BASELINE"));
        for branch in ["hp:case", "hp:default"] {
            let b = shape.child("hp:switch").child(branch);
            assert_eq!(b.child("hh:lineSpacing").attr("value"), Some(q));
            assert_eq!(b.child("hh:margin").child("hc:prev").attr("value"), Some("0"));
        }
    }
}

// 이것을 실패시키는 것: 번호 입구의 all_text를 새 사실 OR로 완화.
#[test]
fn numbered_block_table_import() {
    let props = "<w:rFonts w:ascii='Cambria' w:hAnsi='Cambria'/><w:sz w:val='22'/>";
    let table = docx::border_space_table(0, false);
    let paragraph = format!("<w:p><w:pPr><w:numPr><w:ilvl w:val='0'/><w:numId w:val='1'/></w:numPr><w:spacing w:before='0' w:line='240'/><w:rPr>{props}</w:rPr></w:pPr><w:r><w:rPr>{props}</w:rPr><w:t>END</w:t></w:r></w:p>");
    let numbering = "<w:abstractNum w:abstractNumId='0'><w:multiLevelType w:val='singleLevel'/><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/><w:lvlJc w:val='left'/><w:pPr><w:ind w:left='720' w:hanging='360'/></w:pPr></w:lvl></w:abstractNum><w:num w:numId='1'><w:abstractNumId w:val='0'/></w:num>";
    for (prefix, q) in [("", "87"), (table.as_str(), "100")] {
        let out =
            convert_docx(&docx::package_with_numbering(&format!("{prefix}{paragraph}"), numbering))
                .unwrap();
        let h = tree(&out.bytes, "Contents/header.xml");
        let section = tree(&out.bytes, "Contents/section0.xml");
        let holders: Vec<_> = section.children.iter().filter(|p| p.name == "hp:p").collect();
        assert_eq!(holders.len(), 1);
        let p = holders[0];
        let shape = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        assert_eq!(shape.child("hh:align").attr("vertical"), Some("BASELINE"));
        for branch in ["hp:case", "hp:default"] {
            let b = shape.child("hp:switch").child(branch);
            assert_eq!(b.child("hh:lineSpacing").attr("value"), Some(q));
            assert_eq!(b.child("hh:margin").child("hc:prev").attr("value"), Some("0"));
        }
        let cp = |id| h.descendants("hh:charPr").into_iter().find(|c| c.attr("id") == id).unwrap();
        let end = p.children.iter().rfind(|r| r.name == "hp:run").unwrap();
        assert_eq!(cp(end.attr("charPrIDRef")).attr("height"), Some("1100"));
        let heading = shape.child("hh:heading");
        let definition = h
            .descendants("hh:numbering")
            .into_iter()
            .find(|n| n.attr("id") == heading.attr("idRef"))
            .unwrap();
        let marker = cp(definition.descendants("hh:paraHead")[0].attr("charPrIDRef"));
        assert_eq!(marker.attr("height"), Some("1100"));
        assert_eq!(marker.child("hh:relSz").attr("latin"), Some("100"));
        assert_eq!(marker.child("hh:offset").attr("latin"), Some("0"));
    }
}

// 이것을 실패시키는 것: 크기 혼합 후보 제거/최대 크기 identity로 정렬, Word 칸 하한 재축소, 원본 registry 수정.
#[test]
fn mixed_sizes_preserve_word_geometry_and_source_definitions() {
    for (line, percent, q, height) in [(240, 100., "87", "7035"), (276, 115., "100", "8088")] {
        let font = "<w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='맑은 고딕'/>";
        let paragraph = format!("<w:p><w:pPr><w:spacing w:before='0' w:after='0' w:line='{line}' w:lineRule='auto'/><w:rPr>{font}<w:sz w:val='40'/></w:rPr></w:pPr><w:r><w:rPr>{font}<w:sz w:val='22'/></w:rPr><w:t>a</w:t></w:r><w:r><w:rPr>{font}<w:sz w:val='40'/></w:rPr><w:t>Ag–</w:t><w:br/><w:t>Ag–</w:t><w:br/><w:t>Ag–</w:t></w:r></w:p>");
        let source = docx::package_with_defaults(&format!("{paragraph}<w:tbl><w:tblGrid><w:gridCol w:w='4000'/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w='4000' w:type='dxa'/></w:tcPr>{paragraph}</w:tc></w:tr></w:tbl>"), "");
        let imported = hwpforge::docx::decode_docx(&source).unwrap();
        let registry = imported.registry.clone();
        let original_doc = imported.document.clone();
        let bridge = hwpforge_smithy_hwpx::HwpxRegistryBridge::from_registry_for_import(
            &registry,
            Default::default(),
        )
        .unwrap()
        .value;
        let store = bridge.style_store().clone();
        let document =
            bridge.rebind_draft_document(imported.document.clone()).unwrap().validate().unwrap();
        let bytes =
            hwpforge_smithy_hwpx::HwpxEncoder::encode(&document, &store, &imported.image_store)
                .unwrap();
        assert_eq!(registry, imported.registry);
        assert_eq!(original_doc, imported.document);
        assert_eq!(store, *bridge.style_store());
        let p = &original_doc.sections()[0].paragraphs[0];
        assert_eq!(registry.para_shapes[p.para_shape_id.get()].line_spacing_value, percent);
        let out = convert_docx(&source).unwrap();
        assert_eq!(bytes, out.bytes);
        let h = tree(&bytes, "Contents/header.xml");
        let section = tree(&bytes, "Contents/section0.xml");
        let paragraphs: Vec<_> = section
            .descendants("hp:p")
            .into_iter()
            .filter(|p| {
                p.children
                    .iter()
                    .flat_map(|r| &r.children)
                    .any(|t| t.name == "hp:t" && t.text == "a")
            })
            .collect();
        assert_eq!(paragraphs.len(), 2);
        for p in paragraphs {
            let def = h
                .descendants("hh:paraPr")
                .into_iter()
                .find(|d| d.attr("id") == p.attr("paraPrIDRef"))
                .unwrap();
            assert_eq!(def.child("hh:align").attr("vertical"), Some("BASELINE"));
            for branch in ["hp:case", "hp:default"] {
                let spacing = def.child("hp:switch").child(branch).child("hh:lineSpacing");
                assert_eq!(
                    (spacing.attr("type"), spacing.attr("value"), spacing.attr("unit")),
                    (Some("PERCENT"), Some(q), Some("HWPUNIT"))
                );
            }
        }
        assert_eq!(section.descendants("hp:cellSz")[0].attr("height"), Some(height));
        let before: Vec<_> = imported.warnings.iter().collect();
        let after: Vec<_> = out
            .warnings
            .iter()
            .map(|w| match w {
                hwpforge::ops::OpsWarning::Docx(w) => w,
                _ => panic!("unexpected encode warning"),
            })
            .collect();
        assert_eq!(after, before);
    }
}

// 이것을 실패시키는 것: 폭 제한 혼합 후보 생략, 비기본 폭 허용, 칸 하한 재축소, 원본/경고 변경.
#[test]
fn bounded_mixed_text_import_preserves_source_minima_and_losses() {
    let latin =
        "<w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='Cambria'/><w:sz w:val='40'/>";
    let korean = "<w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='18'/>";
    for (effect, q) in [
        ("", "87"),
        ("<w:spacing w:val='1'/>", "87"),
        ("<w:w w:val='120'/>", "100"),
        ("<w:spacing w:val='20'/>", "100"),
        ("<w:kern w:val='2'/>", "100"),
        ("<w:caps/>", "87"),
        ("<w:fitText w:val='4000' w:id='1'/>", "87"),
    ] {
        for (wire, want, minimum) in
            [(240, q, "7035"), (276, if q == "87" { "100" } else { "115" }, "8088")]
        {
            let pair = format!("<w:r><w:rPr>{latin}{effect}</w:rPr><w:t xml:space='preserve'>Abc </w:t></w:r><w:r><w:rPr>{korean}</w:rPr><w:t>가나다</w:t></w:r>");
            let paragraph = format!("<w:p><w:pPr><w:spacing w:line='{wire}' w:lineRule='auto' w:before='0' w:after='0'/><w:rPr>{korean}</w:rPr></w:pPr>{pair}<w:r><w:br/></w:r>{pair}<w:r><w:br/></w:r>{pair}</w:p>");
            let table = format!("<w:tbl><w:tblPr><w:tblBorders><w:top w:val='nil'/><w:left w:val='nil'/><w:bottom w:val='nil'/><w:right w:val='nil'/></w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w='8000'/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w='8000' w:type='dxa'/></w:tcPr>{paragraph}</w:tc></w:tr></w:tbl>");
            let source = docx::package_with_defaults(&format!("{paragraph}{table}"), "");
            let imported = hwpforge::docx::decode_docx(&source).unwrap();
            let original_doc = imported.document.clone();
            let original_registry = imported.registry.clone();
            let bridge = hwpforge_smithy_hwpx::HwpxRegistryBridge::from_registry_for_import(
                &imported.registry,
                Default::default(),
            )
            .unwrap()
            .value;
            let rebound = bridge
                .rebind_draft_document(imported.document.clone())
                .unwrap()
                .validate()
                .unwrap();
            let encoded = hwpforge_smithy_hwpx::HwpxEncoder::encode(
                &rebound,
                bridge.style_store(),
                &imported.image_store,
            )
            .unwrap();
            let out = convert_docx(&source).unwrap();
            assert_eq!(encoded, out.bytes);
            assert_eq!(imported.document, original_doc);
            assert_eq!(imported.registry, original_registry);
            let h = tree(&out.bytes, "Contents/header.xml");
            let section = tree(&out.bytes, "Contents/section0.xml");
            let ps: Vec<_> = section
                .descendants("hp:p")
                .into_iter()
                .filter(|p| {
                    p.children
                        .iter()
                        .flat_map(|r| &r.children)
                        .any(|t| t.name == "hp:t" && t.text == "Abc ")
                })
                .collect();
            assert_eq!(ps.len(), 2);
            for p in ps {
                let para = h
                    .descendants("hh:paraPr")
                    .into_iter()
                    .find(|d| d.attr("id") == p.attr("paraPrIDRef"))
                    .unwrap();
                assert_eq!(para.child("hh:align").attr("vertical"), Some("BASELINE"));
                for branch in ["hp:case", "hp:default"] {
                    let spacing = para.child("hp:switch").child(branch).child("hh:lineSpacing");
                    assert_eq!(
                        (spacing.attr("type"), spacing.attr("value"), spacing.attr("unit")),
                        (Some("PERCENT"), Some(want), Some("HWPUNIT")),
                        "{effect}/{wire}"
                    );
                }
            }
            assert_eq!(section.descendants("hp:cellSz")[0].attr("height"), Some(minimum));
            let after: Vec<_> = out
                .warnings
                .iter()
                .map(|w| match w {
                    hwpforge::ops::OpsWarning::Docx(w) => w,
                    _ => panic!("unexpected encode warning"),
                })
                .collect();
            assert_eq!(after, imported.warnings.iter().collect::<Vec<_>>());
        }
    }
}

// 이것을 실패시키는 것: 이미 계산된 테두리 여백을 읽지 않고 원본 칸 여백이나 불명 비용을 사용.
#[test]
fn bounded_mixed_text_uses_projected_border_margins() {
    let latin =
        "<w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='Cambria'/><w:sz w:val='40'/>";
    let korean = "<w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='18'/>";
    let p = format!("<w:p><w:pPr><w:spacing w:line='240' w:lineRule='auto'/><w:rPr>{korean}</w:rPr></w:pPr><w:r><w:rPr>{latin}</w:rPr><w:t xml:space='preserve'>Abc </w:t></w:r><w:r><w:rPr>{korean}</w:rPr><w:t>가나다</w:t></w:r></w:p>");
    let body = docx::border_space_table(4, false)
        .replace("<w:gridCol w:w='2000'/>", "<w:gridCol w:w='4000'/>")
        .replace("<w:p><w:r><w:t>ASCII</w:t></w:r></w:p>", &p);
    let out = convert_docx(&docx::package_with_defaults(&body, "")).unwrap();
    let h = tree(&out.bytes, "Contents/header.xml");
    let section = tree(&out.bytes, "Contents/section0.xml");
    let p = section.descendants("hp:tc")[0].child("hp:subList").child("hp:p");
    let para = h
        .descendants("hh:paraPr")
        .into_iter()
        .find(|d| d.attr("id") == p.attr("paraPrIDRef"))
        .unwrap();
    for line in para.descendants("hh:lineSpacing") {
        assert_eq!(line.attr("value"), Some("87"));
    }
    let margin = section.descendants("hp:cellMargin")[0];
    assert_eq!((margin.attr("left"), margin.attr("right")), (Some("565"), Some("515")));
}
