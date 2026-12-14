//! Template definition and YAML parsing.
//!
//! A **Template** is a YAML-serializable container for:
//! - Metadata (name, version, parent template reference)
//! - Page settings (dimensions, margins)
//! - Style definitions (character and paragraph styles)
//! - Shared tab definitions
//! - Markdown-to-style mappings
//!
//! Templates support inheritance via the `extends` field, allowing
//! templates to build upon each other like CSS cascading.

use indexmap::IndexMap;

use hwpforge_core::{BulletDef, NumberingDef, PageSettings, TabDef, TabStop};
use hwpforge_foundation::{HwpUnit, TabAlign, TabLeader};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{BlueprintError, BlueprintResult};
use crate::serde_helpers::{de_dim, de_dim_opt, ser_dim, ser_dim_opt};
use crate::style::PartialStyle;

// ---------------------------------------------------------------------------
// TemplateMeta
// ---------------------------------------------------------------------------

/// Template metadata (name, version, parent reference).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TemplateMeta {
    /// Template name (required).
    pub name: String,

    /// Template version (defaults to "1.0.0").
    #[serde(default = "default_version")]
    pub version: String,

    /// Optional description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,

    /// Parent template name for inheritance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extends: Option<String>,
}

fn default_version() -> String {
    "1.0.0".to_string()
}

// ---------------------------------------------------------------------------
// PageStyle
// ---------------------------------------------------------------------------

/// Page dimensions and margins with optional fields (for YAML).
///
/// After parsing, use [`PageStyle::to_page_settings()`] to convert to
/// a fully-resolved [`PageSettings`] with defaults.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct PageStyle {
    /// Page width.
    #[serde(
        default,
        serialize_with = "ser_dim_opt",
        deserialize_with = "de_dim_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub width: Option<HwpUnit>,

    /// Page height.
    #[serde(
        default,
        serialize_with = "ser_dim_opt",
        deserialize_with = "de_dim_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub height: Option<HwpUnit>,

    /// Top margin.
    #[serde(
        default,
        serialize_with = "ser_dim_opt",
        deserialize_with = "de_dim_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub margin_top: Option<HwpUnit>,

    /// Bottom margin.
    #[serde(
        default,
        serialize_with = "ser_dim_opt",
        deserialize_with = "de_dim_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub margin_bottom: Option<HwpUnit>,

    /// Left margin.
    #[serde(
        default,
        serialize_with = "ser_dim_opt",
        deserialize_with = "de_dim_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub margin_left: Option<HwpUnit>,

    /// Right margin.
    #[serde(
        default,
        serialize_with = "ser_dim_opt",
        deserialize_with = "de_dim_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub margin_right: Option<HwpUnit>,

    /// Header margin.
    #[serde(
        default,
        serialize_with = "ser_dim_opt",
        deserialize_with = "de_dim_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub header_margin: Option<HwpUnit>,

    /// Footer margin.
    #[serde(
        default,
        serialize_with = "ser_dim_opt",
        deserialize_with = "de_dim_opt",
        skip_serializing_if = "Option::is_none"
    )]
    pub footer_margin: Option<HwpUnit>,
}

// ---------------------------------------------------------------------------
// TemplateTabDef
// ---------------------------------------------------------------------------

/// A human-friendly YAML tab stop definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TemplateTabStop {
    /// Stop position from the paragraph start.
    #[serde(serialize_with = "ser_dim", deserialize_with = "de_dim")]
    pub position: HwpUnit,
    /// Alignment mode at this stop.
    pub align: TabAlign,
    /// Leader style used to fill the gap before the stop.
    pub leader: TabLeader,
}

impl From<TemplateTabStop> for TabStop {
    fn from(value: TemplateTabStop) -> Self {
        Self {
            position: hwpforge_core::ParagraphMeasure::from_hwp_unit(value.position),
            align: value.align,
            leader: value.leader,
        }
    }
}

impl From<&TemplateTabStop> for TabStop {
    fn from(value: &TemplateTabStop) -> Self {
        Self {
            position: hwpforge_core::ParagraphMeasure::from_hwp_unit(value.position),
            align: value.align,
            leader: value.leader.clone(),
        }
    }
}

/// A human-friendly YAML tab definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TemplateTabDef {
    /// Tab property ID.
    pub id: u32,
    /// Auto-insert tab at left margin.
    #[serde(default)]
    pub auto_tab_left: bool,
    /// Auto-insert tab at right margin.
    #[serde(default)]
    pub auto_tab_right: bool,
    /// Explicit tab stops.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stops: Vec<TemplateTabStop>,
}

impl From<TemplateTabDef> for TabDef {
    fn from(value: TemplateTabDef) -> Self {
        Self {
            id: value.id,
            auto_tab_left: value.auto_tab_left,
            auto_tab_right: value.auto_tab_right,
            stops: value.stops.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<&TemplateTabDef> for TabDef {
    fn from(value: &TemplateTabDef) -> Self {
        Self {
            id: value.id,
            auto_tab_left: value.auto_tab_left,
            auto_tab_right: value.auto_tab_right,
            stops: value.stops.iter().map(Into::into).collect(),
        }
    }
}

impl PageStyle {
    /// A4 page settings for templates.
    pub fn a4() -> Self {
        let a4 = PageSettings::a4();
        Self {
            width: Some(a4.width),
            height: Some(a4.height),
            margin_top: Some(a4.margin_top),
            margin_bottom: Some(a4.margin_bottom),
            margin_left: Some(a4.margin_left),
            margin_right: Some(a4.margin_right),
            header_margin: Some(a4.header_margin),
            footer_margin: Some(a4.footer_margin),
        }
    }

    /// Converts to [`PageSettings`], using A4 defaults for `None` fields.
    pub fn to_page_settings(&self) -> PageSettings {
        let a4 = PageSettings::a4();
        PageSettings {
            width: self.width.unwrap_or(a4.width),
            height: self.height.unwrap_or(a4.height),
            margin_top: self.margin_top.unwrap_or(a4.margin_top),
            margin_bottom: self.margin_bottom.unwrap_or(a4.margin_bottom),
            margin_left: self.margin_left.unwrap_or(a4.margin_left),
            margin_right: self.margin_right.unwrap_or(a4.margin_right),
            header_margin: self.header_margin.unwrap_or(a4.header_margin),
            footer_margin: self.footer_margin.unwrap_or(a4.footer_margin),
            ..a4
        }
    }
}

// ---------------------------------------------------------------------------
// MarkdownMapping
// ---------------------------------------------------------------------------

/// Maps markdown elements to style names.
///
/// Example YAML:
/// ```yaml
/// markdown_mapping:
///   body: body_style
///   heading1: h1_style
///   code: code_style
/// ```
///
/// Create external mappings with `Default` and assign fields. Struct literals
/// are unavailable so future optional roles can be added without another break.
///
/// ```compile_fail
/// use hwpforge_blueprint::template::MarkdownMapping;
/// let mapping = MarkdownMapping { ..Default::default() };
/// ```
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub struct MarkdownMapping {
    /// Body text style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,

    /// Heading 1 style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading1: Option<String>,

    /// Heading 2 style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading2: Option<String>,

    /// Heading 3 style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading3: Option<String>,

    /// Heading 4 style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading4: Option<String>,

    /// Heading 5 style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading5: Option<String>,

    /// Heading 6 style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading6: Option<String>,

    /// Code block style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,

    /// Blockquote style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blockquote: Option<String>,

    /// List item style: the common list geometry (left margin, first-line
    /// indent) every list level derives from, and the bullet item role when
    /// its paragraph shape has a bullet list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_item: Option<String>,

    /// Numbered list item style: its paragraph shape must have a numbering
    /// list other than the first numbering definition (the outline's). With
    /// none, numbered items are not supported by the template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub numbered_item: Option<String>,

    /// Task list item style: its paragraph shape must have a checkable
    /// bullet list. With none, task items are not supported by the template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_item: Option<String>,

    /// Declared bullet definition ids for bullet items of levels 0 to 9, in
    /// order: exactly ten plain bullets. With none, the `list_item` bullet
    /// serves every level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bullet_levels: Option<Vec<u32>>,

    /// Footnote text style; absent roles are selected by convention or supplied on demand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footnote: Option<String>,

    /// Endnote text style; absent roles are selected by convention or supplied on demand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endnote: Option<String>,
}

// ---------------------------------------------------------------------------
// Template
// ---------------------------------------------------------------------------

/// A complete YAML template.
///
/// Contains metadata, page settings, style definitions, shared tab definitions,
/// and markdown mappings.
///
/// # Example YAML
///
/// ```yaml
/// meta:
///   name: government_proposal
///   version: 1.0.0
///   description: Korean government proposal template
///
/// page:
///   width: 210mm
///   height: 297mm
///   margin_top: 20mm
///   margin_bottom: 20mm
///   margin_left: 20mm
///   margin_right: 20mm
///
/// styles:
///   body:
///     char_shape:
///       font: 한컴바탕
///       size: 10pt
///     para_shape:
///       alignment: Left
///
/// tabs:
///   - id: 3
///     auto_tab_left: false
///     auto_tab_right: false
///     stops:
///       - position: 75pt
///         align: Left
///         leader: DOT
///
/// markdown_mapping:
///   body: body
///   heading1: h1
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Template {
    /// Template metadata.
    pub meta: TemplateMeta,

    /// Page settings (optional).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageStyle>,

    /// Style definitions (name → PartialStyle).
    #[serde(default)]
    pub styles: IndexMap<String, PartialStyle>,

    /// Shared tab definitions referenced by paragraph styles.
    ///
    /// IDs `0..=2` are reserved for built-in 한글 defaults and must not be
    /// declared by Blueprint templates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<TemplateTabDef>,

    /// Shared numbering definitions referenced by paragraph styles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numberings: Vec<NumberingDef>,

    /// Shared bullet definitions referenced by paragraph styles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bullets: Vec<BulletDef>,

    /// Markdown element mappings (optional).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown_mapping: Option<MarkdownMapping>,
}

impl Template {
    /// Parses a template from YAML string.
    ///
    /// # Errors
    ///
    /// Returns [`BlueprintError::YamlParse`] if the YAML is invalid.
    pub fn from_yaml(yaml: &str) -> BlueprintResult<Self> {
        serde_yaml::from_str(yaml).map_err(|e| BlueprintError::YamlParse { message: e.to_string() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hwpforge_core::{BulletDef, NumberingDef, ParaHead};
    use hwpforge_foundation::{Alignment, Color, NumberFormatType};
    use pretty_assertions::assert_eq;

    use crate::style::{PartialCharShape, PartialParaShape, PartialParagraphListRef};

    // -----------------------------------------------------------------------
    // TemplateMeta
    // -----------------------------------------------------------------------

    #[test]
    fn template_meta_from_yaml_minimal() {
        let yaml = "name: test_template";
        let meta: TemplateMeta = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(meta.name, "test_template");
        assert_eq!(meta.version, "1.0.0");
        assert!(meta.description.is_none());
        assert!(meta.extends.is_none());
    }

    #[test]
    fn template_meta_from_yaml_full() {
        let yaml = r#"
name: child_template
version: 2.0.0
description: Child template for testing
extends: parent_template
"#;
        let meta: TemplateMeta = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(meta.name, "child_template");
        assert_eq!(meta.version, "2.0.0");
        assert_eq!(meta.description, Some("Child template for testing".to_string()));
        assert_eq!(meta.extends, Some("parent_template".to_string()));
    }

    #[test]
    fn template_meta_with_extends() {
        let yaml = r#"
name: derived
extends: base
"#;
        let meta: TemplateMeta = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(meta.extends, Some("base".to_string()));
    }

    #[test]
    fn template_meta_without_extends() {
        let yaml = "name: standalone";
        let meta: TemplateMeta = serde_yaml::from_str(yaml).unwrap();
        assert!(meta.extends.is_none());
    }

    // -----------------------------------------------------------------------
    // PageStyle
    // -----------------------------------------------------------------------

    #[test]
    fn page_style_default_is_all_none() {
        let ps = PageStyle::default();
        assert!(ps.width.is_none());
        assert!(ps.height.is_none());
        assert!(ps.margin_top.is_none());
        assert!(ps.margin_bottom.is_none());
        assert!(ps.margin_left.is_none());
        assert!(ps.margin_right.is_none());
        assert!(ps.header_margin.is_none());
        assert!(ps.footer_margin.is_none());
    }

    #[test]
    fn page_style_a4_constructor() {
        let ps = PageStyle::a4();
        assert!(ps.width.is_some());
        assert!(ps.height.is_some());
        let settings = ps.to_page_settings();
        assert!((settings.width.to_mm() - 210.0).abs() < 0.1);
        assert!((settings.height.to_mm() - 297.0).abs() < 0.1);
    }

    #[test]
    fn page_style_to_page_settings_uses_a4_defaults() {
        let ps = PageStyle { width: Some(HwpUnit::from_mm(100.0).unwrap()), ..Default::default() };
        let settings = ps.to_page_settings();
        assert_eq!(settings.width, HwpUnit::from_mm(100.0).unwrap());
        // Other fields should be A4 defaults
        assert!((settings.height.to_mm() - 297.0).abs() < 0.1);
        assert!((settings.margin_top.to_mm() - 20.0).abs() < 0.1);
    }

    #[test]
    fn page_style_from_yaml() {
        let yaml = r#"
width: 210mm
height: 297mm
margin_top: 25mm
margin_bottom: 25mm
margin_left: 30mm
margin_right: 30mm
header_margin: 15mm
footer_margin: 15mm
"#;
        let ps: PageStyle = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(ps.width, Some(HwpUnit::from_mm(210.0).unwrap()));
        assert_eq!(ps.height, Some(HwpUnit::from_mm(297.0).unwrap()));
        assert_eq!(ps.margin_top, Some(HwpUnit::from_mm(25.0).unwrap()));
        assert_eq!(ps.header_margin, Some(HwpUnit::from_mm(15.0).unwrap()));
    }

    #[test]
    fn page_style_partial_yaml() {
        let yaml = "width: 100mm\nheight: 200mm";
        let ps: PageStyle = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(ps.width, Some(HwpUnit::from_mm(100.0).unwrap()));
        assert_eq!(ps.height, Some(HwpUnit::from_mm(200.0).unwrap()));
        assert!(ps.margin_top.is_none());
    }

    // -----------------------------------------------------------------------
    // MarkdownMapping
    // -----------------------------------------------------------------------

    #[test]
    fn markdown_mapping_default_is_all_none() {
        let mm = MarkdownMapping::default();
        assert!(mm.body.is_none());
        assert!(mm.heading1.is_none());
        assert!(mm.heading2.is_none());
        assert!(mm.heading3.is_none());
        assert!(mm.heading4.is_none());
        assert!(mm.heading5.is_none());
        assert!(mm.heading6.is_none());
        assert!(mm.code.is_none());
        assert!(mm.blockquote.is_none());
        assert!(mm.list_item.is_none());
    }

    #[test]
    fn markdown_mapping_from_yaml() {
        let yaml = r#"
body: body_style
heading1: h1_style
heading2: h2_style
code: code_style
blockquote: quote_style
list_item: list_style
"#;
        let mm: MarkdownMapping = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(mm.body, Some("body_style".to_string()));
        assert_eq!(mm.heading1, Some("h1_style".to_string()));
        assert_eq!(mm.heading2, Some("h2_style".to_string()));
        assert_eq!(mm.code, Some("code_style".to_string()));
        assert_eq!(mm.blockquote, Some("quote_style".to_string()));
        assert_eq!(mm.list_item, Some("list_style".to_string()));
        assert!(mm.heading3.is_none());
    }

    #[test]
    fn markdown_mapping_partial_yaml() {
        let yaml = "body: body\nheading1: h1";
        let mm: MarkdownMapping = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(mm.body, Some("body".to_string()));
        assert_eq!(mm.heading1, Some("h1".to_string()));
        assert!(mm.code.is_none());
    }

    // -----------------------------------------------------------------------
    // Template
    // -----------------------------------------------------------------------

    #[test]
    fn template_from_yaml_minimal() {
        let yaml = r#"
meta:
  name: minimal_template
"#;
        let tmpl = Template::from_yaml(yaml).unwrap();
        assert_eq!(tmpl.meta.name, "minimal_template");
        assert_eq!(tmpl.meta.version, "1.0.0");
        assert!(tmpl.page.is_none());
        assert!(tmpl.styles.is_empty());
        assert!(tmpl.tabs.is_empty());
        assert!(tmpl.markdown_mapping.is_none());
    }

    #[test]
    fn template_from_yaml_full() {
        let yaml = r#"
meta:
  name: full_template
  version: 2.0.0
  description: Full template example

page:
  width: 210mm
  height: 297mm
  margin_top: 20mm
  margin_bottom: 20mm
  margin_left: 20mm
  margin_right: 20mm

styles:
  body:
    char_shape:
      font: 한컴바탕
      size: 10pt
      color: '#000000'
    para_shape:
      alignment: Left
  heading1:
    char_shape:
      font: 한컴바탕
      size: 16pt
      bold: true

markdown_mapping:
  body: body
  heading1: heading1
"#;
        let tmpl = Template::from_yaml(yaml).unwrap();
        assert_eq!(tmpl.meta.name, "full_template");
        assert_eq!(tmpl.meta.version, "2.0.0");
        assert!(tmpl.page.is_some());
        assert_eq!(tmpl.styles.len(), 2);

        let body_style = tmpl.styles.get("body").unwrap();
        assert_eq!(body_style.char_shape.as_ref().unwrap().font, Some("한컴바탕".to_string()));
        assert_eq!(
            body_style.char_shape.as_ref().unwrap().size,
            Some(HwpUnit::from_pt(10.0).unwrap())
        );
        assert_eq!(body_style.para_shape.as_ref().unwrap().alignment, Some(Alignment::Left));

        let h1_style = tmpl.styles.get("heading1").unwrap();
        assert_eq!(h1_style.char_shape.as_ref().unwrap().bold, Some(true));

        let mapping = tmpl.markdown_mapping.as_ref().unwrap();
        assert_eq!(mapping.body, Some("body".to_string()));
        assert_eq!(mapping.heading1, Some("heading1".to_string()));
    }

    #[test]
    fn template_from_yaml_with_tabs() {
        let yaml = r#"
meta:
  name: tabbed
styles:
  body:
    char_shape:
      font: 한컴바탕
      size: 10pt
    para_shape:
      tab_def_id: 3
tabs:
  - id: 3
    auto_tab_left: false
    auto_tab_right: false
    stops:
      - position: 75pt
        align: Left
        leader: DOT
"#;
        let tmpl = Template::from_yaml(yaml).unwrap();
        assert_eq!(tmpl.tabs.len(), 1);
        assert_eq!(tmpl.tabs[0].id, 3);
        assert_eq!(tmpl.tabs[0].stops.len(), 1);
    }

    #[test]
    fn template_from_yaml_with_extends() {
        let yaml = r#"
meta:
  name: child
  extends: parent

styles:
  custom:
    char_shape:
      font: Arial
      size: 12pt
"#;
        let tmpl = Template::from_yaml(yaml).unwrap();
        assert_eq!(tmpl.meta.name, "child");
        assert_eq!(tmpl.meta.extends, Some("parent".to_string()));
        assert_eq!(tmpl.styles.len(), 1);
    }

    #[test]
    fn template_from_yaml_invalid_yaml_error() {
        let yaml = "meta:\n  name: [invalid";
        let err = Template::from_yaml(yaml).unwrap_err();
        assert!(matches!(err, BlueprintError::YamlParse { .. }));
        assert!(err.to_string().contains("YAML parse error"));
    }

    #[test]
    fn template_preserves_yaml_style_declaration_order() {
        let yaml = r#"
meta:
  name: ordered

styles:
  z_style:
    char_shape:
      font: A
      size: 10pt
  a_style:
    char_shape:
      font: B
      size: 12pt
  m_style:
    char_shape:
      font: C
      size: 14pt
"#;
        let tmpl = Template::from_yaml(yaml).unwrap();
        let keys: Vec<&String> = tmpl.styles.keys().collect();
        // IndexMap preserves YAML declaration order (z, a, m — not alphabetical)
        assert_eq!(keys, vec!["z_style", "a_style", "m_style"]);
    }

    #[test]
    fn template_serde_roundtrip() {
        let mut styles = IndexMap::new();
        styles.insert(
            "body".to_string(),
            PartialStyle {
                based_on: None,
                char_shape: Some(PartialCharShape {
                    font: Some("한컴바탕".to_string()),
                    size: Some(HwpUnit::from_pt(10.0).unwrap()),
                    color: Some(Color::BLACK),
                    ..Default::default()
                }),
                para_shape: Some(PartialParaShape {
                    alignment: Some(Alignment::Justify),
                    list: Some(PartialParagraphListRef::Number { numbering_id: 2, level: 0 }),
                    ..Default::default()
                }),
            },
        );

        let original = Template {
            meta: TemplateMeta {
                name: "test".to_string(),
                version: "1.0.0".to_string(),
                description: None,
                extends: None,
            },
            page: None, // Skip page to avoid floating-point rounding
            styles,
            tabs: vec![TemplateTabDef {
                id: 3,
                auto_tab_left: false,
                auto_tab_right: false,
                stops: vec![TemplateTabStop {
                    position: HwpUnit::from_pt(75.0).unwrap(),
                    align: hwpforge_foundation::TabAlign::Left,
                    leader: hwpforge_foundation::TabLeader::dot(),
                }],
            }],
            numberings: vec![NumberingDef {
                id: 2,
                start: 1,
                levels: vec![ParaHead {
                    start: 1,
                    level: 1,
                    num_format: NumberFormatType::Digit,
                    text: "^1.".into(),
                    checkable: false,
                }],
            }],
            bullets: vec![BulletDef {
                id: 7,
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
            }],
            markdown_mapping: Some(MarkdownMapping {
                body: Some("body".to_string()),
                ..Default::default()
            }),
        };

        let yaml = serde_yaml::to_string(&original).unwrap();
        let roundtripped = Template::from_yaml(&yaml).unwrap();
        assert_eq!(original, roundtripped);
    }

    #[test]
    fn template_empty_styles_is_valid() {
        let yaml = r#"
meta:
  name: empty_styles
styles: {}
"#;
        let tmpl = Template::from_yaml(yaml).unwrap();
        assert!(tmpl.styles.is_empty());
    }

    #[test]
    fn page_style_serde_skips_none_fields() {
        let ps = PageStyle {
            width: Some(HwpUnit::from_mm(210.0).unwrap()),
            height: Some(HwpUnit::from_mm(297.0).unwrap()),
            ..Default::default()
        };
        let yaml = serde_yaml::to_string(&ps).unwrap();
        assert!(yaml.contains("width"));
        assert!(yaml.contains("height"));
        assert!(!yaml.contains("margin_top"));
        assert!(!yaml.contains("header_margin"));
    }

    // 이것을 실패시키는 것: 어느 주석 필드든 역직렬화 제외 또는 None 생략 속성 제거.
    #[test]
    fn note_mapping_fields_roundtrip_and_omit_absent_values() {
        for yaml in ["{}", "footnote: null\nendnote: null"] {
            let mapping: MarkdownMapping = serde_yaml::from_str(yaml).unwrap();
            assert_eq!((mapping.footnote, mapping.endnote), (None, None));
        }
        let mapping: MarkdownMapping =
            serde_yaml::from_str("footnote: note_text\nendnote: end_text").unwrap();
        assert_eq!(mapping.footnote.as_deref(), Some("note_text"));
        assert_eq!(mapping.endnote.as_deref(), Some("end_text"));
        let value = serde_json::to_value(&mapping).unwrap();
        assert_eq!(value["footnote"], "note_text");
        assert_eq!(value["endnote"], "end_text");
        let value = serde_json::to_value(MarkdownMapping::default()).unwrap();
        assert_eq!(value.get("footnote"), None);
        assert_eq!(value.get("endnote"), None);
    }
}
