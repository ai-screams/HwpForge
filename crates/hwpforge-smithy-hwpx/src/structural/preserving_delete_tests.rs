use super::*;
use hwpforge_core::{ImageStore, PageSettings, Section};
use hwpforge_foundation::{CharShapeIndex, ParaShapeIndex};
use std::io::{Cursor, Read, Write};
const SECTION: &str = "Contents/section0.xml";
const TARGET: ParagraphLocator = ParagraphLocator { section: 0, index: 1 };

fn paragraph(text: &str) -> Paragraph {
    Paragraph::with_runs(vec![Run::text(text, CharShapeIndex::new(0))], ParaShapeIndex::new(0))
}
fn generated() -> Vec<u8> {
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![paragraph("처음"), paragraph("가 & <나>끝"), paragraph("남음")],
        PageSettings::a4(),
    ));
    crate::HwpxEncoder::encode(
        &doc.validate().unwrap(),
        &crate::style_store_for_preset("default").unwrap(),
        &ImageStore::new(),
    )
    .unwrap()
}
fn replace(base: &[u8], part: &str, from: &str, to: &str) -> Vec<u8> {
    let mut package = RawPackage::read(base).unwrap();
    let xml = package.read_text_entry(part).unwrap();
    assert!(xml.contains(from), "missing {from}");
    package.replace_text_entry(part, xml.replacen(from, to, 1));
    package.write().unwrap()
}
fn extra(base: &[u8], part: &str, value: &[u8]) -> Vec<u8> {
    let mut input = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..input.len() {
        let mut entry = input.by_index(i).unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        out.start_file(
            entry.name().unwrap(),
            zip::write::SimpleFileOptions::default().compression_method(entry.compression()),
        )
        .unwrap();
        out.write_all(&bytes).unwrap();
    }
    out.start_file(part, zip::write::SimpleFileOptions::default()).unwrap();
    out.write_all(value).unwrap();
    out.finish().unwrap().into_inner()
}
fn carry_base() -> Vec<u8> {
    extra(&generated(), "Scripts/opaque.bin", b"unrelated payload")
}
fn xml(base: &[u8]) -> String {
    RawPackage::read(base).unwrap().read_text_entry(SECTION).unwrap()
}
fn original_error(base: &[u8]) -> StructuralEditError {
    match admit(base) {
        Err(e) => e,
        Ok(_) => panic!("admission unexpectedly succeeded"),
    }
}

// 이것을 실패시키는 것: 공개 삭제에서 BOM 원문 좌표 불일치 또는 삭제 범위 밖 재작성.
#[test]
fn public_delete_with_bom_preserves_bytes_outside_decoder_paragraph_range() {
    let plain = carry_base();
    let base = replace(&plain, SECTION, "<?xml", "\u{feff}<?xml");
    assert!(matches!(original_error(&base), StructuralEditError::UncarriedZipEntries { .. }));
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let span = &decoded.source_maps[0].paragraphs[TARGET.index].outer;
    let plain_decoded = HwpxDecoder::decode(&plain).unwrap();
    let plain_span = &plain_decoded.source_maps[0].paragraphs[TARGET.index].outer;
    assert_eq!(span, &(plain_span.start + 3..plain_span.end + 3));
    let original = xml(&base);
    assert!(original.starts_with('\u{feff}'));
    assert!(original[span.clone()].starts_with("<hp:p id=\"1\""));

    let result = HwpxStructuralEditor::delete_paragraphs(&base, &[TARGET]).unwrap();
    assert_eq!(xml(&result), format!("{}{}", &original[..span.start], &original[span.end..]));
    let after = HwpxDecoder::decode(&result).unwrap();
    assert_eq!(
        after.document.sections()[0]
            .paragraphs
            .iter()
            .map(Paragraph::text_content)
            .collect::<Vec<_>>(),
        ["처음", "남음"]
    );
    let before = RawPackage::read(&base).unwrap();
    let after = RawPackage::read(&result).unwrap();
    for path in before.entry_paths().filter(|p| *p != SECTION) {
        assert_eq!(before.read_entry(path).unwrap(), after.read_entry(path).unwrap(), "{path}");
    }
}

// 이것을 실패시키는 것: BOM 좌표 보정 제거로 대상 p의 미지 속성 검증을 건너뜀.
#[test]
fn public_delete_with_bom_reports_unknown_paragraph_source() {
    let base = replace(&carry_base(), SECTION, "<?xml", "\u{feff}<?xml");
    let base = replace(&base, SECTION, "id=\"1\"", "id=\"1\" mystery='1'");
    let original = xml(&base);
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let span = &decoded.source_maps[0].paragraphs[TARGET.index].outer;
    assert!(original.starts_with('\u{feff}'));
    assert!(original[span.clone()].starts_with("<hp:p id=\"1\" mystery='1'"));
    let error = original_error(&base);
    assert!(matches!(error, StructuralEditError::UncarriedZipEntries { .. }));
    assert_eq!(
        HwpxStructuralEditor::delete_paragraphs(&base, &[TARGET]).unwrap_err(),
        refused_error(&base, PreservingDeleteReason::PlainSource { section: 0, index: 1 })
    );
}

// 이것을 실패시키는 것: carry 실패의 원문 삭제 생략, 생존 ID 재배정, header 재작성.
#[test]
fn carry_failure_deletes_plain_source_and_preserves_ids_and_parts() {
    let base = replace(
        &replace(&carry_base(), SECTION, "id=\"0\"", "id=\"004\""),
        SECTION,
        "id=\"2\"",
        "id=\"004\"",
    );
    assert!(matches!(original_error(&base), StructuralEditError::UncarriedZipEntries { .. }));
    let result =
        HwpxStructuralEditor::delete_paragraphs_with_codec_diagnostics(&base, &[TARGET]).unwrap();
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let span = decoded.source_maps[0].paragraphs[1].outer.clone();
    let original = xml(&base);
    assert_eq!(xml(&result.value), format!("{}{}", &original[..span.start], &original[span.end..]));
    assert_eq!(result.decode_warnings, decoded.warnings);
    FINAL_CHANGES.with(|c| {
        assert_eq!(c.borrow().rewritten, [SECTION]);
        assert!(c.borrow().deleted.is_empty());
    });
    assert!(result.encode_warnings.is_empty());
    let before = RawPackage::read(&base).unwrap();
    let after = RawPackage::read(&result.value).unwrap();
    for path in before.entry_paths().filter(|p| *p != SECTION) {
        assert_eq!(before.read_entry(path).unwrap(), after.read_entry(path).unwrap(), "{path}");
    }
    assert_eq!(
        HwpxStructuralEditor::insert_paragraphs(
            &base,
            TARGET,
            InsertPosition::After,
            &["추가".into()]
        )
        .unwrap_err(),
        original_error(&base)
    );
}

// 이것을 실패시키는 것: 실패 지점의 사유 누락 또는 미지 태그/속성/namespace/control 삭제 승인.
#[test]
fn unsafe_deleted_source_reports_the_failed_proof() {
    let plain = carry_base();
    for (from, to) in [
        ("<hp:t>가", "<hp:t><hp:unknown/>가"),
        ("<hp:t>가", "<hp:t mystery='1'>가"),
        ("<hp:t>가", "<hp:t xmlns:hp='urn:foreign'>가"),
        ("<hp:t>가", "<?unknown x?><hp:t>가"),
        ("<hp:t>가", "<!--unknown--><hp:t>가"),
        ("<hp:t>가", "<hp:ctrl/><hp:t>가"),
        ("http://www.hancom.co.kr/hwpml/2011/section", "urn:foreign-section"),
        ("id=\"1\"", "id=\"1\" mystery='1'"),
        ("id=\"1\"", "id=\"1\" xmlns:odd='urn:odd' odd:pageBreak='1'"),
        ("id=\"1\"", "id=\"1\" merged='true'"),
    ] {
        let base = if from == "id=\"1\"" && to.contains("merged") {
            replace(&plain,SECTION,"id=\"1\" paraPrIDRef=\"0\" styleIDRef=\"0\" pageBreak=\"0\" columnBreak=\"0\" merged=\"0\"", "id=\"1\" paraPrIDRef=\"0\" styleIDRef=\"0\" pageBreak=\"0\" columnBreak=\"0\" merged=\"true\"")
        } else {
            replace(&plain, SECTION, from, to)
        };
        let reason = match to {
            "<hp:t><hp:unknown/>가" => PreservingDeleteReason::InputLoss,
            "<hp:t xmlns:hp='urn:foreign'>가" | "urn:foreign-section" => {
                PreservingDeleteReason::SectionLayout { section: 0 }
            }
            _ => PreservingDeleteReason::PlainSource { section: 0, index: 1 },
        };
        let error = if to.contains("odd:pageBreak") || to.contains("merged") {
            original_error(&base)
        } else {
            refused_error(&base, reason)
        };
        assert_eq!(
            HwpxStructuralEditor::delete_paragraphs(&base, &[TARGET]).unwrap_err(),
            error,
            "{to}"
        );
    }
    for (targets, expected) in [
        (vec![TARGET, TARGET], StructuralEditError::DuplicateTarget { section: 0, index: 1 }),
        (
            vec![ParagraphLocator { section: 0, index: 99 }],
            StructuralEditError::ParagraphOutOfRange { section: 0, index: 99, available: 3 },
        ),
        (
            vec![ParagraphLocator { section: 99, index: 1 }],
            StructuralEditError::SectionOutOfRange { section: 99, available: 1 },
        ),
        (
            vec![ParagraphLocator { section: 0, index: 0 }],
            StructuralEditError::SectionPropertiesParagraph { section: 0, index: 0 },
        ),
    ] {
        assert_eq!(
            HwpxStructuralEditor::delete_paragraphs(&plain, &targets).unwrap_err(),
            expected
        );
    }
}

// 이것을 실패시키는 것: 빈 run/t의 디코더 기록 무시 또는 Unicode/entity/CR 텍스트 재해석.
#[test]
fn recorded_empty_and_text_sources_are_deletable() {
    let base = carry_base();
    let text = xml(&base);
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let slot = &decoded.source_maps[0].text_slots()[1];
    let crate::exchange::TextLocator::TextElement { element_start, element_end, .. } = slot.locator
    else {
        panic!()
    };
    let raw = &text[element_start..element_end];
    for replacement in ["<hp:t/>", "<hp:t></hp:t>", "", "<hp:t>한글&#13;&amp;끝</hp:t>"] {
        let input = replace(&base, SECTION, raw, replacement);
        HwpxStructuralEditor::delete_paragraphs(&input, &[TARGET]).unwrap();
        if replacement.is_empty() {
            let d = HwpxDecoder::decode(&input).unwrap();
            let raw = xml(&input);
            let map = &d.source_maps[0];
            let paragraphs = &d.document.sections()[0].paragraphs;
            let mut wrong = map.clone();
            if let crate::exchange::TextLocator::EmptyRun { run_end, .. } =
                &mut wrong.text_slots_mut()[1].locator
            {
                *run_end += 1;
            } else {
                panic!("empty run must be recorded")
            }
            assert!(delete_source::check(&raw, SECTION, &wrong, 0, &[1], paragraphs).is_err());
            let mut wrong = map.clone();
            wrong.set_node_coverage(
                &hwpforge_core::node_path::CorePath::new(0, "paragraphs[1].runs[0].text"),
                crate::decoder::source_map::SourceCoverage::Complete(
                    std::iter::once(0..1).collect(),
                ),
            );
            assert!(delete_source::check(&raw, SECTION, &wrong, 0, &[1], paragraphs).is_err());
            let mut wrong = map.clone();
            wrong.text_slots_mut()[1].original_text = "unrecorded".into();
            let mut ps = paragraphs.clone();
            ps[1].runs[0] = Run::text("unrecorded", CharShapeIndex::new(0));
            assert!(delete_source::check(&raw, SECTION, &wrong, 0, &[1], &ps).is_err());
        }
    }
}

// 이것을 실패시키는 것: Preserve일 때 원본 문단 참조 선검사 생략.
#[test]
fn surviving_reference_to_deleted_id_is_still_refused() {
    let input =
        replace(&carry_base(), SECTION, "<hp:t>남음</hp:t>", "<hp:t paraIDRef='1'>남음</hp:t>");
    assert_eq!(
        HwpxStructuralEditor::delete_paragraphs(&input, &[TARGET]).unwrap_err(),
        refused_error(&input, PreservingDeleteReason::ParagraphReferences)
    );
}

// 이것을 실패시키는 것: 빈 요청 앞에 decode/무결성/Preview gate 배치.
#[test]
fn empty_delete_ignores_every_admission_gate() {
    failures(&[]);
    crate::derived_values::COLLECTIONS.with(|c| c.set(0));
    let signed = extra(&carry_base(), "META-INF/signatures.xml", b"<signatures/>");
    for input in
        [vec![], b"broken".to_vec(), signed, extra(&generated(), "Preview/PrvText.txt", b"preview")]
    {
        let result =
            HwpxStructuralEditor::delete_paragraphs_with_codec_diagnostics(&input, &[]).unwrap();
        assert_eq!(result.value, input);
        assert!(result.decode_warnings.is_empty());
        assert!(result.encode_warnings.is_empty());
        assert!(visits().is_empty());
        assert_eq!(crate::derived_values::COLLECTIONS.with(|c| c.get()), 0);
    }
}
thread_local! {
    static FAIL: std::cell::RefCell<Vec<&'static str>> = const {std::cell::RefCell::new(Vec::new())};
    static VISITS: std::cell::RefCell<Vec<&'static str>> = const {std::cell::RefCell::new(Vec::new())};
}
fn marker(stage: &str) -> StructuralEditError {
    StructuralEditError::NotRoundTripSafe {
        component: format!("injected {stage}"),
        diff_path: "unchanged ordering and fields".into(),
    }
}
pub(super) fn record(stage: &'static str) {
    VISITS.with(|v| v.borrow_mut().push(stage));
}
pub(super) fn checkpoint(stage: &'static str) -> Result<(), StructuralEditError> {
    VISITS.with(|v| v.borrow_mut().push(stage));
    if FAIL.with(|f| f.borrow().contains(&stage)) {
        if stage.starts_with("derived-") {
            Err(verification_error(crate::HwpxError::InvalidStructure {
                detail: format!("injected {stage}"),
            }))
        } else {
            Err(marker(stage))
        }
    } else {
        Ok(())
    }
}
fn failures(stages: &[&'static str]) {
    FAIL.with(|f| *f.borrow_mut() = stages.to_vec());
    VISITS.with(|v| v.borrow_mut().clear());
}
fn visits() -> Vec<&'static str> {
    VISITS.with(|v| v.borrow().clone())
}

// 이것을 실패시키는 것: compare 뒤 carry 호출, encode 오류에서 재시도, A 후단 실패에서 재시도.
#[test]
fn admission_call_boundaries_and_error_precedence_are_exact() {
    let early_calls =
        ["input-decode", "package-read", "integrity", "admission-encode", "admission-decode"];
    for (index, &early) in early_calls.iter().enumerate() {
        failures(&[early]);
        assert_eq!(
            HwpxStructuralEditor::delete_paragraphs(&generated(), &[TARGET]).unwrap_err(),
            marker(early)
        );
        assert_eq!(visits(), early_calls[..=index]);
    }
    failures(&["compare", "carry"]);
    crate::stamp::ZIP_CARRY_CHECKS.with(|c| c.set(0));
    let (d, p, e) = attempt_admission(&generated()).unwrap();
    assert_eq!(e, Some(marker("compare")));
    assert!(!visits().contains(&"carry"));
    assert_eq!(crate::stamp::ZIP_CARRY_CHECKS.with(|c| c.get()), 0);
    drop((d, p));
    failures(&["carry"]);
    HwpxStructuralEditor::delete_paragraphs(&generated(), &[TARGET]).unwrap();
    assert!(visits().contains(&"input-loss"));
    failures(&["target-preflight"]);
    assert_eq!(
        HwpxStructuralEditor::delete_paragraphs(&generated(), &[TARGET]).unwrap_err(),
        marker("target-preflight")
    );
    assert!(!visits().contains(&"input-loss"));
    failures(&[]);
}

fn refused_error(base: &[u8], reason: PreservingDeleteReason) -> StructuralEditError {
    StructuralEditError::PreservingDeleteRefused {
        admission: Box::new(original_error(base)),
        reason: reason.to_string(),
    }
}
fn gate_reason(gate: &str) -> PreservingDeleteReason {
    use PreservingDeleteReason::*;
    match gate {
        "input-loss" => InputLoss,
        "header" => Header,
        "preview-plan" => PreviewPlan,
        "paragraph-references" => ParagraphReferences,
        "derived-collect" => DerivedCollect,
        "section-source" => SectionSource { section: 0 },
        "delete-layout" => SectionLayout { section: 0 },
        "core-validation" => CoreValidation { section: 0, index: 1 },
        "plain-source" => PlainSource { section: 0, index: 1 },
        "body-ordinal" | "derived-effects" => DerivedEffects { section: 0, index: 1 },
        "loss-location" => LossLocation { section: 0, index: 1 },
        "derived-check" => DerivedCheck { section: 0, index: 1 },
        "derived-heading" => DerivedHeading { section: 0, index: 1 },
        "splice" | "preview-apply" | "write" | "self-verify" | "package-final" | "source-final"
        | "preview-final" => Result,
        _ => panic!("unknown gate {gate}"),
    }
}
// 이것을 실패시키는 것: 호출별 사유 교환, admission 객체 교체, 최종 검사 생략.
#[test]
fn preserving_delete_assigns_reasons_at_failure_sites() {
    for gate in [
        "input-loss",
        "header",
        "preview-plan",
        "paragraph-references",
        "derived-collect",
        "section-source",
        "delete-layout",
        "core-validation",
        "plain-source",
        "body-ordinal",
        "derived-effects",
        "loss-location",
        "derived-check",
        "derived-heading",
        "splice",
        "preview-apply",
        "write",
        "self-verify",
        "package-final",
        "source-final",
        "preview-final",
    ] {
        failures(&["compare", gate]);
        let error = HwpxStructuralEditor::delete_paragraphs(&generated(), &[TARGET]).unwrap_err();
        assert_eq!(
            error,
            StructuralEditError::PreservingDeleteRefused {
                admission: Box::new(marker("compare")),
                reason: gate_reason(gate).to_string(),
            },
            "{gate}"
        );
        assert!(visits().contains(&gate), "not reached {gate}");
    }
    failures(&[]);
}

// 이것을 실패시키는 것: facts 중복 수집, admission 성공에 새 gate 적용.
// 이것을 실패시키는 것: delete-layout 체크포인트 제거 또는 배치 검사를 파생 값 수집 앞으로 이동.
#[test]
fn collection_and_policy_are_scoped_to_preserving_delete() {
    failures(&[]);
    crate::derived_values::DECISIONS.with(|d| d.borrow_mut().clear());
    crate::derived_values::COLLECTIONS.with(|c| c.set(0));
    HwpxStructuralEditor::delete_paragraphs(&generated(), &[TARGET]).unwrap();
    assert_eq!(crate::derived_values::COLLECTIONS.with(|c| c.get()), 0);
    assert!(!visits().contains(&"plain-source"));
    failures(&[]);
    crate::derived_values::DECISIONS.with(|d| d.borrow_mut().clear());
    crate::derived_values::COLLECTIONS.with(|c| c.set(0));
    HwpxStructuralEditor::delete_paragraphs(&carry_base(), &[TARGET]).unwrap();
    assert_eq!(crate::derived_values::COLLECTIONS.with(|c| c.get()), 1);
    assert_eq!(crate::derived_values::DECISIONS.with(|d| d.borrow().clone()), ["collect", "check"]);
    let v = visits();
    assert_eq!(
        v,
        [
            "input-decode",
            "package-read",
            "integrity",
            "admission-encode",
            "admission-decode",
            "compare",
            "carry",
            "target-preflight",
            "input-loss",
            "header",
            "preview-plan",
            "paragraph-references",
            "derived-collect",
            "section-source",
            "delete-layout",
            "core-validation",
            "plain-source",
            "body-ordinal",
            "derived-effects",
            "loss-location",
            "derived-check",
            "derived-heading",
            "splice",
            "preview-apply",
            "write",
            "self-verify",
            "package-final",
            "source-final",
            "preview-final"
        ]
    );
    assert!(
        v.iter().position(|s| *s == "derived-collect").unwrap()
            < v.iter().position(|s| *s == "derived-check").unwrap()
    );
    assert!(
        v.iter().position(|s| *s == "derived-check").unwrap()
            < v.iter().position(|s| *s == "derived-heading").unwrap()
    );
    // 이것을 실패시키는 것: 원문만 읽는 배치 검사를 파생 값 수집 앞으로 또는 splice 뒤로 이동.
    assert!(
        v.iter().position(|s| *s == "delete-layout").unwrap()
            < v.iter().position(|s| *s == "plain-source").unwrap()
    );
    assert!(
        v.iter().position(|s| *s == "derived-collect").unwrap()
            < v.iter().position(|s| *s == "delete-layout").unwrap()
    );
    assert!(
        v.iter().position(|s| *s == "derived-heading").unwrap()
            < v.iter().position(|s| *s == "splice").unwrap()
    );
    failures(&[]);
    crate::derived_values::DECISIONS.with(|d| d.borrow_mut().clear());
}

// 이것을 실패시키는 것: 손실 또는 header flag 검사 제거, 두 검사를 admission 성공에도 적용.
#[test]
fn source_guards_use_loss_classification_and_header_flag() {
    let base = carry_base();
    for guard in ["loss", "header"] {
        let (mut d, p, _) = attempt_admission(&base).unwrap();
        if guard == "loss" {
            d.warnings.push(crate::DecodeWarning::ContentLost {
                part: "other.xml".into(),
                path: Default::default(),
                kind: "field_body".into(),
                reason: "discarded input".into(),
            });
        } else {
            d.source_basis = None;
            // 이것을 실패시키는 것: basis 부재를 삭제 허용으로 분류.
            assert!(d.header_blocks_preserving_delete());
        }
        assert_eq!(
            delete_preserving(&base, &[TARGET], d, p).unwrap_err().reason,
            PreservingDeleteReason::InputLoss,
            "{guard}"
        );
    }
    let (mut d, p, _) = attempt_admission(&base).unwrap();
    d.source_basis = None;
    // The existing branch still normalizes a header if needed.
    delete_admitted(&base, &[TARGET], d, p).unwrap();
}

// 이것을 실패시키는 것: 원본 digest/part/coverage/본문 주소/run·text 기록 대응 생략.
#[test]
fn plain_source_requires_decoder_owned_identity() {
    let base = carry_base();
    let d = HwpxDecoder::decode(&base).unwrap();
    let original = xml(&base);
    let map = &d.source_maps[0];
    let paragraphs = &d.document.sections()[0].paragraphs;
    let check = |m: &crate::decoder::source_map::SourceMap, part: &str, s, ps: &[Paragraph]| {
        delete_source::check(&original, part, m, s, &[1], ps)
    };
    check(map, SECTION, 0, paragraphs).unwrap();
    assert!(check(map, "Contents/other.xml", 0, paragraphs).is_err());
    assert!(check(map, SECTION, 1, paragraphs).is_err());
    let mut changed = map.clone();
    changed.source_digest[0] ^= 1;
    assert!(check(&changed, SECTION, 0, paragraphs).is_err());
    let mut changed = map.clone();
    changed.paragraphs[1].outer.start += 1;
    assert!(check(&changed, SECTION, 0, paragraphs).is_err());
    let mut missing = crate::decoder::source_map::SourceMap::default();
    missing.source_digest = map.source_digest;
    missing.paragraphs = map.paragraphs.clone();
    assert!(check(&missing, SECTION, 0, paragraphs).is_err());
    let mut changed = paragraphs.clone();
    changed[1].runs[0] = Run::text("other", CharShapeIndex::new(0));
    assert!(check(map, SECTION, 0, &changed).is_err());
    let mut changed = paragraphs.clone();
    changed[1].runs.push(Run::text("extra", CharShapeIndex::new(0)));
    assert!(check(map, SECTION, 0, &changed).is_err());
    use crate::decoder::source_map::SourceCoverage;
    use hwpforge_core::node_path::{CorePath, NodeKind};
    let node = map.node(&CorePath::new(0, "paragraphs[1]")).unwrap();
    for coverage in [SourceCoverage::Unrecorded, SourceCoverage::Incomplete(node.ranges().to_vec())]
    {
        let corrupt = node.with_coverage(coverage);
        assert!(delete_source::complete(Some(&corrupt), SECTION, NodeKind::Paragraph).is_err());
    }
    assert!(delete_source::complete(Some(node), SECTION, NodeKind::Table).is_err());
    for path in ["paragraphs[1]", "paragraphs[1].runs[0]", "paragraphs[1].runs[0].text"] {
        let mut corrupt = map.clone();
        corrupt.set_node_coverage(
            &CorePath::new(0, path),
            SourceCoverage::Complete(std::iter::once(0..1).collect()),
        );
        assert!(check(&corrupt, SECTION, 0, paragraphs).is_err());
    }

    let mut changed = paragraphs.clone();
    changed[1].runs[0] = Run::control(
        hwpforge_core::Control::InlinePageNumber {
            kind: hwpforge_core::control::InlinePageKind::TotalPages,
        },
        CharShapeIndex::new(0),
    );
    assert!(check(map, SECTION, 0, &changed).is_err());
    for fault in 0..5 {
        let mut corrupt = map.clone();
        let slot = &mut corrupt.text_slots_mut()[1];
        match fault {
            0 => slot.has_inline_markup = true,
            1 => slot.original_text = "wrong".into(),
            2 => {
                if let crate::exchange::TextLocator::TextElement { element_start, .. } =
                    &mut slot.locator
                {
                    *element_start += 1;
                }
            }
            3 => {
                if let crate::exchange::TextLocator::TextElement {
                    content_end: Some(end), ..
                } = &mut slot.locator
                {
                    *end -= 1;
                }
            }
            _ => slot.locator = crate::exchange::TextLocator::EmptyRun { run_start: 0, run_end: 0 },
        }
        assert!(check(&corrupt, SECTION, 0, paragraphs).is_err());
    }
}

fn table_host() -> Paragraph {
    use hwpforge_core::{Table, TableCell, TableRow};
    let cell =
        TableCell::new(vec![paragraph("칸")], hwpforge_foundation::HwpUnit::new(9000).unwrap());
    Paragraph::with_runs(
        vec![Run::table(Table::new(vec![TableRow::new(vec![cell])]), CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    )
}
const CACHE: &str = r#"<hp:linesegarray><hp:lineseg textpos="0" vertpos="99" vertsize="1000" textheight="1000" baseline="850" spacing="600" horzpos="0" horzsize="9000" flags="393216"/></hp:linesegarray>"#;
fn table_base() -> Vec<u8> {
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![table_host(), paragraph("삭제"), table_host(), paragraph("뒤")],
        PageSettings::a4(),
    ));
    let base = crate::HwpxEncoder::encode(
        &doc.validate().unwrap(),
        &crate::style_store_for_preset("default").unwrap(),
        &ImageStore::new(),
    )
    .unwrap();
    let mut pkg = RawPackage::read(&base).unwrap();
    let x = xml(&base)
        .replace("height=\"0\" heightRelTo=", "height=\"321\" heightRelTo=")
        .replace("</hp:p>", &format!("{CACHE}</hp:p>"));
    pkg.replace_text_entry(SECTION, x);
    extra(&pkg.write().unwrap(), "Scripts/opaque.bin", b"carry")
}

// 이것을 실패시키는 것: 생존 문단 캐시 삭제 또는 표 높이 0 치환 복원.
#[test]
fn body_indices_resolve_across_nested_flows_and_keep_cell_caches() {
    for (adjust, cell_height, caches) in
        [("0", "0", true), ("0", "0", false), ("1", "0", true), ("1", "2400", true)]
    {
        let mut base = table_base();
        if adjust == "1" {
            let mut package = RawPackage::read(&base).unwrap();
            let source = xml(&base).replace("noAdjust=\"0\"", "noAdjust=\"1\"").replace(
                "width=\"9000\" height=\"0\"/>",
                &format!("width=\"9000\" height=\"{cell_height}\"/>"),
            );
            package.replace_text_entry(SECTION, source);
            base = package.write().unwrap();
        }

        if !caches {
            let d = HwpxDecoder::decode(&base).unwrap();
            let r = d.source_maps[0].paragraphs[1].outer.clone();
            let x = xml(&base);
            let edited = x[r].replace(CACHE, "");
            base =
                replace(&base, SECTION, &x[d.source_maps[0].paragraphs[1].outer.clone()], &edited);
        }
        let result = HwpxStructuralEditor::delete_paragraphs(&base, &[TARGET]).unwrap();
        let output = xml(&result);
        assert_eq!(output.matches("height=\"321\" heightRelTo=").count(), 2);
        assert_eq!(output.matches("height=\"0\" heightRelTo=").count(), 0);
        assert_eq!(output.matches(CACHE).count(), 5); // both hosts and surviving cells
        assert!(output.contains("id=\"2\""));
    }
}

// 이것을 실패시키는 것: compare 실패 시 원본 bytes 반환, 차트 재인코드 또는 두 실패 때 carry 오류 선택.
#[test]
fn semantic_compare_failure_can_delete_without_roundtrip_reencoding() {
    use hwpforge_core::{
        chart::{ChartData, ChartType},
        Control,
    };
    let mut doc = Document::new();
    let chart = Paragraph::with_runs(
        vec![Run::control(
            Control::chart(ChartType::Scatter, ChartData::xy(&[("값", &[1.0], &[2.0])])),
            CharShapeIndex::new(0),
        )],
        ParaShapeIndex::new(0),
    );
    doc.add_section(Section::with_paragraphs(
        vec![chart, paragraph("삭제"), paragraph("남음")],
        PageSettings::a4(),
    ));
    let base = crate::HwpxEncoder::encode(
        &doc.validate().unwrap(),
        &crate::style_store_for_preset("default").unwrap(),
        &ImageStore::new(),
    )
    .unwrap();
    let base = replace(&base, "Chart/chart1.xml", "val=\"lineMarker\"", "val=\"marker\"");
    // The chart wire normalizes an unused style; the original chart is retained.
    let original = original_error(&base);
    assert!(matches!(original, StructuralEditError::NotRoundTripSafe { .. }));
    let result = HwpxStructuralEditor::delete_paragraphs(&base, &[TARGET]).unwrap();
    let after = HwpxDecoder::decode(&result).unwrap();
    let paragraphs = &after.document.sections()[0].paragraphs;
    assert_eq!(paragraphs.len(), 2);
    assert!(!paragraphs.iter().any(|p| p.text_content() == "삭제"));
    assert_eq!(paragraphs[1].text_content(), "남음");
    let before_package = RawPackage::read(&base).unwrap();
    let after_package = RawPackage::read(&result).unwrap();
    assert_eq!(
        after_package.read_entry("Chart/chart1.xml").unwrap(),
        before_package.read_entry("Chart/chart1.xml").unwrap()
    );
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let encoded = encode_hwpx(&decoded, crate::stamp::EncodePurpose::Admission).unwrap();
    check_zip_carry(&base, &encoded).unwrap();
    // 이것을 실패시키는 것: admission 재계산 또는 carry 코드로 고정, 이중 wrapping.
    for input in [base.clone(), carry_base()] {
        let decoded = HwpxDecoder::decode(&input).unwrap();
        let source = xml(&input);
        let target = &source[decoded.source_maps[0].paragraphs[1].outer.clone()];
        let input =
            replace(&input, SECTION, target, &target.replacen("<hp:p ", "<hp:p mystery='1' ", 1));
        let expected =
            refused_error(&input, PreservingDeleteReason::PlainSource { section: 0, index: 1 });
        let actual = HwpxStructuralEditor::delete_paragraphs(&input, &[TARGET]).unwrap_err();
        assert_eq!(actual, expected);
        assert_eq!(actual.to_string().matches("; source-preserving deletion: ").count(), 1);
    }
    let both = extra(&base, "Scripts/other.bin", b"carry");
    assert_eq!(attempt_admission(&both).unwrap().2, Some(original));
}

// 이것을 실패시키는 것: 원문 삭제 후 Preview 유지, Preview 경고 중복 또는 descriptor 최종 검증 생략.
#[test]
fn preserving_delete_removes_preview_and_keeps_existing_warning_channel() {
    let base = extra(
        &extra(&carry_base(), "Preview/PrvText.txt", b"unrelated preview"),
        "Preview/PrvImage.png",
        b"fake bitmap",
    );
    let result =
        HwpxStructuralEditor::delete_paragraphs_with_codec_diagnostics(&base, &[TARGET]).unwrap();
    assert_eq!(result.encode_warnings.len(), 1);
    assert_eq!(result.encode_warnings[0].code(), "PREVIEW_REMOVED");
    let pkg = RawPackage::read(&result.value).unwrap();
    assert!(!pkg.entry_paths().any(|p| p.starts_with("Preview/")));
}

// 이것을 실패시키는 것: 한 구역만 처리, ID 없는 생존 문단 재작성, batch마다 facts 재수집.
// 이것을 실패시키는 것: 복수 대상 허용 또는 생존 ID 재배정.
#[test]
fn multiple_sections_and_targets_keep_original_id_spellings() {
    let mut doc = Document::new();
    for _ in 0..2 {
        doc.add_section(Section::with_paragraphs(
            vec![paragraph("시작"), paragraph("삭제1"), paragraph("유지"), paragraph("삭제2")],
            PageSettings::a4(),
        ));
    }
    let mut base = crate::HwpxEncoder::encode(
        &doc.validate().unwrap(),
        &crate::style_store_for_preset("default").unwrap(),
        &ImageStore::new(),
    )
    .unwrap();
    for path in [SECTION, "Contents/section1.xml"] {
        base = replace(&replace(&base, path, "id=\"0\"", "id=\"0009\""), path, " id=\"2\"", "");
    }
    base = extra(&base, "Scripts/opaque.bin", b"carry");
    for targets in [
        vec![TARGET, ParagraphLocator { section: 0, index: 3 }],
        vec![TARGET, ParagraphLocator { section: 1, index: 1 }],
    ] {
        failures(&[]);
        assert_eq!(
            HwpxStructuralEditor::delete_paragraphs(&base, &targets).unwrap_err(),
            refused_error(&base, PreservingDeleteReason::RequestCount)
        );
        // 이것을 실패시키는 것: 한 문단 검사를 원문 보존 검사들 뒤로 이동.
        assert!(!visits().contains(&"input-loss"));
    }
    let result = HwpxStructuralEditor::delete_paragraphs(
        &base,
        &[ParagraphLocator { section: 1, index: 1 }],
    )
    .unwrap();
    let p = RawPackage::read(&result).unwrap();
    assert_eq!(p.read_text_entry(SECTION).unwrap(), xml(&base));
    let output = p.read_text_entry("Contents/section1.xml").unwrap();
    assert!(output.contains("id=\"0009\""));
    assert!(!output.contains("삭제1"));
    assert!(output.contains("삭제2"));
    assert!(!output.contains("id=\"2\""));
}

thread_local! {
    static FINAL_CHANGES:std::cell::RefCell<crate::raw_package::OutputChanges>=const{std::cell::RefCell::new(crate::raw_package::OutputChanges{rewritten:Vec::new(),deleted:Vec::new()})};
    static TAMPER:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
}
pub(super) fn record_changes(changes: &crate::raw_package::OutputChanges) {
    FINAL_CHANGES.with(|c| *c.borrow_mut() = changes.clone());
}
pub(super) fn tamper_preview(bytes: Vec<u8>) -> Vec<u8> {
    if TAMPER.with(|c| c.get()) {
        let mut package = RawPackage::read(&bytes).unwrap();
        let path = "META-INF/container.xml";
        package.replace_text_entry(
            path,
            format!("{}<!--undeclared-->", package.read_text_entry(path).unwrap()),
        );
        package.write().unwrap()
    } else {
        bytes
    }
}

// 이것을 실패시키는 것: finish_edit의 self_verify/package/source_ranges 실제 호출 생략.
#[test]
fn final_bytes_and_declared_delta_are_independently_checked() {
    let base = carry_base();
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let output = HwpxStructuralEditor::delete_paragraphs(&base, &[TARGET]).unwrap();
    let mut expected = decoded.document.clone();
    expected.sections_mut()[0].paragraphs.remove(TARGET.index);
    let changes =
        crate::raw_package::OutputChanges { rewritten: vec![SECTION.into()], ..Default::default() };
    let change = SectionChange {
        ids: ParagraphIds::Preserve,
        section: 0,
        path: SECTION.into(),
        original: xml(&base),
        deleted: vec![TARGET.index],
        inserted: None,
    };
    for kind in ["expected", "package", "source"] {
        let bytes = if kind == "package" {
            extra(&output, "Scripts/undeclared.bin", b"added")
        } else {
            output.clone()
        };
        let mut package = RawPackage::read(&bytes).unwrap();
        if kind == "source" {
            package.replace_text_entry(SECTION, format!("{}<!--undeclared-->", xml(&output)));
        }
        let mut declared = expected.clone();
        if kind == "expected" {
            declared.sections_mut()[0].paragraphs[1] = paragraph("wrong declared text");
        }
        let result = finish_edit(
            &base,
            package,
            &decoded,
            declared,
            &changes,
            std::slice::from_ref(&change),
        );
        assert!(result.is_err(), "tampered {kind} was accepted");
    }
}

// 이것을 실패시키는 것: Preview final 실제 호출 또는 결과 사유 누락.
#[test]
fn preview_final_failure_reports_no_output() {
    let base = extra(&carry_base(), "Preview/PrvText.txt", b"old preview");
    let original = refused_error(&base, PreservingDeleteReason::Result);
    TAMPER.with(|c| c.set(true));
    let result = HwpxStructuralEditor::delete_paragraphs(&base, &[TARGET]);
    TAMPER.with(|c| c.set(false));
    assert_eq!(result.unwrap_err(), original);
}

// 이것을 실패시키는 것: 본문 PAGE/TOTAL_PAGE 표시 허용 복원.
#[test]
fn total_page_recalculation_stays_scoped_to_observed_body_shape() {
    use hwpforge_core::{control::InlinePageKind, section::HeaderFooter, Control};
    for footer in [false, true] {
        let number = Paragraph::with_runs(
            vec![Run::control(
                Control::InlinePageNumber { kind: InlinePageKind::TotalPages },
                CharShapeIndex::new(0),
            )],
            ParaShapeIndex::new(0),
        );
        let mut section = Section::with_paragraphs(
            vec![paragraph("처음"), paragraph("삭제"), paragraph("뒤")],
            PageSettings::a4(),
        );
        if footer {
            section.footers.push(HeaderFooter::all_pages(vec![number]));
        } else {
            section.paragraphs.push(number);
        }
        let mut doc = Document::new();
        doc.add_section(section);
        let base = crate::HwpxEncoder::encode(
            &doc.validate().unwrap(),
            &crate::style_store_for_preset("default").unwrap(),
            &ImageStore::new(),
        )
        .unwrap();
        let base = extra(&base, "Scripts/opaque.bin", b"carry");
        failures(&[]);
        let result = HwpxStructuralEditor::delete_paragraphs(&base, &[TARGET]);
        assert_eq!(
            result.unwrap_err(),
            refused_error(&base, PreservingDeleteReason::DerivedCheck { section: 0, index: 1 })
        );
        assert!(visits().contains(&"derived-check"));
    }
}

// 이것을 실패시키는 것: admission 앞 무결성 검사 제거 또는 그 오류에서 원문 삭제 재시도.
#[test]
fn signed_package_is_refused_before_comparison() {
    let base = extra(&carry_base(), "META-INF/signatures.xml", b"<signature/>");
    failures(&[]);
    let error = HwpxStructuralEditor::delete_paragraphs(&base, &[TARGET]).unwrap_err();
    assert!(matches!(
        error,
        StructuralEditError::Codec(CodecFailure { stage: CodecStage::Decode, .. })
    ));
    assert!(!visits().contains(&"compare"));
    assert!(!visits().contains(&"input-loss"));
}

// 이것을 실패시키는 것: autoNum 객체 번호를 fieldBegin 표시 필드에 연결해 수집 거부.
#[test]
fn stored_object_numbers_use_the_original_number_ledger() {
    use hwpforge_core::control::{AutoNumberFormat, AutoNumberKind};
    for kind in [AutoNumberKind::Table, AutoNumberKind::Picture, AutoNumberKind::Equation] {
        let mut doc = Document::new();
        let number = Run::control(
            hwpforge_core::Control::AutoNumber {
                kind,
                num: 5,
                format: AutoNumberFormat::default(),
            },
            CharShapeIndex::new(0),
        );
        doc.add_section(Section::with_paragraphs(
            vec![
                paragraph("처음"),
                paragraph("삭제"),
                Paragraph::with_runs(vec![number], ParaShapeIndex::new(0)),
            ],
            PageSettings::a4(),
        ));
        let base = crate::HwpxEncoder::encode(
            &doc.validate().unwrap(),
            &crate::style_store_for_preset("default").unwrap(),
            &ImageStore::new(),
        )
        .unwrap();
        let base = extra(&base, "Scripts/opaque.bin", b"carry");
        let result = HwpxStructuralEditor::delete_paragraphs(&base, &[TARGET]).unwrap();
        assert!(xml(&result).contains("num=\"5\""));
    }
}

// 이것을 실패시키는 것: BOM 좌표 보정 또는 namespace·속성·명시 false 검증 제거.
#[test]
fn deleted_markup_grammar_checks_actual_namespaces_and_explicit_false_flags() {
    const ATTRS: &str =
        "id='5' paraPrIDRef='0' styleIDRef='0' pageBreak='0' columnBreak='0' merged='0'";
    let plain=format!("<hp:p {ATTRS}><hp:run charPrIDRef='0'><hp:t>한글&amp;&#13;끝</hp:t></hp:run><hp:linesegarray><hp:lineseg textpos='0'/></hp:linesegarray></hp:p>");
    for bom in ["", "\u{feff}"] {
        let check = |fragment: &str, uri: &str| {
            let prefix = format!(
            "{bom}<hs:sec xmlns:hs='{uri}' xmlns:hp='http://www.hancom.co.kr/hwpml/2011/paragraph'>"
        );
            let xml = format!("{prefix}{fragment}</hs:sec>");
            delete_source::check_markup(
                &xml,
                std::slice::from_ref(&(prefix.len()..prefix.len() + fragment.len())),
            )
        };
        let section = "http://www.hancom.co.kr/hwpml/2011/section";
        check(&plain, section).unwrap();
        check(
            &plain
                .replace("<hp:t>", "<q:t xmlns:q='http://www.hancom.co.kr/hwpml/2011/paragraph'>")
                .replace("</hp:t>", "</q:t>"),
            section,
        )
        .unwrap();
        assert!(check(&plain, "urn:other").is_err());
        for bad in [
            plain.replace("id='5'", "id='5' mystery='1'"),
            plain.replace(" charPrIDRef='0'", " mystery='1'"),
            plain.replace("<hp:t>", "<hp:t mystery='1'>"),
            plain.replace("<hp:t>", "<hp:t xmlns:hp='urn:other'>"),
            plain.replace("<hp:t>", "<hp:ctrl/><hp:t>"),
            plain.replace("<hp:t>", "<hp:run/><hp:t>"),
            plain.replace("<hp:t>", "text outside t<hp:t>"),
            plain.replace("<hp:t>", "<![CDATA[text outside t]]><hp:t>"),
            plain.replace("<hp:t>", "&amp;<hp:t>"),
            plain.replace("<hp:t>", "<?unknown x?><hp:t>"),
            plain.replace("<hp:t>", "<!--unknown--><hp:t>"),
            plain.replace(" pageBreak='0'", ""),
            plain.replace(" columnBreak='0'", " columnBreak='false'"),
            plain.replace(" merged='0'", " merged='1'"),
            plain.replace("textpos='0'", "unknown='1'"),
        ] {
            assert!(check(&bad, section).is_err(), "{bad}");
        }
    }
}

// 이것을 실패시키는 것: 대상마다 전체 요소·슬롯·범위를 재검색하거나 정렬·전진 커서를 우회.
#[test]
fn batch_plain_source_work_scales_with_paragraphs_and_deletions() {
    let measure = |n: usize| {
        let mut doc = Document::new();
        doc.add_section(Section::with_paragraphs(
            (0..n).map(|_| paragraph("본문")).collect(),
            PageSettings::a4(),
        ));
        let base = crate::HwpxEncoder::encode(
            &doc.validate().unwrap(),
            &crate::style_store_for_preset("default").unwrap(),
            &ImageStore::new(),
        )
        .unwrap();
        let decoded = HwpxDecoder::decode(&base).unwrap();
        let original = xml(&base);
        // Reverse source order makes sorting observable; keep only the section-properties paragraph.
        let indices: Vec<_> = (1..n).rev().collect();
        crate::work::WORK.with(|w| w.set(0));
        delete_source::INDEX_LOOKUPS.with(|c| c.set((0, 0)));
        delete_source::MARKUP_PATH.with(|c| c.set((0, 0)));
        delete_source::check(
            &original,
            SECTION,
            &decoded.source_maps[0],
            0,
            &indices,
            &decoded.document.sections()[0].paragraphs,
        )
        .unwrap();
        assert_eq!(delete_source::INDEX_LOOKUPS.with(|c| c.get()), (n - 1, n - 1));
        let (sort_keys, advances) = delete_source::MARKUP_PATH.with(|c| c.get());
        assert!(sort_keys >= n - 1);
        assert_eq!(advances, n - 1);
        let work = crate::work::WORK.with(|w| w.get());
        // A bad paragraph at either end must still be checked after sorting and cursor movement.
        for index in [1, n - 1] {
            let span = &decoded.source_maps[0].paragraphs[index].outer;
            let mut bad = original.clone();
            bad.insert_str(span.start + "<hp:p".len(), " mystery='1'");
            let mapped = replace(&base, SECTION, &original, &bad);
            let mapped = HwpxDecoder::decode(&mapped).unwrap();
            assert!(delete_source::check(
                &bad,
                SECTION,
                &mapped.source_maps[0],
                0,
                &indices,
                &mapped.document.sections()[0].paragraphs,
            )
            .is_err());
        }
        work
    };
    let small = measure(160);
    let large = measure(320);
    eprintln!("plain source work: 160={small}, 320={large}");
    assert!(small > 0 && large > small && large <= small * 2 + 64);
}

#[path = "preserved_loss_tests.rs"]
mod losses;

// 이것을 실패시키는 것: 생존 줄 캐시 제거 또는 표 높이 0 치환 복원.
#[test]
fn equal_cell_margins_delete_preserves_source_bytes() {
    let base = table_base();
    let original = xml(&base);
    let source = references::source(&original).unwrap();
    let table = source.elements().iter().filter(|e| e.name() == "tbl").nth(1).unwrap().outer();
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let host = &original[decoded.source_maps[0].paragraphs[2].outer.clone()];
    let old = "<hp:cellMargin left='510' right='510' top='141' bottom='141'/>";
    let equal = "<hp:cellMargin left='141' right='141' top='141' bottom='141'/>";
    let mut a = crate::derived_values::tests::inline_six_column_table();
    assert_eq!(a.matches(old).count(), 12);
    a = a.replace(old, equal).replacen(equal, old, 1);
    assert_eq!(a.matches(equal).count(), 11);
    let mut b = crate::derived_values::tests::inline_six_column_table().replace("id='7'", "id='8'");
    for (table, first_id) in [(&mut a, 100), (&mut b, 200)] {
        *table = table
            .replace("<hp:run>칸</hp:run>", "<hp:run charPrIDRef='0'><hp:t>칸</hp:t></hp:run>")
            .replace("</hp:p>", &format!("{CACHE}</hp:p>"));
        for id in first_id..first_id + 12 {
            *table = table.replacen("<hp:p>", &format!("<hp:p id='{id}'>"), 1);
        }
        assert_eq!(table.matches("<hp:p id='").count(), 12);
    }
    let hosts = host.replace(&original[table.clone()], &a)
        + &host.replace(&original[table], &b).replace("id=\"2\"", "id=\"900\"");
    let base = replace(&base, SECTION, host, &hosts);
    let base = extra(
        &extra(&base, "Preview/PrvText.txt", b"old text"),
        "Preview/PrvImage.png",
        b"old image",
    );
    let text_ref = "<ocf:rootfile full-path='Preview/PrvText.txt' media-type='text/plain'/>";
    let image_ref = "<ocf:rootfile full-path='Preview/PrvImage.png' media-type='image/png'/>";
    // 한컴 저장본처럼 텍스트 Preview만 rootfile로 참조하고 이미지 payload는 ZIP에만 둔다.
    let base = replace(
        &base,
        "META-INF/container.xml",
        "</ocf:rootfiles>",
        &format!("{text_ref}</ocf:rootfiles>"),
    );
    let before = RawPackage::read(&base).unwrap();
    let container = before.read_text_entry("META-INF/container.xml").unwrap();
    assert_eq!(container.matches(text_ref).count(), 1);
    assert_eq!(container.matches(image_ref).count(), 0);
    let mut expected_container = container.clone();
    let text_ref_start = container.find(text_ref).unwrap();
    expected_container.replace_range(text_ref_start..text_ref_start + text_ref.len(), "");

    let original = xml(&base);
    let source = references::source(&original).unwrap();
    let elements = source.elements();
    let top: Vec<_> = elements
        .iter()
        .filter(|e| e.name() == "p" && elements[e.parent()].name() == "sec")
        .collect();
    assert_eq!(top.len(), 5);
    assert!(original[top[1].outer()].contains("<hp:t>삭제</hp:t>"));
    let mut expected = original.clone();
    expected.replace_range(top[1].outer(), "");
    let expected_warnings = HwpxDecoder::decode(&base).unwrap().warnings;
    assert!(matches!(
        original_error(&base),
        StructuralEditError::NotRoundTripSafe { .. }
            | StructuralEditError::UncarriedZipEntries { .. }
    ));
    let result = HwpxStructuralEditor::delete_paragraphs_with_codec_diagnostics(&base, &[TARGET])
        .expect("equal and mixed cell margins permit source-preserving delete");
    assert_eq!(xml(&result.value), expected, "complete section splice");
    assert_eq!(result.decode_warnings, expected_warnings);
    assert_eq!(result.encode_warnings.len(), 1);
    assert_eq!(result.encode_warnings[0].code(), "PREVIEW_REMOVED");
    let after = RawPackage::read(&result.value).unwrap();
    assert_eq!(after.read_text_entry("META-INF/container.xml").unwrap(), expected_container);
    let before_paths: std::collections::BTreeSet<_> = before.entry_paths().collect();
    let after_paths: std::collections::BTreeSet<_> = after.entry_paths().collect();
    assert_eq!(
        before_paths.difference(&after_paths).copied().collect::<Vec<_>>(),
        ["Preview/PrvImage.png", "Preview/PrvText.txt"]
    );
    assert!(after_paths.difference(&before_paths).next().is_none());
    let mut changed = Vec::new();
    for path in before_paths.intersection(&after_paths).copied() {
        if ["Contents/section0.xml", "META-INF/container.xml"].contains(&path) {
            assert_ne!(before.read_entry(path).unwrap(), after.read_entry(path).unwrap());
            changed.push(path);
        } else {
            assert_eq!(before.read_entry(path).unwrap(), after.read_entry(path).unwrap(), "{path}");
        }
    }
    assert_eq!(changed, ["Contents/section0.xml", "META-INF/container.xml"]);
}

#[path = "delete_layout_tests.rs"]
mod layout;

use crate::test_support::{direct_header, edit_header};

// 이것을 실패시키는 것: 차단 항상 true, SourceBasis에 true 전달, Preserve에서 header 정규화.
#[test]
fn legacy_header_preserve_delete_keeps_payload_and_survivors() {
    let base = edit_header(&carry_base(), direct_header);
    let mut package = RawPackage::read(&base).unwrap();
    package.replace_text_entry(SECTION, xml(&base).replace("</hp:p>", &format!("{CACHE}</hp:p>")));
    let base = package.write().unwrap();
    let d = HwpxDecoder::decode(&base).unwrap();
    assert!(d.requires_header_normalization());
    assert!(!d.header_blocks_preserving_delete());
    let span = d.source_maps[0].paragraphs[1].outer.clone();
    let original = xml(&base);
    let expected = format!("{}{}", &original[..span.start], &original[span.end..]);
    let package = RawPackage::read(&base).unwrap();
    let result = delete_preserving(&base, &[TARGET], d, package).unwrap();
    assert_eq!(xml(&result.value), expected);
    FINAL_CHANGES.with(|c| assert_eq!(c.borrow().rewritten, [SECTION]));
    assert_eq!(
        RawPackage::read(&result.value).unwrap().read_entry("Contents/header.xml").unwrap(),
        RawPackage::read(&base).unwrap().read_entry("Contents/header.xml").unwrap()
    );
    let after = HwpxDecoder::decode(&result.value).unwrap();
    assert_eq!(
        after.document.sections()[0]
            .paragraphs
            .iter()
            .map(Paragraph::text_content)
            .collect::<Vec<_>>(),
        ["처음", "남음"]
    );
    let tree = crate::test_support::xml::Element::parse(&expected);
    let paragraphs: Vec<_> = tree.children.iter().filter(|e| e.name == "hp:p").collect();
    assert_eq!(paragraphs.iter().map(|p| p.attr("id")).collect::<Vec<_>>(), [Some("0"), Some("2")]);
    for p in paragraphs {
        let line = p.child("hp:linesegarray").child("hp:lineseg");
        assert_eq!(line.attr("vertpos"), Some("99"));
        assert_eq!(line.attr("horzsize"), Some("9000"));
        assert_eq!(line.attr("flags"), Some("393216"));
    }
}

// 이것을 실패시키는 것: 차단 항상 true, SourceBasis true 전달, Preserve에서 header 정규화.
#[test]
fn legacy_header_public_delete_preserves_header_after_carry_failure() {
    let base = edit_header(&carry_base(), direct_header);
    assert!(matches!(original_error(&base), StructuralEditError::UncarriedZipEntries { .. }));
    failures(&[]);
    let expected_warnings = HwpxDecoder::decode(&base).unwrap().warnings;
    let result =
        HwpxStructuralEditor::delete_paragraphs_with_codec_diagnostics(&base, &[TARGET]).unwrap();
    assert!(visits().contains(&"header"));
    assert_eq!(result.decode_warnings, expected_warnings);
    assert_eq!(
        RawPackage::read(&result.value).unwrap().read_entry("Contents/header.xml").unwrap(),
        RawPackage::read(&base).unwrap().read_entry("Contents/header.xml").unwrap()
    );
    FINAL_CHANGES.with(|c| assert_eq!(c.borrow().rewritten, [SECTION]));
    assert_eq!(HwpxStructuralEditor::delete_paragraphs(&base, &[TARGET]).unwrap(), result.value);
}

// 이것을 실패시키는 것: 차단 항상 false 또는 SourceBasis에 false 전달,
// 출력 검증 실패 뒤 기대 payload를 생성하거나 header 검사 전에 admission에 의존.
#[test]
fn legacy_header_preserve_delete_blocks_renumbered_and_invalid_output() {
    for form in ["renumbered", "renumbered-direct", "invalid-output"] {
        let base = if form == "renumbered" {
            carry_base()
        } else {
            edit_header(&carry_base(), direct_header)
        };
        let base = if form == "invalid-output" {
            edit_header(&base, |head| {
                let line = head.ref_list.as_mut().unwrap().para_properties.as_mut().unwrap().items
                    [0]
                .line_spacing
                .as_mut()
                .unwrap();
                line.spacing_type = "FIXED".into();
                line.value = 2001;
                line.unit = "HWPUNIT".into();
            })
        } else {
            let mut package = RawPackage::read(&base).unwrap();
            let header = package.read_text_entry("Contents/header.xml").unwrap();
            assert!(header.contains("<hh:charPr id=\"0\""));
            package.replace_text_entry(
                "Contents/header.xml",
                header.replace("<hh:charPr id=\"0\"", "<hh:charPr id=\"7\""),
            );
            package.write().unwrap()
        };
        let decoded = HwpxDecoder::decode(&base).unwrap();
        assert!(decoded.header_blocks_preserving_delete(), "{form}");
        failures(&[]);
        let error = delete_preserving(&base, &[TARGET], decoded, RawPackage::read(&base).unwrap())
            .unwrap_err();
        assert_eq!(error.reason, PreservingDeleteReason::Header);
        assert_eq!(
            error.error,
            StructuralEditError::Invariant { detail: "header normalization required".into() },
            "{form}"
        );
        assert_eq!(visits(), ["target-preflight", "input-loss", "header"]);
    }
}

// 이것을 실패시키는 것: 기존 normalize bool을 새 삭제 차단 bool로 대체.
#[test]
fn legacy_header_other_consumers_still_normalize() {
    let base = edit_header(&generated(), direct_header);
    let decoded = HwpxDecoder::decode(&base).unwrap();
    assert!(decoded.requires_header_normalization());
    assert!(!decoded.header_blocks_preserving_delete());
    assert!(!crate::layout_edit::unchanged(
        &decoded,
        &decoded.document.clone().validate().unwrap(),
        &decoded.style_store,
        &decoded.image_store
    )
    .unwrap());
    let reindexed =
        delete_admitted(&base, &[TARGET], decoded, RawPackage::read(&base).unwrap()).unwrap().value;
    let inserted = HwpxStructuralEditor::insert_paragraphs(
        &base,
        TARGET,
        InsertPosition::After,
        &["추가".into()],
    )
    .unwrap();
    let original_package = RawPackage::read(&base).unwrap();
    let original_header = original_package.read_entry("Contents/header.xml").unwrap();
    for output in [reindexed, inserted] {
        let package = RawPackage::read(&output).unwrap();
        assert_ne!(package.read_entry("Contents/header.xml").unwrap(), original_header);
        let header = package.read_text_entry("Contents/header.xml").unwrap();
        let tree = crate::test_support::xml::Element::parse(&header);
        for para in tree.descendants("hh:paraPr") {
            assert!(para
                .children
                .iter()
                .all(|e| e.name != "hh:margin" && e.name != "hh:lineSpacing"));
            let sw = para.child("hp:switch");
            assert_eq!(
                sw.child("hp:case").attr("hp:required-namespace"),
                Some("http://www.hancom.co.kr/hwpml/2016/HwpUnitChar")
            );
            assert_eq!(
                sw.child("hp:default").child("hh:lineSpacing").attr("unit"),
                Some("HWPUNIT")
            );
        }
        assert!(!HwpxDecoder::decode(&output).unwrap().requires_header_normalization());
    }
}

// 이것을 실패시키는 것: 직접 꼴 재인코드 또는 무변경 patch의 raw 분기 기록.
// 같은 writer로 만든 입력의 바이트 비교만으로는 ZIP 재작성을 구별하지 못하므로 분기 기록도 검사한다.
#[test]
fn legacy_header_unchanged_patch_preserves_bytes() {
    let base = edit_header(&generated(), direct_header);
    let decoded = HwpxDecoder::decode(&base).unwrap();
    let section = &decoded.document.sections()[0];
    let preservation = crate::HwpxPatcher::export_section_preservation(&base, 0, section).unwrap();
    crate::patch::PRESERVING_BRANCHES.with(|b| b.borrow_mut().clear());
    let patched = crate::HwpxPatcher::patch_section_preserving_with_codec_diagnostics(
        &base,
        0,
        section,
        None,
        Some(&preservation),
    )
    .unwrap();
    assert_eq!(patched.value, base);
    assert_eq!(patched.decode_warnings, decoded.warnings);
    let after = HwpxDecoder::decode(&patched.value).unwrap();
    assert!(after.requires_header_normalization());
    assert!(!after.header_blocks_preserving_delete());
    crate::patch::PRESERVING_BRANCHES.with(|b| assert!(b.borrow().is_empty()));
    assert_eq!(
        RawPackage::read(&patched.value).unwrap().read_entry("Contents/header.xml").unwrap(),
        RawPackage::read(&base).unwrap().read_entry("Contents/header.xml").unwrap()
    );
}

// 이것을 실패시키는 것: 규칙 오류 wrapping, 허용 목록에 SpanCountMismatch 추가.
#[test]
fn preserving_delete_boundary_keeps_only_rule_errors() {
    let rules = [
        StructuralEditError::SectionOutOfRange { section: 4, available: 1 },
        StructuralEditError::ParagraphOutOfRange { section: 0, index: 7, available: 3 },
        StructuralEditError::DuplicateTarget { section: 0, index: 1 },
        StructuralEditError::ReferenceStranded { section: 0, index: 1 },
        StructuralEditError::ProtectedFieldRange {
            section: 0,
            index: 1,
            detail: "protected".into(),
        },
        StructuralEditError::HardBreakLoss { section: 0, index: 1 },
        StructuralEditError::EmptySection { section: 0 },
        StructuralEditError::SectionPropertiesParagraph { section: 0, index: 0 },
    ];
    for error in rules {
        assert_eq!(
            preserving_delete_error(
                marker("compare"),
                PreservingDeleteFailure::new(error.clone(), PreservingDeleteReason::RuleChecks)
            ),
            error
        );
    }
    for error in [
        StructuralEditError::SpanCountMismatch { section: 0, decoded: 3, wire: 2 },
        StructuralEditError::DeltaMismatch { detail: "delta".into() },
        StructuralEditError::Invariant { detail: "source".into() },
        verification_error(crate::HwpxError::InvalidStructure { detail: "result".into() }),
    ] {
        assert_eq!(
            preserving_delete_error(
                marker("compare"),
                PreservingDeleteFailure::new(error, PreservingDeleteReason::Result)
            ),
            StructuralEditError::PreservingDeleteRefused {
                admission: Box::new(marker("compare")),
                reason: PreservingDeleteReason::Result.to_string()
            }
        );
    }
}

// 이것을 실패시키는 것: 요청 수 검사 선행, 모든 범위를 중복보다 먼저 검사.
#[test]
fn preserving_delete_checks_each_target_before_request_count() {
    let base = carry_base();
    let outside = ParagraphLocator { section: 0, index: 99 };
    for (targets, expected) in [
        (
            vec![TARGET, TARGET, outside],
            StructuralEditError::DuplicateTarget { section: 0, index: 1 },
        ),
        (
            vec![outside, TARGET],
            StructuralEditError::ParagraphOutOfRange { section: 0, index: 99, available: 3 },
        ),
        (
            vec![TARGET, ParagraphLocator { section: 0, index: 2 }],
            refused_error(&base, PreservingDeleteReason::RequestCount),
        ),
    ] {
        failures(&["derived-collect"]);
        assert_eq!(HwpxStructuralEditor::delete_paragraphs(&base, &targets).unwrap_err(), expected);
        assert!(!visits().contains(&"derived-collect"));
    }
    failures(&[]);
}

// 이것을 실패시키는 것: 문서 검사를 문단 규칙 뒤로 이동, layout을 secPr 뒤로 이동.
#[test]
fn preserving_delete_prioritizes_document_and_section_limits() {
    let broken = replace(
        &carry_base(),
        SECTION,
        "id=\"1\" paraPrIDRef=\"0\" styleIDRef=\"0\" pageBreak=\"0\"",
        "id=\"1\" paraPrIDRef=\"0\" styleIDRef=\"0\" pageBreak=\"1\"",
    );
    failures(&["derived-collect"]);
    let expected = refused_error(&broken, PreservingDeleteReason::DerivedCollect);
    assert_eq!(HwpxStructuralEditor::delete_paragraphs(&broken, &[TARGET]).unwrap_err(), expected);
    assert!(!visits().contains(&"plain-source"));
    failures(&[]);
    let layout = replace(&carry_base(), SECTION, "colCount=\"1\"", "colCount=\"2\"");
    assert_eq!(
        HwpxStructuralEditor::delete_paragraphs(
            &layout,
            &[ParagraphLocator { section: 0, index: 0 }]
        )
        .unwrap_err(),
        refused_error(&layout, PreservingDeleteReason::SectionLayout { section: 0 })
    );
    assert!(visits().contains(&"derived-collect"));
    assert!(!visits().contains(&"core-validation"));
    failures(&[]);
    let toc = extra(&carry_base(), "Extra/derived.xml", b"<root><toc/></root>");
    failures(&[]);
    assert_eq!(
        HwpxStructuralEditor::delete_paragraphs(&toc, &[TARGET]).unwrap_err(),
        refused_error(&toc, PreservingDeleteReason::DerivedCheck { section: 0, index: 1 })
    );
    assert!(visits().contains(&"derived-check"));
    failures(&[]);
}

// 이것을 실패시키는 것: 규칙 검사 wrapping 또는 일반 갈래의 범위 검사 선행.
#[test]
fn preserving_delete_exposes_rules_and_admitted_delete_keeps_precedence() {
    use hwpforge_core::Control;
    use hwpforge_foundation::FieldType;
    let field = Control::Field {
        field_type: FieldType::ClickHere,
        hint_text: None,
        help_text: None,
        name: Some("field".into()),
        display_text: "value".into(),
    };
    for (controls, expected) in [
        (
            vec![Control::bookmark("mark"), field.clone()],
            StructuralEditError::ReferenceStranded { section: 0, index: 1 },
        ),
        (
            vec![field],
            StructuralEditError::ProtectedFieldRange {
                section: 0,
                index: 1,
                detail: "protected field range: paragraph deletion".into(),
            },
        ),
    ] {
        let mut d = HwpxDecoder::decode(&generated()).unwrap();
        let target = &mut d.document.sections_mut()[0].paragraphs[1];
        target.runs = controls
            .into_iter()
            .map(|control| Run::control(control, CharShapeIndex::new(0)))
            .collect();
        target.page_break = true;
        let base = crate::HwpxEncoder::encode(
            &d.document.validate().unwrap(),
            &d.style_store,
            &d.image_store,
        )
        .unwrap();
        assert!(attempt_admission(&base).unwrap().2.is_none());
        for (base, preserving) in
            [(base.clone(), false), (extra(&base, "Scripts/opaque.bin", b"carry"), true)]
        {
            failures(&[]);
            assert_eq!(
                HwpxStructuralEditor::delete_paragraphs(&base, &[TARGET]).unwrap_err(),
                expected
            );
            assert_eq!(visits().contains(&"derived-collect"), preserving);
        }
    }
    let base = generated();
    let broken = replace(
        &base,
        SECTION,
        "id=\"1\" paraPrIDRef=\"0\" styleIDRef=\"0\" pageBreak=\"0\"",
        "id=\"1\" paraPrIDRef=\"0\" styleIDRef=\"0\" pageBreak=\"1\"",
    );
    assert!(attempt_admission(&broken).unwrap().2.is_none());
    for base in [&broken, &extra(&broken, "Scripts/opaque.bin", b"carry")] {
        assert_eq!(
            HwpxStructuralEditor::delete_paragraphs(base, &[TARGET]).unwrap_err(),
            StructuralEditError::HardBreakLoss { section: 0, index: 1 }
        );
    }
    for targets in [vec![TARGET, ParagraphLocator { section: 99, index: 0 }], vec![TARGET, TARGET]]
    {
        assert_eq!(
            HwpxStructuralEditor::delete_paragraphs(&broken, &targets).unwrap_err(),
            StructuralEditError::HardBreakLoss { section: 0, index: 1 }
        );
    }
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(vec![paragraph("only")], PageSettings::a4()));
    let only = crate::HwpxEncoder::encode(
        &doc.validate().unwrap(),
        &crate::style_store_for_preset("default").unwrap(),
        &ImageStore::new(),
    )
    .unwrap();
    let only = extra(&only, "Scripts/opaque.bin", b"carry");
    assert_eq!(
        HwpxStructuralEditor::delete_paragraphs(
            &only,
            &[ParagraphLocator { section: 0, index: 0 }]
        )
        .unwrap_err(),
        StructuralEditError::EmptySection { section: 0 }
    );
}

// 이것을 실패시키는 것: 바탕쪽 배치 실패를 구역 배치 사유로 합침.
#[test]
fn preserving_delete_reports_master_page_layout_after_collection() {
    use hwpforge_core::section::MasterPage;
    use hwpforge_foundation::ApplyPageType;
    let mut d = HwpxDecoder::decode(&generated()).unwrap();
    d.document.sections_mut()[0].master_pages =
        Some(vec![MasterPage::new(ApplyPageType::Both, vec![paragraph("master")])]);
    let base =
        crate::HwpxEncoder::encode(&d.document.validate().unwrap(), &d.style_store, &d.image_store)
            .unwrap();
    let base = extra(&base, "Scripts/opaque.bin", b"carry");
    let base = replace(
        &base,
        "Contents/masterpage0.xml",
        "<hp:t>master</hp:t>",
        "<hp:ctrl><hp:colPr colCount='2'/></hp:ctrl><hp:t>master</hp:t>",
    );
    failures(&[]);
    assert_eq!(
        HwpxStructuralEditor::delete_paragraphs(&base, &[TARGET]).unwrap_err(),
        refused_error(&base, PreservingDeleteReason::MasterPageLayout)
    );
    assert!(visits().contains(&"derived-collect"));
}

// 이것을 실패시키는 것: 사유 문장 또는 위치 번호 변경.
#[test]
fn preserving_delete_reason_messages_keep_their_scope() {
    // 이것을 실패시키는 것: RuleChecks 또는 RequestCount 사유 문장 변경.
    assert_eq!(
        PreservingDeleteReason::RuleChecks.to_string(),
        "could not complete the deletion rule checks for this request"
    );
    assert_eq!(
        PreservingDeleteReason::RequestCount.to_string(),
        "in this document, paragraphs can only be deleted one per request"
    );
    assert_eq!(PreservingDeleteReason::InputLoss.to_string(), "could not verify the input source and preservation evidence for content the reader could not carry; no paragraph of this document can be deleted this way");
    assert_eq!(PreservingDeleteReason::Header.to_string(), "could not confirm that the document header can stay unchanged; no paragraph of this document can be deleted this way");
    assert_eq!(PreservingDeleteReason::PreviewPlan.to_string(), "could not plan removal of the preview and its links; no paragraph of this document can be deleted this way");
    assert_eq!(PreservingDeleteReason::ParagraphReferences.to_string(), "could not prove that references to paragraph positions stay valid; no paragraph of this document can be deleted this way");
    assert_eq!(PreservingDeleteReason::DerivedCollect.to_string(), "could not verify stored derived values (numbers, page numbers, field results) or original source addresses; no paragraph of this document can be deleted this way");
    assert_eq!(
        PreservingDeleteReason::SectionSource { section: 2 }.to_string(),
        "could not match the source of section 2 with its decoded paragraphs"
    );
    assert_eq!(PreservingDeleteReason::SectionLayout { section: 2 }.to_string(), "could not prove that the remaining line layout caches stay valid under the layout of section 2; no paragraph of this section can be deleted this way");
    assert_eq!(PreservingDeleteReason::MasterPageLayout.to_string(), "could not prove that the remaining line layout caches stay valid under the master page layout; no paragraph of this document can be deleted this way");
    assert_eq!(
        PreservingDeleteReason::CoreValidation { section: 2, index: 7 }.to_string(),
        "could not validate the document structure after deleting paragraph 2:7"
    );
    assert_eq!(
        PreservingDeleteReason::PlainSource { section: 2, index: 7 }.to_string(),
        "paragraph 2:7 could not be proven to be plain text or empty in the source"
    );
    assert_eq!(
        PreservingDeleteReason::DerivedEffects { section: 2, index: 7 }.to_string(),
        "could not prove how deleting paragraph 2:7 affects stored numbering and derived values"
    );
    assert_eq!(PreservingDeleteReason::DerivedCheck { section: 2, index: 7 }.to_string(), "could not verify stored derived values, result-like content or numbering after deleting paragraph 2:7; this may also prevent deleting other paragraphs of the document");
    assert_eq!(PreservingDeleteReason::LossLocation { section: 2, index: 7 }.to_string(), "could not locate, or prove unaffected, the content the reader could not carry when deleting paragraph 2:7; this may also prevent deleting other paragraphs of the document");
    assert_eq!(
        PreservingDeleteReason::DerivedHeading { section: 2, index: 7 }.to_string(),
        "could not prove that paragraph 2:7 carries no heading or list meaning"
    );
    assert_eq!(
        PreservingDeleteReason::Result.to_string(),
        "could not produce or verify the source-preserving result; no output was returned"
    );
}

// 이것을 실패시키는 것: admission 앞에서 중복 요청 거부.
#[test]
fn early_failures_beat_duplicate_requests() {
    let signed = extra(&generated(), "META-INF/signatures.xml", b"<signatures/>");
    for input in [b"broken".to_vec(), signed] {
        let expected = HwpxStructuralEditor::delete_paragraphs(&input, &[TARGET]).unwrap_err();
        assert!(matches!(expected, StructuralEditError::Codec(_)));
        assert_eq!(
            HwpxStructuralEditor::delete_paragraphs(&input, &[TARGET, TARGET]).unwrap_err(),
            expected
        );
    }
}
