//! Style types: character shapes, paragraph shapes, and their partial variants.
//!
//! The **two-type pattern** is central to Blueprint's design:
//!
//! - [`PartialCharShape`] / [`PartialParaShape`] — all fields `Option`,
//!   used for YAML deserialization and inheritance merging.
//! - [`CharShape`] / [`ParaShape`] — all fields required, produced after
//!   inheritance resolution when every field has a concrete value.
//!
//! This mirrors CSS inheritance: a child template can override only the
//! fields it cares about, inheriting the rest from the parent.

use hwpforge_core::{BulletDef, NumberingDef, ParagraphListRef};
use hwpforge_foundation::{
    Alignment, BorderFillIndex, BreakType, CharShadow, CharShapeIndex, Color, EmbossType,
    EmphasisType, EngraveType, HeadingType, HwpUnit, LineSpacingType, OutlineType, ShadowOffset,
    ShadowType, StrikeoutShape, UnderlineShape, UnderlineType, VerticalPosition,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{BlueprintError, BlueprintResult};
use crate::serde_helpers::{
    de_color, de_color_opt, de_dim, de_dim_opt, de_pct_opt, ser_color, ser_color_opt, ser_dim,
    ser_dim_opt, ser_pct_opt,
};

// ---------------------------------------------------------------------------
// Helper types
// ---------------------------------------------------------------------------

/// Vertical spacing (before and after a paragraph).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Spacing {
    /// Space before the paragraph.
    #[serde(
        default,
        serialize_with = "ser_dim_opt",
        deserialize_with = "de_dim_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub before: Option<HwpUnit>,
    /// Space after the paragraph.
    #[serde(
        default,
        serialize_with = "ser_dim_opt",
        deserialize_with = "de_dim_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub after: Option<HwpUnit>,
}

/// Paragraph indentation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Indent {
    /// Left indentation; the continuation start C when `list_marker` is present.
    #[serde(
        default,
        serialize_with = "ser_dim_opt",
        deserialize_with = "de_dim_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub left: Option<HwpUnit>,
    /// Right indentation.
    #[serde(
        default,
        serialize_with = "ser_dim_opt",
        deserialize_with = "de_dim_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub right: Option<HwpUnit>,
    /// First-line indentation (can be negative for hanging indent).
    #[serde(
        default,
        serialize_with = "ser_dim_opt",
        deserialize_with = "de_dim_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub first_line: Option<HwpUnit>,
}

/// Line spacing configuration.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LineSpacing {
    /// Spacing type (percentage, fixed, between-lines).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing_type: Option<LineSpacingType>,
    /// The value: percentage (e.g. 160.0 for 160%) or fixed HwpUnit.
    #[serde(
        default,
        serialize_with = "ser_pct_opt",
        deserialize_with = "de_pct_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub value: Option<f64>,
}

// ---------------------------------------------------------------------------
// Partial types (for YAML and inheritance merging)
// ---------------------------------------------------------------------------

/// Character shape with all optional fields (for YAML parsing and inheritance).
///
/// After inheritance resolution, this is converted to [`CharShape`] where
/// required fields are present; absent font overrides inherit the base font.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub struct PartialCharShape {
    /// Font name (e.g. "한컴바탕", "Arial").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// Latin font override. Falls back to `font` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_latin: Option<String>,
    /// East Asian font override. Falls back to `font` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_east_asian: Option<String>,
    /// Font size.
    #[serde(
        default,
        serialize_with = "ser_dim_opt",
        deserialize_with = "de_dim_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub size: Option<HwpUnit>,
    /// Bold weight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    /// Italic style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    /// Text color in `#RRGGBB`.
    #[serde(
        default,
        serialize_with = "ser_color_opt",
        deserialize_with = "de_color_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub color: Option<Color>,

    /// Underline type (None/Bottom/Center/Top).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underline_type: Option<UnderlineType>,
    /// Underline line shape (Solid/Dash/Dot/Wave/etc.). Defaults to Solid
    /// when omitted during resolution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underline_shape: Option<UnderlineShape>,
    /// Underline color (inherits text color if None).
    #[serde(
        default,
        serialize_with = "ser_color_opt",
        deserialize_with = "de_color_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub underline_color: Option<Color>,
    /// Strikeout line shape (None/Continuous/Dash/Dot/etc.).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strikeout_shape: Option<StrikeoutShape>,
    /// Strikeout color (inherits text color if None).
    #[serde(
        default,
        serialize_with = "ser_color_opt",
        deserialize_with = "de_color_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub strikeout_color: Option<Color>,
    /// Text outline (1pt border around glyphs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<OutlineType>,
    /// Character shadow; each part (kind, color, offsets) inherits on its
    /// own. YAML accepts a kind string (`shadow: drop`) or a map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<PartialCharShadow>,
    /// Emboss effect (raised).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emboss: Option<EmbossType>,
    /// Engrave effect (sunken).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engrave: Option<EngraveType>,
    /// Vertical position (Normal/Superscript/Subscript).
    /// Replaces bool superscript/subscript (backward compat: both supported).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical_position: Option<VerticalPosition>,
    /// Background shade color (character-level highlight).
    #[serde(
        default,
        serialize_with = "ser_color_opt",
        deserialize_with = "de_color_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub shade_color: Option<Color>,
    /// Emphasis mark type (symMark: NONE, DOT_ABOVE, etc.).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emphasis: Option<EmphasisType>,
    /// Character width ratio (percent, uniform across all 7 lang groups).
    /// Default: 100. Range: 50-200.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio: Option<i32>,
    /// Inter-character spacing (percent, uniform).
    /// Default: 0. Negative = tighter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing: Option<i32>,
    /// Relative font size (percent, uniform).
    /// Default: 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rel_sz: Option<i32>,
    /// Vertical position offset (percent, uniform).
    /// Default: 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<i32>,
    /// Enable kerning (pair adjustment). Default: false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_kerning: Option<bool>,
    /// Use font-defined inter-character spacing. Default: false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_font_space: Option<bool>,
    /// Border/fill reference for character-level border.
    ///
    /// References a `borderFill` entry by raw ID. `None` = use the default
    /// `borderFillIDRef=2` (한글 default char background, no visible border).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub char_border_fill_id: Option<u32>,
}

/// Paragraph list semantics with unresolved definition ids.
///
/// Blueprint templates reference numbering/bullet definitions by their
/// declared ids. During registry construction those ids are resolved into the
/// branded shared IR indices stored by [`ParagraphListRef`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PartialParagraphListRef {
    /// Outline heading semantics.
    Outline {
        /// Zero-based outline level (`0..=9`).
        level: u8,
    },
    /// Numbered list semantics.
    Number {
        /// Declared numbering definition id from the template.
        numbering_id: u32,
        /// Zero-based paragraph list level (`0..=9`).
        level: u8,
    },
    /// Bullet list semantics.
    Bullet {
        /// Declared bullet definition id from the template.
        bullet_id: u32,
        /// Zero-based paragraph list level (`0..=9`).
        level: u8,
    },
    /// Checkable bullet list semantics.
    CheckBullet {
        /// Declared bullet definition id from the template.
        bullet_id: u32,
        /// Zero-based paragraph list level (`0..=9`).
        level: u8,
        /// Whether the checkbox is currently checked.
        checked: bool,
    },
}

impl PartialParagraphListRef {
    fn resolve(
        self,
        style_name: &str,
        numberings: &[NumberingDef],
        bullets: &[BulletDef],
    ) -> BlueprintResult<ParagraphListRef> {
        let level = match self {
            Self::Outline { level }
            | Self::Number { level, .. }
            | Self::Bullet { level, .. }
            | Self::CheckBullet { level, .. } => level,
        };
        if level > ParagraphListRef::MAX_LEVEL {
            return Err(BlueprintError::InvalidListLevel {
                style_name: style_name.to_string(),
                level,
                max: ParagraphListRef::MAX_LEVEL,
            });
        }

        match self {
            Self::Outline { level } => Ok(ParagraphListRef::Outline { level }),
            Self::Number { numbering_id, level } => {
                let numbering_index = numberings
                    .iter()
                    .position(|numbering| numbering.id == numbering_id)
                    .ok_or_else(|| BlueprintError::InvalidListReference {
                        style_name: style_name.to_string(),
                        kind: "numbering".to_string(),
                        id: numbering_id,
                    })?;
                Ok(ParagraphListRef::Number {
                    numbering_id: hwpforge_foundation::NumberingIndex::new(numbering_index),
                    level,
                })
            }
            Self::Bullet { bullet_id, level } => {
                let bullet_index = bullets
                    .iter()
                    .position(|bullet| bullet.id == bullet_id)
                    .ok_or_else(|| BlueprintError::InvalidListReference {
                        style_name: style_name.to_string(),
                        kind: "bullet".to_string(),
                        id: bullet_id,
                    })?;
                let bullet = &bullets[bullet_index];
                if bullet.is_checkable() {
                    return Err(BlueprintError::InvalidPlainBulletDefinition {
                        style_name: style_name.to_string(),
                        bullet_id,
                    });
                }
                Ok(ParagraphListRef::Bullet {
                    bullet_id: hwpforge_foundation::BulletIndex::new(bullet_index),
                    level,
                })
            }
            Self::CheckBullet { bullet_id, level, checked } => {
                let bullet_index = bullets
                    .iter()
                    .position(|bullet| bullet.id == bullet_id)
                    .ok_or_else(|| BlueprintError::InvalidListReference {
                        style_name: style_name.to_string(),
                        kind: "bullet".to_string(),
                        id: bullet_id,
                    })?;
                let bullet = &bullets[bullet_index];
                if !bullet.is_checkable() {
                    return Err(BlueprintError::InvalidCheckableBulletDefinition {
                        style_name: style_name.to_string(),
                        bullet_id,
                    });
                }
                Ok(ParagraphListRef::CheckBullet {
                    bullet_id: hwpforge_foundation::BulletIndex::new(bullet_index),
                    level,
                    checked,
                })
            }
        }
    }
}

impl PartialCharShape {
    /// Merges `other` into `self` (child overrides parent).
    /// Fields in `other` with `Some` value override `self`.
    pub fn merge(&mut self, other: &PartialCharShape) {
        if other.font.is_some() {
            self.font.clone_from(&other.font);
        }
        if other.font_latin.is_some() {
            self.font_latin.clone_from(&other.font_latin);
        }
        if other.font_east_asian.is_some() {
            self.font_east_asian.clone_from(&other.font_east_asian);
        }
        if other.size.is_some() {
            self.size = other.size;
        }
        if other.bold.is_some() {
            self.bold = other.bold;
        }
        if other.italic.is_some() {
            self.italic = other.italic;
        }
        if other.color.is_some() {
            self.color = other.color;
        }
        if other.underline_type.is_some() {
            self.underline_type = other.underline_type;
        }
        if other.underline_shape.is_some() {
            self.underline_shape = other.underline_shape;
        }
        if other.underline_color.is_some() {
            self.underline_color = other.underline_color;
        }
        if other.strikeout_shape.is_some() {
            self.strikeout_shape = other.strikeout_shape;
        }
        if other.strikeout_color.is_some() {
            self.strikeout_color = other.strikeout_color;
        }
        if other.outline.is_some() {
            self.outline = other.outline;
        }
        if let Some(child) = &other.shadow {
            self.shadow.get_or_insert_with(PartialCharShadow::default).merge(child);
        }
        if other.emboss.is_some() {
            self.emboss = other.emboss;
        }
        if other.engrave.is_some() {
            self.engrave = other.engrave;
        }
        if other.vertical_position.is_some() {
            self.vertical_position = other.vertical_position;
        }
        if other.shade_color.is_some() {
            self.shade_color = other.shade_color;
        }
        if other.emphasis.is_some() {
            self.emphasis = other.emphasis;
        }
        if other.ratio.is_some() {
            self.ratio = other.ratio;
        }
        if other.spacing.is_some() {
            self.spacing = other.spacing;
        }
        if other.rel_sz.is_some() {
            self.rel_sz = other.rel_sz;
        }
        if other.offset.is_some() {
            self.offset = other.offset;
        }
        if other.use_kerning.is_some() {
            self.use_kerning = other.use_kerning;
        }
        if other.use_font_space.is_some() {
            self.use_font_space = other.use_font_space;
        }
        if other.char_border_fill_id.is_some() {
            self.char_border_fill_id = other.char_border_fill_id;
        }
    }

    /// Attempts to resolve this partial into a fully-specified [`CharShape`].
    ///
    /// Returns an error naming the first missing required field.
    pub fn resolve(&self, style_name: &str) -> BlueprintResult<CharShape> {
        Ok(CharShape {
            font: self.font.clone().ok_or_else(|| BlueprintError::StyleResolution {
                style_name: style_name.to_string(),
                field: "font".to_string(),
            })?,
            font_latin: self.font_latin.clone(),
            font_east_asian: self.font_east_asian.clone(),
            font_ranges: Vec::new(),
            size: self.size.ok_or_else(|| BlueprintError::StyleResolution {
                style_name: style_name.to_string(),
                field: "size".to_string(),
            })?,
            bold: self.bold.unwrap_or(false),
            italic: self.italic.unwrap_or(false),
            color: self.color.unwrap_or(Color::BLACK),
            underline_type: self.underline_type.unwrap_or(UnderlineType::None),
            underline_shape: self.underline_shape.unwrap_or(UnderlineShape::Solid),
            underline_color: self.underline_color,
            strikeout_shape: self.strikeout_shape.unwrap_or(StrikeoutShape::None),
            strikeout_color: self.strikeout_color,
            outline: self.outline.unwrap_or(OutlineType::None),
            shadow: self.shadow.unwrap_or_default().resolve(style_name)?,
            emboss: self.emboss.unwrap_or(EmbossType::None),
            engrave: self.engrave.unwrap_or(EngraveType::None),
            vertical_position: self.vertical_position.unwrap_or(VerticalPosition::Normal),
            shade_color: self.shade_color,
            emphasis: self.emphasis.unwrap_or(EmphasisType::None),
            ratio: self.ratio.unwrap_or(100),
            spacing: self.spacing.unwrap_or(0),
            rel_sz: self.rel_sz.unwrap_or(100),
            offset: self.offset.unwrap_or(0),
            use_kerning: self.use_kerning.unwrap_or(false),
            use_font_space: self.use_font_space.unwrap_or(false),
            char_border_fill_id: self.char_border_fill_id,
        })
    }
}

/// A character shadow with every part optional, for YAML and inheritance.
///
/// Each part inherits on its own: a child that only sets `color` keeps the
/// parent's kind and offsets. `color` has three states — `None` inherits,
/// `Some(None)` is an explicit `none` (no color), `Some(Some(c))` overrides.
///
/// YAML: a kind string (`shadow: drop`, which sets only the kind) or a map
/// `{kind, color: "#RRGGBB" | none, offset_x, offset_y}`. A null color,
/// unknown keys and offsets outside −100..=100 are errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct PartialCharShadow {
    /// Shadow kind.
    pub kind: Option<ShadowType>,
    /// `None` = inherit, `Some(None)` = no color, `Some(Some(c))` = `c`.
    pub color: Option<Option<Color>>,
    /// Horizontal offset in percent.
    pub offset_x: Option<ShadowOffset>,
    /// Vertical offset in percent.
    pub offset_y: Option<ShadowOffset>,
}

impl PartialCharShadow {
    /// Overrides each part that `other` sets.
    pub fn merge(&mut self, other: &PartialCharShadow) {
        if other.kind.is_some() {
            self.kind = other.kind;
        }
        if other.color.is_some() {
            self.color = other.color;
        }
        if other.offset_x.is_some() {
            self.offset_x = other.offset_x;
        }
        if other.offset_y.is_some() {
            self.offset_y = other.offset_y;
        }
    }

    /// Fills unset parts from [`CharShadow::DEFAULT`].
    ///
    /// # Errors
    ///
    /// [`BlueprintError::StyleResolution`] (`field: "shadow.color"`) when the
    /// color has a non-zero upper byte.
    pub fn resolve(&self, style_name: &str) -> BlueprintResult<CharShadow> {
        let base = CharShadow::DEFAULT;
        let color = self.color.unwrap_or(base.color());
        Ok(base
            .with_kind(self.kind.unwrap_or(base.kind()))
            .with_color(color)
            .map_err(|_| BlueprintError::StyleResolution {
                style_name: style_name.to_string(),
                field: "shadow.color".to_string(),
            })?
            .with_offset(
                self.offset_x.unwrap_or(base.offset_x()),
                self.offset_y.unwrap_or(base.offset_y()),
            ))
    }
}

impl Serialize for PartialCharShadow {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{Error, SerializeMap};
        if let (Some(kind), None, None, None) =
            (self.kind, self.color, self.offset_x, self.offset_y)
        {
            return serializer.serialize_str(&kind.to_string());
        }
        let mut map = serializer.serialize_map(None)?;
        if let Some(kind) = self.kind {
            map.serialize_entry("kind", &kind.to_string())?;
        }
        match self.color {
            None => {}
            Some(None) => map.serialize_entry("color", "none")?,
            Some(Some(c)) if c.to_raw() >> 24 != 0 => {
                return Err(S::Error::custom(format!(
                    "shadow color 0x{:08X} has a non-zero upper byte",
                    c.to_raw()
                )))
            }
            Some(Some(c)) => map.serialize_entry("color", &c.to_hex_rgb())?,
        }
        if let Some(x) = self.offset_x {
            map.serialize_entry("offset_x", &x)?;
        }
        if let Some(y) = self.offset_y {
            map.serialize_entry("offset_y", &y)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for PartialCharShadow {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{self, MapAccess, Visitor};
        fn kind<E: de::Error>(s: &str) -> Result<ShadowType, E> {
            s.parse::<ShadowType>().map_err(E::custom)
        }
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = PartialCharShadow;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a shadow kind string or a map {kind, color, offset_x, offset_y}")
            }

            fn visit_str<E: de::Error>(self, s: &str) -> Result<PartialCharShadow, E> {
                Ok(PartialCharShadow { kind: Some(kind(s)?), ..PartialCharShadow::default() })
            }

            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<PartialCharShadow, A::Error> {
                let mut out = PartialCharShadow::default();
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "kind" => out.kind = Some(kind(&map.next_value::<String>()?)?),
                        "color" => {
                            let s = map.next_value::<String>()?;
                            out.color = Some(if s.eq_ignore_ascii_case("none") {
                                None
                            } else {
                                Some(Color::from_hex_rgb(&s).map_err(de::Error::custom)?)
                            });
                        }
                        "offset_x" => out.offset_x = Some(map.next_value()?),
                        "offset_y" => out.offset_y = Some(map.next_value()?),
                        other => {
                            return Err(de::Error::unknown_field(
                                other,
                                &["kind", "color", "offset_x", "offset_y"],
                            ))
                        }
                    }
                }
                Ok(out)
            }
        }
        deserializer.deserialize_any(V)
    }
}

impl JsonSchema for PartialCharShadow {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "PartialCharShadow".into()
    }

    /// Same shape as [`CharShadow`]: a kind string or a map whose parts are
    /// all optional.
    fn json_schema(gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
        <CharShadow as JsonSchema>::json_schema(gen)
    }
}

/// Alignment of a marker about the paragraph's list anchor, in left-to-right coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ListMarkerAlign {
    /// Align the marker's left edge to the anchor.
    Left,
    /// Center the marker on the anchor.
    Center,
    /// Align the marker's right edge to the anchor.
    Right,
}

/// First-line text position relative to a list anchor or the marker's measured end.
/// Distances are integer HwpUnit (100 per point), in `0..=100_000_000`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ListTextStart {
    /// Fixed distance from the alignment anchor; zero is an explicit zero slot.
    FromAnchor(
        #[serde(deserialize_with = "de_marker_distance")]
        #[schemars(range(min = 0, max = 100_000_000))]
        HwpUnit,
    ),
    /// Distance after the marker's measured end, which requires its actual width
    /// for the first-line position. Continuation lines retain `indent_left` independently.
    /// Encoders without measured marker widths may report an alignment approximation.
    AfterMarker(
        #[serde(deserialize_with = "de_marker_distance")]
        #[schemars(range(min = 0, max = 100_000_000))]
        HwpUnit,
    ),
}
fn de_marker_distance<'de, D: serde::Deserializer<'de>>(d: D) -> Result<HwpUnit, D::Error> {
    let value = HwpUnit::deserialize(d)?;
    validate_marker_distance(value).map_err(serde::de::Error::custom)?;
    Ok(value)
}
fn validate_marker_distance(value: HwpUnit) -> BlueprintResult<()> {
    if value.as_i32().is_negative() || value.as_i32() > 100_000_000 {
        return Err(hwpforge_foundation::FoundationError::InvalidField {
            field: "list_marker.text_start".into(),
            reason: "distance must be in 0..=100000000 HwpUnit".into(),
        }
        .into());
    }
    Ok(())
}

/// Explicit list-marker formatting. `indent_left` is the continuation start C;
/// signed `indent_first_line` is F, and their sum C + F is the marker anchor A.
/// A partial child replaces this object atomically.
///
/// No layout (`None` on a paragraph) retains existing template or source formatting;
/// either zero-distance variant is an explicit request. Shared output heads can
/// conflict across paragraphs when an output format shares marker definitions;
/// an encoder may choose the effective formatting of the first use in document
/// visitation order and report semantic loss. Each original anchor is preserved
/// with that representative's relative margin movement, rather than copied absolutely.
/// Fixed slots do not automatically grow for overflowing numbers. Marker-only
/// fonts and sizes do not enlarge the body's line height.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub struct ListMarkerLayout {
    /// Marker alignment about the anchor, rather than the ink's left edge.
    pub align: ListMarkerAlign,
    /// First-line text distance in HwpUnit; continuation starts at `indent_left`.
    pub text_start: ListTextStart,
    /// Optional marker character shape in the owning registry's reference space.
    /// `None` retains an explicit source head reference or its inherited character context.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub char_shape: Option<CharShapeIndex>,
}
impl ListMarkerLayout {
    /// Creates a layout with no marker character override.
    ///
    /// # Errors
    /// Rejects distances outside `0..=100_000_000` HwpUnit. Output may still fail
    /// if anchor movement or a centered slot's doubled distance exceeds HwpUnit's
    /// range. Public fields are revalidated at resolution and output boundaries.
    pub fn new(align: ListMarkerAlign, text_start: ListTextStart) -> BlueprintResult<Self> {
        let (ListTextStart::FromAnchor(distance) | ListTextStart::AfterMarker(distance)) =
            text_start;
        validate_marker_distance(distance)?;
        Ok(Self { align, text_start, char_shape: None })
    }
}

/// Automatic spacing between East Asian text and Latin letters or digits.
///
/// Both values are resolved settings and inherit as one unit; this controls
/// whether spacing applies, not its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub struct EastAsianAutoSpacing {
    /// Whether to apply automatic spacing between East Asian text and Latin letters.
    pub latin: bool,
    /// Whether to apply automatic spacing between East Asian text and digits.
    pub digit: bool,
}

impl EastAsianAutoSpacing {
    /// Creates explicit automatic spacing settings for Latin letters and digits.
    ///
    /// # Examples
    ///
    /// ```
    /// use hwpforge_blueprint::EastAsianAutoSpacing;
    ///
    /// let spacing = EastAsianAutoSpacing::new(false, true);
    /// assert!(!spacing.latin);
    /// assert!(spacing.digit);
    /// ```
    pub const fn new(latin: bool, digit: bool) -> Self {
        Self { latin, digit }
    }
}

/// Paragraph shape with all optional fields (for YAML parsing and inheritance).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub struct PartialParaShape {
    /// Text alignment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alignment: Option<Alignment>,
    /// Line spacing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_spacing: Option<LineSpacing>,
    /// Vertical spacing (before/after paragraph).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing: Option<Spacing>,
    /// Indentation. With explicit marker formatting, left is the continuation
    /// start and signed first-line indentation adds to it to locate the anchor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indent: Option<Indent>,

    // Advanced paragraph controls
    /// Page/column break before paragraph.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub break_type: Option<BreakType>,
    /// Keep paragraph with next (prevent page break between).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_with_next: Option<bool>,
    /// Keep lines together (prevent page break within paragraph).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_lines_together: Option<bool>,
    /// Widow/orphan control (minimum 2 lines).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widow_orphan: Option<bool>,
    /// Border/fill reference (for paragraph borders and backgrounds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_fill_id: Option<BorderFillIndex>,
    /// Tab definition reference (`0` = default/no explicit custom stops).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_def_id: Option<u32>,
    /// Optional marker formatting; None preserves existing list behavior.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_marker: Option<ListMarkerLayout>,
    /// Shared paragraph list semantics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<PartialParagraphListRef>,
    /// Heading type for outline/numbering styles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading_type: Option<HeadingType>,
    /// Automatic spacing between East Asian text and Latin letters or digits.
    ///
    /// A child's Some replaces both parent values together. None inherits the
    /// parent setting; if still absent after resolution, output uses source
    /// preservation or layout-profile defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub east_asian_auto_spacing: Option<EastAsianAutoSpacing>,
}

impl Spacing {
    /// Merges `other` into `self` (child fields override parent fields).
    pub fn merge(&mut self, other: &Spacing) {
        if other.before.is_some() {
            self.before = other.before;
        }
        if other.after.is_some() {
            self.after = other.after;
        }
    }
}

impl Indent {
    /// Merges `other` into `self` (child fields override parent fields).
    pub fn merge(&mut self, other: &Indent) {
        if other.left.is_some() {
            self.left = other.left;
        }
        if other.right.is_some() {
            self.right = other.right;
        }
        if other.first_line.is_some() {
            self.first_line = other.first_line;
        }
    }
}

impl LineSpacing {
    /// Merges `other` into `self` (child fields override parent fields).
    pub fn merge(&mut self, other: &LineSpacing) {
        if other.spacing_type.is_some() {
            self.spacing_type = other.spacing_type;
        }
        if other.value.is_some() {
            self.value = other.value;
        }
    }
}

impl PartialParaShape {
    /// Merges `other` into `self` (child overrides parent, field-level deep merge).
    ///
    /// Nested structs (line_spacing, spacing, indent) are merged at the field
    /// level, not replaced wholesale. This means a child can override
    /// `spacing.after` while inheriting `spacing.before` from the parent.
    pub fn merge(&mut self, other: &PartialParaShape) {
        if other.alignment.is_some() {
            self.alignment = other.alignment;
        }
        // Deep merge: merge nested struct fields individually
        match (&mut self.line_spacing, &other.line_spacing) {
            (Some(base), Some(child)) => base.merge(child),
            (None, Some(child)) => self.line_spacing = Some(*child),
            _ => {}
        }
        match (&mut self.spacing, &other.spacing) {
            (Some(base), Some(child)) => base.merge(child),
            (None, Some(child)) => self.spacing = Some(*child),
            _ => {}
        }
        match (&mut self.indent, &other.indent) {
            (Some(base), Some(child)) => base.merge(child),
            (None, Some(child)) => self.indent = Some(*child),
            _ => {}
        }
        if other.break_type.is_some() {
            self.break_type = other.break_type;
        }
        if other.keep_with_next.is_some() {
            self.keep_with_next = other.keep_with_next;
        }
        if other.keep_lines_together.is_some() {
            self.keep_lines_together = other.keep_lines_together;
        }
        if other.widow_orphan.is_some() {
            self.widow_orphan = other.widow_orphan;
        }
        if other.border_fill_id.is_some() {
            self.border_fill_id = other.border_fill_id;
        }
        if other.tab_def_id.is_some() {
            self.tab_def_id = other.tab_def_id;
        }
        if other.list.is_some() {
            self.list = other.list;
        }
        if other.list_marker.is_some() {
            self.list_marker = other.list_marker;
        }
        if other.east_asian_auto_spacing.is_some() {
            self.east_asian_auto_spacing = other.east_asian_auto_spacing;
        }
        if other.heading_type.is_some() {
            self.heading_type = other.heading_type;
        }
    }

    /// Resolves into a fully-specified [`ParaShape`] with defaults.
    pub fn resolve(
        &self,
        style_name: &str,
        numberings: &[NumberingDef],
        bullets: &[BulletDef],
    ) -> BlueprintResult<ParaShape> {
        let list = self.resolve_list(style_name, numberings, bullets)?;
        let first_line = self.indent.and_then(|i| i.first_line).unwrap_or(HwpUnit::ZERO);
        let left = self.indent.and_then(|i| i.left).unwrap_or(HwpUnit::ZERO);
        validate_list_marker(self.list_marker, list, left, first_line, numberings, bullets)?;
        Ok(ParaShape {
            alignment: self.alignment.unwrap_or(Alignment::Left),
            line_spacing_type: self
                .line_spacing
                .and_then(|ls| ls.spacing_type)
                .unwrap_or(LineSpacingType::Percentage),
            line_spacing_value: self.line_spacing.and_then(|ls| ls.value).unwrap_or(160.0),
            space_before: self.spacing.and_then(|s| s.before).unwrap_or(HwpUnit::ZERO),
            space_after: self.spacing.and_then(|s| s.after).unwrap_or(HwpUnit::ZERO),
            indent_left: left,
            indent_right: self.indent.and_then(|i| i.right).unwrap_or(HwpUnit::ZERO),
            indent_first_line: first_line,
            break_type: self.break_type.unwrap_or(BreakType::None),
            keep_with_next: self.keep_with_next.unwrap_or(false),
            keep_lines_together: self.keep_lines_together.unwrap_or(false),
            widow_orphan: self.widow_orphan.unwrap_or(true), // Enabled by default in HWPX
            border_fill_id: self.border_fill_id,
            tab_def_id: self.tab_def_id.unwrap_or(0),
            list,
            list_marker: self.list_marker,
            east_asian_auto_spacing: self.east_asian_auto_spacing,
        })
    }

    fn resolve_list(
        &self,
        style_name: &str,
        numberings: &[NumberingDef],
        bullets: &[BulletDef],
    ) -> BlueprintResult<Option<ParagraphListRef>> {
        if let Some(list) = self.list {
            if matches!(
                self.heading_type,
                Some(HeadingType::Outline | HeadingType::Number | HeadingType::Bullet)
            ) {
                return Err(BlueprintError::ConflictingListSpecification {
                    style_name: style_name.to_string(),
                });
            }
            return list.resolve(style_name, numberings, bullets).map(Some);
        }

        match self.heading_type.unwrap_or(HeadingType::None) {
            HeadingType::None => Ok(None),
            HeadingType::Outline => Ok(Some(ParagraphListRef::Outline { level: 0 })),
            heading_type => Err(BlueprintError::UnsupportedLegacyHeadingType {
                style_name: style_name.to_string(),
                heading_type,
            }),
        }
    }
}

/// A composite style entry (char + para shape) with optional fields for YAML.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub struct PartialStyle {
    /// Parent style whose character and paragraph shapes are inherited.
    /// Explicit child fields override the parent; identity and text roles are not inherited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub based_on: Option<String>,
    /// Character formatting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub char_shape: Option<PartialCharShape>,
    /// Paragraph formatting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub para_shape: Option<PartialParaShape>,
}

impl PartialStyle {
    /// Merges declarations, retaining the parent link unless `other` supplies one.
    /// Omission and `null` do not clear an existing parent link.
    pub fn merge(&mut self, other: &PartialStyle) {
        if other.based_on.is_some() {
            self.based_on.clone_from(&other.based_on);
        }
        match (&mut self.char_shape, &other.char_shape) {
            (Some(base), Some(child)) => base.merge(child),
            (None, Some(child)) => self.char_shape = Some(child.clone()),
            _ => {}
        }
        match (&mut self.para_shape, &other.para_shape) {
            (Some(base), Some(child)) => base.merge(child),
            (None, Some(child)) => self.para_shape = Some(child.clone()),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Resolved (full) types
// ---------------------------------------------------------------------------

/// A requested font family for an inclusive range of Unicode scalar values.
///
/// Runtime validation checks start <= end and rejects intervals crossing the surrogate
/// block. Character shapes require order, no overlap and no adjacent same-family ranges;
/// the containing registry must register every requested family.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
#[serde(try_from = "FontFamilyRangeWire")]
pub struct FontFamilyRange {
    #[schemars(range(min = 0, max = 0x10ffff), extend("not" = {"minimum": 0xd800, "maximum": 0xdfff}))]
    start: u32,
    #[schemars(range(min = 0, max = 0x10ffff), extend("not" = {"minimum": 0xd800, "maximum": 0xdfff}))]
    end: u32,
    #[schemars(length(min = 1))]
    family: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(rename = "FontFamilyRange")]
struct FontFamilyRangeWire {
    #[schemars(range(min = 0, max = 0x10ffff), extend("not" = {"minimum": 0xd800, "maximum": 0xdfff}))]
    start: u32,
    #[schemars(range(min = 0, max = 0x10ffff), extend("not" = {"minimum": 0xd800, "maximum": 0xdfff}))]
    end: u32,
    #[schemars(length(min = 1))]
    family: String,
}

impl FontFamilyRange {
    /// Creates an inclusive scalar range with an exact, nonempty font family name.
    ///
    /// # Errors
    /// Returns an invalid-field error for reversed ranges, non-scalar intervals or
    /// names rejected by [`hwpforge_foundation::FontId`].
    pub fn new(start: u32, end: u32, family: String) -> BlueprintResult<Self> {
        if start > end || end > 0x10ffff || (start <= 0xdfff && end >= 0xd800) {
            return Err(range_error("start/end", "invalid_scalar_range"));
        }
        hwpforge_foundation::FontId::new(family.clone())
            .map_err(|_| range_error("family", "empty_family"))?;
        Ok(Self { start, end, family })
    }

    /// Returns the first scalar value, inclusive.
    pub fn start(&self) -> u32 {
        self.start
    }
    /// Returns the last scalar value, inclusive.
    pub fn end(&self) -> u32 {
        self.end
    }
    /// Returns the exact requested family name.
    pub fn family(&self) -> &str {
        &self.family
    }
}

impl TryFrom<FontFamilyRangeWire> for FontFamilyRange {
    type Error = BlueprintError;
    fn try_from(wire: FontFamilyRangeWire) -> BlueprintResult<Self> {
        Self::new(wire.start, wire.end, wire.family)
    }
}

fn range_error(field: &str, reason: &str) -> BlueprintError {
    hwpforge_foundation::FoundationError::InvalidField {
        field: field.into(),
        reason: reason.into(),
    }
    .into()
}

pub(crate) fn validate_font_ranges(ranges: &[FontFamilyRange]) -> BlueprintResult<()> {
    for (i, pair) in ranges.windows(2).enumerate() {
        let (previous, next) = (&pair[0], &pair[1]);
        if previous.end >= next.start {
            return Err(range_error(
                &format!("font_ranges[{}].start", i + 1),
                "unordered_or_overlapping",
            ));
        }
        if previous.end + 1 == next.start && previous.family == next.family {
            return Err(range_error(
                &format!("font_ranges[{}].family", i + 1),
                "adjacent_same_family",
            ));
        }
    }
    Ok(())
}

fn de_font_ranges<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Vec<FontFamilyRange>, D::Error> {
    let wires = Vec::<FontFamilyRangeWire>::deserialize(d)?;
    let ranges = wires
        .into_iter()
        .enumerate()
        .map(|(i, wire)| {
            FontFamilyRange::try_from(wire).map_err(|error| match error {
                BlueprintError::Foundation(
                    hwpforge_foundation::FoundationError::InvalidField { field, reason },
                ) => serde::de::Error::custom(range_error(
                    &format!("font_ranges[{i}].{field}"),
                    &reason,
                )),
                other => serde::de::Error::custom(other),
            })
        })
        .collect::<Result<Vec<_>, D::Error>>()?;
    validate_font_ranges(&ranges).map_err(serde::de::Error::custom)?;
    Ok(ranges)
}

/// A fully-resolved character shape with optional language-specific font overrides.
///
/// Construct via [`PartialCharShape::resolve`] (the canonical path) rather than
/// a struct literal — this type is `#[non_exhaustive]` so new fields can be
/// added without a breaking change for downstream crates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub struct CharShape {
    /// Font name.
    pub font: String,
    /// Latin font override. Falls back to `font` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_latin: Option<String>,
    /// East Asian font override. Falls back to `font` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_east_asian: Option<String>,
    /// Requested families for inclusive scalar ranges, overriding the three fallback families.
    /// Runtime checks enforce order, no overlap, no adjacent equal families and registry references.
    /// An empty table or a scalar outside the table uses the existing family selection.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "de_font_ranges")]
    pub font_ranges: Vec<FontFamilyRange>,
    /// Font size.
    #[serde(serialize_with = "ser_dim", deserialize_with = "de_dim")]
    pub size: HwpUnit,
    /// Bold.
    pub bold: bool,
    /// Italic.
    pub italic: bool,
    /// Text color.
    #[serde(serialize_with = "ser_color", deserialize_with = "de_color")]
    pub color: Color,
    /// Underline type.
    pub underline_type: UnderlineType,
    /// Underline line shape (Solid/Dash/Dot/Wave/etc.).
    #[serde(default)]
    pub underline_shape: UnderlineShape,
    /// Underline color (None = inherit text color).
    #[serde(
        default,
        serialize_with = "ser_color_opt",
        deserialize_with = "de_color_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub underline_color: Option<Color>,
    /// Strikeout line shape.
    pub strikeout_shape: StrikeoutShape,
    /// Strikeout color (None = inherit text color).
    #[serde(
        default,
        serialize_with = "ser_color_opt",
        deserialize_with = "de_color_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub strikeout_color: Option<Color>,
    /// Text outline.
    pub outline: OutlineType,
    /// Character shadow.
    pub shadow: CharShadow,
    /// Emboss effect.
    pub emboss: EmbossType,
    /// Engrave effect.
    pub engrave: EngraveType,
    /// Vertical position (replaces superscript/subscript bools).
    pub vertical_position: VerticalPosition,
    /// Background shade color (None = transparent).
    #[serde(
        default,
        serialize_with = "ser_color_opt",
        deserialize_with = "de_color_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub shade_color: Option<Color>,
    /// Emphasis mark type (symMark). Default: None.
    pub emphasis: EmphasisType,
    /// Character width ratio (percent, uniform). Default: 100.
    pub ratio: i32,
    /// Inter-character spacing (percent, uniform). Default: 0.
    pub spacing: i32,
    /// Relative font size (percent, uniform). Default: 100.
    pub rel_sz: i32,
    /// Vertical position offset (percent, uniform). Default: 0.
    pub offset: i32,
    /// Enable kerning. Default: false.
    pub use_kerning: bool,
    /// Use font-defined inter-character spacing. Default: false.
    pub use_font_space: bool,
    /// Border/fill reference for character-level border (None = default).
    ///
    /// When `None`, the HWPX encoder uses `borderFillIDRef=2` (the 한글 default
    /// char background, which has no visible border). Set to `Some(id)` to
    /// reference a custom borderFill entry for character-level borders.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub char_border_fill_id: Option<u32>,
}

/// A fully-resolved paragraph shape (all fields present).
///
/// Construct via [`PartialParaShape::resolve`] (the canonical path), or via
/// `ParaShape::default()` then field assignment, rather than a struct literal —
/// this type is `#[non_exhaustive]` so new fields can be added without a
/// breaking change.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub struct ParaShape {
    /// Text alignment.
    pub alignment: Alignment,
    /// Line spacing type.
    pub line_spacing_type: LineSpacingType,
    /// Line spacing value (percentage or fixed).
    pub line_spacing_value: f64,
    /// Space before paragraph.
    #[serde(serialize_with = "ser_dim", deserialize_with = "de_dim")]
    pub space_before: HwpUnit,
    /// Space after paragraph.
    #[serde(serialize_with = "ser_dim", deserialize_with = "de_dim")]
    pub space_after: HwpUnit,
    /// Left indentation; the continuation start C when `list_marker` is present.
    #[serde(serialize_with = "ser_dim", deserialize_with = "de_dim")]
    pub indent_left: HwpUnit,
    /// Right indentation.
    #[serde(serialize_with = "ser_dim", deserialize_with = "de_dim")]
    pub indent_right: HwpUnit,
    /// Signed first-line indentation F; with `list_marker`, C + F is the marker anchor.
    #[serde(serialize_with = "ser_dim", deserialize_with = "de_dim")]
    pub indent_first_line: HwpUnit,

    // Advanced paragraph controls
    /// Page/column break type.
    pub break_type: BreakType,
    /// Keep paragraph with next.
    pub keep_with_next: bool,
    /// Keep lines together.
    pub keep_lines_together: bool,
    /// Widow/orphan control (default: true).
    pub widow_orphan: bool,
    /// Border/fill reference (None = no border/fill).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_fill_id: Option<BorderFillIndex>,
    /// Tab definition reference (`0` = default/no explicit custom stops).
    #[serde(default)]
    pub tab_def_id: u32,
    /// Optional marker formatting; None preserves existing list behavior.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_marker: Option<ListMarkerLayout>,
    /// Shared paragraph list semantics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<ParagraphListRef>,
    /// Automatic spacing between East Asian text and Latin letters or digits.
    ///
    /// Some explicitly specifies both values. None uses source preservation
    /// or layout-profile defaults in the output format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub east_asian_auto_spacing: Option<EastAsianAutoSpacing>,
}

pub(crate) fn validate_list_marker(
    marker: Option<ListMarkerLayout>,
    list: Option<ParagraphListRef>,
    indent_left: HwpUnit,
    first_line: HwpUnit,
    numberings: &[NumberingDef],
    bullets: &[BulletDef],
) -> BlueprintResult<()> {
    let Some(marker) = marker else { return Ok(()) };
    ListMarkerLayout::new(marker.align, marker.text_start)?;
    let anchor = i64::from(indent_left.as_i32()) + i64::from(first_line.as_i32());
    if !(-100_000_000..=100_000_000).contains(&anchor) {
        return Err(hwpforge_foundation::FoundationError::InvalidField {
            field: "list_marker".into(),
            reason: "marker anchor exceeds HwpUnit range".into(),
        }
        .into());
    }
    let valid = match list {
        Some(ParagraphListRef::Number { numbering_id, level }) => {
            level <= ParagraphListRef::MAX_LEVEL
                && numberings
                    .get(numbering_id.get())
                    .is_some_and(|d| d.levels.iter().any(|h| h.level == u32::from(level) + 1))
        }
        Some(ParagraphListRef::Bullet { bullet_id, level }) => {
            level <= ParagraphListRef::MAX_LEVEL
                && bullets.get(bullet_id.get()).is_some_and(|d| !d.is_checkable())
        }
        Some(ParagraphListRef::CheckBullet { bullet_id, level, .. }) => {
            level <= ParagraphListRef::MAX_LEVEL
                && bullets.get(bullet_id.get()).is_some_and(BulletDef::is_checkable)
        }
        _ => false,
    };
    if !valid {
        return Err(hwpforge_foundation::FoundationError::InvalidField {
            field: "list_marker".into(),
            reason: "marker layout requires a valid Number, Bullet or CheckBullet reference".into(),
        }
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hwpforge_core::ParaHead;
    use hwpforge_foundation::{BulletIndex, NumberFormatType, NumberingIndex};
    use pretty_assertions::assert_eq;

    // 이것을 실패시키는 것: 미설정 거부, 실제 번호 head 불일치·글머리 수준 상한·체크 의미 검증 생략.
    #[test]
    fn list_marker_rejects_invalid_list_kinds() {
        let m = Some(
            ListMarkerLayout::new(ListMarkerAlign::Left, ListTextStart::FromAnchor(HwpUnit::ZERO))
                .unwrap(),
        );
        assert!(validate_list_marker(None, None, HwpUnit::ZERO, HwpUnit::ZERO, &[], &[]).is_ok());
        assert!(validate_list_marker(
            m,
            Some(ParagraphListRef::Number { numbering_id: NumberingIndex::new(0), level: 1 }),
            HwpUnit::ZERO,
            HwpUnit::ZERO,
            &[test_numbering_def(1)],
            &[]
        )
        .is_err());
        let mut n = test_numbering_def(1);
        n.levels[0].level = 11;
        assert!(validate_list_marker(
            m,
            Some(ParagraphListRef::Number { numbering_id: NumberingIndex::new(0), level: 10 }),
            HwpUnit::ZERO,
            HwpUnit::ZERO,
            &[n],
            &[]
        )
        .is_err());
        assert!(validate_list_marker(
            m,
            Some(ParagraphListRef::Outline { level: 0 }),
            HwpUnit::ZERO,
            HwpUnit::ZERO,
            &[],
            &[]
        )
        .is_err());
        assert!(validate_list_marker(m, None, HwpUnit::ZERO, HwpUnit::ZERO, &[], &[]).is_err());
        let mut b = test_bullet_def(1);
        assert!(validate_list_marker(
            m,
            Some(ParagraphListRef::Bullet { bullet_id: BulletIndex::new(0), level: 10 }),
            HwpUnit::ZERO,
            HwpUnit::ZERO,
            &[],
            &[b.clone()]
        )
        .is_err());
        assert!(validate_list_marker(
            m,
            Some(ParagraphListRef::CheckBullet {
                bullet_id: BulletIndex::new(0),
                level: 0,
                checked: false
            }),
            HwpUnit::ZERO,
            HwpUnit::ZERO,
            &[],
            &[b.clone()]
        )
        .is_err());
        b.checked_char = Some("☑".into());
        b.para_head.checkable = true;
        assert!(validate_list_marker(
            m,
            Some(ParagraphListRef::CheckBullet {
                bullet_id: BulletIndex::new(0),
                level: 10,
                checked: true
            }),
            HwpUnit::ZERO,
            HwpUnit::ZERO,
            &[],
            &[b.clone()]
        )
        .is_err());
        assert!(validate_list_marker(
            m,
            Some(ParagraphListRef::Bullet { bullet_id: BulletIndex::new(0), level: 0 }),
            HwpUnit::ZERO,
            HwpUnit::ZERO,
            &[],
            &[b.clone()]
        )
        .is_err());
        assert!(validate_list_marker(
            m,
            Some(ParagraphListRef::CheckBullet {
                bullet_id: BulletIndex::new(0),
                level: 0,
                checked: true
            }),
            HwpUnit::ZERO,
            HwpUnit::ZERO,
            &[],
            &[b]
        )
        .is_ok());
    }

    // 이것을 실패시키는 것: 번호 정렬점 합 검증을 생략하거나 배치 미지정 문단에도 적용.
    #[test]
    fn marker_layout_rejects_anchor_overflow() {
        let marker = Some(
            ListMarkerLayout::new(ListMarkerAlign::Left, ListTextStart::AfterMarker(HwpUnit::ZERO))
                .unwrap(),
        );
        let list =
            Some(ParagraphListRef::Number { numbering_id: NumberingIndex::new(0), level: 0 });
        for (left, first, valid) in [
            (100_000_000, 1, false),
            (-100_000_000, -1, false),
            (99_999_999, 1, true),
            (-99_999_999, -1, true),
        ] {
            let left = HwpUnit::new(left).unwrap();
            let first = HwpUnit::new(first).unwrap();
            assert_eq!(
                validate_list_marker(marker, list, left, first, &[test_numbering_def(1)], &[])
                    .is_ok(),
                valid
            );
            assert!(validate_list_marker(None, list, left, first, &[], &[]).is_ok());
            let partial = PartialParaShape {
                list_marker: marker,
                list: Some(PartialParagraphListRef::Number { numbering_id: 1, level: 0 }),
                indent: Some(Indent { left: Some(left), first_line: Some(first), right: None }),
                ..Default::default()
            };
            assert_eq!(partial.resolve("body", &[test_numbering_def(1)], &[]).is_ok(), valid);
        }
    }

    fn test_numbering_def(id: u32) -> NumberingDef {
        NumberingDef {
            id,
            start: 1,
            levels: vec![ParaHead {
                start: 1,
                level: 1,
                num_format: NumberFormatType::Digit,
                text: "^1.".into(),
                checkable: false,
            }],
        }
    }

    fn test_bullet_def(id: u32) -> BulletDef {
        BulletDef {
            id,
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
        }
    }

    #[test]
    fn partial_char_shape_default_is_all_none() {
        let p = PartialCharShape::default();
        assert!(p.font.is_none());
        assert!(p.size.is_none());
        assert!(p.bold.is_none());
        assert!(p.italic.is_none());
        assert!(p.color.is_none());
        assert!(p.underline_type.is_none());
        assert!(p.strikeout_shape.is_none());
        assert!(p.vertical_position.is_none());
    }

    #[test]
    fn partial_char_shape_merge_overrides() {
        let mut base = PartialCharShape {
            font: Some("Arial".into()),
            size: Some(HwpUnit::from_pt(10.0).unwrap()),
            bold: Some(false),
            ..Default::default()
        };
        let child = PartialCharShape {
            size: Some(HwpUnit::from_pt(16.0).unwrap()),
            bold: Some(true),
            ..Default::default()
        };
        base.merge(&child);
        assert_eq!(base.font, Some("Arial".into()));
        assert_eq!(base.size, Some(HwpUnit::from_pt(16.0).unwrap()));
        assert_eq!(base.bold, Some(true));
    }

    #[test]
    fn partial_char_shape_merge_none_does_not_override() {
        let mut base = PartialCharShape { font: Some("Batang".into()), ..Default::default() };
        let child = PartialCharShape::default();
        base.merge(&child);
        assert_eq!(base.font, Some("Batang".into()));
    }

    #[test]
    fn partial_char_shape_resolve_success() {
        let partial = PartialCharShape {
            font: Some("한컴바탕".into()),
            size: Some(HwpUnit::from_pt(10.0).unwrap()),
            ..Default::default()
        };
        let resolved = partial.resolve("body").unwrap();
        assert_eq!(resolved.font, "한컴바탕");
        assert_eq!(resolved.size, HwpUnit::from_pt(10.0).unwrap());
        assert!(!resolved.bold);
        assert_eq!(resolved.color, Color::BLACK);
    }

    #[test]
    fn partial_char_shape_resolve_missing_font() {
        let partial =
            PartialCharShape { size: Some(HwpUnit::from_pt(10.0).unwrap()), ..Default::default() };
        let err = partial.resolve("heading1").unwrap_err();
        assert!(err.to_string().contains("font"));
        assert!(err.to_string().contains("heading1"));
    }

    #[test]
    fn partial_char_shape_resolve_missing_size() {
        let partial = PartialCharShape { font: Some("Arial".into()), ..Default::default() };
        let err = partial.resolve("body").unwrap_err();
        assert!(err.to_string().contains("size"));
    }

    #[test]
    fn partial_para_shape_default_is_all_none() {
        let p = PartialParaShape::default();
        assert!(p.alignment.is_none());
        assert!(p.line_spacing.is_none());
        assert!(p.spacing.is_none());
        assert!(p.indent.is_none());
    }

    #[test]
    fn partial_para_shape_merge_overrides() {
        let mut base = PartialParaShape {
            alignment: Some(Alignment::Left),
            line_spacing: Some(LineSpacing {
                spacing_type: Some(LineSpacingType::Percentage),
                value: Some(160.0),
            }),
            ..Default::default()
        };
        let child = PartialParaShape {
            line_spacing: Some(LineSpacing { spacing_type: None, value: Some(170.0) }),
            ..Default::default()
        };
        base.merge(&child);
        assert_eq!(base.alignment, Some(Alignment::Left));
        let ls = base.line_spacing.unwrap();
        assert_eq!(ls.value, Some(170.0)); // Overridden by child
        assert_eq!(ls.spacing_type, Some(LineSpacingType::Percentage)); // Preserved from base (deep merge)
    }

    #[test]
    fn partial_para_shape_deep_merge_spacing() {
        let mut base = PartialParaShape {
            spacing: Some(Spacing { before: Some(HwpUnit::from_pt(6.0).unwrap()), after: None }),
            ..Default::default()
        };
        let child = PartialParaShape {
            spacing: Some(Spacing { before: None, after: Some(HwpUnit::from_pt(12.0).unwrap()) }),
            ..Default::default()
        };
        base.merge(&child);
        let sp = base.spacing.unwrap();
        assert_eq!(sp.before, Some(HwpUnit::from_pt(6.0).unwrap())); // Preserved from base
        assert_eq!(sp.after, Some(HwpUnit::from_pt(12.0).unwrap())); // Added by child
    }

    #[test]
    fn partial_para_shape_deep_merge_indent() {
        let mut base = PartialParaShape {
            indent: Some(Indent {
                left: Some(HwpUnit::from_pt(10.0).unwrap()),
                right: None,
                first_line: Some(HwpUnit::from_pt(5.0).unwrap()),
            }),
            ..Default::default()
        };
        let child = PartialParaShape {
            indent: Some(Indent {
                left: None,
                right: Some(HwpUnit::from_pt(8.0).unwrap()),
                first_line: None,
            }),
            ..Default::default()
        };
        base.merge(&child);
        let indent = base.indent.unwrap();
        assert_eq!(indent.left, Some(HwpUnit::from_pt(10.0).unwrap())); // Preserved
        assert_eq!(indent.right, Some(HwpUnit::from_pt(8.0).unwrap())); // Added
        assert_eq!(indent.first_line, Some(HwpUnit::from_pt(5.0).unwrap())); // Preserved
    }

    #[test]
    fn partial_para_shape_resolve_defaults() {
        let partial = PartialParaShape::default();
        let resolved = partial.resolve("body", &[], &[]).unwrap();
        assert_eq!(resolved.alignment, Alignment::Left);
        assert_eq!(resolved.line_spacing_type, LineSpacingType::Percentage);
        assert_eq!(resolved.line_spacing_value, 160.0);
        assert_eq!(resolved.space_before, HwpUnit::ZERO);
        assert_eq!(resolved.indent_left, HwpUnit::ZERO);
    }

    #[test]
    fn partial_para_shape_resolve_list_number_reference() {
        let partial = PartialParaShape {
            list: Some(PartialParagraphListRef::Number { numbering_id: 42, level: 2 }),
            ..Default::default()
        };

        let resolved = partial.resolve("body", &[test_numbering_def(42)], &[]).unwrap();
        assert_eq!(
            resolved.list,
            Some(ParagraphListRef::Number { numbering_id: NumberingIndex::new(0), level: 2 })
        );
    }

    #[test]
    fn partial_para_shape_resolve_list_bullet_reference() {
        let partial = PartialParaShape {
            list: Some(PartialParagraphListRef::Bullet { bullet_id: 7, level: 0 }),
            ..Default::default()
        };

        let resolved = partial.resolve("body", &[], &[test_bullet_def(7)]).unwrap();
        assert_eq!(
            resolved.list,
            Some(ParagraphListRef::Bullet { bullet_id: BulletIndex::new(0), level: 0 })
        );
    }

    #[test]
    fn partial_para_shape_resolve_rejects_checkable_bullet_as_plain_bullet_reference() {
        let partial = PartialParaShape {
            list: Some(PartialParagraphListRef::Bullet { bullet_id: 7, level: 0 }),
            ..Default::default()
        };
        let mut bullet = test_bullet_def(7);
        bullet.checked_char = Some("☑".into());
        bullet.para_head.checkable = true;

        let err = partial.resolve("body", &[], &[bullet]).unwrap_err();
        assert!(matches!(err, BlueprintError::InvalidPlainBulletDefinition { bullet_id: 7, .. }));
    }

    #[test]
    fn partial_para_shape_resolve_list_check_bullet_reference() {
        let partial = PartialParaShape {
            list: Some(PartialParagraphListRef::CheckBullet {
                bullet_id: 7,
                level: 1,
                checked: true,
            }),
            ..Default::default()
        };
        let mut bullet = test_bullet_def(7);
        bullet.checked_char = Some("☑".into());
        bullet.para_head.checkable = true;

        let resolved = partial.resolve("body", &[], &[bullet]).unwrap();
        assert_eq!(
            resolved.list,
            Some(ParagraphListRef::CheckBullet {
                bullet_id: BulletIndex::new(0),
                level: 1,
                checked: true,
            })
        );
    }

    #[test]
    fn partial_para_shape_resolve_rejects_non_checkable_check_bullet_reference() {
        let partial = PartialParaShape {
            list: Some(PartialParagraphListRef::CheckBullet {
                bullet_id: 7,
                level: 0,
                checked: false,
            }),
            ..Default::default()
        };

        let err = partial.resolve("body", &[], &[test_bullet_def(7)]).unwrap_err();
        assert!(matches!(
            err,
            BlueprintError::InvalidCheckableBulletDefinition { bullet_id: 7, .. }
        ));
    }

    #[test]
    fn partial_para_shape_resolve_legacy_outline_heading_type_migrates_to_list() {
        let partial =
            PartialParaShape { heading_type: Some(HeadingType::Outline), ..Default::default() };

        let resolved = partial.resolve("body", &[], &[]).unwrap();
        assert_eq!(resolved.list, Some(ParagraphListRef::Outline { level: 0 }));
    }

    #[test]
    fn partial_para_shape_resolve_rejects_conflicting_legacy_heading_and_list() {
        let partial = PartialParaShape {
            list: Some(PartialParagraphListRef::Outline { level: 1 }),
            heading_type: Some(HeadingType::Outline),
            ..Default::default()
        };

        let err = partial.resolve("body", &[], &[]).unwrap_err();
        assert!(matches!(err, BlueprintError::ConflictingListSpecification { .. }));
    }

    #[test]
    fn partial_para_shape_resolve_rejects_unsupported_legacy_number_heading_type() {
        let partial =
            PartialParaShape { heading_type: Some(HeadingType::Number), ..Default::default() };

        let err = partial.resolve("body", &[], &[]).unwrap_err();
        assert!(matches!(err, BlueprintError::UnsupportedLegacyHeadingType { .. }));
    }

    #[test]
    fn partial_para_shape_resolve_rejects_invalid_list_reference() {
        let partial = PartialParaShape {
            list: Some(PartialParagraphListRef::Number { numbering_id: 999, level: 0 }),
            ..Default::default()
        };

        let err = partial.resolve("body", &[test_numbering_def(42)], &[]).unwrap_err();
        assert!(matches!(err, BlueprintError::InvalidListReference { .. }));
    }

    #[test]
    fn partial_para_shape_resolve_rejects_invalid_list_level() {
        let partial = PartialParaShape {
            list: Some(PartialParagraphListRef::Outline { level: ParagraphListRef::MAX_LEVEL + 1 }),
            ..Default::default()
        };

        let err = partial.resolve("body", &[], &[]).unwrap_err();
        assert!(matches!(err, BlueprintError::InvalidListLevel { .. }));
    }

    #[test]
    fn partial_style_merge_both_present() {
        let mut base = PartialStyle {
            based_on: None,
            char_shape: Some(PartialCharShape {
                font: Some("Arial".into()),
                size: Some(HwpUnit::from_pt(10.0).unwrap()),
                ..Default::default()
            }),
            para_shape: Some(PartialParaShape {
                alignment: Some(Alignment::Left),
                ..Default::default()
            }),
        };
        let child = PartialStyle {
            based_on: None,
            char_shape: Some(PartialCharShape {
                size: Some(HwpUnit::from_pt(16.0).unwrap()),
                bold: Some(true),
                ..Default::default()
            }),
            para_shape: None,
        };
        base.merge(&child);
        let cs = base.char_shape.unwrap();
        assert_eq!(cs.font, Some("Arial".into()));
        assert_eq!(cs.size, Some(HwpUnit::from_pt(16.0).unwrap()));
        assert_eq!(cs.bold, Some(true));
    }

    #[test]
    fn partial_style_merge_none_base() {
        let mut base = PartialStyle::default();
        let child = PartialStyle {
            based_on: None,
            char_shape: Some(PartialCharShape { font: Some("Dotum".into()), ..Default::default() }),
            para_shape: None,
        };
        base.merge(&child);
        assert_eq!(base.char_shape.unwrap().font, Some("Dotum".into()));
    }

    #[test]
    fn char_shape_serde_roundtrip() {
        let original = CharShape {
            font_ranges: Vec::new(),
            font_latin: None,
            font_east_asian: None,
            font: "한컴바탕".into(),
            size: HwpUnit::from_pt(16.0).unwrap(),
            bold: true,
            italic: false,
            color: Color::from_rgb(0x00, 0x33, 0x66),
            underline_type: UnderlineType::Bottom,
            underline_shape: UnderlineShape::Wave,
            underline_color: None,
            strikeout_shape: StrikeoutShape::None,
            strikeout_color: None,
            outline: OutlineType::None,
            shadow: CharShadow::DEFAULT,
            emboss: EmbossType::None,
            engrave: EngraveType::None,
            vertical_position: VerticalPosition::Normal,
            shade_color: None,
            emphasis: EmphasisType::None,
            ratio: 100,
            spacing: 0,
            rel_sz: 100,
            offset: 0,
            use_kerning: false,
            use_font_space: false,
            char_border_fill_id: None,
        };
        let yaml = serde_yaml::to_string(&original).unwrap();
        let back: CharShape = serde_yaml::from_str(&yaml).unwrap();
        assert_eq!(original, back);
        assert_eq!(back.underline_shape, UnderlineShape::Wave);
    }

    #[test]
    fn char_shape_yaml_contains_human_readable() {
        let cs = CharShape {
            font_ranges: Vec::new(),
            font_latin: None,
            font_east_asian: None,
            font: "Arial".into(),
            size: HwpUnit::from_pt(12.0).unwrap(),
            bold: false,
            italic: true,
            color: Color::RED,
            underline_type: UnderlineType::None,
            underline_shape: UnderlineShape::Solid,
            underline_color: None,
            strikeout_shape: StrikeoutShape::None,
            strikeout_color: None,
            outline: OutlineType::None,
            shadow: CharShadow::DEFAULT,
            emboss: EmbossType::None,
            engrave: EngraveType::None,
            vertical_position: VerticalPosition::Normal,
            shade_color: None,
            emphasis: EmphasisType::None,
            ratio: 100,
            spacing: 0,
            rel_sz: 100,
            offset: 0,
            use_kerning: false,
            use_font_space: false,
            char_border_fill_id: None,
        };
        let yaml = serde_yaml::to_string(&cs).unwrap();
        assert!(yaml.contains("12pt"), "Expected '12pt' in: {yaml}");
        assert!(yaml.contains("#FF0000"), "Expected '#FF0000' in: {yaml}");
    }

    #[test]
    fn para_shape_serde_roundtrip() {
        let original = ParaShape {
            alignment: Alignment::Justify,
            line_spacing_type: LineSpacingType::Percentage,
            line_spacing_value: 170.0,
            space_before: HwpUnit::from_pt(6.0).unwrap(),
            space_after: HwpUnit::from_pt(6.0).unwrap(),
            indent_left: HwpUnit::ZERO,
            indent_right: HwpUnit::ZERO,
            indent_first_line: HwpUnit::ZERO,
            break_type: BreakType::None,
            keep_with_next: false,
            keep_lines_together: false,
            widow_orphan: true,
            border_fill_id: None,
            tab_def_id: 0,
            list: None,
            list_marker: None,
            east_asian_auto_spacing: None,
        };
        let yaml = serde_yaml::to_string(&original).unwrap();
        let back: ParaShape = serde_yaml::from_str(&yaml).unwrap();
        assert_eq!(original, back);
    }

    #[test]
    fn para_shape_yaml_defaults_missing_tab_def_id_to_zero() {
        let yaml = r#"
alignment: Justify
line_spacing_type: Percentage
line_spacing_value: 160.0
space_before: 0pt
space_after: 0pt
indent_left: 0pt
indent_right: 0pt
indent_first_line: 0pt
break_type: None
keep_with_next: false
keep_lines_together: false
widow_orphan: true
"#;
        let parsed: ParaShape = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(parsed.tab_def_id, 0);
        assert_eq!(parsed.list, None);
    }

    #[test]
    fn partial_char_shape_from_yaml() {
        let yaml = "font: 한컴바탕\nsize: 16pt\nbold: true\ncolor: '#003366'\n";
        let partial: PartialCharShape = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(partial.font, Some("한컴바탕".into()));
        assert_eq!(partial.size, Some(HwpUnit::from_pt(16.0).unwrap()));
        assert_eq!(partial.bold, Some(true));
        assert_eq!(partial.color, Some(Color::from_rgb(0x00, 0x33, 0x66)));
        assert!(partial.italic.is_none());
    }

    // A template names the double wavy underline by its variant name.
    // 이것을 실패시키는 것: 변형에 `#[serde(rename = "DOUBLE_WAVE")]` 붙이기.
    #[test]
    fn partial_char_shape_reads_double_wave_underline_from_yaml() {
        let yaml =
            "font: 한컴바탕\nsize: 16pt\nunderline_type: Bottom\nunderline_shape: DoubleWave\n";
        let partial: PartialCharShape = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(partial.underline_shape, Some(UnderlineShape::DoubleWave));
        assert_eq!(partial.resolve("body").unwrap().underline_shape, UnderlineShape::DoubleWave);
    }

    #[test]
    fn partial_para_shape_from_yaml() {
        let yaml = "alignment: Justify\nline_spacing:\n  value: '170%'\nspacing:\n  before: '6pt'\n  after: '6pt'\n";
        let partial: PartialParaShape = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(partial.alignment, Some(Alignment::Justify));
        assert_eq!(partial.line_spacing.unwrap().value, Some(170.0));
        assert_eq!(partial.spacing.unwrap().before, Some(HwpUnit::from_pt(6.0).unwrap()));
    }

    #[test]
    fn partial_style_from_yaml() {
        let yaml = "char_shape:\n  font: Arial\n  size: '10pt'\npara_shape:\n  alignment: Left\n";
        let style: PartialStyle = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(style.char_shape.as_ref().unwrap().font, Some("Arial".into()));
        assert_eq!(style.para_shape.as_ref().unwrap().alignment, Some(Alignment::Left));
    }

    #[test]
    fn spacing_from_yaml() {
        let yaml = "before: '6pt'\nafter: '12pt'\n";
        let spacing: Spacing = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(spacing.before, Some(HwpUnit::from_pt(6.0).unwrap()));
        assert_eq!(spacing.after, Some(HwpUnit::from_pt(12.0).unwrap()));
    }

    #[test]
    fn indent_from_yaml() {
        let yaml = "left: '20mm'\nfirst_line: '10pt'\n";
        let indent: Indent = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(indent.left, Some(HwpUnit::from_mm(20.0).unwrap()));
        assert_eq!(indent.first_line, Some(HwpUnit::from_pt(10.0).unwrap()));
        assert!(indent.right.is_none());
    }

    #[test]
    fn line_spacing_from_yaml() {
        let yaml = "spacing_type: Percentage\nvalue: '160%'\n";
        let ls: LineSpacing = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(ls.spacing_type, Some(LineSpacingType::Percentage));
        assert_eq!(ls.value, Some(160.0));
    }

    // ── 글자 그림자: 칸별 상속 ─────────────────────

    fn shadow_partial(yaml_shadow: &str) -> PartialCharShape {
        serde_yaml::from_str(&format!("font: A\nsize: 10pt\nshadow: {yaml_shadow}\n")).unwrap()
    }

    fn off(v: i8) -> ShadowOffset {
        ShadowOffset::new(v).unwrap()
    }

    /// 부모 `{kind: drop, color: "#FF0000", offset_x: 5}` 에 `child` 를 합쳐 결정한 그림자.
    fn inherited(child: Option<&str>) -> CharShadow {
        let mut parent = shadow_partial("{kind: drop, color: '#FF0000', offset_x: 5}");
        let child = match child {
            Some(c) => shadow_partial(c),
            None => serde_yaml::from_str("bold: true\n").unwrap(),
        };
        parent.merge(&child);
        parent.resolve("child").unwrap().shadow
    }

    fn shadow(kind: ShadowType, color: Option<Color>, x: i8, y: i8) -> CharShadow {
        CharShadow::new(kind).with_color(color).unwrap().with_offset(off(x), off(y))
    }

    /// 이것을 실패시키는 것: resolve 가 부모 값을 DEFAULT 로 덮는 것.
    #[test]
    fn shadow_child_without_shadow_inherits_every_part() {
        assert_eq!(inherited(None), shadow(ShadowType::Drop, Some(Color::RED), 5, 10));
    }

    /// 이것을 실패시키는 것: 명시적 `color: none`(`Some(None)`)을 미지정과 합치는 것.
    #[test]
    fn shadow_child_color_none_removes_the_parent_color() {
        assert_eq!(inherited(Some("{color: none}")), shadow(ShadowType::Drop, None, 5, 10));
    }

    /// 이것을 실패시키는 것: 문자열 축약이 그림자 전체를 바꾸는 것(통째 교체),
    /// 문자열 `none` 을 색 none 으로 읽는 것.
    #[test]
    fn shadow_kind_string_sets_only_the_kind() {
        assert_eq!(inherited(Some("drop")), shadow(ShadowType::Drop, Some(Color::RED), 5, 10));
        assert_eq!(inherited(Some("none")), shadow(ShadowType::None, Some(Color::RED), 5, 10));
    }

    /// 이것을 실패시키는 것: `PartialCharShadow::merge` 가 색 칸을 빠뜨리는 것.
    #[test]
    fn shadow_child_color_overrides_only_the_color() {
        assert_eq!(
            inherited(Some("{color: '#00FF00'}")),
            shadow(ShadowType::Drop, Some(Color::GREEN), 5, 10)
        );
    }

    /// 이것을 실패시키는 것: null 색 허용 · 간격 범위 미검사 · 모르는 키 허용.
    #[test]
    fn shadow_yaml_rejects_null_color_out_of_range_and_unknown_keys() {
        for bad in
            ["{color: null}", "{offset_x: 101}", "{alpha: 1}", "{color: '#12345'}", "sparkle"]
        {
            let yaml = format!("font: A\nsize: 10pt\nshadow: {bad}\n");
            assert!(serde_yaml::from_str::<PartialCharShape>(&yaml).is_err(), "{bad}");
        }
    }

    /// 이것을 실패시키는 것: resolve·직렬화가 상위 바이트 색을 무음으로 받아들이는 것.
    #[test]
    fn shadow_upper_byte_color_is_refused_by_resolve_and_serialize() {
        let p = PartialCharShadow {
            color: Some(Some(Color::from_raw(0x0103_0201))),
            ..PartialCharShadow::default()
        };
        let err = p.resolve("s").unwrap_err();
        assert!(
            matches!(&err, BlueprintError::StyleResolution { field, .. } if field == "shadow.color"),
            "{err:?}"
        );
        assert!(serde_yaml::to_string(&p).is_err());
    }

    /// 이것을 실패시키는 것: 직렬화가 `Some(None)` 을 생략하는 것, 종류만 있는 값을
    /// 맵으로 쓰고 다시 읽지 못하는 것, 칸을 빠뜨리는 것.
    #[test]
    fn shadow_partial_roundtrips_in_four_shapes() {
        let cases = [
            PartialCharShadow::default(),
            PartialCharShadow { color: Some(None), ..PartialCharShadow::default() },
            PartialCharShadow {
                kind: Some(ShadowType::Continuous),
                color: Some(Some(Color::from_rgb(0x12, 0x34, 0x56))),
                offset_x: Some(off(-3)),
                offset_y: Some(off(4)),
            },
            PartialCharShadow { kind: Some(ShadowType::Drop), ..PartialCharShadow::default() },
        ];
        for p in cases {
            let yaml = serde_yaml::to_string(&p).unwrap();
            let back: PartialCharShadow = serde_yaml::from_str(&yaml).unwrap();
            assert_eq!(back, p, "{yaml}");
        }
        let kind_only = PartialCharShadow { kind: Some(ShadowType::Drop), ..Default::default() };
        assert_eq!(serde_yaml::to_string(&kind_only).unwrap().trim(), "Drop");
        let rgb = PartialCharShadow {
            color: Some(Some(Color::from_rgb(0x12, 0x34, 0x56))),
            ..Default::default()
        };
        assert!(serde_yaml::to_string(&rgb).unwrap().contains("'#123456'"));
    }

    /// 이것을 실패시키는 것: 결정값 역직렬화의 문자열 축약(`visit_str`)을 지우는 것.
    #[test]
    fn resolved_char_shape_reads_the_old_shadow_string() {
        let cs = shadow_partial("drop").resolve("s").unwrap();
        let mut value = serde_yaml::to_value(&cs).unwrap();
        value["shadow"] = serde_yaml::Value::String("None".into());
        let back: CharShape = serde_yaml::from_value(value).unwrap();
        assert_eq!(back.shadow, CharShadow::new(ShadowType::None));
    }
}

#[cfg(test)]
mod list_marker_tests {
    use super::*;
    // 이것을 실패시키는 것: 음수 허용 또는 상한 검사 제거.
    #[test]
    fn list_marker_distance_bounds() {
        for distance in [-1, 0, 100_000_000] {
            for start in [
                ListTextStart::FromAnchor(HwpUnit::new(distance).unwrap()),
                ListTextStart::AfterMarker(HwpUnit::new(distance).unwrap()),
            ] {
                assert_eq!(
                    ListMarkerLayout::new(ListMarkerAlign::Left, start).is_ok(),
                    distance >= 0
                );
            }
        }
        assert!(HwpUnit::new(100_000_001).is_err());
        assert!(serde_json::from_str::<ListTextStart>(
            r#"{"kind":"from_anchor","value":100000001}"#
        )
        .is_err());
        for kind in ["from_anchor", "after_marker"] {
            assert!(serde_json::from_value::<ListTextStart>(
                serde_json::json!({"kind":kind,"value":-1})
            )
            .is_err());
        }
        let partial = PartialParaShape {
            list_marker: Some(
                ListMarkerLayout::new(
                    ListMarkerAlign::Left,
                    ListTextStart::FromAnchor(HwpUnit::ZERO),
                )
                .unwrap(),
            ),
            ..Default::default()
        };
        assert!(partial.resolve("orphan", &[], &[]).is_err());
    }
    // 이것을 실패시키는 것: 0을 미지정으로 정규화하거나 tagged 변형을 합치기.
    #[test]
    fn list_marker_serde_distinguishes_absent_and_zero() {
        assert!(serde_json::to_value(ParaShape::default()).unwrap().get("list_marker").is_none());
        assert_eq!(
            serde_json::to_value(ListTextStart::FromAnchor(HwpUnit::ZERO)).unwrap(),
            serde_json::json!({"kind":"from_anchor","value":0})
        );
        assert_eq!(
            serde_json::to_value(ListTextStart::AfterMarker(HwpUnit::ZERO)).unwrap(),
            serde_json::json!({"kind":"after_marker","value":0})
        );
        let marker =
            ListMarkerLayout::new(ListMarkerAlign::Left, ListTextStart::FromAnchor(HwpUnit::ZERO))
                .unwrap();
        assert!(serde_json::to_value(marker).unwrap().get("char_shape").is_none());
        assert!(serde_json::from_str::<ListTextStart>(r#"{"kind":"unknown","value":0}"#).is_err());
    }
    // 이것을 실패시키는 것: 자식의 char_shape=None을 부모에서 다시 상속.
    #[test]
    fn list_marker_partial_merge_is_atomic() {
        let mut parent = PartialParaShape::default();
        let mut layout = ListMarkerLayout::new(
            ListMarkerAlign::Right,
            ListTextStart::FromAnchor(HwpUnit::new(1800).unwrap()),
        )
        .unwrap();
        layout.char_shape = Some(CharShapeIndex::new(1));
        parent.list_marker = Some(layout);
        parent.merge(&PartialParaShape::default());
        assert_eq!(parent.list_marker, Some(layout));
        let child = PartialParaShape {
            list_marker: Some(
                ListMarkerLayout::new(
                    ListMarkerAlign::Left,
                    ListTextStart::AfterMarker(HwpUnit::ZERO),
                )
                .unwrap(),
            ),
            ..Default::default()
        };
        parent.merge(&child);
        assert_eq!(parent.list_marker, child.list_marker);
    }
}

#[cfg(test)]
mod auto_spacing_tests {
    use super::*;
    use serde_json::{json, Value};

    // 이것을 실패시키는 것: 자식 미지정으로 부모를 지우거나 두 축을 부분 병합.
    #[test]
    fn east_asian_auto_spacing_inherits_atomically() {
        for (parent, child, expected) in [
            (
                Some(EastAsianAutoSpacing::new(false, true)),
                None,
                Some(EastAsianAutoSpacing::new(false, true)),
            ),
            (
                Some(EastAsianAutoSpacing::new(false, true)),
                Some(EastAsianAutoSpacing::new(true, false)),
                Some(EastAsianAutoSpacing::new(true, false)),
            ),
            (None, None, None),
        ] {
            let mut base =
                PartialParaShape { east_asian_auto_spacing: parent, ..Default::default() };
            base.merge(&PartialParaShape { east_asian_auto_spacing: child, ..Default::default() });
            assert_eq!(base.east_asian_auto_spacing, expected);
            assert_eq!(base.resolve("body", &[], &[]).unwrap().east_asian_auto_spacing, expected);
        }
    }

    // 이것을 실패시키는 것: None 직렬화, 내부 bool 기본값 허용, null bool 허용.
    #[test]
    fn east_asian_auto_spacing_json_roundtrips() {
        for value in [
            None,
            Some(EastAsianAutoSpacing::new(false, false)),
            Some(EastAsianAutoSpacing::new(false, true)),
            Some(EastAsianAutoSpacing::new(true, false)),
            Some(EastAsianAutoSpacing::new(true, true)),
        ] {
            let partial = PartialParaShape { east_asian_auto_spacing: value, ..Default::default() };
            let full = partial.resolve("body", &[], &[]).unwrap();
            for mut encoded in
                [serde_json::to_value(&partial).unwrap(), serde_json::to_value(&full).unwrap()]
            {
                if let Some(v) = value {
                    assert_eq!(
                        encoded["east_asian_auto_spacing"],
                        json!({"latin":v.latin,"digit":v.digit})
                    );
                } else {
                    assert!(encoded.get("east_asian_auto_spacing").is_none());
                }
                assert_eq!(
                    serde_json::from_value::<PartialParaShape>(encoded.clone())
                        .unwrap()
                        .east_asian_auto_spacing,
                    value
                );
                if encoded.get("alignment").is_some() {
                    assert_eq!(
                        serde_json::from_value::<ParaShape>(encoded.clone())
                            .unwrap()
                            .east_asian_auto_spacing,
                        value
                    );
                }
                if value.is_none() {
                    encoded["east_asian_auto_spacing"] = Value::Null;
                    assert_eq!(
                        serde_json::from_value::<PartialParaShape>(encoded.clone())
                            .unwrap()
                            .east_asian_auto_spacing,
                        None
                    );
                    if encoded.get("alignment").is_some() {
                        assert_eq!(
                            serde_json::from_value::<ParaShape>(encoded)
                                .unwrap()
                                .east_asian_auto_spacing,
                            None
                        );
                    }
                }
            }
            assert_eq!(
                serde_yaml::from_str::<PartialParaShape>(&serde_yaml::to_string(&partial).unwrap())
                    .unwrap(),
                partial
            );
            assert_eq!(
                serde_yaml::from_str::<ParaShape>(&serde_yaml::to_string(&full).unwrap()).unwrap(),
                full
            );
        }
        for invalid in [json!({}), json!({"latin":false}), json!({"latin":null,"digit":true})] {
            let mut full = serde_json::to_value(ParaShape::default()).unwrap();
            full["east_asian_auto_spacing"] = invalid.clone();
            assert!(serde_json::from_value::<ParaShape>(full).is_err());
            assert!(serde_json::from_value::<PartialParaShape>(
                json!({"east_asian_auto_spacing":invalid})
            )
            .is_err());
        }
        assert!(serde_json::from_value::<EastAsianAutoSpacing>(
            json!({"latin":false,"digit":true,"future":0})
        )
        .is_ok());
    }
}
