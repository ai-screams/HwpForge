use super::*;

#[derive(Clone, Copy)]
pub(super) enum MarkerGroup {
    Ready(lists::ListRef),
    Pending(usize, u8),
}
// Candidate payloads own no strings. The body part is supplied only after
// final definition/level suppression, when the warning is materialized.
#[derive(Clone, Copy)]
pub(super) enum MarkerDiagnostic {
    Script,
    LineHeight { before: bool },
    Indent,
    ZeroSlot,
    Tab,
    DefaultTab,
    TabBoundary,
    SpaceWidth,
    Overflow { uncertain: bool },
    SharedOverflow(i32),
}
impl MarkerDiagnostic {
    fn class(self) -> &'static str {
        match self {
            Self::Script => "list_marker_script",
            Self::LineHeight { .. } => "list_marker_line_height",
            Self::Indent => "list_marker_indent",
            Self::ZeroSlot => "list_marker_zero_slot",
            Self::Tab => "list_marker_tab",
            Self::DefaultTab => "list_marker_default_tab",
            Self::TabBoundary => "list_marker_tab_boundary",
            Self::SpaceWidth => "list_marker_space_width",
            Self::Overflow { .. } | Self::SharedOverflow(_) => "list_marker_overflow",
        }
    }
    fn emit(self, part: &str, warnings: &mut Vec<DocxWarning>) -> Result<()> {
        let (location, action, message) = match self {
            Self::Script => return format_warnings(0, true, part, "numPr", warnings),
            Self::LineHeight { before: true } => {
                ("rPr", "approximate_space_before", marker_messages::LINE_HEIGHT_BEFORE)
            }
            Self::LineHeight { before: false } => {
                ("rPr", "retain_body_line_height", marker_messages::LINE_HEIGHT)
            }
            Self::Indent => ("ind", "retain_indent", marker_messages::INDENT),
            Self::ZeroSlot => ("ind", "retain_indent", marker_messages::ZERO_SLOT),
            Self::Tab => ("tab", "use_indent", marker_messages::TAB),
            Self::DefaultTab => ("numPr", "use_measured_ratio", marker_messages::DEFAULT_TAB),
            Self::TabBoundary => ("numPr", "retain_selected_tab", marker_messages::TAB_BOUNDARY),
            Self::SpaceWidth => ("suff", "use_measured_ratio", marker_messages::SPACE_WIDTH),
            Self::Overflow { uncertain: false } => {
                ("numPr", "retain_slot", marker_messages::OVERFLOW)
            }
            Self::Overflow { uncertain: true } => {
                ("numPr", "retain_slot", marker_messages::UNCERTAIN_OVERFLOW)
            }
            Self::SharedOverflow(_) => ("numPr", "retain_slot", marker_messages::SHARED_OVERFLOW),
        };
        warn(warnings, part, location, Kind::ValueApproximated, self.class(), action, message)
    }
}
struct PositionedMarker {
    position: (usize, usize),
    diagnostic: MarkerDiagnostic,
}
struct PositionedWarning {
    position: (usize, usize),
    warning: DocxWarning,
}
pub(super) struct PendingNumber {
    request: Option<lists::NumberRequest>,
    position: (usize, usize),
    diagnostics: Vec<PositionedMarker>,
    layout: Option<ListMarkerLayout>,
    resolved: Option<lists::ListRef>,
    pub(super) height: Option<MarkerHeight>,
    cell_height: Option<i32>,
}
impl PendingNumber {
    pub(super) fn new(request: lists::NumberRequest, position: (usize, usize)) -> Self {
        Self {
            request: Some(request),
            position,
            diagnostics: vec![],
            layout: None,
            resolved: None,
            height: None,
            cell_height: None,
        }
    }
    pub(super) fn level(&self) -> u8 {
        self.request.as_ref().expect("numbering level is read before assignment").level as u8
    }
}
pub(super) enum MarkerShape {
    Registered(CharShapeIndex),
    // Only a measured family and size are synthesized for unsupported layouts.
    Unregistered(Box<hwpforge_blueprint::style::CharShape>),
}
// Raw fallback inputs and the registered marker survive until the final owner is known.
pub(super) struct MarkerHeight {
    pub(super) body: line_height::Height,
    pub(super) composite: line_height::Height,
    pub(super) marker: MarkerShape,
    pub(super) diagnostic: bool,
}
pub(super) fn measured_face(name: &str) -> bool {
    line_height::metrics(name).is_some_and(|m| m.decimal.is_some())
}
/// Qualifies final text and computes its first-line, end, and marker ascents together.
/// Only the character's own script selects its slot; line measurement state is not an input.
#[cfg(test)]
fn number_ascents(
    p: &Paragraph,
    shapes: &[hwpforge_blueprint::style::CharShape],
    marker: &hwpforge_blueprint::style::CharShape,
) -> Option<(f64, f64, f64)> {
    number_ascents_placed(p, shapes, marker, None)
}
fn selected_font(shape: &hwpforge_blueprint::style::CharShape, scalar: char) -> Option<&str> {
    let east = line_height::east_asian(scalar);
    let previous = if east { &shape.font_east_asian } else { &shape.font_latin };
    let previous = previous.as_deref().unwrap_or(&shape.font);
    let position = shape.font_ranges.partition_point(|range| range.end() < scalar as u32);
    let selected = shape
        .font_ranges
        .get(position)
        .filter(|range| range.start() <= scalar as u32)
        .map_or(previous, |range| range.family());
    if selected != previous
        && (shape.bold
            || shape.italic
            || shape.vertical_position != VerticalPosition::Normal
            || shape.size.as_i32() <= 0
            || !line_height::covered(selected, scalar))
    {
        return None;
    }
    Some(selected)
}
fn number_ascents_placed(
    p: &Paragraph,
    shapes: &[hwpforge_blueprint::style::CharShape],
    marker: &hwpforge_blueprint::style::CharShape,
    marker_text: Option<(&str, &str, &str)>,
) -> Option<(f64, f64, f64)> {
    let measure = |font: &str, size: HwpUnit| {
        if !measured_face(font) {
            return None;
        }
        let mut height = line_height::Height::default();
        height.add_body(size.as_i32(), Some(line_height::metrics(font)?), None);
        Some(height.components(false).0)
    };
    let mut identity = None;
    let mut body = None;
    let mut first_line = true;
    let mut has_text = false;
    for run in &p.runs {
        let text = match &run.content {
            RunContent::Text(text) => text.as_str(),
            RunContent::Control(control) => match control.as_ref() {
                hwpforge_core::Control::Hyperlink { text, .. } => text.as_str(),
                _ => return None,
            },
            _ => return None,
        };
        let shape = shapes.get(run.char_shape_id.get())?;
        for c in text.chars() {
            if c == '\r' {
                continue;
            }
            if c == '\n' {
                // An empty first line uses its newline run's Latin shape, including
                // a newline sharing a run with later text. It never borrows that text.
                if first_line && body.is_none() {
                    let current = (shape.font_latin.as_deref().unwrap_or(&shape.font), shape.size);
                    let a = measure(current.0, current.1)?;
                    // A newline is a supplier, not a body character. Preserve the
                    // text identity rule even when later text uses another size.
                    body = Some(a);
                }
                first_line = false;
                continue;
            }
            let current = (selected_font(shape, c)?, shape.size);
            let a = measure(current.0, current.1)?;
            if identity.as_ref().is_some_and(|previous| *previous != current) {
                return None;
            }
            identity = Some(current);
            has_text = true;
            if first_line {
                body = Some(a);
            }
        }
    }
    // A textless fragment (even with an end supplier) keeps the raw fallback,
    // as output numbering requires text. No later fragment supplies its body.
    if !has_text {
        return None;
    }
    let body = body?;
    // The end mark has no script: use its Latin shape, or body if it is absent.
    let end = if let Some(id) = p.end_char_shape {
        let mark = shapes.get(id.get())?;
        measure(mark.font_latin.as_deref().unwrap_or(&mark.font), mark.size)?
    } else {
        body
    };
    let marker_height = if let Some((prefix, digits, suffix)) = marker_text {
        let mut family = None;
        let mut ascent = None;
        for scalar in prefix.chars().chain(digits.chars()).chain(suffix.chars()) {
            let selected = selected_font(marker, scalar)?;
            if family.is_some_and(|previous| previous != selected) {
                return None;
            }
            family = Some(selected);
            ascent = Some(measure(selected, marker.size)?);
        }
        ascent?
    } else {
        measure(marker.font_latin.as_deref().unwrap_or(&marker.font), marker.size)?
    };
    Some((body, end, marker_height))
}
impl Resolver {
    pub(crate) fn defer_shape(&mut self, delta: Delta, number: Option<usize>) -> ParaShapeIndex {
        let index = self.pending_shapes.len();
        self.pending_shapes.push((delta, number));
        ParaShapeIndex::new(index)
    }
    pub(crate) fn warning_serial(&self) -> usize {
        self.warning_serial
    }
    pub(crate) fn warning_position(&mut self, warnings: &[DocxWarning]) -> (usize, usize) {
        let position = (warnings.len(), self.warning_serial);
        self.warning_serial += 1;
        position
    }
    pub(crate) fn defer_field_warning(
        &mut self,
        position: (usize, usize),
        warning: DocxWarning,
    ) -> Result<()> {
        let key = (warning.code(), warning.loss(), warning.action());
        if let Some((first_position, first)) =
            self.field_warnings.iter_mut().find(|(_, w)| (w.code(), w.loss(), w.action()) == key)
        {
            let count = first.count().checked_add(warning.count()).ok_or_else(|| {
                DocxError::invalid(
                    first.part().unwrap_or("#unknown"),
                    first.location().unwrap_or("#unknown"),
                    crate::warning::COUNT_OVERFLOW,
                )
            })?;
            if position < *first_position {
                *first_position = position;
                *first = warning;
            }
            *first.count_mut() = count;
        } else {
            self.field_warnings.push((position, warning));
        }
        Ok(())
    }
    pub(crate) fn width_declarations(&mut self) -> table::WidthDeclarations<'_> {
        (&mut self.width_declarations, &mut self.warning_serial)
    }
    // Table width declarations keep their positions: a table starts only after the
    // paragraph before it has placed its split warning, and a declaration read before
    // a break holds an earlier serial than that break.
    pub(crate) fn insert_warning_at(&mut self, index: usize, serial: usize) {
        for (position, _) in &mut self.field_warnings {
            if *position >= (index, serial) {
                position.0 += 1;
            }
        }
        for pending in &mut self.pending_numbers {
            for position in std::iter::once(&mut pending.position)
                .chain(pending.diagnostics.iter_mut().map(|d| &mut d.position))
            {
                if *position >= (index, serial) {
                    position.0 += 1;
                }
            }
        }
    }
    pub(super) fn emit_marker(
        &mut self,
        group: MarkerGroup,
        diagnostic: MarkerDiagnostic,
        part: &str,
        warnings: &mut Vec<DocxWarning>,
    ) -> Result<()> {
        match group {
            // The suppression key and the warning come from the same diagnostic value.
            // 이것을 실패시키는 것: 문자권 축약 진단의 억제 키를 표식 높이 진단의 키와 같게 둠.
            MarkerGroup::Ready(list) => {
                if self.marker_warnings.insert((list, diagnostic.class())) {
                    diagnostic.emit(part, warnings)?;
                }
                Ok(())
            }
            MarkerGroup::Pending(id, _) => {
                let position = self.warning_position(warnings);
                let diagnostics = &mut self.pending_numbers[id].diagnostics;
                // Most paragraphs have only one or two candidates.
                diagnostics.reserve_exact(1);
                diagnostics.push(PositionedMarker { position, diagnostic });
                Ok(())
            }
        }
    }
    pub(super) fn note_marker_layout(
        &mut self,
        group: MarkerGroup,
        layout: Option<ListMarkerLayout>,
    ) {
        match group {
            MarkerGroup::Ready(list) => {
                self.first_marker_layouts.entry(list).or_insert(layout);
            }
            MarkerGroup::Pending(id, _) => self.pending_numbers[id].layout = layout,
        }
    }
    pub(super) fn shared_marker_overflow(
        &mut self,
        group: MarkerGroup,
        width: i32,
        part: &str,
        warnings: &mut Vec<DocxWarning>,
    ) -> Result<()> {
        match group {
            MarkerGroup::Ready(list) => {
                if !shared_overflow(self.first_marker_layouts.get(&list), width)? {
                    return Ok(());
                }
            }
            MarkerGroup::Pending(..) => {}
        }
        self.emit_marker(group, MarkerDiagnostic::SharedOverflow(width), part, warnings)
    }
    pub(crate) fn has_pending_marker(&self, shape: usize) -> bool {
        self.pending_shapes
            .get(shape)
            .and_then(|(_, number)| *number)
            .and_then(|id| self.pending_numbers.get(id))
            .is_some_and(|p| p.height.is_some())
    }
    pub(crate) fn defer_table_height(
        &mut self,
        key: usize,
        input: crate::body::PendingHeight,
    ) -> Result<()> {
        if self.pending_table_heights.insert(key, input).is_some() {
            return Err(DocxError::invalid("#format", "tbl", "duplicate table height input"));
        }
        Ok(())
    }
    fn finalize_table_heights(&mut self, p: &mut Paragraph, part: &str) -> Result<()> {
        for run in &mut p.runs {
            let hwpforge_core::RunContent::Table(table) = &mut run.content else { continue };
            let mut input = None;
            for p in table.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.paragraphs) {
                if let Some(found) = self.pending_table_heights.remove(&p.para_shape_id.get()) {
                    if input.replace(found).is_some() {
                        return Err(DocxError::invalid(
                            part,
                            "tbl",
                            "duplicate table height owner",
                        ));
                    }
                }
            }
            if let Some(mut input) = input {
                for (row, minima) in table.rows.iter().zip(&mut input.minima) {
                    for (cell, minimum) in row.cells.iter().zip(minima) {
                        for p in &cell.paragraphs {
                            let number = self.pending_shapes[p.para_shape_id.get()].1;
                            if let Some(height) =
                                number.and_then(|id| self.pending_numbers[id].cell_height.take())
                            {
                                *minimum = minimum
                                    .checked_add(height)
                                    .filter(|h| *h <= HwpUnit::MAX_VALUE)
                                    .ok_or_else(|| {
                                        DocxError::invalid(
                                            part,
                                            "tc",
                                            "cell minimum height overflow",
                                        )
                                    })?;
                            }
                        }
                    }
                }
                input.apply(&mut table.rows, part)?;
            }
        }
        Ok(())
    }
    fn finalize_marker_height(&mut self, p: &Paragraph, part: &str) -> Result<()> {
        let shape = p.para_shape_id.get();
        let Some(id) = self.pending_shapes[shape].1 else { return Ok(()) };
        let Some(height) = self.pending_numbers[id].height.take() else { return Ok(()) };
        let para = &self.pending_shapes[shape].0.para;
        let resolved = self.pending_numbers[id].resolved;
        let new = (|| {
            let lists::ListRef::Number(definition, level) = resolved? else { return None };
            let head = self.registry.numberings.get(definition)?.levels.get(usize::from(level))?;
            let token = format!("^{}", level + 1);
            let (prefix, suffix) = head.text.split_once(&token)?;
            if head.num_format != hwpforge_foundation::NumberFormatType::Digit
                || !head.text.bytes().all(|c| (b' '..=b'~').contains(&c))
                || head.text.matches(&token).count() != 1
                || suffix.starts_with(|c: char| c.is_ascii_digit())
                || prefix.contains('^')
                || suffix.contains('^')
            {
                return None;
            }
            let marker_shape = match &height.marker {
                MarkerShape::Registered(id) => self.registry.char_shapes.get(id.get())?,
                MarkerShape::Unregistered(shape) => shape,
            };
            let (body, end, marker) = number_ascents_placed(
                p,
                &self.registry.char_shapes,
                marker_shape,
                Some((prefix, "0123456789", suffix)),
            )?;
            // The output format owns the rise up to the actual end mark. Cell minima
            // use the whole ascent delta once, before explicit heights and merge maxima.
            Some(((marker - body.max(end)).max(0.0), (marker - body).max(0.0)))
        })();
        let (before, cell) = if let Some((share, delta)) = new {
            let round = |value: f64| -> Result<i32> {
                let value = units::canonical_float(value.round())?;
                HwpUnit::new(value as i32)
                    .map(|h| h.as_i32())
                    .map_err(|e| DocxError::invalid(part, "p", e.to_string()))
            };
            (round(share)?, round(delta)?)
        } else {
            let before = height.composite.marker_before(&height.body, para)?;
            (before, before)
        };
        self.pending_shapes[shape].0.para.projected_marker_before = before;
        let pending = &mut self.pending_numbers[id];
        pending.cell_height = Some(cell);
        pending.diagnostics.retain_mut(|d| {
            if matches!(d.diagnostic, MarkerDiagnostic::LineHeight { .. }) {
                d.diagnostic = MarkerDiagnostic::LineHeight { before: before > 0 };
                before > 0 || height.diagnostic
            } else {
                true
            }
        });
        Ok(())
    }
    pub(crate) fn finalize_numbering(
        &mut self,
        sections: &mut [&mut hwpforge_core::section::Section],
        part: &str,
        warnings: &mut Vec<DocxWarning>,
    ) -> Result<()> {
        let invalid = || DocxError::invalid(part, "p", "unresolved paragraph numbering reference");
        let mut order = vec![];
        // 이것을 실패시키는 것: 표 칸을 부모보다 먼저 배정하거나 중첩 칸 순회를 생략.
        for section in sections.iter() {
            for paragraph in &section.paragraphs {
                paragraph.for_each_paragraph(|p| order.push(p.para_shape_id.get()));
            }
        }
        let mut delayed: Vec<_> = std::mem::take(&mut self.field_warnings)
            .into_iter()
            .map(|(position, warning)| PositionedWarning { position, warning })
            .collect();
        // Every scan has settled its table widths by now.
        delayed.extend(
            table::width_warning(&std::mem::take(&mut self.width_declarations))
                .map(|(position, warning)| PositionedWarning { position, warning }),
        );
        let mut assigned = HashSet::new();
        for &shape in &order {
            let &(_, number) = self.pending_shapes.get(shape).ok_or_else(invalid)?;
            let Some(id) = number else { continue };
            if !assigned.insert(id) {
                return Err(invalid());
            }
            let pending = self.pending_numbers.get_mut(id).ok_or_else(invalid)?;
            let request = pending.request.take().ok_or_else(invalid)?;
            let mut assigned_warnings = vec![];
            let list = self
                .lists
                .assign_numbering(&mut self.registry, &request, part, &mut assigned_warnings)?
                .ok_or_else(invalid)?;
            pending.resolved = Some(list);
            delayed.extend(
                assigned_warnings
                    .into_iter()
                    .map(|warning| PositionedWarning { position: pending.position, warning }),
            );
        }
        // These paragraphs own the final marks and runs. No earlier shape is authoritative.
        for section in sections.iter() {
            for paragraph in &section.paragraphs {
                let mut result = Ok(());
                paragraph.for_each_paragraph(|p| {
                    if result.is_ok() {
                        result = self.finalize_marker_height(p, part);
                    }
                });
                result?;
            }
        }
        for &shape in &order {
            let Some(id) = self.pending_shapes[shape].1 else { continue };
            let pending = &mut self.pending_numbers[id];
            let list = pending.resolved.ok_or_else(invalid)?;
            for diagnostic in std::mem::take(&mut pending.diagnostics) {
                if let MarkerDiagnostic::SharedOverflow(width) = diagnostic.diagnostic {
                    if !shared_overflow(self.first_marker_layouts.get(&list), width)? {
                        continue;
                    }
                }
                if self.marker_warnings.insert((list, diagnostic.diagnostic.class())) {
                    let mut admitted = vec![];
                    diagnostic.diagnostic.emit(part, &mut admitted)?;
                    delayed.extend(admitted.into_iter().map(|warning| PositionedWarning {
                        position: diagnostic.position,
                        warning,
                    }));
                }
            }
            // The first unspecified candidate is also authoritative.
            self.first_marker_layouts.entry(list).or_insert(pending.layout);
        }
        for section in sections.iter_mut() {
            for paragraph in &mut section.paragraphs {
                let mut result = Ok(());
                paragraph.for_each_paragraph_mut(|p| {
                    if result.is_ok() {
                        result = self.finalize_table_heights(p, part);
                    }
                });
                result?;
            }
        }
        if !self.pending_table_heights.is_empty() {
            return Err(DocxError::invalid(part, "tbl", "unconsumed table height input"));
        }
        let mut shapes = vec![];
        for (mut delta, number) in std::mem::take(&mut self.pending_shapes) {
            if let Some(id) = number {
                delta.para.projected_list = Some(
                    self.pending_numbers.get(id).and_then(|p| p.resolved).ok_or_else(invalid)?,
                );
            }
            shapes.push(self.para_shape(&delta)?);
        }
        for section in sections.iter_mut() {
            for paragraph in &mut section.paragraphs {
                paragraph
                    .for_each_paragraph_mut(|p| p.para_shape_id = shapes[p.para_shape_id.get()]);
            }
        }
        if self.pending_numbers.iter().any(|p| p.request.is_some() || p.resolved.is_none()) {
            return Err(invalid());
        }
        delayed.sort_by_key(|d| d.position);
        let original = std::mem::take(warnings);
        let mut delayed = delayed.into_iter().peekable();
        for (index, original) in original.into_iter().enumerate() {
            while delayed.peek().is_some_and(|d| d.position.0 <= index) {
                merge_warning(warnings, delayed.next().unwrap().warning)?;
            }
            merge_warning(warnings, original)?;
        }
        for diagnostic in delayed {
            merge_warning(warnings, diagnostic.warning)?;
        }
        Ok(())
    }
}
fn shared_overflow(first: Option<&Option<ListMarkerLayout>>, width: i32) -> Result<bool> {
    let Some(Some(ListMarkerLayout { align, text_start: ListTextStart::FromAnchor(gap), .. })) =
        first
    else {
        return Ok(false);
    };
    let end = match align {
        ListMarkerAlign::Left => i64::from(width) * 2,
        ListMarkerAlign::Center => i64::from(width),
        ListMarkerAlign::Right => 0,
        _ => return Err(marker_arithmetic()),
    };
    Ok(end > i64::from(gap.as_i32()) * 2)
}
fn merge_warning(warnings: &mut Vec<DocxWarning>, warning: DocxWarning) -> Result<()> {
    let key = (warning.code(), warning.loss(), warning.action());
    if let Some(first) = warnings.iter_mut().find(|w| (w.code(), w.loss(), w.action()) == key) {
        let total = first.count().checked_add(warning.count()).ok_or_else(|| {
            DocxError::invalid(
                first.part().unwrap_or("#unknown"),
                first.location().unwrap_or("#unknown"),
                crate::warning::COUNT_OVERFLOW,
            )
        })?;
        *first.count_mut() = total;
    } else {
        warnings.push(warning);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hwpforge_core::{PageSettings, Section};

    // 이것을 실패시키는 것: 지연 필드 경고의 첫 위치/집계 제거, 위치 이동 경계 반전, count overflow 포화.
    #[test]
    fn deferred_field_groups_are_bounded_ordered_and_checked() {
        let mut r = resolver();
        let make = |count| {
            let mut w = Vec::new();
            record(
                &mut w,
                Kind::FieldInstructionOmitted,
                "field_function",
                "use_saved_result",
                || (Some("footer.xml"), Some("fldSimple#3"), "saved"),
            )
            .unwrap();
            let mut warning = w.remove(0);
            *warning.count_mut() = count;
            warning
        };
        r.defer_field_warning((3, 1), make(2)).unwrap();
        r.defer_field_warning((1, 0), make(3)).unwrap();
        assert_eq!(r.field_warnings.len(), 1);
        assert_eq!(r.field_warnings[0].0, (1, 0));
        assert_eq!(r.field_warnings[0].1.count(), 5);
        r.defer_field_warning((4, 2), make(7)).unwrap();
        assert_eq!(r.field_warnings[0].0, (1, 0));
        assert_eq!(r.field_warnings[0].1.count(), 12);
        r.insert_warning_at(1, 0);
        assert_eq!(r.field_warnings[0].0, (2, 0));
        r.insert_warning_at(3, 1);
        assert_eq!(r.field_warnings[0].0, (2, 0));
        assert!(r.defer_field_warning((4, 3), make(u64::MAX)).is_err());
    }

    fn resolver() -> Resolver {
        let levels: String = (0..2).map(|level| format!("<w:lvl w:ilvl='{level}'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%{}.'/></w:lvl>", level+1)).collect();
        let nums: String = [(1,2),(2,3),(3,1)].into_iter().map(|(id,start)| format!("<w:num w:numId='{id}'><w:abstractNumId w:val='1'/><w:lvlOverride w:ilvl='0'><w:startOverride w:val='{start}'/></w:lvlOverride><w:lvlOverride w:ilvl='1'><w:startOverride w:val='{start}'/></w:lvlOverride></w:num>")).collect();
        let xml = format!("<w:numbering xmlns:w='{}'><w:abstractNum w:abstractNumId='1'>{levels}</w:abstractNum>{nums}</w:numbering>",crate::xml::W_NS.1);
        let mut defs = Definitions::default();
        defs.read(
            xml.as_bytes(),
            "numbering.xml",
            "numbering",
            &mut crate::xml::TextBudget::default(),
            &mut vec![],
        )
        .unwrap();
        Resolver::new(defs, false, &mut vec![]).unwrap()
    }

    fn request(
        r: &mut Resolver,
        num: u32,
        level: u8,
        layout: Option<ListMarkerLayout>,
        warnings: &mut Vec<DocxWarning>,
    ) -> usize {
        let para =
            ParaDelta { num_id: Some(num), level: Some(u32::from(level)), ..Default::default() };
        let Some(lists::ObservedList::Number(request)) =
            r.lists.observe(&r.definitions, &mut r.registry, &para, "body", warnings).unwrap()
        else {
            panic!("number request")
        };
        let id = r.pending_numbers.len();
        let pos = r.warning_position(warnings);
        r.pending_numbers.push(PendingNumber::new(request, pos));
        r.note_marker_layout(MarkerGroup::Pending(id, level), layout);
        let mut delta = Delta::default();
        delta.para.projected_marker = layout;
        r.defer_shape(delta, Some(id)).get()
    }

    // 이것을 실패시키는 것: 번호 높이에서 링크 표시 글자를 제외하거나 URL을 측정, 빈 값/개행 처리 변경.
    #[test]
    fn number_ascents_accept_hyperlink_display_text_only() {
        use hwpforge_blueprint::style::PartialCharShape;
        use hwpforge_core::{Control, Run};
        use hwpforge_foundation::CharShapeIndex;
        let mut partial = PartialCharShape::default();
        partial.font = Some("Cambria".into());
        partial.size = Some(HwpUnit::new(1100).unwrap());
        let body = partial.resolve("body").unwrap();
        let mut marker = body.clone();
        marker.size = HwpUnit::new(1600).unwrap();
        for (values, has_text) in [
            (["A", "B"], true),
            (["", "A"], true),
            (["A", ""], true),
            (["A", "\n"], true),
            (["한글", "B"], true),
            (["", ""], false),
            (["\n", ""], false),
        ] {
            let mut p = Paragraph::with_runs(
                values.iter().map(|v| Run::text(*v, CharShapeIndex::new(0))).collect(),
                ParaShapeIndex::new(0),
            );
            p.end_char_shape = Some(CharShapeIndex::new(0));
            let expected = number_ascents(&p, std::slice::from_ref(&body), &marker);
            assert_eq!(expected.is_some(), has_text);
            for (index, value) in values.iter().enumerate() {
                let mut q = p.clone();
                q.runs[index].content = RunContent::Control(Box::new(Control::Hyperlink {
                    text: (*value).into(),
                    url: "https://한글.example/not-display".into(),
                }));
                assert_eq!(number_ascents(&q, std::slice::from_ref(&body), &marker), expected);
            }
        }
    }
    // 이것을 실패시키는 것: exact/atLeast/240 미만/미지 글꼴도 지연하거나 원본 Roman을 미리 제외,
    // 폭 자료 없는 글꼴을 번호 높이 측정에 허용.
    #[test]
    fn only_possible_number_candidates_defer_height() {
        for (format, rule, line, end_font, marker_font, deferred) in [
            ("decimal", 0, 240, "맑은 고딕", "맑은 고딕", true),
            ("upperRoman", 0, 240, "맑은 고딕", "맑은 고딕", true),
            ("decimal", 1, 240, "맑은 고딕", "맑은 고딕", false),
            ("decimal", 2, 320, "맑은 고딕", "맑은 고딕", false),
            ("decimal", 0, 239, "맑은 고딕", "맑은 고딕", false),
            ("bullet", 0, 240, "맑은 고딕", "맑은 고딕", false),
            ("decimal", 0, 240, "바탕", "바탕", false),
            ("decimal", 0, 240, "Unknown", "맑은 고딕", false),
            ("decimal", 0, 240, "맑은 고딕", "Unknown", false),
        ] {
            let mut defs = Definitions::default();
            let mut warnings = vec![];
            for (part, root, xml) in [
                ("styles.xml","styles",format!("<w:styles xmlns:w='{}'><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii='{end_font}' w:hAnsi='{end_font}' w:eastAsia='{end_font}'/><w:sz w:val='28'/></w:rPr></w:rPrDefault></w:docDefaults></w:styles>",crate::xml::W_NS.1)),
                ("numbering.xml","numbering",format!("<w:numbering xmlns:w='{}'><w:abstractNum w:abstractNumId='1'><w:lvl w:ilvl='0'><w:numFmt w:val='{format}'/><w:lvlText w:val='%1.'/><w:rPr><w:rFonts w:ascii='{marker_font}' w:hAnsi='{marker_font}' w:eastAsia='{marker_font}'/><w:sz w:val='32'/></w:rPr></w:lvl></w:abstractNum><w:num w:numId='7'><w:abstractNumId w:val='1'/></w:num></w:numbering>",crate::xml::W_NS.1)),
            ] { defs.read(xml.as_bytes(),part,root,&mut crate::xml::TextBudget::default(),&mut warnings).unwrap(); }
            let mut r = Resolver::new(defs, false, &mut warnings).unwrap();
            let run = r
                .run_input(
                    Delta {
                        char: CharDelta { size: Some(1100), ..Default::default() },
                        ..Default::default()
                    },
                    None,
                )
                .unwrap();
            let mut p = Paragraph::new(ParaShapeIndex::new(0));
            p.add_run(hwpforge_core::Run::text("A", run));
            let direct = Delta {
                para: ParaDelta {
                    num_id: Some(7),
                    line: Some(line),
                    line_rule: Some(rule),
                    ..Default::default()
                },
                ..Default::default()
            };
            let (delta, _, number) = r
                .finish(
                    (&mut p, &[], None, &[], &[]),
                    None,
                    &direct,
                    Some((&Delta::default(), None)),
                    "body",
                    &mut warnings,
                )
                .unwrap();
            assert_eq!(
                number.is_some_and(|id| r.pending_numbers[id].height.is_some()),
                deferred,
                "{format}/{rule}/{line}/{end_font}/{marker_font}"
            );
            // 이것을 실패시키는 것: 등록된 표지 모양의 글꼴·범위 문자열을 문단마다 소유 복제한다.
            if format == "decimal" && deferred {
                let height = r.pending_numbers[number.unwrap()].height.as_ref().unwrap();
                assert!(matches!(height.marker, MarkerShape::Registered(_)));
            }
            if rule == 1 {
                assert_eq!(delta.para.projected_marker_before, 0);
            }
        }
    }

    // 이것을 실패시키는 것: 재료 없는 요청에서 높이를 추정하거나 오류를 반환.
    #[test]
    fn number_request_without_height_material_finalizes_zero() {
        let mut r = resolver();
        let shape = request(&mut r, 1, 0, None, &mut vec![]);
        let mut section = Section::new(PageSettings::a4());
        section.paragraphs.push(Paragraph::new(ParaShapeIndex::new(shape)));
        r.finalize_numbering(&mut [&mut section], "body", &mut vec![]).unwrap();
        assert_eq!(
            r.registry.para_shapes[section.paragraphs[0].para_shape_id.get()].space_before.as_i32(),
            0
        );
    }

    // 이것을 실패시키는 것: 동일 번호 소유자의 두 번째 확정을 허용.
    #[test]
    fn duplicate_number_owner_is_rejected() {
        let mut r = resolver();
        let shape = request(&mut r, 1, 0, None, &mut vec![]);
        let mut section = Section::new(PageSettings::a4());
        section.paragraphs = vec![Paragraph::new(ParaShapeIndex::new(shape)); 2];
        assert!(r.finalize_numbering(&mut [&mut section], "body", &mut vec![]).is_err());
    }

    // 이것을 실패시키는 것: 삽입 위치 보정 누락 또는 같은 위치의 지연 진단을 뒤로 밀기.
    #[test]
    fn inserted_warning_keeps_delayed_diagnostics_between_neighbors() {
        let mut r = resolver();
        let mut warnings = vec![];
        let shape = request(&mut r, 1, 0, None, &mut warnings);
        r.emit_marker(MarkerGroup::Pending(0, 0), MarkerDiagnostic::Indent, "body", &mut warnings)
            .unwrap();
        warn(
            &mut warnings,
            "body",
            "p",
            Kind::ValueApproximated,
            "earlier",
            "approximate",
            "earlier",
        )
        .unwrap();
        r.insert_warning_at(0, 0);
        warn(&mut warnings, "body", "p", Kind::ValueApproximated, "later", "approximate", "later")
            .unwrap();
        let mut section = Section::new(PageSettings::a4());
        section.paragraphs.push(Paragraph::new(ParaShapeIndex::new(shape)));
        r.finalize_numbering(&mut [&mut section], "body", &mut warnings).unwrap();
        assert_eq!(
            warnings.iter().map(DocxWarning::loss).collect::<Vec<_>>(),
            ["earlier", "list_marker_indent", "later"]
        );
    }

    // 이것을 실패시키는 것: 억제 전 후보마다 진단 문자열을 생성.
    #[test]
    fn pending_marker_candidates_allocate_no_diagnostic_strings() {
        let mut r = resolver();
        let mut warnings = vec![];
        let mut section = Section::new(PageSettings::a4());
        crate::warning::take_diagnostic_bytes();
        for _ in 0..1024 {
            let id = request(&mut r, 1, 0, None, &mut warnings);
            r.emit_marker(
                MarkerGroup::Pending(id, 0),
                MarkerDiagnostic::DefaultTab,
                "body",
                &mut warnings,
            )
            .unwrap();
            r.shared_marker_overflow(MarkerGroup::Pending(id, 0), 100, "body", &mut warnings)
                .unwrap();
            section.paragraphs.push(Paragraph::new(ParaShapeIndex::new(id)));
        }
        assert_eq!(crate::warning::take_diagnostic_bytes(), 0);
        assert!(warnings.is_empty());
        r.finalize_numbering(&mut [&mut section], "body", &mut warnings).unwrap();
        assert!(crate::warning::take_diagnostic_bytes() > 0);
        assert_eq!(warnings.len(), 1);
        assert_eq!((warnings[0].loss(), warnings[0].count()), ("list_marker_default_tab", 1));
    }

    // 이것을 실패시키는 것: 미연결 색인을 0번 서식으로 대체하거나 공유 빈 문단을 거부.
    #[test]
    fn unresolved_shapes_fail_while_empty_paragraphs_can_share_a_pending_shape() {
        for index in [usize::MAX, 1, 0] {
            let mut r = resolver();
            r.defer_shape(Delta::default(), None);
            let mut section = Section::new(PageSettings::a4());
            section.paragraphs.push(Paragraph::new(ParaShapeIndex::new(0)));
            section.paragraphs.push(Paragraph::new(ParaShapeIndex::new(index)));
            let result = r.finalize_numbering(&mut [&mut section], "body", &mut vec![]);
            if index == 0 {
                result.unwrap();
                assert_eq!(
                    section.paragraphs[0].para_shape_id,
                    section.paragraphs[1].para_shape_id
                );
            } else {
                assert!(matches!(result, Err(DocxError::Invalid { part, element, detail })
                    if part == "body" && element == "p" && detail == "unresolved paragraph numbering reference"));
            }
        }
    }

    // 이것을 실패시키는 것: 집계할 경고 변형을 번호 진단 두 종류로 한정.
    #[test]
    fn warning_merge_accepts_other_kinds_and_preserves_count_overflow_error() {
        let make = |count| DocxWarning::ContentLost {
            part: Some("body".into()),
            location: Some("p".into()),
            reason: "first".into(),
            count,
            loss: "merge_continuation",
            action: "omit",
        };
        let mut warnings = vec![make(2)];
        merge_warning(&mut warnings, make(3)).unwrap();
        assert_eq!(warnings, vec![make(5)]);
        let error = merge_warning(&mut warnings, make(u64::MAX)).unwrap_err();
        assert!(
            matches!(error, DocxError::Invalid { detail, .. } if detail == "warning count overflow (u64)")
        );
        assert_eq!(warnings, vec![make(5)]);
    }

    fn layout(gap: i32) -> Option<ListMarkerLayout> {
        Some(
            ListMarkerLayout::new(
                ListMarkerAlign::Left,
                ListTextStart::FromAnchor(unit(gap).unwrap()),
            )
            .unwrap(),
        )
    }

    // 이것을 실패시키는 것: 원본 첫 후보 사용, 최초 None 덮어쓰기, 수준 키 누락, 두 넘침 분류 분리.
    #[test]
    fn final_marker_candidates_keep_none_and_shared_overflow_per_level() {
        for (candidates, shared, individual, expected) in [
            ([layout(50), layout(1000), None], true, false, 0),
            ([None, layout(1000), layout(50)], true, false, 2),
            ([layout(50), None, layout(1000)], true, false, 0),
            ([layout(1000), layout(1000), layout(50)], true, true, 2),
        ] {
            let mut r = resolver();
            let mut warnings = vec![];
            for level in 0..2 {
                for (index, candidate) in candidates.iter().enumerate() {
                    let id = request(&mut r, index as u32 + 1, level, *candidate, &mut warnings);
                    let group = MarkerGroup::Pending(id, level);
                    if shared {
                        r.shared_marker_overflow(group, 100, "body", &mut warnings).unwrap();
                    }
                    if individual {
                        r.emit_marker(
                            group,
                            MarkerDiagnostic::Overflow { uncertain: false },
                            "body",
                            &mut warnings,
                        )
                        .unwrap();
                    }
                }
            }
            let mut section = Section::new(PageSettings::a4());
            for id in [2, 0, 1, 5, 3, 4] {
                section.paragraphs.push(Paragraph::new(ParaShapeIndex::new(id)));
            }
            r.finalize_numbering(&mut [&mut section], "body", &mut warnings).unwrap();
            assert_eq!(r.registry.numberings.len(), 1);
            for level in 0..2 {
                assert_eq!(
                    r.first_marker_layouts.get(&lists::ListRef::Number(0, level)),
                    Some(&candidates[2])
                );
                assert_eq!(
                    r.marker_warnings
                        .contains(&(lists::ListRef::Number(0, level), "list_marker_overflow")),
                    expected != 0
                );
            }
            assert_eq!(
                warnings
                    .iter()
                    .filter(|w| w.loss() == "list_marker_overflow")
                    .map(|w| w.count())
                    .sum::<u64>(),
                expected
            );
            for (p, index) in section.paragraphs.iter().zip([2, 0, 1, 2, 0, 1]) {
                assert_eq!(
                    r.registry.para_shapes[p.para_shape_id.get()].list_marker,
                    candidates[index]
                );
            }
        }
    }
}

#[cfg(test)]
mod selected_height_tests {
    use super::*;
    use hwpforge_blueprint::style::{FontFamilyRange, PartialCharShape};
    use hwpforge_core::Run;
    // 이것을 실패시키는 것: 최종 본문 범위표를 무시하거나 번호를 본문 또는 끝 표시 공급자로 대체.
    #[test]
    fn final_number_ascents_read_body_and_marker_ranges_but_not_supplier_ranges() {
        let mut partial = PartialCharShape::default();
        partial.font = Some("맑은 고딕".into());
        partial.size = Some(HwpUnit::new(1000).unwrap());
        let mut body = partial.resolve("body").unwrap();
        body.font_ranges = vec![
            FontFamilyRange::new(0xb6, 0xb6, "Unknown".into()).unwrap(),
            FontFamilyRange::new(0x2013, 0x2013, "Cambria".into()).unwrap(),
        ];
        let mut marker = body.clone();
        marker.size = HwpUnit::new(1600).unwrap();
        marker.font_ranges = vec![FontFamilyRange::new(0x20, 0x7e, "Cambria".into()).unwrap()];
        let p = Paragraph::with_runs(
            vec![Run::text("–", CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        );
        for text in ["1.", "9.", "10.", "99.", "(10)."] {
            assert_eq!(
                number_ascents_placed(
                    &p,
                    std::slice::from_ref(&body),
                    &marker,
                    Some((text, "", ""))
                ),
                Some((950.1953125, 950.1953125, 1520.3125))
            );
        }
        let mut p = p;
        p.end_char_shape = Some(CharShapeIndex::new(0));
        assert_eq!(
            number_ascents_placed(&p, &[body], &marker, Some(("10.", "", ""))),
            Some((950.1953125, 1287.890625, 1520.3125))
        );
    }
    // 이것을 실패시키는 것: 미측정 가족·coverage·face·크기를 승인하거나 서로 다른 표지 가족을 합침.
    #[test]
    fn pending_ranges_reject_unverified_metrics_and_mixed_marker_families() {
        let mut partial = PartialCharShape::default();
        partial.font = Some("맑은 고딕".into());
        partial.size = Some(HwpUnit::new(1000).unwrap());
        let original = partial.resolve("body").unwrap();
        for (family, scalar, bold, italic, vertical, size) in [
            ("Unknown", '–', false, false, VerticalPosition::Normal, 1000),
            ("Calibri", '–', false, false, VerticalPosition::Normal, 1000),
            ("Cambria", '漢', false, false, VerticalPosition::Normal, 1000),
            ("Cambria", '–', true, false, VerticalPosition::Normal, 1000),
            ("Cambria", '–', false, true, VerticalPosition::Normal, 1000),
            ("Cambria", '–', false, false, VerticalPosition::Superscript, 1000),
            ("Cambria", '–', false, false, VerticalPosition::Normal, 0),
        ] {
            let mut shape = original.clone();
            shape.bold = bold;
            shape.italic = italic;
            shape.vertical_position = vertical;
            shape.size = HwpUnit::new(size).unwrap();
            shape.font_ranges =
                vec![FontFamilyRange::new(scalar as u32, scalar as u32, family.into()).unwrap()];
            assert_eq!(selected_font(&shape, scalar), None);
        }
        let p = Paragraph::with_runs(
            vec![Run::text("A", CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        );
        let mut marker = original.clone();
        marker.font_ranges = vec![FontFamilyRange::new(0x31, 0x31, "Cambria".into()).unwrap()];
        assert_eq!(number_ascents_placed(&p, &[original], &marker, Some(("1.", "", ""))), None);
    }
}
