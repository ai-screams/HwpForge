use super::*;
#[path = "../../../hwpforge/tests/support/docx.rs"]
mod docx;

// 이것을 실패시키는 것: 확장자로 거부, ImportMeta 대신 경고 문자열/횟수 요약 출력.
#[test]
fn converts_package_content_with_an_unrelated_extension() {
    let tmp = test_tmp();
    let input = tmp.join("input.bin");
    let output = tmp.join("out.hwpx");
    std::fs::write(
        &input,
        docx::package_with_defaults(
            "<w:p><w:r><w:t>가</w:t></w:r></w:p>",
            "<Relationship Id='opaque0' Type='urn:test:opaque' Target='opaque.xml'/>",
        ),
    )
    .unwrap();
    let (value, stderr, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{value} {stderr}");
    let expected: serde_json::Value = serde_json::from_str(include_str!(
        "../../../hwpforge-bindings-py/tests/data/import-report.json"
    ))
    .unwrap();
    assert_eq!(value, expected);
    assert_eq!(stderr, "");
    let decoded =
        hwpforge_smithy_hwpx::HwpxDecoder::decode(&std::fs::read(&output).unwrap()).unwrap();
    assert_eq!(decoded.document.sections()[0].paragraphs[0].text_content(), "가");
}

// 이것을 실패시키는 것: 필드 명령 경고의 count를 1로 초기화하거나 첫 위치/후속 생략 표시 누락.
// 이것을 실패시키는 것: 쪽 기본값 경고 삭제 또는 위치 변경.
#[test]
fn text_output_reports_first_location_and_total_occurrences() {
    let tmp = test_tmp();
    let input = tmp.join("input.docx");
    let output = tmp.join("out.hwpx");
    std::fs::write(
        &input,
        docx::package_with_defaults(
            "<w:p><w:fldSimple w:instr='DATE'><w:r><w:t>본문</w:t></w:r></w:fldSimple><w:fldSimple w:instr='TIME'><w:r><w:t>저장 결과</w:t></w:r></w:fldSimple></w:p>",
            "",
        ),
    )
    .unwrap();
    let (stdout, stderr, code) =
        run(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, format!("Generated {} (1 sections, 1 paragraphs)\n", output.display()));
    assert_eq!(stderr, "[convert-docx] DOCX_FIELD_INSTRUCTION_OMITTED: total 2; first body.xml:fldSimple#4; subsequent locations omitted: yes; Field instruction discarded; saved result retained (total 2 occurrences; first example only; subsequent locations omitted)\n[convert-docx] DOCX_PAGE_LAYOUT_APPROXIMATED: total 1; first body.xml:body#0; subsequent locations omitted: no; Missing section page setting uses Core defaults\n[convert-docx] DOCX_PAGE_LAYOUT_APPROXIMATED: total 1; first body.xml:body#0; subsequent locations omitted: no; Missing section page setting uses Core defaults\n");
}

// 이것을 실패시키는 것: 실패 후 출력 파일 생성, 종료 코드/오류 문구 변경, 확장자만으로 수용.
// 이것을 실패시키는 것: 변경 추적/한도 hint를 일반 DOCX 확인 안내로 대체.
#[test]
fn tracked_changes_and_non_docx_content_fail_without_output() {
    let tmp = test_tmp();
    let input = tmp.join("input.docx");
    let output = tmp.join("out.hwpx");
    std::fs::write(&input, docx::package("<w:p><w:ins><w:r><w:t>거부</w:t></w:r></w:ins></w:p>"))
        .unwrap();
    let (value, _, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert_eq!(value["code"], "DOCX_DECODE_FAILED");
    assert_eq!(value["message"], "DOCX part 'body.xml' at ins#4: tracked change 'ins'; accept all changes in Word or LibreOffice and retry");
    assert_eq!(value["hint"], "Accept all changes in Word or LibreOffice and retry");
    assert!(!output.exists());
    std::fs::write(&input, b"not a ZIP").unwrap();
    let (value, _, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert_eq!(value["code"], "DOCX_DECODE_FAILED");
    assert_eq!(value["hint"], "Check that the input is a valid DOCX document");
    assert!(!output.exists());
    let nested = format!("{}<w:p/>{}", "<w:smartTag>".repeat(130), "</w:smartTag>".repeat(130));
    std::fs::write(&input, docx::package(&nested)).unwrap();
    let (value, _, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert_eq!(value["code"], "DOCX_DECODE_FAILED");
    assert_eq!(value["hint"], "Reduce the document resource named in the error and retry");
    assert!(!output.exists());
}

// 이것을 실패시키는 것: 단일 경고에도 이후 위치가 생략되었다고 출력하거나 무경고 입력에 진단 추가(count > 1을 count >= 1로 변경).
// 이것을 실패시키는 것: 일곱 여백 속성이 모두 있어도 page_margins 기본값 경고 추가.
#[test]
fn single_and_no_warning_text_output_keep_their_counts() {
    let tmp = test_tmp();
    let input = tmp.join("in.docx");
    let output = tmp.join("out.hwpx");
    for (body, expected) in [
        ("<w:p><w:r><w:t>본문</w:t></w:r></w:p>", ""),
        ("<w:p><w:fldSimple w:instr='DATE'><w:r><w:t>본문</w:t></w:r></w:fldSimple></w:p>", "[convert-docx] DOCX_FIELD_INSTRUCTION_OMITTED: total 1; first body.xml:fldSimple#4; subsequent locations omitted: no; Field instruction discarded; saved result retained\n"),
    ] {
        std::fs::write(&input, docx::package_with_defaults(&format!("{body}<w:sectPr><w:pgSz w:w='11906' w:h='16838'/><w:pgMar w:top='0' w:right='0' w:bottom='0' w:left='0' w:header='0' w:footer='0' w:gutter='0'/></w:sectPr>"), "")).unwrap();
        let (stdout, stderr, code) = run(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
        assert_eq!(code, 0);
        assert_eq!(stderr, expected);
        assert_eq!(stdout, format!("Generated {} (1 sections, 1 paragraphs)\n", output.display()));
    }
}

// 이것을 실패시키는 것: 동일 파일 검사 제거 또는 문자열 경로 비교로 교체.
#[test]
fn output_aliases_cannot_overwrite_the_docx_input() {
    let tmp = test_tmp();
    let input = tmp.join("input.docx");
    let bytes = docx::package("<w:p/>");
    std::fs::write(&input, &bytes).unwrap();
    let hard = tmp.join("hard.hwpx");
    std::fs::hard_link(&input, &hard).unwrap();
    let mut outputs = vec![input.clone(), hard];
    #[cfg(unix)]
    {
        let link = tmp.join("link.hwpx");
        std::os::unix::fs::symlink(&input, &link).unwrap();
        outputs.push(link);
    }
    for output in outputs {
        let (value, _, code) =
            run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
        assert_eq!(code, 1);
        assert_eq!(value["code"], "INVALID_OUTPUT_PATH");
        assert_eq!(
            value["message"],
            format!("Output '{}' would overwrite the DOCX input", output.display())
        );
        assert!(value.get("hint").is_none());
        assert_eq!(std::fs::read(&input).unwrap(), bytes);
    }
}

// 이것을 실패시키는 것: DOCX I/O 종료 코드를 1로 복귀하거나 쓰기 오류를 FILE_NOT_FOUND로 분류.
#[test]
fn file_errors_keep_adapter_codes_and_exit_statuses() {
    let tmp = test_tmp();
    let input = tmp.join("input.docx");
    let output = tmp.join("out.hwpx");
    let (value, _, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert_eq!(value["code"], "FILE_NOT_FOUND");
    assert!(value.get("hint").is_none());
    assert!(!output.exists());
    let (value, _, code) =
        run_json(&["convert-docx", tmp.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert_eq!(value["code"], "FILE_READ_FAILED");
    assert!(value.get("hint").is_none());
    std::fs::write(&input, docx::package("<w:p/>")).unwrap();
    for output in [tmp.join("missing/out.hwpx"), tmp.to_path_buf()] {
        let (value, _, code) =
            run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
        assert_eq!(code, 2);
        assert_eq!(value["code"], "FILE_WRITE_FAILED");
        assert!(value["message"]
            .as_str()
            .unwrap()
            .starts_with(&format!("Cannot write '{}':", output.display())));
        assert!(value.get("hint").is_none());
    }
}

// 이것을 실패시키는 것: 출력 경로 확인 실패를 무시하고 쓰기를 시도.
#[cfg(unix)]
#[test]
fn output_verification_failure_uses_the_write_error_code() {
    let tmp = test_tmp();
    let input = tmp.join("input.docx");
    let output = tmp.join("loop.hwpx");
    std::fs::write(&input, docx::package("<w:p/>")).unwrap();
    std::os::unix::fs::symlink(&output, &output).unwrap();
    let (value, _, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert_eq!(value["code"], "FILE_WRITE_FAILED");
    assert!(value["message"]
        .as_str()
        .unwrap()
        .starts_with(&format!("Cannot verify output '{}':", output.display())));
    assert!(value.get("hint").is_none());
}

// 이것을 실패시키는 것: 동일 파일 검사를 변환 뒤로 옮기기(그러면 DOCX_DECODE_FAILED·종료 2).
#[test]
fn same_file_output_is_rejected_before_decoding_an_invalid_input() {
    let tmp = test_tmp();
    let input = tmp.join("input.docx");
    std::fs::write(&input, b"not a ZIP").unwrap();
    let (value, _, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", input.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert_eq!(value["code"], "INVALID_OUTPUT_PATH");
    assert_eq!(std::fs::read(&input).unwrap(), b"not a ZIP");
}

// 이것을 실패시키는 것: distribute를 Left로 대체·경고 유지, 문단이 다른 paraPr를 참조하거나 HWPX horizontal을 잘못 출력.
#[test]
fn distribute_uses_referenced_hwpx_alignment_without_warnings() {
    use std::io::Read;

    let tmp = test_tmp();
    let input = tmp.join("distribute.docx");
    let output = tmp.join("distribute.hwpx");
    std::fs::write(&input, docx::package_with_defaults("<w:p><w:r><w:t>왼쪽</w:t></w:r></w:p><w:p><w:pPr><w:jc w:val='distribute'/></w:pPr><w:r><w:t>배분 정렬</w:t></w:r></w:p><w:sectPr><w:pgSz w:w='11906' w:h='16838'/><w:pgMar w:top='0' w:right='0' w:bottom='0' w:left='0' w:header='0' w:footer='0' w:gutter='0'/></w:sectPr>", "")).unwrap();
    let (value, stderr, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{value} {stderr}");
    assert_eq!(value["warnings"], serde_json::json!([]));
    assert_eq!(stderr, "");
    let mut zip = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let mut header = String::new();
    zip.by_name("Contents/header.xml").unwrap().read_to_string(&mut header).unwrap();
    let mut section = String::new();
    zip.by_name("Contents/section0.xml").unwrap().read_to_string(&mut section).unwrap();
    let header = xml::Element::parse(&header);
    let section = xml::Element::parse(&section);
    let paragraphs: Vec<_> = section.children.iter().filter(|p| p.name == "hp:p").collect();
    assert_eq!(paragraphs.len(), 2);
    let properties = header.find("hh:paraProperties");
    let actual: Vec<_> = paragraphs
        .iter()
        .map(|p| {
            properties
                .children
                .iter()
                .find(|s| s.name == "hh:paraPr" && s.attr("id") == p.attr("paraPrIDRef"))
                .unwrap()
                .child("hh:align")
                .attr("horizontal")
                .unwrap()
        })
        .collect();
    assert_eq!(actual, ["LEFT", "DISTRIBUTE"]);
}

// 이것을 실패시키는 것: 물리 줄 간격을 반값으로 넘기거나 case/default를 뒤집고 참조하지 않는 모양만 검사.
#[test]
fn physical_spacing_uses_both_referenced_hwpx_branches() {
    use std::io::Read;

    let tmp = test_tmp();
    let input = tmp.join("spacing.docx");
    let output = tmp.join("spacing.hwpx");
    let body: String = [("exact", 400), ("atLeast", 360)]
        .iter()
        .map(|(rule, line)| format!("<w:p><w:pPr><w:spacing w:line='{line}' w:lineRule='{rule}'/></w:pPr><w:r><w:rPr><w:rFonts w:ascii='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='22'/></w:rPr><w:t>한글</w:t></w:r></w:p>"))
        .collect();
    std::fs::write(&input, docx::package(&body)).unwrap();
    let (value, stderr, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{value} {stderr}");
    let mut zip = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let mut header = String::new();
    zip.by_name("Contents/header.xml").unwrap().read_to_string(&mut header).unwrap();
    let mut section = String::new();
    zip.by_name("Contents/section0.xml").unwrap().read_to_string(&mut section).unwrap();
    let header = xml::Element::parse(&header);
    let section = xml::Element::parse(&section);
    let properties = header.find("hh:paraProperties");
    let actual: Vec<_> = section
        .children
        .iter()
        .filter(|p| p.name == "hp:p")
        .map(|p| {
            let shape = properties
                .children
                .iter()
                .find(|s| s.name == "hh:paraPr" && s.attr("id") == p.attr("paraPrIDRef"))
                .unwrap();
            let switch = shape.child("hp:switch");
            let case = switch.child("hp:case").child("hh:lineSpacing");
            let default = switch.child("hp:default").child("hh:lineSpacing");
            (
                case.attr("type").unwrap(),
                case.attr("value").unwrap(),
                default.attr("type").unwrap(),
                default.attr("value").unwrap(),
            )
        })
        .collect();
    assert_eq!(
        actual,
        [("FIXED", "2000", "FIXED", "4000"), ("AT_LEAST", "1800", "AT_LEAST", "3600")]
    );
}

fn font_space_properties(output: &std::path::Path) -> xml::Element {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let mut header = String::new();
    zip.by_name("Contents/header.xml").unwrap().read_to_string(&mut header).unwrap();
    xml::Element::parse(&header)
}

fn assert_body_font_space(output: &std::path::Path, header: &xml::Element, heights: &[&str]) {
    use std::io::Read;
    let properties = header.find("hh:charProperties");
    let mut zip = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let mut text = String::new();
    zip.by_name("Contents/section0.xml").unwrap().read_to_string(&mut text).unwrap();
    let section = xml::Element::parse(&text);
    let mut references = std::collections::BTreeSet::new();
    for paragraph in &section.children {
        assert_eq!(paragraph.name, "hp:p");
        for run in &paragraph.children {
            if run.name == "hp:run" {
                references.insert(run.attr("charPrIDRef").unwrap());
            }
        }
    }
    assert!(!references.is_empty());
    let mut actual_heights = Vec::new();
    for reference in &references {
        let shape = properties.children.iter().find(|s| s.attr("id") == Some(*reference)).unwrap();
        assert_eq!(shape.attr("useFontSpace"), Some("1"), "body reference {reference}");
        actual_heights.push(shape.attr("height").unwrap());
    }
    actual_heights.sort_unstable();
    assert_eq!(actual_heights, heights);
    // The bridge's built-in styles are unused by these body paragraphs.
    assert!(properties.children.iter().any(|shape| {
        !references.contains(shape.attr("id").unwrap()) && shape.attr("useFontSpace") == Some("0")
    }));
}

// 이것을 실패시키는 것: DOCX 본문 run·빈 문단·문단 끝이 useFontSpace=0인 모양을 참조,
// 본문 참조 대신 미사용 모양만 확인하거나 facade가 bridge 기본값까지 덮어씀.
#[test]
fn docx_font_space_covers_body_references_and_preserves_bridge_defaults() {
    use std::io::{Cursor, Read, Write};
    let tmp = test_tmp();
    let input = tmp.join("font-space.docx");
    let output = tmp.join("font-space.hwpx");
    // No text and no definitions still create a DOCX fallback character shape.
    std::fs::write(&input, docx::package("<w:p/>")).unwrap();
    let (value, stderr, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{value} {stderr}");
    let header = font_space_properties(&output);
    assert_body_font_space(&output, &header, &["1000"]);

    let source = docx::package_with_defaults(
        "<w:p/><w:p><w:pPr><w:rPr><w:sz w:val='26'/></w:rPr></w:pPr><w:r><w:rPr><w:sz w:val='24'/></w:rPr><w:t>A B</w:t></w:r><w:r><w:rPr><w:rStyle w:val='character'/></w:rPr><w:t>가 나</w:t></w:r></w:p>", "");
    let mut source = zip::ZipArchive::new(Cursor::new(source)).unwrap();
    let mut package = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..source.len() {
        let mut part = source.by_index(i).unwrap();
        let mut text = String::new();
        part.read_to_string(&mut text).unwrap();
        if part.name().unwrap() == "styles.xml" {
            text = text.replace("</w:styles>", "<w:style w:type='paragraph' w:styleId='unused'><w:rPr><w:sz w:val='30'/></w:rPr></w:style><w:style w:type='character' w:styleId='character'><w:rPr><w:sz w:val='28'/></w:rPr></w:style></w:styles>");
        }
        package.start_file(part.name().unwrap(), zip::write::SimpleFileOptions::default()).unwrap();
        package.write_all(text.as_bytes()).unwrap();
    }
    std::fs::write(&input, package.finish().unwrap().into_inner()).unwrap();
    let (value, stderr, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{value} {stderr}");
    let header = font_space_properties(&output);
    let properties = header.find("hh:charProperties");
    assert_body_font_space(&output, &header, &["1000", "1200", "1300", "1400"]);
    // The unused named definition must also survive projection.
    let style = header
        .find("hh:styles")
        .children
        .iter()
        .find(|style| style.attr("name") == Some("import_p_000000"))
        .unwrap();
    let definition = properties
        .children
        .iter()
        .find(|shape| shape.attr("id") == style.attr("charPrIDRef"))
        .unwrap();
    assert_eq!(definition.attr("height"), Some("1500"));
}

// 이것을 실패시키는 것: Blueprint 기본값 또는 공용 HWPX 인코더에서 useFontSpace를 1로 변경.
#[test]
fn markdown_font_space_retains_hancom_defaults() {
    let tmp = test_tmp();
    let input = tmp.join("font-space.md");
    let output = tmp.join("font-space.hwpx");
    std::fs::write(&input, "# 제목\n\n본문 **굵게** *기울임*\n").unwrap();
    let (value, stderr, code) =
        run_json(&["convert", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{value} {stderr}");
    let header = font_space_properties(&output);
    let properties = header.find("hh:charProperties");
    assert!(!properties.children.is_empty());
    for shape in &properties.children {
        assert_eq!(shape.name, "hh:charPr");
        assert_eq!(shape.attr("useFontSpace"), Some("0"));
    }
}

// 이것을 실패시키는 것: ImportMeta 경고의 context 소실, count를 1로 초기화, 첫 표 run 위치 누락.
#[test]
fn table_border_space_warning_keeps_typed_import_context() {
    let tmp = test_tmp();
    let input = tmp.join("spacing.docx");
    let output = tmp.join("spacing.hwpx");
    std::fs::write(
        &input,
        docx::package_with_defaults(&docx::border_space_table(3, false).repeat(2), ""),
    )
    .unwrap();
    let (value, stderr, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{value} {stderr}");
    let ws: Vec<_> = value["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["code"] == "TABLE_BORDER_SPACE_APPROXIMATED")
        .collect();
    assert_eq!(ws.len(), 1);
    assert_eq!(
        ws[0]["context"],
        serde_json::json!({"format":"hwpx","stage":"encode","location":"section[0].para[0].run[0]","loss":"table_border_space","action":"project_unverified","count":2})
    );
}

// 이것을 실패시키는 것: import 경고를 CLI에서 재집계하거나 typed context/count를 버림.
#[test]
fn oversized_paragraph_marks_report_semantic_loss_in_json() {
    let tmp = test_tmp();
    let input = tmp.join("input.docx");
    let output = tmp.join("out.hwpx");
    let font = "<w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='Cambria'/>";
    let p=format!("<w:p><w:pPr><w:rPr>{font}<w:sz w:val='40'/></w:rPr></w:pPr><w:r><w:rPr>{font}<w:sz w:val='22'/></w:rPr><w:t>A</w:t></w:r></w:p>");
    std::fs::write(&input, docx::package_with_defaults(&p.repeat(2), "")).unwrap();
    let (v, stderr, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{v} {stderr}");
    let w = v["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["code"] == "PARAGRAPH_END_MARK_REPLACED")
        .unwrap();
    assert_eq!(
        w["context"],
        serde_json::json!({"format":"hwpx","stage":"encode","location":"section[0].para[0]","loss":"paragraph_end_mark_formatting","action":"replace_with_text_formatting","count":2})
    );
    assert!(output.exists());
}

// 이것을 실패시키는 것: CLI의 그림/store 누락, decode 경고의 first/count/stage 손실.
#[test]
fn embedded_inline_picture_and_failed_picture_diagnostics_reach_cli_output() {
    let tmp = test_tmp();
    let input = tmp.join("picture.docx");
    let output = tmp.join("picture.hwpx");
    let drawing = docx::inline_picture("picture", "914400", "457200");
    let relation = "<Relationship Id='picture' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/image' Target='photo.png'/>";
    for (bytes, expected_images) in
        [(b"\x89PNG\r\n\x1a\n".as_slice(), 1), (b"\xff\xd8\xff".as_slice(), 0)]
    {
        std::fs::write(
            &input,
            docx::package_with_images(
                &format!("<w:p><w:r>{drawing}{drawing}</w:r></w:p>"),
                relation,
                &[("photo.png", Some("image/png"), bytes)],
            ),
        )
        .unwrap();
        let (value, stderr, code) =
            run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
        assert_eq!(code, 0, "{value} {stderr}");
        let decoded =
            hwpforge_smithy_hwpx::HwpxDecoder::decode(&std::fs::read(&output).unwrap()).unwrap();
        assert_eq!(decoded.image_store.len(), expected_images);
        assert_eq!(value["sections"], 1);
        assert_eq!(value["paragraphs"], 1);
        let warnings = value["warnings"].as_array().unwrap();
        let images: Vec<_> = warnings
            .iter()
            .filter(|w| w["context"]["loss"] == "image_signature_mismatch")
            .collect();
        if expected_images == 0 {
            assert_eq!(images.len(), 1);
            assert_eq!(images[0]["context"]["count"], 2);
            assert_eq!(images[0]["context"]["part"], "body.xml");
            assert_eq!(images[0]["context"]["location"], "drawing#5");
            assert_eq!(images[0]["context"]["format"], "docx");
            assert_eq!(images[0]["context"]["stage"], "decode");
        } else {
            assert!(images.is_empty());
        }
    }
}

// 이것을 실패시키는 것: CLI의 부속 텍스트/동적 PAGE 전달 누락, 상속 시 경고 count 증가,
// 미해결 default의 ContentLost 문맥을 제외 경고로 변경.
#[test]
fn default_headers_and_dynamic_footers_preserve_cli_metadata_and_source_warnings() {
    let tmp = test_tmp();
    let input = tmp.join("headers.docx");
    let output = tmp.join("headers.hwpx");
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let body = format!("<w:p><w:pPr><w:sectPr xmlns:r='{r}'><w:headerReference w:type='default' r:id='h'/><w:footerReference w:type='default' r:id='f'/></w:sectPr></w:pPr><w:r><w:t>본문</w:t></w:r></w:p><w:sectPr xmlns:r='{r}'><w:headerReference w:type='default' r:id='missing'/></w:sectPr>");
    let header = format!("<w:hdr xmlns:w='{w}'><w:p><w:r><w:t>기관</w:t></w:r></w:p></w:hdr>");
    let footer = format!("<w:ftr xmlns:w='{w}'><w:p><w:r><w:t xml:space='preserve'>쪽 </w:t></w:r><w:fldSimple w:instr='PAGE'><w:r><w:t>7</w:t></w:r></w:fldSimple><w:fldSimple w:instr='DATE'><w:r><w:t>일자</w:t></w:r></w:fldSimple></w:p></w:ftr>");
    std::fs::write(
        &input,
        docx::package_with_ancillary(
            &body,
            &[("h", "header", "head.xml", &header), ("f", "footer", "foot.xml", &footer)],
        ),
    )
    .unwrap();
    let (value, stderr, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{value} {stderr}");
    assert_eq!(stderr, "");
    assert_eq!(value["sections"], 2);
    assert_eq!(value["paragraphs"], 2);
    let warnings = value["warnings"].as_array().unwrap();
    let field = warnings.iter().find(|w| w["context"]["loss"] == "field_function").unwrap();
    assert!(field["context"].get("count").is_none());
    assert_eq!(field["context"]["part"], "foot.xml");
    assert_eq!(field["context"]["location"], "fldSimple#8");
    assert_eq!(field["context"]["stage"], "decode");
    let missing =
        warnings.iter().find(|w| w["context"]["loss"] == "header_footer_reference").unwrap();
    assert_eq!(missing["code"], "DOCX_CONTENT_LOST");
    assert!(missing["context"].get("count").is_none());
    assert_eq!(missing["context"]["part"], "body.xml");
    let bytes = std::fs::read(&output).unwrap();
    let d = hwpforge_smithy_hwpx::HwpxDecoder::decode(&bytes).unwrap();
    assert_eq!(d.document.sections()[0].headers[0].paragraphs[0].text_content(), "기관");
    assert_eq!(d.document.sections()[1].headers[0].paragraphs[0].text_content(), "");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    use std::io::Read;
    for i in 0..2 {
        let mut s = String::new();
        archive
            .by_name(&format!("Contents/section{i}.xml"))
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        let s = xml::Element::parse(&s);
        let footer = s.descendants("hp:footer");
        assert_eq!(footer.len(), 1);
        let nums = footer[0].descendants("hp:autoNum");
        assert_eq!(nums.len(), 1);
        assert_eq!(nums[0].attr("numType"), Some("PAGE"));
    }
}
// 이것을 실패시키는 것: CLI 본문 링크 미보존, 경고 context/count 초기화 또는 facade와 다른 JSON 반환.
#[test]
fn external_links_and_target_losses_match_facade_json() {
    let tmp = test_tmp();
    let input = tmp.join("links.docx");
    let output = tmp.join("links.hwpx");
    let r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let body=format!("<w:p><w:hyperlink xmlns:r='{r}' r:id='a'><w:r><w:t>visible</w:t></w:r></w:hyperlink><w:hyperlink w:anchor='local'><w:r><w:t>saved</w:t></w:r></w:hyperlink></w:p><w:p><w:hyperlink w:anchor='local'><w:r><w:t>again</w:t></w:r></w:hyperlink></w:p>");
    let source=docx::package_with_defaults(&body,&format!("<Relationship Id='a' Type='{r}/hyperlink' Target='https://example.org/a#part' TargetMode='External'/>"));
    std::fs::write(&input, &source).unwrap();
    let facade = hwpforge::ops::convert_docx(&source).unwrap();
    let (value, stderr, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{value} {stderr}");
    assert_eq!(stderr, "");
    assert_eq!(value, serde_json::to_value(facade.meta()).unwrap());
    let losses: Vec<_> = value["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["code"] == "DOCX_LINK_TARGET_OMITTED")
        .collect();
    assert_eq!(losses.len(), 1);
    assert_eq!(
        losses[0]["context"],
        serde_json::json!({"format":"docx","stage":"decode","part":"body.xml","location":"hyperlink#7","loss":"hyperlink_target","action":"keep_text","count":2})
    );
    assert_eq!(std::fs::read(&output).unwrap(), facade.bytes);
}

// 이것을 실패시키는 것: CLI가 빈 warnings를 생략하거나 다른 HWPX bytes를 쓰면 facade 결과와 달라진다.
#[test]
fn clean_import_matches_facade_bytes_and_json() {
    let tmp = test_tmp();
    let input = tmp.join("clean.docx");
    let output = tmp.join("clean.hwpx");
    let source = docx::package_with_defaults("<w:p><w:r><w:t>본문</w:t></w:r></w:p><w:sectPr><w:pgSz w:w='11906' w:h='16838'/><w:pgMar w:top='0' w:right='0' w:bottom='0' w:left='0' w:header='0' w:footer='0' w:gutter='0'/></w:sectPr>", "");
    std::fs::write(&input, &source).unwrap();
    let facade = hwpforge::ops::convert_docx(&source).unwrap();
    let (value, stderr, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{value} {stderr}");
    assert_eq!(stderr, "");
    assert_eq!(value["warnings"], serde_json::json!([]));
    assert_eq!(value, serde_json::to_value(facade.meta()).unwrap());
    assert_eq!(std::fs::read(&output).unwrap(), facade.bytes);
}

// 이것을 실패시키는 것: 가나다 정규화 제거, chosung 대응 제거, 자모 명목 폭 제거.
#[test]
fn korean_numbering_preserves_cli_warnings_and_referenced_heads() {
    use std::io::Read;
    let tmp = test_tmp();
    let input = tmp.join("korean-numbering.docx");
    let output = tmp.join("korean-numbering.hwpx");
    let level = |format| {
        format!("<w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='{format}'/><w:lvlText w:val='%1.'/><w:pPr><w:ind w:left='720' w:hanging='720'/></w:pPr><w:rPr><w:sz w:val='22'/></w:rPr></w:lvl>")
    };
    let numbering = format!("<w:abstractNum w:abstractNumId='1'>{}</w:abstractNum><w:abstractNum w:abstractNumId='2'>{}</w:abstractNum><w:num w:numId='1'><w:abstractNumId w:val='1'/></w:num><w:num w:numId='2'><w:abstractNumId w:val='2'/></w:num><w:num w:numId='3'><w:abstractNumId w:val='2'/><w:lvlOverride w:ilvl='0'><w:startOverride w:val='3'/></w:lvlOverride></w:num>", level("ganada"), level("chosung"));
    let item = |id| {
        format!("<w:p><w:pPr><w:numPr><w:numId w:val='{id}'/><w:ilvl w:val='0'/></w:numPr></w:pPr><w:r><w:rPr><w:sz w:val='22'/></w:rPr><w:t>body</w:t></w:r></w:p>")
    };
    let body = format!("{}{}{}", item(1).repeat(16), item(2).repeat(16), item(3));
    std::fs::write(&input, docx::package_with_numbering(&body, &numbering)).unwrap();
    let (value, stderr, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{value} {stderr}");
    assert_eq!(stderr, "");
    let warnings = value["warnings"].as_array().unwrap();
    let splits: Vec<_> =
        warnings.iter().filter(|w| w["context"]["loss"] == "list_numbering_split").collect();
    assert_eq!(splits.len(), 1);
    assert_eq!(splits[0]["code"], "DOCX_VALUE_APPROXIMATED");
    assert_eq!(splits[0]["context"]["action"], "approximate");
    assert_eq!(splits[0]["context"]["count"], 2);
    assert!(!warnings.iter().any(|w| w["code"] == "DOCX_LIST_NUMBERING_LOST"
        || w["context"]["loss"] == "list_numbering_budget"
        || w["message"].as_str().unwrap().starts_with("list_marker_base_width lost at")));
    let mut zip = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let mut h = String::new();
    zip.by_name("Contents/header.xml").unwrap().read_to_string(&mut h).unwrap();
    let h = xml::Element::parse(&h);
    let mut section = String::new();
    zip.by_name("Contents/section0.xml").unwrap().read_to_string(&mut section).unwrap();
    let section = xml::Element::parse(&section);
    let heads: Vec<_> = section
        .descendants("hp:p")
        .into_iter()
        .map(|p| {
            let shape = h
                .descendants("hh:paraPr")
                .into_iter()
                .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
                .unwrap();
            let heading = shape.child("hh:heading");
            assert_eq!(heading.attr("type"), Some("NUMBER"));
            let n = h
                .descendants("hh:numbering")
                .into_iter()
                .find(|n| n.attr("id") == heading.attr("idRef"))
                .unwrap();
            (
                heading.attr("idRef").unwrap(),
                n.children
                    .iter()
                    .find(|h| h.name == "hh:paraHead" && h.attr("level") == Some("1"))
                    .unwrap(),
            )
        })
        .collect();
    assert_eq!(heads.len(), 33);
    assert_ne!(heads[13].0, heads[14].0);
    assert_eq!(heads[14].0, heads[15].0);
    assert_eq!(heads[16].0, heads[31].0);
    assert_ne!(heads[31].0, heads[32].0);
    for (_, head) in &heads[..16] {
        assert_eq!(head.attr("numFormat"), Some("HANGUL_SYLLABLE"));
        assert_eq!(head.attr("start"), Some("1"));
        assert_eq!(head.attr("widthAdjust"), Some("1950"));
        assert_eq!(head.text, "^1.");
    }
    for (_, head) in &heads[16..] {
        assert_eq!(head.attr("numFormat"), Some("HANGUL_JAMO"));
        assert_eq!(head.attr("widthAdjust"), Some("1950"));
    }
    assert_eq!(heads[32].1.attr("start"), Some("3"));
}

// 이것을 실패시키는 것: ops 최소 간격 context 소실/합산, 제외 문단 경고, 원본 규칙과 출력 참조 혼동.
#[test]
fn minimum_spacing_reports_editing_loss_per_output_paragraph() {
    let tmp = test_tmp();
    let input = tmp.join("minimum.docx");
    let output = tmp.join("minimum.hwpx");
    let font =
        "<w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='Cambria'/><w:sz w:val='22'/>";
    let mut body = String::new();
    for (text, line) in [("A", 220), ("B", 280), ("C", 290), ("", 220)] {
        body.push_str(&format!("<w:p><w:pPr><w:spacing w:line='{line}' w:lineRule='atLeast'/><w:rPr>{font}</w:rPr></w:pPr><w:r><w:rPr>{font}</w:rPr><w:t>{text}</w:t></w:r></w:p>"));
    }
    std::fs::write(&input, docx::package_with_defaults(&body, "")).unwrap();
    let mut previous = None;
    for _ in 0..2 {
        let (v, stderr, code) =
            run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
        assert_eq!(code, 0, "{v} {stderr}");
        let ws: Vec<_> = v["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|w| w["context"]["loss"] == "atleast_minimum")
            .collect();
        assert_eq!(ws.len(), 2);
        for (i, w) in ws.into_iter().enumerate() {
            assert_eq!(w["code"], "CONTENT_LOST");
            assert_eq!(
                w["context"],
                serde_json::json!({"format":"hwpx","stage":"encode","loss":"atleast_minimum","action":"replace_with_percentage","part":"Contents/section0.xml","location":format!("section[0].para[{i}]")})
            );
        }
        let bytes = std::fs::read(&output).unwrap();
        let decoded = hwpforge_smithy_hwpx::HwpxDecoder::decode(&bytes).unwrap();
        for (p, (kind, value)) in decoded.document.sections()[0].paragraphs.iter().zip([
            (hwpforge_foundation::LineSpacingType::Percentage, 87),
            (hwpforge_foundation::LineSpacingType::Percentage, 95),
            (hwpforge_foundation::LineSpacingType::AtLeast, 2900),
            (hwpforge_foundation::LineSpacingType::AtLeast, 2200),
        ]) {
            let s = decoded.style_store.para_shape(p.para_shape_id).unwrap();
            assert_eq!((s.line_spacing_type, s.line_spacing), (kind, value));
        }
        if let Some((old_json, old_bytes)) = &previous {
            assert_eq!(&v, old_json);
            assert_eq!(&bytes, old_bytes);
        }
        previous = Some((v, bytes));
    }
}

// 이것을 실패시키는 것: 크기 혼합 백분율 후보 제거, 세로 정렬 변경, CLI 경고/메타데이터 전달 변경.
#[test]
fn mixed_sizes_keep_baseline_spacing_and_cli_warning_order() {
    use std::io::Read;
    let tmp = test_tmp();
    let input = tmp.join("mixed-sizes.docx");
    let output = tmp.join("mixed-sizes.hwpx");
    let font = "<w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='Cambria'/>";
    let mut body = String::new();
    for line in [240, 276] {
        body.push_str(&format!("<w:p><w:pPr><w:spacing w:line='{line}' w:lineRule='auto'/><w:rPr>{font}<w:sz w:val='40'/></w:rPr></w:pPr><w:r><w:rPr>{font}<w:sz w:val='22'/></w:rPr><w:t>small</w:t></w:r><w:r><w:rPr>{font}<w:sz w:val='40'/></w:rPr><w:t>large</w:t></w:r></w:p>"));
    }
    let source = docx::package_with_defaults(&body, "");
    std::fs::write(&input, &source).unwrap();
    let facade = hwpforge::ops::convert_docx(&source).unwrap();
    let (json, stderr, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{json} {stderr}");
    assert_eq!(stderr, "");
    assert_eq!(json, serde_json::to_value(facade.meta()).unwrap());
    assert_eq!(
        json["warnings"],
        serde_json::json!([
            {"code":"DOCX_PAGE_LAYOUT_APPROXIMATED","message":"Missing section page setting uses Core defaults","context":{"format":"docx","stage":"decode","part":"body.xml","location":"body#0","loss":"page_size","action":"use_defaults"}},
            {"code":"DOCX_PAGE_LAYOUT_APPROXIMATED","message":"Missing section page setting uses Core defaults","context":{"format":"docx","stage":"decode","part":"body.xml","location":"body#0","loss":"page_margins","action":"use_defaults"}}
        ])
    );
    let bytes = std::fs::read(&output).unwrap();
    assert_eq!(bytes, facade.bytes);
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut header = String::new();
    zip.by_name("Contents/header.xml").unwrap().read_to_string(&mut header).unwrap();
    let mut section = String::new();
    zip.by_name("Contents/section0.xml").unwrap().read_to_string(&mut section).unwrap();
    let h = xml::Element::parse(&header);
    let s = xml::Element::parse(&section);
    let ps = s.descendants("hp:p");
    assert_eq!(ps.len(), 2);
    for (p, q) in ps.iter().zip(["87", "100"]) {
        let def = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|d| d.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        assert_eq!(def.child("hh:align").attr("vertical"), Some("BASELINE"));
        for branch in ["hp:case", "hp:default"] {
            let spacing = def.child("hp:switch").child(branch).child("hh:lineSpacing");
            assert_eq!((spacing.attr("type"), spacing.attr("value")), (Some("PERCENT"), Some(q)));
        }
    }
}

// 이것을 실패시키는 것: CLI 폭 속성 유실, 지원 속성 경고 유지, 남은 character_effect count 변경.
#[test]
fn character_width_formatting_preserves_wire_values_and_warning_counts() {
    use std::io::{Cursor, Read};
    let tmp = test_tmp();
    let input = tmp.join("width.docx");
    let output = tmp.join("width.hwpx");
    std::fs::write(&input, docx::package_with_defaults("<w:p><w:r><w:rPr><w:sz w:val='22'/><w:w w:val='150'/><w:spacing w:val='20'/><w:kern w:val='22'/><w:caps/><w:smallCaps/></w:rPr><w:t>WIDTH AV To</w:t></w:r></w:p>", "")).unwrap();
    let (value, stderr, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{value} {stderr}");
    assert_eq!(stderr, "");
    let warnings = value["warnings"].as_array().unwrap();
    assert_eq!(
        warnings
            .iter()
            .map(|w| (
                w["code"].as_str().unwrap(),
                w["context"]["loss"].as_str().unwrap(),
                w["context"]["action"].as_str().unwrap(),
                w["context"]["count"].as_u64().unwrap_or(1)
            ))
            .collect::<Vec<_>>(),
        [
            ("DOCX_UNSUPPORTED_ATTRIBUTE", "character_effect", "ignore", 2),
            ("DOCX_PAGE_LAYOUT_APPROXIMATED", "page_size", "use_defaults", 1),
            ("DOCX_PAGE_LAYOUT_APPROXIMATED", "page_margins", "use_defaults", 1)
        ]
    );
    let bytes = std::fs::read(&output).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut header = String::new();
    zip.by_name("Contents/header.xml").unwrap().read_to_string(&mut header).unwrap();
    let header = xml::Element::parse(&header);
    let mut section = String::new();
    zip.by_name("Contents/section0.xml").unwrap().read_to_string(&mut section).unwrap();
    let section = xml::Element::parse(&section);
    let run = section
        .descendants("hp:run")
        .into_iter()
        .find(|r| r.children.iter().any(|t| t.name == "hp:t" && t.text == "WIDTH AV To"))
        .unwrap();
    let id = run.attr("charPrIDRef").unwrap();
    let shape =
        header.descendants("hh:charPr").into_iter().find(|s| s.attr("id") == Some(id)).unwrap();
    assert_eq!(shape.attr("height"), Some("1100"));
    assert_eq!(shape.attr("useKerning"), Some("1"));
    for language in ["hangul", "latin", "hanja", "japanese", "other", "symbol", "user"] {
        assert_eq!(shape.child("hh:ratio").attr(language), Some("150"));
        assert_eq!(shape.child("hh:spacing").attr(language), Some("9"));
    }
}

// 이것을 실패시키는 것: 폭 제한 혼합 후보 제거, CLI 경고 순서나 BASELINE/백분율 전달 변경.
#[test]
fn bounded_mixed_text_cli_preserves_spacing_and_warning_order() {
    use std::io::Read;
    let tmp = test_tmp();
    let input = tmp.join("mixed-text.docx");
    let output = tmp.join("mixed-text.hwpx");
    let latin =
        "<w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='Cambria'/><w:sz w:val='40'/>";
    let korean = "<w:rFonts w:ascii='맑은 고딕' w:hAnsi='맑은 고딕' w:eastAsia='맑은 고딕'/><w:sz w:val='18'/>";
    let mut body = String::new();
    for effect in ["<w:spacing w:val='1'/>", "<w:w w:val='120'/>"] {
        body.push_str(&format!("<w:p><w:pPr><w:spacing w:line='240' w:lineRule='auto'/><w:rPr>{korean}</w:rPr></w:pPr><w:r><w:rPr>{latin}{effect}</w:rPr><w:t xml:space='preserve'>Abc </w:t></w:r><w:r><w:rPr>{korean}</w:rPr><w:t>가나다</w:t></w:r></w:p>"));
    }
    let source = docx::package_with_defaults(&body, "");
    std::fs::write(&input, &source).unwrap();
    let facade = hwpforge::ops::convert_docx(&source).unwrap();
    let (json, stderr, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0, "{json} {stderr}");
    assert_eq!(stderr, "");
    assert_eq!(json, serde_json::to_value(facade.meta()).unwrap());
    assert_eq!(
        json["warnings"],
        serde_json::json!([
            {"code":"DOCX_PAGE_LAYOUT_APPROXIMATED","message":"Missing section page setting uses Core defaults","context":{"format":"docx","stage":"decode","part":"body.xml","location":"body#0","loss":"page_size","action":"use_defaults"}},
            {"code":"DOCX_PAGE_LAYOUT_APPROXIMATED","message":"Missing section page setting uses Core defaults","context":{"format":"docx","stage":"decode","part":"body.xml","location":"body#0","loss":"page_margins","action":"use_defaults"}}
        ])
    );
    let bytes = std::fs::read(&output).unwrap();
    assert_eq!(bytes, facade.bytes);
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut header = String::new();
    zip.by_name("Contents/header.xml").unwrap().read_to_string(&mut header).unwrap();
    let mut section = String::new();
    zip.by_name("Contents/section0.xml").unwrap().read_to_string(&mut section).unwrap();
    let (h, s) = (xml::Element::parse(&header), xml::Element::parse(&section));
    let paragraphs = s.descendants("hp:p");
    assert_eq!(paragraphs.len(), 2);
    for (p, q) in paragraphs.iter().zip(["87", "100"]) {
        let def = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|d| d.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        assert_eq!(def.child("hh:align").attr("vertical"), Some("BASELINE"));
        for spacing in def.descendants("hh:lineSpacing") {
            assert_eq!(spacing.attr("value"), Some(q));
        }
    }
}

// 이것을 실패시키는 것: cantSplit 켬이면 TablePageBreak::Table을 설정.
// 표당 한 번만 기록하는 변이는 cant_split_aggregates_rows_and_tables_at_first_row도 검사한다.
#[test]
fn row_split_protection_loss_preserves_hwpx_bytes_and_page_breaking() {
    use std::io::Read;
    let tmp = test_tmp();
    let mut outputs = Vec::new();
    let mut reports = Vec::new();
    let mut page_breaks = Vec::new();
    for (name, flag) in [("protected", "<w:trPr><w:cantSplit/></w:trPr>"), ("plain", "")] {
        let input = tmp.join(format!("{name}.docx"));
        let output = tmp.join(format!("{name}.hwpx"));
        let row = format!("<w:tr>{flag}<w:tc><w:p><w:r><w:t>body</w:t></w:r></w:p></w:tc></w:tr>");
        std::fs::write(
            &input,
            docx::package_with_defaults(
                &format!("<w:tbl><w:tblGrid><w:gridCol w:w='2000'/></w:tblGrid>{row}{row}</w:tbl>"),
                "",
            ),
        )
        .unwrap();
        let (value, stderr, code) =
            run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
        assert_eq!(code, 0, "{value} {stderr}");
        assert_eq!(stderr, "");
        let bytes = std::fs::read(output).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
        let mut section = String::new();
        zip.by_name("Contents/section0.xml").unwrap().read_to_string(&mut section).unwrap();
        let section = xml::Element::parse(&section);
        let tables = section.descendants("hp:tbl");
        assert_eq!(tables.len(), 1);
        for table in tables {
            page_breaks.push(table.attr("pageBreak").unwrap().to_owned());
        }
        drop(zip);
        outputs.push(bytes);
        reports.push(value);
    }
    assert_eq!(
        (outputs[0] == outputs[1], page_breaks),
        (true, vec!["CELL".to_owned(), "CELL".to_owned()])
    );
    let warnings: Vec<_> = reports[0]["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["context"]["loss"] == "row_cant_split")
        .collect();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0]["code"], "DOCX_UNSUPPORTED_ATTRIBUTE");
    assert_eq!(warnings[0]["context"]["action"], "omit");
    assert_eq!(warnings[0]["context"]["count"], 2);
    assert!(warnings[0]["context"]["location"].as_str().unwrap().starts_with("tr#"));
    assert!(!reports[1]["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w["context"]["loss"] == "row_cant_split"));
}

// 이것을 실패시키는 것: CLI에서 문서 속성 누락, 새 loss 문맥 소실, 제외 속성 값의 진단 유출.
#[test]
fn document_properties_keep_metadata_and_typed_loss_context() {
    let tmp = test_tmp();
    let input = tmp.join("input.docx");
    let output = tmp.join("out.hwpx");
    std::fs::write(&input, docx::package_with_properties("<p:coreProperties xmlns:p='http://schemas.openxmlformats.org/package/2006/metadata/core-properties' xmlns:d='http://purl.org/dc/elements/1.1/'><d:title>Title&amp;Text</d:title><d:creator>Example</d:creator><d:description>PRIVATE</d:description></p:coreProperties>")).unwrap();
    let (value, stderr, code) =
        run_json(&["convert-docx", input.to_str().unwrap(), "-o", output.to_str().unwrap()]);
    assert_eq!(code, 0);
    assert!(stderr.is_empty());
    let warnings: Vec<_> = value["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["context"]["loss"] == "document_properties")
        .collect();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0]["code"], "DOCX_CONTENT_OMITTED");
    assert_eq!(warnings[0]["context"]["action"], "omit");
    assert_eq!(warnings[0]["context"]["format"], "docx");
    assert_eq!(warnings[0]["context"]["stage"], "decode");
    assert!(warnings[0]["context"].get("count").is_none());
    assert!(!value.to_string().contains("PRIVATE"));
    let decoded =
        hwpforge_smithy_hwpx::HwpxDecoder::decode(&std::fs::read(output).unwrap()).unwrap();
    assert_eq!(decoded.document.metadata().title.as_deref(), Some("Title&Text"));
    assert_eq!(decoded.document.metadata().author.as_deref(), Some("Example"));
}
