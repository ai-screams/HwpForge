//! Output-only selection of imported paragraph-end formatting.
//! One decision from the original style store determines the emitted end mark,
//! percentage spacing, and numbered-paragraph space-before addition. Only changed
//! results are retained by paragraph path; an absent result preserves the source
//! output. The rise supplied by a replaced mark is retained in space before, less
//! Hancom's marker-box growth at the output percentage. An unrepresentable addition
//! cancels end-mark replacement and percentage correction together. The line-height
//! model is calibrated to font versions measured with Hancom on macOS. A dominant
//! number box can leave a local baseline difference while preserving advance;
//! marker-box growth is not subtracted from existing space before when no end mark
//! is replaced, so a repeated advance difference can remain. In the list ledger's
//! approximation path, the first use supplies the shared head. Later uses retain
//! their requested marker's rise, and the existing marker-conflict warning reports
//! that approximation.
use crate::{
    EncodeWarning, HwpxCharShape, HwpxError, HwpxResult, HwpxStyleStore, ParagraphPath, PathSeg,
};
use hwpforge_core::{Document, LayoutProfile, Paragraph, RunContent, Validated};
use hwpforge_foundation::{
    CharShapeIndex, HeadingType, HwpUnit, NumberFormatType, ParaShapeIndex, VerticalPosition,
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
};
type Key = (usize, i32, Option<MarkerProjection>);

#[derive(Debug, PartialEq, Eq)]
enum Tail {
    Text(CharShapeIndex),
    EmptyParagraph,
    EmptyLastLine,
    Ambiguous,
}
fn paragraph_tail(p: &Paragraph) -> Tail {
    for run in p.runs.iter().rev() {
        let RunContent::Text(text) = &run.content else { return Tail::Ambiguous };
        let Some(c) = text.chars().next_back() else { continue };
        return if matches!(c, '\n' | '\r') {
            Tail::EmptyLastLine
        } else if c.is_whitespace() || c.is_control() {
            Tail::Ambiguous
        } else {
            Tail::Text(run.char_shape_id)
        };
    }
    Tail::EmptyParagraph
}
pub(crate) fn compatible(body: &HwpxCharShape, mark: &HwpxCharShape) -> bool {
    // Exhaustive classification: new character fields require a policy here.
    let HwpxCharShape {
        font_ref,
        height: _,
        text_color: _,
        shade_color: _,
        bold: _,
        italic: _,
        underline_type: _,
        underline_shape: _,
        underline_color: _,
        strikeout_shape: _,
        strikeout_color: _,
        vertical_position,
        outline_type,
        shadow,
        emboss_type,
        engrave_type,
        emphasis,
        ratio,
        spacing,
        rel_sz,
        char_offset,
        use_kerning,
        use_font_space,
        border_fill_id,
    } = mark;
    *font_ref == body.font_ref
        && *vertical_position == VerticalPosition::Normal
        && body.vertical_position == VerticalPosition::Normal
        && *rel_sz == 100
        && body.rel_sz == 100
        && *char_offset == 0
        && body.char_offset == 0
        && *outline_type == body.outline_type
        && *shadow == body.shadow
        && *emboss_type == body.emboss_type
        && *engrave_type == body.engrave_type
        && *emphasis == body.emphasis
        && *ratio == body.ratio
        && *spacing == body.spacing
        && *use_kerning == body.use_kerning
        && *use_font_space == body.use_font_space
        && *border_fill_id == body.border_fill_id
}
pub(crate) fn output_end_char_shape(
    p: &Paragraph,
    store: &HwpxStyleStore,
    profile: LayoutProfile,
) -> HwpxResult<Option<CharShapeIndex>> {
    let Some(original) = p.end_char_shape else { return Ok(None) };
    if !store.imported_paragraph_marks || profile != LayoutProfile::WordCompatible {
        return Ok(Some(original));
    }
    // The same paraPr heading drives marker emission. Preserve even an outline
    // with uncertain marker semantics so its source end run can supply the height.
    if store.para_shape(p.para_shape_id)?.heading_type != HeadingType::None {
        return Ok(Some(original));
    }
    replacement(p, store)
}
fn replacement(p: &Paragraph, store: &HwpxStyleStore) -> HwpxResult<Option<CharShapeIndex>> {
    let Some(original) = p.end_char_shape else { return Ok(None) };
    let Tail::Text(id) = paragraph_tail(p) else { return Ok(Some(original)) };
    let body = store.char_shape(id)?;
    let mark = store.char_shape(original)?;
    if body.height.as_i32() <= 0 || mark.height <= body.height || !compatible(body, mark) {
        return Ok(Some(original));
    }
    for run in &p.runs {
        if let RunContent::Text(text) = &run.content {
            if !text.is_empty() && store.char_shape(run.char_shape_id)?.height >= mark.height {
                return Ok(Some(original));
            }
        }
    }
    Ok(Some(id))
}
fn plain(shape: &HwpxCharShape) -> bool {
    !shape.bold
        && !shape.italic
        && shape.vertical_position == VerticalPosition::Normal
        && shape.rel_sz == 100
        && shape.char_offset == 0
        && shape.height.as_i32() > 0
}
fn font<'a>(store: &'a HwpxStyleStore, lang: &str, index: usize) -> Option<&'a str> {
    Some(store.iter_fonts().filter(|f| f.lang == lang).nth(index)?.face_name.as_str())
}
pub(crate) struct TextFacts<'a> {
    pub(crate) text: String,
    pub(crate) all_text: bool,
    pub(crate) ascii: bool,
    pub(crate) identity: Option<(&'a str, i32, crate::word_line_spacing::FontMetrics)>,
    pub(crate) last_body: Option<&'a HwpxCharShape>,
    plain: bool,
    uniform: bool,
    all_scripts: bool,
}
impl<'a> TextFacts<'a> {
    fn collect(p: &Paragraph, store: &'a HwpxStyleStore) -> Self {
        let mut text = String::new();
        let mut all_text = true;
        for run in &p.runs {
            if let RunContent::Text(value) = &run.content {
                text.push_str(value);
            } else {
                all_text = false;
            }
        }
        let ascii = text.chars().all(|c| (' '..='~').contains(&c) || c == '\n');
        let mut facts = Self {
            text,
            all_text,
            ascii,
            identity: None,
            last_body: None,
            plain: true,
            uniform: true,
            all_scripts: true,
        };
        let mut uniform = true;
        for run in &p.runs {
            if !matches!(&run.content, RunContent::Text(text) if !text.is_empty()) {
                continue;
            }
            let Some(shape) = store.char_shape(run.char_shape_id).ok() else {
                uniform = false;
                continue;
            };
            facts.last_body = Some(shape);
            facts.plain &= plain(shape);
            let Some(current) = crate::word_line_spacing::text_shape(store, shape) else {
                uniform = false;
                continue;
            };
            if facts.identity.is_some_and(|previous| previous != current) {
                uniform = false;
            }
            facts.identity = Some(current);
            if !ascii {
                let refs = &shape.font_ref;
                facts.all_scripts &= [
                    ("HANGUL", refs.hangul),
                    ("HANJA", refs.hanja),
                    ("JAPANESE", refs.japanese),
                    ("OTHER", refs.other),
                    ("SYMBOL", refs.symbol),
                    ("USER", refs.user),
                ]
                .iter()
                .all(|(lang, id)| font(store, lang, id.get()) == Some(current.0));
            }
        }
        facts.uniform = uniform;
        if !uniform {
            facts.identity = None;
        }
        facts
    }
}
fn numbered_facts<'a>(
    p: &Paragraph,
    store: &'a HwpxStyleStore,
    facts: &TextFacts<'_>,
    original: f64,
) -> Option<(&'a HwpxCharShape, crate::word_line_spacing::FontMetrics)> {
    if original < 100.
        || !facts.all_text
        || !facts.plain
        || !facts.all_scripts
        || !facts.text.chars().any(|c| c != '\n')
        || facts.text.ends_with('\n')
    {
        return None;
    }
    if !facts.uniform {
        return None;
    }
    let para = store.para_shape(p.para_shape_id).ok()?;
    let (_, head) = crate::list_marker_layout::target(store, para).ok()?;
    let token = format!("^{}", head.level);
    if head.num_format != NumberFormatType::Digit
        || !head.text.bytes().all(|c| (b' '..=b'~').contains(&c))
        || head.text.matches(&token).count() != 1
        || head
            .text
            .split_once(&token)
            .is_some_and(|(_, suffix)| suffix.starts_with(|c: char| c.is_ascii_digit()))
        || head.text.replace(&token, "").contains('^')
    {
        return None;
    }
    let position = u32::try_from(p.para_shape_id.get()).ok()?;
    let marker_id = store.list_marker_layouts.get(&position)?.char_shape?;
    let marker = store.char_shape(marker_id).ok()?;
    if !plain(marker) {
        return None;
    }
    let metrics =
        crate::word_line_spacing::font_metrics(font(store, "LATIN", marker.font_ref.latin.get())?)?;
    Some((marker, metrics))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct MarkerProjection {
    source: CharShapeIndex,
    base: i32,
    relative: i32,
    offset: i32,
    width: i32,
}
#[derive(Clone, Copy)]
struct Admission {
    marker: bool,
    single_digit: bool,
}
impl Default for Admission {
    fn default() -> Self {
        Self { marker: true, single_digit: true }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Decision {
    output_end: Option<CharShapeIndex>,
    spacing: Option<i32>,
    before: i32,
    marker: Option<MarkerProjection>,
}
impl Decision {
    fn identity(p: &Paragraph) -> Self {
        Self { output_end: p.end_char_shape, spacing: None, before: 0, marker: None }
    }
    fn changed(self, p: &Paragraph) -> bool {
        self.output_end != p.end_char_shape
            || self.spacing.is_some()
            || self.before > 0
            || self.marker.is_some()
    }
}
// Own the complete output choice before any derived style is allocated.
fn decide(
    p: &Paragraph,
    store: &HwpxStyleStore,
    profile: LayoutProfile,
    in_body: bool,
    admission: Admission,
) -> HwpxResult<Decision> {
    let identity = Decision::identity(p);
    if profile != LayoutProfile::WordCompatible {
        return Ok(identity);
    }
    let para = store.para_shape(p.para_shape_id)?;
    let facts = TextFacts::collect(p, store);
    let original = crate::word_line_spacing::source_percentage(p, store);
    if para.heading_type == HeadingType::None {
        let output_end = output_end_char_shape(p, store, profile)?;
        let spacing = if in_body {
            original.and_then(|value| {
                crate::word_line_spacing::candidate(p, store, &facts, output_end, value)
            })
        } else {
            None
        };
        return Ok(Decision { output_end, spacing, before: 0, marker: None });
    }
    if para.heading_type != HeadingType::Number || !in_body || !store.imported_paragraph_marks {
        return Ok(identity);
    }
    let Some(original) = original else {
        return Ok(identity);
    };
    let Some((marker, marker_metrics)) = numbered_facts(p, store, &facts, original) else {
        return Ok(identity);
    };
    let output_end = replacement(p, store)?;
    let spacing = crate::word_line_spacing::candidate(p, store, &facts, output_end, original);
    if output_end == p.end_char_shape {
        return Ok(Decision { output_end, spacing, before: 0, marker: None });
    }
    let (_, size, metrics) = facts.identity.expect("numbered facts require a body identity");
    let mark_size =
        store.char_shape(p.end_char_shape.expect("replacement requires an end"))?.height.as_i32();
    let rise =
        (metrics.word_ascent(mark_size).min(marker_metrics.word_ascent(marker.height.as_i32()))
            - metrics.word_ascent(size))
        .max(0.0);
    let grow = f64::from(spacing.unwrap_or(para.line_spacing)) / 100.0
        * (f64::from(marker.height.as_i32()) - f64::from(size) * metrics.hancom_height / 2048.0)
            .max(0.0);
    let before = (rise - grow).max(0.0).round();
    let (source, unit) = crate::paragraph_measure::parts(para.spacing_before);
    if before > f64::from(HwpUnit::MAX_VALUE) || unit != "HWPUNIT" {
        return Ok(identity);
    }
    let mut before = before as i32;
    let mut projection = None;
    if let Some(q) = spacing.filter(|_| {
        admission.marker
            && admission.single_digit
            && para.vertical_align == "BASELINE"
            && facts.text.split('\n').all(|line| !line.trim().is_empty())
    }) {
        if let Some((family, size, metrics)) = facts.identity {
            if let Some(alignment) = metrics.alignment {
                let request =
                    crate::list_marker_layout::paragraph_requirement(store, p, p.para_shape_id)?;
                if let Some(request) = request {
                    let layout = store.list_marker_layouts[&(p.para_shape_id.get() as u32)];
                    let source_head = store
                        .header_fidelity
                        .numbering
                        .get(&request.key.position)
                        .and_then(|levels| levels.get(&request.key.level));
                    let marker_size = marker.height.as_i32();
                    let height = (f64::from(size) * f64::from(alignment.cache_height)
                        / f64::from(alignment.reference_size))
                    .round();
                    let base = height - 10.0;
                    let relative = (100.0 * f64::from(marker_size) / base).round();
                    let width =
                        f64::from(request.metrics.width_adjust) + f64::from(marker_size) - base;
                    let same = crate::word_line_spacing::text_shape(store, marker)
                        .is_some_and(|(name, _, _)| name == family);
                    if q < 100
                        && f64::from(marker_size) > height
                            // The slot correction assumes a one-em nominal marker width.
                            && request.base == marker_size && same
                        && layout.align == hwpforge_blueprint::ListMarkerAlign::Left
                        && matches!(layout.text_start, hwpforge_blueprint::ListTextStart::FromAnchor(_))
                        && source_head.is_none_or(|head| head.use_inst_width == 0 && head.text_offset == 0
                            && head.text_offset_type == "PERCENT" && head.align == "LEFT")
                        && base > 0.0 && base <= f64::from(HwpUnit::MAX_VALUE)
                        && relative.is_finite() && (10.0..=250.0).contains(&relative)
                        && width.is_finite() && width >= f64::from(HwpUnit::MIN_VALUE) && width <= f64::from(HwpUnit::MAX_VALUE)
                    {
                        let addition =
                            (f64::from(q) / 100.0 * (f64::from(marker_size) - height)).round();
                        if addition.is_finite() && addition <= f64::from(HwpUnit::MAX_VALUE) {
                            before = before.checked_add(addition as i32).unwrap_or(i32::MAX);
                            projection = Some(MarkerProjection {
                                source: store.list_marker_layouts[&(p.para_shape_id.get() as u32)]
                                    .char_shape
                                    .unwrap(),
                                base: base as i32,
                                relative: relative as i32,
                                offset: 0,
                                width: width as i32,
                            });
                        }
                    }
                }
            }
        }
    }
    if source.checked_add(before).and_then(|sum| HwpUnit::new(sum).ok()).is_none() {
        return Ok(identity);
    }
    Ok(Decision { output_end, spacing, before, marker: projection })
}
#[cfg(test)]
fn numbered(
    p: &Paragraph,
    store: &HwpxStyleStore,
    profile: LayoutProfile,
    in_body: bool,
) -> Option<(CharShapeIndex, i32)> {
    let result = decide(p, store, profile, in_body, Admission::default()).ok()?;
    (result.output_end != p.end_char_shape).then_some((result.output_end?, result.before))
}
pub(crate) fn invalid(detail: &str) -> HwpxError {
    HwpxError::InvalidStructure { detail: detail.into() }
}
#[derive(Clone)]
struct Record {
    source: ParaShapeIndex,
    original_end: Option<CharShapeIndex>,
    decision: Decision,
    final_position: ParaShapeIndex,
    requirement: Option<crate::list_marker_layout::MarkerRequirement>,
}
#[derive(Default)]
pub(crate) struct Projection {
    records: HashMap<Vec<PathSeg>, Record>,
    emitted: HashSet<Vec<PathSeg>>,
    first: Option<ParagraphPath>,
    count: u64,
    spacing: crate::word_line_spacing::Projection,
    definitions: BTreeMap<Key, usize>,
    emitted_keys: BTreeSet<Key>,
}
impl Projection {
    pub(crate) fn changed(&self) -> bool {
        !self.records.is_empty()
    }
    pub(crate) fn spacing_changed(&self) -> bool {
        !self.spacing.definitions.is_empty()
    }
    pub(crate) fn output(
        &mut self,
        p: &Paragraph,
        path: &[PathSeg],
    ) -> HwpxResult<(Option<CharShapeIndex>, ParaShapeIndex)> {
        let Some(record) = self.records.get(path) else {
            return Ok((p.end_char_shape, p.para_shape_id));
        };
        if !self.emitted.insert(path.to_vec()) {
            return Err(invalid("Paragraph projection emitted more than once"));
        }
        if record.source != p.para_shape_id {
            return Err(invalid("Paragraph projection source mismatch"));
        }
        let base = if let Some(value) = record.decision.spacing {
            self.spacing.use_key((record.source.get(), value))?
        } else {
            record.source.get()
        };
        if record.decision.before > 0 || record.decision.marker.is_some() {
            let key = (base, record.decision.before, record.decision.marker);
            if self.definitions.get(&key) != Some(&record.final_position.get()) {
                return Err(invalid("Missing numbered paragraph projection"));
            }
            self.emitted_keys.insert(key);
        }
        if record.decision.output_end != p.end_char_shape {
            self.count = self
                .count
                .checked_add(1)
                .ok_or_else(|| invalid("Paragraph-end mark count overflow"))?;
            if self.first.is_none() {
                self.first = Some(ParagraphPath(path.to_vec()));
            }
        }
        Ok((record.decision.output_end, record.final_position))
    }
    pub(crate) fn marker(
        &self,
        path: &[PathSeg],
    ) -> Option<crate::list_marker_layout::MarkerRequirement> {
        self.records.get(path)?.requirement.clone()
    }
    pub(crate) fn finish(&self) -> HwpxResult<()> {
        self.spacing.finish()?;
        if self.definitions.keys().copied().collect::<BTreeSet<_>>() != self.emitted_keys
            || self.records.keys().cloned().collect::<HashSet<_>>() != self.emitted
            || u64::try_from(
                self.records.values().filter(|r| r.decision.output_end != r.original_end).count(),
            )
            .ok()
                != Some(self.count)
        {
            return Err(invalid("Paragraph projection preparation and emission disagree"));
        }
        Ok(())
    }
    pub(crate) fn warning(&self) -> Option<EncodeWarning> {
        self.first
            .clone()
            .map(|path| EncodeWarning::ParagraphEndMarkReplaced { path, count: self.count })
    }
}
pub(crate) fn prepare<'a>(
    document: &Document<Validated>,
    store: &'a HwpxStyleStore,
) -> HwpxResult<(Cow<'a, HwpxStyleStore>, Projection)> {
    let mut result = Projection::default();
    if document.layout_profile() != LayoutProfile::WordCompatible
        || (!store.imported_paragraph_marks && store.imported_percentages.is_empty())
    {
        return Ok((Cow::Borrowed(store), result));
    }
    let mut visitor = Visitor::new(store);
    let mut master = 0;
    for (si, s) in document.sections().iter().enumerate() {
        visitor.paragraphs(&s.paragraphs, &mut vec![PathSeg::Section(si)], true)?;
        for (i, h) in s.headers.iter().enumerate() {
            visitor.paragraphs(
                &h.paragraphs,
                &mut vec![PathSeg::Section(si), PathSeg::Header(i)],
                false,
            )?;
        }
        for (i, h) in s.footers.iter().enumerate() {
            visitor.paragraphs(
                &h.paragraphs,
                &mut vec![PathSeg::Section(si), PathSeg::Footer(i)],
                false,
            )?;
        }
        for m in s.master_pages.iter().flatten() {
            visitor.paragraphs(
                &m.paragraphs,
                &mut vec![PathSeg::Section(si), PathSeg::MasterPage(master)],
                false,
            )?;
            master += 1;
        }
    }
    let definitions = visitor.definitions;
    for (p, path) in visitor.pending {
        let para = store.para_shape(p.para_shape_id)?;
        let admission =
            definitions.get(&para.heading_id_ref).map_or(Admission::default(), |facts| {
                let head =
                    crate::list_marker_layout::target(store, para).ok().map(|(_, head)| head);
                Admission {
                    marker: !facts.blocked && facts.cells.is_disjoint(&facts.captions),
                    single_digit: head.is_some_and(|head| {
                        head.num_format == NumberFormatType::Digit
                            && head.start >= 1
                            && u64::from(head.start) + facts.count as u64 - 1 <= 9
                            && head.text.matches('^').count() == 1
                    }) && store
                        .numbering_at(para.heading_id_ref.saturating_sub(1) as usize)
                        .is_some_and(|definition| {
                            definition
                                .levels
                                .iter()
                                .filter(|h| h.level == head.unwrap().level)
                                .count()
                                == 1
                        }),
                }
            });
        let decision = decide(
            p,
            store,
            document.layout_profile(),
            crate::word_line_spacing::body_scope(&path),
            admission,
        )?;
        if decision.changed(p) {
            let requirement = decision
                .marker
                .map(|_| {
                    crate::list_marker_layout::paragraph_requirement(store, p, p.para_shape_id)
                })
                .transpose()?
                .flatten();
            if result
                .records
                .insert(
                    path,
                    Record {
                        source: p.para_shape_id,
                        original_end: p.end_char_shape,
                        decision,
                        final_position: p.para_shape_id,
                        requirement,
                    },
                )
                .is_some()
            {
                return Err(invalid("Paragraph projection prepared more than once"));
            }
        }
    }
    if result.records.is_empty() {
        return Ok((Cow::Borrowed(store), result));
    }
    let keys = result
        .records
        .values()
        .filter_map(|r| r.decision.spacing.map(|v| (r.source.get(), v)))
        .collect();
    let mut output = Cow::Borrowed(store);
    if !result.records.values().all(|r| r.decision.spacing.is_none()) {
        result.spacing = crate::word_line_spacing::Projection::prepare(output.to_mut(), keys)?;
    }
    for record in result.records.values_mut() {
        let base = record.decision.spacing.map_or(record.source.get(), |value| {
            result.spacing.definitions[&(record.source.get(), value)]
        });
        record.final_position = ParaShapeIndex::new(base);
        if record.decision.before > 0 || record.decision.marker.is_some() {
            result
                .definitions
                .entry((base, record.decision.before, record.decision.marker))
                .or_insert(0);
        }
    }
    let mut markers = BTreeMap::new();
    for record in result.records.values() {
        if let Some(marker) = record.decision.marker {
            markers.entry(marker).or_insert(CharShapeIndex::new(0));
        }
    }
    for (marker, target) in &mut markers {
        let mut shape = output.char_shape(marker.source)?.clone();
        shape.height = HwpUnit::new(marker.base)?;
        shape.rel_sz = marker.relative;
        shape.char_offset = marker.offset;
        *target = output.to_mut().push_char_shape(shape);
    }
    for record in result.records.values_mut() {
        if let (Some(marker), Some(requirement)) = (record.decision.marker, &mut record.requirement)
        {
            requirement.base = marker.base;
            requirement.metrics.char_pr_id_ref = u32::try_from(markers[&marker].get())
                .map_err(|_| invalid("Marker position overflow"))?;
            requirement.metrics.width_adjust = marker.width;
        }
    }
    for (&(position, before, _marker), target) in &mut result.definitions {
        let mut shape = output.para_shape(ParaShapeIndex::new(position))?.clone();
        let (source_before, _) = crate::paragraph_measure::parts(shape.spacing_before);
        shape.spacing_before = hwpforge_core::ParagraphMeasure::from_hwp_unit(HwpUnit::new(
            source_before
                .checked_add(before)
                .ok_or_else(|| invalid("Numbered paragraph spacing overflow"))?,
        )?);
        let source = u32::try_from(position).map_err(|_| invalid("Paragraph position overflow"))?;
        let layout = output.list_marker_layouts.get(&source).copied();
        let auto = output.header_fidelity.auto_spacing.get(&source).copied();
        let id = output.to_mut().push_para_shape(shape).get();
        let target_id = u32::try_from(id).map_err(|_| invalid("Paragraph position overflow"))?;
        if let Some(layout) = layout {
            output.to_mut().list_marker_layouts.insert(target_id, layout);
        }
        if let Some(auto) = auto {
            output.to_mut().header_fidelity.auto_spacing.insert(target_id, auto);
        }
        *target = id;
    }
    for record in result.records.values_mut() {
        if record.decision.before > 0 || record.decision.marker.is_some() {
            record.final_position = ParaShapeIndex::new(
                result.definitions[&(
                    record.final_position.get(),
                    record.decision.before,
                    record.decision.marker,
                )],
            );
        }
    }
    Ok((output, result))
}
#[derive(Default)]
struct DefinitionFacts {
    count: usize,
    blocked: bool,
    cells: HashSet<Vec<PathSeg>>,
    captions: HashSet<Vec<PathSeg>>,
}
struct Visitor<'d, 's> {
    store: &'s HwpxStyleStore,
    definitions: BTreeMap<u32, DefinitionFacts>,
    pending: Vec<(&'d Paragraph, Vec<PathSeg>)>,
    seen: HashSet<Vec<PathSeg>>,
    caption_unsupported: bool,
    // Omitted annotations still bound digit counts without output records or ledger scope facts.
    count_only: bool,
}
impl<'d, 's> Visitor<'d, 's> {
    fn new(store: &'s HwpxStyleStore) -> Self {
        Self {
            store,
            definitions: BTreeMap::new(),
            pending: Vec::new(),
            seen: HashSet::new(),
            caption_unsupported: false,
            count_only: false,
        }
    }
    fn paragraphs(
        &mut self,
        paragraphs: &'d [Paragraph],
        path: &mut Vec<PathSeg>,
        body: bool,
    ) -> HwpxResult<()> {
        for (i, p) in paragraphs.iter().enumerate() {
            path.push(if body { PathSeg::BodyParagraph(i) } else { PathSeg::NestedParagraph(i) });
            if !self.count_only && !self.seen.insert(path.clone()) {
                return Err(invalid("Paragraph projection prepared more than once"));
            }
            let para = self.store.para_shape(p.para_shape_id);
            let para = if self.count_only { para.ok() } else { Some(para?) };
            if let Some(para) = para.filter(|para| para.heading_type == HeadingType::Number) {
                let facts = self.definitions.entry(para.heading_id_ref).or_default();
                facts.count += 1;
                if !self.count_only {
                    facts.blocked |= self.caption_unsupported
                        || crate::list_marker_layout::unsupported_path(path)
                        || para.heading_level > 9;
                    // A caption belongs to its containing run. Table cells retain each ancestor table.
                    for (i, segment) in path.iter().enumerate() {
                        if matches!(segment, PathSeg::TableCell { .. }) {
                            facts.cells.insert(path[..i].to_vec());
                        }
                        if matches!(segment, PathSeg::Caption) {
                            let table = path[..i].to_vec();
                            facts.captions.insert(table);
                        }
                    }
                    if let Some(def) = para
                        .heading_id_ref
                        .checked_sub(1)
                        .and_then(|id| self.store.numbering_at(id as usize))
                    {
                        facts.blocked |= def.levels.iter().any(|head| head.start == 0);
                    }
                    if let Ok((_, head)) = crate::list_marker_layout::target(self.store, para) {
                        facts.blocked |= !(1..=10).contains(&head.level);
                    }
                }
            }
            if !self.count_only {
                self.pending.push((p, path.clone()));
            }
            for (i, run) in p.runs.iter().enumerate() {
                let parent = std::mem::replace(path, {
                    let mut key = path.clone();
                    key.push(PathSeg::Run(i));
                    key
                });
                match &run.content {
                    RunContent::Table(t) => {
                        if let Some(c) = &t.caption {
                            self.caption(c, path, false)?;
                        }
                        for (r, row) in t.rows.iter().enumerate() {
                            for (c, cell) in row.cells.iter().enumerate() {
                                path.push(PathSeg::TableCell { row: r, cell: c });
                                self.paragraphs(&cell.paragraphs, path, false)?;
                                path.pop();
                            }
                        }
                    }
                    RunContent::Image(i) => {
                        if let Some(c) = &i.caption {
                            self.caption(c, path, true)?;
                        }
                    }
                    RunContent::Control(c) => self.control(c, path)?,
                    _ => {}
                }
                *path = parent;
            }
            path.pop();
        }
        Ok(())
    }
    fn caption(
        &mut self,
        c: &'d hwpforge_core::caption::Caption,
        path: &mut Vec<PathSeg>,
        unsupported: bool,
    ) -> HwpxResult<()> {
        let parent = self.caption_unsupported;
        self.caption_unsupported |= unsupported;
        path.push(PathSeg::Caption);
        self.paragraphs(&c.paragraphs, path, false)?;
        path.pop();
        self.caption_unsupported = parent;
        Ok(())
    }
    fn control(
        &mut self,
        c: &'d hwpforge_core::control::Control,
        path: &mut Vec<PathSeg>,
    ) -> HwpxResult<()> {
        use hwpforge_core::control::{Control, GroupChild};
        let parent_scope = self.caption_unsupported;
        self.caption_unsupported |= matches!(c, Control::Ellipse { .. } | Control::Polygon { .. })
            || matches!(c, Control::TextBox { placement: Some(placement), .. } if !placement.treat_as_char);
        match c {
            Control::Footnote { paragraphs, .. } | Control::Endnote { paragraphs, .. } => {
                path.push(if matches!(c, Control::Footnote { .. }) {
                    PathSeg::Footnote
                } else {
                    PathSeg::Endnote
                });
                self.paragraphs(paragraphs, path, false)?;
                path.pop();
            }
            Control::TextBox { paragraphs, caption, .. }
            | Control::Ellipse { paragraphs, caption, .. }
            | Control::Polygon { paragraphs, caption, .. } => {
                path.push(PathSeg::TextBox);
                self.paragraphs(paragraphs, path, false)?;
                path.pop();
                if let Some(c) = caption {
                    self.caption(c, path, true)?;
                }
            }
            Control::Rect { caption, .. }
            | Control::Line { caption, .. }
            | Control::Arc { caption, .. }
            | Control::Curve { caption, .. }
            | Control::ConnectLine { caption, .. } => {
                if let Some(c) = caption {
                    self.caption(c, path, true)?;
                }
            }
            Control::FieldBoundary { boundary } => {
                let parent = self.count_only;
                self.count_only |= !crate::encoder::section::field_boundary_is_encodable(boundary);
                if let hwpforge_core::control::FieldBoundary::Start(start) = boundary {
                    if let Some(content) = &start.annotation {
                        path.push(PathSeg::Memo);
                        self.paragraphs(content, path, false)?;
                        path.pop();
                    }
                }
                self.count_only = parent;
            }
            Control::Memo { content, .. } => {
                path.push(PathSeg::Memo);
                self.paragraphs(content, path, false)?;
                path.pop();
            }
            Control::Group { children, .. } => {
                // 새 변형 추가 시 방출 쪽 encode_group_child_xml과 함께 재확인한다.
                let mut i = 0;
                for c in children {
                    if let GroupChild::Shape(shape) = c {
                        if !crate::encoder::shapes::group_child_is_encodable(shape) {
                            continue;
                        }
                    }
                    path.push(PathSeg::GroupChild(i));
                    match c {
                        GroupChild::Shape(c) => self.control(c, path)?,
                        GroupChild::Picture(p) => {
                            if let Some(c) = &p.caption {
                                self.caption(c, path, true)?;
                            }
                        }
                        _ => {}
                    }
                    path.pop();
                    i += 1;
                }
            }
            _ => {}
        }
        self.caption_unsupported = parent_scope;
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn test_decision_spacing(
    p: &Paragraph,
    store: &HwpxStyleStore,
    profile: LayoutProfile,
    body: bool,
) -> Option<i32> {
    decide(p, store, profile, body, Admission::default()).ok()?.spacing
}
#[cfg(test)]
mod tests {
    use super::*;
    use hwpforge_core::Run;
    use hwpforge_foundation::*;
    fn fixture() -> (Paragraph, HwpxStyleStore) {
        let mut s = HwpxStyleStore::with_default_fonts("Cambria");
        let mut c = HwpxCharShape { height: HwpUnit::new(1100).unwrap(), ..Default::default() };
        s.push_char_shape(c.clone());
        c.height = HwpUnit::new(2000).unwrap();
        s.push_char_shape(c);
        s.imported_paragraph_marks = true;
        s.push_para_shape(crate::HwpxParaShape::default());
        let mut p = Paragraph::with_runs(
            vec![Run::text("A", CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        );
        p.end_char_shape = Some(CharShapeIndex::new(1));
        (p, s)
    }
    // 이것을 실패시키는 것: 언어별 글꼴/수직 위치/상대 크기/offset/보수적 동일 요구 gate 중 하나 삭제.
    #[test]
    fn geometric_character_fields_each_require_compatibility() {
        type Change = fn(&mut HwpxCharShape);
        let cases: &[(&str, Change)] = &[
            ("hangul", |c| c.font_ref.hangul = FontIndex::new(1)),
            ("latin", |c| c.font_ref.latin = FontIndex::new(1)),
            ("hanja", |c| c.font_ref.hanja = FontIndex::new(1)),
            ("japanese", |c| c.font_ref.japanese = FontIndex::new(1)),
            ("other", |c| c.font_ref.other = FontIndex::new(1)),
            ("symbol", |c| c.font_ref.symbol = FontIndex::new(1)),
            ("user", |c| c.font_ref.user = FontIndex::new(1)),
            ("superscript", |c| c.vertical_position = VerticalPosition::Superscript),
            ("subscript", |c| c.vertical_position = VerticalPosition::Subscript),
            ("relative", |c| c.rel_sz = 99),
            ("offset", |c| c.char_offset = 1),
            ("outline", |c| c.outline_type = OutlineType::Solid),
            ("shadow", |c| c.shadow = CharShadow::new(ShadowType::Drop)),
            ("emboss", |c| c.emboss_type = EmbossType::Emboss),
            ("engrave", |c| c.engrave_type = EngraveType::Engrave),
            ("emphasis", |c| c.emphasis = EmphasisType::DotAbove),
            ("ratio", |c| c.ratio = 101),
            ("spacing", |c| c.spacing = 1),
            ("kerning", |c| c.use_kerning = !c.use_kerning),
            ("font_space", |c| c.use_font_space = !c.use_font_space),
            ("border", |c| c.border_fill_id = Some(3)),
        ];
        for (name, change) in cases {
            for id in [0, 1] {
                let (p, mut s) = fixture();
                change(s.char_shape_mut(CharShapeIndex::new(id)).unwrap());
                assert_eq!(
                    output_end_char_shape(&p, &s, LayoutProfile::WordCompatible).unwrap(),
                    p.end_char_shape,
                    "{name}/{id}"
                );
            }
        }
        let (p, mut s) = fixture();
        s.char_shape_mut(CharShapeIndex::new(0)).unwrap().height = HwpUnit::ZERO;
        assert_eq!(
            output_end_char_shape(&p, &s, LayoutProfile::WordCompatible).unwrap(),
            p.end_char_shape
        );
    }
    // 이것을 실패시키는 것: 페인트/face만의 차이로 치환하거나 큰 끝 표시의 부수 서식 차이를 거부.
    #[test]
    fn paint_fields_do_not_trigger_or_prevent_size_replacement() {
        type Change = fn(&mut HwpxCharShape);
        let changes: &[Change] = &[
            |c| c.bold = true,
            |c| c.italic = true,
            |c| c.text_color = Color::RED,
            |c| c.shade_color = Some(Color::RED),
            |c| c.underline_type = UnderlineType::Bottom,
            |c| c.underline_shape = UnderlineShape::Dash,
            |c| c.underline_color = Some(Color::RED),
            |c| c.strikeout_shape = StrikeoutShape::Solid,
            |c| c.strikeout_color = Some(Color::RED),
        ];
        for change in changes {
            for (height, expected) in [(900, 1), (1100, 1), (2000, 0)] {
                let (p, mut s) = fixture();
                let c = s.char_shape_mut(CharShapeIndex::new(1)).unwrap();
                c.height = HwpUnit::new(height).unwrap();
                change(c);
                assert_eq!(
                    output_end_char_shape(&p, &s, LayoutProfile::WordCompatible).unwrap(),
                    Some(CharShapeIndex::new(expected))
                );
            }
        }
    }
    // 이것을 실패시키는 것: import bool/profile gate 삭제, 상태를 JSON에 노출하거나 정의 동등성에 포함.
    #[test]
    fn authority_is_private_nonserialized_and_profile_scoped() {
        let (p, s) = fixture();
        let mut plain = s.clone();
        plain.imported_paragraph_marks = false;
        assert_ne!(plain, s);
        assert!(plain.same_definitions(&s));
        assert_eq!(serde_json::to_value(&plain).unwrap(), serde_json::to_value(&s).unwrap());
        let mut wire = serde_json::to_value(&s).unwrap();
        wire["imported_paragraph_marks"] = serde_json::json!(true);
        let restored: HwpxStyleStore = serde_json::from_value(wire).unwrap();
        assert!(!restored.imported_paragraph_marks);
        assert_eq!(
            output_end_char_shape(&p, &plain, LayoutProfile::WordCompatible).unwrap(),
            p.end_char_shape
        );
        assert_eq!(output_end_char_shape(&p, &s, LayoutProfile::Hancom).unwrap(), p.end_char_shape);
        assert_eq!(
            output_end_char_shape(&p, &s, LayoutProfile::WordCompatible).unwrap(),
            Some(CharShapeIndex::new(0))
        );
        #[cfg(feature = "schemars")]
        assert_eq!(
            serde_json::to_value(schemars::schema_for!(HwpxStyleStore))
                .unwrap()
                .pointer("/properties/imported_paragraph_marks"),
            None
        );
    }
    fn projection(_s: &HwpxStyleStore, paths: Vec<Vec<PathSeg>>) -> Projection {
        let mut result = Projection::default();
        for path in paths {
            result.records.insert(
                path,
                Record {
                    source: ParaShapeIndex::new(0),
                    original_end: Some(CharShapeIndex::new(1)),
                    decision: Decision {
                        output_end: Some(CharShapeIndex::new(0)),
                        spacing: None,
                        before: 0,
                        marker: None,
                    },
                    final_position: ParaShapeIndex::new(0),
                    requirement: None,
                },
            );
        }
        result
    }
    // 이것을 실패시키는 것: 집합 비교를 개수 비교로 축소, 검증 삭제, 중복 은폐, checked count를 포화 처리.
    #[test]
    fn preparation_requires_identical_paths_and_exactly_once_emission() {
        let (p, s) = fixture();
        let a = vec![PathSeg::Section(0), PathSeg::BodyParagraph(0)];
        let b = vec![PathSeg::Section(0), PathSeg::BodyParagraph(1)];
        let mut plan = projection(&s, vec![a.clone()]);
        assert!(plan.finish().is_err());
        assert_eq!(plan.output(&p, &b).ok(), Some((p.end_char_shape, p.para_shape_id)));
        assert!(plan.finish().is_err());
        let mut plan = projection(&s, vec![]);
        assert_eq!(plan.output(&p, &a).unwrap(), (p.end_char_shape, p.para_shape_id));
        plan.finish().unwrap();
        assert_eq!(plan.count, 0);
        let mut plan = projection(&s, vec![a.clone(), b.clone()]);
        plan.output(&p, &a).unwrap();
        plan.output(&p, &b).unwrap();
        plan.finish().unwrap();
        assert_eq!(plan.count, 2);
        assert_eq!(plan.first, Some(ParagraphPath(a.clone())));
        assert!(plan.output(&p, &a).is_err());
        let mut plan = projection(&s, vec![a.clone()]);
        plan.count = u64::MAX;
        assert!(plan.output(&p, &a).is_err());
        assert!(plan.finish().is_err());
    }
    // 이것을 실패시키는 것: 의미 경고를 advisory로 분류하거나 편의 API에서 의미 경고를 오류로 승격.
    #[test]
    fn replacement_warning_is_semantic_and_editors_fail_closed() {
        let w = EncodeWarning::ParagraphEndMarkReplaced {
            path: ParagraphPath(vec![PathSeg::Section(0), PathSeg::BodyParagraph(3)]),
            count: 2,
        };
        assert!(w.is_semantic_loss());
        assert_eq!(w.code(), "PARAGRAPH_END_MARK_REPLACED");
        assert_eq!(w.part(), None);
        assert_eq!(w.location().as_deref(), Some("section[0].para[3]"));
        assert_eq!(w.message(),"Imported paragraph-end formatting was replaced with the final text run's formatting to avoid increasing line height. The original paragraph-end formatting is not recoverable from this HWPX output. Affected paragraphs: 2. Only the first location is shown.");
        assert_eq!(w.to_string(), format!("section[0].para[3]: {}", w.message()));
        assert!(crate::encoder::split_successful_encode(crate::EncodeOutcome {
            bytes: vec![1],
            warnings: vec![w]
        })
        .is_err());
    }
    // 이것을 실패시키는 것: 다른 import map이 비었을 때 bool 제거 생략, no-op 비교 뒤로 제거 지연.
    #[test]
    fn base_encoding_discards_mark_authority_before_comparison_and_edit() {
        use crate::{EncodeOptions, HwpxDecoder, HwpxEncoder, HwpxParaShape};
        use hwpforge_core::{Document, ImageStore, PageSettings, Section};
        for profile in [LayoutProfile::Hancom, LayoutProfile::WordCompatible] {
            let (p, mut s) = fixture();
            s.imported_paragraph_marks = false;
            s.push_para_shape(HwpxParaShape::default());
            let mut d = Document::new();
            d.set_layout_profile(profile);
            d.add_section(Section::with_paragraphs(vec![p], PageSettings::a4()));
            let bytes =
                HwpxEncoder::encode(&d.validate().unwrap(), &s, &ImageStore::new()).unwrap();
            let bytes = crate::cell_edit::test_package::splice(
                &bytes,
                "<hp:t>A</hp:t>",
                "<hp:t>A</hp:t><hp:unknown/>",
            );
            let decoded = HwpxDecoder::decode(&bytes).unwrap();
            let plain = decoded.style_store.clone();
            let mut state = plain.clone();
            state.imported_paragraph_marks = true;
            let d = decoded.document.validate().unwrap();
            let before = state.clone();
            let out = HwpxEncoder::encode_with_base(
                &bytes,
                &d,
                &state,
                &decoded.image_store,
                EncodeOptions::default(),
            );
            assert!(matches!(&out,Ok(value) if value.bytes==bytes));
            let out = out.unwrap();
            assert_eq!(out.bytes, bytes);
            assert_eq!(state, before);
            let bytes = crate::cell_edit::test_package::splice(&bytes, "<hp:unknown/>", "");
            let decoded = HwpxDecoder::decode(&bytes).unwrap();
            let plain = decoded.style_store.clone();
            let mut state = plain.clone();
            state.imported_paragraph_marks = true;
            let mut d = decoded.document;
            d.sections_mut()[0].paragraphs[0].runs[0].content = RunContent::Text("edited".into());
            let d = d.validate().unwrap();
            let a = HwpxEncoder::encode_with_base(
                &bytes,
                &d,
                &state,
                &decoded.image_store,
                EncodeOptions::default(),
            )
            .unwrap();
            let b = HwpxEncoder::encode_with_base(
                &bytes,
                &d,
                &plain,
                &decoded.image_store,
                EncodeOptions::default(),
            )
            .unwrap();
            assert_eq!(a.bytes, b.bytes);
            assert_eq!(a.warnings, b.warnings);
        }
    }
    // 이것을 실패시키는 것: 최초 자격을 문단 map에 고정하거나 원본 표시를 Core에 덮어쓰기.
    #[test]
    fn current_text_and_size_edits_recompute_mark_eligibility() {
        let (mut p, mut s) = fixture();
        for (text, expected) in [("A", 0), ("A\n", 1), ("A", 0)] {
            p.runs[0].content = RunContent::Text(text.into());
            assert_eq!(
                output_end_char_shape(&p, &s, LayoutProfile::WordCompatible).unwrap(),
                Some(CharShapeIndex::new(expected))
            );
        }
        s.char_shape_mut(CharShapeIndex::new(1)).unwrap().height = HwpUnit::new(900).unwrap();
        assert_eq!(
            output_end_char_shape(&p, &s, LayoutProfile::WordCompatible).unwrap(),
            p.end_char_shape
        );
        s.char_shape_mut(CharShapeIndex::new(1)).unwrap().height = HwpUnit::new(2000).unwrap();
        s.char_shape_mut(CharShapeIndex::new(0)).unwrap().height = HwpUnit::new(2000).unwrap();
        assert_eq!(
            output_end_char_shape(&p, &s, LayoutProfile::WordCompatible).unwrap(),
            p.end_char_shape
        );
    }

    // 이것을 실패시키는 것: 방출하지 않는 묶음 자식까지 방문하거나 준비 경로 중복을 은폐.
    #[test]
    fn omitted_group_subtrees_and_duplicate_preparation_are_checked() {
        use hwpforge_core::{
            control::{Control, GroupChild},
            ObjectFrame,
        };
        let (p, s) = fixture();
        let mut invalid = p.clone();
        invalid.para_shape_id = ParaShapeIndex::new(999);
        let group = Control::Group {
            children: vec![
                GroupChild::Shape(Control::footnote(vec![p.clone()])),
                GroupChild::Shape(Control::footnote(vec![invalid])),
            ],
            width: HwpUnit::new(10000).unwrap(),
            height: HwpUnit::new(10000).unwrap(),
            frame: ObjectFrame::new(),
            placement: None,
            inst_id: None,
        };
        let mut visitor = Visitor::new(&s);
        visitor.control(&group, &mut vec![PathSeg::Section(0)]).unwrap();
        assert!(visitor.pending.is_empty());
        assert!(visitor.definitions.is_empty());
        let mut visitor = Visitor::new(&s);
        let mut path = vec![PathSeg::Section(0)];
        visitor.paragraphs(std::slice::from_ref(&p), &mut path, true).unwrap();
        assert!(visitor.paragraphs(std::slice::from_ref(&p), &mut path, true).is_err());
    }

    // 이것을 실패시키는 것: 생략된 번호 참조를 상한에서 빼거나 방출 기록/근사 원인으로 만듦.
    // 생략 경로를 중복 집합에 넣음, 미사용 모양 검증, 생략 상태를 다음 본문에 전파.
    #[test]
    fn omitted_number_references_count_without_output_records() {
        use hwpforge_core::control::{Control, FieldBoundary, FieldParameter, FieldStart};
        for (start, before, base) in [(7, 474, 1470), (8, 370, 1600)] {
            let (p, mut store) = latin_number("Cambria", 1600, 1600, 100., 0);
            let mut definition = store.numbering_at(0).unwrap().clone();
            definition.levels[0].start = start;
            store.push_numbering(definition);
            store.para_shape_mut(p.para_shape_id).unwrap().heading_id_ref = 2;
            let mut field = FieldStart::default();
            field.id = "field".into();
            field.kind = "MEMO".into();
            field.parameter_name = None;
            field.parameters.push(FieldParameter::String {
                name: "item".into(),
                value: "value".into(),
                xml_space: String::new(),
            });
            // An omitted annotation must not start validating unused style references.
            let mut invalid = p.clone();
            invalid.para_shape_id = ParaShapeIndex::new(999);
            field.annotation = Some(vec![p.clone(), invalid]);
            let boundary = FieldBoundary::Start(Box::new(field));
            assert!(!crate::encoder::section::field_boundary_is_encodable(&boundary));
            let parent_shape = store.push_para_shape(crate::HwpxParaShape::default());
            let parent = Paragraph::with_runs(
                vec![
                    Run::control(Control::FieldBoundary { boundary }, CharShapeIndex::new(0)),
                    Run::control(
                        Control::FieldBoundary {
                            boundary: FieldBoundary::End {
                                begin_id: "field".into(),
                                field_id: String::new(),
                            },
                        },
                        CharShapeIndex::new(0),
                    ),
                ],
                parent_shape,
            );
            let document = number_document(vec![parent, p.clone(), p.clone()]);
            let mut visitor = Visitor::new(&store);
            visitor
                .paragraphs(
                    &document.sections()[0].paragraphs,
                    &mut vec![PathSeg::Section(0)],
                    true,
                )
                .unwrap();
            assert_eq!(visitor.pending.len(), 3);
            assert_eq!(visitor.seen.len(), 3);
            assert_eq!(visitor.definitions[&2].count, 3);
            assert!(!visitor.definitions[&2].blocked);
            let (output, plan) = prepare(&document, &store).unwrap();
            assert_eq!(plan.records.len(), 2);
            for index in 1..3 {
                let record =
                    &plan.records[&vec![PathSeg::Section(0), PathSeg::BodyParagraph(index)]];
                assert_eq!(record.decision.before, before);
                assert_eq!(record.decision.marker.map(|m| m.base), (start == 7).then_some(1470));
            }
            assert_eq!(output.char_shape(CharShapeIndex::new(2)).unwrap().height.as_i32(), 1600);
            let encoded = encode_numbers(&document, &store);
            let header = crate::test_support::xml::Element::parse(&part(
                &encoded.bytes,
                "Contents/header.xml",
            ));
            let section = crate::test_support::xml::Element::parse(&part(
                &encoded.bytes,
                "Contents/section0.xml",
            ));
            let paragraphs = section.descendants("hp:p");
            assert_eq!(paragraphs.len(), 3);
            for paragraph in paragraphs.iter().skip(1) {
                let shape = header
                    .descendants("hh:paraPr")
                    .into_iter()
                    .find(|shape| shape.attr("id") == paragraph.attr("paraPrIDRef"))
                    .unwrap();
                for (branch, expected) in [("hp:case", before), ("hp:default", before * 2)] {
                    let branch = shape.child("hp:switch").child(branch);
                    assert_eq!(branch.child("hh:lineSpacing").attr("value"), Some("87"));
                    assert_eq!(
                        branch.child("hh:margin").child("hc:prev").attr("value"),
                        Some(expected.to_string().as_str())
                    );
                }
                let numbering = header
                    .descendants("hh:numbering")
                    .into_iter()
                    .find(|n| n.attr("id") == shape.child("hh:heading").attr("idRef"))
                    .unwrap();
                let character = header
                    .descendants("hh:charPr")
                    .into_iter()
                    .find(|c| {
                        c.attr("id")
                            == numbering
                                .descendants("hh:paraHead")
                                .into_iter()
                                .find(|head| head.attr("level") == Some("1"))
                                .unwrap()
                                .attr("charPrIDRef")
                    })
                    .unwrap();
                assert_eq!(character.attr("height"), Some(base.to_string().as_str()));
            }
        }
    }
    // 이것을 실패시키는 것: 필드 경계를 건너 앞의 일반 Text를 끝으로 고름.
    #[test]
    fn field_boundaries_do_not_supply_plain_text_tails() {
        use hwpforge_core::control::{Control, FieldBoundary};
        for boundary in [
            FieldBoundary::Start(Box::default()),
            FieldBoundary::End { begin_id: "field".into(), field_id: String::new() },
        ] {
            let (mut p, s) = fixture();
            p.runs.push(Run::control(Control::FieldBoundary { boundary }, CharShapeIndex::new(0)));
            assert_eq!(
                output_end_char_shape(&p, &s, LayoutProfile::WordCompatible).unwrap(),
                p.end_char_shape
            );
        }
    }
    // 이것을 실패시키는 것: import 권한만 있고 실제 치환은 없어도 요청한 캐시를 억제.
    #[test]
    fn authority_without_replacements_keeps_requested_caches() {
        use crate::{EncodeOptions, HwpxEncoder, HwpxParaShape};
        use hwpforge_core::{
            layout::{LayoutCache, LineSeg},
            Document, ImageStore, PageSettings, Section,
        };
        let (mut p, mut s) = fixture();
        s.push_para_shape(HwpxParaShape::default());
        s.char_shape_mut(CharShapeIndex::new(1)).unwrap().height = HwpUnit::new(1100).unwrap();
        let mut line = LineSeg::default();
        line.vertsize = 1100;
        line.textheight = 1100;
        line.horzsize = 10000;
        p.layout_cache = Some(LayoutCache::new(vec![line]));
        let mut d = Document::new();
        d.set_layout_profile(LayoutProfile::WordCompatible);
        d.add_section(Section::with_paragraphs(vec![p], PageSettings::a4()));
        let o = HwpxEncoder::encode_with_diagnostics(
            &d.validate().unwrap(),
            &s,
            &ImageStore::new(),
            EncodeOptions::default().with_emit_layout_cache(true),
        )
        .unwrap();
        assert_eq!(
            o.warnings
                .iter()
                .filter(|w| w.code() == "PARAGRAPH_END_MARK_REPLACED"
                    || w.code() == "LAYOUT_CACHE_DROPPED")
                .count(),
            0
        );
    }
    fn numbered_store(start: u32) -> (Paragraph, HwpxStyleStore) {
        use hwpforge_blueprint::{ListMarkerAlign, ListMarkerLayout, ListTextStart};
        let (p, mut s) = fixture();
        s.replace_font("Cambria", "Malgun Gothic");
        s.char_shape_mut(CharShapeIndex::new(1)).unwrap().height = HwpUnit::new(1600).unwrap();
        s.push_char_shape(s.char_shape(CharShapeIndex::new(1)).unwrap().clone());
        s.push_numbering(hwpforge_core::NumberingDef {
            id: 1,
            start,
            levels: vec![
                hwpforge_core::ParaHead {
                    level: 1,
                    start,
                    num_format: NumberFormatType::Digit,
                    text: "^1.".into(),
                    checkable: false,
                },
                hwpforge_core::ParaHead {
                    level: 2,
                    start: 1,
                    num_format: NumberFormatType::Digit,
                    text: "^2.".into(),
                    checkable: false,
                },
            ],
        });
        let shape = s.para_shape_mut(ParaShapeIndex::new(0)).unwrap();
        shape.heading_type = HeadingType::Number;
        shape.heading_id_ref = 1;
        shape.line_spacing = 100;
        shape.line_spacing_type = LineSpacingType::Percentage;
        shape.margin_left =
            hwpforge_core::ParagraphMeasure::from_hwp_unit(HwpUnit::new(3600).unwrap());
        shape.indent = hwpforge_core::ParagraphMeasure::from_hwp_unit(HwpUnit::new(-1800).unwrap());
        s.imported_percentages.insert(0, 100.);
        let mut layout = ListMarkerLayout::new(
            ListMarkerAlign::Left,
            ListTextStart::FromAnchor(HwpUnit::new(1800).unwrap()),
        )
        .unwrap();
        layout.char_shape = Some(CharShapeIndex::new(2));
        s.list_marker_layouts.insert(0, layout);
        s.header_fidelity.auto_spacing.insert(0, Some([0, 1]));
        (p, s)
    }
    fn number_document(ps: Vec<Paragraph>) -> Document<Validated> {
        let mut d = Document::new();
        d.set_layout_profile(LayoutProfile::WordCompatible);
        d.add_section(hwpforge_core::Section::with_paragraphs(
            ps,
            hwpforge_core::PageSettings::a4(),
        ));
        d.validate().unwrap()
    }
    fn encode_numbers(d: &Document<Validated>, s: &HwpxStyleStore) -> crate::EncodeOutcome {
        crate::HwpxEncoder::encode_with_diagnostics(
            d,
            s,
            &hwpforge_core::ImageStore::new(),
            Default::default(),
        )
        .unwrap()
    }
    fn part(bytes: &[u8], name: &str) -> String {
        use std::io::{Cursor, Read};
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut text = String::new();
        zip.by_name(name).unwrap().read_to_string(&mut text).unwrap();
        text
    }
    fn encoded_prev(bytes: &[u8]) -> Vec<[i32; 2]> {
        use crate::test_support::xml;
        let h = xml::Element::parse(&part(bytes, "Contents/header.xml"));
        let section = xml::Element::parse(&part(bytes, "Contents/section0.xml"));
        section
            .descendants("hp:p")
            .iter()
            .map(|p| {
                let shape = h
                    .descendants("hh:paraPr")
                    .into_iter()
                    .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
                    .unwrap();
                ["hp:case", "hp:default"].map(|b| {
                    shape
                        .child("hp:switch")
                        .child(b)
                        .child("hh:margin")
                        .child("hc:prev")
                        .attr("value")
                        .unwrap()
                        .parse()
                        .unwrap()
                })
            })
            .collect()
    }
    // 이것을 실패시키는 것: 각 거부 조건 삭제 또는 누락된 표지 요청/글자 모양을 임의로 대체.
    #[test]
    fn numbered_candidate_requires_each_independent_fact() {
        for case in [
            "bullet",
            "outline",
            "format",
            "percentage",
            "fixed",
            "atleast",
            "request",
            "marker_reference",
            "two_sizes",
            "body_font",
            "marker_font",
            "body_bold",
            "body_italic",
            "marker_bold",
            "marker_italic",
            "body_vertical",
            "body_relative",
            "body_offset",
            "marker_vertical",
            "marker_relative",
            "marker_offset",
            "other_level_token",
            "compound",
            "nonascii",
            "char_before",
            "overflow",
            "scope",
            "space_tail",
            "ratio",
            "object",
            "missing_percentage",
            "current_percentage",
            "authority",
            "profile",
        ] {
            let (mut p, mut s) = numbered_store(1);
            assert_eq!(
                numbered(&p, &s, LayoutProfile::WordCompatible, true),
                Some((CharShapeIndex::new(0), 644))
            );
            let mut body = true;
            let mut profile = LayoutProfile::WordCompatible;
            match case {
                "bullet" => {
                    s.push_bullet(hwpforge_core::BulletDef {
                        id: 1,
                        bullet_char: "•".into(),
                        checked_char: None,
                        use_image: false,
                        para_head: s.numbering_at(0).unwrap().levels[0].clone(),
                    });
                    s.para_shape_mut(p.para_shape_id).unwrap().heading_type = HeadingType::Bullet;
                }
                "outline" => {
                    s.para_shape_mut(p.para_shape_id).unwrap().heading_type = HeadingType::Outline
                }
                "format" | "compound" | "nonascii" | "other_level_token" => {
                    let mut def = s.numbering_at(0).unwrap().clone();
                    if case == "format" {
                        def.levels[0].num_format = NumberFormatType::CircledDigit;
                    } else {
                        def.levels[0].text = if case == "compound" {
                            "^1.^2."
                        } else if case == "other_level_token" {
                            "^10"
                        } else {
                            "제^1"
                        }
                        .into();
                    }
                    if case == "other_level_token" {
                        let mut head = def.levels[0].clone();
                        head.level = 10;
                        head.text = "^10".into();
                        def.levels.push(head);
                    }
                    s.push_numbering(def);
                    s.para_shape_mut(p.para_shape_id).unwrap().heading_id_ref = 2;
                }
                "percentage" => {
                    s.imported_percentages.insert(0, 239. / 240. * 100.);
                }
                "missing_percentage" => {
                    s.imported_percentages.remove(&0);
                }
                "current_percentage" => {
                    s.para_shape_mut(p.para_shape_id).unwrap().line_spacing = 101;
                }
                "fixed" => {
                    s.para_shape_mut(p.para_shape_id).unwrap().line_spacing_type =
                        LineSpacingType::Fixed
                }
                "atleast" => {
                    s.para_shape_mut(p.para_shape_id).unwrap().line_spacing_type =
                        LineSpacingType::AtLeast
                }
                "request" => {
                    s.list_marker_layouts.remove(&0);
                }
                "marker_reference" => s.list_marker_layouts.get_mut(&0).unwrap().char_shape = None,
                "body_font" | "marker_font" => {
                    s.push_font(crate::HwpxFont::new(1, "Unmeasured", "LATIN"));
                    for id in if case == "body_font" { vec![0, 1] } else { vec![2] } {
                        s.char_shape_mut(CharShapeIndex::new(id)).unwrap().font_ref.latin =
                            FontIndex::new(1);
                    }
                }
                "two_sizes" | "body_bold" | "body_italic" | "body_vertical" | "body_relative"
                | "body_offset" => {
                    let mut c = s.char_shape(CharShapeIndex::new(0)).unwrap().clone();
                    match case {
                        "two_sizes" => c.height = HwpUnit::new(1200).unwrap(),
                        "body_bold" => c.bold = true,
                        "body_italic" => c.italic = true,
                        "body_vertical" => c.vertical_position = VerticalPosition::Superscript,
                        "body_relative" => c.rel_sz = 99,
                        _ => c.char_offset = 1,
                    }
                    let id = s.push_char_shape(c);
                    p.runs.insert(0, Run::text("B", id));
                }
                "marker_bold" | "marker_italic" | "marker_vertical" | "marker_relative"
                | "marker_offset" => {
                    let c = s.char_shape_mut(CharShapeIndex::new(2)).unwrap();
                    match case {
                        "marker_bold" => c.bold = true,
                        "marker_italic" => c.italic = true,
                        "marker_vertical" => c.vertical_position = VerticalPosition::Superscript,
                        "marker_relative" => c.rel_sz = 99,
                        _ => c.char_offset = 1,
                    }
                }
                "char_before" => {
                    s.para_shape_mut(p.para_shape_id).unwrap().spacing_before =
                        hwpforge_core::ParagraphMeasure::from_char_count(
                            hwpforge_core::CharCount::from_ticks(0),
                        )
                }
                "overflow" => {
                    s.para_shape_mut(p.para_shape_id).unwrap().spacing_before =
                        hwpforge_core::ParagraphMeasure::from_hwp_unit(
                            HwpUnit::new(100_000_000).unwrap(),
                        )
                }
                "scope" => body = false,
                "space_tail" => p.runs[0].content = RunContent::Text("A ".into()),
                "ratio" => s.char_shape_mut(CharShapeIndex::new(1)).unwrap().ratio = 99,
                "object" => p.runs.insert(
                    0,
                    Run::image(
                        hwpforge_core::Image::new(
                            "",
                            HwpUnit::new(1000).unwrap(),
                            HwpUnit::new(1000).unwrap(),
                            hwpforge_core::ImageFormat::Png,
                        ),
                        CharShapeIndex::new(0),
                    ),
                ),
                "authority" => s.imported_paragraph_marks = false,
                "profile" => profile = LayoutProfile::Hancom,
                _ => unreachable!(),
            }
            // The common tail and compatible geometry still qualify except in the two tail-specific rows.
            if !matches!(case, "space_tail" | "ratio") {
                assert_eq!(replacement(&p, &s).unwrap(), Some(CharShapeIndex::new(0)), "{case}");
            }
            assert_eq!(numbered(&p, &s, profile, body), None, "{case}");
            // These valid encodes independently verify preservation. Outline requests are invalid
            // by contract; remove the request only after checking the kind predicate above.
            if case == "outline" {
                s.list_marker_layouts.remove(&0);
            }
            if matches!(case, "scope" | "profile") {
                continue;
            }
            let d = number_document(vec![p]);
            let out = encode_numbers(&d, &s);
            assert_eq!(
                encoded_prev(&out.bytes)[0],
                if case == "overflow" {
                    [100_000_000, 200_000_000]
                } else if case == "char_before" {
                    [0, 1]
                } else {
                    [0, 0]
                },
                "{case}"
            );
            assert!(
                !out.warnings
                    .iter()
                    .any(|w| matches!(w, EncodeWarning::ParagraphEndMarkReplaced { .. })),
                "{case}"
            );
        }
    }

    // 이것을 실패시키는 것: 문단마다 파생 모양 복제, 표지 요청 복사 누락, 준비 키 누락을 조용히 무시.
    #[test]
    fn numbered_projection_interns_keys_and_checks_emission() {
        let (p, mut s) = numbered_store(1);
        let mut other = p.clone();
        let mut c = s.char_shape(CharShapeIndex::new(1)).unwrap().clone();
        c.height = HwpUnit::new(1400).unwrap();
        other.end_char_shape = Some(s.push_char_shape(c));
        let d = number_document(vec![p.clone(), p.clone(), p, other]);
        let (out, mut plan) = prepare(&d, &s).unwrap();
        assert_eq!(out.para_shape_count(), s.para_shape_count() + 2);
        assert_eq!(plan.definitions.len(), 2);
        for ((source, _, _), target) in &plan.definitions {
            assert_eq!(
                out.list_marker_layouts.get(&(*target as u32)),
                s.list_marker_layouts.get(&(*source as u32))
            );
            let mut derived = out.para_shape(ParaShapeIndex::new(*target)).unwrap().clone();
            let original = s.para_shape(ParaShapeIndex::new(*source)).unwrap();
            derived.spacing_before = original.spacing_before;
            assert_eq!(&derived, original);
        }
        assert!(plan.finish().is_err());
        plan.definitions.clear();
        assert!(matches!(
            plan.output(
                &d.sections()[0].paragraphs[0],
                &[PathSeg::Section(0), PathSeg::BodyParagraph(0)]
            ),
            Err(HwpxError::InvalidStructure { .. })
        ));
    }

    // 이것을 실패시키는 것: 근사 장부가 파생 위치 대신 Core 원본 위치로 돌아가 가산을 버림.
    #[test]
    fn first_use_head_approximation_keeps_requested_rise() {
        // A directly constructed store with start 0 forces the ledger approximation;
        // DOCX import instead materializes a literal zero marker and cannot create this input.
        for larger_first in [true, false] {
            let (p, mut s) = numbered_store(0);
            let second = s.push_para_shape(s.para_shape(p.para_shape_id).unwrap().clone());
            s.imported_percentages.insert(second.get() as u32, 100.);
            let mut layout = s.list_marker_layouts[&0];
            layout.char_shape = Some(CharShapeIndex::new(0));
            s.list_marker_layouts.insert(second.get() as u32, layout);
            let mut q = p.clone();
            q.para_shape_id = second;
            let a = crate::list_marker_layout::paragraph_requirement(&s, &p, p.para_shape_id)
                .unwrap()
                .unwrap();
            let b = crate::list_marker_layout::paragraph_requirement(&s, &q, q.para_shape_id)
                .unwrap()
                .unwrap();
            assert_ne!(a.metrics, b.metrics);
            let d = number_document(if larger_first { vec![p, q] } else { vec![q, p] });
            let out = encode_numbers(&d, &s);
            assert!(out.warnings.iter().any(|w| matches!(w, EncodeWarning::ContentLost { kind, .. } if kind == "list_marker_conflict")));
            assert!(!out
                .warnings
                .iter()
                .any(|w| matches!(w, EncodeWarning::ListNumberingSplit { .. })));
            use crate::test_support::xml;
            let header = xml::Element::parse(&part(&out.bytes, "Contents/header.xml"));
            assert_eq!(header.descendants("hh:numbering").len(), 1);
            assert_eq!(
                encoded_prev(&out.bytes),
                if larger_first { vec![[644, 1288], [0, 0]] } else { vec![[0, 0], [644, 1288]] }
            );
        }
    }
    // 이것을 실패시키는 것: 상자 성장분이 rise를 넘을 때 판정값의 0 clamp 제거.
    // Negative values and zero both allocate no derived shape, so encoding alone cannot detect this.
    #[test]
    fn numbered_rise_clamps_before_shape_selection() {
        let (p, mut s) = numbered_store(1);
        s.replace_font("Malgun Gothic", "Cambria");
        for id in [1, 2] {
            s.char_shape_mut(CharShapeIndex::new(id)).unwrap().height = HwpUnit::new(9600).unwrap();
        }
        s.para_shape_mut(p.para_shape_id).unwrap().line_spacing = 115;
        s.imported_percentages.insert(0, 115.);
        assert_eq!(
            numbered(&p, &s, LayoutProfile::WordCompatible, true),
            Some((CharShapeIndex::new(0), 0))
        );
    }
    fn latin_number(
        family: &str,
        end: i32,
        marker: i32,
        percent: f64,
        before: i32,
    ) -> (Paragraph, HwpxStyleStore) {
        let (p, mut s) = numbered_store(1);
        s.replace_font("Malgun Gothic", family);
        s.char_shape_mut(CharShapeIndex::new(1)).unwrap().height = HwpUnit::new(end).unwrap();
        s.char_shape_mut(CharShapeIndex::new(2)).unwrap().height = HwpUnit::new(marker).unwrap();
        let shape = s.para_shape_mut(p.para_shape_id).unwrap();
        shape.line_spacing = percent.round() as i32;
        shape.spacing_before =
            hwpforge_core::ParagraphMeasure::from_hwp_unit(HwpUnit::new(before).unwrap());
        s.imported_percentages.insert(0, percent);
        (p, s)
    }
    fn assert_number_output(out: &crate::EncodeOutcome, expected: &[(i32, i32, usize)]) {
        use crate::test_support::xml;
        let header = xml::Element::parse(&part(&out.bytes, "Contents/header.xml"));
        let section = xml::Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        let paragraphs = section.descendants("hp:p");
        assert_eq!(paragraphs.len(), expected.len());
        for (p, &(percentage, before, end)) in paragraphs.into_iter().zip(expected) {
            let shape = header
                .descendants("hh:paraPr")
                .into_iter()
                .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
                .unwrap();
            for (branch, factor) in [("hp:case", 1), ("hp:default", 2)] {
                let branch = shape.child("hp:switch").child(branch);
                assert_eq!(branch.child("hh:lineSpacing").attr("type"), Some("PERCENT"));
                assert_eq!(
                    branch.child("hh:lineSpacing").attr("value"),
                    Some(percentage.to_string().as_str())
                );
                let margin = branch.child("hh:margin");
                assert_eq!(margin.child("hc:right").attr("value"), Some("0"));
                assert_eq!(margin.child("hc:next").attr("value"), Some("0"));
                let prev = margin.child("hc:prev");
                assert_eq!(prev.attr("unit"), Some("HWPUNIT"));
                assert_eq!(prev.attr("value"), Some((before * factor).to_string().as_str()));
            }
            let auto = shape.child("hh:autoSpacing");
            assert_eq!([auto.attr("eAsianEng"), auto.attr("eAsianNum")], [Some("0"), Some("1")]);
            let last = p.children.iter().rfind(|r| r.name == "hp:run").unwrap();
            assert_eq!(last.attr("charPrIDRef"), Some(end.to_string().as_str()));
        }
    }
    // 이것을 실패시키는 것: 캐시 열 혼동, base 여유 누락, 크기 복원 누락, 슬롯 상수화,
    // dB 누락, 연속 높이 사용, 반올림 합치기, 원본 before 중복 가산.
    #[test]
    fn compressed_marker_preserves_effective_size_and_requested_slot() {
        for (family, percent, marker, source, slot, before, base, relative, width) in [
            ("Cambria", 100., 1600, 0, 1800, 474, 1470, 109, 330),
            ("Cambria", 100., 2000, 0, 1800, 854, 1470, 136, 330),
            ("Calibri", 100., 1600, 0, 1800, 477, 1575, 102, 225),
            ("Cambria", 100., 1600, 0, 2835, 474, 1470, 109, 1365),
            ("Cambria", 259. / 240. * 100., 1600, 0, 1800, 475, 1470, 109, 330),
            ("Cambria", 100., 1600, 600, 1800, 1074, 1470, 109, 330),
        ] {
            let (p, mut store) = latin_number(family, marker, marker, percent, source);
            store.list_marker_layouts.get_mut(&0).unwrap().text_start =
                hwpforge_blueprint::ListTextStart::FromAnchor(HwpUnit::new(slot).unwrap());
            let original = store.clone();
            let out = encode_numbers(&number_document(vec![p]), &store);
            let header =
                crate::test_support::xml::Element::parse(&part(&out.bytes, "Contents/header.xml"));
            let head = header.descendants("hh:paraHead")[0];
            let character = header
                .descendants("hh:charPr")
                .into_iter()
                .find(|c| c.attr("id") == head.attr("charPrIDRef"))
                .unwrap();
            assert_eq!(head.attr("widthAdjust"), Some(width.to_string().as_str()));
            assert_eq!(character.attr("height"), Some(base.to_string().as_str()));
            for language in ["hangul", "latin", "hanja", "japanese", "other", "symbol", "user"] {
                assert_eq!(
                    character.child("hh:relSz").attr(language),
                    Some(relative.to_string().as_str())
                );
                assert_eq!(character.child("hh:offset").attr(language), Some("0"));
            }
            assert_eq!(encoded_prev(&out.bytes), [[before, before * 2]]);
            assert_eq!(store, original);
        }
    }
    // 이것을 실패시키는 것: 두 자리 상한/미지원 공유/LEFT 계약/최종 가산 범위/표현 범위 보호 삭제.
    #[test]
    fn compressed_marker_admission_and_ranges_preserve_existing_projection() {
        for (marker, percent, expected) in
            [(1600, 115., 354), (9600, 100., 1012), (8000, 100., 883)]
        {
            let (p, store) = latin_number("Cambria", marker, marker, percent, 0);
            let result =
                decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap();
            assert_eq!(result.before, expected);
            assert_eq!(result.marker, None);
        }
        for (source, before, changed) in [(99_999_526, 474, true), (99_999_527, 0, false)] {
            let (p, store) = latin_number("Cambria", 1600, 1600, 100., source);
            let result =
                decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap();
            assert_eq!(result.before, before);
            assert_eq!(result.changed(&p), changed);
        }
        let (p, mut store) = latin_number("Cambria", 1600, 1600, 100., 0);
        for admission in [
            Admission { marker: false, single_digit: true },
            Admission { marker: true, single_digit: false },
        ] {
            let result =
                decide(&p, &store, LayoutProfile::WordCompatible, true, admission).unwrap();
            assert_eq!(result.before, 370);
            assert_eq!(result.marker, None);
        }
        store.list_marker_layouts.get_mut(&0).unwrap().align =
            hwpforge_blueprint::ListMarkerAlign::Right;
        assert_eq!(
            decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                .unwrap()
                .marker,
            None
        );
        store.list_marker_layouts.get_mut(&0).unwrap().align =
            hwpforge_blueprint::ListMarkerAlign::Left;
        let mut head = crate::style_store::fidelity::HeadMetrics::generated(1);
        head.text_offset_type = "PERCENT".into();
        head.text_offset = 0;
        store.header_fidelity.numbering.entry(1).or_default().insert(1, head);
        assert_eq!(
            decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                .unwrap()
                .marker,
            None
        );
        store.header_fidelity.numbering.clear();
        let mut definition = store.numbering_at(0).unwrap().clone();
        definition.levels[0].start = 8;
        store.push_numbering(definition);
        store.para_shape_mut(p.para_shape_id).unwrap().heading_id_ref = 2;
        let (_, plan) = prepare(&number_document(vec![p.clone(), p.clone(), p]), &store).unwrap();
        assert!(plan
            .records
            .values()
            .all(|record| record.decision.before == 370 && record.decision.marker.is_none()));
        // 이것을 실패시키는 것: 한 em 명목폭 계약 삭제로 기존 슬롯 폭을 바꿈.
        for text in ["^1", "Prefix ^1."] {
            let (p, mut store) = latin_number("Cambria", 1600, 1600, 100., 0);
            let mut definition = store.numbering_at(0).unwrap().clone();
            definition.levels[0].text = text.into();
            store.push_numbering(definition);
            store.para_shape_mut(p.para_shape_id).unwrap().heading_id_ref = 2;
            let result =
                decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap();
            assert_eq!(result.before, 370);
            assert_eq!(result.marker, None);
        }
        for vertical in ["TOP", "CENTER", "BOTTOM", "other"] {
            let (p, mut store) = latin_number("Cambria", 1600, 1600, 100., 0);
            store.para_shape_mut(p.para_shape_id).unwrap().vertical_align = vertical.into();
            let result =
                decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap();
            assert_eq!(result.before, 370);
            assert_eq!(result.marker, None);
        }
        let (p, mut store) = latin_number("Cambria", 1600, 1600, 100., 0);
        store.list_marker_layouts.get_mut(&0).unwrap().text_start =
            hwpforge_blueprint::ListTextStart::AfterMarker(HwpUnit::new(300).unwrap());
        assert_eq!(
            decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                .unwrap()
                .before,
            370
        );
        for variation in ["offset", "unit", "alignment"] {
            let (p, mut store) = latin_number("Cambria", 1600, 1600, 100., 0);
            let mut head = crate::style_store::fidelity::HeadMetrics::generated(0);
            head.text_offset = 0;
            match variation {
                "offset" => head.text_offset = 1,
                "unit" => head.text_offset_type = "HWPUNIT".into(),
                _ => head.align = "RIGHT".into(),
            }
            store.header_fidelity.numbering.entry(1).or_default().insert(1, head);
            let result =
                decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap();
            assert_eq!(result.before, 370, "{variation}");
            assert_eq!(result.marker, None, "{variation}");
        }
    }
    // 이것을 실패시키는 것: 원본 배수로 grow, 정수 원본으로 비율 계산, 출력 배수 하한 재검사, 상자 경쟁/포화 식 변경.
    // The table is independently calculated. Placement was measured for the 100 percent
    // body with 11/14/16/20 point markers in Cambria and 11/16 point markers in Calibri,
    // and for 115 percent with 11/16 point markers in Cambria. Other rows, including
    // fractional sources and 80/96 point markers, are calculation-only contracts.
    #[test]
    fn numbered_latin_percentages_and_rise_follow_output_box_growth() {
        for (family, percent, spacing, additions) in [
            ("Cambria", 100., 87, [0, 95, 285, 474, 854]),
            ("Cambria", 115., 100, [0, 95, 285, 354, 334]),
            ("Cambria", 150., 131, [0, 95, 285, 317, 173]),
            ("Calibri", 100., 85, [0, 95, 286, 477, 858]),
            ("Calibri", 115., 97, [0, 95, 286, 477, 858]),
            ("Calibri", 150., 127, [0, 95, 286, 458, 331]),
        ] {
            for (size, addition) in [1100, 1200, 1400, 1600, 2000].into_iter().zip(additions) {
                let (p, s) = latin_number(family, size, size, percent, 0);
                let decision =
                    decide(&p, &s, LayoutProfile::WordCompatible, true, Admission::default())
                        .unwrap();
                assert_eq!(decision.spacing, Some(spacing), "{family}/{percent}/{size}");
                assert_eq!(decision.before, addition, "{family}/{percent}/{size}");
                let replaced = size > 1100;
                let d = number_document(vec![p]);
                let out = encode_numbers(&d, &s);
                assert_number_output(&out, &[(spacing, addition, usize::from(!replaced))]);
                assert_eq!(
                    out.warnings
                        .iter()
                        .filter(|w| matches!(w, EncodeWarning::ParagraphEndMarkReplaced { .. }))
                        .count(),
                    usize::from(replaced)
                );
            }
        }
        for (family, percent, spacing, before) in [
            ("Cambria", 241. / 240. * 100., 88, 475),
            ("Cambria", 259. / 240. * 100., 94, 475),
            ("Cambria", 275. / 240. * 100., 100, 354),
            ("Calibri", 259. / 240. * 100., 91, 477),
            ("Calibri", 275. / 240. * 100., 97, 477),
            ("Cambria", 239. / 240. * 100., 100, 0),
        ] {
            let (p, s) = latin_number(family, 1600, 1600, percent, 0);
            let out = encode_numbers(&number_document(vec![p]), &s);
            assert_number_output(&out, &[(spacing, before, usize::from(percent < 100.))]);
        }
        for (size, percent, spacing, before) in [
            (9600, 115., 100, 0),
            (8000, 115., 100, 36),
            (9600, 100., 87, 1012),
            (8000, 100., 87, 883),
        ] {
            let (p, s) = latin_number("Cambria", size, size, percent, 0);
            let decision =
                decide(&p, &s, LayoutProfile::WordCompatible, true, Admission::default()).unwrap();
            assert_eq!(decision.before, before);
            assert_number_output(
                &encode_numbers(&number_document(vec![p]), &s),
                &[(spacing, before, 0)],
            );
        }
        let (p, s) = latin_number("Cambria", 1600, 1600, 100., 600);
        assert_number_output(&encode_numbers(&number_document(vec![p]), &s), &[(87, 1074, 0)]);
    }
    // 이것을 실패시키는 것: 가산 범위 실패에서 끝 또는 백분율만 복원, default 포장값에 물리 상한 적용, CHAR 단위 가산.
    #[test]
    fn numbered_overflow_cancels_the_whole_projection() {
        for (source, expected, percentage, end, changed) in [
            (99_999_526, 100_000_000, 87, 0, true),
            (99_999_527, 99_999_527, 100, 1, false),
            (99_999_630, 99_999_630, 100, 1, false),
            (99_999_631, 99_999_631, 100, 1, false),
            (99_999_640, 99_999_640, 100, 1, false),
        ] {
            let (p, s) = latin_number("Cambria", 1600, 1600, 100., source);
            let decision =
                decide(&p, &s, LayoutProfile::WordCompatible, true, Admission::default()).unwrap();
            assert_eq!(decision.output_end, Some(CharShapeIndex::new(end)));
            assert_eq!(decision.spacing, if changed { Some(87) } else { None });
            assert_eq!(decision.before, if changed { 474 } else { 0 });
            let d = number_document(vec![p]);
            let (_, plan) = prepare(&d, &s).unwrap();
            assert_eq!(plan.changed(), changed);
            let out = encode_numbers(&d, &s);
            assert_number_output(&out, &[(percentage, expected, end)]);
            assert_eq!(
                out.warnings
                    .iter()
                    .filter(|w| matches!(w, EncodeWarning::ParagraphEndMarkReplaced { .. }))
                    .count(),
                usize::from(changed)
            );
        }
        let (p, mut s) = latin_number("Cambria", 1600, 1600, 100., 0);
        s.para_shape_mut(p.para_shape_id).unwrap().spacing_before =
            hwpforge_core::ParagraphMeasure::from_char_count(hwpforge_core::CharCount::from_ticks(
                1,
            ));
        assert_eq!(
            decide(&p, &s, LayoutProfile::WordCompatible, true, Admission::default()).unwrap(),
            Decision::identity(&p)
        );
    }
    // 이것을 실패시키는 것: 치환/양수 가산을 spacing의 필수조건으로 삼기, 없는 끝 발명, 기존 before에서 grow 차감.
    #[test]
    fn numbered_spacing_survives_without_replacement_or_positive_addition() {
        for (end, marker, before, expected_end) in
            [(1100, 1100, 0, 1), (1600, 1100, 0, 0), (1100, 1600, 475, 1)]
        {
            let (p, s) = latin_number("Cambria", end, marker, 100., before);
            let d = number_document(vec![p.clone()]);
            let out = encode_numbers(&d, &s);
            assert_number_output(&out, &[(87, before, expected_end)]);
            assert_eq!(
                out.warnings
                    .iter()
                    .filter(|w| matches!(w, EncodeWarning::ParagraphEndMarkReplaced { .. }))
                    .count(),
                usize::from(end > 1100)
            );
            let mut absent = p;
            absent.end_char_shape = None;
            let out = encode_numbers(&number_document(vec![absent]), &s);
            let section = crate::test_support::xml::Element::parse(&part(
                &out.bytes,
                "Contents/section0.xml",
            ));
            assert!(section
                .child("hp:p")
                .children
                .iter()
                .all(|r| r.name != "hp:run" || !r.children.is_empty()));
            let h =
                crate::test_support::xml::Element::parse(&part(&out.bytes, "Contents/header.xml"));
            let shape = h
                .descendants("hh:paraPr")
                .into_iter()
                .find(|s| s.attr("id") == section.child("hp:p").attr("paraPrIDRef"))
                .unwrap();
            for branch in ["hp:case", "hp:default"] {
                assert_eq!(
                    shape.child("hp:switch").child(branch).child("hh:lineSpacing").attr("value"),
                    Some("87")
                );
            }
            assert!(!out
                .warnings
                .iter()
                .any(|w| matches!(w, EncodeWarning::ParagraphEndMarkReplaced { .. })));
            assert_eq!(encoded_prev(&out.bytes), [[before, before * 2]]);
        }
        // A dominant unreplaced marker keeps its repeated advance residual (calculation only).
        let advance = 0.87_f64 * 1600. + 475.;
        assert!((advance - 1764.697265625 - 102.302734375).abs() < 1e-9);
    }
    // 이것을 실패시키는 것: spacing 요청/auto-spacing 복사 누락, 최종 위치 대신 원본 위치로 장부 기록.
    #[test]
    fn numbered_spacing_keeps_marker_layout_and_automatic_spacing() {
        let (p, s) = latin_number("Cambria", 1100, 1100, 100., 0);
        let source = s.clone();
        let d = number_document(vec![p]);
        let out = encode_numbers(&d, &s);
        assert_number_output(&out, &[(87, 0, 1)]);
        use crate::test_support::xml;
        let h = xml::Element::parse(&part(&out.bytes, "Contents/header.xml"));
        let section = xml::Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        let p = section.child("hp:p");
        let shape = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        for (branch, left) in [("hp:case", "1800"), ("hp:default", "3600")] {
            let margin = shape.child("hp:switch").child(branch).child("hh:margin");
            assert_eq!(margin.child("hc:left").attr("value"), Some(left));
            assert_eq!(margin.child("hc:left").attr("unit"), Some("HWPUNIT"));
            assert_eq!(margin.child("hc:intent").attr("value"), Some("0"));
            assert_eq!(margin.child("hc:intent").attr("unit"), Some("HWPUNIT"));
            assert_eq!(margin.child("hc:right").attr("value"), Some("0"));
            assert_eq!(margin.child("hc:next").attr("value"), Some("0"));
        }
        let auto = shape.child("hh:autoSpacing");
        assert_eq!([auto.attr("eAsianEng"), auto.attr("eAsianNum")], [Some("0"), Some("1")]);
        let heading = shape.child("hh:heading");
        assert_eq!(heading.attr("type"), Some("NUMBER"));
        let numbering = h
            .descendants("hh:numbering")
            .into_iter()
            .find(|n| n.attr("id") == heading.attr("idRef"))
            .unwrap();
        let level = heading.attr("level").unwrap().parse::<u32>().unwrap() + 1;
        let head = numbering
            .children
            .iter()
            .find(|n| n.attr("level") == Some(level.to_string().as_str()))
            .unwrap();
        assert_eq!(head.attr("charPrIDRef"), Some("2"));
        assert_eq!(s, source);
        assert_eq!(out.bytes, encode_numbers(&d, &s).bytes);
    }
    // 이것을 실패시키는 것: 가산 intern 키를 원본 위치로 축소하여 두 출력 비율을 병합.
    // Distinct marker/body faces are an arithmetic contract; their layout has not been measured.
    #[test]
    fn equal_rise_additions_keep_distinct_spacing_bases() {
        let (p, mut s) = latin_number("Cambria", 1200, 1200, 100., 0);
        s.push_font(crate::HwpxFont::new(1, "Calibri", "LATIN"));
        s.push_font(crate::HwpxFont::new(2, "Malgun Gothic", "LATIN"));
        s.char_shape_mut(CharShapeIndex::new(2)).unwrap().font_ref.latin = FontIndex::new(2);
        let mut q = p.clone();
        for original in [0, 1] {
            let mut shape = s.char_shape(CharShapeIndex::new(original)).unwrap().clone();
            shape.font_ref.latin = FontIndex::new(1);
            let id = s.push_char_shape(shape);
            if original == 0 {
                q.runs[0].char_shape_id = id;
            } else {
                q.end_char_shape = Some(id);
            }
        }
        let d = number_document(vec![p, q]);
        let (store, plan) = prepare(&d, &s).unwrap();
        assert_eq!(plan.spacing.definitions.len(), 2);
        assert_eq!(plan.definitions.len(), 2);
        assert_eq!(store.para_shape_count(), s.para_shape_count() + 4);
        let out = encode_numbers(&d, &s);
        assert_number_output(&out, &[(87, 95, 0), (85, 95, 3)]);
        let section =
            crate::test_support::xml::Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        let ps = section.descendants("hp:p");
        assert_ne!(ps[0].attr("paraPrIDRef"), ps[1].attr("paraPrIDRef"));
    }
    // 이것을 실패시키는 것: 빈/줄바꿈만/빈 끝줄을 번호 spacing에 허용하거나 마지막 run만 보고 판정.
    #[test]
    fn numbered_spacing_requires_text_and_a_nonempty_last_line() {
        for (runs, percentage, end) in [
            (vec![""], 100, 1),
            (vec!["\n"], 100, 1),
            (vec!["\n\n"], 100, 1),
            (vec!["A\n"], 100, 1),
            (vec!["A", "\n", ""], 100, 1),
            (vec!["\nA"], 87, 0),
            (vec!["A\n\nB"], 87, 0),
        ] {
            let (mut p, s) = latin_number("Cambria", 1600, 1600, 100., 0);
            p.runs = runs.into_iter().map(|t| Run::text(t, CharShapeIndex::new(0))).collect();
            let out = encode_numbers(&number_document(vec![p]), &s);
            assert_number_output(
                &out,
                &[(percentage, if percentage == 87 { 370 } else { 0 }, end)],
            );
        }
    }
    // 이것을 실패시키는 것: 치환 없는 번호에서 표지/본문 자격을 생략하거나 잘못된 자기 수준 토큰을 허용.
    #[test]
    fn numbered_spacing_and_replacement_share_marker_and_body_eligibility() {
        for end in [1100, 1600] {
            for rejection in [
                "request",
                "marker_reference",
                "format",
                "token",
                "compound",
                "literal",
                "nonascii_marker",
                "body_bold",
                "body_italic",
                "body_zero",
                "marker_zero",
                "marker_bold",
                "marker_italic",
                "body_vertical",
                "body_relative",
                "body_offset",
                "marker_vertical",
                "marker_relative",
                "marker_offset",
                "two_sizes",
                "two_faces",
                "marker_face",
                "object",
                "authority",
                "below",
                "nonfinite",
                "mismatch",
                "atleast",
                "fixed",
                "bullet",
                "outline",
            ] {
                let (mut p, mut s) = latin_number("Cambria", end, 1600, 100., 0);
                let baseline =
                    decide(&p, &s, LayoutProfile::WordCompatible, true, Admission::default())
                        .unwrap();
                assert_eq!(baseline.spacing, Some(87));
                match rejection {
                    "request" => {
                        s.list_marker_layouts.clear();
                    }
                    "marker_reference" => {
                        s.list_marker_layouts.get_mut(&0).unwrap().char_shape = None
                    }
                    "format" | "token" | "compound" | "literal" | "nonascii_marker" => {
                        let mut def = s.numbering_at(0).unwrap().clone();
                        if rejection == "format" {
                            def.levels[0].num_format = NumberFormatType::RomanCapital;
                        } else {
                            def.levels[0].text = match rejection {
                                "token" => "^10",
                                "compound" => "^1.^2.",
                                "literal" => "0.",
                                _ => "제^1",
                            }
                            .into();
                        }
                        s.push_numbering(def);
                        s.para_shape_mut(p.para_shape_id).unwrap().heading_id_ref = 2;
                    }
                    "body_bold" | "body_italic" | "body_vertical" | "body_relative"
                    | "body_offset" | "body_zero" => {
                        let c = s.char_shape_mut(CharShapeIndex::new(0)).unwrap();
                        match rejection {
                            "body_zero" => c.height = HwpUnit::ZERO,
                            "body_bold" => c.bold = true,
                            "body_italic" => c.italic = true,
                            "body_vertical" => c.vertical_position = VerticalPosition::Superscript,
                            "body_relative" => c.rel_sz = 99,
                            _ => c.char_offset = 1,
                        }
                    }
                    "marker_bold" | "marker_italic" | "marker_vertical" | "marker_relative"
                    | "marker_offset" | "marker_zero" => {
                        let c = s.char_shape_mut(CharShapeIndex::new(2)).unwrap();
                        match rejection {
                            "marker_zero" => c.height = HwpUnit::ZERO,
                            "marker_bold" => c.bold = true,
                            "marker_italic" => c.italic = true,
                            "marker_vertical" => {
                                c.vertical_position = VerticalPosition::Superscript
                            }
                            "marker_relative" => c.rel_sz = 99,
                            _ => c.char_offset = 1,
                        }
                    }
                    "two_sizes" | "two_faces" => {
                        let mut shape = s.char_shape(CharShapeIndex::new(0)).unwrap().clone();
                        if rejection == "two_sizes" {
                            shape.height = HwpUnit::new(1200).unwrap();
                        } else {
                            s.push_font(crate::HwpxFont::new(1, "Calibri", "LATIN"));
                            shape.font_ref.latin = FontIndex::new(1);
                        }
                        let id = s.push_char_shape(shape);
                        p.runs.insert(0, Run::text("B", id));
                    }
                    "marker_face" => {
                        s.push_font(crate::HwpxFont::new(1, "Unmeasured", "LATIN"));
                        s.char_shape_mut(CharShapeIndex::new(2)).unwrap().font_ref.latin =
                            FontIndex::new(1);
                    }
                    "object" => p.runs.insert(
                        0,
                        Run::control(
                            hwpforge_core::control::Control::footnote(vec![]),
                            CharShapeIndex::new(0),
                        ),
                    ),
                    "authority" => s.imported_paragraph_marks = false,
                    "below" => {
                        s.imported_percentages.insert(0, 239. / 240. * 100.);
                    }
                    "nonfinite" => {
                        s.imported_percentages.insert(0, f64::NAN);
                    }
                    "mismatch" => s.para_shape_mut(p.para_shape_id).unwrap().line_spacing = 101,
                    "atleast" => {
                        s.para_shape_mut(p.para_shape_id).unwrap().line_spacing_type =
                            LineSpacingType::AtLeast
                    }
                    "fixed" => {
                        s.para_shape_mut(p.para_shape_id).unwrap().line_spacing_type =
                            LineSpacingType::Fixed
                    }
                    "bullet" => {
                        s.para_shape_mut(p.para_shape_id).unwrap().heading_type =
                            HeadingType::Bullet
                    }
                    "outline" => {
                        s.para_shape_mut(p.para_shape_id).unwrap().heading_type =
                            HeadingType::Outline
                    }
                    _ => unreachable!(),
                }
                assert_eq!(
                    decide(&p, &s, LayoutProfile::WordCompatible, true, Admission::default())
                        .unwrap(),
                    Decision::identity(&p),
                    "{rejection}/{end}"
                );
            }
        }
    }
    // 이것을 실패시키는 것: 비ASCII 기존 치환 차단, 작은 끝 호환성 삭제, 같은 끝에 불필요한 plain 제한, 마지막 공백 trim.
    #[test]
    fn numbered_end_and_non_ascii_boundaries_preserve_existing_selection() {
        for text in ["A\tB", "A\rB", "é", "A–B", "한글"] {
            let (mut p, s) = latin_number("Cambria", 1600, 1600, 100., 0);
            p.runs[0].content = RunContent::Text(text.into());
            let result =
                decide(&p, &s, LayoutProfile::WordCompatible, true, Admission::default()).unwrap();
            assert_eq!(result.spacing, None);
            assert_eq!(result.before, 354);
            assert_eq!(result.output_end, Some(CharShapeIndex::new(0)));
        }
        for end in [900, 1100, 1600] {
            for kind in ["normal", "bold", "ratio", "offset", "face"] {
                let (p, mut s) = latin_number("Cambria", end, 1600, 100., 0);
                match kind {
                    "face" => {
                        s.push_font(crate::HwpxFont::new(1, "Calibri", "LATIN"));
                        s.char_shape_mut(CharShapeIndex::new(1)).unwrap().font_ref.latin =
                            FontIndex::new(1);
                    }
                    "bold" => s.char_shape_mut(CharShapeIndex::new(1)).unwrap().bold = true,
                    "ratio" => s.char_shape_mut(CharShapeIndex::new(1)).unwrap().ratio = 99,
                    "offset" => s.char_shape_mut(CharShapeIndex::new(1)).unwrap().char_offset = 1,
                    _ => {}
                }
                let r = decide(&p, &s, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap();
                let eligible =
                    kind != "offset" && kind != "face" && (end == 1100 || kind != "ratio");
                assert_eq!(r.spacing, eligible.then_some(87), "{end}/{kind}");
            }
        }
        for text in ["A ", "A\n "] {
            for end in [1100, 1600] {
                let (mut p, s) = latin_number("Cambria", end, 1600, 100., 0);
                p.runs[0].content = RunContent::Text(text.into());
                let r = decide(&p, &s, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap();
                assert_eq!(r.output_end, p.end_char_shape);
                assert_eq!(r.spacing, (end == 1100).then_some(87));
            }
        }
    }
    // 이것을 실패시키는 것: unused script/빈 run/run 분리/문단 순서에 따른 상태 누출 또는 글꼴 모델 한쪽만 교환.
    #[test]
    fn numbered_output_depends_on_effective_text_facts() {
        for (family, spacing, before) in [("Cambria", 87, 474), ("Calibri", 85, 477)] {
            let (mut p, mut s) = latin_number(family, 1600, 1600, 100., 0);
            p.runs[0].content = RunContent::Text("A\nB".into());
            let expected =
                decide(&p, &s, LayoutProfile::WordCompatible, true, Admission::default()).unwrap();
            assert_eq!((expected.spacing, expected.before), (Some(spacing), before));
            for id in [0, 1] {
                s.char_shape_mut(CharShapeIndex::new(id)).unwrap().font_ref.hangul =
                    FontIndex::new(99);
            }
            assert_eq!(
                decide(&p, &s, LayoutProfile::WordCompatible, true, Admission::default()).unwrap(),
                expected
            );
            p.runs = ["", "A", "\n", "", "B", ""]
                .into_iter()
                .map(|t| Run::text(t, CharShapeIndex::new(0)))
                .collect();
            assert_eq!(
                decide(&p, &s, LayoutProfile::WordCompatible, true, Admission::default()).unwrap(),
                expected
            );
            let mut q = p.clone();
            q.end_char_shape = Some(CharShapeIndex::new(0));
            q.runs = vec![Run::text("second", CharShapeIndex::new(0))];
            let mut outcomes = Vec::new();
            for ps in [vec![p.clone(), q.clone()], vec![q.clone(), p.clone()]] {
                let d = number_document(ps);
                let (store, plan) = prepare(&d, &s).unwrap();
                let mut mapped = BTreeMap::new();
                for (path, record) in plan.records {
                    let PathSeg::BodyParagraph(index) = path[1] else { panic!("body") };
                    let text = d.sections()[0].paragraphs[index]
                        .runs
                        .iter()
                        .filter_map(|r| r.content.as_text())
                        .collect::<String>();
                    mapped.insert(
                        text,
                        (
                            record.decision,
                            store.para_shape(record.final_position).unwrap().line_spacing,
                        ),
                    );
                }
                outcomes.push(mapped);
            }
            assert_eq!(outcomes[0], outcomes[1]);
            let (same, mut store) = latin_number(family, 1100, 1100, 100., 0);
            let expected =
                decide(&same, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap();
            store.char_shape_mut(CharShapeIndex::new(0)).unwrap().font_ref.hangul =
                FontIndex::new(98);
            store.char_shape_mut(CharShapeIndex::new(1)).unwrap().font_ref.hanja =
                FontIndex::new(99);
            assert_eq!(
                decide(&same, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap(),
                expected
            );
        }
    }
    // 이것을 실패시키는 것: scope 조상 무시, 제외 컨테이너의 칸에서 본문 권한 재설정.
    #[test]
    fn numbered_spacing_scope_keeps_all_container_ancestors() {
        let (p, s) = latin_number("Cambria", 1600, 1600, 100., 0);
        let body = vec![PathSeg::Section(0), PathSeg::BodyParagraph(0)];
        let table =
            [PathSeg::Run(0), PathSeg::TableCell { row: 0, cell: 0 }, PathSeg::NestedParagraph(0)];
        for excluded in [
            PathSeg::Header(0),
            PathSeg::Footer(0),
            PathSeg::MasterPage(0),
            PathSeg::Footnote,
            PathSeg::Endnote,
            PathSeg::Memo,
            PathSeg::Caption,
            PathSeg::TextBox,
            PathSeg::GroupChild(0),
        ] {
            for depth in [0, 1, 2] {
                let mut path = body.clone();
                path.push(excluded);
                for _ in 0..depth {
                    path.extend(table);
                }
                assert!(!crate::word_line_spacing::body_scope(&path));
                assert_eq!(
                    decide(
                        &p,
                        &s,
                        LayoutProfile::WordCompatible,
                        crate::word_line_spacing::body_scope(&path),
                        Admission::default()
                    )
                    .unwrap(),
                    Decision::identity(&p)
                );
            }
        }
        for depth in [0, 1, 2] {
            let mut path = body.clone();
            for _ in 0..depth {
                path.extend(table);
            }
            assert_eq!(
                decide(
                    &p,
                    &s,
                    LayoutProfile::WordCompatible,
                    crate::word_line_spacing::body_scope(&path),
                    Admission::default()
                )
                .unwrap()
                .spacing,
                Some(87)
            );
        }
    }
    // 이것을 실패시키는 것: 항등에도 레코드 생성/정의 clone, 백분율 단독 권한을 끝 표시 권한에 종속.
    #[test]
    fn projection_keeps_identity_paths_empty_and_import_authorities_independent() {
        let (p, mut s) = latin_number("Cambria", 1100, 1100, 100., 0);
        let d = number_document(vec![p.clone()]);
        s.imported_paragraph_marks = false;
        s.imported_percentages.clear();
        let (store, plan) = prepare(&d, &s).unwrap();
        assert!(matches!(store, Cow::Borrowed(_)));
        assert!(plan.records.is_empty());
        s.imported_percentages.insert(0, 100.);
        s.para_shape_mut(p.para_shape_id).unwrap().heading_type = HeadingType::None;
        s.list_marker_layouts.clear();
        let (_, plan) = prepare(&d, &s).unwrap();
        assert!(plan.spacing_changed());
        assert_eq!(plan.records.len(), 1);
        s.imported_percentages.clear();
        s.imported_paragraph_marks = true;
        s.char_shape_mut(CharShapeIndex::new(1)).unwrap().height = HwpUnit::new(1600).unwrap();
        let (store, plan) = prepare(&d, &s).unwrap();
        assert!(!plan.spacing_changed());
        assert!(plan.changed());
        assert!(matches!(store, Cow::Borrowed(_)));
    }
    // 이것을 실패시키는 것: spacing-only를 소진 대상에서 빼거나 두 경로의 판정 결과를 교환해도 같은 것으로 처리.
    #[test]
    fn changed_paths_keep_their_own_results_and_require_one_emission() {
        let (p, s) = latin_number("Cambria", 1600, 1600, 100., 0);
        let mut q = p.clone();
        q.end_char_shape = Some(CharShapeIndex::new(0));
        let d = number_document(vec![p.clone(), q.clone()]);
        let (store, mut plan) = prepare(&d, &s).unwrap();
        assert!(plan.finish().is_err());
        let a = [PathSeg::Section(0), PathSeg::BodyParagraph(0)];
        let b = [PathSeg::Section(0), PathSeg::BodyParagraph(1)];
        let r = plan.output(&p, &a).unwrap();
        assert!(plan.finish().is_err());
        let t = plan.output(&q, &b).unwrap();
        assert_eq!(
            crate::paragraph_measure::parts(store.para_shape(r.1).unwrap().spacing_before).0,
            474
        );
        assert_eq!(
            crate::paragraph_measure::parts(store.para_shape(t.1).unwrap().spacing_before).0,
            0
        );
        assert_eq!(r.0, Some(CharShapeIndex::new(0)));
        assert_eq!(t.0, q.end_char_shape);
        assert_ne!(r.1, t.1);
        assert_eq!(plan.count, 1);
        plan.finish().unwrap();
        assert!(plan.output(&q, &b).is_err());
        let (_, plan) = prepare(&d, &s).unwrap();
        assert_eq!(plan.records[&a[..]].decision.before, 474);
        assert_eq!(plan.records[&b[..]].decision.before, 0);
    }
    // 이것을 실패시키는 것: spacing-only에서 cache 억제/기존 경고 누락, 실제 변화 없이 cache 폐기.
    #[test]
    fn numbered_spacing_only_drops_requested_layout_caches() {
        use hwpforge_core::layout::{LayoutCache, LineSeg};
        let (mut p, s) = latin_number("Cambria", 1100, 1100, 100., 0);
        let mut line = LineSeg::default();
        line.vertsize = 1100;
        line.textheight = 1100;
        line.horzsize = 10000;
        p.layout_cache = Some(LayoutCache::new(vec![line]));
        let d = number_document(vec![p]);
        let out = crate::HwpxEncoder::encode_with_diagnostics(
            &d,
            &s,
            &hwpforge_core::ImageStore::new(),
            crate::EncodeOptions::default().with_emit_layout_cache(true),
        )
        .unwrap();
        assert_number_output(&out, &[(87, 0, 1)]);
        assert_eq!(
            out.warnings
                .iter()
                .filter(|w| matches!(w, EncodeWarning::LayoutCacheDropped { .. }))
                .count(),
            1
        );
        assert!(!out
            .warnings
            .iter()
            .any(|w| matches!(w, EncodeWarning::ParagraphEndMarkReplaced { .. })));
    }
    // 이것을 실패시키는 것: 정상/근사 장부에서 최종 spacing 소실, 공유 head로 요청된 rise를 다시 계산.
    #[test]
    fn numbered_ledger_split_and_approximation_keep_final_spacing() {
        for start in [0, 1] {
            for larger_first in [false, true] {
                let (p, mut s) = latin_number("Cambria", 1600, 1600, 100., 0);
                let mut numbering = s.numbering_at(0).unwrap().clone();
                numbering.start = start;
                numbering.levels[0].start = start;
                s.push_numbering(numbering);
                s.para_shape_mut(p.para_shape_id).unwrap().heading_id_ref = 2;
                let second = s.push_para_shape(s.para_shape(p.para_shape_id).unwrap().clone());
                s.imported_percentages.insert(second.get() as u32, 100.);
                let mut layout = s.list_marker_layouts[&0];
                layout.char_shape = Some(CharShapeIndex::new(0));
                s.list_marker_layouts.insert(second.get() as u32, layout);
                s.header_fidelity.auto_spacing.insert(second.get() as u32, Some([0, 1]));
                let mut q = p.clone();
                q.para_shape_id = second;
                let out = encode_numbers(
                    &number_document(if larger_first { vec![p, q] } else { vec![q, p] }),
                    &s,
                );
                assert_number_output(
                    &out,
                    &if larger_first {
                        [(87, if start == 0 { 370 } else { 474 }, 0), (87, 0, 0)]
                    } else {
                        [(87, 0, 0), (87, if start == 0 { 370 } else { 474 }, 0)]
                    },
                );
                let conflict=out.warnings.iter().any(|w| matches!(w,EncodeWarning::ContentLost{kind,..} if kind=="list_marker_conflict"));
                let split = out
                    .warnings
                    .iter()
                    .any(|w| matches!(w, EncodeWarning::ListNumberingSplit { .. }));
                assert_eq!(conflict, start == 0);
                assert_eq!(split, start != 0);
                let h = crate::test_support::xml::Element::parse(&part(
                    &out.bytes,
                    "Contents/header.xml",
                ));
                // The unreferenced source definition remains; only the used definition splits.
                assert_eq!(h.descendants("hh:numbering").len(), if start == 0 { 2 } else { 3 });
            }
        }
    }
    // 이것을 실패시키는 것: 파생에 import 상태 복사 또는 JSON/디코드/base에서 번호 보정 재가산.
    #[test]
    fn numbered_projection_does_not_survive_import_authority_boundaries() {
        let (p, s) = latin_number("Cambria", 1600, 1600, 100., 0);
        let d = number_document(vec![p]);
        let (store, plan) = prepare(&d, &s).unwrap();
        assert_eq!(store.imported_percentages.len(), 1);
        assert_eq!(plan.records.len(), 1);
        let out = encode_numbers(&d, &s);
        assert_number_output(&out, &[(87, 474, 0)]);
        let decoded = crate::HwpxDecoder::decode(&out.bytes).unwrap();
        assert!(decoded.style_store.imported_percentages.is_empty());
        assert!(!decoded.style_store.imported_paragraph_marks);
        let again = crate::HwpxEncoder::encode_with_diagnostics(
            &decoded.document.validate().unwrap(),
            &decoded.style_store,
            &decoded.image_store,
            Default::default(),
        )
        .unwrap();
        assert_number_output(&again, &[(87, 474, 0)]);
        assert!(!again
            .warnings
            .iter()
            .any(|w| matches!(w, EncodeWarning::ParagraphEndMarkReplaced { .. })));
        let restored: HwpxStyleStore =
            serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        let raw = encode_numbers(&d, &restored);
        assert_number_output(&raw, &[(100, 0, 1)]);
        let base = crate::HwpxEncoder::encode_with_base(
            &raw.bytes,
            &d,
            &s,
            &hwpforge_core::ImageStore::new(),
            Default::default(),
        )
        .unwrap();
        assert_eq!(base.bytes, raw.bytes);
    }

    // 이것을 실패시키는 것: CHAR 앞 간격을 물리 단위로 검증/변환하거나 spacing-only 보정을 취소.
    #[test]
    fn numbered_spacing_only_retains_character_unit_before() {
        for (percentage, q, vertical) in [(100., "87", "BASELINE"), (150., "131", "BASELINE")] {
            for (ticks, case, default) in [(1, "1", "3"), (100_000_001, "100000001", "200000003")] {
                let (p, mut store) = latin_number("Cambria", 1100, 1100, percentage, 0);
                store.para_shape_mut(p.para_shape_id).unwrap().spacing_before =
                    hwpforge_core::ParagraphMeasure::from_char_count(
                        hwpforge_core::CharCount::from_ticks(ticks),
                    );
                let out = encode_numbers(&number_document(vec![p]), &store);
                let header = crate::test_support::xml::Element::parse(&part(
                    &out.bytes,
                    "Contents/header.xml",
                ));
                let section = crate::test_support::xml::Element::parse(&part(
                    &out.bytes,
                    "Contents/section0.xml",
                ));
                let shape = header
                    .descendants("hh:paraPr")
                    .into_iter()
                    .find(|shape| shape.attr("id") == section.child("hp:p").attr("paraPrIDRef"))
                    .unwrap();
                assert_eq!(shape.child("hh:align").attr("vertical"), Some(vertical));
                for (branch, unit, value) in
                    [("hp:case", "CHAR", case), ("hp:default", "HWPUNIT", default)]
                {
                    let branch = shape.child("hp:switch").child(branch);
                    assert_eq!(branch.child("hh:lineSpacing").attr("value"), Some(q));
                    let before = branch.child("hh:margin").child("hc:prev");
                    assert_eq!(before.attr("value"), Some(value));
                    assert_eq!(before.attr("unit"), Some(unit));
                }
            }
        }
    }
    // 이것을 실패시키는 것: 같은 원본 모양의 제외 문단까지 spacing/before를 바꾸거나 파생에 import 권한 복사.
    #[test]
    fn numbered_projection_preserves_excluded_uses_of_a_shared_shape() {
        let (p, s) = latin_number("Cambria", 1600, 1600, 100., 0);
        let mut excluded = p.clone();
        excluded.runs[0].content = RunContent::Text("A ".into());
        let d = number_document(vec![p, excluded]);
        let source = s.clone();
        let out = encode_numbers(&d, &s);
        assert_number_output(&out, &[(87, 474, 0), (100, 0, 1)]);
        assert_eq!(s, source);
        assert_eq!(
            out.warnings
                .iter()
                .filter(|w| matches!(w, EncodeWarning::ParagraphEndMarkReplaced { .. }))
                .count(),
            1
        );
        let (_, plan) = prepare(&d, &s).unwrap();
        assert_eq!(plan.records.len(), 1);
    }
    // 이것을 실패시키는 것: 번호 상자에 출력 배수 미적용, 상자 경쟁 기준 변경, 반올림 잔차를 가산에서 다시 제거.
    // These independently calculated residuals describe advance, not an unmeasured baseline position.
    #[test]
    fn numbered_wire_spacing_retains_only_the_model_rounding_residual() {
        for (family, marker, source, percentage, before, error) in [
            ("Cambria", 1400, 100., 87, 285, -2.754882812500),
            ("Cambria", 1600, 100., 87, 474, -3.793945312500),
            ("Cambria", 2000, 100., 87, 854, -3.872070312500),
            ("Cambria", 1400, 115., 100, 285, -3.898925781250),
            ("Cambria", 1600, 115., 100, 354, -4.137207031250),
            ("Cambria", 2000, 115., 100, 334, -4.215332031250),
            ("Cambria", 1400, 150., 131, 285, 3.292968750000),
            ("Cambria", 1600, 150., 131, 317, 3.502929687500),
            ("Cambria", 2000, 150., 131, 173, 3.424804687500),
            ("Calibri", 1400, 100., 85, 286, 5.296875000000),
            ("Calibri", 1600, 100., 85, 477, 5.867187500000),
            ("Calibri", 2000, 100., 85, 858, 6.007812500000),
            ("Calibri", 1400, 115., 97, 286, -5.853515625000),
            ("Calibri", 1600, 115., 97, 477, -5.283203125000),
            ("Calibri", 2000, 115., 97, 858, -5.142578125000),
            ("Calibri", 1400, 150., 127, 286, -0.160156250000),
            ("Calibri", 1600, 150., 127, 458, -0.234375000000),
            ("Calibri", 2000, 150., 127, 331, -0.093750000000),
        ] {
            let (p, s) = latin_number(family, marker, marker, source, 0);
            let out = encode_numbers(&number_document(vec![p]), &s);
            assert_number_output(&out, &[(percentage, before, 0)]);
            let decoded = crate::HwpxDecoder::decode(&out.bytes).unwrap();
            let p = &decoded.document.sections()[0].paragraphs[0];
            let shape = decoded.style_store.para_shape(p.para_shape_id).unwrap();
            let addition = crate::paragraph_measure::parts(shape.spacing_before).0;
            let (body_height, word_height, ascent): (f64, f64, f64) = match family {
                "Cambria" => (1479.19921875, 1289.599609375, 0.9501953125),
                "Calibri" => (1585.546875, 1342.7734375, 0.9521484375),
                _ => unreachable!(),
            };
            let header =
                crate::test_support::xml::Element::parse(&part(&out.bytes, "Contents/header.xml"));
            let head = header.descendants("hh:paraHead")[0];
            let output_marker = header
                .descendants("hh:charPr")
                .into_iter()
                .find(|c| c.attr("id") == head.attr("charPrIDRef"))
                .unwrap()
                .attr("height")
                .unwrap()
                .parse::<f64>()
                .unwrap();
            let actual = f64::from(shape.line_spacing) / 100. * body_height.max(output_marker)
                + f64::from(addition);
            let target = source / 100. * word_height + f64::from(marker - 1100) * ascent;
            assert!((actual - target - error).abs() < 1e-8, "{family}/{source}/{marker}");
        }
        let (p, s) = latin_number("Malgun Gothic", 1600, 1600, 100., 0);
        let r = decide(&p, &s, LayoutProfile::WordCompatible, true, Admission::default()).unwrap();
        assert_eq!(r.spacing, None);
        assert_eq!(r.before, 644);
    }
}
