//! Registration order and partial declarations remain stable without style links.

use std::collections::HashMap;

use hwpforge_blueprint::{
    builtins::{builtin_default, builtin_gov_proposal},
    error::BlueprintError,
    inheritance::resolve_template,
    registry::StyleRegistry,
    template::Template,
};

fn assert_entries(template: &Template, expected: &[(&str, usize, usize, usize, usize)]) {
    let registry = StyleRegistry::from_template(template).unwrap();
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
    assert_eq!(actual, expected);
    assert_eq!(registry.style_count(), expected.len());
    assert_eq!(registry.char_shape_count(), expected.len());
    assert_eq!(registry.para_shape_count(), expected.len());
    let before = template.clone();
    let resolved = resolve_template(template, &HashMap::new()).unwrap();
    assert_eq!(resolved.styles, before.styles);
    assert_eq!(StyleRegistry::from_template(&resolved).unwrap(), registry);
    assert_eq!(template, &before);
}

#[test]
fn default_registration_keeps_order_ids_and_shapes() {
    // 이것을 실패시키는 것: registry의 등록 순서를 역순으로 변경하거나 글꼴 중복 제거를 생략.
    assert_entries(
        &builtin_default().unwrap(),
        &[
            ("body", 0, 0, 0, 0),
            ("heading1", 1, 1, 1, 0),
            ("heading2", 2, 2, 2, 0),
            ("heading3", 3, 3, 3, 0),
            ("code", 4, 4, 4, 1),
            ("blockquote", 5, 5, 5, 0),
            ("list_item", 6, 6, 6, 0),
            ("heading4", 7, 7, 7, 0),
            ("heading5", 8, 8, 8, 0),
            ("heading6", 9, 9, 9, 0),
            ("numbered_item", 10, 10, 10, 0),
            ("check_item", 11, 11, 11, 0),
        ],
    );
}

#[test]
fn overriding_declarations_keep_original_registration_positions() {
    // 이것을 실패시키는 것: 같은 이름 선언을 삭제한 뒤 맵 끝에 다시 삽입.
    let template = builtin_gov_proposal().unwrap();
    let provider = HashMap::from([("default".to_string(), builtin_default().unwrap())]);
    let resolved = resolve_template(&template, &provider).unwrap();
    assert_entries(
        &resolved,
        &[
            ("body", 0, 0, 0, 0),
            ("heading1", 1, 1, 1, 0),
            ("heading2", 2, 2, 2, 0),
            ("heading3", 3, 3, 3, 0),
            ("code", 4, 4, 4, 1),
            ("blockquote", 5, 5, 5, 0),
            ("list_item", 6, 6, 6, 0),
            ("heading4", 7, 7, 7, 0),
            ("heading5", 8, 8, 8, 0),
            ("heading6", 9, 9, 9, 0),
            ("numbered_item", 10, 10, 10, 0),
            ("check_item", 11, 11, 11, 0),
            ("title", 12, 12, 12, 0),
            ("subtitle", 13, 13, 13, 0),
        ],
    );
}

#[test]
fn repeated_fonts_and_partial_declarations_remain_unchanged() {
    // 이것을 실패시키는 것: 상속 없는 선언에 기본 문단 모양을 미리 채움.
    let template = Template::from_yaml(
        r#"
meta: {name: sample}
styles:
  alpha: {char_shape: {font: Arial, size: 10pt}}
  beta: {char_shape: {font: Mono, size: 11pt}}
  gamma: {char_shape: {font: Arial, size: 12pt}}
"#,
    )
    .unwrap();
    assert_entries(
        &template,
        &[("alpha", 0, 0, 0, 0), ("beta", 1, 1, 1, 1), ("gamma", 2, 2, 2, 0)],
    );
}

#[test]
fn missing_character_fields_keep_their_error_fields() {
    // 이것을 실패시키는 것: 필수 글꼴·크기 오류의 field를 다른 필드 이름으로 변경.
    for (shape, expected_field) in [("{size: 10pt}", "font"), ("{font: Arial}", "size")] {
        let template = Template::from_yaml(&format!(
            "meta: {{name: invalid}}\nstyles:\n  body:\n    char_shape: {shape}\n"
        ))
        .unwrap();
        let error = StyleRegistry::from_template(&template).unwrap_err();
        assert_eq!(error.blueprint_code().to_string(), "E3006");
        let BlueprintError::StyleResolution { style_name, field } = error else {
            panic!("예상하지 않은 오류: {error:?}");
        };
        assert_eq!(style_name, "body");
        assert_eq!(field, expected_field);
    }
}
