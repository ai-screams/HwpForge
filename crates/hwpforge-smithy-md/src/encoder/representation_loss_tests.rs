use super::guarded_tests::cases::*;
use super::{MdEncoder, MdWarning};
use hwpforge_core::node_path::CorePath;
use hwpforge_core::{Control, Run};

fn losses(warnings: Vec<MdWarning>) -> Vec<MdWarning> {
    warnings.into_iter().filter(|w| matches!(w, MdWarning::RepresentationLost { .. })).collect()
}
pub(super) fn loss(kind: &'static str, reason: &'static str, path: &str) -> MdWarning {
    MdWarning::RepresentationLost { kind, reason, paths: vec![CorePath::new(0, path)], range: None }
}
fn scalar_cases() -> Vec<(&'static str, Run, &'static str, &'static str, &'static str, &'static str)>
{
    let c = |value: &str| ctrl(serde_yaml::from_str(value).unwrap());
    vec![
        ("equation", ctrl(Control::equation("x")), "kind_projected_to_text", "omitted", "$x$", ""),
        (
            "unknown_control",
            unknown("mystery"),
            "kind_projected_to_text",
            "kind_projected_to_text",
            "`[mystery]`",
            "`[mystery]`",
        ),
        (
            "dutmal",
            ctrl(Control::dutmal("A", "B")),
            "kind_projected_to_text",
            "kind_projected_to_text",
            "A(B)",
            "A(B)",
        ),
        ("compose", compose("A"), "kind_projected_to_text", "kind_projected_to_text", "A", "A"),
        ("cross_ref", cross_ref("A"), "kind_projected_to_text", "kind_projected_to_text", "A", "A"),
        ("field", field("A"), "kind_projected_to_text", "kind_projected_to_text", "A", "A"),
        (
            "path_field",
            c(r#"!PathField {"command": "FileName", "display_text": "A"}"#),
            "kind_projected_to_text",
            "kind_projected_to_text",
            "A",
            "A",
        ),
        (
            "unknown_summary",
            c(r#"!UnknownSummary {"token": "$x", "display_text": "A"}"#),
            "kind_projected_to_text",
            "kind_projected_to_text",
            "A",
            "A",
        ),
        (
            "date_code_field",
            c(r#"!DateCodeField {"is_time_mode": false, "display_text": "A"}"#),
            "kind_projected_to_text",
            "kind_projected_to_text",
            "A",
            "A",
        ),
        (
            "text_art",
            c(
                r#"!TextArt {"text": "A", "shape": "PLAIN", "font_name": "Batang", "font_style": "Regular", "align": "LEFT", "line_spacing": 1, "char_spacing": 1, "width": 1, "height": 1}"#,
            ),
            "kind_projected_to_text",
            "omitted",
            "A",
            "",
        ),
        (
            "auto_number",
            auto_number('.'),
            "kind_projected_to_text",
            "kind_projected_to_text",
            "1\\.",
            "1.",
        ),
        ("bookmark", ctrl(Control::bookmark("A")), "omitted", "omitted", "", ""),
        ("index_mark", ctrl(Control::index_mark("A")), "omitted", "omitted", "", ""),
        (
            "page_number",
            c(
                r#"!PageNumber {"number": {"position": "BottomCenter", "number_format": "Digit", "decoration": "None"}}"#,
            ),
            "omitted",
            "omitted",
            "",
            "",
        ),
        (
            "inline_page_number",
            c(r#"!InlinePageNumber {"kind": "CurrentPage"}"#),
            "omitted",
            "omitted",
            "",
            "",
        ),
        (
            "new_number",
            c(r#"!NewNumber {"kind": "Page", "number": 1}"#),
            "omitted",
            "omitted",
            "",
            "",
        ),
        (
            "page_hiding",
            c(
                r#"!PageHiding {"hide_header": true, "hide_footer": false, "hide_master_page": false, "hide_border": false, "hide_fill": false, "hide_page_num": false}"#,
            ),
            "omitted",
            "omitted",
            "",
            "",
        ),
        (
            "embedded_chart",
            c(
                r#"!EmbeddedChart {"chart_xml": "<chart/>", "ole_bytes": [1], "width": 1, "height": 1}"#,
            ),
            "omitted",
            "omitted",
            "",
            "",
        ),
    ]
}

// 이것을 실패시키는 것: 해당 실제 Control 변형의 기록 분기를 제거하기.
#[test]
fn scalar_representations_report_original_runs() {
    let mut failures = Vec::new();
    for (kind, run, styled_reason, lossy_reason, styled_text, lossy_text) in scalar_cases() {
        let document = doc(vec![body(vec![run])]);
        let styled = MdEncoder::encode_styled(&document, &Styles);
        let (lossy, warnings) = MdEncoder::encode_lossy_with_report(&document).unwrap();
        assert_eq!(styled.markdown, styled_text, "styled {kind} bytes");
        assert_eq!(lossy, lossy_text, "lossy {kind} bytes");
        if losses(styled.warnings) != vec![loss(kind, styled_reason, "paragraphs[0].runs[0]")] {
            failures.push(format!("styled {kind}"));
        }
        if losses(warnings) != vec![loss(kind, lossy_reason, "paragraphs[0].runs[0]")] {
            failures.push(format!("lossy {kind}"));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

// 이것을 실패시키는 것: 중복 판정을 HashSet 대신 Vec::contains로 되돌리기.
#[test]
#[cfg_attr(coverage, ignore = "fixed time bound; the coverage build is instrumented")]
fn repeated_bookmark_losses_are_linear() {
    let document = doc(vec![body((0..100_000).map(|_| ctrl(Control::bookmark("A"))).collect())]);
    let started = std::time::Instant::now();
    let output = MdEncoder::encode_styled(&document, &Styles);
    assert!(started.elapsed() < super::guarded_tests::LINEAR_BOUND, "{:?}", started.elapsed());
    let [MdWarning::RepresentationLost { kind: "bookmark", reason: "omitted", paths, range: None }] =
        output.warnings.as_slice()
    else {
        panic!("{:?}", output.warnings)
    };
    assert_eq!(paths.len(), 100_000);
}

// 뒤늦게 정해지는 손실 n개가 그 사이에 기록된 n개와 번갈아 놓일 때도 한 번의 병합이다.
// 이것을 실패시키는 것: 받아 둔 손실을 하나씩 제자리에 끼워 넣기.
#[test]
#[cfg_attr(coverage, ignore = "fixed time bound; the coverage build is instrumented")]
fn held_losses_merge_in_linear_time() {
    const N: usize = 200_000;
    let path = |name: &str, i: usize| CorePath::new(0, format!("{name}[{i}]"));
    let mut losses = super::SourceLosses::new(&[]);
    let started = std::time::Instant::now();
    let held = (0..N)
        .map(|i| {
            losses.record_path(path("inner", i), (0, 0), "blockquote", "container_flattened");
            (path("outer", i), losses.turn())
        })
        .collect();
    losses.record_held(held, (0, 0), "blockquote", "container_flattened");
    assert!(started.elapsed() < super::guarded_tests::LINEAR_BOUND, "{:?}", started.elapsed());
    let warnings: Vec<_> = losses.warnings().collect();
    let [MdWarning::RepresentationLost { paths, .. }] = warnings.as_slice() else {
        panic!("{}", warnings.len())
    };
    let expected: Vec<_> = (0..N).flat_map(|i| [path("inner", i), path("outer", i)]).collect();
    assert!(*paths == expected);
}

fn group(children: Vec<hwpforge_core::control::GroupChild>) -> Run {
    let mut c: Control =
        serde_yaml::from_str("!Group {children: [], width: 1000, height: 1000}").unwrap();
    if let Control::Group { children: target, .. } = &mut c {
        *target = children;
    }
    ctrl(c)
}
fn with_caption(mut run: Run) -> Run {
    use hwpforge_core::caption::{Caption, CaptionSide};
    let caption = Some(Caption::new(vec![body(vec![t("CAP")])], CaptionSide::Bottom));
    if let hwpforge_core::RunContent::Control(c) = &mut run.content {
        let c = c.as_mut();
        match c {
            Control::TextBox { caption: target, .. }
            | Control::Ellipse { caption: target, .. }
            | Control::Polygon { caption: target, .. }
            | Control::Line { caption: target, .. }
            | Control::Rect { caption: target, .. }
            | Control::Arc { caption: target, .. }
            | Control::Curve { caption: target, .. }
            | Control::ConnectLine { caption: target, .. } => *target = caption,
            _ => panic!("caption owner"),
        }
    }
    run
}
fn container_cases() -> Vec<(&'static str, Run)> {
    use hwpforge_core::control::{GroupChild, ShapePoint};
    use hwpforge_foundation::ArcType;
    let point = ShapePoint::new;
    let polygon = || {
        let mut c = Control::polygon(vec![point(0, 0), point(1000, 0), point(0, 1000)]).unwrap();
        if let Control::Polygon { paragraphs, .. } = &mut c {
            *paragraphs = vec![body(vec![t("BODY")])];
        }
        ctrl(c)
    };
    let nested_box = text_box(vec![body(vec![t("BODY")])]).content.as_control().unwrap().clone();
    vec![
        ("text_box", text_box(vec![body(vec![t("BODY")])])),
        (
            "ellipse",
            ctrl(Control::ellipse_with_text(u(1000), u(1000), vec![body(vec![t("BODY")])])),
        ),
        ("polygon", polygon()),
        ("empty_box", text_box(vec![body(vec![])])),
        ("omitted_box", text_box(vec![body(vec![ctrl(Control::bookmark("A"))])])),
        ("caption_box", with_caption(text_box(vec![body(vec![])]))),
        ("body_caption_box", with_caption(text_box(vec![body(vec![t("BODY")])]))),
        ("line", with_caption(line())),
        ("rect", with_caption(ctrl(Control::rect(u(1000), u(1000)).unwrap()))),
        ("arc", with_caption(ctrl(Control::arc(ArcType::Normal, u(1000), u(1000))))),
        (
            "curve",
            with_caption(ctrl(Control::curve(vec![point(0, 0), point(1000, 1000)]).unwrap())),
        ),
        (
            "connect_line",
            with_caption(ctrl(Control::connect_line(point(0, 0), point(1000, 1000)).unwrap())),
        ),
        ("empty_group", group(vec![])),
        (
            "nested_group",
            group(vec![GroupChild::Shape(
                group(vec![GroupChild::Shape(nested_box)]).content.as_control().unwrap().clone(),
            )]),
        ),
        ("table_caption", captioned(one_cell(body(vec![t("CELL")])), vec![body(vec![t("CAP")])])),
        ("image_caption", image("p.png", Some(vec![body(vec![t("CAP")])]))),
        ("empty_path_caption", image("", Some(vec![body(vec![t("CAP")])]))),
        ("footnote", footnote(vec![body(vec![t("NOTE")])])),
        ("endnote", ctrl(Control::endnote(vec![body(vec![t("NOTE")])]))),
        ("nested_note", footnote(vec![body(vec![footnote(vec![body(vec![t("INNER")])])])])),
        (
            "memo",
            memo(vec![body(vec![
                ctrl(Control::equation("x")),
                ctrl(Control::hyperlink("A", "#x")),
            ])]),
        ),
        ("chart", chart()),
    ]
}

// 이것을 실패시키는 것: 도형 기록·캡션 기록·묶음 진입 기록·메모 억제 중 하나를 제거하기.
#[test]
fn container_losses_keep_bytes_and_ownership() {
    // 이것을 실패시키는 것: 참조한 중첩 자식 정의 채우기를 생략하기.
    let root = "paragraphs[0].runs[0]";
    for (name, run) in container_cases() {
        let (styled_text, lossy_text, styled_losses, lossy_losses) = match name {
            "text_box" | "ellipse" | "polygon" => (
                "BODY",
                "BODY",
                vec![loss(name, "container_flattened", root)],
                vec![loss(name, "container_flattened", root)],
            ),
            "empty_box" | "omitted_box" => (
                "",
                "",
                vec![loss("text_box", "omitted", root)],
                vec![loss("text_box", "omitted", root)],
            ),
            "caption_box" => (
                "CAP",
                "",
                vec![
                    loss(
                        "shape_caption",
                        "container_flattened",
                        "paragraphs[0].runs[0].control.textbox.caption",
                    ),
                    loss("text_box", "container_flattened", root),
                ],
                vec![loss("text_box", "omitted", root)],
            ),
            "body_caption_box" => (
                "BODY CAP",
                "BODY",
                vec![
                    loss(
                        "shape_caption",
                        "container_flattened",
                        "paragraphs[0].runs[0].control.textbox.caption",
                    ),
                    loss("text_box", "container_flattened", root),
                ],
                vec![
                    loss(
                        "shape_caption",
                        "omitted",
                        "paragraphs[0].runs[0].control.textbox.caption",
                    ),
                    loss("text_box", "container_flattened", root),
                ],
            ),
            "line" | "rect" | "arc" | "curve" | "connect_line" => {
                let path = match name {
                    "line" => "paragraphs[0].runs[0].control.line.caption",
                    "rect" => "paragraphs[0].runs[0].control.rect.caption",
                    "arc" => "paragraphs[0].runs[0].control.arc.caption",
                    "curve" => "paragraphs[0].runs[0].control.curve.caption",
                    _ => "paragraphs[0].runs[0].control.connect_line.caption",
                };
                (
                    "CAP",
                    "",
                    vec![
                        loss(name, "omitted", root),
                        loss("shape_caption", "container_flattened", path),
                    ],
                    vec![loss(name, "omitted", root)],
                )
            }
            "empty_group" => {
                ("", "", vec![loss("group", "omitted", root)], vec![loss("group", "omitted", root)])
            }
            "nested_group" => {
                let mut groups = loss("group", "container_flattened", root);
                if let MdWarning::RepresentationLost { paths, .. } = &mut groups {
                    paths.push(CorePath::new(0, "paragraphs[0].runs[0].control.group.children[0]"));
                }
                let expected = vec![
                    groups,
                    loss(
                        "text_box",
                        "container_flattened",
                        "paragraphs[0].runs[0].control.group.children[0].group.children[0]",
                    ),
                ];
                ("BODY", "BODY", expected.clone(), expected)
            }
            "table_caption" => (
                "| CELL |\n| --- |\n\nCAP",
                "| CELL |\n| --- |\n\n\n\nCAP",
                vec![loss(
                    "table_caption",
                    "container_flattened",
                    "paragraphs[0].runs[0].table.caption",
                )],
                vec![loss(
                    "table_caption",
                    "container_flattened",
                    "paragraphs[0].runs[0].table.caption",
                )],
            ),
            "image_caption" => (
                "![p](images/p.png)\n\nCAP",
                "![p](p.png)\n\nCAP",
                vec![loss(
                    "image_caption",
                    "container_flattened",
                    "paragraphs[0].runs[0].image.caption",
                )],
                vec![loss(
                    "image_caption",
                    "container_flattened",
                    "paragraphs[0].runs[0].image.caption",
                )],
            ),
            "empty_path_caption" => (
                "\n\nCAP",
                "CAP",
                vec![loss(
                    "image_caption",
                    "container_flattened",
                    "paragraphs[0].runs[0].image.caption",
                )],
                vec![loss(
                    "image_caption",
                    "container_flattened",
                    "paragraphs[0].runs[0].image.caption",
                )],
            ),
            "footnote" => (
                "[^1]\n\n[^1]: NOTE",
                "(footnote: NOTE)",
                vec![],
                vec![loss("footnote", "container_flattened", root)],
            ),
            "endnote" => (
                "[^e1]\n\n[^e1]: NOTE",
                "(endnote: NOTE)",
                vec![],
                vec![loss("endnote", "container_flattened", root)],
            ),
            "nested_note" => {
                let mut both = loss("footnote", "container_flattened", root);
                if let MdWarning::RepresentationLost { paths, .. } = &mut both {
                    paths.push(CorePath::new(
                        0,
                        "paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[0]",
                    ));
                }
                (
                    "[^1]\n\n[^1]: [^2]\n\n[^2]: INNER",
                    "(footnote: (footnote: INNER))",
                    vec![],
                    vec![both],
                )
            }
            "memo" => ("<!-- memo: $x$A -->", "", vec![], vec![loss("memo", "omitted", root)]),
            "chart" => ("<!-- chart -->", "", vec![], vec![loss("chart", "omitted", root)]),
            _ => panic!("unknown case {name}"),
        };
        let document = doc(vec![body(vec![run])]);
        let styled = MdEncoder::encode_styled(&document, &Styles);
        let (lossy, warnings) = MdEncoder::encode_lossy_with_report(&document).unwrap();
        assert_eq!(styled.markdown, styled_text, "styled {name} bytes");
        assert_eq!(lossy, lossy_text, "lossy {name} bytes");
        assert_eq!(losses(styled.warnings), styled_losses, "styled {name} losses");
        assert_eq!(losses(warnings), lossy_losses, "lossy {name} losses");
    }
}

// 이것을 실패시키는 것: 생략 도형의 자식 기록을 남기거나 runs[1]을 runs[10]의 접두로 취급하기.
#[test]
fn omitted_shapes_suppress_only_descendants() {
    let mut runs = vec![t("A"), text_box(vec![body(vec![ctrl(Control::bookmark("A"))])])];
    runs.extend((2..10).map(|_| t("")));
    runs.push(ctrl(Control::equation("x")));
    let document = doc(vec![body(runs)]);
    let styled = MdEncoder::encode_styled(&document, &Styles);
    let (_, warnings) = MdEncoder::encode_lossy_with_report(&document).unwrap();
    assert_eq!(
        styled.warnings,
        vec![
            loss("text_box", "omitted", "paragraphs[0].runs[1]"),
            loss("equation", "kind_projected_to_text", "paragraphs[0].runs[10]")
        ]
    );
    assert_eq!(
        warnings,
        vec![
            loss("text_box", "omitted", "paragraphs[0].runs[1]"),
            loss("equation", "omitted", "paragraphs[0].runs[10]")
        ]
    );
}

// 이것을 실패시키는 것: 복제 주소를 원래 식별로 풀지 않거나 메모 anchor 전체를 억제하기.
#[test]
fn memo_copies_keep_scalar_shape_and_anchor_sources() {
    let document = doc(vec![body(vec![
        anchored_memo(vec![ctrl(Control::equation("x"))]),
        field("A"),
        text_box(vec![body(vec![ctrl(Control::hyperlink("L", "#x"))])]),
    ])]);
    let styled = MdEncoder::encode_styled(&document, &Styles);
    assert_eq!(styled.markdown, "$x$AL");
    assert_eq!(
        styled.warnings,
        vec![
            loss(
                "equation",
                "kind_projected_to_text",
                "paragraphs[0].runs[0].control.memo.anchor[0].runs[0]"
            ),
            loss("field", "kind_projected_to_text", "paragraphs[0].runs[1]"),
            loss(
                "hyperlink",
                "url_not_allowed",
                "paragraphs[0].runs[2].control.textbox.paragraphs[0].runs[0]"
            ),
            loss("text_box", "container_flattened", "paragraphs[0].runs[2]")
        ]
    );
    let (text, warnings) = MdEncoder::encode_lossy_with_report(&document).unwrap();
    assert_eq!(text, "AL");
    assert_eq!(
        warnings,
        vec![
            loss("memo", "omitted", "paragraphs[0].runs[0]"),
            loss("equation", "omitted", "paragraphs[0].runs[0].control.memo.anchor[0].runs[0]"),
            loss("field", "kind_projected_to_text", "paragraphs[0].runs[1]"),
            loss(
                "hyperlink",
                "url_not_allowed",
                "paragraphs[0].runs[2].control.textbox.paragraphs[0].runs[0]"
            ),
            loss("text_box", "container_flattened", "paragraphs[0].runs[2]")
        ]
    );
}

// 이것을 실패시키는 것: 묶음 자식 앞에 .control을 붙이거나 중첩 묶음 주소를 잃기.
#[test]
fn group_caption_and_nested_box_match_core_flows() {
    use hwpforge_core::control::GroupChild;
    let shape =
        with_caption(text_box(vec![body(vec![t("BODY")])])).content.as_control().unwrap().clone();
    let inner = group(vec![GroupChild::Shape(shape)]).content.as_control().unwrap().clone();
    let document = doc(vec![body(vec![group(vec![GroupChild::Shape(inner)])])]);
    let output = MdEncoder::encode_styled(&document, &Styles);
    assert_eq!(output.markdown, "BODY CAP");
    assert_eq!(
        output.warnings,
        vec![
            MdWarning::RepresentationLost {
                kind: "group",
                reason: "container_flattened",
                paths: vec![
                    CorePath::new(0, "paragraphs[0].runs[0]"),
                    CorePath::new(0, "paragraphs[0].runs[0].control.group.children[0]")
                ],
                range: None
            },
            loss(
                "shape_caption",
                "container_flattened",
                "paragraphs[0].runs[0].control.group.children[0].group.children[0].textbox.caption"
            ),
            loss(
                "text_box",
                "container_flattened",
                "paragraphs[0].runs[0].control.group.children[0].group.children[0]"
            )
        ]
    );
    let mut flows = vec![];
    hwpforge_core::field_inventory::FieldInventory::visit_flows(
        document.sections(),
        |_, _, flow| {
            if let Some(path) = flow.strip_suffix(".paragraphs") {
                flows.push(path.to_owned());
            }
        },
    );
    assert_eq!(
        flows,
        vec![
            "paragraphs[0].runs[0].control.group.children[0].group.children[0].textbox",
            "paragraphs[0].runs[0].control.group.children[0].group.children[0].textbox.caption"
        ]
    );
}

// 이것을 실패시키는 것: annotation을 일반 범위 필드로 세거나 끝 경계도 기록하기.
#[test]
fn field_starts_distinguish_annotations_and_kind_name_collisions() {
    use hwpforge_core::control::{FieldBoundary, FieldStart};
    let start = |annotation| {
        let mut start = FieldStart::default();
        start.id = "A".into();
        start.kind = "HYPERLINK".into();
        start.annotation = annotation;
        ctrl(Control::FieldBoundary { boundary: FieldBoundary::Start(Box::new(start)) })
    };
    let end = || {
        ctrl(Control::FieldBoundary {
            boundary: FieldBoundary::End { begin_id: "A".into(), field_id: String::new() },
        })
    };
    for (annotation, styled_expected, lossy_expected) in [
        (
            None,
            vec![loss("field_boundary", "kind_projected_to_text", "paragraphs[0].runs[0]")],
            vec![loss("field_boundary", "kind_projected_to_text", "paragraphs[0].runs[0]")],
        ),
        (
            Some(vec![body(vec![t("NOTE")])]),
            vec![],
            vec![loss("memo", "omitted", "paragraphs[0].runs[0]")],
        ),
    ] {
        let document = doc(vec![body(vec![start(annotation), end()])]);
        assert_eq!(MdEncoder::encode_styled(&document, &Styles).warnings, styled_expected);
        assert_eq!(MdEncoder::encode_lossy_with_report(&document).unwrap().1, lossy_expected);
    }
}

// 이것을 실패시키는 것: 문단의 page_break를 무시하거나 주석 밖 문단까지 세기.
#[test]
fn page_break_losses_belong_only_to_note_paragraphs() {
    let mut p = body(vec![t("NOTE")]);
    p.page_break = true;
    let mut outside = body(vec![text_box(vec![p.clone()]), footnote(vec![p])]);
    outside.column_break = true;
    let document = doc(vec![outside]);
    let styled = MdEncoder::encode_styled(&document, &Styles);
    assert_eq!(
        styled.warnings,
        vec![
            loss("text_box", "container_flattened", "paragraphs[0].runs[0]"),
            loss(
                "page_break",
                "omitted",
                "paragraphs[0].runs[1].control.footnote.paragraphs[0].page_break"
            )
        ]
    );
    assert_eq!(
        MdEncoder::encode_lossy_with_report(&document).unwrap().1,
        vec![
            loss("text_box", "container_flattened", "paragraphs[0].runs[0]"),
            loss("footnote", "container_flattened", "paragraphs[0].runs[1]"),
            loss(
                "page_break",
                "omitted",
                "paragraphs[0].runs[1].control.footnote.paragraphs[0].page_break"
            )
        ]
    );
}

// 이것을 실패시키는 것: 생략 운반체의 목록을 다시 수집하거나 운반체별 경고를 합치기.
#[test]
fn omitted_furniture_and_memos_represent_internal_lists() {
    use hwpforge_core::section::{HeaderFooter, MasterPage};
    use hwpforge_core::{Document, PageSettings, Section};
    use hwpforge_foundation::ApplyPageType;
    let hidden = || {
        vec![p(
            BULLET,
            vec![
                ctrl(Control::equation("x")),
                ctrl(Control::hyperlink("A", "#x")),
                footnote(vec![body(vec![t("NOTE")])]),
            ],
        )]
    };
    let mut section = Section::with_paragraphs(vec![body(vec![t("BODY")])], PageSettings::a4());
    section.headers = vec![HeaderFooter::all_pages(hidden()), HeaderFooter::all_pages(hidden())];
    section.footers = vec![HeaderFooter::all_pages(hidden())];
    section.master_pages = Some(vec![MasterPage::new(ApplyPageType::Both, hidden())]);
    let mut document = Document::new();
    document.add_section(section);
    let document = document.validate().unwrap();
    let expected = vec![
        loss("header", "container_omitted", "headers[0]"),
        loss("header", "container_omitted", "headers[1]"),
        loss("footer", "container_omitted", "footer"),
        loss("master_page", "container_omitted", "master_pages[0]"),
    ];
    let styled = MdEncoder::encode_styled(&document, &Styles);
    assert_eq!(styled.markdown, "BODY");
    assert_eq!(styled.warnings, expected);
    let (text, warnings) = MdEncoder::encode_lossy_with_styles(&document, &Styles).unwrap();
    assert_eq!(text, "BODY");
    assert_eq!(warnings, expected);
    let document = doc(vec![body(vec![memo(vec![p(BULLET, vec![t("LIST")])])])]);
    assert_eq!(
        MdEncoder::encode_lossy_with_styles(&document, &Styles).unwrap().1,
        vec![loss("memo", "omitted", "paragraphs[0].runs[0]")]
    );
    assert_eq!(
        MdEncoder::encode_styled(&document, &Styles).warnings,
        vec![MdWarning::ListSemanticsLost {
            section: 0,
            path: "paragraphs[0].runs[0].control.memo.paragraphs[0]".into(),
            list: hwpforge_core::ParagraphListRef::Bullet {
                bullet_id: hwpforge_foundation::BulletIndex::new(0),
                level: 0
            },
            reason: "container_projection"
        }]
    );
}

// 이것을 실패시키는 것: 표 깊이 절단 뒤 자식을 방문하거나 문단 없는 캡션을 기록하기.
#[test]
fn undrawn_table_children_and_empty_captions_have_no_detail_losses() {
    use hwpforge_core::caption::{Caption, CaptionSide};
    let mut run = table(one_cell(body(vec![
        ctrl(Control::equation("x")),
        ctrl(Control::hyperlink("A", "#x")),
    ])));
    for _ in 0..8 {
        run = table(one_cell(body(vec![run])));
    }
    let document = doc(vec![body(vec![run])]);
    let (_, warnings) = MdEncoder::encode_lossy_with_report(&document).unwrap();
    assert_eq!(
        warnings,
        vec![MdWarning::ContainerTooDeep {
            container: "table",
            limit: 8,
            section: 0,
            paragraph: 0
        }]
    );
    let mut table_value = one_cell(body(vec![t("CELL")]));
    table_value.caption = Some(Caption::new(vec![], CaptionSide::Bottom));
    let mut raw = hwpforge_core::Document::new();
    raw.add_section(hwpforge_core::Section::with_paragraphs(
        vec![body(vec![table(table_value)])],
        hwpforge_core::PageSettings::a4(),
    ));
    let document = raw.validate().unwrap();
    assert_eq!(MdEncoder::encode_styled(&document, &Styles).warnings, vec![]);
    assert_eq!(MdEncoder::encode_lossy_with_report(&document).unwrap().1, vec![]);
}

// 이것을 실패시키는 것: 직접 남은 중첩 Memo의 생략 기록을 제거하기.
#[test]
fn nested_memo_occurrences_are_distinct_after_expansion() {
    let document = doc(vec![body(vec![anchored_memo(vec![memo(vec![body(vec![t("INNER")])])])])]);
    assert_eq!(MdEncoder::encode_styled(&document, &Styles).warnings, vec![]);
    assert_eq!(
        MdEncoder::encode_lossy_with_report(&document).unwrap().1,
        vec![MdWarning::RepresentationLost {
            kind: "memo",
            reason: "omitted",
            paths: vec![
                CorePath::new(0, "paragraphs[0].runs[0]"),
                CorePath::new(0, "paragraphs[0].runs[0].control.memo.anchor[0].runs[0]")
            ],
            range: None
        }]
    );
}

// 이것을 실패시키는 것: 중첩 주석 배치 경고를 빼거나 메모 안 주석까지 등록하기.
#[test]
fn nested_footnotes_and_memo_notes_have_different_ownership() {
    let inner = || footnote(vec![body(vec![t("INNER")])]);
    let document = doc(vec![body(vec![ctrl(Control::endnote(vec![body(vec![inner()])]))])]);
    assert_eq!(
        MdEncoder::encode_styled(&document, &Styles).warnings,
        vec![MdWarning::PlacementIncompatible {
            construct: "nested_note",
            path: Some(CorePath::new(
                0,
                "paragraphs[0].runs[0].control.endnote.paragraphs[0].runs[0]"
            )),
            range: None
        }]
    );
    let document = doc(vec![body(vec![memo(vec![body(vec![inner()])])])]);
    assert_eq!(MdEncoder::encode_styled(&document, &Styles).warnings, vec![]);
}

// 이것을 실패시키는 것: 길이가 같으면 발생처 종류 검사를 건너뛰기.
#[test]
#[should_panic(expected = "loss copy occurrence counts or kinds differ")]
#[cfg(debug_assertions)]
fn loss_alias_kind_mismatch_is_rejected() {
    use super::SourceId;
    super::SourceLosses::default()
        .pair(&[(SourceId::Control(1), "equation")], &[(SourceId::Control(2), "field")]);
}

// 이것을 실패시키는 것: HTML 칸의 중첩 주석 배치 경고를 제거하기.
#[test]
fn html_note_cells_report_nested_ownership() {
    let document =
        doc(vec![body(vec![footnote(vec![body(vec![table(merged(body(vec![footnote(
            vec![body(vec![t("INNER")])],
        )])))])])])]);
    assert_eq!(MdEncoder::encode_styled(&document,
&Styles).warnings,
vec![MdWarning::PlacementIncompatible { construct: "nested_note", path: Some(CorePath::new(0,"paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[0]")), range: None }]);
}

// 이것을 실패시키는 것: 메모 본문에서 수식·도형·캡션·주석의 세부 손실을 생산하기.
#[test]
fn memo_children_are_represented_by_the_memo_only() {
    let child = body(vec![
        ctrl(Control::equation("x")),
        with_caption(text_box(vec![body(vec![t("BODY")])])),
        captioned(one_cell(body(vec![t("CELL")])), vec![body(vec![t("CAP")])]),
        image("p.png", Some(vec![body(vec![t("CAP")])])),
        footnote(vec![body(vec![t("NOTE")])]),
    ]);
    let document = doc(vec![body(vec![memo(vec![child])])]);
    assert_eq!(MdEncoder::encode_styled(&document, &Styles).warnings, vec![]);
    assert_eq!(
        MdEncoder::encode_lossy_with_report(&document).unwrap().1,
        vec![loss("memo", "omitted", "paragraphs[0].runs[0]")]
    );
}

// 이것을 실패시키는 것: 다른 구역의 운반체까지 기록하거나 본문 묶음과 운반체 순서를 바꾸기.
#[test]
fn body_groups_precede_each_sections_furniture() {
    use hwpforge_core::{section::HeaderFooter, Document, PageSettings, Section};
    let mut document = Document::new();
    for _ in 0..2 {
        let mut section = Section::with_paragraphs(
            vec![body(vec![ctrl(Control::bookmark("A"))])],
            PageSettings::a4(),
        );
        section.headers = vec![HeaderFooter::all_pages(vec![body(vec![])])];
        document.add_section(section);
    }
    let document = document.validate().unwrap();
    let expected = vec![
        loss("bookmark", "omitted", "paragraphs[0].runs[0]"),
        loss("header", "container_omitted", "header"),
        MdWarning::RepresentationLost {
            kind: "bookmark",
            reason: "omitted",
            paths: vec![CorePath::new(1, "paragraphs[0].runs[0]")],
            range: None,
        },
        MdWarning::RepresentationLost {
            kind: "header",
            reason: "container_omitted",
            paths: vec![CorePath::new(1, "header")],
            range: None,
        },
    ];
    assert_eq!(MdEncoder::encode_styled(&document, &Styles).warnings, expected);
    assert_eq!(MdEncoder::encode_lossy_with_report(&document).unwrap().1, expected);
}

// 이것을 실패시키는 것: anchor 하위 글상자의 본문 주소 보충을 건너뛰기.
#[test]
fn memo_anchor_shapes_keep_descendant_sources() {
    let document = doc(vec![body(vec![anchored_memo(vec![text_box(vec![body(vec![ctrl(
        Control::equation("x"),
    )])])])])]);
    assert_eq!(
        MdEncoder::encode_styled(&document, &Styles).warnings,
        vec![loss("equation",
"kind_projected_to_text",
"paragraphs[0].runs[0].control.memo.anchor[0].runs[0].control.textbox.paragraphs[0].runs[0]"),
loss("text_box",
"container_flattened",
"paragraphs[0].runs[0].control.memo.anchor[0].runs[0]")]
    );

    assert_eq!(
        MdEncoder::encode_lossy_with_report(&document).unwrap().1,
        vec![
            loss("memo", "omitted", "paragraphs[0].runs[0]"),
            loss("text_box", "omitted", "paragraphs[0].runs[0].control.memo.anchor[0].runs[0]")
        ]
    );
}

// 이것을 실패시키는 것: 복제의 캡션·주석 문단 식별을 별칭에서 빼기.
#[test]
fn memo_expansion_aliases_captions_and_note_paragraphs() {
    let mut note = body(vec![t("NOTE")]);
    note.page_break = true;
    let document = doc(vec![body(vec![
        memo(vec![]),
        captioned(one_cell(body(vec![t("CELL")])), vec![body(vec![t("CAP")])]),
        image("p.png", Some(vec![body(vec![t("CAP")])])),
        with_caption(text_box(vec![body(vec![t("BODY")])])),
        footnote(vec![note]),
    ])]);
    assert_eq!(
        MdEncoder::encode_styled(&document, &Styles).warnings,
        vec![
            loss("table_caption", "container_flattened", "paragraphs[0].runs[1].table.caption"),
            loss("image_caption", "container_flattened", "paragraphs[0].runs[2].image.caption"),
            loss(
                "shape_caption",
                "container_flattened",
                "paragraphs[0].runs[3].control.textbox.caption"
            ),
            loss("text_box", "container_flattened", "paragraphs[0].runs[3]"),
            loss(
                "page_break",
                "omitted",
                "paragraphs[0].runs[4].control.footnote.paragraphs[0].page_break"
            )
        ]
    );
}

// 이것을 실패시키는 것: 경로를 문자열로 정렬하거나 같은 문단의 다른 이유를 합치기.
#[test]
fn source_order_and_shape_reasons_remain_distinct() {
    let document = doc(vec![body((0..12).map(|_| ctrl(Control::bookmark("A"))).collect())]);
    let expected = vec![MdWarning::RepresentationLost {
        kind: "bookmark",
        reason: "omitted",
        paths: vec![
            CorePath::new(0, "paragraphs[0].runs[0]"),
            CorePath::new(0, "paragraphs[0].runs[1]"),
            CorePath::new(0, "paragraphs[0].runs[2]"),
            CorePath::new(0, "paragraphs[0].runs[3]"),
            CorePath::new(0, "paragraphs[0].runs[4]"),
            CorePath::new(0, "paragraphs[0].runs[5]"),
            CorePath::new(0, "paragraphs[0].runs[6]"),
            CorePath::new(0, "paragraphs[0].runs[7]"),
            CorePath::new(0, "paragraphs[0].runs[8]"),
            CorePath::new(0, "paragraphs[0].runs[9]"),
            CorePath::new(0, "paragraphs[0].runs[10]"),
            CorePath::new(0, "paragraphs[0].runs[11]"),
        ],
        range: None,
    }];
    assert_eq!(MdEncoder::encode_styled(&document, &Styles).warnings, expected);
    assert_eq!(MdEncoder::encode_lossy_with_report(&document).unwrap().1, expected);
    let document =
        doc(vec![body(vec![text_box(vec![body(vec![])]), text_box(vec![body(vec![t("BODY")])])])]);
    let expected = vec![
        loss("text_box", "omitted", "paragraphs[0].runs[0]"),
        loss("text_box", "container_flattened", "paragraphs[0].runs[1]"),
    ];
    assert_eq!(MdEncoder::encode_styled(&document, &Styles).warnings, expected);
    assert_eq!(MdEncoder::encode_lossy_with_report(&document).unwrap().1, expected);
}

fn contexts() -> Vec<(&'static str, hwpforge_core::Document<hwpforge_core::Validated>)> {
    let payload =
        || body(vec![ctrl(Control::equation("x")), field("A"), text_box(vec![body(vec![t("B")])])]);
    vec![
        ("body", doc(vec![payload()])),
        ("heading", doc(vec![p(HEADING, payload().runs.clone())])),
        ("gfm", doc(vec![body(vec![table(one_cell(payload()))])])),
        ("html", doc(vec![body(vec![table(merged(payload()))])])),
        ("footnote", doc(vec![body(vec![footnote(vec![payload()])])])),
        ("endnote", doc(vec![body(vec![ctrl(Control::endnote(vec![payload()]))])])),
        (
            "table_caption",
            doc(vec![body(vec![captioned(one_cell(body(vec![t("CELL")])), vec![payload()])])]),
        ),
        ("image_caption", doc(vec![body(vec![image("p.png", Some(vec![payload()]))])])),
        ("shape_caption", {
            let mut b = text_box(vec![body(vec![t("BOX")])]);
            if let hwpforge_core::RunContent::Control(c) = &mut b.content {
                if let Control::TextBox { caption, .. } = c.as_mut() {
                    *caption = Some(hwpforge_core::caption::Caption::new(
                        vec![payload()],
                        hwpforge_core::caption::CaptionSide::Bottom,
                    ));
                }
            }
            doc(vec![body(vec![b])])
        }),
        ("shape", doc(vec![body(vec![text_box(vec![payload()])])])),
        ("group", {
            let shape = Control::text_box(vec![payload()], u(100), u(100));
            {
                let mut g: Control =
                    serde_yaml::from_str("!Group {children: [], width: 1000, height: 1000}")
                        .unwrap();
                if let Control::Group { children, .. } = &mut g {
                    *children = vec![hwpforge_core::control::GroupChild::Shape(shape)];
                }
                doc(vec![body(vec![ctrl(g)])])
            }
        }),
    ]
}
// 이것을 실패시키는 것: Markdown·HTML·guarded 도형 또는 lossy의 종류 기록을 제거하기.
#[test]
fn rendered_contexts_preserve_bytes_and_report_original_children() {
    for (name, document) in contexts() {
        let (styled_text, lossy_text, styled_losses, lossy_losses) = match name {
            "body" => (
                "$x$AB",
                "AB",
                vec![
                    loss("equation", "kind_projected_to_text", "paragraphs[0].runs[0]"),
                    loss("field", "kind_projected_to_text", "paragraphs[0].runs[1]"),
                    loss("text_box", "container_flattened", "paragraphs[0].runs[2]"),
                ],
                vec![
                    loss("equation", "omitted", "paragraphs[0].runs[0]"),
                    loss("field", "kind_projected_to_text", "paragraphs[0].runs[1]"),
                    loss("text_box", "container_flattened", "paragraphs[0].runs[2]"),
                ],
            ),

            "heading" => (
                "# $x$AB",
                "AB",
                vec![
                    loss("equation", "kind_projected_to_text", "paragraphs[0].runs[0]"),
                    loss("field", "kind_projected_to_text", "paragraphs[0].runs[1]"),
                    loss("text_box", "container_flattened", "paragraphs[0].runs[2]"),
                ],
                vec![
                    loss("equation", "omitted", "paragraphs[0].runs[0]"),
                    loss("field", "kind_projected_to_text", "paragraphs[0].runs[1]"),
                    loss("text_box", "container_flattened", "paragraphs[0].runs[2]"),
                ],
            ),

            "gfm" => (
                "| $x$AB |\n| --- |",
                "| AB |\n| --- |",
                vec![
                    loss(
                        "equation",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[0]",
                    ),
                    loss(
                        "field",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[1]",
                    ),
                    loss(
                        "text_box",
                        "container_flattened",
                        "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[2]",
                    ),
                ],
                vec![
                    loss(
                        "equation",
                        "omitted",
                        "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[0]",
                    ),
                    loss(
                        "field",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[1]",
                    ),
                    loss(
                        "text_box",
                        "container_flattened",
                        "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[2]",
                    ),
                ],
            ),

            "html" => (
                "<table>\n<tbody>\n<tr>\n  <td colspan=\"2\">$x$AB</td>\n</tr>\n</tbody>\n</table>",
                "| AB |\n| --- |",
                vec![
                    loss(
                        "equation",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[0]",
                    ),
                    loss(
                        "field",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[1]",
                    ),
                    loss(
                        "text_box",
                        "container_flattened",
                        "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[2]",
                    ),
                ],
                vec![
                    loss(
                        "equation",
                        "omitted",
                        "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[0]",
                    ),
                    loss(
                        "field",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[1]",
                    ),
                    loss(
                        "text_box",
                        "container_flattened",
                        "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[2]",
                    ),
                ],
            ),

            "footnote" => (
                "[^1]\n\n[^1]: $x$AB",
                "(footnote: AB)",
                vec![
                    loss(
                        "equation",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[0]",
                    ),
                    loss(
                        "field",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[1]",
                    ),
                    loss(
                        "text_box",
                        "container_flattened",
                        "paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[2]",
                    ),
                ],
                vec![
                    loss("footnote", "container_flattened", "paragraphs[0].runs[0]"),
                    loss(
                        "equation",
                        "omitted",
                        "paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[0]",
                    ),
                    loss(
                        "field",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[1]",
                    ),
                    loss(
                        "text_box",
                        "container_flattened",
                        "paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[2]",
                    ),
                ],
            ),

            "endnote" => (
                "[^e1]\n\n[^e1]: $x$AB",
                "(endnote: AB)",
                vec![
                    loss(
                        "equation",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].control.endnote.paragraphs[0].runs[0]",
                    ),
                    loss(
                        "field",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].control.endnote.paragraphs[0].runs[1]",
                    ),
                    loss(
                        "text_box",
                        "container_flattened",
                        "paragraphs[0].runs[0].control.endnote.paragraphs[0].runs[2]",
                    ),
                ],
                vec![
                    loss("endnote", "container_flattened", "paragraphs[0].runs[0]"),
                    loss(
                        "equation",
                        "omitted",
                        "paragraphs[0].runs[0].control.endnote.paragraphs[0].runs[0]",
                    ),
                    loss(
                        "field",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].control.endnote.paragraphs[0].runs[1]",
                    ),
                    loss(
                        "text_box",
                        "container_flattened",
                        "paragraphs[0].runs[0].control.endnote.paragraphs[0].runs[2]",
                    ),
                ],
            ),

            "table_caption" => (
                "| CELL |\n| --- |\n\n$x$AB",
                "| CELL |\n| --- |\n\n\n\nAB",
                vec![
                    loss(
                        "table_caption",
                        "container_flattened",
                        "paragraphs[0].runs[0].table.caption",
                    ),
                    loss(
                        "equation",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].table.caption.paragraphs[0].runs[0]",
                    ),
                    loss(
                        "field",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].table.caption.paragraphs[0].runs[1]",
                    ),
                    loss(
                        "text_box",
                        "container_flattened",
                        "paragraphs[0].runs[0].table.caption.paragraphs[0].runs[2]",
                    ),
                ],
                vec![
                    loss(
                        "table_caption",
                        "container_flattened",
                        "paragraphs[0].runs[0].table.caption",
                    ),
                    loss(
                        "equation",
                        "omitted",
                        "paragraphs[0].runs[0].table.caption.paragraphs[0].runs[0]",
                    ),
                    loss(
                        "field",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].table.caption.paragraphs[0].runs[1]",
                    ),
                    loss(
                        "text_box",
                        "container_flattened",
                        "paragraphs[0].runs[0].table.caption.paragraphs[0].runs[2]",
                    ),
                ],
            ),

            "image_caption" => (
                "![p](images/p.png)\n\n$x$AB",
                "![p](p.png)\n\nAB",
                vec![
                    loss(
                        "image_caption",
                        "container_flattened",
                        "paragraphs[0].runs[0].image.caption",
                    ),
                    loss(
                        "equation",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].image.caption.paragraphs[0].runs[0]",
                    ),
                    loss(
                        "field",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].image.caption.paragraphs[0].runs[1]",
                    ),
                    loss(
                        "text_box",
                        "container_flattened",
                        "paragraphs[0].runs[0].image.caption.paragraphs[0].runs[2]",
                    ),
                ],
                vec![
                    loss(
                        "image_caption",
                        "container_flattened",
                        "paragraphs[0].runs[0].image.caption",
                    ),
                    loss(
                        "equation",
                        "omitted",
                        "paragraphs[0].runs[0].image.caption.paragraphs[0].runs[0]",
                    ),
                    loss(
                        "field",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].image.caption.paragraphs[0].runs[1]",
                    ),
                    loss(
                        "text_box",
                        "container_flattened",
                        "paragraphs[0].runs[0].image.caption.paragraphs[0].runs[2]",
                    ),
                ],
            ),

            "shape_caption" => (
                "BOX $x$AB",
                "BOX",
                vec![
                    loss(
                        "shape_caption",
                        "container_flattened",
                        "paragraphs[0].runs[0].control.textbox.caption",
                    ),
                    loss(
                        "equation",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].control.textbox.caption.paragraphs[0].runs[0]",
                    ),
                    loss(
                        "field",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].control.textbox.caption.paragraphs[0].runs[1]",
                    ),
                    MdWarning::RepresentationLost {
                        kind: "text_box",
                        reason: "container_flattened",
                        paths: vec![CorePath::new(0,
 "paragraphs[0].runs[0].control.textbox.caption.paragraphs[0].runs[2]"),
 CorePath::new(0,
 "paragraphs[0].runs[0]")],
                        range: None,
                    },
                ],
                vec![
                    loss(
                        "shape_caption",
                        "omitted",
                        "paragraphs[0].runs[0].control.textbox.caption",
                    ),
                    loss("text_box", "container_flattened", "paragraphs[0].runs[0]"),
                ],
            ),

            "shape" => (
                "$x$AB",
                "AB",
                vec![
                    loss(
                        "equation",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].control.textbox.paragraphs[0].runs[0]",
                    ),
                    loss(
                        "field",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].control.textbox.paragraphs[0].runs[1]",
                    ),
                    MdWarning::RepresentationLost {
                        kind: "text_box",
                        reason: "container_flattened",
                        paths: vec![
                            CorePath::new(
                                0,
                                "paragraphs[0].runs[0].control.textbox.paragraphs[0].runs[2]",
                            ),
                            CorePath::new(0, "paragraphs[0].runs[0]"),
                        ],
                        range: None,
                    },
                ],
                vec![
                    loss(
                        "equation",
                        "omitted",
                        "paragraphs[0].runs[0].control.textbox.paragraphs[0].runs[0]",
                    ),
                    loss(
                        "field",
                        "kind_projected_to_text",
                        "paragraphs[0].runs[0].control.textbox.paragraphs[0].runs[1]",
                    ),
                    MdWarning::RepresentationLost {
                        kind: "text_box",
                        reason: "container_flattened",
                        paths: vec![
                            CorePath::new(
                                0,
                                "paragraphs[0].runs[0].control.textbox.paragraphs[0].runs[2]",
                            ),
                            CorePath::new(0, "paragraphs[0].runs[0]"),
                        ],
                        range: None,
                    },
                ],
            ),

            "group" => (
                "$x$AB",
                "AB",
                vec![loss("group",
 "container_flattened",
 "paragraphs[0].runs[0]"),
 loss("equation",
 "kind_projected_to_text",
 "paragraphs[0].runs[0].control.group.children[0].textbox.paragraphs[0].runs[0]"),
 loss("field",
 "kind_projected_to_text",
 "paragraphs[0].runs[0].control.group.children[0].textbox.paragraphs[0].runs[1]"),
 MdWarning::RepresentationLost {
 kind: "text_box",
 reason: "container_flattened",
 paths: vec![CorePath::new(0,
 "paragraphs[0].runs[0].control.group.children[0].textbox.paragraphs[0].runs[2]"),
 CorePath::new(0,
 "paragraphs[0].runs[0].control.group.children[0]")],
 range: None }
],
                vec![loss("group",
 "container_flattened",
 "paragraphs[0].runs[0]"),
 loss("equation",
 "omitted",
 "paragraphs[0].runs[0].control.group.children[0].textbox.paragraphs[0].runs[0]"),
 loss("field",
 "kind_projected_to_text",
 "paragraphs[0].runs[0].control.group.children[0].textbox.paragraphs[0].runs[1]"),
 MdWarning::RepresentationLost {
 kind: "text_box",
 reason: "container_flattened",
 paths: vec![CorePath::new(0,
 "paragraphs[0].runs[0].control.group.children[0].textbox.paragraphs[0].runs[2]"),
 CorePath::new(0,
 "paragraphs[0].runs[0].control.group.children[0]")],
 range: None }
],
            ),

            _ => panic!("unknown context {name}"),
        };
        let styled = MdEncoder::encode_styled(&document, &Styles);
        let (lossy, warnings) = MdEncoder::encode_lossy_with_report(&document).unwrap();
        assert_eq!(styled.markdown, styled_text, "styled {name} bytes");
        assert_eq!(lossy, lossy_text, "lossy {name} bytes");
        assert_eq!(losses(styled.warnings), styled_losses, "styled {name} losses");
        assert_eq!(losses(warnings), lossy_losses, "lossy {name} losses");
    }
}

// 이것을 실패시키는 것: lossy의 빈 주석 소속 기록을 생략하거나 인라인 표기를 생략하기.
#[test]
fn lossy_empty_notes_keep_inline_text_and_report_ownership() {
    for (name, run, expected) in [
        ("footnote", footnote(vec![body(vec![t(" \t")])]), "BEFORE(footnote: )AFTER"),
        ("endnote", ctrl(Control::endnote(vec![body(vec![])])), "BEFORE(endnote: )AFTER"),
    ] {
        let document = doc(vec![body(vec![t("BEFORE"), run, t("AFTER")])]);
        let (text, warnings) = MdEncoder::encode_lossy_with_report(&document).unwrap();
        assert_eq!(text, expected, "{name}");
        assert_eq!(
            warnings,
            vec![loss(name, "container_flattened", "paragraphs[0].runs[1]")],
            "{name}"
        );
    }
}

fn empty_scalar_cases() -> Vec<(&'static str, Run)> {
    scalar_cases()
        .into_iter()
        .filter_map(|(kind, mut run, ..)| {
            let hwpforge_core::RunContent::Control(c) = &mut run.content else { return None };
            match c.as_mut() {
                Control::Unknown { tag, .. } => tag.clear(),
                Control::Dutmal { main_text, sub_text, .. } => {
                    main_text.clear();
                    sub_text.clear();
                }
                Control::Compose { compose_text, .. } => compose_text.clear(),
                Control::CrossRef { display_text, .. }
                | Control::Field { display_text, .. }
                | Control::PathField { display_text, .. }
                | Control::UnknownSummary { display_text, .. }
                | Control::DateCodeField { display_text, .. } => display_text.clear(),
                Control::TextArt { text, .. } => text.clear(),
                _ => return None,
            }
            Some((kind, run))
        })
        .collect()
}

// 이것을 실패시키는 것: 표시 글의 유무로 종류 손실을 거르기.
#[test]
fn empty_display_values_still_report_each_representation() {
    let mut missing = Vec::new();
    for (kind, run) in empty_scalar_cases() {
        let (styled_text, lossy_text, lossy_reason) = match kind {
            "unknown_control" => ("`[]`", "`[]`", "kind_projected_to_text"),
            "dutmal" => ("()", "()", "kind_projected_to_text"),
            "compose" => ("", "", "kind_projected_to_text"),
            "cross_ref" => ("\\[ref\\]", "", "kind_projected_to_text"),
            "field" => ("\\_\\_\\_\\_", "", "kind_projected_to_text"),
            "path_field" => ("", "", "kind_projected_to_text"),
            "unknown_summary" => ("", "", "kind_projected_to_text"),
            "date_code_field" => ("", "", "kind_projected_to_text"),
            "text_art" => ("", "", "omitted"),
            _ => panic!("unknown kind {kind}"),
        };
        let document = doc(vec![body(vec![run])]);
        let styled = MdEncoder::encode_styled(&document, &Styles);
        let (text, warnings) = MdEncoder::encode_lossy_with_report(&document).unwrap();
        assert_eq!(styled.markdown, styled_text, "styled {kind}");
        assert_eq!(text, lossy_text, "lossy {kind}");
        if styled.warnings != vec![loss(kind, "kind_projected_to_text", "paragraphs[0].runs[0]")] {
            missing.push(format!("styled {kind}"));
        }
        if warnings != vec![loss(kind, lossy_reason, "paragraphs[0].runs[0]")] {
            missing.push(format!("lossy {kind}"));
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
}

fn note(endnote: bool, paragraphs: Vec<hwpforge_core::Paragraph>) -> Run {
    ctrl(if endnote { Control::endnote(paragraphs) } else { Control::footnote(paragraphs) })
}
fn excluded_note_cases(
    endnote: bool,
) -> Vec<(&'static str, hwpforge_core::Document<hwpforge_core::Validated>)> {
    let wrap = |ps| doc(vec![body(vec![t("BEFORE"), note(endnote, ps), t("AFTER")])]);
    let mut page = body(vec![]);
    page.page_break = true;
    let mut column = body(vec![]);
    column.column_break = true;
    vec![
        ("lf", wrap(vec![body(vec![t("\n")])])),
        ("cr", wrap(vec![body(vec![t("\r")])])),
        ("nbsp", wrap(vec![body(vec![t("\u{a0}")])])),
        ("page", wrap(vec![page])),
        ("column", wrap(vec![column])),
        ("bookmark", wrap(vec![body(vec![ctrl(Control::bookmark("B"))])])),
        ("image", wrap(vec![body(vec![image("", None)])])),
        ("table", wrap(vec![body(vec![table(one_cell(body(vec![t("CELL")])))])])),
        (
            "memo",
            doc(vec![body(vec![memo(vec![body(vec![note(
                endnote,
                vec![body(vec![t(" \t")])],
            )])])])]),
        ),
        (
            "nested",
            doc(vec![body(vec![footnote(vec![body(vec![note(
                endnote,
                vec![body(vec![t(" \t")])],
            )])])])]),
        ),
        (
            "fallback",
            doc(vec![body(vec![
                t("1"),
                compose(". x"),
                note(endnote, vec![body(vec![t(" \t")])]),
                t("AFTER"),
            ])]),
        ),
    ]
}
fn note_contexts(
    endnote: bool,
) -> Vec<(&'static str, hwpforge_core::Document<hwpforge_core::Validated>)> {
    let payload = || body(vec![t("BEFORE"), note(endnote, vec![body(vec![t(" \t")])]), t("AFTER")]);
    vec![
        ("body", doc(vec![payload()])),
        ("heading", doc(vec![p(HEADING, payload().runs.clone())])),
        ("gfm", doc(vec![body(vec![table(one_cell(payload()))])])),
        ("html", doc(vec![body(vec![table(merged(payload()))])])),
        ("footnote", doc(vec![body(vec![footnote(vec![payload()])])])),
        ("endnote", doc(vec![body(vec![ctrl(Control::endnote(vec![payload()]))])])),
        (
            "table_caption",
            doc(vec![body(vec![captioned(one_cell(body(vec![t("CELL")])), vec![payload()])])]),
        ),
        ("image_caption", doc(vec![body(vec![image("p.png", Some(vec![payload()]))])])),
        ("shape_caption", {
            let mut b = text_box(vec![body(vec![t("BOX")])]);
            if let hwpforge_core::RunContent::Control(c) = &mut b.content {
                if let Control::TextBox { caption, .. } = c.as_mut() {
                    *caption = Some(hwpforge_core::caption::Caption::new(
                        vec![payload()],
                        hwpforge_core::caption::CaptionSide::Bottom,
                    ));
                }
            }
            doc(vec![body(vec![b])])
        }),
        ("shape", doc(vec![body(vec![text_box(vec![payload()])])])),
        ("group", {
            let shape = Control::text_box(vec![payload()], u(100), u(100));
            {
                let mut g: Control =
                    serde_yaml::from_str("!Group {children: [], width: 1000, height: 1000}")
                        .unwrap();
                if let Control::Group { children, .. } = &mut g {
                    *children = vec![hwpforge_core::control::GroupChild::Shape(shape)];
                }
                doc(vec![body(vec![ctrl(g)])])
            }
        }),
    ]
}

// 이것을 실패시키는 것: 빈 판정 제거, HTML 판정 누락, 중첩 빈 주석 생략 제외.
#[test]
fn empty_notes_skip_references_in_general_contexts() {
    for end in [false, true] {
        for (name, document) in note_contexts(end) {
            let (text, lossy_text, expected, lossy_expected) = match (end, name) {
                (false,
 "body") => ("BEFOREAFTER",
 "BEFORE(footnote: )AFTER",
 vec![loss("footnote",
 "empty_note",
 "paragraphs[0].runs[1]")],
 vec![loss("footnote",
 "container_flattened",
 "paragraphs[0].runs[1]")]),

                (false,
 "heading") => ("# BEFOREAFTER",
 "BEFORE(footnote: )AFTER",
 vec![loss("footnote",
 "empty_note",
 "paragraphs[0].runs[1]")],
 vec![loss("footnote",
 "container_flattened",
 "paragraphs[0].runs[1]")]),

                (false,
 "gfm") => ("| BEFOREAFTER |\n| --- |",
 "| BEFORE(footnote: )AFTER |\n| --- |",
 vec![loss("footnote",
 "empty_note",
 "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[1]")],
 vec![loss("footnote",
 "container_flattened",
 "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[1]")]),

                (false,
 "html") => ("<table>\n<tbody>\n<tr>\n  <td colspan=\"2\">BEFOREAFTER</td>\n</tr>\n</tbody>\n</table>",
 "| BEFORE(footnote: )AFTER |\n| --- |",
 vec![loss("footnote",
 "empty_note",
 "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[1]")],
 vec![loss("footnote",
 "container_flattened",
 "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[1]")]),

                (false,
 "footnote") => ("[^1]\n\n[^1]: BEFOREAFTER",
 "(footnote: BEFORE(footnote: )AFTER)",
 vec![loss("footnote",
 "empty_note",
 "paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[1]")],
 vec![MdWarning::RepresentationLost {
 kind: "footnote",
 reason: "container_flattened",
 paths: vec![CorePath::new(0,
 "paragraphs[0].runs[0]"),
 CorePath::new(0,
 "paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[1]")],
 range: None }
]),

                (false,
 "endnote") => ("[^e1]\n\n[^e1]: BEFOREAFTER",
 "(endnote: BEFORE(footnote: )AFTER)",
 vec![loss("footnote",
 "empty_note",
 "paragraphs[0].runs[0].control.endnote.paragraphs[0].runs[1]")],
 vec![loss("endnote",
 "container_flattened",
 "paragraphs[0].runs[0]"),
 loss("footnote",
 "container_flattened",
 "paragraphs[0].runs[0].control.endnote.paragraphs[0].runs[1]")]),

                (false,
 "table_caption") => ("| CELL |\n| --- |\n\nBEFOREAFTER",
 "| CELL |\n| --- |\n\n\n\nBEFORE(footnote: )AFTER",
 vec![loss("table_caption",
 "container_flattened",
 "paragraphs[0].runs[0].table.caption"),
 loss("footnote",
 "empty_note",
 "paragraphs[0].runs[0].table.caption.paragraphs[0].runs[1]")],
 vec![loss("table_caption",
 "container_flattened",
 "paragraphs[0].runs[0].table.caption"),
 loss("footnote",
 "container_flattened",
 "paragraphs[0].runs[0].table.caption.paragraphs[0].runs[1]")]),

                (false,
 "image_caption") => ("![p](images/p.png)\n\nBEFOREAFTER",
 "![p](p.png)\n\nBEFORE(footnote: )AFTER",
 vec![loss("image_caption",
 "container_flattened",
 "paragraphs[0].runs[0].image.caption"),
 loss("footnote",
 "empty_note",
 "paragraphs[0].runs[0].image.caption.paragraphs[0].runs[1]")],
 vec![loss("image_caption",
 "container_flattened",
 "paragraphs[0].runs[0].image.caption"),
 loss("footnote",
 "container_flattened",
 "paragraphs[0].runs[0].image.caption.paragraphs[0].runs[1]")]),

                (false,
 "shape_caption") => ("BOX BEFOREAFTER",
 "BOX",
 vec![loss("shape_caption",
 "container_flattened",
 "paragraphs[0].runs[0].control.textbox.caption"),
 loss("footnote",
 "empty_note",
 "paragraphs[0].runs[0].control.textbox.caption.paragraphs[0].runs[1]"),
 loss("text_box",
 "container_flattened",
 "paragraphs[0].runs[0]")],
 vec![loss("shape_caption",
 "omitted",
 "paragraphs[0].runs[0].control.textbox.caption"),
 loss("text_box",
 "container_flattened",
 "paragraphs[0].runs[0]")]),

                (false,
 "shape") => ("BEFOREAFTER",
 "BEFORE(footnote: )AFTER",
 vec![loss("footnote",
 "empty_note",
 "paragraphs[0].runs[0].control.textbox.paragraphs[0].runs[1]"),
 loss("text_box",
 "container_flattened",
 "paragraphs[0].runs[0]")],
 vec![loss("footnote",
 "container_flattened",
 "paragraphs[0].runs[0].control.textbox.paragraphs[0].runs[1]"),
 loss("text_box",
 "container_flattened",
 "paragraphs[0].runs[0]")]),

                (false,
 "group") => ("BEFOREAFTER",
 "BEFORE(footnote: )AFTER",
 vec![loss("group",
 "container_flattened",
 "paragraphs[0].runs[0]"),
 loss("footnote",
 "empty_note",
 "paragraphs[0].runs[0].control.group.children[0].textbox.paragraphs[0].runs[1]"),
 loss("text_box",
 "container_flattened",
 "paragraphs[0].runs[0].control.group.children[0]")],
 vec![loss("group",
 "container_flattened",
 "paragraphs[0].runs[0]"),
 loss("footnote",
 "container_flattened",
 "paragraphs[0].runs[0].control.group.children[0].textbox.paragraphs[0].runs[1]"),
 loss("text_box",
 "container_flattened",
 "paragraphs[0].runs[0].control.group.children[0]")]),

                (true,
 "body") => ("BEFOREAFTER",
 "BEFORE(endnote: )AFTER",
 vec![loss("endnote",
 "empty_note",
 "paragraphs[0].runs[1]")],
 vec![loss("endnote",
 "container_flattened",
 "paragraphs[0].runs[1]")]),

                (true,
 "heading") => ("# BEFOREAFTER",
 "BEFORE(endnote: )AFTER",
 vec![loss("endnote",
 "empty_note",
 "paragraphs[0].runs[1]")],
 vec![loss("endnote",
 "container_flattened",
 "paragraphs[0].runs[1]")]),

                (true,
 "gfm") => ("| BEFOREAFTER |\n| --- |",
 "| BEFORE(endnote: )AFTER |\n| --- |",
 vec![loss("endnote",
 "empty_note",
 "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[1]")],
 vec![loss("endnote",
 "container_flattened",
 "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[1]")]),

                (true,
 "html") => ("<table>\n<tbody>\n<tr>\n  <td colspan=\"2\">BEFOREAFTER</td>\n</tr>\n</tbody>\n</table>",
 "| BEFORE(endnote: )AFTER |\n| --- |",
 vec![loss("endnote",
 "empty_note",
 "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[1]")],
 vec![loss("endnote",
 "container_flattened",
 "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[0].runs[1]")]),

                (true,
 "footnote") => ("[^1]\n\n[^1]: BEFOREAFTER",
 "(footnote: BEFORE(endnote: )AFTER)",
 vec![loss("endnote",
 "empty_note",
 "paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[1]")],
 vec![loss("footnote",
 "container_flattened",
 "paragraphs[0].runs[0]"),
 loss("endnote",
 "container_flattened",
 "paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[1]")]),

                (true,
 "endnote") => ("[^e1]\n\n[^e1]: BEFOREAFTER",
 "(endnote: BEFORE(endnote: )AFTER)",
 vec![loss("endnote",
 "empty_note",
 "paragraphs[0].runs[0].control.endnote.paragraphs[0].runs[1]")],
 vec![MdWarning::RepresentationLost {
 kind: "endnote",
 reason: "container_flattened",
 paths: vec![CorePath::new(0,
 "paragraphs[0].runs[0]"),
 CorePath::new(0,
 "paragraphs[0].runs[0].control.endnote.paragraphs[0].runs[1]")],
 range: None }
]),

                (true,
 "table_caption") => ("| CELL |\n| --- |\n\nBEFOREAFTER",
 "| CELL |\n| --- |\n\n\n\nBEFORE(endnote: )AFTER",
 vec![loss("table_caption",
 "container_flattened",
 "paragraphs[0].runs[0].table.caption"),
 loss("endnote",
 "empty_note",
 "paragraphs[0].runs[0].table.caption.paragraphs[0].runs[1]")],
 vec![loss("table_caption",
 "container_flattened",
 "paragraphs[0].runs[0].table.caption"),
 loss("endnote",
 "container_flattened",
 "paragraphs[0].runs[0].table.caption.paragraphs[0].runs[1]")]),

                (true,
 "image_caption") => ("![p](images/p.png)\n\nBEFOREAFTER",
 "![p](p.png)\n\nBEFORE(endnote: )AFTER",
 vec![loss("image_caption",
 "container_flattened",
 "paragraphs[0].runs[0].image.caption"),
 loss("endnote",
 "empty_note",
 "paragraphs[0].runs[0].image.caption.paragraphs[0].runs[1]")],
 vec![loss("image_caption",
 "container_flattened",
 "paragraphs[0].runs[0].image.caption"),
 loss("endnote",
 "container_flattened",
 "paragraphs[0].runs[0].image.caption.paragraphs[0].runs[1]")]),

                (true,
 "shape_caption") => ("BOX BEFOREAFTER",
 "BOX",
 vec![loss("shape_caption",
 "container_flattened",
 "paragraphs[0].runs[0].control.textbox.caption"),
 loss("endnote",
 "empty_note",
 "paragraphs[0].runs[0].control.textbox.caption.paragraphs[0].runs[1]"),
 loss("text_box",
 "container_flattened",
 "paragraphs[0].runs[0]")],
 vec![loss("shape_caption",
 "omitted",
 "paragraphs[0].runs[0].control.textbox.caption"),
 loss("text_box",
 "container_flattened",
 "paragraphs[0].runs[0]")]),

                (true,
 "shape") => ("BEFOREAFTER",
 "BEFORE(endnote: )AFTER",
 vec![loss("endnote",
 "empty_note",
 "paragraphs[0].runs[0].control.textbox.paragraphs[0].runs[1]"),
 loss("text_box",
 "container_flattened",
 "paragraphs[0].runs[0]")],
 vec![loss("endnote",
 "container_flattened",
 "paragraphs[0].runs[0].control.textbox.paragraphs[0].runs[1]"),
 loss("text_box",
 "container_flattened",
 "paragraphs[0].runs[0]")]),

                (true,
 "group") => ("BEFOREAFTER",
 "BEFORE(endnote: )AFTER",
 vec![loss("group",
 "container_flattened",
 "paragraphs[0].runs[0]"),
 loss("endnote",
 "empty_note",
 "paragraphs[0].runs[0].control.group.children[0].textbox.paragraphs[0].runs[1]"),
 loss("text_box",
 "container_flattened",
 "paragraphs[0].runs[0].control.group.children[0]")],
 vec![loss("group",
 "container_flattened",
 "paragraphs[0].runs[0]"),
 loss("endnote",
 "container_flattened",
 "paragraphs[0].runs[0].control.group.children[0].textbox.paragraphs[0].runs[1]"),
 loss("text_box",
 "container_flattened",
 "paragraphs[0].runs[0].control.group.children[0]")]),

                _ => panic!("unknown note context {end}/{name}"),
            };
            let output = MdEncoder::encode_styled(&document, &Styles);
            assert_eq!(output.markdown, text, "styled {end}/{name}");
            assert_eq!(losses(output.warnings), expected, "styled {end}/{name}");
            let (text, warnings) = MdEncoder::encode_lossy_with_report(&document).unwrap();
            assert_eq!(text, lossy_text, "lossy {end}/{name}");
            assert_eq!(losses(warnings), lossy_expected, "lossy {end}/{name}");
        }
    }
}

// 이것을 실패시키는 것: 빈 배열 허용, break 무시, trim 사용, 비텍스트 run 허용.
#[test]
fn empty_note_depends_on_original_runs_and_breaks() {
    use hwpforge_core::{
        inline::{InlineSegment, InlineTabAttr, InlineText},
        RunContent,
    };
    assert!(!super::empty_note(&[]));
    let mut inline = t("");
    inline.content =
        RunContent::InlineText(InlineText::from_segments([InlineSegment::Plain(" \t".into())]));
    let mut tab = t("");
    tab.content =
        RunContent::InlineText(InlineText::from_segments([InlineSegment::Tab(InlineTabAttr {
            width: u(100),
            leader: 1,
            tab_type: 2,
        })]));
    for paragraph in [
        body(vec![]),
        body(vec![t("")]),
        body(vec![t(" \t")]),
        body(vec![inline]),
        body(vec![tab]),
        body(vec![styled_t("", BOLD)]),
    ] {
        assert!(super::empty_note(&[paragraph.clone(), body(vec![])]));
        for end in [false, true] {
            let document =
                doc(vec![body(vec![t("BEFORE"), note(end, vec![paragraph.clone()]), t("AFTER")])]);
            let output = MdEncoder::encode_styled(&document, &Styles);
            assert_eq!(output.markdown, "BEFOREAFTER");
            assert_eq!(
                output.warnings,
                vec![loss(
                    if end { "endnote" } else { "footnote" },
                    "empty_note",
                    "paragraphs[0].runs[1]"
                )]
            );
        }
    }
    assert!(!super::empty_note(&[body(vec![]), body(vec![t("X")])]));
    assert!(!super::empty_note(&[body(vec![t(""), t("X")])]));
    let mut inline_break = t("");
    inline_break.content =
        RunContent::InlineText(InlineText::from_segments([InlineSegment::Plain("\n".into())]));
    assert!(!super::empty_note(&[body(vec![inline_break])]));
    for text in ["\n", "\r", "\u{a0}", "X"] {
        assert!(!super::empty_note(&[body(vec![t(text)])]), "{text:?}");
    }
    for run in [ctrl(Control::bookmark("B")), image("", None), table(one_cell(body(vec![])))] {
        assert!(!super::empty_note(&[body(vec![run])]));
    }
    let mut page = body(vec![]);
    page.page_break = true;
    assert!(!super::empty_note(&[page]));
    let mut column = body(vec![]);
    column.column_break = true;
    assert!(!super::empty_note(&[column]));
    for end in [false, true] {
        let mut draft = hwpforge_core::Document::new();
        draft.add_section(hwpforge_core::Section::with_paragraphs(
            vec![body(vec![note(end, vec![])])],
            hwpforge_core::PageSettings::a4(),
        ));
        assert!(draft.validate().is_err());
    }
}

// 이것을 실패시키는 것: 판정을 trim으로 바꾸거나 빈 자식만 가진 부모를 생략하지 않기.
#[test]
fn nonempty_original_notes_and_inline_notes_keep_their_bytes() {
    for end in [false, true] {
        for (name, document) in
            excluded_note_cases(end).into_iter().filter(|(name, _)| *name != "fallback")
        {
            let (text, lossy_text, expected, lossy_expected) = match (end, name) {
                (false, "lf") => (
                    "BEFORE[^1]AFTER",
                    "BEFORE(footnote: )AFTER",
                    vec![],
                    vec![loss("footnote", "container_flattened", "paragraphs[0].runs[1]")],
                ),
                (false, "cr") => (
                    "BEFORE[^1]AFTER",
                    "BEFORE(footnote: )AFTER",
                    vec![],
                    vec![loss("footnote", "container_flattened", "paragraphs[0].runs[1]")],
                ),
                (false, "nbsp") => (
                    "BEFORE[^1]AFTER",
                    "BEFORE(footnote: )AFTER",
                    vec![],
                    vec![loss("footnote", "container_flattened", "paragraphs[0].runs[1]")],
                ),
                (false, "page") => (
                    "BEFORE[^1]AFTER",
                    "BEFORE(footnote: )AFTER",
                    vec![loss(
                        "page_break",
                        "omitted",
                        "paragraphs[0].runs[1].control.footnote.paragraphs[0].page_break",
                    )],
                    vec![
                        loss("footnote", "container_flattened", "paragraphs[0].runs[1]"),
                        loss(
                            "page_break",
                            "omitted",
                            "paragraphs[0].runs[1].control.footnote.paragraphs[0].page_break",
                        ),
                    ],
                ),
                (false, "column") => (
                    "BEFORE[^1]AFTER",
                    "BEFORE(footnote: )AFTER",
                    vec![],
                    vec![loss("footnote", "container_flattened", "paragraphs[0].runs[1]")],
                ),
                (false, "bookmark") => (
                    "BEFORE[^1]AFTER",
                    "BEFORE(footnote: )AFTER",
                    vec![loss(
                        "bookmark",
                        "omitted",
                        "paragraphs[0].runs[1].control.footnote.paragraphs[0].runs[0]",
                    )],
                    vec![
                        loss("footnote", "container_flattened", "paragraphs[0].runs[1]"),
                        loss(
                            "bookmark",
                            "omitted",
                            "paragraphs[0].runs[1].control.footnote.paragraphs[0].runs[0]",
                        ),
                    ],
                ),
                (false, "image") => (
                    "BEFORE[^1]AFTER",
                    "BEFORE(footnote: )AFTER",
                    vec![],
                    vec![loss("footnote", "container_flattened", "paragraphs[0].runs[1]")],
                ),
                (false, "table") => (
                    "BEFORE[^1]AFTER\n\n[^1]: | CELL |\n    | --- |",
                    "BEFORE(footnote: \n\n| CELL |\n| --- |\n\n)AFTER",
                    vec![],
                    vec![loss("footnote", "container_flattened", "paragraphs[0].runs[1]")],
                ),
                (false, "memo") => (
                    "<!-- memo: (주: ) -->",
                    "",
                    vec![],
                    vec![loss("memo", "omitted", "paragraphs[0].runs[0]")],
                ),
                (false, "nested") => (
                    "",
                    "(footnote: (footnote: ))",
                    vec![loss("footnote", "empty_note", "paragraphs[0].runs[0]")],
                    vec![MdWarning::RepresentationLost {
                        kind: "footnote",
                        reason: "container_flattened",
                        paths: vec![
                            CorePath::new(0, "paragraphs[0].runs[0]"),
                            CorePath::new(
                                0,
                                "paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[0]",
                            ),
                        ],
                        range: None,
                    }],
                ),
                (true, "lf") => (
                    "BEFORE[^e1]AFTER",
                    "BEFORE(endnote: )AFTER",
                    vec![],
                    vec![loss("endnote", "container_flattened", "paragraphs[0].runs[1]")],
                ),
                (true, "cr") => (
                    "BEFORE[^e1]AFTER",
                    "BEFORE(endnote: )AFTER",
                    vec![],
                    vec![loss("endnote", "container_flattened", "paragraphs[0].runs[1]")],
                ),
                (true, "nbsp") => (
                    "BEFORE[^e1]AFTER",
                    "BEFORE(endnote: )AFTER",
                    vec![],
                    vec![loss("endnote", "container_flattened", "paragraphs[0].runs[1]")],
                ),
                (true, "page") => (
                    "BEFORE[^e1]AFTER",
                    "BEFORE(endnote: )AFTER",
                    vec![loss(
                        "page_break",
                        "omitted",
                        "paragraphs[0].runs[1].control.endnote.paragraphs[0].page_break",
                    )],
                    vec![
                        loss("endnote", "container_flattened", "paragraphs[0].runs[1]"),
                        loss(
                            "page_break",
                            "omitted",
                            "paragraphs[0].runs[1].control.endnote.paragraphs[0].page_break",
                        ),
                    ],
                ),
                (true, "column") => (
                    "BEFORE[^e1]AFTER",
                    "BEFORE(endnote: )AFTER",
                    vec![],
                    vec![loss("endnote", "container_flattened", "paragraphs[0].runs[1]")],
                ),
                (true, "bookmark") => (
                    "BEFORE[^e1]AFTER",
                    "BEFORE(endnote: )AFTER",
                    vec![loss(
                        "bookmark",
                        "omitted",
                        "paragraphs[0].runs[1].control.endnote.paragraphs[0].runs[0]",
                    )],
                    vec![
                        loss("endnote", "container_flattened", "paragraphs[0].runs[1]"),
                        loss(
                            "bookmark",
                            "omitted",
                            "paragraphs[0].runs[1].control.endnote.paragraphs[0].runs[0]",
                        ),
                    ],
                ),
                (true, "image") => (
                    "BEFORE[^e1]AFTER",
                    "BEFORE(endnote: )AFTER",
                    vec![],
                    vec![loss("endnote", "container_flattened", "paragraphs[0].runs[1]")],
                ),
                (true, "table") => (
                    "BEFORE[^e1]AFTER\n\n[^e1]: | CELL |\n    | --- |",
                    "BEFORE(endnote: \n\n| CELL |\n| --- |\n\n)AFTER",
                    vec![],
                    vec![loss("endnote", "container_flattened", "paragraphs[0].runs[1]")],
                ),
                (true, "memo") => (
                    "<!-- memo: (주: ) -->",
                    "",
                    vec![],
                    vec![loss("memo", "omitted", "paragraphs[0].runs[0]")],
                ),
                (true, "nested") => (
                    "",
                    "(footnote: (endnote: ))",
                    vec![loss("footnote", "empty_note", "paragraphs[0].runs[0]")],
                    vec![
                        loss("footnote", "container_flattened", "paragraphs[0].runs[0]"),
                        loss(
                            "endnote",
                            "container_flattened",
                            "paragraphs[0].runs[0].control.footnote.paragraphs[0].runs[0]",
                        ),
                    ],
                ),
                _ => panic!("unknown exclusion {end}/{name}"),
            };
            let output = MdEncoder::encode_styled(&document, &Styles);
            assert_eq!(output.markdown, text, "styled {end}/{name}");
            assert_eq!(losses(output.warnings), expected, "styled {end}/{name}");
            let (text, warnings) = MdEncoder::encode_lossy_with_report(&document).unwrap();
            assert_eq!(text, lossy_text, "lossy {end}/{name}");
            assert_eq!(losses(warnings), lossy_expected, "lossy {end}/{name}");
        }
    }
}

// 이것을 실패시키는 것: 빈 주석을 collector에 넣거나 각주·미주 카운터를 공유하기.
#[test]
fn empty_notes_do_not_consume_independent_numbers() {
    for (end, expected) in
        [(false, "BEFORE[^1]AFTER\n\n[^1]: NOTE"), (true, "BEFORE[^e1]AFTER\n\n[^e1]: NOTE")]
    {
        let document = doc(vec![body(vec![
            t("BEFORE"),
            note(end, vec![body(vec![])]),
            note(end, vec![body(vec![t("NOTE")])]),
            t("AFTER"),
        ])]);
        let out = MdEncoder::encode_styled(&document, &Styles);
        assert_eq!(out.markdown, expected);
        assert_eq!(
            out.warnings,
            vec![loss(
                if end { "endnote" } else { "footnote" },
                "empty_note",
                "paragraphs[0].runs[1]"
            )]
        );
    }
    let document = doc(vec![body(vec![
        t("BEFORE"),
        note(false, vec![body(vec![])]),
        note(true, vec![body(vec![])]),
        note(true, vec![body(vec![t("END")])]),
        note(false, vec![body(vec![t("NOTE")])]),
        t("AFTER"),
    ])]);
    let out = MdEncoder::encode_styled(&document, &Styles);
    assert_eq!(out.markdown, "BEFORE[^e1][^1]AFTER\n\n[^1]: NOTE\n\n[^e1]: END");
    assert_eq!(
        out.warnings,
        vec![
            loss("footnote", "empty_note", "paragraphs[0].runs[1]"),
            loss("endnote", "empty_note", "paragraphs[0].runs[2]")
        ]
    );
    let document = doc(vec![body(vec![
        t("BEFORE"),
        note(false, vec![body(vec![])]),
        note(true, vec![body(vec![])]),
        note(false, vec![body(vec![t("NOTE")])]),
        note(true, vec![body(vec![t("END")])]),
        t("AFTER"),
    ])]);
    let out = MdEncoder::encode_styled(&document, &Styles);
    assert_eq!(out.markdown, "BEFORE[^1][^e1]AFTER\n\n[^1]: NOTE\n\n[^e1]: END");
    assert_eq!(
        out.warnings,
        vec![
            loss("footnote", "empty_note", "paragraphs[0].runs[1]"),
            loss("endnote", "empty_note", "paragraphs[0].runs[2]")
        ]
    );
}

// 이것을 실패시키는 것: fallback에서 빈 표식을 본문으로 재순회하거나 빈 조각도 출력하기.
#[test]
fn fallback_does_not_reinsert_omitted_empty_notes() {
    struct EmptyMark;
    impl super::guard::Keeper for EmptyMark {
        fn picture(&mut self, _: &hwpforge_core::image::Image) -> Option<super::markup::Md> {
            None
        }
        fn link(&mut self, _: &Control, _: &str, _: &str) -> Option<super::markup::Md> {
            None
        }
        fn note(&mut self, _: &Control) -> Option<super::markup::Md> {
            Some(super::markup::Md::new())
        }
    }
    let paragraph = body(vec![footnote(vec![body(vec![])]), text_box(vec![body(vec![t("X")])])]);
    let pieces = super::guard::fallback_markdown(&[paragraph], 0, true, &mut EmptyMark);
    assert_eq!(
        pieces.into_iter().map(super::markup::Md::into_string).collect::<Vec<_>>(),
        vec!["X"]
    );

    for end in [false, true] {
        let document = doc(vec![body(vec![
            t("1"),
            compose(". x"),
            note(end, vec![body(vec![t(" \t")])]),
            t("AFTER"),
        ])]);
        let out = MdEncoder::encode_styled(&document, &Styles);
        assert_eq!(out.markdown, "1\\. xAFTER");
        assert_eq!(
            out.warnings,
            vec![
                MdWarning::MarkupWrittenAsText { section: 0, paragraph: 0 },
                loss("compose", "kind_projected_to_text", "paragraphs[0].runs[1]"),
                loss(
                    if end { "endnote" } else { "footnote" },
                    "empty_note",
                    "paragraphs[0].runs[2]"
                )
            ]
        );
    }
}

// 이것을 실패시키는 것: 자식 주석을 내용 검사 없이 항상 빈 것으로 보기.
#[test]
fn recursive_empty_notes_keep_content_and_break_boundaries() {
    let child = |p| note(false, vec![p]);
    let parent = |runs| vec![body(runs)];
    assert!(super::empty_note(&parent(vec![child(body(vec![t(" \t")]))])));
    assert!(!super::empty_note(&parent(vec![child(body(vec![])), t("X")])));
    assert!(!super::empty_note(&parent(vec![child(body(vec![t("X")]))])));
    for raw in ["\n", "\r"] {
        assert!(!super::empty_note(&parent(vec![child(body(vec![t(raw)]))])));
    }
    let mut page = body(vec![]);
    page.page_break = true;
    let mut column = body(vec![]);
    column.column_break = true;
    for p in [page, column] {
        assert!(!super::empty_note(&parent(vec![child(p)])));
    }
}
