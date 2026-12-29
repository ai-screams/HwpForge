use super::preserving_delete_tests::{
    carry_base, extra, paragraph, replace, table_base, table_host, xml,
};
use super::*;
use hwpforge_core::{Control, ImageStore, PageSettings, Section};
use hwpforge_foundation::{CharShapeIndex, ParaShapeIndex};

const SECTION: &str = "Contents/section0.xml";
const ANCHOR: ParagraphLocator = ParagraphLocator { section: 0, index: 1 };

fn encoded(paragraphs: Vec<Paragraph>) -> Vec<u8> {
    let mut document = Document::new();
    document.add_section(Section::with_paragraphs(paragraphs, PageSettings::a4()));
    crate::HwpxEncoder::encode(
        &document.validate().unwrap(),
        &crate::style_store_for_preset("default").unwrap(),
        &ImageStore::new(),
    )
    .unwrap()
}
fn carried(paragraphs: Vec<Paragraph>) -> Vec<u8> {
    extra(&encoded(paragraphs), "Scripts/opaque.bin", b"carry")
}
fn insert(
    base: &[u8],
    index: usize,
    position: InsertPosition,
) -> Result<Vec<u8>, StructuralEditError> {
    HwpxStructuralEditor::insert_paragraphs(
        base,
        ParagraphLocator { section: 0, index },
        position,
        &["추가".into()],
    )
}
fn refused(base: &[u8], index: usize, position: InsertPosition, reason: PreservingInsertReason) {
    assert_eq!(
        insert(base, index, position).unwrap_err(),
        StructuralEditError::PreservingInsertRefused {
            admission: Box::new(super::preserving_delete_tests::original_error(base)),
            reason: reason.to_string(),
        }
    );
}
fn control_paragraph(control: Control) -> Paragraph {
    Paragraph::with_runs(
        vec![Run::control(control, CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    )
}
fn click_here() -> Control {
    Control::Field {
        field_type: hwpforge_foundation::FieldType::ClickHere,
        hint_text: None,
        help_text: None,
        name: Some("대상".into()),
        display_text: "내용".into(),
    }
}

// 이것을 실패시키는 것: 앵커 첫 run 검사 생략.
// 이것을 실패시키는 것: 첫 run 범위의 같음 비교를 포함 비교로 변경.
// 이것을 실패시키는 것: 첫 run 대신 앵커 문단 전체의 손실 검사.
#[test]
fn inline_style_loss_blocks_only_the_first_run() {
    let base = replace(&carry_base(), SECTION, "<hp:t>가", "<hp:t charStyleIDRef='0'>가");
    refused(
        &base,
        1,
        InsertPosition::After,
        PreservingInsertReason::AnchorStyle { section: 0, index: 1 },
    );
    let other = replace(&carry_base(), SECTION, "<hp:t>남음", "<hp:t charStyleIDRef='0'>남음");
    insert(&other, 1, InsertPosition::After).unwrap();

    let mut anchor = table_host();
    anchor.runs.push(Run::text("뒤쪽", CharShapeIndex::new(0)));
    let later = carried(vec![paragraph("처음"), anchor, paragraph("끝")]);
    let later = replace(&later, SECTION, "<hp:t>뒤쪽", "<hp:t charStyleIDRef='0'>뒤쪽");
    let decoded = HwpxDecoder::decode(&later).unwrap();
    assert_eq!(decoded.document.sections()[0].paragraphs[1].runs.len(), 2);
    insert(&later, 1, InsertPosition::After).unwrap();

    let nested = carried(vec![paragraph("처음"), table_host(), paragraph("끝")]);
    let nested = replace(&nested, SECTION, "<hp:t>칸", "<hp:t charStyleIDRef='0'>칸");
    insert(&nested, 1, InsertPosition::After).unwrap();

    let field = carried(vec![paragraph("처음"), control_paragraph(click_here()), paragraph("끝")]);
    let field = replace(&field, SECTION, "<hp:t>내용", "<hp:t charStyleIDRef='0'>내용");
    refused(
        &field,
        1,
        InsertPosition::After,
        PreservingInsertReason::AnchorStyle { section: 0, index: 1 },
    );
}

// 이것을 실패시키는 것: 앵커 첫 run 검사 생략.
#[test]
fn folded_field_across_wire_runs_keeps_first_run_loss_evidence() {
    let memo = Control::Memo {
        content: vec![paragraph("메모")],
        anchor_runs: vec![Run::text("필드본문", CharShapeIndex::new(0))],
        metadata: Default::default(),
    };
    let base = carried(vec![paragraph("처음"), control_paragraph(memo), paragraph("끝")]);
    let base = replace(&base, SECTION, "<hp:t>필드본문", "<hp:t charStyleIDRef='0'>필드본문");
    let decoded = HwpxDecoder::decode(&base).unwrap();
    assert!(matches!(
        decoded.document.sections()[0].paragraphs[1].runs[0].content.as_control(),
        Some(Control::Memo { .. })
    ));
    // The encoder emits the begin, body and end in separate wire runs.
    let source = xml(&base);
    let span = &decoded.source_maps[0].paragraphs[1].outer;
    assert!(source[span.clone()].matches("<hp:run ").count() >= 3);
    refused(
        &base,
        1,
        InsertPosition::After,
        PreservingInsertReason::AnchorStyle { section: 0, index: 1 },
    );
}

// 이것을 실패시키는 것: 삽입 경계에 앵커의 본문 번호 사용.
// 이것을 실패시키는 것: 영향 경계를 항상 본문 끝으로 변경.
#[test]
fn loss_inside_an_affected_table_is_refused() {
    let base = table_base();
    let original = xml(&base);
    let mut package = RawPackage::read(&base).unwrap();
    let at = original.rfind("<hp:t>칸").unwrap();
    let mut changed = original.clone();
    changed.replace_range(at..at + "<hp:t>칸".len(), "<hp:t charStyleIDRef='0'>칸");
    package.replace_text_entry(SECTION, changed);
    let behind = package.write().unwrap();
    refused(
        &behind,
        1,
        InsertPosition::After,
        PreservingInsertReason::LossLocation { section: 0, index: 2 },
    );
    let ahead = replace(&base, SECTION, "<hp:t>칸", "<hp:t charStyleIDRef='0'>칸");
    insert(&ahead, 1, InsertPosition::After).unwrap();
    insert(&behind, 2, InsertPosition::After).unwrap();
}

// 이것을 실패시키는 것: 원시 필드 구간 검사 생략.
// 이것을 실패시키는 것: anchor-style 검사를 보호 필드 검사 앞으로 이동.
#[test]
fn source_field_pair_around_the_insertion_point_is_protected() {
    let base = carried((0..5).map(|i| paragraph(&format!("본문{i}"))).collect());
    let base = replace(&base, SECTION, "<hp:t>본문1</hp:t></hp:run>", "<hp:t>본문1</hp:t></hp:run><hp:linesegarray><hp:fieldBegin id=\"77\" type=\"DATE\"/></hp:linesegarray>");
    let base = replace(&base, SECTION, "<hp:t>본문3</hp:t></hp:run>", "<hp:t>본문3</hp:t></hp:run><hp:linesegarray><hp:fieldEnd beginIDRef=\"77\"/></hp:linesegarray>");
    for anchor in [1, 2] {
        assert_eq!(
            insert(&base, anchor, InsertPosition::After).unwrap_err(),
            StructuralEditError::ProtectedFieldRange {
                section: 0,
                index: anchor + 1,
                detail: "protected field range: paragraph insertion".into()
            }
        );
    }
    assert_eq!(
        insert(&base, 2, InsertPosition::Before).unwrap_err(),
        StructuralEditError::ProtectedFieldRange {
            section: 0,
            index: 2,
            detail: "protected field range: paragraph insertion".into(),
        }
    );
    assert_eq!(
        HwpxStructuralEditor::insert_paragraphs(
            &base,
            ANCHOR,
            InsertPosition::After,
            &["하나".into(), "둘".into()],
        )
        .unwrap_err(),
        StructuralEditError::ProtectedFieldRange {
            section: 0,
            index: 2,
            detail: "protected field range: paragraph insertion".into(),
        }
    );
    failures(&["anchor-style"]);
    assert!(matches!(
        insert(&base, 1, InsertPosition::After),
        Err(StructuralEditError::ProtectedFieldRange { .. })
    ));
    failures(&[]);
    insert(&base, 1, InsertPosition::Before).unwrap();
    insert(&base, 0, InsertPosition::After).unwrap();
    insert(&base, 3, InsertPosition::After).unwrap();
}

use super::preserving_delete_tests::{failures, generated, marker, visits, CACHE, FINAL_CHANGES};
use crate::test_support::xml::Element;

thread_local! {
    static DROP_SPAN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
pub(super) fn tamper_spans(mut spans: Vec<std::ops::Range<usize>>) -> Vec<std::ops::Range<usize>> {
    if DROP_SPAN.with(|c| c.get()) {
        spans.pop();
    }
    spans
}
fn texts(bytes: &[u8]) -> Vec<String> {
    HwpxDecoder::decode(bytes).unwrap().document.sections()[0]
        .paragraphs
        .iter()
        .map(Paragraph::text_content)
        .collect()
}
fn exact_splice(base: &[u8], output: &[u8], index: usize, count: usize) {
    let before = HwpxDecoder::decode(base).unwrap();
    let map = &before.source_maps[0];
    let at = map
        .paragraphs
        .get(index)
        .map_or(map.paragraphs.last().unwrap().outer.end, |p| p.outer.start);
    let after = HwpxDecoder::decode(output).unwrap();
    let first = &after.source_maps[0].paragraphs[index].outer;
    let last = &after.source_maps[0].paragraphs[index + count - 1].outer;
    let result = xml(output);
    let original = xml(base);
    assert_eq!(
        result,
        format!("{}{}{}", &original[..at], &result[first.start..last.end], &original[at..])
    );
}

// 이것을 실패시키는 것: 편집 하나 검사를 지운 채 ID 정책을 Reindex로 변경.
#[test]
fn carry_failure_inserts_into_source_and_keeps_other_bytes() {
    let base = replace(
        &replace(&carry_base(), SECTION, "id=\"0\"", "id=\"004\""),
        SECTION,
        "id=\"2\"",
        "id=\"004\"",
    );
    let result = insert(&base, 1, InsertPosition::After).unwrap();
    exact_splice(&base, &result, 2, 1);
    let tree = Element::parse(&xml(&result));
    let paragraphs: Vec<_> = tree.children.iter().filter(|p| p.name == "hp:p").collect();
    assert_eq!(paragraphs[0].attr("id"), Some("004"));
    assert_eq!(paragraphs[3].attr("id"), Some("004"));
    assert!(paragraphs[2].descendants("hp:linesegarray").is_empty());
    let before = RawPackage::read(&base).unwrap();
    let after = RawPackage::read(&result).unwrap();
    for path in before.entry_paths().filter(|p| *p != SECTION) {
        assert_eq!(before.read_entry(path).unwrap(), after.read_entry(path).unwrap(), "{path}");
    }
    FINAL_CHANGES.with(|c| assert_eq!(c.borrow().rewritten, [SECTION]));
    assert_eq!(texts(&result), ["처음", "가 & <나>끝", "추가", "남음"]);
}

// 이것을 실패시키는 것: admission 결과와 무관하게 보존 삽입 호출.
#[test]
fn admitted_insert_never_enters_the_preserving_path() {
    let base = replace(&generated(), SECTION, "id=\"2\"", "id=\"004\"");
    assert!(admit(&base).is_ok());
    failures(&["input-loss"]);
    let result = insert(&base, 1, InsertPosition::After).unwrap();
    assert!(!visits().contains(&"input-loss"));
    let tree = Element::parse(&xml(&result));
    assert_eq!(
        tree.children.iter().filter(|p| p.name == "hp:p").map(|p| p.attr("id")).collect::<Vec<_>>(),
        [Some("0"), Some("1"), Some("2"), Some("3")]
    );
    failures(&[]);
}

// 이것을 실패시키는 것: 초기 admission 실패도 보존 경로로 재시도.
#[test]
fn early_admission_failures_are_not_retried() {
    for gate in
        ["input-decode", "package-read", "integrity", "admission-encode", "admission-decode"]
    {
        failures(&[gate]);
        assert_eq!(insert(&generated(), 1, InsertPosition::After).unwrap_err(), marker(gate));
        assert!(!visits().contains(&"input-loss"));
    }
    failures(&[]);
}

// 이것을 실패시키는 것: 실패 지점의 사유 또는 위치 번호 변경.
#[test]
fn preserving_insert_assigns_reasons_at_failure_sites() {
    use PreservingInsertReason as R;
    let section = 0;
    let index = 2;
    for (gate, reason) in [
        ("input-loss", R::InputLoss),
        ("header", R::Header),
        ("preview-plan", R::PreviewPlan),
        ("paragraph-references", R::ParagraphReferences),
        ("derived-collect", R::DerivedCollect),
        ("section-source", R::SectionSource { section }),
        ("delete-layout", R::SectionLayout { section }),
        ("anchor-style", R::AnchorStyle { section, index: 1 }),
        ("core-validation", R::Declared { section, index }),
        ("insert-fragment", R::Fragment { section, index }),
        ("insert-markup", R::NewParagraphSource { section, index }),
        ("body-ordinal", R::DerivedEffects { section, index }),
        ("derived-effects", R::DerivedEffects { section, index }),
        ("loss-location", R::LossLocation { section, index }),
        ("derived-check", R::DerivedCheck { section, index }),
        ("anchor-heading", R::AnchorHeading { section, index: 1 }),
        ("write", R::Result),
        ("self-verify", R::Result),
        ("package-final", R::Result),
        ("source-final", R::Result),
        ("preview-apply", R::Result),
        ("preview-final", R::Result),
    ] {
        failures(&["compare", gate]);
        assert_eq!(
            insert(&generated(), 1, InsertPosition::After).unwrap_err(),
            StructuralEditError::PreservingInsertRefused {
                admission: Box::new(marker("compare")),
                reason: reason.to_string()
            },
            "{gate}"
        );
    }
    failures(&[]);
    let mut d = HwpxDecoder::decode(&generated()).unwrap();
    d.document.sections_mut()[0].master_pages =
        Some(vec![hwpforge_core::section::MasterPage::new(
            hwpforge_foundation::ApplyPageType::Both,
            vec![paragraph("master")],
        )]);
    let base =
        crate::HwpxEncoder::encode(&d.document.validate().unwrap(), &d.style_store, &d.image_store)
            .unwrap();
    let base = extra(&base, "Scripts/opaque.bin", b"carry");
    let base = replace(
        &base,
        "Contents/masterpage0.xml",
        "<hp:t>master",
        "<hp:ctrl><hp:colPr colCount='2'/></hp:ctrl><hp:t>master",
    );
    refused(&base, 1, InsertPosition::After, R::MasterPageLayout);
}

// 이것을 실패시키는 것: 삽입 경로에서 저장된 파생 값 검사 호출 생략.
#[test]
fn stored_page_values_behind_the_insertion_are_refused() {
    use hwpforge_core::control::InlinePageKind;
    let page_total =
        control_paragraph(Control::InlinePageNumber { kind: InlinePageKind::TotalPages });
    let with_total = carried(vec![paragraph("처음"), paragraph("기준"), page_total]);
    refused(
        &with_total,
        1,
        InsertPosition::After,
        PreservingInsertReason::DerivedCheck { section: 0, index: 2 },
    );
    let without = carried(vec![paragraph("처음"), paragraph("기준"), paragraph("뒤")]);
    insert(&without, 1, InsertPosition::After).unwrap();
}

// 이것을 실패시키는 것: 규칙 오류를 보존 거부로 감쌈.
// 이것을 실패시키는 것: 문단 수 불일치도 규칙 오류처럼 그대로 반환.
#[test]
fn preserving_insert_keeps_only_four_rule_errors_and_their_order() {
    let base = generated();
    failures(&["compare", "input-loss"]);
    assert_eq!(
        HwpxStructuralEditor::insert_paragraphs(
            &base,
            ParagraphLocator { section: 99, index: 1 },
            InsertPosition::After,
            &["추가".into()]
        )
        .unwrap_err(),
        StructuralEditError::SectionOutOfRange { section: 99, available: 1 }
    );
    assert_eq!(
        insert(&base, 99, InsertPosition::After).unwrap_err(),
        StructuralEditError::ParagraphOutOfRange { section: 0, index: 99, available: 3 }
    );
    failures(&["compare", "anchor-style"]);
    assert_eq!(
        insert(&base, 0, InsertPosition::Before).unwrap_err(),
        StructuralEditError::InsertBeforeSectionProperties { section: 0, index: 0 }
    );
    failures(&["compare", "delete-layout"]);
    assert_eq!(
        insert(&base, 0, InsertPosition::Before).unwrap_err(),
        StructuralEditError::PreservingInsertRefused {
            admission: Box::new(marker("compare")),
            reason: PreservingInsertReason::SectionLayout { section: 0 }.to_string()
        }
    );
    failures(&[]);
    let field = carried(vec![paragraph("처음"), control_paragraph(click_here()), paragraph("끝")]);
    let field = replace(
        &field,
        SECTION,
        "<hp:t>내용</hp:t>",
        "<hp:t>내용</hp:t></hp:run><hp:run charPrIDRef='0'>",
    );
    let decoded = HwpxDecoder::decode(&field).unwrap();
    let end = &decoded.source_maps[0].paragraphs[1].outer;
    let source = xml(&field);
    let cut = source[end.clone()].find("</hp:run><hp:run charPrIDRef='0'>").unwrap() + end.start;
    // Move the closing wire run into the next paragraph without inventing field metadata.
    let closing = source[cut + "</hp:run>".len()..end.end - "</hp:p>".len()].to_owned();
    let mut changed = source.clone();
    changed.replace_range(cut..end.end - "</hp:p>".len(), "</hp:run>");
    let next = HwpxDecoder::decode(&{
        let mut p = RawPackage::read(&field).unwrap();
        p.replace_text_entry(SECTION, changed.clone());
        p.write().unwrap()
    })
    .unwrap();
    let next_span = &next.source_maps[0].paragraphs[2].outer;
    let run = changed[next_span.clone()].find("<hp:run ").unwrap() + next_span.start;
    changed.insert_str(run, &closing);
    let mut package = RawPackage::read(&field).unwrap();
    package.replace_text_entry(SECTION, changed);
    let field = package.write().unwrap();
    // Core 필드의 규칙 오류를 감싸지 않는다.
    assert_eq!(
        insert(&field, 1, InsertPosition::After).unwrap_err(),
        StructuralEditError::ProtectedFieldRange {
            section: 0,
            index: 2,
            detail: "protected field range: paragraph insertion".into()
        }
    );
    for error in [
        StructuralEditError::SpanCountMismatch { section: 0, decoded: 3, wire: 2 },
        StructuralEditError::DeltaMismatch { detail: "delta".into() },
    ] {
        assert_eq!(
            preserving_insert_error(
                marker("compare"),
                PreservingInsertFailure::new(
                    error,
                    PreservingInsertReason::Fragment { section: 0, index: 2 }
                )
            ),
            StructuralEditError::PreservingInsertRefused {
                admission: Box::new(marker("compare")),
                reason: PreservingInsertReason::Fragment { section: 0, index: 2 }.to_string()
            }
        );
    }
}

// 이것을 실패시키는 것: 보존 삽입에서 header 정규화 호출.
// 이것을 실패시키는 것: header 차단 검사 생략.
#[test]
fn header_is_never_rewritten_on_the_preserving_path() {
    let base = crate::test_support::edit_header(&carry_base(), crate::test_support::direct_header);
    let result = insert(&base, 1, InsertPosition::After).unwrap();
    assert_eq!(
        RawPackage::read(&base).unwrap().read_entry("Contents/header.xml").unwrap(),
        RawPackage::read(&result).unwrap().read_entry("Contents/header.xml").unwrap()
    );
    let renumbered =
        replace(&base, "Contents/header.xml", "<hh:charPr id=\"0\"", "<hh:charPr id=\"7\"");
    refused(&renumbered, 1, InsertPosition::After, PreservingInsertReason::Header);
}

// 이것을 실패시키는 것: 삽입 문법에서 tab 제외.
// 이것을 실패시키는 것: 삽입 문법에서 nbSpace 제외.
// 이것을 실패시키는 것: 삽입 문법에서 fwSpace 제외.
// 이것을 실패시키는 것: 빈 시작·끝 쌍을 빈 요소처럼 허용.
// 이것을 실패시키는 것: 삽입 공백 요소의 속성 허용.
// 이것을 실패시키는 것: 삽입 문법에서 줄 캐시 허용.
// 이것을 실패시키는 것: 삭제에도 삽입 문법 적용.
#[test]
fn inserted_markup_grammar_is_exact() {
    let p = "<hp:p id='5' paraPrIDRef='0' styleIDRef='0' pageBreak='0' columnBreak='0' merged='0'><hp:run charPrIDRef='0'><hp:t>가</hp:t></hp:run></hp:p>";
    let prefix = "<hs:sec xmlns:hs='http://www.hancom.co.kr/hwpml/2011/section' xmlns:hp='http://www.hancom.co.kr/hwpml/2011/paragraph' xmlns='http://www.hancom.co.kr/hwpml/2011/paragraph'>";
    let check = |fragment: &str, inserted| {
        let xml = format!("{prefix}{fragment}</hs:sec>");
        let target = prefix.len()..prefix.len() + fragment.len();
        let targets = std::slice::from_ref(&target);
        if inserted {
            delete_source::check_inserted_markup(&xml, targets)
        } else {
            delete_source::check_markup(&xml, targets)
        }
    };
    for fragment in [p.to_owned(), p.replace("hp:", ""), p.replace("<hp:t>가</hp:t>", "<hp:t/>")] {
        check(&fragment, true).unwrap();
    }
    for inline in ["tab", "nbSpace", "fwSpace"] {
        let fragment = p.replace("가", &format!("가<hp:{inline}/>나"));
        check(&fragment, true).unwrap();
        assert!(check(&fragment, false).is_err());
        for invalid in [
            format!("<hp:{inline} unknown='1'/>"),
            format!("<hp:{inline}>x</hp:{inline}>"),
            format!("<hp:{inline}></hp:{inline}>"),
        ] {
            assert!(check(&p.replace("가", &invalid), true).is_err());
        }
    }
    for bad in [
        p.replace("가", "<hp:lineBreak/>"),
        p.replace("</hp:p>", &format!("{CACHE}</hp:p>")),
        p.replace("<hp:t>", "<hp:secPr/><hp:t>"),
        p.replace("<hp:t>", "<hp:ctrl/><hp:t>"),
        p.replace("<hp:t>", "<hp:t xmlns:hp='urn:other'>"),
        p.replace("<hp:t>", "<!--x--><hp:t>"),
        p.replace("<hp:t>", "<?x y?><hp:t>"),
    ] {
        assert!(check(&bad, true).is_err(), "{bad}");
    }
    check(&p.replace("</hp:p>", &format!("{CACHE}</hp:p>")), false).unwrap();
    let local = p
        .replace("<hp:p ", "<hq:p xmlns:hq='http://www.hancom.co.kr/hwpml/2011/paragraph' ")
        .replace("</hp:p>", "</hq:p>");
    let absent = p.replace("hp:", "hq:");
    assert!(check(&format!("{local}{absent}"), true).is_err());
}

// 이것을 실패시키는 것: 새 문단의 접두어를 hp로 고정.
// 이것을 실패시키는 것: 삽입 자리의 조각 문법 검사 생략.
#[test]
fn prefix_follows_the_insertion_point_namespaces() {
    let base = carry_base();
    let mut package = RawPackage::read(&base).unwrap();
    package.replace_text_entry(
        SECTION,
        xml(&base).replace("hp:", "hq:").replace("xmlns:hp=", "xmlns:hq="),
    );
    let base = package.write().unwrap();
    let result = insert(&base, 1, InsertPosition::After).unwrap();
    exact_splice(&base, &result, 2, 1);
    let tree = Element::parse(&xml(&result));
    assert_eq!(tree.children.iter().filter(|p| p.name == "hq:p").count(), 4);
    for declaration in ["", " xmlns:hq='urn:other'"] {
        let base = carry_base();
        let changed = xml(&base)
            .replace("hp:", "hq:")
            .replace("<hq:p ", "<hq:p xmlns:hq='http://www.hancom.co.kr/hwpml/2011/paragraph' ")
            .replacen("<hs:sec ", &format!("<hs:sec{declaration} "), 1);
        let mut package = RawPackage::read(&base).unwrap();
        package.replace_text_entry(SECTION, changed);
        let base = package.write().unwrap();
        HwpxDecoder::decode(&base).unwrap();
        refused(
            &base,
            1,
            InsertPosition::After,
            PreservingInsertReason::NewParagraphSource { section: 0, index: 2 },
        );
    }
}

// 이것을 실패시키는 것: 인코딩된 전체 문단 수 비교 생략.
#[test]
fn fragment_paragraph_count_must_match() {
    DROP_SPAN.with(|c| c.set(true));
    let base = carry_base();
    refused(
        &base,
        0,
        InsertPosition::After,
        PreservingInsertReason::Fragment { section: 0, index: 1 },
    );
    DROP_SPAN.with(|c| c.set(false));
}

// 이것을 실패시키는 것: 빈 문단의 합성 run 기록 분기 제거.
// 이것을 실패시키는 것: 첫 run 노드가 없을 때 통과.
// 이것을 실패시키는 것: 입력 출처가 없을 때 통과.
// 이것을 실패시키는 것: 첫 run의 빈 ranges 허용.
#[test]
fn empty_anchor_uses_recorded_synthetic_source() {
    let base = replace(&carry_base(), SECTION, "<hp:t>남음", "<hp:t charStyleIDRef='0'>남음");
    let base = replace(
        &base,
        SECTION,
        "<hp:run charPrIDRef=\"0\"><hp:t>가 &amp; &lt;나&gt;끝</hp:t></hp:run>",
        "",
    );
    insert(&base, 1, InsertPosition::After).unwrap();
    let mut empty_ranges = HwpxDecoder::decode(&base).unwrap();
    empty_ranges.source_maps[0].set_node_ranges(
        &hwpforge_core::node_path::CorePath::new(0, "paragraphs[2].runs[0]"),
        Vec::new(),
    );
    assert!(preserved_loss::check_first_run(&empty_ranges, 0, 2, SECTION).is_err());
    let mut decoded = HwpxDecoder::decode(&base).unwrap();
    assert!(preserved_loss::check_first_run(&decoded, 0, 1, SECTION).is_ok());
    let mut missing_basis = HwpxDecoder::decode(&base).unwrap();
    missing_basis.source_basis = None;
    assert!(preserved_loss::check_first_run(&missing_basis, 0, 1, SECTION).is_err());
    decoded.source_maps[0] = Default::default();
    assert!(preserved_loss::check_first_run(&decoded, 0, 1, SECTION).is_err());
    let plain = replace(
        &carry_base(),
        SECTION,
        "<hp:run charPrIDRef=\"0\"><hp:t>가 &amp; &lt;나&gt;끝</hp:t></hp:run>",
        "",
    );
    insert(&plain, 1, InsertPosition::After).unwrap();
}

// 이것을 실패시키는 것: 앵커의 제목·목록 검사 생략.
#[test]
fn heading_or_list_anchor_is_refused() {
    use super::preserving_delete_tests::losses::{outline_change_heading, outline_seed};
    let base = outline_seed(1, 2);
    for kind in ["OUTLINE", "NUMBER", "BULLET"] {
        let base = outline_change_heading(&base, true, kind, 0, 1);
        refused(
            &base,
            1,
            InsertPosition::After,
            PreservingInsertReason::AnchorHeading { section: 0, index: 1 },
        );
    }
    let base =
        replace(&carry_base(), SECTION, "<hp:t>가", "<hp:titleMark ignore='false'/><hp:t>가");
    assert_eq!(
        HwpxDecoder::decode(&base).unwrap().document.sections()[0].paragraphs[1].heading_level,
        Some(1)
    );
    refused(
        &base,
        1,
        InsertPosition::After,
        PreservingInsertReason::AnchorHeading { section: 0, index: 1 },
    );
    let base = carried(vec![paragraph("처음"), paragraph(""), paragraph("끝")]);
    let result = insert(&base, 1, InsertPosition::After).unwrap();
    let tree = Element::parse(&xml(&result));
    let paragraphs: Vec<_> = tree.children.iter().filter(|p| p.name == "hp:p").collect();
    assert_eq!(
        paragraphs[2].child("hp:run").attr("charPrIDRef"),
        paragraphs[1].child("hp:run").attr("charPrIDRef")
    );
}

// 이것을 실패시키는 것: 편집 하나 검사를 지운 채 ID 정책을 Reindex로 변경.
#[test]
fn new_paragraph_has_no_line_cache_and_neighbours_keep_theirs() {
    let base = carry_base();
    let mut package = RawPackage::read(&base).unwrap();
    package.replace_text_entry(SECTION, xml(&base).replace("</hp:p>", &format!("{CACHE}</hp:p>")));
    let base = package.write().unwrap();
    let output = insert(&base, 1, InsertPosition::After).unwrap();
    let original = Element::parse(&xml(&base));
    let tree = Element::parse(&xml(&output));
    assert_eq!(
        tree.descendants("hp:linesegarray").len(),
        original.descendants("hp:linesegarray").len()
    );
    let decoded = HwpxDecoder::decode(&output).unwrap();
    let p = &decoded.document.sections()[0].paragraphs;
    assert!(p[1].layout_cache.is_some());
    assert!(p[2].layout_cache.is_none());
    assert!(p[3].layout_cache.is_some());
}

// 이것을 실패시키는 것: 끝 삽입 바이트 위치를 마지막 문단의 시작으로 변경.
#[test]
fn end_insert_is_after_the_last_paragraph() {
    let base = carry_base();
    let result = insert(&base, 2, InsertPosition::After).unwrap();
    exact_splice(&base, &result, 3, 1);
}

// 이것을 실패시키는 것: 편집 하나 검사를 지운 채 ID 정책을 Reindex로 변경.
// 영향 경계가 아니라 표·각주가 있는 구역의 삽입 위치와 원문 보존을 확인한다.
#[test]
fn body_index_differs_from_flow_ordinal() {
    let note = control_paragraph(Control::footnote_with_id(77, vec![paragraph("각주")]));
    for base in [table_base(), carried(vec![note, paragraph("본문"), paragraph("끝")])] {
        let result = insert(&base, 1, InsertPosition::After).unwrap();
        exact_splice(&base, &result, 2, 1);
        let before = Element::parse(&xml(&base));
        let after = Element::parse(&xml(&result));
        assert_eq!(after.descendants("hp:sz"), before.descendants("hp:sz"));
        assert_eq!(after.descendants("hp:linesegarray"), before.descendants("hp:linesegarray"));
    }
}

// 이것을 실패시키는 것: 보존할 change의 구역을 0으로 고정.
#[test]
fn second_section_insert_rewrites_only_that_section() {
    let mut d = HwpxDecoder::decode(&generated()).unwrap();
    let second = d.document.sections()[0].clone();
    d.document.add_section(second);
    let base =
        crate::HwpxEncoder::encode(&d.document.validate().unwrap(), &d.style_store, &d.image_store)
            .unwrap();
    let base = extra(&base, "Scripts/opaque.bin", b"carry");
    let result = HwpxStructuralEditor::insert_paragraphs(
        &base,
        ParagraphLocator { section: 1, index: 1 },
        InsertPosition::After,
        &["추가".into()],
    )
    .unwrap();
    FINAL_CHANGES.with(|c| assert_eq!(c.borrow().rewritten, ["Contents/section1.xml"]));
    assert_eq!(
        RawPackage::read(&base).unwrap().read_entry(SECTION).unwrap(),
        RawPackage::read(&result).unwrap().read_entry(SECTION).unwrap()
    );
}

// 이것을 실패시키는 것: 인코딩한 삽입 조각의 문단 순서를 뒤집음.
#[test]
fn block_insert_keeps_order_ids_and_absence_of_caches() {
    let base = replace(&carry_base(), SECTION, "id=\"2\"", "id=\"007\"");
    let result = HwpxStructuralEditor::insert_paragraphs(
        &base,
        ANCHOR,
        InsertPosition::After,
        &["하나".into(), "둘".into(), "셋".into()],
    )
    .unwrap();
    exact_splice(&base, &result, 2, 3);
    assert_eq!(texts(&result), ["처음", "가 & <나>끝", "하나", "둘", "셋", "남음"]);
    let tree = Element::parse(&xml(&result));
    let ps: Vec<_> = tree.children.iter().filter(|p| p.name == "hp:p").collect();
    assert_eq!(ps[5].attr("id"), Some("007"));
    assert_eq!(
        ps[2..5].iter().map(|p| p.attr("id")).collect::<Vec<_>>(),
        [Some("2"), Some("3"), Some("4")]
    );
    for p in &ps[2..5] {
        assert!(p.descendants("hp:linesegarray").is_empty());
    }
}

// 이것을 실패시키는 것: 삽입 문법에서 tab 제외.
#[test]
fn plain_text_special_characters() {
    for (text, expected) in [
        ("", "<hp:t/>"),
        ("가\t나", "<hp:t>가<hp:tab/>나</hp:t>"),
        ("가\u{a0}나", "<hp:t>가<hp:nbSpace/>나</hp:t>"),
        ("가\u{1f}나", "<hp:t>가<hp:fwSpace/>나</hp:t>"),
    ] {
        let output = HwpxStructuralEditor::insert_paragraphs(
            &carry_base(),
            ANCHOR,
            InsertPosition::After,
            &[text.into()],
        )
        .unwrap();
        assert_eq!(texts(&output)[2], text);
        let tree = Element::parse(&xml(&output));
        let p: Vec<_> = tree.children.iter().filter(|p| p.name == "hp:p").collect();
        assert_eq!(p[2].child("hp:run").child("hp:t"), &Element::parse(expected));
    }
}

// 이것을 실패시키는 것: Preview 경고를 글자 정리 경고 앞에 추가.
#[test]
fn removed_characters_and_preview_are_reported_in_order() {
    let base = extra(&carry_base(), "Preview/PrvText.txt", b"derived");
    let base = replace(
        &base,
        "META-INF/container.xml",
        "</ocf:rootfiles>",
        "<ocf:rootfile full-path='Preview/PrvText.txt' media-type='text/plain'/></ocf:rootfiles>",
    );
    let expected_warnings = HwpxDecoder::decode(&base).unwrap().warnings;
    let result = HwpxStructuralEditor::insert_paragraphs_with_codec_diagnostics(
        &base,
        ANCHOR,
        InsertPosition::After,
        &["삽\u{1}입".into()],
    )
    .unwrap();
    assert_eq!(result.decode_warnings, expected_warnings);
    assert_eq!(
        result.encode_warnings.iter().map(crate::EncodeWarning::code).collect::<Vec<_>>(),
        ["XML_FORBIDDEN_CHARS_REMOVED", "PREVIEW_REMOVED"]
    );
    assert_eq!(texts(&result.value)[2], "삽입");
    assert!(format!("{:?}", result.encode_warnings[0]).contains("new paragraph 2"));
    let package = RawPackage::read(&result.value).unwrap();
    assert!(!package.entry_paths().any(|p| p.starts_with("Preview/")));
    let tree = Element::parse(&package.read_text_entry("META-INF/container.xml").unwrap());
    assert!(!tree
        .descendants("ocf:rootfile")
        .iter()
        .any(|n| n.attr("full-path").is_some_and(|p| p.starts_with("Preview/"))));
}

// 이것을 실패시키는 것: 삽입 위치를 한 문단 앞당김.
#[test]
fn plain_and_empty_inserts_are_undone_by_preserving_delete() {
    let base = carry_base();
    for text in ["추가", ""] {
        let output = HwpxStructuralEditor::insert_paragraphs(
            &base,
            ANCHOR,
            InsertPosition::After,
            &[text.into()],
        )
        .unwrap();
        let restored = HwpxStructuralEditor::delete_paragraphs(
            &output,
            &[ParagraphLocator { section: 0, index: 2 }],
        )
        .unwrap();
        assert_eq!(xml(&restored), xml(&base));
    }
}

// 이것을 실패시키는 것: 삽입 위치를 한 문단 앞당김.
#[test]
fn block_insert_is_undone_one_paragraph_at_a_time() {
    let base = carry_base();
    let mut output = HwpxStructuralEditor::insert_paragraphs(
        &base,
        ANCHOR,
        InsertPosition::After,
        &["하나".into(), "둘".into(), "셋".into()],
    )
    .unwrap();
    let targets: Vec<_> = (2..5).map(|index| ParagraphLocator { section: 0, index }).collect();
    assert_eq!(
        HwpxStructuralEditor::delete_paragraphs(&output, &targets).unwrap_err(),
        StructuralEditError::PreservingDeleteRefused {
            admission: Box::new(super::preserving_delete_tests::original_error(&output)),
            reason: PreservingDeleteReason::RequestCount.to_string()
        }
    );
    for target in targets.iter().rev() {
        output = HwpxStructuralEditor::delete_paragraphs(&output, &[*target]).unwrap();
    }
    assert_eq!(xml(&output), xml(&base));
}

// 이것을 실패시키는 것: 삭제의 평문 출처 검사 생략.
#[test]
fn inserted_inline_markup_stays_undeletable() {
    let base = HwpxStructuralEditor::insert_paragraphs(
        &carry_base(),
        ANCHOR,
        InsertPosition::After,
        &["가\t나".into()],
    )
    .unwrap();
    assert_eq!(
        HwpxStructuralEditor::delete_paragraphs(
            &base,
            &[ParagraphLocator { section: 0, index: 2 }]
        )
        .unwrap_err(),
        StructuralEditError::PreservingDeleteRefused {
            admission: Box::new(super::preserving_delete_tests::original_error(&base)),
            reason: PreservingDeleteReason::PlainSource { section: 0, index: 2 }.to_string()
        }
    );
}

// 이것을 실패시키는 것: 삽입 위치를 한 문단 앞당김.
#[test]
fn insert_into_an_insert_result() {
    let base = carry_base();
    let once = insert(&base, 1, InsertPosition::After).unwrap();
    let twice = insert(&once, 2, InsertPosition::After).unwrap();
    assert_eq!(texts(&twice), ["처음", "가 & <나>끝", "추가", "추가", "남음"]);
    exact_splice(&once, &twice, 3, 1);
}
