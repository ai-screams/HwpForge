//! Field boundaries and conservative PAGE replacement inside selected ancillary text.
use super::*;
use hwpforge_core::control::{Control, InlinePageKind};
use hwpforge_foundation::CharShapeIndex;

pub(super) struct Field {
    pub(super) simple: bool,
    pub(super) result: bool,
    pub(super) has_result: bool,
    pub(super) location: Location,
    pub(super) command: String,
    eligible: bool,
    nested: bool,
    complex: bool,
    paragraph: usize,
    start: usize,
    evidence_start: usize,
    supplier: Option<CharShapeIndex>,
    position: Option<(usize, usize)>,
}

fn page_command(command: &str) -> bool {
    let command = command.trim_matches([' ', '\t', '\r', '\n']);
    let end = command.find([' ', '\t', '\r', '\n']).unwrap_or(command.len());
    if !command[..end].eq_ignore_ascii_case("PAGE") {
        return false;
    }
    let rest = command[end..].trim_matches([' ', '\t', '\r', '\n']);
    rest.is_empty()
        || rest.strip_prefix("\\*").is_some_and(|s| {
            s.trim_matches([' ', '\t', '\r', '\n']).eq_ignore_ascii_case("MERGEFORMAT")
        })
}

impl Body<'_> {
    // Validate selected compatibility content, including fields inside omitted objects and slots.
    pub(super) fn check_field_start(&mut self, e: &Element, at: &Location) -> Result<()> {
        if e.namespace_id != W_NS.0 {
            return Ok(());
        }
        match e.name.as_str() {
            "fldSimple" => {
                admit_count(
                    self.part,
                    at,
                    "field nesting",
                    self.field_boundaries.len(),
                    xml::MAX_DEPTH,
                )?;
                self.field_boundaries.push((true, true, at.clone()));
            }
            "fldChar" => match attr(e, "fldCharType") {
                Some("begin") => {
                    admit_count(
                        self.part,
                        at,
                        "field nesting",
                        self.field_boundaries.len(),
                        xml::MAX_DEPTH,
                    )?;
                    self.field_boundaries.push((false, false, at.clone()));
                }
                Some("separate") => {
                    let f = self.field_boundaries.last_mut().filter(|f| !f.0 && !f.1).ok_or_else(
                        || {
                            DocxError::invalid(
                                self.part,
                                at,
                                "unmatched or repeated field separate",
                            )
                        },
                    )?;
                    f.1 = true;
                }
                Some("end") => self.check_field_end(false, at)?,
                _ => {
                    return Err(DocxError::invalid(
                        self.part,
                        at,
                        "missing or unknown field character type",
                    ))
                }
            },
            _ => {}
        }
        Ok(())
    }
    pub(super) fn check_field_end(&mut self, simple: bool, at: &Location) -> Result<()> {
        if self.field_boundaries.last().is_none_or(|f| f.0 != simple) {
            return Err(DocxError::invalid(self.part, at, "unmatched field end"));
        }
        self.field_boundaries.pop();
        Ok(())
    }
    pub(super) fn complex_field_result(&mut self) {
        for field in &mut self.fields {
            if field.result {
                field.complex = true;
            }
        }
    }
    fn flush_field_run(&mut self, at: &Location) -> Result<()> {
        if let Some((text, _)) = &mut self.run {
            let text = std::mem::take(text);
            if !text.is_empty() {
                self.push_run(text, at)?;
            }
            self.run_split = true;
        }
        Ok(())
    }
    pub(super) fn begin_field(
        &mut self,
        simple: bool,
        e: &Element,
        location: &Location,
    ) -> Result<()> {
        let ancillary = !self.main && self.resolver.is_some();
        if ancillary {
            self.flush_field_run(location)?;
        }
        let position = if ancillary {
            Some(self.resolver.as_mut().unwrap().warning_position(self.warnings))
        } else {
            self.warn(
                Kind::FieldInstructionOmitted,
                location,
                || "Field instruction discarded; saved result retained",
                "field_function",
                "use_saved_result",
            )?;
            None
        };
        let nested = !self.fields.is_empty();
        if nested {
            for field in &mut self.fields {
                field.nested = true;
            }
            self.warn(
                Kind::NestedFieldFlattened,
                location,
                || "Nested field functionality discarded",
                "nested_field_function",
                "use_saved_result",
            )?;
        }
        admit_count(self.part, location, "field nesting", self.fields.len(), xml::MAX_DEPTH)?;
        let locked = if ancillary {
            crate::format::boolean(
                e,
                "fldLock",
                Some(false),
                self.part,
                &location.to_string(),
                self.warnings,
            )?
            .unwrap_or(true)
        } else {
            false
        };
        let supplier = if ancillary {
            let (delta, style) = if simple {
                (Delta::default(), None)
            } else {
                (self.direct_run.clone(), self.run_style)
            };
            Some(self.resolver.as_mut().unwrap().run_input(delta, style)?)
        } else {
            None
        };
        self.fields.push(Field {
            simple,
            result: simple,
            has_result: false,
            location: location.clone(),
            command: if simple { attr(e, "instr").unwrap_or("").to_owned() } else { String::new() },
            eligible: ancillary
                && !locked
                && self.relations.as_ref().is_some_and(|r| r.page_fields),
            nested,
            complex: false,
            paragraph: self.source_paragraphs,
            evidence_start: self.run_evidence.len(),
            start: self.paragraph.as_ref().map_or(0, |p| p.runs.len()),
            supplier,
            position,
        });
        Ok(())
    }
    pub(super) fn finish_field(&mut self, simple: bool, location: &Location) -> Result<()> {
        if self.fields.last().is_none_or(|f| f.simple != simple) {
            return Err(DocxError::invalid(self.part, location, "unmatched field end"));
        }
        if !self.main {
            self.flush_field_run(location)?;
        }
        let field = self.fields.pop().unwrap();
        let mut converted = false;
        if field.eligible
            && !field.nested
            && !field.complex
            && field.paragraph == self.source_paragraphs
            && page_command(&field.command)
        {
            if let Some(p) = &mut self.paragraph {
                let runs = &p.runs[field.start..];
                let id = runs.first().map(|r| r.char_shape_id).or(field.supplier).unwrap();
                let valid = runs.iter().all(|r| {
                    r.char_shape_id == id
                        && r.content.as_text().is_some_and(|t| {
                            t.chars().all(|c| {
                                c.is_ascii_digit() || matches!(c, ' ' | '\t' | '\r' | '\n')
                            })
                        })
                });
                if valid {
                    p.runs.truncate(field.start);
                    self.run_evidence.truncate(field.evidence_start);
                    self.runs = admit_count(self.part, location, "runs", self.runs, MAX_RUNS)?;
                    p.add_run(Run {
                        content: RunContent::Control(Box::new(Control::InlinePageNumber {
                            kind: InlinePageKind::CurrentPage,
                        })),
                        char_shape_id: id,
                    });
                    self.run_evidence.push(RunEvidence::Format(true));
                    converted = true;
                }
            }
        }
        if !converted {
            if let Some(position) = field.position {
                self.defer_field_loss(
                    Kind::FieldInstructionOmitted,
                    &field.location,
                    position,
                    "field_function",
                    "use_saved_result",
                    "Field instruction discarded; saved result retained",
                )?;
            }
            if !field.has_result {
                if let Some(position) = field.position {
                    self.defer_field_loss(
                        Kind::FieldResultMissing,
                        &field.location,
                        position,
                        "field_result",
                        "use_empty_result",
                        "Field has no saved result; empty text used",
                    )?;
                } else {
                    self.warn(
                        Kind::FieldResultMissing,
                        &field.location,
                        || "Field has no saved result; empty text used",
                        "field_result",
                        "use_empty_result",
                    )?;
                }
                self.omit_line_content();
            }
        }
        Ok(())
    }
    pub(super) fn defer_field_loss(
        &mut self,
        kind: Kind,
        at: &Location,
        position: (usize, usize),
        loss: &'static str,
        action: &'static str,
        reason: &str,
    ) -> Result<()> {
        let mut warning = Vec::new();
        record(&mut warning, kind, loss, action, || (Some(self.part), Some(at), reason))?;
        self.resolver.as_mut().unwrap().defer_field_warning(position, warning.remove(0))?;
        Ok(())
    }
    pub(super) fn field_char(&mut self, e: &Element, location: &Location) -> Result<()> {
        if let Some((text, keep)) = &mut self.run {
            if text.is_empty() {
                *keep = false;
            }
        }
        match attr(e, "fldCharType") {
            Some("begin") => self.begin_field(false, e, location),
            Some("separate") => {
                if !self.main {
                    self.flush_field_run(location)?;
                }
                let field =
                    self.fields.last_mut().filter(|f| !f.simple && !f.result).ok_or_else(|| {
                        DocxError::invalid(
                            self.part,
                            location,
                            "unmatched or repeated field separate",
                        )
                    })?;
                field.result = true;
                Ok(())
            }
            Some("end") => self.finish_field(false, location),
            _ => Err(DocxError::invalid(
                self.part,
                location,
                "missing or unknown field character type",
            )),
        }
    }
}
