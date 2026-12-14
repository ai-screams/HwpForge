#![allow(dead_code)]
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq)]
pub struct KnownDifference {
    pub path: String,
    pub expected: Value,
    pub actual: Value,
}

pub fn differences(expected: &Value, actual: &Value) -> Vec<KnownDifference> {
    fn visit(path: &str, expected: &Value, actual: &Value, out: &mut Vec<KnownDifference>) {
        match (expected, actual) {
            (Value::Object(a), Value::Object(b)) => {
                let keys: BTreeSet<_> = a.keys().chain(b.keys()).collect();
                for key in keys {
                    visit(
                        &format!("{path}/{key}"),
                        a.get(key).unwrap_or(&Value::Null),
                        b.get(key).unwrap_or(&Value::Null),
                        out,
                    );
                    if a.contains_key(key) != b.contains_key(key)
                        && a.get(key).unwrap_or(&Value::Null) == b.get(key).unwrap_or(&Value::Null)
                    {
                        out.push(KnownDifference {
                            path: format!("{path}/{key}"),
                            expected: json!({"present":a.contains_key(key)}),
                            actual: json!({"present":b.contains_key(key)}),
                        });
                    }
                }
            }
            (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
                for (i, (left, right)) in a.iter().zip(b).enumerate() {
                    visit(&format!("{path}/{i}"), left, right, out);
                }
            }
            _ if expected != actual => out.push(KnownDifference {
                path: path.into(),
                expected: expected.clone(),
                actual: actual.clone(),
            }),
            _ => {}
        }
    }
    let mut out = vec![];
    visit("", expected, actual, &mut out);
    out
}

pub fn resolve_references(
    value: &mut Value,
    chars: &BTreeMap<u64, Value>,
    paras: &BTreeMap<u64, Value>,
    styles: &BTreeMap<u64, Value>,
    images: &BTreeMap<String, Vec<u8>>,
) {
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                let definitions = match key.as_str() {
                    "char_shape_id" => Some(chars),
                    "para_shape_id" => Some(paras),
                    "style_ref" => Some(styles),
                    _ => None,
                };
                if let Some(definitions) = definitions {
                    if let Some(id) = item.as_u64() {
                        *item = definitions
                            .get(&id)
                            .unwrap_or_else(|| panic!("unresolved {key} {id}"))
                            .clone();
                    }
                } else if key == "path" && item.is_string() {
                    let path = item.as_str().unwrap();
                    if let Some(bytes) = images.get(path) {
                        *item = json!({"bytes":bytes});
                    }
                } else {
                    resolve_references(item, chars, paras, styles, images);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                resolve_references(item, chars, paras, styles, images);
            }
        }
        _ => {}
    }
}

pub fn normalize(value: &mut Value) {
    normalize_in(value, "body");
}
fn normalize_in(value: &mut Value, context: &str) {
    match value {
        Value::String(text) => *text = text.replace("\r\n", "\n").replace('\r', "\n"),
        Value::Array(items) => {
            for item in items {
                normalize_in(item, context);
            }
        }
        Value::Object(map) => {
            let context = if map.contains_key("col_span") && map.contains_key("row_span") {
                "cell"
            } else {
                context
            };
            for (key, item) in map.iter_mut() {
                let next = match key.as_str() {
                    "Footnote" | "Endnote" => "note",
                    "caption" => "caption",
                    "cells" => "cell",
                    "TextBox" | "Ellipse" | "Polygon" => "shape",
                    _ => context,
                };
                normalize_in(item, next);
            }
            if let Some(Value::Array(runs)) = map.get_mut("runs") {
                let mut merged: Vec<Value> = vec![];
                for run in std::mem::take(runs) {
                    assert_eq!(
                        run.as_object()
                            .unwrap()
                            .keys()
                            .map(String::as_str)
                            .collect::<BTreeSet<_>>(),
                        BTreeSet::from(["content", "char_shape_id"]),
                        "unclassified run field"
                    );
                    if let Some(last) = merged.last_mut() {
                        if last["char_shape_id"] == run["char_shape_id"]
                            && last["content"]["Text"].is_string()
                            && run["content"]["Text"].is_string()
                        {
                            let text = format!(
                                "{}{}",
                                last["content"]["Text"].as_str().unwrap(),
                                run["content"]["Text"].as_str().unwrap()
                            );
                            last["content"]["Text"] = json!(text);
                            continue;
                        }
                    }
                    merged.push(run);
                }
                *runs = merged;
            }
            let role = map.get("role").and_then(Value::as_str).unwrap_or("").to_owned();
            if let Some(Value::Array(runs)) = map.get_mut("runs") {
                let protected = matches!(context, "cell" | "caption" | "shape");
                let heading = role.starts_with("Heading {");
                let list = role.starts_with("ListItem {");
                let both = !protected && (context == "note" || heading || list);
                let start = !protected && (both || matches!(role.as_str(), "Body"));
                if start {
                    trim_text_edge(runs, true);
                }
                if both {
                    trim_text_edge(runs, false);
                }
            }
            if map.contains_key("para_shape_id") && map.contains_key("runs") {
                assert!(
                    map.keys().all(|k| matches!(
                        k.as_str(),
                        "runs"
                            | "role"
                            | "list"
                            | "para_shape_id"
                            | "column_break"
                            | "page_break"
                            | "heading_level"
                            | "style_ref"
                            | "layout_cache"
                            | "end_char_shape"
                    )),
                    "unclassified paragraph field"
                );
            }
            if let Some(Value::Array(paragraphs)) = map.get_mut("paragraphs") {
                if context == "shape" {
                    for p in paragraphs.iter_mut() {
                        if let Some(runs) = p["runs"].as_array_mut() {
                            if trim_text_edge(runs, true) {
                                break;
                            }
                        }
                    }
                    for p in paragraphs.iter_mut().rev() {
                        if let Some(runs) = p["runs"].as_array_mut() {
                            if trim_text_edge(runs, false) {
                                break;
                            }
                        }
                    }
                }
                paragraphs.retain(|p| {
                    let empty = p["runs"].as_array().is_some_and(|r| {
                        r.is_empty() || r.iter().all(|r| r["content"]["Text"] == "")
                    });
                    let role = p["role"].as_str().unwrap_or("");
                    let semantic_role =
                        role.starts_with("ListItem {") || role.starts_with("Heading {");
                    !(empty
                        && p["page_break"] != true
                        && p["column_break"] != true
                        && !semantic_role
                        && p["list"].is_null()
                        && p.get("heading_level").is_none_or(Value::is_null)
                        && p.get("end_char_shape").is_none_or(Value::is_null)
                        && p.get("layout_cache").is_none_or(Value::is_null))
                });
                if context == "cell" && paragraphs.len() > 1 {
                    let mut properties = paragraphs[0].clone();
                    properties.as_object_mut().unwrap().remove("runs");
                    let format = paragraphs[0]["runs"][0]["char_shape_id"].clone();
                    let compatible = paragraphs.iter().all(|p| {
                        let mut props = p.clone();
                        props.as_object_mut().unwrap().remove("runs");
                        props == properties
                            && p["page_break"] != true
                            && p["column_break"] != true
                            && p["list"].is_null()
                            && p["runs"].as_array().is_some_and(|runs| {
                                runs.iter().all(|r| {
                                    r["content"]["Text"].is_string() && r["char_shape_id"] == format
                                })
                            })
                    });
                    if compatible {
                        let mut merged = paragraphs[0].clone();
                        let text = paragraphs
                            .iter()
                            .map(|p| {
                                p["runs"]
                                    .as_array()
                                    .unwrap()
                                    .iter()
                                    .map(|r| r["content"]["Text"].as_str().unwrap())
                                    .collect::<String>()
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        merged["runs"] = json!([{"content":{"Text":text},"char_shape_id":format}]);
                        *paragraphs = vec![merged];
                    }
                }
            }
        }
        _ => {}
    }
}

fn trim_text_edge(runs: &mut [Value], start: bool) -> bool {
    for offset in 0..runs.len() {
        let index = if start { offset } else { runs.len() - 1 - offset };
        let Some(text) = runs[index]["content"]["Text"].as_str() else {
            return true;
        };
        let trimmed = if start {
            text.trim_start_matches([' ', '\t'])
        } else {
            text.trim_end_matches([' ', '\t'])
        }
        .to_owned();
        let nonempty = !trimmed.is_empty();
        runs[index]["content"]["Text"] = json!(trimmed);
        if nonempty {
            return true;
        }
    }
    false
}

pub fn required_losses(source: &Value) -> Vec<String> {
    fn collect(value: &Value, path: &str, out: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (key, child) in map {
                    let next = format!("{path}/{key}");
                    if matches!(
                        key.as_str(),
                        "headers"
                            | "footers"
                            | "master_pages"
                            | "Chart"
                            | "Memo"
                            | "Equation"
                            | "TextBox"
                    ) && !child.is_null()
                    {
                        out.push(next.clone());
                    }
                    collect(child, &next, out);
                }
            }
            Value::Array(items) => {
                for (i, child) in items.iter().enumerate() {
                    collect(child, &format!("{path}/{i}"), out);
                }
            }
            _ => {}
        }
    }
    let mut out = vec![];
    collect(source, "", &mut out);
    out
}

pub fn project_carriers(source: &mut Value) {
    if let Some(sections) = source["sections"].as_array_mut() {
        for section in sections {
            for key in ["headers", "footers", "master_pages"] {
                section.as_object_mut().unwrap().remove(key);
            }
        }
    }
}
