//! Template stamping: promote prose placeholders to named ClickHere
//! fields so downstream [`fill`](crate::HwpxFiller) becomes deterministic.
//!
//! scope — class-A inline text markers only (checkbox glyphs,
//! whitespace-only paren blanks, date blanks, standalone `@`, seal/sign
//! tokens). Cell-position placeholders (class B) are gated behind table
//! addressing; example-content placeholders (class C) are never auto-detected
//! and require explicit caller rules.
//!
//! Design contract:
//! - detection is a **closed** built-in pattern list — no semantic-word
//!   heuristics ("작성"/"기재" are NOT positive signals)
//! - candidates in instruction context (`※`/`【작성방법】`/`(예시)`) are
//!   downgraded to guarded and never auto-applied
//! - two-phase plan/apply: all rules produce a candidate plan, the whole
//!   plan preflights, then applies atomically

mod apply;
mod apply_cells;
mod cells;
mod detect;
mod plan;
pub(crate) mod preserving;
mod request;
mod stamper;

pub use apply::{apply, StampAction, StampError, StampOutcome, StampSpec, StampedField};
pub use apply_cells::{apply_cells, CellStampError, CellStampOutcome, CellStampedField};
pub(crate) use cells::table_in_field;
pub use cells::{plan_cells, CellPlan, CellStampCandidate, LabelDirection, LabelRef, SkippedTable};
pub use detect::{detect_markers, paragraph_guard, BuiltinPattern, GuardReason, MarkerHit};
pub use plan::{plan, StampCandidate};
pub use request::{
    parse_stamp_map, CellLabelClaim, CellStampAction, CellStampSpec, StampMap, StampMapError,
    StampRequestV2, STAMP_MAP_VERSION,
};
// cell editing reuses the stamp admission gate (decode→encode→decode
// no-op equality + ZIP closed-world) so both mutation facades share one
// fail-closed contract.
#[cfg(test)]
pub(crate) use stamper::ZIP_CARRY_CHECKS;
pub(crate) use stamper::{
    admission_compare, check_zip_carry, compare_layout_profile, delta_compare, encode_hwpx,
    first_diff_path, reject_input_content_loss, EncodePurpose,
};
pub use stamper::{
    HwpxStamper, ManifestField, ManifestFieldV2, StampManifest, StampManifestV2, StampMeta,
    StampOriginV2, StampOutcomeV2, StampPlanV2, StampResult, StampResultV2, StamperError,
    STAMP_MANIFEST_V2_VERSION, STAMP_MANIFEST_VERSION,
};

// Match Core field editability without exporting a format-specific Core query.
pub(super) fn stamp_scope_supported(path: &str) -> bool {
    ![".group.", ".memo.", ".annotation.", "master_pages["].iter().any(|part| path.contains(part))
}

/// The label text a stamp suggests and compares. U+001F is how Core holds Hancom's
/// fixed-width space; it cannot be written in an attribute, so a suggested name
/// must not keep it. `set-cell` finds labels by its own rule, where turning it
/// into a space could make another cell match.
fn normalize_label(text: &str) -> String {
    crate::cell_edit::normalize_label(&text.replace('\u{1F}', " "))
}

// Keep hint cleanup at the same boundary as XML-forbidden character removal.
// A field parameter cannot hold U+001F, the fixed-width space, while the body can:
// it becomes a plain space so that both stay equal.
// Only ASCII spaces adjacent to CR/LF collapse; tabs and NBSP survive.
fn clean_hint(
    text: &str,
    part: &str,
    location: &str,
    warnings: &mut Vec<crate::EncodeWarning>,
) -> String {
    let text =
        crate::wire_xml::sanitize_edit_text(text, part, location, warnings).replace('\u{1F}', " ");
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if matches!(c, ' ' | '\r' | '\n') {
            let mut spaces = 1;
            let mut line_break = c != ' ';
            while let Some(next) = chars.next_if(|c| matches!(c, ' ' | '\r' | '\n')) {
                spaces += 1;
                line_break |= next != ' ';
            }
            out.extend(std::iter::repeat_n(' ', if line_break { 1 } else { spaces }));
        } else {
            out.push(c);
        }
    }
    // The decoder reads a parameter containing only XML whitespace as empty.
    if out.trim_matches([' ', '\t', '\r', '\n']).is_empty() {
        out.clear();
    }
    out
}

#[cfg(test)]
mod hint_tests {
    use super::clean_hint;

    // 이것을 실패시키는 것: CR 처리 삭제, LF 처리 삭제, 이어진 줄바꿈을 각각 공백으로 쓰기,
    // 줄바꿈 주변 ASCII 공백을 남기기, 양끝 trim 적용, 탭/NBSP까지 접기, U+001F를 남기기,
    // 금지 문자 정리 생략. XML 공백뿐인 안내문의 빈 문자열 규칙은 기존 계약이다.
    #[test]
    fn hint_cleanup_collapses_break_runs_only() {
        for (input, expected) in [
            ("앞\r\n뒤", "앞 뒤"),
            ("앞\r뒤", "앞 뒤"),
            ("앞\n뒤", "앞 뒤"),
            ("앞\r\n\n\r뒤", "앞 뒤"),
            ("  앞  \n  뒤  ", "  앞 뒤  "),
            ("\n  앞  ", " 앞  "),
            ("  앞  \r", "  앞 "),
            ("  앞  뒤  ", "  앞  뒤  "),
            ("\t앞\t\n\t뒤\u{a0}", "\t앞\t \t뒤\u{a0}"),
            ("앞\u{1f}뒤", "앞 뒤"),
            ("앞\u{1f}\n뒤", "앞 뒤"),
            ("\u{1f}\t", ""),
            ("\u{a0}", "\u{a0}"),
            ("\u{1f}", ""),
            ("앞\0\n뒤", "앞 뒤"),
            ("\r\n\n\r", ""),
        ] {
            let cleaned = clean_hint(input, "", "", &mut Vec::new());
            assert_eq!(cleaned, expected, "{input:?}");
        }
    }
}
