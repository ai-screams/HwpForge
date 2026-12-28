use hwpforge::blueprint::builtins::builtin_default;
use hwpforge::core::{
    classify_paragraph, Document, Draft, ImageStore, ListItemKind, ParaKind, Paragraph, StyleLookup,
};
use hwpforge::foundation::UnderlineType;
use hwpforge::hwpx::style_store::HwpxStyleStore;
use hwpforge::hwpx::{HancomStyleSet, HwpxRegistryBridge, HwpxStyleLookup};
use hwpforge::md::MdDecoder;

pub const SEED: &str =
    "# HEADING\n\n- LIST\n\n1. NUMBER\n\n- [x] CHECK\n\nBODY **BOLD** *ITALIC* <u>UNDERLINE</u>";

pub fn styled_seed() -> (Document<Draft>, HwpxStyleStore, ImageStore) {
    let decoded = MdDecoder::decode(SEED, &builtin_default().unwrap()).unwrap();
    assert!(decoded.warnings.is_empty(), "{:?}", decoded.warnings);
    let bridge =
        HwpxRegistryBridge::from_registry_with(&decoded.style_registry, HancomStyleSet::Modern)
            .unwrap();
    let document = bridge.rebind_draft_document(decoded.document).unwrap();
    let store = bridge.into_style_store();
    let images = ImageStore::new();
    assert_seed(&document, &HwpxStyleLookup::new(&store, &images));
    (document, store, images)
}

fn assert_seed(document: &Document<Draft>, lookup: &dyn StyleLookup) {
    let p = &document.sections()[0].paragraphs;
    assert_eq!(p.len(), 5);
    assert!(matches!(classify_paragraph(&p[0], lookup), ParaKind::Heading { level: 1, .. }));
    for (paragraph, kind, checked) in [
        (&p[1], ListItemKind::Bullet, None),
        (&p[2], ListItemKind::Number, None),
        (&p[3], ListItemKind::Bullet, Some(true)),
    ] {
        assert_list(paragraph, lookup, kind, checked);
    }
    assert_eq!(classify_paragraph(&p[4], lookup), ParaKind::Body);
    for (text, style) in [("BOLD", "bold"), ("ITALIC", "italic"), ("UNDERLINE", "underline")] {
        let run = p[4].runs.iter().find(|run| run.content.as_text() == Some(text)).unwrap();
        match style {
            "bold" => assert_eq!(lookup.char_bold(run.char_shape_id), Some(true)),
            "italic" => assert_eq!(lookup.char_italic(run.char_shape_id), Some(true)),
            "underline" => {
                assert_eq!(lookup.char_underline(run.char_shape_id), Some(UnderlineType::Bottom))
            }
            _ => unreachable!(),
        }
    }
}

pub fn assert_list(
    p: &Paragraph,
    lookup: &dyn StyleLookup,
    expected: ListItemKind,
    checked: Option<bool>,
) {
    let ParaKind::ListItem { kind, level, checked: actual_checked, .. } =
        classify_paragraph(p, lookup)
    else {
        panic!("list role lost: {:?}", classify_paragraph(p, lookup));
    };
    assert_eq!((kind, level, actual_checked), (expected, 0, checked));
    let list = lookup.para_list(p.para_shape_id).expect("list membership");
    assert_eq!((list.level(), list.checked()), (0, checked));
}

#[allow(dead_code)]
pub fn control_payloads() -> Vec<(&'static str, serde_json::Value, &'static str)> {
    use serde_json::json;
    let paragraph = json!({
        "runs": [{"content": {"Text": "INNER"}, "char_shape_id": 0}],
        "para_shape_id": 0,
        "column_break": false,
        "page_break": false
    });
    let caption = json!({"side": "Bottom", "gap": 850, "width": null, "paragraphs": [paragraph]});
    vec![
        (
            "FieldBoundary",
            json!({
                "FieldBoundary": {
                    "boundary": {
                        "Start": {
                            "id": "SENTINEL",
                            "kind": "SENTINEL",
                            "name": "SENTINEL",
                            "editable": "SENTINEL",
                            "dirty": "SENTINEL",
                            "z_order": "SENTINEL",
                            "field_id": "SENTINEL",
                            "meta_tag": "SENTINEL",
                            "parameters": [],
                            "annotation": [
                                {
                                    "runs": [{"content": {"Text": "ANNOTATION"}, "char_shape_id": 0}],
                                    "para_shape_id": 0
                                }
                            ]
                        }
                    }
                }
            }),
            "/FieldBoundary/boundary",
        ),
        (
            "TextBox",
            json!({
                "TextBox": {
                    "paragraphs": [paragraph],
                    "width": 1,
                    "height": 1,
                    "text_vertical_align": "Top",
                    "caption": caption
                }
            }),
            "/TextBox/paragraphs",
        ),
        (
            "Hyperlink",
            json!({"Hyperlink": {"text": "SENTINEL", "url": "SENTINEL"}}),
            "/Hyperlink/text",
        ),
        ("Footnote", json!({"Footnote": {"paragraphs": [paragraph]}}), "/Footnote/paragraphs"),
        ("Endnote", json!({"Endnote": {"paragraphs": [paragraph]}}), "/Endnote/paragraphs"),
        (
            "Line",
            json!({
                "Line": {
                    "start": {"x": 1, "y": 1},
                    "end": {"x": 1000, "y": 1},
                    "width": 1,
                    "height": 1,
                    "caption": caption
                }
            }),
            "/Line/start",
        ),
        (
            "Ellipse",
            json!({
                "Ellipse": {
                    "center": {"x": 1, "y": 1},
                    "axis1": {"x": 1, "y": 1},
                    "axis2": {"x": 1, "y": 1},
                    "width": 1,
                    "height": 1,
                    "paragraphs": [paragraph],
                    "caption": caption
                }
            }),
            "/Ellipse/center",
        ),
        (
            "EmbeddedChart",
            json!({
                "EmbeddedChart": {"chart_xml": "<chart/>", "ole_bytes": [1, 2, 3], "width": 1, "height": 1}
            }),
            "/EmbeddedChart/chart_xml",
        ),
        ("Rect", json!({"Rect": {"width": 1, "height": 1, "caption": caption}}), "/Rect/width"),
        (
            "Polygon",
            json!({
                "Polygon": {
                    "vertices": [{"x": 0, "y": 0}, {"x": 1000, "y": 0}, {"x": 0, "y": 1000}],
                    "width": 1,
                    "height": 1,
                    "paragraphs": [paragraph],
                    "caption": caption
                }
            }),
            "/Polygon/vertices",
        ),
        (
            "Equation",
            json!({
                "Equation": {
                    "script": "SENTINEL",
                    "width": 1,
                    "height": 1,
                    "base_line": 1,
                    "text_color": 1,
                    "font": "SENTINEL"
                }
            }),
            "/Equation/script",
        ),
        (
            "Chart",
            json!({
                "Chart": {
                    "chart_type": "Bar",
                    "data": {
                        "Category": {
                            "categories": ["CATEGORY"],
                            "series": [{"name": "SERIES", "values": [3.0]}]
                        }
                    },
                    "width": 1,
                    "height": 1,
                    "legend": "Right",
                    "grouping": "Clustered"
                }
            }),
            "/Chart/chart_type",
        ),
        (
            "Dutmal",
            json!({
                "Dutmal": {
                    "main_text": "SENTINEL",
                    "sub_text": "SENTINEL",
                    "position": "Top",
                    "sz_ratio": 1,
                    "align": "Center",
                    "metadata": {"option": 1}
                }
            }),
            "/Dutmal/main_text",
        ),
        (
            "Compose",
            json!({
                "Compose": {
                    "compose_text": "SENTINEL",
                    "circle_type": "SENTINEL",
                    "char_sz": 1,
                    "compose_type": "SENTINEL",
                    "char_pr_ids": []
                }
            }),
            "/Compose/compose_text",
        ),
        (
            "Arc",
            json!({
                "Arc": {
                    "arc_type": "Normal",
                    "center": {"x": 1, "y": 1},
                    "axis1": {"x": 1, "y": 1},
                    "axis2": {"x": 1, "y": 1},
                    "start1": {"x": 1, "y": 1},
                    "end1": {"x": 1, "y": 1},
                    "start2": {"x": 1, "y": 1},
                    "end2": {"x": 1, "y": 1},
                    "width": 1,
                    "height": 1
                }
            }),
            "/Arc/arc_type",
        ),
        (
            "Curve",
            json!({
                "Curve": {
                    "points": [{"x": 0, "y": 0}, {"x": 1000, "y": 1000}],
                    "segment_types": ["Line"],
                    "width": 1,
                    "height": 1
                }
            }),
            "/Curve/points",
        ),
        (
            "ConnectLine",
            json!({
                "ConnectLine": {
                    "start": {"x": 1, "y": 1},
                    "end": {"x": 1, "y": 1},
                    "control_points": [],
                    "connect_type": "SENTINEL",
                    "width": 1,
                    "height": 1
                }
            }),
            "/ConnectLine/start",
        ),
        (
            "Group",
            json!({
                "Group": {
                    "children": [
                        {
                            "Picture": {
                                "path": "picture.png",
                                "width": 1000,
                                "height": 1000,
                                "format": "Png",
                                "caption": null
                            }
                        },
                        {
                            "TextBox": {
                                "paragraphs": [paragraph],
                                "width": 1000,
                                "height": 1000,
                                "text_vertical_align": "Top"
                            }
                        }
                    ],
                    "width": 1,
                    "height": 1
                }
            }),
            "/Group/children",
        ),
        (
            "TextArt",
            json!({
                "TextArt": {
                    "text": "SENTINEL",
                    "shape": "WAVE2",
                    "font_name": "함초롬바탕",
                    "font_style": "보통",
                    "align": "LEFT",
                    "line_spacing": 1,
                    "char_spacing": 1,
                    "width": 1,
                    "height": 1
                }
            }),
            "/TextArt/text",
        ),
        (
            "Bookmark",
            json!({"Bookmark": {"name": "SENTINEL", "bookmark_type": "Point"}}),
            "/Bookmark/name",
        ),
        (
            "CrossRef",
            json!({
                "CrossRef": {
                    "target": {"Name": "SENTINEL"},
                    "ref_type": "Bookmark",
                    "content_type": "Page",
                    "as_hyperlink": false,
                    "display_text": "SENTINEL"
                }
            }),
            "/CrossRef/target",
        ),
        (
            "Field",
            json!({"Field": {"field_type": "ClickHere", "display_text": "SENTINEL"}}),
            "/Field/field_type",
        ),
        (
            "Memo",
            json!({
                "Memo": {
                    "content": [paragraph],
                    "anchor_runs": [{"content": {"Text": "INNER"}, "char_shape_id": 0}],
                    "metadata": {
                        "shape_id_ref": 1,
                        "number": 1,
                        "id": "SENTINEL",
                        "author": "SENTINEL",
                        "create_datetime": "SENTINEL",
                        "command": "SENTINEL"
                    }
                }
            }),
            "/Memo/content",
        ),
        ("IndexMark", json!({"IndexMark": {"primary": "SENTINEL"}}), "/IndexMark/primary"),
        (
            "UnknownSummary",
            json!({"UnknownSummary": {"token": "$unknown", "display_text": "SENTINEL"}}),
            "/UnknownSummary/token",
        ),
        (
            "DateCodeField",
            json!({"DateCodeField": {"is_time_mode": false, "display_text": "SENTINEL"}}),
            "/DateCodeField/is_time_mode",
        ),
        (
            "PathField",
            json!({"PathField": {"command": "FileName", "display_text": "SENTINEL"}}),
            "/PathField/command",
        ),
        (
            "PageNumber",
            json!({
                "PageNumber": {
                    "number": {
                        "position": "BottomCenter",
                        "number_format": "Digit",
                        "decoration": "None"
                    }
                }
            }),
            "/PageNumber/number",
        ),
        (
            "InlinePageNumber",
            json!({"InlinePageNumber": {"kind": "CurrentPage"}}),
            "/InlinePageNumber/kind",
        ),
        (
            "AutoNumber",
            json!({
                "AutoNumber": {
                    "kind": "Picture",
                    "num": 1,
                    "format": {"number_type": "Digit", "superscript": false}
                }
            }),
            "/AutoNumber/kind",
        ),
        ("NewNumber", json!({"NewNumber": {"kind": "Page", "number": 1}}), "/NewNumber/kind"),
        (
            "PageHiding",
            json!({
                "PageHiding": {
                    "hide_header": true,
                    "hide_footer": false,
                    "hide_master_page": false,
                    "hide_border": false,
                    "hide_fill": false,
                    "hide_page_num": false
                }
            }),
            "/PageHiding/hide_header",
        ),
        ("Unknown", json!({"Unknown": {"tag": "SENTINEL"}}), "/Unknown/tag"),
    ]
}

#[allow(dead_code)]
pub const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 2, 0, 0, 0, 0x90, 0x77, 0x53, 0xDE, 0, 0, 0, 0x0C, 0x49, 0x44, 0x41, 0x54, 8,
    0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0, 0, 3, 1, 1, 0, 0x18, 0xDD, 0x8D, 0xB0, 0, 0, 0, 0, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

#[allow(dead_code)]
pub fn text(template: &Paragraph, value: &str) -> Paragraph {
    let mut p = template.clone();
    p.runs = vec![hwpforge::core::Run::text(value, template.runs[0].char_shape_id)];
    p
}

#[allow(dead_code)]
pub fn table(template: &Paragraph, value: &str) -> hwpforge::core::Run {
    use hwpforge::core::{Run, Table, TableCell, TableRow};
    Run::table(
        Table::new(vec![TableRow::new(vec![TableCell::new(
            vec![text(template, value)],
            hwpforge::foundation::HwpUnit::new(8000).unwrap(),
        )])]),
        template.runs[0].char_shape_id,
    )
}

#[allow(dead_code)]
pub fn picture(template: &Paragraph) -> hwpforge::core::Run {
    use hwpforge::core::{
        image::{Image, ImageFormat},
        Run,
    };
    let size = hwpforge::foundation::HwpUnit::new(1000).unwrap();
    Run::image(
        Image::new("image.png", size, size, ImageFormat::Png),
        template.runs[0].char_shape_id,
    )
}

#[allow(dead_code)]
pub fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
