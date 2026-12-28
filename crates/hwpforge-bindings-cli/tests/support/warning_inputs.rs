use super::errors::cell_package as package;
#[path = "../../../hwpforge-smithy-hwpx/tests/support/xml.rs"]
mod xml;
use hwpforge_core::{Document, ImageStore, PageSettings, Section};
use hwpforge_smithy_hwpx::{
    style_store::{HwpxCharShape, HwpxParaShape, HwpxStyleStore},
    HwpxDecoder, HwpxEncoder,
};

pub fn plain_hwpx(count: usize) -> Vec<u8> {
    let mut document = Document::new();
    document.add_section(Section::with_paragraphs(
        (0..count).map(|_| super::text_para("본문")).collect(),
        PageSettings::a4(),
    ));
    let mut styles = HwpxStyleStore::with_default_fonts("함초롬돋움");
    styles.push_char_shape(HwpxCharShape::default());
    styles.push_para_shape(HwpxParaShape::default());
    styles.push_style(hwpforge_smithy_hwpx::style_store::HwpxStyle::new(
        0, "PARA", "body", "body", 0, 0, 0, 1042, 0,
    ));
    let mut value = serde_json::to_value(&document).unwrap();
    let section = &mut value["sections"][0];
    section["visibility"] = serde_json::json!({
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
        serde_json::json!({"restart_type":0,"count_by":0,"distance":0,"start_number":0});
    section["begin_num"] =
        serde_json::json!({"page":0,"footnote":1,"endnote":1,"pic":0,"tbl":0,"equation":0});
    section["page_border_fills"] =
        serde_json::json!(["BOTH", "EVEN", "ODD"].map(|apply_type| serde_json::json!({
            "apply_type":apply_type,
            "border_fill_id":0,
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
    for p in section["paragraphs"].as_array_mut().unwrap() {
        p["style_ref"] = serde_json::json!(0);
    }
    let document: Document<hwpforge_core::Draft> = serde_json::from_value(value).unwrap();
    let document = document.validate().unwrap();
    let bytes = HwpxEncoder::encode(&document, &styles, &ImageStore::new()).unwrap();
    let decoded = HwpxDecoder::decode(&bytes).unwrap();
    assert!(decoded.warnings.is_empty());
    assert_eq!(
        serde_json::to_value(&document).unwrap(),
        serde_json::to_value(&decoded.document).unwrap()
    );
    bytes
}

pub fn stale_line_cache_hwpx(count: usize) -> Vec<u8> {
    const INPUT_XML: &str = r#"<hp:linesegarray><hp:lineseg textpos="0" vertpos="0" vertsize="1000" textheight="1000" baseline="850" spacing="600" horzpos="0" horzsize="48188" flags="0"/><hp:lineseg textpos="70" vertpos="1600" vertsize="1000" textheight="1000" baseline="850" spacing="600" horzpos="0" horzsize="48188" flags="0"/></hp:linesegarray>"#;

    let bytes = plain_hwpx(count);
    let cache = INPUT_XML;
    let bytes = package::splice(&bytes, "</hp:p>", &format!("{cache}</hp:p>"));
    let tree = xml::Element::parse(&package::section_xml(&bytes));
    assert_eq!(tree.descendants("hp:p").len(), count);
    for p in tree.descendants("hp:p") {
        assert_eq!(p.find("hp:t").text, "본문");
        let lines = p.find("hp:linesegarray").descendants("hp:lineseg");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].attr("textpos"), Some("0"));
        assert_eq!(lines[1].attr("textpos"), Some("70"));
        assert_eq!(lines[1].attr("vertpos"), Some("1600"));
        assert_eq!(lines[1].attr("vertsize"), Some("1000"));
    }
    bytes
}

pub fn plain_document_json() -> String {
    hwpforge::ops::exchange::to_json(&plain_hwpx(1), &Default::default())
        .unwrap()
        .document
        .to_string()
}

pub fn forbidden_text_json() -> String {
    let original: serde_json::Value = serde_json::from_str(&plain_document_json()).unwrap();
    let mut changed = original.clone();
    let text =
        &mut changed["document"]["sections"][0]["paragraphs"][0]["runs"][0]["content"]["Text"];
    assert_eq!(*text, "본문");
    *text = serde_json::json!("BO\u{0001}DY");
    let mut restored = changed.clone();
    restored["document"]["sections"][0]["paragraphs"][0]["runs"][0]["content"]["Text"] =
        serde_json::json!("본문");
    assert_eq!(restored, original);
    changed.to_string()
}
