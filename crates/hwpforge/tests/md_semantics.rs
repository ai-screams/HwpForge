#![cfg(feature = "ops-md")]
#[path = "support/md_semantics.rs"]
mod semantics;
use semantics::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn p(text: &str, role: &str) -> Value {
    let paragraph = hwpforge::core::Paragraph::with_runs(
        vec![hwpforge::core::Run::text(text, hwpforge::foundation::CharShapeIndex::new(0))],
        hwpforge::foundation::ParaShapeIndex::new(0),
    );
    let mut value = serde_json::to_value(paragraph).unwrap();
    resolve_references(
        &mut value,
        &BTreeMap::from([(0, json!({"bold":false}))]),
        &BTreeMap::from([(0, json!({}))]),
        &BTreeMap::new(),
        &BTreeMap::new(),
    );
    value["role"] = json!(role);
    value
}

// 이것을 실패시키는 것: 인접 Text 병합을 생략하기.
#[test]
fn normalization_is_idempotent() {
    let mut value = p("A", "Body");
    value["runs"].as_array_mut().unwrap().extend([
        json!({"content":{"Text":"B"},"char_shape_id":{"bold":false}}),
        json!({"content":{"Text":"C"},"char_shape_id":{"bold":false}}),
    ]);
    normalize(&mut value);
    assert_eq!(value, p("ABC", "Body"));
    let once = value.clone();
    normalize(&mut value);
    assert_eq!(value, once);
    let mut cell = json!({"col_span":1,"row_span":1,"paragraphs":[p(" A","Body"),p("B ","Body")]});
    normalize(&mut cell);
    assert_eq!(cell, json!({"col_span":1,"row_span":1,"paragraphs":[p(" A\nB ","Body")]}));
    let once = cell.clone();
    normalize(&mut cell);
    assert_eq!(cell, once);
}
// 이것을 실패시키는 것: 빈 문단 삭제를 필수 손실 목록에 추가하기.
#[test]
fn empty_paragraph_deletion_needs_no_warning() {
    let mut source = json!({"sections":[{"paragraphs":[p("", "Body"),p("A", "Body")]}]});
    assert!(required_losses(&source).is_empty());
    normalize(&mut source);
    assert_eq!(source, json!({"sections":[{"paragraphs":[p("A", "Body")]}]}));
}
// 이것을 실패시키는 것: 빈 문단 제거 때 break 속성도 제거하기.
#[test]
fn empty_paragraph_breaks_remain_observable() {
    for key in ["column_break", "page_break"] {
        let mut paragraph = p("", "Body");
        paragraph[key] = json!(true);
        let mut value = json!({"paragraphs":[paragraph.clone()]});
        normalize(&mut value);
        assert_eq!(value, json!({"paragraphs":[paragraph]}));
    }
}
// 이것을 실패시키는 것: 비교 전에 내부 공백과 탭과 LF를 압축하기.
#[test]
fn text_comparison_keeps_tabs_and_internal_spaces() {
    for text in ["A  B", "A\tB", "A\nB"] {
        let mut value = p(text, "Body");
        normalize(&mut value);
        assert_eq!(
            differences(&p("A B", "Body"), &value),
            [KnownDifference {
                path: "/runs/0/content/Text".into(),
                expected: json!("A B"),
                actual: json!(text)
            }]
        );
    }
}
// 이것을 실패시키는 것: 보호 문맥의 가장자리에도 trim을 적용하기.
#[test]
fn edge_whitespace_normalization_is_context_bound() {
    for (role, expected) in [
        ("Body", "A \t"),
        ("Heading { level: 1, source: ParaShape }", "A"),
        ("ListItem { kind: Bullet, level: 0, checked: None, source: ParaShape }", "A"),
    ] {
        let mut value = p(" \tA \t", role);
        normalize(&mut value);
        assert_eq!(value, p(expected, role), "{role}");
    }
    let mut shape = json!({"TextBox":{"paragraphs":[p(" \tA ","Body"),p(" B \t","Body")]}});
    normalize(&mut shape);
    assert_eq!(shape, json!({"TextBox":{"paragraphs":[p("A ","Body"),p(" B","Body")]}}));
    let mut caption = json!({"caption":{"paragraphs":[p(" \tA \t","Body")]}});
    let original = caption.clone();
    normalize(&mut caption);
    assert_eq!(caption, original);
    let mut note = json!({"Footnote":{"paragraphs":[p(" \tA \t","Body")]}});
    normalize(&mut note);
    assert_eq!(note, json!({"Footnote":{"paragraphs":[p("A","Body")]}}));
    let mut value = p("A ", "Body");
    value["runs"]
        .as_array_mut()
        .unwrap()
        .push(json!({"content":{"Text":" B"},"char_shape_id":{"bold":true}}));
    let original = value.clone();
    normalize(&mut value);
    assert_eq!(value, original);
    let mut nbsp = p("\u{a0}A\u{a0}", "Heading { level: 1, source: ParaShape }");
    let original = nbsp.clone();
    normalize(&mut nbsp);
    assert_eq!(nbsp, original);
}
// 이것을 실패시키는 것: 참조 스타일 값 비교를 생략하기.
#[test]
fn style_references_compare_resolved_values() {
    let mut a = json!({"char_shape_id":1});
    let mut b = json!({"char_shape_id":8});
    let chars = BTreeMap::from([
        (1, json!({"bold":true,"underline_shape":"DoubleWave"})),
        (8, json!({"bold":true,"underline_shape":"DoubleWave"})),
    ]);
    resolve_references(&mut a, &chars, &BTreeMap::new(), &BTreeMap::new(), &BTreeMap::new());
    resolve_references(&mut b, &chars, &BTreeMap::new(), &BTreeMap::new(), &BTreeMap::new());
    assert!(differences(&a, &b).is_empty());
    let mut changed = json!({"char_shape_id":1});
    let other = BTreeMap::from([(1, json!({"bold":true,"underline_shape":"Solid"}))]);
    resolve_references(&mut changed, &other, &BTreeMap::new(), &BTreeMap::new(), &BTreeMap::new());
    assert_eq!(
        differences(&a, &changed),
        [KnownDifference {
            path: "/char_shape_id/underline_shape".into(),
            expected: json!("DoubleWave"),
            actual: json!("Solid")
        }]
    );
    let definitions = BTreeMap::from([
        (2, json!({"alignment":"Left","list":{"bullet_char":"•"}})),
        (7, json!({"alignment":"Left","list":{"bullet_char":"•"}})),
    ]);
    let mut left = json!({"para_shape_id":2});
    let mut right = json!({"para_shape_id":7});
    resolve_references(
        &mut left,
        &BTreeMap::new(),
        &definitions,
        &BTreeMap::new(),
        &BTreeMap::new(),
    );
    resolve_references(
        &mut right,
        &BTreeMap::new(),
        &definitions,
        &BTreeMap::new(),
        &BTreeMap::new(),
    );
    assert_eq!(left, right);
    let mut changed = json!({"para_shape_id":2});
    let different = BTreeMap::from([(2, json!({"alignment":"Right","list":{"bullet_char":"•"}}))]);
    resolve_references(
        &mut changed,
        &BTreeMap::new(),
        &different,
        &BTreeMap::new(),
        &BTreeMap::new(),
    );
    assert_eq!(
        differences(&left, &changed),
        [KnownDifference {
            path: "/para_shape_id/alignment".into(),
            expected: json!("Left"),
            actual: json!("Right")
        }]
    );
}
// 이것을 실패시키는 것: 자산 바이트 비교를 생략하기.
#[test]
fn asset_references_compare_payloads() {
    let mut a = json!({"Image":{"path":"a.png"}});
    let mut b = json!({"Image":{"path":"b.png"}});
    let images = BTreeMap::from([("a.png".into(), vec![1, 2]), ("b.png".into(), vec![1, 2])]);
    resolve_references(&mut a, &BTreeMap::new(), &BTreeMap::new(), &BTreeMap::new(), &images);
    resolve_references(&mut b, &BTreeMap::new(), &BTreeMap::new(), &BTreeMap::new(), &images);
    assert_eq!(a, b);
    let mut changed = json!({"Image":{"path":"a.png"}});
    resolve_references(
        &mut changed,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::from([("a.png".into(), vec![1, 3])]),
    );
    assert_eq!(
        differences(&a, &changed),
        [KnownDifference {
            path: "/Image/path/bytes/1".into(),
            expected: json!(2),
            actual: json!(3)
        }]
    );
}
// 이것을 실패시키는 것: 알려진 사례라는 이유로 비교 전체를 통과시키기.
#[test]
fn known_difference_requires_exact_observation() {
    let a = json!({"title":"A","text":"B"});
    let b = json!({"title":"","text":"B"});
    let allowed =
        vec![KnownDifference { path: "/title".into(), expected: json!("A"), actual: json!("") }];
    assert_eq!(differences(&a, &b), allowed);
    assert_ne!(differences(&a, &a), allowed);
    assert_ne!(differences(&a, &json!({"title":"","text":"C"})), allowed);
    assert_ne!(differences(&a, &json!({"title":"X","text":"B"})), allowed);
}
// 이것을 실패시키는 것: 투영한 뒤에 손실 위치를 수집하기.
#[test]
fn source_loss_is_checked_before_normalization() {
    let source = json!({"sections":[{"headers":{"paragraphs":[p("HEADER","Body")]},"paragraphs":[p("BODY","Body")]}]});
    let losses = required_losses(&source);
    let mut projected = source.clone();
    project_carriers(&mut projected);
    normalize(&mut projected);
    assert_eq!(losses, ["/sections/0/headers"]);
    assert!(required_losses(&projected).is_empty());
}
// 이것을 실패시키는 것: 비교에서 column_break 속성을 제외하기.
#[test]
fn semantic_diff_visits_nested_payloads() {
    let mut source = json!({"sections":[{"paragraphs":[p("A","Body")]}]});
    let original = source.clone();
    source["sections"][0]["paragraphs"][0]["column_break"] = json!(true);
    assert_eq!(
        differences(&original, &source),
        [KnownDifference {
            path: "/sections/0/paragraphs/0/column_break".into(),
            expected: json!(false),
            actual: json!(true)
        }]
    );
    assert_eq!(differences(&json!({}), &json!({"new_field":null})).len(), 1);
}
