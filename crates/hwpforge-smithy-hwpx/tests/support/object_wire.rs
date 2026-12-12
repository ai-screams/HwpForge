#[path = "encoding.rs"]
mod encoding;
#[path = "package.rs"]
pub(super) mod package;
#[path = "xml.rs"]
pub(super) mod xml;

use hwpforge_core::image::{Image, ImageStore};
use hwpforge_core::{Document, PageSettings, Paragraph, Run, Section};
use hwpforge_foundation::{HwpUnit, ParaShapeIndex};
use hwpforge_smithy_hwpx::{EncodeOptions, HwpxEncoder};

pub(super) fn u(value: i32) -> HwpUnit {
    HwpUnit::new(value).unwrap()
}

pub(super) fn picture() -> Image {
    Image::from_path("BinData/swatch.png", u(1000), u(600))
}

pub(super) fn encode(run: Run) -> Vec<u8> {
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![Paragraph::with_runs(vec![run], ParaShapeIndex::new(0))],
        PageSettings::a4(),
    ));
    let mut images = ImageStore::new();
    images.insert("swatch.png", vec![0x89, b'P', b'N', b'G']);
    let outcome = HwpxEncoder::encode_with_diagnostics(
        &doc.validate().unwrap(),
        &encoding::dotum_styles(),
        &images,
        EncodeOptions::default(),
    )
    .unwrap();
    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);
    outcome.bytes
}

pub(super) fn tree(bytes: &[u8]) -> xml::Element {
    xml::Element::parse(&package::section_xml(bytes))
}
