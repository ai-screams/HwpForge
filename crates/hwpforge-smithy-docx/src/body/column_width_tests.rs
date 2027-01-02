//! Table and column widths. The rules come from Word's own output. Where a table fills
//! or shrinks to the text area Word stops half a point inside it, and the importer uses
//! the whole area; comments mark the cases that were not measured.
use super::tests::package;
use crate::{decode_docx, DocxDecoded};
use hwpforge_core::table::TableRow;

const AUTO: &str = "<w:tblW w:w='0' w:type='auto'/>";
const FIXED: &str = "<w:tblW w:w='0' w:type='auto'/><w:tblLayout w:type='fixed'/>";
fn dxa(width: i32) -> String {
    format!("<w:tblW w:w='{width}' w:type='dxa'/>")
}
/// `cells` holds rows of (span, stated width, content).
fn table(properties: &str, grid: &[i32], rows: &[&[(usize, Option<i32>, &str)]]) -> String {
    let grid: String = grid.iter().map(|w| format!("<w:gridCol w:w='{w}'/>")).collect();
    let rows: String = rows
        .iter()
        .map(|row| {
            let cells: String = row
                .iter()
                .map(|(span, width, content)| {
                    let width = width
                        .map_or(String::new(), |w| format!("<w:tcW w:w='{w}' w:type='dxa'/>"));
                    format!("<w:tc><w:tcPr>{width}<w:gridSpan w:val='{span}'/></w:tcPr>{content}<w:p/></w:tc>")
                })
                .collect();
            format!("<w:tr>{cells}</w:tr>")
        })
        .collect();
    format!("<w:tbl><w:tblPr>{properties}</w:tblPr><w:tblGrid>{grid}</w:tblGrid>{rows}</w:tbl>")
}
fn pair(properties: &str, grid: [i32; 2], cells: [Option<i32>; 2]) -> String {
    table(properties, &grid, &[&[(1, cells[0], ""), (1, cells[1], "")]])
}
fn read(body: &str, styles: &str) -> DocxDecoded {
    let page = "<w:sectPr><w:pgSz w:w='12240' w:h='15840'/><w:pgMar w:left='1800' w:right='1800' w:top='1440' w:bottom='1440'/></w:sectPr>";
    let styles = format!("<w:styles xmlns:w='{}'>{styles}</w:styles>", super::tests::W);
    decode_docx(&package(&format!("{body}<w:p/>{page}"), &[("styles", "styles.xml", &styles)]))
        .unwrap()
}
/// Cell widths per row in twips, one entry per table, outer tables first.
fn widths(d: &DocxDecoded) -> Vec<Vec<Vec<i32>>> {
    let mut out = Vec::new();
    d.document.for_each_table(|t| {
        let first = t.rows[0].cells.iter().map(|c| c.width.as_i32());
        assert_eq!(first.sum::<i32>(), t.width.unwrap().as_i32());
        let row = |r: &TableRow| r.cells.iter().map(|c| c.width.as_i32() / 5).collect();
        out.push(t.rows.iter().map(row).collect());
    });
    out
}
fn count(d: &DocxDecoded, action: &str) -> u64 {
    let found = d.warnings.iter().filter(|w| w.loss() == "table_width" && w.action() == action);
    found.map(|w| w.count()).sum()
}

// 이것을 실패시키는 것: 자동 폭 표를 본문 폭으로 늘림, 어긋난 grid 를 칸 폭보다 먼저 씀,
// 자동 맞춤 표를 본문 폭으로 제한하지 않음, 고정 배치 표를 본문 폭으로 제한함.
#[test]
fn table_width_follows_the_cell_widths() {
    let cells = [Some(2000), Some(4000)];
    for (properties, grid, cells, expected) in [
        (AUTO, [2000, 4000], cells, [2000, 4000]),
        (FIXED, [2000, 4000], cells, [2000, 4000]),
        ("", [2000, 4000], cells, [2000, 4000]),
        (AUTO, [100, 100], cells, [2000, 4000]),
        (FIXED, [100, 100], cells, [2000, 4000]),
        (&dxa(6000), [100, 100], cells, [2000, 4000]),
        ("<w:tblW w:w='5000' w:type='pct'/>", [100, 100], cells, [2880, 5760]),
        (AUTO, [4000, 2000], cells, [2000, 4000]),
        (FIXED, [4000, 2000], cells, [2000, 4000]),
        (FIXED, [2000, 4000], [None, None], [2000, 4000]),
        (AUTO, [6000, 6000], [Some(6000), Some(6000)], [4320, 4320]),
        (FIXED, [6000, 6000], [Some(6000), Some(6000)], [6000, 6000]),
        (&dxa(8640), [2000, 4000], cells, [2880, 5760]),
    ] {
        let d = read(&pair(properties, grid, cells), "");
        assert_eq!(widths(&d), [[expected.to_vec()]], "{properties} {grid:?}");
    }
}
// 이것을 실패시키는 것: 첫 행의 칸 폭만 씀, 선언된 열보다 많은 칸의 폭을 버림,
// 병합 칸 폭을 열 수로 나눔, 이어지는 병합 칸의 폭을 버림.
#[test]
fn every_row_takes_part_in_the_column_widths() {
    let one = |w| (1, Some(w), "");
    for (grid, rows, expected) in [
        (
            vec![100, 100],
            vec![vec![one(2000), one(4000)], vec![one(3000), one(3000)]],
            vec![vec![3000, 4000], vec![3000, 4000]],
        ),
        (
            vec![1000],
            vec![vec![(2, Some(4000), "")], vec![one(1000), (1, None, "")]],
            vec![vec![4000], vec![1000, 3000]],
        ),
        (vec![2000], vec![vec![one(2000), one(4000)]], vec![vec![2000, 4000]]),
        (vec![], vec![vec![one(2000), one(4000)]], vec![vec![2000, 4000]]),
    ] {
        let rows: Vec<&[_]> = rows.iter().map(Vec::as_slice).collect();
        assert_eq!(widths(&read(&table(AUTO, &grid, &rows), "")), [expected], "{grid:?}");
    }
    // Not measured in Word: the wider half of a vertical merge counts like any cell.
    let merged = pair(AUTO, [100, 100], [Some(1000), Some(2000)])
        .replacen("<w:gridSpan w:val='1'/>", "<w:vMerge w:val='restart'/>", 1)
        .replace("</w:tbl>", "<w:tr><w:tc><w:tcPr><w:tcW w:w='1500' w:type='dxa'/><w:vMerge/></w:tcPr><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr></w:tbl>");
    assert_eq!(widths(&read(&merged, "")), [vec![vec![1500, 2000], vec![2000]]]);
}
// 이것을 실패시키는 것: Word 가 배치한 결과인 grid 를 칸 폭으로 덮음, 본문을 꽉 채운 grid 나
// 본문보다 훨씬 좁은 grid 를 Word 가 줄인 결과로 봄, 고정 배치에서 grid 를 먼저 씀.
#[test]
fn a_grid_word_laid_out_is_kept() {
    for (properties, grid, cells, expected) in [
        // A long word widened the first column.
        (AUTO, [2100, 1000], [1000, 1000], [2100, 1000]),
        // Word saved these after fitting the cell widths to the text area.
        (AUTO, [4315, 4315], [4320, 4320], [4315, 4315]),
        (AUTO, [5630, 3000], [4320, 4320], [5630, 3000]),
        // Equal columns some writers leave beside the real cell widths.
        (AUTO, [4320, 4320], [2000, 6640], [2000, 6640]),
        (AUTO, [4309, 4310], [2000, 6640], [2000, 6640]),
        (FIXED, [2100, 1000], [1000, 1000], [1000, 1000]),
    ] {
        let d = read(&pair(properties, grid, cells.map(Some)), "");
        assert_eq!(widths(&d), [[expected.to_vec()]], "{properties} {grid:?}");
    }
}
// 이것을 실패시키는 것: 안쪽 표를 늘 또는 전혀 칸 폭으로 제한하지 않음, 안쪽 표 자신의 배치 방식으로 판단.
#[test]
fn only_a_fixed_outer_table_lets_a_nested_table_overflow() {
    let auto_inner = pair(AUTO, [1701, 1701], [Some(1701), Some(1701)]);
    let garbage_inner = pair(AUTO, [100, 100], [Some(1000), Some(2000)]);
    let layout = "<w:tblLayout w:type='fixed'/>";
    for (layout, inner, cell, expected) in [
        (layout, &auto_inner, 2268, [1701, 1701]),
        ("", &auto_inner, 2268, [1026, 1026]),
        ("", &garbage_inner, 5000, [1000, 2000]),
    ] {
        let outer = table(
            &format!("{}{layout}", dxa(cell)),
            &[cell],
            &[&[(1, Some(cell), inner.as_str())]],
        );
        let d = read(&outer, "");
        assert_eq!(widths(&d), [vec![vec![cell]], vec![expected.to_vec()]], "{layout} {cell}");
    }
}
// 이것을 실패시키는 것: 표 스타일의 배치 방식을 읽지 않음, 직접 지정한 autofit 이 스타일을 덮지 못함,
// 읽은 배치 방식을 계속 지원하지 않는 속성으로 경고.
#[test]
fn layout_is_inherited_and_overridden() {
    let style = "<w:style w:type='table' w:styleId='F'><w:tblPr><w:tblLayout w:type='fixed'/></w:tblPr></w:style>";
    for (direct, expected) in
        [("", 6000), ("<w:tblLayout w:type='autofit'/>", 4320), ("<w:tblLayout/>", 4320)]
    {
        let properties = format!("<w:tblStyle w:val='F'/>{AUTO}{direct}");
        let d = read(&pair(&properties, [6000, 6000], [Some(6000), Some(6000)]), style);
        assert_eq!(widths(&d), [[[expected, expected]]], "{direct}");
        assert!(!d.warnings.iter().any(|w| w.loss() == "table_property"), "{direct}");
    }
}
// 이것을 실패시키는 것: 폭을 모르는 열이 있는 표에 아는 열의 합만 씀, 열 폭 합을 쓴 표에 본문 폭 경고를 남김, 본문 폭으로 줄이거나 채운 표에서 경고를 버림.
#[test]
fn only_container_widths_warn() {
    for (properties, cells, container, fitted, expected) in [
        // The container sets the width even when the known columns happen to equal it.
        (AUTO, [None, Some(8640)], 1, 1, [0, 8639]),
        (AUTO, [Some(2000), Some(4000)], 0, 0, [2000, 4000]),
        (AUTO, [Some(6000), Some(6000)], 1, 1, [4320, 4320]),
        // Not measured in Word: an unknown column takes what the text area leaves.
        (AUTO, [None, Some(4000)], 1, 1, [4640, 4000]),
        (FIXED, [Some(6000), Some(6000)], 0, 0, [6000, 6000]),
    ] {
        let d = read(&pair(properties, [0, 0], cells), "");
        assert_eq!((count(&d, "use_container"), count(&d, "fit_columns")), (container, fitted));
        assert_eq!(widths(&d), [[expected.to_vec()]]);
    }
}
// 이것을 실패시키는 것: 열을 따로 반올림해 마지막 열이 음수가 된 문서를 거부, 줄일 수 있는 표의 큰 합을 거부.
#[test]
fn extreme_columns_do_not_refuse_the_document() {
    let uneven: Vec<_> = [4000, 4000, 4000, 1].map(|w| (1, Some(w), "")).to_vec();
    let d = read(&table(&dxa(1000), &[250; 4], &[&uneven]), "");
    assert_eq!(widths(&d)[0][0].len(), 4);
    let huge = Some(10_000_001);
    let d = read(&pair(AUTO, [10_000_001; 2], [huge, huge]), "");
    assert_eq!(widths(&d), [[[4320, 4320]]]);
}
// 이것을 실패시키는 것: 격자를 쓴 칸의 자동 폭을 담는 폭을 썼다고 알림.
#[test]
fn automatic_cell_widths_report_the_column_source() {
    let body = pair(AUTO, [2000, 4000], [Some(1), Some(1)])
        .replace("<w:tcW w:w='1' w:type='dxa'/>", "<w:tcW w:w='0' w:type='auto'/>");
    let d = read(&body, "");
    assert_eq!(widths(&d), [[[2000, 4000]]]);
    assert_eq!((count(&d, "use_columns"), count(&d, "use_container")), (2, 0));
}
