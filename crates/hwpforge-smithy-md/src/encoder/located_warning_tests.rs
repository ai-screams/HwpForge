use super::MdWarning;
use hwpforge_core::node_path::CorePath;

// 이것을 실패시키는 것: 경로 구분자를 쉼표로 바꾸기.
#[test]
fn representation_write_display_keeps_paths() {
    let warning = MdWarning::RepresentationLost {
        kind: "hyperlink",
        reason: "url_not_allowed",
        paths: vec![
            CorePath::new(0, "paragraphs[0].runs[0]"),
            CorePath::new(0, "paragraphs[0].runs[2]"),
        ],
        range: None,
    };
    assert_eq!(warning.to_string(), "Markdown write representation lost: kind=hyperlink, reason=url_not_allowed, locations=[section 0: paragraphs[0].runs[0]; section 0: paragraphs[0].runs[2]]");
}

// 이것을 실패시키는 것: 읽기 방향을 write로 표시하기.
#[test]
fn representation_read_display_keeps_range() {
    let warning = MdWarning::RepresentationLost {
        kind: "hyperlink",
        reason: "url_not_allowed",
        paths: vec![],
        range: Some(30..37),
    };
    assert_eq!(warning.to_string(), "Markdown read representation lost: kind=hyperlink, reason=url_not_allowed, locations=[bytes 30..37]");
}

// 이것을 실패시키는 것: relative 경로를 최상위 문단으로 자르기.
#[test]
fn placement_write_display_keeps_nested_path() {
    let warning = MdWarning::PlacementIncompatible {
        construct: "nested_note",
        path: Some(CorePath::new(
            0,
            "paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[0]",
        )),
        range: None,
    };
    assert_eq!(warning.to_string(), "Hancom placement incompatible: construct=nested_note, location=section 0: paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[0]; content retained");
}

// 이것을 실패시키는 것: 범위 끝에서 1을 빼기.
#[test]
fn placement_read_display_keeps_range() {
    let warning = MdWarning::PlacementIncompatible {
        construct: "nested_note",
        path: None,
        range: Some(4..8),
    };
    assert_eq!(warning.to_string(), "Hancom placement incompatible: construct=nested_note, location=bytes 4..8; content retained");
}

// 이것을 실패시키는 것: 표시 위치를 처음 100개로 제한하기.
#[test]
fn representation_display_keeps_all_locations() {
    let paths = (0..1000).map(|i| CorePath::new(0, format!("paragraphs[0].runs[{i}]"))).collect();
    let expected = (0..1000)
        .map(|i| format!("section 0: paragraphs[0].runs[{i}]"))
        .collect::<Vec<_>>()
        .join("; ");
    let warning = MdWarning::RepresentationLost {
        kind: "hyperlink",
        reason: "url_not_allowed",
        paths,
        range: None,
    };
    assert_eq!(warning.to_string(), format!("Markdown write representation lost: kind=hyperlink, reason=url_not_allowed, locations=[{expected}]"));
}

// 이것을 실패시키는 것: 짝짓기 개수 단언을 지우고 공통 길이만 등록하기.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "loss copy occurrence counts or kinds differ")]
fn hyperlink_alias_count_mismatch_is_rejected() {
    super::SourceLosses::default().pair(
        &[(super::SourceId::Control(1), "hyperlink"), (super::SourceId::Control(2), "hyperlink")],
        &[(super::SourceId::Control(3), "hyperlink")],
    );
}

// 이것을 실패시키는 것: 알 수 없는 식별에 빈 위치를 돌려주기.
#[test]
fn unknown_hyperlink_keeps_the_top_paragraph_location() {
    assert_eq!(
        super::SourceLosses::default().path(super::SourceId::Control(1), (0, 0)),
        CorePath::new(0, "paragraphs[0]")
    );
}

// 이것을 실패시키는 것: 이미 방문한 원래 링크를 다시 기록하기.
#[test]
fn repeated_rendering_reports_one_original_link() {
    use hwpforge_core::{Control, PageSettings, Paragraph, Run, Section};
    use hwpforge_foundation::{CharShapeIndex, ParaShapeIndex};
    let sections = vec![Section::with_paragraphs(
        vec![Paragraph::with_runs(
            vec![Run::control(Control::hyperlink("A", "#x"), CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )],
        PageSettings::a4(),
    )];
    let control = sections[0].paragraphs[0].runs[0].content.as_control().unwrap();
    let mut links = super::SourceLosses::new(&sections);
    links.record(control, (0, 0), "hyperlink", "url_not_allowed");
    links.record(control, (0, 0), "hyperlink", "url_not_allowed");
    assert_eq!(
        links.warnings().collect::<Vec<_>>(),
        vec![MdWarning::RepresentationLost {
            kind: "hyperlink",
            reason: "url_not_allowed",
            paths: vec![CorePath::new(0, "paragraphs[0].runs[0]")],
            range: None
        }]
    );
}

// 이것을 실패시키는 것: 식별 순회에 렌더링 깊이 절단을 다시 넣기.
#[test]
fn hyperlink_identity_walk_is_not_render_depth_limited() {
    use hwpforge_core::{Control, Paragraph, Run};
    use hwpforge_foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};
    let char_id = CharShapeIndex::new(0);
    let link = || Run::control(Control::hyperlink("A", "#x"), char_id);
    let mut runs = vec![
        Run::control(
            Control::Memo {
                content: vec![Paragraph::with_runs(vec![link()], ParaShapeIndex::new(0))],
                anchor_runs: vec![link()],
                metadata: Default::default(),
            },
            char_id,
        ),
        link(),
    ];
    for _ in 0..33 {
        runs = vec![Run::control(
            Control::text_box(
                vec![Paragraph::with_runs(runs, ParaShapeIndex::new(0))],
                HwpUnit::new(1000).unwrap(),
                HwpUnit::new(1000).unwrap(),
            ),
            char_id,
        )];
    }
    assert_eq!(super::guard::link_order(&runs).len(), 2);
    let copy = runs.clone();
    let mut links = super::SourceLosses::default();
    assert_eq!(links.alias_copy(&runs, &copy).len(), 69);
}

// 이것을 실패시키는 것: 별칭에서 복제할 때 최종 입력 식별로 풀지 않기.
#[test]
fn hyperlink_aliases_resolve_copies_of_copies() {
    let mut links = super::SourceLosses::default();
    let id = super::SourceId::Control;
    assert_eq!(links.pair(&[(id(1), "hyperlink")], &[(id(2), "hyperlink")]), vec![id(2)]);
    assert_eq!(links.pair(&[(id(2), "hyperlink")], &[(id(3), "hyperlink")]), vec![id(3)]);
    assert_eq!(links.original(id(3)), id(1));
}

// 이것을 실패시키는 것: 원본 색인에 없는 식별도 seen에 넣기 · 같은 문단의 대체 경로 중복 제거 생략.
#[test]
fn unknown_hyperlink_losses_are_deduplicated_within_each_paragraph() {
    let control = hwpforge_core::Control::hyperlink("A", "#x");
    let mut links = super::SourceLosses::default();
    links.record(&control, (0, 0), "hyperlink", "url_not_allowed");
    links.record(&control, (0, 0), "hyperlink", "url_not_allowed");
    links.record(&control, (0, 1), "hyperlink", "url_not_allowed");
    links.record(&control, (0, 1), "hyperlink", "url_not_allowed");
    assert_eq!(
        links.warnings().collect::<Vec<_>>(),
        vec![
            MdWarning::RepresentationLost {
                kind: "hyperlink",
                reason: "url_not_allowed",
                paths: vec![CorePath::new(0, "paragraphs[0]")],
                range: None
            },
            MdWarning::RepresentationLost {
                kind: "hyperlink",
                reason: "url_not_allowed",
                paths: vec![CorePath::new(0, "paragraphs[1]")],
                range: None
            },
        ]
    );
}

// 이것을 실패시키는 것: 묶음 비교에서 종류 또는 이유를 제외하기.
#[test]
fn loss_groups_keep_kind_reason_and_first_record_order() {
    let control = hwpforge_core::Control::hyperlink("A", "#x");
    let mut losses = super::SourceLosses::default();
    losses.record(&control, (0, 0), "hyperlink", "url_not_allowed");
    losses.record(&control, (0, 0), "equation", "omitted");
    losses.record(&control, (0, 0), "text_art", "omitted");
    losses.record(&control, (0, 0), "equation", "kind_projected_to_text");
    losses.record(&control, (0, 0), "equation", "omitted");
    assert_eq!(
        losses.warnings().collect::<Vec<_>>(),
        vec![
            MdWarning::RepresentationLost {
                kind: "hyperlink",
                reason: "url_not_allowed",
                paths: vec![CorePath::new(0, "paragraphs[0]")],
                range: None
            },
            MdWarning::RepresentationLost {
                kind: "equation",
                reason: "omitted",
                paths: vec![CorePath::new(0, "paragraphs[0]")],
                range: None
            },
            MdWarning::RepresentationLost {
                kind: "text_art",
                reason: "omitted",
                paths: vec![CorePath::new(0, "paragraphs[0]")],
                range: None
            },
            MdWarning::RepresentationLost {
                kind: "equation",
                reason: "kind_projected_to_text",
                paths: vec![CorePath::new(0, "paragraphs[0]")],
                range: None
            },
        ]
    );
}

// 이것을 실패시키는 것: 생략 억제 경로를 넣기 전 원본 색인 확인을 제거하기.
#[test]
fn unindexed_omitted_shape_keeps_other_paragraph_losses() {
    use hwpforge_core::{Control, PageSettings, Paragraph, Run, Section};
    use hwpforge_foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};
    let sections = vec![Section::with_paragraphs(
        vec![Paragraph::with_runs(
            vec![Run::control(Control::equation("x"), CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )],
        PageSettings::a4(),
    )];
    let shape = Control::text_box(vec![], HwpUnit::new(1000).unwrap(), HwpUnit::new(1000).unwrap());
    let equation = sections[0].paragraphs[0].runs[0].content.as_control().unwrap();
    let mut losses = super::SourceLosses::new(&sections);
    losses.shape(&shape, (0, 0), false);
    losses.record(equation, (0, 0), "equation", "kind_projected_to_text");
    assert_eq!(
        losses.warnings().collect::<Vec<_>>(),
        vec![
            MdWarning::RepresentationLost {
                kind: "text_box",
                reason: "omitted",
                paths: vec![CorePath::new(0, "paragraphs[0]")],
                range: None,
            },
            MdWarning::RepresentationLost {
                kind: "equation",
                reason: "kind_projected_to_text",
                paths: vec![CorePath::new(0, "paragraphs[0].runs[0]")],
                range: None,
            },
        ]
    );
}
