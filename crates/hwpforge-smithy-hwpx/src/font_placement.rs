//! Transient language-slot plans and output fragments keyed by original run paths.
mod regular_font_coverage;
use crate::font_slots::{fonts, set, INTERVALS};
use crate::paragraph_measure::invalid;
use crate::{EncodeWarning, HwpxCharShape, HwpxResult, HwpxStyleStore, ParagraphPath, PathSeg};
use hwpforge_blueprint::registry::StyleRegistry;
use hwpforge_core::{Control, Document, Run, RunContent, StyleLookup, Validated};
use hwpforge_foundation::{CharShapeIndex, FontIndex};
use regular_font_coverage::{CAMBRIA_COVERAGE, MALGUN_COVERAGE};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Action {
    Retain,
    Assign(usize, FontIndex),
    Preserve(bool),
    Skip,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Span {
    start: u32,
    end: u32,
    action: Action,
}
type Plan = Vec<Span>;
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Plans {
    pub(crate) base_count: usize,
    pub(crate) final_ids: Vec<CharShapeIndex>,
    by_reference: BTreeMap<usize, Plan>,
    fingerprint: [u8; 32],
}
fn fingerprint(store: &HwpxStyleStore) -> HwpxResult<[u8; 32]> {
    use sha2::Digest;
    let value: Vec<_> = store.iter_char_shapes().collect();
    let bytes = serde_json::to_vec(&value).map_err(|e| invalid(e.to_string()))?;
    Ok(sha2::Sha256::digest(bytes).into())
}
impl Plans {
    pub(crate) fn validate(&self, store: &HwpxStyleStore) -> HwpxResult<()> {
        if store.char_shape_count() != self.final_ids.len()
            || fingerprint(store)? != self.fingerprint
        {
            return Err(invalid("Character definitions changed after font placement planning"));
        }
        Ok(())
    }
    pub(crate) fn final_id(&self, id: CharShapeIndex) -> HwpxResult<CharShapeIndex> {
        self.final_ids
            .get(id.get())
            .copied()
            .ok_or_else(|| invalid("Unknown source character reference"))
    }
    fn action(&self, reference: usize, scalar: u32) -> Option<&Action> {
        let plan = self.by_reference.get(&reference)?;
        let position = plan.partition_point(|row| row.end < scalar);
        plan.get(position).filter(|row| row.start <= scalar).map(|row| &row.action)
    }
}
fn append(plan: &mut Plan, start: u32, end: u32, action: Action) -> HwpxResult<()> {
    if let Some(last) = plan.last_mut() {
        if last.end + 1 == start && last.action == action {
            last.end = end;
            return Ok(());
        }
    }
    u32::try_from(plan.len() + 1).map_err(|_| invalid("Font placement plan overflow"))?;
    plan.push(Span { start, end, action });
    Ok(())
}
fn plan(
    registry: &StyleRegistry,
    source: usize,
    shape: &HwpxCharShape,
    families: &BTreeMap<&str, usize>,
) -> HwpxResult<Plan> {
    let ranges = &registry.char_shapes[source].font_ranges;
    let base = fonts(&shape.font_ref);
    let mut result = Vec::new();
    let mut range_index = 0;
    for &(start, end, slot, mask) in INTERVALS {
        let mut at = start;
        while at <= end {
            while ranges.get(range_index).is_some_and(|range| range.end() < at) {
                range_index += 1;
            }
            let range = ranges.get(range_index);
            let (last, request) = match range {
                Some(range) if range.start() <= at => (end.min(range.end()), Some(range.family())),
                Some(range) => (end.min(range.start() - 1), None),
                None => (end, None),
            };
            // Exclusions precede all family and comparison-mask work.
            let action = if slot == -2 {
                Action::Skip
            } else if slot < 0 {
                let different = request.is_some_and(|family| {
                    base.iter().enumerate().any(|(slot, id)| {
                        mask & (1 << slot) != 0
                            && registry.fonts.get(id.get()).map(|f| f.as_str()) != Some(family)
                    })
                });
                Action::Preserve(different)
            } else if let Some(family) = request {
                let target = *families
                    .get(family)
                    .ok_or_else(|| invalid("Unregistered range font family"))?;
                if base[slot as usize] == FontIndex::new(target) {
                    Action::Retain
                } else {
                    Action::Assign(slot as usize, FontIndex::new(target))
                }
            } else {
                Action::Retain
            };
            append(&mut result, at, last, action)?;
            at = last + 1;
        }
    }
    Ok(result)
}
pub(crate) fn connect(
    registry: &StyleRegistry,
    store: &mut HwpxStyleStore,
    references: &mut [CharShapeIndex],
) -> HwpxResult<()> {
    if registry.char_shapes.iter().all(|shape| shape.font_ranges.is_empty()) {
        return Ok(());
    }
    let base_count = store.char_shape_count();
    let mut families = BTreeMap::new();
    for (index, font) in registry.fonts.iter().enumerate() {
        families.entry(font.as_str()).or_insert(index);
    }
    let mut groups: BTreeMap<usize, BTreeMap<Plan, CharShapeIndex>> = BTreeMap::new();
    let mut by_reference = BTreeMap::new();
    let mut final_ids: Vec<_> = (0..base_count).map(CharShapeIndex::new).collect();
    for (source, reference) in references.iter_mut().enumerate() {
        let base = *reference;
        let shape = store.char_shape(base)?.clone();
        let plan = plan(registry, source, &shape, &families)?;
        let group = groups.entry(base.get()).or_default();
        if let Some(previous) = group.get(&plan) {
            *reference = *previous;
            continue;
        }
        if !group.is_empty() {
            u32::try_from(store.char_shape_count() + 1)
                .map_err(|_| invalid("Character definitions overflow"))?;
            *reference = store.push_char_shape(shape);
            final_ids.push(base);
        }
        by_reference.insert(reference.get(), plan.clone());
        group.insert(plan, *reference);
    }
    store.font_placement =
        Some(Plans { base_count, final_ids, by_reference, fingerprint: fingerprint(store)? });
    Ok(())
}

#[derive(Debug)]
pub(crate) struct Fragment {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) id: CharShapeIndex,
    shape: HwpxCharShape,
}
pub(crate) struct Marker {
    pub(crate) shape: HwpxCharShape,
    pub(crate) source: CharShapeIndex,
    pub(crate) family: Option<(usize, FontIndex)>,
    pub(crate) eligible: bool,
}
pub(crate) struct Placement {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) slot: usize,
    pub(crate) family: FontIndex,
    pub(crate) changed: bool,
    pub(crate) eligible: bool,
}
#[derive(Default)]
pub(crate) struct Projection {
    placements: HashMap<Vec<PathSeg>, Vec<Placement>>,
    markers: HashMap<Vec<PathSeg>, Marker>,
    marker_order: Vec<Vec<PathSeg>>,
    fragments: HashMap<Vec<PathSeg>, Vec<Fragment>>,
    order: Vec<Vec<PathSeg>>,
    consumed: HashSet<Vec<PathSeg>>,
    pub(crate) warnings: Vec<EncodeWarning>,
}
impl Projection {
    pub(crate) fn markers(&self) -> impl Iterator<Item = (&[PathSeg], &Marker)> {
        self.marker_order.iter().map(|path| (path.as_slice(), &self.markers[path]))
    }
    pub(crate) fn marker(&self, path: &[PathSeg]) -> Option<&Marker> {
        self.markers.get(path)
    }
    pub(crate) fn placements(&self, key: &[PathSeg]) -> Option<&[Placement]> {
        self.placements.get(key).map(Vec::as_slice)
    }
    pub(crate) fn changed(&self) -> bool {
        !self.fragments.is_empty() || !self.markers.is_empty()
    }
    pub(crate) fn intern(&mut self, store: &mut HwpxStyleStore) -> HwpxResult<()> {
        let mut derived = BTreeMap::new();
        for key in &self.order {
            for fragment in self.fragments.get_mut(key).unwrap() {
                // Unchanged fragments retain their run's final base identity.
                if *store.char_shape(fragment.id)? == fragment.shape {
                    continue;
                }
                let key =
                    serde_json::to_vec(&fragment.shape).map_err(|e| invalid(e.to_string()))?;
                fragment.id = match derived.get(&key) {
                    Some(&id) => id,
                    None => {
                        u32::try_from(store.char_shape_count() + 1)
                            .map_err(|_| invalid("Character definitions overflow"))?;
                        let id = store.push_char_shape(fragment.shape.clone());
                        derived.insert(key, id);
                        id
                    }
                };
            }
        }
        Ok(())
    }
    pub(crate) fn take(&mut self, key: &[PathSeg]) -> HwpxResult<Option<&[Fragment]>> {
        if let Some(fragments) = self.fragments.get(key) {
            if !self.consumed.insert(key.to_vec()) {
                return Err(invalid("Font fragments consumed more than once"));
            }
            return Ok(Some(fragments));
        }
        Ok(None)
    }
    pub(crate) fn finish(&self) -> HwpxResult<()> {
        if self.fragments.len() != self.consumed.len() {
            return Err(invalid("Font fragment preparation and emission disagree"));
        }
        Ok(())
    }
    fn diagnostic(&mut self, path: &[PathSeg], kind: &str, reason: &str) {
        let section = path
            .iter()
            .find_map(|s| if let PathSeg::Section(i) = s { Some(*i) } else { None })
            .unwrap_or(0);
        self.warnings.push(EncodeWarning::ContentLost {
            part: format!("Contents/section{section}.xml"),
            path: ParagraphPath(path.to_vec()),
            kind: kind.into(),
            reason: reason.into(),
        });
    }
}
fn slot(scalar: u32) -> Option<usize> {
    let index = INTERVALS.partition_point(|row| row.1 < scalar);
    INTERVALS.get(index).filter(|row| row.0 <= scalar && row.2 >= 0).map(|row| row.2 as usize)
}
fn risky(c: char) -> bool {
    unicode_normalization::char::is_combining_mark(c)
        || matches!(c as u32, 0x200c..=0x200f | 0x202a..=0x202e | 0x2066..=0x2069
            | 0xfe00..=0xfe0f | 0xe0100..=0xe01ef | 0x1f1e6..=0x1f1ff | 0x1f3fb..=0x1f3ff
            | 0x1100..=0x11ff | 0xa960..=0xa97f | 0xd7b0..=0xd7ff)
}
fn simple(c: char) -> bool {
    !risky(c)
        && (c.is_ascii()
            || matches!(c as u32, 0x00a0..=0x024f | 0xac00..=0xd7a3 | 0x3400..=0x9fff)
            || (slot(c as u32).is_some() && (!c.is_alphanumeric() || c.is_numeric())))
}
fn punctuation(c: char) -> bool {
    c.is_whitespace()
        || c.is_ascii_punctuation()
        || (slot(c as u32).is_some() && !c.is_alphanumeric())
}
fn safe(left: char, right: char) -> bool {
    simple(left) && simple(right) && (punctuation(left) || punctuation(right))
}
fn text(content: &RunContent) -> Option<(&str, bool)> {
    match content {
        RunContent::Text(value) => Some((value, false)),
        RunContent::Control(control) => match control.as_ref() {
            Control::Hyperlink { text, .. } => Some((text, true)),
            Control::Field { display_text, hint_text, .. } => Some((
                if display_text.is_empty() {
                    hint_text.as_deref().unwrap_or("")
                } else {
                    display_text
                },
                true,
            )),
            Control::UnknownSummary { display_text, .. }
            | Control::DateCodeField { display_text, .. }
            | Control::PathField { display_text, .. } => Some((display_text, true)),
            _ => None,
        },
        _ => None,
    }
}
fn demand(action: Option<&Action>, c: char, base: &[FontIndex; 7]) -> [Option<FontIndex>; 7] {
    let mut demand = [None; 7];
    match action {
        Some(Action::Assign(slot, family)) => demand[*slot] = Some(*family),
        Some(Action::Preserve(_)) => demand = base.map(Some),
        Some(Action::Skip) | None => {}
        Some(Action::Retain) => {
            if let Some(slot) = slot(c as u32) {
                demand[slot] = Some(base[slot]);
            }
        }
    }
    demand
}
fn merge(a: &mut [Option<FontIndex>; 7], b: [Option<FontIndex>; 7]) -> bool {
    if a.iter().zip(&b).any(|(a, b)| a.is_some() && b.is_some() && a != b) {
        return false;
    }
    for (a, b) in a.iter_mut().zip(b) {
        if b.is_some() {
            *a = b;
        }
    }
    true
}
fn fragments(
    text: &str,
    reference: usize,
    plans: &Plans,
    shape: &HwpxCharShape,
) -> Option<Vec<Fragment>> {
    let base = fonts(&shape.font_ref);
    let chars: Vec<_> = text.char_indices().collect();
    let mut result = Vec::new();
    let mut first = 0;
    while first < chars.len() {
        let mut demands = [None; 7];
        let mut last_safe = None;
        let mut at = first;
        while at < chars.len() {
            if at > first && safe(chars[at - 1].1, chars[at].1) {
                last_safe = Some(at);
            }
            if !merge(
                &mut demands,
                demand(plans.action(reference, chars[at].1 as u32), chars[at].1, &base),
            ) {
                break;
            }
            at += 1;
        }
        if at < chars.len() {
            at = last_safe?;
            demands = [None; 7];
            for &(_, c) in &chars[first..at] {
                if !merge(&mut demands, demand(plans.action(reference, c as u32), c, &base)) {
                    return None;
                }
            }
        }
        let mut value = shape.clone();
        for (slot, family) in demands.into_iter().enumerate() {
            if let Some(family) = family {
                set(&mut value.font_ref, slot, family);
            }
        }
        let start = chars[first].0;
        let end = chars.get(at).map_or(text.len(), |(byte, _)| *byte);
        if let Some(previous) = result.last_mut().filter(|f: &&mut Fragment| f.shape == value) {
            previous.end = end;
        } else {
            result.push(Fragment { start, end, id: plans.final_ids[reference], shape: value });
        }
        first = at;
    }
    Some(result)
}
pub(crate) fn prepare(
    document: &Document<Validated>,
    store: &HwpxStyleStore,
) -> HwpxResult<Projection> {
    let mut result = Projection::default();
    let Some(plans) = &store.font_placement else { return Ok(result) };
    plans.validate(store)?;
    let inventory =
        hwpforge_core::field_inventory::FieldInventory::from_sections(document.sections());
    // Inventory and output traversal borrow the same document, so content addresses match.
    let protected: HashSet<_> = inventory
        .fields()
        .iter()
        .flat_map(|field| field.body())
        .filter(|body| matches!(body.content(), RunContent::Text(_) | RunContent::InlineText(_)))
        .map(|body| body.content() as *const RunContent)
        .collect();
    for (paragraph, path) in crate::word_paragraph_mark::output_paragraphs(document, store)? {
        if let Some(marker) = prepare_marker(paragraph, store, plans)? {
            result.markers.insert(path.clone(), marker);
            result.marker_order.push(path.clone());
        }
        for (index, run) in paragraph.runs.iter().enumerate() {
            let mut key = path.clone();
            key.push(PathSeg::Run(index));
            prepare_run(&mut result, plans, store, &paragraph.runs, index, run, key, &protected)?;
        }
    }
    Ok(result)
}
fn prepare_marker(
    paragraph: &hwpforge_core::Paragraph,
    store: &HwpxStyleStore,
    plans: &Plans,
) -> HwpxResult<Option<Marker>> {
    let para = store.para_shape(paragraph.para_shape_id)?;
    let position = u32::try_from(paragraph.para_shape_id.get())
        .map_err(|_| invalid("Marker paragraph position overflow"))?;
    let Some(layout) = store.list_marker_layouts.get(&position) else { return Ok(None) };
    let Ok((key, head)) = crate::list_marker_layout::target(store, para) else { return Ok(None) };
    let old = crate::list_marker_layout::existing(store, key);
    let source = layout
        .char_shape
        .or_else(|| {
            (old.char_pr_id_ref != u32::MAX)
                .then(|| CharShapeIndex::new(old.char_pr_id_ref as usize))
        })
        .or_else(|| paragraph.runs.first().map(|run| run.char_shape_id))
        .or(paragraph.end_char_shape)
        .or_else(|| paragraph.style_ref.and_then(|style| store.style_char_shape(style)));
    let Some(source) = source else { return Ok(None) };
    let shape = store.char_shape(source)?;
    // Decimal digits must share one placement before a template can supply metrics.
    // This proof does not advance the output counter or synthesize a nonprinting supplier.
    let token = format!("^{}", head.level);
    let value = if para.heading_type == hwpforge_foundation::HeadingType::Number
        && head.num_format == hwpforge_foundation::NumberFormatType::Digit
        && head.text.matches(&token).count() == 1
        && head.text.matches('^').count() == 1
    {
        head.text.replace(&token, "0123456789")
    } else {
        return Ok(None);
    };
    if !value
        .chars()
        .any(|scalar| matches!(plans.action(source.get(), scalar as u32), Some(Action::Assign(..))))
    {
        return Ok(None);
    }
    let Some(mut fragments) = fragments(&value, source.get(), plans, shape) else {
        return Ok(None);
    };
    if fragments.len() != 1 {
        return Ok(None);
    }
    let output = fragments.remove(0).shape;
    let mut identity = None;
    let mut eligible = true;
    for scalar in value.chars() {
        let (slot, family) = match plans.action(source.get(), scalar as u32) {
            Some(Action::Assign(slot, family)) => (*slot, *family),
            Some(Action::Retain) => {
                let Some(slot) = slot(scalar as u32) else {
                    eligible = false;
                    continue;
                };
                (slot, fonts(&shape.font_ref)[slot])
            }
            _ => {
                eligible = false;
                continue;
            }
        };
        let name =
            store.language_font(LANGUAGES[slot], family.get()).map(|font| font.face_name.as_str());
        if identity.is_some_and(|(_, previous)| previous != family) {
            eligible = false;
        }
        identity = Some((slot, family));
        eligible &= name.is_some_and(|name| covered(name, scalar));
    }
    eligible &= !output.bold
        && !output.italic
        && output.height.as_i32() > 0
        && output.vertical_position == hwpforge_foundation::VerticalPosition::Normal
        && output.rel_sz == 100
        && output.char_offset == 0;
    Ok(Some(Marker { shape: output, source: plans.final_id(source)?, family: identity, eligible }))
}
impl Marker {
    pub(crate) fn metrics<'a>(
        &self,
        store: &'a HwpxStyleStore,
    ) -> Option<(&'a str, i32, crate::word_line_spacing::FontMetrics)> {
        let (slot, family) = self.family?;
        if !self.eligible {
            return None;
        }
        let name = store.language_font(LANGUAGES[slot], family.get())?.face_name.as_str();
        Some((name, self.shape.height.as_i32(), crate::word_line_spacing::font_metrics(name)?))
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare_run(
    result: &mut Projection,
    plans: &Plans,
    store: &HwpxStyleStore,
    runs: &[Run],
    index: usize,
    run: &Run,
    key: Vec<PathSeg>,
    protected: &HashSet<*const RunContent>,
) -> HwpxResult<()> {
    if let RunContent::Control(control) = &run.content {
        if let Control::Memo { anchor_runs, .. } = control.as_ref() {
            for (i, anchor) in anchor_runs.iter().enumerate() {
                if matches!(anchor.content, RunContent::Text(_)) {
                    let mut path = key.clone();
                    path.push(PathSeg::Run(i));
                    prepare_run(result, plans, store, anchor_runs, i, anchor, path, protected)?;
                }
            }
        }
    }
    let Some((value, field)) = text(&run.content) else { return Ok(()) };
    let reference = run.char_shape_id.get();
    let shape = store.char_shape(run.char_shape_id)?;
    let changes = value
        .chars()
        .any(|c| matches!(plans.action(reference, c as u32), Some(Action::Assign(..))));
    let unverified = value
        .chars()
        .any(|c| matches!(plans.action(reference, c as u32), Some(Action::Preserve(true))));
    if unverified {
        result.diagnostic(
            &key[..key.len() - 1],
            "font_slot_unverified",
            "language slot is not verified",
        );
    }
    if !changes {
        return Ok(());
    }
    let fragments = fragments(value, reference, plans, shape);
    let split = fragments.as_ref().is_none_or(|f| f.len() > 1);
    let adjacent = [index.checked_sub(1), index.checked_add(1)]
        .into_iter()
        .flatten()
        .filter_map(|i| runs.get(i).and_then(|r| text(&r.content).map(|t| (i, t.0))))
        .any(|(i, t)| {
            if i < index {
                t.chars().next_back().is_some_and(risky)
            } else {
                t.chars().next().is_some_and(risky)
            }
        });
    let reason = if protected.contains(&(&run.content as *const RunContent)) {
        Some("retained_field_boundary")
    } else if field && split {
        Some("field_requires_multiple_char_pr")
    } else if fragments.is_none() || (split && (adjacent || value.chars().any(|c| !simple(c)))) {
        Some("unsafe_shaping_boundary")
    } else {
        None
    };
    if let Some(reason) = reason {
        if !unverified {
            result.diagnostic(&key[..key.len() - 1], "font_split_unsafe", reason);
        }
        return Ok(());
    }
    let fragments = fragments.unwrap();
    let mut placements: Vec<Placement> = Vec::new();
    for (start, scalar) in value.char_indices() {
        let assigned = match plans.action(reference, scalar as u32) {
            Some(Action::Assign(slot, family)) => Some((*slot, *family)),
            _ => None,
        };
        // 배정이 없으면 LATIN 칸은 읽히지 않는 기본값이다.
        let (slot, family) = assigned.unwrap_or((1, shape.font_ref.latin));
        let family_name =
            store.language_font(LANGUAGES[slot], family.get()).map(|font| font.face_name.as_str());
        let placement = Placement {
            start,
            end: start + scalar.len_utf8(),
            slot,
            family,
            changed: assigned.is_some(),
            eligible: !shape.bold
                && !shape.italic
                && shape.vertical_position == hwpforge_foundation::VerticalPosition::Normal
                && shape.rel_sz == 100
                && shape.char_offset == 0
                && shape.height.as_i32() > 0
                && family_name.is_some_and(|family| covered(family, scalar)),
        };
        if let Some(last) = placements.last_mut() {
            if last.slot == placement.slot
                && last.family == placement.family
                && last.changed == placement.changed
                && last.eligible == placement.eligible
            {
                last.end = placement.end;
                continue;
            }
        }
        u32::try_from(placements.len() + 1).map_err(|_| invalid("Font placement rows overflow"))?;
        placements.push(placement);
    }
    result.placements.insert(key.clone(), placements);
    if fragments.iter().any(|fragment| fragment.shape != *shape) {
        if result.fragments.insert(key.clone(), fragments).is_some() {
            return Err(invalid("Font fragments prepared more than once"));
        }
        result.order.push(key);
    }
    Ok(())
}

const LANGUAGES: [&str; 7] = ["HANGUL", "LATIN", "HANJA", "JAPANESE", "OTHER", "SYMBOL", "USER"];
// 새 높이 coverage는 LATIN·SYMBOL·HANGUL 칸만 포함하고 HANJA 칸은 유보한다.
pub(crate) fn covered(family: &str, scalar: char) -> bool {
    let ranges = match family {
        "Cambria" => CAMBRIA_COVERAGE,
        "맑은 고딕" | "Malgun Gothic" => MALGUN_COVERAGE,
        _ => return false,
    };
    let scalar = scalar as u32;
    let index = ranges.partition_point(|&(_, end)| end < scalar);
    ranges.get(index).is_some_and(|&(start, _)| start <= scalar)
}

pub(crate) fn placed_metrics<'a>(
    store: &'a HwpxStyleStore,
    shape: &HwpxCharShape,
    placement: &Placement,
) -> Option<(&'a str, i32, crate::word_line_spacing::FontMetrics)> {
    if !placement.eligible {
        return None;
    }
    let family =
        store.language_font(LANGUAGES[placement.slot], placement.family.get())?.face_name.as_str();
    Some((family, shape.height.as_i32(), crate::word_line_spacing::font_metrics(family)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    // 이것을 실패시키는 것: 파생 모양의 첫 사용 번호를 바꾸거나 원본 모양과 합친다.
    #[test]
    fn derived_shapes_reuse_first_emitted_identity_only() {
        let mut store = HwpxStyleStore::new();
        store.push_char_shape(HwpxCharShape::default());
        let mut projection = Projection::default();
        for (index, bold, italic) in
            [(0, true, false), (1, false, true), (2, true, false), (3, false, false)]
        {
            let key = vec![PathSeg::Run(index)];
            projection.order.push(key.clone());
            projection.fragments.insert(
                key,
                vec![Fragment {
                    start: 0,
                    end: 1,
                    id: CharShapeIndex::new(0),
                    shape: HwpxCharShape { bold, italic, ..Default::default() },
                }],
            );
        }
        projection.intern(&mut store).unwrap();
        let ids: Vec<_> =
            projection.order.iter().map(|key| projection.fragments[key][0].id.get()).collect();
        assert_eq!(ids, [1, 2, 1, 0]);
        assert_eq!(store.char_shape_count(), 3);
    }

    // 이것을 실패시키는 것: 구간의 순서·경계·틈을 바꾸거나 끝 경계를 제외.
    #[test]
    fn coverage_ranges_are_sorted_and_keep_inclusive_boundaries() {
        for (family, ranges, count, first, last) in [
            ("Cambria", CAMBRIA_COVERAGE, 83, (0x0020, 0x007e), (0x3014, 0x3017)),
            ("맑은 고딕", MALGUN_COVERAGE, 128, (0x0020, 0x007e), (0xffe5, 0xffe6)),
        ] {
            assert_eq!(ranges.len(), count);
            assert_eq!(ranges.first(), Some(&first));
            assert_eq!(ranges.last(), Some(&last));
            for &(start, end) in ranges {
                assert!(start <= end);
                assert!(covered(family, char::from_u32(start).unwrap()));
                assert!(covered(family, char::from_u32(end).unwrap()));
                assert!(!covered(family, char::from_u32(start - 1).unwrap()));
                assert!(!covered(family, char::from_u32(end + 1).unwrap()));
            }
            for pair in ranges.windows(2) {
                assert!(pair[0].1 + 1 < pair[1].0);
            }
        }
    }
    // 이것을 실패시키는 것: 한쪽 coverage 표의 구간을 제거하거나 내부 경계를 이동.
    #[test]
    fn coverage_ranges_keep_fixed_summaries() {
        let actual: Vec<_> = [CAMBRIA_COVERAGE, MALGUN_COVERAGE]
            .into_iter()
            .map(|ranges| {
                let hash = ranges
                    .iter()
                    .flat_map(|&(start, end)| [start, end])
                    .fold(0xcbf29ce484222325_u64, |hash, boundary| {
                        (hash ^ u64::from(boundary)).wrapping_mul(0x100000001b3)
                    });
                (ranges.len(), hash)
            })
            .collect();
        assert_eq!(actual, [(83, 0xf0a435bb3108d72d), (128, 0x37773dded189e1fd)]);
    }
    // 이것을 실패시키는 것: 관측 글자만 허용하거나 cmap에 없는 글자·다른 가족을 승인.
    #[test]
    fn coverage_uses_present_glyphs_and_preserves_family_gaps() {
        for scalar in ['‒', 'γ'] {
            assert!(covered("Cambria", scalar));
        }
        assert!(covered("맑은 고딕", '가'));
        assert!(covered("Malgun Gothic", '가'));
        for (family, scalar) in [
            ("Cambria", '‣'),
            ("Cambria", '漢'),
            ("맑은 고딕", '\u{0378}'),
            ("Malgun Gothic", '█'),
            ("Calibri", 'γ'),
            ("Unknown", 'γ'),
            ("Cambria", '\u{00a0}'),
        ] {
            assert!(!covered(family, scalar), "{family}/{scalar}");
        }
    }

    use crate::test_support::xml::Element;
    use crate::{HwpxEncoder, HwpxRegistryBridge};
    use hwpforge_blueprint::style::{CharShape, FontFamilyRange, PartialCharShape};
    use hwpforge_core::{ImageStore, Paragraph, Section};
    use hwpforge_foundation::{FontId, HwpUnit, ParaShapeIndex};
    use std::io::{Cursor, Read};
    fn shape(ranges: &[(u32, u32, &str)]) -> CharShape {
        let mut partial = PartialCharShape::default();
        partial.font = Some("Base".into());
        partial.font_latin = Some("Latin".into());
        partial.font_east_asian = Some("East".into());
        partial.size = Some(HwpUnit::new(1000).unwrap());
        let mut result = partial.resolve("body").unwrap();
        result.font_ranges =
            ranges.iter().map(|&(a, b, f)| FontFamilyRange::new(a, b, f.into()).unwrap()).collect();
        result
    }
    fn registry(shapes: Vec<CharShape>) -> StyleRegistry {
        let mut registry = StyleRegistry::with_fonts(vec![]);
        registry.fonts = ["Base", "Latin", "East"].map(|f| FontId::new(f).unwrap()).to_vec();
        registry.char_shapes = shapes;
        registry.para_shapes.push(Default::default());
        registry
    }
    fn bridge(shapes: Vec<CharShape>) -> HwpxRegistryBridge {
        HwpxRegistryBridge::from_registry(&registry(shapes)).unwrap()
    }
    fn document(runs: Vec<Run>) -> Document<Validated> {
        let p = Paragraph::with_runs(runs, ParaShapeIndex::new(0));
        let mut d = Document::new();
        d.add_section(Section::with_paragraphs(vec![p], Default::default()));
        d.validate().unwrap()
    }
    fn part(bytes: &[u8], name: &str) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut out = String::new();
        z.by_name(name).unwrap().read_to_string(&mut out).unwrap();
        out
    }
    fn encode(b: &HwpxRegistryBridge, text: &str) -> crate::EncodeOutcome {
        let d = b
            .rebind_validated_document(&document(vec![Run::text(text, CharShapeIndex::new(0))]))
            .unwrap();
        HwpxEncoder::encode_with_diagnostics(
            &d,
            b.style_store(),
            &ImageStore::new(),
            Default::default(),
        )
        .unwrap()
    }
    fn interval(c: u32) -> (i8, u8) {
        let row = INTERVALS.iter().find(|row| row.0 <= c && c <= row.1).unwrap();
        (row.2, row.3)
    }
    // 이것을 실패시키는 것: 미확정 칸을 Latin으로 고정하거나 비교 후보를 하나만 남기기.
    #[test]
    fn scalar_intervals_cover_valid_scalars_and_keep_comparison_masks() {
        assert_eq!(INTERVALS.first().unwrap().0, 0);
        assert_eq!(INTERVALS.last().unwrap().1, 0x10ffff);
        for row in INTERVALS {
            assert!(row.0 <= row.1);
            assert!(row.1 < 0xd800 || row.0 > 0xdfff);
        }
        for pair in INTERVALS.windows(2) {
            assert_eq!(pair[1].0, if pair[0].1 == 0xd7ff { 0xe000 } else { pair[0].1 + 1 });
        }
        for (c, mask) in
            [(0xa0, 2), (0x3000, 32), (0x201f, 34), (0x3042, 24), (0xe000, 127), (0x1f600, 127)]
        {
            assert_eq!(interval(c), (-1, mask));
        }
        for c in [0x2014, 0x2022, 0x2013, 0x300c] {
            assert_eq!(interval(c).0, 5);
        }
    }
    // 이것을 실패시키는 것: 제외 구간을 기호 칸으로 배치하거나 그 비교 마스크를 읽기.
    #[test]
    fn excluded_intervals_keep_text_without_shapes_or_diagnostics() {
        let b = bridge(vec![shape(&[
            (0, 31, "East"),
            (0x200b, 0x200f, "East"),
            (0x2028, 0x202e, "East"),
            (0x2060, 0x206f, "East"),
        ])]);
        let text =
            "A\t\n\rB\u{200b}\u{200c}\u{200d}\u{200e}\u{200f}\u{2028}\u{202e}\u{2060}\u{206f}";
        let out = encode(&b, text);
        assert!(out.warnings.is_empty());
        assert_eq!(out.bytes, encode(&bridge(vec![shape(&[])]), text).bytes);
        let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        let paragraphs = section.descendants("hp:p");
        let runs: Vec<_> = paragraphs[0].children.iter().filter(|e| e.name == "hp:run").collect();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].attr("charPrIDRef").unwrap(), "7");
        assert_eq!(interval(0x200a).0, 5);
        assert_eq!(interval(0x2010).0, 5);
        assert_eq!(interval(0x2027).0, 5);
        assert_eq!(interval(0x202f).0, 5);
        assert_eq!(interval(0x205f).0, 5);
        assert_eq!(interval(0x2070).0, 5);
        for c in [0, 9, 10, 13, 0x200b, 0x200f, 0x2028, 0x202e, 0x2060, 0x206f] {
            assert_eq!(interval(c), (-2, 0));
        }
        let b = bridge(vec![shape(&[(0, 31, "East"), (65, 65, "East")])]);
        let out = encode(&b, "A\tA\nA\rA");
        assert!(out.warnings.is_empty());
        let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        let runs = section.descendants("hp:run");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].attr("charPrIDRef"), Some("8"));
        assert_eq!(runs[0].descendants("hp:tab").len(), 1);
        assert_eq!(runs[0].descendants("hp:lineBreak").len(), 2);
    }
    // 이것을 실패시키는 것: 서로 다른 칸도 항상 나누거나 같은 칸의 다른 가족을 덮어쓰기.
    // 최종 모양이 완성되기 전에 header 참조를 확정하기.
    #[test]
    fn fragments_combine_distinct_slots_and_split_conflicting_families() {
        let b = bridge(vec![shape(&[(0x2013, 0x2013, "East"), (0x300c, 0x300c, "Latin")])]);
        for (text, expected) in
            [("A–", vec![("A–", 1, 2)]), ("–「", vec![("–", 1, 2), ("「", 1, 1)])]
        {
            let out = encode(&b, text);
            assert!(out.warnings.is_empty());
            let header = Element::parse(&part(&out.bytes, "Contents/header.xml"));
            let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
            let paragraphs = section.descendants("hp:p");
            let runs: Vec<_> =
                paragraphs[0].children.iter().filter(|e| e.name == "hp:run").collect();
            assert_eq!(runs.len(), expected.len());
            for (run, (value, latin, symbol)) in runs.iter().zip(expected) {
                assert_eq!(run.children.iter().find(|e| e.name == "hp:t").unwrap().text, value);
                let shapes = header.descendants("hh:charPr");
                let shape = shapes
                    .iter()
                    .find(|e| e.attr("id").unwrap() == run.attr("charPrIDRef").unwrap())
                    .unwrap();
                let font = shape.children.iter().find(|e| e.name == "hh:fontRef").unwrap();
                assert_eq!(font.attr("latin").unwrap(), latin.to_string());
                assert_eq!(font.attr("symbol").unwrap(), symbol.to_string());
                assert_eq!(font.attr("hangul").unwrap(), "2");
                assert_eq!(font.attr("other").unwrap(), "0");
            }
        }
        let b = bridge(vec![shape(&[(65, 65, "East")])]);
        let out = encode(&b, "A“");
        let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        assert_eq!(
            section.descendants("hp:t").iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
            ["A", "“"]
        );
        let b = bridge(vec![shape(&[
            (0x2013, 0x2014, "East"),
            (0x2022, 0x2022, "East"),
            (0x300c, 0x300c, "East"),
        ])]);
        for value in ["–「", "A—•"] {
            let out = encode(&b, value);
            assert!(out.warnings.is_empty());
            let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
            let header = Element::parse(&part(&out.bytes, "Contents/header.xml"));
            let runs = section.descendants("hp:run");
            assert_eq!(runs.len(), 1);
            assert_eq!(runs[0].child("hp:t").text, value);
            let shapes = header.descendants("hh:charPr");
            let shape =
                shapes.iter().find(|s| s.attr("id") == runs[0].attr("charPrIDRef")).unwrap();
            assert_eq!(shape.child("hh:fontRef").attr("symbol"), Some("2"));
        }
    }
    // 이것을 실패시키는 것: 바뀌지 않은 조각을 값이 같은 첫 정의에 연결하거나 잠정 번호를 그대로 쓰기.
    #[test]
    fn unchanged_fragments_keep_their_own_duplicate_base_identity() {
        let mut implicit = shape(&[]);
        implicit.font_latin = None;
        let mut explicit = implicit.clone();
        explicit.font_latin = Some("Base".into());
        let plain = bridge(vec![implicit.clone(), explicit.clone()]);
        let empty = plain
            .rebind_validated_document(&document(vec![
                Run::text("", CharShapeIndex::new(0)),
                Run::text("", CharShapeIndex::new(1)),
            ]))
            .unwrap();
        assert_eq!(
            empty.sections()[0].paragraphs[0]
                .runs
                .iter()
                .map(|run| run.char_shape_id.get())
                .collect::<Vec<_>>(),
            [7, 8]
        );
        assert_eq!(
            plain.style_store().char_shape(CharShapeIndex::new(7)).unwrap(),
            plain.style_store().char_shape(CharShapeIndex::new(8)).unwrap()
        );
        let mut ranged = explicit.clone();
        ranged.font_ranges = vec![FontFamilyRange::new(0xb7, 0xb7, "East".into()).unwrap()];
        let b = bridge(vec![implicit, explicit, ranged]);
        let d = b
            .rebind_validated_document(&document(vec![Run::text("A·A·", CharShapeIndex::new(2))]))
            .unwrap();
        let out = HwpxEncoder::encode_with_diagnostics(
            &d,
            b.style_store(),
            &ImageStore::new(),
            Default::default(),
        )
        .unwrap();
        assert!(out.warnings.is_empty());
        let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        let runs = section.descendants("hp:run");
        assert_eq!(
            runs.iter()
                .map(|r| (r.child("hp:t").text.as_str(), r.attr("charPrIDRef").unwrap()))
                .collect::<Vec<_>>(),
            [("A", "8"), ("·", "9"), ("A", "8"), ("·", "9")]
        );
    }

    // 이것을 실패시키는 것: 출력 준비 안의 같은 파생 조각도 매번 덧붙이기.
    #[test]
    fn changed_fragments_share_only_new_output_definitions() {
        let b = bridge(vec![shape(&[(0xb7, 0xb7, "East")])]);
        let d = b
            .rebind_validated_document(&document(vec![
                Run::text("A·", CharShapeIndex::new(0)),
                Run::text("·A", CharShapeIndex::new(0)),
            ]))
            .unwrap();
        let mut projection = prepare(&d, b.style_store()).unwrap();
        let mut store = b.style_store().clone();
        store.finalize_font_placement().unwrap();
        let before = store.char_shape_count();
        projection.intern(&mut store).unwrap();
        assert_eq!(store.char_shape_count(), before + 1);
        let ids: Vec<_> = projection
            .order
            .iter()
            .map(|key| projection.fragments[key].iter().map(|f| f.id.get()).collect::<Vec<_>>())
            .collect();
        assert_eq!(ids, [vec![7, 8], vec![8, 7]]);
    }

    // 이것을 실패시키는 것: 새 조각과 같은 기본 정의나 기존 파생 정의의 번호를 빌리기.
    #[test]
    fn changed_fragments_do_not_borrow_preexisting_definitions() {
        let b = bridge(vec![shape(&[(0xb7, 0xb7, "East")])]);
        let d = b
            .rebind_validated_document(&document(vec![Run::text("A·", CharShapeIndex::new(0))]))
            .unwrap();
        for existing in [0, 6, 8, 9] {
            let mut projection = prepare(&d, b.style_store()).unwrap();
            let mut store = b.style_store().clone();
            store.finalize_font_placement().unwrap();
            let original = store.char_shape(CharShapeIndex::new(7)).unwrap().clone();
            let mut changed = original.clone();
            changed.font_ref.latin = FontIndex::new(2);
            while store.char_shape_count() <= existing {
                store.push_char_shape(original.clone());
            }
            *store.char_shape_mut(CharShapeIndex::new(existing)).unwrap() = changed.clone();
            let before: Vec<_> = store.iter_char_shapes().cloned().collect();
            projection.intern(&mut store).unwrap();
            let fragments = &projection.fragments[&projection.order[0]];
            assert_eq!(fragments[0].id.get(), 7);
            assert_eq!(fragments[1].id.get(), before.len());
            assert_eq!(store.char_shape(fragments[1].id).unwrap(), &changed);
            assert_eq!(
                store.iter_char_shapes().take(before.len()).cloned().collect::<Vec<_>>(),
                before
            );
        }
    }
    // 이것을 실패시키는 것: 활성 칸의 수 문자를 안전 문자에서 빼거나 조각에 원래 글꼴을 연결하기.
    #[test]
    fn spaced_numerals_and_fractions_connect_requested_families_to_fragments() {
        let b = bridge(vec![shape(&[(0x00bc, 0x00be, "East"), (0x2150, 0x2188, "Latin")])]);
        let out = encode(&b, "Ⅰ Ⅱ ⅰ ½ ⅓");
        assert!(out.warnings.is_empty());
        let header = Element::parse(&part(&out.bytes, "Contents/header.xml"));
        let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        let paragraphs = section.descendants("hp:p");
        let runs: Vec<_> = paragraphs[0].children.iter().filter(|e| e.name == "hp:run").collect();
        let values: Vec<_> = runs.iter().map(|r| r.child("hp:t").text.as_str()).collect();
        assert_eq!(values, ["Ⅰ Ⅱ ⅰ ", "½", " ⅓"]);
        let shapes = header.descendants("hh:charPr");
        let faces = header.descendants("hh:fontface");
        let mut checked = Vec::new();
        for run in runs {
            let shape = shapes.iter().find(|s| s.attr("id") == run.attr("charPrIDRef")).unwrap();
            let reference = shape.child("hh:fontRef");
            for c in run.child("hp:t").text.chars().filter(|c| !c.is_whitespace()) {
                let (language, slot, family) = if c == '½' {
                    ("LATIN", "latin", "East")
                } else {
                    ("SYMBOL", "symbol", "Latin")
                };
                let face = faces.iter().find(|f| f.attr("lang") == Some(language)).unwrap();
                let font =
                    face.children.iter().find(|f| f.attr("id") == reference.attr(slot)).unwrap();
                assert_eq!(font.attr("face"), Some(family), "{c}");
                checked.push(c);
            }
        }
        assert_eq!(checked, ['Ⅰ', 'Ⅱ', 'ⅰ', '½', '⅓']);
    }
    // 이것을 실패시키는 것: 활성 칸이라는 이유로 결합 문자·조이너·이형 선택자의 위험 판정을 건너뛰기.
    #[test]
    fn shaping_marks_keep_spaced_numeral_runs_unsplit() {
        let b = bridge(vec![shape(&[(0x00bc, 0x00be, "East"), (0x2150, 0x2188, "Latin")])]);
        for mark in ["\u{0301}", "\u{200d}", "\u{fe0f}", "\u{0301}\u{200d}\u{fe0f}"] {
            let value = format!("Ⅰ{mark} Ⅱ ⅰ ½ ⅓");
            let out = encode(&b, &value);
            let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
            let runs = section.descendants("hp:run");
            assert_eq!(runs.len(), 1, "{mark}");
            assert_eq!(runs[0].attr("charPrIDRef"), Some("7"));
            assert_eq!(runs[0].child("hp:t").text, value);
            assert_eq!(out.warnings.iter().filter(|w|matches!(w,EncodeWarning::ContentLost{kind,reason,..} if kind=="font_split_unsafe" && reason=="unsafe_shaping_boundary")).count(),1,"{mark}");
        }
    }
    // 이것을 실패시키는 것: 공백·문장부호 없이 붙은 두 활성 칸 문자 사이도 안전 경계로 인정하기.
    #[test]
    fn adjacent_active_numerals_require_a_punctuation_boundary() {
        let b = bridge(vec![shape(&[(0x2160, 0x2160, "East"), (0x2161, 0x2161, "Latin")])]);
        let out = encode(&b, "ⅠⅡ");
        let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        let runs = section.descendants("hp:run");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].attr("charPrIDRef"), Some("7"));
        assert_eq!(runs[0].child("hp:t").text, "ⅠⅡ");
        assert_eq!(out.warnings.iter().filter(|w|matches!(w,EncodeWarning::ContentLost{kind,reason,..} if kind=="font_split_unsafe" && reason=="unsafe_shaping_boundary")).count(),1);
    }
    // 이것을 실패시키는 것: 활성 칸의 글자도 안전 문자로 허용하기.
    #[test]
    fn script_letters_keep_spaced_active_numerals_unsplit() {
        let b = bridge(vec![shape(&[(0x2160, 0x2160, "East"), (0x2161, 0x2161, "Latin")])]);
        for prefix in ["ก ", "क "] {
            let value = format!("{prefix}Ⅰ Ⅱ");
            let out = encode(&b, &value);
            let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
            let runs = section.descendants("hp:run");
            assert_eq!(runs.len(), 1, "{prefix}");
            assert_eq!(runs[0].attr("charPrIDRef"), Some("7"));
            assert_eq!(runs[0].child("hp:t").text, value);
            assert_eq!(out.warnings.iter().filter(|w|matches!(w,EncodeWarning::ContentLost{kind,reason,..} if kind=="font_split_unsafe" && reason=="unsafe_shaping_boundary")).count(),1);
        }
    }
    // 이것을 실패시키는 것: 수 문자라는 이유로 미확인 칸의 보존 요구를 생략하기.
    #[test]
    fn unverified_decimal_numerals_retain_original_run_and_slots() {
        let b = bridge(vec![shape(&[(0x0966, 0x0966, "East"), (0x2160, 0x2160, "Latin")])]);
        for value in ["०", "० Ⅰ"] {
            let out = encode(&b, value);
            let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
            let runs = section.descendants("hp:run");
            assert_eq!(runs.len(), 1);
            assert_eq!(runs[0].attr("charPrIDRef"), Some("7"));
            assert_eq!(runs[0].child("hp:t").text, value);
            assert_eq!(out.warnings.iter().filter(|w|matches!(w,EncodeWarning::ContentLost{kind,..} if kind=="font_slot_unverified")).count(),1);
            assert!(!out.warnings.iter().any(
                |w| matches!(w,EncodeWarning::ContentLost{kind,..} if kind=="font_split_unsafe")
            ));
        }
    }
    // 이것을 실패시키는 것: 재바인딩을 먼저 합치거나 같은 계획에도 잠정 항목을 덧붙이기.
    #[test]
    fn references_distinguish_plans_with_minimal_stored_tail() {
        let b = bridge(vec![
            shape(&[]),
            shape(&[(65, 65, "East")]),
            shape(&[(66, 66, "East")]),
            shape(&[(65, 65, "East")]),
        ]);
        let s = b.style_store();
        let p = s.font_placement.as_ref().unwrap();
        assert_eq!(p.base_count, 8);
        assert_eq!(s.char_shape_count(), 10);
        assert_eq!(
            p.final_ids.iter().map(|i| i.get()).collect::<Vec<_>>(),
            [0, 1, 2, 3, 4, 5, 6, 7, 7, 7]
        );
        let d = b
            .rebind_validated_document(&document(
                (0..4).map(|i| Run::text("A", CharShapeIndex::new(i))).collect(),
            ))
            .unwrap();
        assert_eq!(
            d.sections()[0].paragraphs[0]
                .runs
                .iter()
                .map(|r| r.char_shape_id.get())
                .collect::<Vec<_>>(),
            [7, 8, 9, 8]
        );
        let before = s.font_placement.clone();
        encode(&b, "A");
        encode(&b, "–");
        assert_eq!(s.font_placement, before);
        let b = bridge(vec![shape(&[(65, 65, "Latin")]), shape(&[])]);
        assert_eq!(b.style_store().char_shape_count(), 8);
        let b = bridge(vec![shape(&[]), shape(&[]), shape(&[(65, 65, "East")]), shape(&[])]);
        let d = b
            .rebind_validated_document(&document(
                (0..4).map(|i| Run::text("A", CharShapeIndex::new(i))).collect(),
            ))
            .unwrap();
        let plans = b.style_store().font_placement.as_ref().unwrap();
        assert_eq!(
            d.sections()[0].paragraphs[0]
                .runs
                .iter()
                .map(|r| plans.final_id(r.char_shape_id).unwrap().get())
                .collect::<Vec<_>>(),
            [7, 8, 7, 7]
        );
        assert_eq!(b.style_store().char_shape_count(), 10);
    }
    // 이것을 실패시키는 것: 미확정 칸의 후보 중 하나만 같으면 승인하거나 일곱 칸 보존 요구를 빼기.
    #[test]
    fn unverified_requests_preserve_seven_slots_and_diagnose_once() {
        for (c, family, warn) in [
            ('\u{a0}', "Latin", false),
            ('\u{3000}', "Base", false),
            ('\u{201f}', "Latin", true),
            ('あ', "East", true),
            ('\u{e000}', "Base", true),
            ('😀', "East", true),
        ] {
            let b = bridge(vec![shape(&[(c as u32, c as u32, family)])]);
            let out = encode(&b, &c.to_string());
            let warnings:Vec<_>=out.warnings.iter().filter(|w| matches!(w,EncodeWarning::ContentLost{kind,..} if kind=="font_slot_unverified")).collect();
            assert_eq!(warnings.len(), usize::from(warn), "{c}");
            let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
            assert_eq!(section.descendants("hp:run")[0].attr("charPrIDRef").unwrap(), "7");
        }
        let b = bridge(vec![shape(&[(0x2013, 0x2013, "East"), (0x201f, 0x201f, "Latin")])]);
        let out = encode(&b, "–‟");
        let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        let runs = section.descendants("hp:run");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].attr("charPrIDRef"), Some("7"));
        assert_eq!(runs[0].child("hp:t").text, "–‟");
        assert_eq!(out.warnings.iter().filter(|w|matches!(w,EncodeWarning::ContentLost{kind,..} if kind=="font_slot_unverified")).count(),1);
        assert!(!out
            .warnings
            .iter()
            .any(|w| matches!(w,EncodeWarning::ContentLost{kind,..} if kind=="font_split_unsafe")));
        // 이것을 실패시키는 것: 미확인 글자의 일곱 칸 보존을 없애 인접 교정을 전파하기.
        let b = bridge(vec![shape(&[(65, 65, "East"), (0x00a0, 0x00a0, "Latin")])]);
        let out = encode(&b, "A ");
        assert!(out.warnings.is_empty());
        let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        let runs = section.descendants("hp:run");
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].child("hp:t").text, "A");
        assert_eq!(runs[1].child("hp:t").children[0].name, "hp:nbSpace");
        assert_eq!(runs[1].attr("charPrIDRef"), Some("7"));
    }
    // 이것을 실패시키는 것: scalar마다 분리하거나 조이너를 안전 검사에서도 제외하기.
    #[test]
    fn shaping_sequences_and_adjacent_runs_prevent_unsafe_splits() {
        let b = bridge(vec![shape(&[(0x2013, 0x2013, "East"), (0x300c, 0x300c, "Latin")])]);
        for prefix in
            ["a\u{301}", "\u{fe0f}", "\u{200d}", "\u{200c}", "🇰🇷", "🏻", "가", "ع", "क", "א"]
        {
            let value = format!("{prefix}–「");
            let out = encode(&b, &value);
            assert!(
                out.warnings.iter().any(
                    |w| matches!(w,EncodeWarning::ContentLost{kind,..} if kind=="font_split_unsafe")
                ),
                "{prefix}"
            );
            let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
            let runs = section.descendants("hp:run");
            assert_eq!(runs.len(), 1);
            assert_eq!(runs[0].attr("charPrIDRef"), Some("7"));
            assert_eq!(runs[0].child("hp:t").text, value);
        }
        let d = b
            .rebind_validated_document(&document(vec![
                Run::text("–「", CharShapeIndex::new(0)),
                Run::text("\u{301}", CharShapeIndex::new(0)),
            ]))
            .unwrap();
        let out = HwpxEncoder::encode_with_diagnostics(
            &d,
            b.style_store(),
            &ImageStore::new(),
            Default::default(),
        )
        .unwrap();
        assert!(out
            .warnings
            .iter()
            .any(|w| matches!(w,EncodeWarning::ContentLost{kind,..} if kind=="font_split_unsafe")));
    }
    // 이것을 실패시키는 것: 메모 표시 run 대신 부모 문단의 이웃으로 조형 경계를 검사하기.
    #[test]
    fn memo_anchor_neighbors_preserve_shaping_sequences() {
        let b = bridge(vec![shape(&[(0x2013, 0x2013, "East"), (0x300c, 0x300c, "Latin")])]);
        for anchors in [
            vec![
                Run::text("–「", CharShapeIndex::new(0)),
                Run::text("\u{0301}", CharShapeIndex::new(0)),
            ],
            vec![
                Run::text("\u{0301}", CharShapeIndex::new(0)),
                Run::text("–「", CharShapeIndex::new(0)),
            ],
        ] {
            let memo = Control::memo_with_anchor(
                vec![Paragraph::with_runs(
                    vec![Run::text("memo", CharShapeIndex::new(0))],
                    ParaShapeIndex::new(0),
                )],
                anchors,
            );
            let d = b
                .rebind_validated_document(&document(vec![Run::control(
                    memo,
                    CharShapeIndex::new(0),
                )]))
                .unwrap();
            let out = HwpxEncoder::encode_with_diagnostics(
                &d,
                b.style_store(),
                &ImageStore::new(),
                Default::default(),
            )
            .unwrap();
            assert_eq!(out.warnings.iter().filter(|w|matches!(w,EncodeWarning::ContentLost{kind,..} if kind=="font_split_unsafe")).count(),1);
            let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
            let runs = section.descendants("hp:run");
            let anchor = runs
                .iter()
                .find(|r| r.children.iter().any(|t| t.name == "hp:t" && t.text == "–「"))
                .unwrap();
            assert_eq!(anchor.attr("charPrIDRef"), Some("7"));
        }
    }
    // 이것을 실패시키는 것: 표시하지 않는 메모 anchor 컨트롤에도 글꼴 조각을 준비하기.
    #[test]
    fn omitted_memo_anchor_controls_do_not_prepare_font_fragments() {
        let b = bridge(vec![shape(&[(0x2013, 0x2013, "East")])]);
        let memo = Control::memo_with_anchor(
            vec![Paragraph::with_runs(
                vec![Run::text("memo", CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            vec![Run::control(
                Control::hyperlink("–", "https://example.org"),
                CharShapeIndex::new(0),
            )],
        );
        let d = b
            .rebind_validated_document(&document(vec![Run::control(memo, CharShapeIndex::new(0))]))
            .unwrap();
        let mut projection = prepare(&d, b.style_store()).unwrap();
        assert!(!projection.changed());
        assert!(projection.warnings.is_empty());
        assert!(projection.finish().is_ok());
        let mut store = b.style_store().clone();
        projection.intern(&mut store).unwrap();
        assert_eq!(store.char_shape_count(), b.style_store().char_shape_count());
    }

    // 이것을 실패시키는 것: 링크를 조각마다 새로 만들거나 여러 charPr가 필요한 필드를 덮어쓰기.
    #[test]
    fn fields_keep_one_boundary_pair_and_use_only_single_shape_corrections() {
        let b = bridge(vec![shape(&[(0x2013, 0x2013, "East"), (0x300c, 0x300c, "Latin")])]);
        for (text, warning) in [("A–", false), ("–「", true)] {
            let d = b
                .rebind_validated_document(&document(vec![Run::control(
                    Control::hyperlink(text, "https://example.org"),
                    CharShapeIndex::new(0),
                )]))
                .unwrap();
            let out = HwpxEncoder::encode_with_diagnostics(
                &d,
                b.style_store(),
                &ImageStore::new(),
                Default::default(),
            )
            .unwrap();
            let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
            assert_eq!(section.descendants("hp:fieldBegin").len(), 1);
            assert_eq!(section.descendants("hp:fieldEnd").len(), 1);
            let runs = section.descendants("hp:run");
            assert_eq!(runs.len(), 2);
            let field = runs.iter().find(|r| !r.descendants("hp:fieldBegin").is_empty()).unwrap();
            assert_eq!(
                field.children.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
                ["hp:ctrl", "hp:t", "hp:ctrl"]
            );
            assert_eq!(field.attr("charPrIDRef").unwrap() == "7", warning);
            assert_eq!(out.warnings.iter().filter(|w| matches!(w,EncodeWarning::ContentLost{kind,reason,..} if kind=="font_split_unsafe" && reason=="field_requires_multiple_char_pr")).count(),usize::from(warning));
        }
    }
    // 이것을 실패시키는 것: 계획 없는 store를 추정 합치거나 실제 꼬리 항목을 직렬화에서 제외하기.
    #[test]
    fn registry_round_trip_rebuilds_plans_but_store_round_trip_keeps_projection_only() {
        let r = registry(vec![shape(&[]), shape(&[(0x2013, 0x2013, "East")])]);
        let restored: StyleRegistry =
            serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        let b = HwpxRegistryBridge::from_registry(&r).unwrap();
        let c = HwpxRegistryBridge::from_registry(&restored).unwrap();
        let source = document(vec![
            Run::text("A", CharShapeIndex::new(1)),
            Run::text("–", CharShapeIndex::new(1)),
        ]);
        let d = b.rebind_validated_document(&source).unwrap();
        let source: Document<hwpforge_core::Draft> =
            serde_json::from_str(&serde_json::to_string(&source).unwrap()).unwrap();
        let e = c.rebind_validated_document(&source.validate().unwrap()).unwrap();
        let direct = HwpxEncoder::encode(&d, b.style_store(), &ImageStore::new()).unwrap();
        assert_eq!(direct, HwpxEncoder::encode(&e, c.style_store(), &ImageStore::new()).unwrap());
        let store: HwpxStyleStore =
            serde_json::from_str(&serde_json::to_string(b.style_store()).unwrap()).unwrap();
        assert!(store.font_placement.is_none());
        assert_eq!(
            store.iter_char_shapes().collect::<Vec<_>>(),
            b.style_store().iter_char_shapes().collect::<Vec<_>>()
        );
        let d: Document<hwpforge_core::Draft> =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        let d = d.validate().unwrap();
        let serialized = HwpxEncoder::encode(&d, &store, &ImageStore::new()).unwrap();
        assert_ne!(
            part(&direct, "Contents/section0.xml"),
            part(&serialized, "Contents/section0.xml")
        );
        crate::HwpxDecoder::decode(&serialized).unwrap();
        let no_plan = bridge(vec![shape(&[])]);
        let direct = encode(&no_plan, "plain");
        let restored: HwpxStyleStore =
            serde_json::from_str(&serde_json::to_string(no_plan.style_store()).unwrap()).unwrap();
        let d = no_plan
            .rebind_validated_document(&document(vec![Run::text("plain", CharShapeIndex::new(0))]))
            .unwrap();
        assert_eq!(direct.bytes, HwpxEncoder::encode(&d, &restored, &ImageStore::new()).unwrap());
    }
    // 이것을 실패시키는 것: 계획 뒤 모양 수나 값이 바뀌어도 그대로 출력하기.
    #[test]
    fn changed_character_definitions_are_rejected_before_output() {
        let b = bridge(vec![shape(&[]), shape(&[(65, 65, "East")])]);
        let d = b
            .rebind_validated_document(&document(vec![Run::text("A", CharShapeIndex::new(1))]))
            .unwrap();
        for mutate in [false, true] {
            let mut store = b.style_store().clone();
            if mutate {
                store.char_shape_mut(CharShapeIndex::new(7)).unwrap().bold = true;
            } else {
                store.push_char_shape(HwpxCharShape::default());
            }
            assert!(matches!(
                HwpxEncoder::encode(&d, &store, &ImageStore::new()),
                Err(crate::HwpxError::InvalidStructure { .. })
            ));
        }
    }
    // 이것을 실패시키는 것: 준비된 조각을 두 번 소비하거나 한 번도 소비하지 않고 성공하기.
    #[test]
    fn fragment_ledger_requires_exact_original_paths_and_single_consumption() {
        let b = bridge(vec![shape(&[(0x2013, 0x2013, "East")])]);
        let d = b
            .rebind_validated_document(&document(vec![Run::text("–", CharShapeIndex::new(0))]))
            .unwrap();
        let mut projection = prepare(&d, b.style_store()).unwrap();
        let key = vec![PathSeg::Section(0), PathSeg::BodyParagraph(0), PathSeg::Run(0)];
        assert!(projection.finish().is_err());
        assert!(projection.take(&[PathSeg::Section(1)]).unwrap().is_none());
        assert!(projection.take(&key).unwrap().is_some());
        assert!(projection.take(&key).is_err());
        assert!(projection.finish().is_ok());
    }
    // 이것을 실패시키는 것: 스타일을 잠정 참조로 저장하거나 최종 파생 ID를 다시 기본 ID로 치환하기.
    #[test]
    fn styles_use_final_definitions_while_nested_glyphs_keep_original_run_keys() {
        use hwpforge_core::{Table, TableCell, TableRow};
        let mut r = registry(vec![
            shape(&[]),
            shape(&[(0x2013, 0x2013, "East"), (0x300c, 0x300c, "Latin")]),
        ]);
        let style = r
            .register_style(
                "ranged".into(),
                CharShapeIndex::new(1),
                ParaShapeIndex::new(0),
                FontIndex::new(0),
            )
            .unwrap();
        let b = HwpxRegistryBridge::from_registry(&r).unwrap();
        let styled = b.style_store().styles.iter().find(|s| s.name == "ranged").unwrap();
        assert_eq!(styled.char_pr_id_ref, 7);
        let restored: HwpxStyleStore =
            serde_json::from_str(&serde_json::to_string(b.style_store()).unwrap()).unwrap();
        assert_eq!(restored.styles.iter().find(|s| s.name == "ranged").unwrap().char_pr_id_ref, 7);
        let leaf = Paragraph::with_runs(
            vec![Run::text("–", CharShapeIndex::new(1))],
            ParaShapeIndex::new(0),
        );
        let mut p = Paragraph::with_runs(
            vec![
                Run::text("–「", CharShapeIndex::new(1)),
                Run::table(
                    Table::new(vec![TableRow::new(vec![TableCell::new(
                        vec![leaf.clone()],
                        HwpUnit::new(2000).unwrap(),
                    )])]),
                    CharShapeIndex::new(1),
                ),
                Run::control(Control::footnote(vec![leaf.clone()]), CharShapeIndex::new(1)),
                Run::control(Control::endnote(vec![leaf.clone()]), CharShapeIndex::new(1)),
                Run::control(
                    Control::text_box(
                        vec![leaf.clone()],
                        HwpUnit::new(2000).unwrap(),
                        HwpUnit::new(2000).unwrap(),
                    ),
                    CharShapeIndex::new(1),
                ),
                Run::control(
                    Control::memo_with_anchor(
                        vec![leaf],
                        vec![Run::text("–", CharShapeIndex::new(1))],
                    ),
                    CharShapeIndex::new(1),
                ),
            ],
            ParaShapeIndex::new(0),
        )
        .with_style(style);
        p.end_char_shape = Some(CharShapeIndex::new(1));
        let mut d = Document::new();
        d.add_section(Section::with_paragraphs(vec![p], Default::default()));
        let d = b.rebind_validated_document(&d.validate().unwrap()).unwrap();
        assert_eq!(d.sections()[0].paragraphs[0].runs[0].char_shape_id.get(), 8);
        let out = HwpxEncoder::encode(&d, b.style_store(), &ImageStore::new()).unwrap();
        let header = Element::parse(&part(&out, "Contents/header.xml"));
        let section = Element::parse(&part(&out, "Contents/section0.xml"));
        let shapes = header.descendants("hh:charPr");
        assert_eq!(shapes.len(), 10);
        let paragraphs = section.descendants("hp:p");
        assert_eq!(
            paragraphs[0]
                .children
                .iter()
                .rfind(|e| e.name == "hp:run")
                .unwrap()
                .attr("charPrIDRef")
                .unwrap(),
            "7"
        );
        let mut corrected = 0;
        for run in section.descendants("hp:run") {
            if run.children.iter().any(|t| t.name == "hp:t" && t.text == "–") {
                assert_eq!(run.attr("charPrIDRef").unwrap(), "8");
                let font = shapes[8].child("hh:fontRef");
                assert_eq!(font.attr("symbol"), Some("2"));
                corrected += 1;
            }
        }
        assert_eq!(corrected, 7);
    }
    // 이것을 실패시키는 것: base 인코딩이 계획을 지운 뒤 unchanged 경로로 빠져나가기.
    #[test]
    fn pending_plans_are_rejected_before_base_fast_path() {
        let plain = bridge(vec![shape(&[])]);
        let base = encode(&plain, "A");
        let pending = bridge(vec![shape(&[(65, 65, "Latin")])]);
        let d = pending
            .rebind_validated_document(&document(vec![Run::text("A", CharShapeIndex::new(0))]))
            .unwrap();
        assert!(matches!(
            HwpxEncoder::encode_with_base(
                &base.bytes,
                &d,
                pending.style_store(),
                &ImageStore::new(),
                Default::default()
            ),
            Err(crate::HwpxError::InvalidStructure { .. })
        ));
    }

    // 이것을 실패시키는 것: 필드 안 글자를 분리하거나 밖까지 유보하거나 다른 문서 사본에서 보호 주소를 수집하기.
    #[test]
    fn retained_fields_protect_their_text_across_paragraphs() {
        use hwpforge_core::control::{FieldBoundary, FieldStart};
        let b = bridge(vec![shape(&[(0x2013, 0x2013, "East"), (0x300c, 0x300c, "Latin")])]);
        let mut start = FieldStart::default();
        start.id = "7".into();
        start.kind = "FORMULA".into();
        let cs = CharShapeIndex::new(0);
        let a = Paragraph::with_runs(
            vec![
                Run::control(
                    Control::FieldBoundary { boundary: FieldBoundary::Start(Box::new(start)) },
                    cs,
                ),
                Run::text("–「", cs),
            ],
            ParaShapeIndex::new(0),
        );
        let z = Paragraph::with_runs(
            vec![
                Run::text("–「", cs),
                Run::control(
                    Control::FieldBoundary {
                        boundary: FieldBoundary::End {
                            begin_id: "7".into(),
                            field_id: String::new(),
                        },
                    },
                    cs,
                ),
                Run::text("–「", cs),
            ],
            ParaShapeIndex::new(0),
        );
        let mut d = Document::new();
        d.add_section(Section::with_paragraphs(vec![a, z], Default::default()));
        let d = b.rebind_validated_document(&d.validate().unwrap()).unwrap();
        let out = HwpxEncoder::encode_with_diagnostics(
            &d,
            b.style_store(),
            &ImageStore::new(),
            Default::default(),
        )
        .unwrap();
        assert_eq!(out.warnings.iter().filter(|w|matches!(w,EncodeWarning::ContentLost{reason,..} if reason=="retained_field_boundary")).count(),2);
        let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        assert_eq!(section.descendants("hp:fieldBegin").len(), 1);
        assert_eq!(section.descendants("hp:fieldEnd").len(), 1);
        let values: Vec<_> = section
            .descendants("hp:run")
            .iter()
            .filter_map(|r| {
                r.children
                    .iter()
                    .find(|t| t.name == "hp:t" && !t.text.is_empty())
                    .map(|t| (t.text.clone(), r.attr("charPrIDRef").unwrap().to_string()))
            })
            .collect();
        assert_eq!(
            values,
            vec![
                ("–「".into(), "7".into()),
                ("–「".into(), "7".into()),
                ("–".into(), "8".into()),
                ("「".into(), "9".into())
            ]
        );
    }
    fn measured_document(
        text: &str,
        ranges: &[(u32, u32, &str)],
        bold: bool,
        italic: bool,
    ) -> (Document<Validated>, HwpxStyleStore) {
        measured_document_with(text, ranges, bold, italic, |_, _| {})
    }
    fn measured_document_with(
        text: &str,
        ranges: &[(u32, u32, &str)],
        bold: bool,
        italic: bool,
        edit: impl FnOnce(&mut CharShape, &mut CharShape),
    ) -> (Document<Validated>, HwpxStyleStore) {
        let mut partial = PartialCharShape::default();
        partial.font = Some("맑은 고딕".into());
        partial.font_latin = Some("Cambria".into());
        partial.font_east_asian = Some("맑은 고딕".into());
        partial.size = Some(HwpUnit::new(1000).unwrap());
        let mut body = partial.resolve("body").unwrap();
        body.font_ranges =
            ranges.iter().map(|&(a, b, f)| FontFamilyRange::new(a, b, f.into()).unwrap()).collect();
        body.bold = bold;
        body.italic = italic;
        let mut mark = body.clone();
        mark.font_ranges.clear();
        mark.size = HwpUnit::new(1600).unwrap();
        edit(&mut body, &mut mark);
        let mut registry = StyleRegistry::with_fonts(
            ["맑은 고딕", "Cambria", "Calibri", "Unknown"]
                .map(|family| FontId::new(family).unwrap())
                .to_vec(),
        );
        registry.char_shapes = vec![body, mark];
        let mut para = hwpforge_blueprint::style::ParaShape::default();
        para.line_spacing_value = 100.;
        registry.para_shapes.push(para);
        let bridge = HwpxRegistryBridge::from_registry_for_import(&registry, Default::default())
            .unwrap()
            .value;
        let mut paragraph = Paragraph::with_runs(
            vec![Run::text(text, CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        );
        paragraph.end_char_shape = Some(CharShapeIndex::new(1));
        let mut document = Document::new();
        document.set_layout_profile(hwpforge_core::LayoutProfile::WordCompatible);
        document.add_section(Section::with_paragraphs(vec![paragraph], Default::default()));
        (
            bridge.rebind_validated_document(&document.validate().unwrap()).unwrap(),
            bridge.style_store().clone(),
        )
    }
    fn paragraph_spacing(header: &Element, paragraph: &Element) -> i32 {
        let shape = header
            .descendants("hh:paraPr")
            .into_iter()
            .find(|shape| shape.attr("id") == paragraph.attr("paraPrIDRef"))
            .unwrap();
        shape.descendants("hh:lineSpacing")[0].attr("value").unwrap().parse().unwrap()
    }
    // 이것을 실패시키는 것: 기호의 출력 배치를 무시하거나 마지막 파생 글자를 끝 표시 공급자로 승격.
    #[test]
    fn placed_symbols_share_spacing_while_the_source_shape_supplies_the_end() {
        let (document, store) =
            measured_document("A–", &[(0x2013, 0x2013, "Cambria")], false, false);
        let source = document.sections()[0].paragraphs[0].runs[0].char_shape_id;
        let outcome = HwpxEncoder::encode_with_diagnostics(
            &document,
            &store,
            &ImageStore::new(),
            Default::default(),
        )
        .unwrap();
        let header = Element::parse(&part(&outcome.bytes, "Contents/header.xml"));
        let section = Element::parse(&part(&outcome.bytes, "Contents/section0.xml"));
        let paragraph = section.descendants("hp:p")[0];
        assert_eq!(paragraph_spacing(&header, paragraph), 87);
        let runs: Vec<_> =
            paragraph.children.iter().filter(|child| child.name == "hp:run").collect();
        assert_eq!(runs.len(), 2);
        assert_ne!(runs[0].attr("charPrIDRef"), runs[1].attr("charPrIDRef"));
        assert_eq!(runs[1].attr("charPrIDRef").unwrap(), source.get().to_string());
        let shape = header
            .descendants("hh:charPr")
            .into_iter()
            .find(|shape| shape.attr("id") == runs[0].attr("charPrIDRef"))
            .unwrap();
        let fonts = shape.child("hh:fontRef");
        assert_eq!(fonts.attr("symbol"), fonts.attr("latin"));
    }
    // 이것을 실패시키는 것: 글자마다 그 글자의 배치 행을 앞에서부터 찾음.
    #[test]
    fn bounded_width_finds_each_placement_row_without_scanning_the_run() {
        let text = "a À ".repeat(256);
        let (document, store) = measured_document(&text, &[(0xc0, 0xff, "Calibri")], false, false);
        let projection = prepare(&document, &store).unwrap();
        let path = [PathSeg::Section(0), PathSeg::BodyParagraph(0)];
        let mut key = path.to_vec();
        key.push(PathSeg::Run(0));
        assert_eq!(projection.placements(&key).unwrap().len(), 513);
        crate::work::WORK.set(0);
        let spacing = crate::word_line_spacing::bounded::candidate(
            &document.sections()[0].paragraphs[0],
            &store,
            None,
            1 << 40,
            Some((&projection, &path)),
        );
        // Cambria alone gives 87; the Calibri rows lower it.
        assert_eq!(spacing, Some(85));
        // A binary search of 513 rows compares eleven times for each of the 1,024 characters.
        assert_eq!(crate::work::WORK.get(), 1024 * 11);
    }
    // 이것을 실패시키는 것: cmap에 있는 새 기호를 유보하거나 없는 기호를 높이에 승인.
    #[test]
    fn placed_glyph_height_follows_regular_cmap_coverage() {
        for (text, scalar, expected) in
            [("A‒", 0x2012, 87), ("Aγ", 0x03b3, 87), ("A‣", 0x2023, 100)]
        {
            let (document, store) =
                measured_document(text, &[(scalar, scalar, "Cambria")], false, false);
            let bytes = HwpxEncoder::encode(&document, &store, &ImageStore::new()).unwrap();
            let header = Element::parse(&part(&bytes, "Contents/header.xml"));
            let section = Element::parse(&part(&bytes, "Contents/section0.xml"));
            assert_eq!(
                paragraph_spacing(&header, section.descendants("hp:p")[0]),
                expected,
                "{text}"
            );
        }
    }
    // 이것을 실패시키는 것: coverage 교집합에서 HANJA 칸 제외를 제거.
    #[test]
    fn changed_hanja_placement_keeps_height_unqualified() {
        let (document, store) = measured_document_with(
            "漢",
            &[(0x6f22, 0x6f22, "맑은 고딕")],
            false,
            false,
            |body, _| {
                body.font_east_asian = Some("Cambria".into());
            },
        );
        let projection = prepare(&document, &store).unwrap();
        let key = vec![PathSeg::Section(0), PathSeg::BodyParagraph(0), PathSeg::Run(0)];
        let rows = projection.placements(&key).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].changed);
        assert_eq!(rows[0].slot, 2);
        assert!(!rows[0].eligible);
        let source = document.sections()[0].paragraphs[0].runs[0].char_shape_id;
        assert!(placed_metrics(&store, store.char_shape(source).unwrap(), &rows[0]).is_none());
        let bytes = HwpxEncoder::encode(&document, &store, &ImageStore::new()).unwrap();
        let header = Element::parse(&part(&bytes, "Contents/header.xml"));
        let section = Element::parse(&part(&bytes, "Contents/section0.xml"));
        let paragraph = section.descendants("hp:p")[0];
        assert_eq!(paragraph_spacing(&header, paragraph), 100);
        let run = paragraph.children.iter().find(|child| child.name == "hp:run").unwrap();
        let shape = header
            .descendants("hh:charPr")
            .into_iter()
            .find(|shape| shape.attr("id") == run.attr("charPrIDRef"))
            .unwrap();
        let hanja = header
            .descendants("hh:fontface")
            .into_iter()
            .find(|face| face.attr("lang") == Some("HANJA"))
            .unwrap();
        let font = hanja
            .children
            .iter()
            .find(|font| font.attr("id") == shape.child("hh:fontRef").attr("hanja"))
            .unwrap();
        assert_eq!(font.attr("face"), Some("맑은 고딕"));
    }
    // 이것을 실패시키는 것: 이름만으로 coverage를 승인하거나 bold/italic의 기호 지표를 regular로 확대.
    // 비양수 높이·수직 위치·상대 크기·offset 또는 혼합 face를 승인.
    #[test]
    fn placed_metrics_refuse_unmeasured_coverage_faces_and_mixed_families() {
        for (text, ranges, bold, italic) in [
            ("–", vec![(0x2013, 0x2013, "Calibri")], false, false),
            ("–", vec![(0x2013, 0x2013, "Unknown")], false, false),
            ("–", vec![(0x2013, 0x2013, "Cambria")], true, false),
            ("–", vec![(0x2013, 0x2013, "Cambria")], false, true),
            ("漢", vec![(0x6f22, 0x6f22, "Cambria")], false, false),
            ("A–", vec![(0x41, 0x41, "맑은 고딕"), (0x2013, 0x2013, "Cambria")], false, false),
        ] {
            let (document, store) = measured_document(text, &ranges, bold, italic);
            let outcome = HwpxEncoder::encode(&document, &store, &ImageStore::new()).unwrap();
            let header = Element::parse(&part(&outcome, "Contents/header.xml"));
            let section = Element::parse(&part(&outcome, "Contents/section0.xml"));
            assert_eq!(
                paragraph_spacing(&header, section.descendants("hp:p")[0]),
                100,
                "{text}/{ranges:?}/{bold}/{italic}"
            );
        }

        use hwpforge_foundation::VerticalPosition;
        for (size, vertical, relative, offset) in [
            (0, VerticalPosition::Normal, 100, 0),
            (1000, VerticalPosition::Superscript, 100, 0),
            (1000, VerticalPosition::Normal, 99, 0),
            (1000, VerticalPosition::Normal, 100, 1),
        ] {
            let (document, store) = measured_document_with(
                "–",
                &[(0x2013, 0x2013, "Cambria")],
                false,
                false,
                |body, _| {
                    body.size = HwpUnit::new(size).unwrap();
                    body.vertical_position = vertical;
                    body.rel_sz = relative;
                    body.offset = offset;
                },
            );
            let mut draft: Document<hwpforge_core::Draft> =
                serde_json::from_value(serde_json::to_value(document).unwrap()).unwrap();
            draft.sections_mut()[0].paragraphs[0].end_char_shape = None;
            let outcome =
                HwpxEncoder::encode(&draft.validate().unwrap(), &store, &ImageStore::new())
                    .unwrap();
            let header = Element::parse(&part(&outcome, "Contents/header.xml"));
            let section = Element::parse(&part(&outcome, "Contents/section0.xml"));
            assert_eq!(paragraph_spacing(&header, section.descendants("hp:p")[0]), 100);
        }
        let (document, store) = measured_document_with(
            "A–",
            &[(0x2013, 0x2013, "Cambria")],
            false,
            false,
            |_, mark| {
                mark.size = HwpUnit::new(1000).unwrap();
                mark.bold = true;
            },
        );
        let mut draft: Document<hwpforge_core::Draft> =
            serde_json::from_value(serde_json::to_value(document).unwrap()).unwrap();
        let p = &mut draft.sections_mut()[0].paragraphs[0];
        p.runs = vec![
            Run::text("A", p.end_char_shape.unwrap()),
            Run::text("–", p.runs[0].char_shape_id),
        ];
        p.end_char_shape = None;
        let outcome =
            HwpxEncoder::encode(&draft.validate().unwrap(), &store, &ImageStore::new()).unwrap();
        let header = Element::parse(&part(&outcome, "Contents/header.xml"));
        let section = Element::parse(&part(&outcome, "Contents/section0.xml"));
        assert_eq!(paragraph_spacing(&header, section.descendants("hp:p")[0]), 100);
    }
    // 이것을 실패시키는 것: 부속의 배치를 생략하거나 부속 문단에 본문 배수를 적용.
    #[test]
    fn ancillary_symbols_keep_their_placement_without_body_spacing() {
        use hwpforge_core::section::HeaderFooter;
        use hwpforge_foundation::ApplyPageType;
        let (document, store) =
            measured_document("A–", &[(0x2013, 0x2013, "Cambria")], false, false);
        let mut draft: Document<hwpforge_core::Draft> =
            serde_json::from_value(serde_json::to_value(&document).unwrap()).unwrap();
        let paragraph = draft.sections()[0].paragraphs[0].clone();
        for apply in [ApplyPageType::Both, ApplyPageType::Even, ApplyPageType::Odd] {
            draft.sections_mut()[0].headers.push(HeaderFooter::new(vec![paragraph.clone()], apply));
            draft.sections_mut()[0].footers.push(HeaderFooter::new(vec![paragraph.clone()], apply));
        }
        let outcome =
            HwpxEncoder::encode(&draft.validate().unwrap(), &store, &ImageStore::new()).unwrap();
        let header = Element::parse(&part(&outcome, "Contents/header.xml"));
        let section = Element::parse(&part(&outcome, "Contents/section0.xml"));
        assert_eq!(paragraph_spacing(&header, section.descendants("hp:p")[0]), 87);
        for container in
            section.descendants("hp:header").into_iter().chain(section.descendants("hp:footer"))
        {
            let paragraph = container.descendants("hp:p")[0];
            assert_eq!(paragraph_spacing(&header, paragraph), 100);
            let run = paragraph.children.iter().find(|child| child.name == "hp:run").unwrap();
            let shape = header
                .descendants("hh:charPr")
                .into_iter()
                .find(|shape| shape.attr("id") == run.attr("charPrIDRef"))
                .unwrap();
            assert_eq!(
                shape.child("hh:fontRef").attr("symbol"),
                shape.child("hh:fontRef").attr("latin")
            );
        }
    }
    // 이것을 실패시키는 것: 번호 문맥을 LATIN에 고정하거나 marker 참조를 glyph 준비 전에 변환.
    // 준비 결과의 누락·중복 소비를 허용하거나 두 자리 폭을 한 자리 폭으로 계산.
    #[test]
    fn decimal_marker_placement_uses_its_digits_and_suffix_in_output_order() {
        use hwpforge_blueprint::{ListMarkerAlign, ListMarkerLayout, ListTextStart};
        use hwpforge_foundation::{HeadingType, NumberFormatType};
        for ((start, explicit), template) in [1, 9, 10, 99]
            .into_iter()
            .flat_map(|start| [true, false].map(move |explicit| (start, explicit)))
            .flat_map(|pair| ["^1.", "(^1)."].map(move |template| (pair, template)))
        {
            let (document, mut store) = measured_document(
                "A–",
                &[
                    (0x28, 0x29, "맑은 고딕"),
                    (0x2e, 0x2e, "맑은 고딕"),
                    (0x30, 0x39, "맑은 고딕"),
                    (0x2013, 0x2013, "Cambria"),
                ],
                false,
                false,
            );
            let p = &document.sections()[0].paragraphs[0];
            let number = store.numbering_count() as u32 + 1;
            store.push_numbering(hwpforge_core::NumberingDef {
                id: number,
                start: 1,
                levels: vec![hwpforge_core::ParaHead {
                    start,
                    level: 1,
                    num_format: NumberFormatType::Digit,
                    text: template.into(),
                    checkable: false,
                }],
            });
            let para = store.para_shape_mut(p.para_shape_id).unwrap();
            para.heading_type = HeadingType::Number;
            para.heading_id_ref = number;
            para.heading_level = 0;
            let mut layout = ListMarkerLayout::new(
                ListMarkerAlign::Right,
                ListTextStart::FromAnchor(HwpUnit::new(800).unwrap()),
            )
            .unwrap();
            layout.char_shape = explicit.then_some(p.runs[0].char_shape_id);
            store.list_marker_layouts.insert(p.para_shape_id.get() as u32, layout);
            let fonts = prepare(&document, &store).unwrap();
            let path = vec![PathSeg::Section(0), PathSeg::BodyParagraph(0)];
            let marker = fonts.marker(&path).unwrap();
            assert_eq!(marker.metrics(&store).unwrap().0, "맑은 고딕");
            assert_eq!(
                marker.shape.font_ref.latin,
                store.char_shape(p.runs[0].char_shape_id).unwrap().font_ref.symbol
            );
            let final_document = HwpxRegistryBridge::final_document(
                &document,
                &store,
                store.font_placement.as_ref().unwrap().final_ids.clone(),
            )
            .unwrap();
            let mut final_store = store.clone();
            final_store.finalize_font_placement().unwrap();
            for authorized in [true, false] {
                let mut source = final_store.clone();
                if !authorized {
                    source.imported_percentages.clear();
                    source.imported_paragraph_marks = false;
                }
                let (output, mut paragraphs) = crate::word_paragraph_mark::prepare_placed(
                    &final_document,
                    &source,
                    Some(&fonts),
                )
                .unwrap();
                assert!(paragraphs.marker(&path).is_some());
                assert!(paragraphs.finish().is_err());
                let final_p = &final_document.sections()[0].paragraphs[0];
                let (_, position) = paragraphs.output(final_p, &path).unwrap();
                let shape = output.para_shape(position).unwrap();
                assert_eq!(shape.line_spacing, if authorized { 87 } else { 100 });
                assert_eq!(
                    crate::paragraph_measure::parts(shape.spacing_before).0,
                    if authorized { 338 } else { 0 }
                );
                paragraphs.finish().unwrap();
                assert!(paragraphs.output(final_p, &path).is_err());
            }
            let outcome = HwpxEncoder::encode(&document, &store, &ImageStore::new()).unwrap();
            let header = Element::parse(&part(&outcome, "Contents/header.xml"));
            let numbering = header
                .descendants("hh:numbering")
                .into_iter()
                .find(|definition| definition.attr("id") == Some(number.to_string().as_str()))
                .unwrap();
            let head = numbering.descendants("hh:paraHead")[0];
            assert_eq!(head.attr("start"), Some(start.to_string().as_str()));
            assert_eq!(head.text, template);
            assert_eq!(
                head.attr("widthAdjust"),
                Some(if start < 10 || template != "^1." { "0" } else { "322" })
            );
            let shape = header
                .descendants("hh:charPr")
                .into_iter()
                .find(|shape| shape.attr("id") == head.attr("charPrIDRef"))
                .unwrap();
            assert_eq!(
                shape.child("hh:fontRef").attr("latin"),
                shape.child("hh:fontRef").attr("symbol")
            );
        }
    }
}
