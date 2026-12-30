//! Bounded Transitional DOCX decoding into Core and effective Blueprint styles.
//!
//! Body paragraphs, supported effective formatting, tables and lists are retained, along with
//! internal inline PNG/JPEG images and default header/footer text. Simple body/table-cell external
//! hyperlinks retain one effective text style and their targets, including external fragments.
//! Saved field results remain; eligible simple PAGE fields in default headers/footers become
//! current-page numbers. First-page and even/odd distinctions use default content with warnings.
//! Unsupported effects, objects and ancillary content are reported as losses. Tracked changes are rejected
//! throughout every selected WordprocessingML part, including excluded subtrees.
//! This is a structural import, with no promise of matching displayed pages.
//!
//! For HWPX output, applications normally use `hwpforge::ops::convert_docx` with `ops-docx`.
//! Direct consumers use [`decode_docx`] and inspect [`DocxDecoded::warnings`] before output.
//! No DOCX writer or optional crate features are provided.
#![deny(missing_docs)]
#![deny(unsafe_code)]

mod body;
mod error;
mod format;
mod identifier;
mod package;
mod warning;
mod xml;

use hwpforge_blueprint::registry::StyleRegistry;
use hwpforge_core::{
    document::{Document, Draft},
    image::ImageStore,
};

pub use error::{DocxError, DocxResult};
pub use warning::DocxWarning;

/// Decoded structure and its registry-local styles, before output validation.
#[derive(Debug)]
#[non_exhaustive]
pub struct DocxDecoded {
    /// Body fragments grouped by source sections with normalized page geometry.
    pub document: Document<Draft>,
    /// Interned effective styles and registry-local borders. Source-admitted tables include
    /// original positive solid border widths. Tables whose source formatting cannot be admitted,
    /// including a table with any positive exact row height, omit widths and report DocxWarning.
    /// Omitted width is not zero. These widths describe source space costs and do not promise
    /// matching HWPX stroke thickness.
    pub registry: StyleRegistry,
    /// Original bytes of supported internal inline PNG/JPEG images, keyed by document references.
    pub image_store: ImageStore,
    /// Aggregated losses in first-occurrence order.
    pub warnings: Vec<DocxWarning>,
}

/// Decodes a Transitional DOCX package into a neutral Core bundle.
///
/// Reads each selected WordprocessingML part once, sharing XML text limits.
/// Resolves theme fonts and styles before body text; never fetches external relationships.
/// Core retains source paragraph-end formatting, including formatting used by list markers.
///
/// # Errors
///
/// Returns [`DocxError`] for required-part failures, unsafe or malformed XML,
/// resource limits, ambiguous field boundaries, or any detected tracked change.
/// Missing optional parts produce warnings. Opaque entries, absent or unsupported
/// content types or external targets on selected WordprocessingML parts, and ZIP
/// read errors are fatal. MIME parameters are ignored; known auxiliary XML parts
/// may use application/xml or text/xml with their relationship kinds.
/// Recoverable table grids, page margins, style definitions and list references
/// use local defaults or omissions with existing loss warnings, retaining body text.
/// Missing body and empty containers normalize to an empty paragraph; invalid image
/// sizes omit only that picture (source resource limits remain fatal).
///
/// ```no_run
/// use hwpforge_smithy_docx::decode_docx;
/// let bytes = std::fs::read("document.docx").unwrap();
/// let decoded = decode_docx(&bytes).unwrap();
/// for warning in &decoded.warnings {
///     eprintln!("{}: {}", warning.code(), warning.message());
/// }
/// ```
pub fn decode_docx(bytes: &[u8]) -> DocxResult<DocxDecoded> {
    body::decode(bytes)
}
