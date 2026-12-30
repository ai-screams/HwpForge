//! Markdown -> Core decoder.

use std::path::Path;

use hwpforge_blueprint::builtins::builtin_default;

/// Maximum markdown file size: 50 MB.
pub(crate) const MAX_MD_FILE_SIZE: u64 = 50 * 1024 * 1024;
use hwpforge_blueprint::registry::StyleRegistry;
use hwpforge_blueprint::template::Template;
use hwpforge_core::placement::{ObjectPlacement, ObjectRelativeTo, ObjectTextWrap};
use hwpforge_core::table::{grid, TableMargin};
use hwpforge_core::{
    Control, Document, Image, ListItemKind, Paragraph, ParagraphListRef, Run, RunContent, Section,
    Table, TableCell, TableRow,
};
use hwpforge_foundation::{
    CharShapeIndex, HwpUnit, ParaShapeIndex, StrikeoutShape, UnderlineType, VerticalPosition,
};
use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};
use unicase::UniCase;

use crate::encoder::{guard, MdWarning};
use crate::error::{MdError, MdResult};
use crate::frontmatter::{apply_to_metadata, extract_frontmatter, reject_lossless_view};
use crate::mapper::{image_format_from_path, resolve_mapping, MdMapping, MdStyleRef};
use hwpforge_blueprint::markdown::restart_markdown_numbering;
use hwpforge_blueprint::registry::StyleEntry;

const LIST_LEVELS: usize = ParagraphListRef::MAX_LEVEL as usize + 1;

/// How many numbering copies a document may make (each independent
/// numbered list after the first is one): each adds a numbering definition
/// and ten paragraph shapes, about 13 KB of HWPX header, so 1024 keep the
/// header near 13 MB, well under the 50 MB a HWPX part may decompress to
/// on reading.
const MAX_NUMBERING_GROUPS: usize = 1024;

mod lossless;
mod notes;

/// Returns `true` if the URL uses a safe scheme for hyperlinks.
///
/// Rejects `javascript:`, `data:`, `file:`, and similar schemes that can
/// execute code or access local resources when rendered.
fn is_safe_url(url: &str) -> bool {
    if url.is_empty() {
        return true;
    }
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
}

fn encode_pending_link_url(url: &str) -> String {
    if is_safe_url(url) {
        url.to_string()
    } else {
        format!("\x00{url}")
    }
}

/// Result of decoding markdown, containing both the document and the
/// [`StyleRegistry`] resolved from the template.
///
/// Keeping these together lets callers pass the registry downstream
/// (e.g. to the HWPX encoder) without re-resolving the template.
///
/// # Examples
///
/// ```rust,ignore
/// use hwpforge_blueprint::builtins::builtin_default;
/// use hwpforge_smithy_hwpx::HwpxRegistryBridge;
/// use hwpforge_smithy_md::MdDecoder;
///
/// let template = builtin_default().unwrap();
/// let result = MdDecoder::decode("# Title\n\nBody text", &template).unwrap();
///
/// // Access the document
/// let bridge = HwpxRegistryBridge::from_registry(&result.style_registry).unwrap();
/// let rebound = bridge.rebind_draft_document(result.document).unwrap();
/// let doc = rebound.validate().unwrap();
///
/// // Use the bridge-built store for HWPX encode
/// let store = bridge.style_store();
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub struct MdDocument {
    /// The decoded Core document.
    pub document: Document,
    /// The style registry resolved from the template.
    pub style_registry: StyleRegistry,
    /// What the Markdown asked for that the document does not hold: an image
    /// with an empty target (`![x]()`) names no file, so it is left out and
    /// reported as [`MdWarning::ImageEmbedSkipped`] with an empty `src`, the
    /// same warning an image that could not be read gives; a chart or memo
    /// comment is left out as [`MdWarning::ContentLost`].
    pub warnings: Vec<MdWarning>,
}

/// Reuses default style preparation while checking generated note definitions.
/// Each parse gets a fresh registry so derived styles cannot leak between notes.
#[derive(Default)]
pub(crate) struct NoteReadCheck {
    defaults: std::cell::OnceCell<MdResult<(MdMapping, StyleRegistry)>>,
}

impl NoteReadCheck {
    pub(crate) fn rejects(&self, definition: &str) -> bool {
        let defaults = self.defaults.get_or_init(|| resolve_mapping(&builtin_default()?));
        let Ok((mapping, registry)) = defaults else { return true };
        let mut registry = registry.clone();
        let mut state = DecoderState::new(mapping, &mut registry);
        // This fixed reference prefix cannot contain frontmatter. Run the same
        // parser and finish checks as decode, including note expansion limits.
        let markdown = format!("[^note]\n\n{definition}");
        state.decode_markdown(&markdown, 0).and_then(|()| state.finish()).is_err()
    }
}

/// Markdown decoder.
pub struct MdDecoder;

impl MdDecoder {
    /// Decodes markdown into a Core draft document **and** its style registry.
    ///
    /// The template is used for paragraph/character style index mapping.
    /// Built-in template inheritance (`default`/`gov_proposal`) is resolved
    /// automatically.
    ///
    /// Lossless output (frontmatter `metadata.format: lossless`) is refused
    /// with [`MdError::UnsupportedStructure`]: it is a machine view for
    /// checking the preservation scope, not an input for this decoder.
    pub fn decode(markdown: &str, template: &Template) -> MdResult<MdDocument> {
        let extracted = extract_frontmatter(markdown)?;
        reject_lossless_view(extracted.frontmatter.as_ref())?;
        let (mapping, mut style_registry) = resolve_mapping(template)?;

        let mut document = Document::new();
        if let Some(frontmatter) = extracted.frontmatter.as_ref() {
            apply_to_metadata(frontmatter, document.metadata_mut());
        }

        let mut state = DecoderState::new(&mapping, &mut style_registry);
        state.decode_markdown(extracted.content, markdown.len() - extracted.content.len())?;
        let decoded = state.finish()?;
        let mut warnings = mapping.warnings.clone();
        warnings.extend(decoded.warnings);
        let count = decoded.paragraphs.len();
        for (at, list) in decoded.detached {
            let (section, index) = section_at(at, &decoded.section_breaks, count);
            warnings.push(MdWarning::ListSemanticsLost {
                section,
                path: format!("paragraphs[{index}]"),
                list,
                reason: crate::encoder::ITEM_BLOCK_DETACHED,
            });
        }

        for (root, suffix, list) in decoded.nested_detached {
            let (section, index) = section_at(root, &decoded.section_breaks, count);
            warnings.push(MdWarning::ListSemanticsLost {
                section,
                path: format!("paragraphs[{index}]{suffix}"),
                list,
                reason: crate::encoder::ITEM_BLOCK_DETACHED,
            });
        }

        let mut sections = split_sections(decoded.paragraphs, &decoded.section_breaks);
        if sections.is_empty() {
            sections.push(vec![empty_paragraph(mapping.body)]);
        }

        for mut section_paragraphs in sections {
            if section_paragraphs.is_empty() {
                section_paragraphs.push(empty_paragraph(mapping.body));
            }
            document
                .add_section(Section::with_paragraphs(section_paragraphs, mapping.page_settings));
        }

        Ok(MdDocument { document, style_registry, warnings })
    }

    /// Decodes lossless markdown output back into a Core draft document.
    ///
    /// This parses the lossless HTML-like body produced by
    /// [`crate::MdEncoder::encode_lossless`], preserving paragraph/run shape IDs
    /// and control/table structures. It reads back only what the preservation
    /// scope keeps; round-trip edits of a document go through JSON.
    pub fn decode_lossless(markdown: &str) -> MdResult<Document> {
        let extracted = extract_frontmatter(markdown)?;
        let sections = lossless::decode_lossless_sections(extracted.content)?;

        let mut document = Document::new();
        if let Some(frontmatter) = extracted.frontmatter.as_ref() {
            apply_to_metadata(frontmatter, document.metadata_mut());
        }

        if sections.is_empty() {
            document.add_section(default_empty_section());
        } else {
            for section in sections {
                document.add_section(section);
            }
        }

        Ok(document)
    }

    /// Decodes markdown using the built-in default template.
    ///
    /// This is a convenience wrapper around [`Self::decode`] that uses
    /// [`builtin_default()`](hwpforge_blueprint::builtins::builtin_default)
    /// so callers don't need to construct a template manually.
    pub fn decode_with_default(markdown: &str) -> MdResult<MdDocument> {
        let template = builtin_default()?;
        Self::decode(markdown, &template)
    }

    /// Reads a markdown file and decodes it into a Core draft document with styles.
    ///
    /// Files larger than 50 MB are rejected with [`MdError::FileTooLarge`].
    pub fn decode_file(path: impl AsRef<Path>, template: &Template) -> MdResult<MdDocument> {
        let markdown = read_checked(path.as_ref())?;
        Self::decode(&markdown, template)
    }

    /// Reads a markdown file and decodes it using the built-in default template.
    ///
    /// Files larger than 50 MB are rejected with [`MdError::FileTooLarge`].
    pub fn decode_file_with_default(path: impl AsRef<Path>) -> MdResult<MdDocument> {
        let template = builtin_default()?;
        Self::decode_file(path, &template)
    }

    /// Reads a lossless markdown file and decodes it into a Core draft document.
    ///
    /// Files larger than 50 MB are rejected with [`MdError::FileTooLarge`].
    pub fn decode_lossless_file(path: impl AsRef<Path>) -> MdResult<Document> {
        let markdown = read_checked(path.as_ref())?;
        Self::decode_lossless(&markdown)
    }
}

/// A Markdown list being read: its items' kind and level. Its items'
/// numbers and markers are not kept: a list item is a paragraph whose
/// style has the list ([`MdMapping::list_item_style`]), never text.
#[derive(Debug, Clone, Copy)]
struct ListState {
    kind: ListItemKind,
    level: u8,
    /// A numbered list's start other than 1, not yet reported: reported
    /// once its first numbered (not task) item ends.
    start: Option<u64>,
    /// The numbering group its numbered items use, given when its first
    /// numbered (not task) item's first paragraph is written.
    group: Option<[MdStyleRef; LIST_LEVELS]>,
}

/// A list item being read: its kind and level (as its list's when it
/// started), its task state, and whether its first paragraph is written.
#[derive(Debug, Clone, Copy)]
struct PendingItem {
    kind: ListItemKind,
    level: u8,
    checked: Option<bool>,
    emitted_paragraph: bool,
}

#[derive(Debug, Clone)]
struct PendingLink {
    dest_url: String,
    text: String,
    range: std::ops::Range<usize>,
}

#[derive(Debug, Default)]
struct HtmlBlock {
    text: String,
    fragments: Vec<(std::ops::Range<usize>, std::ops::Range<usize>)>,
}

impl HtmlBlock {
    fn push(&mut self, html: &str, original: std::ops::Range<usize>) {
        let start = self.text.len();
        self.text.push_str(html);
        self.fragments.push((start..self.text.len(), original));
    }
}

/// Inline tokens carry their complete event range; blocks map each event separately.
enum HtmlSource<'a> {
    Inline(std::ops::Range<usize>),
    Block(&'a [(std::ops::Range<usize>, std::ops::Range<usize>)]),
}

impl HtmlSource<'_> {
    fn original(&self, relative: &std::ops::Range<usize>) -> std::ops::Range<usize> {
        match self {
            Self::Inline(range) => range.clone(),
            Self::Block(fragments) => {
                let start_index =
                    fragments.partition_point(|(joined, _)| joined.end <= relative.start);
                let end_index = fragments.partition_point(|(joined, _)| joined.end < relative.end);
                let (start, source_start) = &fragments[start_index];
                let (end, source_end) = &fragments[end_index];
                source_start.start + relative.start - start.start
                    ..source_end.start + relative.end - end.start
            }
        }
    }
}

#[derive(Debug, Clone)]
struct PendingImage {
    dest_url: String,
    alt: String,
}

#[derive(Debug, Clone)]
struct ParagraphBuilder {
    style: MdStyleRef,
    runs: Vec<Run>,
    heading_level: Option<u8>,
}

impl ParagraphBuilder {
    fn new(style: MdStyleRef) -> Self {
        Self { style, runs: Vec::new(), heading_level: None }
    }

    fn push_text(&mut self, text: &str) {
        self.push_text_with_style(text, self.style.char_shape_id);
    }

    /// Appends text with an explicit character shape (inline-format runs).
    /// Adjacent text with the same shape merges into one run.
    fn push_text_with_style(&mut self, text: &str, char_shape_id: CharShapeIndex) {
        if text.is_empty() {
            return;
        }

        if let Some(last) = self.runs.last_mut() {
            if let RunContent::Text(existing) = &mut last.content {
                if last.char_shape_id == char_shape_id {
                    existing.push_str(text);
                    return;
                }
            }
        }

        self.runs.push(Run::text(text, char_shape_id));
    }

    fn push_run(&mut self, run: Run) {
        self.runs.push(run);
    }

    /// Drops the line ending of the last line, if there is one.
    fn drop_last_line_ending(&mut self) {
        if let Some(Run { content: RunContent::Text(text), .. }) = self.runs.last_mut() {
            if text.ends_with('\n') {
                text.pop();
            }
        }
    }

    fn set_style(&mut self, style: MdStyleRef) {
        self.style = style;
    }

    fn build(mut self) -> Paragraph {
        if self.runs.is_empty() {
            self.runs.push(Run::text("", self.style.char_shape_id));
        }
        let mut para = Paragraph::with_runs(self.runs, self.style.para_shape_id);
        para.heading_level = self.heading_level;
        para.style_ref = Some(self.style.style_ref);

        para
    }
}

/// One cell being read: its finished paragraphs, the paragraph being
/// written, and its spans (1 for a GFM cell).
#[derive(Debug, Clone)]
struct CellBuilder {
    paragraphs: Vec<Vec<Run>>,
    runs: Vec<Run>,
    col_span: u16,
    row_span: u16,
}

/// Where an HTML table's reading stands: the tag it may meet next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HtmlTableAt {
    /// After `<table>`: `<tbody>`.
    Table,
    /// In `<tbody>`: `<tr>` or `</tbody>`.
    Body,
    /// In `<tr>`: `<td>` or `</tr>`.
    Row,
    /// In `<td>`: its content or `</td>`.
    Cell,
    /// After `</tbody>`: `</table>`.
    Done,
}

/// A table being read. A GFM table (`html` is `None`) fills short rows;
/// an HTML table keeps its rows and spans as written, so Core judges them.
#[derive(Debug, Clone)]
struct TableBuilder {
    rows: Vec<Vec<CellBuilder>>,
    current_row: Vec<CellBuilder>,
    current_cell: Option<CellBuilder>,
    row_open: bool,
    /// An HTML table: where it stands, and how many HTML formats were open
    /// when its cell opened (the cell must close them all).
    html: Option<(HtmlTableAt, usize)>,
}

impl TableBuilder {
    fn new() -> Self {
        Self {
            rows: Vec::new(),
            current_row: Vec::new(),
            current_cell: None,
            row_open: false,
            html: None,
        }
    }

    fn start_row(&mut self) {
        self.end_cell();
        self.end_row();
        self.current_row.clear();
        self.row_open = true;
    }

    fn end_row(&mut self) {
        self.end_cell();
        if self.row_open {
            self.rows.push(std::mem::take(&mut self.current_row));
            self.row_open = false;
        }
    }

    fn start_cell(&mut self) {
        self.start_spanned_cell(1, 1);
    }

    fn start_spanned_cell(&mut self, col_span: u16, row_span: u16) {
        self.end_cell();
        self.current_cell =
            Some(CellBuilder { paragraphs: Vec::new(), runs: Vec::new(), col_span, row_span });
    }

    fn end_cell(&mut self) {
        if let Some(mut cell) = self.current_cell.take() {
            cell.paragraphs.push(std::mem::take(&mut cell.runs));
            self.current_row.push(cell);
        }
    }

    /// A `<br>` in the cell: its paragraph ends, the next begins.
    fn break_paragraph(&mut self) {
        if let Some(cell) = self.current_cell.as_mut() {
            cell.paragraphs.push(std::mem::take(&mut cell.runs));
        }
    }

    fn push_text_with_style(&mut self, text: &str, char_shape_id: CharShapeIndex) {
        let Some(cell) = self.current_cell.as_mut().filter(|_| !text.is_empty()) else {
            return;
        };
        if let Some(last) = cell.runs.last_mut() {
            if let RunContent::Text(existing) = &mut last.content {
                if last.char_shape_id == char_shape_id {
                    existing.push_str(text);
                    return;
                }
            }
        }
        cell.runs.push(Run::text(text, char_shape_id));
    }

    fn push_run(&mut self, run: Run) {
        if let Some(cell) = self.current_cell.as_mut() {
            cell.runs.push(run);
        }
    }

    fn is_in_cell(&self) -> bool {
        self.current_cell.is_some()
    }

    fn into_table(mut self, body_style: MdStyleRef, width: HwpUnit) -> MdResult<Table> {
        self.end_row();
        let html = self.html.is_some();
        let mut gfm_cols = None;
        let empty = || CellBuilder {
            paragraphs: vec![Vec::new()],
            runs: Vec::new(),
            col_span: 1,
            row_span: 1,
        };
        if !html {
            if self.rows.is_empty() {
                self.rows.push(vec![empty()]);
            }
            let max_cols = self.rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
            if max_cols > 10_000 {
                return Err(MdError::UnsupportedStructure {
                    detail: format!("table has too many columns: {max_cols}"),
                });
            }
            for row in &mut self.rows {
                row.resize_with(max_cols, empty);
            }
            gfm_cols = Some(max_cols);
        }
        let paragraph = |runs: Vec<Run>| {
            let runs =
                if runs.is_empty() { vec![Run::text("", body_style.char_shape_id)] } else { runs };
            Paragraph::with_runs(runs, body_style.para_shape_id).with_style(body_style.style_ref)
        };
        let mut table = Table::new(
            self.rows
                .into_iter()
                .map(|row| {
                    TableRow::new(
                        row.into_iter()
                            .map(|cell| {
                                let mut out = TableCell::new(
                                    cell.paragraphs.into_iter().map(paragraph).collect(),
                                    HwpUnit::ZERO,
                                );
                                out.col_span = cell.col_span;
                                out.row_span = cell.row_span;
                                out
                            })
                            .collect(),
                    )
                })
                .collect(),
        );
        // Widths are a layout default, an equal share of `width` per
        // column, the fallback per column when `width` has no room, each
        // less if the whole table would not be a width: they change no
        // span, row or cell.
        // 이것을 실패시키는 것: 폭이 없을 때 칸마다 대체 폭 · 열 수로 제한하지 않기
        // (`merged_cells_span_the_fallback_columns`,
        // `many_narrow_columns_keep_a_table_width`).
        let fallback = HwpUnit::from_mm(40.0)?;
        let share = table_columns(&table, gfm_cols)
            .and_then(|cols| i32::try_from(cols).ok())
            .filter(|&c| c > 0)
            .and_then(|c| {
                let column = Some(width / c).filter(|w| w.as_i32() > 0).unwrap_or(fallback);
                HwpUnit::new(column.as_i32().min(HwpUnit::MAX_VALUE / c)).ok()
            });
        for cell in table.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
            cell.width = share
                .and_then(|w| w.as_i32().checked_mul(i32::from(cell.col_span.max(1))))
                .and_then(|w| HwpUnit::new(w).ok())
                .unwrap_or(fallback);
        }
        // Line spacing leaves its room below a line, so the default outer
        // margin puts the next line right under the table while the table
        // sits 8pt below the line above it. 10pt below evens the two out.
        // 이것을 실패시키는 것: 이 여백 삭제(`a_table_keeps_room_below_it`).
        let margin = HwpUnit::new(283)?;
        table.out_margin = Some(TableMargin {
            left: margin,
            right: margin,
            top: margin,
            bottom: HwpUnit::from_pt(10.0)?,
        });
        Ok(table)
    }
}

/// Whitespace HTML layout may hold between tags and at a block's edges:
/// ASCII space, tab and line ends. Any other whitespace is content.
fn layout(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// The columns a table's widths are shared over: a GFM table's are its
/// widest row (`gfm_cols`, every span 1), however large; an HTML table's
/// are its placed grid's, placed only when the area its spans cover is
/// within Core's limit (`None` past it: nothing is allocated per position).
/// 이것을 실패시키는 것: GFM 에도 면적 검사 · HTML 에 면적 검사 없이 배치
/// (`table_columns_check_the_area_of_html_tables_only`, `huge_spans_take_the_fallback_width`).
fn table_columns(table: &Table, gfm_cols: Option<usize>) -> Option<u32> {
    match gfm_cols {
        Some(cols) => u32::try_from(cols).ok(),
        None => (grid::covered_area(table) <= grid::MAX_GRID_POSITIONS)
            .then(|| grid::grid_placements(table).cols),
    }
}

/// 전개된 각주/미주 본문의 총량 상한 (다중 참조 복제 증폭 방어).
const MAX_EXPANDED_NOTE_BYTES: usize = 8 * 1024 * 1024;

/// What one copied paragraph or run counts against
/// [`MAX_EXPANDED_NOTE_BYTES`], about the bytes it takes: a body of many
/// empty paragraphs copied per reference costs its structure, not only its
/// text.
const NOTE_STRUCTURE_COST: usize = 64;

/// 각주/미주 정의의 해석 상태 (소비하지 않고 참조 수만 센다).
#[derive(Debug)]
struct NoteDefinition {
    /// 원문 라벨 (에러 메시지용 — canonical 은 맵 키).
    label: String,
    /// 본문 문단들 (다문단 지원).
    paragraphs: Vec<Paragraph>,
    /// Labels for the empty note controls in this definition.
    pending_notes: Vec<UniCase<String>>,
    detached: Vec<(usize, ParagraphListRef)>,
    /// Strings and structure copied from this unexpanded definition;
    /// reference targets are charged separately at each expansion.
    cost: usize,
}

/// The label and body frame suspended while a note definition is read.
/// The active frame reads note content with the common block handlers.
#[derive(Debug)]
struct DefinitionCapture {
    label: String,
    note_role: &'static str,
    suspended_body: ReadFrame,
}

/// The active paragraph and block builders of one reading context.
#[derive(Debug)]
struct ReadFrame {
    /// Inline-format nesting counters (pulldown-cmark guarantees balanced
    /// start/end tags; counters keep same-tag nesting safe). HTML formats
    /// (`<strong>` … `<sub>`) count here too; their order is checked on
    /// [`Self::html_open`].
    fmt_bold: u32,
    fmt_italic: u32,
    fmt_strike: u32,
    fmt_underline: u32,
    fmt_sup: u32,
    fmt_sub: u32,
    /// HTML formats and links opened and not yet closed, innermost last.
    html_open: Vec<String>,
    pending_link: Option<PendingLink>,
    base_style: MdStyleRef,
    /// Whether discarded content left this definition empty.
    left_out: bool,
    /// The lines of the HTML block being read, read whole at its end.
    html_block: Option<HtmlBlock>,
    paragraphs: Vec<Paragraph>,
    current: Option<ParagraphBuilder>,
    /// The tables being read, innermost last: a GFM table, or HTML tables
    /// nested in a block (read whole within it).
    tables: Vec<TableBuilder>,
    blockquote_depth: usize,
    in_code_block: bool,
    in_item: bool,
    pending_items: Vec<PendingItem>,
    list_stack: Vec<ListState>,
    pending_image: Option<PendingImage>,
    /// Labels in this container's in-order placeholder sequence.
    pending_notes: Vec<UniCase<String>>,
    detached: Vec<(usize, ParagraphListRef)>,
}

impl ReadFrame {
    fn new(base_style: MdStyleRef) -> Self {
        Self {
            base_style,
            pending_link: None,
            html_open: Vec::new(),
            fmt_bold: 0,
            fmt_italic: 0,
            fmt_strike: 0,
            fmt_underline: 0,
            fmt_sup: 0,
            fmt_sub: 0,
            left_out: false,
            html_block: None,
            paragraphs: Vec::new(),
            current: None,
            tables: Vec::new(),
            blockquote_depth: 0,
            in_code_block: false,
            in_item: false,
            pending_items: Vec::new(),
            list_stack: Vec::new(),
            pending_image: None,
            pending_notes: Vec::new(),
            detached: Vec::new(),
        }
    }
}

#[derive(Debug)]
struct DecoderState<'a> {
    frame: ReadFrame,
    mapping: &'a MdMapping,
    /// Style registry the decoder may extend with derived inline-format
    /// character shapes (bold/italic/strikethrough runs).
    registry: &'a mut StyleRegistry,
    event_range: std::ops::Range<usize>,
    /// Cache of derived char shapes: (base shape index, format flags) → index.
    derived_shapes: std::collections::HashMap<(usize, u8), CharShapeIndex>,
    /// A role and the actual input identity and shapes determine one derivation.
    note_styles:
        std::collections::HashMap<(&'static str, &'static str, usize, usize, usize), MdStyleRef>,
    /// 각주/미주 정의 — 키는 파서(UniCase)와 동일한 case-fold canonical.
    note_definitions: std::collections::HashMap<UniCase<String>, NoteDefinition>,
    /// 정의 수집 모드 (Some 이면 활성).
    definition_capture: Option<DefinitionCapture>,
    /// builtin "각주" 스타일 (없으면 body 폴백).
    footnote_style: MdStyleRef,
    /// builtin "미주" 스타일 (없으면 body 폴백).
    endnote_style: MdStyleRef,
    /// List kinds (kind, task) already reported as undefined by the template.
    missing_lists: Vec<(ListItemKind, bool)>,
    /// Whether a numbered list already took the template's numbering: every
    /// later one takes a copy.
    numbering_taken: bool,
    /// Numbering copies made, at most [`MAX_NUMBERING_GROUPS`].
    numbering_copies: usize,
    /// Numberings reported as not shown as they number, whatever the cause
    /// (past the copies, a level referring to a shallower one): once each.
    numbering_reported: std::collections::HashSet<hwpforge_foundation::NumberingIndex>,
    /// A failure met where the event handlers return no result (a numbering
    /// group that could not be made), returned after the event.
    failure: Option<MdError>,
    section_breaks: Vec<usize>,
    nested_detached: Vec<(usize, String, ParagraphListRef)>,
    warnings: Vec<MdWarning>,
}

#[derive(Debug)]
struct DecodeOutput {
    paragraphs: Vec<Paragraph>,
    section_breaks: Vec<usize>,
    warnings: Vec<MdWarning>,
    detached: Vec<(usize, ParagraphListRef)>,
    nested_detached: Vec<(usize, String, ParagraphListRef)>,
}

impl<'a> DecoderState<'a> {
    fn new(mapping: &'a MdMapping, registry: &'a mut StyleRegistry) -> Self {
        let footnote_style = mapping.footnote;
        let endnote_style = mapping.endnote;
        Self {
            frame: ReadFrame::new(mapping.body),
            mapping,
            registry,
            note_definitions: std::collections::HashMap::new(),
            definition_capture: None,
            footnote_style,
            endnote_style,
            event_range: 0..0,
            derived_shapes: std::collections::HashMap::new(),
            note_styles: std::collections::HashMap::new(),
            missing_lists: Vec::new(),

            numbering_taken: false,
            numbering_copies: 0,
            numbering_reported: std::collections::HashSet::new(),
            failure: None,
            section_breaks: Vec::new(),
            nested_detached: Vec::new(),
            warnings: Vec::new(),
        }
    }

    fn decode_markdown(&mut self, content: &str, origin: usize) -> MdResult<()> {
        let parser = Parser::new_ext(content, crate::encoder::md_options());
        for (event, range) in parser.into_offset_iter() {
            self.event_range = origin + range.start..origin + range.end;
            self.handle_event(event)?;
            if let Some(failure) = self.failure.take() {
                return Err(failure);
            }
        }
        Ok(())
    }

    fn finish(mut self) -> MdResult<DecodeOutput> {
        if self.definition_capture.is_some() {
            return Err(MdError::UnsupportedStructure {
                detail: "footnote definition was not properly closed".to_string(),
            });
        }

        if !self.frame.tables.is_empty() {
            return Err(MdError::UnsupportedStructure {
                detail: "table was not properly closed".to_string(),
            });
        }

        self.finalize_paragraph();
        if self.frame.paragraphs.is_empty() {
            self.frame.paragraphs.push(ParagraphBuilder::new(self.mapping.body).build());
        }
        self.resolve_notes()?;
        Ok(DecodeOutput {
            paragraphs: self.frame.paragraphs,
            section_breaks: self.section_breaks,
            warnings: self.warnings,
            detached: self.frame.detached,
            nested_detached: self.nested_detached,
        })
    }

    /// A안 resolve — 빈 각주/미주 컨트롤을 참조 순서대로 정의 본문으로 채운다.
    ///
    /// 순회는 **소스 순서 보장 전용 in-order run walk** 다: run 을 순서대로
    /// 걷고 `Table` run 을 만나면 그 자리에서 셀 문단을 재귀한다. 기존
    /// `walk_paragraphs_mut` 는 문단을 먼저 방문(`f(self)` 후 run 재귀)해
    /// `[표, 컨트롤]` 순서 문단에서 소스 순서와 어긋날 수 있어 쓰지 않는다.
    /// 이 보장의 계약 범위는 MD 디코더가 생성 가능한 형상이다: 본문 문단,
    /// GFM 표 셀, HTML 표 셀(병합 칸 포함)과 칸 안에 중첩된 HTML 표의 셀.
    fn resolve_notes(&mut self) -> MdResult<()> {
        let mut resolver = notes::Resolver::new(&self.note_definitions);
        resolver.walk(&mut self.frame.paragraphs, &self.frame.pending_notes)?;
        resolver.check_orphans()?;
        self.nested_detached = resolver.detached;
        Ok(())
    }

    fn handle_event(&mut self, event: Event<'_>) -> MdResult<()> {
        // HTML takes one path in every context (body, list item, quote,
        // table cell, note definition): an inline tag at a time, or a block
        // of lines read whole at its end.
        // 이것을 실패시키는 것: 정의 수집 앞에서 HTML 을 가로채지 않기
        // (`note_definition_reads_a_leading_comment_block`).
        let event = match event {
            Event::InlineHtml(html) => {
                return self
                    .read_html(&html, HtmlSource::Inline(self.event_range.clone()))
                    .map(|_| ())
            }
            Event::Start(Tag::HtmlBlock) => {
                self.frame.html_block = Some(HtmlBlock::default());
                return Ok(());
            }
            Event::Html(html) => {
                self.frame
                    .html_block
                    .get_or_insert_with(HtmlBlock::default)
                    .push(&html, self.event_range.clone());
                return Ok(());
            }
            Event::End(TagEnd::HtmlBlock) => return self.end_html_block(),
            other => other,
        };
        match event {
            Event::Start(tag) => self.start_tag(tag)?,
            Event::End(tag_end) => self.end_tag(tag_end)?,
            Event::Text(text) => self.push_text(text.as_ref())?,
            Event::Code(code) => self.push_inline_code(code.as_ref())?,
            Event::InlineMath(math) | Event::DisplayMath(math) => self.push_text(math.as_ref())?,
            // Taken above.
            Event::Html(_) | Event::InlineHtml(_) => {}
            Event::FootnoteReference(label) => {
                self.handle_footnote_reference(label.as_ref(), self.event_range.clone())?
            }
            Event::SoftBreak => self.push_soft_break()?,
            Event::HardBreak => self.push_hard_break()?,
            Event::Rule => self.push_rule(),
            Event::TaskListMarker(checked) => self.mark_task_list_item(checked),
        }

        Ok(())
    }

    fn start_tag(&mut self, tag: Tag<'_>) -> MdResult<()> {
        match tag {
            Tag::Paragraph => self.start_paragraph_tag(),
            Tag::Heading { level, .. } => self.start_heading_tag(level),
            Tag::BlockQuote(_) => self.start_blockquote_tag(),
            Tag::CodeBlock(_) => self.start_code_block_tag(),
            Tag::List(start) => self.start_list_tag(start),
            Tag::Item => self.start_item_tag(),
            Tag::Table(_) => self.start_table_tag(),
            // pulldown-cmark emits the GFM header row's cells inside `TableHead`
            // (not `TableRow`). Treat it as a row so the header cells are
            // captured as table row 0 (Core/HWPX render row 0 as the header).
            Tag::TableHead => self.start_table_row_tag(),
            Tag::TableRow => self.start_table_row_tag(),
            Tag::TableCell => self.start_table_cell_tag(),
            Tag::Link { dest_url, .. } => {
                self.start_link_tag(&dest_url, self.event_range.clone())?
            }
            Tag::Image { dest_url, .. } => self.start_image_tag(&dest_url),
            Tag::Strong => self.frame.fmt_bold += 1,
            Tag::Emphasis => self.frame.fmt_italic += 1,
            Tag::Strikethrough => self.frame.fmt_strike += 1,
            // Taken in `handle_event`.
            Tag::HtmlBlock => {}
            Tag::Superscript | Tag::Subscript => {}
            Tag::FootnoteDefinition(label) => self.start_footnote_definition(label.as_ref())?,
            Tag::DefinitionList => return Err(unsupported_markdown_feature("definition list")),
            Tag::DefinitionListTitle => {
                return Err(unsupported_markdown_feature("definition list title"));
            }
            Tag::DefinitionListDefinition => {
                return Err(unsupported_markdown_feature("definition list definition"));
            }
            Tag::MetadataBlock(_) => return Err(unsupported_markdown_feature("metadata block")),
        }
        Ok(())
    }

    fn end_tag(&mut self, tag_end: TagEnd) -> MdResult<()> {
        match tag_end {
            TagEnd::Heading(_) => {
                self.html_closed()?;
                self.finalize_paragraph();
            }
            // An item's first paragraph that held nothing (an empty inline
            // tag) is still its first paragraph: its head, empty, is written
            // here, so the next paragraph stays a continuation.
            // 이것을 실패시키는 것: 여기서 `finalize_paragraph` 만(`contentless_first_paragraph_is_an_empty_head`).
            TagEnd::Paragraph => {
                self.html_closed()?;
                self.open_item_head();
            }
            TagEnd::BlockQuote(_) => self.end_blockquote_tag(),
            TagEnd::CodeBlock => self.end_code_block_tag(),
            TagEnd::List(_) => self.end_list_tag(),
            TagEnd::Item => {
                self.html_closed()?;
                self.end_item_tag();
            }
            TagEnd::Table => self.finalize_table()?,
            TagEnd::TableHead => self.end_table_row_tag(),
            TagEnd::TableRow => self.end_table_row_tag(),
            TagEnd::TableCell => {
                self.html_closed()?;
                self.end_table_cell_tag();
            }
            TagEnd::Link => self.end_link_tag(),
            TagEnd::Image => self.end_image_tag()?,
            TagEnd::Strong => self.frame.fmt_bold = self.frame.fmt_bold.saturating_sub(1),
            TagEnd::Emphasis => self.frame.fmt_italic = self.frame.fmt_italic.saturating_sub(1),
            TagEnd::Strikethrough => {
                self.frame.fmt_strike = self.frame.fmt_strike.saturating_sub(1)
            }
            // Taken in `handle_event`.
            TagEnd::HtmlBlock => {}
            TagEnd::Superscript | TagEnd::Subscript => {}
            TagEnd::FootnoteDefinition => {
                if self.definition_capture.is_none() {
                    return Err(unsupported_markdown_feature("unbalanced footnote definition end"));
                }
                self.html_closed()?;
                self.finish_footnote_definition()?;
            }
            TagEnd::DefinitionList => return Err(unsupported_markdown_feature("definition list")),
            TagEnd::DefinitionListTitle => {
                return Err(unsupported_markdown_feature("definition list title"));
            }
            TagEnd::DefinitionListDefinition => {
                return Err(unsupported_markdown_feature("definition list definition"));
            }
            TagEnd::MetadataBlock(_) => return Err(unsupported_markdown_feature("metadata block")),
        }

        Ok(())
    }

    /// The end of an HTML block: its lines read as one fragment, which must
    /// close what it opens; its text is a paragraph of its own, in the
    /// note definition being read or in the body.
    fn end_html_block(&mut self) -> MdResult<()> {
        let block = self.frame.html_block.take().unwrap_or_default();
        let before = self.frame.paragraphs.len();
        let omitted = self.read_html(&block.text, HtmlSource::Block(&block.fragments))?;
        self.html_closed()?;
        self.open_item_head();
        if self.definition_capture.is_some()
            && omitted
            && before > 0
            && self.frame.paragraphs.len() == before
        {
            self.frame.paragraphs.push(ParagraphBuilder::new(self.frame.base_style).build());
        }
        Ok(())
    }

    /// Reads the encoder's HTML schema plus discarded ordinary comments: formats,
    /// `<br>`, `<a href>`, `<img src alt>`, comments and tables
    /// ([`Self::html_table_tag`]). Anything else is raw HTML and
    /// fails. The same schema is accepted inside note definitions.
    /// In a table cell `<br>` ends the cell's paragraph (in a
    /// link, it is the link text's line break).
    ///
    /// Text (only a block has any) is read as a paragraph's: a raw line end
    /// is a soft break, a space, the line's surrounding spaces dropped; one
    /// written `&#10;` is content. Raw whitespace before the first content
    /// and after the last is left out; whitespace between content is kept,
    /// written before the next text or the next tag that opens or closes,
    /// so it takes the formats open where it stood.
    /// 이것을 실패시키는 것: 표 문법 검사 생략 · 셀 안 `<br>` 받기 ·
    /// 앞 공백 넣기 · 내용 사이 공백 버리기 · 줄 끝을 글로 넣기 · `&#10;` 를 줄 끝으로 읽기
    /// (`html_*` 시험들).
    fn read_html(&mut self, html: &str, source: HtmlSource<'_>) -> MdResult<bool> {
        let raw_html = || unsupported_markdown_feature("raw HTML");
        let tokens = guard::read_tokens(html.trim_end_matches(layout)).ok_or_else(raw_html)?;
        let in_note = self.definition_capture.is_some();
        let tables = self.frame.tables.len();
        // Where the last content is: whitespace after it is left out.
        let last = tokens.iter().rposition(|(t, _)| match t {
            guard::Token::Text(raw) => !raw.trim_matches(layout).is_empty(),
            guard::Token::Open { name, .. } => matches!(*name, "br" | "img"),
            _ => false,
        });
        let mut omitted = false;
        let mut started = false;
        let mut space = String::new();
        for (i, (token, relative)) in tokens.into_iter().enumerate() {
            let structure = matches!(
                token,
                guard::Token::Open { name: "table" | "tbody" | "tr" | "td", .. }
                    | guard::Token::Close("table" | "tbody" | "tr" | "td")
            );
            let tag = !matches!(token, guard::Token::Text(_) | guard::Token::Comment(_));
            if structure {
                // A table starts and ends a paragraph: whitespace held back
                // before it does not go into its first cell, and text after
                // it in the same block leaves out its leading layout
                // whitespace.
                // 이것을 실패시키는 것: 보류 공백 지우기 삭제 · 되돌리기 삭제
                // (`html_block_text_keeps_its_spaces`).
                space.clear();
                started = false;
            } else if tag && last.is_some_and(|last| i <= last) {
                self.push_html_text(&std::mem::take(&mut space))?;
            }
            // An HTML table is read with the tag names. Outside its cells
            // only its structure and the layout whitespace between tags may
            // stand; a cell's text is read as a paragraph's.
            // 이것을 실패시키는 것: 칸 밖 글·주석·인라인 태그 받기
            // (`html_table_grammar_is_the_encoders`).
            let at = self.frame.tables.last().and_then(|t| t.html).map(|(at, _)| at);
            let outside_cells = at.is_some() && at != Some(HtmlTableAt::Cell);
            match &token {
                guard::Token::Open {
                    name: name @ ("table" | "tbody" | "tr" | "td"),
                    attributes,
                } => {
                    self.html_table_tag(name, true, attributes, true)?;
                    continue;
                }
                guard::Token::Close(name @ ("table" | "tbody" | "tr" | "td")) => {
                    self.html_table_tag(name, false, &[], true)?;
                    continue;
                }
                guard::Token::Text(raw) if outside_cells => {
                    if !raw.trim_matches(layout).is_empty() {
                        return Err(raw_html());
                    }
                    continue;
                }
                _ if outside_cells => return Err(raw_html()),
                _ => {}
            }
            match token {
                guard::Token::Text(raw) => {
                    // What is layout and what is content, in one place: a
                    // raw line end is a soft break, folded with the layout
                    // whitespace around it into one space. A cell's text is
                    // content as written, its edges too: the encoder writes
                    // a cell's text right after `<td>` and up to `</td>`.
                    // A block's text is a paragraph's: layout whitespace
                    // before its first content and after its last is left
                    // out, whitespace between content kept. Layout
                    // whitespace is ASCII (space, tab, line ends): a no-break
                    // space or a `&#10;` is content.
                    // 이것을 실패시키는 것: 칸 글의 가장자리 공백 버리기 · 유니코드 공백을 레이아웃으로
                    // (`html_cell_text_keeps_its_spaces`, `html_block_text_keeps_its_spaces`).
                    let mut text = String::new();
                    for (n, line) in raw.split('\n').enumerate() {
                        if n > 0 {
                            text.truncate(text.trim_end_matches(layout).len());
                            text.push(' ');
                        }
                        text.push_str(if n > 0 { line.trim_start_matches(layout) } else { line });
                    }
                    if at == Some(HtmlTableAt::Cell) {
                        let ranges = cell_note_ranges(raw)
                            .into_iter()
                            .map(|r| {
                                let relative = relative.start + r.start..relative.start + r.end;
                                match &source {
                                    HtmlSource::Inline(event) => {
                                        event.start + relative.start..event.start + relative.end
                                    }
                                    HtmlSource::Block(_) => source.original(&relative),
                                }
                            })
                            .collect::<Vec<_>>();
                        self.push_cell_text(&text, &ranges)?;
                        started = true;
                        continue;
                    }
                    let core = text.trim_matches(layout);
                    if core.is_empty() {
                        if started {
                            space.push_str(&text);
                        }
                        continue;
                    }
                    if started {
                        space.push_str(&text[..text.len() - text.trim_start_matches(layout).len()]);
                    }
                    self.push_html_text(&std::mem::take(&mut space))?;
                    self.push_html_text(&guard::unescape(core))?;
                    space.push_str(&text[text.trim_end_matches(layout).len()..]);
                    started = true;
                }
                guard::Token::Comment(guard::Comment::Ordinary) => {
                    omitted = true;
                    self.warnings.push(MdWarning::RepresentationLost {
                        kind: "html_comment",
                        reason: "comment_discarded",
                        paths: vec![],
                        range: Some(source.original(&relative)),
                    });
                    if self.definition_capture.is_some() {
                        self.frame.left_out = true;
                    }
                }
                guard::Token::Comment(guard::Comment::Section) => {
                    if in_note || self.is_in_table_cell() || !self.frame.html_open.is_empty() {
                        return Err(raw_html());
                    }
                    self.push_section_marker();
                }
                guard::Token::Comment(kind @ (guard::Comment::Chart | guard::Comment::Memo)) => {
                    omitted = true;
                    let kind = if kind == guard::Comment::Chart { "chart" } else { "memo" };
                    self.warnings.push(MdWarning::ContentLost { kind });
                    if self.definition_capture.is_some() {
                        self.frame.left_out = true;
                    }
                }
                guard::Token::Open { name: "br", .. } => {
                    match self.frame.tables.last_mut() {
                        Some(table) if self.frame.pending_link.is_none() && table.is_in_cell() => {
                            table.break_paragraph();
                        }
                        _ => self.push_html_text("\n")?,
                    }
                    started = true;
                }
                guard::Token::Open { name: "a", attributes } => {
                    let href = attributes.iter().find(|(n, _)| *n == "href");
                    let Some((_, href)) = href else { return Err(raw_html()) };
                    self.start_link_tag(href, source.original(&relative))?;
                    self.frame.html_open.push("a".into());
                }
                guard::Token::Open { name: "img", attributes } => {
                    let value = |key| attributes.iter().find(|(n, _)| *n == key).map(|(_, v)| v);
                    let Some(src) = value("src").filter(|_| self.frame.pending_image.is_none())
                    else {
                        return Err(raw_html());
                    };
                    self.start_image_tag(src);
                    self.push_text(value("alt").map_or("", String::as_str))?;
                    self.end_image_tag()?;
                    started = true;
                }
                guard::Token::Open { name, .. } => {
                    *self.html_format(name).ok_or_else(raw_html)? += 1;
                    if self.frame.fmt_sup > 0 && self.frame.fmt_sub > 0 {
                        return Err(MdError::UnsupportedStructure {
                            detail: "superscript and subscript at once".to_string(),
                        });
                    }
                    self.frame.html_open.push(name.to_string());
                }
                guard::Token::Close(name) => {
                    if self.frame.html_open.pop().as_deref() != Some(name) {
                        return Err(MdError::UnsupportedStructure {
                            detail: format!("HTML </{name}> does not close the innermost open tag"),
                        });
                    }
                    if name == "a" {
                        self.end_link_tag();
                    } else {
                        let count = self.html_format(name).ok_or_else(raw_html)?;
                        *count -= 1;
                    }
                }
            }
        }
        // A table is read within the HTML it opened in, so its text is
        // never Markdown (an inline `<table>` is one tag: it fails here).
        if self.frame.tables.len() > tables {
            return Err(MdError::UnsupportedStructure {
                detail: "HTML table is not closed".to_string(),
            });
        }
        Ok(omitted)
    }

    /// One HTML table tag, in the order the encoder writes them:
    /// `<table><tbody>` then `<tr>` rows of `<td>` cells, `</tbody></table>`;
    /// a `<table>` opens at the top or in an HTML cell, never in a GFM
    /// cell, at most
    /// [`crate::lossless_grammar::MAX_NESTING_DEPTH`] tables deep. A cell
    /// closes the HTML formats it opened. Rows and cells are kept as
    /// written, none added: whether the table holds is Core's to judge.
    /// 이것을 실패시키는 것: 순서 검사 하나씩 삭제 · 깊이 검사 삭제 · 칸의 서식 닫힘 검사 삭제
    /// (`html_table_grammar_is_the_encoders`, `html_tables_nest_32_deep`).
    fn html_table_tag(
        &mut self,
        name: &str,
        open: bool,
        attributes: &[(&str, String)],
        allowed: bool,
    ) -> MdResult<()> {
        use HtmlTableAt::{Body, Cell, Done, Row, Table as Start};
        let raw_html = || unsupported_markdown_feature(&format!("raw HTML <{name}> here"));
        let at = self.frame.tables.last().and_then(|t| t.html).map(|(at, _)| at);
        let set = |me: &mut Self, at: HtmlTableAt| {
            if let Some(table) = me.frame.tables.last_mut() {
                table.html = table.html.map(|(_, open)| (at, open));
            }
        };
        match (name, open, at) {
            ("table", true, None) if allowed && !self.is_in_table_cell() => {
                self.open_item_head();
            }
            ("table", true, Some(Cell)) => {}
            ("tbody", true, Some(Start)) => set(self, Body),
            ("tr", true, Some(Body)) => {
                set(self, Row);
                self.frame.tables.last_mut().expect("html table").start_row();
            }
            ("td", true, Some(Row)) => {
                let span = |key| match attributes.iter().find(|(n, _)| *n == key) {
                    None => Some(1),
                    Some((_, v)) => v
                        .bytes()
                        .all(|b| b.is_ascii_digit())
                        .then(|| v.parse::<u16>().ok())
                        .flatten()
                        .filter(|&n| n > 0),
                };
                let (Some(cols), Some(rows)) = (span("colspan"), span("rowspan")) else {
                    return Err(raw_html());
                };
                let formats = self.frame.html_open.len();
                let table = self.frame.tables.last_mut().expect("html table");
                table.html = Some((Cell, formats));
                table.start_spanned_cell(cols, rows);
            }
            ("td", false, Some(Cell)) => {
                let formats = self.frame.tables.last().and_then(|t| t.html).map_or(0, |(_, n)| n);
                if self.frame.html_open.len() != formats {
                    return Err(MdError::UnsupportedStructure {
                        detail: "HTML formats left open at the cell's end".to_string(),
                    });
                }
                set(self, Row);
                self.frame.tables.last_mut().expect("html table").end_cell();
            }
            ("tr", false, Some(Row)) => {
                set(self, Body);
                self.frame.tables.last_mut().expect("html table").end_row();
            }
            ("tbody", false, Some(Body)) => set(self, Done),
            ("table", false, Some(Done)) => {
                let builder = self.frame.tables.pop().expect("html table");
                if self.frame.tables.last().is_some_and(|t| t.html.is_some()) {
                    let width = self.mapping.page_settings.printable_width();
                    let table = builder.into_table(self.mapping.body, width)?;
                    let char_shape_id = self.current_char_shape_id();
                    self.push_run_to_active_context(Run::table(table, char_shape_id));
                } else {
                    self.push_table_paragraph(builder)?;
                }
                return Ok(());
            }
            _ => return Err(raw_html()),
        }
        if name == "table" {
            let depth = self.frame.tables.iter().filter(|t| t.html.is_some()).count() + 1;
            if depth > crate::lossless_grammar::MAX_NESTING_DEPTH {
                return Err(MdError::UnsupportedStructure {
                    detail: format!(
                        "HTML tables nested deeper than {}",
                        crate::lossless_grammar::MAX_NESTING_DEPTH
                    ),
                });
            }
            let mut table = TableBuilder::new();
            table.html = Some((Start, 0));
            self.frame.tables.push(table);
        }
        Ok(())
    }

    /// Text of an HTML cell, raw: a `[^label]` in it is a note reference
    /// (the encoder writes every `[` of document text there as `&#91;`, so
    /// a raw one is its own reference), the rest text decoded once.
    /// 이것을 실패시키는 것: 칸 글의 각주 참조를 글로 넣기 · 엔티티 복원 뒤에 참조 찾기
    /// (`html_cell_notes_read_back`).
    fn push_cell_text(&mut self, raw: &str, ranges: &[std::ops::Range<usize>]) -> MdResult<()> {
        let mut text = 0;
        let marks = cell_note_ranges(raw);
        if marks.len() != ranges.len() {
            return Err(MdError::UnsupportedStructure {
                detail: "HTML cell note reference ranges do not match text".into(),
            });
        }
        for (mark, original) in marks.into_iter().zip(ranges) {
            self.push_text(&guard::unescape(&raw[text..mark.start]))?;
            self.handle_footnote_reference(&raw[mark.start + 2..mark.end - 1], original.clone())?;
            text = mark.end;
        }
        self.push_text(&guard::unescape(&raw[text..]))
    }

    /// The counter of an HTML format tag; `None` for any other tag.
    fn html_format(&mut self, name: &str) -> Option<&mut u32> {
        Some(match name {
            "strong" => &mut self.frame.fmt_bold,
            "em" => &mut self.frame.fmt_italic,
            "del" => &mut self.frame.fmt_strike,
            "u" => &mut self.frame.fmt_underline,
            "sup" => &mut self.frame.fmt_sup,
            "sub" => &mut self.frame.fmt_sub,
            _ => return None,
        })
    }

    /// Text from HTML (a `<br>` too) into the note definition being read,
    /// or where Markdown text goes.
    fn push_html_text(&mut self, text: &str) -> MdResult<()> {
        if text.is_empty() {
            Ok(())
        } else {
            self.push_text(text)
        }
    }

    /// Fails when an HTML format or link is still open where its paragraph,
    /// item, cell or block ends: it must not run on into the next one.
    /// 이것을 실패시키는 것: 이 검사 삭제(`html_formats_must_close_in_their_paragraph`).
    fn html_closed(&self) -> MdResult<()> {
        match self.frame.html_open.last() {
            Some(tag) => {
                Err(MdError::UnsupportedStructure { detail: format!("HTML <{tag}> is not closed") })
            }
            None => Ok(()),
        }
    }

    /// 각주/미주 참조 — 빈 컨트롤을 참조 지점에 꽂고 라벨을 순서 큐에 기록한다
    /// (A안 — 본문은 문서 빌드 완료 후 resolve 단계에서 채운다).
    fn handle_footnote_reference(
        &mut self,
        label: &str,
        range: std::ops::Range<usize>,
    ) -> MdResult<()> {
        let canonical = UniCase::new(label.to_string());
        let control = if is_endnote_label(&canonical) {
            Control::endnote(Vec::new())
        } else {
            Control::footnote(Vec::new())
        };
        self.frame.pending_notes.push(canonical);
        if self.definition_capture.is_some() {
            self.warnings.push(MdWarning::PlacementIncompatible {
                construct: "nested_note",
                path: None,
                range: Some(range),
            });
        }
        let char_shape_id = self.current_char_shape_id();
        self.push_run_to_active_context(Run::control(control, char_shape_id));
        Ok(())
    }

    /// 정의 수집 모드 진입 (`[^label]:` 블록 시작).
    fn start_footnote_definition(&mut self, label: &str) -> MdResult<()> {
        if self.definition_capture.is_some() {
            return Err(unsupported_markdown_feature("nested footnote definition declaration"));
        }
        let canonical = UniCase::new(label.to_string());
        if self.note_definitions.contains_key(&canonical) {
            return Err(MdError::DuplicateNoteDefinition { label: label.to_string() });
        }
        let style =
            if is_endnote_label(&canonical) { self.endnote_style } else { self.footnote_style };
        let suspended_body = std::mem::replace(&mut self.frame, ReadFrame::new(style));
        self.definition_capture = Some(DefinitionCapture {
            label: label.to_string(),
            note_role: if is_endnote_label(&canonical) { "endnote" } else { "footnote" },
            suspended_body,
        });
        Ok(())
    }

    /// 정의 수집 종료 — 빈 정의 거부 후 등록.
    fn finish_footnote_definition(&mut self) -> MdResult<()> {
        if !self.frame.tables.is_empty() {
            return Err(unsupported_markdown_feature("unclosed table in footnote definition"));
        }
        self.finalize_paragraph();
        let capture = self.definition_capture.take().expect("capture active");
        let mut frame = std::mem::replace(&mut self.frame, capture.suspended_body);
        let has_content = frame.paragraphs.iter().any(|p| {
            p.runs
                .iter()
                .filter_map(|r| r.content.plain_text())
                .any(|text| text.chars().any(|c| !c.is_whitespace()))
                || p.runs.iter().any(|run| {
                    matches!(
                        run.content,
                        RunContent::Control(_) | RunContent::Table(_) | RunContent::Image(_)
                    )
                })
        });
        // A body with no text left after discarding comments is kept
        // as it is (the paragraphs it has, empty ones too; one empty
        // paragraph if it has none): the note stays, its loss reported. A
        // body written empty is still an error.
        // 이것을 실패시키는 것: 생략으로 빈 본문도 오류로 · 빈 문단 없이 보존
        // (`comment_only_notes_read_back`).
        if !has_content && !frame.left_out {
            return Err(MdError::EmptyNoteDefinition { label: capture.label });
        }
        if frame.paragraphs.is_empty() {
            frame.paragraphs.push(ParagraphBuilder::new(frame.base_style).build());
        }
        // 이것을 실패시키는 것: 글 바이트만 세기(`empty_note_paragraphs_count_against_the_budget`).
        let cost = notes::cost(&frame.paragraphs);
        let canonical = UniCase::new(capture.label.clone());
        self.note_definitions.insert(
            canonical,
            NoteDefinition {
                label: capture.label,
                paragraphs: frame.paragraphs,
                pending_notes: frame.pending_notes,
                detached: frame.detached,
                cost,
            },
        );
        Ok(())
    }

    /// An item's first paragraph is begun by its first content, not here:
    /// a task marker that follows the tag still decides its style.
    /// 이것을 실패시키는 것: 머리 문단을 여기서 만들기(`numbered_lists_are_groups_of_their_own`).
    fn start_paragraph_tag(&mut self) {
        if self.frame.in_item
            && self.frame.pending_items.last().is_some_and(|item| !item.emitted_paragraph)
        {
            return;
        }
        self.ensure_paragraph();
    }

    fn start_heading_tag(&mut self, level: HeadingLevel) {
        self.open_item_head();
        self.note_detached();
        let lvl = level_to_u32(level);
        let style = self.note_style("heading", self.mapping.heading(lvl));
        self.start_paragraph(style);
        if let Some(current) = self.frame.current.as_mut() {
            current.heading_level = Some(lvl as u8);
        }
    }

    fn start_blockquote_tag(&mut self) {
        for (lost, reason) in [
            (self.frame.blockquote_depth > 0, "nesting_flattened"),
            (self.frame.in_item, "container_flattened"),
        ] {
            if lost {
                self.warnings.push(MdWarning::RepresentationLost {
                    kind: "blockquote",
                    reason,
                    paths: vec![],
                    range: Some(self.event_range.clone()),
                });
            }
        }
        self.frame.blockquote_depth += 1;
    }

    /// A code block in a list item is held by the item: its first paragraph
    /// (empty when the code comes first) is written before it, and it takes
    /// the item's code-continuation style.
    /// 이것을 실패시키는 것: 항목 안 코드에 code 스타일(`item_blocks_stay_in_their_item`).
    fn start_code_block_tag(&mut self) {
        self.open_item_head();
        self.frame.in_code_block = true;
        let style = match self.frame.pending_items.last() {
            Some(item) if self.frame.in_item => self.mapping.code_continuation(item.level),
            _ => self.mapping.code,
        };
        let role = if self.frame.in_item { "code_continuation" } else { "code" };
        let style = self.note_style(role, style);
        self.start_paragraph(style);
    }

    /// A list's level is its depth: deeper than 9 is read as 9, reported.
    /// A numbered list starting at anything but 1 keeps that start to
    /// report when its first numbered item ends ([`Self::end_item_tag`]).
    /// 이것을 실패시키는 것: 깊이 경고 삭제(`list_levels_follow_depth`).
    fn start_list_tag(&mut self, start: Option<u64>) {
        self.open_item_head();
        let depth = self.frame.list_stack.len();
        let max = ParagraphListRef::MAX_LEVEL;
        let level = u8::try_from(depth).ok().filter(|&level| level <= max).unwrap_or_else(|| {
            self.warnings.push(MdWarning::ListLevelClamped { requested: depth, supported: max });
            max
        });
        let kind = if start.is_some() { ListItemKind::Number } else { ListItemKind::Bullet };
        let start = start.filter(|&n| n != 1);
        self.frame.list_stack.push(ListState { kind, level, start, group: None });
    }

    fn start_item_tag(&mut self) {
        self.finalize_paragraph();
        self.frame.in_item = true;
        let list = self.frame.list_stack.last().copied().unwrap_or(ListState {
            kind: ListItemKind::Bullet,
            level: 0,
            start: None,
            group: None,
        });
        self.frame.pending_items.push(PendingItem {
            kind: list.kind,
            level: list.level,
            checked: None,
            emitted_paragraph: false,
        });
    }

    fn start_table_tag(&mut self) {
        self.open_item_head();
        self.frame.tables.push(TableBuilder::new());
    }

    fn start_table_row_tag(&mut self) {
        if let Some(table) = self.frame.tables.last_mut() {
            table.start_row();
        }
    }

    fn start_table_cell_tag(&mut self) {
        if let Some(table) = self.frame.tables.last_mut() {
            table.start_cell();
        }
    }

    /// A link inside a link (HTML `<a>` and Markdown either way) fails.
    /// 이것을 실패시키는 것: 이 검사 삭제(`html_link_and_picture_take_the_markdown_paths`).
    fn start_link_tag(&mut self, dest_url: &str, range: std::ops::Range<usize>) -> MdResult<()> {
        if self.frame.pending_link.is_some() {
            return Err(MdError::UnsupportedStructure { detail: "link inside a link".to_string() });
        }
        if !self.is_in_table_cell() {
            self.ensure_paragraph();
        }
        self.frame.pending_link = Some(PendingLink {
            dest_url: encode_pending_link_url(dest_url),
            text: String::new(),
            range,
        });
        Ok(())
    }

    fn start_image_tag(&mut self, dest_url: &str) {
        if !self.is_in_table_cell() {
            self.ensure_paragraph();
        }
        self.frame.pending_image =
            Some(PendingImage { dest_url: dest_url.to_string(), alt: String::new() });
    }

    fn end_blockquote_tag(&mut self) {
        self.frame.blockquote_depth = self.frame.blockquote_depth.saturating_sub(1);
    }

    /// The parser ends a code block's last line with a line ending. A
    /// paragraph ends its own last line, so that one would show as a blank
    /// line under the code; the blank lines the code has are kept.
    /// 이것을 실패시키는 것: 끝 줄바꿈 남기기 · 끝 빈 줄까지 지우기
    /// (`code_block_ends_at_its_last_line`).
    fn end_code_block_tag(&mut self) {
        self.frame.in_code_block = false;
        if let Some(current) = self.frame.current.as_mut() {
            current.drop_last_line_ending();
        }
        self.finalize_paragraph();
    }

    fn end_list_tag(&mut self) {
        self.frame.list_stack.pop();
    }

    /// An item with nothing in it is its first paragraph, empty. A kind of
    /// list the template defines none for is reported once. The first
    /// numbered item of a list starting at anything but 1 reports that it
    /// starts at 1 (what start Hancom shows for a first number is not yet
    /// known); a task item takes no number, so a list of task items alone
    /// reports nothing.
    /// 이것을 실패시키는 것: 경고 중복 검사 삭제(`undefined_list_kinds_are_reported_once`) ·
    /// 시작 경고 삭제 · 체크 항목에도 경고 · 목록마다 한 번 대신 항목마다
    /// (`numbered_list_start_is_reported`).
    fn end_item_tag(&mut self) {
        self.open_item_head();
        if let Some(item) = self.frame.pending_items.pop() {
            if item.kind == ListItemKind::Number && item.checked.is_none() {
                if let Some(requested) =
                    self.frame.list_stack.last_mut().and_then(|l| l.start.take())
                {
                    self.warnings.push(MdWarning::ListStartNormalized { requested, used: 1 });
                }
            }
            let task = item.checked.is_some();
            let kind = if task { ListItemKind::Bullet } else { item.kind };
            if self.mapping.list_item_style(item.kind, item.checked, item.level).is_none()
                && !self.missing_lists.contains(&(kind, task))
            {
                self.missing_lists.push((kind, task));
                self.warnings.push(MdWarning::ListDefinitionMissing { kind, checkable: task });
            }
        }
        self.frame.in_item = !self.frame.pending_items.is_empty();
    }

    fn end_table_row_tag(&mut self) {
        if let Some(table) = self.frame.tables.last_mut() {
            table.end_row();
        }
    }

    fn end_table_cell_tag(&mut self) {
        if let Some(table) = self.frame.tables.last_mut() {
            table.end_cell();
        }
    }

    fn end_link_tag(&mut self) {
        if let Some(link) = self.frame.pending_link.take() {
            let char_shape_id = self.current_char_shape_id();
            if link.dest_url.starts_with('\x00') {
                self.warnings.push(MdWarning::RepresentationLost {
                    kind: "hyperlink",
                    reason: "url_not_allowed",
                    paths: vec![],
                    range: Some(link.range),
                });
                if !link.text.is_empty() {
                    self.push_run_to_active_context(Run::text(link.text, char_shape_id));
                }
            } else {
                self.push_run_to_active_context(Run::control(
                    Control::Hyperlink { text: link.text, url: link.dest_url },
                    char_shape_id,
                ));
            }
        }
    }

    fn end_image_tag(&mut self) -> MdResult<()> {
        if let Some(image) = self.frame.pending_image.take() {
            // `![x]()` names no file: report it as an image that could not be
            // read and leave it out. Only here is an empty path known to be
            // Markdown's own; a Hancom assetless frame (`binaryItemIDRef=""`)
            // reaches Core with the same empty path through the HWPX and
            // lossless readers and is kept everywhere, the asset stage too.
            // 이것을 실패시키는 것: 이 갈래 삭제(빈 틀이 경고 없이 남는다) 또는
            // 경고만 남기고 그림 넣기(`empty_image_target_is_left_out_and_reported`).
            if image.dest_url.is_empty() {
                self.frame.left_out = true;
                self.warnings.push(MdWarning::ImageEmbedSkipped {
                    src: String::new(),
                    reason: crate::embed::ImageEmbedSkipReason::Unreadable,
                });
                return Ok(());
            }
            let format = image_format_from_path(&image.dest_url);
            let image = Image::new(
                image.dest_url,
                HwpUnit::from_mm(50.0)?,
                HwpUnit::from_mm(30.0)?,
                format,
            );
            let char_shape_id = self.current_char_shape_id();
            self.push_run_to_active_context(Run::image(image, char_shape_id));
        }
        Ok(())
    }

    fn push_text(&mut self, text: &str) -> MdResult<()> {
        if let Some(image) = self.frame.pending_image.as_mut() {
            image.alt.push_str(text);
            if let Some(link) = self.frame.pending_link.as_mut() {
                link.text.push_str(text);
            }
            return Ok(());
        }

        if let Some(link) = self.frame.pending_link.as_mut() {
            link.text.push_str(text);
            return Ok(());
        }

        let char_shape_id = self.current_char_shape_id();
        if let Some(table) = self.frame.tables.last_mut() {
            if table.is_in_cell() {
                table.push_text_with_style(text, char_shape_id);
                return Ok(());
            }
        }

        self.with_materialized_paragraph(|current| {
            current.push_text_with_style(text, char_shape_id);
        });

        Ok(())
    }

    fn push_inline_code(&mut self, code: &str) -> MdResult<()> {
        let char_shape_id = self.current_char_shape_id();
        if let Some(table) = self.frame.tables.last_mut() {
            if table.is_in_cell() {
                table.push_text_with_style("`", char_shape_id);
                table.push_text_with_style(code, char_shape_id);
                table.push_text_with_style("`", char_shape_id);
                return Ok(());
            }
        }

        if self.frame.in_code_block {
            return self.push_text(code);
        }

        if let Some(link) = self.frame.pending_link.as_mut() {
            link.text.push_str(code);
            return Ok(());
        }

        self.with_materialized_paragraph(|current| {
            current.push_text_with_style("`", char_shape_id);
            current.push_text_with_style(code, char_shape_id);
            current.push_text_with_style("`", char_shape_id);
        });
        Ok(())
    }

    fn push_soft_break(&mut self) -> MdResult<()> {
        if self.frame.in_code_block {
            self.push_text("\n")
        } else {
            self.push_text(" ")
        }
    }

    fn push_hard_break(&mut self) -> MdResult<()> {
        self.push_text("\n")
    }

    fn push_rule(&mut self) {
        self.open_item_head();
        self.note_detached();
        let mut builder = ParagraphBuilder::new(self.frame.base_style);
        builder.push_text("---");
        self.frame.paragraphs.push(builder.build());
    }

    fn push_section_marker(&mut self) {
        self.finalize_paragraph();
        let split_at = self.frame.paragraphs.len();
        if split_at > 0 && self.section_breaks.last().copied() != Some(split_at) {
            self.section_breaks.push(split_at);
        }
    }

    fn finalize_table(&mut self) -> MdResult<()> {
        let table_builder =
            self.frame.tables.pop().ok_or_else(|| MdError::UnsupportedStructure {
                detail: "table end tag without table start".to_string(),
            })?;

        self.push_table_paragraph(table_builder)
    }

    /// A table read at the top: a paragraph of its own, a continuation of
    /// the list item that holds it. The default placement measures from
    /// the column and ignores the paragraph's margin, so a table in an item
    /// is placed from its paragraph, at the item's text, and is as much
    /// narrower as to end at the right margin like a table in the body.
    /// 이것을 실패시키는 것: 항목 안 표에 body 스타일(`item_blocks_stay_in_their_item`) ·
    /// 기본 배치 · 쪽 폭 그대로 · 본문 표에도 문단 기준(`item_tables_start_at_the_item_text`).
    fn push_table_paragraph(&mut self, builder: TableBuilder) -> MdResult<()> {
        let page_width = self.mapping.page_settings.printable_width();
        let body = self.mapping.body;
        let item = self.frame.pending_items.last().copied().filter(|_| self.frame.in_item);
        let block = item.map_or(body, |item| self.mapping.list_continuation(item.level));
        let role = if self.frame.in_item { "list_continuation" } else { "body" };
        let style = self.note_style(role, block);
        let table = match item {
            Some(item) => {
                let margin = if self.definition_capture.is_some() {
                    self.registry
                        .para_shape(style.para_shape_id)
                        .ok_or_else(|| MdError::UnsupportedStructure {
                            detail: "note table paragraph shape is missing".into(),
                        })?
                        .indent_left
                } else {
                    self.mapping.list_text_margin(item.level)
                };
                let width = page_width - margin;
                let placement = ObjectPlacement::new(
                    ObjectTextWrap::TopAndBottom,
                    ObjectRelativeTo::Para,
                    ObjectRelativeTo::Para,
                )
                .with_flow_with_text(true);
                builder.into_table(body, width)?.with_placement(placement)
            }
            None => builder.into_table(body, page_width)?,
        };
        let paragraph =
            Paragraph::with_runs(vec![Run::table(table, style.char_shape_id)], style.para_shape_id)
                .with_style(style.style_ref);
        self.frame.paragraphs.push(paragraph);
        Ok(())
    }

    fn note_style(&mut self, block_role: &'static str, block: MdStyleRef) -> MdStyleRef {
        let Some(capture) = &self.definition_capture else { return block };
        let key = (
            capture.note_role,
            block_role,
            block.style_ref.get(),
            block.char_shape_id.get(),
            block.para_shape_id.get(),
        );
        if let Some(&cached) = self.note_styles.get(&key) {
            return cached;
        }
        match crate::mapper::derive_note_style(
            self.registry,
            &self.mapping.note_mapping,
            capture.note_role,
            block_role,
            block,
        ) {
            Ok(style) => {
                self.note_styles.insert(key, style);
                style
            }
            Err(error) => {
                self.failure = Some(error);
                block
            }
        }
    }

    fn style_for_context(&mut self) -> MdStyleRef {
        if self.frame.in_item {
            if let Some(item) = self.frame.pending_items.last().copied() {
                if self.frame.in_code_block {
                    let block = self.mapping.code_continuation(item.level);
                    return self.note_style("code_continuation", block);
                }
                return self.item_style(&item, item.emitted_paragraph);
            }
        }
        if self.frame.in_code_block {
            return self.note_style("code", self.mapping.code);
        }
        if self.frame.blockquote_depth > 0 {
            return self.note_style("blockquote", self.mapping.blockquote);
        }
        self.frame.base_style
    }

    fn current_char_shape_id(&mut self) -> CharShapeIndex {
        let base = if self.definition_capture.is_some() && self.is_in_table_cell() {
            self.mapping.body.char_shape_id
        } else if let Some(current) = &self.frame.current {
            current.style.char_shape_id
        } else {
            self.style_for_context().char_shape_id
        };
        self.derived_char_shape(base)
    }

    /// Bitset of active inline formats: bit0 bold, bit1 italic, bit2 strike,
    /// bit3 underline, bit4 superscript, bit5 subscript.
    fn format_flags(&self) -> u8 {
        u8::from(self.frame.fmt_bold > 0)
            | (u8::from(self.frame.fmt_italic > 0) << 1)
            | (u8::from(self.frame.fmt_strike > 0) << 2)
            | (u8::from(self.frame.fmt_underline > 0) << 3)
            | (u8::from(self.frame.fmt_sup > 0) << 4)
            | (u8::from(self.frame.fmt_sub > 0) << 5)
    }

    /// Returns `base` when no inline format is active; otherwise returns a
    /// char shape derived from `base` with the active formats applied,
    /// registering it once per (base, flags) combination.
    fn derived_char_shape(&mut self, base: CharShapeIndex) -> CharShapeIndex {
        let flags = self.format_flags();
        if flags == 0 {
            return base;
        }
        let key = (base.get(), flags);
        if let Some(&cached) = self.derived_shapes.get(&key) {
            return cached;
        }
        let Some(base_shape) = self.registry.char_shape(base) else {
            // Unknown base (defensive): keep the base index rather than
            // fabricating a shape from nothing.
            return base;
        };
        let mut derived = base_shape.clone();
        if flags & 1 != 0 {
            derived.bold = true;
        }
        if flags & 2 != 0 {
            derived.italic = true;
        }
        if flags & 4 != 0 && derived.strikeout_shape == StrikeoutShape::None {
            derived.strikeout_shape = StrikeoutShape::Solid;
        }
        // An underline the base has keeps its shape and colour.
        if flags & 8 != 0 && derived.underline_type == UnderlineType::None {
            derived.underline_type = UnderlineType::Bottom;
        }
        if flags & 16 != 0 {
            derived.vertical_position = VerticalPosition::Superscript;
        }
        if flags & 32 != 0 {
            derived.vertical_position = VerticalPosition::Subscript;
        }
        let idx = CharShapeIndex::new(self.registry.char_shapes.len());
        self.registry.char_shapes.push(derived);
        self.derived_shapes.insert(key, idx);
        idx
    }

    fn is_in_table_cell(&self) -> bool {
        self.frame.tables.last().is_some_and(TableBuilder::is_in_cell)
    }

    fn push_run_to_active_context(&mut self, run: Run) {
        if self.is_in_table_cell() {
            if let Some(table) = self.frame.tables.last_mut() {
                table.push_run(run);
            }
            return;
        }

        self.with_materialized_paragraph(|current| {
            current.push_run(run);
        });
    }

    fn ensure_paragraph(&mut self) {
        if self.frame.current.is_none() {
            let style = if self.frame.in_item {
                self.start_next_item_paragraph()
            } else {
                self.style_for_context()
            };
            self.frame.current = Some(ParagraphBuilder::new(style));
        }
    }

    fn with_materialized_paragraph(&mut self, apply: impl FnOnce(&mut ParagraphBuilder)) {
        self.ensure_paragraph();
        if let Some(current) = self.frame.current.as_mut() {
            apply(current);
        }
    }

    fn start_paragraph(&mut self, style: MdStyleRef) {
        self.finalize_paragraph();
        if self.frame.in_item {
            if let Some(item) = self.frame.pending_items.last_mut() {
                item.emitted_paragraph = true;
            }
        }
        self.frame.current = Some(ParagraphBuilder::new(style));
    }

    fn finalize_paragraph(&mut self) {
        if let Some(link) = self.frame.pending_link.take() {
            self.ensure_paragraph();
            if let Some(current) = self.frame.current.as_mut() {
                current.push_text(&format!("[{}]({})", link.text, link.dest_url));
            }
        }

        if let Some(image) = self.frame.pending_image.take() {
            self.ensure_paragraph();
            if let Some(current) = self.frame.current.as_mut() {
                current.push_text(&format!("![{}]({})", image.alt, image.dest_url));
            }
        }

        if let Some(current) = self.frame.current.take() {
            self.frame.paragraphs.push(current.build());
        }
    }

    /// The style of an item's first paragraph (its kind's at its level, or
    /// the template's plain fallback when it defines no such list), or of
    /// a later one (`continuation`).
    fn item_style(&mut self, item: &PendingItem, continuation: bool) -> MdStyleRef {
        let (role, block) = if continuation {
            ("list_continuation", self.mapping.list_continuation(item.level))
        } else if let Some(block) =
            self.mapping.list_item_style(item.kind, item.checked, item.level)
        {
            ("list_item", block)
        } else {
            ("list_plain", self.mapping.lists.plain_fallback)
        };
        self.note_style(role, block)
    }

    fn start_next_item_paragraph(&mut self) -> MdStyleRef {
        let Some(item) = self.frame.pending_items.last_mut() else {
            return self.mapping.list_item;
        };
        let continuation = std::mem::replace(&mut item.emitted_paragraph, true);
        let item = *item;
        if !continuation && item.kind == ListItemKind::Number && item.checked.is_none() {
            if let Some(group) = self.numbering_group(item.level) {
                return self.note_style("list_item", group[usize::from(item.level)]);
            }
        }
        self.item_style(&item, continuation)
    }

    /// The numbering group of the list being read: given at its first
    /// numbered item's first paragraph, so a list of task items takes none.
    /// The document's first numbered list takes the template's numbering
    /// when it starts as Markdown does (a numbering start of 0, every level
    /// starting at 1); every other list takes a copy of it
    /// ([`restart_markdown_numbering`]), so its numbers start again. A level
    /// text that refers to a shallower level's number counts it in this
    /// group, reported once per group. `None` when the template has no
    /// numbered items.
    /// 이것을 실패시키는 것: 그룹을 목록마다 대신 문서에 하나 · 첫 목록도 복사 · 조상 참조
    /// 보고 삭제(`numbered_lists_are_groups_of_their_own`, `ancestor_number_text_is_reported`).
    fn numbering_group(&mut self, level: u8) -> Option<[MdStyleRef; LIST_LEVELS]> {
        let frame = self.frame.list_stack.len().checked_sub(1)?;
        if let Some(group) = self.frame.list_stack[frame].group {
            return Some(group);
        }
        let base = self.mapping.lists.number_entries?;
        let numbering_id = |registry: &StyleRegistry, entry: &StyleEntry| match registry
            .para_shape(entry.para_shape_id)
            .and_then(|shape| shape.list)
        {
            Some(ParagraphListRef::Number { numbering_id, .. }) => Some(numbering_id),
            _ => None,
        };
        let template = numbering_id(self.registry, &base[0])?;
        let starts_as_markdown = self.registry.numbering(template).is_some_and(|numbering| {
            numbering.start == 0 && numbering.levels.iter().all(|head| head.start == 1)
        });
        let taken = std::mem::replace(&mut self.numbering_taken, true);
        // Past the copies a document may make, a list takes the template's
        // numbering, its numbers continuing from the list before: reported
        // once (the template numbering's id).
        // 이것을 실패시키는 것: 한도 삭제 · 한도 넘어 보고 삭제(`numbering_copies_are_bounded`).
        let over = (taken || !starts_as_markdown) && self.numbering_copies >= MAX_NUMBERING_GROUPS;
        if over {
            self.numbering_lost(template);
        }
        let entries = if (taken || !starts_as_markdown) && !over {
            self.numbering_copies += 1;
            match restart_markdown_numbering(self.registry, &base, 1) {
                Ok(entries) => entries,
                Err(error) => {
                    self.failure = Some(error.into());
                    return None;
                }
            }
        } else {
            base
        };
        let group = entries.map(|entry| MdStyleRef::from_entry(&entry));
        self.frame.list_stack[frame].group = Some(group);
        let id = numbering_id(self.registry, &entries[0])?;
        let refers_up = self
            .registry
            .numbering(id)
            .and_then(|numbering| numbering.levels.get(usize::from(level)))
            .is_some_and(|head| refers_to_shallower(&head.text, level));
        if refers_up {
            self.numbering_lost(id);
        }
        Some(group)
    }

    /// Ends the paragraph being written; an item whose first block is not
    /// a paragraph of its text (a nested list, a table, code, a heading, a
    /// rule, nothing) gets its first paragraph now, empty, so the item's
    /// marker comes before what it holds.
    /// 이것을 실패시키는 것: 빈 머리 쓰지 않기(`empty_items_are_their_first_paragraph`).
    fn open_item_head(&mut self) {
        self.finalize_paragraph();
        if !self.frame.in_item
            || self.frame.pending_items.last().is_none_or(|item| item.emitted_paragraph)
        {
            return;
        }
        let style = self.start_next_item_paragraph();
        self.frame.paragraphs.push(ParagraphBuilder::new(style).build());
    }

    /// Reports a numbering not shown as it numbers, once per numbering
    /// whatever the cause.
    /// 이것을 실패시키는 것: 원인마다 따로 보고(`numbering_copies_are_bounded`).
    fn numbering_lost(&mut self, numbering_id: hwpforge_foundation::NumberingIndex) {
        if self.numbering_reported.insert(numbering_id) {
            self.warnings.push(MdWarning::NumberingPresentationLost { numbering_id });
        }
    }

    /// A heading or a rule in a list item is written as a paragraph of its
    /// own, outside the item (no list item holds a heading or a rule here):
    /// the item's list is reported lost for it
    /// ([`MdWarning::ListSemanticsLost`]). A block quote's paragraphs stay
    /// the item's continuations.
    /// 이것을 실패시키는 것: 이 기록 삭제(`item_heading_and_rule_are_reported_detached`).
    fn note_detached(&mut self) {
        let Some(item) = self.frame.pending_items.last().copied().filter(|_| self.frame.in_item)
        else {
            return;
        };
        // A numbered item's list is its group's.
        let group = self
            .frame
            .list_stack
            .last()
            .and_then(|list| list.group)
            .filter(|_| item.kind == ListItemKind::Number && item.checked.is_none());
        let list = group
            .map(|group| group[usize::from(item.level)])
            .or_else(|| self.mapping.list_item_style(item.kind, item.checked, item.level))
            .and_then(|style| self.registry.para_shape(style.para_shape_id))
            .and_then(|shape| shape.list);
        if let Some(list) = list {
            self.frame.detached.push((self.frame.paragraphs.len(), list));
        }
    }

    /// A task marker makes its item a task item: its first paragraph, being
    /// written or still to come, takes the task style of its state.
    /// 이것을 실패시키는 것: 다음 항목에 체크 남기기(`list_items_take_kind_level_and_state`).
    fn mark_task_list_item(&mut self, checked: bool) {
        let Some(item) = self.frame.pending_items.last_mut() else { return };
        item.checked = Some(checked);
        let item = *item;
        let style = self.item_style(&item, false);
        if let Some(current) = self.frame.current.as_mut() {
            current.set_style(style);
        }
    }
}

/// Whether a numbering level text (`^1.^2`) refers to the number of a
/// level shallower than `level` (0-based; its own is `^{level + 1}`). A
/// level is one character, `^1` to `^9` and `^:` for the tenth, which no
/// level has a shallower one of: `^10` is `^1` and the letter `0`.
/// 이것을 실패시키는 것: 비교를 `<=` 대신 `<` · 숫자를 이어 읽기
/// (`ancestor_number_text_is_reported`, `level_text_refers_by_one_character`).
fn refers_to_shallower(text: &str, level: u8) -> bool {
    text.split('^')
        .skip(1)
        .any(|after| matches!(after.bytes().next(), Some(n @ b'1'..=b'9') if n - b'0' <= level))
}

fn level_to_u32(level: HeadingLevel) -> u32 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn empty_paragraph(style: MdStyleRef) -> Paragraph {
    Paragraph::with_runs(vec![Run::text("", style.char_shape_id)], style.para_shape_id)
        .with_style(style.style_ref)
}

fn default_empty_section() -> Section {
    let paragraph =
        Paragraph::with_runs(vec![Run::text("", CharShapeIndex::new(0))], ParaShapeIndex::new(0));
    Section::with_paragraphs(vec![paragraph], hwpforge_core::PageSettings::a4())
}

/// 미주 라벨 판별 — canonical(case-fold) 기준 `e` + 숫자 1개 이상.
///
/// `e[0-9]+` 는 HwpForge dialect 의 **미주 예약 이름공간**이다:
/// `to-md` 가 미주를 `[^eN]` 으로 방출하는 규약의 역방향. 사용자가 각주
/// 의도로 `[^e1]` 을 쓰면 미주로 정규화된다 (lossy — CHANGELOG 명시).
/// Raw cell references, found before entity decoding or layout normalization.
fn cell_note_ranges(raw: &str) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::new();
    let mut from = 0;
    while let Some(found) = raw[from..].find("[^") {
        let label = from + found + 2;
        let Some(stop) = raw[label..].find(|c: char| c == ']' || c == '[' || c.is_whitespace())
        else {
            break;
        };
        let stop = label + stop;
        if raw[stop..].starts_with(']') && stop > label {
            ranges.push(label - 2..stop + 1);
        }
        from = stop + usize::from(raw[stop..].starts_with(']'));
    }
    ranges
}

fn is_endnote_label(canonical: &UniCase<String>) -> bool {
    // UniCase 비교 기준과 동일하게 fold 된 소문자 형태로 검사한다.
    let folded = canonical.as_ref().to_lowercase();
    let Some(rest) = folded.strip_prefix('e') else { return false };
    !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
}

fn unsupported_markdown_feature(feature: &str) -> MdError {
    MdError::UnsupportedStructure { detail: format!("unsupported markdown feature: {feature}") }
}

/// Reads a file after checking that its size does not exceed [`MAX_MD_FILE_SIZE`].
fn read_checked(path: &Path) -> MdResult<String> {
    let metadata = std::fs::metadata(path)?;
    let size = metadata.len();
    if size > MAX_MD_FILE_SIZE {
        return Err(MdError::FileTooLarge { size, limit: MAX_MD_FILE_SIZE });
    }
    Ok(std::fs::read_to_string(path)?)
}

/// The (section, paragraph) a paragraph at `flat` among `len` lands at
/// once [`split_sections`] splits them at `section_breaks`.
fn section_at(flat: usize, section_breaks: &[usize], len: usize) -> (usize, usize) {
    let (mut start, mut section) = (0, 0);
    for &break_idx in section_breaks {
        if break_idx > start && break_idx <= len {
            if flat < break_idx {
                break;
            }
            section += 1;
            start = break_idx;
        }
    }
    (section, flat - start)
}

fn split_sections(paragraphs: Vec<Paragraph>, section_breaks: &[usize]) -> Vec<Vec<Paragraph>> {
    if paragraphs.is_empty() {
        return Vec::new();
    }

    if section_breaks.is_empty() {
        return vec![paragraphs];
    }

    let mut sections = Vec::new();
    let mut start = 0usize;

    for &break_idx in section_breaks {
        if break_idx > start && break_idx <= paragraphs.len() {
            sections.push(paragraphs[start..break_idx].to_vec());
            start = break_idx;
        }
    }

    if start < paragraphs.len() {
        sections.push(paragraphs[start..].to_vec());
    }

    sections.into_iter().filter(|section| !section.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // 이것을 실패시키는 것: 기본 스타일 준비를 문단마다 지역 셀에 넣거나
    // 파싱 뒤 주석 정의의 완료 검사나 기본 스타일 준비 오류를 무시하기.
    #[test]
    fn note_read_checks_reuse_defaults_and_keep_errors() {
        let check = NoteReadCheck::default();
        assert!(check.defaults.get().is_none());
        for (definition, rejected) in [
            ("[^note]: **TEXT**", false),
            ("[^note]: <u>a\n\n    b</u>", true),
            ("[^note]: ", true),
            ("[^other]: TEXT", true),
            ("[^note]: TEXT", false),
        ] {
            assert_eq!(check.rejects(definition), rejected);
            assert_eq!(
                MdDecoder::decode_with_default(&format!("[^note]\n\n{definition}")).is_err(),
                rejected
            );
            let (_, registry) = check.defaults.get().unwrap().as_ref().unwrap();
            let (_, expected) = resolve_mapping(&builtin_default().unwrap()).unwrap();
            assert_eq!(registry, &expected);
        }
        let failed = NoteReadCheck::default();
        failed.defaults.set(Err(MdError::TemplateResolution { detail: "missing".into() })).unwrap();
        assert!(failed.rejects("[^note]: TEXT"));
    }
    use crate::MdEncoder;
    use hwpforge_blueprint::builtins::builtin_default;
    use hwpforge_core::PageSettings;
    use hwpforge_foundation::{BulletIndex, NumberingIndex};

    // 이것을 실패시키는 것: 반복 주석 역할 파생의 캐시 조회 한 줄 삭제하기.
    #[test]
    fn repeated_note_items_reuse_derived_styles() {
        let (mapping, mut registry) = resolve_mapping(&default_template()).unwrap();
        // A registry may already contain many unrelated paragraph shapes.
        // Keep their creation outside the measurement of note reading.
        let seed = registry.para_shapes[0].clone();
        for i in 0..200_000 {
            let mut shape = seed.clone();
            shape.indent_first_line = HwpUnit::new(10_000 + i).unwrap();
            registry.para_shapes.push(shape);
        }
        let input = format!("R[^a]\n\n[^a]:\n{}", "    - ITEM\n".repeat(40_000));
        let mut state = DecoderState::new(&mapping, &mut registry);
        let started = std::time::Instant::now();
        state.decode_markdown(&input, 0).unwrap();
        assert!(started.elapsed() < std::time::Duration::from_secs(3), "{:?}", started.elapsed());
        let def = &state.note_definitions[&UniCase::new("a".to_string())];
        assert_eq!(def.paragraphs.len(), 40_000);
        assert_eq!(def.paragraphs[0].para_shape_id, def.paragraphs[39_999].para_shape_id);
        assert_eq!(state.note_styles.len(), 1);
    }
    // 이것을 실패시키는 것: 표 칸의 재귀 문자열 비용 또는 표·칸 구조 비용 제외하기.
    #[test]
    fn note_table_cost_includes_cell_strings_and_structure() {
        let (mapping, mut registry) = resolve_mapping(&default_template()).unwrap();
        let mut state = DecoderState::new(&mapping, &mut registry);
        state
            .decode_markdown(
                &format!(
                    "R[^a]\n\n[^a]:\n    <table><tbody><tr><td>{}</td></tr></tbody></table>\n",
                    "x".repeat(100_000)
                ),
                0,
            )
            .unwrap();
        let def = &state.note_definitions[&UniCase::new("a".to_string())];
        assert_eq!(def.cost, 100_384);
        assert_eq!(def.paragraphs.len(), 1);
        let RunContent::Table(table) = &def.paragraphs[0].runs[0].content else { panic!("table") };
        assert_eq!(table.rows.len(), 1);
        assert_eq!(table.rows[0].cells.len(), 1);
        assert_eq!(table.rows[0].cells[0].paragraphs.len(), 1);
        assert_eq!(table.rows[0].cells[0].paragraphs[0].runs.len(), 1);
    }
    // 이것을 실패시키는 것: 파생 실패를 failure에 기록하지 않고 기본 모양으로 계속하기.
    #[test]
    fn note_style_derivation_failures_reach_the_decoder() {
        let (mapping, mut registry) = resolve_mapping(&default_template()).unwrap();
        let mut state = DecoderState::new(&mapping, &mut registry);
        state.start_footnote_definition("a").unwrap();
        let mut block = mapping.heading1;
        block.para_shape_id = ParaShapeIndex::new(usize::MAX);
        state.note_style("heading", block);
        assert!(state.decode_markdown("X", 0).is_err());
    }

    // 이것을 실패시키는 것: 정의 수집 중의 정의 시작 이벤트를 무시하기.
    #[test]
    fn definition_capture_rejects_another_definition_start() {
        let (mapping, mut registry) = resolve_mapping(&default_template()).unwrap();
        let mut state = DecoderState::new(&mapping, &mut registry);
        state.start_footnote_definition("a").unwrap();
        let error =
            state.handle_event(Event::Start(Tag::FootnoteDefinition("b".into()))).unwrap_err();
        assert_eq!(error.code() as u32, 6003);
        assert_eq!(state.definition_capture.as_ref().unwrap().label, "a");
    }

    // 이것을 실패시키는 것: 생략 결과의 문단을 빈 문단 하나로 정규화하기.
    #[test]
    fn discarded_comments_keep_empty_paragraph_costs() {
        for (input, texts, cost) in [
            ("R[^a]\n\n[^a]: <!-- ordinary -->\n", vec![""], 128),
            (
                "R[^a]\n\n[^a]: <!-- ordinary -->\n\n    <br>\n\n    <br>\n\n    <br>\n",
                vec!["\n", "\n", "\n"],
                387,
            ),
        ] {
            let template = default_template();
            let (mapping, mut registry) = resolve_mapping(&template).unwrap();
            let mut state = DecoderState::new(&mapping, &mut registry);
            state.decode_markdown(input, 0).unwrap();
            let definition = &state.note_definitions[&UniCase::new("a".to_string())];
            assert_eq!(
                definition.paragraphs.iter().map(|p| p.text_content()).collect::<Vec<_>>(),
                texts
            );
            assert_eq!(definition.cost, cost);
            assert_eq!(
                state.warnings,
                vec![MdWarning::RepresentationLost {
                    kind: "html_comment",
                    reason: "comment_discarded",
                    paths: vec![],
                    range: Some(13..30)
                }]
            );
        }
    }

    #[test]
    fn a_table_keeps_room_below_it() {
        for md in ["| 가 |\n| -- |\n| 1 |\n", "- 항목\n\n  | 가 |\n  | -- |\n  | 1 |\n"] {
            let decoded = MdDecoder::decode(md, &default_template()).unwrap();
            let mut margins = Vec::new();
            for paragraph in &decoded.document.sections()[0].paragraphs {
                paragraph.for_each_table(|table: &Table| margins.push(table.out_margin));
            }
            let side = HwpUnit::new(283).unwrap();
            let bottom = HwpUnit::from_pt(10.0).unwrap();
            let expected = TableMargin { left: side, right: side, top: side, bottom };
            assert_eq!(margins, [Some(expected)], "{md}");
        }
    }

    fn default_template() -> Template {
        builtin_default().unwrap()
    }

    #[test]
    fn decode_heading_and_body() {
        let template = default_template();
        let (mapping, _) = resolve_mapping(&template).unwrap();
        let markdown = "# Hello\n\nBody text";
        let result = MdDecoder::decode(markdown, &template).unwrap();
        let doc = &result.document;

        assert_eq!(doc.sections().len(), 1);
        let section = &doc.sections()[0];
        assert_eq!(section.paragraphs.len(), 2);
        assert_eq!(section.paragraphs[0].para_shape_id, mapping.heading1.para_shape_id);
        assert_eq!(section.paragraphs[1].para_shape_id, mapping.body.para_shape_id);
        assert_eq!(section.paragraphs[0].text_content(), "Hello");
    }

    #[test]
    fn decode_returns_style_registry() {
        let template = default_template();
        let result = MdDecoder::decode("body text", &template).unwrap();
        assert!(result.style_registry.font_count() > 0);
        assert!(result.style_registry.char_shape_count() > 0);
        assert!(result.style_registry.para_shape_count() > 0);
    }

    #[test]
    fn decode_frontmatter_into_metadata() {
        let template = default_template();
        let markdown = "---\ntitle: My Proposal\nauthor: Kim\ndate: 2026-02-16\n---\n\nBody";
        let result = MdDecoder::decode(markdown, &template).unwrap();

        assert_eq!(result.document.metadata().title.as_deref(), Some("My Proposal"));
        assert_eq!(result.document.metadata().author.as_deref(), Some("Kim"));
        assert_eq!(result.document.metadata().created.as_deref(), Some("2026-02-16"));
    }

    #[test]
    fn decode_table_into_table_run() {
        let template = default_template();
        let markdown = "| A | B |\n|---|---|\n| 1 | 2 |";
        let doc = MdDecoder::decode(markdown, &template).unwrap().document;

        let section = &doc.sections()[0];
        let table_run = section
            .paragraphs
            .iter()
            .flat_map(|p| p.runs.iter())
            .find_map(|run| run.content.as_table())
            .expect("table run");

        assert!(table_run.row_count() >= 1);
        assert_eq!(table_run.col_count(), 2);
    }

    #[test]
    fn decode_link_and_image() {
        let template = default_template();
        let markdown = "[Rust](https://www.rust-lang.org) ![logo](logo.png)";
        let doc = MdDecoder::decode(markdown, &template).unwrap().document;
        let paragraph = &doc.sections()[0].paragraphs[0];

        assert!(paragraph.runs.iter().any(|run| matches!(
            run.content,
            RunContent::Control(ref ctrl)
                if matches!(
                    ctrl.as_ref(),
                    Control::Hyperlink { url, .. } if url == "https://www.rust-lang.org"
                )
        )));

        assert!(paragraph.runs.iter().any(|run| matches!(
            run.content,
            RunContent::Image(ref img) if img.path == "logo.png"
        )));
    }

    #[test]
    fn unsafe_url_emitted_as_plain_text() {
        let template = default_template();
        // javascript: URL must NOT produce a Control::Hyperlink
        let markdown = "[click me](javascript:alert(1))";
        // 이것을 실패시키는 것: 거부 URL 경고의 범위를 0..0으로 바꾸기.
        let decoded = MdDecoder::decode(markdown, &template).unwrap();
        assert_eq!(
            decoded.warnings,
            vec![MdWarning::RepresentationLost {
                kind: "hyperlink",
                reason: "url_not_allowed",
                paths: vec![],
                range: Some(0..31)
            }]
        );
        let doc = decoded.document;
        let paragraph = &doc.sections()[0].paragraphs[0];

        // No hyperlink control should be present
        assert!(!paragraph.runs.iter().any(|run| matches!(
            run.content,
            RunContent::Control(ref ctrl) if matches!(ctrl.as_ref(), Control::Hyperlink { .. })
        )));

        // The link text "click me" should appear as plain text
        assert!(paragraph.runs.iter().any(|run| matches!(
            &run.content,
            RunContent::Text(t) if t == "click me"
        )));
    }

    #[test]
    fn unsafe_data_url_emitted_as_plain_text() {
        let template = default_template();
        let markdown = "[xss](data:text/html,<script>alert(1)</script>)";
        // 이것을 실패시키는 것: 거부 URL 경고의 범위를 0..0으로 바꾸기.
        let decoded = MdDecoder::decode(markdown, &template).unwrap();
        assert_eq!(
            decoded.warnings,
            vec![MdWarning::RepresentationLost {
                kind: "hyperlink",
                reason: "url_not_allowed",
                paths: vec![],
                range: Some(0..47)
            }]
        );
        let doc = decoded.document;
        let paragraph = &doc.sections()[0].paragraphs[0];

        assert!(!paragraph.runs.iter().any(|run| matches!(
            run.content,
            RunContent::Control(ref ctrl) if matches!(ctrl.as_ref(), Control::Hyperlink { .. })
        )));
    }

    #[test]
    fn unsafe_file_url_emitted_as_plain_text() {
        let template = default_template();
        let markdown = "[secret](file:///etc/passwd)";
        // 이것을 실패시키는 것: 거부 URL 경고의 범위를 0..0으로 바꾸기.
        let decoded = MdDecoder::decode(markdown, &template).unwrap();
        assert_eq!(
            decoded.warnings,
            vec![MdWarning::RepresentationLost {
                kind: "hyperlink",
                reason: "url_not_allowed",
                paths: vec![],
                range: Some(0..28)
            }]
        );
        let doc = decoded.document;
        let paragraph = &doc.sections()[0].paragraphs[0];

        // Should NOT produce a Hyperlink control
        assert!(!paragraph.runs.iter().any(|run| matches!(
            run.content,
            RunContent::Control(ref ctrl) if matches!(ctrl.as_ref(), Control::Hyperlink { .. })
        )));
        // Should contain the link text as plain text
        assert!(paragraph.runs.iter().any(|run| matches!(
            &run.content,
            RunContent::Text(t) if t == "secret"
        )));
    }

    #[test]
    fn decode_linked_image_keeps_hyperlink_text() {
        let template = default_template();
        let markdown = "[![logo](logo.png)](https://example.com)";
        let doc = MdDecoder::decode(markdown, &template).unwrap().document;
        let paragraph = &doc.sections()[0].paragraphs[0];

        assert!(paragraph.runs.iter().any(|run| matches!(
            run.content,
            RunContent::Image(ref img) if img.path == "logo.png"
        )));

        assert!(paragraph.runs.iter().any(|run| matches!(
            run.content,
            RunContent::Control(ref ctrl)
                if matches!(
                    ctrl.as_ref(),
                    Control::Hyperlink { text, url }
                        if text == "logo" && url == "https://example.com"
                )
        )));
    }

    #[test]
    fn decode_empty_markdown_creates_placeholder_paragraph() {
        let template = default_template();
        let doc = MdDecoder::decode("", &template).unwrap().document;

        assert_eq!(doc.sections().len(), 1);
        assert_eq!(doc.sections()[0].paragraphs.len(), 1);
        assert_eq!(doc.sections()[0].paragraphs[0].runs.len(), 1);
    }

    #[test]
    fn decode_ordered_list_prefix_increments() {
        let template = default_template();
        let markdown = "1. alpha\n2. beta";
        let doc = MdDecoder::decode(markdown, &template).unwrap().document;
        let texts: Vec<String> =
            doc.sections()[0].paragraphs.iter().map(Paragraph::text_content).collect();

        assert_eq!(texts, vec!["alpha", "beta"]);
    }

    #[test]
    fn decode_task_list_restores_checkable_list_semantics() {
        use hwpforge_core::ParagraphListRef;

        let template = default_template();
        let result = MdDecoder::decode("- [ ] todo\n- [x] done", &template).unwrap();
        let paragraphs = &result.document.sections()[0].paragraphs;

        assert_eq!(paragraphs[0].text_content(), "todo");
        assert_eq!(paragraphs[1].text_content(), "done");

        let unchecked_shape = result
            .style_registry
            .para_shape(paragraphs[0].para_shape_id)
            .expect("unchecked para shape");
        let checked_shape = result
            .style_registry
            .para_shape(paragraphs[1].para_shape_id)
            .expect("checked para shape");

        let unchecked_bullet = match unchecked_shape.list {
            Some(ParagraphListRef::CheckBullet { bullet_id, level: 0, checked: false }) => {
                bullet_id
            }
            other => panic!("expected unchecked task list semantics, got {other:?}"),
        };
        assert!(matches!(
            checked_shape.list,
            Some(ParagraphListRef::CheckBullet {
                bullet_id,
                level: 0,
                checked: true,
            }) if bullet_id == unchecked_bullet
        ));
    }

    #[test]
    fn decode_nested_task_list_restores_nested_checkable_levels() {
        use hwpforge_core::ParagraphListRef;

        let template = default_template();
        let result = MdDecoder::decode("- [ ] parent\n  - [x] child", &template).unwrap();
        let paragraphs = &result.document.sections()[0].paragraphs;

        let parent_shape = result
            .style_registry
            .para_shape(paragraphs[0].para_shape_id)
            .expect("parent para shape");
        let child_shape = result
            .style_registry
            .para_shape(paragraphs[1].para_shape_id)
            .expect("child para shape");

        assert!(matches!(
            parent_shape.list,
            Some(ParagraphListRef::CheckBullet { level: 0, checked: false, .. })
        ));
        assert!(matches!(
            child_shape.list,
            Some(ParagraphListRef::CheckBullet { level: 1, checked: true, .. })
        ));
    }

    #[test]
    fn decode_multi_paragraph_task_item_uses_continuation_shape() {
        use hwpforge_core::ParagraphListRef;
        use hwpforge_foundation::HwpUnit;

        let template = default_template();
        let markdown = "- [ ] first paragraph of the same task item\n\n  second paragraph of the same task item\n\n- [x] next real task item";
        let result = MdDecoder::decode(markdown, &template).unwrap();
        let paragraphs = &result.document.sections()[0].paragraphs;

        assert_eq!(paragraphs.len(), 3);
        assert_eq!(paragraphs[0].text_content(), "first paragraph of the same task item");
        assert_eq!(paragraphs[1].text_content(), "second paragraph of the same task item");
        assert_eq!(paragraphs[2].text_content(), "next real task item");

        let first_shape = result
            .style_registry
            .para_shape(paragraphs[0].para_shape_id)
            .expect("first para shape");
        let continuation_shape = result
            .style_registry
            .para_shape(paragraphs[1].para_shape_id)
            .expect("continuation para shape");

        assert!(matches!(
            first_shape.list,
            Some(ParagraphListRef::CheckBullet { level: 0, checked: false, .. })
        ));
        assert_eq!(continuation_shape.list, None);
        // The item's margin plus the marker's width: its text, not its marker.
        assert_eq!(
            continuation_shape.indent_left.as_i32(),
            first_shape.indent_left.as_i32() + 2000
        );
        assert_eq!(continuation_shape.indent_first_line, HwpUnit::ZERO);
    }

    #[test]
    fn decode_ordered_task_list_normalizes_to_checkable_bullet() {
        use hwpforge_core::ParagraphListRef;

        let template = default_template();
        let result = MdDecoder::decode("1. [x] done", &template).unwrap();
        let paragraphs = &result.document.sections()[0].paragraphs;

        assert_eq!(paragraphs.len(), 1);
        assert_eq!(paragraphs[0].text_content(), "done");

        let shape = result
            .style_registry
            .para_shape(paragraphs[0].para_shape_id)
            .expect("ordered-task para shape");

        assert!(matches!(
            shape.list,
            Some(ParagraphListRef::CheckBullet { level: 0, checked: true, .. })
        ));
    }

    #[test]
    fn decode_unordered_task_list_nested_under_ordered_parent_is_allowed() {
        use hwpforge_core::ParagraphListRef;

        let template = default_template();
        let result = MdDecoder::decode("1. parent\n   - [x] child", &template).unwrap();
        let paragraphs = &result.document.sections()[0].paragraphs;

        assert_eq!(paragraphs[0].text_content(), "parent");
        assert_eq!(paragraphs[1].text_content(), "child");

        let child_shape = result
            .style_registry
            .para_shape(paragraphs[1].para_shape_id)
            .expect("child para shape");

        assert!(matches!(
            child_shape.list,
            Some(ParagraphListRef::CheckBullet { level: 1, checked: true, .. })
        ));
    }

    #[test]
    fn decode_section_marker_comment_splits_sections() {
        let template = default_template();
        let markdown = "First\n\n<!-- hwpforge:section -->\n\nSecond";
        let doc = MdDecoder::decode(markdown, &template).unwrap().document;

        assert_eq!(doc.sections().len(), 2);
        assert_eq!(doc.sections()[0].paragraphs[0].text_content(), "First");
        assert_eq!(doc.sections()[1].paragraphs[0].text_content(), "Second");
    }

    /// The section marker splits sections in the body only: in a table
    /// cell, a note definition or across an open HTML format it fails.
    /// 이것을 실패시키는 것: 셀 검사 삭제 · 열린 서식 검사 삭제.
    #[test]
    fn section_marker_comment_splits_only_in_the_body() {
        let template = default_template();
        for markdown in [
            "| a |\n|---|\n| <!-- hwpforge:section --> |",
            "<u>a <!-- hwpforge:section --> b</u>",
            "x[^1]\n\n[^1]: a <!-- hwpforge:section --> b",
        ] {
            assert!(MdDecoder::decode(markdown, &template).is_err(), "{markdown}");
        }
        let doc = MdDecoder::decode("a <!-- hwpforge:section --> b", &template).unwrap().document;
        assert_eq!(doc.sections().len(), 2);
    }

    /// The text of each top-level paragraph of the first section.
    fn texts(md: &MdDocument) -> Vec<String> {
        md.document.sections()[0].paragraphs.iter().map(|p| p.text_content()).collect()
    }

    /// Each top-level paragraph of the first section: its text, its list and
    /// its style's name.
    fn items(md: &MdDocument) -> Vec<(String, Option<ParagraphListRef>, String)> {
        md.document.sections()[0]
            .paragraphs
            .iter()
            .map(|p| {
                let name = md
                    .style_registry
                    .style_entries()
                    .iter()
                    .find(|(_, e)| Some(e.style_ref()) == p.style_ref)
                    .map(|(n, _)| n.clone())
                    .unwrap_or_default();
                let list = md.style_registry.para_shape(p.para_shape_id).unwrap().list;
                (p.text_content(), list, name)
            })
            .collect()
    }

    // The default template's lists, by hand: bullet level n uses the n-th
    // bullet, numbered items the second numbering, task items bullet 11.
    fn bullet(level: u8) -> Option<ParagraphListRef> {
        Some(ParagraphListRef::Bullet { bullet_id: BulletIndex::new(level.into()), level })
    }
    fn number(level: u8) -> Option<ParagraphListRef> {
        Some(ParagraphListRef::Number { numbering_id: NumberingIndex::new(1), level })
    }
    fn group(numbering: usize, level: u8) -> Option<ParagraphListRef> {
        Some(ParagraphListRef::Number { numbering_id: NumberingIndex::new(numbering), level })
    }
    fn task(level: u8, checked: bool) -> Option<ParagraphListRef> {
        Some(ParagraphListRef::CheckBullet { bullet_id: BulletIndex::new(10), level, checked })
    }
    fn row(
        text: &str,
        list: Option<ParagraphListRef>,
        name: &str,
    ) -> (String, Option<ParagraphListRef>, String) {
        (text.into(), list, name.into())
    }
    const CONT0: &str = "__hwpforge_md_list_continuation_level_0";
    const CODE0: &str = "__hwpforge_md_code_continuation_level_0";

    /// Each item is one paragraph whose style carries its kind, level and
    /// task state, its text without a marker; tight and loose alike; a task
    /// state stays with its item.
    /// 이것을 실패시키는 것: 수준 0 고정 · 체크를 다음 항목에 남기기 · 표지 글 넣기.
    #[test]
    fn list_items_take_kind_level_and_state() {
        let md = MdDecoder::decode_with_default(
            "- a\n  1. b\n     - [x] c\n- [ ] d\n- e\n\n1. f\n\n2. g\n",
        )
        .unwrap();
        assert_eq!(
            items(&md),
            [
                row("a", bullet(0), "list_item"),
                row("b", number(1), "numbered_item"),
                row("c", task(2, true), "check_item"),
                row("d", task(0, false), "check_item"),
                row("e", bullet(0), "list_item"),
                // The second numbered list is a numbering group of its own.
                row("f", group(2, 0), "numbered_item"),
                row("g", group(2, 0), "numbered_item"),
            ]
        );
        assert!(md.warnings.is_empty(), "{:?}", md.warnings);
    }

    /// A list's level is its depth, read as 9 past 9 with one warning per
    /// list; a numbered list starting past 1 starts at 1 with a warning
    /// holding the start it gave.
    /// 이것을 실패시키는 것: 깊이 경고 삭제 · 시작 경고 삭제 · 9 넘는 수준을 그대로.
    #[test]
    fn list_levels_follow_depth() {
        let mut markdown = String::new();
        for depth in 0..11 {
            markdown.push_str(&format!("{}- {depth}\n", "  ".repeat(depth)));
        }
        let md = MdDecoder::decode_with_default(&markdown).unwrap();
        let levels: Vec<_> = items(&md).into_iter().map(|(_, list, _)| list).collect();
        let expected: Vec<_> = (0..11u8).map(|d| bullet(d.min(9))).collect();
        assert_eq!(levels, expected);
        assert_eq!(md.warnings, [MdWarning::ListLevelClamped { requested: 10, supported: 9 }]);
    }

    /// A numbered list starting past 1 is reported once, when its first
    /// numbered item ends; a list of task items alone takes no number and
    /// reports nothing; a task item before a numbered one in the same list
    /// does not use up the report.
    /// 이것을 실패시키는 것: 시작 경고 삭제 · 1 시작에도 경고 · 체크 항목에도 경고 · 항목마다
    /// 경고.
    #[test]
    fn numbered_list_start_is_reported() {
        let normalized = |requested| MdWarning::ListStartNormalized { requested, used: 1 };
        for (markdown, expected) in [
            ("3. x\n4. y\n\ntext\n\n0. z\n\ntext\n\n1. w", vec![normalized(3), normalized(0)]),
            ("3. [x] done", vec![]),
            ("3. [x] done\n4. [ ] open", vec![]),
            ("3. [x] a\n4. b\n5. c", vec![normalized(3)]),
        ] {
            let md = MdDecoder::decode_with_default(markdown).unwrap();
            assert_eq!(md.warnings, expected, "{markdown:?}");
        }
        let md = MdDecoder::decode_with_default("3. x").unwrap();
        assert_eq!(items(&md), [row("x", number(0), "numbered_item")]);
    }

    /// An item whose first block is not its text (a nested list, a table,
    /// code, nothing) has its first paragraph, empty, before that block:
    /// the parent before its child. A table and code an item holds are its
    /// continuations, at its level, with no list.
    /// 이것을 실패시키는 것: 빈 머리 쓰지 않기 · 자식 뒤에 머리 쓰기 · 표에 body 스타일 ·
    /// 코드에 code 스타일.
    #[test]
    fn empty_items_are_their_first_paragraph() {
        let cases: [(&str, Vec<_>); 6] = [
            (
                "-\n  - child",
                vec![row("", bullet(0), "list_item"), row("child", bullet(1), "list_item")],
            ),
            (
                "1.\n   - child",
                vec![row("", number(0), "numbered_item"), row("child", bullet(1), "list_item")],
            ),
            (
                "-\n- [ ] \n1.",
                vec![
                    row("", bullet(0), "list_item"),
                    row("", task(0, false), "check_item"),
                    row("", number(0), "numbered_item"),
                ],
            ),
            (
                "-\n  | a |\n  | - |\n  | b |",
                vec![row("", bullet(0), "list_item"), row("", None, CONT0)],
            ),
            ("-\n  ```\n  x\n  ```", vec![row("", bullet(0), "list_item"), row("x", None, CODE0)]),
            (
                "- t\n\n  ```\n  x\n  ```\n- u",
                vec![
                    row("t", bullet(0), "list_item"),
                    row("x", None, CODE0),
                    row("u", bullet(0), "list_item"),
                ],
            ),
        ];
        for (markdown, expected) in cases {
            let md = MdDecoder::decode_with_default(markdown).unwrap();
            assert_eq!(items(&md), expected, "{markdown:?}");
        }
    }

    /// What follows a nested list in an item is the item's continuation, at
    /// its level: text, a table, code with its bytes as the parser read
    /// them (spaces, tabs, blank lines, its last line ending).
    /// 이것을 실패시키는 것: 자식 수준의 continuation · 코드 글 다듬기.
    #[test]
    fn item_blocks_stay_in_their_item() {
        let head = [row("parent", bullet(0), "list_item"), row("child", bullet(1), "list_item")];
        for (tail, last) in [
            ("tail", row("tail", None, CONT0)),
            ("| a |\n  | - |", row("", None, CONT0)),
            ("```\n  if ready:\n      run()\n  ```", row("if ready:\n    run()", None, CODE0)),
            ("```\n  if ready:\n  \trun()  \n\n  ```", row("if ready:\n\trun()  \n", None, CODE0)),
        ] {
            let markdown = format!("- parent\n  - child\n\n  {tail}");
            let md = MdDecoder::decode_with_default(&markdown).unwrap();
            let mut expected = head.to_vec();
            expected.push(last);
            assert_eq!(items(&md), expected, "{markdown:?}");
        }
    }

    /// A code block ends at its last line, whatever fence closes it, and
    /// keeps the blank lines of its text, the last one included.
    #[test]
    fn code_block_ends_at_its_last_line() {
        for (markdown, text) in [
            ("```\ncode\n```", "code"),
            ("```\r\ncode\r\n```", "code"),
            ("```\ncode", "code"),
            ("```\ncode\n\n```", "code\n"),
            ("```\n\ncode\n```", "\ncode"),
            ("```\n\n```", ""),
            ("```\n```", ""),
        ] {
            let md = MdDecoder::decode_with_default(markdown).unwrap();
            let paragraphs = md.document.sections()[0].paragraphs.as_slice();
            assert_eq!(paragraphs.len(), 1, "{markdown:?}");
            let got: String =
                paragraphs[0].runs.iter().filter_map(|r| r.content.plain_text()).collect();
            assert_eq!(got, text, "{markdown:?}");
        }
    }

    /// A table in an item starts at the item's text, in GFM or HTML, and
    /// ends at the right margin; a table in the body stays at the column
    /// and takes the whole width.
    #[test]
    fn item_tables_start_at_the_item_text() {
        let html = "<table>\n<tbody>\n<tr>\n  <td>a</td>\n  <td>b</td>\n</tr>\n</tbody>\n</table>";
        let gfm = "| a | b |\n| - | - |";
        let indent = |block: &str, by: &str| block.replace('\n', &format!("\n{by}"));
        let shape_of = |md: &MdDocument, p: &Paragraph| {
            md.style_registry.para_shape(p.para_shape_id).expect("para shape").clone()
        };
        for block in [gfm, html] {
            for (markdown, level) in [
                (format!("- item\n\n  {}", indent(block, "  ")), 0),
                (format!("- item\n  - child\n\n    {}", indent(block, "    ")), 1),
            ] {
                let md = MdDecoder::decode_with_default(&markdown).unwrap();
                let page = md.document.sections()[0].page_settings.printable_width();
                let carrier = md.document.sections()[0].paragraphs.last().unwrap();
                let RunContent::Table(table) = &carrier.runs[0].content else {
                    panic!("{markdown:?}: not a table");
                };
                let placement = table.placement.as_ref().expect("placement");
                assert_eq!(placement.horz_rel_to, ObjectRelativeTo::Para, "{markdown:?}");
                assert_eq!(placement.vert_rel_to, ObjectRelativeTo::Para, "{markdown:?}");
                assert!(!placement.treat_as_char, "{markdown:?}");
                assert!(placement.flow_with_text, "{markdown:?}");
                let margin = shape_of(&md, carrier).indent_left;
                assert_eq!(margin.as_i32(), 4000 + 2000 * level, "{markdown:?}");
                let total: i32 = table.rows[0].cells.iter().map(|c| c.width.as_i32()).sum();
                assert_eq!(total, (page - margin).as_i32() / 2 * 2, "{markdown:?}");
            }
            let md = MdDecoder::decode_with_default(block).unwrap();
            let page = md.document.sections()[0].page_settings.printable_width();
            let RunContent::Table(table) = &md.document.sections()[0].paragraphs[0].runs[0].content
            else {
                panic!("not a table");
            };
            assert_eq!(table.placement, None);
            let total: i32 = table.rows[0].cells.iter().map(|c| c.width.as_i32()).sum();
            assert_eq!(total, page.as_i32() / 2 * 2);
        }
    }

    /// Each Markdown numbered list is a numbering group of its own: the
    /// document's first takes the template's numbering, every other one a
    /// copy, given at its first numbered item (a list of task items takes
    /// none) and shared by its items only. A nested list is a group apart
    /// from its parent's, two lists side by side under one parent are two
    /// groups, the parent's next item keeps the parent's. The outline's
    /// first numbering does not change.
    /// 이것을 실패시키는 것: 그룹을 문서에 하나 · 항목마다 복사 · 체크 목록에도 그룹 · 머리
    /// 문단을 `Start(Paragraph)` 에서 만들기 · 첫 목록도 복사.
    #[test]
    fn numbered_lists_are_groups_of_their_own() {
        let numbering = |md: &MdDocument| -> Vec<(String, Option<usize>)> {
            items(md)
                .into_iter()
                .map(|(text, list, _)| {
                    let group = match list {
                        Some(ParagraphListRef::Number { numbering_id, .. }) => {
                            Some(numbering_id.get())
                        }
                        _ => None,
                    };
                    (text, group)
                })
                .collect()
        };
        let row = |text: &str, group: Option<usize>| (text.to_string(), group);
        for (markdown, expected, count) in [
            (
                "1. a
2. b

text

1. c",
                vec![row("a", Some(1)), row("b", Some(1)), row("text", None), row("c", Some(2))],
                3,
            ),
            (
                "1. parent
   1. a
   2. a2

   1) b
   2) b2
2. next
   1. c",
                vec![
                    row("parent", Some(1)),
                    row("a", Some(2)),
                    row("a2", Some(2)),
                    row("b", Some(3)),
                    row("b2", Some(3)),
                    row("next", Some(1)),
                    row("c", Some(4)),
                ],
                5,
            ),
            (
                "1. [x] t

2. [ ] u

text

1. [ ] v

2. d",
                vec![
                    row("t", None),
                    row("u", None),
                    row("text", None),
                    row("v", None),
                    row("d", Some(1)),
                ],
                2,
            ),
        ] {
            let md = MdDecoder::decode_with_default(markdown).unwrap();
            assert_eq!(numbering(&md), expected, "{markdown:?}");
            assert_eq!(md.style_registry.numbering_count(), count, "{markdown:?}");
            assert_eq!(
                md.style_registry.numberings[0],
                hwpforge_core::NumberingDef::default_outline()
            );
        }
        // A template numbering that does not start as Markdown does is
        // copied for the first list too.
        let mut template = default_template();
        template.numberings[1].start = 1;
        let md = MdDecoder::decode("1. a", &template).unwrap();
        assert_eq!(numbering(&md), [row("a", Some(2))]);
    }

    /// A level text that refers to a shallower level's number (`^1.^2`)
    /// counts it in its own group, not in the list around it: reported once
    /// per group, the definition written as it is. A level text of its own
    /// level only (`(^2)`) is not.
    /// 이것을 실패시키는 것: 보고 삭제 · 자기 수준도 조상으로 · 조상 수준을 자기로.
    #[test]
    fn ancestor_number_text_is_reported() {
        for (text, reported) in [("^1.^2", true), ("(^2)", false)] {
            let mut template = default_template();
            template.numberings[1].levels[1].text = text.into();
            let md = MdDecoder::decode(
                "1. p
   1. c
   2. c2
2. q",
                &template,
            )
            .unwrap();
            let expected: Vec<_> = if reported {
                vec![MdWarning::NumberingPresentationLost { numbering_id: NumberingIndex::new(2) }]
            } else {
                vec![]
            };
            assert_eq!(md.warnings, expected, "{text}");
            assert_eq!(md.style_registry.numberings[2].levels[1].text, text);
        }
    }

    /// A level is one character in a level text: `^10` refers to the first
    /// level, and `^:` to the tenth, which is no level's ancestor.
    #[test]
    fn level_text_refers_by_one_character() {
        for (text, level, refers) in [
            ("^10.", 1, true),
            ("^2.", 1, false),
            ("^:.", 9, false),
            ("^:.^1", 9, true),
            ("^9.", 9, true),
        ] {
            assert_eq!(refers_to_shallower(text, level), refers, "{text} at {level}");
        }
    }

    /// An item whose first paragraph or HTML block held nothing (an empty
    /// inline tag, tags around raw whitespace, a chart comment) has an empty
    /// first paragraph: what follows is its continuation, not its head.
    /// 이것을 실패시키는 것: 문단 끝·HTML 블록 끝에서 빈 머리 확정 삭제.
    #[test]
    fn contentless_first_paragraph_is_an_empty_head() {
        // A space between tags is the head's text, as in any paragraph.
        for (markdown, text, head) in [
            ("1. <strong></strong>\n\n   tail", "", number(0)),
            ("1. <strong> </strong>\n\n   tail", " ", number(0)),
            ("- <!-- chart -->\n\n  tail", "", bullet(0)),
        ] {
            let md = MdDecoder::decode_with_default(markdown).unwrap();
            let expected = [
                row(text, head, if head == bullet(0) { "list_item" } else { "numbered_item" }),
                row("tail", None, CONT0),
            ];
            assert_eq!(items(&md), expected, "{markdown:?}");
        }
    }

    /// A document makes at most [`MAX_NUMBERING_GROUPS`] numbering copies:
    /// past them each numbered list takes the template's numbering, reported
    /// once; the copies before are as usual.
    /// 이것을 실패시키는 것: 한도 삭제 · 한도 넘어 보고 삭제 · 한 번 대신 매번.
    #[test]
    fn numbering_copies_are_bounded() {
        let lists = MAX_NUMBERING_GROUPS + 3;
        let markdown: Vec<&str> =
            (0..lists).map(|i| if i % 2 == 0 { "1. x" } else { "1) x" }).collect();
        let md = MdDecoder::decode_with_default(&markdown.join("\n")).unwrap();
        // Outline, the template's numbering, and the copies.
        assert_eq!(md.style_registry.numbering_count(), 2 + MAX_NUMBERING_GROUPS);
        assert_eq!(
            md.warnings,
            [MdWarning::NumberingPresentationLost { numbering_id: NumberingIndex::new(1) }]
        );
        let groups: Vec<usize> = items(&md)
            .into_iter()
            .map(|(_, list, _)| match list {
                Some(ParagraphListRef::Number { numbering_id, .. }) => numbering_id.get(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(groups[..3], [1, 2, 3]);
        assert_eq!(groups[MAX_NUMBERING_GROUPS], MAX_NUMBERING_GROUPS + 1);
        assert_eq!(groups[MAX_NUMBERING_GROUPS + 1..], [1, 1]);
        // The template's numbering referring up at level 1: every group of
        // child lists reports it, the template's once, past the copies too.
        let mut template = default_template();
        template.numberings[1].levels[1].text = "^1.^2".into();
        let markdown = "- b\n  1. y\n".repeat(MAX_NUMBERING_GROUPS + 3);
        let md = MdDecoder::decode(&markdown, &template).unwrap();
        let lost: Vec<usize> = md
            .warnings
            .iter()
            .map(|w| match w {
                MdWarning::NumberingPresentationLost { numbering_id } => numbering_id.get(),
                other => panic!("{other:?}"),
            })
            .collect();
        let expected: Vec<usize> = (1..=MAX_NUMBERING_GROUPS + 1).collect();
        assert_eq!(lost, expected);
    }

    /// A heading or a rule in a list item is a paragraph outside the item:
    /// one loss each, with the item's list and the paragraph's path (in its
    /// section); a block quote retains its list membership and reports
    /// the flattened quote container separately.
    /// 이것을 실패시키는 것: 기록 삭제 · 구역 안 위치 대신 전체 위치 · 목록 안 인용 손실 경고 삭제.
    #[test]
    fn item_heading_and_rule_are_reported_detached() {
        let md = MdDecoder::decode_with_default(
            "- # heading

<!-- hwpforge:section -->

1. a

   ---
- > quote",
        )
        .unwrap();
        let lost =
            |section, path: &str, list: Option<ParagraphListRef>| MdWarning::ListSemanticsLost {
                section,
                path: path.into(),
                list: list.unwrap(),
                reason: "item_block_detached",
            };
        assert_eq!(
            md.warnings,
            [
                MdWarning::RepresentationLost {
                    kind: "blockquote",
                    reason: "container_flattened",
                    paths: vec![],
                    range: Some(55..62)
                },
                lost(0, "paragraphs[1]", bullet(0)),
                lost(1, "paragraphs[1]", number(0)),
            ]
        );
        let second: Vec<_> =
            md.document.sections()[1].paragraphs.iter().map(|p| p.text_content()).collect();
        assert_eq!(second, ["a", "---", "quote"]);
    }

    /// A template with no list definitions: each kind used is reported
    /// once, its items are plain paragraphs of their text (no marker as
    /// text); a kind the template defines is a list as usual; a document
    /// with no list reports nothing.
    /// 이것을 실패시키는 것: 경고 중복 검사 삭제 · 표지 글 넣기 · 없는 종류를 다른 정의로.
    #[test]
    fn undefined_list_kinds_are_reported_once() {
        let style =
            "    char_shape: { font: Test, size: 10pt }\n    para_shape:\n      alignment: Left\n";
        let template = |list_item: &str, defs: &str| {
            Template::from_yaml(&format!(
                "meta:\n  name: plain\n  version: 1.0.0\nstyles:\n  body:\n{style}  list_item:\n{style}{list_item}{defs}"
            ))
            .unwrap()
        };
        let plain = template("", "");
        let md = MdDecoder::decode("- a\n\n1. b\n\n- [x] c\n\n- d\n\n- \n", &plain).unwrap();
        assert_eq!(
            md.warnings,
            [
                MdWarning::ListDefinitionMissing { kind: ListItemKind::Bullet, checkable: false },
                MdWarning::ListDefinitionMissing { kind: ListItemKind::Number, checkable: false },
                MdWarning::ListDefinitionMissing { kind: ListItemKind::Bullet, checkable: true },
            ]
        );
        let fallback = "__hwpforge_md_list_plain";
        assert_eq!(
            items(&md),
            [
                row("a", None, fallback),
                row("b", None, fallback),
                row("c", None, fallback),
                row("d", None, fallback),
                row("", None, fallback),
            ]
        );
        assert!(MdDecoder::decode("text\n\n# h", &plain).unwrap().warnings.is_empty());
        let bullets = template(
            "      list: { kind: bullet, bullet_id: 1, level: 0 }\n",
            "bullets:\n  - { id: 1, bullet_char: x, use_image: false, para_head: { start: 0, level: 1, num_format: Digit, text: '', checkable: false } }\n",
        );
        let md = MdDecoder::decode("- a\n\n1. b", &bullets).unwrap();
        assert_eq!(
            md.warnings,
            [MdWarning::ListDefinitionMissing { kind: ListItemKind::Number, checkable: false }]
        );
        assert_eq!(items(&md)[0], row("a", bullet(0), "list_item"));
    }

    /// The character shape of each run of the first paragraph.
    fn run_shapes(md: &MdDocument) -> Vec<(String, hwpforge_blueprint::style::CharShape)> {
        md.document.sections()[0].paragraphs[0]
            .runs
            .iter()
            .map(|run| {
                let text = match &run.content {
                    RunContent::Text(t) => t.clone(),
                    other => format!("{other:?}"),
                };
                (text, md.style_registry.char_shape(run.char_shape_id).unwrap().clone())
            })
            .collect()
    }

    /// Each HTML format the encoder writes becomes that property of the
    /// run's character shape, and only of that run.
    /// 이것을 실패시키는 것: 태그와 카운터 대응 하나씩 바꾸기 · 밑줄·위첨자·아래첨자
    /// 파생 삭제.
    #[test]
    fn html_formats_become_character_shapes() {
        use hwpforge_blueprint::style::CharShape;
        let checks: [(&str, fn(&CharShape) -> bool); 6] = [
            ("strong", |c| c.bold),
            ("em", |c| c.italic),
            ("del", |c| c.strikeout_shape == StrikeoutShape::Solid),
            ("u", |c| c.underline_type == UnderlineType::Bottom),
            ("sup", |c| c.vertical_position == VerticalPosition::Superscript),
            ("sub", |c| c.vertical_position == VerticalPosition::Subscript),
        ];
        for (tag, has) in checks {
            let md = MdDecoder::decode_with_default(&format!("a<{tag}>b</{tag}>c")).unwrap();
            let runs = run_shapes(&md);
            let found: Vec<(&str, bool)> = runs.iter().map(|(t, c)| (t.as_str(), has(c))).collect();
            assert_eq!(found, [("a", false), ("b", true), ("c", false)], "{tag}");
        }
    }

    /// HTML formats nest, repeat and cross Markdown emphasis: each syntax
    /// closes its own range.
    /// 이것을 실패시키는 것: 닫기에서 카운터를 0 으로(같은 서식 중첩이 풀림).
    #[test]
    fn html_and_markdown_formats_nest_and_cross() {
        let md = MdDecoder::decode_with_default("<u><u>a</u>b</u> <u>c **d</u> e**").unwrap();
        let found: Vec<(String, bool, bool)> = run_shapes(&md)
            .into_iter()
            .map(|(t, c)| (t, c.bold, c.underline_type == UnderlineType::Bottom))
            .collect();
        let expected = [
            ("ab", false, true),
            (" ", false, false),
            ("c ", false, true),
            ("d", true, true),
            (" e", true, false),
        ];
        let expected: Vec<(String, bool, bool)> =
            expected.iter().map(|(t, b, u)| (t.to_string(), *b, *u)).collect();
        assert_eq!(found, expected);
    }

    /// An HTML format or link left open where its paragraph, list item,
    /// table cell, note definition or HTML block ends fails (every inline
    /// scope ends at one of these, the last one in the input too), and so
    /// does a close that is not the innermost open tag.
    /// 이것을 실패시키는 것: `html_closed` 를 늘 통과 · 블록 끝 검사 삭제 · 닫기 순서 검사 삭제.
    #[test]
    fn html_formats_must_close_in_their_paragraph() {
        for markdown in [
            "<u>a\n\nb",
            "- <u>a\n- b",
            "| <u>a |\n|---|",
            "x[^1]\n\n[^1]: <u>a",
            "<a href=\"https://e.invalid\">a\n\nb",
            "<u>\na",
            "a</u>",
            "<u><em>a</u></em>",
        ] {
            assert!(MdDecoder::decode_with_default(markdown).is_err(), "{markdown}");
        }
    }

    /// Superscript and subscript at once have no character shape.
    /// 이것을 실패시키는 것: 동시 검사 삭제.
    #[test]
    fn superscript_and_subscript_at_once_fail() {
        assert!(MdDecoder::decode_with_default("<sup>a<sub>b</sub></sup>").is_err());
    }

    /// `<a href>` and `<img src alt>` take the Markdown link and picture
    /// paths: the same URL policy, a link's `<br>` in its text, the same
    /// picture; a link inside a link and a picture inside a picture fail,
    /// and so does either without its target.
    /// 이것을 실패시키는 것: 링크 안 링크 검사 삭제 · 그림 안 그림 검사 삭제.
    #[test]
    fn html_link_and_picture_take_the_markdown_paths() {
        let first = |md: &str| {
            MdDecoder::decode_with_default(md).unwrap().document.sections()[0].paragraphs[0]
                .runs
                .clone()
        };
        let link = &first("<a href=\"https://e.invalid/?a=1&amp;b=2\">t<br>u</a>")[0];
        assert!(matches!(&link.content, RunContent::Control(c) if matches!(
            c.as_ref(),
            Control::Hyperlink { text, url } if text == "t\nu" && url == "https://e.invalid/?a=1&b=2"
        )));
        assert_eq!(
            first("<a href=\"javascript:x\">t</a>"),
            first("[t](javascript:x)"),
            "an unsafe URL is text, as in Markdown"
        );
        // 이것을 실패시키는 것: HTML과 Markdown 링크의 서로 다른 구문 범위를 지우기.
        for (input, range) in
            [("<a href=\"javascript:x\">t</a>", 0..23), ("[t](javascript:x)", 0..17)]
        {
            assert_eq!(
                MdDecoder::decode_with_default(input).unwrap().warnings,
                vec![MdWarning::RepresentationLost {
                    kind: "hyperlink",
                    reason: "url_not_allowed",
                    paths: vec![],
                    range: Some(range)
                }]
            );
        }
        assert_eq!(first("<img src=\"images/a.png\" alt=\"x\"/>"), first("![x](images/a.png)"));
        for markdown in [
            "<a href=\"https://a.invalid\"><a href=\"https://b.invalid\">t</a></a>",
            "[a <a href=\"https://b.invalid\">b</a>](https://a.invalid)",
            "![a <img src=\"b.png\" alt=\"b\"/>](a.png)",
            "<a>t</a>",
            "<img alt=\"x\"/>",
        ] {
            assert!(MdDecoder::decode_with_default(markdown).is_err(), "{markdown}");
        }
    }

    /// `<br>` is a line break in body text and in a note definition, as a
    /// Markdown hard break is (a table cell's is in `cell_line_breaks_*`).
    /// 이것을 실패시키는 것: 정의 안 `<br>` 를 본문으로 보내기.
    #[test]
    fn html_line_break_is_a_hard_break() {
        let md = MdDecoder::decode_with_default("a<br>b[^1]\n\n[^1]: c<br>d").unwrap();
        assert_eq!(texts(&md)[0], "a\nb");
        let note = md.document.sections()[0].paragraphs[0]
            .runs
            .iter()
            .find_map(|r| match &r.content {
                RunContent::Control(c) => match c.as_ref() {
                    Control::Footnote { paragraphs, .. } => Some(paragraphs[0].text_content()),
                    _ => None,
                },
                _ => None,
            })
            .unwrap();
        assert_eq!(note, "c\nd");
    }

    /// The paragraphs of each cell of the first table run, row by row.
    fn cell_texts(md: &MdDocument) -> Vec<Vec<Vec<String>>> {
        let table = md.document.sections()[0]
            .paragraphs
            .iter()
            .flat_map(|p| &p.runs)
            .find_map(|r| match &r.content {
                RunContent::Table(t) => Some(t),
                _ => None,
            })
            .expect("a table");
        table
            .rows
            .iter()
            .map(|row| {
                row.cells
                    .iter()
                    .map(|c| c.paragraphs.iter().map(|p| p.text_content()).collect())
                    .collect()
            })
            .collect()
    }

    /// A `<br>` in a cell ends its paragraph, in an HTML cell and a GFM
    /// one alike; leading, repeated and trailing ones keep their empty
    /// paragraphs; in a link it is the link text's line break.
    /// 이것을 실패시키는 것: 칸 `<br>` 를 줄바꿈 글로 · 링크 안 `<br>` 로 문단 나누기 ·
    /// 빈 문단 버리기.
    #[test]
    fn cell_line_breaks_end_paragraphs() {
        let html = MdDecoder::decode_with_default(
            "<table>\n<tbody>\n<tr>\n  <td><br>a<br><br>b<br></td>\n  \
             <td><a href=\"https://e.invalid\">x<br>y</a></td>\n</tr>\n</tbody>\n</table>",
        )
        .unwrap();
        let s = |v: &[&str]| v.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        assert_eq!(cell_texts(&html), [[s(&["", "a", "", "b", ""]), s(&[""])]]);
        let RunContent::Table(table) = &html.document.sections()[0].paragraphs[0].runs[0].content
        else {
            panic!("a table")
        };
        let link = &table.rows[0].cells[1].paragraphs[0].runs[0].content;
        assert!(
            matches!(link, RunContent::Control(c) if matches!(
                c.as_ref(),
                Control::Hyperlink { text, .. } if text == "x\ny"
            )),
            "{link:?}"
        );
        let gfm = MdDecoder::decode_with_default("| a<br>b |\n|---|").unwrap();
        assert_eq!(cell_texts(&gfm), [[s(&["a", "b"])]]);
    }

    /// Text in an HTML cell is HTML text, read once: Markdown in it stays
    /// characters, and an escaped `&#91;^1]` is text, not a note.
    /// 이것을 실패시키는 것: 칸 글을 Markdown 으로 다시 읽기 · 두 번 복원.
    #[test]
    fn html_cell_text_is_not_markdown() {
        let md = MdDecoder::decode_with_default(
            "<table>\n<tbody>\n<tr>\n  <td>**raw** `c` &#91;^1] a|b &amp;lt;</td>\n</tr>\n</tbody>\n</table>",
        )
        .unwrap();
        assert_eq!(cell_texts(&md), [[["**raw** `c` [^1] a|b &lt;".to_string()]]]);
    }

    /// The table grammar is the encoder's; each way out of it fails, and a
    /// span is 1 to 65535 written in digits, once.
    /// 이것을 실패시키는 것: 순서 검사 하나씩 삭제 · span 0·범위 밖 허용 · 칸 서식 닫힘 검사
    /// 삭제 · 블록 끝에 열린 표 받기 · 인라인 표 받기.
    #[test]
    fn html_table_grammar_is_the_encoders() {
        let table = |rows: &str| format!("<table>\n<tbody>\n{rows}\n</tbody>\n</table>");
        let ok =
            MdDecoder::decode_with_default(&table("<tr>\n  <td colspan=\"65535\">a</td>\n</tr>"));
        assert!(ok.is_ok(), "{ok:?}");
        for markdown in [
            "<table>\n<tr>\n  <td>a</td>\n</tr>\n</table>".to_string(),
            "<table>\n<tbody>\n<tbody>\n</tbody>\n</tbody>\n</table>".to_string(),
            "<table>\n<tbody>\n</tbody>\n<tbody>\n</tbody>\n</table>".to_string(),
            table("<td>a</td>\n</tr>"),
            table("<tr>\n<tr>\n</tr>\n</tr>"),
            table("<tr>\n  <td><td>a</td></td>\n</tr>"),
            table("x<tr>\n</tr>"),
            table("<tr>\n  <!-- chart -->\n</tr>"),
            // 이것을 실패시키는 것: 칸 밖 일반 주석을 먼저 생략하기.
            table("<tr><!-- ordinary --><td>A</td></tr>"),
            table("<br>\n<tr>\n  <td>x</td>\n</tr>"),
            table("<tr>\n  <td><u>a</td>\n  <td>b</u></td>\n</tr>"),
            "<table>\n<tbody>\n<tr>\n  <td>a\n\nb\n\n</td>\n</tr>\n</tbody>\n</table>".to_string(),
            table("<tr>\n  <td colspan=\"0\">a</td>\n</tr>"),
            table("<tr>\n  <td rowspan=\"65536\">a</td>\n</tr>"),
            table("<tr>\n  <td colspan=\"+1\">a</td>\n</tr>"),
            table("<tr>\n  <td colspan=\"1\" colspan=\"2\">a</td>\n</tr>"),
            "a <table>".to_string(),
        ] {
            assert!(MdDecoder::decode_with_default(&markdown).is_err(), "{markdown}");
        }
    }

    /// A GFM table shares the width over its widest row however large it
    /// is; only an HTML table's spans are checked against Core's area
    /// limit before its grid is placed.
    /// 이것을 실패시키는 것: GFM 에도 면적 검사 · HTML 에 면적 검사 삭제.
    #[test]
    fn table_columns_check_the_area_of_html_tables_only() {
        let mut huge = TableCell::new(vec![Paragraph::new(ParaShapeIndex::new(0))], HwpUnit::ZERO);
        huge.col_span = 1024;
        huge.row_span = 1025;
        let table = Table::new(vec![TableRow::new(vec![huge])]);
        assert_eq!(table_columns(&table, Some(1024)), Some(1024));
        assert_eq!(table_columns(&table, None), None);
        let small = Table::new(vec![TableRow::new(vec![
            TableCell::new(
                vec![Paragraph::new(ParaShapeIndex::new(0))],
                HwpUnit::ZERO
            );
            3
        ])]);
        assert_eq!(table_columns(&small, None), Some(3));
    }

    /// HTML tables nest in cells up to the shared depth limit: 32 read,
    /// 33 fail; the wrappers `tbody`·`tr`·`td` are not counted.
    /// 이것을 실패시키는 것: 깊이 검사 삭제 · 상한 하나 어긋내기.
    #[test]
    fn html_tables_nest_32_deep() {
        let nested = |depth: usize| {
            let mut md = String::from("x");
            for _ in 0..depth {
                md = format!("<table>\n<tbody>\n<tr>\n  <td>{md}</td>\n</tr>\n</tbody>\n</table>");
            }
            md
        };
        assert!(MdDecoder::decode_with_default(&nested(32)).is_ok());
        assert!(MdDecoder::decode_with_default(&nested(33)).is_err());
    }

    /// A table whose spans cover more than Core's grid limit (20 × 65535
    /// positions) is read without placing its grid: every cell takes the
    /// fallback width, the spans as written.
    /// 이것을 실패시키는 것: 면적 검사 없이 배치.
    #[test]
    fn huge_spans_take_the_fallback_width() {
        let md = MdDecoder::decode_with_default(
            "<table>\n<tbody>\n<tr>\n  <td colspan=\"20\" rowspan=\"65535\">a</td>\n</tr>\n</tbody>\n</table>",
        )
        .unwrap();
        let table = match &md.document.sections()[0].paragraphs[0].runs[0].content {
            RunContent::Table(t) => t.clone(),
            other => panic!("{other:?}"),
        };
        let cell = &table.rows[0].cells[0];
        assert_eq!((cell.col_span, cell.row_span), (20, 65535));
        assert_eq!(cell.width, HwpUnit::from_mm(40.0).unwrap());
    }

    /// With no room for a table, the fallback width is per column: a merged
    /// cell spans its columns' width, in an item and in the body.
    #[test]
    fn merged_cells_span_the_fallback_columns() {
        let mut template = default_template();
        template.page.as_mut().expect("page").width = HwpUnit::from_mm(40.0).ok();
        let html = "<table>\n<tbody>\n<tr>\n  <td colspan=\"2\">a</td>\n</tr>\n<tr>\n  <td>b</td>\n  <td>c</td>\n</tr>\n</tbody>\n</table>";
        for markdown in [html.to_string(), format!("- item\n\n  {}", html.replace('\n', "\n  "))] {
            let md = MdDecoder::decode(&markdown, &template).unwrap();
            let carrier = md.document.sections()[0].paragraphs.last().unwrap();
            let RunContent::Table(table) = &carrier.runs[0].content else {
                panic!("{markdown:?}: not a table");
            };
            let column = HwpUnit::from_mm(40.0).unwrap().as_i32();
            let widths: Vec<Vec<i32>> = table
                .rows
                .iter()
                .map(|row| row.cells.iter().map(|c| c.width.as_i32()).collect())
                .collect();
            assert_eq!(widths, [vec![column * 2], vec![column, column]], "{markdown:?}");
        }
    }

    /// However many columns share no room, every row of the fallback widths
    /// adds up to one table width that is a valid width.
    #[test]
    fn many_narrow_columns_keep_a_table_width() {
        let cell = |span: u32, n: usize| format!("  <td colspan=\"{span}\">x</td>\n").repeat(n);
        let grid = |rows: &[String]| {
            let rows: String = rows.iter().map(|r| format!("<tr>\n{r}</tr>\n")).collect();
            format!("<table>\n<tbody>\n{rows}</tbody>\n</table>")
        };
        let mut narrow = default_template();
        narrow.page.as_mut().expect("page").width = HwpUnit::from_mm(40.0).ok();
        let mut past_a_width = default_template();
        let page = past_a_width.page.as_mut().expect("page");
        page.width = HwpUnit::new(HwpUnit::MAX_VALUE).ok();
        page.margin_left = HwpUnit::new(-2).ok();
        page.margin_right = HwpUnit::new(0).ok();
        for (markdown, template) in [
            (grid(&[cell(8800, 22)]), default_template()),
            (grid(&[cell(9000, 1), cell(4500, 2)]), narrow),
            (grid(&[cell(2, 1), cell(1, 2)]), past_a_width),
        ] {
            let md = MdDecoder::decode(&markdown, &template).unwrap();
            let RunContent::Table(table) = &md.document.sections()[0].paragraphs[0].runs[0].content
            else {
                panic!("not a table");
            };
            let totals: Vec<i64> = table
                .rows
                .iter()
                .map(|row| row.cells.iter().map(|c| i64::from(c.width.as_i32())).sum())
                .collect();
            assert!(totals.iter().all(|&w| w == totals[0]), "{totals:?}");
            assert!(totals[0] > 0 && totals[0] <= i64::from(i32::MAX), "{totals:?}");
            assert!(HwpUnit::new(totals[0] as i32).is_ok(), "{totals:?}");
        }
    }

    /// A chart comment is left out with one warning each, inline, on its
    /// own line, and at an item's start with the text after it on the
    /// same line (as the encoder writes it, an HTML block), which is then
    /// the item's text.
    /// 이것을 실패시키는 것: chart 경고 삭제 · 블록 줄 끝을 글로 넣기.
    #[test]
    fn chart_comments_are_left_out_and_reported() {
        let md = MdDecoder::decode_with_default(
            "a <!-- chart --> b\n\n<!-- chart -->\n\n- <!-- chart -->- x",
        )
        .unwrap();
        assert_eq!(md.warnings, vec![MdWarning::ContentLost { kind: "chart" }; 3]);
        // The item's text is what follows the comment; its marker is the
        // paragraph's list, not text.
        assert_eq!(texts(&md), ["a  b", "- x"]);
    }

    /// A memo comment is left out with one warning; the text around it
    /// stays.
    /// 이것을 실패시키는 것: memo 경고 삭제.
    #[test]
    fn memo_comments_are_left_out_and_reported() {
        let md = MdDecoder::decode_with_default("a<!-- memo: \\- m -->b").unwrap();
        assert_eq!(md.warnings, vec![MdWarning::ContentLost { kind: "memo" }]);
        assert_eq!(texts(&md), ["ab"]);
    }

    /// Entities are read once: in HTML by the scanner, in Markdown text by
    /// the parser alone, so escaped markup stays text and warns of nothing,
    /// and an escaped `\&lt;` or one in a code block stays `&lt;`.
    /// 이것을 실패시키는 것: `&amp;` 먼저 복원 · Markdown 글에 엔티티 복원을 다시 적용.
    #[test]
    fn entities_are_read_once() {
        let md = MdDecoder::decode_with_default(
            "&amp;lt; &lt;!-- memo: x --&gt; <a href=\"https://e.invalid/?q=&amp;lt;\">t</a>",
        )
        .unwrap();
        assert!(md.warnings.is_empty());
        let runs = &md.document.sections()[0].paragraphs[0].runs;
        assert!(matches!(&runs[0].content, RunContent::Text(t) if t == "&lt; <!-- memo: x --> "));
        assert!(matches!(&runs[1].content, RunContent::Control(c) if matches!(
            c.as_ref(),
            Control::Hyperlink { url, .. } if url == "https://e.invalid/?q=&lt;"
        )));
        let md = MdDecoder::decode_with_default("\\&lt;\n\n```\n&lt;\n```").unwrap();
        assert_eq!(texts(&md), ["&lt;", "&lt;"]);
    }

    /// Text in an HTML block keeps the spaces between its content (between
    /// two formats, before a tag) and a line end written `&#10;`; the
    /// block's own line end and the spaces around it are layout.
    /// 이것을 실패시키는 것: 내용 사이 공백 버리기 · 글 끝·글 앞 공백 자르기 ·
    /// 유니코드 공백(no-break space)을 레이아웃으로 · 표 뒤 글의 앞 공백 넣기 ·
    /// `&#10;` 를 줄 끝으로 읽기 · 마지막 내용 뒤 공백 넣기 · 그림 앞 공백 버리기.
    #[test]
    fn html_block_text_keeps_its_spaces() {
        for (markdown, text) in [
            ("<!-- chart --><strong>hello</strong> <em>world</em>\n", "hello world"),
            ("<!-- chart -->hello <em>world</em>", "hello world"),
            ("<!-- chart --><em>hello</em> world", "hello world"),
            ("<!-- chart -->a\u{a0}\n", "a\u{a0}"),
            ("<u>\n  a&#10;b\n  c <em>d</em>&#10;\n</u>\n", "a\nb c d\n"),
        ] {
            let md = MdDecoder::decode_with_default(markdown).unwrap();
            assert_eq!(texts(&md), [text], "{markdown}");
        }
        // Text before a table keeps its trailing space out of the first
        // cell; text after it is a paragraph of its own.
        let md = MdDecoder::decode_with_default(
            "<!-- chart -->a <table><tbody><tr><td><strong>b</strong></td></tr></tbody></table>",
        )
        .unwrap();
        assert_eq!(cell_texts(&md), [[["b".to_string()]]]);
        let md = MdDecoder::decode_with_default(
            "<table>\n<tbody>\n<tr>\n  <td>c</td>\n</tr>\n</tbody>\n</table>\nx",
        )
        .unwrap();
        assert_eq!(texts(&md).last().map(String::as_str), Some("x"));
        // A picture is content: the space before it stays.
        let md = MdDecoder::decode_with_default("<!-- chart -->a <img src=\"p.png\" alt=\"\"/>")
            .unwrap();
        let runs = &md.document.sections()[0].paragraphs[0].runs;
        assert!(matches!(&runs[0].content, RunContent::Text(t) if t == "a "), "{runs:?}");
        assert!(matches!(&runs[1].content, RunContent::Image(_)), "{runs:?}");
    }

    /// An HTML block in a quote is a quote paragraph: the quote's style, the
    /// underline on its own run only.
    /// 이것을 실패시키는 것: 블록 글을 인용 밖 스타일로 넣기.
    #[test]
    fn html_block_in_a_quote_keeps_the_quote_style() {
        let quote = MdDecoder::decode_with_default("> plain").unwrap();
        let body = MdDecoder::decode_with_default("plain").unwrap();
        assert_ne!(
            quote.document.sections()[0].paragraphs[0].style_ref,
            body.document.sections()[0].paragraphs[0].style_ref,
            "the quote style must differ from the body's for this test to see it"
        );
        let md = MdDecoder::decode_with_default("> <!-- chart --><u>a</u> b").unwrap();
        let (p, plain) =
            (&md.document.sections()[0].paragraphs[0], &quote.document.sections()[0].paragraphs[0]);
        assert_eq!((p.para_shape_id, &p.style_ref), (plain.para_shape_id, &plain.style_ref));
        let found: Vec<(String, bool)> = run_shapes(&md)
            .into_iter()
            .map(|(t, c)| (t, c.underline_type == UnderlineType::Bottom))
            .collect();
        assert_eq!(found, [("a".to_string(), true), (" b".to_string(), false)]);
    }

    /// A comment at the head of a note definition comes as an HTML block
    /// inside it (the encoder writes it there): it is read as in the body,
    /// the text after it is the definition's own paragraph.
    /// 이것을 실패시키는 것: 정의 수집 앞에서 HTML 을 가로채지 않기 · 블록 끝에서 정의
    /// 문단을 닫지 않기.
    #[test]
    fn note_definition_reads_a_leading_comment_block() {
        let md =
            MdDecoder::decode_with_default("x[^1]\n\n[^1]: <!-- chart -->remaining\n\n    more")
                .unwrap();
        assert_eq!(md.warnings, vec![MdWarning::ContentLost { kind: "chart" }]);
        let note = md.document.sections()[0].paragraphs[0]
            .runs
            .iter()
            .find_map(|r| match &r.content {
                RunContent::Control(c) => match c.as_ref() {
                    Control::Footnote { paragraphs, .. } => {
                        Some(paragraphs.iter().map(|p| p.text_content()).collect::<Vec<_>>())
                    }
                    _ => None,
                },
                _ => None,
            })
            .unwrap();
        assert_eq!(note, ["remaining", "more"]);
    }

    /// How pulldown-cmark hands the encoder's HTML to the decoder, pinned
    /// for #281: an inline tag is its own `InlineHtml` event, the text
    /// between tags ordinary events; an HTML table is one `HtmlBlock` with
    /// one `Html` event per physical line, a cell's formatting inside that
    /// line's string; a comment in a paragraph is `InlineHtml`, one on its
    /// own line an `HtmlBlock`.
    /// 이것을 실패시키는 것: 연속한 `Html` 줄 이벤트를 하나로 합쳐 보기.
    #[test]
    fn html_event_shapes_are_pinned() {
        use pulldown_cmark::CowStr;
        let events = |md: &str| -> Vec<Event<'static>> {
            Parser::new_ext(md, crate::encoder::md_options()).map(Event::into_static).collect()
        };
        let html = |s: &str| Event::Html(CowStr::from(s.to_string()));
        let inline = |s: &str| Event::InlineHtml(CowStr::from(s.to_string()));
        let text = |s: &str| Event::Text(CowStr::from(s.to_string()));
        let para = |inner: Vec<Event<'static>>| {
            let mut out = vec![Event::Start(Tag::Paragraph)];
            out.extend(inner);
            out.push(Event::End(TagEnd::Paragraph));
            out
        };
        let block = |lines: &[&str]| {
            let mut out = vec![Event::Start(Tag::HtmlBlock)];
            out.extend(lines.iter().map(|l| html(l)));
            out.push(Event::End(TagEnd::HtmlBlock));
            out
        };
        assert_eq!(
            events("a <u>b</u><br>z<!-- memo: m -->"),
            para(vec![
                text("a "),
                inline("<u>"),
                text("b"),
                inline("</u>"),
                inline("<br>"),
                text("z"),
                inline("<!-- memo: m -->"),
            ])
        );
        assert_eq!(
            events("<table>\n<tbody>\n<tr>\n  <td>**raw** <strong>x</strong></td>\n</tr>\n</tbody>\n</table>"),
            block(&[
                "<table>\n",
                "<tbody>\n",
                "<tr>\n",
                "  <td>**raw** <strong>x</strong></td>\n",
                "</tr>\n",
                "</tbody>\n",
                "</table>",
            ])
        );
        assert_eq!(events("<!-- chart -->"), block(&["<!-- chart -->"]));
    }

    #[test]
    fn decode_table_cell_link_preserves_control_run() {
        let template = default_template();
        let markdown = "| Link |\n|---|\n| [Rust](https://www.rust-lang.org) |";
        let doc = MdDecoder::decode(markdown, &template).unwrap().document;

        let section = &doc.sections()[0];
        let table_run = section
            .paragraphs
            .iter()
            .flat_map(|p| p.runs.iter())
            .find_map(|run| run.content.as_table())
            .expect("table run");

        // row 0 is the GFM header ("Link"); the link data cell is row 1.
        let cell_paragraph = &table_run.rows[1].cells[0].paragraphs[0];
        assert!(cell_paragraph.runs.iter().any(|run| matches!(
            run.content,
            RunContent::Control(ref ctrl)
                if matches!(
                    ctrl.as_ref(),
                    Control::Hyperlink { text, url }
                        if text == "Rust" && url == "https://www.rust-lang.org"
                )
        )));

        let top_level_control_count = section
            .paragraphs
            .iter()
            .flat_map(|p| p.runs.iter())
            .filter(|run| matches!(run.content, RunContent::Control(_)))
            .count();
        assert_eq!(top_level_control_count, 0);
    }

    #[test]
    fn decode_table_cell_image_preserves_image_run() {
        let template = default_template();
        let markdown = "| Img |\n|---|\n| ![logo](logo.png) |";
        let doc = MdDecoder::decode(markdown, &template).unwrap().document;

        let table = doc.sections()[0].paragraphs[0].runs[0].content.as_table().unwrap();
        // row 0 is the GFM header ("Img"); the image data cell is row 1.
        let cell_runs = &table.rows[1].cells[0].paragraphs[0].runs;
        assert!(cell_runs.iter().any(
            |run| matches!(run.content, RunContent::Image(ref img) if img.path == "logo.png")
        ));
    }

    #[test]
    fn decode_definition_list_returns_unsupported_structure_error() {
        let template = default_template();
        let markdown = "Term\n: Definition";
        let err = MdDecoder::decode(markdown, &template).unwrap_err();

        assert!(matches!(
            err,
            MdError::UnsupportedStructure { ref detail }
                if detail.contains("definition list")
        ));
    }

    #[test]
    fn decode_raw_html_returns_unsupported_structure_error() {
        let template = default_template();
        // A table tag outside a table is raw HTML too.
        // 이것을 실패시키는 것: 표 밖 표 태그를 서식처럼 받기.
        for markdown in ["<div>raw</div>", "a <td>b</td>"] {
            let err = MdDecoder::decode(markdown, &template).unwrap_err();
            assert!(
                matches!(
                    err,
                    MdError::UnsupportedStructure { ref detail }
                        if detail.contains("raw HTML")
                ),
                "{markdown}"
            );
        }
    }

    #[test]
    fn decode_lossless_reconstructs_core_structure() {
        let mut draft = Document::new();
        draft.metadata_mut().title = Some("Lossless".to_string());
        draft.add_section(Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![
                    Run::text("A", CharShapeIndex::new(3)),
                    Run::control(
                        Control::Hyperlink {
                            text: "Rust".to_string(),
                            url: "https://www.rust-lang.org".to_string(),
                        },
                        CharShapeIndex::new(4),
                    ),
                ],
                ParaShapeIndex::new(2),
            )],
            PageSettings::a4(),
        ));

        let validated = draft.validate().unwrap();
        let markdown = MdEncoder::encode_lossless(&validated).unwrap();
        let decoded = MdDecoder::decode_lossless(&markdown).unwrap();

        assert_eq!(decoded.metadata().title.as_deref(), Some("Lossless"));
        assert_eq!(decoded.sections().len(), 1);
        assert_eq!(decoded.sections()[0].paragraphs[0].para_shape_id.get(), 2);
        assert!(decoded.sections()[0].paragraphs[0].runs.iter().any(|run| matches!(
            run.content,
            RunContent::Control(ref ctrl)
                if matches!(
                    ctrl.as_ref(),
                    Control::Hyperlink { text, url }
                        if text == "Rust" && url == "https://www.rust-lang.org"
                )
        )));
    }

    #[test]
    fn decode_lossless_preserves_exact_hwpunit_geometry() {
        let mut page = PageSettings::a4();
        page.width = HwpUnit::new(59_529).unwrap();
        page.height = HwpUnit::new(84_190).unwrap();
        page.margin_left = HwpUnit::new(5_671).unwrap();

        let mut draft = Document::new();
        draft.add_section(Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::text("x", CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            page,
        ));

        let encoded = MdEncoder::encode_lossless(&draft.validate().unwrap()).unwrap();
        let decoded = MdDecoder::decode_lossless(&encoded).unwrap();
        let restored = decoded.sections()[0].page_settings;

        assert_eq!(restored.width.as_i32(), 59_529);
        assert_eq!(restored.height.as_i32(), 84_190);
        assert_eq!(restored.margin_left.as_i32(), 5_671);
    }

    /// `![x]()` alone or inside text: no picture, one "could not be read"
    /// warning, and the document still validates. A named target is kept
    /// and warns nothing here.
    /// 이것을 실패시키는 것: `end_image_tag` 의 빈 대상 갈래 삭제, 또는 경고를
    /// 남기고 그림도 넣기.
    #[test]
    fn empty_image_target_is_left_out_and_reported() {
        let pictures = |doc: &Document| {
            let mut n = 0;
            doc.for_each_paragraph(|p| {
                n += p.runs.iter().filter(|r| matches!(r.content, RunContent::Image(_))).count();
            });
            n
        };
        for markdown in ["![로고]()\n\n본문\n", "앞 ![로고]() 뒤\n"] {
            let decoded = MdDecoder::decode_with_default(markdown).unwrap();
            assert_eq!(pictures(&decoded.document), 0, "{markdown:?}");
            assert_eq!(
                decoded.warnings,
                [MdWarning::ImageEmbedSkipped {
                    src: String::new(),
                    reason: crate::embed::ImageEmbedSkipReason::Unreadable,
                }],
                "{markdown:?}"
            );
            assert_eq!(
                decoded.warnings[0].to_string(),
                "image \"\" not embedded (file unreadable) — image dropped"
            );
            decoded.document.validate().unwrap();
        }
        let named = MdDecoder::decode_with_default("![로고](a.png)\n").unwrap();
        assert_eq!(pictures(&named.document), 1);
        assert!(named.warnings.is_empty());
    }

    #[test]
    fn decode_with_default_uses_builtin_template() {
        let result = MdDecoder::decode_with_default("# 제목\n\n본문입니다.").unwrap();
        assert!(!result.document.sections().is_empty());
        assert!(result.style_registry.font_count() > 0);
    }

    #[test]
    fn decode_file_with_default_reads_and_decodes() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("simple_body.md");
        let result = MdDecoder::decode_file_with_default(path).unwrap();
        assert_eq!(result.document.metadata().title.as_deref(), Some("Simple Body Test"));
    }

    #[test]
    fn h1_heading_uses_selected_entry() {
        let template = default_template();
        let result = MdDecoder::decode("# 제목", &template).unwrap();
        let section = &result.document.sections()[0];
        assert_eq!(
            section.paragraphs[0].style_ref,
            Some(result.style_registry.get_style("heading1").unwrap().style_ref())
        );
    }

    #[test]
    fn all_heading_levels_use_selected_entries() {
        let template = default_template();
        for level in 1u8..=6 {
            let md = format!("{} 제목{level}", "#".repeat(level as usize));
            let result = MdDecoder::decode(&md, &template).unwrap();
            let section = &result.document.sections()[0];
            assert_eq!(
                section.paragraphs[0].style_ref,
                Some(
                    result
                        .style_registry
                        .get_style(&format!("heading{level}"))
                        .unwrap()
                        .style_ref()
                ),
                "H{level} should map to style_ref {}",
                (level as usize) + 1
            );
        }
    }

    #[test]
    fn body_paragraph_uses_selected_entry() {
        let template = default_template();
        let result = MdDecoder::decode("본문입니다.", &template).unwrap();
        let section = &result.document.sections()[0];
        assert_eq!(
            section.paragraphs[0].style_ref,
            Some(result.style_registry.get_style("body").unwrap().style_ref())
        );
    }

    // -----------------------------------------------------------------------
    // inline formatting stack (bold/italic/strikethrough)
    // -----------------------------------------------------------------------

    /// Finds the body-style section paragraph containing `needle`.
    fn body_para_with<'a>(
        doc: &'a hwpforge_core::document::Document<hwpforge_core::Draft>,
        needle: &str,
    ) -> &'a hwpforge_core::paragraph::Paragraph {
        doc.sections()[0]
            .paragraphs
            .iter()
            .find(|p| p.text_content().contains(needle))
            .expect("paragraph containing needle")
    }

    #[test]
    fn bold_run_derives_char_shape() {
        let template = default_template();
        let result = MdDecoder::decode("text **bold** tail", &template).unwrap();
        let para = body_para_with(&result.document, "bold");
        let texts: Vec<_> = para.runs.iter().filter_map(|r| r.content.plain_text()).collect();
        assert_eq!(texts, vec!["text ", "bold", " tail"]);
        let base = para.runs[0].char_shape_id;
        let derived = para.runs[1].char_shape_id;
        assert_ne!(base, derived, "bold run must use a derived char shape");
        assert_eq!(para.runs[2].char_shape_id, base, "tail returns to base shape");
        let cs = result.style_registry.char_shape(derived).expect("derived shape registered");
        assert!(cs.bold);
        assert!(!cs.italic);
    }

    #[test]
    fn italic_run_derives_char_shape() {
        let template = default_template();
        let result = MdDecoder::decode("a *it* b", &template).unwrap();
        let para = body_para_with(&result.document, "it");
        let cs = result
            .style_registry
            .char_shape(para.runs[1].char_shape_id)
            .expect("derived shape registered");
        assert!(cs.italic);
        assert!(!cs.bold);
    }

    #[test]
    fn strikethrough_run_derives_char_shape() {
        let template = default_template();
        let result = MdDecoder::decode("a ~~gone~~ b", &template).unwrap();
        let para = body_para_with(&result.document, "gone");
        let cs = result
            .style_registry
            .char_shape(para.runs[1].char_shape_id)
            .expect("derived shape registered");
        assert_ne!(cs.strikeout_shape, hwpforge_foundation::StrikeoutShape::None);
    }

    #[test]
    fn nested_bold_italic_combines() {
        let template = default_template();
        let result = MdDecoder::decode("**bold *both***", &template).unwrap();
        let para = body_para_with(&result.document, "both");
        let texts: Vec<_> = para.runs.iter().filter_map(|r| r.content.plain_text()).collect();
        assert_eq!(texts, vec!["bold ", "both"]);
        let bold_cs = result.style_registry.char_shape(para.runs[0].char_shape_id).unwrap();
        assert!(bold_cs.bold && !bold_cs.italic);
        let both_cs = result.style_registry.char_shape(para.runs[1].char_shape_id).unwrap();
        assert!(both_cs.bold && both_cs.italic);
    }

    #[test]
    fn same_format_combo_reuses_derived_shape() {
        let template = default_template();
        let before =
            MdDecoder::decode("plain", &template).unwrap().style_registry.char_shape_count();
        let result = MdDecoder::decode("**a** x **b**", &template).unwrap();
        let para = body_para_with(&result.document, "a");
        assert_eq!(
            para.runs[0].char_shape_id, para.runs[2].char_shape_id,
            "identical combos share one derived shape"
        );
        assert_eq!(
            result.style_registry.char_shape_count(),
            before + 1,
            "exactly one derived shape for one combo"
        );
    }

    #[test]
    fn unformatted_text_adds_no_derived_shapes() {
        let template = default_template();
        let before =
            MdDecoder::decode("plain", &template).unwrap().style_registry.char_shape_count();
        let after =
            MdDecoder::decode("plain again", &template).unwrap().style_registry.char_shape_count();
        assert_eq!(before, after, "no formatting => registry untouched");
    }

    #[test]
    fn formatting_inside_heading_derives_from_heading_base() {
        let template = default_template();
        let (mapping, _) = resolve_mapping(&template).unwrap();
        let result = MdDecoder::decode("# head **bold**", &template).unwrap();
        let para = &result.document.sections()[0].paragraphs[0];
        assert_eq!(para.runs[0].char_shape_id, mapping.heading1.char_shape_id);
        let derived = result.style_registry.char_shape(para.runs[1].char_shape_id).unwrap();
        assert!(derived.bold);
    }

    // -----------------------------------------------------------------------
    // footnote / endnote decoding
    // -----------------------------------------------------------------------

    use hwpforge_core::control::Control;

    /// Collects `(is_endnote, body_paragraph_texts)` for every note control in
    /// document order (body paragraphs + table cells, source order).
    fn collect_notes(
        doc: &hwpforge_core::document::Document<hwpforge_core::Draft>,
    ) -> Vec<(bool, Vec<String>)> {
        fn walk(paras: &[Paragraph], out: &mut Vec<(bool, Vec<String>)>) {
            for p in paras {
                for run in &p.runs {
                    match &run.content {
                        RunContent::Control(c) => match c.as_ref() {
                            Control::Footnote { paragraphs, .. } => {
                                out.push((
                                    false,
                                    paragraphs.iter().map(|b| b.text_content()).collect(),
                                ));
                                walk(paragraphs, out);
                            }
                            Control::Endnote { paragraphs, .. } => {
                                out.push((
                                    true,
                                    paragraphs.iter().map(|b| b.text_content()).collect(),
                                ));
                                walk(paragraphs, out);
                            }
                            _ => {}
                        },
                        RunContent::Table(t) => {
                            for row in &t.rows {
                                for cell in &row.cells {
                                    walk(&cell.paragraphs, out);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        let mut out = Vec::new();
        for section in doc.sections() {
            walk(&section.paragraphs, &mut out);
        }
        out
    }

    #[test]
    fn basic_footnote_resolves_at_reference_site() {
        let template = default_template();
        let result = MdDecoder::decode("본문[^1] 끝\n\n[^1]: 각주 본문\n", &template).unwrap();
        let notes = collect_notes(&result.document);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0], (false, vec!["각주 본문".to_string()]));
        // 참조 지점: 본문 문단 안 inline control
        let para = &result.document.sections()[0].paragraphs[0];
        assert!(para.text_content().contains("본문"));
        assert!(para
            .runs
            .iter()
            .any(|r| matches!(&r.content, RunContent::Control(c) if c.is_footnote())));
    }

    #[test]
    fn undefined_reference_stays_literal_text() {
        // 파서 동작: 정의 없는 참조는 이벤트가 아니라 평문으로 강등된다.
        let template = default_template();
        let result = MdDecoder::decode("본문[^nodef] 끝\n", &template).unwrap();
        let text = result.document.sections()[0].paragraphs[0].text_content();
        assert!(text.contains("[^nodef]"), "literal must be preserved: {text}");
        assert!(collect_notes(&result.document).is_empty());
    }

    #[test]
    fn orphan_definition_is_typed_error() {
        let template = default_template();
        let err = MdDecoder::decode("본문뿐\n\n[^orphan]: 아무도 안 씀\n", &template).unwrap_err();
        assert!(
            matches!(&err, MdError::OrphanNoteDefinition { label } if label == "orphan"),
            "got: {err:?}"
        );
    }

    #[test]
    fn duplicate_definition_is_typed_error() {
        let template = default_template();
        let err =
            MdDecoder::decode("본문[^1]\n\n[^1]: 첫째\n\n[^1]: 둘째\n", &template).unwrap_err();
        assert!(matches!(&err, MdError::DuplicateNoteDefinition { label } if label == "1"));
    }

    #[test]
    // 이것을 실패시키는 것: 본문 유무 검사를 항상 true로 고정.
    fn empty_definition_is_typed_error() {
        let template = default_template();
        for md in [
            "본문[^1]\n\n[^1]: &#32;&#9;  \n    &#32;&#8195;\n",
            "본문[^1]\n\n[^1]:\n",
            "본문[^1]\n\n[^1]:  \t\n    \t\n",
        ] {
            let err = MdDecoder::decode(md, &template).unwrap_err();
            assert!(
                matches!(&err, MdError::EmptyNoteDefinition { label } if label == "1"),
                "got: {err:?} for {md:?}"
            );
        }
    }

    #[test]
    // 이것을 실패시키는 것: 각 문단의 첫 run만 검사.
    fn definition_after_whitespace_run_preserves_body() {
        let template = default_template();
        let md = "본문[^1]\n\n[^1]: &#32;**글자**\n";
        let result = MdDecoder::decode(md, &template).unwrap();
        assert_eq!(collect_notes(&result.document), vec![(false, vec![" 글자".to_string()])]);
        let paragraphs = result.document.sections()[0].paragraphs[0]
            .runs
            .iter()
            .find_map(|run| match &run.content {
                RunContent::Control(c) => match c.as_ref() {
                    Control::Footnote { paragraphs, .. } => Some(paragraphs),
                    _ => None,
                },
                _ => None,
            })
            .expect("footnote control must exist");
        let runs = &paragraphs[0].runs;
        assert_eq!(runs.len(), 2, "formatting must split whitespace and text runs");
        assert_eq!(runs[0].content.plain_text().as_deref(), Some(" "));
        assert_eq!(runs[1].content.plain_text().as_deref(), Some("글자"));
        assert!(result.style_registry.char_shape(runs[1].char_shape_id).unwrap().bold);
    }

    #[test]
    // 이것을 실패시키는 것: 정의의 첫 문단만 검사.
    fn definition_after_whitespace_paragraph_is_registered() {
        let template = default_template();
        let md = "본문[^1]\n\n[^1]: &#32;\n\n    둘째 문단\n";
        let result = MdDecoder::decode(md, &template).unwrap();
        assert_eq!(
            collect_notes(&result.document),
            vec![(false, vec![" ".to_string(), "둘째 문단".to_string()])]
        );
    }

    // 이것을 실패시키는 것: 정의 안 참조를 다시 거부하기.
    #[test]
    fn nested_reference_preserves_inner_content() {
        let decoded =
            MdDecoder::decode_with_default("본문[^1]\n\n[^1]: 안에서[^2] 참조\n\n[^2]: 둘째\n")
                .unwrap();
        assert_eq!(
            collect_notes(&decoded.document),
            vec![(false, vec!["안에서 참조".into()]), (false, vec!["둘째".into()])]
        );
    }

    // 이것을 실패시키는 것: 정의의 목록 또는 코드 블록 진입을 다시 거부하기.
    #[test]
    fn block_content_stays_in_definition() {
        for (source, texts) in [
            (
                "본문[^1]\n\n[^1]: 머리\n\n    - 항목\n",
                vec!["머리".to_string(), "항목".to_string()],
            ),
            (
                "본문[^1]\n\n[^1]: 머리\n\n    ```\n    code\n    ```\n",
                vec!["머리".to_string(), "code".to_string()],
            ),
        ] {
            let md = MdDecoder::decode_with_default(source).unwrap();
            assert_eq!(collect_notes(&md.document), vec![(false, texts)]);
        }
    }

    #[test]
    fn definition_before_reference_is_fine() {
        let template = default_template();
        let result = MdDecoder::decode("[^1]: 본문 먼저\n\n참조[^1]\n", &template).unwrap();
        let notes = collect_notes(&result.document);
        assert_eq!(notes, vec![(false, vec!["본문 먼저".to_string()])]);
    }

    #[test]
    fn e_prefix_label_is_endnote_others_footnote() {
        let template = default_template();
        let md = "가[^e1] 나[^1] 다[^note] 라[^example]\n\n[^e1]: 미주\n\n[^1]: 각주하나\n\n[^note]: 각주둘\n\n[^example]: 각주셋\n";
        let result = MdDecoder::decode(md, &template).unwrap();
        let kinds: Vec<bool> = collect_notes(&result.document).iter().map(|(e, _)| *e).collect();
        assert_eq!(kinds, vec![true, false, false, false], "only e<digits> is an endnote");
    }

    #[test]
    fn same_label_multi_reference_duplicates_body() {
        let template = default_template();
        let result = MdDecoder::decode("가[^1] 나[^1]\n\n[^1]: 공유 본문\n", &template).unwrap();
        let notes = collect_notes(&result.document);
        assert_eq!(notes.len(), 2, "each reference gets its own note control");
        assert_eq!(notes[0].1, notes[1].1);
    }

    #[test]
    fn table_cell_and_body_references_resolve_in_source_order() {
        let template = default_template();
        let md = "| a | b |\n|---|---|\n| 셀[^1] | x |\n\n본문[^2]\n\n[^1]: 셀 각주\n\n[^2]: 본문 각주\n";
        let result = MdDecoder::decode(md, &template).unwrap();
        let notes = collect_notes(&result.document);
        assert_eq!(
            notes,
            vec![(false, vec!["셀 각주".to_string()]), (false, vec!["본문 각주".to_string()])],
            "cell note (source-first) must resolve before body note"
        );
    }

    #[test]
    fn multiparagraph_definition_keeps_paragraphs() {
        let template = default_template();
        let md = "본문[^1]\n\n[^1]: 첫 문단\n\n    둘째 문단\n\n    셋째 문단\n";
        let result = MdDecoder::decode(md, &template).unwrap();
        let notes = collect_notes(&result.document);
        assert_eq!(
            notes[0].1,
            vec!["첫 문단".to_string(), "둘째 문단".to_string(), "셋째 문단".to_string()]
        );
    }

    #[test]
    fn definition_body_keeps_inline_formatting_runs() {
        let template = default_template();
        let result = MdDecoder::decode("본문[^1]\n\n[^1]: 여기 **굵게** 끝\n", &template).unwrap();
        let doc = &result.document;
        let mut found = false;
        for p in &doc.sections()[0].paragraphs {
            for run in &p.runs {
                if let RunContent::Control(c) = &run.content {
                    if let Control::Footnote { paragraphs, .. } = c.as_ref() {
                        let body = &paragraphs[0];
                        assert!(body.runs.len() >= 3, "formatting must split runs");
                        let bold_run = &body.runs[1];
                        let cs = result
                            .style_registry
                            .char_shape(bold_run.char_shape_id)
                            .expect("derived shape");
                        assert!(cs.bold, "bold must survive inside note body");
                        found = true;
                    }
                }
            }
        }
        assert!(found, "footnote control must exist");
    }

    #[test]
    fn mixed_notes_preserve_order_and_kind() {
        let template = default_template();
        let md = "가[^1] 나[^e1] 다[^2]\n\n[^1]: 각주 하나\n\n[^e1]: 미주 하나\n\n[^2]: 각주 둘\n";
        let result = MdDecoder::decode(md, &template).unwrap();
        let notes = collect_notes(&result.document);
        assert_eq!(
            notes,
            vec![
                (false, vec!["각주 하나".to_string()]),
                (true, vec!["미주 하나".to_string()]),
                (false, vec!["각주 둘".to_string()])
            ]
        );
    }

    #[test]
    fn case_folded_labels_link_and_classify_together() {
        // 파서는 라벨을 UniCase 로 연결한다 — 분류·매칭도 동일 기준.
        let template = default_template();
        let result = MdDecoder::decode("본문[^E1]\n\n[^e1]: 미주 본문\n", &template).unwrap();
        let notes = collect_notes(&result.document);
        assert_eq!(notes, vec![(true, vec!["미주 본문".to_string()])]);
    }

    #[test]
    fn note_body_style_uses_footnote_style_slot() {
        // 선택한 각주 기본형의 문단 모양을 사용한다.
        let template = default_template();
        let result = MdDecoder::decode("본문[^1]\n\n[^1]: 각주 본문\n", &template).unwrap();
        let notes_style =
            result.style_registry.get_style("footnote").expect("derived footnote style");
        let doc = &result.document;
        let mut checked = false;
        for p in &doc.sections()[0].paragraphs {
            for run in &p.runs {
                if let RunContent::Control(c) = &run.content {
                    if let Control::Footnote { paragraphs, .. } = c.as_ref() {
                        assert_eq!(paragraphs[0].para_shape_id, notes_style.para_shape_id);
                        checked = true;
                    }
                }
            }
        }
        assert!(checked);
    }

    #[test]
    // 이것을 실패시키는 것: 인라인 텍스트 런의 바이트 또는 평문 없는 런의 구조 비용을 제외.
    fn definition_cost_matches_paragraph_text_and_structure() {
        use hwpforge_core::inline::{InlineSegment, InlineTabAttr, InlineText};

        let template = default_template();
        let (mapping, mut registry) = resolve_mapping(&template).unwrap();
        let mut state = DecoderState::new(&mapping, &mut registry);
        state.start_footnote_definition("1").unwrap();
        let capture = &mut state.frame;
        let style = capture.base_style;
        capture.paragraphs = vec![
            Paragraph::with_runs(
                vec![Run::text("가", style.char_shape_id), Run::text("ab", style.char_shape_id)],
                style.para_shape_id,
            ),
            Paragraph::with_runs(vec![], style.para_shape_id),
            Paragraph::with_runs(
                vec![
                    Run::text("끝", style.char_shape_id),
                    Run::control(
                        Control::Footnote { inst_id: None, paragraphs: vec![] },
                        style.char_shape_id,
                    ),
                    Run {
                        content: RunContent::InlineText(InlineText::from_segments([
                            InlineSegment::Tab(InlineTabAttr {
                                width: HwpUnit::new(1000).unwrap(),
                                leader: 1,
                                tab_type: 0,
                            }),
                            InlineSegment::Plain("Z".to_string()),
                        ])),
                        char_shape_id: style.char_shape_id,
                    },
                ],
                style.para_shape_id,
            ),
        ];
        state.finish_footnote_definition().unwrap();

        assert_eq!(
            state.note_definitions[&UniCase::new("1".to_string())].cost,
            586 // 3 paragraphs + 5 runs + one Control, and 10 text bytes.
        );
    }

    #[test]
    // 이것을 실패시키는 것: 저장한 정의 비용을 0으로 고정.
    fn expansion_budget_rejects_pathological_duplication() {
        let template = default_template();
        // 큰 본문 1개를 다수 참조 — 전개 총량이 예산을 넘으면 typed 에러.
        let big = "가".repeat(600_000);
        let refs: String = (0..20).map(|_| "x[^1] ").collect();
        let md = format!("{refs}\n\n[^1]: {big}\n");
        let err = MdDecoder::decode(&md, &template).unwrap_err();
        assert!(matches!(&err, MdError::NoteExpansionBudgetExceeded { .. }), "got: {err:?}");
    }

    /// A body of many empty paragraphs (kept because a chart comment was
    /// left out) copied per reference costs its paragraphs and runs: 200
    /// such paragraphs referenced 1,000 times pass the budget, though their
    /// text is empty. The same body referenced once is read.
    /// 이것을 실패시키는 것: 글 바이트만 세기.
    #[test]
    fn empty_note_paragraphs_count_against_the_budget() {
        let started = std::time::Instant::now();
        let body = "\n\n    **<u></u>**".repeat(200);
        let note =
            |refs: usize| format!("{}\n\n[^1]: <!-- chart -->{body}\n", "x[^1]".repeat(refs));
        assert!(MdDecoder::decode_with_default(&note(1)).is_ok());
        let err = MdDecoder::decode_with_default(&note(1_000)).unwrap_err();
        assert!(matches!(&err, MdError::NoteExpansionBudgetExceeded { .. }), "got: {err:?}");
        assert!(started.elapsed() < std::time::Duration::from_secs(3));
    }
    // 이것을 실패시키는 것: mapping의 각주 또는 미주 운반을 본문·예약 이름 조회로 대체.
    #[test]
    fn decoder_state_takes_each_selected_note_directly_from_mapping() {
        let template = Template::from_yaml(concat!(
            "meta: {name: notes}\n",
            "styles:\n",
            "  body: {char_shape: {font: Arial, size: 10pt}}\n",
            "  note_text: {char_shape: {font: Arial, size: 11pt}}\n",
            "  end_text: {char_shape: {font: Arial, size: 12pt}}\n",
            "markdown_mapping: {footnote: note_text, endnote: end_text}\n",
        ))
        .unwrap();
        let (mapping, mut registry) = crate::mapper::resolve_mapping(&template).unwrap();
        let state = DecoderState::new(&mapping, &mut registry);
        assert_eq!(
            (
                state.footnote_style.style_ref.get(),
                state.footnote_style.char_shape_id.get(),
                state.footnote_style.para_shape_id.get()
            ),
            (1, 1, 1)
        );
        assert_eq!(
            (
                state.endnote_style.style_ref.get(),
                state.endnote_style.char_shape_id.get(),
                state.endnote_style.para_shape_id.get()
            ),
            (2, 2, 2)
        );
    }
}

#[cfg(test)]
mod context_tests;
