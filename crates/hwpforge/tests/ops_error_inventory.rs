//! Audit: no upstream error or warning variant goes unclassified.
//!
//! Three checks, plus the runtime cross-check:
//!
//! 1. the regenerated inventory equals the tracked JSON file;
//! 2. every wrapped enum's variants appear in the literal mapping tables
//!    below, and the tables name nothing the inventory does not have;
//! 3. no public `*Error`/`*Warning` enum in a manifest file is unnamed;
//! 4. constructing one value per variant produces the code the table claims.
//!
//! The tables are literal data on purpose: deriving them by calling
//! `code()` would make the audit agree with whatever the mapping happens to
//! do, and would follow the `ops-md` feature gate while the syn scan records
//! every syntactic variant regardless of `cfg`.
//!
//! A few variants carry another error and delegate the classification
//! (`HwpxError::Core`, `StamperError::Stamp`, …). For those the table
//! records the code of the *sample this test builds*.
//!
//! Regenerate after an intentional upstream change:
//! `UPDATE_INVENTORY=1 cargo nextest run -p hwpforge --all-features`.
#![cfg(feature = "ops-md")]

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use hwpforge::core::error::{CoreError, ValidationError};
use hwpforge::core::image::ImageFormat;
use hwpforge::core::table::grid::GridCoord;
use hwpforge::foundation::diagnostics::OpsCode;
use hwpforge::foundation::FoundationError;
use hwpforge::hwpx::grid_addr::GridAddrError;
use hwpforge::hwpx::stamp::{CellStampError, StampError, StampMapError, StamperError};
use hwpforge::hwpx::{
    CellEditError, CodecFailure, CodecStage, DecodeWarning, EncodeWarning, FillError, HwpxError,
    HwpxErrorCode, ParagraphPath, PatchError, PathSeg, ReadError, SectionWorkflowError,
    SectionWorkflowWarning, StructuralEditError, StructuralWarning,
};
use hwpforge::md::assets::{AssetOutcome, RunLocator};
use hwpforge::md::embed::ImageEmbedSkipReason;
use hwpforge::md::{MdError, MdWarning};
use hwpforge::ops::{OpsError, OpsWarning};

#[cfg(feature = "ops-docx")]
#[path = "support/docx_diagnostics.rs"]
mod docx_diagnostics;
#[path = "support/error_inventory.rs"]
mod error_inventory;

const TRACKED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/ops_error_inventory.json");

// ── the mapping tables (literal data — see the module docs) ──────

type Table = &'static [(&'static str, &'static [(&'static str, &'static str)])];

const ERROR_MAPPING: Table = &[
    (
        "DocxError",
        &[
            ("MissingPart", "DOCX_DECODE_FAILED"),
            ("AmbiguousPart", "DOCX_DECODE_FAILED"),
            ("OpaquePart", "DOCX_DECODE_FAILED"),
            ("MissingContentType", "DOCX_DECODE_FAILED"),
            ("ContentTypeMismatch", "DOCX_DECODE_FAILED"),
            ("UnsupportedEncoding", "DOCX_DECODE_FAILED"),
            ("Invalid", "DOCX_DECODE_FAILED"),
            ("Limit", "DOCX_DECODE_FAILED"),
            ("Package", "DOCX_DECODE_FAILED"),
            ("TrackedChange", "DOCX_DECODE_FAILED"),
        ],
    ),
    (
        "HwpxError",
        &[
            ("LegacyJsonTabs", "DECODE_FAILED"),
            ("Zip", "DECODE_FAILED"),
            ("InvalidMimetype", "DECODE_FAILED"),
            ("MissingFile", "DECODE_FAILED"),
            ("XmlParse", "DECODE_FAILED"),
            ("InvalidAttribute", "DECODE_FAILED"),
            ("IndexOutOfBounds", "DECODE_FAILED"),
            ("InvalidStructure", "DECODE_FAILED"),
            ("LayoutCacheDropped", "DECODE_FAILED"),
            ("Io", "DECODE_FAILED"),
            ("Core", "DECODE_FAILED"),
            ("Foundation", "DECODE_FAILED"),
            ("XmlSerialize", "DECODE_FAILED"),
        ],
    ),
    (
        "FoundationError",
        &[
            ("InvalidHwpUnit", "INTERNAL_INVARIANT"),
            ("InvalidColor", "INTERNAL_INVARIANT"),
            ("IndexOutOfBounds", "INTERNAL_INVARIANT"),
            ("EmptyIdentifier", "INTERNAL_INVARIANT"),
            ("InvalidField", "INTERNAL_INVARIANT"),
            ("ParseError", "INTERNAL_INVARIANT"),
        ],
    ),
    (
        "CoreError",
        &[
            ("MeasureUnitMismatch", "VALIDATION_FAILED"),
            ("MeasureOverflow", "VALIDATION_FAILED"),
            ("MeasureOffGrid", "VALIDATION_FAILED"),
            ("Validation", "VALIDATION_FAILED"),
            ("Foundation", "INTERNAL_INVARIANT"),
            ("InvalidStructure", "VALIDATION_FAILED"),
        ],
    ),
    (
        "FillError",
        &[
            ("EmptyValue", "EMPTY_FIELD_VALUE"),
            ("UnknownField", "FIELD_NOT_FOUND"),
            ("DuplicateFieldName", "FIELD_NAME_AMBIGUOUS"),
            ("UnfillableField", "FIELD_NOT_FILLABLE"),
            ("Workflow", "FILL_FAILED"),
            ("Codec", "DECODE_FAILED"),
            ("Patch", "PATCH_FAILED"),
            ("Invariant", "INTERNAL_INVARIANT"),
        ],
    ),
    (
        "PatchError",
        &[
            ("Codec", "DECODE_FAILED"),
            ("Rejected", "PATCH_FAILED"),
            ("SectionOutOfRange", "SECTION_OUT_OF_RANGE"),
            ("ProtectedFieldRange", "PROTECTED_FIELD_RANGE"),
            ("SemanticLoss", "ENCODE_SEMANTIC_LOSS"),
            ("Invariant", "INTERNAL_INVARIANT"),
        ],
    ),
    (
        "CellEditError",
        &[
            ("TableNotFound", "TABLE_NOT_FOUND"),
            ("TableGridInvalid", "TABLE_GRID_INVALID"),
            ("CellNotFound", "CELL_NOT_FOUND"),
            ("LabelAmbiguous", "CELL_LABEL_AMBIGUOUS"),
            ("NonTextContent", "CELL_HAS_NON_TEXT_CONTENT"),
            ("TargetDuplicate", "CELL_TARGET_DUPLICATE"),
            ("TargetConflict", "CELL_TARGET_CONFLICT"),
            ("Codec", "ENCODE_FAILED"),
            ("Invariant", "INTERNAL_INVARIANT"),
            ("NestingTooDeep", "VALIDATION_FAILED"),
            ("NotRoundTripSafe", "INPUT_NOT_ROUNDTRIP_SAFE"),
            ("UncarriedZipEntries", "INPUT_ENTRIES_NOT_CARRIED"),
            ("SemanticLoss", "ENCODE_SEMANTIC_LOSS"),
        ],
    ),
    (
        "ReadError",
        &[
            ("Codec", "DECODE_FAILED"),
            ("SectionOutOfRange", "SECTION_OUT_OF_RANGE"),
            ("ParaRangeInvalid", "READ_PARA_RANGE_INVALID"),
            ("TableOutOfRange", "TABLE_NOT_FOUND"),
            ("TableUnaddressable", "TABLE_GRID_INVALID"),
            ("FieldNotFound", "FIELD_NOT_FOUND"),
        ],
    ),
    (
        "StructuralEditError",
        &[
            ("PreservingDeleteRefused", "INPUT_NOT_ROUNDTRIP_SAFE"),
            ("PreservingInsertRefused", "INPUT_NOT_ROUNDTRIP_SAFE"),
            ("Codec", "ENCODE_FAILED"),
            ("Invariant", "INTERNAL_INVARIANT"),
            ("ProtectedFieldRange", "PROTECTED_FIELD_RANGE"),
            ("NotRoundTripSafe", "INPUT_NOT_ROUNDTRIP_SAFE"),
            ("UncarriedZipEntries", "INPUT_ENTRIES_NOT_CARRIED"),
            ("SectionOutOfRange", "SECTION_OUT_OF_RANGE"),
            ("ParagraphOutOfRange", "PARAGRAPH_OUT_OF_RANGE"),
            ("DuplicateTarget", "DUPLICATE_TARGET"),
            ("ReferenceStranded", "REFERENCE_STRANDED"),
            ("HardBreakLoss", "HARD_BREAK_LOSS"),
            ("EmptySection", "EMPTY_SECTION"),
            ("SectionPropertiesParagraph", "SECTION_PROPERTIES_PARAGRAPH"),
            ("SpanCountMismatch", "SPAN_COUNT_MISMATCH"),
            ("DeltaMismatch", "SELF_VERIFY_FAILED"),
            ("MultiParagraphText", "MULTI_PARAGRAPH_TEXT"),
            ("InsertBeforeSectionProperties", "INSERT_BEFORE_SECTION_PROPERTIES"),
        ],
    ),
    (
        "GridAddrError",
        &[
            ("ShapeMismatch", "GRID_ADDR_INVALID"),
            ("AddrMalformed", "GRID_ADDR_INVALID"),
            ("AddrMismatch", "GRID_ADDR_INVALID"),
            ("AddrOnUnaddressableTable", "GRID_ADDR_INVALID"),
        ],
    ),
    (
        "SectionWorkflowError",
        &[
            ("Decode", "DECODE_FAILED"),
            ("SectionOutOfRange", "SECTION_OUT_OF_RANGE"),
            ("SectionIndexMismatch", "SECTION_INDEX_MISMATCH"),
            ("PreservingPatch", "PATCH_FAILED"),
        ],
    ),
    (
        "StamperError",
        &[
            ("PreservingStampRefused", "INPUT_ENTRIES_NOT_CARRIED"),
            ("Codec", "ENCODE_FAILED"),
            ("Invariant", "INTERNAL_INVARIANT"),
            ("NotRoundTripSafe", "INPUT_NOT_ROUNDTRIP_SAFE"),
            ("UncarriedZipEntries", "INPUT_ENTRIES_NOT_CARRIED"),
            ("Stamp", "STAMP_NAME_EMPTY"),
            ("ManifestInvariant", "STAMP_MANIFEST_INVARIANT"),
            ("SourceHashMismatch", "STAMP_SOURCE_HASH_MISMATCH"),
            ("CellStamp", "STAMP_NAME_EMPTY"),
            ("DeltaMismatch", "SELF_VERIFY_FAILED"),
            ("SemanticLoss", "ENCODE_SEMANTIC_LOSS"),
        ],
    ),
    (
        "StampError",
        &[
            ("UnknownSpec", "STAMP_SPEC_STALE"),
            ("MarkerMismatch", "STAMP_MARKER_MISMATCH"),
            ("DuplicateSpec", "STAMP_SPEC_DUPLICATE"),
            ("DuplicateName", "STAMP_NAME_DUPLICATE"),
            ("NameCollision", "STAMP_NAME_COLLISION"),
            ("UncoveredCandidate", "STAMP_CANDIDATE_UNCOVERED"),
            ("EmptyName", "STAMP_NAME_EMPTY"),
        ],
    ),
    (
        "CellStampError",
        &[
            ("TableNotFound", "TABLE_NOT_FOUND"),
            ("TableGridInvalid", "TABLE_GRID_INVALID"),
            ("NotAnAnchor", "STAMP_CELL_NOT_ANCHOR"),
            ("TargetNotStampable", "STAMP_CELL_NOT_EMPTY"),
            ("LabelDrift", "STAMP_LABEL_DRIFT"),
            ("UnknownCandidate", "STAMP_CELL_NOT_CANDIDATE"),
            ("DuplicateTarget", "CELL_TARGET_DUPLICATE"),
            ("EmptyName", "STAMP_NAME_EMPTY"),
            ("BlankHint", "STAMP_HINT_BLANK"),
            ("DuplicateName", "STAMP_NAME_DUPLICATE"),
            ("NameCollision", "STAMP_NAME_COLLISION"),
            ("UncoveredCandidate", "STAMP_CANDIDATE_UNCOVERED"),
        ],
    ),
    (
        "StampMapError",
        &[
            ("Parse", "INVALID_STAMP_MAP"),
            ("UnsupportedShape", "INVALID_STAMP_MAP"),
            ("UnsupportedVersion", "INVALID_STAMP_MAP"),
            ("InvalidSourceHash", "INVALID_STAMP_MAP"),
            ("BlankHint", "INVALID_STAMP_MAP"),
        ],
    ),
    (
        "MdError",
        &[
            ("InvalidFrontmatter", "MD_DECODE_FAILED"),
            ("FrontmatterUnclosed", "MD_DECODE_FAILED"),
            ("TemplateResolution", "MD_DECODE_FAILED"),
            ("UnsupportedStructure", "MD_DECODE_FAILED"),
            ("OrphanNoteDefinition", "MD_DECODE_FAILED"),
            ("DuplicateNoteDefinition", "MD_DECODE_FAILED"),
            ("EmptyNoteDefinition", "MD_DECODE_FAILED"),
            ("NestedNoteReference", "MD_DECODE_FAILED"),
            ("NoteExpansionBudgetExceeded", "MD_DECODE_FAILED"),
            ("LosslessParse", "MD_DECODE_FAILED"),
            ("LosslessMissingAttribute", "MD_DECODE_FAILED"),
            ("LosslessInvalidAttribute", "MD_DECODE_FAILED"),
            ("FileTooLarge", "INPUT_TOO_LARGE"),
            ("AssetPlanMismatch", "ASSET_PLAN_MISMATCH"),
            ("AssetIdentityConflict", "ASSET_IDENTITY_CONFLICT"),
            ("Io", "MD_DECODE_FAILED"),
            ("Core", "MD_DECODE_FAILED"),
            ("Blueprint", "MD_DECODE_FAILED"),
            ("Foundation", "MD_DECODE_FAILED"),
        ],
    ),
];

// The tables above are the DECODE stage (the wrappers `OpsError::Decode` /
// `OpsError::MdDecode`). `encode_stage_reports_encode_failed` checks the
// other stage: every HWPX variant → `ENCODE_FAILED`, every Markdown variant
// → `ENCODE_FAILED` except the size and asset-contract codes, which are
// stage-independent.

fn foundation_errors() -> Vec<(&'static str, FoundationError)> {
    vec![
        ("InvalidHwpUnit", FoundationError::InvalidHwpUnit { value: 1 << 40, min: 0, max: 10 }),
        (
            "InvalidColor",
            FoundationError::InvalidColor { component: "red".into(), value: "300".into() },
        ),
        (
            "IndexOutOfBounds",
            FoundationError::IndexOutOfBounds { index: 9, max: 2, type_name: "FontIndex" },
        ),
        ("EmptyIdentifier", FoundationError::EmptyIdentifier { item: "FontId".into() }),
        (
            "InvalidField",
            FoundationError::InvalidField { field: "width".into(), reason: "negative".into() },
        ),
        (
            "ParseError",
            FoundationError::ParseError {
                type_name: "Alignment".into(),
                value: "sideways".into(),
                valid_values: "left, right".into(),
            },
        ),
    ]
}

const WARNING_MAPPING: Table = &[
    ("RegistryBridgeWarning", &[("FontFallback", "FONT_FALLBACK")]),
    (
        "DocxWarning",
        &[
            // 이것을 실패시키는 것: 표 경고 매핑 누락 또는 다른 코드로 교체.
            ("ContentLost", "DOCX_CONTENT_LOST"),
            ("TablePositionApproximated", "DOCX_TABLE_POSITION_APPROXIMATED"),
            ("TableWidthApproximated", "DOCX_TABLE_WIDTH_APPROXIMATED"),
            ("TableBorderApproximated", "DOCX_TABLE_BORDER_APPROXIMATED"),
            ("TableMergeApproximated", "DOCX_TABLE_MERGE_APPROXIMATED"),
            ("ListReferenceLost", "DOCX_LIST_REFERENCE_LOST"),
            ("ListNumberingLost", "DOCX_LIST_NUMBERING_LOST"),
            ("BulletGlyphApproximated", "DOCX_BULLET_GLYPH_APPROXIMATED"),
            ("BulletGlyphLost", "DOCX_BULLET_GLYPH_LOST"),
            ("HeadingNumberLost", "DOCX_HEADING_NUMBER_LOST"),
            ("UnsupportedAttribute", "DOCX_UNSUPPORTED_ATTRIBUTE"),
            ("UnsupportedValue", "DOCX_UNSUPPORTED_VALUE"),
            ("StyleReferenceLost", "DOCX_STYLE_REFERENCE_LOST"),
            ("FormatDefaulted", "DOCX_FORMAT_DEFAULTED"),
            ("ScriptFormatCollapsed", "DOCX_SCRIPT_FORMAT_COLLAPSED"),
            ("HiddenTextExposed", "DOCX_HIDDEN_TEXT_EXPOSED"),
            ("DocumentSettingsOmitted", "DOCX_DOCUMENT_SETTINGS_OMITTED"),
            ("StructuredWrapperFlattened", "DOCX_STRUCTURED_WRAPPER_FLATTENED"),
            ("FormattingOmitted", "DOCX_FORMATTING_OMITTED"),
            ("ContentOmitted", "DOCX_CONTENT_OMITTED"),
            ("WhitespaceApproximated", "DOCX_WHITESPACE_APPROXIMATED"),
            ("FieldInstructionOmitted", "DOCX_FIELD_INSTRUCTION_OMITTED"),
            ("FieldResultMissing", "DOCX_FIELD_RESULT_MISSING"),
            ("NestedFieldFlattened", "DOCX_NESTED_FIELD_FLATTENED"),
            ("LinkTargetOmitted", "DOCX_LINK_TARGET_OMITTED"),
            ("ContentControlFlattened", "DOCX_CONTENT_CONTROL_FLATTENED"),
            ("AlternateContentSelected", "DOCX_ALTERNATE_CONTENT_SELECTED"),
            ("OptionalPartOmitted", "DOCX_OPTIONAL_PART_OMITTED"),
            ("ParagraphSplitApproximated", "DOCX_PARAGRAPH_SPLIT_APPROXIMATED"),
            ("ColumnBreakApproximated", "DOCX_COLUMN_BREAK_APPROXIMATED"),
            ("PageLayoutApproximated", "DOCX_PAGE_LAYOUT_APPROXIMATED"),
            ("AttributeOmitted", "DOCX_ATTRIBUTE_OMITTED"),
            ("ValueApproximated", "DOCX_VALUE_APPROXIMATED"),
        ],
    ),
    (
        "EncodeWarning",
        &[
            // 이것을 실패시키는 것: 표 테두리 공간 경고의 명시적 인벤토리 매핑 제거.
            ("ParagraphEndMarkReplaced", "PARAGRAPH_END_MARK_REPLACED"),
            ("TableBorderSpaceApproximated", "TABLE_BORDER_SPACE_APPROXIMATED"),
            // 이것을 실패시키는 것: 분리 경고의 전용 코드 매핑 제거.
            ("ListNumberingSplit", "LIST_NUMBERING_SPLIT"),
            ("PreviewRemoved", "PREVIEW_REMOVED"),
            ("UnclosedFieldBoundary", "UNCLOSED_FIELD_BOUNDARY"),
            ("LayoutCacheDropped", "LAYOUT_CACHE_DROPPED"),
            ("NoteHeadSkipped", "NOTE_HEAD_SKIPPED"),
            ("TitleMarkSkipped", "TITLE_MARK_SKIPPED"),
            ("NoteRestartIgnored", "NOTE_RESTART_IGNORED"),
            ("XmlForbiddenCharsRemoved", "XML_FORBIDDEN_CHARS_REMOVED"),
            ("ContentLost", "CONTENT_LOST"),
            ("PackageIdConflict", "PACKAGE_ID_CONFLICT"),
            ("ImageReferenceUnresolved", "IMAGE_REFERENCE_UNRESOLVED"),
            ("ObjectIdConflict", "OBJECT_ID_CONFLICT"),
        ],
    ),
    (
        "DecodeWarning",
        &[
            ("InactiveHeaderReference", "INACTIVE_HEADER_REFERENCE"),
            ("ParagraphMeasureNormalized", "PARAGRAPH_MEASURE_NORMALIZED"),
            ("UnclosedFieldBoundary", "UNCLOSED_FIELD_BOUNDARY"),
            ("InvalidFieldBoundary", "INVALID_FIELD_BOUNDARY"),
            ("UnknownEnumValue", "UNKNOWN_ENUM_VALUE"),
            ("LayoutCacheDropped", "LAYOUT_CACHE_DROPPED"),
            ("ContentLost", "CONTENT_LOST"),
            ("BeginNumRepaired", "BEGIN_NUM_REPAIRED"),
            ("ImageReferenceUnresolved", "IMAGE_REFERENCE_UNRESOLVED"),
            ("PlacementNotCarried", "PLACEMENT_NOT_CARRIED"),
        ],
    ),
    ("StructuralWarning", &[("IndexMarkRemoved", "INDEX_MARK_REMOVED")]),
    (
        "SectionWorkflowWarning",
        &[("PreservationMetadataUnavailable", "PRESERVATION_METADATA_UNAVAILABLE")],
    ),
    (
        "MdWarning",
        &[
            ("RepresentationLost", "REPRESENTATION_LOST"),
            ("PlacementIncompatible", "PLACEMENT_INCOMPATIBLE"),
            ("HeadingListConflict", "HEADING_LIST_CONFLICT"),
            ("ParagraphMeasureLost", "PARAGRAPH_MEASURE_LOST"),
            ("MergedCellsFlattened", "TABLE_MERGE_FLATTENED"),
            ("ImageEmbedSkipped", "IMAGE_EMBED_SKIPPED"),
            ("ContainerTooDeep", "CONTAINER_TOO_DEEP"),
            ("EquationAsText", "EQUATION_AS_TEXT"),
            ("MarkupWrittenAsText", "MARKUP_WRITTEN_AS_TEXT"),
            ("ContentLost", "CONTENT_LOST"),
            ("ListSemanticsLost", "LIST_SEMANTICS_LOST"),
            ("ListDefinitionMissing", "LIST_DEFINITION_MISSING"),
            ("ListLevelClamped", "LIST_LEVEL_CLAMPED"),
            ("NumberingPresentationLost", "NUMBERING_PRESENTATION_LOST"),
            ("ListStartNormalized", "LIST_START_NORMALIZED"),
        ],
    ),
    (
        "AssetOutcome",
        &[("Embedded", "ASSET_EMBEDDED"), ("Dropped", "ASSET_DROPPED"), ("Remote", "ASSET_REMOTE")],
    ),
];

// ── samples: one constructed value per variant ──────────────────

fn path() -> ParagraphPath {
    ParagraphPath(vec![PathSeg::Section(0)])
}

/// One semantic-loss encode warning, for the fail-closed error samples.
fn semantic_loss() -> EncodeWarning {
    EncodeWarning::NoteHeadSkipped { path: path(), reason: "titleMark first run".into() }
}

fn io_error() -> std::io::Error {
    std::io::Error::other("sample")
}

fn hwpx_errors() -> Vec<(&'static str, HwpxError)> {
    vec![
        (
            "LegacyJsonTabs",
            HwpxError::LegacyJsonTabs {
                count: 1,
                paths: "$.styles.tabs[0].stops[0].position".into(),
            },
        ),
        ("Zip", HwpxError::Zip("bad central directory".into())),
        ("InvalidMimetype", HwpxError::InvalidMimetype { actual: "text/plain".into() }),
        ("MissingFile", HwpxError::MissingFile { path: "Contents/header.xml".into() }),
        ("XmlParse", HwpxError::XmlParse { file: "section0.xml".into(), detail: "eof".into() }),
        (
            "InvalidAttribute",
            HwpxError::InvalidAttribute {
                element: "hp:p".into(),
                attribute: "paraPrIDRef".into(),
                value: "x".into(),
            },
        ),
        ("IndexOutOfBounds", HwpxError::IndexOutOfBounds { kind: "charPrIDRef", index: 9, max: 2 }),
        ("InvalidStructure", HwpxError::InvalidStructure { detail: "no sections".into() }),
        (
            "LayoutCacheDropped",
            HwpxError::LayoutCacheDropped { path: "§0/p3".into(), reason: "ledger".into() },
        ),
        ("Io", HwpxError::Io(io_error())),
        ("Core", HwpxError::Core(CoreError::Validation(ValidationError::EmptyDocument))),
        (
            "Foundation",
            HwpxError::Foundation(FoundationError::EmptyIdentifier { item: "FontId".into() }),
        ),
        ("XmlSerialize", HwpxError::XmlSerialize { detail: "writer".into() }),
    ]
}

fn core_errors() -> Vec<(&'static str, CoreError)> {
    vec![
        ("MeasureUnitMismatch", CoreError::MeasureUnitMismatch),
        ("MeasureOverflow", CoreError::MeasureOverflow),
        ("MeasureOffGrid", CoreError::MeasureOffGrid),
        ("Validation", CoreError::Validation(ValidationError::EmptyDocument)),
        (
            "Foundation",
            CoreError::Foundation(FoundationError::EmptyIdentifier { item: "x".into() }),
        ),
        (
            "InvalidStructure",
            CoreError::InvalidStructure { context: "section 0".into(), reason: "empty".into() },
        ),
    ]
}

fn fill_errors() -> Vec<(&'static str, FillError)> {
    vec![
        ("EmptyValue", FillError::EmptyValue { name: "제목".into() }),
        ("UnknownField", FillError::UnknownField { name: "x".into(), available: vec![] }),
        ("DuplicateFieldName", FillError::DuplicateFieldName { name: "x".into(), count: 2 }),
        ("UnfillableField", FillError::UnfillableField { name: "x".into(), section: 0 }),
        ("Workflow", FillError::Workflow(HwpxError::Zip("z".into()))),
        ("Codec", FillError::Codec(codec_failure(CodecStage::Decode))),
        ("Patch", FillError::Patch(PatchError::Rejected(HwpxError::Zip("z".into())))),
        ("Invariant", FillError::Invariant { detail: "inventory changed".into() }),
    ]
}

fn codec_failure(stage: CodecStage) -> CodecFailure {
    CodecFailure { stage, code: HwpxErrorCode::Zip, detail: "z".into() }
}

fn patch_errors() -> Vec<(&'static str, PatchError)> {
    vec![
        ("Codec", PatchError::Codec(codec_failure(CodecStage::Decode))),
        ("Rejected", PatchError::Rejected(HwpxError::Zip("z".into()))),
        ("SectionOutOfRange", PatchError::SectionOutOfRange { requested: 2, sections: 1 }),
        ("ProtectedFieldRange", PatchError::ProtectedFieldRange { detail: "range".into() }),
        (
            "SemanticLoss",
            PatchError::SemanticLoss { warnings: vec![semantic_loss()], others: vec![] },
        ),
        ("Invariant", PatchError::Invariant { detail: "source map".into() }),
    ]
}

fn cell_edit_errors() -> Vec<(&'static str, CellEditError)> {
    let at = GridCoord::new(0, 0);
    vec![
        ("TableNotFound", CellEditError::TableNotFound { table: 3, tables: 1 }),
        ("TableGridInvalid", CellEditError::TableGridInvalid { table: 0, reason: "span".into() }),
        (
            "CellNotFound",
            CellEditError::CellNotFound { table: 0, detail: "no".into(), candidates: vec![] },
        ),
        (
            "LabelAmbiguous",
            CellEditError::LabelAmbiguous { table: 0, label: "성명".into(), count: 2 },
        ),
        ("NonTextContent", CellEditError::NonTextContent { table: 0, anchor: at }),
        ("TargetDuplicate", CellEditError::TargetDuplicate { table: 0, anchor: at }),
        ("TargetConflict", CellEditError::TargetConflict { outer_table: 0, inner_table: 1 }),
        (
            "Codec",
            CellEditError::Codec(hwpforge_smithy_hwpx::CodecFailure {
                stage: hwpforge_smithy_hwpx::CodecStage::Encode,
                code: hwpforge_smithy_hwpx::HwpxErrorCode::Zip,
                detail: "encode".into(),
            }),
        ),
        ("Invariant", CellEditError::Invariant { detail: "source map".into() }),
        ("NestingTooDeep", CellEditError::NestingTooDeep { section: 1, reason: "depth".into() }),
        (
            "NotRoundTripSafe",
            CellEditError::NotRoundTripSafe { component: "core".into(), diff_path: "/a".into() },
        ),
        ("UncarriedZipEntries", CellEditError::UncarriedZipEntries { entries: vec!["x".into()] }),
        (
            "SemanticLoss",
            CellEditError::SemanticLoss { warnings: vec![semantic_loss()], others: vec![] },
        ),
    ]
}

fn read_errors() -> Vec<(&'static str, ReadError)> {
    vec![
        ("Codec", ReadError::Codec(HwpxError::Zip("z".into()))),
        ("SectionOutOfRange", ReadError::SectionOutOfRange { requested: 2, available: 1 }),
        (
            "ParaRangeInvalid",
            ReadError::ParaRangeInvalid { section: 0, from: 5, to: 9, available: 2 },
        ),
        ("TableOutOfRange", ReadError::TableOutOfRange { requested: 3, available: 1 }),
        ("TableUnaddressable", ReadError::TableUnaddressable { ordinal: 0, reason: "span".into() }),
        ("FieldNotFound", ReadError::FieldNotFound { name: "x".into(), available: vec![] }),
    ]
}

fn structural_errors() -> Vec<(&'static str, StructuralEditError)> {
    vec![
        (
            "PreservingDeleteRefused",
            StructuralEditError::PreservingDeleteRefused {
                admission: Box::new(StructuralEditError::NotRoundTripSafe {
                    component: "core".into(),
                    diff_path: "/a".into(),
                }),
                reason: "unproven source".into(),
            },
        ),
        (
            "PreservingInsertRefused",
            StructuralEditError::PreservingInsertRefused {
                admission: Box::new(StructuralEditError::NotRoundTripSafe {
                    component: "core".into(),
                    diff_path: "/a".into(),
                }),
                reason: "unproven source".into(),
            },
        ),
        (
            "Codec",
            StructuralEditError::Codec(hwpforge_smithy_hwpx::CodecFailure {
                stage: hwpforge_smithy_hwpx::CodecStage::Encode,
                code: hwpforge_smithy_hwpx::HwpxErrorCode::Zip,
                detail: "encode".into(),
            }),
        ),
        ("Invariant", StructuralEditError::Invariant { detail: "source map".into() }),
        (
            "ProtectedFieldRange",
            StructuralEditError::ProtectedFieldRange {
                section: 0,
                index: 1,
                detail: "field".into(),
            },
        ),
        (
            "NotRoundTripSafe",
            StructuralEditError::NotRoundTripSafe {
                component: "core".into(),
                diff_path: "/a".into(),
            },
        ),
        (
            "UncarriedZipEntries",
            StructuralEditError::UncarriedZipEntries { entries: vec!["x".into()] },
        ),
        ("SectionOutOfRange", StructuralEditError::SectionOutOfRange { section: 2, available: 1 }),
        (
            "ParagraphOutOfRange",
            StructuralEditError::ParagraphOutOfRange { section: 0, index: 9, available: 2 },
        ),
        ("DuplicateTarget", StructuralEditError::DuplicateTarget { section: 0, index: 1 }),
        ("ReferenceStranded", StructuralEditError::ReferenceStranded { section: 0, index: 1 }),
        ("HardBreakLoss", StructuralEditError::HardBreakLoss { section: 0, index: 1 }),
        ("EmptySection", StructuralEditError::EmptySection { section: 0 }),
        (
            "SectionPropertiesParagraph",
            StructuralEditError::SectionPropertiesParagraph { section: 0, index: 0 },
        ),
        (
            "SpanCountMismatch",
            StructuralEditError::SpanCountMismatch { section: 0, decoded: 3, wire: 4 },
        ),
        ("DeltaMismatch", StructuralEditError::DeltaMismatch { detail: "text".into() }),
        ("MultiParagraphText", StructuralEditError::MultiParagraphText),
        (
            "InsertBeforeSectionProperties",
            StructuralEditError::InsertBeforeSectionProperties { section: 0, index: 0 },
        ),
    ]
}

fn grid_addr_errors() -> Vec<(&'static str, GridAddrError)> {
    vec![
        ("ShapeMismatch", GridAddrError::ShapeMismatch { path: "/a".into() }),
        ("AddrMalformed", GridAddrError::AddrMalformed { path: "/a".into() }),
        (
            "AddrMismatch",
            GridAddrError::AddrMismatch {
                path: "/a".into(),
                supplied: GridCoord::new(0, 0),
                expected: GridCoord::new(1, 0),
            },
        ),
        (
            "AddrOnUnaddressableTable",
            GridAddrError::AddrOnUnaddressableTable { path: "/a".into(), reason: "span".into() },
        ),
    ]
}

fn section_workflow_errors() -> Vec<(&'static str, SectionWorkflowError)> {
    vec![
        ("Decode", SectionWorkflowError::Decode { detail: "zip".into() }),
        (
            "SectionOutOfRange",
            SectionWorkflowError::SectionOutOfRange { requested: 2, sections: 1 },
        ),
        (
            "SectionIndexMismatch",
            SectionWorkflowError::SectionIndexMismatch { requested: 0, actual: 1 },
        ),
        (
            "PreservingPatch",
            SectionWorkflowError::PreservingPatch(PatchError::Rejected(HwpxError::Zip("z".into()))),
        ),
    ]
}

fn stamper_errors() -> Vec<(&'static str, StamperError)> {
    vec![
        (
            "PreservingStampRefused",
            StamperError::PreservingStampRefused {
                admission: Box::new(StamperError::UncarriedZipEntries {
                    entries: vec!["extra".into()],
                }),
                reason: "document: unsupported source".into(),
            },
        ),
        (
            "Codec",
            StamperError::Codec(hwpforge_smithy_hwpx::CodecFailure {
                stage: hwpforge_smithy_hwpx::CodecStage::Encode,
                code: hwpforge_smithy_hwpx::HwpxErrorCode::Zip,
                detail: "encode".into(),
            }),
        ),
        ("Invariant", StamperError::Invariant { detail: "source map".into() }),
        (
            "NotRoundTripSafe",
            StamperError::NotRoundTripSafe { component: "core".into(), diff_path: "/a".into() },
        ),
        ("UncarriedZipEntries", StamperError::UncarriedZipEntries { entries: vec!["x".into()] }),
        ("Stamp", StamperError::Stamp(StampError::EmptyName)),
        ("ManifestInvariant", StamperError::ManifestInvariant { detail: "count".into() }),
        (
            "SourceHashMismatch",
            StamperError::SourceHashMismatch { expected: "a".into(), actual: "b".into() },
        ),
        ("CellStamp", StamperError::CellStamp(CellStampError::EmptyName)),
        (
            "DeltaMismatch",
            StamperError::DeltaMismatch { stage: "post".into(), detail: "text".into() },
        ),
        (
            "SemanticLoss",
            StamperError::SemanticLoss { warnings: vec![semantic_loss()], others: vec![] },
        ),
    ]
}

fn stamp_errors() -> Vec<(&'static str, StampError)> {
    let span: Range<usize> = 0..3;
    vec![
        (
            "UnknownSpec",
            StampError::UnknownSpec { section: 0, path: "/a".into(), span: span.clone() },
        ),
        (
            "MarkerMismatch",
            StampError::MarkerMismatch {
                path: "/a".into(),
                expected: "(  )".into(),
                found: "( )".into(),
            },
        ),
        ("DuplicateSpec", StampError::DuplicateSpec { path: "/a".into(), span: span.clone() }),
        ("DuplicateName", StampError::DuplicateName { name: "성명".into() }),
        ("NameCollision", StampError::NameCollision { name: "성명".into() }),
        (
            "UncoveredCandidate",
            StampError::UncoveredCandidate {
                section: 0,
                path: "/a".into(),
                span,
                marker: "(  )".into(),
            },
        ),
        ("EmptyName", StampError::EmptyName),
    ]
}

fn cell_stamp_errors() -> Vec<(&'static str, CellStampError)> {
    let at = GridCoord::new(1, 2);
    vec![
        ("TableNotFound", CellStampError::TableNotFound { table: 9 }),
        ("TableGridInvalid", CellStampError::TableGridInvalid { table: 0, detail: "span".into() }),
        ("NotAnAnchor", CellStampError::NotAnAnchor { table: 0, requested: at, anchor: Some(at) }),
        ("TargetNotStampable", CellStampError::TargetNotStampable { table: 0, at }),
        (
            "LabelDrift",
            CellStampError::LabelDrift {
                table: 0,
                at,
                claimed: "성명".into(),
                found: Some("이름".into()),
            },
        ),
        ("UnknownCandidate", CellStampError::UnknownCandidate { table: 0, at }),
        ("DuplicateTarget", CellStampError::DuplicateTarget { table: 0, at }),
        ("EmptyName", CellStampError::EmptyName),
        ("BlankHint", CellStampError::BlankHint { name: "성명".into() }),
        ("DuplicateName", CellStampError::DuplicateName { name: "성명".into() }),
        ("NameCollision", CellStampError::NameCollision { name: "성명".into() }),
        ("UncoveredCandidate", CellStampError::UncoveredCandidate { table: 0, at }),
    ]
}

fn stamp_map_errors() -> Vec<(&'static str, StampMapError)> {
    vec![
        ("Parse", StampMapError::Parse("unknown field".into())),
        ("UnsupportedShape", StampMapError::UnsupportedShape),
        ("UnsupportedVersion", StampMapError::UnsupportedVersion(99)),
        ("InvalidSourceHash", StampMapError::InvalidSourceHash("zz".into())),
        ("BlankHint", StampMapError::BlankHint { name: "성명".into() }),
    ]
}

fn md_errors() -> Vec<(&'static str, MdError)> {
    let occurrence = RunLocator::new(0, 0);
    vec![
        ("InvalidFrontmatter", MdError::InvalidFrontmatter { detail: "yaml".into() }),
        ("FrontmatterUnclosed", MdError::FrontmatterUnclosed),
        ("TemplateResolution", MdError::TemplateResolution { detail: "missing".into() }),
        ("UnsupportedStructure", MdError::UnsupportedStructure { detail: "nested".into() }),
        ("OrphanNoteDefinition", MdError::OrphanNoteDefinition { label: "1".into() }),
        ("DuplicateNoteDefinition", MdError::DuplicateNoteDefinition { label: "1".into() }),
        ("EmptyNoteDefinition", MdError::EmptyNoteDefinition { label: "1".into() }),
        ("NestedNoteReference", MdError::NestedNoteReference { label: "1".into() }),
        ("NoteExpansionBudgetExceeded", MdError::NoteExpansionBudgetExceeded { budget: 64 }),
        ("LosslessParse", MdError::LosslessParse { detail: "html".into() }),
        (
            "LosslessMissingAttribute",
            MdError::LosslessMissingAttribute { element: "td", attribute: "colspan" },
        ),
        (
            "LosslessInvalidAttribute",
            MdError::LosslessInvalidAttribute {
                element: "td",
                attribute: "colspan",
                value: "x".into(),
            },
        ),
        ("FileTooLarge", MdError::FileTooLarge { size: 1, limit: 0 }),
        ("AssetPlanMismatch", MdError::AssetPlanMismatch { occurrence, detail: "extra".into() }),
        (
            "AssetIdentityConflict",
            MdError::AssetIdentityConflict { occurrence, identity: "a.png".into() },
        ),
        ("Io", MdError::Io(io_error())),
        ("Core", MdError::Core(CoreError::Validation(ValidationError::EmptyDocument))),
        (
            "Blueprint",
            MdError::Blueprint(hwpforge::blueprint::error::BlueprintError::TemplateNotFound {
                name: "x".into(),
            }),
        ),
        ("Foundation", MdError::Foundation(FoundationError::EmptyIdentifier { item: "x".into() })),
    ]
}

fn wrapped_errors() -> BTreeMap<&'static str, Vec<(&'static str, OpsError)>> {
    let mut all: BTreeMap<&'static str, Vec<(&'static str, OpsError)>> = BTreeMap::new();
    #[cfg(feature = "ops-docx")]
    all.insert("DocxError", docx_diagnostics::errors());
    all.insert(
        "HwpxError",
        hwpx_errors().into_iter().map(|(n, e)| (n, OpsError::decode(e))).collect(),
    );
    all.insert("CoreError", core_errors().into_iter().map(|(n, e)| (n, e.into())).collect());
    all.insert(
        "FoundationError",
        foundation_errors().into_iter().map(|(n, e)| (n, e.into())).collect(),
    );
    all.insert("FillError", fill_errors().into_iter().map(|(n, e)| (n, e.into())).collect());
    all.insert(
        "CellEditError",
        cell_edit_errors().into_iter().map(|(n, e)| (n, e.into())).collect(),
    );
    all.insert("ReadError", read_errors().into_iter().map(|(n, e)| (n, e.into())).collect());
    all.insert(
        "StructuralEditError",
        structural_errors().into_iter().map(|(n, e)| (n, e.into())).collect(),
    );
    all.insert(
        "GridAddrError",
        grid_addr_errors().into_iter().map(|(n, e)| (n, e.into())).collect(),
    );
    all.insert(
        "SectionWorkflowError",
        section_workflow_errors().into_iter().map(|(n, e)| (n, e.into())).collect(),
    );
    all.insert(
        "PatchError",
        patch_errors()
            .into_iter()
            .map(|(n, e)| (n, OpsError::SectionWorkflow(SectionWorkflowError::PreservingPatch(e))))
            .collect(),
    );
    all.insert("StamperError", stamper_errors().into_iter().map(|(n, e)| (n, e.into())).collect());
    all.insert(
        "StampError",
        stamp_errors()
            .into_iter()
            .map(|(n, e)| (n, OpsError::Stamper(StamperError::Stamp(e))))
            .collect(),
    );
    all.insert(
        "CellStampError",
        cell_stamp_errors()
            .into_iter()
            .map(|(n, e)| (n, OpsError::Stamper(StamperError::CellStamp(e))))
            .collect(),
    );
    all.insert(
        "StampMapError",
        stamp_map_errors().into_iter().map(|(n, e)| (n, e.into())).collect(),
    );
    all.insert(
        "MdError",
        md_errors().into_iter().map(|(n, e)| (n, OpsError::md_decode(e))).collect(),
    );
    all
}

fn wrapped_warnings() -> BTreeMap<&'static str, Vec<(&'static str, OpsWarning)>> {
    let mut all: BTreeMap<&'static str, Vec<(&'static str, OpsWarning)>> = BTreeMap::new();
    #[cfg(feature = "ops-docx")]
    all.insert("DocxWarning", docx_diagnostics::warnings());
    all.insert(
        "RegistryBridgeWarning",
        vec![(
            "FontFallback",
            OpsWarning::Projection(hwpforge::hwpx::RegistryBridgeWarning::FontFallback {
                requested_font: "Absent".into(),
                slot: "font",
                char_shape: 0,
                count: 1,
            }),
        )],
    );
    all.insert(
        "EncodeWarning",
        vec![
            // 이것을 실패시키는 것: 표 테두리 공간 경고 표본 제거.
            (
                "ParagraphEndMarkReplaced",
                OpsWarning::Encode(EncodeWarning::ParagraphEndMarkReplaced {
                    path: path(),
                    count: 1,
                }),
            ),
            (
                "TableBorderSpaceApproximated",
                OpsWarning::Encode(EncodeWarning::TableBorderSpaceApproximated {
                    path: ParagraphPath(vec![
                        PathSeg::Section(0),
                        PathSeg::BodyParagraph(0),
                        PathSeg::Run(0),
                    ]),
                    reason: "negative_right_margin",
                    count: 2,
                }),
            ),
            // 이것을 실패시키는 것: 분리 경고 표본 제거.
            (
                "ListNumberingSplit",
                OpsWarning::Encode(EncodeWarning::ListNumberingSplit {
                    kind: hwpforge_foundation::HeadingType::Number,
                    definition_id: 1,
                    additional_definitions: 1,
                }),
            ),
            (
                "PreviewRemoved",
                OpsWarning::Encode(EncodeWarning::PreviewRemoved {
                    parts: vec!["Preview/PrvText.txt".into()],
                }),
            ),
            (
                "UnclosedFieldBoundary",
                OpsWarning::Encode(EncodeWarning::UnclosedFieldBoundary {
                    part: "Contents/section0.xml".into(),
                    reason: "source open".into(),
                }),
            ),
            (
                "LayoutCacheDropped",
                OpsWarning::Encode(EncodeWarning::LayoutCacheDropped {
                    path: path(),
                    reason: "ledger".into(),
                }),
            ),
            (
                "NoteHeadSkipped",
                OpsWarning::Encode(EncodeWarning::NoteHeadSkipped {
                    path: path(),
                    reason: "titleMark".into(),
                }),
            ),
            (
                "TitleMarkSkipped",
                OpsWarning::Encode(EncodeWarning::TitleMarkSkipped {
                    path: path(),
                    reason: "placeholder".into(),
                }),
            ),
            (
                "NoteRestartIgnored",
                OpsWarning::Encode(EncodeWarning::NoteRestartIgnored {
                    path: path(),
                    reason: "ON_SECTION".into(),
                }),
            ),
            // 이것을 실패시키는 것: `encode_warning_code` 의 `XmlForbiddenCharsRemoved` 갈래를 빼는 것 (`OTHER`).
            (
                "XmlForbiddenCharsRemoved",
                OpsWarning::Encode(EncodeWarning::XmlForbiddenCharsRemoved {
                    part: "Contents/header.xml".into(),
                    location: "hh:style@engName".into(),
                    count: 1,
                }),
            ),
            // 이것을 실패시키는 것: `encode_warning_code` 의 위임 갈래를 `UNCLASSIFIED` 로
            // 되돌리는 것 (`OTHER`).
            (
                "ContentLost",
                OpsWarning::Encode(EncodeWarning::ContentLost {
                    part: "Contents/section0.xml".into(),
                    path: path(),
                    kind: "shape_emission".into(),
                    reason: "stored transform is off by 35.08 HWPUNIT".into(),
                }),
            ),
            (
                // 이것을 실패시키는 것: `encode_warning_code` 의 위임 갈래를
                // `UNCLASSIFIED` 로 되돌리는 것 (`OTHER`).
                "PackageIdConflict",
                OpsWarning::Encode(EncodeWarning::PackageIdConflict {
                    id: "header".into(),
                    hrefs: vec!["Contents/header.xml".into(), "BinData/header.png".into()],
                }),
            ),
            (
                // 이것을 실패시키는 것: `encode_warning_code` 의 위임 갈래를
                // `UNCLASSIFIED` 로 되돌리는 것 (`OTHER`).
                "ImageReferenceUnresolved",
                OpsWarning::Encode(EncodeWarning::ImageReferenceUnresolved {
                    part: "Contents/header.xml".into(),
                    location: "hc:img@binaryItemIDRef".into(),
                    reference: "image1".into(),
                }),
            ),
            (
                "ObjectIdConflict",
                OpsWarning::Encode(EncodeWarning::ObjectIdConflict {
                    id: 7,
                    kinds: vec!["table".into(), "picture".into()],
                }),
            ),
        ],
    );
    all.insert(
        "SectionWorkflowWarning",
        vec![(
            "PreservationMetadataUnavailable",
            OpsWarning::SectionWorkflow(SectionWorkflowWarning::PreservationMetadataUnavailable {
                detail: "no linesegarray".into(),
            }),
        )],
    );
    all.insert(
        "StructuralWarning",
        vec![(
            "IndexMarkRemoved",
            OpsWarning::Structural(StructuralWarning::IndexMarkRemoved {
                section: 0,
                index: 3,
                count: 2,
            }),
        )],
    );
    all.insert(
        "DecodeWarning",
        vec![
            (
                "InactiveHeaderReference",
                OpsWarning::Decode(DecodeWarning::InactiveHeaderReference {
                    part: "Contents/header.xml".into(),
                    kind: "memoPr".into(),
                    reason: "unused definition".into(),
                }),
            ),
            (
                "ParagraphMeasureNormalized",
                OpsWarning::Decode(DecodeWarning::ParagraphMeasureNormalized {
                    definition: "paraPr",
                    id: 7,
                    field: "left".into(),
                    reason: "case differs from default".into(),
                }),
            ),
            (
                "UnclosedFieldBoundary",
                OpsWarning::Decode(DecodeWarning::UnclosedFieldBoundary {
                    part: "Contents/section0.xml".into(),
                    reason: "unpaired source start".into(),
                }),
            ),
            (
                "InvalidFieldBoundary",
                OpsWarning::Decode(DecodeWarning::InvalidFieldBoundary {
                    part: "Contents/section0.xml".into(),
                    reason: "unpaired end".into(),
                }),
            ),
            (
                "UnknownEnumValue",
                OpsWarning::Decode(DecodeWarning::UnknownEnumValue {
                    attribute: "hp:header@applyPageType",
                    raw: "WEIRD".into(),
                    fallback: "BOTH",
                }),
            ),
            (
                "LayoutCacheDropped",
                OpsWarning::Decode(DecodeWarning::LayoutCacheDropped {
                    path: path(),
                    reason: "textpos".into(),
                }),
            ),
            (
                // 이것을 실패시키는 것: `decode_warning_code` 의 위임 갈래를
                // `UNCLASSIFIED` 로 되돌리는 것 (`OTHER`).
                "ContentLost",
                OpsWarning::Decode(DecodeWarning::ContentLost {
                    part: "Contents/section0.xml".into(),
                    path: path(),
                    kind: "pic".into(),
                    reason: "unsupported group child".into(),
                }),
            ),
            (
                // 이것을 실패시키는 것: `decode_warning_code` 의 위임 갈래를
                // `UNCLASSIFIED` 로 되돌리는 것 (`OTHER`).
                "BeginNumRepaired",
                OpsWarning::Decode(DecodeWarning::BeginNumRepaired { axes: vec!["page"] }),
            ),
            (
                "ImageReferenceUnresolved",
                OpsWarning::Decode(DecodeWarning::ImageReferenceUnresolved {
                    part: "Contents/section0.xml".into(),
                    location: "hc:img@binaryItemIDRef".into(),
                    reference: "image2".into(),
                }),
            ),
            (
                "PlacementNotCarried",
                OpsWarning::Decode(DecodeWarning::PlacementNotCarried {
                    part: "Contents/section0.xml".into(),
                    path: path(),
                    element: "chart",
                    reason: "sample".into(),
                }),
            ),
        ],
    );
    all.insert(
        "MdWarning",
        vec![
            // 이것을 실패시키는 것: 각 경고의 코드 매핑을 OTHER로 바꾸기.
            (
                "RepresentationLost",
                OpsWarning::Md(MdWarning::RepresentationLost {
                    kind: "hyperlink",
                    reason: "url_not_allowed",
                    paths: vec![],
                    range: Some(0..7),
                }),
            ),
            (
                "PlacementIncompatible",
                OpsWarning::Md(MdWarning::PlacementIncompatible {
                    construct: "nested_note",
                    path: None,
                    range: Some(4..8),
                }),
            ),
            (
                "HeadingListConflict",
                OpsWarning::Md(MdWarning::HeadingListConflict {
                    level: 3,
                    style_name: "heading".into(),
                }),
            ),
            (
                "ParagraphMeasureLost",
                OpsWarning::Md(MdWarning::ParagraphMeasureLost {
                    definition: 0,
                    field: "indent".into(),
                    measure: hwpforge::core::ParagraphMeasure::from_hwp_unit(
                        hwpforge::foundation::HwpUnit::ZERO,
                    ),
                }),
            ),
            (
                "MergedCellsFlattened",
                OpsWarning::Md(MdWarning::MergedCellsFlattened { merged_cells: 2 }),
            ),
            (
                "ImageEmbedSkipped",
                OpsWarning::Md(MdWarning::ImageEmbedSkipped {
                    src: "a.png".into(),
                    reason: ImageEmbedSkipReason::MissingFile,
                }),
            ),
            (
                "ContainerTooDeep",
                OpsWarning::Md(MdWarning::ContainerTooDeep {
                    container: "table",
                    limit: 8,
                    section: 0,
                    paragraph: 1,
                }),
            ),
            (
                "EquationAsText",
                OpsWarning::Md(MdWarning::EquationAsText { section: 0, paragraph: 0 }),
            ),
            (
                "MarkupWrittenAsText",
                OpsWarning::Md(MdWarning::MarkupWrittenAsText { section: 0, paragraph: 0 }),
            ),
            ("ContentLost", OpsWarning::Md(MdWarning::ContentLost { kind: "chart" })),
            (
                "ListSemanticsLost",
                OpsWarning::Md(MdWarning::ListSemanticsLost {
                    section: 0,
                    path: "paragraphs[0].runs[0].table.rows[0].cells[0].paragraphs[1]".into(),
                    list: hwpforge::core::ParagraphListRef::Number {
                        numbering_id: hwpforge::foundation::NumberingIndex::new(0),
                        level: 1,
                    },
                    reason: "container_projection",
                }),
            ),
            (
                "ListDefinitionMissing",
                OpsWarning::Md(MdWarning::ListDefinitionMissing {
                    kind: hwpforge::core::ListItemKind::Number,
                    checkable: false,
                }),
            ),
            (
                "ListLevelClamped",
                OpsWarning::Md(MdWarning::ListLevelClamped { requested: 10, supported: 9 }),
            ),
            (
                "NumberingPresentationLost",
                OpsWarning::Md(MdWarning::NumberingPresentationLost {
                    numbering_id: hwpforge::foundation::NumberingIndex::new(2),
                }),
            ),
            (
                "ListStartNormalized",
                OpsWarning::Md(MdWarning::ListStartNormalized { requested: 3, used: 1 }),
            ),
        ],
    );
    all.insert(
        "AssetOutcome",
        vec![
            (
                "Embedded",
                OpsWarning::Asset(AssetOutcome::Embedded {
                    occurrence: RunLocator::new(0, 0),
                    key: "image1.png".into(),
                    format: ImageFormat::Png,
                }),
            ),
            (
                "Dropped",
                OpsWarning::Asset(AssetOutcome::Dropped {
                    occurrence: RunLocator::new(0, 1),
                    reason: ImageEmbedSkipReason::PathEscapes,
                }),
            ),
            (
                "Remote",
                OpsWarning::Asset(AssetOutcome::Remote { occurrence: RunLocator::new(1, 0) }),
            ),
        ],
    );
    all
}

// ── the tests ───────────────────────────────────────────────────

#[test]
fn inventory_matches_the_tracked_file() {
    // 이것을 실패시키는 것: snapshot에서 DocxWarning::FormatDefaulted 항목을 빼기.
    // 이것을 실패시키는 것: 오류 목록에서 PreservingStampRefused 삭제.
    // 이것을 실패시키는 것: 추적 snapshot에서 PreviewRemoved variant 삭제.
    let regenerated = error_inventory::collect();
    let rendered = serde_json::to_string_pretty(&regenerated).expect("serialise") + "\n";

    if std::env::var_os("UPDATE_INVENTORY").is_some() {
        std::fs::write(TRACKED, &rendered).expect("write inventory");
        return;
    }

    let tracked = std::fs::read_to_string(TRACKED).expect("tracked inventory missing");
    if tracked != rendered {
        let stored: error_inventory::Inventory =
            serde_json::from_str(&tracked).expect("tracked inventory does not parse");
        let mut diff = Vec::new();
        for fresh in &regenerated.enums {
            match stored.enums.iter().find(|e| e.name == fresh.name) {
                None => diff.push(format!("+ enum {}", fresh.name)),
                Some(old) if old != fresh => diff.push(format!(
                    "~ enum {}: {:?} -> {:?}",
                    fresh.name,
                    old.variants.iter().map(|v| &v.name).collect::<Vec<_>>(),
                    fresh.variants.iter().map(|v| &v.name).collect::<Vec<_>>()
                )),
                Some(_) => {}
            }
        }
        for old in &stored.enums {
            if !regenerated.enums.iter().any(|e| e.name == old.name) {
                diff.push(format!("- enum {}", old.name));
            }
        }
        panic!(
            "upstream error/warning inventory changed:\n{}\n\
             classify the new variants in `hwpforge::ops`, then rerun with \
             UPDATE_INVENTORY=1 to rewrite tests/data/ops_error_inventory.json",
            if diff.is_empty() { "(formatting only)".to_owned() } else { diff.join("\n") }
        );
    }
}

#[test]
fn every_wrapped_payload_type_has_a_manifest_record() {
    // The payload types are read from `OpsError`/`OpsWarning` themselves (not
    // from a hand-kept list), so adding an arm without extending the audit
    // scope — or without a mapping table — fails here instead of going unseen.
    let manifest_wrapped: BTreeSet<&str> =
        error_inventory::MANIFEST.iter().flat_map(|e| e.wrapped.iter().copied()).collect();
    let table_names: BTreeSet<&str> =
        ERROR_MAPPING.iter().chain(WARNING_MAPPING.iter()).map(|(name, _)| *name).collect();
    // Not audited as enums: `serde_json::Error` is external and classified by
    // stage; `GridAddrWarning` is a struct.
    let not_enums: BTreeSet<&str> = ["Error", "GridAddrWarning"].into_iter().collect();
    // Reached through another wrapped enum rather than as a direct payload.
    let nested: BTreeSet<&str> =
        ["StampError", "CellStampError", "PatchError"].into_iter().collect();

    let derived = error_inventory::wrapped_payloads_of_ops();
    let derived: BTreeSet<&str> =
        derived.iter().map(String::as_str).filter(|n| !not_enums.contains(n)).collect();

    let not_in_manifest: Vec<&str> = derived.difference(&manifest_wrapped).copied().collect();
    assert!(
        not_in_manifest.is_empty(),
        "wrapped by ops but absent from MANIFEST.wrapped: {not_in_manifest:?}"
    );
    let not_in_tables: Vec<&str> = derived.difference(&table_names).copied().collect();
    assert!(
        not_in_tables.is_empty(),
        "wrapped by ops but without a mapping table: {not_in_tables:?}"
    );
    let stale: Vec<&str> = table_names
        .iter()
        .copied()
        .filter(|n| !derived.contains(n) && !nested.contains(n))
        .collect();
    assert!(stale.is_empty(), "mapping table for a type ops no longer wraps: {stale:?}");
    for n in &nested {
        assert!(
            manifest_wrapped.contains(n) && table_names.contains(n),
            "nested {n} must stay audited"
        );
    }
}

#[test]
fn manifest_files_hold_no_unnamed_diagnostic_enum() {
    // 이것을 실패시키는 것: RegistryBridgeWarning의 wrapped 분류를 manifest에서 빼기.
    let inventory = error_inventory::collect();

    assert!(
        inventory.unlisted_public_error_or_warning_enums.is_empty(),
        "public *Error/*Warning enums outside the manifest: {:?} — add them to \
         MANIFEST (wrapped, or not_wrapped with a reason)",
        inventory.unlisted_public_error_or_warning_enums
    );
}

#[test]
fn every_wrapped_variant_has_a_mapping() {
    // 이것을 실패시키는 것: DocxWarning::FormatDefaulted 매핑 행 제거.
    // 이것도 실패시키는 것: PreviewRemoved의 기존 경고 채널 매핑 표 등록 삭제.
    let inventory = error_inventory::collect();
    let tables: Vec<&(&str, &[(&str, &str)])> =
        ERROR_MAPPING.iter().chain(WARNING_MAPPING.iter()).collect();

    for record in inventory.enums.iter().filter(|e| e.wrapped) {
        let table = tables
            .iter()
            .find(|(name, _)| *name == record.name)
            .unwrap_or_else(|| panic!("{} is wrapped but has no mapping table", record.name));

        let inventoried: Vec<&str> = record.variants.iter().map(|v| v.name.as_str()).collect();
        let mapped: Vec<&str> = table.1.iter().map(|(variant, _)| *variant).collect();
        assert_eq!(
            inventoried, mapped,
            "{}: inventoried variants and the mapping table disagree",
            record.name
        );
    }

    let wrapped: Vec<&str> =
        inventory.enums.iter().filter(|e| e.wrapped).map(|e| e.name.as_str()).collect();
    for (name, _) in &tables {
        assert!(wrapped.contains(name), "{name} has a mapping table but is not in the manifest");
    }
}

#[test]
// 이것을 실패시키는 것: read 구역 범위를 InvalidInput으로 변경; 기존 inventory 시험으로 검출.
fn constructed_errors_produce_the_mapped_code() {
    // 이것을 실패시키는 것: 복합 거부의 admission 코드 위임 삭제.
    // 이것을 실패시키는 것: PatchError::SemanticLoss 코드 분류를 PatchFailed로 바꾸기.
    // 이것을 실패시키는 것: 보호 필드·stamp delta·셀 중복 매핑을 InvalidInput으로 변경.
    let samples = wrapped_errors();

    for (enum_name, table) in ERROR_MAPPING {
        #[cfg(not(feature = "ops-docx"))]
        if *enum_name == "DocxError" {
            continue;
        }
        let built = samples
            .get(enum_name)
            .unwrap_or_else(|| panic!("{enum_name} has a table but no sample values"));
        let built_names: Vec<&str> = built.iter().map(|(name, _)| *name).collect();
        let table_names: Vec<&str> = table.iter().map(|(name, _)| *name).collect();
        assert_eq!(built_names, table_names, "{enum_name}: samples and table disagree");

        for ((variant, expected), (_, error)) in table.iter().zip(built) {
            assert_eq!(
                error.code().as_str(),
                *expected,
                "{enum_name}::{variant} classified as {}",
                error.code()
            );
        }
    }
}

#[test]
fn constructed_warnings_produce_the_mapped_code() {
    // 이것을 실패시키는 것: FormatDefaulted를 기존 FORMAT 계열의 다른 코드로 오매핑.
    // 이것도 실패시키는 것: PreviewRemoved의 경고 코드를 OTHER로 변경.
    // DOCX diagnostic codes must neither alias each other nor an existing ops code.
    let docx_codes = WARNING_MAPPING.iter().find(|(name, _)| *name == "DocxWarning").unwrap().1;
    let mut unique = BTreeSet::new();
    for (_, code) in docx_codes {
        assert!(unique.insert(*code), "duplicate DOCX warning code: {code}");
        assert!(OpsCode::lookup(code).is_none(), "DOCX warning aliases an ops code: {code}");
        for (_, other) in WARNING_MAPPING.iter().filter(|(name, _)| *name != "DocxWarning") {
            assert!(
                !other.iter().any(|(_, existing)| existing == code),
                "DOCX warning aliases another warning: {code}"
            );
        }
    }
    let samples = wrapped_warnings();

    for (enum_name, table) in WARNING_MAPPING {
        #[cfg(not(feature = "ops-docx"))]
        if *enum_name == "DocxWarning" {
            continue;
        }
        let built = samples.get(enum_name).unwrap_or_else(|| panic!("{enum_name} has no samples"));
        let mut built_names: Vec<_> = built.iter().map(|(name, _)| *name).collect();
        let mut table_names: Vec<_> = table.iter().map(|(name, _)| *name).collect();
        if *enum_name == "DocxWarning" {
            // Real decoder samples arrive in occurrence order, not enum declaration order.
            built_names.sort_unstable();
            table_names.sort_unstable();
        }
        assert_eq!(built_names, table_names, "{enum_name}: samples and table disagree");
        for (variant, warning) in built {
            let expected = table.iter().find(|(name, _)| name == variant).unwrap().1;
            let info = warning.info();
            // 이것을 실패시키는 것: 새 경고의 typed context/count를 누락하거나 기존 경고 shape를 바꿈.
            if let OpsWarning::Encode(EncodeWarning::TableBorderSpaceApproximated {
                path,
                count,
                ..
            }) = warning
            {
                let context = info.context.as_ref().expect("table spacing context");
                assert_eq!(context.format, "hwpx");
                assert_eq!(context.location.as_deref(), Some(path.to_string().as_str()));
                assert_eq!(context.count, *count);
                assert_eq!(context.action, "retain_margins");
            } else if let OpsWarning::Encode(EncodeWarning::ParagraphEndMarkReplaced {
                path,
                count,
            }) = warning
            {
                let context = info.context.as_ref().unwrap();
                assert_eq!(context.format, "hwpx");
                assert_eq!(context.location, Some(path.to_string()));
                assert_eq!(context.count, *count);
                assert_eq!(context.action, "replace_with_text_formatting");
            } else if !matches!(*enum_name, "DocxWarning" | "RegistryBridgeWarning") {
                assert!(info.context.is_none());
            }
            assert_eq!(info.code, expected, "{enum_name}::{variant}");
            assert!(!info.message.is_empty());
        }
    }
}

/// Every decode warning the decoder can emit, taken from its own sample list:
/// the variants `ops` already printed keep their output, every other one
/// reports the decoder's code and wording instead of `OTHER` or Debug text.
///
/// 이것을 실패시키는 것: `decode_warning_code` 의 위임 갈래를
/// `UNCLASSIFIED` 로, 또는 `decode_warning_message` 의 위임 갈래를 Debug
/// 포맷으로 되돌리는 것.
#[test]
fn decode_warning_samples_keep_old_output_and_never_fall_back() {
    use hwpforge::hwpx::decoder::warning_samples;

    for warning in warning_samples::decode() {
        let info = OpsWarning::Decode(warning.clone()).info();
        match &warning {
            DecodeWarning::UnknownEnumValue { .. } => {
                assert_eq!(info.code, "UNKNOWN_ENUM_VALUE");
                assert_eq!(
                    info.message,
                    "hp:header@applyPageType: \"SOMETIMES\" unknown — fell back to BOTH"
                );
            }
            DecodeWarning::LayoutCacheDropped { .. } => {
                assert_eq!(info.code, "LAYOUT_CACHE_DROPPED");
                assert_eq!(info.message, "layout cache dropped at section[0].para[0]: sample");
            }
            // 이것을 실패시키는 것: 빠진 그림 참조 Display 에서 자리를 빼기.
            DecodeWarning::ImageReferenceUnresolved { .. } => {
                assert_eq!(info.code, "IMAGE_REFERENCE_UNRESOLVED");
                assert_eq!(info.message, "binaryItemIDRef \"image2\" at hc:img@binaryItemIDRef in Contents/section0.xml does not resolve to exactly one image in the input package");
                assert_eq!(info.message, warning.to_string());
            }
            other => {
                assert_eq!(info.code, other.code(), "{other:?}");
                assert_ne!(info.code, "OTHER", "{other:?}");
                assert!(!info.message.contains(" {"), "Debug fallback: {}", info.message);
                assert_eq!(info.message, other.to_string());
            }
        }
    }
}

/// Every encode warning the encoder can emit, taken from its own sample list:
/// the variants `ops` already printed keep their code and `Display` wording,
/// every other one reports the encoder's code instead of `OTHER`.
///
/// The existing variants' code and wording are pinned as literals, so a
/// change to the encoder's `Display` text fails here.
///
/// 이것을 실패시키는 것: `encode_warning_code` 의 위임 갈래를 `UNCLASSIFIED`
/// 로 되돌리는 것, 또는 기존 변형의 `Display` 문구를 바꾸는 것.
#[test]
fn encode_warning_samples_keep_old_output_and_never_fall_back() {
    use hwpforge::hwpx::decoder::warning_samples;

    for warning in warning_samples::encode() {
        let info = OpsWarning::Encode(warning.clone()).info();
        let (code, message) = match &warning {
            EncodeWarning::ParagraphEndMarkReplaced { .. } => (
                "PARAGRAPH_END_MARK_REPLACED",
                "section[0].para[0]: Imported paragraph-end formatting was replaced with the final text run's formatting to avoid increasing line height. The original paragraph-end formatting is not recoverable from this HWPX output. Affected paragraphs: 1. Only the first location is shown.".to_string(),
            ),
            EncodeWarning::LayoutCacheDropped { .. } => (
                "LAYOUT_CACHE_DROPPED",
                "layout cache dropped at section[0].para[0]: sample".to_string(),
            ),
            EncodeWarning::NoteHeadSkipped { .. } => (
                "NOTE_HEAD_SKIPPED",
                "note number head skipped at section[0].para[0]: sample".to_string(),
            ),
            EncodeWarning::TitleMarkSkipped { .. } => (
                "TITLE_MARK_SKIPPED",
                "titleMark skipped at section[0].para[0]: sample".to_string(),
            ),
            EncodeWarning::NoteRestartIgnored { .. } => (
                "NOTE_RESTART_IGNORED",
                "note restart ignored at section[0].para[0]: sample".to_string(),
            ),
            EncodeWarning::XmlForbiddenCharsRemoved { .. } => (
                "XML_FORBIDDEN_CHARS_REMOVED",
                "removed 1 XML-forbidden character(s) from hp:t in Contents/section0.xml"
                    .to_string(),
            ),
            other => {
                assert_ne!(info.code, "OTHER", "{other:?}");
                (other.code(), other.to_string())
            }
        };
        assert_eq!(info.code, code, "{warning:?}");
        assert_eq!(info.message, message, "{warning:?}");
        assert!(!info.message.contains(" {"), "Debug fallback: {}", info.message);
    }
}

#[test]
fn asset_contract_violations_get_dedicated_codes() {
    // An asset reply that does not match the plan,
    // or two assets claiming one identity with different bytes, is the caller
    // supplying the wrong thing — and each gets its own code so the caller can
    // tell which contract broke.
    let occurrence = RunLocator::new(2, 1);
    let cases = [
        (
            MdError::AssetPlanMismatch { occurrence, detail: "no plan entry".into() },
            OpsCode::AssetPlanMismatch,
            "ASSET_PLAN_MISMATCH",
        ),
        (
            MdError::AssetIdentityConflict { occurrence, identity: "logo.png".into() },
            OpsCode::AssetIdentityConflict,
            "ASSET_IDENTITY_CONFLICT",
        ),
    ];

    for (error, code, wire) in cases {
        let classified = OpsError::md_decode(error);
        assert_eq!(classified.code(), code, "{classified}");
        assert_eq!(classified.code().as_str(), wire);
    }
}

#[test]
fn the_stage_wins_over_a_nested_core_error() {
    // The CLI reports `DECODE_FAILED` for anything the decoder returns and
    // `VALIDATION_FAILED` only for a direct `validate()` failure; a Core
    // error nested inside a codec error therefore takes the stage's code.
    for (variant, error) in core_errors() {
        let direct = OpsError::Core(error);
        let expected = match variant {
            "Foundation" => OpsCode::InternalInvariant,
            _ => OpsCode::ValidationFailed,
        };
        assert_eq!(direct.code(), expected, "direct CoreError::{variant}");
    }
    for (variant, error) in core_errors() {
        let nested = OpsError::decode(HwpxError::Core(error));
        assert_eq!(nested.code(), OpsCode::DecodeFailed, "decode-nested CoreError::{variant}");
    }
    for (variant, error) in core_errors() {
        let nested = OpsError::encode(HwpxError::Core(error));
        assert_eq!(nested.code(), OpsCode::EncodeFailed, "encode-nested CoreError::{variant}");
    }
}

#[test]
fn grid_addr_projection_reports_its_own_code() {
    // CLI compatibility: the CLI prints `GRID_ADDR_PROJECTION_FAILED`
    // for an annotate failure and `GRID_ADDR_INVALID` for a verify failure.
    for (variant, error) in grid_addr_errors() {
        assert_eq!(
            OpsError::grid_addr_projection(error).code(),
            OpsCode::GridAddrProjectionFailed,
            "GridAddrError::{variant}"
        );
    }
}

#[test]
fn encode_stage_reports_encode_failed() {
    for (variant, error) in hwpx_errors() {
        assert_eq!(OpsError::encode(error).code(), OpsCode::EncodeFailed, "HwpxError::{variant}");
    }
    for (variant, error) in md_errors() {
        let expected = match variant {
            "FileTooLarge" => OpsCode::InputTooLarge,
            "AssetPlanMismatch" => OpsCode::AssetPlanMismatch,
            "AssetIdentityConflict" => OpsCode::AssetIdentityConflict,
            _ => OpsCode::EncodeFailed,
        };
        assert_eq!(OpsError::md_encode(error).code(), expected, "MdError::{variant}");
    }
}

#[test]
fn semantic_loss_variants_become_the_uniform_envelope() {
    // Set-cell and stamp must fail closed with the same
    // structured envelope restyle uses, not a wrapped upstream variant.
    let cell: OpsError = CellEditError::SemanticLoss {
        warnings: vec![semantic_loss()],
        others: vec![EncodeWarning::LayoutCacheDropped { path: path(), reason: "ledger".into() }],
    }
    .into();
    let stamp: OpsError =
        StamperError::SemanticLoss { warnings: vec![semantic_loss()], others: Vec::new() }.into();
    // 이것을 실패시키는 것: patch 또는 fill From의 의미 손상 봉투 변환 삭제.
    // 이것을 실패시키는 것: PatchError의 첫 경고 Display 생략 또는 빈 경고에 콜론 추가.
    assert_eq!(
        PatchError::SemanticLoss { warnings: vec![], others: vec![] }.to_string(),
        "re-encoding the document would lose content (fail-closed)"
    );
    let expected = "re-encoding the document would lose content (fail-closed): \
                    note number head skipped at section[0]: titleMark first run";
    assert_eq!(
        PatchError::SemanticLoss { warnings: vec![semantic_loss()], others: vec![] }.to_string(),
        expected
    );
    let patch: OpsError = SectionWorkflowError::PreservingPatch(PatchError::SemanticLoss {
        warnings: vec![semantic_loss()],
        others: Vec::new(),
    })
    .into();
    let fill: OpsError = FillError::Patch(PatchError::SemanticLoss {
        warnings: vec![semantic_loss()],
        others: Vec::new(),
    })
    .into();
    for (label, error) in [("cell", cell), ("stamp", stamp), ("patch", patch), ("fill", fill)] {
        let OpsError::EncodeSemanticLoss { warnings, others } = &error else {
            panic!("{label}: expected EncodeSemanticLoss, got {error:?}");
        };
        assert_eq!(warnings.len(), 1, "{label}");
        assert_eq!(warnings[0].code, "NOTE_HEAD_SKIPPED", "{label}");
        assert_eq!(error.code(), OpsCode::EncodeSemanticLoss, "{label}");
        if label == "cell" {
            assert_eq!(others.len(), 1);
            assert_eq!(others[0].code, "LAYOUT_CACHE_DROPPED");
        }
    }
}

#[test]
fn codes_keep_their_hints_except_recovery_specific_cases() {
    // 이것을 실패시키는 것: DOCX 변경 추적/한도 hint를 구조 오류 안내로 대체.
    // 이것을 실패시키는 것: stamp 보존 거부를 일반 안내문 유일성 검사 대상으로 복원.
    // DOCX recovery cases and source-preserving refusals have their own advice.
    let mut skipped = 0;
    let mut hints_per_code: BTreeMap<&str, BTreeSet<Option<&'static str>>> = BTreeMap::new();
    for (_, errors) in wrapped_errors() {
        for (variant, error) in errors {
            if error.code() == OpsCode::DocxDecodeFailed {
                let expected = match variant {
                    "TrackedChange" => "Accept all changes in Word or LibreOffice and retry",
                    "Limit" => "Reduce the document resource named in the error and retry",
                    _ => "Check that the input is a valid DOCX document",
                };
                assert_eq!(error.hint(), Some(expected), "{variant}");
                continue;
            }
            if matches!(
                &error,
                OpsError::StructuralEdit(
                    StructuralEditError::PreservingDeleteRefused { .. }
                        | StructuralEditError::PreservingInsertRefused { .. }
                ) | OpsError::Stamper(StamperError::PreservingStampRefused { .. })
            ) {
                skipped += 1;
                continue;
            }
            hints_per_code.entry(error.code().as_str()).or_default().insert(error.hint());
        }
    }

    assert_eq!(skipped, 3, "source-preserving refusal variants have separate hints");
    for (code, hints) in &hints_per_code {
        assert_eq!(hints.len(), 1, "{code} offers {} different hints: {hints:?}", hints.len());
    }
    assert!(hints_per_code.len() > 20, "the samples should cover most of the code table");
}

#[test]
fn public_ops_codes_have_contract_coverage() {
    // 이것을 실패시키는 것: Exchange(LegacyJsonTabs)를 JsonParseFailed로 분류.
    // The manifest owns cause expectations; compact adapter baselines retain unchanged rows.
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("data/error_contract_018.json")).unwrap();
    let mut covered: BTreeSet<String> = manifest["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| case["expected_code"].as_str().unwrap().to_owned())
        .collect();
    for baseline in [
        include_str!("../../hwpforge-bindings-cli/tests/data/codes-0.18.txt"),
        include_str!("../../hwpforge-bindings-mcp/tests/data/codes-0.18.txt"),
    ] {
        covered.extend(
            baseline
                .lines()
                .filter(|line| !line.starts_with('#'))
                .map(|line| line.split('\t').nth(1).unwrap().to_owned()),
        );
    }
    // Asset contracts are exercised by the upstream inventory rather than frontend cases.
    covered.extend(
        wrapped_errors().into_values().flatten().map(|(_, error)| error.code().as_str().to_owned()),
    );
    covered.extend(
        hwpx_errors()
            .into_iter()
            .map(|(_, error)| OpsError::Exchange(error).code().as_str().to_owned()),
    );
    // This published OpsCode has no error producer; its wire string remains a live warning.
    let grid = OpsWarning::GridAddr(hwpforge::hwpx::grid_addr::GridAddrWarning {
        section: 0,
        table_ordinal: 0,
        reason: "ragged table".into(),
    });
    covered.insert(grid.info().code);
    let missing: Vec<_> = OpsCode::ALL
        .iter()
        .map(|code| code.as_str())
        .filter(|code| !covered.contains(*code))
        .collect();
    assert!(missing.is_empty(), "public codes without contract coverage: {missing:?}");
}

// 이것을 실패시키는 것: ops에서 코드 OTHER 치환·경고 제거·의미 손실 true 분류.
#[test]
fn list_split_warning_allows_encoded_bytes() {
    let warning = EncodeWarning::ListNumberingSplit {
        kind: hwpforge_foundation::HeadingType::Number,
        definition_id: 1,
        additional_definitions: 1,
    };
    let (bytes, warnings) = hwpforge::ops::take_bytes_fail_closed(hwpforge::hwpx::EncodeOutcome {
        bytes: vec![1, 2, 3],
        warnings: vec![warning],
    })
    .unwrap();
    assert_eq!(bytes, [1, 2, 3]);
    assert_eq!(warnings.len(), 1);
    let info = warnings[0].info();
    assert_eq!(info.code, "LIST_NUMBERING_SPLIT");
    assert_eq!(info.message, "Contents/header.xml numbering[1]: list definition split: 1 additional definition(s); later edits do not propagate across segments");
}

// 이것을 실패시키는 것: 실제 순환을 E6015로 생산하기 또는 상위 실패 분류 변경하기.
#[test]
fn cyclic_markdown_notes_keep_the_decode_failure_channel() {
    let error = hwpforge::md::MdDecoder::decode_with_default("R[^a]\n\n[^a]: A[^a]\n").unwrap_err();
    assert_eq!(error.code() as u32, 6003);
    assert_eq!(OpsError::md_decode(error).code().as_str(), "MD_DECODE_FAILED");
    assert_eq!(MdError::NestedNoteReference { label: "a".into() }.code() as u32, 6015);
}
