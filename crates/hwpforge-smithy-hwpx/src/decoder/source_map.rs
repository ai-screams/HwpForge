//! Decoder-owned wire ↔ Core provenance.
//!
//! The XML reader numbers every element and retains its original byte range.
//! Conversion records those identities when it emits Core runs, including
//! normalization and Memo folding. No consumer may reconstruct slot identity
//! by interpreting raw XML. `SectionPreservation.text_slots` is a projection;
//! its public format and version stay unchanged.
//!
//! New editors query `SourceMap::node` for original bytes and FieldInventory
//! for run/paragraph/insertion preflight, then add their consumer column to
//! the field representation matrix. Nodes also prepare row/paragraph editing
//! and byte-preserving re-encoding of unchanged subtrees.
use crate::exchange::{PreservedTextSlot, TextLocator};
use crate::{HwpxError, HwpxResult};
use hwpforge_core::field_inventory::FieldInventory;
use hwpforge_core::node_path::{CorePath, NodeKind};
use hwpforge_core::source_xml::{UnclosedOrigin, XmlSource};
use hwpforge_core::{Control, Paragraph, RunContent, Section};
use hwpforge_foundation::NumberingIndex;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

/// An original node location in a package part.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct SourceNode {
    path: CorePath,
    kind: NodeKind,
    part: String,
    ranges: Vec<Range<usize>>,
    copy: SourceCoverage,
    envelopes: Vec<usize>,
}
impl SourceNode {
    #[cfg(test)]
    pub(crate) fn with_coverage(&self, copy: SourceCoverage) -> Self {
        let mut node = self.clone();
        node.copy = copy;
        node
    }
    /// Shared Core address.
    pub fn path(&self) -> &CorePath {
        &self.path
    }
    /// Semantic node category.
    pub fn kind(&self) -> NodeKind {
        self.kind
    }
    /// Package part path.
    pub fn part(&self) -> &str {
        &self.part
    }
    /// Contributing elements in source order. May overlap or contain each
    /// other; do not concatenate these. Use `copy_source` for copying.
    pub fn ranges(&self) -> &[Range<usize>] {
        &self.ranges
    }
    /// Complete normalized copy fragments, or explicit absence of recording.
    pub fn copy_source(&self) -> &SourceCoverage {
        &self.copy
    }
}
/// Whether the decoder recorded all source contributions for a Core node.
/// Copy ranges are ordered, disjoint unions of whole source elements. Nested
/// and duplicate contributions are emitted once. They are XML fragments, not
/// necessarily a standalone document; ancestor namespace bindings still apply.
/// A missing record never means an empty node or permission to copy nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SourceCoverage {
    /// All contributions are known, including folded descendants.
    Complete(Vec<Range<usize>>),
    /// Some contributions are missing, or a wire run is shared with another
    /// Core node. These ranges cannot independently replace this Core node.
    Incomplete(Vec<Range<usize>>),
    /// This parser path did not record the node (for example external masters).
    Unrecorded,
}
#[derive(Debug, Clone)]
pub(crate) struct ParagraphSource {
    pub(crate) outer: Range<usize>,
    pub(crate) id_value: Option<Range<usize>>,
    pub(crate) prefix: String,
    pub(crate) has_properties: bool,
}
/// Immutable provenance emitted by the decoder.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct SourceMap {
    pub(crate) source_digest: [u8; 32],
    nodes: BTreeMap<CorePath, SourceNode>,
    slots: Vec<PreservedTextSlot>,
    // Core validation placeholders without a wire run, not editable wire slots.
    pub(crate) synthetic_empty_texts: BTreeSet<String>,
    pub(crate) text_elements: BTreeMap<usize, hwpforge_core::source_xml::XmlElement>,
    pub(crate) paragraphs: Vec<ParagraphSource>,
    pub(crate) unclosed: Vec<UnclosedOrigin>,
    pub(crate) cache_flow: crate::cache_flow::ParagraphFlow,
}
impl SourceMap {
    #[cfg(test)]
    pub(crate) fn set_node_coverage(&mut self, path: &CorePath, copy: SourceCoverage) {
        self.nodes.get_mut(path).unwrap().copy = copy;
    }
    #[cfg(test)]
    pub(crate) fn set_node_ranges(&mut self, path: &CorePath, ranges: Vec<Range<usize>>) {
        self.nodes.get_mut(path).unwrap().ranges = ranges;
    }
    #[cfg(test)]
    pub(crate) fn set_node_kind_part(&mut self, path: &CorePath, kind: NodeKind, part: &str) {
        let node = self.nodes.get_mut(path).unwrap();
        node.kind = kind;
        node.part = part.into();
    }
    #[cfg(test)]
    pub(crate) fn remove_node(&mut self, path: &CorePath) {
        self.nodes.remove(path);
    }
    #[cfg(test)]
    pub(crate) fn text_slots_mut(&mut self) -> &mut [PreservedTextSlot] {
        &mut self.slots
    }
    /// Builds the text-tail gates the preserving text editors' cache
    /// question needs ([`crate::cache_flow::ParagraphFlow::prove_text_tail`]):
    /// reads `xml`, this section's original text, once more, and places the
    /// field ranges of `inventory` (built for section `section_index` of the
    /// decoded document) on its source paragraphs through the recorded run
    /// origins. Only the preserving patch calls this, so reads never pay for
    /// it. An unreadable `xml` leaves the flow unproven.
    pub(crate) fn prove_cache_text_tail(
        &mut self,
        xml: &str,
        inventory: &FieldInventory<'_>,
        section_index: usize,
    ) {
        let Ok((_, source)) = XmlSource::read(xml) else { return };
        let Self { nodes, cache_flow, .. } = self;
        cache_flow.prove_text_tail(&source, xml, inventory, |path| {
            crate::work::tick();
            let node = nodes.get(&CorePath::new(section_index, path))?;
            node.ranges.first().map(|range| range.start)
        });
    }
    /// Locate an original node without reparsing its source.
    pub fn node(&self, path: &CorePath) -> Option<&SourceNode> {
        self.nodes.get(path)
    }
    /// All recorded Core nodes.
    pub fn nodes(&self) -> impl Iterator<Item = &SourceNode> {
        self.nodes.values()
    }
    /// All decoder-recorded text addresses and original payloads, including protected fields.
    /// Presence records provenance; it does not grant editing permission.
    pub fn text_slots(&self) -> &[PreservedTextSlot] {
        &self.slots
    }
}
#[derive(Debug, Clone, Default)]
pub(crate) struct RunOrigin {
    pub(crate) node: usize,
    pub(crate) synthetic_empty: bool,
    pub(crate) texts: Vec<usize>,
    pub(crate) anchors: Vec<RunOrigin>,
    pub(crate) boundaries: Vec<usize>,
}
#[derive(Debug, Default)]
struct ParagraphOrigin {
    node: usize,
    runs: Vec<RunOrigin>,
}
#[derive(Debug)]
pub(crate) struct SourceRecorder {
    pub(crate) losses: Vec<super::preserved_loss::LossEvidence>,
    source: XmlSource,
    section_property_origin: Option<usize>,
    // Only this section's own first-paragraph secPr changes the initial first definition.
    outline_numbering: Option<NumberingIndex>,
    paragraphs: HashMap<usize, ParagraphOrigin>,
}
impl Default for SourceRecorder {
    fn default() -> Self {
        Self {
            losses: Vec::new(),
            source: XmlSource::default(),
            section_property_origin: None,
            outline_numbering: Some(NumberingIndex::new(0)),
            paragraphs: HashMap::new(),
        }
    }
}
impl SourceRecorder {
    /// Tokenize once at the decoder boundary. The private attribute carries
    /// identity through serde; offsets always address the untouched XML.
    pub(crate) fn read(xml: &str) -> HwpxResult<(String, Self)> {
        let (annotated, source) = XmlSource::read(xml)
            .map_err(|detail| HwpxError::XmlParse { file: "section.xml".into(), detail })?;
        let section_property_origin = section_property_origin(xml, &source);
        Ok((annotated, Self { source, section_property_origin, ..Self::default() }))
    }
    pub(crate) fn owns_section_property(&self, origin: usize) -> bool {
        self.section_property_origin == Some(origin)
    }
    pub(crate) fn select_outline_numbering(&mut self, selection: Option<NumberingIndex>) {
        self.outline_numbering = selection;
    }
    pub(crate) fn outline_numbering(&self) -> Option<NumberingIndex> {
        self.outline_numbering
    }
    pub(crate) fn record_loss(
        &mut self,
        warning: usize,
        cause: super::preserved_loss::LossCause,
        part: &str,
        node: usize,
    ) {
        if let Some(element) = self.source.element(node) {
            self.losses.push(super::preserved_loss::LossEvidence {
                warning,
                cause,
                location: super::preserved_loss::LossLocation::Body {
                    part: part.into(),
                    span: element.outer(),
                    digest: *self.source.digest(),
                },
            });
        }
    }
    pub(crate) fn child(&self, node: usize, tag: &str, index: usize) -> usize {
        self.source.child(node, tag, index)
    }
    /// Restore cross-type parameter order from the same decoder element ledger.
    pub(crate) fn order_parameters(
        &self,
        begin: usize,
        parameters: &mut Vec<hwpforge_core::control::FieldParameter>,
    ) {
        use hwpforge_core::control::FieldParameter as P;
        let container = self.child(begin, "parameters", 0);
        let Some(container) = self.source.element(container) else { return };
        let mut integers = std::collections::VecDeque::new();
        let mut strings = std::collections::VecDeque::new();
        let mut booleans = std::collections::VecDeque::new();
        for p in std::mem::take(parameters) {
            match p {
                P::Integer { .. } => integers.push_back(p),
                P::String { .. } => strings.push_back(p),
                P::Boolean { .. } => booleans.push_back(p),
                _ => parameters.push(p),
            }
        }
        for id in container.children() {
            let p = match self.source.element(*id).map(|e| e.name()) {
                Some("integerParam") => integers.pop_front(),
                Some("stringParam") => strings.pop_front(),
                Some("booleanParam") => booleans.pop_front(),
                _ => None,
            };
            if let Some(p) = p {
                parameters.push(p);
            }
        }
    }
    pub(crate) fn record_paragraph(
        &mut self,
        source: usize,
        paragraph: &Paragraph,
        runs: Vec<RunOrigin>,
    ) {
        // Vec moves preserve allocation identity. This key is consumed before
        // decoded Core leaves the decoder; no pointer escapes in public metadata.
        self.paragraphs
            .insert(paragraph.runs.as_ptr() as usize, ParagraphOrigin { node: source, runs });
    }
    pub(crate) fn finish(&self, section: &Section, section_index: usize, part: &str) -> SourceMap {
        let mut result = SourceMap {
            source_digest: *self.source.digest(),
            cache_flow: crate::cache_flow::ParagraphFlow::from_source(&self.source),
            ..SourceMap::default()
        };
        FieldInventory::visit_flows(std::slice::from_ref(section), |_, paragraphs, prefix| {
            for (pi, paragraph) in paragraphs.iter().enumerate() {
                let path = format!("{prefix}[{pi}]");
                let Some(origin) = self.paragraphs.get(&(paragraph.runs.as_ptr() as usize)) else {
                    self.node(&mut result, section_index, &path, NodeKind::Paragraph, "", &[]);
                    for (ri, run) in paragraph.runs.iter().enumerate() {
                        self.record_run(
                            &mut result,
                            section_index,
                            &format!("{path}.runs[{ri}]"),
                            &run.content,
                            &RunOrigin::default(),
                            "",
                        );
                    }
                    continue;
                };
                if prefix == "paragraphs" {
                    if let Some(element) = self.source.element(origin.node) {
                        let children: Vec<_> = element
                            .children()
                            .iter()
                            .filter_map(|id| self.source.element(*id))
                            .collect();
                        let has_properties = children.iter().any(|e| {
                            e.name() == "run"
                                && e.children().iter().any(|id| {
                                    self.source.element(*id).is_some_and(|e| e.name() == "secPr")
                                })
                        });
                        result.paragraphs.push(ParagraphSource {
                            outer: element.outer(),
                            id_value: element.id_value(),
                            prefix: element
                                .qualified_name()
                                .split_once(':')
                                .map_or("", |(prefix, _)| prefix)
                                .into(),
                            has_properties,
                        });
                    }
                }
                self.node(
                    &mut result,
                    section_index,
                    &path,
                    NodeKind::Paragraph,
                    part,
                    &[origin.node],
                );
                if let Some(container) = prefix.strip_suffix(".paragraphs") {
                    let kind = if container.ends_with(".caption") {
                        Some(NodeKind::Caption)
                    } else if container.ends_with(".textbox") {
                        Some(NodeKind::TextBox)
                    } else if container.ends_with(".footnote") || container.ends_with(".endnote") {
                        Some(NodeKind::Note)
                    } else if container.starts_with("header") || container.starts_with("footer") {
                        Some(NodeKind::HeaderFooter)
                    } else {
                        None
                    };
                    if let Some(kind) = kind {
                        let mut id = self.source.element(origin.node).map_or(0, |e| e.parent());
                        if self.source.element(id).is_some_and(|e| e.name() == "subList") {
                            id = self.source.element(id).unwrap().parent();
                        }
                        if kind == NodeKind::TextBox
                            && self.source.element(id).is_some_and(|e| e.name() == "drawText")
                        {
                            id = self.source.element(id).unwrap().parent();
                        }
                        self.node(&mut result, section_index, container, kind, part, &[id]);
                    }
                }
                for (ri, (run, source)) in paragraph.runs.iter().zip(&origin.runs).enumerate() {
                    let path = format!("{path}.runs[{ri}]");
                    if source.synthetic_empty && self.source.element(origin.node).is_some() {
                        result.synthetic_empty_texts.insert(format!("{path}.text"));
                    }
                    self.record_run(&mut result, section_index, &path, &run.content, source, part);
                }
            }
        });
        // An ancestor may own a whole folded field; its child cannot copy
        // that run independently when it also contains the ancestor's markers.
        let mut owners: HashMap<usize, Vec<&str>> = HashMap::new();
        let mut incomplete = std::collections::HashSet::new();
        for node in
            result.nodes.values().filter(|n| matches!(n.kind, NodeKind::Run | NodeKind::MemoAnchor))
        {
            for id in &node.envelopes {
                let previous = owners.entry(*id).or_default();
                for owner in previous.iter() {
                    let path = node.path.relative();
                    if path.strip_prefix(owner).is_some_and(|r| r.starts_with('.')) {
                        incomplete.insert(path.to_owned());
                    } else if owner.strip_prefix(path).is_some_and(|r| r.starts_with('.')) {
                        incomplete.insert((*owner).to_owned());
                    } else {
                        incomplete.insert(path.to_owned());
                        incomplete.insert((*owner).to_owned());
                    }
                }
                previous.push(node.path.relative());
            }
        }
        for node in result.nodes.values_mut() {
            let mut path = node.path.relative();
            let shared = loop {
                if incomplete.contains(path) {
                    break true;
                }
                let Some((parent, _)) = path.rsplit_once('.') else {
                    break false;
                };
                path = parent;
            };
            if shared {
                if let SourceCoverage::Complete(ranges) = &node.copy {
                    node.copy = SourceCoverage::Incomplete(ranges.clone());
                }
            }
        }
        result
    }
    fn node(
        &self,
        map: &mut SourceMap,
        section: usize,
        path: &str,
        kind: NodeKind,
        part: &str,
        ids: &[usize],
    ) {
        let ranges: Vec<_> = ids
            .iter()
            .filter(|id| **id != 0)
            .filter_map(|id| self.source.element(*id))
            .map(|e| e.outer())
            .collect();
        let mut envelopes = Vec::new();
        if matches!(kind, NodeKind::Run | NodeKind::Control | NodeKind::MemoAnchor) {
            for id in ids {
                let mut id = *id;
                while let Some(element) = self.source.element(id) {
                    if element.name() == "run" {
                        envelopes.push(id);
                        break;
                    }
                    id = element.parent();
                }
            }
            envelopes.sort_unstable();
            envelopes.dedup();
        }
        let mut normalized = if envelopes.is_empty() {
            ranges.clone()
        } else {
            envelopes.iter().filter_map(|id| self.source.element(*id)).map(|e| e.outer()).collect()
        };
        normalized.sort_by_key(|r| (r.start, r.end));
        let mut copy: Vec<Range<usize>> = Vec::new();
        for range in normalized {
            if let Some(last) = copy.last_mut().filter(|last| range.start <= last.end) {
                last.end = last.end.max(range.end);
            } else {
                copy.push(range);
            }
        }
        let copy = if copy.is_empty() {
            SourceCoverage::Unrecorded
        } else if ids.contains(&0) {
            SourceCoverage::Incomplete(copy)
        } else {
            SourceCoverage::Complete(copy)
        };
        let path = CorePath::new(section, path);
        map.nodes.insert(
            path.clone(),
            SourceNode { path, kind, part: part.into(), ranges, copy, envelopes },
        );
    }
    fn record_run(
        &self,
        map: &mut SourceMap,
        section: usize,
        path: &str,
        content: &RunContent,
        source: &RunOrigin,
        part: &str,
    ) {
        fn contributions(source: &RunOrigin, ids: &mut Vec<usize>) {
            ids.push(source.node);
            ids.extend(&source.boundaries);
            ids.extend(&source.texts);
            for anchor in &source.anchors {
                contributions(anchor, ids);
            }
        }
        let mut contributing = Vec::new();
        contributions(source, &mut contributing);
        contributing.sort_unstable();
        contributing.dedup();
        self.node(map, section, path, NodeKind::Run, part, &contributing);
        let (suffix, text) = match content {
            RunContent::Text(t) => (".text", Some(t.clone())),
            RunContent::InlineText(t) => (".text", Some(t.plain_text())),
            RunContent::Control(c) => {
                self.node(
                    map,
                    section,
                    &format!("{path}.control"),
                    NodeKind::Control,
                    part,
                    &contributing,
                );
                match c.as_ref() {
                    Control::Field { display_text, .. } => {
                        (".control.field", Some(display_text.clone()))
                    }
                    Control::FieldBoundary { .. } => {
                        if let Some(origin) = self.source.unclosed_origin(
                            source.node,
                            CorePath::new(section, path),
                            part,
                        ) {
                            map.unclosed.push(origin);
                        }
                        self.node(
                            map,
                            section,
                            &format!("{path}.control.boundary"),
                            NodeKind::FieldBoundary,
                            part,
                            &[source.node],
                        );
                        ("", None)
                    }
                    Control::Memo { anchor_runs, .. } => {
                        self.node(
                            map,
                            section,
                            &format!("{path}.control.memo"),
                            NodeKind::Control,
                            part,
                            &contributing,
                        );
                        for (i, (anchor, origin)) in
                            anchor_runs.iter().zip(&source.anchors).enumerate()
                        {
                            let anchor_path = format!("{path}.control.memo.anchor[0].runs[{i}]");
                            self.record_run(
                                map,
                                section,
                                &anchor_path,
                                &anchor.content,
                                origin,
                                part,
                            );
                            self.node(
                                map,
                                section,
                                &anchor_path,
                                NodeKind::MemoAnchor,
                                part,
                                &origin.texts,
                            );
                        }
                        ("", None)
                    }
                    Control::Hyperlink { text, .. } => (".control.display", Some(text.clone())),
                    other => (
                        ".control.display",
                        hwpforge_core::field_view::scalar_text(other).map(str::to_owned),
                    ),
                }
            }
            RunContent::Table(t) => {
                let table_path = format!("{path}.table");
                self.node(map, section, &table_path, NodeKind::Table, part, &[source.node]);
                for (r, row) in t.rows.iter().enumerate() {
                    let row_id = self.child(source.node, "tr", r);
                    let row_path = format!("{table_path}.rows[{r}]");
                    self.node(map, section, &row_path, NodeKind::Row, part, &[row_id]);
                    for c in 0..row.cells.len() {
                        self.node(
                            map,
                            section,
                            &format!("{row_path}.cells[{c}]"),
                            NodeKind::Cell,
                            part,
                            &[self.child(row_id, "tc", c)],
                        );
                    }
                }
                ("", None)
            }
            _ => ("", None),
        };
        let Some(text) = text else {
            return;
        };
        let path = format!("{path}{suffix}");
        let text_sources =
            if source.texts.is_empty() { vec![source.node] } else { source.texts.clone() };
        self.node(map, section, &path, NodeKind::Text, part, &text_sources);
        if suffix == ".control.display" {
            return;
        }
        let locator = if source.texts.len() == 1 {
            let Some(e) = self.source.element(source.texts[0]).filter(|_| source.texts[0] != 0)
            else {
                return;
            };
            TextLocator::TextElement {
                element_start: e.outer().start,
                element_end: e.outer().end,
                content_start: e.inner().as_ref().map(|r| r.start),
                content_end: e.inner().as_ref().map(|r| r.end),
            }
        } else if text.is_empty() && source.texts.is_empty() {
            let Some(e) = self.source.element(source.node).filter(|e| e.name() == "run") else {
                return;
            };
            TextLocator::EmptyRun { run_start: e.outer().start, run_end: e.outer().end }
        } else {
            return;
        };
        let has_inline_markup = source
            .texts
            .iter()
            .any(|id| self.source.element(*id).is_some_and(|e| !e.children().is_empty()));
        let id = if source.texts.len() == 1 { source.texts[0] } else { source.node };
        if let Some(element) = self.source.element(id) {
            map.text_elements.insert(element.outer().start, element.clone());
        }
        map.slots.push(PreservedTextSlot { path, original_text: text, has_inline_markup, locator });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 이것을 실패시키는 것: 일부 기여분의 원본 ID가 없는데 Complete로 보고하기.
    #[test]
    fn missing_contribution_is_incomplete() {
        let (_, recorder) = SourceRecorder::read("<run><t>x</t></run>").unwrap();
        let mut map = SourceMap::default();
        recorder.node(&mut map, 0, "paragraphs[0].runs[0]", NodeKind::Run, "section.xml", &[1, 0]);
        assert!(matches!(
            map.nodes.values().next().unwrap().copy_source(),
            SourceCoverage::Incomplete(_)
        ));
    }
}

/// Read an original opening tag using its ledger range and inherited namespace scope.
pub(crate) fn original_opening(
    xml: &str,
    element: &hwpforge_core::source_xml::XmlElement,
    scope: &crate::line_keep::NamespaceBindings,
) -> Option<(crate::line_keep::Tag, crate::line_keep::NamespaceBindings)> {
    let outer = element.outer();
    let end = element.inner().map_or(outer.end, |inner| inner.start);
    let (tag, scope) =
        crate::line_keep::Tag::opening_with_bindings(xml.get(outer.start..end)?, scope)?;
    let (prefix, _) =
        element.qualified_name().split_once(':').unwrap_or(("", element.qualified_name()));
    // Tag::start already compares the bound URI with line_keep::namespace().
    // Its local name also admits an unqualified, empty namespace; exclude that
    // exception here rather than maintain another namespace URI table.
    if !matches!(element.name(), "sec" | "p" | "run" | "secPr")
        || tag.name != element.name()
        || scope.get(prefix).is_none_or(|uri| uri.is_empty())
    {
        return None;
    }
    Some((tag, scope))
}

/// A single body secPr with the direct, bound sec/p/run/secPr ancestry.
fn section_property_origin(xml: &str, source: &XmlSource) -> Option<usize> {
    let mut property = None;
    let mut root = None;
    for (id, element) in source.elements().iter().enumerate().skip(1) {
        if element.name() == "secPr" && property.replace(id).is_some() {
            return None;
        }
        if element.parent() == 0 && root.replace(id).is_some() {
            return None;
        }
    }
    let id = property?;
    let property = source.element(id)?;
    // The first definition needs no ownership or namespace evidence reads.
    let start = crate::cache_flow::source_start(xml, property)?;
    let selection = start
        .attributes()
        .filter_map(Result::ok)
        .find(|a| a.key.as_ref() == "outlineShapeIDRef")?
        .normalized_value(quick_xml::XmlVersion::Explicit1_0)
        .ok()?
        .parse::<u32>()
        .ok()?;
    if selection == 1 {
        return None;
    }
    let run = source.element(property.parent())?;
    let paragraph = source.element(run.parent())?;
    let section = source.element(paragraph.parent())?;
    if [section.name(), paragraph.name(), run.name(), property.name()]
        != ["sec", "p", "run", "secPr"]
    {
        return None;
    }
    if root != Some(paragraph.parent()) {
        return None;
    }
    if section
        .children()
        .iter()
        .copied()
        .find(|&child| source.element(child).is_some_and(|element| element.name() == "p"))
        != Some(run.parent())
    {
        return None;
    }
    let mut scope = crate::line_keep::NamespaceBindings::new();
    for element in [section, paragraph, run, property] {
        (_, scope) = original_opening(xml, element, &scope)?;
    }
    Some(id)
}

#[cfg(test)]
mod outline_tests {
    use super::*;
    fn section() -> String {
        "<s:sec xmlns:s='http://www.hancom.co.kr/hwpml/2011/section' xmlns:p='http://www.hancom.co.kr/hwpml/2011/paragraph'><p:p><p:run><p:secPr outlineShapeIDRef='2'><p:grid/></p:secPr></p:run></p:p></s:sec>".into()
    }
    // 이것을 실패시키는 것: 원본 대신 annotation 좌표 사용, local name만 검사, 중복/직접 소유 검사 제거, 기본 선택의 namespace 증거 파싱.
    // 공통 section URI의 변경이 원본 namespace 결합 검사를 우회하지 못하는지 검증한다.
    #[test]
    fn outline_origin_namespace_and_owner() {
        for xml in [
            section(),
            format!("\u{feff}{}", section()),
            section()
                .replace("<p:grid/></p:secPr>", "/>")
                .replace("outlineShapeIDRef='2'>/>", "outlineShapeIDRef='2'/>"),
        ] {
            let (_, recorder) = SourceRecorder::read(&xml).unwrap();
            assert!(recorder.section_property_origin.is_some(), "{xml}");
            let id = recorder.section_property_origin.unwrap();
            let span = recorder.source.element(id).unwrap().outer();
            assert_eq!(span.start, xml.find("<p:secPr ").unwrap());
        }
        for selection in ["0", "1", "invalid", "4294967296"] {
            crate::line_keep::START_TAG_READS.set(0);
            let (_, recorder) = SourceRecorder::read(
                &section()
                    .replace("outlineShapeIDRef='2'", &format!("outlineShapeIDRef='{selection}'")),
            )
            .unwrap();
            assert_eq!(recorder.section_property_origin.is_some(), selection == "0");
            if selection != "0" {
                assert_eq!(crate::line_keep::START_TAG_READS.get(), 0);
            }
        }
        let base = section();
        let mut invalid = vec![
            base.replace("<p:secPr ", "<p:secPr xmlns:p='foreign' "),
            base.replace("<p:p>", "<p:p xmlns:p='foreign'>"),
            base.replace("<p:run>", "<p:run xmlns:p='foreign'>"),
            base.replace("2011/section", "2011/foreign"),
            base.replace(" xmlns:p='http://www.hancom.co.kr/hwpml/2011/paragraph'", ""),
            base.replace("<p:run>", "<p:subList><p:run>")
                .replace("</p:run>", "</p:run></p:subList>"),
            base.replace("<p:p>", "<p:tbl><p:p>").replace("</p:p>", "</p:p></p:tbl>"),
            base.replace("<p:p>", "<p:header><p:p>").replace("</p:p>", "</p:p></p:header>"),
            base.replace("</p:run>", "<p:secPr outlineShapeIDRef='2'/></p:run>"),
            format!("<wrapper>{base}</wrapper>"),
            format!("{base}<other/>"),
            format!("<other/>{base}"),
            base.replace("<p:p><p:run>", "<p:run><p:p>")
                .replace("</p:run></p:p>", "</p:p></p:run>"),
            "<s:sec xmlns:s='http://www.hancom.co.kr/hwpml/2011/section'/>".into(),
        ];
        invalid.push(
            base.replace("<p:p><p:run>", "<p:p><p:run><p:t>plain</p:t></p:run></p:p><p:p><p:run>"),
        );
        invalid.push(base.replace("<p:secPr ", "<q:secPr ").replace("</p:secPr>", "</q:secPr>"));
        for xml in invalid {
            let (_, recorder) = SourceRecorder::read(&xml).unwrap();
            assert!(recorder.section_property_origin.is_none(), "{xml}");
        }
        assert!(SourceRecorder::read(&base.replace("<p:secPr ", "<p:secPr _hwpforge_origin='4' "))
            .is_err());
    }
    // 이것을 실패시키는 것: annotation 동등성 검사 제거, recorder 없는 경로에서 근거 생성, 허용 밖 시작 태그 승인.
    #[test]
    fn outline_annotation_and_recorder_are_required() {
        let refs: crate::header_references::HeaderReferences = {
            let mut store = crate::HwpxStyleStore::new();
            store.push_numbering(hwpforge_core::NumberingDef::default_outline());
            store.push_numbering(hwpforge_core::NumberingDef::default_outline());
            crate::header_references::HeaderReferences::build(&store).unwrap()
        };
        let xml = section();
        let (annotated, recorder) = SourceRecorder::read(&xml).unwrap();
        let origin = recorder.section_property_origin.unwrap();
        for replacement in [
            String::new(),
            " _hwpforge_origin='0'".into(),
            " _hwpforge_origin='1'".into(),
            " _hwpforge_origin='bad'".into(),
        ] {
            let (_, mut recorder) = SourceRecorder::read(&xml).unwrap();
            let view = annotated.replace(&format!(" _hwpforge_origin=\"{origin}\""), &replacement);
            assert_eq!(
                refs.validate_auxiliary_with_losses(
                    &view,
                    "Contents/section1.xml",
                    Some(&mut recorder)
                )
                .unwrap()
                .len(),
                1
            );
            assert!(recorder.losses.is_empty());
            assert_eq!(recorder.outline_numbering(), Some(NumberingIndex::new(0)));
        }
        let (_, mut recorder) = SourceRecorder::read(&xml).unwrap();
        let warnings = refs
            .validate_auxiliary_with_losses(
                &annotated,
                "Contents/section1.xml",
                Some(&mut recorder),
            )
            .unwrap();
        assert!(recorder.losses.is_empty());
        assert_eq!(recorder.outline_numbering(), Some(NumberingIndex::new(1)));
        assert_eq!(refs.validate_auxiliary_xml(&xml, "Contents/section1.xml").unwrap().len(), 1);
        assert!(warnings.is_empty());
        let absent = SourceRecorder::read("<sec/>").unwrap().1;
        assert!(absent.section_property_origin.is_none());
        assert!(!absent.owns_section_property(1));
        assert_eq!(absent.outline_numbering(), Some(NumberingIndex::new(0)));
        assert_eq!(SourceRecorder::default().outline_numbering(), Some(NumberingIndex::new(0)));
        assert!(absent.losses.is_empty());
        // 이것을 실패시키는 것: Tag의 무접두사/빈 namespace 예외를 원본 증명에도 허용.
        for xml in ["<sec/>", "<sec xmlns=''/>", "<p/>", "<run/>", "<secPr/>"] {
            let source = XmlSource::read(xml).unwrap().1;
            assert!(
                original_opening(xml, source.element(1).unwrap(), &Default::default()).is_none()
            );
        }
        let unknown = "<unknown xmlns='http://www.hancom.co.kr/hwpml/2011/paragraph'/>";
        let source = XmlSource::read(unknown).unwrap().1;
        assert!(
            original_opening(unknown, source.element(1).unwrap(), &Default::default()).is_none()
        );
    }
}
