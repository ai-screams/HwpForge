//! Byte-level stamping facade: safe source editing with admission/re-encoding
//! fallback, plus the manifest. Request errors precede source eligibility.
//!
//! If source editing is unsafe and the existing admission checks also fail,
//! both reasons are reported. Every error returns no bytes; file names and
//! provenance are never used as a safety proxy.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use hwpforge_core::run::{Run, RunContent};
use hwpforge_core::table::grid::GridCoord;
use hwpforge_core::Control;

use super::apply::{commit_text, preflight_text, StampAction, StampError, StampOutcome, StampSpec};
use super::apply_cells::{
    commit_cells, preflight_cells, CellApplyPlan, CellStampError, CellStampOutcome,
};
use super::cells::plan_cells;
use super::plan::{plan, StampCandidate};
use super::request::{CellLabelClaim, CellStampAction, CellStampSpec, StampRequestV2};
use crate::decoder::{HwpxDecoder, HwpxDocument};
use crate::encoder::HwpxEncoder;
use crate::error::{CodecFailure, CodecStage};
use crate::fill::{FieldInfo, HwpxFiller};
use crate::patch::sha256_hex;
use crate::table_inventory::for_each_table_mut;

/// Manifest schema version (bump on breaking manifest shape changes).
pub const STAMP_MANIFEST_VERSION: u32 = 1;

/// v2 manifest schema version (text+cell origins, tagged `stamp` enum).
pub const STAMP_MANIFEST_V2_VERSION: u32 = 2;

/// Byte-level stamping entry point.
///
/// See [`HwpxStamper::plan_bytes`] (discovery) and [`HwpxStamper::stamp`]
/// (source-preserving apply with admission/re-encode fallback + manifest).
pub struct HwpxStamper;

/// 인코드 + **의미 손상 fail-closed**.
///
/// 편집기(stamper/cell-edit)는 preserve-first 계약이다. 누락 그림 자산
/// ([`crate::EncodeWarning::ImageReferenceUnresolved`]) 등 최종 인코드의
/// 의미 손상은 Core admission 비교만으로 잡을 수 없다. 바이트 대신 typed
/// [`StamperError::SemanticLoss`]로 거부하며, 의미 손상 경고와 나머지 경고를
/// 각각 `warnings`와 `others`에 보존한다.
///
/// 어떤 경고가 의미 손상인지는 [`crate::EncodeWarning::is_semantic_loss`]
/// 가 단독으로 정의한다 (편집기별 손수 목록 금지).
/// 성공 시 **비의미 경고를 함께** 돌려준다 (과거엔 바이트만
/// 남기고 버렸다 — `*_with_diagnostics` 트윈이 이 목록을 싣는다).
fn encode_fail_closed(
    validated: &hwpforge_core::Document<hwpforge_core::Validated>,
    style_store: &crate::style_store::HwpxStyleStore,
    image_store: &hwpforge_core::image::ImageStore,
) -> Result<(Vec<u8>, Vec<crate::EncodeWarning>), StamperError> {
    let outcome = HwpxEncoder::encode_with_diagnostics(
        validated,
        style_store,
        image_store,
        crate::EncodeOptions::default(),
    )
    .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Encode, &e)))?;
    // typed 경고를 실어 돌려준다 (과거엔 `Codec(String)` 으로 뭉개져
    // 호출자가 어떤 경고였는지 알 수 없었다). Display 문자열은 불변이라
    // 프론트엔드 출력은 그대로다.
    crate::encoder::split_successful_encode(outcome)
        .map_err(|(warnings, others)| StamperError::SemanticLoss { warnings, others })
}

/// Result of a successful [`HwpxStamper::stamp`].
///
/// 현재 인코드 [`EncodeWarning`](crate::EncodeWarning) (누락 그림 자산
/// 등)은 이 결과에 실리지 않는다 — 경고 채널 신설은 public 필드
/// 추가로 공개 구조체가 바뀐다.
#[derive(Debug)]
pub struct StampResult {
    /// The stamped `.hwpx` bytes.
    pub bytes: Vec<u8>,
    /// The manifest describing every field in the output.
    pub manifest: StampManifest,
    /// Apply-phase outcome (stamped/ignored/skipped-guarded).
    pub outcome: StampOutcome,
}

/// Machine-readable inventory of the stamped output.
///
/// Invariant: `fields[*].field` is the re-decoded OUTPUT's `list_fields`
/// result verbatim — never a projection estimated during planning.
#[derive(Debug, Clone, Serialize)]
pub struct StampManifest {
    /// Manifest schema version ([`STAMP_MANIFEST_VERSION`]).
    pub schema_version: u32,
    /// SHA-256 (hex) of the input bytes.
    pub source_sha256: String,
    /// SHA-256 (hex) of the output bytes.
    pub output_sha256: String,
    /// Every ClickHere field in the output document, in document order.
    pub fields: Vec<ManifestField>,
}

/// One field in the output inventory.
#[derive(Debug, Clone, Serialize)]
pub struct ManifestField {
    /// The field as `list_fields` reports it (name/hint/current/section/
    /// fillable).
    #[serde(flatten)]
    pub field: FieldInfo,
    /// Stamping metadata — present only for fields this stamp created.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stamp: Option<StampMeta>,
}

/// Provenance of a stamped field.
#[derive(Debug, Clone, Serialize)]
pub struct StampMeta {
    /// Detector id (`builtin:checkbox`, `builtin:paren_blank`, …).
    pub pattern: String,
    /// Original marker text the field replaced.
    pub marker: String,
    /// Pre-stamp semantic path (`source_location` — addresses the ORIGINAL
    /// document; run indices shift after the split).
    pub source_location: String,
    /// UTF-8 byte span of the marker within the original slot text.
    pub span: (usize, usize),
}

/// [`HwpxStamper`] failure — fail-closed, no output bytes on error.
#[derive(Debug)]
#[non_exhaustive]
pub enum StamperError {
    /// Original XML cannot be edited safely and the existing admission gate also refused it.
    PreservingStampRefused {
        /// The original admission failure, retaining its stage and public code.
        admission: Box<StamperError>,
        /// The first source-preservation refusal, with the original target address.
        reason: String,
    },
    /// Decode/encode/validate failure while processing the input.
    Codec(CodecFailure),
    /// An internal source-map or provenance contract was violated.
    Invariant {
        /// Diagnostic detail from the violated contract.
        detail: String,
    },
    /// The input is not round-trip-safe for this codec: a no-op
    /// decode→encode→decode changed Core semantics. `component` names the
    /// first differing store (`document` / `style_store` / `image_store`)
    /// and `diff_path` the first differing JSON path within it.
    NotRoundTripSafe {
        /// Which decoded component differs.
        component: String,
        /// First differing path (serde projection).
        diff_path: String,
    },
    /// The encoder does not carry these input ZIP entries — stamping would
    /// silently drop them (closed-world admission).
    UncarriedZipEntries {
        /// Input entry names missing from the re-encoded package.
        entries: Vec<String>,
    },
    /// Apply-phase preflight rejection.
    Stamp(StampError),
    /// The output inventory violates the manifest invariant (duplicate or
    /// missing names, or a stamped field that is not fillable).
    ManifestInvariant {
        /// Human-readable description.
        detail: String,
    },
    /// The v2 map's `source_sha256` does not match the input bytes — the
    /// map was authored against a different (drifted) document.
    SourceHashMismatch {
        /// Hash the map claimed.
        expected: String,
        /// Hash of the actual input.
        actual: String,
    },
    /// Cell-apply preflight rejection.
    CellStamp(CellStampError),
    /// Post-encode verification failure: the re-decoded output does not
    /// reduce back to the pre-stamp document (reverse delta), or is not an
    /// encode/decode fixed point.
    DeltaMismatch {
        /// Which verification stage failed (`reverse_delta` / `fixed_point`
        /// / `stamped_cell`).
        stage: String,
        /// First differing component or a description of the failure.
        detail: String,
    },
    /// 인코드가 의미 손상 경고를 내 스탬핑을 거부했다 (fail-closed — 바이트 없음).
    ///
    /// 분류의 정의는 [`crate::EncodeWarning::is_semantic_loss`] 하나뿐이다.
    /// 두 벡터 모두 인코더가 낸 **원래 순서**를 유지하며, 이 오류가 구성될
    /// 때 `warnings` 는 비어 있지 않다.
    SemanticLoss {
        /// 의미 손상 경고 전부 (원래 순서, 비어 있지 않음).
        warnings: Vec<crate::EncodeWarning>,
        /// 같은 인코드가 낸 나머지 경고 (원래 순서) — 진단용으로 함께 싣는다.
        others: Vec<crate::EncodeWarning>,
    },
}

impl std::fmt::Display for StamperError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PreservingStampRefused { admission, reason } => {
                write!(f, "{admission}; source-preserving stamping: {reason}")
            }
            Self::Invariant { detail } => write!(f, "internal invariant violated: {detail}"),
            Self::Codec(msg) => write!(f, "codec failure: {}", msg.detail),
            Self::NotRoundTripSafe { component, diff_path } => write!(
                f,
                "input is not round-trip-safe: {component} differs at {diff_path} after a \
                 no-op decode→encode→decode — refusing to stamp (preserve-first editing path \
                 required for this input)"
            ),
            // Entry names come from an untrusted archive — debug
            // formatting escapes control characters (terminal injection).
            Self::UncarriedZipEntries { entries } => write!(
                f,
                "input ZIP entries not carried by the encoder (would be dropped): {entries:?}"
            ),
            Self::Stamp(e) => write!(f, "stamp preflight: {e}"),
            Self::ManifestInvariant { detail } => write!(f, "manifest invariant: {detail}"),
            Self::SourceHashMismatch { expected, actual } => write!(
                f,
                "source_sha256 mismatch: map was authored for {expected}, input is {actual} — \
                 re-run plan on the current document"
            ),
            Self::CellStamp(e) => write!(f, "cell stamp preflight: {e}"),
            Self::DeltaMismatch { stage, detail } => {
                write!(f, "post-encode verification failed at {stage}: {detail}")
            }
            // 이 Display 는 **이 타입의 프론트엔드가 이미 찍고 있는 문자열**과
            // 같아야 한다. CLI/MCP stamp 는 `Codec(msg)` 의 **안쪽 문자열**을
            // 그대로 메시지로 썼으므로 여기에는 "codec failure: " 접두사가
            // 없다 (로그 드리프트 0).
            //
            // ⚠️ `CellEditError::SemanticLoss` 는 접두사가 **있다** — 그쪽
            // 프론트엔드는 `error.to_string()` 을 쓰기 때문이다. 둘을 "통일"
            // 하면 한쪽 출력이 바뀐다.
            Self::SemanticLoss { warnings, .. } => match warnings.first() {
                Some(w) => {
                    write!(f, "encode produced a semantic-loss warning (fail-closed): {w}")
                }
                None => write!(f, "encode produced a semantic-loss warning (fail-closed)"),
            },
        }
    }
}

impl std::error::Error for StamperError {}

impl From<StampError> for StamperError {
    fn from(e: StampError) -> Self {
        Self::Stamp(e)
    }
}

impl From<CellStampError> for StamperError {
    fn from(e: CellStampError) -> Self {
        Self::CellStamp(e)
    }
}

impl HwpxStamper {
    /// Decodes the input and enumerates class-A placeholder candidates.
    ///
    /// Discovery only — no admission gate, no mutation. Use the returned
    /// candidates to author the spec map for [`HwpxStamper::stamp`].
    ///
    /// # Errors
    ///
    /// [`StamperError::Codec`] when the input fails to decode.
    pub fn plan_bytes(base: &[u8]) -> Result<Vec<StampCandidate>, StamperError> {
        let decoded = HwpxDecoder::decode(base)
            .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Decode, &e)))?;
        Ok(plan(&decoded.document))
    }

    /// Decodes the input and enumerates BOTH candidate classes (v2 plan).
    ///
    /// Discovery only — no admission gate, no mutation. The returned
    /// `source_sha256` must be copied verbatim into the v2 map so
    /// [`HwpxStamper::stamp_v2`] can reject drifted inputs.
    ///
    /// # Errors
    ///
    /// [`StamperError::Codec`] when the input fails to decode.
    pub fn plan_bytes_v2(base: &[u8]) -> Result<StampPlanV2, StamperError> {
        Self::plan_bytes_v2_with_diagnostics(base)
            .map(crate::diagnostics::WithDecodeWarnings::into_value)
    }

    /// Enumerates both candidate classes, keeping the decoder's warnings.
    ///
    /// Same plan as [`HwpxStamper::plan_bytes_v2`], which is a thin wrapper
    /// over this function. Planning is a **query** — it decodes and projects,
    /// mutating nothing — so the decoder's diagnostics are the only ones this
    /// path can produce.
    ///
    /// # Errors
    ///
    /// [`StamperError::Codec`] when the input fails to decode.
    pub fn plan_bytes_v2_with_diagnostics(
        base: &[u8],
    ) -> Result<crate::diagnostics::WithDecodeWarnings<StampPlanV2>, StamperError> {
        let decoded = HwpxDecoder::decode(base)
            .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Decode, &e)))?;
        let cells = plan_cells(&decoded.document);
        Ok(crate::diagnostics::WithDecodeWarnings::new(
            StampPlanV2 {
                schema_version: super::request::STAMP_MAP_VERSION,
                source_sha256: sha256_hex(base),
                text: plan(&decoded.document),
                cells: cells.candidates,
                skipped_tables: cells.skipped_tables,
            },
            decoded.warnings,
        ))
    }

    /// Stamps the input with the approved specs, all-or-nothing.
    ///
    /// Request preflight precedes safe source editing. Body bytes outside edits
    /// and the header stay unchanged, including on Hancom-saved input. Changed
    /// and affected following paragraphs lose their line layout records, and
    /// existing Preview is removed with `PREVIEW_REMOVED`. If source editing is
    /// unsafe, the existing admission checks and whole-document re-encoding
    /// apply. If admission also fails, both reasons are reported. All-ignore
    /// requests return the original bytes. Every error returns no bytes.
    ///
    /// # Errors
    ///
    /// See [`StamperError`]. Reading the original package
    /// decompresses every package entry, including ones the decoder never
    /// reads, so a package with an entry over 50 MiB, or over 500 MiB in total,
    /// is refused.
    pub fn stamp(base: &[u8], specs: &[StampSpec]) -> Result<StampResult, StamperError> {
        Self::stamp_with_diagnostics(base, specs)
            .map(crate::diagnostics::WithCodecWarnings::into_value)
    }

    /// Stamps the input, keeping both codec channels: what decoding the input
    /// reported, and output diagnostics for hints, Preview removal or encoding.
    ///
    /// Same bytes, manifest and outcome as [`HwpxStamper::stamp`], which is a
    /// thin wrapper over this function.
    ///
    /// # What the decode warnings mean
    ///
    /// Input decode warnings are reported once. Decodes of discarded admission
    /// or verification artefacts and of the output do not add duplicates.
    ///
    /// # What the encode warnings mean
    ///
    /// The source-preserving path reports hint-cleaning warnings followed by
    /// any `PREVIEW_REMOVED` warning. It does not synthesize encoder warnings.
    /// The re-encoding path reports the successful output encode's non-semantic
    /// warnings; discarded admission and verification encodes are not reported.
    /// A semantic-loss warning returns [`StamperError::SemanticLoss`] without bytes.
    ///
    /// Ahead of the encoder's warnings come the ones for the caller's hints:
    /// each hint has the characters XML 1.0 cannot represent removed before
    /// stamping (the C0 controls other than TAB, LF, CR and U+001F, plus
    /// U+FFFE/U+FFFF), and each hint that lost any adds one
    /// [`EncodeWarning::XmlForbiddenCharsRemoved`](crate::EncodeWarning::XmlForbiddenCharsRemoved)
    /// located at `field 'NAME' hint`. Field names are not cleaned: a name
    /// holding such a character fails the output manifest check instead of
    /// being renamed. The v2 twin does the same for its text and cell specs.
    ///
    /// # Errors
    ///
    /// See [`StamperError`]. Reading the original package
    /// decompresses every package entry, including ones the decoder never
    /// reads, so a package with an entry over 50 MiB, or over 500 MiB in total,
    /// is refused.
    pub fn stamp_with_diagnostics(
        base: &[u8],
        specs: &[StampSpec],
    ) -> Result<crate::diagnostics::WithCodecWarnings<StampResult>, StamperError> {
        // ── admission gate ──────────────────────────────────────────
        let d0 = HwpxDecoder::decode(base)
            .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Decode, &e)))?;
        let package = crate::patch::RawPackage::read(base)
            .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Decode, &e)))?;
        // 이것을 실패시키는 것: decode 뒤 공통 무결성 검사 호출 제거.
        package
            .ensure_editable()
            .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Decode, &e)))?;
        let mut encode_warnings = Vec::new();
        let specs = clean_text_hints(&package, specs, &mut encode_warnings);
        let text_plan = preflight_text(&d0.document, &specs)?;
        let cell_plan =
            CellApplyPlan { edits: Vec::new(), ignored: 0, skipped_guarded: Vec::new() };
        let e0 =
            match prepare_stamp(base, &d0, &package, &text_plan, &cell_plan, &mut encode_warnings)?
            {
                StampRoute::Complete(result) => {
                    let super::preserving::PreservedStamp { bytes, text: outcome, fields, .. } =
                        result;
                    let manifest = build_manifest(base, &bytes, &fields, &outcome)?;
                    return Ok(crate::diagnostics::WithCodecWarnings::new(
                        StampResult { bytes, manifest, outcome },
                        d0.warnings,
                        encode_warnings,
                    ));
                }
                StampRoute::Reencode(bytes) => bytes,
            };
        #[cfg(test)]
        super::preserving::REENCODE_APPLIES.with(|n| n.set(n.get() + 1));

        // ── apply on the admitted decode ────────────────────────────
        let HwpxDocument {
            source_maps: _,
            source_basis: _,
            mut document,
            style_store,
            image_store,
            warnings: decode_warnings,
        } = d0;
        let outcome = commit_text(&mut document, text_plan)?;
        let validated = document
            .validate()
            .map_err(|e| StamperError::Codec(CodecFailure::core(CodecStage::Validation, &e)))?;
        let (bytes, others) = encode_fail_closed(&validated, &style_store, &image_store)?;
        encode_warnings.extend(others);
        // Untouched paragraphs keep Hancom's line-layout cache (no full
        // document reflow/repagination in the renderer).
        let source = crate::layout_carry::cache_source(&validated, &style_store, &image_store)
            .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Encode, &e)))?;
        let (bytes, dropped) =
            crate::layout_carry::carry_line_segs(base, &e0, &bytes, &bytes, &source)
                .map_err(StamperError::Codec)?;
        encode_warnings.extend(dropped);

        // ── manifest from the OUTPUT (re-decode is the source of truth) ─
        let fields = HwpxFiller::list_fields(&bytes)
            .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Verification, &e)))?;
        let manifest = build_manifest(base, &bytes, &fields, &outcome)?;
        package
            .verify_reencoded_output(base, &bytes, validated.sections())
            .map_err(StamperError::Codec)?;
        Ok(crate::diagnostics::WithCodecWarnings::new(
            StampResult { bytes, manifest, outcome },
            decode_warnings,
            encode_warnings,
        ))
    }

    /// Stamps a v2 request (class-A text + class-B cells), all-or-nothing.
    ///
    /// Version and source-hash checks precede decoding and package checks,
    /// then cell preflight against the original document reserves names before
    /// text preflight. Safe source editing and admission/re-encoding fallback
    /// follow the same contract as [`HwpxStamper::stamp`]. All-ignore requests
    /// return the original bytes; every error returns no bytes.
    ///
    /// # Errors
    ///
    /// See [`StamperError`] — notably [`StamperError::SourceHashMismatch`],
    /// [`StamperError::CellStamp`], and [`StamperError::DeltaMismatch`].
    pub fn stamp_v2(base: &[u8], request: &StampRequestV2) -> Result<StampResultV2, StamperError> {
        Self::stamp_v2_with_diagnostics(base, request)
            .map(crate::diagnostics::WithCodecWarnings::into_value)
    }

    /// Stamps a v2 request, keeping both codec channels.
    ///
    /// Same bytes, manifest and outcome as [`HwpxStamper::stamp_v2`], which
    /// is a thin wrapper over this function. The contract for both channels
    /// is the one [`HwpxStamper::stamp_with_diagnostics`] documents. When v2
    /// re-encodes the document it also encodes and decodes for a fixed-point
    /// check; those diagnostics are likewise not reported, because that package
    /// is a discarded verification artefact rather than the result.
    ///
    /// # Errors
    ///
    /// See [`StamperError`] — notably [`StamperError::SourceHashMismatch`],
    /// [`StamperError::CellStamp`], and [`StamperError::DeltaMismatch`].
    pub fn stamp_v2_with_diagnostics(
        base: &[u8],
        request: &StampRequestV2,
    ) -> Result<crate::diagnostics::WithCodecWarnings<StampResultV2>, StamperError> {
        super::request::validate_schema_version(request.schema_version).map_err(|_| {
            StamperError::Codec(CodecFailure::hwpx(
                CodecStage::Validation,
                &crate::HwpxError::InvalidAttribute {
                    element: "stamp_request".into(),
                    attribute: "schema_version".into(),
                    value: request.schema_version.to_string(),
                },
            ))
        })?;
        // ── source-hash pinning (drift rejection) ───────────────────
        let actual = sha256_hex(base);
        if !actual.eq_ignore_ascii_case(&request.source_sha256) {
            return Err(StamperError::SourceHashMismatch {
                expected: request.source_sha256.clone(),
                actual,
            });
        }

        // ── admission gate (identical to v1) ────────────────────────
        let d0 = HwpxDecoder::decode(base)
            .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Decode, &e)))?;
        let package = crate::patch::RawPackage::read(base)
            .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Decode, &e)))?;
        // 이것을 실패시키는 것: decode 뒤 공통 무결성 검사 호출 제거.
        package
            .ensure_editable()
            .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Decode, &e)))?;
        let mut encode_warnings = Vec::new();
        let text_specs = clean_text_hints(&package, &request.text, &mut encode_warnings);
        let cell_specs =
            clean_cell_hints(&package, &d0.document, &request.cells, &mut encode_warnings);
        let reserved: HashSet<String> = request
            .text
            .iter()
            .filter_map(|s| match &s.action {
                StampAction::Field { name, .. } => Some(name.clone()),
                StampAction::Ignore => None,
            })
            .collect();
        let cell_plan = preflight_cells(&d0.document, &cell_specs, &reserved)?;
        let text_plan = preflight_text(&d0.document, &text_specs)?;
        let e0 =
            match prepare_stamp(base, &d0, &package, &text_plan, &cell_plan, &mut encode_warnings)?
            {
                StampRoute::Complete(result) => {
                    let super::preserving::PreservedStamp { bytes, text, cells, fields, .. } =
                        result;
                    let manifest = build_manifest_v2(base, &bytes, &fields, &text, &cells)?;
                    return Ok(crate::diagnostics::WithCodecWarnings::new(
                        StampResultV2 { bytes, manifest, outcome: StampOutcomeV2 { text, cells } },
                        d0.warnings,
                        encode_warnings,
                    ));
                }
                StampRoute::Reencode(bytes) => bytes,
            };
        #[cfg(test)]
        super::preserving::REENCODE_APPLIES.with(|n| n.set(n.get() + 1));
        let HwpxDocument {
            source_maps: _,
            source_basis: _,
            mut document,
            style_store,
            image_store,
            warnings: decode_warnings,
        } = d0;
        let text_outcome = commit_text(&mut document, text_plan)?;
        let text_only = HwpxDocument {
            source_maps: Vec::new(),
            source_basis: None,
            warnings: Vec::new(),
            document: document.clone(),
            style_store: style_store.clone(),
            image_store: image_store.clone(),
        };
        let cell_outcome = commit_cells(&mut document, cell_plan.clone());
        check_cell_outcome(&cell_plan, &cell_outcome)?;

        let validated = document
            .validate()
            .map_err(|e| StamperError::Codec(CodecFailure::core(CodecStage::Validation, &e)))?;
        let (bytes, others) = encode_fail_closed(&validated, &style_store, &image_store)?;
        encode_warnings.extend(others);
        // Untouched paragraphs keep Hancom's line-layout cache (no full
        // document reflow/repagination in the renderer).
        let source = crate::layout_carry::cache_source(&validated, &style_store, &image_store)
            .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Encode, &e)))?;
        let (bytes, dropped) =
            crate::layout_carry::carry_line_segs(base, &e0, &bytes, &bytes, &source)
                .map_err(StamperError::Codec)?;
        encode_warnings.extend(dropped);

        // ── post-encode verification on the re-decoded OUTPUT ───────
        let d2 = HwpxDecoder::decode(&bytes)
            .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Verification, &e)))?;
        verify_and_reverse_cells(&d2, &text_only, &cell_outcome)?;
        let e2 = encode_fixed_point(&d2)?;
        let d3 = HwpxDecoder::decode(&e2)
            .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Verification, &e)))?;
        verify_fixed_point(&d2, &d3)?;

        // ── v2 manifest from the OUTPUT ─────────────────────────────
        let fields = HwpxFiller::list_fields(&bytes)
            .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Verification, &e)))?;
        let manifest = build_manifest_v2(base, &bytes, &fields, &text_outcome, &cell_outcome)?;
        package
            .verify_reencoded_output(base, &bytes, validated.sections())
            .map_err(StamperError::Codec)?;
        Ok(crate::diagnostics::WithCodecWarnings::new(
            StampResultV2 {
                bytes,
                manifest,
                outcome: StampOutcomeV2 { text: text_outcome, cells: cell_outcome },
            },
            decode_warnings,
            encode_warnings,
        ))
    }
}

enum StampRoute {
    Complete(super::preserving::PreservedStamp),
    Reencode(Vec<u8>),
}
fn prepare_stamp(
    base: &[u8],
    decoded: &HwpxDocument,
    package: &crate::raw_package::RawPackage,
    text: &super::apply::TextApplyPlan,
    cells: &CellApplyPlan,
    warnings: &mut Vec<crate::EncodeWarning>,
) -> Result<StampRoute, StamperError> {
    if text.edits.is_empty() && cells.edits.is_empty() {
        warnings.clear();
        let inventory = hwpforge_core::field_inventory::FieldInventory::from_sections(
            decoded.document.sections(),
        );
        return Ok(StampRoute::Complete(super::preserving::PreservedStamp {
            bytes: base.to_vec(),
            text: StampOutcome {
                stamped: vec![],
                ignored: text.ignored,
                skipped_guarded: text.skipped_guarded.clone(),
            },
            cells: CellStampOutcome {
                stamped: vec![],
                ignored: cells.ignored,
                skipped_guarded: cells.skipped_guarded.clone(),
            },
            fields: crate::fill::fields_from_inventory(&inventory),
            warnings: vec![],
        }));
    }
    let reason = match super::preserving::plan(base, decoded, package, text, cells)? {
        super::preserving::PreserveDecision::Eligible(plan) => {
            let mut result = super::preserving::apply(base, decoded, package.clone(), plan)?;
            warnings.append(&mut result.warnings);
            return Ok(StampRoute::Complete(result));
        }
        super::preserving::PreserveDecision::Ineligible(reason) => reason,
    };
    run_admission(base, decoded).map(StampRoute::Reencode).map_err(|admission| {
        StamperError::PreservingStampRefused { admission: Box::new(admission), reason }
    })
}

pub(super) fn check_cell_outcome(
    plan: &CellApplyPlan,
    outcome: &CellStampOutcome,
) -> Result<(), StamperError> {
    let mut planned: Vec<_> =
        plan.edits.iter().map(|e| (e.table, e.at.row, e.at.col, e.name.as_str())).collect();
    let mut consumed: Vec<_> =
        outcome.stamped.iter().map(|e| (e.table, e.at.row, e.at.col, e.name.as_str())).collect();
    planned.sort_unstable();
    consumed.sort_unstable();
    if planned != consumed {
        return Err(StamperError::Invariant {
            detail: "cell commit addresses or count differ".into(),
        });
    }
    Ok(())
}

fn run_admission(base: &[u8], decoded: &HwpxDocument) -> Result<Vec<u8>, StamperError> {
    let bytes = encode_hwpx(decoded, EncodePurpose::Admission)?;
    let reread = HwpxDecoder::decode(&bytes)
        .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Admission, &e)))?;
    admission_compare(decoded, &reread)?;
    check_zip_carry(base, &bytes)?;
    reject_input_content_loss(&decoded.warnings)?;
    Ok(bytes)
}

/// The text specs with each caller-given hint cleaned of the characters XML
/// 1.0 cannot represent, one warning per cleaned hint (`field 'NAME' hint`).
/// The hint is the caller's text; the name is an identifier the output
/// manifest re-reads, so a name holding such a character is left to fail
/// there rather than be silently renamed. Invalid indices use an empty diagnostic
/// part; preflight rejects them before those warnings can reach the caller.
fn clean_text_hints(
    package: &crate::patch::RawPackage,
    specs: &[StampSpec],
    warnings: &mut Vec<crate::EncodeWarning>,
) -> Vec<StampSpec> {
    specs
        .iter()
        .map(|spec| {
            let mut spec = spec.clone();
            if let StampAction::Field { name, hint: Some(hint) } = &mut spec.action {
                *hint = super::clean_hint(
                    hint,
                    &package.section_path(spec.section).unwrap_or_default(),
                    &format!("field '{name}' hint"),
                    warnings,
                );
            }
            spec
        })
        .collect()
}

/// [`clean_text_hints`] for the v2 cell specs; the part is the section of
/// the targeted table (an ordinal preflight will reject falls back to
/// section 0 — its warning never reaches the caller).
fn clean_cell_hints(
    package: &crate::patch::RawPackage,
    document: &hwpforge_core::Document<hwpforge_core::Draft>,
    specs: &[CellStampSpec],
    warnings: &mut Vec<crate::EncodeWarning>,
) -> Vec<CellStampSpec> {
    let sections: Vec<usize> = crate::table_inventory::tables_in_document(document)
        .iter()
        .map(|entry| entry.section)
        .collect();
    specs
        .iter()
        .map(|spec| {
            let mut spec = spec.clone();
            if let CellStampAction::Field { name, hint } = &mut spec.action {
                let section = sections.get(spec.table).copied().unwrap_or(0);
                *hint = super::clean_hint(
                    hint,
                    &package.section_path(section).unwrap_or_default(),
                    &format!("field '{name}' hint"),
                    warnings,
                );
            }
            spec
        })
        .collect()
}

/// Verifies each stamped cell in the re-decoded output and reverses the
/// cell delta, comparing against the text-only reference round-trip.
///
/// Both sides of the comparison have been through exactly one
/// encode→decode, so codec normalization cancels and any residual
/// difference is a real stamping defect.
fn verify_and_reverse_cells(
    d2: &HwpxDocument,
    text_only: &HwpxDocument,
    cells: &CellStampOutcome,
) -> Result<(), StamperError> {
    let mut reverted = d2.document.clone();
    let mut pending: std::collections::HashMap<usize, Vec<&super::apply_cells::CellStampedField>> =
        std::collections::HashMap::new();
    for stamped in &cells.stamped {
        pending.entry(stamped.table).or_default().push(stamped);
    }
    let mut failure: Option<StamperError> = None;
    for_each_table_mut(&mut reverted, &mut |ordinal, table| {
        let Some(edits) = pending.remove(&ordinal) else {
            return;
        };
        if failure.is_some() {
            return;
        }
        let Ok(grid) = hwpforge_core::table::grid::TableGrid::from_table(table) else {
            failure = Some(StamperError::DeltaMismatch {
                stage: "stamped_cell".to_string(),
                detail: format!("table {ordinal}: output grid invalid"),
            });
            return;
        };
        for stamped in edits {
            let Some(anchor) = grid.resolve(stamped.at).copied() else {
                failure = Some(stamped_cell_failure(stamped, "cell missing from output grid"));
                return;
            };
            let cell = &mut table.rows[anchor.row_idx].cells[anchor.cell_idx];
            let Some(run) = cell.paragraphs.first_mut().and_then(|p| p.runs.first_mut()) else {
                failure = Some(stamped_cell_failure(stamped, "cell has no runs in output"));
                return;
            };
            let is_expected = matches!(
                &run.content,
                RunContent::Control(control) if matches!(
                    control.as_ref(),
                    Control::Field { name: Some(name), .. } if *name == stamped.name
                )
            );
            if !is_expected {
                failure = Some(stamped_cell_failure(stamped, "expected named ClickHere not found"));
                return;
            }
            *run = Run::text(&stamped.original_text, run.char_shape_id);
        }
    });
    if let Some(err) = failure {
        return Err(err);
    }

    let reverted = HwpxDocument {
        source_maps: Vec::new(),
        source_basis: None,
        warnings: Vec::new(),
        document: reverted,
        style_store: d2.style_store.clone(),
        image_store: d2.image_store.clone(),
    };
    // Reference: the text-only document after ONE encode→decode round trip.
    let reference_bytes = encode_reference(text_only)?;
    let reference = HwpxDecoder::decode(&reference_bytes)
        .map_err(|e| StamperError::Codec(CodecFailure::hwpx(CodecStage::Verification, &e)))?;
    delta_compare(&reverted, &reference).map_err(|e| StamperError::DeltaMismatch {
        stage: "reverse_delta".to_string(),
        detail: e.to_string(),
    })
}

// Keep each production purpose at a directly testable boundary.
fn encode_fixed_point(document: &HwpxDocument) -> Result<Vec<u8>, StamperError> {
    encode_hwpx(document, EncodePurpose::Verification)
}

fn encode_reference(document: &HwpxDocument) -> Result<Vec<u8>, StamperError> {
    encode_hwpx(document, EncodePurpose::Verification)
}

fn stamped_cell_failure(
    stamped: &super::apply_cells::CellStampedField,
    detail: &str,
) -> StamperError {
    StamperError::DeltaMismatch {
        stage: "stamped_cell".to_string(),
        detail: format!(
            "table {} ({},{}) field {:?}: {detail}",
            stamped.table, stamped.at.row, stamped.at.col, stamped.name
        ),
    }
}

/// Result of [`HwpxStamper::plan_bytes_v2`]: both candidate classes plus
/// the source hash the approval map must pin.
#[derive(Debug, Clone, Serialize)]
pub struct StampPlanV2 {
    /// The map schema version this plan feeds
    /// ([`super::request::STAMP_MAP_VERSION`]).
    pub schema_version: u32,
    /// SHA-256 (hex) of the input bytes — copy into the v2 map verbatim.
    pub source_sha256: String,
    /// Class-A text candidates (same shape as [`HwpxStamper::plan_bytes`]).
    pub text: Vec<StampCandidate>,
    /// Class-B cell candidates.
    pub cells: Vec<super::cells::CellStampCandidate>,
    /// Tables excluded from cell detection (invalid grid) — explicit
    /// incomplete-coverage diagnostics.
    pub skipped_tables: Vec<super::cells::SkippedTable>,
}

/// Result of a successful [`HwpxStamper::stamp_v2`].
///
/// 의미 손상 인코드 경고(누락 그림 자산 등)는 결과에 실리는 대신
/// [`StamperError::SemanticLoss`] 으로 **fail-closed** 된다 (`encode_fail_closed`).
#[derive(Debug)]
pub struct StampResultV2 {
    /// The stamped `.hwpx` bytes.
    pub bytes: Vec<u8>,
    /// The v2 manifest describing every field in the output.
    pub manifest: StampManifestV2,
    /// Apply-phase outcomes for both classes.
    pub outcome: StampOutcomeV2,
}

/// Combined apply outcome of a v2 stamp.
#[derive(Debug)]
pub struct StampOutcomeV2 {
    /// Class-A text outcome.
    pub text: StampOutcome,
    /// Class-B cell outcome.
    pub cells: CellStampOutcome,
}

/// Machine-readable v2 inventory of the stamped output.
///
/// Same invariant as v1: `fields[*]` (minus `stamp`) is the re-decoded
/// OUTPUT's `list_fields` result verbatim.
#[derive(Debug, Clone, Serialize)]
pub struct StampManifestV2 {
    /// Manifest schema version ([`STAMP_MANIFEST_V2_VERSION`]).
    pub schema_version: u32,
    /// SHA-256 (hex) of the input bytes.
    pub source_sha256: String,
    /// SHA-256 (hex) of the output bytes.
    pub output_sha256: String,
    /// Every ClickHere field in the output document, in document order.
    pub fields: Vec<ManifestFieldV2>,
}

/// One field in the v2 output inventory.
#[derive(Debug, Clone, Serialize)]
pub struct ManifestFieldV2 {
    /// The field as `list_fields` reports it.
    #[serde(flatten)]
    pub field: FieldInfo,
    /// Stamping provenance — present only for fields this stamp created.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stamp: Option<StampOriginV2>,
}

/// Provenance of a v2-stamped field, tagged by origin class.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StampOriginV2 {
    /// Class-A: promoted from an inline text marker.
    Text {
        /// Detector id (`builtin:checkbox`, …).
        pattern: String,
        /// Original marker text the field replaced.
        marker: String,
        /// Pre-stamp semantic path (addresses the ORIGINAL document).
        source_location: String,
        /// UTF-8 byte span of the marker within the original slot text.
        span: (usize, usize),
    },
    /// Class-B: promoted from a stampable empty table cell.
    Cell {
        /// Table ordinal (shared inventory DFS pre-order).
        table: usize,
        /// Anchor coordinate of the stamped cell.
        at: GridCoord,
        /// The approved label claim (`None` = explicit orphan).
        #[serde(skip_serializing_if = "Option::is_none")]
        label: Option<CellLabelClaim>,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum EncodePurpose {
    Admission,
    Output,
    Verification,
}

pub(crate) fn encode_hwpx(
    doc: &HwpxDocument,
    purpose: EncodePurpose,
) -> Result<Vec<u8>, StamperError> {
    let (validation, encoding) = match purpose {
        EncodePurpose::Admission => (CodecStage::Admission, CodecStage::Admission),
        EncodePurpose::Output => (CodecStage::Validation, CodecStage::Encode),
        EncodePurpose::Verification => (CodecStage::Verification, CodecStage::Verification),
    };
    let validated = doc
        .document
        .clone()
        .validate()
        .map_err(|e| StamperError::Codec(CodecFailure::core(validation, &e)))?;
    HwpxEncoder::encode(&validated, &doc.style_store, &doc.image_store)
        .map_err(|e| StamperError::Codec(CodecFailure::hwpx(encoding, &e)))
}

/// Refuses an input whose decode reported lost content
/// ([`DecodeWarning::is_content_loss`](crate::DecodeWarning::is_content_loss)).
///
/// The editors regenerate the whole package from the decode, so they would
/// write that loss into their output. The no-op admission round trip cannot
/// see it: both of its decodes lose the same thing. The first such warning is
/// named in the error.
pub(crate) fn reject_input_content_loss(
    warnings: &[crate::DecodeWarning],
) -> Result<(), StamperError> {
    match warnings.iter().find(|w| w.is_content_loss()) {
        Some(crate::DecodeWarning::ContentLost { part, path, kind, .. }) => {
            Err(StamperError::NotRoundTripSafe {
                component: format!("input decode: CONTENT_LOST {kind}"),
                diff_path: format!("{part}:{path}"),
            })
        }
        Some(other) => Err(StamperError::NotRoundTripSafe {
            component: format!("input decode: {}", other.code()),
            diff_path: other.location().unwrap_or_default(),
        }),
        None => Ok(()),
    }
}

/// Preserving editors cannot change the base document's layout interpretation.
pub(crate) fn compare_layout_profile(
    a: hwpforge_core::LayoutProfile,
    b: hwpforge_core::LayoutProfile,
) -> Result<(), StamperError> {
    if a != b {
        return Err(StamperError::NotRoundTripSafe {
            component: "document".into(),
            diff_path: "/layout_profile".into(),
        });
    }
    Ok(())
}

/// The no-op round-trip check that admits an input: shapes may differ by
/// what HWPX storage does to their exact Core values (within 2 HWPUNIT, see
/// [`align_equivalent_shapes`]).
pub(crate) fn admission_compare(a: &HwpxDocument, b: &HwpxDocument) -> Result<(), StamperError> {
    compare_layout_profile(a.document.layout_profile(), b.document.layout_profile())?;
    compare_documents(a, b, true)
}

/// The output is a fixed point: one more round trip changes nothing beyond
/// what HWPX storage does to exact shape values. `d3` has been through one
/// round trip more than `d2`, so that storage effect does not cancel (a
/// 2,000,000-wide box at 30° loses a unit of width per trip to six-digit
/// coefficients) — the admission tolerance applies, not the exact delta
/// comparison.
fn verify_fixed_point(d2: &HwpxDocument, d3: &HwpxDocument) -> Result<(), StamperError> {
    admission_compare(d2, d3).map_err(|e| StamperError::DeltaMismatch {
        stage: "fixed_point".to_string(),
        detail: e.to_string(),
    })
}

/// The edit-delta check: both sides have been through the same number of
/// round trips, so shapes must match exactly — an edit that moved an
/// unrelated shape by one unit is caught.
pub(crate) fn delta_compare(a: &HwpxDocument, b: &HwpxDocument) -> Result<(), StamperError> {
    compare_documents(a, b, false)
}

fn compare_documents(
    a: &HwpxDocument,
    b: &HwpxDocument,
    shape_tolerance: bool,
) -> Result<(), StamperError> {
    // 캐시 정규화 비교: 줄 조판 캐시(layout_cache)는 Hancom 이 저장한 렌더
    // 캐시라 원본(보유)과 우리 재인코드 산출물(미보유)이 당연히 다르다.
    // 문서 의미 동등성 판정에서 제외하기 위해 양쪽 사본에서 제거 후 비교한다.
    let mut doc_a = a.document.clone();
    let mut doc_b = b.document.clone();
    doc_a.strip_layout_caches();
    doc_b.strip_layout_caches();
    // 이것을 실패시키는 것: 대응표가 다른 문서에도 Core 동등성만 적용.
    if a.style_store.style_positions != b.style_store.style_positions || doc_a != doc_b {
        // A shape's exact Core value need not survive HWPX storage digit for
        // digit (whole-degree angles, integer sizes): a shape that lands
        // within the exactness tolerance of where it was is the same shape.
        let mut va = serde_json::to_value(&doc_a).unwrap_or(serde_json::Value::Null);
        let mut vb = serde_json::to_value(&doc_b).unwrap_or(serde_json::Value::Null);
        a.style_store.project_style_references(&mut va).map_err(|e| {
            StamperError::NotRoundTripSafe {
                component: "document".into(),
                diff_path: e.to_string(),
            }
        })?;
        b.style_store.project_style_references(&mut vb).map_err(|e| {
            StamperError::NotRoundTripSafe {
                component: "document".into(),
                diff_path: e.to_string(),
            }
        })?;
        if shape_tolerance {
            align_equivalent_shapes(&va, &mut vb);
        }
        if va != vb {
            return Err(StamperError::NotRoundTripSafe {
                component: "document".to_string(),
                diff_path: first_diff_path(&va, &vb),
            });
        }
    }
    if !a.style_store.same_definitions(&b.style_store) {
        return Err(StamperError::NotRoundTripSafe {
            component: "style_store".to_string(),
            diff_path: first_diff_path(&a.style_store, &b.style_store),
        });
    }
    if a.image_store != b.image_store {
        return Err(StamperError::NotRoundTripSafe {
            component: "image_store".to_string(),
            diff_path: "(image payloads)".to_string(),
        });
    }
    Ok(())
}

/// Shape kinds whose geometry is compared within tolerance.
const SHAPE_KINDS: [&str; 9] =
    ["TextBox", "Rect", "Ellipse", "Arc", "Polygon", "Curve", "ConnectLine", "Line", "Group"];

/// Walks two serialized documents in step and, wherever both hold the same
/// kind of shape at the same place whose box corners and defining points lie
/// within 2 HWPUNIT of each other (each in its own parent's coordinates),
/// copies `a`'s geometry fields into `b` — so only a real difference is left
/// for the equality check. Everything else about the shapes must still match.
fn align_equivalent_shapes(a: &serde_json::Value, b: &mut serde_json::Value) {
    align_values(a, b, None);
}

/// `group`: when `a`/`b` are direct elements of a group's `children`, the
/// top-left corner of that group on each side, in the outermost frame both
/// documents share (captured before the group itself was aligned), so
/// shapes are compared where they actually land — a group 2 units off and
/// a child 2 units off within it are 4 units off, not 2 twice.
fn align_values(a: &serde_json::Value, b: &mut serde_json::Value, group: Option<Origins>) {
    use serde_json::Value;
    let one_shape = |v: &Value| match v {
        Value::Object(m) if m.len() == 1 => {
            m.keys().next().filter(|k| SHAPE_KINDS.contains(&k.as_str())).cloned()
        }
        _ => None,
    };
    let mut child_origins = None;
    let shape = match (one_shape(a), one_shape(b)) {
        (Some(ka), Some(kb)) if ka == kb => {
            let base = group.unwrap_or(((0.0, 0.0), (0.0, 0.0)));
            if let (Ok(ca), Ok(cb)) = (
                serde_json::from_value::<Control>(a.clone()),
                serde_json::from_value::<Control>(b.clone()),
            ) {
                let (xa, ya) = shape_offset(&ca);
                let (xb, yb) = shape_offset(&cb);
                child_origins = Some((
                    (base.0 .0 + f64::from(xa), base.0 .1 + f64::from(ya)),
                    (base.1 .0 + f64::from(xb), base.1 .1 + f64::from(yb)),
                ));
                align_shape(&ca, cb, b, base, group.is_some());
            }
            Some(ka)
        }
        _ => None,
    };
    match (a, b) {
        (Value::Object(ma), Value::Object(mb)) => {
            for (k, va) in ma {
                let Some(vb) = mb.get_mut(k) else { continue };
                // Inside `{"Group": {...}}`, the elements of `children` are
                // group children; everything else is not.
                if shape.as_deref() == Some("Group") {
                    if let (Value::Object(ga), Value::Object(gb)) = (va, vb) {
                        for (gk, gva) in ga {
                            let Some(gvb) = gb.get_mut(gk) else { continue };
                            match (gk.as_str(), gva, gvb) {
                                ("children", Value::Array(ca), Value::Array(cb))
                                    if ca.len() == cb.len() =>
                                {
                                    for (ea, eb) in ca.iter().zip(cb.iter_mut()) {
                                        align_values(ea, eb, child_origins);
                                    }
                                }
                                (_, gva, gvb) => align_values(gva, gvb, None),
                            }
                        }
                    }
                    continue;
                }
                align_values(va, vb, None);
            }
        }
        (Value::Array(va), Value::Array(vb)) if va.len() == vb.len() => {
            for (ea, eb) in va.iter().zip(vb.iter_mut()) {
                align_values(ea, eb, None);
            }
        }
        _ => {}
    }
}

/// The parent group's corner on side `a` and on side `b`.
type Origins = ((f64, f64), (f64, f64));

/// Replaces `b` (one serialized shape control, `cb` decoded) with `cb`
/// carrying `ca`'s geometry when the two land within tolerance of each
/// other, each placed from its own parent corner (`origins`).
fn align_shape(
    ca: &Control,
    cb: Control,
    b: &mut serde_json::Value,
    origins: Origins,
    group_child: bool,
) {
    if !same_place(ca, &cb, origins, group_child) {
        return;
    }
    let aligned = with_geometry_of(cb, ca, group_child);
    if let Ok(v) = serde_json::to_value(&aligned) {
        *b = v;
    }
}

/// Where a shape's box corners and defining points land in its parent's
/// coordinates (exact Core definition).
fn placed_points(c: &Control, group_child: bool) -> Option<Vec<(f64, f64)>> {
    use hwpforge_core::control::geometry::{emitted_corners, local_transform, EmissionPolicy};
    let exact = EmissionPolicy::exact();
    let image_fill = match c {
        Control::TextBox { style, .. }
        | Control::Rect { style, .. }
        | Control::Ellipse { style, .. }
        | Control::Arc { style, .. }
        | Control::Polygon { style, .. }
        | Control::Curve { style, .. }
        | Control::Line { style, .. }
        | Control::ConnectLine { style, .. } => matches!(
            style.as_ref().and_then(|s| s.fill.as_ref()),
            Some(hwpforge_core::control::Fill::Image { .. })
        ),
        _ => false,
    };
    // 이것을 실패시키는 것: 보존한 O 정의점을 D/O 없이 비교하여 정상 stamp 거부.
    if group_child && image_fill {
        let frame = hwpforge_core::control::geometry::group_child_frame_plan(c, &exact)?;
        let (x, y) = shape_offset(c);
        return Some(
            frame
                .stored_positions()
                .iter()
                .map(|p| (p.0 + f64::from(x), p.1 + f64::from(y)))
                .collect(),
        );
    }
    let mut out = emitted_corners(c, &exact)?.to_vec();
    let l = local_transform(c, &exact)?;
    let (x, y) = shape_offset(c);
    out.extend(defining_points(c).iter().map(|p| {
        let (px, py) = l.apply((f64::from(p.x), f64::from(p.y)));
        (px + f64::from(x), py + f64::from(y))
    }));
    Some(out)
}

fn same_place(
    a: &Control,
    b: &Control,
    ((oax, oay), (obx, oby)): Origins,
    group_child: bool,
) -> bool {
    if std::mem::discriminant(a) != std::mem::discriminant(b) {
        return false;
    }
    match (placed_points(a, group_child), placed_points(b, group_child)) {
        (Some(pa), Some(pb)) if pa.len() == pb.len() => pa.iter().zip(&pb).all(|(p, q)| {
            ((p.0 + oax) - (q.0 + obx)).hypot((p.1 + oay) - (q.1 + oby))
                <= crate::decoder::group_geometry::EXACT_TOLERANCE
        }),
        _ => false,
    }
}

fn shape_offset(c: &Control) -> (i32, i32) {
    let placement = match c {
        Control::TextBox { placement, .. }
        | Control::Rect { placement, .. }
        | Control::Ellipse { placement, .. }
        | Control::Arc { placement, .. }
        | Control::Polygon { placement, .. }
        | Control::Curve { placement, .. }
        | Control::ConnectLine { placement, .. }
        | Control::Line { placement, .. }
        | Control::Group { placement, .. } => placement,
        _ => return (0, 0),
    };
    placement.as_ref().map_or((0, 0), |p| (p.horz_offset.as_i32(), p.vert_offset.as_i32()))
}

fn defining_points(c: &Control) -> Vec<hwpforge_core::control::ShapePoint> {
    hwpforge_core::control::geometry::defining_points(c)
}

/// `b` with `a`'s size, offset, rotation, flip and defining points (`a` and
/// `b` are the same kind). `group_child`: both are direct children of a
/// group, where a missing placement means offset zero.
fn with_geometry_of(mut b: Control, a: &Control, group_child: bool) -> Control {
    use hwpforge_core::control::ShapeStyle;
    type Geo<'c> = (
        Option<(&'c mut hwpforge_foundation::HwpUnit, &'c mut hwpforge_foundation::HwpUnit)>,
        Option<&'c mut Option<hwpforge_core::placement::ObjectPlacement>>,
        Option<&'c mut Option<ShapeStyle>>,
    );
    fn parts(c: &mut Control) -> Geo<'_> {
        match c {
            Control::TextBox { width, height, placement, style, .. }
            | Control::Rect { width, height, placement, style, .. }
            | Control::Ellipse { width, height, placement, style, .. }
            | Control::Arc { width, height, placement, style, .. }
            | Control::Polygon { width, height, placement, style, .. }
            | Control::Curve { width, height, placement, style, .. }
            | Control::ConnectLine { width, height, placement, style, .. }
            | Control::Line { width, height, placement, style, .. } => {
                (Some((width, height)), Some(placement), Some(style))
            }
            Control::Group { width, height, placement, .. } => {
                (Some((width, height)), Some(placement), None)
            }
            _ => (None, None, None),
        }
    }
    let mut a = a.clone();
    let points_a = defining_points(&a);
    {
        let (size_a, place_a, style_a) = parts(&mut a);
        let (size_b, place_b, style_b) = parts(&mut b);
        if let (Some((wa, ha)), Some((wb, hb))) = (size_a, size_b) {
            *wb = *wa;
            *hb = *ha;
        }
        if let (Some(pa), Some(pb)) = (place_a, place_b) {
            match (pa.as_ref(), pb.as_mut()) {
                (Some(p), Some(q))
                    if group_child
                        && p.z_order != 0
                        && p.z_order == q.z_order
                        && ((is_group_child_origin_form(p) && is_group_child_form(q))
                            || (is_group_child_form(p) && is_group_child_origin_form(q))) =>
                {
                    *pb = Some(p.clone());
                }
                (Some(pa), Some(pb)) => {
                    pb.horz_offset = pa.horz_offset;
                    pb.vert_offset = pa.vert_offset;
                }
                // A group child at its parent's corner has no placement; one
                // a unit or two away has the group-child form. Only that, and
                // only for a group's own children, may stand for a zero
                // offset: outside a group `None` is an inline shape, which
                // never equals a floating one.
                (None, Some(q)) if group_child && is_group_child_form(q) && q.z_order == 0 => {
                    *pb = None
                }
                (Some(p), None) if group_child && is_group_child_form(p) && p.z_order == 0 => {
                    *pb = Some(p.clone());
                }
                _ => {}
            }
        }
        if let (Some(sa), Some(sb)) = (style_a, style_b) {
            let (rotation, flip) = sa.as_ref().map_or((None, None), |s| (s.rotation, s.flip));
            let mut s = sb.take().unwrap_or_default();
            s.rotation = rotation;
            s.flip = flip;
            // A style that only held the rotation goes away with it.
            *sb = (sa.is_some() || s != ShapeStyle::default()).then_some(s);
        }
    }
    let mut pts = points_a.into_iter();
    for p in defining_points_mut(&mut b) {
        if let Some(q) = pts.next() {
            *p = q;
        }
    }
    b
}

/// An origin child with only a carried stacking order has the inline default form.
fn is_group_child_origin_form(p: &hwpforge_core::placement::ObjectPlacement) -> bool {
    p.clone().with_z_order(0) == hwpforge_core::placement::ObjectPlacement::legacy_inline_defaults()
}

/// The placement the group decoders give a child away from its parent's
/// corner (floating in front of text, paper-relative, overlap allowed).
fn is_group_child_form(p: &hwpforge_core::placement::ObjectPlacement) -> bool {
    use hwpforge_core::placement::{ObjectRelativeTo, ObjectTextFlow, ObjectTextWrap};
    p.text_wrap == ObjectTextWrap::InFrontOfText
        && p.text_flow == ObjectTextFlow::BothSides
        && !p.treat_as_char
        && !p.flow_with_text
        && p.allow_overlap
        && p.vert_rel_to == ObjectRelativeTo::Paper
        && p.horz_rel_to == ObjectRelativeTo::Paper
}

fn defining_points_mut(c: &mut Control) -> Vec<&mut hwpforge_core::control::ShapePoint> {
    match c {
        Control::Line { start, end, .. } => vec![start, end],
        Control::Ellipse { center, axis1, axis2, .. } => vec![center, axis1, axis2],
        Control::Arc {
            definition: hwpforge_core::control::ArcDefinition::AxisEndpoints,
            center,
            axis1,
            axis2,
            ..
        } => {
            vec![center, axis1, axis2]
        }
        Control::Arc { center, axis1, axis2, start1, end1, start2, end2, .. } => {
            vec![center, axis1, axis2, start1, end1, start2, end2]
        }
        Control::Polygon { vertices, .. } => vertices.iter_mut().collect(),
        Control::Curve { points, .. } => points.iter_mut().collect(),
        Control::ConnectLine { start, end, control_points, .. } => {
            let mut v = vec![start, end];
            v.extend(control_points.iter_mut());
            v
        }
        _ => Vec::new(),
    }
}

/// First differing JSON path between two serializable values.
pub(crate) fn first_diff_path<T: Serialize>(a: &T, b: &T) -> String {
    fn walk(a: &serde_json::Value, b: &serde_json::Value, path: &str) -> Option<String> {
        use serde_json::Value;
        match (a, b) {
            (Value::Object(ma), Value::Object(mb)) => {
                let mut keys: Vec<&String> = ma.keys().chain(mb.keys()).collect();
                keys.sort();
                keys.dedup();
                for k in keys {
                    let na = ma.get(k).unwrap_or(&Value::Null);
                    let nb = mb.get(k).unwrap_or(&Value::Null);
                    if let Some(p) = walk(na, nb, &format!("{path}.{k}")) {
                        return Some(p);
                    }
                }
                None
            }
            (Value::Array(va), Value::Array(vb)) => {
                if va.len() != vb.len() {
                    return Some(format!("{path} (len {} vs {})", va.len(), vb.len()));
                }
                for (i, (ea, eb)) in va.iter().zip(vb).enumerate() {
                    if let Some(p) = walk(ea, eb, &format!("{path}[{i}]")) {
                        return Some(p);
                    }
                }
                None
            }
            _ => (a != b).then(|| path.to_string()),
        }
    }
    let va = serde_json::to_value(a).unwrap_or(serde_json::Value::Null);
    let vb = serde_json::to_value(b).unwrap_or(serde_json::Value::Null);
    walk(&va, &vb, "$").unwrap_or_else(|| "(equal under serde projection)".to_string())
}

#[cfg(test)]
thread_local! { pub(crate) static ZIP_CARRY_CHECKS: std::cell::Cell<usize> = const {std::cell::Cell::new(0)}; }

/// Closed-world ZIP check: every input entry must exist in the re-encoded
/// package, or stamping would silently drop it.
pub(crate) fn check_zip_carry(base: &[u8], encoded: &[u8]) -> Result<(), StamperError> {
    #[cfg(test)]
    ZIP_CARRY_CHECKS.with(|c| c.set(c.get() + 1));
    let base_entries = zip_entry_names(base)
        .map_err(|e| StamperError::Codec(CodecFailure::core(CodecStage::Decode, &e)))?;
    let out_entries = zip_entry_names(encoded)
        .map_err(|e| StamperError::Codec(CodecFailure::core(CodecStage::Verification, &e)))?;
    let missing: Vec<String> =
        base_entries.into_iter().filter(|name| !out_entries.contains(name)).collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(StamperError::UncarriedZipEntries { entries: missing })
    }
}

fn zip_entry_names(bytes: &[u8]) -> hwpforge_core::CoreResult<Vec<String>> {
    let archive = hwpforge_core::zip_package::open_package(bytes, Default::default())?;
    let mut names = Vec::new();
    for index in 0..archive.entries().len() {
        let path = &archive.entries()[index].path;
        if !crate::raw_package::RawPackage::is_directory_placeholder(path, archive.is_opaque(index))
        {
            names.push(path.clone());
        }
    }
    Ok(names)
}

fn build_manifest(
    base: &[u8],
    output: &[u8],
    fields: &[FieldInfo],
    outcome: &StampOutcome,
) -> Result<StampManifest, StamperError> {
    let inventory = stamped_name_index(fields);
    for stamped in &outcome.stamped {
        crate::work::tick();
        check_stamped_name(&inventory, &stamped.name)?;
    }
    let stamped: HashMap<_, _> = outcome
        .stamped
        .iter()
        .map(|s| {
            crate::work::tick();
            (s.name.as_str(), s)
        })
        .collect();

    let fields = fields
        .iter()
        .map(|f| ManifestField {
            field: f.clone(),
            stamp: f.name.as_deref().and_then(|name| {
                stamped.get(name).map(|s| StampMeta {
                    pattern: format!("builtin:{}", s.pattern.id()),
                    marker: s.marker.clone(),
                    source_location: s.path.clone(),
                    span: (s.span.start, s.span.end),
                })
            }),
        })
        .collect();

    Ok(StampManifest {
        schema_version: STAMP_MANIFEST_VERSION,
        source_sha256: sha256_hex(base),
        output_sha256: sha256_hex(output),
        fields,
    })
}

fn stamped_name_index(fields: &[FieldInfo]) -> HashMap<&str, Vec<&FieldInfo>> {
    let mut index = HashMap::<_, Vec<_>>::new();
    for field in fields {
        crate::work::tick();
        if let Some(name) = field.name.as_deref() {
            index.entry(name).or_default().push(field);
        }
    }
    index
}
fn check_stamped_name(
    fields: &HashMap<&str, Vec<&FieldInfo>>,
    name: &str,
) -> Result<(), StamperError> {
    crate::work::tick();
    let matches = fields.get(name).map(Vec::as_slice).unwrap_or_default();
    match matches {
        [one] if one.fillable => Ok(()),
        [_] => Err(StamperError::ManifestInvariant {
            detail: format!("stamped field {name:?} is not fillable"),
        }),
        [] => Err(StamperError::ManifestInvariant {
            detail: format!("stamped field {name:?} missing from output"),
        }),
        _ => Err(StamperError::ManifestInvariant {
            detail: format!("stamped field {name:?} appears more than once"),
        }),
    }
}

fn build_manifest_v2(
    base: &[u8],
    output: &[u8],
    fields: &[FieldInfo],
    text: &StampOutcome,
    cells: &CellStampOutcome,
) -> Result<StampManifestV2, StamperError> {
    let inventory = stamped_name_index(fields);
    for stamped in &text.stamped {
        check_stamped_name(&inventory, &stamped.name)?;
    }
    for stamped in &cells.stamped {
        check_stamped_name(&inventory, &stamped.name)?;
    }

    let text_by_name: HashMap<_, _> = text
        .stamped
        .iter()
        .map(|s| {
            crate::work::tick();
            (s.name.as_str(), s)
        })
        .collect();
    let cells_by_name: HashMap<_, _> = cells
        .stamped
        .iter()
        .map(|s| {
            crate::work::tick();
            (s.name.as_str(), s)
        })
        .collect();
    let fields = fields
        .iter()
        .map(|f| ManifestFieldV2 {
            field: f.clone(),
            stamp: f.name.as_deref().and_then(|name| {
                if let Some(s) = text_by_name.get(name) {
                    return Some(StampOriginV2::Text {
                        pattern: format!("builtin:{}", s.pattern.id()),
                        marker: s.marker.clone(),
                        source_location: s.path.clone(),
                        span: (s.span.start, s.span.end),
                    });
                }
                cells_by_name.get(name).map(|s| StampOriginV2::Cell {
                    table: s.table,
                    at: s.at,
                    label: s.label.clone(),
                })
            }),
        })
        .collect();

    Ok(StampManifestV2 {
        schema_version: STAMP_MANIFEST_V2_VERSION,
        source_sha256: sha256_hex(base),
        output_sha256: sha256_hex(output),
        fields,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style_store::HwpxStyleStore;
    use hwpforge_core::image::ImageStore;
    use hwpforge_core::page::PageSettings;
    use hwpforge_core::run::Run;
    use hwpforge_core::{Document, Paragraph, Section};
    use hwpforge_foundation::{CharShapeIndex, ParaShapeIndex};

    // 이것을 실패시키는 것: 산문 적용 뒤에 칸 preflight 수행.
    #[test]
    fn label_claim_uses_pristine_text() {
        use hwpforge_core::table::grid::GridCoord;
        use hwpforge_core::table::{Table, TableCell, TableRow};
        use hwpforge_foundation::HwpUnit;
        let para = |text| {
            Paragraph::with_runs(
                vec![Run::text(text, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )
        };
        let table = Table::new(vec![TableRow::new(vec![
            TableCell::new(vec![para("( )")], HwpUnit::new(8000).unwrap()),
            TableCell::new(vec![para("")], HwpUnit::new(8000).unwrap()),
        ])]);
        let mut doc = doc_with_text("");
        doc.document.sections_mut()[0].paragraphs = vec![Paragraph::with_runs(
            vec![Run::table(table, CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )];
        let base = encode_hwpx(&doc, EncodePurpose::Admission).unwrap();
        let candidate = super::super::plan(&doc.document).remove(0);
        let request = StampRequestV2 {
            schema_version: 2,
            source_sha256: sha256_hex(&base),
            text: vec![StampSpec {
                section: candidate.section,
                path: candidate.path,
                span: candidate.span,
                marker: candidate.marker,
                action: StampAction::Field { name: "라벨".into(), hint: None },
            }],
            cells: vec![CellStampSpec {
                table: 0,
                at: GridCoord::new(0, 1),
                label: Some(CellLabelClaim { at: GridCoord::new(0, 0), text: "( )".into() }),
                action: CellStampAction::Field { name: "값".into(), hint: "안내".into() },
            }],
        };
        let result = HwpxStamper::stamp_v2(&base, &request).unwrap();
        assert_eq!(result.outcome.text.stamped[0].name, "라벨");
        assert_eq!(result.outcome.cells.stamped[0].name, "값");
    }

    // 이것을 실패시키는 것: 직접 호출의 schema_version 검사를 생략.
    #[test]
    fn direct_stamp_rejects_version_before_hash() {
        let request = StampRequestV2 {
            schema_version: 999,
            source_sha256: "wrong".into(),
            text: vec![],
            cells: vec![],
        };
        let StamperError::Codec(failure) = HwpxStamper::stamp_v2(&[], &request).unwrap_err() else {
            panic!("version must precede hash and decode")
        };
        assert_eq!(failure.stage, CodecStage::Validation);
        assert_eq!(failure.code, crate::HwpxErrorCode::InvalidAttribute);
        assert_eq!(failure.detail, "Invalid attribute 'schema_version' on <stamp_request>: '999'");
    }

    // 이것을 실패시키는 것: 비교 전 구역 선택 정규화, JSON의 생략과 null을 같은 값으로 판단.
    #[test]
    fn section_outline_selection_is_part_of_both_document_comparisons() {
        use hwpforge_foundation::NumberingIndex;
        for (left, right) in [
            (Some(NumberingIndex::new(1)), Some(NumberingIndex::new(0))),
            (None, Some(NumberingIndex::new(0))),
            (None, Some(NumberingIndex::new(1))),
        ] {
            let mut a = doc_with_text("plain");
            a.style_store.push_numbering(hwpforge_core::NumberingDef::default_outline());
            a.style_store.push_numbering(hwpforge_core::NumberingDef::default_outline());
            a.document.add_section(a.document.sections()[0].clone());
            a.document.sections_mut()[1].outline_numbering = left;
            let mut b = doc_with_text("plain");
            b.document = a.document.clone();
            b.style_store = a.style_store.clone();
            b.document.sections_mut()[1].outline_numbering = right;
            assert!(admission_compare(&a, &b).is_err());
            assert!(delta_compare(&a, &b).is_err());
        }
    }

    #[test]
    fn equal_core_requires_equal_reference_positions_for_fast_path() {
        // 이것을 실패시키는 것: 빠른 경로에서 대응표 비교를 제거.
        let mut a = doc_with_text("x");
        a.style_store.push_style(crate::HwpxStyle::new(0, "PARA", "a", "a", 0, 0, 0, 1042, 0));
        a.style_store.push_style(crate::HwpxStyle::new(1, "PARA", "b", "b", 0, 0, 0, 1042, 0));
        a.document.sections_mut()[0].paragraphs[0].style_ref =
            Some(hwpforge_foundation::StyleRef::new(0));
        let mut b = doc_with_text("x");
        b.document = a.document.clone();
        b.style_store = a.style_store.clone();
        delta_compare(&a, &b).unwrap();
        let mut value = serde_json::to_value(&b.style_store).unwrap();
        let count = b.style_store.style_count();
        value["style_positions"] = serde_json::json!((0..count).rev().collect::<Vec<_>>());
        b.style_store = serde_json::from_value(value).unwrap();
        assert!(
            matches!(delta_compare(&a, &b), Err(StamperError::NotRoundTripSafe { component, .. }) if component == "document")
        );
    }

    #[test]
    fn fixed_point_encode_failure_is_verification() {
        // 이것을 실패시키는 것: fixed-point 호출 목적을 Admission으로 변경.
        let mut doc = doc_with_text("x");
        doc.document = Document::new();
        assert!(matches!(
            encode_fixed_point(&doc),
            Err(StamperError::Codec(CodecFailure { stage: CodecStage::Verification, .. }))
        ));
    }

    #[test]
    fn reference_encode_failure_is_verification() {
        // 이것을 실패시키는 것: reference 호출 목적을 Admission으로 변경.
        let mut doc = doc_with_text("x");
        doc.document = Document::new();
        assert!(matches!(
            encode_reference(&doc),
            Err(StamperError::Codec(CodecFailure { stage: CodecStage::Verification, .. }))
        ));
    }

    #[test]
    fn encode_purpose_preserves_stage_leaf_and_detail() {
        // 이것을 실패시키는 것: 목적별 validate/encode stage 여섯 갈래를 각각 다른 stage로 변경.
        for (purpose, validation, encoding) in [
            (EncodePurpose::Admission, CodecStage::Admission, CodecStage::Admission),
            (EncodePurpose::Output, CodecStage::Validation, CodecStage::Encode),
            (EncodePurpose::Verification, CodecStage::Verification, CodecStage::Verification),
        ] {
            let mut doc = doc_with_text("x");
            doc.document = Document::new();
            let original = doc.document.clone().validate().unwrap_err();
            let StamperError::Codec(failure) = encode_hwpx(&doc, purpose).unwrap_err() else {
                panic!("codec")
            };
            assert_eq!(
                failure,
                CodecFailure {
                    stage: validation,
                    code: crate::HwpxErrorCode::Core,
                    detail: original.to_string()
                }
            );

            let mut doc = doc_with_text("x");
            doc.style_store.char_shape_mut(CharShapeIndex::new(0)).unwrap().border_fill_id =
                Some(999);
            let original = HwpxEncoder::encode(
                &doc.document.clone().validate().unwrap(),
                &doc.style_store,
                &doc.image_store,
            )
            .unwrap_err();
            let StamperError::Codec(failure) = encode_hwpx(&doc, purpose).unwrap_err() else {
                panic!("codec")
            };
            assert_eq!(
                failure,
                CodecFailure {
                    stage: encoding,
                    code: original.code(),
                    detail: original.to_string()
                }
            );
        }
    }

    #[test]
    fn zip_reads_keep_input_and_artifact_stages() {
        // 이것을 실패시키는 것: 원본 ZIP Decode 또는 산출물 ZIP Verification을 Admission으로 변경.
        // 이것을 실패시키는 것: 원래 Core 오류를 HwpxError로 한 번 더 감싸 detail에 접두 추가.
        let good = encode_hwpx(&doc_with_text("x"), EncodePurpose::Output).unwrap();
        for (base, output, stage) in [
            (b"bad".as_slice(), good.as_slice(), CodecStage::Decode),
            (good.as_slice(), b"bad".as_slice(), CodecStage::Verification),
        ] {
            let original =
                hwpforge_core::zip_package::open_package(b"bad", Default::default()).err().unwrap();
            let StamperError::Codec(failure) = check_zip_carry(base, output).unwrap_err() else {
                panic!("codec")
            };
            assert_eq!(
                failure,
                CodecFailure {
                    stage,
                    code: crate::HwpxErrorCode::Core,
                    detail: original.to_string()
                }
            );
        }
    }

    // 이것을 실패시키는 것: 이름 열거에서 일반 payload를 다시 읽거나,
    // Core의 opaque 분류 없이 slash만으로 내용 있는 디렉터리를 생략.
    #[test]
    fn zip_names_reuse_core_classification_without_reading_file_payloads() {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, data) in
            [("asset", b"payload".as_slice()), ("Empty/", b""), ("Full/", b"x"), ("Alias/./", b"")]
        {
            zip.start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
            zip.write_all(data).unwrap();
        }
        let mut bytes = zip.finish().unwrap().into_inner();
        let at = bytes.windows(7).position(|w| w == b"payload").unwrap();
        bytes[at] ^= 1;
        let mut package =
            hwpforge_core::zip_package::open_package(&bytes, Default::default()).unwrap();
        assert!(package.read(0).is_err(), "the file payload has a bad CRC");
        assert_eq!(super::zip_entry_names(&bytes).unwrap(), ["asset", "Full/", "Alias/./"]);
    }

    /// 이것을 실패시키는 것: stamp의 ZIP 목록 읽기가 공용 이름 검사를 우회하기.
    #[test]
    fn stamp_rejects_parent_part() {
        // 이것을 실패시키는 것: zip_entry_names가 이름 검사 전 빈 목록으로 조기 성공.
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file("Contents/../unused.xml", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"x").unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        assert!(
            matches!(super::zip_entry_names(&bytes), Err(hwpforge_core::CoreError::InvalidStructure { reason, .. })
            if reason.contains("invalid package part name 'Contents/../unused.xml'"))
        );
    }

    fn doc_with_text(text: &str) -> HwpxDocument {
        let mut doc = Document::new();
        doc.add_section(Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::text(text, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::default(),
        ));
        HwpxDocument {
            source_maps: Vec::new(),
            source_basis: None,
            warnings: Vec::new(),
            document: doc,
            style_store: {
                // 이것을 실패시키는 것: 합성 fixture의 원본 charPr/paraPr 0 정의 누락.
                let mut store = HwpxStyleStore::with_default_fonts("함초롬돋움");
                store.push_char_shape(crate::HwpxCharShape::default());
                store.push_para_shape(crate::HwpxParaShape::default());
                store
            },
            image_store: ImageStore::new(),
        }
    }

    #[test]
    fn admission_rejects_layout_profile_mismatch_with_stable_path() {
        // 이것을 실패시키는 것: 프로필 관문 제거 또는 일반 JSON diff 경로로 대체.
        let error = compare_layout_profile(
            hwpforge_core::LayoutProfile::Hancom,
            hwpforge_core::LayoutProfile::WordCompatible,
        )
        .unwrap_err();
        assert!(
            matches!(error, StamperError::NotRoundTripSafe { component, diff_path } if component == "document" && diff_path == "/layout_profile")
        );
    }

    #[test]
    fn admission_accepts_identical_documents() {
        let a = doc_with_text("같음");
        let b = doc_with_text("같음");
        assert!(admission_compare(&a, &b).is_ok());
    }

    fn shape_package(image_fill: bool) -> Vec<u8> {
        use hwpforge_core::control::{Fill, GroupChild, ShapeStyle};
        use hwpforge_core::placement::{ObjectPlacement, ObjectRelativeTo, ObjectTextWrap};
        use hwpforge_foundation::{HwpUnit, ImageFillMode};
        let u = |v| HwpUnit::new(v).unwrap();
        let at = || {
            ObjectPlacement::new(
                ObjectTextWrap::InFrontOfText,
                ObjectRelativeTo::Paper,
                ObjectRelativeTo::Paper,
            )
            .with_allow_overlap(true)
            .with_horz_offset(u(100))
            .with_vert_offset(u(100))
        };
        let mut rect = Control::rect(u(2_000_000), u(10_000)).unwrap();
        if let Control::Rect { placement, style, .. } = &mut rect {
            *placement = Some(at());
            *style = Some(ShapeStyle {
                rotation: Some(30.0),
                line_width: Some(10),
                fill: image_fill.then(|| Fill::Image {
                    image_id: "BinData/brush.png".into(),
                    mode: ImageFillMode::Tile,
                }),
                ..Default::default()
            });
        }
        let group = Control::Group {
            children: vec![GroupChild::Shape(rect)],
            width: u(1_740_000),
            height: u(1_010_000),
            frame: Default::default(),
            placement: Some(at()),
            inst_id: None,
        };
        let mut doc = doc_with_text("shape tolerance");
        doc.document.sections_mut()[0].paragraphs[0]
            .runs
            .push(Run::control(group, CharShapeIndex::new(0)));
        if image_fill {
            doc.image_store.insert(
                "BinData/brush.png",
                include_bytes!("../../../../assets/mascot-main.png").to_vec(),
            );
        }
        encode_hwpx(&doc, EncodePurpose::Admission).unwrap()
    }

    /// `decode(bytes)` and the document of `decode(encode(decode(bytes)))`
    /// with the first decode's stores; only the document is under test here.
    fn no_op_round_trip(bytes: &[u8]) -> (HwpxDocument, HwpxDocument) {
        let d0 = HwpxDecoder::decode(bytes).unwrap();
        let d1 = HwpxDecoder::decode(&encode_hwpx(&d0, EncodePurpose::Admission).unwrap()).unwrap();
        let d1 = HwpxDocument {
            source_maps: Vec::new(),
            source_basis: None,
            warnings: Vec::new(),
            document: d1.document,
            style_store: d0.style_store.clone(),
            image_store: d0.image_store.clone(),
        };
        (d0, d1)
    }

    fn first_group_shapes_mut(doc: &mut HwpxDocument) -> impl Iterator<Item = &mut Control> {
        doc.document
            .sections_mut()
            .iter_mut()
            .flat_map(|s| s.paragraphs.iter_mut())
            .flat_map(|p| p.runs.iter_mut())
            .find_map(|r| match &mut r.content {
                RunContent::Control(c) => match c.as_mut() {
                    Control::Group { children, .. } => Some(children),
                    _ => None,
                },
                _ => None,
            })
            .expect("a group")
            .iter_mut()
            .filter_map(|c| match c {
                hwpforge_core::control::GroupChild::Shape(c) => Some(c),
                _ => None,
            })
    }

    /// A fractional rotation passes through the encoder's six-digit matrix,
    /// leaving a small real decode/encode/decode drift within two HWPUNIT.
    ///
    /// 이것을 실패시키는 것: 도형 기하를 허용 오차 없이 완전 일치로 비교하는 것
    /// (`align_equivalent_shapes` 호출 삭제).
    #[test]
    // 이것을 실패시키는 것: 허용 오차 밖으로 자식 이동 (실제 음성 대조 실행).
    fn admission_accepts_a_shape_within_the_tolerance() {
        let (d0, d1) = no_op_round_trip(&shape_package(false));
        let mut a = d0.document.clone();
        let mut b = d1.document.clone();
        a.strip_layout_caches();
        b.strip_layout_caches();
        assert_ne!(a, b, "the oracle: the exact Core values differ after the round trip");
        admission_compare(&d0, &d1).unwrap();
    }

    /// A child moved 3 HWPUNIT is a different shape; a child given another
    /// size likewise. Both are still refused.
    ///
    /// 이것을 실패시키는 것: 허용 오차를 무한으로 두는 것, 또는 기하 외 필드까지
    /// 덮어써서 비교하는 것.
    #[test]
    // 이것을 실패시키는 것: 거부를 유발하는 3단위 이동 제거 (실제 음성 대조 실행).
    fn admission_refuses_a_shape_beyond_the_tolerance() {
        let bytes = shape_package(false);
        let (d0, _) = no_op_round_trip(&bytes);
        let mut moved = no_op_round_trip(&bytes).1;
        if let Some(Control::Rect { placement: Some(p), .. }) =
            first_group_shapes_mut(&mut moved).find(|c| c.is_rect())
        {
            p.horz_offset = hwpforge_foundation::HwpUnit::new(p.horz_offset.as_i32() + 3).unwrap();
        } else {
            panic!("a floating rect child");
        }
        assert!(admission_compare(&d0, &moved).is_err());

        let mut recoloured = no_op_round_trip(&bytes).1;
        if let Some(Control::Rect { style: Some(s), .. }) =
            first_group_shapes_mut(&mut recoloured).find(|c| c.is_rect())
        {
            s.line_width = Some(s.line_width.unwrap_or(0) + 100);
        } else {
            panic!("a styled rect child");
        }
        assert!(admission_compare(&d0, &recoloured).is_err());
    }

    /// 이것을 실패시키는 것: 그림 채우기 자식 정의점 비교에서 D/O 생략,
    /// 동일 모서리를 이유로 브러시 O까지 정규화하여 변경을 무시하기.
    #[test]
    // 이것을 실패시키는 것: 회전 차이를 제거해 동일 표시점 비교 (실제 음성 대조 실행).
    fn image_fill_admission_compares_displayed_points_but_keeps_brush_box() {
        use hwpforge_core::control::{Fill, GroupChild, ShapeStyle};
        use hwpforge_foundation::{HwpUnit, ImageFillMode, Size};
        let (d0, d1) = no_op_round_trip(&shape_package(true));
        admission_compare(&d0, &d1).unwrap();
        let u = |v| HwpUnit::new(v).unwrap();
        let shape = |angle| {
            let mut c = Control::ellipse(u(100_000_000), u(100_000_000));
            c.resize(u(1000), u(1000));
            if let Control::Ellipse { style, .. } = &mut c {
                *style = Some(ShapeStyle {
                    rotation: Some(angle),
                    fill: Some(Fill::Image {
                        image_id: "BinData/brush".into(),
                        mode: ImageFillMode::Tile,
                    }),
                    ..Default::default()
                });
            }
            c
        };
        let group = |c| Control::Group {
            children: vec![GroupChild::Shape(c)],
            width: u(2000),
            height: u(2000),
            frame: Default::default(),
            placement: None,
            inst_id: None,
        };
        let a = serde_json::to_value(group(shape(30.00001))).unwrap();
        let mut b = serde_json::to_value(group(shape(30.))).unwrap();
        assert_ne!(a, b);
        align_equivalent_shapes(&a, &mut b);
        assert_eq!(
            a, b,
            "displayed error is below 2 although unscaled O points differ by more than 2"
        );
        // 이것을 실패시키는 것: 자식 손실을 그룹 fallback에서 분리한 뒤
        // stamp가 30.4°→30°의 실제 손실까지 동등한 기하로 승인하기.
        assert!(!same_place(&shape(30.4), &shape(30.), ((0., 0.), (0., 0.)), true));
        let fractional = serde_json::to_value(group(shape(30.4))).unwrap();
        let mut rounded = serde_json::to_value(group(shape(30.))).unwrap();
        align_equivalent_shapes(&fractional, &mut rounded);
        assert_ne!(fractional, rounded);
        let mut changed = shape(30.);
        changed.frame_mut().unwrap().original_size = Some(Size::new(u(50_000_000), u(50_000_000)));
        for p in defining_points_mut(&mut changed) {
            p.x /= 2;
            p.y /= 2;
        }
        assert!(same_place(&shape(30.), &changed, ((0., 0.), (0., 0.)), true));
        let mut b = serde_json::to_value(group(changed)).unwrap();
        align_equivalent_shapes(&a, &mut b);
        assert_ne!(a, b, "same outline must not erase an image brush box change");
    }

    fn first_group_mut(doc: &mut HwpxDocument) -> &mut Control {
        doc.document
            .sections_mut()
            .iter_mut()
            .flat_map(|s| s.paragraphs.iter_mut())
            .flat_map(|p| p.runs.iter_mut())
            .find_map(|r| match &mut r.content {
                RunContent::Control(c) if c.is_group() => Some(c.as_mut()),
                _ => None,
            })
            .expect("a group")
    }

    fn nudge(placement: &mut Option<hwpforge_core::placement::ObjectPlacement>, dx: i32) {
        let p = placement.as_mut().expect("a floating shape");
        p.horz_offset = hwpforge_foundation::HwpUnit::new(p.horz_offset.as_i32() + dx).unwrap();
    }

    fn nudge_group(doc: &mut HwpxDocument, dx: i32) {
        let Control::Group { placement, .. } = first_group_mut(doc) else { unreachable!() };
        nudge(placement, dx);
    }

    fn nudge_rect_child(doc: &mut HwpxDocument, dx: i32) {
        let child = first_group_shapes_mut(doc).find(|c| c.is_rect()).unwrap();
        let Control::Rect { placement, .. } = child else { unreachable!() };
        nudge(placement, dx);
    }

    /// Shapes are compared where they land: a group moved 1 unit is still
    /// the same group (its children ride along), but a group moved 2 with a
    /// child moved 2 more within it puts that child 4 units off.
    ///
    /// 이것을 실패시키는 것: 자식을 부모 좌표에서만 비교하는 것(부모 원점 누적 삭제).
    #[test]
    // 이것을 실패시키는 것: 부모 누적 오차 제거 (실제 음성 대조 실행).
    fn admission_tolerance_does_not_add_up_through_groups() {
        let bytes = shape_package(false);
        let (d0, _) = no_op_round_trip(&bytes);
        let mut group_only = no_op_round_trip(&bytes).1;
        nudge_group(&mut group_only, 1);
        admission_compare(&d0, &group_only).unwrap();
        let mut both = no_op_round_trip(&bytes).1;
        nudge_group(&mut both, 2);
        nudge_rect_child(&mut both, 2);
        assert!(admission_compare(&d0, &both).is_err());

        // Without rounding noise: an unrotated rect in a group. Group +2 alone
        // and child +2 alone each pass; together the rect is 4 off.
        let unit = |v| hwpforge_foundation::HwpUnit::new(v).unwrap();
        let grouped = |group_x: i32, child_x: i32| {
            use hwpforge_core::placement::{ObjectPlacement, ObjectRelativeTo, ObjectTextWrap};
            let at = |x: i32| {
                ObjectPlacement::new(
                    ObjectTextWrap::InFrontOfText,
                    ObjectRelativeTo::Paper,
                    ObjectRelativeTo::Paper,
                )
                .with_allow_overlap(true)
                .with_vert_offset(unit(100))
                .with_horz_offset(unit(x))
            };
            let mut rect = Control::rect(unit(1000), unit(500)).unwrap();
            if let Control::Rect { placement, .. } = &mut rect {
                *placement = Some(at(child_x));
            }
            let group = Control::Group {
                frame: hwpforge_core::ObjectFrame::new(),
                children: vec![hwpforge_core::control::GroupChild::Shape(rect)],
                width: unit(1200),
                height: unit(700),
                placement: Some(at(group_x)),
                inst_id: None,
            };
            let mut doc = doc_with_text("x");
            doc.document.sections_mut()[0].paragraphs[0]
                .runs
                .push(Run::control(group, hwpforge_foundation::CharShapeIndex::new(0)));
            doc
        };
        let base = grouped(100, 100);
        admission_compare(&base, &grouped(102, 100)).unwrap();
        admission_compare(&base, &grouped(100, 102)).unwrap();
        assert!(admission_compare(&base, &grouped(102, 102)).is_err());
    }

    /// The edit-delta check is exact: a shape an edit moved by one unit is a
    /// failed edit, even though the admission check would let it through.
    ///
    /// 이것을 실패시키는 것: 델타 검증에 허용 오차 비교를 쓰는 것.
    #[test]
    // 이것을 실패시키는 것: delta 1단위 이동 제거 (실제 음성 대조 실행).
    fn delta_check_refuses_a_shape_moved_by_one_unit() {
        let bytes = shape_package(false);
        let (_, d1) = no_op_round_trip(&bytes);
        let mut moved = no_op_round_trip(&bytes).1;
        nudge_rect_child(&mut moved, 1);
        admission_compare(&d1, &moved).unwrap();
        assert!(delta_compare(&d1, &moved).is_err());
        delta_compare(&d1, &no_op_round_trip(&bytes).1).unwrap();
    }

    /// A 2,000,000 × 10,000 group child turned 30°: six-digit coefficients
    /// make its axis a hair shorter than 1, so each round trip takes a unit
    /// off its width. One more round trip than the stamped output is not an
    /// exact fixed point, but it is within the tolerance, and an unrelated
    /// edit must not be refused for it.
    ///
    /// 이것을 실패시키는 것: 고정점 검증에 정확 비교(`delta_compare`)를 쓰는 것.
    #[test]
    fn fixed_point_tolerates_storage_drift() {
        // 이것을 실패시키는 것: fixed-point 검증을 허용 오차 없는 delta 비교로 변경.
        use hwpforge_core::control::ShapeStyle;
        let unit = |v| hwpforge_foundation::HwpUnit::new(v).unwrap();
        let mut rect = Control::rect(unit(2_000_000), unit(10_000)).unwrap();
        if let Control::Rect { style, .. } = &mut rect {
            *style = Some(ShapeStyle { rotation: Some(30.0), ..ShapeStyle::default() });
        }
        let group = Control::Group {
            frame: hwpforge_core::ObjectFrame::new(),
            children: vec![hwpforge_core::control::GroupChild::Shape(rect)],
            width: unit(1_740_000),
            height: unit(1_010_000),
            placement: None,
            inst_id: None,
        };
        let mut doc = doc_with_text("x");
        doc.document.sections_mut()[0].paragraphs[0]
            .runs
            .push(Run::control(group, hwpforge_foundation::CharShapeIndex::new(0)));
        let d2 =
            HwpxDecoder::decode(&encode_hwpx(&doc, EncodePurpose::Verification).unwrap()).unwrap();
        let d3 =
            HwpxDecoder::decode(&encode_hwpx(&d2, EncodePurpose::Verification).unwrap()).unwrap();
        assert!(delta_compare(&d2, &d3).is_err(), "the oracle: not an exact fixed point");
        verify_fixed_point(&d2, &d3).unwrap();
    }

    /// Inside a group, a child at its parent's corner (no placement) and the
    /// same child a unit away (the group-child placement form) are the same
    /// shape.
    ///
    /// 이것을 실패시키는 것: 묶음 `children` 의 원소를 묶음 자식으로 표시하지 않는 것.
    #[test]
    // 이것을 실패시키는 것: 모서리 허용 오차 초과 (실제 음성 대조 실행).
    fn admission_matches_a_group_child_at_the_corner() {
        let bytes = shape_package(false);
        let (mut a, _) = no_op_round_trip(&bytes);
        let (_, mut b) = no_op_round_trip(&bytes);
        let place = |doc: &mut HwpxDocument, x: Option<i32>| {
            let child = first_group_shapes_mut(doc).find(|c| c.is_rect()).unwrap();
            let Control::Rect { placement, .. } = child else { unreachable!() };
            *placement = x.map(|x| {
                placement
                    .clone()
                    .expect("a floating rect child")
                    .with_horz_offset(hwpforge_foundation::HwpUnit::new(x).unwrap())
                    .with_vert_offset(hwpforge_foundation::HwpUnit::new(0).unwrap())
            });
        };
        place(&mut a, None);
        place(&mut b, Some(1));
        admission_compare(&a, &b).unwrap();
    }

    fn group_with_placement(p: Option<hwpforge_core::ObjectPlacement>) -> HwpxDocument {
        let mut doc = doc_with_text("x");
        let mut rect = Control::rect(
            hwpforge_foundation::HwpUnit::new(1000).unwrap(),
            hwpforge_foundation::HwpUnit::new(500).unwrap(),
        )
        .unwrap();
        if let Control::Rect { placement, .. } = &mut rect {
            *placement = p;
        }
        let group = Control::Group {
            frame: hwpforge_core::ObjectFrame::new(),
            children: vec![hwpforge_core::control::GroupChild::Shape(rect)],
            width: hwpforge_foundation::HwpUnit::new(1000).unwrap(),
            height: hwpforge_foundation::HwpUnit::new(500).unwrap(),
            placement: None,
            inst_id: None,
        };
        doc.document.sections_mut()[0].paragraphs[0]
            .runs
            .push(Run::control(group, hwpforge_foundation::CharShapeIndex::new(0)));
        doc
    }

    fn child_placement(z: i32) -> hwpforge_core::ObjectPlacement {
        use hwpforge_core::{ObjectPlacement, ObjectRelativeTo, ObjectTextWrap};
        ObjectPlacement::new(
            ObjectTextWrap::InFrontOfText,
            ObjectRelativeTo::Paper,
            ObjectRelativeTo::Paper,
        )
        .with_allow_overlap(true)
        .with_horz_offset(hwpforge_foundation::HwpUnit::new(1).unwrap())
        .with_z_order(z)
    }

    // 이것을 실패시키는 것: 원점 Some과 자식 틀 Some을 맞추는 갈래 삭제.
    #[test]
    fn admission_matches_a_group_child_at_the_corner_with_a_z_order() {
        let a = group_with_placement(Some(
            hwpforge_core::ObjectPlacement::legacy_inline_defaults().with_z_order(7),
        ));
        let b = group_with_placement(Some(child_placement(7)));
        admission_compare(&a, &b).unwrap();
        admission_compare(&b, &a).unwrap();
        // 이것을 실패시키는 것: 묶음 자식 가드 또는 양쪽 배치 형태 검사 삭제.
        let origin = hwpforge_core::ObjectPlacement::legacy_inline_defaults().with_z_order(7);
        assert!(admission_compare(
            &doc_with_rect(Some(origin.clone())),
            &doc_with_rect(Some(child_placement(7)))
        )
        .is_err());
        let wrong_origin = origin.with_allow_overlap(true);
        let wrong_child = child_placement(7).with_allow_overlap(false);
        for (p, q) in [
            (wrong_origin, child_placement(7)),
            (hwpforge_core::ObjectPlacement::legacy_inline_defaults().with_z_order(7), wrong_child),
        ] {
            let a = group_with_placement(Some(p));
            let b = group_with_placement(Some(q));
            assert!(admission_compare(&a, &b).is_err());
            assert!(admission_compare(&b, &a).is_err());
        }
    }

    // 이것을 실패시키는 것: 원점 Some과 자식 틀 Some 비교의 z != 0 조건 삭제.
    #[test]
    fn admission_refuses_an_explicit_inline_group_child_without_a_z_order() {
        let a =
            group_with_placement(Some(hwpforge_core::ObjectPlacement::legacy_inline_defaults()));
        let b = group_with_placement(Some(child_placement(0)));
        assert!(admission_compare(&a, &b).is_err());
        assert!(admission_compare(&b, &a).is_err());
    }

    // 이것을 실패시키는 것: 원점 비교의 z 동등 검사 삭제 / 오프셋 복사 때 z도 복사.
    #[test]
    fn admission_refuses_a_group_child_whose_z_order_changed() {
        let a = group_with_placement(Some(
            hwpforge_core::ObjectPlacement::legacy_inline_defaults().with_z_order(7),
        ));
        let b = group_with_placement(Some(child_placement(8)));
        assert!(admission_compare(&a, &b).is_err());
        assert!(admission_compare(&b, &a).is_err());
        let a = group_with_placement(Some(child_placement(7)));
        assert!(admission_compare(&a, &b).is_err());
        assert!(admission_compare(&b, &a).is_err());
    }

    // 이것을 실패시키는 것: None/Some 양쪽 갈래의 z == 0 가드 삭제(각각).
    #[test]
    fn admission_refuses_a_group_child_that_gained_or_lost_a_z_order() {
        let a = group_with_placement(None);
        let b = group_with_placement(Some(child_placement(7)));
        assert!(admission_compare(&a, &b).is_err());
        assert!(admission_compare(&b, &a).is_err());
    }

    fn doc_with_rect(placement: Option<hwpforge_core::placement::ObjectPlacement>) -> HwpxDocument {
        let mut doc = doc_with_text("x");
        let unit = |v| hwpforge_foundation::HwpUnit::new(v).unwrap();
        let mut rect = Control::rect(unit(1000), unit(500)).unwrap();
        if let Control::Rect { placement: p, .. } = &mut rect {
            *p = placement;
        }
        doc.document.sections_mut()[0].paragraphs[0]
            .runs
            .push(Run::control(rect, hwpforge_foundation::CharShapeIndex::new(0)));
        doc
    }

    /// An inline shape and a floating one a unit away are not the same
    /// shape: only the group-child placement form may stand for the origin.
    ///
    /// 이것을 실패시키는 것: 배치 정렬에서 묶음 자식 형태 검사
    /// (`is_group_child_form`)를 지우는 것, 또는 묶음 자식 여부(`group_child`)
    /// 검사를 지우는 것.
    #[test]
    fn admission_keeps_inline_and_floating_apart() {
        use hwpforge_core::placement::ObjectPlacement;
        let floating = ObjectPlacement::legacy_inline_defaults()
            .with_treat_as_char(false)
            .with_horz_offset(hwpforge_foundation::HwpUnit::new(1).unwrap());
        assert!(admission_compare(&doc_with_rect(None), &doc_with_rect(Some(floating))).is_err());

        // Even in the form a group child's placement takes ("in front of
        // text", paper-relative), a top-level shape stays floating.
        use hwpforge_core::placement::{ObjectRelativeTo, ObjectTextWrap};
        let in_front = ObjectPlacement::new(
            ObjectTextWrap::InFrontOfText,
            ObjectRelativeTo::Paper,
            ObjectRelativeTo::Paper,
        )
        .with_allow_overlap(true)
        .with_vert_offset(hwpforge_foundation::HwpUnit::new(0).unwrap())
        .with_horz_offset(hwpforge_foundation::HwpUnit::new(1).unwrap());
        assert!(admission_compare(&doc_with_rect(None), &doc_with_rect(Some(in_front))).is_err());
    }

    #[test]
    fn admission_reports_first_document_diff_path() {
        let a = doc_with_text("원본");
        let b = doc_with_text("변형");
        let err = admission_compare(&a, &b).unwrap_err();
        match err {
            StamperError::NotRoundTripSafe { component, diff_path } => {
                assert_eq!(component, "document");
                assert!(
                    diff_path.contains("sections[0]"),
                    "diff path must locate the change: {diff_path}"
                );
            }
            other => panic!("expected NotRoundTripSafe, got {other}"),
        }
    }

    #[test]
    fn first_diff_path_reports_array_length_changes() {
        let a = vec![1, 2, 3];
        let b = vec![1, 2];
        let path = first_diff_path(&a, &b);
        assert!(path.contains("len 3 vs 2"), "got {path}");
    }
}
