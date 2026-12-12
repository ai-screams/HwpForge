use shared::package;
#[path = "support/object_wire.rs"]
mod shared;
use hwpforge_core::control::{GroupChild, ShapePoint};
use hwpforge_core::{
    Control, ObjectFrame, ObjectPlacement, ObjectRelativeTo, ObjectTextWrap, Paragraph, Run,
    RunContent, Table, TableCell, TableRow,
};
use hwpforge_foundation::ArcType;
use hwpforge_foundation::{CharShapeIndex, ParaShapeIndex};
use hwpforge_smithy_hwpx::{HwpxDecoder, HwpxEncoder, HwpxPatcher};
use shared::xml::Element;
use shared::{encode, picture, tree, u};

fn ctrl(c: Control) -> Run {
    Run::control(c, CharShapeIndex::new(0))
}
fn para(runs: Vec<Run>) -> Paragraph {
    Paragraph::with_runs(runs, ParaShapeIndex::new(0))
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
fn placement(c: &mut Control) -> &mut Option<ObjectPlacement> {
    match c {
        Control::Rect { placement, .. }
        | Control::TextBox { placement, .. }
        | Control::Line { placement, .. }
        | Control::Ellipse { placement, .. }
        | Control::Arc { placement, .. }
        | Control::Polygon { placement, .. }
        | Control::Curve { placement, .. }
        | Control::ConnectLine { placement, .. }
        | Control::TextArt { placement, .. }
        | Control::Group { placement, .. }
        | Control::EmbeddedChart { placement, .. } => placement,
        _ => panic!("control without placement"),
    }
}
fn at(x: i32, z: i32) -> ObjectPlacement {
    ObjectPlacement::new(
        ObjectTextWrap::InFrontOfText,
        ObjectRelativeTo::Paper,
        ObjectRelativeTo::Paper,
    )
    .with_allow_overlap(true)
    .with_horz_offset(u(x))
    .with_z_order(z)
}
fn table_default() -> ObjectPlacement {
    ObjectPlacement::new(
        ObjectTextWrap::TopAndBottom,
        ObjectRelativeTo::Para,
        ObjectRelativeTo::Column,
    )
    .with_flow_with_text(true)
}
fn table() -> Table {
    Table::new(vec![TableRow::new(vec![TableCell::new(
        vec![para(vec![Run::text("cell", CharShapeIndex::new(0))])],
        u(8000),
    )])])
}
fn art() -> Control {
    Control::TextArt {
        frame: ObjectFrame::new(),
        text: "글".into(),
        shape: "RECTANGLE".into(),
        font_name: "함초롬돋움".into(),
        font_style: "보통".into(),
        align: "LEFT".into(),
        line_spacing: 120,
        char_spacing: 100,
        width: u(8000),
        height: u(6000),
        placement: None,
        fill_color: None,
        inst_id: None,
    }
}
fn shapes() -> Vec<(&'static str, Control)> {
    let p = ShapePoint::new;
    vec![
        ("hp:rect", Control::rect(u(8000), u(6000)).unwrap()),
        ("hp:line", Control::line(p(0, 0), p(8000, 6000)).unwrap()),
        ("hp:ellipse", Control::ellipse(u(8000), u(6000))),
        ("hp:ellipse", Control::arc(ArcType::default(), u(8000), u(6000))),
        ("hp:polygon", Control::polygon(vec![p(0, 0), p(8000, 0), p(8000, 6000)]).unwrap()),
        ("hp:curve", Control::curve(vec![p(0, 0), p(8000, 6000)]).unwrap()),
        ("hp:connectLine", Control::connect_line(p(0, 0), p(8000, 6000)).unwrap()),
        (
            "hp:rect",
            Control::text_box(
                vec![para(vec![Run::text("box", CharShapeIndex::new(0))])],
                u(8000),
                u(6000),
            ),
        ),
        ("hp:textart", art()),
        ("hp:container", group(vec![GroupChild::Shape(Control::rect(u(8000), u(6000)).unwrap())])),
    ]
}
fn runs(z: Option<i32>) -> Vec<(&'static str, Run)> {
    let mut runs: Vec<_> = shapes()
        .into_iter()
        .map(|(tag, mut c)| {
            *placement(&mut c) =
                z.map(|z| ObjectPlacement::legacy_inline_defaults().with_z_order(z));
            (tag, ctrl(c))
        })
        .collect();
    let mut image = picture();
    image.placement = z.map(|z| ObjectPlacement::legacy_inline_defaults().with_z_order(z));
    runs.push(("hp:pic", Run::image(image, CharShapeIndex::new(0))));
    let mut t = table();
    t.placement = z.map(|z| table_default().with_z_order(z));
    runs.push(("hp:tbl", Run::table(t, CharShapeIndex::new(0))));
    runs
}
fn run_z(run: &mut Run) -> Option<i32> {
    match &mut run.content {
        RunContent::Control(c) => placement(c).as_ref().map(|p| p.z_order),
        RunContent::Image(i) => i.placement.as_ref().map(|p| p.z_order),
        RunContent::Table(t) => t.placement.as_ref().map(|p| p.z_order),
        _ => panic!("object expected"),
    }
}
// 이것을 실패시키는 것: 각 종류 인코더의 z를 0으로 / 각 디코더의 z 부착 삭제.
#[test]
fn each_object_kind_round_trips_its_z_order() {
    for (tag, run) in runs(Some(7)) {
        let bytes = encode(run);
        assert_eq!(tree(&bytes).find(tag).attr("zOrder"), Some("7"), "{tag}");
        let mut back = HwpxDecoder::decode(&bytes).unwrap();
        assert_eq!(
            run_z(&mut back.document.sections_mut()[0].paragraphs[0].runs[0]),
            Some(7),
            "{tag}"
        );
    }
    // 이것을 실패시키는 것: z=0에서도 접힌 배치를 Some으로 만들기.
    for (tag, run) in runs(None) {
        let mut back = HwpxDecoder::decode(&encode(run)).unwrap();
        assert_eq!(
            run_z(&mut back.document.sections_mut()[0].paragraphs[0].runs[0]),
            if tag == "hp:pic" { Some(0) } else { None },
            "{tag}"
        );
    }
    let mut rect = shapes().remove(0).1;
    *placement(&mut rect) = Some(ObjectPlacement::legacy_inline_defaults().with_z_order(7));
    let mut t = table();
    t.rows[0].cells[0].paragraphs = vec![para(vec![ctrl(rect)])];
    let bytes = encode(Run::table(t, CharShapeIndex::new(0)));
    assert_eq!(tree(&bytes).find("hp:rect").attr("zOrder"), Some("7"));
    let mut back = HwpxDecoder::decode(&bytes).unwrap();
    let RunContent::Table(t) = &mut back.document.sections_mut()[0].paragraphs[0].runs[0].content
    else {
        panic!()
    };
    assert_eq!(run_z(&mut t.rows[0].cells[0].paragraphs[0].runs[0]), Some(7));
}
fn embedded_chart() -> Control {
    Control::EmbeddedChart { chart_xml:r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart><c:plotArea><c:barChart><c:barDir val="col"/><c:ser><c:tx><c:v>s</c:v></c:tx><c:cat><c:strLit><c:pt idx="0"><c:v>a</c:v></c:pt></c:strLit></c:cat><c:val><c:numLit><c:pt idx="0"><c:v>1</c:v></c:pt></c:numLit></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#.into(), ole_bytes:vec![0;16],width:u(8000),height:u(6000),placement:Some(table_default().with_z_order(7)) }
}
// 이것을 실패시키는 것: chart 또는 ole 문자열 한쪽의 z를 0으로.
#[test]
fn an_embedded_chart_writes_its_z_order_on_both_the_chart_and_the_ole() {
    let root = tree(&encode(ctrl(embedded_chart())));
    let switch = root.find("hp:switch");
    assert_eq!(switch.child("hp:case").child("hp:chart").attr("zOrder"), Some("7"));
    assert_eq!(switch.child("hp:default").child("hp:ole").attr("zOrder"), Some("7"));
}
fn without(bytes: &[u8], tag: &str, child: &str) -> Vec<u8> {
    let mut xml = package::section_xml(bytes);
    let start = xml.find(&format!("<{tag} ")).unwrap();
    let at = start + xml[start..].find(&format!("<{child} ")).unwrap();
    let end = at + xml[at..].find("/>").unwrap() + 2;
    xml.replace_range(at..end, "");
    package::with_section(bytes, &xml)
}
// 이것을 실패시키는 것: None의 기본을 자식 틀로 바꾸기 / 도형 z 부착 삭제.
#[test]
fn a_shape_without_pos_keeps_its_z_order_on_the_inline_default() {
    let (_, run) = runs(Some(5)).remove(0);
    let mut back = HwpxDecoder::decode(&without(&encode(run), "hp:rect", "hp:pos")).unwrap();
    let c =
        back.document.sections_mut()[0].paragraphs[0].runs[0].content.as_control().unwrap().clone();
    let mut c = c;
    assert_eq!(*placement(&mut c), Some(ObjectPlacement::legacy_inline_defaults().with_z_order(5)));
}
// 이것을 실패시키는 것: 표 None의 기본을 legacy_inline_defaults로 바꾸기.
#[test]
fn a_table_without_pos_keeps_its_wrap_and_its_z_order() {
    for wrap in [ObjectTextWrap::TopAndBottom, ObjectTextWrap::Square] {
        let mut t = table();
        let mut p = table_default().with_z_order(3);
        p.text_wrap = wrap;
        t.placement = Some(p.clone());
        let bytes = without(&encode(Run::table(t, CharShapeIndex::new(0))), "hp:tbl", "hp:pos");
        let back = HwpxDecoder::decode(&bytes).unwrap();
        let RunContent::Table(t) = &back.document.sections()[0].paragraphs[0].runs[0].content
        else {
            panic!()
        };
        assert_eq!(t.placement, Some(p));
    }
}
// 이것을 실패시키는 것: 묶음 그림·중첩 묶음 z 부착 삭제 / 기하 접기의 z 보존 삭제.
#[test]
fn group_children_round_trip_their_z_order_at_and_off_the_corner() {
    for x in [0, 20] {
        let mut rect = shapes().remove(0).1;
        *placement(&mut rect) = Some(at(x, 7));
        let mut image = picture();
        image.placement = Some(at(x, 7));
        let mut nested = group(vec![GroupChild::Shape(Control::rect(u(8000), u(6000)).unwrap())]);
        *placement(&mut nested) = Some(at(x, 7));
        for (tag, child) in [
            ("hp:rect", GroupChild::Shape(rect)),
            ("hp:pic", GroupChild::Picture(image)),
            ("hp:container", GroupChild::Shape(nested)),
        ] {
            let bytes = encode(ctrl(group(vec![child])));
            assert_eq!(tree(&bytes).find("hp:container").child(tag).attr("zOrder"), Some("7"));
            let mut back = HwpxDecoder::decode(&bytes).unwrap();
            let RunContent::Control(c) =
                &mut back.document.sections_mut()[0].paragraphs[0].runs[0].content
            else {
                panic!()
            };
            let Control::Group { children, .. } = c.as_mut() else { panic!() };
            let p = match &mut children[0] {
                GroupChild::Shape(c) => placement(c),
                GroupChild::Picture(i) => &mut i.placement,
                _ => panic!("unexpected child"),
            };
            assert_eq!(p.as_ref().unwrap().z_order, 7, "{tag} at {x}");
            assert_eq!(p.as_ref().unwrap().horz_offset, u(x), "{tag}");
        }
    }
}
// 이것을 실패시키는 것: shift_child의 z 재부착 삭제.
#[test]
fn a_nested_group_that_shifts_its_children_keeps_their_z_order() {
    let mut polygon = Control::polygon(vec![
        ShapePoint::new(0, 0),
        ShapePoint::new(8000, 0),
        ShapePoint::new(8000, 6000),
    ])
    .unwrap();
    *placement(&mut polygon) = Some(at(0, 7));
    let nested = group(vec![GroupChild::Shape(polygon)]);
    let bytes = encode(ctrl(group(vec![GroupChild::Shape(nested)])));
    // An inset polygon turned in its wire box shrinks to its points on read.
    let mut xml = package::section_xml(&bytes);
    let a = xml.find("<hp:polygon ").unwrap();
    let b = a + xml[a..].find("</hp:polygon>").unwrap() + "</hp:polygon>".len();
    let polygon = xml[a..b]
        .replace("<hc:pt x=\"0\"", "<hc:pt x=\"100\"")
        .replace("<hc:pt x=\"8000\"", "<hc:pt x=\"7900\"")
        .replace("y=\"0\"/>", "y=\"100\"/>")
        .replace("y=\"6000\"/>", "y=\"5900\"/>")
        .replace(
            r#"<hc:rotMatrix e1="1" e2="0" e3="0" e4="0" e5="1" e6="0"/>"#,
            r#"<hc:rotMatrix e1="-1" e2="0" e3="8000" e4="0" e5="-1" e6="6000"/>"#,
        );
    xml.replace_range(a..b, &polygon);
    let bytes = package::with_section(&bytes, &xml);
    let mut back = HwpxDecoder::decode(&bytes).unwrap();
    let RunContent::Control(c) = &mut back.document.sections_mut()[0].paragraphs[0].runs[0].content
    else {
        panic!()
    };
    let Control::Group { children, .. } = c.as_mut() else { panic!() };
    let GroupChild::Shape(Control::Group { children, placement: nested_placement, .. }) =
        &mut children[0]
    else {
        panic!()
    };
    assert_eq!(nested_placement.as_ref().unwrap().horz_offset, u(100));
    let GroupChild::Shape(c) = &mut children[0] else { panic!() };
    let p = placement(c).as_ref().unwrap();
    assert_eq!(p.horz_offset, u(0));
    assert_eq!(p.z_order, 7);
    assert_eq!(tree(&bytes).find("hp:polygon").find("hc:pt").attr("x"), Some("100"));
}
// 이것을 실패시키는 것: 그림 자신의 z 대신 글상자의 z=7을 쓰기.
#[test]
fn a_picture_inside_a_group_childs_text_keeps_its_own_z_order() {
    let mut image = picture();
    image.placement = Some(ObjectPlacement::legacy_inline_defaults().with_z_order(4));
    let mut tb = Control::text_box(
        vec![para(vec![Run::image(image, CharShapeIndex::new(0))])],
        u(8000),
        u(6000),
    );
    *placement(&mut tb) = Some(at(0, 7));
    let bytes = encode(ctrl(group(vec![GroupChild::Shape(tb)])));
    let mut back = HwpxDecoder::decode(&bytes).unwrap();
    let RunContent::Control(c) = &mut back.document.sections_mut()[0].paragraphs[0].runs[0].content
    else {
        panic!()
    };
    let Control::Group { children, .. } = c.as_mut() else { panic!() };
    let GroupChild::Shape(Control::TextBox { placement, paragraphs, .. }) = &mut children[0] else {
        panic!()
    };
    assert_eq!(placement.as_ref().unwrap().z_order, 7);
    assert_eq!(run_z(&mut paragraphs[0].runs[0]), Some(4));
}
// 이것을 실패시키는 것: pos 없는 그림 None을 inline 기본값으로 만들기.
#[test]
fn a_top_level_picture_without_pos_carries_z_order_only_with_a_margin() {
    for margin in [0, 10] {
        let mut image = picture();
        image.placement = Some(ObjectPlacement::legacy_inline_defaults().with_z_order(6));
        let bytes = without(&encode(Run::image(image, CharShapeIndex::new(0))), "hp:pic", "hp:pos");
        let bytes = package::splice(
            &bytes,
            "<hp:outMargin left=\"0\"",
            &format!("<hp:outMargin left=\"{margin}\""),
        );
        let mut back = HwpxDecoder::decode(&bytes).unwrap();
        assert_eq!(
            run_z(&mut back.document.sections_mut()[0].paragraphs[0].runs[0]),
            if margin == 0 { None } else { Some(6) }
        );
    }
}
fn normalize(node: &mut Element) {
    for key in ["zOrder", "id", "instid"] {
        node.attributes.remove(key);
    }
    for c in &mut node.children {
        normalize(c);
    }
}
// 이것을 실패시키는 것: numberingType의 None 갈래만 PICTURE로 바꾸기.
#[test]
fn a_default_placement_with_z_order_writes_like_no_placement() {
    for ((tag, a), (_, b)) in runs(None).into_iter().zip(runs(Some(7))) {
        let ta = tree(&encode(a));
        let tb = tree(&encode(b));
        let mut a = ta.find(tag).clone();
        let mut b = tb.find(tag).clone();
        assert_eq!(a.attr("zOrder"), Some("0"));
        assert_eq!(b.attr("zOrder"), Some("7"));
        normalize(&mut a);
        normalize(&mut b);
        assert_eq!(a, b, "{tag}");
    }
    let mut rect = shapes().remove(0).1;
    let a = tree(&encode(ctrl(group(vec![GroupChild::Shape(rect.clone())]))));
    *placement(&mut rect) = Some(ObjectPlacement::legacy_inline_defaults().with_z_order(7));
    let b = tree(&encode(ctrl(group(vec![GroupChild::Shape(rect)]))));
    let mut a = a.find("hp:rect").clone();
    let mut b = b.find("hp:rect").clone();
    normalize(&mut a);
    normalize(&mut b);
    assert_eq!(a, b);
}
// 이것을 실패시키는 것: 감긴 정수 읽기를 제거 / 부호 없는 쓰기.
#[test]
fn a_wrapped_negative_z_order_reads_as_negative_and_writes_signed() {
    for (tag, run) in runs(Some(7)) {
        let bytes = package::splice(&encode(run), "zOrder=\"7\"", "zOrder=\"4294967295\"");
        let mut back = HwpxDecoder::decode(&bytes).unwrap();
        assert_eq!(
            run_z(&mut back.document.sections_mut()[0].paragraphs[0].runs[0]),
            Some(-1),
            "{tag}"
        );
        let bytes = HwpxEncoder::encode(
            &back.document.validate().unwrap(),
            &back.style_store,
            &back.image_store,
        )
        .unwrap();
        assert_eq!(tree(&bytes).find(tag).attr("zOrder"), Some("-1"), "{tag}");
    }
    use hwpforge_core::chart::{ChartData, ChartType};
    for c in [
        Control::equation("x"),
        Control::chart(ChartType::Column, ChartData::category(&["a"], &[("s", &[1.0])])),
    ] {
        let bytes = package::splice(&encode(ctrl(c)), "zOrder=\"0\"", "zOrder=\"4294967295\"");
        HwpxDecoder::decode(&bytes).unwrap();
    }
}
// 이것을 실패시키는 것: 개체 run을 z로 정렬하기.
#[test]
fn objects_of_different_kinds_keep_their_order_in_the_paragraph() {
    let mut doc = hwpforge_core::Document::new();
    let mut rs = runs(Some(2));
    let rect = rs.remove(0).1;
    let mut image = picture();
    image.placement = Some(ObjectPlacement::legacy_inline_defaults().with_z_order(1));
    let mut t = table();
    t.placement = Some(table_default().with_z_order(3));
    doc.add_section(hwpforge_core::Section::with_paragraphs(
        vec![para(vec![
            rect,
            Run::image(image, CharShapeIndex::new(0)),
            Run::table(t, CharShapeIndex::new(0)),
        ])],
        hwpforge_core::PageSettings::a4(),
    ));
    let decoded = HwpxDecoder::decode(&encode(ctrl(shapes().remove(0).1))).unwrap();
    let bytes =
        HwpxEncoder::encode(&doc.validate().unwrap(), &decoded.style_store, &decoded.image_store)
            .unwrap();
    let root = tree(&bytes);
    let p = root.find("hp:p");
    let order: Vec<_> = p
        .children
        .iter()
        .filter(|e| e.name == "hp:run")
        .flat_map(|e| e.child_names())
        .filter(|n| ["hp:rect", "hp:pic", "hp:tbl"].contains(n))
        .collect();
    assert_eq!(order, ["hp:rect", "hp:pic", "hp:tbl"]);
}
// 이것을 실패시키는 것: 일반 차트 또는 수식의 고정 z를 1로 쓰기.
#[test]
fn equations_and_plain_charts_are_written_with_zero() {
    use hwpforge_core::chart::{ChartData, ChartType};
    for (tag, c) in [
        ("hp:equation", Control::equation("x")),
        (
            "hp:chart",
            Control::chart(ChartType::Column, ChartData::category(&["a"], &[("s", &[1.0])])),
        ),
    ] {
        assert_eq!(tree(&encode(ctrl(c))).find(tag).attr("zOrder"), Some("0"));
    }
}
// 이것을 실패시키는 것: Core 비교에서 쌓임 순서를 무시하기.
#[test]
fn a_patch_from_json_without_z_order_is_refused_on_a_document_that_has_one() {
    let bytes = encode(runs(Some(7)).remove(0).1);
    let back = HwpxDecoder::decode(&bytes).unwrap();
    let source = &back.document.sections()[0];
    let preservation = HwpxPatcher::export_section_preservation(&bytes, 0, source).unwrap();
    let mut json = serde_json::to_value(source).unwrap();
    fn remove(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::Object(m) => {
                m.remove("z_order");
                for v in m.values_mut() {
                    remove(v);
                }
            }
            serde_json::Value::Array(a) => {
                for v in a {
                    remove(v);
                }
            }
            _ => {}
        }
    }
    remove(&mut json);
    let replacement = serde_json::from_value(json).unwrap();
    assert!(HwpxPatcher::patch_section_preserving(
        &bytes,
        0,
        &replacement,
        None,
        Some(&preservation)
    )
    .is_err());
}
