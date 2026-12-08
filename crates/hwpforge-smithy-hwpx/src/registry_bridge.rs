//! Explicit bridge for registry-backed encode paths.
//!
//! [`HwpxStyleStore::from_registry`](crate::HwpxStyleStore::from_registry) builds a
//! store-local HWPX style table with injected defaults. Core documents produced
//! from Blueprint/Markdown still carry registry-local char/para shape indices.
//! This bridge records the actual store-local mappings and rebinds those
//! registry-local indices before encode.

use hwpforge_blueprint::registry::StyleRegistry;
use hwpforge_core::document::{Document, Draft, Validated};
use hwpforge_core::image::Image;
use hwpforge_core::paragraph::Paragraph;
use hwpforge_core::run::RunContent;
use hwpforge_core::section::Section;
use hwpforge_foundation::{CharShapeIndex, ParaShapeIndex};

use crate::default_styles::HancomStyleSet;
use crate::error::{HwpxError, HwpxResult};
use crate::style_store::{HwpxStyleStore, RegistryStoreBuild};

/// Controls whether list heads follow template spacing or retain effective values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ListHeadPolicy {
    /// Keeps the existing outline definitions and template marker widths.
    Template,
    /// Reserves a numberless outline and leaves ordinary marker metrics intact.
    ///
    /// Every registry numbering is treated as an ordinary list, so a template
    /// registry whose first numbering is an outline should use [`Self::Template`].
    PreserveEffective,
}

/// A registry projection diagnostic, aggregated by variant and font slot.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RegistryBridgeWarning {
    /// An explicitly requested font was absent from the nonempty font table.
    FontFallback {
        /// Requested name from the first occurrence in this slot.
        requested_font: String,
        /// `font`, `latin`, or `east_asian`; inherited empty slots are not counted.
        slot: &'static str,
        /// Zero-based registry character-shape index of the first occurrence.
        char_shape: usize,
        /// Total occurrences in this slot, including the first one.
        count: u64,
    },
}

impl RegistryBridgeWarning {
    /// Stable diagnostic code, independent of the requested name and location.
    pub fn code(&self) -> &'static str {
        match self {
            Self::FontFallback { .. } => "FONT_FALLBACK",
        }
    }

    /// Stable classification of the requested font slot that was lost.
    pub fn loss(&self) -> &'static str {
        match self {
            Self::FontFallback { slot: "latin", .. } => "font_latin",
            Self::FontFallback { slot: "east_asian", .. } => "font_east_asian",
            Self::FontFallback { .. } => "font",
        }
    }

    /// Stable classification of the actual replacement.
    pub fn action(&self) -> &'static str {
        match self {
            Self::FontFallback { .. } => "use_first_font",
        }
    }

    /// First registry location; no source package part is inferred.
    pub fn location(&self) -> Option<String> {
        match self {
            Self::FontFallback { char_shape, slot, .. } => {
                Some(format!("char_shapes[{char_shape}].{slot}"))
            }
        }
    }

    /// Total occurrences already aggregated by the bridge.
    pub fn count(&self) -> u64 {
        match self {
            Self::FontFallback { count, .. } => *count,
        }
    }

    /// First example and the number of omitted later locations.
    pub fn message(&self) -> String {
        let first = match self {
            Self::FontFallback { requested_font, .. } => format!(
                "Requested font '{}' is absent; using the first registered font",
                quote_font(requested_font)
            ),
        };
        if self.count() == 1 {
            first
        } else {
            format!(
                "{first} (total {} occurrences; first example only; subsequent locations omitted)",
                self.count()
            )
        }
    }
}

// Bound diagnostic names by Unicode characters before copying them.
fn quote_font(value: &str) -> String {
    match value.char_indices().nth(512) {
        Some((end, _)) => format!("{}…", &value[..end]),
        None => value.to_owned(),
    }
}

pub(crate) fn record_font_fallback(
    warnings: &mut Vec<RegistryBridgeWarning>,
    requested_font: &str,
    slot: &'static str,
    char_shape: usize,
) -> HwpxResult<()> {
    for warning in warnings.iter_mut() {
        match warning {
            RegistryBridgeWarning::FontFallback { slot: existing, count, .. }
                if *existing == slot =>
            {
                *count = count.checked_add(1).ok_or_else(|| HwpxError::InvalidStructure {
                    detail: "font fallback count overflow".into(),
                })?;
                return Ok(());
            }
            _ => {}
        }
    }
    warnings.push(RegistryBridgeWarning::FontFallback {
        requested_font: requested_font.into(),
        slot,
        char_shape,
        count: 1,
    });
    Ok(())
}

/// Bridge that converts registry-local style indices into store-local HWPX ids.
///
/// General and import constructors build font placement plans from registry font ranges.
/// The canonical saved form for font-range corrections is the document before
/// rebinding together with its registry. Rebuild the bridge from that pair before
/// encoding; intermediate style-store JSON does not preserve range corrections.
/// Saving and restoring a rebound document with its store as JSON keeps references
/// valid, but discards font placement plans. The restored pair uses the stored
/// projection without merging definitions or correcting font ranges, so reference
/// numbers and fonts can differ from direct encoding.
#[derive(Debug, Clone)]
pub struct HwpxRegistryBridge {
    style_store: HwpxStyleStore,
    char_shape_map: Vec<CharShapeIndex>,
    para_shape_map: Vec<ParaShapeIndex>,
    border_fill_map: Option<Vec<u32>>,
}

impl HwpxRegistryBridge {
    /// Builds a bridge using the default 한컴 style set.
    pub fn from_registry(registry: &StyleRegistry) -> HwpxResult<Self> {
        Self::from_registry_with(registry, HancomStyleSet::default())
    }

    /// Builds a bridge using a specific 한컴 style set.
    pub fn from_registry_with(
        registry: &StyleRegistry,
        style_set: HancomStyleSet,
    ) -> HwpxResult<Self> {
        Ok(Self::from_registry_with_diagnostics(registry, style_set, ListHeadPolicy::Template)?
            .value)
    }

    /// Builds a bridge and reports actual font substitutions during projection.
    ///
    /// Warnings retain the first registry character-shape index and requested
    /// name per font slot, with the total number of substitutions in that slot.
    ///
    /// # Errors
    /// Returns an error for invalid registry references or an overflowing
    /// warning count. Effective lists must not reference the reserved outline.
    pub fn from_registry_with_diagnostics(
        registry: &StyleRegistry,
        style_set: HancomStyleSet,
        list_policy: ListHeadPolicy,
    ) -> HwpxResult<crate::WithBridgeWarnings<Self>> {
        let RegistryStoreBuild { store, char_shape_map, para_shape_map, warnings } =
            HwpxStyleStore::from_registry_with_mappings(registry, style_set, list_policy)?;
        Ok(crate::WithBridgeWarnings {
            value: Self {
                style_store: store,
                char_shape_map,
                para_shape_map,
                border_fill_map: None,
            },
            warnings,
        })
    }

    /// Builds an import bridge with effective lists and registry-local table borders.
    ///
    /// Every explicit table/cell `border_fill_id` must be a one-based reference
    /// registered in `registry`. Rebinding maps it to the actual store position
    /// exactly once, including nested tables, captions, headers and footers.
    /// `None` remains an absent reference, not a borderless definition.
    /// The caller must keep the document and registry paired: raw store IDs
    /// cannot be distinguished from local IDs with the same numeric value.
    /// Existing constructors retain their raw border-reference semantics.
    ///
    /// Unlike the general bridge, this retains original percentage spacing in
    /// nonserialized import state. Direct encoding without a base can project
    /// eligible ASCII Cambria/Calibri body and table-cell paragraphs, including empty
    /// paragraphs and empty lines whose height the same face supplies, under the
    /// WordCompatible profile. JSON round trips discard this state; encoding
    /// with a base ignores it and preserves the current output spacing.
    ///
    /// Original border widths are retained in nonserialized import state. Without a base,
    /// WordCompatible body tables and tables nested in body cells project eligible border space
    /// into output cell margins. Eligibility is checked against the current structure on each
    /// encode. Ineligible candidates, including tables with nonzero cell spacing or cell-zone
    /// definitions, keep existing margins and report TableBorderSpaceApproximated; unmeasured
    /// uniform widths are projected with an advisory. The outside_scope reason covers direct
    /// bridge callers outside WordCompatible body/table-cell scope. Initial registry rebind
    /// rejects cell-zone references; encoding also checks zones added after rebind or supplied
    /// with already valid store references. No source-only exact-row or style information is
    /// inferred. HWPX decode and style-store JSON round trips discard this state; registry JSON
    /// preserves widths. Base encoding ignores import state. Core margins, stroke thickness,
    /// table offsets, column widths and pagination policy are unchanged.
    ///
    /// This explicit import bridge enables nonserialized output projections when encoding a
    /// WordCompatible document without a base; it does not verify DOCX provenance. Eligible
    /// paragraphs in every emitted container replace an oversized paragraph-end mark with the
    /// final text run's existing character shape. Empty paragraphs, trailing empty lines
    /// and ambiguous endings retain their source marks.
    /// Bulleted and outline paragraphs retain their source marks. An eligible numbered paragraph
    /// in the body or a table cell replaces its oversized end mark with the body character shape.
    /// Eligibility uses the assigned digit format and its single own-level reference, the
    /// original percentage of at least 100, an explicit marker character shape, and uniform
    /// measured body text. The rise supplied by the replaced mark is added to output space
    /// before, less the height Hancom adds for the marker itself at the output percentage.
    /// Eligible numbered Latin text also receives percentage correction without requiring
    /// end-mark replacement. Empty numbered paragraphs and empty final lines are excluded.
    /// An unrepresentable addition cancels replacement and percentage correction together.
    /// A dominant marker can retain local baseline differences; an unreplaced dominant marker
    /// can also retain a repeated advance difference. The Hancom line heights were
    /// measured with fonts shipped with Hancom on macOS; other font versions can give a different
    /// numbered-line height.
    /// Equal-size marks permit eligible Latin percentage-spacing correction when they use the
    /// body's Latin font family. Smaller marks with matching fonts and conservative layout
    /// attributes on the final nonempty text run also permit it, including bold or italic
    /// differences.
    /// Core retains the source mark, while the HWPX output
    /// loses its original editing formatting and reports ParagraphEndMarkReplaced. Line-spacing
    /// eligibility uses the mark actually emitted. Repeated encoding does not accumulate changes.
    /// HWPX decoding and style-store JSON round trips discard import state; base encoding ignores it.
    ///
    /// # Errors
    /// Returns an error for invalid registry references, unsupported character
    /// or paragraph border references, or overflowing diagnostic counts.
    /// Rebinding rejects unregistered table/cell references and explicit page
    /// or cell-zone borders, which this import contract does not yet support.
    pub fn from_registry_for_import(
        registry: &StyleRegistry,
        style_set: HancomStyleSet,
    ) -> HwpxResult<crate::WithBridgeWarnings<Self>> {
        let RegistryStoreBuild { mut store, char_shape_map, para_shape_map, warnings } =
            HwpxStyleStore::from_registry_import_mappings(registry, style_set)?;
        store.imported_paragraph_marks = true;
        let mut border_fill_map = Vec::new();
        let mut id = 1;
        while let Some(value) = registry.border_fill(id) {
            let mut fill = crate::style_store::HwpxBorderFill::default_table_border();
            fill.diagonal = None;
            for (source, target) in [
                (&value.border.left, &mut fill.left),
                (&value.border.right, &mut fill.right),
                (&value.border.top, &mut fill.top),
                (&value.border.bottom, &mut fill.bottom),
            ] {
                if source.line_type == hwpforge_foundation::BorderLineType::None {
                    target.line_type = "NONE".into();
                }
            }
            let widths =
                [&value.border.left, &value.border.right, &value.border.top, &value.border.bottom]
                    .map(|side| {
                        if side.line_type == hwpforge_foundation::BorderLineType::None {
                            Some(0)
                        } else {
                            side.width.map(|width| width.as_i32())
                        }
                    });
            let store_id = store.push_border_fill(fill);
            store.imported_border_widths.insert(store_id, widths);
            border_fill_map.push(store_id);
            id += 1;
        }
        Ok(crate::WithBridgeWarnings {
            value: Self {
                style_store: store,
                char_shape_map,
                para_shape_map,
                border_fill_map: Some(border_fill_map),
            },
            warnings,
        })
    }

    pub(crate) fn final_document(
        document: &Document<Validated>,
        store: &HwpxStyleStore,
        map: Vec<CharShapeIndex>,
    ) -> HwpxResult<Document<Validated>> {
        let bridge = Self {
            style_store: store.clone(),
            char_shape_map: map,
            para_shape_map: (0..store.para_shape_count()).map(ParaShapeIndex::new).collect(),
            border_fill_map: None,
        };
        bridge.rebind_validated_document(document)
    }

    /// Returns the built HWPX style store.
    pub fn style_store(&self) -> &HwpxStyleStore {
        &self.style_store
    }

    /// Consumes the bridge and returns the underlying style store.
    pub fn into_style_store(self) -> HwpxStyleStore {
        self.style_store
    }

    /// Rebinds a registry-backed draft document into store-local ids.
    ///
    /// All constructors remap these shared-IR axes:
    /// - `Paragraph.para_shape_id`
    /// - `Run.char_shape_id`, including memo anchor runs
    /// - Explicit `Control::Compose` character references (inherit sentinels stay unchanged)
    ///
    /// Bridges made with [`Self::from_registry_for_import`] additionally remap
    /// every table/cell border reference from the paired registry. Other
    /// constructors leave raw table/cell border references unchanged.
    ///
    /// Style references retain their document identity; the store resolves them
    /// to the selected default set's definition positions.
    ///
    /// # Errors
    ///
    /// Nesting depth above 32 returns [`crate::HwpxError::Core`] containing
    /// `CoreError::InvalidStructure` with `nesting_depth` context. Retrying
    /// gives the same rejection; reduce nesting before retrying.
    pub fn rebind_draft_document(
        &self,
        mut document: Document<Draft>,
    ) -> HwpxResult<Document<Draft>> {
        // 이것을 실패시키는 것: rebind_draft_document의 깊이 관문 삭제.
        for (si, section) in document.sections().iter().enumerate() {
            crate::depth::check_section_depth(section, si)?;
        }

        if let Some(map) = &self.border_fill_map {
            if document.sections().iter().any(|section| section.page_border_fills.is_some()) {
                return Err(HwpxError::InvalidStructure {
                    detail: "import page border references are unsupported".into(),
                });
            }
            let mut error = None;
            document.for_each_table_mut(|table| {
                if error.is_some() {
                    return;
                }
                let result = (|| {
                    if !table.cell_zones.is_empty() {
                        return Err(HwpxError::InvalidStructure {
                            detail: "import cell-zone border references are unsupported".into(),
                        });
                    }
                    rebind_border(&mut table.border_fill_id, map)?;
                    for row in &mut table.rows {
                        for cell in &mut row.cells {
                            rebind_border(&mut cell.border_fill_id, map)?;
                        }
                    }
                    Ok(())
                })();
                error = result.err();
            });
            if let Some(error) = error {
                return Err(error);
            }
        }
        self.rebind_sections(document.sections_mut())?;
        Ok(document)
    }

    /// Rebinds a validated document by cloning its structure into a draft,
    /// remapping style indices, and validating again.
    pub fn rebind_validated_document(
        &self,
        document: &Document<Validated>,
    ) -> HwpxResult<Document<Validated>> {
        let mut draft = Document::with_metadata(document.metadata().clone());
        draft.set_layout_profile(document.layout_profile());
        if let Some(basis) = document.format_source::<crate::decoder::SourceBasis>() {
            draft.set_format_source(basis);
        }
        for section in document.sections().iter().cloned() {
            draft.add_section(section);
        }
        self.rebind_draft_document(draft)?.validate().map_err(Into::into)
    }

    fn rebind_sections(&self, sections: &mut [Section]) -> HwpxResult<()> {
        for section in sections {
            self.rebind_section(section)?;
        }
        Ok(())
    }

    fn rebind_section(&self, section: &mut Section) -> HwpxResult<()> {
        self.rebind_paragraphs(&mut section.paragraphs)?;
        // Each `<hp:header>` / `<hp:footer>` is independently
        // rebound to keep all multi-cardinality variants consistent.
        for header in section.headers.iter_mut() {
            self.rebind_paragraphs(&mut header.paragraphs)?;
        }
        for footer in section.footers.iter_mut() {
            self.rebind_paragraphs(&mut footer.paragraphs)?;
        }
        if let Some(master_pages) = section.master_pages.as_mut() {
            for master_page in master_pages {
                self.rebind_paragraphs(&mut master_page.paragraphs)?;
            }
        }
        Ok(())
    }

    fn rebind_paragraphs(&self, paragraphs: &mut [Paragraph]) -> HwpxResult<()> {
        for paragraph in paragraphs {
            self.rebind_paragraph_tree(paragraph)?;
        }
        Ok(())
    }

    /// Rebinds `paragraph` and every paragraph nested in it, through Core's
    /// one paragraph traversal ([`Paragraph::for_each_paragraph_mut`]) — so a
    /// container Core walks (group children, nested groups, …) cannot be
    /// missed here (the group arm used to be skipped).
    /// That traversal does not enter run pictures' captions; those are
    /// rebound from their run ([`Self::rebind_own`]). Each paragraph is
    /// visited once — the mapping is not idempotent.
    fn rebind_paragraph_tree(&self, paragraph: &mut Paragraph) -> HwpxResult<()> {
        let mut first_error = None;
        paragraph.for_each_paragraph_mut(|p| {
            if first_error.is_none() {
                first_error = self.rebind_own(p).err();
            }
        });
        first_error.map_or(Ok(()), Err)
    }

    /// The style references of `paragraph` itself and its runs — not of the
    /// paragraphs nested in them, which the traversal visits on its own.
    fn rebind_own(&self, paragraph: &mut Paragraph) -> HwpxResult<()> {
        self.style_store.effective_style_position(paragraph.style_ref)?;
        paragraph.para_shape_id = self.map_para_shape(paragraph.para_shape_id)?;
        // The end mark's char shape is a char shape reference too.
        // 이것을 실패시키는 것: 이 다시 매기기를 지우기
        // (`end_char_shape_is_rebound_in_a_cell`).
        if let Some(end) = paragraph.end_char_shape {
            paragraph.end_char_shape = Some(self.map_char_shape(end)?);
        }
        for run in &mut paragraph.runs {
            self.rebind_run(run)?;
        }
        Ok(())
    }

    fn rebind_run(&self, run: &mut hwpforge_core::Run) -> HwpxResult<()> {
        run.char_shape_id = self.map_char_shape(run.char_shape_id)?;
        if let RunContent::Control(control) = &mut run.content {
            match control.as_mut() {
                hwpforge_core::Control::Compose { char_pr_ids, .. } => {
                    for id in char_pr_ids
                        .iter_mut()
                        .take(crate::encoder::wire_rules::COMPOSE_CHAR_PR_LIMIT)
                        .filter(|id| **id != u32::MAX)
                    {
                        *id = self.map_char_shape(CharShapeIndex::new(*id as usize))?.get() as u32;
                    }
                }
                hwpforge_core::Control::Memo { anchor_runs, .. } => {
                    for anchor in anchor_runs {
                        self.rebind_run(anchor)?;
                    }
                }
                _ => {}
            }
        }
        if let RunContent::Image(Image { caption: Some(caption), .. }) = &mut run.content {
            self.rebind_paragraphs(&mut caption.paragraphs)?;
        }
        Ok(())
    }

    fn map_char_shape(&self, index: CharShapeIndex) -> HwpxResult<CharShapeIndex> {
        self.char_shape_map.get(index.get()).copied().ok_or(HwpxError::IndexOutOfBounds {
            kind: "registry char_shape",
            index: index.get() as u32,
            max: self.char_shape_map.len() as u32,
        })
    }

    fn map_para_shape(&self, index: ParaShapeIndex) -> HwpxResult<ParaShapeIndex> {
        self.para_shape_map.get(index.get()).copied().ok_or(HwpxError::IndexOutOfBounds {
            kind: "registry para_shape",
            index: index.get() as u32,
            max: self.para_shape_map.len() as u32,
        })
    }
}

fn rebind_border(reference: &mut Option<u32>, map: &[u32]) -> HwpxResult<()> {
    if let Some(id) = reference {
        *id = id.checked_sub(1).and_then(|index| map.get(index as usize)).copied().ok_or_else(
            || HwpxError::InvalidStructure {
                detail: format!("unregistered import border reference {id}"),
            },
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    // 이것을 실패시키는 것: 글꼴 인용 제한 제거, 512 경계 변경, 바이트 단위 절단, 생략 기호 제거.
    #[test]
    fn font_messages_bound_unicode_names_and_keep_aggregate_details() {
        for (length, expected_name) in [
            (511, concat!(
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
            )),
            (512, concat!(
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
            )),
            (513, concat!(
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가가",
                "…",
            )),
        ] {
            for (count, suffix) in [(1, ""), (2, " (total 2 occurrences; first example only; subsequent locations omitted)")] {
                let warning = RegistryBridgeWarning::FontFallback {
                    requested_font: "가".repeat(length), slot: "font", char_shape: 0, count,
                };
                assert_eq!(warning.message(), format!("Requested font '{expected_name}' is absent; using the first registered font{suffix}"));
                assert_eq!(warning.count(), count);
            }
        }
    }

    use super::*;
    use hwpforge_blueprint::builtins::builtin_default;
    use hwpforge_blueprint::registry::StyleRegistry;
    use hwpforge_core::caption::{Caption, CaptionSide};
    use hwpforge_core::control::Control;
    use hwpforge_core::document::Document;
    use hwpforge_core::image::{Image, ImageFormat};
    use hwpforge_core::paragraph::Paragraph;
    use hwpforge_core::run::Run;
    use hwpforge_core::section::{HeaderFooter, MasterPage, Section};
    use hwpforge_core::table::{Table, TableCell, TableRow};
    use hwpforge_core::PageSettings;
    use hwpforge_core::StyleLookup;
    use hwpforge_foundation::{ApplyPageType, HwpUnit, StyleRef};

    #[test]
    fn fallback_count_overflow_uses_the_existing_error_path() {
        // 이것을 실패시키는 것: checked_add를 wrapping_add 또는 saturating_add로 바꾸기.
        let mut warnings = vec![RegistryBridgeWarning::FontFallback {
            requested_font: "First".into(),
            slot: "font",
            char_shape: 2,
            count: u64::MAX,
        }];
        let error = record_font_fallback(&mut warnings, "Later", "font", 3).unwrap_err();
        assert!(matches!(error, HwpxError::InvalidStructure { .. }));
    }

    fn body_registry() -> (StyleRegistry, CharShapeIndex, ParaShapeIndex) {
        let template = builtin_default().unwrap();
        let registry = StyleRegistry::from_template(&template).unwrap();
        let body = *registry.get_style("body").unwrap();
        (registry, body.char_shape_id, body.para_shape_id)
    }

    fn simple_paragraph(char_shape_id: CharShapeIndex, para_shape_id: ParaShapeIndex) -> Paragraph {
        Paragraph::with_runs(vec![Run::text("body", char_shape_id)], para_shape_id)
    }

    #[test]
    fn rebind_draft_document_remaps_nested_registry_indices() {
        let (registry, body_cs, body_ps) = body_registry();
        let bridge = HwpxRegistryBridge::from_registry(&registry).unwrap();
        let expected_char = bridge.char_shape_map[body_cs.get()];
        let expected_para = bridge.para_shape_map[body_ps.get()];

        let mut root = simple_paragraph(body_cs, body_ps).with_style(StyleRef::new(2));
        let table = Table::new(vec![TableRow::new(vec![TableCell::new(
            vec![simple_paragraph(body_cs, body_ps)],
            HwpUnit::from_mm(30.0).unwrap(),
        )])])
        .with_caption(Caption::new(vec![simple_paragraph(body_cs, body_ps)], CaptionSide::Bottom));
        root.add_run(Run::table(table, body_cs));
        root.add_run(Run::image(
            Image::new(
                "BinData/image1.png",
                HwpUnit::from_mm(10.0).unwrap(),
                HwpUnit::from_mm(10.0).unwrap(),
                ImageFormat::Png,
            )
            .with_caption(Caption::new(
                vec![simple_paragraph(body_cs, body_ps)],
                CaptionSide::Bottom,
            )),
            body_cs,
        ));
        root.add_run(Run::control(
            Control::TextBox {
                frame: hwpforge_core::ObjectFrame::new(),
                text_margin: None,
                paragraphs: vec![simple_paragraph(body_cs, body_ps)],
                width: HwpUnit::from_mm(20.0).unwrap(),
                height: HwpUnit::from_mm(10.0).unwrap(),
                placement: None,
                caption: Some(Caption::new(
                    vec![simple_paragraph(body_cs, body_ps)],
                    CaptionSide::Bottom,
                )),
                style: None,
                text_vertical_align: hwpforge_foundation::VerticalAlign::Top,
            },
            body_cs,
        ));
        root.add_run(Run::control(
            Control::memo(vec![simple_paragraph(body_cs, body_ps)]),
            body_cs,
        ));

        let mut section = Section::with_paragraphs(vec![root], PageSettings::a4());
        section.headers.push(HeaderFooter::all_pages(vec![simple_paragraph(body_cs, body_ps)]));
        section.footers.push(HeaderFooter::all_pages(vec![simple_paragraph(body_cs, body_ps)]));
        section.master_pages = Some(vec![MasterPage::new(
            ApplyPageType::Both,
            vec![simple_paragraph(body_cs, body_ps)],
        )]);

        let mut document = Document::new();
        document.add_section(section);

        let rebound = bridge.rebind_draft_document(document).unwrap();
        let section = &rebound.sections()[0];
        let root = &section.paragraphs[0];
        assert_eq!(root.para_shape_id, expected_para);
        assert_eq!(root.style_ref, Some(StyleRef::new(2)));
        assert_eq!(root.runs[0].char_shape_id, expected_char);

        let table_run = root.runs[1].content.as_table().unwrap();
        assert_eq!(table_run.rows[0].cells[0].paragraphs[0].para_shape_id, expected_para);
        assert_eq!(table_run.rows[0].cells[0].paragraphs[0].runs[0].char_shape_id, expected_char);
        assert_eq!(table_run.caption.as_ref().unwrap().paragraphs[0].para_shape_id, expected_para);

        let image_run = root.runs[2].content.as_image().unwrap();
        assert_eq!(image_run.caption.as_ref().unwrap().paragraphs[0].para_shape_id, expected_para);

        match root.runs[3].content.as_control().unwrap() {
            Control::TextBox { paragraphs, caption, .. } => {
                assert_eq!(paragraphs[0].para_shape_id, expected_para);
                assert_eq!(caption.as_ref().unwrap().paragraphs[0].para_shape_id, expected_para);
            }
            other => panic!("expected textbox, got {other:?}"),
        }
        match root.runs[4].content.as_control().unwrap() {
            Control::Memo { content, .. } => {
                assert_eq!(content[0].para_shape_id, expected_para);
            }
            other => panic!("expected memo, got {other:?}"),
        }

        assert_eq!(section.headers.first().unwrap().paragraphs[0].para_shape_id, expected_para);
        assert_eq!(section.footers.first().unwrap().paragraphs[0].para_shape_id, expected_para);
        assert_eq!(
            section.master_pages.as_ref().unwrap()[0].paragraphs[0].para_shape_id,
            expected_para
        );
    }

    /// A paragraph's end-mark char shape is rebound like its
    /// runs', also in a table cell.
    ///
    /// 이것을 실패시키는 것: `end_char_shape` 다시 매기기를 지우기.
    #[test]
    fn end_char_shape_is_rebound_in_a_cell() {
        let (registry, body_cs, body_ps) = body_registry();
        let bridge = HwpxRegistryBridge::from_registry(&registry).unwrap();
        let expected = bridge.char_shape_map[body_cs.get()];
        assert_ne!(expected, body_cs, "the test needs a remapped id");
        let mut cell_para = simple_paragraph(body_cs, body_ps);
        cell_para.end_char_shape = Some(body_cs);
        let table = Table::new(vec![TableRow::new(vec![TableCell::new(
            vec![cell_para],
            HwpUnit::from_mm(30.0).unwrap(),
        )])]);
        let mut root = simple_paragraph(body_cs, body_ps);
        root.add_run(Run::table(table, body_cs));
        let mut document = Document::new();
        document.add_section(Section::with_paragraphs(vec![root], PageSettings::a4()));
        let rebound = bridge.rebind_draft_document(document).unwrap();
        let table = rebound.sections()[0].paragraphs[0].runs[1].content.as_table().unwrap();
        assert_eq!(table.rows[0].cells[0].paragraphs[0].end_char_shape, Some(expected));
    }

    /// A group's picture caption and a text box inside a
    /// nested group are rebound too (char shape, end mark and para shape).
    /// 이것을 실패시키는 것: 묶음을 건너뛰기 · 중첩 묶음으로 내려가지 않기 ·
    /// 같은 문단을 두 번 다시 매기기(매핑이 항등이 아니라 값이 어긋난다).
    #[test]
    fn group_children_are_rebound() {
        use hwpforge_core::control::GroupChild;
        let (registry, body_cs, body_ps) = body_registry();
        let bridge = HwpxRegistryBridge::from_registry(&registry).unwrap();
        let expected_char = bridge.char_shape_map[body_cs.get()];
        let expected_para = bridge.para_shape_map[body_ps.get()];
        assert_ne!(expected_char, body_cs, "the test needs a remapped id");
        let mm = |v: f64| HwpUnit::from_mm(v).unwrap();
        let mut captioned = simple_paragraph(body_cs, body_ps);
        captioned.end_char_shape = Some(body_cs);
        let picture = Image::new("BinData/image1.png", mm(10.0), mm(10.0), ImageFormat::Png)
            .with_caption(Caption::new(vec![captioned], CaptionSide::Bottom));
        let group = |children| Control::Group {
            frame: hwpforge_core::ObjectFrame::new(),
            children,
            width: mm(20.0),
            height: mm(20.0),
            placement: None,
            inst_id: None,
        };
        let inner = group(vec![GroupChild::Shape(Control::text_box(
            vec![simple_paragraph(body_cs, body_ps)],
            mm(10.0),
            mm(10.0),
        ))]);
        let outer = group(vec![GroupChild::Picture(picture), GroupChild::Shape(inner)]);
        let mut root = simple_paragraph(body_cs, body_ps);
        root.add_run(Run::control(outer, body_cs));
        let mut document = Document::new();
        document.add_section(Section::with_paragraphs(vec![root], PageSettings::a4()));

        let rebound = bridge.rebind_draft_document(document).unwrap();
        let Some(Control::Group { children, .. }) =
            rebound.sections()[0].paragraphs[0].runs[1].content.as_control()
        else {
            panic!("group");
        };
        let GroupChild::Picture(picture) = &children[0] else { panic!("picture") };
        let caption = &picture.caption.as_ref().unwrap().paragraphs[0];
        assert_eq!(caption.para_shape_id, expected_para);
        assert_eq!(caption.runs[0].char_shape_id, expected_char);
        assert_eq!(caption.end_char_shape, Some(expected_char));
        let GroupChild::Shape(Control::Group { children: nested, .. }) = &children[1] else {
            panic!("nested group")
        };
        let GroupChild::Shape(Control::TextBox { paragraphs, .. }) = &nested[0] else {
            panic!("text box")
        };
        assert_eq!(paragraphs[0].para_shape_id, expected_para);
        assert_eq!(paragraphs[0].runs[0].char_shape_id, expected_char);
    }

    #[test]
    fn rebind_validated_document_preserves_structure() {
        let (registry, body_cs, body_ps) = body_registry();
        let bridge = HwpxRegistryBridge::from_registry(&registry).unwrap();

        let mut draft = Document::new();
        draft.add_section(Section::with_paragraphs(
            vec![simple_paragraph(body_cs, body_ps).with_style(StyleRef::new(2))],
            PageSettings::a4(),
        ));
        let validated = draft.validate().unwrap();

        let rebound = bridge.rebind_validated_document(&validated).unwrap();
        assert_eq!(rebound.section_count(), 1);
        assert_eq!(rebound.sections()[0].paragraphs[0].style_ref, Some(StyleRef::new(2)));
        assert_eq!(
            rebound.sections()[0].paragraphs[0].para_shape_id,
            bridge.para_shape_map[body_ps.get()]
        );
    }

    #[test]
    fn registry_bridge_preserves_builtin_style_id_space() {
        let (mut registry, _, _) = body_registry();
        let body = *registry.get_style("body").unwrap();
        registry
            .register_style(
                "custom_body_copy".to_string(),
                body.char_shape_id,
                body.para_shape_id,
                body.font_id,
            )
            .unwrap();

        let bridge = HwpxRegistryBridge::from_registry(&registry).unwrap();

        assert_eq!(
            bridge.style_store().style_name(bridge.style_store().style_ref_at(2).unwrap()),
            Some("개요 1")
        );
        assert_eq!(
            bridge.style_store().style_name(registry.get_style("body").unwrap().style_ref()),
            Some("body")
        );
        assert_eq!(
            bridge
                .style_store()
                .style_name(registry.get_style("custom_body_copy").unwrap().style_ref()),
            Some("custom_body_copy")
        );
    }
    // 이것을 실패시키는 것: 메모 표시 대상 또는 글자겹침의 재매핑을 생략하기,
    // 상속 표식이나 잘리는 참조까지 매핑하기, 출력 참조 수를 바꾸기.
    #[test]
    fn memo_and_compose_references_use_store_indices() {
        use hwpforge_core::ImageStore;
        use std::io::Read;

        let (registry, body, para) = body_registry();
        let bridge = HwpxRegistryBridge::from_registry(&registry).unwrap();
        let expected = bridge.char_shape_map[body.get()];
        assert_ne!(body, expected);
        let compose = |ids| Control::Compose {
            compose_text: "12".into(),
            circle_type: "CHAR".into(),
            char_sz: 0,
            compose_type: "SPREAD".into(),
            char_pr_ids: ids,
        };
        let mut ids = vec![body.get() as u32; 10];
        ids[1] = u32::MAX;
        ids.push(u32::MAX - 1);
        let mut root = simple_paragraph(body, para);
        root.add_run(Run::control(compose(ids), body));
        root.add_run(Run::control(
            Control::memo_with_anchor(
                vec![simple_paragraph(body, para)],
                vec![Run::text("Anchor", body)],
            ),
            body,
        ));
        let document = |paragraph| {
            let mut doc = Document::new();
            doc.add_section(Section::with_paragraphs(vec![paragraph], PageSettings::a4()));
            doc
        };
        let rebound = bridge.rebind_draft_document(document(root)).unwrap();
        let runs = &rebound.sections()[0].paragraphs[0].runs;
        let Some(Control::Compose { char_pr_ids, .. }) = runs[1].content.as_control() else {
            panic!("compose");
        };
        assert_eq!(char_pr_ids[0], expected.get() as u32);
        assert_eq!(char_pr_ids[1], u32::MAX);
        assert_eq!(char_pr_ids[2..10], [expected.get() as u32; 8]);
        assert_eq!(char_pr_ids[10], u32::MAX - 1);
        let Some(Control::Memo { anchor_runs, .. }) = runs[2].content.as_control() else {
            panic!("memo");
        };
        assert_eq!(anchor_runs[0].char_shape_id, expected);
        let bytes = crate::HwpxEncoder::encode(
            &rebound.validate().unwrap(),
            bridge.style_store(),
            &ImageStore::new(),
        )
        .unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut section = String::new();
        archive.by_name("Contents/section0.xml").unwrap().read_to_string(&mut section).unwrap();
        let section = crate::test_support::xml::Element::parse(&section);
        let compose_node = section.find("hp:compose");
        assert_eq!(compose_node.attr("charPrCnt"), Some("10"));
        assert_eq!(compose_node.child_names(), ["hp:charPr"; 10]);
        assert_eq!(
            compose_node.children.iter().map(|child| child.attr("prIDRef")).collect::<Vec<_>>(),
            [
                Some("7"),
                Some("4294967295"),
                Some("7"),
                Some("7"),
                Some("7"),
                Some("7"),
                Some("7"),
                Some("7"),
                Some("7"),
                Some("7"),
            ]
        );
        let anchors: Vec<_> = section
            .descendants("hp:run")
            .into_iter()
            .filter(|run| {
                run.children.iter().any(|child| child.name == "hp:t" && child.text == "Anchor")
            })
            .collect();
        assert_eq!(anchors.len(), 1);
        assert_eq!(anchors[0].attr("charPrIDRef"), Some("7"));

        let mut bad = simple_paragraph(body, para);
        bad.add_run(Run::control(compose(vec![registry.char_shapes.len() as u32]), body));
        assert!(matches!(
            bridge.rebind_draft_document(document(bad)),
            Err(HwpxError::IndexOutOfBounds { kind: "registry char_shape", .. })
        ));
    }

    // 이것을 실패시키는 것: run·끝 표시·스타일·번호/글머리의 참조 매핑을 각각 우회하기.
    #[test]
    fn range_identity_reaches_every_reference_container() {
        use hwpforge_blueprint::{style::FontFamilyRange, ListMarkerLayout};
        use hwpforge_core::{BulletDef, ImageStore, NumberingDef, ParagraphListRef};
        use hwpforge_foundation::{BulletIndex, FontIndex, NumberingIndex};
        // 이것을 실패시키는 것: 빈 표와 비어 있지 않은 표 사이의 양방향 재사용 참조를 매핑하지 않기.
        for (first_has_ranges, second_has_ranges) in [(true, true), (true, false), (false, true)] {
            let (mut registry, body, para) = body_registry();
            let shape = &mut registry.char_shapes[body.get()];
            shape.font_ranges = vec![FontFamilyRange::new(65, 65, shape.font.clone()).unwrap()];
            let mut duplicate = shape.clone();
            duplicate.font_ranges =
                vec![FontFamilyRange::new(66, 66, duplicate.font.clone()).unwrap()];
            if !first_has_ranges {
                shape.font_ranges.clear();
            }
            if !second_has_ranges {
                duplicate.font_ranges.clear();
            }
            let duplicate_id = CharShapeIndex::new(registry.char_shapes.len());
            registry.char_shapes.push(duplicate);
            let style = registry
                .register_style("duplicate".into(), duplicate_id, para, FontIndex::new(0))
                .unwrap();
            let numbering = NumberingDef::default_outline();
            let numbering_id = NumberingIndex::new(registry.numberings.len());
            let bullet_id = BulletIndex::new(registry.bullets.len());
            registry.bullets.push(BulletDef {
                id: 1,
                bullet_char: "•".into(),
                checked_char: None,
                use_image: false,
                para_head: numbering.levels[0].clone(),
            });
            registry.numberings.push(numbering);
            let mut paragraphs = Vec::new();
            for list in [
                ParagraphListRef::Number { numbering_id, level: 0 },
                ParagraphListRef::Bullet { bullet_id, level: 0 },
            ] {
                let mut p = registry.para_shapes[para.get()].clone();
                p.list = Some(list);
                let mut layout = ListMarkerLayout::new(
                    hwpforge_blueprint::ListMarkerAlign::Left,
                    hwpforge_blueprint::ListTextStart::FromAnchor(HwpUnit::new(1000).unwrap()),
                )
                .unwrap();
                layout.char_shape = Some(duplicate_id);
                p.list_marker = Some(layout);
                let id = ParaShapeIndex::new(registry.para_shapes.len());
                registry.para_shapes.push(p);
                paragraphs.push(simple_paragraph(duplicate_id, id));
            }
            let mut leaf = simple_paragraph(duplicate_id, para).with_style(style);
            leaf.end_char_shape = Some(duplicate_id);
            leaf.add_run(Run::control(
                Control::hyperlink("link", "https://example.invalid"),
                duplicate_id,
            ));
            let mut root = leaf.clone();
            root.add_run(Run::control(
                Control::Compose {
                    compose_text: "12".into(),
                    circle_type: "CHAR".into(),
                    char_sz: 0,
                    compose_type: "SPREAD".into(),
                    char_pr_ids: {
                        let mut ids = vec![u32::MAX; 10];
                        ids[0] = duplicate_id.get() as u32;
                        ids.push(u32::MAX - 1);
                        ids
                    },
                },
                duplicate_id,
            ));
            root.add_run(Run::control(Control::footnote(vec![leaf.clone()]), duplicate_id));
            root.add_run(Run::control(Control::endnote(vec![leaf.clone()]), duplicate_id));
            root.add_run(Run::control(
                Control::text_box(
                    vec![leaf.clone()],
                    HwpUnit::new(1000).unwrap(),
                    HwpUnit::new(1000).unwrap(),
                ),
                duplicate_id,
            ));
            root.add_run(Run::control(
                Control::Group {
                    frame: hwpforge_core::ObjectFrame::new(),
                    children: vec![hwpforge_core::control::GroupChild::Shape(Control::text_box(
                        vec![leaf.clone()],
                        HwpUnit::new(1000).unwrap(),
                        HwpUnit::new(1000).unwrap(),
                    ))],
                    width: HwpUnit::new(1000).unwrap(),
                    height: HwpUnit::new(1000).unwrap(),
                    placement: None,
                    inst_id: None,
                },
                duplicate_id,
            ));
            root.add_run(Run::table(
                Table::new(vec![TableRow::new(vec![TableCell::new(
                    vec![leaf.clone()],
                    HwpUnit::new(10000).unwrap(),
                )])])
                .with_caption(Caption::new(vec![leaf.clone()], CaptionSide::Bottom)),
                duplicate_id,
            ));
            root.add_run(Run::control(
                Control::memo_with_anchor(
                    vec![leaf.clone()],
                    vec![Run::text("Anchor", duplicate_id)],
                ),
                duplicate_id,
            ));
            root.add_run(Run::image(
                Image::new(
                    "image.png",
                    HwpUnit::new(100).unwrap(),
                    HwpUnit::new(100).unwrap(),
                    ImageFormat::Png,
                )
                .with_caption(Caption::new(vec![leaf.clone()], CaptionSide::Bottom)),
                duplicate_id,
            ));
            paragraphs.insert(0, root);
            let mut section = Section::with_paragraphs(paragraphs, PageSettings::a4());
            section.headers.push(HeaderFooter::all_pages(vec![leaf.clone()]));
            section.footers.push(HeaderFooter::all_pages(vec![leaf.clone()]));
            section.master_pages = Some(vec![MasterPage::new(ApplyPageType::Both, vec![leaf])]);
            let mut doc = Document::new();
            doc.add_section(section);
            let bridge = HwpxRegistryBridge::from_registry(&registry).unwrap();
            let expected = bridge.char_shape_map[body.get()];
            assert_eq!(bridge.char_shape_map[duplicate_id.get()], expected);
            assert_eq!(bridge.style_store.style_char_shape(style), Some(expected));
            for p in &registry.para_shapes[registry.para_shapes.len() - 2..] {
                let id = registry
                    .para_shapes
                    .iter()
                    .position(|candidate| std::ptr::eq(candidate, p))
                    .unwrap();
                let mapped = bridge.para_shape_map[id];
                assert_eq!(
                    bridge.style_store.list_marker_layouts[&(mapped.get() as u32)].char_shape,
                    Some(expected)
                );
            }
            let mut rebound = bridge.rebind_draft_document(doc).unwrap();
            rebound.for_each_paragraph_mut(|p| {
                for r in &p.runs {
                    assert_eq!(r.char_shape_id, expected);
                    if let Some(Control::Memo { anchor_runs, .. }) = r.content.as_control() {
                        assert_eq!(anchor_runs[0].char_shape_id, expected);
                    }
                }
                if let Some(end) = p.end_char_shape {
                    assert_eq!(end, expected);
                }
            });
            let Some(Control::Compose { char_pr_ids, .. }) =
                rebound.sections()[0].paragraphs[0].runs[2].content.as_control()
            else {
                panic!("compose")
            };
            assert_eq!(char_pr_ids[0], expected.get() as u32);
            assert_eq!(char_pr_ids[1..10], [u32::MAX; 9]);
            assert_eq!(char_pr_ids[10], u32::MAX - 1);
            let image = rebound.sections()[0].paragraphs[0]
                .runs
                .last()
                .unwrap()
                .content
                .as_image()
                .unwrap();
            assert_eq!(
                image.caption.as_ref().unwrap().paragraphs[0].runs[0].char_shape_id,
                expected
            );
            // Omit only the image payload from this encoding probe.
            rebound.sections_mut()[0].paragraphs[0].runs.pop();
            let doc = rebound.validate().unwrap();
            let bytes =
                crate::HwpxEncoder::encode(&doc, bridge.style_store(), &ImageStore::new()).unwrap();
            let store: HwpxStyleStore =
                serde_json::from_str(&serde_json::to_string(bridge.style_store()).unwrap())
                    .unwrap();
            assert_eq!(
                bytes,
                crate::HwpxEncoder::encode(&doc, &store, &ImageStore::new()).unwrap()
            );
            let decoded = crate::HwpxDecoder::decode(&bytes).unwrap();
            assert_eq!(
                decoded.style_store.header_fidelity.numbering[&(numbering_id.get() as u32 + 1)][&1]
                    .char_pr_id_ref,
                expected.get() as u32
            );
            assert_eq!(
                decoded.style_store.header_fidelity.bullet[&(bullet_id.get() as u32 + 1)][&0]
                    .char_pr_id_ref,
                expected.get() as u32
            );
            let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
            use std::io::Read;
            let mut header = String::new();
            archive.by_name("Contents/header.xml").unwrap().read_to_string(&mut header).unwrap();
            let header = crate::test_support::xml::Element::parse(&header);
            let expected_ref = expected.get().to_string();
            // 이것을 실패시키는 것: 번호·글머리 paraHead의 참조를 다른 글자 모양으로 출력하기.
            for (container, index, level) in
                [("hh:numberings", numbering_id.get(), "1"), ("hh:bullets", bullet_id.get(), "0")]
            {
                let heads: Vec<_> = header.find(container).children[index]
                    .descendants("hh:paraHead")
                    .into_iter()
                    .filter(|head| head.attr("level") == Some(level))
                    .collect();
                assert_eq!(heads.len(), 1);
                assert_eq!(heads[0].attr("charPrIDRef"), Some(expected_ref.as_str()));
            }
            let mut section = String::new();
            archive.by_name("Contents/section0.xml").unwrap().read_to_string(&mut section).unwrap();
            let section = crate::test_support::xml::Element::parse(&section);
            let links: Vec<_> = section
                .descendants("hp:run")
                .into_iter()
                .filter(|run| {
                    run.children.iter().any(|child| child.name == "hp:t" && child.text == "link")
                })
                .collect();
            assert!(!links.is_empty());
            // 이것을 실패시키는 것: 하이퍼링크 필드 종류나 ctrl·텍스트·ctrl 순서를 바꾸기.
            for link in links {
                assert_eq!(link.child_names(), ["hp:ctrl", "hp:t", "hp:ctrl"]);
                assert_eq!(link.children[0].child("hp:fieldBegin").attr("type"), Some("HYPERLINK"));
                assert_eq!(link.children[2].child_names(), ["hp:fieldEnd"]);
            }
            let mut nodes = vec![&section];
            let mut char_refs = std::collections::BTreeSet::new();
            while let Some(node) = nodes.pop() {
                if let Some(value) = node.attr("charPrIDRef") {
                    char_refs.insert(value);
                }
                nodes.extend(&node.children);
            }
            // 이것을 실패시키는 것: 합쳐진 중복 글자 모양의 ID를 section 참조에 남기기.
            assert_eq!(char_refs, std::collections::BTreeSet::from([expected_ref.as_str()]));
        }
    }
}
