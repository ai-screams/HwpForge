#![cfg(feature = "ops-docx")]
use hwpforge::ops::{convert_docx, OpsWarning};
#[path = "support/docx.rs"]
mod docx;
#[path = "../../hwpforge-smithy-hwpx/tests/support/package.rs"]
mod package;
#[path = "../../hwpforge-smithy-hwpx/tests/support/xml.rs"]
mod xml;

fn input(marker: u32, font: &str, spacing: &str, bodies: &[u32]) -> Vec<u8> {
    let defs = format!("<w:abstractNum w:abstractNumId='1'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/><w:pPr><w:ind w:left='720' w:hanging='360'/></w:pPr><w:rPr><w:rFonts w:ascii='{font}' w:hAnsi='{font}' w:eastAsia='{font}'/><w:sz w:val='{marker}'/></w:rPr></w:lvl></w:abstractNum><w:num w:numId='7'><w:abstractNumId w:val='1'/></w:num>");
    let body: String = bodies.iter().map(|size| format!("<w:p><w:pPr><w:numPr><w:numId w:val='7'/></w:numPr>{spacing}<w:rPr><w:rFonts w:ascii='{font}' w:hAnsi='{font}' w:eastAsia='{font}'/><w:sz w:val='{size}'/></w:rPr></w:pPr><w:r><w:rPr><w:rFonts w:ascii='{font}' w:hAnsi='{font}' w:eastAsia='{font}'/><w:sz w:val='{size}'/></w:rPr><w:t>본문 body</w:t></w:r></w:p>")).collect();
    docx::package_with_numbering(&body, &defs)
}
fn check(marker: u32, font: &str, spacing: &str, expected: [&str; 2], action: Option<&str>) {
    check_input(&input(marker, font, spacing, &[22]), expected, action);
}
fn check_input(bytes: &[u8], expected: [&str; 2], action: Option<&str>) {
    let result = convert_docx(bytes).unwrap();
    let header = xml::Element::parse(&package::part(&result.bytes, "Contents/header.xml"));
    let section = xml::Element::parse(&package::section_xml(&result.bytes));
    let id = section.descendants("hp:p")[0].attr("paraPrIDRef").unwrap();
    let shape =
        header.descendants("hh:paraPr").into_iter().find(|p| p.attr("id") == Some(id)).unwrap();
    for (branch, expected) in ["hp:case", "hp:default"].into_iter().zip(expected) {
        let prev = shape.child("hp:switch").child(branch).child("hh:margin").child("hc:prev");
        assert_eq!(prev.attr("value"), Some(expected));
    }
    let warnings: Vec<_> = result
        .warnings
        .iter()
        .filter_map(|w| match w {
            OpsWarning::Docx(w) if w.loss() == "list_marker_line_height" => Some(w),
            _ => None,
        })
        .collect();
    if let Some(action) = action {
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].count(), 1);
        assert_eq!(warnings[0].action(), action);
        if action == "approximate_space_before" {
            assert_eq!(
                warnings[0].message(),
                "First-line height difference approximated with paragraph space before"
            );
        }
    } else {
        assert!(warnings.is_empty());
    }
}
// 이것을 실패시키는 것: 번호 높이 보정 생략.
#[test]
fn marker_height_single() {
    check(
        28,
        "맑은 고딕",
        "<w:spacing w:line='240' w:lineRule='auto'/>",
        ["386", "772"],
        Some("approximate_space_before"),
    );
}
// 이것을 실패시키는 것: 같은 크기에도 번호 전체 높이를 앞 간격에 추가.
#[test]
fn marker_height_equal_keeps_existing_margin() {
    check(22, "맑은 고딕", "<w:spacing w:before='120'/>", ["600", "1200"], None);
}
// 이것을 실패시키는 것: exact를 auto로 계산.
#[test]
fn marker_height_exact() {
    check(
        28,
        "맑은 고딕",
        "<w:spacing w:line='240' w:lineRule='exact'/>",
        ["0", "0"],
        Some("retain_body_line_height"),
    );
}
// 이것을 실패시키는 것: atLeast 최솟값을 무시.
#[test]
fn marker_height_large_minimum() {
    check(
        28,
        "맑은 고딕",
        "<w:spacing w:line='480' w:lineRule='atLeast'/>",
        ["0", "0"],
        Some("retain_body_line_height"),
    );
}
// 이것을 실패시키는 것: 번호 ascent 차이에 auto 배수 360/240 적용.
#[test]
fn marker_height_multiple() {
    check(
        28,
        "맑은 고딕",
        "<w:spacing w:line='360' w:lineRule='auto'/>",
        ["386", "772"],
        Some("approximate_space_before"),
    );
}
// 이것을 실패시키는 것: 기존 앞 간격을 덮어쓰기.
#[test]
fn marker_height_adds_to_original_before() {
    check(
        28,
        "맑은 고딕",
        "<w:spacing w:before='120' w:line='240'/>",
        ["986", "1972"],
        Some("approximate_space_before"),
    );
}
// 이것을 실패시키는 것: 알 수 없는 metrics에 크기 차이로 보정 적용.
#[test]
fn marker_height_unknown_metrics() {
    check(
        28,
        "Unknown Test Face",
        "<w:spacing w:line='240'/>",
        ["0", "0"],
        Some("retain_body_line_height"),
    );
}
// 이것을 실패시키는 것: 본문 크기를 캐시 키에서 제외하거나 그룹당 첫 문단만 보정/매번 경고.
#[test]
fn marker_height_interns_by_effective_body_and_preserves_boundary() {
    let out = convert_docx(&input(28, "맑은 고딕", "", &[22, 22, 20])).unwrap();
    let section = xml::Element::parse(&package::section_xml(&out.bytes));
    let paragraphs = section.descendants("hp:p");
    assert_eq!(paragraphs[0].attr("paraPrIDRef"), paragraphs[1].attr("paraPrIDRef"));
    assert_ne!(paragraphs[0].attr("paraPrIDRef"), paragraphs[2].attr("paraPrIDRef"));
    let header = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
    for (p, value) in paragraphs.iter().zip(["386", "386", "515"]) {
        let shape = header
            .descendants("hh:paraPr")
            .into_iter()
            .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        assert_eq!(
            shape
                .child("hp:switch")
                .child("hp:case")
                .child("hh:margin")
                .child("hc:prev")
                .attr("value"),
            Some(value)
        );
    }
    let warnings: Vec<_> = out
        .warnings
        .iter()
        .filter_map(|w| match w {
            OpsWarning::Docx(w) if w.loss() == "list_marker_line_height" => Some(w.count()),
            _ => None,
        })
        .collect();
    assert_eq!(warnings, [1]);
}
// 이것을 실패시키는 것: atLeast에서 본문 자연 높이 대신 지정 최솟값만 빼기.
#[test]
fn marker_height_minimum_between_faces() {
    check(
        28,
        "맑은 고딕",
        "<w:spacing w:line='240' w:lineRule='atLeast'/>",
        ["399", "798"],
        Some("approximate_space_before"),
    );
    check(
        28,
        "맑은 고딕",
        "<w:spacing w:line='320' w:lineRule='atLeast'/>",
        ["262", "524"],
        Some("approximate_space_before"),
    );
}
// 이것을 실패시키는 것: 강제 쪽 나눔에서 번호 높이 보정까지 제거.
#[test]
fn marker_height_survives_page_start() {
    check(
        28,
        "맑은 고딕",
        "<w:pageBreakBefore/><w:spacing w:before='120'/>",
        ["386", "772"],
        Some("approximate_space_before"),
    );
}
// 이것을 실패시키는 것: 두 자연 높이를 각각 반올림한 뒤 차이를 계산.
#[test]
fn marker_height_rounds_difference_once() {
    // (1200 - 1100) * (2229 + 0.15 * 2724) / 2048 = 128.7890625.
    // Separate ascent rounding gives 1545 - 1417 = 128 instead of 129.
    check_input(
        &input(24, "맑은 고딕", "", &[22]),
        ["129", "258"],
        Some("approximate_space_before"),
    );
    let out = convert_docx(&input(28, "맑은 고딕", "", &[21])).unwrap();
    let header = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
    let section = xml::Element::parse(&package::section_xml(&out.bytes));
    let id = section.descendants("hp:p")[0].attr("paraPrIDRef").unwrap();
    let shape =
        header.descendants("hh:paraPr").into_iter().find(|p| p.attr("id") == Some(id)).unwrap();
    for (branch, value) in [("hp:case", "451"), ("hp:default", "902")] {
        assert_eq!(
            shape
                .child("hp:switch")
                .child(branch)
                .child("hh:margin")
                .child("hc:prev")
                .attr("value"),
            Some(value)
        );
    }
}
// 이것을 실패시키는 것: 수평 배치가 미지원이면 높이 보정도 조기 반환.
#[test]
fn marker_height_survives_unsupported_indent() {
    for (from, to) in
        [("w:hanging='360'", "w:firstLine='120'"), ("w:hanging='360'", "w:hanging='0'")]
    {
        let bytes =
            package::splice_part(&input(28, "맑은 고딕", "", &[22]), "numbering.xml", from, to);
        let out = convert_docx(&bytes).unwrap();
        let header = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
        let section = xml::Element::parse(&package::section_xml(&out.bytes));
        let id = section.descendants("hp:p")[0].attr("paraPrIDRef").unwrap();
        let shape =
            header.descendants("hh:paraPr").into_iter().find(|p| p.attr("id") == Some(id)).unwrap();
        assert_eq!(
            shape
                .child("hp:switch")
                .child("hp:case")
                .child("hh:margin")
                .child("hc:prev")
                .attr("value"),
            Some("386")
        );
    }
}

// 이것을 실패시키는 것: 번호 descent 증가를 첫 줄 위쪽 몫에 포함.
#[test]
fn marker_height_uses_ascent_without_marker_descent() {
    // 맑은 고딕 ascent 2229, Calibri descent 550, UPM 2048:
    // Calibri ascent는 확장된 맑은 고딕 본문 ascent보다 작으므로 몫은 0.
    let bytes = package::splice_part(
        &input(22, "맑은 고딕", "", &[22]),
        "numbering.xml",
        "맑은 고딕",
        "Calibri",
    );
    check_input(&bytes, ["0", "0"], Some("retain_body_line_height"));
}
// 이것을 실패시키는 것: 번호가 모든 면에서 작은 경우에도 높이 차이를 더하기.
#[test]
fn marker_height_smaller_extrema_add_nothing() {
    // Calibri 9pt: ascent 856.93359375, descent 241.69921875.
    // 맑은 고딕 11pt: ascent 1197.216796875, descent 265.869140625.
    let bytes = package::splice_part(
        &input(18, "맑은 고딕", "", &[22]),
        "numbering.xml",
        "맑은 고딕",
        "Calibri",
    );
    check_input(&bytes, ["0", "0"], Some("retain_body_line_height"));
}
// 이것을 실패시키는 것: 셀 문단 최소 높이에서 번호 앞 간격 증가분 누락.
#[test]
fn marker_height_increases_cell_minimum() {
    for (marker, expected) in [(22, "1902"), (28, "2288")] {
        check_cell_minimum(&input(marker, "맑은 고딕", "", &[22]), "", "", expected);
    }
    // 자연 높이 1902에 단일 줄 번호 증가분 386를 한 번 더한 최소 높이 2288.
}

fn check_cell_minimum(bytes: &[u8], before: &str, after: &str, expected: &str) {
    let bytes = package::splice_part(
        bytes,
        "body.xml",
        "<w:body>",
        &format!("<w:body><w:tbl><w:tblPr><w:tblCellMar><w:top w:w='0'/><w:bottom w:w='0'/></w:tblCellMar></w:tblPr><w:tr><w:tc>{before}"),
    );
    let bytes = package::splice_part(
        &bytes,
        "body.xml",
        "</w:body>",
        &format!("{after}</w:tc></w:tr></w:tbl></w:body>"),
    );
    let out = convert_docx(&bytes).unwrap();
    let section = xml::Element::parse(&package::section_xml(&out.bytes));
    assert_eq!(section.find("hp:tc").child("hp:cellSz").attr("height"), Some(expected));
}

// 이것을 실패시키는 것: 번호의 첫 줄 증가분을 셀의 첫 문단에만 더하기.
#[test]
fn marker_height_counts_once_per_list_paragraph_in_cell() {
    for (marker, expected) in [(22, "3804"), (28, "4576")] {
        check_cell_minimum(&input(marker, "맑은 고딕", "", &[22, 22]), "", "", expected);
    }
}

// 이것을 실패시키는 것: 목록이 아닌 문단에도 번호의 첫 줄 증가분 더하기.
#[test]
fn marker_height_in_cell_follows_each_paragraph_kind() {
    let plain = "<w:p><w:pPr><w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='22'/></w:rPr></w:pPr><w:r><w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='22'/></w:rPr><w:t>본문 body</w:t></w:r></w:p>";
    let bytes = input(28, "맑은 고딕", "", &[22]);
    check_cell_minimum(&bytes, "", plain, "4190");
    check_cell_minimum(&bytes, plain, "", "4190");
}

// 이것을 실패시키는 것: 둘째 문단의 증가분을 문단 사이 간격과 큰 쪽으로 합치기.
#[test]
fn marker_height_in_cell_keeps_source_before_once() {
    check_cell_minimum(
        &input(28, "맑은 고딕", "<w:spacing w:before='120'/>", &[22, 22]),
        "",
        "",
        "5776",
    );
}

// 이것을 실패시키는 것: 미지원 배치의 번호 글자 모양 등록 또는 높이·스크립트 진단 생략.
#[test]
fn unsupported_marker_layout_measures_without_registering_shape() {
    for indent in [
        "<w:ind w:left='720' w:firstLine='120'/>",
        "<w:ind w:left='720' w:hanging='0'/><w:tabs><w:tab w:val='num' w:pos='720'/></w:tabs>",
    ] {
        let bytes = package::splice_part(
            &input(28, "맑은 고딕", "", &[22, 22]),
            "numbering.xml",
            "<w:ind w:left='720' w:hanging='360'/>",
            indent,
        );
        let bytes = package::splice_part(
            &bytes,
            "numbering.xml",
            "<w:sz w:val='28'/>",
            "<w:sz w:val='28'/><w:szCs w:val='22'/>",
        );
        let out = convert_docx(&bytes).unwrap();
        let header = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
        let section = xml::Element::parse(&package::section_xml(&out.bytes));
        assert_eq!(header.descendants("hh:charPr").len(), 8);
        assert_eq!(
            header
                .descendants("hh:charPr")
                .iter()
                .filter(|c| c.attr("height") == Some("1400"))
                .count(),
            0
        );
        for p in section.descendants("hp:p") {
            let shape = header
                .descendants("hh:paraPr")
                .into_iter()
                .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
                .unwrap();
            assert_eq!(
                shape
                    .child("hp:switch")
                    .child("hp:case")
                    .child("hh:margin")
                    .child("hc:prev")
                    .attr("value"),
                Some("386")
            );
        }
        for loss in ["script_format", "list_marker_line_height"] {
            let warnings: Vec<_> = out
                .warnings
                .iter()
                .filter_map(|w| match w {
                    OpsWarning::Docx(w) if w.loss() == loss => Some(w.count()),
                    _ => None,
                })
                .collect();
            assert_eq!(warnings, [1], "{loss}");
        }
    }
}

// 이것을 실패시키는 것: 번호 몫에 전체 높이 차나 줄 간격 배수를 적용.
#[test]
fn marker_height_uses_unscaled_ascent_for_larger_markers() {
    for (font, line, expected) in [
        ("맑은 고딕", 240, ["644", "1288"]),
        ("맑은 고딕", 276, ["644", "1288"]),
        ("Cambria", 240, ["475", "950"]),
        ("Cambria", 276, ["475", "950"]),
    ] {
        check(
            32,
            font,
            &format!("<w:spacing w:line='{line}'/>"),
            expected,
            Some("approximate_space_before"),
        );
    }
}

// 이것을 실패시키는 것: 끝 표시와 첫 논리 줄 중 작은 ascent를 번호 몫의 기준으로 선택.
#[test]
fn marker_height_subtracts_actual_end_and_body_ascent() {
    use std::io::{Cursor, Read, Write};
    for (mark, expected, action) in
        [(32, ["644", "1288"], None), (18, ["644", "1288"], Some("approximate_space_before"))]
    {
        let source = input(32, "맑은 고딕", "<w:spacing w:line='240'/>", &[22]);
        let mut source = zip::ZipArchive::new(Cursor::new(source)).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..source.len() {
            let mut f = source.by_index(i).unwrap();
            let name = f.name().unwrap().to_string();
            let mut content = String::new();
            f.read_to_string(&mut content).unwrap();
            if name == "body.xml" {
                let end = content.find("</w:pPr>").unwrap();
                content = format!(
                    "{}{}",
                    content[..end]
                        .replace("<w:sz w:val='22'/>", &format!("<w:sz w:val='{mark}'/>")),
                    &content[end..]
                );
            }
            out.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            out.write_all(content.as_bytes()).unwrap();
        }
        check_input(&out.finish().unwrap().into_inner(), expected, action);
    }
}

// 이것을 실패시키는 것: 예산 재사용 뒤 배정된 Digit 대신 원본 Roman으로 몫을 확정.
#[test]
fn numbering_budget_uses_final_decimal_definition() {
    let started = std::time::Instant::now();
    let face = "<w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/>";
    let defs = format!("<w:abstractNum w:abstractNumId='1'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='upperRoman'/><w:lvlText w:val='%1.'/><w:pPr><w:ind w:left='720' w:hanging='360'/></w:pPr><w:rPr>{face}<w:sz w:val='32'/></w:rPr></w:lvl><w:lvl w:ilvl='1'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.%2.'/><w:isLgl/><w:pPr><w:ind w:left='720' w:hanging='360'/></w:pPr></w:lvl></w:abstractNum><w:num w:numId='7'><w:abstractNumId w:val='1'/></w:num>");
    let body: String = (0..16_385).map(|i| {
        let level = i % 2;
        format!("<w:p><w:pPr><w:numPr><w:ilvl w:val='{level}'/><w:numId w:val='7'/></w:numPr><w:spacing w:line='360'/><w:rPr>{face}<w:sz w:val='28'/></w:rPr></w:pPr><w:r><w:rPr>{face}<w:sz w:val='22'/></w:rPr><w:t>A</w:t></w:r></w:p>")
    }).collect();
    let bytes = docx::package_with_numbering(&body, &defs);
    eprintln!("generated {} bytes in {:?}", bytes.len(), started.elapsed());
    let decoded = hwpforge::docx::decode_docx(&bytes).unwrap();
    assert_eq!(decoded.registry.numberings.len(), 16_384);
    let p = decoded.document.sections()[0].paragraphs.last().unwrap();
    assert_eq!(decoded.registry.para_shapes[p.para_shape_id.get()].space_before.as_i32(), 258);
    let result = convert_docx(&bytes).unwrap();
    eprintln!("converted {} bytes in {:?}", result.bytes.len(), started.elapsed());
    let header = xml::Element::parse(&package::part(&result.bytes, "Contents/header.xml"));
    let section = xml::Element::parse(&package::section_xml(&result.bytes));
    assert_eq!(header.descendants("hh:numbering").len(), 16_385); // 기본 정의 하나 포함
    let paragraphs = section.descendants("hp:p");
    assert_eq!(paragraphs.len(), 16_385);
    let shape = header
        .descendants("hh:paraPr")
        .into_iter()
        .find(|p| p.attr("id") == paragraphs.last().unwrap().attr("paraPrIDRef"))
        .unwrap();
    for (branch, expected) in [("hp:case", "644"), ("hp:default", "1288")] {
        assert_eq!(
            shape
                .child("hp:switch")
                .child(branch)
                .child("hh:margin")
                .child("hc:prev")
                .attr("value"),
            Some(expected)
        );
    }
}

fn final_fact_input(mark: u32, content: &str, following: &str, cell: bool) -> Vec<u8> {
    let source = input(32, "맑은 고딕", "<w:spacing w:line='240'/>", &[22]);
    let source = package::splice_part(&source, "body.xml", "<w:t>본문 body</w:t>", content);
    let source = package::splice_part(&source, "body.xml", "<w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='22'/></w:rPr></w:pPr>", &format!("<w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='{mark}'/></w:rPr></w:pPr>"));
    let source =
        package::splice_part(&source, "body.xml", "</w:body>", &format!("{following}</w:body>"));
    if !cell {
        return source;
    }
    let source = package::splice_part(&source, "body.xml", "<w:body>", "<w:body><w:tbl><w:tblPr><w:tblCellMar><w:top w:w='0'/><w:bottom w:w='0'/></w:tblCellMar></w:tblPr><w:tr><w:tc>");
    package::splice_part(&source, "body.xml", "</w:body>", "</w:tc></w:tr></w:tbl></w:body>")
}

// 이것을 실패시키는 것: 끝 표시 복원 전에 몫 확정, 최종 끝 표시 없는 조각에 끝을 발명.
#[test]
fn marker_share_follows_final_fragment_end_ownership() {
    for cell in [false, true] {
        for kind in ["page", "column"] {
            for (following, expected_count, share, end) in
                [("<w:p><w:r><w:t>B</w:t></w:r></w:p>", 2, 0, true), ("", 2, 644, false)]
            {
                let bytes = final_fact_input(
                    32,
                    &format!("<w:t>A</w:t><w:br w:type='{kind}'/>"),
                    following,
                    cell,
                );
                let d = hwpforge::docx::decode_docx(&bytes).unwrap();
                let top = &d.document.sections()[0].paragraphs;
                let ps = if cell {
                    let hwpforge::core::RunContent::Table(t) = &top[0].runs[0].content else {
                        panic!("table");
                    };
                    &t.rows[0].cells[0].paragraphs
                } else {
                    top
                };
                assert_eq!(ps.len(), expected_count);
                assert_eq!(ps[0].end_char_shape.is_some(), end);
                assert_eq!(
                    d.registry.para_shapes[ps[0].para_shape_id.get()].space_before.as_i32(),
                    share,
                    "{cell}/{kind}/{end}"
                );
            }
        }
    }
}

// 이것을 실패시키는 것: 칸 최소에 DOCX share만 넣기 또는 행 max 뒤에 ΔA 더하기.
#[test]
fn marker_cell_minimum_uses_full_ascent_before_row_maximum() {
    for (row, expected) in [("", 2546), ("<w:trPr><w:trHeight w:val='600'/></w:trPr>", 3000)] {
        let bytes = final_fact_input(32, "<w:t>A</w:t>", "", true);
        let bytes = package::splice_part(&bytes, "body.xml", "<w:tr>", &format!("<w:tr>{row}"));
        let d = hwpforge::docx::decode_docx(&bytes).unwrap();
        let hwpforge::core::RunContent::Table(t) =
            &d.document.sections()[0].paragraphs[0].runs[0].content
        else {
            panic!("table");
        };
        assert_eq!(t.rows[0].height.unwrap().as_i32(), expected);
    }
}

// 이것을 실패시키는 것: 글자 없는 번호 조각이 뒤 비번호 조각의 글자와 ascent를 빌림.
#[test]
fn empty_numbered_fragment_keeps_its_own_break_supplier() {
    for font in ["맑은 고딕", "Cambria"] {
        let content = format!("<w:br w:type='page'/></w:r><w:r><w:rPr><w:rFonts w:ascii='{font}' w:hAnsi='{font}' w:eastAsia='{font}'/><w:sz w:val='22'/></w:rPr><w:t>B</w:t>");
        let bytes = final_fact_input(32, &content, "", true);
        let bytes = package::splice_part(&bytes, "body.xml", "</w:pPr><w:r><w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='22'/>", "</w:pPr><w:r><w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='32'/>");
        let d = hwpforge::docx::decode_docx(&bytes).unwrap();
        let hwpforge::core::RunContent::Table(t) =
            &d.document.sections()[0].paragraphs[0].runs[0].content
        else {
            panic!("table");
        };
        let ps = &t.rows[0].cells[0].paragraphs;
        assert_eq!(ps.len(), 2);
        assert_eq!(d.registry.char_shapes[ps[1].runs[0].char_shape_id.get()].size.as_i32(), 1100);
        assert_eq!(ps[0].runs[0].content.as_text(), Some(""));
        assert_eq!(d.registry.char_shapes[ps[0].runs[0].char_shape_id.get()].size.as_i32(), 1600);
        assert_eq!(t.rows[0].height.unwrap().as_i32(), 2767);
        assert_eq!(d.registry.para_shapes[ps[0].para_shape_id.get()].space_before.as_i32(), 0);
    }
}

// 이것을 실패시키는 것: 본문 auto 번호의 추가 재료 조회에서 미지 글꼴 경고 발행.
#[test]
fn unknown_body_metrics_add_no_measurement_warning() {
    let bytes = final_fact_input(32, "<w:t>A</w:t>", "", false);
    let bytes = package::splice_part(&bytes, "body.xml", "<w:r><w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/>", "<w:r><w:rPr><w:rFonts w:ascii='Unknown Test Face' w:hAnsi='Unknown Test Face' w:eastAsia='Unknown Test Face'/>");
    let d = hwpforge::docx::decode_docx(&bytes).unwrap();
    assert!(!d.warnings.iter().any(|w| w.loss() == "unknown_font_line_height"));
    assert_eq!(
        d.warnings.iter().map(|w| (w.loss(), w.action(), w.count())).collect::<Vec<_>>(),
        vec![
            ("paragraph_spacing", "use_fallback", 1),
            ("indentation", "use_fallback", 1),
            ("text_color", "use_fallback", 2),
            ("paragraph_mark_line_height", "preserve_end_mark", 1),
            ("page_size", "use_defaults", 1),
            ("page_margins", "use_defaults", 1),
        ]
    );
    assert_eq!(
        d.registry.para_shapes[d.document.sections()[0].paragraphs[0].para_shape_id.get()]
            .space_before
            .as_i32(),
        0
    );
}
