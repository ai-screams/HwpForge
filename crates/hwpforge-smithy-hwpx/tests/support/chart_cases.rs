#![allow(dead_code)]
use hwpforge_core::{
    chart::{ChartData, ChartType},
    Control, Document, ImageStore, PageSettings, Paragraph, Run, Section,
};
use hwpforge_foundation::{CharShapeIndex, ParaShapeIndex};
use hwpforge_smithy_hwpx::{style_store_for_preset, HwpxDecoder, HwpxEncoder};
use std::io::{Cursor, Write};
#[path = "package.rs"]
pub(super) mod package_tools;
#[path = "xml.rs"]
mod xml;
use hwpforge_core::{
    caption::{Caption, CaptionSide},
    control::GroupChild,
    section::HeaderFooter,
    Table, TableCell, TableRow,
};
use hwpforge_foundation::HwpUnit;
use std::io::Read;

pub(crate) fn package(xml: &str) -> Vec<u8> {
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![Paragraph::with_runs(
            vec![Run::control(
                Control::chart(ChartType::Column, ChartData::category(&["a"], &[("s", &[1.0])])),
                CharShapeIndex::new(0),
            )],
            ParaShapeIndex::new(0),
        )],
        PageSettings::a4(),
    ));
    let base = HwpxEncoder::encode(
        &doc.validate().unwrap(),
        &style_store_for_preset("default").unwrap(),
        &ImageStore::new(),
    )
    .unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let entry = archive.by_index(i).unwrap();
        if entry.name().unwrap().starts_with("Chart/") {
            out.start_file(entry.name().unwrap(), zip::write::SimpleFileOptions::default())
                .unwrap();
            out.write_all(xml.as_bytes()).unwrap();
        } else {
            out.raw_copy_file(entry).unwrap();
        }
    }
    out.finish().unwrap().into_inner()
}

pub(crate) const NORMAL: &str = r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart><c:plotArea><c:lineChart><c:ser><c:tx><c:v>SERIES</c:v></c:tx><c:cat><c:strLit><c:pt idx="0"><c:v>CATEGORY</c:v></c:pt></c:strLit></c:cat><c:val><c:numLit><c:pt idx="0"><c:v>3</c:v></c:pt></c:numLit></c:val></c:ser></c:lineChart></c:plotArea></c:chart></c:chartSpace>"#;
pub(crate) fn text(value: &str) -> Paragraph {
    let mut p = Paragraph::with_runs(
        vec![Run::text(value, CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    p.style_ref = Some(hwpforge_foundation::StyleRef::new(0));
    p
}
pub(crate) fn host(control: Control) -> Paragraph {
    let mut p = text("HOST");
    p.runs.push(Run::control(control, CharShapeIndex::new(0)));
    p
}
fn table(p: Paragraph) -> Table {
    Table::new(vec![TableRow::new(vec![TableCell::new(vec![p], HwpUnit::new(8000).unwrap())])])
}
fn picture(caption: Caption) -> hwpforge_core::image::Image {
    hwpforge_core::image::Image::new(
        "picture.png",
        HwpUnit::new(1000).unwrap(),
        HwpUnit::new(1000).unwrap(),
        hwpforge_core::image::ImageFormat::Png,
    )
    .with_caption(caption)
}
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0,
    0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 8, 215, 99, 248, 207, 192, 0, 0, 3, 1, 1,
    0, 24, 221, 141, 176, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

pub(crate) fn contextual_with_source(
    context: &str,
    part: Option<&str>,
    left: &str,
) -> (Vec<u8>, serde_json::Value) {
    let nested = text(&format!("{left}MARKRIGHT"));
    let size = HwpUnit::new(8000).unwrap();
    let caption = Caption::new(vec![nested.clone()], CaptionSide::Bottom);
    let mut section = Section::with_paragraphs(vec![text("BODY")], PageSettings::a4());
    let mut images = ImageStore::new();
    let paragraph = match context {
        "body" => nested.clone(),
        "footnote" => host(Control::footnote(vec![nested.clone()])),
        "endnote" => host(Control::endnote(vec![nested.clone()])),
        "cell" => Paragraph::with_runs(
            vec![Run::table(table(nested.clone()), CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        ),
        "textbox" => host(Control::text_box(vec![nested.clone()], size, size)),
        "table_caption" => {
            let mut table = table(text("CELL"));
            table.caption = Some(caption.clone());
            Paragraph::with_runs(
                vec![Run::table(table, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )
        }
        "shape_caption" => {
            let mut shape = Control::text_box(vec![text("SHAPE")], size, size);
            if let Control::TextBox { caption: slot, .. } = &mut shape {
                *slot = Some(caption.clone());
            }
            host(shape)
        }
        "picture_caption" => {
            images.insert("picture.png", PNG.to_vec());
            Paragraph::with_runs(
                vec![Run::image(picture(caption.clone()), CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )
        }
        "header" => {
            section.headers = vec![HeaderFooter::all_pages(vec![nested.clone()])];
            text("BODY")
        }
        "footer" => {
            section.footers = vec![HeaderFooter::all_pages(vec![nested.clone()])];
            text("BODY")
        }
        "group_textbox" => host(Control::Group {
            children: vec![GroupChild::Shape(Control::text_box(vec![nested.clone()], size, size))],
            width: size,
            height: size,
            frame: Default::default(),
            placement: None,
            inst_id: None,
        }),
        "memo" => host(Control::memo(vec![nested.clone()])),
        _ => panic!("{context}"),
    };
    section.paragraphs = vec![paragraph];
    let mut doc = Document::new();
    doc.add_section(section);
    let mut source_texts = vec![];
    doc.for_each_paragraph(|p| source_texts.push(p.text_content()));
    let source = serde_json::to_value(&doc).unwrap();
    let doc = doc.validate().unwrap();
    let styles = style_store_for_preset("default").unwrap();
    let bytes = HwpxEncoder::encode(&doc, &styles, &images).unwrap();
    let decoded = HwpxDecoder::decode(&bytes).unwrap();
    assert!(decoded.warnings.is_empty(), "{context}: {:?}", decoded.warnings);
    let mut actual_texts = vec![];
    decoded.document.for_each_paragraph(|p| actual_texts.push(p.text_content()));
    assert_eq!(actual_texts, source_texts, "{context}: source content");
    let decoded_value = serde_json::to_value(&decoded.document).unwrap();
    let path = context_path(context);
    assert_eq!(decoded_value.pointer(path), source.pointer(path), "{context}: source paragraph");
    assert_eq!(decoded.document.sections()[0].page_settings, doc.sections()[0].page_settings);
    assert_eq!(decoded.document.metadata(), doc.metadata());
    let owners: &[&str] = match context {
        "cell" => &["/sections/0/paragraphs/0/runs/0/content/Table/rows/0/cells/0"],
        "textbox" => &["/sections/0/paragraphs/0/runs/1/content/Control/TextBox"],
        "table_caption" => &[
            "/sections/0/paragraphs/0/runs/0/content/Table",
            "/sections/0/paragraphs/0/runs/0/content/Table/caption",
        ],
        "shape_caption" => &[
            "/sections/0/paragraphs/0/runs/1/content/Control/TextBox",
            "/sections/0/paragraphs/0/runs/1/content/Control/TextBox/caption",
        ],
        "picture_caption" => &[
            "/sections/0/paragraphs/0/runs/0/content/Image",
            "/sections/0/paragraphs/0/runs/0/content/Image/caption",
        ],
        "header" => &["/sections/0/headers/0"],
        "footer" => &["/sections/0/footers/0"],
        "group_textbox" => &[
            "/sections/0/paragraphs/0/runs/1/content/Control/Group",
            "/sections/0/paragraphs/0/runs/1/content/Control/Group/children/0/TextBox",
        ],
        _ => &[],
    };
    for owner in owners {
        for key in [
            "width",
            "height",
            "col_span",
            "row_span",
            "apply_page_type",
            "side",
            "gap",
            "placement",
            "frame",
        ] {
            if let Some(expected) =
                source.pointer(owner).and_then(|v| v.get(key)).filter(|v| !v.is_null())
            {
                assert_eq!(
                    decoded_value.pointer(owner).and_then(|v| v.get(key)),
                    Some(expected),
                    "{context}: {owner}/{key}"
                );
            }
        }
    }
    assert_eq!(decoded.image_store.len(), images.len());
    for (_, data) in decoded.image_store.iter() {
        assert_eq!(data, PNG);
    }
    let lookup =
        hwpforge_smithy_hwpx::HwpxStyleLookup::new(&decoded.style_store, &decoded.image_store);
    let source_lookup = hwpforge_smithy_hwpx::HwpxStyleLookup::new(&styles, &images);
    decoded.document.for_each_paragraph(|p| {
        assert_eq!(hwpforge_core::classify_paragraph(p, &lookup), hwpforge_core::ParaKind::Body);
        for run in &p.runs {
            assert_eq!(
                hwpforge_core::StyleLookup::char_bold(&lookup, run.char_shape_id),
                Some(false)
            );
            assert_eq!(
                hwpforge_core::StyleLookup::char_font_name(&lookup, run.char_shape_id),
                hwpforge_core::StyleLookup::char_font_name(&source_lookup, CharShapeIndex::new(0))
            );
            assert_eq!(
                hwpforge_core::StyleLookup::char_font_size(&lookup, run.char_shape_id),
                hwpforge_core::StyleLookup::char_font_size(&source_lookup, CharShapeIndex::new(0))
            );
        }
    });
    if context == "picture_caption" {
        let image =
            decoded.document.sections()[0].paragraphs[0].runs[0].content.as_image().unwrap();
        assert_eq!(hwpforge_core::StyleLookup::image_data(&lookup, &image.path), Some(PNG));
    }
    let chart = package(NORMAL);
    let chart_section = package_tools::section_xml(&chart);
    let begin = chart_section.find("<hp:switch").unwrap();
    let end = begin + chart_section[begin..].find("</hp:switch>").unwrap() + "</hp:switch>".len();
    let switch = &chart_section[begin..end];
    let tree = xml::Element::parse(&chart_section);
    assert_eq!(tree.descendants("hp:switch").len(), 1);
    let replacement = format!("<hp:t>{left}</hp:t>{switch}<hp:t>RIGHT</hp:t>");
    let bytes =
        package_tools::splice(&bytes, &format!("<hp:t>{left}MARKRIGHT</hp:t>"), &replacement);
    let xml = package_tools::section_xml(&bytes);
    let tree = xml::Element::parse(&xml);
    assert_eq!(tree.descendants("hp:switch").len(), 1);
    assert_eq!(tree.descendants("hp:t").iter().filter(|n| n.text == left).count(), 1);
    assert_eq!(tree.descendants("hp:t").iter().filter(|n| n.text == "RIGHT").count(), 1);
    let run = tree
        .descendants("hp:run")
        .into_iter()
        .find(|r| r.children.iter().any(|c| c.name == "hp:switch"))
        .unwrap();
    let index = run.children.iter().position(|c| c.name == "hp:switch").unwrap();
    let neighbours = &run.children[index - 1..=index + 1];
    assert_eq!(
        neighbours.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["hp:t", "hp:switch", "hp:t"]
    );
    assert_eq!(neighbours[0].text, left);
    assert_eq!(neighbours[2].text, "RIGHT");
    assert_eq!(tree.find("hp:chart").attr("chartIDRef"), Some("Chart/chart1.xml"));
    assert_eq!(
        tree.find("hp:case").attr("hp:required-namespace"),
        Some("http://www.hancom.co.kr/hwpml/2016/ooxmlchart")
    );
    let bytes = if let Some(part) = part {
        package_tools::append_entry(&bytes, "Chart/chart1.xml", part.as_bytes())
    } else {
        bytes
    };
    assert_eq!(parts(&bytes).get("Chart/chart1.xml").map(Vec::as_slice), part.map(str::as_bytes));
    (bytes, decoded_value)
}

pub(crate) fn parts(bytes: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut parts = std::collections::BTreeMap::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let name = entry.name().unwrap().to_string();
        let mut data = vec![];
        entry.read_to_end(&mut data).unwrap();
        parts.insert(name, data);
    }
    parts
}

pub(crate) fn context_path(context: &str) -> &'static str {
    const TABLE_CELL_PARAGRAPH: &str =
        "/sections/0/paragraphs/0/runs/0/content/Table/rows/0/cells/0/paragraphs/0";
    const SHAPE_CAPTION_PARAGRAPH: &str =
        "/sections/0/paragraphs/0/runs/1/content/Control/TextBox/caption/paragraphs/0";
    const GROUP_TEXTBOX_PARAGRAPH: &str =
        "/sections/0/paragraphs/0/runs/1/content/Control/Group/children/0/TextBox/paragraphs/0";

    match context {
        "body" => "/sections/0/paragraphs/0",
        "footnote" => "/sections/0/paragraphs/0/runs/1/content/Control/Footnote/paragraphs/0",
        "endnote" => "/sections/0/paragraphs/0/runs/1/content/Control/Endnote/paragraphs/0",
        "cell" => TABLE_CELL_PARAGRAPH,
        "textbox" => "/sections/0/paragraphs/0/runs/1/content/Control/TextBox/paragraphs/0",
        "table_caption" => "/sections/0/paragraphs/0/runs/0/content/Table/caption/paragraphs/0",
        "shape_caption" => SHAPE_CAPTION_PARAGRAPH,
        "picture_caption" => "/sections/0/paragraphs/0/runs/0/content/Image/caption/paragraphs/0",
        "header" => "/sections/0/headers/0/paragraphs/0",
        "footer" => "/sections/0/footers/0/paragraphs/0",
        "group_textbox" => GROUP_TEXTBOX_PARAGRAPH,
        "memo" => "/sections/0/paragraphs/0/runs/1/content/Control/Memo/content/0",
        _ => panic!("{context}"),
    }
}

pub(crate) fn editable(part: Option<&str>, unknown: bool) -> Vec<u8> {
    const INPUT_XML: &str = "<hp:switch><hp:case requiredNamespace=\"urn:unknown\"><hp:unknown/></hp:case><hp:default/></hp:switch>";

    let bytes = contextual("body", part, "LEFT");
    let bytes = if unknown {
        let section = package_tools::section_xml(&bytes);
        let begin = section.find("<hp:switch").unwrap();
        let end = begin + section[begin..].find("</hp:switch>").unwrap() + "</hp:switch>".len();
        package_tools::splice(&bytes, &section[begin..end], INPUT_XML)
    } else {
        bytes
    };
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![Paragraph::with_runs(
            vec![Run::table(table(text("ORIGINAL")), CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )],
        PageSettings::a4(),
    ));
    let base = HwpxEncoder::encode(
        &doc.validate().unwrap(),
        &style_store_for_preset("default").unwrap(),
        &ImageStore::new(),
    )
    .unwrap();
    let decoded = HwpxDecoder::decode(&base).unwrap();
    assert!(decoded.warnings.is_empty());
    let hwpforge_core::RunContent::Table(t) =
        &decoded.document.sections()[0].paragraphs[0].runs[0].content
    else {
        panic!()
    };
    assert_eq!(t.rows[0].cells[0].paragraphs[0].text_content(), "ORIGINAL");
    let section = package_tools::section_xml(&base);
    let start = section.find("<hp:tbl ").unwrap();
    let end = start + section[start..].find("</hp:tbl>").unwrap() + "</hp:tbl>".len();
    let paragraph = format!("<hp:p id=\"2\" paraPrIDRef=\"0\" styleIDRef=\"0\" pageBreak=\"0\" columnBreak=\"0\" merged=\"0\"><hp:run charPrIDRef=\"0\">{}</hp:run></hp:p>", &section[start..end]);
    let bytes = package_tools::splice(&bytes, "</hs:sec>", &format!("{paragraph}</hs:sec>"));
    let tree = xml::Element::parse(&package_tools::section_xml(&bytes));
    assert_eq!(tree.descendants("hp:tbl").len(), 1);
    assert_eq!(tree.descendants("hp:tbl")[0].find("hp:t").text, "ORIGINAL");
    bytes
}

pub(crate) fn contextual(context: &str, part: Option<&str>, left: &str) -> Vec<u8> {
    contextual_with_source(context, part, left).0
}
