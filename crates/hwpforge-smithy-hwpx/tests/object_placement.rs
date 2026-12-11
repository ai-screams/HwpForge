#[path = "support/object_placement.rs"]
mod shared;
use shared::*;

use hwpforge_core::image::ImageStore;
use hwpforge_core::run::Run;
use hwpforge_core::section::Section;
use hwpforge_core::{Document, PageSettings, Paragraph};
use hwpforge_foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};
use hwpforge_smithy_hwpx::style_store::{HwpxCharShape, HwpxParaShape, HwpxStyleStore};
use hwpforge_smithy_hwpx::HwpxEncoder;

/// A text box (a rectangle with text) writes its corner ratio too.
/// 이것을 실패시키는 것: 글상자 인코더의 `ratio: 0` 복귀.
#[test]
fn text_box_corner_ratio_is_written() {
    use hwpforge_core::control::{Control, ShapeStyle};
    let para = |t: &str| {
        Paragraph::with_runs(vec![Run::text(t, CharShapeIndex::new(0))], ParaShapeIndex::new(0))
    };
    let mut tb = Control::text_box(
        vec![para("box")],
        HwpUnit::new(8000).unwrap(),
        HwpUnit::new(3000).unwrap(),
    );
    if let Control::TextBox { style, .. } = &mut tb {
        *style = Some(ShapeStyle { corner_ratio: Some(20), ..Default::default() });
    }
    let host = Paragraph::with_runs(
        vec![Run::control(tb, CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(vec![host], PageSettings::a4()));
    // 이것을 실패시키는 것: 합성 fixture에서 참조하는 원본 글꼴 정의 누락.
    let mut styles = HwpxStyleStore::with_default_fonts("함초롬바탕");
    styles.push_char_shape(HwpxCharShape::default());
    styles.push_para_shape(HwpxParaShape::default());
    let bytes =
        HwpxEncoder::encode(&doc.validate().expect("validate"), &styles, &ImageStore::new())
            .expect("encode");
    let (start, _) = element_and_pos(&section_xml(&bytes), "hp:rect");
    assert_eq!(attr(&start, "ratio"), "20");
}

// 이것을 실패시키는 것: numberingType 의 treat_as_char 조건을 지우기 / Some 배치의 오프셋을 0 으로 쓰기.
#[test]
fn inline_shape_carries_position_without_changing_inline_attributes() {
    use hwpforge_core::{Control, ObjectPlacement, ObjectRelativeTo};
    let mut shape =
        Control::rect(HwpUnit::new(8000).unwrap(), HwpUnit::new(6000).unwrap()).unwrap();
    if let Control::Rect { placement, .. } = &mut shape {
        let mut inline = ObjectPlacement::legacy_inline_defaults();
        inline.vert_rel_to = ObjectRelativeTo::Paper;
        inline.horz_rel_to = ObjectRelativeTo::Paper;
        *placement = Some(
            inline
                .with_vert_offset(HwpUnit::new(36512).unwrap())
                .with_horz_offset(HwpUnit::new(18977).unwrap())
                .with_allow_overlap(true),
        );
    }
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![Paragraph::with_runs(
            vec![Run::control(shape, CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )],
        PageSettings::a4(),
    ));
    let mut styles = HwpxStyleStore::with_default_fonts("함초롬바탕");
    styles.push_char_shape(HwpxCharShape::default());
    styles.push_para_shape(HwpxParaShape::default());
    let bytes = HwpxEncoder::encode(&doc.validate().unwrap(), &styles, &ImageStore::new()).unwrap();
    let tree = shared::xml::Element::parse(&section_xml(&bytes));
    let rect = tree.find("hp:rect");
    for (name, value) in
        [("numberingType", "NONE"), ("textWrap", "TOP_AND_BOTTOM"), ("textFlow", "BOTH_SIDES")]
    {
        assert_eq!(rect.attr(name), Some(value), "{name}");
    }
    let pos = rect.child("hp:pos");
    for (name, value) in [
        ("treatAsChar", "1"),
        ("vertRelTo", "PAPER"),
        ("horzRelTo", "PAPER"),
        ("vertOffset", "36512"),
        ("horzOffset", "18977"),
        ("allowOverlap", "1"),
        ("flowWithText", "0"),
        ("affectLSpacing", "0"),
        ("holdAnchorAndSO", "0"),
        ("vertAlign", "TOP"),
        ("horzAlign", "LEFT"),
    ] {
        assert_eq!(pos.attr(name), Some(value), "{name}");
    }
}
