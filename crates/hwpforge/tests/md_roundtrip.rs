#![cfg(feature = "ops-md")]
#[path = "support/md_cases.rs"]
mod cases;
#[path = "support/md_semantics.rs"]
mod semantics;
use hwpforge::blueprint::builtins::builtin_default;
use hwpforge::core::{classify_paragraph, Control, Document, Draft, ParaKind, Run, StyleLookup};
use hwpforge::hwpx::{
    style_store::HwpxStyleStore, HancomStyleSet, HwpxRegistryBridge, HwpxStyleLookup,
};
use hwpforge::md::{MdDecoder, MdEncoder};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn write_loss(kind: &'static str, reason: &'static str, path: &str) -> hwpforge::md::MdWarning {
    hwpforge::md::MdWarning::RepresentationLost {
        kind,
        reason,
        paths: vec![hwpforge::core::node_path::CorePath::new(0, path)],
        range: None,
    }
}

fn observed(
    document: &Document<Draft>,
    store: &HwpxStyleStore,
    images: &hwpforge::core::ImageStore,
) -> Value {
    let lookup = HwpxStyleLookup::new(store, images);
    let chars = (0..store.char_shape_count())
        .map(|i| {
            let id = hwpforge::foundation::CharShapeIndex::new(i);
            (
                i as u64,
                json!({
                    "bold":lookup.char_bold(id),
                    "italic":lookup.char_italic(id),
                    "underline":lookup.char_underline(id),
                    "underline_shape":store.char_shape(id).unwrap().underline_shape,
                    "strikeout":lookup.char_strikeout(id),
                    "superscript":lookup.char_superscript(id),
                    "subscript":lookup.char_subscript(id),
                    "text_color":lookup.char_text_color(id),
                    "font":lookup.char_font_axis_names(id),
                    "size":lookup.char_font_size(id)
                }),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut paras = BTreeMap::new();
    let mut styles = BTreeMap::new();
    fn resolve_images(
        value: &mut Value,
        lookup: &dyn StyleLookup,
        images: &mut BTreeMap<String, Vec<u8>>,
    ) {
        match value {
            Value::Object(map) => {
                if map.contains_key("width")
                    && map.contains_key("height")
                    && map.contains_key("format")
                {
                    if let Some(path) = map.get("path").and_then(Value::as_str).map(str::to_owned) {
                        if let (Some(filename), Some(bytes)) =
                            (lookup.image_resolve_filename(&path), lookup.image_data(&path))
                        {
                            images.insert(path.clone(), bytes.to_vec());
                            if map["format"]["Unknown"].as_str()
                                == Some(path.strip_prefix("BinData/").unwrap_or(&path))
                            {
                                map.insert(
                                    "format".into(),
                                    json!(hwpforge::core::image::ImageFormat::from_extension(
                                        filename
                                    )),
                                );
                            }
                        }
                    }
                }
                for child in map.values_mut() {
                    resolve_images(child, lookup, images);
                }
            }
            Value::Array(items) => {
                for item in items {
                    resolve_images(item, lookup, images);
                }
            }
            _ => {}
        }
    }
    fn paragraph_properties(
        value: &mut Value,
        lookup: &dyn StyleLookup,
        store: &HwpxStyleStore,
        chars: &BTreeMap<u64, Value>,
        paras: &mut BTreeMap<u64, Value>,
        styles: &mut BTreeMap<u64, Value>,
    ) {
        if value.get("runs").is_some() && value.get("para_shape_id").is_some() {
            let p: hwpforge::core::Paragraph = serde_json::from_value(value.clone()).unwrap();
            let mut list = json!(lookup.para_list(p.para_shape_id));
            if let Some(id) = list.get("bullet_id").and_then(Value::as_u64) {
                let mut definition =
                    json!(store.iter_bullets().nth(id as usize).expect("bullet reference"));
                definition.as_object_mut().unwrap().remove("id");
                list["bullet_id"] = definition;
            }
            if let Some(id) = list.get("numbering_id").and_then(Value::as_u64) {
                let mut definition =
                    json!(store.iter_numberings().nth(id as usize).expect("numbering reference"));
                definition.as_object_mut().unwrap().remove("id");
                list["numbering_id"] = definition;
            }
            value["role"] = json!(format!("{:?}", classify_paragraph(&p, lookup)));
            value["list"] = list;
            let shape = json!({
                "alignment":lookup.para_alignment(p.para_shape_id),
                "indent_left":lookup.para_indent_left(p.para_shape_id),
                "indent_first":lookup.para_indent_first_line(p.para_shape_id)
            });
            if let Some(previous) = paras.insert(p.para_shape_id.get() as u64, shape.clone()) {
                assert_eq!(previous, shape, "inconsistent paragraph shape");
            }
            if let Some(id) = p.style_ref {
                styles.insert(
                    id.get() as u64,
                    json!({
                        "heading":lookup.style_heading_level(id),
                        "char":lookup.style_char_shape(id).map(|id|chars[
                            &(id.get() as u64)
                        ].clone())
                    }),
                );
            }
        }
        match value {
            Value::Object(map) => map
                .values_mut()
                .for_each(|v| paragraph_properties(v, lookup, store, chars, paras, styles)),
            Value::Array(items) => items
                .iter_mut()
                .for_each(|v| paragraph_properties(v, lookup, store, chars, paras, styles)),
            _ => {}
        }
    }
    let mut value = serde_json::to_value(document).unwrap();
    paragraph_properties(&mut value, &lookup, store, &chars, &mut paras, &mut styles);
    let mut image_values = BTreeMap::new();
    resolve_images(&mut value, &lookup, &mut image_values);
    semantics::resolve_references(&mut value, &chars, &paras, &styles, &image_values);
    value
}

fn first_note(case: &str) -> (Document<Draft>, HwpxStyleStore, hwpforge::core::ImageStore) {
    let (mut doc, store, mut images) = cases::styled_seed();
    let body = doc.sections()[0].paragraphs[4].clone();
    let mut note = cases::text(&body, "");
    note.runs = match case {
        "table" => vec![cases::table(&body, "CELL")],
        "text_table" => {
            vec![Run::text("A\n\nB", body.runs[0].char_shape_id), cases::table(&body, "CELL")]
        }
        "table_text" => {
            vec![cases::table(&body, "CELL"), Run::text("TAIL", body.runs[0].char_shape_id)]
        }
        "break_table" => {
            vec![Run::text("\n", body.runs[0].char_shape_id), cases::table(&body, "CELL")]
        }
        "table_text_syntax" => vec![Run::text("A\n\n| a |\n| - |", body.runs[0].char_shape_id)],
        "break_only" => vec![Run::text("\n", body.runs[0].char_shape_id)],
        "art_only" => {
            let mut payload =
                cases::control_payloads().into_iter().find(|row| row.0 == "TextArt").unwrap().1;
            payload["TextArt"]["text"] = json!("DISPLAY");
            vec![Run::control(serde_json::from_value(payload).unwrap(), body.runs[0].char_shape_id)]
        }
        "picture_only" => {
            images.insert("image.png", cases::PNG.to_vec());
            vec![cases::picture(&body)]
        }
        "table_picture" => {
            images.insert("image.png", cases::PNG.to_vec());
            vec![cases::table(&body, "CELL"), cases::picture(&body)]
        }
        _ => panic!("{case}"),
    };
    assert_eq!(classify_paragraph(&note, &HwpxStyleLookup::new(&store, &images)), ParaKind::Body);
    let mut host = cases::text(&body, "BODY_BEFORE");
    host.runs.push(Run::control(Control::footnote(vec![note]), body.runs[0].char_shape_id));
    host.runs.push(Run::text("BODY_AFTER", body.runs[0].char_shape_id));
    doc.sections_mut()[0].paragraphs = vec![host];
    (doc, store, images)
}

fn read(
    output: &hwpforge::md::MdOutput,
    name: &str,
) -> Result<(Value, Vec<String>), hwpforge::md::MdError> {
    let mut decoded = MdDecoder::decode(&output.markdown, &builtin_default().unwrap())?;
    let mut warnings = decoded.warnings.iter().map(|w| format!("{w:?}")).collect::<Vec<_>>();
    let dir = cases::scratch(name);
    for (path, data) in &output.images {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }
    let images = if output.images.is_empty() {
        hwpforge::core::ImageStore::new()
    } else {
        let loaded = hwpforge::md::load_referenced_images(&mut decoded.document, Some(&dir));
        warnings.extend(loaded.warnings.iter().map(|w| format!("{w:?}")));
        assert_eq!(loaded.store.len(), output.images.len());
        loaded.store
    };
    let bridge =
        HwpxRegistryBridge::from_registry_with(&decoded.style_registry, HancomStyleSet::Modern)
            .unwrap();
    let doc = bridge.rebind_draft_document(decoded.document).unwrap();
    Ok((observed(&doc, bridge.style_store(), &images), warnings))
}
fn plain_value(template: &Value, text: &str, size: i32) -> Value {
    let mut p = template.clone();
    let mut run = p["runs"][0].clone();
    run["content"] = json!({"Text":text});
    run["char_shape_id"]["size"] = json!(size);
    p["runs"] = json!([run]);
    p["style_ref"]["char"]["size"] = json!(size);
    p
}
fn note_value(template: &Value, text: &str) -> Value {
    let mut p = plain_value(template, text, 900);
    p["para_shape_id"]["indent_first"] = json!({"unit":"hwpunit","value":-655});
    p
}
fn picture_value(template: &Value) -> Value {
    let mut p = plain_value(template, "", 1000);
    p["runs"][0]["content"] = json!({"Image":{
        "path":{"bytes":cases::PNG},"width":14173,"height":8504,"format":"Png","caption":null
    }});
    p
}
fn encode(
    doc: Document<Draft>,
    store: &HwpxStyleStore,
    images: &hwpforge::core::ImageStore,
) -> hwpforge::md::MdOutput {
    MdEncoder::encode_styled(&doc.validate().unwrap(), &HwpxStyleLookup::new(store, images))
}
fn decoded_table(template: &Value, text: &str) -> Value {
    let mut p = plain_value(template, "", 1000);
    let table = json!({
        "rows":[
            {
                "cells":[
                    {
                        "paragraphs":[
                            plain_value(template,
                            text,
                            1000)
                        ],
                        "col_span":1,
                        "row_span":1,
                        "width":48190,
                        "background":null
                    }
                ],
                "height":null,
                "is_header":false
            }
        ],
        "width":null,
        "caption":null,
        "page_break":"cell",
        "repeat_header":true,
        "out_margin":{
            "left":283,
            "right":283,
            "top":283,
            "bottom":1000
        }
    });
    p["runs"][0]["content"] = json!({"Table":table});
    p
}
fn assert_first_note(
    case: &str,
    markdown: &str,
    note_text: Option<&str>,
    body_tail: &[&str],
    table: Option<&str>,
) {
    let (doc, store, images) = first_note(case);
    let source = observed(&doc, &store, &images);
    let template = source["sections"][0]["paragraphs"][0].clone();
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, markdown);
    assert!(output.warnings.is_empty());
    assert!(output.images.is_empty());
    let (actual, warnings) = read(&output, case).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut expected = source.clone();
    let host = if let Some(note_text) = note_text {
        let mut host = plain_value(&template, "BODY_BEFORE", 1000);
        let mut note = host["runs"][0].clone();
        note["content"] = json!({"Control":{"Footnote":{"inst_id":null,"paragraphs":[note_value(&template,note_text)]}}});
        host["runs"] = json!([
            host["runs"][0].clone(),
            note,
            plain_value(&template, "BODY_AFTER", 1000)["runs"][0]
        ]);
        host
    } else {
        plain_value(&template, "BODY_BEFORE[^1]BODY_AFTER", 1000)
    };
    let mut paragraphs = vec![host];
    paragraphs.extend(body_tail.iter().map(|text| plain_value(&template, text, 1000)));
    if let Some(text) = table {
        paragraphs.push(decoded_table(&template, text));
    }
    expected["sections"][0]["paragraphs"] = json!(paragraphs);
    assert_eq!(actual, expected);
}

mod known_differences {
    use super::*;
    // 줄바꿈이 든 강조에는 표지가 글자로 남고, 빈 줄 뒤 글은 정의를 벗어난다.
    // 이것을 실패시키는 것: 줄바꿈 한 번 든 범위에도 태그 대체 적용.
    #[test]
    fn multiline_note_emphasis_leaves_markers_and_body_text() {
        for (context, expected) in [
            ("first_note", "BEFORE[^1]AFTER\n\n[^1]: **“혁신\n다음”**을"),
            ("endnote", "BEFORE[^e1]AFTER\n\n[^e1]: **“혁신\n다음”**을"),
        ] {
            let (mut doc, store, images) = markup_source(context, true);
            doc.for_each_paragraph_mut(|p| {
                for run in &mut p.runs {
                    if run.content.as_text() == Some("“혁신”") {
                        run.content = hwpforge::core::RunContent::Text("“혁신\n다음”".into());
                    }
                }
            });
            let output = encode(doc, &store, &images);
            assert_eq!(output.markdown, expected);
            assert!(output.warnings.is_empty());
            let (actual, warnings) = read(&output, "single_line_break_emphasis").unwrap();
            assert_eq!(warnings, Vec::<String>::new());
            assert_eq!(actual["sections"][0]["paragraphs"].as_array().unwrap().len(), 1);
            let note = markup_paragraph(&actual, context);
            assert_eq!(interpreted_runs(note), [("**“혁신 다음”**을".into(), false, false)]);
            let host = &actual["sections"][0]["paragraphs"][0];
            assert_eq!(host["runs"][0]["content"]["Text"], "BEFORE");
            assert_eq!(host["runs"][2]["content"]["Text"], "AFTER");
        }
        for raw in ["a\n\nb", "a\r\rb", "a\r\n\r\nb"] {
            for (kind, expected) in [
                ("footnote", "BEFORE[^1]AFTER\n\n[^1]: **a\n\nb**"),
                ("endnote", "BEFORE[^e1]AFTER\n\n[^e1]: **a\n\nb**"),
            ] {
                let (doc, store, images) = note_source(kind, raw, true, false, false);
                let output = encode(doc, &store, &images);
                assert_eq!(output.markdown, expected);
                assert!(output.warnings.is_empty());
                let (actual, warnings) = read(&output, "multiline_note_emphasis").unwrap();
                assert_eq!(warnings, Vec::<String>::new());
                let ps = actual["sections"][0]["paragraphs"].as_array().unwrap();
                assert_eq!(ps.len(), 2);
                let control = if kind == "footnote" { "Footnote" } else { "Endnote" };
                let note = &ps[0]["runs"][1]["content"]["Control"][control]["paragraphs"];
                assert_eq!(note.as_array().unwrap().len(), 1);
                assert_eq!(interpreted_runs(&note[0]), [("**a".into(), false, false)]);
                assert_eq!(interpreted_runs(&ps[1]), [("b**".into(), false, false)]);
                assert_eq!(ps[0]["runs"][0]["content"]["Text"], "BEFORE");
                assert_eq!(ps[0]["runs"][2]["content"]["Text"], "AFTER");
            }
        }
    }
    // 현재 제목 템플릿의 굵기가 원문의 비굵은 run에도 적용된다.
    // 이것을 실패시키는 것: 작성기에서 제목 표지를 생략해 제목 기본 굵기 제거.
    #[test]
    fn plain_runs_in_headings_read_back_bold() {
        for (quoted, expected) in [
            (true, vec![("“혁신”을".to_owned(), true, false)]),
            (false, vec![("ab".to_owned(), true, false), ("cd".to_owned(), true, true)]),
        ] {
            let (doc, store, images) = markup_source("heading", quoted);
            let output = encode(doc, &store, &images);
            assert!(output.warnings.is_empty());
            let (actual, warnings) = read(&output, "heading_plain_run").unwrap();
            assert!(warnings.is_empty());
            assert_eq!(interpreted_runs(markup_paragraph(&actual, "heading")), expected);
        }
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 글상자 안 표의 CELL을 CELX로 바꾸기.

    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 둘째 문단의 chart 주석을 평문으로 바꾸기.
    #[test]
    fn an_omitted_second_note_paragraph_disappears() {
        assert_definition(
            "R[^a]\n\n[^a]: A\n\n    <!-- chart -->\n",
            &["A"],
            1,
            hwpforge::md::MdWarning::ContentLost { kind: "chart" },
            "second paragraph",
        );
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 표 칸 sentinel 한 글자를 바꾸기.
    #[test]
    fn first_note_table_becomes_text() {
        assert_first_note(
            "table",
            "BODY\\_BEFORE[^1]BODY\\_AFTER\n\n[^1]: | CELL |\n| --- |",
            Some("| CELL | | --- |"),
            &[],
            None,
        );
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 표 앞 두 번째 글 B를 C로 바꾸기.
    #[test]
    fn first_note_text_and_table_escape_to_body() {
        assert_first_note(
            "text_table",
            "BODY\\_BEFORE[^1]BODY\\_AFTER\n\n[^1]: A\n\nB\n| CELL |\n| --- |",
            Some("A"),
            &["B"],
            Some("CELL"),
        );
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 표 뒤 글 sentinel을 바꾸기.
    #[test]
    fn first_note_table_followed_by_text_becomes_text() {
        assert_first_note(
            "table_text",
            "BODY\\_BEFORE[^1]BODY\\_AFTER\n\n[^1]: | CELL |\n| --- |TAIL",
            Some("| CELL | | --- |TAIL"),
            &[],
            None,
        );
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 선행 LF를 유지하고 표 칸 sentinel 한 글자를 바꾸기.
    #[test]
    fn first_note_line_break_before_table_is_lost() {
        assert_first_note(
            "break_table",
            "BODY\\_BEFORE[^1]BODY\\_AFTER\n\n[^1]: | CELL |\n| --- |",
            Some("| CELL | | --- |"),
            &[],
            None,
        );
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 주석의 LF를 X로 바꾸기.
    #[test]
    fn line_break_only_note_leaves_literal_reference() {
        assert_first_note("break_only", "BODY\\_BEFORE[^1]BODY\\_AFTER", None, &[], None);
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 자산과 참조를 유지하고 표와 그림의 순서만 바꾸기.
    #[test]
    fn first_note_table_and_picture_output_is_rejected() {
        const MARKDOWN: &str =
            "BODY\\_BEFORE[^1]BODY\\_AFTER\n\n[^1]: | CELL |\n| --- | ![image](images/image.png)";

        let (doc, store, images) = first_note("table_picture");
        let note = &doc.sections()[0].paragraphs[0].runs[1].content.as_control().unwrap();
        let Control::Footnote { paragraphs, .. } = note else { panic!() };
        assert_eq!(paragraphs[0].runs.iter().filter(|r| r.content.is_table()).count(), 1);
        assert_eq!(paragraphs[0].runs.iter().filter(|r| r.content.is_image()).count(), 1);
        assert_eq!(images.get("image.png"), Some(cases::PNG));
        let output = encode(doc, &store, &images);
        assert_eq!(output.markdown, MARKDOWN);
        assert!(output.warnings.is_empty());
        assert_eq!(output.images.len(), 1);
        assert_eq!(output.images["images/image.png"], cases::PNG);
        let error = read(&output, "table_picture").unwrap_err();
        assert_eq!(error.code(), hwpforge::md::MdErrorCode::UnsupportedStructure);
        let hwpforge::md::MdError::UnsupportedStructure { detail } = error else { panic!() };
        assert!(detail.starts_with("unsupported markdown feature: Start(Image"), "{detail}");
        assert!(detail.ends_with(" in footnote definition"), "{detail}");
    }

    // 현재 남아 있는 가장자리 밑줄과 공백의 굵기·취소선 손실을 고정한다.
    // 이것을 실패시키는 것: 가장자리 밑줄 공백 보존 · 공백에 취소선 태그도 적용하기.
    #[test]
    fn edge_and_non_underline_whitespace_formats_are_lost() {
        assert_behavior("underlined_edge", "A ", &["/sections/0/paragraphs/0/runs"], &[]);
        for format in ["bold", "strike"] {
            let (doc, store, images) = spaces_source("body", " ", format, false);
            let output = encode(doc, &store, &images);
            assert_eq!(output.markdown, "A B");
            assert!(output.warnings.is_empty());
            let (actual, warnings) = read(&output, "remaining_space_formats").unwrap();
            assert!(warnings.is_empty());
            let runs = actual["sections"][0]["paragraphs"][0]["runs"].as_array().unwrap();
            assert_eq!(runs.len(), 1);
            assert_eq!(runs[0]["content"]["Text"], "A B");
            assert_eq!(runs[0]["char_shape_id"]["bold"], false);
            assert_eq!(runs[0]["char_shape_id"]["strikeout"], false);
        }
        let (doc, store, images) = spaces_source("body", " ", "underline-strike", false);
        let output = encode(doc, &store, &images);
        assert_eq!(output.markdown, "A<u> </u>B");
        let (actual, warnings) = read(&output, "space_formats").unwrap();
        assert!(output.warnings.is_empty());
        assert!(warnings.is_empty());
        let r = &actual["sections"][0]["paragraphs"][0]["runs"][1];
        assert_eq!(r["char_shape_id"]["strikeout"], false);
        assert_eq!(r["char_shape_id"]["bold"], false);
        let (doc, store, images) = spaces_source("body", " ", "underline", true);
        let output = encode(doc, &store, &images);
        assert_eq!(output.markdown, "A ");
        assert!(output.warnings.is_empty());
        let (actual, warnings) = read(&output, "space_edges").unwrap();
        assert!(warnings.is_empty());
        assert_eq!(actual["sections"][0]["paragraphs"][0]["runs"][0]["content"]["Text"], "A");
        let (mut doc, store, images) = spaces_source("body", " ", "underline", false);
        let p = &mut doc.sections_mut()[0].paragraphs[0];
        let id = p.runs[1].char_shape_id;
        p.runs = vec![Run::text(" A ", id)];
        assert_eq!(encode(doc, &store, &images).markdown, "<u>A</u> ");
    }

    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 그림 각주를 일반 글로 바꾸기.
    #[test]
    fn text_art_notes_leave_references_and_picture_notes_are_rejected() {
        {
            let name = "picture_only";
            let (doc, store, images) = first_note(name);
            let source = observed(&doc, &store, &images);
            let note = &source["sections"][0]["paragraphs"][0]["runs"][1]["content"]["Control"]
                ["Footnote"]["paragraphs"][0];
            assert_eq!(note["runs"][0]["content"]["Image"]["path"]["bytes"], json!(cases::PNG));
            let output = encode(doc, &store, &images);
            assert!(output.warnings.is_empty());

            assert_eq!(
                output.markdown,
                "BODY\\_BEFORE[^1]BODY\\_AFTER\n\n[^1]: ![image](images/image.png)"
            );
            assert_eq!(output.images.len(), 1);
            assert_eq!(output.images["images/image.png"], cases::PNG);
            let error = read(&output, name).unwrap_err();
            assert_unsupported(
                error,
                "unsupported markdown feature: Start(Image",
                " in footnote definition",
                name,
            );
        }
    }

    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 정의 블록 하나를 평문 문단으로 바꾸기.
    #[test]
    fn block_definitions_are_rejected() {
        for (name, block, feature) in [
            ("table", "| a |\n    | - |", "unsupported markdown feature: Start(Table"),
            ("list", "- ITEM", "unsupported markdown feature: Start(List"),
            ("quote", "> QUOTE", "unsupported markdown feature: Start(BlockQuote"),
            ("code", "```\n    CODE\n    ```", "unsupported markdown feature: Start(CodeBlock"),
        ] {
            let input = format!("BEFORE R[^a] AFTER\n\n[^a]:\n    {block}\n");
            let error = MdDecoder::decode_with_default(&input).unwrap_err();
            assert_unsupported(error, feature, " in footnote definition", name);
        }
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 일반 HTML 주석의 생략 성공은 별도로 검사하며, 그림·빈 줄 정의의 거부는 유지한다.
    // 이것을 실패시키는 것: 그림 정의 또는 빈 줄 정의를 평문으로 바꾸기.
    #[test]
    fn comment_picture_and_line_break_definitions_are_rejected() {
        assert_unsupported(
            MdDecoder::decode_with_default("R[^a]\n\n[^a]: ![image](image.png)\n").unwrap_err(),
            "unsupported markdown feature: Start(Image",
            " in footnote definition",
            "picture",
        );
        assert_read_error(
            "R[^a]\n\n[^a]: <br>\n",
            hwpforge::md::MdErrorCode::EmptyNoteDefinition,
            "EmptyNoteDefinition { label: \"a\" }",
            "break",
        );
    }

    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: LF와 공백을 같은 것으로 비교하기.
    #[test]
    fn line_breaks_outside_cells_become_spaces() {
        for (name, markdown) in
            [("lf_body", "A\nB"), ("lf_heading", "# A B"), ("lf_list", "- A\n  B")]
        {
            assert_behavior(name, markdown, &["/sections/0/paragraphs/0/runs/0/content/Text"], &[]);
        }
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 쪽 나누기로 늘어난 문단 수 차이를 비교에서 제외하기.
    #[test]
    fn page_break_becomes_a_text_paragraph() {
        assert_behavior("page_break", "---\n\nBODY", &["/sections/0/paragraphs"], &[]);
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: title 속성을 비교에서 제외하기.
    #[test]
    fn document_metadata_is_not_written() {
        assert_behavior("metadata", "BODY", &["/metadata/author", "/metadata/title"], &[]);
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 제목 역할의 비교를 제외하기.
    #[test]
    fn table_and_picture_headings_lose_their_role() {
        assert_behavior(
            "heading_table",
            "| CELL |\n| --- |",
            &[
                "/sections/0/paragraphs/0/heading_level",
                "/sections/0/paragraphs/0/list",
                "/sections/0/paragraphs/0/para_shape_id/alignment",
                "/sections/0/paragraphs/0/role",
                "/sections/0/paragraphs/0/runs/0/content/Table/out_margin",
                "/sections/0/paragraphs/0/runs/0/content/Table/rows/0/cells/0/width",
                "/sections/0/paragraphs/0/style_ref/char/bold",
                "/sections/0/paragraphs/0/style_ref/char/size",
                "/sections/0/paragraphs/0/style_ref/heading",
            ],
            &[],
        );
        assert_behavior(
            "heading_picture",
            "![image](images/image.png)",
            &[
                "/sections/0/paragraphs/0/heading_level",
                "/sections/0/paragraphs/0/list",
                "/sections/0/paragraphs/0/para_shape_id/alignment",
                "/sections/0/paragraphs/0/role",
                "/sections/0/paragraphs/0/runs/0/content/Image/height",
                "/sections/0/paragraphs/0/runs/0/content/Image/width",
                "/sections/0/paragraphs/0/style_ref/char/bold",
                "/sections/0/paragraphs/0/style_ref/char/size",
                "/sections/0/paragraphs/0/style_ref/heading",
            ],
            &[],
        );
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: column_break 속성을 비교에서 제외하기.
    #[test]
    fn column_breaks_in_body_and_cells_are_lost() {
        const TABLE_CELL_COLUMN_BREAK_PATH: &str = "/sections/0/paragraphs/0/runs/0/content/Table/rows/0/cells/0/paragraphs/0/column_break";

        assert_behavior("column_body", "BODY", &["/sections/0/paragraphs/0/column_break"], &[]);
        assert_behavior(
            "column_cell",
            "| CELL |\n| --- |",
            &[
                "/sections/0/paragraphs/0/runs/0/content/Table/out_margin",
                TABLE_CELL_COLUMN_BREAK_PATH,
                "/sections/0/paragraphs/0/runs/0/content/Table/rows/0/cells/0/width",
            ],
            &[],
        );
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 정규화 전 운반체 손실 위치 수집을 생략하기.

    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 밑줄 모양을 bool로 축약하기.
    #[test]
    fn double_wave_underline_becomes_solid() {
        assert_behavior(
            "doublewave",
            "<u>UNDERLINE</u>",
            &["/sections/0/paragraphs/0/runs/0/char_shape_id/underline_shape"],
            &[],
        );
    }

    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 원문의 표 뒤 탭 하나를 제거하기.
    #[test]
    fn table_trailing_tabs_change_read_structure() {
        const LIST_MARGIN_WARNING: &str = "ParagraphMeasureLost { definition: 26, field: \"margin_left\", measure: HwpUnit(HwpUnit(2000)) }";
        const FOOTNOTE_RUNS_PATH: &str =
            "/sections/0/paragraphs/0/runs/1/content/Control/Footnote/paragraphs/0/runs";
        const FOOTNOTE_STYLE_SIZE_PATH: &str = "/sections/0/paragraphs/0/runs/1/content/Control/Footnote/paragraphs/0/style_ref/char/size";

        const FOOTNOTE_INDENT_PATH: &str = "/sections/0/paragraphs/0/runs/1/content/Control/Footnote/paragraphs/0/para_shape_id/indent_first/value";

        assert_behavior(
            "table_tab_list",
            "- | CELL |\n  | --- |",
            &["/sections/0/paragraphs"],
            &[LIST_MARGIN_WARNING],
        );
        assert_behavior(
            "table_tab_note",
            "BODY[^1]\n\n[^1]: | CELL |\n| --- |",
            &[FOOTNOTE_INDENT_PATH, FOOTNOTE_RUNS_PATH, FOOTNOTE_STYLE_SIZE_PATH],
            &[],
        );
    }

    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 굵게 속성 수집을 생략하기.
    #[test]
    fn bold_notes_gain_note_size_and_indentation() {
        for kind in ["footnote", "endnote"] {
            for second in [false, true] {
                for split in [false, true] {
                    let (doc, store, images) = note_source(kind, "BOLD", true, second, split);
                    let mut source = observed(&doc, &store, &images);
                    semantics::normalize(&mut source);
                    let output = encode(doc, &store, &images);
                    let label = if kind == "footnote" { "1" } else { "e1" };
                    let body = if second { "FIRST\n\n    **BOLD**" } else { "**BOLD**" };
                    assert_eq!(
                        output.markdown,
                        format!("BEFORE[^{label}]AFTER\n\n[^{label}]: {body}")
                    );
                    assert!(output.warnings.is_empty());
                    let (actual, warnings) = read(&output, "note_emphasis").unwrap();
                    assert!(warnings.is_empty());
                    let texts = if second {
                        vec![("FIRST", false), ("BOLD", true)]
                    } else {
                        vec![("BOLD", true)]
                    };
                    let expected = expected_note(&source, kind, &texts);
                    assert_eq!(actual, expected);
                }
            }
        }
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 첫 캡션의 x를 y로 바꾸기.
    #[test]
    fn table_caption_moves_to_a_body_paragraph() {
        for (prefix, escaped, read_text) in [("# x", "\\# x", "# x"), ("> x", "&gt; x", "> x")] {
            assert_caption("table", prefix, escaped, read_text);
        }
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 첫 캡션의 x를 y로 바꾸기.
    #[test]
    fn picture_caption_moves_to_a_body_paragraph() {
        for (prefix, escaped, read_text) in [("# x", "\\# x", "# x"), ("> x", "&gt; x", "> x")] {
            assert_caption("picture", prefix, escaped, read_text);
        }
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 본문 sentinel 한 글자를 바꾸기.
    #[test]
    fn ops_body_round_trip_uses_the_default_preset_font() {
        assert_ops(
            "body",
            "SENTINEL",
            &[
                "/sections/0/paragraphs/0/runs/0/char_shape_id/font/0",
                "/sections/0/paragraphs/0/style_ref/char/font/0",
            ],
        );
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 목록의 checked 값을 바꾸기.
    #[test]
    fn ops_checked_lists_use_the_default_preset_font() {
        assert_ops(
            "list",
            "- [x] CHECK",
            &[
                "/sections/0/paragraphs/0/runs/0/char_shape_id/font/0",
                "/sections/0/paragraphs/0/style_ref/char/font/0",
            ],
        );
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 유효한 PNG payload를 다른 유효한 PNG로 바꾸기.
    #[test]
    fn ops_picture_round_trip_keeps_asset_bytes() {
        assert_ops(
            "picture",
            "![image1](images/image1.png)",
            &[
                "/sections/0/paragraphs/0/runs/0/char_shape_id/font/0",
                "/sections/0/paragraphs/0/runs/0/content/Image/height",
                "/sections/0/paragraphs/0/runs/0/content/Image/width",
                "/sections/0/paragraphs/0/style_ref/char/font/0",
            ],
        );
    }

    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 굵게 또는 유출 표지 관측을 수집하지 않기.
    #[test]
    fn bold_headings_change_size_and_captions_and_notes_move_styles() {
        for context in
            ["heading", "table_caption", "picture_caption", "cell_note", "generated_table"]
        {
            for split in [false, true] {
                assert_emphasis_context(context, split);
            }
        }
    }

    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: LF와 공백의 비교를 생략하기.
    #[test]
    fn line_breaks_in_containers_lose_structure_or_formatting() {
        const FOOTNOTE_RUN_SIZE_PATH: &str = "/sections/0/paragraphs/0/runs/1/content/Control/Footnote/paragraphs/0/runs/0/char_shape_id/size";
        const FOOTNOTE_RUN_TEXT_PATH: &str = "/sections/0/paragraphs/0/runs/1/content/Control/Footnote/paragraphs/0/runs/0/content/Text";
        const FOOTNOTE_STYLE_SIZE_PATH: &str = "/sections/0/paragraphs/0/runs/1/content/Control/Footnote/paragraphs/0/style_ref/char/size";
        const ENDNOTE_RUN_SIZE_PATH: &str = "/sections/0/paragraphs/0/runs/1/content/Control/Endnote/paragraphs/0/runs/0/char_shape_id/size";
        const ENDNOTE_RUN_TEXT_PATH: &str = "/sections/0/paragraphs/0/runs/1/content/Control/Endnote/paragraphs/0/runs/0/content/Text";
        const ENDNOTE_STYLE_SIZE_PATH: &str = "/sections/0/paragraphs/0/runs/1/content/Control/Endnote/paragraphs/0/style_ref/char/size";

        const FOOTNOTE_INDENT_PATH: &str = "/sections/0/paragraphs/0/runs/1/content/Control/Footnote/paragraphs/0/para_shape_id/indent_first/value";
        const ENDNOTE_INDENT_PATH: &str = "/sections/0/paragraphs/0/runs/1/content/Control/Endnote/paragraphs/0/para_shape_id/indent_first/value";

        for (context, markdown, paths) in [
            (
                "continuation",
                "- ITEM\n\n  A\n  B",
                vec!["/sections/0/paragraphs/1/runs/0/content/Text"],
            ),
            (
                "quote",
                "A\nB",
                vec![
                    "/sections/0/paragraphs/0/para_shape_id/alignment",
                    "/sections/0/paragraphs/0/para_shape_id/indent_left/value",
                    "/sections/0/paragraphs/0/runs/0/char_shape_id/italic",
                    "/sections/0/paragraphs/0/runs/0/char_shape_id/text_color",
                    "/sections/0/paragraphs/0/runs/0/content/Text",
                    "/sections/0/paragraphs/0/style_ref/char/italic",
                    "/sections/0/paragraphs/0/style_ref/char/text_color",
                ],
            ),
            ("caption", "| CELL |\n| --- |\n\nA\nB", vec!["/sections/0/paragraphs"]),
            (
                "textbox",
                "A\nB",
                vec![
                    "/sections/0/paragraphs/0/runs/0/content/Control",
                    "/sections/0/paragraphs/0/runs/0/content/Text",
                ],
            ),
            (
                "footnote",
                "BEFORE[^1]AFTER\n\n[^1]: A\nB",
                vec![
                    FOOTNOTE_INDENT_PATH,
                    FOOTNOTE_RUN_SIZE_PATH,
                    FOOTNOTE_RUN_TEXT_PATH,
                    FOOTNOTE_STYLE_SIZE_PATH,
                ],
            ),
            (
                "endnote",
                "BEFORE[^e1]AFTER\n\n[^e1]: A\nB",
                vec![
                    ENDNOTE_INDENT_PATH,
                    ENDNOTE_RUN_SIZE_PATH,
                    ENDNOTE_RUN_TEXT_PATH,
                    ENDNOTE_STYLE_SIZE_PATH,
                ],
            ),
        ] {
            assert_other_line_break(context, markdown, &paths);
        }
    }
}

fn assert_definition(
    input: &str,
    paragraphs: &[&str],
    references: usize,
    warning: hwpforge::md::MdWarning,
    name: &str,
) {
    let decoded = MdDecoder::decode_with_default(input).unwrap();
    assert_eq!(decoded.warnings, vec![warning]);
    let bridge =
        HwpxRegistryBridge::from_registry_with(&decoded.style_registry, HancomStyleSet::Modern)
            .unwrap();
    let document = bridge.rebind_draft_document(decoded.document).unwrap();
    let actual = observed(&document, bridge.style_store(), &hwpforge::core::ImageStore::new());
    let (seed, store, images) = cases::styled_seed();
    let mut expected = observed(&seed, &store, &images);
    let template = expected["sections"][0]["paragraphs"][4].clone();
    let mut body = plain_value(&template, "R", 1000);
    let mut runs = vec![];
    for i in 0..references {
        runs.push(plain_value(&template, if i == 0 { "R" } else { " S" }, 1000)["runs"][0].clone());
        let mut run = runs[0].clone();
        let note_paragraphs =
            paragraphs.iter().map(|text| note_value(&template, text)).collect::<Vec<_>>();
        run["content"] =
            json!({"Control": {"Footnote": {"inst_id": null, "paragraphs": note_paragraphs}}});
        runs.push(run);
    }
    body["runs"] = json!(runs);
    expected["sections"][0]["paragraphs"] = json!([body]);
    assert_eq!(actual, expected, "{name}");
}
fn assert_unsupported(error: hwpforge::md::MdError, prefix: &str, suffix: &str, name: &str) {
    assert_eq!(error.code(), hwpforge::md::MdErrorCode::UnsupportedStructure, "{name}");
    let hwpforge::md::MdError::UnsupportedStructure { detail } = error else { panic!("{error:?}") };
    assert!(detail.starts_with(prefix), "{name}: {detail}");
    assert!(detail.ends_with(suffix), "{name}: {detail}");
}
fn assert_read_error(input: &str, code: hwpforge::md::MdErrorCode, error: &str, name: &str) {
    let actual = MdDecoder::decode_with_default(input).unwrap_err();
    assert_eq!(actual.code(), code, "{name}");
    assert_eq!(format!("{actual:?}"), error, "{name}");
}

// 이것을 실패시키는 것: 생략 뒤 빈 문단 수 관측을 하나로 축약하기.
#[test]
fn omitted_note_comments_keep_empty_paragraph_counts() {
    const MARKDOWN: &str =
        "R[^a] S[^a]\n\n[^a]: <!-- chart -->\n\n    <br>\n\n    <br>\n\n    <br>\n";

    for (name, input, paragraphs, references, kind) in [
        ("chart", "R[^a]\n\n[^a]: <!-- chart -->\n", vec![""], 1, "chart"),
        ("memo", "R[^a]\n\n[^a]: <!-- memo: X -->\n", vec![""], 1, "memo"),
        (
            "between",
            "R[^a]\n\n[^a]: A\n\n    <!-- chart -->\n\n    B\n",
            vec!["A", "B"],
            1,
            "chart",
        ),
        ("chart_empty", "R[^a]\n\n[^a]: <!-- chart -->\n\n    \n", vec![""], 1, "chart"),
        (
            "three",
            "R[^a]\n\n[^a]: <!-- chart -->\n\n    <br>\n\n    <br>\n\n    <br>\n",
            vec!["\n", "\n", "\n"],
            1,
            "chart",
        ),
        ("three_repeated", MARKDOWN, vec!["\n", "\n", "\n"], 2, "chart"),
    ] {
        assert_definition(
            input,
            &paragraphs,
            references,
            hwpforge::md::MdWarning::ContentLost { kind },
            name,
        );
    }
    assert_definition(
        "R[^a]\n\n[^a]: <!-- ordinary -->\n\n    <br>\n\n    <br>\n\n    <br>\n",
        &["\n", "\n", "\n"],
        1,
        hwpforge::md::MdWarning::RepresentationLost {
            kind: "html_comment",
            reason: "comment_discarded",
            paths: vec![],
            range: Some(13..30),
        },
        "ordinary_three",
    );
}
// 이것을 실패시키는 것: 빈 정의에 비어 있지 않은 평문을 넣기.
#[test]
fn empty_note_definition_is_rejected() {
    assert_read_error(
        "R[^a]\n\n[^a]:\n",
        hwpforge::md::MdErrorCode::EmptyNoteDefinition,
        "EmptyNoteDefinition { label: \"a\" }",
        "empty",
    );
}

// 이것을 실패시키는 것: 빈 안쪽 정의를 비어 있지 않은 평문으로 바꾸기.
#[test]
fn omitted_outer_note_does_not_hide_empty_inner_definition() {
    assert_read_error(
        "R[^a]\n\n[^a]: <!-- chart -->[^b]\n\n[^b]:\n",
        hwpforge::md::MdErrorCode::EmptyNoteDefinition,
        "EmptyNoteDefinition { label: \"b\" }",
        "inner",
    );
}

struct BehaviorCase {
    doc: Document<Draft>,
    store: HwpxStyleStore,
    images: hwpforge::core::ImageStore,
    expected: Value,
}
fn flatten_line_break(expected: &mut Value, _template: &Value, _seed: &Value) {
    let mut p = expected["sections"][0]["paragraphs"][0].clone();
    p["runs"][0]["content"] = json!({"Text":"A B"});
    expected["sections"][0]["paragraphs"] = json!([p]);
}
fn remove_page_decoration(expected: &mut Value, template: &Value, key: &str) {
    expected["sections"][0].as_object_mut().unwrap().remove(key);
    expected["sections"][0]["paragraphs"] = json!([plain_value(template, "BODY", 1000)]);
}
fn behavior_case(name: &str) -> BehaviorCase {
    use hwpforge::core::{
        caption::{Caption, CaptionSide},
        section::{HeaderFooter, MasterPage},
    };
    use hwpforge::foundation::{ApplyPageType, HwpUnit, UnderlineShape, UnderlineType};
    let (mut doc, mut store, mut images) = cases::styled_seed();
    let seeds = doc.sections()[0].paragraphs.clone();
    let body = &seeds[4];
    let char_id = body.runs[0].char_shape_id;
    let mut p = cases::text(body, "BODY");
    let update_expected: fn(&mut Value, &Value, &Value);
    match name {
        "art" | "path" | "summary" | "date" => {
            let kind = match name {
                "art" => "TextArt",
                "path" => "PathField",
                "summary" => "UnknownSummary",
                _ => "DateCodeField",
            };
            let mut value = cases::control_payloads().into_iter().find(|r| r.0 == kind).unwrap().1;
            value[kind][if name == "art" { "text" } else { "display_text" }] = json!("DISPLAY");
            if name == "summary" {
                value[kind]["token"] = json!("$unknown");
            }
            let control: Control = serde_json::from_value(value).unwrap();
            p.runs = vec![Run::control(control, char_id)];
            update_expected = |expected, template, _seed| {
                let p = plain_value(template, "", 1000);
                expected["sections"][0]["paragraphs"] = json!([p]);
            };
        }
        "shape_caption" => {
            let mut shape = Control::text_box(
                vec![cases::text(body, "SHAPE")],
                HwpUnit::new(8000).unwrap(),
                HwpUnit::new(2000).unwrap(),
            );
            if let Control::TextBox { caption, .. } = &mut shape {
                *caption =
                    Some(Caption::new(vec![cases::text(body, "CAPTION")], CaptionSide::Bottom));
            }
            p.runs = vec![Run::control(shape, char_id)];
            update_expected = |expected, template, _seed| {
                let p = plain_value(template, "SHAPE", 1000);
                expected["sections"][0]["paragraphs"] = json!([p]);
            };
        }
        "lf_body" => {
            p = cases::text(body, "A\nB");
            update_expected = flatten_line_break;
        }
        "lf_heading" => {
            p = cases::text(&seeds[0], "A\nB");
            update_expected = flatten_line_break;
        }
        "lf_list" => {
            p = cases::text(&seeds[1], "A\nB");
            update_expected = flatten_line_break;
        }
        "page_break" => {
            p.page_break = true;
            update_expected = |expected, template, _seed| {
                expected["sections"][0]["paragraphs"] = json!([
                    plain_value(template, "---", 1000),
                    plain_value(template, "BODY", 1000)
                ]);
            };
        }
        "human_rule" => {
            p = cases::text(body, "---");
            update_expected = |expected, template, _seed| {
                let p = plain_value(template, "---", 1000);
                expected["sections"][0]["paragraphs"] = json!([p]);
            };
        }
        "metadata" => {
            let meta = doc.metadata_mut();
            meta.title = Some("TITLE".into());
            meta.author = Some("AUTHOR".into());
            update_expected = |expected, template, seed| {
                let p = {
                    expected["metadata"] = seed["metadata"].clone();
                    plain_value(template, "BODY", 1000)
                };
                expected["sections"][0]["paragraphs"] = json!([p]);
            };
        }
        "heading_table" => {
            p = cases::text(&seeds[0], "");
            p.runs = vec![cases::table(body, "CELL")];
            update_expected = |expected, template, _seed| {
                let p = decoded_table(template, "CELL");
                expected["sections"][0]["paragraphs"] = json!([p]);
            };
        }
        "heading_picture" => {
            p = cases::text(&seeds[0], "");
            p.runs = vec![cases::picture(body)];
            images.insert("image.png", cases::PNG.to_vec());
            update_expected = |expected, template, _seed| {
                let p = picture_value(template);
                expected["sections"][0]["paragraphs"] = json!([p]);
            };
        }
        "column_body" => {
            p.column_break = true;
            update_expected = |expected, template, _seed| {
                let p = plain_value(template, "BODY", 1000);
                expected["sections"][0]["paragraphs"] = json!([p]);
            };
        }
        "column_cell" => {
            let mut run = cases::table(body, "CELL");
            if let hwpforge::core::RunContent::Table(t) = &mut run.content {
                t.rows[0].cells[0].paragraphs[0].column_break = true;
            }
            p.runs = vec![run];
            update_expected = |expected, template, _seed| {
                let p = decoded_table(template, "CELL");
                expected["sections"][0]["paragraphs"] = json!([p]);
            };
        }
        "header" => {
            doc.sections_mut()[0].headers =
                vec![HeaderFooter::all_pages(vec![cases::text(body, "HEADER")])];
            update_expected = |expected, template, _seed| {
                remove_page_decoration(expected, template, "headers");
            };
        }
        "footer" => {
            doc.sections_mut()[0].footers =
                vec![HeaderFooter::all_pages(vec![cases::text(body, "FOOTER")])];
            update_expected = |expected, template, _seed| {
                remove_page_decoration(expected, template, "footers");
            };
        }
        "master" => {
            doc.sections_mut()[0].master_pages =
                Some(vec![MasterPage::new(ApplyPageType::Both, vec![cases::text(body, "MASTER")])]);
            update_expected = |expected, template, _seed| {
                remove_page_decoration(expected, template, "master_pages");
            };
        }
        "doublewave" => {
            let mut run = body
                .runs
                .iter()
                .find(|r| r.content.as_text() == Some("UNDERLINE"))
                .unwrap()
                .clone();
            let mut shape = store.char_shape(run.char_shape_id).unwrap().clone();
            shape.underline_type = UnderlineType::Bottom;
            shape.underline_shape = UnderlineShape::DoubleWave;
            run.char_shape_id = store.push_char_shape(shape);
            assert_eq!(
                store.char_shape(run.char_shape_id).unwrap().underline_type,
                UnderlineType::Bottom
            );
            assert_eq!(
                store.char_shape(run.char_shape_id).unwrap().underline_shape,
                UnderlineShape::DoubleWave
            );
            p.runs = vec![run];
            update_expected = |expected, _template, _seed| {
                let source = expected.clone();
                let p = {
                    let mut p = source["sections"][0]["paragraphs"][0].clone();
                    p["runs"][0]["char_shape_id"]["underline_shape"] = json!("Solid");
                    p
                };
                expected["sections"][0]["paragraphs"] = json!([p]);
            };
        }
        "underlined_space" | "underlined_edge" | "underlined_cell" | "underlined_html" => {
            let mut run = body
                .runs
                .iter()
                .find(|r| r.content.as_text() == Some("UNDERLINE"))
                .unwrap()
                .clone();
            run.content = hwpforge::core::RunContent::Text(" ".into());
            p.runs = if name == "underlined_edge" {
                vec![run.clone(), Run::text("A", char_id), run]
            } else {
                vec![Run::text("A", char_id), run, Run::text("B", char_id)]
            };
            if matches!(name, "underlined_cell" | "underlined_html") {
                let mut table = cases::table(body, "");
                if let hwpforge::core::RunContent::Table(t) = &mut table.content {
                    t.rows[0].cells[0].paragraphs = vec![p.clone()];
                    if name == "underlined_html" {
                        t.rows[0].cells[0].col_span = 2;
                    }
                }
                p = cases::text(body, "");
                p.runs = vec![table];
            }
            update_expected = if name == "underlined_space" {
                |expected, template, _seed| {
                    let p = plain_value(template, "A B", 1000);
                    expected["sections"][0]["paragraphs"] = json!([p]);
                }
            } else if name == "underlined_edge" {
                |expected, template, _seed| {
                    let p = plain_value(template, "A", 1000);
                    expected["sections"][0]["paragraphs"] = json!([p]);
                }
            } else if name == "underlined_cell" {
                |expected, template, _seed| {
                    let p = decoded_table(template, "A B");
                    expected["sections"][0]["paragraphs"] = json!([p]);
                }
            } else {
                |expected, template, _seed| {
                    let p = {
                        let mut p = decoded_table(template, "A B");
                        p["runs"][0]["content"]["Table"]["rows"][0]["cells"][0]["col_span"] =
                            json!(2);
                        p
                    };
                    expected["sections"][0]["paragraphs"] = json!([p]);
                }
            };
        }
        "quoted_bold" => {
            let mut bold =
                body.runs.iter().find(|r| r.content.as_text() == Some("BOLD")).unwrap().clone();
            bold.content = hwpforge::core::RunContent::Text("“혁신”".into());
            p.runs = vec![bold, Run::text("한글", char_id)];
            update_expected = |expected, template, _seed| {
                let p = plain_value(template, "“혁신”한글", 1000);
                expected["sections"][0]["paragraphs"] = json!([p]);
            };
        }
        "table_tab_body" | "table_tab_list" | "table_tab_note" => {
            let mut inside =
                cases::text(if name == "table_tab_list" { &seeds[1] } else { body }, "");
            inside.runs = vec![cases::table(body, "CELL"), Run::text("\t", char_id)];
            p = if name == "table_tab_note" {
                let mut host = cases::text(body, "BODY");
                host.runs.push(Run::control(Control::footnote(vec![inside]), char_id));
                host
            } else {
                inside
            };
            update_expected = if name == "table_tab_body" {
                |expected, template, _seed| {
                    let p = plain_value(template, "| CELL | | --- |", 1000);
                    expected["sections"][0]["paragraphs"] = json!([p]);
                }
            } else if name == "table_tab_list" {
                |expected, template, seed| {
                    {
                        let list = plain_value(&seed["sections"][0]["paragraphs"][1], "", 1000);
                        let mut table = decoded_table(template, "CELL");
                        table["para_shape_id"]["alignment"] = json!("Left");
                        table["para_shape_id"]["indent_left"] =
                            json!({"unit":"hwpunit","value":4000});
                        let data = &mut table["runs"][0]["content"]["Table"];
                        data["rows"][0]["cells"][0]["width"] = json!(44190);
                        data["placement"] = json!({
                            "text_wrap":"TopAndBottom",
                            "text_flow":"BothSides",
                            "treat_as_char":false,
                            "flow_with_text":true,
                            "allow_overlap":false,
                            "vert_rel_to":"Para",
                            "horz_rel_to":"Para",
                            "vert_offset":0,
                            "horz_offset":0,
                            "vert_align":"TOP",
                            "horz_align":"LEFT",
                            "affect_line_spacing":false,
                            "hold_anchor_and_so":false
                        });
                        expected["sections"][0]["paragraphs"] = json!([list, table]);
                    };
                }
            } else {
                |expected, template, _seed| {
                    let p = {
                        let mut p = plain_value(template, "BODY", 1000);
                        let mut run = p["runs"][0].clone();
                        run["content"] = json!({"Control":{"Footnote":{"inst_id":null,
                                    "paragraphs":[note_value(template,
                                        "| CELL | | --- |")]}}});
                        p["runs"].as_array_mut().unwrap().push(run);
                        p
                    };
                    expected["sections"][0]["paragraphs"] = json!([p]);
                }
            };
        }
        _ => panic!("{name}"),
    }
    let lookup = HwpxStyleLookup::new(&store, &images);
    let role = classify_paragraph(&p, &lookup);
    if matches!(name, "lf_heading" | "heading_table" | "heading_picture") {
        assert!(matches!(role, ParaKind::Heading { level: 1, .. }));
    } else if matches!(name, "lf_list" | "table_tab_list") {
        cases::assert_list(&p, &lookup, hwpforge::core::ListItemKind::Bullet, None);
    } else {
        assert_eq!(role, ParaKind::Body);
    }
    doc.sections_mut()[0].paragraphs = vec![p];
    let mut expected = observed(&doc, &store, &images);
    let (seed_doc, seed_store, seed_images) = cases::styled_seed();
    let seed = observed(&seed_doc, &seed_store, &seed_images);
    let template = &seed["sections"][0]["paragraphs"][4];
    update_expected(&mut expected, template, &seed);
    BehaviorCase { doc, store, images, expected }
}

fn assert_behavior(name: &str, markdown: &str, paths: &[&str], warnings: &[&str]) {
    let BehaviorCase { doc, store, images, expected } = behavior_case(name);
    let source = observed(&doc, &store, &images);
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, markdown, "{name}");
    assert_eq!(
        output.warnings.iter().map(|w| format!("{w:?}")).collect::<Vec<_>>(),
        warnings,
        "{name}"
    );
    let (actual, read_warnings) = read(&output, name).unwrap();
    assert!(read_warnings.is_empty());
    let diff = semantics::differences(&source, &actual);
    if matches!(name, "art" | "path" | "summary" | "date") {
        let control = diff.iter().find(|d| d.path.ends_with("/content/Control")).unwrap();
        let payload = control.expected.as_object().unwrap().values().next().unwrap();
        assert_eq!(
            payload.get("display_text").or_else(|| payload.get("text")).unwrap(),
            "DISPLAY",
            "{name}"
        );
    }
    if name == "shape_caption" {
        let control = diff.iter().find(|d| d.path.ends_with("/content/Control")).unwrap();
        assert_eq!(
            control.expected["TextBox"]["caption"]["paragraphs"][0]["runs"][0]["content"]["Text"],
            "CAPTION"
        );
    }
    assert_eq!(diff.iter().map(|d| d.path.as_str()).collect::<Vec<_>>(), paths, "{name}");
    assert_eq!(actual, expected, "{name}");
}

// 이것을 실패시키는 것: 사람이 쓴 수평선 글의 sentinel을 바꾸기.
#[test]
fn a_written_horizontal_rule_remains_text() {
    assert_behavior("human_rule", "\\---", &[], &[]);
}

fn caption_source(
    kind: &str,
    text: &str,
) -> (Document<Draft>, HwpxStyleStore, hwpforge::core::ImageStore) {
    use hwpforge::core::caption::{Caption, CaptionSide};
    let (mut doc, store, mut images) = cases::styled_seed();
    let body = doc.sections()[0].paragraphs[4].clone();
    let mut p = cases::text(&body, "");
    let caption = Caption::new(vec![cases::text(&body, text)], CaptionSide::Bottom);
    assert_eq!(
        classify_paragraph(&caption.paragraphs[0], &HwpxStyleLookup::new(&store, &images)),
        ParaKind::Body
    );
    p.runs = vec![match kind {
        "table" => {
            let mut run = cases::table(&body, "CELL");
            if let hwpforge::core::RunContent::Table(t) = &mut run.content {
                t.caption = Some(caption);
            }
            run
        }
        "picture" => {
            let mut run = cases::picture(&body);
            if let hwpforge::core::RunContent::Image(i) = &mut run.content {
                i.caption = Some(caption);
            }
            images.insert("image.png", cases::PNG.to_vec());
            run
        }
        _ => panic!(),
    }];
    doc.sections_mut()[0].paragraphs = vec![p];
    (doc, store, images)
}
fn note_source(
    kind: &str,
    text: &str,
    bold: bool,
    second: bool,
    split: bool,
) -> (Document<Draft>, HwpxStyleStore, hwpforge::core::ImageStore) {
    let (mut doc, store, images) = cases::styled_seed();
    let body = doc.sections()[0].paragraphs[4].clone();
    let mut note = cases::text(&body, text);
    if bold {
        let mut run =
            body.runs.iter().find(|r| r.content.as_text() == Some("BOLD")).unwrap().clone();
        run.content = hwpforge::core::RunContent::Text(text.into());
        note.runs = vec![run.clone()];
        if split {
            let (a, b) = text.split_at(text.len() / 2);
            note.runs[0].content = hwpforge::core::RunContent::Text(a.into());
            run.content = hwpforge::core::RunContent::Text(b.into());
            note.runs.push(run);
        }
        let lookup = HwpxStyleLookup::new(&store, &images);
        for run in &note.runs {
            assert_eq!(lookup.char_bold(run.char_shape_id), Some(true));
        }
    }
    let mut ps = vec![];
    if second {
        ps.push(cases::text(&body, "FIRST"));
    }
    ps.push(note);
    let control = if kind == "footnote" { Control::footnote(ps) } else { Control::endnote(ps) };
    let mut host = cases::text(&body, "BEFORE");
    host.runs.push(Run::control(control, body.runs[0].char_shape_id));
    host.runs.push(Run::text("AFTER", body.runs[0].char_shape_id));
    doc.sections_mut()[0].paragraphs = vec![host];
    (doc, store, images)
}
fn memo_source(annotation: bool) -> (Document<Draft>, HwpxStyleStore, hwpforge::core::ImageStore) {
    let (mut doc, store, images) = cases::styled_seed();
    let body = doc.sections()[0].paragraphs[4].clone();
    let id = body.runs[0].char_shape_id;
    let mut p = cases::text(&body, "");
    p.runs = if annotation {
        let mut start = hwpforge::core::control::FieldStart::default();
        start.id = "memo".into();
        start.kind = "MEMO".into();
        start.annotation = Some(vec![cases::text(&body, "MEMO")]);
        vec![
            Run::control(
                Control::FieldBoundary {
                    boundary: hwpforge::core::control::FieldBoundary::Start(Box::new(start)),
                },
                id,
            ),
            Run::text("ANCHOR", id),
            Run::control(
                Control::FieldBoundary {
                    boundary: hwpforge::core::control::FieldBoundary::End {
                        begin_id: "memo".into(),
                        field_id: String::new(),
                    },
                },
                id,
            ),
        ]
    } else {
        vec![Run::control(
            Control::memo_with_anchor(
                vec![cases::text(&body, "MEMO")],
                vec![Run::text("ANCHOR", id)],
            ),
            id,
        )]
    };
    let mut table = cases::table(&body, "");
    if let hwpforge::core::RunContent::Table(t) = &mut table.content {
        t.rows[0].cells[0].paragraphs = vec![p, cases::text(&body, "NORMAL")];
        t.rows[0].cells[0].col_span = 2;
    }
    let mut host = cases::text(&body, "");
    host.runs = vec![table];
    doc.sections_mut()[0].paragraphs = vec![host];
    (doc, store, images)
}

fn expected_note(source: &Value, kind: &str, texts: &[(&str, bool)]) -> Value {
    let mut expected = source.clone();
    let template = &source["sections"][0]["paragraphs"][0];
    let mut host = plain_value(template, "BEFORE", 1000);
    let mut note = host["runs"][0].clone();
    let paragraphs = texts
        .iter()
        .map(|(text, bold)| {
            let mut p = note_value(template, text);
            p["runs"][0]["char_shape_id"]["bold"] = json!(bold);
            p
        })
        .collect::<Vec<_>>();
    note["content"] = if kind == "footnote" {
        json!({"Control":{"Footnote":{"inst_id":null,"paragraphs":paragraphs}}})
    } else {
        json!({"Control":{"Endnote":{"inst_id":null,"paragraphs":paragraphs}}})
    };
    host["runs"] =
        json!([host["runs"][0].clone(), note, plain_value(template, "AFTER", 1000)["runs"][0]]);
    expected["sections"][0]["paragraphs"] = json!([host]);
    expected
}
fn assert_caption(kind: &str, prefix: &str, escaped: &str, read_text: &str) {
    let (doc, store, images) = caption_source(kind, prefix);
    let (seed, seed_store, seed_images) = cases::styled_seed();
    let seed = observed(&seed, &seed_store, &seed_images);
    let template = &seed["sections"][0]["paragraphs"][4];
    let mut expected = seed.clone();
    let main = match kind {
        "table" => decoded_table(template, "CELL"),
        "picture" => picture_value(template),
        _ => panic!(),
    };
    expected["sections"][0]["paragraphs"] = json!([main, plain_value(template, read_text, 1000)]);
    let output = encode(doc, &store, &images);
    let markdown = match kind {
        "table" => format!("| CELL |\n| --- |\n\n{escaped}"),
        "picture" => format!("![image](images/image.png)\n\n{escaped}"),
        _ => panic!(),
    };
    assert_eq!(output.markdown, markdown);
    assert_eq!(
        output.warnings,
        if kind == "table" {
            vec![write_loss(
                "table_caption",
                "container_flattened",
                "paragraphs[0].runs[0].table.caption",
            )]
        } else {
            vec![write_loss(
                "image_caption",
                "container_flattened",
                "paragraphs[0].runs[0].image.caption",
            )]
        }
    );
    let (actual, warnings) = read(&output, &format!("caption_{kind}")).unwrap();
    assert!(warnings.is_empty());
    assert_eq!(actual, expected);
}

fn ops_source(name: &str) -> (Document<Draft>, HwpxStyleStore, hwpforge::core::ImageStore) {
    let (mut doc, mut store, mut images) = cases::styled_seed();
    let body = doc.sections()[0].paragraphs[4].clone();
    let checked = true;
    let p = match name {
        "body" => cases::text(&body, "SENTINEL"),
        "list" => cases::text(&doc.sections()[0].paragraphs[3], "CHECK"),
        "picture" => {
            let mut p = cases::text(&body, "");
            let mut run = cases::picture(&body);
            if let hwpforge::core::RunContent::Image(i) = &mut run.content {
                i.path = "BinData/image1.png".into();
                i.placement = Some(hwpforge::core::ObjectPlacement::legacy_inline_defaults());
            }
            p.runs = vec![run];
            images.insert("image1.png", cases::PNG.to_vec());
            p
        }
        _ => panic!(),
    };
    doc.sections_mut()[0].paragraphs = vec![p];
    if name == "list" {
        let p = &doc.sections()[0].paragraphs[0];
        store.para_shape_mut(p.para_shape_id).unwrap().checked = checked;
        cases::assert_list(
            p,
            &HwpxStyleLookup::new(&store, &images),
            hwpforge::core::ListItemKind::Bullet,
            Some(checked),
        );
    } else {
        assert_eq!(
            classify_paragraph(
                &doc.sections()[0].paragraphs[0],
                &HwpxStyleLookup::new(&store, &images)
            ),
            ParaKind::Body
        );
    }
    let mut value = serde_json::to_value(&doc).unwrap();
    let section = &mut value["sections"][0];
    section["visibility"] = json!({
        "hide_first_header":false,
        "hide_first_footer":false,
        "hide_first_master_page":false,
        "hide_first_page_num":false,
        "hide_first_empty_line":false,
        "show_line_number":false,
        "border":"ShowAll",
        "fill":"ShowAll"
    });
    section["line_number_shape"] =
        json!({"restart_type":0,"count_by":0,"distance":0,"start_number":0});
    section["begin_num"] = json!({"page":0,"footnote":1,"endnote":1,"pic":0,"tbl":0,"equation":0});
    section["page_border_fills"] = json!(["BOTH", "EVEN", "ODD"].map(|apply_type| json!({
        "apply_type":apply_type,
        "border_fill_id":1,
        "text_border":"PAPER",
        "header_inside":false,
        "footer_inside":false,
        "fill_area":"PAPER",
        "offset":[
            1417,
            1417,
            1417,
            1417
        ]
    })));
    (serde_json::from_value(value).unwrap(), store, images)
}

fn assert_ops(name: &str, markdown: &str, paths: &[&str]) {
    use hwpforge::hwpx::{HwpxDecoder, HwpxEncoder};
    use hwpforge::ops::{
        convert::{convert_md, ConvertMdOptions},
        markdown::{to_md, MdExportOptions, MdMode},
    };
    let (doc, store, images) = ops_source(name);
    let source = observed(&doc, &store, &images);
    let bytes = HwpxEncoder::encode(&doc.validate().unwrap(), &store, &images).unwrap();
    let decoded = HwpxDecoder::decode(&bytes).unwrap();
    assert!(decoded.warnings.is_empty());
    assert_eq!(
        observed(&decoded.document, &decoded.style_store, &decoded.image_store),
        source,
        "source preparation"
    );
    let output = to_md(&bytes, &MdExportOptions::default().with_mode(MdMode::Styled)).unwrap();
    assert_eq!(output.markdown, markdown);
    assert!(output.warnings.is_empty());
    let dir = cases::scratch(&format!("ops_{name}"));
    for (path, data) in &output.images {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }
    assert_eq!(output.images.len(), usize::from(name == "picture"));
    if name == "picture" {
        assert_eq!(output.images["images/image1.png"], cases::PNG);
    }
    let converted = convert_md(&output.markdown, Some(&dir), &ConvertMdOptions::default()).unwrap();
    assert!(converted.warnings.is_empty());
    let result = HwpxDecoder::decode(&converted.bytes).unwrap();
    assert!(result.warnings.is_empty());
    let actual = observed(&result.document, &result.style_store, &result.image_store);
    let mut expected = source.clone();
    let p = &mut expected["sections"][0]["paragraphs"][0];
    p["runs"][0]["char_shape_id"]["font"] = json!(["함초롬돋움"]);
    p["style_ref"]["char"]["font"] = json!(["함초롬돋움"]);
    if name == "picture" {
        p["runs"][0]["content"]["Image"]["width"] = json!(14173);
        p["runs"][0]["content"]["Image"]["height"] = json!(8504);
    }
    let actual_diff = semantics::differences(&source, &actual);
    assert_eq!(actual_diff.iter().map(|d| d.path.as_str()).collect::<Vec<_>>(), paths);
    assert_eq!(actual, expected);
}

fn emphasis_source(
    context: &str,
    split: bool,
) -> (Document<Draft>, HwpxStyleStore, hwpforge::core::ImageStore) {
    let (mut doc, store, images) = if context == "table_caption" {
        caption_source("table", "BOLD")
    } else if context == "picture_caption" {
        caption_source("picture", "BOLD")
    } else {
        cases::styled_seed()
    };
    let (seed, _, _) = cases::styled_seed();
    let body = seed.sections()[0].paragraphs[4].clone();
    let mut bold = body.runs.iter().find(|r| r.content.as_text() == Some("BOLD")).unwrap().clone();
    let runs = if split {
        bold.content = hwpforge::core::RunContent::Text("BO".into());
        let mut tail = bold.clone();
        tail.content = hwpforge::core::RunContent::Text("LD".into());
        vec![bold, tail]
    } else {
        vec![bold]
    };
    if matches!(context, "table_caption" | "picture_caption") {
        let caption = match &mut doc.sections_mut()[0].paragraphs[0].runs[0].content {
            hwpforge::core::RunContent::Table(t) => t.caption.as_mut().unwrap(),
            hwpforge::core::RunContent::Image(i) => i.caption.as_mut().unwrap(),
            _ => panic!(),
        };
        caption.paragraphs[0].runs = runs;
    } else if context == "heading" {
        let mut heading = doc.sections()[0].paragraphs[0].clone();
        heading.runs = runs;
        doc.sections_mut()[0].paragraphs = vec![heading];
    } else {
        let mut note = cases::text(&body, "");
        note.runs = runs;
        let mut paragraphs = vec![note];
        if context == "generated_table" {
            let mut p = cases::text(&body, "");
            p.runs = vec![cases::table(&body, "CELL")];
            paragraphs.push(p);
        }
        let mut host = cases::text(&body, "BEFORE");
        host.runs.push(Run::control(Control::footnote(paragraphs), body.runs[0].char_shape_id));
        host.runs.push(Run::text("AFTER", body.runs[0].char_shape_id));
        if context == "cell_note" {
            let mut table = cases::table(&body, "");
            if let hwpforge::core::RunContent::Table(t) = &mut table.content {
                t.rows[0].cells[0].col_span = 2;
                t.rows[0].cells[0].paragraphs = vec![host];
            }
            host = cases::text(&body, "");
            host.runs = vec![table];
        }
        doc.sections_mut()[0].paragraphs = vec![host];
    }
    let lookup = HwpxStyleLookup::new(&store, &images);
    doc.for_each_paragraph(|p| {
        for run in &p.runs {
            if matches!(run.content.as_text(), Some("BOLD" | "BO" | "LD")) {
                assert_eq!(lookup.char_bold(run.char_shape_id), Some(true));
            }
        }
    });
    (doc, store, images)
}

fn assert_emphasis_context(context: &str, split: bool) {
    const CELL_FOOTNOTE_PARAGRAPH_PATH: &str = "/sections/0/paragraphs/0/runs/0/content/Table/rows/0/cells/0/paragraphs/0/runs/1/content/Control/Footnote/paragraphs/0";
    const EXPECTED_MARKDOWN: &str = "<table>\n<tbody>\n<tr>\n  <td colspan=\"2\">BEFORE[^1]AFTER</td>\n</tr>\n</tbody>\n</table>\n\n[^1]: **BOLD**";

    let (doc, store, images) = emphasis_source(context, split);
    let mut source = observed(&doc, &store, &images);
    semantics::normalize(&mut source);
    let path = match context {
        "heading" => "/sections/0/paragraphs/0",
        "table_caption" => "/sections/0/paragraphs/0/runs/0/content/Table/caption/paragraphs/0",
        "picture_caption" => "/sections/0/paragraphs/0/runs/0/content/Image/caption/paragraphs/0",
        "cell_note" => CELL_FOOTNOTE_PARAGRAPH_PATH,
        "generated_table" => {
            "/sections/0/paragraphs/0/runs/1/content/Control/Footnote/paragraphs/0"
        }
        _ => panic!(),
    };
    assert_eq!(source.pointer(path).unwrap()["runs"][0]["char_shape_id"]["bold"], true);
    let output = encode(doc, &store, &images);
    assert_eq!(
        output.warnings,
        match context {
            "table_caption" => vec![write_loss(
                "table_caption",
                "container_flattened",
                "paragraphs[0].runs[0].table.caption"
            )],
            "picture_caption" => vec![write_loss(
                "image_caption",
                "container_flattened",
                "paragraphs[0].runs[0].image.caption"
            )],
            _ => vec![],
        }
    );
    let markdown = match context {
        "heading" => "# BOLD",
        "table_caption" => "| CELL |\n| --- |\n\n**BOLD**",
        "picture_caption" => "![image](images/image.png)\n\n**BOLD**",
        "cell_note" => EXPECTED_MARKDOWN,
        "generated_table" => "BEFORE[^1]AFTER\n\n[^1]: **BOLD**\n\n    | CELL |\n    | --- |",
        _ => panic!(),
    };
    assert_eq!(output.markdown, markdown);
    if context == "generated_table" {
        let error = read(&output, "emphasis_table").unwrap_err();
        assert_unsupported(
            error,
            "unsupported markdown feature: Start(Table",
            " in footnote definition",
            context,
        );
        return;
    }
    let (seed, seed_store, seed_images) = cases::styled_seed();
    let seed = observed(&seed, &seed_store, &seed_images);
    let template = &seed["sections"][0]["paragraphs"][4];
    let mut expected = source.clone();
    let mut bold = plain_value(template, "BOLD", 1000);
    bold["runs"][0]["char_shape_id"]["bold"] = json!(true);
    match context {
        "heading" => {
            expected["sections"][0]["paragraphs"][0]["runs"][0]["char_shape_id"]["size"] =
                json!(1600)
        }
        "table_caption" => {
            expected["sections"][0]["paragraphs"] = json!([decoded_table(template, "CELL"), bold])
        }
        "picture_caption" => {
            let p = picture_value(template);
            expected["sections"][0]["paragraphs"] = json!([p, bold]);
        }
        "cell_note" => {
            let mut host_doc = seed.clone();
            host_doc["sections"][0]["paragraphs"] = json!([plain_value(template, "BEFORE", 1000)]);
            let host_doc = expected_note(&host_doc, "footnote", &[("BOLD", true)]);
            let mut p = decoded_table(template, "");
            let cell = &mut p["runs"][0]["content"]["Table"]["rows"][0]["cells"][0];
            cell["col_span"] = json!(2);
            cell["paragraphs"] = host_doc["sections"][0]["paragraphs"].clone();
            expected["sections"][0]["paragraphs"] = json!([p]);
        }
        _ => panic!(),
    }
    let (actual, warnings) = read(&output, "emphasis_context").unwrap();
    assert!(warnings.is_empty());
    assert_eq!(actual, expected);
}

fn continuation_source(
    table: bool,
) -> (Document<Draft>, HwpxStyleStore, hwpforge::core::ImageStore) {
    let markdown = format!("{}\n\n- ITEM\n\n  CONT\n\n> QUOTE", cases::SEED);
    let decoded = MdDecoder::decode(&markdown, &builtin_default().unwrap()).unwrap();
    assert!(decoded.warnings.is_empty());
    let bridge =
        HwpxRegistryBridge::from_registry_with(&decoded.style_registry, HancomStyleSet::Modern)
            .unwrap();
    let mut doc = bridge.rebind_draft_document(decoded.document).unwrap();
    let store = bridge.into_style_store();
    let images = hwpforge::core::ImageStore::new();
    let lookup = HwpxStyleLookup::new(&store, &images);
    assert!(matches!(
        classify_paragraph(&doc.sections()[0].paragraphs[0], &lookup),
        ParaKind::Heading { level: 1, .. }
    ));
    cases::assert_list(
        &doc.sections()[0].paragraphs[1],
        &lookup,
        hwpforge::core::ListItemKind::Bullet,
        None,
    );
    let ps = &doc.sections()[0].paragraphs;
    let item = ps.iter().find(|p| p.text_content() == "ITEM").unwrap().clone();
    let mut continuation = ps.iter().find(|p| p.text_content() == "CONT").unwrap().clone();
    let body = ps[4].clone();
    assert_eq!(
        lookup.para_style_name(continuation.para_shape_id),
        Some("__hwpforge_md_list_continuation_level_0")
    );
    assert_eq!(classify_paragraph(&continuation, &lookup), ParaKind::Body);
    assert!(lookup.para_list(continuation.para_shape_id).is_none());
    cases::assert_list(&item, &lookup, hwpforge::core::ListItemKind::Bullet, None);
    continuation.runs = if table {
        vec![cases::table(&body, "CELL"), Run::text("\t", body.runs[0].char_shape_id)]
    } else {
        vec![Run::text("A\nB", continuation.runs[0].char_shape_id)]
    };
    doc.sections_mut()[0].paragraphs = vec![item, continuation];
    (doc, store, images)
}
fn other_line_break_source(
    context: &str,
) -> (Document<Draft>, HwpxStyleStore, hwpforge::core::ImageStore) {
    if context == "continuation" {
        return continuation_source(false);
    }
    if matches!(context, "footnote" | "endnote") {
        return note_source(context, "A\nB", false, false, false);
    }
    if context == "caption" {
        return caption_source("table", "A\nB");
    }
    let (mut doc, store, images) = cases::styled_seed();
    let body = doc.sections()[0].paragraphs[4].clone();
    if context == "textbox" {
        let size = hwpforge::foundation::HwpUnit::new(8000).unwrap();
        let mut p = cases::text(&body, "");
        p.runs = vec![Run::control(
            Control::text_box(vec![cases::text(&body, "A\nB")], size, size),
            body.runs[0].char_shape_id,
        )];
        doc.sections_mut()[0].paragraphs = vec![p];
        return (doc, store, images);
    }
    let decoded =
        MdDecoder::decode(&format!("{}\n\n> A\n> B", cases::SEED), &builtin_default().unwrap())
            .unwrap();
    let bridge =
        HwpxRegistryBridge::from_registry_with(&decoded.style_registry, HancomStyleSet::Modern)
            .unwrap();
    let mut doc = bridge.rebind_draft_document(decoded.document).unwrap();
    let store = bridge.into_style_store();
    let p = cases::text(doc.sections()[0].paragraphs.last().unwrap(), "A\nB");
    assert_eq!(classify_paragraph(&p, &HwpxStyleLookup::new(&store, &images)), ParaKind::Body);
    doc.sections_mut()[0].paragraphs = vec![p];
    (doc, store, images)
}

fn assert_other_line_break(context: &str, markdown: &str, paths: &[&str]) {
    const QUOTE_MARGIN_WARNING: &str = "ParagraphMeasureLost { definition: 25, field: \"margin_left\", measure: HwpUnit(HwpUnit(2000)) }";

    let (doc, store, images) = other_line_break_source(context);
    let source = observed(&doc, &store, &images);
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, markdown);
    let extra = match context {
        "caption" => Some(write_loss(
            "table_caption",
            "container_flattened",
            "paragraphs[0].runs[0].table.caption",
        )),
        "textbox" => Some(write_loss("text_box", "container_flattened", "paragraphs[0].runs[0]")),
        _ => None,
    };
    let expected_warnings = if context == "quote" {
        vec![QUOTE_MARGIN_WARNING.to_owned()]
    } else {
        extra.iter().map(|w| format!("{w:?}")).collect()
    };
    assert_eq!(
        output.warnings.iter().map(|w| format!("{w:?}")).collect::<Vec<_>>(),
        expected_warnings
    );
    let mut expected = source.clone();
    match context {
        "continuation" => {
            expected["sections"][0]["paragraphs"][1]["runs"][0]["content"] = json!({"Text":"A B"})
        }
        "quote" => {
            let p = &mut expected["sections"][0]["paragraphs"][0];
            p["runs"][0]["content"] = json!({"Text":"A B"});
            p["runs"][0]["char_shape_id"]["italic"] = json!(false);
            p["style_ref"]["char"]["italic"] = json!(false);
            p["runs"][0]["char_shape_id"]["text_color"] = json!(0);
            p["style_ref"]["char"]["text_color"] = json!(0);
            p["para_shape_id"]["alignment"] = json!("Justify");
            p["para_shape_id"]["indent_left"] = json!({"unit":"hwpunit","value":0});
        }
        "caption" => {
            let template = &source["sections"][0]["paragraphs"][0];
            expected["sections"][0]["paragraphs"] =
                json!([decoded_table(template, "CELL"), plain_value(template, "A B", 1000)]);
        }
        "textbox" => {
            expected["sections"][0]["paragraphs"] =
                json!([plain_value(&source["sections"][0]["paragraphs"][0], "A B", 1000)])
        }
        "footnote" | "endnote" => expected = expected_note(&source, context, &[("A B", false)]),
        _ => panic!(),
    }
    let (actual, warnings) = read(&output, "other_line_break").unwrap();
    assert!(warnings.is_empty());
    let differences = semantics::differences(&source, &actual);
    assert_eq!(differences.iter().map(|d| d.path.as_str()).collect::<Vec<_>>(), paths, "{context}");
    assert_eq!(actual, expected);
}

fn markup_source(
    context: &str,
    quoted: bool,
) -> (Document<Draft>, HwpxStyleStore, hwpforge::core::ImageStore) {
    let (mut doc, mut store, images) = match context {
        "first_note" => note_source("footnote", "BOLD", true, false, false),
        "second_note" => note_source("footnote", "BOLD", true, true, false),
        "endnote" => note_source("endnote", "BOLD", true, false, false),
        _ => emphasis_source(context, false),
    };
    let (seed, _, _) = cases::styled_seed();
    let body = &seed.sections()[0].paragraphs[4];
    let bold =
        body.runs.iter().find(|r| r.content.as_text() == Some("BOLD")).unwrap().char_shape_id;
    let italic =
        body.runs.iter().find(|r| r.content.as_text() == Some("ITALIC")).unwrap().char_shape_id;
    let mut both = store.char_shape(bold).unwrap().clone();
    both.italic = true;
    let both = store.push_char_shape(both);
    let runs = if quoted {
        vec![Run::text("“혁신”", bold), Run::text("을", body.runs[0].char_shape_id)]
    } else {
        vec![Run::text("ab", bold), Run::text("c", both), Run::text("d", italic)]
    };
    let p = &mut doc.sections_mut()[0].paragraphs[0];
    let target = match context {
        "first_note" | "endnote" | "second_note" => {
            let hwpforge::core::RunContent::Control(control) = &mut p.runs[1].content else {
                panic!()
            };
            match control.as_mut() {
                Control::Footnote { paragraphs, .. } | Control::Endnote { paragraphs, .. } => {
                    paragraphs.last_mut().unwrap()
                }
                _ => panic!(),
            }
        }
        "table_caption" => {
            let hwpforge::core::RunContent::Table(t) = &mut p.runs[0].content else { panic!() };
            &mut t.caption.as_mut().unwrap().paragraphs[0]
        }
        "picture_caption" => {
            let hwpforge::core::RunContent::Image(i) = &mut p.runs[0].content else { panic!() };
            &mut i.caption.as_mut().unwrap().paragraphs[0]
        }
        "cell_note" => {
            let hwpforge::core::RunContent::Table(t) = &mut p.runs[0].content else { panic!() };
            let hwpforge::core::RunContent::Control(control) =
                &mut t.rows[0].cells[0].paragraphs[0].runs[1].content
            else {
                panic!()
            };
            let Control::Footnote { paragraphs, .. } = control.as_mut() else { panic!() };
            &mut paragraphs[0]
        }
        "heading" => p,
        _ => panic!(),
    };
    target.runs = runs;
    let lookup = HwpxStyleLookup::new(&store, &images);
    if context == "heading" {
        assert!(matches!(classify_paragraph(target, &lookup), ParaKind::Heading { level: 1, .. }));
    } else {
        assert_eq!(classify_paragraph(target, &lookup), ParaKind::Body);
    }
    let styles: &[(bool, bool)] = if quoted {
        &[(true, false), (false, false)]
    } else {
        &[(true, false), (true, true), (false, true)]
    };
    for (run, &(bold, italic)) in target.runs.iter().zip(styles) {
        assert_eq!(lookup.char_bold(run.char_shape_id), Some(bold));
        assert_eq!(lookup.char_italic(run.char_shape_id), Some(italic));
    }
    (doc, store, images)
}

fn markup_paragraph<'a>(actual: &'a Value, context: &str) -> &'a Value {
    const CELL_FOOTNOTE_PARAGRAPH_PATH: &str = "/sections/0/paragraphs/0/runs/0/content/Table/rows/0/cells/0/paragraphs/0/runs/1/content/Control/Footnote/paragraphs/0";

    let path = match context {
        "first_note" => "/sections/0/paragraphs/0/runs/1/content/Control/Footnote/paragraphs/0",
        "second_note" => "/sections/0/paragraphs/0/runs/1/content/Control/Footnote/paragraphs/1",
        "endnote" => "/sections/0/paragraphs/0/runs/1/content/Control/Endnote/paragraphs/0",
        "cell_note" => CELL_FOOTNOTE_PARAGRAPH_PATH,
        "heading" => "/sections/0/paragraphs/0",
        "table_caption" | "picture_caption" => "/sections/0/paragraphs/1",
        _ => panic!(),
    };
    actual.pointer(path).expect(context)
}

fn interpreted_runs(p: &Value) -> Vec<(String, bool, bool)> {
    let mut runs: Vec<(String, bool, bool)> = Vec::new();
    for r in p["runs"].as_array().unwrap() {
        let text = r["content"]["Text"].as_str().unwrap();
        let bold = r["char_shape_id"]["bold"].as_bool().unwrap();
        let italic = r["char_shape_id"]["italic"].as_bool().unwrap();
        if let Some(last) = runs.last_mut().filter(|r| r.1 == bold && r.2 == italic) {
            last.0.push_str(text);
        } else {
            runs.push((text.into(), bold, italic));
        }
    }
    runs
}

fn assert_markup(
    context: &str,
    quoted: bool,
    markdown: &str,
    expected_runs: &[(&str, bool, bool)],
) {
    for split in [false, true] {
        let (mut doc, store, images) = markup_source(context, quoted);
        if split {
            doc.for_each_paragraph_mut(|p| {
                let mut runs = Vec::new();
                for r in &p.runs {
                    let parts = match r.content.as_text() {
                        Some("“혁신”") => Some(("“혁", "신”")),
                        Some("ab") => Some(("a", "b")),
                        _ => None,
                    };
                    if let Some((a, b)) = parts {
                        runs.push(Run::text(a, r.char_shape_id));
                        runs.push(Run::text(b, r.char_shape_id));
                    } else {
                        runs.push(r.clone());
                    }
                }
                p.runs = runs;
            });
        }
        let output = encode(doc, &store, &images);
        assert_eq!(output.markdown, markdown, "{context}, split={split}");
        assert_eq!(
            output.warnings,
            match context {
                "table_caption" => vec![write_loss(
                    "table_caption",
                    "container_flattened",
                    "paragraphs[0].runs[0].table.caption"
                )],
                "picture_caption" => vec![write_loss(
                    "image_caption",
                    "container_flattened",
                    "paragraphs[0].runs[0].image.caption"
                )],
                _ => vec![],
            }
        );
        let (actual, warnings) =
            read(&output, &format!("markup_{context}_{quoted}_{split}")).unwrap();
        assert!(warnings.is_empty(), "{context}");
        let p = markup_paragraph(&actual, context);
        if context == "heading" {
            assert!(p["role"].as_str().unwrap().starts_with("Heading { level: 1,"));
        }
        assert_eq!(
            interpreted_runs(p),
            expected_runs.iter().map(|&(s, b, i)| (s.to_owned(), b, i)).collect::<Vec<_>>(),
            "{context}"
        );
    }
}

// 이것을 실패시키는 것: 날짜 Field의 표시 글을 다른 글로 바꾸기.
#[test]
fn a_date_field_keeps_its_display_text() {
    let (mut doc, store, images) = cases::styled_seed();
    let mut body = cases::text(&doc.sections()[0].paragraphs[4], "");
    let control: Control = serde_json::from_value(
        json!({"Field":{"field_type":"ModifiedTime","display_text":"DATE_DISPLAY"}}),
    )
    .unwrap();
    body.runs = vec![Run::control(control, body.runs[0].char_shape_id)];
    doc.sections_mut()[0].paragraphs = vec![body];
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, "DATE\\_DISPLAY");
    assert_eq!(
        output.warnings,
        vec![write_loss("field", "kind_projected_to_text", "paragraphs[0].runs[0]")]
    );
    let decoded = MdDecoder::decode_with_default(&output.markdown).unwrap();
    assert!(decoded.warnings.is_empty());
    assert_eq!(decoded.document.sections()[0].paragraphs[0].text_content(), "DATE_DISPLAY");
}

// 이것을 실패시키는 것: 숫자 접두의 escape 위치를 숫자 앞으로 복구.
#[test]
fn note_number_prefixes_preserve_text() {
    for kind in ["footnote", "endnote"] {
        for (text, expected_footnote, expected_endnote, read_text) in [
            (
                "1. SENTINEL",
                "BEFORE[^1]AFTER\n\n[^1]: 1\\. SENTINEL",
                "BEFORE[^e1]AFTER\n\n[^e1]: 1\\. SENTINEL",
                "1. SENTINEL",
            ),
            (
                "1) SENTINEL",
                "BEFORE[^1]AFTER\n\n[^1]: 1\\) SENTINEL",
                "BEFORE[^e1]AFTER\n\n[^e1]: 1\\) SENTINEL",
                "1) SENTINEL",
            ),
            (
                "12) SENTINEL",
                "BEFORE[^1]AFTER\n\n[^1]: 12\\) SENTINEL",
                "BEFORE[^e1]AFTER\n\n[^e1]: 12\\) SENTINEL",
                "12) SENTINEL",
            ),
            (
                "0. SENTINEL",
                "BEFORE[^1]AFTER\n\n[^1]: 0\\. SENTINEL",
                "BEFORE[^e1]AFTER\n\n[^e1]: 0\\. SENTINEL",
                "0. SENTINEL",
            ),
            ("1.", "BEFORE[^1]AFTER\n\n[^1]: 1\\.", "BEFORE[^e1]AFTER\n\n[^e1]: 1\\.", "1."),
        ] {
            let (doc, store, images) = note_source(kind, text, false, false, false);
            let source = observed(&doc, &store, &images);
            let output = encode(doc, &store, &images);
            assert_eq!(
                output.markdown,
                if kind == "footnote" { expected_footnote } else { expected_endnote }
            );
            assert!(output.warnings.is_empty());
            let (actual, warnings) = read(&output, "number_prefix").unwrap();
            assert!(warnings.is_empty());
            let expected = expected_note(&source, kind, &[(read_text, false)]);
            assert_eq!(actual, expected);
        }
    }
}

// 이것을 실패시키는 것: 표 뒤 원문 공백 생략을 제거.
#[test]
fn a_table_followed_by_a_tab_in_a_continuation_stays_a_table() {
    let (doc, store, images) = continuation_source(true);
    let source = observed(&doc, &store, &images);
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, "- ITEM\n\n  | CELL |\n  | --- |");
    assert!(output.warnings.is_empty());
    let (actual, warnings) = read(&output, "continuation_table").unwrap();
    assert!(warnings.is_empty());
    let paragraphs = &source["sections"][0]["paragraphs"];
    let template =
        &paragraphs[1]["runs"][0]["content"]["Table"]["rows"][0]["cells"][0]["paragraphs"][0];
    let mut expected = source.clone();
    let mut p = decoded_table(template, "CELL");
    let table = &mut p["runs"][0]["content"]["Table"];
    table["rows"][0]["cells"][0]["width"] = json!(44190);
    table["placement"] = json!({
        "text_wrap":"TopAndBottom", "text_flow":"BothSides", "treat_as_char":false,
        "flow_with_text":true, "allow_overlap":false, "vert_rel_to":"Para", "horz_rel_to":"Para",
        "vert_offset":0, "horz_offset":0, "vert_align":"TOP", "horz_align":"LEFT",
        "affect_line_spacing":false, "hold_anchor_and_so":false
    });
    expected["sections"][0]["paragraphs"][1]["runs"] = p["runs"].clone();
    assert_eq!(actual, expected);
}

// 이것을 실패시키는 것: 표 뒤 원문 공백을 다시 join에 전달.
#[test]
fn a_table_followed_by_whitespace_stays_a_table() {
    let BehaviorCase { doc, store, images, .. } = behavior_case("table_tab_body");
    let source = observed(&doc, &store, &images);
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, "| CELL |\n| --- |");
    assert!(output.warnings.is_empty());
    let (actual, warnings) = read(&output, "table_spaces").unwrap();
    assert!(warnings.is_empty());
    let mut expected = source.clone();
    expected["sections"][0]["paragraphs"][0] =
        decoded_table(&source["sections"][0]["paragraphs"][0], "CELL");
    assert_eq!(actual, expected);
}

// 이것을 실패시키는 것: annotation의 메모 주석을 Html::text로 복구.
#[test]
fn html_cell_memos_remain_comments() {
    const EXPECTED_MARKDOWN: &str = "<table>\n<tbody>\n<tr>\n  <td colspan=\"2\"><!-- memo: MEMO -->ANCHOR<br>NORMAL</td>\n</tr>\n</tbody>\n</table>";

    for annotation in [false, true] {
        let (doc, store, images) = memo_source(annotation);
        let source = observed(&doc, &store, &images);
        let output = encode(doc, &store, &images);
        assert_eq!(output.markdown, EXPECTED_MARKDOWN);
        assert!(output.warnings.is_empty());
        let (actual, warnings) = read(&output, "html_memo").unwrap();
        assert_eq!(warnings, ["ContentLost { kind: \"memo\" }"]);
        let template = &source["sections"][0]["paragraphs"][0];
        let mut expected = source.clone();
        let mut p = decoded_table(template, "ANCHOR");
        let cell = &mut p["runs"][0]["content"]["Table"]["rows"][0]["cells"][0];
        cell["col_span"] = json!(2);
        cell["paragraphs"].as_array_mut().unwrap().push(plain_value(template, "NORMAL", 1000));
        expected["sections"][0]["paragraphs"] = json!([p]);
        assert_eq!(actual, expected);
    }
}

fn nested_anchor_memo_source() -> (Document<Draft>, HwpxStyleStore, hwpforge::core::ImageStore) {
    let (mut doc, store, images) = memo_source(false);
    let hwpforge::core::RunContent::Table(table) =
        &mut doc.sections_mut()[0].paragraphs[0].runs[0].content
    else {
        panic!()
    };
    let p = &mut table.rows[0].cells[0].paragraphs[0];
    let id = p.runs[0].char_shape_id;
    let inner = Run::control(
        Control::memo_with_anchor(vec![cases::text(p, "INNER")], vec![Run::text("ANCHOR", id)]),
        id,
    );
    p.runs = vec![Run::control(
        Control::memo_with_anchor(
            vec![cases::text(p, "OUTER")],
            vec![Run::text("A", id), inner, Run::text("Z", id)],
        ),
        id,
    )];
    (doc, store, images)
}

// 이것을 실패시키는 것: 앵커 안에 남은 Memo 분기만 Html::text로 복구.
#[test]
fn html_cell_nested_anchor_memos_remain_comments() {
    const EXPECTED_MARKDOWN: &str = "<table>\n<tbody>\n<tr>\n  <td colspan=\"2\"><!-- memo: OUTER -->AANCHOR<!-- memo: INNER -->Z<br>NORMAL</td>\n</tr>\n</tbody>\n</table>";

    let (doc, store, images) = nested_anchor_memo_source();
    let source = observed(&doc, &store, &images);
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, EXPECTED_MARKDOWN);
    assert!(output.warnings.is_empty());
    let (actual, warnings) = read(&output, "nested_anchor_memo").unwrap();
    assert_eq!(warnings, ["ContentLost { kind: \"memo\" }", "ContentLost { kind: \"memo\" }"]);
    let template = &source["sections"][0]["paragraphs"][0];
    let mut expected = source.clone();
    let mut p = decoded_table(template, "AANCHORZ");
    let cell = &mut p["runs"][0]["content"]["Table"]["rows"][0]["cells"][0];
    cell["col_span"] = json!(2);
    cell["paragraphs"].as_array_mut().unwrap().push(plain_value(template, "NORMAL", 1000));
    expected["sections"][0]["paragraphs"] = json!([p]);
    assert_eq!(actual, expected);
}

// 이것을 실패시키는 것: Memo 분기의 주석과 앵커 순서를 교환.
#[test]
fn html_cell_memo_comments_keep_anchors() {
    const EXPECTED_MARKDOWN: &str = "<table>\n<tbody>\n<tr>\n  <td colspan=\"2\"><!-- memo: OUTER -->AANCHOR<!-- memo: INNER -->Z<br>NORMAL</td>\n</tr>\n</tbody>\n</table>";

    let (doc, store, images) = nested_anchor_memo_source();
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, EXPECTED_MARKDOWN);
    assert!(output.warnings.is_empty());
    let decoded = MdDecoder::decode_with_default(&output.markdown).unwrap();
    let table = decoded.document.sections()[0].paragraphs[0].runs[0].content.as_table().unwrap();
    assert_eq!(
        table.rows[0].cells[0].paragraphs.iter().map(|p| p.text_content()).collect::<Vec<_>>(),
        ["AANCHORZ", "NORMAL"]
    );
}

// 이것을 실패시키는 것: memo 생성자의 하이픈 escape를 우회.
#[test]
fn html_cell_memo_comments_escape_terminators() {
    const EXPECTED_MARKDOWN: &str = "<table>\n<tbody>\n<tr>\n  <td colspan=\"2\"><!-- memo: \\-\\- \\-\\-&gt; &lt;& -->&lt;&amp;ANCHOR&gt;<br>NORMAL</td>\n</tr>\n</tbody>\n</table>";

    let (mut doc, store, images) = memo_source(false);
    let hwpforge::core::RunContent::Table(table) =
        &mut doc.sections_mut()[0].paragraphs[0].runs[0].content
    else {
        panic!()
    };
    let p = &mut table.rows[0].cells[0].paragraphs[0];
    let id = p.runs[0].char_shape_id;
    p.runs = vec![Run::control(
        Control::memo_with_anchor(
            vec![cases::text(p, "-- -->\r\n<&")],
            vec![Run::text("<&ANCHOR>", id)],
        ),
        id,
    )];
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, EXPECTED_MARKDOWN);
    assert!(output.warnings.is_empty());
    let decoded = MdDecoder::decode_with_default(&output.markdown).unwrap();
    assert_eq!(
        decoded.warnings.iter().map(|w| format!("{w:?}")).collect::<Vec<_>>(),
        ["ContentLost { kind: \"memo\" }"]
    );
    let table = decoded.document.sections()[0].paragraphs[0].runs[0].content.as_table().unwrap();
    assert_eq!(
        table.rows[0].cells[0].paragraphs.iter().map(|p| p.text_content()).collect::<Vec<_>>(),
        ["<&ANCHOR>", "NORMAL"]
    );
}

// 이것을 실패시키는 것: 태그 대체 비활성화.
#[test]
fn quoted_bold_text_keeps_emphasis_in_notes_headings_and_captions() {
    const CASES: &[(&str, &str)] = &[
        ("first_note", "BEFORE[^1]AFTER\n\n[^1]: <strong>“혁신”</strong>을"),
        ("second_note", "BEFORE[^1]AFTER\n\n[^1]: FIRST\n\n    <strong>“혁신”</strong>을"),
        ("endnote", "BEFORE[^e1]AFTER\n\n[^e1]: <strong>“혁신”</strong>을"),
        ("heading", "# <strong>“혁신”</strong>을"),
        ("table_caption", "| CELL |\n| --- |\n\n<strong>“혁신”</strong>을"),
        ("picture_caption", "![image](images/image.png)\n\n<strong>“혁신”</strong>을"),
        ("cell_note", "<table>\n<tbody>\n<tr>\n  <td colspan=\"2\">BEFORE[^1]AFTER</td>\n</tr>\n</tbody>\n</table>\n\n[^1]: <strong>“혁신”</strong>을"),
    ];

    for &(context, markdown) in CASES {
        let runs: &[(&str, bool, bool)] = if context == "heading" {
            &[("“혁신”을", true, false)]
        } else {
            &[("“혁신”", true, false), ("을", false, false)]
        };
        assert_markup(context, true, markdown, runs);
    }
}

// 이것을 실패시키는 것: 가운데 그룹만 검사하여 최종 문단 검사 생략.
#[test]
fn adjacent_emphasis_runs_keep_their_characters() {
    const CASES: &[(&str, &str)] = &[
        ("first_note", "BEFORE[^1]AFTER\n\n[^1]: <strong>ab</strong><em><strong>c</strong></em><em>d</em>"),
        ("second_note", "BEFORE[^1]AFTER\n\n[^1]: FIRST\n\n    <strong>ab</strong><em><strong>c</strong></em><em>d</em>"),
        ("endnote", "BEFORE[^e1]AFTER\n\n[^e1]: <strong>ab</strong><em><strong>c</strong></em><em>d</em>"),
        ("heading", "# <strong>ab</strong><em><strong>c</strong></em><em>d</em>"),
        ("table_caption", "| CELL |\n| --- |\n\n<strong>ab</strong><em><strong>c</strong></em><em>d</em>"),
        ("picture_caption", "![image](images/image.png)\n\n<strong>ab</strong><em><strong>c</strong></em><em>d</em>"),
        ("cell_note", "<table>\n<tbody>\n<tr>\n  <td colspan=\"2\">BEFORE[^1]AFTER</td>\n</tr>\n</tbody>\n</table>\n\n[^1]: <strong>ab</strong><em><strong>c</strong></em><em>d</em>"),
    ];

    for &(context, markdown) in CASES {
        let runs: &[(&str, bool, bool)] = if context == "heading" {
            &[("ab", true, false), ("cd", true, true)]
        } else {
            &[("ab", true, false), ("c", true, true), ("d", false, true)]
        };
        assert_markup(context, false, markdown, runs);
    }
}

// 이것을 실패시키는 것: 캡션 글의 줄머리 escape 선택을 끄기.
#[test]
fn table_caption_prefixes_remain_text() {
    for (input, escaped) in [("- x", "\\- x"), ("1. x", "1\\. x"), ("1) x", "1\\) x")] {
        assert_caption("table", input, escaped, input);
    }
    // 같은 서식의 분할 run도 하나의 글 그룹으로 보호한다.
    for (number, split, expected) in [
        (false, true, "| CELL |\n| --- |\n\n1\\. x"),
        // 쪽 번호는 화면 글을 쓰지 않지만 기존 보호 경로를 선택한다.
        (true, false, "| CELL |\n| --- |\n\n1\\. x"),
    ] {
        let (mut doc, store, images) = caption_source("table", "1. x");
        let p = &mut doc.sections_mut()[0].paragraphs[0];
        let id = p.runs[0].char_shape_id;
        if split {
            let hwpforge::core::RunContent::Table(table) = &mut p.runs[0].content else { panic!() };
            table.caption.as_mut().unwrap().paragraphs[0].runs =
                vec![Run::text("1", id), Run::text(". x", id)];
        }
        if number {
            p.runs.insert(
                0,
                Run::control(
                    Control::PageNumber {
                        number: hwpforge::core::section::PageNumber::bottom_center(),
                    },
                    id,
                ),
            );
        }
        let output = encode(doc, &store, &images);
        assert_eq!(output.markdown, expected);
        assert_eq!(
            output.warnings,
            if number {
                vec![
                    write_loss("page_number", "omitted", "paragraphs[0].runs[0]"),
                    write_loss(
                        "table_caption",
                        "container_flattened",
                        "paragraphs[0].runs[1].table.caption",
                    ),
                ]
            } else {
                vec![write_loss(
                    "table_caption",
                    "container_flattened",
                    "paragraphs[0].runs[0].table.caption",
                )]
            }
        );
        let (actual, warnings) = read(&output, "split_caption").unwrap();
        assert!(warnings.is_empty());
        let p = &actual["sections"][0]["paragraphs"][1];
        assert_eq!(p["role"], "Body");
        assert_eq!(p["runs"][0]["content"]["Text"], "1. x");
    }
}

// 이것을 실패시키는 것: 그림 캡션에서 글의 줄머리 escape 선택을 우회하기.
#[test]
fn picture_caption_prefixes_remain_text() {
    for (input, escaped) in [("- x", "\\- x"), ("1. x", "1\\. x"), ("1) x", "1\\) x")] {
        assert_caption("picture", input, escaped, input);
    }
}

fn display_control(kind: &str, value: &str, template: &hwpforge::core::Paragraph) -> Control {
    let mut payload = cases::control_payloads().into_iter().find(|r| r.0 == kind).unwrap().1;
    if matches!(kind, "TextArt" | "PathField" | "UnknownSummary" | "DateCodeField") {
        payload[kind][if kind == "TextArt" { "text" } else { "display_text" }] = json!(value);
    } else {
        payload[kind]["caption"] = json!({"side":"Bottom","gap":850,"width":null,
            "paragraphs":[serde_json::to_value(cases::text(template, value)).unwrap()]});
        if matches!(kind, "TextBox" | "Ellipse" | "Polygon") {
            payload[kind]["paragraphs"] = json!([cases::text(template, "SHAPE")]);
        }
    }
    serde_json::from_value(payload).unwrap()
}

fn display_source(
    kind: &str,
    value: &str,
    context: &str,
) -> (Document<Draft>, HwpxStyleStore, hwpforge::core::ImageStore) {
    let (mut doc, store, images) = cases::styled_seed();
    let seed = doc.sections()[0].paragraphs.clone();
    let body = &seed[4];
    let mut inside = cases::text(body, "");
    inside.runs =
        vec![Run::control(display_control(kind, value, body), body.runs[0].char_shape_id)];
    let unit = hwpforge::foundation::HwpUnit::new(1000).unwrap();
    let mut host = cases::text(body, "");
    match context {
        "body" => host = inside,
        "heading" => {
            host = cases::text(&seed[0], "");
            host.runs = std::mem::take(&mut inside.runs);
        }
        "cell" | "html" => {
            let mut cell = hwpforge::core::TableCell::new(vec![inside], unit);
            if context == "html" {
                cell.col_span = 2;
            }
            host.runs = vec![Run::table(
                hwpforge::core::Table::new(vec![hwpforge::core::TableRow::new(vec![cell])]),
                body.runs[0].char_shape_id,
            )];
        }
        "note" | "endnote" => {
            let control = if context == "note" {
                Control::footnote(vec![inside])
            } else {
                Control::endnote(vec![inside])
            };
            host.runs = vec![
                Run::text("R", body.runs[0].char_shape_id),
                Run::control(control, body.runs[0].char_shape_id),
            ];
        }
        "caption" => {
            host.runs = vec![cases::table(body, "CELL")];
            let hwpforge::core::RunContent::Table(t) = &mut host.runs[0].content else { panic!() };
            t.caption = Some(hwpforge::core::caption::Caption::new(
                vec![inside],
                hwpforge::core::caption::CaptionSide::Bottom,
            ));
        }
        "textbox" => {
            host.runs = vec![Run::control(
                Control::text_box(vec![inside], unit, unit),
                body.runs[0].char_shape_id,
            )]
        }
        _ => panic!("{context}"),
    }
    doc.sections_mut()[0].paragraphs = vec![host];
    (doc, store, images)
}

fn display_paragraph<'a>(actual: &'a Value, context: &str) -> &'a Value {
    actual
        .pointer(match context {
            "cell" | "html" => {
                "/sections/0/paragraphs/0/runs/0/content/Table/rows/0/cells/0/paragraphs/0"
            }
            "note" => "/sections/0/paragraphs/0/runs/1/content/Control/Footnote/paragraphs/0",
            "endnote" => "/sections/0/paragraphs/0/runs/1/content/Control/Endnote/paragraphs/0",
            "caption" => "/sections/0/paragraphs/1",
            _ => "/sections/0/paragraphs/0",
        })
        .unwrap()
}

fn assert_display(kind: &str, value: &str, context: &str, markdown: &str, plain: &str) {
    let (doc, store, images) = display_source(kind, value, context);
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, markdown, "{kind} {context}");
    let run_path = match context {
        "cell" | "html" => "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[0]",
        "note" => "paragraphs[0].runs[1].control.footnote.paragraphs[0].runs[0]",
        "endnote" => "paragraphs[0].runs[1].control.endnote.paragraphs[0].runs[0]",
        "caption" => "paragraphs[0].runs[0].table.caption.paragraphs[0].runs[0]",
        "textbox" => "paragraphs[0].runs[0].control.textbox.paragraphs[0].runs[0]",
        _ => "paragraphs[0].runs[0]",
    };
    let (loss_kind, tag, shape) = match kind {
        "TextArt" => ("text_art", "", false),
        "PathField" => ("path_field", "", false),
        "UnknownSummary" => ("unknown_summary", "", false),
        "DateCodeField" => ("date_code_field", "", false),
        "TextBox" => ("text_box", "textbox", true),
        "Ellipse" => ("ellipse", "ellipse", true),
        "Polygon" => ("polygon", "polygon", true),
        "Line" => ("line", "line", false),
        "Rect" => ("rect", "rect", false),
        "Arc" => ("arc", "arc", false),
        "Curve" => ("curve", "curve", false),
        "ConnectLine" => ("connect_line", "connect_line", false),
        _ => panic!("{kind}"),
    };
    let mut expected = vec![];
    if context == "caption" {
        expected.push(write_loss(
            "table_caption",
            "container_flattened",
            "paragraphs[0].runs[0].table.caption",
        ));
    }
    if !tag.is_empty() && shape {
        expected.push(write_loss(
            "shape_caption",
            "container_flattened",
            &format!("{run_path}.control.{tag}.caption"),
        ));
    }
    expected.push(write_loss(
        loss_kind,
        if tag.is_empty() {
            "kind_projected_to_text"
        } else if shape {
            "container_flattened"
        } else {
            "omitted"
        },
        run_path,
    ));
    if !tag.is_empty() && !shape {
        expected.push(write_loss(
            "shape_caption",
            "container_flattened",
            &format!("{run_path}.control.{tag}.caption"),
        ));
    }
    if context == "textbox" {
        if loss_kind == "text_box" {
            let hwpforge::md::MdWarning::RepresentationLost { paths, .. } = &mut expected[1] else {
                panic!()
            };
            paths.push(hwpforge::core::node_path::CorePath::new(0, "paragraphs[0].runs[0]"));
        } else {
            expected.push(write_loss("text_box", "container_flattened", "paragraphs[0].runs[0]"));
        }
    }
    assert_eq!(output.warnings, expected, "{kind} {context}");
    let (actual, warnings) = read(&output, "display_projection").unwrap();
    assert!(warnings.is_empty());
    let p = display_paragraph(&actual, context);
    assert_eq!(
        p["runs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["content"]["Text"].as_str().unwrap())
            .collect::<String>(),
        plain
    );
    if context != "heading" {
        assert_eq!(p["role"], "Body");
    }
}

// 이것을 실패시키는 것: Markdown 글맵시 표시 분기를 빈 값으로 돌리기.
#[test]
fn text_art_display_is_written_as_text() {
    assert_display("TextArt", "DISPLAY", "body", "DISPLAY", "DISPLAY");
    assert_display("TextArt", "", "body", "", "");
}

// 이것을 실패시키는 것: 각 필드의 표시 분기를 종류별로 하나씩 제거하기.
#[test]
fn field_display_values_are_written_as_text() {
    for kind in ["PathField", "UnknownSummary", "DateCodeField"] {
        assert_display(kind, "DISPLAY", "body", "DISPLAY", "DISPLAY");
        assert_display(kind, "", "body", "", "");
    }
}

// 이것을 실패시키는 것: 각 도형 종류의 캡션 방문을 제거하기.
#[test]
fn shape_caption_text_is_written() {
    for kind in ["TextBox", "Ellipse", "Polygon"] {
        for (context, markdown) in [
            ("body", "SHAPE CAPTION"), ("cell", "| SHAPE CAPTION |\n| --- |"),
            ("html", "<table>\n<tbody>\n<tr>\n  <td colspan=\"2\">SHAPE CAPTION</td>\n</tr>\n</tbody>\n</table>"),
            ("note", "R[^1]\n\n[^1]: SHAPE CAPTION"),
            ("caption", "| CELL |\n| --- |\n\nSHAPE CAPTION"),
            ("heading", "# SHAPE CAPTION"), ("textbox", "SHAPE CAPTION"),
        ] { assert_display(kind,"CAPTION",context,markdown,"SHAPE CAPTION"); }
    }
    for kind in ["Line", "Rect", "Arc", "Curve", "ConnectLine"] {
        for (context, markdown) in [
            ("body", "CAPTION"), ("cell", "| CAPTION |\n| --- |"),
            ("html", "<table>\n<tbody>\n<tr>\n  <td colspan=\"2\">CAPTION</td>\n</tr>\n</tbody>\n</table>"),
            ("note", "R[^1]\n\n[^1]: CAPTION"),
            ("caption", "| CELL |\n| --- |\n\nCAPTION"),
            ("heading", "# CAPTION"), ("textbox", "CAPTION"),
        ] { assert_display(kind,"CAPTION",context,markdown,"CAPTION"); }
    }
}

// 이것을 실패시키는 것: 표시 글의 Markdown 또는 HTML escape를 우회하기.
#[test]
fn display_text_is_escaped_in_each_context() {
    for kind in ["TextArt", "PathField", "UnknownSummary", "DateCodeField"] {
        for (context,markdown) in [
            ("body","&lt;x&gt;\\&"),
            ("cell","| &lt;x&gt;\\& |\n| --- |"),
            ("html","<table>\n<tbody>\n<tr>\n  <td colspan=\"2\">&lt;x&gt;&amp;</td>\n</tr>\n</tbody>\n</table>"),
            ("note","R[^1]\n\n[^1]: &lt;x&gt;&"),
            ("endnote","R[^e1]\n\n[^e1]: &lt;x&gt;&"),
            ("caption","| CELL |\n| --- |\n\n&lt;x&gt;\\&"),
            ("heading","# &lt;x&gt;&"),
            ("textbox","&lt;x&gt;\\&"),
        ] { assert_display(kind,"<x>&",context,markdown,"<x>&"); }
    }
}

// 이것을 실패시키는 것: 각주 깊이에서 글맵시를 다시 생략하기.
#[test]
fn text_art_notes_keep_display_text() {
    for (kind, markdown) in [
        ("footnote", "BODY\\_BEFORE[^1]BODY\\_AFTER\n\n[^1]: DISPLAY"),
        ("endnote", "BODY\\_BEFORE[^e1]BODY\\_AFTER\n\n[^e1]: DISPLAY"),
    ] {
        let (mut doc, store, images) = first_note("art_only");
        if kind == "endnote" {
            let run = &mut doc.sections_mut()[0].paragraphs[0].runs[1];
            let Control::Footnote { paragraphs, .. } = run.content.as_control().unwrap() else {
                panic!()
            };
            run.content =
                hwpforge::core::RunContent::Control(Box::new(Control::endnote(paragraphs.clone())));
        }
        let output = encode(doc, &store, &images);
        assert_eq!(output.markdown, markdown);
        assert_eq!(
            output.warnings,
            vec![write_loss(
                "text_art",
                "kind_projected_to_text",
                if kind == "footnote" {
                    "paragraphs[0].runs[1].control.footnote.paragraphs[0].runs[0]"
                } else {
                    "paragraphs[0].runs[1].control.endnote.paragraphs[0].runs[0]"
                }
            )]
        );
        let (actual, warnings) = read(&output, "art_note").unwrap();
        assert!(warnings.is_empty());
        let p = &actual["sections"][0]["paragraphs"][0];
        assert_eq!(p["runs"].as_array().unwrap().len(), 3);
        assert_eq!(p["runs"][0]["content"]["Text"], "BODY_BEFORE");
        assert_eq!(p["runs"][2]["content"]["Text"], "BODY_AFTER");
        assert_eq!(
            display_paragraph(&actual, if kind == "footnote" { "note" } else { "endnote" })["runs"]
                [0]["content"]["Text"],
            "DISPLAY"
        );
    }
}

// 이것을 실패시키는 것: 도형 본문과 캡션 사이 구분자를 빈 줄로 바꾸기.
#[test]
fn shape_caption_text_stays_in_its_note() {
    assert_display("TextBox", "CAPTION", "note", "R[^1]\n\n[^1]: SHAPE CAPTION", "SHAPE CAPTION");
}

// 이것을 실패시키는 것: 평문 대체에서 styled 표시 글 분기를 제거하기.
#[test]
fn display_text_survives_plain_text_fallback() {
    for kind in ["TextArt", "PathField", "UnknownSummary", "DateCodeField"] {
        let (mut doc, store, images) = display_source(kind, "DISPLAY", "body");
        let p = &mut doc.sections_mut()[0].paragraphs[0];
        let id = p.runs[0].char_shape_id;
        p.runs.splice(0..0, [Run::text("1", id), Run::control(Control::compose(". x "), id)]);
        let output = encode(doc, &store, &images);
        assert_eq!(output.markdown, "1\\. x DISPLAY");
        assert_eq!(
            output.warnings,
            [
                hwpforge::md::MdWarning::MarkupWrittenAsText { section: 0, paragraph: 0 },
                write_loss("compose", "kind_projected_to_text", "paragraphs[0].runs[1]"),
                write_loss(
                    match kind {
                        "TextArt" => "text_art",
                        "PathField" => "path_field",
                        "UnknownSummary" => "unknown_summary",
                        "DateCodeField" => "date_code_field",
                        _ => panic!(),
                    },
                    "kind_projected_to_text",
                    "paragraphs[0].runs[2]"
                )
            ]
        );
        let (actual, warnings) = read(&output, "display_fallback").unwrap();
        assert!(warnings.is_empty());
        assert_eq!(
            actual["sections"][0]["paragraphs"][0]["runs"][0]["content"]["Text"],
            "1. x DISPLAY"
        );
    }
}

// 이것을 실패시키는 것: 도형 캡션 방문 제거 · 메모가 복사한 캡션의 각주 별칭 등록 제거.
#[test]
fn shape_caption_survives_plain_text_fallback() {
    let (mut doc, store, images) = display_source("TextBox", "CAPTION", "body");
    let p = &mut doc.sections_mut()[0].paragraphs[0];
    let id = p.runs[0].char_shape_id;
    p.runs.splice(0..0, [Run::text("1", id), Run::control(Control::compose(". x"), id)]);
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, "1\\. x SHAPE CAPTION");
    assert_eq!(
        output.warnings,
        [
            hwpforge::md::MdWarning::MarkupWrittenAsText { section: 0, paragraph: 0 },
            write_loss("compose", "kind_projected_to_text", "paragraphs[0].runs[1]"),
            write_loss(
                "shape_caption",
                "container_flattened",
                "paragraphs[0].runs[2].control.textbox.caption"
            ),
            write_loss("text_box", "container_flattened", "paragraphs[0].runs[2]")
        ]
    );
    let (actual, warnings) = read(&output, "shape_fallback").unwrap();
    assert!(warnings.is_empty());
    assert_eq!(
        actual["sections"][0]["paragraphs"][0]["runs"][0]["content"]["Text"],
        "1. x SHAPE CAPTION"
    );
    // A memo makes a copy of the caption paragraph. Its note occurrence
    // must still match the original when the parent falls back.
    let (mut doc, store, images) = display_source("TextBox", "CAPTION", "body");
    let p = &mut doc.sections_mut()[0].paragraphs[0];
    let id = p.runs[0].char_shape_id;
    let hwpforge::core::RunContent::Control(shape) = &mut p.runs[0].content else { panic!() };
    let Control::TextBox { caption, .. } = shape.as_mut() else { panic!() };
    let cap = &mut caption.as_mut().unwrap().paragraphs[0];
    let note = cases::text(cap, "NOTE");
    cap.runs.push(Run::control(Control::footnote(vec![note]), id));
    cap.runs.push(Run::control(Control::memo(vec![]), id));
    p.runs.splice(0..0, [Run::text("1", id), Run::control(Control::compose(". x"), id)]);
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, "1\\. x SHAPE CAPTION[^1] \n\n[^1]: NOTE");
    assert_eq!(
        output.warnings,
        [
            hwpforge::md::MdWarning::MarkupWrittenAsText { section: 0, paragraph: 0 },
            write_loss("compose", "kind_projected_to_text", "paragraphs[0].runs[1]"),
            write_loss(
                "shape_caption",
                "container_flattened",
                "paragraphs[0].runs[2].control.textbox.caption"
            ),
            write_loss("text_box", "container_flattened", "paragraphs[0].runs[2]")
        ]
    );
    let (actual, warnings) = read(&output, "caption_note_occurrence").unwrap();
    assert!(warnings.is_empty());
    let p = &actual["sections"][0]["paragraphs"][0];
    assert_eq!(p["runs"].as_array().unwrap().len(), 2);
    assert_eq!(
        p["runs"][1]["content"]["Control"]["Footnote"]["paragraphs"][0]["runs"][0]["content"]
            ["Text"],
        "NOTE"
    );
}

fn spaces_source(
    context: &str,
    spaces: &str,
    format: &str,
    edge: bool,
) -> (Document<Draft>, HwpxStyleStore, hwpforge::core::ImageStore) {
    let (mut doc, mut store, images) = display_source("TextArt", "PLACE", context);
    let (seed, _, _) = cases::styled_seed();
    let body = &seed.sections()[0].paragraphs[4];
    let plain = body.runs[0].char_shape_id;
    let mut shape = store.char_shape(plain).unwrap().clone();
    shape.underline_type = if format.contains("underline") {
        hwpforge::foundation::UnderlineType::Bottom
    } else {
        hwpforge::foundation::UnderlineType::None
    };
    shape.strikeout_shape = if format.contains("strike") {
        hwpforge::foundation::StrikeoutShape::Solid
    } else {
        hwpforge::foundation::StrikeoutShape::None
    };
    shape.bold = format == "bold";
    let styled = store.push_char_shape(shape);
    doc.for_each_paragraph_mut(|p| {
        if p.runs.iter().any(|r| matches!(r.content.as_control(), Some(Control::TextArt { .. }))) {
            p.runs = if edge {
                vec![Run::text(spaces, styled), Run::text("A", plain), Run::text(spaces, styled)]
            } else {
                vec![Run::text("A", plain), Run::text(spaces, styled), Run::text("B", plain)]
            };
        }
    });
    (doc, store, images)
}

fn assert_spaces(context: &str, spaces: &str, markdown: &str) {
    let (doc, store, images) = spaces_source(context, spaces, "underline", false);
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, markdown, "{context} {spaces:?}");
    assert_eq!(
        output.warnings,
        match context {
            "caption" => vec![write_loss(
                "table_caption",
                "container_flattened",
                "paragraphs[0].runs[0].table.caption"
            )],
            "textbox" =>
                vec![write_loss("text_box", "container_flattened", "paragraphs[0].runs[0]")],
            _ => vec![],
        }
    );
    let (actual, warnings) = read(&output, "underlined_spaces").unwrap();
    assert!(warnings.is_empty());
    let p = display_paragraph(&actual, context);
    assert_eq!(
        p["runs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (
                r["content"]["Text"].as_str().unwrap(),
                r["char_shape_id"]["underline"].as_str().unwrap() == "Bottom",
                r["char_shape_id"]["bold"].as_bool().unwrap(),
                r["char_shape_id"]["strikeout"].as_bool().unwrap(),
            ))
            .collect::<Vec<_>>(),
        [("A", false, false, false), (spaces, true, false, false), ("B", false, false, false)]
    );
}

// 이것을 실패시키는 것: 본문 또는 GFM 칸의 공백 밑줄 분기를 제거하기.
#[test]
fn underlined_spaces_keep_formatting() {
    for (spaces, body, cell) in [
        (" ", "A<u> </u>B", "| A<u> </u>B |\n| --- |"),
        ("     ", "A<u>     </u>B", "| A<u>     </u>B |\n| --- |"),
        ("\t", "A<u>\t</u>B", "| A<u>\t</u>B |\n| --- |"),
        ("\u{a0}", "A<u>\u{a0}</u>B", "| A<u>\u{a0}</u>B |\n| --- |"),
        ("\u{3000}", "A<u>\u{3000}</u>B", "| A<u>\u{3000}</u>B |\n| --- |"),
    ] {
        assert_spaces("body", spaces, body);
        assert_spaces("cell", spaces, cell);
    }
}

// 이것을 실패시키는 것: HTML 공백 조기 반환에서 밑줄도 버리기.
#[test]
fn underlined_spaces_in_html_cells_keep_formatting() {
    assert_spaces(
        "html",
        " ",
        "<table>\n<tbody>\n<tr>\n  <td colspan=\"2\">A<u> </u>B</td>\n</tr>\n</tbody>\n</table>",
    );
}

// 이것을 실패시키는 것: 비보장 글 그룹에서 공백 밑줄을 끄기.
#[test]
fn underlined_spaces_keep_note_and_caption_text() {
    assert_spaces("note", " ", "R[^1]\n\n[^1]: A<u> </u>B");
    assert_spaces("endnote", " ", "R[^e1]\n\n[^e1]: A<u> </u>B");
    assert_spaces("caption", " ", "| CELL |\n| --- |\n\nA<u> </u>B");
    assert_spaces("textbox", " ", "A<u> </u>B");
}

// 이것을 실패시키는 것: 공백 밑줄 태그 제거.
#[test]
fn underlined_struck_spaces_keep_underline() {
    let (doc, store, images) = spaces_source("body", " ", "underline-strike", false);
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, "A<u> </u>B");
    assert!(output.warnings.is_empty());
    let (actual, warnings) = read(&output, "space_formats").unwrap();
    assert!(warnings.is_empty());
    let r = &actual["sections"][0]["paragraphs"][0]["runs"][1];
    assert_eq!(r["content"]["Text"], " ");
    assert_eq!(r["char_shape_id"]["underline"], "Bottom");
    assert_eq!(r["char_shape_id"]["bold"], false);
}

// 이것을 실패시키는 것: 표 뒤 공백을 내부 공백으로 태그 처리하기.
#[test]
fn table_trailing_underlined_spaces_stay_omitted() {
    for (tail, markdown) in [(false, "| CELL |\n| --- |"), (true, "| CELL |\n| --- |\n\nB")] {
        let (mut doc, store, images) = spaces_source("body", " ", "underline", false);
        let p = &mut doc.sections_mut()[0].paragraphs[0];
        p.runs[0] = cases::table(p, "CELL");
        if !tail {
            p.runs.pop();
        }
        let output = encode(doc, &store, &images);
        assert_eq!(output.markdown, markdown);
        assert!(output.warnings.is_empty());
        let (actual, warnings) = read(&output, "space_table").unwrap();
        assert!(warnings.is_empty());
        assert!(actual["sections"][0]["paragraphs"][0]["runs"][0]["content"]["Table"].is_object());
        assert_eq!(
            actual["sections"][0]["paragraphs"].as_array().unwrap().len(),
            if tail { 2 } else { 1 }
        );
    }
}

// 이것을 실패시키는 것: 화면 글 없는 쪽 번호를 내부 공백의 이웃으로 세기.
#[test]
fn invisible_controls_do_not_make_spaces_interior() {
    let (mut doc, store, images) = spaces_source("body", " ", "underline", false);
    let p = &mut doc.sections_mut()[0].paragraphs[0];
    let id = p.runs[0].char_shape_id;
    p.runs[0] = Run::control(
        Control::PageNumber { number: hwpforge::core::section::PageNumber::bottom_center() },
        id,
    );
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, "B");
    assert_eq!(
        output.warnings,
        vec![write_loss("page_number", "omitted", "paragraphs[0].runs[0]")]
    );
    let (actual, warnings) = read(&output, "space_invisible").unwrap();
    assert!(warnings.is_empty());
    assert_eq!(actual["sections"][0]["paragraphs"][0]["runs"][0]["content"]["Text"], "B");
}

// 이것을 실패시키는 것: LF·CR을 포함한 공백을 밑줄 태그로 감싸기.
#[test]
fn underlined_line_endings_keep_existing_bytes() {
    for (spaces, markdown) in [("\n", "A\nB"), ("\r", "A\nB"), ("\n\n", "A\n\nB")] {
        let (doc, store, images) = spaces_source("body", spaces, "underline", false);
        let output = encode(doc, &store, &images);
        assert_eq!(output.markdown, markdown);
        assert!(output.warnings.is_empty());
        let (_, warnings) = read(&output, "space_breaks").unwrap();
        assert!(warnings.is_empty());
    }
}

// 이것을 실패시키는 것: 본문의 네 표지 후보 실패 뒤 태그 재표현 제거.
#[test]
fn quoted_bold_text_uses_tags_after_marker_failure() {
    let source = behavior_case("quoted_bold");
    let output = encode(source.doc, &source.store, &source.images);
    assert_eq!(output.markdown, "<strong>“혁신”</strong>한글");
    assert!(output.warnings.is_empty());
    let (actual, warnings) = read(&output, "quoted_tags").unwrap();
    assert!(warnings.is_empty());
    assert_eq!(
        interpreted_runs(&actual["sections"][0]["paragraphs"][0]),
        [("“혁신”".into(), true, false), ("한글".into(), false, false)]
    );
}

// 이것을 실패시키는 것: 도형 경계 기록 또는 태그 후보의 생성 구분자 제거.
#[test]
fn tagged_shapes_keep_generated_separators() {
    let (mut doc, store, mut images) = cases::styled_seed();
    images.insert("image.png", cases::PNG.to_vec());
    let body = doc.sections()[0].paragraphs[4].clone();
    let plain = body.runs[0].char_shape_id;
    let bold =
        body.runs.iter().find(|r| r.content.as_text() == Some("BOLD")).unwrap().char_shape_id;
    let unit = hwpforge::foundation::HwpUnit::new(1000).unwrap();
    let mut a = cases::text(&body, "");
    a.runs = vec![Run::text("A", bold)];
    let empty = cases::text(&body, "");
    let mut b = cases::text(&body, "");
    b.runs = vec![Run::text("“B”", bold), Run::text("C", plain)];
    let mut host = cases::text(&body, "");
    host.runs = vec![
        cases::picture(&body),
        Run::control(Control::text_box(vec![a, empty], unit, unit), plain),
        Run::control(Control::text_box(vec![b], unit, unit), plain),
    ];
    doc.sections_mut()[0].paragraphs = vec![host];
    let output = encode(doc, &store, &images);
    assert_eq!(
        output.markdown,
        "![image](images/image.png) <strong>A</strong>  <strong>“B”</strong>C"
    );
    assert_eq!(
        output.warnings,
        vec![hwpforge::md::MdWarning::RepresentationLost {
            kind: "text_box",
            reason: "container_flattened",
            paths: vec![
                hwpforge::core::node_path::CorePath::new(0, "paragraphs[0].runs[1]"),
                hwpforge::core::node_path::CorePath::new(0, "paragraphs[0].runs[2]")
            ],
            range: None
        }]
    );
    assert_eq!(output.images.len(), 1);
    assert_eq!(output.images["images/image.png"], cases::PNG);
    let (actual, warnings) = read(&output, "shape_tag_spaces").unwrap();
    assert!(warnings.is_empty());
    let p = &actual["sections"][0]["paragraphs"][0];
    assert_eq!(
        p["runs"].as_array().unwrap().iter().filter(|r| r["content"]["Image"].is_object()).count(),
        1
    );
    let texts = json!({"runs":p["runs"].as_array().unwrap().iter().filter(|r|r["content"]["Text"].is_string()).collect::<Vec<_>>()});
    assert_eq!(
        interpreted_runs(&texts),
        [
            (" ".into(), false, false),
            ("A".into(), true, false),
            ("  ".into(), false, false),
            ("“B”".into(), true, false),
            ("C".into(), false, false)
        ]
    );
}

// 이것을 실패시키는 것: 태그 재표현에서 Plain·Math·Raw 중 하나 버리기.
#[test]
fn tagged_items_keep_controls_math_and_assets() {
    let (mut doc, store, mut images) = cases::styled_seed();
    images.insert("image.png", cases::PNG.to_vec());
    let body = doc.sections()[0].paragraphs[4].clone();
    let plain = body.runs[0].char_shape_id;
    let bold =
        body.runs.iter().find(|r| r.content.as_text() == Some("BOLD")).unwrap().char_shape_id;
    let note = cases::text(&body, "NOTE");
    let mut p = cases::text(&body, "");
    p.runs = vec![
        Run::text("“A”", bold),
        Run::text("B", plain),
        Run::control(Control::compose("C"), plain),
        Run::control(Control::equation("x"), plain),
        Run::text("R", plain),
        Run::control(Control::footnote(vec![note]), plain),
        cases::picture(&body),
    ];
    doc.sections_mut()[0].paragraphs = vec![p];
    let output = encode(doc, &store, &images);
    assert_eq!(
        output.markdown,
        "<strong>“A”</strong>BC$x$R[^1] ![image](images/image.png)\n\n[^1]: NOTE"
    );
    assert_eq!(
        output.warnings,
        vec![
            write_loss("compose", "kind_projected_to_text", "paragraphs[0].runs[2]"),
            write_loss("equation", "kind_projected_to_text", "paragraphs[0].runs[3]")
        ]
    );
    assert_eq!(output.images.len(), 1);
    assert_eq!(output.images["images/image.png"], cases::PNG);
    let (actual, warnings) = read(&output, "mixed_tags").unwrap();
    assert!(warnings.is_empty());
    let ps = actual["sections"][0]["paragraphs"].as_array().unwrap();
    assert_eq!(ps.len(), 1);
    let runs = ps[0]["runs"].as_array().unwrap();
    assert_eq!(runs.iter().filter(|r| r["content"]["Image"].is_object()).count(), 1);
    let notes = runs
        .iter()
        .filter_map(|r| r["content"]["Control"]["Footnote"].as_object())
        .collect::<Vec<_>>();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["paragraphs"][0]["runs"][0]["content"]["Text"], "NOTE");
    assert_eq!(runs.len(), 5);
    assert!(runs[2]["content"]["Control"]["Footnote"].is_object());
    assert!(runs[4]["content"]["Image"].is_object());
    let texts =
        json!({"runs":runs.iter().filter(|r|r["content"]["Text"].is_string()).collect::<Vec<_>>()});
    assert_eq!(
        interpreted_runs(&texts),
        [("“A”".into(), true, false), ("BC$x$R ".into(), false, false)]
    );
}

// 이것을 실패시키는 것: HTML 칸 공백에 Markdown의 가장자리 판정을 적용하기.
#[test]
fn whitespace_only_html_cells_keep_underline_at_the_edges() {
    for (context, markdown) in [
        ("html", "<table>\n<tbody>\n<tr>\n  <td colspan=\"2\"><u>       </u></td>\n</tr>\n</tbody>\n</table>"),
        ("cell", "|         |\n| --- |"),
        ("body", ""),
    ] {
        let (mut doc, store, images) = spaces_source(context, "       ", "underline", false);
        doc.for_each_paragraph_mut(|p| {
            if p.runs.iter().any(|r| r.content.as_text() == Some("       ")) {
                let id = p.runs[1].char_shape_id;
                p.runs = vec![Run::text("       ", id)];
            }
        });
        let output = encode(doc, &store, &images);
        assert_eq!(output.markdown, markdown, "{context}");
        assert!(output.warnings.is_empty());
        let (actual, warnings) = read(&output, "space_only").unwrap();
        assert!(warnings.is_empty());
        if context == "html" {
            let r = &display_paragraph(&actual, context)["runs"][0];
            assert_eq!(r["content"]["Text"], "       ");
            assert_eq!(r["char_shape_id"]["underline"], "Bottom");
        }
    }
}

// 이것을 실패시키는 것: 일반 주석의 left_out 기록을 빼거나 반복 참조마다 경고를 복제하기.
#[test]
fn ordinary_comment_definitions_keep_empty_notes_and_report_once() {
    for (input, references, range) in [
        ("R[^a]\n\n[^a]: <!-- ordinary -->\n", 1, 13..30),
        ("R[^a] S[^a]\n\n[^a]: <!-- ordinary -->\n", 2, 19..36),
    ] {
        assert_definition(
            input,
            &[""],
            references,
            hwpforge::md::MdWarning::RepresentationLost {
                kind: "html_comment",
                reason: "comment_discarded",
                paths: vec![],
                range: Some(range),
            },
            "ordinary",
        );
    }
}

#[test]
fn textbox_flattening_reports_its_source() {
    let (mut doc, store, images) = cases::styled_seed();
    let body = doc.sections()[0].paragraphs[4].clone();
    let mut inside = cases::text(&body, "");
    inside.runs = vec![cases::table(&body, "CELL")];
    let mut host = cases::text(&body, "");
    let size = hwpforge::foundation::HwpUnit::new(8000).unwrap();
    host.runs =
        vec![Run::control(Control::text_box(vec![inside], size, size), body.runs[0].char_shape_id)];
    doc.sections_mut()[0].paragraphs = vec![host];
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, "| CELL |\n| --- |");
    assert_eq!(
        output.warnings,
        vec![write_loss("text_box", "container_flattened", "paragraphs[0].runs[0]")]
    );
    let decoded = MdDecoder::decode_with_default(&output.markdown).unwrap();
    assert!(decoded.warnings.is_empty());
    let paragraphs = &decoded.document.sections()[0].paragraphs;
    let table = paragraphs[0].runs[0].content.as_table().unwrap();
    let cells = table
        .rows
        .iter()
        .flat_map(|row| &row.cells)
        .map(|cell| cell.paragraphs[0].text_content())
        .collect::<Vec<_>>();
    let mut textboxes = 0;
    decoded.document.for_each_paragraph(|p| {
        for run in &p.runs {
            if matches!(run.content.as_control(), Some(Control::TextBox { .. })) {
                textboxes += 1;
            }
        }
    });
    assert_eq!(
        (paragraphs.len(), table.rows.len(), cells, textboxes),
        (1, 1, vec!["CELL".to_owned()], 0)
    );
}

#[test]
fn display_projections_report_their_sources() {
    for kind in ["TextArt", "PathField", "UnknownSummary", "DateCodeField"] {
        assert_display(kind, "DISPLAY", "body", "DISPLAY", "DISPLAY");
    }
    for kind in ["TextBox", "Ellipse", "Polygon"] {
        assert_display(kind, "CAPTION", "body", "SHAPE CAPTION", "SHAPE CAPTION");
    }
    for kind in ["Line", "Rect", "Arc", "Curve", "ConnectLine"] {
        assert_display(kind, "CAPTION", "body", "CAPTION", "CAPTION");
    }
}

#[test]
fn page_furniture_omission_reports_each_source() {
    for (name, key) in [("header", "headers"), ("footer", "footers"), ("master", "master_pages")] {
        let doc = behavior_case(name).doc;
        let source = serde_json::to_value(&doc).unwrap();
        assert_eq!(semantics::required_losses(&source), [format!("/sections/0/{key}")]);
        let warning = match name {
            "header" => write_loss("header", "container_omitted", "header"),
            "footer" => write_loss("footer", "container_omitted", "footer"),
            _ => write_loss("master_page", "container_omitted", "master_pages[0]"),
        };
        assert_behavior(name, "BODY", &[&format!("/sections/0/{key}")], &[&format!("{warning:?}")]);
    }
}

// 이것을 실패시키는 것: 빈 주석 생략 판정을 제거하기.
#[test]
fn empty_notes_disappear_without_literal_references() {
    for kind in ["footnote", "endnote"] {
        for text in ["", " \t"] {
            let (doc, store, images) = note_source(kind, text, false, false, false);

            let source = observed(&doc, &store, &images);
            let output = encode(doc, &store, &images);
            let literal = "BEFOREAFTER";
            assert_eq!(output.markdown, literal);
            assert_eq!(
                output.warnings,
                vec![write_loss(kind, "empty_note", "paragraphs[0].runs[1]")]
            );
            let (actual, warnings) = read(&output, "empty_notes").unwrap();
            assert!(warnings.is_empty());
            let mut expected = source.clone();
            expected["sections"][0]["paragraphs"] =
                json!([plain_value(&source["sections"][0]["paragraphs"][0], literal, 1000)]);
            assert_eq!(actual, expected);
        }
    }
}

// 이것을 실패시키는 것: 글뿐인 주석 문단의 최종 구조 검사를 건너뛰기.
#[test]
fn note_table_syntax_remains_text_inside_the_note() {
    let (doc, store, images) = first_note("table_text_syntax");
    let output = encode(doc, &store, &images);
    assert_eq!(output.markdown, "BODY\\_BEFORE[^1]BODY\\_AFTER\n\n[^1]: A  \\| a \\| \\| \\- \\|");
    assert_eq!(
        output.warnings,
        [hwpforge::md::MdWarning::MarkupWrittenAsText { section: 0, paragraph: 0 }]
    );
    let decoded = MdDecoder::decode_with_default(&output.markdown).unwrap();
    let ps = &decoded.document.sections()[0].paragraphs;
    assert_eq!(ps.len(), 1);
    assert!(ps[0].runs.iter().all(|r| !matches!(r.content, hwpforge::core::RunContent::Table(_))));
    let note = ps[0]
        .runs
        .iter()
        .find_map(|r| match &r.content {
            hwpforge::core::RunContent::Control(c) => match c.as_ref() {
                Control::Footnote { paragraphs, .. } => Some(paragraphs),
                _ => None,
            },
            _ => None,
        })
        .unwrap();
    assert_eq!(note.len(), 1);
    assert_eq!(note[0].text_content(), "A  | a | | - |");
    assert!(note[0].runs.iter().all(|r| matches!(r.content, hwpforge::core::RunContent::Text(_))));
    assert!(decoded.warnings.is_empty());
}

// 이것을 실패시키는 것: 유한 중첩 참조 거부 또는 순환을 E6015로 분류하기.
#[test]
fn repeated_nested_notes_expand_and_cycles_fail_safely() {
    let decoded =
        MdDecoder::decode_with_default("R[^a] S[^a]\n\n[^a]: A[^b]\n\n[^b]: B\n").unwrap();
    assert_eq!(
        decoded.warnings,
        [hwpforge::md::MdWarning::PlacementIncompatible {
            construct: "nested_note",
            path: None,
            range: Some(20..24)
        }]
    );
    let ps = &decoded.document.sections()[0].paragraphs;
    let mut count = 0;
    for run in &ps[0].runs {
        if let hwpforge::core::RunContent::Control(c) = &run.content {
            if let Control::Footnote { paragraphs, .. } = c.as_ref() {
                assert_eq!(paragraphs[0].text_content(), "A");
                let inner = paragraphs[0]
                    .runs
                    .iter()
                    .find_map(|r| match &r.content {
                        hwpforge::core::RunContent::Control(c) => match c.as_ref() {
                            Control::Footnote { paragraphs, .. } => Some(paragraphs),
                            _ => None,
                        },
                        _ => None,
                    })
                    .unwrap();
                assert_eq!(inner[0].text_content(), "B");
                count += 1;
            }
        }
    }
    assert_eq!(count, 2);
    for input in ["R[^a]\n\n[^a]: A[^a]\n", "R[^a]\n\n[^a]: A[^b]\n\n[^b]: B[^a]\n"] {
        assert_eq!(MdDecoder::decode_with_default(input).unwrap_err().code() as u32, 6003);
    }
}
