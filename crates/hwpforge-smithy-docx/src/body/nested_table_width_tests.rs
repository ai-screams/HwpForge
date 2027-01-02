use super::tests::package;
use crate::{decode_docx, DocxDecoded};
use hwpforge_core::table::Table;
fn inner(kind: &str, value: &str, grid: &str, cell: &str) -> String {
    let width = if kind == "absent" {
        String::new()
    } else if kind == "default" {
        format!("<w:tblW w:w='{value}'/>")
    } else {
        format!("<w:tblW w:type='{kind}' w:w='{value}'/>")
    };
    format!("<w:tbl><w:tblPr>{width}</w:tblPr>{grid}<w:tr><w:tc><w:tcPr>{cell}</w:tcPr><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr></w:tbl>")
}
fn grid(a: i32, b: i32) -> String {
    format!("<w:tblGrid><w:gridCol w:w='{a}'/><w:gridCol w:w='{b}'/></w:tblGrid>")
}
fn decode(inner: &str, nested: bool) -> DocxDecoded {
    let body = if nested {
        format!("<w:tbl><w:tblPr><w:tblW w:w='2268'/><w:tblLayout w:type='fixed'/></w:tblPr><w:tblGrid><w:gridCol w:w='2268'/></w:tblGrid><w:tr><w:tc>{inner}</w:tc></w:tr></w:tbl>")
    } else {
        format!("{inner}<w:sectPr><w:pgSz w:w='2052' w:h='16838'/><w:pgMar w:top='0' w:right='0' w:bottom='0' w:left='0' w:header='0' w:footer='0' w:gutter='0'/></w:sectPr>")
    };
    decode_docx(&package(&body, &[])).unwrap()
}
fn tables(d: &DocxDecoded) -> Vec<Table> {
    let mut ts = Vec::new();
    d.document.for_each_table(|t| ts.push(t.clone()));
    ts
}
fn count(d: &DocxDecoded, loss: &str, action: &str) -> u64 {
    d.warnings.iter().filter(|w| w.loss() == loss && w.action() == action).map(|w| w.count()).sum()
}
// 이것을 실패시키는 것: 완전 grid를 컨테이너에 제한, 작은 grid 확대, nil/미지정/type 누락 제외.
#[test]
fn nested_table_width_preserves_known_grid() {
    for (a, b, expected) in [
        (850, 850, 8500),
        (1134, 1134, 11340),
        (1701, 1701, 17010),
        (4418, 4418, 44180),
        (2152, 2153, 21525),
    ] {
        for kind in ["absent", "dxa", "auto", "nil", "default"] {
            let d = decode(&inner(kind, &(a + b).to_string(), &grid(a, b), ""), true);
            let ts = tables(&d);
            let t = &ts[1];
            assert_eq!(t.width.unwrap().as_i32(), expected, "{kind}/{a}");
            assert_eq!(t.rows[0].cells[0].width.as_i32(), a * 5);
            assert_eq!(t.rows[0].cells[1].width.as_i32(), b * 5);
            assert_eq!(count(&d, "table_width", "use_container"), 0);
            assert_eq!(count(&d, "table_width", "fit_columns"), 0);
        }
    }
}
// 이것을 실패시키는 것: 미지 종류와 pct를 grid로 승격하거나 최상위에 중첩 정책 적용.
#[test]
fn nested_table_width_unknown_percentage_and_top_level() {
    for (kind, value, nested, container, unsupported) in [
        ("unknown", "3402", true, 0, 1),
        ("pct", "5000", true, 1, 0),
        ("pct", "2500", true, 1, 0),
        // The page limits a table of the text; no cell width has to shrink with it.
        ("auto", "0", false, 1, 0),
    ] {
        let d = decode(&inner(kind, value, &grid(1701, 1701), ""), nested);
        let ts = tables(&d);
        let t = ts.last().unwrap();
        assert_eq!(t.width.unwrap().as_i32(), 10260);
        assert_eq!(t.rows[0].cells[0].width.as_i32(), 5130);
        assert_eq!(count(&d, "table_width", "fit_columns"), 1);
        assert_eq!(count(&d, "table_width", "use_container"), container);
        assert_eq!(count(&d, "table_width_type", "omit"), unsupported);
        if unsupported == 1 {
            let w = d.warnings.iter().find(|w| w.loss() == "table_width_type").unwrap();
            assert_eq!(w.code(), "DOCX_UNSUPPORTED_ATTRIBUTE");
            assert_eq!(w.message(), "Unknown width type omitted; width uses the container");
            assert_eq!(w.part(), Some("text/body.xml"));
        }
    }
}
// 이것을 실패시키는 것: 명시한 표 폭 대신 grid 합계 사용, 열을 맞춘 사실이나 tcW 충돌의 경고 누락.
#[test]
fn nested_table_width_conflicts_are_distinct() {
    let d = decode(&inner("dxa", "2000", &grid(1134, 1134), ""), true);
    assert_eq!(tables(&d)[1].width.unwrap().as_i32(), 10000);
    assert_eq!(count(&d, "table_width", "fit_columns"), 1);
    let d = decode(&inner("auto", "0", &grid(1134, 1134), "<w:tcW w:w='1000'/>"), true);
    assert_eq!(tables(&d)[1].rows[0].cells[0].width.as_i32(), 5670);
    assert_eq!(count(&d, "table_width", "use_container"), 0);
    assert_eq!(count(&d, "table_width", "fit_columns"), 1);
    assert_eq!(
        d.warnings.iter().find(|w| w.action() == "fit_columns").unwrap().message(),
        "Cell width preferences differ from the resolved column widths"
    );
}
// 이것을 실패시키는 것: 열 정보가 없는 표의 진단 억제, 명시한 표 폭을 고정 배치 바깥 칸으로 제한.
#[test]
fn nested_table_width_with_an_incomplete_grid() {
    for (kind, g, cell, width, approximated) in [
        ("auto", "", "", 10260, 1),
        (
            "dxa",
            "<w:tblGrid><w:gridCol/><w:gridCol w:w='1701'/></w:tblGrid>",
            "<w:tcW w:w='1701'/>",
            17010,
            0,
        ),
    ] {
        let d = decode(&inner(kind, "3402", g, cell), true);
        assert_eq!(tables(&d)[1].width.unwrap().as_i32(), width);
        assert_eq!(count(&d, "table_width", "use_container"), approximated);
        assert_eq!(count(&d, "table_width", "fit_columns"), approximated);
    }
}

// 이것을 실패시키는 것: 지연된 tblW 경고를 tcW 뒤에 집계하거나 상속 사용 횟수만큼 복제.
#[test]
fn nested_table_width_deferred_diagnostics_preserve_source_order() {
    let body = "<w:tbl><w:tblPr><w:tblW w:type='auto'/><w:shd/></w:tblPr><w:tr><w:tc><w:tcPr><w:tcW w:type='auto'/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>";
    let d = decode_docx(&package(body, &[])).unwrap();
    let width = d.warnings.iter().position(|w| w.action() == "use_container").unwrap();
    let shade = d.warnings.iter().position(|w| w.loss() == "cell_background").unwrap();
    assert!(width < shade);
    assert_eq!(d.warnings[width].count(), 1);
    assert_eq!(count(&d, "table_width", "use_columns"), 1);
    assert_eq!(d.warnings[width].location(), Some("tblW#5"));
}

// 이것을 실패시키는 것: 선언 대신 표마다 진단, 직접 폭 overlay에서 종류/출처 누락, 미사용 선언 삭제.
#[test]
fn nested_table_width_inherited_declarations_are_settled_once() {
    let styles = format!("<w:styles xmlns:w='{}'><w:style w:type='table' w:styleId='s'><w:tblPr><w:tblW w:type='auto'/></w:tblPr></w:style></w:styles>", super::tests::W);
    let styled = inner("absent", "0", &grid(1134, 1134), "")
        .replace("<w:tblPr>", "<w:tblPr><w:tblStyle w:val='s'/>");
    let outer = |content: &str| {
        format!("<w:tbl><w:tblPr><w:tblW w:w='2268'/><w:tblLayout w:type='fixed'/></w:tblPr><w:tr><w:tc>{content}</w:tc></w:tr></w:tbl>")
    };
    let unknown = styled.replace(&grid(1134, 1134), "");
    for (body, expected) in [
        (outer(&format!("{styled}{styled}")), 0),
        (format!("{unknown}{}", outer(&styled)), 1),
        ("<w:p/>".to_string(), 1),
        (outer(&styled.replace("</w:tblPr>", "<w:tblW w:type='pct' w:w='5000'/></w:tblPr>")), 2),
    ] {
        let d = decode_docx(&package(&body, &[("styles", "styles.xml", &styles)])).unwrap();
        assert_eq!(count(&d, "table_width", "use_container"), expected);
        if expected == 2 {
            assert_eq!(tables(&d)[1].width.unwrap().as_i32(), 10260);
        }
        if expected > 0 {
            let w = d.warnings.iter().find(|w| w.action() == "use_container").unwrap();
            assert_eq!(w.part(), Some("text/styles.xml"));
        }
    }
}

// 이것을 실패시키는 것: tblLayout별 컨테이너 축소, 폭에 따른 최소 행 높이 재계산.
#[test]
fn nested_table_width_layout_and_minimum_height_are_independent() {
    for layout in ["fixed", "autofit"] {
        for (column, width) in [(850, 8500), (1701, 17010)] {
            let input = inner("auto", "0", &grid(column, column), "")
                .replace("</w:tblPr>", &format!("<w:tblLayout w:type='{layout}'/></w:tblPr>"))
                .replace("<w:tr>", "<w:tr><w:trPr><w:trHeight w:val='800' w:hRule='atLeast'/></w:trPr>")
                .replace("<w:p/>", "<w:p><w:r><w:rPr><w:rFonts w:ascii='Cambria'/><w:sz w:val='22'/></w:rPr><w:t>A long ASCII line which may wrap in a narrow cell</w:t></w:r></w:p>");
            let decoded = decode(&input, true);
            let ts = tables(&decoded);
            assert_eq!(ts[1].width.unwrap().as_i32(), width);
            assert_eq!(ts[1].rows[0].height.unwrap().as_i32(), 4000);
        }
    }
}
// 이것을 실패시키는 것: grid 합계 범위 검사를 우회하여 유효한 표로 수락, 여백보다 좁은 열을 거부.
#[test]
fn nested_table_width_overflow_fails_closed_and_narrow_columns_pass() {
    for (g, column) in [
        (grid(10000001, 10000001), None),
        (grid(216, 216), Some(1080)),
        (grid(100, 100), Some(500)),
    ] {
        let input = inner("auto", "0", &g, "");
        let body = format!("<w:tbl><w:tblPr><w:tblW w:w='2268'/><w:tblLayout w:type='fixed'/></w:tblPr><w:tblGrid><w:gridCol w:w='2268'/></w:tblGrid><w:tr><w:tc>{input}</w:tc></w:tr></w:tbl>");
        let decoded = decode_docx(&package(&body, &[]));
        assert_eq!(decoded.is_err(), column.is_none());
        if let Some(column) = column {
            let cells: Vec<_> = tables(&decoded.unwrap())[1].rows[0]
                .cells
                .iter()
                .map(|c| c.width.as_i32())
                .collect();
            assert_eq!(cells, [column, column]);
        }
    }
}

// 이것을 실패시키는 것: 목록의 저장된 경고 위치를 소비하기 전에 폭 진단 슬롯을 제거/병합.
#[test]
fn nested_table_width_diagnostics_do_not_move_deferred_list_warnings() {
    let item = |text: &str| {
        format!("<w:p><w:pPr><w:numPr><w:ilvl w:val='0'/><w:numId w:val='1'/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
    };
    let numbering = format!("<w:numbering xmlns:w='{}'><w:abstractNum w:abstractNumId='1'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/></w:lvl></w:abstractNum><w:num w:numId='1'><w:abstractNumId w:val='1'/></w:num></w:numbering>", super::tests::W);
    let nested = inner("auto", "0", &grid(1134, 1134), "")
        .replacen("<w:p/>", &item("b"), 1)
        .replacen("<w:p/>", &item("c"), 1);
    let body = format!("{}<w:tbl><w:tblPr><w:tblW w:w='2268'/><w:tblLayout w:type='fixed'/></w:tblPr><w:tblGrid><w:gridCol w:w='2268'/></w:tblGrid><w:tr><w:tc>{nested}{}</w:tc></w:tr></w:tbl>{}<w:sectPr><w:docGrid w:type='lines'/></w:sectPr>",item("a"),item("d"),item("e"));
    let d = decode_docx(&package(&body, &[("numbering", "numbering.xml", &numbering)])).unwrap();
    let warnings = d
        .warnings
        .iter()
        .filter(|w| matches!(w.loss(), "list_numbering_split" | "page_property"))
        .map(|w| w.loss())
        .collect::<Vec<_>>();
    assert_eq!(warnings, ["list_numbering_split", "page_property"]);
    assert!(!d.warnings.iter().any(|w| w.loss() == "table_width"));
}

const CELL_WIDTH_BODIES: [(&str, &str); 4] = [
    ("auto", "<w:tbl><w:tblPr><w:tblW w:w='2000'/></w:tblPr><w:tblGrid><w:gridCol w:w='2000'/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tblW w:type='auto'/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>"),
    ("nil", "<w:tbl><w:tblPr><w:tblW w:w='2000'/></w:tblPr><w:tblGrid><w:gridCol w:w='2000'/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tblW w:type='nil'/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>"),
    ("auto_with_cell_width", "<w:tbl><w:tblPr><w:tblW w:w='2000'/></w:tblPr><w:tblGrid><w:gridCol w:w='2000'/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tblW w:type='auto'/><w:tcW w:type='auto'/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>"),
    ("nil_with_cell_width", "<w:tbl><w:tblPr><w:tblW w:w='2000'/></w:tblPr><w:tblGrid><w:gridCol w:w='2000'/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tblW w:type='nil'/><w:tcW w:type='auto'/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>"),
];

// 이것을 실패시키는 것: 칸 tblW를 표의 지연 경로로 보내거나 즉시 폭 진단을 누락.
#[test]
fn cell_table_width_warnings_preserve_first_location_and_count() {
    for (name, body) in CELL_WIDTH_BODIES {
        let d = decode_docx(&package(body, &[])).unwrap();
        // An automatic cell width reports the columns instead.
        assert_eq!(count(&d, "table_width", "use_columns"), u64::from(body.contains("<w:tcW")));
        let warnings: Vec<_> = d
            .warnings
            .iter()
            .filter(|w| w.loss() == "table_width" && w.action() != "use_columns")
            .collect();
        assert_eq!(warnings.len(), 1, "{name}");
        let w = warnings[0];
        assert_eq!(
            (w.code(), w.loss(), w.action(), w.count(), w.part(), w.location()),
            (
                "DOCX_TABLE_WIDTH_APPROXIMATED",
                "table_width",
                "use_container",
                1,
                Some("text/body.xml"),
                Some("tblW#11"),
            ),
            "{name}",
        );
    }
}

// 이것을 실패시키는 것: 본문 표의 읽기/수집 연결 또는 스타일 선언의 최종 확정 제거.
#[test]
fn table_width_declarations_are_finalized_in_each_context() {
    for kind in ["auto", "nil"] {
        for nested in [false, true] {
            for (grid, expected) in [(grid(500, 500), 0), (String::new(), 1)] {
                let d = decode(&inner(kind, "0", &grid, ""), nested);
                assert_eq!(count(&d, "table_width", "use_container"), expected);
            }
        }
        for context in ["tblPr", "tcPr"] {
            let styles = format!("<w:styles xmlns:w='{}'><w:style w:type='table' w:styleId='T'><w:{context}><w:tblW w:type='{kind}'/></w:{context}></w:style></w:styles>", super::tests::W);
            let body = "<w:tbl><w:tblPr><w:tblStyle w:val='T'/></w:tblPr><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl>";
            let d = decode_docx(&package(body, &[("styles", "styles.xml", &styles)])).unwrap();
            assert_eq!(
                count(&d, "table_width", "use_container"),
                if context == "tblPr" { 1 } else { 0 }
            );
        }
    }
}

fn narrow_table(properties: &str, columns: &[(i32, &str)]) -> String {
    let grid: String = columns.iter().map(|(w, _)| format!("<w:gridCol w:w='{w}'/>")).collect();
    let cells: String = columns
        .iter()
        .map(|(w, content)| {
            let width = if *w > 0 { format!("<w:tcW w:w='{w}' w:type='dxa'/>") } else { "".into() };
            format!("<w:tc><w:tcPr>{width}</w:tcPr>{content}</w:tc>")
        })
        .collect();
    format!("<w:tbl><w:tblPr>{properties}</w:tblPr><w:tblGrid>{grid}</w:tblGrid><w:tr>{cells}</w:tr></w:tbl>")
}
fn narrow_text(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}
// Every table's cell widths and cell texts, outer tables first.
fn narrow_cells(d: &DocxDecoded) -> Vec<(Vec<i32>, Vec<String>)> {
    tables(d)
        .iter()
        .map(|t| {
            let cells = || t.rows.iter().flat_map(|r| &r.cells);
            (
                cells().map(|c| c.width.as_i32()).collect(),
                cells()
                    .map(|c| c.paragraphs.iter().map(|p| p.text_content()).collect::<String>())
                    .collect(),
            )
        })
        .collect()
}
fn narrow_decode(body: &str) -> DocxDecoded {
    decode_docx(&package(&format!("{body}<w:p/>"), &[])).unwrap()
}
// 이것을 실패시키는 것: 여백을 뺀 내용 폭이 0 이하인 칸에서 문서를 거부하거나 열 폭을 바꿈.
#[test]
fn spacer_column_narrower_than_its_margins_keeps_its_width() {
    let margins = "<w:tblCellMar><w:left w:w='500' w:type='dxa'/><w:right w:w='500' w:type='dxa'/></w:tblCellMar>";
    for (properties, gap) in [
        ("<w:tblW w:w='6200' w:type='dxa'/>", 200),
        ("<w:tblW w:w='6216' w:type='dxa'/>", 216),
        ("<w:tblW w:w='6050' w:type='dxa'/>", 50),
        (&format!("<w:tblW w:w='6900' w:type='dxa'/>{margins}"), 900),
    ] {
        let d = narrow_decode(&narrow_table(
            properties,
            &[(3000, &narrow_text("left")), (gap, "<w:p/>"), (3000, &narrow_text("right"))],
        ));
        assert_eq!(
            narrow_cells(&d),
            [(vec![15000, gap * 5, 15000], vec!["left".into(), "".into(), "right".into()])],
            "{gap}"
        );
        assert!(!d.warnings.iter().any(|w| w.loss() == "table_width"), "{gap}");
    }
}
// 이것을 실패시키는 것: 내용 폭이 없는 칸의 중첩 표에 음수·0 컨테이너를 넘기거나 안쪽 열을 거부.
#[test]
fn tables_nested_in_narrow_cells_are_kept() {
    let inner = narrow_table("", &[(100, &narrow_text("x"))]) + "<w:p/>";
    let outer = "<w:tblW w:w='4000' w:type='dxa'/>";
    let d = narrow_decode(&narrow_table(outer, &[(4000, &inner)]));
    assert_eq!(narrow_cells(&d), [(vec![20000], vec!["".into()]), (vec![500], vec!["x".into()])]);
    let middle = narrow_table("", &[(2000, &inner)]) + "<w:p/>";
    let d = narrow_decode(&narrow_table(outer, &[(4000, &middle)]));
    assert_eq!(
        narrow_cells(&d),
        [
            (vec![20000], vec!["".into()]),
            (vec![10000], vec!["".into()]),
            (vec![500], vec!["x".into()])
        ]
    );
    // A percentage table fills the whole narrow cell: its margins leave no content width.
    let full = narrow_table(
        "<w:tblW w:w='5000' w:type='pct'/>",
        &[(100, &narrow_text("a")), (100, &narrow_text("b"))],
    ) + "<w:p/>";
    let d = narrow_decode(&narrow_table("<w:tblW w:w='150' w:type='dxa'/>", &[(150, &full)]));
    assert_eq!(
        narrow_cells(&d),
        [(vec![750], vec!["".into()]), (vec![375, 375], vec!["a".into(), "b".into()])]
    );
    assert_eq!(count(&d, "table_width", "use_container"), 1);
    assert_eq!(count(&d, "table_width", "fit_columns"), 1);
}
// 이것을 실패시키는 것: gridCol 0을 오류로 읽거나, 반올림으로 폭이 0이 된 열에서 문서를 거부.
#[test]
fn zero_width_columns_do_not_refuse_the_document() {
    for (properties, columns, expected, approximated) in [
        // The cell preference supplies the column the grid leaves at zero.
        (
            "<w:tblW w:w='3000' w:type='dxa'/>",
            [(0, "<w:tcW w:w='1000' w:type='dxa'/>"), (2000, "")],
            [5000, 10000],
            0,
        ),
        // Nothing states the column: it keeps the smallest share.
        ("<w:tblW w:w='2000' w:type='dxa'/>", [(0, ""), (2000, "")], [1, 9999], 1),
        // 5 of 15005 parts of a 1500 wide table round to nothing.
        ("<w:tblW w:w='300' w:type='dxa'/>", [(1, ""), (3000, "")], [0, 1500], 1),
    ] {
        let grid: String = columns.iter().map(|(w, _)| format!("<w:gridCol w:w='{w}'/>")).collect();
        let cells: String = columns
            .iter()
            .zip(["a", "b"])
            .map(|((_, cell), text)| {
                format!("<w:tc><w:tcPr>{cell}</w:tcPr>{}</w:tc>", narrow_text(text))
            })
            .collect();
        let d = narrow_decode(&format!(
            "<w:tbl><w:tblPr>{properties}</w:tblPr><w:tblGrid>{grid}</w:tblGrid><w:tr>{cells}</w:tr></w:tbl>"
        ));
        assert_eq!(narrow_cells(&d), [(expected.to_vec(), vec!["a".into(), "b".into()])]);
        assert_eq!(count(&d, "table_width", "fit_columns"), approximated, "{properties}");
    }
    // A table inside the column that rounding left without width has nothing to fill.
    let inner = narrow_table("<w:tblW w:w='5000' w:type='pct'/>", &[(100, &narrow_text("x"))]);
    let d = narrow_decode(&format!(
        "<w:tbl><w:tblPr><w:tblW w:w='300' w:type='dxa'/></w:tblPr><w:tblGrid><w:gridCol w:w='1'/><w:gridCol w:w='3000'/></w:tblGrid><w:tr><w:tc>{inner}<w:p/></w:tc><w:tc>{}</w:tc></w:tr></w:tbl>",
        narrow_text("b")
    ));
    assert_eq!(
        narrow_cells(&d),
        [(vec![0, 1500], vec!["".into(), "b".into()]), (vec![0], vec!["x".into()])]
    );
    // Three columns round up when rounded one by one; together they still fit.
    let cells = "<w:tc><w:p/></w:tc>".repeat(4);
    let body = format!("<w:tbl><w:tblPr><w:tblW w:w='0.4' w:type='dxa'/></w:tblPr><w:tblGrid><w:gridCol w:w='1000'/><w:gridCol w:w='1000'/><w:gridCol w:w='1000'/><w:gridCol w:w='1'/></w:tblGrid><w:tr>{cells}</w:tr></w:tbl><w:p/>");
    assert_eq!(narrow_cells(&narrow_decode(&body))[0].0, [1, 0, 1, 0]);
    // A negative width stays a malformed grid.
    let body = "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w='-1'/></w:tblGrid><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/>";
    assert!(decode_docx(&package(body, &[])).is_err());
}

const FIELD: &str = "<w:p><w:r><w:fldChar w:fldCharType='begin'/></w:r><w:r><w:instrText>DATE</w:instrText></w:r><w:r><w:fldChar w:fldCharType='separate'/></w:r><w:r><w:t>D</w:t></w:r><w:r><w:fldChar w:fldCharType='end'/></w:r></w:p>";
// Its warning waits for the end of the document, like the table width warning.
const LINK: &str =
    "<w:p><w:hyperlink w:anchor='x' w:tooltip='t'><w:r><w:t>A</w:t></w:r></w:hyperlink></w:p>";
// Without `known` nothing states the column, so an automatic table takes its container.
fn one_cell(properties: &str, known: bool, content: &str) -> String {
    let (grid, width) = if known {
        ("<w:tblGrid><w:gridCol w:w='2000'/></w:tblGrid>", "<w:tcW w:w='2000' w:type='dxa'/>")
    } else {
        ("", "")
    };
    format!("<w:tbl><w:tblPr>{properties}</w:tblPr>{grid}<w:tr><w:tc><w:tcPr>{width}</w:tcPr>{content}</w:tc></w:tr></w:tbl>")
}
fn delayed(d: &DocxDecoded) -> Vec<(&str, u64, Option<&str>)> {
    d.warnings
        .iter()
        .filter(|w| {
            matches!(w.loss(), "field_function" | "hyperlink_target" | "list_numbering_split")
                || w.action() == "use_container"
        })
        .map(|w| (w.loss(), w.count(), w.location().filter(|_| w.loss() == "table_width")))
        .collect()
}

// 이것을 실패시키는 것: 선언이 순번을 소비하지 않음, 첫 유지 선언 대신 다른 선언의 자리·예시 사용,
// 버려진 선언을 횟수나 자리에 포함, 폭 경고를 다른 지연 경고 뒤로 모음.
#[test]
fn auto_width_warning_keeps_its_place_among_other_warnings() {
    const AUTO: &str = "<w:tblW w:type='auto'/>";
    const NIL: &str = "<w:tblW w:type='nil'/>";
    let kept = |properties| one_cell(properties, false, "<w:p/>");
    // A table whose columns are known does not need its container and does not warn.
    let discarded = one_cell(AUTO, true, "<w:p/>");
    for (body, expected) in [
        (
            format!("{FIELD}{}", kept(AUTO)),
            vec![("field_function", 1, None), ("table_width", 1, Some("tblW#16"))],
        ),
        (
            format!("{}{FIELD}{}", kept(AUTO), kept(NIL)),
            vec![("table_width", 2, Some("tblW#5")), ("field_function", 1, None)],
        ),
        (
            format!("{discarded}{FIELD}{}", kept(NIL)),
            vec![("field_function", 1, None), ("table_width", 1, Some("tblW#26"))],
        ),
        (
            one_cell(AUTO, false, LINK),
            vec![("table_width", 1, Some("tblW#5")), ("hyperlink_target", 1, None)],
        ),
        (
            format!("{LINK}{}", one_cell(AUTO, false, LINK)),
            vec![("hyperlink_target", 2, None), ("table_width", 1, Some("tblW#9"))],
        ),
    ] {
        let d = decode_docx(&package(&format!("{body}<w:p/>"), &[])).unwrap();
        assert_eq!(delayed(&d), expected, "{body}");
    }
    // A style declaration no table uses still warns, ahead of every body warning.
    let styles = format!("<w:styles xmlns:w='{}'><w:style w:type='table' w:styleId='a'><w:tblPr>{AUTO}</w:tblPr></w:style><w:style w:type='table' w:styleId='b'><w:tblPr>{NIL}</w:tblPr></w:style></w:styles>", super::tests::W);
    let d = decode_docx(&package(LINK, &[("styles", "styles.xml", &styles)])).unwrap();
    assert_eq!(delayed(&d), [("table_width", 2, Some("tblW")), ("hyperlink_target", 1, None)]);
    let first = d.warnings.iter().find(|w| w.loss() == "table_width").unwrap();
    assert_eq!(first.part(), Some("text/styles.xml"));
}

// 이것을 실패시키는 것: 번호가 저장한 경고 자리와 폭 선언의 자리를 서로 다른 기준으로 셈,
// 선언의 자리를 표 끝이나 문서 끝으로 미룸.
#[test]
fn auto_width_warning_keeps_its_place_among_numbering_warnings() {
    const AUTO: &str = "<w:tblW w:type='auto'/>";
    let item = |text: &str| {
        format!("<w:p><w:pPr><w:numPr><w:ilvl w:val='0'/><w:numId w:val='1'/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
    };
    let numbering = format!("<w:numbering xmlns:w='{}'><w:abstractNum w:abstractNumId='1'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/></w:lvl></w:abstractNum><w:num w:numId='1'><w:abstractNumId w:val='1'/></w:num></w:numbering>", super::tests::W);
    let body = |outer: &str, inner: &str, tail: &str| {
        let nested = one_cell(inner, false, &item("c"));
        let table = one_cell(outer, false, &format!("{}{nested}{}", item("b"), item("d")));
        format!("{}{table}{}{tail}<w:p/>", item("a"), item("e"))
    };
    for (body, expected) in [
        (
            body(AUTO, AUTO, ""),
            vec![("table_width", 2, Some("tblW#12")), ("list_numbering_split", 4, None)],
        ),
        (
            body("", AUTO, ""),
            vec![("list_numbering_split", 4, None), ("table_width", 1, Some("tblW#24"))],
        ),
        (
            body("", "", &one_cell(AUTO, false, "<w:p/>")),
            vec![("list_numbering_split", 4, None), ("table_width", 1, Some("tblW#50"))],
        ),
    ] {
        let d =
            decode_docx(&package(&body, &[("numbering", "numbering.xml", &numbering)])).unwrap();
        assert_eq!(delayed(&d), expected, "{body}");
    }
}

// 이것을 실패시키는 것: 자동 폭 선언마다 문서 경고 목록에 임시 자리를 두어
// 경고 기록 한 번이 선언 수만큼 비교하게 하는 것.
#[test]
fn auto_width_declarations_do_not_lengthen_warning_lookups() {
    let table = one_cell("<w:tblW w:type='auto'/>", false, "<w:p/>");
    let hidden = "<w:p><w:r><w:rPr><w:vanish/></w:rPr><w:t>A</w:t></w:r></w:p>";
    let body = table.repeat(256) + &hidden.repeat(1024);
    crate::warning::take_lookups();
    let d = decode_docx(&package(&body, &[])).unwrap();
    let (calls, compared) = crate::warning::take_lookups();
    assert!(compared <= calls * d.warnings.len(), "{compared} > {calls} * {}", d.warnings.len());
    assert_eq!(count(&d, "table_width", "use_container"), 256);
}
