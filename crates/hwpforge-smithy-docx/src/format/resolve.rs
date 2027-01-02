use super::*;
use hwpforge_blueprint::{
    registry::StyleRegistry,
    style::{ParaShape, PartialCharShape},
    EastAsianAutoSpacing, ListMarkerAlign, ListMarkerLayout, ListTextStart,
};
use hwpforge_core::{paragraph::Paragraph, ParagraphListRef, RunContent};
use hwpforge_foundation::{
    Alignment, CharShapeIndex, Color, FontId, FontIndex, HwpUnit, LineSpacingType, ParaShapeIndex,
    StrikeoutShape, StyleRef, UnderlineType, VerticalPosition,
};
use std::{
    collections::{hash_map::RandomState, HashMap, HashSet},
    hash::BuildHasher,
    ops::Bound,
};

#[path = "lists/pending.rs"]
mod pending;
use super::font_selection::{Family, SelectedRange, WordFontPattern};
use pending::{MarkerDiagnostic, MarkerGroup, MarkerHeight, MarkerShape, PendingNumber};

struct Selection {
    rows: Vec<SelectedRange>,
    table: usize,
}

mod marker_messages {
    pub(super) const INDENT: &str = "List indent cannot be projected to a nonnegative marker slot";
    pub(super) const ZERO_SLOT: &str = "Zero marker slot retains the existing list layout";
    pub(super) const TAB: &str =
        "Number tab at or before the anchor cannot select the first-line target";
    pub(super) const LINE_HEIGHT: &str =
        "Marker font or size changes can affect line height; body line height retained";
    pub(super) const LINE_HEIGHT_BEFORE: &str =
        "First-line height difference approximated with paragraph space before";
    pub(super) const DEFAULT_TAB: &str = concat!(
        "Default tab selected from marker alignment and measured width ratios where ",
        "needed; ratios are reused across fonts and styles. The tab grid assumes the ",
        "local text-area left edge; cells, columns and zero-hanging center alignment ",
        "are unmeasured.",
    );
    pub(super) const TAB_BOUNDARY: &str = concat!(
        "Estimated marker end is less than 1 pt before the selected tab; width ",
        "approximation may select an adjacent tab.",
    );
    pub(super) const SPACE_WIDTH: &str =
        "Space advance approximated by measured ratio of marker size";
    pub(super) const OVERFLOW: &str =
        "Nominal marker width exceeds the fixed slot; overlap is possible";
    pub(super) const UNCERTAIN_OVERFLOW: &str =
        "Marker width is uncertain in the fixed slot; overlap is possible";
    pub(super) const SHARED_OVERFLOW: &str =
        "Estimated marker end exceeds the shared first-use slot; overlap is possible";
}

#[derive(Clone, Default, PartialEq, Eq, Hash)]
struct RunInput {
    delta: Delta,
    style: Option<StyleKey>,
}
#[derive(Clone)]
struct CharResult {
    id: CharShapeIndex,
    font: FontIndex,
    missing: u8,
    collapsed: bool,
    reference_missing: bool,
    line_fonts: [Option<FontKey>; 2],
    size: i32,
    selection: Rc<Selection>,
}

type ParagraphInput<'a> =
    (&'a mut Paragraph, &'a [bool], Option<usize>, &'a [usize], &'a [(usize, usize)]);

type LogicalMetrics = (f64, f64, bool, i32);

#[derive(Default)]
struct CellLines {
    metrics: Vec<LogicalMetrics>,
    height: i32,
}

#[derive(Default)]
struct LogicalLine {
    height: line_height::Height,
    image_height: i32,
    east: bool,
    has_scalar: bool,
    has_text: bool,
    uncertain: bool,
    supplier: Option<CharResult>,
    silent: bool,
}
impl LogicalLine {
    fn finish(
        &mut self,
        para: &ParaDelta,
        output: Option<&mut CellLines>,
        part: &str,
    ) -> Result<bool> {
        let mixed = self.height.mixed(self.east);
        if let Some(output) = output {
            let (a, d, known) = self.height.components(self.east);
            let height = self.height.word_line(para, self.east)?;
            let height = if line_height::exact_line_height(para).is_some() {
                height
            } else {
                height.max(self.image_height)
            };
            let total = output
                .height
                .checked_add(height)
                .filter(|h| *h <= HwpUnit::MAX_VALUE)
                .ok_or_else(|| DocxError::invalid(part, "p", "cell line height overflow"))?;
            output.metrics.push((a, d, known, height));
            output.height = total;
        }
        *self = Self { silent: self.silent, ..Self::default() };
        Ok(mixed)
    }
}

pub(crate) struct Resolver {
    pub(crate) definitions: Definitions,
    pub(crate) registry: StyleRegistry,
    // Immutable for this resolver, so every character cache shares this setting.
    balance_space_width: bool,
    inherited: HashMap<StyleKey, (Delta, usize)>,
    inherited_tables: HashMap<StyleKey, table::TableProperties>,
    named: HashMap<StyleKey, StyleRef>,
    default_paragraph: Option<StyleKey>,
    default_table: Option<StyleKey>,
    pub(crate) table_style: Option<StyleKey>,
    pub(crate) ancillary: bool,
    pub(crate) ancillary_number_location: Option<String>,
    deltas: HashMap<RunInput, usize>,
    inputs: Vec<RunInput>,
    contexts: HashMap<(Delta, CharDelta), usize>,
    combinations: HashMap<(usize, usize), CharResult>,
    chars: HashMap<u64, Vec<(CharKey, CharShapeIndex)>>,
    selections: HashMap<WordFontPattern, Rc<Selection>>,
    range_tables: HashMap<Vec<SelectedRange>, usize>,
    marks: HashMap<(usize, usize), CharResult>,
    fallback_font: FontKey,
    unknown_metrics: HashSet<FontKey>,
    paras: HashMap<u64, Vec<ParaShapeIndex>>,
    #[cfg(test)]
    para_comparisons: std::cell::Cell<usize>,
    fonts: HashMap<FontKey, FontIndex>,
    hasher: RandomState,
    owned_font_bytes: usize,
    lists: lists::Lists,
    pending_numbers: Vec<PendingNumber>,
    pending_shapes: Vec<(Delta, Option<usize>)>,
    pending_table_heights: HashMap<usize, crate::body::PendingHeight>,
    warning_serial: usize,
    field_warnings: Vec<((usize, usize), DocxWarning)>,
    // Automatic table widths of the styles, then of each table in reading order.
    width_declarations: Vec<Rc<table::WidthDiagnostic>>,
    pub(crate) default_tab_stop: i32,
    // Each marker loss below has a fixed kind, action and reason.
    marker_warnings: HashSet<(lists::ListRef, &'static str)>,
    // Mirror the shared head's first candidate, including an unspecified request.
    // This follows the first-use contract documented on Blueprint
    // `ListMarkerLayout`; it is diagnostic only and is checked for zero-hanging
    // default-tab items, so other items sharing the head are not re-checked.
    first_marker_layouts: HashMap<lists::ListRef, Option<ListMarkerLayout>>,
    #[cfg(test)]
    combinations_built: usize,
    #[cfg(test)]
    char_shape_calls: usize,
    #[cfg(test)]
    copied_font_bytes: usize,
}
type CharKey =
    ([FontKey; 3], i32, [bool; 3], u32, bool, Option<u32>, u8, usize, (i32, Option<i32>, bool));

impl Resolver {
    pub(crate) fn exact_line_height(base: &Delta) -> Option<i64> {
        line_height::exact_line_height(&base.para)
    }

    pub(crate) fn new(
        mut definitions: Definitions,
        balance_space_width: bool,
        warnings: &mut Vec<DocxWarning>,
    ) -> Result<Self> {
        let fallback_font = definitions.fonts.fallback()?;
        definitions.warn_numbering_links(warnings)?;
        let lists = lists::Lists::new(&definitions)?;
        let width_declarations = std::mem::take(&mut definitions.width_declarations);
        let mut r = Self {
            definitions,
            registry: StyleRegistry::with_fonts(vec![]),
            balance_space_width,
            inherited: HashMap::new(),
            inherited_tables: HashMap::new(),
            named: HashMap::new(),
            default_paragraph: None,
            default_table: None,
            table_style: None,
            ancillary: false,
            ancillary_number_location: None,
            deltas: HashMap::new(),
            inputs: vec![],
            contexts: HashMap::new(),
            combinations: HashMap::new(),
            chars: HashMap::new(),
            selections: HashMap::new(),
            range_tables: HashMap::from([(vec![], 0)]),
            marks: HashMap::new(),
            fallback_font,
            unknown_metrics: HashSet::new(),
            paras: HashMap::new(),
            #[cfg(test)]
            para_comparisons: Default::default(),
            fonts: HashMap::new(),
            hasher: RandomState::new(),
            owned_font_bytes: 0,
            lists,
            pending_numbers: vec![],
            pending_shapes: vec![],
            pending_table_heights: HashMap::new(),
            // Serial 0 belongs to the style declarations read before the body.
            warning_serial: 1,
            field_warnings: Vec::new(),
            width_declarations,
            default_tab_stop: 3600,
            marker_warnings: HashSet::new(),
            first_marker_layouts: HashMap::new(),
            #[cfg(test)]
            combinations_built: 0,
            #[cfg(test)]
            char_shape_calls: 0,
            #[cfg(test)]
            copied_font_bytes: 0,
        };
        let ids = r.definitions.ordered_styles();
        for id in &ids {
            r.inherit(*id, &mut Vec::new(), warnings)?;
        }
        for id in ids {
            let Some(s) = r.definitions.style(id) else { continue };
            if s.kind == StyleKind::Table && s.default {
                r.default_table = Some(id);
            }
            if s.kind != StyleKind::Paragraph {
                continue;
            }
            if s.default {
                r.default_paragraph = Some(id);
            }
            let (part, at, name) = (s.part.clone(), s.at.clone(), s.name.clone());
            let effective = r.context(None, Some(id), &Delta::default(), &part, warnings)?;
            let c =
                r.character(&effective, &Delta::default(), &RunInput::default(), &part, warnings)?;
            let p = r.para_shape(&effective)?;
            format_warnings(
                c.missing | para_missing(&effective.para),
                c.collapsed,
                &part,
                &at,
                warnings,
            )?;
            let font = c.font;
            let key = format!("import_p_{:06}", r.named.len());
            let reference = r
                .registry
                .register_style(key, c.id, p, font)
                .map_err(|e| DocxError::invalid(&part, &at, quote(e)))?;
            if let Some(name) = name {
                r.registry
                    .set_style_display_name(reference, name)
                    .map_err(|e| DocxError::invalid(&part, &at, quote(e)))?;
            }
            r.named.insert(id, reference);
        }
        Ok(r)
    }
    fn inherit(
        &mut self,
        id: StyleKey,
        path: &mut Vec<StyleKey>,
        warnings: &mut Vec<DocxWarning>,
    ) -> Result<(Delta, usize)> {
        let s = self
            .definitions
            .style(id)
            .ok_or_else(|| DocxError::invalid("#format", "style", "missing admitted style"))?;
        if let Some((d, height)) = self.inherited.get(&id) {
            limit(&s.part, &s.at, "style inheritance depth", path.len() + height, MAX_INHERITANCE)?;
            return Ok((d.clone(), *height));
        }
        limit(&s.part, &s.at, "style inheritance depth", path.len() + 1, MAX_INHERITANCE)?;
        let s = s.clone();
        path.push(id);
        let mut result = Delta::default();
        let mut table = table::TableProperties::default();
        let mut height = 1;
        if let Some(parent) = s.parent {
            let valid = self.definitions.style(parent).is_some_and(|p| p.kind == s.kind);
            if valid && !path.contains(&parent) {
                let (base, h) = self.inherit(parent, path, warnings)?;
                result = base;
                table = self.inherited_tables[&parent].clone();
                height = h + 1;
            } else {
                table.space_uncertainty.omit_format();
                warn(
                    warnings,
                    &s.part,
                    &s.at,
                    Kind::StyleReferenceLost,
                    "style_parent",
                    "ignore_link",
                    "Missing, incompatible or cyclic basedOn connection ignored",
                )?;
            }
        }
        apply(&mut result, &s.delta, false, &s.part, &s.at, warnings)?;
        path.pop();
        table.overlay(&s.table);
        self.inherited_tables.insert(id, table);
        self.inherited.insert(id, (result.clone(), height));
        Ok((result, height))
    }
    pub(crate) fn property(
        &mut self,
        d: &mut Delta,
        e: &Element,
        character: bool,
        part: &str,
        at: &str,
        w: &mut Vec<DocxWarning>,
    ) -> Result<PropertyState> {
        read_property(
            d,
            e,
            character,
            &self.definitions.theme,
            &mut self.definitions.fonts,
            part,
            at,
            w,
        )
    }
    pub(crate) fn run_input(
        &mut self,
        delta: Delta,
        style: Option<StyleKey>,
    ) -> Result<CharShapeIndex> {
        let input = RunInput { delta, style };
        if let Some(id) = self.deltas.get(&input) {
            return Ok(CharShapeIndex::new(*id));
        }
        limit("#format", "direct", "direct formatting deltas", self.inputs.len() + 1, MAX_SHAPES)?;
        let id = self.inputs.len();
        self.inputs.push(input.clone());
        self.deltas.insert(input, id);
        Ok(CharShapeIndex::new(id))
    }
    fn style(
        &self,
        id: Option<StyleKey>,
        kind: StyleKind,
        part: &str,
        w: &mut Vec<DocxWarning>,
    ) -> Result<Option<Delta>> {
        let Some(id) = id else { return Ok(None) };
        if self.definitions.style(id).is_some_and(|s| s.kind == kind) {
            Ok(Some(self.inherited[&id].0.clone()))
        } else {
            warn(
                w,
                part,
                "style",
                Kind::StyleReferenceLost,
                "style_reference",
                "ignore_link",
                "Missing or incompatible style",
            )?;
            Ok(None)
        }
    }
    pub(crate) fn empty_properties() -> Delta {
        Delta {
            para: ParaDelta {
                num_id: Some(0),
                // Turning numbering off also clears an inherited unreadable reference.
                lost_num_id: Some(false),
                outline: Some(9),
                before: Some(0),
                after: Some(0),
                first: Some(0),
                left: Some(0),
                right: Some(0),
                page_break: Some(false),
                keep_next: Some(false),
                keep_lines: Some(false),
                contextual: Some(false),
                ..ParaDelta::default()
            },
            ..Delta::default()
        }
    }
    pub(crate) fn table_properties(
        &self,
        id: Option<StyleKey>,
        part: &str,
        w: &mut Vec<DocxWarning>,
    ) -> Result<(Option<StyleKey>, table::TableProperties)> {
        let key = id.or(self.default_table);
        let valid = self.style(key, StyleKind::Table, part, w)?.is_some();
        let selected = key;
        let key = if valid { key } else { self.default_table };
        let mut properties =
            key.and_then(|k| self.inherited_tables.get(&k)).cloned().unwrap_or_default();
        if selected.is_some() && !valid {
            properties.space_uncertainty.omit_format();
        }
        Ok((key, properties))
    }
    fn context(
        &self,
        table: Option<StyleKey>,
        style: Option<StyleKey>,
        direct: &Delta,
        part: &str,
        w: &mut Vec<DocxWarning>,
    ) -> Result<Delta> {
        let mut result = self.definitions.defaults.clone();
        if let Some(d) = self.style(table, StyleKind::Table, part, w)? {
            apply(&mut result, &d, true, part, "style", w)?;
        }
        let paragraph = self.style(style, StyleKind::Paragraph, part, w)?;
        let mut selection = result.clone();
        if let Some(d) = &paragraph {
            selection.overlay(d, false);
        }
        selection.overlay(direct, false);
        let mut number_indent = ParaDelta::default();
        if let Some(num) = selection.para.num_id.filter(|id| *id != 0) {
            let level = self.definitions.effective_level(num, selection.para.level.unwrap_or(0));
            let number = self.definitions.numbers.get(&num);
            let base = number
                .and_then(|n| n.abstract_id)
                .and_then(|id| self.definitions.numbering_base(id))
                .map(|(_, levels)| levels)
                .and_then(|levels| levels.get(&level));
            let over = number.and_then(|n| n.levels.get(&level));
            // A replacement level drops the base level's paragraph properties in Word.
            if let Some(d) = lists::select_level(base, over) {
                apply(&mut result, &d.delta, true, part, "numPr", w)?;
                number_indent.overlay_indents(&d.delta.para);
            }
        }
        if let Some(d) = paragraph {
            apply(&mut result, &d, true, part, "style", w)?;
        }
        // Word places directly numbered paragraphs using the numbering level's
        // indents ahead of paragraph-style indents: left/hanging 440/440 and
        // 880/440 twips yield marker anchors 0 and 440, even with style left 720.
        // With a 72 pt page margin, measured marker/text positions are 72/94
        // and 94/116 pt. Only w:ind fields are reapplied; firstLine/hanging
        // share `first`.
        // Direct pPr remains last. Style-inherited numPr is unmeasured and keeps
        // the existing numbering-before-paragraph-style order.
        // Unmeasured: direct ilvl with a style numId inherits; matching style/direct numId is direct.
        if direct.para.num_id.is_some() {
            result.para.overlay_indents(&number_indent);
        }
        apply(&mut result, direct, false, part, "pPr", w)?;
        Ok(result)
    }
    pub(crate) fn finish(
        &mut self,
        paragraph: ParagraphInput<'_>,
        style: Option<StyleKey>,
        direct: &Delta,
        mark: Option<(&Delta, Option<StyleKey>)>,
        part: &str,
        w: &mut Vec<DocxWarning>,
    ) -> Result<(Delta, i32, Option<usize>)> {
        let (p, diagnose, measure_end, fragment_boundaries, omitted_positions) = paragraph;
        let measure_lines = measure_end.is_some();
        for &(run, offset) in omitted_positions {
            let valid = p.runs.get(run).is_some_and(|run| {
                run.content.as_text().map_or(offset == 0, |text| text.is_char_boundary(offset))
            });
            if !valid {
                return Err(DocxError::invalid(part, "p", "invalid omitted content position"));
            }
        }
        let mut omitted = omitted_positions.to_vec();
        omitted.sort_unstable();
        omitted.dedup();
        let mut omitted = omitted.into_iter().peekable();
        let mut fragments = fragment_boundaries.iter().copied().peekable();
        let style = style.or(self.default_paragraph);
        let mut base = self.context(self.table_style, style, direct, part, w)?;
        p.style_ref = style.as_ref().and_then(|s| self.named.get(s)).copied();

        p.page_break = base.para.page_break.unwrap_or(false);
        format_warnings(para_missing(&base.para), false, part, "pPr", w)?;
        // character() reapplies direct character values after the style toggle.
        let context_key = (base.clone(), direct.char.clone());
        let next = self.contexts.len();
        let context = if let Some(&id) = self.contexts.get(&context_key) {
            id
        } else {
            limit(part, "pPr", "format contexts", next + 1, MAX_SHAPES)?;
            self.contexts.insert(context_key, next);
            next
        };
        let exact = Self::exact_line_height(&base).is_some();
        let diagnose_minimum = base.para.line.is_some() && base.para.line_rule == Some(2);
        let diagnose_height = diagnose_minimum || measure_lines;
        let measure_height = diagnose_height
            || (base.para.num_id.is_some_and(|id| id != 0)
                && (base.para.line.is_none()
                    || (base.para.line_rule.unwrap_or(0) == 0 && base.para.line.unwrap() >= 240)));
        let mut line = LogicalLine { silent: !diagnose_height, ..LogicalLine::default() };
        let mut measured = measure_lines.then(CellLines::default);
        let mut record = measure_lines;
        let mut mixed = false;
        for (index, run) in p.runs.iter_mut().enumerate() {
            let diagnose = diagnose.get(index).copied().unwrap_or(true);
            let input_id = run.char_shape_id.get();
            let key = (context, input_id);
            let result = if let Some(c) = self.combinations.get(&key) {
                if diagnose {
                    reference_warning(c, part, w)?;
                }
                c.clone()
            } else {
                limit(part, "rPr", "format combinations", self.combinations.len() + 1, MAX_SHAPES)?;
                #[cfg(test)]
                {
                    self.combinations_built += 1;
                }
                let input = self.inputs[input_id].clone();
                let result = self.character(&base, direct, &input, part, w)?;
                self.combinations.insert(key, result.clone());
                result
            };
            run.char_shape_id = result.id;
            if measure_height {
                line.supplier = Some(result.clone());
                if let RunContent::Image(image) = &run.content {
                    line.image_height = line.image_height.max(image.height.as_i32());
                }
                if run.content.as_text().is_none() {
                    line.uncertain = true;
                    line.has_text = false;
                }
                let text = run.content.as_text().unwrap_or("");
                for (offset, c) in text.char_indices() {
                    if omitted.peek() == Some(&(index, offset)) {
                        line.uncertain = true;
                        omitted.next();
                    }
                    if c == '\n' {
                        if !exact && !line.has_scalar {
                            self.add_line_supplier(&mut line, &result, part, w)?;
                        }
                        mixed |= line.finish(
                            &base.para,
                            if record { measured.as_mut() } else { None },
                            part,
                        )?;
                        line.supplier = Some(result.clone());
                    } else {
                        line.has_scalar = true;
                        if c == '\r' {
                            line.has_text = false;
                        } else if !c.is_whitespace() && !c.is_control() {
                            line.has_text = true;
                        }
                        let east = line_height::east_asian(c);
                        line.east |= east;
                        if !exact {
                            self.add_scalar_height(&mut line, &result, c, east, part, w)?;
                        }
                    }
                }
                if omitted.peek() == Some(&(index, text.len())) {
                    line.uncertain = true;
                    omitted.next();
                }
                if fragments.peek() == Some(&(index + 1)) {
                    fragments.next();
                    if !exact && !line.has_text {
                        self.add_line_supplier(&mut line, &result, part, w)?;
                    }
                    mixed |= line.finish(
                        &base.para,
                        if record { measured.as_mut() } else { None },
                        part,
                    )?;
                    record = false;
                }
            }
            if diagnose {
                format_warnings(result.missing, result.collapsed, part, "rPr", w)?;
            }
        }
        // Without pPr/rPr the final effective run already supplies the mark's
        // height. Do not invent a separate default-font mark above that run.
        let mut end_supplier = None;
        if let Some((mark, style)) = mark {
            let delta = self.run_input(mark.clone(), style)?.get();
            let key = (context, delta);
            let result = if let Some(result) = self.marks.get(&key) {
                reference_warning(result, part, w)?;
                result.clone()
            } else {
                limit(
                    part,
                    "rPr",
                    "paragraph mark combinations",
                    self.marks.len() + 1,
                    MAX_SHAPES,
                )?;
                let input = self.inputs[delta].clone();
                let result = self.character(&base, direct, &input, part, w)?;
                self.marks.insert(key, result.clone());
                result
            };
            p.end_char_shape = Some(result.id);
            if let Some(last) = p
                .runs
                .iter()
                .rev()
                .find(|run| run.content.as_text().is_some_and(|text| !text.is_empty()))
            {
                let text = &self.registry.char_shapes[last.char_shape_id.get()];
                let mark = &self.registry.char_shapes[result.id.get()];
                if (
                    &text.font,
                    &text.font_latin,
                    &text.font_east_asian,
                    text.size,
                    text.bold,
                    text.italic,
                ) != (
                    &mark.font,
                    &mark.font_latin,
                    &mark.font_east_asian,
                    mark.size,
                    mark.bold,
                    mark.italic,
                ) {
                    warn(w, part, "pPr/rPr", Kind::ValueApproximated, "paragraph_mark_line_height", "preserve_end_mark",
                        "Paragraph text and end mark use different effective fonts, size, or face; the source end-mark formatting is preserved in Core.")?;
                }
            }
            format_warnings(result.missing, result.collapsed, part, "rPr", w)?;
            end_supplier = Some(result);
        }
        if measure_height {
            if !exact && !line.has_text {
                if let Some(supplier) = end_supplier.or_else(|| line.supplier.clone()) {
                    self.add_line_supplier(&mut line, &supplier, part, w)?;
                }
            }
            mixed |=
                line.finish(&base.para, if record { measured.as_mut() } else { None }, part)?;
        }
        if !exact && diagnose_height && mixed {
            warn(w, part, "pPr", Kind::ValueApproximated, "mixed_font_line_height",
                "approximate", "Logical-line ascent/descent maxima approximate mixed fonts or sizes without width-dependent line breaking")?;
        }
        let mut number = None;
        if self.ancillary {
            if let Some(location) = self.ancillary_number_location.as_deref() {
                if base.para.num_id.is_some_and(|id| id != 0) {
                    warn(
                        w,
                        part,
                        location,
                        Kind::ListNumberingLost,
                        "header_footer_numbering",
                        "omit",
                        "Header/footer list marker omitted; paragraph formatting retained",
                    )?;
                }
            }
        } else {
            let observed =
                self.lists.observe(&self.definitions, &mut self.registry, &base.para, part, w)?;
            match observed {
                Some(lists::ObservedList::Ready(list)) => base.para.projected_list = Some(list),
                Some(lists::ObservedList::Number(request)) => {
                    number = Some(self.pending_numbers.len());
                    let position = self.warning_position(w);
                    self.pending_numbers.push(PendingNumber::new(request, position));
                }
                None => {}
            }
            base.para.projected_marker =
                self.marker_layout(&mut base, direct, mark, number, part, w)?;
        }
        let minimum_height = if let Some(lines) = measured {
            lines
                .height
                .checked_add(base.para.projected_marker_before)
                .filter(|h| *h <= HwpUnit::MAX_VALUE)
                .ok_or_else(|| DocxError::invalid(part, "p", "cell line height overflow"))?
        } else {
            0
        };
        Ok((base, minimum_height, number))
    }
    fn marker_layout(
        &mut self,
        base: &mut Delta,
        direct: &Delta,
        mark: Option<(&Delta, Option<StyleKey>)>,
        number: Option<usize>,
        part: &str,
        w: &mut Vec<DocxWarning>,
    ) -> Result<Option<ListMarkerLayout>> {
        let group = if let Some(id) = number {
            MarkerGroup::Pending(id, self.pending_numbers[id].level())
        } else {
            match base.para.projected_list {
                Some(lists::ListRef::Number(id, level)) => {
                    MarkerGroup::Ready(lists::ListRef::Number(id, level))
                }
                // A bullet owns its marker across all paragraph nesting levels.
                Some(lists::ListRef::Bullet(id, _)) => {
                    MarkerGroup::Ready(lists::ListRef::Bullet(id, 0))
                }
                _ => return Ok(None),
            }
        };
        let source = self
            .definitions
            .marker_level(&base.para)
            .expect("resolved marker has its source level");
        let number_format = source.own_format();
        let number_text = source.compiled_text();
        let align = source.align.unwrap_or(ListMarkerAlign::Left);
        let suffix = source.suffix.unwrap_or_default();
        let mut marker_char = source.marker_char.clone();
        // Symbol-font input selects the Unicode glyph; the output uses ordinary paragraph fonts.
        if source.mapped_bullet() {
            marker_char.fonts = [None; 4];
            marker_char.bindings = [None; 4];
        }
        let left = base.para.left.unwrap_or(0);
        let first = base.para.first.unwrap_or(0);
        // A nonpositive first line and A < tab < left keep the target at or after A.
        // Positive first-line indents retain their independent source lengths;
        // their unused sum need not fit a marker coordinate.
        let anchor = if first > 0 { left } else { marker_anchor(left, first)? };
        // An empty interval has no stop; `range` rejects one whose bounds meet or cross.
        let target = (anchor < left)
            .then(|| source.tabs.range((Bound::Excluded(anchor), Bound::Excluded(left))).next())
            .flatten()
            .copied()
            .unwrap_or(left);
        let number_tabs = !source.tabs.is_empty();
        let tab_before_target = source.tabs.range(..=anchor).next().is_some();
        let default_tab = first == 0 && suffix == lists::Suffix::Tab && !number_tabs;
        let ratio = if default_tab {
            match group {
                MarkerGroup::Ready(lists::ListRef::Bullet(..))
                    if source.measured_symbol_bullet(&self.definitions.fonts) =>
                {
                    Some(508)
                }
                MarkerGroup::Ready(lists::ListRef::Number(_, index))
                | MarkerGroup::Pending(_, index) => self
                    .lists
                    .current(&self.definitions, &base.para)
                    .map(|n| {
                        measured_template_ratio(&number_text, index, |reference| {
                            (reference == index
                                && matches!(
                                    number_format,
                                    lists::Format::Number(
                                        hwpforge_foundation::NumberFormatType::Digit
                                    )
                                ))
                            .then_some(n)
                        })
                    })
                    .transpose()?
                    .flatten(),
                _ => None,
            }
        } else {
            None
        };
        let mut effective = base.clone();
        if let Some((delta, style)) = mark {
            if let Some(d) = self.style(style, StyleKind::Character, part, w)? {
                effective.overlay(&d, true);
            }
            effective.overlay(direct, false);
            effective.overlay(delta, false);
        }
        let supported =
            first <= 0 && !(suffix == lists::Suffix::Tab && target == anchor && ratio.is_none());
        let (body_key, _, _) = self.char_key(&effective);
        let body_fonts = effective.char.line_fonts();
        if supported {
            self.char_shape(&effective, part, w)?;
        }
        effective.overlay(&Delta { char: marker_char, ..Default::default() }, false);
        let (marker_key, _, collapsed) = self.char_key(&effective);
        let marker_fonts = effective.char.line_fonts();
        // Unsupported horizontal layouts still contribute to height and diagnostics,
        // but have no output character-shape reference.
        let marker = if supported { Some(self.char_shape(&effective, part, w)?) } else { None };
        if collapsed {
            self.emit_marker(group, MarkerDiagnostic::Script, part, w)?;
        }
        let mut body_height = line_height::Height::default();
        if base.para.line.is_none() || base.para.line_rule != Some(1) {
            self.add_font_height(&mut body_height, body_key.1, body_fonts, false, part, w)?;
        }
        let mut composite_height = body_height.clone();
        if base.para.line.is_none() || base.para.line_rule != Some(1) {
            self.add_font_height(
                &mut composite_height,
                marker_key.1,
                marker_fonts,
                false,
                part,
                w,
            )?;
        }
        let diagnostic = marker_key.1 > body_key.1
            || marker_key.0[0] != body_key.0[0]
            || marker_key.0[1] != body_key.0[1];
        let candidate = number.is_some()
            && (base.para.line.is_none()
                || (base.para.line_rule.unwrap_or(0) == 0 && base.para.line.unwrap() >= 240))
            && pending::measured_face(self.definitions.fonts.name(body_key.0[1]))
            && pending::measured_face(self.definitions.fonts.name(marker_key.0[1]));
        if candidate {
            // Keep the canonical marker shape privately when its horizontal layout cannot
            // be emitted; registering it would add an unused output character definition.
            let marker_shape = if let Some(ref marker) = marker {
                MarkerShape::Registered(marker.id)
            } else {
                let mut shape = PartialCharShape::default();
                shape.font = Some(self.definitions.fonts.name(marker_key.0[1]).to_owned());
                shape.size = Some(unit(marker_key.1)?);
                MarkerShape::Unregistered(Box::new(
                    shape
                        .resolve("import")
                        .map_err(|e| DocxError::invalid("#format", "char", quote(e)))?,
                ))
            };
            // No share is computed until fragment restoration and definition assignment finish.
            self.pending_numbers[number.unwrap()].height = Some(MarkerHeight {
                body: body_height,
                composite: composite_height,
                marker: marker_shape,
                diagnostic,
            });
            self.emit_marker(group, MarkerDiagnostic::LineHeight { before: false }, part, w)?;
        } else {
            let before = composite_height.marker_before(&body_height, &base.para)?;
            base.para.projected_marker_before = before;
            if before > 0 || diagnostic {
                self.emit_marker(
                    group,
                    MarkerDiagnostic::LineHeight { before: before > 0 },
                    part,
                    w,
                )?;
            }
        }
        if first > 0 {
            self.emit_marker(group, MarkerDiagnostic::Indent, part, w)?;
            self.note_marker_layout(group, None);
            return Ok(None);
        }
        if suffix == lists::Suffix::Tab && target == anchor && ratio.is_none() {
            self.emit_marker(group, MarkerDiagnostic::ZeroSlot, part, w)?;
            self.note_marker_layout(group, None);
            return Ok(None);
        }
        let marker = marker.expect("supported marker layout has an output character shape");
        if tab_before_target {
            self.emit_marker(group, MarkerDiagnostic::Tab, part, w)?;
        }
        let selected = if let Some(ratio) = ratio {
            let width = measured_marker_width(marker.size, ratio)?;
            self.shared_marker_overflow(group, width, part, w)?;
            let (gap, boundary) = default_tab_gap(anchor, width, self.default_tab_stop, align)?;
            self.emit_marker(group, MarkerDiagnostic::DefaultTab, part, w)?;
            if boundary {
                self.emit_marker(group, MarkerDiagnostic::TabBoundary, part, w)?;
            }
            Some(ListTextStart::FromAnchor(unit(gap)?))
        } else {
            None
        };
        let mut text_start = if let Some(selected) = selected {
            selected
        } else {
            match suffix {
                lists::Suffix::Space => {
                    self.emit_marker(group, MarkerDiagnostic::SpaceWidth, part, w)?;
                    let distance = i64::from(marker.size)
                        .checked_mul(306)
                        .and_then(|n| n.checked_add(550))
                        .ok_or_else(|| DocxError::invalid(part, "suff", "space width overflow"))?
                        / 1100;
                    ListTextStart::AfterMarker(unit(
                        i32::try_from(distance).map_err(|_| {
                            DocxError::invalid(part, "suff", "space width overflow")
                        })?,
                    )?)
                }
                lists::Suffix::Nothing => ListTextStart::AfterMarker(HwpUnit::ZERO),
                lists::Suffix::Tab => ListTextStart::FromAnchor(unit(
                    i32::try_from(
                        i64::from(target)
                            .checked_sub(i64::from(anchor))
                            .ok_or_else(|| DocxError::invalid(part, "ind", "slot overflow"))?,
                    )
                    .map_err(|_| DocxError::invalid(part, "ind", "slot overflow"))?,
                )?),
            }
        };
        let decimal = self.measured_decimal_style(&effective, collapsed);
        let widths = if let MarkerGroup::Ready(lists::ListRef::Number(_, index))
        | MarkerGroup::Pending(_, index) = group
        {
            Some(decimal_template_widths(
                &number_text,
                index,
                decimal.unwrap_or(line_height::CALIBRATED_DECIMAL),
                |reference| {
                    self.lists
                        .current_reference(&self.definitions, &base.para, reference)
                        .filter(|(format, _)| {
                            *format == hwpforge_foundation::NumberFormatType::Digit
                        })
                        .map(|(_, value)| value)
                },
            )?)
        } else {
            None
        };
        let mut handled_hanging = false;
        let mut uncertain = false;
        // 이것을 실패시키는 것: 측정 판정을 정렬·접미·명시 번호 탭 조건 밖에 적용.
        // FromAnchor is the Tab suffix here; hanging without numbering tabs has a positive slot.
        if let ListTextStart::FromAnchor(g) = text_start {
            if first < 0 && align == ListMarkerAlign::Left && !number_tabs {
                if let Some(widths) = &widths {
                    if let Some((profile, ratio)) = decimal.zip(widths.ratio) {
                        let decision = hanging_tab_decision(
                            anchor,
                            g.as_i32(),
                            marker.size,
                            Some(ratio),
                            self.default_tab_stop,
                            profile.denominator,
                        )?;
                        // Ordinary widths are lower bounds for bold markers. A fitting
                        // lower bound still needs the nominal upper-bound check below.
                        handled_hanging = !(effective.char.toggles[0].unwrap_or(false)
                            && decision == MeasuredTabDecision::Keep);
                        if handled_hanging {
                            match decision {
                                MeasuredTabDecision::Keep => {}
                                MeasuredTabDecision::Advance(gap) => {
                                    text_start = ListTextStart::FromAnchor(unit(gap)?)
                                }
                                MeasuredTabDecision::Uncertain => uncertain = true,
                            }
                        }
                    }
                }
            }
        }
        // Diagnose every fixed slot independently of eligibility for measured tab selection.
        // 이것을 실패시키는 것: 정렬·명시 번호 탭 때문에 비십진 복합의 미확인 경고 누락.
        if let ListTextStart::FromAnchor(g) = text_start {
            uncertain |=
                widths.as_ref().is_some_and(|widths| widths.count.is_none() && widths.compound);
            // The diagnostic carries the choice; its wording is selected only when emitted.
            // 이것을 실패시키는 것: 불확실 여부를 늘 false 로 두거나 명목 폭 초과를 불확실로 표시.
            let mut overflow = uncertain.then_some(MarkerDiagnostic::Overflow { uncertain: true });
            // Reuse source counter digits only when measured selection has not settled the slot.
            // 이것을 실패시키는 것: 이미 판정한 번호를 명목 폭 검사에서 다시 경고.
            if !handled_hanging && selected.is_none() {
                if let Some(count) = widths.and_then(|widths| widths.count) {
                    let width = count
                        .checked_mul(u64::try_from(marker.size).map_err(|_| {
                            DocxError::invalid(part, "numPr", "negative marker size")
                        })?)
                        .ok_or_else(|| {
                            DocxError::invalid(part, "numPr", "nominal marker width overflow")
                        })?;
                    let slot = i64::from(g.as_i32())
                        .checked_mul(if align == ListMarkerAlign::Center { 2 } else { 1 })
                        .ok_or_else(|| DocxError::invalid(part, "numPr", "slot overflow"))?;
                    if width
                        > u64::try_from(slot)
                            .map_err(|_| DocxError::invalid(part, "numPr", "negative slot"))?
                            .checked_mul(2)
                            .ok_or_else(|| DocxError::invalid(part, "numPr", "slot overflow"))?
                    {
                        overflow = Some(MarkerDiagnostic::Overflow { uncertain: false });
                    }
                }
            }
            if let Some(diagnostic) = overflow {
                self.emit_marker(group, diagnostic, part, w)?;
            }
        }
        let mut layout = ListMarkerLayout::new(align, text_start)
            .map_err(|e| DocxError::invalid(part, "numPr", quote(e)))?;
        layout.char_shape = Some(marker.id);
        self.note_marker_layout(group, Some(layout));
        Ok(Some(layout))
    }
    // Bold uses the ordinary width as a lower bound; Keep needs a nominal check.
    // 이것을 실패시키는 것: East Asian 글꼴만 보거나 기울임·수직 위치·축약 문맥을 허용.
    fn measured_decimal_style(
        &self,
        effective: &Delta,
        collapsed: bool,
    ) -> Option<line_height::DecimalWidths> {
        let c = &effective.char;
        let widths = c.line_fonts()[0]
            .and_then(|font| line_height::metrics(self.definitions.fonts.name(font)))?
            .decimal?;
        (c.size.is_some_and(|size| size > 0)
            && (!c.toggles[0].unwrap_or(false) || widths.bold_lower_bound)
            && !c.toggles[1].unwrap_or(false)
            && c.vertical.unwrap_or(0) == 0
            && !collapsed)
            .then_some(widths)
    }
    pub(crate) fn paragraph_style(&self, style: Option<StyleKey>) -> Option<StyleKey> {
        style.or(self.default_paragraph)
    }
    fn add_line_supplier(
        &mut self,
        line: &mut LogicalLine,
        c: &CharResult,
        part: &str,
        w: &mut Vec<DocxWarning>,
    ) -> Result<()> {
        let measured_empty = !line.has_scalar
            && !line.uncertain
            && c.line_fonts[0]
                .is_some_and(|key| pending::measured_face(self.definitions.fonts.name(key)));
        if measured_empty {
            self.add_line_height(line, (c, false, None), part, w)
        } else {
            // Unmeasured empty lines and uncertain tails retain source slot/grid policy.
            let east = line.east || (!line.has_scalar && c.line_fonts[1].is_some());
            self.add_line_height(line, (c, east, Some(east)), part, w)
        }
    }
    fn add_scalar_height(
        &mut self,
        line: &mut LogicalLine,
        result: &CharResult,
        scalar: char,
        east: bool,
        part: &str,
        warnings: &mut Vec<DocxWarning>,
    ) -> Result<()> {
        let fonts = result.line_fonts;
        let previous = if east { fonts[1].or(fonts[0]) } else { fonts[0].or(fonts[1]) };
        let selected = font_selection::selected_family(&result.selection.rows, scalar);
        if let Some(key) = selected.filter(|key| Some(*key) != previous) {
            let shape = &self.registry.char_shapes[result.id.get()];
            let family = self.definitions.fonts.name(key);
            let metrics = (!shape.bold
                && !shape.italic
                && shape.vertical_position == VerticalPosition::Normal
                && line_height::covered(family, scalar))
            .then(|| self.definitions.fonts.metrics(key))
            .flatten();
            line.height.add_body(result.size, metrics, None);
            return Ok(());
        }
        self.add_line_height(line, (result, east, None), part, warnings)
    }
    fn add_line_height(
        &mut self,
        line: &mut LogicalLine,
        contribution: (&CharResult, bool, Option<bool>),
        part: &str,
        w: &mut Vec<DocxWarning>,
    ) -> Result<()> {
        let (c, east, legacy_expansion) = contribution;
        let metrics = if line.silent {
            let fonts = c.line_fonts;
            let key = if east { fonts[1].or(fonts[0]) } else { fonts[0].or(fonts[1]) };
            key.and_then(|key| self.definitions.fonts.metrics(key))
        } else {
            self.font_metrics(c.line_fonts, east, part, w)?
        };
        line.height.add_body(c.size, metrics, legacy_expansion);
        Ok(())
    }
    fn add_font_height(
        &mut self,
        height: &mut line_height::Height,
        size: i32,
        fonts: [Option<FontKey>; 2],
        east: bool,
        part: &str,
        w: &mut Vec<DocxWarning>,
    ) -> Result<()> {
        let metrics = self.font_metrics(fonts, east, part, w)?;
        height.add(size, metrics);
        Ok(())
    }
    fn font_metrics(
        &mut self,
        fonts: [Option<FontKey>; 2],
        east: bool,
        part: &str,
        w: &mut Vec<DocxWarning>,
    ) -> Result<Option<line_height::Metrics>> {
        let key = if east { fonts[1].or(fonts[0]) } else { fonts[0].or(fonts[1]) };
        let metrics = key.and_then(|key| self.definitions.fonts.metrics(key));
        if let Some(key) = key.filter(|_| metrics.is_none()) {
            if self.unknown_metrics.insert(key) {
                warn(w, part, "rFonts", Kind::ValueApproximated, "unknown_font_line_height",
                    "retain_spacing", format_args!("Unknown natural line metrics for '{}'; line-height measurement uses fallback metrics", self.definitions.fonts.name(key)))?;
            }
        }
        Ok(metrics)
    }
    pub(crate) fn spacing_before(paragraph: &Delta) -> i32 {
        paragraph.para.before.unwrap_or(0)
    }
    pub(crate) fn spacing_after(paragraph: &Delta) -> i32 {
        paragraph.para.after.unwrap_or(0)
    }
    pub(crate) fn spacing_boundary(
        previous: &mut Delta,
        current: &mut Delta,
        enabled: (bool, bool),
    ) -> i32 {
        let after = previous.para.after.unwrap_or(0);
        let before = current.para.before.unwrap_or(0);
        // ISO/IEC 29500: collapse every source boundary with max, then subtract
        // each enabled contextual side (10pt / 12pt, left enabled => 2pt).
        let remaining = (after.max(before)
            - if enabled.0 { after } else { 0 }
            - if enabled.1 { before } else { 0 })
        .max(0);
        // Store the gap once: ordinary boundaries use the preceding after,
        // excluding forced page starts. Preserve the contextual residual's old side.
        previous.para.after = Some(if enabled.0 { 0 } else { remaining });
        current.para.before = Some(if enabled.0 { remaining } else { 0 });
        remaining
    }
    pub(crate) fn fragment_shape(base: &Delta, first: bool, last: bool) -> Delta {
        let mut derived = base.clone();
        if !first {
            derived.para.before = Some(0);
            derived.para.projected_marker_before = 0;
            derived.para.first = Some(0);
            derived.para.num_id = Some(0);
            derived.para.num_present = Some(false);
            derived.para.outline = Some(9);
            derived.para.projected_list = None;
            derived.para.projected_marker = None;
        }
        if !last {
            derived.para.after = Some(0);
            derived.para.keep_next = Some(false);
        }
        derived.para.keep_lines = Some(false);
        // Hancom treats each fragment as a separate paragraph, so preserve the
        // original effective widow control to protect lone lines at page ends.
        derived
    }
    // Runs and paragraph marks share character style toggles and direct overrides.
    fn character(
        &mut self,
        base: &Delta,
        direct: &Delta,
        input: &RunInput,
        part: &str,
        w: &mut Vec<DocxWarning>,
    ) -> Result<CharResult> {
        let mut effective = base.clone();
        if let Some(d) = self.style(input.style, StyleKind::Character, part, w)? {
            effective.overlay(&d, true);
        }
        effective.overlay(direct, false);
        effective.overlay(&input.delta, false);
        let mut result = self.char_shape(&effective, part, w)?;
        result.reference_missing = input.style.is_some_and(|id| {
            !self.definitions.style(id).is_some_and(|s| s.kind == StyleKind::Character)
        });
        Ok(result)
    }
    fn font(&mut self, key: FontKey) -> Result<FontIndex> {
        if let Some(id) = self.fonts.get(&key) {
            return Ok(*id);
        }
        // Output storage has the same bounded-entry budget as generated shapes;
        // only Fonts::admit_source counts original font definitions.
        limit("#format", "font", "output fonts", self.fonts.len() + 1, MAX_SHAPES)?;
        self.admit_font_bytes(self.definitions.fonts.name(key).len())?;
        let id = FontIndex::new(self.registry.fonts.len());
        let name = self.definitions.fonts.name(key);
        #[cfg(test)]
        {
            self.copied_font_bytes += name.len();
        }
        self.registry
            .fonts
            .push(FontId::new(name).map_err(|e| DocxError::invalid("#format", "font", quote(e)))?);
        self.fonts.insert(key, id);
        Ok(id)
    }
    // Resolve source properties without allocating output fonts or character shapes.
    fn char_key(&self, d: &Delta) -> (CharKey, u8, bool) {
        let c = &d.char;
        let [latin, east] = c.line_fonts();
        let family = east.or(latin).unwrap_or(self.fallback_font);
        let missing = u8::from(c.size.is_none())
            | (u8::from(east.is_none() && latin.is_none()) << 1)
            | (u8::from(c.color.is_none()) << 2)
            | (u8::from(east.is_none() && latin.is_some()) << 3);
        let size = c.size.unwrap_or(DEFAULT_FONT_SIZE);
        let bold = c.toggles[0].unwrap_or(false);
        let italic = c.toggles[1].unwrap_or(false);
        let strike = c.toggles[2].unwrap_or(false);
        let collapsed = c.fonts[0].zip(c.fonts[1]).is_some_and(|(a, b)| a != b)
            || c.fonts[3].is_some_and(|v| v != family)
            || c.size_cs.is_some_and(|v| v != size)
            || c.toggles[3].is_some_and(|v| v != bold)
            || c.toggles[4].is_some_and(|v| v != italic);
        // Convert Word's t/20 pt to a percentage of the final size; Hancom applies
        // that percentage to each glyph's advance, so narrow glyphs get less spacing.
        // Round ties away from zero once, including values that become zero.
        let numerator = i64::from(c.spacing.unwrap_or(0)) * 500;
        let spacing =
            (numerator.abs() + i64::from(size) / 2) / i64::from(size) * numerator.signum();
        let spacing = (-50..=50).contains(&spacing).then_some(spacing as i32);
        // Word writes zero when kerning is unchecked, including overrides of enabled styles.
        let kerning = c.kern.is_some_and(|k| k > 0 && i64::from(size) >= i64::from(k) * 50);
        let key = (
            [family, latin.unwrap_or(family), east.unwrap_or(family)],
            size,
            [bold, italic, strike],
            c.color.unwrap_or(0),
            c.underline.unwrap_or(false),
            c.highlight.flatten(),
            c.vertical.unwrap_or(0),
            0,
            (c.ratio.unwrap_or(100), spacing, kerning),
        );
        (key, missing, collapsed)
    }
    fn char_shape(
        &mut self,
        d: &Delta,
        part: &str,
        w: &mut Vec<DocxWarning>,
    ) -> Result<CharResult> {
        #[cfg(test)]
        {
            self.char_shape_calls += 1;
        }
        let (mut key, missing, collapsed) = self.char_key(d);
        let pattern =
            WordFontPattern::bind(&d.char, &self.definitions.theme, &self.definitions.fonts);
        let selection = if let Some(selection) = self.selections.get(&pattern) {
            Rc::clone(selection)
        } else {
            limit(
                "#format",
                "font",
                "font selection patterns",
                self.selections.len() + 1,
                MAX_SHAPES,
            )?;
            self.admit_font_bytes(font_selection::BOUNDARY_LIMIT * std::mem::size_of::<u32>())?;
            let mut rows = Vec::new();
            font_selection::translate(&pattern, |row| {
                // Admit each merged row and its canonical key before either vector grows.
                self.admit_font_bytes(std::mem::size_of::<SelectedRange>() * 2)?;
                rows.push(row);
                Ok(())
            })?;
            let known: Vec<_> =
                rows.iter().filter(|r| matches!(r.family, Family::Known(_))).copied().collect();
            let next = self.range_tables.len();
            let table = *self.range_tables.entry(known).or_insert(next);
            let selection = Rc::new(Selection { rows, table });
            self.selections.insert(pattern, Rc::clone(&selection));
            selection
        };
        key.7 = selection.table;
        let [family, _, _] = key.0;
        let size = key.1;
        let [bold, italic, strike] = key.2;
        let [latin, east] = d.char.line_fonts();
        let hash = self.hasher.hash_one(key);
        // Exact canonical equality verifies every variable field before allocating strings.
        if let Some((_, id)) = self
            .chars
            .get(&hash)
            .and_then(|bucket| bucket.iter().find(|(candidate, _)| *candidate == key))
        {
            return Ok(CharResult {
                id: *id,
                font: self.fonts[&family],
                missing,
                collapsed,
                reference_missing: false,
                line_fonts: [latin, east],
                size,
                selection,
            });
        }
        // Like unknown font metrics, report once per admitted key, not per use.
        // Keep None in the intern key so a valid zero cannot hide a later loss.
        // The final size is needed to check spacing; inherited spacing is already
        // overwritten here, so unrepresentable results use Hancom's default zero.
        if key.8 .1.is_none() {
            warn(
                w,
                part,
                "spacing",
                Kind::UnsupportedAttribute,
                "character_effect",
                "ignore",
                "Unsupported formatting property 'spacing'",
            )?;
        }
        self.admit_shape()?;
        self.admit_font_bytes(key.0.iter().map(|&k| self.definitions.fonts.name(k).len()).sum())?;
        self.admit_font_bytes(
            selection
                .rows
                .iter()
                .map(|r| match r.family {
                    Family::Known(k) => self.definitions.fonts.name(k).len(),
                    Family::Unknown(_) => 0,
                })
                .sum(),
        )?;
        for k in key.0 {
            self.font(k)?;
        }
        for row in &selection.rows {
            if let Family::Known(k) = row.family {
                self.font(k)?;
            }
        }
        #[cfg(test)]
        {
            self.copied_font_bytes += self.definitions.fonts.name(family).len()
                + key.0.iter().map(|&k| self.definitions.fonts.name(k).len()).sum::<usize>();
        }
        let mut partial = PartialCharShape::default();
        partial.font = Some(self.definitions.fonts.name(family).to_owned());
        partial.size = Some(unit(size)?);
        let mut shape = partial
            .resolve("import")
            .map_err(|e| DocxError::invalid("#format", "char", quote(e)))?;
        // Word's width-balancing compatibility setting uses half-em spaces.
        // Otherwise Word uses the font's space glyph width.
        shape.use_font_space = !self.balance_space_width;
        shape.font_latin = Some(self.definitions.fonts.name(key.0[1]).to_owned());
        shape.font_east_asian = Some(self.definitions.fonts.name(key.0[2]).to_owned());
        shape.font_ranges = selection
            .rows
            .iter()
            .filter_map(|row| match row.family {
                Family::Known(k) => Some(
                    hwpforge_blueprint::style::FontFamilyRange::new(
                        row.start,
                        row.end,
                        self.definitions.fonts.name(k).to_owned(),
                    )
                    .map_err(|e| DocxError::invalid("#format", "font range", quote(e))),
                ),
                Family::Unknown(_) => None,
            })
            .collect::<Result<_>>()?;
        shape.bold = bold;
        shape.italic = italic;
        shape.ratio = key.8 .0;
        shape.spacing = key.8 .1.unwrap_or(0);
        shape.use_kerning = key.8 .2;
        shape.color = color(key.3);
        shape.underline_type = if key.4 { UnderlineType::Bottom } else { UnderlineType::None };
        shape.strikeout_shape = if strike { StrikeoutShape::Solid } else { StrikeoutShape::None };
        shape.shade_color = key.5.map(color);
        shape.vertical_position = match key.6 {
            1 => VerticalPosition::Superscript,
            2 => VerticalPosition::Subscript,
            _ => VerticalPosition::Normal,
        };
        let id = CharShapeIndex::new(self.registry.char_shapes.len());
        self.registry.char_shapes.push(shape);
        self.chars.entry(hash).or_default().push((key, id));
        Ok(CharResult {
            id,
            font: self.fonts[&family],
            missing,
            collapsed,
            reference_missing: false,
            line_fonts: [latin, east],
            size,
            selection,
        })
    }
    pub(crate) fn para_shape(&mut self, d: &Delta) -> Result<ParaShapeIndex> {
        let p = &d.para;
        let mut shape = ParaShape::default();
        shape.list = p.projected_list.map(lists::ListRef::core);
        shape.list_marker = p.projected_marker;
        shape.alignment = match p.alignment {
            Some(1) => Alignment::Center,
            Some(2) => Alignment::Right,
            Some(3) => Alignment::Justify,
            Some(4) => Alignment::Distribute,
            _ => Alignment::Left,
        };
        let rule = if p.line.is_none() { 0 } else { p.line_rule.unwrap_or(0) };
        shape.line_spacing_type = match rule {
            1 => LineSpacingType::Fixed,
            2 => LineSpacingType::AtLeast,
            _ => LineSpacingType::Percentage,
        };
        shape.line_spacing_value =
            units::canonical_float(if rule == 0 {
                f64::from(p.line.unwrap_or(240)) * 100.0 / 240.0
            } else {
                line_height::physical_spacing(f64::from(
                    unit(p.line.unwrap_or(240).checked_mul(5).ok_or_else(|| {
                        DocxError::invalid("#format", "line", "numeric overflow")
                    })?)?
                    .as_i32(),
                ))
            })?;
        shape.space_before = unit(
            Self::spacing_before(d)
                .checked_add(p.projected_marker_before)
                .ok_or_else(|| DocxError::invalid("#format", "spacing", "numeric overflow"))?,
        )?;
        shape.space_after = unit(p.after.unwrap_or(0))?;
        let (left, first) = if shape.list_marker.is_some() {
            (p.left.unwrap_or(0), p.first.unwrap_or(0))
        } else {
            marker_indent(&shape.list, p.left.unwrap_or(0), p.first.unwrap_or(0))?
        };
        shape.indent_left = unit(left)?;
        shape.indent_right = unit(p.right.unwrap_or(0))?;
        shape.indent_first_line = unit(first)?;
        shape.keep_with_next = p.keep_next.unwrap_or(false);
        shape.keep_lines_together = p.keep_lines.unwrap_or(false);
        // Word defaults widowControl to on after style/direct inheritance.
        shape.widow_orphan = p.widow.unwrap_or(true);
        shape.east_asian_auto_spacing = if p.auto_space_de.is_none() && p.auto_space_dn.is_none() {
            None
        } else {
            Some(EastAsianAutoSpacing::new(
                p.auto_space_de.unwrap_or(true),
                p.auto_space_dn.unwrap_or(true),
            ))
        };
        self.intern_para(shape)
    }
    fn intern_para(&mut self, shape: ParaShape) -> Result<ParaShapeIndex> {
        let hash = self.hasher.hash_one((
            shape.alignment,
            shape.line_spacing_type,
            shape.line_spacing_value.to_bits(),
            shape.space_before,
            shape.space_after,
            shape.indent_left,
            shape.indent_right,
            shape.indent_first_line,
            shape.keep_with_next,
            shape.keep_lines_together,
            (
                shape.widow_orphan,
                lists::ListRef::from_core(shape.list),
                shape.list_marker,
                shape.east_asian_auto_spacing,
            ),
        ));
        if let Some(id) = self.paras.get(&hash).and_then(|bucket| {
            bucket.iter().find(|id| {
                #[cfg(test)]
                self.para_comparisons.set(self.para_comparisons.get() + 1);
                self.registry.para_shapes[id.get()] == shape
            })
        }) {
            return Ok(*id);
        }
        self.admit_shape()?;
        let id = ParaShapeIndex::new(self.registry.para_shapes.len());
        self.registry.para_shapes.push(shape);
        self.paras.entry(hash).or_default().push(id);
        Ok(id)
    }
    fn admit_font_bytes(&mut self, additional: usize) -> Result<()> {
        let observed = self.owned_font_bytes.saturating_add(additional);
        limit("#format", "font", "materialized font bytes", observed, 64 * 1024 * 1024)?;
        self.owned_font_bytes = observed;
        Ok(())
    }
    fn admit_shape(&self) -> Result<()> {
        limit(
            "#format",
            "shape",
            "generated shapes",
            self.registry.char_shapes.len() + self.registry.para_shapes.len() + 1,
            MAX_SHAPES,
        )
    }
}
// The same diagnostic projection serves exported definitions, runs and paragraph marks.
// Bits 0..3 describe character fallbacks; bits 4..6 describe paragraph fallbacks.
fn para_missing(p: &ParaDelta) -> u8 {
    (u8::from(p.line.is_none()) << 4)
        | (u8::from(p.before.is_none() || p.after.is_none()) << 5)
        | (u8::from(p.left.is_none() || p.right.is_none() || p.first.is_none()) << 6)
}
fn format_warnings(
    missing: u8,
    collapsed: bool,
    part: &str,
    at: &str,
    w: &mut Vec<DocxWarning>,
) -> Result<()> {
    for (mask, loss, action, reason) in [
        (
            1,
            "font_size",
            "use_fallback",
            "Unresolved character formatting uses 10pt, 함초롬바탕 or black",
        ),
        (
            2,
            "font_family",
            "use_fallback",
            "Unresolved character formatting uses 10pt, 함초롬바탕 or black",
        ),
        (
            4,
            "text_color",
            "use_fallback",
            "Unresolved character formatting uses 10pt, 함초롬바탕 or black",
        ),
        (
            8,
            "east_asian_font",
            "use_general_font",
            "Unresolved East Asian font uses the general font",
        ),
        (
            16,
            "line_spacing",
            "use_fallback",
            "Unresolved paragraph formatting uses single-line spacing or zero length",
        ),
        (
            32,
            "paragraph_spacing",
            "use_fallback",
            "Unresolved paragraph formatting uses single-line spacing or zero length",
        ),
        (
            64,
            "indentation",
            "use_fallback",
            "Unresolved paragraph formatting uses single-line spacing or zero length",
        ),
    ] {
        if missing & mask != 0 {
            warn(w, part, at, Kind::FormatDefaulted, loss, action, reason)?;
        }
    }
    if collapsed {
        warn(
            w,
            part,
            at,
            Kind::ScriptFormatCollapsed,
            "script_format",
            "select_supported_slots",
            "Different script fonts, sizes or effects were collapsed",
        )?;
    }
    Ok(())
}
/// Folds unsupported list layouts to their marker anchor, retaining the legacy fallback.
/// Explicit marker requests preserve Word's continuation and signed first-line coordinates.
fn marker_indent(list: &Option<ParagraphListRef>, left: i32, first: i32) -> Result<(i32, i32)> {
    match list {
        Some(ParagraphListRef::Number { .. } | ParagraphListRef::Bullet { .. }) if first < 0 => {
            Ok((marker_anchor(left, first)?, 0))
        }
        _ => Ok((left, first)),
    }
}
fn marker_anchor(left: i32, first: i32) -> Result<i32> {
    Ok(unit(
        i32::try_from(
            i64::from(left)
                .checked_add(i64::from(first))
                .ok_or_else(|| DocxError::invalid("#format", "ind", "anchor overflow"))?,
        )
        .map_err(|_| DocxError::invalid("#format", "ind", "anchor overflow"))?,
    )?
    .as_i32())
}
fn unit(n: i32) -> Result<HwpUnit> {
    HwpUnit::new(n).map_err(|e| DocxError::invalid("#format", "length", quote(e)))
}
fn color(rgb: u32) -> Color {
    Color::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

#[cfg(test)]
#[path = "resolve_tests.rs"]
mod tests;

fn reference_warning(result: &CharResult, part: &str, w: &mut Vec<DocxWarning>) -> Result<()> {
    if result.reference_missing {
        warn(
            w,
            part,
            "style",
            Kind::StyleReferenceLost,
            "style_reference",
            "ignore_link",
            "Missing or incompatible character style",
        )?;
    }
    Ok(())
}

struct TemplateWidths {
    count: Option<u64>,
    ratio: Option<u64>,
    compound: bool,
}

/// Count source decimal digits and ASCII literals once for both width checks.
/// Only digits and dots have measured ratios; other ASCII literals retain nominal bounds.
fn decimal_template_widths(
    text: &str,
    own: u8,
    profile: line_height::DecimalWidths,
    mut decimal_value: impl FnMut(u8) -> Option<u64>,
) -> Result<TemplateWidths> {
    let mut chars = text.chars().peekable();
    let mut count = 0u64;
    let mut ratio = 0u64;
    let mut nominal = true;
    let mut measured = true;
    let mut references = 0u16;
    while let Some(c) = chars.next() {
        let (length, width) = match c {
            '^' => {
                let Some(digit @ '1'..='9') = chars.next() else {
                    nominal = false;
                    continue;
                };
                let index = if digit == '1' && chars.peek() == Some(&'0') {
                    chars.next();
                    9
                } else {
                    digit as u8 - b'1'
                };
                if index == own && references & (1 << index) != 0 {
                    nominal = false;
                }
                references |= 1 << index;
                let Some(n) = decimal_value(index) else {
                    nominal = false;
                    continue;
                };
                let digits = u64::from(n.checked_ilog10().unwrap_or(0)) + 1;
                (digits, digits.checked_mul(profile.digit).ok_or_else(marker_arithmetic)?)
            }
            '0'..='9' => (1, profile.digit),
            '.' => (1, profile.dot),
            _ => {
                nominal &= c.is_ascii();
                measured = false;
                (1, 0)
            }
        };
        count = count.checked_add(length).ok_or_else(marker_arithmetic)?;
        ratio = ratio.checked_add(width).ok_or_else(marker_arithmetic)?;
    }
    nominal &= references & (1 << own) != 0;
    Ok(TemplateWidths {
        count: nominal.then_some(count),
        ratio: (nominal && measured).then_some(ratio),
        compound: references.count_ones() > 1,
    })
}

fn measured_template_ratio(
    text: &str,
    own: u8,
    decimal_value: impl FnMut(u8) -> Option<u64>,
) -> Result<Option<u64>> {
    Ok(decimal_template_widths(text, own, line_height::CALIBRATED_DECIMAL, decimal_value)?.ratio)
}
fn marker_arithmetic() -> DocxError {
    DocxError::invalid("#format", "numPr", "default tab marker arithmetic out of range")
}
/// Scale the measured ordinary digit/dot ratios, or Symbol ratio for default tabs.
/// Sum ratios first, then round half up once; ordinary widths are lower bounds for bold.
fn measured_marker_width(size: i32, ratio: u64) -> Result<i32> {
    scaled_marker_width(size, ratio, line_height::CALIBRATED_DECIMAL.denominator)
}
fn scaled_marker_width(size: i32, ratio: u64, denominator: u64) -> Result<i32> {
    let size = u64::try_from(size).map_err(|_| marker_arithmetic())?;
    let width = size
        .checked_mul(ratio)
        .and_then(|v| v.checked_add(denominator / 2))
        .ok_or_else(marker_arithmetic)?
        / denominator;
    let width = i32::try_from(width).map_err(|_| marker_arithmetic())?;
    unit(width)?;
    Ok(width)
}
/// Coordinates are local to the text area's left edge (unmeasured in cells/columns).
/// Candidates are the anchor A and the default grid, selecting the first at or beyond
/// the marker end. Right ends at A and therefore always chooses A, with zero distance.
/// Doubled coordinates preserve center half-units; signed ceiling includes exact tabs.
fn default_tab_gap(
    anchor: i32,
    width: i32,
    tab: i32,
    align: ListMarkerAlign,
) -> Result<(i32, bool)> {
    if tab <= 0 {
        return Err(marker_arithmetic());
    }
    let anchor = i64::from(anchor);
    let end = anchor
        .checked_mul(2)
        .and_then(|v| {
            v.checked_add(match align {
                ListMarkerAlign::Left => i64::from(width).checked_mul(2)?,
                ListMarkerAlign::Right => 0,
                ListMarkerAlign::Center => i64::from(width),
                _ => return None,
            })
        })
        .ok_or_else(marker_arithmetic)?;
    let tab = i64::from(tab);
    let denominator = tab.checked_mul(2).ok_or_else(marker_arithmetic)?;
    let k = end
        .div_euclid(denominator)
        .checked_add(i64::from(end.rem_euclid(denominator) != 0))
        .ok_or_else(marker_arithmetic)?;
    let target = if anchor.checked_mul(2).ok_or_else(marker_arithmetic)? >= end {
        anchor
    } else {
        k.checked_mul(tab).ok_or_else(marker_arithmetic)?
    };
    unit(i32::try_from(target).map_err(|_| marker_arithmetic())?)?;
    let gap = target.checked_sub(anchor).ok_or_else(marker_arithmetic)?;
    let gap = i32::try_from(gap).map_err(|_| marker_arithmetic())?;
    unit(gap)?;
    let spare =
        target.checked_mul(2).and_then(|v| v.checked_sub(end)).ok_or_else(marker_arithmetic)?;
    Ok((gap, align != ListMarkerAlign::Right && (0..200).contains(&spare)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MeasuredTabDecision {
    Keep,
    Advance(i32),
    Uncertain,
}
fn hanging_tab_decision(
    anchor: i32,
    gap: i32,
    size: i32,
    ratio: Option<u64>,
    tab: i32,
    denominator: u64,
) -> Result<MeasuredTabDecision> {
    let Some(ratio) = ratio else {
        return Ok(MeasuredTabDecision::Uncertain);
    };
    let width = i64::from(scaled_marker_width(size, ratio, denominator)?);
    let delta = i64::from(size)
        .checked_mul(5)
        .and_then(|v| v.checked_add(1099))
        .ok_or_else(marker_arithmetic)?
        / 1100;
    let gap = i64::from(gap);
    // 이것을 실패시키는 것: 오차 띠를 없애거나 경계의 <= / >=를 바꿈.
    if width <= gap.checked_sub(delta).ok_or_else(marker_arithmetic)? {
        Ok(MeasuredTabDecision::Keep)
    } else if width >= gap.checked_add(delta).ok_or_else(marker_arithmetic)? {
        let (next, boundary) = default_tab_gap(
            anchor,
            i32::try_from(width).map_err(|_| marker_arithmetic())?,
            tab,
            ListMarkerAlign::Left,
        )?;
        // 이것을 실패시키는 것: 다음 탭 경계 위험을 확정 이동으로 취급.
        Ok(if boundary {
            MeasuredTabDecision::Uncertain
        } else {
            MeasuredTabDecision::Advance(next)
        })
    } else {
        Ok(MeasuredTabDecision::Uncertain)
    }
}
