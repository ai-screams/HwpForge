#![cfg(feature = "ops-md")]
#[path = "support/md_cases.rs"]
mod md_cases;
#[path = "support/md_semantics.rs"]
mod semantics;
use hwpforge::core::{Control, RunContent};
use serde_json::{json, Value};
use std::collections::BTreeSet;

// 이것을 실패시키는 것: 변형 표에서 이름 하나를 제거하기.
#[test]
fn enum_payload_table_matches_schema_names() {
    let schema: Value = serde_json::from_str(include_str!("data/schema_document.json")).unwrap();
    let names = |kind: &str| -> BTreeSet<String> {
        schema["$defs"][kind]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["required"][0].as_str().unwrap().into())
            .collect()
    };
    let controls = md_cases::control_payloads();
    assert_eq!(controls.iter().map(|r| r.0.to_owned()).collect::<BTreeSet<_>>(), names("Control"));
    for (name, payload, path) in &controls {
        let control: Control =
            serde_json::from_value(payload.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let actual = serde_json::to_value(control).unwrap();
        let observed = actual.pointer(path).unwrap_or_else(|| panic!("{name}/{path}"));
        assert!(
            match observed {
                Value::String(s) => !s.is_empty(),
                Value::Array(a) => !a.is_empty(),
                Value::Object(m) => !m.is_empty(),
                Value::Null => false,
                _ => true,
            },
            "{name}/{path}: empty payload"
        );
    }
    let runs = [
        ("Text", json!({"Text":"TEXT"})),
        (
            "InlineText",
            json!({"InlineText":{"segments":[{"Plain":"INLINE"},{"Tab":{"width":1000,"leader":1,"tab_type":1}}]}}),
        ),
        (
            "Image",
            json!({"Image":{"path":"image.png","width":1000,"height":1000,"format":"Png","caption":null}}),
        ),
        (
            "Table",
            json!({
                "Table":hwpforge::core::Table::new(vec![
                    hwpforge::core::TableRow::new(vec![
                        hwpforge::core::TableCell::new(vec![
                            hwpforge::core::Paragraph::with_runs(vec![
                                hwpforge::core::Run::text("CELL",
                                hwpforge::foundation::CharShapeIndex::new(0))
                            ],
                            hwpforge::foundation::ParaShapeIndex::new(0))
                        ],
                        hwpforge::foundation::HwpUnit::new(1000).unwrap())
                    ])
                ])
            }),
        ),
        ("Control", json!({"Control":{"Hyperlink":{"text":"LINK","url":"https://example.com"}}})),
    ];
    assert_eq!(runs.iter().map(|r| r.0.to_owned()).collect::<BTreeSet<_>>(), names("RunContent"));
    for (name, payload) in runs {
        let _: RunContent =
            serde_json::from_value(payload).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

fn check_path(source: Value, path: &str) {
    let before = source.pointer(path).unwrap_or_else(|| panic!("{path} in {source}")).clone();
    assert!(before.is_string() || before.is_number() || before.is_boolean(), "{path}");
    if let Some(text) = before.as_str() {
        assert!(!text.is_empty(), "{path}");
    }
    let mut changed = source.clone();
    *changed.pointer_mut(path).unwrap() = if before.is_string() {
        json!("CHANGED")
    } else if before.is_boolean() {
        json!(!before.as_bool().unwrap())
    } else {
        json!(999)
    };
    assert_eq!(
        semantics::differences(&source, &changed),
        [semantics::KnownDifference {
            path: path.into(),
            expected: before,
            actual: changed.pointer(path).unwrap().clone()
        }],
        "{path}"
    );
}

// 이것을 실패시키는 것: 표시 글 payload 하나를 빈 문자열로 바꾸기.
#[test]
fn displayed_payloads_are_nonempty_and_compared() {
    for (name, payload, _) in md_cases::control_payloads() {
        let key = match name {
            "PathField" | "UnknownSummary" | "DateCodeField" => "display_text",
            "TextArt" => "text",
            "TextBox" => "caption/paragraphs/0/runs/0/content/Text",
            _ => continue,
        };
        check_path(payload, &format!("/{name}/{key}"));
    }
}
// 이것을 실패시키는 것: 묶음 자식 교환을 원순서로 바꾸거나 Picture·Shape 하위 경로 비교를 생략하기.
#[test]
fn group_children_keep_payloads_and_order() {
    let (_, source, _) = md_cases::control_payloads().into_iter().find(|r| r.0 == "Group").unwrap();
    for path in [
        "/Group/children/0/Picture/path",
        "/Group/children/1/TextBox/paragraphs/0/runs/0/content/Text",
    ] {
        check_path(source.clone(), path);
    }
    let mut changed = source.clone();
    changed["Group"]["children"].as_array_mut().unwrap().swap(0, 1);
    assert_eq!(
        semantics::differences(&source, &changed)
            .iter()
            .map(|d| d.path.as_str())
            .collect::<Vec<_>>(),
        [
            "/Group/children/0/Picture",
            "/Group/children/0/TextBox",
            "/Group/children/1/Picture",
            "/Group/children/1/TextBox"
        ]
    );
}
// 이것을 실패시키는 것: 인라인 Tab 또는 Plain 하위 비교를 생략하기.
#[test]
fn inline_segments_keep_text_tabs_and_line_breaks() {
    let source = json!({"InlineText":{"segments":[{"Plain":"A\nB"},{"Tab":{"width":1000,"leader":1,"tab_type":1}}]}});
    let _: RunContent = serde_json::from_value(source.clone()).unwrap();
    for path in ["/InlineText/segments/0/Plain", "/InlineText/segments/1/Tab/width"] {
        check_path(source.clone(), path);
    }
}
// 이것을 실패시키는 것: 캡션 문단 하위 경로를 비교에서 제외하기.
#[test]
fn captions_keep_their_nested_payloads() {
    let p = json!({"runs":[{"content":{"Text":"CAPTION"},"char_shape_id":0}],"para_shape_id":0});
    let caption = json!({"side":"Bottom","gap":850,"paragraphs":[p]});
    let table = hwpforge::core::Table::new(vec![hwpforge::core::TableRow::new(vec![
        hwpforge::core::TableCell::new(vec![], hwpforge::foundation::HwpUnit::new(1000).unwrap()),
    ])]);
    let mut table = serde_json::to_value(table).unwrap();
    table["caption"] = caption.clone();
    let mut image = serde_json::to_value(hwpforge::core::image::Image::new(
        "image.png",
        hwpforge::foundation::HwpUnit::new(1000).unwrap(),
        hwpforge::foundation::HwpUnit::new(1000).unwrap(),
        hwpforge::core::image::ImageFormat::Png,
    ))
    .unwrap();
    image["caption"] = caption;
    for source in [
        json!({"Table":table}),
        json!({"Image":image}),
        md_cases::control_payloads().into_iter().find(|r| r.0 == "TextBox").unwrap().1,
    ] {
        if source.get("TextBox").is_some() {
            let _: Control = serde_json::from_value(source.clone()).unwrap();
        } else {
            let _: RunContent = serde_json::from_value(source.clone()).unwrap();
        }
        let key = source.as_object().unwrap().keys().next().unwrap();
        check_path(source.clone(), &format!("/{key}/caption/paragraphs/0/runs/0/content/Text"));
    }
}
// 이것을 실패시키는 것: 메모 앵커 또는 필드 annotation 비교를 생략하기.
#[test]
fn memo_anchors_and_field_annotations_remain_visible() {
    for (name, payload, _) in md_cases::control_payloads() {
        let paths: &[&str] = match name {
            "Memo" => &["/Memo/content/0/runs/0/content/Text", "/Memo/anchor_runs/0/content/Text"],
            "FieldBoundary" => &["/FieldBoundary/boundary/Start/annotation/0/runs/0/content/Text"],
            _ => continue,
        };
        for path in paths {
            check_path(payload.clone(), path);
        }
    }
}
// 이것을 실패시키는 것: 머리말·꼬리말·바탕쪽 운반체 하나를 비교에서 제외하기.
#[test]
fn section_carriers_keep_nested_content() {
    use hwpforge::core::{
        section::{HeaderFooter, MasterPage},
        PageSettings, Paragraph, Run, Section,
    };
    use hwpforge::foundation::{ApplyPageType, CharShapeIndex, ParaShapeIndex};
    let paragraph = Paragraph::with_runs(
        vec![Run::text("CARRIER", CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    let mut section = Section::with_paragraphs(vec![paragraph.clone()], PageSettings::a4());
    section.headers = vec![HeaderFooter::all_pages(vec![paragraph.clone()])];
    section.footers = vec![HeaderFooter::all_pages(vec![paragraph.clone()])];
    section.master_pages = Some(vec![MasterPage::new(ApplyPageType::Both, vec![paragraph])]);
    let source = serde_json::to_value(section).unwrap();
    for path in [
        "/headers/0/paragraphs/0/runs/0/content/Text",
        "/footers/0/paragraphs/0/runs/0/content/Text",
        "/master_pages/0/paragraphs/0/runs/0/content/Text",
    ] {
        check_path(source.clone(), path);
    }
}
// 이것을 실패시키는 것: 문단의 column_break 또는 목록 소속 비교를 제외하기.
#[test]
fn paragraph_and_section_properties_remain_visible() {
    let (mut document, store, images) = md_cases::styled_seed();
    document.sections_mut()[0].paragraphs[1].column_break = true;
    document.sections_mut()[0].paragraphs[2].page_break = true;
    document.sections_mut()[0].column_settings = Some(
        hwpforge::core::column::ColumnSettings::equal_columns(
            2,
            hwpforge::foundation::HwpUnit::new(1000).unwrap(),
        )
        .unwrap(),
    );
    document.sections_mut()[0].page_number =
        Some(hwpforge::core::section::PageNumber::bottom_center());
    let source = serde_json::to_value(&document).unwrap();
    for path in [
        "/sections/0/paragraphs/1/column_break",
        "/sections/0/paragraphs/2/page_break",
        "/sections/0/paragraphs/0/para_shape_id",
        "/sections/0/paragraphs/1/para_shape_id",
        "/sections/0/page_settings/margin_left",
        "/sections/0/column_settings/columns/0/gap",
        "/sections/0/page_number/position",
    ] {
        check_path(source.clone(), path);
    }
    let lookup = hwpforge::hwpx::HwpxStyleLookup::new(&store, &images);
    md_cases::assert_list(
        &document.sections()[0].paragraphs[1],
        &lookup,
        hwpforge::core::ListItemKind::Bullet,
        None,
    );
}
