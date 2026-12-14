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
    let bytes = hwpforge::ops::convert_md("A", None, &Default::default()).unwrap().bytes;
    let mut output = hwpforge::ops::to_md(&bytes, &Default::default()).unwrap();
    output.warnings = vec![hwpforge::ops::OpsWarning::Md(warning)];
    let info = output.meta().warnings.remove(0);
    assert_eq!(info.code, "REPRESENTATION_LOST");
    assert_eq!(info.message, format!("Markdown write representation lost: kind=hyperlink, reason=url_not_allowed, locations=[{locations}]"));
}

// 이것을 실패시키는 것: 두 칸의 경로를 같은 부모 경로로 바꾸기.
#[test]
fn rejected_urls_in_separate_cells_keep_source_paths() {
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
    host.runs =
        vec![Run::table(Table::new(vec![TableRow::new(cells.into())]), body.runs[0].char_shape_id)];
    doc.sections_mut()[0].paragraphs = vec![host];
    let output =
        MdEncoder::encode_styled(&doc.validate().unwrap(), &HwpxStyleLookup::new(&store, &images));
    assert_eq!(output.markdown, "| A | B |\n| --- | --- |");
    assert_eq!(
        output.warnings,
        vec![hwpforge::md::MdWarning::RepresentationLost {
            kind: "hyperlink",
            reason: "url_not_allowed",
            paths: vec![
                hwpforge::core::node_path::CorePath::new(
                    0,
                    "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[0]"
                ),
                hwpforge::core::node_path::CorePath::new(
                    0,
                    "paragraphs[0].runs[0].table.rows[0].cells[1].paragraphs[0].runs[0]"
                ),
            ],
            range: None,
        }]
    );
    let decoded = hwpforge::md::MdDecoder::decode_with_default(&output.markdown).unwrap();
    assert!(decoded.warnings.is_empty());
    let table = decoded.document.sections()[0].paragraphs[0].runs[0].content.as_table().unwrap();
    let texts =
        table.rows[0].cells.iter().map(|c| c.paragraphs[0].text_content()).collect::<Vec<_>>();
    assert_eq!(texts, ["A", "B"]);
    for cell in &table.rows[0].cells {
        assert!(cell.paragraphs[0].runs.iter().all(|r| r.content.is_text()));
    }
}

fn rejected_link(template: &hwpforge::core::Paragraph, text: &str) -> Run {
    Run::control(hwpforge::core::Control::hyperlink(text, "#x"), template.runs[0].char_shape_id)
}

fn assert_written_paths(
    document: &hwpforge::core::Document<hwpforge::core::Validated>,
    lookup: &dyn StyleLookup,
    styled: &str,
    lossy: &str,
    paths: &[&str],
) {
    use hwpforge::core::{field_inventory::FieldInventory, node_path::CorePath};
    use hwpforge::md::MdWarning;
    let expected = vec![MdWarning::RepresentationLost {
        kind: "hyperlink",
        reason: "url_not_allowed",
        paths: paths.iter().map(|path| CorePath::new(0, *path)).collect(),
        range: None,
    }];
    let mut before = vec![];
    let mut after = vec![];
    let mut lossy_before = vec![];
    match paths {
        ["paragraphs[0].runs[1].control.endnote.paragraphs[0].runs[0]"] => lossy_before
            .push(representation("endnote", "container_flattened", "paragraphs[0].runs[1]")),
        ["paragraphs[0].runs[1].control.footnote.paragraphs[0].runs[0]"] => lossy_before
            .push(representation("footnote", "container_flattened", "paragraphs[0].runs[1]")),
        ["paragraphs[0].runs[1].control.textbox.paragraphs[0].runs[0]"] => {
            after.push(representation("text_box", "container_flattened", "paragraphs[0].runs[1]"))
        }
        ["paragraphs[0].runs[1].control.group.children[0].textbox.paragraphs[0].runs[0]"] => {
            before.push(representation("group", "container_flattened", "paragraphs[0].runs[1]"));
            after.push(representation(
                "text_box",
                "container_flattened",
                "paragraphs[0].runs[1].control.group.children[0]",
            ));
        }
        ["paragraphs[0].runs[0].image.caption.paragraphs[0].runs[0]"] => {
            before.push(representation(
                "image_caption",
                "container_flattened",
                "paragraphs[0].runs[0].image.caption",
            ))
        }
        ["paragraphs[0].runs[0].control.memo.anchor[0].runs[0]"] => {
            lossy_before.push(representation("memo", "omitted", "paragraphs[0].runs[0]"))
        }
        ["paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[0]", "paragraphs[0].runs[0].table.caption.paragraphs[0].runs[0]", "paragraphs[0].runs[1]"] => {
            after.push(representation(
                "table_caption",
                "container_flattened",
                "paragraphs[0].runs[0].table.caption",
            ))
        }
        _ => {}
    }
    if styled.starts_with("<!-- memo: M -->")
        && paths != ["paragraphs[0].runs[0].control.memo.anchor[0].runs[0]"]
    {
        lossy_before.push(representation("memo", "omitted", "paragraphs[0].runs[0]"));
    }
    let styled_expected: Vec<_> = before
        .iter()
        .cloned()
        .chain(expected.iter().cloned())
        .chain(after.iter().cloned())
        .collect();
    let lossy_expected: Vec<_> =
        lossy_before.into_iter().chain(before).chain(expected).chain(after).collect();
    let output = MdEncoder::encode_styled(document, lookup);
    assert_eq!(output.markdown, styled);
    assert_eq!(output.warnings, styled_expected);
    let (markdown, warnings) = MdEncoder::encode_lossy_with_styles(document, lookup).unwrap();
    assert_eq!(markdown, lossy);
    assert_eq!(warnings, lossy_expected);
    let inventory = FieldInventory::from_sections(document.sections());
    for path in paths {
        assert!(
            inventory
                .fields()
                .iter()
                .any(|field| field.kind() == "HYPERLINK" && field.start() == path),
            "missing Core location {path}"
        );
    }
}

// 이것을 실패시키는 것: 거부 링크의 위치를 최상위 문단으로 바꾸기.
#[test]
fn rejected_links_in_one_paragraph_keep_distinct_runs() {
    let (mut doc, store, images) = md_cases::styled_seed();
    let mut p = md_cases::text(&doc.sections()[0].paragraphs[4], " ");
    p.runs = vec![rejected_link(&p, "A"), p.runs[0].clone(), rejected_link(&p, "B")];
    doc.sections_mut()[0].paragraphs = vec![p];
    assert_written_paths(
        &doc.validate().unwrap(),
        &HwpxStyleLookup::new(&store, &images),
        "A B",
        "A B",
        &["paragraphs[0].runs[0]", "paragraphs[0].runs[2]"],
    );
}

// 이것을 실패시키는 것: 경로 문자열로 정렬해 runs[10]을 runs[2]보다 앞에 놓기.
#[test]
fn rejected_paths_follow_numeric_run_order() {
    let (mut doc, store, images) = md_cases::styled_seed();
    let mut p = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    p.runs = (0..12).map(|_| rejected_link(&p, "A")).collect();
    doc.sections_mut()[0].paragraphs = vec![p];
    assert_written_paths(
        &doc.validate().unwrap(),
        &HwpxStyleLookup::new(&store, &images),
        "AAAAAAAAAAAA",
        "AAAAAAAAAAAA",
        &[
            "paragraphs[0].runs[0]",
            "paragraphs[0].runs[1]",
            "paragraphs[0].runs[2]",
            "paragraphs[0].runs[3]",
            "paragraphs[0].runs[4]",
            "paragraphs[0].runs[5]",
            "paragraphs[0].runs[6]",
            "paragraphs[0].runs[7]",
            "paragraphs[0].runs[8]",
            "paragraphs[0].runs[9]",
            "paragraphs[0].runs[10]",
            "paragraphs[0].runs[11]",
        ],
    );
}

// 이것을 실패시키는 것: 구역 또는 최상위 문단을 묶음 키에서 빼기.
#[test]
fn rejected_links_group_by_section_and_top_paragraph() {
    use hwpforge::core::node_path::CorePath;
    use hwpforge::md::MdWarning;
    let (mut doc, store, images) = md_cases::styled_seed();
    let mut p = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    p.runs = vec![rejected_link(&p, "A")];
    let mut second = p.clone();
    second.runs = vec![rejected_link(&p, "B")];
    doc.sections_mut()[0].paragraphs = vec![p, second];
    let mut section = doc.sections()[0].clone();
    section.paragraphs.truncate(1);
    doc.add_section(section);
    let doc = doc.validate().unwrap();
    let expected = vec![
        MdWarning::RepresentationLost {
            kind: "hyperlink",
            reason: "url_not_allowed",
            paths: vec![CorePath::new(0, "paragraphs[0].runs[0]")],
            range: None,
        },
        MdWarning::RepresentationLost {
            kind: "hyperlink",
            reason: "url_not_allowed",
            paths: vec![CorePath::new(0, "paragraphs[1].runs[0]")],
            range: None,
        },
        MdWarning::RepresentationLost {
            kind: "hyperlink",
            reason: "url_not_allowed",
            paths: vec![CorePath::new(1, "paragraphs[0].runs[0]")],
            range: None,
        },
    ];
    let lookup = HwpxStyleLookup::new(&store, &images);
    let output = MdEncoder::encode_styled(&doc, &lookup);
    assert_eq!(output.markdown, "A\n\nB\n\n<!-- hwpforge:section -->\n\nA");
    assert_eq!(output.warnings, expected);
    let (markdown, warnings) = MdEncoder::encode_lossy_with_styles(&doc, &lookup).unwrap();
    assert_eq!(markdown, "A\n\nB\n\n<!-- hwpforge:section -->\n\nA");
    assert_eq!(warnings, expected);
}

// 이것을 실패시키는 것: 부모 흐름 경로를 먼저 정렬하거나 캡션을 칸보다 먼저 정렬하기.
#[test]
fn rejected_paths_follow_cells_then_caption_then_body() {
    use hwpforge::core::caption::Caption;
    let (mut doc, store, images) = md_cases::styled_seed();
    let base = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    let mut cell = base.clone();
    cell.runs = vec![rejected_link(&base, "A")];
    let mut caption = base.clone();
    caption.runs = vec![rejected_link(&base, "B")];
    let mut table = Table::new(vec![TableRow::new(vec![TableCell::new(
        vec![cell],
        HwpUnit::new(8000).unwrap(),
    )])]);
    table.caption = Some(Caption::new(vec![caption], Default::default()));
    let mut host = base.clone();
    host.runs = vec![Run::table(table, base.runs[0].char_shape_id), rejected_link(&base, "C")];
    doc.sections_mut()[0].paragraphs = vec![host];
    assert_written_paths(
        &doc.validate().unwrap(),
        &HwpxStyleLookup::new(&store, &images),
        "| A |\n| --- |\n\nBC",
        "\n\n| A |\n| --- |\n\n\n\nB\n\nC",
        &[
            "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[0]",
            "paragraphs[0].runs[0].table.caption.paragraphs[0].runs[0]",
            "paragraphs[0].runs[1]",
        ],
    );
}

// 이것을 실패시키는 것: 복제의 최상위 링크만 짝짓거나 lossy 별칭 등록을 빼기.
#[test]
fn memo_copies_keep_following_and_nested_link_paths() {
    use hwpforge::core::Control;
    let (mut doc, store, images) = md_cases::styled_seed();
    let base = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    let memo = Run::control(
        Control::Memo {
            content: vec![md_cases::text(&base, "M")],
            anchor_runs: vec![],
            metadata: Default::default(),
        },
        base.runs[0].char_shape_id,
    );
    let mut cell = base.clone();
    cell.runs = vec![rejected_link(&base, "B")];
    let table = Run::table(
        Table::new(vec![TableRow::new(vec![TableCell::new(
            vec![cell.clone()],
            HwpUnit::new(8000).unwrap(),
        )])]),
        base.runs[0].char_shape_id,
    );
    let textbox = Run::control(
        Control::TextBox {
            paragraphs: vec![cell],
            width: HwpUnit::new(1000).unwrap(),
            height: HwpUnit::new(1000).unwrap(),
            frame: Default::default(),
            placement: None,
            caption: None,
            style: None,
            text_vertical_align: Default::default(),
            text_margin: None,
        },
        base.runs[0].char_shape_id,
    );
    for (child, styled, lossy, path) in [
        (rejected_link(&base, "B"), "<!-- memo: M -->\nB", "B", "paragraphs[0].runs[1]"),
        (
            table,
            "<!-- memo: M -->\n| B |\n| --- |",
            "\n\n| B |\n| --- |\n\n",
            "paragraphs[0].runs[1].table.rows[0].cells[0].paragraphs[0].runs[0]",
        ),
        (
            textbox,
            "<!-- memo: M -->\nB",
            "B",
            "paragraphs[0].runs[1].control.textbox.paragraphs[0].runs[0]",
        ),
    ] {
        let mut host = base.clone();
        host.runs = vec![memo.clone(), child];
        doc.sections_mut()[0].paragraphs = vec![host];
        assert_written_paths(
            &doc.clone().validate().unwrap(),
            &HwpxStyleLookup::new(&store, &images),
            styled,
            lossy,
            &[path],
        );
    }
}

// 이것을 실패시키는 것: 메모 본문 억제를 빼거나 anchor 주소를 새 문자열로 조립하기.
#[test]
fn memo_anchor_uses_the_inventory_location() {
    use hwpforge::core::Control;
    let (mut doc, store, images) = md_cases::styled_seed();
    let mut base = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    let mut content = base.clone();
    content.runs = vec![rejected_link(&base, "M")];
    base.runs = vec![Run::control(
        Control::Memo {
            content: vec![content],
            anchor_runs: vec![rejected_link(&base, "A")],
            metadata: Default::default(),
        },
        base.runs[0].char_shape_id,
    )];
    doc.sections_mut()[0].paragraphs = vec![base];
    assert_written_paths(
        &doc.validate().unwrap(),
        &HwpxStyleLookup::new(&store, &images),
        "<!-- memo: M -->\nA",
        "A",
        &["paragraphs[0].runs[0].control.memo.anchor[0].runs[0]"],
    );
}

// 이것을 실패시키는 것: 미주 정의를 그릴 때 거부 링크 기록을 생략하기.
// 주석·글상자·묶음 도형에서 링크 식별을 건너뛰는 기존 변이도 검출합니다.
#[test]
fn flattened_links_keep_each_container_location() {
    use hwpforge::core::{control::GroupChild, Control};
    let (mut doc, store, images) = md_cases::styled_seed();
    let base = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    let mut linked = base.clone();
    linked.runs = vec![rejected_link(&base, "A")];
    let char_id = base.runs[0].char_shape_id;
    let textbox = Control::text_box(
        vec![linked.clone()],
        HwpUnit::new(1000).unwrap(),
        HwpUnit::new(1000).unwrap(),
    );
    let endnote = Control::endnote(vec![linked.clone()]);
    assert!(matches!(endnote, Control::Endnote { .. }));
    for (control, styled, lossy, path) in [
        (
            endnote,
            "R[^e1]\n\n[^e1]: A",
            "R(endnote: A)",
            "paragraphs[0].runs[1].control.endnote.paragraphs[0].runs[0]",
        ),
        (
            Control::footnote(vec![linked.clone()]),
            "R[^1]\n\n[^1]: A",
            "R(footnote: A)",
            "paragraphs[0].runs[1].control.footnote.paragraphs[0].runs[0]",
        ),
        (
            textbox.clone(),
            "RA",
            "RA",
            "paragraphs[0].runs[1].control.textbox.paragraphs[0].runs[0]",
        ),
        (
            Control::Group {
                children: vec![GroupChild::Shape(textbox)],
                width: HwpUnit::new(1000).unwrap(),
                height: HwpUnit::new(1000).unwrap(),
                frame: Default::default(),
                placement: None,
                inst_id: None,
            },
            "RA",
            "RA",
            "paragraphs[0].runs[1].control.group.children[0].textbox.paragraphs[0].runs[0]",
        ),
    ] {
        let mut host = base.clone();
        host.runs = vec![Run::text("R", char_id), Run::control(control, char_id)];
        doc.sections_mut()[0].paragraphs = vec![host];
        assert_written_paths(
            &doc.clone().validate().unwrap(),
            &HwpxStyleLookup::new(&store, &images),
            styled,
            lossy,
            &[path],
        );
    }
}

// 이것을 실패시키는 것: 둘째 anchor 복제의 링크 별칭 등록을 빼기.
#[test]
fn nested_memo_anchor_copies_keep_original_occurrences() {
    use hwpforge::core::node_path::CorePath;
    use hwpforge::core::Control;
    use hwpforge::md::MdWarning;
    let (mut doc, store, images) = md_cases::styled_seed();
    let mut base = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    let memo = |runs| {
        Run::control(
            Control::Memo {
                content: vec![md_cases::text(&base, "M")],
                anchor_runs: runs,
                metadata: Default::default(),
            },
            base.runs[0].char_shape_id,
        )
    };
    base.runs = vec![memo(vec![memo(vec![rejected_link(&base, "A")]), rejected_link(&base, "B")])];
    doc.sections_mut()[0].paragraphs = vec![base];
    let doc = doc.validate().unwrap();
    let output = MdEncoder::encode_styled(&doc, &HwpxStyleLookup::new(&store, &images));
    assert_eq!(output.warnings,vec![MdWarning::RepresentationLost { kind:"hyperlink",reason:"url_not_allowed",paths:vec![
        CorePath::new(0,"paragraphs[0].runs[0].control.memo.anchor[0].runs[0].control.memo.anchor[0].runs[0]"),
        CorePath::new(0,"paragraphs[0].runs[0].control.memo.anchor[0].runs[1]"),
    ],range:None }]);
}

// 이것을 실패시키는 것: 새 링크 경고를 기존 목록 경고보다 먼저 넣기.
#[test]
fn rejected_link_warnings_follow_existing_list_warnings() {
    use hwpforge::core::{node_path::CorePath, ParagraphListRef};
    use hwpforge::foundation::BulletIndex;
    use hwpforge::md::MdWarning;
    let (mut doc, mut store, images) = md_cases::styled_seed();
    let mut cell = doc.sections()[0].paragraphs[1].clone();
    cell.runs = vec![rejected_link(&cell, "A")];
    store.para_shape_mut(cell.para_shape_id).unwrap().margin_left =
        hwpforge::core::ParagraphMeasure::from_hwp_unit(HwpUnit::ZERO);
    let mut host = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    host.runs = vec![Run::table(
        Table::new(vec![TableRow::new(vec![TableCell::new(
            vec![cell],
            HwpUnit::new(8000).unwrap(),
        )])]),
        host.runs[0].char_shape_id,
    )];
    doc.sections_mut()[0].paragraphs = vec![host];
    let doc = doc.validate().unwrap();
    let lookup = HwpxStyleLookup::new(&store, &images);
    let expected = vec![
        MdWarning::ListSemanticsLost {
            section: 0,
            path: "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0]".into(),
            list: ParagraphListRef::Bullet { bullet_id: BulletIndex::new(0), level: 0 },
            reason: "container_projection",
        },
        MdWarning::RepresentationLost {
            kind: "hyperlink",
            reason: "url_not_allowed",
            paths: vec![CorePath::new(
                0,
                "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[0]",
            )],
            range: None,
        },
    ];
    assert_eq!(MdEncoder::encode_styled(&doc, &lookup).warnings, expected);
    assert_eq!(MdEncoder::encode_lossy_with_styles(&doc, &lookup).unwrap().1, expected);
}

// 이것을 실패시키는 것: 허용 URL도 거부 링크 수집기에 넣기.
#[test]
fn allowed_urls_keep_their_output_without_loss_warnings() {
    use hwpforge::core::Control;
    let (mut doc, store, images) = md_cases::styled_seed();
    let mut base = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    for (url, expected) in [
        ("", "[A]()"),
        ("https://e.invalid", "[A](https://e.invalid)"),
        ("HTTPS://e.invalid", "[A](HTTPS://e.invalid)"),
        ("mailto:a@e.invalid", "[A](mailto:a@e.invalid)"),
    ] {
        base.runs = vec![Run::control(Control::hyperlink("A", url), base.runs[0].char_shape_id)];
        doc.sections_mut()[0].paragraphs = vec![base.clone()];
        let doc = doc.clone().validate().unwrap();
        let lookup = HwpxStyleLookup::new(&store, &images);
        let output = MdEncoder::encode_styled(&doc, &lookup);
        assert_eq!(output.markdown, expected);
        assert_eq!(output.warnings, vec![]);
        assert_eq!(
            MdEncoder::encode_lossy_with_styles(&doc, &lookup).unwrap(),
            (expected.into(), vec![])
        );
    }
}

// 이것을 실패시키는 것: 한 lossy report 진입점에서 URL 경고 수집을 빼기.
#[test]
fn lossy_report_entrypoints_keep_original_link_locations() {
    use hwpforge::core::node_path::CorePath;
    use hwpforge::md::MdWarning;
    let (mut doc, store, images) = md_cases::styled_seed();
    let mut base = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    base.runs = vec![rejected_link(&base, "A")];
    doc.sections_mut()[0].paragraphs = vec![base];
    let doc = doc.validate().unwrap();
    let expected = vec![MdWarning::RepresentationLost {
        kind: "hyperlink",
        reason: "url_not_allowed",
        paths: vec![CorePath::new(0, "paragraphs[0].runs[0]")],
        range: None,
    }];
    assert_eq!(MdEncoder::encode_lossy_with_report(&doc).unwrap(), ("A".into(), expected.clone()));
    assert_eq!(
        MdEncoder::encode_lossy_with_styles(&doc, &HwpxStyleLookup::new(&store, &images)).unwrap(),
        ("A".into(), expected.clone())
    );
    let (_, warnings) = MdEncoder::encode_with_report(
        &doc,
        &hwpforge::blueprint::builtins::builtin_default().unwrap(),
    )
    .unwrap();
    assert_eq!(warnings, expected);
}

// 이것을 실패시키는 것: 제목 또는 그림·도형 캡션 경로를 부모 경로로 바꾸기.
#[test]
fn headings_and_captions_keep_original_link_locations() {
    use hwpforge::core::{caption::Caption, Control};
    let (mut doc, store, images) = md_cases::styled_seed();
    let mut heading = md_cases::text(&doc.sections()[0].paragraphs[0], "");
    let base = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    heading.runs = vec![rejected_link(&base, "A")];
    doc.sections_mut()[0].paragraphs = vec![heading];
    assert_written_paths(
        &doc.clone().validate().unwrap(),
        &HwpxStyleLookup::new(&store, &images),
        "# A",
        "# A",
        &["paragraphs[0].runs[0]"],
    );
    let mut caption = base.clone();
    caption.runs = vec![rejected_link(&base, "A")];
    let mut image = md_cases::picture(&base);
    if let hwpforge::core::RunContent::Image(image) = &mut image.content {
        image.caption = Some(Caption::new(vec![caption.clone()], Default::default()));
    }
    let mut host = base.clone();
    host.runs = vec![image];
    doc.sections_mut()[0].paragraphs = vec![host];
    assert_written_paths(
        &doc.clone().validate().unwrap(),
        &HwpxStyleLookup::new(&store, &images),
        "![image](images/image.png)\n\nA",
        "![image](image.png)\n\nA",
        &["paragraphs[0].runs[0].image.caption.paragraphs[0].runs[0]"],
    );
    let mut rect = Control::rect(HwpUnit::new(1000).unwrap(), HwpUnit::new(1000).unwrap()).unwrap();
    if let Control::Rect { caption: target, .. } = &mut rect {
        *target = Some(Caption::new(vec![caption], Default::default()));
    }
    let mut host = base.clone();
    host.runs = vec![Run::control(rect, base.runs[0].char_shape_id)];
    doc.sections_mut()[0].paragraphs = vec![host];
    let doc = doc.validate().unwrap();
    let lookup = HwpxStyleLookup::new(&store, &images);
    let output = MdEncoder::encode_styled(&doc, &lookup);
    assert_eq!(output.markdown, "A");
    assert_eq!(
        output.warnings,
        vec![
            representation("rect", "omitted", "paragraphs[0].runs[0]"),
            representation(
                "shape_caption",
                "container_flattened",
                "paragraphs[0].runs[0].control.rect.caption"
            ),
            hwpforge::md::MdWarning::RepresentationLost {
                kind: "hyperlink",
                reason: "url_not_allowed",
                paths: vec![hwpforge::core::node_path::CorePath::new(
                    0,
                    "paragraphs[0].runs[0].control.rect.caption.paragraphs[0].runs[0]"
                )],
                range: None
            }
        ]
    );
    assert_eq!(
        MdEncoder::encode_lossy_with_styles(&doc, &lookup).unwrap(),
        ("".into(), vec![representation("rect", "omitted", "paragraphs[0].runs[0]")])
    );
    let inventory = hwpforge::core::field_inventory::FieldInventory::from_sections(doc.sections());
    assert_eq!(
        inventory.fields().iter().find(|f| f.kind() == "HYPERLINK").unwrap().start(),
        "paragraphs[0].runs[0].control.rect.caption.paragraphs[0].runs[0]"
    );
}

// 이것을 실패시키는 것: HTML 링크 거부 자리에서 손실 기록을 빼기.
#[test]
fn html_cells_keep_the_original_rejected_link_path() {
    use hwpforge::core::node_path::CorePath;
    use hwpforge::md::MdWarning;
    let (mut doc, store, images) = md_cases::styled_seed();
    let mut base = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    let mut linked = base.clone();
    linked.runs = vec![rejected_link(&base, "A")];
    let mut cell = TableCell::new(vec![linked], HwpUnit::new(8000).unwrap());
    cell.col_span = 2;
    base.runs =
        vec![Run::table(Table::new(vec![TableRow::new(vec![cell])]), base.runs[0].char_shape_id)];
    doc.sections_mut()[0].paragraphs = vec![base];
    let doc = doc.validate().unwrap();
    let lookup = HwpxStyleLookup::new(&store, &images);
    let loss = MdWarning::RepresentationLost {
        kind: "hyperlink",
        reason: "url_not_allowed",
        paths: vec![CorePath::new(
            0,
            "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[0]",
        )],
        range: None,
    };
    let output = MdEncoder::encode_styled(&doc, &lookup);
    assert_eq!(
        output.markdown,
        "<table>\n<tbody>\n<tr>\n  <td colspan=\"2\">A</td>\n</tr>\n</tbody>\n</table>"
    );
    assert_eq!(output.warnings, vec![loss.clone()]);
    let (markdown, warnings) = MdEncoder::encode_lossy_with_styles(&doc, &lookup).unwrap();
    assert_eq!(markdown, "| A |\n| --- |");
    assert_eq!(warnings, vec![MdWarning::MergedCellsFlattened { merged_cells: 1 }, loss]);
    let inventory = hwpforge::core::field_inventory::FieldInventory::from_sections(doc.sections());
    assert_eq!(
        inventory.fields().iter().find(|f| f.kind() == "HYPERLINK").unwrap().start(),
        "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[0]"
    );
}

// 이것을 실패시키는 것: 식별 순회를 깊이로 자르거나 생략한 표의 URL을 미리 보고하기.
#[test]
fn links_at_render_limits_keep_original_locations() {
    use hwpforge::core::{node_path::CorePath, Control};
    use hwpforge::md::MdWarning;
    let (mut doc, store, images) = md_cases::styled_seed();
    let base = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    let wrap = |p| {
        let mut host = base.clone();
        host.runs = vec![Run::table(
            Table::new(vec![TableRow::new(vec![TableCell::new(
                vec![p],
                HwpUnit::new(8000).unwrap(),
            )])]),
            base.runs[0].char_shape_id,
        )];
        host
    };
    for (tables, styled) in [(31, true), (8, false)] {
        let mut leaf = base.clone();
        leaf.runs = vec![
            Run::control(
                Control::Memo {
                    content: vec![],
                    anchor_runs: vec![rejected_link(&base, "A")],
                    metadata: Default::default(),
                },
                base.runs[0].char_shape_id,
            ),
            rejected_link(&base, "B"),
        ];
        if !styled {
            let mut cut = base.clone();
            cut.runs = vec![rejected_link(&base, "C")];
            leaf.runs.push(wrap(cut).runs.remove(0));
        }
        let mut host = leaf;
        for _ in 0..tables {
            host = wrap(host);
        }
        doc.sections_mut()[0].paragraphs = vec![host];
        let doc = doc.clone().validate().unwrap();
        let lookup = HwpxStyleLookup::new(&store, &images);
        let prefix = format!(
            "paragraphs[0]{}",
            ".runs[0].table.rows[0].cells[0].paragraphs[0]".repeat(tables)
        );
        let paths = vec![
            CorePath::new(0, format!("{prefix}.runs[0].control.memo.anchor[0].runs[0]")),
            CorePath::new(0, format!("{prefix}.runs[1]")),
        ];
        let loss = MdWarning::RepresentationLost {
            kind: "hyperlink",
            reason: "url_not_allowed",
            paths,
            range: None,
        };
        if styled {
            assert_eq!(MdEncoder::encode_styled(&doc, &lookup).warnings, vec![loss]);
        } else {
            assert_eq!(
                MdEncoder::encode_lossy_with_styles(&doc, &lookup).unwrap().1,
                vec![
                    MdWarning::ContainerTooDeep {
                        container: "table",
                        limit: 8,
                        section: 0,
                        paragraph: 0
                    },
                    representation("memo", "omitted", &format!("{prefix}.runs[0]")),
                    loss
                ]
            );
        }
    }
}

// 이것을 실패시키는 것: 원본 색인 구축 자체에서 머리말 링크 손실을 생산하기.
#[test]
fn hidden_headers_do_not_report_rejected_links() {
    use hwpforge::core::section::HeaderFooter;
    let (mut doc, store, images) = md_cases::styled_seed();
    let base = md_cases::text(&doc.sections()[0].paragraphs[4], "BODY");
    let mut hidden = base.clone();
    hidden.runs = vec![rejected_link(&base, "A")];
    doc.sections_mut()[0].paragraphs = vec![base];
    doc.sections_mut()[0].headers = vec![HeaderFooter::all_pages(vec![hidden])];
    let doc = doc.validate().unwrap();
    let lookup = HwpxStyleLookup::new(&store, &images);
    let out = MdEncoder::encode_styled(&doc, &lookup);
    assert_eq!(out.markdown, "BODY");
    assert_eq!(out.warnings, vec![representation("header", "container_omitted", "header")]);
    assert_eq!(
        MdEncoder::encode_lossy_with_styles(&doc, &lookup).unwrap(),
        ("BODY".into(), vec![representation("header", "container_omitted", "header")])
    );
}

// 이것을 실패시키는 것: 중첩 호출 종료 때 바깥 문단의 별칭까지 모두 지우기.
#[test]
fn nested_memo_cleanup_keeps_outer_copy_aliases() {
    use hwpforge::core::{node_path::CorePath, Control};
    use hwpforge::md::MdWarning;
    let (mut doc, store, images) = md_cases::styled_seed();
    let mut base = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    let memo = |runs| {
        Run::control(
            Control::Memo { content: vec![], anchor_runs: runs, metadata: Default::default() },
            base.runs[0].char_shape_id,
        )
    };
    let mut cell = base.clone();
    cell.runs = vec![memo(vec![rejected_link(&base, "A")]), rejected_link(&base, "B")];
    let table = Run::table(
        Table::new(vec![TableRow::new(vec![TableCell::new(
            vec![cell],
            HwpUnit::new(8000).unwrap(),
        )])]),
        base.runs[0].char_shape_id,
    );
    base.runs = vec![memo(vec![]), table, rejected_link(&base, "C")];
    doc.sections_mut()[0].paragraphs = vec![base];
    let doc = doc.validate().unwrap();
    let lookup = HwpxStyleLookup::new(&store, &images);
    let expected=vec![MdWarning::RepresentationLost {kind:"hyperlink",reason:"url_not_allowed",paths:vec![
        CorePath::new(0,"paragraphs[0].runs[1].table.rows[0].cells[0].paragraphs[0].runs[0].control.memo.anchor[0].runs[0]"),
        CorePath::new(0,"paragraphs[0].runs[1].table.rows[0].cells[0].paragraphs[0].runs[1]"),
        CorePath::new(0,"paragraphs[0].runs[2]"),
    ],range:None}];
    let mut memo = representation("memo", "omitted", "paragraphs[0].runs[0]");
    if let MdWarning::RepresentationLost { paths, .. } = &mut memo {
        paths.push(CorePath::new(
            0,
            "paragraphs[0].runs[1].table.rows[0].cells[0].paragraphs[0].runs[0]",
        ));
    }
    let mut lossy_expected = vec![memo];
    lossy_expected.extend(expected.clone());
    assert_eq!(MdEncoder::encode_lossy_with_styles(&doc, &lookup).unwrap().1, lossy_expected);
    assert_eq!(MdEncoder::encode_styled(&doc, &lookup).warnings, expected);
}

// 이것을 실패시키는 것: lossy 미주 본문의 원래 링크 주소를 부모 위치로 바꾸기.
#[test]
fn lossy_endnotes_keep_original_rejected_link_paths() {
    use hwpforge::core::{node_path::CorePath, Control};
    use hwpforge::md::MdWarning;
    let (mut doc, store, images) = md_cases::styled_seed();
    let mut base = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    let mut content = base.clone();
    content.runs = vec![rejected_link(&base, "A")];
    base.runs = vec![Run::control(Control::endnote(vec![content]), base.runs[0].char_shape_id)];
    doc.sections_mut()[0].paragraphs = vec![base];
    let doc = doc.validate().unwrap();
    assert_eq!(
        MdEncoder::encode_lossy_with_styles(&doc, &HwpxStyleLookup::new(&store, &images)).unwrap(),
        (
            "(endnote: A)".into(),
            vec![
                representation("endnote", "container_flattened", "paragraphs[0].runs[0]"),
                MdWarning::RepresentationLost {
                    kind: "hyperlink",
                    reason: "url_not_allowed",
                    paths: vec![CorePath::new(
                        0,
                        "paragraphs[0].runs[0].control.endnote.paragraphs[0].runs[0]"
                    )],
                    range: None
                }
            ]
        )
    );
    let inventory = hwpforge::core::field_inventory::FieldInventory::from_sections(doc.sections());
    assert_eq!(
        inventory.fields().iter().find(|f| f.kind() == "HYPERLINK").unwrap().start(),
        "paragraphs[0].runs[0].control.endnote.paragraphs[0].runs[0]"
    );
}

fn read_url_loss(range: std::ops::Range<usize>) -> hwpforge::md::MdWarning {
    hwpforge::md::MdWarning::RepresentationLost {
        kind: "hyperlink",
        reason: "url_not_allowed",
        paths: vec![],
        range: Some(range),
    }
}

// 이것을 실패시키는 것: 같은 문단 또는 HTML 블록의 모든 링크에 같은 범위를 쓰기.
#[test]
fn rejected_urls_report_each_source_range() {
    const HTML:&str="<table>\n<tbody>\n<tr>\n  <td><a href=\"#x\">A</a> <a href=\"#y\">B</a></td>\n</tr>\n</tbody>\n</table>";
    for (input, texts, title, ranges) in [
        ("[A](#x) [B](#y)", vec!["A B"], None, vec![0..7, 8..15]),
        (HTML, vec!["", "A B"], None, vec![27..40, 46..59]),
        (
            "---\ntitle: 한글\n---\n\n[A](#x) [B](#y)",
            vec!["A B"],
            Some("한글"),
            vec![23..30, 31..38],
        ),
    ] {
        let decoded = hwpforge::md::MdDecoder::decode_with_default(input).unwrap();
        assert_eq!(decoded.warnings, ranges.into_iter().map(read_url_loss).collect::<Vec<_>>());
        assert_eq!(decoded.document.metadata().title.as_deref(), title);
        let mut actual = vec![];
        let mut urls = vec![];
        decoded.document.for_each_paragraph(|p| {
            actual.push(p.text_content());
            for run in &p.runs {
                if let Some(hwpforge::core::Control::Hyperlink { url, .. }) =
                    run.content.as_control()
                {
                    urls.push(url.clone());
                }
            }
        });
        assert_eq!(actual, texts);
        assert_eq!(urls, Vec::<String>::new());
    }
}

// 이것을 실패시키는 것: BOM·front matter 바이트를 원점에서 빼거나 참조 정의 위치를 쓰기.
#[test]
fn link_ranges_use_the_complete_utf8_input() {
    for (input, text, title, range) in [
        ("\u{feff}---\r\ntitle: 한글\r\n---\r\n\r\n[A](#x)\r\n", "A", Some("한글"), 30..37),
        ("[A][r]\n\n[r]: #x\n", "A", None, 0..6),
        ("<a href=\"#x\">A</a>", "A", None, 0..13),
        ("<a\r\n href=\"#x\">A</a>", "A", None, 0..15),
        ("<a href=\"#x?a=1&amp;b=2\">A</a>", "A", None, 0..25),
        ("[](#x)", "", None, 0..6),
    ] {
        let decoded = hwpforge::md::MdDecoder::decode_with_default(input).unwrap();
        assert_eq!(decoded.warnings, vec![read_url_loss(range)]);
        assert_eq!(decoded.document.metadata().title.as_deref(), title);
        assert_eq!(decoded.document.sections()[0].paragraphs[0].text_content(), text);
    }
}

// 이것을 실패시키는 것: HTML 조각 대응 대신 첫 이벤트 원점에 상대 위치를 더하기.
#[test]
fn html_link_ranges_keep_crlf_and_container_indentation() {
    let input="- X\n\n  <table>\r\n  <tbody>\r\n  <tr><td><a href=\"#x\">A</a>\r\n  <a href=\"#y\">B</a></td></tr>\r\n  </tbody>\r\n  </table>\r\n";
    let decoded = hwpforge::md::MdDecoder::decode_with_default(input).unwrap();
    assert_eq!(decoded.warnings, vec![read_url_loss(37..50), read_url_loss(59..72)]);
    let ps = &decoded.document.sections()[0].paragraphs;
    assert_eq!(ps.len(), 2);
    assert_eq!(ps[0].text_content(), "X");
    let table = ps[1].runs[0].content.as_table().unwrap();
    assert_eq!(table.rows.len(), 1);
    assert_eq!(table.rows[0].cells.len(), 1);
    assert_eq!(table.rows[0].cells[0].paragraphs[0].text_content(), "A B");
    assert!(table.rows[0].cells[0].paragraphs[0].runs.iter().all(|r| r.content.is_text()));
    let style =
        decoded.style_registry.get_style("__hwpforge_md_list_continuation_level_0").unwrap();
    assert_eq!(ps[1].para_shape_id, style.para_shape_id);
    assert!(decoded.style_registry.para_shape(ps[0].para_shape_id).unwrap().list.is_some());
}

// 이것을 실패시키는 것: 특정 Markdown 문맥의 링크 사용처 범위를 버리기.
#[test]
fn rejected_link_ranges_follow_each_read_context() {
    for input in ["# [A](#x)", "- [A](#x)", "> [A](#x)", "| [A](#x) |\n| --- |"] {
        let decoded = hwpforge::md::MdDecoder::decode_with_default(input).unwrap();
        assert_eq!(decoded.warnings, vec![read_url_loss(2..9)]);
    }
}

// 이것을 실패시키는 것: 읽기 허용 URL에도 손실 진단을 생산하기.
#[test]
fn allowed_read_links_keep_the_existing_url_policy() {
    for (input, url) in [
        ("[A](https://e.invalid)", "https://e.invalid"),
        ("[A](<https://e.invalid/a b>)", "https://e.invalid/a b"),
    ] {
        let decoded = hwpforge::md::MdDecoder::decode_with_default(input).unwrap();
        assert_eq!(decoded.warnings, vec![]);
        assert_eq!(
            decoded.document.sections()[0].paragraphs[0].runs[0].content.as_control(),
            Some(&hwpforge::core::Control::hyperlink("A", url))
        );
    }
}

// 이것을 실패시키는 것: front matter가 아닌 구분선까지 본문 원점에서 빼기.
#[test]
fn body_origin_keeps_bom_only_and_unrecognized_frontmatter() {
    for (input, range) in [("\u{feff}[A](#x)", 3..10), ("---\n\n[A](#x)", 5..12)] {
        let decoded = hwpforge::md::MdDecoder::decode_with_default(input).unwrap();
        assert_eq!(decoded.warnings, vec![read_url_loss(range)]);
        assert_eq!(decoded.document.metadata().title, None);
    }
}

fn read_comment_loss(range: std::ops::Range<usize>) -> hwpforge::md::MdWarning {
    hwpforge::md::MdWarning::RepresentationLost {
        kind: "html_comment",
        reason: "comment_discarded",
        paths: vec![],
        range: Some(range),
    }
}

// 이것을 실패시키는 것: 일반 주석 진단을 빼거나 HTML 칸에서도 주석을 거부하기.
#[test]
fn ordinary_comments_report_their_own_ranges_in_body_and_cells() {
    for (input, range, texts) in [
        ("A<!-- ordinary -->B", 1..18, vec!["AB"]),
        (
            "<table>\n<tbody>\n<tr><td>A<!-- ordinary -->B</td></tr>\n</tbody>\n</table>",
            25..42,
            vec!["", "AB"],
        ),
    ] {
        let decoded = hwpforge::md::MdDecoder::decode_with_default(input).unwrap();
        assert_eq!(decoded.warnings, vec![read_comment_loss(range)]);
        let mut actual = vec![];
        decoded.document.for_each_paragraph(|p| actual.push(p.text_content()));
        assert_eq!(actual, texts);
        if let Some(table) = decoded.document.sections()[0].paragraphs[0].runs[0].content.as_table()
        {
            assert_eq!(table.rows.len(), 1);
            assert_eq!(table.rows[0].cells.len(), 1);
        }
    }
}

// 이것을 실패시키는 것: 일반 주석 생략을 칸 밖 거부보다 먼저 수행하기.
#[test]
fn comments_between_html_cells_remain_unsupported() {
    let input = "<table>\n<tbody>\n<tr><!-- ordinary --><td>A</td></tr>\n</tbody>\n</table>";
    let error = hwpforge::md::MdDecoder::decode_with_default(input).unwrap_err();
    assert_eq!(error.code(), hwpforge::md::MdErrorCode::UnsupportedStructure);
    assert_eq!(
        format!("{error:?}"),
        "UnsupportedStructure { detail: \"unsupported markdown feature: raw HTML\" }"
    );
}

// 이것을 실패시키는 것: 본문 생략 이력을 다음 정의의 left_out 초기값으로 쓰기.
#[test]
fn body_comment_loss_does_not_admit_an_empty_definition() {
    let error =
        hwpforge::md::MdDecoder::decode_with_default("<!-- ordinary -->\n\nR[^a]\n\n[^a]:\n")
            .unwrap_err();
    assert_eq!(error.code(), hwpforge::md::MdErrorCode::EmptyNoteDefinition);
    assert_eq!(format!("{error:?}"), "EmptyNoteDefinition { label: \"a\" }");
}

// 이것을 실패시키는 것: 앞 정의의 생략 기록을 다음 빈 정의에 재사용하기.
#[test]
fn comment_loss_does_not_leak_to_the_next_definition() {
    let error = hwpforge::md::MdDecoder::decode_with_default(
        "R[^a] S[^b]\n\n[^a]: <!-- ordinary -->\n\n[^b]:\n",
    )
    .unwrap_err();
    assert_eq!(error.code(), hwpforge::md::MdErrorCode::EmptyNoteDefinition);
    assert_eq!(format!("{error:?}"), "EmptyNoteDefinition { label: \"b\" }");
}

// 이것을 실패시키는 것: chart·memo·section을 일반 주석으로 분류하기.
#[test]
fn recognized_comments_keep_their_existing_meaning() {
    use hwpforge::md::{MdDecoder, MdWarning};
    let decoded = MdDecoder::decode_with_default("A<!-- chart -->B<!-- memo: X -->C").unwrap();
    assert_eq!(
        decoded.warnings,
        vec![MdWarning::ContentLost { kind: "chart" }, MdWarning::ContentLost { kind: "memo" }]
    );
    assert_eq!(decoded.document.sections()[0].paragraphs[0].text_content(), "ABC");
    let decoded = MdDecoder::decode_with_default("A\n\n<!-- hwpforge:section -->\n\nB").unwrap();
    assert_eq!(decoded.warnings, vec![]);
    assert_eq!(decoded.document.sections().len(), 2);
    assert_eq!(decoded.document.sections()[0].paragraphs[0].text_content(), "A");
    assert_eq!(decoded.document.sections()[1].paragraphs[0].text_content(), "B");
}

// 이것을 실패시키는 것: 구역 표지의 접두사만 비교해 오타도 구역으로 나누기.
#[test]
fn near_section_markers_are_discarded_without_splitting() {
    let decoded =
        hwpforge::md::MdDecoder::decode_with_default("A\n\n<!-- hwpforge:sectio -->\n\nB").unwrap();
    assert_eq!(decoded.warnings, vec![read_comment_loss(3..27)]);
    assert_eq!(decoded.document.sections().len(), 1);
    assert_eq!(
        decoded.document.sections()[0]
            .paragraphs
            .iter()
            .map(|p| p.text_content())
            .collect::<Vec<_>>(),
        vec!["A", "B"]
    );
}

// 이것을 실패시키는 것: parser 이벤트 대신 원문에서 주석 문자열을 찾아 진단하기.
#[test]
fn escaped_and_code_comments_do_not_create_loss_warnings() {
    for input in ["&lt;!-- ordinary --&gt;", "`<!-- ordinary -->`", "```\n<!-- ordinary -->\n```\n"]
    {
        let decoded = hwpforge::md::MdDecoder::decode_with_default(input).unwrap();
        assert_eq!(decoded.warnings, vec![]);
    }
}

// 이것을 실패시키는 것: 여러 HTML 이벤트를 가로지른 주석의 끝을 첫 조각에서 계산하기.
#[test]
fn multiline_comment_ranges_keep_crlf_and_indentation() {
    for (input, range, texts) in [
        ("A<!-- first\r\nsecond -->B", 1..23, vec!["AB"]),
        ("- X\n\n  <!-- first\r\n  second -->\r\n", 7..31, vec!["X"]),
        ("R[^a]\n\n[^a]: <!-- first\r\n    second -->\n", 13..39, vec!["R", ""]),
        ("<!-- A\n\nB -->", 0..13, vec![""]),
    ] {
        let decoded = hwpforge::md::MdDecoder::decode_with_default(input).unwrap();
        assert_eq!(decoded.warnings, vec![read_comment_loss(range)]);
        let mut actual = vec![];
        decoded.document.for_each_paragraph(|p| actual.push(p.text_content()));
        assert_eq!(actual, texts);
    }
}

fn boundary_paragraphs(base: &hwpforge::core::Paragraph) -> Vec<hwpforge::core::Paragraph> {
    use hwpforge::core::{
        control::{FieldBoundary, FieldStart},
        Control,
    };
    let char_id = base.runs[0].char_shape_id;
    let start = |id: &str| {
        let mut field = FieldStart::default();
        field.id = id.into();
        field.kind = "HYPERLINK".into();
        Run::control(
            Control::FieldBoundary { boundary: FieldBoundary::Start(Box::new(field)) },
            char_id,
        )
    };
    let mut closed = base.clone();
    closed.runs = vec![
        start("closed"),
        Run::text("B", char_id),
        Run::control(
            Control::FieldBoundary {
                boundary: FieldBoundary::End { begin_id: "closed".into(), field_id: String::new() },
            },
            char_id,
        ),
    ];
    let mut open = base.clone();
    open.runs = vec![Run::text("C", char_id), start("open")];
    let mut link = base.clone();
    link.runs = vec![Run::control(Control::hyperlink("A", "#x"), char_id)];
    vec![closed, link, open]
}

fn boundary_document(
    mut doc: hwpforge::core::Document<hwpforge::core::Draft>,
    store: &hwpforge::hwpx::style_store::HwpxStyleStore,
    images: &hwpforge::core::ImageStore,
) -> hwpforge::core::Document<hwpforge::core::Validated> {
    use hwpforge::core::{control::FieldBoundary, field_inventory::FieldInventory, Control};
    use std::io::{Cursor, Read, Write};
    // 끝 없는 경계는 원본 패키지의 증거를 복원해야 Core 검증을 통과합니다.
    let mut paired = doc.clone();
    let open = &mut paired.sections_mut()[0].paragraphs[2];
    open.runs.push(Run::control(
        Control::FieldBoundary {
            boundary: FieldBoundary::End { begin_id: "open".into(), field_id: String::new() },
        },
        open.runs[0].char_shape_id,
    ));
    let bytes =
        hwpforge::hwpx::HwpxEncoder::encode(&paired.validate().unwrap(), store, images).unwrap();
    let mut input = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..input.len() {
        let mut entry = input.by_index(i).unwrap();
        let name = entry.name().unwrap().to_string();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        if name == "Contents/section0.xml" {
            let mut xml = String::from_utf8(bytes).unwrap();
            let start = xml.rfind("<hp:fieldEnd").unwrap();
            let end = start + xml[start..].find("/>").unwrap() + 2;
            xml.replace_range(start..end, "");
            bytes = xml.into_bytes();
        }
        output.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        output.write_all(&bytes).unwrap();
    }
    let source =
        hwpforge::hwpx::HwpxDecoder::decode(&output.finish().unwrap().into_inner()).unwrap();
    let hwpforge::core::RunContent::Control(control) =
        &mut doc.sections_mut()[0].paragraphs[2].runs[1].content
    else {
        unreachable!()
    };
    let Control::FieldBoundary { boundary: FieldBoundary::Start(start) } = control.as_mut() else {
        unreachable!()
    };
    start.unclosed = true;
    FieldInventory::restore_source_provenance(doc.sections_mut(), source.document.sections());
    doc.validate().unwrap()
}

fn assert_boundary_links(styled: bool) {
    use hwpforge::core::node_path::CorePath;
    use hwpforge::md::MdWarning;
    let (mut doc, store, images) = md_cases::styled_seed();
    let base = md_cases::text(&doc.sections()[0].paragraphs[4], "");
    doc.sections_mut()[0].paragraphs = boundary_paragraphs(&base);
    let doc = boundary_document(doc, &store, &images);
    let lookup = HwpxStyleLookup::new(&store, &images);
    let (markdown, warnings) = if styled {
        let output = MdEncoder::encode_styled(&doc, &lookup);
        (output.markdown, output.warnings)
    } else {
        MdEncoder::encode_lossy_with_styles(&doc, &lookup).unwrap()
    };
    assert_eq!(markdown, "B\n\nA\n\nC");
    assert_eq!(
        warnings,
        vec![
            representation("field_boundary", "kind_projected_to_text", "paragraphs[0].runs[0]"),
            MdWarning::RepresentationLost {
                kind: "hyperlink",
                reason: "url_not_allowed",
                paths: vec![CorePath::new(0, "paragraphs[1].runs[0]")],
                range: None,
            },
            representation("field_boundary", "kind_projected_to_text", "paragraphs[2].runs[1]")
        ]
    );
}

// 이것을 실패시키는 것: 실제 Hyperlink 본문만 고르는 조건 제거 · 빈 본문에 직접 색인하기.
#[test]
fn hyperlink_boundaries_keep_styled_output_and_only_folded_link_losses() {
    assert_boundary_links(true);
}

// 이것을 실패시키는 것: 실제 Hyperlink 본문만 고르는 조건 제거 · 빈 본문에 직접 색인하기.
#[test]
fn hyperlink_boundaries_keep_lossy_output_and_only_folded_link_losses() {
    assert_boundary_links(false);
}

fn representation(kind: &'static str, reason: &'static str, path: &str) -> hwpforge::md::MdWarning {
    hwpforge::md::MdWarning::RepresentationLost {
        kind,
        reason,
        paths: vec![hwpforge::core::node_path::CorePath::new(0, path)],
        range: None,
    }
}

// 이것을 실패시키는 것: 중첩 쓰기 배치 경고의 원래 Control 경로를 바깥 문단으로 바꾸기.
#[test]
fn nested_write_warnings_reach_ops_with_original_locations() {
    use hwpforge::core::Control;
    use hwpforge::hwpx::HwpxEncoder;
    use hwpforge::md::{MdDecoder, MdWarning};
    let (mut document, store, images) = md_cases::styled_seed();
    let body = document.sections()[0].paragraphs[4].clone();
    let cs = body.runs[0].char_shape_id;
    let inner = Run::control(Control::endnote(vec![md_cases::text(&body, "INNER")]), cs);
    let mut parent = md_cases::text(&body, "OUTER");
    parent.runs.push(inner);
    let mut host = md_cases::text(&body, "BODY");
    host.runs.push(Run::control(Control::footnote(vec![parent]), cs));
    document.sections_mut()[0].paragraphs = vec![host];
    let bytes = HwpxEncoder::encode(&document.validate().unwrap(), &store, &images).unwrap();
    let output = hwpforge::ops::to_md(&bytes, &Default::default()).unwrap();
    let warnings: Vec<_> = output
        .warnings
        .iter()
        .filter_map(|w| match w {
            hwpforge::ops::OpsWarning::Md(w @ MdWarning::PlacementIncompatible { .. }) => {
                Some(w.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        warnings,
        [MdWarning::PlacementIncompatible {
            construct: "nested_note",
            path: Some(hwpforge::core::node_path::CorePath::new(
                0,
                "paragraphs[0].runs[1].control.footnote.paragraphs[0].runs[1]"
            )),
            range: None
        }]
    );
    let info =
        output.meta().warnings.into_iter().find(|w| w.code == "PLACEMENT_INCOMPATIBLE").unwrap();
    assert!(info.message.contains("paragraphs[0].runs[1].control.footnote.paragraphs[0].runs[1]"));
    assert!(MdDecoder::decode_with_default(&output.markdown).is_ok());
}
