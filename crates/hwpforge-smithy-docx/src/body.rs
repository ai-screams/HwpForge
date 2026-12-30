//! One event pass for safety and selected body text; no XML tree is retained.
use crate::format::{attr, Definitions, Delta, PropertyState, Resolver, StyleKey};
use crate::{
    error::{quote, Result},
    package::{DocxPackage, RelationshipKind, SelectionFailure, Target},
    warning::{record, Kind},
    xml::{self, Element, NamespaceId, TextBudget, XmlEvent, MC_NS, M_NS, R_NS, W_NS},
    DocxDecoded, DocxError, DocxWarning,
};
use hwpforge_core::{
    document::Document,
    paragraph::Paragraph,
    run::{Run, RunContent},
    section::Section,
};
use hwpforge_foundation::ParaShapeIndex;
mod fields;
mod header_footer;
mod images;
mod layout;
mod links;
mod properties;
mod table;
use layout::{Break, DecodedSection, Layout, Origin, Relations};
use std::{
    collections::{HashMap, HashSet},
    fmt,
    rc::Rc,
};
pub(crate) use table::PendingHeight;

const DEFAULT_TAB_LIMITATION: &str = concat!(
    "Default tab stop applies only to list markers; ",
    "ordinary body tab positions are not applied",
);

const INVALID_PAGE_START_SPACING: &str =
    "Invalid suppressSpBfAfterPgBrk boolean; forced page-start spacing retained";

const MAX_PARAGRAPHS: usize = 1_000_000;
const MAX_RUNS: usize = 4_000_000;

// Markers and editor bookkeeping that do not affect displayed content.
fn is_neutral_word_markup(element: &Element, attribute: Option<&str>) -> bool {
    element.namespace_id == W_NS.0
        && matches!(
            (element.name.as_str(), attribute),
            (
                "lastRenderedPageBreak"
                    | "proofErr"
                    | "bookmarkStart"
                    | "bookmarkEnd"
                    | "permStart"
                    | "permEnd",
                None
            ) | ("hyperlink", Some("history"))
        )
}

// Word names the bookmarks it creates itself (`_GoBack`, `_Toc…`, `_Ref…`) with a
// leading underscore and hides them, so only other names are a user's own marks.
fn is_user_bookmark(element: &Element) -> bool {
    element.name == "bookmarkStart"
        && attribute(element, W_NS.0, "name")
            .is_some_and(|name| !name.is_empty() && !name.starts_with('_'))
}

fn empty_text_runs(runs: &[Run]) -> bool {
    runs.iter().all(|run| matches!(&run.content, RunContent::Text(text) if text.is_empty()))
}

fn admit_count(
    part: &str,
    location: &(impl fmt::Display + ?Sized),
    resource: &'static str,
    current: usize,
    limit: usize,
) -> Result<usize> {
    let observed = current.saturating_add(1);
    if observed > limit {
        return Err(DocxError::Limit {
            part: quote(part),
            element: quote(location),
            resource,
            observed,
            limit,
        });
    }
    Ok(observed)
}

fn root_for(kind: &RelationshipKind) -> Option<&'static str> {
    use RelationshipKind::*;
    match kind {
        OfficeDocument => Some("document"),
        Styles => Some("styles"),
        Numbering => Some("numbering"),
        Settings => Some("settings"),
        Header => Some("hdr"),
        Footer => Some("ftr"),
        Footnotes => Some("footnotes"),
        Endnotes => Some("endnotes"),
        Comments => Some("comments"),
        Theme => Some("theme"),
        CoreProperties | Image | Other(_) => None,
    }
}

pub(crate) fn decode(bytes: &[u8]) -> Result<DocxDecoded> {
    decode_package(DocxPackage::open(bytes)?)
}
fn decode_package(mut package: DocxPackage<'_>) -> Result<DocxDecoded> {
    let mut warnings = Vec::new();
    let mut seen = HashSet::from([package.main.id]);
    let main = package.main.name.clone();
    let mut definitions = Definitions::default();
    let mut relations = Relations::default();
    let mut valid_roots = HashMap::new();
    let mut ancillary = HashMap::new();
    let mut even_headers = false;
    let mut default_tab_stop = None;
    let mut balance_space_width = false;
    let mut compatibility = Compatibility::default();
    // Moving the relationships avoids cloning all input strings or borrowing the
    // package through a read. Shared ZIP targets are scanned only once.
    let mut image_relations = HashMap::new();
    let mut hyperlink_relations = HashMap::new();
    let mut relationships = std::mem::take(&mut package.relationships);
    relationships.sort_by_key(|r| match r.kind {
        RelationshipKind::Theme => 0,
        RelationshipKind::Styles => 1,
        RelationshipKind::Numbering => 2,
        _ => 3,
    });
    for relation in relationships {
        if relation.kind == RelationshipKind::Image {
            image_relations.insert(relation.id.clone(), relation);
            continue;
        }
        if relation.kind.is_hyperlink() {
            hyperlink_relations.insert(relation.id, relation.target);
            continue;
        }
        let part = match &relation.target {
            Target::Internal(part) => part.name.as_ref(),
            Target::External(_) => main.as_ref(),
        };
        let Some(root) = root_for(&relation.kind) else {
            record(&mut warnings, Kind::OptionalPartOmitted, "uninterpreted_part", "omit", || {
                (
                    Some(part),
                    Some(format!("relationship:{}", quote(&relation.id))),
                    "Relationship content is not interpreted",
                )
            })?;
            continue;
        };
        // Only absent parts are omitted. Selected WordprocessingML
        // must remain readable for change detection, including ancillary content.
        match package.relationship_index(&relation) {
            Ok(Some(_)) => {
                let Target::Internal(internal) = &relation.target else { unreachable!() };
                if !seen.insert(internal.id) {
                    if valid_roots.get(&internal.id) == Some(&root) {
                        relations.admit(&relation, &main)?;
                    }
                    continue;
                }
            }
            Ok(None) if relation.kind == RelationshipKind::Theme => {
                record(
                    &mut warnings,
                    Kind::OptionalPartOmitted,
                    "uninterpreted_part",
                    "omit",
                    || (Some(part), Some("theme"), "External theme is not fetched"),
                )?;
                continue;
            }
            Ok(None) => {
                return Err(DocxError::invalid(
                    part,
                    format!("relationship:{}", quote(&relation.id)),
                    "external WordprocessingML part cannot be checked for tracked changes",
                ));
            }
            Err(SelectionFailure::Missing) => {
                let Target::Internal(internal) = &relation.target else { unreachable!() };
                record(&mut warnings, Kind::OptionalPartOmitted, "optional_part", "omit", || {
                    (
                        Some(part),
                        Some(format!("relationship:{}", quote(&relation.id))),
                        SelectionFailure::Missing.error(internal),
                    )
                })?;
                continue;
            }
            Err(error) => {
                let Target::Internal(internal) = &relation.target else { unreachable!() };
                return Err(error.error(internal));
            }
        }
        let bytes = package.read_relationship(&relation)?;
        let root_matches = if matches!(
            relation.kind,
            RelationshipKind::Theme | RelationshipKind::Styles | RelationshipKind::Numbering
        ) {
            definitions.read(&bytes, part, root, &mut package.text_budget, &mut warnings)?
        } else {
            let scanned = scan(&bytes, part, root, false, &mut package.text_budget, &mut warnings)?;
            if relation.kind == RelationshipKind::Settings {
                default_tab_stop = scanned.2;
                balance_space_width = scanned.3;
                compatibility = scanned.4;
                even_headers = scanned.5;
            }
            if matches!(relation.kind, RelationshipKind::Header | RelationshipKind::Footer)
                && scanned.1
            {
                let Target::Internal(internal) = &relation.target else { unreachable!() };
                ancillary.insert(
                    internal.id,
                    header_footer::PartContent { bytes: bytes.clone(), content: scanned.6 },
                );
            }
            scanned.1
        };
        if !root_matches {
            record(&mut warnings, Kind::OptionalPartOmitted, "optional_part", "omit", || {
                (
                    Some(part),
                    Some("#root"),
                    "WordprocessingML root does not match relationship kind",
                )
            })?;
        } else {
            if let Target::Internal(internal) = &relation.target {
                valid_roots.insert(internal.id, root);
            }
            relations.admit(&relation, &main)?;
            let loss = match relation.kind {
                RelationshipKind::Footnotes | RelationshipKind::Endnotes => {
                    Some((Kind::ContentOmitted, "notes", "omit"))
                }
                RelationshipKind::Comments => Some((Kind::ContentOmitted, "comments", "omit")),
                _ => None,
            };
            if let Some((kind, loss, action)) = loss {
                record(&mut warnings, kind, loss, action, || {
                    (
                        Some(part),
                        Some("#root"),
                        "Part was checked for safety; its content is not applied",
                    )
                })?;
            }
        }
    }
    let mut resolver = Resolver::new(definitions, balance_space_width, &mut warnings)?;
    resolver.default_tab_stop = default_tab_stop.unwrap_or(3600);
    let bytes = package.read_main()?;
    let mut images = images::Images::default();
    let mut budget = std::mem::take(&mut package.text_budget);
    let mut image_loader =
        |drawing: &images::Drawing, source: &str, warnings: &mut Vec<DocxWarning>| {
            images.load(drawing, source, &image_relations, &mut package, warnings)
        };
    let mut sections = scan_with_links(
        (&bytes, hyperlink_relations),
        &main,
        "document",
        true,
        &mut budget,
        &mut warnings,
        Some((
            &mut resolver,
            Resources {
                relations: &relations,
                image_loader: Some(&mut image_loader),
                drawing: None,
                page_fields: false,
            },
            compatibility.mode,
        )),
    )?
    .0;
    package.text_budget = budget;
    let mut selected = header_footer::select(
        &sections,
        &relations,
        &ancillary,
        even_headers,
        &main,
        &mut warnings,
    )?;
    header_footer::parse(&mut selected, &ancillary, &relations, &mut resolver, &mut warnings)?;
    let mut all_sections: Vec<_> = sections
        .iter_mut()
        .map(|s| &mut s.core)
        .chain(selected.iter_mut().map(|s| &mut s.section))
        .collect();
    resolver.finalize_numbering(&mut all_sections, &main, &mut warnings)?;
    header_footer::attach(&mut sections, &selected, &relations, &main)?;
    crate::format::finish_table_width_warnings(&mut warnings);
    let has_table = sections.iter().any(|s| {
        s.core
            .paragraphs
            .iter()
            .any(|p| p.runs.iter().any(|r| matches!(r.content, RunContent::Table(_))))
    });
    compatibility.diagnose(has_table, &main, &mut warnings)?;
    let registry = resolver.registry;
    let metadata = properties::read(&mut package, &mut warnings)?;
    let mut document = Document::new();
    document.set_metadata(metadata);
    document.set_layout_profile(hwpforge_core::LayoutProfile::WordCompatible);
    for section in sections {
        debug_assert_eq!(section.origins.len(), section.core.paragraphs.len());
        debug_assert!(section.content_width.as_i32() > 0 && section.content_height.as_i32() > 0);
        document.add_section(section.core);
    }
    Ok(DocxDecoded { document, registry, image_store: images.store, warnings })
}

pub(crate) fn tracked(name: &str) -> bool {
    matches!(
        name,
        "ins"
            | "del"
            | "moveFrom"
            | "moveTo"
            | "moveFromRangeStart"
            | "moveFromRangeEnd"
            | "moveToRangeStart"
            | "moveToRangeEnd"
            | "pPrChange"
            | "rPrChange"
            | "sectPrChange"
            | "tblPrChange"
            | "tblPrExChange"
            | "tblGridChange"
            | "trPrChange"
            | "tcPrChange"
            | "cellIns"
            | "cellDel"
            | "cellMerge"
            | "numberingChange"
            | "customXmlInsRangeStart"
            | "customXmlInsRangeEnd"
            | "customXmlDelRangeStart"
            | "customXmlDelRangeEnd"
            | "customXmlMoveFromRangeStart"
            | "customXmlMoveFromRangeEnd"
            | "customXmlMoveToRangeStart"
            | "customXmlMoveToRangeEnd"
    )
}

fn attribute<'a>(element: &'a Element, ns: NamespaceId, name: &str) -> Option<&'a str> {
    element
        .attributes
        .iter()
        .find(|(id, key, _)| *id == ns && key == name)
        .map(|(_, _, value)| value.as_str())
}

fn object_loss(element: &Element) -> Option<&'static str> {
    if element.namespace_id == M_NS.0 {
        return Some("math");
    }
    if element.namespace_id != W_NS.0 {
        return None;
    }
    Some(match element.name.as_str() {
        "drawing" | "pict" => "image_shape",
        "object" | "altChunk" => "embedded_object",
        "footnoteReference" | "endnoteReference" => "notes",
        "commentReference" | "commentRangeStart" | "commentRangeEnd" => "comments",
        "sym" => "symbol_character",
        _ => return None,
    })
}

#[derive(Default)]
struct Compatibility {
    mode: Option<i32>,
    declarations: usize,
}
impl Compatibility {
    fn read(&mut self, element: &Element) {
        self.declarations += 1;
        if attr(element, "uri") != Some("http://schemas.microsoft.com/office/word") {
            return;
        }
        if let Some(value) = attr(element, "val").and_then(|v| v.parse().ok()) {
            self.mode = Some(value);
        }
    }
    fn diagnose(&self, has_table: bool, part: &str, warnings: &mut Vec<DocxWarning>) -> Result<()> {
        let supported = matches!(self.mode, Some(14 | 15));
        let diagnostic =
            if self.declarations == 0 { has_table } else { self.declarations > 1 || !supported };
        if diagnostic {
            record(
                warnings,
                Kind::ValueApproximated,
                "table_compatibility_mode",
                if supported { "use_last_valid" } else { "retain_placement" },
                || {
                    (
                        Some(part),
                        Some("compatibilityMode"),
                        "Missing, unsupported, invalid or duplicate table compatibility mode",
                    )
                },
            )?;
        }
        Ok(())
    }
}

#[derive(Default)]
enum Node {
    #[default]
    Other,
    OmittedObject,
    Drawing,
    Compatibility {
        omitted: bool,
    },
    Body,
    Document(Box<links::State>),
    Table,
    TableRow,
    TableCell,
    TableGrid,
    TableProperties(crate::format::table::TableProperty),
    CellProperties(crate::format::table::TableProperty),
    RowProperties,
    TableLeaf,
    Paragraph,
    Run,
    ParaProperties,
    RunProperties,
    MarkProperties,
    NumberProperties,
    SectionProperties,
    Columns,
    SectionProperty(PropertyState),
    Property(PropertyState),
    Text {
        preserve: bool,
    },
    SimpleField,
    Hyperlink(usize),
    Instruction,
    Sdt,
    Alternate {
        fallback: bool,
    },
}
// Store input-local identity, not a formatted diagnostic. Cloning a location
// shares the name; quoting and formatting happen only when a diagnostic is kept.
#[derive(Clone)]
struct Location {
    name: Rc<str>,
    ordinal: usize,
}
impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.name, self.ordinal)
    }
}
struct Frame {
    safety_simple: bool,
    field_inactive: bool,
    field_alternate: Option<bool>,
    node: Node,
    blocked: bool,
    // Selected content wrappers are transparent only to structural parent lookup.
    passes_content: bool,
    in_body: bool,
    // Properties suppress text but still classify nested list/section/mark formatting.
    properties: bool,
    location: Location,
}
struct TrailingBreak {
    base: Delta,
    first: bool,
    mark: Option<hwpforge_foundation::CharShapeIndex>,
    split_at: (Location, usize, usize),
}

#[derive(PartialEq, Eq)]
enum RunEvidence {
    Format(bool),
    // Retained run/byte coordinates; only the resolver maps these to logical lines.
    Omitted((usize, usize)),
}

struct Resources<'a> {
    relations: &'a Relations,
    image_loader: Option<&'a mut images::Loader<'a>>,
    drawing: Option<images::Drawing>,
    page_fields: bool,
}

struct Body<'a> {
    tables: table::Tables,
    part: &'a str,
    main: bool,
    root: &'a str,
    root_matches: bool,
    default_tab_stop: Option<i32>,
    balance_space_width: bool,
    compatibility: Compatibility,
    even_headers: bool,
    ancillary_content: bool,
    body_seen: bool,
    final_section_seen: bool,
    stack: Vec<Frame>,
    fields: Vec<fields::Field>,
    field_boundaries: Vec<(bool, bool, Location)>,
    paragraphs: Vec<Paragraph>,
    sections: Vec<DecodedSection>,
    origins: Vec<Origin>,
    breaks: Vec<(usize, Break)>,
    // The last fragment and a movable empty tail await their boundary. A later
    // section also holds its first shape until the trailing section type is known.
    pending_shapes: Vec<(usize, Delta, Option<usize>)>,
    trailing_break: Option<TrailingBreak>,
    spacing_neighbor: Option<(Option<StyleKey>, bool)>,
    section_layout_known: bool,
    split_at: Option<(Location, usize, usize)>,
    boundary_input: Option<(hwpforge_foundation::CharShapeIndex, bool)>,
    source_paragraphs: usize,
    paragraph_top_level: bool,
    output_paragraphs: usize,
    layout: Option<(Layout, Location)>,
    paragraph_layout: Option<(Layout, Location)>,
    relations: Option<Resources<'a>>,
    paragraph: Option<Paragraph>,
    run: Option<(String, bool)>,
    run_diagnosed: bool,
    run_split: bool,
    // Source formatting and omitted-content evidence share paragraph lifetime.
    run_evidence: Vec<RunEvidence>,
    resolver: Option<&'a mut Resolver>,
    direct_para: Delta,
    direct_run: Delta,
    mark: Option<Delta>,
    mark_style: Option<StyleKey>,
    paragraph_style: Option<StyleKey>,
    number_location: Option<Location>,
    run_style: Option<StyleKey>,
    runs: usize,
    ordinal: usize,
    warnings: &'a mut Vec<DocxWarning>,
}

type ScanResult = (Vec<DecodedSection>, bool, Option<i32>, bool, Compatibility, bool, bool);

fn scan(
    bytes: &[u8],
    part: &str,
    root: &str,
    main: bool,
    budget: &mut TextBudget,
    warnings: &mut Vec<DocxWarning>,
) -> Result<ScanResult> {
    scan_inner(bytes, part, root, main, budget, warnings, None)
}
#[cfg(test)]
fn scan_formatted(
    bytes: &[u8],
    part: &str,
    budget: &mut TextBudget,
    warnings: &mut Vec<DocxWarning>,
    resolver: &mut Resolver,
    relations: &Relations,
    mode: Option<i32>,
) -> Result<Vec<DecodedSection>> {
    Ok(scan_inner(
        bytes,
        part,
        "document",
        true,
        budget,
        warnings,
        Some((
            resolver,
            Resources { relations, image_loader: None, drawing: None, page_fields: false },
            mode,
        )),
    )?
    .0)
}
fn scan_inner<'a>(
    bytes: &[u8],
    part: &'a str,
    root: &'a str,
    main: bool,
    budget: &mut TextBudget,
    warnings: &'a mut Vec<DocxWarning>,
    resources: Option<(&'a mut Resolver, Resources<'a>, Option<i32>)>,
) -> Result<ScanResult> {
    scan_with_links((bytes, HashMap::new()), part, root, main, budget, warnings, resources)
}
fn scan_with_links<'a>(
    input: (&[u8], HashMap<String, Target>),
    part: &'a str,
    root: &'a str,
    main: bool,
    budget: &mut TextBudget,
    warnings: &'a mut Vec<DocxWarning>,
    resources: Option<(&'a mut Resolver, Resources<'a>, Option<i32>)>,
) -> Result<ScanResult> {
    let (bytes, mut link_targets) = input;
    let (resolver, relations, mode) =
        resources.map_or((None, None, None), |(r, i, m)| (Some(r), Some(i), m));
    let mut body = Body {
        tables: table::Tables::default(),
        part,
        main,
        root,
        root_matches: false,
        default_tab_stop: None,
        balance_space_width: false,
        compatibility: Compatibility { mode, ..Compatibility::default() },
        even_headers: false,
        ancillary_content: false,
        body_seen: false,
        final_section_seen: false,
        stack: Vec::new(),
        fields: Vec::new(),
        field_boundaries: Vec::new(),
        paragraphs: Vec::new(),
        sections: Vec::new(),
        origins: Vec::new(),
        breaks: Vec::new(),
        trailing_break: None,
        pending_shapes: Vec::new(),
        spacing_neighbor: None,
        section_layout_known: false,
        split_at: None,
        boundary_input: None,
        source_paragraphs: 0,
        paragraph_top_level: false,
        output_paragraphs: 0,
        layout: None,
        paragraph_layout: None,
        relations,
        paragraph: None,
        run: None,
        run_diagnosed: false,
        run_split: false,
        run_evidence: Vec::new(),
        resolver,
        direct_para: Delta::default(),
        direct_run: Delta::default(),
        mark: None,
        mark_style: None,
        paragraph_style: None,
        number_location: None,
        run_style: None,
        runs: 0,
        ordinal: 0,
        warnings,
    };
    xml::walk(bytes, part, budget, |event| match event {
        XmlEvent::Start(element) => {
            let root = body.stack.is_empty();
            body.start(element)?;
            if root && main {
                body.stack[0].node =
                    Node::Document(Box::new(links::State::new(std::mem::take(&mut link_targets))));
            }
            Ok(())
        }
        XmlEvent::Text(text) => body.text(text),
        XmlEvent::End => body.end(),
    })?;
    if let Some((_, _, location)) = body.field_boundaries.first() {
        return Err(DocxError::invalid(part, location, "unclosed field begin"));
    }
    if let Some(field) = body.fields.first() {
        return Err(DocxError::invalid(part, &field.location, "unclosed field begin"));
    }
    if main && !body.body_seen {
        return Err(DocxError::invalid(part, "document", "missing body"));
    }
    if body.resolver.is_some() && (!body.paragraphs.is_empty() || !body.final_section_seen) {
        body.close_section(Layout::default(), Location { name: Rc::from("body"), ordinal: 0 })?;
    }
    if let Some(resolver) = &body.resolver {
        crate::format::prepare_table_width_warnings(
            resolver,
            &body.tables.width_diagnostics,
            body.warnings,
        );
    }
    Ok((
        body.sections,
        body.root_matches,
        body.default_tab_stop,
        body.balance_space_width,
        body.compatibility,
        body.even_headers,
        body.ancillary_content,
    ))
}

impl Body<'_> {
    fn warn<R: std::fmt::Display>(
        &mut self,
        kind: Kind,
        location: &(impl fmt::Display + ?Sized),
        reason: impl FnOnce() -> R,
        loss: &'static str,
        action: &'static str,
    ) -> Result<()> {
        record(self.warnings, kind, loss, action, || {
            (Some(self.part), Some(quote(location)), reason())
        })
    }
    fn visible(&self) -> bool {
        self.fields.iter().all(|f| f.result)
    }
    fn omit_line_content(&mut self) {
        self.complex_field_result();
        if !self.visible()
            || self.tables.discard()
            || self.stack.last().is_some_and(|frame| frame.properties)
        {
            return;
        }
        let Some(paragraph) = &self.paragraph else { return };
        let start = self.breaks.last().map_or(0, |b| b.0);
        let position =
            if let Some((text, _)) = self.run.as_ref().filter(|(text, _)| !text.is_empty()) {
                (paragraph.runs.len(), text.len())
            } else if paragraph.runs.len() > start {
                let index = paragraph.runs.len() - 1;
                (index, paragraph.runs[index].content.as_text().map_or(0, str::len))
            } else {
                // The existing fragment fallback or next retained run owns this boundary.
                (paragraph.runs.len(), 0)
            };
        let run_evidence = RunEvidence::Omitted(position);
        if self.run_evidence.last() != Some(&run_evidence) {
            self.run_evidence.push(run_evidence);
        }
    }
    fn start(&mut self, element: Element) -> Result<()> {
        self.ordinal += 1;
        let location = Location { name: Rc::from(element.name.as_str()), ordinal: self.ordinal };
        let w = element.namespace_id == W_NS.0;
        self.ancillary_content |= object_loss(&element).is_some()
            || (w && matches!(element.name.as_str(), "tbl" | "fldSimple" | "fldChar"));
        self.observe_link_content(&element);
        // This check precedes every output-selection decision, even in ancillary parts.
        if w && tracked(&element.name) {
            return Err(DocxError::TrackedChange {
                part: quote(self.part),
                location: quote(&location),
                element: quote(&element.name),
            });
        }
        if self.stack.is_empty() {
            self.root_matches = w && element.name == self.root;
            if (self.main || self.resolver.is_some()) && !self.root_matches {
                return Err(DocxError::invalid(
                    self.part,
                    &location,
                    "expected WordprocessingML document root",
                ));
            }
        }
        // Compatibility selection precedes field validation in every part.
        // Discarded branches cannot consume or extend the selected branch's stack.
        let mut field_inactive = self.stack.last().is_some_and(|f| f.field_inactive);
        if let Some(parent) = self.stack.last_mut() {
            if let Some(fallback) = &mut parent.field_alternate {
                if element.namespace_id == MC_NS.0 && element.name == "Fallback" && !*fallback {
                    *fallback = true;
                } else {
                    field_inactive = true;
                }
            }
        }
        if !field_inactive {
            self.check_field_start(&element, &location)?;
        }
        let mut frame = Frame {
            field_inactive,
            field_alternate: (element.namespace_id == MC_NS.0
                && element.name == "AlternateContent")
                .then_some(false),
            node: Node::Other,
            passes_content: false,
            blocked: self.stack.last().is_some_and(|f| f.blocked),
            in_body: self.stack.last().is_some_and(|f| f.in_body),
            properties: self.stack.last().is_some_and(|f| f.properties),
            location: location.clone(),
            safety_simple: !field_inactive && w && element.name == "fldSimple",
        };
        if let Some(drawing) = self.relations.as_mut().and_then(|r| r.drawing.as_mut()) {
            drawing.start(&element, self.part)?;
            frame.blocked = true;
            self.stack.push(frame);
            return Ok(());
        }
        if self.main
            && frame.blocked
            && self.tables.discard()
            && object_loss(&element).is_some()
            && !self.stack.iter().any(|f| matches!(f.node, Node::OmittedObject))
        {
            self.warn(
                Kind::ContentOmitted,
                &location,
                || "Unsupported object in merge continuation omitted",
                object_loss(&element).unwrap(),
                "omit",
            )?;
            frame.node = Node::OmittedObject;
        }
        if !self.main && self.resolver.is_none() {
            if self.root == "settings" && self.root_matches {
                if self.stack.len() == 1 {
                    if w && element.name == "evenAndOddHeaders" {
                        self.even_headers = crate::format::boolean(
                            &element,
                            "val",
                            Some(true),
                            self.part,
                            &location.to_string(),
                            self.warnings,
                        )?
                        .unwrap_or(false);
                    } else if w && element.name == "defaultTabStop" {
                        if self.default_tab_stop.is_some() {
                            self.warn(
                                Kind::UnsupportedValue,
                                &location,
                                || "Duplicate default tab stop; last declaration applied",
                                "list_marker_default_tab_stop",
                                "use_last",
                            )?;
                        }
                        let value = attr(&element, "val")
                            .and_then(|v| crate::format::default_tab_length(v).ok());
                        if value.is_none() {
                            self.warn(
                                Kind::UnsupportedValue,
                                &location,
                                || "Invalid default tab stop; default interval applied",
                                "list_marker_default_tab_stop",
                                "use_default",
                            )?;
                        }
                        self.default_tab_stop = Some(value.unwrap_or(3600));
                        self.warn(
                            Kind::DocumentSettingsOmitted,
                            &location,
                            || DEFAULT_TAB_LIMITATION,
                            "list_marker_default_tab_settings",
                            "ignore",
                        )?;
                    } else if w && element.name == "compat" {
                        frame.node = Node::Compatibility { omitted: false };
                    } else if w
                        && matches!(
                            element.name.as_str(),
                            "mirrorMargins" | "gutterAtTop" | "rtlGutter"
                        )
                    {
                        layout::warn(
                            self.warnings,
                            self.part,
                            &location,
                            "binding_layout",
                            "omit",
                            "Document-wide mirrored or relocated binding margins are not applied",
                        )?;
                    } else if !(w && element.name == "trackRevisions") {
                        self.warn(
                            Kind::DocumentSettingsOmitted,
                            &location,
                            || "Document setting is not applied",
                            "document_settings",
                            "ignore",
                        )?;
                    }
                } else if let Some(parent) = self.stack.last_mut() {
                    if let Node::Compatibility { omitted } = &mut parent.node {
                        if w && element.name == "compatSetting"
                            && attr(&element, "name") == Some("compatibilityMode")
                        {
                            self.compatibility.read(&element);
                        } else if w && element.name == "balanceSingleByteDoubleByteWidth" {
                            self.balance_space_width = crate::format::boolean(
                                &element,
                                "val",
                                Some(true),
                                self.part,
                                &location.to_string(),
                                self.warnings,
                            )?
                            .unwrap_or(false);
                        } else if w && element.name == "suppressSpBfAfterPgBrk" {
                            match attr(&element, "val") {
                                None | Some("1" | "true" | "on" | "0" | "false" | "off") => {}
                                Some(_) => self.warn(
                                    Kind::UnsupportedValue,
                                    &location,
                                    || INVALID_PAGE_START_SPACING,
                                    "document_settings",
                                    "inherit_or_default",
                                )?,
                            }
                        } else if !*omitted {
                            *omitted = true;
                            let at = parent.location.clone();
                            self.warn(
                                Kind::DocumentSettingsOmitted,
                                &at,
                                || "Unsupported compatibility settings are not applied",
                                "document_settings",
                                "ignore",
                            )?;
                        }
                    }
                }
            }
            self.stack.push(frame);
            return Ok(());
        }
        if !self.main && self.stack.is_empty() {
            frame.node = Node::Body;
            frame.in_body = true;
            self.body_seen = true;
        } else if w && element.name == "body" && self.stack.len() == 1 {
            if self.body_seen {
                return Err(DocxError::invalid(self.part, &location, "multiple body elements"));
            }
            self.body_seen = true;
            frame.node = Node::Body;
            frame.in_body = true;
            self.attributes(&element, &location)?;
        } else if self.stack.is_empty() {
            self.attributes(&element, &location)?;
        } else {
            // A content control only exposes its direct sdtContent child.
            if self.stack.last().is_some_and(|f| matches!(f.node, Node::Sdt))
                && !(w && element.name == "sdtContent")
            {
                frame.blocked = true;
            }
            if let Some(parent) = self.stack.last_mut() {
                if let Node::Alternate { fallback } = &mut parent.node {
                    if element.namespace_id == MC_NS.0 && element.name == "Fallback" && !*fallback {
                        *fallback = true;
                        if !frame.blocked {
                            self.warn(
                                Kind::AlternateContentSelected,
                                &location,
                                || "Using the first Fallback without feature negotiation",
                                "alternate_content_selection",
                                "use_fallback",
                            )?;
                        }
                    } else {
                        frame.blocked = true;
                        self.omit_structural_table_child(&element);
                    }
                }
            }
            if frame.properties {
                self.property(&element, &mut frame)?;
            }
            if !frame.blocked {
                if !frame.in_body {
                    self.warn(
                        Kind::ContentLost,
                        &location,
                        || "Content outside body is excluded",
                        "outside_body",
                        "omit",
                    )?;
                    frame.blocked = true;
                } else {
                    self.semantic(&element, &mut frame)?;
                }
            }
        }
        self.stack.push(frame);
        Ok(())
    }
    fn semantic(&mut self, element: &Element, frame: &mut Frame) -> Result<()> {
        let location_value = frame.location.clone();
        let location = &location_value;
        let w = element.namespace_id == W_NS.0;
        if self.tables.inside() && self.table_element(element, frame)? {
            return Ok(());
        }
        if element.namespace_id == MC_NS.0 {
            match element.name.as_str() {
                "AlternateContent" => {
                    frame.node = Node::Alternate { fallback: false };
                    frame.passes_content = true;
                }
                "Fallback"
                    if self
                        .stack
                        .last()
                        .is_some_and(|f| matches!(f.node, Node::Alternate { .. })) =>
                {
                    frame.passes_content = true;
                }
                _ => {
                    self.omit_structural_table_child(element);
                    self.omit_line_content();
                    frame.blocked = true;
                    self.warn(
                        Kind::ContentOmitted,
                        location,
                        || "Unsupported compatibility branch",
                        "unknown_element",
                        "omit",
                    )?;
                }
            }
        } else if element.namespace_id == M_NS.0 {
            self.omit_line_content();
            self.warn(
                Kind::ContentOmitted,
                location,
                || "Equation content is excluded",
                "math",
                "omit",
            )?;
            frame.node = Node::OmittedObject;
            frame.blocked = true;
        } else if w {
            match element.name.as_str() {
                "tbl" if !self.main => {
                    self.complex_field_result();
                    self.warn(
                        Kind::ContentOmitted,
                        location,
                        || "Header/footer table content excluded",
                        "header_footer_table",
                        "omit",
                    )?;
                    frame.node = Node::OmittedObject;
                    frame.blocked = true;
                    return Ok(());
                }
                "tbl" => {
                    if self.tables.inside() {
                        self.prepare_cell_content()?;
                    }
                    if self.tables.discard() {
                        self.warn(
                            Kind::ContentLost,
                            location,
                            || "Nested table in merge continuation omitted",
                            "merge_continuation",
                            "omit",
                        )?;
                        frame.blocked = true;
                    } else {
                        self.begin_table(frame)?;
                        self.table_container_attributes(element, frame)?;
                    }
                    return Ok(());
                }
                "tcPr" => {
                    self.begin_cell_properties(frame)?;
                    self.table_container_attributes(element, frame)?;
                    return Ok(());
                }
                "p" => {
                    self.complex_field_result();
                    if self.tables.inside() {
                        self.prepare_cell_content()?;
                        if self.tables.discard() {
                            frame.blocked = true;
                            return Ok(());
                        }
                    }
                    if self.paragraph.is_some() {
                        return Err(DocxError::invalid(
                            self.part,
                            location,
                            "nested body paragraph",
                        ));
                    }
                    let moved_break = self.move_trailing_break()?;
                    self.output_paragraphs = admit_count(
                        self.part,
                        location,
                        "paragraphs",
                        self.output_paragraphs,
                        MAX_PARAGRAPHS,
                    )?;
                    self.source_paragraphs += 1;
                    self.number_location = Some(location.clone());
                    self.paragraph_top_level =
                        matches!(Self::structural_parent(&self.stack), Some(Node::Body));
                    self.breaks.clear();
                    self.split_at = None;
                    self.run_evidence.clear();
                    self.run_diagnosed = false;
                    self.boundary_input = None;
                    self.direct_para = Delta::default();
                    self.direct_run = Delta::default();
                    self.run_style = None;
                    self.mark = None;
                    self.mark_style = None;
                    self.paragraph_style = None;
                    let mut paragraph = Paragraph::new(ParaShapeIndex::new(usize::MAX));
                    paragraph.page_break = moved_break;
                    self.paragraph = Some(paragraph);
                    frame.node = Node::Paragraph;
                }
                "r" => {
                    if self.paragraph.is_none() || self.run.is_some() {
                        return Err(DocxError::invalid(
                            self.part,
                            location,
                            "run requires a paragraph and cannot nest",
                        ));
                    }
                    self.direct_run = Delta::default();
                    self.run_style = None;
                    self.run = Some((String::new(), self.visible()));
                    self.run_diagnosed = false;
                    self.run_split = false;
                    frame.node = Node::Run;
                }
                "t" => {
                    if self.run.is_none() {
                        return Err(DocxError::invalid(self.part, location, "text requires a run"));
                    }
                    frame.node = Node::Text {
                        preserve: attribute(element, NamespaceId::XML, "space") == Some("preserve"),
                    };
                }
                "tab" => {
                    self.complex_field_result();
                    self.append("\t", location)?;
                }
                "cr" | "br" => {
                    self.complex_field_result();
                    match attribute(element, W_NS.0, "type") {
                        Some("page" | "column") if element.name == "br" => {
                            self.split(
                                attribute(element, W_NS.0, "type") == Some("column"),
                                location,
                            )?;
                        }
                        None | Some("textWrapping") => self.append("\n", location)?,
                        Some(_) => {
                            self.omit_line_content();
                            self.warn(
                                Kind::ValueApproximated,
                                location,
                                || "Unknown break type discarded",
                                "unsupported_value",
                                "omit",
                            )?;
                        }
                    }
                }
                "noBreakHyphen" => self.append("\u{2011}", location)?,
                "softHyphen" => self.append("\u{00ad}", location)?,
                "sectPr" => self.begin_layout(element, frame)?,
                "rPr" | "pPr" => {
                    crate::format::container_attributes(
                        element,
                        self.part,
                        &location.to_string(),
                        self.warnings,
                    )?;
                    frame.node = if element.name == "rPr" {
                        Node::RunProperties
                    } else {
                        Node::ParaProperties
                    };
                    frame.blocked = true;
                    frame.properties = true;
                }
                "drawing" if self.main && self.run.is_some() => {
                    frame.blocked = true;
                    if self.visible() {
                        self.relations.as_mut().unwrap().drawing =
                            Some(images::Drawing::new(location.clone()));
                        frame.node = Node::Drawing;
                    }
                }
                "fldSimple" => {
                    self.begin_field(true, element, location)?;
                    frame.node = Node::SimpleField;
                    frame.passes_content = true;
                }
                "fldChar" => self.field_char(element, location)?,
                "instrText" => {
                    if self.fields.is_empty() {
                        self.warn(
                            Kind::FieldInstructionOmitted,
                            location,
                            || "Orphan field instruction discarded",
                            "field_function",
                            "use_saved_result",
                        )?;
                    }
                    frame.node = Node::Instruction;
                    frame.blocked = true;
                }
                "hyperlink" => {
                    self.begin_link(element, frame)?;
                    frame.passes_content = true;
                }
                "smartTag" | "customXml" | "dir" | "bdo" | "customXmlPr" | "smartTagPr" => {
                    self.warn(
                        Kind::StructuredWrapperFlattened,
                        location,
                        || "Structured wrapper meaning and properties are not applied",
                        "structured_wrapper",
                        "keep_content",
                    )?;
                    frame.blocked = matches!(element.name.as_str(), "customXmlPr" | "smartTagPr");
                    frame.passes_content = !frame.blocked;
                    // Attributes describe the same discarded wrapper semantics.
                    return Ok(());
                }
                "sdt" => {
                    self.warn(
                        Kind::ContentControlFlattened,
                        location,
                        || "Lock, binding and check state discarded",
                        "content_control_function",
                        "keep_content",
                    )?;
                    frame.node = Node::Sdt;
                    frame.passes_content = true;
                }
                "sdtContent" if self.stack.last().is_some_and(|f| matches!(f.node, Node::Sdt)) => {
                    frame.passes_content = true;
                }
                _ if is_neutral_word_markup(element, None) => {
                    if is_user_bookmark(element) {
                        self.warn(
                            Kind::ContentOmitted,
                            location,
                            || "Bookmark is not preserved",
                            "bookmark",
                            "omit",
                        )?;
                    }
                    frame.blocked = true;
                }
                "tblPrEx" => {
                    // Explicit table exceptions keep their schema meaning even in a misplaced cell.
                    self.tables.observe_child("tr", element);
                    self.warn(
                        Kind::ContentLost,
                        location,
                        || "Table property exceptions are omitted",
                        "table_property_exceptions",
                        "omit",
                    )?;
                    frame.blocked = true;
                }
                name => {
                    self.omit_line_content();
                    let loss = object_loss(element).unwrap_or("unknown_element");
                    if loss == "unknown_element" {
                        self.omit_structural_table_child(element);
                    }
                    self.warn(
                        Kind::ContentOmitted,
                        location,
                        || format!("Unsupported element '{}' excluded", quote(name)),
                        loss,
                        "omit",
                    )?;
                    frame.node = Node::OmittedObject;
                    frame.blocked = true;
                }
            }
        } else {
            self.omit_structural_table_child(element);
            self.omit_line_content();
            self.warn(
                Kind::ContentOmitted,
                location,
                || format!("Unsupported element '{}' excluded", quote(&element.name)),
                "unknown_element",
                "omit",
            )?;
            frame.blocked = true;
        }
        if !frame.blocked {
            self.attributes(element, location)?;
        }
        Ok(())
    }
    fn attributes(&mut self, element: &Element, location: &Location) -> Result<()> {
        for (ns, name, value) in &element.attributes {
            let known = (*ns == W_NS.0
                && (matches!(
                    name.as_str(),
                    "rsidR" | "rsidRPr" | "rsidRDefault" | "rsidP" | "rsidDel" | "rsidSect"
                ) || is_neutral_word_markup(element, Some(name))
                    || matches!(
                        (element.name.as_str(), name.as_str()),
                        ("br", "type")
                            | ("fldSimple", "instr" | "fldLock" | "dirty")
                            | ("fldChar", "fldCharType" | "fldLock" | "dirty")
                            | ("hyperlink", "anchor" | "docLocation" | "tgtFrame" | "tooltip")
                    )))
                || (*ns == R_NS.0 && element.name == "hyperlink" && name == "id");
            if *ns == NamespaceId::XML && name == "space" && element.name == "t" {
                if !matches!(value.as_str(), "preserve" | "default") {
                    self.warn(
                        Kind::ValueApproximated,
                        location,
                        || "Unknown xml:space value; source whitespace retained",
                        "unsupported_value",
                        "preserve_source",
                    )?;
                }
            } else if !known {
                self.warn(
                    Kind::AttributeOmitted,
                    location,
                    || format!("Attribute '{}' is not applied", quote(name)),
                    "unsupported_attribute",
                    "ignore",
                )?;
            }
        }
        Ok(())
    }
    fn mark_field_result(&mut self) {
        for field in self.fields.iter_mut().rev().take_while(|f| f.result) {
            field.has_result = true;
        }
    }
    fn append(&mut self, text: &str, location: &Location) -> Result<()> {
        if !text.is_empty() {
            self.mark_field_result();
        }
        if !self.visible() {
            return Ok(());
        }
        let run = self.run.as_mut().ok_or_else(|| {
            DocxError::invalid(self.part, location, "text control requires a run")
        })?;
        run.0.push_str(text);
        run.1 = true;
        Ok(())
    }
    fn text(&mut self, text: String) -> Result<()> {
        if self.stack.last().is_some_and(|f| f.location.name.as_ref() == "t") && !text.is_empty() {
            self.ancillary_content = true;
        }
        let frame = self
            .stack
            .last()
            .ok_or_else(|| DocxError::invalid(self.part, "body", "missing parent frame"))?;
        if matches!(frame.node, Node::Instruction) {
            if let Some(field) = self.fields.last_mut().filter(|f| !f.result) {
                field.command.push_str(&text);
            }
            return Ok(());
        }
        if self.resolver.is_none() || frame.blocked {
            if self.main
                && self.tables.discard()
                && !self.stack.iter().any(|f| matches!(f.node, Node::OmittedObject))
                && frame.location.name.as_ref() == "t"
                && !text.is_empty()
            {
                let at = frame.location.clone();
                self.warn(
                    Kind::ContentLost,
                    &at,
                    || "Merge continuation text omitted",
                    "merge_continuation",
                    "omit",
                )?;
            }
            return Ok(());
        }
        let location = frame.location.clone();
        if let Node::Text { preserve } = frame.node {
            if self.visible()
                && !preserve
                && (text.starts_with([' ', '\t', '\r', '\n'])
                    || text.ends_with([' ', '\t', '\r', '\n']))
            {
                self.warn(
                    Kind::WhitespaceApproximated,
                    &location,
                    || "Boundary whitespace without xml:space='preserve' retained",
                    "whitespace_semantics",
                    "preserve_source",
                )?;
            }
            self.append(&text, &location)?;
        } else if !text.trim().is_empty() {
            self.omit_line_content();
            self.warn(
                Kind::ContentLost,
                &location,
                || "Text outside a WordprocessingML text element excluded",
                "unplaced_text",
                "omit",
            )?;
        }
        Ok(())
    }
    fn push_run(&mut self, text: String, location: &(impl fmt::Display + ?Sized)) -> Result<()> {
        self.push_content(RunContent::Text(text), location)
    }
    fn push_content(
        &mut self,
        content: RunContent,
        location: &(impl fmt::Display + ?Sized),
    ) -> Result<()> {
        self.runs = admit_count(self.part, location, "runs", self.runs, MAX_RUNS)?;
        let id = self
            .resolver
            .as_mut()
            .ok_or_else(|| DocxError::invalid(self.part, "body", "missing resolver"))?
            .run_input(self.direct_run.clone(), self.run_style)?;
        self.paragraph
            .as_mut()
            .ok_or_else(|| DocxError::invalid(self.part, "p", "missing paragraph"))?
            .add_run(Run { content, char_shape_id: id });
        self.run_evidence.push(RunEvidence::Format(!self.run_diagnosed));
        self.run_diagnosed = true;
        Ok(())
    }
    fn warn_split(&mut self, at: &(Location, usize, usize)) -> Result<()> {
        let count = self.warnings.len();
        self.warn(Kind::ParagraphSplitApproximated, &at.0, || "Paragraph split; list grouping, indentation, keep and paragraph-end effects are approximated", "paragraph_split", "split")?;
        // Classification waits for the final fragment count; retain source order.
        if self.warnings.len() > count {
            let warning = self.warnings.pop().unwrap();
            self.warnings.insert(at.1, warning);
            self.resolver.as_mut().unwrap().insert_warning_at(at.1, at.2);
        }
        Ok(())
    }
    fn move_trailing_break(&mut self) -> Result<bool> {
        let Some(pending) = self.trailing_break.take() else { return Ok(false) };
        self.pending_shapes.pop();
        let shape = &mut self.pending_shapes.last_mut().unwrap().1;
        *shape = if pending.first {
            pending.base
        } else {
            Resolver::fragment_shape(&pending.base, false, true)
        };
        self.paragraphs.pop();
        self.origins.pop();
        self.output_paragraphs -= 1;
        let previous = self.paragraphs.last_mut().unwrap();
        previous.end_char_shape = pending.mark;
        Ok(true)
    }
    fn finalize_shapes(&mut self, keep: usize) -> Result<()> {
        let ready = self.pending_shapes.len().saturating_sub(keep);
        let pending: Vec<_> = self.pending_shapes.drain(..ready).collect();
        for (index, delta, number) in pending {
            if index == 0 && !self.sections.is_empty() && !self.section_layout_known {
                self.pending_shapes.insert(0, (index, delta, number));
                continue;
            }
            // The only output paragraph shape assignment: all restoration,
            // fragment derivation and boundary spacing edits precede this point.
            self.paragraphs[index].para_shape_id =
                self.resolver.as_mut().unwrap().defer_shape(delta, number);
        }
        Ok(())
    }
    fn finish_paragraph(&mut self, measure_first: bool) -> Result<bool> {
        let mut paragraph = self
            .paragraph
            .take()
            .ok_or_else(|| DocxError::invalid(self.part, "p", "missing paragraph"))?;
        let moved_break = paragraph.page_break;
        if let Some(resolver) = self.resolver.as_mut() {
            resolver.table_style = self.tables.style();
            resolver.ancillary_number_location =
                self.number_location.as_ref().map(ToString::to_string);
        }
        let fragment_end = (measure_first && self.tables.measures_paragraph())
            .then(|| self.breaks.first().map_or(paragraph.runs.len(), |b| b.0));
        let fragments: Vec<_> = self.breaks.iter().map(|b| b.0).collect();
        let run_evidence = std::mem::take(&mut self.run_evidence);
        let mut diagnose = Vec::new();
        let mut omitted = Vec::new();
        for item in run_evidence {
            match item {
                RunEvidence::Format(value) => diagnose.push(value),
                RunEvidence::Omitted(position) => omitted.push(position),
            }
        }
        let (mut base, minimum_lines_height, number) = self
            .resolver
            .as_mut()
            .ok_or_else(|| DocxError::invalid(self.part, "body", "missing resolver"))?
            .finish(
                (&mut paragraph, &diagnose, fragment_end, &fragments, &omitted),
                self.paragraph_style,
                &self.direct_para,
                self.mark.as_ref().map(|d| (d, self.mark_style)),
                self.part,
                self.warnings,
            )?;
        let image_height = paragraph
            .runs
            .iter()
            .filter_map(|run| {
                if let RunContent::Image(image) = &run.content {
                    Some(image.height.as_i32())
                } else {
                    None
                }
            })
            .max();
        // Inspect all source runs and the source spacing before deriving output fragments.
        let image_spacing_too_small = image_height.is_some_and(|image_height| {
            Resolver::exact_line_height(&base)
                .is_some_and(|height| height < i64::from(image_height))
                || self.tables.exact_row_height().is_some_and(|height| height < image_height)
        });
        paragraph.page_break |= moved_break;
        let resolver = self.resolver.as_mut().unwrap();
        let style = resolver.paragraph_style(self.paragraph_style);
        let contextual = base.para.contextual == Some(true);
        // Word drops the space before at the top of a page started by a forced break,
        // while Hancom draws it, so emit 0 and keep the previous paragraph's space after.
        // Include the empty first fragment of a leading page/approximated column break;
        // decide before boundary collapse so the preceding after is retained.
        let leading_break =
            self.breaks.first().is_some_and(|(end, _)| empty_text_runs(&paragraph.runs[..*end]));
        let mut cell_gap = 0;
        if paragraph.page_break || leading_break {
            base.para.before = Some(0);
            if self.spacing_neighbor.is_some() {
                if let Some((_, previous, _)) = self.pending_shapes.last() {
                    cell_gap = Resolver::spacing_after(previous);
                }
            }
        } else if let Some((previous_style, previous_contextual)) = self.spacing_neighbor {
            if let Some((_, previous, _)) = self.pending_shapes.last_mut() {
                let same_style = previous_style == style;
                cell_gap = Resolver::spacing_boundary(
                    previous,
                    &mut base,
                    (same_style && previous_contextual, same_style && contextual),
                );
            }
        }
        if measure_first {
            self.tables.paragraph_minimum(
                minimum_lines_height,
                cell_gap,
                Resolver::spacing_before(&base),
                Resolver::spacing_after(&base),
                self.part,
            )?;
        }
        self.spacing_neighbor = Some((style, contextual));
        let total = self.breaks.len() + 1;
        let trailing =
            self.breaks.last().is_some_and(|(start, _)| empty_text_runs(&paragraph.runs[*start..]));
        if let Some(at) = self.split_at.take() {
            if !trailing || total > 2 {
                self.warn_split(&at)?;
            }
            if trailing {
                self.trailing_break = Some(TrailingBreak {
                    base: base.clone(),
                    first: total == 2,
                    mark: paragraph.end_char_shape,
                    split_at: at,
                });
            }
        }
        let mut links = self.take_links();
        self.resolve_links(&mut links, &paragraph)?;
        let mut start = 0;
        let run_count = paragraph.runs.len();
        let mut runs = std::mem::take(&mut paragraph.runs).into_iter();
        for fragment in 0..total {
            let end = self.breaks.get(fragment).map_or(run_count, |b| b.0);
            let mut p = paragraph.clone();
            p.runs = runs.by_ref().take(end - start).collect();
            // Empty source runs still participate in source diagnostics, but an
            // empty output fragment has exactly one run at its final effective shape.
            if empty_text_runs(&p.runs) {
                if let Some(last) = p.runs.pop() {
                    p.runs.clear();
                    p.runs.push(last);
                }
            }
            self.replace_links(&links, &mut p, start, end)?;
            start = end;
            let cause = fragment.checked_sub(1).map(|i| self.breaks[i].1);
            let shape = if total > 1 {
                Resolver::fragment_shape(&base, fragment == 0, fragment + 1 == total)
            } else {
                base.clone()
            };
            if total > 1 {
                p.page_break = if fragment == 0 { paragraph.page_break } else { cause.is_some() };
                if fragment + 1 != total {
                    p.end_char_shape = None;
                }
                if fragment != 0 {
                    p.heading_level = None;
                }
            }
            self.origins.push(Origin {
                anchor_boundary: !self.breaks.is_empty() || p.page_break || p.column_break,
                paragraph: self.source_paragraphs,
                list_item: self.source_paragraphs,
                fragment,
                cause,
            });
            // Only the first fragment owns the source numbering request.
            self.pending_shapes.push((
                self.paragraphs.len(),
                shape,
                if fragment == 0 { number } else { None },
            ));
            self.paragraphs.push(p);
            self.finalize_shapes(if trailing { 2 } else { 1 })?;
        }
        Ok(image_spacing_too_small)
    }
    fn begin_layout(&mut self, e: &Element, frame: &mut Frame) -> Result<()> {
        frame.blocked = true;
        frame.properties = true;
        frame.node = Node::SectionProperty(PropertyState::Excluded);
        let valid_parent = self.main
            && matches!(
                Self::structural_parent(&self.stack),
                Some(Node::ParaProperties | Node::Body)
            );
        if !valid_parent || (self.paragraph.is_some() && !self.paragraph_top_level) {
            layout::warn(
                self.warnings,
                self.part,
                &frame.location,
                "nested_section",
                "keep_content",
                "Nested section settings excluded; body content retained",
            )?;
            return Ok(());
        }
        if self.layout.is_some() || self.paragraph_layout.is_some() {
            return Err(DocxError::invalid(
                self.part,
                &frame.location,
                "duplicate section settings",
            ));
        }
        for (ns, key, _) in &e.attributes {
            if !(*ns == W_NS.0
                && matches!(key.as_str(), "rsidR" | "rsidRPr" | "rsidSect" | "rsidDel"))
            {
                layout::warn(
                    self.warnings,
                    self.part,
                    &frame.location,
                    "page_attribute",
                    "omit",
                    "Unsupported section attribute excluded",
                )?;
            }
        }
        self.layout = Some((Layout::default(), frame.location.clone()));
        frame.node = Node::SectionProperties;
        Ok(())
    }
    fn split(&mut self, column: bool, at: &Location) -> Result<()> {
        if self.run.is_none() {
            return Err(DocxError::invalid(self.part, at, "break requires a run"));
        }
        self.mark_field_result();
        if !self.visible() {
            return Ok(());
        }
        self.run_split = true;
        self.output_paragraphs =
            admit_count(self.part, at, "paragraphs", self.output_paragraphs, MAX_PARAGRAPHS)?;
        let text = std::mem::take(&mut self.run.as_mut().unwrap().0);
        if !text.is_empty() {
            self.push_run(text, at)?;
        }
        self.boundary_input = Some((
            self.resolver.as_mut().unwrap().run_input(self.direct_run.clone(), self.run_style)?,
            !self.run_diagnosed,
        ));
        let start = self.breaks.last().map_or(0, |b| b.0);
        let runs = &self.paragraph.as_ref().unwrap().runs[start..];
        if !runs.is_empty() && empty_text_runs(runs) {
            // A preceding empty source run does not own this break's character shape.
            self.push_run(String::new(), at)?;
        }
        self.ensure_fragment_run(at)?;
        if self.run_diagnosed {
            if let Some((id, _)) = self.boundary_input {
                self.boundary_input = Some((id, false));
            }
        }
        if self.breaks.is_empty() {
            self.split_at = Some((
                at.clone(),
                self.warnings.len(),
                self.resolver.as_ref().unwrap().warning_serial(),
            ));
        }
        if !self.main {
            layout::warn(
                self.warnings,
                self.part,
                at,
                "header_footer_break",
                "split",
                "Break inside header/footer is approximated",
            )?;
        }
        if self.tables.inside() {
            layout::warn(
                self.warnings,
                self.part,
                at,
                "cell_break",
                "split",
                "Forced break inside a cell retains fragments; display is approximated",
            )?;
        }
        if column {
            self.warn(
                Kind::ColumnBreakApproximated,
                at,
                || "Column break uses a page break in single-column output",
                "column_break",
                "page_break",
            )?;
        }
        self.breaks.push((
            self.paragraph.as_ref().unwrap().runs.len(),
            if column { Break::Column } else { Break::Page },
        ));
        Ok(())
    }
    fn ensure_fragment_run(&mut self, at: &(impl fmt::Display + ?Sized)) -> Result<()> {
        let start = self.breaks.last().map_or(0, |b| b.0);
        if self.paragraph.as_ref().unwrap().runs.len() == start {
            if let Some((id, diagnose)) = self.boundary_input {
                self.runs = admit_count(self.part, at, "runs", self.runs, MAX_RUNS)?;
                self.paragraph.as_mut().unwrap().add_run(Run::text("", id));
                self.run_evidence.push(RunEvidence::Format(diagnose));
                self.run_diagnosed = true;
                self.boundary_input = Some((id, false));
            } else {
                self.push_run(String::new(), at)?;
            }
        }
        Ok(())
    }
    fn close_section(&mut self, layout: Layout, at: Location) -> Result<()> {
        let starts_page = !layout.continuous;
        let (page, mut references, content_width, content_height) = if self.main {
            layout.finish(self.part, &at, self.warnings)?
        } else {
            (
                hwpforge_core::PageSettings::default(),
                layout::References::default(),
                hwpforge_foundation::HwpUnit::ZERO,
                hwpforge_foundation::HwpUnit::ZERO,
            )
        };
        if let Some(previous) = self.sections.last() {
            references.inherit_defaults(previous.references);
        }
        if self.paragraphs.is_empty() {
            self.output_paragraphs =
                admit_count(self.part, &at, "paragraphs", self.output_paragraphs, MAX_PARAGRAPHS)?;
            self.source_paragraphs += 1;
            self.direct_para = Delta::default();
            self.direct_run = Delta::default();
            self.paragraph_style = None;
            self.run_style = None;
            self.mark = None;
            self.mark_style = None;
            self.breaks.clear();
            self.run_evidence.clear();
            self.run_diagnosed = false;
            self.boundary_input = None;
            self.paragraph = Some(Paragraph::new(ParaShapeIndex::new(usize::MAX)));
            self.ensure_fragment_run(&at)?;
            // 합성 빈 문단에는 그림이 없어 그림 줄 높이 경고 반환값을 버려도 된다.
            self.finish_paragraph(true)?;
        }
        if let Some(pending) = self.trailing_break.take() {
            if pending.first {
                self.warn_split(&pending.split_at)?;
            }
        }
        if !self.sections.is_empty() && starts_page {
            if let Some((_, delta, _)) =
                self.pending_shapes.iter_mut().find(|(index, _, _)| *index == 0)
            {
                delta.para.before = Some(0);
            }
        }
        self.section_layout_known = true;
        self.finalize_shapes(0)?;
        self.section_layout_known = false;
        self.spacing_neighbor = None;
        let boundaries: Vec<_> = self
            .origins
            .iter()
            .enumerate()
            .filter_map(|(i, origin)| origin.anchor_boundary.then_some(i))
            .collect();
        let removed = table::apply_pending(
            std::mem::take(&mut self.tables.pending),
            &mut self.paragraphs,
            &boundaries,
            content_width.as_i32(),
            self.part,
            self.warnings,
        )?;
        let mut index = 0;
        self.origins.retain(|_| {
            let keep = removed.binary_search(&index).is_err();
            index += 1;
            keep
        });
        self.sections.push(DecodedSection {
            core: Section::with_paragraphs(std::mem::take(&mut self.paragraphs), page),
            location: at,
            origins: std::mem::take(&mut self.origins),
            references,
            content_width,
            content_height,
        });
        Ok(())
    }
    fn property(&mut self, e: &Element, frame: &mut Frame) -> Result<()> {
        let parent = &self
            .stack
            .last()
            .ok_or_else(|| DocxError::invalid(self.part, "body", "missing parent frame"))?
            .node;
        let w = e.namespace_id == W_NS.0;
        if matches!(parent, Node::SectionProperties | Node::Columns | Node::SectionProperty(_)) {
            let state = match parent {
                Node::SectionProperties => {
                    let layout = &mut self.layout.as_mut().unwrap().0;
                    let state = layout.read(
                        e,
                        self.part,
                        &frame.location,
                        self.relations.as_ref().map(|r| r.relations),
                        self.warnings,
                    )?;
                    if w && e.name == "cols" {
                        frame.node = Node::Columns;
                        return Ok(());
                    }
                    state
                }
                Node::Columns if w && e.name == "col" => {
                    self.layout.as_mut().unwrap().0.approximate_columns(
                        self.part,
                        &frame.location,
                        self.warnings,
                    )?;
                    PropertyState::Excluded
                }
                Node::SectionProperty(PropertyState::Excluded) => PropertyState::Excluded,
                _ => layout::exclude(self.part, &frame.location, self.warnings)?,
            };
            frame.node = Node::SectionProperty(state);
            return Ok(());
        }
        if w && e.name == "sectPr" && matches!(parent, Node::ParaProperties) {
            return self.begin_layout(e, frame);
        }
        if let Node::Property(state) = parent {
            frame.node = Node::Property(state.child(
                e,
                self.part,
                &frame.location.to_string(),
                self.warnings,
            )?);
            return Ok(());
        }
        if w && matches!(e.name.as_str(), "rPr" | "pPr") {
            crate::format::container_attributes(
                e,
                self.part,
                &frame.location.to_string(),
                self.warnings,
            )?;
        }
        let character = matches!(parent, Node::RunProperties | Node::MarkProperties);
        let target = match parent {
            Node::ParaProperties | Node::NumberProperties => &mut self.direct_para,
            Node::RunProperties => &mut self.direct_run,
            Node::MarkProperties => self.mark.get_or_insert_with(Delta::default),
            _ => return Ok(()),
        };
        if w && e.name == "rPr" && matches!(parent, Node::ParaProperties) {
            frame.node = Node::MarkProperties;
            self.mark.get_or_insert_with(Delta::default);
            return Ok(());
        }
        if w && e.name == "numPr" && matches!(parent, Node::ParaProperties) {
            self.number_location = Some(frame.location.clone());
            frame.node = Node::NumberProperties;
        }
        if w && e.name == "pStyle" && matches!(parent, Node::ParaProperties) {
            self.paragraph_style = attr(e, "val")
                .map(|id| {
                    self.resolver
                        .as_ref()
                        .ok_or_else(|| DocxError::invalid(self.part, "pStyle", "missing resolver"))?
                        .definitions
                        .style_key(id, self.part, "pStyle")
                })
                .transpose()?;
        }
        if w && e.name == "rStyle" && character {
            let style = attr(e, "val")
                .map(|id| {
                    self.resolver
                        .as_ref()
                        .ok_or_else(|| DocxError::invalid(self.part, "rStyle", "missing resolver"))?
                        .definitions
                        .style_key(id, self.part, "rStyle")
                })
                .transpose()?;
            if matches!(parent, Node::MarkProperties) {
                self.mark_style = style;
            } else {
                self.run_style = style;
            }
        }
        let state = self
            .resolver
            .as_mut()
            .ok_or_else(|| DocxError::invalid(self.part, "body", "missing resolver"))?
            .property(
                target,
                e,
                character,
                self.part,
                &frame.location.to_string(),
                self.warnings,
            )?;
        if !matches!(frame.node, Node::NumberProperties) {
            frame.node = Node::Property(state);
        }
        Ok(())
    }
    fn end(&mut self) -> Result<()> {
        let frame = self
            .stack
            .pop()
            .ok_or_else(|| DocxError::invalid(self.part, "body", "missing closing frame"))?;
        if frame.safety_simple {
            self.check_field_end(true, &frame.location)?;
        }
        if let Some(drawing) = self.relations.as_mut().and_then(|r| r.drawing.as_mut()) {
            if !matches!(frame.node, Node::Drawing) {
                drawing.end();
                return Ok(());
            }
        }
        match frame.node {
            Node::Drawing => {
                let drawing = self.relations.as_mut().unwrap().drawing.take().unwrap();
                let image = self.relations.as_mut().unwrap().image_loader.as_mut().unwrap()(
                    &drawing,
                    self.part,
                    self.warnings,
                )?;
                if let Some(image) = image {
                    let text = std::mem::take(&mut self.run.as_mut().unwrap().0);
                    if !text.is_empty() {
                        self.push_run(text, &frame.location)?;
                    }
                    self.mark_field_result();
                    self.push_content(RunContent::Image(image), &frame.location)?;
                    self.run_split = true;
                } else {
                    self.omit_line_content();
                }
            }
            Node::Table => self.finish_table(&frame.location)?,
            Node::TableCell => self.finish_cell(&frame.location)?,
            Node::CellProperties(crate::format::table::TableProperty::CellRoot) => {
                self.prepare_cell_content()?
            }
            Node::Run => {
                let (text, keep) = self
                    .run
                    .take()
                    .ok_or_else(|| DocxError::invalid(self.part, "r", "missing run"))?;
                if keep && (!text.is_empty() || !self.run_split) {
                    self.push_run(text, &frame.location)?;
                }
            }
            Node::Paragraph => {
                self.ensure_fragment_run(&frame.location)?;
                if self.finish_paragraph(true)? {
                    self.warn(Kind::ValueApproximated, &frame.location,
                        || "Exact line or row height is smaller than the inline picture; source spacing retained",
                        "image_line_height", "retain_spacing")?;
                }
                if let Some((layout, at)) = self.paragraph_layout.take() {
                    self.close_section(layout, at)?;
                }
            }
            Node::SectionProperties => {
                if let Some((layout, at)) = self.layout.take() {
                    if self.paragraph.is_some() {
                        self.paragraph_layout = Some((layout, at));
                    } else {
                        self.final_section_seen = true;
                        self.close_section(layout, at)?;
                    }
                }
            }
            Node::SimpleField => self.finish_field(true, &frame.location)?,
            Node::Hyperlink(index) => {
                let end = self.paragraph.as_ref().map_or(0, |p| p.runs.len());
                self.link_state_mut().unwrap().links[index].end = Some(end);
            }
            Node::Alternate { fallback: false } if !frame.blocked => {
                self.omit_line_content();
                self.warn(
                    Kind::ContentOmitted,
                    &frame.location,
                    || "AlternateContent has no Fallback; content excluded",
                    "alternate_content",
                    "omit",
                )?;
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod format_tests;

#[cfg(test)]
mod layout_tests;

#[cfg(test)]
mod line_spacing_tests;
#[cfg(test)]
mod word_layout_tests;

#[cfg(test)]
mod list_tests;

#[cfg(test)]
mod list_table_tests;

#[cfg(test)]
mod table_border_space_tests;
#[cfg(test)]
mod table_tests;

#[cfg(test)]
mod auto_spacing_tests;

#[cfg(test)]
mod table_horizontal_placement_tests;

#[cfg(test)]
mod nested_table_width_tests;

#[cfg(test)]
mod paragraph_mark_tests;

#[cfg(test)]
mod image_tests;

#[cfg(test)]
mod header_footer_tests;

#[cfg(test)]
mod page_number_tests;

#[cfg(test)]
mod link_tests;
