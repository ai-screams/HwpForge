//! `ops::markdown::to_md` — three renderings, and what each one costs.
#![cfg(feature = "ops-md")]

#[path = "support/fixtures.rs"]
mod fixtures;
use fixtures::hwpx_fixture as fixture;
use hwpforge::foundation::diagnostics::OpsCode;
use hwpforge::ops::markdown::{to_md, MdExportOptions, MdMode};

fn export(name: &str, mode: MdMode) -> hwpforge::ops::markdown::MdExportOutput {
    to_md(&fixture(name), &MdExportOptions::default().with_mode(mode))
        .unwrap_or_else(|e| panic!("{name} as {}: {e}", mode.as_str()))
}

#[test]
fn styled_is_what_you_get_without_asking() {
    let implicit = to_md(&fixture("SimpleTable.hwpx"), &MdExportOptions::default()).expect("to_md");

    assert_eq!(implicit.mode, MdMode::Styled);
    assert_eq!(implicit.markdown, export("SimpleTable.hwpx", MdMode::Styled).markdown);
}

// 이것을 실패시키는 것: CHAR 0·오른쪽/위/아래 여백·CHAR 탭의 MD 손실을 숨기기.
#[test]
fn all_modes_report_margin_units_and_char_tab_loss() {
    use hwpforge::ops::{
        convert_md, from_json, to_json, ConvertMdOptions, FromJsonOptions, ToJsonOptions,
    };
    use serde_json::json;

    let base = convert_md("본문", None, &ConvertMdOptions::default()).unwrap().bytes;
    let mut value =
        serde_json::to_value(to_json(&base, &ToJsonOptions::default()).unwrap().exported).unwrap();
    let index = value["document"]["sections"][0]["paragraphs"][0]["para_shape_id"].as_u64().unwrap()
        as usize;
    for field in ["margin_left", "margin_right", "indent", "spacing_before", "spacing_after"] {
        value["styles"]["para_shapes"][index][field] = json!({"unit":"char", "value":0});
    }
    let tab_position = value["styles"]["tabs"].as_array().unwrap().len();
    value["styles"]["para_shapes"][index]["tab_pr_id_ref"] = json!(tab_position);
    value["styles"]["tabs"].as_array_mut().unwrap().push(json!({
        "id":tab_position, "auto_tab_left":false, "auto_tab_right":false,
        "stops":[{"position":{"unit":"char", "value":250},"align":"Left","leader":"NONE"}]
    }));
    let bytes = from_json(&value.to_string(), &FromJsonOptions::default()).unwrap().bytes;
    for mode in [MdMode::Styled, MdMode::Lossy, MdMode::Lossless] {
        let out = to_md(&bytes, &MdExportOptions::default().with_mode(mode)).unwrap();
        let warnings: Vec<_> = out
            .warnings
            .iter()
            .map(|w| w.info())
            .filter(|w| w.code == "PARAGRAPH_MEASURE_LOST")
            .collect();
        assert_eq!(warnings.len(), 6, "{mode:?}: {warnings:?}");
        for field in [
            "margin_left",
            "margin_right",
            "indent",
            "spacing_before",
            "spacing_after",
            &format!("tabs[{tab_position}].stops[0].position"),
        ] {
            assert!(warnings.iter().any(|w| w.message.contains(field)), "{field}: {warnings:?}");
        }
    }
}

const ROLES: &str = "- 항목\n\n  이어짐\n\n  - 하위\n\n    깊은글\n\n    ```\n    코드\n    ```\n\n1. 번호\n\n- [ ] 할일\n\n- [링크](https://example.test)\n";

fn measure_warnings(bytes: &[u8], mode: MdMode) -> Vec<String> {
    let out = to_md(bytes, &MdExportOptions::default().with_mode(mode)).unwrap();
    let warnings = out.warnings.iter().map(|w| w.info());
    warnings.filter(|w| w.code == "PARAGRAPH_MEASURE_LOST").map(|w| w.message.to_string()).collect()
}

// 이것을 실패시키는 것: 항목·이어지는 문단·항목 안 코드 가운데 한 역할의 기대값 빼기.
#[test]
fn margins_markdown_gives_back_are_not_lost() {
    use hwpforge::ops::{convert_md, ConvertMdOptions};

    let bytes = convert_md(ROLES, None, &ConvertMdOptions::default()).unwrap().bytes;
    for mode in [MdMode::Styled, MdMode::Lossy] {
        assert_eq!(measure_warnings(&bytes, mode), Vec::<String>::new(), "{mode:?}");
    }
    assert!(!measure_warnings(&bytes, MdMode::Lossless).is_empty());

    // 기본 인용은 실제 표지가 왼쪽 여백을 돌려준다.
    // 이것을 실패시키는 것: styled 또는 lossy의 인용 Held 기록 제거.
    let quote = convert_md("> 인용\n", None, &ConvertMdOptions::default()).unwrap().bytes;
    for mode in [MdMode::Styled, MdMode::Lossy] {
        assert_eq!(measure_warnings(&quote, mode), Vec::<String>::new(), "{mode:?}");
    }
}

// 이것을 실패시키는 것: 기대값과 비교하지 않고 역할의 여백을 모두 경고에서 빼기 ·
// 0 인 여백을 경고하기.
#[test]
fn changed_role_margins_are_reported() {
    use hwpforge::ops::{
        convert_md, from_json, to_json, ConvertMdOptions, FromJsonOptions, ToJsonOptions,
    };
    use serde_json::json;

    let base = convert_md(ROLES, None, &ConvertMdOptions::default()).unwrap().bytes;
    let exported = to_json(&base, &ToJsonOptions::default()).unwrap().exported;
    let exported = serde_json::to_value(exported).unwrap();
    for text in ["항목", "이어짐", "하위", "깊은글", "코드", "번호", "할일"] {
        let mut value = exported.clone();
        let paragraphs = value["document"]["sections"][0]["paragraphs"].as_array().unwrap();
        let paragraph = paragraphs.iter().find(|p| p.to_string().contains(text)).unwrap();
        let index = paragraph["para_shape_id"].as_u64().unwrap() as usize;
        for (margin, expected) in [(1234, 1), (0, 0)] {
            value["styles"]["para_shapes"][index]["margin_left"]["value"] = json!(margin);
            let bytes = from_json(&value.to_string(), &FromJsonOptions::default()).unwrap().bytes;
            for mode in [MdMode::Styled, MdMode::Lossy] {
                let warnings = measure_warnings(&bytes, mode);
                assert_eq!(warnings.len(), expected, "{text} {margin} {mode:?}: {warnings:?}");
                assert!(warnings.iter().all(|w| w.contains("margin_left")), "{warnings:?}");
            }
        }
    }
}

#[test]
fn all_three_modes_render_the_same_document() {
    for mode in [MdMode::Styled, MdMode::Lossy, MdMode::Lossless] {
        let out = export("SimpleTable.hwpx", mode);

        assert_eq!(out.mode, mode);
        assert!(!out.markdown.trim().is_empty(), "{} produced nothing", mode.as_str());
    }
}

#[test]
// 이것을 실패시키는 것: 생성 입력 경로를 없는 파일로 바꾸기.
fn only_styled_extracts_images() {
    // The other two renderings have no syntax for an extracted binary, so
    // an image map from them would be bytes no reader could reach.
    let styled = export("green_swatch.hwpx", MdMode::Styled);
    assert!(!styled.images.is_empty(), "the picture fixture must yield an image");

    for mode in [MdMode::Lossy, MdMode::Lossless] {
        assert!(export("green_swatch.hwpx", mode).images.is_empty(), "{}", mode.as_str());
    }
    // The lossless rendering carries the picture's original box (original 17664 x 5975, shown 25942 x 8775).
    // 이것을 실패시키는 것: 그림 원래 크기를 쓰지 않거나 거부하기.
    let lossless = export("green_swatch.hwpx", MdMode::Lossless).markdown;
    assert!(
        lossless.contains(r#"data-original-width-unit="17664" data-original-height-unit="5975""#),
        "{lossless}"
    );
}

#[test]
// 이것을 실패시키는 것: 생성 입력 경로를 없는 파일로 바꾸기.
fn every_extracted_image_is_referenced_by_the_markdown_that_carries_it() {
    let out = export("green_swatch.hwpx", MdMode::Styled);

    for key in out.images.keys() {
        assert!(
            out.markdown.contains(key.as_str()),
            "extracted `{key}` is unreachable from the text"
        );
        assert!(!out.images[key].is_empty(), "`{key}` came back empty");
    }
}

// 이것을 실패시키는 것: lossless 인코더의 `mark_lossless` 호출 삭제.
#[test]
fn lossless_frontmatter_carries_the_view_marker() {
    let out = export("SimpleTable.hwpx", MdMode::Lossless);

    let head = &out.markdown[..out.markdown.find("\n---\n").expect("closed frontmatter")];
    assert!(head.starts_with("---\n"), "{head}");
    assert!(head.contains("\nmetadata:\n  format: lossless"), "{head}");
}

// 이것을 실패시키는 것: 일반 decode 의 lossless 표식 거부를 지우기(본문 raw HTML
// 오류로 바뀌어 안내 문구 단언이 실패).
#[test]
fn convert_refuses_lossless_output_with_json_guidance() {
    use hwpforge::ops::convert::{decode_md, ConvertMdOptions};

    let out = export("SimpleTable.hwpx", MdMode::Lossless);
    let err = decode_md(&out.markdown, &ConvertMdOptions::default()).expect_err("must refuse");

    assert_eq!(err.code(), OpsCode::MdDecodeFailed, "{err}");
    let message = err.to_string();
    assert!(message.contains("machine-oriented view"), "{message}");
    assert!(message.contains("to-json/from-json"), "{message}");
}

#[test]
// 이것을 실패시키는 것: 생성 입력 경로를 없는 파일로 바꾸기.
fn meta_carries_exactly_the_mode_images_and_warnings_keys() {
    let out = export("green_swatch.hwpx", MdMode::Lossy);

    let value = serde_json::to_value(out.meta()).expect("serialise");
    let mut fields: Vec<&str> =
        value.as_object().expect("object").keys().map(String::as_str).collect();
    fields.sort_unstable();
    assert_eq!(fields, ["images", "mode", "warnings"]);
    assert_eq!(value["mode"], "lossy", "the meta reports the wire spelling, not the enum");
    assert!(value["images"].is_object());
    assert!(value["warnings"].is_array());
}

#[test]
// 이것을 실패시키는 것: 생성 입력 경로를 없는 파일로 바꾸기.
fn meta_images_keep_their_keys_and_bytes() {
    let out = export("green_swatch.hwpx", MdMode::Styled);
    let meta = out.meta();

    assert_eq!(
        meta.images.keys().collect::<Vec<_>>(),
        out.images.keys().collect::<Vec<_>>(),
        "the meta must not rename or reorder image keys"
    );
    for (key, bytes) in &out.images {
        assert_eq!(meta.images[key].as_ref(), bytes.as_slice(), "{key}");
    }
}

#[test]
// 이것을 실패시키는 것: 생성 입력 경로를 없는 파일로 바꾸기.
fn meta_round_trips_through_json() {
    // `serde_bytes` must not be write-only: the Python stub and the pytest
    // contract test both read the shape back.
    let meta = export("green_swatch.hwpx", MdMode::Styled).meta();

    let json = serde_json::to_string(&meta).expect("serialise");
    let back: hwpforge::ops::markdown::MdExportMeta =
        serde_json::from_str(&json).expect("deserialise");

    assert_eq!(back.mode, meta.mode);
    assert_eq!(back.images, meta.images);
}

/// A one-row table whose single cell spans two columns.
///
/// Plain GFM has no syntax for a span, so the lossy encoder flattens the
/// grid and says so; the styled encoder emits HTML and keeps the span.
fn document_with_a_merged_cell() -> Vec<u8> {
    use hwpforge::core::table::{Table, TableCell, TableRow};
    use hwpforge::core::{Document, ImageStore, PageSettings, Paragraph, Run, Section};
    use hwpforge::foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};
    use hwpforge::hwpx::style_store::{HwpxCharShape, HwpxFont, HwpxParaShape, HwpxStyleStore};
    use hwpforge::hwpx::HwpxEncoder;

    let cell_text = Paragraph::with_runs(
        vec![Run::text("합친 칸", CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    let mut wide = TableCell::new(vec![cell_text], HwpUnit::from_mm(80.0).expect("width"));
    wide.col_span = 2;
    let table = Table::new(vec![TableRow::new(vec![wide])]);

    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![Paragraph::with_runs(
            vec![Run::table(table, CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )],
        PageSettings::a4(),
    ));

    let mut store = HwpxStyleStore::new();
    for lang in ["HANGUL", "LATIN", "HANJA", "JAPANESE", "OTHER", "SYMBOL", "USER"] {
        store.push_font(HwpxFont::new(0, "함초롬돋움", lang));
    }
    store.push_char_shape(HwpxCharShape::default());
    store.push_para_shape(HwpxParaShape::default());

    let validated = doc.validate().expect("validate");
    HwpxEncoder::encode(&validated, &store, &ImageStore::new()).expect("encode")
}

#[test]
fn lossy_reports_the_merged_cells_it_had_to_flatten() {
    // Warning-first: the plain grid silently loses the span otherwise.
    let bytes = document_with_a_merged_cell();

    let out = to_md(&bytes, &MdExportOptions::default().with_mode(MdMode::Lossy)).expect("to_md");

    let codes: Vec<String> = out.warnings.iter().map(|w| w.info().code).collect();
    assert!(codes.iter().any(|c| c == "TABLE_MERGE_FLATTENED"), "{codes:?}");
}

#[test]
fn styled_keeps_the_span_and_so_has_nothing_to_report() {
    let bytes = document_with_a_merged_cell();

    let out = to_md(&bytes, &MdExportOptions::default().with_mode(MdMode::Styled)).expect("to_md");

    let codes: Vec<String> = out.warnings.iter().map(|w| w.info().code).collect();
    assert!(!codes.iter().any(|c| c == "TABLE_MERGE_FLATTENED"), "{codes:?}");
    assert!(out.markdown.contains("colspan"), "the span must survive as HTML:\n{}", out.markdown);
}

/// Nine tables, each in the one cell of the next.
fn nine_nested_tables() -> Vec<u8> {
    use hwpforge::core::table::{Table, TableCell, TableRow};
    use hwpforge::core::{Paragraph, Run};
    use hwpforge::foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};

    let mut run = Run::text("core", CharShapeIndex::new(0));
    for _ in 0..9 {
        let cell = TableCell::new(
            vec![Paragraph::with_runs(vec![run], ParaShapeIndex::new(0))],
            HwpUnit::from_mm(80.0).expect("width"),
        );
        run = Run::table(Table::new(vec![TableRow::new(vec![cell])]), CharShapeIndex::new(0));
    }
    hwpx_of_one_run(run)
}

/// A one-paragraph HWPX holding `run`.
fn hwpx_of_one_run(run: hwpforge::core::Run) -> Vec<u8> {
    use hwpforge::core::{Document, ImageStore, PageSettings, Paragraph, Section};
    use hwpforge::foundation::ParaShapeIndex;
    use hwpforge::hwpx::style_store::{HwpxCharShape, HwpxFont, HwpxParaShape, HwpxStyleStore};
    use hwpforge::hwpx::HwpxEncoder;

    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![Paragraph::with_runs(vec![run], ParaShapeIndex::new(0))],
        PageSettings::a4(),
    ));
    let mut store = HwpxStyleStore::new();
    for lang in ["HANGUL", "LATIN", "HANJA", "JAPANESE", "OTHER", "SYMBOL", "USER"] {
        store.push_font(HwpxFont::new(0, "함초롬돋움", lang));
    }
    store.push_char_shape(HwpxCharShape::default());
    store.push_para_shape(HwpxParaShape::default());
    HwpxEncoder::encode(&doc.validate().expect("validate"), &store, &ImageStore::new())
        .expect("encode")
}

/// What the lossy view leaves out for depth reaches the caller as a
/// warning: the ninth nested table is written as a notice and reported.
/// 이것을 실패시키는 것: `md_warning_code` 의 갈래 삭제(코드가 UNCLASSIFIED) ·
/// lossy 경고 전달 삭제.
#[test]
fn lossy_reports_the_nested_table_it_left_out() {
    let out = to_md(&nine_nested_tables(), &MdExportOptions::default().with_mode(MdMode::Lossy))
        .expect("to_md");
    let codes: Vec<String> = out.warnings.iter().map(|w| w.info().code).collect();
    assert_eq!(codes.iter().filter(|c| *c == "CONTAINER_TOO_DEEP").count(), 1, "{codes:?}");
    assert!(out.markdown.contains("(중첩 표 생략)"), "{}", out.markdown);
}

/// A styled warning reaches the caller too: an equation whose LaTeX would
/// end its `$...$` early is written as text and reported.
/// 이것을 실패시키는 것: styled 경고 전달 삭제 · `md_warning_code` 의 갈래 삭제.
#[test]
fn styled_reports_an_equation_written_as_text() {
    use hwpforge::core::{control::Control, Run};
    use hwpforge::foundation::CharShapeIndex;
    let run = Run::control(Control::equation("a $ b"), CharShapeIndex::new(0));
    let out = to_md(&hwpx_of_one_run(run), &MdExportOptions::default().with_mode(MdMode::Styled))
        .expect("to_md");
    let codes: Vec<String> = out.warnings.iter().map(|w| w.info().code).collect();
    assert_eq!(codes.iter().filter(|c| *c == "EQUATION_AS_TEXT").count(), 1, "{codes:?}");
    assert!(out.markdown.contains("a \\$ b"), "{}", out.markdown);
}

#[test]
fn non_hwpx_input_is_a_decode_failure_in_every_mode() {
    for mode in [MdMode::Styled, MdMode::Lossy, MdMode::Lossless] {
        let err = to_md(b"not a zip at all", &MdExportOptions::default().with_mode(mode))
            .expect_err("must reject");

        assert_eq!(err.code(), OpsCode::DecodeFailed, "{}: {err}", mode.as_str());
    }
}

#[test]
fn an_unknown_mode_name_is_rejected_rather_than_defaulted() {
    let err = MdExportOptions::default().with_mode_name("styled ").expect_err("must reject");

    assert_eq!(err.code(), OpsCode::InvalidInput, "{err}");
}

/// The lossy view reads lists from the document's own styles: a numbered
/// body paragraph is a numbered item, and a bullet paragraph in a table
/// cell, which the view writes as cell text, is reported with its path.
/// 이것을 실패시키는 것: lossy 에 원본 스타일 대신 스타일 없는 함수 쓰기.
#[test]
fn lossy_reads_lists_from_the_original_styles() {
    use hwpforge::core::table::{Table, TableCell, TableRow};
    use hwpforge::core::{
        BulletDef, Document, ImageStore, NumberingDef, PageSettings, ParaHead, Paragraph, Run,
        Section,
    };
    use hwpforge::foundation::{
        CharShapeIndex, HeadingType, HwpUnit, NumberFormatType, ParaShapeIndex,
    };
    use hwpforge::hwpx::style_store::{HwpxCharShape, HwpxFont, HwpxParaShape, HwpxStyleStore};
    use hwpforge::hwpx::HwpxEncoder;

    let mut store = HwpxStyleStore::new();
    for lang in ["HANGUL", "LATIN", "HANJA", "JAPANESE", "OTHER", "SYMBOL", "USER"] {
        store.push_font(HwpxFont::new(0, "함초롬돋움", lang));
    }
    store.push_char_shape(HwpxCharShape::default());
    store.push_para_shape(HwpxParaShape::default());
    store.push_numbering(NumberingDef::default_outline());
    store.push_bullet(BulletDef {
        id: 1,
        bullet_char: "•".into(),
        checked_char: None,
        use_image: false,
        para_head: ParaHead {
            start: 0,
            level: 1,
            num_format: NumberFormatType::Digit,
            text: String::new(),
            checkable: false,
        },
    });
    for (heading_type, id_ref) in [(HeadingType::Number, 1), (HeadingType::Bullet, 1)] {
        let mut shape = HwpxParaShape::default();
        shape.heading_type = heading_type;
        shape.heading_id_ref = id_ref;
        store.push_para_shape(shape);
    }
    let text = |s: &str, shape| {
        Paragraph::with_runs(vec![Run::text(s, CharShapeIndex::new(0))], ParaShapeIndex::new(shape))
    };
    let cell = TableCell::new(vec![text("in cell", 2)], HwpUnit::from_mm(80.0).expect("width"));
    let table = Run::table(Table::new(vec![TableRow::new(vec![cell])]), CharShapeIndex::new(0));
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![text("first", 1), Paragraph::with_runs(vec![table], ParaShapeIndex::new(0))],
        PageSettings::a4(),
    ));
    let bytes = HwpxEncoder::encode(&doc.validate().expect("validate"), &store, &ImageStore::new())
        .expect("encode");

    let out = to_md(&bytes, &MdExportOptions::default().with_mode(MdMode::Lossy)).expect("to_md");

    assert!(out.markdown.starts_with("1. first\n"), "{}", out.markdown);
    let lost: Vec<_> = out
        .warnings
        .iter()
        .map(|w| w.info())
        .filter(|w| w.code == "LIST_SEMANTICS_LOST")
        .map(|w| w.message)
        .collect();
    assert_eq!(lost.len(), 1, "{lost:?}");
    assert!(
        lost[0].contains("section 0, paragraphs[1].runs[0].table.rows[0].cells[0].paragraphs[0]"),
        "{}",
        lost[0]
    );
}

// 이것을 실패시키는 것: Markdown export에서 새 경고를 meta로 전달하지 않기.
#[test]
fn rejected_link_reports_keep_original_paths_in_export_meta() {
    use hwpforge::ops::{
        convert_md, from_json, to_json, ConvertMdOptions, FromJsonOptions, ToJsonOptions,
    };
    let base = convert_md("A", None, &ConvertMdOptions::default()).unwrap().bytes;
    let mut value =
        serde_json::to_value(to_json(&base, &ToJsonOptions::default()).unwrap().exported).unwrap();
    value["document"]["sections"][0]["paragraphs"][0]["runs"][0]["content"] =
        serde_json::json!({"Control":{"Hyperlink":{"text":"A","url":"https://e.invalid/a b"}}});
    let bytes = from_json(&value.to_string(), &FromJsonOptions::default()).unwrap().bytes;
    for mode in [MdMode::Styled, MdMode::Lossy] {
        let out = to_md(&bytes, &MdExportOptions::default().with_mode(mode)).unwrap();
        assert_eq!(out.markdown, "A");
        let warnings = out.meta().warnings;
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].code, "REPRESENTATION_LOST");
        assert_eq!(warnings[0].message,"Markdown write representation lost: kind=hyperlink, reason=url_not_allowed, locations=[section 0: paragraphs[0].runs[0]]");
    }
}

// 이것을 실패시키는 것: 수식 종류 손실 기록을 제거하기.
#[test]
fn equation_representation_reports_reach_export_meta() {
    const EXPECTED_STYLED_MESSAGE: &str = "Markdown write representation lost: kind=equation, reason=kind_projected_to_text, locations=[section 0: paragraphs[0].runs[0]]";
    const EXPECTED_LOSSY_MESSAGE: &str = "Markdown write representation lost: kind=equation, reason=omitted, locations=[section 0: paragraphs[0].runs[0]]";

    use hwpforge::ops::{
        convert_md, from_json, to_json, ConvertMdOptions, FromJsonOptions, ToJsonOptions,
    };
    let base = convert_md("A", None, &ConvertMdOptions::default()).unwrap().bytes;
    let mut value =
        serde_json::to_value(to_json(&base, &ToJsonOptions::default()).unwrap().exported).unwrap();
    value["document"]["sections"][0]["paragraphs"][0]["runs"][0]["content"] = serde_json::json!({
        "Control": {
            "Equation": {
                "script": "x",
                "width": 1000,
                "height": 1000,
                "base_line": 70,
                "text_color": 0,
                "font": "HancomEQN"
            }
        }
    });

    let bytes = from_json(&value.to_string(), &FromJsonOptions::default()).unwrap().bytes;
    for (mode, text, message) in [
        (MdMode::Styled, "$x$", EXPECTED_STYLED_MESSAGE),
        (MdMode::Lossy, "", EXPECTED_LOSSY_MESSAGE),
    ] {
        let out = to_md(&bytes, &MdExportOptions::default().with_mode(mode)).unwrap();
        assert_eq!(out.markdown, text);
        let warnings = out.meta().warnings;
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].code, "REPRESENTATION_LOST");
        assert_eq!(warnings[0].message, message);
    }
}

// 이것을 실패시키는 것: 빈 주석 생략 또는 손실 경고 기록을 제거하기.
#[test]
fn empty_note_omission_reaches_export_meta() {
    const EXPECTED_FOOTNOTE_MESSAGE: &str = "Markdown write representation lost: kind=footnote, reason=empty_note, locations=[section 0: paragraphs[0].runs[1]]";
    const EXPECTED_ENDNOTE_MESSAGE: &str = "Markdown write representation lost: kind=endnote, reason=empty_note, locations=[section 0: paragraphs[0].runs[1]]";

    use hwpforge::ops::{convert_md, from_json, to_json};
    for (tag, message, lossy) in [
        ("Footnote", EXPECTED_FOOTNOTE_MESSAGE, "BEFORE(footnote: )AFTER"),
        ("Endnote", EXPECTED_ENDNOTE_MESSAGE, "BEFORE(endnote: )AFTER"),
    ] {
        let base = convert_md("A", None, &Default::default()).unwrap().bytes;
        let mut value =
            serde_json::to_value(to_json(&base, &Default::default()).unwrap().exported).unwrap();
        let p = &mut value["document"]["sections"][0]["paragraphs"][0];
        let mut before = p["runs"][0].clone();
        before["content"] = serde_json::json!({"Text":"BEFORE"});
        let mut after = before.clone();
        after["content"] = serde_json::json!({"Text":"AFTER"});
        let mut inner = p.clone();
        inner["runs"] = serde_json::json!([{ "content":{"Text":" \t"},"char_shape_id":0 }]);
        let mut note = before.clone();
        note["content"] = serde_json::json!({"Control":{tag:{"paragraphs":[inner]}}});
        p["runs"] = serde_json::json!([before, note, after]);
        let bytes = from_json(&value.to_string(), &Default::default()).unwrap().bytes;
        let out = to_md(&bytes, &MdExportOptions::default()).unwrap();
        assert_eq!(out.markdown, "BEFOREAFTER");
        let warnings = out.meta().warnings;
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].code, "REPRESENTATION_LOST");
        assert_eq!(warnings[0].message, message);
        assert_eq!(
            to_md(&bytes, &MdExportOptions::default().with_mode(MdMode::Lossy)).unwrap().markdown,
            lossy
        );
    }
}

// 이것을 실패시키는 것: Markdown 본문에 빠진 그림 경고 표시를 넣기.
#[test]
fn to_md_reports_a_missing_picture_and_keeps_the_markdown() {
    let base = fixtures::repo_fixture("images/f6-dangling-image.hwpx");
    for (mode, expected) in [
        (
            MdMode::Styled,
            r###"정상 그림:  ![image1](images/image1.png)

끊긴 그림(image2 없음):  ![image2](images/image2)

끝 문단"###,
        ),
        (
            MdMode::Lossy,
            r###"정상 그림:  ![image1](BinData/image1)

끊긴 그림(image2 없음):  ![image2](BinData/image2)

끝 문단"###,
        ),
        (
            MdMode::Lossless,
            r###"---
metadata:
  format: lossless
---

<section data-index="0" data-width-unit="59528" data-height-unit="84189" data-margin-left-unit="5669" data-margin-right-unit="5669" data-margin-top-unit="5669" data-margin-bottom-unit="5669" data-header-margin-unit="2835" data-footer-margin-unit="2835" data-width-mm="210.00" data-height-mm="297.00" data-margin-left-mm="20.00" data-margin-right-mm="20.00" data-margin-top-mm="20.00" data-margin-bottom-mm="20.00" data-header-margin-mm="10.00" data-footer-margin-mm="10.00">
<p data-para-shape="0"><span data-char-shape="0">정상 그림: </span><img data-char-shape="0" src="BinData/image1" alt="BinData/image1" data-format="image1" data-format-raw="image1" data-width-unit="8504" data-height-unit="5669" data-width-mm="30.00" data-height-mm="20.00" data-text-wrap="TopAndBottom" data-text-flow="BothSides" data-treat-as-char="true" data-flow-with-text="false" data-allow-overlap="false" data-vert-rel-to="Para" data-horz-rel-to="Para" data-vert-offset-unit="0" data-horz-offset-unit="0" data-vert-offset-mm="0.00" data-horz-offset-mm="0.00" data-vert-align="TOP" data-horz-align="LEFT" data-affect-line-spacing="false" data-hold-anchor="false" /></p>
<p data-para-shape="0"><span data-char-shape="0">끊긴 그림(image2 없음): </span><img data-char-shape="0" src="BinData/image2" alt="BinData/image2" data-format="image2" data-format-raw="image2" data-width-unit="8504" data-height-unit="5669" data-width-mm="30.00" data-height-mm="20.00" data-text-wrap="TopAndBottom" data-text-flow="BothSides" data-treat-as-char="true" data-flow-with-text="false" data-allow-overlap="false" data-vert-rel-to="Para" data-horz-rel-to="Para" data-vert-offset-unit="0" data-horz-offset-unit="0" data-vert-offset-mm="0.00" data-horz-offset-mm="0.00" data-vert-align="TOP" data-horz-align="LEFT" data-affect-line-spacing="false" data-hold-anchor="false" /></p>
<p data-para-shape="0"><span data-char-shape="0">끝 문단</span></p>
</section>
"###,
        ),
    ] {
        let out = to_md(&base, &MdExportOptions::default().with_mode(mode)).unwrap();
        assert_eq!(out.markdown, expected, "{mode:?}");
        assert_eq!(
            out.meta().warnings.iter().filter(|w| w.code == "IMAGE_REFERENCE_UNRESOLVED").count(),
            1,
            "{mode:?}"
        );
    }
}
