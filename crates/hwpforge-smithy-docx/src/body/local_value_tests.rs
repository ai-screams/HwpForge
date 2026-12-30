use super::{
    image_tests::docx,
    tests::{package, rewrite, W},
};
use crate::{decode_docx, DocxDecoded};
use hwpforge_core::table::{grid::TableGrid, Table};

fn p(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}
fn cell(properties: &str, text: &str) -> String {
    format!("<w:tc><w:tcPr>{properties}</w:tcPr>{}</w:tc>", p(text))
}
fn read(body: &str, styles: &str) -> DocxDecoded {
    let styles = format!("<w:styles xmlns:w='{W}'>{styles}</w:styles>");
    let settings = format!("<w:settings xmlns:w='{W}'><w:compat><w:compatSetting w:name='compatibilityMode' w:uri='http://schemas.microsoft.com/office/word' w:val='15'/></w:compat></w:settings>");
    decode_docx(&package(
        body,
        &[("styles", "styles.xml", &styles), ("settings", "settings.xml", &settings)],
    ))
    .unwrap()
}
fn tables(d: &DocxDecoded) -> Vec<Table> {
    let mut tables = vec![];
    d.document.for_each_table(|t| tables.push(t.clone()));
    tables
}
fn loss(d: &DocxDecoded, name: &str) -> u64 {
    d.warnings.iter().filter(|w| w.loss() == name).map(|w| w.count()).sum()
}
fn margin_reason(d: &DocxDecoded) -> String {
    d.warnings.iter().find(|w| w.loss() == "page_margins").unwrap().message().to_string()
}
fn text(d: &DocxDecoded) -> String {
    d.document.sections().iter().flat_map(|s| &s.paragraphs).map(|p| p.text_content()).collect()
}
const GRID: &str = "<w:tblGrid><w:gridCol w:w='2000'/></w:tblGrid>";
const WIDTH: &str = "<w:tblPr><w:tblW w:w='6000'/></w:tblPr>";

// 이것을 실패시키는 것: 선언 열을 넘는 칸을 거부하거나 추가 열의 tcW를 버림.
#[test]
fn grid_expands_from_spans_and_cell_widths() {
    for grid in [GRID, "<w:tblGrid/>", ""] {
        let body = format!(
            "<w:tbl>{WIDTH}{grid}<w:tr>{}{}</w:tr></w:tbl>",
            cell("<w:tcW w:w='2000'/>", "A"),
            cell("<w:gridSpan w:val='2'/><w:tcW w:w='4000'/>", "B")
        );
        let d = read(&body, "");
        let t = tables(&d).remove(0);
        assert_eq!(TableGrid::from_table(&t).unwrap().dimensions(), (1, 3));
        assert_eq!(
            t.rows[0]
                .cells
                .iter()
                .map(|c| (c.col_span, c.width.as_i32(), c.paragraphs[0].text_content()))
                .collect::<Vec<_>>(),
            [(1, 10000, "A".into()), (2, 20000, "B".into())]
        );
        assert_eq!(loss(&d, "table_grid"), 1);
    }
}
// 이것을 실패시키는 것: 격자 보충 때 이어짐 칸에만 있는 폭을 버림.
#[test]
fn expanded_grid_uses_continuation_width_preferences() {
    let d = read(
        &format!(
            "<w:tbl>{WIDTH}<w:tblGrid/><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>",
            cell("<w:vMerge w:val='restart'/>", "A"),
            cell("", "B"),
            cell("<w:vMerge/><w:tcW w:w='1000'/>", ""),
            cell("<w:tcW w:w='4000'/>", "C")
        ),
        "",
    );
    let t = tables(&d).remove(0);
    assert_eq!(t.rows[0].cells.iter().map(|c| c.width.as_i32()).collect::<Vec<_>>(), [6000, 24000]);
    assert_eq!(t.rows[0].cells[0].row_span, 2);
    assert_eq!(loss(&d, "table_grid"), 1);
}
// 이것을 실패시키는 것: 0 선호 폭을 거부하거나 0폭 칸으로 출력.
#[test]
fn zero_widths_use_unknown_widths() {
    let d = read(&format!("<w:tbl><w:tblPr><w:tblW w:type='dxa' w:w='0'/></w:tblPr><w:tblGrid><w:gridCol w:w='0'/></w:tblGrid><w:tr>{}</w:tr></w:tbl>", cell("<w:tcW w:type='dxa' w:w='0'/>", "X")), "");
    let t = tables(&d).remove(0);
    assert_eq!(t.rows[0].cells[0].width.as_i32(), 48190);
    assert_eq!(t.rows[0].cells[0].paragraphs[0].text_content(), "X");
    assert_eq!(loss(&d, "table_width"), 1);
}
// 이것을 실패시키는 것: 빠진 w를 거부하거나 상속 여백을 덮어씀.
#[test]
fn missing_width_indent_and_margin_inherit() {
    let styles = "<w:style w:type='table' w:default='1' w:styleId='T'><w:tblPr><w:tblW w:w='6000'/><w:tblInd w:w='100'/><w:tblCellMar><w:left w:w='50'/></w:tblCellMar></w:tblPr></w:style>";
    let d = read(&format!("<w:tbl><w:tblPr><w:tblW/><w:tblInd/><w:tblCellMar><w:left/></w:tblCellMar></w:tblPr>{GRID}<w:tr>{}</w:tr></w:tbl>", cell("<w:tcW/><w:tcMar><w:left/></w:tcMar>", "X")), styles);
    let t = tables(&d).remove(0);
    assert_eq!(t.rows[0].cells[0].margin.unwrap().left.as_i32(), 250);
    assert_eq!(t.placement.unwrap().horz_offset.as_i32(), 500);
    assert_eq!(t.rows[0].cells[0].width.as_i32(), 30000);
    assert_eq!(t.rows[0].cells[0].paragraphs[0].text_content(), "X");
    assert_eq!(loss(&d, "table_width"), 1);
}
// 이것을 실패시키는 것: 음수 위아래 여백 거부 또는 절댓값 대신 0 사용.
#[test]
fn negative_vertical_margins_use_magnitude() {
    for (top, bottom) in [("-720", "720"), ("720", "-720")] {
        let d = read(&format!("{}<w:sectPr><w:pgSz w:w='12240' w:h='15840'/><w:pgMar w:top='{top}' w:bottom='{bottom}' w:left='0' w:right='0' w:header='0' w:footer='0' w:gutter='0'/></w:sectPr>", p("X")), "");
        let page = &d.document.sections()[0].page_settings;
        assert_eq!((page.header_margin.as_i32(), page.footer_margin.as_i32()), (3600, 3600));
        assert_eq!(text(&d), "X");
        assert_eq!(loss(&d, "page_margins"), 1);
        assert!(margin_reason(&d).starts_with("Negative"));
    }
}
// 이것을 실패시키는 것: 작은 용지 거부, 용지 크기 변경, 여백 일부만 비움.
#[test]
fn nonpositive_body_resets_all_margins() {
    for margins in ["", "<w:pgMar w:top='1440' w:bottom='0' w:left='0' w:right='0' w:header='0' w:footer='0' w:gutter='0'/>"] {
        let d = read(&format!("{}<w:sectPr><w:pgSz w:w='1440' w:h='1440'/>{margins}</w:sectPr>", p("X")), "");
        let page = &d.document.sections()[0].page_settings;
        assert_eq!((page.width.as_i32(), page.height.as_i32()), (7200, 7200));
        assert_eq!([page.margin_top, page.margin_bottom, page.margin_left, page.margin_right, page.header_margin, page.footer_margin, page.gutter].map(|v| v.as_i32()), [0; 7]);
        assert_eq!(text(&d), "X");
        assert_eq!(loss(&d, "page_margins"), 1);
        assert!(margin_reason(&d).starts_with("Margins leave no body"));
    }
}
fn size(d: &DocxDecoded) -> i32 {
    let run = &d.document.sections()[0].paragraphs[0].runs[0];
    d.registry.char_shapes[run.char_shape_id.get()].size.as_i32()
}
// 이것을 실패시키는 것: type 생략을 거부하거나 알 수 없는 스타일을 적용.
#[test]
fn style_type_defaults_or_skips_locally() {
    let body = "<w:p><w:pPr><w:pStyle w:val='S'/></w:pPr><w:r><w:t>X</w:t></w:r></w:p>";
    let d = read(body, "<w:style w:styleId='S'><w:rPr><w:sz w:val='40'/></w:rPr></w:style>");
    assert_eq!(size(&d), 2000);
    assert_eq!(text(&d), "X");
    assert_eq!(loss(&d, "style_definition"), 0);
    let d = read(
        body,
        "<w:style w:type='unknown' w:styleId='S'><w:rPr><w:sz w:val='40'/></w:rPr></w:style>",
    );
    assert_eq!(text(&d), "X");
    assert_eq!(loss(&d, "style_definition"), 1);
}
// 이것을 실패시키는 것: ID 없는 스타일 전체 거부, 익명 기본 스타일 누락.
#[test]
fn unreferenced_styles_skip_but_anonymous_default_applies() {
    let d = read(&p("X"), "<w:style w:type='paragraph'/><w:style w:type='character' w:default='1'/><w:style w:type='numbering' w:default='1'/><w:style w:type='paragraph' w:default='1'><w:rPr><w:sz w:val='40'/></w:rPr></w:style>");
    assert_eq!(size(&d), 2000);
    assert_eq!(text(&d), "X");
    assert_eq!(loss(&d, "style_definition"), 3);
}
// 이것을 실패시키는 것: 중복 ID의 뒤 정의 적용 또는 중복마다 경고 증가.
#[test]
fn duplicate_style_ids_keep_first_and_warn_once() {
    let first = "<w:style w:styleId='S' w:type='paragraph' w:default='1'><w:rPr><w:sz w:val='40'/></w:rPr></w:style>";
    let duplicate = "<w:style w:styleId='S' w:type='paragraph' w:default='1'><w:rPr><w:sz w:val='60'/></w:rPr></w:style>";
    let d = read(&p("X"), &format!("{first}{duplicate}{duplicate}"));
    assert_eq!(size(&d), 2000);
    assert_eq!(text(&d), "X");
    assert_eq!(loss(&d, "style_definition"), 1);
}
// 이것을 실패시키는 것: 기본 스타일을 ID 정렬 순서나 첫 정의로 선택.
#[test]
fn last_default_style_uses_source_order() {
    let d = read(&p("X"), "<w:style w:styleId='Z' w:type='paragraph' w:default='1'><w:rPr><w:sz w:val='20'/></w:rPr></w:style><w:style w:styleId='A' w:type='paragraph' w:default='1'><w:rPr><w:sz w:val='40'/></w:rPr></w:style>");
    assert_eq!(size(&d), 2000);
    assert_eq!(text(&d), "X");
    assert_eq!(loss(&d, "style_definition"), 0);
    let d = read(&format!("<w:tbl>{GRID}<w:tr>{}</w:tr></w:tbl>", cell("", "X")), "<w:style w:styleId='Z' w:type='table' w:default='1'><w:tblPr><w:tblCellMar><w:left w:w='10'/></w:tblCellMar></w:tblPr></w:style><w:style w:styleId='A' w:type='table' w:default='1'><w:tblPr><w:tblCellMar><w:left w:w='50'/></w:tblCellMar></w:tblPr></w:style>");
    assert_eq!(tables(&d)[0].rows[0].cells[0].margin.unwrap().left.as_i32(), 250);
}
// 이것을 실패시키는 것: 정수/길이 공백 미허용 또는 ST_String까지 trim.
#[test]
fn numeric_whitespace_keeps_values_and_string_spaces() {
    let body = format!("<w:tbl><w:tblPr><w:tblW w:w=' 6000 '/><w:tblBorders><w:top w:val='single' w:sz=' 4 '/></w:tblBorders></w:tblPr><w:tr>{}</w:tr></w:tbl><w:sectPr><w:pgSz w:w=' 12240 ' w:h='15840'/><w:cols w:num=' 1 '/></w:sectPr>", cell("<w:gridSpan w:val=' 1 '/>", " X "));
    let d =
        read(&body, "<w:style w:styleId=' S ' w:default='1'><w:name w:val=' Name '/></w:style>");
    assert_eq!(tables(&d)[0].rows[0].cells[0].width.as_i32(), 30000);
    assert_eq!(tables(&d)[0].rows[0].cells[0].paragraphs[0].text_content(), " X ");
    assert_eq!(d.document.sections()[0].page_settings.width.as_i32(), 61200);
    assert!(d
        .registry
        .style_entries()
        .values()
        .any(|s| d.registry.style_display_name(s.style_ref()) == Some(" Name ")));
}
// 이것을 실패시키는 것: 음수 시작값 거부, 큰 번호 ID를 정상 번호나 0에 연결.
#[test]
fn unrepresentable_numbering_keeps_text_and_warns() {
    for (num, abstract_id, start, expected) in [
        ("1", "1", "-1", "numbering_format"),
        ("4294967296", "1", "1", "list_reference"),
        ("1", "4294967296", "1", "list_reference"),
    ] {
        let numbering = format!("<w:numbering xmlns:w='{W}'><w:abstractNum w:abstractNumId='{abstract_id}'><w:lvl w:ilvl='0'><w:start w:val='{start}'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/></w:lvl></w:abstractNum><w:num w:numId='{num}'><w:abstractNumId w:val='{abstract_id}'/></w:num></w:numbering>");
        let body = format!("<w:p><w:pPr><w:numPr><w:numId w:val=' {num} '/></w:numPr></w:pPr><w:r><w:t>X</w:t></w:r></w:p>");
        let d =
            decode_docx(&package(&body, &[("numbering", "numbering.xml", &numbering)])).unwrap();
        assert_eq!(text(&d), "X");
        assert_eq!(loss(&d, expected), 1);
        assert!(d.registry.numberings.is_empty());
    }
}
// 이것을 실패시키는 것: 행 없는 표 거부 또는 표 제외 뒤 빈 본문/칸을 그대로 둠.
#[test]
fn empty_tables_leave_one_empty_paragraph() {
    for body in ["<w:tbl><w:tblPr/><w:tblGrid/></w:tbl>", "<w:tbl><w:tr/></w:tbl>"] {
        let d = read(body, "");
        assert!(tables(&d).is_empty());
        assert_eq!(d.document.sections()[0].paragraphs.len(), 1);
        assert_eq!(text(&d), "");
        assert_eq!(loss(&d, "table_property"), 1);
    }
    let d = read(&format!("<w:tbl>{GRID}<w:tr><w:tc><w:tbl/></w:tc></w:tr></w:tbl>"), "");
    assert_eq!(tables(&d).len(), 1);
    assert_eq!(tables(&d)[0].rows[0].cells[0].paragraphs.len(), 1);
    assert_eq!(loss(&d, "table_property"), 1);
}
// 이것을 실패시키는 것: body 생략을 빈 본문과 다르게 처리.
#[test]
fn missing_body_matches_empty_body() {
    let bytes = rewrite(&package("", &[]), "text/body.xml", |s| s.replace("<w:body></w:body>", ""));
    let d = decode_docx(&bytes).unwrap();
    let empty = decode_docx(&package("", &[])).unwrap();
    assert_eq!(d.document.sections(), empty.document.sections());
    assert_eq!(d.warnings, empty.warnings);
}
// 이것을 실패시키는 것: 0/음수/숫자 아닌 그림 크기로 문서 전체 거부.
#[test]
fn invalid_image_extent_omits_only_picture() {
    for value in ["0", "-1", "oops"] {
        let drawing = docx::inline_picture("picture", value, "12700");
        let bytes = docx::package_with_images(
            &format!("<w:p><w:r><w:t>A</w:t>{drawing}<w:t>B</w:t></w:r></w:p>"),
            "",
            &[],
        );
        let d = decode_docx(&bytes).unwrap();
        assert_eq!(text(&d), "AB");
        assert_eq!(d.image_store.len(), 0);
        assert_eq!(loss(&d, "image_size"), 1);
    }
}
// 이것을 실패시키는 것: 어긋난 세로 병합 거부 또는 continuation 글자 삭제.
#[test]
fn mismatched_merge_retains_cell_text() {
    let d = read(
        &format!(
            "<w:tbl><w:tr>{}</w:tr><w:tr>{}{}</w:tr></w:tbl>",
            cell("<w:gridSpan w:val='2'/><w:vMerge w:val='restart'/>", "A"),
            cell("<w:vMerge/>", "B"),
            cell("", "C")
        ),
        "",
    );
    let t = tables(&d).remove(0);
    assert_eq!(TableGrid::from_table(&t).unwrap().dimensions(), (2, 2));
    assert_eq!(t.rows[0].cells[0].row_span, 1);
    assert_eq!(
        t.rows[1].cells.iter().map(|c| c.paragraphs[0].text_content()).collect::<Vec<_>>(),
        ["B", "C"]
    );
    assert_eq!(loss(&d, "vertical_merge"), 1);
}
// 이것을 실패시키는 것: 늦거나 중복된 격자 거부 또는 뒤 격자 폭 적용.
#[test]
fn late_duplicate_grids_are_omitted() {
    for before in ["", GRID] {
        let d = read(&format!("<w:tbl>{WIDTH}{before}<w:tr>{}</w:tr><w:tblGrid><w:gridCol w:w='-1'/></w:tblGrid></w:tbl>", cell("", "X")), "");
        assert_eq!(tables(&d)[0].rows[0].cells[0].width.as_i32(), 30000);
        assert_eq!(tables(&d)[0].rows[0].cells[0].paragraphs[0].text_content(), "X");
        assert_eq!(loss(&d, "table_property"), 1);
    }
}
// 이것을 실패시키는 것: 문서 안 Target을 패키지 경로로 해석해 거부.
#[test]
fn hyperlink_without_external_mode_keeps_text() {
    // An address keeps its link; a place inside the document loses only the target.
    for (target, lost) in [("#Name", 1), ("https://example.org/a", 0)] {
        let bytes = docx::package_with_defaults("<w:p><w:hyperlink xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships' r:id='h'><w:r><w:t>X</w:t></w:r></w:hyperlink></w:p>", &format!("<Relationship Id='h' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink' Target='{target}'/>"));
        let d = decode_docx(&bytes).unwrap();
        assert_eq!(loss(&d, "hyperlink_target"), lost, "{target}");
        let body = format!("{:?}", d.document.sections()[0].paragraphs[0]);
        assert!(body.contains("\"X\"") && body.contains(target) == (lost == 0), "{body}");
    }
}
// 이것을 실패시키는 것: 빈 칸 상한을 표마다 따로 세거나 없앰.
#[test]
fn filler_cells_are_limited_across_the_document() {
    let table = |span: usize| {
        format!("<w:tbl><w:tr><w:tc><w:tcPr><w:gridSpan w:val='{span}'/></w:tcPr><w:p/></w:tc></w:tr><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/>")
    };
    let decode = |spans: [usize; 2]| decode_docx(&package(&spans.map(table).concat(), &[]));
    let limit = decode([50_001, 50_002]).unwrap_err();
    assert!(matches!(
        limit,
        crate::DocxError::Limit {
            resource: "document filler cells",
            observed: 100_001,
            limit: 100_000,
            ..
        }
    ));
}
// 이것을 실패시키는 것: MIME 매개변수/일반 XML 보조 part 거부 또는 관계 종류 무시.
#[test]
fn content_types_accept_parameters_and_auxiliary_xml() {
    let bytes = package(&p("X"), &[("styles", "styles.xml", &format!("<w:styles xmlns:w='{W}'><w:style w:styleId='S' w:default='1'><w:rPr><w:sz w:val='40'/></w:rPr></w:style></w:styles>"))]);
    for mime in ["application/xml", "text/xml"] {
        let bytes = rewrite(&bytes, "[Content_Types].xml", |s| {
            s.replace(
                "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml",
                mime,
            )
            .replace("document.main+xml", "document.main+xml; charset=UTF-8")
        });
        let d = decode_docx(&bytes).unwrap();
        assert_eq!(text(&d), "X");
        assert_eq!(size(&d), 2000);
        assert_eq!(loss(&d, "style_definition"), 0);
    }
}

// 이것을 실패시키는 것: 큰 직접 번호 참조가 상속 번호를 소비하고 뒤 순서를 바꿈.
#[test]
fn lost_direct_number_id_does_not_advance_inherited_sequence() {
    let style = format!("<w:styles xmlns:w='{W}'><w:style w:styleId='S' w:default='1'><w:pPr><w:numPr><w:numId w:val='1'/></w:numPr></w:pPr></w:style></w:styles>");
    let numbering = format!("<w:numbering xmlns:w='{W}'><w:abstractNum w:abstractNumId='1'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/></w:lvl></w:abstractNum><w:num w:numId='1'><w:abstractNumId w:val='1'/></w:num></w:numbering>");
    let body = format!("{}<w:p><w:pPr><w:numPr><w:numId w:val='4294967296'/></w:numPr></w:pPr><w:r><w:t>B</w:t></w:r></w:p>{}", p("A"), p("C"));
    let d = decode_docx(&package(
        &body,
        &[("styles", "styles.xml", &style), ("numbering", "numbering.xml", &numbering)],
    ))
    .unwrap();
    assert_eq!(text(&d), "ABC");
    assert_eq!(loss(&d, "list_reference"), 1);
    assert_eq!(d.registry.numberings.len(), 1);
    assert_eq!(d.registry.numberings[0].start, 1);
}
