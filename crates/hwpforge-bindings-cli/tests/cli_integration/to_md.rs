use super::*;

// ═══════════════════════════════════════════════════════════════
// to-md 모드 게이트 (경고 E2E + 커버리지 공백 해소)
// ═══════════════════════════════════════════════════════════════

#[test]
fn to_md_styled_keeps_merges_and_lossy_warns_flattening() {
    let f = fixture("tables/merged_grid_form.hwpx");

    // styled(기본): 병합 표는 rowspan HTML 로 보존 — 평탄화 경고 없음.
    let tmp = test_tmp();
    let (_, stderr, code) = run(&["to-md", f.to_str().unwrap(), "-o", tmp.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let md = std::fs::read_to_string(tmp.join("merged_grid_form.md")).unwrap();
    assert!(md.contains("rowspan=\"2\""), "styled must keep merges as HTML: {md}");
    assert!(!stderr.contains("TABLE_MERGE_FLATTENED"));

    // lossy: GFM 평탄화 + TABLE_MERGE_FLATTENED 경고 (warning-first).
    let tmp = test_tmp();
    let (_, stderr, code) =
        run(&["to-md", f.to_str().unwrap(), "-o", tmp.to_str().unwrap(), "--mode", "lossy"]);
    assert_eq!(code, 0);
    assert!(stderr.contains("merged cell"), "lossy must warn about flattening: {stderr}");
    // json 모드는 구조화 경고 코드로.
    let tmp = test_tmp();
    let (_, _, stderr, code) = run_json_with_stdout(&[
        "to-md",
        f.to_str().unwrap(),
        "-o",
        tmp.to_str().unwrap(),
        "--mode",
        "lossy",
    ]);
    assert_eq!(code, 0);
    assert!(stderr.contains("TABLE_MERGE_FLATTENED"), "{stderr}");
}

#[test]
fn to_md_lossless_mode_runs() {
    let f = fixture("tables/merged_grid_form.hwpx");
    let tmp = test_tmp();
    let (_, _, code) =
        run(&["to-md", f.to_str().unwrap(), "-o", tmp.to_str().unwrap(), "--mode", "lossless"]);
    assert_eq!(code, 0);
    assert!(tmp.join("merged_grid_form.md").exists());
}

#[test]
fn to_md_surfaces_layout_cache_dropped_decode_warning() {
    let f = fixture("layout/stale-line-cache.hwpx");
    let tmp = test_tmp();
    let (_, _, stderr, code) =
        run_json_with_stdout(&["to-md", f.to_str().unwrap(), "-o", tmp.to_str().unwrap()]);
    assert_eq!(code, 0);
    assert!(stderr.contains("LAYOUT_CACHE_DROPPED"), "{stderr}");

    let tmp2 = test_tmp();
    let (_, text_stderr, code2) =
        run(&["to-md", f.to_str().unwrap(), "-o", tmp2.to_str().unwrap()]);
    assert_eq!(code2, 0);
    // Text mode keeps this command's pre-existing shape: `Warning: {message}`,
    // no code (the `--json` assertion above is where the code shows up).
    assert!(text_stderr.contains("layout cache dropped"), "{text_stderr}");
}

// 이것을 실패시키는 것: 지정 경고 채널 수집 시 message의 para[0]을 para[1]로 바꾸기.
#[test]
fn warning_channel_keeps_all_layout_warnings() {
    const LAYOUT_CACHE_MESSAGE: &str = "layout cache dropped at section[0].para[0]: lineseg textpos 70: coordinate 70 outside [0, 18]";

    let tmp = test_tmp();
    let input = tmp.join("input.hwpx");
    let output = tmp.join("output.md");
    for (bytes, count) in
        [(warning_inputs::plain_hwpx(1), 0), (warning_inputs::stale_line_cache_hwpx(1), 1)]
    {
        std::fs::write(&input, bytes).unwrap();
        let (stdout, stderr, exit) = run(&[
            "--json",
            "to-md",
            input.to_str().unwrap(),
            "--mode",
            "styled",
            "-o",
            output.to_str().unwrap(),
        ]);
        let items = warnings::collect("to-md", &stdout, &stderr, exit).unwrap();
        assert_eq!(items.len(), count, "{stdout}\n{stderr}");
        for item in &items {
            assert_eq!(item["code"], "LAYOUT_CACHE_DROPPED");
            assert_eq!(item["message"], LAYOUT_CACHE_MESSAGE);
        }
    }
}

// 이것을 실패시키는 것: to-md의 JSON stderr에서 새 경고를 빼기.
#[test]
fn to_md_json_keeps_the_complete_rejected_link_warning() {
    let mut value: serde_json::Value =
        serde_json::from_str(&warning_inputs::plain_document_json()).unwrap();
    value["document"]["sections"][0]["paragraphs"][0]["runs"][0]["content"] =
        serde_json::json!({"Control":{"Hyperlink":{"text":"A","url":"https://e.invalid/a b"}}});
    let bytes = hwpforge::ops::from_json(&value.to_string(), &Default::default()).unwrap().bytes;
    let tmp = test_tmp();
    let input = tmp.join("input.hwpx");
    let output = tmp.join("output.md");
    std::fs::write(&input, bytes).unwrap();
    let (_, _, stderr, exit) =
        run_json_with_stdout(&["to-md", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(exit, 0, "{stderr}");
    let warnings: Vec<serde_json::Value> =
        stderr.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(
        warnings,
        vec![
            serde_json::json!({"status":"warning","code":"REPRESENTATION_LOST","message":"Markdown write representation lost: kind=hyperlink, reason=url_not_allowed, locations=[section 0: paragraphs[0].runs[0]]"})
        ]
    );
    assert_eq!(std::fs::read_to_string(output).unwrap(), "A");
}

// 이것을 실패시키는 것: 수식 종류 손실 기록을 제거하기.
#[test]
fn to_md_reports_equation_loss_in_text_and_json() {
    const EXPECTED_MESSAGE: &str = "Markdown write representation lost: kind=equation, reason=kind_projected_to_text, locations=[section 0: paragraphs[0].runs[0]]";

    let mut value: serde_json::Value =
        serde_json::from_str(&warning_inputs::plain_document_json()).unwrap();
    value["document"]["sections"][0]["paragraphs"][0]["runs"][0]["content"] = serde_json::json!({
        "Control": {
            "Equation": {
                "script": "x",
                "width": 1000,
                "height": 1000,
                "base_line": 70,
                "text_color": 0,
                "font": "HancomEQN"
            }
        }
    });

    let bytes = hwpforge::ops::from_json(&value.to_string(), &Default::default()).unwrap().bytes;
    let tmp = test_tmp();
    let input = tmp.join("input.hwpx");
    let output = tmp.join("output.md");
    std::fs::write(&input, bytes).unwrap();
    let message = EXPECTED_MESSAGE;
    let (_, stderr, exit) =
        run(&["to-md", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(exit, 0, "{stderr}");
    assert_eq!(stderr, format!("Warning: {message}\n"));
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "$x$");
    let (_, _, stderr, exit) =
        run_json_with_stdout(&["to-md", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(exit, 0, "{stderr}");
    let warnings: Vec<serde_json::Value> =
        stderr.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(
        warnings,
        vec![
            serde_json::json!({"status":"warning","code":"REPRESENTATION_LOST","message":message})
        ]
    );
}

// 이것을 실패시키는 것: 빈 주석 생략 또는 해당 경고 기록을 제거하기.
#[test]
fn to_md_omits_empty_notes_and_reports_text_and_json() {
    const EXPECTED_FOOTNOTE_MESSAGE: &str = "Markdown write representation lost: kind=footnote, reason=empty_note, locations=[section 0: paragraphs[0].runs[1]]";
    const EXPECTED_ENDNOTE_MESSAGE: &str = "Markdown write representation lost: kind=endnote, reason=empty_note, locations=[section 0: paragraphs[0].runs[1]]";

    for (tag, message) in
        [("Footnote", EXPECTED_FOOTNOTE_MESSAGE), ("Endnote", EXPECTED_ENDNOTE_MESSAGE)]
    {
        let mut value: serde_json::Value =
            serde_json::from_str(&warning_inputs::plain_document_json()).unwrap();
        let p = &mut value["document"]["sections"][0]["paragraphs"][0];
        let mut before = p["runs"][0].clone();
        before["content"] = serde_json::json!({"Text":"BEFORE"});
        let mut after = before.clone();
        after["content"] = serde_json::json!({"Text":"AFTER"});
        let mut inner = p.clone();
        inner["runs"] = serde_json::json!([{ "content":{"Text":" \t"},"char_shape_id":0 }]);
        let mut note = before.clone();
        note["content"] = serde_json::json!({"Control":{tag:{"paragraphs":[inner]}}});
        p["runs"] = serde_json::json!([before, note, after]);
        let bytes =
            hwpforge::ops::from_json(&value.to_string(), &Default::default()).unwrap().bytes;
        let tmp = test_tmp();
        let input = tmp.join("input.hwpx");
        let output = tmp.join("output.md");
        std::fs::write(&input, bytes).unwrap();
        let (_, stderr, exit) =
            run(&["to-md", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
        assert_eq!(exit, 0, "{stderr}");
        assert_eq!(stderr, format!("Warning: {message}\n"));
        assert_eq!(std::fs::read_to_string(&output).unwrap(), "BEFOREAFTER");
        let (stdout, _, stderr, exit) = run_json_with_stdout(&[
            "to-md",
            input.to_str().unwrap(),
            "-o",
            output.to_str().unwrap(),
        ]);
        assert_eq!(
            warnings::collect("to-md", &stdout, &stderr, exit).unwrap(),
            vec![serde_json::json!({
            "status":"warning",
            "code":"REPRESENTATION_LOST",
            "message":message}
            )]
        );
        assert_eq!(std::fs::read_to_string(&output).unwrap(), "BEFOREAFTER");
    }
}

// 이것을 실패시키는 것: CLI 경고 필터에서 Decode 갈래를 빼기.
#[test]
fn to_md_surfaces_a_missing_picture_warning() {
    let input = fixture("images/f6-dangling-image.hwpx");
    let tmp = test_tmp();
    let (value, stderr, code) =
        run_json(&["to-md", input.to_str().unwrap(), "-o", tmp.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let mut keys: Vec<_> = value.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["images", "output", "status"]);
    let warnings: Vec<serde_json::Value> = stderr
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|line| line["code"] == "IMAGE_REFERENCE_UNRESOLVED")
        .collect();
    assert_eq!(warnings.len(), 1, "{stderr}");
    assert_eq!(warnings[0]["status"], "warning");
    assert!(!warnings[0]["message"].as_str().unwrap().is_empty());
}
