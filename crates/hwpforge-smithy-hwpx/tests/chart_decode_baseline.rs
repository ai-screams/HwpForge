#[path = "support/chart_cases.rs"]
mod cases;
use cases::package_tools;
use hwpforge_core::{
    chart::{ChartData, ChartType},
    node_path::CorePath,
    Control,
};
use hwpforge_smithy_hwpx::cell_edit::{CellSpec, CellTarget, HwpxCellEditor};
use hwpforge_smithy_hwpx::HwpxDecoder;
use serde_json::json;

fn charts(doc: &hwpforge_core::Document) -> Vec<Control> {
    let mut result = vec![];
    doc.for_each_paragraph(|p| {
        for r in &p.runs {
            if let Some(c) = r.content.as_control() {
                if c.is_chart() {
                    result.push(c.clone());
                }
            }
        }
    });
    result
}
fn normal_chart() -> Control {
    Control::chart(ChartType::Line, ChartData::category(&["CATEGORY"], &[("SERIES", &[3.0])]))
}
fn assert_empty_bar(part: &str) {
    let decoded = HwpxDecoder::decode(&cases::package(part)).unwrap();
    assert!(decoded.warnings.is_empty());
    assert_eq!(
        charts(&decoded.document),
        [Control::chart(ChartType::Bar, ChartData::category(&[], &[]))]
    );
}
// 이것을 실패시키는 것: 불일치 XML을 미완성 XML로 바꾸기.
#[test]
fn mismatched_chart_xml_identifies_its_part() {
    let error = HwpxDecoder::decode(&cases::package("<a></b>")).unwrap_err();
    assert_eq!(error.code(), hwpforge_smithy_hwpx::HwpxErrorCode::XmlParse);
    let hwpforge_smithy_hwpx::HwpxError::XmlParse { file, .. } = error else { panic!("{error:?}") };
    assert_eq!(file, "Chart/chart1.xml");
}
// 이것을 실패시키는 것: 명시한 Line 종류를 Bar로 바꾸기.
#[test]
fn empty_line_chart_keeps_its_type() {
    const INPUT_XML: &str = "<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart><c:plotArea><c:lineChart></c:lineChart></c:plotArea></c:chart></c:chartSpace>";

    let decoded = HwpxDecoder::decode(&cases::package(INPUT_XML)).unwrap();
    assert!(decoded.warnings.is_empty());
    assert_eq!(
        charts(&decoded.document),
        [Control::chart(ChartType::Line, ChartData::category(&[], &[]))]
    );
}
fn spec() -> CellSpec {
    CellSpec {
        table: 0,
        target: CellTarget::At(hwpforge_core::table::grid::GridCoord { row: 0, col: 0 }),
        text: "CHANGED".into(),
    }
}
// 이것을 실패시키는 것: 편집 결과의 글 관측을 빈 글로 대체하기.
#[test]
fn preserving_cell_edits_leave_chart_parts_and_other_xml_unchanged() {
    for (name, part, unknown) in [
        ("normal", Some(cases::NORMAL), false),
        ("missing", None, false),
        ("unknown", Some(cases::NORMAL), true),
    ] {
        let bytes = cases::editable(part, unknown);
        let original = cases::parts(&bytes);
        let result = HwpxCellEditor::set_cells(&bytes, &[spec()]).unwrap();
        let actual = cases::parts(&result.bytes);
        assert_eq!(actual.keys().collect::<Vec<_>>(), original.keys().collect::<Vec<_>>());
        for (name, data) in &original {
            if name != "Contents/section0.xml" {
                assert_eq!(actual[name], *data, "{name}");
            }
        }
        let section = String::from_utf8(original["Contents/section0.xml"].clone()).unwrap();
        assert_eq!(section.matches("<hp:t>ORIGINAL</hp:t>").count(), 1);
        assert_eq!(
            String::from_utf8(actual["Contents/section0.xml"].clone()).unwrap(),
            section.replace("<hp:t>ORIGINAL</hp:t>", "<hp:t>CHANGED</hp:t>")
        );
        let decoded = HwpxDecoder::decode(&result.bytes).unwrap();
        let t = decoded.document.sections()[0].paragraphs[1].runs[0].content.as_table().unwrap();
        assert_eq!(t.rows[0].cells[0].paragraphs[0].text_content(), "CHANGED");
        assert_eq!(
            charts(&decoded.document),
            if name == "normal" { vec![normal_chart()] } else { vec![] }
        );
    }
}
// 이것을 실패시키는 것: 재인코드 편집 오류 종류의 관측을 생략하기.
#[test]
fn regenerating_cell_edits_reject_chart_preservation_loss() {
    const STALE_PAYLOAD_ERROR: &str = "Codec(CodecFailure { stage: Verification, code: InvalidStructure, detail: \"Invalid HWPX structure: output package preservation: 'Chart/chart1.xml': payload changed\" })";
    const MISSING_CHART_ERROR: &str = "NotRoundTripSafe { component: \"input decode: CONTENT_LOST chart\", diff_path: \"Contents/section0.xml:section[0].para[0].run[0]\" }";
    const EMPTY_CHART_ADMISSION_ERROR: &str = "Codec(CodecFailure { stage: Admission, code: Core, detail: \"Document validation failed: Chart has empty data (section 0, paragraph 0, run 2)\" })";

    for (part, unknown, expected) in [
        (Some(cases::NORMAL), false, STALE_PAYLOAD_ERROR),
        (None, false, MISSING_CHART_ERROR),
        (Some(cases::NORMAL), true, "UncarriedZipEntries { entries: [\"Chart/chart1.xml\"] }"),
        (Some(""), false, EMPTY_CHART_ADMISSION_ERROR),
    ] {
        let bytes = cases::editable(part, unknown);
        let bytes = package_tools::two_text_runs(&bytes, "<hp:t>ORIGINAL</hp:t>");
        let error = HwpxCellEditor::set_cells(&bytes, &[spec()]).unwrap_err();
        assert_eq!(format!("{error:?}"), expected);
    }
}
// 이것을 실패시키는 것: 빈 차트의 편집 오류 관측을 생략하기.
#[test]
fn preserving_edits_reject_an_empty_chart() {
    const EMPTY_CHART_VALIDATION_ERROR: &str = "Codec(CodecFailure { stage: Validation, code: Core, detail: \"Document validation failed: Chart has empty data (section 0, paragraph 0, run 2)\" })";

    let bytes = cases::editable(Some(""), false);
    let error = HwpxCellEditor::set_cells(&bytes, &[spec()]).unwrap_err();
    assert_eq!(format!("{error:?}"), EMPTY_CHART_VALIDATION_ERROR);
}

// 이것을 실패시키는 것: 부재인 차트 part를 정상 part로 교체하기.
#[test]
fn a_missing_chart_part_is_reported_at_its_run() {
    const MISSING_CHART_WARNING: &str = "ContentLost { part: \"Contents/section0.xml\", path: ParagraphPath([Section(0), BodyParagraph(0), Run(0)]), kind: \"chart\", reason: \"chart whose chart XML is missing\" }";

    let (bytes, mut expected) = cases::contextual_with_source("body", None, "LEFT");
    let decoded = HwpxDecoder::decode(&bytes).unwrap();
    let p = &mut expected["sections"][0]["paragraphs"][0];
    let mut left = p["runs"][0].clone();
    left["content"] = json!({"Text":"LEFT"});
    let mut right = left.clone();
    right["content"] = json!({"Text":"RIGHT"});
    p["runs"] = json!([left, right]);
    assert_eq!(serde_json::to_value(&decoded.document).unwrap(), expected);
    assert_eq!(
        decoded.warnings.iter().map(|w| format!("{w:?}")).collect::<Vec<_>>(),
        [MISSING_CHART_WARNING]
    );
}

mod known_differences {
    use super::*;
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: self-closing Line을 명시적인 닫는 태그로 바꾸기.
    #[test]
    fn self_closing_line_chart_synthesizes_a_bar_chart() {
        const INPUT_XML: &str = r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart><c:plotArea><c:lineChart/></c:plotArea></c:chart></c:chartSpace>"#;

        assert_empty_bar(INPUT_XML);
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 빈 part를 불일치 XML로 바꾸기.
    #[test]
    fn empty_chart_part_synthesizes_a_bar_chart() {
        assert_empty_bar("");
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 미완성 XML을 불일치 XML로 바꾸기.
    #[test]
    fn unfinished_chart_xml_synthesizes_a_bar_chart() {
        assert_empty_bar("<a>");
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: run 순서 또는 source 관측 비교를 생략하기.
    #[test]
    fn chart_is_appended_after_following_text_without_a_source_node() {
        let (bytes, mut expected) =
            cases::contextual_with_source("body", Some(cases::NORMAL), "LEFT");
        let decoded = HwpxDecoder::decode(&bytes).unwrap();
        assert!(decoded.warnings.is_empty());
        let char_id = hwpforge_foundation::CharShapeIndex::new(0);
        expected["sections"][0]["paragraphs"][0]["runs"] = json!([
            hwpforge_core::Run::text("LEFT", char_id),
            hwpforge_core::Run::text("RIGHT", char_id),
            hwpforge_core::Run::control(normal_chart(), char_id)
        ]);
        assert_eq!(serde_json::to_value(&decoded.document).unwrap(), expected);
        let source = decoded.source_map(0).unwrap();
        let section = package_tools::section_xml(&bytes);
        let run_start = section.find("<hp:run ").unwrap();
        let run_end = section.rfind("</hp:run>").unwrap() + "</hp:run>".len();
        for (i, text) in [(0, "LEFT"), (1, "RIGHT")] {
            let path = format!("paragraphs[0].runs[{i}].text");
            let node = source.node(&CorePath::new(0, &path)).unwrap();
            let tag = format!("<hp:t>{text}</hp:t>");
            let start = section.find(&tag).unwrap();
            let range = start..start + tag.len();
            assert_eq!(node.ranges(), std::slice::from_ref(&range));
            assert_eq!(node.part(), "Contents/section0.xml");
            assert_eq!(
                node.copy_source(),
                &hwpforge_smithy_hwpx::decoder::source_map::SourceCoverage::Incomplete(vec![range])
            );
            let run = source.node(&CorePath::new(0, format!("paragraphs[0].runs[{i}]"))).unwrap();
            assert_eq!(
                run.copy_source(),
                &hwpforge_smithy_hwpx::decoder::source_map::SourceCoverage::Incomplete(
                    std::iter::once(run_start..run_end).collect()
                )
            );
        }
        assert!(source.node(&CorePath::new(0, "paragraphs[0].runs[2]")).is_none());
        assert_eq!(
            source
                .text_slots()
                .iter()
                .map(|s| (s.path.as_str(), s.original_text.as_str()))
                .collect::<Vec<_>>(),
            [("paragraphs[0].runs[0].text", "LEFT"), ("paragraphs[0].runs[1].text", "RIGHT")]
        );
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: Switch와 참조를 유지하고 중첩 문맥의 앞 글만 바꾸기.
    #[test]
    fn nested_chart_switches_are_omitted_in_each_context() {
        const FOOTNOTE_RUN: &str =
            "[Section(0), BodyParagraph(0), Run(1), Footnote, NestedParagraph(0), Run(0)]";
        const ENDNOTE_RUN: &str =
            "[Section(0), BodyParagraph(0), Run(1), Endnote, NestedParagraph(0), Run(0)]";
        const TABLE_CELL_RUN: &str = "[Section(0), BodyParagraph(0), Run(0), TableCell { row: 0, cell: 0 }, NestedParagraph(0), Run(0)]";
        const TEXTBOX_RUN: &str =
            "[Section(0), BodyParagraph(0), Run(1), TextBox, NestedParagraph(0), Run(0)]";
        const TABLE_OR_PICTURE_CAPTION_RUN: &str =
            "[Section(0), BodyParagraph(0), Run(0), Caption, NestedParagraph(0), Run(0)]";
        const SHAPE_CAPTION_RUN: &str =
            "[Section(0), BodyParagraph(0), Run(1), Caption, NestedParagraph(0), Run(0)]";
        const GROUP_TEXTBOX_RUN: &str = "[Section(0), BodyParagraph(0), Run(1), GroupChild(0), TextBox, NestedParagraph(0), Run(0)]";

        for (context, warning_path, kind, reason) in [
            ("footnote", FOOTNOTE_RUN, "chart", "element inside a run is not carried by Core"),
            ("endnote", ENDNOTE_RUN, "chart", "element inside a run is not carried by Core"),
            ("cell", TABLE_CELL_RUN, "chart", "element inside a run is not carried by Core"),
            ("textbox", TEXTBOX_RUN, "chart", "element inside a run is not carried by Core"),
            (
                "table_caption",
                TABLE_OR_PICTURE_CAPTION_RUN,
                "chart",
                "element inside a run is not carried by Core",
            ),
            (
                "shape_caption",
                SHAPE_CAPTION_RUN,
                "chart",
                "element inside a run is not carried by Core",
            ),
            (
                "picture_caption",
                TABLE_OR_PICTURE_CAPTION_RUN,
                "chart",
                "element inside a run is not carried by Core",
            ),
            (
                "header",
                "[Section(0), Header(0), NestedParagraph(0), Run(0)]",
                "chart",
                "element inside a run is not carried by Core",
            ),
            (
                "footer",
                "[Section(0), Footer(0), NestedParagraph(0), Run(0)]",
                "chart",
                "element inside a run is not carried by Core",
            ),
            (
                "group_textbox",
                GROUP_TEXTBOX_RUN,
                "group_nested_switch",
                "element inside a group child is not carried by Core",
            ),
            (
                "memo",
                "[Section(0), BodyParagraph(0), Run(1), Memo, NestedParagraph(0), Run(0)]",
                "chart",
                "element inside a run is not carried by Core",
            ),
        ] {
            let (bytes, mut expected) =
                cases::contextual_with_source(context, Some(cases::NORMAL), "LEFT");
            let decoded = HwpxDecoder::decode(&bytes).unwrap();
            let p = expected.pointer_mut(cases::context_path(context)).unwrap();
            let mut left = p["runs"][0].clone();
            left["content"] = json!({"Text":"LEFT"});
            let mut right = left.clone();
            right["content"] = json!({"Text":"RIGHT"});
            p["runs"] = json!([left, right]);
            assert_eq!(serde_json::to_value(&decoded.document).unwrap(), expected, "{context}");
            let warning=format!("ContentLost {{ part: \"Contents/section0.xml\", path: ParagraphPath({warning_path}), kind: {kind:?}, reason: {reason:?} }}");
            assert_eq!(
                decoded.warnings.iter().map(|w| format!("{w:?}")).collect::<Vec<_>>(),
                [warning],
                "{context}"
            );
        }
    }
}
