//! Markdown element to Core/Blueprint mapping utilities.

use hwpforge_blueprint::inheritance::TemplateProvider;
use hwpforge_blueprint::markdown::{
    apply_markdown_heading_levels, apply_markdown_list_levels, derive_markdown_note_style,
    MarkdownListShapes,
};
use hwpforge_foundation::StyleRef;
use std::collections::HashMap;

use hwpforge_blueprint::builtins::{builtin_default, builtin_gov_proposal};
use hwpforge_blueprint::error::{BlueprintError, BlueprintResult};
use hwpforge_blueprint::inheritance::resolve_template;
use hwpforge_blueprint::registry::{StyleEntry, StyleRegistry};
use hwpforge_blueprint::template::{MarkdownMapping, Template};
use hwpforge_core::{ImageFormat, ListItemKind, PageSettings, ParagraphListRef};
use hwpforge_foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};

use crate::error::{MdError, MdResult};

/// Resolved style indices for a markdown semantic element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MdStyleRef {
    /// Selected registry entry identity.
    pub style_ref: StyleRef,
    /// Paragraph shape index.
    pub para_shape_id: ParaShapeIndex,
    /// Character shape index.
    pub char_shape_id: CharShapeIndex,
}

impl MdStyleRef {
    pub(crate) fn from_entry(entry: &StyleEntry) -> Self {
        Self {
            style_ref: entry.style_ref(),
            para_shape_id: entry.para_shape_id,
            char_shape_id: entry.char_shape_id,
        }
    }

    fn as_entry(self, registry: &StyleRegistry) -> BlueprintResult<StyleEntry> {
        let error = |field: &str| BlueprintError::StyleResolution {
            style_name: "note".into(),
            field: field.into(),
        };
        let mut entry = registry
            .style_entries()
            .values()
            .find(|entry| entry.style_ref() == self.style_ref)
            .copied()
            .ok_or_else(|| error("style_ref"))?;
        let character =
            registry.char_shape(self.char_shape_id).ok_or_else(|| error("char_shape"))?;
        registry.para_shape(self.para_shape_id).ok_or_else(|| error("para_shape"))?;
        entry.font_id = registry
            .fonts
            .iter()
            .position(|font| font.as_str() == character.font)
            .map(hwpforge_foundation::FontIndex::new)
            .ok_or_else(|| error("char_shape"))?;
        entry.char_shape_id = self.char_shape_id;
        entry.para_shape_id = self.para_shape_id;
        Ok(entry)
    }
}

const LIST_LEVELS: usize = ParagraphListRef::MAX_LEVEL as usize + 1;

/// The list item paragraph styles the template's Blueprint derived
/// ([`MarkdownListShapes`]), one per level (0 to 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MdListStyles {
    /// Bullet items, `None` when the template defines no bullet list.
    pub bullet: Option<[MdStyleRef; LIST_LEVELS]>,
    /// Numbered items, `None` when the template defines no numbering list.
    pub number: Option<[MdStyleRef; LIST_LEVELS]>,
    /// Unchecked task items, `None` when the template defines no check list.
    pub unchecked: Option<[MdStyleRef; LIST_LEVELS]>,
    /// Checked task items, `None` when the template defines no check list.
    pub checked: Option<[MdStyleRef; LIST_LEVELS]>,
    /// An item's later paragraphs and its tables.
    pub continuation: [MdStyleRef; LIST_LEVELS],
    /// A code block an item holds.
    pub code_continuation: [MdStyleRef; LIST_LEVELS],
    /// The left margin of an item's continuation paragraphs: where its
    /// text starts.
    pub text_margin: [HwpUnit; LIST_LEVELS],
    /// An item of a kind the template defines no list for.
    pub plain_fallback: MdStyleRef,
    /// The numbered items' registry entries, to copy into a new numbering
    /// group ([`hwpforge_blueprint::markdown::restart_markdown_numbering`]).
    pub number_entries: Option<[StyleEntry; LIST_LEVELS]>,
}

impl MdListStyles {
    fn from_shapes(shapes: &MarkdownListShapes, registry: &StyleRegistry) -> Self {
        let all = |entries: &[StyleEntry; LIST_LEVELS]| entries.map(|e| MdStyleRef::from_entry(&e));
        Self {
            bullet: shapes.bullet.as_ref().map(all),
            number: shapes.number.as_ref().map(all),
            unchecked: shapes.unchecked.as_ref().map(all),
            checked: shapes.checked.as_ref().map(all),
            continuation: all(&shapes.continuation),
            code_continuation: all(&shapes.code_continuation),
            text_margin: shapes.continuation.map(|e| {
                registry.para_shape(e.para_shape_id).expect("derived para shape").indent_left
            }),
            plain_fallback: MdStyleRef::from_entry(&shapes.plain_fallback),
            number_entries: shapes.number,
        }
    }
}

/// Resolved markdown mapping based on a blueprint template.
#[derive(Debug, Clone)]
pub struct MdMapping {
    pub warnings: Vec<crate::MdWarning>,
    /// Body text style.
    pub body: MdStyleRef,
    /// H1 style.
    pub heading1: MdStyleRef,
    /// H2 style.
    pub heading2: MdStyleRef,
    /// H3 style.
    pub heading3: MdStyleRef,
    /// H4 style.
    pub heading4: MdStyleRef,
    /// H5 style.
    pub heading5: MdStyleRef,
    /// H6 style.
    pub heading6: MdStyleRef,
    /// Code style.
    pub code: MdStyleRef,
    /// Blockquote style.
    pub blockquote: MdStyleRef,
    /// List item style.
    pub list_item: MdStyleRef,
    /// List item, continuation and code-continuation styles by level.
    pub lists: MdListStyles,
    /// Selected footnote text identity and actual shapes.
    pub(crate) footnote: MdStyleRef,
    pub(crate) note_mapping: MarkdownMapping,
    /// Selected endnote text identity and actual shapes.
    pub(crate) endnote: MdStyleRef,
    /// Page settings used when creating sections.
    pub page_settings: PageSettings,
}

impl MdMapping {
    /// Returns the heading style for a heading level.
    pub fn heading(&self, level: u32) -> MdStyleRef {
        match level {
            1 => self.heading1,
            2 => self.heading2,
            3 => self.heading3,
            4 => self.heading4,
            5 => self.heading5,
            6.. => self.heading6,
            0 => self.body,
        }
    }

    /// The style of a list item's first paragraph at `level` (0 to 9): a
    /// task item's (`checked` is `Some`) or its kind's, `None` when the
    /// template defines no list of that kind.
    pub fn list_item_style(
        &self,
        kind: ListItemKind,
        checked: Option<bool>,
        level: u8,
    ) -> Option<MdStyleRef> {
        let shapes = match (checked, kind) {
            (Some(true), _) => self.lists.checked,
            (Some(false), _) => self.lists.unchecked,
            (None, ListItemKind::Bullet) => self.lists.bullet,
            (None, ListItemKind::Number) => self.lists.number,
        };
        shapes.map(|levels| levels[usize::from(level.min(ParagraphListRef::MAX_LEVEL))])
    }

    /// Returns where the text of an item at the given nesting level starts.
    pub fn list_text_margin(&self, level: u8) -> HwpUnit {
        self.lists.text_margin[usize::from(level.min(ParagraphListRef::MAX_LEVEL))]
    }

    /// Returns the continuation-paragraph style for the given nesting level.
    pub fn list_continuation(&self, level: u8) -> MdStyleRef {
        self.lists.continuation[usize::from(level.min(ParagraphListRef::MAX_LEVEL))]
    }

    /// The style of a code block a list item at `level` holds.
    pub fn code_continuation(&self, level: u8) -> MdStyleRef {
        self.lists.code_continuation[usize::from(level.min(ParagraphListRef::MAX_LEVEL))]
    }

    /// Returns the continuation nesting level for the para shape, if it is one
    /// of the markdown-generated continuation paragraph shapes.
    pub fn continuation_level(&self, para_shape_id: ParaShapeIndex) -> Option<u8> {
        level_of(&self.lists.continuation, para_shape_id)
    }

    /// The level of the list item whose code block has this para shape.
    pub fn code_continuation_level(&self, para_shape_id: ParaShapeIndex) -> Option<u8> {
        level_of(&self.lists.code_continuation, para_shape_id)
    }

    /// Classifies paragraph shape IDs for markdown encoding.
    pub fn classify_para_shape(&self, para_shape_id: ParaShapeIndex) -> ParagraphKind {
        if para_shape_id == self.heading1.para_shape_id {
            return ParagraphKind::Heading(1);
        }
        if para_shape_id == self.heading2.para_shape_id {
            return ParagraphKind::Heading(2);
        }
        if para_shape_id == self.heading3.para_shape_id {
            return ParagraphKind::Heading(3);
        }
        if para_shape_id == self.heading4.para_shape_id {
            return ParagraphKind::Heading(4);
        }
        if para_shape_id == self.heading5.para_shape_id {
            return ParagraphKind::Heading(5);
        }
        if para_shape_id == self.heading6.para_shape_id {
            return ParagraphKind::Heading(6);
        }
        if para_shape_id == self.code.para_shape_id {
            return ParagraphKind::Code;
        }
        if para_shape_id == self.blockquote.para_shape_id {
            return ParagraphKind::BlockQuote;
        }
        if para_shape_id == self.list_item.para_shape_id {
            return ParagraphKind::ListItem;
        }
        if let Some(level) = self.continuation_level(para_shape_id) {
            return ParagraphKind::ListContinuation(level);
        }
        ParagraphKind::Body
    }
}

fn level_of(levels: &[MdStyleRef; LIST_LEVELS], para_shape_id: ParaShapeIndex) -> Option<u8> {
    levels.iter().position(|s| s.para_shape_id == para_shape_id).map(|level| level as u8)
}

/// Paragraph semantic classification used by encoders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParagraphKind {
    /// Body paragraph.
    Body,
    /// Heading paragraph with depth level.
    Heading(u8),
    /// Code block paragraph.
    Code,
    /// Blockquote paragraph.
    BlockQuote,
    /// List item paragraph.
    ListItem,
    /// Continuation paragraph within a list item.
    ListContinuation(u8),
}

/// Resolves template inheritance and compiles markdown mapping style indices.
///
/// Returns the mapping **and** the [`StyleRegistry`] so callers can pass it
/// downstream (e.g. to the HWPX encoder) without re-resolving the template.
pub fn resolve_mapping(template: &Template) -> MdResult<(MdMapping, StyleRegistry)> {
    let resolved = resolve_template_with_builtins(template)?;
    let mut registry = StyleRegistry::from_template(&resolved)?;
    let names = resolved.markdown_mapping.as_ref().expect("resolved mapping");
    let (heading_shapes, conflicts) = apply_markdown_heading_levels(&mut registry, names)?;
    let lookup = |name: &Option<String>| {
        MdStyleRef::from_entry(
            registry.get_style(name.as_deref().expect("resolved name")).expect("validated name"),
        )
    };
    let body = lookup(&names.body);
    let code = lookup(&names.code);
    let blockquote = lookup(&names.blockquote);
    let list_item = lookup(&names.list_item);
    let [heading1, heading2, heading3, heading4, heading5, heading6] = [
        &names.heading1,
        &names.heading2,
        &names.heading3,
        &names.heading4,
        &names.heading5,
        &names.heading6,
    ]
    .map(lookup);
    let [heading1, heading2, heading3, heading4, heading5, heading6] =
        std::array::from_fn::<_, 6, _>(|i| MdStyleRef {
            para_shape_id: heading_shapes[i],
            ..[heading1, heading2, heading3, heading4, heading5, heading6][i]
        });
    let shapes = apply_markdown_list_levels(&mut registry, names)?;
    let lists = MdListStyles::from_shapes(&shapes, &registry);
    let mut note_styles = [body; 2];
    note_styles[0] = derive_note_style(&mut registry, names, "footnote", "body", body)?;
    note_styles[1] = derive_note_style(&mut registry, names, "endnote", "body", body)?;

    let page_settings = resolved
        .page
        .as_ref()
        .map(hwpforge_blueprint::template::PageStyle::to_page_settings)
        .unwrap_or_default();

    Ok((
        MdMapping {
            warnings: conflicts
                .into_iter()
                .map(|(level, style_name)| crate::MdWarning::HeadingListConflict {
                    level,
                    style_name,
                })
                .collect(),
            body,
            heading1,
            heading2,
            heading3,
            heading4,
            heading5,
            heading6,
            code,
            blockquote,
            list_item,
            lists,
            footnote: note_styles[0],
            note_mapping: names.clone(),
            endnote: note_styles[1],
            page_settings,
        },
        registry,
    ))
}

pub(crate) fn derive_note_style(
    registry: &mut StyleRegistry,
    names: &MarkdownMapping,
    note_role: &str,
    block_role: &str,
    block: MdStyleRef,
) -> MdResult<MdStyleRef> {
    let actual = block.as_entry(registry)?;
    let derived = derive_markdown_note_style(registry, names, note_role, block_role, actual)?;
    Ok(MdStyleRef::from_entry(&derived))
}

fn resolve_template_with_builtins(template: &Template) -> MdResult<Template> {
    if template.meta.extends.is_none() {
        return Ok(resolve_template(template, &HashMap::new())?);
    }

    struct Builtins {
        slots: HashMap<String, Template>,
        user: String,
    }
    impl TemplateProvider for Builtins {
        fn get_template(&self, name: &str) -> Option<&Template> {
            self.slots.get(name)
        }
        fn is_builtin_template(&self, name: &str) -> bool {
            name != self.user && self.slots.contains_key(name)
        }
    }
    let mut provider = HashMap::new();
    let default_template = builtin_default()?;
    provider.insert(default_template.meta.name.clone(), default_template);

    let gov_template = builtin_gov_proposal()?;
    provider.insert(gov_template.meta.name.clone(), gov_template);

    provider.insert(template.meta.name.clone(), template.clone());

    let provider = Builtins { slots: provider, user: template.meta.name.clone() };
    match resolve_template(template, &provider) {
        Ok(t) => Ok(t),
        Err(BlueprintError::TemplateNotFound { name }) => Err(MdError::TemplateResolution {
            detail: format!(
                "parent template '{name}' is not available in builtin resolver; pass a pre-resolved template"
            ),
        }),
        Err(err) => Err(err.into()),
    }
}

/// Guesses image format from file extension.
pub fn image_format_from_path(path: &str) -> ImageFormat {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".png") {
        ImageFormat::Png
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        ImageFormat::Jpeg
    } else if lower.ends_with(".gif") {
        ImageFormat::Gif
    } else if lower.ends_with(".bmp") {
        ImageFormat::Bmp
    } else if lower.ends_with(".wmf") {
        ImageFormat::Wmf
    } else if lower.ends_with(".emf") {
        ImageFormat::Emf
    } else {
        ImageFormat::Unknown(path.rsplit('.').next().unwrap_or("image").to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hwpforge_blueprint::builtins::{builtin_default, builtin_gov_proposal};

    #[test]
    fn resolve_default_template_mapping() {
        let template = builtin_default().unwrap();
        let (mapping, registry) = resolve_mapping(&template).unwrap();

        // IndexMap preserves YAML declaration order: body=0, heading1=1, heading2=2, ...
        assert_eq!(mapping.body.char_shape_id.get(), 0);
        assert_eq!(mapping.heading1.char_shape_id.get(), 1);
        assert_eq!(mapping.heading2.char_shape_id.get(), 2);
        assert!(registry.font_count() > 0);
    }

    #[test]
    fn resolve_gov_template_via_builtin_inheritance() {
        let template = builtin_gov_proposal().unwrap();
        let (mapping, _registry) = resolve_mapping(&template).unwrap();
        assert!(mapping.heading1.char_shape_id.get() > 0);
        assert!(mapping.page_settings.margin_left.to_mm() >= 29.9);
    }

    #[test]
    fn unknown_parent_requires_pre_resolved_template() {
        let mut template = builtin_default().unwrap();
        template.meta.extends = Some("custom_parent".to_string());

        let err = resolve_mapping(&template).unwrap_err();
        match err {
            MdError::TemplateResolution { detail } => {
                assert!(detail.contains("custom_parent"));
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn classify_heading_shape() {
        let template = builtin_default().unwrap();
        let (mapping, _registry) = resolve_mapping(&template).unwrap();
        assert_eq!(
            mapping.classify_para_shape(mapping.heading2.para_shape_id),
            ParagraphKind::Heading(2)
        );
    }

    #[test]
    fn image_format_guessing() {
        assert_eq!(image_format_from_path("a.png"), ImageFormat::Png);
        assert_eq!(image_format_from_path("a.jpeg"), ImageFormat::Jpeg);
        assert_eq!(
            image_format_from_path("a.unknown"),
            ImageFormat::Unknown("unknown".to_string())
        );
    }
    // 이것을 실패시키는 것: 두 기본형 도우미 호출 중 해당 한 줄 삭제, 목록보다 먼저 보충.
    #[test]
    fn mapping_supplies_both_note_slots_after_existing_styles() {
        let (mapping, registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
        assert_eq!(
            (registry.style_count(), registry.char_shape_count(), registry.para_shape_count()),
            (35, 13, 77)
        );
        assert_eq!(
            (
                mapping.footnote.style_ref.get(),
                mapping.footnote.char_shape_id.get(),
                mapping.footnote.para_shape_id.get()
            ),
            (33, 12, 76)
        );
        assert_eq!(
            (
                mapping.endnote.style_ref.get(),
                mapping.endnote.char_shape_id.get(),
                mapping.endnote.para_shape_id.get()
            ),
            (34, 12, 76)
        );
        for (name, expected) in [
            ("body", (0, 0, 0, 0)),
            ("heading1", (1, 1, 12, 0)),
            ("code", (4, 4, 4, 1)),
            ("__hwpforge_md_list_plain", (32, 6, 75, 0)),
            ("footnote", (33, 12, 76, 0)),
            ("endnote", (34, 12, 76, 0)),
        ] {
            let entry = registry.get_style(name).unwrap();
            assert_eq!(
                (
                    entry.style_ref().get(),
                    entry.char_shape_id.get(),
                    entry.para_shape_id.get(),
                    entry.font_id.get()
                ),
                expected
            );
        }
        assert_eq!(registry.get_style("__hwpforge_md_footnote"), None);
        assert_eq!(registry.get_style("__hwpforge_md_endnote"), None);
        let decoded =
            crate::MdDecoder::decode("본문[^a]\n\n[^a]: **강조**", &builtin_default().unwrap())
                .unwrap();
        assert_eq!(
            (
                decoded.style_registry.style_count(),
                decoded.style_registry.char_shape_count(),
                decoded.style_registry.para_shape_count()
            ),
            (35, 14, 77)
        );
    }

    fn note_template() -> Template {
        Template::from_yaml(concat!(
            "meta: {name: mapped_notes}\n",
            "styles:\n",
            "  body: {char_shape: {font: Arial, size: 12pt}}\n",
            "  heading: {char_shape: {font: D2Coding, size: 20pt, bold: true}}\n",
            "  note_text:\n",
            "    char_shape: {font: Arial, size: 9pt}\n",
            "    para_shape: {indent: {left: 7pt, first_line: -6.55pt}}\n",
            "markdown_mapping:\n",
            "  footnote: note_text\n",
            "  endnote: note_text\n",
            "  heading1: body\n",
            "  heading2: body\n",
            "  heading3: body\n",
            "  heading4: body\n",
            "  heading5: body\n",
            "  heading6: body\n",
        ))
        .unwrap()
    }

    // 이것을 실패시키는 것: 실제 글자 ID 대입 삭제, 실제 문단 ID를 원래 항목 ID로 대체.
    #[test]
    fn note_helper_uses_actual_heading_shape_and_character_ids() {
        let input = note_template();
        let names = resolve_template_with_builtins(&input).unwrap().markdown_mapping.unwrap();
        let (mapping, mut registry) = resolve_mapping(&input).unwrap();
        let mut actual = mapping.heading(1);
        actual.char_shape_id = registry.get_style("heading").unwrap().char_shape_id;
        let result =
            derive_note_style(&mut registry, &names, "footnote", "heading", actual).unwrap();
        assert_eq!(result.style_ref.get(), 2);
        assert_eq!((result.char_shape_id.get(), result.para_shape_id.get()), (3, 30));
        assert_eq!(registry.char_shape(result.char_shape_id).unwrap().font, "D2Coding");
        assert_eq!(registry.char_shape(result.char_shape_id).unwrap().size.as_i32(), 900);
        assert_eq!(
            registry.para_shape(result.para_shape_id).unwrap().list,
            Some(ParagraphListRef::Outline { level: 0 })
        );
    }

    // 이것을 실패시키는 것: 연속 원본의 실제 글자·문단 ID 대입 삭제, 본문 여백 사용.
    #[test]
    fn note_helper_uses_the_mapping_continuation_identity_and_actual_shapes() {
        let input = note_template();
        let names = resolve_template_with_builtins(&input).unwrap().markdown_mapping.unwrap();
        let (mapping, mut registry) = resolve_mapping(&input).unwrap();
        let mut actual = mapping.list_continuation(1);
        actual.char_shape_id = registry.get_style("heading").unwrap().char_shape_id;
        // An actual list-continuation character shape is deliberately different
        // from its entry; the list role still keeps the note character shape.
        let entry = actual.as_entry(&registry).unwrap();
        assert_eq!(
            (entry.char_shape_id.get(), entry.para_shape_id.get(), entry.font_id.get()),
            (1, 11, 1)
        );
        let result =
            derive_note_style(&mut registry, &names, "footnote", "list_continuation", actual)
                .unwrap();
        assert_eq!(result.style_ref.get(), 24);
        assert_eq!((result.char_shape_id.get(), result.para_shape_id.get()), (2, 30));
        let para = registry.para_shape(result.para_shape_id).unwrap();
        assert_eq!(
            (para.indent_left.as_i32(), para.indent_first_line.as_i32(), para.list),
            (2700, 0, None)
        );
        assert_eq!(registry.char_shape(result.char_shape_id).unwrap().size.as_i32(), 900);
        assert_eq!(
            registry
                .style_entries()
                .iter()
                .find(|(_, e)| e.style_ref() == result.style_ref)
                .unwrap()
                .0,
            "__hwpforge_md_footnote_list_continuation_level_1"
        );
    }
    // 이것을 실패시키는 것: 실제 ID 운반 대입 삭제, 재시작 번호를 등록 원본 번호로 되돌림.
    #[test]
    fn note_helper_uses_the_actual_numbering_group_at_level_one() {
        let mut input = builtin_default().unwrap();
        input.styles.insert("footnote".into(), note_template().styles["note_text"].clone());
        let names = resolve_template_with_builtins(&input).unwrap().markdown_mapping.unwrap();
        let decoded =
            crate::MdDecoder::decode("1. first\n\nseparator\n\n- outer\n  1. target", &input)
                .unwrap();
        let paragraph = decoded.document.sections()[0]
            .paragraphs
            .iter()
            .find(|p| p.text_content() == "target")
            .unwrap();
        let actual = MdStyleRef {
            style_ref: paragraph.style_ref.unwrap(),
            para_shape_id: paragraph.para_shape_id,
            char_shape_id: decoded.style_registry.get_style("code").unwrap().char_shape_id,
        };
        let mut registry = decoded.style_registry;
        let transported = actual.as_entry(&registry).unwrap();
        assert_eq!(
            (
                transported.char_shape_id.get(),
                transported.para_shape_id.get(),
                transported.font_id.get()
            ),
            (4, 78, 1)
        );
        let result =
            derive_note_style(&mut registry, &names, "footnote", "list_item", actual).unwrap();
        assert_eq!(
            (result.style_ref.get(), result.char_shape_id.get(), result.para_shape_id.get()),
            (12, 12, 87)
        );
        let para = registry.para_shape(result.para_shape_id).unwrap();
        assert_eq!(
            para.list,
            Some(ParagraphListRef::Number {
                numbering_id: hwpforge_foundation::NumberingIndex::new(2),
                level: 1
            })
        );
        assert_eq!((para.indent_left.as_i32(), para.indent_first_line.as_i32()), (700, 0));
        assert_eq!(registry.char_shape(result.char_shape_id).unwrap().size.as_i32(), 900);
    }

    // 이것을 실패시키는 것: as_entry의 없는 정체·실제 글자·문단을 기본 항목으로 대체.
    #[test]
    fn actual_entry_transport_rejects_missing_identity_and_shapes() {
        let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
        for (actual, expected) in [
            (MdStyleRef { style_ref: StyleRef::new(999), ..mapping.body }, "style_ref"),
            (MdStyleRef { char_shape_id: CharShapeIndex::new(999), ..mapping.body }, "char_shape"),
            (MdStyleRef { para_shape_id: ParaShapeIndex::new(999), ..mapping.body }, "para_shape"),
        ] {
            let error = actual.as_entry(&registry).unwrap_err();
            assert!(
                matches!(error, BlueprintError::StyleResolution {field, ..} if field == expected)
            );
        }
        registry.char_shapes[mapping.body.char_shape_id.get()].font = "MissingFont".into();
        let error = mapping.body.as_entry(&registry).unwrap_err();
        assert!(
            matches!(error, BlueprintError::StyleResolution {field, ..} if field == "char_shape")
        );
    }
}
