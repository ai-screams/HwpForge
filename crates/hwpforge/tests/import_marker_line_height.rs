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

fn assert_final_numbered(bytes: &[u8], expected: &[(i32, i32, Option<i32>, bool)]) {
    use hwpforge::core::ParagraphListRef;
    let d = hwpforge::docx::decode_docx(bytes).unwrap();
    let mut numbered = vec![];
    let mut count = 0;
    for s in d.document.sections() {
        s.for_each_paragraph(|p| {
            count += 1;
            let shape = &d.registry.para_shapes[p.para_shape_id.get()];
            if let Some(ParagraphListRef::Number { numbering_id, level }) = shape.list {
                let head = &d.registry.numberings[numbering_id.get()].levels[usize::from(level)];
                numbered.push((
                    p.clone(),
                    shape.space_before.as_i32(),
                    head.num_format,
                    head.text.clone(),
                ));
            }
        });
    }
    assert_eq!(numbered.len(), expected.len());
    let out = convert_docx(bytes).unwrap();
    let h = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
    let mut emitted = vec![];
    let sections: Vec<_> = (0..d.document.sections().len())
        .map(|i| {
            xml::Element::parse(&package::part(&out.bytes, &format!("Contents/section{i}.xml")))
        })
        .collect();
    let mut output_count = 0;
    for section in &sections {
        for p in section.descendants("hp:p") {
            output_count += 1;
            let shape = h
                .descendants("hh:paraPr")
                .into_iter()
                .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
                .unwrap();
            let head = shape.child("hh:heading");
            if head.attr("type") == Some("NUMBER") {
                emitted.push((p, shape, head));
            }
        }
    }
    assert_eq!(output_count, count);
    assert_eq!(emitted.len(), numbered.len());
    for (
        ((p, share, format, text), (wire, shape, heading)),
        &(expected_share, total, mark_size, replaced),
    ) in numbered.iter().zip(emitted).zip(expected)
    {
        assert_eq!(*share, expected_share);
        assert_eq!(
            p.end_char_shape.map(|id| d.registry.char_shapes[id.get()].size.as_i32()),
            mark_size
        );
        assert_eq!(*format, hwpforge::foundation::NumberFormatType::Digit);
        assert_eq!(text, "^1.");
        let def = h
            .descendants("hh:numbering")
            .into_iter()
            .find(|d| d.attr("id") == heading.attr("idRef"))
            .unwrap();
        let level = (heading.attr("level").unwrap().parse::<u32>().unwrap() + 1).to_string();
        let head = def
            .descendants("hh:paraHead")
            .into_iter()
            .find(|head| head.attr("level") == Some(level.as_str()))
            .unwrap();
        assert_eq!(head.attr("numFormat"), Some("DIGIT"));
        assert_eq!(head.text, "^1.");
        for (branch, value) in [("hp:case", total), ("hp:default", total * 2)] {
            assert_eq!(
                shape
                    .child("hp:switch")
                    .child(branch)
                    .child("hh:margin")
                    .child("hc:prev")
                    .attr("value"),
                Some(value.to_string().as_str())
            );
        }
        let tail = wire.children.iter().rev().find(|c| c.name == "hp:run").unwrap();
        if let Some(mark_size) = mark_size {
            let shape = h
                .descendants("hh:charPr")
                .into_iter()
                .find(|c| c.attr("id") == tail.attr("charPrIDRef"))
                .unwrap();
            assert_eq!(
                shape.attr("height"),
                Some(if replaced { "1100".to_string() } else { mark_size.to_string() }.as_str())
            );
            let original = &d.registry.char_shapes[p.end_char_shape.unwrap().get()];
            if !replaced {
                for ((lang, slot), face) in [
                    ("HANGUL", "hangul"),
                    ("LATIN", "latin"),
                    ("HANJA", "hanja"),
                    ("JAPANESE", "japanese"),
                    ("OTHER", "other"),
                    ("SYMBOL", "symbol"),
                    ("USER", "user"),
                ]
                .into_iter()
                .zip(numbered_font_slots(original))
                {
                    let fonts = h
                        .descendants("hh:fontface")
                        .into_iter()
                        .find(|f| f.attr("lang") == Some(lang))
                        .unwrap();
                    let font = fonts
                        .descendants("hh:font")
                        .into_iter()
                        .find(|f| f.attr("id") == shape.child("hh:fontRef").attr(slot))
                        .unwrap();
                    assert_eq!(font.attr("face"), Some(face), "preserved end {slot}");
                }
            }
        } else {
            assert!(tail.descendants("hp:t").iter().any(|t| !t.text.is_empty()));
        }
        let source_text: String = p.runs.iter().filter_map(|r| r.content.as_text()).collect();
        let output_text: String = wire
            .descendants("hp:t")
            .iter()
            .flat_map(|t| {
                t.content.iter().map(|part| match part {
                    xml::Content::Text(text) => text.as_str(),
                    xml::Content::Child(index) => match t.children[*index].name.as_str() {
                        "hp:lineBreak" => "\n",
                        "hp:tab" => "\t",
                        name => panic!("unexpected text control: {name}"),
                    },
                })
            })
            .collect();
        assert_eq!(source_text, output_text);
    }
}

fn numbered_font_slots(shape: &hwpforge::blueprint::style::CharShape) -> [&str; 7] {
    let east = shape.font_east_asian.as_deref().unwrap_or(&shape.font);
    let latin = shape.font_latin.as_deref().unwrap_or(&shape.font);
    [east, latin, east, east, &shape.font, &shape.font, &shape.font]
}

// These fixtures fix decimal numbering, percentage spacing and plain geometry.
// Decide the remaining replacement prerequisites from Core text and font names,
// independently of the output eligibility and projection functions.
fn numbered_replacement_eligibility(bytes: &[u8]) -> Vec<bool> {
    let decoded = hwpforge::docx::decode_docx(bytes).unwrap();
    let mut eligible = vec![];
    for section in decoded.document.sections() {
        section.for_each_paragraph(|p| {
            if decoded.registry.para_shapes[p.para_shape_id.get()].list.is_none() {
                return;
            }
            let body: Vec<_> = p.runs.iter().filter(|r| r.content.as_text() != Some("")).collect();
            let has_text = body
                .iter()
                .any(|r| r.content.as_text().is_some_and(|t| t.chars().any(|c| c != '\n')));
            let printable = body.iter().all(|r| {
                r.content
                    .as_text()
                    .is_some_and(|t| t.chars().all(|c| c == '\n' || (' '..='~').contains(&c)))
            });
            let shapes: Vec<_> =
                body.iter().map(|r| &decoded.registry.char_shapes[r.char_shape_id.get()]).collect();
            let uniform = shapes.first().is_some_and(|first| {
                let identity = (numbered_font_slots(first)[1], first.size);
                shapes.iter().all(|s| {
                    let slots = numbered_font_slots(s);
                    assert!(!s.bold && !s.italic);
                    (slots[1], s.size) == identity
                        && (printable || slots.iter().all(|face| *face == slots[1]))
                })
            });
            let compatible = p.end_char_shape.is_some_and(|id| {
                let mark = &decoded.registry.char_shapes[id.get()];
                shapes.last().is_some_and(|last| {
                    numbered_font_slots(mark) == numbered_font_slots(last)
                        && shapes.iter().all(|s| s.size.as_i32() > 0 && s.size < mark.size)
                })
            });
            eligible.push(has_text && uniform && compatible);
        });
    }
    eligible
}

fn assert_numbered_transformations(
    bytes: &[u8],
    expected: &[(i32, i32, Option<i32>, bool)],
    minimum: Option<i32>,
    omitted_minimum: Option<i32>,
) -> usize {
    fn wire(e: &xml::Element) -> String {
        let attrs: String = e
            .attributes
            .iter()
            .map(|(k, v)| format!(" {k}=\"{}\"", quick_xml::escape::escape(v)))
            .collect();
        let content: String = e
            .content
            .iter()
            .map(|c| match c {
                xml::Content::Text(t) => quick_xml::escape::escape(t).into_owned(),
                xml::Content::Child(i) => wire(&e.children[*i]),
            })
            .collect();
        format!("<{}{attrs}>{content}</{}>", e.name, e.name)
    }
    fn slot(props: &str, name: &str, face: &str) -> String {
        let mut p = xml::Element::parse(props);
        let fonts = p.children.iter_mut().find(|c| c.name == "w:rFonts").unwrap();
        fonts.attributes.insert(name.into(), face.into());
        wire(&p)
    }
    let before = numbered_replacement_eligibility(bytes);
    assert_eq!(before, expected.iter().map(|row| row.3).collect::<Vec<_>>());
    let source = package::part(bytes, "body.xml");
    let number = source.find("<w:numPr>").unwrap();
    let start = source[..number].rfind("<w:p>").unwrap();
    let end = number + source[number..].find("</w:p>").unwrap() + "</w:p>".len();
    let paragraph = xml::Element::parse(&source[start..end]);
    let properties = wire(paragraph.child("w:pPr"));
    // Split only at existing text/control boundaries. Empty first lines gain a
    // distinct newline run without borrowing the following text's supplier.
    let mut runs = vec![];
    for run in paragraph.children.iter().filter(|c| c.name == "w:r") {
        let props = wire(run.child("w:rPr"));
        for child in run.children.iter().filter(|c| c.name != "w:rPr") {
            runs.push((props.clone(), wire(child)));
        }
    }
    for variant in ["split", "unused-slot", "order", "omitted"] {
        let mut runs = runs.clone();
        if variant == "unused-slot" {
            let chosen = runs
                .iter()
                .rposition(|(_, content)| {
                    let c = xml::Element::parse(content);
                    c.name == "w:t" && !c.text.is_empty() && c.text.is_ascii()
                })
                .or_else(|| runs.iter().position(|(_, c)| c.starts_with("<w:t>")))
                .unwrap();
            let text = xml::Element::parse(&runs[chosen].1).text;
            if text.chars().all(|c| c.is_ascii() || c == '–') {
                runs[chosen].0 = slot(&runs[chosen].0, "w:eastAsia", "Unused Test Face");
            } else {
                // These all-Hangul rows already exclude output replacement because
                // their used East Asian and unused Latin faces differ.
                runs[chosen].0 = slot(&runs[chosen].0, "w:ascii", "Calibri");
                runs[chosen].0 = slot(&runs[chosen].0, "w:hAnsi", "Calibri");
            }
        } else if variant == "order" {
            let end = runs.iter().position(|(_, c)| c.starts_with("<w:br")).unwrap_or(runs.len());
            runs[..end].reverse();
        } else if variant == "omitted" {
            let had_object = runs.iter().any(|(_, c)| c.starts_with("<w:drawing"));
            runs.retain(|(_, c)| !c.starts_with("<w:drawing"));
            if !had_object {
                runs.insert(0, (runs[0].0.clone(), "<w:drawing/>".into()));
            }
        }
        let content: String = runs.iter().map(|(p, c)| format!("<w:r>{p}{c}</w:r>")).collect();
        let changed = format!("<w:p>{properties}{content}</w:p>");
        let input = package::splice_part(bytes, "body.xml", &source[start..end], &changed);
        let after = numbered_replacement_eligibility(&input);
        let transformed: Vec<_> = expected
            .iter()
            .zip(before.iter().zip(&after))
            .map(|(&(share, total, mark, _), (&was_eligible, &is_eligible))| {
                // Final prev is invariant only while replacement eligibility and
                // tail compatibility hold both before and after the transformation.
                if was_eligible && is_eligible {
                    (share, total, mark, true)
                } else {
                    assert!(!is_eligible, "fixture unexpectedly gained replacement: {variant}");
                    (share, share, mark, false)
                }
            })
            .collect();
        assert_final_numbered(&input, &transformed);
        let out = convert_docx(&input).unwrap();
        let section = xml::Element::parse(&package::section_xml(&out.bytes));
        let actual = section
            .descendants("hp:cellSz")
            .first()
            .map(|e| e.attr("height").unwrap().parse::<i32>().unwrap());
        let expected_minimum =
            if variant == "omitted" { omitted_minimum.or(minimum) } else { minimum };
        if expected_minimum.is_some() {
            assert_eq!(actual, expected_minimum, "{variant}");
        }
        let decoded = hwpforge::docx::decode_docx(&input).unwrap();
        if variant == "split"
            && runs
                .iter()
                .find(|(_, c)| !c.starts_with("<w:drawing"))
                .is_some_and(|(_, c)| c.starts_with("<w:br>") && !c.contains("w:type="))
        {
            let mut checked = false;
            for section in decoded.document.sections() {
                section.for_each_paragraph(|p| {
                    if decoded.registry.para_shapes[p.para_shape_id.get()].list.is_some() {
                        let text: Vec<_> = p
                            .runs
                            .iter()
                            .filter_map(|r| r.content.as_text())
                            .filter(|s| !s.is_empty())
                            .collect();
                        assert_eq!(text, ["\n", "B"]);
                        checked = true;
                    }
                });
            }
            assert!(checked);
        }
        if let Some(expected_minimum) = expected_minimum {
            if let hwpforge::core::RunContent::Table(table) =
                &decoded.document.sections()[0].paragraphs[0].runs[0].content
            {
                assert_eq!(table.rows[0].height.unwrap().as_i32(), expected_minimum, "{variant}");
            }
        }
    }
    4
}

// 이것을 실패시키는 것: 복원 전에 번호 몫 확정, 뒤 조각에서 본문 차용, 번호/끝 소유를 나눔 이력으로 추정, 칸에 share만 반영.
#[test]
fn numbered_paragraph_spacing_matches_final_output() {
    let started = std::time::Instant::now();
    let mut rows = 0;
    let mut transformations = 0;
    // Independent Win ascent/descent and measured output box heights, in 2048 units.
    let metrics = |font: &str| -> (f64, f64, f64, f64) {
        match font {
            "Cambria" => (1946.0, 455.0, 0.0, 2754.0),
            "Calibri" => (1950.0, 550.0, 0.0, 2952.0),
            "맑은 고딕" => (2229.0, 495.0, 0.15, 3543.0),
            _ => panic!("unexpected final face: {font}"),
        }
    };
    let ascent = |font: &str, size: i32| {
        let (a, d, extra, _) = metrics(font);
        f64::from(size) * (a + extra * (a + d)) / 2048.0
    };
    for (latin, east) in [
        ("Cambria", "Cambria"),
        ("Cambria", "맑은 고딕"),
        ("Calibri", "맑은 고딕"),
        ("맑은 고딕", "맑은 고딕"),
    ] {
        for hint in ["", " w:hint='eastAsia'"] {
            for omitted in [false, true] {
                for empty in [false, true] {
                    for cell in [false, true] {
                        for end_size in [22, 25] {
                            let content = format!(
                                "{}{}<w:br/><w:t>B</w:t>",
                                if omitted { "<w:drawing/>" } else { "" },
                                if empty { "" } else { "<w:t>A</w:t>" }
                            );
                            let mut bytes = final_fact_input(end_size, &content, "", cell);
                            let face = format!("<w:rFonts w:ascii='{latin}' w:hAnsi='{latin}' w:eastAsia='{east}'{hint}/>");
                            for part in ["body.xml", "numbering.xml"] {
                                bytes = package::splice_part(&bytes, part,
                                    "<w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/>", &face);
                            }
                            let decoded = hwpforge::docx::decode_docx(&bytes).unwrap();
                            let (p, row_height) = if cell {
                                let hwpforge::core::RunContent::Table(t) =
                                    &decoded.document.sections()[0].paragraphs[0].runs[0].content
                                else {
                                    panic!("table")
                                };
                                (
                                    &t.rows[0].cells[0].paragraphs[0],
                                    Some(t.rows[0].height.unwrap().as_i32()),
                                )
                            } else {
                                (&decoded.document.sections()[0].paragraphs[0], None)
                            };
                            if empty {
                                assert_eq!(
                                    p.runs
                                        .iter()
                                        .filter_map(|r| r.content.as_text())
                                        .filter(|s| !s.is_empty())
                                        .collect::<Vec<_>>(),
                                    ["\nB"]
                                );
                            }
                            let body = &decoded.registry.char_shapes[p.runs[0].char_shape_id.get()];
                            let end =
                                &decoded.registry.char_shapes[p.end_char_shape.unwrap().get()];
                            let para = &decoded.registry.para_shapes[p.para_shape_id.get()];
                            let marker = &decoded.registry.char_shapes
                                [para.list_marker.unwrap().char_shape.unwrap().get()];
                            let body_font = body.font_latin.as_deref().unwrap();
                            assert_eq!(body_font, latin);
                            assert_eq!(body.size.as_i32(), 1100);
                            assert_eq!(end.size.as_i32(), end_size as i32 * 50);
                            assert_eq!(marker.size.as_i32(), 1600);
                            let a_body = ascent(body_font, body.size.as_i32());
                            let a_end =
                                ascent(end.font_latin.as_deref().unwrap(), end.size.as_i32());
                            let a_marker =
                                ascent(marker.font_latin.as_deref().unwrap(), marker.size.as_i32());
                            let delta = (a_marker - a_body).max(0.0);
                            let share = (a_marker - a_body.max(a_end)).max(0.0).round() as i32;
                            let replaced = end.size > body.size;
                            let rise = (a_end.min(a_marker) - a_body).max(0.0);
                            // 아래 출력 배수는 본문 글자가 모두 ASCII 인 행에서만 성립한다.
                            // 이것을 실패시키는 것: 행렬 본문에 ASCII 밖 글자 추가.
                            assert!(p
                                .runs
                                .iter()
                                .filter_map(|r| r.content.as_text())
                                .all(|s| s.is_ascii()));
                            let output_percentage = match body_font {
                                "Cambria" => 87.,
                                "Calibri" => 85.,
                                _ => 100.,
                            };
                            let grow = output_percentage / 100.
                                * (f64::from(marker.size.as_i32())
                                    - f64::from(body.size.as_i32()) * metrics(body_font).3
                                        / 2048.0)
                                    .max(0.0);
                            // These inputs have a 16pt marker and output 87/85 percent.
                            // Independent integer-cache compression additions are 104/13 units.
                            let compression = if replaced && !empty {
                                match body_font {
                                    "Cambria" => 104,
                                    "Calibri" => 13,
                                    _ => 0,
                                }
                            } else {
                                0
                            };
                            let total = share
                                + if replaced { (rise - grow).max(0.0).round() as i32 } else { 0 }
                                + compression;
                            assert_final_numbered(
                                &bytes,
                                &[(share, total, Some(end.size.as_i32()), replaced)],
                            );
                            if replaced {
                                assert!(
                                    (f64::from(para.space_before.as_i32()) + rise.round() - delta)
                                        .abs()
                                        <= 1.0
                                );
                                assert!(
                                    (f64::from(total - compression) - (delta - grow.min(rise)))
                                        .abs()
                                        <= 1.0
                                );
                            } else {
                                assert_eq!(total, delta.round() as i32);
                            }
                            let mut expected_minimum = None;
                            let mut omitted_minimum = None;
                            if let Some(row_height) = row_height {
                                // Cell-only policy retains the East Asian slot and 30% expansion
                                // on an uncertain empty line; the second ASCII line stays natural.
                                let (a, d, extra, _) = metrics(body_font);
                                let ordinary = (1100.0 * (a + d) * (1.0 + 2.0 * extra) / 2048.0)
                                    .round() as i32;
                                let first = if omitted && empty {
                                    let (a, d, _, _) = metrics(east);
                                    (1100.0 * (a + d) * 1.3 / 2048.0).round() as i32
                                } else {
                                    ordinary
                                };
                                let minimum = first + ordinary + delta.round() as i32;
                                expected_minimum = Some(minimum);
                                let toggled_first = if !omitted && empty {
                                    let (a, d, _, _) = metrics(east);
                                    (1100.0 * (a + d) * 1.3 / 2048.0).round() as i32
                                } else {
                                    ordinary
                                };
                                omitted_minimum =
                                    Some(toggled_first + ordinary + delta.round() as i32);
                                assert_eq!(
                                    row_height, minimum,
                                    "{latin}/{east}/{hint}/{omitted}/{empty}/{end_size}"
                                );
                                let out = convert_docx(&bytes).unwrap();
                                let section =
                                    xml::Element::parse(&package::section_xml(&out.bytes));
                                assert_eq!(
                                    section.find("hp:cellSz").attr("height"),
                                    Some(minimum.to_string().as_str())
                                );
                            }
                            transformations += assert_numbered_transformations(
                                &bytes,
                                &[(share, total, Some(end.size.as_i32()), replaced)],
                                expected_minimum,
                                omitted_minimum,
                            );
                            rows += 1;
                        }
                    }
                }
            }
        }
    }
    assert_eq!(rows, 128);
    // Non-ASCII mixed slots keep their actual East Asian ascent when output
    // replacement is ineligible: 1600*1946/2048 - 1100*(2229+0.15*2724)/2048.
    for omitted in [false, true] {
        for cell in [false, true] {
            let content = format!(
                "{}<w:t>한</w:t><w:br/><w:t>글</w:t>",
                if omitted { "<w:drawing/>" } else { "" }
            );
            let mut bytes = final_fact_input(25, &content, "", cell);
            for part in ["body.xml", "numbering.xml"] {
                bytes = package::splice_part(
                    &bytes,
                    part,
                    "w:ascii='맑은 고딕' w:hAnsi='맑은 고딕'",
                    "w:ascii='Cambria' w:hAnsi='Cambria'",
                );
            }
            assert_final_numbered(&bytes, &[(104, 104, Some(1250), false)]);
            transformations += assert_numbered_transformations(
                &bytes,
                &[(104, 104, Some(1250), false)],
                cell.then_some(3908),
                None,
            );
            if cell {
                let out = convert_docx(&bytes).unwrap();
                let section = xml::Element::parse(&package::section_xml(&out.bytes));
                assert_eq!(section.find("hp:cellSz").attr("height"), Some("3908"));
            }
            rows += 1;
        }
    }
    assert_eq!(rows, 132);
    eprintln!("font-slot matrix: {rows} rows in {:?}", started.elapsed());
    // Every nonempty numbered first fragment supplies A = 1100*(2229+0.15*2724)/2048.
    // Marker A = 1600*(2229+0.15*2724)/2048; delta = 643.9453125 -> 644.
    for kind in ["page", "column"] {
        for pattern in ["A/B", "A/B/C", "A/", "A//", "A/B/"] {
            for cell in [false, true] {
                for ending in
                    if cell { vec!["next", "end"] } else { vec!["next", "end", "section", "table"] }
                {
                    let content = pattern
                        .split('/')
                        .map(|t| format!("<w:t>{t}</w:t>"))
                        .collect::<Vec<_>>()
                        .join(&format!("<w:br w:type='{kind}'/>"));
                    let following = match ending {
                        "next" => "<w:p><w:r><w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='22'/></w:rPr><w:t>Z</w:t></w:r></w:p>",
                        "table" => "<w:tbl><w:tr><w:tc><w:p><w:r><w:t>Z</w:t></w:r></w:p></w:tc></w:tr></w:tbl>",
                        _ => "",
                    };
                    let mut bytes = final_fact_input(32, &content, following, cell);
                    if ending == "section" {
                        bytes = package::splice_part(
                            &bytes,
                            "body.xml",
                            "</w:pPr>",
                            "<w:sectPr><w:type w:val='nextPage'/></w:sectPr></w:pPr>",
                        );
                        bytes = package::splice_part(
                            &bytes,
                            "body.xml",
                            "</w:body>",
                            "<w:p><w:r><w:t>Z</w:t></w:r></w:p></w:body>",
                        );
                    }
                    let restored = pattern == "A/" && ending == "next";
                    assert_final_numbered(
                        &bytes,
                        &[(
                            if restored { 0 } else { 644 },
                            644,
                            restored.then_some(1600),
                            restored,
                        )],
                    );
                    transformations += assert_numbered_transformations(
                        &bytes,
                        &[(
                            if restored { 0 } else { 644 },
                            644,
                            restored.then_some(1600),
                            restored,
                        )],
                        cell.then_some(if ending == "next" { 4448 } else { 2546 }),
                        None,
                    );
                    rows += 1;
                    if cell {
                        // 1902 body + 644 full ascent, plus a following 1902 line when present.
                        let expected = if ending == "next" { 4448 } else { 2546 };
                        let decoded = hwpforge::docx::decode_docx(&bytes).unwrap();
                        let hwpforge::core::RunContent::Table(t) =
                            &decoded.document.sections()[0].paragraphs[0].runs[0].content
                        else {
                            panic!("table");
                        };
                        assert_eq!(
                            t.rows[0].height.unwrap().as_i32(),
                            expected,
                            "{kind}/{pattern}/{ending}"
                        );
                        let out = convert_docx(&bytes).unwrap();
                        let section = xml::Element::parse(&package::section_xml(&out.bytes));
                        assert_eq!(
                            section.find("hp:cellSz").attr("height"),
                            Some(expected.to_string().as_str()),
                            "{kind}/{pattern}/{ending}"
                        );
                    }
                }
            }
        }
    }
    assert_eq!(rows, 192);
    // Different unused slots and both script orders share one measured face.
    for cell in [false, true] {
        for reverse in [false, true] {
            let first = "<w:r><w:rPr><w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='Cambria'/><w:sz w:val='22'/></w:rPr><w:t>한</w:t></w:r>";
            let second = "<w:r><w:rPr><w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='맑은 고딕'/><w:sz w:val='22'/></w:rPr><w:t>B</w:t></w:r>";
            let bytes = final_fact_input(25, "<w:t>A</w:t>", "", cell);
            let bytes = package::splice_part(
                &bytes,
                "body.xml",
                "w:ascii='맑은 고딕' w:hAnsi='맑은 고딕'",
                "w:ascii='Cambria' w:hAnsi='Cambria'",
            );
            let bytes = package::splice_part(
                &bytes,
                "numbering.xml",
                "w:ascii='맑은 고딕' w:hAnsi='맑은 고딕'",
                "w:ascii='Cambria' w:hAnsi='Cambria'",
            );
            let original = "<w:r><w:rPr><w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='맑은 고딕'/><w:sz w:val='22'/></w:rPr><w:t>A</w:t></w:r>";
            let content =
                if reverse { format!("{second}{first}") } else { format!("{first}{second}") };
            let bytes = package::splice_part(&bytes, "body.xml", original, &content);
            assert_final_numbered(&bytes, &[(333, 333, Some(1250), false)]);
            if cell {
                let out = convert_docx(&bytes).unwrap();
                let section = xml::Element::parse(&package::section_xml(&out.bytes));
                // Independent 1100*(1946+455)/2048 + 500*1946/2048.
                assert_eq!(section.find("hp:cellSz").attr("height"), Some("1765"));
            }
            transformations += assert_numbered_transformations(
                &bytes,
                &[(333, 333, Some(1250), false)],
                cell.then_some(1765),
                None,
            );
            rows += 1;
        }
    }
    assert_eq!(rows, 196);
    // A larger empty-line supplier is not part of the later text's identity.
    // Its ascent equals the marker, even with an independently smaller end.
    for cell in [false, true] {
        let content = "<w:br/></w:r><w:r><w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='22'/></w:rPr><w:t>B</w:t>";
        let bytes = final_fact_input(25, content, "", cell);
        let bytes = package::splice_part(&bytes, "body.xml", "</w:pPr><w:r><w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='22'/>", "</w:pPr><w:r><w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='32'/>");
        assert_final_numbered(&bytes, &[(0, 0, Some(1250), false)]);
        // Independent 16pt supplier 2767 + 11pt text 1902, with zero marker delta.
        transformations += assert_numbered_transformations(
            &bytes,
            &[(0, 0, Some(1250), false)],
            cell.then_some(4669),
            None,
        );
        rows += 1;
    }
    assert_eq!(rows, 198);
    assert_eq!(transformations, rows * 4);
    eprintln!(
        "number properties: {rows} base rows, {transformations} transformed rows in {:?}",
        started.elapsed()
    );
}

fn assert_numbered_boundary(bytes: &[u8], total: i32, replaced: bool, minimum: Option<i32>) {
    assert_eq!(numbered_replacement_eligibility(bytes), [replaced]);
    assert_final_numbered(bytes, &[(333, total, Some(1250), replaced)]);
    if let Some(minimum) = minimum {
        let decoded = hwpforge::docx::decode_docx(bytes).unwrap();
        let hwpforge::core::RunContent::Table(table) =
            &decoded.document.sections()[0].paragraphs[0].runs[0].content
        else {
            panic!("table")
        };
        assert_eq!(table.rows[0].height.unwrap().as_i32(), minimum);
        let output = convert_docx(bytes).unwrap();
        let section = xml::Element::parse(&package::section_xml(&output.bytes));
        assert_eq!(section.find("hp:cellSz").attr("height"), Some(minimum.to_string().as_str()));
    }
}

// 이것을 실패시키는 것: 탭을 선택 집합으로 취급하거나 미확인 문자의 일곱 글꼴 칸 조건 생략.
#[test]
fn numbered_body_uses_placed_symbols_and_preserves_unresolved_slot_guards() {
    for cell in [false, true] {
        for (content, minimum) in [("<w:t>A–B</w:t>", 1765), ("<w:tab/><w:br/><w:t>B</w:t>", 3055)]
        {
            for (east, total, replaced) in [("Cambria", 355, true), ("맑은 고딕", 333, false)] {
                let mut bytes = final_fact_input(25, content, "", cell);
                for part in ["body.xml", "numbering.xml"] {
                    bytes = package::splice_part(&bytes, part, "맑은 고딕", "Cambria");
                }
                bytes = package::splice_part(
                    &bytes,
                    "body.xml",
                    "w:eastAsia='Cambria'",
                    &format!("w:eastAsia='{east}'"),
                );
                for unresolved in [false, true] {
                    if unresolved && (content != "<w:t>A–B</w:t>" || east != "맑은 고딕") {
                        continue;
                    }
                    // cs 강제와 서로 다른 sz/szCs는 en dash의 요청 가족을 미확인으로 남긴다.
                    // 이것을 실패시키는 것: 미확인 효과를 hAnsi 요청으로 확정하거나 일곱 칸 가드를 생략해 333을 보정.
                    let bytes = if unresolved {
                        package::splice_part(
                            &bytes,
                            "body.xml",
                            "<w:sz w:val='22'/>",
                            "<w:sz w:val='22'/><w:cs/><w:szCs w:val='24'/>",
                        )
                    } else {
                        bytes.clone()
                    };
                    // 이것을 실패시키는 것: 적용된 Cambria en dash의 자격을 버려 474를 333으로 복원.
                    let total = if content == "<w:t>A–B</w:t>" && east == "맑은 고딕" && !unresolved
                    {
                        474
                    } else {
                        total
                    };
                    if total == 474 {
                        // 이것을 실패시키는 것: 간격을 보정한 뒤 원본 끝 표시를 출력해 1100을 1250으로 복원.
                        assert_final_numbered(&bytes, &[(333, 474, Some(1250), true)]);
                        if cell {
                            let decoded = hwpforge::docx::decode_docx(&bytes).unwrap();
                            let hwpforge::core::RunContent::Table(table) =
                                &decoded.document.sections()[0].paragraphs[0].runs[0].content
                            else {
                                panic!("table")
                            };
                            assert_eq!(table.rows[0].height.unwrap().as_i32(), minimum);
                            let output = convert_docx(&bytes).unwrap();
                            let section = xml::Element::parse(&package::section_xml(&output.bytes));
                            assert_eq!(section.find("hp:cellSz").attr("height"), Some("1765"));
                        }
                    } else {
                        assert_numbered_boundary(&bytes, total, replaced, cell.then_some(minimum));
                    }
                    if unresolved {
                        let decoded = hwpforge::docx::decode_docx(&bytes).unwrap();
                        let mut bodies = 0;
                        for section in decoded.document.sections() {
                            section.for_each_paragraph(|p| {
                                for run in &p.runs {
                                    if run.content.as_text().is_some_and(|text| text.contains('–'))
                                    {
                                        bodies += 1;
                                        let shape =
                                            &decoded.registry.char_shapes[run.char_shape_id.get()];
                                        assert!(!shape.font_ranges.iter().any(|range| {
                                            range.start() <= 0x2013 && 0x2013 <= range.end()
                                        }));
                                    }
                                }
                            });
                        }
                        assert_eq!(bodies, 1);
                    }
                    if replaced {
                        assert_numbered_transformations(
                            &bytes,
                            &[(333, 355, Some(1250), true)],
                            cell.then_some(minimum),
                            None,
                        );
                    }
                }
            }
        }
    }
}

// 이것을 실패시키는 것: 끝 표시 호환성에서 Latin만 비교하거나 run 순서에 무조건 불변을 단언.
#[test]
fn numbered_tail_compatibility_bounds_spacing_invariance() {
    for cell in [false, true] {
        for (reverse, east, total, replaced) in [
            (false, "맑은 고딕", 474, true),
            (true, "맑은 고딕", 333, false),
            (false, "Unmeasured Test Face", 333, false),
        ] {
            let mut bytes = final_fact_input(25, "<w:t>A</w:t>", "", cell);
            for part in ["body.xml", "numbering.xml"] {
                bytes = package::splice_part(&bytes, part, "맑은 고딕", "Cambria");
            }
            let original = "<w:r><w:rPr><w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='Cambria'/><w:sz w:val='22'/></w:rPr><w:t>A</w:t></w:r>";
            let second = format!("<w:r><w:rPr><w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='{east}'/><w:sz w:val='22'/></w:rPr><w:t>B</w:t></w:r>");
            let body =
                if reverse { format!("{second}{original}") } else { format!("{original}{second}") };
            bytes = package::splice_part(&bytes, "body.xml", original, &body);
            // The end keeps B's original slots even when B moves or changes.
            bytes = package::splice_part(
                &bytes,
                "body.xml",
                "w:eastAsia='Cambria'/><w:sz w:val='25'",
                "w:eastAsia='맑은 고딕'/><w:sz w:val='25'",
            );
            assert_numbered_boundary(&bytes, total, replaced, cell.then_some(1765));
            if replaced {
                assert_numbered_transformations(
                    &bytes,
                    &[(333, 474, Some(1250), true)],
                    cell.then_some(1765),
                    None,
                );
            }
        }
    }
}

// 이것을 실패시키는 것: 원래 240 경계를 출력 정수로 검사하거나 rise에서 끝/표지 min을 버림.
#[test]
fn numbered_percentages_and_end_sizes_use_independent_literals() {
    for (line, mark, share, total, replaced) in [
        (239, 32, 0, 0, false),
        (240, 32, 0, 644, true),
        (241, 32, 0, 644, true),
        (239, 28, 265, 265, false),
        (240, 28, 258, 644, true),
        (241, 28, 258, 644, true),
        (240, 18, 644, 644, false),
        (240, 22, 644, 644, false),
        (240, 40, 0, 644, true),
    ] {
        let bytes = final_fact_input(mark, "<w:t>A</w:t>", "", false);
        let bytes =
            package::splice_part(&bytes, "body.xml", "w:line='240'", &format!("w:line='{line}'"));
        assert_final_numbered(&bytes, &[(share, total, Some(mark as i32 * 50), replaced)]);
    }
    for (font, total) in [("Cambria", 285), ("Calibri", 286), ("Malgun Gothic", 386)] {
        for mark in [18, 22, 28, 40] {
            let bytes = final_fact_input(mark, "<w:t>A</w:t>", "", false);
            let bytes = package::splice_part(&bytes, "body.xml", "맑은 고딕", font);
            let bytes = package::splice_part(&bytes, "numbering.xml", "맑은 고딕", font);
            let bytes = package::splice_part(
                &bytes,
                "numbering.xml",
                "<w:sz w:val='32'/>",
                "<w:sz w:val='28'/>",
            );
            assert_final_numbered(
                &bytes,
                &[(if mark > 22 { 0 } else { total }, total, Some(mark as i32 * 50), mark > 22)],
            );
        }
    }
    for (font, line, expected) in [
        ("Cambria", 275, 354),
        ("Cambria", 276, 354),
        ("Calibri", 240, 477),
        ("Malgun Gothic", 240, 644),
    ] {
        let bytes = final_fact_input(32, "<w:t>A</w:t><w:br/><w:t>B</w:t>", "", false);
        let bytes = package::splice_part(&bytes, "body.xml", "맑은 고딕", font);
        let bytes = package::splice_part(&bytes, "numbering.xml", "맑은 고딕", font);
        let bytes =
            package::splice_part(&bytes, "body.xml", "w:line='240'", &format!("w:line='{line}'"));
        // XML text omits the line-break element; compare the two text runs separately below.
        let d = hwpforge::docx::decode_docx(&bytes).unwrap();
        let p = &d.document.sections()[0].paragraphs[0];
        assert_eq!(d.registry.para_shapes[p.para_shape_id.get()].space_before.as_i32(), 0);
        let out = convert_docx(&bytes).unwrap();
        let h = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
        let s = xml::Element::parse(&package::section_xml(&out.bytes));
        let shape = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|v| v.attr("id") == s.descendants("hp:p")[0].attr("paraPrIDRef"))
            .unwrap();
        for (branch, value) in [("hp:case", expected), ("hp:default", expected * 2)] {
            assert_eq!(
                shape
                    .child("hp:switch")
                    .child(branch)
                    .child("hh:margin")
                    .child("hc:prev")
                    .attr("value"),
                Some(value.to_string().as_str())
            );
        }
    }
}

// 이것을 실패시키는 것: 없어진 끝 표시를 스타일로 발명, 번호 상속/쪽 첫머리/contextual 정리가 몫을 삭제.
#[test]
fn numbered_spacing_preserves_source_boundaries_and_default_fonts() {
    let base = final_fact_input(32, "<w:t>A</w:t>", "", false);
    let page = package::splice_part(
        &base,
        "body.xml",
        "<w:spacing w:line='240'/>",
        "<w:pageBreakBefore/><w:spacing w:line='240' w:before='120'/>",
    );
    assert_final_numbered(&page, &[(0, 644, Some(1600), true)]);
    let before = package::splice_part(
        &base,
        "body.xml",
        "<w:spacing w:line='240'/>",
        "<w:spacing w:line='240' w:before='120'/>",
    );
    // Core space_before includes source 120 twips = 600 HWPUNIT plus share 0.
    assert_final_numbered(&before, &[(600, 1244, Some(1600), true)]);
    let source = package::part(&base, "body.xml");
    let paragraph = source.split("<w:body>").nth(1).unwrap().split("</w:body>").next().unwrap();
    let contextual = paragraph.replace(
        "<w:spacing w:line='240'/>",
        "<w:contextualSpacing/><w:spacing w:line='240' w:after='120'/>",
    );
    let triple = package::splice_part(&base, "body.xml", paragraph, &contextual.repeat(3));
    assert_final_numbered(&triple, &[(0, 644, Some(1600), true); 3]);
    // Source defaults are inherited before run resolution; omitting direct run fonts is not
    // a separate raw-versus-registered font path.
    let mark11 = final_fact_input(22, "<w:t>A</w:t>", "", false);
    let defs = package::part(&mark11, "numbering.xml");
    let document = package::part(&mark11, "body.xml");
    let body = document.split("<w:body>").nth(1).unwrap().split("</w:body>").next().unwrap();
    let body = body
        .replace("<w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/>", "");
    let defaults = docx::package_with_defaults(&body, "<Relationship Id='numbering' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering' Target='numbering.xml'/>");
    let defaults = package::splice_part(&defaults, "styles.xml", "함초롬바탕", "맑은 고딕");
    // Reuse the numbering package transport, replacing its body with the defaulted one below.
    let mut input = zip::ZipArchive::new(std::io::Cursor::new(defaults)).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    use std::io::{Read, Write};
    for i in 0..input.len() {
        let mut f = input.by_index(i).unwrap();
        let mut text = String::new();
        f.read_to_string(&mut text).unwrap();
        if f.name().unwrap() == "[Content_Types].xml" {
            text = text.replace("</Types>", "<Override PartName='/numbering.xml' ContentType='application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml'/></Types>");
        }
        writer.start_file(f.name().unwrap(), zip::write::SimpleFileOptions::default()).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.start_file("numbering.xml", zip::write::SimpleFileOptions::default()).unwrap();
    writer.write_all(defs.replace("w:val='32'", "w:val='28'").as_bytes()).unwrap();
    let input = writer.finish().unwrap().into_inner();
    let decoded = hwpforge::docx::decode_docx(&input).unwrap();
    let p = &decoded.document.sections()[0].paragraphs[0];
    assert_eq!(
        decoded.registry.char_shapes[p.runs[0].char_shape_id.get()].font_latin.as_deref(),
        Some("맑은 고딕")
    );
    assert_final_numbered(&input, &[(386, 386, Some(1100), false)]);
    // An absent end mark is not the 14pt style: body 11pt and marker 16pt give 644.
    let no_mark = package::splice_part(
        &input,
        "body.xml",
        "<w:rPr><w:sz w:val='22'/></w:rPr></w:pPr>",
        "</w:pPr>",
    );
    let no_mark =
        package::splice_part(&no_mark, "styles.xml", "<w:sz w:val='20'/>", "<w:sz w:val='28'/>");
    let no_mark =
        package::splice_part(&no_mark, "numbering.xml", "<w:sz w:val='28'/>", "<w:sz w:val='32'/>");
    assert_final_numbered(&no_mark, &[(644, 644, None, false)]);
}

// 이것을 실패시키는 것: 비후보를 새 번호 식으로 보내기, 칸 높이와 경고 순서를 변경.
#[test]
fn excluded_numbered_and_bulleted_cells_keep_height_and_warning_order() {
    for (format, text, spacing, expected_before, expected_height) in [
        ("bullet", "•", "", 665, 2567),
        ("decimal", "%1.", " w:lineRule='exact'", 0, 1200),
        ("upperRoman", "%1.", "", 665, 2567),
    ] {
        let bytes = final_fact_input(22, "<w:t>A</w:t>", "", true);
        let bytes = package::splice_part(
            &bytes,
            "numbering.xml",
            "w:val='decimal'",
            &format!("w:val='{format}'"),
        );
        let bytes = package::splice_part(
            &bytes,
            "numbering.xml",
            "w:val='%1.'",
            &format!("w:val='{text}'"),
        );
        let bytes = package::splice_part(
            &bytes,
            "body.xml",
            "w:line='240'",
            &format!("w:line='240'{spacing}"),
        );
        let d = hwpforge::docx::decode_docx(&bytes).unwrap();
        let hwpforge::core::RunContent::Table(t) =
            &d.document.sections()[0].paragraphs[0].runs[0].content
        else {
            panic!("table");
        };
        let p = &t.rows[0].cells[0].paragraphs[0];
        assert_eq!(
            d.registry.para_shapes[p.para_shape_id.get()].space_before.as_i32(),
            expected_before
        );
        assert_eq!(t.rows[0].height.unwrap().as_i32(), expected_height);
        assert_eq!(
            d.warnings.iter().map(|w| (w.loss(), w.action(), w.count())).collect::<Vec<_>>(),
            vec![
                ("paragraph_spacing", "use_fallback", 1),
                ("indentation", "use_fallback", 1),
                ("text_color", "use_fallback", 3),
                (
                    "list_marker_line_height",
                    if expected_before > 0 {
                        "approximate_space_before"
                    } else {
                        "retain_body_line_height"
                    },
                    1
                ),
                ("table_grid", "infer_grid", 1),
                ("line_spacing", "use_fallback", 1),
                ("font_size", "use_fallback", 1),
                ("font_family", "use_fallback", 1),
                ("page_size", "use_defaults", 1),
                ("page_margins", "use_defaults", 1),
                ("table_width", "fit_columns", 1),
                ("table_compatibility_mode", "retain_placement", 1),
            ]
        );
        let losses: Vec<_> = d
            .warnings
            .iter()
            .filter(|w| w.loss().starts_with("list_marker"))
            .map(|w| (w.loss(), w.action()))
            .collect();
        assert_eq!(
            losses.first(),
            Some(&(
                "list_marker_line_height",
                if expected_before > 0 {
                    "approximate_space_before"
                } else {
                    "retain_body_line_height"
                }
            ))
        );
    }
}

// 이것을 실패시키는 것: 뒤 글자 run이 이미 닫힌 첫 논리 줄 공급자를 덮어씀.
#[test]
fn numbered_first_empty_logical_line_keeps_break_run_ascent() {
    let content = "<w:br/></w:r><w:r><w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='22'/></w:rPr><w:t>B</w:t>";
    let bytes = final_fact_input(32, content, "", true);
    let bytes = package::splice_part(&bytes, "body.xml", "</w:pPr><w:r><w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='22'/>", "</w:pPr><w:r><w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='32'/>");
    let d = hwpforge::docx::decode_docx(&bytes).unwrap();
    let hwpforge::core::RunContent::Table(t) =
        &d.document.sections()[0].paragraphs[0].runs[0].content
    else {
        panic!("table");
    };
    let p = &t.rows[0].cells[0].paragraphs[0];
    assert_eq!(t.rows[0].height.unwrap().as_i32(), 4669); // 2767 + 1902, no ascent delta.
    assert_eq!(d.registry.char_shapes[p.runs[1].char_shape_id.get()].size.as_i32(), 1100);
    assert_eq!(d.registry.char_shapes[p.runs[0].char_shape_id.get()].size.as_i32(), 1600);
    assert_eq!(d.registry.para_shapes[p.para_shape_id.get()].space_before.as_i32(), 0);
    let out = convert_docx(&bytes).unwrap();
    let h = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
    let section = xml::Element::parse(&package::section_xml(&out.bytes));
    let wire = section.find("hp:tc").descendants("hp:p")[0];
    let shape = h
        .descendants("hh:paraPr")
        .into_iter()
        .find(|s| s.attr("id") == wire.attr("paraPrIDRef"))
        .unwrap();
    for branch in ["hp:case", "hp:default"] {
        assert_eq!(
            shape
                .child("hp:switch")
                .child(branch)
                .child("hh:margin")
                .child("hc:prev")
                .attr("value"),
            Some("0")
        );
    }
}

// 이것을 실패시키는 것: 최종 Roman/복합 토큰/리터럴 정의에도 단순 번호 ascent 식 적용.
#[test]
fn numbered_final_definitions_preserve_roman_compound_and_literal_markers() {
    let face = "<w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/>";
    let defs = format!("<w:abstractNum w:abstractNumId='1'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='upperRoman'/><w:lvlText w:val='%1.'/><w:rPr>{face}<w:sz w:val='32'/></w:rPr></w:lvl><w:lvl w:ilvl='1'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.%2.'/><w:isLgl/><w:rPr>{face}<w:sz w:val='32'/></w:rPr></w:lvl></w:abstractNum><w:num w:numId='7'><w:abstractNumId w:val='1'/></w:num>");
    let paragraph = |level| {
        format!("<w:p><w:pPr><w:numPr><w:ilvl w:val='{level}'/><w:numId w:val='7'/></w:numPr><w:spacing w:line='360'/><w:rPr>{face}<w:sz w:val='28'/></w:rPr></w:pPr><w:r><w:rPr>{face}<w:sz w:val='22'/></w:rPr><w:t>A</w:t></w:r></w:p>")
    };
    let mut body: String = (0..16_384).map(|i| paragraph(1 - i % 2)).collect();
    body.push_str(&paragraph(1));
    body.push_str(&paragraph(0));
    let bytes = docx::package_with_numbering(&body, &defs);
    let d = hwpforge::docx::decode_docx(&bytes).unwrap();
    assert_eq!(d.registry.numberings.len(), 16_384);
    assert!(d.warnings.iter().any(|w| w.loss() == "list_numbering_budget"));
    for (index, expected_format, expected_text) in [
        (16_384, hwpforge::foundation::NumberFormatType::Digit, "^1.^2."),
        (16_385, hwpforge::foundation::NumberFormatType::RomanCapital, "^1."),
    ] {
        let p = &d.document.sections()[0].paragraphs[index];
        let shape = &d.registry.para_shapes[p.para_shape_id.get()];
        assert_eq!(shape.space_before.as_i32(), 399);
        let Some(hwpforge::core::ParagraphListRef::Number { numbering_id, level }) = shape.list
        else {
            panic!("number");
        };
        let head = &d.registry.numberings[numbering_id.get()].levels[usize::from(level)];
        assert_eq!(head.num_format, expected_format);
        assert_eq!(head.text, expected_text);
    }
    let out = convert_docx(&bytes).unwrap();
    let h = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
    let section = xml::Element::parse(&package::section_xml(&out.bytes));
    for p in section.descendants("hp:p").into_iter().skip(16_384) {
        let shape = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        for (branch, value) in [("hp:case", "399"), ("hp:default", "798")] {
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
        let end = p.children.iter().rev().find(|r| r.name == "hp:run").unwrap();
        assert_eq!(
            h.descendants("hh:charPr")
                .into_iter()
                .find(|c| c.attr("id") == end.attr("charPrIDRef"))
                .unwrap()
                .attr("height"),
            Some("1400")
        );
    }
    let base = final_fact_input(28, "<w:t>A</w:t>", "", false);
    let zero =
        package::splice_part(&base, "numbering.xml", "w:start w:val='1'", "w:start w:val='0'");
    let zero = package::splice_part(&zero, "body.xml", "w:line='240'", "w:line='360'");
    let d = hwpforge::docx::decode_docx(&zero).unwrap();
    let p = &d.document.sections()[0].paragraphs[0];
    let shape = &d.registry.para_shapes[p.para_shape_id.get()];
    let Some(hwpforge::core::ParagraphListRef::Number { numbering_id, level }) = shape.list else {
        panic!("number");
    };
    assert_eq!(d.registry.numberings[numbering_id.get()].levels[usize::from(level)].text, "0.");
    check_input(&zero, ["399", "798"], Some("approximate_space_before"));
    let legal =
        package::splice_part(&base, "numbering.xml", "w:val='decimal'", "w:val='upperRoman'");
    let legal = package::splice_part(
        &legal,
        "numbering.xml",
        "<w:lvlText w:val='%1.'/>",
        "<w:lvlText w:val='%1.'/><w:isLgl/>",
    );
    assert_final_numbered(&legal, &[(258, 644, Some(1400), true)]);
}

// 이것을 실패시키는 것: 여러 소유 몫 누락/중복, 칸 max 뒤 가산 또는 중첩 표 몫을 바깥 칸에 합산.
#[test]
fn numbered_cell_minima_respect_competing_cells_merges_and_nested_tables() {
    let base = final_fact_input(32, "<w:t>A</w:t>", "", true);
    let doc = package::part(&base, "body.xml");
    let p = doc.split("<w:tc>").nth(1).unwrap().split("</w:tc>").next().unwrap();
    let plain = p.replace("<w:numPr><w:numId w:val='7'/></w:numPr>", "");
    // Two numbered paragraphs: 2*(1902+644); competing unnumbered cell: 2*1902.
    for (xml, expected) in [
        (format!("<w:tr><w:tc>{p}{p}</w:tc><w:tc>{plain}{plain}</w:tc></w:tr>"),5092),
        (format!("<w:tr><w:trPr><w:trHeight w:val='600' w:hRule='atLeast'/></w:trPr><w:tc>{p}</w:tc><w:tc>{plain}{plain}</w:tc></w:tr>"),3804),
        (format!("<w:tr><w:trPr><w:trHeight w:val='600' w:hRule='exact'/></w:trPr><w:tc>{p}</w:tc></w:tr>"),3000),
    ] {
        let bytes=package::splice_part(&base,"body.xml",&format!("<w:tr><w:tc>{p}</w:tc></w:tr>"),&xml);
        let d=hwpforge::docx::decode_docx(&bytes).unwrap();
        let hwpforge::core::RunContent::Table(t)=&d.document.sections()[0].paragraphs[0].runs[0].content else {panic!("table")};
        assert_eq!(t.rows[0].height.unwrap().as_i32(),expected);
    }
    let nested=package::splice_part(&base,"body.xml","</w:tc>",&format!("<w:tbl><w:tblPr><w:tblCellMar><w:top w:w='0'/><w:bottom w:w='0'/></w:tblCellMar></w:tblPr><w:tr><w:tc>{p}</w:tc></w:tr></w:tbl></w:tc>"));
    let d = hwpforge::docx::decode_docx(&nested).unwrap();
    let hwpforge::core::RunContent::Table(t) =
        &d.document.sections()[0].paragraphs[0].runs[0].content
    else {
        panic!("table")
    };
    assert_eq!(t.rows[0].height.unwrap().as_i32(), 2546);
    let inner = t.rows[0].cells[0]
        .paragraphs
        .iter()
        .flat_map(|p| &p.runs)
        .find_map(|r| {
            if let hwpforge::core::RunContent::Table(t) = &r.content {
                Some(t)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(inner.rows[0].height.unwrap().as_i32(), 2546);
    let merged=package::splice_part(&base,"body.xml",&format!("<w:tr><w:tc>{p}</w:tc></w:tr>"),&format!("<w:tr><w:tc><w:tcPr><w:vMerge w:val='restart'/></w:tcPr>{p}</w:tc></w:tr><w:tr><w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc></w:tr>"));
    let d = hwpforge::docx::decode_docx(&merged).unwrap();
    let hwpforge::core::RunContent::Table(t) =
        &d.document.sections()[0].paragraphs[0].runs[0].content
    else {
        panic!("table")
    };
    assert_eq!(t.rows[0].cells[0].row_span, 2);
    assert_eq!(t.rows[0].cells[0].height.unwrap().as_i32(), 2546);
}

// 이것을 실패시키는 것: 240 미만/atLeast를 새 식에 포함, 혼합 크기 허용, 수치 표 밖 글꼴 포함.
#[test]
fn excluded_numbered_body_preserves_raw_height() {
    // 300*2724/2048*(200/240) = 332.51953125 -> 333.
    check(
        28,
        "맑은 고딕",
        "<w:spacing w:line='200'/>",
        ["333", "666"],
        Some("approximate_space_before"),
    );
    check(
        28,
        "맑은 고딕",
        "<w:spacing w:line='320' w:lineRule='atLeast'/>",
        ["262", "524"],
        Some("approximate_space_before"),
    );
    // The retained raw Batang line-height difference is 300*(879+145)/1024 = 300.
    check(
        28,
        "바탕",
        "<w:spacing w:line='240'/>",
        ["300", "600"],
        Some("approximate_space_before"),
    );
    let bytes = input(28, "맑은 고딕", "<w:spacing w:line='240'/>", &[22]);
    let bytes = package::splice_part(&bytes,"body.xml","<w:t>본문 body</w:t>","<w:t>A</w:t></w:r><w:r><w:rPr><w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='24'/></w:rPr><w:t>B</w:t>");
    // Mixed body sizes remain on raw end/marker heights: 300*2724/2048 -> 399.
    check_input(&bytes, ["399", "798"], Some("approximate_space_before"));
}

// 이것을 실패시키는 것: 칸 높이의 보수적 확장을 번호 본문 ascent로 사용.
#[test]
fn numbered_omitted_object_keeps_natural_ascent_and_conservative_cell_height() {
    for omitted in [false, true] {
        for cell in [false, true] {
            let content =
                if omitted { "<w:drawing/><w:br/><w:t>B</w:t>" } else { "<w:br/><w:t>B</w:t>" };
            let bytes = final_fact_input(25, content, "", cell);
            let bytes = package::splice_part(&bytes, "body.xml", "맑은 고딕", "Cambria");
            let bytes = package::splice_part(&bytes, "numbering.xml", "맑은 고딕", "Cambria");
            assert_final_numbered(&bytes, &[(333, 370, Some(1250), true)]);
            let decoded = hwpforge::docx::decode_docx(&bytes).unwrap();
            let p = if cell {
                let hwpforge::core::RunContent::Table(t) =
                    &decoded.document.sections()[0].paragraphs[0].runs[0].content
                else {
                    panic!("table")
                };
                let expected = if omitted { 3441 } else { 3055 };
                assert_eq!(t.rows[0].height.unwrap().as_i32(), expected);
                let out = convert_docx(&bytes).unwrap();
                let section = xml::Element::parse(&package::section_xml(&out.bytes));
                assert_eq!(
                    section.find("hp:cellSz").attr("height"),
                    Some(expected.to_string().as_str())
                );
                &t.rows[0].cells[0].paragraphs[0]
            } else {
                &decoded.document.sections()[0].paragraphs[0]
            };
            assert_eq!(
                p.runs.iter().filter_map(|r| r.content.as_text()).collect::<String>(),
                "\nB"
            );
        }
    }
}

// 이것을 실패시키는 것: 글자 없는 최종 번호 조각의 기존 높이 식 보류 제거.
#[test]
fn textless_numbered_fragment_retains_whole_height_difference() {
    let bytes = final_fact_input(22, "<w:br w:type='page'/><w:t>B</w:t>", "", false);
    let decoded = hwpforge::docx::decode_docx(&bytes).unwrap();
    let p = &decoded.document.sections()[0].paragraphs[0];
    assert_eq!(p.runs[0].content.as_text(), Some(""));
    assert_eq!(decoded.registry.char_shapes[p.runs[0].char_shape_id.get()].size.as_i32(), 1100);
    assert_eq!(decoded.registry.para_shapes[p.para_shape_id.get()].space_before.as_i32(), 665);
    check_input(&bytes, ["665", "1330"], Some("approximate_space_before"));
}

// 이것을 실패시키는 것: offset만의 투영에서 명목 폭을 글자 높이로 덮어쓰기.
#[test]
fn offset_marker_preserves_right_aligned_nominal_width_and_margins() {
    // Anchor 1800, continuation 3600, slot 1800. Three/one half-cell heads
    // have nominal widths 1650/550, hence widthAdjust 150/1250 and margin 0.
    // Continuation equals anchor + slot, so autoIndent supplies the hanging text.
    for (text, width) in [("(%1)", "150"), ("%1", "1250")] {
        for (line, vertical, offset) in [(240, "BASELINE", "0"), (276, "BOTTOM", "-20")] {
            let bytes = input(22, "Cambria", &format!("<w:spacing w:line='{line}'/>"), &[22]);
            let bytes = package::splice_part(&bytes, "body.xml", "본문 body", "ASCII body");
            let bytes = package::splice_part(
                &bytes,
                "numbering.xml",
                "w:val='%1.'",
                &format!("w:val='{text}'"),
            );
            let bytes = package::splice_part(
                &bytes,
                "numbering.xml",
                "<w:pPr>",
                "<w:lvlJc w:val='right'/><w:pPr>",
            );
            let out = convert_docx(&bytes).unwrap();
            let header = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
            let section = xml::Element::parse(&package::section_xml(&out.bytes));
            let paragraph = section.descendants("hp:p")[0];
            let para = header
                .descendants("hh:paraPr")
                .into_iter()
                .find(|p| p.attr("id") == paragraph.attr("paraPrIDRef"))
                .unwrap();
            assert_eq!(para.child("hh:align").attr("vertical"), Some(vertical));
            for branch in ["hp:case", "hp:default"] {
                let margin = para.child("hp:switch").child(branch).child("hh:margin");
                assert_eq!(margin.child("hc:left").attr("value"), Some("0"));
                assert_eq!(margin.child("hc:intent").attr("value"), Some("0"));
            }
            let numbering = header
                .descendants("hh:numbering")
                .into_iter()
                .find(|n| n.attr("id") == para.child("hh:heading").attr("idRef"))
                .unwrap();
            let head = numbering
                .descendants("hh:paraHead")
                .into_iter()
                .find(|h| h.attr("level") == Some("1"))
                .unwrap();
            assert_eq!(head.attr("align"), Some("RIGHT"));
            assert_eq!(head.attr("autoIndent"), Some("1"));
            assert_eq!(head.attr("widthAdjust"), Some(width));
            let marker = header
                .descendants("hh:charPr")
                .into_iter()
                .find(|c| c.attr("id") == head.attr("charPrIDRef"))
                .unwrap();
            assert_eq!(marker.attr("height"), Some("1100"));
            for language in ["hangul", "latin", "hanja", "japanese", "other", "symbol", "user"] {
                assert_eq!(marker.child("hh:offset").attr(language), Some(offset));
            }
        }
    }
}

// 이것을 실패시키는 것: 승인된 알파벳에도 미사용 칸 검사를 항상 적용하거나 q 후보를 ASCII로 제한.
#[test]
fn latin_number_ignores_unused_font_slots() {
    for east in ["Cambria", "Unused East"] {
        let props = format!("<w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='{east}'/>");
        let numbering = "<w:abstractNum w:abstractNumId='0'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/><w:lvlJc w:val='left'/><w:pPr><w:ind w:left='720' w:hanging='360'/></w:pPr></w:lvl></w:abstractNum><w:num w:numId='1'><w:abstractNumId w:val='0'/></w:num>";
        let body = format!("<w:p><w:pPr><w:numPr><w:ilvl w:val='0'/><w:numId w:val='1'/></w:numPr><w:spacing w:before='0' w:line='240' w:lineRule='auto'/><w:rPr>{props}<w:sz w:val='32'/></w:rPr></w:pPr><w:r><w:rPr>{props}<w:sz w:val='22'/></w:rPr><w:t>Refé</w:t></w:r></w:p>");
        let source = docx::package_with_numbering(&body, numbering);
        let imported = hwpforge::docx::decode_docx(&source).unwrap();
        let registry = imported.registry.clone();
        let out = convert_docx(&source).unwrap();
        let h = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
        let s = xml::Element::parse(&package::section_xml(&out.bytes));
        let p = s.child("hp:p");
        let shape = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|n| n.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        assert_eq!(shape.child("hh:align").attr("vertical"), Some("BASELINE"));
        for (branch, before) in [("hp:case", "474"), ("hp:default", "948")] {
            let b = shape.child("hp:switch").child(branch);
            assert_eq!(b.child("hh:lineSpacing").attr("type"), Some("PERCENT"));
            assert_eq!(b.child("hh:lineSpacing").attr("value"), Some("87"));
            assert_eq!(b.child("hh:margin").child("hc:prev").attr("value"), Some(before));
        }
        let number = h
            .descendants("hh:numbering")
            .into_iter()
            .find(|n| n.attr("id") == shape.child("hh:heading").attr("idRef"))
            .unwrap();
        let head = number
            .descendants("hh:paraHead")
            .into_iter()
            .find(|n| n.attr("level") == Some("1"))
            .unwrap();
        assert_eq!(head.attr("widthAdjust"), Some("330"));
        let marker = h
            .descendants("hh:charPr")
            .into_iter()
            .find(|n| n.attr("id") == head.attr("charPrIDRef"))
            .unwrap();
        assert_eq!(marker.attr("height"), Some("1470"));
        assert_eq!(marker.child("hh:relSz").attr("latin"), Some("109"));
        assert_eq!(marker.child("hh:offset").attr("latin"), Some("0"));
        let end = h
            .descendants("hh:charPr")
            .into_iter()
            .find(|n| n.attr("id") == p.children.last().unwrap().attr("charPrIDRef"))
            .unwrap();
        assert_eq!(end.attr("height"), Some("1100"));
        assert_eq!(
            out.warnings.iter().filter(|w| w.info().code == "PARAGRAPH_END_MARK_REPLACED").count(),
            1
        );
        assert_eq!(registry, imported.registry);
    }
}
