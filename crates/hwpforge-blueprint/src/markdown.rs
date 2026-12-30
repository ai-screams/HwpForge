//! Shared Markdown role selection and heading and list paragraph semantics.
use crate::{
    error::{BlueprintError, BlueprintResult},
    registry::{StyleEntry, StyleRegistry},
    style::ParaShape,
    template::{MarkdownMapping, Template},
};
use hwpforge_core::ParagraphListRef;
use hwpforge_foundation::{BulletIndex, HwpUnit, ParaShapeIndex};
use std::collections::HashSet;

mod notes;
pub use notes::derive_markdown_note_style;

/// List levels a Markdown list item can have (0 to 9).
const LEVELS: usize = ParagraphListRef::MAX_LEVEL as usize + 1;

/// The list item paragraph of a kind the template defines no list for.
const LIST_PLAIN_STYLE_NAME: &str = "__hwpforge_md_list_plain";
// Compatibility names of note styles declared by existing templates.
const FOOTNOTE_STYLE_NAME: &str = "__hwpforge_md_footnote";
const ENDNOTE_STYLE_NAME: &str = "__hwpforge_md_endnote";

/// The width of a list marker and the gap after it, in points, added to the
/// left margin of an item's continuation paragraphs. Hancom starts an item's
/// text after the marker, but a paragraph with no list starts at the margin.
/// The HWPX store fixes the marker's width at twice the font size, whatever
/// the number; 20pt is that at the default 10pt, so another font size lands
/// off the item's text.
const LIST_MARKER_WIDTH_PT: f64 = 20.0;

/// Selects concrete style names for every Markdown role.
///
/// Explicit mappings must refer to existing definitions. Missing conventions
/// fall back to the preceding heading or body, then the first declared entry.
/// Footnote and endnote roles stay `None` when automatic defaults are needed.
/// Numbered items, check items and bullet levels remain optional.
pub fn resolve_markdown_style_names(template: &Template) -> BlueprintResult<MarkdownMapping> {
    select_names(template, &HashSet::new())
}

pub(crate) fn select_names(
    template: &Template,
    excluded: &HashSet<String>,
) -> BlueprintResult<MarkdownMapping> {
    let first = template.styles.keys().next().ok_or(BlueprintError::EmptyStyleMap)?;
    let mut result = template.markdown_mapping.clone().unwrap_or_default();
    let mut previous = first.clone();
    for (role, value) in [
        ("body", &mut result.body),
        ("heading1", &mut result.heading1),
        ("heading2", &mut result.heading2),
        ("heading3", &mut result.heading3),
        ("heading4", &mut result.heading4),
        ("heading5", &mut result.heading5),
        ("heading6", &mut result.heading6),
    ] {
        if let Some(name) = value.as_ref() {
            if !template.styles.contains_key(name) {
                return Err(BlueprintError::InvalidMappingReference {
                    mapping_field: role.into(),
                    style_name: name.clone(),
                });
            }
        } else {
            *value = Some(if template.styles.contains_key(role) && !excluded.contains(role) {
                role.into()
            } else {
                previous.clone()
            });
        }
        previous = value.clone().unwrap();
    }
    // A numbered or task item role is only what the mapping names or a style
    // of the role's own name: no other style stands in, so a template with
    // no such style does not support that kind.
    // 이것을 실패시키는 것: body 로 대신하기(`list_roles_fall_back_only_to_their_own_name`).
    for (role, value) in
        [("numbered_item", &mut result.numbered_item), ("check_item", &mut result.check_item)]
    {
        if let Some(name) = value.as_ref() {
            if !template.styles.contains_key(name) {
                return Err(BlueprintError::InvalidMappingReference {
                    mapping_field: role.into(),
                    style_name: name.clone(),
                });
            }
        } else if template.styles.contains_key(role) {
            *value = Some(role.into());
        }
    }
    for (role, value) in [
        ("code", &mut result.code),
        ("blockquote", &mut result.blockquote),
        ("list_item", &mut result.list_item),
    ] {
        if let Some(name) = value.as_ref() {
            if !template.styles.contains_key(name) {
                return Err(BlueprintError::InvalidMappingReference {
                    mapping_field: role.into(),
                    style_name: name.clone(),
                });
            }
        } else {
            *value = Some(if template.styles.contains_key(role) {
                role.into()
            } else {
                result.body.clone().unwrap()
            });
        }
    }
    select_note_name(template, &mut result.footnote, "footnote", FOOTNOTE_STYLE_NAME)?;
    select_note_name(template, &mut result.endnote, "endnote", ENDNOTE_STYLE_NAME)?;
    Ok(result)
}

fn select_note_name(
    template: &Template,
    value: &mut Option<String>,
    role: &str,
    reserved: &str,
) -> BlueprintResult<()> {
    if let Some(name) = value.as_ref() {
        if !template.styles.contains_key(name) {
            return Err(BlueprintError::InvalidMappingReference {
                mapping_field: role.into(),
                style_name: name.clone(),
            });
        }
    } else if template.styles.contains_key(role) {
        *value = Some(role.into());
    } else if template.styles.contains_key(reserved) {
        *value = Some(reserved.into());
    }
    Ok(())
}

/// Applies heading levels after all role names have been frozen.
///
/// Returns paragraph shapes for H1–H6 and conflicting (level, style name) pairs. Shared roles and explicit list
/// definitions retain their entry shapes; exclusive unlisted headings receive
/// a fresh shape. The original paragraph shapes are never modified.
/// On success, records the body style and the next style of headings. Reapplying
/// roles replaces these values, including values read from JSON; identical roles
/// keep these values identical. Shared heading shapes can still be added again.
/// On error, body and next styles remain unchanged.
/// Returns an error for missing roles, unknown names, or missing paragraph shapes.
pub fn apply_markdown_heading_levels(
    registry: &mut StyleRegistry,
    names: &MarkdownMapping,
) -> BlueprintResult<([ParaShapeIndex; 6], Vec<(u8, String)>)> {
    let headings = [
        &names.heading1,
        &names.heading2,
        &names.heading3,
        &names.heading4,
        &names.heading5,
        &names.heading6,
    ];
    let other = [
        &names.body,
        &names.code,
        &names.blockquote,
        &names.list_item,
        &names.numbered_item,
        &names.check_item,
        &names.footnote,
        &names.endnote,
    ];
    // 이것을 실패시키는 것: 누락 역할 또는 없는 이름을 expect로 처리.
    for (role, name) in [
        ("heading1", &names.heading1),
        ("heading2", &names.heading2),
        ("heading3", &names.heading3),
        ("heading4", &names.heading4),
        ("heading5", &names.heading5),
        ("heading6", &names.heading6),
        ("body", &names.body),
        ("code", &names.code),
        ("blockquote", &names.blockquote),
        ("list_item", &names.list_item),
    ] {
        if name.as_deref().and_then(|n| registry.get_style(n)).is_none() {
            return Err(BlueprintError::InvalidMappingReference {
                mapping_field: role.into(),
                style_name: name.clone().unwrap_or_default(),
            });
        }
    }
    let mut conflicts = Vec::new();
    let mut shapes = [ParaShapeIndex::new(0); 6];
    for index in 0..6 {
        let name = headings[index].as_deref().unwrap();
        let entry =
            *registry.get_style(name).ok_or_else(|| BlueprintError::InvalidMappingReference {
                mapping_field: format!("heading{}", index + 1),
                style_name: name.into(),
            })?;
        let mut para = registry
            .para_shape(entry.para_shape_id)
            .ok_or_else(|| BlueprintError::StyleResolution {
                style_name: name.into(),
                field: "para_shape".into(),
            })?
            .clone();
        let target = Some(ParagraphListRef::Outline { level: index as u8 });
        if para.list == target {
            shapes[index] = entry.para_shape_id;
            continue;
        }
        let exclusive = headings.iter().filter(|n| n.as_deref() == Some(name)).count() == 1
            && !other.iter().any(|n| n.as_deref() == Some(name));
        let unlisted = para.list.is_none();
        if !unlisted {
            conflicts.push((index as u8 + 1, name.to_owned()));
        }
        para.list = target;
        let id = ParaShapeIndex::new(registry.para_shapes.len());
        registry.para_shapes.push(para);
        if exclusive && unlisted {
            registry.register_style(name.into(), entry.char_shape_id, id, entry.font_id)?;
        }
        shapes[index] = id;
    }
    mark_text_roles(registry, names);
    Ok((shapes, conflicts))
}

/// The style name of a Markdown list item's continuation paragraph at `level`.
/// `note_role` is `None` for body text, or `footnote` or `endnote`.
///
/// # Examples
///
/// External mappings use `Default`; continuation names carry an explicit scope.
///
/// ```
/// use hwpforge_blueprint::error::BlueprintError;
/// use hwpforge_blueprint::markdown::{
///     code_continuation_style_name, list_continuation_style_name,
///     parse_code_continuation_style_name, parse_list_continuation_style_name,
/// };
/// use hwpforge_blueprint::template::MarkdownMapping;
///
/// let mut mapping = MarkdownMapping::default();
/// mapping.footnote = Some("note_text".into());
/// mapping.endnote = Some("end_text".into());
/// assert_eq!(mapping.footnote.as_deref(), Some("note_text"));
/// assert_eq!(mapping.endnote.as_deref(), Some("end_text"));
///
/// let list = list_continuation_style_name(1, None)?;
/// let code = code_continuation_style_name(1, None)?;
/// let foot_code = code_continuation_style_name(1, Some("footnote"))?;
/// assert_eq!(list, "__hwpforge_md_list_continuation_level_1");
/// assert_eq!(code, "__hwpforge_md_code_continuation_level_1");
/// assert_eq!(foot_code, "__hwpforge_md_footnote_code_continuation_level_1");
/// assert_eq!(parse_list_continuation_style_name(&list, None), Some(1));
/// assert_eq!(parse_code_continuation_style_name(&code, None), Some(1));
/// assert_eq!(parse_code_continuation_style_name(&foot_code, Some("footnote")), Some(1));
/// # Ok::<(), BlueprintError>(())
/// ```
///
/// # Errors
/// Returns E3006 for a level outside 0..=9 or another note role.
pub fn list_continuation_style_name(level: u8, note_role: Option<&str>) -> BlueprintResult<String> {
    continuation_name(level, note_role, "list")
}

/// The level of a canonical list continuation name in exactly this note role.
pub fn parse_list_continuation_style_name(name: &str, note_role: Option<&str>) -> Option<u8> {
    parse_continuation_name(name, note_role, "list")
}

/// The style name of a code block held by a Markdown list item at `level`.
/// `note_role` is `None` for body text, or `footnote` or `endnote`.
///
/// # Errors
/// Returns E3006 for a level outside 0..=9 or another note role.
pub fn code_continuation_style_name(level: u8, note_role: Option<&str>) -> BlueprintResult<String> {
    continuation_name(level, note_role, "code")
}

/// The level of a canonical code continuation name in exactly this note role.
pub fn parse_code_continuation_style_name(name: &str, note_role: Option<&str>) -> Option<u8> {
    parse_continuation_name(name, note_role, "code")
}

fn continuation_name(level: u8, note_role: Option<&str>, kind: &str) -> BlueprintResult<String> {
    if level > ParagraphListRef::MAX_LEVEL {
        return Err(BlueprintError::StyleResolution {
            style_name: kind.into(),
            field: "level".into(),
        });
    }
    let scope = match note_role {
        None => "",
        Some("footnote") => "footnote_",
        Some("endnote") => "endnote_",
        Some(role) => {
            return Err(BlueprintError::StyleResolution {
                style_name: role.into(),
                field: "note_role".into(),
            })
        }
    };
    Ok(format!("__hwpforge_md_{scope}{kind}_continuation_level_{level}"))
}

fn parse_continuation_name(name: &str, note_role: Option<&str>, kind: &str) -> Option<u8> {
    let level = name.rsplit_once("_level_")?.1.parse::<u8>().ok()?;
    let canonical = continuation_name(level, note_role, kind).ok()?;
    (canonical == name).then_some(level)
}

pub(crate) fn mark_text_roles(registry: &mut StyleRegistry, names: &MarkdownMapping) {
    for entry in registry.style_entries.values_mut() {
        entry.next_style = None;
    }
    let body = registry.get_style(names.body.as_deref().unwrap()).unwrap().style_ref();
    registry.body_style = Some(body);
    for name in [
        &names.heading1,
        &names.heading2,
        &names.heading3,
        &names.heading4,
        &names.heading5,
        &names.heading6,
    ]
    .into_iter()
    .flatten()
    {
        if !continues_with_itself(name, names) {
            registry.style_entries.get_mut(name).unwrap().next_style = Some(body);
        }
    }
}

fn continues_with_itself(name: &str, names: &MarkdownMapping) -> bool {
    [
        &names.body,
        &names.code,
        &names.blockquote,
        &names.list_item,
        &names.numbered_item,
        &names.check_item,
        &names.footnote,
        &names.endnote,
    ]
    .iter()
    .any(|role| role.as_deref() == Some(name))
        || [None, Some("footnote"), Some("endnote")].into_iter().any(|note_role| {
            parse_list_continuation_style_name(name, note_role).is_some()
                || parse_code_continuation_style_name(name, note_role).is_some()
        })
        || [LIST_PLAIN_STYLE_NAME, FOOTNOTE_STYLE_NAME, ENDNOTE_STYLE_NAME].contains(&name)
}

/// The paragraph styles of Markdown list items, one per level (0 to 9),
/// derived by [`apply_markdown_list_levels`]. A kind the template defines no
/// list for is `None`; its items are written with [`Self::plain_fallback`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct MarkdownListShapes {
    /// Bullet items.
    pub bullet: Option<[StyleEntry; LEVELS]>,
    /// Numbered items.
    pub number: Option<[StyleEntry; LEVELS]>,
    /// Unchecked task items.
    pub unchecked: Option<[StyleEntry; LEVELS]>,
    /// Checked task items.
    pub checked: Option<[StyleEntry; LEVELS]>,
    /// An item's later paragraphs and the tables it holds: at about where
    /// its text starts, no list ([`list_continuation_style_name`]).
    pub continuation: [StyleEntry; LEVELS],
    /// A code block an item holds: the code role's look at about where the
    /// item's text starts, no list ([`code_continuation_style_name`]).
    pub code_continuation: [StyleEntry; LEVELS],
    /// An item of a kind the template defines no list for: the list item's
    /// look, no list.
    pub plain_fallback: StyleEntry,
}

/// Derives the paragraph shapes of Markdown list items from the roles in
/// `names` (after [`resolve_markdown_style_names`] froze them).
///
/// Each kind's items take their role's look; every kind's left margin at
/// level `n` is the `list_item` margin plus `n` steps (the `list_item` left
/// margin, or 20pt when it has none) and its first-line indent is the
/// `list_item`'s. Bullet items use the `bullet_levels` bullet of their level,
/// or the `list_item` bullet at every level. The role entries' own shapes
/// are not changed; applying again to the same registry derives nothing new.
///
/// # Errors
///
/// [`BlueprintError::InvalidMappingReference`] for a missing `list_item` or
/// `code` role or an unknown style name; [`BlueprintError::StyleResolution`]
/// when a role's list is of another kind (`numbered_item`: a numbering
/// other than the first, which is the outline's, `check_item`: a checkable
/// bullet), or `bullet_levels` is not ten ids or is given with no bullet
/// list on `list_item`;
/// [`BlueprintError::InvalidListReference`] and
/// [`BlueprintError::InvalidPlainBulletDefinition`] for a `bullet_levels` id
/// that is not a declared plain bullet.
pub fn apply_markdown_list_levels(
    registry: &mut StyleRegistry,
    names: &MarkdownMapping,
) -> BlueprintResult<MarkdownListShapes> {
    let (list_entry, list_para) = role(registry, "list_item", &names.list_item)?;
    let (code_entry, code_para) = role(registry, "code", &names.code)?;
    let step = if list_para.indent_left.as_i32() > 0 {
        list_para.indent_left
    } else {
        HwpUnit::from_pt(20.0)?
    };
    let left = |level: usize| list_para.indent_left + step * level as i32;
    // Hancom aligns an item's wrapped lines to where the text starts after the
    // marker and adds this indent on top, so the built-in templates leave it 0.
    let first_line = list_para.indent_first_line;
    let mismatch = |style_name: &Option<String>, field: &str| BlueprintError::StyleResolution {
        style_name: style_name.clone().unwrap_or_default(),
        field: field.into(),
    };

    // The list item role is the bullet item only with a bullet list; with
    // none or another (a heading style shared as the list item), the
    // template has no bullet items.
    let bullet = match list_para.list {
        Some(ParagraphListRef::Bullet { bullet_id, .. }) => Some(bullet_id),
        _ => None,
    };
    let bullet_ids = match (&names.bullet_levels, bullet) {
        (Some(_), None) => {
            return Err(mismatch(
                &names.list_item,
                "para_shape.list (a bullet list, for markdown_mapping.bullet_levels)",
            ));
        }
        (Some(levels), Some(_)) => Some(bullet_levels(registry, levels)?),
        (None, base) => base.map(|id| [id; LEVELS]),
    };

    let number = match names.numbered_item.as_ref() {
        None => None,
        Some(_) => {
            let (entry, para) = role(registry, "numbered_item", &names.numbered_item)?;
            // The first numbering is the outline's (headings refer to it), so
            // a numbered item there would number with the headings.
            // 이것을 실패시키는 것: 이 검사 삭제.
            match para.list {
                Some(ParagraphListRef::Number { numbering_id, .. }) if numbering_id.get() != 0 => {
                    numbering_levels(registry, &names.numbered_item, numbering_id)?;
                    Some((entry, para, numbering_id))
                }
                _ => {
                    return Err(mismatch(
                        &names.numbered_item,
                        "para_shape.list (a numbering other than the first, the outline's)",
                    ));
                }
            }
        }
    };
    let check = match names.check_item.as_ref() {
        None => None,
        Some(_) => {
            let (entry, para) = role(registry, "check_item", &names.check_item)?;
            match para.list {
                Some(ParagraphListRef::CheckBullet { bullet_id, .. }) => {
                    Some((entry, para, bullet_id))
                }
                _ => return Err(mismatch(&names.check_item, "para_shape.list (a check bullet)")),
            }
        }
    };

    let mut items = |entry: StyleEntry, para: &ParaShape, list: &dyn Fn(u8) -> ParagraphListRef| {
        std::array::from_fn(|level| {
            let mut shape = para.clone();
            shape.indent_left = left(level);
            shape.indent_first_line = first_line;
            shape.list = Some(list(level as u8));
            let mut item = entry;
            item.para_shape_id = list_shape(registry, shape);
            item
        })
    };
    let bullet = bullet_ids.map(|ids| {
        items(list_entry, &list_para, &|level| ParagraphListRef::Bullet {
            bullet_id: ids[usize::from(level)],
            level,
        })
    });
    let number = number.map(|(entry, para, numbering_id)| {
        items(entry, &para, &|level| ParagraphListRef::Number { numbering_id, level })
    });
    let unchecked = check.as_ref().map(|(entry, para, bullet_id)| {
        items(*entry, para, &|level| ParagraphListRef::CheckBullet {
            bullet_id: *bullet_id,
            level,
            checked: false,
        })
    });
    let checked = check.as_ref().map(|(entry, para, bullet_id)| {
        items(*entry, para, &|level| ParagraphListRef::CheckBullet {
            bullet_id: *bullet_id,
            level,
            checked: true,
        })
    });

    let marker_width = HwpUnit::from_pt(LIST_MARKER_WIDTH_PT)?;
    let unlisted = |para: &ParaShape, level: usize| {
        let mut shape = para.clone();
        shape.indent_left = left(level) + marker_width;
        shape.indent_first_line = HwpUnit::ZERO;
        shape.list = None;
        shape.list_marker = None;
        shape
    };
    let mut continuation = [list_entry; LEVELS];
    let mut code_continuation = [code_entry; LEVELS];
    for level in 0..LEVELS {
        continuation[level] = named(
            registry,
            list_continuation_style_name(level as u8, None)?,
            list_entry,
            unlisted(&list_para, level),
        )?;
        code_continuation[level] = named(
            registry,
            code_continuation_style_name(level as u8, None)?,
            code_entry,
            unlisted(&code_para, level),
        )?;
    }
    let plain = ParaShape { list: None, list_marker: None, ..list_para };
    let plain_fallback = named(registry, LIST_PLAIN_STYLE_NAME.into(), list_entry, plain)?;

    Ok(MarkdownListShapes {
        bullet,
        number,
        unchecked,
        checked,
        continuation,
        code_continuation,
        plain_fallback,
    })
}

/// A new numbering group for Markdown numbered items: a copy of the
/// numbering the `base` items refer to, appended to the registry under a
/// new id (one past the largest), starting at `start`, and the ten item
/// shapes of `base` referring to it. Each independent Markdown numbered
/// list takes its own group, so its numbers start again; two groups are
/// never merged, even when equal. Existing definitions and shapes do not
/// move. The copy keeps every level's format and text: a level text that
/// refers to a shallower level's number (`^1.^2`) counts that level in
/// the copy, not in another group.
///
/// Only `start` 1 is supported: which start fields Hancom shows as the
/// first number is not yet known.
///
/// # Errors
///
/// [`BlueprintError::StyleResolution`] for a `start` other than 1, `base`
/// items that are not numbered items of one numbering, or no numbering id
/// left.
pub fn restart_markdown_numbering(
    registry: &mut StyleRegistry,
    base: &[StyleEntry; LEVELS],
    start: u32,
) -> BlueprintResult<[StyleEntry; LEVELS]> {
    let error = |field: &str| BlueprintError::StyleResolution {
        style_name: "restart_markdown_numbering".into(),
        field: field.into(),
    };
    // 이것을 실패시키는 것: 이 검사 삭제(`numbering_restart_copies_one_group`).
    if start != 1 {
        return Err(error("start 1 (other starts are not supported)"));
    }
    let mut shapes = Vec::with_capacity(LEVELS);
    let mut source = None;
    for entry in base {
        let shape =
            registry.para_shape(entry.para_shape_id).cloned().ok_or_else(|| error("para_shape"))?;
        match shape.list {
            Some(ParagraphListRef::Number { numbering_id, .. })
                if source.is_none_or(|id| id == numbering_id) =>
            {
                source = Some(numbering_id);
            }
            _ => return Err(error("para_shape.list (numbered items of one numbering)")),
        }
        shapes.push(shape);
    }
    let source =
        source.ok_or_else(|| error("para_shape.list (numbered items of one numbering)"))?;
    let mut numbering = registry
        .numberings
        .get(source.get())
        .cloned()
        .ok_or_else(|| error("para_shape.list (a declared numbering)"))?;
    // 이것을 실패시키는 것: overflow 를 포화로(`numbering_restart_copies_one_group`).
    numbering.id = registry
        .numberings
        .iter()
        .map(|n| n.id)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| error("a numbering id below u32::MAX"))?;
    numbering.start = start;
    for head in &mut numbering.levels {
        head.start = start;
    }
    registry.numberings.push(numbering);
    let group = hwpforge_foundation::NumberingIndex::new(registry.numberings.len() - 1);
    let mut out = *base;
    for (entry, mut shape) in out.iter_mut().zip(shapes) {
        if let Some(ParagraphListRef::Number { level, .. }) = shape.list {
            shape.list = Some(ParagraphListRef::Number { numbering_id: group, level });
        }
        registry.para_shapes.push(shape);
        entry.para_shape_id = ParaShapeIndex::new(registry.para_shapes.len() - 1);
    }
    Ok(out)
}

/// A role's entry and paragraph shape.
fn role(
    registry: &StyleRegistry,
    field: &str,
    name: &Option<String>,
) -> BlueprintResult<(StyleEntry, ParaShape)> {
    let entry = name.as_deref().and_then(|n| registry.get_style(n)).copied().ok_or_else(|| {
        BlueprintError::InvalidMappingReference {
            mapping_field: field.into(),
            style_name: name.clone().unwrap_or_default(),
        }
    })?;
    let para = registry.para_shape(entry.para_shape_id).cloned().ok_or_else(|| {
        BlueprintError::StyleResolution {
            style_name: name.clone().unwrap_or_default(),
            field: "para_shape".into(),
        }
    })?;
    Ok((entry, para))
}

/// A numbered item refers to its numbering's level `n` by position, so the
/// numbering must define every level a numbered item can have, in order:
/// level `n` at position `n` with paraHead level `n + 1`. A shorter or
/// reordered definition is rejected, never filled in.
/// 이것을 실패시키는 것: 이 검사 삭제(`numbering_without_every_level_is_rejected`).
fn numbering_levels(
    registry: &StyleRegistry,
    style_name: &Option<String>,
    numbering_id: hwpforge_foundation::NumberingIndex,
) -> BlueprintResult<()> {
    let numbering = &registry.numberings[numbering_id.get()];
    for level in 0..LEVELS {
        if numbering.levels.get(level).map(|head| head.level) != Some(level as u32 + 1) {
            return Err(BlueprintError::StyleResolution {
                style_name: style_name.clone().unwrap_or_default(),
                field: format!(
                    "numbering {} paraHead level {} for list level {level} (levels 1..=10 in order)",
                    numbering.id,
                    level + 1
                ),
            });
        }
    }
    Ok(())
}

/// The bullets of `bullet_levels`, by declared id: ten plain bullets.
fn bullet_levels(registry: &StyleRegistry, ids: &[u32]) -> BlueprintResult<[BulletIndex; LEVELS]> {
    const FIELD: &str = "markdown_mapping.bullet_levels";
    // 이것을 실패시키는 것: 길이 검사 삭제(`invalid_list_roles_are_rejected`).
    if ids.len() != LEVELS {
        return Err(BlueprintError::StyleResolution {
            style_name: FIELD.into(),
            field: format!("one bullet id per level 0..=9 (10 ids, not {})", ids.len()),
        });
    }
    let mut out = [BulletIndex::new(0); LEVELS];
    for (slot, &id) in out.iter_mut().zip(ids) {
        let index =
            registry.bullets.iter().position(|bullet| bullet.id == id).ok_or_else(|| {
                BlueprintError::InvalidListReference {
                    style_name: FIELD.into(),
                    kind: "bullet".into(),
                    id,
                }
            })?;
        if registry.bullets[index].is_checkable() {
            return Err(BlueprintError::InvalidPlainBulletDefinition {
                style_name: FIELD.into(),
                bullet_id: id,
            });
        }
        *slot = BulletIndex::new(index);
    }
    Ok(out)
}

/// Reuses an equal paragraph shape, except the dedicated shapes whose names
/// identify continuation paragraphs. Unlisted note blocks must keep their own
/// identity even when their values match a continuation.
fn list_shape(registry: &mut StyleRegistry, shape: ParaShape) -> ParaShapeIndex {
    if let Some(index) = registry.para_shapes.iter().enumerate().position(|(index, p)| {
        *p == shape
            && (shape.list.is_some()
                || !registry.style_entries().iter().any(|(name, entry)| {
                    entry.para_shape_id.get() == index
                        && [None, Some("footnote"), Some("endnote")].into_iter().any(|note_role| {
                            parse_list_continuation_style_name(name, note_role).is_some()
                                || parse_code_continuation_style_name(name, note_role).is_some()
                        })
                }))
    }) {
        return ParaShapeIndex::new(index);
    }
    registry.para_shapes.push(shape);
    ParaShapeIndex::new(registry.para_shapes.len() - 1)
}

/// The entry registered under a reserved name, with its own paragraph shape:
/// a paragraph is told to be one by that name, so the shape is never shared
/// with another, even an equal one. An entry already registered under the
/// name is kept.
fn named(
    registry: &mut StyleRegistry,
    name: String,
    base: StyleEntry,
    shape: ParaShape,
) -> BlueprintResult<StyleEntry> {
    if let Some(entry) = registry.get_style(&name) {
        return Ok(*entry);
    }
    registry.para_shapes.push(shape);
    let id = ParaShapeIndex::new(registry.para_shapes.len() - 1);
    registry.register_style(name.clone(), base.char_shape_id, id, base.font_id)?;
    Ok(*registry.get_style(&name).expect("registered above"))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::builtins::{builtin_default, builtin_gov_proposal};
    use crate::inheritance::resolve_template;
    use hwpforge_core::NumberingDef;
    use hwpforge_foundation::{NumberFormatType, NumberingIndex};
    use std::collections::HashMap;

    /// The registry, its frozen roles and its list shapes, as the Markdown
    /// decoder derives them: headings first, then lists.
    fn derived(
        template: &Template,
        others: &[Template],
    ) -> BlueprintResult<(StyleRegistry, MarkdownListShapes)> {
        let provider: HashMap<String, Template> =
            others.iter().map(|t| (t.meta.name.clone(), t.clone())).collect();
        let resolved = resolve_template(template, &provider)?;
        let mut registry = StyleRegistry::from_template(&resolved)?;
        let names = resolved.markdown_mapping.clone().unwrap();
        apply_markdown_heading_levels(&mut registry, &names)?;
        let shapes = apply_markdown_list_levels(&mut registry, &names)?;
        Ok((registry, shapes))
    }

    // 이것을 실패시키는 것: 번호 없는 continuation 또는 fallback에 marker 설정을 남기기.
    #[test]
    fn list_continuations_clear_marker_layout() {
        let template = builtin_default().unwrap();
        let mut registry = StyleRegistry::from_template(&template).unwrap();
        let names = resolve_markdown_style_names(&template).unwrap();
        let entry = registry.get_style(names.list_item.as_deref().unwrap()).copied().unwrap();
        registry.para_shapes[entry.para_shape_id.get()].list_marker = Some(
            crate::ListMarkerLayout::new(
                crate::ListMarkerAlign::Left,
                crate::ListTextStart::FromAnchor(HwpUnit::ZERO),
            )
            .unwrap(),
        );
        let shapes = apply_markdown_list_levels(&mut registry, &names).unwrap();
        for entry in shapes
            .continuation
            .into_iter()
            .chain(shapes.code_continuation)
            .chain([shapes.plain_fallback])
        {
            let shape = &registry.para_shapes[entry.para_shape_id.get()];
            assert!(shape.list.is_none());
            assert!(shape.list_marker.is_none());
        }
    }

    fn name_of(registry: &StyleRegistry, entry: StyleEntry) -> &str {
        registry.style_entries().iter().find(|(_, e)| **e == entry).unwrap().0
    }

    /// The built-in numbered items' format and text by level: Hancom's own
    /// default for levels 1 to 8, and a visible decimal for 9 and 10.
    const NUMBERED_LEVELS: [(NumberFormatType, &str); 10] = [
        (NumberFormatType::Digit, "^1."),
        (NumberFormatType::HangulSyllable, "^2."),
        (NumberFormatType::Digit, "^3)"),
        (NumberFormatType::HangulSyllable, "^4)"),
        (NumberFormatType::Digit, "(^5)"),
        (NumberFormatType::HangulSyllable, "(^6)"),
        (NumberFormatType::CircledDigit, "^7"),
        (NumberFormatType::CircledHangulSyllable, "^8"),
        (NumberFormatType::Digit, "^9."),
        (NumberFormatType::Digit, "^:."),
    ];

    /// The default template (and the government template inheriting it):
    /// the outline is the first numbering, untouched; numbered items use the
    /// second; each bullet level its own glyph; every level 20pt deeper;
    /// continuations and code 20pt past the item's margin, at its text, with
    /// no list; the role
    /// entries' own shapes unchanged; a second application adds nothing. No
    /// item has a first-line indent: Hancom aligns wrapped lines to the text
    /// after the marker by itself and adds any indent on top of that.
    /// 이것을 실패시키는 것: 수준 여백 계산 · 수준별 기호 선택 · 개요 슬롯 변경 · 재적용 시
    /// 모양 추가(`list_shape` 를 늘 push) · `default.yaml` 목록 스타일 셋 중 어느 것에든
    /// `first_line: -10pt` · 이어지는 문단 여백에서 기호 폭 빼기 · `default.yaml` 번호 정의의
    /// 어느 수준이든 십진수로 되돌리기 · 수준 10 의 글을 `^10.` 으로 되돌리기.
    #[test]
    fn default_template_derives_list_levels() {
        for (template, others) in [
            (builtin_default().unwrap(), vec![]),
            (builtin_gov_proposal().unwrap(), vec![builtin_default().unwrap()]),
        ] {
            let resolved_before = {
                let provider: HashMap<String, Template> =
                    others.iter().map(|t| (t.meta.name.clone(), t.clone())).collect();
                let resolved = resolve_template(&template, &provider).unwrap();
                StyleRegistry::from_template(&resolved).unwrap()
            };
            let (mut registry, shapes) = derived(&template, &others).unwrap();
            assert_eq!(registry.numberings[0], NumberingDef::default_outline());
            let numbered = &registry.numberings[1];
            assert_eq!((numbered.id, numbered.start, numbered.levels.len()), (2, 0, 10));
            for (i, head) in numbered.levels.iter().enumerate() {
                assert_eq!(head.start, 1);
                assert_eq!(head.level, i as u32 + 1);
                assert_eq!((head.num_format, head.text.as_str()), NUMBERED_LEVELS[i]);
                assert!(!head.checkable);
            }
            let glyphs: Vec<&str> =
                registry.bullets.iter().map(|b| b.bullet_char.as_str()).collect();
            assert_eq!(glyphs, ["•", "◦", "▪", "•", "◦", "▪", "•", "◦", "▪", "•", "☐"]);
            assert_eq!(registry.bullets[10].checked_char.as_deref(), Some("☑"));
            let shape = |e: StyleEntry| registry.para_shape(e.para_shape_id).unwrap().clone();
            let check = registry.get_style("check_item").copied().unwrap();
            for level in 0..10u8 {
                let l = usize::from(level);
                let left = 2000 * (i32::from(level) + 1);
                let item = |e: StyleEntry, list| {
                    let p = shape(e);
                    assert_eq!(p.list, Some(list), "level {level}");
                    assert_eq!((p.indent_left.as_i32(), p.indent_first_line.as_i32()), (left, 0));
                };
                item(
                    shapes.bullet.unwrap()[l],
                    ParagraphListRef::Bullet { bullet_id: BulletIndex::new(l), level },
                );
                item(
                    shapes.number.unwrap()[l],
                    ParagraphListRef::Number { numbering_id: NumberingIndex::new(1), level },
                );
                for (array, checked) in [(shapes.unchecked, false), (shapes.checked, true)] {
                    item(
                        array.unwrap()[l],
                        ParagraphListRef::CheckBullet {
                            bullet_id: BulletIndex::new(10),
                            level,
                            checked,
                        },
                    );
                    assert_eq!(array.unwrap()[l].style_ref(), check.style_ref());
                }
                for (entry, name, role) in [
                    (
                        shapes.continuation[l],
                        list_continuation_style_name(level, None).unwrap(),
                        "list_item",
                    ),
                    (
                        shapes.code_continuation[l],
                        code_continuation_style_name(level, None).unwrap(),
                        "code",
                    ),
                ] {
                    let p = shape(entry);
                    assert_eq!(p.list, None);
                    assert_eq!(
                        (p.indent_left.as_i32(), p.indent_first_line.as_i32()),
                        (left + 2000, 0)
                    );
                    assert_eq!(name_of(&registry, entry), name);
                    let role = registry.get_style(role).unwrap();
                    assert_eq!(entry.char_shape_id, role.char_shape_id);
                }
            }
            for name in ["list_item", "numbered_item", "check_item"] {
                let role = shape(registry.get_style(name).copied().unwrap());
                assert_eq!(role.indent_first_line.as_i32(), 0, "{name}");
            }
            let plain = shape(shapes.plain_fallback);
            assert_eq!(plain.list, None);
            assert_eq!(plain.indent_left.as_i32(), 2000);
            // The roles' own entries and shapes are as the template made them.
            for name in ["body", "list_item", "numbered_item", "check_item", "code", "blockquote"] {
                let before = resolved_before.get_style(name).unwrap();
                assert_eq!(registry.get_style(name), Some(before), "{name}");
                assert_eq!(
                    registry.para_shape(before.para_shape_id),
                    resolved_before.para_shape(before.para_shape_id),
                    "{name}"
                );
            }
            let count = registry.para_shape_count();
            let names =
                resolve_markdown_style_names(&template_resolved(&template, &others)).unwrap();
            assert_eq!(apply_markdown_list_levels(&mut registry, &names).unwrap(), shapes);
            assert_eq!(registry.para_shape_count(), count);
        }
    }

    fn template_resolved(template: &Template, others: &[Template]) -> Template {
        let provider: HashMap<String, Template> =
            others.iter().map(|t| (t.meta.name.clone(), t.clone())).collect();
        resolve_template(template, &provider).unwrap()
    }

    const STYLE: &str = "    char_shape: { font: Test, size: 10pt }\n";

    fn yaml(styles: &str, defs: &str, mapping: &str) -> Template {
        Template::from_yaml(&format!(
            "meta:\n  name: t\n  version: 1.0.0\nstyles:\n  body:\n{STYLE}    para_shape: {{ alignment: Left }}\n  code:\n{STYLE}    para_shape: {{ alignment: Left }}\n{styles}{defs}markdown_mapping:\n{mapping}"
        ))
        .unwrap()
    }

    fn style(name: &str, list: &str) -> String {
        format!("  {name}:\n{STYLE}    para_shape:\n      indent: {{ left: 10pt }}\n      list: {list}\n")
    }

    /// A template's own first-line indent reaches the items of every kind and
    /// level as written; only the continuations stay at 0.
    /// 이것을 실패시키는 것: `shape.indent_first_line = first_line` 을 `HwpUnit::ZERO` 로.
    #[test]
    fn template_first_line_indent_reaches_every_item() {
        let styles = format!(
            "{}{}{}",
            style("list_item", "{ kind: bullet, bullet_id: 5, level: 0 }")
                .replace("left: 10pt", "left: 10pt, first_line: -3pt"),
            style("numbered_item", "{ kind: number, numbering_id: 2, level: 0 }"),
            style("check_item", "{ kind: check_bullet, bullet_id: 7, level: 0, checked: false }"),
        );
        let defs = format!("numberings:\n{}{}{BULLETS}", numbering(1), numbering(2));
        let template = yaml(&styles, &defs, "  list_item: list_item\n");
        let (registry, shapes) = derived(&template, &[]).unwrap();
        let first_line = |e: StyleEntry| {
            registry.para_shape(e.para_shape_id).unwrap().indent_first_line.as_i32()
        };
        for l in 0..10 {
            for items in [shapes.bullet, shapes.number, shapes.unchecked, shapes.checked] {
                assert_eq!(first_line(items.unwrap()[l]), -300, "level {l}");
            }
            assert_eq!(first_line(shapes.continuation[l]), 0, "level {l}");
        }
    }

    const BULLETS: &str = concat!(
        "bullets:\n",
        "  - { id: 5, bullet_char: a, use_image: false, para_head: { start: 0, level: 1, num_format: Digit, text: '', checkable: false } }\n",
        "  - { id: 30, bullet_char: b, use_image: false, para_head: { start: 0, level: 1, num_format: Digit, text: '', checkable: false } }\n",
        "  - { id: 7, bullet_char: c, checked_char: d, use_image: false, para_head: { start: 0, level: 1, num_format: Digit, text: '', checkable: true } }\n",
    );

    /// A numbering with levels 1 to `levels`.
    fn numbering_of(id: u32, levels: u32) -> String {
        let heads: Vec<String> = (1..=levels)
            .map(|l| format!("{{ start: 1, level: {l}, num_format: Digit, text: '^{l}.', checkable: false }}"))
            .collect();
        format!("  - {{ id: {id}, start: 0, levels: [{}] }}\n", heads.join(", "))
    }

    fn numbering(id: u32) -> String {
        numbering_of(id, 10)
    }

    /// A numbering missing a level, or with its levels out of order, cannot
    /// be the numbered item's; the same numbering with all ten levels can.
    /// 이것을 실패시키는 것: 수준 검사 삭제 · 순서 검사 삭제.
    #[test]
    fn numbering_without_every_level_is_rejected() {
        let styles = format!(
            "{}{}",
            style("list_item", "null"),
            style("numbered_item", "{ kind: number, numbering_id: 40, level: 0 }")
        );
        let reversed = numbering_of(40, 10)
            .replace("level: 1,", "level: 0,")
            .replace("level: 2,", "level: 1,")
            .replace("level: 0,", "level: 2,");
        for (defs, ok) in [
            (numbering_of(40, 1), false),
            (numbering_of(40, 9), false),
            (reversed, false),
            (numbering_of(40, 10), true),
        ] {
            let template =
                yaml(&styles, &format!("numberings:\n{}{defs}", numbering(20)), "  body: body\n");
            assert_eq!(derived(&template, &[]).is_ok(), ok, "{defs}");
        }
    }

    /// Definitions are found by their declared ids where the registry put
    /// them, never by the id as a position: numberings 20 (the outline) and
    /// 40 merged in id order are positions 0 and 1; sparse bullet ids in
    /// `bullet_levels` pick their bullets; a style shared by a heading and
    /// the numbered item keeps its own entry and shape.
    /// 이것을 실패시키는 것: 선언 id 를 위치로 쓰기 · 번호 역할 공유 시 entry 덮어쓰기.
    #[test]
    fn list_roles_resolve_declared_ids_by_position() {
        let parent = Template::from_yaml(&format!(
            "meta:\n  name: parent\n  version: 1.0.0\nstyles:\n  body:\n{STYLE}numberings:\n{}",
            numbering(20)
        ))
        .unwrap();
        let mut child = yaml(
            &format!(
                "{}{}",
                style("list_item", "{ kind: bullet, bullet_id: 30, level: 0 }"),
                style("item", "{ kind: number, numbering_id: 40, level: 0 }")
            ),
            &format!("numberings:\n{}{BULLETS}", numbering(40)),
            "  numbered_item: item\n  heading3: item\n  bullet_levels: [30, 5, 30, 5, 30, 5, 30, 5, 30, 5]\n",
        );
        child.meta.extends = Some("parent".into());
        let before =
            StyleRegistry::from_template(&template_resolved(&child, std::slice::from_ref(&parent)))
                .unwrap();
        let (registry, shapes) = derived(&child, &[parent]).unwrap();
        assert_eq!(registry.numberings.iter().map(|n| n.id).collect::<Vec<_>>(), [20, 40]);
        assert_eq!(
            registry.para_shape(shapes.number.unwrap()[2].para_shape_id).unwrap().list,
            Some(ParagraphListRef::Number { numbering_id: NumberingIndex::new(1), level: 2 })
        );
        let bullets: Vec<_> = shapes
            .bullet
            .unwrap()
            .iter()
            .map(|e| match registry.para_shape(e.para_shape_id).unwrap().list {
                Some(ParagraphListRef::Bullet { bullet_id, .. }) => bullet_id.get(),
                other => panic!("{other:?}"),
            })
            .collect();
        // Merged in id order, bullets 5, 7 and 30 are positions 0, 1 and 2.
        assert_eq!(registry.bullets.iter().map(|b| b.id).collect::<Vec<_>>(), [5, 7, 30]);
        assert_eq!(bullets, [2, 0, 2, 0, 2, 0, 2, 0, 2, 0]);
        let item = before.get_style("item").unwrap();
        assert_eq!(registry.get_style("item"), Some(item));
        assert_eq!(registry.para_shape(item.para_shape_id), before.para_shape(item.para_shape_id));
    }

    /// Wrong list roles are template errors: an unknown, a checkable or a
    /// missing level in `bullet_levels`, `bullet_levels` with no bullet
    /// list item, a check item without a check bullet, a numbered item on
    /// the first numbering (the outline's, declared id 1 or not), the only
    /// numbering used by the numbered item.
    /// 이것을 실패시키는 것: 길이 검사 · 체크 정의 검사 · 첫 슬롯 검사 · 종류 검사 각각 삭제.
    #[test]
    fn invalid_list_roles_are_rejected() {
        let bullet = style("list_item", "{ kind: bullet, bullet_id: 5, level: 0 }");
        let ten = |ids: &str| format!("  bullet_levels: [{ids}]\n");
        let numbered = |id| {
            style("numbered_item", &format!("{{ kind: number, numbering_id: {id}, level: 0 }}"))
        };
        let cases = [
            (bullet.clone(), BULLETS.to_string(), ten("5, 5, 5, 5, 5, 5, 5, 5, 5, 99")),
            (bullet.clone(), BULLETS.to_string(), ten("5, 5, 5, 5, 5, 5, 5, 5, 5, 7")),
            (bullet.clone(), BULLETS.to_string(), ten("5, 5, 5, 5, 5, 5, 5, 5, 5")),
            (bullet.clone(), BULLETS.to_string(), ten("5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5")),
            (style("list_item", "null"), BULLETS.to_string(), ten("5, 5, 5, 5, 5, 5, 5, 5, 5, 5")),
            (
                format!(
                    "{bullet}{}",
                    style("check_item", "{ kind: bullet, bullet_id: 30, level: 0 }")
                ),
                BULLETS.to_string(),
                String::new(),
            ),
            (
                format!("{bullet}{}", numbered(1)),
                format!("numberings:\n{}{}{BULLETS}", numbering(1), numbering(2)),
                String::new(),
            ),
            (
                format!("{bullet}{}", numbered(3)),
                format!("numberings:\n{}{BULLETS}", numbering(3)),
                String::new(),
            ),
        ];
        for (styles, defs, mapping) in cases {
            let template = yaml(&styles, &defs, &format!("  list_item: list_item\n{mapping}"));
            assert!(derived(&template, &[]).is_err(), "{styles}{mapping}");
        }
        // The same template with valid roles derives.
        let template = yaml(
            &format!("{bullet}{}", numbered(2)),
            &format!("numberings:\n{}{}{BULLETS}", numbering(1), numbering(2)),
            &format!("  list_item: list_item\n{}", ten("5, 30, 5, 30, 5, 30, 5, 30, 5, 30")),
        );
        assert!(derived(&template, &[]).is_ok());
    }

    /// A restart copies the numbered items' numbering once, after every
    /// existing one (the outline's first slot and the existing shapes do not
    /// move), starting at 1, and refers the ten copied shapes to it; each
    /// restart is a group of its own; only start 1 is taken, and an id past
    /// the largest that cannot be made is an error.
    /// 이것을 실패시키는 것: 시작 검사 삭제 · 기존 정의 재사용 · overflow 를 포화로 ·
    /// 수준 바꾸기.
    #[test]
    fn numbering_restart_copies_one_group() {
        let (mut registry, shapes) = derived(&builtin_default().unwrap(), &[]).unwrap();
        let base = shapes.number.unwrap();
        let before = registry.clone();
        let first = restart_markdown_numbering(&mut registry, &base, 1).unwrap();
        let second = restart_markdown_numbering(&mut registry, &base, 1).unwrap();
        assert_eq!(registry.numberings.len(), before.numberings.len() + 2);
        assert_eq!(registry.numberings[0], before.numberings[0]);
        assert_eq!(registry.para_shapes[..before.para_shapes.len()], before.para_shapes[..]);
        for (group, entries, id) in [(2, first, 3), (3, second, 4)] {
            let copy = &registry.numberings[group];
            assert_eq!((copy.id, copy.start), (id, 1));
            for (head, original) in copy.levels.iter().zip(&before.numberings[1].levels) {
                assert_eq!(
                    (head.start, head.level, &head.text),
                    (1, original.level, &original.text)
                );
                assert_eq!(head.num_format, original.num_format);
            }
            let formats: Vec<_> =
                copy.levels.iter().map(|h| (h.num_format, h.text.as_str())).collect();
            assert_eq!(formats, NUMBERED_LEVELS);
            for (level, (entry, original)) in entries.iter().zip(&base).enumerate() {
                let shape = registry.para_shape(entry.para_shape_id).unwrap();
                assert_eq!(
                    shape.list,
                    Some(ParagraphListRef::Number {
                        numbering_id: NumberingIndex::new(group),
                        level: level as u8,
                    })
                );
                let original_shape = registry.para_shape(original.para_shape_id).unwrap();
                assert_eq!(
                    ParaShape { list: None, ..shape.clone() },
                    ParaShape { list: None, ..original_shape.clone() }
                );
                assert_eq!(entry.style_ref(), original.style_ref());
            }
        }
        assert!(restart_markdown_numbering(&mut registry, &base, 3).is_err());
        assert!(restart_markdown_numbering(&mut registry, &shapes.bullet.unwrap(), 1).is_err());
        registry.numberings.last_mut().unwrap().id = u32::MAX;
        assert!(restart_markdown_numbering(&mut registry, &base, 1).is_err());
    }

    /// A numbered or check item role is named, or a style of its role's own
    /// name; nothing else stands in, so a template without one has no such
    /// items. The list item role still falls back to body.
    /// 이것을 실패시키는 것: body 로 대신하기.
    #[test]
    fn list_roles_fall_back_only_to_their_own_name() {
        let template = yaml("", "", "  body: body\n");
        let (_, shapes) = derived(&template, &[]).unwrap();
        assert_eq!((shapes.bullet, shapes.number, shapes.checked), (None, None, None));
        let names = resolve_markdown_style_names(&template).unwrap();
        assert_eq!((names.numbered_item, names.check_item), (None, None));
        assert_eq!(names.list_item.as_deref(), Some("body"));
        let template = yaml(
            &style("numbered_item", "{ kind: number, numbering_id: 2, level: 0 }"),
            &format!("numberings:\n{}{}", numbering(1), numbering(2)),
            "  body: body\n",
        );
        let names = resolve_markdown_style_names(&template).unwrap();
        assert_eq!(names.numbered_item.as_deref(), Some("numbered_item"));
        assert!(derived(&template, &[]).unwrap().1.number.is_some());
    }

    #[test]
    fn incomplete_or_unknown_mapping_returns_error() {
        // 이것을 실패시키는 것: 역할 검증 삭제 또는 오류를 panic으로 교체.
        for name in [None, Some("absent".to_owned())] {
            let mut registry = StyleRegistry::with_fonts(Vec::new());
            let names = MarkdownMapping { heading1: name.clone(), ..Default::default() };
            let error = apply_markdown_heading_levels(&mut registry, &names).unwrap_err();
            assert!(
                matches!(error, BlueprintError::InvalidMappingReference { mapping_field, style_name }
                if mapping_field == "heading1" && style_name == name.unwrap_or_default())
            );
        }
    }

    fn text_template(names: &[&str]) -> Template {
        let mut yaml = "meta:\n  name: text_roles\nstyles:\n".to_string();
        for name in names {
            yaml.push_str(&format!(
                "  {name}:\n    char_shape: {{ font: 한컴바탕, size: 10pt }}\n"
            ));
        }
        Template::from_yaml(&yaml).unwrap()
    }

    // 이것을 실패시키는 것: 예약 이름 검사 삭제, 모든 이름을 이어지는 글로 판정,
    // 예약 접두사 전체 허용, 수준 상한 없이 숫자 허용, 생성 이름 왕복 비교 생략.
    #[test]
    fn a_reserved_style_shared_with_a_heading_continues_with_itself() {
        let reserved = [
            "__hwpforge_md_footnote",
            "__hwpforge_md_endnote",
            "__hwpforge_md_list_continuation_level_0",
            "__hwpforge_md_code_continuation_level_0",
            "__hwpforge_md_list_plain",
        ];
        let mut template = text_template(&[
            "body",
            reserved[0],
            reserved[1],
            reserved[2],
            reserved[3],
            reserved[4],
            "heading6",
        ]);
        template.markdown_mapping = Some(MarkdownMapping {
            heading1: Some(reserved[0].into()),
            heading2: Some(reserved[1].into()),
            heading3: Some(reserved[2].into()),
            heading4: Some(reserved[3].into()),
            heading5: Some(reserved[4].into()),
            ..Default::default()
        });
        for registry in
            [StyleRegistry::from_template(&template).unwrap(), derived(&template, &[]).unwrap().0]
        {
            let body = registry.get_style("body").unwrap().style_ref();
            assert_eq!(registry.body_style(), Some(body));
            for name in reserved {
                assert_eq!(registry.get_style(name).unwrap().next_style(), None, "{name}");
            }
            assert_eq!(registry.get_style("heading6").unwrap().next_style(), Some(body));
            assert_eq!(registry.get_style("body").unwrap().next_style(), None);
        }
        let mut template =
            text_template(&["body", "__hwpforge_md_x", "__hwpforge_md_list_continuation_level_10"]);
        template.markdown_mapping = Some(MarkdownMapping {
            heading1: Some("__hwpforge_md_x".into()),
            heading2: Some("__hwpforge_md_list_continuation_level_10".into()),
            ..Default::default()
        });
        for registry in
            [StyleRegistry::from_template(&template).unwrap(), derived(&template, &[]).unwrap().0]
        {
            let body = registry.get_style("body").unwrap().style_ref();
            for name in ["__hwpforge_md_x", "__hwpforge_md_list_continuation_level_10"] {
                assert_eq!(registry.get_style(name).unwrap().next_style(), Some(body), "{name}");
            }
        }
        let names = resolve_markdown_style_names(&template).unwrap();
        for name in
            ["__hwpforge_md_list_continuation_level_9", "__hwpforge_md_code_continuation_level_9"]
        {
            assert!(continues_with_itself(name, &names), "{name}");
        }
        for name in [
            "__hwpforge_md_list_continuation_level_07",
            "__hwpforge_md_code_continuation_level_10",
            "__hwpforge_md_list_plain_2",
            "__hwpforge_md_footnote_x",
            "__hwpforge_md_",
        ] {
            assert!(!continues_with_itself(name, &names), "{name}");
        }
    }

    // 이것을 실패시키는 것: 제목을 셋으로 줄이기, 이어지는 역할에도 다음 본문을 지정하기.
    #[test]
    fn heading_roles_continue_with_the_body_style() {
        for (template, others) in [
            (builtin_default().unwrap(), vec![]),
            (builtin_gov_proposal().unwrap(), vec![builtin_default().unwrap()]),
        ] {
            let (registry, _) = derived(&template, &others).unwrap();
            let body = registry.get_style("body").unwrap().style_ref();
            assert_eq!(registry.body_style(), Some(body));
            for level in 1..=6 {
                assert_eq!(
                    registry.get_style(&format!("heading{level}")).unwrap().next_style(),
                    Some(body),
                    "heading{level}"
                );
            }
            for name in [
                "body",
                "code",
                "blockquote",
                "list_item",
                "numbered_item",
                "check_item",
                "__hwpforge_md_list_plain",
            ] {
                assert_eq!(registry.get_style(name).unwrap().next_style(), None, "{name}");
            }
            for level in 0..10 {
                for name in [
                    list_continuation_style_name(level, None).unwrap(),
                    code_continuation_style_name(level, None).unwrap(),
                ] {
                    assert_eq!(registry.get_style(&name).unwrap().next_style(), None, "{name}");
                }
            }
        }
    }

    // 이것을 실패시키는 것: 이어지는 역할 여섯의 공유 검사 삭제.
    #[test]
    fn a_heading_role_sharing_a_text_style_continues_with_itself() {
        let single = text_template(&["body"]);
        let mut shared = text_template(&["body", "list_item"]);
        shared.markdown_mapping =
            Some(MarkdownMapping { heading1: Some("list_item".into()), ..Default::default() });
        for (template, name) in [(single, "body"), (shared, "list_item")] {
            let (registry, _) = derived(&template, &[]).unwrap();
            assert_eq!(registry.get_style(name).unwrap().next_style(), None);
            assert_eq!(
                registry.body_style(),
                Some(registry.get_style("body").unwrap().style_ref())
            );
        }
    }

    // 이것을 실패시키는 것: 같은 이름 재등록에서 다음 스타일을 None으로 초기화.
    #[test]
    fn registering_a_name_again_keeps_its_next_style() {
        let (mut registry, _) = derived(&builtin_default().unwrap(), &[]).unwrap();
        let entry = *registry.get_style("heading1").unwrap();
        registry
            .register_style(
                "heading1".into(),
                entry.char_shape_id,
                entry.para_shape_id,
                entry.font_id,
            )
            .unwrap();
        assert_eq!(
            registry.get_style("heading1").unwrap().next_style(),
            Some(registry.get_style("body").unwrap().style_ref())
        );
        assert_eq!(registry.get_style("heading1").unwrap().style_ref(), entry.style_ref());
    }

    // 이것을 실패시키는 것: None 필드 직렬화 생략 삭제, 역할 필드에 serde(skip) 적용.
    #[test]
    fn the_registry_serializes_text_roles_only_when_set() {
        let template = text_template(&["text"]);
        let mut registry = StyleRegistry::with_fonts(vec![hwpforge_foundation::FontId::new(
            "한컴바탕".to_string(),
        )
        .unwrap()]);
        registry
            .char_shapes
            .push(template.styles["text"].char_shape.as_ref().unwrap().resolve("text").unwrap());
        registry.para_shapes.push(ParaShape::default());
        registry
            .register_style(
                "text".into(),
                hwpforge_foundation::CharShapeIndex::new(0),
                ParaShapeIndex::new(0),
                hwpforge_foundation::FontIndex::new(0),
            )
            .unwrap();
        let old_json = concat!(
            r##"{"fonts":["한컴바탕"],"char_shapes":[{"font":"한컴바탕","size":"10pt","bold":false,"italic":false,"##,
            r##""color":"#000000","underline_type":"None","underline_shape":"Solid","strikeout_shape":"None","##,
            r##""outline":"None","shadow":{"kind":"None","color":"#C0C0C0","offset_x":10,"offset_y":10},"##,
            r##""emboss":"None","engrave":"None","vertical_position":"Normal","emphasis":"None","ratio":100,"##,
            r##""spacing":0,"rel_sz":100,"offset":0,"use_kerning":false,"use_font_space":false}],"##,
            r##""para_shapes":[{"alignment":"Left","line_spacing_type":"Percentage","line_spacing_value":0.0,"##,
            r##""space_before":"0pt","space_after":"0pt","indent_left":"0pt","indent_right":"0pt","##,
            r##""indent_first_line":"0pt","break_type":"None","keep_with_next":false,"keep_lines_together":false,"##,
            r##""widow_orphan":false,"tab_def_id":0}],"style_entries":{"text":{"style_ref":0,"char_shape_id":0,"##,
            r##""para_shape_id":0,"font_id":0}}}"##,
        );
        assert_eq!(serde_json::to_string(&registry).unwrap(), old_json);
        let old: StyleRegistry = serde_json::from_str(old_json).unwrap();
        assert_eq!(old.body_style(), None);
        assert_eq!(old.get_style("text").unwrap().next_style(), None);
        let (registry, _) = derived(&builtin_default().unwrap(), &[]).unwrap();
        let json = serde_json::to_string(&registry).unwrap();
        assert_eq!(serde_json::from_str::<StyleRegistry>(&json).unwrap(), registry);
        let value = serde_json::to_value(&registry).unwrap();
        assert!(value.get("body_style").is_some());
        assert!(value["style_entries"]["heading1"].get("next_style").is_some());
    }

    // 이것을 실패시키는 것: 템플릿 역할 표시 생략, 본문 이름 대신 첫 스타일 사용,
    // body 이름을 명시 매핑보다 우선하기, 템플릿 호출에서 제목 역할 생략.
    #[test]
    fn a_template_registry_reads_roles_as_markdown_does() {
        let default = builtin_default().unwrap();
        let fallback = text_template(&["title", "mono", "text"]);
        let mut mapped = text_template(&["body", "alt", "heading1"]);
        mapped.markdown_mapping =
            Some(MarkdownMapping { body: Some("alt".into()), ..Default::default() });
        let conventional = text_template(&["title", "body", "heading1"]);
        for (template, expected, next_styles) in [
            (
                default,
                "body",
                &[
                    ("body", None),
                    ("heading1", Some("body")),
                    ("heading2", Some("body")),
                    ("heading3", Some("body")),
                    ("code", None),
                    ("blockquote", None),
                    ("list_item", None),
                    ("heading4", Some("body")),
                    ("heading5", Some("body")),
                    ("heading6", Some("body")),
                    ("numbered_item", None),
                    ("check_item", None),
                ][..],
            ),
            (fallback, "title", &[("title", None), ("mono", None), ("text", None)][..]),
            (mapped, "alt", &[("body", None), ("alt", None), ("heading1", Some("alt"))][..]),
            (
                conventional,
                "body",
                &[("title", None), ("body", None), ("heading1", Some("body"))][..],
            ),
        ] {
            let registry = StyleRegistry::from_template(&template).unwrap();
            let body = registry.get_style(expected).unwrap().style_ref();
            assert_eq!(registry.body_style(), Some(body), "{expected}");
            let names = resolve_markdown_style_names(&template).unwrap();
            assert_eq!(
                registry.body_style(),
                Some(registry.get_style(names.body.as_deref().unwrap()).unwrap().style_ref())
            );
            assert_eq!(registry.style_entries().len(), next_styles.len());
            for (name, next) in next_styles {
                assert_eq!(
                    registry.get_style(name).unwrap().next_style(),
                    next.map(|next| registry.get_style(next).unwrap().style_ref()),
                    "{name}"
                );
            }
        }
        assert_eq!(StyleRegistry::with_fonts(vec![]).body_style(), None);
    }

    // 이것을 실패시키는 것: 전용 제목만 또는 개요 문단 모양인 제목만 다음 본문 지정.
    #[test]
    fn a_heading_style_shared_by_several_levels_continues_with_body() {
        let mut template = builtin_default().unwrap();
        for name in ["heading4", "heading5", "heading6"] {
            template.styles.shift_remove(name);
        }
        let mapping = template.markdown_mapping.as_mut().unwrap();
        mapping.heading4 = None;
        mapping.heading5 = None;
        mapping.heading6 = None;
        let (registry, _) = derived(&template, &[]).unwrap();
        let entry = registry.get_style("heading3").unwrap();
        assert_eq!(registry.para_shape(entry.para_shape_id).unwrap().list, None);
        assert_eq!(entry.next_style(), Some(registry.get_style("body").unwrap().style_ref()));
    }

    // 이것을 실패시키는 것: 목록 없는 제목만 다음 본문 지정.
    #[test]
    fn a_heading_style_with_its_own_list_continues_with_body() {
        let mut template = builtin_default().unwrap();
        template.styles.get_mut("heading3").unwrap().para_shape.as_mut().unwrap().list =
            Some(crate::style::PartialParagraphListRef::Number { numbering_id: 1, level: 0 });
        let resolved = resolve_template(&template, &HashMap::new()).unwrap();
        let mut registry = StyleRegistry::from_template(&resolved).unwrap();
        let (_, conflicts) = apply_markdown_heading_levels(
            &mut registry,
            resolved.markdown_mapping.as_ref().unwrap(),
        )
        .unwrap();
        assert!(conflicts.contains(&(3, "heading3".into())));
        assert_eq!(
            registry.get_style("heading3").unwrap().next_style(),
            Some(registry.get_style("body").unwrap().style_ref())
        );
    }

    // 이것을 실패시키는 것: 역할 재적용에서 이전 다음 스타일 초기화 삭제.
    #[test]
    fn applying_another_mapping_replaces_the_previous_roles() {
        let template = text_template(&["body", "alt", "heading1", "list_item"]);
        let mut names = resolve_markdown_style_names(&template).unwrap();
        let mut registry = StyleRegistry::from_template(&template).unwrap();
        apply_markdown_heading_levels(&mut registry, &names).unwrap();
        names.body = Some("alt".into());
        names.heading1 = Some("alt".into());
        names.list_item = Some("heading1".into());
        apply_markdown_heading_levels(&mut registry, &names).unwrap();
        let alt = registry.get_style("alt").unwrap().style_ref();
        assert_eq!(registry.body_style(), Some(alt));
        assert_eq!(registry.get_style("heading1").unwrap().next_style(), None);
        assert_eq!(registry.get_style("alt").unwrap().next_style(), None);
        let before: Vec<_> =
            registry.style_entries().values().map(StyleEntry::next_style).collect();
        apply_markdown_heading_levels(&mut registry, &names).unwrap();
        assert_eq!(registry.body_style(), Some(alt));
        assert_eq!(
            registry.style_entries().values().map(StyleEntry::next_style).collect::<Vec<_>>(),
            before
        );
    }

    // 이것을 실패시키는 것: 템플릿 호출에서만 제목 4–6 역할 표시 생략.
    #[test]
    fn applying_markdown_roles_after_from_template_changes_no_role() {
        for (template, others) in [
            (builtin_default().unwrap(), vec![]),
            (builtin_gov_proposal().unwrap(), vec![builtin_default().unwrap()]),
            (text_template(&["title", "mono", "text"]), vec![]),
        ] {
            let provider: HashMap<String, Template> =
                others.iter().map(|t| (t.meta.name.clone(), t.clone())).collect();
            let resolved = resolve_template(&template, &provider).unwrap();
            let before = StyleRegistry::from_template(&resolved).unwrap();
            let mut after = before.clone();
            apply_markdown_heading_levels(&mut after, resolved.markdown_mapping.as_ref().unwrap())
                .unwrap();
            assert_eq!(before.body_style(), after.body_style());
            for (name, entry) in before.style_entries() {
                assert_eq!(
                    entry.next_style(),
                    after.get_style(name).unwrap().next_style(),
                    "{name}"
                );
            }
            if others.is_empty() {
                let raw = StyleRegistry::from_template(&template).unwrap();
                assert_eq!(raw.body_style(), before.body_style());
                for (name, entry) in raw.style_entries() {
                    assert_eq!(
                        entry.next_style(),
                        before.get_style(name).unwrap().next_style(),
                        "{name}"
                    );
                }
            }
        }
    }

    // 이것을 실패시키는 것: select_names의 각주·미주 검증 한 줄 삭제.
    #[test]
    fn note_mapping_name_validation_is_independent() {
        for role in ["footnote", "endnote"] {
            for missing in ["missing", ""] {
                let mut template = text_template(&["body"]);
                let mut mapping = MarkdownMapping::default();
                match role {
                    "footnote" => mapping.footnote = Some(missing.into()),
                    _ => mapping.endnote = Some(missing.into()),
                }
                template.markdown_mapping = Some(mapping);
                let error = resolve_markdown_style_names(&template).unwrap_err();
                assert_eq!(error.blueprint_code().to_string(), "E3010");
                assert!(
                    matches!(error, BlueprintError::InvalidMappingReference { mapping_field, style_name }
                    if mapping_field == role && style_name == missing)
                );
            }
        }
    }

    // 이것을 실패시키는 것: 명시→공개→예약 선택 순서 교환, 누락을 body로 대체.
    #[test]
    fn note_mapping_selection_uses_explicit_public_then_reserved_names() {
        for (style_names, explicit, expected) in [
            (vec!["body"], false, (None, None)),
            (
                vec!["body", "__hwpforge_md_footnote", "__hwpforge_md_endnote"],
                false,
                (Some("__hwpforge_md_footnote"), Some("__hwpforge_md_endnote")),
            ),
            (
                vec![
                    "body",
                    "footnote",
                    "endnote",
                    "__hwpforge_md_footnote",
                    "__hwpforge_md_endnote",
                ],
                false,
                (Some("footnote"), Some("endnote")),
            ),
            (
                vec![
                    "body",
                    "chosen_note",
                    "chosen_end",
                    "footnote",
                    "endnote",
                    "__hwpforge_md_footnote",
                    "__hwpforge_md_endnote",
                ],
                true,
                (Some("chosen_note"), Some("chosen_end")),
            ),
        ] {
            let mut template = text_template(&style_names);
            if explicit {
                template.markdown_mapping = Some(MarkdownMapping {
                    footnote: Some("chosen_note".into()),
                    endnote: Some("chosen_end".into()),
                    ..Default::default()
                });
            }
            let mapping = resolve_markdown_style_names(&template).unwrap();
            assert_eq!((mapping.footnote.as_deref(), mapping.endnote.as_deref()), expected);
            assert_eq!(
                (mapping.numbered_item, mapping.check_item, mapping.bullet_levels),
                (None, None, None)
            );
        }
    }

    // 이것을 실패시키는 것: 각 진입의 주석 공유 역할 제외(원래 문단 모양·자기 이어쓰기 손실).
    #[test]
    fn note_roles_shared_with_headings_keep_identity_and_original_shapes() {
        for role in ["footnote", "endnote"] {
            let mut template = text_template(&["body", "note_text"]);
            let mut names = MarkdownMapping {
                heading1: Some("note_text".into()),
                heading2: Some("body".into()),
                heading3: Some("body".into()),
                heading4: Some("body".into()),
                heading5: Some("body".into()),
                heading6: Some("body".into()),
                ..Default::default()
            };
            match role {
                "footnote" => names.footnote = Some("note_text".into()),
                _ => names.endnote = Some("note_text".into()),
            }
            template.markdown_mapping = Some(names);
            let names = resolve_markdown_style_names(&template).unwrap();
            let mut registry = StyleRegistry::from_template(&template).unwrap();
            assert_eq!(registry.get_style("note_text").unwrap().next_style(), None);
            assert_eq!(registry.body_style(), Some(hwpforge_foundation::StyleRef::new(0)));
            let (shapes, _) = apply_markdown_heading_levels(&mut registry, &names).unwrap();
            let entry = registry.get_style("note_text").unwrap();
            assert_eq!(entry.para_shape_id, ParaShapeIndex::new(1));
            assert_eq!(entry.next_style(), None);
            assert_eq!(registry.para_shape(entry.para_shape_id).unwrap().list, None);
            assert_eq!(
                registry.para_shape(shapes[0]).unwrap().list,
                Some(ParagraphListRef::Outline { level: 0 })
            );
            assert_eq!(registry.body_style(), Some(hwpforge_foundation::StyleRef::new(0)));
        }
    }
    // 이것을 실패시키는 것: 각주·미주 접두사를 본문으로 교체, 정상 수준 거부.
    #[test]
    fn continuation_names_keep_scope_and_canonical_levels() {
        for (role, list0, list9, code0, code9) in [
            (
                None,
                "__hwpforge_md_list_continuation_level_0",
                "__hwpforge_md_list_continuation_level_9",
                "__hwpforge_md_code_continuation_level_0",
                "__hwpforge_md_code_continuation_level_9",
            ),
            (
                Some("footnote"),
                "__hwpforge_md_footnote_list_continuation_level_0",
                "__hwpforge_md_footnote_list_continuation_level_9",
                "__hwpforge_md_footnote_code_continuation_level_0",
                "__hwpforge_md_footnote_code_continuation_level_9",
            ),
            (
                Some("endnote"),
                "__hwpforge_md_endnote_list_continuation_level_0",
                "__hwpforge_md_endnote_list_continuation_level_9",
                "__hwpforge_md_endnote_code_continuation_level_0",
                "__hwpforge_md_endnote_code_continuation_level_9",
            ),
        ] {
            for (level, list, code) in [(0, list0, code0), (9, list9, code9)] {
                assert_eq!(list_continuation_style_name(level, role).unwrap(), list);
                assert_eq!(code_continuation_style_name(level, role).unwrap(), code);
                assert_eq!(parse_list_continuation_style_name(list, role), Some(level));
                assert_eq!(parse_code_continuation_style_name(code, role), Some(level));
                for other in [None, Some("footnote"), Some("endnote")] {
                    if other != role {
                        assert_eq!(parse_list_continuation_style_name(list, other), None);
                        assert_eq!(parse_code_continuation_style_name(code, other), None);
                    }
                }
            }
        }
    }

    // 이것을 실패시키는 것: 수준 상한 삭제·잘못된 역할의 본문 대체·정규 이름 비교 삭제.
    #[test]
    fn continuation_names_reject_invalid_roles_levels_and_spellings() {
        for producer in [list_continuation_style_name, code_continuation_style_name] {
            for level in [10, 255] {
                let error = producer(level, None).unwrap_err();
                assert_eq!(error.blueprint_code().to_string(), "E3006");
                assert!(
                    matches!(error, BlueprintError::StyleResolution { field, .. } if field == "level")
                );
            }
            for role in ["", "memo"] {
                let error = producer(0, Some(role)).unwrap_err();
                assert_eq!(error.blueprint_code().to_string(), "E3006");
                assert!(
                    matches!(error, BlueprintError::StyleResolution { field, .. } if field == "note_role")
                );
            }
        }
        for parser in [parse_list_continuation_style_name, parse_code_continuation_style_name] {
            for name in [
                "__hwpforge_md_list_continuation_level_07",
                "__hwpforge_md_list_continuation_level_+1",
                "__hwpforge_md_list_continuation_level_10",
                "__hwpforge_md_list_continuation_level_1tail",
                "__hwpforge_md_list_continuation_level_",
                "__hwpforge_md_code_continuation_level_07",
                "__hwpforge_md_code_continuation_level_+1",
                "__hwpforge_md_code_continuation_level_10",
                "__hwpforge_md_code_continuation_level_1tail",
                "__hwpforge_md_code_continuation_level_",
                "__hwpforge_md_memo_list_continuation_level_1",
            ] {
                for role in [None, Some("footnote"), Some("endnote"), Some(""), Some("memo")] {
                    assert_eq!(parser(name, role), None, "{name} {role:?}");
                }
            }
        }
    }

    // 이것을 실패시키는 것: 자기 이어쓰기에서 주석 문맥 또는 목록·코드 중 하나 제외.
    #[test]
    fn scoped_continuation_names_continue_with_their_own_identity() {
        let names = MarkdownMapping::default();
        for name in [
            "__hwpforge_md_footnote_list_continuation_level_0",
            "__hwpforge_md_endnote_list_continuation_level_9",
            "__hwpforge_md_footnote_code_continuation_level_9",
            "__hwpforge_md_endnote_code_continuation_level_0",
        ] {
            assert!(continues_with_itself(name, &names), "{name}");
        }
        assert!(!continues_with_itself(
            "__hwpforge_md_footnote_list_continuation_level_07",
            &names
        ));
    }
}
