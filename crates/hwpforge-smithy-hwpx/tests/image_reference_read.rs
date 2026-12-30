#[path = "support/encoding.rs"]
mod encoding;
#[path = "support/package.rs"]
mod package;
#[path = "support/xml.rs"]
mod xml;

use hwpforge_core::control::{Control, Fill, GroupChild, ShapeStyle};
use hwpforge_core::image::{Image, ImageStore};
use hwpforge_core::run::{Run, RunContent};
use hwpforge_core::section::{HeaderFooter, MasterPage};
use hwpforge_core::table::{Table, TableCell, TableRow};
use hwpforge_core::{Document, Draft, ObjectFrame, PageSettings, Paragraph, Section};
use hwpforge_foundation::{ApplyPageType, CharShapeIndex, HwpUnit, ImageFillMode, ParaShapeIndex};
use hwpforge_smithy_hwpx::{
    DecodeWarning, EncodeOptions, EncodeWarning, HwpxDecoder, HwpxDocument, HwpxEncoder,
};
use std::io::{Cursor, Read, Write};

fn u(value: i32) -> HwpUnit {
    HwpUnit::new(value).unwrap()
}
fn picture(key: &str) -> Run {
    Run::image(Image::from_path(key, u(1000), u(1000)), CharShapeIndex::new(0))
}
fn paragraph(runs: Vec<Run>) -> Paragraph {
    Paragraph::with_runs(runs, ParaShapeIndex::new(0))
}
fn document(runs: Vec<Run>) -> Document<Draft> {
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(vec![paragraph(runs)], PageSettings::a4()));
    doc
}
fn encode(doc: Document<Draft>, images: &ImageStore) -> Vec<u8> {
    HwpxEncoder::encode(&doc.validate().unwrap(), &encoding::dotum_styles(), images).unwrap()
}
fn decode(bytes: &[u8]) -> HwpxDocument {
    HwpxDecoder::decode(bytes).unwrap()
}
fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}
fn unresolved(doc: &HwpxDocument) -> Vec<(&str, &str)> {
    doc.warnings
        .iter()
        .filter_map(|warning| match warning {
            DecodeWarning::ImageReferenceUnresolved { part, reference, .. } => {
                Some((part.as_str(), reference.as_str()))
            }
            _ => None,
        })
        .collect()
}
fn losses(doc: &HwpxDocument) -> Vec<&str> {
    doc.warnings
        .iter()
        .filter_map(|warning| match warning {
            DecodeWarning::ContentLost { kind, .. } => Some(kind.as_str()),
            _ => None,
        })
        .collect()
}
fn rect() -> Control {
    let mut rect = Control::rect(u(1000), u(1000)).unwrap();
    if let Control::Rect { style, .. } = &mut rect {
        *style = Some(ShapeStyle {
            fill: Some(Fill::Image {
                image_id: "BinData/missing".into(),
                mode: ImageFillMode::Stretch,
            }),
            ..Default::default()
        });
    }
    rect
}
fn shape_run() -> Run {
    Run::control(rect(), CharShapeIndex::new(0))
}
fn header_fill(bytes: &[u8], reference: &str) -> Vec<u8> {
    let header = package::part(bytes, "Contents/header.xml");
    let start = header.find("<hh:borderFill ").unwrap();
    let end = start + header[start..].find("</hh:borderFill>").unwrap();
    let brush = format!(
        r#"<hc:fillBrush><hc:imgBrush mode="TOTAL"><hc:img binaryItemIDRef="{reference}" bright="0" contrast="0" effect="REAL_PIC" alpha="0"/></hc:imgBrush></hc:fillBrush>"#
    );
    let old = &header[start..end];
    let new = if let Some(open) = old.find("<hc:fillBrush>") {
        let close = open + old[open..].find("</hc:fillBrush>").unwrap() + "</hc:fillBrush>".len();
        format!("{}{brush}{}", &old[..open], &old[close..])
    } else {
        format!("{old}{brush}")
    };
    package::splice_part(bytes, "Contents/header.xml", old, &new)
}
fn master_document() -> Document<Draft> {
    let mut doc = document(vec![Run::text("본문", CharShapeIndex::new(0))]);
    doc.sections_mut()[0].master_pages = Some(vec![MasterPage::new(
        ApplyPageType::Both,
        vec![paragraph(vec![picture("BinData/missing")])],
    )]);
    doc
}
fn write_count(bytes: &[u8]) -> usize {
    let decoded = decode(bytes);
    HwpxEncoder::encode_with_diagnostics(
        &decoded.document.validate().unwrap(),
        &decoded.style_store,
        &decoded.image_store,
        EncodeOptions::default(),
    )
    .unwrap()
    .warnings
    .iter()
    .filter(|w| matches!(w, EncodeWarning::ImageReferenceUnresolved { .. }))
    .count()
}

// 이것을 실패시키는 것: part 와 reference 뒤바꾸기 또는 Display 에서 message() 만 쓰기.
#[test]
fn a_missing_picture_is_reported_once_with_its_part() {
    let doc = decode(&fixture("images/f6-dangling-image.hwpx"));
    assert_eq!(unresolved(&doc), [("Contents/section0.xml", "image2")]);
    let warning = doc.warnings.last().unwrap();
    assert_eq!(warning.code(), "IMAGE_REFERENCE_UNRESOLVED");
    assert_eq!(warning.part(), Some("Contents/section0.xml"));
    assert_eq!(warning.location().as_deref(), Some("Contents/section0.xml hc:img@binaryItemIDRef"));
    assert!(!warning.is_content_loss());
    assert_eq!(
        warning.message(),
        "binaryItemIDRef \"image2\" does not resolve to exactly one image in the input package"
    );
    assert_eq!(
        warning.to_string(),
        "binaryItemIDRef \"image2\" at hc:img@binaryItemIDRef in Contents/section0.xml does not resolve to exactly one image in the input package"
    );
}

// 이것을 실패시키는 것: 본문 최상위 그림만 기록하거나 바탕쪽 참조 버리기.
#[test]
fn pictures_in_a_cell_a_header_and_a_master_page_are_reported() {
    let cell = TableCell::new(vec![paragraph(vec![picture("BinData/missing")])], u(8000));
    let table = Table::new(vec![TableRow::new(vec![cell])]);
    let cell = document(vec![Run::table(table, CharShapeIndex::new(0))]);
    let mut header = document(vec![Run::text("본문", CharShapeIndex::new(0))]);
    header.sections_mut()[0].headers.push(HeaderFooter::new(
        vec![paragraph(vec![picture("BinData/missing")])],
        ApplyPageType::Both,
    ));
    for (input, part) in [
        (cell, "Contents/section0.xml"),
        (header, "Contents/section0.xml"),
        (master_document(), "Contents/masterpage0.xml"),
    ] {
        assert_eq!(unresolved(&decode(&encode(input, &ImageStore::new()))), [(part, "missing")]);
    }
}

// 이것을 실패시키는 것: 도형 채우기가 image_key 를 호출하지 않기.
#[test]
fn a_shape_fill_picture_is_reported() {
    let doc = decode(&encode(document(vec![shape_run()]), &ImageStore::new()));
    assert_eq!(unresolved(&doc), [("Contents/section0.xml", "missing")]);
    assert_eq!(losses(&doc), Vec::<&str>::new());
}

// 이것을 실패시키는 것: header 채우기 수집 삭제 또는 쓰는 채우기만 검사하기.
#[test]
fn a_header_fill_picture_is_reported_in_the_header_part() {
    let cell =
        TableCell::new(vec![paragraph(vec![Run::text("칸", CharShapeIndex::new(0))])], u(8000));
    let used = document(vec![Run::table(
        Table::new(vec![TableRow::new(vec![cell])]),
        CharShapeIndex::new(0),
    )]);
    let used = encode(used, &ImageStore::new());
    let used = package::splice(&used, "borderFillIDRef=\"3\"", "borderFillIDRef=\"1\"");
    assert_eq!(
        xml::Element::parse(&package::section_xml(&used)).find("hp:tc").attr("borderFillIDRef"),
        Some("1")
    );
    assert_eq!(
        unresolved(&decode(&header_fill(&used, "missing"))),
        [("Contents/header.xml", "missing")]
    );

    let unused =
        encode(document(vec![Run::text("본문", CharShapeIndex::new(0))]), &ImageStore::new());
    let painted = package::part(&header_fill(&unused, "missing"), "Contents/header.xml");
    let start = painted.find("<hh:borderFill ").unwrap();
    let end = start + painted[start..].find("</hh:borderFill>").unwrap() + "</hh:borderFill>".len();
    let new_fill = painted[start..end].replacen("id=\"1\"", "id=\"3\"", 1);
    let unused = package::splice_part(
        &unused,
        "Contents/header.xml",
        "</hh:borderFills>",
        &format!("{new_fill}</hh:borderFills>"),
    );
    let unused = package::splice_part(
        &unused,
        "Contents/header.xml",
        "<hh:borderFills itemCnt=\"2\">",
        "<hh:borderFills itemCnt=\"3\">",
    );
    for part in ["Contents/header.xml", "Contents/section0.xml"] {
        assert!(!package::part(&unused, part).contains("borderFillIDRef=\"3\""));
    }
    assert_eq!(unresolved(&decode(&unused)), [("Contents/header.xml", "missing")]);
}

// 이것을 실패시키는 것: 도형 참조 기록을 이미지 선택 분기로 옮기거나 header 원시 수집을 지우기.
// 이것을 실패시키는 것: 그러데이션보다 그림 채우기를 먼저 고르기.
// 그림 참조가 있는 입력에만 기존 경고를 추가해도 실패한다.
// 채우기 단언은 지금의 header 채우기 항목과 도형 `Fill` 의 선택 결과를 고정한다. 그림과 다른 brush 를 함께 표현하도록 바꾸면 이 단언도 바꾼다.
#[test]
fn picture_fill_references_are_reported_beside_every_brush() {
    let cell =
        TableCell::new(vec![paragraph(vec![Run::text("칸", CharShapeIndex::new(0))])], u(8000));
    let header = encode(
        document(vec![Run::table(
            Table::new(vec![TableRow::new(vec![cell])]),
            CharShapeIndex::new(0),
        )]),
        &ImageStore::new(),
    );
    let header = package::splice(&header, "borderFillIDRef=\"3\"", "borderFillIDRef=\"1\"");
    assert_eq!(
        xml::Element::parse(&package::section_xml(&header)).find("hp:tc").attr("borderFillIDRef"),
        Some("1")
    );
    let header = header_fill(&header, "missing");
    let shape = encode(document(vec![shape_run()]), &ImageStore::new());
    let group = Control::Group {
        frame: ObjectFrame::new(),
        children: vec![GroupChild::Shape(rect())],
        width: u(1000),
        height: u(1000),
        placement: None,
        inst_id: None,
    };
    let group =
        encode(document(vec![Run::control(group, CharShapeIndex::new(0))]), &ImageStore::new());
    for (site, bytes, part, anchor) in [
        ("header", header, "Contents/header.xml", "<hh:borderFill "),
        ("shape", shape, "Contents/section0.xml", "<hp:rect "),
        ("group child", group, "Contents/section0.xml", "<hp:rect "),
    ] {
        let source = package::part(&bytes, part);
        let anchor = source.find(anchor).unwrap();
        let start = anchor + source[anchor..].find("<hc:fillBrush>").unwrap();
        let end =
            start + source[start..].find("</hc:fillBrush>").unwrap() + "</hc:fillBrush>".len();
        let old = &source[start..end];
        let image_start = old.find("<hc:imgBrush").unwrap();
        let image_end = old.find("</hc:imgBrush>").unwrap() + "</hc:imgBrush>".len();
        let image = &old[image_start..image_end];
        for (brush, other) in [
            ("picture", ""),
            (
                "color+picture",
                r##"<hc:winBrush faceColor="#FFFFFF" hatchColor="#010000" alpha="0"/>"##,
            ),
            (
                "gradient+picture",
                r##"<hc:gradation type="LINEAR" angle="0" centerX="0" centerY="0" step="0" colorNum="2" stepCenter="50" alpha="0"><hc:color value="#FFFFFF"/><hc:color value="#000000"/></hc:gradation>"##,
            ),
        ] {
            let with_picture = format!("<hc:fillBrush>{other}{image}</hc:fillBrush>");
            let without_picture = if other.is_empty() {
                String::new()
            } else {
                format!("<hc:fillBrush>{other}</hc:fillBrush>")
            };
            let input = package::splice_part(&bytes, part, old, &with_picture);
            let baseline = package::splice_part(&bytes, part, old, &without_picture);
            let doc = decode(&input);
            let baseline = decode(&baseline);
            assert_eq!(unresolved(&doc), [(part, "missing")], "{site}: {brush}");
            assert_eq!(unresolved(&baseline), [], "{site}: {brush}");
            let existing: Vec<_> = doc
                .warnings
                .iter()
                .filter(|warning| {
                    !matches!(warning, DecodeWarning::ImageReferenceUnresolved { .. })
                })
                .collect();
            assert_eq!(existing, baseline.warnings.iter().collect::<Vec<_>>(), "{site}: {brush}");
            if site == "header" {
                if !other.is_empty() {
                    assert_eq!(
                        doc.style_store.border_fill(1).unwrap(),
                        baseline.style_store.border_fill(1).unwrap(),
                        "{site}: {brush}"
                    );
                }
            } else {
                let shape_fill = |decoded: &HwpxDocument| {
                    let RunContent::Control(control) =
                        &decoded.document.sections()[0].paragraphs[0].runs[0].content
                    else {
                        panic!("{site}: expected a control");
                    };
                    let shape = match control.as_ref() {
                        Control::Group { children, .. } => {
                            let [GroupChild::Shape(shape)] = children.as_slice() else {
                                panic!("{site}: expected one shape child");
                            };
                            shape
                        }
                        shape => shape,
                    };
                    let Control::Rect { style: Some(style), .. } = shape else {
                        panic!("{site}: expected a rectangle style");
                    };
                    style.fill.clone()
                };
                let fill = shape_fill(&doc);
                if brush == "gradient+picture" {
                    assert_eq!(fill, shape_fill(&baseline), "{site}: {brush}");
                } else {
                    assert!(matches!(fill, Some(Fill::Image { .. })), "{site}: {brush}: {fill:?}");
                }
            }
        }
    }
}

// 이것을 실패시키는 것: header imgBrush 수집에서 빈 참조 조건 삭제.
#[test]
fn an_empty_header_fill_reference_is_not_reported() {
    let bytes =
        encode(document(vec![Run::text("본문", CharShapeIndex::new(0))]), &ImageStore::new());
    assert_eq!(unresolved(&decode(&header_fill(&bytes, ""))), []);
}

// 이것을 실패시키는 것: convert_picture 의 빈 참조 분기와 image_key 의 빈 참조 조건을 함께 삭제하기.
#[test]
fn empty_references_are_not_reported() {
    let empty_picture = decode(&encode(document(vec![picture("")]), &ImageStore::new()));
    assert_eq!(unresolved(&empty_picture), []);
    let grouped = Control::Group {
        frame: ObjectFrame::new(),
        children: vec![GroupChild::Shape(rect())],
        width: u(1000),
        height: u(1000),
        placement: None,
        inst_id: None,
    };
    for (run, expected) in [
        (shape_run(), "shape_image_fill"),
        (Run::control(grouped, CharShapeIndex::new(0)), "group_child_fill"),
    ] {
        let bytes = encode(document(vec![run]), &ImageStore::new());
        let empty =
            decode(&package::splice(&bytes, "binaryItemIDRef=\"missing\"", "binaryItemIDRef=\"\""));
        assert_eq!(unresolved(&empty), []);
        assert_eq!(losses(&empty), [expected]);
    }
}

// 이것을 실패시키는 것: 모호한 줄기를 통과시키거나 속성값을 Core 키로 만들지 않고 판정하기.
#[test]
fn references_resolve_by_name_then_by_unique_stem() {
    let mut images = ImageStore::new();
    images.insert("image1.png", vec![0x89, b'P', b'N', b'G']);
    let bytes = encode(document(vec![picture("BinData/image1.png")]), &images);
    assert_eq!(unresolved(&decode(&bytes)), []);
    let exact = package::append_entry(&bytes, "BinData/image1", b"exact");
    assert_eq!(unresolved(&decode(&exact)), []);
    let ambiguous = package::append_entry(&bytes, "BinData/image1.jpg", &[0xff, 0xd8]);
    assert_eq!(unresolved(&decode(&ambiguous)), [("Contents/section0.xml", "image1")]);
    let prefixed =
        package::splice(&bytes, "binaryItemIDRef=\"image1\"", "binaryItemIDRef=\"BinData/image1\"");
    assert_eq!(unresolved(&decode(&prefixed)), [("Contents/section0.xml", "BinData/image1")]);
}

// 이것을 실패시키는 것: 크기를 읽을 수 없으면 빠진 참조로 보고하기.
#[test]
fn unreadable_image_bytes_are_not_a_missing_reference() {
    let mut images = ImageStore::new();
    images.insert("image1.png", b"unreadable".to_vec());
    assert_eq!(
        unresolved(&decode(&encode(document(vec![picture("BinData/image1.png")]), &images))),
        []
    );
}

// 이것을 실패시키는 것: part 와 참조의 중복 제거 삭제.
#[test]
fn one_reference_in_a_part_is_reported_once() {
    for runs in [
        vec![picture("BinData/missing"), picture("BinData/missing")],
        vec![picture("BinData/missing"), shape_run()],
    ] {
        assert_eq!(
            unresolved(&decode(&encode(document(runs), &ImageStore::new()))),
            [("Contents/section0.xml", "missing")]
        );
    }
}

// 이것을 실패시키는 것: 참조 값만으로 중복 제거하거나 header 순서를 뒤로 옮기기.
#[test]
fn each_part_reports_its_own_reference() {
    let mut doc = document(vec![picture("BinData/missing")]);
    doc.add_section(Section::with_paragraphs(
        vec![paragraph(vec![picture("BinData/missing")])],
        PageSettings::a4(),
    ));
    let bytes = header_fill(&encode(doc, &ImageStore::new()), "missing");
    assert_eq!(
        unresolved(&decode(&bytes)),
        [
            ("Contents/header.xml", "missing"),
            ("Contents/section0.xml", "missing"),
            ("Contents/section1.xml", "missing")
        ]
    );
}

// 이것을 실패시키는 것: 공유 바탕쪽 복제에서도 참조를 모으면서 중복 제거를 삭제하기.
#[test]
fn a_master_page_shared_by_two_sections_is_reported_once() {
    let mut doc = master_document();
    doc.add_section(Section::with_paragraphs(
        vec![paragraph(vec![Run::text("둘", CharShapeIndex::new(0))])],
        PageSettings::a4(),
    ));
    let bytes = encode(doc, &ImageStore::new());
    let section = package::part(&bytes, "Contents/section1.xml");
    let section = section
        .replace("masterPageCnt=\"0\"", "masterPageCnt=\"1\"")
        .replace("</hp:secPr>", "<hp:masterPage idRef=\"masterpage0\"/></hp:secPr>");
    let bytes = package::splice_part(
        &bytes,
        "Contents/section1.xml",
        &package::part(&bytes, "Contents/section1.xml"),
        &section,
    );
    let doc = decode(&bytes);
    assert_eq!(doc.document.sections()[1].master_pages.as_ref().unwrap().len(), 1);
    assert_eq!(unresolved(&doc), [("Contents/masterpage0.xml", "missing")]);
}

// 이것을 실패시키는 것: 바탕쪽 경고의 part 를 파일 번호로 다시 만들기.
#[test]
fn a_master_page_part_is_named_by_its_real_path() {
    let bytes = encode(master_document(), &ImageStore::new());
    let bytes = package::splice_part(
        &bytes,
        "Contents/content.hpf",
        "Contents/masterpage0.xml",
        "Contents/masterpage01.xml",
    );
    let mut zin = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zin.len() {
        let mut entry = zin.by_index(i).unwrap();
        let name = entry.name().unwrap().to_string();
        let name = if name == "Contents/masterpage0.xml" {
            "Contents/masterpage01.xml".to_string()
        } else {
            name
        };
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        out.start_file(
            name,
            zip::write::SimpleFileOptions::default().compression_method(entry.compression()),
        )
        .unwrap();
        out.write_all(&data).unwrap();
    }
    assert_eq!(
        unresolved(&decode(&out.finish().unwrap().into_inner())),
        [("Contents/masterpage01.xml", "missing")]
    );
}

// 이것을 실패시키는 것: 읽기 판정을 쓰기 쪽 규칙으로 바꾸기.
#[test]
fn read_and_write_judge_a_reference_differently() {
    let mut images = ImageStore::new();
    images.insert("image1.png", vec![0x89, b'P', b'N', b'G']);
    let bytes = encode(document(vec![picture("BinData/image1.png")]), &images);
    let ambiguous = package::append_entry(&bytes, "BinData/image1.jpg", &[0xff, 0xd8]);
    assert_eq!(unresolved(&decode(&ambiguous)), [("Contents/section0.xml", "image1")]);
    assert_eq!(write_count(&ambiguous), 0);
    let header = header_fill(&bytes, "image1.png");
    assert_eq!(unresolved(&decode(&header)), []);
    assert_eq!(write_count(&header), 1);
}

// 이것을 실패시키는 것: 새 경고를 종전 경고 앞에 넣기.
#[test]
fn the_new_warning_follows_every_other_warning() {
    let doc = decode(&fixture("shapes/group-unsupported-children.hwpx"));
    let old: Vec<_> = doc
        .warnings
        .iter()
        .filter(|w| !matches!(w, DecodeWarning::ImageReferenceUnresolved { .. }))
        .map(|w| (w.code(), w.location().unwrap()))
        .collect();
    assert_eq!(
        old,
        [
            ("CONTENT_LOST", "Contents/section0.xml:section[0].para[0].run[1].group[3]".into()),
            ("CONTENT_LOST", "Contents/section0.xml:section[0].para[0].run[1].group[4]".into()),
            ("CONTENT_LOST", "Contents/section0.xml:section[0].para[0].run[1].group[5]".into())
        ]
    );
    assert_eq!(unresolved(&doc), [("Contents/section0.xml", "image1")]);
    assert!(matches!(doc.warnings.last(), Some(DecodeWarning::ImageReferenceUnresolved { .. })));
}
