//! Note expansion follows each container's labels in run order.
use super::{
    Control, MdError, MdResult, NoteDefinition, Paragraph, RunContent, MAX_EXPANDED_NOTE_BYTES,
    NOTE_STRUCTURE_COST,
};
use std::collections::{HashMap, HashSet};
use unicase::UniCase;

/// Strings and structure copied from one unexpanded definition.
pub(super) fn cost(paragraphs: &[Paragraph]) -> usize {
    paragraphs.iter().fold(0usize, |total, p| {
        p.runs.iter().fold(total.saturating_add(NOTE_STRUCTURE_COST), |total, run| {
            let content = match &run.content {
                RunContent::Text(s) => s.len(),
                RunContent::InlineText(s) => s.plain_text().len(),
                RunContent::Image(image) => image.path.len(),
                RunContent::Table(table) => table.rows.iter().flat_map(|r| &r.cells).fold(
                    NOTE_STRUCTURE_COST,
                    |total, cell| {
                        total
                            .saturating_add(NOTE_STRUCTURE_COST)
                            .saturating_add(cost(&cell.paragraphs))
                    },
                ),
                RunContent::Control(control) => match control.as_ref() {
                    Control::Hyperlink { text, url } => {
                        NOTE_STRUCTURE_COST.saturating_add(text.len()).saturating_add(url.len())
                    }
                    Control::Equation { script, .. } => {
                        NOTE_STRUCTURE_COST.saturating_add(script.len())
                    }
                    // Targets are charged when expanded, once per occurrence.
                    _ => NOTE_STRUCTURE_COST,
                },
                _ => NOTE_STRUCTURE_COST,
            };
            total.saturating_add(NOTE_STRUCTURE_COST).saturating_add(content)
        })
    })
}

fn charge(current: usize, extra: usize) -> MdResult<usize> {
    let next = current.saturating_add(extra);
    if next > MAX_EXPANDED_NOTE_BYTES {
        Err(MdError::NoteExpansionBudgetExceeded { budget: MAX_EXPANDED_NOTE_BYTES })
    } else {
        Ok(next)
    }
}

/// Numeric path pieces are rendered only when a detached block is reported.
#[derive(Clone, Copy)]
enum PathPart {
    Paragraph(usize),
    Cell { run: usize, row: usize, cell: usize },
    Note { run: usize, endnote: bool },
}

impl std::fmt::Display for PathPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Paragraph(p) => write!(f, "paragraphs[{p}]"),
            Self::Cell { run, row, cell } => {
                write!(f, ".runs[{run}].table.rows[{row}].cells[{cell}].")
            }
            Self::Note { run, endnote } => {
                let kind = if *endnote { "endnote" } else { "footnote" };
                write!(f, ".runs[{run}].control.{kind}.")
            }
        }
    }
}

pub(super) struct Resolver<'a> {
    definitions: &'a HashMap<UniCase<String>, NoteDefinition>,
    used: HashSet<&'a UniCase<String>>,
    path: Vec<&'a UniCase<String>>,
    expanded_bytes: usize,
    pub(super) detached: Vec<(usize, String, hwpforge_core::ParagraphListRef)>,
}
impl<'a> Resolver<'a> {
    pub(super) fn new(definitions: &'a HashMap<UniCase<String>, NoteDefinition>) -> Self {
        Self {
            definitions,
            used: HashSet::new(),
            path: Vec::new(),
            expanded_bytes: 0,
            detached: Vec::new(),
        }
    }
    pub(super) fn walk(
        &mut self,
        paragraphs: &mut [Paragraph],
        labels: &'a [UniCase<String>],
    ) -> MdResult<()> {
        self.walk_at(paragraphs, labels, &mut Vec::new(), None)
    }
    fn walk_at(
        &mut self,
        paragraphs: &mut [Paragraph],
        labels: &'a [UniCase<String>],
        prefix: &mut Vec<PathPart>,
        root: Option<usize>,
    ) -> MdResult<()> {
        let mut queue = labels.iter();
        self.walk_runs(paragraphs, &mut queue, prefix, root)?;
        if queue.next().is_some() {
            return Err(MdError::UnsupportedStructure {
                detail: "note resolve invariant broken: pending references left unfilled".into(),
            });
        }
        Ok(())
    }
    fn walk_runs(
        &mut self,
        paragraphs: &mut [Paragraph],
        queue: &mut std::slice::Iter<'a, UniCase<String>>,
        prefix: &mut Vec<PathPart>,
        root: Option<usize>,
    ) -> MdResult<()> {
        for (p, paragraph) in paragraphs.iter_mut().enumerate() {
            let nested = root.is_some();
            let root = root.unwrap_or(p);
            if nested {
                prefix.push(PathPart::Paragraph(p));
            }
            for (r, run) in paragraph.runs.iter_mut().enumerate() {
                match &mut run.content {
                    RunContent::Table(table) => {
                        for (row, data) in table.rows.iter_mut().enumerate() {
                            for (cell, data) in data.cells.iter_mut().enumerate() {
                                prefix.push(PathPart::Cell { run: r, row, cell });
                                self.walk_runs(&mut data.paragraphs, queue, prefix, Some(root))?;
                                prefix.pop();
                            }
                        }
                    }
                    RunContent::Control(control) => {
                        let endnote = matches!(control.as_ref(), Control::Endnote { .. });
                        if let Control::Footnote { paragraphs, .. }
                        | Control::Endnote { paragraphs, .. } = control.as_mut()
                        {
                            if paragraphs.is_empty() {
                                let canonical = queue.next().ok_or_else(|| MdError::UnsupportedStructure { detail: "note resolve invariant broken: more empty note controls than pending references".into() })?;
                                prefix.push(PathPart::Note { run: r, endnote });
                                self.fill(paragraphs, canonical, prefix, root)?;
                                prefix.pop();
                            }
                        }
                    }
                    _ => {}
                }
            }
            if nested {
                prefix.pop();
            }
        }
        Ok(())
    }
    fn fill(
        &mut self,
        target: &mut Vec<Paragraph>,
        canonical: &'a UniCase<String>,
        prefix: &mut Vec<PathPart>,
        root: usize,
    ) -> MdResult<()> {
        let def = self.definitions.get(canonical).ok_or_else(|| MdError::UnsupportedStructure {
            detail: format!("note reference '[^{}]' has no definition", canonical.as_ref()),
        })?;
        if self.path.contains(&canonical) {
            return Err(MdError::UnsupportedStructure {
                detail: format!("cyclic note reference '[^{}]'", canonical.as_ref()),
            });
        }
        if self.path.len() >= hwpforge_core::MAX_NESTING_DEPTH {
            return Err(MdError::UnsupportedStructure {
                detail: format!(
                    "note references nested deeper than {}",
                    hwpforge_core::MAX_NESTING_DEPTH
                ),
            });
        }
        self.expanded_bytes = charge(self.expanded_bytes, def.cost)?;
        *target = def.paragraphs.clone();
        self.used.insert(canonical);
        self.path.push(canonical);
        for &(index, list) in &def.detached {
            self.detached.push((
                root,
                format!(
                    "{}paragraphs[{index}]",
                    prefix.iter().map(ToString::to_string).collect::<String>()
                ),
                list,
            ));
        }
        self.walk_at(target, &def.pending_notes, prefix, Some(root))?;
        self.path.pop();
        Ok(())
    }
    pub(super) fn check_orphans(&self) -> MdResult<()> {
        if let Some((_, def)) =
            self.definitions.iter().find(|(label, _)| !self.used.contains(label))
        {
            return Err(MdError::OrphanNoteDefinition { label: def.label.clone() });
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use hwpforge_core::{Image, Run, Table, TableCell, TableRow};
    use hwpforge_foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};
    fn paragraph(runs: Vec<Run>) -> Paragraph {
        Paragraph::with_runs(runs, ParaShapeIndex::new(0))
    }
    fn text(s: &str) -> Run {
        Run::text(s, CharShapeIndex::new(0))
    }
    fn placeholder() -> Run {
        Run::control(Control::footnote(vec![]), CharShapeIndex::new(0))
    }
    fn definition(paragraphs: Vec<Paragraph>, labels: &[&str]) -> NoteDefinition {
        NoteDefinition {
            label: "note".into(),
            cost: cost(&paragraphs),
            paragraphs,
            pending_notes: labels.iter().map(|s| UniCase::new((*s).into())).collect(),
            detached: Vec::new(),
        }
    }
    // 이것을 실패시키는 것: URL·그림 경로·수식 글·표 칸 또는 Control 구조 비용 중 하나 제외하기.
    #[test]
    fn note_cost_counts_strings_and_structure() {
        let leaf = paragraph(vec![text("한")]);
        assert_eq!(cost(std::slice::from_ref(&leaf)), 131);
        let table =
            Table::new(vec![TableRow::new(vec![TableCell::new(vec![leaf], HwpUnit::ZERO)])]);
        let p = paragraph(vec![
            text("A"),
            Run::control(Control::hyperlink("B", "/u"), CharShapeIndex::new(0)),
            Run::control(Control::equation("x"), CharShapeIndex::new(0)),
            Run::image(
                Image::from_path("p.png", HwpUnit::ZERO, HwpUnit::ZERO),
                CharShapeIndex::new(0),
            ),
            Run::table(table, CharShapeIndex::new(0)),
            placeholder(),
            Run::control(Control::index_mark("not-read"), CharShapeIndex::new(0)),
        ]);
        // 64 paragraph + 7*64 runs + 1 + 67 + 65 + 5 + (64+64+131) + 64 + 64.
        assert_eq!(cost(&[p]), 1037);
    }
    // 이것을 실패시키는 것: 정의 복제를 예산 검사보다 먼저 하기.
    #[test]
    fn note_budget_is_checked_before_copying() {
        let key = UniCase::new("a".to_string());
        let definitions =
            HashMap::from([(key.clone(), definition(vec![paragraph(vec![text("A")])], &[]))]);
        let mut resolver = Resolver::new(&definitions);
        resolver.expanded_bytes = MAX_EXPANDED_NOTE_BYTES - 128;
        let mut target = Vec::new();
        assert_eq!(
            resolver.fill(&mut target, &key, &mut Vec::new(), 0).unwrap_err().code() as u32,
            6016
        );
        assert!(target.is_empty());
    }
    // 이것을 실패시키는 것: 참조 전개마다 누적 예산을 0으로 되돌리기, 자식을 두 번 차감하기.
    #[test]
    fn nested_note_content_is_charged_once_and_budget_is_shared() {
        let key = UniCase::new("a".to_string());
        let definitions = HashMap::from([
            (key.clone(), definition(vec![paragraph(vec![text("A"), placeholder()])], &["b"])),
            (UniCase::new("b".into()), definition(vec![paragraph(vec![text("B")])], &[])),
        ]);
        assert_eq!(definitions[&key].cost, 257);
        for (remaining, ok) in [(386, true), (385, false)] {
            let mut resolver = Resolver::new(&definitions);
            resolver.expanded_bytes = MAX_EXPANDED_NOTE_BYTES - remaining;
            let mut target = Vec::new();
            assert_eq!(resolver.fill(&mut target, &key, &mut Vec::new(), 0).is_ok(), ok);
            if ok {
                assert_eq!(resolver.expanded_bytes, 8_388_608);
                assert_eq!(
                    resolver.fill(&mut Vec::new(), &key, &mut Vec::new(), 0).unwrap_err().code()
                        as u32,
                    6016
                );
            }
        }
    }
    // 이것을 실패시키는 것: 전개 비용 덧셈을 wrapping_add로 바꾸기 또는 같은 상한을 거부하기.
    #[test]
    fn note_cost_overflow_exceeds_budget() {
        assert_eq!(charge(8_388_607, 1).unwrap(), 8_388_608);
        for (current, extra) in [(8_388_608, 1), (usize::MAX, 1), (1, usize::MAX)] {
            assert_eq!(charge(current, extra).unwrap_err().code() as u32, 6016);
        }
    }
    // 이것을 실패시키는 것: 컨테이너 참조 목록 소진 검사 또는 빈 자리 없는 목록 검사를 삭제하기.
    #[test]
    fn note_reference_lists_match_placeholders() {
        let definitions = HashMap::new();
        let mut resolver = Resolver::new(&definitions);
        let err = resolver.walk(&mut [paragraph(vec![placeholder()])], &[]).unwrap_err();
        assert!(
            matches!(err, MdError::UnsupportedStructure { ref detail } if detail == "note resolve invariant broken: more empty note controls than pending references")
        );
        let labels = [UniCase::new("a".into())];
        let err = resolver.walk(&mut [], &labels).unwrap_err();
        assert!(
            matches!(err, MdError::UnsupportedStructure { ref detail } if detail == "note resolve invariant broken: pending references left unfilled")
        );
    }
}
