//! The editing operations: filling fields, replacing cell text, adding and
//! removing paragraphs, stamping an approved map, and restyling.
//!
//! Two families live here. The **preserving** edits (`fill`, `insert_para`,
//! `delete_para`) apply a delta and retain unrelated content. When content
//! changes in a document with existing Hancom previews, they remove Preview
//! and report PREVIEW_REMOVED; saving again in Hancom rebuilds it. Document
//! re-encoding, such as definition renumbering, is outside this guarantee.
//!
//! `set_cell` preserves source for supported direct body-table cells with one
//! paragraph and one Text run; changed values remove existing Preview with
//! PREVIEW_REMOVED. If any target cannot be preserved, the whole batch uses
//! the existing admission checks and re-encoding. Address and verification
//! errors return errors. Stamping first tries safe source editing, with existing
//! admission checks and re-encoding as fallback. The **regenerating** edits (`restyle` and
//! `stamp`/`set_cell` batches requiring re-encoding) encode the document again,
//! and refuse to return bytes when that encode
//! reported a semantic loss — `HwpForgeError(ENCODE_SEMANTIC_LOSS)` rather
//! than a document that quietly means something else.

use std::collections::BTreeMap;

use hwpforge::hwpx::CellSpec;
use hwpforge::ops;
use pyo3::prelude::*;
use pyo3::pybacked::PyBackedBytes;
use pyo3::types::PyBytes;

use crate::args;
use crate::errors::OrPy;
use crate::input;
use crate::results::bytes_and_meta;

/// Fills click-here fields by name.
///
/// Source-preserving patch and fill, and set-cell when it takes the source-preserving path, keep a
/// header that differs only by older Hancom direct paragraph-measure or tab definitions
/// byte-for-byte instead of rewriting the whole document; decoding may still report
/// PARAGRAPH_MEASURE_NORMALIZED and CONTENT_LOST without the output losing that content.
///
/// When definition renumbering or another header difference forces a whole-document rewrite that
/// would lose unread content, patch and fill refuse with ENCODE_SEMANTIC_LOSS and produce no
/// output. A patch that leaves the text unchanged is refused in this case too.
///
/// Args:
///     data: The HWPX package or HWP5 (.hwp) bytes.
///     accept_conversion_loss: Allow semantic conversion loss (default false).
///         Otherwise HWP5_CONVERSION_LOSS carries rejected warnings in details.
///     values: Field name to replacement text. An empty mapping is rejected
///         with `NO_VALUES`, and an empty string is not a valid value.
///
/// Returns:
///     The filled HWPX package, the fields that were filled, and `warnings`.
#[pyfunction]
#[pyo3(signature = (data, /, *, values, accept_conversion_loss = false))]
pub(crate) fn fill<'py>(
    py: Python<'py>,
    data: PyBackedBytes,
    values: BTreeMap<String, String>,
    accept_conversion_loss: bool,
) -> PyResult<(Bound<'py, PyBytes>, Bound<'py, PyAny>)> {
    let input = input::open(py, &data)?;
    let bytes: &[u8] = &input.bytes;
    let values: Vec<(String, String)> = values.into_iter().collect();
    let options = ops::FillOptions::default();
    let output = py.detach(|| ops::fill(bytes, &values, &options)).or_py(py)?;
    input::accept(py, &input, accept_conversion_loss)?;
    bytes_and_meta(py, &output.bytes, &input::metadata(output.meta(), &input))
}

/// Replaces the text of one table cell, or of a batch of them.
///
/// Describe a single cell with `table`, `text` and exactly one of `at`,
/// `right_of` and `below`, **or** pass a `specs` batch. The operation rejects
/// any mix with `INVALID_SET_CELL_ARGS`.
///
/// Direct body-table cells with one paragraph and one Text run (including an
/// empty run) preserve source outside the text slot. If any cell cannot be
/// preserved, the whole file uses existing admission and regeneration checks.
/// Changed values remove existing Preview; equal values return original bytes.
/// Input warnings appear once. Address and verification errors return errors.
///
/// Source-preserving patch and fill, and set-cell when it takes the source-preserving path, keep a
/// header that differs only by older Hancom direct paragraph-measure or tab definitions
/// byte-for-byte instead of rewriting the whole document; decoding may still report
/// PARAGRAPH_MEASURE_NORMALIZED and CONTENT_LOST without the output losing that content.
///
/// Args:
///     data: The HWPX package or HWP5 (.hwp) bytes.
///     accept_conversion_loss: Allow semantic conversion loss (default false).
///         Otherwise HWP5_CONVERSION_LOSS carries rejected warnings in details.
///     table: Ordinal of the table to edit.
///     at: Zero-based grid coordinate as `"row,col"`, for example `"1,0"`.
///     right_of: Label of the cell to the left of the target.
///     below: Label of the cell above the target.
///     text: The replacement text. The empty string clears the cell.
///     specs: A batch of `{"table": int, "text": str}` objects, each with one
///         target key: `{"at": {"row": int, "col": int}}`, `{"right_of": str}`
///         or `{"below": str}`. The coordinate is an object here, not the
///         `"row,col"` string the single-target form takes — this is the
///         shape the command line's `--map` file uses.
///
/// Returns:
///     The edited HWPX package, one result per cell, and `warnings`.
#[pyfunction]
#[pyo3(signature = (
    data, /, *,
    table = None,
    at = None,
    right_of = None,
    below = None,
    text = None,
    specs = None,
    accept_conversion_loss = false,
))]
#[allow(clippy::too_many_arguments)] // One parameter per CLI flag: the FFI table is the contract.
pub(crate) fn set_cell<'py>(
    py: Python<'py>,
    data: PyBackedBytes,
    table: Option<usize>,
    at: Option<String>,
    right_of: Option<String>,
    below: Option<String>,
    text: Option<String>,
    specs: Option<&Bound<'py, PyAny>>,
    accept_conversion_loss: bool,
) -> PyResult<(Bound<'py, PyBytes>, Bound<'py, PyAny>)> {
    let input = input::open(py, &data)?;
    let bytes: &[u8] = &input.bytes;
    let mut options = ops::SetCellOptions::default();
    if let Some(table) = table {
        options = options.with_table(table);
    }
    if let Some(at) = at {
        options = options.with_at(at);
    }
    if let Some(right_of) = right_of {
        options = options.with_right_of(right_of);
    }
    if let Some(below) = below {
        options = options.with_below(below);
    }
    if let Some(text) = text {
        options = options.with_text(text);
    }
    if let Some(specs) = specs {
        options = options.with_specs(args::json_argument::<Vec<CellSpec>>("specs", specs)?);
    }
    let output = py.detach(|| ops::set_cell(bytes, &options)).or_py(py)?;
    input::accept(py, &input, accept_conversion_loss)?;
    bytes_and_meta(py, &output.bytes, &input::metadata(output.meta(), &input))
}

/// Inserts paragraphs next to an anchor paragraph.
///
/// Args:
///     data: The HWPX package or HWP5 (.hwp) bytes.
///     accept_conversion_loss: Allow semantic conversion loss (default false).
///         Otherwise HWP5_CONVERSION_LOSS carries rejected warnings in details.
///     section: Index of the section to edit.
///     anchor: Index of the paragraph the new ones go next to.
///     text: The paragraphs to insert — one string for a single paragraph, or
///         a sequence of strings for one paragraph each. A `str` is not
///         exploded into its characters, and `bytes` is refused.
///     before: Whether to insert above the anchor instead of below it.
///
/// Returns:
///     The edited HWPX package, the insert and delete counts, and `warnings`.
#[pyfunction]
#[pyo3(signature = (data, /, *, section, anchor, text, before = false, accept_conversion_loss = false))]
#[allow(clippy::too_many_arguments)] // One parameter per editing option.
pub(crate) fn insert_para<'py>(
    py: Python<'py>,
    data: PyBackedBytes,
    section: usize,
    anchor: usize,
    text: &Bound<'py, PyAny>,
    before: bool,
    accept_conversion_loss: bool,
) -> PyResult<(Bound<'py, PyBytes>, Bound<'py, PyAny>)> {
    let input = input::open(py, &data)?;
    let bytes: &[u8] = &input.bytes;
    let options = ops::InsertParaOptions::default()
        .with_section(section)
        .with_anchor(anchor)
        .with_text(args::paragraph_texts("text", text)?)
        .with_before(before);
    let output = py.detach(|| ops::insert_para(bytes, &options)).or_py(py)?;
    input::accept(py, &input, accept_conversion_loss)?;
    bytes_and_meta(py, &output.bytes, &input::metadata(output.meta(), &input))
}

/// Deletes paragraphs by index.
///
/// Deletes verified plain or empty body paragraphs from Hancom-saved HWPX too.
/// Indexes address positions in the input. On the source-preserving path,
/// one paragraph is accepted per request. Only the target paragraph is removed;
/// surviving line caches, table heights, IDs and unrelated parts are preserved.
/// Position-dependent line widths can prevent proving surviving layout caches safe.
/// A header that differs only by older Hancom direct paragraph-measure or tab
/// definitions does not block this path; the header stays byte-for-byte, and
/// decoding may still report PARAGRAPH_MEASURE_NORMALIZED.
/// Preview and its connections are removed with PREVIEW_REMOVED. Saving again
/// in Hancom rebuilds the preview.
/// After the no-change round-trip comparison or ZIP carry check fails, a refused source-preserving deletion returns the reached paragraph/request rule code (section or paragraph out of range, duplicate target, reference, protected field, page/column break, empty section, or section-properties paragraph). Other refusals keep the admission code (INPUT_NOT_ROUNDTRIP_SAFE, INPUT_ENTRIES_NOT_CARRIED, or its codec code) and append '; source-preserving deletion: <reason>' to the message. Document or section limits can be found first, so even a page-break paragraph can yield either a rule code or an admission code depending on the document. Other paragraphs are not guaranteed to fail for the same reason. Failure produces no bytes. Refusals with an appended reason use one deletion-specific hint without the preview suffix.
///
/// Args:
///     data: The HWPX package or HWP5 (.hwp) bytes.
///     accept_conversion_loss: Allow semantic conversion loss (default false).
///         Otherwise HWP5_CONVERSION_LOSS carries rejected warnings in details.
///     section: Index of the section to edit.
///     indexes: Indexes of the paragraphs to delete, in the input document's
///         numbering.
///
/// Returns:
///     The edited HWPX package, the insert and delete counts, and `warnings`.
#[pyfunction]
#[pyo3(signature = (data, /, *, section, indexes, accept_conversion_loss = false))]
pub(crate) fn delete_para<'py>(
    py: Python<'py>,
    data: PyBackedBytes,
    section: usize,
    indexes: Vec<usize>,
    accept_conversion_loss: bool,
) -> PyResult<(Bound<'py, PyBytes>, Bound<'py, PyAny>)> {
    let input = input::open(py, &data)?;
    let bytes: &[u8] = &input.bytes;
    let options = ops::DeleteParaOptions::default().with_section(section).with_indexes(indexes);
    let output = py.detach(|| ops::delete_para(bytes, &options)).or_py(py)?;
    input::accept(py, &input, accept_conversion_loss)?;
    bytes_and_meta(py, &output.bytes, &input::metadata(output.meta(), &input))
}

/// Applies an approved stamp map, all or nothing.
///
/// Omitted prose hints default to the field name; the original marker stays as content.
/// Hint CR/LF runs and adjacent ASCII spaces become one space. Cell hints are required;
/// suggested_hint uses the normalized label.
///
/// Args:
///     data: The HWPX package or HWP5 (.hwp) bytes.
///     accept_conversion_loss: Allow semantic conversion loss (default false).
///         Otherwise HWP5_CONVERSION_LOSS carries rejected warnings in details.
///     request: The approval map — a list of specs (v1), or the
///         `{schema_version, source_sha256, text, cells}` envelope (v2) that
///         `stamp_plan` feeds. Anything else raises
///         `HwpForgeError(INVALID_STAMP_MAP)`.
///     manifest: Whether to return the output inventory. The library always
///         builds and validates it, so turning this off saves the copy, never
///         the work; the `manifest` key is then absent from the report.
///
/// Returns:
///     The stamped HWPX package, the manifest and `warnings`.
#[pyfunction]
#[pyo3(signature = (data, /, *, request, manifest = true, accept_conversion_loss = false))]
pub(crate) fn stamp<'py>(
    py: Python<'py>,
    data: PyBackedBytes,
    request: &Bound<'py, PyAny>,
    manifest: bool,
    accept_conversion_loss: bool,
) -> PyResult<(Bound<'py, PyBytes>, Bound<'py, PyAny>)> {
    let input = input::open(py, &data)?;
    let bytes: &[u8] = &input.bytes;
    let request = args::stamp_map(py, request)?;
    let options = ops::StampOptions::default().with_manifest(manifest);
    let output = py.detach(|| ops::stamp(bytes, &request, &options)).or_py(py)?;
    input::accept(py, &input, accept_conversion_loss)?;
    bytes_and_meta(py, &output.bytes, &input::metadata(output.meta(), &input))
}

/// Rebinds a document's fonts onto a style preset.
///
/// Args:
///     data: The HWPX package.
///     preset: Name of the preset, as `templates` lists it.
///
/// Returns:
///     The restyled HWPX package, the preset name and `warnings`.
#[pyfunction]
#[pyo3(signature = (data, /, *, preset))]
pub(crate) fn restyle<'py>(
    py: Python<'py>,
    data: PyBackedBytes,
    preset: String,
) -> PyResult<(Bound<'py, PyBytes>, Bound<'py, PyAny>)> {
    let bytes: &[u8] = &data;
    let options = ops::RestyleOptions::default().with_preset(preset);
    let output = py.detach(|| ops::restyle(bytes, &options)).or_py(py)?;
    bytes_and_meta(py, &output.bytes, &output.meta())
}
