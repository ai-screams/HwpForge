use hwpforge_blueprint::{
    registry::StyleRegistry,
    style::{ParaShape, PartialCharShape},
};
use hwpforge_core::{
    Document, Draft, ImageStore, LayoutProfile, PageSettings, Paragraph, Run, Section,
};
use hwpforge_foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};
use hwpforge_smithy_hwpx::{
    EncodeOptions, EncodeOutcome, HwpxDecoder, HwpxEncoder, HwpxRegistryBridge, HwpxStyleStore,
};
#[path = "support/package.rs"]
mod package;
#[path = "support/xml.rs"]
mod xml;
fn unit(n: i32) -> HwpUnit {
    HwpUnit::new(n).unwrap()
}
fn fixture(text: &str, mark: i32) -> (Document<Draft>, HwpxStyleStore) {
    let mut r:StyleRegistry=serde_json::from_value(serde_json::json!({"fonts":["Cambria"],"char_shapes":[],"para_shapes":[],"style_entries":{}})).unwrap();
    for size in [1100, mark] {
        let mut c = PartialCharShape::default();
        c.font = Some("Cambria".into());
        c.size = Some(unit(size));
        r.char_shapes.push(c.resolve("body").unwrap());
    }
    r.para_shapes.push(ParaShape::default());
    let mut d = Document::new();
    d.set_layout_profile(LayoutProfile::WordCompatible);
    d.add_section(Section::with_paragraphs(vec![paragraph(text)], PageSettings::a4()));
    let b = HwpxRegistryBridge::from_registry_for_import(&r, Default::default()).unwrap().value;
    {
        let rebound = b.rebind_draft_document(d.clone()).unwrap();
        let p = &rebound.sections()[0].paragraphs[0];
        let mut s = b.into_style_store();
        let body = s.char_shape(p.runs[0].char_shape_id).unwrap().clone();
        let mark = s.char_shape(p.end_char_shape.unwrap()).unwrap().clone();
        *s.char_shape_mut(CharShapeIndex::new(0)).unwrap() = body;
        *s.char_shape_mut(CharShapeIndex::new(1)).unwrap() = mark;
        (d, s)
    }
}
fn paragraph(text: &str) -> Paragraph {
    let mut p =
        Paragraph::with_runs(vec![Run::text(text, CharShapeIndex::new(0))], ParaShapeIndex::new(0));
    p.end_char_shape = Some(CharShapeIndex::new(1));
    p
}
fn encode(d: &Document<Draft>, s: &HwpxStyleStore) -> EncodeOutcome {
    HwpxEncoder::encode_with_diagnostics(
        &d.clone().validate().unwrap(),
        s,
        &ImageStore::new(),
        EncodeOptions::default(),
    )
    .unwrap()
}
fn tree(out: &EncodeOutcome) -> xml::Element {
    xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"))
}
fn end(p: &xml::Element) -> &str {
    p.children
        .iter()
        .rev()
        .find(|c| c.name == "hp:run")
        .and_then(|r| r.attr("charPrIDRef"))
        .unwrap_or("")
}
fn count(out: &EncodeOutcome) -> u64 {
    out.warnings
        .iter()
        .filter(|w| w.code() == "PARAGRAPH_END_MARK_REPLACED")
        .map(|w| match w {
            hwpforge_smithy_hwpx::EncodeWarning::ParagraphEndMarkReplaced { count, .. } => *count,
            _ => unreachable!(),
        })
        .sum()
}
// 이것을 실패시키는 것: 크기 비교 반전, 끝 run 생략, 본문 대신 빈 마지막 run 선택, 전체 문단의 개행 제외.
#[test]
fn oversized_text_tails_reuse_existing_shape_and_preserve_source() {
    for mark in [1400, 2000] {
        for text in ["A", ("long text ".repeat(40) + "last").as_str(), "A\nB\nC"] {
            let (mut d, mut s) = fixture(text, mark);
            let mut empty = s.char_shape(CharShapeIndex::new(0)).unwrap().clone();
            empty.height = unit(3000);
            let empty = s.push_char_shape(empty);
            d.sections_mut()[0].paragraphs[0].runs.push(Run::text("", empty));
            let original = d.clone();
            let d: Document<Draft> =
                serde_json::from_value(serde_json::to_value(&d).unwrap()).unwrap();
            let store = s.clone();
            for _ in 0..3 {
                let o = encode(&d, &s);
                let t = tree(&o);
                let p = t.descendants("hp:p")[0];
                assert_eq!(end(p), "0");
                assert_eq!(count(&o), 1);
                assert_eq!(
                    p.children
                        .iter()
                        .filter(|c| c.name == "hp:run"
                            && c.attr("charPrIDRef") == Some(empty.get().to_string().as_str()))
                        .count(),
                    1
                );
                let h = xml::Element::parse(&package::part(&o.bytes, "Contents/header.xml"));
                assert_eq!(h.descendants("hh:charPr").len(), store.char_shape_count());
                let decoded = HwpxDecoder::decode(&o.bytes).unwrap();
                assert_eq!(
                    decoded.document.sections()[0].paragraphs[0].end_char_shape,
                    Some(CharShapeIndex::new(0))
                );
                assert_eq!(
                    count(
                        &HwpxEncoder::encode_with_diagnostics(
                            &decoded.document.validate().unwrap(),
                            &decoded.style_store,
                            &decoded.image_store,
                            EncodeOptions::default()
                        )
                        .unwrap()
                    ),
                    0
                );
            }
            assert_eq!(d, original);
            assert_eq!(s, store);
        }
    }
}
// 이것을 실패시키는 것: trim 후 판정, 문단 전체 nonempty만 검사, 작은 크기도 치환, 앞선 큰 본문 무시.
#[test]
fn empty_ambiguous_and_non_enlarging_marks_are_retained() {
    for text in [
        "", "\n", "A\n", "A\r", "A\r\n", "A\n\n", "A\n\n\n", "A ", "A\t", "A\u{a0}", " ", "A\n\t",
        "A\n ",
    ] {
        let (d, s) = fixture(text, 2000);
        let o = encode(&d, &s);
        assert_eq!(end(tree(&o).descendants("hp:p")[0]), "1", "{text:?}");
        assert_eq!(count(&o), 0);
    }
    for mark in [900, 1100] {
        let (d, s) = fixture("A", mark);
        let o = encode(&d, &s);
        assert_eq!(end(tree(&o).descendants("hp:p")[0]), "1");
        assert_eq!(count(&o), 0);
    }
    for first in ["A", "A\n"] {
        let (mut d, mut s) = fixture("B", 1400);
        let mut big = s.char_shape(CharShapeIndex::new(0)).unwrap().clone();
        big.height = unit(2000);
        let id = s.push_char_shape(big);
        d.sections_mut()[0].paragraphs[0].runs.insert(0, Run::text(first, id));
        let o = encode(&d, &s);
        assert_eq!(end(tree(&o).descendants("hp:p")[0]), "1");
        assert_eq!(count(&o), 0);
    }
}

fn host(content: hwpforge_core::RunContent) -> Paragraph {
    let mut p = paragraph("A");
    p.runs.push(Run { content, char_shape_id: CharShapeIndex::new(0) });
    p
}
fn table(ps: Vec<Paragraph>) -> hwpforge_core::Table {
    use hwpforge_core::{Table, TableCell, TableRow};
    Table::new(vec![TableRow::new(vec![TableCell::new(ps, unit(10000))])])
}
// 이것을 실패시키는 것: 컨트롤을 건너 이전 Text를 끝으로 선택하거나 자식 칸 텍스트를 부모 끝으로 사용.
#[test]
fn object_and_inline_tails_are_conservative_but_leading_objects_allow_text() {
    use hwpforge_core::{
        control::Control,
        inline::{InlineSegment, InlineText},
        RunContent,
    };
    for content in [
        RunContent::Control(Box::new(Control::footnote(vec![paragraph("A")]))),
        RunContent::Control(Box::new(Control::endnote(vec![paragraph("A")]))),
        RunContent::Control(Box::new(Control::memo(vec![paragraph("A")]))),
        RunContent::Table(Box::new(table(vec![paragraph("A")]))),
        RunContent::InlineText(InlineText { segments: vec![InlineSegment::Plain("A".into())] }),
    ] {
        let (mut d, s) = fixture("A", 2000);
        d.sections_mut()[0].paragraphs = vec![host(content.clone())];
        let mut without_lead = d.clone();
        without_lead.sections_mut()[0].paragraphs[0].runs.remove(0);
        let output = encode(&without_lead, &s);
        assert_eq!(end(tree(&output).descendants("hp:p")[0]), "1");
        let o = encode(&d, &s);
        assert_eq!(end(tree(&o).descendants("hp:p")[0]), "1");
        if !matches!(content, RunContent::InlineText(_)) {
            assert_eq!(count(&o), 1);
        }
        let p = &mut d.sections_mut()[0].paragraphs[0];
        p.runs.push(Run::text("last", CharShapeIndex::new(0)));
        let o = encode(&d, &s);
        assert_eq!(end(tree(&o).descendants("hp:p")[0]), "0");
    }
}
// 이것을 실패시키는 것: 본문 경로 gate로 보조 컨테이너를 제외하거나 캡션·묶음·바탕쪽 준비 방문 누락.
#[test]
fn every_emitted_container_uses_its_own_mark_and_canonical_path() {
    check_emitted_container_marks(false, 0);
}

// 이것을 실패시키는 것: 번호 spacing에서 준비/방출 경로 불일치 또는 제외 조상 안의 중첩 칸 자격 재설정.
#[test]
fn numbered_spacing_follows_body_and_cell_ancestry_in_every_container() {
    for depth in [0, 1, 2] {
        check_emitted_container_marks(true, depth);
    }
}

fn check_emitted_container_marks(numbered: bool, depth: usize) {
    use hwpforge_core::{
        caption::{Caption, CaptionSide},
        control::{Control, FieldBoundary, FieldStart, GroupChild},
        image::{Image, ImageFormat},
        section::{HeaderFooter, MasterPage},
        ObjectFrame, RunContent,
    };
    use hwpforge_foundation::ApplyPageType;
    for container in [
        "body",
        "header",
        "footer",
        "master",
        "cell",
        "nested_cell",
        "footnote",
        "endnote",
        "textbox",
        "ellipse",
        "polygon",
        "memo",
        "annotation",
        "table_caption",
        "image_caption",
        "shape_caption",
        "group_shape",
        "group_picture",
    ] {
        let (mut d, s) = if numbered {
            numbered_fixture("Cambria", 1600, 1600, 100., 0)
        } else {
            fixture("A", 2000)
        };
        let mut target = d.sections()[0].paragraphs[0].clone();
        target.runs[0].content = hwpforge_core::RunContent::Text("target".into());
        let body_id = target.runs[0].char_shape_id.get().to_string();
        let end_id = target.end_char_shape.unwrap().get().to_string();
        let mut ps = vec![target];
        for _ in 0..depth {
            ps = vec![host(hwpforge_core::RunContent::Table(Box::new(table(ps))))];
        }
        let section = &mut d.sections_mut()[0];
        section.paragraphs = vec![Paragraph::with_runs(
            vec![Run::text("body", CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )];
        let suffix = match container {
            "body" => {
                section.paragraphs = ps;
                "para[0]"
            }
            "header" => {
                section.headers.push(HeaderFooter::new(ps, ApplyPageType::Both));
                "header[0].npara[0]"
            }
            "footer" => {
                section.footers.push(HeaderFooter::new(ps, ApplyPageType::Both));
                "footer[0].npara[0]"
            }
            "master" => {
                section.master_pages = Some(vec![MasterPage::new(ApplyPageType::Both, ps)]);
                "masterpage[0].npara[0]"
            }
            _ => {
                let (content, suffix) = match container {
                    "cell" => (RunContent::Table(Box::new(table(ps))), "cell[0][0].npara[0]"),
                    "nested_cell" => {
                        let nested = table(ps);
                        let parent = host(RunContent::Table(Box::new(nested)));
                        (
                            RunContent::Table(Box::new(table(vec![parent]))),
                            "cell[0][0].npara[0].run[1].cell[0][0].npara[0]",
                        )
                    }
                    "table_caption" => {
                        let mut t = table(vec![Paragraph::new(ParaShapeIndex::new(0))]);
                        t.caption = Some(Caption::new(ps, CaptionSide::Bottom));
                        (RunContent::Table(Box::new(t)), "caption.npara[0]")
                    }
                    "image_caption" => {
                        let mut i = Image::new("", unit(10000), unit(10000), ImageFormat::Png);
                        i.caption = Some(Caption::new(ps, CaptionSide::Bottom));
                        (RunContent::Image(i), "caption.npara[0]")
                    }
                    _ => {
                        let (c, suffix) = match container {
                            "footnote" => (Control::footnote(ps), "footnote.npara[0]"),
                            "endnote" => (Control::endnote(ps), "endnote.npara[0]"),
                            "textbox" => (
                                Control::text_box(ps, unit(10000), unit(10000)),
                                "textbox.npara[0]",
                            ),
                            "ellipse" => (
                                Control::ellipse_with_text(unit(10000), unit(10000), ps),
                                "textbox.npara[0]",
                            ),
                            "polygon" => {
                                let mut c = Control::polygon(vec![
                                    hwpforge_core::control::ShapePoint::new(0, 0),
                                    hwpforge_core::control::ShapePoint::new(10000, 0),
                                    hwpforge_core::control::ShapePoint::new(0, 10000),
                                ])
                                .unwrap();
                                if let Control::Polygon { paragraphs, .. } = &mut c {
                                    *paragraphs = ps;
                                }
                                (c, "textbox.npara[0]")
                            }
                            "memo" => (Control::memo(ps), "memo.npara[0]"),
                            "annotation" => {
                                let mut start = FieldStart::default();
                                start.id = "memo".into();
                                start.kind = "MEMO".into();
                                start.annotation = Some(ps);
                                (
                                    Control::FieldBoundary {
                                        boundary: FieldBoundary::Start(Box::new(start)),
                                    },
                                    "memo.npara[0]",
                                )
                            }
                            "shape_caption" => {
                                let mut c = Control::text_box(
                                    vec![Paragraph::with_runs(
                                        vec![Run::text("shape", CharShapeIndex::new(0))],
                                        ParaShapeIndex::new(0),
                                    )],
                                    unit(10000),
                                    unit(10000),
                                );
                                if let Control::TextBox { caption, .. } = &mut c {
                                    *caption = Some(Caption::new(ps, CaptionSide::Bottom));
                                }
                                (c, "caption.npara[0]")
                            }
                            _ => {
                                let (child, path) = if container == "group_shape" {
                                    (
                                        GroupChild::Shape(Control::text_box(
                                            ps,
                                            unit(10000),
                                            unit(10000),
                                        )),
                                        "group[0].textbox.npara[0]",
                                    )
                                } else {
                                    let mut i =
                                        Image::new("", unit(10000), unit(10000), ImageFormat::Png);
                                    i.caption = Some(Caption::new(ps, CaptionSide::Bottom));
                                    (GroupChild::Picture(i), "group[0].caption.npara[0]")
                                };
                                (
                                    Control::Group {
                                        children: vec![child],
                                        width: unit(10000),
                                        height: unit(10000),
                                        frame: ObjectFrame::new(),
                                        placement: None,
                                        inst_id: None,
                                    },
                                    path,
                                )
                            }
                        };
                        (RunContent::Control(Box::new(c)), suffix)
                    }
                };
                section.paragraphs = vec![host(content)];
                section.paragraphs[0].end_char_shape = None;
                if container == "annotation" {
                    section.paragraphs[0].end_char_shape = Some(CharShapeIndex::new(1));
                    section.paragraphs[0].runs.push(Run::control(
                        Control::FieldBoundary {
                            boundary: FieldBoundary::End {
                                begin_id: "memo".into(),
                                field_id: String::new(),
                            },
                        },
                        CharShapeIndex::new(0),
                    ));
                }
                suffix
            }
        };
        let o = encode(&d, &s);
        let changed = !numbered || matches!(container, "body" | "cell" | "nested_cell");
        assert_eq!(count(&o), u64::from(changed), "{container}/{depth}");
        let expected = if matches!(container, "body" | "header" | "footer" | "master") {
            format!("section[0].{suffix}")
        } else {
            format!("section[0].para[0].run[1].{suffix}")
        };
        if changed {
            let expected = expected + &".run[1].cell[0][0].npara[0]".repeat(depth);
            let w = o.warnings.iter().find(|w| w.code() == "PARAGRAPH_END_MARK_REPLACED").unwrap();
            assert_eq!(w.location(), Some(expected), "{container}/{depth}");
        }
        let part = if container == "master" {
            "Contents/masterpage0.xml"
        } else {
            "Contents/section0.xml"
        };
        let t = xml::Element::parse(&package::part(&o.bytes, part));
        let projected: Vec<_> = t
            .descendants("hp:p")
            .into_iter()
            .filter(|p| {
                p.children
                    .iter()
                    .filter(|c| c.name == "hp:run")
                    .any(|r| r.children.iter().any(|c| c.name == "hp:t" && c.text == "target"))
            })
            .collect();
        assert_eq!(projected.len(), 1, "{container}");
        assert_eq!(
            end(projected[0]),
            if changed { body_id.as_str() } else { end_id.as_str() },
            "{container}/{depth}"
        );
        if numbered {
            let h = xml::Element::parse(&package::part(&o.bytes, "Contents/header.xml"));
            let shape = h
                .descendants("hh:paraPr")
                .into_iter()
                .find(|s| s.attr("id") == projected[0].attr("paraPrIDRef"))
                .unwrap();
            for (branch, before) in [
                ("hp:case", if changed { 474 } else { 0 }),
                ("hp:default", if changed { 948 } else { 0 }),
            ] {
                let branch = shape.child("hp:switch").child(branch);
                assert_eq!(
                    branch.child("hh:lineSpacing").attr("value"),
                    Some(if changed { "87" } else { "100" }),
                    "{container}/{depth}"
                );
                assert_eq!(
                    branch.child("hh:margin").child("hc:prev").attr("value"),
                    Some(before.to_string().as_str())
                );
            }
        }
    }
}
// 이것을 실패시키는 것: 필드 방출 가능 판정을 annotation 뒤로 미루어 버려지는 자식 치환을 집계.
#[test]
fn unencodable_field_annotation_does_not_replace_marks_or_suppress_caches() {
    use hwpforge_core::{
        control::{Control, FieldBoundary, FieldParameter, FieldStart},
        layout::{LayoutCache, LineSeg},
    };
    let (mut d, s) = fixture("A", 2000);
    let mut start = FieldStart::default();
    start.id = "field".into();
    start.kind = "MEMO".into();
    start.parameter_name = None;
    start.parameters.push(FieldParameter::String {
        name: "item".into(),
        value: "value".into(),
        xml_space: String::new(),
    });
    start.annotation = Some(vec![paragraph("A")]);
    let mut p = Paragraph::with_runs(
        vec![
            Run::control(
                Control::FieldBoundary { boundary: FieldBoundary::Start(Box::new(start)) },
                CharShapeIndex::new(0),
            ),
            Run::control(
                Control::FieldBoundary {
                    boundary: FieldBoundary::End {
                        begin_id: "field".into(),
                        field_id: String::new(),
                    },
                },
                CharShapeIndex::new(0),
            ),
        ],
        ParaShapeIndex::new(0),
    );
    let mut line = LineSeg::default();
    line.vertsize = 1100;
    line.textheight = 1100;
    line.horzsize = 10000;
    p.layout_cache = Some(LayoutCache::new(vec![line]));
    d.sections_mut()[0].paragraphs = vec![p];
    let o = HwpxEncoder::encode_with_diagnostics(
        &d.validate().unwrap(),
        &s,
        &ImageStore::new(),
        EncodeOptions::default().with_emit_layout_cache(true),
    )
    .unwrap();
    assert_eq!(count(&o), 0);
    assert!(o.warnings.iter().any(|w| w.code() == "CONTENT_LOST"));
    assert!(o
        .warnings
        .iter()
        .filter(|w| w.code() == "LAYOUT_CACHE_DROPPED")
        .all(|w| !w.message().contains("paragraph-end")));
    assert_eq!(tree(&o).descendants("hp:subList").len(), 0);
}
// 이것을 실패시키는 것: 끝 치환만 있는 머리말은 캐시 억제에서 제외하거나 원인마다 캐시 경고 중복.
#[test]
fn header_mark_changes_drop_all_requested_caches_exactly_once() {
    use hwpforge_core::{
        layout::{LayoutCache, LineSeg},
        section::HeaderFooter,
    };
    use hwpforge_foundation::ApplyPageType;
    for emit in [false, true] {
        let (mut d, s) = fixture("body", 2000);
        let sec = &mut d.sections_mut()[0];
        sec.paragraphs[0].end_char_shape = None;
        sec.paragraphs.push(sec.paragraphs[0].clone());
        sec.headers.push(HeaderFooter::new(vec![paragraph("A")], ApplyPageType::Both));
        for p in &mut sec.paragraphs {
            let mut l = LineSeg::default();
            l.vertsize = 1100;
            l.textheight = 1100;
            l.horzsize = 10000;
            p.layout_cache = Some(LayoutCache::new(vec![l]));
        }
        let original = d.clone();
        let doc = d.validate().unwrap();
        let o = HwpxEncoder::encode_with_diagnostics(
            &doc,
            &s,
            &ImageStore::new(),
            EncodeOptions::default().with_emit_layout_cache(emit),
        )
        .unwrap();
        assert_eq!(count(&o), 1);
        let drops: Vec<_> =
            o.warnings.iter().filter(|w| w.code() == "LAYOUT_CACHE_DROPPED").collect();
        assert_eq!(drops.len(), if emit { 2 } else { 0 });
        if emit {
            assert_eq!(
                drops.iter().map(|w| w.location().unwrap()).collect::<Vec<_>>(),
                ["section[0].para[0]", "section[0].para[1]"]
            );
            for w in drops {
                assert_eq!(w.message(),"layout cache dropped: Layout cache omitted because imported paragraph-end formatting was replaced");
            }
        }
        assert_eq!(tree(&o).descendants("hp:linesegarray").len(), 0);
        assert_eq!(tree(&o).descendants("hp:lineSegArray").len(), 0);
        assert!(HwpxEncoder::encode(&doc, &s, &ImageStore::new()).is_ok());
        assert!(HwpxEncoder::encode_with_options(
            &doc,
            &s,
            &ImageStore::new(),
            EncodeOptions::default().with_emit_layout_cache(true)
        )
        .is_err());
        let restored: HwpxStyleStore =
            serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        let o = encode(&original, &restored);
        assert_eq!(count(&o), 0);
        assert_eq!(end(tree(&o).descendants("hp:p")[1]), "1");
    }
}

// 이것을 실패시키는 것: 글자 판정에서 Hyperlink를 제외하여 링크 끝을 불명확한 제어로 취급.
#[test]
fn hyperlink_tails_replace_oversized_marks_like_plain_text() {
    use hwpforge_core::{control::Control, RunContent};
    let text = "link";
    let (mut plain, s) = fixture("A", 2000);
    plain.sections_mut()[0].paragraphs = vec![host(RunContent::Text(text.into()))];
    let mut linked = plain.clone();
    linked.sections_mut()[0].paragraphs[0].runs[1].content =
        RunContent::Control(Box::new(Control::Hyperlink {
            text: text.into(),
            url: "https://example.com".into(),
        }));
    let plain = encode(&plain, &s);
    let linked = encode(&linked, &s);
    let plain_tree = tree(&plain);
    let linked_tree = tree(&linked);
    let plain_end = end(plain_tree.descendants("hp:p")[0]);
    let linked_end = end(linked_tree.descendants("hp:p")[0]);
    assert_eq!(linked_end, plain_end);
    assert_eq!(linked_end, "0");
    assert_eq!(count(&linked), count(&plain));
    assert_eq!(count(&linked), 1);
    let plain = HwpxDecoder::decode(&plain.bytes).unwrap();
    let linked = HwpxDecoder::decode(&linked.bytes).unwrap();
    let plain_end = plain.document.sections()[0].paragraphs[0].end_char_shape;
    let linked_end = linked.document.sections()[0].paragraphs[0].end_char_shape;
    assert_eq!(linked_end, plain_end);
    assert_eq!(linked_end, Some(CharShapeIndex::new(0)));
}

// 이것을 실패시키는 것: 필드/그림/탭 InlineText 끝을 일반 문자열로 평탄화하거나 이전 Text까지 건너뜀.
#[test]
fn field_picture_and_tab_boundaries_keep_the_source_mark() {
    use hwpforge_core::{
        control::Control,
        image::{Image, ImageFormat},
        inline::{InlineSegment, InlineTabAttr, InlineText},
        RunContent,
    };
    for content in [
        RunContent::Control(Box::new(Control::Field {
            field_type: hwpforge_foundation::FieldType::ClickHere,
            hint_text: Some("hint".into()),
            help_text: None,
            name: Some("field".into()),
            display_text: String::new(),
        })),
        RunContent::Control(Box::new(Control::Unknown { tag: "unknown".into(), data: None })),
        RunContent::Image(Image::new("", unit(10000), unit(10000), ImageFormat::Png)),
        RunContent::InlineText(InlineText {
            segments: vec![
                InlineSegment::Plain("A".into()),
                InlineSegment::Tab(InlineTabAttr { width: unit(800), leader: 0, tab_type: 0 }),
            ],
        }),
    ] {
        let (mut d, s) = fixture("A", 2000);
        d.sections_mut()[0].paragraphs = vec![host(content)];
        let o = encode(&d, &s);
        assert_eq!(end(tree(&o).descendants("hp:p")[0]), "1");
        assert_eq!(count(&o), 0);
    }
}
// 이것을 실패시키는 것: 재디코드·stamp·fill·patch 경로에서 import 권한을 다시 만들거나 현재 끝 표시를 삭제.
#[test]
fn output_marks_survive_stamp_fill_and_preserving_patch() {
    use hwpforge_smithy_hwpx::{
        stamp::{HwpxStamper, StampAction, StampSpec},
        HwpxFiller, HwpxPatcher,
    };
    let (d, s) = fixture("Name: (          )", 2000);
    let projected = encode(&d, &s);
    assert_eq!(count(&projected), 1);
    let base = projected.bytes;
    let specs: Vec<StampSpec> = HwpxStamper::plan_bytes_v2(&base)
        .unwrap()
        .text
        .into_iter()
        .map(|c| StampSpec {
            section: c.section,
            path: c.path,
            span: c.span,
            marker: c.marker,
            action: StampAction::Field { name: "name".into(), hint: None },
        })
        .collect();
    assert_eq!(specs.len(), 1);
    let stamped = HwpxStamper::stamp_with_diagnostics(&base, &specs).unwrap();
    assert!(stamped.encode_warnings.iter().all(|w| w.code() != "PARAGRAPH_END_MARK_REPLACED"));
    let filled = HwpxFiller::fill_with_codec_diagnostics(
        &stamped.value.bytes,
        &std::collections::BTreeMap::from([("name".into(), "Alice".into())]),
    )
    .unwrap();
    assert!(filled.encode_warnings.iter().all(|w| w.code() != "PARAGRAPH_END_MARK_REPLACED"));
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let original = decoded.document.sections()[0].clone();
    let mut edit = original.clone();
    edit.paragraphs[0].runs[0].content = hwpforge_core::RunContent::Text("Updated".into());
    let preservation = HwpxPatcher::export_section_preservation(&base, 0, &original).unwrap();
    let patched =
        HwpxPatcher::patch_section_preserving(&base, 0, &edit, None, Some(&preservation)).unwrap();
    for bytes in [&stamped.value.bytes, &filled.value.bytes, &patched] {
        let decoded = HwpxDecoder::decode(bytes).unwrap();
        let p = &decoded.document.sections()[0].paragraphs[0];
        assert_eq!(p.end_char_shape, Some(CharShapeIndex::new(0)));
        assert_eq!(
            decoded.style_store.char_shape(p.end_char_shape.unwrap()).unwrap().height.as_i32(),
            1100
        );
    }
    assert_eq!(HwpxFiller::list_fields(&filled.value.bytes).unwrap()[0].current, "Alice");
    assert_eq!(
        HwpxDecoder::decode(&patched).unwrap().document.sections()[0].paragraphs[0].text_content(),
        "Updated"
    );
}

// 이것을 실패시키는 것: 자식 방출 뒤 부모 치환 위치를 기록하여 첫 위치를 뒤집음.
#[test]
fn first_replacement_location_follows_parent_entry_before_children() {
    use hwpforge_core::{control::Control, RunContent};
    let (mut d, s) = fixture("A", 2000);
    let mut p = host(RunContent::Control(Box::new(Control::footnote(vec![paragraph("child")]))));
    p.runs.push(Run::text("last", CharShapeIndex::new(0)));
    d.sections_mut()[0].paragraphs = vec![p];
    let o = encode(&d, &s);
    assert_eq!(count(&o), 2);
    let w = o.warnings.iter().find(|w| w.code() == "PARAGRAPH_END_MARK_REPLACED").unwrap();
    assert_eq!(w.location().as_deref(), Some("section[0].para[0]"));
}

fn numbered_fixture(
    family: &str,
    mark: i32,
    marker: i32,
    percent: f64,
    before: i32,
) -> (Document<Draft>, HwpxStyleStore) {
    numbered_format_fixture(
        family,
        mark,
        marker,
        percent,
        before,
        hwpforge_foundation::NumberFormatType::Digit,
    )
}
fn numbered_format_fixture(
    family: &str,
    mark: i32,
    marker: i32,
    percent: f64,
    before: i32,
    format: hwpforge_foundation::NumberFormatType,
) -> (Document<Draft>, HwpxStyleStore) {
    use hwpforge_blueprint::{
        EastAsianAutoSpacing, ListMarkerAlign, ListMarkerLayout, ListTextStart,
    };
    use hwpforge_core::{NumberingDef, ParaHead, ParagraphListRef};
    use hwpforge_foundation::NumberingIndex;
    let mut r: StyleRegistry = serde_json::from_value(
        serde_json::json!({"fonts":[family],"char_shapes":[],"para_shapes":[],"style_entries":{}}),
    )
    .unwrap();
    for size in [1100, mark, marker] {
        let mut c = PartialCharShape::default();
        c.font = Some(family.into());
        c.size = Some(unit(size));
        r.char_shapes.push(c.resolve("body").unwrap());
    }
    r.numberings.push(NumberingDef {
        id: 1,
        start: 1,
        levels: vec![ParaHead {
            level: 1,
            start: 1,
            num_format: format,
            text: "^1.".into(),
            checkable: false,
        }],
    });
    let mut layout =
        ListMarkerLayout::new(ListMarkerAlign::Left, ListTextStart::FromAnchor(unit(1800)))
            .unwrap();
    layout.char_shape = Some(CharShapeIndex::new(2));
    let mut shape = ParaShape::default();
    shape.line_spacing_value = percent;
    shape.space_before = unit(before);
    shape.indent_left = unit(3600);
    shape.indent_first_line = unit(-1800);
    shape.east_asian_auto_spacing = Some(EastAsianAutoSpacing::new(false, true));
    shape.list_marker = Some(layout);
    shape.list = Some(ParagraphListRef::Number { numbering_id: NumberingIndex::new(0), level: 0 });
    r.para_shapes.push(shape);
    let mut d = Document::new();
    d.set_layout_profile(LayoutProfile::WordCompatible);
    d.add_section(Section::with_paragraphs(vec![paragraph("A")], PageSettings::a4()));
    let b = HwpxRegistryBridge::from_registry_for_import(&r, Default::default()).unwrap().value;
    (b.rebind_draft_document(d).unwrap(), b.into_style_store())
}
fn previous(out: &EncodeOutcome) -> Vec<[i32; 2]> {
    let h = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
    tree(out)
        .descendants("hp:p")
        .iter()
        .map(|p| {
            let shape = h
                .descendants("hh:paraPr")
                .into_iter()
                .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
                .unwrap();
            ["hp:case", "hp:default"].map(|branch| {
                shape
                    .child("hp:switch")
                    .child(branch)
                    .child("hh:margin")
                    .child("hc:prev")
                    .attr("value")
                    .unwrap()
                    .parse()
                    .unwrap()
            })
        })
        .collect()
}

// 이것을 실패시키는 것: 치환/가산 누락, 상자 성장분 누락, 원래 배수 사용, clamp/양수 경계 제거.
#[test]
fn numbered_mark_rise_subtracts_box_growth_once() {
    for (font, mark, marker, percent, before, expected) in [
        ("맑은 고딕", 1600, 1600, 100., 0, 644),
        ("Cambria", 1400, 1400, 100., 0, 285),
        ("Cambria", 1600, 1600, 100., 0, 474),
        ("Cambria", 1600, 1600, 115., 0, 354),
        ("Cambria", 1600, 1600, 275. / 240. * 100., 0, 354),
        ("Cambria", 2000, 2000, 100., 0, 854),
        ("Calibri", 1600, 1600, 100., 0, 477),
        ("맑은 고딕", 2000, 2000, 100., 0, 1062),
        ("맑은 고딕", 2400, 2400, 100., 0, 1177),
        ("Cambria", 9600, 9600, 115., 0, 0),
        ("Cambria", 8000, 8000, 115., 0, 36),
        ("Cambria", 9600, 9600, 100., 0, 1012),
        ("Cambria", 8000, 8000, 100., 0, 883),
        ("맑은 고딕", 1400, 1600, 100., 0, 386),
        ("맑은 고딕", 1600, 1100, 100., 0, 0),
        ("맑은 고딕", 1600, 1600, 100., 600, 1244),
    ] {
        let (d, s) = numbered_fixture(font, mark, marker, percent, before);
        let original = d.clone();
        let source = s.clone();
        let out = encode(&d, &s);
        assert_eq!(previous(&out), [[expected, expected * 2]], "{font}/{mark}/{marker}/{percent}");
        assert_eq!(count(&out), 1);
        assert_eq!(
            end(tree(&out).descendants("hp:p")[0]),
            d.sections()[0].paragraphs[0].runs[0].char_shape_id.get().to_string()
        );
        assert_eq!(d, original);
        assert_eq!(s, source);
        assert_eq!(out.bytes, encode(&d, &s).bytes);
        if expected == 0 && font == "맑은 고딕" {
            assert_eq!(
                tree(&out).descendants("hp:p")[0].attr("paraPrIDRef"),
                Some(d.sections()[0].paragraphs[0].para_shape_id.get().to_string().as_str())
            );
        }
    }
}

// 이것을 실패시키는 것: 공유 원본을 제자리 변경, auto_spacing 복사 누락, 요청/장부 원본 위치 누락.
#[test]
fn numbered_rise_preserves_shared_shape_and_automatic_spacing() {
    let (mut d, s) = numbered_fixture("맑은 고딕", 1600, 1600, 100., 0);
    let mut deferred = d.sections()[0].paragraphs[0].clone();
    deferred.runs[0].content = hwpforge_core::RunContent::Text("A ".into());
    d.sections_mut()[0].paragraphs.push(deferred);
    let out = encode(&d, &s);
    assert_eq!(previous(&out), [[644, 1288], [0, 0]]);
    assert_eq!(count(&out), 1);
    let h = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
    for p in tree(&out).descendants("hp:p") {
        let shape = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        let auto = shape.find("hh:autoSpacing");
        assert_eq!([auto.attr("eAsianEng"), auto.attr("eAsianNum")], [Some("0"), Some("1")]);
        assert_eq!(shape.child("hh:heading").attr("type"), Some("NUMBER"));
    }
    let decoded = HwpxDecoder::decode(&out.bytes).unwrap();
    let again = HwpxEncoder::encode_with_diagnostics(
        &decoded.document.validate().unwrap(),
        &decoded.style_store,
        &decoded.image_store,
        EncodeOptions::default(),
    )
    .unwrap();
    assert_eq!(previous(&again), [[644, 1288], [0, 0]]);
    assert_eq!(count(&again), 0);
}

// 이것을 실패시키는 것: 표 칸을 보정 범위에서 빼기 또는 번호 치환을 기존 경고에 세지 않기.
#[test]
fn numbered_marks_in_cells_share_the_existing_replacement_warning() {
    let (mut d, s) = numbered_fixture("맑은 고딕", 1600, 1600, 100., 0);
    let p = d.sections()[0].paragraphs[0].clone();
    let mut host = p.clone();
    host.runs = vec![Run::table(table(vec![p.clone()]), p.runs[0].char_shape_id)];
    host.end_char_shape = None;
    d.sections_mut()[0].paragraphs.push(host);
    let out = encode(&d, &s);
    assert_eq!(count(&out), 2);
    assert_eq!(previous(&out), [[644, 1288], [0, 0], [644, 1288]]);
}

// 이것을 실패시키는 것: 머리말의 번호 문단을 본문으로 취급하거나 번호 치환을 경고 집계에서 누락.
#[test]
fn numbered_header_marks_stay_original_and_body_warning_counts_all_replacements() {
    use hwpforge_foundation::{ApplyPageType, HeadingType};
    let (mut d, mut s) = numbered_fixture("맑은 고딕", 1600, 1600, 100., 0);
    let p = d.sections()[0].paragraphs[0].clone();
    d.sections_mut()[0]
        .headers
        .push(hwpforge_core::section::HeaderFooter::new(vec![p.clone()], ApplyPageType::Both));
    d.sections_mut()[0].paragraphs.push(p.clone());
    let mut plain = p;
    let mut shape = s.para_shape(plain.para_shape_id).unwrap().clone();
    shape.heading_type = HeadingType::None;
    shape.heading_id_ref = 0;
    plain.para_shape_id = s.push_para_shape(shape);
    d.sections_mut()[0].paragraphs.push(plain);
    let out = encode(&d, &s);
    assert_eq!(count(&out), 3);
    let xml = tree(&out);
    let header_paragraph = xml.find("hp:header").descendants("hp:p")[0];
    assert_eq!(
        end(header_paragraph),
        d.sections()[0].headers[0].paragraphs[0].end_char_shape.unwrap().get().to_string()
    );
    let warning = out
        .warnings
        .iter()
        .find(|w| matches!(w, hwpforge_smithy_hwpx::EncodeWarning::ParagraphEndMarkReplaced { .. }))
        .unwrap();
    assert!(
        matches!(warning, hwpforge_smithy_hwpx::EncodeWarning::ParagraphEndMarkReplaced { path, count: 3 } if path.0 == vec![hwpforge_smithy_hwpx::PathSeg::Section(0), hwpforge_smithy_hwpx::PathSeg::BodyParagraph(0)])
    );
}

// 이것을 실패시키는 것: 자모의 두 반 칸 대응 제거; 한글 표지를 Digit 높이 보정에 포함.
#[test]
fn hangul_markers_keep_latin_body_paragraph_marks() {
    for format in [
        hwpforge_foundation::NumberFormatType::HangulJamo,
        hwpforge_foundation::NumberFormatType::HangulSyllable,
    ] {
        let (d, s) = numbered_format_fixture("Cambria", 1600, 1600, 100., 0, format);
        let out = encode(&d, &s);
        assert_eq!(count(&out), 0);
        assert_eq!(previous(&out), [[0, 0]]);
        let h = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
        let n =
            h.descendants("hh:numbering").into_iter().find(|n| n.attr("id") == Some("2")).unwrap();
        assert_eq!(n.child("hh:paraHead").attr("widthAdjust"), Some("-600"));
        assert!(!out.warnings.iter().any(|w| matches!(w, hwpforge_smithy_hwpx::EncodeWarning::ContentLost {kind, ..} if kind == "list_marker_base_width")));
    }
}

// 이것을 실패시키는 것: 유효 끝 표시 대신 원본 사용, 작은 끝 표시 허용, 끝 표시만 바뀐 문단에도 최소 손실 경고.
#[test]
fn minimum_spacing_uses_effective_end_marks() {
    use hwpforge_foundation::LineSpacingType;
    for (mark, incompatible, raw, expected, replaced) in [
        (1100, false, 2200., "87", false),
        (900, false, 2200., "1100", false),
        (2000, false, 2200., "87", true),
        (2000, true, 2200., "1100", false),
        (2000, false, 3200., "1600", true),
    ] {
        let mut r: StyleRegistry=serde_json::from_value(serde_json::json!({"fonts":["Cambria"],"char_shapes":[],"para_shapes":[],"style_entries":{}})).unwrap();
        for size in [1100, mark] {
            let mut c = PartialCharShape::default();
            c.font = Some("Cambria".into());
            c.size = Some(unit(size));
            r.char_shapes.push(c.resolve("body").unwrap());
        }
        let mut para = ParaShape::default();
        para.line_spacing_type = LineSpacingType::AtLeast;
        para.line_spacing_value = raw;
        r.para_shapes.push(para);
        let mut d = Document::new();
        d.set_layout_profile(LayoutProfile::WordCompatible);
        d.add_section(Section::with_paragraphs(vec![paragraph("A")], PageSettings::a4()));
        let bridge =
            HwpxRegistryBridge::from_registry_for_import(&r, Default::default()).unwrap().value;
        let d = bridge.rebind_draft_document(d).unwrap();
        let mut s = bridge.into_style_store();
        if incompatible {
            s.char_shape_mut(d.sections()[0].paragraphs[0].end_char_shape.unwrap())
                .unwrap()
                .char_offset = 1;
        }
        let out = encode(&d, &s);
        let h = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
        let sec = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
        let p = sec.child("hp:p");
        let def = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|x| x.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        assert_eq!(
            def.child("hp:switch").child("hp:case").child("hh:lineSpacing").attr("value"),
            Some(expected)
        );
        assert_eq!(
            out.warnings.iter().filter(|w| w.code() == "PARAGRAPH_END_MARK_REPLACED").count(),
            usize::from(replaced)
        );
        assert_eq!(out.warnings.iter().filter(|w|matches!(w,hwpforge_smithy_hwpx::EncodeWarning::ContentLost{kind,..} if kind=="atleast_minimum")).count(),usize::from(expected=="87"));
    }
}
