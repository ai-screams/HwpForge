use super::{header_footer_tests::*, tests::package};
use crate::{decode_docx, DocxDecoded};
use hwpforge_core::control::InlinePageKind;
use hwpforge_core::{Control, RunContent};

fn simple(command: &str, result: &str, lock: &str) -> String {
    format!("<w:fldSimple w:instr='{command}' {lock}>{result}</w:fldSimple>")
}
fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space='preserve'>{text}</w:t></w:r>")
}
fn complex(instruction: &str, result: &str, separate: bool) -> String {
    format!("<w:r><w:fldChar w:fldCharType='begin'/>{instruction}{}</w:r>{result}<w:r><w:fldChar w:fldCharType='end'/></w:r>", if separate { "<w:fldChar w:fldCharType='separate'/>" } else { "" })
}
fn input(content: &str, properties: &str, footer: bool) -> Vec<u8> {
    let (kind, root) = if footer { ("footer", "ftr") } else { ("header", "hdr") };
    package(
        &section(&(reference(kind, "default", "r0") + properties), true),
        &[(kind, "part.xml", &part(root, content))],
    )
}
fn read(content: &str) -> DocxDecoded {
    decode_docx(&input(&format!("<w:p>{content}</w:p>"), "", true)).unwrap()
}
fn numbers(d: &DocxDecoded) -> usize {
    d.document.sections().iter().flat_map(|s| s.headers.iter().chain(&s.footers)).flat_map(|h| &h.paragraphs).flat_map(|p| &p.runs).filter(|r| matches!(&r.content, RunContent::Control(c) if matches!(c.as_ref(), Control::InlinePageNumber { kind: InlinePageKind::CurrentPage }))).count()
}
fn saved(d: &DocxDecoded) -> String {
    d.document.sections()[0].footers[0].paragraphs.iter().map(|p| p.text_content()).collect()
}

// 이것을 실패시키는 것: PAGE 저장 결과 유지, 대소문자/분할 명령 거부, 스위치 무조건 허용.
#[test]
fn page_commands_accept_only_page_with_one_optional_mergeformat() {
    for (command, accept) in [
        ("PAGE", true),
        ("page", true),
        (" PaGe &#9;&#10;", true),
        ("PAGE \\* MERGEFORMAT", true),
        ("PAGE \\*MERGEFORMAT", true),
        ("page \\*mergeformat", true),
        ("PAGE \\* Arabic", false),
        ("PAGE \\* roman", false),
        ("PAGE \\* ROMAN", false),
        ("PAGE \\* alphabetic", false),
        ("PAGE \\* ALPHABETIC", false),
        ("PAGE \\* ArabicDash", false),
        ("PAGE \\# &quot;0&quot;", false),
        ("PAGE \\* MERGEFORMAT \\* ROMAN", false),
        ("PAGE \\* MERGEFORMAT \\* MERGEFORMAT", false),
        ("PAGE \\*", false),
        ("PAGE extra", false),
        ("PAGEFOO", false),
        ("NUMPAGES", false),
        ("SECTIONPAGES", false),
        ("DATE", false),
        ("= PAGE + 1", false),
    ] {
        for footer in [false, true] {
            let d = decode_docx(&input(
                &format!("<w:p>{}</w:p>", simple(command, &run("7"), "")),
                "",
                footer,
            ))
            .unwrap();
            assert_eq!(numbers(&d), usize::from(accept), "{command}");
            assert_eq!(loss(&d, "field_function"), u64::from(!accept), "{command}");
            assert_eq!(loss(&d, "field_result"), 0);
        }
    }
    let d = read(&complex(
        "<w:instrText> PA</w:instrText><w:instrText>GE </w:instrText>",
        &run("7"),
        true,
    ));
    assert_eq!(numbers(&d), 1);
    assert_eq!(saved(&d), "");
    for (instructions, expected) in [
        ("<w:instrText>PAGE </w:instrText><w:instrText>\\*MERGEFORMAT</w:instrText>", 1),
        ("<w:instrText> PA </w:instrText><w:instrText> GE </w:instrText>", 0),
    ] {
        for footer in [false, true] {
            let value = complex(instructions, &run("7"), true);
            let d = decode_docx(&input(&format!("<w:p>{value}</w:p>"), "", footer)).unwrap();
            assert_eq!(numbers(&d), expected);
        }
    }
}

// 이것을 실패시키는 것: 결과 구간 밖 글자 삭제, 캐시 중복, 결과 run 모양 대신 begin 모양 사용.
#[test]
fn page_replacement_preserves_surroundings_and_uses_result_style() {
    let d = read("<w:r><w:rPr><w:i/></w:rPr><w:t xml:space='preserve'> A </w:t><w:fldChar w:fldCharType='begin'/><w:instrText>PAGE</w:instrText><w:fldChar w:fldCharType='separate'/><w:t>7</w:t><w:fldChar w:fldCharType='end'/><w:t xml:space='preserve'> B </w:t></w:r>");
    assert_eq!(numbers(&d), 1);
    let p = &d.document.sections()[0].footers[0].paragraphs[0];
    assert_eq!(p.runs.len(), 3);
    assert_eq!(p.runs[0].content.as_text(), Some(" A "));
    assert_eq!(p.runs[2].content.as_text(), Some(" B "));
    assert!(p.runs.iter().all(|r| d.registry.char_shapes[r.char_shape_id.get()].italic));
    let d = read(&complex(
        "<w:instrText>PAGE</w:instrText>",
        "<w:r><w:rPr><w:b/><w:sz w:val='32'/></w:rPr><w:t>7</w:t></w:r>",
        true,
    ));
    let r = &d.document.sections()[0].footers[0].paragraphs[0].runs[0];
    let s = &d.registry.char_shapes[r.char_shape_id.get()];
    assert!(s.bold);
    assert_eq!(s.size.as_i32(), 1600);
    assert_eq!(numbers(&d), 1);
    for name in
        ["paragraph_mark_line_height", "mixed_font_line_height", "field_function", "field_result"]
    {
        assert_eq!(loss(&d, name), 0, "{name}");
    }
}

// 이것을 실패시키는 것: 빈 결과 제외, 공백 캐시 잔존, 장식/전각 숫자를 PAGE로 축약.
#[test]
fn page_results_replace_the_entire_numeric_cache_and_respect_input_ids() {
    for (result, accept) in [
        ("", true),
        ("7", true),
        (" 7 ", true),
        (" ", true),
        ("- 7 -", false),
        ("제7쪽", false),
        ("７", false),
    ] {
        let d = read(&simple("PAGE", &run(result), ""));
        assert_eq!(numbers(&d), usize::from(accept), "{result}");
        assert_eq!(saved(&d), if accept { "" } else { result });
        assert_eq!(loss(&d, "field_function"), u64::from(!accept));
    }
    for content in [
        simple("PAGE", "", ""),
        complex("<w:instrText>PAGE</w:instrText>", "", false),
        simple("PAGE", "<w:r><w:rPr><w:b/></w:rPr></w:r>", ""),
    ] {
        let d = read(&content);
        assert_eq!(numbers(&d), 1);
        assert_eq!(loss(&d, "field_result"), 0);
    }
    for (result, count) in [
        (run("1") + &run("2"), 1),
        (run("1") + "<w:r><w:rPr><w:b/></w:rPr><w:t>2</w:t></w:r>", 0),
        (run("1") + "<w:r><w:rPr><w:b w:val='0'/></w:rPr><w:t>2</w:t></w:r>", 0),
        (run("1") + "<w:r><w:rPr><w:b/></w:rPr></w:r>", 0),
        ("<w:r><w:t>7</w:t><w:tab/></w:r>".into(), 0),
        ("<w:r><w:t>7</w:t><w:br/></w:r>".into(), 0),
        ("<w:tbl/>".into(), 0),
    ] {
        let d = read(&simple("PAGE", &result, ""));
        assert_eq!(numbers(&d), count, "{result}");
        assert_eq!(loss(&d, "field_function"), u64::from(count == 0));
    }
}

// 이것을 실패시키는 것: 잠금 무시, 중첩 PAGE만 동적으로 변환, 숨은 중첩 결과 노출.
#[test]
fn locked_nested_and_complex_page_results_keep_saved_text() {
    for (lock, accept) in [
        ("", true),
        ("true", false),
        ("1", false),
        ("on", false),
        ("false", true),
        ("0", true),
        ("off", true),
        ("oops", false),
    ] {
        let lock = if lock.is_empty() { String::new() } else { format!("w:fldLock='{lock}'") };
        let d = read(&simple("PAGE", &run("7"), &lock));
        assert_eq!(numbers(&d), usize::from(accept), "{lock}");
        assert_eq!(loss(&d, "field_function"), u64::from(!accept));
    }
    let child = simple("PAGE", &run("7"), "");
    for content in [
        simple("PAGE", &child, ""),
        simple("DATE", &child, ""),
        format!("<w:r><w:fldChar w:fldCharType='begin'/></w:r>{child}<w:r><w:fldChar w:fldCharType='separate'/><w:t>8</w:t><w:fldChar w:fldCharType='end'/></w:r>"),
    ] {
        let d = read(&content);
        assert_eq!(numbers(&d), 0);
        assert_eq!(loss(&d, "field_function"), 2);
        assert_eq!(loss(&d, "nested_field_function"), 1);
    }
}

// 이것을 실패시키는 것: decimal 이외 속성 허용, start=1 특례, page_property 경고 삭제.
#[test]
fn section_page_number_attributes_conservatively_keep_cached_page_results() {
    for (attributes, accept) in [
        ("", true),
        ("w:fmt='decimal'", true),
        ("w:start='0'", false),
        ("w:start='1'", false),
        ("w:start='7'", false),
        ("w:fmt='lowerRoman'", false),
        ("w:fmt='upperRoman'", false),
        ("w:fmt='future'", false),
        ("w:chapStyle='1'", false),
        ("w:chapSep='hyphen'", false),
        ("w:fmt='decimal' w:chapStyle='1'", false),
    ] {
        let properties = if attributes.is_empty() {
            String::new()
        } else {
            format!("<w:pgNumType {attributes}/>")
        };
        let d = decode_docx(&input(
            &format!("<w:p>{}</w:p>", simple("PAGE", &run("7"), "")),
            &properties,
            true,
        ))
        .unwrap();
        assert_eq!(numbers(&d), usize::from(accept), "{attributes}");
        assert_eq!(loss(&d, "field_function"), u64::from(!accept));
        assert_eq!(loss(&d, "page_property"), u64::from(!attributes.is_empty()));
        assert!(d.document.sections()[0].begin_num.is_none());
    }
}

// 이것을 실패시키는 것: 첫 사용 구역만 검사, 모든 part로 보류 전파, canonical 해석을 구역마다 반복.
#[test]
fn shared_page_parts_merge_all_using_sections_before_decoding() {
    let h = part(
        "ftr",
        &format!("<w:p>{}{}</w:p>", simple("PAGE", &run("7"), ""), simple("DATE", &run("D"), "")),
    );
    for reverse in [false, true] {
        let properties = "<w:pgNumType w:start='7'/>";
        let body = section(
            &(reference("footer", "default", "r0") + if reverse { properties } else { "" }),
            false,
        ) + &section(if reverse { "" } else { properties }, false)
            + &section(&reference("footer", "default", "r1"), true);
        let d = decode_docx(&package(
            &body,
            &[
                ("footer", "shared.xml", &h),
                (
                    "footer",
                    "other.xml",
                    &part("ftr", &format!("<w:p>{}</w:p>", simple("PAGE", &run("7"), ""))),
                ),
            ],
        ))
        .unwrap();
        assert_eq!(numbers(&d), 1);
        assert_eq!(texts(&d.document.sections()[0].footers[0]), ["7D"]);
        assert_eq!(texts(&d.document.sections()[1].footers[0]), ["7D"]);
        assert_eq!(loss(&d, "field_function"), 2);
        let warning = d.warnings.iter().find(|w| w.loss() == "field_function").unwrap();
        assert_eq!(warning.code(), "DOCX_FIELD_INSTRUCTION_OMITTED");
        assert_eq!(warning.action(), "use_saved_result");
        assert_eq!(warning.part(), Some("text/shared.xml"));
        assert_eq!(warning.location(), Some("fldSimple#3"));
    }
}

// 이것을 실패시키는 것: 닫힘 순서로 첫 경고를 정함, 지연 경고 count 초기화, 성공한 PAGE와 함께 다른 필드 경고 삭제.
#[test]
fn deferred_field_warnings_keep_start_order_counts_and_other_losses() {
    let content = simple("DATE", &(simple("TIME", "", "") + &run("D")), "")
        + &simple("PAGE", &run("7"), "")
        + "<w:r><w:instrText>ORPHAN</w:instrText></w:r>";
    let d = read(&content);
    assert_eq!(numbers(&d), 1);
    assert_eq!(saved(&d), "D");
    assert_eq!(loss(&d, "field_function"), 3);
    assert_eq!(loss(&d, "field_result"), 1);
    let function = d.warnings.iter().find(|w| w.loss() == "field_function").unwrap();
    assert_eq!(function.location(), Some("fldSimple#3"));
    let missing = d.warnings.iter().find(|w| w.loss() == "field_result").unwrap();
    assert_eq!(missing.location(), Some("fldSimple#4"));
    let function_index = d.warnings.iter().position(|w| w.loss() == "field_function").unwrap();
    let nested_index = d.warnings.iter().position(|w| w.loss() == "nested_field_function").unwrap();
    assert!(function_index < nested_index);
    let d = read(&complex("<w:instrText>DATE</w:instrText>", &run("7"), true));
    let warning = d.warnings.iter().find(|w| w.loss() == "field_function").unwrap();
    assert_eq!(warning.location(), Some("fldChar#4"));
}

// 이것을 실패시키는 것: 빈 결과의 begin/빈 run 공급자를 기본 ID로 바꿈, 제외 표/first의 PAGE까지 추출.
#[test]
fn page_suppliers_and_selected_content_boundaries_are_explicit() {
    for content in [
        "<w:r><w:rPr><w:b/></w:rPr><w:fldChar w:fldCharType='begin'/><w:instrText>PAGE</w:instrText><w:fldChar w:fldCharType='end'/></w:r>".to_owned(),
        simple("PAGE", "<w:r><w:rPr><w:b/></w:rPr></w:r>", ""),
    ] {
        let d = read(&content);
        assert_eq!(numbers(&d), 1);
        let p = &d.document.sections()[0].footers[0].paragraphs[0];
        assert!(d.registry.char_shapes[p.runs[0].char_shape_id.get()].bold);
    }
    let page = format!("<w:p>{}</w:p>", simple("PAGE", &run("7"), ""));
    let h = part("hdr", &(page.clone() + "<w:tbl><w:tr><w:tc>" + &page + "</w:tc></w:tr></w:tbl>"));
    let x = part("hdr", &page);
    let body = page
        + &section(
            &(reference("header", "default", "r0") + &reference("header", "first", "r1")),
            true,
        );
    let d =
        decode_docx(&package(&body, &[("header", "h.xml", &h), ("header", "x.xml", &x)])).unwrap();
    assert_eq!(numbers(&d), 1);
    assert_eq!(d.document.sections()[0].paragraphs[0].text_content(), "7");
    assert_eq!(loss(&d, "field_function"), 1);
    assert_eq!(loss(&d, "header_first"), 0);
    assert_eq!(loss(&d, "header_footer_table"), 1);
    let body = "<w:p><w:r><w:t>A</w:t><w:fldChar w:fldCharType='begin'/><w:instrText>PAGE</w:instrText><w:fldChar w:fldCharType='separate'/><w:t>7</w:t><w:fldChar w:fldCharType='end'/><w:t>B</w:t></w:r></w:p>";
    let d = decode_docx(&package(body, &[])).unwrap();
    assert_eq!(d.document.sections()[0].paragraphs[0].text_content(), "A7B");
    assert_eq!(d.document.sections()[0].paragraphs[0].runs.len(), 1);
}

// 이것을 실패시키는 것: 단순 필드를 XML 깊이만으로 제한, 필드가 문단 경계를 지나도 PAGE로 축약.
#[test]
fn field_limits_include_simple_fields_inside_shallow_complex_stacks() {
    let open = "<w:r><w:fldChar w:fldCharType='begin'/></w:r>".repeat(128);
    let close = "<w:r><w:fldChar w:fldCharType='end'/></w:r>".repeat(128);
    let h = part("hdr", &format!("<w:p>{open}<w:fldSimple w:instr='PAGE'/>{close}</w:p>"));
    let error = decode_docx(&package("", &[("header", "h.xml", &h)])).unwrap_err();
    assert!(matches!(
        error,
        crate::DocxError::Limit { resource: "field nesting", observed: 129, limit: 128, .. }
    ));

    let content = format!(
        "<w:p>{}{}</w:p>",
        "<w:r><w:fldChar w:fldCharType='begin'/></w:r>".repeat(129),
        "<w:r><w:fldChar w:fldCharType='end'/></w:r>".repeat(129)
    );
    let error =
        decode_docx(&package("", &[("header", "h.xml", &part("hdr", &content))])).unwrap_err();
    assert!(matches!(
        error,
        crate::DocxError::Limit { resource: "field nesting", observed: 129, limit: 128, .. }
    ));
    let content = "<w:p><w:r><w:fldChar w:fldCharType='begin'/><w:instrText>PAGE</w:instrText><w:fldChar w:fldCharType='separate'/><w:t>1</w:t></w:r></w:p><w:p><w:r><w:t>2</w:t><w:fldChar w:fldCharType='end'/></w:r></w:p>";
    let d = decode_docx(&input(content, "", true)).unwrap();
    assert_eq!(numbers(&d), 0);
    assert_eq!(saved(&d), "12");
    assert_eq!(loss(&d, "field_function"), 1);
}

// 이것을 실패시키는 것: 문단을 건넌 명령의 옛 run 위치로 새 문단의 캐시를 대체.
#[test]
fn field_instruction_crossing_paragraphs_keeps_the_saved_result_without_duplicate_numbers() {
    let content = "<w:p><w:r><w:t>HEAD</w:t><w:fldChar w:fldCharType='begin'/><w:instrText>PAGE</w:instrText></w:r></w:p><w:p><w:r><w:fldChar w:fldCharType='separate'/><w:t>7</w:t><w:fldChar w:fldCharType='end'/></w:r></w:p>";
    let d = decode_docx(&input(content, "", true)).unwrap();
    assert_eq!(numbers(&d), 0);
    assert_eq!(texts(&d.document.sections()[0].footers[0]), ["HEAD", "7"]);
    assert_eq!(loss(&d, "field_function"), 1);
}
