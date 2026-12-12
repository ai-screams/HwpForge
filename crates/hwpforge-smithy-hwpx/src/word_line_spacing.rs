//! Output-only projection of imported percentage spacing for measured Latin faces.
//! Printable ASCII, LF, and Latin-1 letters in U+00C0–U+00D6, U+00D8–U+00F6,
//! and U+00F8–U+00FF in one measured face and size are corrected
//! in the body and table cells. Eligible digit-numbered paragraphs are also corrected
//! when they contain text and their last line is not empty. Numbered paragraphs
//! require an explicit marker layout request and share their marker eligibility and
//! final output decision with paragraph-end selection; marker-box growth uses the
//! output percentage. Unnumbered paragraphs also support empty paragraphs and empty
//! lines whose height the same face supplies. Leading block tables followed by
//! non-whitespace text also qualify; their run formatting does not supply text
//! identity. Unnumbered regular text mixing only sizes within one measured Latin
//! family uses the same ratio and retains BASELINE when each logical line has text
//! and the emitted end mark matches its last glyph run. The correction is calibrated to the font versions measured with Hancom
//! on macOS. Other font versions can produce spacing narrower than Word's. Text in another face typed later into a corrected
//! empty paragraph retains the corrected percentage. Oversized number boxes can
//! retain local baseline differences, and an oversized marker without end-mark
//! replacement can retain a repeated advance difference. Distinct source ascii/hAnsi
//! fonts remain subject to the importer's script-format approximation warning;
//! matching the collapsed Latin slot does not guarantee matching Word's effective fonts.
pub(crate) mod bounded;
use crate::{HwpxCharShape, HwpxResult, HwpxStyleStore, PathSeg};
use hwpforge_core::Paragraph;
use hwpforge_foundation::{CharShapeIndex, LineSpacingType, ParaShapeIndex, VerticalPosition};
use std::collections::{BTreeMap, BTreeSet};

type Key = (usize, i32);
// Hancom line heights were measured with fonts shipped with Hancom on macOS.
// Other font versions, including unmeasured Windows Hancom fonts, can produce
// numbered lines with heights different from Word's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FontMetrics {
    ascent: f64,
    descent: f64,
    expanded: bool,
    pub(crate) hancom_height: f64,
    pub(crate) alignment: Option<AlignmentMetrics>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AlignmentMetrics {
    pub(crate) hhea_ascent: f64,
    pub(crate) cache_height: i32,
    pub(crate) baseline: i32,
    pub(crate) reference_size: i32,
}
impl FontMetrics {
    pub(crate) fn word_ascent(self, size: i32) -> f64 {
        let extra = if self.expanded { 0.15 * (self.ascent + self.descent) } else { 0.0 };
        f64::from(size) * (self.ascent + extra) / 2048.0
    }
}
pub(crate) struct MeasuredFont {
    pub(crate) height: Option<FontMetrics>,
    pub(crate) marker_width: bool,
}
// Measured regular faces, in em/2048: space, digit, upper, lower, punctuation,
// Latin-1 letters, Hangul. Latin letters use the larger upper/lower advance.
const WIDTH_BOUNDS: [[u64; 7]; 3] = [
    [1024, 1134, 1887, 1887, 1822, 1774, 0],
    [1024, 1038, 1822, 1822, 1831, 1583, 0],
    [1024, 1128, 1953, 1953, 2006, 1797, 2048],
];
pub(crate) fn measured_font(family: &str) -> MeasuredFont {
    let (height, marker_width) = match family {
        "Cambria" => {
            (Some((1946.0, 455.0, false, 2754.0, Some((1595.0, 1480, 1235, 1100)))), false)
        }
        "Calibri" => {
            (Some((1950.0, 550.0, false, 2952.0, Some((1536.0, 1585, 1290, 1100)))), false)
        }
        "맑은 고딕" | "Malgun Gothic" => (Some((2229.0, 495.0, true, 3543.0, None)), true),
        _ => (None, false),
    };
    MeasuredFont {
        height: height.map(|(ascent, descent, expanded, hancom_height, alignment)| FontMetrics {
            ascent,
            descent,
            expanded,
            hancom_height,
            alignment: alignment.map(|(hhea_ascent, cache_height, baseline, reference_size)| {
                AlignmentMetrics { hhea_ascent, cache_height, baseline, reference_size }
            }),
        }),
        marker_width,
    }
}
pub(crate) fn font_metrics(family: &str) -> Option<FontMetrics> {
    measured_font(family).height
}
impl FontMetrics {
    pub(crate) fn ratio(self) -> Option<(f64, f64)> {
        (!self.expanded).then_some((self.ascent + self.descent, self.hancom_height))
    }
}
pub(crate) fn text_shape<'a>(
    store: &'a HwpxStyleStore,
    shape: &HwpxCharShape,
) -> Option<(&'a str, i32, FontMetrics)> {
    if shape.vertical_position != VerticalPosition::Normal
        || shape.rel_sz != 100
        || shape.char_offset != 0
        || shape.height.as_i32() <= 0
    {
        return None;
    }
    let family = &store
        .iter_fonts()
        .filter(|f| f.lang == "LATIN")
        .nth(shape.font_ref.latin.get())?
        .face_name;
    let metrics = font_metrics(family)?;
    Some((family, shape.height.as_i32(), metrics))
}
pub(crate) fn source_percentage(p: &Paragraph, store: &HwpxStyleStore) -> Option<f64> {
    let position = u32::try_from(p.para_shape_id.get()).ok()?;
    let original = *store.imported_percentages.get(&position)?;
    let para = store.para_shape(p.para_shape_id).ok()?;
    // Equality also excludes nonfinite and out-of-range values.
    (original > 0.
        && para.line_spacing_type == LineSpacingType::Percentage
        && original.round() == f64::from(para.line_spacing))
    .then_some(original)
}
pub(crate) fn candidate(
    p: &Paragraph,
    store: &HwpxStyleStore,
    facts: &crate::word_paragraph_mark::TextFacts<'_>,
    end: Option<CharShapeIndex>,
    original: f64,
) -> Option<i32> {
    let (_, metrics) = supplier(p, store, facts, end)?;
    let (numerator, denominator) = metrics.ratio()?;
    let value = (original * numerator / denominator).round() as i32;
    (value != store.para_shape(p.para_shape_id).ok()?.line_spacing).then_some(value)
}
// Only unnumbered imported auto paragraphs reach this fallback. The ratio is
// independent of size within one measured family, including after line wrapping.
pub(crate) fn mixed_size_candidate(
    p: &Paragraph,
    store: &HwpxStyleStore,
    facts: &crate::word_paragraph_mark::TextFacts<'_>,
    end: Option<CharShapeIndex>,
    original: f64,
) -> Option<i32> {
    let para = store.para_shape(p.para_shape_id).ok()?;
    if original < 100.0 || para.vertical_align != "BASELINE" {
        return None;
    }
    let metrics = facts.mixed_size_metrics(p, store, end)?;
    let (word, hancom) = metrics.ratio()?;
    mixed_percentage(original, word, hancom, para.line_spacing)
}
fn mixed_percentage(original: f64, word: f64, hancom: f64, current: i32) -> Option<i32> {
    let q = (original * word / hancom).round();
    let target = original * word;
    // This range excludes nonfinite results too. Compare advances per em: both
    // endpoint sizes scale the same errors, without choosing a maximum-size identity.
    // Strict improvement also rejects unchanged percentages and rounding ties.
    ((1.0..=f64::from(i32::MAX)).contains(&q)
        && (q * hancom - target).abs() < (f64::from(current) * hancom - target).abs())
    .then_some(q as i32)
}
// Auto and physical-minimum projections share the effective line suppliers.
fn supplier(
    p: &Paragraph,
    store: &HwpxStyleStore,
    facts: &crate::word_paragraph_mark::TextFacts<'_>,
    end: Option<CharShapeIndex>,
) -> Option<(i32, FontMetrics)> {
    if !(facts.all_text || facts.leading_block_tables) || !facts.latin_text {
        return None;
    }
    let supplied = if facts.text.is_empty() || facts.text.ends_with('\n') {
        let supplier = end.or_else(|| p.runs.last().map(|run| run.char_shape_id))?;
        let (supplier_family, size, metrics) = text_shape(store, store.char_shape(supplier).ok()?)?;
        if !facts.text.is_empty() && facts.identity.is_none() {
            return None;
        }
        if facts.identity.is_some_and(|(family, _, _)| family != supplier_family) {
            return None;
        }
        (size, metrics)
    } else {
        let (family, body_height, metrics) = facts.identity?;
        if let Some(id) = end {
            let mark = store.char_shape(id).ok()?;
            let (mark_family, mark_height, _) = text_shape(store, mark)?;
            if mark_family != family
                || mark_height > body_height
                || (mark_height < body_height
                    && !crate::word_paragraph_mark::compatible(facts.last_body?, mark))
            {
                return None;
            }
        }
        (body_height, metrics)
    };
    Some(supplied)
}
pub(crate) fn minimum_candidate(
    p: &Paragraph,
    store: &HwpxStyleStore,
    facts: &crate::word_paragraph_mark::TextFacts<'_>,
    end: Option<CharShapeIndex>,
) -> Option<i32> {
    let para = store.para_shape(p.para_shape_id).ok()?;
    let position = u32::try_from(p.para_shape_id.get()).ok()?;
    let raw = *store.imported_atleast.get(&position)?;
    if para.line_spacing_type != LineSpacingType::AtLeast || para.line_spacing != raw {
        return None;
    }
    if !facts.all_text || facts.text.split('\n').any(|line| line.trim().is_empty()) {
        return None;
    }
    let (size, metrics) = supplier(p, store, facts, end)?;
    if let Some(id) = end {
        if Some(text_shape(store, store.char_shape(id).ok()?)?) != facts.identity {
            return None;
        }
    }
    let (word, hancom) = metrics.ratio()?;
    let size = f64::from(size) / 100.0;
    minimum_percentage(
        f64::from(raw) / 200.0,
        size * word / 2048.0,
        size * hancom / 2048.0,
        size * metrics.descent / 2048.0,
        metrics.alignment.map(|a| size * f64::from(a.baseline) / f64::from(a.reference_size)),
    )
}
fn minimum_percentage(
    m: f64,
    word: f64,
    hancom: f64,
    descent: f64,
    baseline: Option<f64>,
) -> Option<i32> {
    if !word.is_finite()
        || !hancom.is_finite()
        || word <= 0.0
        || hancom <= 0.0
        || !m.is_finite()
        || m < 0.0
    {
        return None;
    }
    let target = m.max(word);
    let q = (100.0 * target / hancom).round() as i32;
    // Since target = max(m, W), q < 100 also requires H > W and m < H.
    if q >= 100 {
        return None;
    }
    let projected = f64::from(q) * hancom / 100.0;
    if (projected - target).abs() >= (m.max(hancom) - target).abs() {
        return None;
    }
    if m > word {
        let natural = baseline?;
        let first = target - descent;
        // Cambria fails beyond m > (H + D_W) / 1.2, about 1.306 * size.
        if (0.8 * projected - first).abs() > (natural + (m - hancom).max(0.0) - first).abs() {
            return None;
        }
    }
    Some(q)
}
// Allow only body and table-cell ancestry, including all ancestors of nested tables.
pub(crate) fn body_scope(path: &[PathSeg]) -> bool {
    path.iter().all(|segment| {
        matches!(
            segment,
            PathSeg::Section(_)
                | PathSeg::BodyParagraph(_)
                | PathSeg::Run(_)
                | PathSeg::TableCell { .. }
                | PathSeg::NestedParagraph(_)
        )
    })
}
#[derive(Default)]
pub(crate) struct Projection {
    pub(crate) definitions: BTreeMap<Key, usize>,
    emitted: BTreeSet<Key>,
}
impl Projection {
    pub(crate) fn prepare(store: &mut HwpxStyleStore, keys: BTreeSet<Key>) -> HwpxResult<Self> {
        let mut definitions = BTreeMap::new();
        for (position, value) in keys {
            let mut shape = store.para_shape(ParaShapeIndex::new(position))?.clone();
            shape.line_spacing_type = LineSpacingType::Percentage;
            shape.line_spacing = value;
            let id = store.push_para_shape(shape).get();
            let source = u32::try_from(position)
                .map_err(|_| super::word_paragraph_mark::invalid("Paragraph position overflow"))?;
            let target = u32::try_from(id)
                .map_err(|_| super::word_paragraph_mark::invalid("Paragraph position overflow"))?;
            if let Some(fidelity) = store.header_fidelity.auto_spacing.get(&source).copied() {
                store.header_fidelity.auto_spacing.insert(target, fidelity);
            }
            if let Some(layout) = store.list_marker_layouts.get(&source).copied() {
                store.list_marker_layouts.insert(target, layout);
            }
            definitions.insert((position, value), id);
        }
        Ok(Self { definitions, emitted: BTreeSet::new() })
    }
    pub(crate) fn use_key(&mut self, key: Key) -> HwpxResult<usize> {
        let id = self.definitions.get(&key).copied().ok_or_else(|| {
            super::word_paragraph_mark::invalid("Missing line spacing projection")
        })?;
        self.emitted.insert(key);
        Ok(id)
    }
    pub(crate) fn finish(&self) -> HwpxResult<()> {
        if self.definitions.keys().copied().collect::<BTreeSet<_>>() != self.emitted {
            return Err(super::word_paragraph_mark::invalid(
                "Imported line spacing preparation and emission disagree",
            ));
        }
        Ok(())
    }
}
#[cfg(test)]
use crate::{cell_edit::test_package, test_support::xml as test_xml};
#[cfg(test)]
mod tests {
    use super::*;
    use crate::HwpxError;
    use hwpforge_core::{Document, LayoutProfile, RunContent, Validated};
    use std::borrow::Cow;
    // 이것을 실패시키는 것: 유한 출력 범위/동일값/진행 오차 비악화 검사 제거.
    #[test]
    fn mixed_sizes_percentage_checks_output_range_and_progress() {
        for (p, w, h, current) in [
            (f64::NAN, 2401., 2754., 100),
            (f64::INFINITY, 2401., 2754., 100),
            (100., 0., 2754., 100),
            (100., -1., 2754., 100),
            (100., 2401., 0., 100),
            (f64::from(i32::MAX), 2., 1., i32::MAX),
            (100.4, 10000. / 100.4, 100., 100),
            (100., 100.5, 100., 100),
        ] {
            assert_eq!(mixed_percentage(p, w, h, current), None, "{p}/{w}/{h}");
        }
        assert_eq!(mixed_percentage(115., 2401., 2754., 115), Some(100));
    }
    // 이것을 실패시키는 것: 크기 혼합 후보 제거, 가족별 비율/원래 실수 대신 최대 크기나 선반올림 사용.
    #[test]
    fn mixed_sizes_share_the_uniform_percentage_without_alignment() {
        for (family, original, expected) in [
            ("Cambria", 100_f64, 87),
            ("Cambria", 108., 94),
            ("Cambria", 115., 100),
            ("Cambria", 114., 99),
            ("Cambria", 241. / 240. * 100., 88),
            ("Calibri", 100., 85),
            ("Calibri", 108., 91),
            ("Calibri", 115., 97),
            ("Calibri", 117., 99),
            ("Calibri", 118., 100),
        ] {
            for (small, large) in [(1100, 2000), (1, HwpUnit::MAX_VALUE)] {
                for reverse in [false, true] {
                    let (d, _) = fixture();
                    let mut s = HwpxStyleStore::with_default_fonts(family);
                    s.push_char_shape(HwpxCharShape::default());
                    s.push_para_shape(HwpxParaShape { line_spacing: 100, ..Default::default() });
                    s.para_shape_mut(ParaShapeIndex::new(0)).unwrap().line_spacing =
                        original.round() as i32;
                    s.imported_percentages.insert(0, original);
                    s.char_shape_mut(CharShapeIndex::new(0)).unwrap().height =
                        HwpUnit::new(small).unwrap();
                    let mut shape = s.char_shape(CharShapeIndex::new(0)).unwrap().clone();
                    shape.height = HwpUnit::new(large).unwrap();
                    let big = s.push_char_shape(shape);
                    let mut p = d.sections()[0].paragraphs[0].clone();
                    p.runs = vec![
                        Run::text("small\nsmall", CharShapeIndex::new(0)),
                        Run::text("large", big),
                    ];
                    if reverse {
                        p.runs.reverse();
                    }
                    p.end_char_shape = Some(p.runs.last().unwrap().char_shape_id);
                    // Empty runs supply neither glyphs nor line height.
                    p.runs.push(Run::text("", big));
                    assert_eq!(
                        candidate(&p, &s, d.layout_profile(), true),
                        Some((0, expected)),
                        "{family}/{original}/{small}/{reverse}"
                    );
                }
            }
        }
    }
    // 이것을 실패시키는 것: 끝 표시 동형/빈 줄/보통체/가족/문자/번호/auto/가져오기/scope 검사 삭제.
    #[test]
    fn mixed_sizes_reject_unsupported_suppliers_and_preserve_authority() {
        for change in [
            "mark_size",
            "mark_face",
            "mark_color",
            "tail_space",
            "empty_line",
            "first_empty",
            "last_empty",
            "space_line",
            "field",
            "link",
            "family",
            "unknown",
            "expanded",
            "missing",
            "bold",
            "italic",
            "zero",
            "relative",
            "offset",
            "super",
            "korean",
            "tab",
            "number",
            "minimum",
            "fixed",
            "unaligned",
            "below",
            "provenance",
            "scope",
            "profile",
            "uniform",
        ] {
            let (d, mut s) = fixture();
            let body = CharShapeIndex::new(0);
            let mut shape = s.char_shape(body).unwrap().clone();
            shape.height = HwpUnit::new(2000).unwrap();
            let big = s.push_char_shape(shape);
            let mut p = d.sections()[0].paragraphs[0].clone();
            p.runs = vec![Run::text("a", body), Run::text("b", big)];
            p.end_char_shape = Some(big);
            match change {
                "mark_size" => p.end_char_shape = Some(body),
                "mark_face" | "mark_color" => {
                    let mut mark = s.char_shape(big).unwrap().clone();
                    if change == "mark_face" {
                        mark.bold = true;
                    } else {
                        mark.text_color = hwpforge_foundation::Color::from_rgb(1, 2, 3);
                    }
                    p.end_char_shape = Some(s.push_char_shape(mark));
                }
                "tail_space" => p.runs.push(Run::text(" ", big)),
                "empty_line" => p.runs[0].content = RunContent::Text("a\n\nb".into()),
                "first_empty" => p.runs[0].content = RunContent::Text("\na".into()),
                "last_empty" => p.runs.push(Run::text("\n", big)),
                "space_line" => p.runs[0].content = RunContent::Text("a\n \nb".into()),
                "field" => p.runs.push(Run::control(hwpforge_core::Control::field("x"), big)),
                "link" => p.runs.push(Run::control(
                    hwpforge_core::Control::Hyperlink {
                        url: "https://example.org".into(),
                        text: "x".into(),
                    },
                    big,
                )),
                "family" | "unknown" => {
                    s.push_font(crate::HwpxFont::new(
                        1,
                        if change == "family" { "Calibri" } else { "Arial" },
                        "LATIN",
                    ));
                    let mut other = s.char_shape(big).unwrap().clone();
                    other.font_ref.latin = FontIndex::new(1);
                    let other = s.push_char_shape(other);
                    p.runs.insert(1, Run::text("other", other));
                }
                "expanded" => {
                    let mut replacement = HwpxStyleStore::with_default_fonts("Malgun Gothic");
                    for shape in [s.char_shape(body).unwrap(), s.char_shape(big).unwrap()] {
                        replacement.push_char_shape(shape.clone());
                    }
                    replacement.push_para_shape(s.para_shape(p.para_shape_id).unwrap().clone());
                    replacement.imported_percentages.insert(0, 100.);
                    s = replacement;
                }
                "missing" => p.runs.insert(1, Run::text("unknown shape", CharShapeIndex::new(999))),
                "bold" => s.char_shape_mut(big).unwrap().bold = true,
                "italic" => s.char_shape_mut(big).unwrap().italic = true,
                "zero" => s.char_shape_mut(big).unwrap().height = HwpUnit::ZERO,
                "relative" => s.char_shape_mut(big).unwrap().rel_sz = 99,
                "offset" => s.char_shape_mut(big).unwrap().char_offset = 1,
                "super" => {
                    s.char_shape_mut(big).unwrap().vertical_position = VerticalPosition::Superscript
                }
                "korean" => p.runs[0].content = RunContent::Text("한글".into()),
                "tab" => p.runs[0].content = RunContent::Text("a\tb".into()),
                "number" => {
                    s.para_shape_mut(p.para_shape_id).unwrap().heading_type =
                        hwpforge_foundation::HeadingType::Number
                }
                "minimum" => {
                    s.para_shape_mut(p.para_shape_id).unwrap().line_spacing_type =
                        LineSpacingType::AtLeast;
                    s.imported_atleast.insert(0, 100);
                }
                "fixed" => {
                    s.para_shape_mut(p.para_shape_id).unwrap().line_spacing_type =
                        LineSpacingType::Fixed
                }
                "unaligned" => {
                    s.para_shape_mut(p.para_shape_id).unwrap().vertical_align = "TOP".into()
                }
                "below" => {
                    s.imported_percentages.insert(0, 99.);
                    s.para_shape_mut(p.para_shape_id).unwrap().line_spacing = 99;
                }
                "provenance" => s.imported_percentages.clear(),
                "uniform" => {
                    s.char_shape_mut(big).unwrap().height = s.char_shape(body).unwrap().height;
                }
                "scope" | "profile" => {}
                _ => unreachable!(),
            }
            let profile =
                if change == "profile" { LayoutProfile::Hancom } else { d.layout_profile() };
            let expected = if change == "uniform" { Some((0, 87)) } else { None };
            assert_eq!(candidate(&p, &s, profile, change != "scope"), expected, "{change}");
        }
    }
    // 이것을 실패시키는 것: base fast path의 최소값 권한 검사/제거 삭제, 파생 권한으로 편집 재보정.
    #[test]
    fn minimum_spacing_base_clears_authority_before_edits() {
        let (d, mut s) = fixture();
        s.imported_percentages.clear();
        let shape = s.para_shape_mut(ParaShapeIndex::new(0)).unwrap();
        shape.line_spacing_type = LineSpacingType::AtLeast;
        shape.line_spacing = 2200;
        let bytes = HwpxEncoder::encode(&d, &s, &ImageStore::new()).unwrap();
        let decoded = HwpxDecoder::decode(&bytes).unwrap();
        let id = decoded.document.sections()[0].paragraphs[0].para_shape_id;
        let plain = decoded.style_store;
        let mut state = plain.clone();
        state.imported_atleast.insert(id.get() as u32, 2200);
        let before = state.clone();
        let no_edit = HwpxEncoder::encode_with_base(
            &bytes,
            &decoded.document.clone().validate().unwrap(),
            &state,
            &ImageStore::new(),
            EncodeOptions::default(),
        )
        .unwrap();
        assert_eq!(no_edit.bytes, bytes);
        assert!(no_edit.warnings.is_empty());
        let mut edit = decoded.document;
        edit.sections_mut()[0].paragraphs[0].runs[0].content = RunContent::Text("edited".into());
        let edit = edit.validate().unwrap();
        let a = HwpxEncoder::encode_with_base(
            &bytes,
            &edit,
            &state,
            &ImageStore::new(),
            EncodeOptions::default(),
        )
        .unwrap();
        let b = HwpxEncoder::encode_with_base(
            &bytes,
            &edit,
            &plain,
            &ImageStore::new(),
            EncodeOptions::default(),
        )
        .unwrap();
        assert_eq!(a.bytes, b.bytes);
        assert_eq!(a.warnings, b.warnings);
        assert_eq!(state, before);
    }
    // 이것을 실패시키는 것: 유한/양수/최소 범위 검사, q=100 가드, 진행 개선, M 기준선 또는 m=W 경계 변경.
    #[test]
    fn minimum_spacing_arithmetic_boundaries() {
        assert_eq!(minimum_percentage(12.0, 12.0, 14.0, 2.0, None), Some(86));
        assert_eq!(minimum_percentage(12.0 - f64::EPSILON * 8.0, 12.0, 14.0, 2.0, None), Some(86));
        assert_eq!(minimum_percentage(12.0 + f64::EPSILON * 8.0, 12.0, 14.0, 2.0, None), None);
        for m in [14.0, 14.0 + f64::EPSILON * 8.0, -0.01, f64::NAN, f64::INFINITY] {
            assert_eq!(minimum_percentage(m, 12.0, 14.0, 2.0, Some(11.0)), None);
        }
        for (word, hancom) in [
            (0.0, 14.0),
            (-1.0, 14.0),
            (14.0, 14.0),
            (15.0, 14.0),
            (f64::INFINITY, 14.0),
            (f64::NAN, 14.0),
            (12.0, f64::NAN),
            (12.0, f64::INFINITY),
            (12.0, 0.0),
            (12.0, -14.0),
        ] {
            assert_eq!(minimum_percentage(0.0, word, hancom, 2.0, Some(11.0)), None);
        }
        assert_eq!(minimum_percentage(0.0, 12.0, 14.0, 2.0, None), Some(86));
        // Multiplication followed by division rounds the reconstructed 100% slightly down.
        assert_eq!(minimum_percentage(0.0, 0.118881, 0.119, 0.02, None), None);
        // At this midpoint 99% does not strictly improve the advance.
        assert_eq!(minimum_percentage(0.0, 0.10547, 0.106, 0.02, None), None);
        assert_eq!(
            minimum_percentage(14.0, 12.89599609375, 14.7919921875, 2.44384765625, Some(12.35)),
            Some(95)
        );
        assert_eq!(
            minimum_percentage(14.5, 12.89599609375, 14.7919921875, 2.44384765625, Some(12.35)),
            None
        );
    }
    // 이것을 실패시키는 것: import/현재값/종류 일치 검사 삭제, AtLeast를 원래 백분율로 취급, 준비만 된 정의의 권한 복사.
    #[test]
    fn minimum_spacing_import_state_and_derived_authority() {
        let (d, mut s) = fixture();
        let p = &d.sections()[0].paragraphs[0];
        let (_, mut auto) = crate::word_paragraph_mark::prepare(&d, &s).unwrap();
        auto.output(p, &[PathSeg::Section(0), PathSeg::BodyParagraph(0)]).unwrap();
        assert!(auto.minimum_warnings().is_empty());
        let shape = s.para_shape_mut(p.para_shape_id).unwrap();
        shape.line_spacing_type = LineSpacingType::AtLeast;
        shape.line_spacing = 2200;
        s.imported_percentages.insert(0, 2200.0);
        assert_eq!(source_percentage(p, &s), None);
        s.imported_percentages.clear();
        assert_eq!(candidate(p, &s, d.layout_profile(), true), None);
        s.imported_atleast.insert(0, 2200);
        assert_eq!(candidate(p, &s, d.layout_profile(), true), Some((0, 87)));
        s.imported_atleast.insert(0, 2100);
        assert_eq!(candidate(p, &s, d.layout_profile(), true), None);
        s.imported_atleast.insert(0, 2200);
        s.para_shape_mut(p.para_shape_id).unwrap().line_spacing_type = LineSpacingType::Fixed;
        assert_eq!(candidate(p, &s, d.layout_profile(), true), None);
        s.para_shape_mut(p.para_shape_id).unwrap().line_spacing_type = LineSpacingType::AtLeast;
        let (out, projection) = crate::word_paragraph_mark::prepare(&d, &s).unwrap();
        assert!(projection.minimum_warnings().is_empty());
        assert!(projection.finish().is_err());
        assert_eq!(out.imported_atleast, s.imported_atleast);
        let id = ParaShapeIndex::new(s.para_shape_count());
        assert_eq!(out.para_shape(id).unwrap().line_spacing_type, LineSpacingType::Percentage);
        let mut derived = p.clone();
        derived.para_shape_id = id;
        assert_eq!(candidate(&derived, &out, d.layout_profile(), true), None);
    }
    // 이것을 실패시키는 것: 줄 높이와 정렬용 정수 캐시 지표를 혼동.
    #[test]
    fn measured_alignment_metrics_preserve_independent_units() {
        let a = font_metrics("Cambria").unwrap();
        assert_eq!(a.hancom_height, 2754.0);
        assert_eq!(
            a.alignment,
            Some(AlignmentMetrics {
                hhea_ascent: 1595.0,
                cache_height: 1480,
                baseline: 1235,
                reference_size: 1100
            })
        );
        let b = font_metrics("Calibri").unwrap();
        assert_eq!(b.hancom_height, 2952.0);
        assert_eq!(
            b.alignment,
            Some(AlignmentMetrics {
                hhea_ascent: 1536.0,
                cache_height: 1585,
                baseline: 1290,
                reference_size: 1100
            })
        );
        assert_eq!(font_metrics("Malgun Gothic").unwrap().alignment, None);
    }
    fn candidate(
        p: &Paragraph,
        store: &HwpxStyleStore,
        profile: LayoutProfile,
        body: bool,
    ) -> Option<(u32, i32)> {
        super::super::word_paragraph_mark::test_decision_spacing(p, store, profile, body)
            .map(|value| (p.para_shape_id.get() as u32, value))
    }
    use crate::{EncodeOptions, HwpxDecoder, HwpxEncoder, HwpxParaShape};
    use hwpforge_core::{ImageStore, PageSettings, Run, Section};
    use hwpforge_foundation::{CharShapeIndex, FontIndex, HwpUnit};
    fn fixture() -> (Document<Validated>, HwpxStyleStore) {
        let mut s = HwpxStyleStore::with_default_fonts("Cambria");
        s.push_char_shape(HwpxCharShape::default());
        s.push_para_shape(HwpxParaShape { line_spacing: 100, ..Default::default() });
        s.imported_percentages.insert(0, 100.);
        let mut d = Document::new();
        d.set_layout_profile(LayoutProfile::WordCompatible);
        d.add_section(Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::text("ASCII", CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        ));
        (d.validate().unwrap(), s)
    }
    // 이것을 실패시키는 것: 공급자가 없으면 기본 모양으로 대체, 빈 run 없는 문단 조기 탈락.
    #[test]
    fn empty_supplier_requires_a_mark_or_run() {
        let (d, s) = fixture();
        let mut p = d.sections()[0].paragraphs[0].clone();
        p.runs.clear();
        assert_eq!(candidate(&p, &s, d.layout_profile(), true), None);
        p.end_char_shape = Some(CharShapeIndex::new(0));
        assert_eq!(candidate(&p, &s, d.layout_profile(), true), Some((0, 87)));
    }
    // 이것을 실패시키는 것: 비유한/비양수/범위/상태 검사 제거, LATIN 대신 전체 벡터나 HANGUL 조회.
    #[test]
    fn word_line_spacing_state_and_language_groups() {
        let (d, mut s) = fixture();
        let p = &d.sections()[0].paragraphs[0];
        for original in [f64::NAN, f64::INFINITY, -1., 0., f64::from(i32::MAX) + 1., 160.] {
            s.imported_percentages.insert(0, original);
            assert_eq!(candidate(p, &s, d.layout_profile(), true), None);
        }
        s.imported_percentages.clear();
        s.imported_percentages.insert(9, 100.);
        assert_eq!(candidate(p, &s, d.layout_profile(), true), None);
        s.imported_percentages.insert(0, 100.);
        assert_eq!(candidate(p, &s, d.layout_profile(), false), None);
        // The same numeric ID refers to different families in different groups.
        s.push_font(crate::HwpxFont::new(1, "Cambria", "HANGUL"));
        s.push_font(crate::HwpxFont::new(1, "Arial", "LATIN"));
        s.char_shape_mut(CharShapeIndex::new(0)).unwrap().font_ref.latin = FontIndex::new(1);
        assert_eq!(candidate(p, &s, d.layout_profile(), true), None);
        s.char_shape_mut(CharShapeIndex::new(0)).unwrap().font_ref.latin = FontIndex::new(0);
        assert_eq!(candidate(p, &s, d.layout_profile(), true), Some((0, 87)));
        let mut control = p.clone();
        control.runs[0] = Run::text("a\u{1f}b", CharShapeIndex::new(0));
        assert_eq!(candidate(&control, &s, d.layout_profile(), true), None);
        s.char_shape_mut(CharShapeIndex::new(0)).unwrap().height =
            hwpforge_foundation::HwpUnit::ZERO;
        assert_eq!(candidate(p, &s, d.layout_profile(), true), None);
        s.char_shape_mut(CharShapeIndex::new(0)).unwrap().height =
            hwpforge_foundation::HwpUnit::new(1000).unwrap();
        s.imported_percentages.insert(0, -100.);
        s.para_shape_mut(ParaShapeIndex::new(0)).unwrap().line_spacing = -100;
        assert_eq!(candidate(p, &s, d.layout_profile(), true), None);
        let mut plain = s.clone();
        plain.imported_percentages.clear();
        assert_ne!(plain, s);
        assert!(plain.same_definitions(&s));
    }
    // 이것을 실패시키는 것: 사전/방출 키 검증 삭제, 원본 ID를 출력 파생 범위로 검증, fidelity 누락, 동일값 파생.
    #[test]
    fn word_line_spacing_projection_consistency_and_fidelity() {
        let (d, mut s) = fixture();
        s.header_fidelity.auto_spacing.insert(0, Some([0, 1]));
        s.para_shape_mut(ParaShapeIndex::new(0)).unwrap().indent =
            hwpforge_core::ParagraphMeasure::from_hwp_unit(
                hwpforge_foundation::HwpUnit::new(125).unwrap(),
            );

        let (out, mut projection) = crate::word_paragraph_mark::prepare(&d, &s).unwrap();
        assert!(matches!(projection.finish(), Err(HwpxError::InvalidStructure { .. })));
        let p = &d.sections()[0].paragraphs[0];
        assert_eq!(
            projection
                .output(p, &[PathSeg::Section(0), PathSeg::BodyParagraph(0)])
                .unwrap()
                .1
                .get(),
            1
        );
        projection.finish().unwrap();
        assert_eq!(out.header_fidelity.auto_spacing.get(&1), Some(&Some([0, 1])));
        assert_eq!(out.imported_percentages.len(), 1);
        let mut expected = s.para_shape(ParaShapeIndex::new(0)).unwrap().clone();
        expected.line_spacing = 87;
        assert_eq!(out.para_shape(ParaShapeIndex::new(1)).unwrap(), &expected);

        let mut invalid = serde_json::from_value::<Document<hwpforge_core::Draft>>(
            serde_json::to_value(&d).unwrap(),
        )
        .unwrap();
        invalid.sections_mut()[0].paragraphs.push(Paragraph::with_runs(
            vec![Run::text("bad", CharShapeIndex::new(0))],
            ParaShapeIndex::new(1),
        ));
        assert!(HwpxEncoder::encode(&invalid.validate().unwrap(), &s, &ImageStore::new()).is_err());
        s.para_shape_mut(ParaShapeIndex::new(0)).unwrap().line_spacing = 1;
        s.imported_percentages.insert(0, 1.);
        let (output, projection) = crate::word_paragraph_mark::prepare(&d, &s).unwrap();
        assert!(!projection.changed());
        assert!(matches!(output, Cow::Borrowed(_)));
    }
    // 이것을 실패시키는 것: base 무변경 비교 뒤에만 상태 제거, 내부 재인코드에 상태 전달, 호출자 상태 소비.
    #[test]
    fn word_line_spacing_base_ignores_state_before_fast_path_and_edits() {
        for profile in [LayoutProfile::Hancom, LayoutProfile::WordCompatible] {
            let (d, mut s) = fixture();
            s.imported_percentages.clear();
            let mut d = serde_json::from_value::<Document<hwpforge_core::Draft>>(
                serde_json::to_value(&d).unwrap(),
            )
            .unwrap();
            d.set_layout_profile(profile);
            let bytes =
                HwpxEncoder::encode(&d.validate().unwrap(), &s, &ImageStore::new()).unwrap();
            let bytes = test_package::splice(
                &bytes,
                "<hp:t>ASCII</hp:t>",
                "<hp:t>ASCII</hp:t><hp:unknown/>",
            );
            let decoded = HwpxDecoder::decode(&bytes).unwrap();
            let plain = decoded.style_store.clone();
            let mut state = plain.clone();
            let id =
                u32::try_from(decoded.document.sections()[0].paragraphs[0].para_shape_id.get())
                    .unwrap();
            state.imported_percentages.insert(id, 100.);
            state.imported_percentages.insert(999, f64::INFINITY);
            let doc = decoded.document.clone().validate().unwrap();
            let before = state.clone();
            let a = HwpxEncoder::encode_with_base(
                &bytes,
                &doc,
                &state,
                &decoded.image_store,
                EncodeOptions::default(),
            )
            .unwrap();
            let b = HwpxEncoder::encode_with_base(
                &bytes,
                &doc,
                &plain,
                &decoded.image_store,
                EncodeOptions::default(),
            )
            .unwrap();
            assert_eq!(a.bytes, bytes);
            assert_eq!(a.bytes, b.bytes);
            assert_eq!(a.warnings, b.warnings);
            assert_eq!(state, before);
            // Remove unsupported source markup for a legitimate edit; no-op above must retain it.
            let clean = test_package::splice(&bytes, "<hp:unknown/>", "");
            let decoded = HwpxDecoder::decode(&clean).unwrap();
            let plain = decoded.style_store.clone();
            let mut state = plain.clone();
            state.imported_percentages.insert(id, 100.);
            let mut edit = decoded.document;
            edit.sections_mut()[0].paragraphs[0].runs[0].content =
                RunContent::Text("edited".into());
            let edit = edit.validate().unwrap();
            let a = HwpxEncoder::encode_with_base(
                &clean,
                &edit,
                &state,
                &decoded.image_store,
                EncodeOptions::default(),
            )
            .unwrap();
            let b = HwpxEncoder::encode_with_base(
                &clean,
                &edit,
                &plain,
                &decoded.image_store,
                EncodeOptions::default(),
            )
            .unwrap();
            assert_eq!(a.bytes, b.bytes);
            assert_eq!(a.warnings, b.warnings);
        }
    }
    // 이것을 실패시키는 것: 억제된 캐시의 폐기 표지 생성 또는 scope의 보조 컨테이너 허용.
    #[test]
    fn word_line_spacing_cache_markers_and_excluded_scopes() {
        let (d, s) = fixture();
        let mut d: Document<hwpforge_core::Draft> =
            serde_json::from_value(serde_json::to_value(d).unwrap()).unwrap();
        d.sections_mut()[0].paragraphs[0].layout_cache =
            Some(hwpforge_core::layout::LayoutCache::new(vec![
                hwpforge_core::layout::LineSeg::default(),
            ]));
        let mut options = EncodeOptions::default().with_emit_layout_cache(true);
        options.mark_dropped_caches = true;
        let (out, marks) = crate::encoder::HwpxEncoder::encode_reporting_dropped_caches(
            &d.validate().unwrap(),
            &s,
            &ImageStore::new(),
            options,
        )
        .unwrap();
        let tree =
            test_xml::Element::parse(&test_package::part(&out.bytes, "Contents/section0.xml"));
        assert!(tree.descendants("hp:linesegarray").is_empty());
        assert_eq!(out.warnings.len(), 1);
        assert!(marks.iter().all(Vec::is_empty));
        for segment in [
            PathSeg::Header(0),
            PathSeg::Footer(0),
            PathSeg::MasterPage(0),
            PathSeg::Footnote,
            PathSeg::Endnote,
            PathSeg::TextBox,
            PathSeg::Memo,
            PathSeg::Caption,
            PathSeg::GroupChild(0),
        ] {
            assert!(!body_scope(&[
                PathSeg::Section(0),
                segment,
                PathSeg::Run(0),
                PathSeg::TableCell { row: 0, cell: 0 },
                PathSeg::NestedParagraph(0)
            ]));
        }
    }
}
