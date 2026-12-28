use super::*;

#[test]
fn insert_para_adds_paragraph_and_diff_confirms_delta() {
    let f = fixture("plain_paragraphs.hwpx");
    let tmp = test_tmp();
    let out = tmp.join("inserted.hwpx");
    let (value, _, code) = run_json(&[
        "insert-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--anchor",
        "1",
        "--text",
        "삽입된 문단",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(value["status"], "ok");

    // The diff verifies exactly one paragraph was added.
    let (d, _, dc) = run_json(&["diff", f.to_str().unwrap(), out.to_str().unwrap()]);
    assert_eq!(dc, 0);
    let added: Vec<_> = d["diff"]["semantic"]["paragraphs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["kind"] == "added")
        .collect();
    assert_eq!(added.len(), 1);
    assert_eq!(added[0]["after"], "삽입된 문단");
}

#[test]
fn insert_para_batch_adds_block_and_diff_confirms_delta() {
    // Repeated --text inserts a contiguous block in one verified edit; the
    // diff must report exactly the declared block, in order.
    let f = fixture("plain_paragraphs.hwpx");
    let tmp = test_tmp();
    let out = tmp.join("inserted-batch.hwpx");
    let (value, _, code) = run_json(&[
        "insert-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--anchor",
        "1",
        "--text",
        "블록 하나",
        "--text",
        "블록 둘",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(value["status"], "ok");
    assert_eq!(value["inserted"], 2);

    let (d, _, dc) = run_json(&["diff", f.to_str().unwrap(), out.to_str().unwrap()]);
    assert_eq!(dc, 0);
    let added: Vec<_> = d["diff"]["semantic"]["paragraphs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["kind"] == "added")
        .collect();
    assert_eq!(added.len(), 2);
    assert_eq!(added[0]["after"], "블록 하나");
    assert_eq!(added[1]["after"], "블록 둘");
}

#[test]
fn delete_para_removes_paragraph_and_rejects_section_properties() {
    let f = fixture("plain_paragraphs.hwpx");
    let tmp = test_tmp();
    let out = tmp.join("deleted.hwpx");
    let (value, _, code) = run_json(&[
        "delete-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--index",
        "2",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(value["deleted"], 1);
    // Plain paragraphs produce no advisories; the field is always present.
    assert_eq!(value["warnings"].as_array().map(Vec::len), Some(0));

    // Deleting paragraph 0 (secPr carrier) is refused.
    let (err, _, ec) = run_json(&[
        "delete-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--index",
        "0",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(ec, 1);
    assert_eq!(err["code"], "SECTION_PROPERTIES_PARAGRAPH");
}

#[test]
fn structural_edit_text_mode_and_error_codes() {
    let f = fixture("plain_paragraphs.hwpx");
    let tmp = test_tmp();
    let out = tmp.join("o.hwpx");

    // Text-mode success prints "Wrote ...".
    let (stdout, _, code) = run(&[
        "insert-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--anchor",
        "1",
        "--text",
        "텍스트모드",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert!(stdout.contains("Wrote"), "stdout: {stdout}");

    // delete with no --index.
    let (err, _, c) = run_json(&[
        "delete-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(c, 1);
    assert_eq!(err["code"], "DELETE_NO_TARGET");

    // multiline insert text.
    let (err, _, c) = run_json(&[
        "insert-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--anchor",
        "1",
        "--text",
        "줄1\n줄2",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(c, 1);
    assert_eq!(err["code"], "MULTI_PARAGRAPH_TEXT");
}

#[test]
fn structural_edit_batch_and_structural_rejections() {
    // 이것을 실패시키는 것: StructuralEditError::Codec 매핑을 InvalidInput으로 변경.
    let f = fixture("plain_paragraphs.hwpx"); // 4 paragraphs, index 0 = secPr
    let tmp = test_tmp();
    let out = tmp.join("o.hwpx");

    // Deleting every paragraph empties the section (this check precedes the
    // secPr guard, so it reports EMPTY_SECTION even though index 0 is secPr).
    let (err, _, c) = run_json(&[
        "delete-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--index",
        "0",
        "--index",
        "1",
        "--index",
        "2",
        "--index",
        "3",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(c, 1);
    assert_eq!(err["code"], "EMPTY_SECTION");

    // Duplicate target.
    let (err, _, c) = run_json(&[
        "delete-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--index",
        "1",
        "--index",
        "1",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(c, 1);
    assert_eq!(err["code"], "DUPLICATE_TARGET");

    // Insert-before the secPr carrier.
    let (err, _, c) = run_json(&[
        "insert-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--anchor",
        "0",
        "--before",
        "--text",
        "맨앞",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(c, 1);
    assert_eq!(err["code"], "INSERT_BEFORE_SECTION_PROPERTIES");

    // Insert JSON output shape (before an anchor).
    let (v, _, c) = run_json(&[
        "insert-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--anchor",
        "2",
        "--before",
        "--text",
        "앞삽입",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(c, 0);
    assert_eq!(v["position"], "before");
    assert_eq!(v["anchor"], 2);

    // delete-para text-mode success prints "Wrote ...".
    let (stdout, _, c) = run(&[
        "delete-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--index",
        "2",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(c, 0);
    assert!(stdout.contains("Wrote"), "stdout: {stdout}");

    // Non-HWPX input → codec error, exit code 2.
    let garbage = tmp.join("g.hwpx");
    std::fs::write(&garbage, b"not a zip").unwrap();
    let (err, _, c) = run_json(&[
        "delete-para",
        garbage.to_str().unwrap(),
        "--section",
        "0",
        "--index",
        "0",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(c, 2);
    assert_eq!(err["code"], "DECODE_FAILED");
}

#[test]
fn structural_edit_write_failure_and_batch_json_shape() {
    let f = fixture("plain_paragraphs.hwpx");
    let tmp = test_tmp();

    // Unwritable output path → FILE_WRITE_FAILED, exit code 2.
    let bad = "/nonexistent-dir-e4/out.hwpx";
    let (err, _, c) = run_json(&[
        "insert-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--anchor",
        "1",
        "--text",
        "x",
        "-o",
        bad,
    ]);
    assert_eq!(c, 2);
    assert_eq!(err["code"], "FILE_WRITE_FAILED");

    let (err, _, c) = run_json(&[
        "delete-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--index",
        "1",
        "-o",
        bad,
    ]);
    assert_eq!(c, 2);
    assert_eq!(err["code"], "FILE_WRITE_FAILED");

    // Batch delete success JSON carries the requested indices.
    let out = tmp.join("o.hwpx");
    let (v, _, c) = run_json(&[
        "delete-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--index",
        "1",
        "--index",
        "3",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(c, 0);
    assert_eq!(v["deleted"], 2);
    assert_eq!(v["indices"], serde_json::json!([1, 3]));
}

#[test]
fn insert_para_surfaces_layout_cache_dropped_decode_warning() {
    let f = fixture("layout/stale-line-cache.hwpx");
    let tmp = test_tmp();
    let out = tmp.join("inserted.hwpx");
    let (value, _, code) = run_json(&[
        "insert-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--anchor",
        "0",
        "--text",
        "새 문단",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{value}");
    assert!(
        value["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or_default().starts_with("LAYOUT_CACHE_DROPPED")),
        "{value}"
    );

    let out2 = tmp.join("inserted2.hwpx");
    let (_, text_stderr, code2) = run(&[
        "insert-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--anchor",
        "0",
        "--text",
        "새 문단",
        "-o",
        out2.to_str().unwrap(),
    ]);
    assert_eq!(code2, 0);
    assert!(text_stderr.contains("warning: LAYOUT_CACHE_DROPPED"), "{text_stderr}");
}

#[test]
fn insert_para_has_empty_warnings_on_a_clean_fixture() {
    let f = fixture("structural/plain_paragraphs.hwpx");
    let tmp = test_tmp();
    let out = tmp.join("inserted.hwpx");
    let (value, stderr, code) = run_json(&[
        "insert-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--anchor",
        "1",
        "--text",
        "새 문단",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["warnings"].as_array().map(Vec::len), Some(0), "{value}");
    assert!(stderr.is_empty(), "{stderr}");
}

#[test]
fn delete_para_surfaces_layout_cache_dropped_decode_warning() {
    let f = fixture("layout/stale-line-cache.hwpx");
    let tmp = test_tmp();
    let out = tmp.join("deleted.hwpx");
    let (value, _, code) = run_json(&[
        "delete-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--index",
        "3",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{value}");
    assert!(
        value["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or_default().starts_with("LAYOUT_CACHE_DROPPED")),
        "{value}"
    );

    let out2 = tmp.join("deleted2.hwpx");
    let (_, text_stderr, code2) = run(&[
        "delete-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--index",
        "3",
        "-o",
        out2.to_str().unwrap(),
    ]);
    assert_eq!(code2, 0);
    assert!(text_stderr.contains("warning: LAYOUT_CACHE_DROPPED"), "{text_stderr}");
}

#[test]
fn delete_para_has_empty_warnings_on_a_clean_fixture() {
    let f = fixture("structural/plain_paragraphs.hwpx");
    let tmp = test_tmp();
    let out = tmp.join("deleted.hwpx");
    let (value, stderr, code) = run_json(&[
        "delete-para",
        f.to_str().unwrap(),
        "--section",
        "0",
        "--index",
        "2",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["warnings"].as_array().map(Vec::len), Some(0), "{value}");
    assert!(stderr.is_empty(), "{stderr}");
}

use super::preview_fixture as preserving_fixture;

// 이것을 실패시키는 것: CLI 원문 삭제 성공 거부, Preview 경고 누락, 실패 뒤 파일 생성/덮어쓰기.
#[test]
fn preserving_delete_matches_codec_and_preserves_failed_output() {
    let dir = test_tmp();
    let input = dir.join("preserving-input.hwpx");
    let output = dir.join("preserving-output.hwpx");
    let absent = dir.join("preserving-absent.hwpx");
    let base = preserving_fixture::paragraph_base();
    std::fs::write(&input, &base).unwrap();
    let codec = hwpforge_smithy_hwpx::HwpxStructuralEditor::delete_paragraphs(
        &base,
        &[hwpforge_smithy_hwpx::ParagraphLocator { section: 0, index: 1 }],
    )
    .unwrap();
    let (value, _, code) = run_json(&[
        "delete-para",
        input.to_str().unwrap(),
        "--section",
        "0",
        "--index",
        "1",
        "-o",
        output.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(std::fs::read(&output).unwrap(), codec);
    let warnings = value["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].as_str().unwrap().starts_with("PREVIEW_REMOVED:"));
    for path in [&output, &absent] {
        let (_, _, code) = run_json(&[
            "delete-para",
            input.to_str().unwrap(),
            "--section",
            "0",
            "--index",
            "0",
            "-o",
            path.to_str().unwrap(),
        ]);
        assert_eq!(code, 2);
    }
    assert_eq!(std::fs::read(&output).unwrap(), codec);
    assert!(!absent.exists());
}

// 이것을 실패시키는 것: 규칙 코드 가림, 삭제 안내 누락, 거부 뒤 출력 파일 생성.
#[test]
fn preserving_delete_refusals_keep_public_codes_and_no_output() {
    use super::errors::cell_package as package;
    use hwpforge_smithy_hwpx::{HwpxStructuralEditor, ParagraphLocator, StructuralEditError};
    let dir = test_tmp();
    let input = dir.join("refusal.hwpx");
    let output = dir.join("absent.hwpx");
    let base = preserving_fixture::paragraph_base();

    for (bytes, index, expected) in [
        (
            package::splice(
                &base,
                "id=\"701\" paraPrIDRef=\"0\" styleIDRef=\"0\" pageBreak=\"0\"",
                "id=\"701\" paraPrIDRef=\"0\" styleIDRef=\"0\" pageBreak=\"1\"",
            ),
            1,
            "HARD_BREAK_LOSS",
        ),
        (base.clone(), 0, "PROTECTED_FIELD_RANGE"),
        (
            package::splice(&base, "id=\"701\"", "id=\"701\" mystery='1'"),
            1,
            "INPUT_ENTRIES_NOT_CARRIED",
        ),
    ] {
        std::fs::write(&input, &bytes).unwrap();
        let (info, _, exit) = run_json(&[
            "delete-para",
            input.to_str().unwrap(),
            "--section",
            "0",
            "--index",
            &index.to_string(),
            "-o",
            output.to_str().unwrap(),
        ]);
        assert_eq!(exit, if expected == "PROTECTED_FIELD_RANGE" { 2 } else { 1 }, "{info}");
        assert_eq!(info["code"], expected);
        if expected == "INPUT_ENTRIES_NOT_CARRIED" {
            let StructuralEditError::PreservingDeleteRefused { admission, reason } =
                HwpxStructuralEditor::delete_paragraphs(
                    &bytes,
                    &[ParagraphLocator { section: 0, index }],
                )
                .unwrap_err()
            else {
                panic!("expected preserving deletion refusal")
            };
            assert!(matches!(*admission, StructuralEditError::UncarriedZipEntries { .. }));
            assert_eq!(
                reason,
                "paragraph 0:1 could not be proven to be plain text or empty in the source"
            );
            assert_eq!(
                info["hint"],
                hwpforge::ops::OpsError::StructuralEdit(
                    StructuralEditError::PreservingDeleteRefused {
                        admission: Box::new(StructuralEditError::UncarriedZipEntries {
                            entries: Vec::new()
                        }),
                        reason: "source".into()
                    }
                )
                .hint()
                .unwrap()
            );
        }
        assert!(!output.exists());
    }
}

// 이것을 실패시키는 것: CLI 삽입 거부의 우선 분기 제거.
#[test]
fn preserving_insert_matches_codec_and_writes_no_output_on_refusal() {
    use super::errors::cell_package as package;
    use hwpforge_smithy_hwpx::{HwpxStructuralEditor, InsertPosition, ParagraphLocator};
    let dir = test_tmp();
    let input = dir.join("insert-input.hwpx");
    let output = dir.join("insert-output.hwpx");
    let absent = dir.join("insert-absent.hwpx");
    let base = preserving_fixture::paragraph_base();
    std::fs::write(&input, &base).unwrap();
    let codec = HwpxStructuralEditor::insert_paragraphs(
        &base,
        ParagraphLocator { section: 0, index: 1 },
        InsertPosition::After,
        &["추가".into()],
    )
    .unwrap();
    let (info, _, code) = run_json(&[
        "insert-para",
        input.to_str().unwrap(),
        "--section",
        "0",
        "--anchor",
        "1",
        "--text",
        "추가",
        "-o",
        output.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{info}");
    assert_eq!(std::fs::read(&output).unwrap(), codec);
    assert_eq!(
        info["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w.as_str().unwrap().split(':').next().unwrap())
            .collect::<Vec<_>>(),
        ["PREVIEW_REMOVED"]
    );
    let bad = package::splice(&base, "<hp:t>삭제할 문단", "<hp:t charStyleIDRef='0'>삭제할 문단");
    std::fs::write(&input, &bad).unwrap();
    let (info, _, code) = run_json(&[
        "insert-para",
        input.to_str().unwrap(),
        "--section",
        "0",
        "--anchor",
        "1",
        "--text",
        "추가",
        "-o",
        absent.to_str().unwrap(),
    ]);
    assert_eq!(code, 1);
    assert_eq!(info["code"], "INPUT_ENTRIES_NOT_CARRIED");
    assert_eq!(
        info["message"].as_str().unwrap().matches("; source-preserving insertion: ").count(),
        1
    );
    assert_eq!(info["hint"], "원문 보존 삽입이 거부됐습니다. 메시지 끝의 사유가 문서·구역 단위라면 기준 문단을 바꿔도 해결되지 않습니다. 기준 문단에 관한 사유라면 다른 문단을 기준으로 삼으세요.");
    assert!(!absent.exists());
    std::fs::write(&input, &base).unwrap();
    let (info, _, code) = run_json(&[
        "insert-para",
        input.to_str().unwrap(),
        "--section",
        "0",
        "--anchor",
        "0",
        "--before",
        "--text",
        "추가",
        "-o",
        absent.to_str().unwrap(),
    ]);
    assert_eq!(code, 1);
    assert_eq!(info["code"], "INSERT_BEFORE_SECTION_PROPERTIES");
    assert!(!absent.exists());
}
