//! Note defaults and role derivation from resolved registry shapes.
use super::{list_shape, named, role, LIST_MARKER_WIDTH_PT};
use crate::{
    error::{BlueprintError, BlueprintResult},
    registry::{StyleEntry, StyleRegistry},
    style::{CharShape, ParaShape},
    template::MarkdownMapping,
};
use hwpforge_foundation::{CharShapeIndex, FontIndex, HwpUnit, LineSpacingType};

fn invalid(name: &str, field: &str) -> BlueprintError {
    BlueprintError::StyleResolution { style_name: name.into(), field: field.into() }
}

fn actual_shapes(
    registry: &StyleRegistry,
    entry: StyleEntry,
) -> BlueprintResult<(CharShape, ParaShape)> {
    if !registry
        .style_entries()
        .values()
        .any(|registered| registered.style_ref() == entry.style_ref())
    {
        return Err(invalid("note", "style_ref"));
    }
    let character = registry
        .char_shape(entry.char_shape_id)
        .ok_or_else(|| invalid("note", "char_shape"))?
        .clone();
    let paragraph = registry
        .para_shape(entry.para_shape_id)
        .ok_or_else(|| invalid("note", "para_shape"))?
        .clone();
    Ok((character, paragraph))
}

fn font_index(registry: &StyleRegistry, character: &CharShape) -> BlueprintResult<FontIndex> {
    registry
        .fonts
        .iter()
        .position(|font| font.as_str() == character.font)
        .map(FontIndex::new)
        .ok_or_else(|| invalid("note", "char_shape"))
}

fn validate_note_mapping(
    registry: &StyleRegistry,
    mapped: &Option<String>,
    note_role: &str,
) -> BlueprintResult<()> {
    if let Some(name) = mapped {
        if registry.get_style(name).is_none() {
            return Err(BlueprintError::InvalidMappingReference {
                mapping_field: note_role.into(),
                style_name: name.clone(),
            });
        }
    }
    Ok(())
}

fn note_base(
    registry: &mut StyleRegistry,
    names: &MarkdownMapping,
    note_role: &str,
) -> BlueprintResult<StyleEntry> {
    let (mapped, reserved) = if note_role == "footnote" {
        (&names.footnote, super::FOOTNOTE_STYLE_NAME)
    } else {
        (&names.endnote, super::ENDNOTE_STYLE_NAME)
    };
    validate_note_mapping(registry, mapped, note_role)?;
    if let Some(entry) = mapped.as_deref().and_then(|name| registry.get_style(name)) {
        return Ok(*entry);
    }
    for name in [note_role, reserved] {
        if let Some(entry) = registry.get_style(name) {
            return Ok(*entry);
        }
    }
    let parent = if note_role == "footnote" {
        role(registry, "body", &names.body)?.0
    } else {
        note_base(registry, names, "footnote")?
    };
    let (mut character, mut paragraph) = actual_shapes(registry, parent)?;
    let font_id = font_index(registry, &character)?;
    let char_shape_id;
    let para_shape_id;
    if note_role == "footnote" {
        character.size = HwpUnit::new(900)?;
        paragraph.indent_first_line = HwpUnit::new(-655)?;
        paragraph.line_spacing_type = LineSpacingType::Percentage;
        paragraph.line_spacing_value = 130.0;
        paragraph.list = None;
        // Keep the first automatic pair at the end, even when equal shapes exist.
        char_shape_id = CharShapeIndex::new(registry.char_shapes.len());
        registry.char_shapes.push(character);
        para_shape_id = hwpforge_foundation::ParaShapeIndex::new(registry.para_shapes.len());
        registry.para_shapes.push(paragraph);
    } else {
        char_shape_id = parent.char_shape_id;
        para_shape_id = if paragraph.list.is_some() {
            paragraph.list = None;
            list_shape(registry, paragraph)
        } else {
            parent.para_shape_id
        };
    }
    registry.register_style(note_role.into(), char_shape_id, para_shape_id, font_id)?;
    Ok(*registry.get_style(note_role).ok_or_else(|| invalid(note_role, "style_ref"))?)
}

/// Combines an actual Markdown block shape with a selected footnote or endnote style.
///
/// `note_role` is `footnote` or `endnote`. `block_role` is `body`, `heading`,
/// `blockquote`, `code`, `list_item`, `list_plain`, `list_continuation` or
/// `code_continuation`. The input entry carries both registered identity and
/// actual shape IDs, including heading and restarted numbering shapes.
/// Missing note defaults are registered after existing entries. Ordinary blocks
/// retain the note identity and size. Quotes and continuations use named styles,
/// registered lazily; an existing entry with the same name is kept.
/// This API does not change which blocks Markdown note definitions accept.
///
/// # Examples
///
/// Preserve the actual paragraph shape returned by heading role application.
///
/// ```
/// use hwpforge_blueprint::error::BlueprintError;
/// use hwpforge_blueprint::markdown::{
///     apply_markdown_heading_levels, derive_markdown_note_style, resolve_markdown_style_names,
/// };
/// use hwpforge_blueprint::registry::StyleRegistry;
/// use hwpforge_blueprint::template::Template;
/// use hwpforge_core::ParagraphListRef;
///
/// let template = Template::from_yaml(
///     "meta: {name: notes}\nstyles:\n  body: {char_shape: {font: Arial, size: 12pt}}\n  heading1: {char_shape: {font: Arial, size: 16pt, bold: true}}\n",
/// )?;
/// let names = resolve_markdown_style_names(&template)?;
/// let mut registry = StyleRegistry::from_template(&template)?;
/// let (headings, _) = apply_markdown_heading_levels(&mut registry, &names)?;
/// let mut actual = *registry.get_style("heading1").unwrap();
/// actual.para_shape_id = headings[0];
/// let note = derive_markdown_note_style(&mut registry, &names, "footnote", "heading", actual)?;
/// assert_eq!(registry.char_shape(note.char_shape_id).unwrap().size.as_i32(), 900);
/// assert!(registry.char_shape(note.char_shape_id).unwrap().bold);
/// assert_eq!(
///     registry.para_shape(note.para_shape_id).unwrap().list,
///     Some(ParagraphListRef::Outline { level: 0 }),
/// );
/// # Ok::<(), BlueprintError>(())
/// ```
///
/// # Errors
/// Returns E3010 for an unknown explicit note mapping and E3006 for invalid roles,
/// identity, shape references or continuation identity/list semantics.
pub fn derive_markdown_note_style(
    registry: &mut StyleRegistry,
    names: &MarkdownMapping,
    note_role: &str,
    block_role: &str,
    block_style: StyleEntry,
) -> BlueprintResult<StyleEntry> {
    if !matches!(note_role, "footnote" | "endnote") {
        return Err(invalid(note_role, "note_role"));
    }
    if !matches!(
        block_role,
        "body"
            | "heading"
            | "blockquote"
            | "code"
            | "list_item"
            | "list_plain"
            | "list_continuation"
            | "code_continuation"
    ) {
        return Err(invalid(block_role, "block_role"));
    }
    let (block_char, block_para) = actual_shapes(registry, block_style)?;
    let mut note = note_base(registry, names, note_role)?;
    let (mut character, mut paragraph) = actual_shapes(registry, note)?;
    note.font_id = font_index(registry, &character)?;
    note.next_style = None;
    if block_role == "body" {
        return Ok(note);
    }
    let body = role(registry, "body", &names.body)?.0;
    let (body_char, body_para) = actual_shapes(registry, body)?;
    if matches!(block_role, "heading" | "blockquote" | "code" | "code_continuation") {
        overlay_shapes(
            &body_char,
            block_char,
            &mut character,
            &body_para,
            block_para.clone(),
            &mut paragraph,
        )?;
    }
    let named_style = match block_role {
        "blockquote" => Some(format!("__hwpforge_md_{note_role}_blockquote")),
        "heading" => {
            paragraph.list = block_para.list;
            None
        }
        "list_item" => {
            paragraph.list = block_para.list;
            paragraph.indent_first_line = HwpUnit::ZERO;
            None
        }
        "list_plain" => {
            paragraph.list = None;
            None
        }
        "list_continuation" | "code_continuation" => {
            let name = registry
                .style_entries()
                .iter()
                .find(|(_, entry)| entry.style_ref() == block_style.style_ref())
                .map(|(name, _)| name.as_str())
                .ok_or_else(|| invalid("note", "style_ref"))?;
            let parser = if block_role == "list_continuation" {
                super::parse_list_continuation_style_name
            } else {
                super::parse_code_continuation_style_name
            };
            let level = parser(name, None).ok_or_else(|| invalid(name, "continuation_style"))?;
            if block_para.list.is_some() {
                return Err(invalid(name, "continuation_style"));
            }
            let producer = if block_role == "list_continuation" {
                super::list_continuation_style_name
            } else {
                super::code_continuation_style_name
            };
            let name = producer(level, Some(note_role))?;
            let note_para = registry
                .para_shape(note.para_shape_id)
                .ok_or_else(|| invalid(note_role, "para_shape"))?;
            paragraph.indent_left = note_para.indent_left + HwpUnit::from_pt(LIST_MARKER_WIDTH_PT)?;
            paragraph.indent_first_line = HwpUnit::ZERO;
            paragraph.list = None;
            Some(name)
        }
        _ => None,
    };
    let mut entry = note;
    entry.font_id = font_index(registry, &character)?;
    entry.char_shape_id =
        if let Some(index) = registry.char_shapes.iter().position(|shape| *shape == character) {
            CharShapeIndex::new(index)
        } else {
            let id = CharShapeIndex::new(registry.char_shapes.len());
            registry.char_shapes.push(character);
            id
        };
    if let Some(name) = named_style {
        return named(registry, name, entry, paragraph);
    }
    entry.para_shape_id = list_shape(registry, paragraph);
    Ok(entry)
}

fn overlay_shapes(
    body_char: &CharShape,
    block_char: CharShape,
    character: &mut CharShape,
    body_para: &ParaShape,
    block_para: ParaShape,
    paragraph: &mut ParaShape,
) -> BlueprintResult<()> {
    macro_rules! overlay {
        ($body:ident, $block:ident, $target:ident; $($field:ident),+ $(,)?) => {
            $(if $block.$field != $body.$field { $target.$field = $block.$field; })+
        };
    }
    overlay!(body_char, block_char, character;
        font, bold, italic, color, underline_type, underline_shape, underline_color,
        strikeout_shape, strikeout_color, outline, emboss, engrave, vertical_position,
        shade_color, emphasis, ratio, spacing, rel_sz, offset, use_kerning, use_font_space,
        char_border_fill_id,
    );
    if block_char.shadow.kind() != body_char.shadow.kind() {
        character.shadow = character.shadow.with_kind(block_char.shadow.kind());
    }
    if block_char.shadow.color() != body_char.shadow.color() {
        character.shadow = character.shadow.with_color(block_char.shadow.color())?;
    }
    if block_char.shadow.offset_x() != body_char.shadow.offset_x() {
        character.shadow =
            character.shadow.with_offset(block_char.shadow.offset_x(), character.shadow.offset_y());
    }
    if block_char.shadow.offset_y() != body_char.shadow.offset_y() {
        character.shadow =
            character.shadow.with_offset(character.shadow.offset_x(), block_char.shadow.offset_y());
    }
    overlay!(body_para, block_para, paragraph;
        alignment, line_spacing_type, line_spacing_value, space_before, space_after,
        indent_left, indent_right, indent_first_line, break_type, keep_with_next,
        keep_lines_together, widow_orphan, border_fill_id, tab_def_id, list,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        inheritance::resolve_template,
        markdown::{
            apply_markdown_list_levels, resolve_markdown_style_names, restart_markdown_numbering,
        },
        template::Template,
    };
    use hwpforge_core::ParagraphListRef;
    use hwpforge_foundation::{
        Alignment, BulletIndex, Color, NumberingIndex, ParaShapeIndex, ShadowOffset, ShadowType,
        StyleRef,
    };
    use std::collections::HashMap;

    fn template(extra: &str) -> Template {
        Template::from_yaml(&format!(
            concat!(
                "meta: {{name: notes}}\n",
                "styles:\n",
                "  decoy:\n",
                "    char_shape: {{font: Times, size: 20pt}}\n",
                "  body:\n",
                "    char_shape: {{font: Arial, size: 12pt}}\n",
                "    para_shape:\n",
                "      indent: {{left: 7pt, right: 3pt}}\n",
                "      spacing: {{after: 2pt}}\n",
                "{extra}",
            ),
            extra = extra
        ))
        .unwrap()
    }
    fn registry(input: &Template) -> (StyleRegistry, MarkdownMapping) {
        (StyleRegistry::from_template(input).unwrap(), resolve_markdown_style_names(input).unwrap())
    }
    fn derive(
        registry: &mut StyleRegistry,
        names: &MarkdownMapping,
        note: &str,
        block: &str,
        entry: StyleEntry,
    ) -> StyleEntry {
        derive_markdown_note_style(registry, names, note, block, entry).unwrap()
    }
    fn counts(registry: &StyleRegistry) -> (usize, usize, usize) {
        (registry.style_count(), registry.char_shape_count(), registry.para_shape_count())
    }

    // 이것을 실패시키는 것: resolver가 자동 기본형을 일반 선언에 삽입.
    #[test]
    fn resolving_a_template_does_not_supply_note_defaults() {
        let input = Template::from_yaml(
            "meta: {name: notes}\nstyles:\n  body: {char_shape: {font: Arial, size: 12pt}}",
        )
        .unwrap();
        let resolved = resolve_template(&input, &HashMap::new()).unwrap();
        assert_eq!(resolved.styles.keys().map(String::as_str).collect::<Vec<_>>(), ["body"]);
    }

    // 이것을 실패시키는 것: from_template이 주석 스타일을 자동 등록.
    #[test]
    fn constructing_a_registry_does_not_supply_note_defaults() {
        let input = Template::from_yaml(
            "meta: {name: notes}\nstyles:\n  body: {char_shape: {font: Arial, size: 12pt}}",
        )
        .unwrap();
        let registry = StyleRegistry::from_template(&input).unwrap();
        assert_eq!(counts(&registry), (1, 1, 1));
        assert_eq!(registry.fonts.len(), 1);
        assert_eq!(registry.get_style("footnote"), None);
        assert_eq!(registry.get_style("endnote"), None);
    }

    // 이것을 실패시키는 것: 첫 항목·기본 모양을 부모로 선택, 세 기본값 또는 목록 제거 생략,
    // 자동 쌍 앞쪽 중복 제거, 자동 미주 재생성, 이미 등록한 기본형 조회 생략.
    #[test]
    fn automatic_notes_copy_the_selected_body_and_share_the_first_appended_pair() {
        let input = template("");
        let before = input.clone();
        let (mut registry, names) = registry(&input);
        registry.para_shapes[1].line_spacing_type = LineSpacingType::Fixed;
        registry.para_shapes[1].line_spacing_value = 1700.0;
        let original = registry.clone();
        let body = *registry.get_style("body").unwrap();
        let foot = derive(&mut registry, &names, "footnote", "body", body);
        let end = derive(&mut registry, &names, "endnote", "body", body);
        assert_eq!(counts(&registry), (4, 3, 3));
        assert_eq!((foot.style_ref().get(), end.style_ref().get()), (2, 3));
        assert_eq!(
            (foot.char_shape_id.get(), foot.para_shape_id.get(), foot.font_id.get()),
            (2, 2, 1)
        );
        assert_eq!(
            (end.char_shape_id.get(), end.para_shape_id.get(), end.font_id.get()),
            (2, 2, 1)
        );
        let character = registry.char_shape(foot.char_shape_id).unwrap();
        assert_eq!((character.font.as_str(), character.size.as_i32()), ("Arial", 900));
        let para = registry.para_shape(foot.para_shape_id).unwrap();
        assert_eq!(
            (para.indent_left.as_i32(), para.indent_right.as_i32(), para.space_after.as_i32()),
            (700, 300, 200)
        );
        assert_eq!(para.indent_first_line.as_i32(), -655);
        assert_eq!(
            (para.line_spacing_type, para.line_spacing_value),
            (LineSpacingType::Percentage, 130.0)
        );
        assert_eq!(para.list, None);
        assert_eq!(foot.next_style(), None);
        assert_eq!(registry.body_style(), Some(StyleRef::new(1)));
        assert_eq!(&registry.char_shapes[..2], &original.char_shapes);
        assert_eq!(&registry.para_shapes[..2], &original.para_shapes);
        assert_eq!(registry.style_entries().get_index(0), original.style_entries().get_index(0));
        assert_eq!(registry.style_entries().get_index(1), original.style_entries().get_index(1));
        for note in ["footnote", "endnote"] {
            derive(&mut registry, &names, note, "body", body);
        }
        assert_eq!(counts(&registry), (4, 3, 3));
        assert_eq!(input, before);
    }

    // 이것을 실패시키는 것: 자동 기본값 하나를 생략하거나 본문의 다른 모양을 버림.
    #[test]
    fn automatic_footnote_equals_an_explicit_inherited_declaration() {
        let input = template("");
        let (mut auto, names) = registry(&input);
        let body = *auto.get_style("body").unwrap();
        let note = derive(&mut auto, &names, "footnote", "body", body);
        let declared = template(concat!(
            "  footnote:\n",
            "    based_on: body\n",
            "    char_shape: {size: 9pt}\n",
            "    para_shape:\n",
            "      indent: {first_line: -6.55pt}\n",
            "      line_spacing: {spacing_type: Percentage, value: '130%'}\n",
        ));
        let explicit = StyleRegistry::from_template(&declared).unwrap();
        let expected = explicit.get_style("footnote").unwrap();
        assert_eq!(
            auto.char_shape(note.char_shape_id),
            explicit.char_shape(expected.char_shape_id)
        );
        assert_eq!(
            auto.para_shape(note.para_shape_id),
            explicit.para_shape(expected.para_shape_id)
        );
    }

    // 이것을 실패시키는 것: 자동 각주·미주의 list=None 생략 또는 사용자 선택에도 목록 제거.
    #[test]
    fn only_automatic_note_defaults_drop_lists_including_legacy_outlines() {
        for definition in ["list: {kind: outline, level: 1}", "heading_type: Outline"] {
            let mut input = template("");
            input.styles.get_mut("body").unwrap().para_shape =
                Some(serde_yaml::from_str(definition).unwrap());
            let (mut registry, names) = registry(&input);
            let body = *registry.get_style("body").unwrap();
            let note = derive(&mut registry, &names, "footnote", "body", body);
            assert_eq!(registry.para_shape(note.para_shape_id).unwrap().list, None);
        }
        let input = template("  footnote:\n    char_shape: {font: Arial, size: 11pt}\n    para_shape: {indent: {left: 11pt}, list: {kind: outline, level: 1}}\n");
        let (mut registry, names) = registry(&input);
        let body = *registry.get_style("body").unwrap();
        let foot = derive(&mut registry, &names, "footnote", "body", body);
        assert_eq!(
            registry.para_shape(foot.para_shape_id).unwrap().list,
            Some(ParagraphListRef::Outline { level: 1 })
        );
        let end = derive(&mut registry, &names, "endnote", "body", body);
        assert_eq!(registry.para_shape(end.para_shape_id).unwrap().list, None);
        assert_eq!(end.char_shape_id.get(), 2);
        assert_eq!(counts(&registry), (4, 3, 4));
    }

    // 이것을 실패시키는 것: 자동 미주를 본문에서 재생성, 미주에도 9pt 강제,
    // 목록 없는 미주에 새 모양 추가, 미주만 선언했을 때 각주 생성 생략.
    #[test]
    fn a_single_declared_note_controls_only_the_correct_automatic_default() {
        let input = template("  footnote:\n    char_shape: {font: Arial, size: 11pt}\n    para_shape:\n      indent: {first_line: -3pt}\n      line_spacing: {value: '145%'}\n");
        let (mut registry, names) = registry(&input);
        assert_eq!(counts(&registry), (3, 3, 3));
        let body = *registry.get_style("body").unwrap();
        let end = derive(&mut registry, &names, "endnote", "body", body);
        assert_eq!(counts(&registry), (4, 3, 3));
        assert_eq!((end.char_shape_id.get(), end.para_shape_id.get()), (2, 2));
        assert_eq!(registry.char_shape(end.char_shape_id).unwrap().size.as_i32(), 1100);
        let para = registry.para_shape(end.para_shape_id).unwrap();
        assert_eq!((para.indent_first_line.as_i32(), para.line_spacing_value), (-300, 145.0));
        let input = template("  endnote: {char_shape: {font: Arial, size: 18pt}}\n");
        let (mut registry, names) = self::registry(&input);
        let body = *registry.get_style("body").unwrap();
        let foot = derive(&mut registry, &names, "footnote", "body", body);
        let end = derive(&mut registry, &names, "endnote", "body", body);
        assert_eq!(counts(&registry), (4, 4, 4));
        assert_eq!((foot.char_shape_id.get(), foot.para_shape_id.get()), (3, 3));
        assert_eq!(registry.char_shape(foot.char_shape_id).unwrap().size.as_i32(), 900);
        assert_eq!(registry.char_shape(end.char_shape_id).unwrap().size.as_i32(), 1800);
    }

    fn changed_mapping_error(note: &str) {
        let (mut registry, mut names) = registry(&template(""));
        let body = *registry.get_style("body").unwrap();
        match note {
            "footnote" => names.footnote = Some("missing".into()),
            _ => names.endnote = Some("missing".into()),
        }
        let error =
            derive_markdown_note_style(&mut registry, &names, note, "body", body).unwrap_err();
        assert_eq!(error.blueprint_code().to_string(), "E3010");
        assert!(
            matches!(error, BlueprintError::InvalidMappingReference { mapping_field, style_name } if mapping_field == note && style_name == "missing")
        );
    }

    // 이것을 실패시키는 것: 파생 진입의 validate_note_mapping 호출 한 줄 삭제.
    #[test]
    fn note_derivation_validates_changed_footnote_mapping() {
        changed_mapping_error("footnote");
    }

    // 이것을 실패시키는 것: 파생 진입의 validate_note_mapping 호출 한 줄 삭제.
    #[test]
    fn note_derivation_validates_changed_endnote_mapping() {
        changed_mapping_error("endnote");
    }

    // 이것을 실패시키는 것: 잘못된 역할·정체·실제 모양을 기본형으로 대체하거나 검증 삭제.
    #[test]
    fn note_derivation_reports_roles_identity_and_actual_shape_errors() {
        let (mut registry, names) = registry(&template(""));
        let body = *registry.get_style("body").unwrap();
        for (note, block, field) in [
            ("memo", "body", "note_role"),
            ("", "body", "note_role"),
            ("footnote", "table", "block_role"),
        ] {
            let error =
                derive_markdown_note_style(&mut registry, &names, note, block, body).unwrap_err();
            assert_eq!(error.blueprint_code().to_string(), "E3006");
            assert!(
                matches!(error, BlueprintError::StyleResolution {field: actual, ..} if actual == field)
            );
        }
        for field in ["style_ref", "char_shape", "para_shape"] {
            let mut value = serde_json::to_value(body).unwrap();
            let key = match field {
                "char_shape" => "char_shape_id",
                "para_shape" => "para_shape_id",
                _ => "style_ref",
            };
            value[key] = serde_json::json!(999);
            let entry = serde_json::from_value(value).unwrap();
            let error =
                derive_markdown_note_style(&mut registry, &names, "footnote", "body", entry)
                    .unwrap_err();
            assert_eq!(error.blueprint_code().to_string(), "E3006");
            assert!(
                matches!(error, BlueprintError::StyleResolution {field: actual, ..} if actual == field)
            );
        }
    } // 이것을 실패시키는 것: 전달한 실제 글자·문단 대신 등록 항목 모양 조회,
      // 차이 없는 모양 덮기, 크기 덮기, false·0·None 차이 무시, 코드 글꼴 무시,
      // 인용 예약 이름 등록 생략.
    #[test]
    fn actual_block_differences_keep_note_size_and_unchanged_note_properties() {
        let mut input = template(concat!(
            "  code:\n",
            "    char_shape: {font: D2Coding, size: 20pt, bold: false}\n",
            "    para_shape: {spacing: {after: 0pt}}\n",
            "  footnote:\n",
            "    char_shape: {font: Arial, size: 11pt, bold: true, italic: true, color: '#123456'}\n",
            "    para_shape:\n",
            "      alignment: Center\n",
            "      spacing: {after: 4pt}\n",
            "      indent: {left: 9pt, right: 5pt, first_line: -3pt}\n",
        ));
        input.styles.get_mut("body").unwrap().char_shape.as_mut().unwrap().bold = Some(true);
        let (mut registry, names) = registry(&input);
        let mut block = *registry.get_style("body").unwrap();
        let code = *registry.get_style("code").unwrap();
        block.char_shape_id = code.char_shape_id;
        let mut para = registry.para_shape(code.para_shape_id).unwrap().clone();
        para.list = Some(ParagraphListRef::Outline { level: 0 });
        para.indent_right = HwpUnit::new(300).unwrap();
        block.para_shape_id = ParaShapeIndex::new(registry.para_shapes.len());
        registry.para_shapes.push(para);
        for role in ["heading", "blockquote", "code"] {
            let before = registry.style_count();
            let result = derive(&mut registry, &names, "footnote", role, block);
            assert_eq!(result.style_ref().get(), if role == "blockquote" { before } else { 3 });
            assert_eq!(result.next_style(), None);
            assert_eq!(result.font_id.get(), 2);
            let chars = registry.char_shape(result.char_shape_id).unwrap();
            assert_eq!(chars.font, "D2Coding");
            assert_eq!(chars.size.as_i32(), 1100);
            assert!(!chars.bold);
            assert!(chars.italic);
            assert_eq!(chars.color, Color::from_rgb(0x12, 0x34, 0x56));
            let para = registry.para_shape(result.para_shape_id).unwrap();
            assert_eq!(para.alignment, Alignment::Center);
            assert_eq!(para.indent_right.as_i32(), 500);
            assert_eq!(para.space_after.as_i32(), 0);
            assert_eq!(para.list, Some(ParagraphListRef::Outline { level: 0 }));
            assert_eq!(registry.style_count(), before + usize::from(role == "blockquote"));
            let counts_before = counts(&registry);
            assert_eq!(derive(&mut registry, &names, "footnote", role, block), result);
            assert_eq!(counts(&registry), counts_before);
            assert_eq!(registry.body_style(), Some(StyleRef::new(1)));
        }
    }

    // 이것을 실패시키는 것: 그림자를 통째로 덮거나 하위 필드의 차이 비교 생략.
    #[test]
    fn character_shadow_differences_are_applied_per_component() {
        let (mut registry, names) = registry(&template(concat!(
            "  footnote:\n",
            "    char_shape:\n",
            "      font: Arial\n",
            "      size: 11pt\n",
            "      shadow: {kind: continuous, color: '#123456', offset_x: -3, offset_y: -4}\n",
        )));
        let body = *registry.get_style("body").unwrap();
        for (component, expected_kind, expected_color, expected_x, expected_y) in [
            ("kind", ShadowType::Drop, Some(Color::from_rgb(0x12, 0x34, 0x56)), -3, -4),
            ("color", ShadowType::Continuous, None, -3, -4),
            ("x", ShadowType::Continuous, Some(Color::from_rgb(0x12, 0x34, 0x56)), 0, -4),
            ("y", ShadowType::Continuous, Some(Color::from_rgb(0x12, 0x34, 0x56)), -3, 0),
        ] {
            let mut actual = registry.char_shape(body.char_shape_id).unwrap().clone();
            actual.shadow = match component {
                "kind" => actual.shadow.with_kind(ShadowType::Drop),
                "color" => actual.shadow.with_color(None).unwrap(),
                "x" => actual
                    .shadow
                    .with_offset(ShadowOffset::new(0).unwrap(), actual.shadow.offset_y()),
                _ => actual
                    .shadow
                    .with_offset(actual.shadow.offset_x(), ShadowOffset::new(0).unwrap()),
            };
            let mut block = body;
            block.char_shape_id = CharShapeIndex::new(registry.char_shapes.len());
            registry.char_shapes.push(actual);
            let result = derive(&mut registry, &names, "footnote", "code", block);
            let shadow = registry.char_shape(result.char_shape_id).unwrap().shadow;
            assert_eq!(shadow.kind(), expected_kind);
            assert_eq!(shadow.color(), expected_color);
            assert_eq!(shadow.offset_x(), ShadowOffset::new(expected_x).unwrap());
            assert_eq!(shadow.offset_y(), ShadowOffset::new(expected_y).unwrap());
        }
    }

    fn listed() -> Template {
        let mut input = Template::from_yaml(
            r#"
meta: {name: lists}
numberings:
  - id: 1
    start: 1
    levels: [{start: 1, level: 1, text: '^1.', num_format: Digit, checkable: false}]
  - id: 2
    start: 1
    levels: [{start: 1, level: 1, text: '^1.', num_format: Digit, checkable: false}]
bullets:
  - id: 1
    bullet_char: '☐'
    checked_char: '☑'
    use_image: false
    para_head: {start: 1, level: 1, text: '', num_format: Digit, checkable: true}
styles:
  body: {char_shape: {font: Arial, size: 12pt}}
  list_item:
    char_shape: {font: Arial, size: 12pt}
    para_shape: {indent: {left: 30pt}}
  numbered_item:
    char_shape: {font: Arial, size: 12pt}
    para_shape: {list: {kind: number, numbering_id: 2, level: 0}}
  check_item:
    char_shape: {font: Arial, size: 12pt}
    para_shape: {list: {kind: check_bullet, bullet_id: 1, level: 0, checked: false}}
  code: {char_shape: {font: D2Coding, size: 10pt}}
  footnote:
    char_shape: {font: Arial, size: 9pt}
    para_shape:
      indent: {left: 7pt, first_line: -6.55pt}
      line_spacing: {value: '130%'}
"#,
        )
        .unwrap();
        for definition in &mut input.numberings {
            for level in 2..=10 {
                let mut head = definition.levels[0].clone();
                head.level = level;
                definition.levels.push(head);
            }
        }
        input
    }

    // 이것을 실패시키는 것: 재시작 번호·체크 상태 무시, 본문 여백 사용,
    // list_plain 첫 줄 0 강제 또는 사용자 주석 글자 모양을 목록 모양으로 덮기.
    #[test]
    fn note_lists_preserve_actual_restarted_references_and_plain_indentation() {
        let input = listed();
        let (mut registry, names) = registry(&input);
        let lists = apply_markdown_list_levels(&mut registry, &names).unwrap();
        let restarted =
            restart_markdown_numbering(&mut registry, &lists.number.unwrap(), 1).unwrap();
        for (entry, list) in [
            (
                restarted[1],
                Some(ParagraphListRef::Number { numbering_id: NumberingIndex::new(2), level: 1 }),
            ),
            (
                lists.checked.unwrap()[1],
                Some(ParagraphListRef::CheckBullet {
                    bullet_id: BulletIndex::new(0),
                    level: 1,
                    checked: true,
                }),
            ),
        ] {
            let result = derive(&mut registry, &names, "footnote", "list_item", entry);
            let para = registry.para_shape(result.para_shape_id).unwrap();
            assert_eq!(para.list, list);
            assert_eq!(
                (
                    para.indent_left.as_i32(),
                    para.indent_first_line.as_i32(),
                    para.line_spacing_value
                ),
                (700, 0, 130.0)
            );
            assert_eq!(registry.char_shape(result.char_shape_id).unwrap().size.as_i32(), 900);
            assert_eq!(result.style_ref().get(), 5);
        }
        let note_para = registry.get_style("footnote").unwrap().para_shape_id;
        registry.para_shapes[note_para.get()].list = Some(ParagraphListRef::Outline { level: 0 });
        let result = derive(&mut registry, &names, "footnote", "list_plain", lists.plain_fallback);
        let para = registry.para_shape(result.para_shape_id).unwrap();
        assert_eq!(para.list, None);
        assert_eq!(para.indent_first_line.as_i32(), -655);
    }

    // 이것을 실패시키는 것: 지연 등록 대신 선등록, 전용 문단 모양 중복 제거,
    // 기존 이름 조회 생략, 연속 여백·첫 줄·목록 제거 생략 또는 코드 차이 생략.
    #[test]
    fn note_continuations_are_named_lazily_dedicated_and_reused() {
        let (mut registry, names) = registry(&listed());
        let foot_para = registry.get_style("footnote").unwrap().para_shape_id;
        registry.para_shapes[foot_para.get()].list = Some(ParagraphListRef::Outline { level: 0 });
        let lists = apply_markdown_list_levels(&mut registry, &names).unwrap();
        for (note, block, original, name, font) in [
            (
                "footnote",
                "list_continuation",
                lists.continuation[1],
                "__hwpforge_md_footnote_list_continuation_level_1",
                "Arial",
            ),
            (
                "endnote",
                "code_continuation",
                lists.code_continuation[1],
                "__hwpforge_md_endnote_code_continuation_level_1",
                "D2Coding",
            ),
        ] {
            let body = *registry.get_style("body").unwrap();
            derive(&mut registry, &names, note, "body", body);
            assert_eq!(registry.get_style(name), None);
            let mut equal = registry
                .para_shape(registry.get_style(note).unwrap().para_shape_id)
                .unwrap()
                .clone();
            equal.list = None;
            equal.indent_left = HwpUnit::new(2700).unwrap();
            equal.indent_first_line = HwpUnit::ZERO;
            let shared = list_shape(&mut registry, equal);
            let before = registry.style_count();
            let result = derive(&mut registry, &names, note, block, original);
            assert_eq!(registry.style_count(), before + 1);
            assert_eq!(
                registry
                    .style_entries()
                    .iter()
                    .find(|(_, e)| e.style_ref() == result.style_ref())
                    .unwrap()
                    .0,
                name
            );
            assert_ne!(result.para_shape_id, shared);
            let para = registry.para_shape(result.para_shape_id).unwrap();
            assert_eq!(
                (para.indent_left.as_i32(), para.indent_first_line.as_i32(), para.list),
                (2700, 0, None)
            );
            let chars = registry.char_shape(result.char_shape_id).unwrap();
            assert_eq!((chars.font.as_str(), chars.size.as_i32()), (font, 900));
            let before = counts(&registry);
            assert_eq!(derive(&mut registry, &names, note, block, original), result);
            assert_eq!(counts(&registry), before);
        }
        let result =
            derive(&mut registry, &names, "footnote", "list_continuation", lists.continuation[0]);
        assert_eq!(registry.para_shape(result.para_shape_id).unwrap().indent_left.as_i32(), 2700);
    }

    // 이것을 실패시키는 것: 수준을 문단 여백에서 추정, 역할·담는 곳 불일치 허용, 목록 검사 삭제.
    #[test]
    fn note_continuations_reject_wrong_identity_and_listed_actual_shapes() {
        let (mut registry, names) = registry(&listed());
        let lists = apply_markdown_list_levels(&mut registry, &names).unwrap();
        let body = *registry.get_style("body").unwrap();
        for (block, entry) in [
            ("list_continuation", body),
            ("code_continuation", lists.continuation[1]),
            ("list_continuation", lists.code_continuation[1]),
        ] {
            let error = derive_markdown_note_style(&mut registry, &names, "footnote", block, entry)
                .unwrap_err();
            assert!(
                matches!(error, BlueprintError::StyleResolution {field, ..} if field == "continuation_style")
            );
        }
        let mut entry = lists.continuation[1];
        entry.para_shape_id = lists.number.unwrap()[1].para_shape_id;
        let error = derive_markdown_note_style(
            &mut registry,
            &names,
            "footnote",
            "list_continuation",
            entry,
        )
        .unwrap_err();
        assert!(
            matches!(error, BlueprintError::StyleResolution {field, ..} if field == "continuation_style")
        );
        for name in [
            "__hwpforge_md_footnote_list_continuation_level_1",
            "__hwpforge_md_endnote_list_continuation_level_1",
            "__hwpforge_md_list_continuation_level_07",
        ] {
            registry
                .register_style(name.into(), body.char_shape_id, body.para_shape_id, body.font_id)
                .unwrap();
            let entry = *registry.get_style(name).unwrap();
            let error = derive_markdown_note_style(
                &mut registry,
                &names,
                "footnote",
                "list_continuation",
                entry,
            )
            .unwrap_err();
            assert!(
                matches!(error, BlueprintError::StyleResolution {field, ..} if field == "continuation_style")
            );
        }
        let mut outline = registry.para_shape(body.para_shape_id).unwrap().clone();
        outline.list = Some(ParagraphListRef::Outline { level: 0 });
        let mut entry = lists.continuation[1];
        entry.para_shape_id = ParaShapeIndex::new(registry.para_shapes.len());
        registry.para_shapes.push(outline);
        let error = derive_markdown_note_style(
            &mut registry,
            &names,
            "footnote",
            "list_continuation",
            entry,
        )
        .unwrap_err();
        assert!(
            matches!(error, BlueprintError::StyleResolution {field, ..} if field == "continuation_style")
        );
    }
    // 이것을 실패시키는 것: 차이 합성의 어느 글자·문단 필드든 제외하거나 비교를 반대로 적용.
    #[test]
    fn every_shape_field_uses_the_actual_difference_including_absent_values() {
        use hwpforge_foundation::{
            BorderFillIndex, BreakType, EmbossType, EmphasisType, EngraveType, OutlineType,
            StrikeoutShape, UnderlineShape, UnderlineType, VerticalPosition,
        };
        let (mut registry, names) = registry(&template(concat!(
            "  code: {char_shape: {font: D2Coding, size: 20pt}}\n",
            "  footnote:\n",
            "    char_shape: {font: Arial, size: 9pt, underline_color: '#123456'}\n",
            "    para_shape: {spacing: {after: 4pt}}\n",
        )));
        let body = *registry.get_style("body").unwrap();
        registry.char_shapes[body.char_shape_id.get()].underline_color =
            Some(Color::from_rgb(1, 2, 3));
        let mut character = registry.char_shape(body.char_shape_id).unwrap().clone();
        character.font = "D2Coding".into();
        character.size = HwpUnit::new(2000).unwrap();
        character.bold = true;
        character.italic = true;
        character.color = Color::from_rgb(4, 5, 6);
        character.underline_type = UnderlineType::Bottom;
        character.underline_shape = UnderlineShape::Dash;
        character.underline_color = None;
        character.strikeout_shape = StrikeoutShape::Dash;
        character.strikeout_color = Some(Color::from_rgb(7, 8, 9));
        character.outline = OutlineType::Solid;
        character.emboss = EmbossType::Emboss;
        character.engrave = EngraveType::Engrave;
        character.vertical_position = VerticalPosition::Superscript;
        character.shade_color = Some(Color::from_rgb(10, 11, 12));
        character.emphasis = EmphasisType::DotAbove;
        character.ratio = 110;
        character.spacing = -5;
        character.rel_sz = 90;
        character.offset = 3;
        character.use_kerning = true;
        character.use_font_space = true;
        character.char_border_fill_id = Some(4);
        let mut paragraph = registry.para_shape(body.para_shape_id).unwrap().clone();
        paragraph.alignment = Alignment::Right;
        paragraph.line_spacing_type = LineSpacingType::Fixed;
        paragraph.line_spacing_value = 17.0;
        paragraph.space_before = HwpUnit::new(100).unwrap();
        paragraph.space_after = HwpUnit::ZERO;
        paragraph.indent_left = HwpUnit::new(200).unwrap();
        paragraph.indent_right = HwpUnit::new(400).unwrap();
        paragraph.indent_first_line = HwpUnit::new(-500).unwrap();
        paragraph.break_type = BreakType::Page;
        paragraph.keep_with_next = true;
        paragraph.keep_lines_together = true;
        paragraph.widow_orphan = false;
        paragraph.border_fill_id = Some(BorderFillIndex::new(2));
        paragraph.tab_def_id = 3;
        paragraph.list = Some(ParagraphListRef::Outline { level: 2 });
        let mut block = body;
        block.char_shape_id = CharShapeIndex::new(registry.char_shapes.len());
        registry.char_shapes.push(character);
        block.para_shape_id = ParaShapeIndex::new(registry.para_shapes.len());
        registry.para_shapes.push(paragraph);
        let result = derive(&mut registry, &names, "footnote", "code", block);
        let chars = registry.char_shape(result.char_shape_id).unwrap();
        assert_eq!(chars.font, "D2Coding");
        assert_eq!(chars.size.as_i32(), 900);
        assert!(chars.bold);
        assert!(chars.italic);
        assert_eq!(chars.color, Color::from_rgb(4, 5, 6));
        assert_eq!(chars.underline_type, UnderlineType::Bottom);
        assert_eq!(chars.underline_shape, UnderlineShape::Dash);
        assert_eq!(chars.underline_color, None);
        assert_eq!(chars.strikeout_shape, StrikeoutShape::Dash);
        assert_eq!(chars.strikeout_color, Some(Color::from_rgb(7, 8, 9)));
        assert_eq!(chars.outline, OutlineType::Solid);
        assert_eq!(chars.emboss, EmbossType::Emboss);
        assert_eq!(chars.engrave, EngraveType::Engrave);
        assert_eq!(chars.vertical_position, VerticalPosition::Superscript);
        assert_eq!(chars.shade_color, Some(Color::from_rgb(10, 11, 12)));
        assert_eq!(chars.emphasis, EmphasisType::DotAbove);
        assert_eq!((chars.ratio, chars.spacing, chars.rel_sz, chars.offset), (110, -5, 90, 3));
        assert!(chars.use_kerning);
        assert!(chars.use_font_space);
        assert_eq!(chars.char_border_fill_id, Some(4));
        assert_eq!(result.font_id.get(), 2);
        let para = registry.para_shape(result.para_shape_id).unwrap();
        assert_eq!(para.alignment, Alignment::Right);
        assert_eq!(
            (para.line_spacing_type, para.line_spacing_value),
            (LineSpacingType::Fixed, 17.0)
        );
        assert_eq!((para.space_before.as_i32(), para.space_after.as_i32()), (100, 0));
        assert_eq!(
            (
                para.indent_left.as_i32(),
                para.indent_right.as_i32(),
                para.indent_first_line.as_i32()
            ),
            (200, 400, -500)
        );
        assert_eq!(para.break_type, BreakType::Page);
        assert!(para.keep_with_next);
        assert!(para.keep_lines_together);
        assert!(!para.widow_orphan);
        assert_eq!(para.border_fill_id, Some(BorderFillIndex::new(2)));
        assert_eq!(para.tab_def_id, 3);
        assert_eq!(para.list, Some(ParagraphListRef::Outline { level: 2 }));
    }
    // 이것을 실패시키는 것: 파생 진입에서 명시·공개·예약 우선순위 교환 또는 공개 별칭 추가.
    #[test]
    fn note_derivation_selects_actual_shapes_and_identity_without_aliases() {
        for (extra, explicit, expected) in [
            ("", false, ("footnote", "endnote", 900, 900, 2, 3, 4)),
            (
                concat!(
                    "  __hwpforge_md_footnote: {char_shape: {font: Arial, size: 19pt}}\n",
                    "  __hwpforge_md_endnote: {char_shape: {font: Arial, size: 20pt}}\n",
                ),
                false,
                ("__hwpforge_md_footnote", "__hwpforge_md_endnote", 1900, 2000, 2, 3, 4),
            ),
            (
                concat!(
                    "  footnote: {char_shape: {font: Arial, size: 17pt}}\n",
                    "  endnote: {char_shape: {font: Arial, size: 18pt}}\n",
                    "  __hwpforge_md_footnote: {char_shape: {font: Arial, size: 19pt}}\n",
                    "  __hwpforge_md_endnote: {char_shape: {font: Arial, size: 20pt}}\n",
                ),
                false,
                ("footnote", "endnote", 1700, 1800, 2, 3, 6),
            ),
            (
                concat!(
                    "  footnote: {char_shape: {font: Arial, size: 17pt}}\n",
                    "  endnote: {char_shape: {font: Arial, size: 18pt}}\n",
                    "  __hwpforge_md_footnote: {char_shape: {font: Arial, size: 19pt}}\n",
                    "  __hwpforge_md_endnote: {char_shape: {font: Arial, size: 20pt}}\n",
                    "  chosen_note: {char_shape: {font: Arial, size: 14pt}}\n",
                    "  chosen_end: {char_shape: {font: Arial, size: 15pt}}\n",
                ),
                true,
                ("chosen_note", "chosen_end", 1400, 1500, 6, 7, 8),
            ),
        ] {
            let (mut registry, mut names) = registry(&template(extra));
            names.footnote = explicit.then(|| "chosen_note".into());
            names.endnote = explicit.then(|| "chosen_end".into());
            let body = *registry.get_style("body").unwrap();
            let foot = derive(&mut registry, &names, "footnote", "body", body);
            let end = derive(&mut registry, &names, "endnote", "body", body);
            assert_eq!((foot.style_ref().get(), end.style_ref().get()), (expected.4, expected.5));
            assert_eq!(registry.char_shape(foot.char_shape_id).unwrap().size.as_i32(), expected.2);
            assert_eq!(registry.char_shape(end.char_shape_id).unwrap().size.as_i32(), expected.3);
            assert_eq!(registry.get_style(expected.0).unwrap().style_ref(), foot.style_ref());
            assert_eq!(registry.get_style(expected.1).unwrap().style_ref(), end.style_ref());
            assert_eq!(registry.style_count(), expected.6);
            assert_eq!(registry.body_style(), Some(StyleRef::new(1)));
        }
    }

    // 이것을 실패시키는 것: 첫 자동 글자·문단 쌍을 앞쪽의 같은 모양으로 중복 제거.
    #[test]
    fn first_automatic_note_pair_is_appended_even_when_an_equal_shape_exists() {
        let input = Template::from_yaml(concat!(
            "meta: {name: notes}\n",
            "styles:\n",
            "  earlier:\n",
            "    char_shape: {font: Arial, size: 9pt}\n",
            "    para_shape:\n",
            "      indent: {first_line: -6.55pt}\n",
            "      line_spacing: {value: '130%'}\n",
            "  body: {char_shape: {font: Arial, size: 12pt}}\n",
        ))
        .unwrap();
        let (mut registry, names) = registry(&input);
        let body = *registry.get_style("body").unwrap();
        let note = derive(&mut registry, &names, "footnote", "body", body);
        assert_eq!((note.char_shape_id.get(), note.para_shape_id.get()), (2, 2));
        assert_eq!(counts(&registry), (3, 3, 3));
    }
    // 이것을 실패시키는 것: 본문과 같은 개요 참조를 주석 제목에서 생략.
    #[test]
    fn note_heading_preserves_outline_even_when_body_has_the_same_reference() {
        let input = Template::from_yaml("meta: {name: notes}\nstyles:\n  body:\n    char_shape: {font: Arial, size: 12pt}\n    para_shape: {list: {kind: outline, level: 0}}\n").unwrap();
        let (mut registry, names) = registry(&input);
        let (headings, _) =
            crate::markdown::apply_markdown_heading_levels(&mut registry, &names).unwrap();
        let mut actual = *registry.get_style("body").unwrap();
        actual.para_shape_id = headings[0];
        let result = derive(&mut registry, &names, "footnote", "heading", actual);
        assert_eq!(
            registry.para_shape(result.para_shape_id).unwrap().list,
            Some(ParagraphListRef::Outline { level: 0 })
        );
        assert_eq!(registry.char_shape(result.char_shape_id).unwrap().size.as_i32(), 900);
        let base = registry.get_style("footnote").unwrap();
        assert_eq!(registry.para_shape(base.para_shape_id).unwrap().list, None);
        assert_eq!(registry.body_style(), Some(StyleRef::new(0)));
    }
    // 이것을 실패시키는 것: 같은 값의 연속 문단 모양을 재사용 후보에서 제외하지 않기,
    // 인용 예약 이름 등록 생략.
    #[test]
    fn quote_after_note_continuation_keeps_a_separate_paragraph_shape() {
        let input = Template::from_yaml(concat!(
            "meta: {name: notes}\nstyles:\n",
            "  body: {char_shape: {font: Arial, size: 12pt}}\n",
            "  footnote: {based_on: body, char_shape: {size: 9pt},\n",
            "    para_shape: {line_spacing: {value: '130%'}}}\n",
            "  blockquote: {based_on: body, para_shape: {indent: {left: 20pt}}}\n",
            "  list_item: {based_on: body, para_shape: {indent: {left: 40pt}}}\n",
            "  code: {based_on: body, para_shape: {indent: {left: 40pt}}}\n",
        ))
        .unwrap();
        for (note_role, block, kind) in [
            ("footnote", "list_continuation", false),
            ("footnote", "code_continuation", true),
            ("endnote", "list_continuation", false),
            ("endnote", "code_continuation", true),
        ] {
            let (mut registry, names) = registry(&input);
            let lists = apply_markdown_list_levels(&mut registry, &names).unwrap();
            let source = if kind { lists.code_continuation[0] } else { lists.continuation[0] };
            let continuation = derive(&mut registry, &names, note_role, block, source);
            let quote = *registry.get_style("blockquote").unwrap();
            let quote = derive(&mut registry, &names, note_role, "blockquote", quote);
            assert_eq!(
                registry.para_shape(continuation.para_shape_id),
                registry.para_shape(quote.para_shape_id)
            );
            assert_ne!(quote.para_shape_id, continuation.para_shape_id);
            registry
                .register_style(
                    "note_quote".into(),
                    quote.char_shape_id,
                    quote.para_shape_id,
                    quote.font_id,
                )
                .unwrap();
            let names: Vec<_> = registry
                .style_entries()
                .iter()
                .filter(|(_, entry)| entry.para_shape_id == quote.para_shape_id)
                .map(|(name, _)| name.as_str())
                .collect();
            assert_eq!(
                names,
                [format!("__hwpforge_md_{note_role}_blockquote"), "note_quote".into()]
            );
        }
    }

    // 이것을 실패시키는 것: 자동 미주의 목록 제거 결과에 연속 문단 모양 재사용 허용.
    #[test]
    fn automatic_endnote_without_a_list_does_not_reuse_a_continuation_shape() {
        let input = Template::from_yaml(concat!(
            "meta: {name: notes}\nstyles:\n",
            "  body: {char_shape: {font: Arial, size: 12pt}}\n",
            "  footnote:\n    based_on: body\n    char_shape: {size: 9pt}\n",
            "    para_shape: {indent: {left: 20pt}, list: {kind: outline, level: 0}}\n",
        ))
        .unwrap();
        let (mut registry, names) = registry(&input);
        let lists = apply_markdown_list_levels(&mut registry, &names).unwrap();
        let body = *registry.get_style("body").unwrap();
        let end = derive(&mut registry, &names, "endnote", "body", body);
        assert_eq!(
            registry.para_shape(end.para_shape_id),
            registry.para_shape(lists.continuation[0].para_shape_id)
        );
        assert_ne!(end.para_shape_id, lists.continuation[0].para_shape_id);
        let names: Vec<_> = registry
            .style_entries()
            .iter()
            .filter(|(_, entry)| entry.para_shape_id == end.para_shape_id)
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(names, ["endnote"]);
    }
    // 이것을 실패시키는 것: 인용을 무조건 등록, 이름 등록 생략, 역할 혼용 또는 반복 등록.
    #[test]
    fn note_quotes_register_only_the_used_role_and_reuse_it() {
        let (mut registry, names) = registry(&template(
            "  blockquote: {based_on: body, char_shape: {italic: true, color: '#555555'}, para_shape: {indent: {left: 27pt}}}\n"
        ));
        for (role, name) in [
            ("footnote", "__hwpforge_md_footnote_blockquote"),
            ("endnote", "__hwpforge_md_endnote_blockquote"),
        ] {
            let body = *registry.get_style("body").unwrap();
            derive(&mut registry, &names, role, "body", body);
            assert!(registry.get_style(name).is_none());
            let block = *registry.get_style("blockquote").unwrap();
            let before = registry.style_count();
            let result = derive(&mut registry, &names, role, "blockquote", block);
            assert_eq!(registry.get_style(name), Some(&result));
            assert_eq!(registry.style_count(), before + 1);
            assert_eq!(
                registry.para_shape(result.para_shape_id).unwrap().indent_left.as_i32(),
                2700
            );
            assert_eq!(registry.char_shape(result.char_shape_id).unwrap().size.as_i32(), 900);
            assert!(registry.char_shape(result.char_shape_id).unwrap().italic);
            let before = counts(&registry);
            assert_eq!(derive(&mut registry, &names, role, "blockquote", block), result);
            assert_eq!(counts(&registry), before);
        }
    }

    // 이것을 실패시키는 것: 같은 이름의 기존 항목 덮어쓰기 또는 충돌 이름 새로 만들기.
    #[test]
    fn existing_note_quote_entries_keep_their_identity_and_shapes() {
        for (role, name) in [
            ("footnote", "__hwpforge_md_footnote_blockquote"),
            ("endnote", "__hwpforge_md_endnote_blockquote"),
        ] {
            let (mut registry, names) = registry(&template(&format!(
                "  blockquote: {{based_on: body, char_shape: {{italic: true}}}}\n  {name}: {{char_shape: {{font: Times, size: 19pt}}, para_shape: {{indent: {{left: 33pt}}}}}}\n"
            )));
            let old = *registry.get_style(name).unwrap();
            let character = registry.char_shape(old.char_shape_id).unwrap().clone();
            let paragraph = registry.para_shape(old.para_shape_id).unwrap().clone();
            let block = *registry.get_style("blockquote").unwrap();
            let result = derive(&mut registry, &names, role, "blockquote", block);
            assert_eq!(result, old);
            assert_eq!(registry.char_shape(result.char_shape_id), Some(&character));
            assert_eq!(registry.para_shape(result.para_shape_id), Some(&paragraph));
            assert_eq!(registry.get_style(name), Some(&old));
        }
    }
}
