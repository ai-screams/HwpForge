//! `ops::stamp::stamp` — applying an approved map, phase two of stamping.
#![cfg(feature = "ops-hwpx")]

#[path = "support/document.rs"]
mod document;
use document::{encode, text_para, two_candidates, unresolved_image_document};
#[path = "support/fixtures.rs"]
mod fixtures;
use fixtures::warning_fixture;
#[path = "support/json.rs"]
mod json;
use hwpforge::core::control::Control;
use hwpforge::core::run::Run;
use hwpforge::core::table::grid::GridCoord;
use hwpforge::core::table::{Table, TableCell, TableRow};
use hwpforge::core::{Document, PageSettings, Paragraph, Section};
use hwpforge::foundation::diagnostics::OpsCode;
use hwpforge::foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};
use hwpforge::hwpx::stamp::{
    parse_stamp_map, CellLabelClaim, CellStampAction, CellStampSpec, StampAction, StampMap,
    StampRequestV2, StampSpec, STAMP_MANIFEST_V2_VERSION, STAMP_MANIFEST_VERSION,
    STAMP_MAP_VERSION,
};
use hwpforge::hwpx::HwpxFiller;
use hwpforge::ops::stamp::{stamp, stamp_plan, StampOptions, StampedManifest};
use hwpforge::ops::OpsError;
use json::sorted_keys as keys;

/// A note whose first paragraph is a heading, for successful editing.
fn heading_note() -> Vec<u8> {
    let mut heading_body = text_para("제목 각주");
    heading_body.heading_level = Some(1);
    let note = Paragraph::with_runs(
        vec![Run::control(Control::footnote(vec![heading_body]), CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(vec![note], PageSettings::a4()));
    encode(doc)
}

/// Approves every candidate of `bytes`, naming each after its marker.
fn approve_all(bytes: &[u8]) -> Vec<StampSpec> {
    stamp_plan(bytes)
        .expect("plan")
        .plan
        .text
        .into_iter()
        .map(|candidate| StampSpec {
            section: candidate.section,
            path: candidate.path,
            span: candidate.span,
            marker: candidate.marker.clone(),
            action: StampAction::Field {
                name: if candidate.marker == "□" { "동의".into() } else { "성명".into() },
                hint: None,
            },
        })
        .collect()
}

#[test]
fn a_legacy_map_stamps_and_reports_the_v1_manifest() {
    let bytes = two_candidates();
    let request = StampMap::Legacy(approve_all(&bytes));

    let out = stamp(&bytes, &request, &StampOptions::default()).expect("stamp");

    let manifest = out.manifest.as_ref().expect("the default returns a manifest");
    assert_eq!(manifest.schema_version(), STAMP_MANIFEST_VERSION);
    assert!(matches!(manifest, StampedManifest::V1(_)), "a legacy map keeps the v1 shape");
    let names: Vec<String> = HwpxFiller::list_fields(&out.bytes)
        .expect("list_fields")
        .into_iter()
        .filter_map(|field| field.name)
        .collect();
    assert_eq!(names, ["성명", "동의"], "the stamped fields are discoverable");
    let stamped_names: Vec<&str> = out.stamped.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(stamped_names, ["성명", "동의"], "spec order, not document order");
    assert!(out.stamped_cells.is_empty(), "a legacy request never carries cell specs");
    assert_eq!(out.ignored, 0);
    assert_eq!(out.skipped_guarded, 0);
    // This clean input has no decode, hint-cleaning or Preview-removal warnings.
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
}

#[test]
fn a_v2_map_stamps_and_reports_the_v2_manifest() {
    let bytes = two_candidates();
    let request = StampMap::V2(StampRequestV2 {
        schema_version: STAMP_MAP_VERSION,
        source_sha256: stamp_plan(&bytes).expect("plan").plan.source_sha256,
        text: approve_all(&bytes),
        cells: Vec::new(),
    });

    let out = stamp(&bytes, &request, &StampOptions::default()).expect("stamp");

    let manifest = out.manifest.as_ref().expect("manifest");
    assert_eq!(manifest.schema_version(), STAMP_MANIFEST_V2_VERSION);
    assert!(matches!(manifest, StampedManifest::V2(_)), "a v2 envelope keeps the v2 shape");
}

/// The caller parses the map, so the whole JSON path has to work end to end.
#[test]
fn a_v2_map_parsed_from_json_stamps_the_same_way() {
    let bytes = two_candidates();
    let json = serde_json::to_string(&serde_json::json!({
        "schema_version": STAMP_MAP_VERSION,
        "source_sha256": stamp_plan(&bytes).expect("plan").plan.source_sha256,
        "text": approve_all(&bytes),
        "cells": [],
    }))
    .expect("serialise map");

    let request = parse_stamp_map(&json).expect("parse");
    let out = stamp(&bytes, &request, &StampOptions::default()).expect("stamp");

    assert_eq!(out.manifest.expect("manifest").schema_version(), STAMP_MANIFEST_V2_VERSION);
}

#[test]
fn a_map_pinned_to_other_bytes_is_refused_before_anything_is_touched() {
    let bytes = two_candidates();
    let request = StampMap::V2(StampRequestV2 {
        schema_version: STAMP_MAP_VERSION,
        source_sha256: "0".repeat(64),
        text: approve_all(&bytes),
        cells: Vec::new(),
    });

    let err = stamp(&bytes, &request, &StampOptions::default()).expect_err("drifted pin");

    assert_eq!(err.code(), OpsCode::StampSourceHashMismatch, "{err}");
    assert!(err.hint().is_some(), "the caller is told to re-plan");
}

#[test]
fn an_unclassified_candidate_blocks_the_whole_stamp() {
    let bytes = two_candidates();

    let err = stamp(&bytes, &StampMap::Legacy(Vec::new()), &StampOptions::default())
        .expect_err("every unguarded candidate must be named or ignored");

    assert_eq!(err.code(), OpsCode::StampCandidateUncovered, "{err}");
}

#[test]
// 이것을 실패시키는 것: 무편집 결과 바이트 변경, manifest 출력 해시 변조 또는 stamped 항목 합성.
fn an_explicit_ignore_covers_a_candidate_without_stamping_it() {
    let bytes = note_package::append_entry(&two_candidates(), "Preview/PrvText.txt", b"preview");
    let specs: Vec<StampSpec> = approve_all(&bytes)
        .into_iter()
        .map(|spec| StampSpec { action: StampAction::Ignore, ..spec })
        .collect();

    let out = stamp(&bytes, &StampMap::Legacy(specs), &StampOptions::default()).expect("stamp");

    assert_eq!(out.bytes, bytes);
    assert!(out.stamped.is_empty());
    let manifest = serde_json::to_value(out.manifest.as_ref().unwrap()).unwrap();
    assert_eq!(manifest["source_sha256"], manifest["output_sha256"]);
    assert!(
        HwpxFiller::list_fields(&out.bytes).expect("list_fields").is_empty(),
        "an ignored candidate creates no field"
    );
}

#[test]
fn turning_the_manifest_off_omits_it_from_the_output_and_the_wire() {
    let bytes = two_candidates();
    let request = StampMap::Legacy(approve_all(&bytes));

    let out =
        stamp(&bytes, &request, &StampOptions::default().with_manifest(false)).expect("stamp");

    assert!(out.manifest.is_none());
    assert!(!out.bytes.is_empty(), "the document is produced either way");
    assert_eq!(out.stamped.len(), 2, "apply-phase fields stay populated without the manifest");
    assert_eq!(
        keys(&serde_json::to_value(out.meta()).expect("serialise")),
        ["ignored", "skipped_guarded", "stamped", "stamped_cells", "warnings"]
    );
}

/// A real regenerating edit refuses meaning lost during final encoding.
#[test]
fn a_semantic_loss_on_re_encode_produces_no_bytes() {
    // 이것을 실패시키는 것: ImageReferenceUnresolved 의미 손상 분류를 false로 변경.
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(vec![text_para("( )")], PageSettings::a4()));
    let input = note_package::splice(
        &unresolved_image_document(doc),
        "<hp:t>( )</hp:t>",
        "<hp:t><![CDATA[( )]]></hp:t>",
    );
    let ignored = stamping::approved_text(&input)
        .into_iter()
        .map(|s| StampSpec { action: StampAction::Ignore, ..s })
        .collect();
    assert_eq!(
        stamp(&input, &StampMap::Legacy(ignored), &Default::default()).unwrap().bytes,
        input
    );
    let err =
        stamp(&input, &StampMap::Legacy(stamping::approved_text(&input)), &StampOptions::default())
            .expect_err("a silent success here would ship a damaged document");

    assert_eq!(err.code(), OpsCode::EncodeSemanticLoss, "{err}");
    assert_eq!(err.code().as_str(), "ENCODE_SEMANTIC_LOSS");
    assert!(err.hint().is_some(), "the caller is told to read the warning list");
    let OpsError::EncodeSemanticLoss { warnings, others } = &err else {
        panic!("a regenerating edit must report the shared envelope, got {err:?}");
    };
    assert!(!warnings.is_empty(), "the envelope names what was lost");
    assert!(
        warnings.iter().all(|w| w.code == "IMAGE_REFERENCE_UNRESOLVED"),
        "the missing image is what this input loses: {warnings:?}"
    );
    assert!(
        others.iter().all(|w| w.code != "IMAGE_REFERENCE_UNRESOLVED"),
        "no semantic loss leaks into the other list: {others:?}"
    );
}

#[test]
fn a_non_document_input_is_a_stamp_codec_failure() {
    // 이것을 실패시키는 것: 해당 입력 decode stage를 Encode로 변경.
    let err = stamp(b"not a zip at all", &StampMap::Legacy(Vec::new()), &StampOptions::default())
        .expect_err("must reject");

    assert_eq!(err.code(), OpsCode::DecodeFailed, "{err}");
}

#[test]
fn meta_carries_exactly_the_documented_keys() {
    let bytes = two_candidates();
    let out = stamp(&bytes, &StampMap::Legacy(approve_all(&bytes)), &StampOptions::default())
        .expect("stamp");

    let value = serde_json::to_value(out.meta()).expect("serialise");
    assert_eq!(
        keys(&value),
        ["ignored", "manifest", "skipped_guarded", "stamped", "stamped_cells", "warnings"]
    );
    assert_eq!(value["manifest"]["schema_version"], STAMP_MANIFEST_VERSION);
    assert_eq!(value["manifest"]["fields"].as_array().expect("fields").len(), 2);
    assert_eq!(value["stamped"].as_array().expect("stamped").len(), 2);
    assert_eq!(value["stamped_cells"], serde_json::json!([]));
    assert_eq!(value["ignored"], 0);
    assert_eq!(value["skipped_guarded"], 0);
    assert_eq!(value["warnings"], serde_json::json!([]));
}

/// Input decode warnings remain distinct from Preview-removal diagnostics.
// 이것을 실패시키는 것: ops stamp가 encode 경고를 버리거나 decode 경고를 중복 전달하거나 결과 이름·Custom payload를 변경.
#[test]
fn decode_warnings_reach_the_stamp_output() {
    let bytes = note_package::append_entry(&warning_fixture(), "Preview/PrvText.txt", b"preview");
    let bytes = note_package::append_entry(&bytes, "Custom/extra.bin", b"keep");
    let request = StampMap::Legacy(approve_all(&bytes));

    let out = stamp(&bytes, &request, &StampOptions::default()).expect("stamp");

    let codes: Vec<String> = out.meta().warnings.into_iter().map(|w| w.code).collect();
    assert_eq!(
        codes,
        ["LAYOUT_CACHE_DROPPED", "PREVIEW_REMOVED"],
        "one input decode, reported once: {codes:?}"
    );
    assert_eq!(out.stamped[0].name, "성명");
    assert_eq!(note_package::part(&out.bytes, "Custom/extra.bin"), "keep");
    assert!(out.manifest.is_some(), "the stamp itself still happened");
}

/// Two unguarded paren blanks plus a checkbox inside a `※`-prefixed
/// instruction paragraph, which downgrades that checkbox to guarded (see
/// `paragraph_guard` in `smithy-hwpx`'s stamp detector).
fn two_unguarded_and_one_guarded() -> Vec<u8> {
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![
            text_para("성명: (   )"),
            text_para("소속: (  )"),
            text_para("※ 해당하는 항목의 □에 표시"),
        ],
        PageSettings::a4(),
    ));
    encode(doc)
}

/// `stamped`, `stamped_cells`, `ignored` and `skipped_guarded` are the
/// apply-phase disposition of every plan candidate, not a projection of the
/// manifest — this covers all four on one request: one candidate named, one
/// explicitly ignored, one guarded candidate left uncovered.
#[test]
fn ignored_and_guarded_candidates_are_both_counted_without_being_stamped() {
    let bytes = two_unguarded_and_one_guarded();
    let plan = stamp_plan(&bytes).expect("plan").plan;
    let unguarded: Vec<_> = plan.text.iter().filter(|c| c.guard.is_none()).collect();
    assert_eq!(unguarded.len(), 2, "{:?}", plan.text);
    assert_eq!(plan.text.len(), 3, "two unguarded plus one guarded checkbox: {:?}", plan.text);

    let named = |c: &hwpforge::hwpx::stamp::StampCandidate, action: StampAction| StampSpec {
        section: c.section,
        path: c.path.clone(),
        span: c.span.clone(),
        marker: c.marker.clone(),
        action,
    };
    let specs = vec![
        named(unguarded[0], StampAction::Field { name: "성명".into(), hint: None }),
        named(unguarded[1], StampAction::Ignore),
    ];

    let out = stamp(&bytes, &StampMap::Legacy(specs), &StampOptions::default()).expect("stamp");

    assert_eq!(out.stamped.len(), 1, "{:?}", out.stamped);
    assert_eq!(out.stamped[0].name, "성명");
    assert!(out.stamped_cells.is_empty(), "no cell specs in this request");
    assert_eq!(out.ignored, 1, "the second unguarded candidate was explicitly ignored");
    assert_eq!(out.skipped_guarded, 1, "the guarded checkbox needed no spec and got none");
}

/// A 1×2 label table (label cell + stampable empty cell) so a v2 request can
/// promote the empty cell to a class-B field.
fn label_form() -> Vec<u8> {
    let width = HwpUnit::new(8000).expect("width");
    let row = TableRow::new(vec![
        TableCell::new(vec![text_para("성명")], width),
        TableCell::new(vec![text_para("")], width),
    ]);
    let mut host = Paragraph::new(ParaShapeIndex::new(0));
    host.add_run(Run::table(Table::new(vec![row]), CharShapeIndex::new(0)));

    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(vec![host], PageSettings::a4()));
    encode(doc)
}

/// A class-B cell stamp lands in `stamped_cells`, not `stamped` — the two
/// lists are kept apart because they carry materially different shapes
/// (`StampedField` vs. `CellStampedField`).
#[test]
fn a_cell_stamp_lands_in_stamped_cells_not_the_text_list() {
    let bytes = label_form();
    let plan = stamp_plan(&bytes).expect("plan");
    assert_eq!(plan.plan.cells.len(), 1, "{:?}", plan.plan.cells);

    let request = StampRequestV2 {
        schema_version: STAMP_MAP_VERSION,
        source_sha256: plan.plan.source_sha256.clone(),
        text: Vec::new(),
        cells: vec![CellStampSpec {
            table: 0,
            at: GridCoord::new(0, 1),
            label: Some(CellLabelClaim { at: GridCoord::new(0, 0), text: "성명".into() }),
            action: CellStampAction::Field { name: "성명".into(), hint: "성명 입력".into() },
        }],
    };

    let out = stamp(&bytes, &StampMap::V2(request), &StampOptions::default()).expect("stamp");

    assert!(out.stamped.is_empty(), "no text specs in this request");
    assert_eq!(out.stamped_cells.len(), 1);
    assert_eq!(out.stamped_cells[0].name, "성명");
    assert_eq!(out.ignored, 0);
    assert_eq!(out.skipped_guarded, 0);
}

// 이것을 실패시키는 것: 제목 note 주입 가드 복원.
#[test]
fn normal_heading_note_edit_preserves_number_title_and_text() {
    let decoded = hwpforge::hwpx::HwpxDecoder::decode(&heading_note()).unwrap();
    let bytes = hwpforge::hwpx::HwpxEncoder::encode(
        &decoded.document.validate().unwrap(),
        &decoded.style_store,
        &decoded.image_store,
    )
    .unwrap();
    let root = note_xml::Element::parse(&note_package::section_xml(&bytes));
    assert_eq!(root.find("hp:footNote").find("hp:p").descendants("hp:autoNum").len(), 1);
    let read = hwpforge::hwpx::HwpxDecoder::decode(&bytes).unwrap();
    let note = read.document.sections()[0].paragraphs[0]
        .runs
        .iter()
        .find_map(|r| r.content.as_control())
        .unwrap();
    let Control::Footnote { paragraphs, .. } = note else { panic!("note") };
    assert_eq!(paragraphs[0].heading_level, Some(1));
    assert_eq!(paragraphs[0].text_content(), "제목 각주");
}
#[path = "../../hwpforge-smithy-hwpx/tests/support/xml.rs"]
mod note_xml;

#[path = "../../hwpforge-smithy-hwpx/tests/support/package.rs"]
mod note_package;

#[path = "support/stamping.rs"]
mod stamping;

// 이것을 실패시키는 것: stamp wrapper 코드 위임·중앙 안내 제거 또는 Display 사유 중복·대상 주소 제거.
#[test]
fn preserving_stamp_refusal_keeps_admission_code() {
    let bytes =
        note_package::splice(&label_form(), "<hp:run charPrIDRef=\"0\"><hp:t/></hp:run>", "");
    let bytes = note_package::append_entry(&bytes, "Custom/extra.bin", b"keep");
    let plan = stamp_plan(&bytes).unwrap().plan;
    let request = StampMap::V2(StampRequestV2 {
        schema_version: 2,
        source_sha256: plan.source_sha256,
        text: vec![],
        cells: vec![CellStampSpec {
            table: 0,
            at: GridCoord::new(0, 1),
            label: None,
            action: CellStampAction::Field { name: "성명".into(), hint: "이름".into() },
        }],
    });
    let err = stamp(&bytes, &request, &Default::default()).unwrap_err();
    assert_eq!(err.code(), OpsCode::InputEntriesNotCarried);
    let message = err.to_string();
    assert_eq!(message.matches("; source-preserving stamping: ").count(), 1);
    assert!(message.contains("Custom/extra.bin"), "{message}");
    assert!(message.contains("table=0 row=0 col=1"), "{message}");
    assert_eq!(err.hint(), Some("원문 보존 스탬핑이 거부됐습니다. 메시지 끝의 사유가 문서·구역 단위라면 후보를 빼도 해결되지 않습니다. 특정 자리에 관한 사유라면 그 후보를 \"ignore\"로 지정하세요."));
}

// 이것을 실패시키는 것: admission 검사를 요청 preflight 앞으로 이동.
#[test]
fn stamp_request_preflight_has_surface_priority() {
    let bytes = note_package::splice(
        &two_candidates(),
        "<hp:t>성명: (   )</hp:t>",
        "<hp:t><![CDATA[성명: (   )]]></hp:t>",
    );
    let bytes = note_package::append_entry(&bytes, "Custom/extra.bin", b"keep");
    let mut specs = approve_all(&bytes);
    for spec in &mut specs {
        spec.action = StampAction::Field { name: "같음".into(), hint: None };
    }
    let err = stamp(&bytes, &StampMap::Legacy(specs), &Default::default()).unwrap_err();
    assert_eq!(err.code(), OpsCode::StampNameDuplicate);
}

// 이것을 실패시키는 것: 출력 검증 오류를 성공 바이트로 반환.
#[test]
fn stamp_output_failure_returns_no_bytes() {
    let bytes = two_candidates();
    let mut specs = approve_all(&bytes);
    specs[0].action = StampAction::Field { name: "bad\0".into(), hint: None };
    let err = stamp(&bytes, &StampMap::Legacy(specs), &Default::default()).unwrap_err();
    assert_eq!(err.code(), OpsCode::StampManifestInvariant, "{err}");
}
