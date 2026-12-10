//! HWP5 binary format decoder and semantic audit surface for HwpForge.
//!
//! This crate reads HWP5 files (OLE2 compound binary format, `.hwp`),
//! converting them into HwpForge Core's document types so they can be
//! re-encoded as HWPX or Markdown. It also exposes a semantic IR and
//! parser-only audit contracts used to validate structural reconstruction
//! before Core or HWPX projection is involved.
//!
//! 본 제품은 한컴의 HWP 문서 파일(.hwp) 공개 문서를 참고하여 개발하였습니다.
//! (This crate was developed with reference to Hancom's public HWP file
//! format documents: <https://www.hancom.com/etc/hwpDownload.do>.)
//!
//! # Architecture
//!
//! **Decoding** (HWP5 → Core):
//! 1. Open OLE2 container with `cfb`, locate streams
//! 2. Parse `FileHeader` → version, flags, password status
//! 3. Decompress DEFLATE-compressed streams (`flate2`)
//! 4. Read binary records (`schema`) — tag-length-value format
//! 5. Parse `DocInfo` stream → style definitions (`Hwp5StyleStore`)
//! 6. Parse `BodyText/Section{N}` streams → paragraphs
//! 7. Materialize semantic/audit contracts for structure-first validation
//! 8. Assemble `Document<Draft>` via projection layer
//!
//! # Quick Start
//!
//! ```no_run
//! use hwpforge_smithy_hwp5::Hwp5Decoder;
//!
//! let bytes = std::fs::read("document.hwp").unwrap();
//! let result = Hwp5Decoder::decode(&bytes).unwrap();
//! println!("Sections: {}", result.document.sections().len());
//! ```
//!
//! # Supported Content
//!
//! Currently supports text + styles, tables, and a narrow parser-backed
//! image support covering `gso ` + `ShapePicture` anchored in body/header/footer/
//! table/textbox subtrees.

#![deny(missing_docs)]
#![deny(unsafe_code)]

mod ctrl_ids;
pub mod decoder;
pub mod error;
pub mod layout_hint_patch;
mod numeric;
pub mod projection;
pub mod schema;
pub mod semantic;
mod semantic_adapter;
pub mod style_store;
mod table_cell_vertical_align;
mod table_page_break;
mod warning_utils;
mod wire_text_map;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Serialize;

use crate::decoder::chart_ole::ChartOleError;
use crate::decoder::package::{DecompressBudget, MAX_TOTAL_DECOMPRESSED};
use crate::numeric::positive_i32_from_u32;
use crate::warning_utils::push_projection_fallback;
use hwpforge_core::document::{Document, Draft};
use hwpforge_core::image::ImageStore;

pub use decoder::header::{
    DocInfoResult, Hwp5DocInfoBorderFillSlot, Hwp5DocInfoBulletSlot, Hwp5DocInfoNumberingSlot,
};
pub use decoder::{Hwp5Decoder, Hwp5Document, Hwp5Warning};
pub use error::{Hwp5Error, Hwp5ErrorCode, Hwp5Result};
pub use semantic::{
    Hwp5ParserAuditContainerControlCount, Hwp5ParserAuditContainerCount,
    Hwp5ParserAuditControlCount, Hwp5ParserAuditOptionalContainerCount, Hwp5ParserAuditSection,
    Hwp5ParserAuditSnapshot, Hwp5SemanticConfidence, Hwp5SemanticContainerKind,
    Hwp5SemanticContainerPath, Hwp5SemanticControlEdge, Hwp5SemanticControlEdgeKind,
    Hwp5SemanticControlId, Hwp5SemanticControlKind, Hwp5SemanticControlNode,
    Hwp5SemanticControlPayload, Hwp5SemanticDocInfo, Hwp5SemanticDocument,
    Hwp5SemanticGraphIntegrityIssue, Hwp5SemanticImageFormat, Hwp5SemanticImagePayload,
    Hwp5SemanticMasterPage, Hwp5SemanticMasterPageScope, Hwp5SemanticNamedStyleRef,
    Hwp5SemanticOlePayload, Hwp5SemanticPackageMeta, Hwp5SemanticParagraph,
    Hwp5SemanticParagraphId, Hwp5SemanticSection, Hwp5SemanticSectionId,
    Hwp5SemanticTableCellEvidence, Hwp5SemanticTableCellMargin, Hwp5SemanticTableCellVerticalAlign,
    Hwp5SemanticTablePageBreak, Hwp5SemanticTablePayload, Hwp5SemanticUnresolvedId,
    Hwp5UnresolvedItem, Hwp5UnresolvedReason,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hwp5JoinedImageAsset {
    pub payload: Hwp5SemanticImagePayload,
    pub bytes: Vec<u8>,
}

/// The image assets of one document, keyed by **BinData reference**: the
/// 1-based position of a `DocInfo` `BIN_DATA` record among all of them, the
/// number picture, border-fill and OLE records use (not the record's stored
/// id — the two differ when the stored ids are not `1..n`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hwp5JoinedImageAssetPlan {
    pub ordered_assets: Vec<Hwp5JoinedImageAsset>,
    pub assets_by_reference: BTreeMap<u16, Hwp5JoinedImageAsset>,
    /// Why a reference whose record exists has no image asset, for the
    /// records that are not embedded images (an external link, an extension
    /// that is not an image this crate carries).
    pub unavailable_reasons: BTreeMap<u16, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hwp5ImageGeometryHint {
    width_hwp: i32,
    height_hwp: i32,
}

impl Hwp5JoinedImageAssetPlan {
    pub(crate) fn asset_for_reference(&self, reference: u16) -> Option<&Hwp5JoinedImageAsset> {
        self.assets_by_reference.get(&reference)
    }

    /// The warning reason for a `reference` that has no asset: the record's
    /// own cause when it is known, otherwise the missing-asset reason (no
    /// record, a record that could not be parsed, or no `/BinData` stream).
    pub(crate) fn missing_asset_reason(&self, reference: u16) -> String {
        self.unavailable_reasons
            .get(&reference)
            .cloned()
            .unwrap_or_else(|| format!("missing_image_asset_for_binary_data_id={reference}"))
    }
}

/// Per-document plan of OLE-backed BinData entries, keyed by BinData
/// reference (see [`Hwp5JoinedImageAssetPlan`]).
///
/// This carries the inflated `/BinData/BIN*.OLE` bytes so the projection layer
/// can attempt chart extraction without re-opening the source CFB. Non-OLE
/// entries are excluded; image entries are handled separately via
/// [`Hwp5JoinedImageAssetPlan`].
#[derive(Debug, Default)]
pub(crate) struct Hwp5OleAssetPlan {
    /// Inflated `/BinData/*` bytes by reference, or why the entry could not
    /// be inflated (per-stream cap, ratio limit or a corrupt stream). The
    /// error is reported only if a control references the entry, as the
    /// existing `DroppedControl` warning.
    pub assets_by_reference: BTreeMap<u16, Result<Vec<u8>, ChartOleError>>,
    /// References whose record by position and record by stored id are not
    /// the same record, with both readings spelled out. An OLE reference is
    /// read by position like a picture's, but no Hancom file in hand tells
    /// the two readings apart for OLE (the OLE fixture renumbers ids `1..n`),
    /// so a disagreement is reported rather than settled silently.
    pub reference_ambiguities: BTreeMap<u16, String>,
}

impl Hwp5OleAssetPlan {
    pub(crate) fn inflated_for_reference(
        &self,
        reference: u16,
    ) -> Option<&Result<Vec<u8>, ChartOleError>> {
        self.assets_by_reference.get(&reference)
    }

    /// Both readings of an OLE `reference` when they name different records.
    pub(crate) fn reference_ambiguity(&self, reference: u16) -> Option<&str> {
        self.reference_ambiguities.get(&reference).map(String::as_str)
    }
}

/// Inspect summary for an HWP5 source document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hwp5InspectSummary {
    /// HWP5 file format version (for example, `5.0.2.5`).
    pub version: String,
    /// Number of non-fatal warnings emitted while decoding and projecting
    /// inspectable style/Core semantics.
    pub warning_count: usize,
    /// Validation issue encountered after projection, if any.
    pub validation_error: Option<String>,
    /// DocInfo-derived style and font counts.
    pub doc_info: Hwp5DocInfoSummary,
    /// Aggregate projected document counts.
    pub totals: Hwp5DocumentSummary,
    /// Per-section projected summaries.
    pub sections: Vec<Hwp5SectionSummary>,
}

/// DocInfo-level counts extracted from the HWP5 binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hwp5DocInfoSummary {
    /// Total number of raw `FaceName` records found in `DocInfo`.
    pub font_faces: usize,
    /// Per-language font bucket counts from `IdMappings`, when available.
    pub font_buckets: Option<Hwp5FontBucketSummary>,
    /// Number of character shape records.
    pub char_shapes: usize,
    /// Number of paragraph shape records.
    pub para_shapes: usize,
    /// Number of named style records.
    pub styles: usize,
}

/// Per-language font bucket counts for an HWP5 document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hwp5FontBucketSummary {
    /// Number of Hangul fonts.
    pub hangul: usize,
    /// Number of Latin fonts.
    pub latin: usize,
    /// Number of Hanja fonts.
    pub hanja: usize,
    /// Number of Japanese fonts.
    pub japanese: usize,
    /// Number of Other-script fonts.
    pub other: usize,
    /// Number of Symbol fonts.
    pub symbol: usize,
    /// Number of User-defined fonts.
    pub user: usize,
}

/// Aggregate projected document counts for HWP5 inspection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hwp5DocumentSummary {
    /// Number of sections in the projected document.
    pub sections: usize,
    /// Total paragraph count across every section.
    pub paragraphs: usize,
    /// Number of non-empty paragraphs across every section.
    pub non_empty_paragraphs: usize,
    /// Number of projected tables across every section.
    pub tables: usize,
    /// Number of sections with headers.
    pub headers: usize,
    /// Number of sections with footers.
    pub footers: usize,
    /// Number of sections with page numbers.
    pub page_numbers: usize,
    /// Number of sections marked landscape.
    pub landscape_sections: usize,
}

/// Projected section summary for HWP5 inspection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hwp5SectionSummary {
    /// Zero-based section index.
    pub index: usize,
    /// Number of paragraphs in the section.
    pub paragraphs: usize,
    /// Number of non-empty paragraphs in the section.
    pub non_empty_paragraphs: usize,
    /// Number of projected tables in the section.
    pub tables: usize,
    /// Whether the section has a header.
    pub has_header: bool,
    /// Whether the section has a footer.
    pub has_footer: bool,
    /// Whether the section has a page number.
    pub has_page_number: bool,
    /// Whether the section uses landscape page settings.
    pub landscape: bool,
    /// First non-empty paragraph text, if any.
    pub first_non_empty_text: Option<String>,
}

/// Raw fixture census for an HWP5 package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hwp5CensusReport {
    /// HWP5 file format version (for example, `5.1.1.0`).
    pub version: String,
    /// Whether BodyText and DocInfo streams are document-level compressed.
    pub compressed: bool,
    /// All package entries discovered in the CFB container.
    pub package_entries: Vec<Hwp5PackageEntry>,
    /// Raw DocInfo stream inventory.
    pub doc_info: Hwp5StreamCensus,
    /// Raw BodyText section inventories.
    pub sections: Vec<Hwp5SectionCensus>,
    /// `/BinData/*` stream inventory from the package.
    pub bin_data_streams: Vec<Hwp5BinDataStream>,
}

/// Metadata for a single package entry in an HWP5 CFB container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hwp5PackageEntry {
    /// Full CFB path (for example, `/BodyText/Section0`).
    pub path: String,
    /// Entry kind.
    pub kind: Hwp5PackageEntryKind,
    /// Raw size in bytes from the CFB directory entry.
    pub size: u64,
}

/// Entry type inside an HWP5 CFB container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Hwp5PackageEntryKind {
    /// The root storage object.
    Root,
    /// A storage/directory entry.
    Storage,
    /// A stream/file entry.
    Stream,
}

/// Raw record census for one decompressed HWP5 stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hwp5StreamCensus {
    /// Decompressed byte length used for record parsing.
    pub decoded_size_bytes: usize,
    /// Number of TLV records found in the stream.
    pub record_count: usize,
    /// Aggregated record counts by tag.
    pub tag_counts: Vec<Hwp5TagCount>,
    /// Parsed `BinData` records for streams that contain them.
    pub bin_data_records: Vec<Hwp5BinDataRecordSummary>,
}

/// Raw record census for one BodyText section stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hwp5SectionCensus {
    /// Zero-based section index.
    pub index: usize,
    /// Decompressed byte length used for record parsing.
    pub decoded_size_bytes: usize,
    /// Number of TLV records found in the stream.
    pub record_count: usize,
    /// Aggregated record counts by tag.
    pub tag_counts: Vec<Hwp5TagCount>,
    /// `CtrlHeader` IDs seen in the section.
    pub ctrl_ids: Vec<Hwp5CtrlIdCount>,
    /// Visible Unicode scalar count in raw PARA_TEXT records, independent of
    /// paragraph/control decoding. Extended control payloads and paragraph
    /// terminators are excluded; tabs, line breaks and spaces count once.
    pub para_text_chars: usize,
}

/// Count of a single tag ID in a decompressed HWP5 stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hwp5TagCount {
    /// Numeric tag ID from the record header.
    pub tag_id: u16,
    /// Debug-style tag name (`ParaHeader`, `BinData`, `Unknown(0x999)`...).
    pub tag_name: String,
    /// Number of occurrences.
    pub count: usize,
}

/// Count of one `ctrl_id` in a BodyText section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hwp5CtrlIdCount {
    /// Hex-encoded canonical control ID (`0x74626C20`).
    pub ctrl_id_hex: String,
    /// Printable ASCII rendering when available (`tbl `).
    pub ctrl_id_ascii: String,
    /// Number of `CtrlHeader` records with this ID.
    pub count: usize,
    /// Distinct record nesting levels at which the control occurred.
    pub record_levels: Vec<u16>,
}

/// Summary for a single `/BinData/*` stream entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hwp5BinDataStream {
    /// Stream name relative to `/BinData/`.
    pub name: String,
    /// Raw byte length from the package.
    pub size_bytes: usize,
}

/// Summary for a single `DocInfo/BinData` record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hwp5BinDataRecordSummary {
    /// The id stored in the record, which names its `/BinData/BIN{id:04X}`
    /// stream. References do **not** use it: they use the record's position
    /// (`DocInfo` order), and the two differ when the stored ids are not
    /// `1..n`. `0` for an external link, which stores no id.
    pub binary_data_id: u16,
    /// Expected `/BinData/*` storage name derived from the record; empty for
    /// an external link, which has no stream.
    pub storage_name: String,
    /// File extension from the record payload.
    pub extension: String,
    /// Storage mode (`Embedding`, `Link`, ...).
    pub data_type: String,
    /// Compression mode (`Default`, `Compress`, ...).
    pub compression: String,
    /// Internal decode hint telling image/OLE join paths whether the raw
    /// `/BinData/*` stream must be DEFLATE-decoded before use.
    #[serde(skip_serializing)]
    pub(crate) should_decompress: bool,
    /// The number picture, border-fill and OLE records use to name this
    /// entry: its 1-based position among **all** `DocInfo` `BIN_DATA`
    /// records, counted before parsing (a record that fails to parse still
    /// takes its position).
    #[serde(skip_serializing)]
    pub(crate) reference_ordinal: u16,
}

/// Inspects an HWP5 document from bytes and returns a compact audit summary.
///
/// This is a decode-side helper for tools that need to compare source HWP5
/// structure with converted HWPX output without re-parsing private modules.
///
/// # Errors
///
/// Returns [`Hwp5Error`] if the bytes cannot be opened as a valid HWP5
/// compound document or any required stream cannot be decoded.
pub fn inspect_hwp5(bytes: &[u8]) -> Hwp5Result<Hwp5InspectSummary> {
    let intermediate = decoder::decode_intermediate(bytes)?;
    inspect_decoded_hwp5_intermediate(intermediate)
}

fn inspect_decoded_hwp5_intermediate(
    intermediate: decoder::DecodedHwp5Intermediate,
) -> Hwp5Result<Hwp5InspectSummary> {
    let crate::decoder::DecodedHwp5Intermediate { version, sections, doc_info, warnings, .. } =
        intermediate;
    let mut warnings = warnings;

    let (document, projection_warnings) =
        projection::project_to_core_with_numbering_count(sections, doc_info.numberings.len())?;
    warnings.extend(projection_warnings);

    let sections = summarize_sections(&document);
    let totals = summarize_document(&sections);
    let validation_error = document.validate().err().map(|err| err.to_string());
    let doc_info = Hwp5DocInfoSummary {
        font_faces: doc_info.fonts.len(),
        font_buckets: doc_info.id_mappings.as_ref().map(|m| Hwp5FontBucketSummary {
            hangul: m.hangul_font_count.max(0) as usize,
            latin: m.english_font_count.max(0) as usize,
            hanja: m.hanja_font_count.max(0) as usize,
            japanese: m.japanese_font_count.max(0) as usize,
            other: m.other_font_count.max(0) as usize,
            symbol: m.symbol_font_count.max(0) as usize,
            user: m.user_font_count.max(0) as usize,
        }),
        char_shapes: doc_info.char_shapes.len(),
        para_shapes: doc_info.para_shapes.len(),
        styles: doc_info.styles.len(),
    };

    Ok(Hwp5InspectSummary {
        version,
        warning_count: warnings.len(),
        validation_error,
        doc_info,
        totals,
        sections,
    })
}

/// Builds a raw fixture census for an HWP5 document.
///
/// Unlike [`inspect_hwp5`], this function stays close to the binary package
/// structure. It inventories CFB entries, raw TLV tags, control IDs, and
/// `/BinData/*` streams before any projection to Core/HWPX.
///
/// # Errors
///
/// Returns [`Hwp5Error`] if the package cannot be opened or any decompressed
/// stream fails TLV parsing.
pub fn census_hwp5(bytes: &[u8]) -> Hwp5Result<Hwp5CensusReport> {
    use std::collections::{BTreeMap, BTreeSet};
    use std::io::Cursor;

    use decoder::package::PackageReader;
    use schema::record::{Record, TagId};

    let pkg = PackageReader::open(bytes)?;
    let package_entries = collect_package_entries(bytes)?;

    let doc_info_records = Record::parse_stream(&mut Cursor::new(pkg.doc_info_data()))?;
    let doc_info = Hwp5StreamCensus {
        decoded_size_bytes: pkg.doc_info_data().len(),
        record_count: doc_info_records.len(),
        tag_counts: summarize_tag_counts(&doc_info_records),
        bin_data_records: Vec::new(),
    };

    let mut sections = Vec::with_capacity(pkg.sections_data().len());
    for (index, section_data) in pkg.sections_data().iter().enumerate() {
        let records = Record::parse_stream(&mut Cursor::new(section_data))?;
        let mut ctrl_counts: BTreeMap<u32, (usize, BTreeSet<u16>)> = BTreeMap::new();
        for record in &records {
            if matches!(TagId::from(record.header.tag_id), TagId::CtrlHeader) {
                let ctrl_id = parse_ctrl_id(&record.data);
                let entry = ctrl_counts.entry(ctrl_id).or_insert_with(|| (0, BTreeSet::new()));
                entry.0 += 1;
                entry.1.insert(record.header.level);
            }
        }

        sections.push(Hwp5SectionCensus {
            index,
            decoded_size_bytes: section_data.len(),
            record_count: records.len(),
            tag_counts: summarize_tag_counts(&records),
            para_text_chars: records
                .iter()
                .filter(|r| r.header.tag_id == 0x43)
                .map(|r| raw_para_text_chars(&r.data))
                .sum(),
            ctrl_ids: ctrl_counts
                .into_iter()
                .map(|(ctrl_id, (count, levels))| Hwp5CtrlIdCount {
                    ctrl_id_hex: format!("0x{ctrl_id:08X}"),
                    ctrl_id_ascii: ctrl_id_ascii(ctrl_id),
                    count,
                    record_levels: levels.into_iter().collect(),
                })
                .collect(),
        });
    }

    let bin_data_records = summarize_doc_info_bin_data_records(
        pkg.doc_info_data(),
        pkg.file_header().flags.compressed,
    )?;
    let bin_data_streams = summarize_package_bin_data_streams(&pkg);

    Ok(Hwp5CensusReport {
        version: pkg.file_header().version.to_string(),
        compressed: pkg.file_header().flags.compressed,
        package_entries,
        doc_info: Hwp5StreamCensus {
            decoded_size_bytes: doc_info.decoded_size_bytes,
            record_count: doc_info.record_count,
            tag_counts: doc_info.tag_counts,
            bin_data_records,
        },
        sections,
        bin_data_streams,
    })
}

/// Independent wire census: deliberately does not call Hwp5ParaText::parse.
fn raw_para_text_chars(data: &[u8]) -> usize {
    let units: Vec<u16> = data.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    let mut i = 0;
    let mut count = 0;
    while let Some(&unit) = units.get(i) {
        match unit {
            1..=9 | 11..=12 | 14..=23 => {
                if unit == 9 {
                    count += 1;
                }
                i += 8;
            }
            10 | 24 | 30 | 31 => {
                count += 1;
                i += 1;
            }
            0..=31 => i += 1,
            0xD800..=0xDBFF if units.get(i + 1).is_some_and(|u| (0xDC00..=0xDFFF).contains(u)) => {
                count += 1;
                i += 2;
            }
            _ => {
                count += 1;
                i += 1;
            }
        }
    }
    count
}

/// Builds a raw fixture census for an HWP5 document on disk.
///
/// # Errors
///
/// Returns [`Hwp5Error`] if the file cannot be read or decoded.
pub fn census_hwp5_file(path: impl AsRef<Path>) -> Hwp5Result<Hwp5CensusReport> {
    let bytes = std::fs::read(path.as_ref()).map_err(Hwp5Error::Io)?;
    census_hwp5(&bytes)
}

/// Inspects an HWP5 document from a filesystem path.
///
/// # Errors
///
/// Returns [`Hwp5Error`] if the file cannot be read or decoded.
pub fn inspect_hwp5_file(path: impl AsRef<Path>) -> Hwp5Result<Hwp5InspectSummary> {
    let bytes = std::fs::read(path.as_ref()).map_err(Hwp5Error::Io)?;
    inspect_hwp5(&bytes)
}

/// Builds the current semantic HWP5 document from raw bytes.
///
/// This helper exposes the parser-side semantic reconstruction before any
/// Core or HWPX projection is involved. The current semantic model is
/// intentionally limited to package metadata, DocInfo references, structural
/// subtrees, and the current narrow semantic image model.
///
/// # Errors
///
/// Returns [`Hwp5Error`] if the package cannot be opened or required streams
/// cannot be decoded.
pub fn build_hwp5_semantic(bytes: &[u8]) -> Hwp5Result<Hwp5SemanticDocument> {
    build_hwp5_semantic_with_budget_limit(bytes, MAX_TOTAL_DECOMPRESSED)
}

/// [`build_hwp5_semantic`] under an explicit document decompression budget.
pub(crate) fn build_hwp5_semantic_with_budget_limit(
    bytes: &[u8],
    budget_limit: u64,
) -> Hwp5Result<Hwp5SemanticDocument> {
    let decoded = decoder::decode_intermediate(bytes)?;
    let (image_assets, _budget) = join_hwp5_image_assets(bytes, &decoded, budget_limit)?;
    Ok(semantic_adapter::adapt_to_semantic(&decoded, &image_assets))
}

/// Builds the current semantic HWP5 document from a filesystem path.
///
/// # Errors
///
/// Returns [`Hwp5Error`] if the file cannot be read or decoded.
pub fn build_hwp5_semantic_file(path: impl AsRef<Path>) -> Hwp5Result<Hwp5SemanticDocument> {
    let bytes = std::fs::read(path.as_ref()).map_err(Hwp5Error::Io)?;
    build_hwp5_semantic(&bytes)
}

/// Decodes an HWP5 document with the current image support enabled.
///
/// Unlike [`Hwp5Decoder::decode`], this helper populates `ImageStore` from
/// joined HWP5 `BinData` evidence and projects paragraph-local image runs in
/// the current supported subset.
///
/// # Errors
///
/// Returns [`Hwp5Error`] if package decoding, image asset joining, or Core
/// projection fails.
pub fn decode_hwp5_with_images(bytes: &[u8]) -> Hwp5Result<Hwp5Document> {
    decode_hwp5_with_images_with_budget_limit(bytes, MAX_TOTAL_DECOMPRESSED)
}

/// [`decode_hwp5_with_images`] under an explicit document decompression budget.
pub(crate) fn decode_hwp5_with_images_with_budget_limit(
    bytes: &[u8],
    budget_limit: u64,
) -> Hwp5Result<Hwp5Document> {
    let intermediate = decoder::decode_intermediate(bytes)?;
    let (image_assets, budget) = join_hwp5_image_assets(bytes, &intermediate, budget_limit)?;
    let mut warnings = intermediate.warnings;
    let metadata = intermediate.metadata;
    let numbering_count = intermediate.doc_info.numberings.len();
    let (mut document, image_store, proj_warnings) = projection::project_to_core_with_images(
        intermediate.sections,
        numbering_count,
        &image_assets,
        budget,
    )?;
    document.set_metadata(metadata);
    projection::fill_memo_create_times(&mut document);
    warnings.extend(proj_warnings);

    Ok(Hwp5Document { document, image_store, warnings })
}

/// Decodes an HWP5 file from disk with the current image support enabled.
///
/// # Errors
///
/// Returns [`Hwp5Error`] if the file cannot be read or decoded.
pub fn decode_hwp5_with_images_file(path: impl AsRef<Path>) -> Hwp5Result<Hwp5Document> {
    let bytes = std::fs::read(path.as_ref()).map_err(Hwp5Error::Io)?;
    decode_hwp5_with_images(&bytes)
}

/// Fully decoded HWP5 content projected onto the neutral Core IR, plus the
/// HWP5-native style store and ancillary data an output encoder needs.
///
/// This is the format-neutral boundary between the HWP5 decoder and any
/// output-format orchestrator (for example `hwpforge-convert`'s HWP5 → HWPX
/// path). It deliberately does **not** reference any output format: callers
/// map [`Hwp5Decoded::style_store`] onto their own style representation and run
/// their own validation/encoding step.
#[derive(Debug)]
#[non_exhaustive]
pub struct Hwp5Decoded {
    /// The decoded document in Core's DOM, with metadata already applied.
    pub document: Document<Draft>,
    /// Binary image data extracted from `BinData` streams, including assets
    /// supplemented from border-fill image references.
    pub image_store: ImageStore,
    /// HWP5-native style definitions parsed from the `DocInfo` stream.
    pub style_store: style_store::Hwp5StyleStore,
    /// Per-section captured layout hints (paragraph line segments, table
    /// heights) for output formats that preserve them as fidelity hints.
    pub layout_hints: Vec<layout_hint_patch::SectionLayoutHints>,
    /// Independent hint queues for emitted master parts, grouped by section.
    pub master_layout_hints: Vec<Vec<layout_hint_patch::SectionLayoutHints>>,
    /// Document metadata parsed from `\x05HwpSummaryInformation`.
    pub metadata: hwpforge_core::metadata::Metadata,
    /// Non-fatal warnings collected during decoding and Core projection.
    pub warnings: Vec<Hwp5Warning>,
    /// The `/BinData` storage name (`BIN0006.png`) of every BinData
    /// reference, keyed by the reference: the 1-based position of the
    /// `DocInfo` `BIN_DATA` record, which is what picture and border-fill
    /// image references count — not the id stored in the record.
    ///
    /// External links and records that could not be parsed have no entry.
    /// An output format resolves a style's image reference through this map
    /// (see `hwpforge_convert::hwp5_style_store_to_hwpx_with_bin_data`).
    pub bin_data_reference_names: BTreeMap<u16, String>,
}

/// Decodes an HWP5 document into the neutral [`Hwp5Decoded`] bundle.
///
/// This performs the full HWP5-native decode/projection pipeline — package
/// decode, image/OLE asset joining, layout-hint capture, Core projection,
/// metadata application, and border-fill image supplementation — and returns
/// the result **before** any output-format validation or encoding. It does not
/// depend on any output format.
///
/// # Errors
///
/// Returns [`Hwp5Error`] if the package cannot be opened, required streams
/// cannot be decoded, or Core projection fails.
pub fn decode_hwp5_to_core(bytes: &[u8]) -> Hwp5Result<Hwp5Decoded> {
    decode_hwp5_to_core_with_budget_limit(bytes, MAX_TOTAL_DECOMPRESSED)
}

/// [`decode_hwp5_to_core`] under an explicit document decompression budget.
pub(crate) fn decode_hwp5_to_core_with_budget_limit(
    bytes: &[u8],
    budget_limit: u64,
) -> Hwp5Result<Hwp5Decoded> {
    let intermediate = decoder::decode_intermediate(bytes)?;
    let bin_data_reference_names: BTreeMap<u16, String> = intermediate
        .bin_data_records
        .iter()
        .filter(|record| !record.storage_name.is_empty())
        .map(|record| (record.reference_ordinal, record.storage_name.clone()))
        .collect();
    let (image_assets, mut budget) = join_hwp5_image_assets(bytes, &intermediate, budget_limit)?;
    let ole_assets = join_hwp5_ole_assets(bytes, &intermediate, &mut budget)?;
    let mut warnings = intermediate.warnings;
    let layout_hints =
        layout_hint_patch::capture_layout_hints(&intermediate.sections, &mut warnings);
    let master_layout_hints =
        layout_hint_patch::capture_master_layout_hints(&intermediate.sections, &mut warnings);
    // forward HWP5 SummaryInformation metadata into
    // the projected Core Document so a downstream encoder emits a populated
    // `<opf:metadata>` block.
    let metadata = intermediate.metadata;
    let numbering_count = intermediate.doc_info.numberings.len();

    let style_store = style_store::Hwp5StyleStore::from_doc_info(&intermediate.doc_info);

    let (mut document, mut image_store, proj_warnings) =
        projection::project_to_core_with_images_and_ole(
            intermediate.sections,
            numbering_count,
            &image_assets,
            &ole_assets,
            budget,
        )?;
    document.set_metadata(metadata.clone());
    projection::fill_memo_create_times(&mut document);
    warnings.extend(proj_warnings);
    hwpforge_core::style_lookup::validate_body_borders(
        &document,
        style_store.border_fills().iter().map(|slot| slot.id),
    )?;
    projection::drop_cell_zones_with_unknown_border_fill(
        &mut document,
        style_store.border_fills.len(),
        &mut warnings,
    );
    supplement_border_fill_image_assets(
        &style_store,
        &image_assets,
        &mut image_store,
        &mut warnings,
    );

    Ok(Hwp5Decoded {
        document,
        image_store,
        style_store,
        layout_hints,
        master_layout_hints,
        metadata,
        warnings,
        bin_data_reference_names,
    })
}

fn supplement_border_fill_image_assets(
    hwp5_styles: &style_store::Hwp5StyleStore,
    image_assets: &Hwp5JoinedImageAssetPlan,
    image_store: &mut ImageStore,
    warnings: &mut Vec<Hwp5Warning>,
) {
    for reference in hwp5_styles.border_fill_image_binary_ids() {
        let Some(asset) = image_assets.asset_for_reference(reference) else {
            push_projection_fallback(
                warnings,
                "style.border_fill.image",
                image_assets.missing_asset_reason(reference),
            );
            continue;
        };
        image_store.insert(asset.payload.storage_name.clone(), asset.bytes.clone());
    }
}

/// Joins `DocInfo/BinData` image records with their `/BinData/*` streams.
///
/// Opens the package under `budget_limit` and charges every decompressed
/// image to the document budget, which is returned for the later stages (OLE
/// join, projection) to continue from.
fn join_hwp5_image_assets(
    bytes: &[u8],
    intermediate: &decoder::DecodedHwp5Intermediate,
    budget_limit: u64,
) -> Hwp5Result<(Hwp5JoinedImageAssetPlan, DecompressBudget)> {
    use decoder::package::PackageReader;

    let pkg = PackageReader::open_with_budget(bytes, budget_limit)?;
    let mut budget = pkg.remaining_budget();
    let geometry_hints: BTreeMap<u16, Hwp5ImageGeometryHint> =
        collect_image_geometry_hints(&intermediate.sections);
    let mut ordered_assets: Vec<Hwp5JoinedImageAsset> = Vec::new();
    let mut assets_by_reference: BTreeMap<u16, Hwp5JoinedImageAsset> = BTreeMap::new();
    let mut unavailable_reasons: BTreeMap<u16, String> = BTreeMap::new();

    for record in &intermediate.bin_data_records {
        let reference = record.reference_ordinal;
        if record.storage_name.is_empty() {
            unavailable_reasons.insert(
                reference,
                format!("bin_data_reference={reference} is an external link (not carried)"),
            );
            continue;
        }
        let extension = record.extension.to_ascii_lowercase();
        if !is_supported_image_extension(&extension) {
            unavailable_reasons.insert(
                reference,
                format!(
                    "bin_data_reference={reference} extension '{}' is not a supported image",
                    record.extension
                ),
            );
            continue;
        }

        let Some(raw_data) = pkg.bin_data().get(&record.storage_name) else {
            continue;
        };
        let data: Vec<u8> =
            decode_bin_data_payload(raw_data, record, &record.storage_name, &mut budget)?;

        let asset = Hwp5JoinedImageAsset {
            payload: Hwp5SemanticImagePayload {
                binary_data_id: record.binary_data_id,
                storage_name: record.storage_name.clone(),
                package_path: format!("BinData/{}", record.storage_name),
                format: semantic_image_format_from_extension(&extension),
                width_hwp: geometry_hints.get(&reference).map(|hint| hint.width_hwp),
                height_hwp: geometry_hints.get(&reference).map(|hint| hint.height_hwp),
            },
            bytes: data,
        };
        assets_by_reference.insert(reference, asset.clone());
        ordered_assets.push(asset);
    }

    Ok((
        Hwp5JoinedImageAssetPlan { ordered_assets, assets_by_reference, unavailable_reasons },
        budget,
    ))
}

/// Inflates every OLE BinData entry once, under the per-stream cap and the
/// decompression-ratio limit, charging the inflated bytes to `budget`.
///
/// An entry over the cap or the ratio is kept as an error and dropped with a
/// warning only if a control references it; exceeding the document budget
/// fails the document.
fn join_hwp5_ole_assets(
    bytes: &[u8],
    intermediate: &decoder::DecodedHwp5Intermediate,
    budget: &mut DecompressBudget,
) -> Hwp5Result<Hwp5OleAssetPlan> {
    use decoder::package::PackageReader;

    let pkg = PackageReader::open(bytes)?;
    let mut assets_by_reference: BTreeMap<u16, Result<Vec<u8>, ChartOleError>> = BTreeMap::new();
    for record in &intermediate.bin_data_records {
        let extension = record.extension.to_ascii_lowercase();
        if extension != "ole" {
            continue;
        }
        let Some(raw_data) = pkg.bin_data().get(&record.storage_name) else {
            continue;
        };
        let path = format!("/BinData/{}", record.storage_name);
        let inflated = match decoder::package::decompress_ratio_checked(raw_data, &path) {
            Ok(inflated) => {
                budget.charge(inflated.len() as u64, &format!("{path} (inflated OLE)"))?;
                Ok(inflated)
            }
            Err(err) => Err(ChartOleError::Inflate(err.to_string())),
        };
        assets_by_reference.insert(record.reference_ordinal, inflated);
    }
    let reference_ambiguities = reference_ambiguities(&intermediate.bin_data_records);
    Ok(Hwp5OleAssetPlan { assets_by_reference, reference_ambiguities })
}

#[cfg(test)]
thread_local! {
    /// Records [`reference_ambiguities`] has looked at, counted per thread
    /// in tests so a test can bound the work without timing it.
    pub(crate) static RECORD_VISITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// `records`, iterated — every scan of the `BIN_DATA` records in
/// [`reference_ambiguities`] goes through here so tests can count it.
fn record_visits(
    records: &[Hwp5BinDataRecordSummary],
) -> impl Iterator<Item = &Hwp5BinDataRecordSummary> {
    records.iter().inspect(|_| {
        #[cfg(test)]
        RECORD_VISITS.with(|visits| visits.set(visits.get() + 1));
    })
}

/// Every reference whose record by position differs from its record by
/// stored id, with both readings (`ordinal 3 → external link, storage id 3 →
/// BIN0003.OLE`). Covers every `BIN_DATA` slot — external links, records
/// that could not be parsed and records without a stream included — not
/// just the loaded OLE assets. When several records store the same id, the
/// first one in `DocInfo` order is the id reading.
pub(crate) fn reference_ambiguities(records: &[Hwp5BinDataRecordSummary]) -> BTreeMap<u16, String> {
    // Both readings are indexed once, so the check stays linear in the
    // number of records (a document may hold 65,535 of them).
    let mut by_position: BTreeMap<u16, usize> = BTreeMap::new();
    let mut by_id: BTreeMap<u16, usize> = BTreeMap::new();
    for (index, record) in record_visits(records).enumerate() {
        by_position.insert(record.reference_ordinal, index);
        if !record.storage_name.is_empty() {
            by_id.entry(record.binary_data_id).or_insert(index);
        }
    }
    let describe = |slot: Option<usize>| match slot.map(|index| &records[index]) {
        Some(record) if record.storage_name.is_empty() => "external link".to_string(),
        Some(record) => record.storage_name.clone(),
        None => "no parsed record".to_string(),
    };
    let references: BTreeSet<u16> =
        by_position.keys().chain(by_id.keys()).copied().filter(|r| *r != 0).collect();
    references
        .into_iter()
        .filter_map(|reference| {
            let ordinal = by_position.get(&reference).copied();
            let id = by_id.get(&reference).copied();
            (ordinal != id).then(|| {
                let reason = format!(
                    "ordinal {reference} → {}, storage id {reference} → {}",
                    describe(ordinal),
                    describe(id)
                );
                (reference, reason)
            })
        })
        .collect()
}

/// Returns the image bytes of one BinData entry, decompressing when the
/// record says so. Decompressed bytes are charged to `budget`; images get the
/// per-stream cap but no ratio limit (legitimate uncompressed BMPs compress
/// close to 100x).
fn decode_bin_data_payload(
    raw_data: &[u8],
    record: &Hwp5BinDataRecordSummary,
    stream_name: &str,
    budget: &mut DecompressBudget,
) -> Hwp5Result<Vec<u8>> {
    if !record.should_decompress {
        return Ok(raw_data.to_vec());
    }

    let data =
        decoder::package::decompress_stream(raw_data).map_err(|_| Hwp5Error::RecordParse {
            offset: 0,
            detail: format!("BinData '{stream_name}' decompression failed"),
        })?;
    budget.charge(data.len() as u64, &format!("/BinData/{stream_name} (decompressed image)"))?;
    Ok(data)
}

fn collect_image_geometry_hints(
    sections: &[decoder::section::SectionResult],
) -> BTreeMap<u16, Hwp5ImageGeometryHint> {
    let mut hints: BTreeMap<u16, Hwp5ImageGeometryHint> = BTreeMap::new();
    for section in sections {
        // Keep the existing first-wins asset geometry policy in wire order.
        // A master is a distinct host, but may reference the same BinData as
        // a body picture before or after its section-owned list.
        let mut masters = section.master_pages.iter().peekable();
        for (index, paragraph) in section.paragraphs.iter().enumerate() {
            let mut from = 0;
            while let Some(master) = masters.next_if(|m| m.body_paragraph_index == index) {
                let to = master.body_control_index.min(paragraph.controls.len()).max(from);
                collect_image_geometry_hints_in_controls(&paragraph.controls[from..to], &mut hints);
                collect_image_geometry_hints_in_paragraphs(&master.paragraphs, &mut hints);
                from = to;
            }
            collect_image_geometry_hints_in_controls(&paragraph.controls[from..], &mut hints);
        }
        for master in masters {
            collect_image_geometry_hints_in_paragraphs(&master.paragraphs, &mut hints);
        }
    }
    hints
}

fn collect_image_geometry_hints_in_paragraphs(
    paragraphs: &[decoder::section::Hwp5Paragraph],
    hints: &mut BTreeMap<u16, Hwp5ImageGeometryHint>,
) {
    for paragraph in paragraphs {
        collect_image_geometry_hints_in_controls(&paragraph.controls, hints);
    }
}

fn collect_image_geometry_hints_in_controls(
    controls: &[decoder::section::Hwp5Control],
    hints: &mut BTreeMap<u16, Hwp5ImageGeometryHint>,
) {
    for control in controls {
        match control {
            decoder::section::Hwp5Control::Image(image) => {
                record_image_geometry_hint(
                    image.binary_data_id,
                    image.geometry.width,
                    image.geometry.height,
                    hints,
                );
            }
            decoder::section::Hwp5Control::Table(table) => {
                for cell in &table.cells {
                    collect_image_geometry_hints_in_paragraphs(&cell.paragraphs, hints);
                }
            }
            decoder::section::Hwp5Control::Header(subtree)
            | decoder::section::Hwp5Control::Footer(subtree)
            | decoder::section::Hwp5Control::Footnote(subtree)
            | decoder::section::Hwp5Control::Endnote(subtree) => {
                collect_image_geometry_hints_in_paragraphs(&subtree.paragraphs, hints);
            }
            decoder::section::Hwp5Control::TextBox(textbox) => {
                collect_image_geometry_hints_in_paragraphs(&textbox.paragraphs, hints);
            }
            // Group children may themselves carry image geometry;
            // the children Vec can hold any control.
            decoder::section::Hwp5Control::Group(group) => {
                for child in &group.children {
                    collect_image_geometry_hints_in_controls(
                        std::slice::from_ref(&child.control),
                        hints,
                    );
                }
            }
            decoder::section::Hwp5Control::Line(_)
            | decoder::section::Hwp5Control::Rect(_)
            | decoder::section::Hwp5Control::Polygon(_)
            | decoder::section::Hwp5Control::Ellipse(_)
            | decoder::section::Hwp5Control::Arc(_)
            | decoder::section::Hwp5Control::Curve(_)
            | decoder::section::Hwp5Control::TextArt(_)
            | decoder::section::Hwp5Control::ConnectLine(_)
            | decoder::section::Hwp5Control::Equation(_)
            | decoder::section::Hwp5Control::Memo(_)
            | decoder::section::Hwp5Control::Dutmal(_)
            | decoder::section::Hwp5Control::Compose(_)
            | decoder::section::Hwp5Control::IndexMark(_)
            | decoder::section::Hwp5Control::ClickHere(_)
            | decoder::section::Hwp5Control::SummaryField(_)
            | decoder::section::Hwp5Control::DateCodeField(_)
            | decoder::section::Hwp5Control::PathField(_)
            | decoder::section::Hwp5Control::CrossRef(_)
            | decoder::section::Hwp5Control::InlinePageNumber(_)
            | decoder::section::Hwp5Control::NewNumber(_)
            | decoder::section::Hwp5Control::PageHiding(_)
            | decoder::section::Hwp5Control::OleObject(_)
            | decoder::section::Hwp5Control::Bookmark { .. }
            | decoder::section::Hwp5Control::Unknown { .. } => {}
        }
    }
}

fn record_image_geometry_hint(
    binary_data_id: u16,
    width_hwp: u32,
    height_hwp: u32,
    hints: &mut BTreeMap<u16, Hwp5ImageGeometryHint>,
) {
    let Some(width_hwp): Option<i32> = positive_i32_from_u32(width_hwp) else {
        return;
    };
    let Some(height_hwp): Option<i32> = positive_i32_from_u32(height_hwp) else {
        return;
    };
    hints.entry(binary_data_id).or_insert(Hwp5ImageGeometryHint { width_hwp, height_hwp });
}

fn is_supported_image_extension(extension: &str) -> bool {
    matches!(extension, "png" | "jpg" | "jpeg" | "gif" | "bmp" | "wmf" | "emf")
}

fn semantic_image_format_from_extension(extension: &str) -> Hwp5SemanticImageFormat {
    match extension {
        "png" => Hwp5SemanticImageFormat::Png,
        "jpg" | "jpeg" => Hwp5SemanticImageFormat::Jpeg,
        "gif" => Hwp5SemanticImageFormat::Gif,
        "bmp" => Hwp5SemanticImageFormat::Bmp,
        "wmf" => Hwp5SemanticImageFormat::Wmf,
        "emf" => Hwp5SemanticImageFormat::Emf,
        other => Hwp5SemanticImageFormat::Unknown(other.to_string()),
    }
}

fn summarize_sections(document: &Document<Draft>) -> Vec<Hwp5SectionSummary> {
    document
        .sections()
        .iter()
        .enumerate()
        .map(|(index, section)| {
            let counts = section.content_counts();
            let non_empty_paragraphs = section
                .paragraphs
                .iter()
                .filter(|para| !para.text_content().trim().is_empty())
                .count();
            let first_non_empty_text = first_visible_text_in_paragraphs(&section.paragraphs);

            Hwp5SectionSummary {
                index,
                paragraphs: section.paragraphs.len(),
                non_empty_paragraphs,
                tables: counts.tables,
                has_header: !section.headers.is_empty(),
                has_footer: !section.footers.is_empty(),
                has_page_number: section.page_number.is_some(),
                landscape: section.page_settings.landscape,
                first_non_empty_text,
            }
        })
        .collect()
}

fn collect_package_entries(bytes: &[u8]) -> Hwp5Result<Vec<Hwp5PackageEntry>> {
    let comp =
        cfb::OpenOptions::new().open_with(std::io::Cursor::new(bytes)).map_err(Hwp5Error::Io)?;

    let mut entries: Vec<Hwp5PackageEntry> = comp
        .walk()
        .map(|entry| Hwp5PackageEntry {
            path: entry.path().display().to_string(),
            kind: if entry.is_root() {
                Hwp5PackageEntryKind::Root
            } else if entry.is_storage() {
                Hwp5PackageEntryKind::Storage
            } else {
                Hwp5PackageEntryKind::Stream
            },
            size: entry.len(),
        })
        .collect();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(entries)
}

fn summarize_doc_info_bin_data_records(
    doc_info_data: &[u8],
    file_is_compressed: bool,
) -> Hwp5Result<Vec<Hwp5BinDataRecordSummary>> {
    use std::io::Cursor;

    use schema::header::Hwp5RawBinData;
    use schema::record::{Record, TagId};

    let records = Record::parse_stream(&mut Cursor::new(doc_info_data))?;
    Ok(records
        .iter()
        .filter(|record| matches!(TagId::from(record.header.tag_id), TagId::BinData))
        // The position is taken before parsing: references count every
        // record, so one that fails to parse must still use up its number.
        .enumerate()
        .filter_map(|(index, record)| {
            // A position past u16::MAX cannot be named by any (u16)
            // reference, so dropping it loses nothing reachable.
            let reference_ordinal = u16::try_from(index + 1).ok()?;
            let parsed = Hwp5RawBinData::parse(&record.data).ok()?;
            Some((reference_ordinal, parsed))
        })
        .map(|(reference_ordinal, record)| Hwp5BinDataRecordSummary {
            reference_ordinal,
            binary_data_id: record.binary_data_id,
            storage_name: record.storage_name(),
            extension: record.extension,
            data_type: format!("{:?}", record.data_type),
            compression: format!("{:?}", record.compression),
            should_decompress: record.compression.should_decompress(file_is_compressed),
        })
        .collect())
}

fn summarize_package_bin_data_streams(
    pkg: &decoder::package::PackageReader,
) -> Vec<Hwp5BinDataStream> {
    let mut bin_data_streams: Vec<Hwp5BinDataStream> = pkg
        .bin_data()
        .iter()
        .map(|(name, data)| Hwp5BinDataStream { name: name.clone(), size_bytes: data.len() })
        .collect();
    bin_data_streams.sort_by(|a, b| a.name.cmp(&b.name));
    bin_data_streams
}

fn summarize_tag_counts(records: &[schema::record::Record]) -> Vec<Hwp5TagCount> {
    use std::collections::BTreeMap;

    let mut counts: BTreeMap<u16, usize> = BTreeMap::new();
    for record in records {
        *counts.entry(record.header.tag_id).or_default() += 1;
    }

    counts
        .into_iter()
        .map(|(tag_id, count)| Hwp5TagCount { tag_id, tag_name: tag_name(tag_id), count })
        .collect()
}

fn tag_name(tag_id: u16) -> String {
    match schema::record::TagId::from(tag_id) {
        schema::record::TagId::Unknown(_) => format!("Unknown(0x{tag_id:04X})"),
        tag => format!("{tag:?}"),
    }
}

fn parse_ctrl_id(data: &[u8]) -> u32 {
    if data.len() < 4 {
        return 0;
    }
    u32::from_le_bytes([data[0], data[1], data[2], data[3]])
}

fn ctrl_id_ascii(ctrl_id: u32) -> String {
    let bytes = ctrl_id.to_be_bytes();
    bytes
        .iter()
        .map(|byte| if (0x20..=0x7E).contains(byte) { char::from(*byte) } else { '.' })
        .collect()
}

fn first_visible_text_in_paragraphs(
    paragraphs: &[hwpforge_core::paragraph::Paragraph],
) -> Option<String> {
    paragraphs.iter().find_map(first_visible_text_in_paragraph)
}

fn first_visible_text_in_paragraph(para: &hwpforge_core::paragraph::Paragraph) -> Option<String> {
    para.runs.iter().find_map(|run| match &run.content {
        // Text + InlineText share the "first visible trimmed text"
        // semantic via the unified `plain_text()` accessor.
        hwpforge_core::run::RunContent::Text(_) | hwpforge_core::run::RunContent::InlineText(_) => {
            let cow = run.content.plain_text()?;
            let trimmed = cow.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        hwpforge_core::run::RunContent::Table(table) => first_visible_text_in_table(table),
        _ => None,
    })
}

fn first_visible_text_in_table(table: &hwpforge_core::table::Table) -> Option<String> {
    table.rows.iter().find_map(|row| {
        row.cells.iter().find_map(|cell| first_visible_text_in_paragraphs(&cell.paragraphs))
    })
}

fn summarize_document(sections: &[Hwp5SectionSummary]) -> Hwp5DocumentSummary {
    Hwp5DocumentSummary {
        sections: sections.len(),
        paragraphs: sections.iter().map(|section| section.paragraphs).sum(),
        non_empty_paragraphs: sections.iter().map(|section| section.non_empty_paragraphs).sum(),
        tables: sections.iter().map(|section| section.tables).sum(),
        headers: sections.iter().filter(|section| section.has_header).count(),
        footers: sections.iter().filter(|section| section.has_footer).count(),
        page_numbers: sections.iter().filter(|section| section.has_page_number).count(),
        landscape_sections: sections.iter().filter(|section| section.landscape).count(),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod raw_census_tests {
    /// 이것을 실패시키는 것: 제어 payload까지 글자로 세기 / surrogate를 두 자로 세기.
    #[test]
    fn raw_para_text_counts_scalars_and_skips_control_payloads() {
        let mut units: Vec<u16> = "A😀가".encode_utf16().collect();
        units.extend([0x17, 0x7073, 0x7463, 123, 456, 789, 999, 0x17]);
        units.extend([9, 0, 0, 0, 0, 0, 0, 9, 10, 24, 30, 31, 13]);
        let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(super::raw_para_text_chars(&bytes), 8);
    }
}
