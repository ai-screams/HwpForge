#[path = "support/object_wire.rs"]
mod shared;
use hwpforge_core::control::GroupChild;
use hwpforge_core::image::{Image, ImageCrop, ImageFormat};
use hwpforge_core::{Caption, CaptionSide, Control, ObjectFrame, ObjectPlacement, Paragraph, Run};
use hwpforge_foundation::{CharShapeIndex, ParaShapeIndex};
use hwpforge_smithy_hwpx::HwpxDecoder;
use shared::{encode, picture, tree, u};

/// Children every picture writes before the image dimensions, in Hancom's order.
const FRAME_AND_IMAGE: [&str; 10] = [
    "hp:offset",
    "hp:orgSz",
    "hp:curSz",
    "hp:flip",
    "hp:rotationInfo",
    "hp:renderingInfo",
    "hc:img",
    "hp:imgRect",
    "hp:imgClip",
    "hp:inMargin",
];

fn picture_children(tail: &[&'static str]) -> Vec<&'static str> {
    FRAME_AND_IMAGE.iter().chain(tail).copied().collect()
}

fn picture_run(image: Image) -> Run {
    Run::image(image, CharShapeIndex::new(0))
}

fn grouped(image: Image) -> Run {
    Run::control(
        Control::Group {
            frame: ObjectFrame::new(),
            children: vec![GroupChild::Picture(image)],
            width: u(1000),
            height: u(600),
            placement: None,
            inst_id: None,
        },
        CharShapeIndex::new(0),
    )
}

// 이것을 실패시키는 것: img 를 imgDim 뒤로 되돌리기 / effects 를 outMargin 뒤에 두기.
#[test]
fn picture_children_follow_image_then_effects_then_position_order() {
    let root = tree(&encode(picture_run(picture())));
    assert_eq!(
        root.find("hp:pic").child_names(),
        picture_children(&["hp:imgDim", "hp:effects", "hp:sz", "hp:pos", "hp:outMargin"])
    );
}

// 이것을 실패시키는 것: caption 을 effects 앞으로 옮기기.
#[test]
fn picture_caption_follows_all_other_children() {
    let mut image = picture();
    image.caption = Some(Caption::new(
        vec![Paragraph::with_runs(
            vec![Run::text("그림 설명", CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )],
        CaptionSide::Bottom,
    ));
    let root = tree(&encode(picture_run(image)));
    assert_eq!(
        root.find("hp:pic").child_names(),
        picture_children(&[
            "hp:imgDim",
            "hp:effects",
            "hp:sz",
            "hp:pos",
            "hp:outMargin",
            "hp:caption"
        ])
    );
}

// 이것을 실패시키는 것: effects 직렬화를 끄기.
#[test]
fn grouped_picture_ends_with_effects_without_position_children() {
    let root = tree(&encode(grouped(picture())));
    assert_eq!(root.find("hp:pic").child_names(), picture_children(&["hp:imgDim", "hp:effects"]));
}

// 이것을 실패시키는 것: 그림 빌더의 effects 를 None 으로 두기.
#[test]
fn picture_effects_are_empty_and_round_trip_without_loss() {
    // The reader keeps an explicit inline position and an extensionless image reference.
    // Start with that existing Core representation so the full image can be compared.
    let grouped_image =
        Image::new("BinData/swatch", u(1000), u(600), ImageFormat::Unknown("swatch".into()));
    let mut inline_image = grouped_image.clone();
    inline_image.placement = Some(ObjectPlacement::legacy_inline_defaults());
    for (run, original) in [
        (picture_run(inline_image.clone()), inline_image),
        (grouped(grouped_image.clone()), grouped_image),
    ] {
        let bytes = encode(run);
        let root = tree(&bytes);
        let effects = root.find("hp:pic").child("hp:effects");
        assert!(effects.attributes.is_empty());
        assert!(effects.children.is_empty());
        assert!(effects.text.is_empty());
        let back = HwpxDecoder::decode(&bytes).unwrap();
        assert!(back.warnings.is_empty(), "{:?}", back.warnings);
        let content = &back.document.sections()[0].paragraphs[0].runs[0].content;
        let image = match content {
            hwpforge_core::RunContent::Image(image) => image,
            hwpforge_core::RunContent::Control(ctrl) => {
                let Control::Group { children, .. } = &**ctrl else { panic!("expected group") };
                let GroupChild::Picture(image) = &children[0] else { panic!("expected picture") };
                image
            }
            _ => panic!("expected picture"),
        };
        assert_eq!(image, &original);
    }
}

// 이것을 실패시키는 것: imgDim 이 있을 때만 effects 를 쓰기.
#[test]
fn picture_without_image_dimensions_still_writes_effects_after_margin() {
    let mut image = picture();
    image.crop = Some(ImageCrop { left: u(10), top: u(20), right: u(800), bottom: u(500) });
    let root = tree(&encode(picture_run(image)));
    assert_eq!(
        root.find("hp:pic").child_names(),
        picture_children(&["hp:effects", "hp:sz", "hp:pos", "hp:outMargin"])
    );
}
