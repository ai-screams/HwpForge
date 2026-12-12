//! Object placement and stacking order in lossless Markdown.

#[path = "support/lossless.rs"]
mod lossless;
use lossless::document::{para, text, u};
use lossless::{decode_body, encode, round_trip};

use hwpforge_core::control::{FieldBoundary, FieldStart, GroupChild};
use hwpforge_core::image::{Image, ImageFormat};
use hwpforge_core::placement::ObjectPlacement;
use hwpforge_core::{Control, ObjectFrame, Run};
use hwpforge_foundation::CharShapeIndex;

fn rectangle(placement: Option<ObjectPlacement>) -> Control {
    Control::Rect {
        width: u(100),
        height: u(100),
        frame: ObjectFrame::new(),
        placement,
        caption: None,
        style: None,
    }
}

fn objects(placement: Option<ObjectPlacement>) -> Vec<Run> {
    let mut image = Image::new("picture.png", u(100), u(100), ImageFormat::Png);
    image.placement = placement.clone();
    let shape = rectangle(placement.clone());
    let group = Control::Group {
        children: vec![GroupChild::Shape(shape.clone()), GroupChild::Picture(image.clone())],
        width: u(100),
        height: u(100),
        frame: ObjectFrame::new(),
        placement,
        inst_id: None,
    };
    vec![
        Run::control(shape, CharShapeIndex::new(0)),
        Run::image(image, CharShapeIndex::new(0)),
        Run::control(group, CharShapeIndex::new(0)),
    ]
}

/// 이것을 실패시키는 것: 쌓임 순서 방출 삭제 · 읽기 삭제 · 도형/그룹 허용 목록에서 제외.
#[test]
fn objects_round_trip_their_z_order() {
    for z in [7, -1, i32::MIN, i32::MAX] {
        for run in objects(Some(ObjectPlacement::legacy_inline_defaults().with_z_order(z))) {
            let md = encode(vec![run.clone()]).unwrap();
            assert!(md.contains(&format!("data-z-order=\"{z}\"")));
            assert_eq!(round_trip(run.clone()), run);
        }
    }
}

/// 이것을 실패시키는 것: 0일 때도 쌓임 순서 속성 방출.
#[test]
fn zero_z_order_writes_no_attribute() {
    for placement in [None, Some(ObjectPlacement::legacy_inline_defaults())] {
        for run in objects(placement) {
            let md = encode(vec![run.clone()]).unwrap();
            assert!(!md.contains("data-z-order="));
            assert_eq!(round_trip(run.clone()), run);
        }
    }
}

/// 이것을 실패시키는 것: PLACE 없는 쌓임 순서 허용 · 잘못된 정수를 0으로 읽기.
#[test]
fn z_order_requires_a_placement_and_a_signed_integer() {
    let bare = r#"<rect data-char-shape="0" data-width-unit="100" data-height-unit="100" data-z-order="7"/>"#;
    assert!(decode_body(bare).is_err());
    let md = encode(vec![Run::control(
        rectangle(Some(ObjectPlacement::legacy_inline_defaults().with_z_order(7))),
        CharShapeIndex::new(0),
    )])
    .unwrap();
    for value in ["x", "2147483648", "-2147483649"] {
        let invalid = md.replace("data-z-order=\"7\"", &format!("data-z-order=\"{value}\""));
        assert!(hwpforge_smithy_md::MdDecoder::decode_lossless(&invalid).is_err(), "{value}");
    }
}

/// 이것을 실패시키는 것: field-start의 문자열 쌓임 순서를 허용 목록에서 제외.
#[test]
fn a_field_start_keeps_its_own_z_order_attribute() {
    let mut start = FieldStart::default();
    start.id = "field".into();
    start.kind = "FORMULA".into();
    start.z_order = "layer -01".into();
    let runs = vec![
        Run::control(
            Control::FieldBoundary { boundary: FieldBoundary::Start(Box::new(start)) },
            CharShapeIndex::new(0),
        ),
        text("body"),
        Run::control(
            Control::FieldBoundary {
                boundary: FieldBoundary::End { begin_id: "field".into(), field_id: "end".into() },
            },
            CharShapeIndex::new(0),
        ),
    ];
    let md = encode(runs.clone()).unwrap();
    assert!(md.contains("data-z-order=\"layer -01\""));
    assert!(!md.contains("data-treat-as-char"));
    let decoded = hwpforge_smithy_md::MdDecoder::decode_lossless(&md).unwrap();
    assert_eq!(decoded.sections()[0].paragraphs[0], para(runs));
}
