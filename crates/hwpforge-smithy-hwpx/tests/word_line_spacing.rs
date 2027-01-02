use hwpforge_blueprint::{
    registry::StyleRegistry,
    style::{ParaShape, PartialCharShape},
};
use hwpforge_core::{
    Document, Draft, ImageStore, LayoutProfile, PageSettings, Paragraph, Run, Section, Validated,
};
use hwpforge_foundation::{
    CharShapeIndex, HwpUnit, LineSpacingType, ParaShapeIndex, VerticalPosition,
};
use hwpforge_smithy_hwpx::{
    EncodeOptions, EncodeOutcome, HwpxEncoder, HwpxRegistryBridge, HwpxStyleStore,
};
#[path = "support/package.rs"]
mod package;
#[path = "support/xml.rs"]
mod xml;
fn fixture(family: &str, size: i32, percent: f64, text: &str) -> (Document<Draft>, HwpxStyleStore) {
    spacing_fixture(family, size, percent, text, LineSpacingType::Percentage)
}
fn spacing_fixture(
    family: &str,
    size: i32,
    value: f64,
    text: &str,
    kind: LineSpacingType,
) -> (Document<Draft>, HwpxStyleStore) {
    let mut registry: StyleRegistry = serde_json::from_value(serde_json::json!({"fonts":["맑은 고딕",family],"char_shapes":[],"para_shapes":[],"style_entries":{}})).unwrap();
    let mut c = PartialCharShape::default();
    c.font = Some("맑은 고딕".into());
    c.font_latin = Some(family.into());
    c.size = Some(HwpUnit::new(size).unwrap());
    registry.char_shapes.push(c.resolve("body").unwrap());
    let mut p = ParaShape::default();
    p.line_spacing_value = value;
    p.line_spacing_type = kind;
    registry.para_shapes.push(p);
    let mut doc = Document::new();
    doc.set_layout_profile(LayoutProfile::WordCompatible);
    doc.add_section(Section::with_paragraphs(
        vec![Paragraph::with_runs(
            vec![Run::text(text, CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )],
        PageSettings::a4(),
    ));
    let bridge =
        HwpxRegistryBridge::from_registry_for_import(&registry, Default::default()).unwrap().value;
    (bridge.rebind_draft_document(doc).unwrap(), bridge.into_style_store())
}
fn encode(doc: Document<Draft>, store: &HwpxStyleStore) -> EncodeOutcome {
    encode_valid(&doc.validate().unwrap(), store, EncodeOptions::default())
}
fn encode_valid(
    doc: &Document<Validated>,
    store: &HwpxStyleStore,
    options: EncodeOptions,
) -> EncodeOutcome {
    HwpxEncoder::encode_with_diagnostics(doc, store, &ImageStore::new(), options).unwrap()
}
fn values(bytes: &[u8]) -> Vec<i32> {
    let h = xml::Element::parse(&package::part(bytes, "Contents/header.xml"));
    let s = xml::Element::parse(&package::part(bytes, "Contents/section0.xml"));
    s.descendants("hp:p")
        .iter()
        .map(|p| {
            let id = p.attr("paraPrIDRef").unwrap();
            let def =
                h.descendants("hh:paraPr").into_iter().find(|d| d.attr("id") == Some(id)).unwrap();
            let lines = def.descendants("hh:lineSpacing");
            assert_eq!(lines.len(), 2);
            for line in &lines {
                assert_eq!(line.attr("type"), Some("PERCENT"));
            }
            assert_eq!(lines[0].attr("value"), lines[1].attr("value"));
            lines[0].attr("value").unwrap().parse().unwrap()
        })
        .collect()
}
// 이것을 실패시키는 것: 원래 배수 선반올림, family/크기/face 화이트리스트, ASCII/LF 경계 축소.
#[test]
fn word_line_spacing_ascii_sizes_faces_and_fractional_percentages() {
    for (family, percent, expected) in [
        ("Cambria", 100., 87),
        ("Cambria", 105., 92),
        ("Cambria", 115., 100),
        ("Cambria", 150., 131),
        ("Calibri", 100., 85),
        ("Calibri", 115., 97),
        ("Calibri", 150., 127),
        ("Cambria", 241. / 240. * 100., 88),
        ("Cambria", 108., 94),
        ("Calibri", 108., 91),
    ] {
        for size in [900, 1000, 1050, 1100, 1200, 1400, 2000] {
            for (bold, italic) in [(false, false), (true, false), (false, true), (true, true)] {
                let (mut d, mut s) =
                    fixture(family, size, percent, "A A~Z 'quote' \"double\"\n2009-2013\nlast");
                let p = &mut d.sections_mut()[0].paragraphs[0];
                let id = p.runs[0].char_shape_id;
                let c = s.char_shape_mut(id).unwrap();
                c.bold = bold;
                c.italic = italic;
                p.end_char_shape = Some(id);
                assert_eq!(
                    values(&encode(d, &s).bytes),
                    [expected],
                    "{family}/{percent}/{size}/{bold}/{italic}"
                );
            }
        }
    }
}
// 이것을 실패시키는 것: 허용 문자 상하한 제거, 선택 집합 밖 문자 허용, 제어문자 허용.
#[test]
fn word_line_spacing_rejects_unselected_characters_and_controls() {
    for family in ["Cambria", "Calibri"] {
        for text in [
            "2009–2013",
            "don’t",
            "‘single’",
            "“double”",
            "a\u{201a}b",
            "a\u{201b}b",
            "a\tB",
            "a\rB",
            "a\u{a0}B",
            "a\u{7f}B",
            "한글",
            "×",
            "a\u{301}",
            "Ａ",
            "漢",
            "😀",
        ] {
            let (d, s) = fixture(family, 1100, 100., text);
            assert_eq!(values(&encode(d, &s).bytes), [100], "{family}: {text:?}");
        }
    }
}
// 이것을 실패시키는 것: 같은 가족 크기 혼합 후보 제거, family/높이 효과/끝 크기 검사 제거, 출력 끝 대신 원본 mark 조회, face 제외 복구.
#[test]
fn word_line_spacing_run_and_end_mark_boundaries() {
    for case in 0..12 {
        let (mut d, mut s) = fixture("Cambria", 1100, 100., "A");
        let p = &mut d.sections_mut()[0].paragraphs[0];
        let id = p.runs[0].char_shape_id;
        let mut c = s.char_shape(id).unwrap().clone();
        match case {
            0 => c.height = HwpUnit::new(1200).unwrap(),
            1 => c.vertical_position = VerticalPosition::Superscript,
            2 => c.vertical_position = VerticalPosition::Subscript,
            3 => c.rel_sz = 99,
            4 => c.char_offset = 1,
            5 => c.bold = true,
            6 => c.italic = true,
            _ => {}
        }
        let other = s.push_char_shape(c);
        if case < 5 {
            p.runs.push(Run::text("B", other));
        } else if case < 7 {
            p.end_char_shape = Some(other);
        } else if case == 7 {
            p.runs.push(Run::text("\n", id));
            p.runs.push(Run::text("B", other));
        } else if case == 8 {
            p.runs.push(Run::text("B", other));
            s.char_shape_mut(other).unwrap().bold = true;
            p.end_char_shape = Some(other);
        } else if case == 9 {
            p.end_char_shape = Some(other);
            s.char_shape_mut(other).unwrap().rel_sz = 99;
        } else if case == 10 {
            p.end_char_shape = Some(other);
            s.char_shape_mut(other).unwrap().height = HwpUnit::new(1200).unwrap();
        } else {
            s.char_shape_mut(other).unwrap().height = HwpUnit::new(1200).unwrap();
            p.runs.push(Run::text("", other));
        }
        assert_eq!(
            values(&encode(d, &s).bytes),
            [if [0, 5, 6, 7, 8, 10, 11].contains(&case) { 87 } else { 100 }],
            "case {case}"
        );
    }
}
// 이것을 실패시키는 것: 상태를 JSON으로 복원하거나 프로필로 추정, 낡은 배수를 현재 값에 덮어쓰기.
#[test]
fn word_line_spacing_json_profile_and_mutation_lifetime() {
    let (d, s) = fixture("Cambria", 1100, 100., "ASCII");
    let json = serde_json::to_value(&s).unwrap();
    assert!(json.get("imported_percentages").is_none());
    let restored: HwpxStyleStore = serde_json::from_value(json.clone()).unwrap();
    assert_ne!(s, restored);
    assert_eq!(serde_json::to_value(&restored).unwrap(), json);
    assert_eq!(values(&encode(d.clone(), &restored).bytes), [100]);
    let mut fake = json;
    fake["imported_percentages"] = serde_json::json!({"20":100});
    assert_eq!(restored, serde_json::from_value::<HwpxStyleStore>(fake).unwrap());
    let mut hancom = d.clone();
    hancom.set_layout_profile(LayoutProfile::Hancom);
    assert_eq!(values(&encode(hancom, &s).bytes), [100]);
    let mut changed = s.clone();
    changed.para_shape_mut(d.sections()[0].paragraphs[0].para_shape_id).unwrap().line_spacing = 160;
    assert_eq!(values(&encode(d.clone(), &changed).bytes), [160]);
    for kind in [LineSpacingType::Fixed, LineSpacingType::AtLeast] {
        let mut changed = s.clone();
        changed
            .para_shape_mut(d.sections()[0].paragraphs[0].para_shape_id)
            .unwrap()
            .line_spacing_type = kind;
        let out = encode(d.clone(), &changed);
        let decoded = hwpforge_smithy_hwpx::HwpxDecoder::decode(&out.bytes).unwrap();
        let para = &decoded.document.sections()[0].paragraphs[0];
        let shape = decoded.style_store.para_shape(para.para_shape_id).unwrap();
        assert_eq!(shape.line_spacing_type, kind);
        assert_eq!(shape.line_spacing, 100);
    }
    let original = s.clone();
    let doc = d.validate().unwrap();
    let first = encode_valid(&doc, &s, EncodeOptions::default());
    let second = encode_valid(&doc, &s, EncodeOptions::default());
    assert_eq!(first.bytes, second.bytes);
    assert_eq!(s, original);
    assert_eq!(values(&first.bytes), [87]);
}
// 이것을 실패시키는 것: 공유 paraPr 직접 변경, 키 재사용 누락, 본문/중첩 칸 참조 교체 누락,
// LATIN 혼합 무시, candidate의 선행 블록 표 허용 제거.
#[test]
fn word_line_spacing_shared_definitions_and_table_cells() {
    use hwpforge_core::{Table, TableCell, TableRow};
    use hwpforge_foundation::FontIndex;
    let (mut d, mut s) = fixture("Cambria", 1100, 100., "ASCII");
    let original = s.clone();
    let p = d.sections()[0].paragraphs[0].clone();
    let id = p.runs[0].char_shape_id;
    let mut calibri = s.char_shape(id).unwrap().clone();
    s.push_font(hwpforge_smithy_hwpx::HwpxFont::new(2, "Calibri", "LATIN"));
    calibri.font_ref.latin = FontIndex::new(2);
    let calibri = s.push_char_shape(calibri);
    let mut korean = p.clone();
    korean.runs[0] = Run::text("한글", id);
    let mut latin = p.clone();
    latin.runs[0] = Run::text("Latin", calibri);
    let mut mixed = p.clone();
    mixed.runs.push(Run::text("different", calibri));
    let mut other = p.clone();
    let mut c = s.char_shape(id).unwrap().clone();
    c.font_ref.latin = FontIndex::new(0);
    c.font_ref.hangul = FontIndex::new(1);
    let other_id = s.push_char_shape(c);
    other.runs[0] = Run::text("wrong slot", other_id);
    let inner = Table::new(vec![TableRow::new(vec![TableCell::new(
        vec![p.clone(), latin.clone()],
        HwpUnit::new(10000).unwrap(),
    )])]);
    let host =
        Paragraph::with_runs(vec![Run::table(inner, id), Run::text("host", id)], p.para_shape_id);
    d.sections_mut()[0].paragraphs = vec![korean, p.clone(), p.clone(), latin, mixed, other, host];
    let mut only_cells = d.clone();
    only_cells.sections_mut()[0].paragraphs =
        vec![only_cells.sections()[0].paragraphs.last().unwrap().clone()];
    assert_eq!(values(&encode(only_cells, &s).bytes), [87, 87, 85]);
    let out = encode(d, &s);
    // 이것을 실패시키는 것: 폭 제한 Cambria/Calibri 혼합 후보를 생략.
    assert_eq!(values(&out.bytes), [100, 87, 87, 85, 85, 100, 87, 87, 85]);
    let h = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
    assert_eq!(h.descendants("hh:paraPr").len(), s.para_shape_count() + 2);
    assert_eq!(
        s.para_shape(p.para_shape_id).unwrap(),
        original.para_shape(p.para_shape_id).unwrap()
    );
    let section = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
    let ps = section.descendants("hp:p");
    assert_eq!(ps[1].attr("paraPrIDRef"), ps[2].attr("paraPrIDRef"));
}
// 이것을 실패시키는 것: 캐시 요청 검사/전체 억제/문단별 경고 누락, 잘못된 경로/중복 경고/폐기 표지 방출.
#[test]
fn word_line_spacing_cache_suppression_uses_emission_paths() {
    use hwpforge_core::{
        layout::{LayoutCache, LineSeg},
        Table, TableCell, TableRow,
    };
    use hwpforge_smithy_hwpx::{EncodeWarning, ParagraphPath, PathSeg};
    for case in [0, 1, 2, 3, 4, 5, 7] {
        let (mut d, s) = fixture("Cambria", 1100, 100., "ASCII");
        let mut p = d.sections()[0].paragraphs[0].clone();
        let mut seg = LineSeg::default();
        seg.vertsize = 1000;
        seg.textheight = 1000;
        seg.baseline = 850;
        seg.horzsize = 10000;
        p.layout_cache = Some(LayoutCache::new(vec![seg]));
        let mut korean = p.clone();
        korean.runs[0].content = hwpforge_core::RunContent::Text("한글".into());
        let mut no_cache = p.clone();
        no_cache.layout_cache = None;
        if case == 1 {
            p.layout_cache = None;
        }
        if case == 2 {
            p.layout_cache = None;
            korean.layout_cache = None;
        }
        if case == 4 {
            p.runs[0].content = hwpforge_core::RunContent::Text("한글".into());
            no_cache.runs[0].content = hwpforge_core::RunContent::Text("한글".into());
        }
        if case == 5 {
            p.layout_cache.as_mut().unwrap().lines[0].textpos = 999;
        }
        d.sections_mut()[0].paragraphs = vec![p.clone(), korean, no_cache];
        if case == 7 {
            let t = Table::new(vec![TableRow::new(vec![TableCell::new(
                vec![p.clone()],
                HwpUnit::new(10000).unwrap(),
            )])]);
            d.sections_mut()[0].paragraphs.push(Paragraph::with_runs(
                vec![Run::table(t, p.runs[0].char_shape_id)],
                p.para_shape_id,
            ));
        }
        let options = EncodeOptions::default().with_emit_layout_cache(case != 3);
        let out = encode_valid(&d.validate().unwrap(), &s, options);
        let tree = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
        let warnings: Vec<_> = out
            .warnings
            .iter()
            .filter_map(|w| {
                if let EncodeWarning::LayoutCacheDropped { path, reason } = w {
                    Some((path, reason))
                } else {
                    None
                }
            })
            .collect();
        if case == 4 {
            assert_eq!(tree.descendants("hp:linesegarray").len(), 2);
            assert!(warnings.is_empty());
            continue;
        }
        assert!(tree.descendants("hp:linesegarray").is_empty());
        let mut expected = vec![
            ParagraphPath(vec![PathSeg::Section(0), PathSeg::BodyParagraph(0)]),
            ParagraphPath(vec![PathSeg::Section(0), PathSeg::BodyParagraph(1)]),
        ];
        if case == 1 {
            expected.remove(0);
        }
        if case == 2 || case == 3 {
            expected.clear();
        }
        if case == 7 {
            expected.push(ParagraphPath(vec![
                PathSeg::Section(0),
                PathSeg::BodyParagraph(3),
                PathSeg::Run(0),
                PathSeg::TableCell { row: 0, cell: 0 },
                PathSeg::NestedParagraph(0),
            ]));
        }
        assert_eq!(
            warnings.iter().map(|(p, _)| (*p).clone()).collect::<Vec<_>>(),
            expected,
            "{case}"
        );
        for (_, reason) in warnings {
            assert_eq!(reason, "Layout cache omitted because imported line spacing was projected");
        }
    }
}
// 이것을 실패시키는 것: 머리말/꼬리말/각주/미주/글상자/캡션/바탕쪽에서 본문 키를 사용하거나 그 안 표를 보정.
#[test]
fn word_line_spacing_excluded_containers_keep_original_references() {
    use hwpforge_core::{
        caption::{Caption, CaptionSide},
        section::{HeaderFooter, MasterPage},
        Control, Table, TableCell, TableRow,
    };
    use hwpforge_foundation::{ApplyPageType, VerticalAlign};
    let (mut d, s) = fixture("Cambria", 1100, 100., "ASCII");
    let p = d.sections()[0].paragraphs[0].clone();
    let id = p.runs[0].char_shape_id;
    let t = Table::new(vec![TableRow::new(vec![TableCell::new(
        vec![p.clone()],
        HwpUnit::new(10000).unwrap(),
    )])]);
    let host = Paragraph::with_runs(vec![Run::table(t.clone(), id)], p.para_shape_id);
    let section = &mut d.sections_mut()[0];
    section.headers.push(HeaderFooter::new(vec![p.clone(), host.clone()], ApplyPageType::Both));
    section.footers.push(HeaderFooter::new(vec![p.clone()], ApplyPageType::Both));
    section.master_pages = Some(vec![MasterPage::new(ApplyPageType::Both, vec![p.clone()])]);
    for control in [
        Control::Footnote { inst_id: None, paragraphs: vec![p.clone()] },
        Control::Endnote { inst_id: None, paragraphs: vec![p.clone()] },
        Control::TextBox {
            frame: hwpforge_core::ObjectFrame::new(),
            text_margin: None,
            paragraphs: vec![p.clone()],
            width: HwpUnit::new(10000).unwrap(),
            height: HwpUnit::new(5000).unwrap(),
            placement: None,
            caption: None,
            style: None,
            text_vertical_align: VerticalAlign::Top,
        },
    ] {
        section
            .paragraphs
            .push(Paragraph::with_runs(vec![Run::control(control, id)], p.para_shape_id));
    }
    let mut table = t;
    table.caption = Some(Caption::new(vec![p.clone()], CaptionSide::Bottom));
    section.paragraphs.push(Paragraph::with_runs(vec![Run::table(table, id)], p.para_shape_id));
    let out = encode(d, &s);
    let tree = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
    let original = p.para_shape_id.get().to_string();
    for container in
        ["hp:header", "hp:footer", "hp:footNote", "hp:endNote", "hp:drawText", "hp:caption"]
    {
        let containers = tree.descendants(container);
        assert!(!containers.is_empty(), "{container}");
        for c in containers {
            for p in c.descendants("hp:p") {
                assert_eq!(p.attr("paraPrIDRef"), Some(original.as_str()), "{container}");
            }
        }
    }
    let master = xml::Element::parse(&package::part(&out.bytes, "Contents/masterpage0.xml"));
    for p in master.descendants("hp:p") {
        assert_eq!(p.attr("paraPrIDRef"), Some(original.as_str()));
    }
}
// 이것을 실패시키는 것: 목록/별칭 family 제외 제거, 끝 family 검사 누락, 색 차이를 높이 차이로 취급.
#[test]
fn word_line_spacing_lists_families_and_end_colors() {
    use hwpforge_foundation::{Color, FontIndex, HeadingType};
    for family in ["Arial", "Cambria Math", "cambria", "Calibri Light", "맑은 고딕"] {
        let (d, s) = fixture(family, 1100, 100., "ASCII");
        assert_eq!(values(&encode(d, &s).bytes), [100]);
    }
    for case in 0..5 {
        let (mut d, mut s) = fixture("Cambria", 1100, 100., "ASCII");
        let p = &mut d.sections_mut()[0].paragraphs[0];
        let mut c = s.char_shape(p.runs[0].char_shape_id).unwrap().clone();
        if case == 0 {
            c.font_ref.latin = FontIndex::new(0);
        } else {
            c.text_color = Color::from_rgb(255, 0, 0);
        }
        p.end_char_shape = Some(s.push_char_shape(c));
        if case >= 2 {
            s.para_shape_mut(p.para_shape_id).unwrap().heading_id_ref = 1;
            s.para_shape_mut(p.para_shape_id).unwrap().heading_type =
                if case == 2 { HeadingType::Outline } else { HeadingType::Number };
        }
        if case == 4 {
            s.para_shape_mut(p.para_shape_id).unwrap().heading_id_ref = 1;
        }
        assert_eq!(values(&encode(d, &s).bytes), [if case == 1 { 87 } else { 100 }], "{case}");
    }
}

// 이것을 실패시키는 것: 비텍스트 필드를 건너뛰고 옆 ASCII만으로 후보 판정.
#[test]
fn word_line_spacing_mixed_field_is_not_text_only() {
    let (mut d, s) = fixture("Cambria", 1100, 100., "ASCII");
    let p = &mut d.sections_mut()[0].paragraphs[0];
    p.runs.push(Run::control(hwpforge_core::Control::field("value"), p.runs[0].char_shape_id));
    assert_eq!(values(&encode(d, &s).bytes), [100]);
}

fn assert_latin(bytes: &[u8], text: &str, family: &str) {
    let h = xml::Element::parse(&package::part(bytes, "Contents/header.xml"));
    let s = xml::Element::parse(&package::part(bytes, "Contents/section0.xml"));
    let run = s
        .descendants("hp:run")
        .into_iter()
        .find(|r| r.descendants("hp:t").iter().any(|t| t.text == text))
        .unwrap();
    let c = h
        .descendants("hh:charPr")
        .into_iter()
        .find(|c| c.attr("id") == run.attr("charPrIDRef"))
        .unwrap()
        .child("hh:fontRef");
    for (slot, lang, expected) in [("latin", "LATIN", family), ("hangul", "HANGUL", "맑은 고딕")]
    {
        let group = h
            .descendants("hh:fontface")
            .into_iter()
            .find(|f| f.attr("lang") == Some(lang))
            .unwrap();
        let face = group.children.iter().find(|f| f.attr("id") == c.attr(slot)).unwrap();
        assert_eq!(face.attr("face"), Some(expected));
    }
}
fn paragraph_count(bytes: &[u8]) -> usize {
    xml::Element::parse(&package::part(bytes, "Contents/header.xml")).descendants("hh:paraPr").len()
}
fn table_fixture(family: &str, text: &str) -> Vec<u8> {
    use hwpforge_core::{Table, TableCell, TableRow};
    let (mut d, s) = fixture(family, 1100, 100., text);
    let p = d.sections()[0].paragraphs[0].clone();
    let id = p.runs[0].char_shape_id;
    let table = Table::new(vec![TableRow::new(vec![TableCell::new(
        vec![p.clone()],
        HwpUnit::new(10000).unwrap(),
    )])]);
    d.sections_mut()[0].paragraphs =
        vec![Paragraph::with_runs(vec![Run::table(table, id)], p.para_shape_id)];
    encode(d, &s).bytes
}
// 이것을 실패시키는 것: 디코드/JSON에서 원래 배수 재생성, 숫자87/85 재보정, 매번 파생 정의 추가.
#[test]
fn projected_spacing_edits_reencoding_and_json_keep_output_percentages() {
    use hwpforge_smithy_hwpx::HwpxDecoder;
    for (family, expected) in [("Cambria", 87), ("Calibri", 85)] {
        let mut bytes = table_fixture(family, "ASCII");
        let count = paragraph_count(&bytes);
        for _ in 0..2 {
            let decoded = HwpxDecoder::decode(&bytes).unwrap();
            let store: HwpxStyleStore =
                serde_json::from_value(serde_json::to_value(&decoded.style_store).unwrap())
                    .unwrap();
            assert_eq!(store, decoded.style_store);
            bytes = HwpxEncoder::encode(
                &decoded.document.validate().unwrap(),
                &store,
                &decoded.image_store,
            )
            .unwrap();
            assert_eq!(values(&bytes), [100, expected]);
            assert_eq!(paragraph_count(&bytes), count);
            assert_latin(&bytes, "ASCII", family);
        }
    }
}
// 이것을 실패시키는 것: set-cell/patch에서 문자에 따른 보정 또는 역보정, LATIN 참조 소실.
#[test]
fn projected_spacing_edits_cell_and_patch_preserve_spacing_and_latin_fonts() {
    use hwpforge_core::{table::grid::GridCoord, RunContent};
    use hwpforge_smithy_hwpx::{
        cell_edit::{CellSpec, CellTarget, HwpxCellEditor},
        HwpxDecoder, HwpxPatcher,
    };
    for (family, source, replacement, expected) in [
        ("Cambria", "날짜", "2026-11-18", 100),
        ("Cambria", "ASCII", "한글", 87),
        ("Calibri", "ASCII", "한글", 85),
        ("Cambria", "ASCII", "2026-11-18", 87),
    ] {
        let base = table_fixture(family, source);
        let count = paragraph_count(&base);
        let set = HwpxCellEditor::set_cells(
            &base,
            &[CellSpec {
                table: 0,
                target: CellTarget::At(GridCoord::new(0, 0)),
                text: replacement.into(),
            }],
        )
        .unwrap()
        .bytes;
        let decoded = HwpxDecoder::decode(&base).unwrap();
        let mut section = decoded.document.sections()[0].clone();
        let preservation = HwpxPatcher::export_section_preservation(&base, 0, &section).unwrap();
        let RunContent::Table(table) = &mut section.paragraphs[0].runs[0].content else {
            panic!("table")
        };
        table.rows[0].cells[0].paragraphs[0].runs[0].content = RunContent::Text(replacement.into());
        let patched = HwpxPatcher::patch_section_preserving(
            &base,
            0,
            &section,
            Some(&decoded.style_store),
            Some(&preservation),
        )
        .unwrap();
        for output in [set, patched] {
            assert_eq!(values(&output), [100, expected]);
            assert_eq!(paragraph_count(&output), count);
            assert_latin(&output, replacement, family);
        }
    }
}
// 이것을 실패시키는 것: 빈 칸 최초 보정 생략, 누름틀 fill/stamper 출력에서 간격 재보정 또는 한글 입력의 LATIN family 제거.
#[test]
fn projected_spacing_edits_fill_and_stamper_keep_dates_and_projected_values() {
    use hwpforge_core::table::grid::GridCoord;
    use hwpforge_smithy_hwpx::{
        cell_edit::{CellSpec, CellTarget, HwpxCellEditor},
        stamp::{CellStampAction, CellStampSpec, HwpxStamper, StampRequestV2},
        HwpxFiller,
    };
    use std::collections::BTreeMap;
    // Cell stamping creates the Korean hint in its original mixed-script shape.
    let empty = table_fixture("Cambria", "");
    let plan = HwpxStamper::plan_bytes_v2(&empty).unwrap();
    let request = StampRequestV2 {
        schema_version: 2,
        source_sha256: plan.source_sha256,
        text: vec![],
        cells: vec![CellStampSpec {
            table: 0,
            at: GridCoord::new(0, 0),
            label: None,
            action: CellStampAction::Field { name: "date".into(), hint: "날짜".into() },
        }],
    };
    let stamped = HwpxStamper::stamp_v2(&empty, &request).unwrap().bytes;
    assert_latin(&stamped, "날짜", "Cambria");
    assert_eq!(values(&stamped), [100, 87]);
    let filled =
        HwpxFiller::fill(&stamped, &BTreeMap::from([("date".into(), "2026-11-18".into())]))
            .unwrap()
            .bytes;
    assert_eq!(values(&filled), [100, 87]);
    assert_eq!(paragraph_count(&filled), paragraph_count(&empty));
    assert_latin(&filled, "2026-11-18", "Cambria");
    for (family, expected) in [("Cambria", 87), ("Calibri", 85)] {
        let base = table_fixture(family, "ASCII");
        let blank = HwpxCellEditor::set_cells(
            &base,
            &[CellSpec {
                table: 0,
                target: CellTarget::At(GridCoord::new(0, 0)),
                text: String::new(),
            }],
        )
        .unwrap()
        .bytes;
        let plan = HwpxStamper::plan_bytes_v2(&blank).unwrap();
        let request = StampRequestV2 {
            schema_version: 2,
            source_sha256: plan.source_sha256,
            text: vec![],
            cells: vec![CellStampSpec {
                table: 0,
                at: GridCoord::new(0, 0),
                label: None,
                action: CellStampAction::Field { name: "date".into(), hint: "날짜".into() },
            }],
        };
        let field_base = HwpxStamper::stamp_v2(&blank, &request).unwrap().bytes;
        assert_eq!(values(&field_base), [100, expected]);
        assert_eq!(paragraph_count(&field_base), paragraph_count(&base));
        assert_latin(&field_base, "날짜", family);
        let out =
            HwpxFiller::fill(&field_base, &BTreeMap::from([("date".into(), "2026-11-18".into())]))
                .unwrap()
                .bytes;
        assert_eq!(values(&out), [100, expected]);
        assert_eq!(paragraph_count(&out), paragraph_count(&base));
        assert_latin(&out, "2026-11-18", family);
    }
}

// 이것을 실패시키는 것: 출력 끝 대신 원본 mark로 자격 검사, 작은/face 차이를 다시 제외, mark 검사 삭제.
#[test]
fn emitted_marks_determine_percentage_spacing_without_losing_retained_marks() {
    for (family, percent, expected) in
        [("Cambria", 100., 87), ("Calibri", 100., 85), ("Cambria", 108., 94), ("Calibri", 108., 91)]
    {
        for (size, bold, italic, replaced) in [
            (2000, false, false, true),
            (1100, true, false, false),
            (1100, false, true, false),
            (1100, true, true, false),
            (900, false, false, false),
        ] {
            let (mut d, mut s) = fixture(family, 1100, percent, "A");
            let p = &mut d.sections_mut()[0].paragraphs[0];
            let mut c = s.char_shape(p.runs[0].char_shape_id).unwrap().clone();
            c.height = HwpUnit::new(size).unwrap();
            c.bold = bold;
            c.italic = italic;
            p.end_char_shape = Some(s.push_char_shape(c));
            let original = p.end_char_shape;
            let o = encode(d, &s);
            assert_eq!(values(&o.bytes), [expected]);
            assert_eq!(
                o.warnings.iter().filter(|w| w.code() == "PARAGRAPH_END_MARK_REPLACED").count(),
                usize::from(replaced)
            );
            let t = xml::Element::parse(&package::part(&o.bytes, "Contents/section0.xml"));
            let p = t.descendants("hp:p")[0];
            let last = p.children.iter().rev().find(|r| r.name == "hp:run").unwrap();
            if !replaced {
                assert_eq!(last.attr("charPrIDRef").unwrap(), original.unwrap().get().to_string());
            }
        }
    }
}

// 이것을 실패시키는 것: 번호/글머리표/개요 끝 표시를 치환하거나 새 경고에 셈, 번호 없는 대조군까지 제외.
#[test]
fn list_marks_retain_oversized_end_runs_without_spacing_projection() {
    use hwpforge_foundation::HeadingType;
    for kind in [HeadingType::Number, HeadingType::Bullet, HeadingType::Outline, HeadingType::None]
    {
        let (mut d, mut s) = fixture("Cambria", 1100, 100., "ASCII");
        let p = &mut d.sections_mut()[0].paragraphs[0];
        let body_id = p.runs[0].char_shape_id;
        let mut mark = s.char_shape(body_id).unwrap().clone();
        mark.height = HwpUnit::new(2000).unwrap();
        let id = s.push_char_shape(mark);
        p.end_char_shape = Some(id);
        s.para_shape_mut(p.para_shape_id).unwrap().heading_type = kind;
        let out = encode(d, &s);
        let listed = kind != HeadingType::None;
        assert_eq!(values(&out.bytes), [if listed { 100 } else { 87 }], "{kind:?}");
        let t = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
        let last =
            t.descendants("hp:p")[0].children.iter().rev().find(|r| r.name == "hp:run").unwrap();
        assert_eq!(
            last.attr("charPrIDRef"),
            Some(if listed { id.get().to_string() } else { body_id.get().to_string() }.as_str()),
            "{kind:?}"
        );
        assert_eq!(
            out.warnings.iter().filter(|w| w.code() == "PARAGRAPH_END_MARK_REPLACED").count(),
            usize::from(!listed),
            "{kind:?}"
        );
        let h = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
        let id = t.descendants("hp:p")[0].attr("paraPrIDRef").unwrap();
        let heading = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|p| p.attr("id") == Some(id))
            .unwrap()
            .descendants("hh:heading")[0];
        assert_eq!(heading.attr("type"), Some(kind.to_hwpx_str()));
    }
}

// 이것을 실패시키는 것: 작은 끝 표시의 전 언어 글꼴/보수 배치 비교 누락, 큰 원본 표시 허용,
// 마지막 비빈 본문 대신 첫 본문 또는 모든 본문과 비교.
#[test]
fn retained_smaller_marks_require_all_fonts_and_conservative_geometry() {
    use hwpforge_foundation::*;
    use hwpforge_smithy_hwpx::HwpxCharShape;
    type Change = fn(&mut HwpxCharShape);
    let cases: &[(&str, Change)] = &[
        ("same", |_| {}),
        ("hangul", |c| c.font_ref.hangul = FontIndex::new(0)),
        ("latin", |c| c.font_ref.latin = FontIndex::new(0)),
        ("latin_alias", |c| c.font_ref.latin = FontIndex::new(2)),
        ("hanja", |c| c.font_ref.hanja = FontIndex::new(0)),
        ("japanese", |c| c.font_ref.japanese = FontIndex::new(0)),
        ("other", |c| c.font_ref.other = FontIndex::new(0)),
        ("symbol", |c| c.font_ref.symbol = FontIndex::new(0)),
        ("user", |c| c.font_ref.user = FontIndex::new(0)),
        ("vertical", |c| c.vertical_position = VerticalPosition::Superscript),
        ("relative", |c| c.rel_sz = 99),
        ("offset", |c| c.char_offset = 1),
        ("outline", |c| c.outline_type = OutlineType::Solid),
        ("shadow", |c| c.shadow = CharShadow::new(ShadowType::Drop)),
        ("emboss", |c| c.emboss_type = EmbossType::Emboss),
        ("engrave", |c| c.engrave_type = EngraveType::Engrave),
        ("emphasis", |c| c.emphasis = EmphasisType::DotAbove),
        ("ratio", |c| c.ratio = 101),
        ("spacing", |c| c.spacing = 1),
        ("kerning", |c| c.use_kerning = !c.use_kerning),
        ("font_space", |c| c.use_font_space = !c.use_font_space),
        ("border", |c| c.border_fill_id = Some(3)),
        ("large", |c| {
            c.height = HwpUnit::new(2000).unwrap();
            c.text_color = Color::RED;
        }),
    ];
    for (name, change) in cases {
        for change_body in [false, true] {
            let (mut d, mut s) =
                fixture("Cambria", 1100, 100., if *name == "large" { "ASCII " } else { "ASCII" });
            s.push_font(hwpforge_smithy_hwpx::HwpxFont::new(2, "Cambria", "LATIN"));
            let p = &mut d.sections_mut()[0].paragraphs[0];
            let body_id = p.runs[0].char_shape_id;
            // All seven slots start at Cambria, distinct from the alternate face.
            let fonts = &mut s.char_shape_mut(body_id).unwrap().font_ref;
            for slot in [
                &mut fonts.hangul,
                &mut fonts.latin,
                &mut fonts.hanja,
                &mut fonts.japanese,
                &mut fonts.other,
                &mut fonts.symbol,
                &mut fonts.user,
            ] {
                *slot = FontIndex::new(1);
            }
            let mut mark = s.char_shape(body_id).unwrap().clone();
            mark.height = HwpUnit::new(900).unwrap();
            if change_body {
                let mut body = s.char_shape(body_id).unwrap().clone();
                change(&mut body);
                p.runs[0].char_shape_id = s.push_char_shape(body);
                p.runs.push(Run::text("second", body_id));
            } else {
                change(&mut mark);
            }
            let mark_id = s.push_char_shape(mark);
            p.end_char_shape = Some(mark_id);
            let out = encode(d, &s);
            let eligible = *name == "same"
                || (change_body
                    && !matches!(*name, "latin" | "vertical" | "relative" | "offset" | "large"));
            assert_eq!(
                values(&out.bytes),
                [if eligible { 87 } else { 100 }],
                "{name}/{change_body}"
            );
            let t = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
            let last = t.descendants("hp:p")[0]
                .children
                .iter()
                .rev()
                .find(|r| r.name == "hp:run")
                .unwrap();
            assert_eq!(last.attr("charPrIDRef").unwrap(), mark_id.get().to_string());
            assert_eq!(
                out.warnings.iter().filter(|w| w.code() == "PARAGRAPH_END_MARK_REPLACED").count(),
                0
            );
        }
    }
}

// 이것을 실패시키는 것: 같은 크기 끝 표시에 전 언어 글꼴/보수 배치 비교를 요구하거나 Latin family 검사를 삭제.
#[test]
fn equal_size_marks_keep_latin_spacing_eligibility() {
    use hwpforge_foundation::FontIndex;
    for change in ["hangul", "spacing", "latin"] {
        let (mut d, mut s) = fixture("Cambria", 1100, 100., "ASCII");
        s.push_font(hwpforge_smithy_hwpx::HwpxFont::new(2, "Calibri", "LATIN"));
        let p = &mut d.sections_mut()[0].paragraphs[0];
        let mut mark = s.char_shape(p.runs[0].char_shape_id).unwrap().clone();
        match change {
            "hangul" => mark.font_ref.hangul = FontIndex::new(1),
            "spacing" => mark.spacing = 1,
            "latin" => mark.font_ref.latin = FontIndex::new(2),
            _ => unreachable!(),
        }
        let mark_id = s.push_char_shape(mark);
        p.end_char_shape = Some(mark_id);
        let out = encode(d, &s);
        // round(100 * 2401 / 2754) = 87, independently of unused font slots or spacing.
        assert_eq!(values(&out.bytes), [if change == "latin" { 100 } else { 87 }], "{change}");
        let t = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
        let last =
            t.descendants("hp:p")[0].children.iter().rev().find(|r| r.name == "hp:run").unwrap();
        assert_eq!(last.attr("charPrIDRef").unwrap(), mark_id.get().to_string());
        assert!(!out.warnings.iter().any(|w| w.code() == "PARAGRAPH_END_MARK_REPLACED"));
    }
}

// 이것을 실패시키는 것: 본문 내부의 한글 칸/자간 차이로 끝 표시가 있는 문단만 자격에서 제외,
// 작은 끝 표시를 첫 본문이나 빈 마지막 run과 비교, 큰 표시 치환 뒤 원본 표시로 자격 검사.
#[test]
fn mixed_body_geometry_keeps_spacing_with_absent_retained_and_replaced_marks() {
    use hwpforge_foundation::FontIndex;
    for change_font in [true, false] {
        for mark_height in [None, Some(1100), Some(900), Some(2000)] {
            let (mut d, mut s) = fixture("Cambria", 1100, 100., "first");
            let p = &mut d.sections_mut()[0].paragraphs[0];
            let first_id = p.runs[0].char_shape_id;
            let mut body = s.char_shape(first_id).unwrap().clone();
            if change_font {
                body.font_ref.hangul = FontIndex::new(1);
            } else {
                body.spacing = 1;
            }
            let body_id = s.push_char_shape(body.clone());
            p.runs.push(Run::text("second", body_id));
            p.runs.push(Run::text("", first_id));
            let mark_id = mark_height.map(|height| {
                body.height = HwpUnit::new(height).unwrap();
                s.push_char_shape(body)
            });
            p.end_char_shape = mark_id;
            let out = encode(d, &s);
            // Both body runs are Cambria 11pt: round(100 * 2401 / 2754) = 87.
            assert_eq!(values(&out.bytes), [87], "{change_font}/{mark_height:?}");
            let replaced = mark_height == Some(2000);
            assert_eq!(
                out.warnings.iter().filter(|w| w.code() == "PARAGRAPH_END_MARK_REPLACED").count(),
                usize::from(replaced)
            );
            let t = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
            let last = t.descendants("hp:p")[0]
                .children
                .iter()
                .rev()
                .find(|r| r.name == "hp:run")
                .unwrap();
            let expected = if replaced { body_id } else { mark_id.unwrap_or(first_id) };
            assert_eq!(last.attr("charPrIDRef").unwrap(), expected.get().to_string());
        }
    }
}

fn supplier_shape(
    store: &mut HwpxStyleStore,
    body: CharShapeIndex,
    family: &str,
    height: i32,
) -> CharShapeIndex {
    let mut shape = store.char_shape(body).unwrap().clone();
    let existing =
        store.iter_fonts().filter(|f| f.lang == "LATIN").position(|f| f.face_name == family);
    let family_index = existing.unwrap_or_else(|| {
        let index = store.iter_fonts().filter(|f| f.lang == "LATIN").count();
        store.push_font(hwpforge_smithy_hwpx::HwpxFont::new(index as u32, family, "LATIN"));
        index
    });
    shape.font_ref.latin = hwpforge_foundation::FontIndex::new(family_index);
    shape.height = HwpUnit::new(height).unwrap();
    store.push_char_shape(shape)
}

// 이것을 실패시키는 것: 글자 없는 문단 조기 탈락 복구, 끝 표시 대신 첫 run 글꼴 선택.
#[test]
fn empty_paragraphs_use_end_supplier_face() {
    for (family, percent, expected) in [
        ("Cambria", 100., 87),
        ("Calibri", 100., 85),
        ("Cambria", 115., 100),
        ("Calibri", 115., 97),
        ("Cambria", 259. / 240. * 100., 94),
        ("Calibri", 259. / 240. * 100., 91),
        ("Cambria", 150., 131),
        ("Calibri", 150., 127),
    ] {
        for explicit in [false, true] {
            let (mut d, mut s) = fixture(family, 1100, percent, "");
            let p = &mut d.sections_mut()[0].paragraphs[0];
            let body = p.runs[0].char_shape_id;
            if explicit {
                p.end_char_shape = Some(supplier_shape(&mut s, body, family, 2000));
                s.char_shape_mut(body).unwrap().font_ref.latin =
                    hwpforge_foundation::FontIndex::new(0);
            }
            assert_eq!(values(&encode(d, &s).bytes), [expected], "{family}/{percent}/{explicit}");
        }
    }
}

// 이것을 실패시키는 것: 빈 run을 글자로 셈, 끝 표시보다 첫 run을 공급자로 선택.
#[test]
fn empty_run_before_mark_does_not_decide_face() {
    for (run, mark, expected) in [
        ("맑은 고딕", Some("Cambria"), 87),
        ("Cambria", Some("맑은 고딕"), 100),
        ("맑은 고딕", None, 100),
    ] {
        let (mut d, mut s) = fixture(run, 1100, 100., "");
        let p = &mut d.sections_mut()[0].paragraphs[0];
        p.end_char_shape =
            mark.map(|family| supplier_shape(&mut s, p.runs[0].char_shape_id, family, 1100));
        assert_eq!(values(&encode(d, &s).bytes), [expected]);
    }
}

// 이것을 실패시키는 것: 빈 마지막 줄에 크기/호환 조건 적용, 공급자 글꼴 비교나 text_shape 검사 생략.
#[test]
fn trailing_empty_line_accepts_same_face_mark_of_any_size() {
    for (family, expected) in [("Cambria", 87), ("Calibri", 85)] {
        for height in [900, 1100, 2000] {
            for change in ["same", "family", "vertical", "relative", "offset", "geometry"] {
                let (mut d, mut s) = fixture(family, 1100, 100., "A\n");
                let p = &mut d.sections_mut()[0].paragraphs[0];
                let mark = supplier_shape(&mut s, p.runs[0].char_shape_id, family, height);
                let other = supplier_shape(
                    &mut s,
                    p.runs[0].char_shape_id,
                    if family == "Cambria" { "Calibri" } else { "Cambria" },
                    1100,
                );
                let other_font = s.char_shape(other).unwrap().font_ref.latin;
                let c = s.char_shape_mut(mark).unwrap();
                match change {
                    "family" => c.font_ref.latin = other_font,
                    "vertical" => c.vertical_position = VerticalPosition::Superscript,
                    "relative" => c.rel_sz = 99,
                    "offset" => c.char_offset = 1,
                    "geometry" => c.spacing = 1,
                    _ => {}
                }
                p.end_char_shape = Some(mark);
                let out = encode(d, &s);
                assert_eq!(
                    values(&out.bytes),
                    [if ["same", "geometry"].contains(&change) { expected } else { 100 }],
                    "{family}/{height}/{change}"
                );
                let tree = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
                let last = tree.descendants("hp:p")[0]
                    .children
                    .iter()
                    .rev()
                    .find(|r| r.name == "hp:run")
                    .unwrap();
                assert_eq!(last.attr("charPrIDRef").unwrap(), mark.get().to_string());
                assert!(!out.warnings.iter().any(|w| w.code() == "PARAGRAPH_END_MARK_REPLACED"));
            }
        }
    }
}

// 이것을 실패시키는 것: 마지막 줄 대신 문단 전체 개행으로 분기, 공백 마지막 줄을 빈 줄로 판단.
#[test]
fn populated_last_line_keeps_mark_limits() {
    for (text, expected) in [("A", 87), ("A ", 100), ("A\nB", 87), ("A\n ", 100)] {
        let (mut d, mut s) = fixture("Cambria", 1100, 100., text);
        let p = &mut d.sections_mut()[0].paragraphs[0];
        p.end_char_shape = Some(supplier_shape(&mut s, p.runs[0].char_shape_id, "Cambria", 2000));
        assert_eq!(values(&encode(d, &s).bytes), [expected], "{text:?}");
    }
}

// 이것을 실패시키는 것: 공백을 뺀 빈 줄이 있으면 탈락하는 조건 복구.
#[test]
fn inner_and_leading_empty_lines_are_corrected() {
    for (family, expected) in [("Cambria", 87), ("Calibri", 85)] {
        for text in ["\nA", "A\n\nB", "A\n  \nB", " "] {
            let (d, s) = fixture(family, 1100, 100., text);
            assert_eq!(values(&encode(d, &s).bytes), [expected], "{family}/{text:?}");
        }
    }
}

// 이것을 실패시키는 것: 빈 문단에서 목록/물리 간격/공급자 글꼴/비텍스트/비ASCII 제외를 건너뜀.
#[test]
fn empty_lines_keep_existing_exclusions() {
    use hwpforge_foundation::HeadingType;
    for heading in [HeadingType::Number, HeadingType::Bullet, HeadingType::Outline] {
        let (d, mut s) = fixture("Cambria", 1100, 100., "");
        s.push_bullet(hwpforge_core::BulletDef {
            id: 1,
            bullet_char: "•".into(),
            checked_char: None,
            use_image: false,
            para_head: hwpforge_core::ParaHead {
                start: 0,
                level: 1,
                num_format: hwpforge_foundation::NumberFormatType::Digit,
                text: String::new(),
                checkable: false,
            },
        });
        let id = d.sections()[0].paragraphs[0].para_shape_id;
        s.para_shape_mut(id).unwrap().heading_type = heading;
        s.para_shape_mut(id).unwrap().heading_id_ref = 1;
        assert_eq!(values(&encode(d, &s).bytes), [100]);
    }
    for kind in [LineSpacingType::AtLeast, LineSpacingType::Fixed] {
        let (d, mut s) = fixture("Cambria", 1100, 100., "");
        s.para_shape_mut(d.sections()[0].paragraphs[0].para_shape_id).unwrap().line_spacing_type =
            kind;
        let out = encode(d, &s);
        let decoded = hwpforge_smithy_hwpx::HwpxDecoder::decode(&out.bytes).unwrap();
        let shape = decoded
            .style_store
            .para_shape(decoded.document.sections()[0].paragraphs[0].para_shape_id)
            .unwrap();
        assert_eq!((shape.line_spacing_type, shape.line_spacing), (kind, 100));
    }
    for family in ["맑은 고딕", "Arial"] {
        let (mut d, mut s) = fixture("Cambria", 1100, 100., "");
        let p = &mut d.sections_mut()[0].paragraphs[0];
        p.end_char_shape = Some(supplier_shape(&mut s, p.runs[0].char_shape_id, family, 1100));
        assert_eq!(values(&encode(d, &s).bytes), [100]);
    }
    let (mut d, s) = fixture("Cambria", 1100, 100., "");
    let p = &mut d.sections_mut()[0].paragraphs[0];
    p.runs.push(Run::control(hwpforge_core::Control::field("value"), p.runs[0].char_shape_id));
    assert_eq!(values(&encode(d, &s).bytes), [100]);
    let (d, s) = fixture("Cambria", 1100, 100., "한글A\n");
    assert_eq!(values(&encode(d, &s).bytes), [100]);
    let (mut d, mut s) = fixture("Cambria", 1100, 100., "A\n");
    let p = &mut d.sections_mut()[0].paragraphs[0];
    let other = supplier_shape(&mut s, p.runs[0].char_shape_id, "Calibri", 1100);
    p.runs.push(Run::text("B\n", other));
    assert_eq!(values(&encode(d, &s).bytes), [100]);
    let (mut d, mut s) = fixture("Cambria", 1100, 100., "A\n");
    let p = &mut d.sections_mut()[0].paragraphs[0];
    let other = supplier_shape(&mut s, p.runs[0].char_shape_id, "Cambria", 2000);
    p.runs.push(Run::text("B\n", other));
    assert_eq!(values(&encode(d, &s).bytes), [100]);
}

// 이것을 실패시키는 것: 빈 run의 모양을 글자 자격에 포함하거나 빈 run 개수로 탈락.
#[test]
fn zero_length_runs_never_change_eligibility() {
    for count in [1, 3] {
        let (mut d, mut s) = fixture("Cambria", 1100, 100., "");
        let p = &mut d.sections_mut()[0].paragraphs[0];
        let body = p.runs[0].char_shape_id;
        let other = supplier_shape(&mut s, body, "Arial", 2000);
        p.end_char_shape = Some(body);
        p.runs = (0..count).map(|i| Run::text("", [other, body][i % 2])).collect();
        assert_eq!(values(&encode(d, &s).bytes), [87]);
    }
}

// 이것을 실패시키는 것: 빈 문단용 정의 분리, 준비만 빈 문단 제외, JSON 왕복 시 상태 유지, base 왕복 출력 보존 실패.
#[test]
fn widened_paragraphs_share_existing_derived_shape() {
    let (mut d, s) = fixture("Cambria", 1100, 100., "A");
    let p = d.sections()[0].paragraphs[0].clone();
    for text in ["", "A\n"] {
        let mut extra = p.clone();
        extra.runs[0].content = hwpforge_core::RunContent::Text(text.into());
        d.sections_mut()[0].paragraphs.push(extra);
    }
    let mut only_empty = d.clone();
    only_empty.sections_mut()[0].paragraphs = vec![d.sections()[0].paragraphs[1].clone()];
    assert_eq!(values(&encode(only_empty, &s).bytes), [87]);
    let before = s.clone();
    let doc = d.validate().unwrap();
    let out = encode_valid(&doc, &s, EncodeOptions::default());
    assert_eq!(values(&out.bytes), [87, 87, 87]);
    assert_eq!(paragraph_count(&out.bytes), s.para_shape_count() + 1);
    let section = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
    let refs: Vec<_> =
        section.descendants("hp:p").into_iter().map(|p| p.attr("paraPrIDRef")).collect();
    assert_eq!(refs, [refs[0]; 3]);
    assert_eq!(out.bytes, encode_valid(&doc, &s, EncodeOptions::default()).bytes);
    assert_eq!(s, before);
    let restored: HwpxStyleStore =
        serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
    assert_eq!(
        values(&encode_valid(&doc, &restored, EncodeOptions::default()).bytes),
        [100, 100, 100]
    );
    let decoded = hwpforge_smithy_hwpx::HwpxDecoder::decode(&out.bytes).unwrap();
    assert_eq!(values(&encode(decoded.document.clone(), &decoded.style_store).bytes), [87, 87, 87]);
    let base = HwpxEncoder::encode_with_base(
        &out.bytes,
        &decoded.document.validate().unwrap(),
        &decoded.style_store,
        &ImageStore::new(),
        EncodeOptions::default(),
    )
    .unwrap();
    assert_eq!(base.bytes, out.bytes);
}

// 이것을 실패시키는 것: 끝 표시 없는 공급자로 첫 run/마지막 비빈 run 선택, 공급자 크기 제한.
#[test]
fn end_supplier_is_the_last_run_when_no_mark() {
    for (first, last, expected) in [("Calibri", "Cambria", 87), ("Cambria", "Calibri", 85)] {
        let (mut d, mut s) = fixture(first, 1100, 100., "");
        let p = &mut d.sections_mut()[0].paragraphs[0];
        let other = supplier_shape(&mut s, p.runs[0].char_shape_id, last, 1100);
        p.runs.push(Run::text("", other));
        assert_eq!(values(&encode(d, &s).bytes), [expected]);
    }
    for (family, height, expected) in [("Calibri", 1100, 100), ("Cambria", 2000, 87)] {
        let (mut d, mut s) = fixture("Cambria", 1100, 100., "A\n");
        let p = &mut d.sections_mut()[0].paragraphs[0];
        let other = supplier_shape(&mut s, p.runs[0].char_shape_id, family, height);
        p.runs.push(Run::text("", other));
        assert_eq!(values(&encode(d, &s).bytes), [expected]);
    }
}

// 이것을 실패시키는 것: 제외 범위의 빈 문단 보정, 본문 칸 보정 누락, 보정 개수를 유지한 본문 문단과 표 호스트의 자리 교환.
#[test]
fn empty_paragraphs_in_cells_and_excluded_containers() {
    use hwpforge_core::{
        caption::{Caption, CaptionSide},
        section::{HeaderFooter, MasterPage},
        Control, Table, TableCell, TableRow,
    };
    use hwpforge_foundation::{ApplyPageType, VerticalAlign};
    let (mut d, s) = fixture("Cambria", 1100, 100., "");
    let p = d.sections()[0].paragraphs[0].clone();
    let id = p.runs[0].char_shape_id;
    let t = Table::new(vec![TableRow::new(vec![TableCell::new(
        vec![p.clone()],
        HwpUnit::new(10000).unwrap(),
    )])]);
    let host = Paragraph::with_runs(vec![Run::table(t.clone(), id)], p.para_shape_id);
    let section = &mut d.sections_mut()[0];
    section.headers.push(HeaderFooter::new(vec![p.clone(), host.clone()], ApplyPageType::Both));
    section.footers.push(HeaderFooter::new(vec![p.clone()], ApplyPageType::Both));
    section.master_pages = Some(vec![MasterPage::new(ApplyPageType::Both, vec![p.clone()])]);
    for control in [
        Control::Footnote { inst_id: None, paragraphs: vec![p.clone()] },
        Control::Endnote { inst_id: None, paragraphs: vec![p.clone()] },
        Control::TextBox {
            frame: hwpforge_core::ObjectFrame::new(),
            text_margin: None,
            paragraphs: vec![p.clone()],
            width: HwpUnit::new(10000).unwrap(),
            height: HwpUnit::new(5000).unwrap(),
            placement: None,
            caption: None,
            style: None,
            text_vertical_align: VerticalAlign::Top,
        },
    ] {
        section
            .paragraphs
            .push(Paragraph::with_runs(vec![Run::control(control, id)], p.para_shape_id));
    }
    let mut table = t;
    table.caption = Some(Caption::new(vec![p.clone()], CaptionSide::Bottom));
    section.paragraphs.push(Paragraph::with_runs(vec![Run::table(table, id)], p.para_shape_id));
    let nested = Table::new(vec![TableRow::new(vec![TableCell::new(
        vec![host.clone()],
        HwpUnit::new(10000).unwrap(),
    )])]);
    section.paragraphs.push(Paragraph::with_runs(vec![Run::table(nested, id)], p.para_shape_id));
    let out = encode(d, &s);
    let tree = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
    let header = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
    let body: Vec<_> = tree.children.iter().filter(|c| c.name == "hp:p").collect();
    let cell = body[4].find("hp:tc").child("hp:subList").child("hp:p");
    let nested_cell = body[5]
        .find("hp:tc")
        .child("hp:subList")
        .child("hp:p")
        .find("hp:tc")
        .child("hp:subList")
        .child("hp:p");
    for (location, paragraph) in [("본문", body[0]), ("칸", cell), ("중첩 칸", nested_cell)] {
        let id = paragraph.attr("paraPrIDRef").unwrap();
        let shape =
            header.descendants("hh:paraPr").into_iter().find(|p| p.attr("id") == Some(id)).unwrap();
        let lines = shape.descendants("hh:lineSpacing");
        assert_eq!(lines.len(), 2, "{location}");
        for line in lines {
            assert_eq!(line.attr("type"), Some("PERCENT"), "{location}");
            assert_eq!(line.attr("value"), Some("87"), "{location}");
        }
    }
    let original = p.para_shape_id.get().to_string();
    for container in
        ["hp:header", "hp:footer", "hp:footNote", "hp:endNote", "hp:drawText", "hp:caption"]
    {
        let containers = tree.descendants(container);
        assert!(!containers.is_empty(), "{container}");
        for c in containers {
            for p in c.descendants("hp:p") {
                assert_eq!(p.attr("paraPrIDRef"), Some(original.as_str()), "{container}");
            }
        }
    }
    let master = xml::Element::parse(&package::part(&out.bytes, "Contents/masterpage0.xml"));
    for p in master.descendants("hp:p") {
        assert_eq!(p.attr("paraPrIDRef"), Some(original.as_str()));
    }
}

// 이것을 실패시키는 것: 원본 배수가 없을 때 현재 q를 원본으로 합성.
#[test]
fn latin_letters_preserve_import_authority() {
    let (d, s) = fixture("Cambria", 1100, 150., "Refé");
    let original = s.clone();
    let out = encode(d.clone(), &s);
    assert_eq!(values(&out.bytes), [131]);
    let check = |bytes: &[u8], q, vertical| {
        let h = xml::Element::parse(&package::part(bytes, "Contents/header.xml"));
        let sec = xml::Element::parse(&package::part(bytes, "Contents/section0.xml"));
        let p = sec.child("hp:p");
        let def = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|n| n.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        assert_eq!(def.child("hh:align").attr("vertical"), Some(vertical));
        for b in ["hp:case", "hp:default"] {
            let b = def.child("hp:switch").child(b);
            assert_eq!(b.child("hh:lineSpacing").attr("type"), Some("PERCENT"));
            assert_eq!(b.child("hh:lineSpacing").attr("value"), Some(q));
            assert_eq!(b.child("hh:margin").child("hc:prev").attr("value"), Some("0"));
        }
    };
    check(&out.bytes, "131", "BOTTOM");
    let json: HwpxStyleStore = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
    check(&encode(d.clone(), &json).bytes, "150", "BASELINE");
    // Decode the unprojected input: decode has no source Word percentage authority.
    let raw = encode(d.clone(), &json).bytes;
    let decoded = hwpforge_smithy_hwpx::HwpxDecoder::decode(&raw).unwrap();
    check(&encode(decoded.document, &decoded.style_store).bytes, "150", "BASELINE");
    let mut registry: StyleRegistry = serde_json::from_value(serde_json::json!({"fonts":["Cambria"],"char_shapes":[],"para_shapes":[],"style_entries":{}})).unwrap();
    let mut c = PartialCharShape::default();
    c.font = Some("Cambria".into());
    c.size = Some(HwpUnit::new(1100).unwrap());
    registry.char_shapes.push(c.resolve("body").unwrap());
    let mut para = ParaShape::default();
    para.line_spacing_value = 150.;
    registry.para_shapes.push(para);
    let bridge = HwpxRegistryBridge::from_registry(&registry).unwrap();
    let mut doc = Document::new();
    doc.set_layout_profile(LayoutProfile::WordCompatible);
    doc.add_section(Section::with_paragraphs(
        vec![Paragraph::with_runs(
            vec![Run::text("Refé", CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )],
        PageSettings::a4(),
    ));
    check(
        &encode(bridge.rebind_draft_document(doc).unwrap(), bridge.style_store()).bytes,
        "150",
        "BASELINE",
    );
    assert_eq!(s, original);
    assert_eq!(out.bytes, encode(d, &s).bytes);
}

fn minimum_fixture(
    family: &str,
    size: i32,
    raw: f64,
    text: &str,
) -> (Document<Draft>, HwpxStyleStore) {
    spacing_fixture(family, size, raw, text, LineSpacingType::AtLeast)
}
fn minimum_loss(out: &EncodeOutcome) -> Vec<(&str, String)> {
    out.warnings
        .iter()
        .filter_map(|w| match w {
            hwpforge_smithy_hwpx::EncodeWarning::ContentLost { part, path, kind, .. }
                if kind == "atleast_minimum" =>
            {
                Some((part.as_str(), path.to_string()))
            }
            _ => None,
        })
        .collect()
}
fn spacing_properties(bytes: &[u8]) -> Vec<(String, String, String, String)> {
    let h = xml::Element::parse(&package::part(bytes, "Contents/header.xml"));
    let s = xml::Element::parse(&package::part(bytes, "Contents/section0.xml"));
    s.descendants("hp:p")
        .iter()
        .map(|p| {
            let id = p.attr("paraPrIDRef").unwrap();
            let def =
                h.descendants("hh:paraPr").into_iter().find(|d| d.attr("id") == Some(id)).unwrap();
            let switch = def.child("hp:switch");
            let a = switch.child("hp:case").child("hh:lineSpacing");
            let b = switch.child("hp:default").child("hh:lineSpacing");
            assert_eq!(def.child("hh:align").attr("vertical"), Some("BASELINE"));
            (
                id.into(),
                a.attr("type").unwrap().into(),
                a.attr("value").unwrap().into(),
                b.attr("value").unwrap().into(),
            )
        })
        .collect()
}
// 이것을 실패시키는 것: 물리 최소를 백분율로 오인, 출력 type 미변경, 첫 기준선 검사 제거, 최소값 경계 누락.
#[test]
fn minimum_spacing_keeps_boundary_and_shared_styles() {
    for (family, size, raw, expected) in [
        ("Cambria", 1100, 2200., Some(87)),
        ("Cambria", 1100, 2800., Some(95)),
        ("Cambria", 2000, 4400., Some(87)),
        ("Cambria", 2000, 5000., Some(93)),
        ("Calibri", 1100, 2400., Some(85)),
        ("Calibri", 1100, 3000., Some(95)),
        ("Calibri", 2000, 4600., Some(85)),
        ("Calibri", 2000, 5400., Some(94)),
        ("Cambria", 1100, 3200., None),
        ("Calibri", 1100, 3400., None),
        ("Cambria", 2000, 5600., None),
        ("Calibri", 2000, 6000., None),
        ("Cambria", 1100, 2900., None),
        ("Cambria", 1100, 2950., None),
        ("Cambria", 1100, 2578., Some(87)),
        ("Cambria", 1100, 2580., Some(87)),
        ("Cambria", 1100, 2958., None),
        ("Cambria", 1100, 2960., None),
    ] {
        let (d, s) = minimum_fixture(family, size, raw, "first\nsecond\nthird");
        let original = s.clone();
        let out = encode(d.clone(), &s);
        assert_eq!(s, original);
        let props = spacing_properties(&out.bytes);
        let (_, kind, a, b) = &props[0];
        match expected {
            Some(q) => {
                assert_eq!(
                    (kind.as_str(), a.as_str(), b.as_str()),
                    ("PERCENT", q.to_string().as_str(), q.to_string().as_str()),
                    "{family}/{size}/{raw}"
                );
                assert_eq!(minimum_loss(&out).len(), 1);
                assert_eq!(paragraph_count(&out.bytes), s.para_shape_count() + 1);
            }
            None => {
                assert_eq!(kind, "AT_LEAST", "{family}/{size}/{raw}");
                assert_eq!(a, &((raw as i32) / 2).to_string());
                assert_eq!(b, &(raw as i32).to_string());
                assert!(minimum_loss(&out).is_empty());
                assert_eq!(paragraph_count(&out.bytes), s.para_shape_count());
            }
        }
        let again = encode(d, &s);
        assert_eq!(out.bytes, again.bytes);
        assert_eq!(out.warnings, again.warnings);
    }
}

// 이것을 실패시키는 것: 빈 논리 줄/비텍스트/혼합/효과/끝 표시 동형/프로필/scope 검사를 생략하거나 auto 자격을 축소.
#[test]
fn minimum_spacing_projects_only_eligible_paragraphs() {
    for text in ["", "\nA", "A\n", "A\n\nB", "A\n \nB", "한글A", "A\tB", "A\u{301}", "A\nB\nC"] {
        let (d, s) = minimum_fixture("Cambria", 1100, 2200., text);
        let out = encode(d, &s);
        assert_eq!(minimum_loss(&out).len(), usize::from(text == "A\nB\nC"), "{text:?}");
    }
    for change in [
        "family",
        "superscript",
        "subscript",
        "relative",
        "offset",
        "zero",
        "size",
        "mixed_family",
        "reverse",
        "control",
        "carrier",
        "small_mark",
        "other_mark",
        "large_incompatible",
        "hancom",
        "header",
    ] {
        let (mut d, mut s) = minimum_fixture("Cambria", 1100, 2200., "A");
        let p = &mut d.sections_mut()[0].paragraphs[0];
        let body = p.runs[0].char_shape_id;
        let other = supplier_shape(&mut s, body, "Cambria", 1100);
        match change {
            "family" => {
                p.runs[0].char_shape_id = supplier_shape(&mut s, body, "Arial", 1100);
            }
            "superscript" => {
                s.char_shape_mut(body).unwrap().vertical_position = VerticalPosition::Superscript
            }
            "subscript" => {
                s.char_shape_mut(body).unwrap().vertical_position = VerticalPosition::Subscript
            }
            "relative" => s.char_shape_mut(body).unwrap().rel_sz = 99,
            "offset" => s.char_shape_mut(body).unwrap().char_offset = 1,
            "zero" => s.char_shape_mut(body).unwrap().height = HwpUnit::ZERO,
            "size" | "reverse" => {
                s.char_shape_mut(other).unwrap().height = HwpUnit::new(2000).unwrap();
                p.runs.push(Run::text("B", other));
                if change == "reverse" {
                    p.runs.reverse();
                }
            }
            "mixed_family" => {
                let other = supplier_shape(&mut s, body, "Calibri", 1100);
                p.runs.push(Run::text("B", other));
            }
            "control" => p.runs.push(Run::control(hwpforge_core::Control::field("value"), body)),
            "carrier" => p.runs.insert(
                0,
                Run::table(
                    hwpforge_core::Table::new(vec![hwpforge_core::TableRow::new(vec![
                        hwpforge_core::TableCell::new(
                            vec![Paragraph::with_runs(
                                vec![Run::text("한글", body)],
                                p.para_shape_id,
                            )],
                            HwpUnit::new(10000).unwrap(),
                        ),
                    ])]),
                    body,
                ),
            ),
            "small_mark" => p.end_char_shape = Some(supplier_shape(&mut s, body, "Cambria", 900)),
            "other_mark" => p.end_char_shape = Some(supplier_shape(&mut s, body, "Calibri", 1100)),
            "large_incompatible" => {
                let id = supplier_shape(&mut s, body, "Cambria", 2000);
                s.char_shape_mut(id).unwrap().spacing = 1;
                p.end_char_shape = Some(id);
            }
            "hancom" => d.set_layout_profile(LayoutProfile::Hancom),
            "header" => {
                let p = p.clone();
                d.sections_mut()[0].paragraphs[0].runs[0].content =
                    hwpforge_core::RunContent::Text("한글".into());
                d.sections_mut()[0].headers.push(hwpforge_core::section::HeaderFooter::new(
                    vec![p],
                    hwpforge_foundation::ApplyPageType::Both,
                ));
            }
            _ => unreachable!(),
        }
        let out = encode(d, &s);
        assert!(minimum_loss(&out).is_empty(), "{change}");
    }
}

// 이것을 실패시키는 것: 같은 원본의 제외 문단까지 변경, q별 파생 분리 누락, 최소 규칙 가짜 복원, 재읽기/편집 재투영, cache 보존.
#[test]
fn minimum_spacing_sharing_reread_and_editing() {
    let (mut d, mut s) = minimum_fixture("Cambria", 1100, 2800., "A");
    let p = d.sections()[0].paragraphs[0].clone();
    let body = p.runs[0].char_shape_id;
    let large = supplier_shape(&mut s, body, "Cambria", 2000);
    for (text, id) in [("B", body), ("한글", body), ("C", large), ("", body)] {
        let mut extra = p.clone();
        extra.runs = vec![Run::text(text, id)];
        d.sections_mut()[0].paragraphs.push(extra);
    }
    d.sections_mut()[0].paragraphs[0].layout_cache =
        Some(hwpforge_core::layout::LayoutCache::new(vec![
            hwpforge_core::layout::LineSeg::default(),
        ]));
    let original = s.clone();
    let doc = d.validate().unwrap();
    let out = encode_valid(&doc, &s, EncodeOptions::default().with_emit_layout_cache(true));
    assert_eq!(out.bytes, encode_valid(&doc, &s, EncodeOptions::default()).bytes);
    let props = spacing_properties(&out.bytes);
    assert_eq!(
        props.iter().map(|p| p.1.as_str()).collect::<Vec<_>>(),
        ["PERCENT", "PERCENT", "AT_LEAST", "PERCENT", "AT_LEAST"]
    );
    assert_eq!(
        props.iter().map(|p| p.2.as_str()).collect::<Vec<_>>(),
        ["95", "95", "1400", "87", "1400"]
    );
    assert_eq!(props[0].0, props[1].0);
    assert_ne!(props[0].0, props[3].0);
    assert_eq!(props[2].0, props[4].0);
    assert_eq!(props[2].0, p.para_shape_id.get().to_string());
    assert_eq!(paragraph_count(&out.bytes), s.para_shape_count() + 2);
    assert_eq!(
        minimum_loss(&out),
        [
            ("Contents/section0.xml", "section[0].para[0]".into()),
            ("Contents/section0.xml", "section[0].para[1]".into()),
            ("Contents/section0.xml", "section[0].para[3]".into())
        ]
    );
    let tree = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
    assert!(tree.descendants("hp:linesegarray").is_empty());
    assert_eq!(s, original);
    let decoded = hwpforge_smithy_hwpx::HwpxDecoder::decode(&out.bytes).unwrap();
    let id = decoded.document.sections()[0].paragraphs[0].para_shape_id;
    let shape = decoded.style_store.para_shape(id).unwrap();
    assert_eq!((shape.line_spacing_type, shape.line_spacing), (LineSpacingType::Percentage, 95));
    let mut edited = decoded.document;
    edited.sections_mut()[0].paragraphs[0].runs[0].content =
        hwpforge_core::RunContent::Text("edited".into());
    let edit = encode(edited, &decoded.style_store);
    assert!(minimum_loss(&edit).is_empty());
    assert_eq!(spacing_properties(&edit.bytes), props);
    let restored: HwpxStyleStore =
        serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
    let native = encode_valid(&doc, &restored, EncodeOptions::default());
    assert!(minimum_loss(&native).is_empty());
    assert!(spacing_properties(&native.bytes).iter().all(|p| p.1 == "AT_LEAST"));
    let native_decoded = hwpforge_smithy_hwpx::HwpxDecoder::decode(&native.bytes).unwrap();
    let native_out = encode(native_decoded.document, &native_decoded.style_store);
    assert!(minimum_loss(&native_out).is_empty());
    assert!(spacing_properties(&native_out.bytes).iter().all(|p| p.1 == "AT_LEAST"));
}

// 이것을 실패시키는 것: 칸 본문 scope 제외, 저장된 행 하한에 출력 q 재적용, 파생 정의에 최소 권한 복사.
#[test]
fn minimum_spacing_keeps_cell_minima_and_margins() {
    use hwpforge_core::{Table, TableCell, TableRow};
    for (raw, height, q) in [(2200., 3870, "87"), (2800., 4200, "95"), (3200., 4800, "1600")] {
        let (mut d, s) = minimum_fixture("Cambria", 1100, raw, "first\nsecond\nthird");
        let p = d.sections()[0].paragraphs[0].clone();
        let body = p.runs[0].char_shape_id;
        let mut row =
            TableRow::new(vec![TableCell::new(vec![p.clone()], HwpUnit::new(10000).unwrap())]);
        row.height = Some(HwpUnit::new(height).unwrap());
        let host =
            Paragraph::with_runs(vec![Run::table(Table::new(vec![row]), body)], p.para_shape_id);
        d.sections_mut()[0].paragraphs = vec![p, host];
        let out = encode(d.clone(), &s);
        let props = spacing_properties(&out.bytes);
        assert_eq!(props[0].2, q);
        assert_eq!(props[2].2, q);
        assert_eq!(props[0].0, props[2].0);
        let native: HwpxStyleStore =
            serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        let plain = encode(d, &native);
        let a = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
        let b = xml::Element::parse(&package::part(&plain.bytes, "Contents/section0.xml"));
        for name in
            ["hp:cellSz", "hp:cellMargin", "hp:inMargin", "hp:pagePr", "hp:cellSpan", "hp:cellAddr"]
        {
            assert_eq!(a.descendants(name), b.descendants(name));
        }
        assert_eq!(a.find("hp:cellSz").attr("height"), Some(height.to_string().as_str()));
        assert_eq!(minimum_loss(&out).len(), if raw == 3200. { 0 } else { 2 });
    }
}

// 이것을 실패시키는 것: 사용 순서를 버리고 문단 경로를 문자열로 정렬하기.
#[test]
fn minimum_spacing_warnings_follow_document_order_in_cells() {
    use hwpforge_core::{Table, TableCell, TableRow};
    use hwpforge_smithy_hwpx::{ParagraphPath, PathSeg};
    let (mut d, s) = minimum_fixture("Cambria", 1100, 2200., "first\nsecond");
    let p = d.sections()[0].paragraphs[0].clone();
    let body = p.runs[0].char_shape_id;
    let mut paragraphs = vec![p.clone(); 12];
    let cells =
        (0..12).map(|_| TableCell::new(vec![p.clone(); 12], HwpUnit::new(1000).unwrap())).collect();
    paragraphs[2] = Paragraph::with_runs(
        vec![Run::table(Table::new(vec![TableRow::new(cells)]), body)],
        p.para_shape_id,
    );
    d.sections_mut()[0].paragraphs = paragraphs;
    d.add_section(Section::with_paragraphs(vec![p; 12], PageSettings::a4()));
    let out = encode(d, &s);
    let mut expected = Vec::new();
    for section in 0..2 {
        let part = format!("Contents/section{section}.xml");
        for paragraph in 0..12 {
            if section == 0 && paragraph == 2 {
                for cell in 0..12 {
                    for nested in 0..12 {
                        expected.push((
                            part.clone(),
                            ParagraphPath(vec![
                                PathSeg::Section(section),
                                PathSeg::BodyParagraph(paragraph),
                                PathSeg::Run(0),
                                PathSeg::TableCell { row: 0, cell },
                                PathSeg::NestedParagraph(nested),
                            ])
                            .to_string(),
                        ));
                    }
                }
            } else {
                expected.push((
                    part.clone(),
                    ParagraphPath(vec![
                        PathSeg::Section(section),
                        PathSeg::BodyParagraph(paragraph),
                    ])
                    .to_string(),
                ));
            }
        }
    }
    let actual: Vec<_> =
        minimum_loss(&out).into_iter().map(|(part, path)| (part.to_owned(), path)).collect();
    assert_eq!(actual, expected);
}

// 이것을 실패시키는 것: 섞인 크기를 기존 identity로 대체해 정렬하거나 공유 원본 정의를 직접 수정, import 권한 복원.
#[test]
fn mixed_sizes_keep_shared_shapes_alignment_and_reencoding_contracts() {
    let (mut d, mut s) = fixture("Cambria", 1100, 115., "small");
    let p = &mut d.sections_mut()[0].paragraphs[0];
    let small = p.runs[0].char_shape_id;
    let big = supplier_shape(&mut s, small, "Cambria", 2000);
    p.runs.push(Run::text("large", big));
    p.end_char_shape = Some(big);
    let mut other = p.clone();
    other.runs[0].content = hwpforge_core::RunContent::Text("한글".into());
    let mut uniform = p.clone();
    uniform.runs = vec![Run::text("uniform", small)];
    uniform.end_char_shape = Some(small);
    d.sections_mut()[0].paragraphs.extend([other, uniform]);
    let original = s.clone();
    let original_doc = d.clone();
    let out = encode(d.clone(), &s);
    assert_eq!(s, original);
    assert_eq!(d, original_doc);
    assert!(out.warnings.is_empty());
    assert_eq!(values(&out.bytes), [100, 115, 100]);
    let h = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
    let section = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
    let ps = section.descendants("hp:p");
    assert_ne!(ps[0].attr("paraPrIDRef"), ps[1].attr("paraPrIDRef"));
    for (p, vertical) in ps.iter().zip(["BASELINE", "BASELINE", "BOTTOM"]) {
        let shape = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        assert_eq!(shape.child("hh:align").attr("vertical"), Some(vertical));
        for branch in ["hp:case", "hp:default"] {
            assert_eq!(
                shape.child("hp:switch").child(branch).child("hh:lineSpacing").attr("unit"),
                Some("HWPUNIT")
            );
        }
    }
    let restored: HwpxStyleStore =
        serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(values(&encode(d, &restored).bytes), [115, 115, 115]);
    let decoded = hwpforge_smithy_hwpx::HwpxDecoder::decode(&out.bytes).unwrap();
    let repeated = HwpxEncoder::encode(
        &decoded.document.validate().unwrap(),
        &decoded.style_store,
        &ImageStore::new(),
    )
    .unwrap();
    assert_eq!(values(&repeated), [100, 115, 100]);
}

fn bounded_mixed_fixture() -> (Document<Draft>, HwpxStyleStore) {
    let (mut doc, mut store) = fixture("Cambria", 2000, 100., "Abc ");
    let mut small = store.char_shape(CharShapeIndex::new(0)).unwrap().clone();
    small.height = HwpUnit::new(900).unwrap();
    small.font_ref.latin = hwpforge_foundation::FontIndex::new(0);
    let id = store.push_char_shape(small);
    let p = &mut doc.sections_mut()[0].paragraphs[0];
    p.runs.push(Run::text("가나다", id));
    p.end_char_shape = Some(id);
    (doc, store)
}
// 이것을 실패시키는 것: 서로 다른 측정 가족의 폭 제한 후보를 생략.
#[test]
fn bounded_mixed_text_changes_only_spacing() {
    let (doc, store) = bounded_mixed_fixture();
    let original = doc.sections()[0].paragraphs[0].para_shape_id;
    let out = encode(doc, &store);
    assert_eq!(values(&out.bytes), [87]);
    let header = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
    let section = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
    let p = section.child("hp:p");
    let para = header
        .descendants("hh:paraPr")
        .into_iter()
        .find(|d| d.attr("id") == p.attr("paraPrIDRef"))
        .unwrap();
    assert_eq!(para.child("hh:align").attr("vertical"), Some("BASELINE"));
    assert_eq!(store.para_shape(original).unwrap().line_spacing, 100);
}

// 이것을 실패시키는 것: 폭 여유/75%의 등호/글자별 올림/자간 양자화 여유 생략.
#[test]
fn bounded_mixed_text_width_threshold_and_emitted_margins() {
    for (width, expected) in [(12511, 100), (12512, 87), (12513, 87)] {
        for (left, right, gutter, indent) in [(0, 0, 0, 0), (10, 20, 30, 40), (0, 0, 0, -40)] {
            let (mut doc, mut store) = bounded_mixed_fixture();
            let section = &mut doc.sections_mut()[0];
            let page = &mut section.page_settings;
            page.width =
                HwpUnit::new(width + 2 * left + 2 * right + gutter + indent.max(0)).unwrap();
            page.margin_left = HwpUnit::new(left).unwrap();
            page.margin_right = HwpUnit::new(right).unwrap();
            page.gutter = HwpUnit::new(gutter).unwrap();
            let para = store.para_shape_mut(section.paragraphs[0].para_shape_id).unwrap();
            para.margin_left =
                hwpforge_core::ParagraphMeasure::from_hwp_unit(HwpUnit::new(left).unwrap());
            para.margin_right =
                hwpforge_core::ParagraphMeasure::from_hwp_unit(HwpUnit::new(right).unwrap());
            para.indent =
                hwpforge_core::ParagraphMeasure::from_hwp_unit(HwpUnit::new(indent).unwrap());
            assert_eq!(values(&encode(doc, &store).bytes), [expected], "{width}/{indent}");
        }
    }
}
// 이것을 실패시키는 것: 비기본 출력 글자 모양/실제 테두리 정의 검사를 생략.
#[test]
fn bounded_mixed_text_rejects_nondefault_shapes() {
    use hwpforge_foundation::*;
    let changes: &[fn(&mut hwpforge_smithy_hwpx::HwpxCharShape)] = &[
        |s| s.ratio = 101,
        |s| s.spacing = 1,
        |s| s.use_kerning = true,
        |s| s.bold = true,
        |s| s.italic = true,
        |s| s.rel_sz = 99,
        |s| s.char_offset = 1,
        |s| s.vertical_position = VerticalPosition::Superscript,
        |s| s.shade_color = Some(Color::BLACK),
        |s| s.underline_type = UnderlineType::Bottom,
        |s| s.strikeout_shape = StrikeoutShape::Solid,
        |s| s.outline_type = OutlineType::Solid,
        |s| s.height = HwpUnit::ZERO,
    ];
    for (index, change) in changes.iter().enumerate() {
        let (doc, mut store) = bounded_mixed_fixture();
        let id = doc.sections()[0].paragraphs[0].runs[1].char_shape_id;
        change(store.char_shape_mut(id).unwrap());
        assert_eq!(values(&encode(doc, &store).bytes), [100], "shape {index}");
    }
    let (doc, mut store) = bounded_mixed_fixture();
    let mut border = store.border_fill(2).unwrap().clone();
    border.left.line_type = "SOLID".into();
    let border = store.push_border_fill(border);
    for run in &doc.sections()[0].paragraphs[0].runs {
        store.char_shape_mut(run.char_shape_id).unwrap().border_fill_id = Some(border);
    }
    assert_eq!(values(&encode(doc, &store).bytes), [100]);
}
// 이것을 실패시키는 것: 마지막 조각 공급자 대신 마지막 run/문단 전체/ID만 비교.
#[test]
fn bounded_mixed_text_end_shapes_and_nonempty_fragments() {
    for (kind, expected) in [
        ("last", 87),
        ("represented", 87),
        ("equal-id", 87),
        ("larger", 100),
        ("outside", 100),
        ("empty", 100),
        ("trailing", 100),
    ] {
        let (mut doc, mut store) = bounded_mixed_fixture();
        let p = &mut doc.sections_mut()[0].paragraphs[0];
        let big = p.runs[0].char_shape_id;
        let small = p.runs[1].char_shape_id;
        match kind {
            "represented" => p.end_char_shape = Some(big),
            "equal-id" => {
                p.end_char_shape =
                    Some(store.push_char_shape(store.char_shape(small).unwrap().clone()))
            }
            "larger" => {
                let mut mark = store.char_shape(big).unwrap().clone();
                mark.height = HwpUnit::new(2400).unwrap();
                p.end_char_shape = Some(store.push_char_shape(mark));
            }
            "outside" => {
                p.runs.push(Run::text("\n", small));
                for (text, id) in [("Abc ", big), ("가나다", small)] {
                    let mut half = store.char_shape(id).unwrap().clone();
                    half.height = HwpUnit::new(half.height.as_i32() / 2).unwrap();
                    let half = store.push_char_shape(half);
                    p.runs.push(Run::text(text, half));
                }
                p.end_char_shape = Some(big);
            }
            "empty" => p.runs.push(Run::text("\n\nAbc", big)),
            "trailing" => p.runs.push(Run::text("\n", small)),
            _ => {}
        }
        assert_eq!(values(&encode(doc, &store).bytes), [expected], "{kind}");
    }
}
// 이것을 실패시키는 것: 범위 밖 scalar/ß/탭/field/control를 일반 글자로 허용.
#[test]
fn bounded_mixed_text_scalar_and_content_boundaries() {
    for (text, expected) in [
        ("AZazÀÖØÞàöøÿ ", 87),
        ("iI ", 87),
        ("ß ", 100),
        ("× ", 100),
        ("÷ ", 100),
        ("\u{bf} ", 100),
        ("\u{100} ", 100),
        ("a\t ", 100),
        ("a\r ", 100),
        ("a\u{301} ", 100),
        ("😀 ", 100),
    ] {
        let (mut doc, store) = bounded_mixed_fixture();
        doc.sections_mut()[0].paragraphs[0].runs[0].content =
            hwpforge_core::RunContent::Text(text.into());
        assert_eq!(values(&encode(doc, &store).bytes), [expected], "{text:?}");
    }
    for field in [false, true] {
        let (mut doc, store) = bounded_mixed_fixture();
        let p = &mut doc.sections_mut()[0].paragraphs[0];
        p.runs[0].content = if field {
            hwpforge_core::RunContent::Control(Box::new(hwpforge_core::Control::Hyperlink {
                text: "Abc ".into(),
                url: "https://example.org".into(),
            }))
        } else {
            hwpforge_core::RunContent::Control(Box::new(hwpforge_core::Control::Field {
                field_type: hwpforge_foundation::FieldType::ClickHere,
                hint_text: None,
                help_text: None,
                name: None,
                display_text: "Abc ".into(),
            }))
        };
        assert_eq!(values(&encode(doc, &store).bytes), [100]);
    }
}

// 이것을 실패시키는 것: 본문/칸 폭 혼동, 적용 여백 대신 휴면 여백 사용, 감싸기/병합/중첩/칸 줄 정책 제외 생략.
#[test]
fn bounded_mixed_text_uses_final_cell_width_and_flow() {
    use hwpforge_core::{table::TableMargin, Table, TableCell, TableRow};
    for (kind, expected) in [
        ("plain", 87),
        ("unknown-border", 100),
        ("zones", 100),
        ("cell-spacing", 100),
        ("narrow", 100),
        ("margin", 100),
        ("dormant", 87),
        ("wrap", 100),
        ("merge", 100),
        ("squeeze", 100),
        ("nested", 100),
    ] {
        let (mut doc, store) = bounded_mixed_fixture();
        let p = doc.sections()[0].paragraphs[0].clone();
        let mut cell = TableCell::new(vec![p.clone()], HwpUnit::new(14000).unwrap());
        let zero = TableMargin::default();
        cell.margin = Some(zero);
        match kind {
            "narrow" => cell.width = HwpUnit::new(12511).unwrap(),
            "margin" => {
                cell.margin = Some(TableMargin {
                    left: HwpUnit::new(1000).unwrap(),
                    right: HwpUnit::new(1000).unwrap(),
                    ..zero
                })
            }
            "dormant" => {
                cell.margin = None;
                cell.dormant_margin =
                    Some(TableMargin { left: HwpUnit::new(10000).unwrap(), ..zero });
            }
            "merge" => cell.col_span = 2,
            "squeeze" => cell.line_wrap = hwpforge_core::table::CellLineWrap::Squeeze,
            "nested" => {
                let inner =
                    Table::new(vec![TableRow::new(vec![cell.clone()])]).with_border_fill_id(2);
                cell.paragraphs = vec![Paragraph::with_runs(
                    vec![Run::table(inner, p.runs[0].char_shape_id)],
                    p.para_shape_id,
                )];
            }
            _ => {}
        }
        let mut table = Table::new(vec![TableRow::new(vec![cell])]);
        table.border_fill_id = Some(if kind == "unknown-border" { 3 } else { 2 });
        if kind == "cell-spacing" {
            table.cell_spacing = Some(HwpUnit::new(10).unwrap());
        }
        table.in_margin = Some(zero);
        if kind == "zones" {
            table.cell_zones.push(hwpforge_core::table::CellZone::new(0, 0, 0, 0, 2));
        }
        if kind == "wrap" {
            let mut placement = hwpforge_core::ObjectPlacement::legacy_inline_defaults();
            placement.text_wrap = hwpforge_core::ObjectTextWrap::Square;
            table.placement = Some(placement);
        }
        doc.sections_mut()[0].paragraphs = vec![Paragraph::with_runs(
            vec![Run::table(table, p.runs[0].char_shape_id)],
            p.para_shape_id,
        )];
        let out = encode(doc, &store);
        assert_eq!(*values(&out.bytes).last().unwrap(), expected, "{kind}");
        let section = xml::Element::parse(&package::part(&out.bytes, "Contents/section0.xml"));
        assert_eq!(section.descendants("hp:cellSz").last().unwrap().attr("height"), Some("0"));
    }
}
// 이것을 실패시키는 것: 문단/구역 기본값 검사, 직접 인접 자동 간격 검사, 기존 가져오기 권한 또는 대상별 파생을 생략.
#[test]
fn bounded_mixed_text_preserves_scope_authority_and_shared_definitions() {
    for kind in [
        "shared",
        "json",
        "native",
        "vertical",
        "columns",
        "page-border",
        "multiple",
        "border",
        "align",
        "condense",
        "linewrap",
        "snap",
        "char-unit",
        "adjacent",
    ] {
        let (mut doc, mut store) = bounded_mixed_fixture();
        let p = doc.sections()[0].paragraphs[0].clone();
        let para = store.para_shape_mut(p.para_shape_id).unwrap();
        match kind {
            "shared" => {
                let mut q = p.clone();
                q.runs[0].content = hwpforge_core::RunContent::Text("A ".repeat(200));
                doc.sections_mut()[0].paragraphs.push(q);
            }
            "json" => {
                store = serde_json::from_str(&serde_json::to_string(&store).unwrap()).unwrap()
            }
            "native" => doc.set_layout_profile(LayoutProfile::default()),
            "multiple" => doc.add_section(doc.sections()[0].clone()),
            "page-border" => {
                doc.sections_mut()[0].page_border_fills = Some(vec![Default::default()])
            }
            "vertical" => {
                doc.sections_mut()[0].text_direction = hwpforge_foundation::TextDirection::Vertical
            }
            "columns" => {
                doc.sections_mut()[0].column_settings = Some(
                    hwpforge_core::ColumnSettings::equal_columns(2, HwpUnit::new(1000).unwrap())
                        .unwrap(),
                )
            }
            "border" => para.border_fill_id = Some(hwpforge_foundation::BorderFillIndex::new(1)),
            "align" => para.alignment = hwpforge_foundation::Alignment::Justify,
            "condense" => para.condense = 1,
            "linewrap" => para.line_wrap = "KEEP".into(),
            "snap" => para.snap_to_grid = false,
            "char-unit" => {
                para.indent = hwpforge_core::ParagraphMeasure::from_char_count(
                    hwpforge_core::CharCount::from_ticks(1),
                )
            }
            "adjacent" => {
                doc.sections_mut()[0].paragraphs[0].runs[0].content =
                    hwpforge_core::RunContent::Text("Abc".into())
            }
            _ => unreachable!(),
        }
        let out = encode(doc, &store);
        let expected: &[i32] = if kind == "shared" { &[87, 100] } else { &[100] };
        assert_eq!(values(&out.bytes), expected, "{kind}");
    }
}

// 이것을 실패시키는 것: 실제 글꼴 배치 대신 원본 LATIN 참조로 폭/높이/끝 표시를 판단.
#[test]
fn bounded_mixed_text_measures_applied_font_placement() {
    use hwpforge_blueprint::style::FontFamilyRange;
    for split in [false, true] {
        let mut registry: StyleRegistry = serde_json::from_value(serde_json::json!({"fonts":["맑은 고딕","Cambria","Calibri"],"char_shapes":[],"para_shapes":[],"style_entries":{}})).unwrap();
        let mut c = PartialCharShape::default();
        c.font = Some("맑은 고딕".into());
        c.size = Some(HwpUnit::new(2000).unwrap());
        let mut big = c.resolve("big").unwrap();
        big.font_ranges = if split {
            vec![
                FontFamilyRange::new(0x20, 0x62, "Cambria".into()).unwrap(),
                FontFamilyRange::new(0x63, 0x7e, "Calibri".into()).unwrap(),
            ]
        } else {
            vec![FontFamilyRange::new(0x20, 0x7e, "Cambria".into()).unwrap()]
        };
        c.size = Some(HwpUnit::new(900).unwrap());
        registry.char_shapes.extend([big, c.resolve("small").unwrap()]);
        let mut para = ParaShape::default();
        para.line_spacing_value = 100.;
        registry.para_shapes.push(para);
        let mut p = Paragraph::with_runs(
            vec![
                Run::text(if split { "Ab c " } else { "Abc " }, CharShapeIndex::new(0)),
                Run::text("가나다", CharShapeIndex::new(1)),
            ],
            ParaShapeIndex::new(0),
        );
        p.end_char_shape = Some(CharShapeIndex::new(1));
        let mut doc = Document::new();
        doc.set_layout_profile(LayoutProfile::WordCompatible);
        doc.add_section(Section::with_paragraphs(vec![p], PageSettings::a4()));
        let bridge = HwpxRegistryBridge::from_registry_for_import(&registry, Default::default())
            .unwrap()
            .value;
        let doc = bridge.rebind_draft_document(doc).unwrap();
        assert_eq!(values(&encode(doc, bridge.style_store()).bytes), [if split { 85 } else { 87 }]);
    }
}
// 이것을 실패시키는 것: 머리말/바탕쪽의 불명 감싸기를 검사하지 않음.
#[test]
fn bounded_mixed_text_rejects_ancillary_wrapping() {
    for master in [false, true] {
        let (mut doc, store) = bounded_mixed_fixture();
        let mut p = doc.sections()[0].paragraphs[0].clone();
        p.runs[0].content =
            hwpforge_core::RunContent::Control(Box::new(hwpforge_core::Control::Hyperlink {
                text: "Abc ".into(),
                url: "https://example.org".into(),
            }));
        if master {
            doc.sections_mut()[0].master_pages = Some(vec![hwpforge_core::MasterPage::new(
                hwpforge_foundation::ApplyPageType::Both,
                vec![p],
            )]);
        } else {
            doc.sections_mut()[0].headers.push(hwpforge_core::HeaderFooter::new(
                vec![p],
                hwpforge_foundation::ApplyPageType::Both,
            ));
        }
        let expected: &[i32] = if master { &[100] } else { &[100, 100] };
        assert_eq!(values(&encode(doc, &store).bytes), expected);
    }
}
