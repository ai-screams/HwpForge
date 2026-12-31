//! end-to-end gate: plan → apply → encode → `fields`/`fill`.
//!
//! Locks the invariant that a stamped document is immediately consumable by
//! the shipped fill delta API (v0.11.1): stamped fields are discoverable via
//! `list_fields`, fillable via `fill`, and a re-plan of the stamped document
//! yields zero candidates.

#[path = "support/document.rs"]
mod document;
use document::text_para;
#[path = "support/encoding.rs"]
mod encoding;
#[path = "support/package.rs"]
mod package;
#[path = "support/xml.rs"]
mod xml;
use encoding::encode;
use std::collections::BTreeMap;

use hwpforge_core::page::PageSettings;
use hwpforge_core::run::Run;
use hwpforge_core::table::{Table, TableCell, TableRow};
use hwpforge_core::{Document, Paragraph, Section};
use hwpforge_foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};
use hwpforge_smithy_hwpx::stamp::{
    apply, plan, HwpxStamper, StampAction, StampSpec, StamperError, STAMP_MANIFEST_VERSION,
};
use hwpforge_smithy_hwpx::style_store::{HwpxCharShape, HwpxParaShape, HwpxStyleStore};
use hwpforge_smithy_hwpx::{HwpxDecoder, HwpxEncoder, HwpxFiller};

// 이것을 실패시키는 것: 원문 보존 대신 입장 재인코드를 먼저 실행.
#[test]
fn stamping_keeps_header_and_auxiliary_payload_for_text_and_empty_cell() {
    use hwpforge_core::table::grid::GridCoord;
    use hwpforge_smithy_hwpx::stamp::{CellStampAction, CellStampSpec, StampRequestV2};
    let width = HwpUnit::new(8000).unwrap();
    let mut host = Paragraph::new(ParaShapeIndex::new(0));
    host.add_run(Run::table(
        Table::new(vec![TableRow::new(vec![
            TableCell::new(vec![text_para("성명")], width),
            TableCell::new(vec![text_para("")], width),
        ])]),
        CharShapeIndex::new(0),
    ));
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![text_para("앞□뒤"), host],
        PageSettings::default(),
    ));
    let base = package::append_entry(&encode(doc), "Custom/extra.bin", b"keep");
    let candidate = HwpxStamper::plan_bytes(&base).unwrap().remove(0);
    let text = vec![StampSpec {
        section: candidate.section,
        path: candidate.path,
        span: candidate.span,
        marker: candidate.marker,
        action: StampAction::Field { name: "A".into(), hint: None },
    }];
    let request = StampRequestV2 {
        schema_version: 2,
        source_sha256: HwpxStamper::plan_bytes_v2(&base).unwrap().source_sha256,
        text,
        cells: vec![CellStampSpec {
            table: 0,
            at: GridCoord::new(0, 1),
            label: None,
            action: CellStampAction::Field { name: "B".into(), hint: "입력".into() },
        }],
    };
    let stamped = HwpxStamper::stamp_v2(&base, &request).unwrap();
    assert_eq!(
        package::part(&stamped.bytes, "Contents/header.xml"),
        package::part(&base, "Contents/header.xml")
    );
    assert_eq!(package::part(&stamped.bytes, "Custom/extra.bin"), "keep");
    let tree = xml::Element::parse(&package::section_xml(&stamped.bytes));
    let fields = tree.descendants("hp:fieldBegin");
    assert_eq!(fields.iter().map(|f| f.attr("name")).collect::<Vec<_>>(), [Some("A"), Some("B")]);
    assert_eq!(tree.descendants("hp:fieldEnd").len(), 2);
    let filled = HwpxFiller::fill(
        &stamped.bytes,
        &BTreeMap::from([("A".into(), "선택".into()), ("B".into(), "홍길동".into())]),
    )
    .unwrap();
    assert_eq!(
        HwpxFiller::list_fields(&filled.bytes)
            .unwrap()
            .iter()
            .map(|f| f.current.as_str())
            .collect::<Vec<_>>(),
        ["선택", "홍길동"]
    );
}

#[test]
fn stamped_document_round_trips_through_fields_and_fill() {
    // Body paren blank + table-cell checkbox — the two dominant class-A
    // shapes from the corpus survey.
    let width = HwpUnit::new(8000).unwrap();
    let row = TableRow::new(vec![TableCell::new(vec![text_para("□ 동의")], width)]);
    let mut host = Paragraph::new(ParaShapeIndex::new(0));
    host.add_run(Run::table(Table::new(vec![row]), CharShapeIndex::new(0)));

    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![text_para("성명: (   )"), host],
        PageSettings::default(),
    ));

    // plan → approve everything with names
    let candidates = plan(&doc);
    assert_eq!(candidates.len(), 2, "expected paren blank + checkbox: {candidates:?}");
    let specs: Vec<StampSpec> = candidates
        .iter()
        .map(|c| StampSpec {
            section: c.section,
            path: c.path.clone(),
            span: c.span.clone(),
            marker: c.marker.clone(),
            action: StampAction::Field {
                name: if c.marker == "□" { "동의".into() } else { "성명".into() },
                hint: None,
            },
        })
        .collect();
    let outcome = apply(&mut doc, &specs).expect("apply");
    assert_eq!(outcome.stamped.len(), 2);

    // encode → the stamped output must be immediately consumable by the
    // shipped fill surface
    let bytes = encode(doc);

    let fields = HwpxFiller::list_fields(&bytes).expect("list_fields");
    let mut names: Vec<(Option<String>, String, bool)> =
        fields.iter().map(|f| (f.name.clone(), f.current.clone(), f.fillable)).collect();
    names.sort();
    assert_eq!(
        names,
        vec![
            (Some("동의".to_string()), "□".to_string(), true),
            (Some("성명".to_string()), "(   )".to_string(), true),
        ],
        "stamped fields must be discoverable, marker-bodied, and fillable"
    );

    // fill both fields through the delta API
    let mut values = BTreeMap::new();
    values.insert("성명".to_string(), "박한국".to_string());
    values.insert("동의".to_string(), "☑".to_string());
    let filled = HwpxFiller::fill(&bytes, &values).expect("fill");
    assert_eq!(filled.filled.len(), 2);

    let after = HwpxFiller::list_fields(&filled.bytes).expect("list_fields after fill");
    let mut currents: Vec<(Option<String>, String)> =
        after.iter().map(|f| (f.name.clone(), f.current.clone())).collect();
    currents.sort();
    assert_eq!(
        currents,
        vec![
            (Some("동의".to_string()), "☑".to_string()),
            (Some("성명".to_string()), "박한국".to_string()),
        ]
    );

    // the stamped (and filled) document has no residual candidates
    let decoded = HwpxDecoder::decode(&filled.bytes).expect("decode");
    assert_eq!(plan(&decoded.document).len(), 0, "no candidates may survive stamping");
}

#[test]
fn stamped_output_decode_encode_is_a_fixed_point() {
    // Stamp-delta gate precondition: the stamped artifact itself
    // must be stable under decode→encode.
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![text_para("이메일:  @ "), text_para("작성일: 년  월  일")],
        PageSettings::default(),
    ));
    let candidates = plan(&doc);
    assert_eq!(candidates.len(), 2);
    let specs: Vec<StampSpec> = candidates
        .iter()
        .enumerate()
        .map(|(i, c)| StampSpec {
            section: c.section,
            path: c.path.clone(),
            span: c.span.clone(),
            marker: c.marker.clone(),
            action: StampAction::Field { name: format!("필드{i}"), hint: None },
        })
        .collect();
    apply(&mut doc, &specs).expect("apply");
    let bytes = encode(doc);

    let d1 = HwpxDecoder::decode(&bytes).expect("d1");
    let mut styles2 = HwpxStyleStore::with_default_fonts("함초롬돋움");
    styles2.push_char_shape(HwpxCharShape::default());
    styles2.push_para_shape(HwpxParaShape::default());
    let e1 = HwpxEncoder::encode(
        &d1.document.clone().validate().expect("validate d1"),
        &d1.style_store,
        &d1.image_store,
    )
    .expect("e1");
    let d2 = HwpxDecoder::decode(&e1).expect("d2");
    assert_eq!(d1.document, d2.document, "stamped output must be a decode/encode fixed point");
    assert_eq!(d1.style_store, d2.style_store);
}

// ── HwpxStamper (bytes-level facade) ────────────────────────────────

#[test]
fn stamper_stamps_bytes_and_builds_manifest() {
    // 이것을 실패시키는 것: 검증 후 원본 header에 주석을 덧붙여 재작성.
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![text_para("성명: (   )")],
        PageSettings::default(),
    ));
    let base = encode(doc);

    let candidates = HwpxStamper::plan_bytes(&base).expect("plan_bytes");
    assert_eq!(candidates.len(), 1);
    let c = &candidates[0];
    let specs = vec![StampSpec {
        section: c.section,
        path: c.path.clone(),
        span: c.span.clone(),
        marker: c.marker.clone(),
        action: StampAction::Field { name: "성명".into(), hint: Some("이름을 입력".into()) },
    }];

    let result = HwpxStamper::stamp(&base, &specs).expect("stamp");
    assert_eq!(result.outcome.stamped.len(), 1);
    // 이것을 실패시키는 것: 검증 후 원본 header에 주석을 덧붙여 재작성.
    assert_eq!(
        package::part(&result.bytes, "Contents/header.xml"),
        package::part(&base, "Contents/header.xml")
    );

    // manifest invariants
    let m = &result.manifest;
    assert_eq!(m.schema_version, STAMP_MANIFEST_VERSION);
    assert_eq!(m.source_sha256.len(), 64);
    assert_eq!(m.output_sha256.len(), 64);
    assert_ne!(m.source_sha256, m.output_sha256);
    assert_eq!(m.fields.len(), 1);
    let mf = &m.fields[0];
    assert_eq!(mf.field.name.as_deref(), Some("성명"));
    assert!(mf.field.fillable);
    let meta = mf.stamp.as_ref().expect("stamped field carries stamp meta");
    assert_eq!(meta.pattern, "builtin:paren_blank");
    assert_eq!(meta.marker, "(   )");
    assert!(meta.source_location.contains("paragraphs[0].runs[0]"));

    // manifest `field` projection == output list_fields (핵심 불변식)
    let fields = HwpxFiller::list_fields(&result.bytes).expect("list_fields");
    assert_eq!(fields.len(), m.fields.len());
    for (a, b) in fields.iter().zip(&m.fields) {
        assert_eq!(a.name, b.field.name);
        assert_eq!(a.current, b.field.current);
        assert_eq!(a.fillable, b.field.fillable);
    }
}

#[test]
fn stamper_preserves_extra_package_entries() {
    // 이것을 실패시키는 것: 재인코드 ZIP carry 검사 삭제.
    use std::io::{Cursor, Write};

    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(vec![text_para("(   )")], PageSettings::default()));
    let base = encode(doc);

    // Append an entry the encoder does not carry.
    let mut archive = zip::ZipArchive::new(Cursor::new(base.clone())).expect("open zip");
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let entry = archive.by_index_raw(i).expect("entry");
        writer.raw_copy_file(entry).expect("copy");
    }
    writer
        .start_file("Custom/extra.bin", zip::write::SimpleFileOptions::default())
        .expect("start extra");
    writer.write_all(b"payload").expect("write extra");
    let tampered = writer.finish().expect("finish").into_inner();

    let candidates = HwpxStamper::plan_bytes(&tampered).expect("plan_bytes");
    let specs = vec![StampSpec {
        section: candidates[0].section,
        path: candidates[0].path.clone(),
        span: candidates[0].span.clone(),
        marker: candidates[0].marker.clone(),
        action: StampAction::Field { name: "슬롯".into(), hint: None },
    }];
    let result = HwpxStamper::stamp(&tampered, &specs).unwrap();
    assert_eq!(package::part(&result.bytes, "Custom/extra.bin"), "payload");
    assert_eq!(
        package::part(&result.bytes, "Contents/header.xml"),
        package::part(&tampered, "Contents/header.xml")
    );
    // 이것을 실패시키는 것: 보존 자격 탈락 뒤 ZIP carry 검사를 삭제.
    let fallback =
        package::splice(&tampered, "<hp:t>(   )</hp:t>", "<hp:t><![CDATA[(   )]]></hp:t>");
    let StamperError::PreservingStampRefused { admission, reason } =
        HwpxStamper::stamp(&fallback, &specs).unwrap_err()
    else {
        panic!("missing combined refusal")
    };
    assert!(reason.contains("cdata"));
    assert!(
        matches!(*admission, StamperError::UncarriedZipEntries { entries } if entries == ["Custom/extra.bin"])
    );
}

// ── 에러 Display 표면 (거부 메시지가 CLI/MCP 힌트의 원천) ────────────

#[test]
fn stamp_error_display_names_the_rejection() {
    use hwpforge_smithy_hwpx::stamp::StampError;
    let cases: Vec<(StampError, &str)> = vec![
        (StampError::UnknownSpec { section: 0, path: "p".into(), span: 1..2 }, "no live candidate"),
        (
            StampError::MarkerMismatch {
                path: "p".into(),
                expected: "(a)".into(),
                found: "(b)".into(),
            },
            "marker mismatch",
        ),
        (StampError::DuplicateSpec { path: "p".into(), span: 1..2 }, "duplicate specs"),
        (StampError::DuplicateName { name: "n".into() }, "duplicate field name"),
        (StampError::NameCollision { name: "n".into() }, "already exists"),
        (
            StampError::UncoveredCandidate {
                section: 0,
                path: "p".into(),
                span: 1..2,
                marker: "□".into(),
            },
            "has no",
        ),
        (StampError::EmptyName, "must not be empty"),
    ];
    for (err, needle) in cases {
        let msg = err.to_string();
        assert!(msg.contains(needle), "{msg:?} must contain {needle:?}");
    }
}

#[test]
fn stamper_error_display_names_the_rejection() {
    // 이것을 실패시키는 것: StamperError::Codec Display의 codec failure 접두 삭제.
    use hwpforge_smithy_hwpx::stamp::{StampError, StamperError};
    let cases: Vec<(StamperError, &str)> = vec![
        (
            StamperError::Codec(hwpforge_smithy_hwpx::CodecFailure {
                stage: hwpforge_smithy_hwpx::CodecStage::Encode,
                code: hwpforge_smithy_hwpx::HwpxErrorCode::Zip,
                detail: "boom".into(),
            }),
            "codec failure",
        ),
        (
            StamperError::NotRoundTripSafe {
                component: "document".into(),
                diff_path: "$.x".into(),
            },
            "not round-trip-safe",
        ),
        (StamperError::UncarriedZipEntries { entries: vec!["Custom/x.bin".into()] }, "not carried"),
        (StamperError::Stamp(StampError::EmptyName), "stamp preflight"),
        (StamperError::ManifestInvariant { detail: "dup".into() }, "manifest invariant"),
    ];
    for (err, needle) in cases {
        let msg = err.to_string();
        assert!(msg.contains(needle), "{msg:?} must contain {needle:?}");
    }
}

// ── class-B cell stamping E2E ──────────────────────────────

#[test]
fn stamp_v2_cells_end_to_end() {
    // 이것을 실패시키는 것: 검증 후 원본 header에 주석을 덧붙여 재작성.
    use hwpforge_core::table::grid::GridCoord;
    use hwpforge_smithy_hwpx::stamp::{
        plan_cells, CellLabelClaim, CellStampAction, CellStampSpec, StampOriginV2, StampRequestV2,
        STAMP_MANIFEST_V2_VERSION,
    };

    // 양식 표: 성명|빈칸 · 주소|U+3000 패딩(2문단) + 본문 class-A 괄호빈칸.
    let width = HwpUnit::new(8000).unwrap();
    let padded = TableCell::new(vec![text_para("\u{3000}"), text_para("")], width);
    let table = Table::new(vec![
        TableRow::new(vec![
            TableCell::new(vec![text_para("성명")], width),
            TableCell::new(vec![text_para("")], width),
        ]),
        TableRow::new(vec![TableCell::new(vec![text_para("주소")], width), padded]),
    ]);
    let mut host = Paragraph::new(ParaShapeIndex::new(0));
    host.add_run(Run::table(table, CharShapeIndex::new(0)));

    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![text_para("연락처: (   )"), host],
        PageSettings::default(),
    ));

    // 탐지 확인: class-B 후보 2 (성명·주소 좌라벨)
    let cell_plan = plan_cells(&doc);
    assert_eq!(cell_plan.candidates.len(), 2, "{cell_plan:?}");
    assert!(cell_plan.skipped_tables.is_empty());
    let text_candidates = plan(&doc);
    assert_eq!(text_candidates.len(), 1);

    let bytes = encode(doc);

    // source-hash 핀: 오답 sha 는 거부되고, 에러가 실제 해시를 알려준다.
    let bad = StampRequestV2 {
        schema_version: 2,
        source_sha256: "0".repeat(64),
        text: vec![],
        cells: vec![],
    };
    let sha = match HwpxStamper::stamp_v2(&bytes, &bad) {
        Err(StamperError::SourceHashMismatch { actual, .. }) => actual,
        other => panic!("expected SourceHashMismatch, got {other:?}"),
    };

    let c = &text_candidates[0];
    let request = StampRequestV2 {
        schema_version: 2,
        source_sha256: sha,
        text: vec![StampSpec {
            section: c.section,
            path: c.path.clone(),
            span: c.span.clone(),
            marker: c.marker.clone(),
            action: StampAction::Field { name: "연락처".into(), hint: None },
        }],
        cells: vec![
            CellStampSpec {
                table: 0,
                at: GridCoord::new(0, 1),
                label: Some(CellLabelClaim { at: GridCoord::new(0, 0), text: "성명".into() }),
                action: CellStampAction::Field {
                    name: "성명".into(), hint: "성명 입력".into()
                },
            },
            CellStampSpec {
                table: 0,
                at: GridCoord::new(1, 1),
                label: None, // explicit coverage of the 주소 candidate
                action: CellStampAction::Field {
                    name: "주소".into(), hint: "주소 입력".into()
                },
            },
        ],
    };
    let result = HwpxStamper::stamp_v2(&bytes, &request).expect("stamp_v2");
    // 이것을 실패시키는 것: 검증 후 원본 header에 주석을 덧붙여 재작성.
    assert_eq!(
        package::part(&result.bytes, "Contents/header.xml"),
        package::part(&bytes, "Contents/header.xml")
    );

    // outcome + delta records
    assert_eq!(result.outcome.text.stamped.len(), 1);
    assert_eq!(result.outcome.cells.stamped.len(), 2);
    assert_eq!(result.outcome.cells.stamped[0].original_text, "");
    assert_eq!(result.outcome.cells.stamped[1].original_text, "\u{3000}");

    // v2 manifest: 태그드 origin
    assert_eq!(result.manifest.schema_version, STAMP_MANIFEST_V2_VERSION);
    let origins: Vec<(&str, bool)> = result
        .manifest
        .fields
        .iter()
        .map(|f| match &f.stamp {
            Some(StampOriginV2::Text { .. }) => ("text", f.field.fillable),
            Some(StampOriginV2::Cell { .. }) => ("cell", f.field.fillable),
            None => ("none", f.field.fillable),
        })
        .collect();
    assert_eq!(origins.iter().filter(|(o, _)| *o == "text").count(), 1);
    assert_eq!(origins.iter().filter(|(o, _)| *o == "cell").count(), 2);
    assert!(origins.iter().all(|(_, fillable)| *fillable));
    let cell_origin = result
        .manifest
        .fields
        .iter()
        .find_map(|f| match &f.stamp {
            Some(StampOriginV2::Cell { table, at, label: Some(claim) }) => {
                Some((*table, *at, claim.text.clone()))
            }
            _ => None,
        })
        .expect("labeled cell origin");
    assert_eq!(cell_origin, (0, GridCoord::new(0, 1), "성명".to_string()));

    // 산출물은 배포된 fill 표면으로 즉시 소비 가능
    let fields = HwpxFiller::list_fields(&result.bytes).expect("list_fields");
    assert_eq!(fields.len(), 3);
    let mut values = BTreeMap::new();
    values.insert("성명".to_string(), "홍길동".to_string());
    let filled = HwpxFiller::fill(&result.bytes, &values).expect("fill");
    let refetched = HwpxFiller::list_fields(&filled.bytes).expect("re-list");
    let name_field = refetched.iter().find(|f| f.name.as_deref() == Some("성명")).unwrap();
    assert_eq!(name_field.current, "홍길동");

    // 기하 보존: 패딩 문단이 살아있고 첫 문단만 field 로 교체됨
    let d = HwpxDecoder::decode(&result.bytes).expect("decode output");
    let out_plan = plan_cells(&d.document);
    assert!(out_plan.candidates.is_empty(), "stamped cells must not re-plan");
    let section = &d.document.sections()[0];
    let hwpforge_core::run::RunContent::Table(t) = &section.paragraphs[1].runs[0].content else {
        panic!("expected table");
    };
    let padded_cell = &t.rows[1].cells[1];
    assert_eq!(padded_cell.paragraphs.len(), 2, "padding paragraph must survive");
}
