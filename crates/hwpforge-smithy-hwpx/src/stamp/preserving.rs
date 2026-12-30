//! Original-coordinate field insertion with independently verified output.
use super::apply::{split_text_run, visit_stamp_paragraphs_mut, ApprovedField, TextApplyPlan};
use super::apply_cells::CellApplyPlan;
use super::{CellStampOutcome, StampAction, StampOutcome, StamperError};
use crate::cache_flow::{source_start, splice, verify_replacements};
use crate::decoder::source_map::SourceMap;
use crate::derived_values::{CheckedStampEdit, DerivedEdit, DerivedFacts, StampContext};
use crate::exchange::{PreservedTextSlot, TextLocator};
use crate::line_keep::Tag;
use crate::raw_package::{preview::PreviewRemoval, OutputChanges, RawPackage};
use crate::{EncodeWarning, HwpxDecoder, HwpxDocument};
use hwpforge_core::node_path::{CorePath, NodeKind};
use hwpforge_core::source_xml::XmlSource;
use hwpforge_core::table::grid::GridCoord;
use hwpforge_core::Run;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

#[cfg(test)]
thread_local! {
    pub(crate) static PRESERVING_APPLIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(crate) static REENCODE_APPLIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static SECTION_SPLICES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static BEFORE_SECTION_WRITE: std::cell::RefCell<Option<fn(&mut String)>> = const { std::cell::RefCell::new(None) };
    static BEFORE_PACKAGE_CHECK: std::cell::RefCell<Option<fn(&mut Vec<u8>)>> = const { std::cell::RefCell::new(None) };
}

pub(super) struct PreservingPlan {
    sections: Vec<SectionStampPlan>,
    preview: PreviewRemoval,
    text_outcome: StampOutcome,
    cell_outcome: CellStampOutcome,
}
struct SectionStampPlan {
    section: usize,
    part: String,
    original: String,
    replacements: Vec<(Range<usize>, String)>,
    targets: Vec<StampedTarget>,
    dropped_caches: Vec<Range<usize>>,
    cache_paths: Vec<String>,
    offsets: ReplacementOffsets,
    paragraph_paths: Vec<(usize, String)>,
}
struct StampedTarget {
    path: CorePath,
    cell: Option<(usize, GridCoord)>,
    outer: Range<usize>,
    original_run: Run,
    run_start: usize,
    replacement_index: usize,
    replacement_start: usize,
    expected_runs: Vec<Run>,
    fields: Vec<PlannedField>,
}
struct PlannedField {
    name: String,
    id: u64,
    span: Range<usize>,
    hint: String,
    display: String,
}
pub(super) enum PreserveDecision {
    Eligible(PreservingPlan),
    Ineligible(String),
}
pub(crate) struct StampSourceEdit {
    pub(crate) path: CorePath,
    pub(crate) outer: Range<usize>,
    pub(crate) span: Range<usize>,
    pub(crate) replacement: String,
    pub(crate) field_ids: Vec<u64>,
}
fn invariant(detail: impl Into<String>) -> StamperError {
    StamperError::Invariant { detail: detail.into() }
}
fn mismatch(stage: &str, detail: impl std::fmt::Display) -> StamperError {
    StamperError::DeltaMismatch { stage: stage.into(), detail: detail.to_string() }
}
fn contains(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}
fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}
fn outer(slot: &PreservedTextSlot) -> Range<usize> {
    match slot.locator {
        TextLocator::TextElement { element_start, element_end, .. } => element_start..element_end,
        TextLocator::EmptyRun { run_start, run_end } => run_start..run_end,
    }
}
type SlotIndex<'a> = HashMap<&'a str, Option<&'a PreservedTextSlot>>;
fn slot_index(map: &SourceMap) -> SlotIndex<'_> {
    let mut index = HashMap::new();
    for slot in map.text_slots() {
        crate::work::tick();
        index.entry(slot.path.as_str()).and_modify(|s| *s = None).or_insert(Some(slot));
    }
    index
}
fn check_indexed_target(
    decoded: &HwpxDocument,
    section: usize,
    part: &str,
    xml: &str,
    path: &str,
    original: &str,
    slots: &SlotIndex<'_>,
) -> Result<Option<PreservedTextSlot>, StamperError> {
    let Some(map) = decoded.source_map(section) else { return Ok(None) };
    crate::work::tick();
    let Some(slot) = slots.get(path) else { return Ok(None) };
    let slot = slot.ok_or_else(|| invariant("duplicate source slot"))?;
    let path = CorePath::new(section, path);
    let Some(node) = map.node(&path) else { return Ok(None) };
    let range = outer(slot);
    if node.kind() != NodeKind::Text
        || node.part() != part
        || slot.original_text != original
        || xml.get(range.clone()).is_none()
    {
        return Err(invariant(format!("source kind/part/text/range differs at {path:?}")));
    }
    if node.ranges() != [range.clone()] {
        return Err(invariant(format!("source contribution differs at {path:?}")));
    }
    let element =
        map.text_elements.get(&range.start).ok_or_else(|| invariant("missing recorded element"))?;
    if element.outer() != range {
        return Err(invariant("recorded element differs from locator"));
    }
    match slot.locator {
        TextLocator::TextElement { content_start, content_end, .. } => {
            if content_start.is_some() != content_end.is_some()
                || element.name() != "t"
                || element.inner() != content_start.zip(content_end).map(|(a, b)| a..b)
            {
                return Err(invariant("recorded text inner differs from locator"));
            }
        }
        TextLocator::EmptyRun { .. } => {
            if element.name() != "run" {
                return Err(invariant("empty slot is not a run"));
            }
        }
    }
    let run_path =
        path.relative().strip_suffix(".text").ok_or_else(|| invariant("not a text path"))?;
    let paragraph =
        run_path.rsplit_once(".runs[").ok_or_else(|| invariant("missing run parent"))?.0;
    for (relative, kind) in [(run_path, NodeKind::Run), (paragraph, NodeKind::Paragraph)] {
        let Some(parent) = map.node(&CorePath::new(section, relative)) else { return Ok(None) };
        if parent.kind() != kind
            || parent.part() != part
            || !parent.ranges().iter().any(|r| contains(r, &range))
        {
            return Err(invariant(format!("source parent differs at {path:?}")));
        }
    }
    Ok(Some(slot.clone()))
}

#[cfg(test)]
fn check_target(
    decoded: &HwpxDocument,
    section: usize,
    part: &str,
    xml: &str,
    path: &str,
    original: &str,
) -> Result<Option<PreservedTextSlot>, StamperError> {
    let slots = decoded.source_map(section).map(slot_index).unwrap_or_default();
    check_indexed_target(decoded, section, part, xml, path, original, &slots)
}
fn run_inventory(decoded: &HwpxDocument, wanted: &HashSet<CorePath>) -> HashMap<CorePath, Run> {
    let mut runs = HashMap::new();
    hwpforge_core::field_inventory::FieldInventory::visit_flows(
        decoded.document.sections(),
        |section, paragraphs, prefix| {
            for (p, paragraph) in paragraphs.iter().enumerate() {
                crate::work::tick();
                for (r, run) in paragraph.runs.iter().enumerate() {
                    crate::work::tick();
                    let path = CorePath::new(section, format!("{prefix}[{p}].runs[{r}].text"));
                    if wanted.contains(&path) {
                        runs.insert(path, run.clone());
                    }
                }
            }
        },
    );
    runs
}
fn address(target: &StampedTarget) -> String {
    match target.cell {
        Some((table, at)) => {
            format!("section={} table={table} row={} col={}", target.path.section(), at.row, at.col)
        }
        None => format!(
            "section={} path={:?} span={}..{}",
            target.path.section(),
            target.path.relative(),
            target.fields[0].span.start,
            target.fields[0].span.end
        ),
    }
}
fn ineligible(address: &str, reason: impl std::fmt::Display) -> PreserveDecision {
    PreserveDecision::Ineligible(format!("{address}: {:?}", reason.to_string()))
}

pub(super) fn plan(
    base: &[u8],
    decoded: &HwpxDocument,
    package: &RawPackage,
    text: &TextApplyPlan,
    cells: &CellApplyPlan,
) -> Result<PreserveDecision, StamperError> {
    let tables = crate::table_inventory::tables_in_document(&decoded.document);
    let cell_paths: Vec<_> = cells
        .edits
        .iter()
        .map(|edit| {
            crate::work::tick();
            let table = &tables[edit.table];
            CorePath::new(
                table.section,
                format!(
                    "{}.rows[{}].cells[{}].paragraphs[0].runs[0].text",
                    crate::table_inventory::core_path(table).relative(),
                    edit.row_idx,
                    edit.cell_idx
                ),
            )
        })
        .collect();
    let wanted = text
        .edits
        .iter()
        .map(|e| {
            crate::work::tick();
            CorePath::new(e.spec.section, &e.spec.path)
        })
        .chain(cell_paths.iter().cloned())
        .collect();
    let runs = run_inventory(decoded, &wanted);
    let slots: Vec<_> = decoded.source_maps.iter().map(slot_index).collect();
    let mut targets: BTreeMap<CorePath, StampedTarget> = BTreeMap::new();
    for edit in &text.edits {
        crate::work::tick();
        let spec = &edit.spec;
        let path = CorePath::new(spec.section, &spec.path);
        let StampAction::Field { name, hint } = &spec.action else { unreachable!() };
        let run = runs.get(&path).ok_or_else(|| invariant("missing preflight run"))?;
        let target = targets.entry(path.clone()).or_insert_with(|| StampedTarget {
            original_run: run.clone(),
            run_start: 0,
            replacement_index: 0,
            replacement_start: 0,
            path,
            cell: None,
            outer: 0..0,
            expected_runs: Vec::new(),
            fields: Vec::new(),
        });
        target.fields.push(PlannedField {
            name: name.clone(),
            id: 0,
            span: spec.span.clone(),
            hint: hint.clone().unwrap_or_else(|| spec.marker.clone()),
            display: spec.marker.clone(),
        });
    }
    for (edit, path) in cells.edits.iter().zip(cell_paths) {
        crate::work::tick();
        let run = runs.get(&path).ok_or_else(|| invariant("missing preflight run"))?.clone();
        let original = run.content.as_text().unwrap_or_default();
        let fields = vec![PlannedField {
            name: edit.name.clone(),
            id: 0,
            span: 0..original.len(),
            hint: edit.hint.clone(),
            display: crate::wire_xml::body_text_line_breaks(&edit.hint, true).into_owned(),
        }];
        targets.insert(
            path.clone(),
            StampedTarget {
                path,
                cell: Some((edit.table, edit.at)),
                outer: 0..0,
                original_run: run,
                run_start: 0,
                replacement_index: 0,
                replacement_start: 0,
                expected_runs: Vec::new(),
                fields,
            },
        );
    }
    let mut targets: Vec<_> = targets.into_values().collect();
    targets.sort_by_cached_key(|target| {
        crate::work::tick();
        let section = target.path.section();
        let start = decoded
            .source_map(section)
            .and_then(|map| {
                slots[section]
                    .get(target.path.relative())
                    .copied()
                    .flatten()
                    .map(|s| outer(s).start)
                    .or_else(|| {
                        let run = target.path.relative().strip_suffix(".text")?;
                        let parent = run.rsplit_once(".runs[")?.0;
                        map.node(&CorePath::new(section, parent))?.ranges().first().map(|r| r.start)
                    })
            })
            .unwrap_or(usize::MAX);
        (section, start)
    });
    let mut sections = BTreeMap::<usize, SectionStampPlan>::new();
    let mut seen_targets = HashSet::new();
    for mut target in targets {
        crate::work::tick();
        target.fields.sort_by_key(|f| f.span.start);
        let section = target.path.section();
        let part = package.section_path(section).map_err(|e| invariant(e.to_string()))?;
        let entry = match sections.entry(section) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => e.insert(SectionStampPlan {
                section,
                original: package.read_text_entry(&part).map_err(|e| invariant(e.to_string()))?,
                part,
                replacements: Vec::new(),
                targets: Vec::new(),
                dropped_caches: Vec::new(),
                cache_paths: Vec::new(),
                offsets: ReplacementOffsets::default(),
                paragraph_paths: Vec::new(),
            }),
        };
        let Some(section_slots) = slots.get(section) else {
            return Ok(ineligible(&address(&target), "missing original source map"));
        };
        let Some(slot) = check_indexed_target(
            decoded,
            section,
            &entry.part,
            &entry.original,
            target.path.relative(),
            target.original_run.content.as_text().unwrap_or_default(),
            section_slots,
        )?
        else {
            return Ok(ineligible(&address(&target), "missing original text location"));
        };
        target.outer = outer(&slot);
        if !seen_targets.insert((section, target.outer.start, target.outer.end)) {
            return Err(invariant(format!("ambiguous source target at {:?}", target.path)));
        }
        entry.targets.push(target);
    }
    for entry in sections.values_mut() {
        entry.targets.sort_by_key(|t| (t.outer.start, t.fields[0].span.start));
        let map = &decoded.source_maps[entry.section];
        if let Err(error) = crate::patch::preservation_from_map(
            &entry.original,
            &entry.part,
            &decoded.document.sections()[entry.section],
            map,
            entry.section,
            None,
        ) {
            return Ok(ineligible(&format!("part={:?}", entry.part), error));
        }
    }
    match crate::patch::needs_header_reencoding(decoded) {
        Ok(false) => {}
        other => {
            return Ok(ineligible("document", format!("header reencoding required: {other:?}")))
        }
    }
    if let Err(error) = crate::paragraph_measure::validate_measure_output(&decoded.style_store) {
        return Ok(ineligible("document", error));
    }
    if let Err(error) = crate::preserved_loss::check_candidates(base, package, decoded) {
        return Ok(ineligible("document", error));
    }
    let preview = match PreviewRemoval::plan(package) {
        Ok(p) => p,
        Err(e) => return Ok(ineligible("document", e)),
    };
    let facts = match DerivedFacts::collect(package, decoded) {
        Ok(f) => f,
        Err(e) => return Ok(ineligible("document", e)),
    };
    let ids = match facts.stamp_ids() {
        Ok(ids) => ids,
        Err(e) => return Ok(ineligible("document", e)),
    };
    let _ids = crate::encoder::object_ids::IdScope::enter(ids);
    let mut edits = BTreeMap::<usize, Vec<CheckedStampEdit>>::new();
    for entry in sections.values_mut() {
        let map = &decoded.source_maps[entry.section];
        let context = match facts.stamp_context(entry.section) {
            Ok(context) => context,
            Err(e) => return Ok(ineligible(&format!("part={:?}", entry.part), e)),
        };
        let source = context.source();
        for target in &mut entry.targets {
            for field in &mut target.fields {
                crate::work::tick();
                field.id = crate::encoder::object_ids::next_id();
            }
            let result = replacement(target, &entry.original, &context);
            let edit = match result {
                Ok(edit) => edit,
                Err(e) => return Ok(ineligible(&address(target), e)),
            };
            let checked = match facts.check_stamp_source(&context, &edit) {
                Ok(checked) => checked,
                Err(e) => return Ok(ineligible(&address(target), e)),
            };
            target.replacement_start = edit.span.start;
            entry.replacements.push((edit.span, edit.replacement));
            edits.entry(entry.section).or_default().push(checked);
        }
        let changed: HashSet<_> = entry
            .targets
            .iter()
            .filter_map(|t| {
                crate::work::tick();
                map.cache_flow.paragraph_at(t.outer.start)
            })
            .collect();
        entry.dropped_caches = map
            .cache_flow
            .caches_to_drop_for_text_edits(changed, &vec![false; map.cache_flow.paragraph_count()]);
        entry.dropped_caches.sort_by_key(|r| r.start);
        entry.dropped_caches.dedup();
        let dropped: HashSet<_> = entry
            .dropped_caches
            .iter()
            .map(|r| {
                crate::work::tick();
                (r.start, r.end)
            })
            .collect();
        let uncleared: HashSet<_> = source
            .elements()
            .iter()
            .filter_map(|e| {
                crate::work::tick();
                (e.name() == "linesegarray" && !dropped.contains(&(e.outer().start, e.outer().end)))
                    .then_some(e.parent())
            })
            .collect();
        for target in &entry.targets {
            crate::work::tick();
            let id = context.element_at(target.outer.start).expect("checked target source");
            let element = &source.elements()[id];
            let run = if element.name() == "run" { id } else { element.parent() };
            if uncleared.contains(&source.elements()[run].parent()) {
                return Ok(ineligible(
                    &address(target),
                    "selected paragraph cache is not invalidated",
                ));
            }
        }
        let mut paragraph_paths = HashMap::new();
        for node in map.nodes().filter(|n| n.kind() == NodeKind::Paragraph) {
            crate::work::tick();
            for range in node.ranges() {
                crate::work::tick();
                paragraph_paths.insert(range.start, (range, node.path().relative()));
            }
        }
        // Cache ranges and target ranges are disjoint and in source order.
        entry.replacements.sort_by_key(|(r, _)| r.start);
        for cache in &entry.dropped_caches {
            crate::work::tick();
            let before = entry.replacements.partition_point(|(r, _)| r.start < cache.end);
            if before > 0 && overlaps(&entry.replacements[before - 1].0, cache) {
                return Ok(ineligible(&format!("part={:?}", entry.part), "cache overlaps target"));
            }
        }
        for cache in &entry.dropped_caches {
            crate::work::tick();
            let id = context.element_at(cache.start).map_err(|e| invariant(e.to_string()))?;
            let paragraph = &source.elements()[source.elements()[id].parent()];
            let Some((_, path)) = paragraph_paths
                .get(&paragraph.outer().start)
                .filter(|(range, _)| contains(range, cache))
            else {
                return Ok(ineligible(
                    &format!("part={:?}", entry.part),
                    "missing cache paragraph source",
                ));
            };
            entry.cache_paths.push((*path).to_owned());
            entry.replacements.push((cache.clone(), String::new()));
        }
        entry.cache_paths.sort();
        entry.cache_paths.dedup();
        entry.replacements.sort_by_key(|(r, _)| r.start);
        entry.offsets = ReplacementOffsets::new(&entry.replacements);
        for target in &mut entry.targets {
            crate::work::tick();
            target.replacement_index =
                entry.replacements.partition_point(|(r, _)| r.start < target.replacement_start);
        }
        let mut before = 0;
        for element in source.elements().iter().skip(1) {
            crate::work::tick();
            let Some((_, path)) =
                paragraph_paths.get(&element.outer().start).filter(|_| element.name() == "p")
            else {
                continue;
            };
            let start = element.outer().start;
            while entry.replacements.get(before).is_some_and(|(r, _)| r.end <= start) {
                crate::work::tick();
                before += 1;
            }
            let output_start = (start as isize + entry.offsets.deltas[before]) as usize;
            entry.paragraph_paths.push((output_start, (*path).to_owned()));
        }
    }
    let derived: Vec<_> =
        edits.iter().map(|(&section, edits)| DerivedEdit::Stamp { section, edits }).collect();
    let effects = match facts.effects(&derived) {
        Ok(e) => e,
        Err(e) => return Ok(ineligible("document", e)),
    };
    if let Err(e) = crate::preserved_loss::check_locations(decoded, &effects)
        .and_then(|()| effects.check_derived_values())
    {
        return Ok(ineligible("document", e));
    }
    let (text_outcome, cell_outcome) = consumed_outcomes(text, cells, sections.values())?;
    Ok(PreserveDecision::Eligible(PreservingPlan {
        sections: sections.into_values().collect(),
        preview,
        text_outcome,
        cell_outcome,
    }))
}

fn consumed_outcomes<'a>(
    text: &TextApplyPlan,
    cells: &CellApplyPlan,
    sections: impl Iterator<Item = &'a SectionStampPlan>,
) -> Result<(StampOutcome, CellStampOutcome), StamperError> {
    let mut consumed_text = HashSet::new();
    let cell_edits: HashMap<_, _> = cells
        .edits
        .iter()
        .map(|e| {
            crate::work::tick();
            ((e.table, e.at), e)
        })
        .collect();
    let mut stamped_cells = Vec::new();
    for section in sections {
        for target in &section.targets {
            crate::work::tick();
            if let Some(key) = target.cell {
                let edit =
                    cell_edits.get(&key).ok_or_else(|| invariant("missing preflight cell"))?;
                stamped_cells.push(super::CellStampedField {
                    name: edit.name.clone(),
                    table: edit.table,
                    at: edit.at,
                    label: edit.label.clone(),
                    hint: edit.hint.clone(),
                    original_text: target.original_run.content.as_text().unwrap_or_default().into(),
                });
            } else {
                #[cfg(test)]
                if super::apply::SKIP_APPROVED_TARGET.replace(false) {
                    continue;
                }
                for field in &target.fields {
                    crate::work::tick();
                    consumed_text.insert((target.path.clone(), field.span.start, field.span.end));
                }
            }
        }
    }
    let mut stamped = Vec::new();
    for edit in &text.edits {
        crate::work::tick();
        let spec = &edit.spec;
        if !consumed_text.remove(&(
            CorePath::new(spec.section, &spec.path),
            spec.span.start,
            spec.span.end,
        )) {
            return Err(super::StampError::UnknownSpec {
                section: spec.section,
                path: spec.path.clone(),
                span: spec.span.clone(),
            }
            .into());
        }
        let StampAction::Field { name, .. } = &spec.action else { unreachable!() };
        stamped.push(super::StampedField {
            name: name.clone(),
            section: spec.section,
            path: spec.path.clone(),
            span: spec.span.clone(),
            marker: spec.marker.clone(),
            pattern: edit.pattern,
        });
    }
    if !consumed_text.is_empty() {
        return Err(invariant("unexpected consumed text target"));
    }
    stamped_cells.sort_by_key(|s| (s.table, s.at.row, s.at.col));
    #[cfg(test)]
    if super::apply_cells::CHANGE_CONSUMED_ADDRESS.replace(false) {
        stamped_cells[0].at.col += 1;
    }
    let cell_outcome = CellStampOutcome {
        stamped: stamped_cells,
        ignored: cells.ignored,
        skipped_guarded: cells.skipped_guarded.clone(),
    };
    super::stamper::check_cell_outcome(cells, &cell_outcome)?;
    Ok((
        StampOutcome {
            stamped,
            ignored: text.ignored,
            skipped_guarded: text.skipped_guarded.clone(),
        },
        cell_outcome,
    ))
}

fn replacement(
    target: &mut StampedTarget,
    xml: &str,
    context: &StampContext<'_, '_>,
) -> Result<StampSourceEdit, String> {
    crate::work::tick();
    let source = context.source();
    let id = context.element_at(target.outer.start).map_err(|e| e.to_string())?;
    let element = &source.elements()[id];
    if element.outer() != target.outer {
        return Err("missing source element".into());
    }
    let run_id = if element.name() == "run" { id } else { element.parent() };
    let run = &source.elements()[run_id];
    if run.name() != "run" {
        return Err("target parent is not run".into());
    }
    target.run_start = run.outer().start;
    let prefix = run.qualified_name().split_once(':').map_or("", |(p, _)| p);
    if context.bindings()[run_id].get(prefix).map(AsRef::as_ref)
        != Some(crate::wire_xml::PARAGRAPH_NS)
    {
        return Err("unbound paragraph prefix at parent".into());
    }
    let mut replacement = String::new();
    let span;
    if element.name() == "t" {
        // The run's prefix says nothing about the text element: it may use another
        // alias of the paragraph namespace, a foreign one or none at all.
        let own = element.qualified_name().split_once(':').map_or("", |(p, _)| p);
        if context.bindings()[id].get(own).map(AsRef::as_ref) != Some(crate::wire_xml::PARAGRAPH_NS)
        {
            return Err("text element outside the paragraph namespace".into());
        }
        if source_start(xml, element).ok_or("invalid t opening")?.attributes().next().is_some() {
            return Err("attribute on t".into());
        }
        let inner = element.inner().map(|r| &xml[r]).unwrap_or_default();
        let boundaries =
            crate::inline_text::inline_text_boundaries(element.qualified_name(), inner)?;
        if boundaries.text != target.original_run.content.as_text().unwrap_or_default() {
            return Err("projected text differs from source slot".into());
        }
        if target.cell.is_some() {
            let field = &target.fields[0];
            let display =
                crate::inline_text::build_text_element_xml_with_prefix(&field.display, prefix);
            replacement = crate::encoder::section::build_clickhere_payload_xml(
                &field.hint,
                "",
                &field.name,
                field.id,
                &display,
                prefix,
            );
            target.expected_runs = vec![field_run(field, target.original_run.char_shape_id)];
        } else {
            let raw_at = |at| {
                crate::work::tick();
                boundaries
                    .boundaries
                    .binary_search_by_key(&at, |(plain, _)| *plain)
                    .ok()
                    .map(|i| boundaries.boundaries[i].1)
                    .ok_or("unmapped character boundary")
            };
            let wrap = |text: &str| {
                format!("<{}>{text}</{}>", element.qualified_name(), element.qualified_name())
            };
            let mut cursor = 0;
            let mut fragments = String::new();
            for field in &target.fields {
                crate::work::tick();
                let start = raw_at(field.span.start)?;
                let end = raw_at(field.span.end)?;
                if start > cursor {
                    replacement.push_str(&wrap(&inner[cursor..start]));
                    fragments.push_str(&inner[cursor..start]);
                }
                let display = wrap(&inner[start..end]);
                replacement.push_str(&crate::encoder::section::build_clickhere_payload_xml(
                    &field.hint,
                    "",
                    &field.name,
                    field.id,
                    &display,
                    prefix,
                ));
                fragments.push_str(&inner[start..end]);
                cursor = end;
            }
            if cursor < inner.len() {
                replacement.push_str(&wrap(&inner[cursor..]));
            }
            fragments.push_str(&inner[cursor..]);
            if fragments != inner {
                return Err("raw text fragments differ".into());
            }
            let approved: Vec<_> = target
                .fields
                .iter()
                .enumerate()
                .map(|(order, f)| ApprovedField {
                    span: f.span.clone(),
                    marker: f.display.clone(),
                    name: f.name.clone(),
                    hint: Some(f.hint.clone()),
                    order,
                })
                .collect();
            target.expected_runs =
                split_text_run(&target.original_run, &approved).map_err(|e| e.to_string())?;
        }
        span = target.outer.clone();
    } else {
        if target.cell.is_none() {
            return Err("prose needs a text element".into());
        }
        let f = &target.fields[0];
        let display = crate::inline_text::build_text_element_xml_with_prefix(&f.display, prefix);
        let payload = crate::encoder::section::build_clickhere_payload_xml(
            &f.hint, "", &f.name, f.id, &display, prefix,
        );
        if let Some(inner) = element.inner() {
            span = inner.end..inner.end;
            replacement = payload;
        } else {
            let original = &xml[target.outer.clone()];
            let opening = original.strip_suffix("/>").ok_or("invalid empty run")?;
            replacement = format!("{opening}>{payload}</{}>", element.qualified_name());
            span = target.outer.clone();
        }
        target.expected_runs = vec![field_run(f, target.original_run.char_shape_id)];
    }
    Ok(StampSourceEdit {
        path: target.path.clone(),
        outer: target.outer.clone(),
        span,
        replacement,
        field_ids: target.fields.iter().map(|f| f.id).collect(),
    })
}
fn field_run(f: &PlannedField, shape: hwpforge_foundation::CharShapeIndex) -> Run {
    Run::control(
        hwpforge_core::Control::Field {
            field_type: hwpforge_foundation::FieldType::ClickHere,
            hint_text: Some(f.hint.clone()),
            help_text: None,
            name: Some(f.name.clone()),
            display_text: f.display.clone(),
        },
        shape,
    )
}

#[derive(Debug)]
pub(super) struct PreservedStamp {
    pub(super) bytes: Vec<u8>,
    pub(super) text: StampOutcome,
    pub(super) cells: CellStampOutcome,
    pub(super) warnings: Vec<EncodeWarning>,
    pub(super) fields: Vec<crate::fill::FieldInfo>,
}
pub(super) fn apply(
    base: &[u8],
    decoded: &HwpxDocument,
    package: RawPackage,
    plan: PreservingPlan,
) -> Result<PreservedStamp, StamperError> {
    apply_capped(
        base,
        decoded,
        package,
        plan,
        hwpforge_core::zip_package::MAX_ENTRY_SIZE,
        hwpforge_core::zip_package::MAX_TOTAL_SIZE,
    )
}

fn apply_capped(
    base: &[u8],
    decoded: &HwpxDocument,
    mut package: RawPackage,
    plan: PreservingPlan,
    max_entry: u64,
    max_total: u64,
) -> Result<PreservedStamp, StamperError> {
    #[cfg(test)]
    PRESERVING_APPLIES.with(|n| n.set(n.get() + 1));
    let original_package = package.clone();
    let mut changes = OutputChanges::default();
    for section in &plan.sections {
        if section.replacements.iter().any(|(r, _)| r.end > section.original.len()) {
            return Err(mismatch("source_bytes", "replacement exceeds source"));
        }
        #[cfg(test)]
        SECTION_SPLICES.with(|n| n.set(n.get() + 1));
        let mut xml = splice(&section.original, section.replacements.clone())
            .map_err(|e| mismatch("source_bytes", e))?;
        #[cfg(test)]
        BEFORE_SECTION_WRITE.with(|hook| {
            if let Some(f) = hook.borrow_mut().take() {
                f(&mut xml);
            }
        });
        package.replace_text_entry(&section.part, std::mem::take(&mut xml));
        changes.rewritten.push(section.part.clone());
    }
    plan.preview.apply(&mut package, &mut changes).map_err(|e| mismatch("package", e))?;
    let bytes = package.write().map_err(|e| mismatch("package", e))?;
    #[cfg(test)]
    let bytes = {
        let mut bytes = bytes;
        BEFORE_PACKAGE_CHECK.with(|hook| {
            if let Some(f) = hook.borrow_mut().take() {
                f(&mut bytes);
            }
        });
        bytes
    };
    let output = RawPackage::read_with_limits(&bytes, max_entry, max_total)
        .map_err(|e| mismatch("package", e))?;
    verify_fields(&plan, &output)?;
    let reread = HwpxDecoder::decode(&bytes).map_err(|e| mismatch("reverse_delta", e))?;
    verify_reverse(decoded, &reread, &plan)?;
    for section in &plan.sections {
        let xml = output.read_text_entry(&section.part).map_err(|e| mismatch("source_bytes", e))?;
        verify_replacements(&section.original, &xml, section.replacements.clone())
            .map_err(|e| mismatch("source_bytes", e))?;
    }
    original_package
        .verify_output_with(base, &bytes, &changes)
        .map_err(|e| mismatch("package", e.detail))?;
    let warnings = plan
        .preview
        .verify_final(&bytes)
        .map_err(|e| mismatch("package", e))?
        .into_iter()
        .collect();
    let fields = verify_fill_locations(&reread, &output, &plan)?;
    Ok(PreservedStamp {
        bytes,
        text: plan.text_outcome,
        cells: plan.cell_outcome,
        warnings,
        fields,
    })
}

#[derive(Default)]
struct ReplacementOffsets {
    ends: Vec<usize>,
    deltas: Vec<isize>,
}
impl ReplacementOffsets {
    fn new(replacements: &[(Range<usize>, String)]) -> Self {
        let mut result = Self { ends: Vec::with_capacity(replacements.len()), deltas: vec![0] };
        for (range, xml) in replacements {
            crate::work::tick();
            result.ends.push(range.end);
            result
                .deltas
                .push(result.deltas.last().unwrap() + xml.len() as isize - range.len() as isize);
        }
        result
    }
    fn shifted(&self, position: usize) -> usize {
        crate::work::tick();
        (position as isize + self.deltas[self.ends.partition_point(|&end| end <= position)])
            as usize
    }
}
fn output_range(target: &StampedTarget, section: &SectionStampPlan) -> Range<usize> {
    crate::work::tick();
    let i = target.replacement_index;
    let (range, xml) = &section.replacements[i];
    let start = (range.start as isize + section.offsets.deltas[i]) as usize;
    start..start + xml.len()
}
fn verify_fields(plan: &PreservingPlan, output: &RawPackage) -> Result<(), StamperError> {
    let field_id = crate::encoder::wire_rules::CLICK_HERE_FIELD_ID.to_string();
    let mut definitions = HashMap::<String, usize>::new();
    let mut ends = HashMap::<String, usize>::new();
    let mut parts = HashMap::new();
    let edited: HashSet<_> = plan.sections.iter().map(|s| s.part.as_str()).collect();
    for part in output.entry_paths().filter(|p| p.ends_with(".xml") || p.ends_with(".hpf")) {
        let xml = output.read_text_entry(part).map_err(|e| mismatch("field_wire", e))?;
        let (_, source) = XmlSource::read(&xml).map_err(|e| mismatch("field_wire", e))?;
        for e in source.elements().iter().skip(1) {
            crate::work::tick();
            let tag = source_start(&xml, e)
                .ok_or_else(|| mismatch("field_wire", "invalid output opening"))?;
            for a in tag.attributes() {
                crate::work::tick();
                let a = a.map_err(|e| mismatch("field_wire", e))?;
                let value = a
                    .normalized_value(quick_xml::XmlVersion::Explicit1_0)
                    .map_err(|e| mismatch("field_wire", e))?
                    .into_owned();
                if a.key.as_ref() == "id" {
                    *definitions.entry(value.clone()).or_default() += 1;
                }
                if e.name() == "fieldEnd" && a.key.as_ref() == "beginIDRef" {
                    *ends.entry(value).or_default() += 1;
                }
            }
        }
        if edited.contains(part) {
            parts.insert(part.to_owned(), (xml, source));
        }
    }
    for section in &plan.sections {
        let (xml, source) = &parts[&section.part];
        let scopes = crate::derived_values::stamp_bindings(xml, source)
            .map_err(|e| mismatch("field_wire", e))?;
        for target in &section.targets {
            crate::work::tick();
            let run_start = section.offsets.shifted(target.run_start);
            let range = output_range(target, section);
            let elements = source.elements();
            let first = elements[1..].partition_point(|e| e.outer().start < range.start) + 1;
            let last = elements[1..].partition_point(|e| e.outer().start < range.end) + 1;
            let inside = || {
                elements[first..last]
                    .iter()
                    .enumerate()
                    .map(|(i, e)| (first + i, e))
                    .filter(|(_, e)| contains(&range, &e.outer()))
            };
            for (id, e) in inside() {
                crate::work::tick();
                let prefix = e.qualified_name().split_once(':').map_or("", |(p, _)| p);
                if scopes[id].get(prefix).map(AsRef::as_ref) != Some(crate::wire_xml::PARAGRAPH_NS)
                {
                    return Err(mismatch("field_wire", "inserted element has wrong namespace"));
                }
            }
            let mut end_elements = HashMap::new();
            let mut begins = Vec::new();
            for (id, e) in inside() {
                crate::work::tick();
                if e.name() == "fieldBegin" {
                    begins.push((id, e));
                }
                if e.name() == "fieldEnd" {
                    if let Some(tag) = Tag::opening(&xml[e.outer().start..], &scopes[e.parent()]) {
                        if let Some(reference) = tag.attrs.get("beginIDRef") {
                            end_elements.entry(reference.clone()).or_insert((id, e));
                        }
                    }
                }
            }
            if begins.len() != target.fields.len() {
                return Err(mismatch("field_wire", "field count at target differs"));
            }
            for ((id, e), field) in begins.into_iter().zip(&target.fields) {
                let bid = field.id.to_string();
                if definitions.get(&bid) != Some(&1) || ends.get(&bid) != Some(&1) {
                    return Err(mismatch("field_wire", "new field id is not unique"));
                }
                let tag = Tag::read_in(&xml[e.outer()], &scopes[e.parent()])
                    .ok_or_else(|| mismatch("field_wire", "invalid field"))?;
                for (key, value) in [
                    ("id", bid.as_str()),
                    ("name", field.name.as_str()),
                    ("type", "CLICK_HERE"),
                    ("editable", "1"),
                    ("dirty", "0"),
                    ("zorder", "-1"),
                    ("fieldid", field_id.as_str()),
                ] {
                    if tag.attrs.get(key).map(String::as_str) != Some(value) {
                        return Err(mismatch(
                            "field_wire",
                            format!("{key} differs at {:?}", target.path),
                        ));
                    }
                }
                if source.elements()[e.parent()].name() != "ctrl"
                    || source.elements()[source.elements()[e.parent()].parent()].name() != "run"
                {
                    return Err(mismatch("field_wire", "field has wrong owner or namespace"));
                }
                if source.elements()[source.elements()[e.parent()].parent()].outer().start
                    != run_start
                {
                    return Err(mismatch("field_wire", "field moved from original run"));
                }
                let matching_end = end_elements.get(&bid).copied();
                let (end_id, end) = matching_end
                    .ok_or_else(|| mismatch("field_wire", "missing field end at target"))?;
                if e.outer().end > end.outer().start
                    || source.elements()[end.parent()].name() != "ctrl"
                    || source.elements()[end.parent()].parent()
                        != source.elements()[e.parent()].parent()
                {
                    return Err(mismatch(
                        "field_wire",
                        "field boundary order or run owner differs",
                    ));
                }
                let end_tag = Tag::opening(
                    &xml[end.outer().start..],
                    &scopes[source.elements()[end_id].parent()],
                )
                .ok_or_else(|| mismatch("field_wire", "invalid end"))?;
                if end_tag.attrs.get("fieldid") != Some(&field_id) {
                    return Err(mismatch("field_wire", "field end differs"));
                }
                let params: Vec<_> = source.elements()[id]
                    .children()
                    .iter()
                    .map(|&i| &source.elements()[i])
                    .filter(|e| e.name() == "parameters")
                    .collect();
                let [params] = params.as_slice() else {
                    return Err(mismatch("field_wire", "missing parameters"));
                };
                let ptag = Tag::opening(&xml[params.outer().start..], &scopes[id])
                    .ok_or_else(|| mismatch("field_wire", "invalid parameters"))?;
                if ptag.attrs.get("cnt").map(String::as_str) != Some("3")
                    || params.children().len() != 3
                {
                    return Err(mismatch("field_wire", "parameter count differs"));
                }
                let mut values = HashMap::new();
                for &child in params.children() {
                    crate::work::tick();
                    let e = &source.elements()[child];
                    let tag = Tag::opening(&xml[e.outer().start..], &scopes[child])
                        .ok_or_else(|| mismatch("field_wire", "invalid parameter"))?;
                    let name = tag
                        .attrs
                        .get("name")
                        .ok_or_else(|| mismatch("field_wire", "missing parameter name"))?;
                    let expected_kind = if name == "Prop" { "integerParam" } else { "stringParam" };
                    if e.name() != expected_kind {
                        return Err(mismatch("field_wire", "parameter kind differs"));
                    }
                    values.insert(
                        name.clone(),
                        xml_value(e.inner().map(|r| &xml[r]).unwrap_or_default())?,
                    );
                }
                if values.get("Prop").map(String::as_str) != Some("9")
                    || values.get("Direction") != Some(&field.hint)
                {
                    return Err(mismatch("field_wire", "Prop or Direction differs"));
                }
                verify_command(
                    values
                        .get("Command")
                        .ok_or_else(|| mismatch("field_wire", "missing command"))?,
                    &field.hint,
                )?;
            }
        }
    }
    Ok(())
}
fn xml_value(inner: &str) -> Result<String, StamperError> {
    use quick_xml::{events::Event, Reader};
    let (feff, inner) = crate::wire_xml::split_leading_feff(inner);
    let mut reader = Reader::from_str(inner);
    let mut value = feff.to_owned();
    loop {
        match reader.read_event() {
            Ok(Event::Text(t)) => value.push_str(&t.xml10_content()),
            Ok(Event::GeneralRef(r)) => value.push_str(
                &crate::wire_xml::resolve_general_ref(&r).map_err(|e| mismatch("field_wire", e))?,
            ),
            Ok(Event::Eof) => return Ok(value),
            _ => return Err(mismatch("field_wire", "invalid parameter content")),
        }
    }
}
fn verify_command(command: &str, hint: &str) -> Result<(), StamperError> {
    let parse = || -> Option<()> {
        let (length, rest) = command.strip_prefix("Clickhere:set:")?.split_once(':')?;
        if length.parse::<usize>().ok()? != rest.encode_utf16().count().checked_sub(1)? {
            return None;
        }
        let (length, rest) = rest.strip_prefix("Direction:wstring:")?.split_once(':')?;
        if length.parse::<usize>().ok()? != hint.encode_utf16().count() {
            return None;
        }
        let rest = rest.strip_prefix(hint)?.strip_prefix(" HelpState:wstring:")?;
        let (length, help) = rest.split_once(':')?;
        if length.parse::<usize>().ok()? != 0 || help != "  " {
            return None;
        }
        Some(())
    };
    parse().ok_or_else(|| mismatch("field_wire", "invalid Command length or grammar"))
}

fn verify_reverse(
    decoded: &HwpxDocument,
    output: &HwpxDocument,
    plan: &PreservingPlan,
) -> Result<(), StamperError> {
    let output_nodes: Vec<HashMap<_, _>> = output
        .source_maps
        .iter()
        .map(|map| {
            map.nodes()
                .map(|node| {
                    crate::work::tick();
                    (node.path().clone(), node)
                })
                .collect()
        })
        .collect();
    let mut original = decoded.document.clone();
    let mut reverted = output.document.clone();
    let mut remaining: HashMap<CorePath, Vec<_>> = HashMap::new();
    for section in &plan.sections {
        for target in &section.targets {
            crate::work::tick();
            let parent = target.path.relative().rsplit_once(".runs[").unwrap().0;
            remaining
                .entry(CorePath::new(section.section, parent))
                .or_default()
                .push((section, target));
        }
    }
    let paragraph_paths: HashMap<_, _> = plan
        .sections
        .iter()
        .flat_map(|s| {
            s.paragraph_paths.iter().map(move |(start, path)| {
                crate::work::tick();
                ((s.section, *start), path)
            })
        })
        .collect();
    let mut failure = None;
    // The visitor descends before restoring hosts; original run indices remain valid.
    visit_stamp_paragraphs_mut(&mut reverted, &mut |section, path, p| {
        crate::work::tick();
        let source_start = output_nodes[section]
            .get(&CorePath::new(section, path))
            .and_then(|n| n.ranges().first())
            .map(|r| r.start);
        let original_path = source_start.and_then(|start| paragraph_paths.get(&(section, start)));
        let Some(original_path) = original_path else { return };
        let Some(mut targets) = remaining.remove(&CorePath::new(section, original_path.as_str()))
        else {
            return;
        };
        targets.sort_by_key(|(_, t)| t.outer.start);
        let mut restorations = Vec::with_capacity(targets.len());
        let map = &output_nodes[section];
        let mut output_runs = Vec::new();
        for r in 0..p.runs.len() {
            crate::work::tick();
            if let Some(run) = map.get(&CorePath::new(section, format!("{path}.runs[{r}]"))) {
                for span in run.ranges() {
                    crate::work::tick();
                    output_runs.push((span.clone(), r));
                }
            }
        }
        for (s, t) in targets {
            crate::work::tick();
            let range = output_range(t, s);
            let at = output_runs.partition_point(|(span, _)| span.start < range.start);
            let start =
                output_runs.get(at).filter(|(span, _)| contains(&range, span)).map(|(_, r)| *r);
            let Some(start) = start else {
                failure = Some("missing output target source");
                continue;
            };
            let end = start + t.expected_runs.len();
            if p.runs.get(start..end) != Some(t.expected_runs.as_slice()) {
                failure = Some("output run fragments differ");
                continue;
            }
            restorations.push((start, end, t.original_run.clone()));
        }
        let mut restored = Vec::with_capacity(p.runs.len());
        let mut cursor = 0;
        let mut runs = std::mem::take(&mut p.runs).into_iter();
        for (start, end, run) in restorations {
            crate::work::tick();
            if start < cursor {
                failure = Some("overlapping output targets");
                break;
            }
            restored.extend(runs.by_ref().take(start - cursor).inspect(|_| crate::work::tick()));
            for _ in runs.by_ref().take(end - start) {
                crate::work::tick();
            }
            restored.push(run);
            cursor = end;
        }
        restored.extend(runs.inspect(|_| crate::work::tick()));
        p.runs = restored;
    });
    if failure.is_some() || !remaining.is_empty() {
        return Err(mismatch("reverse_delta", failure.unwrap_or("unvisited target")));
    }
    let caches: HashSet<_> = plan
        .sections
        .iter()
        .flat_map(|s| s.cache_paths.iter().map(move |p| CorePath::new(s.section, p)))
        .collect();
    for doc in [&mut original, &mut reverted] {
        let mut pending = caches.clone();
        visit_stamp_paragraphs_mut(doc, &mut |s, path, p| {
            crate::work::tick();
            if pending.remove(&CorePath::new(s, path)) {
                p.layout_cache = None;
            }
        });
        if !pending.is_empty() {
            return Err(mismatch("reverse_delta", "unvisited cache path"));
        }
    }
    if original != reverted
        || decoded.style_store != output.style_store
        || decoded.image_store != output.image_store
    {
        return Err(mismatch(
            "reverse_delta",
            format!(
                "document={} style={} positions={} images={} first={}",
                original == reverted,
                decoded.style_store == output.style_store,
                decoded.style_store.style_positions == output.style_store.style_positions,
                decoded.image_store == output.image_store,
                super::stamper::first_diff_path(
                    &serde_json::to_value(&original).unwrap(),
                    &serde_json::to_value(&reverted).unwrap()
                )
            ),
        ));
    }
    Ok(())
}
fn verify_fill_locations(
    output: &HwpxDocument,
    package: &RawPackage,
    plan: &PreservingPlan,
) -> Result<Vec<crate::fill::FieldInfo>, StamperError> {
    let fields =
        hwpforge_core::field_inventory::FieldInventory::from_sections(output.document.sections());
    let fields_by_name: HashMap<_, _> = fields
        .fields()
        .iter()
        .filter_map(|f| {
            crate::work::tick();
            f.name().as_deref().map(|name| (name, f))
        })
        .collect();
    for s in &plan.sections {
        let xml = package.read_text_entry(&s.part).map_err(|e| mismatch("fill_locations", e))?;
        let preservation = crate::patch::preservation_from_map(
            &xml,
            &s.part,
            &output.document.sections()[s.section],
            &output.source_maps[s.section],
            s.section,
            None,
        )
        .map_err(|e| mismatch("fill_locations", e))?;
        let locations: HashSet<_> = preservation
            .text_slots
            .iter()
            .map(|slot| {
                crate::work::tick();
                slot.path.as_str()
            })
            .collect();
        for target in &s.targets {
            for field in &target.fields {
                crate::work::tick();
                let entry = fields_by_name
                    .get(field.name.as_str())
                    .ok_or_else(|| mismatch("fill_locations", "missing field"))?;
                let path = format!("{}.control.field", entry.start());
                if !locations.contains(path.as_str()) {
                    return Err(mismatch("fill_locations", "missing field body locator"));
                }
            }
        }
    }
    Ok(crate::fill::fields_from_inventory(&fields))
}

#[cfg(test)]
#[path = "preserving_tests.rs"]
mod tests;
