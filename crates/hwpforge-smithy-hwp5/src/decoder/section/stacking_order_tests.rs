use super::*;
use hwpforge_core::control::{Control, GroupChild};
use hwpforge_core::placement::{ObjectPlacement, ObjectRelativeTo, ObjectTextWrap};
use hwpforge_core::run::RunContent;

fn header(id: u32, properties: u32, offset: i32, z: i32) -> Vec<u8> {
    let mut data = gso_ctrl_header_data_with_properties(offset, offset, 3000, 1000, properties);
    data[0..4].copy_from_slice(&id.to_le_bytes());
    data.extend_from_slice(&z.to_le_bytes());
    data
}

fn text_art_data() -> Vec<u8> {
    let mut data = vec![0; 32];
    for _ in 0..3 {
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&65u16.to_le_bytes());
    }
    for value in [1u32, 17, 120, 100, 0] {
        data.extend_from_slice(&value.to_le_bytes());
    }
    data.extend_from_slice(&[0; 20]);
    data
}

fn object(stream: &mut Vec<u8>, kind: &str, offset: i32, z: i32) {
    let (id, properties) = match kind {
        "table" => (CTRL_ID_TABLE, (2 << 3) | (2 << 8) | (1 << 13) | (1 << 21)),
        _ => (CTRL_ID_GSO, 1 | (2 << 3) | (3 << 8)),
    };
    stream.extend(make_record(TagId::CtrlHeader, 0, &header(id, properties, offset, z)));
    match kind {
        "image" => {
            stream.extend(make_record(TagId::ShapeComponent, 1, b"cip$cip$"));
            stream.extend(make_record(TagId::ShapePicture, 2, &shape_picture_data(1)));
        }
        "rect" | "textbox" => {
            stream.extend(make_record(TagId::ShapeComponent, 1, b"cer$cer$"));
            stream.extend(make_record(TagId::ShapeComponentRect, 2, &[0; 9]));
            if kind == "textbox" {
                stream.extend(make_record(TagId::ListHeader, 2, &shape_text_list_header(33, 0)));
                stream.extend(make_record(TagId::ParaHeader, 2, &para_header_data(0, 0)));
                stream.extend(make_record(TagId::ParaText, 3, &para_text_data("text")));
            }
        }
        "group" => {
            stream.extend(make_record(
                TagId::ShapeComponent,
                1,
                &shape_component_render_data(
                    &SHAPE_COMPONENT_TYPE_GROUP,
                    true,
                    0,
                    (3000, 1000),
                    0.0,
                ),
            ));
            for x in [0.0, 2000.0] {
                let mut child = shape_component_render_data(b"cer$", false, 1, (1000, 1000), x);
                // These bytes are size data, never a child's stacking order.
                child[24..28].copy_from_slice(&17i32.to_le_bytes());
                stream.extend(make_record(TagId::ShapeComponent, 2, &child));
                stream.extend(make_record(TagId::ShapeComponentRect, 3, &[0; 9]));
            }
        }
        "table" => stream.extend(make_record(TagId::Table, 1, &basic_table_data(1, 1))),
        "text_art" => {
            stream.extend(make_record(TagId::ShapeComponent, 1, b"tat$tat$"));
            stream.extend(make_record(TagId::ShapeTextArt, 2, &text_art_data()));
        }
        "chart" => {
            stream.extend(make_record(TagId::ShapeComponent, 1, b"elo$elo$"));
            stream.extend(make_record(
                TagId::ShapeComponentOle,
                2,
                &shape_component_ole_data(2, 3000, 1000),
            ));
        }
        other => panic!("unknown kind {other}"),
    }
}

fn project(stream: &[u8]) -> hwpforge_core::Document<hwpforge_core::Draft> {
    use crate::decoder::package::{DecompressBudget, MAX_TOTAL_DECOMPRESSED};
    let section = parse_body_text(stream, &version()).unwrap();
    let asset = crate::Hwp5JoinedImageAsset {
        payload: crate::Hwp5SemanticImagePayload {
            binary_data_id: 1,
            storage_name: "image.png".into(),
            package_path: "BinData/image.png".into(),
            format: crate::Hwp5SemanticImageFormat::Png,
            width_hwp: None,
            height_hwp: None,
        },
        bytes: vec![1, 2, 3],
    };
    let images = crate::Hwp5JoinedImageAssetPlan {
        ordered_assets: vec![asset.clone()],
        assets_by_reference: [(1, asset)].into(),
        unavailable_reasons: Default::default(),
    };
    let ole = crate::Hwp5OleAssetPlan {
        assets_by_reference: [(2, Ok(crate::decoder::chart_ole::tests::chart_fixture_inflated()))]
            .into(),
        reference_ambiguities: Default::default(),
    };
    crate::projection::project_to_core_with_images_and_ole(
        vec![section],
        0,
        &images,
        &ole,
        DecompressBudget::new(MAX_TOTAL_DECOMPRESSED),
    )
    .unwrap()
    .0
}

fn placement(content: &RunContent) -> Option<ObjectPlacement> {
    match content {
        RunContent::Image(image) => image.placement.clone(),
        RunContent::Table(table) => table.placement.clone(),
        RunContent::Control(control) => match control.as_ref() {
            Control::Rect { placement, .. }
            | Control::TextBox { placement, .. }
            | Control::Group { placement, .. }
            | Control::TextArt { placement, .. }
            | Control::EmbeddedChart { placement, .. } => placement.clone(),
            other => panic!("unexpected control {other:?}"),
        },
        other => panic!("unexpected run {other:?}"),
    }
}

/// 이것을 실패시키는 것: 그림·도형·글상자·그룹·표·글맵시·OLE 차트의 z 전달을 각각 삭제.
#[test]
fn each_top_level_object_carries_its_header_z_order() {
    for kind in ["image", "rect", "textbox", "group", "table", "text_art", "chart"] {
        for offset in [0, 120] {
            let mut stream = make_record(TagId::ParaHeader, 0, &para_header_data(0, 0));
            object(&mut stream, kind, offset, 7);
            let doc = project(&stream);
            let p = placement(&doc.sections()[0].paragraphs[0].runs[0].content).expect(kind);
            let default = match (kind, offset) {
                ("table", _) => ObjectPlacement::new(
                    ObjectTextWrap::TopAndBottom,
                    ObjectRelativeTo::Para,
                    ObjectRelativeTo::Column,
                )
                .with_flow_with_text(true),
                ("text_art" | "chart", 120) => ObjectPlacement::new(
                    ObjectTextWrap::InFrontOfText,
                    ObjectRelativeTo::Paper,
                    ObjectRelativeTo::Paper,
                )
                .with_allow_overlap(true),
                _ => ObjectPlacement::legacy_inline_defaults(),
            };
            let expected = default
                .with_horz_offset(hwpforge_foundation::HwpUnit::new(offset).unwrap())
                .with_vert_offset(hwpforge_foundation::HwpUnit::new(offset).unwrap())
                .with_z_order(7);
            assert_eq!(p, expected, "{kind}, offset {offset}");
        }
    }
}

/// 이것을 실패시키는 것: 표의 None 바탕을 legacy_inline_defaults로 / z=0도 Some으로.
#[test]
fn a_default_table_with_a_z_order_keeps_the_table_default() {
    for z in [0, 3] {
        let mut stream = make_record(TagId::ParaHeader, 0, &para_header_data(0, 0));
        object(&mut stream, "table", 0, z);
        let doc = project(&stream);
        let p = placement(&doc.sections()[0].paragraphs[0].runs[0].content);
        let expected = match z {
            0 => None,
            _ => Some(
                ObjectPlacement::new(
                    ObjectTextWrap::TopAndBottom,
                    ObjectRelativeTo::Para,
                    ObjectRelativeTo::Column,
                )
                .with_flow_with_text(true)
                .with_z_order(3),
            ),
        };
        assert_eq!(p, expected);
    }
}

/// 이것을 실패시키는 것: 자식 구성 요소의 24–28을 z로 읽기 / 부모 z를 자식에 복사.
#[test]
fn group_children_have_zero_z_order() {
    let mut stream = make_record(TagId::ParaHeader, 0, &para_header_data(0, 0));
    object(&mut stream, "group", 0, 9);
    let section = parse_body_text(&stream, &version()).unwrap();
    let Hwp5Control::Group(group) = &section.paragraphs[0].controls[0] else { panic!() };
    for child in &group.children {
        let Hwp5Control::Rect(rect) = &child.control else { panic!() };
        assert_eq!(rect.geometry.z_order, 0);
    }
    let doc = project(&stream);
    let RunContent::Control(control) = &doc.sections()[0].paragraphs[0].runs[0].content else {
        panic!()
    };
    let Control::Group { children, placement, .. } = control.as_ref() else { panic!() };
    assert_eq!(placement.as_ref().unwrap().z_order, 9);
    let placements: Vec<_> = children
        .iter()
        .map(|child| {
            let GroupChild::Shape(control) = child else { panic!() };
            let Control::Rect { placement, .. } = control else { panic!() };
            placement.clone()
        })
        .collect();
    assert_eq!(placements[0], None);
    let p = placements[1].as_ref().unwrap();
    assert_eq!(p.z_order, 0);
    assert_eq!(p.horz_offset.as_i32(), 2000);
}

/// 이것을 실패시키는 것: 투영 결과의 run을 z 오름차순으로 정렬.
#[test]
fn objects_of_different_kinds_keep_their_order_in_the_paragraph() {
    let mut stream = make_record(TagId::ParaHeader, 0, &para_header_data(0, 0));
    for (kind, z) in [("image", 2), ("rect", 1), ("table", 3)] {
        object(&mut stream, kind, 0, z);
    }
    let doc = project(&stream);
    let runs = &doc.sections()[0].paragraphs[0].runs;
    assert_eq!(runs.len(), 3);
    assert!(matches!(runs[0].content, RunContent::Image(_)));
    assert!(
        matches!(runs[1].content, RunContent::Control(ref c) if matches!(c.as_ref(), Control::Rect { .. }))
    );
    assert!(matches!(runs[2].content, RunContent::Table(_)));
}
