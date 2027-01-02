//! Conservative output-width proof for measured mixed text. No source-loss state is needed.
use super::{font_metrics, mixed_percentage, source_percentage, FontMetrics};
use crate::{HwpxCharShape, HwpxStyleStore, PathSeg};
use hwpforge_core::{Document, Paragraph, RunContent, Section, Validated};
use hwpforge_foundation::{Alignment, CharShapeIndex, HwpUnit, TextDirection};

fn advance(family: &str, c: char) -> Option<u64> {
    let row = match family {
        "Cambria" => 0,
        "Calibri" => 1,
        "맑은 고딕" | "Malgun Gothic" => 2,
        _ => return None,
    };
    let column = match c {
        ' ' => 0,
        '0'..='9' => 1,
        'A'..='Z' => 2,
        'a'..='z' => 3,
        '!'..='~' => 4,
        // Word's uppercase ß expands to two scalars; the single-glyph bound cannot cover it.
        'ß' => return None,
        '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{f6}' | '\u{f8}'..='\u{ff}' => 5,
        '\u{ac00}'..='\u{d7a3}' => 6,
        _ => return None,
    };
    let value = super::WIDTH_BOUNDS[row][column];
    (value > 0).then_some(value)
}
fn ceil_product(size: u64, value: u64, divisor: u64) -> Option<u64> {
    size.checked_mul(value)?.checked_add(divisor - 1).map(|n| n / divisor)
}
fn fits(width: u64, available: u64) -> Option<bool> {
    Some(width.checked_add(100)?.checked_mul(4)? <= available.checked_mul(3)?)
}
fn ordinary(shape: &HwpxCharShape, store: &HwpxStyleStore) -> Option<()> {
    let border = store.border_fill(shape.border_fill_id.unwrap_or(2)).ok()?;
    // Compare the definition, not its ID: an edited default border can have ink too.
    let mut border = border.clone();
    border.id = 2;
    if border != crate::style_store::HwpxBorderFill::default_char_background() {
        return None;
    }
    let mut normalized = shape.clone();
    normalized.font_ref = Default::default();
    normalized.height = HwpUnit::new(1000).ok()?;
    normalized.text_color = Default::default();
    normalized.border_fill_id = None;
    // The space bound is at least half an em and covers either useFontSpace value.
    normalized.use_font_space = false;
    (shape.height.as_i32() > 0 && normalized == HwpxCharShape::default()).then_some(())
}
#[derive(Default, Clone)]
struct Line {
    ascent: u64,
    descent: u64,
    height: u64,
    baseline: Option<(u64, u64)>,
    width: u64,
    ink: bool,
}
impl Line {
    fn observe(&mut self, size: u64, metrics: FontMetrics) -> Option<()> {
        // A common factor of twenty keeps the expanded face's 3/20 extra exact.
        let a = metrics.ascent as u64;
        let d = metrics.descent as u64;
        let extra = if metrics.expanded { (a + d).checked_mul(3)? } else { 0 };
        self.ascent = self.ascent.max(size.checked_mul(a.checked_mul(20)?.checked_add(extra)?)?);
        self.descent = self.descent.max(size.checked_mul(d.checked_mul(20)?.checked_add(extra)?)?);
        let height = size.checked_mul(metrics.hancom_height as u64)?.checked_mul(20)?;
        let baseline =
            metrics.alignment.map(|m| (size * m.baseline as u64, m.reference_size as u64));
        if height == self.height && self.baseline != baseline {
            return None;
        }
        if height > self.height {
            self.height = height;
            self.baseline = baseline;
        }
        Some(())
    }
    fn word(&self) -> Option<u64> {
        self.ascent.checked_add(self.descent)
    }
    fn baseline_at(&self, percent: i32) -> Option<f64> {
        if percent < 100 {
            Some(0.8 * f64::from(percent) * self.height as f64 / (100.0 * 40960.0))
        } else {
            let (n, d) = self.baseline?;
            Some(n as f64 / d as f64)
        }
    }
}
fn same_ratio(a: (u128, u128), b: (u128, u128)) -> Option<bool> {
    Some(a.0.checked_mul(b.1)? == b.0.checked_mul(a.1)?)
}
fn percentage(lines: &[Line], original: f64, current: i32) -> Option<i32> {
    let first = lines.first()?;
    let ratio = (first.word()? as u128, first.height as u128);
    let q = mixed_percentage(original, ratio.0 as f64, ratio.1 as f64, current)?;
    let (mut word_y, mut old_y, mut new_y) = (0.0, 0.0, 0.0);
    for line in lines {
        if !line.ink || !same_ratio(ratio, (line.word()? as u128, line.height as u128))? {
            return None;
        }
        let word = original * line.word()? as f64 / (100.0 * 40960.0);
        let old = f64::from(current) * line.height as f64 / (100.0 * 40960.0);
        let new = f64::from(q) * line.height as f64 / (100.0 * 40960.0);
        let target = word_y + line.ascent as f64 / 40960.0;
        // Equal exact ratios scale the strict advance improvement checked above.
        if (new_y + line.baseline_at(q)? - target).abs()
            > (old_y + line.baseline_at(current)? - target).abs()
        {
            return None;
        }
        word_y += word;
        old_y += old;
        new_y += new;
    }
    Some(q)
}
fn family<'a>(store: &'a HwpxStyleStore, shape: &HwpxCharShape, c: char) -> Option<&'a str> {
    let (lang, id) = if matches!(c, '\u{ac00}'..='\u{d7a3}') {
        ("HANGUL", shape.font_ref.hangul)
    } else {
        ("LATIN", shape.font_ref.latin)
    };
    let font = store.language_font(lang, id.get())?;
    // Widths describe the measured regular TrueType faces with basic output definitions.
    if !matches!(font.font_type, None | Some(crate::style_store::HwpxFontType::Ttf))
        || font.substitute.is_some()
        || font.type_info.is_some()
    {
        return None;
    }
    Some(font.face_name.as_str())
}
/// Uses only emitted shapes and placement, leaving all other decisions untouched.
pub(crate) fn candidate(
    p: &Paragraph,
    store: &HwpxStyleStore,
    end: Option<CharShapeIndex>,
    available: u64,
    fonts: Option<(&crate::font_placement::Projection, &[PathSeg])>,
) -> Option<i32> {
    let original = source_percentage(p, store)?;
    let para = store.para_shape(p.para_shape_id).ok()?;
    if original < 100.0 {
        return None;
    }
    let mut lines = vec![Line::default()];
    let mut suppliers = Vec::new();
    let mut previous = None;
    let auto = store.header_fidelity.auto_spacing.get(&(p.para_shape_id.get() as u32));
    let auto_off = matches!(auto, Some(Some([0, 0])));
    for (index, run) in p.runs.iter().enumerate() {
        let RunContent::Text(text) = &run.content else { return None };
        let shape = store.char_shape(run.char_shape_id).ok()?;
        ordinary(shape, store)?;
        let rows = fonts.and_then(|(projection, path)| {
            let mut key = path.to_vec();
            key.push(PathSeg::Run(index));
            projection.placements(&key)
        });
        for (offset, c) in text.char_indices() {
            if c == '\n' {
                lines.push(Line::default());
                suppliers.clear();
                previous = None;
                continue;
            }
            let mut emitted = shape.clone();
            // Placement rows tile the run in order, so the row holding this offset
            // is found by its end without scanning the rows before it.
            let row = rows.and_then(|rows| {
                rows.get(rows.partition_point(|r| {
                    crate::work::tick();
                    r.end <= offset
                }))
            });
            if let Some(row) = row {
                // Unchanged rows assign the original Latin slot; assigning it again is harmless.
                crate::font_slots::set(&mut emitted.font_ref, row.slot, row.family);
            }
            let family = family(store, &emitted, c)?;
            let width = advance(family, c)?;
            let hangul = matches!(c, '\u{ac00}'..='\u{d7a3}');
            let latin = c.is_ascii_alphanumeric()
                || matches!(c, '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{f6}' | '\u{f8}'..='\u{ff}');
            if !auto_off && previous.is_some_and(|(h, l)| (h && latin) || (l && hangul)) {
                return None;
            }
            previous = Some((hangul, latin));
            let size = u64::try_from(emitted.height.as_i32()).ok()?;
            let line = lines.last_mut()?;
            line.observe(size, font_metrics(family)?)?;
            // WordNominal adds the spacing-rounding allowance to Hancom's upper
            // bound, so this single sum also bounds max(Hancom, WordNominal).
            line.width = line
                .width
                .checked_add(ceil_product(size, width, 2048)?)?
                .checked_add(ceil_product(size, 1, 200)?)?;
            if !fits(line.width, available)? {
                return None;
            }
            if c != ' ' {
                line.ink = true;
                suppliers.push(emitted);
            }
        }
    }
    // Word ignores the paragraph mark's size on a line containing glyphs, while
    // Hancom counts it. Its emitted shape must already supply a nonspace glyph
    // on the last proved line; equal definitions may have different IDs.
    if let Some(end) = end {
        if !suppliers.iter().any(|shape| Some(shape) == store.char_shape(end).ok()) {
            return None;
        }
    }
    percentage(&lines, original, para.line_spacing)
}

// Only default paragraph effects are admitted. Both wire branches encode these
// semantic distances; the legacy packed unit bit is not another distance.
// Negative margins never enlarge the proved width.
fn paragraph_width(p: &Paragraph, store: &HwpxStyleStore, width: u64) -> Option<u64> {
    let para = store.para_shape(p.para_shape_id).ok()?;
    let mut normal = para.clone();
    normal.alignment = Alignment::Left;
    normal.line_spacing = 160;
    normal.margin_left = crate::HwpxParaShape::default().margin_left;
    normal.margin_right = crate::HwpxParaShape::default().margin_right;
    normal.indent = crate::HwpxParaShape::default().indent;
    normal.spacing_before = crate::HwpxParaShape::default().spacing_before;
    normal.spacing_after = crate::HwpxParaShape::default().spacing_after;
    // Page retention controls affect pagination, not the one-line width bound.
    normal.keep_with_next = false;
    normal.keep_lines_together = false;
    normal.widow_orphan = true;
    if !matches!(para.alignment, Alignment::Left | Alignment::Center | Alignment::Right)
        || normal != crate::HwpxParaShape::default()
    {
        return None;
    }
    let mut available = width;
    for margin in [para.margin_left, para.margin_right, para.indent] {
        let (value, unit) = crate::paragraph_measure::parts(margin);
        if unit != "HWPUNIT" {
            return None;
        }
        available = available.checked_sub(u64::try_from(value.max(0)).ok()?)?;
    }
    Some(available)
}
fn flow(paragraphs: &[Paragraph]) -> bool {
    paragraphs.iter().flat_map(|p| &p.runs).all(|run| {
        crate::work::tick();
        match &run.content {
            RunContent::Text(_) => true,
            RunContent::Table(table) => {
                table.placement.clone().unwrap_or_else(crate::encoder::table_default_placement)
                    == crate::encoder::table_default_placement()
                    && table.rows.iter().flat_map(|r| &r.cells).all(|c| flow(&c.paragraphs))
            }
            _ => false,
        }
    })
}
/// The document-wide half of the width proof. Nothing here depends on the
/// paragraph, so one preparation settles it once for every paragraph.
pub(crate) struct Scope<'a>(Option<&'a Section>);
impl<'a> Scope<'a> {
    pub(crate) fn new(document: &'a Document<Validated>) -> Self {
        let [section] = document.sections() else { return Self(None) };
        let admitted = section.text_direction == TextDirection::Horizontal
            && section.column_settings.is_none()
            && section.page_border_fills.is_none()
            && section.headers.iter().chain(&section.footers).all(|h| flow(&h.paragraphs))
            && section.master_pages.iter().flatten().all(|m| flow(&m.paragraphs))
            && flow(&section.paragraphs);
        Self(admitted.then_some(section))
    }
    /// Resolves body or unnested cell width from the same final table-margin plan as emission.
    pub(crate) fn available(
        &self,
        p: &Paragraph,
        path: &[PathSeg],
        store: &HwpxStyleStore,
        tables: &crate::word_table_border_space::Projection,
    ) -> Option<u64> {
        let section = self.0?;
        let width = match path {
            [PathSeg::Section(0), PathSeg::BodyParagraph(_)] => {
                let page = &section.page_settings;
                // NARROWLY rotates the page in Hancom, but emission only preserves its
                // dimensions and margins; the rotated body width is not established here.
                if page.landscape {
                    return None;
                }
                let mut width = i64::from(page.width.as_i32());
                for margin in [page.margin_left, page.margin_right, page.gutter] {
                    width = width.checked_sub(i64::from(margin.as_i32().max(0)))?;
                }
                u64::try_from(width).ok()?
            }
            [PathSeg::Section(0), PathSeg::BodyParagraph(pi), PathSeg::Run(ri), PathSeg::TableCell { row, cell }, PathSeg::NestedParagraph(_)] =>
            {
                let RunContent::Table(table) = &section.paragraphs.get(*pi)?.runs.get(*ri)?.content
                else {
                    return None;
                };
                let cell_value = table.rows.get(*row)?.cells.get(*cell)?;
                if (cell_value.col_span, cell_value.row_span) != (1, 1)
                    || cell_value.line_wrap != hwpforge_core::table::CellLineWrap::Break
                    || !table.cell_zones.is_empty()
                    || table.cell_spacing.is_some_and(|space| space != HwpUnit::ZERO)
                {
                    return None;
                }
                let margin = tables.width_margin(&path[..3], (*row, *cell), table, store)?;
                let default = &crate::encoder::section::DEFAULT_CELL_MARGIN;
                let (left, right) = margin
                    .map_or((default.left, default.right), |m| (m.left.as_i32(), m.right.as_i32()));
                let width = i64::from(cell_value.width.as_i32())
                    - i64::from(left.max(0))
                    - i64::from(right.max(0));
                u64::try_from(width).ok()?
            }
            _ => return None,
        };
        paragraph_width(p, store, width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // 이것을 실패시키는 것: 75% 등호/1pt 여유/위로 반올림/checked 산술을 제거.
    #[test]
    fn bounded_width_rounding_threshold_and_overflow() {
        assert_eq!(ceil_product(2000, 1887, 2048), Some(1843));
        assert_eq!(ceil_product(1100, 1, 200), Some(6));
        assert_eq!(ceil_product(1000, 1, 200), Some(5));
        assert_eq!(ceil_product(u64::MAX, 2, 2048), None);
        assert_eq!(ceil_product(u64::MAX / 2 + 1, 2, 2048), None);
        assert_eq!(ceil_product(u64::MAX, 1, 2048), None);
        assert_eq!(fits(9284, 12511), Some(false));
        assert_eq!(fits(9284, 12512), Some(true));
        assert_eq!(fits(9284, 12513), Some(true));
        assert_eq!(fits(u64::MAX, 1000), None);
        assert_eq!(fits(u64::MAX / 4, 1000), None);
        assert_eq!(fits(1000, u64::MAX), None);
        assert_eq!(same_ratio((u128::MAX, 2), (1, 2)), None);
        assert_eq!(same_ratio((1, u128::MAX), (2, 2)), None);
    }
    // 이것을 실패시키는 것: 대소문자 범위 최대/가족 표/Latin-1 경계/ß 거부를 변경.
    #[test]
    fn bounded_width_case_ranges_and_unsupported_scalars() {
        for (font, upper, punctuation, latin) in [
            ("Cambria", 1887, 1822, 1774),
            ("Calibri", 1822, 1831, 1583),
            ("맑은 고딕", 1953, 2006, 1797),
            ("Malgun Gothic", 1953, 2006, 1797),
        ] {
            for c in ['A', 'Z', 'a', 'z', 'i'] {
                assert_eq!(advance(font, c), Some(upper));
            }
            for c in ['!', '/', ':', '@', '[', '`', '{', '~'] {
                assert_eq!(advance(font, c), Some(punctuation));
            }
            for c in ['À', 'Ö', 'Ø', 'Þ', 'à', 'ö', 'ø', 'ÿ'] {
                assert_eq!(advance(font, c), Some(latin));
            }
            for c in ['ß', '\u{bf}', '×', '÷', '\u{100}', '\t', '\r', '\u{301}', '😀'] {
                assert_eq!(advance(font, c), None);
            }
            assert_eq!(advance(font, ' '), Some(1024));
        }
        for (f, digit) in [("Cambria", 1134), ("Calibri", 1038), ("맑은 고딕", 1128)] {
            for c in ['0', '9'] {
                assert_eq!(advance(f, c), Some(digit));
            }
        }
        assert_eq!(advance("Cambria", '가'), None);
        assert_eq!(advance("Calibri", '가'), None);
        assert_eq!(advance("맑은 고딕", '\u{ac00}'), Some(2048));
        assert_eq!(advance("맑은 고딕", '\u{d7a3}'), Some(2048));
        assert_eq!(advance("맑은 고딕", '\u{d7a4}'), None);
        assert_eq!(advance("Other", 'a'), None);
    }
    pub(super) fn cross(big: u64, small: u64) -> Line {
        let mut line = Line { ink: true, ..Default::default() };
        line.observe(big, font_metrics("Cambria").unwrap()).unwrap();
        line.observe(small, font_metrics("맑은 고딕").unwrap()).unwrap();
        line
    }
    // 이것을 실패시키는 것: 정확한 W/H 대신 반올림 q 비교, expanded 3/20 제거, H 동률/미측정 b 수용.
    #[test]
    fn bounded_common_ratio_and_baseline_suppliers() {
        assert_eq!(percentage(&[cross(1600, 1100)], 100., 100), Some(93));
        assert_eq!(percentage(&[cross(2000, 900)], 100.4, 100), Some(88));
        assert_eq!(percentage(&[cross(2000, 900)], 259. / 240. * 100., 108), Some(94));
        assert_eq!(
            percentage(&[cross(2000, 900), cross(1000, 450), cross(2000, 900)], 115., 115),
            Some(100)
        );
        let (a, b) = (cross(2000, 1010), cross(2000, 1011));
        assert_eq!(percentage(std::slice::from_ref(&a), 100., 100), Some(87));
        assert_eq!(percentage(std::slice::from_ref(&b), 100., 100), Some(87));
        assert_eq!(percentage(&[a, b], 100., 100), None);
        let mut line = Line::default();
        line.observe(984, font_metrics("Cambria").unwrap()).unwrap();
        line.observe(984, font_metrics("Cambria").unwrap()).unwrap();
        assert_eq!(line.observe(918, font_metrics("Calibri").unwrap()), None);
        let mut unknown = Line { ink: true, ..Default::default() };
        unknown.observe(1000, font_metrics("맑은 고딕").unwrap()).unwrap();
        assert_eq!(percentage(&[unknown], 1000., 1000), None);
    }
    // 이것을 실패시키는 것: 첫 줄만 확인하거나 문단 내 누적 진행/기준선 비악화 검사를 생략.
    #[test]
    fn bounded_baseline_checks_every_absolute_line() {
        let first = Line {
            ascent: 7 * 40960,
            descent: 71270,
            height: 10 * 40960,
            baseline: Some((9, 1)),
            ink: true,
            ..Default::default()
        };
        let mut second = first.clone();
        second.baseline = Some((574, 100));
        assert_eq!(percentage(std::slice::from_ref(&first), 100., 100), Some(87));
        assert_eq!(percentage(std::slice::from_ref(&second), 100., 100), Some(87));
        assert_eq!(percentage(&[first, second], 100., 100), None);
        assert_eq!(percentage(&[Line::default()], 100., 100), None);
    }
}

#[cfg(test)]
mod admission_tests {
    use super::*;
    use hwpforge_core::Run;
    use hwpforge_foundation::FontIndex;
    fn fixture() -> (Paragraph, HwpxStyleStore) {
        let mut store = HwpxStyleStore::with_default_fonts("Cambria");
        store.push_border_fill(crate::style_store::HwpxBorderFill::default_page_border());
        store.push_border_fill(crate::style_store::HwpxBorderFill::default_char_background());
        store.push_font(crate::HwpxFont::new(1, "맑은 고딕", "HANGUL"));
        let big = store.push_char_shape(HwpxCharShape {
            height: HwpUnit::new(2000).unwrap(),
            ..Default::default()
        });
        let mut small = HwpxCharShape { height: HwpUnit::new(900).unwrap(), ..Default::default() };
        small.font_ref.hangul = FontIndex::new(1);
        let small = store.push_char_shape(small);
        let pid =
            store.push_para_shape(crate::HwpxParaShape { line_spacing: 100, ..Default::default() });
        store.imported_percentages.insert(pid.get() as u32, 100.);
        let mut p =
            Paragraph::with_runs(vec![Run::text("Abc ", big), Run::text("가나다", small)], pid);
        p.end_char_shape = Some(small);
        (p, store)
    }
    // 이것을 실패시키는 것: 본문 폭 계산에서 가로 쪽 거부 분기를 제거.
    #[test]
    fn bounded_body_width_rejects_landscape() {
        for landscape in [false, true] {
            let (p, store) = fixture();
            let page =
                hwpforge_core::PageSettings { landscape, ..hwpforge_core::PageSettings::a4() };
            let expected = u64::try_from(
                page.width.as_i32() - page.margin_left.as_i32() - page.margin_right.as_i32(),
            )
            .unwrap();
            let mut doc = Document::new();
            doc.add_section(hwpforge_core::Section::with_paragraphs(vec![p.clone()], page));
            let doc = doc.validate().unwrap();
            let tables = crate::word_table_border_space::prepare(&doc, &store).unwrap();
            let width = Scope::new(&doc).available(
                &p,
                &[PathSeg::Section(0), PathSeg::BodyParagraph(0)],
                &store,
                &tables,
            );
            assert_eq!(width, if landscape { None } else { Some(expected) });
            assert_eq!(
                width.and_then(|w| candidate(&p, &store, p.end_char_shape, w, None)),
                if landscape { None } else { Some(87) }
            );
        }
    }
    // 이것을 실패시키는 것: 문서 전체 판정(Scope::new)을 문단마다 다시 계산.
    #[test]
    fn bounded_document_scope_is_walked_once_per_preparation() {
        for count in [4, 8] {
            let (p, store) = fixture();
            let mut doc = Document::new();
            doc.set_layout_profile(hwpforge_core::LayoutProfile::WordCompatible);
            doc.add_section(hwpforge_core::Section::with_paragraphs(
                vec![p; count],
                hwpforge_core::PageSettings::a4(),
            ));
            let doc = doc.validate().unwrap();
            crate::work::WORK.set(0);
            let (output, _) = crate::word_paragraph_mark::prepare(&doc, &store).unwrap();
            // Each paragraph holds two runs, and every paragraph took the bounded spacing.
            assert_eq!(crate::work::WORK.get(), 2 * count);
            assert_eq!(output.para_shape_count(), store.para_shape_count() + 1);
        }
    }
    // 이것을 실패시키는 것: 문단별 원본 배수 권한/100% 하한/실제 문자 칸/비기본 글꼴 정의/빈 조각/명시 꺼짐 구분 생략.
    #[test]
    fn bounded_admission_keeps_per_paragraph_authority_and_output_slots() {
        let (mut p, mut store) = fixture();
        let position = p.para_shape_id.get() as u32;
        assert_eq!(candidate(&p, &store, p.end_char_shape, 40000, None), Some(87));
        for kind in ["ttf", "hft", "substitute", "classification"] {
            let (custom, mut custom_store) = fixture();
            let mut font = crate::HwpxFont::new(2, "맑은 고딕", "HANGUL");
            match kind {
                "ttf" => font.font_type = Some(crate::style_store::HwpxFontType::Ttf),
                "hft" => font.font_type = Some(crate::style_store::HwpxFontType::Hft),
                "substitute" => {
                    font.substitute = Some(crate::style_store::HwpxSubstFont::new(None, "Other"))
                }
                "classification" => {
                    font.type_info =
                        Some(crate::style_store::HwpxFontTypeInfo::new("FCAT_UNKNOWN", [0; 8]))
                }
                _ => unreachable!(),
            }
            custom_store.push_font(font);
            custom_store.char_shape_mut(custom.runs[1].char_shape_id).unwrap().font_ref.hangul =
                FontIndex::new(2);
            assert_eq!(
                candidate(&custom, &custom_store, custom.end_char_shape, 40000, None),
                if kind == "ttf" { Some(87) } else { None }
            );
        }
        store.imported_percentages.remove(&position);
        store.imported_percentages.insert(999, 100.);
        assert_eq!(candidate(&p, &store, p.end_char_shape, 40000, None), None);
        store.imported_percentages.insert(position, 99.);
        store.para_shape_mut(p.para_shape_id).unwrap().line_spacing = 99;
        assert_eq!(candidate(&p, &store, p.end_char_shape, 40000, None), None);
        store.imported_percentages.insert(position, 99.6);
        store.para_shape_mut(p.para_shape_id).unwrap().line_spacing = 100;
        assert_eq!(candidate(&p, &store, p.end_char_shape, 40000, None), None);
        store.imported_percentages.insert(position, 100.);
        for text in ["Abc", "À", "9"] {
            for reverse in [false, true] {
                let (mut adjacent, mut spacing_store) = fixture();
                adjacent.runs[0].content = RunContent::Text(text.into());
                if reverse {
                    adjacent.runs.reverse();
                }
                assert_eq!(
                    candidate(&adjacent, &spacing_store, adjacent.end_char_shape, 40000, None),
                    None
                );
                spacing_store.header_fidelity.auto_spacing.insert(position, Some([0, 0]));
                assert_eq!(
                    candidate(&adjacent, &spacing_store, adjacent.end_char_shape, 40000, None),
                    Some(87)
                );
            }
        }
        for control in [
            hwpforge_core::Control::Hyperlink {
                text: "Abc ".into(),
                url: "https://example.org".into(),
            },
            hwpforge_core::Control::Field {
                field_type: hwpforge_foundation::FieldType::ClickHere,
                hint_text: None,
                help_text: None,
                name: None,
                display_text: "Abc ".into(),
            },
        ] {
            let (mut controlled, control_store) = fixture();
            controlled.runs[0].content = RunContent::Control(Box::new(control));
            assert_eq!(
                candidate(&controlled, &control_store, controlled.end_char_shape, 40000, None),
                None
            );
        }
        let (mut separated, separated_store) = fixture();
        let (big, small) = (separated.runs[0].char_shape_id, separated.runs[1].char_shape_id);
        separated.runs = vec![
            Run::text("가나다 ", small),
            Run::text("Abc\n", big),
            Run::text("가나다 ", small),
            Run::text("Abc", big),
        ];
        assert_eq!(
            candidate(&separated, &separated_store, separated.end_char_shape, 40000, None),
            Some(87)
        );
        p.runs[0].content = RunContent::Text("Abc \n   \nAbc ".into());
        assert_eq!(candidate(&p, &store, p.end_char_shape, 40000, None), None);
        p.runs[0].content = RunContent::Text("Abc ".into());
        let id = p.runs[1].char_shape_id;
        let mut border = store.border_fill(2).unwrap().clone();
        border.id = 123;
        let border = store.push_border_fill(border);
        store.char_shape_mut(id).unwrap().border_fill_id = Some(border);
        assert_eq!(candidate(&p, &store, p.end_char_shape, 40000, None), Some(87));
        let line = super::tests::cross(2000, 900);
        assert_eq!(line.baseline_at(100), Some(2245.4545454545455));
    }
}
