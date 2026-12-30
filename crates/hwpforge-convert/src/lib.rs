//! Cross-format conversion orchestrator for HwpForge.
//!
//! This crate sits *above* the format-specific Smithy crates and wires them
//! together through the neutral Core IR: `decode(format A) -> Core Document ->
//! encode(format B)`. Keeping orchestration here lets each Smithy crate depend
//! only on Core (peer-equality) and opens a path for additional output formats
//! without modifying the decoders.
#![deny(missing_docs)]

mod error;
mod layout_hint_patch;
pub mod ops;
mod style_store_border_fill;
mod style_store_convert;
mod warning_utils;

use std::collections::BTreeMap;
use std::path::Path;

use hwpforge_foundation::HeadingType;
use hwpforge_smithy_hwp5::schema::border_fill::Hwp5RawBorderFillFill;
use hwpforge_smithy_hwp5::schema::header::{Hwp5RawStyle, Hwp5RawTabDef};
use hwpforge_smithy_hwp5::style_store::Hwp5StyleStore;
use hwpforge_smithy_hwp5::{decode_hwp5_to_core, Hwp5Error, Hwp5Result, Hwp5Warning};
use hwpforge_smithy_hwpx::style_store::HwpxBorderFill;
use hwpforge_smithy_hwpx::{EncodeOptions, HwpxEncoder, HwpxStyleStore};

use crate::style_store_border_fill::{push_hwp5_border_fills, push_required_border_fills};
use crate::style_store_convert::{
    hwp5_char_shape_to_hwpx_with_warnings, hwp5_para_shape_to_hwpx_with_tab_id_and_warnings,
    hwp5_style_to_hwpx, hwp5_tab_def_to_hwpx, push_fonts_with_warnings,
};
use crate::warning_utils::push_projection_fallback;
use hwpforge_smithy_hwpx::header_references::HeaderReferences;
use hwpforge_smithy_hwpx::EncodeWarning;

pub use crate::error::{ConvertError, LayoutPatchError};

/// 변환 전 단계의 typed 경고 합성.
///
/// convert 는 HWP5 디코드/projection/스타일 경고와 HWPX 인코드 경고를
/// **타입 그대로** 전달한다 (`Hwp5Warning` 으로 강제 변환하지 않음 —
/// smithy peer 의미의 계층 누수 방지). 순서 = HWP5 경고 전체 → HWPX
/// 인코드 경고.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum ConvertWarning {
    /// HWP5 디코드/projection/스타일 매핑 경고.
    Hwp5(Hwp5Warning),
    /// HWPX 인코드 경고 (캐시 드롭 등).
    HwpxEncode(EncodeWarning),
}

impl ConvertWarning {
    /// Combines the format owners' semantic-loss classifications.
    #[must_use]
    pub fn is_semantic_loss(&self) -> bool {
        match self {
            Self::Hwp5(warning) => warning.is_semantic_loss(),
            Self::HwpxEncode(warning) => warning.is_semantic_loss(),
        }
    }

    /// HWP5 경고면 참조를 돌려준다 (테스트/집계 편의).
    pub fn as_hwp5(&self) -> Option<&Hwp5Warning> {
        match self {
            Self::Hwp5(w) => Some(w),
            Self::HwpxEncode(_) => None,
        }
    }

    /// HWPX 인코드 경고면 참조를 돌려준다.
    pub fn as_hwpx_encode(&self) -> Option<&EncodeWarning> {
        match self {
            Self::Hwp5(_) => None,
            Self::HwpxEncode(w) => Some(w),
        }
    }
}

/// Converts an HWP5 file to HWPX format.
///
/// This is the primary convenience function for HWP5 → HWPX conversion.
/// Internally it decodes the HWP5 binary to the neutral Core IR, maps the
/// HWP5 style store onto HWPX styles, validates the document, and re-encodes
/// as HWPX.
///
/// # Examples
///
/// ```no_run
/// use hwpforge_convert::hwp5_to_hwpx;
///
/// let warnings = hwp5_to_hwpx("input.hwp", "output.hwpx").unwrap();
/// println!("Conversion complete with {} warnings", warnings.len());
/// ```
///
/// # Errors
///
/// Returns [`Hwp5Error`] if the input file cannot be read, decoded, or
/// the output file cannot be written.
pub fn hwp5_to_hwpx(
    input: impl AsRef<Path>,
    output: impl AsRef<Path>,
) -> Hwp5Result<Vec<ConvertWarning>> {
    hwp5_to_hwpx_with_options(input, output, ConvertOptions::default())
}

/// [`hwp5_to_hwpx`] 에 동작 옵션([`ConvertOptions`])을 더한 변형.
/// CLI `convert-hwp5` 가 사용하며, `--no-layout-cache` 면 carry 를 끈다.
///
/// # Errors
///
/// [`hwp5_to_hwpx`] 와 동일.
pub fn hwp5_to_hwpx_with_options(
    input: impl AsRef<Path>,
    output: impl AsRef<Path>,
    options: ConvertOptions,
) -> Hwp5Result<Vec<ConvertWarning>> {
    let bytes = std::fs::read(input.as_ref()).map_err(Hwp5Error::Io)?;
    let (hwpx_bytes, warnings) = hwp5_to_hwpx_bytes_with_options(&bytes, options)?;
    std::fs::write(output.as_ref(), hwpx_bytes).map_err(Hwp5Error::Io)?;
    Ok(warnings)
}

/// Convert HWP5 bytes to HWPX bytes in memory.
///
/// In-memory variant of [`hwp5_to_hwpx`]. Useful for chaining conversions
/// (e.g. HWP5 -> HWPX -> Markdown) without touching the filesystem.
///
/// Returns the HWPX bytes alongside any non-fatal warnings encountered during
/// decoding, projection, and style mapping.
///
/// # Examples
///
/// ```no_run
/// use hwpforge_convert::hwp5_to_hwpx_bytes;
///
/// let hwp5_bytes = std::fs::read("input.hwp").unwrap();
/// let (hwpx_bytes, warnings) = hwp5_to_hwpx_bytes(&hwp5_bytes).unwrap();
/// println!("Produced {} bytes with {} warnings", hwpx_bytes.len(), warnings.len());
/// ```
///
/// # Errors
///
/// Returns [`Hwp5Error`] if the bytes cannot be decoded, the document fails
/// validation, or HWPX encoding fails. All four stages report through
/// [`Hwp5Error`] here for compatibility; use
/// [`hwp5_to_hwpx_bytes_with_diagnostics`] to learn which one failed.
pub fn hwp5_to_hwpx_bytes(bytes: &[u8]) -> Hwp5Result<(Vec<u8>, Vec<ConvertWarning>)> {
    hwp5_to_hwpx_bytes_with_options(bytes, ConvertOptions::default())
}

/// 변환 동작 옵션.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct ConvertOptions {
    /// `true`(기본) 면 HWP5 조판 캐시(`PARA_LINE_SEG`)를 HWPX
    /// `<hp:linesegarray>` 로 carry 한다 — 패키지가 원본의 줄 나눔 자리를
    /// 담고 `to-pdf` 가 그것을 재생한다. 영-core 토큰 사이에서 시작하는 줄은 줄 경계
    /// ([`hwpforge_core::layout::LineBoundary`])로 원본 자리를 그대로 옮기고,
    /// 정확히 놓을 수 없는 문단만 캐시를 버린다(경고). `false` 면 캐시 없이
    /// 쓰고, 줄 나눔은 여는 쪽이 다시 계산한다.
    ///
    /// HWP5 이미지 승격 경로가 wire→Core 좌표 ledger 로
    /// textpos 를 가시 좌표로 정규화하고, 인코더가 방출-통합 역변환으로
    /// wire 좌표로 되돌린다. 정규화/역변환이 불가능한 문단(차트 재배치·
    /// 미지 컨트롤·축약점 모호 등)은 캐시를 **드롭**하고
    /// [`ConvertWarning::HwpxEncode`] 로 경고한다 (부분 carry — 무음
    /// 손실 없음).
    pub carry_layout_cache: bool,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self { carry_layout_cache: true }
    }
}

impl ConvertOptions {
    /// 조판 캐시 carry 여부를 설정한다 (기본 `true`).
    #[must_use]
    pub fn with_carry_layout_cache(mut self, carry: bool) -> Self {
        self.carry_layout_cache = carry;
        self
    }
}

/// [`hwp5_to_hwpx_bytes`] 에 동작 옵션([`ConvertOptions`])을 더한 변형.
///
/// # Errors
///
/// [`hwp5_to_hwpx_bytes`] 와 동일 — 이 진입점은
/// [`hwp5_to_hwpx_bytes_with_diagnostics`] 의 단계별 오류를
/// [`ConvertError::into_hwp5_error`] 로 되돌린 호환 래퍼다 (값·메시지 동일).
pub fn hwp5_to_hwpx_bytes_with_options(
    bytes: &[u8],
    options: ConvertOptions,
) -> Hwp5Result<(Vec<u8>, Vec<ConvertWarning>)> {
    hwp5_to_hwpx_bytes_with_diagnostics(bytes, options).map_err(ConvertError::into_hwp5_error)
}

/// [`hwp5_to_hwpx_bytes_with_options`] 의 **단계 보존** 쌍둥이 — 실패가
/// 어느 단계에서 났는지를 [`ConvertError`] 로 돌려준다.
///
/// 성공 동작·산출 바이트·경고 순서는 래퍼와 완전히 같다. 다른 것은 오류
/// 타입 하나뿐이다: 래퍼는 디코드 이후 단계의 실패까지 [`Hwp5Error`] 의
/// 이웃 variant (`Cfb`·`MissingStream`) 로 보고하지만, 이쪽은 decode /
/// validate / encode / layout-patch 를 구분한다. 안정 코드를 내보내는
/// 프런트엔드([`ops`])는 이 진입점을 쓴다 — 읽히지도 않은 파일을
/// `HWP5_DECODE_FAILED` 로 지목하지 않기 위해서다.
///
/// # Errors
///
/// [`ConvertError`] — 실패한 단계와 그 단계의 상류 오류.
///
/// # Examples
///
/// ```
/// use hwpforge_convert::{hwp5_to_hwpx_bytes_with_diagnostics, ConvertOptions};
///
/// let error = hwp5_to_hwpx_bytes_with_diagnostics(b"not a document", ConvertOptions::default())
///     .expect_err("not an OLE2 container");
/// assert_eq!(error.stage(), "decode");
/// ```
pub fn hwp5_to_hwpx_bytes_with_diagnostics(
    bytes: &[u8],
    options: ConvertOptions,
) -> Result<(Vec<u8>, Vec<ConvertWarning>), ConvertError> {
    let decoded = decode_hwp5_to_core(bytes).map_err(ConvertError::Decode)?;
    // Border-fill image references count `DocInfo` `BIN_DATA` records; they
    // resolve to the manifest id (store key stem) of the image the package
    // will carry, so a fill whose asset the decoder could not find is left
    // out instead of pointing at nothing.
    let image_ids: BTreeMap<u16, String> = decoded
        .bin_data_reference_names
        .iter()
        .filter(|(_, name)| decoded.image_store.get(name).is_some())
        .map(|(reference, name)| (*reference, manifest_id(name)))
        .collect();

    let (hwpx_style_store, style_warnings) =
        hwp5_style_store_to_hwpx_with_image_ids(&decoded.style_store, Some(&image_ids))
            .map_err(ConvertError::Encode)?;
    // Warning order: decode-phase warnings (intermediate + projection +
    // border-fill supplement) first, then HWPX style-mapping warnings. This
    // differs from the previous monolith (which interleaved style warnings
    // before projection) — an unavoidable, intentional consequence of moving
    // style mapping above the decoder. The HWPX *output bytes* are unaffected
    // (warnings never feed encoding); only the diagnostic Vec order changed.
    let mut warnings = decoded.warnings;
    warnings.extend(style_warnings);

    let validated = decoded.document.validate().map_err(ConvertError::Validate)?;
    let encode_options =
        EncodeOptions::default().with_emit_layout_cache(options.carry_layout_cache);
    // 진단 보존 경로 — 캐시 드롭이 있어도 변환은 성공하되 경고를
    // `ConvertWarning::HwpxEncode` 로 전파한다 (legacy strict 진입점의
    // LayoutCacheDropped 에러와 달리 carry 파이프라인은 부분 carry 허용).
    let outcome = HwpxEncoder::encode_with_diagnostics(
        &validated,
        &hwpx_style_store,
        &decoded.image_store,
        encode_options,
    )
    .map_err(ConvertError::Encode)?;
    let hwpx_bytes = layout_hint_patch::patch_hwpx_part_layout_hints(
        &outcome.bytes,
        &decoded.layout_hints,
        &decoded.master_layout_hints,
    )?;

    let mut all: Vec<ConvertWarning> = warnings.into_iter().map(ConvertWarning::Hwp5).collect();
    all.extend(outcome.warnings.into_iter().map(ConvertWarning::HwpxEncode));
    Ok((hwpx_bytes, all))
}

/// Maps a format-neutral [`Hwp5StyleStore`] onto an [`HwpxStyleStore`].
///
/// This is a best-effort conversion. Fields that cannot be mapped cleanly use
/// defaults from the `"default"` preset, and unsupported style payloads surface
/// as explicit projection-fallback warnings instead of silent lies.
///
/// A numbering slot that failed to parse keeps its position: the default outline
/// definition is written in its place, with a `numbering.slot` warning.
///
/// A border fill's image reference counts `DocInfo` `BIN_DATA` records, but
/// the store does not know their order, so this writes reference `N` as
/// `BIN{N:04X}` — the wrong image when the document's stored ids are not
/// `1..n` — and returns a `style.border_fill.image_reference` warning for
/// each such fill. Use [`hwp5_style_store_to_hwpx_with_bin_data`] with
/// [`Hwp5Decoded::bin_data_reference_names`](hwpforge_smithy_hwp5::Hwp5Decoded::bin_data_reference_names)
/// instead.
pub fn hwp5_style_store_to_hwpx(
    store: &Hwp5StyleStore,
) -> Result<(HwpxStyleStore, Vec<Hwp5Warning>), hwpforge_smithy_hwpx::HwpxError> {
    hwp5_style_store_to_hwpx_with_image_ids(store, None)
}

/// [`hwp5_style_store_to_hwpx`] that resolves border-fill image references
/// through the document's `DocInfo` order.
///
/// `bin_data_reference_names` maps each BinData reference to its `/BinData`
/// storage name — pass [`Hwp5Decoded::bin_data_reference_names`](hwpforge_smithy_hwp5::Hwp5Decoded::bin_data_reference_names).
/// An image fill is written with the manifest id of that name (its stem,
/// `BIN0006` for `BIN0006.png`); one whose reference has no name (an
/// external link, a record that could not be parsed) is left out, as the
/// decoder has already warned about it.
///
/// # Examples
///
/// ```no_run
/// use hwpforge_convert::hwp5_style_store_to_hwpx_with_bin_data;
/// use hwpforge_smithy_hwp5::decode_hwp5_to_core;
///
/// let decoded = decode_hwp5_to_core(&std::fs::read("report.hwp")?)?;
/// let (store, warnings) = hwp5_style_store_to_hwpx_with_bin_data(
///     &decoded.style_store,
///     &decoded.bin_data_reference_names,
/// )?;
/// # let _ = (store, warnings);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn hwp5_style_store_to_hwpx_with_bin_data(
    store: &Hwp5StyleStore,
    bin_data_reference_names: &BTreeMap<u16, String>,
) -> Result<(HwpxStyleStore, Vec<Hwp5Warning>), hwpforge_smithy_hwpx::HwpxError> {
    let image_ids: BTreeMap<u16, String> = bin_data_reference_names
        .iter()
        .map(|(reference, name)| (*reference, manifest_id(name)))
        .collect();
    let (out, mut warnings) = hwp5_style_store_to_hwpx_with_image_ids(store, Some(&image_ids))?;
    // The fill is left out below; on the conversion path the decoder has
    // already said why, but a caller of this function may hand any table,
    // so the omission is reported here.
    for slot in store.border_fills() {
        if let Some(Hwp5RawBorderFillFill::Image(fill)) = slot.fill.as_ref().map(|f| &f.fill) {
            if !bin_data_reference_names.contains_key(&fill.bindata_id) {
                push_projection_fallback(
                    &mut warnings,
                    "style.border_fill.image_reference",
                    format!(
                        "border_fill_id={}: reference {} has no BinData storage name; image \
                         fill left out",
                        slot.id, fill.bindata_id
                    ),
                );
            }
        }
    }
    Ok((out, warnings))
}

/// The manifest id the HWPX encoder writes for image store key `name`: its
/// stem (`BIN0006` for `BIN0006.png`).
fn manifest_id(name: &str) -> String {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem).to_string()
}

/// [`hwp5_style_store_to_hwpx`] with border-fill image references resolved
/// through `image_ids` (reference → manifest id of an image the package will
/// carry); a reference not in it is left out. `None` writes `BIN{N:04X}`
/// with a warning per fill.
pub(crate) fn hwp5_style_store_to_hwpx_with_image_ids(
    store: &Hwp5StyleStore,
    image_ids: Option<&BTreeMap<u16, String>>,
) -> Result<(HwpxStyleStore, Vec<Hwp5Warning>), hwpforge_smithy_hwpx::HwpxError> {
    let mut out = HwpxStyleStore::new();
    let mut warnings: Vec<Hwp5Warning> = Vec::new();
    let border_fills = store.border_fills();
    push_hwp5_border_fills(&mut out, border_fills, image_ids, &mut warnings);
    push_fonts_with_warnings(&mut out, store, &mut warnings)?;

    // Map character shapes.
    for (raw_id, raw) in store.char_shapes.iter().enumerate() {
        let shape = hwp5_char_shape_to_hwpx_with_warnings(raw, raw_id, &mut warnings);
        out.push_char_shape(shape);
    }

    // Map numbering definitions before paragraph shapes so references are stable.
    append_numbering_definition_integrity_warning(store, &mut warnings);
    let mut numbering_positions = Vec::with_capacity(store.numberings.len());
    for slot in &store.numberings {
        match slot.numbering.as_ref() {
            Some(raw) => {
                out.push_numbering(raw.to_core_numbering_def(slot.id));
                let position = out.numbering_count() as u32;
                for head in &raw.paragraph_heads {
                    style_store_convert::carry_head_metrics(
                        &mut out,
                        HeadingType::Number,
                        position,
                        head,
                        &mut warnings,
                    )?;
                }
                numbering_positions.push(Some(out.numbering_count() as u32));
            }
            None => {
                // A failed slot keeps its position so that later definitions and
                // every position-based reference stay where the source has them.
                out.push_numbering(hwpforge_core::NumberingDef {
                    id: slot.id,
                    ..hwpforge_core::NumberingDef::default_outline()
                });
                numbering_positions.push(None);
                warnings.push(Hwp5Warning::ParserFallback {
                    subject: "numbering.slot",
                    reason: format!(
                        "numbering definition slot {} failed to parse earlier; the default outline definition keeps its position",
                        slot.id
                    ),
                });
            }
        }
    }

    // Map bullet definitions before paragraph shapes so bullet references
    // can resolve to stable shared ids.
    append_bullet_definition_integrity_warning(store, &mut warnings);
    let mut bullet_positions = Vec::with_capacity(store.bullets.len());
    for slot in &store.bullets {
        match slot.bullet.as_ref() {
            Some(raw) => {
                // The bullet's image reference is not parsed into anything
                // Core can carry; only `use_image` reaches the output.
                if raw.use_image {
                    push_projection_fallback(
                        &mut warnings,
                        "bullet.image",
                        format!(
                            "picture bullet id={}: its image reference is not carried",
                            slot.id
                        ),
                    );
                }
                out.push_bullet(raw.to_core_bullet_def(slot.id));
                let position = out.bullet_count() as u32;
                style_store_convert::carry_head_metrics(
                    &mut out,
                    HeadingType::Bullet,
                    position,
                    &raw.paragraph_head,
                    &mut warnings,
                )?;
                bullet_positions.push(Some(out.bullet_count() as u32));
            }
            None => {
                bullet_positions.push(None);
                warnings.push(Hwp5Warning::ParserFallback {
                    subject: "bullet.slot",
                    reason: format!(
                        "bullet definition slot {} failed to parse earlier; emitting no bullet entry",
                        slot.id
                    ),
                });
            }
        }
    }

    // Map paragraph shapes.
    for (raw_id, raw) in store.para_shapes.iter().enumerate() {
        let tab_pr_id_ref = u32::from(raw.tab_def_id);
        let mut shape = hwp5_para_shape_to_hwpx_with_tab_id_and_warnings(
            raw,
            tab_pr_id_ref,
            raw_id,
            &mut warnings,
        )?;
        // Failed bullet slots are omitted, so rebind their source positions here.
        // Numbering positions stay fixed; lookup rejects references to failed slots.
        // Zero remains the inherited/inactive sentinel; a failed slot is an error.
        let list = match shape.heading_type {
            HeadingType::Number | HeadingType::Outline => Some(("numbering", &numbering_positions)),
            HeadingType::Bullet => Some(("bullet", &bullet_positions)),
            _ => None,
        };
        if let Some((kind, positions)) = list {
            if let Some(index) = shape.heading_id_ref.checked_sub(1) {
                shape.heading_id_ref = hwpforge_core::style_lookup::lookup(
                    positions.get(index as usize).copied().flatten(),
                    kind,
                    shape.heading_id_ref,
                )
                .map_err(|error| {
                    hwpforge_smithy_hwpx::HwpxError::InvalidStructure { detail: error.to_string() }
                })?;
            }
        }
        let index = out.push_para_shape(shape);
        out.set_para_font_line_height(index, u32::from(raw.font_line_height()))?;
    }

    append_tab_definition_integrity_warning(store, &mut warnings);
    for slot in &store.tab_defs {
        match slot.tab_def.as_ref() {
            Some(raw) => {
                append_tab_projection_warnings(slot.raw_id, raw, &mut warnings);
                out.push_tab(hwp5_tab_def_to_hwpx(slot.raw_id, raw)?);
            }
            None => {
                warnings.push(Hwp5Warning::ParserFallback {
                    subject: "tab_def.slot",
                    reason: format!(
                        "tab definition slot {} failed to parse earlier; emitting empty placeholder to preserve raw ids",
                        slot.raw_id
                    ),
                });
                out.push_tab(empty_placeholder_tab_def(slot.raw_id));
            }
        }
    }

    for (idx, raw) in store.styles.iter().enumerate() {
        let mut style = hwp5_style_to_hwpx(
            u32::try_from(idx).map_err(|_| hwpforge_smithy_hwpx::HwpxError::InvalidStructure {
                detail: "HWP5 style ID exceeds u32 range".into(),
            })?,
            raw,
        );
        if let Some((kind, reason)) = hwpforge_core::style_lookup::recover_next_style(
            &mut style.next_style_id_ref,
            style.id,
            store.styles.len(),
        ) {
            warnings.push(Hwp5Warning::ContentLost {
                kind: kind.into(),
                reason,
                location: "DocInfo".into(),
            });
        }
        out.push_style(style);
    }

    let references = HeaderReferences::build(&out)?;
    // Resolve source IDs before adding output-only definitions. Otherwise an
    // absent source border could accidentally resolve to the appended empty fill.
    references.validate(&out, false)?;
    if border_fills.is_empty() {
        push_required_border_fills(&mut out);
    }
    // Source 0/absent means no border, not a definition lookup. Materialize
    // its output representation only after all actual references are valid.
    if store.char_shapes.iter().any(|raw| matches!(raw.border_fill_id, None | Some(0))) {
        let id = out.iter_border_fills().map(|bf| bf.id).max().unwrap_or(0) + 1;
        let mut empty = HwpxBorderFill::default_page_border();
        empty.id = id;
        out.push_border_fill(empty);
        for raw_id in 0..store.char_shapes.len() {
            let index = references
                .char_index(u32::try_from(raw_id).expect("definition ID checked above"))?;
            let shape = out.char_shape_mut(index)?;
            if shape.border_fill_id.is_none() {
                shape.border_fill_id = Some(id);
            }
        }
    }
    // HWP5 wire 의 outline level 은 3 bits (cap 6) 만
    // 표현 가능하지만 한컴 native 는 paragraph Style ("개요 N") 의 N-1 을
    // 진정한 outline level 로 사용합니다. ParaShape 변환이 끝난 후 Style
    // 테이블의 "개요 N" / "Outline N" 패턴을 찾아 그 Style 의 para_shape_id
    // 가 가리키는 paraPr 의 heading_level 을 override 합니다. 한컴이 wire
    // 에 cap=6 으로 저장한 level 7/8/9 가 제대로 emit 됩니다.
    apply_outline_style_level_overrides(&mut out, &store.styles, &references)?;
    Ok((out, warnings))
}

fn append_tab_definition_integrity_warning(
    store: &Hwp5StyleStore,
    warnings: &mut Vec<Hwp5Warning>,
) {
    let Some(id_mappings) = store.id_mappings.as_ref() else {
        return;
    };
    let declared = id_mappings.tab_def_count.max(0) as usize;
    let actual = store.tab_defs.len();
    if declared != actual {
        push_projection_fallback(
            warnings,
            "tab_def.count",
            format!(
                "IdMappings declares {declared} tab definitions, but DocInfo parsed {actual}; preserving raw record order"
            ),
        );
    }
}

fn append_numbering_definition_integrity_warning(
    store: &Hwp5StyleStore,
    warnings: &mut Vec<Hwp5Warning>,
) {
    let Some(id_mappings) = store.id_mappings.as_ref() else {
        return;
    };
    let declared = id_mappings.numbering_def_count.max(0) as usize;
    let actual = store.numberings.len();
    if declared != actual {
        push_projection_fallback(
            warnings,
            "numbering.count",
            format!(
                "IdMappings declares {declared} numbering definitions, but DocInfo parsed {actual}; preserving raw record order"
            ),
        );
    }
}

fn append_bullet_definition_integrity_warning(
    store: &Hwp5StyleStore,
    warnings: &mut Vec<Hwp5Warning>,
) {
    let Some(id_mappings) = store.id_mappings.as_ref() else {
        return;
    };
    let declared = id_mappings.bullet_def_count.max(0) as usize;
    let actual = store.bullets.len();
    if declared != actual {
        push_projection_fallback(
            warnings,
            "bullet.count",
            format!(
                "IdMappings declares {declared} bullet definitions, but DocInfo parsed {actual}; preserving raw record order"
            ),
        );
    }
}

fn append_tab_projection_warnings(id: u32, raw: &Hwp5RawTabDef, warnings: &mut Vec<Hwp5Warning>) {
    for (stop_idx, stop) in raw.tab_stops.iter().enumerate() {
        if !matches!(stop.tab_type, 0..=3) {
            push_projection_fallback(
                warnings,
                "tab_def.align",
                format!(
                    "tab definition {id} stop {stop_idx} uses unknown tab_type {}; defaulting to LEFT",
                    stop.tab_type
                ),
            );
        }
        if stop.fill_type > 16 {
            push_projection_fallback(
                warnings,
                "tab_def.leader",
                format!(
                    "tab definition {id} stop {stop_idx} uses unknown fill_type {}; defaulting to SOLID",
                    stop.fill_type
                ),
            );
        }
    }
}

fn empty_placeholder_tab_def(id: u32) -> hwpforge_core::TabDef {
    hwpforge_core::TabDef { id, auto_tab_left: false, auto_tab_right: false, stops: Vec::new() }
}

/// Applies outline-level overrides from Style records.
///
/// HWP5 `ParaShape.property1` bit 25-27 only carries 3 bits (cap 6), but
/// Hancom HWP5 의 native outline 정의는 Style record 의 한국어 이름 "개요 N"
/// 으로 진짜 level (N-1) 을 표현합니다. 변환 후 paraPr 의 heading_level 이
/// wire-cap 6 으로 잘려있어도 Style 의 N-1 이 진실의 source 이므로 override.
///
/// Matching:
/// - `kind == 0` (paragraph style) 만 대상
/// - 한국어 "개요 N" (N=1..10) 또는 영문 "Outline N"
/// - 원본 `para_shape_id`는 공통 참조 조회를 통과해야 함
/// - `heading_type` 이 이미 Outline 인 paraPr 만 override (Number/Bullet/None
///   에는 영향 없음)
fn apply_outline_style_level_overrides(
    store: &mut HwpxStyleStore,
    styles: &[Hwp5RawStyle],
    references: &HeaderReferences,
) -> hwpforge_smithy_hwpx::HwpxResult<()> {
    // The override is intentional, expected, and lossless — it recovers
    // outline level 7~9 that the HWP5 wire (3-bit, cap 6) cannot represent.
    // Emitting a warning here would pollute audit counts without surfacing a
    // real lossy projection. Keep the function silent.
    for style in styles.iter() {
        if style.kind != 0 {
            continue;
        }
        let Some(level_one_based) = parse_outline_style_name(&style.name) else {
            continue;
        };
        if level_one_based == 0 || level_one_based > 10 {
            continue;
        }
        let level_zero_based = level_one_based - 1;
        let index = references.para_index(u32::from(style.para_shape_id))?;
        let para_shape = store.para_shape_mut(index)?;
        // only override outline-kind paraPrs; never repurpose
        // Number/Bullet/None.
        if !matches!(para_shape.heading_type, HeadingType::Outline) {
            continue;
        }
        if u32::from(level_zero_based) != para_shape.heading_level {
            para_shape.heading_level = u32::from(level_zero_based);
        }
    }
    Ok(())
}

/// Recognise the Hancom outline style names "개요 N" (Korean) and
/// "Outline N" (English fallback). Returns `Some(N)` where `N` is the
/// 1-based outline level (1..=10), or `None` for unrelated styles.
fn parse_outline_style_name(name: &str) -> Option<u8> {
    let trimmed = name.trim();
    // Korean: "개요 " prefix
    let suffix = trimmed
        .strip_prefix("개요 ")
        .or_else(|| trimmed.strip_prefix("개요"))
        .or_else(|| trimmed.strip_prefix("Outline "))
        .or_else(|| trimmed.strip_prefix("Outline"))?;
    suffix.trim().parse::<u8>().ok()
}

#[cfg(test)]
mod style_store_tests;
#[cfg(test)]
mod tests;
