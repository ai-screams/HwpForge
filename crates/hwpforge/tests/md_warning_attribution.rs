#![cfg(feature = "ops-md")]
#[path = "support/md_cases.rs"]
mod md_cases;
#[path = "support/md_warnings.rs"]
mod md_warnings;

use hwpforge::core::{ListItemKind, Run, StyleLookup, Table, TableCell, TableRow};
use hwpforge::foundation::HwpUnit;
use hwpforge::hwpx::HwpxStyleLookup;
use hwpforge::md::MdEncoder;
use md_warnings::{list_attributions, multiset, Attribution};

// 이것을 실패시키는 것: 같은 문단 경고를 다른 종류 또는 이유로 매핑하기.
#[test]
fn warning_attribution_keeps_kind_and_reason() {
    use hwpforge::core::ParagraphListRef;
    use hwpforge::md::MdWarning;
    let actual = list_attributions(&[
        MdWarning::ListSemanticsLost {
            section: 0,
            path: "paragraphs[0]".into(),
            list: ParagraphListRef::Bullet {
                bullet_id: hwpforge::foundation::BulletIndex::new(0),
                level: 0,
            },
            reason: "projection",
        },
        MdWarning::ListSemanticsLost {
            section: 0,
            path: "paragraphs[0]".into(),
            list: ParagraphListRef::Number {
                numbering_id: hwpforge::foundation::NumberingIndex::new(0),
                level: 0,
            },
            reason: "container_projection",
        },
    ]);
    let expected = [
        Attribution {
            direction: "write",
            location: Some((0, "paragraphs[0]".into())),
            range: None,
            kind: "Bullet { bullet_id: Index<BulletMarker>(0), level: 0 }".into(),
            reason: "projection".into(),
        },
        Attribution {
            direction: "write",
            location: Some((0, "paragraphs[0]".into())),
            range: None,
            kind: "Number { numbering_id: Index<NumberingMarker>(0), level: 0 }".into(),
            reason: "container_projection".into(),
        },
    ];
    assert_eq!(multiset(&actual), multiset(&expected));
}

// 이것을 실패시키는 것: 목록 경고 adapter의 Bullet 종류를 Number로 매핑하기.
#[test]
fn lists_in_separate_cells_keep_both_warning_locations() {
    let (mut document, store, images) = md_cases::styled_seed();
    let lookup = HwpxStyleLookup::new(&store, &images);
    let list = document.sections()[0].paragraphs[1].clone();
    let membership = lookup.para_list(list.para_shape_id).unwrap();
    let mut host = document.sections()[0].paragraphs[4].clone();
    let char_id = host.runs[0].char_shape_id;
    let table = Table::new(vec![TableRow::new(vec![
        TableCell::new(vec![list.clone()], HwpUnit::new(8000).unwrap()),
        TableCell::new(vec![list], HwpUnit::new(8000).unwrap()),
    ])]);
    for cell in &table.rows[0].cells {
        md_cases::assert_list(&cell.paragraphs[0], &lookup, ListItemKind::Bullet, None);
        assert_eq!(lookup.para_list(cell.paragraphs[0].para_shape_id), Some(membership));
    }
    host.runs = vec![Run::table(table, char_id)];
    document.sections_mut()[0].paragraphs = vec![host];
    let output = MdEncoder::encode_styled(&document.validate().unwrap(), &lookup);
    let actual = list_attributions(&output.warnings);
    let expected: Vec<_> = [
        "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0]",
        "paragraphs[0].runs[0].table.rows[0].cells[1].paragraphs[0]",
    ]
    .into_iter()
    .map(|path| Attribution {
        direction: "write",
        location: Some((0, path.into())),
        range: None,
        kind: "Bullet { bullet_id: Index<BulletMarker>(0), level: 0 }".into(),
        reason: "container_projection".into(),
    })
    .collect();
    assert_eq!(multiset(&actual), multiset(&expected));
}

// 이것을 실패시키는 것: 묶음의 첫 경로만 펼치거나 읽기 범위를 버리기.
#[test]
fn located_attributions_keep_each_occurrence() {
    use hwpforge::core::node_path::CorePath;
    use hwpforge::md::MdWarning;
    let actual = list_attributions(&[
        MdWarning::RepresentationLost {
            kind: "hyperlink",
            reason: "url_not_allowed",
            paths: vec![
                CorePath::new(0, "paragraphs[0].runs[0]"),
                CorePath::new(0, "paragraphs[0].runs[2]"),
            ],
            range: None,
        },
        MdWarning::RepresentationLost {
            kind: "hyperlink",
            reason: "url_not_allowed",
            paths: vec![],
            range: Some(0..7),
        },
        MdWarning::PlacementIncompatible {
            construct: "nested_note",
            path: Some(CorePath::new(0, "paragraphs[1].runs[0]")),
            range: None,
        },
        MdWarning::PlacementIncompatible {
            construct: "nested_note",
            path: None,
            range: Some(4..8),
        },
    ]);
    assert_eq!(
        actual,
        vec![
            Attribution {
                direction: "write",
                location: Some((0, "paragraphs[0].runs[0]".into())),
                range: None,
                kind: "hyperlink".into(),
                reason: "url_not_allowed".into()
            },
            Attribution {
                direction: "write",
                location: Some((0, "paragraphs[0].runs[2]".into())),
                range: None,
                kind: "hyperlink".into(),
                reason: "url_not_allowed".into()
            },
            Attribution {
                direction: "read",
                location: None,
                range: Some((0, 7)),
                kind: "hyperlink".into(),
                reason: "url_not_allowed".into()
            },
            Attribution {
                direction: "write",
                location: Some((0, "paragraphs[1].runs[0]".into())),
                range: None,
                kind: "nested_note".into(),
                reason: "placement_incompatible".into()
            },
            Attribution {
                direction: "read",
                location: None,
                range: Some((4, 8)),
                kind: "nested_note".into(),
                reason: "placement_incompatible".into()
            },
        ]
    );
}

// 이것을 실패시키는 것: 손실 경고 위치 조합의 단언을 삭제하기.
#[test]
fn loss_attribution_rejects_invalid_location_combinations() {
    use hwpforge::core::node_path::CorePath;
    use hwpforge::md::MdWarning;
    for (paths, range) in [(vec![], None), (vec![CorePath::new(0, "paragraphs[0]")], Some(0..7))] {
        assert!(std::panic::catch_unwind(|| list_attributions(&[MdWarning::RepresentationLost {
            kind: "hyperlink",
            reason: "url_not_allowed",
            paths,
            range
        }]))
        .is_err());
    }
}

// 이것을 실패시키는 것: 배치 경고 위치 조합의 단언을 삭제하기.
#[test]
fn placement_attribution_rejects_invalid_location_combinations() {
    use hwpforge::core::node_path::CorePath;
    use hwpforge::md::MdWarning;
    for (path, range) in [(None, None), (Some(CorePath::new(0, "paragraphs[0]")), Some(0..7))] {
        assert!(std::panic::catch_unwind(|| list_attributions(&[
            MdWarning::PlacementIncompatible { construct: "nested_note", path, range }
        ]))
        .is_err());
    }
}

// 이것을 실패시키는 것: 공통 경고 메시지를 처음 100자로 자르기.
#[test]
fn ops_keeps_the_complete_located_warning_message() {
    use hwpforge::core::node_path::CorePath;
    use hwpforge::md::MdWarning;
    let warning = MdWarning::RepresentationLost {
        kind: "hyperlink",
        reason: "url_not_allowed",
        paths: (0..1000).map(|i| CorePath::new(0, format!("paragraphs[0].runs[{i}]"))).collect(),
        range: None,
    };
    let locations = (0..1000)
        .map(|i| format!("section 0: paragraphs[0].runs[{i}]"))
        .collect::<Vec<_>>()
        .join("; ");
    let info = hwpforge::ops::OpsWarning::Md(warning).info();
    assert_eq!(info.code, "REPRESENTATION_LOST");
    assert_eq!(info.message, format!("Markdown write representation lost: kind=hyperlink, reason=url_not_allowed, locations=[{locations}]"));
}

mod known_differences {
    use super::*;
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 한 링크의 표시 글 A를 C로 바꾸기.
    #[test]
    fn anchor_urls_are_lost_in_each_read_context() {
        const HTML_LINK_INPUT: &str = "<table>\n<tbody>\n<tr>\n  <td><a href=\"#x\">A</a> <a href=\"#y\">B</a></td>\n</tr>\n</tbody>\n</table>";

        for (name, input, expected_texts, title) in [
            ("body", "[A](#x) [B](#y)", vec!["A B"], None),
            ("html", HTML_LINK_INPUT, vec!["", "A B"], None),
            ("front", "---\ntitle: 한글\n---\n\n[A](#x) [B](#y)", vec!["A B"], Some("한글")),
        ] {
            let decoded = hwpforge::md::MdDecoder::decode_with_default(input).unwrap();
            assert!(decoded.warnings.is_empty(), "{name}");
            assert_eq!(decoded.document.metadata().title.as_deref(), title);
            let mut texts = vec![];
            let mut urls = vec![];
            decoded.document.for_each_paragraph(|p| {
                texts.push(p.text_content());
                for run in &p.runs {
                    if let Some(hwpforge::core::Control::Hyperlink { url, .. }) =
                        run.content.as_control()
                    {
                        urls.push(url.clone());
                    }
                }
            });
            assert_eq!(texts, expected_texts, "{name}");
            assert_eq!(urls, Vec::<String>::new(), "{name}");
        }
    }
    // 현재 동작을 고정하며 의도한 계약이 아니다.
    // 이것을 실패시키는 것: 첫 표 칸 링크의 표시 글 A를 C로 바꾸기.
    #[test]
    fn rejected_urls_in_separate_cells_have_no_loss_warning() {
        let (mut doc, store, images) = md_cases::styled_seed();
        let body = doc.sections()[0].paragraphs[4].clone();
        let cells = [("A", "javascript:x"), ("B", "javascript:y")].map(|(text, url)| {
            let mut p = md_cases::text(&body, "");
            p.runs = vec![Run::control(
                hwpforge::core::Control::hyperlink(text, url),
                body.runs[0].char_shape_id,
            )];
            assert_eq!(
                hwpforge::core::classify_paragraph(&p, &HwpxStyleLookup::new(&store, &images)),
                hwpforge::core::ParaKind::Body
            );
            TableCell::new(vec![p], HwpUnit::new(8000).unwrap())
        });
        let mut host = md_cases::text(&body, "");
        host.runs = vec![Run::table(
            Table::new(vec![TableRow::new(cells.into())]),
            body.runs[0].char_shape_id,
        )];
        doc.sections_mut()[0].paragraphs = vec![host];
        let output = MdEncoder::encode_styled(
            &doc.validate().unwrap(),
            &HwpxStyleLookup::new(&store, &images),
        );
        assert_eq!(output.markdown, "| A | B |\n| --- | --- |");
        assert!(output.warnings.is_empty());
        let decoded = hwpforge::md::MdDecoder::decode_with_default(&output.markdown).unwrap();
        assert!(decoded.warnings.is_empty());
        let table =
            decoded.document.sections()[0].paragraphs[0].runs[0].content.as_table().unwrap();
        let texts =
            table.rows[0].cells.iter().map(|c| c.paragraphs[0].text_content()).collect::<Vec<_>>();
        assert_eq!(texts, ["A", "B"]);
        for cell in &table.rows[0].cells {
            assert!(cell.paragraphs[0].runs.iter().all(|r| r.content.is_text()));
        }
    }
}
