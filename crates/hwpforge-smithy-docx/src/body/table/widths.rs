use super::*;

/// Word ends a table it shrank to the text area half a point inside that area.
const SHRUNK_TABLE_GAP: std::ops::RangeInclusive<i64> = 1..=100;

/// Scales columns to `width`. Rounding the column edges, not the columns, keeps every
/// column at zero or more and the total exact.
fn scale(columns: &[i32], width: i32) -> Option<Vec<i32>> {
    let total = i128::from(sum(columns));
    let (mut before, mut edge) = (0_i128, 0_i128);
    columns
        .iter()
        .map(|column| {
            before += i128::from(*column);
            let next = (before * i128::from(width) * 2 + total).checked_div(total * 2)?;
            let value = next - edge;
            edge = next;
            i32::try_from(value).ok()
        })
        .collect()
}
fn sum(columns: &[i32]) -> i64 {
    columns.iter().map(|v| i64::from(*v)).sum()
}
/// Column widths the cells ask for: the widest cell of one column, then spans from
/// narrow to wide. A span gives what its known columns leave to the others, and
/// widens its columns in proportion when they are all known and too narrow.
fn cell_columns(count: usize, preferences: &[(usize, usize, i32)]) -> Vec<Option<i32>> {
    let mut columns: Vec<Option<i32>> = vec![None; count];
    let mut spans = Vec::new();
    for &(col, span, width) in preferences {
        if span == 1 {
            columns[col] = columns[col].max(Some(width));
        } else {
            spans.push((col, span, width));
        }
    }
    spans.sort_by_key(|(_, span, _)| *span);
    for (col, span, width) in spans {
        let range = &mut columns[col..col + span];
        let known: i64 = range.iter().flatten().map(|v| i64::from(*v)).sum();
        let missing = range.iter().filter(|v| v.is_none()).count() as i64;
        let extra = i64::from(width) - known;
        if extra <= 0 {
            continue;
        }
        let (mut taken, mut seen) = (0, 0);
        for column in range {
            let part = match *column {
                Some(value) if missing == 0 => {
                    seen += i64::from(value);
                    i64::from(value) + extra * seen / known - taken
                }
                Some(_) => continue,
                None => {
                    seen += 1;
                    extra * seen / missing - taken
                }
            };
            taken += part - column.map_or(0, i64::from);
            // Every part is at most the i32 span width.
            *column = Some(part as i32);
        }
    }
    columns
}
impl WidthPlan {
    /// Word lays a table out from its cell widths and stores the result in the grid.
    /// The grid therefore wins only where the cell widths could have produced it: an
    /// automatic layout may widen a column for its content, and narrows columns only
    /// to fit the area it is limited to. Any other grid is ignored.
    fn columns(&self, limit: Option<i32>) -> Vec<Option<i32>> {
        let mut columns = cell_columns(self.columns.len(), &self.preferences);
        if !self.fixed {
            if let Some(grid) = self.columns.iter().copied().collect::<Option<Vec<_>>>() {
                let wide_enough = self
                    .preferences
                    .iter()
                    .all(|&(col, span, width)| sum(&grid[col..col + span]) >= i64::from(width));
                let shrunk =
                    limit.is_some_and(|v| SHRUNK_TABLE_GAP.contains(&(i64::from(v) - sum(&grid))));
                if wide_enough || shrunk {
                    return self.columns.clone();
                }
            }
        }
        for (column, grid) in columns.iter_mut().zip(&self.columns) {
            *column = column.or(*grid);
        }
        columns
    }
    /// `limited` is false inside a fixed layout table, whose cells do not hold back
    /// a wider table.
    pub(super) fn apply(
        self,
        table: &mut Table,
        container: i32,
        limited: bool,
        part: &str,
        w: &mut Vec<DocxWarning>,
    ) -> Result<()> {
        use properties::WidthKind;
        let error = || {
            DocxError::invalid(
                part,
                &self.at,
                "inconsistent or overflowing table width distribution",
            )
        };
        // A table inside a cell that rounding left without width has nothing to fill.
        if container < 0 {
            return Err(error());
        }
        let relative = matches!(self.width_kind, WidthKind::Pct | WidthKind::Unknown);
        let limit = ((limited && !self.fixed) || relative).then_some(container);
        // The declared width, if any, is what the columns have to add up to.
        let target = match (self.width, limit) {
            (Some(width), Some(limit)) => Some(width.min(limit)),
            (Some(width), None) => Some(width),
            (None, _) => relative.then_some(container),
        };
        let known = self.columns(target.or(limit));
        let missing = known.iter().filter(|v| v.is_none()).count() as i64;
        let stated: i64 = known.iter().flatten().map(|v| i64::from(*v)).sum();
        // Without a declared width the columns decide, unless they are not all known or
        // an automatic layout does not fit the area it is limited to.
        let limited_by = limit.filter(|limit| i64::from(*limit) < stated);
        let by_container = missing > 0 || limited_by.is_some();
        let width = match target {
            Some(width) => width,
            None if by_container => container,
            None => i32::try_from(stated).map_err(|_| error())?,
        };
        // Columns nothing describes share what the others leave.
        let rest = (i64::from(width) - stated).max(0);
        let mut seen = 0;
        let columns: Vec<i32> = known
            .iter()
            .map(|v| {
                v.unwrap_or_else(|| {
                    seen += 1;
                    ((rest * seen / missing - rest * (seen - 1) / missing) as i32).max(1)
                })
            })
            .collect();
        let scaled = missing > 0 || sum(&columns) != i64::from(width);
        if let Some(diagnostic) = &self.width_diagnostic {
            // The warning says that the container set the width.
            if by_container {
                diagnostic.container.set(true);
            } else {
                diagnostic.grid.set(true);
            }
        }
        // Rounding may leave a narrow column no width; the table keeps the column.
        let columns = scale(&columns, width).ok_or_else(error)?;
        table.width = Some(HwpUnit::new(width).map_err(|_| error())?);
        let margin = table.in_margin.unwrap_or_default();
        let mut approximate = scaled;
        for cell in self.cells {
            let width: i32 = columns[cell.col..cell.col + cell.span].iter().sum();
            approximate |= cell.preferred.is_some_and(|p| p != width);
            let target = &mut table.rows[cell.row].cells[cell.cell];
            target.width = HwpUnit::new(width).map_err(|_| error())?;
            let margin = target.margin.unwrap_or(margin);
            let content = width
                .checked_sub(margin.left.as_i32())
                .and_then(|v| v.checked_sub(margin.right.as_i32()))
                .ok_or_else(error)?;
            // A spacer column can be narrower than its cell margins. The column
            // keeps its source width; only a table nested in it needs a container,
            // and it takes the whole cell when the margins leave nothing.
            let container = if content > 0 { content } else { width };
            apply_pending(
                cell.nested,
                &mut target.paragraphs,
                &cell.anchor_boundaries,
                (container, !self.fixed),
                part,
                w,
            )?;
        }
        if approximate {
            record(w, Kind::TableWidthApproximated, "table_width", "fit_columns", || {
                (
                    Some(part),
                    Some(&self.at),
                    if scaled {
                        "Table/column widths use container proportions and final-column rounding remainder"
                    } else {
                        "Cell width preferences differ from the resolved column widths"
                    },
                )
            })?;
        }
        Ok(())
    }
}
pub(in crate::body) fn apply_pending(
    pending: Vec<(usize, WidthPlan)>,
    paragraphs: &mut Vec<Paragraph>,
    boundaries: &[usize],
    (container, limited): (i32, bool),
    part: &str,
    w: &mut Vec<DocxWarning>,
) -> Result<Vec<usize>> {
    let synthetic: Vec<_> = pending.iter().map(|(index, _)| *index).collect();
    for (index, plan) in pending {
        let Some(RunContent::Table(table)) =
            paragraphs.get_mut(index).and_then(|p| p.runs.first_mut()).map(|r| &mut r.content)
        else {
            return Err(DocxError::invalid(part, &plan.at, "missing deferred table"));
        };
        plan.apply(table, container, limited, part, w)?;
    }
    Ok(move_anchors(paragraphs, &synthetic, boundaries))
}

// Only deferred plans identify generated holders. All widths, merges and heights
// are settled before their paragraph indices change. Budget counts remain conservative.
fn move_anchors(
    paragraphs: &mut Vec<Paragraph>,
    synthetic: &[usize],
    boundaries: &[usize],
) -> Vec<usize> {
    let mut removed = Vec::new();
    let mut output = Vec::with_capacity(paragraphs.len());
    let mut holders: Vec<(usize, Paragraph)> = Vec::new();
    for (index, mut paragraph) in std::mem::take(paragraphs).into_iter().enumerate() {
        if synthetic.binary_search(&index).is_ok() {
            holders.push((index, paragraph));
            continue;
        }
        if boundaries.binary_search(&index).is_ok() {
            output.extend(holders.drain(..).map(|(_, p)| p));
        } else if !holders.is_empty() {
            let mut runs = Vec::with_capacity(holders.len() + paragraph.runs.len());
            for (index, mut holder) in holders.drain(..) {
                removed.push(index);
                runs.push(holder.runs.remove(0));
            }
            runs.append(&mut paragraph.runs);
            paragraph.runs = runs;
        }
        output.push(paragraph);
    }
    output.extend(holders.into_iter().map(|(_, p)| p));
    *paragraphs = output;
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    // 이것을 실패시키는 것: 열을 따로 반올림해 나머지를 한 열에 몰거나 음수 열을 만듦, 합이 폭과 달라짐.
    #[test]
    fn scaled_columns_are_never_negative_and_fill_the_width() {
        for (columns, width, expected) in [
            (vec![1, 1], 1000, vec![500, 500]),
            (vec![1, 1, 1], 100, vec![33, 34, 33]),
            (vec![4000, 4000, 4000, 1], 5000, vec![1667, 1666, 1667, 0]),
            (vec![2000, 4000], 6000, vec![2000, 4000]),
        ] {
            assert_eq!(scale(&columns, width), Some(expected));
        }
        let columns: Vec<i32> = [vec![1000; 29], vec![1]].concat();
        let scaled = scale(&columns, 43200).unwrap();
        assert!(scaled.iter().all(|v| *v >= 0));
        assert_eq!(sum(&scaled), 43200);
        assert_eq!(scale(&[0, 0], 100), None);
    }
    // 이것을 실패시키는 것: 열의 첫 칸만 봄, 병합 폭을 열 수로 나눔, 넓은 병합을 먼저 처리,
    // 남은 폭의 나눗셈 나머지를 버림, 모자란 병합 폭을 넓히지 않음.
    #[test]
    fn cell_widths_settle_columns() {
        for (preferences, expected) in [
            (vec![(0, 1, 2000), (1, 1, 4000), (0, 1, 3000), (1, 1, 3000)], [3000, 4000, -1]),
            (vec![(0, 2, 4000), (0, 1, 1000)], [1000, 3000, -1]),
            (vec![(0, 3, 9000), (0, 2, 4000), (0, 1, 1000)], [1000, 3000, 5000]),
            (vec![(0, 3, 100)], [33, 33, 34]),
            (vec![(0, 1, 1000), (1, 1, 3000), (0, 2, 8001)], [2000, 6001, -1]),
            (vec![(0, 1, 1000), (0, 2, 500)], [1000, -1, -1]),
        ] {
            let columns: Vec<i32> =
                cell_columns(3, &preferences).iter().map(|v| v.unwrap_or(-1)).collect();
            assert_eq!(columns, expected, "{preferences:?}");
        }
    }
}
