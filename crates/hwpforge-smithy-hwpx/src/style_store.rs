//! HWPX-specific style storage.
//!
//! [`HwpxStyleStore`] is the **smithy-hwpx** analogue of Blueprint's
//! `StyleRegistry`, but much simpler: it stores only what was actually
//! found in `header.xml`, with zero inheritance logic.
//!
//! All fields use Foundation types (`Color`, `HwpUnit`, `Alignment`)
//! so downstream code never touches raw XML strings.

use hwpforge_blueprint::ListMarkerLayout;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[path = "header_fidelity.rs"]
pub(crate) mod fidelity;

use crate::color::{parse_hex_color_or_black, parse_hex_color_raw};
use crate::list_bridge::{list_ref_to_wire_parts, wire_parts_to_list_ref, WireListParts};
use hwpforge_blueprint::registry::StyleRegistry;
use hwpforge_core::ParagraphMeasure;
use hwpforge_core::{
    BorderFillLines, BorderLine, BorderLineKind, BulletDef, FillKind, NumberingDef,
    ParagraphListRef, StyleLookup, TabDef,
};
use hwpforge_foundation::{
    Alignment, BorderFillIndex, BreakType, CharShadow, CharShapeIndex, Color, EmbossType,
    EmphasisType, EngraveType, FontIndex, GradientType, HeadingType, HwpUnit, LineSpacingType,
    OutlineType, ParaShapeIndex, StrikeoutShape, StyleRef, UnderlineShape, UnderlineType,
    VerticalPosition, WordBreakType,
};

use crate::default_styles::HancomStyleSet;
use crate::encoder::wire_rules::OUTLINE_NUMBERING_POSITION;
use crate::error::{HwpxError, HwpxResult};
use crate::registry_bridge::{record_font_fallback, ListHeadPolicy, RegistryBridgeWarning};

// ── Font ─────────────────────────────────────────────────────────

/// A resolved font from `<hh:fontface>` → `<hh:font>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct HwpxFont {
    /// Descriptive label; decoding/encoding normalizes it to the zero-based
    /// position within its language group.
    pub id: u32,
    /// Face name (e.g. `"함초롬돋움"`, `"Times New Roman"`).
    pub face_name: String,
    /// Language group this font belongs to (e.g. `"HANGUL"`, `"LATIN"`).
    pub lang: String,
    /// Font kind (`<hh:font type>`). `None` = unknown; the encoder writes
    /// `TTF`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_type: Option<HwpxFontType>,
    /// Substitute font (`<hh:substFont>`), used when this face is missing.
    /// `None` = no substitute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub substitute: Option<HwpxSubstFont>,
    /// Classification (`<hh:typeInfo>`, PANOSE-like). `None` = unknown; the
    /// encoder omits `<hh:typeInfo>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_info: Option<HwpxFontTypeInfo>,
}

impl HwpxFont {
    /// Creates a new font entry with unknown kind, no substitute and unknown
    /// classification.
    pub fn new(id: u32, face_name: impl Into<String>, lang: impl Into<String>) -> Self {
        Self {
            id,
            face_name: face_name.into(),
            lang: lang.into(),
            font_type: None,
            substitute: None,
            type_info: None,
        }
    }
}

/// Font kind of `<hh:font type>` / `<hh:substFont type>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum HwpxFontType {
    /// TrueType font (`TTF`).
    Ttf,
    /// Hangul font (`HFT`).
    Hft,
}

impl HwpxFontType {
    /// The HWPX attribute value.
    pub fn as_hwpx_str(self) -> &'static str {
        match self {
            Self::Ttf => "TTF",
            Self::Hft => "HFT",
        }
    }

    /// Parses an HWPX attribute value; `None` for anything else.
    pub fn from_hwpx_str(value: &str) -> Option<Self> {
        match value {
            "TTF" => Some(Self::Ttf),
            "HFT" => Some(Self::Hft),
            _ => None,
        }
    }
}

/// A substitute font (`<hh:substFont face type>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct HwpxSubstFont {
    /// Font kind. `None` = unknown; the encoder writes `TTF`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_type: Option<HwpxFontType>,
    /// Face name of the substitute.
    pub face_name: String,
}

impl HwpxSubstFont {
    /// Creates a substitute font.
    pub fn new(font_type: Option<HwpxFontType>, face_name: impl Into<String>) -> Self {
        Self { font_type, face_name: face_name.into() }
    }
}

/// A font's classification (`<hh:typeInfo>`): the family type and the eight
/// PANOSE-like numbers, as the wire carries them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct HwpxFontTypeInfo {
    /// Family type (`FCAT_UNKNOWN`, `FCAT_MYUNGJO`, `FCAT_GOTHIC` …).
    pub family_type: String,
    /// `weight`, `proportion`, `contrast`, `strokeVariation`, `armStyle`,
    /// `letterform`, `midline`, `xHeight`, in that order.
    pub values: [u32; 8],
}

impl HwpxFontTypeInfo {
    /// Creates a classification from its family type and eight numbers.
    pub fn new(family_type: impl Into<String>, values: [u32; 8]) -> Self {
        Self { family_type: family_type.into(), values }
    }
}

// ── Per-language font references ─────────────────────────────────

/// Per-language font index references from `<hh:fontRef>`.
///
/// Each [`FontIndex`] carries a language-local position, resolved within
/// its language group, never in the combined font vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct HwpxFontRef {
    /// Hangul (한글) font index.
    pub hangul: FontIndex,
    /// Latin font index.
    pub latin: FontIndex,
    /// Hanja (한자) font index.
    pub hanja: FontIndex,
    /// Japanese (日本語) font index.
    pub japanese: FontIndex,
    /// Other scripts font index.
    pub other: FontIndex,
    /// Symbol font index.
    pub symbol: FontIndex,
    /// User-defined font index.
    pub user: FontIndex,
}

impl Default for HwpxFontRef {
    fn default() -> Self {
        let zero = FontIndex::new(0);
        Self {
            hangul: zero,
            latin: zero,
            hanja: zero,
            japanese: zero,
            other: zero,
            symbol: zero,
            user: zero,
        }
    }
}

// ── Character Shape ──────────────────────────────────────────────

/// Resolved character properties from `<hh:charPr>`.
///
/// All raw XML strings have been converted to Foundation types.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct HwpxCharShape {
    /// Per-language font references.
    pub font_ref: HwpxFontRef,
    /// Font height in HwpUnit (height attribute × 1, already HWPUNIT).
    pub height: HwpUnit,
    /// Text color (from `textColor` attribute, e.g. `"#000000"`).
    pub text_color: Color,
    /// Background shade color (from `shadeColor`, `"none"` → None).
    pub shade_color: Option<Color>,
    /// Bold formatting.
    pub bold: bool,
    /// Italic formatting.
    pub italic: bool,
    /// Underline type (e.g. `None`, `Bottom`).
    pub underline_type: UnderlineType,
    /// Underline line family (e.g. SOLID, DOUBLE_SLIM, DASH, WAVE).
    pub underline_shape: UnderlineShape,
    /// Underline color (None = inherit text color).
    pub underline_color: Option<Color>,
    /// Strikeout shape (e.g. `None`, `Continuous`).
    pub strikeout_shape: StrikeoutShape,
    /// Strikeout color (None = inherit text color).
    pub strikeout_color: Option<Color>,
    /// Vertical position (Normal/Superscript/Subscript).
    pub vertical_position: VerticalPosition,
    /// Text outline type.
    pub outline_type: OutlineType,
    /// Character shadow: kind, color and offsets (from `<hh:shadow>`).
    ///
    /// Older releases wrote only the kind, under `shadow_type`; that JSON
    /// still reads, with the default color and offsets.
    #[serde(alias = "shadow_type")]
    pub shadow: CharShadow,
    /// Emboss effect type.
    pub emboss_type: EmbossType,
    /// Engrave effect type.
    pub engrave_type: EngraveType,
    /// Emphasis mark type (from `symMark` attribute).
    pub emphasis: EmphasisType,
    /// Character width ratio (uniform, from `ratio` child element).
    pub ratio: i32,
    /// Inter-character spacing (uniform, from `spacing` child element).
    pub spacing: i32,
    /// Relative font size (uniform, from `relSz` child element).
    pub rel_sz: i32,
    /// Vertical position offset (uniform, from `offset` child element).
    pub char_offset: i32,
    /// Enable kerning (from `useKerning` attribute, 0/1).
    pub use_kerning: bool,
    /// Use font space (from `useFontSpace` attribute, 0/1).
    pub use_font_space: bool,
    /// Border/fill reference for character border (`borderFillIDRef`).
    ///
    /// `None` means use the default value of `2` (한글 default char background).
    /// Set to `Some(id)` to reference a custom `HwpxBorderFill` entry.
    pub border_fill_id: Option<u32>,
}

impl Default for HwpxCharShape {
    fn default() -> Self {
        Self {
            font_ref: HwpxFontRef::default(),
            height: HwpUnit::new(1000).unwrap(), // 10pt default (한글 compatible)
            text_color: Color::BLACK,
            shade_color: None,
            bold: false,
            italic: false,
            underline_type: UnderlineType::None,
            underline_shape: UnderlineShape::Solid,
            underline_color: None,
            strikeout_shape: StrikeoutShape::None,
            strikeout_color: None,
            vertical_position: VerticalPosition::Normal,
            outline_type: OutlineType::None,
            shadow: CharShadow::DEFAULT,
            emboss_type: EmbossType::None,
            engrave_type: EngraveType::None,
            emphasis: EmphasisType::None,
            ratio: 100,
            spacing: 0,
            rel_sz: 100,
            char_offset: 0,
            use_kerning: false,
            use_font_space: false,
            border_fill_id: None,
        }
    }
}

// ── Style ────────────────────────────────────────────────────────

/// Resolved style definition from `<hh:style>`.
///
/// Stores style metadata like names and references to character/paragraph
/// properties. This enables full roundtrip of style names like "바탕글",
/// "본문", etc.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct HwpxStyle {
    /// Descriptive label; decoding/encoding normalizes it to the zero-based
    /// definition position.
    pub id: u32,
    /// Style type (e.g. `"PARA"`, `"CHAR"`).
    pub style_type: String,
    /// Korean style name (e.g. `"바탕글"`).
    pub name: String,
    /// English style name (e.g. `"Normal"`).
    pub eng_name: String,
    /// Reference to paragraph properties (from `paraPrIDRef`).
    /// Zero-based paragraph definition position (inactive for CHAR styles).
    pub para_pr_id_ref: u32,
    /// Reference to character properties (from `charPrIDRef`).
    /// Zero-based character definition position.
    pub char_pr_id_ref: u32,
    /// Zero-based position of the next style (from `nextStyleIDRef`).
    pub next_style_id_ref: u32,
    /// Language ID (from `langID`).
    pub lang_id: u32,
    /// Form lock flag (from `lockForm`).
    pub lock_form: u32,
}

impl HwpxStyle {
    /// Creates a style definition with explicit HWPX ids and references.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: u32,
        style_type: impl Into<String>,
        name: impl Into<String>,
        eng_name: impl Into<String>,
        para_pr_id_ref: u32,
        char_pr_id_ref: u32,
        next_style_id_ref: u32,
        lang_id: u32,
        lock_form: u32,
    ) -> Self {
        Self {
            id,
            style_type: style_type.into(),
            name: name.into(),
            eng_name: eng_name.into(),
            para_pr_id_ref,
            char_pr_id_ref,
            next_style_id_ref,
            lang_id,
            lock_form,
        }
    }
}

// ── Paragraph Shape ──────────────────────────────────────────────

/// Resolved paragraph properties from `<hh:paraPr>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct HwpxParaShape {
    // Header fidelity belongs to the definition: Clone and JSON must carry it
    // including clones appended at a new position.
    #[serde(default)]
    pub(crate) font_line_height: u32,
    /// Horizontal alignment.
    pub alignment: Alignment,
    /// Left indent (from `<hc:left value="..."/>`).
    pub margin_left: ParagraphMeasure,
    /// Right indent.
    pub margin_right: ParagraphMeasure,
    /// Paragraph indent (from `<hc:intent value="..."/>`).
    pub indent: ParagraphMeasure,
    /// Space before paragraph (from `<hc:prev value="..."/>`).
    pub spacing_before: ParagraphMeasure,
    /// Space after paragraph (from `<hc:next value="..."/>`).
    pub spacing_after: ParagraphMeasure,
    /// Line spacing value.
    #[cfg_attr(feature = "schemars", schemars(range(min = 0)))]
    pub line_spacing: i32,
    /// Line spacing type.
    pub line_spacing_type: LineSpacingType,
    /// Whether the paragraph snaps to the document line grid.
    pub snap_to_grid: bool,

    // Advanced paragraph controls
    /// Page/column break type before paragraph.
    pub break_type: BreakType,
    /// Keep paragraph with next (prevent page break between).
    pub keep_with_next: bool,
    /// Keep lines together (prevent page break within paragraph).
    pub keep_lines_together: bool,
    /// Widow/orphan control (minimum 2 lines at page boundaries).
    pub widow_orphan: bool,
    /// Word-breaking rule for Latin text (default: KeepWord).
    pub break_latin_word: WordBreakType,
    /// Word-breaking rule for non-Latin text including Korean (default: KeepWord).
    pub break_non_latin_word: WordBreakType,
    /// Raw HWPX line-wrap policy stored on `breakSetting@lineWrap`.
    ///
    /// Known values include `BREAK`, `SQUEEZE`, and `KEEP`.
    pub line_wrap: String,
    /// Border/fill reference (None = no border/fill).
    pub border_fill_id: Option<BorderFillIndex>,
    /// Heading type for this paragraph.
    pub heading_type: HeadingType,
    /// Heading numbering reference (idRef in heading element, 0 = none).
    pub heading_id_ref: u32,
    /// Heading list level stored on `paraPr/heading(level)`.
    ///
    /// HWPX uses zero-based values for paragraph heading/list state:
    /// - outline: `0..=9`
    /// - number/bullet: `0..=9`
    /// - none: `0`
    pub heading_level: u32,
    /// Checkbox state stored on `paraPr@checked` for checkable bullets.
    pub checked: bool,
    /// Tab property reference (tabPrIDRef, 0 = default).
    pub tab_pr_id_ref: u32,
    /// Condense value for tight outline spacing.
    pub condense: u32,
    /// Vertical alignment of a line's characters (`<hh:align vertical>`):
    /// `BASELINE`, `TOP`, `CENTER` or `BOTTOM`, kept as written.
    #[serde(default = "baseline", skip_serializing_if = "is_baseline")]
    pub vertical_align: String,
    /// Offsets of the paragraph border from the text (`<hh:border
    /// offsetLeft/offsetRight/offsetTop/offsetBottom>`): left, right, top,
    /// bottom.
    #[serde(default, skip_serializing_if = "all_zero")]
    pub border_offset: [HwpUnit; 4],
    /// The border joins the next paragraph's of the same border
    /// (`<hh:border connect>`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub border_connect: bool,
    /// The border is drawn ignoring the paragraph margins
    /// (`<hh:border ignoreMargin>`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub border_ignore_margin: bool,
}

fn baseline() -> String {
    "BASELINE".to_string()
}

fn is_baseline(value: &str) -> bool {
    value == "BASELINE"
}

fn all_zero(offsets: &[HwpUnit; 4]) -> bool {
    offsets.iter().all(|v| *v == HwpUnit::ZERO)
}

impl Default for HwpxParaShape {
    fn default() -> Self {
        Self {
            font_line_height: 0,
            alignment: Alignment::Left,
            margin_left: ParagraphMeasure::from_hwp_unit(HwpUnit::ZERO),
            margin_right: ParagraphMeasure::from_hwp_unit(HwpUnit::ZERO),
            indent: ParagraphMeasure::from_hwp_unit(HwpUnit::ZERO),
            spacing_before: ParagraphMeasure::from_hwp_unit(HwpUnit::ZERO),
            spacing_after: ParagraphMeasure::from_hwp_unit(HwpUnit::ZERO),
            line_spacing: 160,
            line_spacing_type: LineSpacingType::Percentage,
            snap_to_grid: true,
            break_type: BreakType::None,
            keep_with_next: false,
            keep_lines_together: false,
            widow_orphan: true, // Enabled by default in HWPX
            break_latin_word: WordBreakType::KeepWord,
            break_non_latin_word: WordBreakType::KeepWord,
            line_wrap: "BREAK".to_string(),
            border_fill_id: None,
            heading_type: HeadingType::None,
            heading_id_ref: 0,
            heading_level: 0,
            checked: false,
            tab_pr_id_ref: 0,
            condense: 0,
            vertical_align: baseline(),
            border_offset: [HwpUnit::ZERO; 4],
            border_connect: false,
            border_ignore_margin: false,
        }
    }
}

// ── Border Fill ──────────────────────────────────────────────────

/// Resolved border/fill definition from `<hh:borderFill>`.
///
/// Stores border line styles for all 4 sides plus diagonal borders,
/// 3D/shadow flags, and optional fill configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct HwpxBorderFill {
    /// Descriptive ID label. References use the 1-based definition position;
    /// encoding replaces this label with that position.
    pub id: u32,
    /// Whether 3D border effect is enabled.
    pub three_d: bool,
    /// Whether shadow effect is enabled.
    pub shadow: bool,
    /// Center line type string (e.g. `"NONE"`).
    pub center_line: String,
    /// Left border line.
    pub left: HwpxBorderLine,
    /// Right border line.
    pub right: HwpxBorderLine,
    /// Top border line.
    pub top: HwpxBorderLine,
    /// Bottom border line.
    pub bottom: HwpxBorderLine,
    /// Diagonal border line (optional — omitted in some HWPX files).
    pub diagonal: Option<HwpxBorderLine>,
    /// Slash diagonal type string.
    pub slash_type: String,
    /// Back-slash diagonal type string.
    pub back_slash_type: String,
    /// Slash diagonal metadata.
    #[serde(default)]
    pub slash: HwpxDiagonalLine,
    /// Back-slash diagonal metadata.
    #[serde(default)]
    pub back_slash: HwpxDiagonalLine,
    /// Legacy `winBrush` fill configuration.
    ///
    /// Gradient and image border fills use `gradient_fill` / `image_fill`.
    pub fill: Option<HwpxFill>,
    /// Hatch pattern kind when `fill` uses `<hc:winBrush>`.
    #[serde(default)]
    pub fill_hatch_style: Option<String>,
    /// Gradient fill payload when `<hc:gradation>` is present.
    #[serde(default)]
    pub gradient_fill: Option<HwpxGradientFill>,
    /// Image fill payload when `<hc:imgBrush>` is present.
    #[serde(default)]
    pub image_fill: Option<HwpxImageFill>,
}

/// Resolved diagonal border metadata from `<hh:slash>` / `<hh:backSlash>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct HwpxDiagonalLine {
    /// Border type string (for example, `"NONE"` or `"CENTER"`).
    pub border_type: String,
    /// Crooked diagonal flag.
    pub crooked: bool,
    /// Counter direction flag.
    pub is_counter: bool,
}

impl Default for HwpxDiagonalLine {
    fn default() -> Self {
        Self { border_type: "NONE".into(), crooked: false, is_counter: false }
    }
}

/// A single border line configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct HwpxBorderLine {
    /// Border line type (e.g. `"NONE"`, `"SOLID"`).
    pub line_type: String,
    /// Width string (e.g. `"0.1 mm"`).
    pub width: String,
    /// Color string (e.g. `"#000000"`).
    pub color: String,
}

impl Default for HwpxBorderLine {
    fn default() -> Self {
        Self { line_type: "NONE".into(), width: "0.1 mm".into(), color: "#000000".into() }
    }
}

/// Fill brush configuration for a [`HwpxBorderFill`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub enum HwpxFill {
    /// Solid or hatch fill via `<hc:winBrush>`.
    WinBrush {
        /// Face color string (e.g. `"none"`, `"#RRGGBB"`).
        face_color: String,
        /// Hatch pattern color string.
        hatch_color: String,
        /// Alpha transparency string.
        alpha: String,
    },
}

pub(crate) enum ActiveBorderFillBrush<'a> {
    None,
    WinBrush {
        face_color: &'a str,
        hatch_color: &'a str,
        hatch_style: Option<&'a str>,
        alpha: &'a str,
    },
    Gradient(&'a HwpxGradientFill),
    Image(&'a HwpxImageFill),
}

/// Gradient fill payload for table border fills.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct HwpxGradientFill {
    /// Gradient type.
    pub gradient_type: GradientType,
    /// Gradient angle in degrees.
    pub angle: i32,
    /// Gradient center X percentage.
    pub center_x: i32,
    /// Gradient center Y percentage.
    pub center_y: i32,
    /// Gradient step count.
    pub step: i32,
    /// Gradient step center percentage.
    pub step_center: i32,
    /// Alpha transparency.
    pub alpha: i32,
    /// Ordered gradient color stops.
    pub colors: Vec<Color>,
}

/// Image fill payload for table border fills.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct HwpxImageFill {
    /// HWPX image fill mode string (for example, `TOTAL`).
    pub mode: String,
    /// `binaryItemIDRef` value without extension.
    pub binary_item_id_ref: String,
    /// Brightness adjustment.
    pub bright: i32,
    /// Contrast adjustment.
    pub contrast: i32,
    /// HWPX effect string (for example, `REAL_PIC`).
    pub effect: String,
    /// Alpha transparency.
    pub alpha: i32,
}

impl HwpxBorderFill {
    /// Creates a fully-specified resolved border fill.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: u32,
        three_d: bool,
        shadow: bool,
        center_line: impl Into<String>,
        left: HwpxBorderLine,
        right: HwpxBorderLine,
        top: HwpxBorderLine,
        bottom: HwpxBorderLine,
        diagonal: Option<HwpxBorderLine>,
        slash: HwpxDiagonalLine,
        back_slash: HwpxDiagonalLine,
        fill: Option<HwpxFill>,
    ) -> Self {
        Self {
            id,
            three_d,
            shadow,
            center_line: center_line.into(),
            left,
            right,
            top,
            bottom,
            diagonal,
            slash_type: slash.border_type.clone(),
            back_slash_type: back_slash.border_type.clone(),
            slash,
            back_slash,
            fill,
            fill_hatch_style: None,
            gradient_fill: None,
            image_fill: None,
        }
    }

    /// Updates slash diagonal metadata and keeps the legacy type field in sync.
    pub fn set_slash(&mut self, slash: HwpxDiagonalLine) {
        self.slash_type = slash.border_type.clone();
        self.slash = slash;
    }

    /// Updates back-slash diagonal metadata and keeps the legacy type field in sync.
    pub fn set_back_slash(&mut self, back_slash: HwpxDiagonalLine) {
        self.back_slash_type = back_slash.border_type.clone();
        self.back_slash = back_slash;
    }

    /// Clears every mutually exclusive border-fill brush payload.
    pub fn clear_fill_brush(&mut self) {
        self.fill = None;
        self.fill_hatch_style = None;
        self.gradient_fill = None;
        self.image_fill = None;
    }

    /// Sets a legacy `winBrush` fill and clears gradient/image payloads.
    pub fn set_win_brush_fill(
        &mut self,
        face_color: impl Into<String>,
        hatch_color: impl Into<String>,
        alpha: impl Into<String>,
        hatch_style: Option<String>,
    ) {
        self.clear_fill_brush();
        self.fill = Some(HwpxFill::WinBrush {
            face_color: face_color.into(),
            hatch_color: hatch_color.into(),
            alpha: alpha.into(),
        });
        self.fill_hatch_style = hatch_style;
    }

    /// Sets a gradient fill and clears competing border-fill brush payloads.
    pub fn set_gradient_fill(&mut self, fill: HwpxGradientFill) {
        self.clear_fill_brush();
        self.gradient_fill = Some(fill);
    }

    /// Sets an image fill and clears competing border-fill brush payloads.
    pub fn set_image_fill(&mut self, fill: HwpxImageFill) {
        self.clear_fill_brush();
        self.image_fill = Some(fill);
    }

    /// Returns the slash diagonal type after reconciling legacy and rich fields.
    pub fn effective_slash_type(&self) -> &str {
        self.effective_diagonal_type(&self.slash, &self.slash_type)
    }

    /// Returns the back-slash diagonal type after reconciling legacy and rich fields.
    pub fn effective_back_slash_type(&self) -> &str {
        self.effective_diagonal_type(&self.back_slash, &self.back_slash_type)
    }

    pub(crate) fn active_fill_brush(&self) -> ActiveBorderFillBrush<'_> {
        debug_assert!(
            self.fill_source_count() <= 1,
            "HwpxBorderFill has conflicting fill payloads: fill={}, gradient_fill={}, image_fill={}",
            self.fill.is_some(),
            self.gradient_fill.is_some(),
            self.image_fill.is_some()
        );

        if let Some(fill) = &self.image_fill {
            return ActiveBorderFillBrush::Image(fill);
        }
        if let Some(fill) = &self.gradient_fill {
            return ActiveBorderFillBrush::Gradient(fill);
        }
        match self.fill.as_ref() {
            Some(HwpxFill::WinBrush { face_color, hatch_color, alpha }) => {
                ActiveBorderFillBrush::WinBrush {
                    face_color,
                    hatch_color,
                    hatch_style: self.fill_hatch_style.as_deref(),
                    alpha,
                }
            }
            None => ActiveBorderFillBrush::None,
        }
    }

    pub(crate) fn fill_source_count(&self) -> usize {
        usize::from(self.fill.is_some())
            + usize::from(self.gradient_fill.is_some())
            + usize::from(self.image_fill.is_some())
    }

    fn effective_diagonal_type<'a>(
        &self,
        diagonal: &'a HwpxDiagonalLine,
        legacy_border_type: &'a str,
    ) -> &'a str {
        if diagonal.border_type != "NONE" {
            diagonal.border_type.as_str()
        } else {
            legacy_border_type
        }
    }

    /// Default border fill id=1: empty borders, no fill (used for page borders).
    ///
    /// Matches the first entry of the legacy `BORDER_FILLS_XML` constant.
    pub fn default_page_border() -> Self {
        let none_border = HwpxBorderLine::default(); // NONE, 0.1 mm, #000000
        Self {
            id: 1,
            three_d: false,
            shadow: false,
            center_line: "NONE".into(),
            left: none_border.clone(),
            right: none_border.clone(),
            top: none_border.clone(),
            bottom: none_border.clone(),
            diagonal: Some(HwpxBorderLine {
                line_type: "SOLID".into(),
                ..HwpxBorderLine::default()
            }),
            slash_type: "NONE".into(),
            back_slash_type: "NONE".into(),
            slash: HwpxDiagonalLine::default(),
            back_slash: HwpxDiagonalLine::default(),
            fill: None,
            fill_hatch_style: None,
            gradient_fill: None,
            image_fill: None,
        }
    }

    /// Default border fill id=2: char background with `winBrush` fill.
    ///
    /// This is referenced by every `<hh:charPr borderFillIDRef="2">`.
    /// Matches the second entry of the legacy `BORDER_FILLS_XML` constant.
    pub fn default_char_background() -> Self {
        let none_border = HwpxBorderLine::default();
        Self {
            id: 2,
            three_d: false,
            shadow: false,
            center_line: "NONE".into(),
            left: none_border.clone(),
            right: none_border.clone(),
            top: none_border.clone(),
            bottom: none_border.clone(),
            diagonal: Some(HwpxBorderLine {
                line_type: "SOLID".into(),
                ..HwpxBorderLine::default()
            }),
            slash_type: "NONE".into(),
            back_slash_type: "NONE".into(),
            slash: HwpxDiagonalLine::default(),
            back_slash: HwpxDiagonalLine::default(),
            fill: Some(HwpxFill::WinBrush {
                face_color: "none".into(),
                hatch_color: "#FF000000".into(),
                alpha: "0".into(),
            }),
            fill_hatch_style: None,
            gradient_fill: None,
            image_fill: None,
        }
    }

    /// Default border fill id=3: SOLID borders on all 4 sides (used for table cells).
    ///
    /// Matches the third entry of the legacy `BORDER_FILLS_XML` constant.
    pub fn default_table_border() -> Self {
        let solid_border = HwpxBorderLine {
            line_type: "SOLID".into(),
            width: "0.12 mm".into(),
            color: "#000000".into(),
        };
        Self {
            id: 3,
            three_d: false,
            shadow: false,
            center_line: "NONE".into(),
            left: solid_border.clone(),
            right: solid_border.clone(),
            top: solid_border.clone(),
            bottom: solid_border.clone(),
            diagonal: Some(HwpxBorderLine {
                line_type: "SOLID".into(),
                ..HwpxBorderLine::default()
            }),
            slash_type: "NONE".into(),
            back_slash_type: "NONE".into(),
            slash: HwpxDiagonalLine::default(),
            back_slash: HwpxDiagonalLine::default(),
            fill: None,
            fill_hatch_style: None,
            gradient_fill: None,
            image_fill: None,
        }
    }
}

// ── Default shape definitions ────────────────────────────────────

/// Returns the 7 default character shapes for Modern (한글 2022+).
///
/// Modern header style defaults.
///
/// ```text
/// id=0: 함초롬바탕 10pt #000000  (바탕글/본문/개요1-7/캡션)
/// id=1: 함초롬돋움 10pt #000000  (쪽 번호)
/// id=2: 함초롬돋움  9pt #000000  (머리말)
/// id=3: 함초롬바탕  9pt #000000  (각주/미주)
/// id=4: 함초롬돋움  9pt #000000  (메모)
/// id=5: 함초롬돋움 16pt #2E74B5  (차례 제목)
/// id=6: 함초롬돋움 11pt #000000  (차례 1-3)
/// ```
///
/// The caller resolves both family slots against the original registered fonts.
/// Batang follows the body character shape when a body is known.
pub(crate) fn default_char_shapes_modern(
    dotum: FontIndex,
    batang: FontIndex,
) -> [HwpxCharShape; 7] {
    let batang_ref = HwpxFontRef {
        hangul: batang,
        latin: batang,
        hanja: batang,
        japanese: batang,
        other: batang,
        symbol: batang,
        user: batang,
    };
    let dotum_ref = HwpxFontRef {
        hangul: dotum,
        latin: dotum,
        hanja: dotum,
        japanese: dotum,
        other: dotum,
        symbol: dotum,
        user: dotum,
    };

    let base = HwpxCharShape {
        font_ref: batang_ref,
        height: HwpUnit::new(1000).unwrap(), // 10pt
        text_color: Color::BLACK,
        shade_color: None,
        bold: false,
        italic: false,
        underline_type: UnderlineType::None,
        underline_shape: UnderlineShape::Solid,
        underline_color: None,
        strikeout_shape: StrikeoutShape::None,
        strikeout_color: None,
        vertical_position: VerticalPosition::Normal,
        outline_type: OutlineType::None,
        shadow: CharShadow::DEFAULT,
        emboss_type: EmbossType::None,
        engrave_type: EngraveType::None,
        emphasis: EmphasisType::None,
        ratio: 100,
        spacing: 0,
        rel_sz: 100,
        char_offset: 0,
        use_kerning: false,
        use_font_space: false,
        border_fill_id: None,
    };

    [
        // id=0: 함초롬바탕 10pt black (바탕글/본문/개요1-7/캡션)
        base.clone(),
        // id=1: 함초롬돋움 10pt black (쪽 번호)
        HwpxCharShape { font_ref: dotum_ref, ..base.clone() },
        // id=2: 함초롬돋움 9pt black (머리말)
        HwpxCharShape { font_ref: dotum_ref, height: HwpUnit::new(900).unwrap(), ..base.clone() },
        // id=3: 함초롬바탕 9pt black (각주/미주)
        HwpxCharShape { height: HwpUnit::new(900).unwrap(), ..base.clone() },
        // id=4: 함초롬돋움 9pt black (메모)
        HwpxCharShape { font_ref: dotum_ref, height: HwpUnit::new(900).unwrap(), ..base.clone() },
        // id=5: 함초롬돋움 16pt #2E74B5 (차례 제목)
        HwpxCharShape {
            font_ref: dotum_ref,
            height: HwpUnit::new(1600).unwrap(),
            text_color: Color::from_rgb(0x2E, 0x74, 0xB5),
            ..base.clone()
        },
        // id=6: 함초롬돋움 11pt black (차례 1-3)
        HwpxCharShape { font_ref: dotum_ref, height: HwpUnit::new(1100).unwrap(), ..base },
    ]
}

/// Returns the 20 default paragraph shapes for Modern (한글 2022+).
///
/// Modern header style defaults.
///
/// Values are in HWPUNIT (1pt = 100 HWPUNIT).
pub(crate) fn default_para_shapes_modern() -> [HwpxParaShape; 20] {
    let justify = Alignment::Justify;
    let left = Alignment::Left;

    // Base: JUSTIFY, no margins/indent, 160% line spacing, no widow/orphan
    let base = HwpxParaShape {
        alignment: justify,
        margin_left: ParagraphMeasure::from_hwp_unit(HwpUnit::ZERO),
        margin_right: ParagraphMeasure::from_hwp_unit(HwpUnit::ZERO),
        indent: ParagraphMeasure::from_hwp_unit(HwpUnit::ZERO),
        spacing_before: ParagraphMeasure::from_hwp_unit(HwpUnit::ZERO),
        spacing_after: ParagraphMeasure::from_hwp_unit(HwpUnit::ZERO),
        line_spacing: 160,
        line_spacing_type: LineSpacingType::Percentage,
        snap_to_grid: true,
        break_type: BreakType::None,
        keep_with_next: false,
        keep_lines_together: false,
        widow_orphan: false,
        break_latin_word: WordBreakType::KeepWord,
        break_non_latin_word: WordBreakType::KeepWord,
        line_wrap: "BREAK".to_string(),
        border_fill_id: None,
        heading_type: HeadingType::None,
        heading_id_ref: 0,
        heading_level: 0,
        checked: false,
        tab_pr_id_ref: 0,
        condense: 0,
        ..HwpxParaShape::default()
    };

    [
        //  0: 바탕글 — JUSTIFY left=0 160%
        base.clone(),
        //  1: 본문 — JUSTIFY left=1500 160%
        HwpxParaShape {
            margin_left: ParagraphMeasure::from_hwp_unit(HwpUnit::new(750).unwrap()),
            ..base.clone()
        },
        //  2: 개요 1 — JUSTIFY left=1000 160% OUTLINE level=0
        HwpxParaShape {
            margin_left: ParagraphMeasure::from_hwp_unit(HwpUnit::new(500).unwrap()),
            heading_type: HeadingType::Outline,
            heading_id_ref: 0,
            heading_level: 0,
            tab_pr_id_ref: 1,
            condense: 20,
            ..base.clone()
        },
        //  3: 개요 2 — JUSTIFY left=2000 160% OUTLINE level=1
        HwpxParaShape {
            margin_left: ParagraphMeasure::from_hwp_unit(HwpUnit::new(1000).unwrap()),
            heading_type: HeadingType::Outline,
            heading_id_ref: 0,
            heading_level: 1,
            tab_pr_id_ref: 1,
            condense: 20,
            ..base.clone()
        },
        //  4: 개요 3 — JUSTIFY left=3000 160% OUTLINE level=2
        HwpxParaShape {
            margin_left: ParagraphMeasure::from_hwp_unit(HwpUnit::new(1500).unwrap()),
            heading_type: HeadingType::Outline,
            heading_id_ref: 0,
            heading_level: 2,
            tab_pr_id_ref: 1,
            condense: 20,
            ..base.clone()
        },
        //  5: 개요 4 — JUSTIFY left=4000 160% OUTLINE level=3
        HwpxParaShape {
            margin_left: ParagraphMeasure::from_hwp_unit(HwpUnit::new(2000).unwrap()),
            heading_type: HeadingType::Outline,
            heading_id_ref: 0,
            heading_level: 3,
            tab_pr_id_ref: 1,
            condense: 20,
            ..base.clone()
        },
        //  6: 개요 5 — JUSTIFY left=5000 160% OUTLINE level=4
        HwpxParaShape {
            margin_left: ParagraphMeasure::from_hwp_unit(HwpUnit::new(2500).unwrap()),
            heading_type: HeadingType::Outline,
            heading_id_ref: 0,
            heading_level: 4,
            tab_pr_id_ref: 1,
            condense: 20,
            ..base.clone()
        },
        //  7: 개요 6 — JUSTIFY left=6000 160% OUTLINE level=5
        HwpxParaShape {
            margin_left: ParagraphMeasure::from_hwp_unit(HwpUnit::new(3000).unwrap()),
            heading_type: HeadingType::Outline,
            heading_id_ref: 0,
            heading_level: 5,
            tab_pr_id_ref: 1,
            condense: 20,
            ..base.clone()
        },
        //  8: 개요 7 — JUSTIFY left=7000 160% OUTLINE level=6
        HwpxParaShape {
            margin_left: ParagraphMeasure::from_hwp_unit(HwpUnit::new(3500).unwrap()),
            heading_type: HeadingType::Outline,
            heading_id_ref: 0,
            heading_level: 6,
            tab_pr_id_ref: 1,
            condense: 20,
            ..base.clone()
        },
        //  9: 머리말 — JUSTIFY left=0 150%
        HwpxParaShape { line_spacing: 150, ..base.clone() },
        // 10: 각주/미주 — JUSTIFY indent=-655 HWPUNIT (-6.55 pt), 130%
        HwpxParaShape {
            indent: ParagraphMeasure::from_hwp_unit(HwpUnit::new(-655).unwrap()),
            line_spacing: 130,
            ..base.clone()
        },
        // 11: 메모 — LEFT left=0 130%
        HwpxParaShape { alignment: left, line_spacing: 130, ..base.clone() },
        // 12: 차례 제목 — LEFT left=0 prev=1200 next=300 160%
        HwpxParaShape {
            alignment: left,
            spacing_before: ParagraphMeasure::from_hwp_unit(HwpUnit::new(600).unwrap()),
            spacing_after: ParagraphMeasure::from_hwp_unit(HwpUnit::new(150).unwrap()),
            ..base.clone()
        },
        // 13: 차례 1 — LEFT left=0 next=700 160%
        HwpxParaShape {
            alignment: left,
            spacing_after: ParagraphMeasure::from_hwp_unit(HwpUnit::new(350).unwrap()),
            ..base.clone()
        },
        // 14: 차례 2 — LEFT left=1100 next=700 160%
        HwpxParaShape {
            alignment: left,
            margin_left: ParagraphMeasure::from_hwp_unit(HwpUnit::new(550).unwrap()),
            spacing_after: ParagraphMeasure::from_hwp_unit(HwpUnit::new(350).unwrap()),
            ..base.clone()
        },
        // 15: 차례 3 — LEFT left=2200 next=700 160%
        HwpxParaShape {
            alignment: left,
            margin_left: ParagraphMeasure::from_hwp_unit(HwpUnit::new(1100).unwrap()),
            spacing_after: ParagraphMeasure::from_hwp_unit(HwpUnit::new(350).unwrap()),
            ..base.clone()
        },
        // 16: 개요 9 (style 10→paraPr 16) — JUSTIFY left=9000 160% OUTLINE level=8
        HwpxParaShape {
            margin_left: ParagraphMeasure::from_hwp_unit(HwpUnit::new(4500).unwrap()),
            heading_type: HeadingType::Outline,
            heading_id_ref: 0,
            heading_level: 8,
            tab_pr_id_ref: 1,
            condense: 20,
            ..base.clone()
        },
        // 17: 개요 10 (style 11→paraPr 17) — JUSTIFY left=10000 160% OUTLINE level=9
        HwpxParaShape {
            margin_left: ParagraphMeasure::from_hwp_unit(HwpUnit::new(5000).unwrap()),
            heading_type: HeadingType::Outline,
            heading_id_ref: 0,
            heading_level: 9,
            tab_pr_id_ref: 1,
            condense: 20,
            ..base.clone()
        },
        // 18: 개요 8 (style 9→paraPr 18) — JUSTIFY left=8000 160% OUTLINE level=7
        HwpxParaShape {
            margin_left: ParagraphMeasure::from_hwp_unit(HwpUnit::new(4000).unwrap()),
            heading_type: HeadingType::Outline,
            heading_id_ref: 0,
            heading_level: 7,
            tab_pr_id_ref: 1,
            condense: 20,
            ..base.clone()
        },
        // 19: 캡션 — JUSTIFY left=0 next=800 150%
        HwpxParaShape {
            line_spacing: 150,
            spacing_after: ParagraphMeasure::from_hwp_unit(HwpUnit::new(400).unwrap()),
            ..base
        },
    ]
}

// ── Style Store ──────────────────────────────────────────────────

/// HWPX-specific style storage populated from `header.xml`.
///
/// Unlike Blueprint's `StyleRegistry`, this has no inheritance or
/// template merging — it holds exactly what was parsed from the file.
///
/// # Index Safety
///
/// All accessors return `HwpxResult<&T>` to guard against invalid
/// indices from malformed HWPX files.
///
/// # Examples
///
/// ```
/// use hwpforge_smithy_hwpx::HwpxStyleStore;
/// use hwpforge_foundation::CharShapeIndex;
///
/// let store = HwpxStyleStore::new();
/// assert!(store.char_shape(CharShapeIndex::new(0)).is_err());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct HwpxStyleStore {
    /// The 한글 version style set used when injecting default styles.
    style_set: HancomStyleSet,
    fonts: Vec<HwpxFont>,
    #[serde(skip)]
    #[cfg_attr(feature = "schemars", schemars(skip))]
    font_positions: BTreeMap<String, Vec<usize>>,
    char_shapes: Vec<HwpxCharShape>,
    para_shapes: Vec<HwpxParaShape>,
    pub(crate) styles: Vec<HwpxStyle>,
    #[serde(serialize_with = "serialize_positions")]
    pub(crate) style_positions: std::sync::Arc<Vec<usize>>,
    #[serde(skip)]
    style_references: std::sync::Arc<Vec<usize>>,
    border_fills: Vec<HwpxBorderFill>,
    numberings: Vec<NumberingDef>,
    bullets: Vec<BulletDef>,
    tabs: Vec<TabDef>,
    #[serde(default, skip_serializing_if = "fidelity::HeaderFidelity::is_empty")]
    pub(crate) header_fidelity: fidelity::HeaderFidelity,
    // Character references here are store-local, rebound once by the registry bridge.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) list_marker_layouts: BTreeMap<u32, ListMarkerLayout>,
    // Original percentages exist only between an import bridge and direct output.
    #[serde(skip)]
    #[cfg_attr(feature = "schemars", schemars(skip))]
    pub(crate) imported_percentages: BTreeMap<u32, f64>,
    // Packed physical minimum, authorized only by the import bridge.
    #[serde(skip)]
    #[cfg_attr(feature = "schemars", schemars(skip))]
    pub(crate) imported_atleast: BTreeMap<u32, i32>,
    #[serde(skip)]
    #[cfg_attr(feature = "schemars", schemars(skip))]
    pub(crate) imported_paragraph_marks: bool,
    #[serde(skip)]
    #[cfg_attr(feature = "schemars", schemars(skip))]
    pub(crate) imported_border_widths: BTreeMap<u32, [Option<i32>; 4]>,
    #[serde(skip)]
    #[cfg_attr(feature = "schemars", schemars(skip))]
    pub(crate) font_placement: Option<crate::font_placement::Plans>,
}

#[derive(Deserialize)]
struct StyleStoreWire {
    style_set: HancomStyleSet,
    fonts: Vec<HwpxFont>,
    char_shapes: Vec<HwpxCharShape>,
    para_shapes: Vec<HwpxParaShape>,
    pub(crate) styles: Vec<HwpxStyle>,
    pub(crate) style_positions: Vec<usize>,
    border_fills: Vec<HwpxBorderFill>,
    numberings: Vec<NumberingDef>,
    bullets: Vec<BulletDef>,
    tabs: Vec<TabDef>,
    #[serde(default, skip_serializing_if = "fidelity::HeaderFidelity::is_empty")]
    pub(crate) header_fidelity: fidelity::HeaderFidelity,
    // Character references here are store-local, rebound once by the registry bridge.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) list_marker_layouts: BTreeMap<u32, ListMarkerLayout>,
}

fn serialize_positions<S: serde::Serializer>(
    positions: &std::sync::Arc<Vec<usize>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    positions.as_ref().serialize(serializer)
}

impl<'de> Deserialize<'de> for HwpxStyleStore {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = StyleStoreWire::deserialize(deserializer)?;
        let mut store = Self {
            style_set: wire.style_set,
            fonts: wire.fonts,
            font_positions: BTreeMap::new(),
            char_shapes: wire.char_shapes,
            para_shapes: wire.para_shapes,
            styles: wire.styles,
            border_fills: wire.border_fills,
            numberings: wire.numberings,
            bullets: wire.bullets,
            tabs: wire.tabs,
            header_fidelity: wire.header_fidelity,
            list_marker_layouts: wire.list_marker_layouts,
            imported_percentages: BTreeMap::new(),
            imported_atleast: BTreeMap::new(),
            imported_paragraph_marks: false,
            imported_border_widths: BTreeMap::new(),
            font_placement: None,
            style_positions: std::sync::Arc::new(wire.style_positions),
            style_references: Default::default(),
        };
        for (index, font) in store.fonts.iter().enumerate() {
            store.font_positions.entry(font.lang.clone()).or_default().push(index);
        }
        store.rebuild_style_references().map_err(serde::de::Error::custom)?;
        crate::list_marker_layout::validate_requests(&store).map_err(serde::de::Error::custom)?;
        Ok(store)
    }
}

#[derive(Debug)]
pub(crate) struct RegistryStoreBuild {
    pub(crate) store: HwpxStyleStore,
    pub(crate) char_shape_map: Vec<CharShapeIndex>,
    pub(crate) para_shape_map: Vec<ParaShapeIndex>,
    pub(crate) warnings: Vec<RegistryBridgeWarning>,
}

impl HwpxStyleStore {
    fn rebuild_style_references(&mut self) -> HwpxResult<()> {
        let mut inverse = vec![usize::MAX; self.styles.len()];
        // 이것을 실패시키는 것: 중복 또는 누락 위치를 허용하거나 역표에 위치를 저장.
        if self.style_positions.len() != inverse.len() {
            return Err(crate::paragraph_measure::invalid(
                "style reference mapping must cover each definition once",
            ));
        }
        for (reference, &position) in self.style_positions.iter().enumerate() {
            let slot =
                inverse.get_mut(position).filter(|slot| **slot == usize::MAX).ok_or_else(|| {
                    crate::paragraph_measure::invalid(
                        "style reference mapping must cover each definition once",
                    )
                })?;
            *slot = reference;
        }
        self.style_references = std::sync::Arc::new(inverse);
        Ok(())
    }

    // 이것을 실패시키는 것: styles 정의 비교 생략.
    pub(crate) fn same_definitions(&self, other: &Self) -> bool {
        self.style_set == other.style_set
            && self.fonts == other.fonts
            && self.char_shapes == other.char_shapes
            && self.para_shapes == other.para_shapes
            && self.styles == other.styles
            && self.border_fills == other.border_fills
            && self.numberings == other.numberings
            && self.bullets == other.bullets
            && self.tabs == other.tabs
            && self.header_fidelity == other.header_fidelity
            && self.list_marker_layouts == other.list_marker_layouts
    }

    pub(crate) fn inverse_style_positions(&self) -> std::sync::Arc<Vec<usize>> {
        self.style_references.clone()
    }

    /// Output labels are dense; all references in the store and Core are positions.
    /// Keep public definition id fields for 0.16 compatibility, but never emit gaps.
    pub(crate) fn numbered_for_output(&self) -> Self {
        let mut out = self.clone();
        let mut fonts = std::collections::BTreeMap::<String, u32>::new();
        for font in &mut out.fonts {
            let position = fonts.entry(font.lang.clone()).or_default();
            font.id = *position;
            *position += 1;
        }
        macro_rules! renumber {
            ($defs:expr, $base:expr) => {
                for (index, def) in $defs.iter_mut().enumerate() {
                    def.id = index as u32 + $base;
                }
            };
        }
        renumber!(out.border_fills, 1);
        renumber!(out.numberings, 1);
        renumber!(out.bullets, 1);
        renumber!(out.styles, 0);
        // Built-in 0/1/2 remain available to existing authoring callers.
        out.tabs.extend(TabDef::defaults().into_iter().skip(out.tabs.len()));
        renumber!(out.tabs, 0);
        out
    }

    /// Retains the HWP5 font-line-height flag for an imported paragraph definition.
    pub fn set_para_font_line_height(
        &mut self,
        index: ParaShapeIndex,
        value: u32,
    ) -> HwpxResult<()> {
        self.para_shape_mut(index)?.font_line_height = value;
        Ok(())
    }

    /// Creates an empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a new style store with the given font registered for all 7 language groups
    /// (HANGUL, LATIN, HANJA, JAPANESE, OTHER, SYMBOL, USER).
    ///
    /// This eliminates the common boilerplate of manually pushing fonts for each language.
    ///
    /// # Examples
    ///
    /// ```
    /// use hwpforge_smithy_hwpx::style_store::HwpxStyleStore;
    ///
    /// let store = HwpxStyleStore::with_default_fonts("함초롬돋움");
    /// assert_eq!(store.font_count(), 7);
    /// ```
    pub fn with_default_fonts(font_name: &str) -> Self {
        let mut store: Self = Self::new();
        let langs: [&str; 7] = ["HANGUL", "LATIN", "HANJA", "JAPANESE", "OTHER", "SYMBOL", "USER"];
        for &lang in &langs {
            // `fontRef` indices are group-local in HWPX, so a single default font
            // per language group must always use local id 0.
            store.push_font(HwpxFont::new(0, font_name, lang));
        }
        store
    }

    /// Returns the style set used by this store.
    pub fn style_set(&self) -> HancomStyleSet {
        self.style_set
    }

    /// Creates a store from a Blueprint [`StyleRegistry`] using the default
    /// style set ([`HancomStyleSet::Modern`]).
    ///
    /// This is the **bridge** that lets the MD → Core → HWPX pipeline
    /// carry resolved styles all the way through to the HWPX encoder.
    ///
    /// This method only builds the HWPX-side style store. Callers with a
    /// registry-backed `Document` must rebind its registry-local char/para
    /// shape indices to store-local ids before encoding; otherwise `section*.xml`
    /// can point at the wrong shape definitions. Use [`crate::HwpxRegistryBridge`]
    /// for that boundary.
    ///
    /// To target a specific 한글 version, use [`from_registry_with`][Self::from_registry_with].
    pub fn from_registry(registry: &StyleRegistry) -> HwpxResult<Self> {
        Self::from_registry_with(registry, HancomStyleSet::default())
    }

    /// Creates a store from a Blueprint [`StyleRegistry`] with a specific style set.
    ///
    /// The `style_set` controls which default styles are injected:
    /// - [`Classic`][HancomStyleSet::Classic] — 18 styles (한글 2014–2020)
    /// - [`Modern`][HancomStyleSet::Modern] — 22 styles (한글 2022+)
    /// - [`Latest`][HancomStyleSet::Latest] — 23 styles (한글 2025+)
    ///
    /// Built-in text character shapes use the body style's font slot when the
    /// registry identifies a body style. Otherwise the existing default slots
    /// (0 and, when available, 1) are preserved. An empty registry uses 함초롬바탕.
    /// Template styles continue with their recorded next style, or themselves.
    ///
    /// Shapes with nonempty range tables reuse the first position whose other
    /// source values and projected HWPX contents agree. Empty tables retain
    /// append order. Registry-local references require [`crate::HwpxRegistryBridge`].
    /// The resulting positions and store references survive store JSON round trips.
    ///
    /// Mapping:
    /// - `registry.fonts` → [`HwpxFont`] (copied to all 7 language groups)
    /// - `registry.char_shapes` → [`HwpxCharShape`] (font ref mirrors same index for all lang groups)
    /// - `registry.para_shapes` → [`HwpxParaShape`]
    /// - `registry.style_entries()` → [`HwpxStyle`] (PARA type, Korean langID)
    pub fn from_registry_with(
        registry: &StyleRegistry,
        style_set: HancomStyleSet,
    ) -> HwpxResult<Self> {
        Ok(Self::from_registry_with_mappings(registry, style_set, ListHeadPolicy::Template)?.store)
    }

    pub(crate) fn from_registry_with_mappings(
        registry: &StyleRegistry,
        style_set: HancomStyleSet,
        list_policy: ListHeadPolicy,
    ) -> HwpxResult<RegistryStoreBuild> {
        if registry.border_fill(1).is_some() {
            return Err(HwpxError::InvalidStructure {
                detail: "registry border definitions require HwpxRegistryBridge::from_registry_for_import".into(),
            });
        }
        build_store_from_registry_with(registry, style_set, list_policy)
    }

    pub(crate) fn from_registry_import_mappings(
        registry: &StyleRegistry,
        style_set: HancomStyleSet,
    ) -> HwpxResult<RegistryStoreBuild> {
        if registry.char_shapes.iter().any(|s| s.char_border_fill_id.is_some())
            || registry.para_shapes.iter().any(|s| s.border_fill_id.is_some())
        {
            return Err(HwpxError::InvalidStructure {
                detail:
                    "import border definitions currently support table and cell references only"
                        .into(),
            });
        }
        let mut built =
            build_store_from_registry_with(registry, style_set, ListHeadPolicy::PreserveEffective)?;
        for (shape, position) in registry.para_shapes.iter().zip(&built.para_shape_map) {
            if shape.line_spacing_type == LineSpacingType::AtLeast {
                let source =
                    u32::try_from(position.get()).map_err(|_| HwpxError::InvalidStructure {
                        detail: "paragraph shape position overflow".into(),
                    })?;
                let packed = built.store.para_shape(*position)?.line_spacing;
                built.store.imported_atleast.insert(source, packed);
            }
            let original = shape.line_spacing_value;
            if shape.line_spacing_type == LineSpacingType::Percentage
                && original > 0.
                && original.round() <= f64::from(i32::MAX)
            {
                let position =
                    u32::try_from(position.get()).map_err(|_| HwpxError::InvalidStructure {
                        detail: "paragraph shape position overflow".into(),
                    })?;
                built.store.imported_percentages.insert(position, original);
            }
        }
        Ok(built)
    }

    // ── Fonts ────────────────────────────────────────────────────

    /// Appends a font and returns its zero-based position in the complete font
    /// vector, as used by [`Self::font`]. HWPX `fontRef` fields instead use
    /// positions within each language group. The supplied `id` is ignored
    /// for lookup and renumbered within its language group when encoding.
    pub fn push_font(&mut self, font: HwpxFont) -> FontIndex {
        let idx = FontIndex::new(self.fonts.len());
        self.font_positions.entry(font.lang.clone()).or_default().push(idx.get());
        self.fonts.push(font);
        idx
    }

    pub(crate) fn language_font(&self, language: &str, index: usize) -> Option<&HwpxFont> {
        self.fonts.get(*self.font_positions.get(language)?.get(index)?)
    }

    /// Returns the font at the zero-based position in the complete font vector.
    pub fn font(&self, index: FontIndex) -> HwpxResult<&HwpxFont> {
        self.fonts.get(index.get()).ok_or_else(|| HwpxError::IndexOutOfBounds {
            kind: "font",
            index: index.get() as u32,
            max: self.fonts.len() as u32,
        })
    }

    /// Returns the number of fonts.
    pub fn font_count(&self) -> usize {
        self.fonts.len()
    }

    /// Replaces all font entries matching `old_face` with `new_face`.
    ///
    /// This is used by the restyle tool to change the base font of a decoded
    /// document without destroying char/para shape indices. Font entries are
    /// replicated across 7 language groups, so all matching entries are updated.
    ///
    /// Specialty fonts (e.g., D2Coding for code blocks) are preserved because
    /// they don't match `old_face`. A replaced entry whose name changes loses
    /// its kind, substitute and classification (they described the old face).
    /// The encoder writes TTF and omits the substitute and classification.
    pub fn replace_font(&mut self, old_face: &str, new_face: &str) {
        for font in &mut self.fonts {
            if font.face_name == old_face {
                // The kind, substitute and classification described the old
                // face; a different face's are not known. 이것을 실패시키는
                // 것: 초기화 생략(`replace_font_clears_metadata_of_a_new_face`) /
                // 같은 이름에서도 초기화.
                if new_face != old_face {
                    font.font_type = None;
                    font.substitute = None;
                    font.type_info = None;
                }
                font.face_name = new_face.to_string();
            }
        }
    }

    pub(crate) fn finalize_font_placement(&mut self) -> HwpxResult<()> {
        let Some(plans) = self.font_placement.take() else { return Ok(()) };
        plans.validate(self)?;
        for layout in self.list_marker_layouts.values_mut() {
            if let Some(id) = &mut layout.char_shape {
                *id = plans.final_id(*id)?;
            }
        }
        self.char_shapes.truncate(plans.base_count);
        Ok(())
    }

    // ── Character Shapes ─────────────────────────────────────────

    /// Appends a char shape and returns its zero-based position.
    pub fn push_char_shape(&mut self, shape: HwpxCharShape) -> CharShapeIndex {
        let idx = CharShapeIndex::new(self.char_shapes.len());
        self.char_shapes.push(shape);
        idx
    }

    /// Returns the char shape at `index`.
    pub fn char_shape(&self, index: CharShapeIndex) -> HwpxResult<&HwpxCharShape> {
        self.char_shapes.get(index.get()).ok_or_else(|| HwpxError::IndexOutOfBounds {
            kind: "char_shape",
            index: index.get() as u32,
            max: self.char_shapes.len() as u32,
        })
    }

    /// Returns the number of char shapes.
    pub fn char_shape_count(&self) -> usize {
        self.char_shapes.len()
    }

    /// Returns a mutable reference to the char shape at `index`.
    ///
    /// Allows adjusting an existing definition in place — e.g. restyling the
    /// document default char shape (index 0), which every preset pre-seeds
    /// and [`Self::push_char_shape`] therefore cannot reach.
    pub fn char_shape_mut(&mut self, index: CharShapeIndex) -> HwpxResult<&mut HwpxCharShape> {
        let max = self.char_shapes.len() as u32;
        self.char_shapes.get_mut(index.get()).ok_or(HwpxError::IndexOutOfBounds {
            kind: "char_shape",
            index: index.get() as u32,
            max,
        })
    }

    // ── Paragraph Shapes ─────────────────────────────────────────

    /// Appends a para shape and returns its zero-based position.
    pub fn push_para_shape(&mut self, shape: HwpxParaShape) -> ParaShapeIndex {
        let idx = ParaShapeIndex::new(self.para_shapes.len());
        self.para_shapes.push(shape);
        idx
    }

    /// Returns the para shape at `index`.
    pub fn para_shape(&self, index: ParaShapeIndex) -> HwpxResult<&HwpxParaShape> {
        self.para_shapes.get(index.get()).ok_or_else(|| HwpxError::IndexOutOfBounds {
            kind: "para_shape",
            index: index.get() as u32,
            max: self.para_shapes.len() as u32,
        })
    }

    /// Returns the number of para shapes.
    pub fn para_shape_count(&self) -> usize {
        self.para_shapes.len()
    }

    /// Returns a mutable reference to the para shape at `index`.
    ///
    /// Used by HWP5 → HWPX style projection to apply outline-level
    /// overrides derived from Style records ("개요 N") whose true level
    /// exceeds what HWP5 wire bits (3 bits, cap 6) can represent.
    pub fn para_shape_mut(&mut self, index: ParaShapeIndex) -> HwpxResult<&mut HwpxParaShape> {
        let max = self.para_shapes.len() as u32;
        self.para_shapes.get_mut(index.get()).ok_or(HwpxError::IndexOutOfBounds {
            kind: "para_shape",
            index: index.get() as u32,
            max,
        })
    }

    // ── Iterators ────────────────────────────────────────────────

    /// Returns an iterator over all fonts in the store.
    pub fn iter_fonts(&self) -> impl Iterator<Item = &HwpxFont> {
        self.fonts.iter()
    }

    /// Returns an iterator over all character shapes in the store.
    pub fn iter_char_shapes(&self) -> impl Iterator<Item = &HwpxCharShape> {
        self.char_shapes.iter()
    }

    /// Returns an iterator over all paragraph shapes in the store.
    pub fn iter_para_shapes(&self) -> impl Iterator<Item = &HwpxParaShape> {
        self.para_shapes.iter()
    }

    // ── Styles ───────────────────────────────────────────────────

    /// Appends a style at the next zero-based position. The supplied `id` is
    /// ignored for lookup and renumbered when encoding.
    pub fn push_style(&mut self, style: HwpxStyle) {
        std::sync::Arc::make_mut(&mut self.style_positions).push(self.styles.len());
        std::sync::Arc::make_mut(&mut self.style_references).push(self.styles.len());
        self.styles.push(style);
    }

    /// Projects an optional reference to the effective output position.
    pub fn effective_style_position(&self, reference: Option<StyleRef>) -> HwpxResult<usize> {
        reference.map_or(Ok(0), |r| self.style_position(r))
    }

    pub(crate) fn project_style_references(&self, value: &mut serde_json::Value) -> HwpxResult<()> {
        match value {
            serde_json::Value::Object(fields) => {
                if fields.get("runs").is_some_and(serde_json::Value::is_array)
                    && fields.get("para_shape_id").is_some_and(serde_json::Value::is_u64)
                {
                    let reference = fields
                        .get("style_ref")
                        .and_then(|v| v.as_u64())
                        .map(|r| StyleRef::new(r as usize));
                    fields.insert(
                        "style_ref".into(),
                        serde_json::json!(self.effective_style_position(reference)?),
                    );
                }
                for value in fields.values_mut() {
                    self.project_style_references(value)?;
                }
            }
            serde_json::Value::Array(values) => {
                for value in values {
                    self.project_style_references(value)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Resolves a document reference to its wire definition position.
    pub fn style_position(&self, reference: hwpforge_foundation::StyleRef) -> HwpxResult<usize> {
        self.style_positions.get(reference.get()).copied().ok_or(HwpxError::IndexOutOfBounds {
            kind: "style_ref",
            index: reference.get() as u32,
            max: self.style_positions.len() as u32,
        })
    }

    /// Returns the document reference for a wire definition position.
    pub fn style_ref_at(&self, position: usize) -> Option<hwpforge_foundation::StyleRef> {
        self.style_references.get(position).copied().map(hwpforge_foundation::StyleRef::new)
    }

    /// Returns the style at the zero-based position `index`, ignoring its `id`.
    pub fn style(&self, index: usize) -> HwpxResult<&HwpxStyle> {
        self.styles.get(index).ok_or(HwpxError::IndexOutOfBounds {
            kind: "style",
            index: index as u32,
            max: self.styles.len() as u32,
        })
    }

    /// Returns the number of styles.
    pub fn style_count(&self) -> usize {
        self.styles.len()
    }

    /// Returns an iterator over all styles in the store.
    pub fn iter_styles(&self) -> impl Iterator<Item = &HwpxStyle> {
        self.styles.iter()
    }

    // ── Border Fills ─────────────────────────────────────────────

    /// Appends a border fill and returns its 1-based position, usable directly
    /// in body references. The supplied `id` is ignored for lookup and is
    /// renumbered to the position when encoding.
    pub fn push_border_fill(&mut self, bf: HwpxBorderFill) -> u32 {
        self.border_fills.push(bf);
        self.border_fills.len() as u32
    }

    /// Returns the `id`-th border fill (1-based position, not its public `id` label).
    ///
    /// # Errors
    ///
    /// Returns [`HwpxError::IndexOutOfBounds`] if the position is zero or out of range.
    pub fn border_fill(&self, id: u32) -> HwpxResult<&HwpxBorderFill> {
        id.checked_sub(1).and_then(|index| self.border_fills.get(index as usize)).ok_or(
            HwpxError::IndexOutOfBounds {
                kind: "border_fill",
                index: id,
                max: self.border_fills.len() as u32,
            },
        )
    }

    /// Returns the number of border fills in the store.
    pub fn border_fill_count(&self) -> usize {
        self.border_fills.len()
    }

    /// Returns an iterator over all border fills in the store.
    pub fn iter_border_fills(&self) -> impl Iterator<Item = &HwpxBorderFill> {
        self.border_fills.iter()
    }

    /// Appends a numbering definition at the next one-based position.
    /// References use this position; the supplied `id` is ignored and
    /// renumbered when encoding.
    pub fn push_numbering(&mut self, ndef: NumberingDef) {
        self.numberings.push(ndef);
    }

    /// Appends a bullet definition at the next one-based position.
    /// References use this position; the supplied `id` is ignored and
    /// renumbered when encoding.
    pub fn push_bullet(&mut self, bullet: BulletDef) {
        self.bullets.push(bullet);
    }

    /// Sets the preserved layout of one existing numbering or bullet paragraph head.
    ///
    /// `position` is the one-based definition position, not its public ID label.
    /// `level` uses the Core head level (one-based for HWP5); bullet storage maps
    /// it to the wire's zero-based level, just like the ordinary bullet writer.
    /// Width and text distance are signed; `offset_in_hwpunit` selects HWPUNIT
    /// instead of percent. `char_pr_id_ref == u32::MAX` means inherit.
    /// Values are carried in the existing private fidelity/JSON path, without
    /// adding fields to Core paragraph heads. Reference validation still applies.
    ///
    /// # Errors
    /// Returns an error for an absent definition/level or unsupported heading/alignment.
    #[allow(clippy::too_many_arguments)]
    pub fn set_paragraph_head_metrics(
        &mut self,
        kind: HeadingType,
        position: u32,
        level: u32,
        align: Alignment,
        use_inst_width: bool,
        auto_indent: bool,
        width_adjust: i32,
        text_offset: i32,
        offset_in_hwpunit: bool,
        char_pr_id_ref: u32,
    ) -> HwpxResult<()> {
        let invalid = || HwpxError::InvalidStructure {
            detail: format!(
                "paragraph head metrics: invalid {kind:?} position {position} level {level}"
            ),
        };
        let index = position.checked_sub(1).ok_or_else(invalid)? as usize;
        let (target, wire_level, default_width) = match kind {
            HeadingType::Number | HeadingType::Outline => {
                if !self
                    .numberings
                    .get(index)
                    .is_some_and(|d| d.levels.iter().any(|h| h.level == level))
                {
                    return Err(invalid());
                }
                (&mut self.header_fidelity.numbering, level, 1)
            }
            HeadingType::Bullet => {
                if self.bullets.get(index).is_none_or(|d| d.para_head.level != level) {
                    return Err(invalid());
                }
                (&mut self.header_fidelity.bullet, level.saturating_sub(1), 0)
            }
            _ => return Err(invalid()),
        };
        let align = match align {
            Alignment::Left => "LEFT",
            Alignment::Center => "CENTER",
            Alignment::Right => "RIGHT",
            _ => return Err(invalid()),
        };
        let metrics = fidelity::HeadMetrics {
            align: align.into(),
            use_inst_width: u32::from(use_inst_width),
            auto_indent: u32::from(auto_indent),
            width_adjust,
            text_offset_type: if offset_in_hwpunit { "HWPUNIT" } else { "PERCENT" }.into(),
            text_offset,
            char_pr_id_ref,
        };
        // 이것을 실패시키는 것: 새 값만 인코더에 직접 쓰거나 기존 JSON 보존 경로를 우회하기.
        if metrics == fidelity::HeadMetrics::generated(default_width) {
            if let Some(levels) = target.get_mut(&position) {
                levels.remove(&wire_level);
                if levels.is_empty() {
                    target.remove(&position);
                }
            }
        } else {
            target.entry(position).or_default().insert(wire_level, metrics);
        }
        Ok(())
    }

    /// Appends a tab property definition at the next zero-based position.
    /// References use this position; the supplied `id` is ignored and
    /// renumbered when encoding.
    pub fn push_tab(&mut self, tab: TabDef) {
        self.tabs.push(tab);
    }

    /// Returns the number of numbering definitions in the store.
    pub fn numbering_count(&self) -> usize {
        self.numberings.len()
    }

    /// Returns the number of bullet definitions in the store.
    pub fn bullet_count(&self) -> usize {
        self.bullets.len()
    }

    /// Returns the number of tab property definitions in the store.
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    /// Looks up a numbering definition by its store-local position.
    pub(crate) fn numbering_at(&self, index: usize) -> Option<&NumberingDef> {
        self.numberings.get(index)
    }

    /// Looks up a bullet definition by its store-local position.
    pub(crate) fn bullet_at(&self, index: usize) -> Option<&BulletDef> {
        self.bullets.get(index)
    }

    /// Returns an iterator over all numbering definitions in the store.
    pub fn iter_numberings(&self) -> impl Iterator<Item = &NumberingDef> {
        self.numberings.iter()
    }

    /// Returns an iterator over all bullet definitions in the store.
    pub fn iter_bullets(&self) -> impl Iterator<Item = &BulletDef> {
        self.bullets.iter()
    }

    /// Returns an iterator over all tab property definitions in the store.
    pub fn iter_tabs(&self) -> impl Iterator<Item = &TabDef> {
        self.tabs.iter()
    }
}

fn registry_shape_map_entry<T: Copy>(
    entries: &[T],
    index: usize,
    kind: &'static str,
) -> HwpxResult<T> {
    entries.get(index).copied().ok_or(HwpxError::IndexOutOfBounds {
        kind,
        index: index as u32,
        max: entries.len() as u32,
    })
}

/// Fixes the marker width of a template's lists, so an item's text starts
/// where its continuations do whatever the number. The first numbering is the
/// outline's: headings have no continuations and keep the marker's own width.
/// Only a store built from a template gets this: a decoded document keeps the
/// heads it was saved with.
fn apply_list_marker_widths(
    store: &mut HwpxStyleStore,
    registry: &StyleRegistry,
) -> HwpxResult<()> {
    use crate::encoder::wire_rules::{list_text_offset, BULLET_TEXT_OFFSET};

    let offsets: Vec<_> = (1..)
        .zip(&store.numberings)
        .filter(|(position, _)| *position != OUTLINE_NUMBERING_POSITION)
        .flat_map(|(position, numbering)| {
            numbering.levels.iter().filter_map(move |head| {
                list_text_offset(head).map(|offset| (position, head.level, offset))
            })
        })
        .collect();
    for (position, level, offset) in offsets {
        store.set_paragraph_head_metrics(
            HeadingType::Number,
            position,
            level,
            Alignment::Left,
            false,
            true,
            0,
            offset,
            false,
            u32::MAX,
        )?;
    }
    for (position, bullet) in (1..).zip(&registry.bullets) {
        store.set_paragraph_head_metrics(
            HeadingType::Bullet,
            position,
            bullet.para_head.level,
            Alignment::Left,
            false,
            true,
            0,
            BULLET_TEXT_OFFSET,
            false,
            u32::MAX,
        )?;
    }
    Ok(())
}

fn registry_font_index(registry: &StyleRegistry, font: &str) -> FontIndex {
    registry
        .fonts
        .iter()
        .position(|f| f.as_str() == font)
        .map(FontIndex::new)
        .unwrap_or(FontIndex::new(0))
}

// In registry order, reuse the first preceding ID whose source values with ranges
// cleared and HWPX projection are equal, provided at least one of the two range
// tables is nonempty. Two empty range tables retain separate appended IDs.
// The allocator lives only while building the store. Its IDs are ordinary stored
// positions. Font placement plans are transient; rebuild them from the document
// and registry before encoding. Reused shapes remain candidates for later shapes.
#[derive(Default)]
struct CharPrAllocator {
    has_ranges: bool,
    entries: BTreeMap<Vec<u8>, (CharShapeIndex, Option<CharShapeIndex>)>,
}

impl CharPrAllocator {
    fn allocate(
        &mut self,
        store: &mut HwpxStyleStore,
        source: &hwpforge_blueprint::style::CharShape,
        output: HwpxCharShape,
    ) -> HwpxResult<CharShapeIndex> {
        if !self.has_ranges {
            return Ok(store.push_char_shape(output));
        }
        let has_ranges = !source.font_ranges.is_empty();
        let mut key = source.clone();
        key.font_ranges.clear();
        let key = serde_json::to_vec(&(key, &output))
            .map_err(|e| HwpxError::InvalidStructure { detail: e.to_string() })?;
        let previous = self.entries.get(&key);
        let id = previous
            .and_then(|&(first, ranged)| if has_ranges { Some(first) } else { ranged })
            .unwrap_or_else(|| store.push_char_shape(output));
        let entry = self.entries.entry(key).or_insert((id, None));
        if has_ranges && entry.1.is_none() {
            entry.1 = Some(id);
        }
        Ok(id)
    }
}

fn registry_range_error(index: usize, message: String) -> HwpxError {
    let detail = message
        .strip_prefix("invalid field 'font_ranges[")
        .map(|rest| format!("invalid field 'char_shapes[{index}].font_ranges[{rest}"))
        .unwrap_or(message);
    HwpxError::InvalidStructure { detail }
}

fn check_registry_ranges(registry: &StyleRegistry) -> HwpxResult<()> {
    let families: BTreeSet<_> = registry.fonts.iter().map(|font| font.as_str()).collect();
    for (i, shape) in registry.char_shapes.iter().enumerate() {
        if shape.font_ranges.is_empty() {
            continue;
        }
        // Reuse Blueprint's list validation after edits to the public vector.
        let invalid = |message| registry_range_error(i, message);
        let wire = serde_json::to_value(shape).map_err(|e| invalid(e.to_string()))?;
        serde_json::from_value::<hwpforge_blueprint::style::CharShape>(wire)
            .map_err(|e| invalid(e.to_string()))?;
        for (j, range) in shape.font_ranges.iter().enumerate() {
            if !families.contains(range.family()) {
                return Err(HwpxError::InvalidStructure {
                    detail: format!(
                        "char_shapes[{i}].font_ranges[{j}].family: unregistered_family"
                    ),
                });
            }
        }
    }
    Ok(())
}

fn build_store_from_registry_with(
    registry: &StyleRegistry,
    style_set: HancomStyleSet,
    list_policy: ListHeadPolicy,
) -> HwpxResult<RegistryStoreBuild> {
    check_registry_ranges(registry)?;
    let mut store = HwpxStyleStore { style_set, ..HwpxStyleStore::default() };
    let registry_count = registry.style_count();
    let mut registry_positions = vec![usize::MAX; registry_count];
    for (position, entry) in registry.style_entries().values().enumerate() {
        let reference = entry.style_ref().get();
        if reference >= registry_count || registry_positions[reference] != usize::MAX {
            return Err(crate::paragraph_measure::invalid("invalid registry style identity"));
        }
        registry_positions[reference] = position;
    }
    let style_position = |reference: StyleRef| {
        registry_positions
            .get(reference.get())
            .copied()
            .ok_or_else(|| crate::paragraph_measure::invalid("invalid registry style identity"))
    };

    let has_fonts = !registry.fonts.is_empty();
    let default_font = if has_fonts { registry.fonts[0].as_str() } else { "함초롬바탕" };

    const FONT_LANGS: &[&str] =
        &["HANGUL", "LATIN", "HANJA", "JAPANESE", "OTHER", "SYMBOL", "USER"];

    if has_fonts {
        for &lang in FONT_LANGS {
            for (i, font_id) in registry.fonts.iter().enumerate() {
                store.push_font(HwpxFont {
                    id: i as u32,
                    face_name: font_id.as_str().to_string(),
                    lang: lang.to_string(),
                    font_type: None,
                    substitute: None,
                    type_info: None,
                });
            }
        }
    } else {
        for &lang in FONT_LANGS {
            store.push_font(HwpxFont {
                id: 0,
                face_name: default_font.to_string(),
                lang: lang.to_string(),
                font_type: None,
                substitute: None,
                type_info: None,
            });
        }
    }

    // Exclude only slot-only names. Unused registered fonts and names also
    // used as a base remain candidates, in the original font-table order.
    let base_fonts: BTreeSet<&str> =
        registry.char_shapes.iter().map(|cs| cs.font.as_str()).collect();
    let slot_fonts: BTreeSet<&str> = registry
        .char_shapes
        .iter()
        .flat_map(|cs| {
            [cs.font_latin.as_deref(), cs.font_east_asian.as_deref()]
                .into_iter()
                .flatten()
                .chain(cs.font_ranges.iter().map(|range| range.family()))
        })
        .collect();
    let mut families = registry.fonts.iter().enumerate().filter_map(|(index, font)| {
        (base_fonts.contains(font.as_str()) || !slot_fonts.contains(font.as_str()))
            .then_some(FontIndex::new(index))
    });
    let dotum = families.next().unwrap_or(FontIndex::new(0));
    // Built-in text uses the same font lookup as the body character shape.
    // Registries without a body keep the next family slot.
    let batang = if let Some(reference) = registry.body_style() {
        let position = style_position(reference)?;
        let entry = registry.style_entries().get_index(position).unwrap().1;
        let shape = registry.char_shapes.get(entry.char_shape_id.get()).ok_or(
            HwpxError::IndexOutOfBounds {
                kind: "registry char_shape",
                index: entry.char_shape_id.get() as u32,
                max: registry.char_shapes.len() as u32,
            },
        )?;
        registry_font_index(registry, &shape.font)
    } else {
        families.next().unwrap_or(dotum)
    };
    for cs in default_char_shapes_modern(dotum, batang) {
        store.push_char_shape(cs);
    }
    for ps in default_para_shapes_modern() {
        store.push_para_shape(ps);
    }

    let mut warnings = Vec::new();
    let mut font_positions = BTreeMap::new();
    for (index, font) in registry.fonts.iter().enumerate() {
        font_positions.entry(font.as_str()).or_insert(index);
    }
    let mut allocator = CharPrAllocator {
        has_ranges: registry.char_shapes.iter().any(|shape| !shape.font_ranges.is_empty()),
        ..Default::default()
    };
    let mut char_shape_map = Vec::with_capacity(registry.char_shapes.len());
    for (char_shape, cs) in registry.char_shapes.iter().enumerate() {
        let mut font_index = |name: &str, slot| -> HwpxResult<FontIndex> {
            if let Some(&index) = font_positions.get(name) {
                return Ok(FontIndex::new(index));
            }
            // An empty table synthesizes the default face, not a failed lookup.
            if has_fonts {
                record_font_fallback(&mut warnings, name, slot, char_shape)?;
            }
            Ok(FontIndex::new(0))
        };
        let font_idx = font_index(&cs.font, "font")?;
        let latin = match cs.font_latin.as_deref() {
            Some(name) => font_index(name, "latin")?,
            None => font_idx,
        };
        let east_asian = match cs.font_east_asian.as_deref() {
            Some(name) => font_index(name, "east_asian")?,
            None => font_idx,
        };
        let font_ref = HwpxFontRef {
            hangul: east_asian,
            latin,
            hanja: east_asian,
            japanese: east_asian,
            other: font_idx,
            symbol: font_idx,
            user: font_idx,
        };
        char_shape_map.push(allocator.allocate(
            &mut store,
            cs,
            HwpxCharShape {
                font_ref,
                height: cs.size,
                text_color: cs.color,
                shade_color: cs.shade_color,
                bold: cs.bold,
                italic: cs.italic,
                underline_type: cs.underline_type,
                underline_shape: cs.underline_shape,
                underline_color: cs.underline_color,
                strikeout_shape: cs.strikeout_shape,
                strikeout_color: cs.strikeout_color,
                vertical_position: cs.vertical_position,
                outline_type: cs.outline,
                shadow: cs.shadow,
                emboss_type: cs.emboss,
                engrave_type: cs.engrave,
                emphasis: cs.emphasis,
                ratio: cs.ratio,
                spacing: cs.spacing,
                rel_sz: cs.rel_sz,
                char_offset: cs.offset,
                use_kerning: cs.use_kerning,
                use_font_space: cs.use_font_space,
                border_fill_id: cs.char_border_fill_id,
            },
        )?);
    }

    let final_char_shape_map = char_shape_map.clone();
    crate::font_placement::connect(registry, &mut store, &mut char_shape_map)?;

    if list_policy == ListHeadPolicy::PreserveEffective {
        let mut outline = NumberingDef::default_outline();
        // Output renumbers labels by position; this keeps the store's own
        // labels unique for callers that inspect the bridge store.
        let labels: BTreeSet<_> = registry.numberings.iter().map(|n| n.id).collect();
        while labels.contains(&outline.id) {
            outline.id = outline.id.checked_add(1).ok_or_else(|| HwpxError::InvalidStructure {
                detail: "no unused outline numbering label".into(),
            })?;
        }
        // Empty text removes the number; zero offset removes the gap that
        // otherwise remains after an empty marker. Keep all other defaults.
        let levels: Vec<u32> = outline.levels.iter().map(|head| head.level).collect();
        for head in &mut outline.levels {
            head.text.clear();
        }
        // First in the still-empty table = `OUTLINE_NUMBERING_POSITION`.
        store.push_numbering(outline);
        for level in levels {
            store.set_paragraph_head_metrics(
                HeadingType::Outline,
                OUTLINE_NUMBERING_POSITION,
                level,
                Alignment::Left,
                true,
                true,
                0,
                0,
                false,
                u32::MAX,
            )?;
        }
    }
    // Record each actual insertion position once; list conversion only consumes
    // these store-local indices, never re-derives an import offset.
    let mut numbering_map = Vec::with_capacity(registry.numberings.len());
    for numbering in &registry.numberings {
        numbering_map.push(hwpforge_foundation::NumberingIndex::new(store.numbering_count()));
        store.push_numbering(numbering.clone());
    }
    for bullet in &registry.bullets {
        store.push_bullet(bullet.clone());
    }
    if list_policy == ListHeadPolicy::Template {
        apply_list_marker_widths(&mut store, registry)?;
    }

    let tabs = TabDef::merged_with_defaults(registry.tabs.iter());
    let mut para_shape_map = Vec::with_capacity(registry.para_shapes.len());
    for ps in &registry.para_shapes {
        let list = match ps.list {
            Some(ParagraphListRef::Number { numbering_id, level }) => {
                Some(ParagraphListRef::Number {
                    numbering_id: registry_shape_map_entry(
                        &numbering_map,
                        numbering_id.get(),
                        "numbering definition",
                    )?,
                    level,
                })
            }
            other => other,
        };
        let wire_parts =
            list_ref_to_wire_parts(list, &store.numberings, &store.bullets, list_policy)?;
        if let Some(mut layout) = ps.list_marker {
            ListMarkerLayout::new(layout.align, layout.text_start)
                .map_err(|e| HwpxError::InvalidStructure { detail: e.to_string() })?;
            if let Some(id) = layout.char_shape {
                layout.char_shape = Some(registry_shape_map_entry(
                    &char_shape_map,
                    id.get(),
                    "marker character shape",
                )?);
            }
            let position = u32::try_from(store.para_shape_count()).map_err(|_| {
                HwpxError::InvalidStructure { detail: "paragraph shape position overflow".into() }
            })?;
            store.list_marker_layouts.insert(position, layout);
        }
        let output_position = store.push_para_shape(HwpxParaShape {
            alignment: ps.alignment,
            margin_left: ParagraphMeasure::from_hwp_unit(ps.indent_left),
            margin_right: ParagraphMeasure::from_hwp_unit(ps.indent_right),
            indent: ParagraphMeasure::from_hwp_unit(ps.indent_first_line),
            spacing_before: ParagraphMeasure::from_hwp_unit(ps.space_before),
            spacing_after: ParagraphMeasure::from_hwp_unit(ps.space_after),
            line_spacing: ps.line_spacing_value.round() as i32,
            line_spacing_type: ps.line_spacing_type,
            snap_to_grid: true,
            break_type: ps.break_type,
            keep_with_next: ps.keep_with_next,
            keep_lines_together: ps.keep_lines_together,
            widow_orphan: ps.widow_orphan,
            break_latin_word: WordBreakType::KeepWord,
            break_non_latin_word: WordBreakType::KeepWord,
            line_wrap: "BREAK".to_string(),
            border_fill_id: ps.border_fill_id,
            heading_type: wire_parts.heading_type,
            heading_id_ref: wire_parts.id_ref,
            heading_level: wire_parts.level,
            checked: wire_parts.checked,
            // Blueprint tab ids are authoring keys; HWPX uses emitted positions.
            tab_pr_id_ref: tabs.iter().position(|tab| tab.id == ps.tab_def_id).ok_or(
                HwpxError::IndexOutOfBounds {
                    kind: "tab definition",
                    index: ps.tab_def_id,
                    max: tabs.len() as u32,
                },
            )? as u32,
            condense: 0,
            ..HwpxParaShape::default()
        });
        if let Some(value) = ps.east_asian_auto_spacing {
            let position = u32::try_from(output_position.get()).map_err(|_| {
                HwpxError::InvalidStructure { detail: "paragraph shape position overflow".into() }
            })?;
            store
                .header_fidelity
                .auto_spacing
                .insert(position, Some([u32::from(value.latin), u32::from(value.digit)]));
        }
        para_shape_map.push(output_position);
    }

    for (index, mut tab) in tabs.into_iter().enumerate() {
        tab.id = index as u32;
        store.push_tab(tab);
    }

    store.push_border_fill(HwpxBorderFill::default_page_border());
    store.push_border_fill(HwpxBorderFill::default_char_background());
    store.push_border_fill(HwpxBorderFill::default_table_border());

    let defaults = store.style_set.default_styles();
    for (idx, entry) in defaults.iter().enumerate() {
        let next_style_id_ref = if entry.is_char_style() { 0 } else { idx as u32 };
        store.push_style(HwpxStyle {
            id: idx as u32,
            style_type: entry.style_type.to_string(),
            name: entry.name.to_string(),
            eng_name: entry.eng_name.to_string(),
            para_pr_id_ref: entry.para_pr_group as u32,
            char_pr_id_ref: entry.char_pr_group as u32,
            next_style_id_ref,
            lang_id: 1042,
            lock_form: 0,
        });
    }

    let style_offset = defaults.len();
    for (i, (name, entry)) in registry.style_entries().iter().enumerate() {
        let para_shape_id = registry_shape_map_entry(
            &para_shape_map,
            entry.para_shape_id.get(),
            "registry para_shape",
        )?;
        let char_shape_id = registry_shape_map_entry(
            &final_char_shape_map,
            entry.char_shape_id.get(),
            "registry char_shape",
        )?;
        store.push_style(HwpxStyle {
            id: (style_offset + i) as u32,
            style_type: "PARA".to_string(),
            name: name.clone(),
            eng_name: name.clone(),
            para_pr_id_ref: para_shape_id.get() as u32,
            char_pr_id_ref: char_shape_id.get() as u32,
            next_style_id_ref: match entry.next_style() {
                Some(reference) => (style_offset + style_position(reference)?) as u32,
                None => (style_offset + i) as u32,
            },
            lang_id: 1042,
            lock_form: 0,
        });
    }

    let mut positions: Vec<_> = registry_positions.iter().map(|p| style_offset + p).collect();
    positions.extend(0..style_offset);
    store.style_positions = std::sync::Arc::new(positions);
    store.rebuild_style_references()?;
    crate::list_marker_layout::validate_requests(&store)?;
    Ok(RegistryStoreBuild { store, char_shape_map, para_shape_map, warnings })
}

// ── Thread safety assertions ─────────────────────────────────────

const _: () = {
    fn assert_send_sync<T: Send + Sync>() {}
    let _ = assert_send_sync::<HwpxStyleStore>;
};

// ── StyleLookup implementation ───────────────────────────────────

/// Parses a heading level from a Korean style name.
///
/// Recognizes the following patterns:
/// - `"개요 N"` (Outline N) → level `N` (1–6, clamped)
/// - `"+제목"`, `"타이들"`, `"큰제목"` → level 1
///
/// Returns `None` for non-heading style names.
///
/// # Examples
///
/// ```
/// use hwpforge_smithy_hwpx::style_store::parse_heading_level_from_name;
///
/// assert_eq!(parse_heading_level_from_name("개요 1"), Some(1));
/// assert_eq!(parse_heading_level_from_name("개요 7"), Some(6));
/// assert_eq!(parse_heading_level_from_name("+제목"), Some(1));
/// assert_eq!(parse_heading_level_from_name("바탕글"), None);
/// ```
pub fn parse_heading_level_from_name(name: &str) -> Option<u8> {
    let trimmed = name.trim();

    // "개요 N" pattern
    if let Some(suffix) = trimmed.strip_prefix("개요 ") {
        if let Ok(n) = suffix.trim().parse::<u8>() {
            // Clamp to Markdown's 1–6 range
            return Some(n.clamp(1, 6));
        }
    }

    // Known title-level style names → heading 1
    // "제목" matches only the exact standalone name, not names that merely contain
    // "제목" as a substring (e.g. "제목없음" must remain None).
    match trimmed {
        "+제목" | "제목" | "타이들" | "큰제목" => Some(1),
        _ => None,
    }
}

impl HwpxParaShape {
    /// The paragraph-list wire components this shape stores (`heading`
    /// type, idRef, level and `paraPr@checked`).
    pub(crate) fn list_wire_parts(&self) -> WireListParts {
        WireListParts {
            heading_type: self.heading_type,
            id_ref: self.heading_id_ref,
            level: self.heading_level,
            checked: self.checked,
        }
    }
}

impl HwpxStyleStore {
    /// The shared list semantics of a paragraph shape's wire components, or
    /// why they cannot be carried ([`wire_parts_to_list_ref`]).
    pub(crate) fn para_list_ref(
        &self,
        shape: &HwpxParaShape,
    ) -> HwpxResult<Option<ParagraphListRef>> {
        wire_parts_to_list_ref(shape.list_wire_parts(), &self.numberings, &self.bullets)
    }

    /// The heading depth of a paragraph shape's outline, read from its
    /// shared list semantics ([`Self::para_list_ref`]): an outline level
    /// the shared semantics cannot carry is no heading.
    /// 이것을 실패시키는 것: 원래 `heading_level` 을 직접 읽기
    /// (`invalid_outline_level_reads_as_body`).
    fn outline_heading_level(&self, shape: &HwpxParaShape) -> Option<u8> {
        match self.para_list_ref(shape) {
            Ok(Some(ParagraphListRef::Outline { level })) => {
                Some(hwpforge_core::outline::outline_heading_depth(level))
            }
            _ => None,
        }
    }
}

impl StyleLookup for HwpxStyleStore {
    fn char_bold(&self, id: CharShapeIndex) -> Option<bool> {
        self.char_shapes.get(id.get()).map(|cs| cs.bold)
    }

    fn char_italic(&self, id: CharShapeIndex) -> Option<bool> {
        self.char_shapes.get(id.get()).map(|cs| cs.italic)
    }

    fn char_underline(&self, id: CharShapeIndex) -> Option<UnderlineType> {
        self.char_shapes.get(id.get()).map(|cs| cs.underline_type)
    }

    fn char_strikeout(&self, id: CharShapeIndex) -> Option<bool> {
        self.char_shapes.get(id.get()).map(|cs| cs.strikeout_shape != StrikeoutShape::None)
    }

    fn char_superscript(&self, id: CharShapeIndex) -> Option<bool> {
        self.char_shapes
            .get(id.get())
            .map(|cs| cs.vertical_position == VerticalPosition::Superscript)
    }

    fn char_subscript(&self, id: CharShapeIndex) -> Option<bool> {
        self.char_shapes.get(id.get()).map(|cs| cs.vertical_position == VerticalPosition::Subscript)
    }

    fn char_font_name(&self, id: CharShapeIndex) -> Option<&str> {
        let cs = self.char_shapes.get(id.get())?;
        let font = self.language_font("HANGUL", cs.font_ref.hangul.get())?;
        Some(font.face_name.as_str())
    }

    fn char_font_axis_names(&self, id: CharShapeIndex) -> Vec<&str> {
        // fontRef 인덱스는 언어 그룹-로컬 — (lang, position)으로 조회한다
        // hangul 축을 먼저 넣어 [0] 이 char_font_name 과
        // 일치하게 한다 (양쪽 다 해석될 때).
        let Some(cs) = self.char_shapes.get(id.get()) else {
            return Vec::new();
        };
        let axes: [(&str, usize); 7] = [
            ("HANGUL", cs.font_ref.hangul.get()),
            ("LATIN", cs.font_ref.latin.get()),
            ("HANJA", cs.font_ref.hanja.get()),
            ("JAPANESE", cs.font_ref.japanese.get()),
            ("OTHER", cs.font_ref.other.get()),
            ("SYMBOL", cs.font_ref.symbol.get()),
            ("USER", cs.font_ref.user.get()),
        ];
        let mut out: Vec<&str> = Vec::new();
        for (lang, idx) in axes {
            let Some(font) = self.language_font(lang, idx) else {
                continue; // 그룹 미존재/미등록 축은 판정에서 제외 (거짓 불일치 방지)
            };
            if !out.contains(&font.face_name.as_str()) {
                out.push(font.face_name.as_str());
            }
        }
        out
    }

    fn char_font_size(&self, id: CharShapeIndex) -> Option<HwpUnit> {
        self.char_shapes.get(id.get()).map(|cs| cs.height)
    }

    fn char_text_color(&self, id: CharShapeIndex) -> Option<Color> {
        self.char_shapes.get(id.get()).map(|cs| cs.text_color)
    }

    fn para_alignment(&self, id: ParaShapeIndex) -> Option<Alignment> {
        self.para_shapes.get(id.get()).map(|ps| ps.alignment)
    }

    fn para_indent_left(&self, id: ParaShapeIndex) -> Option<ParagraphMeasure> {
        self.para_shapes.get(id.get()).map(|p| p.margin_left)
    }

    fn para_indent_first_line(&self, id: ParaShapeIndex) -> Option<ParagraphMeasure> {
        self.para_shapes.get(id.get()).map(|p| p.indent)
    }

    // A wire value the shared reference cannot carry reads as no list; the
    // decoder reports it once (`ContentLost` `list_semantics`).
    fn para_list(&self, id: ParaShapeIndex) -> Option<ParagraphListRef> {
        self.para_list_ref(self.para_shapes.get(id.get())?).ok().flatten()
    }

    fn para_style_name(&self, id: ParaShapeIndex) -> Option<&str> {
        let para_id = u32::try_from(id.get()).ok()?;
        self.para_shapes.get(id.get())?;
        self.styles
            .iter()
            .find(|style| style.style_type == "PARA" && style.para_pr_id_ref == para_id)
            .map(|style| style.name.as_str())
    }

    fn para_heading_level(&self, id: ParaShapeIndex) -> Option<u8> {
        self.outline_heading_level(self.para_shapes.get(id.get())?)
    }

    fn style_name(&self, id: StyleRef) -> Option<&str> {
        self.styles.get(self.style_position(id).ok()?).map(|s| s.name.as_str())
    }

    /// The paragraph style's `charPrIDRef`, found by the style's document
    /// reference (not its position), when it is a character shape.
    /// 이것을 실패시키는 것: 참조를 위치로 쓰기 · 글자 스타일도 돌려주기
    /// (`style_char_shape_reads_paragraph_styles_by_reference`).
    fn style_char_shape(&self, id: StyleRef) -> Option<CharShapeIndex> {
        let style = self.styles.get(self.style_position(id).ok()?)?;
        if style.style_type != "PARA" {
            return None;
        }
        let index = usize::try_from(style.char_pr_id_ref).ok()?;
        self.char_shapes.get(index).map(|_| CharShapeIndex::new(index))
    }

    fn char_style_shape(&self, name: &str) -> Option<CharShapeIndex> {
        self.styles
            .iter()
            .find(|s| s.style_type == "CHAR" && (s.name == name || s.eng_name == name))
            .and_then(|s| {
                self.char_shapes
                    .get(s.char_pr_id_ref as usize)
                    .map(|_| CharShapeIndex::new(s.char_pr_id_ref as usize))
            })
    }

    fn style_heading_level(&self, id: StyleRef) -> Option<u8> {
        let style = self.styles.get(self.style_position(id).ok()?)?;
        if let Some(para_shape) = self
            .para_shapes
            .get(style.para_pr_id_ref as usize)
            .filter(|_| style.style_type == "PARA")
        {
            if let Some(level) = self.outline_heading_level(para_shape) {
                return Some(level);
            }
        }
        parse_heading_level_from_name(&style.name)
    }

    fn image_data(&self, _key: &str) -> Option<&[u8]> {
        // ImageStore is separate from HwpxStyleStore; use HwpxStyleLookup bridge instead.
        None
    }

    fn border_fill_lines(&self, id: u32) -> Option<BorderFillLines> {
        let bf = self.border_fill(id).ok()?;
        Some(BorderFillLines::new(
            border_line_from_hwpx(&bf.left),
            border_line_from_hwpx(&bf.right),
            border_line_from_hwpx(&bf.top),
            border_line_from_hwpx(&bf.bottom),
        ))
    }

    // A diagonal or a center line is a line too (a cell
    // zone that only has those must still warn). 이것을 실패시키는 것: 대각선
    // 판정 삭제(`border_fill_inner_lines`).
    fn border_fill_has_inner_lines(&self, id: u32) -> Option<bool> {
        let bf = self.border_fill(id).ok()?;
        let set = |v: &str| !v.is_empty() && !v.eq_ignore_ascii_case("NONE");
        let diagonal = [
            &bf.slash_type,
            &bf.back_slash_type,
            &bf.slash.border_type,
            &bf.back_slash.border_type,
        ]
        .iter()
        .any(|v| set(v));
        let line_drawn = bf.diagonal.as_ref().is_none_or(|d| set(&d.line_type));
        Some((diagonal && line_drawn) || set(&bf.center_line))
    }

    fn border_fill_face(&self, id: u32) -> Option<FillKind> {
        let bf = self.border_fill(id).ok()?;
        if bf.gradient_fill.is_some() || bf.image_fill.is_some() {
            return Some(FillKind::Unsupported);
        }
        let Some(HwpxFill::WinBrush { face_color, .. }) = bf.fill.as_ref() else {
            return Some(FillKind::None);
        };
        // hatch 패턴을 face 색만으로 칠하면 fake — 미지원으로 보고한다.
        if bf.fill_hatch_style.as_deref().is_some_and(|s| !s.eq_ignore_ascii_case("NONE")) {
            return Some(FillKind::Unsupported);
        }
        let trimmed = face_color.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
            return Some(FillKind::None);
        }
        match parse_hex_color_raw(trimmed) {
            Some(color) => Some(FillKind::Solid(color)),
            // 등록은 됐지만 파싱 불능 — "없음"으로 뭉개지 않는다.
            None => Some(FillKind::Unsupported),
        }
    }
}

// ── borderFill → 렌더 표면 변환 ───────────────────────────

/// `HwpxBorderLine`(미파싱 문자열)을 렌더 가능한 [`BorderLine`] 으로 바꾼다.
///
/// 파싱 실패는 [`BorderLineKind::Other`] — 소비자가 경고 후 생략한다
/// (기본값으로 그리는 fake support 금지).
fn border_line_from_hwpx(line: &HwpxBorderLine) -> BorderLine {
    if line.line_type.eq_ignore_ascii_case("NONE") {
        return BorderLine::new(BorderLineKind::None, HwpUnit::ZERO, Color::BLACK);
    }
    let (Some(width), Some(color)) =
        (parse_border_width(&line.width), parse_hex_color_raw(&line.color))
    else {
        return BorderLine::new(BorderLineKind::Other, HwpUnit::ZERO, Color::BLACK);
    };
    let kind = if line.line_type.eq_ignore_ascii_case("SOLID") {
        BorderLineKind::Solid
    } else {
        BorderLineKind::Other
    };
    BorderLine::new(kind, width, color)
}

/// 괘선 굵기 문자열(`"0.1 mm"` — KS X 6101 LineWidth)을 [`HwpUnit`] 으로.
fn parse_border_width(s: &str) -> Option<HwpUnit> {
    let value = s.trim().strip_suffix("mm")?.trim();
    let mm: f64 = value.parse().ok()?;
    HwpUnit::from_mm(mm).ok()
}

// ── Color parsing helper ─────────────────────────────────────────

/// Parses a HWPX hex color string (`"#RRGGBB"`) into a [`Color`].
///
/// Returns `Color::BLACK` for `"none"`, empty strings, or invalid formats.
/// This is intentionally lenient: real-world HWPX files sometimes contain
/// non-standard color values, and rejecting them would make the decoder
/// unusable for slightly malformed documents.
pub(crate) fn parse_hex_color(s: &str) -> Color {
    parse_hex_color_or_black(s)
}

/// Parses a HWPX alignment string into an [`Alignment`].
///
/// Defaults to `Alignment::Left` for unknown values.
pub(crate) fn parse_alignment(s: &str) -> Alignment {
    if s.eq_ignore_ascii_case("LEFT") {
        Alignment::Left
    } else if s.eq_ignore_ascii_case("BOTH") || s.eq_ignore_ascii_case("JUSTIFY") {
        Alignment::Justify
    } else if s.eq_ignore_ascii_case("CENTER") {
        Alignment::Center
    } else if s.eq_ignore_ascii_case("RIGHT") {
        Alignment::Right
    } else if s.eq_ignore_ascii_case("DISTRIBUTE") {
        Alignment::Distribute
    } else if s.eq_ignore_ascii_case("DISTRIBUTE_SPACE")
        || s.eq_ignore_ascii_case("DISTRIBUTE_FLUSH")
    {
        Alignment::DistributeFlush
    } else {
        Alignment::Left
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hwpforge_blueprint::builtins::builtin_default;
    use hwpforge_blueprint::{registry::StyleRegistry, style::ParaShape};
    use hwpforge_core::{ParagraphListRef, TabStop};
    use hwpforge_foundation::{
        Alignment, CharShapeIndex, FontIndex, HeadingType, HwpUnit, LineSpacingType,
        NumberFormatType, ParaShapeIndex, TabAlign, TabLeader,
    };

    // ── HwpxStyleStore basic operations ──────────────────────────

    // 이것을 실패시키는 것: 일반 registry에 최소값 권한 부여, import 기록 누락, 원본/반올림값 혼동, JSON 권한 승계.
    #[test]
    fn minimum_spacing_authority_is_import_only() {
        let mut registry = StyleRegistry::with_fonts(vec![]);
        let mut shape = ParaShape::default();
        shape.line_spacing_type = LineSpacingType::AtLeast;
        shape.line_spacing_value = 2200.4;
        registry.para_shapes.push(shape.clone());
        for kind in [LineSpacingType::Fixed, LineSpacingType::Percentage] {
            shape.line_spacing_type = kind;
            registry.para_shapes.push(shape.clone());
        }
        let plain = HwpxStyleStore::from_registry(&registry).unwrap();
        assert!(plain.imported_atleast.is_empty());
        let built =
            HwpxStyleStore::from_registry_import_mappings(&registry, Default::default()).unwrap();
        let id = built.para_shape_map[0];
        let store = built.store;
        assert_eq!(store.imported_atleast.get(&(id.get() as u32)), Some(&2200));
        assert_eq!(store.imported_atleast.len(), 1);
        assert_eq!(store.clone().imported_atleast, store.imported_atleast);
        assert_eq!(registry.para_shapes[0].line_spacing_value, 2200.4);
        assert_eq!(registry.para_shapes[0].line_spacing_type, LineSpacingType::AtLeast);
        let mut json = serde_json::to_value(&store).unwrap();
        assert!(json.get("imported_atleast").is_none());
        json["imported_atleast"] = serde_json::json!({id.get().to_string():2200});
        let decoded: HwpxStyleStore = serde_json::from_value(json).unwrap();
        assert!(decoded.imported_atleast.is_empty());
        assert!(decoded.same_definitions(&store));
        assert_ne!(decoded, store);
    }
    #[test]
    fn deserialization_validates_and_rebuilds_style_inverse() {
        // 이것을 실패시키는 것: 역표에 reference 대신 position 저장, 중복/누락 검증 삭제.
        let mut store = HwpxStyleStore::new();
        for i in 0..3 {
            store.push_style(HwpxStyle::new(i, "PARA", "same", "same", 0, 0, 0, 1042, 0));
        }
        let mut value = serde_json::to_value(&store).unwrap();
        value["style_positions"] = serde_json::json!([2, 0, 1]);
        let back: HwpxStyleStore = serde_json::from_value(value.clone()).unwrap();
        for (reference, position) in [2, 0, 1].into_iter().enumerate() {
            assert_eq!(back.style_position(StyleRef::new(reference)).unwrap(), position);
            assert_eq!(back.style_ref_at(position), Some(StyleRef::new(reference)));
        }
        assert_eq!(serde_json::to_value(back).unwrap(), value);
        for invalid in
            [serde_json::json!([0, 0, 2]), serde_json::json!([0, 1]), serde_json::json!([0, 1, 3])]
        {
            value["style_positions"] = invalid;
            let error = serde_json::from_value::<HwpxStyleStore>(value.clone()).unwrap_err();
            assert_eq!(error.to_string(), "Invalid HWPX structure: Contents/header.xml: style reference mapping must cover each definition once");
        }
    }

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn style_lookup_does_not_wrap_font_or_heading() {
        // 이것을 실패시키는 것: usize 글꼴 ID / u32 heading level의 좁히는 as 캐스트.
        let mut store = HwpxStyleStore::with_default_fonts("바탕");
        let mut shape = HwpxCharShape::default();
        shape.font_ref.hangul = FontIndex::new(usize::try_from(u64::from(u32::MAX) + 1).unwrap());
        let id = store.push_char_shape(shape);
        assert_eq!(store.char_font_name(id), None);
        let shape = store.push_para_shape(HwpxParaShape {
            heading_type: HeadingType::Outline,
            heading_level: 256,
            ..Default::default()
        });
        assert_eq!(store.para_heading_level(shape), None);
    }

    #[test]
    fn empty_store_returns_errors() {
        let store = HwpxStyleStore::new();
        assert!(store.font(FontIndex::new(0)).is_err());
        assert!(store.char_shape(CharShapeIndex::new(0)).is_err());
        assert!(store.para_shape(ParaShapeIndex::new(0)).is_err());
    }

    #[test]
    fn push_and_get_font() {
        let mut store = HwpxStyleStore::new();
        let idx = store.push_font(HwpxFont {
            id: 0,
            face_name: "함초롬돋움".into(),
            lang: "HANGUL".into(),
            font_type: None,
            substitute: None,
            type_info: None,
        });
        assert_eq!(idx.get(), 0);
        let font = store.font(idx).unwrap();
        assert_eq!(font.face_name, "함초롬돋움");
        assert_eq!(font.lang, "HANGUL");
    }

    #[test]
    fn push_and_get_char_shape() {
        let mut store = HwpxStyleStore::new();
        let shape = HwpxCharShape {
            height: HwpUnit::new(1000).unwrap(),
            text_color: Color::from_rgb(255, 0, 0),
            bold: true,
            ..Default::default()
        };
        let idx = store.push_char_shape(shape);
        let cs = store.char_shape(idx).unwrap();
        assert_eq!(cs.height.as_i32(), 1000);
        assert_eq!(cs.text_color.red(), 255);
        assert!(cs.bold);
        assert!(!cs.italic);
    }

    #[test]
    fn push_and_get_para_shape() {
        let mut store = HwpxStyleStore::new();
        let shape =
            HwpxParaShape { alignment: Alignment::Center, line_spacing: 200, ..Default::default() };
        let idx = store.push_para_shape(shape);
        let ps = store.para_shape(idx).unwrap();
        assert_eq!(ps.alignment, Alignment::Center);
        assert_eq!(ps.line_spacing, 200);
    }

    #[test]
    fn push_and_get_bullet() {
        let mut store = HwpxStyleStore::new();
        let bullet = BulletDef {
            id: 1,
            bullet_char: "".into(),
            checked_char: None,
            use_image: false,
            para_head: hwpforge_core::ParaHead {
                start: 0,
                level: 1,
                num_format: NumberFormatType::Digit,
                text: String::new(),
                checkable: false,
            },
        };
        store.push_bullet(bullet);

        assert_eq!(store.bullet_count(), 1);
        let fetched = store.iter_bullets().next().unwrap();
        assert_eq!(fetched.id, 1);
        assert_eq!(fetched.bullet_char, "");
        assert!(!fetched.use_image);
    }

    #[test]
    fn index_out_of_bounds_error() {
        let store = HwpxStyleStore::new();
        let err = store.char_shape(CharShapeIndex::new(42)).unwrap_err();
        match err {
            HwpxError::IndexOutOfBounds { kind, index, max } => {
                assert_eq!(kind, "char_shape");
                assert_eq!(index, 42);
                assert_eq!(max, 0);
            }
            _ => panic!("expected IndexOutOfBounds"),
        }
    }

    #[test]
    fn multiple_items_sequential_indices() {
        let mut store = HwpxStyleStore::new();
        for i in 0..5 {
            let idx = store.push_font(HwpxFont {
                id: i,
                face_name: format!("Font{i}"),
                lang: "LATIN".into(),
                font_type: None,
                substitute: None,
                type_info: None,
            });
            assert_eq!(idx.get(), i as usize);
        }
        assert_eq!(store.font_count(), 5);
        assert_eq!(store.font(FontIndex::new(3)).unwrap().face_name, "Font3");
    }

    #[test]
    fn count_methods() {
        let mut store = HwpxStyleStore::new();
        assert_eq!(store.font_count(), 0);
        assert_eq!(store.char_shape_count(), 0);
        assert_eq!(store.para_shape_count(), 0);

        store.push_font(HwpxFont {
            id: 0,
            face_name: "A".into(),
            lang: "LATIN".into(),
            font_type: None,
            substitute: None,
            type_info: None,
        });
        store.push_char_shape(HwpxCharShape::default());
        store.push_char_shape(HwpxCharShape::default());
        store.push_para_shape(HwpxParaShape::default());

        assert_eq!(store.font_count(), 1);
        assert_eq!(store.char_shape_count(), 2);
        assert_eq!(store.para_shape_count(), 1);
    }

    #[test]
    fn axis_names_distinct_across_language_groups() {
        // fontRef 는 그룹-로컬 인덱스 — (lang, id) 로 조회해 distinct
        // 이름을 hangul-우선으로 돌려준다 (한컴 저장 정부 서식 실측: 한글=휴먼명조 +
        // 영문=별도 폰트 구성이 국룰).
        let mut store = HwpxStyleStore::new();
        store.push_font(HwpxFont {
            id: 0,
            face_name: "휴먼명조".into(),
            lang: "HANGUL".into(),
            font_type: None,
            substitute: None,
            type_info: None,
        });
        store.push_font(HwpxFont {
            id: 0,
            face_name: "HCI Poppy".into(),
            lang: "LATIN".into(),
            font_type: None,
            substitute: None,
            type_info: None,
        });
        store.push_font(HwpxFont {
            id: 0,
            face_name: "휴먼명조".into(),
            lang: "HANJA".into(),
            font_type: None,
            substitute: None,
            type_info: None,
        });
        store.push_char_shape(HwpxCharShape::default()); // 모든 축 = 그룹-로컬 0
        let names = store.char_font_axis_names(CharShapeIndex::new(0));
        assert_eq!(names, vec!["휴먼명조", "HCI Poppy"]);
        // [0] 은 char_font_name 과 일치 (hangul 축).
        assert_eq!(store.char_font_name(CharShapeIndex::new(0)), Some("휴먼명조"));
        // 미등록 charPr = 빈 목록 (거짓 불일치 없음).
        assert!(store.char_font_axis_names(CharShapeIndex::new(9)).is_empty());
    }

    #[test]
    fn axis_names_uniform_default_fonts_yield_single_name() {
        let store = HwpxStyleStore::with_default_fonts("함초롬바탕");
        let mut with_shape = store;
        with_shape.push_char_shape(HwpxCharShape::default());
        let names = with_shape.char_font_axis_names(CharShapeIndex::new(0));
        assert_eq!(names, vec!["함초롬바탕"]);
    }

    // ── Iterator methods ───────────────────────────────────────────

    #[test]
    fn iter_fonts_yields_all() {
        let mut store = HwpxStyleStore::new();
        for i in 0..3 {
            store.push_font(HwpxFont {
                id: i,
                face_name: format!("Font{i}"),
                lang: "LATIN".into(),
                font_type: None,
                substitute: None,
                type_info: None,
            });
        }
        let names: Vec<&str> = store.iter_fonts().map(|f| f.face_name.as_str()).collect();
        assert_eq!(names, vec!["Font0", "Font1", "Font2"]);
    }

    #[test]
    fn iter_char_shapes_yields_all() {
        let mut store = HwpxStyleStore::new();
        store.push_char_shape(HwpxCharShape { bold: true, ..Default::default() });
        store.push_char_shape(HwpxCharShape { italic: true, ..Default::default() });
        let styles: Vec<(bool, bool)> =
            store.iter_char_shapes().map(|c| (c.bold, c.italic)).collect();
        assert_eq!(styles, vec![(true, false), (false, true)]);
    }

    #[test]
    fn iter_para_shapes_yields_all() {
        let mut store = HwpxStyleStore::new();
        store.push_para_shape(HwpxParaShape { line_spacing: 130, ..Default::default() });
        store.push_para_shape(HwpxParaShape { line_spacing: 200, ..Default::default() });
        let spacings: Vec<i32> = store.iter_para_shapes().map(|p| p.line_spacing).collect();
        assert_eq!(spacings, vec![130, 200]);
    }

    #[test]
    fn iter_empty_store() {
        let store = HwpxStyleStore::new();
        assert_eq!(store.iter_fonts().count(), 0);
        assert_eq!(store.iter_char_shapes().count(), 0);
        assert_eq!(store.iter_para_shapes().count(), 0);
    }

    // ── HwpxFontRef default ──────────────────────────────────────

    #[test]
    fn font_ref_default_all_zero() {
        let r = HwpxFontRef::default();
        assert_eq!(r.hangul.get(), 0);
        assert_eq!(r.latin.get(), 0);
        assert_eq!(r.hanja.get(), 0);
        assert_eq!(r.japanese.get(), 0);
        assert_eq!(r.other.get(), 0);
        assert_eq!(r.symbol.get(), 0);
        assert_eq!(r.user.get(), 0);
    }

    // ── HwpxCharShape default ────────────────────────────────────

    #[test]
    fn char_shape_default_values() {
        let cs = HwpxCharShape::default();
        assert_eq!(cs.height, HwpUnit::new(1000).unwrap()); // 10pt default
        assert_eq!(cs.text_color, Color::BLACK);
        assert_eq!(cs.shade_color, None);
        assert!(!cs.bold);
        assert!(!cs.italic);
        assert_eq!(cs.underline_type, UnderlineType::None);
        assert_eq!(cs.underline_color, None);
        assert_eq!(cs.strikeout_shape, StrikeoutShape::None);
        assert_eq!(cs.strikeout_color, None);
    }

    // ── HwpxParaShape default ────────────────────────────────────

    #[test]
    fn para_shape_default_values() {
        let ps = HwpxParaShape::default();
        assert_eq!(ps.alignment, Alignment::Left);
        assert_eq!(ps.margin_left, hwpforge_core::ParagraphMeasure::HwpUnit(HwpUnit::ZERO));
        assert_eq!(ps.indent, hwpforge_core::ParagraphMeasure::HwpUnit(HwpUnit::ZERO));
        assert_eq!(ps.line_spacing, 160);
        assert_eq!(ps.line_spacing_type, LineSpacingType::Percentage);
    }

    // ── parse_hex_color ──────────────────────────────────────────

    #[test]
    fn parse_hex_color_valid() {
        let c = parse_hex_color("#FF0000");
        assert_eq!(c.red(), 255);
        assert_eq!(c.green(), 0);
        assert_eq!(c.blue(), 0);
    }

    #[test]
    fn parse_hex_color_lowercase() {
        let c = parse_hex_color("#00ff00");
        assert_eq!(c.green(), 255);
    }

    #[test]
    fn parse_hex_color_no_hash() {
        let c = parse_hex_color("0000FF");
        assert_eq!(c.blue(), 255);
    }

    #[test]
    fn parse_hex_color_none_returns_black() {
        assert_eq!(parse_hex_color("none"), Color::BLACK);
        assert_eq!(parse_hex_color("NONE"), Color::BLACK);
    }

    #[test]
    fn parse_hex_color_empty_returns_black() {
        assert_eq!(parse_hex_color(""), Color::BLACK);
    }

    #[test]
    fn parse_hex_color_invalid_returns_black() {
        assert_eq!(parse_hex_color("#GGHHII"), Color::BLACK);
        assert_eq!(parse_hex_color("#FFF"), Color::BLACK); // too short
        assert_eq!(parse_hex_color("garbage"), Color::BLACK);
    }

    #[test]
    fn parse_hex_color_white() {
        let c = parse_hex_color("#FFFFFF");
        assert_eq!(c, Color::WHITE);
    }

    // ── parse_alignment ──────────────────────────────────────────

    #[test]
    fn parse_alignment_standard() {
        assert_eq!(parse_alignment("LEFT"), Alignment::Left);
        assert_eq!(parse_alignment("CENTER"), Alignment::Center);
        assert_eq!(parse_alignment("RIGHT"), Alignment::Right);
        assert_eq!(parse_alignment("JUSTIFY"), Alignment::Justify);
    }

    #[test]
    fn parse_alignment_both_maps_to_justify() {
        // HWPX: "BOTH" means 양쪽 맞춤 (Justify), not Left
        assert_eq!(parse_alignment("BOTH"), Alignment::Justify);
    }

    #[test]
    fn parse_alignment_case_insensitive() {
        assert_eq!(parse_alignment("center"), Alignment::Center);
        assert_eq!(parse_alignment("Right"), Alignment::Right);
    }

    #[test]
    fn parse_alignment_distribute() {
        assert_eq!(parse_alignment("DISTRIBUTE"), Alignment::Distribute);
        assert_eq!(parse_alignment("distribute"), Alignment::Distribute);
        assert_eq!(parse_alignment("DISTRIBUTE_SPACE"), Alignment::DistributeFlush);
        assert_eq!(parse_alignment("distribute_space"), Alignment::DistributeFlush);
        assert_eq!(parse_alignment("DISTRIBUTE_FLUSH"), Alignment::DistributeFlush);
        assert_eq!(parse_alignment("distribute_flush"), Alignment::DistributeFlush);
    }

    #[test]
    fn parse_alignment_unknown_defaults_left() {
        assert_eq!(parse_alignment("DISTRIBUTED"), Alignment::Left);
        assert_eq!(parse_alignment(""), Alignment::Left);
    }

    // ── HwpxStyle operations ────────────────────────────────────

    #[test]
    fn push_and_get_style() {
        let mut store = HwpxStyleStore::new();
        let style = HwpxStyle {
            id: 0,
            style_type: "PARA".into(),
            name: "바탕글".into(),
            eng_name: "Normal".into(),
            para_pr_id_ref: 0,
            char_pr_id_ref: 0,
            next_style_id_ref: 0,
            lang_id: 1042,
            lock_form: 0,
        };
        store.push_style(style);
        assert_eq!(store.style_count(), 1);
        let s = store.style(0).unwrap();
        assert_eq!(s.name, "바탕글");
        assert_eq!(s.eng_name, "Normal");
        assert_eq!(s.style_type, "PARA");
    }

    #[test]
    fn style_index_out_of_bounds() {
        let store = HwpxStyleStore::new();
        let err = store.style(0).unwrap_err();
        match err {
            HwpxError::IndexOutOfBounds { kind, index, max } => {
                assert_eq!(kind, "style");
                assert_eq!(index, 0);
                assert_eq!(max, 0);
            }
            _ => panic!("expected IndexOutOfBounds"),
        }
    }

    #[test]
    fn iter_styles_yields_all() {
        let mut store = HwpxStyleStore::new();
        store.push_style(HwpxStyle {
            id: 0,
            style_type: "PARA".into(),
            name: "바탕글".into(),
            eng_name: "Normal".into(),
            para_pr_id_ref: 0,
            char_pr_id_ref: 0,
            next_style_id_ref: 0,
            lang_id: 1042,
            lock_form: 0,
        });
        store.push_style(HwpxStyle {
            id: 1,
            style_type: "CHAR".into(),
            name: "본문".into(),
            eng_name: "Body".into(),
            para_pr_id_ref: 1,
            char_pr_id_ref: 1,
            next_style_id_ref: 1,
            lang_id: 1042,
            lock_form: 0,
        });
        let names: Vec<&str> = store.iter_styles().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["바탕글", "본문"]);
    }

    // ── from_registry bridge tests ──────────────────────────────

    #[test]
    fn from_registry_empty_produces_empty_store() {
        let registry: StyleRegistry = serde_json::from_str(
            r#"{"fonts":[],"char_shapes":[],"para_shapes":[],"style_entries":{}}"#,
        )
        .unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();

        // Empty registry injects 한글-compatible defaults:
        // 1 font × 7 language groups, 7 default charShapes, 20 default paraShapes,
        // 22 required styles (Modern default set)
        assert_eq!(store.font_count(), 7);
        assert_eq!(store.char_shape_count(), 7); // 7 default charPr groups
        assert_eq!(store.para_shape_count(), 20); // 20 default paraPr groups
        assert_eq!(store.style_count(), 22);
    }

    #[test]
    fn from_registry_preserves_counts() {
        let template = builtin_default().unwrap();
        let registry = StyleRegistry::from_template(&template).unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();

        // Fonts are mirrored across 7 language groups (HANGUL, LATIN, HANJA, JAPANESE, OTHER, SYMBOL, USER)
        assert_eq!(store.font_count(), registry.font_count() * 7);
        // 7 default charShapes + user charShapes; 20 default paraShapes + user paraShapes
        assert_eq!(store.char_shape_count(), 7 + registry.char_shape_count());
        assert_eq!(store.para_shape_count(), 20 + registry.para_shape_count());
        // +22 for injected Modern default styles (the default HancomStyleSet)
        assert_eq!(store.style_count(), registry.style_count() + 22);
    }

    #[test]
    fn from_registry_font_face_names_match() {
        let template = builtin_default().unwrap();
        let registry = StyleRegistry::from_template(&template).unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();

        let font_count = registry.font_count();
        let langs = ["HANGUL", "LATIN", "HANJA", "JAPANESE", "OTHER", "SYMBOL", "USER"];
        // Fonts are stored as: lang0[font0, font1, ...], lang1[font0, font1, ...], ...
        for (lang_idx, &lang) in langs.iter().enumerate() {
            for (font_idx, font_id) in registry.fonts.iter().enumerate() {
                let store_idx = lang_idx * font_count + font_idx;
                let hwpx_font = store.font(FontIndex::new(store_idx)).unwrap();
                assert_eq!(hwpx_font.face_name, font_id.as_str());
                assert_eq!(hwpx_font.lang, lang);
            }
        }
    }

    #[test]
    fn from_registry_char_shape_properties() {
        let template = builtin_default().unwrap();
        let registry = StyleRegistry::from_template(&template).unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();

        // User charShapes start at index 7 (after 7 default charPr groups)
        for (i, bp_cs) in registry.char_shapes.iter().enumerate() {
            let hwpx_cs = store.char_shape(CharShapeIndex::new(7 + i)).unwrap();
            assert_eq!(hwpx_cs.height, bp_cs.size);
            assert_eq!(hwpx_cs.text_color, bp_cs.color);
            assert_eq!(hwpx_cs.shade_color, bp_cs.shade_color);
            assert_eq!(hwpx_cs.bold, bp_cs.bold);
            assert_eq!(hwpx_cs.italic, bp_cs.italic);
            assert_eq!(hwpx_cs.underline_type, bp_cs.underline_type);
            assert_eq!(hwpx_cs.underline_shape, bp_cs.underline_shape);
            assert_eq!(hwpx_cs.underline_color, bp_cs.underline_color);
            assert_eq!(hwpx_cs.strikeout_shape, bp_cs.strikeout_shape);
            assert_eq!(hwpx_cs.strikeout_color, bp_cs.strikeout_color);
            assert_eq!(hwpx_cs.vertical_position, bp_cs.vertical_position);
            assert_eq!(hwpx_cs.outline_type, bp_cs.outline);
            assert_eq!(hwpx_cs.shadow, bp_cs.shadow);
            assert_eq!(hwpx_cs.emboss_type, bp_cs.emboss);
            assert_eq!(hwpx_cs.engrave_type, bp_cs.engrave);
        }
    }

    #[test]
    fn from_registry_carries_non_solid_underline_shape() {
        // Regression: the Blueprint→HwpxCharShape bridge used to hardcode
        // underline_shape = Solid, silently dropping every non-Solid line
        // family authored via a template/builder. Mutate a resolved CharShape
        // to a non-default shape and assert it survives to the store.
        let template = builtin_default().unwrap();
        let mut registry = StyleRegistry::from_template(&template).unwrap();
        assert!(!registry.char_shapes.is_empty(), "default template has char shapes");
        registry.char_shapes[0].underline_type = UnderlineType::Bottom;
        registry.char_shapes[0].underline_shape = UnderlineShape::Wave;

        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        let hwpx_cs = store.char_shape(CharShapeIndex::new(7)).unwrap();
        assert_eq!(hwpx_cs.underline_shape, UnderlineShape::Wave);
        assert_eq!(hwpx_cs.underline_type, UnderlineType::Bottom);
    }

    /// A Blueprint shadow reaches the store whole: kind, color and offsets.
    /// 이것을 실패시키는 것: 다리가 종류만 옮기는 것(`CharShadow::new(cs.shadow.kind())`).
    #[test]
    fn from_registry_carries_the_whole_char_shadow() {
        use hwpforge_foundation::{ShadowOffset, ShadowType};
        let template = builtin_default().unwrap();
        let mut registry = StyleRegistry::from_template(&template).unwrap();
        let shadow = CharShadow::new(ShadowType::Continuous)
            .with_color(Some(Color::from_rgb(0x12, 0x34, 0x56)))
            .unwrap()
            .with_offset(ShadowOffset::new(-3).unwrap(), ShadowOffset::new(4).unwrap());
        registry.char_shapes[0].shadow = shadow;

        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        assert_eq!(store.char_shape(CharShapeIndex::new(7)).unwrap().shadow, shadow);
    }

    #[test]
    fn from_registry_para_shape_properties() {
        let template = builtin_default().unwrap();
        let registry = StyleRegistry::from_template(&template).unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();

        // User paraShapes start at index 20 (after 20 default paraPr groups)
        for (i, bp_ps) in registry.para_shapes.iter().enumerate() {
            let hwpx_ps = store.para_shape(ParaShapeIndex::new(20 + i)).unwrap();
            assert_eq!(hwpx_ps.alignment, bp_ps.alignment);
            assert_eq!(
                hwpx_ps.margin_left,
                hwpforge_core::ParagraphMeasure::HwpUnit(bp_ps.indent_left)
            );
            assert_eq!(
                hwpx_ps.margin_right,
                hwpforge_core::ParagraphMeasure::HwpUnit(bp_ps.indent_right)
            );
            assert_eq!(
                hwpx_ps.indent,
                hwpforge_core::ParagraphMeasure::HwpUnit(bp_ps.indent_first_line)
            );
            assert_eq!(
                hwpx_ps.spacing_before,
                hwpforge_core::ParagraphMeasure::HwpUnit(bp_ps.space_before)
            );
            assert_eq!(
                hwpx_ps.spacing_after,
                hwpforge_core::ParagraphMeasure::HwpUnit(bp_ps.space_after)
            );
            assert_eq!(hwpx_ps.line_spacing, bp_ps.line_spacing_value.round() as i32);
        }
    }

    #[test]
    fn from_registry_carries_custom_tab_definitions_and_refs() {
        let mut registry = StyleRegistry::with_fonts(vec![]);
        registry.numberings.push(NumberingDef {
            id: 42,
            start: 0,
            levels: vec![hwpforge_core::ParaHead {
                start: 1,
                level: 1,
                num_format: NumberFormatType::Digit,
                text: "^1.".into(),
                checkable: false,
            }],
        });
        // ParaShape is #[non_exhaustive]; build via default() + non-default fields.
        let mut ps = ParaShape::default();
        ps.line_spacing_type = LineSpacingType::Percentage;
        ps.line_spacing_value = 160.0;
        ps.widow_orphan = true;
        ps.tab_def_id = 3;
        registry.para_shapes.push(ps);
        registry.tabs.push(TabDef {
            id: 3,
            auto_tab_left: false,
            auto_tab_right: false,
            stops: vec![TabStop {
                position: hwpforge_core::ParagraphMeasure::HwpUnit(HwpUnit::new(15000).unwrap()),
                align: TabAlign::Left,
                leader: TabLeader::dot(),
            }],
        });

        let store = HwpxStyleStore::from_registry(&registry).unwrap();

        let hwpx_ps = store.para_shape(ParaShapeIndex::new(20)).unwrap();
        assert_eq!(hwpx_ps.tab_pr_id_ref, 3);

        let tabs: Vec<_> = store.iter_tabs().cloned().collect();
        assert_eq!(tabs.len(), 4);
        assert_eq!(tabs[3].id, 3);
        assert_eq!(tabs[3].stops.len(), 1);
        assert_eq!(
            tabs[3].stops[0].position,
            hwpforge_core::ParagraphMeasure::HwpUnit(HwpUnit::new(15000).unwrap())
        );
    }

    #[test]
    fn from_registry_lowers_shared_list_ref_into_wire_triple() {
        let mut registry = StyleRegistry::with_fonts(vec![]);
        registry.numberings.push(NumberingDef {
            id: 42,
            start: 0,
            levels: vec![hwpforge_core::ParaHead {
                start: 1,
                level: 1,
                num_format: NumberFormatType::Digit,
                text: "^1.".into(),
                checkable: false,
            }],
        });
        let mut ps = ParaShape::default();
        ps.line_spacing_type = LineSpacingType::Percentage;
        ps.line_spacing_value = 160.0;
        ps.widow_orphan = true;
        ps.list = Some(ParagraphListRef::Number {
            numbering_id: hwpforge_foundation::NumberingIndex::new(0),
            level: 2,
        });
        registry.para_shapes.push(ps);

        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        let hwpx_ps = store.para_shape(ParaShapeIndex::new(20)).unwrap();
        assert_eq!(hwpx_ps.heading_type, HeadingType::Number);
        assert_eq!(hwpx_ps.heading_id_ref, 1);
        assert_eq!(hwpx_ps.heading_level, 2);
    }

    #[test]
    fn from_registry_lowers_outline_list_ref_using_zero_based_hwpx_level() {
        let mut registry = StyleRegistry::with_fonts(vec![]);
        let mut ps = ParaShape::default();
        ps.line_spacing_type = LineSpacingType::Percentage;
        ps.line_spacing_value = 160.0;
        ps.widow_orphan = true;
        ps.list = Some(ParagraphListRef::Outline { level: 0 });
        registry.para_shapes.push(ps);

        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        let hwpx_ps = store.para_shape(ParaShapeIndex::new(20)).unwrap();
        assert_eq!(hwpx_ps.heading_type, HeadingType::Outline);
        assert_eq!(hwpx_ps.heading_id_ref, 0);
        assert_eq!(hwpx_ps.heading_level, 0);
    }

    #[test]
    fn from_registry_rejects_invalid_shared_list_definition_indices() {
        let mut registry = StyleRegistry::with_fonts(vec![]);
        let mut ps = ParaShape::default();
        ps.line_spacing_type = LineSpacingType::Percentage;
        ps.line_spacing_value = 160.0;
        ps.widow_orphan = true;
        ps.list = Some(ParagraphListRef::Number {
            numbering_id: hwpforge_foundation::NumberingIndex::new(99),
            level: 0,
        });
        registry.para_shapes.push(ps);

        let err = HwpxStyleStore::from_registry(&registry).unwrap_err();
        assert!(matches!(err, HwpxError::IndexOutOfBounds { kind: "numbering definition", .. }));
    }

    #[test]
    fn from_registry_style_entries_reference_valid_indices() {
        let template = builtin_default().unwrap();
        let registry = StyleRegistry::from_template(&template).unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();

        for i in 0..store.style_count() {
            let style = store.style(i).unwrap();
            // Style type is either "PARA" or "CHAR" (default styles include both)
            assert!(
                style.style_type == "PARA" || style.style_type == "CHAR",
                "unexpected style_type '{}' for style '{}'",
                style.style_type,
                style.name
            );
            assert!(
                (style.char_pr_id_ref as usize) < store.char_shape_count(),
                "char_pr_id_ref {} out of bounds for style '{}'",
                style.char_pr_id_ref,
                style.name
            );
            assert!(
                (style.para_pr_id_ref as usize) < store.para_shape_count(),
                "para_pr_id_ref {} out of bounds for style '{}'",
                style.para_pr_id_ref,
                style.name
            );
        }
    }

    // ── HancomStyleSet count tests ──────────────────────────────

    #[test]
    fn default_style_set_classic_count() {
        assert_eq!(HancomStyleSet::Classic.count(), 18);
    }

    #[test]
    fn default_style_set_modern_count() {
        assert_eq!(HancomStyleSet::Modern.count(), 22);
    }

    #[test]
    fn default_style_set_latest_count() {
        assert_eq!(HancomStyleSet::Latest.count(), 23);
    }

    #[test]
    fn default_style_set_modern_is_default() {
        assert_eq!(HancomStyleSet::default(), HancomStyleSet::Modern);
    }

    // ── with_default_fonts ───────────────────────────────────────

    #[test]
    fn with_default_fonts_creates_seven_fonts() {
        let store = HwpxStyleStore::with_default_fonts("함초롬돋움");
        assert_eq!(store.font_count(), 7);
    }

    #[test]
    fn with_default_fonts_all_names_match() {
        let font_name = "나눔고딕";
        let store = HwpxStyleStore::with_default_fonts(font_name);
        for font in store.iter_fonts() {
            assert_eq!(font.face_name, font_name);
        }
    }

    #[test]
    fn with_default_fonts_lang_groups_correct() {
        let store = HwpxStyleStore::with_default_fonts("함초롬바탕");
        let langs: Vec<&str> = store.iter_fonts().map(|f| f.lang.as_str()).collect();
        assert_eq!(langs, vec!["HANGUL", "LATIN", "HANJA", "JAPANESE", "OTHER", "SYMBOL", "USER"]);
    }

    #[test]
    fn with_default_fonts_use_group_local_zero_ids() {
        let store = HwpxStyleStore::with_default_fonts("함초롬바탕");
        let ids: Vec<u32> = store.iter_fonts().map(|font| font.id).collect();
        assert_eq!(ids, vec![0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn from_registry_with_classic_style_set() {
        let registry: StyleRegistry = serde_json::from_str(
            r#"{"fonts":[],"char_shapes":[],"para_shapes":[],"style_entries":{}}"#,
        )
        .unwrap();
        let store = HwpxStyleStore::from_registry_with(&registry, HancomStyleSet::Classic).unwrap();
        assert_eq!(store.style_set(), HancomStyleSet::Classic);
        // Classic injects exactly 18 default styles
        assert_eq!(store.style_count(), 18);
        // 쪽 번호 at Classic position (id=9)
        assert_eq!(store.style(9).unwrap().name, "쪽 번호");
    }

    #[test]
    fn modern_styles_match_golden_fixture() {
        // Modern header style defaults (한글 2022+)
        let styles = HancomStyleSet::Modern.default_styles();
        // 개요 8-10 inserted at 9-11
        assert_eq!(styles[9].name, "개요 8");
        assert_eq!(styles[10].name, "개요 9");
        assert_eq!(styles[11].name, "개요 10");
        // 쪽 번호 shifted to 12
        assert_eq!(styles[12].name, "쪽 번호");
        assert_eq!(styles[12].style_type, "CHAR");
        // 캡션 at 21
        assert_eq!(styles[21].name, "캡션");
        assert_eq!(styles[21].style_type, "PARA");
    }

    // ── Border Fill tests ─────────────────────────────────────────

    #[test]
    fn default_border_fills_count() {
        use hwpforge_blueprint::{builtins::builtin_default, registry::StyleRegistry};
        let template = builtin_default().unwrap();
        let registry = StyleRegistry::from_template(&template).unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        assert_eq!(store.border_fill_count(), 3, "from_registry produces exactly 3 default fills");
    }

    #[test]
    fn default_border_fill_page() {
        // id=1: page border — empty borders, no fill
        let bf = HwpxBorderFill::default_page_border();
        assert_eq!(bf.id, 1);
        assert!(!bf.three_d);
        assert!(!bf.shadow);
        assert_eq!(bf.center_line, "NONE");
        assert_eq!(bf.left.line_type, "NONE");
        assert_eq!(bf.right.line_type, "NONE");
        assert_eq!(bf.top.line_type, "NONE");
        assert_eq!(bf.bottom.line_type, "NONE");
        assert_eq!(bf.diagonal.as_ref().unwrap().line_type, "SOLID");
        assert!(bf.fill.is_none());
    }

    #[test]
    fn default_border_fill_char() {
        // id=2: char background — must have WinBrush fill
        let bf = HwpxBorderFill::default_char_background();
        assert_eq!(bf.id, 2);
        assert!(bf.fill.is_some(), "char background must have a fill brush");
        match bf.fill.as_ref().unwrap() {
            HwpxFill::WinBrush { face_color, hatch_color, alpha } => {
                assert_eq!(face_color, "none");
                assert_eq!(hatch_color, "#FF000000");
                assert_eq!(alpha, "0");
            }
        }
        assert_eq!(bf.fill_hatch_style, None);
    }

    #[test]
    fn default_border_fill_table() {
        // id=3: table border — SOLID on all 4 sides, 0.12 mm
        let bf = HwpxBorderFill::default_table_border();
        assert_eq!(bf.id, 3);
        assert_eq!(bf.left.line_type, "SOLID");
        assert_eq!(bf.left.width, "0.12 mm");
        assert_eq!(bf.right.line_type, "SOLID");
        assert_eq!(bf.top.line_type, "SOLID");
        assert_eq!(bf.bottom.line_type, "SOLID");
        assert_eq!(bf.diagonal.as_ref().unwrap().line_type, "SOLID");
        assert_eq!(bf.diagonal.as_ref().unwrap().width, "0.1 mm");
        assert!(bf.fill.is_none());
    }

    // ── borderFill → StyleLookup 렌더 표면 ──────────────────

    fn render_border_fill(id: u32, left: HwpxBorderLine, fill: Option<HwpxFill>) -> HwpxBorderFill {
        HwpxBorderFill::new(
            id,
            false,
            false,
            "NONE",
            left,
            HwpxBorderLine::default(),
            HwpxBorderLine::default(),
            HwpxBorderLine::default(),
            None,
            HwpxDiagonalLine::default(),
            HwpxDiagonalLine::default(),
            fill,
        )
    }

    #[test]
    fn border_fill_lines_parse_solid_and_refuse_to_fake_unsupported() {
        use hwpforge_core::BorderLineKind;
        let mut store = HwpxStyleStore::new();
        let mut bf = render_border_fill(
            1,
            HwpxBorderLine {
                line_type: "SOLID".into(),
                width: "0.12 mm".into(),
                color: "#FF0000".into(),
            },
            None,
        );
        bf.top = HwpxBorderLine {
            line_type: "DASH".into(),
            width: "0.1 mm".into(),
            color: "#000000".into(),
        };
        bf.bottom = HwpxBorderLine {
            line_type: "SOLID".into(),
            width: "garbage".into(),
            color: "#000000".into(),
        };
        store.push_border_fill(bf);

        let lines = store.border_fill_lines(1).expect("registered id");
        assert_eq!(lines.left.kind, BorderLineKind::Solid);
        assert_eq!(lines.left.width, HwpUnit::from_mm(0.12).unwrap());
        assert_eq!(lines.left.color, Color::from_rgb(0xFF, 0, 0));
        // 기본 HwpxBorderLine = NONE → 선 없음.
        assert_eq!(lines.right.kind, BorderLineKind::None);
        // DASH = 미지원 종류, width 파싱 실패 = 신뢰 불가 — 둘 다 Other (fake 금지).
        assert_eq!(lines.top.kind, BorderLineKind::Other);
        assert_eq!(lines.bottom.kind, BorderLineKind::Other);
        // 미등록 id = None.
        assert!(store.border_fill_lines(99).is_none());
    }

    #[test]
    fn border_fill_face_distinguishes_none_solid_unsupported() {
        use hwpforge_core::FillKind;
        let mut store = HwpxStyleStore::new();
        // id 1: 채움 없음
        store.push_border_fill(render_border_fill(1, HwpxBorderLine::default(), None));
        // id 2: 단색
        store.push_border_fill(render_border_fill(
            2,
            HwpxBorderLine::default(),
            Some(HwpxFill::WinBrush {
                face_color: "#F2F2F2".into(),
                hatch_color: "#000000".into(),
                alpha: String::new(),
            }),
        ));
        // id 3: face "none" = 투명
        store.push_border_fill(render_border_fill(
            3,
            HwpxBorderLine::default(),
            Some(HwpxFill::WinBrush {
                face_color: "none".into(),
                hatch_color: "#000000".into(),
                alpha: String::new(),
            }),
        ));
        // id 4: hatch 패턴 — face 색만 칠하면 fake
        let mut hatch = render_border_fill(
            4,
            HwpxBorderLine::default(),
            Some(HwpxFill::WinBrush {
                face_color: "#FFFFFF".into(),
                hatch_color: "#000000".into(),
                alpha: String::new(),
            }),
        );
        hatch.fill_hatch_style = Some("HORIZONTAL".into());
        store.push_border_fill(hatch);
        // id 5: gradient
        let mut grad = render_border_fill(5, HwpxBorderLine::default(), None);
        grad.gradient_fill = Some(HwpxGradientFill {
            gradient_type: GradientType::Linear,
            angle: 0,
            center_x: 0,
            center_y: 0,
            step: 50,
            step_center: 50,
            alpha: 0,
            colors: vec![Color::BLACK, Color::from_rgb(255, 255, 255)],
        });
        store.push_border_fill(grad);

        assert_eq!(store.border_fill_face(1), Some(FillKind::None));
        assert_eq!(
            store.border_fill_face(2),
            Some(FillKind::Solid(Color::from_rgb(0xF2, 0xF2, 0xF2)))
        );
        assert_eq!(store.border_fill_face(3), Some(FillKind::None));
        assert_eq!(store.border_fill_face(4), Some(FillKind::Unsupported));
        assert_eq!(store.border_fill_face(5), Some(FillKind::Unsupported));
        assert!(store.border_fill_face(99).is_none());
    }

    #[test]
    fn push_user_border_fill() {
        // 이것을 실패시키는 것: push/get이 위치 1 대신 공개 label 4를 사용.
        let mut store = HwpxStyleStore::new();
        let bf = HwpxBorderFill {
            id: 4,
            three_d: false,
            shadow: false,
            center_line: "NONE".into(),
            left: HwpxBorderLine {
                line_type: "DASH".into(),
                width: "0.2 mm".into(),
                color: "#FF0000".into(),
            },
            right: HwpxBorderLine::default(),
            top: HwpxBorderLine::default(),
            bottom: HwpxBorderLine::default(),
            diagonal: Some(HwpxBorderLine::default()),
            slash_type: "NONE".into(),
            back_slash_type: "NONE".into(),
            slash: HwpxDiagonalLine::default(),
            back_slash: HwpxDiagonalLine::default(),
            fill: None,
            fill_hatch_style: None,
            gradient_fill: None,
            image_fill: None,
        };
        let returned_id = store.push_border_fill(bf);
        assert_eq!(returned_id, 1);
        assert_eq!(store.border_fill_count(), 1);
        let fetched = store.border_fill(returned_id).unwrap();
        assert_eq!(fetched.left.line_type, "DASH");
        assert_eq!(fetched.left.width, "0.2 mm");
    }

    #[test]
    fn set_slash_and_back_slash_keep_legacy_fields_in_sync() {
        let mut bf = HwpxBorderFill::default_page_border();
        bf.set_slash(HwpxDiagonalLine {
            border_type: "CENTER".into(),
            crooked: true,
            is_counter: false,
        });
        bf.set_back_slash(HwpxDiagonalLine {
            border_type: "ALL".into(),
            crooked: false,
            is_counter: true,
        });

        assert_eq!(bf.slash_type, "CENTER");
        assert_eq!(bf.back_slash_type, "ALL");
        assert_eq!(bf.effective_slash_type(), "CENTER");
        assert_eq!(bf.effective_back_slash_type(), "ALL");
    }

    #[test]
    fn set_gradient_fill_clears_legacy_fill_fields() {
        let mut bf = HwpxBorderFill::default_char_background();
        bf.set_gradient_fill(HwpxGradientFill {
            gradient_type: GradientType::Linear,
            angle: 90,
            center_x: 0,
            center_y: 0,
            step: 255,
            step_center: 50,
            alpha: 0,
            colors: vec![Color::from_rgb(255, 0, 0), Color::from_rgb(0, 255, 0)],
        });

        assert!(bf.fill.is_none());
        assert!(bf.fill_hatch_style.is_none());
        assert!(bf.gradient_fill.is_some());
        assert!(bf.image_fill.is_none());
        assert_eq!(bf.fill_source_count(), 1);
    }

    #[test]
    fn set_image_fill_clears_gradient_fill() {
        let mut bf = HwpxBorderFill::default_page_border();
        bf.set_gradient_fill(HwpxGradientFill {
            gradient_type: GradientType::Linear,
            angle: 90,
            center_x: 0,
            center_y: 0,
            step: 255,
            step_center: 50,
            alpha: 0,
            colors: vec![Color::from_rgb(255, 0, 0), Color::from_rgb(0, 255, 0)],
        });
        bf.set_image_fill(HwpxImageFill {
            mode: "TOTAL".into(),
            binary_item_id_ref: "BIN0001".into(),
            bright: 0,
            contrast: 0,
            effect: "REAL_PIC".into(),
            alpha: 0,
        });

        assert!(bf.fill.is_none());
        assert!(bf.gradient_fill.is_none());
        assert!(bf.image_fill.is_some());
        assert_eq!(bf.fill_source_count(), 1);
    }

    #[test]
    fn border_fill_not_found_returns_error() {
        let store = HwpxStyleStore::new();
        assert!(store.border_fill(1).is_err());
    }

    #[test]
    fn from_registry_border_fills_have_correct_ids() {
        use hwpforge_blueprint::{builtins::builtin_default, registry::StyleRegistry};
        let template = builtin_default().unwrap();
        let registry = StyleRegistry::from_template(&template).unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        // IDs are 1-based
        assert_eq!(store.border_fill(1).unwrap().id, 1);
        assert_eq!(store.border_fill(2).unwrap().id, 2);
        assert_eq!(store.border_fill(3).unwrap().id, 3);
    }

    // ── 7.3 per-style shape injection tests ──────────────────────

    #[test]
    fn from_registry_injects_7_default_char_shapes() {
        let registry: StyleRegistry = serde_json::from_str(
            r#"{"fonts":[],"char_shapes":[],"para_shapes":[],"style_entries":{}}"#,
        )
        .unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        assert_eq!(store.char_shape_count(), 7, "must have exactly 7 default charPr groups");
    }

    #[test]
    fn from_registry_injects_20_default_para_shapes() {
        let registry: StyleRegistry = serde_json::from_str(
            r#"{"fonts":[],"char_shapes":[],"para_shapes":[],"style_entries":{}}"#,
        )
        .unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        assert_eq!(store.para_shape_count(), 20, "must have exactly 20 default paraPr groups");
    }

    #[test]
    fn default_char_shape_0_is_batang_10pt_black() {
        // charPr 0 = 함초롬바탕 10pt #000000 (바탕글/본문/개요1-7/캡션)
        let registry: StyleRegistry = serde_json::from_str(
            r#"{"fonts":[],"char_shapes":[],"para_shapes":[],"style_entries":{}}"#,
        )
        .unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        let cs = store.char_shape(CharShapeIndex::new(0)).unwrap();
        assert_eq!(cs.height.as_i32(), 1000); // 10pt
        assert_eq!(cs.text_color, Color::BLACK);
        assert!(!cs.bold);
        assert!(!cs.italic);
    }

    #[test]
    fn default_char_shape_5_is_toc_heading() {
        // charPr 5 = 함초롬돋움 16pt #2E74B5 (차례 제목)
        let registry: StyleRegistry = serde_json::from_str(
            r#"{"fonts":[],"char_shapes":[],"para_shapes":[],"style_entries":{}}"#,
        )
        .unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        let cs = store.char_shape(CharShapeIndex::new(5)).unwrap();
        assert_eq!(cs.height.as_i32(), 1600); // 16pt
        assert_eq!(cs.text_color, Color::from_rgb(0x2E, 0x74, 0xB5));
    }

    #[test]
    fn from_registry_user_shapes_offset() {
        // User charShapes must start at index 7, user paraShapes at index 20
        let template = builtin_default().unwrap();
        let registry = StyleRegistry::from_template(&template).unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        // First user charShape is at index 7
        assert!(store.char_shape(CharShapeIndex::new(7)).is_ok());
        // First user paraShape is at index 20
        assert!(store.para_shape(ParaShapeIndex::new(20)).is_ok());
    }

    #[test]
    fn from_registry_default_style_refs_match_groups() {
        // Default styles must reference the correct charPr/paraPr group indices
        let registry: StyleRegistry = serde_json::from_str(
            r#"{"fonts":[],"char_shapes":[],"para_shapes":[],"style_entries":{}}"#,
        )
        .unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        let defaults = HancomStyleSet::Modern.default_styles();
        for (idx, entry) in defaults.iter().enumerate() {
            let style = store.style(idx).unwrap();
            assert_eq!(
                style.char_pr_id_ref, entry.char_pr_group as u32,
                "charPr ref mismatch for style '{}'",
                entry.name
            );
            assert_eq!(
                style.para_pr_id_ref, entry.para_pr_group as u32,
                "paraPr ref mismatch for style '{}'",
                entry.name
            );
        }
    }

    // ── serde round-trip tests ─────────────────────────────────

    #[test]
    fn char_shape_roundtrip_json() {
        let cs = HwpxCharShape::default();
        let json = serde_json::to_string(&cs).unwrap();
        let restored: HwpxCharShape = serde_json::from_str(&json).unwrap();
        assert_eq!(cs, restored);
    }

    #[test]
    fn para_shape_roundtrip_json() {
        let ps = HwpxParaShape::default();
        let json = serde_json::to_string(&ps).unwrap();
        let restored: HwpxParaShape = serde_json::from_str(&json).unwrap();
        assert_eq!(ps, restored);
    }

    // 이것을 실패시키는 것: 부재에 기본 분류 생성 · None 키 출력 · 알려진 분류 값 변경.
    #[test]
    fn style_store_roundtrip_json() {
        let mut store = HwpxStyleStore::with_default_fonts("함초롬돋움");
        store.fonts[0].type_info =
            Some(HwpxFontTypeInfo::new("FCAT_MYUNGJO", [5, 4, 3, 2, 7, 8, 9, 10]));
        store.push_char_shape(HwpxCharShape::default());
        store.push_para_shape(HwpxParaShape::default());
        let json = serde_json::to_string_pretty(&store).unwrap();
        let restored: HwpxStyleStore = serde_json::from_str(&json).unwrap();
        assert_eq!(store.font_count(), restored.font_count());
        assert_eq!(store.char_shape_count(), restored.char_shape_count());
        assert_eq!(store.para_shape_count(), restored.para_shape_count());
        assert_eq!(store.fonts, restored.fonts);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            value["fonts"][0]["type_info"],
            serde_json::json!({
                "family_type": "FCAT_MYUNGJO", "values": [5, 4, 3, 2, 7, 8, 9, 10]
            })
        );
        for font in value["fonts"].as_array().unwrap().iter().skip(1) {
            assert!(font.get("type_info").is_none());
        }
        let legacy: HwpxFont =
            serde_json::from_str(r#"{"id":0,"face_name":"A","lang":"HANGUL"}"#).unwrap();
        assert_eq!(legacy.type_info, None);
    }

    #[test]
    fn from_registry_user_style_refs_are_offset_adjusted() {
        // User styles' charPr/paraPr refs must be offset by 7/20
        let template = builtin_default().unwrap();
        let registry = StyleRegistry::from_template(&template).unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        let defaults_len = HancomStyleSet::Modern.count();
        for (i, (_, entry)) in registry.style_entries().iter().enumerate() {
            let style = store.style(defaults_len + i).unwrap();
            assert_eq!(
                style.char_pr_id_ref,
                (entry.char_shape_id.get() + 7) as u32,
                "user charPr ref not offset-adjusted for style index {i}"
            );
            assert_eq!(
                style.para_pr_id_ref,
                (entry.para_shape_id.get() + 20) as u32,
                "user paraPr ref not offset-adjusted for style index {i}"
            );
        }
    }

    #[test]
    fn default_para_shape_0_is_batanggeul() {
        // paraPr 0 = JUSTIFY, left=0, 160% line spacing (바탕글)
        let registry: StyleRegistry = serde_json::from_str(
            r#"{"fonts":[],"char_shapes":[],"para_shapes":[],"style_entries":{}}"#,
        )
        .unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        let ps = store.para_shape(ParaShapeIndex::new(0)).unwrap();
        assert_eq!(ps.alignment, Alignment::Justify);
        assert_eq!(ps.margin_left.as_hwp_unit().unwrap().as_i32(), 0);
        assert_eq!(ps.line_spacing, 160);
    }

    #[test]
    fn default_para_shape_2_is_outline1() {
        // paraPr 2 = JUSTIFY, left=1000 (개요 1 with OUTLINE heading)
        let registry: StyleRegistry = serde_json::from_str(
            r#"{"fonts":[],"char_shapes":[],"para_shapes":[],"style_entries":{}}"#,
        )
        .unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        let ps = store.para_shape(ParaShapeIndex::new(2)).unwrap();
        assert_eq!(ps.alignment, Alignment::Justify);
        assert_eq!(ps.margin_left.as_hwp_unit().unwrap().as_i32(), 500);
        assert_eq!(ps.heading_type, HeadingType::Outline);
        assert_eq!(ps.heading_id_ref, 0);
        assert_eq!(ps.heading_level, 0);
        assert_eq!(ps.line_spacing, 160);
    }

    #[test]
    fn replace_font_swaps_matching_entries_only() {
        let mut store = HwpxStyleStore::with_default_fonts("함초롬돋움");
        // Add a second font (D2Coding) for all 7 lang groups
        for lang in &["HANGUL", "LATIN", "HANJA", "JAPANESE", "OTHER", "SYMBOL", "USER"] {
            store.push_font(HwpxFont {
                id: 1,
                face_name: "D2Coding".to_string(),
                lang: lang.to_string(),
                font_type: None,
                substitute: None,
                type_info: None,
            });
        }
        assert_eq!(store.font_count(), 14); // 7 (함초롬돋움) + 7 (D2Coding)

        store.replace_font("함초롬돋움", "맑은 고딕");

        // 함초롬돋움 should be replaced
        let first = store.iter_fonts().next().unwrap();
        assert_eq!(first.face_name, "맑은 고딕");

        // D2Coding should be preserved
        let d2 = store.iter_fonts().find(|f| f.face_name == "D2Coding");
        assert!(d2.is_some(), "D2Coding should not be replaced");

        // Total count unchanged
        assert_eq!(store.font_count(), 14);
    }

    /// A diagonal (slash or back-slash with a drawn
    /// diagonal line) or a center line counts as an inner line; none of them
    /// does not, nor an unknown id.
    /// 이것을 실패시키는 것: 대각선 판정 삭제 · 대각선 선 종류 무시(NONE 선에도 참) ·
    /// 중심선 무시.
    #[test]
    fn border_fill_inner_lines() {
        use hwpforge_core::StyleLookup;
        let mut store = HwpxStyleStore::new();
        let mut add = |id: u32, edit: &dyn Fn(&mut HwpxBorderFill)| {
            let mut bf = HwpxBorderFill::default_page_border();
            bf.id = id;
            edit(&mut bf);
            store.push_border_fill(bf);
        };
        add(1, &|_| {});
        add(2, &|bf| bf.slash.border_type = "CENTER".into());
        add(3, &|bf| {
            bf.back_slash_type = "CENTER".into();
            bf.diagonal =
                Some(HwpxBorderLine { line_type: "NONE".into(), ..HwpxBorderLine::default() });
        });
        add(4, &|bf| bf.center_line = "VERTICAL".into());
        let got: Vec<Option<bool>> =
            (1..=5).map(|id| store.border_fill_has_inner_lines(id)).collect();
        assert_eq!(got, [Some(false), Some(true), Some(false), Some(true), None]);
    }

    /// C: replacing a face with a different one clears its kind, substitute
    /// and classification; replacing it with itself keeps them.
    /// 이것을 실패시키는 것: 초기화 생략 · 같은 이름에서도 초기화.
    #[test]
    fn replace_font_clears_metadata_of_a_new_face() {
        let known = || {
            let mut font = HwpxFont::new(0, "휴먼명조", "HANGUL");
            font.font_type = Some(HwpxFontType::Hft);
            font.substitute = Some(HwpxSubstFont::new(Some(HwpxFontType::Hft), "한컴바탕"));
            font.type_info = Some(HwpxFontTypeInfo::new("FCAT_MYUNGJO", [5, 4, 0, 1, 1, 1, 1, 1]));
            font
        };
        let mut store = HwpxStyleStore::new();
        store.push_font(known());
        store.replace_font("휴먼명조", "휴먼명조");
        assert_eq!(store.font(FontIndex::new(0)).unwrap(), &known());
        store.replace_font("휴먼명조", "함초롬바탕");
        let font = store.font(FontIndex::new(0)).unwrap();
        assert_eq!(font.face_name, "함초롬바탕");
        assert_eq!((font.font_type, &font.substitute, &font.type_info), (None, &None, &None));
    }

    // ── StyleLookup impl tests ──────────────────────────────────

    /// Helper: build a minimal store with one font, one char shape, one para shape, one style.
    fn style_lookup_test_store() -> HwpxStyleStore {
        let mut store = HwpxStyleStore::new();
        // Font at index 0
        store.push_font(HwpxFont::new(0, "함초롬돋움", "HANGUL"));
        // Char shape at index 0: bold + italic + strikeout + superscript
        store.push_char_shape(HwpxCharShape {
            bold: true,
            italic: true,
            underline_type: UnderlineType::Bottom,
            strikeout_shape: StrikeoutShape::Solid,
            vertical_position: VerticalPosition::Superscript,
            height: HwpUnit::new(1200).unwrap(), // 12pt
            text_color: Color::from_rgb(255, 0, 0),
            font_ref: HwpxFontRef::default(), // hangul = FontIndex(0)
            ..Default::default()
        });
        // Para shape at index 0: center
        store.push_para_shape(HwpxParaShape { alignment: Alignment::Center, ..Default::default() });
        // Style at index 0: "개요 2"
        store.push_style(HwpxStyle {
            id: 0,
            style_type: "PARA".to_string(),
            name: "개요 2".to_string(),
            eng_name: "Outline 2".to_string(),
            para_pr_id_ref: 0,
            char_pr_id_ref: 0,
            next_style_id_ref: 0,
            lang_id: 1042,
            lock_form: 0,
        });
        store
    }

    #[test]
    fn style_lookup_char_bold() {
        use hwpforge_core::StyleLookup;
        let store = style_lookup_test_store();
        assert_eq!(store.char_bold(CharShapeIndex::new(0)), Some(true));
    }

    #[test]
    fn style_lookup_char_italic() {
        use hwpforge_core::StyleLookup;
        let store = style_lookup_test_store();
        assert_eq!(store.char_italic(CharShapeIndex::new(0)), Some(true));
    }

    #[test]
    fn style_lookup_char_underline() {
        use hwpforge_core::StyleLookup;
        let store = style_lookup_test_store();
        assert_eq!(store.char_underline(CharShapeIndex::new(0)), Some(UnderlineType::Bottom));
    }

    #[test]
    fn style_lookup_char_strikeout() {
        use hwpforge_core::StyleLookup;
        let store = style_lookup_test_store();
        assert_eq!(store.char_strikeout(CharShapeIndex::new(0)), Some(true));
    }

    #[test]
    fn style_lookup_char_superscript() {
        use hwpforge_core::StyleLookup;
        let store = style_lookup_test_store();
        assert_eq!(store.char_superscript(CharShapeIndex::new(0)), Some(true));
        // Superscript is not subscript
        assert_eq!(store.char_subscript(CharShapeIndex::new(0)), Some(false));
    }

    #[test]
    fn style_lookup_char_subscript() {
        use hwpforge_core::StyleLookup;
        let mut store = HwpxStyleStore::new();
        store.push_char_shape(HwpxCharShape {
            vertical_position: VerticalPosition::Subscript,
            ..Default::default()
        });
        assert_eq!(store.char_subscript(CharShapeIndex::new(0)), Some(true));
        assert_eq!(store.char_superscript(CharShapeIndex::new(0)), Some(false));
    }

    #[test]
    fn style_lookup_char_font_name() {
        use hwpforge_core::StyleLookup;
        let store = style_lookup_test_store();
        assert_eq!(store.char_font_name(CharShapeIndex::new(0)), Some("함초롬돋움"));
    }

    #[test]
    fn style_lookup_char_font_name_missing_font() {
        use hwpforge_core::StyleLookup;
        let mut store = HwpxStyleStore::new();
        // Char shape referencing font index 5, but no fonts in store
        store.push_char_shape(HwpxCharShape {
            font_ref: HwpxFontRef { hangul: FontIndex::new(5), ..Default::default() },
            ..Default::default()
        });
        assert!(store.char_font_name(CharShapeIndex::new(0)).is_none());
    }

    #[test]
    fn style_lookup_char_font_size() {
        use hwpforge_core::StyleLookup;
        let store = style_lookup_test_store();
        assert_eq!(store.char_font_size(CharShapeIndex::new(0)), Some(HwpUnit::new(1200).unwrap()));
    }

    #[test]
    fn style_lookup_char_text_color() {
        use hwpforge_core::StyleLookup;
        let store = style_lookup_test_store();
        let color = store.char_text_color(CharShapeIndex::new(0)).unwrap();
        assert_eq!(color.red(), 255);
        assert_eq!(color.green(), 0);
        assert_eq!(color.blue(), 0);
    }

    #[test]
    fn style_lookup_para_alignment() {
        use hwpforge_core::StyleLookup;
        let store = style_lookup_test_store();
        assert_eq!(store.para_alignment(ParaShapeIndex::new(0)), Some(Alignment::Center));
    }

    #[test]
    fn style_lookup_para_list_reads_checked_on_checkable_bullets_only() {
        use hwpforge_core::{BulletDef, ParaHead, StyleLookup};
        use hwpforge_foundation::NumberFormatType;

        let mut store = HwpxStyleStore::new();
        store.push_bullet(BulletDef {
            id: 7,
            bullet_char: "☐".into(),
            checked_char: Some("☑".into()),
            use_image: false,
            para_head: ParaHead {
                start: 0,
                level: 1,
                num_format: NumberFormatType::Digit,
                text: String::new(),
                checkable: true,
            },
        });
        store.push_bullet(BulletDef {
            id: 8,
            bullet_char: "•".into(),
            checked_char: None,
            use_image: false,
            para_head: ParaHead {
                start: 0,
                level: 1,
                num_format: NumberFormatType::Digit,
                text: String::new(),
                checkable: false,
            },
        });
        store.push_para_shape(HwpxParaShape {
            heading_type: HeadingType::Bullet,
            heading_id_ref: 1,
            checked: true,
            ..Default::default()
        });
        store.push_para_shape(HwpxParaShape {
            heading_type: HeadingType::Bullet,
            heading_id_ref: 2,
            checked: true,
            ..Default::default()
        });

        assert_eq!(
            store.para_list(ParaShapeIndex::new(0)),
            Some(ParagraphListRef::CheckBullet {
                bullet_id: hwpforge_foundation::BulletIndex::new(0),
                level: 0,
                checked: true,
            })
        );
        assert_eq!(
            store.para_list(ParaShapeIndex::new(1)),
            Some(ParagraphListRef::Bullet {
                bullet_id: hwpforge_foundation::BulletIndex::new(1),
                level: 0,
            })
        );
    }

    #[test]
    fn style_lookup_style_name() {
        use hwpforge_core::StyleLookup;
        use hwpforge_foundation::StyleRef;
        let store = style_lookup_test_store();
        assert_eq!(store.style_name(StyleRef::new(0)), Some("개요 2"));
    }

    #[test]
    fn style_lookup_para_style_name() {
        use hwpforge_core::StyleLookup;

        let mut store = HwpxStyleStore::new();
        store.push_para_shape(HwpxParaShape::default());
        store.push_style(HwpxStyle::new(
            0,
            "PARA",
            "__hwpforge_md_list_continuation_level_0",
            "__hwpforge_md_list_continuation_level_0",
            0,
            0,
            0,
            1042,
            0,
        ));

        assert_eq!(
            store.para_style_name(ParaShapeIndex::new(0)),
            Some("__hwpforge_md_list_continuation_level_0")
        );
    }

    #[test]
    fn style_lookup_style_heading_level() {
        use hwpforge_core::StyleLookup;
        use hwpforge_foundation::StyleRef;
        let store = style_lookup_test_store();
        assert_eq!(store.style_heading_level(StyleRef::new(0)), Some(2));
    }

    #[test]
    fn style_lookup_para_heading_level_reads_outline_para_shape() {
        use hwpforge_core::StyleLookup;
        use hwpforge_foundation::ParaShapeIndex;

        let mut store = style_lookup_test_store();
        store.para_shapes[0].heading_type = HeadingType::Outline;
        store.para_shapes[0].heading_level = 4;

        assert_eq!(store.para_heading_level(ParaShapeIndex::new(0)), Some(5));
    }

    #[test]
    fn style_lookup_style_heading_level_prefers_outline_para_shape() {
        use hwpforge_core::StyleLookup;
        use hwpforge_foundation::StyleRef;

        let mut store = style_lookup_test_store();
        store.styles[0].name = "맞춤 제목".to_string();
        store.para_shapes[0].heading_type = HeadingType::Outline;
        store.para_shapes[0].heading_level = 3;

        assert_eq!(store.style_heading_level(StyleRef::new(0)), Some(4));
    }

    /// A paragraph style's default character shape is found by the style's
    /// document reference, which may sit at another wire position; a
    /// character style, a reference to no character shape and an unknown
    /// reference give none.
    /// 이것을 실패시키는 것: 참조를 위치로 쓰기 · 글자 스타일도 돌려주기 · 없는 글자 모양 돌려주기.
    #[test]
    fn style_char_shape_reads_paragraph_styles_by_reference() {
        use hwpforge_core::StyleLookup;
        use hwpforge_foundation::StyleRef;
        let mut store = HwpxStyleStore::new();
        store.push_char_shape(HwpxCharShape::default());
        store.push_char_shape(HwpxCharShape { bold: true, ..Default::default() });
        // Positions: 0 = PARA (char 1), 1 = CHAR (char 0), 2 = PARA (char 99).
        store.push_style(HwpxStyle::new(0, "PARA", "제목", "Title", 0, 1, 0, 1042, 0));
        store.push_style(HwpxStyle::new(1, "CHAR", "쪽 번호", "Page Number", 0, 0, 0, 1042, 0));
        store.push_style(HwpxStyle::new(2, "PARA", "깨짐", "Broken", 0, 99, 0, 1042, 0));
        // References 0, 1, 2 name positions 1, 0, 2.
        store.style_positions = std::sync::Arc::new(vec![1, 0, 2]);
        store.rebuild_style_references().unwrap();
        assert_eq!(store.style_char_shape(StyleRef::new(1)), Some(CharShapeIndex::new(1)));
        assert_eq!(store.style_char_shape(StyleRef::new(0)), None);
        assert_eq!(store.style_char_shape(StyleRef::new(2)), None);
        assert_eq!(store.style_char_shape(StyleRef::new(9)), None);
    }

    #[test]
    fn style_lookup_out_of_bounds_returns_none() {
        use hwpforge_core::StyleLookup;
        use hwpforge_foundation::StyleRef;
        let store = HwpxStyleStore::new();
        assert!(store.char_bold(CharShapeIndex::new(99)).is_none());
        assert!(store.para_alignment(ParaShapeIndex::new(99)).is_none());
        assert!(store.style_name(StyleRef::new(99)).is_none());
        assert!(store.style_heading_level(StyleRef::new(99)).is_none());
    }

    #[test]
    fn style_lookup_image_data_always_none() {
        use hwpforge_core::StyleLookup;
        let store = style_lookup_test_store();
        assert!(store.image_data("anything.png").is_none());
    }

    #[test]
    fn style_lookup_default_char_shape_not_bold() {
        use hwpforge_core::StyleLookup;
        let mut store = HwpxStyleStore::new();
        store.push_char_shape(HwpxCharShape::default());
        assert_eq!(store.char_bold(CharShapeIndex::new(0)), Some(false));
        assert_eq!(store.char_italic(CharShapeIndex::new(0)), Some(false));
        assert_eq!(store.char_strikeout(CharShapeIndex::new(0)), Some(false));
        assert_eq!(store.char_underline(CharShapeIndex::new(0)), Some(UnderlineType::None));
    }

    #[test]
    fn char_shape_mut_edits_in_place() {
        let mut store = HwpxStyleStore::new();
        store.push_char_shape(HwpxCharShape::default());
        let shape = store.char_shape_mut(CharShapeIndex::new(0)).expect("index 0");
        shape.bold = true;
        shape.height = HwpUnit::from_pt(16.0).expect("16pt");
        let read_back = store.char_shape(CharShapeIndex::new(0)).expect("index 0");
        assert!(read_back.bold);
        assert_eq!(read_back.height, HwpUnit::from_pt(16.0).expect("16pt"));
    }

    #[test]
    fn char_shape_mut_out_of_bounds() {
        let mut store = HwpxStyleStore::new();
        assert!(matches!(
            store.char_shape_mut(CharShapeIndex::new(0)),
            Err(HwpxError::IndexOutOfBounds { kind: "char_shape", index: 0, max: 0 })
        ));
    }

    // ── parse_heading_level_from_name tests ─────────────────────

    #[test]
    fn heading_level_outline_1_to_6() {
        assert_eq!(parse_heading_level_from_name("개요 1"), Some(1));
        assert_eq!(parse_heading_level_from_name("개요 2"), Some(2));
        assert_eq!(parse_heading_level_from_name("개요 3"), Some(3));
        assert_eq!(parse_heading_level_from_name("개요 4"), Some(4));
        assert_eq!(parse_heading_level_from_name("개요 5"), Some(5));
        assert_eq!(parse_heading_level_from_name("개요 6"), Some(6));
    }

    #[test]
    fn heading_level_outline_clamped() {
        // 개요 7+ clamped to 6
        assert_eq!(parse_heading_level_from_name("개요 7"), Some(6));
        assert_eq!(parse_heading_level_from_name("개요 10"), Some(6));
    }

    #[test]
    fn heading_level_title_styles() {
        assert_eq!(parse_heading_level_from_name("+제목"), Some(1));
        assert_eq!(parse_heading_level_from_name("타이들"), Some(1));
        assert_eq!(parse_heading_level_from_name("큰제목"), Some(1));
    }

    #[test]
    fn heading_level_non_heading() {
        assert_eq!(parse_heading_level_from_name("바탕글"), None);
        assert_eq!(parse_heading_level_from_name("본문"), None);
        assert_eq!(parse_heading_level_from_name(""), None);
    }

    #[test]
    fn heading_level_whitespace_trimmed() {
        assert_eq!(parse_heading_level_from_name("  개요 3  "), Some(3));
        assert_eq!(parse_heading_level_from_name("  +제목  "), Some(1));
    }
}

#[cfg(test)]
mod reference_tests {
    use super::*;
    use hwpforge_blueprint::{builtins::builtin_default, registry::StyleRegistry};

    #[test]
    fn registry_identity_survives_all_default_sets() {
        // 이것을 실패시키는 것: registry 참조를 wire 위치로 직접 사용.
        let registry = StyleRegistry::from_template(&builtin_default().unwrap()).unwrap();
        for set in [HancomStyleSet::Classic, HancomStyleSet::Modern, HancomStyleSet::Latest] {
            let store = HwpxStyleStore::from_registry_with(&registry, set).unwrap();
            for (ordinal, (name, entry)) in registry.style_entries().iter().enumerate() {
                let position = store.style_position(entry.style_ref()).unwrap();
                assert_eq!(position, set.count() + ordinal);
                assert_eq!(store.style(position).unwrap().name, *name);
                assert_eq!(store.style_ref_at(position), Some(entry.style_ref()));
            }
            let zero = store.style_ref_at(0).unwrap();
            assert_ne!(zero, StyleRef::new(0));
            assert_eq!(store.effective_style_position(None).unwrap(), 0);
            assert_eq!(store.effective_style_position(Some(zero)).unwrap(), 0);
            assert_ne!(store.effective_style_position(Some(StyleRef::new(0))).unwrap(), 0);
        }
    }

    #[test]
    fn duplicate_names_keep_distinct_entries() {
        // 이것을 실패시키는 것: 이름이 같은 스타일을 하나로 합치기.
        let mut store = HwpxStyleStore::new();
        for p in 0..2 {
            store.push_style(HwpxStyle::new(p, "PARA", "바탕글", "Normal", p, 0, 0, 1042, 0));
        }
        let a = store.style_ref_at(0).unwrap();
        let b = store.style_ref_at(1).unwrap();
        assert_ne!(a, b);
        assert_eq!(store.style(store.style_position(a).unwrap()).unwrap().para_pr_id_ref, 0);
        assert_eq!(store.style(store.style_position(b).unwrap()).unwrap().para_pr_id_ref, 1);
    }

    #[test]
    fn original_zero_lookup_kind_and_name_matrix() {
        use hwpforge_core::{
            classify_paragraph, HeadingSource, ListItemKind, ListSource, ParaKind, Paragraph, Run,
            StyleLookup,
        };
        // 이것을 실패시키는 것: 원본 0 lookup 생략, CHAR에 문단 개요 적용,
        // 이름 목록 fallback 제거 또는 style의 P 목록을 상속.
        for kind in ["PARA", "CHAR"] {
            for heading in
                [HeadingType::None, HeadingType::Outline, HeadingType::Number, HeadingType::Bullet]
            {
                for outline_level in [0, 2, 5, 8] {
                    for (name, named_heading) in [
                        ("plain", None),
                        ("바탕글", None),
                        ("개요 2", Some(2)),
                        ("개요 0", Some(1)),
                        ("개요 7", Some(6)),
                        ("번호", None),
                        ("글머리", None),
                        ("개조", None),
                    ] {
                        let mut store = HwpxStyleStore::new();
                        store.push_para_shape(HwpxParaShape {
                            heading_type: heading,
                            heading_level: outline_level,
                            ..Default::default()
                        });
                        store.push_para_shape(HwpxParaShape::default());
                        store.push_char_shape(HwpxCharShape::default());
                        let expected_heading = if kind == "PARA" && heading == HeadingType::Outline
                        {
                            Some((outline_level as u8 + 1).clamp(1, 6))
                        } else {
                            named_heading
                        };
                        let expected = if let Some(level) = expected_heading {
                            ParaKind::Heading { level, source: HeadingSource::Style }
                        } else if ["번호", "글머리", "개조"].contains(&name) {
                            ParaKind::ListItem {
                                kind: if name == "번호" {
                                    ListItemKind::Number
                                } else {
                                    ListItemKind::Bullet
                                },
                                level: 0,
                                checked: None,
                                source: ListSource::StyleName,
                            }
                        } else {
                            ParaKind::Body
                        };
                        for position in 0..2 {
                            store.push_style(HwpxStyle::new(
                                position, kind, name, "", 0, 0, 0, 1042, 0,
                            ));
                            let reference = store.style_ref_at(position as usize).unwrap();
                            assert_eq!(store.style_name(reference), Some(name));
                            assert_eq!(store.style_heading_level(reference), expected_heading);
                            let paragraph = Paragraph::with_runs(
                                vec![Run::text("항목", CharShapeIndex::new(0))],
                                ParaShapeIndex::new(1),
                            )
                            .with_style(reference);
                            assert_eq!(
                                classify_paragraph(&paragraph, &store),
                                expected,
                                "{kind} {heading:?} {name} {position}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn duplicate_original_names_and_zero_roundtrip() {
        use hwpforge_core::{Document, ImageStore, Paragraph, Run, Section};
        // 이것을 실패시키는 것: decode에서 원본 0을 None으로 바꾸거나 이름으로 병합.
        let mut store = HwpxStyleStore::with_default_fonts("함초롬돋움");
        store.push_char_shape(HwpxCharShape::default());
        let mut paragraphs = Vec::new();
        for position in 0..2 {
            store.push_para_shape(HwpxParaShape::default());
            store.push_style(HwpxStyle::new(
                position,
                "PARA",
                "바탕글",
                "Normal",
                position,
                0,
                0,
                1042,
                0,
            ));
            paragraphs.push(
                Paragraph::with_runs(
                    vec![Run::text("text", CharShapeIndex::new(0))],
                    ParaShapeIndex::new(position as usize),
                )
                .with_style(store.style_ref_at(position as usize).unwrap()),
            );
        }
        let mut document = Document::new();
        document.add_section(Section::with_paragraphs(paragraphs, Default::default()));
        let bytes =
            crate::HwpxEncoder::encode(&document.validate().unwrap(), &store, &ImageStore::new())
                .unwrap();
        let decoded = crate::HwpxDecoder::decode(&bytes).unwrap();
        assert_eq!(decoded.style_store.style_count(), 2);
        for (position, paragraph) in decoded.document.sections()[0].paragraphs.iter().enumerate() {
            assert_eq!(paragraph.style_ref, decoded.style_store.style_ref_at(position));
            assert!(paragraph.style_ref.is_some());
            assert_eq!(
                decoded.style_store.effective_style_position(paragraph.style_ref).unwrap(),
                position
            );
        }
        let encoded = crate::HwpxEncoder::encode(
            &decoded.document.validate().unwrap(),
            &decoded.style_store,
            &decoded.image_store,
        )
        .unwrap();
        let again = crate::HwpxDecoder::decode(&encoded).unwrap();
        assert_eq!(again.document.sections()[0].paragraphs[0].style_ref, Some(StyleRef::new(0)));
    }
    #[test]
    fn cache_projection_keeps_authored_reference_identity() {
        use hwpforge_core::{Document, ImageStore, Paragraph, Run, Section};
        // 이것을 실패시키는 것: 비교용 wire 투영을 반환 문서에 남기기.
        let registry = StyleRegistry::from_template(&builtin_default().unwrap()).unwrap();
        let store = HwpxStyleStore::from_registry(&registry).unwrap();
        let reference = registry.style_entries().first().unwrap().1.style_ref();
        let definition = store.style(store.style_position(reference).unwrap()).unwrap();
        let paragraph = Paragraph::with_runs(
            vec![Run::text("항목", CharShapeIndex::new(definition.char_pr_id_ref as usize))],
            ParaShapeIndex::new(definition.para_pr_id_ref as usize),
        )
        .with_style(reference);
        let mut doc = Document::new();
        doc.add_section(Section::with_paragraphs(vec![paragraph], Default::default()));
        let doc = doc.validate().unwrap();
        let images = ImageStore::new();
        let bytes = crate::HwpxEncoder::encode(&doc, &store, &images).unwrap();
        let base = crate::HwpxDecoder::decode(&bytes).unwrap();
        let (prepared, _, _) =
            crate::layout_edit::prepare(&bytes, &base, &doc, &store, &images, Default::default())
                .unwrap();
        assert_eq!(prepared.sections()[0].paragraphs[0].style_ref, Some(reference));
    }
}

#[cfg(test)]
mod range_registry_tests {
    use super::*;
    use hwpforge_blueprint::style::{CharShape, FontFamilyRange, PartialCharShape};
    use hwpforge_foundation::FontId;

    fn shape() -> CharShape {
        {
            let mut partial = PartialCharShape::default();
            partial.font = Some("Base face".into());
            partial.size = Some(HwpUnit::new(1000).unwrap());
            partial.resolve("body").unwrap()
        }
    }
    fn registry(shapes: Vec<CharShape>) -> StyleRegistry {
        let mut registry = StyleRegistry::with_fonts(Vec::new());
        registry.fonts.push(FontId::new(&shapes[0].font).unwrap());
        registry.char_shapes = shapes;
        registry
    }
    fn ranged(start: u32) -> CharShape {
        let mut s = shape();
        s.font_ranges.push(FontFamilyRange::new(start, start, s.font.clone()).unwrap());
        s
    }
    fn build(r: &StyleRegistry) -> RegistryStoreBuild {
        HwpxStyleStore::from_registry_with_mappings(
            r,
            HancomStyleSet::default(),
            ListHeadPolicy::Template,
        )
        .unwrap()
    }

    // 이것을 실패시키는 것: 범위표를 키에 남기거나 새 글자 모양을 항상 덧붙이기.
    #[test]
    fn range_variants_reuse_the_first_output_identity() {
        let r = registry(vec![ranged(65), ranged(66)]);
        let result = build(&r);
        assert_eq!(result.char_shape_map, vec![CharShapeIndex::new(7); 2]);
        assert_eq!(result.store.char_shape_count(), 8);
    }

    // 이것을 실패시키는 것: 하나 이상 비어 있지 않음 조건을 둘 다 비어 있지 않음으로 바꾸기.
    #[test]
    fn empty_range_shape_reuses_preceding_ranged_identity() {
        let result = build(&registry(vec![ranged(65), shape(), shape()]));
        assert_eq!(result.char_shape_map, vec![CharShapeIndex::new(7); 3]);
        assert_eq!(result.store.char_shape_count(), 8);
    }

    // 이것을 실패시키는 것: 빈 모양을 키 맵에 넣지 않거나 가장 앞선 후보 대신 마지막 후보를 고르기.
    #[test]
    fn ranged_shape_reuses_first_preceding_empty_identity() {
        let result = build(&registry(vec![shape(), shape(), ranged(65), shape()]));
        assert_eq!(
            result.char_shape_map.iter().map(|id| id.get()).collect::<Vec<_>>(),
            [7, 8, 7, 7]
        );
        assert_eq!(result.store.char_shape_count(), 9);
    }

    // 이것을 실패시키는 것: 범위가 없는 할당에서도 원본 키를 직렬화하여 후보표를 만든다.
    #[test]
    fn empty_range_allocator_does_not_build_candidate_keys() {
        let mut store = HwpxStyleStore::new();
        let mut allocator = CharPrAllocator::default();
        for _ in 0..1024 {
            allocator.allocate(&mut store, &shape(), HwpxCharShape::default()).unwrap();
        }
        assert!(allocator.entries.is_empty());
        assert_eq!(store.char_shape_count(), 1024);
    }

    // 이것을 실패시키는 것: 두 범위표가 모두 비어 있을 때도 중복 제거하기.
    #[test]
    fn empty_range_shapes_keep_append_identity() {
        let result = build(&registry(vec![shape(), shape(), shape()]));
        assert_eq!(result.char_shape_map.iter().map(|id| id.get()).collect::<Vec<_>>(), [7, 8, 9]);
    }

    // 이것을 실패시키는 것: 원본 키와 출력에서 크기를 모두 지우거나 서로 다른 칸별 글꼴을 같은 결과로 처리하기.
    #[test]
    fn size_and_output_slots_separate_identities() {
        let first = ranged(65);
        let mut second = first.clone();
        second.size = HwpUnit::new(first.size.as_i32() + 100).unwrap();
        let second_size = second.size;
        let result = build(&registry(vec![first.clone(), second.clone()]));
        second.font_ranges.clear();
        let mixed = build(&registry(vec![first.clone(), second]));
        assert_ne!(mixed.char_shape_map[0], mixed.char_shape_map[1]);
        assert_ne!(result.char_shape_map[0], result.char_shape_map[1]);
        assert_eq!(result.store.char_shape(result.char_shape_map[0]).unwrap().height, first.size);
        assert_eq!(result.store.char_shape(result.char_shape_map[1]).unwrap().height, second_size);
        let mut store = HwpxStyleStore::new();
        let mut allocator = CharPrAllocator { has_ranges: true, ..Default::default() };
        let output = HwpxCharShape::default();
        let a = allocator.allocate(&mut store, &first, output.clone()).unwrap();
        // 이것을 실패시키는 것: 범위표 외 원본 값이 달라도 출력만 같으면 합치기.
        let mut different_source = first.clone();
        different_source.font_ranges.clear();
        different_source.size = second_size;
        let different = allocator.allocate(&mut store, &different_source, output.clone()).unwrap();
        assert_ne!(a, different);
        let mut other = output;
        other.font_ref.symbol = FontIndex::new(1);
        let b = allocator.allocate(&mut store, &first, other).unwrap();
        assert_ne!(a, b);
    }

    // 이것을 실패시키는 것: 매번 새 ID를 주거나 무표 모양을 합치거나 store JSON에서 모양 순서를 바꾸기.
    #[test]
    fn allocation_survives_registry_and_store_round_trips() {
        for (shapes, expected) in [
            (vec![shape(), shape(), shape()], [7, 8, 9]),
            (vec![ranged(65), ranged(66), shape()], [7, 7, 7]),
        ] {
            let r = registry(shapes);
            let original = build(&r);
            assert_eq!(
                original.char_shape_map.iter().map(|id| id.get()).collect::<Vec<_>>(),
                expected
            );
            let restored: StyleRegistry =
                serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
            let rebuilt = build(&restored);
            assert_eq!(original.char_shape_map, rebuilt.char_shape_map);
            let wire = serde_json::to_string(&original.store).unwrap();
            let restored: HwpxStyleStore = serde_json::from_str(&wire).unwrap();
            assert_eq!(
                restored.iter_char_shapes().collect::<Vec<_>>(),
                original.store.iter_char_shapes().collect::<Vec<_>>()
            );
            assert_eq!(serde_json::to_string(&rebuilt.store).unwrap(), wire);
        }
    }

    // 이것을 실패시키는 것: 공개 목록 변경 뒤 정렬·겹침·인접 가족·등록 가족 검사나 오류 경로 확장을 생략하기.
    #[test]
    fn registry_entry_rechecks_mutated_range_lists_and_fonts() {
        let valid = ranged(65);
        for (ranges, reason) in [
            (vec![(66, 68), (65, 65)], "unordered_or_overlapping"),
            (vec![(65, 68), (68, 70)], "unordered_or_overlapping"),
            (vec![(65, 65), (66, 66)], "adjacent_same_family"),
        ] {
            let mut r = registry(vec![valid.clone()]);
            r.char_shapes[0].font_ranges = ranges
                .into_iter()
                .map(|(a, b)| FontFamilyRange::new(a, b, valid.font.clone()).unwrap())
                .collect();
            let error = HwpxStyleStore::from_registry(&r).unwrap_err().to_string();
            assert!(error.contains("char_shapes[0].font_ranges[1]"), "{error}");
            assert!(error.contains(reason), "{error}");
        }
        let mut r = registry(vec![valid]);
        r.fonts.clear();
        let error = HwpxStyleStore::from_registry(&r).unwrap_err().to_string();
        assert!(error.contains("char_shapes[0].font_ranges[0].family"), "{error}");
        assert!(error.contains("unregistered_family"), "{error}");
    }

    // 이것을 실패시키는 것: 오류 메시지 전체에서 범위 경로를 치환하여 가족 이름을 바꾸기.
    #[test]
    fn registry_error_paths_preserve_family_text() {
        let family = "font_ranges[Family";
        let mut selected = shape();
        selected.font = family.into();
        selected.font_ranges = vec![FontFamilyRange::new(0, 2, family.into()).unwrap()];
        let registry = registry(vec![selected.clone()]);
        HwpxStyleStore::from_registry(&registry).unwrap();
        let mut invalid = serde_json::to_value(selected).unwrap();
        invalid["color"] = serde_json::json!(family);
        let message = serde_json::from_value::<CharShape>(invalid).unwrap_err().to_string();
        let error = registry_range_error(0, message).to_string();
        assert!(error.contains(family), "{error}");
        assert!(!error.contains("char_shapes[0].font_ranges[Family"), "{error}");
    }

    // 이것을 실패시키는 것: 범위 전용 가족을 기본 후보로 넣거나 기본·범위 겸용 가족도 제외하기.
    #[test]
    fn default_candidates_ignore_only_range_exclusive_families() {
        for body in [false, true] {
            let template = hwpforge_blueprint::builtins::builtin_default().unwrap();
            let with_body = StyleRegistry::from_template(&template).unwrap();
            let mut r = if body { with_body } else { registry(vec![shape()]) };
            assert_eq!(r.body_style().is_some(), body);
            let baseline = build(&r).store;
            let extra = FontId::new("Range face").unwrap();
            r.fonts.insert(0, extra.clone());
            r.char_shapes[0].font_ranges =
                vec![FontFamilyRange::new(65, 65, extra.as_str().into()).unwrap()];
            let projected = build(&r).store;
            let face = |store: &HwpxStyleStore, index: FontIndex| {
                store.fonts[index.get()].face_name.clone()
            };
            for (before, after) in
                baseline.iter_char_shapes().take(7).zip(projected.iter_char_shapes())
            {
                assert_eq!(
                    face(&baseline, before.font_ref.latin),
                    face(&projected, after.font_ref.latin)
                );
            }
            r.char_shapes[0].font = extra.as_str().into();
            let dual = build(&r).store;
            assert_eq!(face(&dual, dual.char_shapes[1].font_ref.latin), "Range face");
        }
    }
}

#[cfg(test)]
mod language_font_tests {
    use super::*;

    // 이것을 실패시키는 것: 언어 안의 위치 대신 전체 위치나 font.id로 조회한다.
    #[test]
    fn language_font_positions_preserve_interleaving_and_round_trips() {
        let mut store = HwpxStyleStore::new();
        for (language, label, id) in [
            ("LATIN", "Latin first", 81),
            ("HANGUL", "Hangul first", 10),
            ("LATIN", "Latin second", 2),
            ("USER", "User first", 0),
            ("HANGUL", "Hangul second", 10),
        ] {
            store.push_font(HwpxFont::new(id, label, language));
        }
        let wire = serde_json::to_vec(&store).unwrap();
        assert!(!String::from_utf8_lossy(&wire).contains("font_positions"));
        let restored: HwpxStyleStore = serde_json::from_slice(&wire).unwrap();
        for mut value in [store, restored] {
            for language in ["LATIN", "HANGUL", "USER", "SYMBOL"] {
                let expected: Vec<_> = value.iter_fonts().filter(|f| f.lang == language).collect();
                for (index, font) in expected.iter().enumerate() {
                    assert_eq!(value.language_font(language, index), Some(*font));
                }
                assert!(value.language_font(language, expected.len()).is_none());
            }
            value.replace_font("Latin second", "changed");
            assert_eq!(value.language_font("LATIN", 1).unwrap().face_name, "changed");
            value.push_font(HwpxFont::new(0, "last", "LATIN"));
            assert_eq!(value.language_font("LATIN", 2).unwrap().face_name, "last");
        }
    }
}
