//! Output-only selection of imported paragraph-end formatting.
//! Numbered paragraphs retain the rise supplied by the replaced mark in space before,
//! less Hancom's marker-box growth. In the list ledger's approximation path, the first
//! use supplies the shared head. Later uses retain their requested marker's rise;
//! the existing marker-conflict warning reports that approximation.
use crate::{
    EncodeWarning, HwpxCharShape, HwpxError, HwpxResult, HwpxStyleStore, ParagraphPath, PathSeg,
};
use hwpforge_core::{Document, LayoutProfile, Paragraph, RunContent, Validated};
use hwpforge_foundation::{
    CharShapeIndex, HeadingType, HwpUnit, LineSpacingType, NumberFormatType, ParaShapeIndex,
    VerticalPosition,
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashSet},
};
type Key = (usize, i32);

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
fn body_identity<'a>(
    store: &'a HwpxStyleStore,
    shape: &HwpxCharShape,
    ascii: bool,
) -> Option<(&'a str, i32)> {
    if !plain(shape) {
        return None;
    }
    let refs = &shape.font_ref;
    let latin = font(store, "LATIN", refs.latin.get())?;
    if !ascii {
        for (lang, id) in [
            ("HANGUL", refs.hangul),
            ("HANJA", refs.hanja),
            ("JAPANESE", refs.japanese),
            ("OTHER", refs.other),
            ("SYMBOL", refs.symbol),
            ("USER", refs.user),
        ] {
            if font(store, lang, id.get())? != latin {
                return None;
            }
        }
    }
    crate::word_line_spacing::font_metrics(latin)?;
    Some((latin, shape.height.as_i32()))
}
fn numbered(
    p: &Paragraph,
    store: &HwpxStyleStore,
    profile: LayoutProfile,
    in_body: bool,
) -> Option<(CharShapeIndex, i32)> {
    if !in_body || !store.imported_paragraph_marks || profile != LayoutProfile::WordCompatible {
        return None;
    }
    let para = store.para_shape(p.para_shape_id).ok()?;
    let position = u32::try_from(p.para_shape_id.get()).ok()?;
    let original = *store.imported_percentages.get(&position)?;
    if para.heading_type != HeadingType::Number
        || para.line_spacing_type != LineSpacingType::Percentage
        || original < 100.0
        || original.round() != f64::from(para.line_spacing)
    {
        return None;
    }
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
    let marker_id = store.list_marker_layouts.get(&position)?.char_shape?;
    let marker = store.char_shape(marker_id).ok()?;
    if !plain(marker) {
        return None;
    }
    let marker_metrics =
        crate::word_line_spacing::font_metrics(font(store, "LATIN", marker.font_ref.latin.get())?)?;
    let end = replacement(p, store).ok()??;
    if Some(end) == p.end_char_shape {
        return None;
    }
    let mut ascii = true;
    let mut has_text = false;
    for run in &p.runs {
        let RunContent::Text(text) = &run.content else {
            return None;
        };
        for c in text.chars().filter(|c| *c != '\n') {
            has_text = true;
            ascii &= (' '..='~').contains(&c);
        }
    }
    if !has_text {
        return None;
    }
    // A newline-only run participates with its Latin shape just like a run
    // containing "\nB". Uniform identity makes the empty first-line supplier
    // agree with the body; a wholly textless fragment was rejected above.
    let mut identity = None;
    for run in &p.runs {
        let text = run.content.as_text()?;
        if text.is_empty() {
            continue;
        }
        let current = body_identity(store, store.char_shape(run.char_shape_id).ok()?, ascii)?;
        if identity.is_some_and(|previous| previous != current) {
            return None;
        }
        identity = Some(current);
    }
    let (family, size) = identity?;
    let metrics = crate::word_line_spacing::font_metrics(family)?;
    // The scriptless end uses Latin. Replacement compatibility guarantees
    // its face equals the body; an absent end cannot request replacement.
    let mark_size = store.char_shape(p.end_char_shape?).ok()?.height.as_i32();
    let rise =
        (metrics.word_ascent(mark_size).min(marker_metrics.word_ascent(marker.height.as_i32()))
            - metrics.word_ascent(size))
        .max(0.0);
    let grow = f64::from(para.line_spacing) / 100.0
        * (f64::from(marker.height.as_i32()) - f64::from(size) * metrics.hancom_height / 2048.0)
            .max(0.0);
    let before = (rise - grow).max(0.0).round();
    if before > f64::from(HwpUnit::MAX_VALUE) {
        return None;
    }
    let before = before as i32;
    let (source, unit) = crate::paragraph_measure::parts(para.spacing_before);
    if unit != "HWPUNIT" {
        return None;
    }
    HwpUnit::new(source.checked_add(before)?).ok()?;
    Some((end, before))
}
fn selection(
    p: &Paragraph,
    store: &HwpxStyleStore,
    profile: LayoutProfile,
    path: &[PathSeg],
) -> HwpxResult<(Option<CharShapeIndex>, Option<Key>)> {
    if let Some((end, before)) =
        numbered(p, store, profile, crate::word_line_spacing::body_scope(path))
    {
        Ok((Some(end), (before > 0).then_some((p.para_shape_id.get(), before))))
    } else {
        Ok((output_end_char_shape(p, store, profile)?, None))
    }
}
fn invalid(detail: &str) -> HwpxError {
    HwpxError::InvalidStructure { detail: detail.into() }
}
pub(crate) struct Projection<'a> {
    store: &'a HwpxStyleStore,
    profile: LayoutProfile,
    prepared: HashSet<Vec<PathSeg>>,
    emitted: HashSet<Vec<PathSeg>>,
    first: Option<ParagraphPath>,
    count: u64,
    definitions: BTreeMap<Key, usize>,
    emitted_keys: BTreeSet<Key>,
}
impl Projection<'_> {
    pub(crate) fn changed(&self) -> bool {
        !self.prepared.is_empty()
    }
    pub(crate) fn output_id(
        &mut self,
        p: &Paragraph,
        path: &[PathSeg],
    ) -> HwpxResult<Option<CharShapeIndex>> {
        let (id, _) = selection(p, self.store, self.profile, path)?;
        if id != p.end_char_shape {
            if !self.emitted.insert(path.to_vec()) {
                return Err(invalid("Paragraph-end mark emitted more than once"));
            }
            self.count = self
                .count
                .checked_add(1)
                .ok_or_else(|| invalid("Paragraph-end mark count overflow"))?;
            if self.first.is_none() {
                self.first = Some(ParagraphPath(path.to_vec()));
            }
        }
        Ok(id)
    }
    pub(crate) fn paragraph_shape(
        &mut self,
        p: &Paragraph,
        path: &[PathSeg],
    ) -> HwpxResult<Option<ParaShapeIndex>> {
        let (_, key) = selection(p, self.store, self.profile, path)?;
        let Some(key) = key else { return Ok(None) };
        let id = self
            .definitions
            .get(&key)
            .copied()
            .ok_or_else(|| invalid("Missing numbered paragraph projection"))?;
        self.emitted_keys.insert(key);
        Ok(Some(ParaShapeIndex::new(id)))
    }
    pub(crate) fn finish(&self) -> HwpxResult<()> {
        if self.definitions.keys().copied().collect::<BTreeSet<_>>() != self.emitted_keys
            || self.prepared != self.emitted
            || u64::try_from(self.emitted.len()).ok() != Some(self.count)
        {
            return Err(invalid("Paragraph-end mark preparation and emission disagree"));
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
) -> HwpxResult<(Cow<'a, HwpxStyleStore>, Projection<'a>)> {
    let mut result = Projection {
        store,
        profile: document.layout_profile(),
        prepared: HashSet::new(),
        emitted: HashSet::new(),
        first: None,
        count: 0,
        definitions: BTreeMap::new(),
        emitted_keys: BTreeSet::new(),
    };
    if !store.imported_paragraph_marks {
        return Ok((Cow::Borrowed(store), result));
    }
    let mut visitor = Visitor { result: &mut result, store, profile: document.layout_profile() };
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
    let mut output = Cow::Borrowed(store);
    for (&(position, before), target) in &mut result.definitions {
        let mut shape = store.para_shape(ParaShapeIndex::new(position))?.clone();
        let (source, _) = crate::paragraph_measure::parts(shape.spacing_before);
        shape.spacing_before = hwpforge_core::ParagraphMeasure::from_hwp_unit(HwpUnit::new(
            source
                .checked_add(before)
                .ok_or_else(|| invalid("Numbered paragraph spacing overflow"))?,
        )?);
        let id = output.to_mut().push_para_shape(shape).get();
        let source = u32::try_from(position).map_err(|_| invalid("Paragraph position overflow"))?;
        let target_id = u32::try_from(id).map_err(|_| invalid("Paragraph position overflow"))?;
        if let Some(layout) = store.list_marker_layouts.get(&source) {
            output.to_mut().list_marker_layouts.insert(target_id, *layout);
        }
        if let Some(auto) = store.header_fidelity.auto_spacing.get(&source) {
            output.to_mut().header_fidelity.auto_spacing.insert(target_id, *auto);
        }
        *target = id;
    }
    Ok((output, result))
}
struct Visitor<'a, 's> {
    result: &'a mut Projection<'s>,
    store: &'s HwpxStyleStore,
    profile: LayoutProfile,
}
impl Visitor<'_, '_> {
    fn paragraphs(
        &mut self,
        paragraphs: &[Paragraph],
        path: &mut Vec<PathSeg>,
        body: bool,
    ) -> HwpxResult<()> {
        for (i, p) in paragraphs.iter().enumerate() {
            path.push(if body { PathSeg::BodyParagraph(i) } else { PathSeg::NestedParagraph(i) });
            let (end, key) = selection(p, self.store, self.profile, path)?;
            if let Some(key) = key {
                self.result.definitions.entry(key).or_insert(0);
            }
            if end != p.end_char_shape && !self.result.prepared.insert(path.clone()) {
                return Err(invalid("Paragraph-end mark prepared more than once"));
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
                            self.caption(c, path)?;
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
                            self.caption(c, path)?;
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
        c: &hwpforge_core::caption::Caption,
        path: &mut Vec<PathSeg>,
    ) -> HwpxResult<()> {
        path.push(PathSeg::Caption);
        self.paragraphs(&c.paragraphs, path, false)?;
        path.pop();
        Ok(())
    }
    fn control(
        &mut self,
        c: &hwpforge_core::control::Control,
        path: &mut Vec<PathSeg>,
    ) -> HwpxResult<()> {
        use hwpforge_core::control::{Control, GroupChild};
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
                    self.caption(c, path)?;
                }
            }
            Control::Rect { caption, .. }
            | Control::Line { caption, .. }
            | Control::Arc { caption, .. }
            | Control::Curve { caption, .. }
            | Control::ConnectLine { caption, .. } => {
                if let Some(c) = caption {
                    self.caption(c, path)?;
                }
            }
            Control::FieldBoundary { boundary }
                if crate::encoder::section::field_boundary_is_encodable(boundary) =>
            {
                if let hwpforge_core::control::FieldBoundary::Start(start) = boundary {
                    if let Some(content) = &start.annotation {
                        path.push(PathSeg::Memo);
                        self.paragraphs(content, path, false)?;
                        path.pop();
                    }
                }
            }
            Control::Memo { content, .. } => {
                path.push(PathSeg::Memo);
                self.paragraphs(content, path, false)?;
                path.pop();
            }
            Control::Group { children, .. } => {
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
                                self.caption(c, path)?;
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
        Ok(())
    }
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
    fn projection(s: &HwpxStyleStore, paths: Vec<Vec<PathSeg>>) -> Projection<'_> {
        Projection {
            store: s,
            profile: LayoutProfile::WordCompatible,
            prepared: paths.into_iter().collect(),
            emitted: HashSet::new(),
            first: None,
            count: 0,
            definitions: BTreeMap::new(),
            emitted_keys: BTreeSet::new(),
        }
    }
    // 이것을 실패시키는 것: 집합 비교를 개수 비교로 축소, 검증 삭제, 중복 은폐, checked count를 포화 처리.
    #[test]
    fn preparation_requires_identical_paths_and_exactly_once_emission() {
        let (p, s) = fixture();
        let a = vec![PathSeg::Section(0), PathSeg::BodyParagraph(0)];
        let b = vec![PathSeg::Section(0), PathSeg::BodyParagraph(1)];
        let mut plan = projection(&s, vec![a.clone()]);
        assert!(plan.finish().is_err());
        plan.output_id(&p, &b).unwrap();
        assert!(plan.finish().is_err());
        let mut plan = projection(&s, vec![]);
        plan.output_id(&p, &a).unwrap();
        assert!(plan.finish().is_err());
        let mut plan = projection(&s, vec![a.clone(), b.clone()]);
        plan.output_id(&p, &a).unwrap();
        plan.output_id(&p, &b).unwrap();
        plan.finish().unwrap();
        assert_eq!(plan.count, 2);
        assert_eq!(plan.first, Some(ParagraphPath(a.clone())));
        assert!(plan.output_id(&p, &a).is_err());
        let mut plan = projection(&s, vec![a.clone()]);
        plan.count = u64::MAX;
        assert!(plan.output_id(&p, &a).is_err());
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
        let mut plan = projection(&s, vec![]);
        let group = Control::Group {
            children: vec![GroupChild::Shape(Control::footnote(vec![p.clone()]))],
            width: HwpUnit::new(10000).unwrap(),
            height: HwpUnit::new(10000).unwrap(),
            frame: ObjectFrame::new(),
            placement: None,
            inst_id: None,
        };
        let mut visitor =
            Visitor { result: &mut plan, store: &s, profile: LayoutProfile::WordCompatible };
        visitor.control(&group, &mut vec![PathSeg::Section(0)]).unwrap();
        assert!(!plan.changed());
        assert_eq!(plan.count, 0);
        let mut visitor =
            Visitor { result: &mut plan, store: &s, profile: LayoutProfile::WordCompatible };
        let mut path = vec![PathSeg::Section(0)];
        visitor.paragraphs(std::slice::from_ref(&p), &mut path, true).unwrap();
        assert!(visitor.paragraphs(&[p], &mut path, true).is_err());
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
        for ((source, _), target) in &plan.definitions {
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
            plan.paragraph_shape(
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
        assert_eq!(
            numbered(&p, &s, LayoutProfile::WordCompatible, true),
            Some((CharShapeIndex::new(0), 0))
        );
    }
}
