//! Public decoding results across note definition boundaries.
use hwpforge_core::{control::Control, paragraph::Paragraph, run::RunContent};
use hwpforge_foundation::{CharShapeIndex, UnderlineType};
use hwpforge_smithy_md::{collect_asset_plan, MdDecoder};

fn yaml<T: serde::Serialize>(value: &T) -> String {
    let mut bytes = Vec::new();
    serde_yaml::with::singleton_map_recursive::serialize(
        value,
        &mut serde_yaml::Serializer::new(&mut bytes),
    )
    .unwrap();
    String::from_utf8(bytes).unwrap()
}

struct RegistryExpectation {
    counts: (usize, usize, usize),
    // 문단과 run의 ID는 문서 순서이며, 주석과 표는 참조 위치에서 순회한다.
    paragraphs: &'static [(Option<usize>, usize, &'static [usize])],
    // 기본 글자 모양 ID와 추가 글자 모양의 굵게·기울임·밑줄 값.
    derived: &'static [(usize, bool, bool, bool)],
}

fn paragraph_ids(paragraphs: &[Paragraph]) -> Vec<(Option<usize>, usize, Vec<usize>)> {
    let mut ids = Vec::new();
    for paragraph in paragraphs {
        ids.push((
            paragraph.style_ref.map(|id| id.get()),
            paragraph.para_shape_id.get(),
            paragraph.runs.iter().map(|run| run.char_shape_id.get()).collect(),
        ));
        for run in &paragraph.runs {
            match &run.content {
                RunContent::Control(control) => match control.as_ref() {
                    Control::Footnote { paragraphs, .. } | Control::Endnote { paragraphs, .. } => {
                        ids.extend(paragraph_ids(paragraphs));
                    }
                    _ => {}
                },
                RunContent::Table(table) => {
                    for row in &table.rows {
                        for cell in &row.cells {
                            ids.extend(paragraph_ids(&cell.paragraphs));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    ids
}

fn check(input: &str, expected: &str, registry: Option<RegistryExpectation>) {
    match MdDecoder::decode_with_default(input) {
        Ok(decoded) => {
            let document = format!(
                "성공\n{}{:?}\n{}{}",
                yaml(&decoded.document),
                decoded.warnings,
                decoded.warnings.iter().map(|w| format!("{w}\n")).collect::<String>(),
                yaml(&collect_asset_plan(&decoded.document))
            );
            let summary = registry.unwrap();
            let actual = &decoded.style_registry;
            assert_eq!(
                (actual.style_count(), actual.char_shape_count(), actual.para_shape_count()),
                summary.counts
            );
            let ids: Vec<_> = decoded
                .document
                .sections()
                .iter()
                .flat_map(|section| paragraph_ids(&section.paragraphs))
                .collect();
            assert_eq!(
                ids.iter()
                    .map(|(style, para, runs)| (*style, *para, runs.as_slice()))
                    .collect::<Vec<_>>(),
                summary.paragraphs
            );
            // 정의와 무관한 등록 값은 같은 기본 본문의 registry와 같다.
            let body = MdDecoder::decode_with_default("본문").unwrap().style_registry;
            let mut prefix = actual.clone();
            prefix.char_shapes.truncate(body.char_shape_count());
            assert_eq!(prefix, body);
            let derived: Vec<_> = summary
                .derived
                .iter()
                .map(|&(base, bold, italic, underline)| {
                    let mut shape = body.char_shape(CharShapeIndex::new(base)).unwrap().clone();
                    shape.bold = bold;
                    shape.italic = italic;
                    shape.underline_type =
                        if underline { UnderlineType::Bottom } else { UnderlineType::None };
                    shape
                })
                .collect();
            assert_eq!(&actual.char_shapes[body.char_shape_count()..], derived);
            assert_eq!(document, expected);
        }
        Err(error) => {
            assert_eq!(
                format!("{error:?}\n{}\n{error}\n위치 필드: 없음\n", error.code()),
                expected
            );
            assert!(registry.is_none());
        }
    }
}

// 이것을 실패시키는 것: 정의 종료 때 본문의 보류 목록 항목을 버리기.
#[test]
fn list_definition() {
    check(
        "- 앞[^a]\n\n  [^a]: 주석\n\n  뒤\n\n밖\n",
        include_str!("fixtures/decoder_context/list_definition.txt"),
        Some(RegistryExpectation {
            counts: (35, 13, 77),
            paragraphs: &[
                (Some(6), 6, &[6, 6]),
                (Some(33), 76, &[12]),
                (Some(12), 55, &[6]),
                (Some(0), 0, &[0]),
            ],
            derived: &[],
        }),
    );
}

// 이것을 실패시키는 것: 정의 종료 때 본문의 인용 깊이를 버리기.
#[test]
fn quote_definition() {
    check(
        "> 앞[^a]\n>\n> [^a]: 주석\n>\n> 뒤\n\n밖\n",
        include_str!("fixtures/decoder_context/quote_definition.txt"),
        Some(RegistryExpectation {
            counts: (35, 13, 77),
            paragraphs: &[
                (Some(5), 5, &[5, 5]),
                (Some(33), 76, &[12]),
                (Some(5), 5, &[5]),
                (Some(0), 0, &[0]),
            ],
            derived: &[],
        }),
    );
}

// 이것을 실패시키는 것: 정의의 굵게 시작 이벤트를 무시하기.
#[test]
fn formatted_definition() {
    check(
        "앞[^a]\n\n[^a]: **주석**\n\n뒤\n",
        include_str!("fixtures/decoder_context/formatted_definition.txt"),
        Some(RegistryExpectation {
            counts: (35, 14, 77),
            paragraphs: &[(Some(0), 0, &[0, 0]), (Some(33), 76, &[13]), (Some(0), 0, &[0])],
            derived: &[(12, true, false, false)],
        }),
    );
}

// 이것을 실패시키는 것: Markdown 참조 등록 호출 한 줄 삭제.
#[test]
fn gfm_reference() {
    check(
        "| 앞[^a] 뒤 |\n| --- |\n\n[^a]: 주석\n\n밖\n",
        include_str!("fixtures/decoder_context/gfm_reference.txt"),
        Some(RegistryExpectation {
            counts: (35, 13, 77),
            paragraphs: &[
                (Some(0), 0, &[0]),
                (Some(0), 0, &[0, 0, 0]),
                (Some(33), 76, &[12]),
                (Some(0), 0, &[0]),
            ],
            derived: &[],
        }),
    );
}

// 이것을 실패시키는 것: HTML 칸 참조 등록 호출 한 줄 삭제.
#[test]
fn html_reference() {
    check(
        "<table><tbody><tr><td>앞[^a] 뒤</td></tr></tbody></table>\n\n[^a]: 주석\n\n밖\n",
        include_str!("fixtures/decoder_context/html_reference.txt"),
        Some(RegistryExpectation {
            counts: (35, 13, 77),
            paragraphs: &[
                (Some(0), 0, &[0]),
                (Some(0), 0, &[0, 0, 0]),
                (Some(33), 76, &[12]),
                (Some(0), 0, &[0]),
            ],
            derived: &[],
        }),
    );
}

// 이것을 실패시키는 것: 정의 뒤 링크를 닫을 때 보류 링크를 버리기.
#[test]
fn link_reference() {
    check("[앞[^a] 뒤](https://example.invalid/)\n\n[^a]: 주석\n\n[밖](https://example.invalid/after)\n", include_str!("fixtures/decoder_context/link_reference.txt"), Some(RegistryExpectation { counts: (35, 13, 77), paragraphs: &[(Some(0), 0, &[0, 0, 0]), (Some(33), 76, &[12]), (Some(0), 0, &[0])], derived: &[] }));
}

// 이것을 실패시키는 것: 본문의 Markdown 굵게 시작 이벤트를 무시하기.
#[test]
fn markdown_reference() {
    check(
        "**앞[^a] 뒤**\n\n[^a]: 주석\n\n밖\n",
        include_str!("fixtures/decoder_context/markdown_reference.txt"),
        Some(RegistryExpectation {
            counts: (35, 14, 77),
            paragraphs: &[(Some(0), 0, &[13, 13, 13]), (Some(33), 76, &[12]), (Some(0), 0, &[0])],
            derived: &[(0, true, false, false)],
        }),
    );
}

// 이것을 실패시키는 것: 본문의 밑줄 태그를 굵게로 적용하기.
#[test]
fn html_format_reference() {
    check(
        "<u>앞[^a] 뒤</u>\n\n[^a]: 주석\n\n밖\n",
        include_str!("fixtures/decoder_context/html_format_reference.txt"),
        Some(RegistryExpectation {
            counts: (35, 14, 77),
            paragraphs: &[(Some(0), 0, &[13, 13, 13]), (Some(33), 76, &[12]), (Some(0), 0, &[0])],
            derived: &[(0, false, false, true)],
        }),
    );
}

// 이것을 실패시키는 것: 열린 HTML 태그 종료 검사를 건너뛰기.
#[test]
fn loose_open_html() {
    check(
        "- <u>앞[^a]\n\n  [^a]: 주석</u>\n\n  뒤\n",
        include_str!("fixtures/decoder_context/loose_open_html.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 정의가 참조보다 먼저 나오면 정의 등록을 생략하기.
#[test]
fn definition_first() {
    check(
        "[^a]: **주석**\n\n뒤[^a]\n",
        include_str!("fixtures/decoder_context/definition_first.txt"),
        Some(RegistryExpectation {
            counts: (35, 14, 77),
            paragraphs: &[(Some(0), 0, &[0, 0]), (Some(33), 76, &[13])],
            derived: &[(12, true, false, false)],
        }),
    );
}

// 이것을 실패시키는 것: 정의 진입 때 이미 쓴 본문 그림을 버리기.
#[test]
fn images_around_definition() {
    check(
        "![앞](photo.png) 본문[^a]\n\n[^a]: 주석\n\n![뒤](missing.png)\n",
        include_str!("fixtures/decoder_context/images_around_definition.txt"),
        Some(RegistryExpectation {
            counts: (35, 13, 77),
            paragraphs: &[(Some(0), 0, &[0, 0, 0]), (Some(33), 76, &[12]), (Some(0), 0, &[0])],
            derived: &[],
        }),
    );
}

// 이것을 실패시키는 것: 정의 글의 앞에 다른 글을 넣기.
#[test]
fn definition_closes_underline() {
    check(
        "- <u>앞[^a]\n  [^a]: 주석</u>\n",
        include_str!("fixtures/decoder_context/definition_closes_underline.txt"),
        Some(RegistryExpectation {
            counts: (35, 15, 77),
            paragraphs: &[(Some(6), 6, &[13, 13]), (Some(33), 76, &[14])],
            derived: &[(0, false, false, true), (12, false, false, true)],
        }),
    );
}

// 이것을 실패시키는 것: 정의 글의 앞에 다른 글을 넣기.
#[test]
fn definition_closes_underline_tail() {
    check(
        "- <u>앞[^a]\n  [^a]: 주석</u>\n  뒤\n",
        include_str!("fixtures/decoder_context/definition_closes_underline_tail.txt"),
        Some(RegistryExpectation {
            counts: (35, 15, 77),
            paragraphs: &[(Some(6), 6, &[13, 13]), (Some(33), 76, &[14, 12])],
            derived: &[(0, false, false, true), (12, false, false, true)],
        }),
    );
}

// 이것을 실패시키는 것: 정의 글의 앞에 다른 글을 넣기.
#[test]
fn definition_closes_bold() {
    check(
        "- <strong>앞[^a]\n  [^a]: 주석</strong>\n",
        include_str!("fixtures/decoder_context/definition_closes_bold.txt"),
        Some(RegistryExpectation {
            counts: (35, 15, 77),
            paragraphs: &[(Some(6), 6, &[13, 13]), (Some(33), 76, &[14])],
            derived: &[(0, true, false, false), (12, true, false, false)],
        }),
    );
}

// 이것을 실패시키는 것: 정의 글의 앞에 다른 글을 넣기.
#[test]
fn definition_closes_link() {
    check(
        "- <a href=\"https://example.invalid/\">앞[^a]\n  [^a]: 주석</a>\n",
        include_str!("fixtures/decoder_context/definition_closes_link.txt"),
        Some(RegistryExpectation {
            counts: (35, 13, 77),
            paragraphs: &[(Some(6), 6, &[6, 6]), (Some(33), 76, &[12])],
            derived: &[],
        }),
    );
}

// 이것을 실패시키는 것: 열린 HTML 태그 종료 검사를 건너뛰기.
#[test]
fn body_closes_after_definition() {
    check(
        "- <u>앞[^a]\n  [^a]: 주석\n  - 안</u>\n",
        include_str!("fixtures/decoder_context/body_closes_after_definition.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 밑줄 태그를 굵게로 적용하기.
#[test]
fn body_closes_in_nested_item() {
    check(
        "- <u>앞\n  - 안</u>\n",
        include_str!("fixtures/decoder_context/body_closes_in_nested_item.txt"),
        Some(RegistryExpectation {
            counts: (35, 14, 77),
            paragraphs: &[(Some(6), 6, &[13]), (Some(6), 18, &[13])],
            derived: &[(0, false, false, true)],
        }),
    );
}

// 이것을 실패시키는 것: 열린 HTML 태그 종료 검사를 건너뛰기.
#[test]
fn body_open_underline() {
    check(
        "- <u>앞[^a]\n  [^a]: 주석\n",
        include_str!("fixtures/decoder_context/body_open_underline.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 본문에서 닫은 밑줄 서식을 정의에 다시 적용하기.
#[test]
fn closed_body_underline() {
    check(
        "- <u>앞</u>[^a]\n  [^a]: 주석\n",
        include_str!("fixtures/decoder_context/closed_body_underline.txt"),
        Some(RegistryExpectation {
            counts: (35, 14, 77),
            paragraphs: &[(Some(6), 6, &[13, 6]), (Some(33), 76, &[12])],
            derived: &[(0, false, false, true)],
        }),
    );
}

// 이것을 실패시키는 것: 열린 HTML 태그 종료 검사를 건너뛰기.
#[test]
fn outside_list_open_html() {
    check(
        "<u>앞[^a]\n[^a]: 주석</u>\n",
        include_str!("fixtures/decoder_context/outside_list_open_html.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 빈 정의 거부를 생략하기.
#[test]
fn empty_definition() {
    check("R[^a]\n\n[^a]:\n", include_str!("fixtures/decoder_context/empty_definition.txt"), None);
}

// 이것을 실패시키는 것: 빈 정의 거부를 생략하기.
#[test]
fn break_only_definition() {
    check(
        "R[^a]\n\n[^a]: <br>\n",
        include_str!("fixtures/decoder_context/break_only_definition.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 일반 주석의 생략 기록 한 줄 삭제.
#[test]
fn ordinary_only_definition() {
    check(
        "R[^a]\n\n[^a]: <!-- ordinary -->\n",
        include_str!("fixtures/decoder_context/ordinary_only_definition.txt"),
        Some(RegistryExpectation {
            counts: (35, 13, 77),
            paragraphs: &[(Some(0), 0, &[0, 0]), (Some(33), 76, &[12])],
            derived: &[],
        }),
    );
}

// 이것을 실패시키는 것: 차트 주석의 생략 기록을 빠뜨리기.
#[test]
fn chart_only_definition() {
    check(
        "R[^a]\n\n[^a]: <!-- chart -->\n",
        include_str!("fixtures/decoder_context/chart_only_definition.txt"),
        Some(RegistryExpectation {
            counts: (35, 13, 77),
            paragraphs: &[(Some(0), 0, &[0, 0]), (Some(33), 76, &[12])],
            derived: &[],
        }),
    );
}

// 이것을 실패시키는 것: 메모 주석의 생략 기록을 빠뜨리기.
#[test]
fn memo_only_definition() {
    check(
        "R[^a]\n\n[^a]: <!-- memo: 메모 -->\n",
        include_str!("fixtures/decoder_context/memo_only_definition.txt"),
        Some(RegistryExpectation {
            counts: (35, 13, 77),
            paragraphs: &[(Some(0), 0, &[0, 0]), (Some(33), 76, &[12])],
            derived: &[],
        }),
    );
}

// 이것을 실패시키는 것: 일반 주석의 생략 기록 한 줄 삭제.
#[test]
fn discarded_then_breaks() {
    check(
        "R[^a]\n\n[^a]: <!-- ordinary -->\n\n    <br>\n\n    <br>\n\n    <br>\n",
        include_str!("fixtures/decoder_context/discarded_then_breaks.txt"),
        Some(RegistryExpectation {
            counts: (35, 13, 77),
            paragraphs: &[
                (Some(0), 0, &[0, 0]),
                (Some(33), 76, &[12]),
                (Some(33), 76, &[12]),
                (Some(33), 76, &[12]),
            ],
            derived: &[],
        }),
    );
}

// 이것을 실패시키는 것: 정의에서 차트 주석을 버릴 때 이미 쓴 정의 문단을 지우기.
#[test]
fn discarded_between_paragraphs() {
    check(
        "R[^a]\n\n[^a]: A\n\n    <!-- chart -->\n\n    B\n",
        include_str!("fixtures/decoder_context/discarded_between_paragraphs.txt"),
        Some(RegistryExpectation {
            counts: (35, 13, 77),
            paragraphs: &[(Some(0), 0, &[0, 0]), (Some(33), 76, &[12]), (Some(33), 76, &[12])],
            derived: &[],
        }),
    );
}

// 이것을 실패시키는 것: 빈 정의 거부를 생략하기.
#[test]
fn body_discard_then_empty() {
    check(
        "<!-- ordinary -->\n\nR[^a]\n\n[^a]:\n",
        include_str!("fixtures/decoder_context/body_discard_then_empty.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 빈 정의 거부를 생략하기.
#[test]
fn discard_then_empty_definition() {
    check(
        "R[^a][^b]\n\n[^a]: <!-- ordinary -->\n\n[^b]:\n",
        include_str!("fixtures/decoder_context/discard_then_empty_definition.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 일반 주석의 생략 기록 한 줄 삭제.
#[test]
fn repeated_discarded_definition() {
    check(
        "R[^a][^a]\n\n[^a]: <!-- ordinary -->\n",
        include_str!("fixtures/decoder_context/repeated_discarded_definition.txt"),
        Some(RegistryExpectation {
            counts: (35, 13, 77),
            paragraphs: &[(Some(0), 0, &[0, 0, 0]), (Some(33), 76, &[12]), (Some(33), 76, &[12])],
            derived: &[],
        }),
    );
}

// 이것을 실패시키는 것: 중첩 참조 거부를 건너뛰기.
#[test]
fn nested_reference() {
    check(
        "본문[^1]\n\n[^1]: 안에서[^2] 참조\n\n[^2]: 둘째\n",
        include_str!("fixtures/decoder_context/nested_reference.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 중첩 참조 거부를 건너뛰기.
#[test]
fn self_reference() {
    check(
        "R[^a]\n\n[^a]: 안[^a]\n",
        include_str!("fixtures/decoder_context/self_reference.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 중첩 참조 거부를 건너뛰기.
#[test]
fn mutual_reference() {
    check(
        "R[^a]\n\n[^a]: 안[^b]\n\n[^b]: 뒤[^a]\n",
        include_str!("fixtures/decoder_context/mutual_reference.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 사용하지 않은 정의 검사를 건너뛰기.
#[test]
fn orphan_definition() {
    check("[^a]: 주석\n", include_str!("fixtures/decoder_context/orphan_definition.txt"), None);
}

// 이것을 실패시키는 것: 정의 종료 때 경고 벡터를 뒤집기.
#[test]
fn warning_order() {
    check("<!-- ordinary -->\n\n[거부](javascript:bad) 본문[^a][^e1]\n\n[^a]: <!-- chart -->\n\n[^e1]: <!-- memo: 메모 -->\n\n3. 셋\n", include_str!("fixtures/decoder_context/warning_order.txt"), Some(RegistryExpectation { counts: (35, 13, 77), paragraphs: &[(Some(0), 0, &[0, 0, 0]), (Some(33), 76, &[12]), (Some(34), 76, &[12]), (Some(10), 10, &[10])], derived: &[] }));
}

// 이것을 실패시키는 것: 정의 종료 때 경고 벡터를 뒤집기.
#[test]
fn warning_ranges() {
    check("---\r\ntitle: 제목\r\n---\r\n\r\n한글 <!-- ordinary --> [거부](javascript:bad)[^a]\r\n\r\n[^a]: <!-- ordinary -->\r\n", include_str!("fixtures/decoder_context/warning_ranges.txt"), Some(RegistryExpectation { counts: (35, 13, 77), paragraphs: &[(Some(0), 0, &[0, 0, 0]), (Some(33), 76, &[12])], derived: &[] }));
}

// 이것을 실패시키는 것: 정의 진입 때 파생 모양 캐시를 비우기.
#[test]
fn shared_shapes() {
    check("**본문**[^a][^e1]\n\n[^a]: **각주** *안*\n\n[^e1]: **미주** *안*\n\n**뒤**[^b]\n\n[^b]: **각주 둘**\n", include_str!("fixtures/decoder_context/shared_shapes.txt"), Some(RegistryExpectation { counts: (35, 16, 77), paragraphs: &[(Some(0), 0, &[13, 0, 0]), (Some(33), 76, &[14, 12, 15]), (Some(34), 76, &[14, 12, 15]), (Some(0), 0, &[13, 0]), (Some(33), 76, &[14])], derived: &[(0, true, false, false), (12, true, false, false), (12, false, true, false)] }));
}

// 이것을 실패시키는 것: 해당 Markdown 입력의 거부 분기를 건너뛰기.
#[test]
fn reject_heading() {
    check(
        "R[^a]\n\n[^a]: # 제목\n",
        include_str!("fixtures/decoder_context/reject_heading.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 해당 Markdown 입력의 거부 분기를 건너뛰기.
#[test]
fn reject_bullet() {
    check(
        "R[^a]\n\n[^a]: - 항목\n",
        include_str!("fixtures/decoder_context/reject_bullet.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 해당 Markdown 입력의 거부 분기를 건너뛰기.
#[test]
fn reject_numbered() {
    check(
        "R[^a]\n\n[^a]: 1. 항목\n",
        include_str!("fixtures/decoder_context/reject_numbered.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 해당 Markdown 입력의 거부 분기를 건너뛰기.
#[test]
fn reject_quote() {
    check(
        "R[^a]\n\n[^a]: > 인용\n",
        include_str!("fixtures/decoder_context/reject_quote.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 해당 Markdown 입력의 거부 분기를 건너뛰기.
#[test]
fn reject_code() {
    check(
        "R[^a]\n\n[^a]: ```\n    코드\n    ```\n",
        include_str!("fixtures/decoder_context/reject_code.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 해당 Markdown 입력의 거부 분기를 건너뛰기.
#[test]
fn reject_gfm_table() {
    check(
        "R[^a]\n\n[^a]: | 칸 |\n    | --- |\n",
        include_str!("fixtures/decoder_context/reject_gfm_table.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 해당 Markdown 입력의 거부 분기를 건너뛰기.
#[test]
fn reject_markdown_link() {
    check(
        "R[^a]\n\n[^a]: [링크](https://example.invalid/)\n",
        include_str!("fixtures/decoder_context/reject_markdown_link.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 해당 Markdown 입력의 거부 분기를 건너뛰기.
#[test]
fn reject_markdown_image() {
    check(
        "R[^a]\n\n[^a]: ![그림](photo.png)\n",
        include_str!("fixtures/decoder_context/reject_markdown_image.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 정의 안 HTML 링크 거부를 건너뛰기.
#[test]
fn reject_html_link() {
    check(
        "R[^a]\n\n[^a]: <a href=\"https://example.invalid/\">링크</a>\n",
        include_str!("fixtures/decoder_context/reject_html_link.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 정의 안 HTML 그림 거부를 건너뛰기.
#[test]
fn reject_html_image() {
    check(
        "R[^a]\n\n[^a]: <img src=\"photo.png\" alt=\"그림\"/>\n",
        include_str!("fixtures/decoder_context/reject_html_image.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 정의 안 HTML 표 거부를 건너뛰기.
#[test]
fn reject_html_table() {
    check(
        "R[^a]\n\n[^a]: <table><tbody><tr><td>칸</td></tr></tbody></table>\n",
        include_str!("fixtures/decoder_context/reject_html_table.txt"),
        None,
    );
}

// 이것을 실패시키는 것: 정의 안 구역 표식 거부를 건너뛰기.
#[test]
fn reject_section() {
    check(
        "R[^a]\n\n[^a]: <!-- hwpforge:section -->\n",
        include_str!("fixtures/decoder_context/reject_section.txt"),
        None,
    );
}
