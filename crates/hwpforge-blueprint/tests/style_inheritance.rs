//! Shape inheritance keeps style identity and declaration order independent.

use std::collections::HashMap;

use hwpforge_blueprint::{
    error::BlueprintError, inheritance::resolve_template, registry::StyleRegistry,
    template::Template,
};

fn template(styles: &str) -> Template {
    Template::from_yaml(&format!("meta: {{name: sample}}\nstyles:\n{styles}")).unwrap()
}

fn local() -> Template {
    template(
        r#"
  child:
    based_on: parent
  parent:
    char_shape: {font: Arial, size: 12pt}
    para_shape: {alignment: Center}
"#,
    )
}

fn assert_error(input: &Template, expected_name: &str, expected_field: &str) {
    for result in [
        resolve_template(input, &HashMap::new()).map(|_| ()),
        StyleRegistry::from_template(input).map(|_| ()),
    ] {
        let error = result.unwrap_err();
        assert_eq!(error.blueprint_code().to_string(), "E3006");
        let BlueprintError::StyleResolution { style_name, field } = error else {
            panic!("예상하지 않은 오류: {error:?}");
        };
        assert_eq!(style_name, expected_name);
        assert_eq!(field, expected_field);
    }
}

#[test]
fn missing_parent_is_reported_by_both_entry_points() {
    // 이것을 실패시키는 것: 부모 부재를 무시하거나 직접 registry 해석을 생략.
    let input = template("  child: {based_on: missing, char_shape: {font: Arial, size: 10pt}}\n");
    assert_error(&input, "child", "based_on: unknown parent 'missing'");
}

#[test]
fn local_resolution_inherits_shapes_without_reordering() {
    // 이것을 실패시키는 것: 로컬 해석 생략, 미해석 스타일 건너뛰기,
    // 올바른 부모·루트를 거절하거나 경로·명시값 판정을 뒤집음.
    let input = local();
    let resolved = resolve_template(&input, &HashMap::new()).unwrap();
    let registry = StyleRegistry::from_template(&resolved).unwrap();
    let entry = registry.get_style("child").unwrap();
    assert_eq!(registry.char_shape(entry.char_shape_id).unwrap().size.as_i32(), 1200);
    let style = resolved.styles.get("child").unwrap();
    assert_eq!(style.based_on, None);
    assert_eq!(style.char_shape.as_ref().unwrap().font.as_deref(), Some("Arial"));
    assert_eq!(
        style.para_shape.as_ref().unwrap().alignment,
        Some(hwpforge_foundation::Alignment::Center)
    );
}

#[test]
fn direct_registry_resolves_local_shapes_and_preserves_input() {
    // 이것을 실패시키는 것: 직접 registry 진입점의 공용 해석 호출을 생략.
    let input = local();
    let before = input.clone();
    let bytes = serde_json::to_vec(&input).unwrap();
    let registry = StyleRegistry::from_template(&input).unwrap();
    let actual: Vec<_> = registry
        .style_entries()
        .iter()
        .map(|(name, entry)| {
            (
                name.as_str(),
                entry.style_ref().get(),
                entry.char_shape_id.get(),
                entry.para_shape_id.get(),
                entry.font_id.get(),
            )
        })
        .collect();
    assert_eq!(actual, [("child", 0, 0, 0, 0), ("parent", 1, 1, 1, 0)]);
    for name in ["child", "parent"] {
        let entry = registry.get_style(name).unwrap();
        let chars = registry.char_shape(entry.char_shape_id).unwrap();
        let para = registry.para_shape(entry.para_shape_id).unwrap();
        assert_eq!(chars.font, "Arial");
        assert_eq!(chars.size.as_i32(), 1200);
        assert_eq!(para.alignment, hwpforge_foundation::Alignment::Center);
    }
    assert_eq!(input, before);
    assert_eq!(serde_json::to_vec(&input).unwrap(), bytes);
    assert_eq!(input.styles.get("child").unwrap().based_on.as_deref(), Some("parent"));
}

#[test]
fn explicit_character_fields_override_individually() {
    // 이것을 실패시키는 것: 자식 글자 모양 전체로 교체하거나 false를 무시.
    let input = template(
        r#"
  child:
    based_on: parent
    char_shape: {size: 9pt, bold: false}
  parent:
    char_shape: {font: Arial, size: 12pt, bold: true, italic: true}
"#,
    );
    let registry = StyleRegistry::from_template(&input).unwrap();
    let entry = registry.get_style("child").unwrap();
    let chars = registry.char_shape(entry.char_shape_id).unwrap();
    assert_eq!(chars.font, "Arial");
    assert_eq!(chars.size.as_i32(), 900);
    assert!(!chars.bold);
    assert!(chars.italic);
}

#[test]
fn explicit_paragraph_spacing_preserves_parent_before_and_child_zero() {
    // 이것을 실패시키는 것: spacing 전체를 자식 값으로 교체하거나 0을 무시.
    let input = template(
        r#"
  child:
    based_on: parent
    para_shape: {spacing: {after: 0pt}}
  parent:
    char_shape: {font: Arial, size: 12pt}
    para_shape: {spacing: {before: 2pt, after: 4pt}}
"#,
    );
    let registry = StyleRegistry::from_template(&input).unwrap();
    let entry = registry.get_style("child").unwrap();
    let para = registry.para_shape(entry.para_shape_id).unwrap();
    assert_eq!(para.space_before.as_i32(), 200);
    assert_eq!(para.space_after.as_i32(), 0);
}

#[test]
fn nested_shadow_line_spacing_and_indentation_merge_by_field() {
    // 이것을 실패시키는 것: 그림자·줄 간격·들여쓰기의 중첩값 전체를 교체.
    let input = template(
        r##"
  child:
    based_on: parent
    char_shape: {shadow: {color: '#00FF00'}}
    para_shape:
      line_spacing: {value: '130%'}
      indent: {first_line: 0pt}
  parent:
    char_shape:
      font: Arial
      size: 12pt
      shadow: {kind: continuous, color: '#123456', offset_x: -3, offset_y: 4}
    para_shape:
      line_spacing: {spacing_type: Fixed, value: '200%'}
      indent: {left: 2pt, right: 4pt, first_line: 1pt}
"##,
    );
    let registry = StyleRegistry::from_template(&input).unwrap();
    let entry = registry.get_style("child").unwrap();
    let chars = registry.char_shape(entry.char_shape_id).unwrap();
    let para = registry.para_shape(entry.para_shape_id).unwrap();
    assert_eq!(chars.shadow.kind(), hwpforge_foundation::ShadowType::Continuous);
    assert_eq!(chars.shadow.color(), Some(hwpforge_foundation::Color::from_rgb(0, 255, 0)));
    assert_eq!(chars.shadow.offset_x().get(), -3);
    assert_eq!(chars.shadow.offset_y().get(), 4);
    assert_eq!(para.line_spacing_type, hwpforge_foundation::LineSpacingType::Fixed);
    assert_eq!(para.line_spacing_value, 130.0);
    assert_eq!(para.indent_left.as_i32(), 200);
    assert_eq!(para.indent_right.as_i32(), 400);
    assert_eq!(para.indent_first_line.as_i32(), 0);
}

#[test]
fn explicit_shadow_color_none_clears_parent_color() {
    // 이것을 실패시키는 것: Some(None)을 미지정으로 취급.
    let input = template(
        r##"
  child:
    based_on: parent
    char_shape: {shadow: {color: none}}
  parent:
    char_shape: {font: Arial, size: 12pt, shadow: {color: '#123456'}}
"##,
    );
    let registry = StyleRegistry::from_template(&input).unwrap();
    let entry = registry.get_style("child").unwrap();
    assert_eq!(registry.char_shape(entry.char_shape_id).unwrap().shadow.color(), None);
}

#[test]
fn intermediate_parent_overrides_grandparent_before_child() {
    // 이것을 실패시키는 것: 중간 부모를 건너뛰고 조부모에서 합성.
    let input = template(
        r#"
  child: {based_on: parent, char_shape: {bold: false}}
  parent: {based_on: grand, char_shape: {size: 12pt}}
  grand: {char_shape: {font: Arial, size: 10pt, bold: true, italic: true}}
"#,
    );
    let registry = StyleRegistry::from_template(&input).unwrap();
    let entry = registry.get_style("child").unwrap();
    let chars = registry.char_shape(entry.char_shape_id).unwrap();
    assert_eq!(chars.size.as_i32(), 1200);
    assert!(chars.italic);
    assert!(!chars.bold);
}

#[test]
fn shared_parent_is_not_a_cycle() {
    // 이것을 실패시키는 것: 해석 완료 부모를 순환으로 취급.
    let input = template(
        r#"
  first: {based_on: parent, char_shape: {size: 9pt}}
  second: {based_on: parent, char_shape: {size: 11pt}}
  parent: {char_shape: {font: Arial, size: 12pt}}
"#,
    );
    let registry = StyleRegistry::from_template(&input).unwrap();
    for (name, size) in [("first", 900), ("second", 1100)] {
        let entry = registry.get_style(name).unwrap();
        assert_eq!(registry.char_shape(entry.char_shape_id).unwrap().size.as_i32(), size);
    }
}

fn chain(length: usize) -> Template {
    let mut input = template("  root: {char_shape: {font: Arial, size: 10pt}}\n");
    let mut styles = indexmap::IndexMap::new();
    for i in 0..length {
        let mut style = hwpforge_blueprint::style::PartialStyle::default();
        style.based_on = Some(format!("node{}", i + 1));
        styles.insert(format!("node{i}"), style);
    }
    let root = input.styles.shift_remove("root").unwrap();
    styles.insert(format!("node{length}"), root);
    input.styles = styles;
    input
}

#[test]
fn thousands_of_style_links_have_no_template_depth_limit() {
    // 이것을 실패시키는 것: 스타일 경로에 템플릿 깊이 제한을 적용.
    let input = chain(4096);
    let resolved = resolve_template(&input, &HashMap::new()).unwrap();
    assert_eq!(resolved.styles.len(), 4097);
    let registry = StyleRegistry::from_template(&resolved).unwrap();
    let entry = registry.get_style("node0").unwrap();
    assert_eq!(registry.char_shape(entry.char_shape_id).unwrap().size.as_i32(), 1000);
}

#[test]
fn style_chain_resolution_has_a_linear_time_bound() {
    // 이것을 실패시키는 것: 현재 경로 판정을 HashMap 대신 Vec::contains로 수행.
    const LINEAR_BOUND: std::time::Duration = std::time::Duration::from_secs(2);
    let input = chain(100000);
    let started = std::time::Instant::now();
    let resolved = resolve_template(&input, &HashMap::new()).unwrap();
    let elapsed = started.elapsed();
    eprintln!("스타일 체인 해석 시간: {elapsed:?}");
    assert!(elapsed < LINEAR_BOUND, "스타일 체인 해석 시간: {elapsed:?}");
    assert_eq!(resolved.styles.len(), 100001);
}

fn list_registry(child_para: &str, parent_para: &str) -> Result<StyleRegistry, BlueprintError> {
    let input = template(&format!(
        "  child:\n    based_on: parent\n    para_shape: {child_para}\n\
         \x20 parent:\n    char_shape: {{font: Arial, size: 12pt}}\n    para_shape: {parent_para}\n"
    ));
    StyleRegistry::from_template(&input)
}

#[test]
fn ordinary_inheritance_keeps_parent_list_even_with_null_child_list() {
    // 이것을 실패시키는 것: 상속한 목록을 제거.
    let registry = list_registry("{list: null}", "{list: {kind: outline, level: 2}}").unwrap();
    let entry = registry.get_style("child").unwrap();
    assert_eq!(
        registry.para_shape(entry.para_shape_id).unwrap().list,
        Some(hwpforge_core::ParagraphListRef::Outline { level: 2 })
    );
}

#[test]
fn explicit_child_list_replaces_the_whole_parent_reference() {
    // 이것을 실패시키는 것: 자식 목록 명시값을 무시.
    let registry =
        list_registry("{list: {kind: outline, level: 4}}", "{list: {kind: outline, level: 2}}")
            .unwrap();
    let entry = registry.get_style("child").unwrap();
    assert_eq!(
        registry.para_shape(entry.para_shape_id).unwrap().list,
        Some(hwpforge_core::ParagraphListRef::Outline { level: 4 })
    );
}

#[test]
fn legacy_heading_type_is_inherited() {
    // 이것을 실패시키는 것: 상속한 heading_type을 제거.
    let registry = list_registry("{}", "{heading_type: Outline}").unwrap();
    let entry = registry.get_style("child").unwrap();
    assert_eq!(
        registry.para_shape(entry.para_shape_id).unwrap().list,
        Some(hwpforge_core::ParagraphListRef::Outline { level: 0 })
    );
}

#[test]
fn inherited_legacy_heading_still_conflicts_with_explicit_list() {
    // 이것을 실패시키는 것: 상속 후 레거시 제목 유형을 자동 제거.
    let error =
        list_registry("{list: {kind: outline, level: 2}}", "{heading_type: Outline}").unwrap_err();
    assert_eq!(error.blueprint_code().to_string(), "E3019");
    let BlueprintError::ConflictingListSpecification { style_name } = error else {
        panic!("예상하지 않은 오류: {error:?}");
    };
    assert_eq!(style_name, "child");
}

fn extended(base_styles: &str, child_styles: &str) -> Template {
    let mut parent = template(base_styles);
    parent.meta.name = "base".into();
    let mut child = template(child_styles);
    child.meta.extends = Some("base".into());
    let resolved = resolve_template(&child, &HashMap::from([("base".into(), parent)])).unwrap();
    // 이것을 실패시키는 것: `extends` 병합 뒤의 스타일 연결 해석 호출을 생략.
    for style in resolved.styles.values() {
        assert_eq!(style.based_on, None);
    }
    resolved
}

fn size(input: &Template, name: &str) -> i32 {
    let registry = StyleRegistry::from_template(input).unwrap();
    let entry = registry.get_style(name).unwrap();
    registry.char_shape(entry.char_shape_id).unwrap().size.as_i32()
}

#[test]
fn inherited_link_uses_the_final_overridden_parent() {
    // 이것을 실패시키는 것: 상위 템플릿의 스타일을 최종 선언 병합 전에 해석.
    let resolved = extended(
        "  caption: {based_on: body}\n  body: {char_shape: {font: Arial, size: 10pt}}\n",
        "  body: {char_shape: {size: 14pt}}\n",
    );
    let chars = resolved.styles.get("caption").unwrap().char_shape.as_ref().unwrap();
    assert_eq!(chars.size.unwrap().as_i32(), 1400);
}

#[test]
fn child_template_can_supply_a_missing_parent_declaration() {
    // 이것을 실패시키는 것: 상위 템플릿의 그래프를 병합 전에 검증.
    let resolved = extended(
        "  caption: {based_on: later}\n",
        "  later: {char_shape: {font: Arial, size: 11pt}}\n",
    );
    assert_eq!(size(&resolved, "caption"), 1100);
}

#[test]
fn nearer_declaration_replaces_the_parent_link() {
    // 이것을 실패시키는 것: 선언 병합에서 Some 연결 덮기를 생략.
    let resolved = extended(
        "  child: {based_on: first}\n  first: {char_shape: {font: Arial, size: 10pt}}\n\
         \x20 second: {char_shape: {font: Arial, size: 15pt}}\n",
        "  child: {based_on: second}\n",
    );
    assert_eq!(size(&resolved, "child"), 1500);
}

#[test]
fn omitted_or_null_link_keeps_the_inherited_declaration_link() {
    // 이것을 실패시키는 것: 하위 None으로 기존 연결을 지움.
    for link in ["", "based_on: null, "] {
        let resolved = extended(
            "  child: {based_on: parent}\n  parent: {char_shape: {font: Arial, size: 10pt}}\n",
            &format!("  child: {{{link}char_shape: {{bold: true}}}}\n"),
        );
        assert_eq!(size(&resolved, "child"), 1000);
        let registry = StyleRegistry::from_template(&resolved).unwrap();
        let entry = registry.get_style("child").unwrap();
        assert!(registry.char_shape(entry.char_shape_id).unwrap().bold);
    }
}

#[test]
fn partial_declarations_are_not_resolved_into_complete_shapes_early() {
    // 이것을 실패시키는 것: 스타일 해석에서 필수 크기 검증을 앞당김.
    let input = template("  child: {based_on: parent}\n  parent: {char_shape: {font: Arial}}\n");
    let resolved = resolve_template(&input, &HashMap::new()).unwrap();
    let chars = resolved.styles.get("child").unwrap().char_shape.as_ref().unwrap();
    assert_eq!(chars.font.as_deref(), Some("Arial"));
    assert_eq!(chars.size, None);
    let unlinked = template("  parent: {char_shape: {font: Arial}}\n");
    assert_eq!(resolve_template(&unlinked, &HashMap::new()).unwrap().styles, unlinked.styles);
}

#[test]
fn direct_registry_does_not_follow_template_extends() {
    // 이것을 실패시키는 것: 직접 생성에서 extends를 새로 거부.
    let mut input = local();
    input.meta.extends = Some("unavailable".into());
    assert_eq!(size(&input, "child"), 1200);
}

#[test]
fn resolution_clears_links_and_is_idempotent_without_changing_input() {
    // 이것을 실패시키는 것: 성공 결과에 based_on 연결을 남김.
    let input = local();
    let before = input.clone();
    let first = resolve_template(&input, &HashMap::new()).unwrap();
    for style in first.styles.values() {
        assert_eq!(style.based_on, None);
    }
    let second = resolve_template(&first, &HashMap::new()).unwrap();
    assert_eq!(first, second);
    assert_eq!(input, before);
    assert_eq!(serde_json::to_vec(&input).unwrap(), serde_json::to_vec(&before).unwrap());
    assert_eq!(
        serde_json::to_vec(&StyleRegistry::from_template(&first).unwrap()).unwrap(),
        serde_json::to_vec(&StyleRegistry::from_template(&second).unwrap()).unwrap()
    );
}

fn complete_links(links: &[(&str, &str)]) -> Template {
    let styles: String = links
        .iter()
        .map(|(name, parent)| {
            format!("  {name}: {{based_on: '{parent}', char_shape: {{font: Arial, size: 10pt}}}}\n")
        })
        .collect();
    template(&styles)
}

#[test]
fn empty_parent_name_is_looked_up_literally() {
    // 이것을 실패시키는 것: 빈 문자열 부모를 None처럼 건너뜀.
    assert_error(&complete_links(&[("child", "")]), "child", "based_on: unknown parent ''");
}

#[test]
fn self_cycle_is_reported_by_both_entry_points() {
    // 이것을 실패시키는 것: 자기 연결을 정상 종료로 처리.
    assert_error(&complete_links(&[("a", "a")]), "a", "based_on: cycle a -> a");
}

#[test]
fn mutual_cycle_follows_parent_direction() {
    // 이것을 실패시키는 것: 순환의 닫는 이름을 누락.
    assert_error(&complete_links(&[("a", "b"), ("b", "a")]), "a", "based_on: cycle a -> b -> a");
}

#[test]
fn reverse_declaration_order_selects_the_first_cycle_entry() {
    // 이것을 실패시키는 것: 스타일 키를 정렬한 순서로 탐색.
    assert_error(&complete_links(&[("b", "a"), ("a", "b")]), "b", "based_on: cycle b -> a -> b");
}

#[test]
fn cycle_error_excludes_the_entry_prefix() {
    // 이것을 실패시키는 것: 순환 앞의 진입 경로를 오류에 포함.
    assert_error(
        &complete_links(&[("lead", "b"), ("b", "a"), ("a", "b")]),
        "b",
        "based_on: cycle b -> a -> b",
    );
}

#[test]
fn independent_errors_are_selected_in_declaration_order() {
    // 이것을 실패시키는 것: 스타일 맵을 역순으로 탐색.
    assert_error(
        &complete_links(&[("child", "missing"), ("a", "a")]),
        "child",
        "based_on: unknown parent 'missing'",
    );
}

#[test]
fn shape_inheritance_does_not_copy_identity_next_style_or_body_role() {
    // 이것을 실패시키는 것: 같은 모양 자식에 부모 정체나 이어쓰기를 복사.
    let input = Template::from_yaml(
        r#"
meta: {name: sample}
styles:
  child: {based_on: parent}
  parent: {char_shape: {font: Arial, size: 12pt}}
  body: {char_shape: {font: Arial, size: 10pt}}
markdown_mapping: {heading1: parent, body: body}
"#,
    )
    .unwrap();
    let registry = StyleRegistry::from_template(&input).unwrap();
    let actual: Vec<_> = registry
        .style_entries()
        .iter()
        .map(|(name, entry)| {
            (name.as_str(), entry.style_ref().get(), entry.next_style().map(|v| v.get()))
        })
        .collect();
    assert_eq!(actual, [("child", 0, None), ("parent", 1, Some(2)), ("body", 2, None)]);
    assert_eq!(registry.body_style().map(|v| v.get()), Some(2));
}

#[test]
fn body_selection_keeps_explicit_named_and_first_entry_fallbacks() {
    // 이것을 실패시키는 것: 본문 정체를 첫 스타일의 상속 부모로 대체.
    for (declarations, expected) in [
        (
            "  child: {based_on: parent}\n  parent: {char_shape: {font: Arial, size: 12pt}}\n\
          \x20 text: {char_shape: {font: Arial, size: 10pt}}\nmarkdown_mapping: {body: text}\n",
            2,
        ),
        (
            "  child: {based_on: parent}\n  parent: {char_shape: {font: Arial, size: 12pt}}\n\
          \x20 body: {char_shape: {font: Arial, size: 10pt}}\n",
            2,
        ),
        ("  child: {based_on: parent}\n  parent: {char_shape: {font: Arial, size: 12pt}}\n", 0),
    ] {
        let registry = StyleRegistry::from_template(&template(declarations)).unwrap();
        assert_eq!(registry.body_style().map(|v| v.get()), Some(expected));
    }
}

#[test]
fn optional_parent_field_supports_external_default_construction_and_roundtrips() {
    // 이것을 실패시키는 것: 기본 부모를 Some으로 바꾸거나 None 직렬화 생략을 제거하거나 Some 직렬화를 생략.
    use hwpforge_blueprint::style::PartialStyle;
    let mut style = PartialStyle::default();
    assert_eq!(style.based_on, None);
    assert_eq!(serde_json::to_value(&style).unwrap(), serde_json::json!({}));
    let yaml = serde_yaml::to_string(&style).unwrap();
    assert_eq!(serde_yaml::from_str::<serde_json::Value>(&yaml).unwrap(), serde_json::json!({}));
    assert_eq!(serde_yaml::from_str::<PartialStyle>(&yaml).unwrap().based_on, None);
    style.based_on = Some("parent".into());
    assert_eq!(serde_json::to_value(&style).unwrap(), serde_json::json!({"based_on": "parent"}));
    let yaml = serde_yaml::to_string(&style).unwrap();
    assert_eq!(
        serde_yaml::from_str::<PartialStyle>(&yaml).unwrap().based_on.as_deref(),
        Some("parent")
    );
    let json = serde_json::to_string(&style).unwrap();
    assert_eq!(serde_json::from_str::<PartialStyle>(&json).unwrap(), style);
}

#[test]
fn declaration_merge_only_replaces_explicit_parent_links() {
    // 이것을 실패시키는 것: None도 복사하거나 Some 연결의 덮기를 생략.
    use hwpforge_blueprint::style::PartialStyle;
    for (base, child, expected) in [
        (None, None, None),
        (Some("base"), None, Some("base")),
        (None, Some("parent"), Some("parent")),
        (Some("base"), Some("parent"), Some("parent")),
    ] {
        let mut base_style = PartialStyle::default();
        base_style.based_on = base.map(str::to_string);
        let mut child_style = PartialStyle::default();
        child_style.based_on = child.map(str::to_string);
        base_style.merge(&child_style);
        assert_eq!(base_style.based_on.as_deref(), expected);
    }
}

#[test]
fn parent_serde_accepts_only_strings_or_null() {
    // 이것을 실패시키는 것: based_on의 역직렬화를 건너뛰어 잘못된 종류를 조용히 허용.
    use hwpforge_blueprint::style::PartialStyle;
    for value in [
        serde_json::json!(42),
        serde_json::json!(true),
        serde_json::json!({}),
        serde_json::json!([]),
    ] {
        assert!(
            serde_json::from_value::<PartialStyle>(serde_json::json!({"based_on": value})).is_err()
        );
    }
    assert_eq!(
        serde_json::from_str::<PartialStyle>(r#"{"based_on":null}"#).unwrap().based_on,
        None
    );
}

#[test]
fn child_shapes_survive_a_parent_without_shapes() {
    // 이것을 실패시키는 것: 부모 모양이 없으면 자식의 명시 모양도 버림.
    let input = template(
        r#"
  child:
    based_on: parent
    char_shape: {font: Arial, size: 9pt}
    para_shape: {alignment: Center}
  parent: {}
"#,
    );
    let resolved = resolve_template(&input, &HashMap::new()).unwrap();
    let child = resolved.styles.get("child").unwrap();
    assert_eq!(child.char_shape.as_ref().unwrap().font.as_deref(), Some("Arial"));
    assert_eq!(child.char_shape.as_ref().unwrap().size.unwrap().as_i32(), 900);
    assert_eq!(
        child.para_shape.as_ref().unwrap().alignment,
        Some(hwpforge_foundation::Alignment::Center)
    );
}

#[test]
fn documented_style_shapes_combine_into_the_expected_child() {
    // 이것을 실패시키는 것: 상속한 문단 모양을 버리거나 자식의 명시 굵기를 무시.
    let input = Template::from_yaml(
        r#"
meta:
  name: sample
styles:
  child:
    based_on: parent
    char_shape:
      size: 9pt
      bold: false
    para_shape:
      spacing:
        after: 0pt
  parent:
    char_shape:
      font: Arial
      size: 12pt
      bold: true
    para_shape:
      alignment: Center
      spacing:
        before: 2pt
        after: 4pt
"#,
    )
    .unwrap();
    let registry = StyleRegistry::from_template(&input).unwrap();
    let entry = registry.get_style("child").unwrap();
    let chars = registry.char_shape(entry.char_shape_id).unwrap();
    let para = registry.para_shape(entry.para_shape_id).unwrap();
    assert_eq!(chars.font, "Arial");
    assert_eq!(chars.size.as_i32(), 900);
    assert!(!chars.bold);
    assert_eq!(para.alignment, hwpforge_foundation::Alignment::Center);
    assert_eq!(para.space_before.as_i32(), 200);
    assert_eq!(para.space_after.as_i32(), 0);
}

#[test]
fn template_chain_errors_keep_existing_variants_and_codes() {
    // 이것을 실패시키는 것: 템플릿 순환을 스타일 상속 오류로 치환.
    let mut input = local();
    input.meta.extends = Some("missing".into());
    let error = resolve_template(&input, &HashMap::new()).unwrap_err();
    assert_eq!(error.blueprint_code().to_string(), "E3003");
    let BlueprintError::TemplateNotFound { name } = error else {
        panic!("예상하지 않은 오류: {error:?}");
    };
    assert_eq!(name, "missing");
    input.meta.extends = Some("sample".into());
    let error =
        resolve_template(&input, &HashMap::from([("sample".into(), input.clone())])).unwrap_err();
    assert_eq!(error.blueprint_code().to_string(), "E3002");
    let BlueprintError::CircularInheritance { chain } = error else {
        panic!("예상하지 않은 오류: {error:?}");
    };
    assert_eq!(chain, ["sample", "sample"]);
    let mut provider = HashMap::new();
    for i in 0..12 {
        let mut parent = local();
        parent.meta.name = format!("t{i}");
        parent.meta.extends = Some(format!("t{}", i + 1));
        provider.insert(format!("t{i}"), parent);
    }
    let error = resolve_template(provider.get("t0").unwrap(), &provider).unwrap_err();
    assert_eq!(error.blueprint_code().to_string(), "E3004");
    let BlueprintError::InheritanceDepthExceeded { depth, max } = error else {
        panic!("예상하지 않은 오류: {error:?}");
    };
    assert_eq!(max, 10);
    assert!(depth > max);
}
