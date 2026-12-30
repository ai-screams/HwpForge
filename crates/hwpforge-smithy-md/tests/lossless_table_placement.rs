//! A table carries its placement while retaining an open attribute grammar.

#[path = "support/lossless.rs"]
mod lossless;
use lossless::document::{para, text, u};
use lossless::{decode_body, encode, round_trip};

use hwpforge_core::caption::{Caption, CaptionSide};
use hwpforge_core::placement::{
    HorzAlign, ObjectPlacement, ObjectRelativeTo, ObjectTextFlow, ObjectTextWrap, VertAlign,
};
use hwpforge_core::table::{CellZone, Table, TableCell, TableMargin, TableRow};
use hwpforge_core::Run;
use hwpforge_foundation::CharShapeIndex;
use hwpforge_smithy_md::MdError;

const PLACE: [(&str, &str); 13] = [
    ("data-text-wrap", "InFrontOfText"),
    ("data-text-flow", "LargestOnly"),
    ("data-treat-as-char", "false"),
    ("data-flow-with-text", "true"),
    ("data-allow-overlap", "true"),
    ("data-vert-rel-to", "Paper"),
    ("data-horz-rel-to", "Column"),
    ("data-vert-offset-unit", "-1360"),
    ("data-horz-offset-unit", "5952"),
    ("data-vert-align", "CENTER"),
    ("data-horz-align", "RIGHT"),
    ("data-affect-line-spacing", "true"),
    ("data-hold-anchor", "true"),
];

fn place_attrs() -> String {
    PLACE.iter().map(|(name, value)| format!(" {name}=\"{value}\"")).collect()
}

fn table(placement: Option<ObjectPlacement>) -> Table {
    let mut table = Table::new(vec![TableRow::new(vec![TableCell::new(
        vec![para(vec![text("cell")])],
        u(9000),
    )])]);
    table.placement = placement;
    table
}

fn read_table(attrs: &str) -> Result<Table, MdError> {
    let d = decode_body(&format!(
        r#"<table data-char-shape="0" {attrs}><tr><td data-width-unit="9000"><p data-para-shape="0"><span data-char-shape="0">cell</span></p></td></tr></table>"#
    ))?;
    Ok(d.sections()[0].paragraphs[0].runs[0].content.as_table().unwrap().clone())
}

fn floating() -> ObjectPlacement {
    let mut p = ObjectPlacement::legacy_inline_defaults().with_z_order(4);
    p.text_wrap = ObjectTextWrap::InFrontOfText;
    p.text_flow = ObjectTextFlow::LargestOnly;
    p.treat_as_char = false;
    p.flow_with_text = true;
    p.allow_overlap = true;
    p.vert_rel_to = ObjectRelativeTo::Paper;
    p.horz_rel_to = ObjectRelativeTo::Column;
    p.vert_offset = u(-1360);
    p.horz_offset = u(5952);
    p.vert_align = VertAlign::Center;
    p.horz_align = HorzAlign::Right;
    p.affect_line_spacing = true;
    p.hold_anchor_and_so = true;
    p
}

/// 이것을 실패시키는 것: 표 전체에 닫힌 속성 문법 적용.
#[test]
fn tables_written_before_placement_still_read() {
    let attrs = r#"data-caption="caption" data-no-adjust="true" data-cell-zones="0,0,0,0,9" data-size-protect="true" future-attribute="ignored""#;
    let mut expected = table(None)
        .with_caption(Caption::new(vec![para(vec![text("caption")])], CaptionSide::Bottom))
        .with_no_adjust(true)
        .with_cell_zones(vec![CellZone::new(0, 0, 0, 0, 9)]);
    expected.frame.size_protect = true;
    assert_eq!(read_table(attrs).unwrap(), expected);
}

/// 이것을 실패시키는 것: 표 배치 방출 삭제 · 읽은 배치 부착 삭제 · 바깥 여백 사본 비우기 삭제.
#[test]
fn a_table_round_trips_its_placement() {
    for placement in [
        None,
        Some(ObjectPlacement::legacy_inline_defaults().with_z_order(4)),
        Some(floating()),
        Some(ObjectPlacement::legacy_inline_defaults()),
    ] {
        let run = Run::table(table(placement.clone()), CharShapeIndex::new(0));
        let md = encode(vec![run.clone()]).unwrap();
        assert_eq!(md.contains("data-treat-as-char="), placement.is_some());
        assert_eq!(round_trip(run.clone()), run);
    }
    let margin = TableMargin { left: u(1), right: u(2), top: u(3), bottom: u(4) };
    let mut p = floating();
    p.out_margin = Some(margin);
    let mut with_margin = table(Some(p));
    with_margin.out_margin = Some(margin);
    let md = encode(vec![Run::table(with_margin.clone(), CharShapeIndex::new(0))]).unwrap();
    assert!(!md.contains("data-out-margin-"));
    let read = round_trip(Run::table(with_margin.clone(), CharShapeIndex::new(0)));
    let mut expected = with_margin;
    expected.placement = Some(floating());
    expected.out_margin = None;
    assert_eq!(read.content.as_table().unwrap(), &expected);
}

/// 이것을 실패시키는 것: 누락된 배치 속성을 기본값으로 · PLACE 없는 쌓임 순서 허용.
#[test]
fn a_table_placement_must_be_whole() {
    let attrs = place_attrs();
    assert_eq!(read_table(&attrs).unwrap().placement, Some(floating().with_z_order(0)));
    for (name, value) in PLACE {
        let partial = attrs.replace(&format!(" {name}=\"{value}\""), "");
        assert!(
            matches!(read_table(&partial), Err(MdError::LosslessMissingAttribute { attribute, .. }) if attribute == name),
            "missing {name}"
        );
    }
    assert!(matches!(
        read_table(r#"data-z-order="4""#),
        Err(MdError::LosslessMissingAttribute { attribute: "data-text-wrap", .. })
    ));
}

/// 이것을 실패시키는 것: 표에서도 바깥 여백 속성 조회.
#[test]
fn a_table_ignores_out_margin_attributes() {
    let margin = r#"data-out-margin-left-unit="x" data-out-margin-right-unit="2" data-out-margin-top-unit="3" data-out-margin-bottom-unit="4""#;
    assert_eq!(read_table(margin).unwrap(), table(None));
    assert_eq!(
        read_table(&format!("{} {margin}", place_attrs())).unwrap(),
        table(Some(floating().with_z_order(0)))
    );
    assert_eq!(
        read_table(&format!(r#"{} data-out-margin-left-unit="x""#, place_attrs())).unwrap(),
        table(Some(floating().with_z_order(0)))
    );
}

/// 이것을 실패시키는 것: 표 배치 값을 기본값으로 읽기 · 중복 쌓임 순서 조회 생략.
#[test]
fn a_table_uses_the_object_placement_value_rules() {
    let attrs = format!("{} data-z-order=\"4\"", place_attrs());
    for (name, value, invalid) in [
        ("data-text-wrap", "InFrontOfText", "Wavy"),
        ("data-treat-as-char", "false", "1"),
        ("data-vert-offset-unit", "-1360", "100000001"),
        ("data-z-order", "4", "x"),
        ("data-z-order", "4", "2147483648"),
    ] {
        let invalid_attrs =
            attrs.replace(&format!("{name}=\"{value}\""), &format!("{name}=\"{invalid}\""));
        assert!(
            matches!(read_table(&invalid_attrs), Err(MdError::LosslessInvalidAttribute { attribute, .. }) if attribute == name),
            "{invalid_attrs}"
        );
    }
    assert!(matches!(
        read_table(&format!(r#"{attrs} data-z-order="4""#)),
        Err(MdError::LosslessParse { detail }) if detail == "<table> repeats data-z-order"
    ));
}
