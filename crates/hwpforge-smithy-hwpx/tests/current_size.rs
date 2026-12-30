#[path = "support/object_wire.rs"]
mod shared;
use hwpforge_core::control::{GroupChild, ShapePoint, ShapeStyle};
use hwpforge_core::{Control, ObjectFrame, Paragraph, Run};
use hwpforge_foundation::{CharShapeIndex, ParaShapeIndex, Size};
use hwpforge_smithy_hwpx::HwpxDecoder;
use shared::xml::Element;
use shared::{encode, picture, tree, u};

fn rect(original: Option<(i32, i32)>) -> Control {
    let mut shape = Control::rect(u(8000), u(6000)).unwrap();
    shape.frame_mut().unwrap().original_size = original.map(|(w, h)| Size::new(u(w), u(h)));
    shape
}

fn group(children: Vec<GroupChild>) -> Control {
    Control::Group {
        frame: ObjectFrame::new(),
        children,
        width: u(8000),
        height: u(6000),
        placement: None,
        inst_id: None,
    }
}

fn encoded(shape: Control) -> Vec<u8> {
    encode(Run::control(shape, CharShapeIndex::new(0)))
}

fn size(node: &Element, tag: &str, expected: (&str, &str)) {
    let size = node.child(tag);
    assert_eq!((size.attr("width"), size.attr("height")), (Some(expected.0), Some(expected.1)));
}

// 이것을 실패시키는 것: 공통 도형 축 함수 호출 제거 / 두 축을 함께 비교해 0 으로 쓰기.
#[test]
fn shape_current_size_elides_each_unchanged_axis() {
    for (original, expected, org) in [
        (None, ("0", "0"), ("8000", "6000")),
        (Some((8000, 3000)), ("0", "6000"), ("8000", "3000")),
        (Some((4000, 6000)), ("8000", "0"), ("4000", "6000")),
    ] {
        let root = tree(&encoded(rect(original)));
        let shape = root.find("hp:rect");
        size(shape, "hp:curSz", expected);
        size(shape, "hp:orgSz", org);
        size(shape, "hp:sz", ("8000", "6000"));
    }
}

// 이것을 실패시키는 것: 그림 curSz 에 축 함수 대신 표시 크기를 쓰기.
#[test]
fn picture_current_size_elides_each_unchanged_axis() {
    for (original, expected) in [(None, ("0", "0")), (Some((2000, 600)), ("1000", "0"))] {
        let mut image = picture();
        image.frame.original_size = original.map(|(w, h)| Size::new(u(w), u(h)));
        let root = tree(&encode(Run::image(image, CharShapeIndex::new(0))));
        size(root.find("hp:pic"), "hp:curSz", expected);
    }
}

// 이것을 실패시키는 것: 최상위 묶음 curSz 에 표시 크기 쓰기 / 자식 zero_cur_sz 호출 제거.
#[test]
fn group_current_size_and_child_override_remain_zero() {
    let root = tree(&encoded(group(vec![GroupChild::Shape(rect(Some((4000, 3000))))])));
    let parent = root.find("hp:container");
    size(parent, "hp:curSz", ("0", "0"));
    size(parent.child("hp:rect"), "hp:curSz", ("0", "0"));
}

// 이것을 실패시키는 것: 독립 회전 도형의 cur 에 표시 크기를 그대로 쓰기.
#[test]
fn rotated_current_size_uses_original_axes() {
    let mut shape = Control::rect(u(100), u(50)).unwrap();
    shape.frame_mut().unwrap().original_size = Some(Size::new(u(100), u(20)));
    if let Control::Rect { style, .. } = &mut shape {
        *style = Some(ShapeStyle { rotation: Some(30.0), ..Default::default() });
    }
    let root = tree(&encoded(shape));
    size(root.find("hp:rect"), "hp:curSz", ("0", "50"));
}

fn displayed(shape: &Control) -> (i32, i32) {
    match shape {
        Control::Rect { width, height, .. }
        | Control::TextBox { width, height, .. }
        | Control::Ellipse { width, height, .. }
        | Control::Line { width, height, .. }
        | Control::Polygon { width, height, .. }
        | Control::Group { width, height, .. } => (width.as_i32(), height.as_i32()),
        _ => panic!("unexpected control"),
    }
}

// 이것을 실패시키는 것: 축 함수를 orgSz 에도 적용해 원래 크기를 0 으로 쓰기.
#[test]
fn current_size_round_trip_preserves_display_and_original_boxes() {
    for original in [None, Some((8000, 3000)), Some((4000, 3000))] {
        let point = ShapePoint::new;
        let shapes = vec![
            rect(None),
            Control::text_box(vec![Paragraph::new(ParaShapeIndex::new(0))], u(8000), u(6000)),
            Control::ellipse(u(8000), u(6000)),
            Control::line(point(0, 0), point(8000, 6000)).unwrap(),
            Control::polygon(vec![point(0, 0), point(8000, 0), point(8000, 6000)]).unwrap(),
            group(vec![GroupChild::Shape(rect(None)), GroupChild::Shape(rect(None))]),
        ];
        for mut shape in shapes {
            shape.frame_mut().unwrap().original_size = original.map(|(w, h)| Size::new(u(w), u(h)));
            let back = HwpxDecoder::decode(&encoded(shape.clone())).unwrap();
            assert!(back.warnings.is_empty(), "{:?}", back.warnings);
            let got =
                back.document.sections()[0].paragraphs[0].runs[0].content.as_control().unwrap();
            assert_eq!(displayed(got), (8000, 6000));
            assert_eq!(got.frame().unwrap().original_size, shape.frame().unwrap().original_size);
        }
        let mut image = picture();
        image.frame.original_size = original.map(|(w, h)| Size::new(u(w), u(h)));
        image.image_extent = Some((u(2000), u(1200)));
        let back = HwpxDecoder::decode(&encode(Run::image(image.clone(), CharShapeIndex::new(0))))
            .unwrap();
        assert!(back.warnings.is_empty(), "{:?}", back.warnings);
        let got = back.document.sections()[0].paragraphs[0].runs[0].content.as_image().unwrap();
        assert_eq!((got.width, got.height), (image.width, image.height));
        assert_eq!(got.frame, image.frame);
        assert_eq!(got.image_extent, image.image_extent);
    }
}
