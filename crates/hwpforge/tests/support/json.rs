#![allow(dead_code)]

use std::collections::BTreeSet;

/// The object's keys, sorted, so the assertion is on the key **set** rather
/// than on `serde_json`'s map ordering.
pub(crate) fn sorted_keys(value: &serde_json::Value) -> Vec<String> {
    let mut keys: Vec<String> = value.as_object().expect("object").keys().cloned().collect();
    keys.sort();
    keys
}

pub(crate) fn key_set(value: &serde_json::Value) -> BTreeSet<String> {
    value
        .as_object()
        .unwrap_or_else(|| panic!("meta must serialise as an object, got {value}"))
        .keys()
        .cloned()
        .collect()
}

pub(crate) fn corrupt_first_address(value: &mut serde_json::Value, patched: &mut usize) {
    if *patched > 0 {
        return;
    }
    match value {
        serde_json::Value::Object(map) => {
            if let Some(addr) = map.get_mut("addr") {
                *addr = serde_json::json!({ "row": 99, "col": 99 });
                *patched += 1;
                return;
            }
            for child in map.values_mut() {
                corrupt_first_address(child, patched);
            }
        }
        serde_json::Value::Array(items) => {
            for child in items {
                corrupt_first_address(child, patched);
            }
        }
        _ => {}
    }
}

/// The same exchange JSON as an older release wrote it: no `format_version`, packed paragraph margins and `style_id` references.
pub(crate) fn unversioned(json: &str) -> String {
    let mut value: serde_json::Value = serde_json::from_str(json).unwrap();
    value.as_object_mut().unwrap().remove("format_version");
    for para in value["styles"]["para_shapes"].as_array_mut().unwrap() {
        for key in ["margin_left", "margin_right", "indent", "spacing_before", "spacing_after"] {
            para[key] = 0.into();
        }
    }
    fn refs(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(map) => {
                if let Some(r) = map.remove("style_ref") {
                    map.insert("style_id".into(), r);
                }
                for child in map.values_mut() {
                    refs(child);
                }
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(refs),
            _ => {}
        }
    }
    refs(&mut value);
    value.to_string()
}
