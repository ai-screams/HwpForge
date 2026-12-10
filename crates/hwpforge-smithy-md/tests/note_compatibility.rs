//! Public contracts for plain note text and definition boundaries.
use hwpforge_core::{Control, Paragraph, Run, RunContent, StyleLookup};
use hwpforge_foundation::CharShapeIndex;
use hwpforge_smithy_md::{MdDecoder, MdEncoder, MdError, MdWarning};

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
#[path = "support/document.rs"]
mod document;
fn para(s: &str) -> Paragraph {
    document::para(vec![document::text(s)])
}
struct Plain;
impl StyleLookup for Plain {}
fn encode_note(texts: &[String]) -> hwpforge_smithy_md::MdOutput {
    let note = Control::footnote(texts.iter().map(|s| para(s)).collect());
    let doc = document::doc(vec![document::text("R"), Run::control(note, CharShapeIndex::new(0))])
        .validate()
        .unwrap();
    MdEncoder::encode_styled(&doc, &Plain)
}

// 이것을 실패시키는 것: 정의 인라인 코드의 백틱 덧붙이기 삭제, 정의 글자 기본형을 본문으로 선택.
#[test]
fn plain_note_runs_keep_existing_shapes() {
    let md = MdDecoder::decode_with_default(
        "R[^a] S[^E1]\n\n[^a]: A **B** *C* ~~D~~ `E`\n    F  \n    G\n\n    H\n\n[^e1]: I\n",
    )
    .unwrap();
    let ps = &md.document.sections()[0].paragraphs;
    assert_eq!(ps[0].text_content(), "R S");
    let ns = notes(ps);
    assert_eq!(ns.len(), 2);
    assert_eq!(
        ns[0].iter().map(Paragraph::text_content).collect::<Vec<_>>(),
        ["A B C D `E` F\nG", "H"]
    );
    assert_eq!(ns[1][0].text_content(), "I");
    assert_eq!(
        ns[0]
            .iter()
            .map(|p| (p.style_ref.unwrap().get(), p.para_shape_id.get()))
            .collect::<Vec<_>>(),
        [(33, 76), (33, 76)]
    );
    assert_eq!(ns[1][0].style_ref.unwrap().get(), 34);
    assert_eq!(
        ns[0][0].runs.iter().map(|r| r.char_shape_id.get()).collect::<Vec<_>>(),
        [12, 13, 12, 14, 12, 15, 12]
    );
    assert!(md.warnings.is_empty());
}

// 이것을 실패시키는 것: 본문 URL 손실 경고의 범위를 원문 대신 빈 범위로 기록.
#[test]
fn body_warning_ranges_and_list_start_stay_literal() {
    let md = MdDecoder::decode_with_default(
        "본문 **굵게** *기울임* ~~취소~~ [거부](javascript:bad)\n\n3. 셋\n\n   이어\n",
    )
    .unwrap();
    assert_eq!(
        md.document.sections()[0]
            .paragraphs
            .iter()
            .map(Paragraph::text_content)
            .collect::<Vec<_>>(),
        ["본문 굵게 기울임 취소 거부", "셋", "이어"]
    );
    assert_eq!(
        md.warnings,
        [
            MdWarning::RepresentationLost {
                kind: "hyperlink",
                reason: "url_not_allowed",
                paths: vec![],
                range: Some(41..65)
            },
            MdWarning::ListStartNormalized { requested: 3, used: 1 }
        ]
    );
}

// 이것을 실패시키는 것: 정의 차트 생략 기록 삭제, 생략 뒤 기존 빈 문단을 하나로 합치기.
#[test]
fn discarded_notes_keep_existing_empty_paragraphs() {
    let md = MdDecoder::decode_with_default(
        "R[^a]\n\n[^a]: <!-- chart -->\n\n    <u></u>\n\n    <strong></strong>\n",
    )
    .unwrap();
    let ns = notes(&md.document.sections()[0].paragraphs);
    assert_eq!(ns[0].iter().map(Paragraph::text_content).collect::<Vec<_>>(), ["", ""]);
    assert_eq!(ns[0].iter().map(|p| p.runs.len()).collect::<Vec<_>>(), [1, 1]);
    assert_eq!(md.warnings, [MdWarning::ContentLost { kind: "chart" }]);
}

// 이것을 실패시키는 것: 최상위에서 한 번도 참조하지 않은 정의의 고아 검사 삭제.
#[test]
fn indented_definition_declaration_keeps_parser_boundaries() {
    let err = MdDecoder::decode_with_default("R[^a]\n\n[^a]: A\n    [^b]: B\n").unwrap_err();
    assert!(matches!(err, MdError::OrphanNoteDefinition { ref label } if label == "b"));
    assert_eq!(err.code() as u32, 6012);
}

// 이것을 실패시키는 것: 정의 안 참조의 기존 오류를 UnsupportedStructure로 바꾸기.
#[test]
fn reference_chains_keep_the_existing_error_until_expansion() {
    for depth in [31, 32] {
        let mut input = "R[^n0]\n\n".to_string();
        for i in 0..depth {
            input.push_str(&format!("[^n{i}]: N{i}"));
            if i + 1 < depth {
                input.push_str(&format!("[^n{}]", i + 1));
            }
            input.push_str("\n\n");
        }
        let err = MdDecoder::decode_with_default(&input).unwrap_err();
        assert_eq!(err.code() as u32, 6015);
        assert!(matches!(err, MdError::NestedNoteReference { ref label } if label == "n1"));
        let mut p = para("END");
        for _ in 0..depth {
            p = document::para(vec![Run::control(
                Control::footnote(vec![p]),
                CharShapeIndex::new(0),
            )]);
        }
        assert!(document::doc(p.runs.clone()).validate().is_ok());
    }
}

fn punctuation_texts() -> Vec<String> {
    let punctuation: Vec<_> =
        (b'!'..=b'~').filter(u8::is_ascii_punctuation).map(char::from).collect();
    let mut texts: Vec<String> = [
        "A\n---",
        "A\n===",
        "```\nA\n```",
        "~~~\nA\n~~~",
        "    A",
        "        A",
        "| A |\n| --- |",
        "[^x]: A",
        "<table><tr><td>A</td></tr></table>",
        "<div>A</div>",
        "- A",
        "* A",
        "+ A",
        "1. A",
        "2) A",
        "# A",
        "> A",
    ]
    .map(str::to_string)
    .to_vec();
    texts.extend(punctuation.iter().map(|p| format!("{p} A")));
    for p in &punctuation {
        for q in &punctuation {
            texts.push(format!("{p}{q} A"));
        }
    }
    texts.extend(punctuation.iter().map(|p| format!("{p}{p}{p} A")));
    texts.extend(punctuation.iter().map(|p| format!("1{p} A")));
    let mut seen = std::collections::HashSet::new();
    texts.retain(|t| seen.insert(t.clone()));
    texts
}
fn folded(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

// 이것을 실패시키는 것: 정의 블록의 최종 구조 검사 건너뛰기.
#[test]
fn note_punctuation_keeps_observed_text_and_structure() {
    let mut errors = Vec::new();
    let mut index = 0;
    for text in punctuation_texts() {
        for spaces in [0, 1, 4, 8] {
            let line = format!("{}{text}", " ".repeat(spaces));
            for texts in [
                vec![line.clone()],
                vec!["BEFORE".into(), line.clone()],
                vec![format!("BEFORE\n{line}")],
            ] {
                let styled = encode_note(&texts);
                match MdDecoder::decode_with_default(&styled.markdown) {
                    Err(e) => {
                        assert_eq!(e.code() as u32, 6003);
                        errors.push(index);
                    }
                    Ok(md) => {
                        let ns = notes(&md.document.sections()[0].paragraphs);
                        assert_eq!(ns.len(), 1, "{texts:?}");
                        assert!(ns[0].iter().all(|p| p.heading_level.is_none()
                            && p.runs.iter().all(|r| matches!(r.content, RunContent::Text(_)))));
                        let expected: Vec<_> = texts.iter().map(|s| folded(s)).collect();
                        assert_eq!(
                            ns[0].iter().map(|p| folded(&p.text_content())).collect::<Vec<_>>(),
                            expected,
                            "{index}: {texts:?}"
                        );
                    }
                }
                index += 1;
            }
        }
    }
    assert_eq!(index, 13_572);
    assert!(errors.is_empty(), "{errors:?}");
}

// 이것을 실패시키는 것: 정의 평문 대체의 문단 목록을 공백으로 합치기, 대체 경고 등록 삭제.
#[test]
fn structural_note_text_falls_back_once_with_paragraphs() {
    let styled = encode_note(&["BEFORE".into(), "A\n---".into()]);
    assert_eq!(styled.markdown, "R[^1]\n\n[^1]: BEFORE\n\n    A \\-\\-\\-");
    assert_eq!(styled.warnings, [MdWarning::MarkupWrittenAsText { section: 0, paragraph: 0 }]);
    let md = MdDecoder::decode_with_default(&styled.markdown).unwrap();
    let ns = notes(&md.document.sections()[0].paragraphs);
    assert_eq!(ns[0].iter().map(Paragraph::text_content).collect::<Vec<_>>(), ["BEFORE", "A ---"]);
}

// 이것을 실패시키는 것: 들여쓴 코드처럼 생긴 글 문단의 최종 구조 검사를 생략하기.
#[test]
fn indented_note_text_reads_back_without_code_blocks() {
    for (raw, expected) in [
        ("- x\n\n\t    [r]: /u", "- x  \t    [r]: /u"),
        ("- x\n\n\t    [^r]: y", "- x  \t    [^r]: y"),
        ("- x\n\n\t    [r]\n]: /u", "- x  \t    [r] ]: /u"),
        ("- x\n\n\t    [^r]\n]: y", "- x  \t    [^r] ]: y"),
        ("- x\n\n\t    [r]", "- x  \t    [r]"),
        ("- x\n\n\t    [", "- x  \t    ["),
    ] {
        let written = encode_note(&[raw.into()]);
        assert_eq!(written.warnings, [MdWarning::MarkupWrittenAsText { section: 0, paragraph: 0 }]);
        let decoded = MdDecoder::decode_with_default(&written.markdown).unwrap();
        let ps = &decoded.document.sections()[0].paragraphs;
        assert_eq!(ps.len(), 1);
        let ns = notes(ps);
        assert_eq!(ns.len(), 1);
        assert_eq!(ns[0].len(), 1);
        assert_eq!(ns[0][0].text_content(), expected);
        assert!(ns[0][0].runs.iter().all(|r| matches!(r.content, RunContent::Text(_))));
        assert!(ns[0][0].heading_level.is_none());
        assert!(decoded.warnings.is_empty());
    }
}
