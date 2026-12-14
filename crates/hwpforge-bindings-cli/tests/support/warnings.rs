use serde_json::Value;

pub fn collect(command: &str, stdout: &str, stderr: &str, exit: i32) -> Result<Vec<Value>, String> {
    if exit != 0 {
        return Err(format!("exit {exit}: {stderr}"));
    }
    if matches!(command, "to-md" | "to-json") {
        return stderr
            .lines()
            .map(|line| {
                let value: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
                if value["status"] != "warning"
                    || !value["code"].is_string()
                    || !value["message"].is_string()
                {
                    return Err(format!("invalid warning: {value}"));
                }
                Ok(value)
            })
            .collect();
    }
    let value: Value = serde_json::from_str(stdout).map_err(|e| e.to_string())?;
    let key = if command == "convert-hwp5" { "warning_details" } else { "warnings" };
    let Some(items) = value.get(key) else {
        return if matches!(command, "convert" | "read" | "outline") {
            Ok(vec![])
        } else {
            Err(format!("missing {key}"))
        };
    };
    let items = items.as_array().ok_or_else(|| format!("invalid {key}"))?;
    for item in items {
        if matches!(command, "read" | "outline") {
            if !item["code"].is_string() || !item["message"].is_string() {
                return Err(format!("invalid object: {item}"));
            }
        } else if !item.is_string() {
            return Err(format!("invalid string: {item}"));
        }
    }
    Ok(items.clone())
}

pub fn failure(stderr: &str) -> Result<Value, String> {
    let mut lines = stderr.lines().filter(|line| !line.trim().is_empty()).rev();
    let last = lines.next().ok_or_else(|| "missing error".to_string())?;
    let error: Value = serde_json::from_str(last).map_err(|e| e.to_string())?;
    if error["status"] != "error" || !error["code"].is_string() || !error["message"].is_string() {
        return Err(format!("invalid error: {error}"));
    }
    for line in lines {
        let warning: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        if warning["status"] != "warning"
            || !warning["code"].is_string()
            || !warning["message"].is_string()
        {
            return Err(format!("invalid warning: {warning}"));
        }
    }
    Ok(error)
}

// 이것을 실패시키는 것: 앞줄 검사를 빼거나 첫 줄을 오류로 읽기.
#[test]
fn failure_parser_accepts_only_warnings_before_the_last_error() {
    let warning = r#"{"status":"warning","code":"REPRESENTATION_LOST","message":"loss"}"#;
    let error = r#"{"status":"error","code":"INVALID_OUTPUT_PATH","message":"path"}"#;
    assert_eq!(
        failure(&format!("\n{warning}\n\n{error}\n")).unwrap(),
        serde_json::json!({"status":"error","code":"INVALID_OUTPUT_PATH","message":"path"})
    );
    for prefix in [
        r#"{"status":"ok","code":"X","message":"x"}"#,
        r#"{"status":"warning","code":1,"message":"x"}"#,
        r#"{"status":"warning","code":"X","message":1}"#,
        "broken",
    ] {
        assert!(failure(&format!("{prefix}\n{error}")).is_err(), "{prefix}");
    }
    assert!(failure(warning).is_err());
    assert!(failure("\n\n").is_err());
}

// 이것을 실패시키는 것: 필수 키를 제거하거나 잘못된 배열 원소와 실패 종료를 성공으로 처리하기.
#[test]
fn warning_parser_rejects_malformed_channels() {
    assert_eq!(collect("read", "{}", "", 0).unwrap(), Vec::<Value>::new());
    assert_eq!(collect("outline", "{}", "", 0).unwrap(), Vec::<Value>::new());
    assert_eq!(collect("convert", "{}", "human output", 0).unwrap(), Vec::<Value>::new());
    assert!(collect("from-json", "{}", "", 0).is_err());
    assert!(collect("to-md", "", "broken", 0).is_err());
    assert!(collect("to-json", "", r#"{"code":"X"}"#, 0).is_err());
    assert!(collect("convert", r#"{"warnings":[1]}"#, "", 0).is_err());
    assert!(collect("read", r#"{"warnings":["X"]}"#, "", 0).is_err());
    assert!(collect("from-json", r#"{"warnings":[]}"#, "", 2).is_err());
    assert_eq!(
        collect("from-json", r#"{"warnings":[]}"#, "human output", 0).unwrap(),
        Vec::<Value>::new()
    );
}
