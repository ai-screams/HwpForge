//! Word natural line height approximation; no font files or line breaking.
use super::*;
use hwpforge_foundation::HwpUnit;

#[derive(Clone, Copy)]
pub(super) struct Metrics {
    upm: u16,
    ascent: u16,
    descent: u16,
    expansion: [bool; 2],
    /// Decimal marker widths. Presence also admits number-height correction, marker ascent measurement,
    /// and empty-line height supply. Width and vertical eligibility share this field.
    pub(super) decimal: Option<DecimalWidths>,
}

#[derive(Clone, Copy)]
pub(super) struct DecimalWidths {
    pub(super) digit: u64,
    pub(super) dot: u64,
    pub(super) denominator: u64,
    pub(super) bold_lower_bound: bool,
}
// Also preserves the existing font-independent first-line tab approximation.
pub(super) const CALIBRATED_DECIMAL: DecimalWidths =
    DecimalWidths { digit: 606, dot: 242, denominator: 1100, bold_lower_bound: true };

pub(super) fn metrics(name: &str) -> Option<Metrics> {
    // Same exact spelling comparison as Fonts::intern. Aliases do not merge source IDs.
    // All listed Regular faces have OS/2 USE_TYPO_METRICS clear; omit hhea lineGap.
    let (upm, ascent, descent, expansion, decimal) = match name {
        // Microsoft Malgun Gothic 6.67 (6.50M has the same Win metrics).
        // Decimal widths retain the calibrated 11pt contract, not raw font advances.
        "맑은 고딕" | "Malgun Gothic" => {
            (2048, 2229, 495, [true, true], Some(CALIBRATED_DECIMAL))
        }
        // Microsoft batang.ttc: Batang, BatangChe, Gungsuh, GungsuhChe 5.00.
        "바탕" | "Batang" | "바탕체" | "BatangChe" | "궁서" | "Gungsuh" | "궁서체"
        | "GungsuhChe" => (1024, 879, 145, [false, true], None),
        // Microsoft gulim.ttc: Gulim 5.01; GulimChe, Dotum, DotumChe 5.00.
        "굴림" | "Gulim" | "굴림체" | "GulimChe" | "돋움" | "Dotum" | "돋움체" | "DotumChe" => {
            (1024, 879, 145, [false, true], None)
        }
        // Hancom HCR Batang 2.100 (not Haansoft Batang).
        "함초롬바탕" | "HCR Batang" => (1000, 1070, 230, [false, true], None),
        // Hancom HCR Dotum 2.100.
        "함초롬돋움" | "HCR Dotum" => (1000, 1070, 230, [false, true], None),
        // Microsoft Calibri 6.20: regular hmtx advances / unitsPerEm.
        "Calibri" => (
            2048,
            1950,
            550,
            [false, false],
            Some(DecimalWidths {
                digit: 1038,
                dot: 517,
                denominator: 2048,
                bold_lower_bound: false,
            }),
        ),
        // Microsoft Cambria 6.90i; Cambria Math is deliberately not an alias.
        "Cambria" => (
            2048,
            1946,
            455,
            [false, false],
            Some(DecimalWidths {
                digit: 1134,
                dot: 420,
                denominator: 2048,
                bold_lower_bound: false,
            }),
        ),
        _ => return None,
    };
    Some(Metrics { upm, ascent, descent, expansion, decimal })
}

pub(super) fn east_asian(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11ff | 0x2e80..=0xa4cf | 0xa960..=0xa97f
        | 0xac00..=0xd7ff | 0xf900..=0xfaff | 0xfe10..=0xfe1f | 0xfe30..=0xfe4f
        | 0xff00..=0xffef | 0x20000..=0x323af)
}

// Physical Core/Blueprint line spacing uses the HWPX default branch's
// packed scale (HwpUnit × 2 = pt × 200). HwpUnitChar case writes half of it.
// Keep ordinary distances and percentage spacing outside this conversion.
pub(super) fn physical_spacing(hwp_units: f64) -> f64 {
    hwp_units * 2.0
}

pub(super) fn exact_line_height(para: &ParaDelta) -> Option<i64> {
    match (para.line, para.line_rule) {
        (Some(line), Some(1)) => Some(i64::from(line) * 5),
        _ => None,
    }
}

#[derive(Clone, Default)]
pub(super) struct Height {
    // Candidates without/with an East Asian character on the logical line.
    ascent: [f64; 2],
    descent: [f64; 2],
    size: i32,
    max_single: [f64; 2],
    different_sizes: bool,
    unknown: bool,
}
impl Height {
    // Numbering keeps raw metrics and its existing whole-height difference.
    pub(super) fn add(&mut self, size: i32, metrics: Option<Metrics>) {
        self.add_contribution(size, metrics, [false, false]);
    }
    pub(super) fn add_body(
        &mut self,
        size: i32,
        metrics: Option<Metrics>,
        legacy_expansion: Option<bool>,
    ) {
        let expansion = legacy_expansion.map_or_else(
            || metrics.map_or([false, false], |m| m.expansion),
            |expand| [expand, expand],
        );
        self.add_contribution(size, metrics, expansion);
    }
    fn add_contribution(&mut self, size: i32, metrics: Option<Metrics>, expansion: [bool; 2]) {
        self.different_sizes |= self.size != 0 && self.size != size;
        self.size = self.size.max(size);
        let Some(m) = metrics else {
            self.unknown = true;
            return;
        };
        let a = f64::from(size) * f64::from(m.ascent) / f64::from(m.upm);
        let d = f64::from(size) * f64::from(m.descent) / f64::from(m.upm);
        for (index, expand) in expansion.into_iter().enumerate() {
            let extra = if expand { 0.15 * (a + d) } else { 0.0 };
            let ascent = a + extra;
            let descent = d + extra;
            self.ascent[index] = self.ascent[index].max(ascent);
            self.descent[index] = self.descent[index].max(descent);
            self.max_single[index] = self.max_single[index].max(ascent + descent);
        }
    }
    pub(super) fn mixed(&self, east: bool) -> bool {
        let index = usize::from(east);
        self.different_sizes || self.ascent[index] + self.descent[index] > self.max_single[index]
    }
    pub(super) fn components(&self, east: bool) -> (f64, f64, bool) {
        if self.unknown || self.size == 0 {
            (0.0, 0.0, false)
        } else {
            let index = usize::from(east);
            (self.ascent[index], self.descent[index], true)
        }
    }
    fn natural(&self, east: bool) -> f64 {
        let index = usize::from(east);
        self.ascent[index] + self.descent[index]
    }
    // Word line advance is used by cell minima and the raw numbering calculation.
    fn word_spacing(&self, p: &ParaDelta, east: bool) -> f64 {
        let rule = if p.line.is_none() { 0 } else { p.line_rule.unwrap_or(0) };
        let line = f64::from(p.line.unwrap_or(240));
        // Unknown metrics retain the existing raw multiplier / specified minimum fallback.
        let natural = if self.unknown { f64::from(self.size) } else { self.natural(east) };
        match rule {
            1 => exact_line_height(p).expect("exact spacing has an explicit line") as f64,
            2 => {
                if self.unknown {
                    line * 5.0
                } else {
                    natural.max(line * 5.0)
                }
            }
            _ => natural * line / 240.0,
        }
    }
    pub(super) fn word_line(&self, p: &ParaDelta, east: bool) -> Result<i32> {
        let height = self.word_spacing(p, east);
        let height = units::canonical_float(height.round())?;
        HwpUnit::new(height as i32)
            .map(|h| h.as_i32())
            .map_err(|e| DocxError::invalid("#format", "line", e.to_string()))
    }
    pub(super) fn marker_before(&self, body: &Self, p: &ParaDelta) -> Result<i32> {
        if self.unknown || body.unknown || self.size == 0 || body.size == 0 {
            return Ok(0);
        }
        // Compare unrounded Word advances. Exact spacing has equal advances;
        // atLeast clamps the composite and body, and auto scales the difference.
        // A numbering head uses the ordinary font advance, without the East Asian
        // paragraph grid expansion used for body line projection.
        let delta = (self.word_spacing(p, false) - body.word_spacing(p, false)).max(0.0);
        let delta = units::canonical_float(delta)?;
        HwpUnit::new(delta.round() as i32)
            .map(|h| h.as_i32())
            .map_err(|e| DocxError::invalid("#format", "spacing", e.to_string()))
    }
}
