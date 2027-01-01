//! Shared operation layer — one implementation of each document operation,
//! called by every frontend (CLI, MCP server, Python bindings).
//!
//! # What lives here
//!
//! One free function per operation. The input is bytes (`&[u8]` for HWPX) or
//! text (`&str` for Markdown and JSON), options are a [`Default`] struct with
//! consuming `with_*` builders, and the output is
//! `Result<XxxOutput, OpsError>`. **Operation functions never touch the
//! filesystem**; the one place that does is the `fs` submodule, and it does
//! so for exactly two reasons: reading a whole input document from a path
//! under a caller-chosen size cap ([`fs::read_bounded`], feature `ops-hwpx`),
//! the one frontend-shared input size gate CLI, MCP and the Python bindings
//! all read through; and resolving the `file:` entries of an asset plan a
//! caller already made (`fs::resolve_files_from_dir`, feature `ops-md` — it
//! needs the Markdown smithy's asset plan type, so it is not linked here: an
//! `ops-hwpx`-only build has no such item).
//!
//! Output structs are `#[non_exhaustive]` and do **not** derive serde: the
//! serialisable payload is the wire DTO they carry, and warnings become
//! [`WarningInfo`] through [`OpsWarning::info`].
//!
//! # Errors and codes
//!
//! [`OpsError`] wraps the library errors an operation can meet without
//! normalising them, and [`OpsError::code`] classifies each one as an
//! [`OpsCode`] — the single stable code table, shared with the other
//! frontends through `hwpforge_foundation::diagnostics`.
//!
//! Upstream enums that are exhaustive from here (for example [`FillError`])
//! are matched without a wildcard so the compiler catches a new variant.
//! Upstream enums that are `#[non_exhaustive]` force a wildcard, so the
//! classification goes through the defining crate's own stable method first
//! ([`HwpxError::code`], `MdError::code`) and only what is left falls
//! through to [`OpsCode::UpstreamUnmapped`], which keeps the original type
//! name and message. `tests/ops_error_inventory.rs` fails as
//! soon as an inventoried variant has no explicit arm.
//!
//! Codec errors are **stage-tagged**: the same [`HwpxError`] variant means
//! `DECODE_FAILED` when reading a package and `ENCODE_FAILED` when writing
//! one, exactly as the CLI reports it today, so there is no `From<HwpxError>`
//! — an operation says which stage failed through [`OpsError::decode`] /
//! [`OpsError::encode`] (and `md_decode` / `md_encode` for Markdown). A
//! nested Core or Foundation failure inside a codec error takes the stage's
//! code too; only a direct [`OpsError::Core`] (document validation) is
//! `VALIDATION_FAILED`.
//!
//! An input decode failure on a non-ZIP CFB container reports `HWP5_INPUT`
//! with the original decoder message and a conversion hint. Argument checks
//! keep their priority; valid ZIP packages, including prefixed HWPX, keep
//! their existing behavior. This layer does not convert HWP5 automatically.
//!
//! # Features
//!
//! `ops-hwpx` gives the HWPX-only operations, `ops-md` adds the Markdown
//! ones, and `ops` remains an alias for `ops-md`. `ops-docx` independently
//! adds DOCX import to the HWPX backend. Eligible numbered paragraphs may replace their
//! paragraph-end formatting in HWPX output; bulleted and outline paragraphs retain it.
//! Equal-size end marks permit
//! eligible Latin percentage-spacing correction when they use the body's Latin font family.
//! Smaller end marks retain their formatting and also permit it when their fonts and
//! conservative layout attributes match the final nonempty text run. Eligible oversized marks
//! on unnumbered paragraphs are replaced only in output and reported through
//! [`OpsWarning::Encode`]; Core keeps the source mark.
//! Eligible imported, unnumbered Cambria/Calibri minimum spacing is approximated
//! with percentages to match line advance immediately after import. Each changed
//! paragraph reports `CONTENT_LOST` with `loss=atleast_minimum` and
//! `action=replace_with_percentage`. Its original minimum height is lost in HWPX:
//! shrinking the font also shrinks spacing. Excluded paragraphs retain their original
//! spacing rule. Reading and editing the saved HWPX retains its percentage without
//! repeating the import projection or this loss warning.

const UNCARRIED_ENTRIES_HINT: &str = "재인코드 시 유실될 ZIP 엔트리가 있어 거부합니다 (fail-closed) — 텍스트는 `to-json`(section) → 편집 → `patch`, 누름틀은 `fill` 로 바꾸세요. 기존 한컴 미리보기가 있던 문서에서 patch·fill로 내용을 실제로 바꾸면 미리보기(Preview)를 지우고 PREVIEW_REMOVED 경고를 냅니다. 한컴에서 다시 저장하면 미리보기가 다시 만들어집니다. 머리글 정규화 등 문서 재인코드가 필요한 경우는 이 보장 밖입니다.";

#[cfg(feature = "ops-md")]
pub mod convert;
pub mod diff;
pub mod edit;
#[cfg(any(feature = "ops-md", feature = "ops-docx"))]
pub(crate) mod encode_registry;
pub mod exchange;
#[cfg(feature = "ops-hwpx")]
pub mod fs;
#[cfg(feature = "ops-docx")]
pub mod import;
mod input;
pub mod inspect;
pub mod inspect_meta;
#[cfg(feature = "ops-md")]
pub mod markdown;
mod opaque;
pub mod read;
#[cfg(feature = "schemars")]
pub mod schema;
pub mod stamp;
pub mod style;
mod walk;

use opaque::ensure_opaque_carried;

use hwpforge_core::CoreError;
use hwpforge_foundation::diagnostics::{OpsCode, WarningContext, WarningInfo, WarningStage};
use hwpforge_foundation::FoundationError;
#[cfg(feature = "ops-docx")]
use hwpforge_smithy_docx::{DocxError, DocxWarning};
use hwpforge_smithy_hwpx::RegistryBridgeWarning;
use hwpforge_smithy_hwpx::{
    grid_addr::{GridAddrError, GridAddrWarning},
    partition_semantic_loss,
    stamp::{CellStampError, StampError, StampMapError, StamperError},
    CellEditError, CodecFailure, CodecStage, DecodeWarning, EncodeOutcome, EncodeWarning,
    FillError, HwpxError, HwpxErrorCode, PatchError, ReadError, SectionWorkflowError,
    SectionWorkflowWarning, StructuralEditError, StructuralWarning,
};

#[cfg(feature = "ops-md")]
use hwpforge_smithy_md::{assets::AssetOutcome, MdError, MdErrorCode, MdWarning};

#[cfg(feature = "ops-docx")]
pub use import::{convert_docx, ImportMeta, ImportOutput};

pub use inspect::{inspect, InspectOptions, InspectOutput, InspectReport};
pub use inspect_meta::InspectMeta;

#[cfg(feature = "ops-md")]
pub use convert::{convert_md, decode_md, ConvertMdOptions, ConvertMeta, ConvertOutput, MdDecoded};
pub use diff::{diff, DiffMeta, DiffOutput};
pub use edit::{
    delete_para, fill, insert_para, set_cell, CellSpec, DeleteParaOptions, FillMeta, FillOptions,
    FillOutput, InsertParaOptions, SetCellMeta, SetCellOptions, SetCellOutput, StructuralMeta,
    StructuralOutput,
};
pub use exchange::{
    export_section, from_json, patch, to_json, EncodeMeta, ExportSectionMeta, ExportSectionOptions,
    ExportSectionOutput, FromJsonOptions, FromJsonOutput, PatchMeta, PatchOptions, PatchOutput,
    ToJsonMeta, ToJsonOptions, ToJsonOutput,
};
#[cfg(feature = "ops-md")]
pub use markdown::{to_md, MdExportMeta, MdExportOptions, MdExportOutput, MdMode};
pub use read::{
    fields, outline, read, FieldsMeta, FieldsOutput, OutlineMeta, OutlineOutput, ReadMeta,
    ReadOptions, ReadOutput,
};
#[cfg(feature = "schemars")]
pub use schema::{schema, SchemaKind, SchemaOptions, SchemaOutput};
pub use stamp::{
    default_manifest_path, stamp, stamp_plan, CellStampSpec, StampMeta, StampOptions, StampOutput,
    StampPlanMeta, StampPlanOutput, StampSpec, StampedManifest,
};
pub use style::{
    restyle, templates, validate, RestyleMeta, RestyleOptions, RestyleOutput, TemplateList,
    TemplatesOutput, ValidateOutput, ValidateReport,
};

// ── errors ──────────────────────────────────────────────────────

/// Everything an operation in this module can fail with.
///
/// Library errors are wrapped, not normalised: the original error keeps its
/// own message and source chain, and [`OpsError::code`] adds the stable
/// classification that frontends report.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum OpsError {
    /// HWP5 input passed to an operation requiring HWPX. Convert it first.
    ///
    /// Display deliberately includes the original cause for callers that only
    /// print the message. `source()` also preserves it for structured walkers;
    /// those walkers should not append it to the already complete message.
    #[error("HWP5 (.hwp) input requires conversion to HWPX first; cause: {source}")]
    Hwp5Input {
        /// The original input decode failure, including its source chain.
        #[source]
        source: Box<OpsError>,
    },
    /// Shared JSON exchange validation failure.
    #[error(transparent)]
    Exchange(HwpxError),
    /// HWPX decode-stage failure: reading the package, parsing XML or
    /// projecting it to Core. Build it with [`OpsError::decode`].
    #[error(transparent)]
    Decode(HwpxError),

    /// HWPX encode-stage failure: serialising XML or writing the package.
    /// Build it with [`OpsError::encode`].
    #[error(transparent)]
    Encode(HwpxError),

    /// DOCX input failure, preserving the original location and recovery guidance.
    #[cfg(feature = "ops-docx")]
    #[error(transparent)]
    DocxDecode(DocxError),

    /// Markdown decode-stage failure (parsing Markdown, resolving assets).
    /// Build it with [`OpsError::md_decode`].
    #[cfg(feature = "ops-md")]
    #[error(transparent)]
    MdDecode(MdError),

    /// Markdown encode-stage failure (exporting to Markdown).
    /// Build it with [`OpsError::md_encode`].
    #[cfg(feature = "ops-md")]
    #[error(transparent)]
    MdEncode(MdError),

    /// Foundation primitive invariant failure that reached an operation
    /// directly (bad unit, colour, index or identifier).
    #[error(transparent)]
    Foundation(#[from] FoundationError),

    /// The style store could not be built from the resolved template
    /// (`STYLE_STORE_FAILED`, as the CLI reports it). Build it with
    /// [`OpsError::style_store`].
    #[error("style store error: {0}")]
    StyleStore(HwpxError),

    /// Style references could not be rebound onto the store
    /// (`STYLE_REBIND_FAILED`). Build it with [`OpsError::style_rebind`].
    #[error("style rebind error: {0}")]
    StyleRebind(HwpxError),

    /// Click-here field fill failure. A `PatchError::SemanticLoss` never
    /// arrives here: `From<FillError>` turns it into [`OpsError::EncodeSemanticLoss`].
    #[error(transparent)]
    Fill(FillError),

    /// Table cell edit failure. A `CellEditError::SemanticLoss` never
    /// arrives here: `From<CellEditError>` turns it into
    /// [`OpsError::EncodeSemanticLoss`] so every regenerating edit reports
    /// the same envelope.
    #[error(transparent)]
    CellEdit(CellEditError),

    /// Read/projection failure (`outline`, `read`, `fields`).
    #[error(transparent)]
    Read(#[from] ReadError),

    /// Paragraph insert/delete failure.
    #[error(transparent)]
    StructuralEdit(#[from] StructuralEditError),

    /// Cell grid address **verification** failure on a JSON tree a caller
    /// supplied (`from_json`, `patch`) — `GRID_ADDR_INVALID`.
    #[error(transparent)]
    GridAddr(#[from] GridAddrError),

    /// Cell grid address **projection** failure while annotating an export
    /// (`to_json`, `export_section`) — `GRID_ADDR_PROJECTION_FAILED`. Build
    /// it with [`OpsError::grid_addr_projection`].
    #[error(transparent)]
    GridAddrProjection(GridAddrError),

    /// Section export/patch workflow failure. A `PatchError::SemanticLoss` never
    /// arrives here: `From<SectionWorkflowError>` turns it into [`OpsError::EncodeSemanticLoss`].
    #[error(transparent)]
    SectionWorkflow(SectionWorkflowError),

    /// Template stamping failure. A `StamperError::SemanticLoss` never
    /// arrives here (see [`OpsError::CellEdit`]).
    #[error(transparent)]
    Stamper(StamperError),

    /// Stamp request (map) parse or validation failure.
    #[error(transparent)]
    StampMap(#[from] StampMapError),

    /// Core document failure, including validation.
    #[error(transparent)]
    Core(#[from] CoreError),

    /// JSON input could not be parsed.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// A result could not be serialised to JSON (for example non-finite
    /// chart data). Build it with [`OpsError::json_serialize`].
    #[error("JSON serialize error: {0}")]
    JsonSerialize(serde_json::Error),

    /// The requested style preset does not exist.
    #[error("preset not found: {name}")]
    PresetNotFound {
        /// The preset name that was requested.
        name: String,
    },

    /// Arguments were syntactically valid but semantically unusable, with
    /// no more specific code than `INVALID_INPUT`.
    #[error("invalid input: {reason}")]
    InvalidInput {
        /// What made the arguments unusable.
        reason: String,
    },

    /// An argument rejection that reports its own stable code.
    ///
    /// The frontends validate some arguments before the library sees them
    /// (an empty value map is `NO_VALUES`, mixed cell targets are
    /// `INVALID_SET_CELL_ARGS`, …). Those rejections keep their dedicated
    /// code and the frontend's wording.
    #[error("invalid input: {reason}")]
    Rejected {
        /// The stable code this rejection reports.
        code: OpsCode,
        /// What made the arguments unusable.
        reason: String,
    },

    /// The document declares no fonts, so a restyle has nothing to rebind.
    #[error("document has no fonts to restyle")]
    NoFonts,

    /// A regenerating edit refused to emit bytes because the rewrite would lose
    /// content: either encoding reported semantic-loss warnings, or the input
    /// it must rewrite holds content the reader could not carry (fail-closed —
    /// see [`take_bytes_fail_closed`]).
    #[error("encode produced semantic-loss warnings (fail-closed)")]
    EncodeSemanticLoss {
        /// The semantic-loss warnings that caused the refusal.
        warnings: Vec<WarningInfo>,
        /// The other, non-semantic output warnings the edit had already produced.
        others: Vec<WarningInfo>,
    },

    /// A read through [`fs::read_bounded`] failed to open or read `path` — the
    /// wrapped [`std::io::Error`] keeps its own [`std::io::ErrorKind`]
    /// verbatim so a frontend can still special-case a missing file the way
    /// it already did before the read moved here (the size violation
    /// `read_bounded` also guards against is not an I/O failure and reports
    /// [`OpsCode::InputTooLarge`] through [`OpsError::Rejected`] instead).
    #[cfg(feature = "ops-hwpx")]
    #[error(transparent)]
    Io(std::io::Error),
}

impl OpsError {
    /// The stable code a frontend reports for this failure.
    ///
    /// See the module docs for how exhaustive and `#[non_exhaustive]`
    /// upstream enums are treated differently.
    #[must_use]
    pub fn code(&self) -> OpsCode {
        match self {
            Self::Hwp5Input { .. } => OpsCode::Hwp5Input,
            #[cfg(feature = "ops-docx")]
            Self::DocxDecode(_) => OpsCode::DocxDecodeFailed,
            Self::Decode(e) => hwpx_code(e, Stage::Decode),
            Self::Encode(e) => hwpx_code(e, Stage::Encode),
            // `md_code` documents why the two asset-contract variants keep
            // dedicated codes instead of the stage code.
            #[cfg(feature = "ops-md")]
            Self::MdDecode(e) => md_code(e, Stage::Decode),
            #[cfg(feature = "ops-md")]
            Self::MdEncode(e) => md_code(e, Stage::Encode),
            Self::Foundation(_) => OpsCode::InternalInvariant,
            Self::StyleStore(_) => OpsCode::StyleStoreFailed,
            Self::StyleRebind(_) => OpsCode::StyleRebindFailed,
            Self::Fill(e) => fill_code(e),
            Self::CellEdit(e) => cell_edit_code(e),
            Self::Read(e) => read_code(e),
            Self::StructuralEdit(e) => structural_code(e),
            Self::GridAddr(e) => grid_addr_code(e),
            Self::GridAddrProjection(_) => OpsCode::GridAddrProjectionFailed,
            Self::SectionWorkflow(e) => section_workflow_code(e),
            Self::Stamper(e) => stamper_code(e),
            Self::StampMap(e) => stamp_map_code(e),
            Self::Core(e) => core_code(e),
            Self::Exchange(HwpxError::LegacyJsonTabs { .. }) => OpsCode::LegacyJsonTabs,
            Self::Exchange(_) | Self::Json(_) => OpsCode::JsonParseFailed,
            Self::JsonSerialize(_) => OpsCode::JsonSerializeFailed,
            Self::PresetNotFound { .. } => OpsCode::PresetNotFound,
            Self::InvalidInput { .. } => OpsCode::InvalidInput,
            Self::Rejected { code, .. } => *code,
            Self::NoFonts => OpsCode::NoFonts,
            Self::EncodeSemanticLoss { .. } => OpsCode::EncodeSemanticLoss,
            #[cfg(feature = "ops-hwpx")]
            Self::Io(err) => match err.kind() {
                std::io::ErrorKind::NotFound => OpsCode::FileNotFound,
                _ => OpsCode::FileReadFailed,
            },
        }
    }

    /// A static recovery suggestion for this failure class, if there is one.
    ///
    /// The hints reproduce what the CLI prints today. Hints that quote a
    /// value (the list of available field names, for example) are not
    /// static, so they stay with the frontend that formats them.
    ///
    /// File errors use canonical I/O codes with no generic recovery hint.
    #[must_use]
    pub fn hint(&self) -> Option<&'static str> {
        #[cfg(feature = "ops-docx")]
        match self {
            Self::DocxDecode(DocxError::TrackedChange { .. }) => {
                return Some("Accept all changes in Word or LibreOffice and retry");
            }
            Self::DocxDecode(DocxError::Limit { .. }) => {
                return Some("Reduce the document resource named in the error and retry");
            }
            _ => {}
        }
        #[cfg(feature = "ops-hwpx")]
        if matches!(self, Self::StructuralEdit(StructuralEditError::PreservingDeleteRefused { .. }))
        {
            return Some(PRESERVING_DELETE_REFUSED_HINT);
        }
        #[cfg(feature = "ops-hwpx")]
        if matches!(self, Self::StructuralEdit(StructuralEditError::PreservingInsertRefused { .. }))
        {
            return Some(PRESERVING_INSERT_REFUSED_HINT);
        }
        #[cfg(feature = "ops-hwpx")]
        if matches!(self, Self::Stamper(StamperError::PreservingStampRefused { .. })) {
            return Some(PRESERVING_STAMP_REFUSED_HINT);
        }
        hint_for(self.code())
    }

    /// Wraps an HWPX codec failure that happened while **decoding**.
    #[must_use]
    pub fn decode(error: HwpxError) -> Self {
        Self::Decode(error)
    }

    /// Wraps an HWPX codec failure that happened while **encoding**.
    #[must_use]
    pub fn encode(error: HwpxError) -> Self {
        Self::Encode(error)
    }

    /// Wraps a grid-address projection failure met while annotating an
    /// export (the CLI's `GRID_ADDR_PROJECTION_FAILED`).
    #[must_use]
    pub fn grid_addr_projection(error: GridAddrError) -> Self {
        Self::GridAddrProjection(error)
    }

    /// Wraps a JSON serialisation failure (the CLI's `JSON_SERIALIZE_FAILED`).
    #[must_use]
    pub fn json_serialize(error: serde_json::Error) -> Self {
        Self::JsonSerialize(error)
    }

    /// Wraps a failure of building the style store from a template (the
    /// CLI's `STYLE_STORE_FAILED` stage between decoding and encoding).
    #[must_use]
    pub fn style_store(error: HwpxError) -> Self {
        Self::StyleStore(error)
    }

    /// Wraps a failure of rebinding style references onto the store (the
    /// CLI's `STYLE_REBIND_FAILED` stage).
    #[must_use]
    pub fn style_rebind(error: HwpxError) -> Self {
        Self::StyleRebind(error)
    }

    /// Wraps a Markdown failure that happened while **decoding** (parsing or
    /// asset resolution).
    #[cfg(feature = "ops-md")]
    #[must_use]
    pub fn md_decode(error: MdError) -> Self {
        Self::MdDecode(error)
    }

    /// Wraps a Markdown failure that happened while **encoding** (export).
    #[cfg(feature = "ops-md")]
    #[must_use]
    pub fn md_encode(error: MdError) -> Self {
        Self::MdEncode(error)
    }

    /// The uniform fail-closed envelope: both lists keep their original
    /// order and become [`WarningInfo`] through [`OpsWarning::info`].
    #[must_use]
    pub fn semantic_loss(warnings: Vec<EncodeWarning>, others: Vec<EncodeWarning>) -> Self {
        let info = |w: EncodeWarning| OpsWarning::Encode(w).info();
        Self::EncodeSemanticLoss {
            warnings: warnings.into_iter().map(info).collect(),
            others: others.into_iter().map(info).collect(),
        }
    }
}

impl From<SectionWorkflowError> for OpsError {
    fn from(error: SectionWorkflowError) -> Self {
        match error {
            SectionWorkflowError::PreservingPatch(PatchError::SemanticLoss {
                warnings,
                others,
            }) => Self::semantic_loss(warnings, others),
            other => Self::SectionWorkflow(other),
        }
    }
}

impl From<FillError> for OpsError {
    fn from(error: FillError) -> Self {
        match error {
            FillError::Patch(PatchError::SemanticLoss { warnings, others }) => {
                Self::semantic_loss(warnings, others)
            }
            other => Self::Fill(other),
        }
    }
}

impl From<CellEditError> for OpsError {
    fn from(error: CellEditError) -> Self {
        match error {
            CellEditError::SemanticLoss { warnings, others } => {
                Self::semantic_loss(warnings, others)
            }
            other => Self::CellEdit(other),
        }
    }
}

impl From<StamperError> for OpsError {
    fn from(error: StamperError) -> Self {
        match error {
            StamperError::SemanticLoss { warnings, others } => {
                Self::semantic_loss(warnings, others)
            }
            other => Self::Stamper(other),
        }
    }
}

/// Which codec stage an error came from — the stage decides the code.
#[derive(Debug, Clone, Copy)]
enum Stage {
    Decode,
    Encode,
}

/// The advice every frontend shares for a code, or `None` where there is
/// none.
///
/// These hints reach the CLI, the MCP server and the Python bindings alike,
/// so they name operations and their arguments (`from-json`, `base`,
/// `to-json`, `patch`, `fill`, `templates`) and never one frontend's syntax
/// for them — a `--flag` here would be wrong advice in the other two. A
/// frontend that wants its own spelling pins its own literal instead
/// (`hwpforge-bindings-cli`'s `compat::TABLE`, `hwpforge-bindings-mcp`'s).
fn hint_for(code: OpsCode) -> Option<&'static str> {
    if code == OpsCode::LegacyJsonTabs {
        return Some("원본 HWPX/HWP5에서 새 버전의 to-json을 다시 실행한 뒤 편집하십시오.");
    }
    Some(match code {
        OpsCode::DocxDecodeFailed => "Check that the input is a valid DOCX document",
        OpsCode::DecodeFailed => "Check that the file is a valid HWPX document",
        OpsCode::Hwp5Input => "Convert the HWP5 (.hwp) document with convert_hwp5 (CLI: convert-hwp5) before using this operation.",
        OpsCode::EmptyFieldValue => {
            "빈 값 채우기는 미지원 — 값을 지우려면 한컴에서 편집하세요"
        }
        OpsCode::FieldNameAmbiguous => {
            "같은 이름의 누름틀이 여러 개라 대상이 모호합니다 — 문서에서 이름을 유일하게 하세요"
        }
        OpsCode::FieldNotFillable => {
            "병합-run 모호 필드 또는 빈 본문 — 한컴에서 재저장하거나 원본을 base 로 준 `from-json` 으로 재생성하세요"
        }
        OpsCode::PresetNotFound => "사용 가능한 프리셋 목록은 `templates` 연산으로 확인하세요",
        OpsCode::NoFonts => "문서에 글꼴 정의가 없습니다 — `validate` 로 구조를 확인하세요",
        OpsCode::TableGridInvalid => {
            "이 표는 셀 span 이 well-formed 격자를 이루지 않아 주소 지정이 불가합니다"
        }
        OpsCode::CellLabelAmbiguous => {
            "라벨이 여러 셀과 일치합니다 — 좌표(at)로 직접 지정하세요"
        }
        OpsCode::CellHasNonTextContent => {
            "표/이미지/컨트롤이 든 셀은 파괴 방지를 위해 교체를 거부합니다"
        }
        OpsCode::CellTargetConflict => {
            "바깥 셀 교체가 다른 편집이 노리는 중첩 표를 파괴합니다"
        }
        OpsCode::InputNotRoundtripSafe => {
            "이 입력은 무손실 재인코드가 증명되지 않아 편집을 거부합니다 (fail-closed) — 텍스트는 to-json(section) → patch, 누름틀은 fill을 사용하세요"
        }
        OpsCode::InputEntriesNotCarried => {
            UNCARRIED_ENTRIES_HINT
        }
        OpsCode::StampSourceHashMismatch | OpsCode::StampLabelDrift | OpsCode::StampSpecStale => {
            "문서가 변경됐습니다 — `stamp-plan` 을 다시 실행해 맵을 갱신하세요"
        }
        OpsCode::StampCellNotEmpty => "클래스-B 대상은 whitespace-only 빈 셀이어야 합니다",
        OpsCode::StampHintBlank => {
            "빈 셀엔 마커가 없어 hint 가 필수입니다 (plan 의 suggested_hint 참고)"
        }
        OpsCode::StampCandidateUncovered => {
            "모든 무가드 후보는 이름을 붙이거나 ignore 로 명시해야 합니다"
        }
        OpsCode::SelfVerifyFailed => {
            "산출물 검증 실패 — 코덱 버그 가능성이 있어 무출력으로 거부했습니다"
        }
        OpsCode::EncodeSemanticLoss => {
            "재인코드가 의미를 잃어 바이트를 내지 않았습니다 (fail-closed) — 경고 목록을 확인하세요"
        }
        OpsCode::UpstreamUnmapped => {
            "이 버전의 hwpforge 가 모르는 상류 오류입니다 — 업그레이드하거나 이슈로 보고하세요"
        }
        _ => return None,
    })
}

// ── per-enum classification ─────────────────────────────────────
//
// One function per wrapped enum. `tests/ops_error_inventory.rs` holds the
// same tables as literal data and fails when an upstream variant is missing.

// The stage decides the code: the CLI prints `DECODE_FAILED` for anything the
// decoder returns and `ENCODE_FAILED` for anything the encoder returns,
// including a nested Core or Foundation failure. Every variant this version
// knows is still listed so a new upstream variant lands on
// `UPSTREAM_UNMAPPED` and the inventory test asks for a decision.
fn hwpx_code(error: &HwpxError, stage: Stage) -> OpsCode {
    let stage_code = match stage {
        Stage::Decode => OpsCode::DecodeFailed,
        Stage::Encode => OpsCode::EncodeFailed,
    };
    match error.code() {
        HwpxErrorCode::LegacyJsonTabs
        | HwpxErrorCode::Zip
        | HwpxErrorCode::InvalidMimetype
        | HwpxErrorCode::MissingFile
        | HwpxErrorCode::XmlParse
        | HwpxErrorCode::InvalidAttribute
        | HwpxErrorCode::IndexOutOfBounds
        | HwpxErrorCode::InvalidStructure
        | HwpxErrorCode::LayoutCacheDropped
        | HwpxErrorCode::XmlSerialize
        | HwpxErrorCode::Io
        | HwpxErrorCode::Core
        | HwpxErrorCode::Foundation => stage_code,
        _ => OpsCode::UpstreamUnmapped,
    }
}

fn core_code(error: &CoreError) -> OpsCode {
    match error {
        CoreError::Validation(_)
        | CoreError::InvalidStructure { .. }
        | CoreError::MeasureUnitMismatch
        | CoreError::MeasureOverflow
        | CoreError::MeasureOffGrid => OpsCode::ValidationFailed,
        CoreError::Foundation(_) => OpsCode::InternalInvariant,
        _ => OpsCode::UpstreamUnmapped,
    }
}

/// Classifies a Markdown codec failure by stage.
///
/// Decoding reports `MD_DECODE_FAILED` for the whole decode family — the CLI
/// wraps the entire decode in one catch, so a nested Core or Foundation
/// failure takes that code too. Encoding (Markdown export) reports
/// `ENCODE_FAILED`, as the CLI does. An oversized input keeps
/// `INPUT_TOO_LARGE` in both stages.
///
/// The two asset-contract variants get dedicated codes in both stages.
/// [`MdError::AssetPlanMismatch`] and [`MdError::AssetIdentityConflict`] both
/// mean that the assets a caller provisioned do not line up with the plan the
/// document produced: a reply for an occurrence that was never planned, or two
/// assets claiming one identity with different bytes. They are caller contract
/// violations, but collapsing them into `INVALID_INPUT` would hide *which*
/// contract broke, so they map to [`OpsCode::AssetPlanMismatch`] and
/// [`OpsCode::AssetIdentityConflict`].
/// `tests/ops_error_inventory.rs::asset_contract_violations_get_dedicated_codes`
/// pins it.
#[cfg(feature = "ops-md")]
fn md_code(error: &MdError, stage: Stage) -> OpsCode {
    let stage_code = match stage {
        Stage::Decode => OpsCode::MdDecodeFailed,
        Stage::Encode => OpsCode::EncodeFailed,
    };
    match error.code() {
        MdErrorCode::InvalidFrontmatter
        | MdErrorCode::FrontmatterUnclosed
        | MdErrorCode::TemplateResolution
        | MdErrorCode::UnsupportedStructure
        | MdErrorCode::OrphanNoteDefinition
        | MdErrorCode::DuplicateNoteDefinition
        | MdErrorCode::EmptyNoteDefinition
        | MdErrorCode::NestedNoteReference
        | MdErrorCode::NoteExpansionBudgetExceeded
        | MdErrorCode::LosslessParse
        | MdErrorCode::LosslessMissingAttribute
        | MdErrorCode::LosslessInvalidAttribute
        | MdErrorCode::Blueprint
        | MdErrorCode::Io
        | MdErrorCode::Core
        | MdErrorCode::Foundation => stage_code,
        MdErrorCode::FileTooLarge => OpsCode::InputTooLarge,
        MdErrorCode::AssetPlanMismatch => OpsCode::AssetPlanMismatch,
        MdErrorCode::AssetIdentityConflict => OpsCode::AssetIdentityConflict,
        _ => OpsCode::UpstreamUnmapped,
    }
}

// `FillError` is exhaustive from here — no wildcard, so a new variant is a
// compile error rather than an `UPSTREAM_UNMAPPED` at runtime.
fn fill_code(error: &FillError) -> OpsCode {
    match error {
        FillError::EmptyValue { .. } => OpsCode::EmptyFieldValue,
        FillError::UnknownField { .. } => OpsCode::FieldNotFound,
        FillError::DuplicateFieldName { .. } => OpsCode::FieldNameAmbiguous,
        FillError::UnfillableField { .. } => OpsCode::FieldNotFillable,
        FillError::Workflow(_) => OpsCode::FillFailed,
        FillError::Codec(failure) => codec_code(failure),
        FillError::Patch(inner) => patch_code(inner),
        FillError::Invariant { .. } => OpsCode::InternalInvariant,
    }
}

// The stage alone decides the code; the leaf code and the message are
// diagnostic detail. No wildcard: `CodecStage` is a closed set, so a new
// stage is a compile error here.
fn codec_code(failure: &CodecFailure) -> OpsCode {
    match failure.stage {
        CodecStage::Decode => OpsCode::DecodeFailed,
        CodecStage::Admission => OpsCode::InputNotRoundtripSafe,
        CodecStage::Validation => OpsCode::ValidationFailed,
        CodecStage::Encode => OpsCode::EncodeFailed,
        CodecStage::Verification => OpsCode::SelfVerifyFailed,
    }
}

fn patch_code(error: &PatchError) -> OpsCode {
    match error {
        PatchError::Codec(failure) => codec_code(failure),
        PatchError::Rejected(_) => OpsCode::PatchFailed,
        PatchError::SectionOutOfRange { .. } => OpsCode::SectionOutOfRange,
        PatchError::ProtectedFieldRange { .. } => OpsCode::ProtectedFieldRange,
        PatchError::SemanticLoss { .. } => OpsCode::EncodeSemanticLoss,
        PatchError::Invariant { .. } => OpsCode::InternalInvariant,
        _ => OpsCode::UpstreamUnmapped,
    }
}

fn cell_edit_code(error: &CellEditError) -> OpsCode {
    match error {
        CellEditError::TableNotFound { .. } => OpsCode::TableNotFound,
        CellEditError::TableGridInvalid { .. } => OpsCode::TableGridInvalid,
        CellEditError::CellNotFound { .. } => OpsCode::CellNotFound,
        CellEditError::LabelAmbiguous { .. } => OpsCode::CellLabelAmbiguous,
        CellEditError::NonTextContent { .. } => OpsCode::CellHasNonTextContent,
        CellEditError::TargetDuplicate { .. } => OpsCode::CellTargetDuplicate,
        CellEditError::TargetConflict { .. } => OpsCode::CellTargetConflict,
        CellEditError::NotRoundTripSafe { .. } => OpsCode::InputNotRoundtripSafe,
        CellEditError::UncarriedZipEntries { .. } => OpsCode::InputEntriesNotCarried,
        CellEditError::Codec(failure) => codec_code(failure),
        CellEditError::Invariant { .. } => OpsCode::InternalInvariant,
        CellEditError::NestingTooDeep { .. } => OpsCode::ValidationFailed,
        CellEditError::SemanticLoss { .. } => OpsCode::EncodeSemanticLoss,
        _ => OpsCode::UpstreamUnmapped,
    }
}

// `ReadError` is exhaustive from here — no wildcard.
fn read_code(error: &ReadError) -> OpsCode {
    match error {
        ReadError::Codec(_) => OpsCode::DecodeFailed,
        ReadError::SectionOutOfRange { .. } => OpsCode::SectionOutOfRange,
        ReadError::ParaRangeInvalid { .. } => OpsCode::ReadParaRangeInvalid,
        ReadError::TableOutOfRange { .. } => OpsCode::TableNotFound,
        ReadError::TableUnaddressable { .. } => OpsCode::TableGridInvalid,
        ReadError::FieldNotFound { .. } => OpsCode::FieldNotFound,
    }
}

const PRESERVING_DELETE_REFUSED_HINT: &str = "원문 보존 삭제가 거부됐습니다. 메시지 끝의 사유가 문서·구역 단위라면 대상 문단만 바꿔서는 해결되지 않습니다. 글자만 지우려면 `patch`로 문단 텍스트를 비우세요.";

const PRESERVING_STAMP_REFUSED_HINT: &str = "원문 보존 스탬핑이 거부됐습니다. 메시지 끝의 사유가 문서·구역 단위라면 후보를 빼도 해결되지 않습니다. 특정 자리에 관한 사유라면 그 후보를 \"ignore\"로 지정하세요.";

const PRESERVING_INSERT_REFUSED_HINT: &str = "원문 보존 삽입이 거부됐습니다. 메시지 끝의 사유가 문서·구역 단위라면 기준 문단을 바꿔도 해결되지 않습니다. 기준 문단에 관한 사유라면 다른 문단을 기준으로 삼으세요.";

fn structural_code(error: &StructuralEditError) -> OpsCode {
    match error {
        StructuralEditError::PreservingDeleteRefused { admission, .. }
        | StructuralEditError::PreservingInsertRefused { admission, .. } => {
            structural_code(admission)
        }
        StructuralEditError::Codec(failure) => codec_code(failure),
        StructuralEditError::Invariant { .. } => OpsCode::InternalInvariant,
        StructuralEditError::ProtectedFieldRange { .. } => OpsCode::ProtectedFieldRange,
        StructuralEditError::NotRoundTripSafe { .. } => OpsCode::InputNotRoundtripSafe,
        StructuralEditError::UncarriedZipEntries { .. } => OpsCode::InputEntriesNotCarried,
        StructuralEditError::SectionOutOfRange { .. } => OpsCode::SectionOutOfRange,
        StructuralEditError::ParagraphOutOfRange { .. } => OpsCode::ParagraphOutOfRange,
        StructuralEditError::DuplicateTarget { .. } => OpsCode::DuplicateTarget,
        StructuralEditError::ReferenceStranded { .. } => OpsCode::ReferenceStranded,
        StructuralEditError::HardBreakLoss { .. } => OpsCode::HardBreakLoss,
        StructuralEditError::EmptySection { .. } => OpsCode::EmptySection,
        StructuralEditError::SectionPropertiesParagraph { .. } => {
            OpsCode::SectionPropertiesParagraph
        }
        StructuralEditError::SpanCountMismatch { .. } => OpsCode::SpanCountMismatch,
        StructuralEditError::DeltaMismatch { .. } => OpsCode::SelfVerifyFailed,
        StructuralEditError::MultiParagraphText => OpsCode::MultiParagraphText,
        StructuralEditError::InsertBeforeSectionProperties { .. } => {
            OpsCode::InsertBeforeSectionProperties
        }
        _ => OpsCode::UpstreamUnmapped,
    }
}

fn grid_addr_code(error: &GridAddrError) -> OpsCode {
    match error {
        GridAddrError::ShapeMismatch { .. }
        | GridAddrError::AddrMalformed { .. }
        | GridAddrError::AddrMismatch { .. }
        | GridAddrError::AddrOnUnaddressableTable { .. } => OpsCode::GridAddrInvalid,
        _ => OpsCode::UpstreamUnmapped,
    }
}

fn section_workflow_code(error: &SectionWorkflowError) -> OpsCode {
    match error {
        SectionWorkflowError::Decode { .. } => OpsCode::DecodeFailed,
        SectionWorkflowError::SectionOutOfRange { .. } => OpsCode::SectionOutOfRange,
        SectionWorkflowError::SectionIndexMismatch { .. } => OpsCode::SectionIndexMismatch,
        SectionWorkflowError::PreservingPatch(inner) => patch_code(inner),
        _ => OpsCode::UpstreamUnmapped,
    }
}

fn stamper_code(error: &StamperError) -> OpsCode {
    match error {
        StamperError::PreservingStampRefused { admission, .. } => stamper_code(admission),
        StamperError::Codec(failure) => codec_code(failure),
        StamperError::Invariant { .. } => OpsCode::InternalInvariant,
        StamperError::NotRoundTripSafe { .. } => OpsCode::InputNotRoundtripSafe,
        StamperError::UncarriedZipEntries { .. } => OpsCode::InputEntriesNotCarried,
        StamperError::Stamp(inner) => stamp_code(inner),
        StamperError::ManifestInvariant { .. } => OpsCode::StampManifestInvariant,
        StamperError::SourceHashMismatch { .. } => OpsCode::StampSourceHashMismatch,
        StamperError::CellStamp(inner) => cell_stamp_code(inner),
        StamperError::DeltaMismatch { .. } => OpsCode::SelfVerifyFailed,
        StamperError::SemanticLoss { .. } => OpsCode::EncodeSemanticLoss,
        _ => OpsCode::UpstreamUnmapped,
    }
}

fn stamp_code(error: &StampError) -> OpsCode {
    match error {
        StampError::UnknownSpec { .. } => OpsCode::StampSpecStale,
        StampError::MarkerMismatch { .. } => OpsCode::StampMarkerMismatch,
        StampError::DuplicateSpec { .. } => OpsCode::StampSpecDuplicate,
        StampError::DuplicateName { .. } => OpsCode::StampNameDuplicate,
        StampError::NameCollision { .. } => OpsCode::StampNameCollision,
        StampError::UncoveredCandidate { .. } => OpsCode::StampCandidateUncovered,
        StampError::EmptyName => OpsCode::StampNameEmpty,
        _ => OpsCode::UpstreamUnmapped,
    }
}

fn cell_stamp_code(error: &CellStampError) -> OpsCode {
    match error {
        CellStampError::TableNotFound { .. } => OpsCode::TableNotFound,
        CellStampError::TableGridInvalid { .. } => OpsCode::TableGridInvalid,
        CellStampError::NotAnAnchor { .. } => OpsCode::StampCellNotAnchor,
        CellStampError::TargetNotStampable { .. } => OpsCode::StampCellNotEmpty,
        CellStampError::LabelDrift { .. } => OpsCode::StampLabelDrift,
        CellStampError::UnknownCandidate { .. } => OpsCode::StampCellNotCandidate,
        CellStampError::DuplicateTarget { .. } => OpsCode::CellTargetDuplicate,
        CellStampError::EmptyName => OpsCode::StampNameEmpty,
        CellStampError::BlankHint { .. } => OpsCode::StampHintBlank,
        CellStampError::DuplicateName { .. } => OpsCode::StampNameDuplicate,
        CellStampError::NameCollision { .. } => OpsCode::StampNameCollision,
        CellStampError::UncoveredCandidate { .. } => OpsCode::StampCandidateUncovered,
        _ => OpsCode::UpstreamUnmapped,
    }
}

fn stamp_map_code(error: &StampMapError) -> OpsCode {
    match error {
        StampMapError::Parse(_)
        | StampMapError::UnsupportedShape
        | StampMapError::UnsupportedVersion(_)
        | StampMapError::InvalidSourceHash(_)
        | StampMapError::BlankHint { .. } => OpsCode::InvalidStampMap,
        _ => OpsCode::UpstreamUnmapped,
    }
}

// ── warnings ────────────────────────────────────────────────────

/// Stable warning code for an encode warning that this version does not know.
const UNCLASSIFIED: &str = "OTHER";

/// A non-fatal diagnostic an operation surfaced.
///
/// Peer warnings are wrapped rather than normalised; [`OpsWarning::info`]
/// produces the serialisable [`WarningInfo`] a frontend reports.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpsWarning {
    /// Registry-to-HWPX projection diagnostic.
    Projection(RegistryBridgeWarning),
    /// Aggregated DOCX input diagnostic.
    #[cfg(feature = "ops-docx")]
    Docx(DocxWarning),
    /// Shared exchange version/migration diagnostic.
    LegacyParagraphMeasures {
        /// Migration limits and affected JSON paths.
        message: String,
    },
    /// HWPX encoder warning.
    Encode(EncodeWarning),
    /// HWPX decoder warning.
    Decode(DecodeWarning),
    /// Advisory diagnostic from a structural paragraph edit (for example an
    /// index mark removed together with its paragraph).
    Structural(StructuralWarning),
    /// A table exported without grid addresses (`TABLE_GRID_UNADDRESSABLE`).
    GridAddr(GridAddrWarning),
    /// Section export/patch advisory (preservation metadata unavailable).
    SectionWorkflow(SectionWorkflowWarning),
    /// Markdown encoder warning.
    #[cfg(feature = "ops-md")]
    Md(MdWarning),
    /// Result of one planned asset (image) reference.
    #[cfg(feature = "ops-md")]
    Asset(AssetOutcome),
}

impl OpsWarning {
    /// Wraps an asset outcome that is worth reporting, or `None` for an
    /// `Embedded` outcome — a successful embed is not a warning and belongs
    /// only in the conversion report's `assets` list.
    #[cfg(feature = "ops-md")]
    #[must_use]
    pub fn asset(outcome: AssetOutcome) -> Option<Self> {
        match outcome {
            AssetOutcome::Embedded { .. } => None,
            other => Some(Self::Asset(other)),
        }
    }

    /// The wire shape of this warning: stable code, message, optional hint.
    ///
    /// Codes the CLI already prints today keep their string:
    /// `LAYOUT_CACHE_DROPPED`, `UNKNOWN_ENUM_VALUE`, `TABLE_MERGE_FLATTENED`,
    /// and `OTHER` for a variant this version does not know. The rest are
    /// **new canonical codes** that the frontends will adopt through their
    /// compatibility tables: `NOTE_HEAD_SKIPPED`, `TITLE_MARK_SKIPPED`,
    /// `NOTE_RESTART_IGNORED` (the CLI prints these warnings uncoded today),
    /// `XML_FORBIDDEN_CHARS_REMOVED`, `IMAGE_EMBED_SKIPPED`, and
    /// `CONTENT_LOST` (decode or encode: input content the model or the
    /// output could not carry), `PACKAGE_ID_CONFLICT` (two `content.hpf`
    /// items share one id), `IMAGE_REFERENCE_UNRESOLVED` (decode: a picture
    /// `binaryItemIDRef` that does not resolve to one image in the input package;
    /// encode: one that does not resolve to image or OLE data in the written
    /// package) and `BEGIN_NUM_REPAIRED` (a header start number of 0, written
    /// back as 1).
    /// `ASSET_DROPPED`
    /// and `ASSET_REMOTE` are **reserved, not emitted**: `convert_md` reports
    /// an excluded image once, through the Markdown warning (`IMAGE_EMBED_SKIPPED`, the CLI's wording),
    /// and keeps the typed disposition in its `assets` list; the two codes
    /// exist for a future asset provider that reports outcomes directly. The CLI's
    /// `to-pdf` also files a decode-side `LayoutCacheDropped` under `OTHER`
    /// and carries the `UnknownEnumValue` attribute in a separate `location`
    /// field; here the attribute is part of the message.
    #[must_use]
    pub fn info(&self) -> WarningInfo {
        match self {
            Self::Projection(w) => {
                let mut context =
                    WarningContext::new("hwpx", WarningStage::Project, w.loss(), w.action());
                context.location = w.location();
                context.count = w.count();
                let mut info = WarningInfo::new(w.code(), w.message());
                info.context = Some(context);
                info
            }
            #[cfg(feature = "ops-docx")]
            Self::Docx(w) => {
                let mut context =
                    WarningContext::new("docx", WarningStage::Decode, w.loss(), w.action());
                context.part = w.part().map(str::to_owned);
                context.location = w.location().map(str::to_owned);
                context.count = w.count();
                let mut info = WarningInfo::new(w.code(), w.message());
                info.context = Some(context);
                info
            }
            Self::LegacyParagraphMeasures { message } => {
                WarningInfo::new("LEGACY_PARAGRAPH_MEASURES", message)
            }
            Self::Encode(
                w @ EncodeWarning::TableBorderSpaceApproximated { path, reason, count },
            ) => {
                let action = if *reason == "unverified_uniform_width" {
                    "project_unverified"
                } else {
                    "retain_margins"
                };
                let mut context =
                    WarningContext::new("hwpx", WarningStage::Encode, "table_border_space", action);
                context.location = Some(path.to_string());
                context.count = *count;
                let mut info = WarningInfo::new(w.code(), w.to_string());
                info.context = Some(context);
                info
            }
            Self::Encode(w @ EncodeWarning::ParagraphEndMarkReplaced { path, count }) => {
                let mut context = WarningContext::new(
                    "hwpx",
                    WarningStage::Encode,
                    "paragraph_end_mark_formatting",
                    "replace_with_text_formatting",
                );
                context.location = Some(path.to_string());
                context.count = *count;
                let mut info = WarningInfo::new(w.code(), w.to_string());
                info.context = Some(context);
                info
            }
            Self::Encode(w @ EncodeWarning::ContentLost { part, path, kind, .. })
                if kind == "atleast_minimum" =>
            {
                let mut context = WarningContext::new(
                    "hwpx",
                    WarningStage::Encode,
                    "atleast_minimum",
                    "replace_with_percentage",
                );
                context.part = Some(part.clone());
                context.location = Some(path.to_string());
                let mut info = WarningInfo::new(w.code(), w.to_string());
                info.context = Some(context);
                info
            }
            Self::Encode(w) => WarningInfo::new(encode_warning_code(w), w.to_string()),
            Self::Decode(w) => WarningInfo::new(decode_warning_code(w), decode_warning_message(w)),
            Self::Structural(w) => WarningInfo::new(structural_warning_code(w), w.to_string()),
            Self::GridAddr(w) => WarningInfo::new(
                "TABLE_GRID_UNADDRESSABLE",
                format!(
                    "table #{} in section {} exported without grid addresses: {}",
                    w.table_ordinal, w.section, w.reason
                ),
            ),
            Self::SectionWorkflow(w) => WarningInfo::new(w.code(), w.message()),
            #[cfg(feature = "ops-md")]
            Self::Md(w) => WarningInfo::new(md_warning_code(w), w.to_string()),
            #[cfg(feature = "ops-md")]
            Self::Asset(o) => WarningInfo::new(asset_outcome_code(o), asset_outcome_message(o)),
        }
    }
}

fn encode_warning_code(warning: &EncodeWarning) -> &'static str {
    match warning {
        EncodeWarning::LayoutCacheDropped { .. } => "LAYOUT_CACHE_DROPPED",
        EncodeWarning::NoteHeadSkipped { .. } => "NOTE_HEAD_SKIPPED",
        EncodeWarning::TitleMarkSkipped { .. } => "TITLE_MARK_SKIPPED",
        EncodeWarning::NoteRestartIgnored { .. } => "NOTE_RESTART_IGNORED",
        EncodeWarning::XmlForbiddenCharsRemoved { .. } => "XML_FORBIDDEN_CHARS_REMOVED",
        // A variant without a row above reports the encoder's own code, so a
        // new warning is never filed under `OTHER`.
        other => other.code(),
    }
}

fn decode_warning_code(warning: &DecodeWarning) -> &'static str {
    match warning {
        DecodeWarning::UnknownEnumValue { .. } => "UNKNOWN_ENUM_VALUE",
        DecodeWarning::LayoutCacheDropped { .. } => "LAYOUT_CACHE_DROPPED",
        // A variant without a row above reports the decoder's own code, so a
        // new warning is never filed under `OTHER`.
        other => other.code(),
    }
}

// The listed variants keep their previous output wording here; the rest
// use `Display`.
fn decode_warning_message(warning: &DecodeWarning) -> String {
    match warning {
        DecodeWarning::UnknownEnumValue { attribute, raw, fallback } => {
            format!("{attribute}: \"{raw}\" unknown — fell back to {fallback}")
        }
        DecodeWarning::LayoutCacheDropped { path, reason } => {
            format!("layout cache dropped at {path}: {reason}")
        }
        other => other.to_string(),
    }
}

fn structural_warning_code(warning: &StructuralWarning) -> &'static str {
    match warning {
        StructuralWarning::IndexMarkRemoved { .. } => "INDEX_MARK_REMOVED",
        _ => UNCLASSIFIED,
    }
}

#[cfg(feature = "ops-md")]
fn md_warning_code(warning: &MdWarning) -> &'static str {
    match warning {
        MdWarning::RepresentationLost { .. } => "REPRESENTATION_LOST",
        MdWarning::PlacementIncompatible { .. } => "PLACEMENT_INCOMPATIBLE",
        MdWarning::HeadingListConflict { .. } => "HEADING_LIST_CONFLICT",
        MdWarning::ParagraphMeasureLost { .. } => "PARAGRAPH_MEASURE_LOST",
        MdWarning::MergedCellsFlattened { .. } => "TABLE_MERGE_FLATTENED",
        MdWarning::ImageEmbedSkipped { .. } => "IMAGE_EMBED_SKIPPED",
        MdWarning::ContainerTooDeep { .. } => "CONTAINER_TOO_DEEP",
        MdWarning::EquationAsText { .. } => "EQUATION_AS_TEXT",
        MdWarning::MarkupWrittenAsText { .. } => "MARKUP_WRITTEN_AS_TEXT",
        MdWarning::ContentLost { .. } => "CONTENT_LOST",
        MdWarning::ListSemanticsLost { .. } => "LIST_SEMANTICS_LOST",
        MdWarning::ListDefinitionMissing { .. } => "LIST_DEFINITION_MISSING",
        MdWarning::ListLevelClamped { .. } => "LIST_LEVEL_CLAMPED",
        MdWarning::ListStartNormalized { .. } => "LIST_START_NORMALIZED",
        MdWarning::NumberingPresentationLost { .. } => "NUMBERING_PRESENTATION_LOST",
        _ => UNCLASSIFIED,
    }
}

// An `Embedded` outcome is not a defect and operations do not report it as a
// warning; the arm exists so the classification is total and the inventory
// test can prove that no outcome goes unclassified.
#[cfg(feature = "ops-md")]
fn asset_outcome_code(outcome: &AssetOutcome) -> &'static str {
    match outcome {
        AssetOutcome::Embedded { .. } => "ASSET_EMBEDDED",
        AssetOutcome::Dropped { .. } => "ASSET_DROPPED",
        AssetOutcome::Remote { .. } => "ASSET_REMOTE",
        _ => UNCLASSIFIED,
    }
}

#[cfg(feature = "ops-md")]
fn asset_outcome_message(outcome: &AssetOutcome) -> String {
    match outcome {
        AssetOutcome::Embedded { occurrence, key, format } => {
            format!("{occurrence}: embedded as {key} ({format:?})")
        }
        AssetOutcome::Dropped { occurrence, reason } => format!("{occurrence}: dropped — {reason}"),
        AssetOutcome::Remote { occurrence } => {
            format!("{occurrence}: remote URL, not fetched")
        }
        other => format!("{other:?}"),
    }
}

// ── fail-closed helper ──────────────────────────────────────────

/// Takes the bytes of a regenerating edit, or refuses them when encoding
/// reported a semantic loss.
///
/// Regenerating edits (stamping, cell edits, restyle) are preserve-first: if
/// the encode lost meaning, the caller must get an error instead of bytes,
/// because the admission gate compares Core documents and cannot see damage
/// that happened on the wire. The classification lives in exactly one place,
/// [`EncodeWarning::is_semantic_loss`].
///
/// On refusal both warning lists are carried: `warnings` are the semantic
/// losses that caused it, `others` the remaining warnings of the same
/// encode, so nothing is dropped silently.
///
/// # Errors
///
/// [`OpsError::EncodeSemanticLoss`] when any warning is a semantic loss.
///
/// # Examples
///
/// ```
/// # #[cfg(feature = "ops-hwpx")] {
/// use hwpforge::hwpx::{EncodeOutcome, EncodeWarning};
/// use hwpforge::ops::take_bytes_fail_closed;
///
/// let clean = EncodeOutcome { bytes: vec![1, 2, 3], warnings: Vec::new() };
/// let (bytes, warnings) = take_bytes_fail_closed(clean).unwrap();
/// assert_eq!(bytes, vec![1, 2, 3]);
/// assert!(warnings.is_empty());
/// # }
/// ```
pub fn take_bytes_fail_closed(
    outcome: EncodeOutcome,
) -> Result<(Vec<u8>, Vec<OpsWarning>), OpsError> {
    let EncodeOutcome { bytes, warnings } = outcome;
    if warnings.iter().any(EncodeWarning::is_semantic_loss) {
        // The split (and its order contract) lives in smithy-hwpx.
        let (lost, others) = partition_semantic_loss(warnings);
        return Err(OpsError::semantic_loss(lost, others));
    }
    Ok((bytes, warnings.into_iter().map(OpsWarning::Encode).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hwpforge_smithy_hwpx::{ParagraphPath, PathSeg};

    fn path() -> ParagraphPath {
        ParagraphPath(vec![PathSeg::Section(0)])
    }

    fn cache_dropped() -> EncodeWarning {
        EncodeWarning::LayoutCacheDropped { path: path(), reason: "ledger".into() }
    }

    fn note_head_skipped() -> EncodeWarning {
        EncodeWarning::NoteHeadSkipped { path: path(), reason: "titleMark".into() }
    }

    // 이것을 실패시키는 것: 최소 간격 전용 arm 제거/범위 확대, part/location/loss/action/count 변형.
    #[test]
    fn minimum_spacing_reports_editing_loss_context() {
        for kind in ["atleast_minimum", "font_split_unsafe", "font_slot_unverified"] {
            let warning = OpsWarning::Encode(EncodeWarning::ContentLost {
                part: "Contents/section0.xml".into(),
                path: path(),
                kind: kind.into(),
                reason: "minimum 11pt replaced with 87%; shrinking the font shrinks spacing".into(),
            });
            let info = warning.info();
            assert_eq!(info.code, "CONTENT_LOST");
            if kind == "atleast_minimum" {
                let json = serde_json::to_value(info).unwrap();
                assert_eq!(
                    json["context"],
                    serde_json::json!({"format":"hwpx","stage":"encode","loss":"atleast_minimum","action":"replace_with_percentage","part":"Contents/section0.xml","location":path().to_string()})
                );
            } else {
                assert!(info.context.is_none());
            }
        }
    }
    #[test]
    fn ops_owned_variants_carry_their_own_codes() {
        let cases: Vec<(OpsError, OpsCode)> = vec![
            (
                OpsError::Json(serde_json::from_str::<serde_json::Value>("{").unwrap_err()),
                OpsCode::JsonParseFailed,
            ),
            (OpsError::PresetNotFound { name: "gov".into() }, OpsCode::PresetNotFound),
            (OpsError::InvalidInput { reason: "two targets".into() }, OpsCode::InvalidInput),
            (OpsError::NoFonts, OpsCode::NoFonts),
            (
                OpsError::Rejected { code: OpsCode::NoValues, reason: "no field values".into() },
                OpsCode::NoValues,
            ),
            (
                OpsError::json_serialize(
                    serde_json::from_str::<serde_json::Value>("{").unwrap_err(),
                ),
                OpsCode::JsonSerializeFailed,
            ),
            (
                OpsError::style_store(HwpxError::InvalidStructure { detail: "no fonts".into() }),
                OpsCode::StyleStoreFailed,
            ),
            (
                OpsError::style_rebind(HwpxError::InvalidStructure { detail: "dangling".into() }),
                OpsCode::StyleRebindFailed,
            ),
            (
                OpsError::EncodeSemanticLoss { warnings: Vec::new(), others: Vec::new() },
                OpsCode::EncodeSemanticLoss,
            ),
        ];

        for (error, expected) in cases {
            assert_eq!(error.code(), expected, "{error}");
            assert!(!error.to_string().is_empty());
        }
    }

    #[test]
    fn every_code_has_a_hint_or_deliberately_none() {
        // Touches every arm of the hint table, and pins that a hint is never
        // an empty string (a frontend would print a blank line).
        for code in OpsCode::ALL {
            if let Some(hint) = hint_for(*code) {
                assert!(!hint.trim().is_empty(), "{code} has a blank hint");
            }
        }
        assert!(hint_for(OpsCode::UpstreamUnmapped).is_some(), "unknown errors need a hint");
        assert!(hint_for(OpsCode::JsonParseFailed).is_none(), "no CLI hint to reproduce");
    }

    // 이것을 실패시키는 것: 거부 이유·대안을 지우거나 fidelity-gap 거부에 Preview 안내 추가.
    #[test]
    fn edit_refusal_hints_keep_reason_and_alternative() {
        let entries = hint_for(OpsCode::InputEntriesNotCarried).unwrap();
        assert!(entries.contains("재인코드 시 유실될 ZIP 엔트리"));
        assert!(entries.contains("`patch`") && entries.contains("`fill`"));
        assert!(entries.contains("PREVIEW_REMOVED"));
        // 이것을 실패시키는 것: Preview 존재 조건 또는 머리글 재인코드 예외 누락.
        assert!(entries.contains("기존 한컴 미리보기가 있던 문서에서"));
        assert!(entries.contains("머리글 정규화 등 문서 재인코드가 필요한 경우는 이 보장 밖"));
        let fidelity = hint_for(OpsCode::InputNotRoundtripSafe).unwrap();
        assert!(fidelity.contains("무손실 재인코드가 증명되지 않아"));
        assert!(fidelity.contains("patch") && fidelity.contains("fill"));
        assert!(!fidelity.contains("PREVIEW_REMOVED"));
    }

    #[cfg(feature = "ops-hwpx")]
    #[test]
    // 이것을 실패시키는 것: 기타 OpsError::Io를 FileNotFound로 변경.
    fn io_error_hint_does_not_borrow_upstream_unmapped_advice() {
        // File failures must not suggest upgrading or reporting an unknown upstream error.
        let error = OpsError::Io(std::io::Error::other("boom"));
        assert_eq!(error.code(), OpsCode::FileReadFailed);
        assert!(error.hint().is_none());
    }

    #[test]
    fn clean_encode_passes_its_bytes_and_warnings_through() {
        let outcome = EncodeOutcome { bytes: vec![0x50, 0x4b], warnings: vec![cache_dropped()] };

        let (bytes, warnings) = take_bytes_fail_closed(outcome).expect("no semantic loss");

        assert_eq!(bytes, vec![0x50, 0x4b]);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].info().code, "LAYOUT_CACHE_DROPPED");
    }

    #[test]
    fn semantic_loss_refuses_the_bytes_and_keeps_both_warning_lists() {
        let outcome = EncodeOutcome {
            bytes: vec![0x50, 0x4b],
            warnings: vec![cache_dropped(), note_head_skipped()],
        };

        let error = take_bytes_fail_closed(outcome).expect_err("must fail closed");

        assert_eq!(error.code(), OpsCode::EncodeSemanticLoss);
        let OpsError::EncodeSemanticLoss { warnings, others } = &error else {
            panic!("wrong variant: {error:?}");
        };
        assert_eq!(warnings.len(), 1, "only the semantic loss blocks the edit");
        assert_eq!(warnings[0].code, "NOTE_HEAD_SKIPPED");
        assert_eq!(others.len(), 1, "non-semantic warnings are kept, not dropped");
        assert_eq!(others[0].code, "LAYOUT_CACHE_DROPPED");
    }

    /// A control the encoder left out blocks a fail-closed editor.
    ///
    /// 이것을 실패시키는 것: `EncodeWarning::is_semantic_loss` 에서
    /// `ContentLost` 를 `false` 갈래로 옮기는 것.
    #[test]
    fn content_lost_refuses_the_bytes() {
        let lost = EncodeWarning::ContentLost {
            part: "Contents/section0.xml".into(),
            path: path(),
            kind: "unknown".into(),
            reason: "no HWPX form".into(),
        };
        let outcome = EncodeOutcome { bytes: vec![0x50, 0x4b], warnings: vec![lost] };

        let error = take_bytes_fail_closed(outcome).expect_err("must fail closed");

        assert_eq!(error.code(), OpsCode::EncodeSemanticLoss);
        let OpsError::EncodeSemanticLoss { warnings, .. } = &error else {
            panic!("wrong variant: {error:?}");
        };
        assert_eq!(warnings[0].code, "CONTENT_LOST");
    }

    /// a manifest id two items share blocks a fail-closed editor.
    ///
    /// 이것을 실패시키는 것: `EncodeWarning::is_semantic_loss` 에서
    /// `PackageIdConflict` 를 `false` 갈래로 옮기는 것.
    #[test]
    fn package_id_conflict_refuses_the_bytes() {
        let conflict = EncodeWarning::PackageIdConflict {
            id: "header".into(),
            hrefs: vec!["Contents/header.xml".into(), "BinData/header.png".into()],
        };
        let outcome = EncodeOutcome { bytes: vec![0x50, 0x4b], warnings: vec![conflict] };

        let error = take_bytes_fail_closed(outcome).expect_err("must fail closed");

        assert_eq!(error.code(), OpsCode::EncodeSemanticLoss);
        let OpsError::EncodeSemanticLoss { warnings, .. } = &error else {
            panic!("wrong variant: {error:?}");
        };
        assert_eq!(warnings[0].code, "PACKAGE_ID_CONFLICT");
    }

    /// an image reference no package item resolves blocks a fail-closed
    /// editor.
    ///
    /// 이것을 실패시키는 것: `EncodeWarning::is_semantic_loss` 에서
    /// `ImageReferenceUnresolved` 를 `false` 갈래로 옮기는 것.
    #[test]
    fn image_reference_unresolved_refuses_the_bytes() {
        let dangling = EncodeWarning::ImageReferenceUnresolved {
            part: "Contents/section0.xml".into(),
            location: "hc:img@binaryItemIDRef".into(),
            reference: "image2".into(),
        };
        let outcome = EncodeOutcome { bytes: vec![0x50, 0x4b], warnings: vec![dangling] };

        let error = take_bytes_fail_closed(outcome).expect_err("must fail closed");

        assert_eq!(error.code(), OpsCode::EncodeSemanticLoss);
        let OpsError::EncodeSemanticLoss { warnings, .. } = &error else {
            panic!("wrong variant: {error:?}");
        };
        assert_eq!(warnings[0].code, "IMAGE_REFERENCE_UNRESOLVED");
    }

    #[test]
    fn empty_encode_is_not_a_semantic_loss() {
        let (bytes, warnings) =
            take_bytes_fail_closed(EncodeOutcome { bytes: Vec::new(), warnings: Vec::new() })
                .expect("no warnings");

        assert!(bytes.is_empty());
        assert!(warnings.is_empty());
    }
}
