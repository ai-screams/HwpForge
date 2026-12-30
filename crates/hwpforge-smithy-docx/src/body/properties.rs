//! Optional package properties; failures never invalidate imported body content.
use crate::{
    error::{quote, Result},
    package::{DocxPackage, Target},
    warning::{record, Kind},
    xml::{self, TextBudget, XmlEvent},
    DocxError, DocxWarning,
};
use hwpforge_core::Metadata;

const CORE_NS: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
const TERMS_NS: &str = "http://purl.org/dc/terms/";

pub(super) fn read(
    package: &mut DocxPackage<'_>,
    warnings: &mut Vec<DocxWarning>,
) -> Result<Metadata> {
    let mut omitted = String::new();
    let mut source = None;
    if package.custom_properties {
        omitted.push_str("custom-properties");
    }
    let mut metadata = Metadata::default();
    if let Some(relation) = package.core_properties.take() {
        let part = relation.as_ref().ok().and_then(|r| match &r.target {
            Target::Internal(p) => Some(p.name.clone()),
            Target::External(_) => None,
        });
        let parsed = relation.and_then(|r| {
            let bytes = package.read_relationship(&r)?;
            parse(&bytes, part.as_deref().unwrap_or("_rels/.rels"), &mut package.text_budget)
        });
        match parsed {
            Ok((value, names)) => {
                metadata = value;
                source = part.filter(|_| !names.is_empty());
                if !omitted.is_empty() && !names.is_empty() {
                    omitted.push_str(", ");
                }
                omitted.push_str(&names);
            }
            Err(error) => {
                let reason = match error {
                    DocxError::Limit { .. } => "Core properties exceeded an XML resource limit",
                    DocxError::Invalid { .. } | DocxError::UnsupportedEncoding { .. } => {
                        "Core properties have invalid or unsupported XML, root or relationship"
                    }
                    _ => "Core properties could not be selected or read",
                };
                record(warnings, Kind::OptionalPartOmitted, "document_properties", "omit", || {
                    (
                        Some(part.as_deref().unwrap_or("_rels/.rels")),
                        Some("coreProperties"),
                        format!(
                            "{reason}; document properties omitted{}",
                            if package.custom_properties {
                                " including custom-properties"
                            } else {
                                ""
                            }
                        ),
                    )
                })?;
                return Ok(metadata);
            }
        }
    }
    if !omitted.is_empty() {
        record(warnings, Kind::ContentOmitted, "document_properties", "omit", || {
            (
                Some(source.as_deref().unwrap_or("_rels/.rels")),
                Some("coreProperties"),
                format!("Document properties omitted: {omitted}"),
            )
        })?;
    }
    Ok(metadata)
}

fn parse(bytes: &[u8], part: &str, budget: &mut TextBudget) -> Result<(Metadata, String)> {
    let mut metadata = Metadata::default();
    let mut depth = 0;
    let mut child = None;
    let mut value = String::new();
    let mut nonempty = false;
    let mut omitted = String::new();
    xml::walk(bytes, part, budget, |event| {
        match event {
            XmlEvent::Start(e) => {
                depth += 1;
                if depth == 1 && (e.namespace.as_ref() != CORE_NS || e.name != "coreProperties") {
                    return Err(DocxError::invalid(part, "#root", "expected coreProperties root"));
                }
                if depth == 2 {
                    let selected = e.namespace.as_ref() == DC_NS
                        && matches!(e.name.as_str(), "title" | "creator");
                    let managed = (e.namespace.as_ref() == CORE_NS
                        && matches!(
                            e.name.as_str(),
                            "lastModifiedBy" | "lastPrinted" | "revision" | "version"
                        ))
                        || (e.namespace.as_ref() == TERMS_NS
                            && matches!(e.name.as_str(), "created" | "modified"));
                    child = Some((e.name, selected, managed));
                    value.clear();
                    nonempty = false;
                }
            }
            XmlEvent::Text(text) if depth >= 2 => {
                nonempty |= !text.trim().is_empty();
                if child.as_ref().is_some_and(|(_, selected, _)| *selected) {
                    let observed = value.len().saturating_add(text.len());
                    if observed > xml::MAX_VALUE_BYTES {
                        return Err(DocxError::Limit {
                            part: quote(part),
                            element: "coreProperties".into(),
                            resource: "value UTF-8 bytes",
                            observed,
                            limit: xml::MAX_VALUE_BYTES,
                        });
                    }
                    // Admit before growing, including text split by child elements.
                    if value.is_empty() {
                        value = text;
                    } else {
                        value.reserve_exact(text.len());
                        value.push_str(&text);
                    }
                }
            }
            XmlEvent::End => {
                if depth == 2 {
                    if let Some((name, selected, managed)) = child.take() {
                        if selected {
                            let trimmed = value.trim();
                            if !trimmed.is_empty() {
                                metadata = if name == "title" {
                                    std::mem::take(&mut metadata).with_title(trimmed)
                                } else {
                                    std::mem::take(&mut metadata).with_author(trimmed)
                                };
                            }
                        } else if nonempty && !managed && omitted.len() < 512 {
                            if !omitted.is_empty() {
                                omitted.push_str(", ");
                            }
                            // Names only, with bounded diagnostics; property values stay private.
                            omitted.push_str(&quote(name));
                        }
                    }
                }
                depth -= 1;
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok((metadata, omitted))
}
