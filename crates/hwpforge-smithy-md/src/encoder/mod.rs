//! Core -> Markdown encoders.

pub(crate) mod guard;
#[cfg(test)]
mod guarded_tests;
mod list_format;
#[cfg(test)]
mod located_warning_tests;
#[cfg(test)]
mod representation_loss_tests;

/// [`MdWarning::ListSemanticsLost`] reason when reading Markdown: a heading
/// or rule a list item held is a paragraph outside the item.
pub(crate) const ITEM_BLOCK_DETACHED: &str = "item_block_detached";
#[cfg(test)]
mod list_semantics_tests;
mod lossless;
mod lossy;
mod markup;
#[cfg(test)]
mod markup_safety_tests;
mod measure;
#[cfg(test)]
mod measure_tests;
#[cfg(test)]
mod style_base_tests;
mod styled;

use hwpforge_blueprint::template::Template;
use hwpforge_core::{Document, StyleLookup, Validated};

use crate::error::MdResult;

pub use styled::MdOutput;

/// A quote is a style identity in its actual flow, never a shape heuristic.
/// File writers use `blockquote`; template writers supply their resolved role
/// only while document references still belong to that template's registry.
fn is_blockquote_paragraph(
    paragraph: &hwpforge_core::Paragraph,
    styles: &dyn hwpforge_core::StyleLookup,
    role: Option<&str>,
    body_name: Option<&str>,
) -> bool {
    if !matches!(
        hwpforge_core::classify_paragraph(paragraph, styles),
        hwpforge_core::ParaKind::Body
    ) || list_format::continuation_level(paragraph, styles, role).is_some()
        || list_format::code_continuation_level(paragraph, styles, role).is_some()
    {
        return false;
    }
    let expected = match role {
        None => body_name,
        Some("footnote") => Some("__hwpforge_md_footnote_blockquote"),
        Some("endnote") => Some("__hwpforge_md_endnote_blockquote"),
        Some(_) => None,
    };
    expected.is_some_and(|expected| {
        paragraph.style_ref.and_then(|id| styles.style_name(id)) == Some(expected)
    })
}

/// Markdown encoder entrypoint.
pub struct MdEncoder;

/// Warning emitted by the Markdown bridge in **either direction**: readable
/// encoders (Core→Markdown), the Markdown decoder, and the image embed loader
/// ([`crate::embed`]). Warning-first: what the output can no longer
/// represent is reported, not silently dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MdWarning {
    /// A representation was discarded while converting Markdown.
    RepresentationLost {
        /// The kind of representation discarded.
        kind: &'static str,
        /// Why the representation could not be retained.
        reason: &'static str,
        /// Writing: original Core locations grouped within one top-level paragraph,
        /// in first-rendered order. Empty when reading.
        paths: Vec<hwpforge_core::node_path::CorePath>,
        /// Reading: one half-open UTF-8 byte range in the complete API input.
        /// Absent when writing.
        range: Option<std::ops::Range<usize>>,
    },
    /// Content was retained in a placement Hancom cannot represent.
    PlacementIncompatible {
        /// The construct whose placement is incompatible.
        construct: &'static str,
        /// Writing: the original Core location. Absent when reading.
        path: Option<hwpforge_core::node_path::CorePath>,
        /// Reading: one half-open UTF-8 byte range in the complete API input.
        /// Absent when writing.
        range: Option<std::ops::Range<usize>>,
    },
    /// A heading uses a separate paragraph shape to preserve an explicit list definition.
    HeadingListConflict {
        /// Markdown heading level.
        level: u8,
        /// Selected template style.
        style_name: String,
    },
    /// Markdown has no representation for the source paragraph measure.
    ParagraphMeasureLost {
        /// Paragraph definition index.
        definition: usize,
        /// Margin field or referenced tab position that cannot be represented.
        field: String,
        /// Original semantic value, including its unit.
        measure: hwpforge_core::ParagraphMeasure,
    },
    /// A table with merged cells was flattened into a plain GFM pipe grid
    /// (spans are not representable there). The style-aware encoder
    /// (`encode_styled`) renders such tables as HTML with colspan/rowspan
    /// instead and does not emit this warning.
    MergedCellsFlattened {
        /// Number of cells in the table with `col_span > 1` or `row_span > 1`.
        merged_cells: usize,
    },
    /// MD→HWPX: an image reference could not be embedded — the
    /// image run is dropped so no dangling `binaryItemIDRef` reaches the
    /// package, and the exclusion is declared here.
    ImageEmbedSkipped {
        /// The markdown source string (truncated for display; `data:` URIs
        /// are cut at 64 chars).
        src: String,
        /// Why the reference was excluded.
        reason: crate::embed::ImageEmbedSkipReason,
    },
    /// HWPX→MD (lossy view): a container nested deeper than the view draws
    /// was left out and a notice written in its place — past 8 tables nested
    /// in cells (`(중첩 표 생략)`). The styled view never reports it: Core
    /// validation keeps a validated document within the depth it draws.
    ContainerTooDeep {
        /// What was left out: `"table"`.
        container: &'static str,
        /// The nesting limit that was reached.
        limit: usize,
        /// Index of the section holding it.
        section: usize,
        /// Index of the section's top-level paragraph holding it.
        paragraph: usize,
    },
    /// HWPX→MD (styled view, Markdown text): an equation whose LaTeX cannot
    /// be written in Markdown safely — it would end its `$...$` early or
    /// start a link — was written as its script text instead.
    EquationAsText {
        /// Index of the section holding it.
        section: usize,
        /// Index of the section's top-level paragraph holding it.
        paragraph: usize,
    },
    /// HWPX→MD (readable views): the finished Markdown, parsed again, held
    /// markup the encoder does not write (raw HTML, a link or image it did
    /// not make, a link reference definition) in this top-level paragraph,
    /// so the paragraph was written as plain text, every punctuation mark
    /// escaped. The escaping rules are meant to make this never happen.
    MarkupWrittenAsText {
        /// Index of the section holding it.
        section: usize,
        /// Index of the section's top-level paragraph.
        paragraph: usize,
    },
    /// MD→HWPX: a comment the styled view writes in place of content it
    /// cannot show was left out — a chart (`<!-- chart -->`, its data is
    /// not in the Markdown) or a memo (`<!-- memo: … -->`, its body is not
    /// read back). One per comment, in source order.
    ContentLost {
        /// What was left out: `"chart"` or `"memo"`.
        kind: &'static str,
    },
    /// A list item's membership did not survive a conversion, one per
    /// paragraph, even when several share a paragraph shape:
    ///
    /// - HWPX→MD (views given the original styles): a list paragraph was not
    ///   written as a Markdown list item. `path` is that paragraph, `list`
    ///   its own list; its kind, level and checked state are lost, its text
    ///   is kept.
    /// - MD→HWPX (`"item_block_detached"`): a heading or rule a Markdown
    ///   list item held became a paragraph outside the item. `path` is that
    ///   resulting paragraph, `list` the list of the item that held it.
    ListSemanticsLost {
        /// Index of the section holding it.
        section: usize,
        /// Its path in the section, as the shared paragraph flows name it
        /// (`paragraphs[2].runs[0].table.rows[0].cells[0].paragraphs[1]`).
        path: String,
        /// The list semantics lost: the paragraph's own (HWPX→MD) or its
        /// item's (`"item_block_detached"`).
        list: hwpforge_core::ParagraphListRef,
        /// Why: `"container_projection"` (a flow written as text: a table
        /// cell, a shape's text, a note, a caption, a header or footer),
        /// `"body_carrier_projection"` (a block of the paragraph written
        /// outside its item), `"markup_fallback"` (the paragraph written as
        /// plain text) or, reading Markdown, `"item_block_detached"` (a
        /// heading or rule a list item held, written as a paragraph outside
        /// the item: `path` is that paragraph's, `list` the item's).
        reason: &'static str,
    },
    /// A Markdown list of a kind the template defines no list for (no
    /// bullet, numbering or check bullet role): its items are written as
    /// plain paragraphs, their text and order kept, their marker, number,
    /// check state and depth lost. Once per kind in a document.
    ListDefinitionMissing {
        /// The kind of item: a task item is a checkable
        /// [`ListItemKind::Bullet`](hwpforge_core::ListItemKind::Bullet).
        kind: hwpforge_core::ListItemKind,
        /// Whether the item is a task item.
        checkable: bool,
    },
    /// A Markdown list nested deeper than the deepest list level: its items
    /// are written at that level.
    ListLevelClamped {
        /// The level the nesting asked for (0 for a top-level list).
        requested: usize,
        /// The level written.
        supported: u8,
    },
    /// A numbering whose numbers the conversion cannot show as they are,
    /// once per numbering:
    ///
    /// - MD→HWPX: a Markdown numbered list's level text refers to a
    ///   shallower level's number (`^1.^2`); each Markdown numbered list is a
    ///   numbering group of its own, so that number counts in this group,
    ///   not in the list around it. The definition is written as it is.
    /// - HWPX→MD: a numbering's items continue after a block that is not
    ///   one of them; the Markdown starts its numbers again at 1.
    NumberingPresentationLost {
        /// The numbering definition.
        numbering_id: hwpforge_foundation::NumberingIndex,
    },
    /// A numbered Markdown list starting at a number other than 1: it is
    /// written starting at `used`.
    ListStartNormalized {
        /// The start the Markdown gave.
        requested: u64,
        /// The start written.
        used: u32,
    },
}

impl core::fmt::Display for MdWarning {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::RepresentationLost { kind, reason, paths, range } => {
                let direction = if paths.is_empty() { "read" } else { "write" };
                let mut locations: Vec<_> = paths.iter().map(core_location).collect();
                if let Some(range) = range { locations.push(byte_location(range)); }
                write!(f, "Markdown {direction} representation lost: kind={kind}, reason={reason}, locations=[{}]", locations.join("; "))
            }
            Self::PlacementIncompatible { construct, path, range } => {
                let location = path.as_ref().map(core_location)
                    .or_else(|| range.as_ref().map(byte_location)).unwrap_or_default();
                write!(f, "Hancom placement incompatible: construct={construct}, location={location}; content retained")
            }
            Self::HeadingListConflict { level, style_name } => write!(f, "heading {level} conflicts with explicit list in style {style_name}; preserving entry definition"),
            Self::ParagraphMeasureLost { definition, field, measure } => write!(
                f, "paragraph definition {definition} {field} {measure:?} cannot be represented in Markdown"
            ),
            Self::MergedCellsFlattened { merged_cells } => write!(
                f,
                "table with {merged_cells} merged cell(s) flattened to a plain GFM grid \
                 (use styled mode to keep spans as HTML)"
            ),
            Self::ImageEmbedSkipped { src, reason } => {
                write!(f, "image \"{src}\" not embedded ({reason}) — image dropped")
            }
            Self::ContainerTooDeep { container, limit, section, paragraph } => write!(
                f,
                "{container} nested deeper than {limit} levels left out \
                 (section {section}, paragraph {paragraph})"
            ),
            Self::MarkupWrittenAsText { section, paragraph } => write!(
                f,
                "paragraph written as plain text: its Markdown held markup the encoder \
                 does not write (section {section}, paragraph {paragraph})"
            ),
            Self::ContentLost { kind } => write!(
                f,
                "{kind} comment left out: its content is not read back from Markdown"
            ),
            Self::ListDefinitionMissing { kind, checkable } => {
                let kind = match (kind, checkable) {
                    (_, true) => "task",
                    (hwpforge_core::ListItemKind::Bullet, false) => "bullet",
                    (hwpforge_core::ListItemKind::Number, false) => "numbered",
                };
                write!(
                    f,
                    "the template defines no {kind} list; {kind} items are written as plain paragraphs"
                )
            }
            Self::ListLevelClamped { requested, supported } => write!(
                f,
                "list nested at level {requested} is written at level {supported}, the deepest"
            ),
            Self::NumberingPresentationLost { numbering_id } => write!(
                f,
                "numbering {} is not shown as it numbers: a level refers to another group's number, or the numbers continue past other blocks",
                numbering_id.get()
            ),
            Self::ListStartNormalized { requested, used } => {
                write!(f, "numbered list starting at {requested} is written starting at {used}")
            }
            Self::ListSemanticsLost { section, path, list, reason } => {
                let kind = match list {
                    hwpforge_core::ParagraphListRef::Outline { .. } => "outline",
                    hwpforge_core::ParagraphListRef::Number { .. } => "numbered",
                    hwpforge_core::ParagraphListRef::Bullet { .. } => "bullet",
                    hwpforge_core::ParagraphListRef::CheckBullet { .. } => "checkable bullet",
                };
                write!(f, "{kind} list item level {}", list.level())?;
                if let Some(checked) = list.checked() {
                    write!(f, " checked={checked}")?;
                }
                write!(f, " written without its list semantics ({reason}; section {section}, {path})")
            }
            Self::EquationAsText { section, paragraph } => write!(
                f,
                "equation written as its script text, its LaTeX cannot be written \
                 in Markdown safely (section {section}, paragraph {paragraph})"
            ),
        }
    }
}

fn core_location(path: &hwpforge_core::node_path::CorePath) -> String {
    format!("section {}: {}", path.section(), path.relative())
}

fn byte_location(range: &std::ops::Range<usize>) -> String {
    format!("bytes {}..{}", range.start, range.end)
}

/// Original loss occurrences and the live copies that render them.
/// Paths come only from the shared field inventory, never from copied runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SourceId {
    Control(usize),
    Paragraph(usize),
    Caption(usize),
}

/// The loss a quote written without its container records.
const QUOTE_LOSS: (&str, &str) = ("blockquote", "container_flattened");

#[derive(Default)]
struct SourceLosses<'a> {
    sections: &'a [hwpforge_core::Section],
    originals: Option<std::collections::HashMap<SourceId, hwpforge_core::node_path::CorePath>>,
    aliases: std::collections::HashMap<SourceId, SourceId>,
    groups: std::collections::BTreeMap<(usize, usize), Vec<LossGroup>>,
    omitted: std::collections::HashSet<hwpforge_core::node_path::CorePath>,
    /// How many places in the rendering order were taken
    /// ([`SourceLosses::turn`]).
    turns: usize,
}

struct LossGroup {
    kind: &'static str,
    reason: &'static str,
    paths: Vec<hwpforge_core::node_path::CorePath>,
    seen: std::collections::HashSet<hwpforge_core::node_path::CorePath>,
    /// The turn each of `paths` was recorded at, ascending
    /// ([`SourceLosses::turn`]); the first is where the group begins.
    turns: Vec<usize>,
}

impl<'a> SourceLosses<'a> {
    fn new(sections: &'a [hwpforge_core::Section]) -> Self {
        Self { sections, ..Self::default() }
    }

    fn original(&self, id: SourceId) -> SourceId {
        self.aliases.get(&id).copied().unwrap_or(id)
    }

    fn alias_copy(
        &mut self,
        original: &[hwpforge_core::Run],
        copy: &[hwpforge_core::Run],
    ) -> Vec<SourceId> {
        self.pair(&guard::loss_order(original), &guard::loss_order(copy))
    }

    fn pair(
        &mut self,
        original: &[(SourceId, &'static str)],
        copy: &[(SourceId, &'static str)],
    ) -> Vec<SourceId> {
        if original.len() != copy.len() || original.iter().zip(copy).any(|(a, b)| a.1 != b.1) {
            debug_assert!(false, "loss copy occurrence counts or kinds differ");
            return Vec::new();
        }
        for (&(from, _), &(to, _)) in original.iter().zip(copy) {
            self.aliases.insert(to, self.original(from));
        }
        copy.iter().map(|(id, _)| *id).collect()
    }

    fn path(&mut self, id: SourceId, at: (usize, usize)) -> hwpforge_core::node_path::CorePath {
        let id = self.original(id);
        let originals = self.originals.get_or_insert_with(|| source_paths(self.sections));
        originals.get(&id).cloned().unwrap_or_else(|| {
            hwpforge_core::node_path::CorePath::new(at.0, format!("paragraphs[{}]", at.1))
        })
    }

    fn record(
        &mut self,
        control: &hwpforge_core::Control,
        at: (usize, usize),
        kind: &'static str,
        reason: &'static str,
    ) {
        let path =
            self.path(SourceId::Control(control as *const hwpforge_core::Control as usize), at);
        self.record_path(path, at, kind, reason);
    }

    /// Record a recognized quote only after its rendered projection has output.
    /// `has_output` describes rendered text or pieces, including non-text objects.
    fn quote_projection(
        &mut self,
        paragraph: &hwpforge_core::Paragraph,
        quote: bool,
        has_output: bool,
        at: (usize, usize),
    ) {
        if quote && has_output {
            let path = self.path(SourceId::Paragraph(paragraph as *const _ as usize), at);
            self.record_path(path, at, QUOTE_LOSS.0, QUOTE_LOSS.1);
        }
    }

    /// [`SourceLosses::quote_projection`] for the quotes of one table cell
    /// written as one line, whose output is known only after the paragraphs
    /// after them were rendered: each has the turn taken where it was
    /// rendered ([`SourceLosses::turn`]), in ascending order, and is
    /// recorded as if it were recorded then.
    fn held_quote_projections<'p>(
        &mut self,
        quotes: impl Iterator<Item = (&'p hwpforge_core::Paragraph, usize)>,
        at: (usize, usize),
    ) {
        let held = quotes
            .map(|(p, turn)| (self.path(SourceId::Paragraph(p as *const _ as usize), at), turn))
            .collect();
        self.record_held(held, at, QUOTE_LOSS.0, QUOTE_LOSS.1);
    }

    /// The next place in the rendering order. Each loss is recorded at one;
    /// one taken ahead holds a place for a loss decided later
    /// ([`SourceLosses::record_held`]), and leaves nothing if it is not used.
    fn turn(&mut self) -> usize {
        self.turns += 1;
        self.turns
    }

    /// Records a loss at the newest turn: the end of its group, and a new
    /// group the last.
    fn record_path(
        &mut self,
        path: hwpforge_core::node_path::CorePath,
        at: (usize, usize),
        kind: &'static str,
        reason: &'static str,
    ) {
        let turn = self.turn();
        let groups = self.groups.entry(at).or_default();
        // 이것을 실패시키는 것: 묶음 비교에서 종류 또는 이유를 제외하기.
        if let Some(group) =
            groups.iter_mut().find(|group| group.kind == kind && group.reason == reason)
        {
            if group.seen.insert(path.clone()) {
                group.paths.push(path);
                group.turns.push(turn);
            }
        } else {
            groups.push(LossGroup {
                kind,
                reason,
                seen: std::iter::once(path.clone()).collect(),
                paths: vec![path],
                turns: vec![turn],
            });
        }
    }

    /// Records `held` losses (ascending turns) as if each were recorded at
    /// its turn: merged once into the group's paths recorded since the first
    /// of them, and a group that now begins earlier goes before the groups
    /// begun later.
    /// 이것을 실패시키는 것: 경로를 늘 끝에 넣기 · 묶음을 늘 끝에 두기 · 앞당겨진
    /// 묶음을 옮기지 않기(`cell_quote_losses_keep_the_rendering_order`) · 하나씩
    /// 끼워 넣기(`held_losses_merge_in_linear_time`).
    fn record_held(
        &mut self,
        held: Vec<(hwpforge_core::node_path::CorePath, usize)>,
        at: (usize, usize),
        kind: &'static str,
        reason: &'static str,
    ) {
        let Some(&(_, first)) = held.first() else { return };
        let groups = self.groups.entry(at).or_default();
        let index = groups
            .iter()
            .position(|group| group.kind == kind && group.reason == reason)
            .unwrap_or_else(|| {
                groups.push(LossGroup {
                    kind,
                    reason,
                    paths: Vec::new(),
                    seen: std::collections::HashSet::new(),
                    turns: Vec::new(),
                });
                groups.len() - 1
            });
        let group = &mut groups[index];
        let began = group.turns.first().copied();
        // Only what was recorded after the first held turn is merged again.
        let from = group.turns.partition_point(|&turn| turn < first);
        let later = group.paths.split_off(from).into_iter().zip(group.turns.split_off(from));
        let mut later = later.peekable();
        for (path, turn) in held {
            while let Some((path, turn)) = later.next_if(|(_, recorded)| *recorded < turn) {
                group.paths.push(path);
                group.turns.push(turn);
            }
            if group.seen.insert(path.clone()) {
                group.paths.push(path);
                group.turns.push(turn);
            }
        }
        for (path, turn) in later {
            group.paths.push(path);
            group.turns.push(turn);
        }
        let begins = group.turns.first().copied();
        if begins != began {
            let group = groups.remove(index);
            let to = groups.iter().position(|g| g.turns.first() > begins.as_ref());
            groups.insert(to.unwrap_or(groups.len()), group);
        }
    }

    fn caption(
        &mut self,
        caption: &hwpforge_core::caption::Caption,
        at: (usize, usize),
        kind: &'static str,
        reason: &'static str,
    ) {
        if caption.paragraphs.is_empty() {
            return;
        }
        let path = self.path(SourceId::Caption(caption as *const _ as usize), at);
        self.record_path(path, at, kind, reason);
    }

    fn note_breaks(&mut self, paragraphs: &[hwpforge_core::Paragraph], at: (usize, usize)) {
        for paragraph in paragraphs.iter().filter(|p| p.page_break) {
            let path = self.path(SourceId::Paragraph(paragraph as *const _ as usize), at);
            let path = hwpforge_core::node_path::CorePath::new(
                path.section(),
                format!("{}.page_break", path.relative()),
            );
            self.record_path(path, at, "page_break", "omitted");
        }
    }

    fn groups(&mut self, runs: &[hwpforge_core::Run], at: (usize, usize)) {
        use hwpforge_core::{control::GroupChild, Control};
        let mut stack: Vec<_> = runs.iter().rev().filter_map(|r| r.content.as_control()).collect();
        while let Some(control) = stack.pop() {
            if let Control::Group { children, .. } = control {
                self.record(
                    control,
                    at,
                    "group",
                    if children.is_empty() { "omitted" } else { "container_flattened" },
                );
                stack.extend(children.iter().rev().filter_map(|c| match c {
                    GroupChild::Shape(c) => Some(c),
                    _ => None,
                }));
            }
        }
    }

    fn shape(&mut self, control: &hwpforge_core::Control, at: (usize, usize), written: bool) {
        self.record(
            control,
            at,
            control.kind_name(),
            if written { "container_flattened" } else { "omitted" },
        );
        if !written {
            let id = self.original(SourceId::Control(control as *const _ as usize));
            let originals = self.originals.get_or_insert_with(|| source_paths(self.sections));
            if let Some(path) = originals.get(&id) {
                self.omitted.insert(path.clone());
            }
        }
    }

    fn furniture(&mut self, section: usize, input: &hwpforge_core::Section) {
        use hwpforge_core::{field_inventory::FieldInventory, node_path::CorePath};
        FieldInventory::visit_flows(std::slice::from_ref(input), |_, _, flow| {
            let si = section;
            let Some(path) = flow.strip_suffix(".paragraphs").filter(|p| !p.contains('.')) else {
                return;
            };
            let kind = match path.split('[').next() {
                Some("header" | "headers") => "header",
                Some("footer" | "footers") => "footer",
                Some("master_pages") => "master_page",
                _ => return,
            };
            let path = CorePath::new(si, path);
            self.groups.entry((si, usize::MAX)).or_default().push(LossGroup {
                kind,
                reason: "container_omitted",
                paths: vec![path.clone()],
                seen: std::iter::once(path).collect(),
                turns: vec![0],
            });
        });
    }

    fn warnings(self) -> impl Iterator<Item = MdWarning> {
        let omitted = self.omitted;
        self.groups.into_values().flatten().filter_map(move |mut group| {
            group.paths.retain(|path| !inside_omitted(&omitted, path));
            (!group.paths.is_empty()).then_some(MdWarning::RepresentationLost {
                kind: group.kind,
                reason: group.reason,
                paths: group.paths,
                range: None,
            })
        })
    }

    /// A whole omitted carrier accounts for losses at its descendants.
    /// 이것을 실패시키는 것: 생략 경로 필터를 RepresentationLost 에만 적용하기.
    fn suppress_omitted_list_losses(&self, warnings: &mut Vec<MdWarning>) {
        warnings.retain(|warning| match warning {
            MdWarning::ListSemanticsLost { section, path, .. } => !inside_omitted(
                &self.omitted,
                &hwpforge_core::node_path::CorePath::new(*section, path),
            ),
            _ => true,
        });
    }
}

fn inside_omitted(
    omitted: &std::collections::HashSet<hwpforge_core::node_path::CorePath>,
    path: &hwpforge_core::node_path::CorePath,
) -> bool {
    path.relative().match_indices('.').any(|(i, _)| {
        omitted.contains(&hwpforge_core::node_path::CorePath::new(
            path.section(),
            &path.relative()[..i],
        ))
    })
}

/// Original flow addresses supply paragraph and caption paths. Only groups and
/// memo anchors need the same structural suffixes as the Core inventory.
fn source_paths(
    sections: &[hwpforge_core::Section],
) -> std::collections::HashMap<SourceId, hwpforge_core::node_path::CorePath> {
    use hwpforge_core::{field_inventory::FieldInventory, node_path::CorePath, Control};
    let mut paths = std::collections::HashMap::new();
    let mut flows = std::collections::HashMap::new();
    FieldInventory::visit_flows(sections, |si, ps, flow| {
        if let Some(owner) = flow.strip_suffix(".paragraphs") {
            if !ps.is_empty() {
                flows.insert((ps.as_ptr() as usize, ps.len()), CorePath::new(si, owner));
            }
        }
    });
    FieldInventory::visit_flows(sections, |si, ps, flow| {
        index_paragraphs(ps, si, flow, false, &flows, &mut paths);
    });
    let inventory = FieldInventory::from_sections(sections);
    for field in inventory.fields() {
        let Some(body) = field.body().first() else { continue };
        if let Some(control @ Control::Hyperlink { .. }) = body.content().as_control() {
            paths.insert(SourceId::Control(control as *const _ as usize), body.address().clone());
        }
    }
    paths
}

type SourcePaths = std::collections::HashMap<SourceId, hwpforge_core::node_path::CorePath>;
type FlowPaths = std::collections::HashMap<(usize, usize), hwpforge_core::node_path::CorePath>;

fn index_paragraphs(
    ps: &[hwpforge_core::Paragraph],
    si: usize,
    flow: &str,
    descend: bool,
    flows: &FlowPaths,
    paths: &mut SourcePaths,
) {
    for (pi, p) in ps.iter().enumerate() {
        let path = format!("{flow}[{pi}]");
        paths.insert(
            SourceId::Paragraph(p as *const _ as usize),
            hwpforge_core::node_path::CorePath::new(si, &path),
        );
        index_runs(&p.runs, si, &path, descend, flows, paths);
    }
}

fn index_caption(
    c: Option<&hwpforge_core::caption::Caption>,
    si: usize,
    fallback: &str,
    descend: bool,
    flows: &FlowPaths,
    paths: &mut SourcePaths,
) {
    let Some(c) = c else { return };
    if c.paragraphs.is_empty() {
        return;
    }
    let path = match flows.get(&(c.paragraphs.as_ptr() as usize, c.paragraphs.len())) {
        Some(path) => path.clone(),
        None if descend => hwpforge_core::node_path::CorePath::new(si, fallback),
        None => {
            debug_assert!(false, "caption flow address missing");
            return;
        }
    };
    if descend {
        index_paragraphs(
            &c.paragraphs,
            si,
            &format!("{}.paragraphs", path.relative()),
            true,
            flows,
            paths,
        );
    }
    paths.insert(SourceId::Caption(c as *const _ as usize), path);
}

fn index_runs(
    runs: &[hwpforge_core::Run],
    si: usize,
    paragraph: &str,
    descend: bool,
    flows: &FlowPaths,
    paths: &mut SourcePaths,
) {
    use hwpforge_core::RunContent;
    for (ri, r) in runs.iter().enumerate() {
        let path = format!("{paragraph}.runs[{ri}]");
        match &r.content {
            RunContent::Control(c) => {
                index_control(c, si, &path, &format!("{path}.control"), descend, flows, paths)
            }
            RunContent::Table(t) => {
                index_caption(
                    t.caption.as_ref(),
                    si,
                    &format!("{path}.table.caption"),
                    descend,
                    flows,
                    paths,
                );
                if descend {
                    for (row, tr) in t.rows.iter().enumerate() {
                        for (cell, tc) in tr.cells.iter().enumerate() {
                            index_paragraphs(
                                &tc.paragraphs,
                                si,
                                &format!("{path}.table.rows[{row}].cells[{cell}].paragraphs"),
                                true,
                                flows,
                                paths,
                            );
                        }
                    }
                }
            }
            RunContent::Image(i) => index_caption(
                i.caption.as_ref(),
                si,
                &format!("{path}.image.caption"),
                descend,
                flows,
                paths,
            ),
            _ => {}
        }
    }
}

fn index_control(
    c: &hwpforge_core::Control,
    si: usize,
    path: &str,
    prefix: &str,
    descend: bool,
    flows: &FlowPaths,
    paths: &mut SourcePaths,
) {
    use hwpforge_core::{
        control::{FieldBoundary, GroupChild},
        node_path::CorePath,
        Control,
    };
    paths.insert(SourceId::Control(c as *const _ as usize), CorePath::new(si, path));
    let (tag, ps, caption) = match c {
        Control::Group { children, .. } => {
            for (i, child) in children.iter().enumerate() {
                let child_path = format!("{prefix}.group.children[{i}]");
                match child {
                    GroupChild::Shape(shape) => {
                        index_control(shape, si, &child_path, &child_path, descend, flows, paths)
                    }
                    GroupChild::Picture(image) => index_caption(
                        image.caption.as_ref(),
                        si,
                        &format!("{child_path}.caption"),
                        descend,
                        flows,
                        paths,
                    ),
                    _ => {}
                }
            }
            return;
        }
        Control::Memo { anchor_runs, content, .. } => {
            index_runs(anchor_runs, si, &format!("{prefix}.memo.anchor[0]"), true, flows, paths);
            ("memo", Some(content), None)
        }
        Control::TextBox { paragraphs, caption, .. } => {
            ("textbox", Some(paragraphs), caption.as_ref())
        }
        Control::Ellipse { paragraphs, caption, .. } => {
            ("ellipse", Some(paragraphs), caption.as_ref())
        }
        Control::Polygon { paragraphs, caption, .. } => {
            ("polygon", Some(paragraphs), caption.as_ref())
        }
        Control::Footnote { paragraphs, .. } => ("footnote", Some(paragraphs), None),
        Control::Endnote { paragraphs, .. } => ("endnote", Some(paragraphs), None),
        Control::FieldBoundary { boundary: FieldBoundary::Start(start) } => {
            ("annotation", start.annotation.as_ref(), None)
        }
        Control::Line { caption, .. } => ("line", None, caption.as_ref()),
        Control::Rect { caption, .. } => ("rect", None, caption.as_ref()),
        Control::Arc { caption, .. } => ("arc", None, caption.as_ref()),
        Control::Curve { caption, .. } => ("curve", None, caption.as_ref()),
        Control::ConnectLine { caption, .. } => ("connect_line", None, caption.as_ref()),
        _ => return,
    };
    index_caption(caption, si, &format!("{prefix}.{tag}.caption"), descend, flows, paths);
    if descend {
        if let Some(ps) = ps {
            index_paragraphs(ps, si, &format!("{prefix}.{tag}.paragraphs"), true, flows, paths);
        }
    }
}

/// ASCII blank text and recursively empty notes may disappear as an empty note.
fn empty_note(paragraphs: &[hwpforge_core::Paragraph]) -> bool {
    use hwpforge_core::RunContent;
    let blank = |text: &str| text.bytes().all(|byte| matches!(byte, b' ' | b'\t'));
    !paragraphs.is_empty()
        && paragraphs.iter().all(|paragraph| {
            !paragraph.page_break
                && !paragraph.column_break
                && paragraph.runs.iter().all(|run| match &run.content {
                    RunContent::Text(text) => blank(text),
                    RunContent::InlineText(text) => blank(&text.plain_text()),
                    RunContent::Control(control) => match control.as_ref() {
                        hwpforge_core::Control::Footnote { paragraphs, .. }
                        | hwpforge_core::Control::Endnote { paragraphs, .. } => {
                            empty_note(paragraphs)
                        }
                        _ => false,
                    },
                    _ => false,
                })
        })
}

/// Loss selected by a scalar rendering branch; container output is decided
/// only after its existing child buffer has been rendered.
fn control_loss(
    control: &hwpforge_core::Control,
    styled: bool,
) -> Option<(&'static str, &'static str)> {
    use hwpforge_core::{control::FieldBoundary, Control};
    let projected = "kind_projected_to_text";
    let omitted = "omitted";
    Some(match control {
        Control::Equation { .. } => ("equation", if styled { projected } else { omitted }),
        Control::Unknown { .. } => ("unknown_control", projected),
        Control::Dutmal { .. } => ("dutmal", projected),
        Control::Compose { .. } => ("compose", projected),
        Control::CrossRef { .. } => ("cross_ref", projected),
        Control::Field { .. } => ("field", projected),
        Control::PathField { .. } => ("path_field", projected),
        Control::UnknownSummary { .. } => ("unknown_summary", projected),
        Control::DateCodeField { .. } => ("date_code_field", projected),
        Control::TextArt { .. } => ("text_art", if styled { projected } else { omitted }),
        Control::AutoNumber { .. } => ("auto_number", projected),
        Control::Line { .. } => ("line", omitted),
        Control::Rect { .. } => ("rect", omitted),
        Control::Arc { .. } => ("arc", omitted),
        Control::Curve { .. } => ("curve", omitted),
        Control::ConnectLine { .. } => ("connect_line", omitted),
        Control::Bookmark { .. } => ("bookmark", omitted),
        Control::IndexMark { .. } => ("index_mark", omitted),
        Control::PageNumber { .. } => ("page_number", omitted),
        Control::InlinePageNumber { .. } => ("inline_page_number", omitted),
        Control::NewNumber { .. } => ("new_number", omitted),
        Control::PageHiding { .. } => ("page_hiding", omitted),
        Control::EmbeddedChart { .. } => ("embedded_chart", omitted),
        Control::Chart { .. } if !styled => ("chart", omitted),
        Control::Memo { .. } if !styled => ("memo", omitted),
        Control::FieldBoundary { boundary: FieldBoundary::Start(start) } => {
            if start.annotation.is_some() {
                if styled {
                    return None;
                }
                ("memo", omitted)
            } else {
                ("field_boundary", projected)
            }
        }
        _ => return None,
    })
}

impl MdEncoder {
    /// Encodes a validated document into markdown with frontmatter.
    ///
    /// The document must use this template registry's reference space, as
    /// immediately after decoding Markdown with the same template, before
    /// rebinding to file styles. Resolved quote role names (including custom
    /// names) are recognized unless shared with the body role. File documents
    /// need their paired style lookup via [`Self::encode_styled`] or
    /// [`Self::encode_lossy_with_styles`]; this method neither checks their
    /// origin nor rebinds references and may misclassify colliding numbers.
    pub fn encode(document: &Document<Validated>, template: &Template) -> MdResult<String> {
        lossy::encode_with_template(document, template)
    }

    /// Encodes a validated document into readable markdown without template mapping.
    pub fn encode_lossy(document: &Document<Validated>) -> MdResult<String> {
        lossy::encode_without_template(document)
    }

    /// Like [`MdEncoder::encode_lossy`], additionally reporting what the
    /// lossy rendering dropped (e.g. merged table cells flattened to GFM).
    pub fn encode_lossy_with_report(
        document: &Document<Validated>,
    ) -> MdResult<(String, Vec<MdWarning>)> {
        lossy::encode_without_template_report(document)
    }

    /// Like [`MdEncoder::encode_lossy_with_report`], reading paragraph
    /// semantics from the document's original styles: list items keep their
    /// kind, level and checked state, an outline paragraph is a heading. A
    /// list paragraph the view writes without its list semantics (in a table
    /// cell, a note, a caption, …) is reported
    /// ([`MdWarning::ListSemanticsLost`]), and so is a left margin or
    /// first-line indent Markdown's structure does not give back
    /// ([`MdWarning::ParagraphMeasureLost`]). Body quotes use the exact
    /// referenced style name `blockquote`, independent of shape numbers.
    /// Notes retain their inline projection and measure warnings.
    pub fn encode_lossy_with_styles(
        document: &Document<Validated>,
        styles: &dyn StyleLookup,
    ) -> MdResult<(String, Vec<MdWarning>)> {
        lossy::encode_with_styles_report(document, styles)
    }

    /// Like [`MdEncoder::encode`], additionally reporting what the lossy
    /// rendering dropped. The document must use the same template registry's
    /// reference space; file documents need their paired style lookup instead.
    pub fn encode_with_report(
        document: &Document<Validated>,
        template: &Template,
    ) -> MdResult<(String, Vec<MdWarning>)> {
        lossy::encode_with_template_report(document, template)
    }

    /// Encodes a validated document into lossless markdown (frontmatter + HTML-like body).
    ///
    /// The output is a machine-oriented view for checking what the
    /// preservation scope keeps. Its frontmatter always carries
    /// `metadata.format: lossless`, and [`crate::MdDecoder::decode`] refuses
    /// it; round-trip edits of a document go through JSON.
    pub fn encode_lossless(document: &Document<Validated>) -> MdResult<String> {
        lossless::encode_lossless(document)
    }

    /// Encodes a validated document into style-aware markdown.
    ///
    /// Queries the provided [`StyleLookup`] for character/paragraph/style
    /// properties to emit inline formatting (bold, italic, strikeout),
    /// heading markers, and extracted images. Body quotes require the exact
    /// referenced style name `blockquote`. Note quotes require their matching
    /// footnote/endnote reserved name and actual flow role; shape values alone
    /// are never a quote signal. Note measure warnings remain conservative.
    pub fn encode_styled(document: &Document<Validated>, styles: &dyn StyleLookup) -> MdOutput {
        styled::encode_styled(document, styles)
    }
}

/// A caption number as text: the number Hancom cached,
/// between its prefix and suffix characters. Markdown writes the number in
/// digits whatever its number shape (a lossy view; only DIGIT occurs in the
/// corpus).
pub(crate) fn auto_number_text(
    num: u32,
    format: &hwpforge_core::control::AutoNumberFormat,
) -> String {
    let mut out = String::new();
    out.extend(format.prefix);
    out.push_str(&num.to_string());
    out.extend(format.suffix);
    out
}

/// The parser options the Markdown decoder reads with. The styled view's
/// final check parses with the same ones, so what it lets through is what
/// the decoder reads (`guard`).
pub(crate) fn md_options() -> pulldown_cmark::Options {
    use pulldown_cmark::Options;
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_DEFINITION_LIST
        | Options::ENABLE_GFM
}

/// The text the styled view shows for a control whose text is not its own
/// document text: a cross reference without display text shows its target
/// in brackets, a field its value, else its hint, else `____`, an unknown
/// control `[tag]`. The styled renderers and the styled plain-text fallback
/// (`guard::fallback_markdown`) both use it, so a fallback keeps what the view
/// showed.
/// 이것을 실패시키는 것: 갈래 하나씩 삭제(`fallback_text_shows_what_styled_shows`).
pub(crate) fn styled_display(
    control: &hwpforge_core::Control,
) -> Option<std::borrow::Cow<'_, str>> {
    use hwpforge_core::Control;
    match control {
        Control::CrossRef { target, display_text, .. } => Some(if display_text.is_empty() {
            format!("[{}]", target.as_display()).into()
        } else {
            display_text.as_str().into()
        }),
        Control::Field { hint_text, display_text, .. } => Some(if display_text.is_empty() {
            hint_text.as_deref().unwrap_or("____").into()
        } else {
            display_text.as_str().into()
        }),
        Control::TextArt { text, .. } => Some(text.as_str().into()),
        Control::PathField { display_text, .. }
        | Control::UnknownSummary { display_text, .. }
        | Control::DateCodeField { display_text, .. } => Some(display_text.as_str().into()),
        Control::Unknown { tag, .. } => Some(format!("[{tag}]").into()),
        _ => None,
    }
}

/// A memo's anchor runs as a paragraph: styled draws a memo control still
/// standing after `expand_memos` (one in another memo's anchor) this way,
/// one container deeper, and its plain-text fallback reads it the same way
/// (`guard::fallback_markdown`).
pub(crate) fn memo_anchor(anchor_runs: &[hwpforge_core::Run]) -> hwpforge_core::Paragraph {
    hwpforge_core::Paragraph::with_runs(
        anchor_runs.to_vec(),
        hwpforge_foundation::ParaShapeIndex::new(0),
    )
}

/// Whether a link may be written as a link by the readable views. The same
/// schemes the Markdown decoder accepts — `http://`, `https://`, `mailto:`
/// (any case), and the empty URL as it does — and nothing that a browser
/// would strip before reading the
/// scheme: a URL holding whitespace or a control character anywhere is
/// refused, so `" javascript:…"` or `"java\tscript:…"` cannot pass as
/// another scheme. A refused link keeps only its visible text.
/// 이것을 실패시키는 것: 공백·제어 문자 검사 삭제 · 허용 목록을 금지 목록으로
/// (`link_urls_follow_the_allow_list`).
pub(crate) fn link_url_allowed(url: &str) -> bool {
    if url.is_empty() {
        return true;
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
}

/// Whether the paragraph's carriers can be drawn inline. Notes keep pictures
/// on their existing block path; quotes can keep pictures without captions.
/// Text syntax is checked separately on the actual rendered Markdown.
fn inline_content(
    paragraph: &hwpforge_core::Paragraph,
    depth: usize,
    inline_pictures: bool,
) -> bool {
    use hwpforge_core::Control;
    spread_groups(&paragraph.runs).all(|(part, _)| match part {
        Part::Table(_) => false,
        Part::Image(image) => inline_pictures && image.caption.is_none(),
        Part::Control(control) => {
            let (paragraphs, caption) = match control {
                Control::TextBox { paragraphs, caption, .. }
                | Control::Ellipse { paragraphs, caption, .. }
                | Control::Polygon { paragraphs, caption, .. } => {
                    (paragraphs.as_slice(), caption.as_ref())
                }
                Control::Line { caption, .. }
                | Control::Rect { caption, .. }
                | Control::Arc { caption, .. }
                | Control::Curve { caption, .. }
                | Control::ConnectLine { caption, .. } => (&[][..], caption.as_ref()),
                _ => return true,
            };
            let Some(inner) = guard::enter_depth(depth) else {
                return true;
            };
            paragraphs
                .iter()
                .chain(caption.into_iter().flat_map(|c| &c.paragraphs))
                .all(|p| inline_content(p, inner, inline_pictures))
        }
        Part::Text(_) => true,
    })
}

/// Admit the actual output only as one quote containing exactly one paragraph.
/// Unlike `guard::body_structure`, neither tables nor HTML blocks are allowed.
/// The parser's balanced events inside a paragraph describe inline content;
/// check its enclosing structure without maintaining a list of block kinds.
fn quote_single_paragraph(markdown: &str) -> bool {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let mut events = Parser::new_ext(markdown, md_options());
    if !matches!(events.next(), Some(Event::Start(Tag::BlockQuote(None))))
        || !matches!(events.next(), Some(Event::Start(Tag::Paragraph)))
    {
        return false;
    }
    for event in events.by_ref() {
        if matches!(event, Event::End(TagEnd::Paragraph)) {
            break;
        }
    }
    matches!(events.next(), Some(Event::End(TagEnd::BlockQuote(_)))) && events.next().is_none()
}

/// One drawn piece of a paragraph, borrowed from the document: a run's
/// content, or a group child standing in its group's place.
#[derive(Clone, Copy)]
pub(crate) enum Part<'a> {
    /// A text run (`Text` or `InlineText`).
    Text(&'a hwpforge_core::RunContent),
    /// A picture: a picture run or a group's picture child.
    Image(&'a hwpforge_core::image::Image),
    /// A table run.
    Table(&'a hwpforge_core::Table),
    /// A control run or a group's shape child.
    Control(&'a hwpforge_core::Control),
}

/// The runs of a paragraph as the readable views draw them: a group run
/// (묶음) stands for its children in stored order — a picture child as a
/// picture, a shape child as that control, a nested group recursively —
/// each with the group run's char shape. Everything is borrowed (no
/// subtree is copied) and nested groups are walked with an explicit stack:
/// no recursion, and an auxiliary stack of one entry per open group level.
/// 이것을 실패시키는 것: 그림 갈래 삭제 · 중첩 재귀 삭제 · 자식 순서 뒤집기 ·
/// 복사로 되돌리기(`lossy_group_children_in_order`, `styled_group_children_in_order`,
/// `group_children_are_borrowed`).
pub(crate) fn spread_groups(
    runs: &[hwpforge_core::Run],
) -> impl Iterator<Item = (Part<'_>, hwpforge_foundation::CharShapeIndex)> {
    use hwpforge_core::control::GroupChild;
    use hwpforge_core::{Control, Run, RunContent};
    use hwpforge_foundation::CharShapeIndex;
    struct Spread<'a> {
        runs: std::slice::Iter<'a, Run>,
        groups: Vec<(std::slice::Iter<'a, GroupChild>, CharShapeIndex)>,
    }
    impl<'a> Iterator for Spread<'a> {
        type Item = (Part<'a>, CharShapeIndex);
        fn next(&mut self) -> Option<Self::Item> {
            loop {
                if let Some((children, cs)) = self.groups.last_mut() {
                    let cs = *cs;
                    match children.next() {
                        None => {
                            self.groups.pop();
                        }
                        Some(GroupChild::Picture(image)) => return Some((Part::Image(image), cs)),
                        Some(GroupChild::Shape(Control::Group { children, .. })) => {
                            self.groups.push((children.iter(), cs));
                        }
                        Some(GroupChild::Shape(shape)) => return Some((Part::Control(shape), cs)),
                        // A future child kind is not drawn.
                        Some(_) => {}
                    }
                    continue;
                }
                let run = self.runs.next()?;
                let cs = run.char_shape_id;
                match &run.content {
                    RunContent::Control(c) => match c.as_ref() {
                        Control::Group { children, .. } => self.groups.push((children.iter(), cs)),
                        other => return Some((Part::Control(other), cs)),
                    },
                    RunContent::Image(image) => return Some((Part::Image(image), cs)),
                    RunContent::Table(table) => return Some((Part::Table(table), cs)),
                    content => return Some((Part::Text(content), cs)),
                }
            }
        }
    }
    Spread { runs: runs.iter(), groups: Vec::new() }
}

#[cfg(test)]
mod spread_tests {
    use super::*;
    use hwpforge_core::control::{Control, GroupChild};
    use hwpforge_core::image::{Image, ImageFormat};
    use hwpforge_core::{ObjectFrame, Run};
    use hwpforge_foundation::{CharShapeIndex, HwpUnit};

    /// Group children come out in stored order, each borrowed from the tree
    /// itself (the same address — nothing is copied), nested groups walked
    /// without recursion; a run that is not a group comes out as it is.
    ///
    /// 이것을 실패시키는 것: 자식을 복사해 내보내기 · 자식 순서 뒤집기 · 중첩 묶음 건너뛰기.
    #[test]
    fn group_children_are_borrowed() {
        let u = |v| HwpUnit::new(v).unwrap();
        let group = |children| Control::Group {
            children,
            width: u(10),
            height: u(10),
            frame: ObjectFrame::new(),
            placement: None,
            inst_id: None,
        };
        let mut inner =
            group(vec![GroupChild::Picture(Image::new("b", u(1), u(1), ImageFormat::Png))]);
        for _ in 0..200 {
            inner = group(vec![GroupChild::Shape(inner)]);
        }
        let runs = vec![
            Run::text("t", CharShapeIndex::new(1)),
            Run::control(
                group(vec![
                    GroupChild::Picture(Image::new("a", u(1), u(1), ImageFormat::Png)),
                    GroupChild::Shape(inner),
                    GroupChild::Shape(Control::equation("x")),
                ]),
                CharShapeIndex::new(7),
            ),
        ];
        let parts: Vec<_> = spread_groups(&runs).collect();
        assert_eq!(parts.len(), 4);
        assert!(
            matches!(parts[0], (Part::Text(c), cs) if std::ptr::eq(c, &runs[0].content) && cs == CharShapeIndex::new(1))
        );
        let hwpforge_core::RunContent::Control(top) = &runs[1].content else { panic!() };
        let Control::Group { children, .. } = top.as_ref() else { panic!() };
        let GroupChild::Picture(a) = &children[0] else { panic!() };
        assert!(
            matches!(parts[1], (Part::Image(i), cs) if std::ptr::eq(i, a) && cs == CharShapeIndex::new(7))
        );
        let mut node = &children[1];
        let deepest = loop {
            match node {
                GroupChild::Shape(Control::Group { children, .. }) => node = &children[0],
                GroupChild::Picture(image) => break image,
                _ => panic!(),
            }
        };
        assert!(matches!(parts[2], (Part::Image(i), _) if std::ptr::eq(i, deepest)));
        let GroupChild::Shape(eq) = &children[2] else { panic!() };
        assert!(matches!(parts[3], (Part::Control(c), _) if std::ptr::eq(c, eq)));
    }
}
