//! Finite note expansion and source occurrence diagnostics.
use hwpforge_core::{Control, Paragraph, RunContent};
use hwpforge_smithy_md::{MdDecoder, MdError, MdWarning};
fn notes(paragraphs: &[Paragraph]) -> Vec<&[Paragraph]> {
    paragraphs
        .iter()
        .flat_map(|p| &p.runs)
        .filter_map(|r| match &r.content {
            RunContent::Control(c) => match c.as_ref() {
                Control::Footnote { paragraphs, .. } | Control::Endnote { paragraphs, .. } => {
                    Some(paragraphs.as_slice())
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}
// 이것을 실패시키는 것: 정의 참조 목록을 본문 큐로 사용하기 또는 문서 전체 방문을 순환으로 취급하기.
#[test]
fn repeated_nested_notes_expand_independently() {
    let md = MdDecoder::decode_with_default(
        "R[^a] S[^a] T[^c]\n\n[^a]: A[^b]\n\n[^b]: B\n\n[^c]: C[^b]\n",
    )
    .unwrap();
    let outer = notes(&md.document.sections()[0].paragraphs);
    assert_eq!(outer.len(), 3);
    assert_eq!(outer.iter().map(|p| p[0].text_content()).collect::<Vec<_>>(), ["A", "A", "C"]);
    for ps in &outer {
        assert_eq!(notes(ps)[0][0].text_content(), "B");
    }
    assert_eq!(
        md.warnings,
        [
            MdWarning::PlacementIncompatible {
                construct: "nested_note",
                path: None,
                range: Some(26..30)
            },
            MdWarning::PlacementIncompatible {
                construct: "nested_note",
                path: None,
                range: Some(48..52)
            },
        ]
    );
    md.document.validate().unwrap();
}
// 이것을 실패시키는 것: 현재 전개 경로의 순환 검사를 삭제하기 또는 E6015를 생산하기.
#[test]
fn note_cycles_use_unsupported_structure() {
    for (input, label) in [
        ("R[^a]\n\n[^a]: A[^a]\n", "a"),
        ("R[^a]\n\n[^a]: A[^b]\n\n[^b]: B[^a]\n", "a"),
        ("R[^A]\n\n[^a]: A[^B]\n\n[^b]: B[^A]\n", "A"),
    ] {
        let err = MdDecoder::decode_with_default(input).unwrap_err();
        assert_eq!(err.code() as u32, 6003);
        assert!(
            matches!(err, MdError::UnsupportedStructure { detail } if detail == format!("cyclic note reference '[^{label}]'"))
        );
    }
}
// 이것을 실패시키는 것: 참조 깊이 검사를 한 단계 늦추기 또는 삭제하기.
#[test]
fn note_reference_depth_is_bounded() {
    for depth in [31, 32, 33] {
        let mut input = "R[^n0]\n\n".to_string();
        for i in 0..depth {
            input.push_str(&format!("[^n{i}]: N{i}"));
            if i + 1 < depth {
                input.push_str(&format!("[^n{}]", i + 1));
            }
            input.push_str("\n\n");
        }
        let result = MdDecoder::decode_with_default(&input);
        if depth == 33 {
            let err = result.unwrap_err();
            assert_eq!(err.code() as u32, 6003);
            assert!(
                matches!(err,MdError::UnsupportedStructure { ref detail } if detail=="note references nested deeper than 32")
            );
        } else {
            result.unwrap().document.validate().unwrap();
        }
    }
}
// 이것을 실패시키는 것: 본문 직접 참조만 사용됨으로 기록하거나, 고아 정의 안 등장만으로 사용됨을 기록하기.
#[test]
fn reachability_decides_orphan_definitions() {
    let result =
        MdDecoder::decode_with_default("R[^a]\n\n[^a]: [^b]\n\n[^b]: <!-- chart -->\n").unwrap();
    let outer = notes(&result.document.sections()[0].paragraphs);
    assert_eq!(outer[0].len(), 1);
    assert_eq!(notes(outer[0])[0].iter().map(Paragraph::text_content).collect::<Vec<_>>(), [""]);
    let err = MdDecoder::decode_with_default("R[^b]\n\n[^a]: A[^b]\n\n[^b]: B\n").unwrap_err();
    assert_eq!(err.code() as u32, 6012);
    assert!(matches!(err,MdError::OrphanNoteDefinition { ref label } if label=="a"));
}
// 이것을 실패시키는 것: 주석 참조 자리를 본문 문단·글자 기본형으로 생성하기 또는 서식 파생을 생략하기.
#[test]
fn leading_nested_references_use_note_styles_and_formats() {
    let md = MdDecoder::decode_with_default("R[^a]\n\n[^a]: **[^b]A**\n\n[^b]: B\n").unwrap();
    let outer = notes(&md.document.sections()[0].paragraphs);
    let p = &outer[0][0];
    assert_eq!((p.style_ref.unwrap().get(), p.para_shape_id.get()), (33, 76));
    assert_eq!(p.runs.len(), 2);
    assert_eq!(p.runs[0].char_shape_id, p.runs[1].char_shape_id);
    let shape = md.style_registry.char_shape(p.runs[0].char_shape_id).unwrap();
    assert!(shape.bold);
    assert_eq!(shape.size.as_i32(), 900);
}
// 이것을 실패시키는 것: 경고를 전개 때 생산하기 또는 본문 원점 없이 참조 범위를 기록하기.
#[test]
fn nested_note_warning_uses_source_occurrence() {
    for (input,range) in [
        ("R[^a] S[^a]\n\n[^a]: A[^b]\n\n[^b]: B\n",20..24),
        ("\u{feff}---\r\ntitle: T\r\n---\r\n\r\nR[^a] S[^a]\r\n\r\n[^a]: A[^b]\r\n\r\n[^b]: B\r\n",47..51),
    ] {
        let md=MdDecoder::decode_with_default(input).unwrap();
        assert_eq!(md.warnings,[MdWarning::PlacementIncompatible { construct:"nested_note",path:None,range:Some(range) }]);
    }
    let md = MdDecoder::decode_with_default("R[^a]\n\n[^a]: A[^b][^b]\n\n[^b]: B\n").unwrap();
    assert_eq!(
        md.warnings,
        [
            MdWarning::PlacementIncompatible {
                construct: "nested_note",
                path: None,
                range: Some(14..18)
            },
            MdWarning::PlacementIncompatible {
                construct: "nested_note",
                path: None,
                range: Some(18..22)
            },
        ]
    );
}
// 이것을 실패시키는 것: 참조 가지마다 누적 전개 비용을 초기화하기.
#[test]
fn note_budget_is_shared_across_references() {
    let started = std::time::Instant::now();
    let input = format!(
        "R[^a] S[^c]\n\n[^a]: A{}\n\n[^c]: C{}\n\n[^b]: {}\n",
        "[^b]".repeat(5),
        "[^b]".repeat(5),
        "x".repeat(900_000)
    );
    let err = MdDecoder::decode_with_default(&input).unwrap_err();
    assert_eq!(err.code() as u32, 6016);
    assert!(matches!(err, MdError::NoteExpansionBudgetExceeded { budget: 8_388_608 }));
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
}
// 이것을 실패시키는 것: 호환 목적의 직접 E6015 값을 E6003으로 재매핑하기.
#[test]
fn legacy_nested_reference_code_remains_available() {
    assert_eq!(MdError::NestedNoteReference { label: "a".into() }.code() as u32, 6015);
}

// 이것을 실패시키는 것: 중첩 배치 경고를 읽기 순서 대신 맨 앞으로 옮기기.
#[test]
fn nested_note_warnings_keep_read_order() {
    let input = "R[^a]\n\n[^a]: A<!-- ordinary -->[^b]<!-- memo: M -->\n\n[^b]: B\n";
    let md = MdDecoder::decode_with_default(input).unwrap();
    assert_eq!(
        md.warnings,
        [
            MdWarning::RepresentationLost {
                kind: "html_comment",
                reason: "comment_discarded",
                paths: vec![],
                range: Some(14..31)
            },
            MdWarning::PlacementIncompatible {
                construct: "nested_note",
                path: None,
                range: Some(31..35)
            },
            MdWarning::ContentLost { kind: "memo" },
        ]
    );
}
