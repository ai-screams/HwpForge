//! Output-only selection of imported paragraph-end formatting and vertical alignment.
//! One decision from the original style store determines the emitted end mark,
//! percentage spacing, space before, and marker projection. Only changed results
//! are retained by paragraph path. Alignment minimizes the calculated absolute
//! residual among allowed candidates, retaining BASELINE within 0.5pt of its target.
//! Marker projections either offset the glyph alone or compress its box while
//! preserving effective glyph size and the requested slot. Known approximate list
//! definitions do not receive either projection. Replaced end-mark rise is retained
//! in space before, less marker-box growth at the output percentage. An
//! unrepresentable addition cancels replacement and percentage correction together.
//! The model is calibrated to measured font versions. Selecting a better alignment
//! can still leave a local residual for a dominant number box. Without end-mark
//! replacement, existing space before retains marker-box growth, so a repeated
//! advance difference can remain. In list approximation, the first use supplies
//! the shared head; later uses retain requested rise and report marker conflicts.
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
type Key = (usize, i32, Option<Align>, Option<MarkerProjection>);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Align {
    Bottom,
    Top,
}
impl Align {
    fn wire(self) -> &'static str {
        match self {
            Self::Bottom => "BOTTOM",
            Self::Top => "TOP",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Tail {
    Text(CharShapeIndex),
    EmptyParagraph,
    EmptyLastLine,
    Ambiguous,
}
fn display_text(content: &RunContent) -> Option<&str> {
    match content {
        RunContent::Text(text) => Some(text),
        RunContent::Control(control) => match control.as_ref() {
            hwpforge_core::Control::Hyperlink { text, .. } => Some(text),
            _ => None,
        },
        _ => None,
    }
}
fn paragraph_tail(p: &Paragraph) -> Tail {
    for run in p.runs.iter().rev() {
        let Some(text) = display_text(&run.content) else { return Tail::Ambiguous };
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
        if let Some(text) = display_text(&run.content) {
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
fn latin_scalar(c: char) -> bool {
    matches!(c, ' '..='~' | '\n' | '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{f6}' | '\u{f8}'..='\u{ff}')
}
// Kept separate from identity: size mixtures must not enter marker, minimum,
// or vertical-alignment decisions that require one face and size.
#[derive(Clone, Copy)]
struct SizeFamily<'a> {
    family: &'a str,
    smallest: i32,
    largest: i32,
    metrics: crate::word_line_spacing::FontMetrics,
}
impl<'a> SizeFamily<'a> {
    fn observe(
        summary: &mut Option<Self>,
        current: Option<(&'a str, i32, crate::word_line_spacing::FontMetrics)>,
    ) -> bool {
        let Some((family, size, metrics)) = current else { return false };
        if let Some(previous) = summary {
            if previous.family != family {
                return false;
            }
            previous.smallest = previous.smallest.min(size);
            previous.largest = previous.largest.max(size);
        } else {
            *summary = Some(Self { family, smallest: size, largest: size, metrics });
        }
        true
    }
}
pub(crate) struct TextFacts<'a> {
    pub(crate) text: String,
    pub(crate) all_text: bool,
    pub(crate) leading_block_tables: bool,
    pub(crate) latin_text: bool,
    pub(crate) identity: Option<(&'a str, i32, crate::word_line_spacing::FontMetrics)>,
    pub(crate) last_body: Option<&'a HwpxCharShape>,
    size_family: Option<SizeFamily<'a>>,
    plain: bool,
    uniform: bool,
    all_scripts: bool,
}
impl<'a> TextFacts<'a> {
    #[cfg(test)]
    fn collect(p: &Paragraph, store: &'a HwpxStyleStore) -> Self {
        Self::collect_placed(p, store, None)
    }
    pub(crate) fn mixed_size_metrics(
        &self,
        p: &Paragraph,
        store: &HwpxStyleStore,
        end: Option<CharShapeIndex>,
    ) -> Option<crate::word_line_spacing::FontMetrics> {
        let summary = self.size_family?;
        if summary.smallest == summary.largest
            || !self.plain
            || !self.latin_text
            || !p.runs.iter().all(|run| matches!(run.content, RunContent::Text(_)))
            || self.text.split('\n').any(|line| line.trim().is_empty())
        {
            return None;
        }
        let Tail::Text(last) = paragraph_tail(p) else { return None };
        // Word ignores the paragraph mark's size on a line containing glyphs,
        // while Hancom counts it. Require the emitted mark to match the final
        // non-whitespace glyph run so it cannot introduce another line supplier.
        if let Some(end) = end {
            if store.char_shape(end).ok()? != store.char_shape(last).ok()? {
                return None;
            }
        }
        Some(summary.metrics)
    }
    fn collect_placed(
        p: &Paragraph,
        store: &'a HwpxStyleStore,
        placement: Option<(&crate::font_placement::Projection, &[PathSeg])>,
    ) -> Self {
        let mut text = String::new();
        let mut all_text = true;
        let mut text_started = false;
        let mut prefix_ok = true;
        for run in &p.runs {
            match (&run.content, display_text(&run.content)) {
                (_, Some(value)) => {
                    text_started |= !value.is_empty();
                    text.push_str(value);
                }
                (RunContent::Table(table), _) => {
                    all_text = false;
                    let placement = table
                        .placement
                        .clone()
                        .unwrap_or_else(crate::encoder::table_default_placement);
                    prefix_ok &= !text_started
                        && !placement.treat_as_char
                        && placement.text_wrap == hwpforge_core::ObjectTextWrap::TopAndBottom;
                }
                _ => {
                    all_text = false;
                    prefix_ok = false;
                }
            }
        }
        let leading_block_tables = !all_text && prefix_ok && !text.trim().is_empty();
        let latin_text = text.chars().all(latin_scalar);
        let mut facts = Self {
            text,
            all_text,
            leading_block_tables,
            latin_text,
            identity: None,
            last_body: None,
            size_family: None,
            plain: true,
            uniform: true,
            all_scripts: true,
        };
        let applied = placement.is_some_and(|(projection, path)| {
            p.runs.iter().enumerate().any(|(index, _)| {
                let mut key = path.to_vec();
                key.push(PathSeg::Run(index));
                projection.placements(&key).is_some()
            })
        });
        let mut sizes_valid = true;
        let mut uniform = true;
        let mut face = None;
        let mut placed_latin = true;
        for (index, run) in p.runs.iter().enumerate() {
            if display_text(&run.content).is_none_or(str::is_empty) {
                continue;
            }
            let Some(shape) = store.char_shape(run.char_shape_id).ok() else {
                uniform = false;
                sizes_valid = false;
                continue;
            };
            facts.last_body = Some(shape);
            facts.plain &= plain(shape);
            let current_face = (shape.bold, shape.italic);
            if applied && face.is_some_and(|previous| previous != current_face) {
                uniform = false;
            }
            face = Some(current_face);
            let rows = placement.and_then(|(projection, path)| {
                let mut key = path.to_vec();
                key.push(PathSeg::Run(index));
                projection.placements(&key)
            });
            if let Some(rows) = rows {
                let value = display_text(&run.content).unwrap();
                for row in rows {
                    let legacy_scalars = value[row.start..row.end].chars().all(latin_scalar);
                    let current = if row.changed {
                        crate::font_placement::placed_metrics(store, shape, row)
                    } else {
                        crate::word_line_spacing::text_shape(store, shape)
                    };
                    sizes_valid &= SizeFamily::observe(&mut facts.size_family, current);
                    let eligible = if row.changed { current.is_some() } else { legacy_scalars };
                    // Eligibility follows each applied placement; source compatibility stays separate.
                    placed_latin &= eligible;
                    facts.all_scripts &= eligible;
                    if let Some(current) = current {
                        if facts.identity.is_some_and(|previous| previous != current) {
                            uniform = false;
                        }
                        facts.identity = Some(current);
                    } else {
                        uniform = false;
                    }
                }
                continue;
            }
            placed_latin &= display_text(&run.content).unwrap().chars().all(latin_scalar);
            let current = crate::word_line_spacing::text_shape(store, shape);
            sizes_valid &= SizeFamily::observe(&mut facts.size_family, current);
            let Some(current) = current else {
                uniform = false;
                continue;
            };
            if facts.identity.is_some_and(|previous| previous != current) {
                uniform = false;
            }
            facts.identity = Some(current);
            if !latin_text
                && (!applied || !display_text(&run.content).unwrap().chars().all(latin_scalar))
            {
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
        if placement.is_some() {
            facts.latin_text = placed_latin;
        }
        if !sizes_valid {
            facts.size_family = None;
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
    placed: Option<&'a crate::font_placement::Marker>,
) -> Option<(&'a HwpxCharShape, &'a str, crate::word_line_spacing::FontMetrics)> {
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
    let marker = if let Some(placed) = placed {
        &placed.shape
    } else {
        let marker_id = store.list_marker_layouts.get(&position)?.char_shape?;
        store.char_shape(marker_id).ok()?
    };
    if !plain(marker) {
        return None;
    }
    let family = if let Some(placed) = placed {
        placed.metrics(store)?.0
    } else {
        font(store, "LATIN", marker.font_ref.latin.get())?
    };
    let metrics = crate::word_line_spacing::font_metrics(family)?;
    Some((marker, family, metrics))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct MarkerProjection {
    source: CharShapeIndex,
    base: i32,
    relative: i32,
    offset: i32,
    kind: MarkerProjectionKind,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum MarkerProjectionKind {
    OffsetOnly,
    Compressed { width: i32 },
}
#[derive(Clone, Copy)]
struct NumberGeometry {
    size: i32,
    rise: f64,
    same_face: bool,
    source: CharShapeIndex,
    metrics: crate::word_line_spacing::FontMetrics,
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
#[derive(Clone, Debug, PartialEq, Eq)]
struct Decision {
    output_end: Option<CharShapeIndex>,
    spacing: Option<i32>,
    before: i32,
    marker: Option<MarkerProjection>,
    align: Option<Align>,
    requirement: Option<crate::list_marker_layout::MarkerRequirement>,
}
impl Decision {
    fn identity(p: &Paragraph) -> Self {
        Self {
            output_end: p.end_char_shape,
            spacing: None,
            before: 0,
            marker: None,
            align: None,
            requirement: None,
        }
    }
    fn changed(&self, p: &Paragraph) -> bool {
        self.output_end != p.end_char_shape
            || self.spacing.is_some()
            || self.before > 0
            || self.marker.is_some()
            || self.align.is_some()
    }
}
#[cfg(test)]
fn decide(
    p: &Paragraph,
    store: &HwpxStyleStore,
    profile: LayoutProfile,
    in_body: bool,
    admission: Admission,
) -> HwpxResult<Decision> {
    decide_placed(p, store, profile, in_body, admission, None)
}
// Own the complete output choice before any derived style is allocated.
fn decide_placed(
    p: &Paragraph,
    store: &HwpxStyleStore,
    profile: LayoutProfile,
    in_body: bool,
    admission: Admission,
    placement: Option<(&crate::font_placement::Projection, &[PathSeg])>,
) -> HwpxResult<Decision> {
    let identity = Decision::identity(p);
    if profile != LayoutProfile::WordCompatible {
        return Ok(identity);
    }
    let para = store.para_shape(p.para_shape_id)?;
    let facts = TextFacts::collect_placed(p, store, placement);
    let original = crate::word_line_spacing::source_percentage(p, store);
    let mut marker_requirement = None;
    let mut number_geometry = None;
    let mut result = if para.heading_type == HeadingType::None {
        let output_end = output_end_char_shape(p, store, profile)?;
        let spacing = if in_body {
            original
                .and_then(|value| {
                    crate::word_line_spacing::candidate(p, store, &facts, output_end, value)
                        .or_else(|| {
                            crate::word_line_spacing::mixed_size_candidate(
                                p, store, &facts, output_end, value,
                            )
                        })
                })
                .or_else(|| {
                    crate::word_line_spacing::minimum_candidate(p, store, &facts, output_end)
                })
        } else {
            None
        };
        Decision { output_end, spacing, before: 0, marker: None, align: None, requirement: None }
    } else {
        if para.heading_type != HeadingType::Number || !in_body || !store.imported_paragraph_marks {
            return Ok(identity);
        }
        let Some(original) = original else {
            return Ok(identity);
        };
        let placed_marker = placement.and_then(|(fonts, path)| fonts.marker(path));
        let Some((marker, marker_family, marker_metrics)) =
            numbered_facts(p, store, &facts, original, placed_marker)
        else {
            return Ok(identity);
        };
        let marker_source = placed_marker.map_or_else(
            || store.list_marker_layouts[&(p.para_shape_id.get() as u32)].char_shape.unwrap(),
            |marker| marker.source,
        );
        let output_end = replacement(p, store)?;
        let spacing = crate::word_line_spacing::candidate(p, store, &facts, output_end, original);
        if admission.marker && spacing.is_some() {
            marker_requirement = crate::list_marker_layout::paragraph_requirement_placed(
                store,
                p,
                p.para_shape_id,
                placed_marker,
            )?;
        }
        let (family, size, metrics) =
            facts.identity.expect("numbered facts require a body identity");
        let mark_size = p
            .end_char_shape
            .map(|id| store.char_shape(id))
            .transpose()?
            .map_or(size, |shape| shape.height.as_i32());
        let marker_size = marker.height.as_i32();
        let same_face = marker_family == family;
        let rise = (metrics.word_ascent(mark_size).min(marker_metrics.word_ascent(marker_size))
            - metrics.word_ascent(size))
        .max(0.0);
        number_geometry = Some(NumberGeometry {
            size: marker_size,
            rise,
            same_face,
            source: marker_source,
            metrics: marker_metrics,
        });
        let grow = f64::from(spacing.unwrap_or(para.line_spacing)) / 100.0
            * (f64::from(marker_size) - f64::from(size) * metrics.hancom_height / 2048.0).max(0.0);
        let replaced = output_end != p.end_char_shape;
        let before = if replaced { (rise - grow).max(0.0).round() } else { 0.0 };
        let (source, unit) = crate::paragraph_measure::parts(para.spacing_before);
        if before > f64::from(HwpUnit::MAX_VALUE) || (replaced && unit != "HWPUNIT") {
            return Ok(identity);
        }
        let mut before = before as i32;
        let mut projection = None;
        if replaced
            && admission.marker
            && admission.single_digit
            && para.vertical_align == "BASELINE"
            && facts.text.split('\n').all(|line| !line.trim().is_empty())
        {
            if let (Some((_, size, metrics)), Some(percent)) = (facts.identity, spacing) {
                if let Some(alignment) = metrics.alignment {
                    if let Some(request) = &marker_requirement {
                        let layout = store.list_marker_layouts[&(p.para_shape_id.get() as u32)];
                        let source_head = store
                            .header_fidelity
                            .numbering
                            .get(&request.key.position)
                            .and_then(|levels| levels.get(&request.key.level));
                        let height = (f64::from(size) * f64::from(alignment.cache_height)
                            / f64::from(alignment.reference_size))
                        .round();
                        let base = height - 10.0;
                        let relative = (100.0 * f64::from(marker_size) / base).round();
                        let width =
                            f64::from(request.metrics.width_adjust) + f64::from(marker_size) - base;
                        if percent < 100
                            && f64::from(marker_size) > height
                            // The slot correction assumes a one-em nominal marker width.
                            && request.base == marker_size
                            && same_face
                            && layout.align == hwpforge_blueprint::ListMarkerAlign::Left
                            && matches!(
                                layout.text_start,
                                hwpforge_blueprint::ListTextStart::FromAnchor(_)
                            )
                            && source_head.is_none_or(|head| {
                                head.use_inst_width == 0
                                    && head.text_offset == 0
                                    && head.text_offset_type == "PERCENT"
                                    && head.align == "LEFT"
                            })
                            && base > 0.0
                            && base <= f64::from(HwpUnit::MAX_VALUE)
                            && relative.is_finite()
                            && (10.0..=250.0).contains(&relative)
                            && width.is_finite()
                            && width >= f64::from(HwpUnit::MIN_VALUE)
                            && width <= f64::from(HwpUnit::MAX_VALUE)
                        {
                            let addition = (f64::from(percent) / 100.0
                                * (f64::from(marker_size) - height))
                                .round();
                            if addition.is_finite() && addition <= f64::from(HwpUnit::MAX_VALUE) {
                                before = before.checked_add(addition as i32).unwrap_or(i32::MAX);
                                projection = Some(MarkerProjection {
                                    source: marker_source,
                                    base: base as i32,
                                    relative: relative as i32,
                                    offset: 0,
                                    kind: MarkerProjectionKind::Compressed { width: width as i32 },
                                });
                            }
                        }
                    }
                }
            }
        }
        // An unchanged character-count margin is not a physical length.
        if replaced && source.checked_add(before).and_then(|sum| HwpUnit::new(sum).ok()).is_none() {
            return Ok(identity);
        }
        Decision {
            output_end,
            spacing,
            before,
            marker: projection,
            align: None,
            requirement: projection.and(marker_requirement.clone()),
        }
    };
    if result.spacing.is_none()
        || original.is_none_or(|value| value <= 100.0)
        || !in_body
        || para.vertical_align != "BASELINE"
        || facts.text.split('\n').any(|line| line.trim().is_empty())
    {
        return Ok(result);
    }
    let Some((_, size, metrics)) = facts.identity else {
        return Ok(result);
    };
    let Some(alignment) = metrics.alignment else {
        return Ok(result);
    };
    let mut marker_size = 0;
    let mut marker_ascent = 0.0;
    let mut marker_source = None;
    let mut rise = 0.0;
    if para.heading_type == HeadingType::Number {
        if !admission.marker {
            return Ok(result);
        }
        let geometry = number_geometry.expect("numbered facts supply marker geometry");
        if !geometry.same_face {
            return Ok(result);
        }
        let Some(marker_alignment) = geometry.metrics.alignment else {
            return Ok(result);
        };
        marker_size = geometry.size;
        marker_source = Some(geometry.source);
        marker_ascent = f64::from(marker_size) * marker_alignment.hhea_ascent / 2048.0;
        rise = geometry.rise;
    }
    let height = f64::from(size) * metrics.hancom_height / 2048.0;
    let box_height = height.max(f64::from(marker_size));
    let ascent = f64::from(size) * alignment.hhea_ascent / 2048.0;
    let q = f64::from(result.spacing.unwrap()) / 100.0;
    let natural =
        f64::from(size) * f64::from(alignment.baseline) / f64::from(alignment.reference_size);
    let baseline_y = if q < 1.0 {
        0.8 * q * box_height
    } else if f64::from(marker_size) > height {
        natural.max(0.85 * f64::from(marker_size))
    } else {
        natural
    };
    let target = metrics.word_ascent(size) + rise;
    let residual = f64::from(result.before) + baseline_y - target;
    if residual.abs() <= 50.0 {
        return Ok(result);
    }
    let mut best = residual.abs();
    let mut align = None;
    let bottom = f64::from(result.before) + box_height - 1.2 * f64::from(size) + ascent - target;
    if q >= 1.0 && bottom.abs() < best {
        best = bottom.abs();
        align = Some(Align::Bottom);
    }
    let top = f64::from(result.before) + ascent + 0.2 * f64::from(size) - target;
    if marker_size <= size && top.abs() < best {
        align = Some(Align::Top);
    }
    if let Some(align) = align {
        if let Some(source) = marker_source {
            let delta = match align {
                Align::Bottom => {
                    (f64::from(marker_size) - marker_ascent) - (1.2 * f64::from(size) - ascent)
                }
                Align::Top => ascent + 0.2 * f64::from(size) - marker_ascent,
            };
            let offset = (100.0 * delta / f64::from(marker_size)).round();
            if !offset.is_finite() || !(-100.0..=100.0).contains(&offset) {
                return Ok(result);
            }
            let Some(_) = &marker_requirement else {
                return Ok(result);
            };
            if offset != 0.0 {
                result.marker = Some(MarkerProjection {
                    source,
                    base: marker_size,
                    relative: 100,
                    offset: offset as i32,
                    kind: MarkerProjectionKind::OffsetOnly,
                });
            }
        }
        if result.marker.is_some() {
            result.requirement = marker_requirement.take();
        }
        result.align = Some(align);
    }
    Ok(result)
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
    minimum: Option<i32>,
    decision: Decision,
    final_position: ParaShapeIndex,
}
#[derive(Default)]
pub(crate) struct Projection {
    records: HashMap<Vec<PathSeg>, Record>,
    marker_requirements: HashMap<Vec<PathSeg>, crate::list_marker_layout::MarkerRequirement>,
    emitted_markers: HashSet<Vec<PathSeg>>,
    emitted: HashSet<Vec<PathSeg>>,
    emitted_order: Vec<Vec<PathSeg>>,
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
        if self.marker_requirements.contains_key(path)
            && !self.emitted_markers.insert(path.to_vec())
        {
            return Err(invalid("Marker placement consumed more than once"));
        }
        let Some(record) = self.records.get(path) else {
            return Ok((p.end_char_shape, p.para_shape_id));
        };
        if !self.emitted.insert(path.to_vec()) {
            return Err(invalid("Paragraph projection emitted more than once"));
        }
        // The encoder enters each paragraph before its descendants in document order.
        self.emitted_order.push(path.to_vec());
        if record.source != p.para_shape_id {
            return Err(invalid("Paragraph projection source mismatch"));
        }
        let base = if let Some(value) = record.decision.spacing {
            self.spacing.use_key((record.source.get(), value))?
        } else {
            record.source.get()
        };
        if record.decision.before > 0
            || record.decision.marker.is_some()
            || record.decision.align.is_some()
        {
            let key = (base, record.decision.before, record.decision.align, record.decision.marker);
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
        self.marker_requirements
            .get(path)
            .cloned()
            .or_else(|| self.records.get(path)?.decision.requirement.clone())
    }
    pub(crate) fn bind_markers(
        &mut self,
        fonts: &crate::font_placement::Projection,
        store: &mut HwpxStyleStore,
    ) -> HwpxResult<()> {
        let start = store.char_shape_count();
        for (path, marker) in fonts.markers() {
            let Some(requirement) = self.marker_requirements.get_mut(path) else { continue };
            let source = if requirement.metrics.char_pr_id_ref == u32::MAX {
                marker.source
            } else {
                CharShapeIndex::new(requirement.metrics.char_pr_id_ref as usize)
            };
            let mut shape = store.char_shape(source)?.clone();
            shape.font_ref = marker.shape.font_ref;
            let id = if *store.char_shape(source)? == shape {
                source
            } else {
                let existing =
                    store.iter_char_shapes().enumerate().skip(start).find_map(|(id, previous)| {
                        (*previous == shape).then_some(CharShapeIndex::new(id))
                    });
                match existing {
                    Some(id) => id,
                    None => {
                        u32::try_from(store.char_shape_count() + 1)
                            .map_err(|_| invalid("Marker character definitions overflow"))?;
                        store.push_char_shape(shape)
                    }
                }
            };
            requirement.metrics.char_pr_id_ref = u32::try_from(id.get())
                .map_err(|_| invalid("Marker character position overflow"))?;
        }
        Ok(())
    }
    pub(crate) fn finish(&self) -> HwpxResult<()> {
        self.spacing.finish()?;
        if self.marker_requirements.keys().cloned().collect::<HashSet<_>>() != self.emitted_markers
        {
            return Err(invalid("Marker placement preparation and emission disagree"));
        }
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
    pub(crate) fn minimum_warnings(&self) -> Vec<EncodeWarning> {
        self.emitted_order.iter().filter_map(|path| {
            let record = &self.records[path];
            let raw = record.minimum?;
            let q = record.decision.spacing?;
            let section = match path.first()? {
                PathSeg::Section(section) => *section,
                _ => return None,
            };
            Some(EncodeWarning::ContentLost {
                part: crate::encoder::package::section_part_name(section),
                path: ParagraphPath(path.clone()),
                kind: "atleast_minimum".into(),
                reason: format!("minimum {}pt replaced with {q}%; shrinking the font also shrinks line spacing and does not retain the original minimum", f64::from(raw) / 200.0),
            })
        }).collect()
    }
    pub(crate) fn warning(&self) -> Option<EncodeWarning> {
        self.first
            .clone()
            .map(|path| EncodeWarning::ParagraphEndMarkReplaced { path, count: self.count })
    }
}
#[cfg(test)]
pub(crate) fn prepare<'a>(
    document: &Document<Validated>,
    store: &'a HwpxStyleStore,
) -> HwpxResult<(Cow<'a, HwpxStyleStore>, Projection)> {
    prepare_placed(document, store, None)
}
#[cfg(test)]
pub(crate) fn prepare_placed<'a>(
    document: &Document<Validated>,
    store: &'a HwpxStyleStore,
    fonts: Option<&crate::font_placement::Projection>,
) -> HwpxResult<(Cow<'a, HwpxStyleStore>, Projection)> {
    let tables = crate::word_table_border_space::prepare(document, store)?;
    prepare_placed_with_tables(document, store, fonts, &tables)
}
/// Prepares paragraph changes from the final font and cell-margin output plans.
pub(crate) fn prepare_placed_with_tables<'a>(
    document: &Document<Validated>,
    store: &'a HwpxStyleStore,
    fonts: Option<&crate::font_placement::Projection>,
    tables: &crate::word_table_border_space::Projection,
) -> HwpxResult<(Cow<'a, HwpxStyleStore>, Projection)> {
    let mut result = Projection::default();
    if let Some(fonts) = fonts {
        if fonts.markers().next().is_some() {
            for (paragraph, path) in output_paragraphs(document, store)? {
                if let Some(marker) = fonts.marker(&path) {
                    if let Some(requirement) =
                        crate::list_marker_layout::paragraph_requirement_placed(
                            store,
                            paragraph,
                            paragraph.para_shape_id,
                            Some(marker),
                        )?
                    {
                        result.marker_requirements.insert(path, requirement);
                    }
                }
            }
        }
    }
    if document.layout_profile() != LayoutProfile::WordCompatible
        || (!store.imported_paragraph_marks
            && store.imported_percentages.is_empty()
            && store.imported_atleast.is_empty())
    {
        return Ok((Cow::Borrowed(store), result));
    }
    let visitor = visit(document, store)?;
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
        let placed_marker = fonts.and_then(|fonts| fonts.marker(&path));
        let mut requirement = if placed_marker.is_some() {
            crate::list_marker_layout::paragraph_requirement_placed(
                store,
                p,
                p.para_shape_id,
                placed_marker,
            )?
        } else {
            None
        };
        let mut decision = decide_placed(
            p,
            store,
            document.layout_profile(),
            crate::word_line_spacing::body_scope(&path),
            admission,
            fonts.map(|fonts| (fonts, path.as_slice())),
        )?;
        // Keep the uniform, size-only, numbered, and alignment decisions intact.
        // The bounded fallback contributes only spacing after their decision is complete.
        if decision.spacing.is_none() {
            decision.spacing =
                crate::word_line_spacing::bounded::available(document, p, &path, store, tables)
                    .and_then(|width| {
                        crate::word_line_spacing::bounded::candidate(
                            p,
                            store,
                            decision.output_end,
                            width,
                            fonts.map(|fonts| (fonts, path.as_slice())),
                        )
                    });
        }
        if let Some(prepared) = decision.requirement.clone() {
            requirement = Some(prepared);
        }
        if let Some(requirement) = requirement {
            result.marker_requirements.insert(path.clone(), requirement);
        }
        if decision.changed(p)
            && result
                .records
                .insert(
                    path,
                    Record {
                        source: p.para_shape_id,
                        original_end: p.end_char_shape,
                        minimum: (para.line_spacing_type
                            == hwpforge_foundation::LineSpacingType::AtLeast)
                            .then_some(para.line_spacing),
                        decision,
                        final_position: p.para_shape_id,
                    },
                )
                .is_some()
        {
            return Err(invalid("Paragraph projection prepared more than once"));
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
        if record.decision.before > 0
            || record.decision.marker.is_some()
            || record.decision.align.is_some()
        {
            result
                .definitions
                .entry((
                    base,
                    record.decision.before,
                    record.decision.align,
                    record.decision.marker,
                ))
                .or_insert(0);
        }
    }
    let mut markers = BTreeMap::new();
    for record in result.records.values() {
        if let Some(marker) = record.decision.marker {
            markers
                .entry((marker.source, marker.base, marker.relative, marker.offset))
                .or_insert(CharShapeIndex::new(0));
        }
    }
    for (&(source, base, relative, offset), target) in &mut markers {
        let mut shape = output.char_shape(source)?.clone();
        shape.height = HwpUnit::new(base)?;
        shape.rel_sz = relative;
        shape.char_offset = offset;
        *target = output.to_mut().push_char_shape(shape);
    }
    for record in result.records.values_mut() {
        if let (Some(marker), Some(requirement)) =
            (record.decision.marker, &mut record.decision.requirement)
        {
            if let MarkerProjectionKind::Compressed { width } = marker.kind {
                requirement.base = marker.base;
                requirement.metrics.width_adjust = width;
            }
            requirement.metrics.char_pr_id_ref = u32::try_from(
                markers[&(marker.source, marker.base, marker.relative, marker.offset)].get(),
            )
            .map_err(|_| invalid("Marker position overflow"))?;
        }
    }
    for (path, requirement) in &mut result.marker_requirements {
        if let Some(prepared) =
            result.records.get(path).and_then(|record| record.decision.requirement.as_ref())
        {
            *requirement = prepared.clone();
        }
    }
    for (&(position, before, align, _marker), target) in &mut result.definitions {
        let mut shape = output.para_shape(ParaShapeIndex::new(position))?.clone();
        if let Some(align) = align {
            shape.vertical_align = align.wire().into();
        }
        let (source_before, _) = crate::paragraph_measure::parts(shape.spacing_before);
        if before > 0 {
            shape.spacing_before = hwpforge_core::ParagraphMeasure::from_hwp_unit(HwpUnit::new(
                source_before
                    .checked_add(before)
                    .ok_or_else(|| invalid("Numbered paragraph spacing overflow"))?,
            )?);
        }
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
        if record.decision.before > 0
            || record.decision.marker.is_some()
            || record.decision.align.is_some()
        {
            record.final_position = ParaShapeIndex::new(
                result.definitions[&(
                    record.final_position.get(),
                    record.decision.before,
                    record.decision.align,
                    record.decision.marker,
                )],
            );
        }
    }
    Ok((output, result))
}
pub(crate) fn output_paragraphs<'a>(
    document: &'a Document<Validated>,
    store: &HwpxStyleStore,
) -> HwpxResult<Vec<(&'a Paragraph, Vec<PathSeg>)>> {
    Ok(visit(document, store)?.pending)
}
fn visit<'d, 's>(
    document: &'d Document<Validated>,
    store: &'s HwpxStyleStore,
) -> HwpxResult<Visitor<'d, 's>> {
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
    Ok(visitor)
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
    // 이것을 실패시키는 것: 크기 요약의 min/max/가족 검사를 제거하거나 기존 identity를 최대 크기로 덮어쓰기.
    #[test]
    fn mixed_sizes_summary_keeps_identity_and_ignores_empty_runs() {
        let (mut p, mut s) = fixture();
        p.end_char_shape = Some(CharShapeIndex::new(0));
        let uniform = TextFacts::collect(&p, &s);
        assert!(uniform.mixed_size_metrics(&p, &s, p.end_char_shape).is_none());
        p.runs.push(Run::text("big", CharShapeIndex::new(1)));
        p.end_char_shape = Some(CharShapeIndex::new(1));
        p.runs.push(Run::text("", CharShapeIndex::new(999)));
        let duplicate = s.push_char_shape(s.char_shape(CharShapeIndex::new(1)).unwrap().clone());
        let facts = TextFacts::collect(&p, &s);
        assert!(facts.identity.is_none());
        assert!(facts.mixed_size_metrics(&p, &s, p.end_char_shape).is_some());
        assert!(facts.mixed_size_metrics(&p, &s, None).is_some());
        assert!(facts.mixed_size_metrics(&p, &s, Some(duplicate)).is_some());
    }
    fn linked(text: &str, id: usize) -> Run {
        Run {
            content: RunContent::Control(Box::new(hwpforge_core::Control::Hyperlink {
                url: "https://example.org/not-display-한글".into(),
                text: text.into(),
            })),
            char_shape_id: CharShapeIndex::new(id),
        }
    }
    fn hyperlink_projection_signature(
        out: &crate::EncodeOutcome,
    ) -> (crate::test_support::xml::Element, Vec<(String, String)>) {
        use crate::test_support::xml::Element;
        let header = Element::parse(&part(&out.bytes, "Contents/header.xml"));
        let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        let references = section
            .descendants("hp:p")
            .iter()
            .map(|p| {
                let end = p.children.iter().rev().find(|r| r.name == "hp:run").unwrap();
                (
                    p.attr("paraPrIDRef").unwrap().to_owned(),
                    end.attr("charPrIDRef").unwrap().to_owned(),
                )
            })
            .collect();
        (header, references)
    }
    // 이것을 실패시키는 것: 링크의 글자/모양/문단 끝 순회 누락, URL 측정, 빈 값과 개행 끝 변경.
    #[test]
    fn hyperlink_display_text_matches_plain_text_projection() {
        let (mut plain, _) = fixture();
        plain.runs.push(Run::text("link", CharShapeIndex::new(0)));
        let mut hyperlink = plain.clone();
        hyperlink.runs[1] = linked("link", 0);
        assert_eq!(paragraph_tail(&hyperlink), paragraph_tail(&plain));
        assert_eq!(paragraph_tail(&hyperlink), Tail::Text(CharShapeIndex::new(0)));
        for numbered in [false, true] {
            for texts in [
                ["", "A", "B"],
                ["A", "B", ""],
                ["A", "", "B"],
                ["", "AB", ""],
                ["", "", ""],
                ["A", "\n", ""],
                ["", "한글", ""],
                ["A", " ", ""],
            ] {
                let (mut p, mut s) = latin_number("Cambria", 1600, 1600, 100., 0);
                if !numbered {
                    s.para_shape_mut(p.para_shape_id).unwrap().heading_type = HeadingType::None;
                    s.list_marker_layouts.clear();
                }
                p.runs = texts.iter().map(|t| Run::text(*t, CharShapeIndex::new(0))).collect();
                let expected =
                    decide(&p, &s, LayoutProfile::WordCompatible, true, Admission::default())
                        .unwrap();
                for (pos, text) in texts.iter().enumerate() {
                    let mut q = p.clone();
                    q.runs[pos] = linked(text, 0);
                    assert_eq!(paragraph_tail(&q), paragraph_tail(&p));
                    assert_eq!(replacement(&q, &s).unwrap(), replacement(&p, &s).unwrap());
                    assert_eq!(
                        decide(&q, &s, LayoutProfile::WordCompatible, true, Admission::default())
                            .unwrap(),
                        expected,
                        "{numbered}/{texts:?}/{pos}"
                    );
                    let a = TextFacts::collect(&p, &s);
                    let b = TextFacts::collect(&q, &s);
                    assert_eq!(
                        (
                            &a.text,
                            a.all_text,
                            a.leading_block_tables,
                            a.latin_text,
                            a.identity,
                            a.last_body,
                            a.plain,
                            a.uniform,
                            a.all_scripts
                        ),
                        (
                            &b.text,
                            b.all_text,
                            b.leading_block_tables,
                            b.latin_text,
                            b.identity,
                            b.last_body,
                            b.plain,
                            b.uniform,
                            b.all_scripts
                        )
                    );
                    let a = encode_numbers(&number_document(vec![p.clone()]), &s);
                    let b = encode_numbers(&number_document(vec![q]), &s);
                    assert_eq!(
                        hyperlink_projection_signature(&a),
                        hyperlink_projection_signature(&b)
                    );
                }
            }
        }
    }
    // 이것을 실패시키는 것: 큰 링크 모양의 최대 높이 검사 누락, 비라틴/모양/제어의 자격 확대, 선행 표 뒤 링크 제외.
    #[test]
    fn hyperlink_shapes_and_control_exclusions_match_text() {
        for variant in 0..6 {
            let (mut p, mut store) = latin_number("Cambria", 1600, 1600, 100., 0);
            let mut shape = store.char_shape(CharShapeIndex::new(0)).unwrap().clone();
            match variant {
                0 => shape.height = HwpUnit::new(2200).unwrap(),
                1 => shape.bold = true,
                2 => shape.font_ref.latin = FontIndex::new(99),
                _ => {}
            }
            let id = store.push_char_shape(shape);
            let value = if variant == 3 {
                "한글"
            } else if variant == 4 {
                "\n"
            } else {
                "A"
            };
            p.runs = vec![Run::text(value, id), Run::text("B", CharShapeIndex::new(0))];
            let mut q = p.clone();
            q.runs[0] = linked(value, id.get());
            assert_eq!(replacement(&q, &store).unwrap(), replacement(&p, &store).unwrap());
            assert_eq!(
                decide(&q, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap(),
                decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap()
            );
        }
        let (p, store) = table_paragraph();
        let mut q = p.clone();
        q.runs[1] = linked("END", 0);
        let a = TextFacts::collect(&p, &store);
        let b = TextFacts::collect(&q, &store);
        assert!(a.leading_block_tables && b.leading_block_tables);
        assert_eq!(
            decide(&q, &store, LayoutProfile::WordCompatible, true, Admission::default()).unwrap(),
            decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default()).unwrap()
        );
        for cell in [false, true] {
            let (mut p, store) = latin_number("Cambria", 1600, 1600, 100., 0);
            let mut q = p.clone();
            q.runs[0] = linked(p.runs[0].content.as_text().unwrap(), 0);
            if cell {
                let mut host = p.clone();
                host.runs = vec![block_table(&p, CharShapeIndex::new(0))];
                p = host;
                let mut host = q.clone();
                host.runs = vec![block_table(&q, CharShapeIndex::new(0))];
                q = host;
            }
            let a = encode_numbers(&number_document(vec![p]), &store);
            let b = encode_numbers(&number_document(vec![q]), &store);
            assert_eq!(hyperlink_projection_signature(&a), hyperlink_projection_signature(&b));
            let section =
                crate::test_support::xml::Element::parse(&part(&b.bytes, "Contents/section0.xml"));
            assert_eq!(section.descendants("hp:fieldBegin").len(), 1);
        }
        let (mut p, store) = fixture();
        p.runs[0].content =
            RunContent::Control(Box::new(hwpforge_core::Control::InlinePageNumber {
                kind: hwpforge_core::control::InlinePageKind::CurrentPage,
            }));
        assert!(!TextFacts::collect(&p, &store).all_text);
        assert_eq!(paragraph_tail(&p), Tail::Ambiguous);
    }
    // 이것을 실패시키는 것: 가져오기 상태 또는 Word 호환 프로필 문턱 제거, 일반 출력에 보정 재적용.
    #[test]
    fn hyperlink_projection_requires_import_authority_and_word_profile() {
        for numbered in [false, true] {
            for marks in [false, true] {
                for percentages in [false, true] {
                    for profile in [LayoutProfile::WordCompatible, LayoutProfile::Hancom] {
                        let (mut p, mut s) = latin_number("Cambria", 1600, 1600, 100., 0);
                        if !numbered {
                            s.para_shape_mut(p.para_shape_id).unwrap().heading_type =
                                HeadingType::None;
                        }
                        p.runs[0] = linked("A", 0);
                        s.imported_paragraph_marks = marks;
                        if !percentages {
                            s.imported_percentages.clear();
                        }
                        let d = decide(&p, &s, profile, true, Admission::default()).unwrap();
                        let word = profile == LayoutProfile::WordCompatible;
                        assert_eq!(
                            d.output_end,
                            Some(CharShapeIndex::new(
                                if word && marks && (!numbered || percentages) { 0 } else { 1 }
                            ))
                        );
                        assert_eq!(d.spacing, (word && percentages && marks).then_some(87));
                        let mut document = Document::new();
                        document.set_layout_profile(profile);
                        document.add_section(hwpforge_core::Section::with_paragraphs(
                            vec![p.clone()],
                            hwpforge_core::PageSettings::a4(),
                        ));
                        let document = document.validate().unwrap();
                        let (_, plan) = prepare(&document, &s).unwrap();
                        assert_eq!(plan.records.is_empty(), !d.changed(&p));
                        if !word || (!marks && !percentages) {
                            assert_eq!(
                                output_end_char_shape(&p, &s, profile).unwrap(),
                                p.end_char_shape
                            );
                        }
                    }
                }
            }
        }
    }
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
                    minimum: None,
                    decision: Decision {
                        output_end: Some(CharShapeIndex::new(0)),
                        spacing: None,
                        before: 0,
                        marker: None,
                        align: None,
                        requirement: None,
                    },
                    final_position: ParaShapeIndex::new(0),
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
    // 이것을 실패시키는 것: atLeast를 번호용 percentage로 허용하거나 비번호 한정 분기를 제거.
    #[test]
    fn minimum_spacing_keeps_number_markers_and_margins() {
        for kind in [HeadingType::Number, HeadingType::Bullet, HeadingType::Outline] {
            for format in [NumberFormatType::Digit, NumberFormatType::RomanCapital] {
                let (mut p, mut s) = numbered_store(1);
                s.replace_font("Malgun Gothic", "Cambria");
                p.end_char_shape = Some(CharShapeIndex::new(0));
                let shape = s.para_shape_mut(p.para_shape_id).unwrap();
                shape.heading_type = kind;
                shape.line_spacing_type = hwpforge_foundation::LineSpacingType::AtLeast;
                shape.line_spacing = 2200;
                s.imported_atleast.insert(p.para_shape_id.get() as u32, 2200);
                s.imported_percentages.insert(p.para_shape_id.get() as u32, 2200.0);
                let mut def = s.numbering_at(0).unwrap().clone();
                def.levels[0].num_format = format;
                s.push_numbering(def);
                s.para_shape_mut(p.para_shape_id).unwrap().heading_id_ref = 2;
                let original = s.clone();
                let result =
                    decide(&p, &s, LayoutProfile::WordCompatible, true, Admission::default())
                        .unwrap();
                assert_eq!(result, Decision::identity(&p));
                assert_eq!(s, original);
            }
        }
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
    // 이것을 실패시키는 것: 잠정 꼬리를 둔 채 번호 파생을 할당하거나 marker 참조 변환을 생략하기.
    #[test]
    fn transient_references_keep_existing_marker_derivation_order() {
        use hwpforge_blueprint::{
            registry::StyleRegistry,
            style::{FontFamilyRange, PartialCharShape},
        };
        let (mut p, mut store) = latin_number("Cambria", 1100, 1100, 259. / 240. * 100., 0);
        for lang in ["HANGUL", "LATIN", "HANJA", "JAPANESE", "OTHER", "SYMBOL", "USER"] {
            store.push_font(crate::HwpxFont::new(1, "East", lang));
        }
        let plain_para = store.push_para_shape(crate::HwpxParaShape::default());
        let baseline = encode_numbers(&number_document(vec![p.clone()]), &store);
        let header =
            crate::test_support::xml::Element::parse(&part(&baseline.bytes, "Contents/header.xml"));
        assert!(header.descendants("hh:charPr").len() > store.char_shape_count());
        let mut registry = StyleRegistry::with_fonts(vec![]);
        registry.fonts = ["Cambria", "East"].map(|name| FontId::new(name).unwrap()).to_vec();
        let mut partial = PartialCharShape::default();
        partial.font = Some("Cambria".into());
        partial.size = Some(HwpUnit::new(1100).unwrap());
        let plain = partial.resolve("body").unwrap();
        let mut ranged = plain.clone();
        ranged.font_ranges = vec![FontFamilyRange::new(66, 66, "East".into()).unwrap()];
        registry.char_shapes = vec![plain.clone(), ranged.clone(), plain, ranged];
        let mut references = [0, 0, 2, 2].map(CharShapeIndex::new);
        crate::font_placement::connect(&registry, &mut store, &mut references).unwrap();
        assert_eq!(references.map(|id| id.get()), [0, 3, 2, 4]);
        p.runs[0].char_shape_id = references[1];
        store.list_marker_layouts.get_mut(&0).unwrap().char_shape = Some(references[3]);
        let output = encode_numbers(&number_document(vec![p.clone()]), &store);
        assert_eq!(output.bytes, baseline.bytes);
        assert_eq!(output.warnings, baseline.warnings);
        // 이것을 실패시키는 것: 글자 조각을 기존 번호 파생보다 먼저 할당하기.
        let glyph = Paragraph::with_runs(vec![Run::text("B", references[1])], plain_para);
        let changed = encode_numbers(&number_document(vec![p, glyph]), &store);
        let changed_header =
            crate::test_support::xml::Element::parse(&part(&changed.bytes, "Contents/header.xml"));
        let old_shapes = header.descendants("hh:charPr");
        let shapes = changed_header.descendants("hh:charPr");
        assert_eq!(shapes.len(), old_shapes.len() + 1);
        assert_eq!(&shapes[..old_shapes.len()], old_shapes.as_slice());
        let section = crate::test_support::xml::Element::parse(&part(
            &changed.bytes,
            "Contents/section0.xml",
        ));
        let old_section = crate::test_support::xml::Element::parse(&part(
            &baseline.bytes,
            "Contents/section0.xml",
        ));
        assert_eq!(section.descendants("hp:p")[0], old_section.descendants("hp:p")[0]);
        let runs = section.descendants("hp:run");
        let glyph = runs
            .iter()
            .find(|r| r.children.iter().any(|t| t.name == "hp:t" && t.text == "B"))
            .unwrap();
        assert_eq!(glyph.attr("charPrIDRef"), Some(old_shapes.len().to_string().as_str()));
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
        for ((source, _, _, _), target) in &plan.definitions {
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
    // 이것을 실패시키는 것: 각 허용 구간의 상하한 이동, 틈·제어·공백·다른 문자 허용,
    // LF 제외, 결합 악센트 정규화. 빈 문자열은 all의 항등값을 유지한다.
    #[test]
    fn latin_text_scalar_boundaries() {
        for (text, expected) in [
            ("", true),
            ("\n", true),
            (" ", true),
            ("~", true),
            ("\u{1f}", false),
            ("\u{7f}", false),
            ("\t", false),
            ("\r", false),
            ("¿", false),
            ("À", true),
            ("Ö", true),
            ("×", false),
            ("Ø", true),
            ("ö", true),
            ("÷", false),
            ("ø", true),
            ("ÿ", true),
            ("Ā", false),
            ("e\u{301}", false),
            ("é", true),
            ("\u{a0}", false),
            ("ª", false),
            ("º", false),
            ("é\nñ", true),
            ("‘é’", false),
            ("Α", false),
            ("Я", false),
        ] {
            let (mut p, store) = fixture();
            p.runs[0].content = RunContent::Text(text.into());
            assert_eq!(TextFacts::collect(&p, &store).latin_text, expected, "{text:?}");
        }
    }
    fn latin_wire(
        out: &crate::EncodeOutcome,
        q: &str,
        vertical: &str,
        before: [&str; 2],
        end: &str,
        marker: [&str; 4],
        warnings: u64,
    ) {
        use crate::test_support::xml::Element;
        let h = Element::parse(&part(&out.bytes, "Contents/header.xml"));
        let s = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        for p in s.descendants("hp:p") {
            let shape = h
                .descendants("hh:paraPr")
                .into_iter()
                .find(|c| c.attr("id") == p.attr("paraPrIDRef"))
                .unwrap();
            assert_eq!(shape.child("hh:align").attr("vertical"), Some(vertical));
            for (branch, value) in ["hp:case", "hp:default"].into_iter().zip(before) {
                let b = shape.child("hp:switch").child(branch);
                assert_eq!(b.child("hh:lineSpacing").attr("type"), Some("PERCENT"));
                assert_eq!(b.child("hh:lineSpacing").attr("value"), Some(q));
                assert_eq!(b.child("hh:margin").child("hc:prev").attr("value"), Some(value));
            }
            let heading = shape.child("hh:heading");
            let definition = h
                .descendants("hh:numbering")
                .into_iter()
                .find(|n| n.attr("id") == heading.attr("idRef"))
                .unwrap();
            let head = definition
                .descendants("hh:paraHead")
                .into_iter()
                .find(|n| n.attr("level") == Some("1"))
                .unwrap();
            assert_eq!(head.attr("widthAdjust"), Some(marker[3]));
            let cp =
                |id| h.descendants("hh:charPr").into_iter().find(|c| c.attr("id") == id).unwrap();
            let mc = cp(head.attr("charPrIDRef"));
            assert_eq!(mc.attr("height"), Some(marker[0]));
            for slot in ["hangul", "latin", "hanja", "japanese", "other", "symbol", "user"] {
                assert_eq!(mc.child("hh:relSz").attr(slot), Some(marker[1]));
                assert_eq!(mc.child("hh:offset").attr(slot), Some(marker[2]));
            }
            let runs: Vec<_> = p.children.iter().filter(|r| r.name == "hp:run").collect();
            let ec = cp(runs.last().unwrap().attr("charPrIDRef"));
            assert_eq!(ec.attr("height"), Some(end));
            for r in runs {
                let c = cp(r.attr("charPrIDRef"));
                assert_eq!(c.child("hh:relSz").attr("latin"), Some("100"));
                assert_eq!(c.child("hh:offset").attr("latin"), Some("0"));
            }
        }
        assert_eq!(
            out.warnings
                .iter()
                .filter_map(|w| match w {
                    EncodeWarning::ParagraphEndMarkReplaced { count, .. } => Some(*count),
                    _ => None,
                })
                .sum::<u64>(),
            warnings
        );
    }
    // 이것을 실패시키는 것: candidate를 종전 ASCII 집합으로 되돌림.
    #[test]
    fn latin_letter_number_replaces_end_mark() {
        let (mut p, s) = latin_number("Cambria", 1600, 1600, 100., 0);
        p.runs[0].content = RunContent::Text("Refé".into());
        let original = s.clone();
        let doc = number_document(vec![p]);
        let out = encode_numbers(&doc, &s);
        latin_wire(&out, "87", "BASELINE", ["474", "948"], "1100", ["1470", "109", "0", "330"], 1);
        assert_eq!(out.bytes, encode_numbers(&doc, &s).bytes);
        assert_eq!(s, original);
    }
    fn unused_slots(store: &mut HwpxStyleStore, slots: &[usize]) {
        for (i, lang) in
            ["HANGUL", "HANJA", "JAPANESE", "OTHER", "SYMBOL", "USER"].into_iter().enumerate()
        {
            store.push_font(crate::HwpxFont::new(1, format!("Unused {lang}"), lang));
            if slots.contains(&i) {
                for id in [0, 1] {
                    let f = &mut store.char_shape_mut(CharShapeIndex::new(id)).unwrap().font_ref;
                    let r = match i {
                        0 => &mut f.hangul,
                        1 => &mut f.hanja,
                        2 => &mut f.japanese,
                        3 => &mut f.other,
                        4 => &mut f.symbol,
                        _ => &mut f.user,
                    };
                    *r = FontIndex::new(1);
                }
            }
        }
    }
    // 이것을 실패시키는 것: 미사용 여섯 칸을 승인된 알파벳에도 항상 검사.
    #[test]
    fn latin_number_ignores_unused_font_slots() {
        for slots in [vec![0], vec![1], vec![2], vec![3], vec![4], vec![5], vec![0, 1, 2, 3, 4, 5]]
        {
            let (mut p, mut s) = latin_number("Cambria", 1600, 1600, 100., 0);
            p.runs[0].content = RunContent::Text("Refé".into());
            unused_slots(&mut s, &slots);
            latin_wire(
                &encode_numbers(&number_document(vec![p]), &s),
                "87",
                "BASELINE",
                ["474", "948"],
                "1100",
                ["1470", "109", "0", "330"],
                1,
            );
        }
    }
    // 이것을 실패시키는 것: numbered_facts의 all_scripts 거부 삭제.
    #[test]
    fn unselected_scripts_keep_number_end_guard() {
        let (mut p, mut s) = latin_number("Cambria", 1600, 1600, 100., 0);
        p.runs[0].content = RunContent::Text("Ref×".into());
        unused_slots(&mut s, &[0, 1, 2, 3, 4, 5]);
        latin_wire(
            &encode_numbers(&number_document(vec![p]), &s),
            "100",
            "BASELINE",
            ["0", "0"],
            "1600",
            ["1600", "100", "0", "200"],
            0,
        );
    }
    // 이것을 실패시키는 것: numbered_facts에 latin_text 필수조건 추가.
    #[test]
    fn unselected_scripts_keep_legacy_end_replacement() {
        let (mut p, s) = latin_number("Cambria", 1600, 1600, 100., 0);
        p.runs[0].content = RunContent::Text("Ref×".into());
        latin_wire(
            &encode_numbers(&number_document(vec![p]), &s),
            "100",
            "BASELINE",
            ["354", "708"],
            "1100",
            ["1600", "100", "0", "200"],
            1,
        );
    }
    // 이것을 실패시키는 것: 끝 표시 불변이면 정렬 전에 반환.
    #[test]
    fn latin_number_alignment_keeps_marker_offset() {
        let (mut p, s) = latin_number("Cambria", 1100, 1100, 115., 0);
        p.runs[0].content = RunContent::Text("Refé".into());
        latin_wire(
            &encode_numbers(&number_document(vec![p]), &s),
            "100",
            "BOTTOM",
            ["0", "0"],
            "1100",
            ["1100", "100", "-20", "700"],
            0,
        );
    }
    // 이것을 실패시키는 것: Latin 알파벳 문단을 정의별 참조 상한에서 누락.
    #[test]
    fn latin_number_keeps_conservative_digit_bound() {
        let (mut p, mut s) = latin_number("Cambria", 1600, 1600, 100., 0);
        p.runs[0].content = RunContent::Text("Refé".into());
        let mut definition = s.numbering_at(0).unwrap().clone();
        definition.start = 8;
        definition.levels[0].start = 8;
        s.push_numbering(definition);
        s.para_shape_mut(p.para_shape_id).unwrap().heading_id_ref = 2;
        let out = encode_numbers(&number_document(vec![p.clone(), p.clone(), p]), &s);
        latin_wire(&out, "87", "BASELINE", ["370", "740"], "1100", ["1600", "100", "0", "200"], 3);
        let h = crate::test_support::xml::Element::parse(&part(&out.bytes, "Contents/header.xml"));
        let s =
            crate::test_support::xml::Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        let refs: Vec<_> = s.descendants("hp:p").iter().map(|p| p.attr("paraPrIDRef")).collect();
        assert_eq!(refs, [refs[0]; 3]);
        let shape =
            h.descendants("hh:paraPr").into_iter().find(|n| n.attr("id") == refs[0]).unwrap();
        let numbering = h
            .descendants("hh:numbering")
            .into_iter()
            .find(|n| n.attr("id") == shape.child("hh:heading").attr("idRef"))
            .unwrap();
        assert_eq!(numbering.descendants("hh:paraHead")[0].attr("start"), Some("8"));
    }
    // 이것을 실패시키는 것: compatible의 전체 font_ref 비교를 LATIN 비교로 축소.
    #[test]
    fn latin_letter_tail_keeps_full_format_compatibility() {
        let (mut p, mut s) = latin_number("Cambria", 1600, 1600, 100., 0);
        p.runs[0].content = RunContent::Text("Refé".into());
        s.push_font(crate::HwpxFont::new(1, "Unused end", "HANGUL"));
        s.char_shape_mut(CharShapeIndex::new(1)).unwrap().font_ref.hangul = FontIndex::new(1);
        latin_wire(
            &encode_numbers(&number_document(vec![p]), &s),
            "100",
            "BASELINE",
            ["0", "0"],
            "1600",
            ["1600", "100", "0", "200"],
            0,
        );
    }
    // 이것을 실패시키는 것: 빈 논리 줄 보호 삭제, run마다 빈 줄 판정, 연결 중 빈 줄 제거.
    #[test]
    fn latin_logical_lines_use_joined_runs() {
        for (runs, vertical) in [
            (vec![""], "BASELINE"),
            (vec![" "], "BASELINE"),
            (vec!["\n"], "BASELINE"),
            (vec!["\né"], "BASELINE"),
            (vec!["é\n\nñ"], "BASELINE"),
            (vec!["é\n"], "BASELINE"),
            (vec!["é\n \nñ"], "BASELINE"),
            (vec!["é\nñ"], "BOTTOM"),
            (vec!["é", "\n", "ñ"], "BOTTOM"),
            (vec!["é", "\n", "\n", "ñ"], "BASELINE"),
        ] {
            let (mut p, mut store) = latin_number("Cambria", 1100, 1100, 150., 0);
            store.para_shape_mut(p.para_shape_id).unwrap().heading_type = HeadingType::None;
            store.list_marker_layouts.clear();
            p.runs = runs
                .iter()
                .map(|text| hwpforge_core::Run::text(*text, CharShapeIndex::new(0)))
                .collect();
            let out = encode_numbers(&number_document(vec![p]), &store);
            let h =
                crate::test_support::xml::Element::parse(&part(&out.bytes, "Contents/header.xml"));
            let s = crate::test_support::xml::Element::parse(&part(
                &out.bytes,
                "Contents/section0.xml",
            ));
            let shape = h
                .descendants("hh:paraPr")
                .into_iter()
                .find(|n| n.attr("id") == s.child("hp:p").attr("paraPrIDRef"))
                .unwrap();
            assert_eq!(shape.child("hh:align").attr("vertical"), Some(vertical), "{runs:?}");
            for b in ["hp:case", "hp:default"] {
                let b = shape.child("hp:switch").child(b);
                assert_eq!(b.child("hh:lineSpacing").attr("type"), Some("PERCENT"));
                assert_eq!(b.child("hh:lineSpacing").attr("value"), Some("131"));
                assert_eq!(b.child("hh:margin").child("hc:prev").attr("value"), Some("0"));
            }
        }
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
    // 이것을 실패시키는 것: 상자 높이/자연 기준선 경쟁/원본 rise/추가 before를 본문 잔차로 대체.
    // These are independently calculated competing residuals, not new visual measurements.
    #[test]
    fn oversized_marker_alignment_uses_first_line_box_residuals() {
        for (end, marker, before, align, offset) in [
            (1100, 3000, 0, Some(Align::Bottom), Some(7)),
            (1100, 3200, 0, None, None),
            (3000, 3000, 285, None, None),
            (1600, 1600, 354, Some(Align::Bottom), Some(-7)),
        ] {
            let (p, store) = latin_number("Cambria", end, marker, 115., 0);
            let result =
                decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap();
            assert_eq!(result.spacing, Some(100));
            assert_eq!(result.before, before);
            assert_eq!(result.align, align, "{end}/{marker}");
            assert_eq!(result.marker.map(|marker| marker.offset), offset);
            assert_eq!(
                result.output_end,
                Some(CharShapeIndex::new(if end > 1100 { 0 } else { 1 }))
            );
        }
    }
    // 이것을 실패시키는 것: 본문과 표지의 서로 다른 측정 글꼴을 같은 조합으로 취급.
    #[test]
    fn marker_projection_requires_the_same_measured_font_identity() {
        for percent in [100., 115.] {
            let (p, mut store) = latin_number("Cambria", 1600, 1600, percent, 0);
            store.push_font(crate::HwpxFont::new(1, "Calibri", "LATIN"));
            store.char_shape_mut(CharShapeIndex::new(2)).unwrap().font_ref.latin =
                FontIndex::new(1);
            let result =
                decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap();
            assert_eq!(result.before, if percent == 100. { 370 } else { 354 });
            assert_eq!(result.align, None);
            assert_eq!(result.marker, None);
        }
    }
    // 이것을 실패시키는 것: 원본 배수 보호/작은 BASELINE 잔차 보호/출력 배수 경계 삭제,
    // TOP 후보 생략, 큰 표지의 TOP 허용, offset 범위 실패의 부분 적용.
    #[test]
    fn minimum_residual_alignment_respects_source_spacing_and_marker_bounds() {
        for (family, percent, expected, spacing) in [
            ("Cambria", 100., None, 87),
            ("Cambria", 259. / 240. * 100., Some(Align::Top), 94),
            ("Cambria", 115., Some(Align::Bottom), 100),
            ("Cambria", 150., Some(Align::Bottom), 131),
            ("Calibri", 100., None, 85),
            ("Calibri", 259. / 240. * 100., Some(Align::Top), 91),
            ("Calibri", 115., Some(Align::Top), 97),
            ("Calibri", 150., Some(Align::Top), 127),
        ] {
            for size in [900, 1100, 1400, 2000] {
                let (p, mut store) = latin_number(family, size, size, percent, 0);
                store.char_shape_mut(CharShapeIndex::new(0)).unwrap().height =
                    HwpUnit::new(size).unwrap();
                store.para_shape_mut(p.para_shape_id).unwrap().heading_type = HeadingType::None;
                let decision =
                    decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                        .unwrap();
                assert_eq!(decision.spacing, Some(spacing));
                assert_eq!(decision.align, expected, "{family}/{percent}/{size}");
            }
        }
        // BASELINE remains because its residual is the smallest, even without the small-change guard.
        let (p, mut store) = latin_number("Cambria", 1100, 1100, 242. / 240. * 100., 0);
        store.para_shape_mut(p.para_shape_id).unwrap().heading_type = HeadingType::None;
        assert_eq!(
            decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                .unwrap()
                .align,
            None
        );
        for marker in [100, 1200, 1600] {
            let (p, store) = latin_number("Cambria", 1100, marker, 259. / 240. * 100., 0);
            let result =
                decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap();
            assert_eq!(result.align, None);
            assert_eq!(result.marker, None);
        }
    }
    // 이것을 실패시키는 것: TOP 표지 가지 생략, 본문/끝 offset 변경, 끝 표시 불변 조기 반환.
    #[test]
    fn top_number_alignment_offsets_only_the_marker_and_keeps_end_formatting() {
        for family in ["Cambria", "Calibri"] {
            let (p, store) = latin_number(family, 1100, 1100, 259. / 240. * 100., 0);
            let original = store.clone();
            let result =
                decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap();
            assert_eq!(result.align, Some(Align::Top));
            assert_eq!(result.marker.unwrap().offset, 20);
            let out = encode_numbers(&number_document(vec![p]), &store);
            assert_number_output(&out, &[(if family == "Cambria" { 94 } else { 91 }, 0, 1)]);
            let header =
                crate::test_support::xml::Element::parse(&part(&out.bytes, "Contents/header.xml"));
            let section = crate::test_support::xml::Element::parse(&part(
                &out.bytes,
                "Contents/section0.xml",
            ));
            let shape = header
                .descendants("hh:paraPr")
                .into_iter()
                .find(|shape| shape.attr("id") == section.child("hp:p").attr("paraPrIDRef"))
                .unwrap();
            assert_eq!(shape.child("hh:align").attr("vertical"), Some("TOP"));
            let head = header.descendants("hh:paraHead")[0];
            let marker = header
                .descendants("hh:charPr")
                .into_iter()
                .find(|c| c.attr("id") == head.attr("charPrIDRef"))
                .unwrap();
            assert_eq!(marker.child("hh:offset").attr("latin"), Some("20"));
            for id in ["0", "1"] {
                let character = header
                    .descendants("hh:charPr")
                    .into_iter()
                    .find(|c| c.attr("id") == Some(id))
                    .unwrap();
                assert_eq!(character.child("hh:offset").attr("latin"), Some("0"));
            }
            assert!(!out
                .warnings
                .iter()
                .any(|warning| matches!(warning, EncodeWarning::ParagraphEndMarkReplaced { .. })));
            assert_eq!(store, original);
        }
    }
    // 이것을 실패시키는 것: 미지원 경로/도형 캡션/공유 표 캡션의 사전 억제를 생략하거나 전체 변환 거부.
    #[test]
    fn shared_approximate_definitions_keep_the_original_marker_projection() {
        use hwpforge_core::{
            caption::{Caption, CaptionSide},
            control::Control,
            Table, TableCell, TableRow,
        };
        for context in [
            "footer",
            "shape_caption",
            "table_caption",
            "zero_start",
            "invalid_level",
            "floating_textbox",
            "ellipse",
            "polygon",
            "image_caption",
        ] {
            let (p, mut store) = latin_number(
                "Cambria",
                1600,
                1600,
                if context == "zero_start" { 115. } else { 100. },
                0,
            );
            if context == "zero_start" {
                let mut definition = store.numbering_at(0).unwrap().clone();
                definition.levels[0].start = 0;
                store.push_numbering(definition);
                store.para_shape_mut(p.para_shape_id).unwrap().heading_id_ref = 2;
            }
            if context == "invalid_level" {
                let mut definition = store.numbering_at(0).unwrap().clone();
                definition.levels[0].level = 11;
                definition.levels[0].text = "^11.".into();
                store.push_numbering(definition);
                let para = store.para_shape_mut(p.para_shape_id).unwrap();
                para.heading_id_ref = 2;
                para.heading_level = 10;
            }
            let mut document: Document<hwpforge_core::Draft> = serde_json::from_value(
                serde_json::to_value(number_document(vec![p.clone()])).unwrap(),
            )
            .unwrap();
            let section = &mut document.sections_mut()[0];
            match context {
                "zero_start" | "invalid_level" => {}
                "footer" => section
                    .footers
                    .push(hwpforge_core::section::HeaderFooter::all_pages(vec![p.clone()])),
                "shape_caption" => {
                    let mut shape = Control::text_box(
                        vec![p.clone()],
                        HwpUnit::new(10000).unwrap(),
                        HwpUnit::new(10000).unwrap(),
                    );
                    if let Control::TextBox { caption, .. } = &mut shape {
                        *caption = Some(Caption::new(vec![p.clone()], CaptionSide::Bottom));
                    }
                    section.paragraphs.push(Paragraph::with_runs(
                        vec![Run {
                            content: RunContent::Control(Box::new(shape)),
                            char_shape_id: CharShapeIndex::new(0),
                        }],
                        p.para_shape_id,
                    ));
                }
                "floating_textbox" | "ellipse" | "polygon" => {
                    let unit = HwpUnit::new(10000).unwrap();
                    let shape = if context == "ellipse" {
                        Control::ellipse_with_text(unit, unit, vec![p.clone()])
                    } else if context == "polygon" {
                        let mut shape = Control::polygon(vec![
                            hwpforge_core::control::ShapePoint::new(0, 0),
                            hwpforge_core::control::ShapePoint::new(10000, 0),
                            hwpforge_core::control::ShapePoint::new(0, 10000),
                        ])
                        .unwrap();
                        if let Control::Polygon { paragraphs, .. } = &mut shape {
                            *paragraphs = vec![p.clone()];
                        }
                        shape
                    } else {
                        let mut shape = Control::text_box(vec![p.clone()], unit, unit);
                        if let Control::TextBox { placement, .. } = &mut shape {
                            *placement = Some(
                                hwpforge_core::ObjectPlacement::legacy_inline_defaults()
                                    .with_treat_as_char(false),
                            );
                        }
                        shape
                    };
                    section.paragraphs.push(Paragraph::with_runs(
                        vec![Run {
                            content: RunContent::Control(Box::new(shape)),
                            char_shape_id: CharShapeIndex::new(0),
                        }],
                        p.para_shape_id,
                    ));
                }
                "image_caption" => {
                    let mut image = hwpforge_core::image::Image::new(
                        "",
                        HwpUnit::new(10000).unwrap(),
                        HwpUnit::new(10000).unwrap(),
                        hwpforge_core::image::ImageFormat::Png,
                    );
                    image.caption = Some(Caption::new(vec![p.clone()], CaptionSide::Bottom));
                    section.paragraphs.push(Paragraph::with_runs(
                        vec![Run {
                            content: RunContent::Image(image),
                            char_shape_id: CharShapeIndex::new(0),
                        }],
                        p.para_shape_id,
                    ));
                }
                _ => {
                    let mut table = Table::new(vec![TableRow::new(vec![TableCell::new(
                        vec![p.clone()],
                        HwpUnit::new(10000).unwrap(),
                    )])]);
                    table.caption = Some(Caption::new(vec![p.clone()], CaptionSide::Bottom));
                    section.paragraphs.push(Paragraph::with_runs(
                        vec![Run {
                            content: RunContent::Table(Box::new(table)),
                            char_shape_id: CharShapeIndex::new(0),
                        }],
                        p.para_shape_id,
                    ));
                }
            }
            let document = document.validate().unwrap();
            let (_, plan) = prepare(&document, &store).unwrap();
            let record = &plan.records[&vec![PathSeg::Section(0), PathSeg::BodyParagraph(0)]];
            assert_eq!(
                record.decision.before,
                if context == "zero_start" { 354 } else { 370 },
                "{context}"
            );
            assert_eq!(record.decision.marker, None, "{context}");
            assert_eq!(record.decision.align, None, "{context}");
            // The encoder independently rejects this invalid source level before emission.
            if context != "invalid_level" {
                let _ = encode_numbers(&document, &store);
            }
        }
    }
    // 이것을 실패시키는 것: 표지 글자 intern 키에 슬롯을 포함하거나 표지/정렬 없는 문단 키로 합침.
    #[test]
    fn marker_glyph_interning_is_independent_of_slot_and_body_geometry() {
        let (p, mut store) = latin_number("Cambria", 1600, 1600, 100., 0);
        let other = store.push_para_shape(store.para_shape(p.para_shape_id).unwrap().clone());
        store.imported_percentages.insert(other.get() as u32, 100.);
        let mut layout = store.list_marker_layouts[&0];
        layout.text_start =
            hwpforge_blueprint::ListTextStart::FromAnchor(HwpUnit::new(2835).unwrap());
        store.list_marker_layouts.insert(other.get() as u32, layout);
        let mut q = p.clone();
        q.para_shape_id = other;
        let original_chars = store.char_shape_count();
        let (out, plan) = prepare(&number_document(vec![p, q]), &store).unwrap();
        assert_eq!(out.char_shape_count(), original_chars + 1);
        assert_eq!(
            plan.records
                .values()
                .map(|record| record.decision.requirement.as_ref().unwrap().metrics.width_adjust)
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([330, 1365])
        );
        let (p, mut store) = latin_number("Cambria", 1100, 1600, 115., 0);
        let mut body = store.char_shape(CharShapeIndex::new(0)).unwrap().clone();
        body.height = HwpUnit::new(1400).unwrap();
        let body = store.push_char_shape(body);
        let mut q = p.clone();
        q.runs[0].char_shape_id = body;
        q.end_char_shape = Some(body);
        let (output, plan) = prepare(&number_document(vec![p, q]), &store).unwrap();
        assert_eq!(
            plan.records
                .values()
                .map(|record| record.decision.marker.unwrap().offset)
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([-15, -7])
        );
        assert_eq!(
            plan.records
                .values()
                .map(|record| record.final_position)
                .collect::<BTreeSet<_>>()
                .len(),
            2
        );
        assert_eq!(
            plan.records
                .values()
                .map(|record| {
                    let id = record.decision.requirement.as_ref().unwrap().metrics.char_pr_id_ref;
                    output.char_shape(CharShapeIndex::new(id as usize)).unwrap().char_offset
                })
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([-15, -7])
        );
    }
    // 이것을 실패시키는 것: 번호 없는 정렬 생략, 끝 표시 불변 조기 반환, 작은 번호 offset 0,
    // offset 부호 반전, 본문 크기와 무관한 여백, 파생 키의 정렬/표지 누락, 원본 제자리 수정.
    #[test]
    fn bottom_alignment_moves_only_selected_paragraphs_and_marker_glyphs() {
        for (body, marker, offset) in [(1100, 1600, -7), (1400, 1600, -15), (1100, 1100, -20)] {
            let (p, mut store) = latin_number("Cambria", body, marker, 115., 0);
            store.char_shape_mut(CharShapeIndex::new(0)).unwrap().height =
                HwpUnit::new(body).unwrap();
            let original = store.clone();
            let result =
                decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap();
            assert_eq!(result.output_end, p.end_char_shape);
            assert_eq!(result.before, 0);
            assert_eq!(result.align, Some(Align::Bottom));
            assert_eq!(result.marker.unwrap().offset, offset);
            let out = encode_numbers(&number_document(vec![p]), &store);
            let header =
                crate::test_support::xml::Element::parse(&part(&out.bytes, "Contents/header.xml"));
            let section = crate::test_support::xml::Element::parse(&part(
                &out.bytes,
                "Contents/section0.xml",
            ));
            let shape = header
                .descendants("hh:paraPr")
                .into_iter()
                .find(|shape| shape.attr("id") == section.child("hp:p").attr("paraPrIDRef"))
                .unwrap();
            assert_eq!(shape.child("hh:align").attr("vertical"), Some("BOTTOM"));
            assert_number_output(&out, &[(100, 0, 1)]);
            let head = header.descendants("hh:paraHead")[0];
            let character = header
                .descendants("hh:charPr")
                .into_iter()
                .find(|c| c.attr("id") == head.attr("charPrIDRef"))
                .unwrap();
            assert_eq!(
                character.child("hh:offset").attr("latin"),
                Some(offset.to_string().as_str())
            );
            assert_eq!(store, original);
        }
        let (mut p, mut store) = latin_number("Cambria", 1100, 1100, 150., 0);
        store.para_shape_mut(p.para_shape_id).unwrap().heading_type = HeadingType::None;
        store.list_marker_layouts.clear();
        p.end_char_shape = Some(CharShapeIndex::new(0));
        let mut excluded = p.clone();
        excluded.runs[0].content = RunContent::Text("Ref×".into());
        let mut tiny = store.char_shape(CharShapeIndex::new(0)).unwrap().clone();
        tiny.height = HwpUnit::new(200).unwrap();
        let tiny_id = store.push_char_shape(tiny);
        let mut small = p.clone();
        small.runs[0].char_shape_id = tiny_id;
        small.end_char_shape = Some(tiny_id);
        let original = store.clone();
        let document = number_document(vec![p.clone(), excluded, small]);
        let (output, plan) = prepare(&document, &store).unwrap();
        assert_eq!(
            plan.records[&vec![PathSeg::Section(0), PathSeg::BodyParagraph(0)]].decision.align,
            Some(Align::Bottom)
        );
        assert!(!plan.records.contains_key(&vec![PathSeg::Section(0), PathSeg::BodyParagraph(1)]));
        assert_eq!(
            plan.records[&vec![PathSeg::Section(0), PathSeg::BodyParagraph(2)]].decision.align,
            None
        );
        assert_ne!(
            plan.records[&vec![PathSeg::Section(0), PathSeg::BodyParagraph(0)]].final_position,
            plan.records[&vec![PathSeg::Section(0), PathSeg::BodyParagraph(2)]].final_position
        );
        let encoded = encode_numbers(&document, &store);
        let header =
            crate::test_support::xml::Element::parse(&part(&encoded.bytes, "Contents/header.xml"));
        let section = crate::test_support::xml::Element::parse(&part(
            &encoded.bytes,
            "Contents/section0.xml",
        ));
        for (index, vertical) in [(0, "BOTTOM"), (1, "BASELINE"), (2, "BASELINE")] {
            let paragraph = section.descendants("hp:p")[index];
            let shape = header
                .descendants("hh:paraPr")
                .into_iter()
                .find(|shape| shape.attr("id") == paragraph.attr("paraPrIDRef"))
                .unwrap();
            assert_eq!(shape.child("hh:align").attr("vertical"), Some(vertical));
        }
        assert_eq!(
            output.para_shape(p.para_shape_id).unwrap(),
            store.para_shape(p.para_shape_id).unwrap()
        );
        assert_eq!(store, original);
        for vertical in ["TOP", "CENTER", "BOTTOM", "unrecognized"] {
            store.para_shape_mut(p.para_shape_id).unwrap().vertical_align = vertical.into();
            let result =
                decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap();
            assert_eq!(result.align, None);
            assert_eq!(result.marker, None);
        }
    }
    // 이것을 실패시키는 것: 연결된 본문의 빈 논리 줄 보호 삭제, 출력 100% 조건/작은 잔차 보호 삭제.
    #[test]
    fn alignment_requires_nonempty_logical_lines_and_improves_baseline() {
        for text in ["A", "\nA", "A\n\nB", "A\n", "A\n \nB", ""] {
            let (mut p, mut store) = latin_number("Cambria", 1100, 1100, 115., 0);
            store.para_shape_mut(p.para_shape_id).unwrap().heading_type = HeadingType::None;
            p.runs = text
                .split_inclusive('\n')
                .map(|part| Run::text(part, CharShapeIndex::new(0)))
                .collect();
            let result =
                decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                    .unwrap();
            assert_eq!(result.align, (text == "A").then_some(Align::Bottom));
        }
        let (mut p, mut store) = latin_number("Cambria", 1100, 1100, 259. / 240. * 100., 0);
        store.para_shape_mut(p.para_shape_id).unwrap().heading_type = HeadingType::None;
        assert_eq!(
            decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                .unwrap()
                .align,
            Some(Align::Top)
        );
        for id in [0, 1] {
            store.char_shape_mut(CharShapeIndex::new(id)).unwrap().height =
                HwpUnit::new(200).unwrap();
        }
        store.para_shape_mut(p.para_shape_id).unwrap().line_spacing = 150;
        store.imported_percentages.insert(0, 150.);
        p.end_char_shape = Some(CharShapeIndex::new(0));
        assert_eq!(
            decide(&p, &store, LayoutProfile::WordCompatible, true, Admission::default())
                .unwrap()
                .align,
            None
        );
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
            assert_eq!(result.marker.map(|marker| marker.relative).unwrap_or(100), 100);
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
        let (p, mut store) = latin_number("Cambria", 1600, 1600, 100., 0);
        let mut definition = store.numbering_at(0).unwrap().clone();
        definition.levels[0].start = 8;
        store.push_numbering(definition);
        store.para_shape_mut(p.para_shape_id).unwrap().heading_id_ref = 2;
        let mut excluded = p.clone();
        // 이것을 실패시키는 것: 선택 집합 밖 문단을 정의별 참조 상한에서 누락.
        excluded.runs[0].content = RunContent::Text("Ref×".into());
        let (_, plan) = prepare(&number_document(vec![p.clone(), p, excluded]), &store).unwrap();
        assert_eq!(
            plan.records[&vec![PathSeg::Section(0), PathSeg::BodyParagraph(0)]].decision.before,
            370
        );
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
        for text in ["A\tB", "A\rB", "Ref×", "A–B", "한글"] {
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
        for (percentage, q, vertical) in [(100., "87", "BASELINE"), (150., "131", "BOTTOM")] {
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
    fn block_table(p: &Paragraph, shape: CharShapeIndex) -> Run {
        use hwpforge_core::{Table, TableCell, TableRow};
        Run {
            content: RunContent::Table(Box::new(Table::new(vec![TableRow::new(vec![
                TableCell::new(vec![p.clone()], HwpUnit::new(10000).unwrap()),
            ])]))),
            char_shape_id: shape,
        }
    }
    fn table_paragraph() -> (Paragraph, HwpxStyleStore) {
        let (mut p, mut s) = fixture();
        p.end_char_shape = Some(CharShapeIndex::new(0));
        p.runs[0].content = RunContent::Text("END".into());
        s.para_shape_mut(p.para_shape_id).unwrap().line_spacing = 100;
        s.imported_percentages.insert(0, 100.);
        let mut cell = p.clone();
        cell.runs[0].content = RunContent::Text("CELL".into());
        p.runs.insert(0, block_table(&cell, CharShapeIndex::new(1)));
        (p, s)
    }
    fn table_wire(out: &crate::EncodeOutcome, expected: &[(&str, &str)]) {
        use crate::test_support::xml::Element;
        let h = Element::parse(&part(&out.bytes, "Contents/header.xml"));
        let section = Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        let holders: Vec<_> = section.children.iter().filter(|p| p.name == "hp:p").collect();
        assert_eq!(holders.len(), expected.len());
        for (p, &(q, vertical)) in holders.into_iter().zip(expected) {
            let shape = h
                .descendants("hh:paraPr")
                .into_iter()
                .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
                .unwrap();
            assert_eq!(shape.child("hh:align").attr("vertical"), Some(vertical));
            for branch in ["hp:case", "hp:default"] {
                let b = shape.child("hp:switch").child(branch);
                let spacing = b.child("hh:lineSpacing");
                assert_eq!(spacing.attr("type"), Some("PERCENT"));
                assert_eq!(spacing.attr("unit"), Some("HWPUNIT"));
                assert_eq!(spacing.attr("value"), Some(q));
                assert_eq!(b.child("hh:margin").child("hc:prev").attr("value"), Some("0"));
            }
        }
    }
    // 이것을 실패시키는 것: candidate의 선행 블록 표 허용 제거, 표 identity 포함, 표 q를 87로 고정,
    // 표 정렬 전에 반환, 표 문단의 최종 정렬 또는 TOP 선택만 삭제.
    #[test]
    fn leading_table_spacing_and_alignment() {
        for (family, original, q, alignment) in [
            ("Cambria", 100., "87", "BASELINE"),
            ("Cambria", 115., "100", "BOTTOM"),
            ("Calibri", 100., "85", "BASELINE"),
            ("Calibri", 150., "127", "TOP"),
        ] {
            let (mut p, mut s) = table_paragraph();
            let old = s.iter_fonts().next().unwrap().face_name.clone();
            s.replace_font(&old, family);
            s.char_shape_mut(CharShapeIndex::new(1)).unwrap().height = HwpUnit::new(2600).unwrap();
            s.push_font(crate::HwpxFont::new(1, "Unmeasured", "LATIN"));
            s.char_shape_mut(CharShapeIndex::new(1)).unwrap().font_ref.latin = FontIndex::new(1);
            s.para_shape_mut(p.para_shape_id).unwrap().line_spacing = original as i32;
            s.imported_percentages.insert(0, original);
            let mut control = p.clone();
            control.runs.remove(0);
            let reference = encode_numbers(&number_document(vec![control]), &s);
            let section = crate::test_support::xml::Element::parse(&part(
                &reference.bytes,
                "Contents/section0.xml",
            ));
            let header = crate::test_support::xml::Element::parse(&part(
                &reference.bytes,
                "Contents/header.xml",
            ));
            let shape = header
                .descendants("hh:paraPr")
                .into_iter()
                .find(|s| s.attr("id") == section.child("hp:p").attr("paraPrIDRef"))
                .unwrap();
            let vertical = if alignment == "TOP" {
                let actual = shape.child("hh:align").attr("vertical").unwrap();
                assert!(matches!(actual, "TOP" | "BOTTOM"));
                assert_eq!(
                    shape.child("hp:switch").child("hp:case").child("hh:lineSpacing").attr("value"),
                    Some("127")
                );
                if actual == "TOP" {
                    "TOP"
                } else {
                    "BOTTOM"
                }
            } else {
                alignment
            };
            for explicit in [false, true] {
                if let RunContent::Table(t) = &mut p.runs[0].content {
                    t.placement = explicit.then(crate::encoder::table_default_placement);
                }
                let out = encode_numbers(&number_document(vec![p.clone()]), &s);
                table_wire(&out, &[(q, vertical)]);
                let h = crate::test_support::xml::Element::parse(&part(
                    &out.bytes,
                    "Contents/header.xml",
                ));
                let section = crate::test_support::xml::Element::parse(&part(
                    &out.bytes,
                    "Contents/section0.xml",
                ));
                let holder = section.child("hp:p");
                let run =
                    holder.children.iter().find(|r| !r.descendants("hp:tbl").is_empty()).unwrap();
                let c = h
                    .descendants("hh:charPr")
                    .into_iter()
                    .find(|c| c.attr("id") == run.attr("charPrIDRef"))
                    .unwrap();
                assert_eq!(c.attr("height"), Some("2600"));
                assert_eq!(c.child("hh:fontRef").attr("latin"), Some("1"));
                assert_eq!(run.child("hp:tbl").attr("textWrap"), Some("TOP_AND_BOTTOM"));
                assert_eq!(run.child("hp:tbl").child("hp:pos").attr("treatAsChar"), Some("0"));
                let cell = run.descendants("hp:p")[0];
                let cshape = h
                    .descendants("hh:paraPr")
                    .into_iter()
                    .find(|s| s.attr("id") == cell.attr("paraPrIDRef"))
                    .unwrap();
                assert_eq!(
                    cshape
                        .child("hp:switch")
                        .child("hp:case")
                        .child("hh:lineSpacing")
                        .attr("value"),
                    Some(q)
                );
            }
        }
    }
    // 이것을 실패시키는 것: 두 번째 선행 표 거부, 빈 Text를 순서 경계로 취급,
    // Table에서 all_text=false 삭제, 새 사실의 비Text run 존재 요구 제거.
    #[test]
    fn consecutive_tables_before_text() {
        let (mut p, s) = table_paragraph();
        let mut second = p.runs[0].clone();
        if let RunContent::Table(t) = &mut second.content {
            t.rows[0].cells[0].paragraphs[0].runs[0].content = RunContent::Text("SECOND".into());
        }
        if let RunContent::Table(t) = &mut p.runs[0].content {
            t.rows[0].cells[0].paragraphs[0].runs[0].content = RunContent::Text("FIRST".into());
        }
        p.runs.insert(1, Run::text("", CharShapeIndex::new(0)));
        p.runs.insert(2, second);
        let facts = TextFacts::collect(&p, &s);
        assert!(facts.leading_block_tables);
        assert!(!facts.all_text);
        let mut text_only = p.clone();
        text_only.runs = vec![Run::text("END", CharShapeIndex::new(0))];
        assert!(!TextFacts::collect(&text_only, &s).leading_block_tables);
        assert!(TextFacts::collect(&text_only, &s).all_text);
        let out = encode_numbers(&number_document(vec![p]), &s);
        table_wire(&out, &[("87", "BASELINE")]);
        let section =
            crate::test_support::xml::Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        let tables = section.child("hp:p").descendants("hp:tbl");
        assert_eq!(tables.len(), 2);
        assert_eq!(tables[0].descendants("hp:t")[0].text, "FIRST");
        assert_eq!(tables[1].descendants("hp:t")[0].text, "SECOND");
    }
    // 이것을 실패시키는 것: 표 셀 글자를 바깥 text로 연결.
    #[test]
    fn nested_table_before_text() {
        let (mut p, s) = table_paragraph();
        if let RunContent::Table(t) = &mut p.runs[0].content {
            t.rows[0].cells[0].paragraphs[0].runs[0].content = RunContent::Text("×".into());
        }
        assert_eq!(TextFacts::collect(&p, &s).text, "END");
        let outer =
            Paragraph::with_runs(vec![block_table(&p, CharShapeIndex::new(0))], p.para_shape_id);
        let out = encode_numbers(&number_document(vec![outer]), &s);
        table_wire(&out, &[("100", "BASELINE")]);
        let h = crate::test_support::xml::Element::parse(&part(&out.bytes, "Contents/header.xml"));
        let section =
            crate::test_support::xml::Element::parse(&part(&out.bytes, "Contents/section0.xml"));
        let all_ps = section.child("hp:p").descendants("hp:p");
        let ps = &all_ps[1..];
        assert_eq!(ps.len(), 2);
        for (p, q) in ps.iter().zip(["87", "100"]) {
            let shape = h
                .descendants("hh:paraPr")
                .into_iter()
                .find(|s| s.attr("id") == p.attr("paraPrIDRef"))
                .unwrap();
            for branch in ["hp:case", "hp:default"] {
                assert_eq!(
                    shape.child("hp:switch").child(branch).child("hh:lineSpacing").attr("value"),
                    Some(q)
                );
            }
        }
    }
    // 이것을 실패시키는 것: 비공백 요구 제거/!is_empty로 대체, 순서 검사 제거,
    // treat_as_char 또는 wrap 검사 제거, 기타 run을 무시, 번호 입구의 all_text를 새 사실 OR로 완화.
    #[test]
    fn leading_table_exclusions() {
        for case in [
            "whitespace",
            "only",
            "empty",
            "after_text",
            "after_space",
            "inline",
            "wrap",
            "control",
            "image",
            "inline_text",
            "numbered",
        ] {
            let (mut p, mut s) = table_paragraph();
            let table = p.runs[0].clone();
            match case {
                "whitespace" => p.runs[1].content = RunContent::Text(" \n ".into()),
                "only" => {
                    p.runs.pop();
                }
                "empty" => p.runs[1].content = RunContent::Text(String::new()),
                "after_text" | "after_space" => p.runs.insert(
                    0,
                    Run::text(if case == "after_text" { "A" } else { " " }, CharShapeIndex::new(0)),
                ),
                "inline" | "wrap" => {
                    if let RunContent::Table(t) = &mut p.runs[0].content {
                        let mut placement = crate::encoder::table_default_placement();
                        if case == "inline" {
                            placement.treat_as_char = true;
                        } else {
                            placement.text_wrap = hwpforge_core::ObjectTextWrap::Square;
                        }
                        t.placement = Some(placement);
                    }
                }
                "control" => p.runs.insert(
                    1,
                    Run::control(
                        hwpforge_core::Control::footnote(vec![Paragraph::with_runs(
                            vec![Run::text("NOTE", CharShapeIndex::new(0))],
                            p.para_shape_id,
                        )]),
                        CharShapeIndex::new(0),
                    ),
                ),
                "image" => p.runs.insert(
                    1,
                    Run {
                        content: RunContent::Image(hwpforge_core::Image::new(
                            "",
                            HwpUnit::new(100).unwrap(),
                            HwpUnit::new(100).unwrap(),
                            hwpforge_core::ImageFormat::Png,
                        )),
                        char_shape_id: CharShapeIndex::new(0),
                    },
                ),
                "inline_text" => p.runs.insert(
                    1,
                    Run {
                        content: RunContent::InlineText(hwpforge_core::InlineText::default()),
                        char_shape_id: CharShapeIndex::new(0),
                    },
                ),
                "numbered" => {
                    let family = s.iter_fonts().next().unwrap().face_name.clone();
                    (p, s) = latin_number(&family, 1600, 1600, 100., 0);
                    let control = encode_numbers(&number_document(vec![p.clone()]), &s);
                    latin_wire(
                        &control,
                        "87",
                        "BASELINE",
                        ["474", "948"],
                        "1100",
                        ["1470", "109", "0", "330"],
                        1,
                    );
                    p.runs.insert(0, table);
                }
                _ => unreachable!(),
            }
            let facts = TextFacts::collect(&p, &s);
            assert!(!facts.all_text, "{case}");
            assert_eq!(facts.leading_block_tables, case == "numbered", "{case}");
            if matches!(case, "image" | "inline_text") {
                continue;
            }
            let out = encode_numbers(&number_document(vec![p]), &s);
            table_wire(&out, &[("100", "BASELINE")]);
            if case == "numbered" {
                let h = crate::test_support::xml::Element::parse(&part(
                    &out.bytes,
                    "Contents/header.xml",
                ));
                let section = crate::test_support::xml::Element::parse(&part(
                    &out.bytes,
                    "Contents/section0.xml",
                ));
                let holder = section.child("hp:p");
                let end = holder.children.iter().rfind(|r| r.name == "hp:run").unwrap();
                let cp = |id| {
                    h.descendants("hh:charPr").into_iter().find(|c| c.attr("id") == id).unwrap()
                };
                assert_eq!(cp(end.attr("charPrIDRef")).attr("height"), Some("1600"));
                let head = h.descendants("hh:paraHead")[0];
                let marker = cp(head.attr("charPrIDRef"));
                assert_eq!(marker.attr("height"), Some("1600"));
                assert_eq!(marker.child("hh:relSz").attr("latin"), Some("100"));
                assert_eq!(marker.child("hh:offset").attr("latin"), Some("0"));
                assert!(!out
                    .warnings
                    .iter()
                    .any(|w| matches!(w, EncodeWarning::ParagraphEndMarkReplaced { .. })));
            }
        }
    }
    // 이것을 실패시키는 것: 표 문단에서 latin_text 검사 생략, 표 문단의 identity 불일치 무시.
    #[test]
    fn leading_table_keeps_text_contract() {
        for case in ["letter", "symbol", "mixed_size"] {
            let (mut p, mut s) = table_paragraph();
            p.runs[1].content =
                RunContent::Text(if case == "symbol" { "Ref×" } else { "Refé" }.into());
            if case == "mixed_size" {
                s.char_shape_mut(CharShapeIndex::new(1)).unwrap().height =
                    HwpUnit::new(1400).unwrap();
                p.runs.insert(1, Run::text("A", CharShapeIndex::new(1)));
            }
            let out = encode_numbers(&number_document(vec![p]), &s);
            table_wire(&out, &[(if case == "letter" { "87" } else { "100" }, "BASELINE")]);
        }
    }
}
