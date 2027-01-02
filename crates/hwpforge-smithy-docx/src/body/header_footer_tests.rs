use super::tests::{package, W};
use crate::{decode_docx, DocxDecoded};
use hwpforge_core::{HeaderFooter, RunContent};
use hwpforge_foundation::ApplyPageType;
use hwpforge_foundation::VerticalAlign;

const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(super) fn part(root: &str, content: &str) -> String {
    format!("<w:{root} xmlns:w='{W}'>{content}</w:{root}>")
}
pub(super) fn reference(kind: &str, slot: &str, id: &str) -> String {
    format!("<w:{kind}Reference xmlns:r='{R}' w:type='{slot}' r:id='{id}'/>")
}
pub(super) fn section(properties: &str, last: bool) -> String {
    let layout = format!("<w:sectPr>{properties}</w:sectPr>");
    if last {
        layout
    } else {
        format!("<w:p><w:pPr>{layout}</w:pPr></w:p>")
    }
}
pub(super) fn loss(d: &DocxDecoded, name: &str) -> u64 {
    d.warnings.iter().filter(|w| w.loss() == name).map(|w| w.count()).sum()
}
pub(super) fn texts(h: &HeaderFooter) -> Vec<String> {
    h.paragraphs.iter().map(|p| p.text_content()).collect()
}
fn assert_empty(d: &DocxDecoded, h: &HeaderFooter) {
    assert_eq!(texts(h), [""]);
    assert_eq!(h.paragraphs[0].runs.len(), 1);
    assert_eq!(h.paragraphs[0].runs[0].content.as_text(), Some(""));
    assert!(h.paragraphs[0].para_shape_id.get() < d.registry.para_shapes.len());
    assert!(h.paragraphs[0].runs[0].char_shape_id.get() < d.registry.char_shapes.len());
}

// 이것을 실패시키는 것: 안전 검사 뒤 default 텍스트 폐기, 빈 해제 생략, 차단 상태 평탄화.
#[test]
fn defaults_inherit_and_empty_parts_or_missing_references_clear_each_section() {
    let h = part("hdr", "<w:p><w:r><w:t>기관A</w:t></w:r></w:p>");
    let f = part("ftr", "<w:p><w:r><w:t>보안B</w:t></w:r></w:p>");
    let empty = part("hdr", "");
    for id in ["r2", "missing"] {
        let body = format!(
            "{}{}{}{}",
            section(
                &(reference("header", "default", "r0") + &reference("footer", "default", "r1")),
                false
            ),
            section("", false),
            section(&reference("header", "default", id), false),
            section("", true)
        );
        let d = decode_docx(&package(
            &body,
            &[("header", "h.xml", &h), ("footer", "f.xml", &f), ("header", "empty.xml", &empty)],
        ))
        .unwrap();
        assert_eq!(d.document.sections().len(), 4);
        for s in &d.document.sections()[..2] {
            assert_eq!(texts(&s.headers[0]), ["기관A"]);
            assert_eq!(texts(&s.footers[0]), ["보안B"]);
            assert_eq!(s.headers[0].apply_page_type, ApplyPageType::Both);
            assert_eq!(s.headers[0].vert_align, VerticalAlign::Top);
            assert_eq!(s.footers[0].vert_align, VerticalAlign::Bottom);
            assert_eq!(s.headers[0].text_height.as_i32(), 0);
            assert!(s.headers[0].anchor_paragraph.is_none());
        }
        for s in &d.document.sections()[2..] {
            assert_empty(&d, &s.headers[0]);
        }
        assert_eq!(loss(&d, "header_footer_reference"), u64::from(id == "missing"));
        assert_eq!(loss(&d, "header") + loss(&d, "footer"), 0);
    }
    let d = decode_docx(&package(
        &(section(&reference("header", "default", "missing"), false) + &section("", true)),
        &[],
    ))
    .unwrap();
    assert!(d.document.sections().iter().all(|s| s.headers.is_empty() && s.footers.is_empty()));
    assert_eq!(loss(&d, "font_size"), 2);
    let warning = d.warnings.iter().find(|w| w.loss() == "header_footer_reference").unwrap();
    assert_eq!((warning.code(), warning.count()), ("DOCX_CONTENT_LOST", 1));
}

// 이것을 실패시키는 것: 부속 표 평탄화, 부속 그림 적재, 부속 sectPr로 본문 구역 추가.
#[test]
fn ancillary_objects_are_omitted_without_losing_surrounding_text() {
    let h = part("hdr", "<w:p><w:pPr><w:sectPr/></w:pPr><w:r><w:t>A</w:t><w:drawing/><w:pict/><w:t>B</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>숨김</w:t></w:r></w:p></w:tc></w:tr></w:tbl>");
    let d = decode_docx(&package(
        &section(&reference("header", "default", "r0"), true),
        &[("header", "h.xml", &h)],
    ))
    .unwrap();
    assert_eq!(d.document.sections().len(), 1);
    assert_eq!(texts(&d.document.sections()[0].headers[0]), ["AB"]);
    assert_eq!(loss(&d, "image_shape"), 2);
    assert_eq!(loss(&d, "header_footer_table"), 1);
    assert_eq!(loss(&d, "nested_section"), 1);
    assert!(d.image_store.is_empty());
    assert!(d.document.sections()[0].headers[0].paragraphs[0]
        .runs
        .iter()
        .all(|r| matches!(r.content, RunContent::Text(_))));
}

// 이것을 실패시키는 것: first/even 참조만으로 활성화, 슬롯 상속 삭제, titlePg 자체 상속.
#[test]
fn first_and_even_content_require_flags_and_inherit_raw_slots_only() {
    let a = part("hdr", "<w:p><w:r><w:t>A</w:t></w:r></w:p>");
    let x = part("hdr", "<w:p><w:r><w:t>X</w:t></w:r></w:p>");
    for (value, active, invalid) in [
        ("", true, false),
        ("1", true, false),
        ("true", true, false),
        ("on", true, false),
        ("0", false, false),
        ("false", false, false),
        ("off", false, false),
        ("oops", false, true),
    ] {
        for slot in ["first", "even"] {
            let flag = if slot == "first" { "titlePg" } else { "evenAndOddHeaders" };
            let flag = if value.is_empty() {
                format!("<w:{flag}/>")
            } else {
                format!("<w:{flag} w:val='{value}'/>")
            };
            let settings = part("settings", if slot == "even" { &flag } else { "" });
            let properties = reference("header", "default", "r0")
                + &reference("header", slot, "r1")
                + if slot == "first" { &flag } else { "" };
            let d = decode_docx(&package(
                &section(&properties, true),
                &[
                    ("header", "a.xml", &a),
                    ("header", "x.xml", &x),
                    ("settings", "settings.xml", &settings),
                ],
            ))
            .unwrap();
            assert_eq!(texts(&d.document.sections()[0].headers[0]), ["A"]);
            let layout_loss =
                if slot == "first" { "header_footer_first_page" } else { "header_footer_even_odd" };
            assert_eq!(loss(&d, layout_loss), u64::from(active), "{slot} {value}");
            assert_eq!(loss(&d, &format!("header_{slot}")), u64::from(active));
            assert_eq!(
                d.warnings
                    .iter()
                    .filter(|w| w.code() == "DOCX_UNSUPPORTED_VALUE")
                    .map(|w| w.count())
                    .sum::<u64>(),
                u64::from(invalid)
            );
        }
    }
    let body = section(
        &(reference("header", "default", "r0") + &reference("header", "first", "r1")),
        false,
    ) + &section("<w:titlePg/>", false)
        + &section("<w:titlePg/>", false)
        + &section("", true);
    let d =
        decode_docx(&package(&body, &[("header", "a.xml", &a), ("header", "x.xml", &x)])).unwrap();
    assert_eq!(loss(&d, "header_first"), 1);
    assert_eq!(loss(&d, "header_footer_first_page"), 2);
    for content in ["", "<w:p/>", "<w:p><w:r><w:t>A</w:t></w:r></w:p>"] {
        let same = part("hdr", content);
        let d = decode_docx(&package(
            &section(
                &(reference("header", "default", "r0")
                    + &reference("header", "first", "r0")
                    + "<w:titlePg/>"),
                true,
            ),
            &[("header", "same.xml", &same)],
        ))
        .unwrap();
        assert_eq!(loss(&d, "header_first"), 0);
        assert_eq!(loss(&d, "header_footer_first_page"), 1);
    }
    for flag in ["", "<w:titlePg/>"] {
        let d = decode_docx(&package(
            &section(&(reference("header", "first", "missing") + flag), true),
            &[],
        ))
        .unwrap();
        assert_eq!(loss(&d, "header_footer_reference"), u64::from(!flag.is_empty()));
    }
}

// 이것을 실패시키는 것: 플래그만 보고 경고, 미참조 part나 미해결 default를 유효 default로 셈.
#[test]
fn page_distinction_flags_without_references_do_not_report_layout_loss() {
    for (kind, root) in [("header", "hdr"), ("footer", "ftr")] {
        for slot in ["first", "even"] {
            let flag = if slot == "first" { "<w:titlePg/>" } else { "" };
            let settings =
                part("settings", if slot == "even" { "<w:evenAndOddHeaders/>" } else { "" });
            let unused = part(root, "<w:p><w:r><w:t>UNUSED</w:t></w:r></w:p>");
            for refs in [String::new(), reference(kind, "default", "missing")] {
                let body =
                    section(&(refs + flag), false) + &section(flag, false) + &section(flag, true);
                let d = decode_docx(&package(
                    &body,
                    &[(kind, "unused.xml", &unused), ("settings", "settings.xml", &settings)],
                ))
                .unwrap();
                assert_eq!(loss(&d, "header_footer_first_page"), 0, "{kind} {slot}");
                assert_eq!(loss(&d, "header_footer_even_odd"), 0, "{kind} {slot}");
                assert!(d
                    .document
                    .sections()
                    .iter()
                    .all(|s| s.headers.is_empty() && s.footers.is_empty()));
            }
        }
    }
}

// 이것을 실패시키는 것: default만 있으면 경고 생략, 이어받은 default 무시, 머리말이나 꼬리말만 검사.
// 이것을 실패시키는 것: 비활성 플래그에도 경고, 차단된 default를 다음 구역에서 다시 유효하게 셈.
#[test]
fn page_distinction_flags_with_only_defaults_report_each_affected_section() {
    for (kind, root) in [("header", "hdr"), ("footer", "ftr")] {
        for slot in ["first", "even"] {
            for active in [false, true] {
                let flag = if slot == "first" && active { "<w:titlePg/>" } else { "" };
                let settings = part(
                    "settings",
                    if slot == "even" && active { "<w:evenAndOddHeaders/>" } else { "" },
                );
                let content = part(root, "<w:p><w:r><w:t>DEFAULT</w:t></w:r></w:p>");
                let loss_name = if slot == "first" {
                    "header_footer_first_page"
                } else {
                    "header_footer_even_odd"
                };
                let single = decode_docx(&package(
                    &section(&(reference(kind, "default", "r0") + flag), true),
                    &[(kind, "default.xml", &content), ("settings", "settings.xml", &settings)],
                ))
                .unwrap();
                assert_eq!(loss(&single, loss_name), u64::from(active), "{kind} {slot}");
                let body = section(&(reference(kind, "default", "r0") + flag), false)
                    + &section(flag, false)
                    + &section(&(reference(kind, "default", "missing") + flag), false)
                    + &section(flag, true);
                let d = decode_docx(&package(
                    &body,
                    &[(kind, "default.xml", &content), ("settings", "settings.xml", &settings)],
                ))
                .unwrap();
                assert_eq!(loss(&d, loss_name), if active { 2 } else { 0 }, "{kind} {slot}");
                let warnings: Vec<_> =
                    d.warnings.iter().filter(|w| w.loss() == loss_name).collect();
                if active {
                    assert_eq!(warnings.len(), 1);
                    assert_eq!(warnings[0].count(), 2);
                    assert_eq!(warnings[0].location(), Some("sectPr#5"));
                }
            }
        }
    }
}

// 이것을 실패시키는 것: default가 있어야만 경고, 미해결 활성 슬롯 무시, 비활성 슬롯 상속 삭제.
#[test]
fn page_distinction_flags_with_only_special_references_report_inherited_slots() {
    for (kind, root) in [("header", "hdr"), ("footer", "ftr")] {
        for slot in ["first", "even"] {
            for id in ["r0", "missing"] {
                for active in [false, true] {
                    let flag = if slot == "first" && active { "<w:titlePg/>" } else { "" };
                    let settings = part(
                        "settings",
                        if slot == "even" && active { "<w:evenAndOddHeaders/>" } else { "" },
                    );
                    let content = part(root, "<w:p><w:r><w:t>SPECIAL</w:t></w:r></w:p>");
                    let loss_name = if slot == "first" {
                        "header_footer_first_page"
                    } else {
                        "header_footer_even_odd"
                    };
                    let single = decode_docx(&package(
                        &section(&(reference(kind, slot, id) + flag), true),
                        &[(kind, "special.xml", &content), ("settings", "settings.xml", &settings)],
                    ))
                    .unwrap();
                    assert_eq!(loss(&single, loss_name), u64::from(active), "{kind} {slot} {id}");
                    let body = section(&reference(kind, slot, id), false)
                        + &section(flag, false)
                        + &section(flag, true);
                    let d = decode_docx(&package(
                        &body,
                        &[(kind, "special.xml", &content), ("settings", "settings.xml", &settings)],
                    ))
                    .unwrap();
                    let expected = if !active {
                        0
                    } else if slot == "first" {
                        2
                    } else {
                        3
                    };
                    assert_eq!(loss(&d, loss_name), expected, "{kind} {slot} {id} {active}");
                    assert!(d
                        .document
                        .sections()
                        .iter()
                        .all(|s| s.headers.is_empty() && s.footers.is_empty()));
                }
            }
        }
    }
}

// 이것을 실패시키는 것: 비활성/제외 part 안전 검사 생략, 객체 안 필드 깊이/닫힘 검증 생략.
#[test]
fn excluded_ancillary_content_keeps_xml_revision_and_field_safety() {
    for content in [
        "<w:p><w:ins/></w:p>".to_owned(),
        "<w:tbl><w:tr><w:tc><w:p><w:r><w:fldChar w:fldCharType='begin'/></w:r></w:p></w:tc></w:tr></w:tbl>".into(),
        "<w:p><w:r><w:fldChar w:fldCharType='separate'/></w:r></w:p>".into(),
        "<w:p><w:r><w:fldChar w:fldCharType='end'/></w:r></w:p>".into(),
        "<w:p><w:fldSimple w:instr='PAGE'><w:r><w:fldChar w:fldCharType='end'/></w:r></w:fldSimple></w:p>".into(),
        format!("{}{}", "<w:smartTag>".repeat(130), "</w:smartTag>".repeat(130)),
        "<w:p><w:r><w:fldChar w:fldCharType='begin'/><w:fldChar w:fldCharType='separate'/><w:fldChar w:fldCharType='separate'/><w:fldChar w:fldCharType='end'/></w:r></w:p>".into(),
        format!("<w:p><w:r>{}</w:r></w:p>", "<w:fldChar w:fldCharType='begin'/>".repeat(129)),
    ] {
        for slot in ["default", "first"] {
            let error = decode_docx(&package(&section(&reference("header", slot, "r0"), true), &[("header", "h.xml", &part("hdr", &content))])).unwrap_err();
            assert!(error.to_string().contains("text/h.xml"), "{error}");
        }
    }
    let dtd = format!("<!DOCTYPE hdr [<!ENTITY x 'x'>]>{}", part("hdr", ""));
    assert!(decode_docx(&package("", &[("header", "h.xml", &dtd)])).is_err());
}

// 이것을 실패시키는 것: 첫 폭을 canonical에 저장, part 사이 spacing 이웃 공유, settings를 늦게 적용.
#[test]
fn ancillary_geometry_spacing_and_settings_use_shared_formatting_without_crossing_parts() {
    let content = "<w:p><w:pPr><w:spacing w:before='20' w:after='40'/><w:autoSpaceDE w:val='0'/><w:autoSpaceDN w:val='1'/><w:jc w:val='center'/><w:keepNext/></w:pPr><w:r><w:rPr><w:rFonts w:ascii='Calibri' w:eastAsia='굴림'/></w:rPr><w:t>A</w:t></w:r></w:p><w:p><w:pPr><w:spacing w:before='60' w:after='80'/></w:pPr><w:r><w:t>B</w:t><w:tab/><w:t xml:space='preserve'> C </w:t></w:r></w:p>";
    let h = part("hdr", content);
    let f = part("ftr", content);
    let settings = part("settings", "<w:compat><w:balanceSingleByteDoubleByteWidth/></w:compat>");
    let properties = reference("header", "default", "r0") + &reference("footer", "default", "r1")
        + "<w:pgSz w:w='12240' w:h='15840'/><w:pgMar w:top='1440' w:bottom='1440' w:left='1440' w:right='1440' w:header='720' w:footer='720' w:gutter='0'/>";
    let body = section(&properties, false) + &section("<w:pgSz w:w='15840' w:h='12240' w:orient='landscape'/><w:pgMar w:left='1440' w:right='1440'/>", true);
    let d = decode_docx(&package(
        &body,
        &[("header", "h.xml", &h), ("footer", "f.xml", &f), ("settings", "s.xml", &settings)],
    ))
    .unwrap();
    for (s, width) in d.document.sections().iter().zip([46800, 64800]) {
        for hf in s.headers.iter().chain(&s.footers) {
            assert_eq!(hf.text_width.as_i32(), width);
            assert_eq!(texts(hf), ["A", "B\t C "]);
            let p = &d.registry.para_shapes[hf.paragraphs[0].para_shape_id.get()];
            assert_eq!((p.space_before.as_i32(), p.space_after.as_i32()), (100, 300));
            assert_eq!(p.alignment, hwpforge_foundation::Alignment::Center);
            assert!(p.keep_with_next);
            let c = &d.registry.char_shapes[hf.paragraphs[0].runs[0].char_shape_id.get()];
            assert!(!c.use_font_space);
            assert_eq!(c.font_latin.as_deref(), Some("Calibri"));
            assert_eq!(c.font_east_asian.as_deref(), Some("굴림"));
        }
    }
}

// 이것을 실패시키는 것: 부속에서 Lists.observe/marker_layout 호출, 부속 경고를 복제 수로 집계.
#[test]
fn ancillary_numbering_keeps_paragraph_formatting_without_advancing_body_lists() {
    let numbering = part("numbering", "<w:abstractNum w:abstractNumId='0'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/><w:pPr><w:ind w:left='720' w:hanging='360'/></w:pPr></w:lvl></w:abstractNum><w:num w:numId='1'><w:abstractNumId w:val='0'/></w:num>");
    let styles = part("styles", "<w:style w:type='paragraph' w:styleId='list'><w:name w:val='List'/><w:pPr><w:numPr><w:numId w:val='1'/></w:numPr></w:pPr></w:style>");
    let numbered = "<w:p><w:pPr><w:pStyle w:val='list'/></w:pPr><w:r><w:t>N</w:t></w:r></w:p>";
    let plain =
        "<w:p><w:pPr><w:numPr><w:numId w:val='0'/></w:numPr></w:pPr><w:r><w:t>Z</w:t></w:r></w:p>";
    let h = part("hdr", &(numbered.to_owned() + numbered + plain));
    let body = numbered.to_owned()
        + &section(&reference("header", "default", "r0"), false)
        + numbered
        + &section("", true);
    let d = decode_docx(&package(
        &body,
        &[
            ("header", "h.xml", &h),
            ("numbering", "n.xml", &numbering),
            ("styles", "s.xml", &styles),
        ],
    ))
    .unwrap();
    let control = decode_docx(&package(
        &body.replace(&reference("header", "default", "r0"), ""),
        &[
            ("header", "h.xml", &h),
            ("numbering", "n.xml", &numbering),
            ("styles", "s.xml", &styles),
        ],
    ))
    .unwrap();
    assert_eq!(loss(&d, "header_footer_numbering"), 2);
    let warning = d.warnings.iter().find(|w| w.loss() == "header_footer_numbering").unwrap();
    assert_eq!(
        (warning.code(), warning.action(), warning.part()),
        ("DOCX_LIST_NUMBERING_LOST", "omit", Some("text/h.xml"))
    );
    assert_eq!(warning.location(), Some("p#2"));
    for (s, c) in d.document.sections().iter().zip(control.document.sections()) {
        assert_eq!(texts(&s.headers[0]), ["N", "N", "Z"]);
        assert!(s.headers[0].paragraphs[0].style_ref.is_some());
        for p in &s.headers[0].paragraphs {
            assert!(d.registry.para_shapes[p.para_shape_id.get()].list.is_none());
        }
        let hshape = &d.registry.para_shapes[s.headers[0].paragraphs[0].para_shape_id.get()];
        assert_eq!(hshape.indent_left.as_i32(), 3600);
        for (p, q) in s.paragraphs.iter().zip(&c.paragraphs) {
            assert_eq!(p.text_content(), q.text_content());
            assert_eq!(
                d.registry.para_shapes[p.para_shape_id.get()].list,
                control.registry.para_shapes[q.para_shape_id.get()].list
            );
        }
    }
}

// 이것을 실패시키는 것: 구역 복제마다 출력 예산 초기화, run/텍스트 예산에서 부속 제외.
#[test]
fn ancillary_copy_budget_counts_body_and_each_copy_before_allocation() {
    use super::header_footer::OutputBudget;
    let p = hwpforge_core::Paragraph::with_runs(
        vec![hwpforge_core::Run::text("AB", hwpforge_foundation::CharShapeIndex::new(0))],
        hwpforge_foundation::ParaShapeIndex::new(0),
    );
    for (paragraphs, runs, text, expected) in [
        (super::MAX_PARAGRAPHS, 0, 0, "paragraphs"),
        (0, super::MAX_RUNS, 0, "runs"),
        (0, 0, crate::xml::MAX_TEXT_BYTES - 1, "expanded UTF-8 text bytes"),
    ] {
        let mut b = OutputBudget { paragraphs, runs, ..OutputBudget::default() };
        b.text.add("body", "t", text).unwrap();
        let e = b.add(std::slice::from_ref(&p), "header").unwrap_err();
        assert!(matches!(e, crate::DocxError::Limit { resource, .. } if resource == expected));
    }
    let mut failed = OutputBudget { runs: super::MAX_RUNS, ..OutputBudget::default() };
    assert!(failed
        .add(
            &[
                p.clone(),
                hwpforge_core::Paragraph::new(hwpforge_foundation::ParaShapeIndex::new(0))
            ],
            "header"
        )
        .is_err());
    let mut b = OutputBudget::default();
    b.add(std::slice::from_ref(&p), "body").unwrap();
    b.add(std::slice::from_ref(&p), "header").unwrap();
    assert_eq!((b.paragraphs, b.runs), (2, 2));
}

// 이것을 실패시키는 것: 원본 part마다 TextBudget 초기화, 본문에 남은 전역 예산을 전달하지 않음.
#[test]
fn original_xml_budget_is_shared_by_ancillary_and_main_text() {
    let bytes = package(
        "<w:p><w:r><w:t>B</w:t></w:r></w:p>",
        &[("header", "h.xml", &part("hdr", "<w:p><w:r><w:t>AA</w:t></w:r></w:p>"))],
    );
    let mut package = crate::package::DocxPackage::open(&bytes).unwrap();
    package.text_budget = crate::xml::TextBudget::default();
    // Header namespace + AA and the main document's three namespace values use 239 bytes.
    package.text_budget.add("previous", "t", crate::xml::MAX_TEXT_BYTES - 239).unwrap();
    let e = super::decode_package(package).unwrap_err();
    assert!(
        matches!(e, crate::DocxError::Limit { resource: "expanded UTF-8 text bytes", observed, limit, .. } if observed == crate::xml::MAX_TEXT_BYTES + 1 && limit == crate::xml::MAX_TEXT_BYTES)
    );
}

// 이것을 실패시키는 것: 첫 part의 경고 위치를 main으로 변경, 페이지/단 나누기 경고 생략.
#[test]
fn ancillary_breaks_and_settings_lookalikes_keep_source_scope() {
    let h = part("hdr", "<w:evenAndOddHeaders/><w:compat><w:balanceSingleByteDoubleByteWidth/></w:compat><w:p><w:r><w:t>A</w:t><w:br w:type='page'/><w:t>B</w:t><w:br w:type='column'/><w:t>C</w:t></w:r></w:p>");
    let d = decode_docx(&package(
        &section(&reference("header", "default", "r0"), true),
        &[("header", "h.xml", &h)],
    ))
    .unwrap();
    assert_eq!(d.document.sections().len(), 1);
    assert_eq!(texts(&d.document.sections()[0].headers[0]), ["A", "B", "C"]);
    assert_eq!(loss(&d, "header_footer_even_odd"), 0);
    assert_eq!(loss(&d, "header_footer_break"), 2);
    for p in &d.document.sections()[0].headers[0].paragraphs {
        assert!(d.registry.char_shapes[p.runs[0].char_shape_id.get()].use_font_space);
    }
}

// 이것을 실패시키는 것: 출력 복제 예산에서 본문/상속 복제 제외 또는 구역별 초기화.
#[test]
fn inherited_ancillary_text_cannot_expand_past_the_document_output_budget() {
    let text = "A".repeat(1024 * 1024 - 1);
    let h = part("hdr", &format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>"));
    let body = format!("<w:p><w:r><w:t>{}</w:t></w:r></w:p>", "B".repeat(1024 * 1024 - 1))
        + &section(&reference("header", "default", "r0"), false)
        + &section("", false).repeat(62)
        + &section("", true);
    let e = decode_docx(&package(&body, &[("header", "h.xml", &h)])).unwrap_err();
    assert!(
        matches!(e, crate::DocxError::Limit { resource: "expanded UTF-8 text bytes", part, .. } if part == "text/h.xml")
    );
}

// 이것을 실패시키는 것: footer first/even 손실 이름을 header와 합침, 빈 별도 part도 콘텐츠 손실로 셈.
// 이것을 실패시키는 것: 저장 결과 없는 필드만 있는 별도 part를 빈 part로 오판.
#[test]
fn footer_slot_losses_distinguish_first_even_empty_and_object_only_parts() {
    let base = part("ftr", "<w:p><w:r><w:t>F</w:t></w:r></w:p>");
    for (content, expected) in
        [("", 0), ("<w:p/>", 0), ("<w:tbl/>", 1),
        ("<w:p><w:fldSimple w:instr='PAGE'/></w:p>", 1),
        ("<w:p><w:r><w:fldChar w:fldCharType='begin'/><w:instrText>PAGE</w:instrText><w:fldChar w:fldCharType='end'/></w:r></w:p>", 1), ("<w:p><w:r><w:t>X</w:t></w:r></w:p>", 1)]
    {
        let other = part("ftr", content);
        let refs = reference("footer", "default", "r0")
            + &reference("footer", "first", "r1")
            + &reference("footer", "even", "r1");
        let settings = part("settings", "<w:evenAndOddHeaders/>");
        let d = decode_docx(&package(
            &(section(&(refs + "<w:titlePg/>"), false) + &section("<w:titlePg/>", true)),
            &[
                ("footer", "f.xml", &base),
                ("footer", "other.xml", &other),
                ("settings", "settings.xml", &settings),
            ],
        ))
        .unwrap();
        assert_eq!(loss(&d, "footer_first"), expected);
        assert_eq!(loss(&d, "footer_even"), expected);
        assert_eq!(loss(&d, "header_footer_first_page"), 2);
        assert_eq!(loss(&d, "header_footer_even_odd"), 2);
        for s in d.document.sections() {
            assert_eq!(texts(&s.footers[0]), ["F"]);
        }
    }
}

// 이것을 실패시키는 것: 부속 관계 ID를 main 참조의 관계 표와 합침.
#[test]
fn section_reference_ids_belong_to_the_main_document_relationships() {
    let header = part("hdr", "<w:p><w:r><w:t>MAIN</w:t></w:r></w:p>");
    let wrong = part("hdr", "<w:p><w:r><w:t>WRONG</w:t></w:r></w:p>");
    let local = format!("<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'><Relationship Id='r0' Type='{R}/header' Target='wrong.xml'/></Relationships>");
    let d = decode_docx(&package(
        &section(&reference("header", "default", "r0"), true),
        &[
            ("header", "h.xml", &header),
            ("custom", "_rels/h.xml.rels", &local),
            ("header", "wrong.xml", &wrong),
        ],
    ))
    .unwrap();
    assert_eq!(texts(&d.document.sections()[0].headers[0]), ["MAIN"]);
}

// 이것을 실패시키는 것: 부속의 contextualSpacing 결합 누락, 이전 part의 이웃을 다음 part로 넘김.
#[test]
fn ancillary_contextual_spacing_collapses_only_inside_each_part() {
    let text = "<w:p><w:pPr><w:contextualSpacing/><w:spacing w:before='20' w:after='40'/></w:pPr><w:r><w:t>A</w:t></w:r></w:p><w:p><w:pPr><w:contextualSpacing/><w:spacing w:before='60' w:after='80'/></w:pPr><w:r><w:t>B</w:t></w:r></w:p>";
    let d = decode_docx(&package(
        &section(
            &(reference("header", "default", "r0") + &reference("footer", "default", "r1")),
            true,
        ),
        &[("header", "h.xml", &part("hdr", text)), ("footer", "f.xml", &part("ftr", text))],
    ))
    .unwrap();
    for hf in d.document.sections()[0].headers.iter().chain(&d.document.sections()[0].footers) {
        let shapes: Vec<_> =
            hf.paragraphs.iter().map(|p| &d.registry.para_shapes[p.para_shape_id.get()]).collect();
        assert_eq!(
            shapes
                .iter()
                .map(|s| (s.space_before.as_i32(), s.space_after.as_i32()))
                .collect::<Vec<_>>(),
            [(100, 0), (0, 400)]
        );
    }
}

// 이것을 실패시키는 것: 합성 빈 해제를 원본 번호 문단으로 세거나 원본 빈 p의 번호 요청을 무시.
#[test]
fn empty_part_synthesis_does_not_report_a_source_numbering_request() {
    let styles = part("styles", "<w:style w:type='paragraph' w:default='1' w:styleId='normal'><w:name w:val='Normal'/><w:pPr><w:numPr><w:numId w:val='1'/></w:numPr></w:pPr></w:style>");
    let numbers = part("numbering", "<w:abstractNum w:abstractNumId='1'><w:lvl w:ilvl='0'><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/></w:lvl></w:abstractNum><w:num w:numId='1'><w:abstractNumId w:val='1'/></w:num>");
    for (content, expected) in [("", 0), ("<w:p/>", 1)] {
        let d = decode_docx(&package(
            &section(&reference("header", "default", "r0"), true),
            &[
                ("header", "h.xml", &part("hdr", content)),
                ("styles", "s.xml", &styles),
                ("numbering", "n.xml", &numbers),
            ],
        ))
        .unwrap();
        assert_eq!(loss(&d, "header_footer_numbering"), expected);
        assert_empty(&d, &d.document.sections()[0].headers[0]);
    }
}
