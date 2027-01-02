#![cfg(feature = "ops-docx")]

use hwpforge::ops::{convert_docx, ImportMeta, OpsError};
use serde_json::json;
use std::io::{Cursor, Read};
use xml::Element;

#[path = "support/docx.rs"]
mod docx;
#[path = "../../hwpforge-smithy-hwpx/tests/support/xml.rs"]
mod xml;

// 이것을 실패시키는 것: DOCX 대신 HWPX 디코더 호출, 본문/개수 변경, 미해결 서식 경고 제거 또는 meta count를 1로 초기화.
// 알려진 글꼴의 한 줄 환산을 무시하고 경고를 무조건 100%라고 표기하는 경우도 실패한다.
#[test]
fn imported_text_and_metadata_survive_encoding() {
    let output = convert_docx(&docx::package(
        "<w:p><w:r><w:t>첫째 &amp; 본문</w:t></w:r></w:p><w:p><w:r><w:t>둘째</w:t></w:r></w:p>",
    ))
    .unwrap();
    let decoded = hwpforge::hwpx::HwpxDecoder::decode(&output.bytes).unwrap();
    let text: Vec<_> =
        decoded.document.sections()[0].paragraphs.iter().map(|p| p.text_content()).collect();
    assert_eq!(text, ["첫째 & 본문", "둘째"]);
    let first = serde_json::to_value(output.meta()).unwrap();
    // Two paragraphs with one run each leave six categories unresolved twice.
    let mut warnings: Vec<_> = [
        ("line_spacing", "pPr", "Unresolved paragraph formatting uses single-line spacing or zero length (total 2 occurrences; first example only; subsequent locations omitted)"),
        ("paragraph_spacing", "pPr", "Unresolved paragraph formatting uses single-line spacing or zero length (total 2 occurrences; first example only; subsequent locations omitted)"),
        ("indentation", "pPr", "Unresolved paragraph formatting uses single-line spacing or zero length (total 2 occurrences; first example only; subsequent locations omitted)"),
        ("font_size", "rPr", "Unresolved character formatting uses 10pt, 함초롬바탕 or black (total 2 occurrences; first example only; subsequent locations omitted)"),
        ("font_family", "rPr", "Unresolved character formatting uses 10pt, 함초롬바탕 or black (total 2 occurrences; first example only; subsequent locations omitted)"),
        ("text_color", "rPr", "Unresolved character formatting uses 10pt, 함초롬바탕 or black (total 2 occurrences; first example only; subsequent locations omitted)"),
    ].into_iter().map(|(loss, location, message)| json!({
        "code":"DOCX_FORMAT_DEFAULTED", "message":message,
        "context":{"format":"docx","stage":"decode","part":"body.xml","location":location,"loss":loss,"action":"use_fallback","count":2}
    })).collect();
    warnings.extend(page_default_warnings());
    assert_eq!(first, json!({"sections":1,"paragraphs":2,"warnings":warnings}));
    assert_eq!(serde_json::to_value(output.meta()).unwrap(), first);
    let restored: ImportMeta = serde_json::from_value(first.clone()).unwrap();
    assert_eq!(serde_json::to_value(restored).unwrap(), first);
}

// 이것을 실패시키는 것: 미해석 관계 context 누락/분류 변경, count=1 방출, 20,000을 1로 초기화.
#[test]
fn decoder_counts_and_first_location_are_copied_once() {
    for count in [1, 20_000] {
        let relationships: String = (0..count)
            .map(|id| {
                format!(
                    "<Relationship Id='opaque{id}' Type='urn:test:opaque' Target='opaque.xml'/>"
                )
            })
            .collect();
        let output = convert_docx(&docx::package_with_defaults(
            "<w:p><w:r><w:t>가</w:t></w:r></w:p>",
            &relationships,
        ))
        .unwrap();
        let meta = serde_json::to_value(output.meta()).unwrap();
        let mut context = json!({"format":"docx","stage":"decode","part":"opaque.xml","location":"relationship:opaque0","loss":"uninterpreted_part","action":"omit"});
        if count > 1 {
            context["count"] = json!(20_000);
        }
        assert_eq!(meta["warnings"].as_array().unwrap().len(), 3);
        assert_eq!(&meta["warnings"].as_array().unwrap()[1..], &page_default_warnings());
        assert_eq!(meta["warnings"][0]["code"], "DOCX_OPTIONAL_PART_OMITTED");
        assert_eq!(meta["warnings"][0]["context"], context);
        assert_eq!(serde_json::to_value(output.meta()).unwrap(), meta);
        if count == 1 {
            let expected: serde_json::Value = serde_json::from_str(include_str!(
                "../../hwpforge-bindings-py/tests/data/import-report.json"
            ))
            .unwrap();
            assert_eq!(meta, expected);
        }
    }
}

// 이것을 실패시키는 것: 오류를 문자열 오류로 교체하여 원본 variant/위치/안내 소실.
#[test]
fn tracked_changes_preserve_the_original_error_and_guidance() {
    let err = convert_docx(&docx::package("<w:p><w:ins><w:r><w:t>거부</w:t></w:r></w:ins></w:p>"))
        .unwrap_err();
    assert_eq!(err.code().as_str(), "DOCX_DECODE_FAILED");
    assert_eq!(err.to_string(), "DOCX part 'body.xml' at ins#4: tracked change 'ins'; accept all changes in Word or LibreOffice and retry");
    assert!(matches!(err, OpsError::DocxDecode(hwpforge::docx::DocxError::TrackedChange { .. })));
    assert_eq!(convert_docx(b"not a ZIP").unwrap_err().code().as_str(), "DOCX_DECODE_FAILED");
}

// 이것을 실패시키는 것: ImportMeta의 schema derive 또는 warnings/context 참조 제거.
#[cfg(feature = "schemars")]
#[test]
fn import_schema_contains_the_context_contract() {
    let schema = serde_json::to_value(schemars::schema_for!(ImportMeta)).unwrap();
    assert_eq!(schema["required"], json!(["sections", "paragraphs", "warnings"]));
    assert_eq!(schema["$defs"]["WarningContext"]["properties"]["count"]["minimum"], 1);
    assert_eq!(schema["properties"]["warnings"]["items"]["$ref"], "#/$defs/WarningInfo");
}
// 이것을 실패시키는 것: projection의 format/stage/part/위치/loss/action/count 변경.
#[test]
fn projection_context_copies_the_bridge_without_inventing_a_part() {
    use hwpforge::hwpx::RegistryBridgeWarning;
    use hwpforge::ops::OpsWarning;
    for (slot, loss) in
        [("font", "font"), ("latin", "font_latin"), ("east_asian", "font_east_asian")]
    {
        for count in [1, 20_000] {
            let warning = RegistryBridgeWarning::FontFallback {
                requested_font: "Missing".into(),
                slot,
                char_shape: 7,
                count,
            };
            let mut context = json!({"format":"hwpx","stage":"project","location":format!("char_shapes[7].{slot}"),"loss":loss,"action":"use_first_font"});
            if count > 1 {
                context["count"] = json!(20_000);
            }
            let info = OpsWarning::Projection(warning).info();
            assert_eq!(info.code, "FONT_FALLBACK");
            assert_eq!(serde_json::to_value(info.context).unwrap(), context);
            assert_eq!(
                info.message,
                if count == 1 {
                    "Requested font 'Missing' is absent; using the first registered font"
                } else {
                    "Requested font 'Missing' is absent; using the first registered font (total 20000 occurrences; first example only; subsequent locations omitted)"
                }
            );
        }
    }
}

// 이것을 실패시키는 것: None 위치 추측, 원본 count 변경, meta에서 경고 정렬/합산.
#[test]
fn unknown_source_positions_and_stage_order_survive_metadata() {
    use hwpforge::docx::DocxWarning;
    use hwpforge::hwpx::{EncodeWarning, RegistryBridgeWarning};
    use hwpforge::ops::OpsWarning;
    let mut output = convert_docx(&docx::package_with_defaults(
        "<w:p><w:r><w:t>가</w:t></w:r></w:p>",
        "<Relationship Id='opaque0' Type='urn:test:opaque' Target='opaque.xml'/>",
    ))
    .unwrap();
    let OpsWarning::Docx(DocxWarning::OptionalPartOmitted { part, location, count, .. }) =
        &mut output.warnings[0]
    else {
        panic!("uninterpreted relationship warning");
    };
    *part = None;
    *location = None;
    *count = 20_000;
    output.warnings.push(OpsWarning::Projection(RegistryBridgeWarning::FontFallback {
        requested_font: "Absent".into(),
        slot: "font",
        char_shape: 0,
        count: 2,
    }));
    output.warnings.push(OpsWarning::Encode(EncodeWarning::XmlForbiddenCharsRemoved {
        part: "Contents/section0.xml".into(),
        location: "hp:t".into(),
        count: 1,
    }));
    let meta = serde_json::to_value(output.meta()).unwrap();
    assert_eq!(
        meta["warnings"][0]["context"],
        json!({"format":"docx","stage":"decode","loss":"uninterpreted_part","action":"omit","count":20_000})
    );
    let codes: Vec<_> =
        meta["warnings"].as_array().unwrap().iter().map(|w| w["code"].as_str().unwrap()).collect();
    assert_eq!(
        codes,
        [
            "DOCX_OPTIONAL_PART_OMITTED",
            "DOCX_PAGE_LAYOUT_APPROXIMATED",
            "DOCX_PAGE_LAYOUT_APPROXIMATED",
            "FONT_FALLBACK",
            "XML_FORBIDDEN_CHARS_REMOVED"
        ]
    );
    assert_eq!(meta["warnings"][3]["context"]["stage"], "project");
    assert_eq!(meta["warnings"][3]["context"]["count"], 2);
    assert_eq!(
        meta["warnings"][4],
        json!({"code":"XML_FORBIDDEN_CHARS_REMOVED","message":"removed 1 XML-forbidden character(s) from hp:t in Contents/section0.xml"})
    );
    assert_eq!(serde_json::to_value(output.meta()).unwrap(), meta);
}
// 이것을 실패시키는 것: docx 호출이 Template 정책으로 바뀌어 제목 번호가 삽입됨.
#[test]
fn import_uses_an_empty_outline_head() {
    let output = convert_docx(&docx::package("<w:p><w:r><w:t>제목</w:t></w:r></w:p>")).unwrap();
    let decoded = hwpforge::hwpx::HwpxDecoder::decode(&output.bytes).unwrap();
    assert_eq!(decoded.style_store.iter_numberings().next().unwrap().levels[0].text, "");
}

// 이것을 실패시키는 것: decoder 경고를 역순으로 연결하거나 같은 코드의 다른 loss를 합산.
#[test]
fn distinct_decoder_losses_keep_first_occurrence_order() {
    let output = convert_docx(&docx::package_with_defaults(
        "<w:p><w:hyperlink w:anchor='local'><w:r><w:t>가</w:t></w:r></w:hyperlink><w:fldSimple w:instr='DATE'><w:r><w:t>나</w:t></w:r></w:fldSimple></w:p>",
        "<Relationship Id='opaque0' Type='urn:test:opaque' Target='opaque.xml'/><Relationship Id='missing' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/header' Target='missing.xml'/><Relationship Id='opaque1' Type='urn:test:opaque' Target='other.xml'/>",
    )).unwrap();
    let warnings = output.meta().warnings;
    let actual: Vec<_> = warnings
        .iter()
        .map(|w| {
            let c = w.context.as_ref().unwrap();
            (
                w.code.as_str(),
                c.loss.as_str(),
                c.action.as_str(),
                c.part.as_deref(),
                c.location.as_deref(),
                c.count,
            )
        })
        .collect();
    assert_eq!(
        actual,
        [
            (
                "DOCX_OPTIONAL_PART_OMITTED",
                "uninterpreted_part",
                "omit",
                Some("opaque.xml"),
                Some("relationship:opaque0"),
                2
            ),
            (
                "DOCX_OPTIONAL_PART_OMITTED",
                "optional_part",
                "omit",
                Some("missing.xml"),
                Some("relationship:missing"),
                1
            ),
            (
                "DOCX_LINK_TARGET_OMITTED",
                "hyperlink_target",
                "keep_text",
                Some("body.xml"),
                Some("hyperlink#4"),
                1
            ),
            (
                "DOCX_FIELD_INSTRUCTION_OMITTED",
                "field_function",
                "use_saved_result",
                Some("body.xml"),
                Some("fldSimple#7"),
                1
            ),
            (
                "DOCX_PAGE_LAYOUT_APPROXIMATED",
                "page_size",
                "use_defaults",
                Some("body.xml"),
                Some("body#0"),
                1
            ),
            (
                "DOCX_PAGE_LAYOUT_APPROXIMATED",
                "page_margins",
                "use_defaults",
                Some("body.xml"),
                Some("body#0"),
                1
            ),
        ]
    );
}

// 이것을 실패시키는 것: 공유 후반에서 구역·빈 조각·쪽 나누기 삭제 또는 경고 위치/count 재작성.
#[test]
fn sections_fragments_and_geometry_survive_shared_encoding() {
    let output = convert_docx(&docx::package_with_defaults(
        "<w:p><w:pPr><w:sectPr><w:pgSz w:w='15840' w:h='12240' w:orient='landscape'/></w:sectPr></w:pPr><w:r><w:t>A</w:t><w:br w:type='page'/><w:t>B</w:t><w:br w:type='column'/></w:r></w:p><w:sectPr><w:pgSz w:w='12240' w:h='15840' w:orient='portrait'/></w:sectPr>", "",
    )).unwrap();
    let meta = output.meta();
    assert_eq!((meta.sections, meta.paragraphs), (2, 4));
    let warnings: Vec<_> = meta
        .warnings
        .iter()
        .map(|w| {
            let c = w.context.as_ref().unwrap();
            (w.code.as_str(), c.location.as_deref(), c.loss.as_str(), c.action.as_str(), c.count)
        })
        .collect();
    assert_eq!(
        warnings,
        [
            ("DOCX_PARAGRAPH_SPLIT_APPROXIMATED", Some("br#9"), "paragraph_split", "split", 1),
            ("DOCX_COLUMN_BREAK_APPROXIMATED", Some("br#11"), "column_break", "page_break", 1),
            ("DOCX_PAGE_LAYOUT_APPROXIMATED", Some("sectPr#5"), "page_margins", "use_defaults", 2),
        ]
    );
    let decoded = hwpforge::hwpx::HwpxDecoder::decode(&output.bytes).unwrap();
    let sections = decoded.document.sections();
    assert_eq!(
        sections
            .iter()
            .map(|s| s.paragraphs.iter().map(|p| p.text_content()).collect::<Vec<_>>())
            .collect::<Vec<_>>(),
        [vec!["A", "B", ""], vec![""]]
    );
    assert_eq!(
        sections[0].paragraphs.iter().map(|p| p.page_break).collect::<Vec<_>>(),
        [false, true, true]
    );
    assert_eq!(
        sections
            .iter()
            .map(|s| (
                s.page_settings.width.as_i32(),
                s.page_settings.height.as_i32(),
                s.page_settings.landscape
            ))
            .collect::<Vec<_>>(),
        [(61200, 79200, true), (61200, 79200, false)]
    );
}

// 이것을 실패시키는 것: 기본 쪽 경고의 loss/action/첫 위치/count를 바꾸거나 삭제.
fn page_default_warnings() -> [serde_json::Value; 2] {
    ["page_size", "page_margins"].map(|loss| json!({
        "code":"DOCX_PAGE_LAYOUT_APPROXIMATED",
        "message":"Missing section page setting uses Core defaults",
        "context":{"format":"docx","stage":"decode","part":"body.xml","location":"body#0","loss":loss,"action":"use_defaults"}
    }))
}

// 이것을 실패시키는 것: DOCX 물리 줄 높이를 HwpUnit으로 전달해 HWPX case에서 다시 반감.
#[test]
fn physical_line_spacing_survives_hwpx_encoding() {
    for (rule, line, expected) in [("exact", 400, 4000), ("atLeast", 360, 3600)] {
        let output = convert_docx(&docx::package(&format!("<w:p><w:pPr><w:spacing w:line='{line}' w:lineRule='{rule}'/></w:pPr><w:r><w:rPr><w:rFonts w:ascii='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='22'/></w:rPr><w:t>한글</w:t></w:r></w:p>"))).unwrap();
        let decoded = hwpforge::hwpx::HwpxDecoder::decode(&output.bytes).unwrap();
        let p = &decoded.document.sections()[0].paragraphs[0];
        let shape = decoded.style_store.para_shape(p.para_shape_id).unwrap();
        assert_eq!(shape.line_spacing, expected);
    }
}

fn trees(body: &str) -> (Element, Element) {
    let output = convert_docx(&docx::package(body)).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(output.bytes)).unwrap();
    let mut parse = |name: &str| {
        let mut text = String::new();
        zip.by_name(name).unwrap().read_to_string(&mut text).unwrap();
        Element::parse(&text)
    };
    (parse("Contents/header.xml"), parse("Contents/section0.xml"))
}

fn shape<'a>(header: &'a Element, paragraph: &Element) -> &'a Element {
    header
        .descendants("hh:paraPr")
        .into_iter()
        .find(|s| s.attr("id") == paragraph.attr("paraPrIDRef"))
        .unwrap()
}

// 이것을 실패시키는 것: DOCX 미지정 widow 기본값 false, 명시 켬/끔 폐기,
// bridge 또는 encoder에서 widowOrphan 고정, 분할 조각의 widow 초기화 또는 keepLines 보존.
#[test]
fn widow_control_defaults_on_keeps_explicit_off() {
    for kind in ["page", "column"] {
        for (props, expected) in [
            ("", ["1", "1", "0", "1", "1"]),
            ("<w:widowControl/>", ["1", "1", "0", "1", "1"]),
            ("<w:widowControl w:val='0'/>", ["1", "1", "0", "0", "0"]),
        ] {
            let body = format!("<w:p><w:r><w:t>A</w:t></w:r></w:p><w:p><w:pPr><w:widowControl/></w:pPr><w:r><w:t>B</w:t></w:r></w:p><w:p><w:pPr><w:widowControl w:val='0'/></w:pPr><w:r><w:t>C</w:t></w:r></w:p><w:p><w:pPr><w:keepLines/>{props}</w:pPr><w:r><w:t>D</w:t><w:br w:type='{kind}'/><w:t>E</w:t></w:r></w:p>");
            let (header, section) = trees(&body);
            let settings: Vec<_> = section
                .descendants("hp:p")
                .into_iter()
                .map(|p| shape(&header, p).child("hh:breakSetting"))
                .collect();
            assert_eq!(
                settings.iter().map(|s| s.attr("widowOrphan").unwrap()).collect::<Vec<_>>(),
                expected,
                "{body}"
            );
            assert_eq!(
                settings[3..].iter().map(|s| s.attr("keepLines")).collect::<Vec<_>>(),
                [Some("0"), Some("0")],
                "{body}"
            );
        }
    }
}

// 이것을 실패시키는 것: pageBreakBefore / moved trailing page break / column break approximation의 before 보존,
// leading page break의 빈 첫 조각 before 보존 또는 자연 경계 결합, 강제 경계에서 앞 after 삭제, 자연 경계 max 결합 제거.
#[test]
fn forced_page_starts_drop_before_and_keep_previous_after() {
    for (tail, props, head, expected_breaks, expected_gaps) in [
        ("", "<w:pageBreakBefore/>", "", vec!["0", "1"], vec![("0", "1000"), ("0", "400")]),
        ("<w:br w:type='page'/>", "", "", vec!["0", "1"], vec![("0", "1000"), ("0", "400")]),
        (
            "",
            "",
            "<w:br w:type='page'/>",
            vec!["0", "0", "1"],
            vec![("0", "1000"), ("0", "0"), ("0", "400")],
        ),
        ("<w:br w:type='column'/>", "", "", vec!["0", "1"], vec![("0", "1000"), ("0", "400")]),
        (
            "",
            "",
            "<w:br w:type='column'/>",
            vec!["0", "0", "1"],
            vec![("0", "1000"), ("0", "0"), ("0", "400")],
        ),
        ("", "", "", vec!["0", "0"], vec![("0", "1200"), ("0", "400")]),
    ] {
        let body = format!("<w:p><w:pPr><w:spacing w:after='200'/></w:pPr><w:r><w:t>A</w:t>{tail}</w:r></w:p><w:p><w:pPr><w:spacing w:before='240' w:after='80'/>{props}</w:pPr><w:r>{head}<w:t>B</w:t></w:r></w:p>");
        let (header, section) = trees(&body);
        let paragraphs = section.descendants("hp:p");
        assert_eq!(
            paragraphs.iter().map(|p| p.attr("pageBreak").unwrap()).collect::<Vec<_>>(),
            expected_breaks,
            "{body}"
        );
        let gaps: Vec<_> = paragraphs
            .iter()
            .map(|p| {
                let margin =
                    shape(&header, p).child("hp:switch").child("hp:case").child("hh:margin");
                (
                    margin.child("hc:prev").attr("value").unwrap(),
                    margin.child("hc:next").attr("value").unwrap(),
                )
            })
            .collect();
        assert_eq!(gaps, expected_gaps, "{body}");
    }
}

// 이것을 실패시키는 것: import 번호 재배정 누락, 시작값/표시 문자열 변경,
// 개요 표시/offset 부활, 계속 조각 표식 복제, 같은 abstract의 numId 분리.
#[test]
fn list_references_and_outline_heads_reach_wire() {
    let numbering = "<w:abstractNum w:abstractNumId='1'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/></w:lvl></w:abstractNum><w:num w:numId='7'><w:abstractNumId w:val='1'/></w:num><w:num w:numId='8'><w:abstractNumId w:val='1'/></w:num><w:num w:numId='9'><w:abstractNumId w:val='1'/><w:lvlOverride w:ilvl='0'><w:startOverride w:val='5'/></w:lvlOverride></w:num>";
    let body = "<w:p><w:pPr><w:outlineLvl w:val='0'/><w:numPr><w:numId w:val='7'/></w:numPr></w:pPr><w:r><w:t>Title</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:numId w:val='7'/></w:numPr></w:pPr><w:r><w:t>A</w:t><w:br w:type='page'/><w:t>B</w:t></w:r></w:p><w:p><w:r><w:t>body</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:numId w:val='8'/></w:numPr></w:pPr><w:r><w:t>C</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:numId w:val='7'/></w:numPr></w:pPr><w:r><w:t>D</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:numId w:val='9'/></w:numPr></w:pPr><w:r><w:t>E</w:t></w:r></w:p>";
    let output = convert_docx(&docx::package_with_numbering(body, numbering)).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(output.bytes)).unwrap();
    let mut parse = |name| {
        let mut text = String::new();
        archive.by_name(name).unwrap().read_to_string(&mut text).unwrap();
        Element::parse(&text)
    };
    let header = parse("Contents/header.xml");
    let section = parse("Contents/section0.xml");
    let definitions = header.descendants("hh:numbering");
    assert_eq!(definitions.len(), 2);
    assert_eq!(
        definitions.iter().map(|n| n.attr("id")).collect::<Vec<_>>(),
        [Some("1"), Some("2")]
    );
    for head in &definitions[0].children {
        assert_eq!(head.text, "");
        assert_eq!(head.attr("textOffset"), Some("0"));
    }
    assert_eq!(
        (
            definitions[1].attr("start"),
            definitions[1].children[0].attr("start"),
            definitions[1].children[0].text.as_str()
        ),
        (Some("5"), Some("5"), "^1.")
    );
    assert_eq!(section.find("hp:secPr").attr("outlineShapeIDRef"), Some("1"));
    let markers: Vec<_> = section
        .descendants("hp:p")
        .into_iter()
        .map(|p| {
            let h = shape(&header, p).child("hh:heading");
            (h.attr("type"), h.attr("idRef"), h.attr("level"))
        })
        .collect();
    assert_eq!(
        markers,
        [
            (Some("OUTLINE"), Some("0"), Some("0")),
            (Some("NONE"), Some("0"), Some("0")),
            (Some("NONE"), Some("0"), Some("0")),
            (Some("NONE"), Some("0"), Some("0")),
            (Some("NONE"), Some("0"), Some("0")),
            (Some("NONE"), Some("0"), Some("0")),
            (Some("NUMBER"), Some("2"), Some("0"))
        ]
    );
}

// 이것을 실패시키는 것: glyph 매핑 후 bridge에서 다른 문자로 대체, 수준을 1부터 기록.
#[test]
fn mapped_bullets_reach_wire() {
    let numbering="<w:abstractNum w:abstractNumId='1'><w:lvl w:ilvl='0'><w:numFmt w:val='bullet'/><w:lvlText w:val='&#xF0B7;'/><w:rPr><w:rFonts w:ascii='Symbol'/></w:rPr></w:lvl><w:lvl w:ilvl='1'><w:numFmt w:val='bullet'/><w:lvlText w:val='o'/><w:rPr><w:rFonts w:ascii='Courier New'/></w:rPr></w:lvl></w:abstractNum><w:num w:numId='7'><w:abstractNumId w:val='1'/></w:num>";
    let body="<w:p><w:pPr><w:numPr><w:numId w:val='7'/></w:numPr></w:pPr></w:p><w:p><w:pPr><w:numPr><w:numId w:val='7'/><w:ilvl w:val='1'/></w:numPr></w:pPr></w:p>";
    let output = convert_docx(&docx::package_with_numbering(body, numbering)).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(output.bytes)).unwrap();
    let mut text = String::new();
    archive.by_name("Contents/header.xml").unwrap().read_to_string(&mut text).unwrap();
    let header = Element::parse(&text);
    assert_eq!(
        header.descendants("hh:bullet").iter().map(|b| b.attr("char")).collect::<Vec<_>>(),
        [Some("•"), Some("◦")]
    );
    let heads: Vec<_> = header
        .descendants("hh:heading")
        .into_iter()
        .filter(|h| h.attr("type") == Some("BULLET"))
        .map(|h| (h.attr("idRef"), h.attr("level")))
        .collect();
    assert_eq!(heads, [(Some("1"), Some("0")), (Some("2"), Some("1"))]);
}
// 이것을 실패시키는 것: 링크 URL 정규화, 대문자 mailto를 URL 종류로 분류, begin/end 참조 혼동, 본문 첫 링크의 secPr/placeholder 위치 손상.
#[test]
fn external_hyperlink_fields_keep_wire_parameters_and_order() {
    let r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    for (url, category) in [
        ("http://example.org", "HWPHYPERLINK_TYPE_URL"),
        ("https://example.org/a?x=%2G&amp;y=한글#part", "HWPHYPERLINK_TYPE_URL"),
        ("mailto:a@example.org", "HWPHYPERLINK_TYPE_EMAIL"),
        ("MAILTO:a@example.org", "HWPHYPERLINK_TYPE_EMAIL"),
        ("HTTP://example.org/100%", "HWPHYPERLINK_TYPE_URL"),
    ] {
        let body=format!("<w:p><w:pPr><w:outlineLvl w:val='0'/></w:pPr><w:hyperlink xmlns:r='{r}' r:id='a'><w:r><w:rPr><w:b/></w:rPr><w:t>A &amp; 한글</w:t></w:r></w:hyperlink></w:p>");
        let rel = format!(
            "<Relationship Id='a' Type='{r}/hyperlink' Target='{url}' TargetMode='External'/>"
        );
        let source = docx::package_with_defaults(&body, &rel);
        let original = hwpforge::docx::decode_docx(&source).unwrap();
        let output = convert_docx(&source).unwrap();
        assert_eq!((output.sections, output.paragraphs), (1, 1));
        assert!(!output.meta().warnings.iter().any(|w| w.code == "DOCX_LINK_TARGET_OMITTED"
            || w.context.as_ref().is_some_and(|c| c.loss == "uninterpreted_part")));
        let mut archive = zip::ZipArchive::new(Cursor::new(&output.bytes)).unwrap();
        let mut value = String::new();
        archive.by_name("Contents/section0.xml").unwrap().read_to_string(&mut value).unwrap();
        let section = Element::parse(&value);
        assert_eq!(section.descendants("hp:secPr").len(), 1);
        let begin = section.descendants("hp:fieldBegin");
        let end = section.descendants("hp:fieldEnd");
        assert_eq!((begin.len(), end.len()), (1, 1));
        let begin = begin[0];
        let end = end[0];
        assert_eq!(begin.attr("type"), Some("HYPERLINK"));
        assert_eq!(end.attr("beginIDRef"), begin.attr("id"));
        assert_ne!(end.attr("beginIDRef"), begin.attr("fieldid"));
        assert_eq!(end.attr("fieldid"), begin.attr("fieldid"));
        let parameters = begin.child("hp:parameters");
        assert_eq!(parameters.attr("cnt"), Some("4"));
        assert_eq!(
            parameters
                .children
                .iter()
                .map(|p| (p.name.as_str(), p.attr("name"), p.text.as_str()))
                .collect::<Vec<_>>(),
            [
                ("hp:stringParam", Some("Path"), url.replace("&amp;", "&").as_str()),
                ("hp:stringParam", Some("Category"), category),
                ("hp:stringParam", Some("TargetType"), "HWPHYPERLINK_TARGET_DOCUMENT_DONTCARE"),
                ("hp:stringParam", Some("DocOpenType"), "HWPHYPERLINK_JUMP_NEWTAB")
            ]
        );
        let run = section
            .descendants("hp:run")
            .into_iter()
            .find(|r| !r.descendants("hp:fieldBegin").is_empty())
            .unwrap();
        let children: Vec<_> =
            run.children.iter().filter(|c| c.name != "hp:secPr").map(|c| c.name.as_str()).collect();
        assert_eq!(children, ["hp:ctrl", "hp:t", "hp:ctrl"]);
        assert_eq!(run.child("hp:t").text, "A & 한글");
        assert!(run.descendants("hp:fieldBegin").len() == 1);
        let restored = hwpforge::hwpx::HwpxDecoder::decode(&output.bytes).unwrap();
        let run = &restored.document.sections()[0].paragraphs[0].runs;
        assert!(run.iter().any(|r|matches!(&r.content,hwpforge::core::RunContent::Control(c) if matches!(c.as_ref(),hwpforge::core::Control::Hyperlink {text,url:u} if text=="A & 한글" && u==&url.replace("&amp;","&")))));
        let source_shape = &original.registry.char_shapes
            [original.document.sections()[0].paragraphs[0].runs[0].char_shape_id.get()];
        assert!(source_shape.bold);
        assert_eq!(source_shape.size.as_i32(), 1000);
    }
}
// 이것을 실패시키는 것: 정상 링크를 첫 실패 위치로 사용, facade 경고 context/count/순서 변경.
#[test]
fn hyperlink_loss_metadata_retains_first_failure_and_aggregation() {
    let r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let body=format!("<w:p><w:hyperlink xmlns:r='{r}' r:id='a'><w:r><w:t>ok</w:t></w:r></w:hyperlink><w:hyperlink xmlns:r='{r}' r:id='missing'><w:r><w:t>saved</w:t></w:r></w:hyperlink></w:p><w:p><w:hyperlink xmlns:r='{r}' r:id='missing'><w:r><w:t>saved</w:t></w:r></w:hyperlink></w:p>");
    let source=docx::package_with_defaults(&body,&format!("<Relationship Id='a' Type='{r}/hyperlink' Target='https://example.org' TargetMode='External'/>"));
    let out = convert_docx(&source).unwrap();
    let meta = serde_json::to_value(out.meta()).unwrap();
    assert_eq!(meta["sections"], 1);
    assert_eq!(meta["paragraphs"], 2);
    let losses: Vec<_> = meta["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["code"] == "DOCX_LINK_TARGET_OMITTED")
        .collect();
    assert_eq!(losses.len(), 1);
    assert_eq!(
        losses[0]["context"],
        json!({"format":"docx","stage":"decode","part":"body.xml","location":"hyperlink#7","loss":"hyperlink_target","action":"keep_text","count":2})
    );
}

// 이것을 실패시키는 것: 저장 결과를 명령으로 대체, SDT 속성/Choice 누출, facade의 기능 손실/선택 경고 제거.
#[test]
fn saved_content_contracts_reach_hwpx_and_import_metadata() {
    let source=docx::package_with_defaults("<w:p><w:fldSimple w:instr='HYPERLINK external'><w:r><w:t>saved field</w:t></w:r></w:fldSimple><w:sdt><w:sdtPr><w:r><w:t>hidden</w:t></w:r></w:sdtPr><w:sdtContent><w:r><w:t>saved control</w:t></w:r></w:sdtContent></w:sdt><mc:AlternateContent xmlns:mc='http://schemas.openxmlformats.org/markup-compatibility/2006'><mc:Choice><w:r><w:t>hidden</w:t></w:r></mc:Choice><mc:Fallback><w:r><w:t>saved fallback</w:t></w:r></mc:Fallback></mc:AlternateContent></w:p>","");
    let out = convert_docx(&source).unwrap();
    let decoded = hwpforge::hwpx::HwpxDecoder::decode(&out.bytes).unwrap();
    assert_eq!(
        decoded.document.sections()[0].paragraphs[0].text_content(),
        "saved fieldsaved controlsaved fallback"
    );
    assert!(decoded.document.sections()[0].paragraphs[0]
        .runs
        .iter()
        .all(|r| r.content.as_text().is_some()));
    let meta = serde_json::to_value(out.meta()).unwrap();
    let warnings: Vec<_> = meta["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| {
            ["field_function", "content_control_function", "alternate_content_selection"]
                .contains(&w["context"]["loss"].as_str().unwrap_or(""))
        })
        .map(|w| {
            (
                w["code"].as_str().unwrap(),
                w["context"]["loss"].as_str().unwrap(),
                w["context"]["action"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        warnings,
        [
            ("DOCX_FIELD_INSTRUCTION_OMITTED", "field_function", "use_saved_result"),
            ("DOCX_CONTENT_CONTROL_FLATTENED", "content_control_function", "keep_content"),
            ("DOCX_ALTERNATE_CONTENT_SELECTED", "alternate_content_selection", "use_fallback")
        ]
    );
}
