//! Document sections.
//!
//! A [`Section`] is a contiguous block of paragraphs sharing the same
//! [`PageSettings`]. Typical HWP documents have one section, but
//! complex reports may mix portrait and landscape sections.
//!
//! # Examples
//!
//! ```
//! use hwpforge_core::section::Section;
//! use hwpforge_core::PageSettings;
//! use hwpforge_core::paragraph::Paragraph;
//! use hwpforge_core::run::Run;
//! use hwpforge_foundation::{CharShapeIndex, ParaShapeIndex};
//!
//! let mut section = Section::new(PageSettings::a4());
//! section.add_paragraph(Paragraph::with_runs(
//!     vec![Run::text("Hello", CharShapeIndex::new(0))],
//!     ParaShapeIndex::new(0),
//! ));
//! assert_eq!(section.paragraph_count(), 1);
//! ```

use hwpforge_foundation::{
    ApplyPageType, HwpUnit, NumberFormatType, NumberingIndex, PageNumberPosition, ShowMode,
    TextDirection,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::column::ColumnSettings;
use crate::page::PageSettings;
use crate::paragraph::Paragraph;

// ---------------------------------------------------------------------------
// Visibility
// ---------------------------------------------------------------------------

/// Controls visibility of headers, footers, master pages, borders, and fills.
///
/// Maps to `<hp:visibility>` inside `<hp:secPr>`. All flags default to
/// the standard 한글 values (show everything, no hiding).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Visibility {
    /// Hide header on the first page.
    #[serde(default)]
    pub hide_first_header: bool,
    /// Hide footer on the first page.
    #[serde(default)]
    pub hide_first_footer: bool,
    /// Hide master page on the first page.
    #[serde(default)]
    pub hide_first_master_page: bool,
    /// Hide page number on the first page.
    #[serde(default)]
    pub hide_first_page_num: bool,
    /// Hide empty line on the first page.
    #[serde(default)]
    pub hide_first_empty_line: bool,
    /// Show line numbers in the section.
    #[serde(default)]
    pub show_line_number: bool,
    /// Border visibility mode.
    #[serde(default)]
    pub border: ShowMode,
    /// Fill visibility mode.
    #[serde(default)]
    pub fill: ShowMode,
}

impl Default for Visibility {
    fn default() -> Self {
        Self {
            hide_first_header: false,
            hide_first_footer: false,
            hide_first_master_page: false,
            hide_first_page_num: false,
            hide_first_empty_line: false,
            show_line_number: false,
            border: ShowMode::ShowAll,
            fill: ShowMode::ShowAll,
        }
    }
}

// ---------------------------------------------------------------------------
// LineNumberShape
// ---------------------------------------------------------------------------

/// Line numbering settings for a section.
///
/// Maps to `<hp:lineNumberShape>` inside `<hp:secPr>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct LineNumberShape {
    /// Restart type as Hancom writes it: 1 = per page, 2 = per section,
    /// 3 = continue from the previous number. 0 is the value this crate writes
    /// for continuous numbering when the source gives none.
    #[serde(default)]
    pub restart_type: u8,
    /// Count by N (show number every N lines, 0 = disabled).
    #[serde(default)]
    pub count_by: u16,
    /// Distance from text to line number (HwpUnit).
    #[serde(default)]
    pub distance: HwpUnit,
    /// Starting line number.
    #[serde(default)]
    pub start_number: u32,
}

// ---------------------------------------------------------------------------
// PageBorderFillEntry
// ---------------------------------------------------------------------------

/// A single page border/fill entry for the section.
///
/// Maps to `<hp:pageBorderFill>` inside `<hp:secPr>`.
/// Standard 한글 documents have 3 entries: BOTH, EVEN, ODD.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageBorderFillEntry {
    /// Which pages this border fill applies to: `"BOTH"`, `"EVEN"`, `"ODD"`.
    pub apply_type: String,
    /// Reference to a borderFill definition (1-based index).
    #[serde(default = "PageBorderFillEntry::default_border_fill_id")]
    pub border_fill_id: u32,
    /// Whether the border is relative to text or paper.
    #[serde(default = "PageBorderFillEntry::default_text_border")]
    pub text_border: String,
    /// Whether header is inside the border.
    #[serde(default)]
    pub header_inside: bool,
    /// Whether footer is inside the border.
    #[serde(default)]
    pub footer_inside: bool,
    /// Fill area: `"PAPER"` or `"PAGE"`.
    #[serde(default = "PageBorderFillEntry::default_fill_area")]
    pub fill_area: String,
    /// Offset from page edge (left, right, top, bottom) in HwpUnit.
    #[serde(default = "PageBorderFillEntry::default_offset")]
    pub offset: [HwpUnit; 4],
}

impl PageBorderFillEntry {
    fn default_border_fill_id() -> u32 {
        1
    }
    fn default_text_border() -> String {
        "PAPER".to_string()
    }
    fn default_fill_area() -> String {
        "PAPER".to_string()
    }
    fn default_offset() -> [HwpUnit; 4] {
        // 1417 HwpUnit ≈ 5mm default offset
        [
            HwpUnit::new(1417).unwrap(),
            HwpUnit::new(1417).unwrap(),
            HwpUnit::new(1417).unwrap(),
            HwpUnit::new(1417).unwrap(),
        ]
    }
}

impl Default for PageBorderFillEntry {
    fn default() -> Self {
        Self {
            apply_type: "BOTH".to_string(),
            border_fill_id: 1,
            text_border: "PAPER".to_string(),
            header_inside: false,
            footer_inside: false,
            fill_area: "PAPER".to_string(),
            offset: Self::default_offset(),
        }
    }
}

// ---------------------------------------------------------------------------
// BeginNum
// ---------------------------------------------------------------------------

/// Which page parity a section starts on.
///
/// Maps to HWPX `<hp:startNum pageStartsOn="BOTH|EVEN|ODD">`. 홀짝 강제
/// 시작은 다중 섹션 쪽번호 연속성 계산의 입력이다 (스키마에
/// 있던 값을 디코더가 폐기하던 것을 승격).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub enum PageStartsOn {
    /// 아무 쪽성에서나 시작한다 (기본).
    #[default]
    Both,
    /// 짝수 쪽에서 시작한다.
    Even,
    /// 홀수 쪽에서 시작한다.
    Odd,
}

/// Starting numbers for various auto-numbering sequences.
///
/// Maps to `<hh:beginNum>` in header.xml and per-section
/// `<hp:startNum>` in section XML.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BeginNum {
    /// Starting page number.
    ///
    /// 섹션 `<hp:startNum>` 의미론 (OWPML §10.6.2): **`0` = 이전 구역에서
    /// 계속**, `n > 0` = 이 구역을 `n` 번부터 재시작. ("기본값 1" 이
    /// 아니다 — serde 기본 1 은 header.xml `<hh:beginNum>` 쪽 관례.)
    #[serde(default = "BeginNum::one")]
    pub page: u32,
    /// Starting footnote number (default: 1).
    #[serde(default = "BeginNum::one")]
    pub footnote: u32,
    /// Starting endnote number (default: 1).
    #[serde(default = "BeginNum::one")]
    pub endnote: u32,
    /// Starting picture number (default: 1).
    #[serde(default = "BeginNum::one")]
    pub pic: u32,
    /// Starting table number (default: 1).
    #[serde(default = "BeginNum::one")]
    pub tbl: u32,
    /// Starting equation number (default: 1).
    #[serde(default = "BeginNum::one")]
    pub equation: u32,
    /// Which page parity this section starts on (`pageStartsOn`).
    #[serde(default, skip_serializing_if = "PageStartsOn::is_default")]
    pub page_starts_on: PageStartsOn,
}

impl PageStartsOn {
    /// serde `skip_serializing_if` 용 기본값 판정.
    fn is_default(&self) -> bool {
        *self == Self::Both
    }
}

impl BeginNum {
    fn one() -> u32 {
        1
    }
}

impl Default for BeginNum {
    fn default() -> Self {
        Self {
            page: 1,
            footnote: 1,
            endnote: 1,
            pic: 1,
            tbl: 1,
            equation: 1,
            page_starts_on: PageStartsOn::Both,
        }
    }
}

// ---------------------------------------------------------------------------
// MasterPage
// ---------------------------------------------------------------------------

/// A master page (background/watermark page) for a section.
///
/// Master pages provide background content rendered behind the main body.
/// In HWPX each one is its own part (`Contents/masterpage{N}.xml`) referenced
/// from `<hp:secPr>`.
///
/// Which pages it covers is [`apply_page_type`](Self::apply_page_type)
/// (`BOTH`, `EVEN`, `ODD`) unless [`special`](Self::special) names the last
/// page or one chosen page. HWPX writes the two in one `type` attribute, so a
/// special scope requires `apply_page_type == Both` (checked by validation).
///
/// # Examples
///
/// ```
/// use hwpforge_core::section::{MasterPage, MasterPageSpecial};
/// use hwpforge_core::paragraph::Paragraph;
/// use hwpforge_foundation::{ApplyPageType, ParaShapeIndex};
///
/// let mut mp = MasterPage::new(ApplyPageType::Both, vec![Paragraph::new(ParaShapeIndex::new(0))]);
/// mp.special = Some(MasterPageSpecial::OptionalPage { page_number: 3 });
/// assert!(!mp.page_front);
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub struct MasterPage {
    /// Which pages this master page applies to.
    pub apply_page_type: ApplyPageType,
    /// Paragraphs composing the master page content.
    pub paragraphs: Vec<Paragraph>,
    /// A scope other than both/even/odd pages: the last page, or one chosen
    /// page. `None` = [`apply_page_type`](Self::apply_page_type) decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub special: Option<MasterPageSpecial>,
    /// Hancom "앞 바탕쪽과 겹침": also draw the master pages that would
    /// otherwise give way to this one on its pages (HWPX `pageDuplicate`).
    #[serde(default)]
    pub page_duplicate: bool,
    /// Hancom "바탕쪽 앞으로": draw this master page in front of the body
    /// instead of behind it (HWPX `pageFront`).
    #[serde(default)]
    pub page_front: bool,
    /// Vertical alignment of the content area (HWPX `<hp:subList vertAlign>`).
    #[serde(default)]
    pub vert_align: hwpforge_foundation::VerticalAlign,
    /// Width of the content area (HWPX `<hp:subList textWidth>`).
    ///
    /// Hancom writes the page's text area. 0 = not given; the encoder then
    /// writes its own default.
    #[serde(default, skip_serializing_if = "HwpUnit::is_zero")]
    pub text_width: HwpUnit,
    /// Height of the content area (HWPX `<hp:subList textHeight>`).
    ///
    /// 0 = not given, as for [`text_width`](Self::text_width).
    #[serde(default, skip_serializing_if = "HwpUnit::is_zero")]
    pub text_height: HwpUnit,
}

/// A master page scope that the both/even/odd [`ApplyPageType`] cannot say.
///
/// # Examples
///
/// ```
/// use hwpforge_core::section::MasterPageSpecial;
///
/// let scope = MasterPageSpecial::OptionalPage { page_number: 2 };
/// assert_ne!(scope, MasterPageSpecial::LastPage);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub enum MasterPageSpecial {
    /// Only the last page of the section (HWPX `type="LAST_PAGE"`).
    LastPage,
    /// Only one chosen page (HWPX `type="OPTIONAL_PAGE"`).
    OptionalPage {
        /// The chosen page number (HWPX `pageNumber`).
        page_number: u32,
    },
}

impl MasterPage {
    /// Creates a new master page with the given page type and paragraphs.
    ///
    /// The other fields start at their defaults: no special scope, not
    /// overlapping, behind the body, top-aligned, area size not given.
    pub fn new(apply_page_type: ApplyPageType, paragraphs: Vec<Paragraph>) -> Self {
        Self {
            apply_page_type,
            paragraphs,
            special: None,
            page_duplicate: false,
            page_front: false,
            vert_align: hwpforge_foundation::VerticalAlign::default(),
            text_width: HwpUnit::ZERO,
            text_height: HwpUnit::ZERO,
        }
    }
}

impl std::fmt::Display for MasterPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self.paragraphs.len();
        let word = if n == 1 { "paragraph" } else { "paragraphs" };
        write!(f, "MasterPage({n} {word}, {:?})", self.apply_page_type)
    }
}

// ---------------------------------------------------------------------------
// HeaderFooter
// ---------------------------------------------------------------------------

/// A header or footer region containing paragraphs.
///
/// In HWPX, headers and footers appear as `<hp:header>` / `<hp:footer>`
/// elements inside `<hp:ctrl>` in the section body. Each contains its own
/// paragraphs and an [`ApplyPageType`] controlling which pages it applies to.
///
/// # Examples
///
/// ```
/// use hwpforge_core::section::HeaderFooter;
/// use hwpforge_core::paragraph::Paragraph;
/// use hwpforge_foundation::{ApplyPageType, ParaShapeIndex};
///
/// let hf = HeaderFooter::new(
///     vec![Paragraph::new(ParaShapeIndex::new(0))],
///     ApplyPageType::Both,
/// );
/// assert_eq!(hf.paragraphs.len(), 1);
/// assert_eq!(hf.apply_page_type, ApplyPageType::Both);
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HeaderFooter {
    /// Paragraphs composing the header/footer content.
    pub paragraphs: Vec<Paragraph>,
    /// Which pages this header/footer applies to.
    pub apply_page_type: ApplyPageType,
    /// 컨테이너(subList) 세로 정렬 (일반 꼬리말 실측 = BOTTOM).
    ///
    /// 밴드 안에서 문단 블록을 어디에 앉히는지 결정한다 — 렌더 재생의
    /// 필수 입력. HWPX `<hp:subList vertAlign>`.
    #[serde(default)]
    pub vert_align: hwpforge_foundation::VerticalAlign,
    /// 컨테이너 텍스트 폭 (HWPX `<hp:subList textWidth>`, 0 = 위임).
    #[serde(default, skip_serializing_if = "HwpUnit::is_zero")]
    pub text_width: HwpUnit,
    /// 컨테이너 텍스트 높이 (HWPX `<hp:subList textHeight>`, 0 = 위임).
    ///
    /// 밴드(margin.header/footer)와 다를 수 있다 — 초과 시 동작은 실측
    /// 전이므로 렌더는 fail-closed 로 다룬다.
    #[serde(default, skip_serializing_if = "HwpUnit::is_zero")]
    pub text_height: HwpUnit,
    /// The body paragraph this header/footer is anchored to: the index into
    /// [`Section::paragraphs`] of the **top-level** paragraph the control
    /// sits in. A header/footer written inside a table cell is anchored to
    /// the top-level paragraph that holds the table.
    ///
    /// Hancom applies a header/footer from the page that paragraph starts on,
    /// not to earlier pages, and a later header/footer of the same page type
    /// replaces an earlier one. `None` means the first paragraph (index 0),
    /// which is how every header/footer was written before this field
    /// existed — decoders write `None` for paragraph 0 too.
    ///
    /// The index goes stale when paragraphs are inserted or removed before
    /// it; [`Document::validate`](crate::Document::validate) rejects an index
    /// that is out of range. `Some(0)` means the same as `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_paragraph: Option<usize>,
}

impl HeaderFooter {
    /// Creates a new header/footer with the given paragraphs and page scope.
    ///
    /// 컨테이너 기하는 기본값(Top/0/0 = 위임)으로 시작한다 — wire 승격은
    /// 디코더가 채운다.
    pub fn new(paragraphs: Vec<Paragraph>, apply_page_type: ApplyPageType) -> Self {
        Self {
            paragraphs,
            apply_page_type,
            vert_align: hwpforge_foundation::VerticalAlign::default(),
            text_width: HwpUnit::ZERO,
            text_height: HwpUnit::ZERO,
            anchor_paragraph: None,
        }
    }

    /// Creates a header/footer applied to **all** pages (both odd and even).
    ///
    /// This is the most common case for simple documents that use a single
    /// header or footer on every page.
    ///
    /// # Examples
    ///
    /// ```
    /// use hwpforge_core::section::HeaderFooter;
    /// use hwpforge_core::paragraph::Paragraph;
    /// use hwpforge_foundation::{ApplyPageType, ParaShapeIndex};
    ///
    /// let hf = HeaderFooter::all_pages(vec![Paragraph::new(ParaShapeIndex::new(0))]);
    /// assert_eq!(hf.apply_page_type, ApplyPageType::Both);
    /// assert_eq!(hf.paragraphs.len(), 1);
    /// ```
    pub fn all_pages(paragraphs: Vec<Paragraph>) -> Self {
        Self::new(paragraphs, ApplyPageType::Both)
    }

    /// Creates a header/footer applied to all pages.
    #[deprecated(since = "0.2.0", note = "Use `all_pages()` instead")]
    pub fn both(paragraphs: Vec<Paragraph>) -> Self {
        Self::all_pages(paragraphs)
    }
}

impl std::fmt::Display for HeaderFooter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self.paragraphs.len();
        let word = if n == 1 { "paragraph" } else { "paragraphs" };
        write!(f, "HeaderFooter({n} {word}, {:?})", self.apply_page_type)
    }
}

// ---------------------------------------------------------------------------
// PageNumber
// ---------------------------------------------------------------------------

/// Page number display settings for a section.
///
/// In HWPX, page numbers appear as `<hp:pageNum>` inside `<hp:ctrl>`.
/// This struct controls position, format, and optional decoration characters.
///
/// # Examples
///
/// ```
/// use hwpforge_core::section::PageNumber;
/// use hwpforge_foundation::{NumberFormatType, PageNumberPosition};
///
/// let pn = PageNumber::new(
///     PageNumberPosition::BottomCenter,
///     NumberFormatType::Digit,
/// );
/// assert_eq!(pn.position, PageNumberPosition::BottomCenter);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageNumber {
    /// Where to display the page number.
    pub position: PageNumberPosition,
    /// Numbering format (digits, roman, etc.).
    pub number_format: NumberFormatType,
    /// Optional decoration string placed around the number
    /// (e.g. `"- "` for `"- 1 -"`). Empty means no decoration.
    pub decoration: String,
}

impl PageNumber {
    /// Derives the legacy section summary from positioned controls. The run
    /// remains the authoritative value and location when encoding.
    pub fn first_in(paragraphs: &[Paragraph]) -> Option<Self> {
        let mut first = None;
        for p in paragraphs {
            p.for_each_paragraph(|q| {
                for run in &q.runs {
                    if let crate::run::RunContent::Control(c) = &run.content {
                        if let crate::control::Control::PageNumber { number } = c.as_ref() {
                            if first.is_none() {
                                first = Some(number.clone());
                            }
                        }
                    }
                }
            });
        }
        first
    }

    /// Creates a new page number with no decoration.
    pub fn new(position: PageNumberPosition, number_format: NumberFormatType) -> Self {
        Self { position, number_format, decoration: String::new() }
    }

    /// Creates a page number at the bottom-center in plain digit format.
    ///
    /// This is the most common page number layout for Korean documents.
    /// Equivalent to `PageNumber::new(PageNumberPosition::BottomCenter, NumberFormatType::Digit)`
    /// with an empty `decoration`.
    ///
    /// # Examples
    ///
    /// ```
    /// use hwpforge_core::section::PageNumber;
    /// use hwpforge_foundation::{NumberFormatType, PageNumberPosition};
    ///
    /// let pn = PageNumber::bottom_center();
    /// assert_eq!(pn.position, PageNumberPosition::BottomCenter);
    /// assert_eq!(pn.number_format, NumberFormatType::Digit);
    /// assert!(pn.decoration.is_empty());
    /// ```
    pub fn bottom_center() -> Self {
        Self {
            position: PageNumberPosition::BottomCenter,
            number_format: NumberFormatType::Digit,
            decoration: String::new(),
        }
    }

    /// Creates a new page number with decoration characters placed around the number.
    ///
    /// # Examples
    ///
    /// ```
    /// use hwpforge_core::section::PageNumber;
    /// use hwpforge_foundation::{NumberFormatType, PageNumberPosition};
    ///
    /// let pn = PageNumber::with_decoration(
    ///     PageNumberPosition::BottomCenter,
    ///     NumberFormatType::Digit,
    ///     "- ",
    /// );
    /// assert_eq!(pn.decoration, "- ");
    /// ```
    pub fn with_decoration(
        position: PageNumberPosition,
        number_format: NumberFormatType,
        decoration: impl Into<String>,
    ) -> Self {
        Self { position, number_format, decoration: decoration.into() }
    }

    /// Creates a new page number with side decoration characters.
    #[deprecated(since = "0.2.0", note = "Use `with_decoration()` instead")]
    pub fn with_side_char(
        position: PageNumberPosition,
        number_format: NumberFormatType,
        side_char: impl Into<String>,
    ) -> Self {
        Self::with_decoration(position, number_format, side_char)
    }
}

impl std::fmt::Display for PageNumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PageNumber({:?}, {:?})", self.position, self.number_format)
    }
}

// ---------------------------------------------------------------------------
// Section
// ---------------------------------------------------------------------------

/// A document section: paragraphs + page geometry.
///
/// This struct is `#[non_exhaustive]`, so outside this crate build it with
/// [`Section::new`] or [`Section::with_paragraphs`], then set its fields instead of using a literal.
///
/// # Examples
///
/// ```
/// use hwpforge_core::section::Section;
/// use hwpforge_core::PageSettings;
/// use hwpforge_core::paragraph::Paragraph;
/// use hwpforge_foundation::ParaShapeIndex;
///
/// let section = Section::with_paragraphs(
///     vec![Paragraph::new(ParaShapeIndex::new(0))],
///     PageSettings::a4(),
/// );
/// assert_eq!(section.paragraph_count(), 1);
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Section {
    /// Ordered paragraphs in this section.
    pub paragraphs: Vec<Paragraph>,
    /// Page dimensions and margins for this section.
    pub page_settings: PageSettings,
    /// Headers for this section, ordered as in HWPX wire (`<hp:header>` × N).
    ///
    /// HWPX allows multiple `<hp:header>` elements in a single section,
    /// differentiated by `applyPageType` (`BOTH` / `ODD` / `EVEN`). HWP5
    /// stores the same information as multiple `head` ctrl records.
    /// Empty `Vec` = "no header on this section".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<HeaderFooter>,
    /// Footers for this section, ordered as in HWPX wire (`<hp:footer>` × N).
    /// See `headers` for the cardinality rationale.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub footers: Vec<HeaderFooter>,
    /// Legacy section-wide page number settings. Decoders derive this summary
    /// from the first positioned `Control::PageNumber`; positioned controls
    /// carry the authoritative values and locations. With no positioned
    /// controls, the encoder emits this setting at the section start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_number: Option<PageNumber>,
    /// Multi-column layout. `None` = single column (default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column_settings: Option<ColumnSettings>,
    /// Visibility flags for headers, footers, borders, etc.
    /// `None` = default visibility (show everything).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<Visibility>,
    /// Line numbering settings. `None` = no line numbers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_number_shape: Option<LineNumberShape>,
    /// Page border/fill entries. `None` = default 3 entries (BOTH/EVEN/ODD with borderFillIDRef=1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_border_fills: Option<Vec<PageBorderFillEntry>>,
    /// Master pages (background content rendered behind the body).
    /// `None` = no master pages (default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master_pages: Option<Vec<MasterPage>>,
    /// Starting numbers for auto-numbering sequences.
    /// `None` = default values (all start at 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub begin_num: Option<BeginNum>,
    /// Text writing direction for this section.
    /// Defaults to [`TextDirection::Horizontal`] (가로쓰기).
    #[serde(default)]
    pub text_direction: TextDirection,
    /// Numbering definition the outline paragraphs of this section use.
    ///
    /// A zero-based position in the document's numbering definitions (the same
    /// position a numbered paragraph list refers to), or `None` when the section
    /// selects no definition. New sections use the first definition. `None`
    /// keeps a source document that selects none; how such a section renders is
    /// not specified. In JSON an absent key means the first definition and
    /// `null` means `None`.
    #[serde(
        default = "Section::first_outline_numbering",
        skip_serializing_if = "Section::is_first_outline_numbering"
    )]
    // Retain the schema default even though serde omits the first selection.
    #[schemars(!skip_serializing_if)]
    pub outline_numbering: Option<NumberingIndex>,
}

impl Section {
    fn first_outline_numbering() -> Option<NumberingIndex> {
        Some(NumberingIndex::new(0))
    }

    fn is_first_outline_numbering(value: &Option<NumberingIndex>) -> bool {
        *value == Self::first_outline_numbering()
    }

    /// Checks this section's maximum semantic nesting depth without recursion.
    ///
    /// Tables, images, shapes, groups, notes, memos and field starts cost one;
    /// image/shape captions cost one more, table captions cost zero. Memo
    /// anchors and field annotations are included. Body, header, footer and
    /// master-page paragraphs start at zero; siblings are not added together.
    /// Empty containers count too. The maximum permitted depth is 32.
    ///
    /// Use this when constructing a section to pass to a patch operation.
    /// [`crate::Document::validate`] applies the same check to every section
    /// in the document before normalization. This borrowed check does not
    /// dispose of the tree.
    ///
    /// # Errors
    /// Returns [`crate::CoreError::InvalidStructure`] with context `nesting_depth`
    /// and the maximum depth and zero-based root location when over the limit.
    pub fn check_nesting_depth(&self) -> crate::CoreResult<()> {
        crate::depth::check(std::slice::from_ref(self))
    }

    /// Whether the legacy page-number setting needs a default anchor.
    pub fn needs_page_number_injection(&self) -> bool {
        self.page_number.is_some() && PageNumber::first_in(&self.paragraphs).is_none()
    }

    /// 이 섹션의 문단을 문서 순서로 방문한다 — 본문 → 머리말 → 꼬리말 →
    /// 바탕쪽, 각 문단은 자신을 먼저 방문한 뒤 run 안으로 내려간다.
    ///
    /// 정확한 재귀 대상(표 셀·표/도형 캡션·각주/미주·메모·묶음 자식)과
    /// **이미지 캡션 문단을 방문하지 않는 알려진 갭**은
    /// [`crate::document::Document::for_each_paragraph_mut`] 문서에 있다.
    pub fn for_each_paragraph_mut<F: FnMut(&mut Paragraph)>(&mut self, mut f: F) {
        self.walk_paragraphs_mut(&mut f);
    }

    /// [`Self::for_each_paragraph_mut`] 의 내부 재귀 본체.
    pub(crate) fn walk_paragraphs_mut(&mut self, f: &mut dyn FnMut(&mut Paragraph)) {
        let roots = self
            .paragraphs
            .iter_mut()
            .chain(
                self.headers
                    .iter_mut()
                    .chain(self.footers.iter_mut())
                    .flat_map(|hf| hf.paragraphs.iter_mut()),
            )
            .chain(self.master_pages.iter_mut().flatten().flat_map(|mp| mp.paragraphs.iter_mut()));
        crate::walk::paragraph_roots_mut(roots.map(crate::walk::NodeMut::Paragraph), f);
    }

    /// Visits every table in this section — body,
    /// headers, footers and master pages, nested containers and run picture
    /// captions included (see [`Paragraph::for_each_table`]).
    pub fn for_each_table<F: FnMut(&crate::table::Table)>(&self, mut f: F) {
        crate::walk::tables(self.all_top_paragraphs().flat_map(|p| p.runs.iter()), &mut f);
    }

    /// [`Self::for_each_table`] 의 가변판 — 방문 대상·순서 동일.
    pub fn for_each_table_mut<F: FnMut(&mut crate::table::Table)>(&mut self, mut f: F) {
        let paragraphs = self
            .paragraphs
            .iter_mut()
            .chain(
                self.headers
                    .iter_mut()
                    .chain(self.footers.iter_mut())
                    .flat_map(|hf| hf.paragraphs.iter_mut()),
            )
            .chain(self.master_pages.iter_mut().flatten().flat_map(|mp| mp.paragraphs.iter_mut()));
        crate::walk::tables_mut(paragraphs.flat_map(|p| p.runs.iter_mut()), &mut f);
    }

    /// Body, header, footer and master-page paragraphs, in that order.
    fn all_top_paragraphs(&self) -> impl Iterator<Item = &Paragraph> {
        self.paragraphs
            .iter()
            .chain(
                self.headers.iter().chain(self.footers.iter()).flat_map(|hf| hf.paragraphs.iter()),
            )
            .chain(self.master_pages.iter().flatten().flat_map(|mp| mp.paragraphs.iter()))
    }

    /// [`Self::for_each_paragraph_mut`] 의 불변 쌍둥이 — 방문 순서와 재귀
    /// 대상이 동일하며, 이미지 캡션 갭도 동일하게 적용된다.
    pub fn for_each_paragraph<F: FnMut(&Paragraph)>(&self, mut f: F) {
        self.walk_paragraphs(&mut f);
    }

    /// [`Self::for_each_paragraph`] 의 내부 재귀 본체.
    ///
    /// [`Self::walk_paragraphs_mut`] 와 순서·재귀 대상이 같아야 한다
    /// (본문 → 머리말 → 꼬리말 → 바탕쪽).
    pub(crate) fn walk_paragraphs(&self, f: &mut dyn FnMut(&Paragraph)) {
        crate::walk::paragraph_roots(
            self.all_top_paragraphs().map(crate::walk::Node::Paragraph),
            f,
        );
    }

    /// Creates an empty section with the given page settings.
    ///
    /// # Examples
    ///
    /// ```
    /// use hwpforge_core::section::Section;
    /// use hwpforge_core::PageSettings;
    ///
    /// let section = Section::new(PageSettings::a4());
    /// assert!(section.is_empty());
    /// ```
    pub fn new(page_settings: PageSettings) -> Self {
        Self {
            paragraphs: Vec::new(),
            page_settings,
            headers: Vec::new(),
            footers: Vec::new(),
            page_number: None,
            column_settings: None,
            visibility: None,
            line_number_shape: None,
            page_border_fills: None,
            master_pages: None,
            begin_num: None,
            text_direction: TextDirection::Horizontal,
            outline_numbering: Self::first_outline_numbering(),
        }
    }

    /// Creates a section with pre-built paragraphs.
    ///
    /// # Examples
    ///
    /// ```
    /// use hwpforge_core::section::Section;
    /// use hwpforge_core::PageSettings;
    /// use hwpforge_core::paragraph::Paragraph;
    /// use hwpforge_foundation::ParaShapeIndex;
    ///
    /// let section = Section::with_paragraphs(
    ///     vec![Paragraph::new(ParaShapeIndex::new(0))],
    ///     PageSettings::letter(),
    /// );
    /// assert_eq!(section.paragraph_count(), 1);
    /// ```
    pub fn with_paragraphs(paragraphs: Vec<Paragraph>, page_settings: PageSettings) -> Self {
        Self {
            paragraphs,
            page_settings,
            headers: Vec::new(),
            footers: Vec::new(),
            page_number: None,
            column_settings: None,
            visibility: None,
            line_number_shape: None,
            page_border_fills: None,
            master_pages: None,
            begin_num: None,
            text_direction: TextDirection::Horizontal,
            outline_numbering: Self::first_outline_numbering(),
        }
    }

    /// Sets the text writing direction for this section and returns `self`.
    ///
    /// # Examples
    ///
    /// ```
    /// use hwpforge_core::section::Section;
    /// use hwpforge_core::PageSettings;
    /// use hwpforge_foundation::TextDirection;
    ///
    /// let section = Section::new(PageSettings::a4())
    ///     .with_text_direction(TextDirection::Vertical);
    /// assert_eq!(section.text_direction, TextDirection::Vertical);
    /// ```
    pub fn with_text_direction(mut self, dir: TextDirection) -> Self {
        self.text_direction = dir;
        self
    }

    /// Appends a paragraph to this section.
    pub fn add_paragraph(&mut self, paragraph: Paragraph) {
        self.paragraphs.push(paragraph);
    }

    /// Returns the number of paragraphs.
    pub fn paragraph_count(&self) -> usize {
        self.paragraphs.len()
    }

    /// Returns `true` if this section has no paragraphs.
    pub fn is_empty(&self) -> bool {
        self.paragraphs.is_empty()
    }

    /// Counts tables, images, and charts in this section.
    ///
    /// Traverses all paragraph runs once and returns aggregate counts.
    ///
    /// # Examples
    ///
    /// ```
    /// use hwpforge_core::section::{ContentCounts, Section};
    /// use hwpforge_core::PageSettings;
    ///
    /// let section = Section::new(PageSettings::a4());
    /// let counts = section.content_counts();
    /// assert_eq!(counts.tables, 0);
    /// assert_eq!(counts.images, 0);
    /// assert_eq!(counts.charts, 0);
    /// ```
    pub fn content_counts(&self) -> ContentCounts {
        let mut tables: usize = 0;
        let mut images: usize = 0;
        let mut charts: usize = 0;

        for para in &self.paragraphs {
            for run in &para.runs {
                match &run.content {
                    crate::RunContent::Table(_) => tables += 1,
                    crate::RunContent::Image(_) => images += 1,
                    crate::RunContent::Control(c) => {
                        if matches!(**c, crate::control::Control::Chart { .. }) {
                            charts += 1;
                        }
                    }
                    _ => {}
                }
            }
        }

        ContentCounts { tables, images, charts }
    }
}

/// Aggregate content counts for a section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ContentCounts {
    /// Number of tables.
    pub tables: usize,
    /// Number of images.
    pub images: usize,
    /// Number of charts.
    pub charts: usize,
}

impl std::fmt::Display for Section {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self.paragraphs.len();
        let word = if n == 1 { "paragraph" } else { "paragraphs" };
        write!(f, "Section({n} {word})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::Run;
    use hwpforge_foundation::{
        ApplyPageType, CharShapeIndex, NumberFormatType, PageNumberPosition, ParaShapeIndex,
    };

    fn simple_paragraph() -> Paragraph {
        Paragraph::with_runs(
            vec![Run::text("text", CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )
    }

    #[test]
    fn new_is_empty() {
        let section = Section::new(PageSettings::a4());
        assert!(section.is_empty());
        assert_eq!(section.paragraph_count(), 0);
    }

    #[test]
    fn with_paragraphs() {
        let section = Section::with_paragraphs(
            vec![simple_paragraph(), simple_paragraph()],
            PageSettings::a4(),
        );
        assert_eq!(section.paragraph_count(), 2);
        assert!(!section.is_empty());
    }

    #[test]
    fn add_paragraph() {
        let mut section = Section::new(PageSettings::a4());
        section.add_paragraph(simple_paragraph());
        section.add_paragraph(simple_paragraph());
        assert_eq!(section.paragraph_count(), 2);
    }

    #[test]
    fn page_settings_preserved() {
        let section = Section::new(PageSettings::letter());
        assert_eq!(section.page_settings, PageSettings::letter());
    }

    #[test]
    fn display_singular() {
        let section = Section::with_paragraphs(vec![simple_paragraph()], PageSettings::a4());
        assert_eq!(section.to_string(), "Section(1 paragraph)");
    }

    #[test]
    fn display_plural() {
        let section = Section::with_paragraphs(
            vec![simple_paragraph(), simple_paragraph()],
            PageSettings::a4(),
        );
        assert_eq!(section.to_string(), "Section(2 paragraphs)");
    }

    #[test]
    fn equality() {
        let a = Section::with_paragraphs(vec![simple_paragraph()], PageSettings::a4());
        let b = Section::with_paragraphs(vec![simple_paragraph()], PageSettings::a4());
        assert_eq!(a, b);
    }

    #[test]
    fn inequality_different_page_settings() {
        let a = Section::new(PageSettings::a4());
        let b = Section::new(PageSettings::letter());
        assert_ne!(a, b);
    }

    #[test]
    fn clone_independence() {
        let section = Section::with_paragraphs(vec![simple_paragraph()], PageSettings::a4());
        let mut cloned = section.clone();
        cloned.add_paragraph(simple_paragraph());
        assert_eq!(section.paragraph_count(), 1);
        assert_eq!(cloned.paragraph_count(), 2);
    }

    #[test]
    fn serde_roundtrip() {
        let section = Section::with_paragraphs(vec![simple_paragraph()], PageSettings::a4());
        let json = serde_json::to_string(&section).unwrap();
        let back: Section = serde_json::from_str(&json).unwrap();
        assert_eq!(section, back);
    }

    #[test]
    fn serde_empty_section() {
        let section = Section::new(PageSettings::a4());
        let json = serde_json::to_string(&section).unwrap();
        let back: Section = serde_json::from_str(&json).unwrap();
        assert_eq!(section, back);
    }

    #[test]
    fn serde_letter_page() {
        let section = Section::new(PageSettings::letter());
        let json = serde_json::to_string(&section).unwrap();
        let back: Section = serde_json::from_str(&json).unwrap();
        assert_eq!(section, back);
    }

    // -----------------------------------------------------------------------
    // HeaderFooter tests
    // -----------------------------------------------------------------------

    // 이것을 실패시키는 것: `skip_serializing_if` 를 빼기(첫 문단 머리말 JSON 에
    // `"anchor_paragraph":null` 이 생김). (옛 JSON 읽기는 serde 가 `Option`
    // 결측을 `None` 으로 읽어 `#[serde(default)]` 없이도 통과한다 — 그 속성은
    // 다른 필드와의 일관성.)
    #[test]
    fn header_footer_anchor_json_is_absent_for_the_first_paragraph() {
        let hf = HeaderFooter::all_pages(vec![]);
        let json = serde_json::to_string(&hf).unwrap();
        assert!(!json.contains("anchor_paragraph"), "{json}");
        let old: HeaderFooter =
            serde_json::from_str(r#"{"paragraphs":[],"apply_page_type":"Both"}"#).unwrap();
        assert_eq!(old.anchor_paragraph, None);
        let mut anchored = HeaderFooter::all_pages(vec![]);
        anchored.anchor_paragraph = Some(14);
        let json = serde_json::to_string(&anchored).unwrap();
        assert!(json.contains(r#""anchor_paragraph":14"#), "{json}");
        assert_eq!(serde_json::from_str::<HeaderFooter>(&json).unwrap(), anchored);
    }

    #[test]
    fn header_footer_new() {
        let hf =
            HeaderFooter::new(vec![Paragraph::new(ParaShapeIndex::new(0))], ApplyPageType::Both);
        assert_eq!(hf.paragraphs.len(), 1);
        assert_eq!(hf.apply_page_type, ApplyPageType::Both);
    }

    #[test]
    fn header_footer_even_odd() {
        let even = HeaderFooter::new(vec![], ApplyPageType::Even);
        let odd = HeaderFooter::new(vec![], ApplyPageType::Odd);
        assert_eq!(even.apply_page_type, ApplyPageType::Even);
        assert_eq!(odd.apply_page_type, ApplyPageType::Odd);
        assert_ne!(even, odd);
    }

    #[test]
    fn header_footer_display() {
        let hf =
            HeaderFooter::new(vec![Paragraph::new(ParaShapeIndex::new(0))], ApplyPageType::Both);
        let s = hf.to_string();
        assert!(s.contains("1 paragraph"), "display: {s}");
        assert!(s.contains("Both"), "display: {s}");
    }

    // 이것을 실패시키는 것: 새 필드 중 하나의 `#[serde(default)]` 를 지우기
    // (0.16.10 JSON 에는 그 키가 없다).
    #[test]
    fn master_page_reads_json_without_the_new_fields() {
        let old = r#"{"apply_page_type":"Even","paragraphs":[]}"#;
        let mp: MasterPage = serde_json::from_str(old).unwrap();
        assert_eq!(mp, MasterPage::new(ApplyPageType::Even, vec![]));
    }

    // 이것을 실패시키는 것: 새 필드 하나를 직렬화에서 빼기(`skip`), 또는
    // `special` 의 `skip_serializing_if` 를 거꾸로 두기.
    #[test]
    fn master_page_serde_roundtrip_keeps_every_field() {
        let mut mp = MasterPage::new(ApplyPageType::Both, vec![simple_paragraph()]);
        mp.special = Some(MasterPageSpecial::OptionalPage { page_number: 3 });
        mp.page_duplicate = true;
        mp.page_front = true;
        mp.vert_align = hwpforge_foundation::VerticalAlign::Bottom;
        mp.text_width = HwpUnit::new(48190).unwrap();
        mp.text_height = HwpUnit::new(67181).unwrap();
        let json = serde_json::to_string(&mp).unwrap();
        assert!(json.contains(r#""special":{"OptionalPage":{"page_number":3}}"#), "{json}");
        let back: MasterPage = serde_json::from_str(&json).unwrap();
        assert_eq!(mp, back);

        let plain = serde_json::to_string(&MasterPage::new(ApplyPageType::Odd, vec![])).unwrap();
        assert!(!plain.contains("special"), "{plain}");
    }

    #[test]
    fn header_footer_serde_roundtrip() {
        let hf = HeaderFooter::new(
            vec![Paragraph::with_runs(
                vec![Run::text("Header text", CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            ApplyPageType::Both,
        );
        let json = serde_json::to_string(&hf).unwrap();
        let back: HeaderFooter = serde_json::from_str(&json).unwrap();
        assert_eq!(hf, back);
    }

    #[test]
    fn header_footer_clone_independence() {
        let hf =
            HeaderFooter::new(vec![Paragraph::new(ParaShapeIndex::new(0))], ApplyPageType::Both);
        let mut cloned = hf.clone();
        cloned.paragraphs.push(Paragraph::new(ParaShapeIndex::new(1)));
        assert_eq!(hf.paragraphs.len(), 1);
        assert_eq!(cloned.paragraphs.len(), 2);
    }

    // -----------------------------------------------------------------------
    // PageNumber tests
    // -----------------------------------------------------------------------

    #[test]
    fn page_number_new() {
        let pn = PageNumber::new(PageNumberPosition::BottomCenter, NumberFormatType::Digit);
        assert_eq!(pn.position, PageNumberPosition::BottomCenter);
        assert_eq!(pn.number_format, NumberFormatType::Digit);
        assert!(pn.decoration.is_empty());
    }

    #[test]
    fn page_number_with_decoration() {
        let pn = PageNumber::with_decoration(
            PageNumberPosition::BottomCenter,
            NumberFormatType::RomanCapital,
            "- ",
        );
        assert_eq!(pn.decoration, "- ");
        assert_eq!(pn.number_format, NumberFormatType::RomanCapital);
    }

    #[test]
    #[allow(deprecated)]
    fn page_number_with_side_char_deprecated() {
        let pn = PageNumber::with_side_char(
            PageNumberPosition::BottomCenter,
            NumberFormatType::Digit,
            "- ",
        );
        assert_eq!(pn.decoration, "- ");
    }

    #[test]
    fn page_number_display() {
        let pn = PageNumber::new(PageNumberPosition::TopCenter, NumberFormatType::Digit);
        let s = pn.to_string();
        assert!(s.contains("TopCenter"), "display: {s}");
        assert!(s.contains("Digit"), "display: {s}");
    }

    #[test]
    fn page_number_serde_roundtrip() {
        let pn = PageNumber::with_decoration(
            PageNumberPosition::BottomCenter,
            NumberFormatType::CircledDigit,
            "< ",
        );
        let json = serde_json::to_string(&pn).unwrap();
        let back: PageNumber = serde_json::from_str(&json).unwrap();
        assert_eq!(pn, back);
    }

    #[test]
    fn page_number_equality() {
        let a = PageNumber::new(PageNumberPosition::BottomCenter, NumberFormatType::Digit);
        let b = PageNumber::new(PageNumberPosition::BottomCenter, NumberFormatType::Digit);
        assert_eq!(a, b);
    }

    #[test]
    fn page_number_inequality() {
        let a = PageNumber::new(PageNumberPosition::BottomCenter, NumberFormatType::Digit);
        let b = PageNumber::new(PageNumberPosition::TopCenter, NumberFormatType::Digit);
        assert_ne!(a, b);
    }

    // -----------------------------------------------------------------------
    // Section with header/footer/page_number
    // -----------------------------------------------------------------------

    #[test]
    fn section_new_has_empty_header_footer_vecs() {
        let section = Section::new(PageSettings::a4());
        assert!(section.headers.is_empty());
        assert!(section.footers.is_empty());
        assert!(section.page_number.is_none());
        assert!(section.column_settings.is_none());
    }

    #[test]
    fn section_with_header_footer() {
        let mut section = Section::new(PageSettings::a4());
        section.headers.push(HeaderFooter::new(
            vec![Paragraph::with_runs(
                vec![Run::text("Header", CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            ApplyPageType::Both,
        ));
        section.footers.push(HeaderFooter::new(
            vec![Paragraph::with_runs(
                vec![Run::text("Footer", CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            ApplyPageType::Both,
        ));
        assert_eq!(section.headers.len(), 1);
        assert_eq!(section.footers.len(), 1);
    }

    #[test]
    fn section_with_page_number() {
        let mut section = Section::new(PageSettings::a4());
        section.page_number =
            Some(PageNumber::new(PageNumberPosition::BottomCenter, NumberFormatType::Digit));
        assert!(section.page_number.is_some());
    }

    #[test]
    fn section_serde_with_optional_fields() {
        let mut section = Section::new(PageSettings::a4());
        section.headers.push(HeaderFooter::new(vec![], ApplyPageType::Both));
        section.page_number =
            Some(PageNumber::new(PageNumberPosition::BottomCenter, NumberFormatType::Digit));
        let json = serde_json::to_string(&section).unwrap();
        let back: Section = serde_json::from_str(&json).unwrap();
        assert_eq!(section, back);
    }

    #[test]
    fn section_serde_none_fields_skipped() {
        let section = Section::new(PageSettings::a4());
        let json = serde_json::to_string(&section).unwrap();
        // Section-level header/footer/page_number/column_settings should not appear
        // (PageSettings has header_margin/footer_margin, which is different)
        assert!(!json.contains("\"header\""));
        assert!(!json.contains("\"footer\""));
        assert!(!json.contains("\"page_number\""));
        assert!(!json.contains("\"column_settings\""));
        let back: Section = serde_json::from_str(&json).unwrap();
        assert_eq!(section, back);
    }

    // -----------------------------------------------------------------------
    // HeaderFooter::all_pages tests
    // -----------------------------------------------------------------------

    #[test]
    fn header_footer_all_pages_apply_page_type() {
        let hf = HeaderFooter::all_pages(vec![Paragraph::new(ParaShapeIndex::new(0))]);
        assert_eq!(hf.apply_page_type, ApplyPageType::Both);
    }

    #[test]
    fn header_footer_all_pages_preserves_paragraphs() {
        let paras = vec![simple_paragraph(), simple_paragraph()];
        let hf = HeaderFooter::all_pages(paras);
        assert_eq!(hf.paragraphs.len(), 2);
    }

    #[test]
    fn header_footer_all_pages_empty_paragraphs() {
        let hf = HeaderFooter::all_pages(vec![]);
        assert_eq!(hf.apply_page_type, ApplyPageType::Both);
        assert!(hf.paragraphs.is_empty());
    }

    #[test]
    #[allow(deprecated)]
    fn header_footer_both_deprecated_alias() {
        let hf = HeaderFooter::both(vec![Paragraph::new(ParaShapeIndex::new(0))]);
        assert_eq!(hf.apply_page_type, ApplyPageType::Both);
    }

    // -----------------------------------------------------------------------
    // PageNumber::bottom_center tests
    // -----------------------------------------------------------------------

    #[test]
    fn page_number_bottom_center_position() {
        let pn = PageNumber::bottom_center();
        assert_eq!(pn.position, PageNumberPosition::BottomCenter);
    }

    #[test]
    fn page_number_bottom_center_format() {
        let pn = PageNumber::bottom_center();
        assert_eq!(pn.number_format, NumberFormatType::Digit);
    }

    #[test]
    fn page_number_bottom_center_no_decoration() {
        let pn = PageNumber::bottom_center();
        assert!(pn.decoration.is_empty());
    }

    #[test]
    fn page_number_bottom_center_equals_explicit() {
        let shortcut = PageNumber::bottom_center();
        let explicit = PageNumber::new(PageNumberPosition::BottomCenter, NumberFormatType::Digit);
        assert_eq!(shortcut, explicit);
    }

    #[test]
    fn section_backward_compat_deserialize() {
        // JSON without header/footer/page_number fields (pre-4.5 format)
        let a4 = PageSettings::a4();
        let json = serde_json::to_string(&Section::with_paragraphs(vec![], a4)).unwrap();
        let section: Section = serde_json::from_str(&json).unwrap();
        assert!(section.headers.is_empty());
        assert!(section.footers.is_empty());
        assert!(section.page_number.is_none());
    }

    #[test]
    fn all_pages_equals_new_with_both() {
        let paras = vec![simple_paragraph()];
        let from_all_pages = HeaderFooter::all_pages(paras.clone());
        let from_new = HeaderFooter::new(paras, ApplyPageType::Both);
        assert_eq!(from_all_pages, from_new);
    }
    // 이것을 실패시키는 것: 생성자가 첫 번호 정의 선택을 버림.
    #[test]
    fn new_sections_select_first_outline_numbering() {
        for section in [
            Section::new(PageSettings::a4()),
            Section::with_paragraphs(Vec::new(), PageSettings::a4()),
        ] {
            assert_eq!(
                section.outline_numbering,
                Some(hwpforge_foundation::NumberingIndex::new(0))
            );
        }
    }

    // 이것을 실패시키는 것: 생략한 선택을 None으로 읽음, null을 생략함.
    #[test]
    fn outline_numbering_json_has_one_representation_per_selection() {
        use hwpforge_foundation::NumberingIndex;
        let base = serde_json::to_value(Section::new(PageSettings::a4())).unwrap();
        for (value, expected) in [
            (None, Some(NumberingIndex::new(0))),
            (Some(serde_json::Value::Null), None),
            (Some(serde_json::json!(0)), Some(NumberingIndex::new(0))),
            (Some(serde_json::json!(2)), Some(NumberingIndex::new(2))),
        ] {
            let mut value_base = base.clone();
            value_base.as_object_mut().unwrap().remove("outline_numbering");
            if let Some(value) = value {
                value_base["outline_numbering"] = value;
            }
            let section: Section = serde_json::from_value(value_base).unwrap();
            assert_eq!(section.outline_numbering, expected);
            let json = serde_json::to_value(&section).unwrap();
            match expected {
                Some(index) if index.get() == 0 => {
                    assert!(!json.as_object().unwrap().contains_key("outline_numbering"))
                }
                None => assert_eq!(json.get("outline_numbering"), Some(&serde_json::Value::Null)),
                Some(index) => assert_eq!(json["outline_numbering"], index.get()),
            }
            assert_eq!(serde_json::from_value::<Section>(json).unwrap(), section);
        }
    }
}
