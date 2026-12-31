//! Apply phase: promote approved candidates to named ClickHere
//! fields.
//!
//! All-or-nothing: the whole spec set preflights against a fresh plan of the
//! current document (spec↔candidate identity, marker equality, name
//! uniqueness against both the spec set and existing document fields,
//! coverage of every unguarded candidate) BEFORE any mutation. The mutation
//! walker uses the supported candidate paths. Every approved address must be
//! consumed on a copy before it replaces the caller's document.

use std::collections::HashMap;
use std::fmt;
use std::ops::Range;

use hwpforge_core::run::{Run, RunContent};
use hwpforge_core::{Control, Document, Draft, Paragraph};
use hwpforge_foundation::FieldType;

use super::detect::BuiltinPattern;
use super::plan::{plan, StampCandidate};
use hwpforge_core::field_inventory::FieldInventory;

/// Caller decision for one candidate. The caller map is the only source of
/// final field names — no auto-derived names, no suffixes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum StampAction {
    /// Promote to a named ClickHere field.
    Field {
        /// Unique field name (unique across specs AND existing fields).
        name: String,
        /// Optional hint; defaults to the field name. CR/LF runs and adjacent
        /// ASCII spaces become one space; the original marker remains the body.
        hint: Option<String>,
    },
    /// Explicitly leave this candidate unstamped.
    Ignore,
}

/// One approved candidate: identity (section/path/span/marker) + action.
///
/// Identity must match a live plan candidate exactly — a stale span or
/// edited document fails preflight instead of stamping the wrong text.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct StampSpec {
    /// Zero-based section index (from [`StampCandidate::section`]).
    pub section: usize,
    /// Semantic slot path (from [`StampCandidate::path`]).
    pub path: String,
    /// UTF-8 byte span within the slot text (from [`StampCandidate::span`]).
    pub span: Range<usize>,
    /// Original marker text, verified against the document.
    pub marker: String,
    /// What to do with this candidate.
    pub action: StampAction,
}

/// One field created by [`apply`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct StampedField {
    /// The field name (unique in the output document).
    pub name: String,
    /// Section index.
    pub section: usize,
    /// Pre-stamp semantic slot path (`source_location` — run indices shift
    /// after the split, so this addresses the ORIGINAL document).
    pub path: String,
    /// UTF-8 byte span of the marker within the original slot text.
    pub span: Range<usize>,
    /// The original marker, now the field's body.
    pub marker: String,
    /// Which detector produced the candidate (manifest provenance).
    pub pattern: BuiltinPattern,
}

/// Result of a successful [`apply`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StampOutcome {
    /// Fields created, in spec order.
    pub stamped: Vec<StampedField>,
    /// Number of explicitly ignored candidates.
    pub ignored: usize,
    /// Guarded candidates left untouched because no spec approved them.
    pub skipped_guarded: Vec<StampCandidate>,
}

/// `stamp` preflight failure — nothing was modified.
#[derive(Debug)]
#[non_exhaustive]
pub enum StampError {
    /// Spec does not match any live candidate (path/span drift or the
    /// document changed since planning).
    /// Nesting depth above 32 also uses this variant (diagnostic in `path`).
    /// Planning again gives the same rejection.
    UnknownSpec {
        /// Spec's section index.
        section: usize,
        /// Spec's slot path.
        path: String,
        /// Spec's span.
        span: Range<usize>,
    },
    /// Spec marker differs from the document's marker at that span.
    MarkerMismatch {
        /// Slot path.
        path: String,
        /// Marker the spec claimed.
        expected: String,
        /// Marker actually in the document.
        found: String,
    },
    /// Two specs target the same candidate.
    DuplicateSpec {
        /// Slot path.
        path: String,
        /// Duplicated span.
        span: Range<usize>,
    },
    /// Two specs claim the same field name.
    DuplicateName {
        /// The duplicated name.
        name: String,
    },
    /// A spec's name collides with an existing field in the document.
    NameCollision {
        /// The colliding name.
        name: String,
    },
    /// An unguarded candidate has no spec — every candidate must be named
    /// or explicitly ignored.
    UncoveredCandidate {
        /// Section index.
        section: usize,
        /// Slot path.
        path: String,
        /// Candidate span.
        span: Range<usize>,
        /// Candidate marker.
        marker: String,
    },
    /// A field name is empty.
    EmptyName,
}

impl fmt::Display for StampError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownSpec { section, path, span } => write!(
                f,
                "spec matches no live candidate: section {section}, {path} [{}..{}]",
                span.start, span.end
            ),
            Self::MarkerMismatch { path, expected, found } => {
                write!(f, "marker mismatch at {path}: spec {expected:?}, document {found:?}")
            }
            Self::DuplicateSpec { path, span } => {
                write!(f, "duplicate specs for {path} [{}..{}]", span.start, span.end)
            }
            Self::DuplicateName { name } => write!(f, "duplicate field name {name:?}"),
            Self::NameCollision { name } => {
                write!(f, "field name {name:?} already exists in the document")
            }
            Self::UncoveredCandidate { section, path, span, marker } => write!(
                f,
                "unguarded candidate {marker:?} (section {section}, {path} [{}..{}]) has no \
                 spec — name it or ignore it explicitly",
                span.start, span.end
            ),
            Self::EmptyName => write!(f, "field name must not be empty"),
        }
    }
}

impl std::error::Error for StampError {}

/// Applies the approved spec set to the document, all-or-nothing.
///
/// Preflight failures return [`StampError`] with the document untouched.
/// Guarded candidates without a spec are skipped (reported in the outcome);
/// a spec that names a guarded candidate is an explicit approval and is
/// applied.
///
/// # Errors
///
/// See [`StampError`] — request and application checks leave the document untouched.
/// Nesting depth above 32 is rejected as [`StampError::UnknownSpec`], with the
/// depth diagnostic in `path` and an empty span; planning again gives the same rejection.
pub fn apply(
    document: &mut Document<Draft>,
    specs: &[StampSpec],
) -> Result<StampOutcome, StampError> {
    let planned = preflight_text(document, specs)?;
    commit_text(document, planned)
}

#[derive(Clone)]
pub(super) struct TextApplyPlan {
    pub(super) edits: Vec<PlannedTextEdit>,
    pub(super) ignored: usize,
    pub(super) skipped_guarded: Vec<StampCandidate>,
}

#[derive(Clone)]
pub(super) struct PlannedTextEdit {
    pub(super) spec: StampSpec,
    pub(super) pattern: BuiltinPattern,
    pub(super) hint: String,
}

pub(super) fn preflight_text(
    document: &Document<Draft>,
    specs: &[StampSpec],
) -> Result<TextApplyPlan, StampError> {
    // 이것을 실패시키는 것: apply의 깊이 관문 삭제.
    for (section, value) in document.sections().iter().enumerate() {
        value.check_nesting_depth().map_err(|error| StampError::UnknownSpec {
            section,
            path: error.to_string().replace("section=0", &format!("section={section}")),
            span: 0..0,
        })?;
    }

    let candidates = plan(document);

    // ── preflight ───────────────────────────────────────────────────
    let mut by_key: HashMap<String, &StampCandidate> = HashMap::new();
    for c in &candidates {
        by_key.insert(candidate_key(c.section, &c.path, &c.span), c);
    }

    let mut seen_spec_keys: HashMap<String, ()> = HashMap::new();
    let mut names: HashMap<&str, ()> = HashMap::new();
    for spec in specs {
        let key = candidate_key(spec.section, &spec.path, &spec.span);
        let Some(candidate) = by_key.get(&key) else {
            return Err(StampError::UnknownSpec {
                section: spec.section,
                path: spec.path.clone(),
                span: spec.span.clone(),
            });
        };
        if candidate.marker != spec.marker {
            return Err(StampError::MarkerMismatch {
                path: spec.path.clone(),
                expected: spec.marker.clone(),
                found: candidate.marker.clone(),
            });
        }
        if seen_spec_keys.insert(key, ()).is_some() {
            return Err(StampError::DuplicateSpec {
                path: spec.path.clone(),
                span: spec.span.clone(),
            });
        }
        if let StampAction::Field { name, .. } = &spec.action {
            if name.is_empty() {
                return Err(StampError::EmptyName);
            }
            if names.insert(name, ()).is_some() {
                return Err(StampError::DuplicateName { name: name.clone() });
            }
        }
    }

    let existing: Vec<String> = FieldInventory::from_sections(document.sections())
        .fields()
        .iter()
        .filter_map(|f| f.name().clone())
        .collect();

    for name in &existing {
        if names.contains_key(name.as_str()) {
            return Err(StampError::NameCollision { name: name.clone() });
        }
    }

    // Every unguarded candidate must be covered; uncovered guarded ones
    // are skipped and reported.
    let mut skipped_guarded = Vec::new();
    for c in &candidates {
        let key = candidate_key(c.section, &c.path, &c.span);
        if seen_spec_keys.contains_key(&key) {
            continue;
        }
        if c.guard.is_some() {
            skipped_guarded.push(c.clone());
        } else {
            return Err(StampError::UncoveredCandidate {
                section: c.section,
                path: c.path.clone(),
                span: c.span.clone(),
                marker: c.marker.clone(),
            });
        }
    }

    let mut edits = Vec::new();
    let mut ignored = 0;
    for spec in specs {
        match spec.action {
            StampAction::Ignore => ignored += 1,
            StampAction::Field { ref name, ref hint } => edits.push(PlannedTextEdit {
                hint: super::clean_hint(hint.as_deref().unwrap_or(name), "", "", &mut Vec::new()),
                pattern: by_key[&candidate_key(spec.section, &spec.path, &spec.span)].pattern,
                spec: spec.clone(),
            }),
        }
    }
    Ok(TextApplyPlan { edits, ignored, skipped_guarded })
}

#[cfg(test)]
thread_local! { pub(super) static SKIP_APPROVED_TARGET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

pub(super) fn commit_text(
    document: &mut Document<Draft>,
    plan: TextApplyPlan,
) -> Result<StampOutcome, StampError> {
    let mut index = SpecIndex::default();
    for (order, edit) in plan.edits.iter().enumerate() {
        let StampAction::Field { name, .. } = &edit.spec.action else {
            unreachable!("only Field edits are planned")
        };
        index.by_slot.entry(slot_key(edit.spec.section, &edit.spec.path)).or_default().push(
            ApprovedField {
                span: edit.spec.span.clone(),
                marker: edit.spec.marker.clone(),
                name: name.clone(),
                hint: edit.hint.clone(),
                order,
            },
        );
    }
    for fields in index.by_slot.values_mut() {
        fields.sort_by_key(|field| field.span.start);
    }
    let mut copy = document.clone();
    let mut consumed = vec![false; plan.edits.len()];
    let mut stamped = Vec::new();
    let mut first_error = None;
    visit_stamp_paragraphs_mut(&mut copy, &mut |section, prefix, paragraph| {
        let result = (|| {
            // Moving is enough: a failed edit discards the whole copy.
            let mut runs = Vec::with_capacity(paragraph.runs.len());
            for (run_index, run) in std::mem::take(&mut paragraph.runs).into_iter().enumerate() {
                let path = format!("{prefix}.runs[{run_index}].text");
                let Some(fields) = index.by_slot.remove(&slot_key(section, &path)) else {
                    runs.push(run);
                    continue;
                };
                #[cfg(test)]
                if SKIP_APPROVED_TARGET.replace(false) {
                    runs.push(run);
                    continue;
                }
                let fragments = split_text_run(&run, &fields).map_err(|error| match error {
                    StampError::UnknownSpec { span, .. } => {
                        StampError::UnknownSpec { section, path: path.clone(), span }
                    }
                    StampError::MarkerMismatch { expected, found, .. } => {
                        StampError::MarkerMismatch { path: path.clone(), expected, found }
                    }
                    other => other,
                })?;
                runs.extend(fragments);
                for field in fields {
                    consumed[field.order] = true;
                    stamped.push((
                        field.order,
                        StampedField {
                            name: field.name,
                            section,
                            path: path.clone(),
                            span: field.span,
                            marker: field.marker,
                            pattern: plan.edits[field.order].pattern,
                        },
                    ));
                }
            }
            paragraph.runs = runs;
            Ok(())
        })();
        if let Err(error) = result {
            first_error.get_or_insert(error);
        }
    });
    if let Some(error) = first_error {
        return Err(error);
    }
    if let Some((_, edit)) = plan.edits.iter().enumerate().find(|(order, _)| !consumed[*order]) {
        return Err(StampError::UnknownSpec {
            section: edit.spec.section,
            path: edit.spec.path.clone(),
            span: edit.spec.span.clone(),
        });
    }
    stamped.sort_by_key(|(order, _)| *order);
    *document = copy;
    Ok(StampOutcome {
        stamped: stamped.into_iter().map(|(_, field)| field).collect(),
        ignored: plan.ignored,
        skipped_guarded: plan.skipped_guarded,
    })
}

pub(super) fn split_text_run(run: &Run, fields: &[ApprovedField]) -> Result<Vec<Run>, StampError> {
    let RunContent::Text(text) = &run.content else {
        return Err(StampError::UnknownSpec {
            section: 0,
            path: String::new(),
            span: fields[0].span.clone(),
        });
    };
    let mut runs = Vec::new();
    let mut cursor = 0;
    for field in fields {
        match text.get(field.span.clone()) {
            Some(marker) if marker == field.marker => {}
            found => {
                return Err(StampError::MarkerMismatch {
                    path: String::new(),
                    expected: field.marker.clone(),
                    found: found.unwrap_or_default().into(),
                })
            }
        }
        if field.span.start > cursor {
            runs.push(Run::text(&text[cursor..field.span.start], run.char_shape_id));
        }
        runs.push(Run::control(
            Control::Field {
                field_type: FieldType::ClickHere,
                hint_text: Some(field.hint.clone()),
                help_text: None,
                name: Some(field.name.clone()),
                display_text: field.marker.clone(),
            },
            run.char_shape_id,
        ));
        cursor = field.span.end;
    }
    if cursor < text.len() {
        runs.push(Run::text(&text[cursor..], run.char_shape_id));
    }
    Ok(runs)
}

fn candidate_key(section: usize, path: &str, span: &Range<usize>) -> String {
    format!("{section}:{path}:{}:{}", span.start, span.end)
}

fn slot_key(section: usize, path: &str) -> String {
    format!("{section}:{path}")
}

#[derive(Debug, Clone)]
pub(super) struct ApprovedField {
    pub(super) span: Range<usize>,
    pub(super) marker: String,
    pub(super) name: String,
    pub(super) hint: String,
    pub(super) order: usize,
}

#[derive(Debug, Default)]
struct SpecIndex {
    /// `"{section}:{slot path}"` → approved fields, sorted by span start.
    by_slot: HashMap<String, Vec<ApprovedField>>,
}

// ── mutation walker — MUST mirror collect_stamp_text_slots paths ──

pub(super) fn visit_stamp_paragraphs_mut(
    document: &mut Document<Draft>,
    visitor: &mut impl FnMut(usize, &str, &mut Paragraph),
) {
    for (section_idx, section) in document.sections_mut().iter_mut().enumerate() {
        transform_paragraphs(&mut section.paragraphs, "paragraphs", section_idx, visitor);
        let header_count = section.headers.len();
        for (idx, header) in section.headers.iter_mut().enumerate() {
            let prefix = if header_count == 1 {
                "header.paragraphs".to_string()
            } else {
                format!("headers[{idx}].paragraphs")
            };
            transform_paragraphs(&mut header.paragraphs, &prefix, section_idx, visitor);
        }
        let footer_count = section.footers.len();
        for (idx, footer) in section.footers.iter_mut().enumerate() {
            let prefix = if footer_count == 1 {
                "footer.paragraphs".to_string()
            } else {
                format!("footers[{idx}].paragraphs")
            };
            transform_paragraphs(&mut footer.paragraphs, &prefix, section_idx, visitor);
        }
    }
}

fn transform_paragraphs(
    paragraphs: &mut [Paragraph],
    prefix: &str,
    section_idx: usize,
    visitor: &mut impl FnMut(usize, &str, &mut Paragraph),
) {
    for (paragraph_idx, paragraph) in paragraphs.iter_mut().enumerate() {
        let paragraph_prefix = format!("{prefix}[{paragraph_idx}]");

        // 1) recurse into nested containers (paths are independent of the
        //    run rebuild below, which only replaces Text runs)
        for (run_idx, run) in paragraph.runs.iter_mut().enumerate() {
            let run_prefix = format!("{paragraph_prefix}.runs[{run_idx}]");
            match &mut run.content {
                RunContent::Table(table) => {
                    let table_prefix = format!("{run_prefix}.table");
                    if let Some(caption) = table.caption.as_mut() {
                        transform_paragraphs(
                            &mut caption.paragraphs,
                            &format!("{table_prefix}.caption.paragraphs"),
                            section_idx,
                            visitor,
                        );
                    }
                    for (row_idx, row) in table.rows.iter_mut().enumerate() {
                        for (cell_idx, cell) in row.cells.iter_mut().enumerate() {
                            transform_paragraphs(
                                &mut cell.paragraphs,
                                &format!(
                                    "{table_prefix}.rows[{row_idx}].cells[{cell_idx}].paragraphs"
                                ),
                                section_idx,
                                visitor,
                            );
                        }
                    }
                }
                RunContent::Image(image) => {
                    if let Some(caption) = image.caption.as_mut() {
                        transform_paragraphs(
                            &mut caption.paragraphs,
                            &format!("{run_prefix}.image.caption.paragraphs"),
                            section_idx,
                            visitor,
                        );
                    }
                }
                RunContent::Control(control) => {
                    transform_control(
                        control,
                        &format!("{run_prefix}.control"),
                        section_idx,
                        visitor,
                    );
                }
                _ => {}
            }
        }

        visitor(section_idx, &paragraph_prefix, paragraph);
    }
}

fn transform_control(
    control: &mut Control,
    prefix: &str,
    section_idx: usize,
    visitor: &mut impl FnMut(usize, &str, &mut Paragraph),
) {
    match control {
        Control::TextBox { paragraphs, caption, .. } => {
            transform_paragraphs(
                paragraphs,
                &format!("{prefix}.textbox.paragraphs"),
                section_idx,
                visitor,
            );
            if let Some(caption) = caption.as_mut() {
                transform_paragraphs(
                    &mut caption.paragraphs,
                    &format!("{prefix}.textbox.caption.paragraphs"),
                    section_idx,
                    visitor,
                );
            }
        }
        Control::Footnote { paragraphs, .. } => {
            transform_paragraphs(
                paragraphs,
                &format!("{prefix}.footnote.paragraphs"),
                section_idx,
                visitor,
            );
        }
        Control::Endnote { paragraphs, .. } => {
            transform_paragraphs(
                paragraphs,
                &format!("{prefix}.endnote.paragraphs"),
                section_idx,
                visitor,
            );
        }
        Control::Ellipse { paragraphs, caption, .. } => {
            transform_paragraphs(
                paragraphs,
                &format!("{prefix}.ellipse.paragraphs"),
                section_idx,
                visitor,
            );
            if let Some(caption) = caption.as_mut() {
                transform_paragraphs(
                    &mut caption.paragraphs,
                    &format!("{prefix}.ellipse.caption.paragraphs"),
                    section_idx,
                    visitor,
                );
            }
        }
        Control::Polygon { paragraphs, caption, .. } => {
            transform_paragraphs(
                paragraphs,
                &format!("{prefix}.polygon.paragraphs"),
                section_idx,
                visitor,
            );
            if let Some(caption) = caption.as_mut() {
                transform_paragraphs(
                    &mut caption.paragraphs,
                    &format!("{prefix}.polygon.caption.paragraphs"),
                    section_idx,
                    visitor,
                );
            }
        }
        Control::Rect { caption: Some(caption), .. } => {
            transform_paragraphs(
                &mut caption.paragraphs,
                &format!("{prefix}.rect.caption.paragraphs"),
                section_idx,
                visitor,
            );
        }
        Control::Line { caption: Some(caption), .. } => {
            transform_paragraphs(
                &mut caption.paragraphs,
                &format!("{prefix}.line.caption.paragraphs"),
                section_idx,
                visitor,
            );
        }
        Control::Arc { caption: Some(caption), .. } => {
            transform_paragraphs(
                &mut caption.paragraphs,
                &format!("{prefix}.arc.caption.paragraphs"),
                section_idx,
                visitor,
            );
        }
        Control::Curve { caption: Some(caption), .. } => {
            transform_paragraphs(
                &mut caption.paragraphs,
                &format!("{prefix}.curve.caption.paragraphs"),
                section_idx,
                visitor,
            );
        }
        Control::ConnectLine { caption: Some(caption), .. } => {
            transform_paragraphs(
                &mut caption.paragraphs,
                &format!("{prefix}.connect_line.caption.paragraphs"),
                section_idx,
                visitor,
            );
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use hwpforge_core::page::PageSettings;
    use hwpforge_core::table::{Table, TableCell, TableRow};
    use hwpforge_core::Section;
    use hwpforge_foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};

    use super::super::detect::BuiltinPattern;
    use super::*;

    pub(super) fn text_para(text: &str) -> Paragraph {
        Paragraph::with_runs(vec![Run::text(text, CharShapeIndex::new(0))], ParaShapeIndex::new(0))
    }

    pub(super) fn doc_with_paras(paras: Vec<Paragraph>) -> Document {
        let mut doc = Document::new();
        doc.add_section(Section::with_paragraphs(paras, PageSettings::default()));
        doc
    }

    pub(super) fn field_spec(c: &StampCandidate, name: &str) -> StampSpec {
        StampSpec {
            section: c.section,
            path: c.path.clone(),
            span: c.span.clone(),
            marker: c.marker.clone(),
            action: StampAction::Field { name: name.to_string(), hint: None },
        }
    }

    fn ignore_spec(c: &StampCandidate) -> StampSpec {
        StampSpec {
            section: c.section,
            path: c.path.clone(),
            span: c.span.clone(),
            marker: c.marker.clone(),
            action: StampAction::Ignore,
        }
    }

    // ── preflight rejections (document must stay untouched) ─────────

    #[test]
    fn uncovered_unguarded_candidate_rejects() {
        let mut doc = doc_with_paras(vec![text_para("성명: (   )")]);
        let before = doc.clone();
        let err = apply(&mut doc, &[]).unwrap_err();
        assert!(matches!(err, StampError::UncoveredCandidate { .. }), "got {err}");
        assert_eq!(doc, before, "preflight failure must not modify the document");
    }

    #[test]
    fn unknown_spec_rejects() {
        let mut doc = doc_with_paras(vec![text_para("성명: (   )")]);
        let c = plan(&doc).remove(0);
        let mut spec = field_spec(&c, "성명");
        spec.span = 0..1; // stale span
        let err = apply(&mut doc, &[spec]).unwrap_err();
        assert!(matches!(err, StampError::UnknownSpec { .. }), "got {err}");
    }

    #[test]
    fn duplicate_name_rejects() {
        let mut doc = doc_with_paras(vec![text_para("성명 (   ) 소속 (  )")]);
        let cs = plan(&doc);
        assert_eq!(cs.len(), 2);
        let specs = vec![field_spec(&cs[0], "같은이름"), field_spec(&cs[1], "같은이름")];
        let err = apply(&mut doc, &specs).unwrap_err();
        assert!(matches!(err, StampError::DuplicateName { .. }), "got {err}");
    }

    #[test]
    fn name_collision_with_existing_field_rejects() {
        let mut para = Paragraph::new(ParaShapeIndex::new(0));
        para.add_run(Run::control(
            Control::Field {
                field_type: FieldType::ClickHere,
                hint_text: Some("기존".to_string()),
                help_text: None,
                name: Some("성명".to_string()),
                display_text: String::new(),
            },
            CharShapeIndex::new(0),
        ));
        let mut doc = doc_with_paras(vec![para, text_para("(   )")]);
        let c = plan(&doc).remove(0);
        let err = apply(&mut doc, &[field_spec(&c, "성명")]).unwrap_err();
        assert!(matches!(err, StampError::NameCollision { .. }), "got {err}");
    }

    #[test]
    fn empty_name_rejects() {
        let mut doc = doc_with_paras(vec![text_para("(   )")]);
        let c = plan(&doc).remove(0);
        let err = apply(&mut doc, &[field_spec(&c, "")]).unwrap_err();
        assert!(matches!(err, StampError::EmptyName), "got {err}");
    }

    // ── guarded candidates ──────────────────────────────────────────

    #[test]
    fn guarded_without_spec_is_skipped_and_reported() {
        let mut doc = doc_with_paras(vec![text_para("※ 해당하는 항목의 □에 표시")]);
        let before = doc.clone();
        let outcome = apply(&mut doc, &[]).unwrap();
        assert!(outcome.stamped.is_empty());
        assert_eq!(outcome.skipped_guarded.len(), 1);
        assert_eq!(doc, before, "skipped guard must leave the document unchanged");
    }

    #[test]
    fn guarded_with_spec_is_applied() {
        let mut doc = doc_with_paras(vec![text_para("※ 신청인 (인)")]);
        let c = plan(&doc).remove(0);
        assert!(c.guard.is_some());
        let outcome = apply(&mut doc, &[field_spec(&c, "신청인도장")]).unwrap();
        assert_eq!(outcome.stamped.len(), 1);
        assert!(outcome.skipped_guarded.is_empty());
        assert_eq!(plan(&doc).len(), 0, "stamped marker must no longer be a candidate");
    }

    // ── successful application ──────────────────────────────────────

    #[test]
    fn apply_splits_run_and_preserves_surroundings() {
        let mut doc = doc_with_paras(vec![text_para("성명: (   ) 끝")]);
        let c = plan(&doc).remove(0);
        let outcome = apply(&mut doc, &[field_spec(&c, "성명")]).unwrap();
        assert_eq!(outcome.stamped.len(), 1);

        let runs = &doc.sections()[0].paragraphs[0].runs;
        assert_eq!(runs.len(), 3, "prefix text + field + suffix text");
        assert_eq!(runs[0].content.as_text(), Some("성명: "));
        match &runs[1].content {
            RunContent::Control(control) => match control.as_ref() {
                Control::Field {
                    field_type: FieldType::ClickHere,
                    name,
                    hint_text,
                    display_text,
                    ..
                } => {
                    assert_eq!(name.as_deref(), Some("성명"));
                    // 이것을 실패시키는 것: 기본 안내문을 표시 글자로 되돌리기.
                    assert_eq!(hint_text.as_deref(), Some("성명"), "hint defaults to name");
                    assert_eq!(display_text, "(   )", "body keeps the marker verbatim");
                }
                other => panic!("expected ClickHere field, got {other:?}"),
            },
            other => panic!("expected control run, got {other:?}"),
        }
        assert_eq!(runs[2].content.as_text(), Some(" 끝"));
        assert_eq!(plan(&doc).len(), 0, "re-plan after stamping must be empty");
    }

    #[test]
    fn apply_multiple_markers_in_one_run() {
        let mut doc = doc_with_paras(vec![text_para("□ 예 □ 아니오")]);
        let cs = plan(&doc);
        assert_eq!(cs.len(), 2);
        let specs = vec![field_spec(&cs[0], "예"), field_spec(&cs[1], "아니오")];
        let outcome = apply(&mut doc, &specs).unwrap();
        assert_eq!(outcome.stamped.len(), 2);

        let runs = &doc.sections()[0].paragraphs[0].runs;
        // field(□) + " 예 " + field(□) + " 아니오"
        assert_eq!(runs.len(), 4);
        let is_field = |content: &RunContent| matches!(content, RunContent::Control(c) if matches!(c.as_ref(), Control::Field { .. }));
        assert!(is_field(&runs[0].content));
        assert_eq!(runs[1].content.as_text(), Some(" 예 "));
        assert!(is_field(&runs[2].content));
        assert_eq!(runs[3].content.as_text(), Some(" 아니오"));
    }

    #[test]
    fn ignore_action_is_counted_and_leaves_text_alone() {
        let mut doc = doc_with_paras(vec![text_para("금액: (   )억원")]);
        let before = doc.clone();
        let c = plan(&doc).remove(0);
        let outcome = apply(&mut doc, &[ignore_spec(&c)]).unwrap();
        assert_eq!(outcome.ignored, 1);
        assert!(outcome.stamped.is_empty());
        assert_eq!(doc, before);
    }

    #[test]
    fn stamped_cell_candidate_round_trips_through_plan() {
        let width = HwpUnit::new(1000).unwrap();
        let row = TableRow::new(vec![TableCell::new(vec![text_para("□ 동의")], width)]);
        let mut host = Paragraph::new(ParaShapeIndex::new(0));
        host.add_run(Run::table(Table::new(vec![row]), CharShapeIndex::new(0)));
        let mut doc = doc_with_paras(vec![host]);

        let c = plan(&doc).remove(0);
        assert_eq!(c.pattern, BuiltinPattern::Checkbox);
        let outcome = apply(&mut doc, &[field_spec(&c, "동의여부")]).unwrap();
        assert_eq!(outcome.stamped.len(), 1);
        assert_eq!(plan(&doc).len(), 0);
    }

    // ── coverage mirror: every container the planner sees, the
    //    transformer must reach ────────────────────────────────────────

    #[test]
    fn mutation_walker_reaches_every_planned_container() {
        // Body + table cell + table caption + textbox(+caption) + footnote
        // + endnote + rect caption — one marker each. Stamp all candidates,
        // then re-plan must be empty; any walker asymmetry leaves a
        // candidate behind (or trips the debug_assert in the rebuild).
        use hwpforge_core::caption::{Caption, CaptionSide};

        let width = HwpUnit::new(1000).unwrap();
        let mut table = Table::new(vec![TableRow::new(vec![TableCell::new(
            vec![text_para("셀 (   )")],
            width,
        )])]);
        table.caption = Some(Caption::new(vec![text_para("캡션 □")], CaptionSide::default()));
        let mut host = Paragraph::new(ParaShapeIndex::new(0));
        host.add_run(Run::table(table, CharShapeIndex::new(0)));

        let mut controls = Paragraph::new(ParaShapeIndex::new(0));
        controls.add_run(Run::control(
            Control::TextBox {
                frame: hwpforge_core::ObjectFrame::new(),
                text_margin: None,
                paragraphs: vec![text_para("글상자 (  )")],
                width,
                height: width,
                placement: None,
                caption: Some(Caption::new(
                    vec![text_para("글상자캡션 ☑")],
                    CaptionSide::default(),
                )),
                style: None,
                text_vertical_align: hwpforge_foundation::VerticalAlign::default(),
            },
            CharShapeIndex::new(0),
        ));
        controls.add_run(Run::control(
            Control::Footnote { inst_id: None, paragraphs: vec![text_para("각주 (인)")] },
            CharShapeIndex::new(0),
        ));
        controls.add_run(Run::control(
            Control::Endnote { inst_id: None, paragraphs: vec![text_para("미주 □")] },
            CharShapeIndex::new(0),
        ));
        controls.add_run(Run::control(
            Control::Rect {
                frame: hwpforge_core::ObjectFrame::new(),
                width,
                height: width,
                placement: None,
                caption: Some(Caption::new(vec![text_para("사각형 (  )")], CaptionSide::default())),
                style: None,
            },
            CharShapeIndex::new(0),
        ));

        let mut doc = doc_with_paras(vec![text_para("본문 (  )"), host, controls]);

        let cs = plan(&doc);
        assert_eq!(
            cs.len(),
            8,
            "body/cell/caption/textbox/textbox-caption/footnote/endnote/rect-caption: {cs:?}"
        );
        let specs: Vec<StampSpec> =
            cs.iter().enumerate().map(|(i, c)| field_spec(c, &format!("필드{i}"))).collect();
        let outcome = apply(&mut doc, &specs).unwrap();
        assert_eq!(outcome.stamped.len(), 8);
        assert_eq!(plan(&doc).len(), 0, "walker must reach every planned container");
    }
}

#[cfg(test)]
mod atomic_tests {
    use super::tests::{doc_with_paras, field_spec, text_para};
    use super::*;
    use hwpforge_foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};

    fn excluded_documents() -> Vec<(Document<Draft>, &'static str)> {
        use hwpforge_core::control::{FieldBoundary, FieldStart, GroupChild};
        use hwpforge_core::section::MasterPage;
        let mut para = text_para("( )");
        para.add_run(Run::control(
            Control::Field {
                field_type: FieldType::ClickHere,
                hint_text: Some("기존".into()),
                help_text: None,
                name: Some("기존".into()),
                display_text: "기존".into(),
            },
            CharShapeIndex::new(0),
        ));
        use hwpforge_core::table::{Table, TableCell, TableRow};
        para.add_run(Run::table(
            // The label makes the empty cell a candidate wherever the scope allows it.
            Table::new(vec![TableRow::new(vec![
                TableCell::new(vec![text_para("라벨")], HwpUnit::new(8000).unwrap()),
                TableCell::new(vec![text_para("")], HwpUnit::new(8000).unwrap()),
            ])]),
            CharShapeIndex::new(0),
        ));
        let group = Control::Group {
            children: vec![GroupChild::Shape(Control::text_box(
                vec![para.clone()],
                HwpUnit::ZERO,
                HwpUnit::ZERO,
            ))],
            width: HwpUnit::ZERO,
            height: HwpUnit::ZERO,
            frame: hwpforge_core::ObjectFrame::new(),
            placement: None,
            inst_id: None,
        };
        let memo = Control::memo(vec![para.clone()]);
        let mut start = FieldStart::default();
        start.id = "outer".into();
        start.kind = "BOOKMARK".into();
        start.annotation = Some(vec![para.clone()]);
        let annotation = Control::FieldBoundary { boundary: FieldBoundary::Start(Box::new(start)) };
        let mut result = Vec::new();
        for (control, path) in [
            (group, "paragraphs[0].runs[0].control.group.children[0].textbox.paragraphs[0].runs[0].text"),
            (memo, "paragraphs[0].runs[0].control.memo.paragraphs[0].runs[0].text"),
            (annotation, "paragraphs[0].runs[0].control.annotation.paragraphs[0].runs[0].text"),
        ] {
            let mut host = Paragraph::with_runs(vec![Run::control(control, CharShapeIndex::new(0))], ParaShapeIndex::new(0));
            if path.contains(".annotation.") {
                host.add_run(Run::control(Control::FieldBoundary { boundary: FieldBoundary::End { begin_id: "outer".into(), field_id: "".into() } }, CharShapeIndex::new(0)));
            }
            result.push((doc_with_paras(vec![host]), path));
        }
        let mut master = doc_with_paras(vec![text_para("평문")]);
        master.sections_mut()[0].master_pages =
            Some(vec![MasterPage::new(Default::default(), vec![para])]);
        result.push((master, "master_pages[0].paragraphs[0].runs[0].text"));
        result
    }

    // 이것을 실패시키는 것: 제외 문자열 각각 삭제 또는 본문까지 후보에서 제외.
    #[test]
    fn stamp_scope_matches_field_editability() {
        use hwpforge_core::field_inventory::FieldEditability;
        for (doc, path) in excluded_documents() {
            assert_eq!(plan(&doc).len(), 0, "{path}");
            assert_eq!(super::super::plan_cells(&doc).candidates.len(), 0, "{path}");
            let inventory = FieldInventory::from_sections(doc.sections());
            let field = inventory
                .fields()
                .iter()
                .find(|field| field.name().as_deref() == Some("기존"))
                .unwrap();
            assert_eq!(field.editability(), FieldEditability::UnsupportedRange, "{path}");
            assert!(!super::super::stamp_scope_supported(path));
        }
        use hwpforge_core::table::{Table, TableCell, TableRow};
        let table = Table::new(vec![TableRow::new(vec![
            TableCell::new(vec![text_para("라벨")], HwpUnit::new(8000).unwrap()),
            TableCell::new(vec![text_para("")], HwpUnit::new(8000).unwrap()),
        ])]);
        let body = doc_with_paras(vec![
            text_para("( )"),
            Paragraph::with_runs(
                vec![Run::table(table, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            ),
        ]);
        assert_eq!(plan(&body).len(), 1);
        assert_eq!(super::super::plan_cells(&body).candidates.len(), 1);
    }

    // 이것을 실패시키는 것: 후보 필터를 적용하지 않은 채 spec을 승인.
    #[test]
    fn stale_scope_specs_are_unknown() {
        for (mut doc, path) in excluded_documents() {
            let spec = StampSpec {
                section: 0,
                path: path.into(),
                span: 0..3,
                marker: "( )".into(),
                action: StampAction::Ignore,
            };
            match apply(&mut doc, &[spec]).unwrap_err() {
                StampError::UnknownSpec { section, path: actual, span } => {
                    assert_eq!(section, 0);
                    assert_eq!(actual, path);
                    assert_eq!(span, 0..3);
                }
                other => panic!("{other:?}"),
            }
        }
    }

    // 이것을 실패시키는 것: 남은 spec 검사 삭제 또는 사본 대신 원본에 적용.
    #[test]
    fn text_commit_missing_target_keeps_document() {
        let mut doc = doc_with_paras(vec![text_para("□"), text_para("( )")]);
        let cs = plan(&doc);
        let mut plan =
            preflight_text(&doc, &[field_spec(&cs[0], "앞"), field_spec(&cs[1], "뒤")]).unwrap();
        // An unreachable approved address simulates a walker omitting its second target.
        plan.edits[1].spec.path = "paragraphs[2].runs[0].text".into();
        let before = doc.clone();
        match commit_text(&mut doc, plan).unwrap_err() {
            StampError::UnknownSpec { section, path, span } => {
                assert_eq!(section, 0);
                assert_eq!(path, "paragraphs[2].runs[0].text");
                assert_eq!(span, 0..3);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(doc, before);
    }

    // 이것을 실패시키는 것: 실제 소비 순서로 outcome을 정렬.
    #[test]
    fn text_preflight_is_read_only_and_commit_keeps_order() {
        let mut doc = doc_with_paras(vec![text_para("□ ( )")]);
        let before = doc.clone();
        let cs = plan(&doc);
        let planned =
            preflight_text(&doc, &[field_spec(&cs[1], "뒤"), field_spec(&cs[0], "앞")]).unwrap();
        assert_eq!(doc, before);
        let outcome = commit_text(&mut doc, planned).unwrap();
        assert_eq!(
            outcome.stamped.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            ["뒤", "앞"]
        );
        let names = doc.sections()[0].paragraphs[0]
            .runs
            .iter()
            .filter_map(|run| match run.content.as_control() {
                Some(Control::Field { name, .. }) => name.as_deref(),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(names, ["앞", "뒤"]);
    }

    // 이것을 실패시키는 것: non-Text를 건너뛰거나 marker 검사 생략.
    #[test]
    fn text_commit_rechecks_target_content() {
        for replacement in [
            Run::control(Control::bookmark("기존"), CharShapeIndex::new(0)),
            Run::text("다름", CharShapeIndex::new(0)),
            Run::text("", CharShapeIndex::new(0)),
        ] {
            let mut doc = doc_with_paras(vec![text_para("□")]);
            let c = plan(&doc).remove(0);
            let planned = preflight_text(&doc, &[field_spec(&c, "새필드")]).unwrap();
            doc.sections_mut()[0].paragraphs[0].runs[0] = replacement;
            let before = doc.clone();
            let error = commit_text(&mut doc, planned).unwrap_err();
            match &before.sections()[0].paragraphs[0].runs[0].content {
                RunContent::Text(text) => match error {
                    StampError::MarkerMismatch { path, expected, found } => {
                        assert_eq!(path, "paragraphs[0].runs[0].text");
                        assert_eq!(expected, "□");
                        let value = match text.as_str() {
                            "다름" => "다",
                            "" => "",
                            _ => unreachable!(),
                        };
                        assert_eq!(found, value);
                    }
                    other => panic!("{other:?}"),
                },
                _ => assert!(matches!(error, StampError::UnknownSpec { .. })),
            }
            assert_eq!(doc, before);
        }
    }
}
