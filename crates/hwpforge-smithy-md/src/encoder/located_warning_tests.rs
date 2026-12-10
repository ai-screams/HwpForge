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
