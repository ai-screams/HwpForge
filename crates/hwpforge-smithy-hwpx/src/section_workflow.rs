//! Shared section export/patch orchestration for bindings.
//!
//! This module centralizes section-level workflow decisions shared by the CLI
//! and MCP bindings while leaving file I/O and presentation-layer rendering in
//! the bindings themselves.

use crate::{ExportedSection, HwpxDecoder, HwpxPatcher, PackageReader, PatchError};

/// Result of a section-only export intended for later patching.
#[derive(Debug)]
pub struct SectionExportOutcome {
    /// Section export payload.
    pub exported: ExportedSection,
    /// Optional workflow warning that callers may surface to users.
    pub warning: Option<SectionWorkflowWarning>,
}

/// Result of patching a single exported section back into a base HWPX package.
#[derive(Debug)]
pub struct SectionPatchOutcome {
    /// Patched HWPX bytes.
    pub bytes: Vec<u8>,
    /// Which section was patched.
    pub patched_section: usize,
    /// Total section count in the output package.
    pub sections: usize,
}

/// Non-fatal warning emitted while preparing a section export.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SectionWorkflowWarning {
    /// Preservation metadata could not be generated, so later preserving patch
    /// is unavailable until the section is re-exported successfully.
    PreservationMetadataUnavailable {
        /// Underlying detail from the preserving metadata builder.
        detail: String,
    },
}

impl SectionWorkflowWarning {
    /// Stable machine-readable warning code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::PreservationMetadataUnavailable { .. } => "PRESERVATION_METADATA_UNAVAILABLE",
        }
    }

    /// Human-readable warning message.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::PreservationMetadataUnavailable { detail } => {
                format!("Preserving patch metadata unavailable: {detail}")
            }
        }
    }
}

/// Domain error for shared section export/patch workflows.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SectionWorkflowError {
    /// Base HWPX could not be decoded well enough to proceed.
    #[error("HWPX decode failed: {detail}")]
    Decode {
        /// Underlying decode detail.
        detail: String,
    },
    /// Requested section index is outside the document range.
    #[error("Section {requested} does not exist (document has {sections} sections)")]
    SectionOutOfRange {
        /// Requested section index.
        requested: usize,
        /// Total section count in the document.
        sections: usize,
    },
    /// Requested CLI/MCP section does not match the JSON payload section.
    #[error("Requested section {requested} but JSON contains section {actual} data")]
    SectionIndexMismatch {
        /// Caller-requested section index.
        requested: usize,
        /// Section index found in the JSON payload.
        actual: usize,
    },
    /// Preserve-first patch failed after orchestration-level validation. The
    /// [`PatchError`] says why (a codec stage, a refused request, a protected
    /// field, a missing section or a broken invariant).
    #[error("Preserving patch failed: {0}")]
    PreservingPatch(#[from] PatchError),
}

impl HwpxPatcher {
    /// Export a single section plus optional preservation metadata for editing.
    pub fn export_section_for_edit(
        base_bytes: &[u8],
        section_idx: usize,
        include_styles: bool,
    ) -> Result<SectionExportOutcome, SectionWorkflowError> {
        Self::export_section_for_edit_with_diagnostics(base_bytes, section_idx, include_styles)
            .map(crate::diagnostics::WithDecodeWarnings::into_value)
    }

    /// Export a section for editing, keeping the decoder's warnings.
    ///
    /// Same outcome as [`HwpxPatcher::export_section_for_edit`], which is a
    /// thin wrapper over this function.
    ///
    /// The two warning channels are distinct and neither subsumes the other:
    /// [`SectionExportOutcome::warning`] says the export cannot be patched
    /// back, while the returned decoder warnings say what the *input* lost on
    /// the way in. A caller that reports both should put the decoder
    /// warnings first, since they describe the document the workflow warning
    /// is about.
    ///
    /// # Errors
    ///
    /// [`SectionWorkflowError::Decode`] for an undecodable package and
    /// [`SectionWorkflowError::SectionOutOfRange`] for a missing section.
    pub fn export_section_for_edit_with_diagnostics(
        base_bytes: &[u8],
        section_idx: usize,
        include_styles: bool,
    ) -> Result<crate::diagnostics::WithDecodeWarnings<SectionExportOutcome>, SectionWorkflowError>
    {
        let hwpx_doc = HwpxDecoder::decode(base_bytes)
            .map_err(|error| SectionWorkflowError::Decode { detail: error.to_string() })?;
        let decode_warnings = hwpx_doc.warnings.clone();

        let section = hwpx_doc.document.sections().get(section_idx).cloned().ok_or(
            SectionWorkflowError::SectionOutOfRange {
                requested: section_idx,
                sections: hwpx_doc.document.sections().len(),
            },
        )?;

        let preservation =
            match HwpxPatcher::export_section_preservation(base_bytes, section_idx, &section) {
                Ok(metadata) => (Some(metadata), None),
                Err(error) => (
                    None,
                    Some(SectionWorkflowWarning::PreservationMetadataUnavailable {
                        detail: error.to_string(),
                    }),
                ),
            };

        let exported = ExportedSection {
            format_version: crate::exchange::FORMAT_VERSION,
            section_index: section_idx,
            section,
            styles: include_styles.then_some(hwpx_doc.style_store),
            preservation: preservation.0,
        };

        Ok(crate::diagnostics::WithDecodeWarnings::new(
            SectionExportOutcome { exported, warning: preservation.1 },
            decode_warnings,
        ))
    }

    /// Apply a section export back onto a base HWPX package.
    pub fn patch_exported_section(
        base_bytes: &[u8],
        section_idx: usize,
        exported: &ExportedSection,
    ) -> Result<SectionPatchOutcome, SectionWorkflowError> {
        Self::patch_exported_section_with_diagnostics(base_bytes, section_idx, exported)
            .map(crate::diagnostics::WithDecodeWarnings::into_value)
    }

    /// Apply a section export back, keeping the decoder's warnings.
    ///
    /// Same outcome as [`HwpxPatcher::patch_exported_section`], which is a
    /// thin wrapper over this function. This one is in turn a thin wrapper
    /// over [`HwpxPatcher::patch_exported_section_with_codec_diagnostics`]
    /// that drops the encode channel — the warnings for characters removed
    /// from the edited text slots. Use that twin to see them.
    ///
    /// # Errors
    ///
    /// See [`SectionWorkflowError`].
    pub fn patch_exported_section_with_diagnostics(
        base_bytes: &[u8],
        section_idx: usize,
        exported: &ExportedSection,
    ) -> Result<crate::diagnostics::WithDecodeWarnings<SectionPatchOutcome>, SectionWorkflowError>
    {
        Self::patch_exported_section_with_codec_diagnostics(base_bytes, section_idx, exported).map(
            |diagnosed| {
                crate::diagnostics::WithDecodeWarnings::new(
                    diagnosed.value,
                    diagnosed.decode_warnings,
                )
            },
        )
    }

    /// Apply a section export back, keeping both warning channels.
    ///
    /// Same outcome as [`HwpxPatcher::patch_exported_section`]. A preserving
    /// patch re-writes one section's XML, removes Preview and its descriptor
    /// references on effective raw edits, and leaves other ZIP entries
    /// alone. The decode warnings come from decoding the base to validate
    /// the replacement against it; the encode warnings are the ones
    /// [`HwpxPatcher::patch_section_preserving_with_codec_diagnostics`]
    /// reports for text cleanup and derived Preview removal. Raw no-ops keep
    /// the original; fallback and legacy re-encoding have no removal guarantee.
    ///
    /// Source-preserving patch and fill, and set-cell when it takes the
    /// source-preserving path, keep a header that differs only by older Hancom direct
    /// paragraph-measure or tab definitions byte-for-byte instead of rewriting the whole document;
    /// decoding may still report PARAGRAPH_MEASURE_NORMALIZED and CONTENT_LOST without the output
    /// losing that content. When definition renumbering or another header difference forces a
    /// whole-document rewrite that would lose unread content, patch and fill refuse with
    /// [`crate::PatchError::SemanticLoss`] and produce no output. A patch that leaves the text
    /// unchanged is refused in this case too.
    ///
    /// Header re-encoding that emits semantic-loss warnings is refused without bytes
    /// as [`SectionWorkflowError::PreservingPatch`] containing [`crate::PatchError::SemanticLoss`].
    ///
    /// # Errors
    ///
    /// See [`SectionWorkflowError`].
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use hwpforge_smithy_hwpx::HwpxPatcher;
    ///
    /// let base = std::fs::read("form.hwpx")?;
    /// let exported = HwpxPatcher::export_section_for_edit(&base, 0, false)?.exported;
    /// // `exported.section` would normally carry the caller's text edits here.
    /// let diagnosed =
    ///     HwpxPatcher::patch_exported_section_with_codec_diagnostics(&base, 0, &exported)?;
    /// for warning in &diagnosed.encode_warnings {
    ///     eprintln!("{warning}");
    /// }
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn patch_exported_section_with_codec_diagnostics(
        base_bytes: &[u8],
        section_idx: usize,
        exported: &ExportedSection,
    ) -> Result<crate::diagnostics::WithCodecWarnings<SectionPatchOutcome>, SectionWorkflowError>
    {
        let section_count = PackageReader::new(base_bytes)
            .map_err(|error| SectionWorkflowError::Decode { detail: error.to_string() })?
            .section_count();

        if exported.section_index != section_idx {
            return Err(SectionWorkflowError::SectionIndexMismatch {
                requested: section_idx,
                actual: exported.section_index,
            });
        }

        if section_idx >= section_count {
            return Err(SectionWorkflowError::SectionOutOfRange {
                requested: section_idx,
                sections: section_count,
            });
        }

        let patched = HwpxPatcher::patch_section_preserving_with_codec_diagnostics(
            base_bytes,
            section_idx,
            &exported.section,
            exported.styles.as_ref(),
            exported.preservation.as_ref(),
        )?;

        Ok(crate::diagnostics::WithCodecWarnings::new(
            SectionPatchOutcome {
                bytes: patched.value,
                patched_section: section_idx,
                sections: section_count,
            },
            patched.decode_warnings,
            patched.encode_warnings,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hwpforge_core::document::Document;
    use hwpforge_core::image::ImageStore;
    use hwpforge_core::page::PageSettings;
    use hwpforge_core::paragraph::Paragraph;
    use hwpforge_core::run::Run;
    use hwpforge_core::section::Section;
    use hwpforge_core::Draft;
    use hwpforge_foundation::{CharShapeIndex, ParaShapeIndex};

    use crate::{HwpxCharShape, HwpxEncoder, HwpxParaShape, HwpxResult, HwpxStyleStore};

    fn minimal_hwpx_bytes() -> HwpxResult<Vec<u8>> {
        let mut doc: Document<Draft> = Document::new();
        doc.add_section(Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::text("hello", CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::default(),
        ));
        let mut styles: HwpxStyleStore = HwpxStyleStore::with_default_fonts("함초롬돋움");
        styles.push_char_shape(HwpxCharShape::default());
        styles.push_para_shape(HwpxParaShape::default());
        let validated = doc.validate()?;
        HwpxEncoder::encode(&validated, &styles, &ImageStore::new())
    }

    #[test]
    fn export_section_for_edit_embeds_preservation_when_available() {
        let bytes = minimal_hwpx_bytes().unwrap();
        let outcome = HwpxPatcher::export_section_for_edit(&bytes, 0, true).unwrap();
        assert!(outcome.warning.is_none());
        assert_eq!(outcome.exported.section_index, 0);
        assert!(outcome.exported.styles.is_some());
        assert!(outcome.exported.preservation.is_some());
    }

    #[test]
    fn patch_exported_section_rejects_index_mismatch() {
        let bytes = minimal_hwpx_bytes().unwrap();
        let mut exported = HwpxPatcher::export_section_for_edit(&bytes, 0, true).unwrap().exported;
        exported.section_index = 1;

        let error = HwpxPatcher::patch_exported_section(&bytes, 0, &exported).unwrap_err();
        assert!(matches!(
            error,
            SectionWorkflowError::SectionIndexMismatch { requested: 0, actual: 1 }
        ));
    }

    #[test]
    fn patch_exported_section_prefers_index_mismatch_over_out_of_range() {
        let bytes = minimal_hwpx_bytes().unwrap();
        let exported = HwpxPatcher::export_section_for_edit(&bytes, 0, true).unwrap().exported;

        let error = HwpxPatcher::patch_exported_section(&bytes, 99, &exported).unwrap_err();
        assert!(matches!(
            error,
            SectionWorkflowError::SectionIndexMismatch { requested: 99, actual: 0 }
        ));
    }
}
