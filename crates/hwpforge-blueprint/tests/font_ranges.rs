use hwpforge_blueprint::{
    builtins::builtin_default,
    registry::StyleRegistry,
    schema::template_schema_json,
    style::{CharShape, FontFamilyRange, PartialCharShape},
};
use hwpforge_foundation::{FontId, HwpUnit};
use serde_json::{json, Value};

fn shape() -> CharShape {
    let mut partial = PartialCharShape::default();
    partial.font = Some("Arial".into());
    partial.size = Some(HwpUnit::new(1000).unwrap());
    partial.resolve("body").unwrap()
}

// 이것을 실패시키는 것: 끝점만 검사하여 surrogate 교차를 허용하거나 JSON에서 생성자를 우회.
#[test]
fn constructor_and_json_reject_invalid_ranges() {
    for (start, end, family, reason) in [
        (2, 1, "Arial", "invalid_scalar_range"),
        (0xd7ff, 0xe000, "Arial", "invalid_scalar_range"),
        (0xd800, 0xd800, "Arial", "invalid_scalar_range"),
        (0xdfff, 0xe000, "Arial", "invalid_scalar_range"),
        (0x110000, 0x110000, "Arial", "invalid_scalar_range"),
        (0, 1, "", "empty_family"),
    ] {
        assert!(FontFamilyRange::new(start, end, family.into())
            .unwrap_err()
            .to_string()
            .contains(reason));
        let error = serde_json::from_value::<FontFamilyRange>(
            json!({"start":start,"end":end,"family":family}),
        )
        .unwrap_err();
        assert!(error.to_string().contains(reason), "{error}");
    }
    for (start, end) in [(0, 0), (0, 0xd7ff), (0xe000, 0x10ffff), (0xffff, 0xffff)] {
        let range = FontFamilyRange::new(start, end, " Arial ".into()).unwrap();
        assert_eq!((range.start(), range.end(), range.family()), (start, end, " Arial "));
        assert_eq!(
            serde_json::from_value::<FontFamilyRange>(serde_json::to_value(&range).unwrap())
                .unwrap(),
            range
        );
    }
    for value in [
        Value::Null,
        json!("range"),
        json!({"start":-1,"end":1,"family":"Arial"}),
        json!({"start":0.5,"end":1,"family":"Arial"}),
    ] {
        assert!(serde_json::from_value::<FontFamilyRange>(value).is_err());
    }
}

// 이것을 실패시키는 것: 빈 표를 필수화하거나 방출, 순서 위반/같은 가족 인접을 자동 수정, 미확인 틈을 금지.
#[test]
fn shape_json_requires_canonical_ranges_and_preserves_gaps() {
    let legacy = serde_json::to_value(shape()).unwrap();
    assert!(legacy.get("font_ranges").is_none());
    let mut value = legacy.clone();
    value["font_ranges"] = json!([]);
    assert_eq!(
        serde_json::to_value(serde_json::from_value::<CharShape>(value).unwrap()).unwrap(),
        legacy
    );
    for (ranges, reason) in [
        (
            json!([{"start":5,"end":8,"family":"Arial"},{"start":1,"end":2,"family":"Other"}]),
            "unordered_or_overlapping",
        ),
        (
            json!([{"start":0,"end":8,"family":"Arial"},{"start":8,"end":9,"family":"Other"}]),
            "unordered_or_overlapping",
        ),
        (
            json!([{"start":0,"end":8,"family":"Arial"},{"start":9,"end":10,"family":"Arial"}]),
            "adjacent_same_family",
        ),
        (json!([{"start":0,"end":1,"family":""}]), "empty_family"),
    ] {
        let mut value = legacy.clone();
        value["font_ranges"] = ranges;
        let error = serde_json::from_value::<CharShape>(value).unwrap_err().to_string();
        assert!(error.contains("font_ranges["), "{error}");
        assert!(error.contains(reason), "{error}");
    }
    let mut value = legacy.clone();
    value["font_ranges"] = Value::Null;
    assert!(serde_json::from_value::<CharShape>(value).is_err());
    let mut selected = shape();
    selected.font_ranges = vec![
        FontFamilyRange::new(0, 2, "Arial".into()).unwrap(),
        FontFamilyRange::new(4, 5, "Arial".into()).unwrap(),
        FontFamilyRange::new(6, 7, "arial".into()).unwrap(),
    ];
    assert_ne!(selected, shape());
    assert_eq!(
        serde_json::from_value::<CharShape>(serde_json::to_value(&selected).unwrap()).unwrap(),
        selected
    );
}

// 이것을 실패시키는 것: registry에서 미등록 가족을 허용하거나 오류의 모양/범위 위치를 잃음.
#[test]
fn registry_json_checks_family_references_with_locations() {
    let mut registry = StyleRegistry::with_fonts(vec![FontId::new("Arial").unwrap()]);
    let mut selected = shape();
    selected.font_ranges.push(FontFamilyRange::new(0, 2, "Missing".into()).unwrap());
    registry.char_shapes.push(shape());
    registry.char_shapes.push(selected);
    let value = serde_json::to_value(&registry).unwrap();
    let error = serde_json::from_value::<StyleRegistry>(value.clone()).unwrap_err().to_string();
    assert!(error.contains("char_shapes[1].font_ranges[0].family"), "{error}");
    assert!(error.contains("unregistered_family"), "{error}");
    let mut bad = value;
    bad["char_shapes"][1]["font_ranges"][0]["end"] = json!(0xe000);
    let error = serde_json::from_value::<StyleRegistry>(bad).unwrap_err().to_string();
    assert!(error.contains("char_shapes[1].font_ranges[0].start/end"), "{error}");
    registry.fonts.push(FontId::new("Missing").unwrap());
    assert_eq!(
        serde_json::from_value::<StyleRegistry>(serde_json::to_value(&registry).unwrap()).unwrap(),
        registry
    );
    let legacy = StyleRegistry::from_template(&builtin_default().unwrap()).unwrap();
    let json = serde_json::to_string(&legacy).unwrap();
    assert!(!json.contains("font_ranges"));
    assert_eq!(
        serde_json::to_string(&serde_json::from_str::<StyleRegistry>(&json).unwrap()).unwrap(),
        json
    );
}

// 이것을 실패시키는 것: try_from의 Wire schema가 제약을 잃거나 비공개 이름을 노출, 템플릿에 범위표 추가.
#[test]
fn generated_schema_has_public_value_name_and_scalar_constraints() {
    let template = template_schema_json();
    assert!(!template.contains("FontFamilyRange"));
    assert!(!template.contains("font_ranges"));
    for schema in [schemars::schema_for!(CharShape), schemars::schema_for!(StyleRegistry)] {
        let root = serde_json::to_value(schema).unwrap();
        assert!(!root.to_string().contains("FontFamilyRangeWire"));
        let range = &root["$defs"]["FontFamilyRange"];
        assert_eq!(range["properties"]["family"]["minLength"], 1);
        for field in ["start", "end"] {
            let scalar = &range["properties"][field];
            assert_eq!(scalar["type"], "integer");
            assert_eq!(scalar["minimum"], 0);
            assert_eq!(scalar["maximum"], 0x10ffff);
            assert_eq!(scalar["not"], json!({"minimum":0xd800,"maximum":0xdfff}));
        }
        for word in ["start <= end", "surrogate", "order", "overlap", "adjacent", "registry"] {
            assert!(root.to_string().contains(word), "missing {word}: {root}");
        }
        let shape = if root["title"] == "CharShape" { &root } else { &root["$defs"]["CharShape"] };
        assert!(!shape["required"].as_array().unwrap().contains(&json!("font_ranges")));
        assert_eq!(shape["properties"]["font_ranges"]["type"], "array");
    }
}

// 이것을 실패시키는 것: 오류 메시지 전체에서 범위 경로를 치환하여 가족 이름을 바꾸기.
#[test]
fn registry_error_paths_preserve_family_text() {
    let family = "font_ranges[Family";
    let mut registry = StyleRegistry::with_fonts(vec![FontId::new(family).unwrap()]);
    let mut selected = shape();
    selected.font = family.into();
    selected.font_ranges = vec![FontFamilyRange::new(0, 2, family.into()).unwrap()];
    registry.char_shapes.push(selected);
    let value = serde_json::to_value(&registry).unwrap();
    let restored = serde_json::from_value::<StyleRegistry>(value.clone()).unwrap();
    assert_eq!(restored.char_shapes[0].font_ranges[0].family(), family);
    let mut invalid = value;
    invalid["char_shapes"][0]["color"] = json!(family);
    let error = serde_json::from_value::<StyleRegistry>(invalid).unwrap_err().to_string();
    assert!(error.contains(family), "{error}");
    assert!(!error.contains("char_shapes[0].font_ranges[Family"), "{error}");
}
