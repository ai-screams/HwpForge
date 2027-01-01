use super::super::apply_cells::commit_cells;
use super::*;
use crate::stamp::{
    CellStampAction, CellStampSpec, HwpxStamper, StampAction, StampRequestV2, StampSpec,
};
use crate::{cell_edit::test_package as package, test_support::xml};
use hwpforge_core::{Document, Paragraph, Section};
use hwpforge_foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};

fn paragraph(text: &str) -> Paragraph {
    Paragraph::with_runs(vec![Run::text(text, CharShapeIndex::new(0))], ParaShapeIndex::new(0))
}
fn encode(paragraphs: Vec<Paragraph>) -> Vec<u8> {
    encode_sections(vec![paragraphs])
}
fn encode_sections(sections: Vec<Vec<Paragraph>>) -> Vec<u8> {
    let mut doc = Document::new();
    for paragraphs in sections {
        doc.add_section(Section::with_paragraphs(paragraphs, Default::default()));
    }
    let mut store = crate::HwpxStyleStore::with_default_fonts("함초롬돋움");
    store.push_char_shape(crate::HwpxCharShape::default());
    store.push_para_shape(crate::HwpxParaShape::default());
    crate::HwpxEncoder::encode(&doc.validate().unwrap(), &store, &Default::default()).unwrap()
}

fn specs(base: &[u8]) -> Vec<StampSpec> {
    HwpxStamper::plan_bytes(base)
        .unwrap()
        .into_iter()
        .enumerate()
        .map(|(i, c)| StampSpec {
            section: c.section,
            path: c.path,
            span: c.span,
            marker: c.marker,
            action: StampAction::Field { name: format!("F{i}"), hint: Some("가😀".into()) },
        })
        .collect()
}
fn reset() {
    PRESERVING_APPLIES.set(0);
    REENCODE_APPLIES.set(0);
    SECTION_SPLICES.set(0);
}
fn refusal(hook: fn(&mut String), stage: &str) {
    reset();
    let base = encode(vec![paragraph("□")]);
    BEFORE_SECTION_WRITE.with(|h| *h.borrow_mut() = Some(hook));
    let error = HwpxStamper::stamp(&base, &specs(&base)).unwrap_err();
    assert!(matches!(&error,StamperError::DeltaMismatch { stage:s,.. } if s==stage), "{error:?}");
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
}
// 이것을 실패시키는 것: Command 숫자와 실제 UTF-16 길이 대조 삭제.
#[test]
fn rejects_wrong_command_length() {
    refusal(|xml| *xml = xml.replace("Clickhere:set:45:", "Clickhere:set:44:"), "field_wire");
}
// 이것을 실패시키는 것: editable 속성의 리터럴 1 검사 삭제.
#[test]
fn rejects_noneditable_new_field() {
    refusal(|xml| *xml = xml.replace("editable=\"1\"", "editable=\"0\""), "field_wire");
}
// 이것을 실패시키는 것: 시작 또는 끝 fieldid 검사 삭제.
#[test]
fn rejects_wrong_clickhere_fieldid() {
    for hook in [
        (|xml: &mut String| *xml = xml.replacen("fieldid=\"627272811\"", "fieldid=\"0\"", 1))
            as fn(&mut String),
        |xml: &mut String| {
            let at = xml.find("fieldEnd ").unwrap();
            xml.replace_range(at.., &xml[at..].replace("fieldid=\"627272811\"", "fieldid=\"0\""));
        },
    ] {
        refusal(hook, "field_wire");
    }
}
fn cells_base() -> Vec<u8> {
    use hwpforge_core::table::{Table, TableCell, TableRow};
    let width = HwpUnit::new(8000).unwrap();
    let table = Table::new(vec![TableRow::new(vec![
        TableCell::new(vec![paragraph("")], width),
        TableCell::new(vec![paragraph("")], width),
    ])]);
    encode(vec![Paragraph::with_runs(
        vec![Run::table(table, CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    )])
}
fn cell_request(base: &[u8]) -> StampRequestV2 {
    StampRequestV2 {
        schema_version: 2,
        source_sha256: crate::patch::sha256_hex(base),
        text: vec![],
        cells: ["성명", "소속"]
            .into_iter()
            .enumerate()
            .map(|(col, name)| CellStampSpec {
                table: 0,
                at: GridCoord::new(0, col as u32),
                label: None,
                action: CellStampAction::Field { name: name.into(), hint: "입력".into() },
            })
            .collect(),
    }
}
// 이것을 실패시키는 것: 새 필드 이름과 원본 대상의 위치별 대조 삭제.
#[test]
fn rejects_swapped_cell_names() {
    reset();
    let base = cells_base();
    let request = cell_request(&base);
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let package = RawPackage::read(&base).unwrap();
    let cells = super::super::apply_cells::preflight_cells(
        &decoded.document,
        &request.cells,
        &HashSet::new(),
    )
    .unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &[]).unwrap();
    let PreserveDecision::Eligible(mut plan) =
        plan(&base, &decoded, &package, &text, &cells).unwrap()
    else {
        panic!("ineligible")
    };
    for (_, xml) in &mut plan.sections[0].replacements {
        *xml = xml.replace("성명", "임시").replace("소속", "성명").replace("임시", "소속");
    }
    let error = apply(&base, &decoded, package, plan).unwrap_err();
    assert!(matches!(error,StamperError::DeltaMismatch {stage,..} if stage=="field_wire"));
    assert_eq!(REENCODE_APPLIES.get(), 0);
}
// 이것을 실패시키는 것: 최종 구역의 치환 밖 바이트 검사 삭제.
#[test]
fn rejects_byte_outside_replacements() {
    reset();
    let base = package::splice(&encode(vec![paragraph("□")]), "</hs:sec>", "<!--keep--></hs:sec>");
    BEFORE_SECTION_WRITE
        .with(|h| *h.borrow_mut() = Some(|xml| *xml = xml.replace("<!--keep-->", "<!--Keep-->")));
    let error = HwpxStamper::stamp(&base, &specs(&base)).unwrap_err();
    assert!(matches!(error,StamperError::DeltaMismatch {stage,..} if stage=="source_bytes"));
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
}
// 이것을 실패시키는 것: 승인한 자리의 소비 여부 검사 삭제.
#[test]
fn missing_approved_target_is_atomic() {
    reset();
    let base = encode(vec![paragraph("□")]);
    super::super::apply::SKIP_APPROVED_TARGET.set(true);
    let error = HwpxStamper::stamp(&base, &specs(&base)).unwrap_err();
    assert!(
        matches!(error, StamperError::Stamp(super::super::StampError::UnknownSpec { .. })),
        "{error:?}"
    );
    assert_eq!(
        (PRESERVING_APPLIES.get(), REENCODE_APPLIES.get(), SECTION_SPLICES.get()),
        (0, 0, 0)
    );
}

// 이것을 실패시키는 것: 같은 t에 겹치는 치환을 따로 만들기.
#[test]
fn multiple_markers_share_one_text_replacement() {
    let base = encode(vec![paragraph("앞□중( )뒤")]);
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let package = RawPackage::read(&base).unwrap();
    let mut requested = specs(&base);
    requested.reverse();
    let text = super::super::apply::preflight_text(&decoded.document, &requested).unwrap();
    let cells = CellApplyPlan { edits: vec![], ignored: 0, skipped_guarded: vec![] };
    let PreserveDecision::Eligible(plan) = plan(&base, &decoded, &package, &text, &cells).unwrap()
    else {
        panic!("ineligible")
    };
    assert_eq!(plan.sections[0].replacements.len(), 1);
    let out = apply(&base, &decoded, package, plan).unwrap().bytes;
    let tree = xml::Element::parse(&package::section_xml(&out));
    assert_eq!(
        tree.find("hp:run")
            .child_names()
            .into_iter()
            .filter(|n| *n != "hp:secPr")
            .collect::<Vec<_>>(),
        [
            "hp:ctrl", "hp:t", "hp:ctrl", "hp:t", "hp:ctrl", "hp:t", "hp:ctrl", "hp:t", "hp:ctrl",
            "hp:t"
        ]
    );
    assert_eq!(
        crate::HwpxFiller::list_fields(&out)
            .unwrap()
            .iter()
            .map(|f| f.current.as_str())
            .collect::<Vec<_>>(),
        ["□", "( )"]
    );
}
// 이것을 실패시키는 것: 옆 Text run을 합치거나 앞 치환 뒤의 run 번호를 원본 번호로 사용.
#[test]
fn neighboring_run_boundaries_reverse_exactly() {
    for text in [["앞", "( )뒤"], ["앞( )", "뒤"], ["□", "( )"]] {
        let base = encode(vec![Paragraph::with_runs(
            text.into_iter().map(|t| Run::text(t, CharShapeIndex::new(0))).collect(),
            ParaShapeIndex::new(0),
        )]);
        let result = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
        assert_eq!(PRESERVING_APPLIES.get(), 1);
        assert_eq!(
            xml::Element::parse(&package::section_xml(&result.bytes)).descendants("hp:run").len(),
            2
        );
        reset();
    }
}
// 이것을 실패시키는 것: 원문 조각을 text encoder로 다시 생성.
#[test]
fn text_spelling_survives_field_insertion() {
    let raw = "\"\u{00a0}&amp;&#xAC00;<hp:fwSpace/><hp:lineBreak/><hp:tab/>□끝";
    let base = package::splice(
        &encode(vec![paragraph("□")]),
        "<hp:t>□</hp:t>",
        &format!("<hp:t>{raw}</hp:t>"),
    );
    let result = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
    assert!(package::section_xml(&result.bytes)
        .as_bytes()
        .windows(raw[..raw.find('□').unwrap()].len())
        .any(|b| b == &raw.as_bytes()[..raw.find('□').unwrap()]));
    assert_eq!(crate::HwpxFiller::list_fields(&result.bytes).unwrap()[0].current, "□");
}
// 이것을 실패시키는 것: CDATA/주석을 글자 경계 대응으로 승인.
#[test]
fn cdata_and_comments_use_reencoding() {
    for inner in ["<![CDATA[( )]]>", "(<!--keep--> )"] {
        reset();
        let base = package::splice(
            &encode(vec![paragraph("( )")]),
            "<hp:t>( )</hp:t>",
            &format!("<hp:t>{inner}</hp:t>"),
        );
        let result = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
        assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (0, 1));
        assert_eq!(
            crate::HwpxFiller::list_fields(&result.bytes).unwrap()[0].name.as_deref(),
            Some("F0")
        );
    }
}
fn eligibility(base: &[u8]) -> PreserveDecision {
    let decoded = HwpxDecoder::decode(base).unwrap();
    let package = RawPackage::read(base).unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &specs(base)).unwrap();
    plan(
        base,
        &decoded,
        &package,
        &text,
        &CellApplyPlan { edits: vec![], ignored: 0, skipped_guarded: vec![] },
    )
    .unwrap()
}
// 이것을 실패시키는 것: 대상 t만 검사하고 흐름의 앞뒤 범위 표지를 무시.
#[test]
fn inline_attributes_and_covering_ranges_refuse() {
    let base = package::splice(
        &encode(vec![paragraph("□")]),
        "<hp:t>□</hp:t>",
        r#"<hp:t charStyleIDRef="0">□</hp:t>"#,
    );
    assert!(
        matches!(eligibility(&base), PreserveDecision::Ineligible(reason) if reason.contains("attribute on t"))
    );
    let covered = package::splice(
        &encode(vec![paragraph("□")]),
        "<hp:t>□</hp:t>",
        r##"<hp:t><hp:markpenBegin color="#FFFF00"/></hp:t><hp:t>□</hp:t><hp:t><hp:markpenEnd/></hp:t>"##,
    );
    assert!(
        matches!(eligibility(&covered),PreserveDecision::Ineligible(reason) if reason.starts_with("section=0 path="))
    );
    for inner in [
        r##"<hp:t><hp:markpenBegin color="#FFFF00"/></hp:t><hp:t>□</hp:t><hp:t><hp:markpenEnd/></hp:t>"##,
        r#"<hp:t><hp:insertBegin id="100"/></hp:t><hp:t>□</hp:t><hp:t><hp:insertEnd id="100"/></hp:t>"#,
        r#"<hp:t><hp:deleteBegin id="100"/></hp:t><hp:t>□</hp:t><hp:t><hp:deleteEnd id="100"/></hp:t>"#,
        "<hp:t><hp:markpenBegin/></hp:t><hp:t>□</hp:t>",
        "<hp:t><hp:markpenBegin/><hp:markpenBegin/><hp:markpenEnd/></hp:t><hp:t>□</hp:t>",
        "<hp:t><hp:markpenEnd/></hp:t><hp:t>□</hp:t>",
    ] {
        let base = package::splice(&encode(vec![paragraph("□")]), "<hp:t>□</hp:t>", inner);
        assert!(matches!(eligibility(&base), PreserveDecision::Ineligible(_)), "{inner}");
        let decoded = HwpxDecoder::decode(&base).unwrap();
        let raw = RawPackage::read(&base).unwrap();
        let slot =
            decoded.source_maps[0].text_slots().iter().find(|s| s.original_text == "□").unwrap();
        let edit = StampSourceEdit {
            path: CorePath::new(0, &slot.path),
            outer: outer(slot),
            span: outer(slot),
            replacement: crate::encoder::section::build_clickhere_payload_xml(
                "new",
                "",
                "new",
                999,
                "<hp:t>□</hp:t>",
                "hp",
            ),
            field_ids: vec![999],
        };
        assert!(DerivedFacts::collect(&raw, &decoded).unwrap().test_stamp_source(&edit).is_err());
    }
}
// 이것을 실패시키는 것: UTF-8 길이를 Command에 사용하거나 보조 평면 글자 중간을 자름.
#[test]
fn unicode_spans_and_command_lengths_differ() {
    let base = encode(vec![paragraph("가😀□나")]);
    let spec = specs(&base);
    assert_eq!(spec[0].span, 7..10);
    let result = HwpxStamper::stamp(&base, &spec).unwrap();
    let tree = xml::Element::parse(&package::section_xml(&result.bytes));
    let command = tree
        .descendants("hp:stringParam")
        .into_iter()
        .find(|e| e.attr("name") == Some("Command"))
        .unwrap();
    assert_eq!(command.text, "Clickhere:set:45:Direction:wstring:3:가😀 HelpState:wstring:0:  ");
    let boundaries = crate::inline_text::inline_text_boundaries("hp:t", "é&#xAC00;\r\n□").unwrap();
    assert_eq!(boundaries.text, "é가\n\n□");
    assert_eq!(
        boundaries.boundaries,
        [(0, 0), (1, 1), (3, 3), (6, 11), (7, 12), (8, 13), (11, 16)]
    );
}
// 이것을 실패시키는 것: 접두어 문자열 일치만 확인하거나 생성된 문자열 전체에 replace 적용.
#[test]
fn namespace_aliases_resolve_at_parent() {
    for prefix in ["p", ""] {
        let base = encode(vec![paragraph("□")]);
        let raw = package::section_xml(&base);
        let ns = if prefix.is_empty() { String::new() } else { format!("{prefix}:") };
        let raw = raw
            .replace(
                "xmlns:hp=",
                &format!(
                    "xmlns{}=",
                    if prefix.is_empty() { String::new() } else { format!(":{prefix}") }
                ),
            )
            .replace("hp:", &ns);
        let base = package::with_section(&base, &raw);
        let mut specs = specs(&base);
        specs[0].action = StampAction::Field { name: "A".into(), hint: Some("hp:값".into()) };
        reset();
        let result = HwpxStamper::stamp(&base, &specs).unwrap();
        assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
        let tree = xml::Element::parse(&package::section_xml(&result.bytes));
        let declaration =
            if prefix.is_empty() { "xmlns".to_owned() } else { format!("xmlns:{prefix}") };
        assert_eq!(tree.attr(&declaration), Some("http://www.hancom.co.kr/hwpml/2011/paragraph"));
        assert_eq!(tree.find(&format!("{ns}fieldBegin")).attr("name"), Some("A"));
        assert_eq!(
            tree.descendants(&format!("{ns}stringParam"))
                .into_iter()
                .find(|p| p.attr("name") == Some("Direction"))
                .unwrap()
                .text,
            "hp:값"
        );
    }
}
// 이것을 실패시키는 것: 편집 구역의 tags에 있는 ID만 예약.
#[test]
fn new_ids_avoid_objects_in_sections_without_fields() {
    let mut picture = hwpforge_core::Image::from_path(
        "missing.png",
        HwpUnit::new(1000).unwrap(),
        HwpUnit::new(1000).unwrap(),
    );
    picture.inst_id = Some(hwpforge_core::ObjectId::new(777001));
    let base = encode_sections(vec![
        vec![paragraph("□")],
        vec![Paragraph::with_runs(
            vec![Run::image(picture, CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )],
    ]);
    let raw = package::part(&base, "Contents/section1.xml");
    let (_, source) = XmlSource::read(&raw).unwrap();
    let ranges = source
        .elements()
        .iter()
        .filter(|e| matches!(e.name(), "secPr" | "sz" | "pos"))
        .map(|e| (e.outer(), String::new()))
        .collect();
    let raw = splice(&raw, ranges).unwrap();
    let (_, source) = XmlSource::read(&raw).unwrap();
    let root = source.elements().iter().find(|e| e.name() == "sec").unwrap();
    let inner = &raw[root.inner().unwrap()];
    let raw = format!(
        r#"<hs:sec xmlns:hs="http://www.hancom.co.kr/hwpml/2011/section" xmlns:hp="http://www.hancom.co.kr/hwpml/2011/paragraph" xmlns:hc="http://www.hancom.co.kr/hwpml/2011/core">{inner}</hs:sec>"#
    );

    let base = package::splice_part(
        &base,
        "Contents/section1.xml",
        &package::part(&base, "Contents/section1.xml"),
        &raw,
    );
    let tree = xml::Element::parse(&raw);
    for name in ["hp:secPr", "hp:sz", "hp:pos"] {
        assert_eq!(tree.descendants(name).len(), 0);
    }
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let package = RawPackage::read(&base).unwrap();
    let facts = DerivedFacts::collect(&package, &decoded).unwrap();
    assert!(facts.stamp_ids().unwrap().contains(&777001));
    let result = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
    let tree = xml::Element::parse(&package::section_xml(&result.bytes));
    assert_ne!(tree.find("hp:fieldBegin").attr("id"), Some("777001"));
    let second = xml::Element::parse(&package::part(&result.bytes, "Contents/section1.xml"));
    assert_eq!(second.find("hp:pic").attr("id"), Some("777001"));
    assert_eq!(
        package::part(&base, "Contents/section1.xml"),
        package::part(&result.bytes, "Contents/section1.xml")
    );
}

// 이것을 실패시키는 것: Field 0개 요청도 입장 인코드나 Preview 제거 실행.
#[test]
fn no_fields_returns_original_package() {
    for text in ["plain", "※ □", "□"] {
        reset();
        let base =
            package::append_entry(&encode(vec![paragraph(text)]), "Preview/PrvText.txt", b"keep");
        let specs = specs(&base)
            .into_iter()
            .map(|s| StampSpec { action: StampAction::Ignore, ..s })
            .collect::<Vec<_>>();
        let result = HwpxStamper::stamp_with_diagnostics(&base, &specs).unwrap();
        assert_eq!(result.value.bytes, base);
        assert!(result.encode_warnings.is_empty());
        assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (0, 0));
        assert_eq!(result.value.manifest.source_sha256, result.value.manifest.output_sha256);
    }
    let base = encode(vec![paragraph("※ □")]);
    reset();
    let result = HwpxStamper::stamp_with_diagnostics(&base, &[]).unwrap();
    assert_eq!(result.value.bytes, base);
    assert_eq!(result.value.outcome.skipped_guarded.len(), 1);
    let request = StampRequestV2 {
        schema_version: 2,
        source_sha256: crate::patch::sha256_hex(&base),
        text: vec![],
        cells: vec![],
    };
    let result = HwpxStamper::stamp_v2_with_diagnostics(&base, &request).unwrap();
    assert_eq!(result.value.bytes, base);
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (0, 0));
    assert!(result.encode_warnings.is_empty());
}
// 이것을 실패시키는 것: 둘째 문단의 locator를 첫 문단 대신 보존에 사용.
#[test]
fn synthetic_first_run_uses_reencoding() {
    reset();
    let base = cells_base();
    let original = package::section_xml(&base);
    let (_, source) = XmlSource::read(&original).unwrap();
    let cell = source.elements().iter().find(|e| e.name() == "tc").unwrap();
    let p = source
        .elements()
        .iter()
        .find(|e| e.name() == "p" && contains(&cell.outer(), &e.outer()))
        .unwrap();
    let original_p = &original[p.outer()];
    let base = package::splice(&base, original_p, &format!("{original_p}{original_p}"));
    let raw = package::section_xml(&base);
    let (_, source) = XmlSource::read(&raw).unwrap();
    let cells = source.elements().iter().filter(|e| e.name() == "tc").collect::<Vec<_>>();
    let run = source
        .elements()
        .iter()
        .find(|e| e.name() == "run" && contains(&cells[0].outer(), &e.outer()))
        .unwrap();
    let mut raw = raw.clone();
    raw.replace_range(run.outer(), "");
    let base = package::with_section(&base, &raw);
    let result = HwpxStamper::stamp_v2(&base, &cell_request(&base)).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (0, 1));
    assert_eq!(result.outcome.cells.stamped.len(), 2);
    let tree = xml::Element::parse(&package::section_xml(&result.bytes));
    let paragraphs = tree.descendants("hp:tc")[0].descendants("hp:p");
    assert_eq!(paragraphs.len(), 2);
    assert_eq!(paragraphs[0].descendants("hp:fieldBegin").len(), 1);
    assert_eq!(paragraphs[1].descendants("hp:fieldBegin").len(), 0);
}

// 이것을 실패시키는 것: 출력의 이동한 host run 번호로 원래 중첩 문단을 찾기.
#[test]
fn nested_targets_follow_original_paragraph_coordinates() {
    use hwpforge_core::table::{Table, TableCell, TableRow};
    let width = HwpUnit::new(8000).unwrap();
    let host = Paragraph::with_runs(
        vec![
            Run::text("앞□뒤", CharShapeIndex::new(0)),
            Run::table(
                Table::new(vec![TableRow::new(vec![TableCell::new(
                    vec![paragraph("( )")],
                    width,
                )])]),
                CharShapeIndex::new(0),
            ),
        ],
        ParaShapeIndex::new(0),
    );
    let base = encode(vec![host]);
    reset();
    let result = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
    let tree = xml::Element::parse(&package::section_xml(&result.bytes));
    assert_eq!(tree.find("hp:tc").find("hp:fieldBegin").attr("name"), Some("F1"));
    assert_eq!(crate::HwpxFiller::list_fields(&result.bytes).unwrap().len(), 2);
}
// 이것을 실패시키는 것: 열린 빈 run의 기존 자식을 payload로 덮음.
#[test]
fn empty_cell_wire_shapes_keep_the_first_run() {
    let base = cells_base();
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let mut styles = decoded.style_store.clone();
    for _ in styles.char_shape_count()..8 {
        styles.push_char_shape(crate::HwpxCharShape::default());
    }
    let base = crate::HwpxEncoder::encode(
        &decoded.document.validate().unwrap(),
        &styles,
        &decoded.image_store,
    )
    .unwrap();
    let original = package::section_xml(&base);
    let (_, source) = XmlSource::read(&original).unwrap();
    let table = source.elements().iter().position(|e| e.name() == "tbl").unwrap();
    let sz = source.elements().iter().find(|e| e.name() == "sz" && e.parent() == table).unwrap();
    let tag = &original[sz.outer()];
    let height = xml::attr(tag, "height");
    let base = package::splice(
        &base,
        tag,
        &tag.replace(&format!("height=\"{height}\""), "height=\"4800\""),
    );
    let original = package::section_xml(&base);
    let (_, source) = XmlSource::read(&original).unwrap();
    let cell = source.elements().iter().find(|e| e.name() == "tc").unwrap();
    let paragraph = source
        .elements()
        .iter()
        .find(|e| e.name() == "p" && contains(&cell.outer(), &e.outer()))
        .unwrap();
    let p = &original[paragraph.outer()];
    let base = package::splice(&base, p, &format!("{p}{p}{p}"));
    let raw = package::section_xml(&base);
    let (_, source) = XmlSource::read(&raw).unwrap();
    let cell = source.elements().iter().find(|e| e.name() == "tc").unwrap();
    let run = source
        .elements()
        .iter()
        .find(|e| e.name() == "run" && contains(&cell.outer(), &e.outer()))
        .unwrap();
    for shape in ["<hp:run charPrIDRef=\"7\"/>","<hp:run charPrIDRef=\"7\"></hp:run>","<hp:run charPrIDRef=\"7\"><hp:ctrl><hp:colPr id=\"\" type=\"NEWSPAPER\" layout=\"LEFT\" colCount=\"1\" sameSz=\"1\" sameGap=\"0\"/></hp:ctrl></hp:run>","<hp:run charPrIDRef=\"7\"><hp:ctrl><hp:colPr id=\"\" type=\"NEWSPAPER\" layout=\"LEFT\" colCount=\"1\" sameSz=\"1\" sameGap=\"0\"></hp:colPr></hp:ctrl></hp:run>","<hp:run charPrIDRef=\"7\"><hp:t/></hp:run>","<hp:run charPrIDRef=\"7\"><hp:t>　</hp:t></hp:run>"] {
        let mut raw=raw.clone();raw.replace_range(run.outer(),shape);let base=package::with_section(&base,&raw);reset();
        let result=HwpxStamper::stamp_v2(&base,&cell_request(&base)).unwrap();
        assert_eq!((PRESERVING_APPLIES.get(),REENCODE_APPLIES.get()),(1,0),"{shape}");
        let tree=xml::Element::parse(&package::section_xml(&result.bytes));let run=tree.find("hp:tc").find("hp:run");
        assert_eq!(run.attr("charPrIDRef"),Some("7"));
        assert_eq!(run.descendants("hp:fieldBegin").len(),1);
        let cell=tree.find("hp:tc");let paragraphs=cell.descendants("hp:p");
        assert_eq!(paragraphs.len(),3);
        assert_eq!(paragraphs[0].find("hp:t").text,"입력");
        assert_eq!(paragraphs[1].find("hp:t").text,"");assert_eq!(paragraphs[2].find("hp:t").text,"");
        assert_eq!(paragraphs[1].find("hp:run").attr("charPrIDRef"),Some("0"));
        assert_eq!(paragraphs[2].find("hp:run").attr("charPrIDRef"),Some("0"));
        assert_eq!(tree.find("hp:tbl").find("hp:sz").attr("height"),Some("4800"));
        if shape.contains("colPr") { assert_eq!(run.child_names(),["hp:ctrl","hp:ctrl","hp:t","hp:ctrl"]);assert_eq!(run.find("hp:colPr").attr("colCount"),Some("1")); }
    }
}
// 이것을 실패시키는 것: 보존 적용 오류를 admission으로 되돌리기.
#[test]
fn output_verification_never_falls_back() {
    refusal(|xml| *xml = xml.replace("type=\"CLICK_HERE\"", "type=\"BOOKMARK\""), "field_wire");
    let base = cells_base();
    reset();
    BEFORE_SECTION_WRITE.with(|h| {
        *h.borrow_mut() = Some(|raw| *raw = raw.replace("type=\"CLICK_HERE\"", "type=\"BOOKMARK\""))
    });
    assert!(
        matches!(HwpxStamper::stamp_v2(&base,&cell_request(&base)),Err(StamperError::DeltaMismatch{stage,..}) if stage=="field_wire")
    );
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
}
// 이것을 실패시키는 것: Preview 제거 또는 최종 관련 항목 검증 생략.
#[test]
fn preview_and_unrelated_payloads_follow_plan() {
    let base = package::append_entry(
        &package::append_entry(&encode(vec![paragraph("□")]), "Preview/PrvText.txt", b"preview"),
        "Custom/extra.bin",
        b"keep",
    );
    let base = package::append_entry(&base, "Preview/PrvImage.png", b"preview-image");
    let base = package::append_entry(&base, "Scripts/opaque.bin", b"script");
    let base = package::splice_part(
        &base,
        "Contents/content.hpf",
        "</opf:manifest>",
        r#"<opf:item id="preview-text" href="Preview/PrvText.txt" media-type="text/plain"/><opf:item id="preview-image" href="Preview/PrvImage.png" media-type="image/png"/></opf:manifest>"#,
    );
    let result = HwpxStamper::stamp_with_diagnostics(&base, &specs(&base)).unwrap();
    let output = RawPackage::read(&result.value.bytes).unwrap();
    assert!(!output.entry_paths().any(|p| p.starts_with("Preview/")));
    assert_eq!(output.read_entry("Custom/extra.bin").unwrap(), b"keep");
    assert_eq!(output.read_entry("Scripts/opaque.bin").unwrap(), b"script");
    let descriptor =
        xml::Element::parse(&package::part(&result.value.bytes, "Contents/content.hpf"));
    assert!(!descriptor
        .descendants("opf:item")
        .iter()
        .any(|e| e.attr("id") == Some("preview-text")));
    assert!(!descriptor
        .descendants("opf:item")
        .iter()
        .any(|e| e.attr("id") == Some("preview-image")));
    let EncodeWarning::PreviewRemoved { parts } = &result.encode_warnings[0] else {
        panic!("preview warning")
    };
    assert_eq!(parts, &["Preview/PrvImage.png", "Preview/PrvText.txt"]);
    assert_eq!(
        result.encode_warnings.iter().map(EncodeWarning::code).collect::<Vec<_>>(),
        ["PREVIEW_REMOVED"]
    );
    assert_eq!(
        package::part(&base, "Contents/header.xml"),
        package::part(&result.value.bytes, "Contents/header.xml")
    );
}

// 이것을 실패시키는 것: 구역마다 ID 범위를 다시 시작하거나 이동한 run 위치를 원문으로 사용.
#[test]
fn several_slots_and_sections_use_original_coordinates() {
    let first = Paragraph::with_runs(
        vec![Run::text("□", CharShapeIndex::new(0)), Run::text("( )", CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    let base = encode_sections(vec![vec![first], vec![paragraph("□")]]);
    let base = package::splice(&base, "</hp:run><hp:run charPrIDRef=\"0\">", "");
    reset();
    let result = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
    let a = xml::Element::parse(&package::section_xml(&result.bytes));
    let b = xml::Element::parse(&package::part(&result.bytes, "Contents/section1.xml"));
    assert_eq!(
        a.descendants("hp:fieldBegin").iter().map(|f| f.attr("name")).collect::<Vec<_>>(),
        [Some("F0"), Some("F1")]
    );
    assert_eq!(b.find("hp:fieldBegin").attr("name"), Some("F2"));
    let ids = a
        .descendants("hp:fieldBegin")
        .into_iter()
        .chain(b.descendants("hp:fieldBegin"))
        .map(|f| f.attr("id").unwrap())
        .collect::<HashSet<_>>();
    assert_eq!(ids.len(), 3);
    let mut first = paragraph("□");
    first.layout_cache = Some(cache());
    let mut second = paragraph("( )");
    second.layout_cache = Some(cache());
    let base = encode_caches(vec![first, second]);
    let result = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
    let tree = xml::Element::parse(&package::section_xml(&result.bytes));
    assert_eq!(tree.children[0].find("hp:fieldBegin").attr("name"), Some("F0"));
    assert_eq!(tree.children[1].find("hp:fieldBegin").attr("name"), Some("F1"));
    assert_eq!(tree.descendants("hp:linesegarray").len(), 0);
}
// 이것을 실패시키는 것: 원문 산문 표시를 hint로 바꿈.
#[test]
fn duplicate_old_object_ids_are_not_renumbered() {
    let image = || {
        let mut p = hwpforge_core::Image::from_path(
            "missing.png",
            HwpUnit::new(1000).unwrap(),
            HwpUnit::new(1000).unwrap(),
        );
        p.inst_id = Some(hwpforge_core::ObjectId::new(9));
        Run::image(p, CharShapeIndex::new(0))
    };
    let base = encode(vec![
        paragraph("□"),
        Paragraph::with_runs(vec![image(), image()], ParaShapeIndex::new(0)),
    ]);
    reset();
    let result = HwpxStamper::stamp_with_diagnostics(&base, &specs(&base)).unwrap();
    assert_eq!(PRESERVING_APPLIES.get(), 1);
    let tree = xml::Element::parse(&package::section_xml(&result.value.bytes));
    assert_eq!(
        tree.descendants("hp:pic").iter().map(|e| e.attr("id")).collect::<Vec<_>>(),
        [Some("9"), Some("9")]
    );
    assert_eq!(
        result.encode_warnings.iter().filter(|w| w.code() == "OBJECT_ID_CONFLICT").count(),
        0
    );
}
// 이것을 실패시키는 것: OLE 손실을 Field 대상만으로 제한하거나 무편집에도 손실 검사.
#[test]
fn ignored_ole_does_not_make_other_edits_eligible() {
    let base = package::splice(
        &encode(vec![paragraph("□"), paragraph("")]),
        "<hp:t/>",
        "<hp:ole id=\"99\"/><hp:t/>",
    );
    let error = HwpxStamper::stamp(&base, &specs(&base)).unwrap_err();
    let StamperError::PreservingStampRefused { admission, reason } = error else {
        panic!("missing refusal")
    };
    assert!(reason.starts_with("document: "));
    assert!(reason.contains("unproven input decode loss"));
    assert!(matches!(*admission, StamperError::NotRoundTripSafe { .. }));
    let ignored = specs(&base)
        .into_iter()
        .map(|s| StampSpec { action: StampAction::Ignore, ..s })
        .collect::<Vec<_>>();
    assert_eq!(HwpxStamper::stamp(&base, &ignored).unwrap().bytes, base);
}
// 이것을 실패시키는 것: 요청 검사보다 입장 검사를 먼저 실행.
#[test]
fn request_errors_precede_admission() {
    let base =
        package::append_entry(&encode(vec![paragraph("□ ( )")]), "Custom/extra.bin", b"keep");
    let mut fields = specs(&base);
    fields[1].action = fields[0].action.clone();
    reset();
    assert!(
        matches!(HwpxStamper::stamp(&base,&fields),Err(StamperError::Stamp(super::super::StampError::DuplicateName{name})) if name=="F0")
    );
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (0, 0));
}
// 이것을 실패시키는 것: source slot의 텍스트/범위 모순을 정상 자격 탈락으로 바꿈.
#[test]
fn contradictory_source_records_are_invariants() {
    let base = encode(vec![paragraph("□")]);
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    let part = "Contents/section0.xml";
    let xml = package::section_xml(&base);
    let path = specs(&base)[0].path.clone();
    decoded.source_maps[0].text_slots_mut()[0].original_text = "다름".into();
    assert!(matches!(
        check_target(&decoded, 0, part, &xml, &path, "□"),
        Err(StamperError::Invariant { .. })
    ));
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    decoded.source_maps[0]
        .set_node_ranges(&CorePath::new(0, &path), std::iter::once(0..1).collect());
    assert!(matches!(
        check_target(&decoded, 0, part, &xml, &path, "□"),
        Err(StamperError::Invariant { .. })
    ));
}
// 이것을 실패시키는 것: 투영 대응 실패를 Invariant로 반환.
#[test]
fn boundary_mismatch_is_ineligible_not_invariant() {
    let base = encode(vec![paragraph("□")]);
    crate::inline_text::CHANGE_PROJECTION.set(true);
    assert!(
        matches!(eligibility(&base),PreserveDecision::Ineligible(reason) if reason.contains("projected text differs"))
    );
}

// 이것을 실패시키는 것: 출력 ZIP 읽기 실패에서 재인코드로 되돌리기.
#[test]
fn output_package_failure_does_not_reencode() {
    let base = encode(vec![paragraph("□")]);
    reset();
    BEFORE_PACKAGE_CHECK.with(|h| *h.borrow_mut() = Some(|bytes| bytes.clear()));
    assert!(
        matches!(HwpxStamper::stamp(&base,&specs(&base)),Err(StamperError::DeltaMismatch{stage,..}) if stage=="package")
    );
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
}

fn field_xml(kind: &str, params: &[(&str, &str)], display: &str) -> String {
    format!("<hp:ctrl><hp:fieldBegin id=\"900\" type=\"{kind}\" name=\"old\" editable=\"0\" dirty=\"0\" zorder=\"0\" fieldid=\"1\"><hp:parameters cnt=\"{}\">{}</hp:parameters></hp:fieldBegin></hp:ctrl><hp:t>{display}</hp:t><hp:ctrl><hp:fieldEnd beginIDRef=\"900\" fieldid=\"1\"/></hp:ctrl>",params.len(),params.iter().map(|(k,v)|format!("<hp:stringParam name=\"{k}\">{v}</hp:stringParam>")).collect::<String>())
}
// 이것을 실패시키는 것: Stamp의 touched/seeds를 비우거나 기존 Text의 t-inner 제약을 완화.
#[test]
fn stored_calculation_refuses_same_table() {
    let base = cells_base();
    let raw = package::section_xml(&base);
    let (_, source) = XmlSource::read(&raw).unwrap();
    let cells = source.elements().iter().filter(|e| e.name() == "tc").collect::<Vec<_>>();
    let t = source
        .elements()
        .iter()
        .find(|e| e.name() == "t" && contains(&cells[1].outer(), &e.outer()))
        .unwrap();
    let mut changed = raw.clone();
    changed.replace_range(
        t.outer(),
        &field_xml("FORMULA", &[("Formula", "=SUM(LEFT)"), ("LastResult", "0")], "0"),
    );
    let base = package::with_section(&base, &changed);
    let decoded = HwpxDecoder::decode(&base).unwrap();
    assert_eq!(decoded.warnings.iter().filter(|w| w.is_content_loss()).count(), 0);
    let package = RawPackage::read(&base).unwrap();
    let mut request = cell_request(&base);
    request.cells.truncate(1);
    let cells = super::super::apply_cells::preflight_cells(
        &decoded.document,
        &request.cells,
        &HashSet::new(),
    )
    .unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &[]).unwrap();
    assert!(
        matches!(plan(&base,&decoded,&package,&text,&cells).unwrap(),PreserveDecision::Ineligible(reason) if reason.starts_with("document:"))
    );
}
// 이것을 실패시키는 것: 편집 구역에 있는 저장된 쪽 결과만 검사.
#[test]
fn document_wide_page_results_block_stamp() {
    let cross = field_xml(
        "CROSSREF",
        &[
            ("RefType", "TARGET_BOOKMARK"),
            ("RefContentType", "OBJECT_TYPE_PAGE"),
            ("RefPath", "?mark;"),
            ("Command", "?mark;6;0;0;0;"),
        ],
        "3",
    );
    for result in ["<hp:ctrl><hp:autoNum num=\"1\" numType=\"TOTAL_PAGE\"><hp:autoNumFormat type=\"DIGIT\" userChar=\"\" prefixChar=\"\" suffixChar=\"\" supscript=\"0\"/></hp:autoNum></hp:ctrl>".to_string(),format!("<hp:bookmark name=\"mark\"/>{cross}")] {
        let base=encode_sections(vec![vec![paragraph("□")],vec![paragraph("result")]]);
        let base=package::splice_part(&base,"Contents/section1.xml","<hp:t>result</hp:t>",&result);
        assert!(matches!(eligibility(&base),PreserveDecision::Ineligible(reason) if reason.starts_with("document:")));
    }
}
fn cache() -> hwpforge_core::layout::LayoutCache {
    let mut line = hwpforge_core::layout::LineSeg::default();
    line.vertpos = 1234;
    line.vertsize = 1000;
    line.textheight = 1000;
    line.baseline = 850;
    line.horzsize = 40000;
    hwpforge_core::layout::LayoutCache::new(vec![line])
}
fn encode_caches(paragraphs: Vec<Paragraph>) -> Vec<u8> {
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(paragraphs, Default::default()));
    let mut store = crate::HwpxStyleStore::with_default_fonts("함초롬돋움");
    store.push_char_shape(crate::HwpxCharShape::default());
    store.push_para_shape(crate::HwpxParaShape::default());
    crate::HwpxEncoder::encode_with_options(
        &doc.validate().unwrap(),
        &store,
        &Default::default(),
        crate::EncodeOptions::default().with_emit_layout_cache(true),
    )
    .unwrap()
}
// 이것을 실패시키는 것: 표시 폭이 같다는 이유로 자기 문단의 cache를 보존.
#[test]
fn equal_width_marker_still_drops_own_cache() {
    let mut p = paragraph("( )");
    p.layout_cache = Some(cache());
    let base = encode_caches(vec![paragraph("lead"), p]);
    assert_eq!(
        xml::Element::parse(&package::section_xml(&base)).descendants("hp:linesegarray").len(),
        1
    );
    let result = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
    assert_eq!(
        xml::Element::parse(&package::section_xml(&result.bytes))
            .descendants("hp:linesegarray")
            .len(),
        0
    );
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    let xml = package::section_xml(&base);
    let inventory =
        hwpforge_core::field_inventory::FieldInventory::from_sections(decoded.document.sections());
    decoded.source_maps[0].prove_cache_text_tail(&xml, &inventory, 0);
    let package = RawPackage::read(&base).unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &specs(&base)).unwrap();
    let PreserveDecision::Eligible(plan) = plan(
        &base,
        &decoded,
        &package,
        &text,
        &CellApplyPlan { edits: vec![], ignored: 0, skipped_guarded: vec![] },
    )
    .unwrap() else {
        panic!("ineligible")
    };
    let out = apply(&base, &decoded, package, plan).unwrap().bytes;
    assert_eq!(
        xml::Element::parse(&package::section_xml(&out)).descendants("hp:linesegarray").len(),
        0
    );
}
// 이것을 실패시키는 것: 그림 캡션 방문을 생략하거나 모든 cache를 비교에서 지움.
#[test]
fn image_caption_cache_is_part_of_delta() {
    let mut cap = paragraph("□");
    cap.layout_cache = Some(cache());
    let picture = hwpforge_core::Image::from_path(
        "missing.png",
        HwpUnit::new(1000).unwrap(),
        HwpUnit::new(1000).unwrap(),
    )
    .with_caption(hwpforge_core::Caption::new(vec![cap], Default::default()));
    let mut host = Paragraph::with_runs(
        vec![Run::image(picture, CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    host.layout_cache = Some(cache());
    let mut prefix = paragraph("before");
    prefix.layout_cache = Some(cache());
    let mut tail = paragraph("after");
    tail.layout_cache = Some(cache());
    let base = encode_caches(vec![prefix, host, tail]);
    reset();
    let result = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
    assert_eq!(PRESERVING_APPLIES.get(), 1);
    let tree = xml::Element::parse(&package::section_xml(&result.bytes));
    assert_eq!(tree.find("hp:pic").find("hp:caption").descendants("hp:linesegarray").len(), 0);
    assert_eq!(tree.children[0].find("hp:lineseg").attr("vertpos"), Some("1234"));
}
// 이것을 실패시키는 것: 원문 산문 표시를 hint로 바꿈.
#[test]
fn untouched_loss_has_exact_evidence() {
    let base = encode(vec![paragraph("old"), paragraph("□")]);
    let field = crate::encoder::section::build_clickhere_payload_xml(
        "hint",
        "",
        "old",
        900,
        "<hp:t charStyleIDRef='0'>old</hp:t>",
        "hp",
    );
    let base = package::splice(&base, "<hp:t>old</hp:t>", &field);
    reset();
    let result = HwpxStamper::stamp_with_diagnostics(&base, &specs(&base)).unwrap();
    assert_eq!(PRESERVING_APPLIES.get(), 1);
    assert_eq!(result.decode_warnings.iter().filter(|w| w.is_content_loss()).count(), 1);
    assert!(package::section_xml(&result.value.bytes)
        .as_bytes()
        .windows(field.len())
        .any(|w| w == field.as_bytes()));
}
// 이것을 실패시키는 것: source outer와 손실 증거의 겹침 검사 생략.
#[test]
fn overlapping_loss_refuses_stamp() {
    let base = package::splice(
        &encode(vec![paragraph("□")]),
        "<hp:t>□</hp:t>",
        "<hp:t charStyleIDRef='0'>□</hp:t>",
    );
    assert!(
        matches!(eligibility(&base),PreserveDecision::Ineligible(reason) if reason.contains("paragraphs[0].runs[0].text"))
    );
    let base = encode(vec![paragraph("□")]);
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let package = RawPackage::read(&base).unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &specs(&base)).unwrap();
    let PreserveDecision::Eligible(plan) = plan(
        &base,
        &decoded,
        &package,
        &text,
        &CellApplyPlan { edits: vec![], ignored: 0, skipped_guarded: vec![] },
    )
    .unwrap() else {
        panic!("ineligible")
    };
    let target = &plan.sections[0].targets[0];
    let (span, replacement) = &plan.sections[0].replacements[0];
    let edits = [StampSourceEdit {
        path: target.path.clone(),
        outer: target.outer.clone(),
        span: span.clone(),
        replacement: replacement.clone(),
        field_ids: target.fields.iter().map(|f| f.id).collect(),
    }];
    let facts = DerivedFacts::collect(&package, &decoded).unwrap();
    let edits: Vec<_> = edits.iter().map(|e| facts.test_stamp_source(e).unwrap()).collect();
    let derived = [DerivedEdit::Stamp { section: 0, edits: &edits }];
    let effects = facts.effects(&derived).unwrap();
    assert!(effects
        .check_preserved_loss(0, &target.outer, &decoded.source_maps[0].source_digest)
        .is_err());
}
// 이것을 실패시키는 것: 원본 구역의 fill 보존 정보 사전 검사 삭제.
#[test]
fn unfillable_source_section_is_ineligible() {
    let base = encode(vec![paragraph("old"), paragraph("□")]);
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    let package = RawPackage::read(&base).unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &specs(&base)).unwrap();
    decoded.source_maps[0].text_slots_mut()[0].path = "missing original slot".into();
    reset();
    assert!(
        matches!(plan(&base,&decoded,&package,&text,&CellApplyPlan{edits:vec![],ignored:0,skipped_guarded:vec![]}).unwrap(),PreserveDecision::Ineligible(reason) if reason.starts_with("part="))
    );
    assert_eq!(SECTION_SPLICES.get(), 0);
}
// 이것을 실패시키는 것: 입력 한도 대신 출력 한도 검사를 생략하거나 출력 실패를 Codec으로 반환.
#[test]
fn output_size_failure_does_not_reencode() {
    let base = encode(vec![paragraph("□")]);
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let package = RawPackage::read(&base).unwrap();
    let mut text = specs(&base);
    text[0].action = StampAction::Field { name: "A".into(), hint: Some("x".repeat(16384)) };
    let text = super::super::apply::preflight_text(&decoded.document, &text).unwrap();
    let PreserveDecision::Eligible(plan) = plan(
        &base,
        &decoded,
        &package,
        &text,
        &CellApplyPlan { edits: vec![], ignored: 0, skipped_guarded: vec![] },
    )
    .unwrap() else {
        panic!("ineligible")
    };
    reset();
    let max_entry =
        package.entry_paths().map(|p| package.read_entry(p).unwrap().len()).max().unwrap() as u64;
    assert!(
        matches!(apply_capped(&base,&decoded,package,plan,max_entry,1_000_000),Err(StamperError::DeltaMismatch{stage,..}) if stage=="package")
    );
    assert_eq!(REENCODE_APPLIES.get(), 0);
}
// 이것을 실패시키는 것: 앞 구역의 plan 직후 치환을 시작.
#[test]
fn eligibility_finishes_before_any_section_write() {
    use hwpforge_core::table::{Table, TableCell, TableRow};
    let width = HwpUnit::new(8000).unwrap();
    let cell_host = Paragraph::with_runs(
        vec![Run::table(
            Table::new(vec![TableRow::new(vec![
                TableCell::new(vec![paragraph("")], width),
                TableCell::new(vec![paragraph("")], width),
            ])]),
            CharShapeIndex::new(0),
        )],
        ParaShapeIndex::new(0),
    );
    let base = encode_sections(vec![vec![paragraph("□")], vec![cell_host]]);
    let xml = package::part(&base, "Contents/section1.xml");
    let (_, source) = XmlSource::read(&xml).unwrap();
    let cell = source.elements().iter().find(|e| e.name() == "tc").unwrap();
    let run = source
        .elements()
        .iter()
        .find(|e| e.name() == "run" && contains(&cell.outer(), &e.outer()))
        .unwrap();
    let mut xml = xml.clone();
    xml.replace_range(run.outer(), "");
    let base = package::splice_part(
        &base,
        "Contents/section1.xml",
        &package::part(&base, "Contents/section1.xml"),
        &xml,
    );
    let mut request = cell_request(&base);
    request.text = specs(&base);
    reset();
    let result = HwpxStamper::stamp_v2(&base, &request).unwrap();
    assert_eq!(result.outcome.text.stamped.len(), 1);
    assert_eq!(
        (PRESERVING_APPLIES.get(), REENCODE_APPLIES.get(), SECTION_SPLICES.get()),
        (0, 1, 0)
    );
}

// 이것을 실패시키는 것: 원문 산문 표시를 hint로 바꿈.
#[test]
fn stamp_again_preserves_existing_fields() {
    let base = encode(vec![paragraph("□"), paragraph("※ □")]);
    let mut first = specs(&base);
    first[1].action = StampAction::Ignore;
    let first = HwpxStamper::stamp(&base, &first).unwrap();
    let old = xml::Element::parse(&package::section_xml(&first.bytes));
    let old_id = old.find("hp:fieldBegin").attr("id").unwrap();
    let mut second = specs(&first.bytes);
    second[0].action = StampAction::Field { name: "new".into(), hint: Some("추가".into()) };
    reset();
    let second = HwpxStamper::stamp(&first.bytes, &second).unwrap();
    assert_eq!(PRESERVING_APPLIES.get(), 1);
    let tree = xml::Element::parse(&package::section_xml(&second.bytes));
    assert_eq!(tree.descendants("hp:fieldBegin")[0].attr("id"), Some(old_id));
    assert_eq!(
        tree.descendants("hp:fieldBegin").iter().map(|f| f.attr("name")).collect::<Vec<_>>(),
        [Some("F0"), Some("new")]
    );
    let filled = crate::HwpxFiller::fill(
        &second.bytes,
        &BTreeMap::from([("F0".into(), "먼저".into()), ("new".into(), "나중".into())]),
    )
    .unwrap();
    assert_eq!(
        crate::HwpxFiller::list_fields(&filled.bytes)
            .unwrap()
            .iter()
            .map(|f| f.current.as_str())
            .collect::<Vec<_>>(),
        ["먼저", "나중"]
    );
}
// 이것을 실패시키는 것: t의 이름공간 선언 속성 거부 삭제.
#[test]
fn child_only_namespace_is_not_inherited() {
    let base = package::splice(
        &encode(vec![paragraph("□")]),
        "<hp:t>□</hp:t>",
        "<p:t xmlns:p=\"http://www.hancom.co.kr/hwpml/2011/paragraph\">□</p:t>",
    );
    assert!(
        matches!(eligibility(&base),PreserveDecision::Ineligible(reason) if reason.contains("attribute on t"))
    );
    let base = package::splice(
        &encode(vec![paragraph("□")]),
        "<hp:run charPrIDRef=\"0\">",
        "<hp:run xmlns:hp=\"urn:foreign\" charPrIDRef=\"0\">",
    );
    if HwpxDecoder::decode(&base).is_ok() {
        assert!(matches!(eligibility(&base), PreserveDecision::Ineligible(_)));
    }
}
// 이것을 실패시키는 것: 대상 t 자신의 이름공간 대조 삭제.
#[test]
fn text_outside_the_paragraph_namespace_uses_reencoding() {
    let plain = package::splice(&encode(vec![paragraph("□")]), "<hp:t>□</hp:t>", "<t>□</t>");
    let foreign = package::splice(
        &package::splice(&plain, "<t>□</t>", "<zz:t>□</zz:t>"),
        "<hs:sec ",
        "<hs:sec xmlns:zz=\"urn:foreign\" ",
    );
    for base in [plain, foreign] {
        assert!(
            matches!(eligibility(&base), PreserveDecision::Ineligible(reason) if reason.contains("text element outside the paragraph namespace"))
        );
        reset();
        let stamped = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
        assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (0, 1));
        assert_eq!(crate::HwpxFiller::list_fields(&stamped.bytes).unwrap()[0].current, "□");
    }
}
// 이것을 실패시키는 것: 통째로 바꾸는 run 의 이름공간 선언을 조각이 물려받는다고 보기.
#[test]
fn replaced_empty_run_must_carry_its_own_namespace() {
    let declared = " xmlns:p=\"http://www.hancom.co.kr/hwpml/2011/paragraph\"";
    let base = package::splice(
        &cells_base(),
        "<hp:run charPrIDRef=\"0\"><hp:t/></hp:run>",
        &format!("<p:run{declared} charPrIDRef=\"0\"/>"),
    );
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let raw = RawPackage::read(&base).unwrap();
    let mut request = cell_request(&base);
    request.cells.truncate(1);
    let cells = super::super::apply_cells::preflight_cells(
        &decoded.document,
        &request.cells,
        &HashSet::new(),
    )
    .unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &[]).unwrap();
    let PreserveDecision::Eligible(plan) = plan(&base, &decoded, &raw, &text, &cells).unwrap()
    else {
        panic!("ineligible")
    };
    let target = &plan.sections[0].targets[0];
    let (span, replacement) = &plan.sections[0].replacements[0];
    assert_eq!(*span, target.outer);
    let facts = DerivedFacts::collect(&raw, &decoded).unwrap();
    for (replacement, accepted) in
        [(replacement.clone(), true), (replacement.replace(declared, ""), false)]
    {
        let edit = StampSourceEdit {
            path: target.path.clone(),
            outer: target.outer.clone(),
            span: span.clone(),
            replacement,
            field_ids: vec![target.fields[0].id],
        };
        assert_eq!(facts.test_stamp_source(&edit).is_ok(), accepted);
    }
}
// 이것을 실패시키는 것: 열린 run 안에 넣는 조각을 run 바깥의 이름공간으로 풀기.
#[test]
fn insertion_in_an_open_run_uses_the_namespace_it_declares() {
    let base = package::splice(
        &cells_base(),
        "<hp:run charPrIDRef=\"0\"><hp:t/></hp:run>",
        "<p:run xmlns:p=\"http://www.hancom.co.kr/hwpml/2011/paragraph\" charPrIDRef=\"0\"></p:run>",
    );
    let mut request = cell_request(&base);
    request.cells.truncate(1);
    reset();
    let stamped = HwpxStamper::stamp_v2(&base, &request).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
    let tree = xml::Element::parse(&package::section_xml(&stamped.bytes));
    assert_eq!(tree.find("p:run").child_names(), ["p:ctrl", "p:t", "p:ctrl"]);
}
// 이것을 실패시키는 것: 원문 지도가 없는 구역의 슬롯 색인을 검사 없이 꺼내기.
#[test]
fn a_section_without_a_source_map_is_ineligible() {
    let base = encode(vec![paragraph("□")]);
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    decoded.source_maps.clear();
    let text = super::super::apply::preflight_text(&decoded.document, &specs(&base)).unwrap();
    let cells = CellApplyPlan { edits: vec![], ignored: 0, skipped_guarded: vec![] };
    let raw = RawPackage::read(&base).unwrap();
    assert!(
        matches!(plan(&base, &decoded, &raw, &text, &cells).unwrap(), PreserveDecision::Ineligible(reason) if reason.contains("missing original source map"))
    );
}
// 이것을 실패시키는 것: XML 공백뿐인 산문 안내문을 빈 안내문으로 정리하지 않기.
#[test]
fn blank_prose_hints_read_back_as_empty() {
    let base = encode(vec![paragraph("□")]);
    for hint in ["", " ", "   ", "\t", "\r\n", " \u{1}"] {
        let mut requested = specs(&base);
        requested[0].action = StampAction::Field { name: "성명".into(), hint: Some(hint.into()) };
        reset();
        let stamped = HwpxStamper::stamp(&base, &requested).unwrap();
        assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0), "{hint:?}");
        let tree = xml::Element::parse(&package::section_xml(&stamped.bytes));
        let values = tree.descendants("hp:stringParam");
        let text = |name| &values.iter().find(|e| e.attr("name") == Some(name)).unwrap().text;
        assert_eq!(text("Direction"), "");
        assert_eq!(text("Command"), "Clickhere:set:42:Direction:wstring:0: HelpState:wstring:0:  ");
        assert_eq!(crate::HwpxFiller::list_fields(&stamped.bytes).unwrap()[0].current, "□");
    }
}
// 이것을 실패시키는 것: 칸 t의 인라인 허용 목록 검사 생략.
#[test]
fn highlighted_blank_cell_text_refuses() {
    let base = cells_base();
    let raw = package::section_xml(&base);
    let (_, source) = XmlSource::read(&raw).unwrap();
    let cell = source.elements().iter().find(|e| e.name() == "tc").unwrap();
    let t = source
        .elements()
        .iter()
        .find(|e| e.name() == "t" && contains(&cell.outer(), &e.outer()))
        .unwrap();
    let mut raw = raw.clone();
    raw.replace_range(t.outer(), "<hp:t><hp:markpenBegin color=\"#FFFF00\"/>　</hp:t>");
    let base = package::with_section(&base, &raw);
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let package = RawPackage::read(&base).unwrap();
    let request = cell_request(&base);
    let cells = super::super::apply_cells::preflight_cells(
        &decoded.document,
        &request.cells,
        &HashSet::new(),
    )
    .unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &[]).unwrap();
    assert!(
        matches!(plan(&base,&decoded,&package,&text,&cells).unwrap(),PreserveDecision::Ineligible(reason) if reason.contains("table=0 row=0 col=0") && reason.ends_with("\"hp:markpenBegin\""))
    );
}
// 이것을 실패시키는 것: 첫 run을 바꾸며 뒤 빈 run의 글자 모양까지 합침.
#[test]
fn trailing_run_keeps_its_char_shape() {
    let base = cells_base();
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let mut store = decoded.style_store.clone();
    for _ in store.char_shape_count()..10 {
        store.push_char_shape(crate::HwpxCharShape::default());
    }
    let base = crate::HwpxEncoder::encode(
        &decoded.document.validate().unwrap(),
        &store,
        &decoded.image_store,
    )
    .unwrap();
    let raw = package::section_xml(&base);
    let (_, source) = XmlSource::read(&raw).unwrap();
    let cell = source.elements().iter().find(|e| e.name() == "tc").unwrap();
    let run = source
        .elements()
        .iter()
        .find(|e| e.name() == "run" && contains(&cell.outer(), &e.outer()))
        .unwrap();
    let mut raw = raw.clone();
    raw.replace_range(run.outer(), "<hp:run charPrIDRef=\"7\"/><hp:run charPrIDRef=\"9\"/>");
    let base = package::with_section(&base, &raw);
    reset();
    let result = HwpxStamper::stamp_v2(&base, &cell_request(&base)).unwrap();
    assert_eq!(PRESERVING_APPLIES.get(), 1);
    let tree = xml::Element::parse(&package::section_xml(&result.bytes));
    let runs = tree.find("hp:tc").find("hp:p").descendants("hp:run");
    assert_eq!(
        runs.iter().map(|r| r.attr("charPrIDRef")).collect::<Vec<_>>(),
        [Some("7"), Some("9")]
    );
    assert_eq!(runs[0].descendants("hp:fieldBegin").len(), 1);
    assert_eq!(runs[1].children.len(), 0);
}
// 이것을 실패시키는 것: header 재배정 필요 또는 표현할 수 없는 FIXED 치수를 보존.
#[test]
fn header_and_measure_limits_precede_splice() {
    let base = encode(vec![paragraph("□")]);
    let mut package = RawPackage::read(&base).unwrap();
    let header = package.read_text_entry("Contents/header.xml").unwrap();
    let mut head: crate::schema::header::HxHead = crate::decoder::xml_from_str(&header).unwrap();
    head.ref_list.as_mut().unwrap().para_properties.as_mut().unwrap().items[0].switches[0]
        .default = None;
    #[allow(clippy::disallowed_methods)]
    let header = quick_xml::se::to_string(&head).unwrap();
    package.replace_text_entry(
        "Contents/header.xml",
        crate::wire_xml::normalize_attr_control_whitespace(&header).into_owned(),
    );
    let base = package.write().unwrap();
    reset();
    assert!(
        matches!(eligibility(&base),PreserveDecision::Ineligible(reason) if reason.contains("header"))
    );
    assert_eq!(SECTION_SPLICES.get(), 0);
    let base = encode(vec![paragraph("□")]);
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    let shape = decoded.style_store.para_shape_mut(ParaShapeIndex::new(0)).unwrap();
    shape.line_spacing = 2001;
    shape.line_spacing_type = hwpforge_foundation::LineSpacingType::Fixed;
    let text = super::super::apply::preflight_text(&decoded.document, &specs(&base)).unwrap();
    let package = RawPackage::read(&base).unwrap();
    assert!(
        matches!(plan(&base,&decoded,&package,&text,&CellApplyPlan{edits:vec![],ignored:0,skipped_guarded:vec![]}).unwrap(),PreserveDecision::Ineligible(reason) if reason.contains("lineSpacing"))
    );
    assert_eq!(SECTION_SPLICES.get(), 0);
}
// 이것을 실패시키는 것: 원문 산문 표시를 hint로 바꿈.
#[test]
fn unfillable_existing_field_keeps_neighbor_stampable() {
    let field = crate::encoder::section::build_clickhere_payload_xml(
        "hint",
        "",
        "old",
        900,
        "<hp:t>A</hp:t><hp:t>B</hp:t>",
        "hp",
    );
    let base = package::splice(
        &encode(vec![paragraph("old"), paragraph("□")]),
        "<hp:t>old</hp:t>",
        &field,
    );
    reset();
    let result = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
    assert!(package::section_xml(&result.bytes)
        .as_bytes()
        .windows(field.len())
        .any(|w| w == field.as_bytes()));
    assert_eq!(
        crate::HwpxFiller::list_fields(&result.bytes)
            .unwrap()
            .iter()
            .map(|f| f.fillable)
            .collect::<Vec<_>>(),
        [false, true]
    );
}
// 이것을 실패시키는 것: 원문 산문 표시를 hint로 바꿈.
#[test]
fn preserving_and_reencoding_agree_on_plain_text_and_cells() {
    let base = encode(vec![paragraph("앞□뒤")]);
    let fields = specs(&base);
    reset();
    let preserving = HwpxStamper::stamp(&base, &fields).unwrap();
    let fallback = package::splice(&base, "<hp:t>앞□뒤</hp:t>", "<hp:t><![CDATA[앞□뒤]]></hp:t>");
    assert_eq!(
        HwpxDecoder::decode(&base).unwrap().document,
        HwpxDecoder::decode(&fallback).unwrap().document
    );
    let reencoded = HwpxStamper::stamp(&fallback, &fields).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 1));
    assert_eq!(
        HwpxDecoder::decode(&preserving.bytes).unwrap().document,
        HwpxDecoder::decode(&reencoded.bytes).unwrap().document
    );
    let base = cells_base();
    let raw = package::section_xml(&base);
    let (_, source) = XmlSource::read(&raw).unwrap();
    let cell = source.elements().iter().find(|e| e.name() == "tc").unwrap();
    let run = source
        .elements()
        .iter()
        .find(|e| e.name() == "run" && contains(&cell.outer(), &e.outer()))
        .unwrap();
    let mut raw = raw.clone();
    raw.replace_range(run.outer(), "");
    let fallback = package::with_section(&base, &raw);
    reset();
    let preserving = HwpxStamper::stamp_v2(&base, &cell_request(&base)).unwrap();
    let reencoded = HwpxStamper::stamp_v2(&fallback, &cell_request(&fallback)).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 1));
    assert_eq!(
        HwpxDecoder::decode(&preserving.bytes).unwrap().document,
        HwpxDecoder::decode(&reencoded.bytes).unwrap().document
    );
}

// 이것을 실패시키는 것: 개별 wire 속성·파라미터 값·종류·이름공간·경계 순서 검사 삭제.
#[test]
fn rejects_invalid_new_field_wire() {
    thread_local! {static CHANGE:std::cell::RefCell<Option<(&'static str,&'static str)>>=const{std::cell::RefCell::new(None)};}
    fn alter(xml: &mut String) {
        CHANGE.with(|c| {
            let (from, to) = c.borrow_mut().take().unwrap();
            assert!(xml.contains(from));
            *xml = xml.replace(from, to);
        });
    }
    for change in [
        ("<hp:t>□</hp:t>", "<zz:t>□</zz:t>"),
        ("name=\"F0\" editable=", "name=\"other\" editable="),
        ("type=\"CLICK_HERE\"", "type=\"BOOKMARK\""),
        ("dirty=\"0\" zorder=\"-1\"", "dirty=\"1\" zorder=\"-1\""),
        ("zorder=\"-1\" fieldid=", "zorder=\"0\" fieldid="),
        ("parameters cnt=\"3\"", "parameters cnt=\"2\""),
        ("name=\"Prop\">9", "name=\"Prop\">8"),
        ("name=\"Direction\">가😀", "name=\"Direction\">다름"),
        ("Direction:wstring:3:", "Direction:wstring:2:"),
        ("Clickhere:set:", "Clickhere:get:"),
        ("HelpState:wstring:0:", "HelpState:wstring:1:"),
        ("HelpState:wstring:0:  ", "HelpState:wstring:0: x"),
        ("</hp:parameters>", "<hp:stringParam name=\"extra\">x</hp:stringParam></hp:parameters>"),
        (
            "<hp:integerParam name=\"Prop\">9</hp:integerParam>",
            "<hp:stringParam name=\"Prop\">9</hp:stringParam>",
        ),
        ("<hp:parameters cnt=\"3\"", "<hp:parameters xmlns:hp=\"urn:foreign\" cnt=\"3\""),
    ] {
        CHANGE.with(|c| *c.borrow_mut() = Some(change));
        refusal(alter, "field_wire");
    }
    refusal(
        |xml| {
            let at = xml.find("<hp:fieldBegin ").unwrap();
            let id = xml::attr(&xml[at..], "id").to_owned();
            *xml = xml.replacen("<hp:p id=\"0\"", &format!("<hp:p id=\"{id}\""), 1);
        },
        "field_wire",
    );
    refusal(
        |xml| {
            let at = xml.find("<hp:fieldEnd ").unwrap();
            let end = at + xml[at..].find("/>").unwrap() + 2;
            let duplicate = xml[at..end].to_owned();
            let at = xml.find("</hp:run>").unwrap();
            xml.insert_str(at, &format!("<hp:ctrl>{duplicate}</hp:ctrl>"));
        },
        "field_wire",
    );
    refusal(
        |xml| {
            *xml = xml
                .replace("Clickhere:set:45:", "Clickhere:set:46:")
                .replace("HelpState:wstring:0:  ", "HelpState:wstring:0:x  ");
        },
        "field_wire",
    );
    refusal(
        |xml| {
            let start = xml.find("<hp:ctrl><hp:fieldEnd ").unwrap();
            let end = start + xml[start..].find("</hp:ctrl>").unwrap() + "</hp:ctrl>".len();
            let closing = xml[start..end].to_owned();
            xml.replace_range(start..end, "");
            let before = xml.find("<hp:ctrl><hp:fieldBegin ").unwrap();
            xml.insert_str(before, &closing);
        },
        "field_wire",
    );
    refusal(
        |raw| {
            *raw = raw
                .replace(" metaTag=\"\"", "")
                .replace("parameters cnt=\"3\" name=\"\"", "parameters cnt=\"3\"")
                .replace("</hp:parameters>", "<hp:stringParam name=\"x\"/></hp:parameters>");
        },
        "field_wire",
    );

    refusal(
        |raw| {
            let start = raw.find("<hp:parameters ").unwrap();
            let end = raw.find("</hp:parameters>").unwrap() + "</hp:parameters>".len();
            raw.replace_range(start..end, "");
        },
        "field_wire",
    );
    refusal(
        |raw| {
            *raw = raw
                .replace(" metaTag=\"\"", "")
                .replace("</hp:fieldBegin>", "<hp:parameters/></hp:fieldBegin>");
        },
        "field_wire",
    );
    let base = encode(vec![paragraph("□( )")]);
    reset();
    BEFORE_SECTION_WRITE.with(|h| {
        *h.borrow_mut() = Some(|raw| {
            let tree = xml::Element::parse(raw);
            let fields = tree.descendants("hp:fieldBegin");
            let a = fields[0].attr("id").unwrap();
            let b = fields[1].attr("id").unwrap();
            for key in ["id", "beginIDRef"] {
                *raw = raw
                    .replace(&format!("{key}=\"{a}\""), &format!("{key}=\"swap\""))
                    .replace(&format!("{key}=\"{b}\""), &format!("{key}=\"{a}\""))
                    .replace(&format!("{key}=\"swap\""), &format!("{key}=\"{b}\""));
            }
        })
    });
    assert!(
        matches!(HwpxStamper::stamp(&base,&specs(&base)),Err(StamperError::DeltaMismatch{stage,detail}) if stage=="field_wire" && detail.starts_with("id differs"))
    );
    fn owner_refusal(hook: fn(&mut String), expected: &str) {
        reset();
        let base = encode(vec![paragraph("□")]);
        BEFORE_SECTION_WRITE.with(|h| *h.borrow_mut() = Some(hook));
        assert!(
            matches!(HwpxStamper::stamp(&base,&specs(&base)),Err(StamperError::DeltaMismatch{stage,detail}) if stage=="field_wire" && detail==expected)
        );
    }
    owner_refusal(
        |raw| {
            *raw = raw.replacen("<hp:ctrl><hp:fieldBegin", "<hp:t><hp:fieldBegin", 1).replacen(
                "</hp:fieldBegin></hp:ctrl>",
                "</hp:fieldBegin></hp:t>",
                1,
            );
        },
        "field has wrong owner or namespace",
    );
    owner_refusal(
        |raw| {
            *raw = raw
                .replacen("<hp:ctrl><hp:fieldBegin", "<hp:t><hp:ctrl><hp:fieldBegin", 1)
                .replacen("</hp:fieldBegin></hp:ctrl>", "</hp:fieldBegin></hp:ctrl></hp:t>", 1);
        },
        "field has wrong owner or namespace",
    );
    owner_refusal(
        |raw| {
            *raw = raw.replacen("<hp:ctrl><hp:fieldEnd", "<hp:t><hp:fieldEnd", 1);
            let at = raw.rfind("</hp:ctrl>").unwrap();
            raw.replace_range(at..at + 10, "</hp:t>");
        },
        "field boundary order or run owner differs",
    );
    owner_refusal(
        |raw| {
            *raw = raw.replacen("<hp:ctrl><hp:fieldEnd", "<hp:t><hp:ctrl><hp:fieldEnd", 1);
            let at = raw.rfind("</hp:ctrl>").unwrap() + 10;
            raw.insert_str(at, "</hp:t>");
        },
        "field boundary order or run owner differs",
    );
    owner_refusal(
        |raw| {
            let begin = raw.find("<hp:ctrl><hp:fieldBegin").unwrap();
            let end = raw.rfind("</hp:ctrl>").unwrap() + 10;
            let payload = raw[begin..end].to_owned();
            raw.replace_range(begin..end, &format!("<hp:run charPrIDRef=\"0\">{payload}</hp:run>"));
        },
        "field moved from original run",
    );
}

// 이것을 실패시키는 것: source inner의 Some/None 불일치를 빈 요소로 승인.
#[test]
fn partial_empty_text_locator_is_an_invariant() {
    let base = cells_base();
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    let xml = package::section_xml(&base);
    let slot = decoded.source_maps[0]
        .text_slots_mut()
        .iter_mut()
        .find(|s| s.path.ends_with("cells[0].paragraphs[0].runs[0].text"))
        .unwrap();
    let path = slot.path.clone();
    let TextLocator::TextElement { content_start, content_end, .. } = &mut slot.locator else {
        panic!("text")
    };
    *content_start = Some(0);
    *content_end = None;
    assert!(matches!(
        check_target(&decoded, 0, "Contents/section0.xml", &xml, &path, ""),
        Err(StamperError::Invariant { .. })
    ));
}
// 이것을 실패시키는 것: 같은 원문 t를 서로 다른 Core 대상으로 두 번 승인.
#[test]
fn shared_target_identity_is_an_invariant() {
    let base = encode(vec![Paragraph::with_runs(
        vec![Run::text("□", CharShapeIndex::new(0)), Run::text("□", CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    )]);
    // Put both exact text elements in one shared wire run, as the decoder supports.
    let base = package::splice(&base, "</hp:run><hp:run charPrIDRef=\"0\">", "");
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    let package = RawPackage::read(&base).unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &specs(&base)).unwrap();
    let first = decoded.source_maps[0].text_slots()[0].clone();
    let path = decoded.source_maps[0].text_slots()[1].path.clone();
    decoded.source_maps[0].text_slots_mut()[1].locator = first.locator.clone();
    decoded.source_maps[0].set_node_ranges(&CorePath::new(0, path), vec![outer(&first)]);
    let first_parent = first.path.strip_suffix(".text").unwrap();
    let second_parent =
        decoded.source_maps[0].text_slots()[1].path.strip_suffix(".text").unwrap().to_owned();
    let ranges =
        decoded.source_maps[0].node(&CorePath::new(0, first_parent)).unwrap().ranges().to_vec();
    decoded.source_maps[0].set_node_ranges(&CorePath::new(0, second_parent), ranges);
    for slot in decoded.source_maps[0].text_slots() {
        assert!(check_target(
            &decoded,
            0,
            "Contents/section0.xml",
            &package.read_text_entry("Contents/section0.xml").unwrap(),
            &slot.path,
            &slot.original_text
        )
        .unwrap()
        .is_some());
    }
    assert!(matches!(
        plan(
            &base,
            &decoded,
            &package,
            &text,
            &CellApplyPlan { edits: vec![], ignored: 0, skipped_guarded: vec![] }
        ),
        Err(StamperError::Invariant { .. })
    ));
}
// 이것을 실패시키는 것: Core path의 사전순으로 첫 자격 탈락을 고름.
#[test]
fn qualification_reasons_follow_original_source_order() {
    use hwpforge_core::table::{Table, TableCell, TableRow};
    let width = HwpUnit::new(8000).unwrap();
    let table = Table::new(
        (0..12).map(|_| TableRow::new(vec![TableCell::new(vec![paragraph("")], width)])).collect(),
    );
    let base = encode(vec![Paragraph::with_runs(
        vec![Run::table(table, CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    )]);
    let raw = package::section_xml(&base);
    let (_, source) = XmlSource::read(&raw).unwrap();
    let cells = source.elements().iter().filter(|e| e.name() == "tc").collect::<Vec<_>>();
    let mut ranges = vec![];
    for row in [2, 10] {
        ranges.push(
            source
                .elements()
                .iter()
                .find(|e| e.name() == "run" && contains(&cells[row].outer(), &e.outer()))
                .unwrap()
                .outer(),
        );
    }
    let mut raw = raw.clone();
    for range in ranges.into_iter().rev() {
        raw.replace_range(range, "");
    }
    let base = package::with_section(&base, &raw);
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let package = RawPackage::read(&base).unwrap();
    let specs = [2, 10]
        .into_iter()
        .map(|row| CellStampSpec {
            table: 0,
            at: GridCoord::new(row, 0),
            label: None,
            action: CellStampAction::Field { name: format!("R{row}"), hint: "입력".into() },
        })
        .collect::<Vec<_>>();
    let cells =
        super::super::apply_cells::preflight_cells(&decoded.document, &specs, &HashSet::new())
            .unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &[]).unwrap();
    assert!(
        matches!(plan(&base,&decoded,&package,&text,&cells).unwrap(),PreserveDecision::Ineligible(reason) if reason.contains("row=2 col=0"))
    );
}

// 이것을 실패시키는 것: ON_PAGE 각주 번호의 흐름 변경 거부를 생략.
#[test]
fn page_restarting_notes_block_stamp() {
    let note = Paragraph::with_runs(
        vec![Run::control(
            hwpforge_core::Control::footnote(vec![paragraph("note")]),
            CharShapeIndex::new(0),
        )],
        ParaShapeIndex::new(0),
    );
    let base = encode_sections(vec![vec![paragraph("□")], vec![note]]);
    let raw = package::part(&base, "Contents/section1.xml");
    let (_, source) = XmlSource::read(&raw).unwrap();
    let policy = source
        .elements()
        .iter()
        .find(|e| e.name() == "numbering" && source.elements()[e.parent()].name() == "footNotePr")
        .unwrap();
    let old = &raw[policy.outer()];
    let old_type = xml::attr(old, "type");
    let changed = old.replace(&format!("type=\"{old_type}\""), "type=\"ON_PAGE\"");
    let base = package::splice_part(&base, "Contents/section1.xml", old, &changed);
    assert!(
        matches!(eligibility(&base),PreserveDecision::Ineligible(reason) if reason.starts_with("document:"))
    );
}
// 이것을 실패시키는 것: 저장된 계산이 있으면 편집 표와 무관하게 모두 거부.
#[test]
fn stored_calculation_in_an_independent_table_survives() {
    let base = cells_base();
    let raw = package::section_xml(&base);
    let (_, source) = XmlSource::read(&raw).unwrap();
    let table = source.elements().iter().find(|e| e.name() == "tbl").unwrap();
    let table_xml = &raw[table.outer()];
    let cells = source.elements().iter().filter(|e| e.name() == "tc").collect::<Vec<_>>();
    let second = source
        .elements()
        .iter()
        .find(|e| e.name() == "t" && contains(&cells[1].outer(), &e.outer()))
        .unwrap();
    let local =
        second.outer().start - table.outer().start..second.outer().end - table.outer().start;
    let mut calc = table_xml.to_owned();
    calc.replace_range(
        local.clone(),
        &field_xml("FORMULA", &[("Formula", "=SUM(LEFT)"), ("LastResult", "0")], "0"),
    );
    calc = calc.replacen("<hp:t/>", "<hp:t>data</hp:t>", 1);
    let mut target = table_xml.to_owned();
    target.replace_range(local, "<hp:t>label</hp:t>");
    let base = package::splice(&base, table_xml, &format!("{target}{calc}"));
    let decoded = HwpxDecoder::decode(&base).unwrap();
    assert_eq!(decoded.warnings.iter().filter(|w| w.is_content_loss()).count(), 0);
    let package = RawPackage::read(&base).unwrap();
    let mut request = cell_request(&base);
    request.cells.truncate(1);
    let cells = super::super::apply_cells::preflight_cells(
        &decoded.document,
        &request.cells,
        &HashSet::new(),
    )
    .unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &[]).unwrap();
    let PreserveDecision::Eligible(plan) = plan(&base, &decoded, &package, &text, &cells).unwrap()
    else {
        panic!("independent calculation was refused")
    };
    let bytes = apply(&base, &decoded, package, plan).unwrap().bytes;
    assert!(package::section_xml(&bytes)
        .as_bytes()
        .windows(calc.len())
        .any(|w| w == calc.as_bytes()));
}

// 이것을 실패시키는 것: 원문 산문 표시를 hint로 바꿈.
#[test]
fn storage_rounding_difference_stays_at_the_rotated_shape() {
    use hwpforge_core::control::{Control, GroupChild, ShapeStyle};
    use hwpforge_core::placement::{ObjectPlacement, ObjectRelativeTo, ObjectTextWrap};
    let u = |v| HwpUnit::new(v).unwrap();
    let at = || {
        ObjectPlacement::new(
            ObjectTextWrap::InFrontOfText,
            ObjectRelativeTo::Paper,
            ObjectRelativeTo::Paper,
        )
        .with_allow_overlap(true)
        .with_horz_offset(u(2_000_000))
        .with_vert_offset(u(2_000_000))
    };
    let mut rect = Control::rect(u(2_000_000), u(10_000)).unwrap();
    if let Control::Rect { style, placement, .. } = &mut rect {
        *style =
            Some(ShapeStyle { rotation: Some(30.), line_width: Some(10), ..Default::default() });
        *placement = Some(at());
    }
    let group = Control::Group {
        frame: Default::default(),
        children: vec![GroupChild::Shape(rect)],
        width: u(4_000_000),
        height: u(4_000_000),
        placement: Some(at()),
        inst_id: None,
    };
    let base = encode(vec![
        paragraph("□"),
        Paragraph::with_runs(
            vec![Run::control(group, CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        ),
    ]);
    let fallback = package::splice(&base, "<hp:t>□</hp:t>", "<hp:t><![CDATA[□]]></hp:t>");
    reset();
    let preserving = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
    let reencoded = HwpxStamper::stamp(&fallback, &specs(&fallback)).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 1));
    let first = HwpxDecoder::decode(&preserving.bytes).unwrap();
    let second = HwpxDecoder::decode(&reencoded.bytes).unwrap();
    let mut a = serde_json::to_value(&first.document).unwrap();
    let b = serde_json::to_value(&second.document).unwrap();
    let path = "/sections/0/paragraphs/1/runs/0/content/Control/Group/children/0/Rect/width";
    assert_eq!(a.pointer(path), Some(&serde_json::json!(1_999_999)));
    assert_eq!(b.pointer(path), Some(&serde_json::json!(1_999_998)));
    *a.pointer_mut(path).unwrap() = serde_json::json!(1_999_998);
    assert_eq!(a, b);
    assert_eq!(first.style_store, second.style_store);
    assert_eq!(first.image_store, second.image_store);
}

// 이것을 실패시키는 것: source의 종류·part·locator·소유 run·문단 교차 확인을 각각 삭제.
#[test]
fn source_record_kinds_parts_and_owners_are_checked() {
    let base = encode(vec![paragraph("□")]);
    let original = HwpxDecoder::decode(&base).unwrap();
    let xml = package::section_xml(&base);
    let path = "paragraphs[0].runs[0].text";
    for (relative, kind) in [
        (path, NodeKind::Text),
        ("paragraphs[0].runs[0]", NodeKind::Run),
        ("paragraphs[0]", NodeKind::Paragraph),
    ] {
        for (wrong_kind, part) in
            [(NodeKind::Cell, "Contents/section0.xml"), (kind, "Contents/wrong.xml")]
        {
            let mut decoded = HwpxDecoder::decode(&base).unwrap();
            decoded.source_maps[0].set_node_kind_part(
                &CorePath::new(0, relative),
                wrong_kind,
                part,
            );
            assert!(matches!(
                check_target(&decoded, 0, "Contents/section0.xml", &xml, path, "□"),
                Err(StamperError::Invariant { .. })
            ));
        }
        if relative != path {
            let range = outer(&original.source_maps[0].text_slots()[0]);
            for wrong in [0..1, range.start + 1..range.end] {
                let mut decoded = HwpxDecoder::decode(&base).unwrap();
                decoded.source_maps[0]
                    .set_node_ranges(&CorePath::new(0, relative), std::iter::once(wrong).collect());
                assert!(matches!(
                    check_target(&decoded, 0, "Contents/section0.xml", &xml, path, "□"),
                    Err(StamperError::Invariant { .. })
                ));
            }
        }
    }
    assert!(matches!(
        check_target(&original, 0, "Contents/section0.xml", "", path, "□"),
        Err(StamperError::Invariant { .. })
    ));
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    let slot = &mut decoded.source_maps[0].text_slots_mut()[0];
    let TextLocator::TextElement { element_start, element_end, .. } = &mut slot.locator else {
        panic!("t")
    };
    *element_end -= 1;
    let changed = *element_start..*element_end;
    decoded.source_maps[0].set_node_ranges(&CorePath::new(0, path), vec![changed]);
    assert!(matches!(
        check_target(&decoded, 0, "Contents/section0.xml", &xml, path, "□"),
        Err(StamperError::Invariant { .. })
    ));
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    if let TextLocator::TextElement { content_start, .. } =
        &mut decoded.source_maps[0].text_slots_mut()[0].locator
    {
        *content_start = content_start.map(|v| v + 1);
    }
    assert!(matches!(
        check_target(&decoded, 0, "Contents/section0.xml", &xml, path, "□"),
        Err(StamperError::Invariant { .. })
    ));
    let base = cells_base();
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    let xml = package::section_xml(&base);
    let slot = &mut decoded.source_maps[0].text_slots_mut()[0];
    let path = slot.path.clone();
    let r = outer(slot);
    slot.locator = TextLocator::EmptyRun { run_start: r.start, run_end: r.end };
    assert!(matches!(
        check_target(&decoded, 0, "Contents/section0.xml", &xml, &path, ""),
        Err(StamperError::Invariant { .. })
    ));
    let base = package::splice(&base, "<hp:t/>", "");
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    let xml = package::section_xml(&base);
    let slot = &mut decoded.source_maps[0].text_slots_mut()[0];
    let path = slot.path.clone();
    let r = outer(slot);
    let inner = decoded.source_maps[0].text_elements[&r.start].inner();
    let slot = &mut decoded.source_maps[0].text_slots_mut()[0];
    slot.locator = TextLocator::TextElement {
        element_start: r.start,
        element_end: r.end,
        content_start: inner.as_ref().map(|r| r.start),
        content_end: inner.map(|r| r.end),
    };
    assert!(matches!(
        check_target(&decoded, 0, "Contents/section0.xml", &xml, &path, ""),
        Err(StamperError::Invariant { .. })
    ));
}
// 이것을 실패시키는 것: source 부재를 내부 모순으로 거부하거나 여러 슬롯을 하나로 승인.
#[test]
fn missing_source_is_not_a_contradictory_record() {
    let base = encode(vec![paragraph("□")]);
    let xml = package::section_xml(&base);
    let path = "paragraphs[0].runs[0].text";
    for relative in [path, "paragraphs[0].runs[0]", "paragraphs[0]"] {
        let mut decoded = HwpxDecoder::decode(&base).unwrap();
        decoded.source_maps[0].remove_node(&CorePath::new(0, relative));
        assert!(check_target(&decoded, 0, "Contents/section0.xml", &xml, path, "□")
            .unwrap()
            .is_none());
    }
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    decoded.source_maps.clear();
    assert!(check_target(&decoded, 0, "Contents/section0.xml", &xml, path, "□").unwrap().is_none());
    let base = encode(vec![paragraph("□"), paragraph("□")]);
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    decoded.source_maps[0].text_slots_mut()[1].path = path.into();
    let xml = package::section_xml(&base);
    assert!(matches!(
        check_target(&decoded, 0, "Contents/section0.xml", &xml, path, "□"),
        Err(StamperError::Invariant { .. })
    ));
}

// 이것을 실패시키는 것: 실제 cell commit 주소·개수와 승인한 계획의 대조 삭제.
#[test]
fn cell_consumption_must_match_original_addresses() {
    let base = cells_base();
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let plan = super::super::apply_cells::preflight_cells(
        &decoded.document,
        &cell_request(&base).cells,
        &HashSet::new(),
    )
    .unwrap();
    let outcome = commit_cells(&mut decoded.document.clone(), plan.clone());
    let changes: [fn(&mut CellStampOutcome); 5] = [
        |o| o.stamped.clear(),
        |o| o.stamped[0].table += 1,
        |o| o.stamped[0].at.row += 1,
        |o| o.stamped[0].at.col += 1,
        |o| o.stamped[0].name = "other".into(),
    ];
    for change in changes {
        let mut bad = outcome.clone();
        change(&mut bad);
        assert!(matches!(
            super::super::stamper::check_cell_outcome(&plan, &bad),
            Err(StamperError::Invariant { .. })
        ));
    }

    let base = cells_base();
    reset();
    super::super::apply_cells::CHANGE_CONSUMED_ADDRESS.set(true);
    assert!(
        matches!(HwpxStamper::stamp_v2(&base,&cell_request(&base)),Err(StamperError::Invariant{detail}) if detail=="cell commit addresses or count differ")
    );
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (0, 0));
    let raw = package::section_xml(&base);
    let (_, source) = XmlSource::read(&raw).unwrap();
    let cell = source.elements().iter().find(|e| e.name() == "tc").unwrap();
    let run = source
        .elements()
        .iter()
        .find(|e| e.name() == "run" && contains(&cell.outer(), &e.outer()))
        .unwrap();
    let mut raw = raw.clone();
    raw.replace_range(run.outer(), "");
    let base = package::with_section(&base, &raw);
    reset();
    super::super::apply_cells::CHANGE_CONSUMED_ADDRESS.set(true);
    assert!(
        matches!(HwpxStamper::stamp_v2(&base,&cell_request(&base)),Err(StamperError::Invariant{detail}) if detail=="cell commit addresses or count differ")
    );
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (0, 1));
}

// 이것을 실패시키는 것: Stamp replacement의 문단·개체·번호 수 불변 검사를 삭제.
#[test]
fn stamp_payload_cannot_add_objects_or_paragraphs() {
    let base = encode(vec![paragraph("□")]);
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let package = RawPackage::read(&base).unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &specs(&base)).unwrap();
    let PreserveDecision::Eligible(plan) = plan(
        &base,
        &decoded,
        &package,
        &text,
        &CellApplyPlan { edits: vec![], ignored: 0, skipped_guarded: vec![] },
    )
    .unwrap() else {
        panic!("ineligible")
    };
    let section = &plan.sections[0];
    let target = &section.targets[0];
    let (span, replacement) = &section.replacements[0];
    let facts = DerivedFacts::collect(&package, &decoded).unwrap();
    for kind in [
        "p",
        "tbl",
        "pic",
        "equation",
        "autoNum",
        "newNum",
        "footNote",
        "endNote",
        "rect",
        "container",
    ] {
        let edit = StampSourceEdit {
            path: target.path.clone(),
            outer: target.outer.clone(),
            span: span.clone(),
            replacement: format!("{replacement}<hp:{kind}/>"),
            field_ids: target.fields.iter().map(|f| f.id).collect(),
        };
        assert!(facts.test_stamp_source(&edit).is_err(), "{kind}");
    }
}

// 이것을 실패시키는 것: 전체 raw ID 대신 편집 구역의 ID만 예약.
#[test]
fn new_ids_avoid_other_sections_and_raw_fields() {
    let old = field_xml("CLICK_HERE", &[("Direction", "old hint")], "old")
        .replace("id=\"900\"", "id=\"alpha\"")
        .replace("beginIDRef=\"900\"", "beginIDRef=\"alpha\"");
    let base = encode_sections(vec![vec![paragraph("□")], vec![paragraph("old")]]);
    let base = package::splice_part(&base, "Contents/section1.xml", "<hp:t>old</hp:t>", &old);
    let base = package::splice_part(
        &base,
        "Contents/header.xml",
        "<hh:head ",
        "<hh:head id=\"0\" instId=\"1\" instid=\"2\" beginIDRef=\"2\" ",
    );
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let raw = RawPackage::read(&base).unwrap();
    let facts = DerivedFacts::collect(&raw, &decoded).unwrap();
    assert_eq!(facts.stamp_ids().unwrap(), HashSet::from([0, 1, 2]));
    for (key, value) in
        [("id", 777011), ("instId", 777012), ("instid", 777013), ("beginIDRef", 777014)]
    {
        let extra = package::splice_part(
            &base,
            "Contents/section1.xml",
            "<hs:sec ",
            &format!("<hs:sec {key}=\"{value}\" "),
        );
        let decoded = HwpxDecoder::decode(&extra).unwrap();
        let raw = RawPackage::read(&extra).unwrap();
        assert!(DerivedFacts::collect(&raw, &decoded)
            .unwrap()
            .stamp_ids()
            .unwrap()
            .contains(&value));
    }
    reset();
    let result = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
    let first = xml::Element::parse(&package::section_xml(&result.bytes));
    assert_eq!(first.find("hp:fieldBegin").attr("id"), Some("3"));
    let second = package::part(&result.bytes, "Contents/section1.xml");
    assert_eq!(second, package::part(&base, "Contents/section1.xml"));
    let second = xml::Element::parse(&second);
    assert_eq!(second.find("hp:fieldBegin").attr("id"), Some("alpha"));
    assert_eq!(second.find("hp:fieldEnd").attr("beginIDRef"), Some("alpha"));
}

// 이것을 실패시키는 것: 정리한 hint 대신 원래 제어 문자를 payload에 전달,
// 또는 CR/LF 구간을 접지 않기.
#[test]
fn cleaned_hints_keep_the_prose_preserving_route() {
    for (hint, expected, removed) in [
        ("가\u{1}나", "가나", 1),
        ("\0", "", 1),
        ("\u{1}", "", 1),
        ("\u{1}\t값", "\t값", 1),
        ("가\r\n나", "가 나", 0),
    ] {
        let base = encode(vec![paragraph("□")]);
        let mut fields = specs(&base);
        fields[0].action = StampAction::Field { name: "A".into(), hint: Some(hint.into()) };
        reset();
        let result = HwpxStamper::stamp_with_diagnostics(&base, &fields).unwrap();
        assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
        assert_eq!(
            result
                .encode_warnings
                .iter()
                .filter(|w| matches!(w, EncodeWarning::XmlForbiddenCharsRemoved { count: 1, .. }))
                .count(),
            removed
        );
        let tree = xml::Element::parse(&package::section_xml(&result.value.bytes));
        assert_eq!(
            tree.descendants("hp:stringParam")
                .into_iter()
                .find(|e| e.attr("name") == Some("Direction"))
                .unwrap()
                .text,
            expected
        );
        assert_eq!(crate::HwpxFiller::list_fields(&result.value.bytes).unwrap()[0].current, "□");
    }
}

// 이것을 실패시키는 것: XML 금지 문자를 보존 적격으로 승인, 안내문의 U+001F 를 남기기,
// 빈 hint 검사를 건너뜀.
#[test]
fn cell_wire_limits_keep_routes_and_blank_rejection() {
    let base = cells_base();
    let mut request = cell_request(&base);
    request.cells[0].action =
        CellStampAction::Field { name: "성명".into(), hint: "앞\u{1f}뒤".into() };
    reset();
    let result = HwpxStamper::stamp_v2(&base, &request).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
    assert_eq!(crate::HwpxFiller::list_fields(&result.bytes).unwrap()[0].current, "앞 뒤");
    // A name is an identifier, so it is not cleaned; the source route leaves the
    // refusal to the existing one.
    request.cells[0].action =
        CellStampAction::Field { name: "성\u{1f}명".into(), hint: "이름".into() };
    reset();
    let error = HwpxStamper::stamp_v2(&base, &request).unwrap_err();
    assert!(
        matches!(&error, StamperError::DeltaMismatch { stage, .. } if stage == "stamped_cell"),
        "{error:?}"
    );
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (0, 1));
    request.cells[0].action =
        CellStampAction::Field { name: "성명".into(), hint: "\0\u{1}".into() };
    reset();
    assert!(matches!(HwpxStamper::stamp_v2(&base, &request), Err(StamperError::CellStamp(_))));
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (0, 0));
}

// 이것을 실패시키는 것: 입력 decode 경고를 중복 보고하거나 보존 요청에 입장을 먼저 실행.
#[test]
fn diagnostic_twin_preserves_route_and_reports_input_once() {
    let mut p = paragraph("□");
    p.layout_cache = Some(cache());
    let base = package::splice(&encode_caches(vec![p]), "textpos=\"0\"", "textpos=\"999\"");
    let decoded = HwpxDecoder::decode(&base).unwrap();
    assert_eq!(
        decoded
            .warnings
            .iter()
            .filter(|w| matches!(w, crate::DecodeWarning::LayoutCacheDropped { .. }))
            .count(),
        1
    );
    reset();
    let twin = HwpxStamper::stamp_with_diagnostics(&base, &specs(&base)).unwrap();
    let plain = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (2, 0));
    assert_eq!(twin.decode_warnings.len(), 1);
    assert!(twin.encode_warnings.is_empty());
    assert_eq!(
        HwpxDecoder::decode(&twin.value.bytes).unwrap().document,
        HwpxDecoder::decode(&plain.bytes).unwrap().document
    );
}

// 이것을 실패시키는 것: 원래 run 조각·미편집 Core·style·style 위치·이미지 비교 중 하나 삭제.
#[test]
fn reverse_delta_rejects_unplanned_document_and_store_changes() {
    let mut lead = paragraph("lead");
    lead.layout_cache = Some(cache());
    let mut target = paragraph("□");
    target.layout_cache = Some(cache());
    let mut tail = paragraph("tail");
    tail.layout_cache = Some(cache());
    let base = encode_caches(vec![lead, target, tail]);
    let stamped = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let package = RawPackage::read(&base).unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &specs(&base)).unwrap();
    let PreserveDecision::Eligible(plan) = plan(
        &base,
        &decoded,
        &package,
        &text,
        &CellApplyPlan { edits: vec![], ignored: 0, skipped_guarded: vec![] },
    )
    .unwrap() else {
        panic!("ineligible")
    };
    let output = HwpxDecoder::decode(&stamped.bytes).unwrap();
    assert!(verify_reverse(&decoded, &output, &plan).is_ok());
    let changes: [fn(&mut HwpxDocument); 5] = [
        |d| {
            d.document.sections_mut()[0].paragraphs[0].runs[0].content =
                hwpforge_core::RunContent::Text("different".into())
        },
        |d| {
            d.style_store.push_char_shape(crate::HwpxCharShape::default());
        },
        |d| d.style_store.style_positions = std::sync::Arc::new(vec![usize::MAX]),
        |d| d.image_store.insert("extra", vec![1, 2, 3]),
        |d| d.document.sections_mut()[0].paragraphs[0].layout_cache = None,
    ];
    assert!(decoded.document.sections()[0].paragraphs[0].layout_cache.is_some());
    for change in changes {
        let mut bad = HwpxDecoder::decode(&stamped.bytes).unwrap();
        change(&mut bad);
        assert!(
            matches!(verify_reverse(&decoded,&bad,&plan),Err(StamperError::DeltaMismatch{stage,..}) if stage=="reverse_delta")
        );
    }
    let mut bad = HwpxDecoder::decode(&stamped.bytes).unwrap();
    let hwpforge_core::RunContent::Control(control) =
        &mut bad.document.sections_mut()[0].paragraphs[1].runs[0].content
    else {
        panic!("field")
    };
    let hwpforge_core::Control::Field { hint_text, .. } = control.as_mut() else { panic!("field") };
    *hint_text = Some("different".into());
    assert!(
        matches!(verify_reverse(&decoded,&bad,&plan),Err(StamperError::DeltaMismatch{detail,..}) if detail=="output run fragments differ")
    );
    let mut bad = HwpxDecoder::decode(&stamped.bytes).unwrap();
    bad.source_maps[0].remove_node(&CorePath::new(0, "paragraphs[1]"));
    assert!(
        matches!(verify_reverse(&decoded,&bad,&plan),Err(StamperError::DeltaMismatch{detail,..}) if detail=="unvisited target")
    );
    let mut bad = HwpxDecoder::decode(&stamped.bytes).unwrap();
    bad.document.sections_mut()[0].paragraphs.pop();
    assert!(
        matches!(verify_reverse(&decoded,&bad,&plan),Err(StamperError::DeltaMismatch{detail,..}) if detail=="unvisited cache path")
    );
}

// 이것을 실패시키는 것: 새 누름틀 본문의 patch 위치 존재 검사 삭제.
#[test]
fn new_fields_must_have_fillable_body_locations() {
    let base = encode(vec![paragraph("□")]);
    let stamped = HwpxStamper::stamp(&base, &specs(&base)).unwrap();
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let package = RawPackage::read(&base).unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &specs(&base)).unwrap();
    let PreserveDecision::Eligible(plan) = plan(
        &base,
        &decoded,
        &package,
        &text,
        &CellApplyPlan { edits: vec![], ignored: 0, skipped_guarded: vec![] },
    )
    .unwrap() else {
        panic!("ineligible")
    };
    let bad = package::splice(&stamped.bytes, "<hp:t>□</hp:t>", "<hp:t/><hp:t>□</hp:t>");
    let output = HwpxDecoder::decode(&bad).unwrap();
    let raw = RawPackage::read(&bad).unwrap();
    assert!(
        matches!(verify_fill_locations(&output,&raw,&plan),Err(StamperError::DeltaMismatch{stage,detail}) if stage=="fill_locations" && detail=="missing field body locator")
    );
}

// 이것을 실패시키는 것: Stamp source의 outer·span·namespace·새 경계 쌍 검사 삭제.
#[test]
fn stamp_source_rejects_range_namespace_and_pair_contradictions() {
    let base = encode(vec![paragraph("□")]);
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let raw = RawPackage::read(&base).unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &specs(&base)).unwrap();
    let PreserveDecision::Eligible(plan) = plan(
        &base,
        &decoded,
        &raw,
        &text,
        &CellApplyPlan { edits: vec![], ignored: 0, skipped_guarded: vec![] },
    )
    .unwrap() else {
        panic!("ineligible")
    };
    let target = &plan.sections[0].targets[0];
    let (span, replacement) = &plan.sections[0].replacements[0];
    let fresh = || StampSourceEdit {
        path: target.path.clone(),
        outer: target.outer.clone(),
        span: span.clone(),
        replacement: replacement.clone(),
        field_ids: target.fields.iter().map(|f| f.id).collect(),
    };
    let facts = DerivedFacts::collect(&raw, &decoded).unwrap();
    assert!(facts.test_stamp_source(&fresh()).is_ok());
    assert!(facts.effects(&[DerivedEdit::Stamp { section: 0, edits: &[] }]).is_err());
    let id = target.fields[0].id;
    for bad in [
        StampSourceEdit { span: 0..1, ..fresh() },
        StampSourceEdit { span: target.outer.start..target.outer.end + 1, ..fresh() },
        StampSourceEdit { field_ids: vec![], replacement: "<hp:t/>".into(), ..fresh() },
        StampSourceEdit { field_ids: vec![id + 1], ..fresh() },
        StampSourceEdit {
            replacement: replacement
                .replace(&format!("beginIDRef=\"{id}\""), &format!("beginIDRef=\"{}\"", id + 1)),
            ..fresh()
        },
        StampSourceEdit {
            replacement: replacement
                .replace("<hp:fieldBegin ", "<hp:fieldBegin xmlns:hp=\"urn:foreign\" "),
            ..fresh()
        },
        StampSourceEdit {
            replacement: replacement
                .replace("<hp:fieldEnd ", "<hp:fieldEnd xmlns:hp=\"urn:foreign\" "),
            ..fresh()
        },
        StampSourceEdit {
            replacement: replacement.replace("<hp:t>", "<hp:t xmlns:hp=\"urn:foreign\">"),
            ..fresh()
        },
        // The end precedes its begin.
        StampSourceEdit {
            replacement: format!(
                "<hp:ctrl><hp:fieldEnd beginIDRef=\"{id}\"/></hp:ctrl><hp:ctrl><hp:fieldBegin id=\"{id}\"/></hp:ctrl>"
            ),
            ..fresh()
        },
    ] {
        assert!(facts.test_stamp_source(&bad).is_err());
    }
    let mut wrong = HwpxDecoder::decode(&base).unwrap();
    wrong.source_maps[0].set_node_kind_part(
        &target.path,
        NodeKind::Control,
        "Contents/section0.xml",
    );
    assert!(DerivedFacts::collect(&raw, &wrong).unwrap().test_stamp_source(&fresh()).is_err());
    let mut wrong = HwpxDecoder::decode(&base).unwrap();
    wrong.source_maps[0].set_node_ranges(&target.path, std::iter::once(0..1).collect());
    assert!(DerivedFacts::collect(&raw, &wrong).unwrap().test_stamp_source(&fresh()).is_err());
    let mut wrong = HwpxDecoder::decode(&base).unwrap();
    let mut short = target.outer.clone();
    short.end -= 1;
    wrong.source_maps[0].set_node_ranges(&target.path, vec![short.clone()]);
    assert!(DerivedFacts::collect(&raw, &wrong)
        .unwrap()
        .test_stamp_source(&StampSourceEdit { outer: short.clone(), span: short, ..fresh() })
        .is_err());
    let xml = package::section_xml(&base);
    let (_, source) = XmlSource::read(&xml).unwrap();
    let paragraph = source.elements().iter().find(|e| e.name() == "p").unwrap().outer();
    let mut wrong = HwpxDecoder::decode(&base).unwrap();
    wrong.source_maps[0].set_node_ranges(&target.path, vec![paragraph.clone()]);
    assert!(DerivedFacts::collect(&raw, &wrong)
        .unwrap()
        .test_stamp_source(&StampSourceEdit {
            outer: paragraph.clone(),
            span: paragraph,
            ..fresh()
        })
        .is_err());
}

// 이것을 실패시키는 것: 기존 fieldBegin부터 fieldEnd까지의 outer 교차 검사 삭제.
#[test]
fn stamp_source_cannot_overlap_existing_fields() {
    let base = package::splice(
        &encode(vec![paragraph("old")]),
        "<hp:t>old</hp:t>",
        &field_xml("CLICK_HERE", &[("Direction", "old")], "old"),
    );
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let raw = RawPackage::read(&base).unwrap();
    let slot = decoded.source_maps[0]
        .text_slots()
        .iter()
        .find(|s| s.path.ends_with(".control.field"))
        .unwrap();
    let edit = StampSourceEdit {
        path: CorePath::new(0, &slot.path),
        outer: outer(slot),
        span: outer(slot),
        replacement: crate::encoder::section::build_clickhere_payload_xml(
            "new",
            "",
            "new",
            999,
            "<hp:t>new</hp:t>",
            "hp",
        ),
        field_ids: vec![999],
    };
    assert!(DerivedFacts::collect(&raw, &decoded).unwrap().test_stamp_source(&edit).is_err());
}

// 이것을 실패시키는 것: cache와 대상의 교차 또는 cache를 담는 원본 문단 검사 삭제.
#[test]
fn cache_ranges_must_be_separate_and_have_source_paragraphs() {
    let base = encode(vec![paragraph("□")]);
    let raw = RawPackage::read(&base).unwrap();
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    let target = outer(&decoded.source_maps[0].text_slots()[0]);
    let xml = package::section_xml(&base);
    let (_, source) = XmlSource::read(&xml).unwrap();
    let run = source
        .elements()
        .iter()
        .find(|e| e.name() == "run" && contains(&e.outer(), &target))
        .unwrap()
        .outer();
    let cache = "<linesegarray/>";
    let at = target.start + 1;
    let replacement =
        format!("{}{cache}{}", " ".repeat(at - run.start), " ".repeat(run.end - at - cache.len()));
    let mut fake = xml.clone();
    fake.replace_range(run, replacement.as_str());
    let (_, source) = XmlSource::read(&fake).unwrap();
    decoded.source_maps[0].cache_flow = crate::cache_flow::ParagraphFlow::from_source(&source);
    let text = super::super::apply::preflight_text(&decoded.document, &specs(&base)).unwrap();
    assert!(
        matches!(plan(&base,&decoded,&raw,&text,&CellApplyPlan{edits:vec![],ignored:0,skipped_guarded:vec![]}).unwrap(),PreserveDecision::Ineligible(detail) if detail.contains("cache overlaps target"))
    );

    let mut tail = paragraph("untouched");
    tail.layout_cache = Some(self::cache());
    let base = encode_caches(vec![paragraph("□"), tail]);
    let raw = RawPackage::read(&base).unwrap();
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    let xml = package::section_xml(&base);
    let (_, source) = XmlSource::read(&xml).unwrap();
    decoded.source_maps[0].cache_flow = crate::cache_flow::ParagraphFlow::from_source(&source);
    decoded.source_maps[0].remove_node(&CorePath::new(0, "paragraphs[1]"));
    let text = super::super::apply::preflight_text(&decoded.document, &specs(&base)).unwrap();
    assert!(
        matches!(plan(&base,&decoded,&raw,&text,&CellApplyPlan{edits:vec![],ignored:0,skipped_guarded:vec![]}).unwrap(),PreserveDecision::Ineligible(detail) if detail.contains("missing cache paragraph source"))
    );
    let mut target = paragraph("□");
    target.layout_cache = Some(self::cache());
    let base = encode_caches(vec![target]);
    let raw = RawPackage::read(&base).unwrap();
    let xml = package::section_xml(&base);
    let (_, source) = XmlSource::read(&xml).unwrap();
    let mut fake = xml.clone();
    for range in
        source.elements().iter().filter(|e| e.name() == "linesegarray").map(|e| e.outer()).rev()
    {
        fake.replace_range(range.clone(), &" ".repeat(range.len()));
    }
    let (_, source) = XmlSource::read(&fake).unwrap();
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    decoded.source_maps[0].cache_flow = crate::cache_flow::ParagraphFlow::from_source(&source);
    let text = super::super::apply::preflight_text(&decoded.document, &specs(&base)).unwrap();
    assert!(
        matches!(plan(&base,&decoded,&raw,&text,&CellApplyPlan{edits:vec![],ignored:0,skipped_guarded:vec![]}).unwrap(),PreserveDecision::Ineligible(detail) if detail.contains("selected paragraph cache is not invalidated"))
    );
    let base = cells_base();
    let mut xml = package::section_xml(&base);
    let (_, source) = XmlSource::read(&xml).unwrap();
    let cell = source.elements().iter().find(|e| e.name() == "tc").unwrap();
    let p = source
        .elements()
        .iter()
        .find(|e| e.name() == "p" && contains(&cell.outer(), &e.outer()))
        .unwrap();
    xml.replace_range(p.inner().unwrap(),r#"<hp:run charPrIDRef="0"/><hp:linesegarray><hp:lineseg textpos="0" vertpos="0" vertsize="1000" textheight="1000" baseline="850" spacing="600" horzpos="0" horzsize="40000" flags="393216"/></hp:linesegarray>"#);
    let base = package::with_section(&base, &xml);
    let raw = RawPackage::read(&base).unwrap();
    let (_, source) = XmlSource::read(&xml).unwrap();
    let mut fake = xml.clone();
    for range in
        source.elements().iter().filter(|e| e.name() == "linesegarray").map(|e| e.outer()).rev()
    {
        fake.replace_range(range.clone(), &" ".repeat(range.len()));
    }
    let (_, source) = XmlSource::read(&fake).unwrap();
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    decoded.source_maps[0].cache_flow = crate::cache_flow::ParagraphFlow::from_source(&source);
    let text = super::super::apply::preflight_text(&decoded.document, &[]).unwrap();
    let cells = super::super::apply_cells::preflight_cells(
        &decoded.document,
        &cell_request(&base).cells,
        &HashSet::new(),
    )
    .unwrap();
    assert!(
        matches!(plan(&base,&decoded,&raw,&text,&cells).unwrap(),PreserveDecision::Ineligible(detail) if detail.contains("selected paragraph cache is not invalidated"))
    );
}

// 이것을 실패시키는 것: Preview/facts 자격 오류를 내부 오류로 반환하여 fallback을 막음.
#[test]
fn unverified_package_parts_are_ineligible() {
    for (path, payload, reason) in [
        ("Preview/extra.bin", b"keep".as_slice(), "unsupported preview entry"),
        ("Custom/extra.xml", b"\xff".as_slice(), "Custom/extra.xml"),
    ] {
        let base = package::append_entry(&encode(vec![paragraph("□")]), path, payload);
        assert!(
            matches!(eligibility(&base),PreserveDecision::Ineligible(detail) if detail.starts_with("document:") && detail.contains(reason))
        );
    }
}

// 이것을 실패시키는 것: 치환 끝점 검사를 splice 뒤로 미루거나 삭제.
#[test]
fn replacement_ends_are_checked_before_splicing() {
    let base = encode(vec![paragraph("□")]);
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let package = RawPackage::read(&base).unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &specs(&base)).unwrap();
    let PreserveDecision::Eligible(mut plan) = plan(
        &base,
        &decoded,
        &package,
        &text,
        &CellApplyPlan { edits: vec![], ignored: 0, skipped_guarded: vec![] },
    )
    .unwrap() else {
        panic!("ineligible")
    };
    plan.sections[0].replacements[0].0.end = plan.sections[0].original.len() + 1;
    reset();
    assert!(
        matches!(apply(&base,&decoded,package,plan),Err(StamperError::DeltaMismatch{stage,detail}) if stage=="source_bytes" && detail=="replacement exceeds source")
    );
    assert_eq!(SECTION_SPLICES.get(), 0);
}

impl DerivedFacts<'_> {
    fn test_stamp_source(&self, edit: &StampSourceEdit) -> crate::HwpxResult<CheckedStampEdit> {
        self.check_stamp_source(&self.stamp_context(edit.path.section())?, edit)
    }
}

// 이것을 실패시키는 것: 대상마다 구역의 요소·흐름·슬롯·출력 필드를 다시 순회.
#[test]
fn prose_stamp_work_scales_with_targets() {
    let measure = |n, together| {
        let paragraphs = if together {
            vec![Paragraph::with_runs(
                (0..n).map(|_| Run::text("앞□뒤", CharShapeIndex::new(0))).collect(),
                ParaShapeIndex::new(0),
            )]
        } else {
            (0..n).map(|_| paragraph("앞□뒤")).collect()
        };
        let base = encode(paragraphs);
        let requested = specs(&base);
        crate::work::WORK.set(0);
        reset();
        let result = HwpxStamper::stamp(&base, &requested).unwrap();
        assert_eq!(result.outcome.stamped.len(), n);
        assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
        crate::work::WORK.get()
    };
    for together in [false, true] {
        let small = measure(128, together);
        let large = measure(256, together);
        eprintln!("prose work (together={together}): {small} -> {large}");
        assert!(small > 0 && large > small && large * 10 < small * 21, "{small} -> {large}");
    }
}

// 이것을 실패시키는 것: 칸마다 구역·캐시·문단 원장을 재수집.
#[test]
fn cell_stamp_work_scales_with_targets() {
    use hwpforge_core::table::{Table, TableCell, TableRow};
    let measure = |n| {
        let width = HwpUnit::new(8000).unwrap();
        let table = Table::new(
            (0..n)
                .map(|_| TableRow::new(vec![TableCell::new(vec![paragraph("")], width)]))
                .collect(),
        );
        let base = encode(vec![Paragraph::with_runs(
            vec![Run::table(table, CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )]);
        let request = StampRequestV2 {
            schema_version: 2,
            source_sha256: crate::patch::sha256_hex(&base),
            text: vec![],
            cells: (0..n)
                .map(|row| CellStampSpec {
                    table: 0,
                    at: GridCoord::new(row as u32, 0),
                    label: None,
                    action: CellStampAction::Field {
                        name: format!("cell{row}"),
                        hint: "입력".into(),
                    },
                })
                .collect(),
        };
        crate::work::WORK.set(0);
        reset();
        let result = HwpxStamper::stamp_v2(&base, &request).unwrap();
        assert_eq!(result.outcome.cells.stamped.len(), n);
        assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
        crate::work::WORK.get()
    };
    let small = measure(128);
    let large = measure(256);
    eprintln!("cell work: {small} -> {large}");
    assert!(small > 0 && large > small && large * 10 < small * 21, "{small} -> {large}");
}

// A target that passes eligibility must not fail the output check: nothing falls
// back after the source is edited, so the caller gets an error for an input that
// re-encoding accepts. Any text may reach a name, a hint or the body.
// 이것을 실패시키는 것: 출력 검증의 글자 해석이 디코더나 방출과 달라지는 것
// (예: 첫 U+FEFF 버리기, 공백뿐인 안내문을 빈 안내문으로 정리하지 않기).
#[test]
fn accepted_text_never_fails_the_output_check() {
    // Controls and spaces one by one; letters and digits all take one path.
    let mut pieces: Vec<String> = (0u32..=0x2F)
        .chain([0x41, 0x5B, 0x5D, 0x7E, 0x7F, 0x80, 0x85, 0x9F, 0xA0, 0xAD])
        .chain([0x0300, 0x034F, 0x0600, 0x1100, 0x1161, 0x11A8, 0x180E, 0x2000, 0x2007, 0x200B])
        .chain([0x200D, 0x200E, 0x2028, 0x2029, 0x202E, 0x202F, 0x205F, 0x2060, 0x3000, 0x3164])
        .chain([0xAC00, 0xD7A3, 0xE000, 0xF8FF, 0xFDD0, 0xFE0F, 0xFEFF, 0xFFA0, 0xFFFC, 0xFFFD])
        .chain([0xFFFE, 0xFFFF, 0x10000, 0x1F600, 0x1FFFE, 0xE0001, 0xF0000, 0x10FFFF])
        .filter_map(char::from_u32)
        .map(String::from)
        .collect();
    for text in
        ["]]>", "<hp:t>", "&amp;", "&#x41;", "<!--", "\r\n", "\n\r", ":", "HelpState:wstring:0:"]
    {
        pieces.push(text.into());
    }
    let plain = encode(vec![paragraph("□")]);
    let cells = cells_base();
    let mut accepted = [0usize; 4];
    for piece in &pieces {
        for text in
            [piece.clone(), format!("{piece}가"), format!("가{piece}나"), format!("가{piece}")]
        {
            let prose = |base: &[u8], name: &str, hint: Option<&str>| {
                let mut requested = specs(base);
                requested[0].action =
                    StampAction::Field { name: name.into(), hint: hint.map(Into::into) };
                HwpxStamper::stamp(base, &requested).map(|_| ())
            };
            let mut request = cell_request(&cells);
            request.cells[0].action =
                CellStampAction::Field { name: "칸".into(), hint: text.clone() };
            let mut results = vec![
                (0, prose(&plain, &text, None)),
                (1, prose(&plain, "이름", Some(&text))),
                (2, HwpxStamper::stamp_v2(&cells, &request).map(|_| ())),
            ];
            // Forbidden characters never come out of a decoded body.
            if !text.chars().any(crate::wire_xml::is_xml_forbidden_char) {
                let base = encode(vec![paragraph(&format!("{text}□{text}"))]);
                if specs(&base).len() == 1 {
                    results.push((3, prose(&base, "이름", None)));
                }
            }
            for (kind, result) in results {
                match result {
                    Ok(()) => accepted[kind] += 1,
                    // An unusable name or a blank cell hint is the caller's error.
                    Err(StamperError::ManifestInvariant { .. }) if kind == 0 => {}
                    Err(StamperError::CellStamp(_)) if kind == 2 => {}
                    Err(StamperError::Stamp(_)) if kind == 0 => {}
                    Err(error) => panic!("kind {kind} {text:?}: {error:?}"),
                }
            }
        }
    }
    assert!(accepted.iter().all(|&n| n > 200), "{accepted:?} of {}", pieces.len() * 4);
}
// 이것을 실패시키는 것: 고치지 않는 구역의 읽을 수 없는 속성을 넘기고 원문을 고치기.
#[test]
fn an_unreadable_attribute_in_another_section_is_settled_before_editing() {
    let base = encode_sections(vec![vec![paragraph("□")], vec![paragraph("둘째")]]);
    // Without section settings, tables or fields the other checks do not read this part.
    let second = |attribute: &str| {
        let xml = format!(
            r#"<hs:sec xmlns:hs="http://www.hancom.co.kr/hwpml/2011/section" xmlns:hp="http://www.hancom.co.kr/hwpml/2011/paragraph"><hp:p id="0" paraPrIDRef="0" styleIDRef="0"{attribute}><hp:run charPrIDRef="0"><hp:t>둘째</hp:t></hp:run></hp:p></hs:sec>"#
        );
        let part = package::part(&base, "Contents/section1.xml");
        package::splice_part(&base, "Contents/section1.xml", &part, &xml)
    };
    assert!(matches!(eligibility(&second("")), PreserveDecision::Eligible(_)));
    for attribute in [r#" extra="&bogus;""#, r#" extra="&#0;""#] {
        let base = second(attribute);
        assert!(
            matches!(eligibility(&base), PreserveDecision::Ineligible(reason) if reason.starts_with("document: "))
        );
        reset();
        let error = HwpxStamper::stamp(&base, &specs(&base)).err();
        assert!(!matches!(error, Some(StamperError::DeltaMismatch { .. })), "{error:?}");
        assert_eq!(PRESERVING_APPLIES.get(), 0);
    }
}
// 이것을 실패시키는 것: 조각 안쪽의 첫 U+FEFF 를 문서 표식으로 보고 버리기
// (본문이면 자격 탈락, 안내문이면 출력 검증 실패).
#[test]
fn leading_feff_is_text_in_bodies_names_and_hints() {
    for value in ["\u{FEFF}가", "가\u{FEFF}나", "가\u{FEFF}", "\u{FEFF}\u{FEFF}가"] {
        let base = encode(vec![paragraph(&format!("{value}□뒤"))]);
        for hint in [None, Some(value.to_string())] {
            let mut requested = specs(&base);
            requested[0].action = StampAction::Field { name: value.into(), hint };
            reset();
            let stamped = HwpxStamper::stamp(&base, &requested).unwrap();
            assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0), "{value:?}");
            let tree = xml::Element::parse(&package::section_xml(&stamped.bytes));
            let texts: Vec<_> = tree.descendants("hp:t").iter().map(|t| t.text.clone()).collect();
            assert_eq!(texts, [value, "□", "뒤"]);
            let field = &crate::HwpxFiller::list_fields(&stamped.bytes).unwrap()[0];
            assert_eq!((field.name.as_deref(), field.hint.as_deref()), (Some(value), Some(value)));
        }
        // An element after the text shifts every later byte position.
        let base = encode(vec![paragraph(&format!("{value}a\t□"))]);
        reset();
        HwpxStamper::stamp(&base, &specs(&base)).unwrap();
        assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0), "{value:?}");
        let base = cells_base();
        let mut request = cell_request(&base);
        request.cells[0].action = CellStampAction::Field { name: "칸".into(), hint: value.into() };
        reset();
        let stamped = HwpxStamper::stamp_v2(&base, &request).unwrap();
        assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0), "{value:?}");
        let field = &crate::HwpxFiller::list_fields(&stamped.bytes).unwrap()[0];
        assert_eq!((field.hint.as_deref(), field.current.as_str()), (Some(value), value));
    }
}
// 이것을 실패시키는 것: 힌트 양끝 공백이 빠지거나 길이가 달라진 Direction/Command 방출.
#[test]
fn whitespace_hints_keep_wire_lengths_and_decoded_values() {
    let hint = "  가😀  ";
    let base = encode(vec![paragraph("□")]);
    let mut requested = specs(&base);
    requested[0].action = StampAction::Field { name: "공백".into(), hint: Some(hint.into()) };
    reset();
    let prose = HwpxStamper::stamp(&base, &requested).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
    let cells = cells_base();
    let mut request = cell_request(&cells);
    for spec in &mut request.cells {
        let CellStampAction::Field { hint: value, .. } = &mut spec.action else { unreachable!() };
        *value = hint.into();
    }
    reset();
    let fallback_cells = package::splice(&cells, "<hp:t/>", "<hp:t><![CDATA[ ]]></hp:t>");
    let cells = HwpxStamper::stamp_v2(&cells, &request).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
    let fallback = package::splice(&base, "<hp:t>□</hp:t>", "<hp:t><![CDATA[□]]></hp:t>");
    reset();
    let reencoded = HwpxStamper::stamp(&fallback, &requested).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (0, 1));
    assert_eq!(
        serde_json::to_value(crate::HwpxFiller::list_fields(&prose.bytes).unwrap()).unwrap(),
        serde_json::to_value(crate::HwpxFiller::list_fields(&reencoded.bytes).unwrap()).unwrap()
    );
    let mut fallback_request = request.clone();
    fallback_request.source_sha256 = crate::patch::sha256_hex(&fallback_cells);
    reset();
    let reencoded_cells = HwpxStamper::stamp_v2(&fallback_cells, &fallback_request).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (0, 1));
    assert_eq!(
        serde_json::to_value(crate::HwpxFiller::list_fields(&cells.bytes).unwrap()).unwrap(),
        serde_json::to_value(crate::HwpxFiller::list_fields(&reencoded_cells.bytes).unwrap())
            .unwrap()
    );
    for bytes in [&prose.bytes, &cells.bytes] {
        let tree = xml::Element::parse(&package::section_xml(bytes));
        for parameters in tree.descendants("hp:parameters") {
            let values = parameters.descendants("hp:stringParam");
            let direction = values.iter().find(|e| e.attr("name") == Some("Direction")).unwrap();
            let command = values.iter().find(|e| e.attr("name") == Some("Command")).unwrap();
            assert_eq!(direction.text, hint);
            assert_eq!(
                command.text,
                "Clickhere:set:49:Direction:wstring:7:  가😀   HelpState:wstring:0:  "
            );
        }
        let fields = crate::HwpxFiller::list_fields(bytes).unwrap();
        assert!(fields.iter().all(|f| f.hint.as_deref() == Some(hint)));
    }
}

// 이것을 실패시키는 것: 대상 조각마다 부모의 namespace 선언을 문자열로 다시 직렬화.
#[test]
fn stamp_fragment_reuses_parent_namespace_scope() {
    let aliases = (0..64).map(|i| format!(" xmlns:alias{i}=\"urn:alias:{i}\"")).collect::<String>();
    let base =
        package::splice(&encode(vec![paragraph("□")]), "<hs:sec ", &format!("<hs:sec{aliases} "));
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let raw = RawPackage::read(&base).unwrap();
    let text = super::super::apply::preflight_text(&decoded.document, &specs(&base)).unwrap();
    let PreserveDecision::Eligible(plan) = plan(
        &base,
        &decoded,
        &raw,
        &text,
        &CellApplyPlan { edits: vec![], ignored: 0, skipped_guarded: vec![] },
    )
    .unwrap() else {
        panic!("ineligible")
    };
    let section = &plan.sections[0];
    let target = &section.targets[0];
    let (span, replacement) = &section.replacements[target.replacement_index];
    let edit = StampSourceEdit {
        path: target.path.clone(),
        outer: target.outer.clone(),
        span: span.clone(),
        replacement: replacement.clone(),
        field_ids: target.fields.iter().map(|f| f.id).collect(),
    };
    let facts = DerivedFacts::collect(&raw, &decoded).unwrap();
    let context = facts.stamp_context(0).unwrap();
    let before = hwpforge_core::source_xml::source_work();
    facts.check_stamp_source(&context, &edit).unwrap();
    let after = hwpforge_core::source_xml::source_work();
    assert_eq!(after.0 - before.0, 1);
    assert_eq!(after.1 - before.1, edit.replacement.len() + "<wrapper></wrapper>".len());
}

fn assert_hint_wire(bytes: &[u8], hint: &str, body: &str) {
    let tree = xml::Element::parse(&package::section_xml(bytes));
    let fields = tree.descendants("hp:fieldBegin");
    assert_eq!(fields.len(), 1);
    let parameters = fields[0].find("hp:parameters").descendants("hp:stringParam");
    let value = |name| &parameters.iter().find(|p| p.attr("name") == Some(name)).unwrap().text;
    assert_eq!(value("Direction"), hint);
    let rest =
        format!("Direction:wstring:{}:{hint} HelpState:wstring:0:  ", hint.encode_utf16().count());
    assert_eq!(
        value("Command"),
        &format!("Clickhere:set:{}:{rest}", rest.encode_utf16().count() - 1)
    );
    let text = tree.descendants("hp:t");
    assert_eq!(text.len(), 1);
    assert!(text[0].descendants("hp:lineBreak").is_empty());
    assert_eq!(text[0].text, body);
}

// 이것을 실패시키는 것: preflight 기본값을 표시 글자로 되돌리기,
// 보존 경로 또는 재인코드 경로에서 계획의 안내문 대신 표시 글자를 쓰기,
// 지정 안내문을 이름으로 덮기, 산문·이름 안내문의 정리 생략.
#[test]
fn prose_hint_default_and_explicit_values_share_all_entry_points() {
    for (name, hint, expected) in [
        ("이름😀", None, "이름😀"),
        ("이름😀", Some("지정 안내"), "지정 안내"),
        ("이름😀", Some("  앞 \r\n \n\r 뒤  "), "  앞 뒤  "),
        ("이름😀", Some("앞\0\r\n뒤"), "앞 뒤"),
        ("이름😀", Some("\r\n\n\r"), ""),
        ("이름\n😀", None, "이름 😀"),
    ] {
        let base = encode(vec![paragraph("(서명 또는 인)")]);
        let mut requested = specs(&base);
        requested[0].action =
            StampAction::Field { name: name.into(), hint: hint.map(String::from) };
        for fallback in [false, true] {
            let input = if fallback {
                package::splice(
                    &base,
                    "<hp:t>(서명 또는 인)</hp:t>",
                    "<hp:t><![CDATA[(서명 또는 인)]]></hp:t>",
                )
            } else {
                base.clone()
            };
            reset();
            let result = HwpxStamper::stamp(&input, &requested).unwrap();
            assert_eq!(
                (PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()),
                if fallback { (0, 1) } else { (1, 0) }
            );
            assert_hint_wire(&result.bytes, expected, "(서명 또는 인)");
            assert_eq!(result.manifest.fields[0].field.hint.as_deref(), Some(expected));
            assert_eq!(result.manifest.fields[0].field.current, "(서명 또는 인)");
            // 이것을 실패시키는 것: fill 시 기존 표시 글자를 새 값 앞에 남기기.
            let filled = crate::HwpxFiller::fill(
                &result.bytes,
                &std::collections::BTreeMap::from([(name.into(), "새 값".into())]),
            )
            .unwrap();
            assert_hint_wire(&filled.bytes, expected, "새 값");
        }
        let mut direct = HwpxDecoder::decode(&base).unwrap();
        super::super::apply(&mut direct.document, &requested).unwrap();
        let inventory = hwpforge_core::field_inventory::FieldInventory::from_sections(
            direct.document.sections(),
        );
        assert_eq!(inventory.fields()[0].hint().as_deref(), Some(expected));
    }
}

// 이것을 실패시키는 것: 바이트 입구 또는 공개 apply_cells의 안내문 정리 생략,
// 정리 전 안내문을 outcome에 싣기, 줄바꿈만 있는 칸 안내문을 승인.
#[test]
fn cell_hint_breaks_match_body_outcome_and_manifest() {
    for (hint, expected) in [
        ("앞\r\n뒤", "앞 뒤"),
        ("앞\n뒤", "앞 뒤"),
        ("앞\r뒤", "앞 뒤"),
        ("앞\0\r\n뒤", "앞 뒤"),
        ("  앞  \r\n \n\r  뒤  ", "  앞 뒤  "),
        ("\r\n\n\r", ""),
    ] {
        let base = encode(vec![Paragraph::with_runs(
            vec![Run::table(
                hwpforge_core::table::Table::new(vec![hwpforge_core::table::TableRow::new(vec![
                    hwpforge_core::table::TableCell::new(
                        vec![paragraph("")],
                        HwpUnit::new(8000).unwrap(),
                    ),
                ])]),
                CharShapeIndex::new(0),
            )],
            ParaShapeIndex::new(0),
        )]);
        let mut request = cell_request(&base);
        request.cells.truncate(1);
        request.cells[0].action = CellStampAction::Field { name: "칸".into(), hint: hint.into() };
        let mut direct = HwpxDecoder::decode(&base).unwrap();
        let direct_result = super::super::apply_cells(&mut direct.document, &request.cells);
        if expected.is_empty() {
            assert!(matches!(direct_result, Err(super::super::CellStampError::BlankHint { .. })));
        } else {
            let outcome = direct_result.unwrap();
            assert_eq!(outcome.stamped[0].hint, expected);
            let bytes = crate::HwpxEncoder::encode(
                &direct.document.validate().unwrap(),
                &direct.style_store,
                &direct.image_store,
            )
            .unwrap();
            assert_hint_wire(&bytes, expected, expected);
        }
        for fallback in [false, true] {
            let input = if fallback {
                package::splice(&base, "<hp:t/>", "<hp:t><![CDATA[ ]]></hp:t>")
            } else {
                base.clone()
            };
            request.source_sha256 = crate::patch::sha256_hex(&input);
            reset();
            let result = HwpxStamper::stamp_v2(&input, &request);
            if expected.is_empty() {
                assert!(matches!(
                    result,
                    Err(StamperError::CellStamp(super::super::CellStampError::BlankHint { .. }))
                ));
                continue;
            }
            let result = result.unwrap();
            assert_eq!(
                (PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()),
                if fallback { (0, 1) } else { (1, 0) }
            );
            assert_hint_wire(&result.bytes, expected, expected);
            assert_eq!(result.outcome.cells.stamped[0].hint, expected);
            assert_eq!(result.manifest.fields[0].field.hint.as_deref(), Some(expected));
            assert_eq!(result.manifest.fields[0].field.current, expected);
        }
    }
}

// 이것을 실패시키는 것: 라벨 정리에서 고정폭 빈칸(U+001F)을 공백으로 보지 않기.
#[test]
fn suggestions_from_a_label_with_a_fixed_width_space_can_be_used_as_they_are() {
    use hwpforge_core::table::{Table, TableCell, TableRow};
    let width = HwpUnit::new(8000).unwrap();
    let base = encode(vec![Paragraph::with_runs(
        vec![Run::table(
            Table::new(vec![TableRow::new(vec![
                TableCell::new(vec![paragraph("·\u{1F}담당 \u{1F}강사\u{1F}")], width),
                TableCell::new(vec![paragraph("")], width),
            ])]),
            CharShapeIndex::new(0),
        )],
        ParaShapeIndex::new(0),
    )]);
    let plan = HwpxStamper::plan_bytes_v2(&base).unwrap();
    let candidate = &plan.cells[0];
    assert_eq!(candidate.suggested_name.as_deref(), Some("· 담당 강사"));
    assert_eq!(candidate.suggested_hint.as_deref(), Some("· 담당 강사"));
    let mut request = cell_request(&base);
    request.cells = vec![CellStampSpec {
        table: 0,
        at: candidate.at,
        label: None,
        action: CellStampAction::Field {
            name: candidate.suggested_name.clone().unwrap(),
            hint: candidate.suggested_hint.clone().unwrap(),
        },
    }];
    reset();
    let stamped = HwpxStamper::stamp_v2(&base, &request).unwrap();
    assert_eq!((PRESERVING_APPLIES.get(), REENCODE_APPLIES.get()), (1, 0));
    let field = &crate::HwpxFiller::list_fields(&stamped.bytes).unwrap()[0];
    assert_eq!(
        (field.hint.as_deref(), field.current.as_str()),
        (Some("· 담당 강사"), "· 담당 강사")
    );
}
// 이것을 실패시키는 것: suggested_hint에 normalized 대신 raw를 쓰기.
#[test]
fn multiline_label_suggests_single_line_hint_without_changing_raw() {
    use hwpforge_core::table::{Table, TableCell, TableRow};
    let width = HwpUnit::new(8000).unwrap();
    let base = encode(vec![Paragraph::with_runs(
        vec![Run::table(
            Table::new(vec![TableRow::new(vec![
                TableCell::new(vec![paragraph("교육부/\n산업통상부")], width),
                TableCell::new(vec![paragraph("")], width),
            ])]),
            CharShapeIndex::new(0),
        )],
        ParaShapeIndex::new(0),
    )]);
    let plan = HwpxStamper::plan_bytes_v2(&base).unwrap();
    let candidate = &plan.cells[0];
    assert_eq!(candidate.labels[0].raw, "교육부/\n산업통상부");
    assert_eq!(candidate.suggested_hint.as_deref(), Some("교육부/ 산업통상부"));
    let request = StampRequestV2 {
        schema_version: 2,
        source_sha256: crate::patch::sha256_hex(&base),
        text: vec![],
        cells: vec![CellStampSpec {
            table: candidate.table,
            at: candidate.at,
            label: None,
            action: CellStampAction::Field {
                name: "부처".into(),
                hint: candidate.suggested_hint.clone().unwrap(),
            },
        }],
    };
    let result = HwpxStamper::stamp_v2(&base, &request).unwrap();
    let tree = xml::Element::parse(&package::section_xml(&result.bytes));
    let target = tree.descendants("hp:tc")[1];
    let text = target.descendants("hp:t");
    assert_eq!(text.len(), 1);
    assert_eq!(text[0].text, "교육부/ 산업통상부");
    assert!(text[0].descendants("hp:lineBreak").is_empty());
    let direction = target
        .descendants("hp:stringParam")
        .into_iter()
        .find(|p| p.attr("name") == Some("Direction"))
        .unwrap();
    assert_eq!(direction.text, text[0].text);
}
