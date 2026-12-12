//! Parses `Contents/section*.xml` into Core paragraphs and page settings.
//!
//! Converts XML schema types (`HxParagraph`, `HxRun`, `HxText`, `HxTable`,
//! `HxPic`) into Core types (`Paragraph`, `Run`, `RunContent`, `Table`, `Image`).

use std::collections::HashMap;

use hwpforge_core::caption::{Caption, CaptionSide};
use hwpforge_core::column::{ColumnDef, ColumnLayoutMode, ColumnLine, ColumnSettings, ColumnType};
use hwpforge_core::control::{Control, DutmalAlign, DutmalPosition};
use hwpforge_core::image::{Image, ImageCrop, ImageFormat};
use hwpforge_core::paragraph::Paragraph;
use hwpforge_core::placement::{ObjectPlacement, ObjectRelativeTo, ObjectTextFlow, ObjectTextWrap};
use hwpforge_core::run::{Run, RunContent};
use hwpforge_core::section::{HeaderFooter, PageNumber};
use hwpforge_core::table::grid::TableGrid;
use hwpforge_core::table::{
    CellLineWrap, CellZone, Table, TableCell, TableLayoutCache, TableMargin, TablePageBreak,
    TableRow, TableVerticalAlign,
};
use hwpforge_core::PageSettings;
use hwpforge_foundation::{
    ApplyPageType, BorderLineType, CharShapeIndex, Color, HwpUnit, NumberingIndex,
    PageNumberPosition, ParaShapeIndex, StyleRef, TextDirection,
};

use crate::color::parse_hex_color_raw;
use crate::decoder::{xml_error_detail, xml_from_str};
use crate::error::{HwpxError, HwpxResult};
use crate::schema::section::{
    legacy_child_order, HxAutoNum, HxCaption, HxChart, HxCompose, HxCtrl, HxDutmal, HxEquation,
    HxFieldBegin, HxFootNote, HxHeaderFooter, HxPageNum, HxParagraph, HxPic, HxRun, HxRunChildKind,
    HxSection, HxSubList, HxTable, HxTableCell,
};

/// Maximum nesting depth for tables-within-tables.
///
/// Prevents stack overflow from maliciously crafted HWPX files with
/// deeply nested table structures. 32 levels is far beyond any
/// legitimate document.
pub(crate) const MAX_NESTING_DEPTH: usize = hwpforge_core::MAX_NESTING_DEPTH;

/// Why a chart's stored placement is replaced when written.
const CHART_PLACEMENT_NOT_CARRIED_REASON: &str = concat!(
    "stored zOrder, wrap, position, margin, size basis or protection, lock, numbering ",
    "or drop cap differs from the fixed values a chart is written with",
);

fn decode_table_page_break(value: &str) -> HwpxResult<TablePageBreak> {
    match value {
        "" | "CELL" => Ok(TablePageBreak::Cell),
        "TABLE" => Ok(TablePageBreak::Table),
        "NONE" => Ok(TablePageBreak::None),
        other => Err(HwpxError::InvalidStructure {
            detail: format!("unsupported table pageBreak value: {other}"),
        }),
    }
}

fn decode_table_vertical_align(value: &str) -> HwpxResult<Option<TableVerticalAlign>> {
    match value {
        "" => Ok(None),
        "TOP" => Ok(Some(TableVerticalAlign::Top)),
        "CENTER" => Ok(Some(TableVerticalAlign::Center)),
        "BOTTOM" => Ok(Some(TableVerticalAlign::Bottom)),
        other => Err(HwpxError::InvalidStructure {
            detail: format!("unsupported table cell vertAlign value: {other}"),
        }),
    }
}

fn decode_table_margin(
    margin: Option<&crate::schema::section::HxTableMargin>,
) -> HwpxResult<Option<TableMargin>> {
    let Some(margin) = margin else {
        return Ok(None);
    };

    Ok(Some(TableMargin {
        left: HwpUnit::new(margin.left).map_err(|_| HwpxError::InvalidStructure {
            detail: format!("invalid table margin left: {}", margin.left),
        })?,
        right: HwpUnit::new(margin.right).map_err(|_| HwpxError::InvalidStructure {
            detail: format!("invalid table margin right: {}", margin.right),
        })?,
        top: HwpUnit::new(margin.top).map_err(|_| HwpxError::InvalidStructure {
            detail: format!("invalid table margin top: {}", margin.top),
        })?,
        bottom: HwpUnit::new(margin.bottom).map_err(|_| HwpxError::InvalidStructure {
            detail: format!("invalid table margin bottom: {}", margin.bottom),
        })?,
    }))
}

fn decode_optional_hwp_unit(value: i32, field_name: &str) -> HwpxResult<Option<HwpUnit>> {
    if value <= 0 {
        return Ok(None);
    }

    HwpUnit::new(value).map(Some).map_err(|_| HwpxError::InvalidStructure {
        detail: format!("invalid {field_name}: {value}"),
    })
}

/// Result of parsing a section XML file.
#[derive(Debug)]
pub struct SectionParseResult {
    pub(crate) image_references: Vec<String>,
    pub(crate) outline_numbering: Option<NumberingIndex>,
    pub(crate) master_page_cnt: u32,
    pub(crate) has_memo: bool,
    pub(crate) source: super::source_map::SourceRecorder,
    /// Paragraphs extracted from the section.
    pub paragraphs: Vec<Paragraph>,
    /// Page settings extracted from `<hp:secPr>`, if present.
    pub page_settings: Option<PageSettings>,
    /// Headers extracted from `<hp:ctrl><hp:header>`, in wire order.
    ///
    /// HWPX 는 `applyPageType`(BOTH/ODD/EVEN) 별로 복수의
    /// `<hp:header>` 를 허용한다 — 단수 first-wins 는 무음 데이터 손실이었다.
    pub headers: Vec<HeaderFooter>,
    /// Footers extracted from `<hp:ctrl><hp:footer>`, in wire order.
    /// See `headers` for the cardinality rationale.
    pub footers: Vec<HeaderFooter>,
    /// Page number extracted from `<hp:ctrl><hp:pageNum>`, if present.
    pub page_number: Option<PageNumber>,
    /// Multi-column settings extracted from `<hp:ctrl><hp:colPr>`, if present.
    /// `None` means single-column (default).
    pub column_settings: Option<ColumnSettings>,
    /// Visibility flags extracted from `<hp:visibility>`, if present.
    pub visibility: Option<hwpforge_core::section::Visibility>,
    /// Line number settings extracted from `<hp:lineNumberShape>`, if present.
    pub line_number_shape: Option<hwpforge_core::section::LineNumberShape>,
    /// Page border fill entries extracted from `<hp:pageBorderFill>`, if present.
    pub page_border_fills: Option<Vec<hwpforge_core::section::PageBorderFillEntry>>,
    /// Master pages extracted from `<masterPage>`, if present.
    pub master_pages: Option<Vec<hwpforge_core::section::MasterPage>>,
    /// Text writing direction extracted from `<hp:secPr textDirection="...">`.
    pub text_direction: TextDirection,
    /// Starting numbers extracted from `<hp:startNum>` in secPr.
    pub begin_num: Option<hwpforge_core::section::BeginNum>,
    /// 디코드 중 표면화된 비치명 경고 (미지 enum 폴백 등).
    pub warnings: Vec<super::DecodeWarning>,
}

/// Parses a section XML string into paragraphs and optional page settings.
///
/// `section_index` identifies Core paths; the test-only part is fixed.
/// `chart_xmls` maps chart file paths (e.g. `"Chart/chart1.xml"`) to their OOXML content.
///
/// Test entry point: the package decoder calls [`parse_section_with_images`].
#[cfg(test)]
pub fn parse_section(
    xml: &str,
    section_index: usize,
    chart_xmls: &HashMap<String, String>,
) -> HwpxResult<SectionParseResult> {
    // Without a package there is no spine to resolve the part from; name the
    // conventional part for this index so diagnostics point at the right file.
    let part = crate::encoder::package::section_part_name(section_index);
    parse_section_with_images(xml, section_index, &part, chart_xmls, &HashMap::new())
}

/// [`parse_section`] with the pixel sizes of the package's images, keyed by
/// `binaryItemIDRef` (the BinData name without extension). A picture with no
/// `<hp:imgDim>` whose clip is within one pixel of its image's size is the
/// whole image; without the size its clip is kept as a crop.
#[cfg(test)]
pub(crate) fn parse_section_with_images(
    xml: &str,
    section_index: usize,
    part: &str,
    chart_xmls: &HashMap<String, String>,
    image_pixels: &HashMap<String, (u32, u32)>,
) -> HwpxResult<SectionParseResult> {
    parse_section_with_references(xml, section_index, part, chart_xmls, image_pixels, None)
}

pub(crate) fn parse_section_with_references(
    xml: &str,
    section_index: usize,
    part: &str,
    chart_xmls: &HashMap<String, String>,
    image_pixels: &HashMap<String, (u32, u32)>,
    references: Option<&crate::header_references::HeaderReferences>,
) -> HwpxResult<SectionParseResult> {
    let (annotated, source) =
        super::source_map::SourceRecorder::read(xml).map_err(|error| match error {
            HwpxError::XmlParse { detail, .. } => HwpxError::XmlParse { file: part.into(), detail },
            other => other,
        })?;
    let xml = crate::wire_xml::prepare_body_text_for_serde(&annotated).map_err(|e| {
        HwpxError::XmlParse { file: part.into(), detail: xml_error_detail(&e.into()) }
    })?;
    let section: HxSection = xml_from_str(&xml)
        .map_err(|e| HwpxError::XmlParse { file: part.into(), detail: xml_error_detail(&e) })?;

    let mut page_settings = None;
    let mut headers = Vec::new();
    let mut footers = Vec::new();
    let mut ctx = DecodeCtx::for_section(section_index, part);
    ctx.references = references.cloned();
    ctx.source = source;
    if let Some(references) = references {
        ctx.warnings.extend(references.validate_auxiliary_with_losses(
            &xml,
            &ctx.part,
            Some(&mut ctx.source),
        )?);
    }
    ctx.image_pixels = image_pixels.clone();
    // Once per section, at the section's own path (the sub-list rule,
    // [`note_sublist_content`]). serde hands over no whitespace-only text,
    // so indentation between paragraphs is not reported.
    // 이것을 실패시키는 것: 이 보고 삭제
    // (`section_content_is_reported_lost`).
    if section.has_stray_content {
        ctx.content_lost(
            "section_content",
            "text or an element other than a paragraph directly inside <hs:sec> is not read",
        );
    }

    let mut column_settings = None;
    let mut visibility = None;
    let mut line_number_shape = None;
    let mut page_border_fills = None;
    let mut text_direction = TextDirection::Horizontal;
    let mut begin_num = None;
    let mut master_page_cnt = 0;
    for hx_para in &section.paragraphs {
        for_each_liftable_ctrl(&hx_para.runs, &mut |ctrl| {
            if ctrl.header.is_some() || ctrl.footer.is_some() {
                ctx.lifted_header_footers.insert(std::ptr::from_ref(ctrl) as usize);
            }
            Ok(())
        })?;
    }

    let paragraphs = section
        .paragraphs
        .iter()
        .enumerate()
        .map(|(para_idx, hx_para)| {
            ctx.enter(super::PathSeg::BodyParagraph(para_idx));
            let result = convert_paragraph(hx_para, para_idx == 0, 0, &mut ctx);
            ctx.leave();
            let (mut para, ps) = result?;
            if ps.is_some() && page_settings.is_none() {
                page_settings = ps;
            }

            // Extract secPr sub-elements (visibility, lineNumberShape, pageBorderFill,
            // textDirection) from the first paragraph's first run
            if para_idx == 0 {
                for hx_run in &hx_para.runs {
                    if let Some(sec_pr) = &hx_run.sec_pr {
                        master_page_cnt = sec_pr.master_page_cnt;
                        if visibility.is_none() {
                            visibility = extract_visibility(sec_pr);
                        }
                        if line_number_shape.is_none() {
                            line_number_shape =
                                extract_line_number_shape(sec_pr, &mut ctx.warnings);
                        }
                        if page_border_fills.is_none() {
                            page_border_fills = extract_page_border_fills(sec_pr);
                        }
                        if begin_num.is_none() {
                            begin_num = extract_begin_num(sec_pr, &mut ctx.warnings);
                        }
                        warn_unsupported_note_policy(sec_pr, &mut ctx.warnings);
                        text_direction = TextDirection::from_hwpx_str(&sec_pr.text_direction);
                    }
                }
            }

            // 다중 머리말/꼬리말 = wire 순서대로 전부 수집 (
            // first-wins 는 ODD/EVEN 문서에서 무음 데이터 손실). 표 칸·글상자
            // 안의 것도 구역 목록으로 올리고, 앵커는 이 최상위 문단이다
            // (한컴은 칸 안 머리말·꼬리말을 표를 품은 문단에
            // 놓인 것처럼 적용한다).
            lift_header_footers(&hx_para.runs, para_idx, &mut headers, &mut footers, &mut ctx)?;

            // Extract pagenum/column_settings from ctrl elements in runs
            for (run_idx, hx_run) in hx_para.runs.iter().enumerate() {
                for ctrl in &hx_run.ctrls {
                    if column_settings.is_none() {
                        if let Some(cs) = convert_ctrl_column_settings(ctrl) {
                            column_settings = Some(cs);
                        }
                    }
                }

                // Chart runs (from <hp:switch><hp:case><hp:chart>)
                let char_shape_id = ctx.char_index(hx_run.char_pr_id_ref)?;
                for switch in &hx_run.switches {
                    if let Some(case) = &switch.case {
                        if let Some(hx_chart) = &case.chart {
                            if let Some(run) = decode_chart(hx_chart, char_shape_id, chart_xmls)? {
                                if !crate::encoder::section::chart_placement_is_what_the_writer_stores(hx_chart) {
                                    ctx.enter(super::PathSeg::BodyParagraph(para_idx));
                                    ctx.enter(super::PathSeg::Run(run_idx));
                                    ctx.placement_not_carried(
                                        "chart",
                                        CHART_PLACEMENT_NOT_CARRIED_REASON,
                                    );
                                    ctx.leave();
                                    ctx.leave();
                                }
                                para.runs.push(run);
                            } else {
                                // The run conversion left this chart to this
                                // loop; without its chart XML nothing holds it.
                                // 이것을 실패시키는 것: 경로 재설정 삭제(경로가
                                // 구역만 남는다) 또는 이 보고 삭제
                                // (`charts_are_reported_lost_where_the_section_does_not_recover_them`).
                                ctx.enter(super::PathSeg::BodyParagraph(para_idx));
                                ctx.enter(super::PathSeg::Run(run_idx));
                                ctx.content_lost("chart", "chart whose chart XML is missing");
                                ctx.leave();
                                ctx.leave();
                            }
                        }
                    }
                }
            }

            Ok(para)
        })
        .collect::<HwpxResult<Vec<_>>>()?;

    let page_number = PageNumber::first_in(&paragraphs);
    Ok(SectionParseResult {
        image_references: ctx.image_references,
        outline_numbering: ctx.source.outline_numbering(),
        master_page_cnt,
        has_memo: ctx.has_memo,
        paragraphs,
        page_settings,
        headers,
        footers,
        page_number,
        column_settings,
        visibility,
        line_number_shape,
        page_border_fills,
        master_pages: None,
        text_direction,
        begin_num,
        warnings: ctx.warnings,
        source: ctx.source,
    })
}

/// 디코드 경고 sink + 현재 문단의 중첩 경로.
///
/// 중첩 컨테이너(셀/각주/글상자/묶음)로 들어갈 때 [`enter`]/[`leave`] 로
/// 경로를 유지한다. 캐시 드롭 경고는 이 경로를 payload 로 갖는다.
///
/// [`enter`]: DecodeCtx::enter
/// [`leave`]: DecodeCtx::leave
pub(crate) struct DecodeCtx {
    image_references: Vec<String>,
    source_node: usize,
    has_memo: bool,
    references: Option<crate::header_references::HeaderReferences>,
    source: super::source_map::SourceRecorder,
    last_origins: Vec<super::source_map::RunOrigin>,
    /// 수집된 비치명 경고 (SectionParseResult.warnings 로 흘러감).
    pub(crate) warnings: Vec<super::DecodeWarning>,
    path: Vec<super::PathSeg>,
    /// 지금 디코드하는 패키지 part 이름 — `ContentLost` 가 싣는다.
    pub(super) part: String,
    /// 묶음 자식 안으로 들어간 깊이 (0 = 묶음 밖).
    group_child_depth: usize,
    /// 들어간 묶음 자식마다 그때의 경로 길이 — 경로가 그 길이 그대로면
    /// 지금 디코드하는 개체가 묶음의 직접 자식이다
    /// ([`Self::is_direct_group_child`]).
    group_child_path_lens: Vec<usize>,
    /// 패키지 그림의 픽셀 크기 (`binaryItemIDRef` → (너비, 높이)) — `imgDim`
    /// 없는 묶음 그림의 자르기 판정용.
    pub(crate) image_pixels: HashMap<String, (u32, u32)>,
    /// 바탕쪽 part 를 디코드하는 중인지 — 본문은 차트를 구역 디코드가 따로
    /// 되살리지만 바탕쪽에는 그 경로가 없어, run 변환이 버리는 요소를 손실로
    /// 보고한다.
    in_master_page: bool,
    /// 구역 목록으로 올린 머리말·꼬리말 `<hp:ctrl>` 의 주소
    /// ([`lift_header_footers`]). run 변환이 이 밖의 머리말·꼬리말을 만나면
    /// 손실로 보고한다.
    lifted_header_footers: std::collections::HashSet<usize>,
    /// whether a group's axis-aligned leaves keep their original box
    /// (the first decode of a group); `false` decodes the group as before
    /// when its original boxes do not re-encode near the source.
    pub(crate) group_frames: bool,
    /// the source positions (outermost group space) of each node of
    /// the group being decoded, in the preorder of its Core nodes — `None`
    /// for a node the frame check does not judge (a nested group, a leaf
    /// without an original box).
    pub(crate) group_sources: Vec<Option<Vec<(f64, f64)>>>,
    /// Groups decoded inside another group's decode, until the outermost
    /// group places them (`decode_container`); numbered by position.
    pub(crate) group_slots: Vec<Option<super::shapes::GroupSlot>>,
    /// One entry per group decode under way, innermost last.
    pub(crate) group_calls: Vec<GroupCalls>,
}

/// The nested group calls one group decode made (their slots, in call
/// order), and, while it retries, how many of them the retry has taken.
#[derive(Debug, Default)]
pub(crate) struct GroupCalls {
    pub(crate) record: Vec<usize>,
    pub(crate) replay: Option<usize>,
}

impl DecodeCtx {
    /// 비어 있지 않은 그림 참조를 기록하고 Core 키를 돌려준다.
    pub(crate) fn image_key(&mut self, reference: &str) -> String {
        if !reference.is_empty() {
            self.image_references.push(reference.to_string());
        }
        super::image_size::image_core_key(reference)
    }

    fn char_index(&self, id: u32) -> HwpxResult<CharShapeIndex> {
        self.references
            .as_ref()
            .map_or_else(|| Ok(CharShapeIndex::new(id as usize)), |r| r.char_index(id))
    }
    fn para_index(&self, id: u32) -> HwpxResult<ParaShapeIndex> {
        self.references
            .as_ref()
            .map_or_else(|| Ok(ParaShapeIndex::new(id as usize)), |r| r.para_index(id))
    }
    fn style_index(&self, id: u32) -> HwpxResult<Option<StyleRef>> {
        if let Some(r) = &self.references {
            let index = r.style_index(id)?;
            Ok(Some(index))
        } else {
            Ok(Some(StyleRef::new(id as usize)))
        }
    }

    #[cfg(test)]
    pub(crate) fn new(section_index: usize) -> Self {
        Self::for_section(section_index, "Contents/section0.xml")
    }

    pub(crate) fn for_section(section_index: usize, part: &str) -> Self {
        Self {
            has_memo: false,
            source_node: 0,
            references: None,
            source: super::source_map::SourceRecorder::default(),
            last_origins: Vec::new(),
            warnings: Vec::new(),
            image_references: Vec::new(),
            path: vec![super::PathSeg::Section(section_index)],
            part: part.into(),
            group_child_depth: 0,
            group_child_path_lens: Vec::new(),
            image_pixels: HashMap::new(),
            in_master_page: false,
            lifted_header_footers: std::collections::HashSet::new(),
            group_frames: true,
            group_sources: Vec::new(),
            group_slots: Vec::new(),
            group_calls: Vec::new(),
        }
    }

    /// 구역 `section_index` 의 바탕쪽 part `Contents/masterpage{global}.xml`
    /// 용 문맥. `global` 은 패키지 전역 바탕쪽 번호(파일 번호)다.
    pub(crate) fn for_master_page(section_index: usize, global: usize) -> Self {
        Self {
            has_memo: false,
            source_node: 0,
            references: None,
            source: super::source_map::SourceRecorder::default(),
            last_origins: Vec::new(),
            warnings: Vec::new(),
            image_references: Vec::new(),
            path: vec![super::PathSeg::Section(section_index), super::PathSeg::MasterPage(global)],
            part: crate::encoder::package::masterpage_part_name(global),
            group_child_depth: 0,
            group_child_path_lens: Vec::new(),
            image_pixels: HashMap::new(),
            in_master_page: true,
            lifted_header_footers: std::collections::HashSet::new(),
            group_frames: true,
            group_sources: Vec::new(),
            group_slots: Vec::new(),
            group_calls: Vec::new(),
        }
    }

    /// 묶음 자식 하나의 디코드에 들어간다 ([`Self::leave_group_child`] 와 짝).
    pub(crate) fn enter_group_child(&mut self) {
        self.group_child_depth += 1;
        self.group_child_path_lens.push(self.path.len());
    }

    /// 지금 디코드하는 개체가 묶음의 직접 자식인지 — 묶음 경로가 그 자식의
    /// 채우기를 따로 판정한다. 자식 글상자의 문단·캡션 안 개체는 직접
    /// 자식이 아니다.
    pub(crate) fn is_direct_group_child(&self) -> bool {
        self.group_child_path_lens.last() == Some(&self.path.len())
    }

    /// 묶음 자식 하나의 디코드에서 나온다.
    pub(crate) fn leave_group_child(&mut self) {
        self.group_child_depth -= 1;
        self.group_child_path_lens.pop();
    }

    /// 묶음 자식 안의 run 에서 디코더가 담지 못하는 요소(`switch` 의 차트·
    /// OLE, 미지 요소)를 만나면 손실 경고를 남긴다. 최상위 문단의 차트는
    /// 구역 디코드가 따로 되살리지만 묶음 안에는 그 경로가 없다.
    ///
    /// 묶음 밖에서는 같은 요소를 `in_master_page` 종류 이름(`chart`·
    /// `switch`·`ole`·`unknown_element`)으로 보고한다 — 바탕쪽, 본문,
    /// 머리말·꼬리말, 칸·각주 같은 중첩 문단 모두. 면제는 구역 본문 최상위
    /// 문단 run 의 차트 하나뿐이다: 그 차트는 구역 디코드가 되살리고, 차트
    /// XML 이 없어 못 되살리면 그쪽에서 보고한다.
    fn note_unsupported_run_child(&mut self, in_group: &str, in_master_page: &str) {
        if self.group_child_depth > 0 {
            self.content_lost(
                format!("group_nested_{in_group}"),
                "element inside a group child is not carried by Core",
            );
        } else if self.in_master_page {
            self.content_lost(
                in_master_page.to_string(),
                "element inside a master page is not carried by Core",
            );
        } else if in_master_page != "chart"
            || !matches!(
                self.path.as_slice(),
                [.., super::PathSeg::BodyParagraph(_), super::PathSeg::Run(_)]
            )
        {
            // 이것을 실패시키는 것: 이 갈래 삭제(본문 `ole`·미지 요소가 무음),
            // 또는 면제를 depth==0 으로 넓히기(머리말 차트가 무음)
            // (`run_children_the_reader_drops_are_reported_lost`,
            // `charts_are_reported_lost_where_the_section_does_not_recover_them`).
            self.content_lost(
                in_master_page.to_string(),
                "element inside a run is not carried by Core",
            );
        }
    }

    /// Reports a stored placement that the writer replaces without losing content.
    pub(crate) fn placement_not_carried(
        &mut self,
        element: &'static str,
        reason: impl Into<String>,
    ) {
        self.warnings.push(super::DecodeWarning::PlacementNotCarried {
            part: self.part.clone(),
            path: super::ParagraphPath(self.path.clone()),
            element,
            reason: reason.into(),
        });
    }

    /// 현재 자리에 [`DecodeWarning::ContentLost`](super::DecodeWarning::ContentLost)
    /// 를 남긴다.
    pub(crate) fn content_lost(&mut self, kind: impl Into<String>, reason: impl Into<String>) {
        self.warnings.push(super::DecodeWarning::ContentLost {
            part: self.part.clone(),
            path: super::ParagraphPath(self.path.clone()),
            kind: kind.into(),
            reason: reason.into(),
        });
    }

    pub(crate) fn preserved_loss(
        &mut self,
        cause: super::preserved_loss::LossCause,
        reason: impl Into<String>,
    ) {
        self.source.record_loss(self.warnings.len(), cause, &self.part, self.source_node);
        self.content_lost(cause.kind(), reason);
    }

    pub(crate) fn source_loss(&mut self, loss: super::preserved_loss::LossEvidence) {
        self.source.losses.push(loss);
    }

    pub(crate) fn take_losses(&mut self, mark: usize) -> Vec<super::preserved_loss::LossEvidence> {
        let at = self.source.losses.partition_point(|loss| loss.warning < mark);
        self.source.losses.split_off(at)
    }

    pub(crate) fn restore_losses(
        &mut self,
        mark: usize,
        losses: Vec<super::preserved_loss::LossEvidence>,
    ) {
        self.take_losses(mark);
        self.source.losses.extend(losses);
    }

    pub(crate) fn enter(&mut self, seg: super::PathSeg) {
        self.path.push(seg);
    }

    pub(crate) fn leave(&mut self) {
        self.path.pop();
    }

    fn cache_dropped(&mut self, reason: String) {
        self.warnings.push(super::DecodeWarning::LayoutCacheDropped {
            path: super::ParagraphPath(self.path.clone()),
            reason,
        });
    }
}

/// 문단 전체 자식을 문서 순서로 걷어 wire→Core 좌표 맵을 구축한다.
///
/// 소비폭은 **디코더가 실제 방출하는 것**에서 유도한다:
/// run-내 field 접힘(begin..end 같은 run — `convert_run` pairing 미러)은
/// 사이 텍스트가 (n,0), cross-run field 는 begin/end 만 (8,0) 이고 사이
/// 텍스트는 일반 방출이라 1:1. 소비량을 알 수 없는 자식(미지 Switch·
/// Other·StrayText·`<hp:t>` 내 미지 요소·다중 payload ctrl)은 `Err` —
/// 캐시 fail-closed (문서 디코드는 계속된다).
#[cfg(test)]
fn build_paragraph_wire_map(
    hx: &HxParagraph,
) -> Result<(crate::wire_text_map::WireTextMap, crate::wire_text_map::TokenLedger), String> {
    build_wire_map_over_runs(&hx.runs, 0, &Default::default(), &[])
}

/// 필드 경계와 일반 run 으로 남길 시작을 wire 구조로 고른다.
/// 같은 run 의 텍스트만 사이에 둔 일치하는 끝만 기존 접힌 control 로
/// 표현할 수 있다. BOOKMARK·FORMULA 는 본문 저장 칸이 없어 항상 범위다.
/// 이것을 실패시키는 것: 열린 시작을 접기, 두 번째 begin 을 끝으로 간주하기.
pub(crate) fn carried_field_starts(
    run: &crate::schema::section::HxRun,
    order: &[(crate::schema::section::HxRunChildKind, usize)],
) -> Vec<bool> {
    use crate::schema::section::HxRunChildKind as K;
    let mut carried = vec![false; run.ctrls.len()];
    let mut next_non_text: Option<(K, usize)> = None;
    let mut text_elements = 0usize;
    for &(kind, idx) in order.iter().rev() {
        if kind == K::Text {
            text_elements += 1;
            continue;
        }
        if kind == K::Ctrl {
            if let Some(fb) = &run.ctrls[idx].field_begin {
                let closed = next_non_text.is_some_and(|(k, i)| {
                    k == K::Ctrl
                        && run.ctrls[i]
                            .field_end
                            .as_ref()
                            .is_some_and(|end| end.begin_id_ref == fb.id)
                });
                // MEMO subList 는 메모 문단이며 경계가 별도로 운반한다.
                // 다른 종류의 미해석 subList 는 기존 소실 보고를 유지한다.
                let supported = matches!(
                    fb.field_type.as_str(),
                    "CLICK_HERE"
                        | "MEMO"
                        | "HYPERLINK"
                        | "BOOKMARK"
                        | "FORMULA"
                        | "SUMMERY"
                        | "PATH"
                        | "CROSSREF"
                        | "DATE"
                        | "TIME"
                        | "PAGE_NUM"
                        | "DOC_SUMMARY"
                        | "USER_INFO"
                );
                carried[idx] = supported
                    && (fb.sub_list.is_none() || fb.field_type == "MEMO")
                    && (!closed
                        || (fb.field_type == "CLICK_HERE" && text_elements > 1)
                        || matches!(
                            fb.field_type.as_str(),
                            "BOOKMARK" | "FORMULA" | "MEMO" | "PAGE_NUM"
                        ));
            }
        }
        next_non_text = Some((kind, idx));
        text_elements = 0;
    }
    carried
}

/// 원문 메타데이터만 운반한다. 계산값·누름틀 값을 합성하지 않는다.
fn field_start_boundary(
    fb: &HxFieldBegin,
    depth: usize,
    ctx: &mut DecodeCtx,
) -> HwpxResult<Control> {
    use hwpforge_core::control::{FieldBoundary, FieldParameter, FieldStart};
    let mut start = FieldStart::default();
    start.id = fb.id.clone();
    start.kind = fb.field_type.clone();
    start.name = fb.name.clone();
    start.editable = fb.editable.clone();
    start.dirty = fb.dirty.clone();
    start.z_order = fb.zorder.clone();
    start.field_id = fb.fieldid.clone();
    start.meta_tag = fb.meta_tag.clone();
    if let Some(p) = &fb.parameters {
        start.parameter_name = Some(p.name.clone());
        start.parameters.extend(
            p.integer_params
                .iter()
                .map(|p| FieldParameter::Integer { name: p.name.clone(), value: p.value.clone() }),
        );
        start.parameters.extend(p.string_params.iter().map(|p| FieldParameter::String {
            name: p.name.clone(),
            value: p.value.clone(),
            xml_space: p.xml_space.clone(),
        }));
        start.parameters.extend(
            p.boolean_params
                .iter()
                .map(|p| FieldParameter::Boolean { name: p.name.clone(), value: p.value.clone() }),
        );
    }
    if let Some(sub_list) = &fb.sub_list {
        ctx.enter(super::PathSeg::Memo);
        let result = decode_sublist_paragraphs(sub_list, depth, ctx);
        ctx.leave();
        start.annotation = Some(result?);
    }
    Ok(Control::FieldBoundary { boundary: FieldBoundary::Start(Box::new(start)) })
}

/// Closed text-only memo spans use the public annotation control. Open or
/// structurally interleaved spans remain boundaries so no body is invented.
fn fold_closed_memos(runs: &mut Vec<Run>, origins: &mut Vec<super::source_map::RunOrigin>) {
    use hwpforge_core::control::{FieldBoundary, FieldParameter};
    let mut i = 0;
    while i < runs.len() {
        let Some(Control::FieldBoundary { boundary: FieldBoundary::Start(start) }) =
            runs[i].content.as_control()
        else {
            i += 1;
            continue;
        };
        if !hwpforge_core::field_view::memo_is_representable(start) {
            i += 1;
            continue;
        }
        let end = (i + 1..runs.len()).find(|&j| runs[j].content.plain_text().is_none());
        let Some(end) = end.filter(|&j| {
            matches!(runs[j].content.as_control(),
            Some(Control::FieldBoundary { boundary: FieldBoundary::End { begin_id, .. } })
                if begin_id == &start.id)
        }) else {
            i += 1;
            continue;
        };
        let param = |key: &str| {
            start
                .parameters
                .iter()
                .find_map(|p| match p {
                    FieldParameter::String { name, value, .. }
                    | FieldParameter::Integer { name, value }
                        if name == key =>
                    {
                        Some(value.clone())
                    }
                    _ => None,
                })
                .unwrap_or_default()
        };
        let mut metadata = hwpforge_core::MemoMetadata::default();
        metadata.preserve_empty = true;
        metadata.author = param("Author");
        metadata.create_datetime = param("CreateDateTime");
        metadata.command = param("Command");
        metadata.id = param("ID");
        metadata.number = param("Number").parse().unwrap_or_default();
        metadata.shape_id_ref = param("MemoShapeIDRef").parse().unwrap_or(65535);
        let cs = runs[i].char_shape_id;
        let mut removed: Vec<_> = runs.drain(i..=end).collect();
        let first = removed.remove(0);
        removed.pop();
        let RunContent::Control(mut c) = first.content else { unreachable!() };
        let Control::FieldBoundary { boundary: FieldBoundary::Start(start) } = c.as_mut() else {
            unreachable!()
        };
        let content = start.annotation.take().unwrap_or_default();
        runs.insert(i, Run::control(Control::Memo { content, anchor_runs: removed, metadata }, cs));
        let mut mapped: Vec<_> = origins.drain(i..=end).collect();
        let mut first = mapped.remove(0);
        let last = mapped.pop().unwrap_or_default();
        first.boundaries = vec![first.node, last.node];
        first.anchors = mapped;
        origins.insert(i, first);
        i += 1;
    }
}

/// [`build_paragraph_wire_map`] 의 본체. 실제 접힌 컨트롤의 원문 경계를
/// 받아 본문과 토큰을 함께 core 0으로 계측한다. run-local 필드와 후속
/// Memo 접힘 모두 같은 계약을 사용한다. `injected_leading_ctrls` = 직렬화 후 문자열로
/// 주입하는 선행 ctrl 수 (colPr/머리말/꼬리말/쪽번호 — 트리에 없어
/// 맵이 못 보는 (8,0) 유닛; 전부 영-core 라 상호 순서는 무관).
pub(crate) fn build_wire_map_over_runs(
    runs: &[crate::schema::section::HxRun],
    injected_leading_ctrls: usize,
    source: &super::source_map::SourceRecorder,
    folded_fields: &[(usize, usize)],
) -> Result<(crate::wire_text_map::WireTextMap, crate::wire_text_map::TokenLedger), String> {
    use crate::schema::section::{HxRunChildKind as K, HxTextPart};
    use hwpforge_core::layout::WireTokenKind as T;
    if folded_fields.iter().any(|&(begin, end)| begin == 0 || end == 0) {
        return Err("folded field source boundaries are not recorded".into());
    }
    let mut folds = folded_fields.iter().peekable();
    let mut folded_end = None;
    let mut b = crate::wire_text_map::WireMapBuilder::new();
    let mut tokens = crate::wire_text_map::TokenLedger::default();
    // a zero-length token of `kind` — recorded with its kind, then
    // pushed as the (wire, 0) span it always was.
    let mut zero = |b: &mut crate::wire_text_map::WireMapBuilder, wire: u32, kind: T| {
        let (wire_start, core) = b.cursors();
        tokens.push(crate::wire_text_map::ZeroToken { core, wire_start, wire_len: wire, kind });
        b.push_span(wire, 0);
    };
    for _ in 0..injected_leading_ctrls {
        zero(&mut b, 8, T::Silent);
    }
    for hx_run in runs {
        let order = if hx_run.child_order.is_empty() {
            legacy_child_order(hx_run)
        } else {
            hx_run.child_order.clone()
        };
        let carried_starts = carried_field_starts(hx_run, &order);
        // convert_run 의 run-local field 접힘 상태 미러.
        let mut in_field = false;
        for &(kind, idx) in &order {
            if folded_end.is_some() && !matches!(kind, K::Text | K::Ctrl) {
                return Err("non-text element inside a folded field".into());
            }
            match kind {
                K::Text => {
                    for part in &hx_run.texts[idx].parts {
                        match part {
                            HxTextPart::Text(s) => {
                                // The ws-only sentinel is the decoder's own mark,
                                // not wire text: count what the run emits.
                                let s = s.as_str();
                                let n = s.encode_utf16().count() as u32;
                                if n == 0 {
                                    continue;
                                }
                                if in_field || folded_end.is_some() {
                                    zero(&mut b, n, T::Text);
                                } else {
                                    b.advance_identity(n);
                                }
                            }
                            HxTextPart::Tab { .. } => {
                                if in_field || folded_end.is_some() {
                                    zero(&mut b, 8, T::Text);
                                } else {
                                    b.push_span(8, 1);
                                }
                            }
                            HxTextPart::LineBreak {}
                            | HxTextPart::NbSpace {}
                            | HxTextPart::FwSpace {} => {
                                if in_field || folded_end.is_some() {
                                    zero(&mut b, 1, T::Text);
                                } else {
                                    b.advance_identity(1);
                                }
                            }
                            // 한컴 titleMark 는 `<t>` 내부 — HWP5 0x08
                            // 미러 = wire 8·가시 0.
                            HxTextPart::TitleMark { .. } => {
                                if folded_end.is_some() {
                                    return Err("titleMark inside a folded field".into());
                                }
                                zero(&mut b, 8, T::Silent);
                            }
                            // markpen 은 HWP5 range-tag (스트림 유닛 0) —
                            // 살펴본 native 문서에서 markpen 은 드물고
                            // 전부 한 줄.
                            HxTextPart::MarkpenBegin {} | HxTextPart::MarkpenEnd {} => {}
                            HxTextPart::Other => {
                                return Err("unknown inline element in <hp:t>".into());
                            }
                        }
                    }
                }
                K::Ctrl => {
                    let ctrl = &hx_run.ctrls[idx];
                    let node = source.child(hx_run.origin, "ctrl", idx);
                    let begin = source.child(node, "fieldBegin", 0);
                    let end = source.child(node, "fieldEnd", 0);
                    if folded_end.is_some() {
                        if folded_end != Some(end) {
                            return Err("non-text control inside a folded field".into());
                        }
                        folded_end = None;
                    } else if folds.peek().is_some_and(|&&(start, _)| start == begin) {
                        folded_end = folds.next().map(|&(_, end)| end);
                    }
                    let payloads = usize::from(ctrl.col_pr.is_some())
                        + usize::from(ctrl.header.is_some())
                        + usize::from(ctrl.footer.is_some())
                        + usize::from(ctrl.page_num.is_some())
                        + usize::from(ctrl.foot_note.is_some())
                        + usize::from(ctrl.end_note.is_some())
                        + usize::from(ctrl.bookmark.is_some())
                        + usize::from(ctrl.indexmark.is_some())
                        + usize::from(ctrl.field_begin.is_some())
                        + usize::from(ctrl.field_end.is_some())
                        + usize::from(ctrl.auto_num.is_some())
                        + usize::from(ctrl.new_num.is_some())
                        + usize::from(ctrl.page_hiding.is_some());
                    if payloads != 1 {
                        return Err(format!(
                            "<hp:ctrl> wrapper with {payloads} payloads (expected exactly 1)"
                        ));
                    }
                    let kind = if ctrl.col_pr.is_some() {
                        T::ColumnDef
                    } else if ctrl.header.is_some() {
                        T::Header
                    } else if ctrl.footer.is_some() {
                        T::Footer
                    } else if ctrl.page_num.is_some() {
                        T::PageNumber
                    } else if ctrl.foot_note.is_some() {
                        T::Footnote
                    } else if ctrl.end_note.is_some() {
                        T::Endnote
                    } else if ctrl.bookmark.is_some() {
                        T::Bookmark
                    } else if ctrl.field_begin.is_some() {
                        T::FieldBegin
                    } else if ctrl.field_end.is_some() {
                        T::FieldEnd
                    } else if ctrl.auto_num.is_some() {
                        T::AutoNumber
                    } else if ctrl.new_num.is_some() {
                        T::NewNumber
                    } else if ctrl.page_hiding.is_some() {
                        T::PageHiding
                    } else {
                        T::Other // indexmark
                    };
                    zero(&mut b, 8, kind);
                    if ctrl.field_begin.is_some() {
                        in_field = !carried_starts[idx];
                    }
                    if ctrl.field_end.is_some() {
                        in_field = false;
                    }
                }
                K::SecPr => zero(&mut b, 8, T::SectionDef),
                K::Table => zero(&mut b, 8, T::Table),
                K::Picture => zero(&mut b, 8, T::Picture),
                K::Rect
                | K::Line
                | K::Ellipse
                | K::Polygon
                | K::Curve
                | K::ConnectLine
                | K::Container
                | K::TextArt => zero(&mut b, 8, T::Shape),
                K::Equation => zero(&mut b, 8, T::Equation),
                K::Dutmal | K::Compose => zero(&mut b, 8, T::Other),
                K::TitleMark => zero(&mut b, 8, T::Silent),
                K::Switch => {
                    // 알려진 chart 캐리어만 (8,0) — 미지 switch 내용은
                    // 소비량 미상 — 소비량이 알려진 차트까지 일괄 드롭하지 않는다.
                    let is_chart = hx_run
                        .switches
                        .get(idx)
                        .and_then(|sw| sw.case.as_ref())
                        .is_some_and(|case| case.chart.is_some());
                    if is_chart {
                        zero(&mut b, 8, T::Shape);
                    } else {
                        return Err("unknown <hp:switch> content".into());
                    }
                }
                K::Other | K::Ole => return Err("unknown run child element".into()),
                K::StrayText => return Err("stray run-level text".into()),
            }
        }
    }
    if folded_end.is_some() || folds.next().is_some() {
        return Err("folded field source boundaries do not match the wire tree".into());
    }
    let map = b.finish().map_err(|e| e.to_string())?;
    // The paragraph end: a virtual token (wire 1, core 0), as the encoder
    // records it.
    let (wire_end, core_end) = (map.wire_end(), map.core_end());
    tokens.push(crate::wire_text_map::ZeroToken {
        core: core_end,
        wire_start: wire_end,
        wire_len: 1,
        kind: T::End,
    });
    Ok((map, tokens))
}

/// Converts an `HxParagraph` to a Core `Paragraph`.
///
/// Returns the paragraph and optionally extracted page settings
/// (from the first run's `<hp:secPr>`).
fn convert_paragraph(
    hx: &HxParagraph,
    is_first: bool,
    depth: usize,
    ctx: &mut DecodeCtx,
) -> HwpxResult<(Paragraph, Option<PageSettings>)> {
    convert_paragraph_from(hx, 0, is_first, depth, ctx)
}

/// [`convert_paragraph`] reading `hx`'s runs from run `skip` on — the runs
/// before it are not part of the paragraph (a note's injected number
/// head), for the Core runs and the wire map alike.
fn convert_paragraph_from(
    hx: &HxParagraph,
    skip: usize,
    is_first: bool,
    depth: usize,
    ctx: &mut DecodeCtx,
) -> HwpxResult<(Paragraph, Option<PageSettings>)> {
    let hx_runs = hx.runs.get(skip..).unwrap_or_default();
    let para_shape_id = ctx.para_index(hx.para_pr_id_ref)?;
    let mut page_settings = None;

    // The last run of a paragraph with two or more runs
    // that holds nothing — no child, or one empty `<hp:t/>` — carries the
    // paragraph-end mark's char shape; it is that, not a run.
    // 이것을 실패시키는 것: 이 읽기를 지우기(`end_mark_run_round_trips`).
    let end_mark =
        (hx_runs.len() >= 2).then(|| hx_runs.last()).flatten().filter(|r| is_end_mark_run(r));
    let end_char_shape = end_mark.map(|r| ctx.char_index(r.char_pr_id_ref)).transpose()?;
    let body_runs = &hx_runs[..hx_runs.len() - usize::from(end_mark.is_some())];

    let mut runs = Vec::new();
    let mut origins = Vec::new();
    // 지원하지 않는 필드 표현에서 버린 본문은 문단 단위로 보고한다.
    // 운반 가능한 열린 경계와 BOOKMARK·FORMULA 본문은 일반 run 으로 남는다.
    let mut lost_field_body = false;
    let mut has_title_mark = false;
    for (run_idx, hx_run) in body_runs.iter().enumerate() {
        // Extract page settings from secPr in first paragraph
        if is_first && page_settings.is_none() {
            if let Some(sec_pr) = &hx_run.sec_pr {
                page_settings = extract_page_settings(sec_pr);
            }
        }

        // Detect titleMark for TOC participation
        if let Some(tm) = &hx_run.title_mark {
            if !tm.ignore {
                has_title_mark = true;
            }
        }

        ctx.enter(super::PathSeg::Run(run_idx));
        let result = convert_run(hx_run, depth, ctx);
        ctx.leave();
        let (mut converted_runs, lost) = result?;
        lost_field_body |= lost;
        runs.append(&mut converted_runs);
        origins.append(&mut ctx.last_origins);
    }
    fold_closed_memos(&mut runs, &mut origins);
    // The dropped field body is lost content whether or
    // not the paragraph carries a line cache — editors that re-encode the
    // decode refuse it (`DecodeWarning::is_content_loss`), readers report it.
    // 이것을 실패시키는 것: 이 보고 삭제, 또는 캐시가 있을 때만 보고
    // (`a_lost_field_body_is_refused_by_the_editors`).
    if lost_field_body {
        ctx.content_lost(
            "field_body",
            "field body text the reader drops (an open begin, a second begin, or a field kept without its text) is not carried",
        );
    }

    // Text or elements directly under `<hp:p>` (outside any `<hp:run>`) are not
    // in the OWPML schema and the reader does not read them: reported, not
    // guessed at, so the paragraph is not silently taken for an empty one.
    // 이것을 실패시키는 것: 이 보고 삭제
    // (`a_paragraph_with_content_outside_a_run_is_reported_lost`).
    if hx.has_stray_content {
        ctx.content_lost(
            "paragraph_content",
            "text or elements directly under a paragraph, outside any run, are not read",
        );
    }

    // Normalize empty paragraphs: HWPX files from 한글 can have empty paragraphs
    // (blank lines). Core's validate() requires at least 1 run per paragraph.
    // The placeholder keeps the first authored run's charPrIDRef — visually
    // empty paragraphs/cells still carry a real character style on the wire,
    // and editing surfaces (cell stamping, set-cell) restore styled text from
    // it. Index 0 is only for paragraphs with no <hp:run> at all.
    if runs.is_empty() {
        let char_shape_id = hx_runs
            .first()
            .map_or_else(|| ctx.char_index(0), |r| ctx.char_index(r.char_pr_id_ref))?;
        runs.push(Run::text("", char_shape_id));
        let node = hx_runs.first().map_or(0, |r| r.origin);
        let text = ctx.source.child(node, "t", 0);
        origins.push(super::source_map::RunOrigin {
            node,
            synthetic_empty: hx_runs.is_empty(),
            texts: (text != 0).then_some(text).into_iter().collect(),
            ..Default::default()
        });
    }

    // Best-effort heading level: always decodes as `Some(1)` when a titleMark
    // is present. Exact level inference (1-7) requires mapping `styleIDRef` to
    // style names (e.g. "개요 1".."개요 7"), which is not yet implemented.
    // This limitation is intentional: roundtrip fidelity of the heading level
    // integer is not guaranteed; callers should not rely on the decoded value
    // being the true outline depth from the original document.
    let heading_level = if has_title_mark { Some(1) } else { None };

    let style_ref = ctx.style_index(hx.style_id_ref)?;

    // 줄 조판 캐시 승격 (decode-only). 인코더는 기본적으로 재방출하지 않는다.
    //
    // 한컴 textpos = HWP5 raw 스트림 좌표 (확장 marker 종류 무관
    // 8유닛 — 보편 규칙). 문단 전체 자식을 걷는 wire ledger 로 Core
    // `text_content()` 가시 좌표로 정규화한다 (종전 선두-균일 차감은 중간
    // marker 문단을 무음 오절단 — 철폐). 실패 = fail-closed: 캐시 미승격
    // + `DecodeWarning::LayoutCacheDropped` (추측 좌표 승격 금지).
    let layout_cache = hx.linesegarray.as_ref().and_then(|array| {
        // The cached lines were laid out with text Core does not hold
        // — wherever a line starts, replaying them would place other text.
        // Checked on the loss itself: once a later change carries a dropped
        // body, the Core control that then holds it must be added to the
        // kept-text list in `convert_ctrl_child` for this to stop firing.
        // 이것을 실패시키는 것: 이 검사 삭제, 또는 본문 없이 열린 시작도 drop
        // (`a_field_across_paragraphs_keeps_its_one_to_one_caches`).
        if lost_field_body {
            ctx.cache_dropped(
                "field body text the reader drops (an open begin, a second begin, or a field kept without its text) is not carried"
                    .into(),
            );
            return None;
        }
        // Conversion records the exact source boundaries when it folds a field,
        // including Memo spans across runs. Do not infer folding from its kind:
        // unrepresentable/open memos still carry their anchor as ordinary text.
        let folded_fields: Vec<_> = origins
            .iter()
            .filter_map(|origin| match origin.boundaries.as_slice() {
                &[begin, end] => Some((begin, end)),
                _ => None,
            })
            .collect();
        let (map, tokens) = match build_wire_map_over_runs(hx_runs, 0, &ctx.source, &folded_fields) {
            Ok(ledger) => ledger,
            Err(reason) => {
                ctx.cache_dropped(reason);
                return None;
            }
        };
        // ledger↔방출 정합 자가검증: 예측 Core 총길이 == 실제 방출 텍스트
        // 총길이 (불일치 = ledger/방출 분기 — choke).
        // Both sides consume the parsed tree: this cannot detect characters
        // lost before deserialization. Raw mixed-text fixtures independently
        // assert wire lengths, Core text and cache boundaries below; comparing
        // another tree-derived total here would retain the same blind spot.
        let emitted_core: u32 = runs.iter()
            .filter_map(|r| r.content.plain_text())
            .map(|t| t.encode_utf16().count() as u32)
            .sum();
        if map.core_end() != emitted_core {
            ctx.cache_dropped(format!(
                "ledger/emission core length mismatch (map {} vs emitted {emitted_core})",
                map.core_end()
            ));
            return None;
        }
        let mut lines = Vec::with_capacity(array.items.len());
        let mut skipped = 0usize;
        for s in &array.items {
            // a line that starts inside a field drops the cache.
            // 이것을 실패시키는 것: 이 검사 삭제(`line_inside_a_field_drops_the_cache`).
            if tokens.inside_field(s.textpos) {
                ctx.cache_dropped(format!("lineseg textpos {} is inside a field", s.textpos));
                return None;
            }
            match map.to_core(s.textpos) {
                Ok(textpos) => {
                    let mut line = hwpforge_core::layout::LineSeg::default();
                    line.textpos = textpos;
                    line.vertpos = s.vertpos;
                    line.vertsize = s.vertsize;
                    line.textheight = s.textheight;
                    line.baseline = s.baseline;
                    line.spacing = s.spacing;
                    line.horzpos = s.horzpos;
                    line.horzsize = s.horzsize;
                    line.flags = s.flags;
                    // where among the zero-length tokens at its Core
                    // position the line starts (`None` = before them all).
                    // 이것을 실패시키는 것: 경계 기록 삭제.
                    line.boundary = tokens.boundary_at(textpos, s.textpos);
                    // The boundaries' skipped tokens stay within a
                    // bound, so N tokens at one place cannot grow N²/2 kinds.
                    // 이것을 실패시키는 것: 이 검사 삭제, 또는 `>` 를 `>=` 로
                    // (`boundary_skip_cap_keeps_the_limit_and_drops_past_it`).
                    skipped += line.boundary.as_ref().map_or(0, |b| b.skip.len());
                    if skipped > hwpforge_core::layout::MAX_PARAGRAPH_BOUNDARY_SKIP {
                        ctx.cache_dropped(format!(
                            "line boundaries pass {skipped} zero-width tokens (limit {})",
                            hwpforge_core::layout::MAX_PARAGRAPH_BOUNDARY_SKIP
                        ));
                        return None;
                    }
                    lines.push(line);
                }
                Err(e) => {
                    ctx.cache_dropped(format!("lineseg textpos {}: {e}", s.textpos));
                    return None;
                }
            }
        }
        Some(hwpforge_core::layout::LayoutCache::new(lines))
    });

    let paragraph = Paragraph {
        end_char_shape,
        runs,
        para_shape_id,
        column_break: hx.column_break != 0,
        page_break: hx.page_break != 0,
        heading_level,
        style_ref,
        layout_cache,
    };
    ctx.source.record_paragraph(hx.source_origin, &paragraph, origins);
    Ok((paragraph, page_settings))
}

/// A run that holds nothing a Core run carries: no child, or a single
/// `<hp:t>` without content. As a paragraph's last run (of two or more) it
/// is the paragraph-end mark's char shape. Shared by the
/// decoder and the preservation walk so both skip the same run.
pub(crate) fn is_end_mark_run(hx: &HxRun) -> bool {
    use crate::schema::section::{HxRunChildKind, HxTextPart};
    let order = if hx.child_order.is_empty() {
        crate::schema::section::legacy_child_order(hx)
    } else {
        hx.child_order.clone()
    };
    match order[..] {
        [] => true,
        // Truly empty on the wire: no text and no inline element. A `<hp:t>`
        // holding only a marker (highlight end, track change, title mark)
        // is not an end mark, though the decoder drops the marker.
        // 이것을 실패시키는 것: 내용 없는 표지 `<hp:t>` 를 끝 run
        // 으로 보기.
        [(HxRunChildKind::Text, idx)] => hx.texts.get(idx).is_some_and(|t| {
            t.parts.iter().all(|part| matches!(part, HxTextPart::Text(s) if s.as_str().is_empty()))
        }),
        _ => false,
    }
}

/// Converts an `HxRun` into one or more Core `Run`s.
///
/// A single HxRun can contain multiple `<hp:t>`, `<hp:tbl>`, `<hp:pic>`,
/// `<hp:ctrl>` (footnote/endnote), and `<hp:rect>` (textbox) elements.
/// Each is converted to a separate Run with the same charPrIDRef.
/// Also returns whether text after a field begin whose end is not in this
/// run was left out of the runs (that body is not carried).
fn convert_run(hx: &HxRun, depth: usize, ctx: &mut DecodeCtx) -> HwpxResult<(Vec<Run>, bool)> {
    let char_shape_id = ctx.char_index(hx.char_pr_id_ref)?;
    // Observe fields before folding or discarding them, in every decoded run
    // (including image captions). Do not depend on Core's paragraph walker.
    for field in hx.ctrls.iter().filter_map(|ctrl| ctrl.field_begin.as_ref()) {
        ctx.has_memo |= field.field_type == "MEMO";
        if let (Some(references), Some(parameters)) = (&ctx.references, &field.parameters) {
            ctx.warnings.extend(references.validate_memo_parameters(parameters, &ctx.part)?);
        }
    }
    let mut runs = Vec::new();
    let mut origins = Vec::new();
    let mut body_sources = Vec::new();
    let mut folded_begin = 0usize;

    // (이미지/글상자 기능): 자식을 **문서 순서**(child_order 사이드카)로
    // 평탄화한다 — 종전 by-kind 고정 순서는 `<t>a</t><pic/><t>b</t>` 를
    // Core `[a, b, pic]` 으로 재배열해 인라인 객체의 앵커 위치를 왜곡했다.
    //
    // field pairing 도 순서 기반: fieldBegin 과 fieldEnd **사이**의 텍스트
    // 자식이 곧 필드 본문이다 — 종전의 `texts.len()==1` 모호성 다운그레이드
    // 는 순서 보존으로 철폐. begin 앞/end 뒤 텍스트는 정상
    // 방출된다 (종전엔 pair 존재 시 run 의 전 텍스트가 드롭 — 한컴 병합
    // run 의 충실도 개선).
    //
    // `HxText::to_run_content` preserves any `<hp:tab>` attribute payload
    // (`width` / `leader` / `tab_type`) as `RunContent::InlineText`.
    let order = if hx.child_order.is_empty() {
        // 수동 생성 HxRun(테스트·내부 도구) 폴백 — 종전 by-kind 순서 재현.
        legacy_child_order(hx)
    } else {
        hx.child_order.clone()
    };

    let carried_starts = carried_field_starts(hx, &order);
    let mut field_begin: Option<&HxFieldBegin> = None;
    let mut field_begin_char_shape: CharShapeIndex = char_shape_id;
    let mut field_body = String::new();
    // 지원하지 않는 필드의 소실은 캐시 유무와 무관하게 보고한다.
    // 운반 가능한 경계는 field_begin 에 넣지 않아 본문이 일반 run 으로 남는다.
    let mut lost_body = false;

    for &(kind, idx) in &order {
        let tag = match kind {
            HxRunChildKind::Text => "t",
            HxRunChildKind::Table => "tbl",
            HxRunChildKind::Picture => "pic",
            HxRunChildKind::Ctrl => "ctrl",
            HxRunChildKind::Rect => "rect",
            HxRunChildKind::Line => "line",
            HxRunChildKind::Ellipse => "ellipse",
            HxRunChildKind::Polygon => "polygon",
            HxRunChildKind::Curve => "curve",
            HxRunChildKind::TextArt => "textart",
            HxRunChildKind::ConnectLine => "connectLine",
            HxRunChildKind::Container => "container",
            HxRunChildKind::Equation => "equation",
            HxRunChildKind::Dutmal => "dutmal",
            HxRunChildKind::Compose => "compose",
            _ => "",
        };
        let source_id = ctx.source.child(hx.origin, tag, idx);
        if kind == HxRunChildKind::Ctrl && hx.ctrls[idx].field_begin.is_some() {
            folded_begin = ctx.source.child(source_id, "fieldBegin", 0);
        }
        let emitted_before = runs.len();
        let previous_source_node = std::mem::replace(&mut ctx.source_node, source_id);
        match kind {
            HxRunChildKind::Text => {
                let text = &hx.texts[idx];
                // Before the field-body `continue`: a field body drops the
                // element too. 이것을 실패시키는 것: 이 검사를 `continue` 뒤로
                // 옮기기(`unknown_elements_inside_t_are_reported_in_and_out_of_fields`).
                if text.has_unknown_part() {
                    ctx.content_lost(
                        "inline_element",
                        "element inside <hp:t> the reader does not know is dropped with its text",
                    );
                }
                if field_begin.is_some() {
                    // 마커 사이 텍스트 = 필드 본문 (문서 순서라 무모호).
                    field_body.push_str(&text.text());
                    body_sources.push(source_id);
                    ctx.source_node = previous_source_node;
                    continue;
                }
                let content = text.to_run_content();
                let keep = match &content {
                    RunContent::Text(s) => !s.is_empty(),
                    RunContent::InlineText(it) => !it.segments.is_empty(),
                    _ => true,
                };
                if keep {
                    runs.push(Run { content, char_shape_id });
                }
            }
            HxRunChildKind::Table => {
                let core_table = convert_table(&hx.tables[idx], depth, ctx)?;
                runs.push(Run { content: RunContent::Table(Box::new(core_table)), char_shape_id });
            }
            HxRunChildKind::Picture => {
                if let Some(image) = convert_picture(&hx.pictures[idx], depth, ctx)? {
                    runs.push(Run { content: RunContent::Image(image), char_shape_id });
                }
            }
            HxRunChildKind::Ctrl => {
                convert_ctrl_child(
                    &hx.ctrls[idx],
                    carried_starts[idx],
                    char_shape_id,
                    depth,
                    &mut runs,
                    &mut field_begin,
                    &mut field_begin_char_shape,
                    &mut field_body,
                    &mut lost_body,
                    ctx,
                )?;
            }
            HxRunChildKind::Rect => {
                if let Some(run) = decode_textbox(&hx.rects[idx], char_shape_id, depth, ctx)? {
                    runs.push(run);
                }
            }
            HxRunChildKind::Line => {
                runs.push(decode_line(&hx.lines[idx], char_shape_id, depth, ctx)?);
            }
            HxRunChildKind::Ellipse => {
                let ellipse = &hx.ellipses[idx];
                if ellipse.has_arc_pr == 1 {
                    if let Some(run) = decode_arc(ellipse, char_shape_id, depth, ctx)? {
                        runs.push(run);
                    }
                } else {
                    runs.push(decode_ellipse(ellipse, char_shape_id, depth, ctx)?);
                }
            }
            HxRunChildKind::Polygon => {
                runs.push(decode_polygon(&hx.polygons[idx], char_shape_id, depth, ctx)?);
            }
            HxRunChildKind::Curve => {
                runs.push(decode_curve(&hx.curves[idx], char_shape_id, depth, ctx)?);
            }
            HxRunChildKind::TextArt => {
                runs.push(decode_textart(&hx.textarts[idx], char_shape_id, depth, ctx)?);
            }
            HxRunChildKind::ConnectLine => {
                runs.push(decode_connect_line(&hx.connect_lines[idx], char_shape_id, depth, ctx)?);
            }
            HxRunChildKind::Container => {
                if let Some(run) = decode_container(&hx.containers[idx], char_shape_id, depth, ctx)?
                {
                    runs.push(run);
                }
            }
            HxRunChildKind::Equation => {
                runs.push(decode_equation(&hx.equations[idx], char_shape_id)?);
            }
            HxRunChildKind::Dutmal => {
                let id = hx.dutmals[idx].style_id_ref;
                ctx.style_index(id)?;
                if id != 0 {
                    ctx.content_lost(
                        "dutmal.styleIDRef",
                        format!("validated style {id} is not carried; output uses default style 0"),
                    );
                }
                runs.push(decode_dutmal(&hx.dutmals[idx], char_shape_id));
            }
            HxRunChildKind::Compose => {
                for cp in &hx.composes[idx].char_prs {
                    if cp.pr_id_ref != u32::MAX {
                        ctx.char_index(cp.pr_id_ref)?;
                    }
                }
                runs.push(decode_compose(&hx.composes[idx], char_shape_id));
            }
            // secPr/titleMark 는 구역·문단 수준에서 소비, switch 는 차트
            // 전용 경로 소유, Other/StrayText 는 미지 요소 자리 — run
            // 방출 없음 (ledger 가 fail-closed 신호로 소비).
            // Nothing recovers these later except a chart in a top-level
            // body paragraph, so everything else is reported as lost
            // ([`DecodeCtx::note_unsupported_run_child`]).
            HxRunChildKind::Switch | HxRunChildKind::Other | HxRunChildKind::Ole => {
                let (in_group, in_master_page) = match kind {
                    HxRunChildKind::Switch => {
                        let is_chart = hx
                            .switches
                            .get(idx)
                            .and_then(|sw| sw.case.as_ref())
                            .is_some_and(|case| case.chart.is_some());
                        ("switch", if is_chart { "chart" } else { "switch" })
                    }
                    HxRunChildKind::Ole => ("unknown", "ole"),
                    _ => ("unknown", "unknown_element"),
                };
                ctx.note_unsupported_run_child(in_group, in_master_page);
            }
            // serde never hands over XML-whitespace-only text here (only
            // `<hp:t>` keeps its blanks), so whatever arrives is document
            // text, NBSP and ideographic space included.
            // 이것을 실패시키는 것: 이 보고 삭제, 또는 `trim()` 으로 공백 판정
            // (`run_children_the_reader_drops_are_reported_lost` NBSP 사례).
            HxRunChildKind::StrayText => {
                ctx.content_lost("run_text", "text directly under <hp:run> is not read");
            }
            HxRunChildKind::SecPr | HxRunChildKind::TitleMark => {}
        }
        ctx.source_node = previous_source_node;
        for run in &mut runs[emitted_before..] {
            let texts = match &run.content {
                RunContent::Text(_) | RunContent::InlineText(_) => vec![source_id],
                RunContent::Control(_) if !body_sources.is_empty() => {
                    std::mem::take(&mut body_sources)
                }
                _ => Vec::new(),
            };
            let node = match run.content.as_control() {
                Some(Control::FieldBoundary {
                    boundary: hwpforge_core::control::FieldBoundary::Start(_),
                }) => ctx.source.child(source_id, "fieldBegin", 0),
                Some(Control::FieldBoundary {
                    boundary: hwpforge_core::control::FieldBoundary::End { .. },
                }) => ctx.source.child(source_id, "fieldEnd", 0),
                _ => source_id,
            };
            if let RunContent::Control(c) = &mut run.content {
                if let Control::FieldBoundary {
                    boundary: hwpforge_core::control::FieldBoundary::Start(start),
                } = c.as_mut()
                {
                    ctx.source.order_parameters(node, &mut start.parameters);
                }
            }
            let end = ctx.source.child(source_id, "fieldEnd", 0);
            let boundaries = if folded_begin != 0
                && end != 0
                && run.content.as_control().is_some()
                && !hwpforge_core::field_view::is_boundary(&run.content)
            {
                vec![folded_begin, end]
            } else {
                Vec::new()
            };
            origins.push(super::source_map::RunOrigin {
                node,
                texts,
                boundaries,
                ..Default::default()
            });
        }
    }

    // A begin left open at the run's end: its body text is not emitted.
    lost_body |= field_begin.is_some() && !field_body.is_empty();
    // Handle self-closing fieldBegin without a matching fieldEnd (e.g. bookmark span start)
    if let Some(fb) = field_begin.take() {
        if fb.field_type == "BOOKMARK" {
            runs.push(Run {
                content: RunContent::Control(Box::new(Control::Bookmark {
                    name: fb.name.clone(),
                    bookmark_type: hwpforge_foundation::BookmarkType::SpanStart,
                })),
                char_shape_id: field_begin_char_shape,
            });
        }
    }

    origins.resize_with(runs.len(), Default::default);
    ctx.last_origins = origins;
    Ok((runs, lost_body))
}

/// `<hp:ctrl>` 자식 하나를 문서 순서 위치에서 변환한다 (분리 헬퍼).
///
/// footnote/endnote/bookmark/indexmark/autoNum/newNum/pageHiding 은 즉시
/// run 으로, fieldBegin/fieldEnd 는 순서 기반 pairing 상태를 갱신한다.
#[allow(clippy::too_many_arguments)]
fn convert_ctrl_child<'a>(
    ctrl: &'a HxCtrl,
    carry_boundary: bool,
    char_shape_id: CharShapeIndex,
    depth: usize,
    runs: &mut Vec<Run>,
    field_begin: &mut Option<&'a HxFieldBegin>,
    field_begin_char_shape: &mut CharShapeIndex,
    field_body: &mut String,
    lost_body: &mut bool,
    ctx: &mut DecodeCtx,
) -> HwpxResult<()> {
    {
        // 이것을 실패시키는 것: 이 보고 삭제
        // (`ctrl_and_sublist_content_is_reported_lost`).
        if ctrl.has_stray_content {
            ctx.content_lost(
                "ctrl_content",
                "text or an element inside <hp:ctrl> the reader does not know is not read",
            );
        }
        // A header/footer is carried only where
        // [`lift_header_footers`] reaches — a body paragraph, its table cells
        // and text boxes, Hancom applying it from the top-level paragraph.
        // Anywhere else (a group's text box, a note, a caption, a master
        // page) its meaning is unconfirmed: reported lost, not dropped.
        // 이것을 실패시키는 것: 이 보고를 지우기
        // (`header_outside_the_lifted_places_is_reported_lost`).
        let lifted = ctx.lifted_header_footers.contains(&(std::ptr::from_ref(ctrl) as usize));
        for (present, kind) in
            [(ctrl.header.is_some(), "header"), (ctrl.footer.is_some(), "footer")]
        {
            if present && !lifted {
                ctx.content_lost(kind, format!("{kind} in a place a {kind} is not carried from"));
            }
        }
        if let Some(number) = convert_ctrl_page_number(ctrl, &mut ctx.warnings) {
            runs.push(Run::control(Control::PageNumber { number }, char_shape_id));
        }
        if let Some(run) = decode_footnote(ctrl, char_shape_id, depth, ctx)? {
            runs.push(run);
        }
        if let Some(run) = decode_endnote(ctrl, char_shape_id, depth, ctx)? {
            runs.push(run);
        }
        if let Some(run) = decode_bookmark(ctrl, char_shape_id) {
            runs.push(run);
        }
        if let Some(run) = decode_indexmark(ctrl, char_shape_id) {
            runs.push(run);
        }
        // Field begin: remember for pairing with fieldEnd — 사이드카 순서
        // 덕에 이후 마주치는 텍스트는 정확히 마커 사이 본문이다.
        if let Some(fb) = &ctrl.field_begin {
            // 미지원 시작을 덮는 경우도 앞 본문의 소실을 보고한다.
            // 이것을 실패시키는 것: 이 누적 삭제.
            *lost_body |= field_begin.is_some() && !field_body.is_empty();
            if carry_boundary {
                runs.push(Run::control(field_start_boundary(fb, depth, ctx)?, char_shape_id));
                *field_begin = None;
            } else {
                *field_begin = Some(fb);
            }
            *field_begin_char_shape = char_shape_id;
            field_body.clear();
        }
        // Field end: pair with remembered fieldBegin and emit control.
        // 본문 = begin 이후 누적된 field_body — 문서 순서라 무모호하므로
        // 종전의 `texts.len()==1` 다운그레이드는 철폐한다.
        if let Some(end) = &ctrl.field_end {
            if let Some(fb) = field_begin.take() {
                let run = decode_field_control(fb, field_body, *field_begin_char_shape, true);
                // 접힌 본문의 보존 목록. 범위로 운반한 BOOKMARK·FORMULA 와
                // 열린 필드는 이 갈래를 타지 않고 일반 run 으로 본문을 남긴다.
                // 이것을 실패시키는 것: 미지원 종류의 본문까지 보존됐다고 승인하기.
                let carried = run.as_ref().is_some_and(|r| {
                    matches!(
                        &r.content,
                        RunContent::Control(c) if matches!(
                            **c,
                            Control::Hyperlink { .. }
                                | Control::Field { .. }
                                | Control::UnknownSummary { .. }
                                | Control::PathField { .. }
                                | Control::CrossRef { .. }
                                | Control::Memo { .. }
                        )
                    )
                });
                *lost_body |= !carried && !field_body.is_empty();
                runs.extend(run);
                field_body.clear();
            } else {
                runs.push(Run::control(
                    Control::FieldBoundary {
                        boundary: hwpforge_core::control::FieldBoundary::End {
                            begin_id: end.begin_id_ref.clone(),
                            field_id: end.fieldid.clone(),
                        },
                    },
                    char_shape_id,
                ));
            }
        }
        // AutoNum (inline page number) — routed to
        // Control::InlinePageNumber. Keep
        // current-page (`PAGE`) and total-page (`TOTAL_PAGE`) distinct;
        // collapsing them would lose user-visible semantics.
        if let Some(an) = &ctrl.auto_num {
            let kind = match an.num_type.as_str() {
                "PAGE" => Some(hwpforge_core::control::InlinePageKind::CurrentPage),
                "TOTAL_PAGE" => Some(hwpforge_core::control::InlinePageKind::TotalPages),
                _ => None,
            };
            if let Some(kind) = kind {
                runs.push(Run {
                    content: RunContent::Control(Box::new(Control::InlinePageNumber { kind })),
                    char_shape_id,
                });
            } else if let Some(control) = decode_auto_number(an, ctx) {
                runs.push(Run { content: RunContent::Control(Box::new(control)), char_shape_id });
            }
        }
        // NewNum (새 번호 지정) — `<hp:newNum num numType/>` →
        // Control::NewNumber. 미지 numType 문자열은 타입을 지어내는 대신
        // Unknown 으로 carry (인코더가 스킵 — atno Unknown 대칭).
        if let Some(nn) = &ctrl.new_num {
            use hwpforge_core::control::NewNumberKind;
            let kind = match nn.num_type.as_str() {
                "PAGE" => NewNumberKind::Page,
                "FOOTNOTE" => NewNumberKind::Footnote,
                "ENDNOTE" => NewNumberKind::Endnote,
                "PICTURE" => NewNumberKind::Picture,
                "TABLE" => NewNumberKind::Table,
                "EQUATION" => NewNumberKind::Equation,
                _ => NewNumberKind::Unknown,
            };
            runs.push(Run {
                content: RunContent::Control(Box::new(Control::NewNumber { kind, number: nn.num })),
                char_shape_id,
            });
        }
        // PageHiding (감추기) — `<hp:pageHiding 6속성/>` →
        // Control::PageHiding (한컴 실측: "0"/"1" 병기).
        if let Some(ph) = &ctrl.page_hiding {
            runs.push(Run {
                content: RunContent::Control(Box::new(Control::PageHiding {
                    hide_header: ph.hide_header != 0,
                    hide_footer: ph.hide_footer != 0,
                    hide_master_page: ph.hide_master_page != 0,
                    hide_border: ph.hide_border != 0,
                    hide_fill: ph.hide_fill != 0,
                    hide_page_num: ph.hide_page_num != 0,
                })),
                char_shape_id,
            });
        }
    }
    Ok(())
}

/// Converts an `HxTable` into a Core `Table`.
fn convert_table(hx: &HxTable, depth: usize, ctx: &mut DecodeCtx) -> HwpxResult<Table> {
    if depth >= MAX_NESTING_DEPTH {
        return Err(HwpxError::InvalidStructure {
            detail: format!(
                "table nesting depth {} exceeds limit of {} in {}",
                depth + 1,
                MAX_NESTING_DEPTH,
                ctx.part
            ),
        });
    }

    let mut rows: Vec<TableRow> = Vec::with_capacity(hx.rows.len());
    for (row_idx, hx_row) in hx.rows.iter().enumerate() {
        let mut cells: Vec<TableCell> = Vec::with_capacity(hx_row.cells.len());
        for (cell_idx, cell) in hx_row.cells.iter().enumerate() {
            ctx.enter(super::PathSeg::TableCell { row: row_idx, cell: cell_idx });
            let result = convert_table_cell(cell, depth, ctx);
            ctx.leave();
            cells.push(result?);
        }
        let height: Option<HwpUnit> = cells.iter().filter_map(|cell| cell.height).max();
        let row: TableRow = match height {
            Some(value) => TableRow::with_height(cells, value),
            None => TableRow::new(cells),
        };
        rows.push(row);
    }
    TableRow::derive_header_rows(&mut rows);

    // Validate declared row count matches actual row count
    if hx.rows.len() != hx.row_cnt as usize {
        return Err(HwpxError::InvalidStructure {
            detail: format!(
                "Table declared rowCnt={} but contains {} <tr> elements",
                hx.row_cnt,
                hx.rows.len()
            ),
        });
    }

    let caption =
        hx.caption.as_ref().map(|c| convert_hx_caption(c, None, depth, ctx)).transpose()?;

    let page_break: TablePageBreak = decode_table_page_break(&hx.page_break)?;
    let width: Option<HwpUnit> = match hx.sz.as_ref() {
        Some(sz) if sz.width > 0 => HwpUnit::new(sz.width).map(Some).map_err(|_| {
            HwpxError::InvalidStructure { detail: format!("invalid table width: {}", sz.width) }
        })?,
        _ => None,
    };
    let cell_spacing: Option<HwpUnit> = match i32::try_from(hx.cell_spacing) {
        Ok(value) => decode_optional_hwp_unit(value, "table cellSpacing")?,
        Err(_) => {
            return Err(HwpxError::InvalidStructure {
                detail: format!("table cellSpacing out of range: {}", hx.cell_spacing),
            });
        }
    };

    let mut table: Table =
        Table::new(rows).with_page_break(page_break).with_repeat_header(hx.repeat_header != 0);
    if let Some(value) = width {
        table = table.with_width(value);
    }
    if let Some(value) = caption {
        table = table.with_caption(value);
    }
    if let Some(value) = cell_spacing {
        table = table.with_cell_spacing(value);
    }
    if hx.border_fill_id_ref > 0 {
        table = table.with_border_fill_id(hx.border_fill_id_ref);
    }
    if let Some(value) = decode_table_margin(hx.out_margin.as_ref())? {
        table = table.with_out_margin(value);
    }
    if let Some(value) = decode_table_margin(hx.in_margin.as_ref())? {
        table = table.with_in_margin(value);
    }
    keep_only_distinct_dormant_margins(&mut table);
    // decode-only 캐시 승격: 재저장 sz height (0/absent = None — native 저작
    // 분할 표 실측, 분할 표에서 양수값은 첫 조각 높이) + 기본 flow pos 판별
    // (렌더러의 verified-profile admission 용).
    let saved_sz_height = match hx.sz.as_ref() {
        Some(sz) if sz.height > 0 => {
            Some(HwpUnit::new(sz.height).map_err(|_| HwpxError::InvalidStructure {
                detail: format!("invalid table sz height: {}", sz.height),
            })?)
        }
        _ => None,
    };
    table = table.with_layout_cache(TableLayoutCache::new(
        saved_sz_height,
        table_pos_is_default_flow(hx.pos.as_ref()),
    ));
    if let Some(placement) = super::shapes::with_z_order(
        decode_table_placement(hx, ctx),
        hx.z_order,
        crate::encoder::table_default_placement,
    ) {
        table = table.with_placement(placement);
    }
    // the size lock. 이것을 실패시키는 것: 읽지 않기
    // (`picture_and_table_protect_round_trip`).
    table.frame.size_protect = hx.sz.as_ref().is_some_and(|sz| sz.protect != 0);
    // E: fixed cell sizes. 이것을 실패시키는 것: 읽지 않기
    // (`table_no_adjust_and_protect_round_trip`).
    table.no_adjust = hx.no_adjust != 0;
    table.cell_zones = decode_cell_zones(hx, &table, ctx);
    // D: a caption box as wide as the table writes back as the table width.
    let table_width = table.width.map(HwpUnit::as_i32).unwrap_or_else(|| {
        table.rows.first().map_or(0, |r| r.cells.iter().map(|c| c.width.as_i32()).sum())
    });
    if let Some(caption) = table.caption.as_mut() {
        if caption.last_width.map(HwpUnit::as_i32) == Some(table_width) {
            caption.last_width = None;
        }
    }
    Ok(table)
}

/// F: the table's `<hp:cellzoneList>`. A zone that starts past its end or
/// reaches outside the grid (or past address 65535) is reported as lost
/// content and dropped (Core `validate` would refuse it).
/// 이것을 실패시키는 것: 읽지 않기 · 행·열 뒤바꿈(`cell_zones_round_trip`) ·
/// 검사 삭제(`invalid_cell_zone_is_reported_as_lost`).
fn decode_cell_zones(hx: &HxTable, table: &Table, ctx: &mut DecodeCtx) -> Vec<CellZone> {
    let Some(list) = hx.cell_zone_list.as_ref() else {
        return Vec::new();
    };
    // A grid wider than `u16` addresses still bounds a zone at 65535, so a
    // kept zone always fits Core's `u16` fields.
    let limit = |n: u32| n.min(u32::from(u16::MAX) + 1);
    let (rows, cols) = TableGrid::from_table(table).map(|g| g.dimensions()).unwrap_or((0, 0));
    let (rows, cols) = (limit(rows), limit(cols));
    let mut zones = Vec::with_capacity(list.zones.len());
    for (i, z) in list.zones.iter().enumerate() {
        let addr = [z.start_row_addr, z.start_col_addr, z.end_row_addr, z.end_col_addr];
        let why = if z.start_row_addr > z.end_row_addr || z.start_col_addr > z.end_col_addr {
            "a start past its end"
        } else if z.end_row_addr >= rows || z.end_col_addr >= cols {
            "a range outside the table"
        } else {
            let a = addr.map(|v| v as u16);
            zones.push(CellZone::new(a[0], a[1], a[2], a[3], z.border_fill_id_ref));
            continue;
        };
        ctx.content_lost("cellzone", format!("cell zone {i} has {why}"));
    }
    zones
}

/// The table's `<hp:pos>` and `textWrap`/`textFlow` as a Core placement,
/// `None` when every field is the placement the encoder writes
/// for `None` ([`crate::encoder::table_default_placement`]) — so a table this
/// codec wrote decodes back to `None`. Missing attributes read as that
/// default.
///
/// 이것을 실패시키는 것: 접기 조건을 `legacy_inline_defaults` 로(우리 API 표가
/// `Some` 으로) / 새 네 필드 중 하나를 접기 비교에서 빼기.
fn decode_table_placement(hx: &HxTable, ctx: &mut DecodeCtx) -> Option<ObjectPlacement> {
    let default = crate::encoder::table_default_placement();
    // Without `<hp:pos>` the position reads as the default, but the table's
    // own `textWrap`/`textFlow` still count (previously dropped).
    // 이것을 실패시키는 것: pos 없을 때 조기 반환으로 되돌리기.
    let Some(pos) = hx.pos.as_ref() else {
        let mut placement = default.clone();
        if !hx.text_wrap.is_empty() {
            placement.text_wrap = ObjectTextWrap::from_hwpx(&hx.text_wrap);
        }
        if !hx.text_flow.is_empty() {
            placement.text_flow = ObjectTextFlow::from_hwpx(&hx.text_flow);
        }
        return (placement != default).then_some(placement);
    };
    let rel = |raw: &str, fallback: &ObjectRelativeTo| {
        if raw.is_empty() {
            fallback.clone()
        } else {
            ObjectRelativeTo::from_hwpx(raw)
        }
    };
    let placement = ObjectPlacement::new(
        if hx.text_wrap.is_empty() {
            default.text_wrap.clone()
        } else {
            ObjectTextWrap::from_hwpx(&hx.text_wrap)
        },
        rel(&pos.vert_rel_to, &default.vert_rel_to),
        rel(&pos.horz_rel_to, &default.horz_rel_to),
    )
    .with_text_flow(if hx.text_flow.is_empty() {
        default.text_flow.clone()
    } else {
        ObjectTextFlow::from_hwpx(&hx.text_flow)
    })
    .with_treat_as_char(pos.treat_as_char != 0)
    .with_flow_with_text(pos.flow_with_text != 0)
    .with_allow_overlap(pos.allow_overlap != 0)
    .with_vert_offset(HwpUnit::new(pos.vert_offset).unwrap_or(HwpUnit::ZERO))
    .with_horz_offset(HwpUnit::new(pos.horz_offset).unwrap_or(HwpUnit::ZERO));
    let placement = super::shapes::with_pos_alignment(placement, pos, ctx);
    (placement != default).then_some(placement)
}

/// wire `<hp:pos>` 가 기본 inline-flow 조합인지 (pos 없음 = 기본).
fn table_pos_is_default_flow(pos: Option<&crate::schema::section::HxTablePos>) -> bool {
    let Some(pos) = pos else {
        return true;
    };
    pos.treat_as_char == 0
        && pos.flow_with_text == 1
        && pos.allow_overlap == 0
        && pos.vert_rel_to.eq_ignore_ascii_case("PARA")
        && pos.horz_rel_to.eq_ignore_ascii_case("COLUMN")
        && pos.vert_offset == 0
        && pos.horz_offset == 0
}

/// Drops a cell's dormant margin that equals the table's padding — the
/// value the encoder writes for such a cell anyway — so only values that
/// would otherwise be lost are carried.
/// 이것을 실패시키는 것: 이 정리를 지우기(같은 값도 실림).
fn keep_only_distinct_dormant_margins(table: &mut Table) {
    let padding = table.in_margin.unwrap_or(TableMargin {
        left: HwpUnit::new(510).expect("510"),
        right: HwpUnit::new(510).expect("510"),
        top: HwpUnit::new(141).expect("141"),
        bottom: HwpUnit::new(141).expect("141"),
    });
    for row in &mut table.rows {
        for cell in &mut row.cells {
            if cell.dormant_margin == Some(padding) {
                cell.dormant_margin = None;
            }
        }
    }
}

/// Converts an `HxTableCell` into a Core `TableCell`.
fn convert_table_cell(
    hx: &HxTableCell,
    depth: usize,
    ctx: &mut DecodeCtx,
) -> HwpxResult<TableCell> {
    let paragraphs = if let Some(sub_list) = &hx.sub_list {
        note_sublist_content(sub_list, ctx);
        let mut out = Vec::with_capacity(sub_list.paragraphs.len());
        for (i, hx_para) in sub_list.paragraphs.iter().enumerate() {
            ctx.enter(super::PathSeg::NestedParagraph(i));
            let result = convert_paragraph(hx_para, false, depth + 1, ctx);
            ctx.leave();
            let (para, _) = result?;
            out.push(para);
        }
        out
    } else {
        vec![Paragraph::new(ctx.para_index(0)?)]
    };

    let (col_span, row_span) = if let Some(cs) = &hx.cell_span {
        let span = |value| {
            u16::try_from(value).map_err(|_| HwpxError::InvalidStructure {
                detail: format!("table cell span {value} exceeds u16 range"),
            })
        };
        (span(cs.col_span)?, span(cs.row_span)?)
    } else {
        (1, 1)
    };

    let width =
        hx.cell_sz.as_ref().and_then(|sz| HwpUnit::new(sz.width).ok()).unwrap_or(HwpUnit::ZERO);
    let height: Option<HwpUnit> = match hx.cell_sz.as_ref() {
        Some(sz) => decode_optional_hwp_unit(sz.height, "table cell height")?,
        None => None,
    };
    // 한컴은 hasMargin="0" 이어도 `<hp:cellMargin>` 에 실효값을 쓴다 —
    // 셀 오버라이드 여부의 진실은 `tc@hasMargin` 이다. element 존재만 보고
    // 승격하면 표 inMargin fallback 이 영원히 죽는다.
    let margin: Option<TableMargin> =
        if hx.has_margin != 0 { decode_table_margin(hx.cell_margin.as_ref())? } else { None };
    // without its own margin the cell still keeps the values Hancom
    // wrote; the table pass drops them when they are the table's padding.
    let dormant_margin: Option<TableMargin> =
        if hx.has_margin == 0 { decode_table_margin(hx.cell_margin.as_ref())? } else { None };
    let vertical_align: Option<TableVerticalAlign> = match hx.sub_list.as_ref() {
        Some(sub_list) => decode_table_vertical_align(&sub_list.vert_align)?,
        None => None,
    };

    // `subList@lineWrap`; an unknown value is reported and read
    // as BREAK. 이것을 실패시키는 것: 읽지 않기 /
    // 미지 값 경고 삭제.
    let line_wrap = match hx.sub_list.as_ref().map(|s| s.line_wrap.as_str()) {
        None | Some("" | "BREAK") => CellLineWrap::Break,
        Some("SQUEEZE") => CellLineWrap::Squeeze,
        Some("KEEP") => CellLineWrap::Keep,
        Some(other) => {
            ctx.warnings.push(super::DecodeWarning::UnknownEnumValue {
                attribute: "hp:subList@lineWrap",
                raw: other.to_string(),
                fallback: "BREAK",
            });
            CellLineWrap::Break
        }
    };

    let mut cell: TableCell = TableCell::with_span(paragraphs, width, col_span, row_span)
        .with_line_wrap(line_wrap)
        .with_header(Some(hx.header != 0));
    if let Some(value) = height {
        cell = cell.with_height(value);
    }
    if hx.border_fill_id_ref > 0 {
        cell = cell.with_border_fill_id(hx.border_fill_id_ref);
    }
    if let Some(value) = margin {
        cell = cell.with_margin(value);
    }
    if let Some(value) = vertical_align {
        cell = cell.with_vertical_align(value);
    }
    cell.dormant_margin = dormant_margin;
    Ok(cell)
}

/// Converts an `HxPic` with `<hc:img>` into a Core `Image`, including an assetless frame.
pub(crate) fn convert_picture(
    hx: &HxPic,
    depth: usize,
    ctx: &mut DecodeCtx,
) -> HwpxResult<Option<Image>> {
    let img = match hx.img.as_ref() {
        Some(img) => img,
        _ => return Ok(None),
    };

    // 이것을 실패시키는 것: 빈 참조 그림을 버리거나 `BinData/` 가짜 키로 만들기.
    let path = if img.binary_item_id_ref.is_empty() {
        String::new()
    } else {
        ctx.image_key(&img.binary_item_id_ref)
    };
    let format = guess_image_format(&img.binary_item_id_ref);

    // 표시 크기 선택 (한컴 실측): `<hp:sz>` 가
    // 항상 실표시 크기다 (한컴-authored 3소스 전수: crop/resize 포함
    // curSz==sz 이거나, 재저장 산출물처럼 curSz=(0,0) 미설정). 0 은
    // "미설정" 이므로 0 이 아닌 첫 후보를 sz → curSz → orgSz 순으로
    // 고른다.
    let candidates = [
        hx.sz.as_ref().map(|s| (s.width, s.height)),
        hx.cur_sz.as_ref().map(|s| (s.width, s.height)),
        hx.org_sz.as_ref().map(|s| (s.width, s.height)),
    ];
    let (width, height) = candidates
        .into_iter()
        .flatten()
        .find(|(w, h)| *w > 0 && *h > 0)
        .map(|(w, h)| {
            (HwpUnit::new(w).unwrap_or(HwpUnit::ZERO), HwpUnit::new(h).unwrap_or(HwpUnit::ZERO))
        })
        .unwrap_or((HwpUnit::ZERO, HwpUnit::ZERO));

    let caption = hx
        .caption
        .as_ref()
        .map(|c| convert_hx_caption(c, Some(width.as_i32()), depth, ctx))
        .transpose()?;
    let placement = super::shapes::with_object_out_margin(
        decode_image_placement(hx, ctx),
        hx.out_margin.as_ref(),
    )?;
    if placement.is_none() && hx.z_order != 0 && !ctx.is_direct_group_child() {
        ctx.placement_not_carried(
            "pic",
            format!("zOrder {} on a picture without hp:pos; it is written as 0", hx.z_order),
        );
    }
    let placement = placement.map(|p| p.with_z_order(hx.z_order));

    let mut image: Image = Image::new(path, width, height, format);
    if let Some(value) = caption {
        image = image.with_caption(value);
    }
    if let Some(value) = placement {
        image = image.with_placement(value);
    }
    image.hyperlink = decode_object_hyperlink(&hx.href, ctx);
    decode_picture_frame(hx, &mut image, ctx);
    super::shapes::settle_picture_frame(&mut image, hx, ctx);
    Ok(Some(image))
}

/// HWPUNIT per image pixel (96 dpi) — the one-pixel tolerance of the
/// whole-image test for a picture without `<hp:imgDim>`.
const HWPUNIT_PER_PIXEL: i64 = 75;

/// A picture's crop (`imgClip`), the extent it is measured in (`imgDim`)
/// and its original box (`orgSz`) → [`Image::crop`], [`Image::image_extent`],
/// the frame's [`original_size`](hwpforge_core::frame::ObjectFrame::original_size).
/// A value equal to what the encoder writes when
/// the field is `None` is folded to `None`, so a re-encode writes the same
/// bytes.
///
/// With `imgDim` the clip attributes are read by name. Without it Hancom
/// has written two orders (named, and `right`/`top` exchanged):
/// the one valid reading (`right > left`, `bottom > top`) is taken;
/// when both are valid and differ the order cannot be told and the crop is
/// reported lost; a reading within one pixel of the image's pixel size × 75
/// is the whole image. The pixel size never stands in for the extent.
fn decode_picture_frame(hx: &HxPic, image: &mut Image, ctx: &mut DecodeCtx) {
    let display = (image.width.as_i32(), image.height.as_i32());
    let units = |(a, b): (i32, i32)| Some((HwpUnit::new(a).ok()?, HwpUnit::new(b).ok()?));

    if let Some(org) = hx.org_sz.as_ref().map(|s| (s.width, s.height)) {
        if org.0 > 0 && org.1 > 0 && org != display {
            match units(org) {
                Some((w, h)) => {
                    image.frame.original_size = Some(hwpforge_foundation::Size::new(w, h));
                }
                None => ctx.content_lost(
                    "picture_original_size",
                    format!("orgSz {}x{} is out of range", org.0, org.1),
                ),
            }
        }
    }

    let dim =
        hx.img_dim.as_ref().map(|d| (d.dim_width, d.dim_height)).filter(|&(w, h)| w > 0 && h > 0);
    let Some(clip) = hx.img_clip.as_ref() else {
        image.image_extent = dim.filter(|&d| d != display).and_then(units);
        return;
    };
    let (l, r, t, b) = (clip.left, clip.right, clip.top, clip.bottom);
    let named = [l, t, r, b];
    let crop = match dim {
        Some((w, h)) => (named != [0, 0, w, h]).then_some(named),
        None => {
            let swapped = [l, r, t, b];
            let valid = |c: [i32; 4]| c[2] > c[0] && c[3] > c[1];
            let chosen = match (valid(named), valid(swapped)) {
                (true, false) => named,
                (false, true) => swapped,
                (true, true) if named == swapped => named,
                (true, true) => {
                    ctx.content_lost(
                        "picture_crop_order",
                        format!(
                            "imgClip left={l} right={r} top={t} bottom={b} without imgDim reads \
                             validly in both orders"
                        ),
                    );
                    return;
                }
                (false, false) => {
                    ctx.content_lost(
                        "picture_crop",
                        format!(
                            "imgClip left={l} right={r} top={t} bottom={b} is empty in both orders"
                        ),
                    );
                    return;
                }
            };
            let reference = hx.img.as_ref().map_or("", |i| i.binary_item_id_ref.as_str());
            let whole = ctx.image_pixels.get(reference).is_some_and(|&(pw, ph)| {
                let [cl, ct, cr, cb] = chosen.map(i64::from);
                let (pw, ph) =
                    (i64::from(pw) * HWPUNIT_PER_PIXEL, i64::from(ph) * HWPUNIT_PER_PIXEL);
                [cl, ct, cr - pw, cb - ph].iter().all(|v| v.abs() <= HWPUNIT_PER_PIXEL)
            });
            if whole {
                None
            } else {
                if chosen != named {
                    ctx.warnings.push(super::DecodeWarning::UnknownEnumValue {
                        attribute: "hp:imgClip@right/top",
                        raw: format!("left={l} right={r} top={t} bottom={b}"),
                        fallback: "right/top exchanged",
                    });
                }
                Some(chosen)
            }
        }
    };
    let Some([cl, ct, cr, cb]) = crop else {
        image.image_extent = dim.filter(|&d| d != display).and_then(units);
        return;
    };
    let edge = |v: i32| HwpUnit::new(v).ok();
    let (Some(left), Some(top), Some(right), Some(bottom)) =
        (edge(cl), edge(ct), edge(cr), edge(cb))
    else {
        ctx.content_lost(
            "picture_crop",
            format!("imgClip left={l} right={r} top={t} bottom={b} is out of range"),
        );
        return;
    };
    let extent = dim.map(units);
    if extent == Some(None) {
        ctx.content_lost(
            "picture_crop",
            format!("imgDim {:?} is out of range", dim.unwrap_or_default()),
        );
        return;
    }
    image.crop = Some(ImageCrop { left, top, right, bottom });
    image.image_extent = extent.flatten();
}

/// A caption number (`<hp:autoNum numType="PICTURE|TABLE|EQUATION">`) →
/// [`Control::AutoNumber`]. A format Core cannot hold — an
/// unknown `type`, a character attribute longer than one character, a
/// `supscript` other than `0`/`1` — and a `numType` nothing reads are
/// reported lost rather than written as the default. Page numbers are
/// decoded by the caller; note numbers belong to the note head.
fn decode_auto_number(an: &HxAutoNum, ctx: &mut DecodeCtx) -> Option<Control> {
    match auto_number_control(an) {
        Ok(control) => control,
        Err((kind, reason)) => {
            ctx.content_lost(kind, reason);
            None
        }
    }
}

/// The Core control a caption number decodes to: `Ok(None)` for a kind
/// decoded elsewhere (page and note numbers), `Err((kind, reason))` for one
/// Core cannot hold. Shared with the patch path's run counting
/// ([`crate::patch`]), which must advance exactly when a run is made.
pub(crate) fn auto_number_control(
    an: &HxAutoNum,
) -> Result<Option<Control>, (&'static str, String)> {
    use hwpforge_core::control::{AutoNumberFormat, AutoNumberKind};
    let kind = match an.num_type.as_str() {
        "PICTURE" => AutoNumberKind::Picture,
        "TABLE" => AutoNumberKind::Table,
        "EQUATION" => AutoNumberKind::Equation,
        "FOOTNOTE" | "ENDNOTE" | "PAGE" | "TOTAL_PAGE" => return Ok(None),
        other => {
            return Err(("auto_number", format!("autoNum numType {other:?} is not carried")));
        }
    };
    let Some(hx) = an.auto_num_format.as_ref() else {
        return Ok(Some(Control::AutoNumber {
            kind,
            num: an.num,
            format: AutoNumberFormat::default(),
        }));
    };
    let mut lost = Vec::new();
    let number_type = if hx.format_type.is_empty() {
        Some(hwpforge_foundation::NumberFormatType::Digit)
    } else {
        super::header::parse_number_format_opt(&hx.format_type)
    };
    if number_type.is_none() {
        lost.push(format!("type {:?}", hx.format_type));
    }
    let mut one_char = |name: &str, value: &str| {
        let mut chars = value.chars();
        match (chars.next(), chars.next()) {
            (first, None) => first,
            _ => {
                lost.push(format!("{name} {value:?}"));
                None
            }
        }
    };
    let user_char = one_char("userChar", &hx.user_char);
    let prefix = one_char("prefixChar", &hx.prefix_char);
    let suffix = one_char("suffixChar", &hx.suffix_char);
    let superscript = match hx.supscript.as_str() {
        "" | "0" => false,
        "1" => true,
        other => {
            lost.push(format!("supscript {other:?}"));
            false
        }
    };
    if !lost.is_empty() {
        return Err((
            "auto_number_format",
            format!("autoNum {} format not carried: {}", an.num_type, lost.join(", ")),
        ));
    }
    let format = AutoNumberFormat {
        number_type: number_type.unwrap_or_default(),
        user_char,
        prefix,
        suffix,
        superscript,
    };
    Ok(Some(Control::AutoNumber { kind, num: an.num, format }))
}

/// What Hancom appends to the URL in an object's `href` (every picture link
/// in the corpus: `http://www.korea.kr;1;0;0;`).
pub(crate) const OBJECT_HYPERLINK_SUFFIX: &str = ";1;0;0;";

/// The URL of an object's `href` (`<url>;1;0;0;`). Empty = no link. A value
/// in any other form is reported as lost rather than guessed at.
fn decode_object_hyperlink(href: &str, ctx: &mut DecodeCtx) -> Option<String> {
    if href.is_empty() {
        return None;
    }
    match href.strip_suffix(OBJECT_HYPERLINK_SUFFIX) {
        Some(url) if !url.is_empty() => Some(url.to_string()),
        _ => {
            ctx.content_lost(
                "picture_hyperlink",
                format!("unrecognised object hyperlink {href:?}"),
            );
            None
        }
    }
}

fn decode_image_placement(hx: &HxPic, ctx: &mut DecodeCtx) -> Option<ObjectPlacement> {
    let pos = hx.pos.as_ref()?;

    Some(super::shapes::with_pos_alignment(
        ObjectPlacement::new(
            if hx.text_wrap.is_empty() {
                ObjectTextWrap::TopAndBottom
            } else {
                ObjectTextWrap::from_hwpx(&hx.text_wrap)
            },
            if pos.vert_rel_to.is_empty() {
                ObjectRelativeTo::Para
            } else {
                ObjectRelativeTo::from_hwpx(&pos.vert_rel_to)
            },
            if pos.horz_rel_to.is_empty() {
                ObjectRelativeTo::Para
            } else {
                ObjectRelativeTo::from_hwpx(&pos.horz_rel_to)
            },
        )
        .with_text_flow(if hx.text_flow.is_empty() {
            ObjectTextFlow::BothSides
        } else {
            ObjectTextFlow::from_hwpx(&hx.text_flow)
        })
        .with_treat_as_char(pos.treat_as_char != 0)
        .with_flow_with_text(pos.flow_with_text != 0)
        .with_allow_overlap(pos.allow_overlap != 0)
        .with_vert_offset(HwpUnit::new(pos.vert_offset).unwrap_or(HwpUnit::ZERO))
        .with_horz_offset(HwpUnit::new(pos.horz_offset).unwrap_or(HwpUnit::ZERO)),
        pos,
        ctx,
    ))
}

// ── Footnote / Endnote / TextBox decoding ────────────────────────

/// Decodes an `HxCtrl`'s footnote into a Core `Run`, if present.
fn decode_footnote(
    ctrl: &HxCtrl,
    char_shape_id: CharShapeIndex,
    depth: usize,
    ctx: &mut DecodeCtx,
) -> HwpxResult<Option<Run>> {
    let hx = match &ctrl.foot_note {
        Some(note) => note,
        None => return Ok(None),
    };
    ctx.enter(super::PathSeg::Footnote);
    let result = decode_note_paragraphs(hx, depth, ctx);
    ctx.leave();
    let paragraphs = result?;
    Ok(Some(Run {
        content: RunContent::Control(Box::new(Control::Footnote {
            inst_id: hx.inst_id.map(hwpforge_core::ObjectId::new),
            paragraphs,
        })),
        char_shape_id,
    }))
}

/// Decodes an `HxCtrl`'s endnote into a Core `Run`, if present.
fn decode_endnote(
    ctrl: &HxCtrl,
    char_shape_id: CharShapeIndex,
    depth: usize,
    ctx: &mut DecodeCtx,
) -> HwpxResult<Option<Run>> {
    let hx = match &ctrl.end_note {
        Some(note) => note,
        None => return Ok(None),
    };
    ctx.enter(super::PathSeg::Endnote);
    let result = decode_note_paragraphs(hx, depth, ctx);
    ctx.leave();
    let paragraphs = result?;
    Ok(Some(Run {
        content: RunContent::Control(Box::new(Control::Endnote {
            inst_id: hx.inst_id.map(hwpforge_core::ObjectId::new),
            paragraphs,
        })),
        char_shape_id,
    }))
}

/// Decodes an `HxFootNote` (or `HxEndNote`, same type) sub-list into paragraphs.
fn decode_note_paragraphs(
    hx: &HxFootNote,
    depth: usize,
    ctx: &mut DecodeCtx,
) -> HwpxResult<Vec<Paragraph>> {
    // 인코더가 주입한 `[autoNum head run, " " spacer run]` 쌍(번호 머리)은
    // 표현 산물이라 Core 로 올리지 않는다 — 대칭 드롭으로 `decode∘encode` 가
    // Core 고정점을 유지한다 (구조 편집기의 NotRoundTripSafe 게이트가
    // 이 계약을 집행: spacer 만 살아남으면 사이클마다 " " run 이 누적된다).
    // 한컴 wire 는 autoNum 과 본문 텍스트를 **같은 run** 에 넣으므로(실측)
    // 이 시그니처에 걸리지 않는다 — 한컴 본문은 있는 그대로 보존.
    let strip = injected_head_range(&hx.sub_list).unwrap_or(0);
    decode_sublist_paragraphs_skipping(&hx.sub_list, strip, depth, ctx)
}

/// 노트 본문 첫 문단에서 인코더 주입 번호-머리 쌍의 위치를 찾는다.
///
/// 쌍 시그니처 (인코더 `inject_note_autonum_head` 와 대칭):
/// run[0] = autoNum(FOOTNOTE/ENDNOTE)-전용 ctrl 만 담은 run (텍스트·개체 없음),
/// run[1] = 정확히 한 칸 공백(`" "`) 텍스트만 담은 spacer run.
/// 제목 여부와 관계없이 선두 두 run만 인식한다. 뒤쪽의 유사 쌍은
/// 저작 내용일 수 있으므로 offset 탐색으로 오탐 범위를 넓히지 않는다.
/// Returns how many leading runs of the first paragraph the pair takes.
pub(crate) fn injected_head_range(sub_list: &HxSubList) -> Option<usize> {
    let first = sub_list.paragraphs.first()?;
    let [head, spacer, ..] = first.runs.as_slice() else { return None };
    (is_injected_note_head_run(head) && is_injected_note_spacer_run(spacer)).then_some(2)
}

/// autoNum(FOOTNOTE/ENDNOTE)-전용 head run 판정 — 다른 payload 가 섞인
/// run(한컴 fused 형태 포함)은 내용 보존을 위해 해당하지 않는다.
fn is_injected_note_head_run(run: &HxRun) -> bool {
    if !run.texts.is_empty() || !hx_run_has_no_objects(run) || run.ctrls.len() != 1 {
        return false;
    }
    // D.3-7: nothing the reader drops may sit beside the ctrl (`ole`, an
    // unknown element, run text) — those runs are decoded and reported.
    // 이것을 실패시키는 것: 이 비교 생략
    // (`note_number_heads_with_unknown_content_are_kept_and_reported` h·i·j).
    if !run_child_kinds_are(run, &[HxRunChildKind::Ctrl]) {
        return false;
    }
    let ctrl = &run.ctrls[0];
    let is_note_autonum = ctrl
        .auto_num
        .as_ref()
        .is_some_and(|an| matches!(an.num_type.as_str(), "FOOTNOTE" | "ENDNOTE"));
    // autoNum 외 payload(newNum·colPr 등)가 같은 ctrl 에 있으면 드롭 금지.
    is_note_autonum && *ctrl == HxCtrl { auto_num: ctrl.auto_num.clone(), ..Default::default() }
}

/// 정확히 한 칸 공백(`" "`)만 담은 spacer run 판정 (인코더 `note_spacer_run`
/// 방출 형태와 정확 일치 — 그 외 ws-only run 은 내용으로 보존).
///
/// Known markers inside `<hp:t>` (`markpenBegin`·`markpenEnd`·`titleMark`)
/// project to empty text and are dropped with the pair as before;
/// an unknown element or a sibling the reader drops keeps the pair.
/// 이것을 실패시키는 것: `has_unknown_part` 생략(c), 종류 비교 생략(b·e),
/// parts 정확 일치로 좁히기(f·g 가 떼어지지 않음)
/// (`note_number_heads_with_unknown_content_are_kept_and_reported`).
fn is_injected_note_spacer_run(run: &HxRun) -> bool {
    run.ctrls.is_empty()
        && hx_run_has_no_objects(run)
        && run_child_kinds_are(run, &[HxRunChildKind::Text])
        && run.texts.len() == 1
        && !run.texts[0].has_unknown_part()
        && run.texts[0].text() == " "
}

/// Whether the run's children, in document order, are exactly `kinds` — the
/// sidecar for a parsed run, the by-kind order for a hand-built one.
fn run_child_kinds_are(run: &HxRun, kinds: &[HxRunChildKind]) -> bool {
    let order =
        if run.child_order.is_empty() { legacy_child_order(run) } else { run.child_order.clone() };
    order.iter().map(|&(kind, _)| kind).eq(kinds.iter().copied())
}

/// run 에 텍스트/ctrl 외 개체 payload 가 전혀 없는지 (head/spacer 공용 검사).
///
/// 구조 분해로 전 필드를 강제 나열한다 — `HxRun` 에 payload 필드가 추가되면
/// 여기서 컴파일이 깨져 새 payload 를 조용히 삼키는 오인 드롭을 방지한다.
/// `textarts` 누락으로 TextArt 가 head 쌍과 함께 삭제될 뻔한 사례도 막는다.
fn hx_run_has_no_objects(run: &HxRun) -> bool {
    let HxRun {
        origin: _,
        char_pr_id_ref: _,
        sec_pr,
        texts: _, // head 는 비어야·spacer 는 " " 하나 — 호출부 별도 검사
        tables,
        pictures,
        ctrls: _, // 호출부 별도 검사 (head = autoNum-전용 1개, spacer = 0개)
        rects,
        lines,
        ellipses,
        polygons,
        curves,
        connect_lines,
        equations,
        switches,
        title_mark,
        dutmals,
        composes,
        containers,
        textarts,
        child_order: _, // 순서 메타데이터 — payload 아님
    } = run;
    sec_pr.is_none()
        && title_mark.is_none()
        && tables.is_empty()
        && pictures.is_empty()
        && rects.is_empty()
        && lines.is_empty()
        && ellipses.is_empty()
        && polygons.is_empty()
        && curves.is_empty()
        && connect_lines.is_empty()
        && equations.is_empty()
        && switches.is_empty()
        && dutmals.is_empty()
        && composes.is_empty()
        && containers.is_empty()
        && textarts.is_empty()
}

/// Decodes an `HxCtrl`'s bookmark into a Core `Run`, if present.
fn decode_bookmark(ctrl: &HxCtrl, char_shape_id: CharShapeIndex) -> Option<Run> {
    let bm = ctrl.bookmark.as_ref()?;
    Some(Run {
        content: RunContent::Control(Box::new(Control::Bookmark {
            name: bm.name.clone(),
            bookmark_type: hwpforge_foundation::BookmarkType::Point,
        })),
        char_shape_id,
    })
}

/// Decodes an `HxCtrl`'s indexmark into a Core `Run`, if present.
fn decode_indexmark(ctrl: &HxCtrl, char_shape_id: CharShapeIndex) -> Option<Run> {
    let im = ctrl.indexmark.as_ref()?;
    Some(Run {
        content: RunContent::Control(Box::new(Control::IndexMark {
            primary: im.first_key.clone(),
            secondary: im.second_key.clone(),
        })),
        char_shape_id,
    })
}

/// Collects all text content from an `HxRun`'s `<hp:t>` elements.
///
/// Used to extract the display text between a fieldBegin and fieldEnd pair.
/// Extracts named parameter values from an `HxFieldBegin`'s parameters.
fn get_field_param(fb: &HxFieldBegin, name: &str) -> Option<String> {
    let params = fb.parameters.as_ref()?;
    for sp in &params.string_params {
        if sp.name == name {
            return Some(sp.value.clone());
        }
    }
    for ip in &params.integer_params {
        if ip.name == name {
            return Some(ip.value.clone());
        }
    }
    for bp in &params.boolean_params {
        if bp.name == name {
            return Some(bp.value.clone());
        }
    }
    None
}

/// Parses an object reference with the decoder's unsigned integer rules.
/// Shared by structural reference closure, including wire definitions.
pub(crate) fn reference_object_id(value: &str) -> Option<u64> {
    value.parse::<u64>().ok()
}

/// Decodes one RefPath envelope, retaining unrecognized object syntax as Raw.
/// Structural editing rejects Raw instead of guessing its target.
pub(crate) fn decode_crossref_target(
    path: &str,
    ref_type: &hwpforge_foundation::RefType,
) -> hwpforge_core::control::RefTarget {
    use hwpforge_core::control::RefTarget;
    let target = path.strip_prefix('?').unwrap_or(path);
    let target = target.strip_suffix(';').unwrap_or(target);
    // 이것을 실패시키는 것: 책갈피 이름을 숫자 객체로 해석하거나 숫자 파싱을 문자열 비교로 대체.
    if matches!(ref_type, hwpforge_foundation::RefType::Bookmark) {
        RefTarget::Name(target.strip_prefix('#').unwrap_or(target).to_string())
    } else if let Some(id) = target.strip_prefix('#').and_then(reference_object_id) {
        RefTarget::Object(hwpforge_core::ObjectId::new(id))
    } else {
        RefTarget::Raw(target.to_string())
    }
}

/// Decodes a fieldBegin into the appropriate Core `Control`, using the run's text as display text.
///
/// Returns `None` for unrecognized field types.
fn decode_field_control(
    fb: &HxFieldBegin,
    text: &str,
    char_shape_id: CharShapeIndex,
    unambiguous_body: bool,
) -> Option<Run> {
    let control = match fb.field_type.as_str() {
        "HYPERLINK" => {
            let url = get_field_param(fb, "Path").unwrap_or_default();
            Control::Hyperlink { text: text.to_string(), url }
        }
        "BOOKMARK" => Control::Bookmark {
            name: fb.name.clone(),
            bookmark_type: hwpforge_foundation::BookmarkType::SpanStart,
        },
        "CLICK_HERE" | "DATE" | "TIME" | "DOC_SUMMARY" | "USER_INFO" => {
            let ft = fb.field_type.parse::<hwpforge_foundation::FieldType>().ok()?;
            // Round-trip the cached body value. ClickHere 의 본문
            // `<hp:t>` 는 사용자가 채운 값이다 — 미채움 상태에서는 본문 ==
            // Direction 힌트이고, 인코더가 이를 그대로 방출하므로 verbatim
            // carry 가 byte-중립이다 (encoder/section/field.rs).
            //
            // 단, ClickHere 는 patch 텍스트 슬롯과 짝을 이루므로(semantic
            // 게이트 = display_text 비어있지 않음, patch.rs) 본문 귀속이
            // 무모호할 때(`unambiguous_body`)만 carry 한다 — 모호하면
            // 라벨 텍스트를 값으로 오귀속하는 대신 미채움으로 다운그레이드.
            // DATE/TIME 류 캐시 값은 슬롯이 없으므로 종전대로 연결 carry.
            let display_text =
                if unambiguous_body || !matches!(ft, hwpforge_foundation::FieldType::ClickHere) {
                    text.to_string()
                } else {
                    String::new()
                };
            Control::Field {
                field_type: ft,
                hint_text: get_field_param(fb, "Direction"),
                help_text: get_field_param(fb, "HelpState"),
                name: Some(fb.name.clone()).filter(|s| !s.is_empty()),
                display_text,
            }
        }
        "SUMMERY" => {
            // 한글 uses type="SUMMERY" (typo for Summary) for SUMMERY auto-fields.
            // Map Command $token to semantic FieldType. Unknown tokens
            // are preserved verbatim as Control::UnknownSummary. The
            // run's body text is the cached resolved value — round-trip it.
            let cmd = get_field_param(fb, "Command").unwrap_or_default();
            match hwpforge_foundation::FieldType::from_summary_token(&cmd) {
                Some(ft) => Control::Field {
                    field_type: ft,
                    hint_text: None,
                    help_text: None,
                    name: Some(fb.name.clone()).filter(|s| !s.is_empty()),
                    display_text: text.to_string(),
                },
                None => Control::UnknownSummary { token: cmd, display_text: text.to_string() },
            }
        }
        "PATH" => {
            // Hancom-native `<hp:fieldBegin type="PATH">` carries
            // the path/file-name format code in the `Format` parameter (NOT
            // `Property` like SUMMERY). Round-trips back to `Control::PathField`.
            // Falls back to the raw Command string via
            // `PathFieldCommand::Unknown` for any non-canonical token.
            // The run's body text is the cached resolved path — round-trip it.
            let cmd = get_field_param(fb, "Format")
                .or_else(|| get_field_param(fb, "Command"))
                .unwrap_or_default();
            Control::PathField {
                command: hwpforge_core::control::PathFieldCommand::from_wire(&cmd),
                display_text: text.to_string(),
            }
        }
        "CROSSREF" => {
            // fix: RefPath wire is wrapped in a `?…;` envelope
            // (`?#<instId>;` / `?<name>;` — the same form the encoder
            // emits). Unwrap exactly one leading `?` and one trailing `;`
            // (tolerant when absent) BEFORE boundary-decoding. The old
            // `trim_start_matches("?#")` only handled the literal `?#`
            // prefix and never the `;` terminator, so Object lifting never
            // fired and every decode→encode cycle accumulated `?`/`;`.
            //
            // Known normalizations (Core semantics preserved):
            // - a bookmark NAME that itself starts with `#` or ends with
            //   `;` is indistinguishable from envelope/anchor decoration
            //   and re-encodes without it (`?#foo;` → `?foo;`);
            // - files corrupted by the old accumulating bug (`??…;;`)
            //   stabilize after one unwrap per decode but are NOT healed
            //   back to a clean Object/Name form.
            let path = get_field_param(fb, "RefPath").unwrap_or_default();
            let rt = get_field_param(fb, "RefType")
                .and_then(|s| s.parse::<hwpforge_foundation::RefType>().ok())
                .unwrap_or_default();
            let ct = get_field_param(fb, "RefContentType")
                .and_then(|s| s.parse::<hwpforge_foundation::RefContentType>().ok())
                .unwrap_or_default();
            let hl = get_field_param(fb, "RefHyperLink").map(|s| s == "true").unwrap_or(false);
            let target = decode_crossref_target(&path, &rt);
            // The field body is the text the reference
            // displays — kept, so the encoder writes it back (before, it was
            // dropped and the encoder wrote the target's name instead). Only
            // a body read whole (its begin and end in one run) is kept.
            // 이것을 실패시키는 것: 본문을 버리기(`a_closed_cross_reference_keeps_its_text`).
            Control::CrossRef {
                target,
                ref_type: rt,
                content_type: ct,
                as_hyperlink: hl,
                display_text: if unambiguous_body { text.to_string() } else { String::new() },
            }
        }
        _ => return None,
    };
    Some(Run { content: RunContent::Control(Box::new(control)), char_shape_id })
}

// Shape decode functions (decode_textbox, decode_line, decode_ellipse, decode_polygon)
// are defined in `super::shapes`.
use super::shapes::{
    decode_arc, decode_connect_line, decode_container, decode_curve, decode_ellipse, decode_line,
    decode_polygon, decode_textart, decode_textbox,
};

/// Decodes an `HxEquation` into a Core `Run` with `Control::Equation`.
///
/// Equations have no shape common block and no recursive sub-content,
/// so no `depth` parameter is needed.
fn decode_equation(eq: &HxEquation, char_shape_id: CharShapeIndex) -> HwpxResult<Run> {
    let script = eq.script.as_ref().map(|s| s.text.clone()).unwrap_or_default();

    let (width, height) = eq
        .sz
        .as_ref()
        .map(|sz| {
            (
                HwpUnit::new(sz.width).unwrap_or(HwpUnit::ZERO),
                HwpUnit::new(sz.height).unwrap_or(HwpUnit::ZERO),
            )
        })
        .unwrap_or((HwpUnit::ZERO, HwpUnit::ZERO));

    Ok(Run {
        content: RunContent::Control(Box::new(Control::Equation {
            script,
            width,
            height,
            base_line: eq.base_line,
            text_color: parse_hex_color(&eq.text_color).unwrap_or(Color::BLACK),
            // Same cleaning as the encoder, so a no-op round trip stays one.
            font: crate::wire_xml::clean_font_name(&eq.font),
            inst_id: None,
        })),
        char_shape_id,
    })
}

/// Decodes an `HxDutmal` into a Core `Run` with `Control::Dutmal`.
/// `mainText`/`subText` use XML character-data rules, like field `stringParam`;
/// they are not body `t` payloads (see the channel table in `wire_xml`).
fn decode_dutmal(dutmal: &HxDutmal, char_shape_id: CharShapeIndex) -> Run {
    let position = match dutmal.pos_type.as_str() {
        "BOTTOM" => DutmalPosition::Bottom,
        "RIGHT" => DutmalPosition::Right,
        "LEFT" => DutmalPosition::Left,
        _ => DutmalPosition::Top,
    };
    let align = match dutmal.align.as_str() {
        "LEFT" => DutmalAlign::Left,
        "RIGHT" => DutmalAlign::Right,
        _ => DutmalAlign::Center,
    };
    Run {
        content: RunContent::Control(Box::new(Control::Dutmal {
            main_text: dutmal.main_text.clone(),
            sub_text: dutmal.sub_text.clone(),
            position,
            sz_ratio: dutmal.sz_ratio,
            align,
            metadata: {
                let mut m = hwpforge_core::DutmalMetadata::default();
                m.option = dutmal.option;
                m
            },
        })),
        char_shape_id,
    }
}

/// Decodes an `HxCompose` into a Core `Run` with `Control::Compose`.
///
/// Carries all 10 `<hp:charPr prIDRef="N"/>` references verbatim so a
/// `HWPX → Core → HWPX` round-trip preserves which slots have actual
/// overrides vs. the `u32::MAX` "no override" sentinel.
fn decode_compose(compose: &HxCompose, char_shape_id: CharShapeIndex) -> Run {
    Run {
        content: RunContent::Control(Box::new(Control::Compose {
            compose_text: compose.compose_text.clone(),
            circle_type: compose.circle_type.clone(),
            char_sz: compose.char_sz,
            compose_type: compose.compose_type.clone(),
            char_pr_ids: compose.char_prs.iter().map(|cp| cp.pr_id_ref).collect(),
        })),
        char_shape_id,
    }
}

/// Decodes an `HxChart` into a Core `Run` with `Control::Chart`.
///
/// Looks up the chart's OOXML XML by `chartIDRef` and parses it into
/// structured chart data. Returns `None` if the chart XML is not found.
fn decode_chart(
    hx: &HxChart,
    char_shape_id: CharShapeIndex,
    chart_xmls: &HashMap<String, String>,
) -> HwpxResult<Option<Run>> {
    let chart_xml = match chart_xmls.get(&hx.chart_id_ref) {
        Some(xml) => xml,
        None => return Ok(None),
    };

    let parsed = super::chart::parse_chart_xml(chart_xml, &hx.chart_id_ref)?;

    let (width, height) = hx
        .sz
        .as_ref()
        .map(|sz| {
            (
                HwpUnit::new(sz.width).unwrap_or(HwpUnit::ZERO),
                HwpUnit::new(sz.height).unwrap_or(HwpUnit::ZERO),
            )
        })
        .unwrap_or((HwpUnit::ZERO, HwpUnit::ZERO));

    Ok(Some(Run {
        content: RunContent::Control(Box::new(Control::Chart {
            chart_type: parsed.chart_type,
            data: parsed.data,
            width,
            height,
            title: parsed.title,
            legend: parsed.legend,
            grouping: parsed.grouping,
            bar_shape: parsed.bar_shape,
            explosion: parsed.explosion,
            of_pie_type: parsed.of_pie_type,
            radar_style: parsed.radar_style,
            wireframe: parsed.wireframe,
            bubble_3d: parsed.bubble_3d,
            scatter_style: parsed.scatter_style,
            show_markers: parsed.show_markers,
            stock_variant: parsed.stock_variant,
        })),
        char_shape_id,
    }))
}

/// Parses a `#RRGGBB` hex string into a [`Color`].
pub(crate) fn parse_hex_color(s: &str) -> Option<Color> {
    parse_hex_color_raw(s)
}

/// Converts paragraphs from an `HxSubList` into Core `Paragraph`s.
///
/// Reuses [`convert_paragraph`] at `depth + 1` to track nesting.
pub(crate) fn decode_sublist_paragraphs(
    sub_list: &HxSubList,
    depth: usize,
    ctx: &mut DecodeCtx,
) -> HwpxResult<Vec<Paragraph>> {
    decode_sublist_paragraphs_skipping(sub_list, 0, depth, ctx)
}

/// [`decode_sublist_paragraphs`] + 첫 문단의 run 구간 `(offset, count)` 생략.
///
/// 주입 번호-머리 쌍 드롭 전용 — subtree 전체 clone(중첩 note 에서 중첩
/// clone, 메모리 증폭) 대신 첫 문단만 재구성한다.
fn decode_sublist_paragraphs_skipping(
    sub_list: &HxSubList,
    strip_first: usize,
    depth: usize,
    ctx: &mut DecodeCtx,
) -> HwpxResult<Vec<Paragraph>> {
    if depth >= MAX_NESTING_DEPTH {
        return Err(HwpxError::InvalidStructure {
            detail: format!(
                "sublist nesting depth {} exceeds limit of {} in {}",
                depth + 1,
                MAX_NESTING_DEPTH,
                ctx.part
            ),
        });
    }
    note_sublist_content(sub_list, ctx);
    let mut out = Vec::with_capacity(sub_list.paragraphs.len());
    for (i, hx_para) in sub_list.paragraphs.iter().enumerate() {
        ctx.enter(super::PathSeg::NestedParagraph(i));
        // The number head is skipped by reading the paragraph from its
        // third run on — no copy of the paragraph (copying it copied
        // every object in it, at every nesting level).
        // 이것을 실패시키는 것: 번호 머리를 건너뛰지 않기(`footnote_roundtrip_via_decoder`).
        let skip = if i == 0 { strip_first } else { 0 };
        let result = convert_paragraph_from(hx_para, skip, false, depth + 1, ctx);
        ctx.leave();
        let (para, _) = result?;
        out.push(para);
    }
    Ok(out)
}

/// Reports text or an element other than `<hp:p>` inside a `<hp:subList>`,
/// once per sub-list at the sub-list's own path. Every place that turns a
/// sub-list into paragraphs calls it outside its paragraph loop.
/// 이것을 실패시키는 것: 호출 지점 하나 삭제, 또는 반복문 안으로 옮기기(문단
/// 0개면 무음, 여러 개면 중복) (`ctrl_and_sublist_content_is_reported_lost`).
fn note_sublist_content(sub_list: &HxSubList, ctx: &mut DecodeCtx) {
    if sub_list.has_stray_content {
        ctx.content_lost(
            "sublist_content",
            "text or an element other than a paragraph inside <hp:subList> is not read",
        );
    }
}

/// Converts an `HxCaption` into a Core `Caption`.
///
/// Parses side, gap, optional width, and paragraph content from the schema type.
/// `object_width` is the width the encoder writes as `lastWidth` for this
/// object; a `lastWidth` equal to it decodes to `None`, any other value is
/// kept (`None` object width keeps every value — the caller normalizes).
pub(crate) fn convert_hx_caption(
    hx: &HxCaption,
    object_width: Option<i32>,
    depth: usize,
    ctx: &mut DecodeCtx,
) -> HwpxResult<Caption> {
    let side = match hx.side.as_str() {
        "RIGHT" => CaptionSide::Right,
        "TOP" => CaptionSide::Top,
        "BOTTOM" => CaptionSide::Bottom,
        // LEFT is default per schema default_caption_side()
        _ => CaptionSide::Left,
    };

    let width =
        if hx.width > 0 { Some(HwpUnit::new(hx.width).unwrap_or(HwpUnit::ZERO)) } else { None };

    let gap = HwpUnit::new(hx.gap).unwrap_or(HwpUnit::new(850).unwrap());

    ctx.enter(super::PathSeg::Caption);
    let result = decode_sublist_paragraphs(&hx.sub_list, depth, ctx);
    ctx.leave();
    let paragraphs = result?;

    // D: `fullSz` and `lastWidth` (every HWP5 twin examined). 이것을 실패시키는 것:
    // `fullSz` 무시 · `lastWidth` 정규화 생략/반전(`caption_full_size_and_last_width_round_trip`).
    // A value Core cannot hold is a loss, not "equal to the object width".
    // 이것을 실패시키는 것: 이 손실 진단 삭제
    // (`caption_last_width_out_of_range_is_lost`).
    let last_width = if Some(i64::from(hx.last_width)) == object_width.map(i64::from) {
        None
    } else {
        let value = i32::try_from(hx.last_width).ok().and_then(|v| HwpUnit::new(v).ok());
        if value.is_none() {
            ctx.content_lost(
                "caption",
                format!("caption lastWidth {} is out of range", hx.last_width),
            );
        }
        value
    };
    let mut caption = Caption::new(paragraphs, side)
        .with_gap(gap)
        .with_full_size(hx.full_sz != 0)
        .with_last_width(last_width);
    caption.width = width;
    Ok(caption)
}

/// Guesses image format from the file reference name.
fn guess_image_format(name: &str) -> ImageFormat {
    let lower = name.to_ascii_lowercase();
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
        ImageFormat::Unknown(name.to_string())
    }
}

/// Extracts `PageSettings` from an `HxSecPr`.
fn extract_page_settings(sec_pr: &crate::schema::section::HxSecPr) -> Option<PageSettings> {
    use hwpforge_foundation::GutterType;

    let page_pr = sec_pr.page_pr.as_ref()?;

    let width = HwpUnit::new(page_pr.width).unwrap_or_else(|_| {
        // A4 width default
        HwpUnit::new(59528).unwrap_or(HwpUnit::ZERO)
    });
    let height = HwpUnit::new(page_pr.height).unwrap_or_else(|_| {
        // A4 height default
        HwpUnit::new(84188).unwrap_or(HwpUnit::ZERO)
    });

    let m = page_pr.margin.as_ref();
    let margin_left = m.and_then(|m| HwpUnit::new(m.left).ok()).unwrap_or(HwpUnit::ZERO);
    let margin_right = m.and_then(|m| HwpUnit::new(m.right).ok()).unwrap_or(HwpUnit::ZERO);
    let margin_top = m.and_then(|m| HwpUnit::new(m.top).ok()).unwrap_or(HwpUnit::ZERO);
    let margin_bottom = m.and_then(|m| HwpUnit::new(m.bottom).ok()).unwrap_or(HwpUnit::ZERO);
    let header_margin = m.and_then(|m| HwpUnit::new(m.header).ok()).unwrap_or(HwpUnit::ZERO);
    let footer_margin = m.and_then(|m| HwpUnit::new(m.footer).ok()).unwrap_or(HwpUnit::ZERO);
    let gutter = m.and_then(|m| HwpUnit::new(m.gutter).ok()).unwrap_or(HwpUnit::ZERO);

    let gutter_type = match page_pr.gutter_type.as_str() {
        "LEFT_RIGHT" => GutterType::LeftRight,
        "TOP_ONLY" => GutterType::TopOnly,
        "TOP_BOTTOM" => GutterType::TopBottom,
        _ => GutterType::LeftOnly,
    };

    // No HWPX attribute exists for mirror_margins.
    let mirror_margins = false;

    // 한글 실제 동작: WIDELY=portrait (세로), NARROWLY=landscape (가로)
    // KS X 6101 스펙과 반대! (landscape 값 반전)
    let landscape = page_pr.landscape == "NARROWLY";

    Some(PageSettings {
        width,
        height,
        margin_left,
        margin_right,
        margin_top,
        margin_bottom,
        header_margin,
        footer_margin,
        gutter,
        gutter_type,
        mirror_margins,
        landscape,
    })
}

/// Extracts [`Visibility`] from an `HxSecPr`.
fn extract_visibility(
    sec_pr: &crate::schema::section::HxSecPr,
) -> Option<hwpforge_core::section::Visibility> {
    use hwpforge_foundation::ShowMode;

    let hx = sec_pr.visibility.as_ref()?;

    let parse_show_mode = |s: &str| -> ShowMode {
        match s {
            "HIDE_ALL" => ShowMode::HideAll,
            "SHOW_ODD" => ShowMode::ShowOdd,
            "SHOW_EVEN" => ShowMode::ShowEven,
            _ => ShowMode::ShowAll,
        }
    };

    Some(hwpforge_core::section::Visibility {
        hide_first_header: hx.hide_first_header != 0,
        hide_first_footer: hx.hide_first_footer != 0,
        hide_first_master_page: hx.hide_first_master_page != 0,
        hide_first_page_num: hx.hide_first_page_num != 0,
        hide_first_empty_line: hx.hide_first_empty_line != 0,
        show_line_number: hx.show_line_number != 0,
        border: parse_show_mode(&hx.border),
        fill: parse_show_mode(&hx.fill),
    })
}

/// Extracts [`LineNumberShape`] from an `HxSecPr`.
///
/// `restartType` is read as one of the names `PAGE` (1), `SECTION` (2) or
/// `CONTINUOUS` (0), or as a decimal number that fits `u8`, which is kept as
/// that number. Any other non-empty string is read as 0 and reported as an
/// `UnknownEnumValue` warning that carries the original string.
///
/// An empty string is read as 0 without a warning. The schema gives a missing
/// attribute and an explicit `restartType=""` the same empty string, so the
/// two cannot be told apart here.
fn extract_line_number_shape(
    sec_pr: &crate::schema::section::HxSecPr,
    warnings: &mut Vec<super::DecodeWarning>,
) -> Option<hwpforge_core::section::LineNumberShape> {
    let hx = sec_pr.line_number_shape.as_ref()?;

    // Hancom writes the number of the chosen restart option: 1 = per page,
    // 2 = per section, 3 = continue from the previous number (Windows Hangul
    // 2024 saves). A number is kept as written so the encoder writes it back;
    // the named forms keep their earlier meaning.
    let restart_type = match hx.restart_type.as_str() {
        "PAGE" => 1,
        "SECTION" => 2,
        "CONTINUOUS" | "" => 0,
        other => match other.parse::<u8>() {
            Ok(number) => number,
            Err(_) => {
                warnings.push(super::DecodeWarning::UnknownEnumValue {
                    attribute: "hp:lineNumberShape@restartType",
                    raw: other.to_string(),
                    fallback: "0",
                });
                0
            }
        },
    };

    Some(hwpforge_core::section::LineNumberShape {
        restart_type,
        count_by: hx.count_by,
        distance: HwpUnit::new(hx.distance).unwrap_or(HwpUnit::ZERO),
        start_number: hx.start_number,
    })
}

/// 비지원 각주/미주 번호 정책을 경고한다 (무음 정규화 방지).
///
/// 인코더는 `<hp:footNotePr>/<hp:endNotePr>` 를 한컴 기본
/// (`type="CONTINUOUS"`) 고정값으로 재생성한다 — Core 에 정책을 나를 자리가
/// 아직 없기 때문 (typed 승격은 공개 API 변경). 그
/// 사이 `ON_SECTION` 등 비기본 정책 문서는 재인코드에서 정책이 바뀌므로,
/// 디코드 시점에 warning-first 로 표면화한다.
fn warn_unsupported_note_policy(
    sec_pr: &crate::schema::section::HxSecPr,
    warnings: &mut Vec<super::DecodeWarning>,
) {
    for (pr, attribute) in [
        (&sec_pr.foot_note_pr, "hp:footNotePr/hp:numbering@type"),
        (&sec_pr.end_note_pr, "hp:endNotePr/hp:numbering@type"),
    ] {
        let Some(policy) = pr.as_ref().and_then(|p| p.numbering.as_ref()) else { continue };
        // 결측(None) = 기본 적용·정상. 명시된 값은 빈 문자열 포함 전부
        // 대조한다 — explicit `type=""` 로 경고를 우회할 수 없다.
        if let Some(t) = policy.policy_type.as_deref() {
            if t != "CONTINUOUS" {
                warnings.push(super::DecodeWarning::UnknownEnumValue {
                    attribute,
                    raw: t.to_string(),
                    fallback: "CONTINUOUS",
                });
            }
        }
    }
}

/// Extracts [`BeginNum`] from an `HxSecPr`'s `<hp:startNum>` element.
fn extract_begin_num(
    sec_pr: &crate::schema::section::HxSecPr,
    warnings: &mut Vec<super::DecodeWarning>,
) -> Option<hwpforge_core::section::BeginNum> {
    let sn = sec_pr.start_num.as_ref()?;
    Some(hwpforge_core::section::BeginNum {
        page: sn.page,
        pic: sn.pic,
        tbl: sn.tbl,
        equation: sn.equation,
        footnote: 1,
        endnote: 1,
        page_starts_on: parse_page_starts_on(&sn.page_starts_on, warnings),
    })
}

/// Parses an HWPX `pageStartsOn` string into [`PageStartsOn`].
///
/// 빈 문자열(속성 결측) = `Both` (스펙 기본, 경고 없음). 미지 값은
/// `Both` 폴백 + 경고 표면화.
fn parse_page_starts_on(
    s: &str,
    warnings: &mut Vec<super::DecodeWarning>,
) -> hwpforge_core::section::PageStartsOn {
    use hwpforge_core::section::PageStartsOn;
    match s {
        "" | "BOTH" | "Both" | "both" => PageStartsOn::Both,
        "EVEN" | "Even" | "even" => PageStartsOn::Even,
        "ODD" | "Odd" | "odd" => PageStartsOn::Odd,
        _ => {
            warnings.push(super::DecodeWarning::UnknownEnumValue {
                attribute: "hp:startNum@pageStartsOn",
                raw: s.to_string(),
                fallback: "BOTH",
            });
            PageStartsOn::Both
        }
    }
}

/// Extracts [`PageBorderFillEntry`] list from an `HxSecPr`.
fn extract_page_border_fills(
    sec_pr: &crate::schema::section::HxSecPr,
) -> Option<Vec<hwpforge_core::section::PageBorderFillEntry>> {
    if sec_pr.page_border_fills.is_empty() {
        return None;
    }

    let entries = sec_pr
        .page_border_fills
        .iter()
        .map(|hx| {
            let offset = hx.offset.as_ref().map_or(
                hwpforge_core::section::PageBorderFillEntry::default().offset,
                |o| {
                    [
                        HwpUnit::new(o.left).unwrap_or(HwpUnit::ZERO),
                        HwpUnit::new(o.right).unwrap_or(HwpUnit::ZERO),
                        HwpUnit::new(o.top).unwrap_or(HwpUnit::ZERO),
                        HwpUnit::new(o.bottom).unwrap_or(HwpUnit::ZERO),
                    ]
                },
            );

            hwpforge_core::section::PageBorderFillEntry {
                apply_type: hx.apply_type.clone(),
                border_fill_id: hx.border_fill_id,
                text_border: if hx.text_border.is_empty() {
                    "PAPER".to_string()
                } else {
                    hx.text_border.clone()
                },
                header_inside: hx.header_inside != 0,
                footer_inside: hx.footer_inside != 0,
                fill_area: if hx.fill_area.is_empty() {
                    "PAPER".to_string()
                } else {
                    hx.fill_area.clone()
                },
                offset,
            }
        })
        .collect();

    Some(entries)
}

// ── Ctrl conversion helpers ──────────────────────────────────────

/// Extracts [`ColumnSettings`] from an `HxCtrl`'s `colPr` element, if present.
///
/// Returns `None` if the ctrl has no `colPr` or if `colCount <= 1`
/// (single-column is represented as `column_settings: None` on Section).
fn convert_ctrl_column_settings(ctrl: &HxCtrl) -> Option<ColumnSettings> {
    let col_pr = ctrl.col_pr.as_ref()?;

    // Single column (colCount=0 or 1) → None (default layout)
    if col_pr.col_count <= 1 {
        return None;
    }

    let column_type = match col_pr.col_type.as_str() {
        "PARALLEL" => ColumnType::Parallel,
        _ => ColumnType::Newspaper, // default
    };

    let layout = match col_pr.layout.as_str() {
        "RIGHT" => ColumnLayoutMode::Right,
        "MIRROR" => ColumnLayoutMode::Mirror,
        _ => ColumnLayoutMode::Left, // default
    };

    let columns = if col_pr.same_sz == 1 || col_pr.columns.is_empty() {
        // Equal-width columns: build from col_count + same_gap
        let gap = HwpUnit::new(col_pr.same_gap).unwrap_or(HwpUnit::ZERO);
        (0..col_pr.col_count)
            .map(|i| ColumnDef {
                width: HwpUnit::ZERO, // 한글 calculates actual widths
                gap: if i < col_pr.col_count - 1 { gap } else { HwpUnit::ZERO },
            })
            .collect()
    } else {
        // Variable-width columns: read from <hp:col> children
        col_pr
            .columns
            .iter()
            .map(|c| ColumnDef {
                width: HwpUnit::new(c.width).unwrap_or(HwpUnit::ZERO),
                gap: HwpUnit::new(c.gap).unwrap_or(HwpUnit::ZERO),
            })
            .collect()
    };

    let col_line = col_pr.col_line.as_ref().map(|cl| ColumnLine {
        line_type: col_line_type_from_hwpx(&cl.line_type),
        width: parse_mm_width(&cl.width),
        color: parse_hex_color(&cl.color).unwrap_or(Color::BLACK),
    });

    Some(ColumnSettings { column_type, layout_mode: layout, columns, col_line })
}

/// Maps a HWPX `colLine`/border `LineType2` wire string (UPPER_SNAKE) back to a
/// Core [`BorderLineType`]. Unknown values fall back to `Solid`.
fn col_line_type_from_hwpx(s: &str) -> BorderLineType {
    match s {
        "NONE" => BorderLineType::None,
        "DASH" => BorderLineType::Dash,
        "DOT" => BorderLineType::Dot,
        "DASH_DOT" => BorderLineType::DashDot,
        "DASH_DOT_DOT" => BorderLineType::DashDotDot,
        "LONG_DASH" => BorderLineType::LongDash,
        "DOUBLE_SLIM" => BorderLineType::DoubleSlim,
        _ => BorderLineType::Solid,
    }
}

/// Parses an HWPX width string in millimetres (e.g. `"0.7 mm"`) into a
/// [`HwpUnit`]. Returns [`HwpUnit::ZERO`] for unparseable input.
fn parse_mm_width(s: &str) -> HwpUnit {
    let num = s.trim().trim_end_matches("mm").trim();
    num.parse::<f64>().ok().and_then(|mm| HwpUnit::from_mm(mm).ok()).unwrap_or(HwpUnit::ZERO)
}

/// Collects the headers and footers of one top-level body paragraph in wire
/// order, including the ones written inside its table cells and text boxes
/// (recursively), and anchors each to that paragraph (`para_idx`).
///
/// Only table cells and text boxes (`<hp:rect>` with `<hp:drawText>`) are
/// searched: those are where Hancom documents put them (the nested
/// ones observed were all in table cells). Header/footer controls in other
/// nested places (footnotes, captions, group children) are still dropped by
/// run conversion. The patch preservation walker (`patch.rs`) must search
/// exactly the same places, or its text slots stop lining up.
///
/// # Errors
///
/// Propagates paragraph conversion failures inside a header/footer.
fn lift_header_footers(
    runs: &[HxRun],
    para_idx: usize,
    headers: &mut Vec<HeaderFooter>,
    footers: &mut Vec<HeaderFooter>,
    ctx: &mut DecodeCtx,
) -> HwpxResult<()> {
    for_each_liftable_ctrl(runs, &mut |ctrl| {
        ctx.enter(super::PathSeg::Header(headers.len()));
        let header_result = convert_ctrl_header(ctrl, ctx);
        ctx.leave();
        if let Some(hf) = header_result? {
            headers.push(anchored(hf, para_idx));
        }
        ctx.enter(super::PathSeg::Footer(footers.len()));
        let footer_result = convert_ctrl_footer(ctrl, ctx);
        ctx.leave();
        if let Some(hf) = footer_result? {
            footers.push(anchored(hf, para_idx));
        }
        Ok(())
    })
}

/// Every `<hp:ctrl>` whose header/footer is carried from a top-level
/// paragraph's `runs`: the paragraph's own, and those in its table cells
/// and text boxes, recursively (Hancom applies a header/footer in
/// a cell as if it sat in the paragraph holding the table).
fn for_each_liftable_ctrl<'a>(
    runs: &'a [HxRun],
    visit: &mut dyn FnMut(&'a HxCtrl) -> HwpxResult<()>,
) -> HwpxResult<()> {
    use crate::schema::section::HxRunChildKind as K;
    for hx_run in runs {
        let order = if hx_run.child_order.is_empty() {
            crate::schema::section::legacy_child_order(hx_run)
        } else {
            hx_run.child_order.clone()
        };
        for (kind, idx) in order {
            match kind {
                K::Ctrl => visit(&hx_run.ctrls[idx])?,
                // 이것을 실패시키는 것: 이 갈래를 지우기
                // (`nested_footer_in_table_cell_is_lifted_with_its_anchor`).
                K::Table => {
                    for cell in hx_run.tables[idx].rows.iter().flat_map(|row| &row.cells) {
                        if let Some(sub_list) = &cell.sub_list {
                            for para in &sub_list.paragraphs {
                                for_each_liftable_ctrl(&para.runs, visit)?;
                            }
                        }
                    }
                }
                // 이것을 실패시키는 것: 이 갈래를 지우기
                // (`nested_header_in_text_box_is_lifted`).
                K::Rect => {
                    if let Some(draw_text) = &hx_run.rects[idx].draw_text {
                        for para in &draw_text.sub_list.paragraphs {
                            for_each_liftable_ctrl(&para.runs, visit)?;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// `hf` anchored to top-level paragraph `index`; paragraph 0 is `None`, the
/// same meaning, so first-paragraph headers keep their JSON and compare
/// equal to API-built ones.
fn anchored(mut hf: HeaderFooter, index: usize) -> HeaderFooter {
    // 이것을 실패시키는 것: 0 을 `Some(0)` 으로(`build_section_preservation_lifts_nested_footer_controls`).
    hf.anchor_paragraph = (index != 0).then_some(index);
    hf
}

/// Extracts a [`HeaderFooter`] from an `HxCtrl`'s header element, if present.
///
/// # Errors
///
/// 머리말 내부 문단 변환 실패를 전파한다 (`filter_map` 무음
/// 삼킴은 캐시·본문 소실을 숨겼다).
fn convert_ctrl_header(ctrl: &HxCtrl, ctx: &mut DecodeCtx) -> HwpxResult<Option<HeaderFooter>> {
    ctrl.header
        .as_ref()
        .map(|hx| convert_header_footer(hx, "hp:header@applyPageType", ctx))
        .transpose()
}

/// Extracts a [`HeaderFooter`] from an `HxCtrl`'s footer element, if present.
///
/// # Errors
///
/// 꼬리말 내부 문단 변환 실패를 전파한다 (`convert_ctrl_header` 참조).
fn convert_ctrl_footer(ctrl: &HxCtrl, ctx: &mut DecodeCtx) -> HwpxResult<Option<HeaderFooter>> {
    ctrl.footer
        .as_ref()
        .map(|hx| convert_header_footer(hx, "hp:footer@applyPageType", ctx))
        .transpose()
}

/// Converts an `HxHeaderFooter` into a Core [`HeaderFooter`].
///
/// # Errors
///
/// 내부 문단 변환 실패를 전파한다 — 머리말 문단이 조용히 사라지면
/// 렌더/왕복이 결손을 인지할 수 없다 (fail-open 금지).
fn convert_header_footer(
    hx: &HxHeaderFooter,
    attribute: &'static str,
    ctx: &mut DecodeCtx,
) -> HwpxResult<HeaderFooter> {
    let apply_page_type = parse_apply_page_type(&hx.apply_page_type, attribute, &mut ctx.warnings);

    let hf = if let Some(sub_list) = &hx.sub_list {
        note_sublist_content(sub_list, ctx);
        let mut paragraphs = Vec::with_capacity(sub_list.paragraphs.len());
        for (i, hx_para) in sub_list.paragraphs.iter().enumerate() {
            ctx.enter(super::PathSeg::NestedParagraph(i));
            let result = convert_paragraph(hx_para, false, 0, ctx);
            ctx.leave();
            let (para, _) = result?;
            paragraphs.push(para);
        }
        let mut hf = HeaderFooter::new(paragraphs, apply_page_type);
        // 컨테이너 기하 승격 — 밴드 재생의 필수 입력.
        hf.vert_align = parse_vert_align(&sub_list.vert_align, &mut ctx.warnings);
        hf.text_width =
            HwpUnit::new(i32::try_from(sub_list.text_width).unwrap_or(0)).unwrap_or(HwpUnit::ZERO);
        hf.text_height =
            HwpUnit::new(i32::try_from(sub_list.text_height).unwrap_or(0)).unwrap_or(HwpUnit::ZERO);
        hf
    } else {
        HeaderFooter::new(Vec::new(), apply_page_type)
    };
    Ok(hf)
}

/// Decodes one master page part (`Contents/masterpage{global}.xml`) owned by
/// section `section_index`.
///
/// The `<hp:subList>` goes through the common paragraph decoder, so the
/// master page carries every run kind the body does. Warnings name the real
/// part and a `section[s].masterpage[global]…` path. `image_pixels` are the
/// package's image sizes, so a picture without `imgDim` is judged whole as
/// in the body.
///
/// # Errors
///
/// [`HwpxError::XmlParse`] naming the part when it is not well-formed or
/// does not match the master page shape, and paragraph decode failures.
#[cfg(test)]
pub(crate) fn parse_master_page(
    xml: &str,
    section_index: usize,
    global: usize,
    image_pixels: &HashMap<String, (u32, u32)>,
) -> HwpxResult<(hwpforge_core::section::MasterPage, Vec<super::DecodeWarning>)> {
    parse_master_page_with_references(xml, section_index, global, image_pixels, None)
        .map(|(master, warnings, _, _)| (master, warnings))
}

pub(crate) fn parse_master_page_with_references(
    xml: &str,
    section_index: usize,
    global: usize,
    image_pixels: &HashMap<String, (u32, u32)>,
    references: Option<&crate::header_references::HeaderReferences>,
) -> HwpxResult<(hwpforge_core::section::MasterPage, Vec<super::DecodeWarning>, bool, Vec<String>)>
{
    use hwpforge_core::section::{MasterPage, MasterPageSpecial};

    let file = crate::encoder::package::masterpage_part_name(global);
    let xml = crate::wire_xml::prepare_body_text_for_serde(xml).map_err(|e| {
        HwpxError::XmlParse { file: file.clone(), detail: xml_error_detail(&e.into()) }
    })?;
    let hx: crate::schema::section::HxMasterPage = xml_from_str(&xml)
        .map_err(|e| HwpxError::XmlParse { file, detail: xml_error_detail(&e) })?;
    let mut ctx = DecodeCtx::for_master_page(section_index, global);
    ctx.references = references.cloned();
    if let Some(references) = references {
        ctx.warnings.extend(references.validate_auxiliary_xml(&xml, &ctx.part)?);
    }
    ctx.image_pixels = image_pixels.clone();

    // xs:nonNegativeInteger; 결측 = 0. 해석 불가는 아래에서 손실로 보고한다.
    let page_number = match hx.page_number.trim() {
        "" => Some(0),
        s => s.parse::<u32>().ok(),
    };
    let (apply_page_type, special) = match hx.page_type.as_str() {
        "" | "BOTH" => (ApplyPageType::Both, None),
        "EVEN" => (ApplyPageType::Even, None),
        "ODD" => (ApplyPageType::Odd, None),
        "LAST_PAGE" => (ApplyPageType::Both, Some(MasterPageSpecial::LastPage)),
        "OPTIONAL_PAGE" => (
            ApplyPageType::Both,
            Some(MasterPageSpecial::OptionalPage { page_number: page_number.unwrap_or(0) }),
        ),
        other => {
            // 이것을 실패시키는 것: 이 손실 보고를 지우기 — 경고만 남으면 재인코드
            // 편집기가 거부하지 못하고 그 바탕쪽이 모든 쪽에 번진다.
            ctx.warnings.push(super::DecodeWarning::UnknownEnumValue {
                attribute: "masterPage@type",
                raw: other.to_string(),
                fallback: "BOTH",
            });
            ctx.content_lost(
                "master_page_apply_type",
                format!("master page type {other:?} is not carried; it would apply to every page"),
            );
            (ApplyPageType::Both, None)
        }
    };
    let is_optional = matches!(special, Some(MasterPageSpecial::OptionalPage { .. }));
    match page_number {
        None => ctx.content_lost(
            "master_page_page_number",
            format!("pageNumber {:?} is not a page number", hx.page_number),
        ),
        Some(n) if n != 0 && !is_optional => ctx.content_lost(
            "master_page_page_number",
            format!("pageNumber {n} is only carried for OPTIONAL_PAGE"),
        ),
        Some(_) => {}
    }
    let page_duplicate = parse_master_page_flag(&hx.page_duplicate, "pageDuplicate", &mut ctx);
    let page_front = parse_master_page_flag(&hx.page_front, "pageFront", &mut ctx);

    let mut master = match &hx.sub_list {
        Some(sub_list) => {
            // Core 가 담지 않는 subList 속성이 기본값이 아니면 재인코드가 기본값으로
            // 바꾼다 — 손실로 보고한다.
            // 이것을 실패시키는 것: 이 보고를 지우기
            // (`master_page_sublist_attributes_core_cannot_hold_are_reported`).
            let unsupported: Vec<String> = [
                ("textDirection", sub_list.text_direction.as_str(), &["", "HORIZONTAL"][..]),
                ("lineWrap", sub_list.line_wrap.as_str(), &["", "BREAK"][..]),
            ]
            .into_iter()
            .filter(|(_, v, ok)| !ok.contains(v))
            .map(|(k, v, _)| format!("{k}={v:?}"))
            .chain(
                [
                    ("linkListIDRef", sub_list.link_list_id_ref),
                    ("linkListNextIDRef", sub_list.link_list_next_id_ref),
                    ("hasTextRef", sub_list.has_text_ref),
                    ("hasNumRef", sub_list.has_num_ref),
                ]
                .into_iter()
                .filter(|(_, v)| *v != 0)
                .map(|(k, v)| format!("{k}={v}")),
            )
            .collect();
            if !unsupported.is_empty() {
                ctx.content_lost(
                    "master_page_sublist",
                    format!(
                        "subList {} is not carried; it would be written as the default",
                        unsupported.join(", ")
                    ),
                );
            }
            let paragraphs = decode_sublist_paragraphs(sub_list, 0, &mut ctx)?;
            let mut master = MasterPage::new(apply_page_type, paragraphs);
            master.vert_align = parse_vert_align(&sub_list.vert_align, &mut ctx.warnings);
            master.text_width = HwpUnit::new(i32::try_from(sub_list.text_width).unwrap_or(0))
                .unwrap_or(HwpUnit::ZERO);
            master.text_height = HwpUnit::new(i32::try_from(sub_list.text_height).unwrap_or(0))
                .unwrap_or(HwpUnit::ZERO);
            master
        }
        None => MasterPage::new(apply_page_type, Vec::new()),
    };
    master.special = special;
    master.page_duplicate = page_duplicate;
    master.page_front = page_front;
    Ok((master, ctx.warnings, ctx.has_memo, ctx.image_references))
}

/// Reads an `xs:boolean` master page attribute (`0`/`1`/`false`/`true`,
/// missing = false). Any other value falls back to false and is reported.
fn parse_master_page_flag(raw: &str, name: &'static str, ctx: &mut DecodeCtx) -> bool {
    match raw.trim() {
        "" | "0" | "false" => false,
        "1" | "true" => true,
        other => {
            ctx.content_lost(
                "master_page_flag",
                format!("masterPage@{name} {other:?} is not a boolean; read as false"),
            );
            false
        }
    }
}

/// Parses an HWPX `vertAlign` string into [`hwpforge_foundation::VerticalAlign`].
///
/// 결측(빈 문자열) = `Top` (기본, 경고 없음). 미지 값 = `Top` 폴백 + 경고.
fn parse_vert_align(
    s: &str,
    warnings: &mut Vec<super::DecodeWarning>,
) -> hwpforge_foundation::VerticalAlign {
    use hwpforge_foundation::VerticalAlign;
    match s {
        "" | "TOP" => VerticalAlign::Top,
        "CENTER" => VerticalAlign::Center,
        "BOTTOM" => VerticalAlign::Bottom,
        _ => {
            warnings.push(super::DecodeWarning::UnknownEnumValue {
                attribute: "hp:subList@vertAlign",
                raw: s.to_string(),
                fallback: "TOP",
            });
            VerticalAlign::Top
        }
    }
}

/// Extracts a [`PageNumber`] from an `HxCtrl`'s page_num element, if present.
fn convert_ctrl_page_number(
    ctrl: &HxCtrl,
    warnings: &mut Vec<super::DecodeWarning>,
) -> Option<PageNumber> {
    let hx = ctrl.page_num.as_ref()?;
    Some(convert_page_number(hx, warnings))
}

/// Converts an `HxPageNum` into a Core [`PageNumber`].
fn convert_page_number(hx: &HxPageNum, warnings: &mut Vec<super::DecodeWarning>) -> PageNumber {
    let position = parse_page_number_position(&hx.pos, warnings);
    let number_format = match super::header::parse_number_format_opt(&hx.format_type) {
        Some(format) => format,
        None => {
            if !hx.format_type.is_empty() {
                warnings.push(super::DecodeWarning::UnknownEnumValue {
                    attribute: "hp:pageNum@formatType",
                    raw: hx.format_type.clone(),
                    fallback: "DIGIT",
                });
            }
            hwpforge_foundation::NumberFormatType::Digit
        }
    };
    if hx.side_char.is_empty() {
        PageNumber::new(position, number_format)
    } else {
        PageNumber::with_decoration(position, number_format, hx.side_char.clone())
    }
}

/// Parses an HWPX `applyPageType` string into [`ApplyPageType`].
fn parse_apply_page_type(
    s: &str,
    attribute: &'static str,
    warnings: &mut Vec<super::DecodeWarning>,
) -> ApplyPageType {
    match s {
        // 결측(빈 문자열) = 기본값 적용이 정상 — 경고 없음.
        "" | "BOTH" | "Both" | "both" => ApplyPageType::Both,
        "EVEN" | "Even" | "even" => ApplyPageType::Even,
        "ODD" | "Odd" | "odd" => ApplyPageType::Odd,
        _ => {
            // 미지 값 폴백은 유지하되 표면화한다 (증거 세탁 금지).
            warnings.push(super::DecodeWarning::UnknownEnumValue {
                attribute,
                raw: s.to_string(),
                fallback: "BOTH",
            });
            ApplyPageType::Both
        }
    }
}

/// Parses an HWPX `pos` string into [`PageNumberPosition`].
fn parse_page_number_position(
    s: &str,
    warnings: &mut Vec<super::DecodeWarning>,
) -> PageNumberPosition {
    match s {
        "NONE" => PageNumberPosition::None,
        // 결측(빈 문자열) = 기본값 적용이 정상 — 경고 없음.
        "" | "TOP_CENTER" => PageNumberPosition::TopCenter,
        "TOP_LEFT" => PageNumberPosition::TopLeft,
        "TOP_RIGHT" => PageNumberPosition::TopRight,
        "BOTTOM_LEFT" => PageNumberPosition::BottomLeft,
        "BOTTOM_CENTER" => PageNumberPosition::BottomCenter,
        "BOTTOM_RIGHT" => PageNumberPosition::BottomRight,
        "OUTSIDE_TOP" => PageNumberPosition::OutsideTop,
        "OUTSIDE_BOTTOM" => PageNumberPosition::OutsideBottom,
        "INSIDE_TOP" => PageNumberPosition::InsideTop,
        "INSIDE_BOTTOM" => PageNumberPosition::InsideBottom,
        _ => {
            // 미지 값 폴백 표면화.
            warnings.push(super::DecodeWarning::UnknownEnumValue {
                attribute: "hp:pageNum@pos",
                raw: s.to_string(),
                fallback: "TOP_CENTER",
            });
            PageNumberPosition::TopCenter
        }
    }
}

#[cfg(test)]
mod tests {
    /// autoNum-전용처럼 보여도 TextArt 등 다른 payload 가 실린
    /// run 은 주입 head 로 오인 드롭하면 안 된다 (내용 무음 삭제 방지).
    #[test]
    fn injected_head_predicate_rejects_run_with_textart() {
        use crate::schema::section::{HxAutoNum, HxCtrl, HxRun, HxTextArt};
        let mut run = HxRun {
            ctrls: vec![HxCtrl {
                auto_num: Some(HxAutoNum {
                    num: 1,
                    num_type: "FOOTNOTE".to_string(),
                    auto_num_format: None,
                }),
                ..Default::default()
            }],
            ..empty_hx_run()
        };
        assert!(super::is_injected_note_head_run(&run), "전제: autoNum-전용은 head");
        run.textarts.push(HxTextArt::default());
        assert!(
            !super::is_injected_note_head_run(&run),
            "TextArt 가 실린 run 을 head 로 오인하면 통째 드롭된다"
        );
    }

    /// Only the leading pair is synthetic; later lookalikes may be authored content.
    // 이것을 실패시키는 것: 쌍 인식 제거, 걷어 내기 전 runs[0]만 제목 판정,
    // 임의 offset 탐색, spacer를 두 칸까지 허용.
    #[test]
    fn injected_head_pair_preserves_heading_and_authored_lookalikes() {
        use crate::schema::section::{HxFootNote, HxParagraph, HxSubList, HxText, HxTitleMark};
        let head = head_run();
        let mut spacer = empty_hx_run();
        spacer.texts = vec![HxText::new(" ")];
        let mut title = empty_hx_run();
        title.title_mark = Some(HxTitleMark { ignore: false });
        title.texts = vec![HxText::new("제목")];
        let make = |runs| HxSubList {
            paragraphs: vec![HxParagraph { runs, ..Default::default() }],
            ..Default::default()
        };
        let leading = make(vec![head.clone(), spacer.clone(), title.clone()]);
        assert_eq!(super::injected_head_range(&leading), Some(2));
        let note = HxFootNote { sub_list: leading, number: None, suffix_char: None, inst_id: None };
        let decoded =
            super::decode_note_paragraphs(&note, 0, &mut super::DecodeCtx::new(0)).unwrap();
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].heading_level, Some(1));
        assert_eq!(decoded[0].text_content(), "제목");
        assert_eq!(decoded[0].runs.len(), 1);
        let mut body = empty_hx_run();
        body.texts = vec![HxText::new("본문")];
        let later = make(vec![title, head.clone(), spacer.clone(), body]);
        assert_eq!(super::injected_head_range(&later), None);
        let later_note =
            HxFootNote { sub_list: later, number: None, suffix_char: None, inst_id: None };
        let read =
            super::decode_note_paragraphs(&later_note, 0, &mut super::DecodeCtx::new(0)).unwrap();
        assert_eq!(read[0].text_content(), "제목 본문");
        let mut fused = head.clone();
        fused.texts = vec![HxText::new("저작 글")];
        assert_eq!(super::injected_head_range(&make(vec![fused, spacer.clone()])), None);
        spacer.texts = vec![HxText::new("  ")];
        assert_eq!(super::injected_head_range(&make(vec![head, spacer])), None);
    }

    /// autoNum(FOOTNOTE)-전용 head run (offset 대칭 테스트 공용).
    fn head_run() -> crate::schema::section::HxRun {
        use crate::schema::section::{HxAutoNum, HxCtrl};
        let mut run = empty_hx_run();
        run.ctrls = vec![HxCtrl {
            auto_num: Some(HxAutoNum {
                num: 1,
                num_type: "FOOTNOTE".to_string(),
                auto_num_format: None,
            }),
            ..Default::default()
        }];
        run
    }

    /// [`injected_head_predicate_rejects_run_with_textart`] 전용 — 전 payload
    /// 빈 HxRun (HxRun 은 Default 미파생: 신규 필드 시 여기서 컴파일 실패).
    fn empty_hx_run() -> crate::schema::section::HxRun {
        crate::schema::section::HxRun {
            origin: 0,
            char_pr_id_ref: 0,
            sec_pr: None,
            texts: Vec::new(),
            tables: Vec::new(),
            pictures: Vec::new(),
            ctrls: Vec::new(),
            rects: Vec::new(),
            lines: Vec::new(),
            ellipses: Vec::new(),
            polygons: Vec::new(),
            curves: Vec::new(),
            connect_lines: Vec::new(),
            equations: Vec::new(),
            switches: Vec::new(),
            title_mark: None,
            dutmals: Vec::new(),
            composes: Vec::new(),
            containers: Vec::new(),
            textarts: Vec::new(),
            child_order: Vec::new(),
        }
    }
    use super::*;
    use hwpforge_foundation::NumberFormatType;

    // ── Text-only sections ───────────────────────────────────────

    #[test]
    fn parse_empty_section() {
        let xml = r#"<sec></sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(result.paragraphs.is_empty());
        assert!(result.page_settings.is_none());
    }

    #[test]
    fn parse_single_text_paragraph() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <t>안녕하세요</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert_eq!(result.paragraphs.len(), 1);

        let para = &result.paragraphs[0];
        assert_eq!(para.para_shape_id.get(), 0);
        assert_eq!(para.runs.len(), 1);
        assert_eq!(para.runs[0].content.as_text(), Some("안녕하세요"));
    }

    #[test]
    fn table_out_in_margin_and_sz_height_are_promoted() {
        // outMargin/inMargin 은 구조 필드로, 재저장 sz height 는
        // decode-only 캐시로 승격된다 (분할 표에선 첫 조각 높이 — 실측).
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <tbl rowCnt="1" colCnt="1" repeatHeader="1" pageBreak="CELL">
                        <sz width="48189" height="2831"/>
                        <outMargin left="283" right="284" top="240" bottom="241"/>
                        <inMargin left="510" right="511" top="141" bottom="142"/>
                        <tr><tc>
                            <subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>셀</t></run></p></subList>
                            <cellAddr colAddr="0" rowAddr="0"/>
                            <cellSpan colSpan="1" rowSpan="1"/>
                            <cellSz width="48189" height="2831"/>
                        </tc></tr>
                    </tbl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let table = result.paragraphs[0].runs[0].content.as_table().expect("table");
        let out = table.out_margin.expect("out_margin promoted");
        assert_eq!(
            (out.left.as_i32(), out.right.as_i32(), out.top.as_i32(), out.bottom.as_i32()),
            (283, 284, 240, 241)
        );
        let inm = table.in_margin.expect("in_margin promoted");
        assert_eq!(
            (inm.left.as_i32(), inm.right.as_i32(), inm.top.as_i32(), inm.bottom.as_i32()),
            (510, 511, 141, 142)
        );
        let cache = table.layout_cache.expect("layout cache attached");
        assert_eq!(cache.saved_sz_height.expect("sz height promoted").as_i32(), 2831);
        assert!(cache.default_flow_pos, "pos 없음 = 기본 flow");
    }

    #[test]
    fn table_sz_height_zero_or_missing_margins_normalize_to_none() {
        // 한컴 저장 정부 서식 실측: native 저작 분할 표는 sz height=0 — absent 취급.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <tbl rowCnt="1" colCnt="1">
                        <sz width="48189" height="0"/>
                        <tr><tc>
                            <subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>셀</t></run></p></subList>
                            <cellSpan colSpan="1" rowSpan="1"/>
                            <cellSz width="48189" height="0"/>
                        </tc></tr>
                    </tbl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let table = result.paragraphs[0].runs[0].content.as_table().expect("table");
        let cache = table.layout_cache.expect("layout cache attached");
        assert!(cache.saved_sz_height.is_none(), "sz height=0 = absent");
        assert!(table.out_margin.is_none());
        assert!(table.in_margin.is_none());
    }

    #[test]
    fn table_non_default_pos_is_flagged() {
        // treatAsChar=1 등 비기본 pos = 렌더러 admission 거부 신호.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <tbl rowCnt="1" colCnt="1">
                        <pos treatAsChar="1" flowWithText="1" vertRelTo="PARA" horzRelTo="COLUMN"
                             vertOffset="0" horzOffset="0" allowOverlap="0"/>
                        <tr><tc>
                            <subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>셀</t></run></p></subList>
                            <cellSpan colSpan="1" rowSpan="1"/>
                            <cellSz width="48189" height="0"/>
                        </tc></tr>
                    </tbl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let table = result.paragraphs[0].runs[0].content.as_table().expect("table");
        assert!(!table.layout_cache.expect("cache").default_flow_pos);
    }

    #[test]
    fn linesegarray_is_promoted_to_layout_cache() {
        // textpos 는 wire 스트림 좌표 — 텍스트 총길이(8유닛)를 넘지
        // 않는 정합 fixture 여야 승격된다 (범위 밖 = fail-closed 거부).
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0"><t>본문 줄나눔 예시</t></run>
                <linesegarray>
                    <lineseg textpos="0" vertpos="0" vertsize="1000" textheight="1000"
                             baseline="850" spacing="600" horzpos="0" horzsize="48188"
                             flags="393216"/>
                    <lineseg textpos="6" vertpos="1600" vertsize="1000" textheight="1000"
                             baseline="850" spacing="600" horzpos="0" horzsize="48188"
                             flags="1441792"/>
                </linesegarray>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let cache = result.paragraphs[0].layout_cache.as_ref().expect("cache promoted");
        assert_eq!(cache.line_count(), 2);
        assert_eq!(cache.lines[0].vertsize, 1000);
        assert_eq!(cache.lines[1].textpos, 6);
        assert_eq!(cache.lines[1].vertpos, 1600);
        assert_eq!(cache.lines[1].flags, 1_441_792);
        assert!(result.warnings.is_empty(), "no drop warning: {:?}", result.warnings);
    }

    /// A paragraph's line boundaries pass at most
    /// `MAX_PARAGRAPH_BOUNDARY_SKIP` tokens in total — 64 bookmarks at one
    /// place, lines after k of them for k in a set summing to exactly the
    /// limit, keep the cache; one more drops it with a warning.
    /// 이것을 실패시키는 것: 상한 검사 삭제(1,025 도 유지), `>` 를 `>=` 로
    /// (1,024 도 drop).
    #[test]
    fn boundary_skip_cap_keeps_the_limit_and_drops_past_it() {
        let decode = |ks: &[u32]| {
            let marks: String =
                (0..64).map(|i| format!(r#"<ctrl><bookmark name="b{i}"/></ctrl>"#)).collect();
            let lines: String = ks
                .iter()
                .map(|k| format!(r#"<lineseg textpos="{}" vertpos="0" vertsize="1000"/>"#, 8 * k))
                .collect();
            let xml = format!(
                r#"<sec><p paraPrIDRef="0"><run charPrIDRef="0">{marks}</run><linesegarray>{lines}</linesegarray></p></sec>"#
            );
            parse_section(&xml, 0, &HashMap::new()).unwrap()
        };
        let limit = hwpforge_core::layout::MAX_PARAGRAPH_BOUNDARY_SKIP;
        let mut at_limit: Vec<u32> = vec![0, 25, 47, 48];
        at_limit.extend(49..=64);
        assert_eq!(at_limit.iter().sum::<u32>() as usize, limit, "premise");
        let kept = decode(&at_limit);
        let cache = kept.paragraphs[0].layout_cache.as_ref().expect("kept at the limit");
        let total: usize =
            cache.lines.iter().filter_map(|l| l.boundary.as_ref()).map(|b| b.skip.len()).sum();
        assert_eq!(total, limit);
        assert!(kept.warnings.is_empty(), "{:?}", kept.warnings);

        let past: Vec<u32> = at_limit.iter().map(|&k| if k == 25 { 26 } else { k }).collect();
        let dropped = decode(&past);
        assert!(dropped.paragraphs[0].layout_cache.is_none());
        assert!(
            format!("{:?}", dropped.warnings).contains("pass 1025 zero-width tokens"),
            "{:?}",
            dropped.warnings
        );
    }

    /// 열린 필드와 책갈피 범위는 본문·경계 모두 1:1 로 보존한다.
    /// 이것을 실패시키는 것: 열린 필드를 접거나 원장 텍스트 길이를 0 으로 세기.
    #[test]
    fn a_field_across_paragraphs_keeps_its_one_to_one_caches() {
        let lines = |starts: &[u32]| -> String {
            starts
                .iter()
                .map(|w| format!(r#"<lineseg textpos="{w}" vertpos="0" vertsize="1000"/>"#))
                .collect()
        };
        let begin_ctrl = |id: u32| {
            format!(
                r#"<ctrl><fieldBegin id="{id}" type="BOOKMARK" name="b{id}" editable="1" dirty="0" zorder="-1" fieldid="{id}" metaTag=""/></ctrl>"#
            )
        };
        let end_ctrl =
            |id: u32| format!(r#"<ctrl><fieldEnd beginIDRef="{id}" fieldid="{id}"/></ctrl>"#);
        let run = |inner: String| format!(r#"<run charPrIDRef="0">{inner}</run>"#);
        let t = |s: &str| format!("<t>{s}</t>");
        let para = |runs: String, starts: &[u32]| {
            format!(
                r#"<p paraPrIDRef="0">{runs}<linesegarray>{}</linesegarray></p>"#,
                lines(starts)
            )
        };
        // (cache Core textpos or None, Core text) per paragraph, and warnings.
        let decode = |paras: Vec<String>| {
            let xml = format!("<sec>{}</sec>", paras.concat());
            let result = parse_section(&xml, 0, &HashMap::new()).unwrap();
            let out: Vec<(Option<Vec<u32>>, String)> = result
                .paragraphs
                .iter()
                .map(|p| {
                    (
                        p.layout_cache
                            .as_ref()
                            .map(|c| c.lines.iter().map(|l| l.textpos).collect()),
                        p.text_content(),
                    )
                })
                .collect();
            (out, result.warnings.len())
        };

        // The begin in its own run: wire begin 0..8, "abcd" 8..12 → the line
        // at 9 is Core 1 ('b'); "efgh" 0..4, end 4..12 → the line at 2 is 'g'.
        let (out, warnings) = decode(vec![
            para(run(begin_ctrl(7)) + &run(t("abcd")), &[0, 9]),
            para(run(t("efgh")) + &run(end_ctrl(7)), &[0, 2]),
        ]);
        assert_eq!(warnings, 0);
        assert_eq!(out[0], (Some(vec![0, 1]), "abcd".to_string()));
        assert_eq!(out[1], (Some(vec![0, 2]), "efgh".to_string()));

        // 같은 run 의 본문도 일반 run 으로 살아서 wire 14 는 Core 6 이다.
        let click_here = |id: u32| {
            format!(
                r#"<ctrl><fieldBegin id="{id}" type="CLICK_HERE" name="본문" editable="1" dirty="1" zorder="-1" fieldid="{id}"/></ctrl>"#
            )
        };
        let (out, warnings) = decode(vec![
            para(run(click_here(7) + &t("abcd")) + &run(t("efgh")), &[0, 14]),
            para(run(t("ij")) + &run(end_ctrl(7)), &[0, 1]),
        ]);
        assert_eq!(warnings, 0);
        assert_eq!(out[0], (Some(vec![0, 6]), "abcdefgh".into()));
        assert_eq!(out[1].0, Some(vec![0, 1]));

        // The same with a line inside the folded body (wire 9).
        let (out, warnings) = decode(vec![
            para(run(begin_ctrl(7) + &t("abcd")), &[0, 9]),
            para(run(t("efgh")) + &run(end_ctrl(7)), &[0, 2]),
        ]);
        assert_eq!(warnings, 0);
        assert_eq!(out[0], (Some(vec![0, 1]), "abcd".into()));
        assert_eq!(out[1].0, Some(vec![0, 2]));

        // Across three: the middle paragraph has no field token and keeps.
        let (out, warnings) = decode(vec![
            para(run(t("가")) + &run(begin_ctrl(7)) + &run(t("나")), &[0, 9]),
            para(run(t("다라")), &[0, 1]),
            para(run(t("마")) + &run(end_ctrl(7)) + &run(t("바")), &[0, 9]),
        ]);
        assert_eq!(warnings, 0);
        assert_eq!(
            out.iter().map(|o| o.0.clone()).collect::<Vec<_>>(),
            [Some(vec![0, 1]), Some(vec![0, 1]), Some(vec![0, 1]),]
        );

        // 중첩 책갈피 안의 줄도 실제 텍스트 좌표를 유지한다.
        let (out, _) = decode(vec![para(
            run(begin_ctrl(1) + &t("가") + &begin_ctrl(2) + &t("나") + &end_ctrl(2) + &t("다")),
            &[0, 17],
        )]);
        assert_eq!(out[0].0, Some(vec![0, 1]));

        // Closed within the paragraph: an empty field, then a line right
        // after the field end (wire 16).
        let (out, warnings) =
            decode(vec![para(run(begin_ctrl(1) + &end_ctrl(1)) + &run(t("가나")), &[0, 16])]);
        assert_eq!((out[0].0.clone(), warnings), (Some(vec![0, 0]), 0));
    }

    /// 복구된 경로는 캐시를 유지하고, 지원하지 않는 종류는 소실을 보고한다.
    /// 이것을 실패시키는 것: MEMO 보존 목록 삭제, FORMULA·BOOKMARK 경계 운반 삭제.
    #[test]
    fn recovered_field_bodies_keep_the_cache() {
        let lines = |starts: &[u32]| -> String {
            starts
                .iter()
                .map(|w| format!(r#"<lineseg textpos="{w}" vertpos="0" vertsize="1000"/>"#))
                .collect()
        };
        let begin = |id: u32, kind: &str| {
            format!(
                r#"<ctrl><fieldBegin id="{id}" type="{kind}" name="f{id}" editable="1" dirty="1" zorder="-1" fieldid="{id}"/></ctrl>"#
            )
        };
        let end = |id: u32| format!(r#"<ctrl><fieldEnd beginIDRef="{id}" fieldid="{id}"/></ctrl>"#);
        let run = |inner: String| format!(r#"<run charPrIDRef="0">{inner}</run>"#);
        let t = |s: &str| format!("<t>{s}</t>");
        let para = |runs: String, starts: &[u32]| {
            format!(
                r#"<p paraPrIDRef="0">{runs}<linesegarray>{}</linesegarray></p>"#,
                lines(starts)
            )
        };
        // Body-paragraph caches, and the "field body" drop warnings' paths.
        let decode = |body: String| {
            let xml = format!("<sec>{body}</sec>");
            let result = parse_section(&xml, 0, &HashMap::new()).unwrap();
            let kept: Vec<bool> =
                result.paragraphs.iter().map(|p| p.layout_cache.is_some()).collect();
            let drops: Vec<String> = result
                .warnings
                .iter()
                .map(|w| format!("{w:?}"))
                .filter(|w| w.contains("LayoutCacheDropped") && w.contains("field body text"))
                .collect();
            (kept, drops)
        };
        let ch = "CLICK_HERE";
        // 시작 두 개가 같은 run 에 있어도 "abcd" 를 보존한다.
        // wire 22 는 두 경계와 "abcdef" 뒤의 "g" 다.
        let nested = || {
            para(run(begin(7, ch) + &t("abcd") + &begin(8, ch)) + &run(t("efgh")), &[0, 22])
                + &para(run(t("ij")) + &run(end(8) + &end(7)), &[0, 1])
        };
        let (kept, drops) = decode(nested());
        assert_eq!((kept, drops.len()), (vec![true, true], 0), "nested");

        // 안쪽만 같은 run 에서 닫히더라도 바깥 본문은 보존한다.
        let (kept, drops) = decode(
            para(
                run(begin(7, ch) + &t("abcd") + &begin(8, ch) + &t("xy") + &end(8))
                    + &run(t("efgh")),
                &[0, 32],
            ) + &para(run(t("ij")) + &run(end(7)), &[0, 1]),
        );
        assert_eq!((kept, drops.len()), (vec![true, true], 0), "inner closed");

        // The same in a table cell and in a text box.
        let cell = format!(
            r#"<p paraPrIDRef="0"><run charPrIDRef="0"><tbl rowCnt="1" colCnt="1"><sz width="10000" height="2000"/><tr><tc><subList>{}</subList><cellAddr colAddr="0" rowAddr="0"/><cellSpan colSpan="1" rowSpan="1"/><cellSz width="10000" height="2000"/></tc></tr></tbl></run></p>"#,
            nested()
        );
        let (_, drops) = decode(cell);
        assert!(drops.is_empty(), "cell: {drops:?}");
        let text_box = format!(
            r#"<p paraPrIDRef="0"><run charPrIDRef="0"><rect id="1"><sz width="1000" height="1000"/><pos treatAsChar="1"/><drawText><subList>{}</subList></drawText></rect></run></p>"#,
            nested()
        );
        let (_, drops) = decode(text_box);
        assert!(drops.is_empty(), "text box: {drops:?}");

        // 새 보존 종류: wire 20 은 끝 경계 뒤 "def" 의 "e" 다.
        for kind in ["BOOKMARK", "FORMULA", "MEMO"] {
            let (kept, drops) =
                decode(para(run(begin(7, kind) + &t("abc") + &end(7)) + &run(t("def")), &[0, 20]));
            assert_eq!((kept, drops.len()), (vec![true], 0), "{kind}");
        }

        // Kept: a begin with no body text in its run, and closed fields
        // whose controls hold their text.
        let (kept, drops) = decode(
            para(run(begin(7, ch)) + &run(t("abcd")), &[0, 9])
                + &para(run(t("ef")) + &run(end(7)), &[0, 1]),
        );
        assert_eq!((kept, drops.len()), (vec![true, true], 0), "open begin without body");
        for kind in [ch, "HYPERLINK", "DATE", "SUMMERY", "PATH", "CROSSREF"] {
            let (kept, drops) =
                decode(para(run(begin(7, kind) + &t("abc") + &end(7)) + &run(t("def")), &[0, 20]));
            assert_eq!((kept, drops.len()), (vec![true], 0), "{kind}");
        }
    }

    /// A cross reference closed in its run keeps its
    /// field body as its display text, and the encoder writes that text —
    /// even where it differs from the target's name — so nothing is lost.
    /// 이것을 실패시키는 것: 본문을 버리기(표시가 대상 이름 `anchor` 로 바뀐다).
    #[test]
    fn a_closed_cross_reference_keeps_its_text() {
        let xml = r#"<sec><p paraPrIDRef="0"><run charPrIDRef="0"><ctrl><fieldBegin id="7" type="CROSSREF" name="" editable="0" dirty="0" zorder="-1" fieldid="7"><parameters cnt="2" name=""><stringParam name="RefPath">?#anchor</stringParam><stringParam name="RefType">TARGET_BOOKMARK</stringParam></parameters></fieldBegin></ctrl><t>그림 3</t><ctrl><fieldEnd beginIDRef="7" fieldid="7"/></ctrl></run></p></sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(result.warnings.is_empty(), "{:?}", result.warnings);
        let control = result.paragraphs[0].runs.iter().find_map(|r| r.content.as_control());
        let Some(hwpforge_core::Control::CrossRef { target, display_text, .. }) = control else {
            panic!("{control:?}");
        };
        assert_eq!((target.as_display().as_str(), display_text.as_str()), ("anchor", "그림 3"));
        let mut doc = hwpforge_core::Document::new();
        doc.add_section(hwpforge_core::Section::with_paragraphs(
            result.paragraphs,
            hwpforge_core::PageSettings::a4(),
        ));
        let styles = crate::style_store_for_preset("default").unwrap();
        let bytes = crate::HwpxEncoder::encode(
            &doc.validate().unwrap(),
            &styles,
            &hwpforge_core::image::ImageStore::new(),
        )
        .unwrap();
        let out = crate::patch::RawPackage::read(&bytes)
            .unwrap()
            .read_text_entry("Contents/section0.xml")
            .unwrap();
        assert!(out.contains("그림 3"), "{out}");
    }

    #[test]
    fn memo_cache_requires_proven_fold_boundaries() {
        let source = super::super::source_map::SourceRecorder::default();
        for boundaries in [vec![(0, 0)], vec![(999, 1000)]] {
            assert!(build_wire_map_over_runs(&[], 0, &source, &boundaries).is_err());
        }
    }

    #[test]
    fn out_of_range_textpos_drops_cache_with_warning() {
        // 텍스트 2유닛인데 textpos=70 — wire 총길이와 모순되는 조작 캐시는
        // 승격하지 않고 경고한다 (fail-closed).
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0"><t>본문</t></run>
                <linesegarray>
                    <lineseg textpos="0" vertpos="0" vertsize="1000"/>
                    <lineseg textpos="70" vertpos="1600" vertsize="1000"/>
                </linesegarray>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(result.paragraphs[0].layout_cache.is_none());
        assert!(
            result.warnings.iter().any(|w| matches!(
                w,
                super::super::DecodeWarning::LayoutCacheDropped { path, reason }
                    if path.to_string() == "section[0].para[0]" && reason.contains("70")
            )),
            "expected LayoutCacheDropped with path, got {:?}",
            result.warnings
        );
    }

    #[test]
    fn mid_paragraph_marker_normalizes_following_lines() {
        // 중간 각주 marker(8유닛) 뒤 줄 시작 — 종전 선두-균일 차감은 이
        // 문단을 무음 오절단했다. wire: 가나다=0..3,
        // ctrl=3..11, 라마바=11..14 → 줄2 시작 raw 12 = Core 4.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0"><t>가나다</t><ctrl><footNote number="1"><subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>각주</t></run></p></subList></footNote></ctrl><t>라마바</t></run>
                <linesegarray>
                    <lineseg textpos="0" vertpos="0" vertsize="1000"/>
                    <lineseg textpos="12" vertpos="1600" vertsize="1000"/>
                </linesegarray>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let cache = result.paragraphs[0].layout_cache.as_ref().expect("promoted");
        assert_eq!(cache.lines[0].textpos, 0);
        assert_eq!(cache.lines[1].textpos, 4, "raw 12 − marker 8 = core 4");
    }

    #[test]
    fn marker_interior_textpos_drops_cache_with_warning() {
        // 줄 시작이 marker 내부(raw 5 ∈ ctrl 3..11)면 좌표를 신뢰할 수
        // 없다 — 캐시 드롭 + 경고.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0"><t>가나다</t><ctrl><autoNum num="1" numType="PAGE"/></ctrl><t>라마바</t></run>
                <linesegarray>
                    <lineseg textpos="0" vertpos="0" vertsize="1000"/>
                    <lineseg textpos="5" vertpos="1600" vertsize="1000"/>
                </linesegarray>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(result.paragraphs[0].layout_cache.is_none());
        assert!(result
            .warnings
            .iter()
            .any(|w| matches!(w, super::super::DecodeWarning::LayoutCacheDropped { .. })));
    }

    #[test]
    fn paragraph_without_linesegarray_has_no_layout_cache() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0"><t>본문</t></run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(result.paragraphs[0].layout_cache.is_none());
    }

    #[test]
    fn textpos_normalization_subtracts_leading_section_controls() {
        // 한컴 실측 불변식: 첫 문단의 secPr(8) + colPr ctrl(8)
        // = 16 스트림 유닛 → 승격된 textpos 는 보이는-텍스트 좌표 (70−16=54).
        // 한컴의 "선행 무텍스트 run" 형태.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL"/>
                    <ctrl><colPr type="NEWSPAPER" layout="LEFT" colCount="1" sameSz="1" sameGap="0"/></ctrl>
                </run>
                <run charPrIDRef="0"><t>본문 텍스트</t></run>
                <linesegarray>
                    <lineseg textpos="16" vertpos="0" vertsize="1000"/>
                    <lineseg textpos="20" vertpos="1600" vertsize="1000"/>
                </linesegarray>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let cache = result.paragraphs[0].layout_cache.as_ref().expect("promoted");
        assert_eq!(cache.lines[0].textpos, 0, "16 − 16");
        assert_eq!(cache.lines[1].textpos, 4, "20 − 16");
    }

    #[test]
    fn textpos_normalization_covers_secpr_in_same_run_as_text() {
        // 같은 run 에 secPr + 텍스트가 함께 있는 형태 — 스트림상 secPr 는
        // 텍스트보다 앞서므로 동일하게 차감돼야 한다.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL"/>
                    <t>본문</t>
                </run>
                <linesegarray>
                    <lineseg textpos="8" vertpos="0" vertsize="1000"/>
                </linesegarray>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let cache = result.paragraphs[0].layout_cache.as_ref().expect("promoted");
        assert_eq!(cache.lines[0].textpos, 0, "8 − 8(secPr)");
    }

    #[test]
    fn textpos_normalization_ignores_inline_ctrls() {
        // 인라인 ctrl(각주 등)은 Core run 으로 남으므로 차감하지 않는다 —
        // 선행 배치 시 소비자(smithy-pdf) 가드가 fail-closed 로 거부.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0"><t>가나</t></run>
                <run charPrIDRef="0"><ctrl><bookmark name="b"/></ctrl></run>
                <linesegarray>
                    <lineseg textpos="0" vertpos="0" vertsize="1000"/>
                </linesegarray>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let cache = result.paragraphs[0].layout_cache.as_ref().expect("promoted");
        assert_eq!(cache.lines[0].textpos, 0, "차감 없음");
    }

    #[test]
    fn parse_multiple_runs_in_paragraph() {
        let xml = r#"<sec>
            <p paraPrIDRef="1">
                <run charPrIDRef="0"><t>Hello </t></run>
                <run charPrIDRef="1"><t>World</t></run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let para = &result.paragraphs[0];
        assert_eq!(para.runs.len(), 2);
        assert_eq!(para.runs[0].char_shape_id.get(), 0);
        assert_eq!(para.runs[0].content.as_text(), Some("Hello "));
        assert_eq!(para.runs[1].char_shape_id.get(), 1);
        assert_eq!(para.runs[1].content.as_text(), Some("World"));
    }

    #[test]
    fn parse_multiple_paragraphs() {
        let xml = r#"<sec>
            <p paraPrIDRef="0"><run charPrIDRef="0"><t>First</t></run></p>
            <p paraPrIDRef="1"><run charPrIDRef="0"><t>Second</t></run></p>
            <p paraPrIDRef="2"><run charPrIDRef="0"><t>Third</t></run></p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert_eq!(result.paragraphs.len(), 3);
        assert_eq!(result.paragraphs[2].para_shape_id.get(), 2);
    }

    #[test]
    fn empty_text_is_normalized_to_empty_run() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0"><t/></run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        // Empty paragraphs are normalized to contain a single empty text run
        assert_eq!(result.paragraphs[0].runs.len(), 1);
        assert_eq!(result.paragraphs[0].runs[0].content.as_text(), Some(""));
    }

    #[test]
    fn empty_paragraph_placeholder_preserves_authored_char_shape() {
        // Visually empty paragraphs still carry a real charPrIDRef on the
        // wire; the normalization placeholder must keep it so that editing
        // surfaces (cell stamping / set-cell) can restore styled text.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="7"><t/></run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert_eq!(result.paragraphs[0].runs.len(), 1);
        assert_eq!(result.paragraphs[0].runs[0].content.as_text(), Some(""));
        assert_eq!(result.paragraphs[0].runs[0].char_shape_id.get(), 7);
    }

    #[test]
    fn empty_paragraph_first_authored_char_shape_wins() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="3"><t/></run>
                <run charPrIDRef="5"><t/></run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert_eq!(result.paragraphs[0].runs.len(), 1);
        assert_eq!(result.paragraphs[0].runs[0].char_shape_id.get(), 3);
    }

    #[test]
    fn paragraph_without_wire_runs_defaults_char_shape_zero() {
        // No <run> at all on the wire — nothing authored, index 0 is honest.
        let xml = r#"<sec>
            <p paraPrIDRef="0"></p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert_eq!(result.paragraphs[0].runs.len(), 1);
        assert_eq!(result.paragraphs[0].runs[0].content.as_text(), Some(""));
        assert_eq!(result.paragraphs[0].runs[0].char_shape_id.get(), 0);
    }

    #[test]
    fn empty_table_cell_preserves_authored_char_shape() {
        // The class-B stamping target: a visually empty form cell whose wire
        // run carries the form's character style.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <tbl rowCnt="1" colCnt="1">
                        <tr>
                            <tc name="A1">
                                <subList><p paraPrIDRef="0"><run charPrIDRef="9"><t/></run></p></subList>
                            </tc>
                        </tr>
                    </tbl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        match &result.paragraphs[0].runs[0].content {
            RunContent::Table(table) => {
                let cell = &table.rows[0].cells[0];
                assert_eq!(cell.paragraphs[0].runs[0].content.as_text(), Some(""));
                assert_eq!(cell.paragraphs[0].runs[0].char_shape_id.get(), 9);
            }
            _ => panic!("expected Table"),
        }
    }

    // ── Page settings ────────────────────────────────────────────

    #[test]
    fn extract_page_settings_from_first_paragraph() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <pagePr landscape="WIDELY" width="59528" height="84188">
                            <margin header="4252" footer="4252" gutter="0"
                                    left="8504" right="8504" top="5668" bottom="4252"/>
                        </pagePr>
                    </secPr>
                    <t>Content</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let ps = result.page_settings.unwrap();
        assert_eq!(ps.width.as_i32(), 59528);
        assert_eq!(ps.height.as_i32(), 84188);
        assert_eq!(ps.margin_left.as_i32(), 8504);
        assert_eq!(ps.margin_right.as_i32(), 8504);
        assert_eq!(ps.margin_top.as_i32(), 5668);
        assert_eq!(ps.margin_bottom.as_i32(), 4252);
        assert_eq!(ps.header_margin.as_i32(), 4252);
        assert_eq!(ps.footer_margin.as_i32(), 4252);
    }

    #[test]
    fn no_sec_pr_gives_none_page_settings() {
        let xml = r#"<sec><p paraPrIDRef="0"><run charPrIDRef="0"><t>Hi</t></run></p></sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(result.page_settings.is_none());
    }

    // ── Table sections ───────────────────────────────────────────

    #[test]
    fn parse_simple_table() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <tbl rowCnt="2" colCnt="2">
                        <tr>
                            <tc name="A1">
                                <cellSpan rowSpan="1" colSpan="1"/>
                                <cellSz width="5000" height="1000"/>
                                <subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>Cell1</t></run></p></subList>
                            </tc>
                            <tc name="B1">
                                <cellSpan rowSpan="1" colSpan="1"/>
                                <cellSz width="5000" height="1000"/>
                                <subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>Cell2</t></run></p></subList>
                            </tc>
                        </tr>
                        <tr>
                            <tc name="A2">
                                <subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>Cell3</t></run></p></subList>
                            </tc>
                            <tc name="B2">
                                <subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>Cell4</t></run></p></subList>
                            </tc>
                        </tr>
                    </tbl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let run = &result.paragraphs[0].runs[0];

        match &run.content {
            RunContent::Table(table) => {
                assert_eq!(table.rows.len(), 2);
                assert_eq!(table.rows[0].cells.len(), 2);

                let cell0 = &table.rows[0].cells[0];
                assert_eq!(cell0.col_span, 1);
                assert_eq!(cell0.row_span, 1);
                assert_eq!(cell0.width.as_i32(), 5000);
                assert_eq!(cell0.paragraphs[0].runs[0].content.as_text(), Some("Cell1"),);

                let cell3 = &table.rows[1].cells[0];
                assert_eq!(cell3.paragraphs[0].runs[0].content.as_text(), Some("Cell3"),);
            }
            _ => panic!("expected Table content"),
        }
    }

    #[test]
    fn cell_spans_cannot_wrap_to_one() {
        // 이것을 실패시키는 것: u32 span 65537을 u16 1로 잘라 수용.
        for (col, row) in [(65537, 1), (1, 65537)] {
            let xml = format!(
                r#"<sec><p paraPrIDRef="0"><run charPrIDRef="0"><tbl rowCnt="1" colCnt="1"><tr><tc><cellSpan colSpan="{col}" rowSpan="{row}"/></tc></tr></tbl></run></p></sec>"#
            );
            let err = parse_section(&xml, 0, &HashMap::new()).unwrap_err().to_string();
            assert!(err.contains("span 65537"), "{err}");
        }
    }

    #[test]
    fn table_cell_without_sublist_gets_empty_paragraph() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <tbl rowCnt="1" colCnt="1">
                        <tr>
                            <tc name="A1"/>
                        </tr>
                    </tbl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        match &result.paragraphs[0].runs[0].content {
            RunContent::Table(table) => {
                let cell = &table.rows[0].cells[0];
                assert_eq!(cell.paragraphs.len(), 1); // default empty paragraph
            }
            _ => panic!("expected Table"),
        }
    }

    // ── Image sections ───────────────────────────────────────────

    #[test]
    fn parse_picture_with_image() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <pic id="pic1">
                        <img binaryItemIDRef="logo.png" bright="0" contrast="0"/>
                        <curSz width="10000" height="5000"/>
                    </pic>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        match &result.paragraphs[0].runs[0].content {
            RunContent::Image(img) => {
                assert_eq!(img.path, "BinData/logo.png");
                assert_eq!(img.width.as_i32(), 10000);
                assert_eq!(img.height.as_i32(), 5000);
                assert_eq!(img.format, ImageFormat::Png);
            }
            _ => panic!("expected Image"),
        }
    }

    #[test]
    fn parse_picture_with_object_placement() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <pic id="pic1" textWrap="SQUARE" textFlow="RIGHT_ONLY">
                        <img binaryItemIDRef="logo.png" bright="0" contrast="0"/>
                        <curSz width="10000" height="5000"/>
                        <pos treatAsChar="0" affectLSpacing="0" flowWithText="1" allowOverlap="1"
                             holdAnchorAndSO="0" vertRelTo="PAPER" horzRelTo="PAGE"
                             vertAlign="TOP" horzAlign="LEFT" vertOffset="1200" horzOffset="3400"/>
                    </pic>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        match &result.paragraphs[0].runs[0].content {
            RunContent::Image(img) => {
                let placement = img.placement.as_ref().expect("placement should be decoded");
                assert_eq!(placement.text_wrap, ObjectTextWrap::Square);
                assert_eq!(placement.text_flow, ObjectTextFlow::RightOnly);
                assert!(!placement.treat_as_char);
                assert!(placement.flow_with_text);
                assert!(placement.allow_overlap);
                assert_eq!(placement.vert_rel_to, ObjectRelativeTo::Paper);
                assert_eq!(placement.horz_rel_to, ObjectRelativeTo::Page);
                assert_eq!(placement.vert_offset.as_i32(), 1200);
                assert_eq!(placement.horz_offset.as_i32(), 3400);
            }
            _ => panic!("expected Image"),
        }
    }

    /// A Hancom-saved picture with an object hyperlink (element as saved in
    /// a government press release: `href` plus the `parameterset` copy of
    /// the same link) decodes to the URL without Hancom's `;1;0;0;` suffix.
    /// 이것을 실패시키는 것: `image.hyperlink = …` 줄 삭제 / 접미사를 떼지 않는 변이.
    #[test]
    fn picture_hyperlink_is_decoded_from_hancom_href() {
        let xml = r#"<hs:sec xmlns:hs="http://www.hancom.co.kr/hwpml/2011/section" xmlns:hp="http://www.hancom.co.kr/hwpml/2011/paragraph" xmlns:hc="http://www.hancom.co.kr/hwpml/2011/core"><hp:p paraPrIDRef="0"><hp:run charPrIDRef="0"><hp:pic id="1866836098" zOrder="2" numberingType="PICTURE" textWrap="SQUARE" textFlow="BOTH_SIDES" lock="0" dropcapstyle="None" href="http://www.korea.kr;1;0;0;" groupLevel="0" instid="793094275" reverse="0"><hp:offset x="4294966986" y="0"/><hp:orgSz width="9480" height="3300"/><hp:curSz width="6860" height="2388"/><hp:flip horizontal="0" vertical="0"/><hp:rotationInfo angle="0"/><hp:renderingInfo><hc:transMatrix e1="1" e2="0" e3="-310" e4="0" e5="1" e6="0"/><hc:scaMatrix e1="0.723629" e2="0" e3="310" e4="0" e5="0.723636" e6="0"/><hc:rotMatrix e1="1" e2="0" e3="0" e4="0" e5="1" e6="0"/></hp:renderingInfo><hp:imgRect><hc:pt0 x="0" y="0"/><hc:pt1 x="9480" y="0"/><hc:pt2 x="9480" y="3300"/><hc:pt3 x="0" y="3300"/></hp:imgRect><hp:imgClip left="0" right="0" top="7080" bottom="2460"/><hp:inMargin left="0" right="0" top="0" bottom="0"/><hc:img binaryItemIDRef="image2" bright="0" contrast="0" effect="REAL_PIC" alpha="0"/><hp:effects/><hp:parameterset cnt="1" name="539"><hp:listParam cnt="1" name="623"><hp:stringParam name="613">http\://www.korea.kr;1;0;0;</hp:stringParam></hp:listParam></hp:parameterset><hp:sz width="6860" widthRelTo="ABSOLUTE" height="2388" heightRelTo="ABSOLUTE" protect="0"/><hp:pos treatAsChar="1" affectLSpacing="0" flowWithText="1" allowOverlap="0" holdAnchorAndSO="0" vertRelTo="PARA" horzRelTo="COLUMN" vertAlign="TOP" horzAlign="LEFT" vertOffset="4294964867" horzOffset="17644"/><hp:outMargin left="0" right="0" top="0" bottom="0"/><hp:shapeComment>그림입니다.</hp:shapeComment></hp:pic></hp:run></hp:p></hs:sec>"#;
        // The logo is 94 x 33 pixels: its `imgClip` (no `imgDim`) is the
        // whole image.
        let pixels = HashMap::from([("image2".to_string(), (94, 33))]);
        let result =
            parse_section_with_images(xml, 0, "Contents/section0.xml", &HashMap::new(), &pixels)
                .unwrap();
        let RunContent::Image(img) = &result.paragraphs[0].runs[0].content else {
            panic!("expected Image: {:?}", result.paragraphs[0].runs)
        };
        assert_eq!(img.hyperlink.as_deref(), Some("http://www.korea.kr"));
        assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    }

    /// A header/footer outside the places it is carried from — here in a
    /// footnote and in an ellipse's text — is reported lost with its path
    /// (and not lifted), so editors refuse the input instead of dropping it.
    ///
    /// 이것을 실패시키는 것: `convert_ctrl_child` 의 손실 보고를 지우기 /
    /// 들어 올린 위치까지 보고하기(본문·칸·글상자 머리말에 손실).
    #[test]
    fn header_outside_the_lifted_places_is_reported_lost() {
        let lost = |xml: &str| -> Vec<(String, String)> {
            let result = parse_section(xml, 0, &HashMap::new()).unwrap();
            assert!(result.headers.is_empty() && result.footers.is_empty(), "{xml}");
            result
                .warnings
                .iter()
                .filter_map(|w| match w {
                    crate::DecodeWarning::ContentLost { kind, path, .. } => {
                        Some((kind.clone(), path.to_string()))
                    }
                    _ => None,
                })
                .collect()
        };
        let in_note = format!(
            r#"<sec><p paraPrIDRef="0"><run charPrIDRef="0"><ctrl><footNote number="1"><subList><p paraPrIDRef="0"><run charPrIDRef="0">{}<t>note</t></run></p></subList></footNote></ctrl></run></p></sec>"#,
            hf_ctrl("footer", "BOTH", "lost"),
        );
        let found = lost(&in_note);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "footer");
        assert!(found[0].1.contains("footnote"), "{found:?}");
        let in_ellipse = format!(
            r#"<sec><p paraPrIDRef="0"><run charPrIDRef="0"><ellipse id="1"><sz width="1000" height="1000"/><pos treatAsChar="1"/><drawText><subList><p paraPrIDRef="0"><run charPrIDRef="0">{}<t>e</t></run></p></subList></drawText></ellipse></run></p></sec>"#,
            hf_ctrl("header", "BOTH", "lost"),
        );
        assert_eq!(
            lost(&in_ellipse).iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            ["header"]
        );

        // The lifted places report nothing.
        let lifted = format!(
            r#"<sec><p paraPrIDRef="0"><run charPrIDRef="0">{}{}</run></p></sec>"#,
            hf_ctrl("header", "BOTH", "top"),
            cell_with(&hf_ctrl("footer", "BOTH", "cell")),
        );
        let result = parse_section(&lifted, 0, &HashMap::new()).unwrap();
        assert_eq!((result.headers.len(), result.footers.len()), (1, 1));
        assert!(
            !result.warnings.iter().any(|w| matches!(w, crate::DecodeWarning::ContentLost { .. })),
            "{:?}",
            result.warnings
        );
    }

    fn hf_ctrl(tag: &str, page: &str, text: &str) -> String {
        format!(
            r#"<ctrl><{tag} id="" applyPageType="{page}"><subList vertAlign="TOP"><p paraPrIDRef="0"><run charPrIDRef="0"><t>{text}</t></run></p></subList></{tag}></ctrl>"#
        )
    }

    fn cell_with(inner: &str) -> String {
        format!(
            r#"<tbl rowCnt="1" colCnt="1"><tr><tc><subList><p paraPrIDRef="0"><run charPrIDRef="0">{inner}<t>cell</t></run></p></subList></tc></tr></tbl>"#
        )
    }

    fn hf_summary(list: &[HeaderFooter]) -> Vec<(String, Option<usize>)> {
        list.iter()
            .map(|h| {
                (h.paragraphs.iter().map(Paragraph::text_content).collect(), h.anchor_paragraph)
            })
            .collect()
    }

    /// 칸 안 header → 최상위 header → (다음 문단) 칸 안 footer 가 교차해도
    /// Core 순서 = wire 순서, 앵커 = 최상위 문단.
    /// 이것을 실패시키는 것: 칸 안 것을 최상위 것 뒤에 붙이기(첫 두 순서가
    /// 바뀜) / 표 갈래 삭제(칸 안 둘 소실) / 앵커를 0 으로 고정.
    #[test]
    fn nested_footer_in_table_cell_is_lifted_with_its_anchor() {
        let xml = format!(
            r#"<sec><p paraPrIDRef="0"><run charPrIDRef="0">{}</run><run charPrIDRef="0">{}<t>top</t></run></p><p paraPrIDRef="0"><run charPrIDRef="0">{}</run></p></sec>"#,
            cell_with(&hf_ctrl("header", "EVEN", "in-cell")),
            hf_ctrl("header", "EVEN", "top-level"),
            cell_with(&hf_ctrl("footer", "BOTH", "foot")),
        );
        let result = parse_section(&xml, 0, &HashMap::new()).unwrap();
        assert_eq!(
            hf_summary(&result.headers),
            [("in-cell".to_string(), None), ("top-level".to_string(), None)]
        );
        assert_eq!(hf_summary(&result.footers), [("foot".to_string(), Some(1))]);
    }

    /// 글상자(`<rect>` + `<drawText>`) 안 머리말도 올린다.
    /// 이것을 실패시키는 것: rect 갈래 삭제.
    #[test]
    fn nested_header_in_text_box_is_lifted() {
        let xml = format!(
            r#"<sec><p paraPrIDRef="0"><run charPrIDRef="0"><t>a</t></run></p><p paraPrIDRef="0"><run charPrIDRef="0"><rect id="1"><sz width="1000" height="1000"/><pos treatAsChar="1"/><drawText><subList><p paraPrIDRef="0"><run charPrIDRef="0">{}<t>box</t></run></p></subList></drawText></rect></run></p></sec>"#,
            hf_ctrl("header", "BOTH", "boxed"),
        );
        let result = parse_section(&xml, 0, &HashMap::new()).unwrap();
        assert_eq!(hf_summary(&result.headers), [("boxed".to_string(), Some(1))]);
    }

    /// An `href` in any other form is reported, not guessed at; an empty
    /// one is no link.
    /// 이것을 실패시키는 것: 형식 밖 값을 그대로 싣는 변이(경고가 사라진다) /
    /// 빈 값 조기 반환 삭제(빈 href 가 경고를 낸다).
    #[test]
    fn unrecognised_picture_hyperlink_is_reported() {
        for (href, lost) in [("http://a.kr;0;0;0;", true), (";1;0;0;", true), ("", false)] {
            let xml = format!(
                r#"<sec><p paraPrIDRef="0"><run charPrIDRef="0"><pic id="1" href="{href}"><img binaryItemIDRef="logo.png"/><curSz width="100" height="100"/></pic></run></p></sec>"#
            );
            let result = parse_section(&xml, 0, &HashMap::new()).unwrap();
            let RunContent::Image(img) = &result.paragraphs[0].runs[0].content else { panic!() };
            assert_eq!(img.hyperlink, None, "{href}");
            let kinds: Vec<_> = result
                .warnings
                .iter()
                .filter_map(|w| match w {
                    crate::DecodeWarning::ContentLost { kind, .. } => Some(kind.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(kinds == ["picture_hyperlink"], lost, "{href}: {kinds:?}");
        }
    }

    #[test]
    fn picture_without_img_child_is_normalized() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <pic id="pic1"/>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        // Empty paragraphs are normalized to contain a single empty text run
        assert_eq!(result.paragraphs[0].runs.len(), 1);
        assert_eq!(result.paragraphs[0].runs[0].content.as_text(), Some(""));
    }

    // ── Image format guessing ────────────────────────────────────

    #[test]
    fn guess_formats() {
        assert_eq!(guess_image_format("logo.png"), ImageFormat::Png);
        assert_eq!(guess_image_format("photo.jpg"), ImageFormat::Jpeg);
        assert_eq!(guess_image_format("photo.JPEG"), ImageFormat::Jpeg);
        assert_eq!(guess_image_format("anim.gif"), ImageFormat::Gif);
        assert_eq!(guess_image_format("icon.bmp"), ImageFormat::Bmp);
        assert_eq!(guess_image_format("clip.wmf"), ImageFormat::Wmf);
        assert_eq!(guess_image_format("draw.emf"), ImageFormat::Emf);
        assert!(matches!(guess_image_format("unknown"), ImageFormat::Unknown(_)));
    }

    // ── Error cases ──────────────────────────────────────────────

    #[test]
    fn parse_invalid_xml() {
        let err = parse_section("<not-closed", 0, &HashMap::new()).unwrap_err();
        assert!(matches!(err, HwpxError::XmlParse { .. }));
    }

    // ── Nesting depth limit ─────────────────────────────────────

    #[test]
    fn nested_tables_within_limit_succeeds() {
        // 1 level of nesting: table → cell → paragraph (depth 1)
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <tbl rowCnt="1" colCnt="1">
                        <tr><tc name="A1">
                            <subList><p paraPrIDRef="0"><run charPrIDRef="0">
                                <tbl rowCnt="1" colCnt="1">
                                    <tr><tc name="A1">
                                        <subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>Deep</t></run></p></subList>
                                    </tc></tr>
                                </tbl>
                            </run></p></subList>
                        </tc></tr>
                    </tbl>
                </run>
            </p>
        </sec>"#;
        assert!(parse_section(xml, 0, &HashMap::new()).is_ok());
    }

    #[test]
    fn nesting_depth_exceeded_returns_error() {
        use crate::schema::section::HxTable;
        // Directly call convert_table at max depth to trigger the limit
        let hx = HxTable { row_cnt: 0, col_cnt: 0, rows: vec![], ..Default::default() };
        let err = convert_table(&hx, MAX_NESTING_DEPTH, &mut DecodeCtx::new(0)).unwrap_err();
        match &err {
            HwpxError::InvalidStructure { detail } => {
                assert!(detail.contains("nesting depth"));
            }
            _ => panic!("expected InvalidStructure, got: {err:?}"),
        }
    }

    #[test]
    fn table_row_count_mismatch_returns_error() {
        use crate::schema::section::{HxTable, HxTableRow};
        // Create table with rowCnt=2 but only 1 actual row
        let hx = HxTable {
            row_cnt: 2,
            col_cnt: 1,
            rows: vec![HxTableRow { cells: vec![] }],
            ..Default::default()
        };
        let err = convert_table(&hx, 0, &mut DecodeCtx::new(0)).unwrap_err();
        match &err {
            HwpxError::InvalidStructure { detail } => {
                assert!(detail.contains("rowCnt=2"));
                assert!(detail.contains("contains 1"));
            }
            _ => panic!("expected InvalidStructure, got: {err:?}"),
        }
    }

    #[test]
    fn table_page_break_and_repeat_header_decode() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <tbl rowCnt="1" colCnt="1" pageBreak="TABLE" repeatHeader="0">
                        <tr><tc name="A1">
                            <subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>x</t></run></p></subList>
                        </tc></tr>
                    </tbl>
                </run>
            </p>
        </sec>"#;

        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let table = result.paragraphs[0].runs[0].content.as_table().unwrap();
        assert_eq!(table.page_break, TablePageBreak::Table);
        assert!(!table.repeat_header);
    }

    #[test]
    fn table_decode_defaults_missing_page_break_and_repeat_header() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <tbl rowCnt="1" colCnt="1">
                        <tr><tc name="A1">
                            <subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>x</t></run></p></subList>
                        </tc></tr>
                    </tbl>
                </run>
            </p>
        </sec>"#;

        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let table = result.paragraphs[0].runs[0].content.as_table().unwrap();
        assert_eq!(table.page_break, TablePageBreak::Cell);
        assert!(table.repeat_header);
    }

    #[test]
    fn table_decode_preserves_row_header_markers() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <tbl rowCnt="2" colCnt="1" repeatHeader="1">
                        <tr>
                            <tc name="A1" header="1">
                                <subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>x</t></run></p></subList>
                            </tc>
                        </tr>
                        <tr>
                            <tc name="A2">
                                <subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>y</t></run></p></subList>
                            </tc>
                        </tr>
                    </tbl>
                </run>
            </p>
        </sec>"#;

        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let table = result.paragraphs[0].runs[0].content.as_table().unwrap();
        assert!(table.rows[0].is_header);
        assert!(!table.rows[1].is_header);
    }

    #[test]
    fn table_decode_preserves_non_leading_header_cells() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <tbl rowCnt="2" colCnt="1">
                        <tr>
                            <tc name="A1">
                                <subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>x</t></run></p></subList>
                            </tc>
                        </tr>
                        <tr>
                            <tc name="A2" header="1">
                                <subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>y</t></run></p></subList>
                            </tc>
                        </tr>
                    </tbl>
                </run>
            </p>
        </sec>"#;

        // 이것을 실패시키는 것: 비선두 칸 거부 복원 / 칸 값 누락 / 행 파생 생략.
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let table = result.paragraphs[0].runs[0].content.as_table().unwrap();
        assert!(!table.rows[0].is_header);
        assert!(!table.rows[1].is_header);
        assert_eq!(table.rows[0].cells[0].header, Some(false));
        assert_eq!(table.rows[1].cells[0].header, Some(true));
    }

    #[test]
    fn table_decode_rejects_unknown_page_break_value() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <tbl rowCnt="1" colCnt="1" pageBreak="MYSTERY">
                        <tr><tc name="A1">
                            <subList><p paraPrIDRef="0"><run charPrIDRef="0"><t>x</t></run></p></subList>
                        </tc></tr>
                    </tbl>
                </run>
            </p>
        </sec>"#;

        let err = parse_section(xml, 0, &HashMap::new()).expect_err("unknown pageBreak must fail");
        match err {
            HwpxError::InvalidStructure { detail } => {
                assert!(detail.contains("unsupported table pageBreak value: MYSTERY"));
            }
            other => panic!("expected InvalidStructure, got {other:?}"),
        }
    }

    #[test]
    fn table_decode_preserves_presentation_fields() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <tbl rowCnt="1" colCnt="2" cellSpacing="120" borderFillIDRef="9">
                        <tr>
                            <tc name="A1" borderFillIDRef="4" hasMargin="1">
                                <subList vertAlign="TOP">
                                    <p paraPrIDRef="0"><run charPrIDRef="0"><t>a</t></run></p>
                                </subList>
                                <cellAddr colAddr="0" rowAddr="0"/>
                                <cellSpan colSpan="1" rowSpan="1"/>
                                <cellSz width="10000" height="282"/>
                                <cellMargin left="4251" right="5669" top="2834" bottom="1417"/>
                            </tc>
                            <tc name="B1" borderFillIDRef="7">
                                <subList vertAlign="BOTTOM">
                                    <p paraPrIDRef="0"><run charPrIDRef="0"><t>b</t></run></p>
                                </subList>
                                <cellAddr colAddr="1" rowAddr="0"/>
                                <cellSpan colSpan="1" rowSpan="1"/>
                                <cellSz width="10000" height="1281"/>
                                <cellMargin left="510" right="510" top="141" bottom="141"/>
                            </tc>
                        </tr>
                    </tbl>
                </run>
            </p>
        </sec>"#;

        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let table = result.paragraphs[0].runs[0].content.as_table().unwrap();

        assert_eq!(table.cell_spacing, Some(HwpUnit::new(120).unwrap()));
        assert_eq!(table.border_fill_id, Some(9));
        assert_eq!(table.rows[0].height, Some(HwpUnit::new(1281).unwrap()));

        let first = &table.rows[0].cells[0];
        assert_eq!(first.height, Some(HwpUnit::new(282).unwrap()));
        assert_eq!(first.border_fill_id, Some(4));
        assert_eq!(first.vertical_align, Some(TableVerticalAlign::Top));
        assert_eq!(
            first.margin,
            Some(TableMargin {
                left: HwpUnit::new(4251).unwrap(),
                right: HwpUnit::new(5669).unwrap(),
                top: HwpUnit::new(2834).unwrap(),
                bottom: HwpUnit::new(1417).unwrap(),
            }),
        );

        let second = &table.rows[0].cells[1];
        assert_eq!(second.height, Some(HwpUnit::new(1281).unwrap()));
        assert_eq!(second.border_fill_id, Some(7));
        assert_eq!(second.vertical_align, Some(TableVerticalAlign::Bottom));
    }

    // ── Korean text preservation ─────────────────────────────────

    #[test]
    fn korean_utf8_preservation() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0"><t>우리는 수학을 공부한다.</t></run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert_eq!(result.paragraphs[0].runs[0].content.as_text(), Some("우리는 수학을 공부한다."),);
    }

    // ── Header / Footer / PageNum ctrl parsing ──────────────────

    #[test]
    fn parse_header_ctrl() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <header id="0" applyPageType="BOTH">
                            <subList id="0" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP"
                                     linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0">
                                <p paraPrIDRef="0">
                                    <run charPrIDRef="0"><t>Header Text</t></run>
                                </p>
                            </subList>
                        </header>
                    </ctrl>
                    <t>Body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let [header] = result.headers.as_slice() else {
            panic!("expected exactly one header, got {}", result.headers.len());
        };
        assert_eq!(header.apply_page_type, ApplyPageType::Both);
        assert_eq!(header.paragraphs.len(), 1);
        assert_eq!(header.paragraphs[0].runs[0].content.as_text(), Some("Header Text"));
    }

    #[test]
    fn parse_footer_ctrl() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <footer id="0" applyPageType="EVEN">
                            <subList id="0" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP"
                                     linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0">
                                <p paraPrIDRef="0">
                                    <run charPrIDRef="0"><t>Footer Text</t></run>
                                </p>
                            </subList>
                        </footer>
                    </ctrl>
                    <t>Body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let [footer] = result.footers.as_slice() else {
            panic!("expected exactly one footer, got {}", result.footers.len());
        };
        assert_eq!(footer.apply_page_type, ApplyPageType::Even);
        assert_eq!(footer.paragraphs.len(), 1);
        assert_eq!(footer.paragraphs[0].runs[0].content.as_text(), Some("Footer Text"));
    }

    #[test]
    fn parse_page_number_ctrl() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <pageNum pos="BOTTOM_CENTER" formatType="DIGIT" sideChar="- "/>
                    </ctrl>
                    <t>Body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let pn = result.page_number.expect("should have page number");
        assert_eq!(pn.position, PageNumberPosition::BottomCenter);
        assert_eq!(pn.number_format, NumberFormatType::Digit);
        assert_eq!(pn.decoration, "- ");
    }

    #[test]
    fn parse_header_and_footer_and_pagenum_in_same_section() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <header id="0" applyPageType="BOTH">
                            <subList id="0" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP"
                                     linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0">
                                <p paraPrIDRef="0">
                                    <run charPrIDRef="0"><t>My Header</t></run>
                                </p>
                            </subList>
                        </header>
                    </ctrl>
                    <ctrl>
                        <footer id="0" applyPageType="ODD">
                            <subList id="0" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP"
                                     linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0">
                                <p paraPrIDRef="0">
                                    <run charPrIDRef="0"><t>My Footer</t></run>
                                </p>
                            </subList>
                        </footer>
                    </ctrl>
                    <ctrl>
                        <pageNum pos="TOP_LEFT" formatType="ROMAN_CAPITAL" sideChar=""/>
                    </ctrl>
                    <t>Body text</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();

        let [header] = result.headers.as_slice() else {
            panic!("expected exactly one header, got {}", result.headers.len());
        };
        assert_eq!(header.apply_page_type, ApplyPageType::Both);
        assert_eq!(header.paragraphs[0].runs[0].content.as_text(), Some("My Header"));

        let [footer] = result.footers.as_slice() else {
            panic!("expected exactly one footer, got {}", result.footers.len());
        };
        assert_eq!(footer.apply_page_type, ApplyPageType::Odd);
        assert_eq!(footer.paragraphs[0].runs[0].content.as_text(), Some("My Footer"));

        let pn = result.page_number.expect("should have page number");
        assert_eq!(pn.position, PageNumberPosition::TopLeft);
        assert_eq!(pn.number_format, NumberFormatType::RomanCapital);
        assert!(pn.decoration.is_empty());
    }

    #[test]
    fn section_without_ctrls_has_no_header_footer_pagenum() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0"><t>Plain text</t></run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(result.headers.is_empty());
        assert!(result.footers.is_empty());
        assert!(result.page_number.is_none());
    }

    // ── Footnote / Endnote / TextBox decoder tests ────────────

    #[test]
    fn parse_footnote_ctrl() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="2">
                    <ctrl>
                        <footNote instId="42">
                            <subList id="0" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP"
                                     linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0">
                                <p paraPrIDRef="0">
                                    <run charPrIDRef="0"><t>Footnote body</t></run>
                                </p>
                            </subList>
                        </footNote>
                    </ctrl>
                    <t>Main text</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let para = &result.paragraphs[0];

        // Should have text run + footnote run
        assert!(para.runs.len() >= 2, "expected at least 2 runs, got {}", para.runs.len());

        // Find the footnote run
        let footnote_run =
            para.runs.iter().find(|r| r.content.is_control()).expect("no control run");
        match &footnote_run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                hwpforge_core::Control::Footnote { inst_id, paragraphs } => {
                    assert_eq!(*inst_id, Some(hwpforge_core::ObjectId::new(42)));
                    assert_eq!(paragraphs.len(), 1);
                    assert_eq!(paragraphs[0].runs[0].content.as_text(), Some("Footnote body"));
                }
                other => panic!("expected Footnote, got {other:?}"),
            },
            other => panic!("expected Control, got {other:?}"),
        }
        assert_eq!(footnote_run.char_shape_id.get(), 2);
    }

    #[test]
    fn parse_endnote_ctrl() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <endNote>
                            <subList id="0" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP"
                                     linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0">
                                <p paraPrIDRef="0">
                                    <run charPrIDRef="0"><t>Endnote body</t></run>
                                </p>
                            </subList>
                        </endNote>
                    </ctrl>
                    <t>Main text</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let para = &result.paragraphs[0];

        let endnote_run =
            para.runs.iter().find(|r| r.content.is_control()).expect("no control run");
        match &endnote_run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                hwpforge_core::Control::Endnote { inst_id, paragraphs } => {
                    assert_eq!(*inst_id, None);
                    assert_eq!(paragraphs.len(), 1);
                    assert_eq!(paragraphs[0].runs[0].content.as_text(), Some("Endnote body"));
                }
                other => panic!("expected Endnote, got {other:?}"),
            },
            other => panic!("expected Control, got {other:?}"),
        }
    }

    #[test]
    fn parse_textbox_rect() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="3">
                    <rect id="" zOrder="0" numberingType="NONE" textWrap="TOP_AND_BOTTOM"
                          textFlow="BOTH_SIDES" lock="0" dropcapstyle="None"
                          href="" groupLevel="0" instid="12345" ratio="0">
                        <sz width="14000" height="8000" widthRelTo="ABSOLUTE" heightRelTo="ABSOLUTE" protect="0"/>
                        <pos treatAsChar="1" affectLSpacing="0" flowWithText="0" allowOverlap="0"
                             holdAnchorAndSO="0" vertRelTo="PARA" horzRelTo="PARA"
                             vertAlign="TOP" horzAlign="LEFT" vertOffset="0" horzOffset="0"/>
                        <drawText lastWidth="13434" name="" editable="0">
                            <subList id="0" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP"
                                     linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0">
                                <p paraPrIDRef="0">
                                    <run charPrIDRef="0"><t>Box content</t></run>
                                </p>
                            </subList>
                        </drawText>
                    </rect>
                    <t>Main text</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let para = &result.paragraphs[0];

        let tb_run = para.runs.iter().find(|r| r.content.is_control()).expect("no control run");
        assert_eq!(tb_run.char_shape_id.get(), 3);
        match &tb_run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                hwpforge_core::Control::TextBox {
                    paragraphs, width, height, placement, ..
                } => {
                    assert_eq!(paragraphs.len(), 1);
                    assert_eq!(paragraphs[0].runs[0].content.as_text(), Some("Box content"));
                    assert_eq!(width.as_i32(), 14000);
                    assert_eq!(height.as_i32(), 8000);
                    assert!(placement.is_none());
                }
                other => panic!("expected TextBox, got {other:?}"),
            },
            other => panic!("expected Control, got {other:?}"),
        }
    }

    #[test]
    fn rect_without_draw_text_decodes_to_control_rect() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <rect id="" zOrder="0" numberingType="NONE" textWrap="TOP_AND_BOTTOM"
                          textFlow="BOTH_SIDES" lock="0" dropcapstyle="None"
                          href="" groupLevel="0" instid="0" ratio="0"/>
                    <t>Main text</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        // The rect without drawText now produces a Control::Rect run alongside the text run.
        assert_eq!(result.paragraphs[0].runs.len(), 2);
        let texts: Vec<_> =
            result.paragraphs[0].runs.iter().filter_map(|r| r.content.as_text()).collect();
        assert_eq!(texts, vec!["Main text"]);
        let rect_runs: usize = result.paragraphs[0]
            .runs
            .iter()
            .filter(|r| {
                matches!(r.content.as_control(), Some(hwpforge_core::control::Control::Rect { .. }))
            })
            .count();
        assert_eq!(rect_runs, 1, "expected one Control::Rect run");
    }

    #[test]
    fn parse_footnote_with_multiple_paragraphs() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <footNote>
                            <subList id="0" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP"
                                     linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0">
                                <p paraPrIDRef="0"><run charPrIDRef="0"><t>Line 1</t></run></p>
                                <p paraPrIDRef="0"><run charPrIDRef="0"><t>Line 2</t></run></p>
                            </subList>
                        </footNote>
                    </ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let ctrl_run = result.paragraphs[0].runs.iter().find(|r| r.content.is_control()).unwrap();
        match &ctrl_run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                hwpforge_core::Control::Footnote { paragraphs, .. } => {
                    assert_eq!(paragraphs.len(), 2);
                    assert_eq!(paragraphs[0].runs[0].content.as_text(), Some("Line 1"));
                    assert_eq!(paragraphs[1].runs[0].content.as_text(), Some("Line 2"));
                }
                other => panic!("expected Footnote, got {other:?}"),
            },
            _ => panic!("expected Control"),
        }
    }

    // ── Multi-column (다단) decoder tests ────────────────────────

    #[test]
    fn parse_two_column_equal_width() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <colPr id="" type="NEWSPAPER" layout="LEFT" colCount="2" sameSz="1" sameGap="1134"/>
                    </ctrl>
                    <t>Two column text</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let cs = result.column_settings.expect("should have column_settings");
        assert_eq!(cs.column_type, ColumnType::Newspaper);
        assert_eq!(cs.layout_mode, ColumnLayoutMode::Left);
        assert_eq!(cs.columns.len(), 2);
        assert_eq!(cs.columns[0].gap.as_i32(), 1134);
        assert_eq!(cs.columns[1].gap.as_i32(), 0); // last column has no gap
    }

    #[test]
    fn parse_three_column_variable_width() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <colPr id="" type="NEWSPAPER" layout="LEFT" colCount="3" sameSz="0" sameGap="0">
                            <col width="10000" gap="500"/>
                            <col width="15000" gap="500"/>
                            <col width="10000" gap="0"/>
                        </colPr>
                    </ctrl>
                    <t>Variable columns</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let cs = result.column_settings.expect("should have column_settings");
        assert_eq!(cs.columns.len(), 3);
        assert_eq!(cs.columns[0].width.as_i32(), 10000);
        assert_eq!(cs.columns[0].gap.as_i32(), 500);
        assert_eq!(cs.columns[1].width.as_i32(), 15000);
        assert_eq!(cs.columns[1].gap.as_i32(), 500);
        assert_eq!(cs.columns[2].width.as_i32(), 10000);
        assert_eq!(cs.columns[2].gap.as_i32(), 0);
    }

    #[test]
    fn parse_parallel_column_type() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <colPr id="" type="PARALLEL" layout="MIRROR" colCount="2" sameSz="1" sameGap="850"/>
                    </ctrl>
                    <t>Parallel columns</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let cs = result.column_settings.expect("should have column_settings");
        assert_eq!(cs.column_type, ColumnType::Parallel);
        assert_eq!(cs.layout_mode, ColumnLayoutMode::Mirror);
        assert_eq!(cs.columns.len(), 2);
    }

    #[test]
    fn parse_single_column_colpr_returns_none() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <colPr id="" type="NEWSPAPER" layout="LEFT" colCount="1" sameSz="1" sameGap="0"/>
                    </ctrl>
                    <t>Single column</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(result.column_settings.is_none(), "colCount=1 should produce None");
    }

    #[test]
    fn section_without_colpr_has_no_column_settings() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0"><t>Plain text</t></run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(result.column_settings.is_none());
    }

    #[test]
    fn parse_column_with_right_layout() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <colPr id="" type="NEWSPAPER" layout="RIGHT" colCount="2" sameSz="1" sameGap="567"/>
                    </ctrl>
                    <t>Right layout</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let cs = result.column_settings.unwrap();
        assert_eq!(cs.layout_mode, ColumnLayoutMode::Right);
    }

    // ── Parse helper tests ──────────────────────────────────────

    // 이것을 실패시키는 것: 묶음 갈래 뒤의 `else if` 를 `if` 로 바꾸기(바탕쪽 안
    // 묶음 자식의 같은 손실을 두 번 보고), 또는 본문 보고 갈래 삭제(D: 본문도
    // 같은 kind 로 보고한다).
    #[test]
    fn a_dropped_run_child_is_reported_once_and_only_where_it_is_lost() {
        let mut master = DecodeCtx::for_master_page(0, 2);
        master.enter_group_child();
        master.note_unsupported_run_child("unknown", "ole");
        master.leave_group_child();
        master.note_unsupported_run_child("unknown", "ole");
        let kinds: Vec<_> = master
            .warnings
            .iter()
            .map(|w| match w {
                crate::decoder::DecodeWarning::ContentLost { part, kind, .. } => {
                    (part.as_str(), kind.as_str())
                }
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                ("Contents/masterpage2.xml", "group_nested_unknown"),
                ("Contents/masterpage2.xml", "ole")
            ]
        );

        let mut body = DecodeCtx::new(0);
        body.note_unsupported_run_child("unknown", "ole");
        let body_kinds: Vec<_> = body
            .warnings
            .iter()
            .map(|w| match w {
                crate::decoder::DecodeWarning::ContentLost { part, kind, .. } => {
                    (part.as_str(), kind.as_str())
                }
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(body_kinds, [("Contents/section0.xml", "ole")]);
    }

    #[test]
    fn parse_apply_page_type_values() {
        let mut w = Vec::new();
        let attr = "hp:header@applyPageType";
        assert_eq!(parse_apply_page_type("BOTH", attr, &mut w), ApplyPageType::Both);
        assert_eq!(parse_apply_page_type("EVEN", attr, &mut w), ApplyPageType::Even);
        assert_eq!(parse_apply_page_type("ODD", attr, &mut w), ApplyPageType::Odd);
        assert_eq!(parse_apply_page_type("Both", attr, &mut w), ApplyPageType::Both);
        assert_eq!(parse_apply_page_type("", attr, &mut w), ApplyPageType::Both);
        assert!(w.is_empty(), "정상·결측 값은 경고 없음: {w:?}");
        assert_eq!(parse_apply_page_type("unknown", attr, &mut w), ApplyPageType::Both);
        assert_eq!(w.len(), 1, "미지 값 = 경고 1건");
    }

    #[test]
    fn parse_page_number_position_values() {
        let mut w = Vec::new();
        assert_eq!(parse_page_number_position("NONE", &mut w), PageNumberPosition::None);
        assert_eq!(parse_page_number_position("TOP_LEFT", &mut w), PageNumberPosition::TopLeft);
        assert_eq!(parse_page_number_position("TOP_CENTER", &mut w), PageNumberPosition::TopCenter);
        assert_eq!(parse_page_number_position("TOP_RIGHT", &mut w), PageNumberPosition::TopRight);
        assert_eq!(
            parse_page_number_position("BOTTOM_LEFT", &mut w),
            PageNumberPosition::BottomLeft
        );
        assert_eq!(
            parse_page_number_position("BOTTOM_CENTER", &mut w),
            PageNumberPosition::BottomCenter
        );
        assert_eq!(
            parse_page_number_position("BOTTOM_RIGHT", &mut w),
            PageNumberPosition::BottomRight
        );
        assert_eq!(
            parse_page_number_position("OUTSIDE_TOP", &mut w),
            PageNumberPosition::OutsideTop
        );
        assert_eq!(
            parse_page_number_position("OUTSIDE_BOTTOM", &mut w),
            PageNumberPosition::OutsideBottom
        );
        assert_eq!(parse_page_number_position("INSIDE_TOP", &mut w), PageNumberPosition::InsideTop);
        assert_eq!(
            parse_page_number_position("INSIDE_BOTTOM", &mut w),
            PageNumberPosition::InsideBottom
        );
        assert!(w.is_empty(), "정상 값은 경고 없음: {w:?}");
        assert_eq!(parse_page_number_position("unknown", &mut w), PageNumberPosition::TopCenter);
        assert_eq!(w.len(), 1, "미지 값 = 경고 1건");
    }

    #[test]
    fn parse_number_format_shared_with_header() {
        use crate::decoder::header::parse_number_format;
        assert_eq!(parse_number_format("DIGIT"), NumberFormatType::Digit);
        assert_eq!(parse_number_format("CIRCLED_DIGIT"), NumberFormatType::CircledDigit);
        assert_eq!(parse_number_format("ROMAN_CAPITAL"), NumberFormatType::RomanCapital);
        assert_eq!(parse_number_format("ROMAN_SMALL"), NumberFormatType::RomanSmall);
        assert_eq!(parse_number_format("LATIN_CAPITAL"), NumberFormatType::LatinCapital);
        assert_eq!(parse_number_format("LATIN_SMALL"), NumberFormatType::LatinSmall);
        assert_eq!(parse_number_format("HANGUL_SYLLABLE"), NumberFormatType::HangulSyllable);
        assert_eq!(parse_number_format("HANGUL_JAMO"), NumberFormatType::HangulJamo);
        assert_eq!(parse_number_format("HANJA_DIGIT"), NumberFormatType::HanjaDigit);
        assert_eq!(
            parse_number_format("CIRCLED_HANGUL_SYLLABLE"),
            NumberFormatType::CircledHangulSyllable
        );
        assert_eq!(parse_number_format("unknown"), NumberFormatType::Digit);
    }

    // ── parse_hex_color ──────────────────────────────────────────

    #[test]
    fn parse_hex_color_with_hash() {
        use hwpforge_foundation::Color;
        let c = parse_hex_color("#FF0000").unwrap();
        assert_eq!(c, Color::from_rgb(255, 0, 0));
    }

    #[test]
    fn parse_hex_color_without_hash() {
        use hwpforge_foundation::Color;
        let c = parse_hex_color("0000FF").unwrap();
        assert_eq!(c, Color::from_rgb(0, 0, 255));
    }

    #[test]
    fn parse_hex_color_black() {
        use hwpforge_foundation::Color;
        let c = parse_hex_color("#000000").unwrap();
        assert_eq!(c, Color::BLACK);
    }

    #[test]
    fn parse_hex_color_invalid_returns_none() {
        assert!(parse_hex_color("GGGGGG").is_none(), "invalid hex must return None");
        assert!(parse_hex_color("#FFFF").is_none(), "short hex must return None");
        assert!(parse_hex_color("").is_none(), "empty string must return None");
    }

    // ── page_break / column_break decoding ──────────────────────

    #[test]
    fn parse_page_break() {
        let xml = r#"<sec>
            <p paraPrIDRef="0" pageBreak="1"><run charPrIDRef="0"><t>break</t></run></p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(result.paragraphs[0].page_break, "pageBreak=1 must decode as true");
    }

    #[test]
    fn parse_column_break() {
        let xml = r#"<sec>
            <p paraPrIDRef="0" columnBreak="1"><run charPrIDRef="0"><t>col</t></run></p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(result.paragraphs[0].column_break, "columnBreak=1 must decode as true");
    }

    #[test]
    fn parse_page_break_zero_is_false() {
        let xml = r#"<sec>
            <p paraPrIDRef="0" pageBreak="0"><run charPrIDRef="0"><t>normal</t></run></p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(!result.paragraphs[0].page_break, "pageBreak=0 must decode as false");
    }

    // ── Dutmal decoding ──────────────────────────────────────────

    #[test]
    fn parse_dutmal() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <dutmal posType="TOP" szRatio="50" option="0" styleIDRef="0" align="CENTER">
                        <mainText>漢</mainText>
                        <subText>한</subText>
                    </dutmal>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let ctrl_run = result.paragraphs[0]
            .runs
            .iter()
            .find(|r| r.content.is_control())
            .expect("expected control run");
        match &ctrl_run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                hwpforge_core::Control::Dutmal { main_text, sub_text, sz_ratio, .. } => {
                    assert_eq!(main_text, "漢");
                    assert_eq!(sub_text, "한");
                    assert_eq!(*sz_ratio, 50);
                }
                other => panic!("expected Dutmal, got {other:?}"),
            },
            _ => panic!("expected Control"),
        }
    }

    #[test]
    fn parse_dutmal_bottom_position() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <dutmal posType="BOTTOM" szRatio="75" option="0" styleIDRef="0" align="RIGHT">
                        <mainText>A</mainText>
                        <subText>a</subText>
                    </dutmal>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let ctrl_run = result.paragraphs[0]
            .runs
            .iter()
            .find(|r| r.content.is_control())
            .expect("expected dutmal control");
        match &ctrl_run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                hwpforge_core::Control::Dutmal { position, align, .. } => {
                    use hwpforge_core::control::{DutmalAlign, DutmalPosition};
                    assert_eq!(*position, DutmalPosition::Bottom);
                    assert_eq!(*align, DutmalAlign::Right);
                }
                other => panic!("expected Dutmal, got {other:?}"),
            },
            _ => panic!("expected Control"),
        }
    }

    #[test]
    fn parse_dutmal_left_position() {
        use crate::schema::section::HxDutmal;
        use hwpforge_core::control::DutmalPosition;
        use hwpforge_foundation::CharShapeIndex;
        let hx = HxDutmal {
            pos_type: "LEFT".to_string(),
            sz_ratio: 60,
            option: 0,
            style_id_ref: 0,
            align: "LEFT".to_string(),
            main_text: "X".to_string(),
            sub_text: "x".to_string(),
        };
        let run = decode_dutmal(&hx, CharShapeIndex::new(0));
        match &run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                hwpforge_core::Control::Dutmal { position, .. } => {
                    assert_eq!(*position, DutmalPosition::Left);
                }
                _ => panic!("expected Dutmal"),
            },
            _ => panic!("expected Control"),
        }
    }

    #[test]
    fn parse_dutmal_right_position() {
        use crate::schema::section::HxDutmal;
        use hwpforge_core::control::DutmalPosition;
        use hwpforge_foundation::CharShapeIndex;
        let hx = HxDutmal {
            pos_type: "RIGHT".to_string(),
            sz_ratio: 60,
            option: 0,
            style_id_ref: 0,
            align: "CENTER".to_string(),
            main_text: "Y".to_string(),
            sub_text: "y".to_string(),
        };
        let run = decode_dutmal(&hx, CharShapeIndex::new(0));
        match &run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                hwpforge_core::Control::Dutmal { position, .. } => {
                    assert_eq!(*position, DutmalPosition::Right);
                }
                _ => panic!("expected Dutmal"),
            },
            _ => panic!("expected Control"),
        }
    }

    // ── Compose decoding ─────────────────────────────────────────

    #[test]
    fn parse_compose() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <compose circleType="CIRCLE" charSz="100" composeType="COMPOSE" charPrCnt="2" composeText="AB">
                        <charPr prIDRef="4294967295"/>
                        <charPr prIDRef="4294967295"/>
                    </compose>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let ctrl_run = result.paragraphs[0]
            .runs
            .iter()
            .find(|r| r.content.is_control())
            .expect("expected compose control");
        match &ctrl_run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                hwpforge_core::Control::Compose {
                    compose_text,
                    circle_type,
                    char_sz,
                    compose_type,
                    ..
                } => {
                    assert_eq!(compose_text, "AB");
                    assert_eq!(circle_type, "CIRCLE");
                    assert_eq!(*char_sz, 100);
                    assert_eq!(compose_type, "COMPOSE");
                }
                other => panic!("expected Compose, got {other:?}"),
            },
            _ => panic!("expected Control"),
        }
    }

    // ── serde field control tests ──────────────────────────────────

    /// Helper: find control runs in a parsed section's paragraphs.
    fn find_controls(result: &SectionParseResult) -> Vec<&hwpforge_core::Control> {
        result
            .paragraphs
            .iter()
            .flat_map(|p| p.runs.iter())
            .filter_map(|r| match &r.content {
                RunContent::Control(ctrl) => Some(ctrl.as_ref()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn serde_field_autonum_page() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <autoNum num="1" numType="PAGE">
                            <autoNumFormat type="DIGIT" userChar="" prefixChar="" suffixChar="" supscript="0"/>
                        </autoNum>
                    </ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        let page_num =
            controls.iter().find(|c| matches!(c, hwpforge_core::Control::InlinePageNumber { .. }));
        assert!(page_num.is_some(), "autoNum PAGE must produce InlinePageNumber control");
    }

    #[test]
    fn interleaved_children_preserve_document_order_in_core() {
        // 핵심 잠금: `<t>a</t><pic/><t>b</t>` 는 Core `[a, Image, b]` —
        // 종전 by-kind 평탄화는 `[a, b, Image]` 로 재배열해 인라인 앵커를
        // 왜곡했다 (이미지/글상자 기능의 관문 결함).
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <t>a</t>
                    <pic id="1"><img binaryItemIDRef="image1.png" bright="0" contrast="0"/><curSz width="100" height="100"/></pic>
                    <t>b</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let kinds: Vec<&str> = result.paragraphs[0]
            .runs
            .iter()
            .map(|r| match &r.content {
                RunContent::Text(_) | RunContent::InlineText(_) => "text",
                RunContent::Image(_) => "image",
                RunContent::Table(_) => "table",
                RunContent::Control(_) => "control",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, vec!["text", "image", "text"], "문서 순서 보존");
        assert_eq!(result.paragraphs[0].text_content(), "ab");
    }

    #[test]
    fn serde_ctrl_newnum_page_produces_new_number() {
        // 한컴이 저장한 둘째 구역 실측: 새 번호 지정은 run 안
        // `<hp:ctrl><hp:newNum num="7" numType="PAGE"/></hp:ctrl>` 자기닫힘.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl><newNum num="7" numType="PAGE"/></ctrl>
                    <t>2구역 본문 시작</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        let new_num = controls.iter().find_map(|c| match c {
            hwpforge_core::Control::NewNumber { kind, number } => Some((*kind, *number)),
            _ => None,
        });
        assert_eq!(
            new_num,
            Some((hwpforge_core::control::NewNumberKind::Page, 7)),
            "newNum PAGE must produce Control::NewNumber"
        );
    }

    #[test]
    fn serde_ctrl_newnum_unknown_numtype_carries_unknown_kind() {
        // 미지 numType 은 타입을 지어내지 않고 Unknown 으로 carry (인코더 스킵).
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl><newNum num="3" numType="FUTURE_KIND"/></ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        assert!(controls.iter().any(|c| matches!(
            c,
            hwpforge_core::Control::NewNumber {
                kind: hwpforge_core::control::NewNumberKind::Unknown,
                number: 3
            }
        )));
    }

    #[test]
    fn serde_ctrl_pagehiding_produces_page_hiding() {
        // 한컴 쪽 감춤 문서의 section0.xml 실측: 쪽번호만 감춤.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl><pageHiding hideHeader="0" hideFooter="0" hideMasterPage="0" hideBorder="0" hideFill="0" hidePageNum="1"/></ctrl>
                    <t>2쪽 본문</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        assert!(
            controls.iter().any(|c| matches!(
                c,
                hwpforge_core::Control::PageHiding {
                    hide_page_num: true,
                    hide_header: false,
                    hide_fill: false,
                    ..
                }
            )),
            "pageHiding must produce Control::PageHiding"
        );
    }

    #[test]
    fn serde_field_summary_modifiedtime() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <fieldBegin id="0" type="SUMMERY" name="" editable="1" dirty="0" zorder="-1" fieldid="628321650" metaTag="">
                            <parameters cnt="3" name="">
                                <integerParam name="Prop">8</integerParam>
                                <stringParam name="Command">$modifiedtime</stringParam>
                                <stringParam name="Property">$modifiedtime</stringParam>
                            </parameters>
                        </fieldBegin>
                    </ctrl>
                    <t>2026-03-06</t>
                    <ctrl><fieldEnd beginIDRef="0" fieldid="628321650"/></ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        let date_ctrl = controls.iter().find(|c| {
            matches!(c, hwpforge_core::Control::Field { field_type, .. }
                if *field_type == hwpforge_foundation::FieldType::ModifiedTime)
        });
        assert!(
            date_ctrl.is_some(),
            "SUMMERY/$modifiedtime must decode as FieldType::ModifiedTime"
        );
    }

    #[test]
    fn serde_field_summary_createtime() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <fieldBegin id="0" type="SUMMERY" name="" editable="1" dirty="0" zorder="-1" fieldid="628321650" metaTag="">
                            <parameters cnt="3" name="">
                                <integerParam name="Prop">8</integerParam>
                                <stringParam name="Command">$createtime</stringParam>
                                <stringParam name="Property">$createtime</stringParam>
                            </parameters>
                        </fieldBegin>
                    </ctrl>
                    <t> </t>
                    <ctrl><fieldEnd beginIDRef="0" fieldid="628321650"/></ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        let time_ctrl = controls.iter().find(|c| {
            matches!(c, hwpforge_core::Control::Field { field_type, .. }
                if *field_type == hwpforge_foundation::FieldType::CreatedTime)
        });
        assert!(time_ctrl.is_some(), "SUMMERY/$createtime must decode as FieldType::CreatedTime");
    }

    #[test]
    fn serde_field_summary_author() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <fieldBegin id="0" type="SUMMERY" name="" editable="1" dirty="0" zorder="-1" fieldid="628321650" metaTag="">
                            <parameters cnt="3" name="">
                                <integerParam name="Prop">8</integerParam>
                                <stringParam name="Command">$author</stringParam>
                                <stringParam name="Property">$author</stringParam>
                            </parameters>
                        </fieldBegin>
                    </ctrl>
                    <t> </t>
                    <ctrl><fieldEnd beginIDRef="0" fieldid="628321650"/></ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        let doc_ctrl = controls.iter().find(|c| {
            matches!(c, hwpforge_core::Control::Field { field_type, .. }
                if *field_type == hwpforge_foundation::FieldType::Author)
        });
        assert!(doc_ctrl.is_some(), "SUMMERY/$author must decode as FieldType::Author");
    }

    #[test]
    fn serde_field_summary_lastsaveby() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <fieldBegin id="0" type="SUMMERY" name="" editable="1" dirty="0" zorder="-1" fieldid="628321650" metaTag="">
                            <parameters cnt="3" name="">
                                <integerParam name="Prop">8</integerParam>
                                <stringParam name="Command">$lastsaveby</stringParam>
                                <stringParam name="Property">$lastsaveby</stringParam>
                            </parameters>
                        </fieldBegin>
                    </ctrl>
                    <t> </t>
                    <ctrl><fieldEnd beginIDRef="0" fieldid="628321650"/></ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        let ui_ctrl = controls.iter().find(|c| {
            matches!(c, hwpforge_core::Control::Field { field_type, .. }
                if *field_type == hwpforge_foundation::FieldType::LastSavedBy)
        });
        assert!(ui_ctrl.is_some(), "SUMMERY/$lastsaveby must decode as FieldType::LastSavedBy");
    }

    // ── decoder fallback / Title gates ────

    #[test]
    fn serde_field_summary_title() {
        // new token: $title → FieldType::Title. Without this
        // gate, a future decoder refactor could silently drop the
        // mapping and downgrade titles to UnknownSummary.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <fieldBegin id="0" type="SUMMERY" name="" editable="1" dirty="0" zorder="-1" fieldid="628321650" metaTag="">
                            <parameters cnt="3" name="">
                                <integerParam name="Prop">8</integerParam>
                                <stringParam name="Command">$title</stringParam>
                                <stringParam name="Property">$title</stringParam>
                            </parameters>
                        </fieldBegin>
                    </ctrl>
                    <t> </t>
                    <ctrl><fieldEnd beginIDRef="0" fieldid="628321650"/></ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        let title_ctrl = controls.iter().find(|c| {
            matches!(c, hwpforge_core::Control::Field { field_type, .. }
                if *field_type == hwpforge_foundation::FieldType::Title)
        });
        assert!(title_ctrl.is_some(), "SUMMERY/$title must decode as FieldType::Title");
    }

    #[test]
    fn serde_field_summary_unknown_token_falls_back() {
        // Unknown SUMMERY tokens must NOT be silently dropped — they
        // carry through as UnknownSummary so round-trips preserve the
        // original $token (see encoder/section.rs lossy_unknown_summary_*).
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <fieldBegin id="0" type="SUMMERY" name="" editable="1" dirty="0" zorder="-1" fieldid="628321650" metaTag="">
                            <parameters cnt="3" name="">
                                <integerParam name="Prop">8</integerParam>
                                <stringParam name="Command">$company</stringParam>
                                <stringParam name="Property">$company</stringParam>
                            </parameters>
                        </fieldBegin>
                    </ctrl>
                    <t> </t>
                    <ctrl><fieldEnd beginIDRef="0" fieldid="628321650"/></ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        let unknown =
            controls.iter().find(|c| matches!(c, hwpforge_core::Control::UnknownSummary { .. }));
        assert!(unknown.is_some(), "unknown SUMMERY token must fall back to UnknownSummary");
        if let Some(hwpforge_core::Control::UnknownSummary { token, .. }) = unknown {
            assert_eq!(token, "$company", "raw $token must be preserved verbatim");
        }
    }

    #[test]
    fn serde_field_autonum_total_page() {
        // numType="TOTAL_PAGE"
        // must NOT collapse to CurrentPage. The decoder maps it back to
        // InlinePageKind::TotalPages so encoder→decoder lossless tests
        // can pin equality.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <autoNum num="2" numType="TOTAL_PAGE">
                            <autoNumFormat type="DIGIT" userChar="" prefixChar="" suffixChar="" supscript="0"/>
                        </autoNum>
                    </ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        let total = controls.iter().find(|c| {
            matches!(
                c,
                hwpforge_core::Control::InlinePageNumber {
                    kind: hwpforge_core::control::InlinePageKind::TotalPages,
                    ..
                }
            )
        });
        assert!(
            total.is_some(),
            "autoNum TOTAL_PAGE must produce InlinePageNumber{{TotalPages}} (NOT CurrentPage)"
        );
    }

    #[test]
    fn serde_field_autonum_unknown_num_type_skipped() {
        // Unknown numType (e.g. FOOTNOTE) must not fabricate a
        // CurrentPage InlinePageNumber. Decoder silently skips so the
        // semantic is not invented; matches the encoder skip path for
        // InlinePageKind::Unknown.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <autoNum num="3" numType="FOOTNOTE">
                            <autoNumFormat type="DIGIT" userChar="" prefixChar="" suffixChar="" supscript="0"/>
                        </autoNum>
                    </ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        let page =
            controls.iter().find(|c| matches!(c, hwpforge_core::Control::InlinePageNumber { .. }));
        assert!(
            page.is_none(),
            "unknown autoNum numType must not produce InlinePageNumber (no fabrication)"
        );
    }

    #[test]
    fn serde_field_crossref() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <fieldBegin id="0" type="CROSSREF" editable="false" dirty="false" zorder="-1" fieldid="0" name="">
                            <parameters cnt="5" name="">
                                <stringParam name="RefPath">?#mybook</stringParam>
                                <stringParam name="RefType">CURRENT</stringParam>
                                <stringParam name="RefContentType">PAGE_NUMBER</stringParam>
                                <booleanParam name="RefHyperLink">true</booleanParam>
                                <stringParam name="RefOpenType">HYPERLINK_JUMP_DONTCARE</stringParam>
                            </parameters>
                        </fieldBegin>
                    </ctrl>
                    <t>mybook</t>
                    <ctrl><fieldEnd beginIDRef="0" fieldid="0"/></ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        let crossref =
            controls.iter().find(|c| matches!(c, hwpforge_core::Control::CrossRef { .. }));
        assert!(crossref.is_some(), "CROSSREF field must produce CrossRef control");
        if let Some(hwpforge_core::Control::CrossRef { target, as_hyperlink, .. }) = crossref {
            assert_eq!(target.as_display(), "mybook", "target.as_display() must strip ?# prefix");
            assert!(*as_hyperlink, "RefHyperLink=true must decode as as_hyperlink=true");
        }
    }

    #[test]
    fn crossref_refpath_object_envelope_lifts_object_id() {
        // audit fix: Hancom-canonical RefPath wire is wrapped in a
        // `?…;` envelope (`?#<instId>;` for object targets — exactly what our
        // encoder emits). The decoder must unwrap the envelope before the
        // `#<u64>` boundary lift; the old `trim_start_matches("?#")` left the
        // trailing `;` in place so Object lifting never fired and every
        // decode→encode cycle accumulated `?`/`;`.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <fieldBegin id="0" type="CROSSREF" editable="false" dirty="false" zorder="-1" fieldid="628650598" name="">
                            <parameters cnt="5" name="">
                                <stringParam name="RefPath">?#1108165592;</stringParam>
                                <stringParam name="RefType">TARGET_TABLE</stringParam>
                                <stringParam name="RefContentType">PAGE_NUMBER</stringParam>
                                <booleanParam name="RefHyperLink">false</booleanParam>
                                <stringParam name="RefOpenType">HWPHYPERLINK_JUMP_CURRENTTAB</stringParam>
                            </parameters>
                        </fieldBegin>
                    </ctrl>
                    <t>1</t>
                    <ctrl><fieldEnd beginIDRef="0" fieldid="628650598"/></ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        let crossref =
            controls.iter().find(|c| matches!(c, hwpforge_core::Control::CrossRef { .. }));
        assert!(crossref.is_some(), "CROSSREF field must produce CrossRef control");
        if let Some(hwpforge_core::Control::CrossRef { target, .. }) = crossref {
            assert_eq!(
                *target,
                hwpforge_core::control::RefTarget::Object(hwpforge_core::ObjectId::new(1108165592)),
                "`?#<u64>;` RefPath must unwrap the envelope and lift to Object"
            );
        }
    }

    #[test]
    fn crossref_refpath_bookmark_envelope_strips_wrapper() {
        // Bookmark form of the same envelope bug: `?<name>;` must decode to
        // Name("<name>") — the old code kept the wrapper verbatim, so the
        // encoder's re-wrap produced `??<name>;;` on every cycle.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <fieldBegin id="0" type="CROSSREF" editable="false" dirty="false" zorder="-1" fieldid="628650598" name="">
                            <parameters cnt="5" name="">
                                <stringParam name="RefPath">?target1;</stringParam>
                                <stringParam name="RefType">TARGET_BOOKMARK</stringParam>
                                <stringParam name="RefContentType">PAGE_NUMBER</stringParam>
                                <booleanParam name="RefHyperLink">true</booleanParam>
                                <stringParam name="RefOpenType">HWPHYPERLINK_JUMP_CURRENTTAB</stringParam>
                            </parameters>
                        </fieldBegin>
                    </ctrl>
                    <t>1</t>
                    <ctrl><fieldEnd beginIDRef="0" fieldid="628650598"/></ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        let crossref =
            controls.iter().find(|c| matches!(c, hwpforge_core::Control::CrossRef { .. }));
        assert!(crossref.is_some(), "CROSSREF field must produce CrossRef control");
        if let Some(hwpforge_core::Control::CrossRef { target, .. }) = crossref {
            assert_eq!(
                *target,
                hwpforge_core::control::RefTarget::Name("target1".to_string()),
                "`?<name>;` bookmark RefPath must unwrap to the bare name"
            );
        }
    }

    #[test]
    fn serde_field_bookmark_self_closing() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <fieldBegin type="BOOKMARK" editable="false" dirty="false" zorder="-1" fieldid="0" name="spanmark"/>
                    </ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        assert!(controls.iter().any(|c| matches!(c,
            Control::FieldBoundary { boundary: hwpforge_core::control::FieldBoundary::Start(start) }
                if start.kind == "BOOKMARK" && start.name == "spanmark"
        )));
    }

    #[test]
    fn serde_field_hyperlink() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <fieldBegin id="0" type="HYPERLINK" editable="false" dirty="false" zorder="-1" fieldid="0" name="">
                            <parameters cnt="4" name="">
                                <stringParam name="Path">https://example.com</stringParam>
                            </parameters>
                        </fieldBegin>
                    </ctrl>
                    <t>link text</t>
                    <ctrl><fieldEnd beginIDRef="0" fieldid="0"/></ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        let hyperlink =
            controls.iter().find(|c| matches!(c, hwpforge_core::Control::Hyperlink { .. }));
        assert!(hyperlink.is_some(), "HYPERLINK field must produce Hyperlink control");
        if let Some(hwpforge_core::Control::Hyperlink { url, text, .. }) = hyperlink {
            assert_eq!(url, "https://example.com");
            assert_eq!(text, "link text", "hyperlink text must be captured from run");
        }
    }

    #[test]
    fn serde_field_memo() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <fieldBegin id="0" type="MEMO" editable="false" dirty="false" zorder="-1" fieldid="0" name="">
                            <parameters cnt="2" name="">
                                <integerParam name="MemoShapeID">0</integerParam>
                                <stringParam name="MemoType">DEFAULT</stringParam>
                            </parameters>
                            <subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP"
                                     linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0">
                                <p paraPrIDRef="0"><run charPrIDRef="0"><t>memo content</t></run></p>
                            </subList>
                        </fieldBegin>
                    </ctrl>
                    <ctrl><fieldEnd beginIDRef="0" fieldid="0"/></ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        let memo = controls.iter().find_map(|c| match c {
            Control::FieldBoundary {
                boundary: hwpforge_core::control::FieldBoundary::Start(s),
            } => s.annotation.as_ref(),
            _ => None,
        });
        assert!(memo.is_some(), "MEMO field must preserve annotation");
        if let Some(content) = memo {
            assert_eq!(content.len(), 1, "memo should have 1 paragraph from subList");
            assert_eq!(
                content[0].runs[0].content.as_text(),
                Some("memo content"),
                "memo body text must be decoded from subList"
            );
        }
    }

    #[test]
    fn serde_field_empty_xml_no_controls() {
        let xml =
            r#"<sec><p paraPrIDRef="0"><run charPrIDRef="0"><t>no fields</t></run></p></sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let controls = find_controls(&result);
        assert!(controls.is_empty(), "plain text produces no field controls");
    }

    #[test]
    fn serde_field_stays_in_correct_paragraph() {
        // Field controls should stay in the paragraph they belong to, not get
        // dumped into paragraph 0 like the old extract_field_controls() did.
        let xml = r#"<sec>
            <p paraPrIDRef="0"><run charPrIDRef="0"><t>First paragraph</t></run></p>
            <p paraPrIDRef="1">
                <run charPrIDRef="0">
                    <ctrl>
                        <fieldBegin id="0" type="HYPERLINK" editable="false" dirty="false" zorder="-1" fieldid="0" name="">
                            <parameters cnt="1" name="">
                                <stringParam name="Path">https://example.com</stringParam>
                            </parameters>
                        </fieldBegin>
                    </ctrl>
                    <t>link</t>
                    <ctrl><fieldEnd beginIDRef="0" fieldid="0"/></ctrl>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        // First paragraph should have no controls
        let p0_controls: Vec<_> =
            result.paragraphs[0].runs.iter().filter(|r| r.content.is_control()).collect();
        assert!(p0_controls.is_empty(), "first paragraph must have no controls");
        // Second paragraph should have the hyperlink control
        let p1_controls: Vec<_> =
            result.paragraphs[1].runs.iter().filter(|r| r.content.is_control()).collect();
        assert_eq!(p1_controls.len(), 1, "second paragraph must have 1 control");
    }

    // ── Visibility decoding via secPr ────────────────────────────

    #[test]
    fn extract_visibility_from_sec_pr() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <visibility hideFirstHeader="1" hideFirstFooter="0" hideFirstMasterPage="0"
                                    border="HIDE_ALL" fill="SHOW_ODD" hideFirstPageNum="1"
                                    hideFirstEmptyLine="0" showLineNumber="1"/>
                        <pagePr landscape="WIDELY" width="59528" height="84188">
                            <margin header="4252" footer="4252" gutter="0"
                                    left="8504" right="8504" top="5668" bottom="4252"/>
                        </pagePr>
                    </secPr>
                    <t>body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let vis = result.visibility.expect("should have visibility");
        assert!(vis.hide_first_header, "hideFirstHeader=1 must decode as true");
        assert!(!vis.hide_first_footer);
        assert!(vis.hide_first_page_num);
        assert!(vis.show_line_number);
        use hwpforge_foundation::ShowMode;
        assert_eq!(vis.border, ShowMode::HideAll);
        assert_eq!(vis.fill, ShowMode::ShowOdd);
    }

    #[test]
    fn no_visibility_in_sec_pr_gives_none() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <pagePr landscape="WIDELY" width="59528" height="84188">
                            <margin header="4252" footer="4252" gutter="0"
                                    left="8504" right="8504" top="5668" bottom="4252"/>
                        </pagePr>
                    </secPr>
                    <t>body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(result.visibility.is_none(), "absent visibility must give None");
    }

    // ── LineNumberShape decoding ─────────────────────────────────

    #[test]
    fn extract_line_number_shape_from_sec_pr() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <lineNumberShape restartType="PAGE" countBy="5" distance="1000" startNumber="3"/>
                        <pagePr landscape="WIDELY" width="59528" height="84188">
                            <margin header="4252" footer="4252" gutter="0"
                                    left="8504" right="8504" top="5668" bottom="4252"/>
                        </pagePr>
                    </secPr>
                    <t>body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let lns = result.line_number_shape.expect("should have line_number_shape");
        assert_eq!(lns.restart_type, 1, "PAGE restart_type must be 1");
        assert_eq!(lns.count_by, 5);
        assert_eq!(lns.distance.as_i32(), 1000);
        assert_eq!(lns.start_number, 3);
        // 이것을 실패시키는 것: 정상 이름에도 경고하기.
        assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    }

    // ── 미지 enum 경고 표면화 (증거 세탁 방지) ─────────

    /// ON_SECTION 무음 정규화: 비기본 note 번호 정책은 인코더가
    /// `CONTINUOUS` 고정값으로 재생성한다 — 디코드 시점에 경고를 내야
    /// 무음 정책 변경이 아니다 (warning-first).
    #[test]
    fn on_section_note_policy_surfaces_warning() {
        use crate::decoder::DecodeWarning;
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <footNotePr>
                            <autoNumFormat type="DIGIT" suffixChar=")"/>
                            <numbering type="ON_SECTION" newNum="1"/>
                        </footNotePr>
                    </secPr>
                    <t>Body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(
            result.warnings.iter().any(|w| matches!(
                w,
                DecodeWarning::UnknownEnumValue { attribute, raw, fallback }
                    if *attribute == "hp:footNotePr/hp:numbering@type"
                        && raw == "ON_SECTION"
                        && *fallback == "CONTINUOUS"
            )),
            "ON_SECTION 정책이 무경고로 지나가면 무음 정규화: {:?}",
            result.warnings
        );
    }

    /// `numbering@newNum` 은 `xs:positiveInteger` 라 u32
    /// 상한을 넘는 schema-valid 값이 올 수 있다 — typed 파싱으로 섹션
    /// 디코드가 통째로 실패하면 신규 호환성 회귀다 (newNum 은 파싱하지
    /// 않는 게 계약).
    #[test]
    fn huge_new_num_does_not_fail_section_decode() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <footNotePr>
                            <numbering type="CONTINUOUS" newNum="4294967296"/>
                        </footNotePr>
                    </secPr>
                    <t>Body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new());
        assert!(result.is_ok(), "u32 초과 newNum 으로 디코드가 죽으면 안 됨: {result:?}");
    }

    /// 명시적 `type=""` 는 결측과 달리 비정상 명시값 — 경고를
    /// 우회하면 안 된다.
    #[test]
    fn explicit_empty_note_policy_type_warns() {
        use crate::decoder::DecodeWarning;
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <footNotePr><numbering type="" newNum="1"/></footNotePr>
                    </secPr>
                    <t>Body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(
            result.warnings.iter().any(|w| matches!(w,
                DecodeWarning::UnknownEnumValue { attribute, raw, .. }
                    if *attribute == "hp:footNotePr/hp:numbering@type" && raw.is_empty())),
            "explicit 빈 type 은 경고 우회 불가: {:?}",
            result.warnings
        );
    }

    /// 기본(CONTINUOUS)·결측 정책은 경고 없음 — 전 corpus 가 시끄러워지면
    /// 경고 채널이 죽는다.
    #[test]
    fn continuous_note_policy_does_not_warn() {
        use crate::decoder::DecodeWarning;
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <footNotePr>
                            <numbering type="CONTINUOUS" newNum="1"/>
                        </footNotePr>
                        <endNotePr/>
                    </secPr>
                    <t>Body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert!(
            !result
                .warnings
                .iter()
                .any(|w| matches!(w, DecodeWarning::UnknownEnumValue { attribute, .. }
                    if attribute.contains("NotePr"))),
            "기본 정책에 경고가 나면 오탐: {:?}",
            result.warnings
        );
    }

    #[test]
    fn unknown_apply_page_type_surfaces_warning_and_keeps_fallback() {
        use crate::decoder::DecodeWarning;
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <header applyPageType="WEIRD_VALUE" id="1">
                            <subList id="" textDirection="HORIZONTAL">
                                <p paraPrIDRef="0"><run charPrIDRef="0"><t>H</t></run></p>
                            </subList>
                        </header>
                    </ctrl>
                    <t>Body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        // 기존 동작(Both 폴백)은 유지하되, 렌더러가 원본이 unknown 이었음을
        // 알 수 있게 경고를 표면화한다 (디코더의 증거 세탁 금지).
        assert_eq!(result.headers[0].apply_page_type, ApplyPageType::Both);
        assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
        let DecodeWarning::UnknownEnumValue { attribute, raw, fallback } = &result.warnings[0]
        else {
            panic!("expected UnknownEnumValue, got: {:?}", result.warnings[0]);
        };
        assert_eq!(*attribute, "hp:header@applyPageType");
        assert_eq!(raw, "WEIRD_VALUE");
        assert_eq!(*fallback, "BOTH");
    }

    #[test]
    fn absent_enum_attributes_do_not_warn() {
        // 속성 결측(빈 문자열) = 기본값 적용은 정상 — 경고 없음.
        // applyPageType·subList vertAlign·startNum pageStartsOn 전부 결측인
        // 구성 (applyPageType 단독 커버리지 확장).
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <startNum page="0" pic="0" tbl="0" equation="0"/>
                    </secPr>
                    <ctrl>
                        <header id="1">
                            <subList id="" textDirection="HORIZONTAL">
                                <p paraPrIDRef="0"><run charPrIDRef="0"><t>H</t></run></p>
                            </subList>
                        </header>
                    </ctrl>
                    <t>Body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert_eq!(result.headers[0].apply_page_type, ApplyPageType::Both);
        assert_eq!(
            result.headers[0].vert_align,
            hwpforge_foundation::VerticalAlign::Top,
            "vertAlign 결측 = Top 기본"
        );
        assert_eq!(
            result.begin_num.expect("begin_num").page_starts_on,
            hwpforge_core::section::PageStartsOn::Both,
            "pageStartsOn 결측 = Both 기본"
        );
        assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    }

    #[test]
    fn unknown_page_num_enums_surface_warnings() {
        use crate::decoder::DecodeWarning;
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <pageNum pos="MIDDLE_EARTH" formatType="KLINGON" sideChar=""/>
                    </ctrl>
                    <t>Body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let unknowns: Vec<&'static str> = result
            .warnings
            .iter()
            .map(|w| {
                let DecodeWarning::UnknownEnumValue { attribute, .. } = w else {
                    panic!("expected UnknownEnumValue, got: {w:?}");
                };
                *attribute
            })
            .collect();
        assert!(unknowns.contains(&"hp:pageNum@pos"), "{unknowns:?}");
        assert!(unknowns.contains(&"hp:pageNum@formatType"), "{unknowns:?}");
    }

    // ── 머리말 subList 기하 승격 ───────────────────────

    #[test]
    fn header_sublist_geometry_survives_decode() {
        use hwpforge_foundation::VerticalAlign;
        // 밴드 재생의 입력: 일반 꼬리말은 vertAlign=BOTTOM + 빈 간격
        // 문단을 쓴다 (연구 실측 09-HEADER_FOOTER_PAGENUM_RESEARCH.md) —
        // 디코더가 컨테이너 기하를 버리면 렌더가 재현할 수 없다.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <header applyPageType="BOTH" id="1">
                            <subList id="" textDirection="HORIZONTAL" vertAlign="BOTTOM"
                                     textWidth="42520" textHeight="4252">
                                <p paraPrIDRef="0"><run charPrIDRef="0"><t>H</t></run></p>
                            </subList>
                        </header>
                    </ctrl>
                    <t>Body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let header = &result.headers[0];
        assert_eq!(header.vert_align, VerticalAlign::Bottom);
        assert_eq!(header.text_width.as_i32(), 42520);
        assert_eq!(header.text_height.as_i32(), 4252);
        assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    }

    // ── startNum pageStartsOn decoding ─────────────────

    #[test]
    fn start_num_page_starts_on_survives_decode() {
        use hwpforge_core::section::PageStartsOn;
        // pageStartsOn 은 스키마가 이미 파싱하는데 디코더가 폐기했다
        // 쪽번호 홀짝 강제 시작은 PageIdentity 의 입력.
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <startNum pageStartsOn="EVEN" page="5" pic="1" tbl="1" equation="1"/>
                        <pagePr landscape="WIDELY" width="59528" height="84188">
                            <margin header="4252" footer="4252" gutter="0"
                                    left="8504" right="8504" top="5668" bottom="4252"/>
                        </pagePr>
                    </secPr>
                    <t>body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let bn = result.begin_num.expect("should have begin_num");
        assert_eq!(bn.page_starts_on, PageStartsOn::Even, "pageStartsOn 폐기 금지");
        assert_eq!(bn.page, 5);
    }

    fn make_empty_sec_pr() -> crate::schema::section::HxSecPr {
        use crate::schema::section::HxSecPr;
        HxSecPr {
            text_direction: String::new(),
            master_page_cnt: 0,
            visibility: None,
            line_number_shape: None,
            page_pr: None,
            page_border_fills: vec![],
            start_num: None,
            foot_note_pr: None,
            end_note_pr: None,
        }
    }

    #[test]
    fn extract_line_number_shape_section_type() {
        use crate::schema::section::HxLineNumberShape;
        let mut sec_pr = make_empty_sec_pr();
        sec_pr.line_number_shape = Some(HxLineNumberShape {
            restart_type: "SECTION".to_string(),
            count_by: 10,
            distance: 2000,
            start_number: 1,
        });
        let mut warnings = Vec::new();
        let lns = extract_line_number_shape(&sec_pr, &mut warnings).unwrap();
        assert_eq!(lns.restart_type, 2, "SECTION restart_type must be 2");
        // 이것을 실패시키는 것: 정상 이름에도 경고하기.
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn extract_line_number_shape_continuous_type() {
        use crate::schema::section::HxLineNumberShape;
        let mut sec_pr = make_empty_sec_pr();
        sec_pr.line_number_shape = Some(HxLineNumberShape {
            restart_type: "CONTINUOUS".to_string(),
            count_by: 1,
            distance: 0,
            start_number: 0,
        });
        let mut warnings = Vec::new();
        let lns = extract_line_number_shape(&sec_pr, &mut warnings).unwrap();
        assert_eq!(lns.restart_type, 0, "CONTINUOUS restart_type must be 0");
        // 이것을 실패시키는 것: 정상 이름에도 경고하기.
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    // Hancom saves "이전 번호에 이어서 매기기" as restartType="3" (and per page as "1",
    // per section as "2").
    // 이것을 실패시키는 것: 숫자 3 을 0 으로 접기(이전 동작) / 숫자를 해석하지 않고 기본값으로 두기.
    #[test]
    fn extract_line_number_shape_keeps_hancom_restart_numbers() {
        use crate::schema::section::HxLineNumberShape;
        for (wire, want) in [("1", 1), ("2", 2), ("3", 3), ("0", 0)] {
            let mut sec_pr = make_empty_sec_pr();
            sec_pr.line_number_shape = Some(HxLineNumberShape {
                restart_type: wire.to_string(),
                count_by: 1,
                distance: 1417,
                start_number: 1,
            });
            let mut warnings = Vec::new();
            let lns = extract_line_number_shape(&sec_pr, &mut warnings).unwrap();
            assert_eq!(lns.restart_type, want, "restartType={wire}");
            // 이것을 실패시키는 것: 숫자에 경고하기.
            assert!(warnings.is_empty(), "restartType={wire}: {warnings:?}");
        }
    }

    // 이것을 실패시키는 것: 경고 생략 / 빈 문자열 경고 / 대체값 변경 / 숫자에 경고 /
    // 실패값을 1로 읽기 / 원문 공백 제거 / 속성명 변경 / 파싱 전 공백 제거.
    #[test]
    fn extract_line_number_shape_restart_type_values_and_warnings() {
        use crate::decoder::DecodeWarning;
        use crate::schema::section::HxLineNumberShape;

        let cases = [
            ("", 0, false),
            ("PAGE", 1, false),
            ("SECTION", 2, false),
            ("CONTINUOUS", 0, false),
            ("0", 0, false),
            ("1", 1, false),
            ("2", 2, false),
            ("3", 3, false),
            ("4", 4, false),
            ("255", 255, false),
            ("+3", 3, false),
            ("007", 7, false),
            ("page", 0, true),
            (" 3", 0, true),
            ("3.0", 0, true),
            ("-1", 0, true),
            ("256", 0, true),
            ("abc", 0, true),
        ];
        for (wire, want, warns) in cases {
            let mut sec_pr = make_empty_sec_pr();
            sec_pr.line_number_shape = Some(HxLineNumberShape {
                restart_type: wire.to_string(),
                count_by: 1,
                distance: 1417,
                start_number: 1,
            });
            let mut warnings = Vec::new();
            let lns = extract_line_number_shape(&sec_pr, &mut warnings).unwrap();
            assert_eq!(lns.restart_type, want, "restartType={wire:?}");
            if !warns {
                assert!(warnings.is_empty(), "restartType={wire:?}: {warnings:?}");
            } else {
                assert_eq!(warnings.len(), 1, "restartType={wire:?}: {warnings:?}");
                let DecodeWarning::UnknownEnumValue { attribute, raw, fallback } = &warnings[0]
                else {
                    panic!(
                        "restartType={wire:?}: expected UnknownEnumValue, got: {:?}",
                        warnings[0]
                    );
                };
                assert_eq!(*attribute, "hp:lineNumberShape@restartType", "restartType={wire:?}");
                assert_eq!(raw, wire, "restartType={wire:?}");
                assert_eq!(*fallback, "0", "restartType={wire:?}");
            }
        }
    }

    // 이것을 실패시키는 것: 경고 생략 / 대체값 변경 / 실패값을 1로 읽기 / 속성명 변경 / 결과에 전달하지 않는 경고.
    #[test]
    fn unreadable_line_number_restart_type_surfaces_warning_and_reads_zero() {
        use crate::decoder::DecodeWarning;
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <lineNumberShape restartType="page" countBy="5" distance="1000" startNumber="3"/>
                    </secPr>
                    <t>body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let lns = result.line_number_shape.expect("should have line_number_shape");
        assert_eq!(lns.restart_type, 0);
        assert_eq!(lns.count_by, 5);
        assert_eq!(lns.distance.as_i32(), 1000);
        assert_eq!(lns.start_number, 3);
        assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
        let DecodeWarning::UnknownEnumValue { attribute, raw, fallback } = &result.warnings[0]
        else {
            panic!("expected UnknownEnumValue, got: {:?}", result.warnings[0]);
        };
        assert_eq!(*attribute, "hp:lineNumberShape@restartType");
        assert_eq!(raw, "page");
        assert_eq!(*fallback, "0");
    }

    // 이것을 실패시키는 것: 빈 문자열을 파싱 실패로 경고하기.
    #[test]
    fn missing_or_empty_line_number_restart_type_does_not_warn() {
        for element in [
            r#"<lineNumberShape countBy="5" distance="1000" startNumber="3"/>"#,
            r#"<lineNumberShape restartType="" countBy="5" distance="1000" startNumber="3"/>"#,
        ] {
            let xml = format!(
                r#"<sec>
                <p paraPrIDRef="0">
                    <run charPrIDRef="0">
                        <secPr textDirection="HORIZONTAL">{element}</secPr>
                        <t>body</t>
                    </run>
                </p>
            </sec>"#
            );
            let result = parse_section(&xml, 0, &HashMap::new()).unwrap();
            let lns = result.line_number_shape.expect("should have line_number_shape");
            assert_eq!(lns.restart_type, 0, "{element}");
            assert_eq!(lns.count_by, 5, "{element}");
            assert!(result.warnings.is_empty(), "{element}: {:?}", result.warnings);
        }
    }

    // ── PageBorderFillEntry decoding ─────────────────────────────

    #[test]
    fn extract_page_border_fills_from_sec_pr() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <pagePr landscape="WIDELY" width="59528" height="84188">
                            <margin header="4252" footer="4252" gutter="0"
                                    left="8504" right="8504" top="5668" bottom="4252"/>
                        </pagePr>
                        <pageBorderFill type="BOTH" borderFillIDRef="2" textBorder="PAPER" headerInside="1" footerInside="0" fillArea="PAGE">
                            <offset left="500" right="600" top="700" bottom="800"/>
                        </pageBorderFill>
                    </secPr>
                    <t>body</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let fills = result.page_border_fills.expect("should have page_border_fills");
        assert_eq!(fills.len(), 1);
        assert_eq!(fills[0].apply_type, "BOTH");
        assert_eq!(fills[0].border_fill_id, 2);
        assert!(fills[0].header_inside, "headerInside=1 must be true");
        assert!(!fills[0].footer_inside, "footerInside=0 must be false");
        assert_eq!(fills[0].fill_area, "PAGE");
        assert_eq!(fills[0].offset[0].as_i32(), 500); // left
    }

    #[test]
    fn empty_page_border_fills_gives_none() {
        let sec_pr = make_empty_sec_pr();
        assert!(extract_page_border_fills(&sec_pr).is_none(), "empty list must give None");
    }

    // ── Landscape decoding (reversed semantics) ──────────────────

    #[test]
    fn narrowly_decodes_as_landscape_true() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <pagePr landscape="NARROWLY" width="59528" height="84188">
                            <margin header="0" footer="0" gutter="0" left="0" right="0" top="0" bottom="0"/>
                        </pagePr>
                    </secPr>
                    <t>landscape</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let ps = result.page_settings.unwrap();
        assert!(ps.landscape, "NARROWLY must decode as landscape=true");
    }

    #[test]
    fn widely_decodes_as_landscape_false() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <pagePr landscape="WIDELY" width="59528" height="84188">
                            <margin header="0" footer="0" gutter="0" left="0" right="0" top="0" bottom="0"/>
                        </pagePr>
                    </secPr>
                    <t>portrait</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let ps = result.page_settings.unwrap();
        assert!(!ps.landscape, "WIDELY must decode as landscape=false");
    }

    // ── Gutter type decoding ─────────────────────────────────────

    #[test]
    fn gutter_type_left_right_decodes() {
        use hwpforge_foundation::GutterType;
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <pagePr landscape="WIDELY" width="59528" height="84188" gutterType="LEFT_RIGHT">
                            <margin header="0" footer="0" gutter="0" left="0" right="0" top="0" bottom="0"/>
                        </pagePr>
                    </secPr>
                    <t>gutter</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let ps = result.page_settings.unwrap();
        assert_eq!(ps.gutter_type, GutterType::LeftRight);
    }

    #[test]
    fn gutter_type_top_only_decodes() {
        use hwpforge_foundation::GutterType;
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <pagePr landscape="WIDELY" width="59528" height="84188" gutterType="TOP_ONLY">
                            <margin header="0" footer="0" gutter="0" left="0" right="0" top="0" bottom="0"/>
                        </pagePr>
                    </secPr>
                    <t>gutter</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let ps = result.page_settings.unwrap();
        assert_eq!(ps.gutter_type, GutterType::TopOnly);
    }

    #[test]
    fn gutter_type_top_bottom_decodes() {
        use hwpforge_foundation::GutterType;
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="HORIZONTAL">
                        <pagePr landscape="WIDELY" width="59528" height="84188" gutterType="TOP_BOTTOM">
                            <margin header="0" footer="0" gutter="0" left="0" right="0" top="0" bottom="0"/>
                        </pagePr>
                    </secPr>
                    <t>gutter</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let ps = result.page_settings.unwrap();
        assert_eq!(ps.gutter_type, GutterType::TopBottom);
    }

    // ── Sublist nesting depth limit ──────────────────────────────

    #[test]
    fn sublist_nesting_depth_exceeded_returns_error() {
        use crate::schema::section::{HxParagraph, HxSubList};
        let sub_list = HxSubList {
            id: String::new(),
            text_direction: "HORIZONTAL".to_string(),
            line_wrap: "BREAK".to_string(),
            vert_align: "TOP".to_string(),
            link_list_id_ref: 0,
            link_list_next_id_ref: 0,
            text_width: 0,
            text_height: 0,
            has_text_ref: 0,
            has_num_ref: 0,
            paragraphs: vec![HxParagraph::default()],
            has_stray_content: false,
        };
        let err = decode_sublist_paragraphs(&sub_list, MAX_NESTING_DEPTH, &mut DecodeCtx::new(0))
            .unwrap_err();
        match &err {
            crate::error::HwpxError::InvalidStructure { detail } => {
                assert!(detail.contains("nesting depth"), "error must mention nesting depth");
            }
            _ => panic!("expected InvalidStructure, got: {err:?}"),
        }
    }

    // ── Bookmark (Point) decoding ────────────────────────────────

    #[test]
    fn parse_bookmark_point_ctrl() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <bookmark name="bk1"/>
                    </ctrl>
                    <t>text</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let bm_run = result.paragraphs[0]
            .runs
            .iter()
            .find(|r| r.content.is_control())
            .expect("expected bookmark control run");
        match &bm_run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                hwpforge_core::Control::Bookmark { name, bookmark_type } => {
                    assert_eq!(name, "bk1");
                    assert_eq!(*bookmark_type, hwpforge_foundation::BookmarkType::Point);
                }
                other => panic!("expected Bookmark, got {other:?}"),
            },
            _ => panic!("expected Control"),
        }
    }

    // ── IndexMark decoding ───────────────────────────────────────

    #[test]
    fn parse_indexmark_ctrl() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <ctrl>
                        <indexmark>
                            <firstKey>주항목</firstKey>
                            <secondKey>부항목</secondKey>
                        </indexmark>
                    </ctrl>
                    <t>text</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        let im_run = result.paragraphs[0]
            .runs
            .iter()
            .find(|r| r.content.is_control())
            .expect("expected indexmark control run");
        match &im_run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                hwpforge_core::Control::IndexMark { primary, secondary } => {
                    assert_eq!(primary, "주항목");
                    assert_eq!(secondary.as_deref(), Some("부항목"));
                }
                other => panic!("expected IndexMark, got {other:?}"),
            },
            _ => panic!("expected Control"),
        }
    }

    // ── text_direction decoding ──────────────────────────────────

    #[test]
    fn vertical_text_direction_decodes() {
        let xml = r#"<sec>
            <p paraPrIDRef="0">
                <run charPrIDRef="0">
                    <secPr textDirection="VERTICAL">
                        <pagePr landscape="WIDELY" width="59528" height="84188">
                            <margin header="0" footer="0" gutter="0" left="0" right="0" top="0" bottom="0"/>
                        </pagePr>
                    </secPr>
                    <t>세로</t>
                </run>
            </p>
        </sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).unwrap();
        assert_eq!(result.text_direction, TextDirection::Vertical);
    }

    // ── Caption decoding ─────────────────────────────────────────

    #[test]
    fn convert_hx_caption_left_side() {
        use crate::schema::section::{HxCaption, HxSubList};
        let hx = HxCaption {
            side: "LEFT".to_string(),
            full_sz: 0,
            width: 5000,
            gap: 850,
            last_width: 10000,
            sub_list: HxSubList {
                id: String::new(),
                text_direction: "HORIZONTAL".to_string(),
                line_wrap: "BREAK".to_string(),
                vert_align: "TOP".to_string(),
                link_list_id_ref: 0,
                link_list_next_id_ref: 0,
                text_width: 0,
                text_height: 0,
                has_text_ref: 0,
                has_num_ref: 0,
                paragraphs: vec![],
                has_stray_content: false,
            },
        };
        let caption = convert_hx_caption(&hx, None, 0, &mut DecodeCtx::new(0)).unwrap();
        use hwpforge_core::caption::CaptionSide;
        assert_eq!(caption.side, CaptionSide::Left);
        assert_eq!(caption.width.unwrap().as_i32(), 5000);
        assert_eq!(caption.gap.as_i32(), 850);
    }

    #[test]
    fn convert_hx_caption_right_side() {
        use crate::schema::section::{HxCaption, HxSubList};
        let hx = HxCaption {
            side: "RIGHT".to_string(),
            full_sz: 0,
            width: 0, // zero width → None
            gap: 0,
            last_width: 0,
            sub_list: HxSubList {
                id: String::new(),
                text_direction: "HORIZONTAL".to_string(),
                line_wrap: "BREAK".to_string(),
                vert_align: "TOP".to_string(),
                link_list_id_ref: 0,
                link_list_next_id_ref: 0,
                text_width: 0,
                text_height: 0,
                has_text_ref: 0,
                has_num_ref: 0,
                paragraphs: vec![],
                has_stray_content: false,
            },
        };
        let caption = convert_hx_caption(&hx, None, 0, &mut DecodeCtx::new(0)).unwrap();
        use hwpforge_core::caption::CaptionSide;
        assert_eq!(caption.side, CaptionSide::Right);
        assert!(caption.width.is_none(), "zero width must decode as None");
    }

    #[test]
    fn convert_hx_caption_top_and_bottom() {
        use crate::schema::section::{HxCaption, HxSubList};
        use hwpforge_core::caption::CaptionSide;

        let make_caption = |side: &str| HxCaption {
            side: side.to_string(),
            full_sz: 0,
            width: 0,
            gap: 0,
            last_width: 0,
            sub_list: HxSubList {
                id: String::new(),
                text_direction: "HORIZONTAL".to_string(),
                line_wrap: "BREAK".to_string(),
                vert_align: "TOP".to_string(),
                link_list_id_ref: 0,
                link_list_next_id_ref: 0,
                text_width: 0,
                text_height: 0,
                has_text_ref: 0,
                has_num_ref: 0,
                paragraphs: vec![],
                has_stray_content: false,
            },
        };

        let top =
            convert_hx_caption(&make_caption("TOP"), None, 0, &mut DecodeCtx::new(0)).unwrap();
        assert_eq!(top.side, CaptionSide::Top);

        let bottom =
            convert_hx_caption(&make_caption("BOTTOM"), None, 0, &mut DecodeCtx::new(0)).unwrap();
        assert_eq!(bottom.side, CaptionSide::Bottom);
    }

    // ── Equation decoding ────────────────────────────────────────

    #[test]
    fn parse_equation_from_schema() {
        use crate::schema::section::{HxEquation, HxScript, HxTableSz};
        use hwpforge_foundation::CharShapeIndex;
        let hx = HxEquation {
            sz: Some(HxTableSz {
                width: 10000,
                width_rel_to: "ABSOLUTE".to_string(),
                height: 5000,
                height_rel_to: "ABSOLUTE".to_string(),
                protect: 0,
            }),
            base_line: 80,
            text_color: "#000000".to_string(),
            font: "HCR Batang".to_string(),
            script: Some(HxScript { text: "{x} over {y}".to_string() }),
            ..Default::default()
        };
        let run = decode_equation(&hx, CharShapeIndex::new(0)).unwrap();
        match &run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                hwpforge_core::Control::Equation {
                    script, width, height, base_line, font, ..
                } => {
                    assert_eq!(script, "{x} over {y}");
                    assert_eq!(width.as_i32(), 10000);
                    assert_eq!(height.as_i32(), 5000);
                    assert_eq!(*base_line, 80);
                    assert_eq!(font, "HCR Batang");
                }
                other => panic!("expected Equation, got {other:?}"),
            },
            _ => panic!("expected Control"),
        }
    }

    // 이것을 실패시키는 것: `decode_equation` 에서 `clean_font_name` 을 빼는 것 — 수식
    // 글꼴이 인코드 때와 다르게 읽혀 편집 전 무변경 왕복 검사가 거부한다.
    #[test]
    fn decode_equation_reads_the_font_name_cleaned() {
        use crate::schema::section::HxEquation;
        use hwpforge_foundation::CharShapeIndex;
        let hx = HxEquation { font: " HancomEQN\n".to_string(), ..Default::default() };
        let run = decode_equation(&hx, CharShapeIndex::new(0)).unwrap();
        match &run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                hwpforge_core::Control::Equation { font, .. } => assert_eq!(font, "HancomEQN"),
                _ => panic!("expected Equation"),
            },
            _ => panic!("expected Control"),
        }
    }

    #[test]
    fn decode_equation_no_sz_uses_zero() {
        use crate::schema::section::HxEquation;
        use hwpforge_foundation::CharShapeIndex;
        let hx = HxEquation {
            sz: None,
            base_line: 0,
            text_color: "#000000".to_string(),
            font: "".to_string(),
            script: None,
            ..Default::default()
        };
        let run = decode_equation(&hx, CharShapeIndex::new(0)).unwrap();
        match &run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                hwpforge_core::Control::Equation { width, height, script, .. } => {
                    assert_eq!(width.as_i32(), 0);
                    assert_eq!(height.as_i32(), 0);
                    assert_eq!(script, "");
                }
                _ => panic!("expected Equation"),
            },
            _ => panic!("expected Control"),
        }
    }
}

// ── ws-only `<hp:t>` 보존 테스트: 섹션 파싱·와이어 맵 경로 (스캐너 단위 테스트는 `wire_xml`) ──

#[cfg(test)]
mod ws_preserve_tests {
    use super::*;
    use crate::wire_xml::prepare_body_text_for_serde;

    // 이것을 실패시키는 것: 본문 CRLF 보호 생략.
    #[test]
    fn raw_crlf_master_page_keeps_two_line_ends() {
        let xml = "<masterPage><subList><p><run><t>a\r\nb</t></run><linesegarray><lineseg textpos='0'/><lineseg textpos='2'/><lineseg textpos='3'/></linesegarray></p></subList></masterPage>";
        let (master, warnings) = parse_master_page(xml, 0, 0, &HashMap::new()).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(master.paragraphs[0].text_content(), "a\n\nb");
        assert_eq!(
            master.paragraphs[0]
                .layout_cache
                .as_ref()
                .unwrap()
                .lines
                .iter()
                .map(|line| line.textpos)
                .collect::<Vec<_>>(),
            [0, 2, 3]
        );
    }

    // 이것을 실패시키는 것: 본문 CRLF 보호 생략.
    #[test]
    fn raw_crlf_field_spans_keep_following_wire_position() {
        // The hyperlink folds its display into a control; the incomplete memo
        // keeps ordinary anchor runs and its annotation instead.
        for (kind, annotation, position) in [
            ("HYPERLINK", "", 2),
            ("MEMO", "<subList><p><run><t>a\r\nb</t></run></p></subList>", 6),
        ] {
            // Wire offset 22 = 가(1) + fieldBegin(8) + a/CR/LF/b(4) + fieldEnd(8) + 나(1).
            let xml = format!("<sec><p><run><t>가</t><ctrl><fieldBegin id='1' type='{kind}'>{annotation}</fieldBegin></ctrl><t>a\r\nb</t><ctrl><fieldEnd beginIDRef='1'/></ctrl><t>나다</t></run><linesegarray><lineseg textpos='0'/><lineseg textpos='22'/></linesegarray></p></sec>");
            let result = parse_section(&xml, 0, &HashMap::new()).unwrap();
            assert!(result.warnings.is_empty(), "{:?}", result.warnings);
            let para = &result.paragraphs[0];
            assert_eq!(para.layout_cache.as_ref().unwrap().lines[1].textpos, position);
            // 이것을 실패시키는 것: 표시 글/anchor/annotation 중 한 경로의 줄 끝만 잃기.
            let controls: Vec<_> =
                para.runs.iter().filter_map(|run| run.content.as_control()).collect();
            if kind == "HYPERLINK" {
                let text = controls
                    .iter()
                    .find_map(|control| match control {
                        Control::Hyperlink { text, .. } => Some(text.as_str()),
                        _ => None,
                    })
                    .expect("hyperlink display text");
                assert_eq!(text, "a\n\nb", "{kind}");
            } else {
                let anchor: Vec<_> =
                    para.runs.iter().filter_map(|run| run.content.as_text()).collect();
                assert_eq!(anchor, ["가", "a\n\nb", "나다"], "{kind}");
                let annotation = controls
                    .iter()
                    .find_map(|control| match control {
                        Control::FieldBoundary {
                            boundary: hwpforge_core::control::FieldBoundary::Start(start),
                        } => start.annotation.as_ref(),
                        _ => None,
                    })
                    .expect("memo annotation");
                assert_eq!(annotation[0].text_content(), "a\n\nb", "{kind}");
            }
        }
    }

    // 이것을 실패시키는 것: 원문 U+E000 삭제, q 접두사의 공백 보호 누락,
    // ledger에서 이스케이프 표식 집계, 또는 바탕쪽의 공백 전처리 생략.
    #[test]
    fn source_marks_and_namespace_aliases_keep_text_ledger_and_master_page() {
        for (body, expected) in
            [("&#xE000; <q:fwSpace/>끝", "\u{E000} \u{1f}끝"), ("  <q:fwSpace/>끝", "  \u{1f}끝")]
        {
            let para = format!(
                "<q:p><q:run><q:t>{body}</q:t></q:run><q:linesegarray><q:lineseg textpos='0'/><q:lineseg textpos='2'/><q:lineseg textpos='4'/></q:linesegarray></q:p>"
            );
            let ns = "xmlns:q='http://www.hancom.co.kr/hwpml/2011/paragraph'";
            let raw = format!("<q:p {ns}><q:run><q:t>{body}</q:t></q:run></q:p>");
            let marked = prepare_body_text_for_serde(&raw).unwrap();
            let hx: HxParagraph = crate::decoder::xml_from_str(&marked).unwrap();
            let (map, _) = build_paragraph_wire_map(&hx).unwrap();
            assert_eq!((map.wire_end(), map.core_end()), (4, 4));
            let result =
                parse_section(&format!("<sec {ns}>{para}</sec>"), 0, &HashMap::new()).unwrap();
            assert!(result.warnings.is_empty(), "{:?}", result.warnings);
            let p = &result.paragraphs[0];
            assert_eq!(p.text_content(), expected);
            assert_eq!(
                p.layout_cache
                    .as_ref()
                    .unwrap()
                    .lines
                    .iter()
                    .map(|l| l.textpos)
                    .collect::<Vec<_>>(),
                [0, 2, 4]
            );
            let (master, warnings) = parse_master_page(
                &format!("<masterPage {ns}><q:subList>{para}</q:subList></masterPage>"),
                0,
                0,
                &HashMap::new(),
            )
            .unwrap();
            assert!(warnings.is_empty(), "{warnings:?}");
            assert_eq!(master.paragraphs[0], *p);
        }
    }

    // 이것을 실패시키는 것: 섹션/바탕쪽 전처리의 네임스페이스 오류 무시.
    #[test]
    fn namespace_scan_errors_name_the_section_or_master_part() {
        let invalid = "xmlns:q='urn:&unknown;'";
        let section =
            parse_section(&format!("<q:sec {invalid}/>"), 2, &HashMap::new()).unwrap_err();
        assert!(
            matches!(section, HwpxError::XmlParse { file, .. } if file == "Contents/section2.xml")
        );
        let master =
            parse_master_page(&format!("<q:masterPage {invalid}/>"), 2, 3, &HashMap::new())
                .unwrap_err();
        assert!(
            matches!(master, HwpxError::XmlParse { file, .. } if file == "Contents/masterpage3.xml")
        );
    }

    // 이것을 실패시키는 것: 선두·중간·꼬리 중 한 구간이라도 보호하지 않기,
    // 또는 CDATA 공백을 무시하거나 ledger 에서 표식을 글자로 세기.
    // Expected wire lengths come from the source fixture, never the parsed tree.
    #[test]
    // 이것을 실패시키는 것: HxText::text의 CR 1:1 정규화 제거.
    fn mixed_spaces_keep_core_text_and_independent_wire_lengths() {
        for (body, text, wire_len) in [
            ("  <hp:fwSpace/>작계훈련", "  \u{1f}작계훈련", 7),
            ("□<hp:fwSpace/> ", "□\u{1f} ", 3),
            (" <hp:fwSpace/>  <hp:tab/>   <hp:lineBreak/> ", " \u{1f}  \t   \n ", 17),
            ("&#32;<hp:nbSpace/>&#x20;<hp:fwSpace/>&#13;", " \u{a0} \u{1f}\n", 5),
            ("\n \t<hp:fwSpace/>\n \t", "\n \t\u{1f}\n \t", 7),
            ("<![CDATA[ ]]><hp:fwSpace/><![CDATA[ ]]>", " \u{1f} ", 3),
            (" <![CDATA[ ]]> <!--x--><?pi x?><hp:fwSpace/> <![CDATA[끝]]>", "   \u{1f} 끝", 6),
            (" <hp:markpenBegin/> <hp:markpenEnd/> ", "   ", 3),
        ] {
            let raw = format!("<hp:p><hp:run><hp:t>{body}</hp:t></hp:run></hp:p>");
            let marked = prepare_body_text_for_serde(&raw).unwrap();
            let hx: HxParagraph = crate::decoder::xml_from_str(&marked).expect("parse");
            let (map, _) = build_paragraph_wire_map(&hx).expect("map");
            assert_eq!(map.wire_end(), wire_len, "{body}");
            assert_eq!(map.core_end(), text.encode_utf16().count() as u32, "{body}");
            assert_eq!(run_texts(&format!("<sec>{raw}</sec>")).concat(), text, "{body}");
        }
    }

    // 이것을 실패시키는 것: ledger 에서 표식 제거를 빼거나 줄 경계 기록을 생략하기.
    // The bookmark is at wire 15 / Core 8 (tab takes eight wire units).
    #[test]
    fn mixed_spaces_keep_cache_positions_and_zero_token_boundaries() {
        let raw = r#"<sec><p><run><t>  <fwSpace/> <tab/>  끝</t><ctrl><bookmark name="b"/></ctrl><t>뒤</t></run><linesegarray><lineseg textpos="0"/><lineseg textpos="15"/><lineseg textpos="23"/></linesegarray></p></sec>"#;
        let result = parse_section(raw, 0, &HashMap::new()).expect("parse");
        assert!(result.warnings.is_empty(), "{:?}", result.warnings);
        let cache = result.paragraphs[0].layout_cache.as_ref().expect("cache");
        assert_eq!(cache.lines.iter().map(|l| l.textpos).collect::<Vec<_>>(), [0, 8, 8]);
        use hwpforge_core::layout::{LineBoundary, WireTokenKind};
        assert_eq!(cache.lines[1].boundary, None);
        assert_eq!(
            cache.lines[2].boundary,
            Some(LineBoundary::new(vec![WireTokenKind::Bookmark], None))
        );
    }

    #[test]
    fn ws_only_run_survives_section_parse() {
        // 공백 전용 run 이 파싱 후에도 살아남아야 한다
        // (종전: quick-xml de 가 무음 드롭 — 서식 run 사이 공백 소실).
        let xml = r#"<sec><p paraPrIDRef="0"><run charPrIDRef="1"><t>가</t></run><run charPrIDRef="0"><t> </t></run><run charPrIDRef="2"><t>나</t></run></p></sec>"#;
        let result = parse_section(xml, 0, &HashMap::new()).expect("parse");
        let para = &result.paragraphs[0];
        let texts: Vec<_> = para
            .runs
            .iter()
            .filter_map(|r| r.content.plain_text().map(|c| c.into_owned()))
            .collect();
        assert_eq!(texts, vec!["가", " ", "나"], "whitespace-only run must survive");
    }

    fn run_texts(xml: &str) -> Vec<String> {
        let result = parse_section(xml, 0, &HashMap::new()).expect("parse");
        result.paragraphs[0]
            .runs
            .iter()
            .filter_map(|r| r.content.plain_text().map(|c| c.into_owned()))
            .collect()
    }

    // quick-xml 0.42 writes a lone CR in text as `&#13;`, so a run holding only a
    // CR now reaches the decoder as a character reference.
    // 이것을 실패시키는 것: 판정을 literal 공백만으로 되돌리는 것(`&#13;` run 이 사라짐).
    #[test]
    // 이것을 실패시키는 것: HxText::text의 CR 1:1 정규화 제거.
    fn a_run_of_whitespace_character_references_survives() {
        for (wire, want) in [
            ("&#13;", "\n"),
            ("&#10;", "\n"),
            ("&#9;", "\t"),
            ("&#32;", " "),
            ("&#xD;", "\n"),
            ("&#x0d;", "\n"),
            ("&#x20;&#13; ", " \n "),
        ] {
            let xml = format!(
                r#"<sec><p paraPrIDRef="0"><run charPrIDRef="0"><t>가</t></run><run charPrIDRef="0"><t>{wire}</t></run><run charPrIDRef="0"><t>나</t></run></p></sec>"#
            );
            assert_eq!(run_texts(&xml), vec!["가", want, "나"], "{wire}");
        }
    }

    // 이것을 실패시키는 것: 와이어 맵이 sentinel 까지 세는 것 — `&#13;` run 이 1 이 아니라
    // 2 로 잡혀 줄 조판 캐시 좌표가 한 칸 밀린다(캐시 fail-closed 로 소실).
    #[test]
    fn the_wire_map_does_not_count_the_ws_sentinel() {
        for wire in [" ", "&#13;"] {
            let xml = prepare_body_text_for_serde(&format!(
                r#"<hp:p paraPrIDRef="0"><hp:run charPrIDRef="0"><hp:t>가</hp:t></hp:run><hp:run charPrIDRef="0"><hp:t>{wire}</hp:t></hp:run></hp:p>"#
            ))
            .unwrap()
            .into_owned();
            let hx: HxParagraph = crate::decoder::xml_from_str(&xml).expect("parse");
            let (map, _) = build_paragraph_wire_map(&hx).expect("map");
            assert_eq!((map.wire_end(), map.core_end()), (2, 2), "{wire}");
        }
    }

    // Inside a run-local field the body text is a zero-Core span `(n,0)`, which
    // the length check cannot see; a miscounted `n` would shift every later
    // textpos silently. A one-unit `&#13;` body must map like a one-unit `x`.
    // 이것을 실패시키는 것: 와이어 맵에서 `PreservedText::as_str` 을 빼는 것 — `&#13;` 가 2 로
    // 세어져 뒤 줄의 Core 좌표가 `x` 판과 달라진다.
    #[test]
    fn a_field_body_of_whitespace_references_maps_like_one_character() {
        let core_textpos = |body: &str| {
            let xml = format!(
                r#"<sec><p paraPrIDRef="0"><run charPrIDRef="0"><t>가</t><ctrl><fieldBegin id="1" type="HYPERLINK" name="" editable="0" dirty="0"><parameters cnt="1" name=""><stringParam name="Command">https://example.com;1;0;0;</stringParam></parameters></fieldBegin></ctrl><t>{body}</t><ctrl><fieldEnd beginIDRef="1"/></ctrl><t>나다</t></run><linesegarray><lineseg textpos="0" vertpos="0" vertsize="1000"/><lineseg textpos="19" vertpos="1600" vertsize="1000"/></linesegarray></p></sec>"#
            );
            let result = parse_section(&xml, 0, &HashMap::new()).expect("parse");
            assert!(result.warnings.is_empty(), "{body}: {:?}", result.warnings);
            let cache = result.paragraphs[0].layout_cache.as_ref().expect("cache kept");
            cache.lines[1].textpos
        };
        assert_eq!(core_textpos("&#13;"), core_textpos("x"));
    }
}

#[cfg(test)]
mod loss_evidence_tests {
    use super::*;
    // 이것을 실패시키는 것: 같은 kind/인덱스라도 재시도의 다른 원본 객체 근거를 첫 경고에 남김.
    #[test]
    fn retry_restores_the_original_warning_evidence() {
        use crate::decoder::preserved_loss::{LossCause, LossLocation};
        let original = "<sec><p><run><rect/><rect/></run></p></sec>";
        let (_, source) = crate::decoder::source_map::SourceRecorder::read(original).unwrap();
        let mut ctx = DecodeCtx::for_section(0, "Contents/section0.xml");
        ctx.source = source;
        ctx.source_node = 4;
        ctx.preserved_loss(LossCause::DrawnExtentOnly, "first object");
        let warnings = ctx.warnings.split_off(0);
        let first = ctx.take_losses(0);
        ctx.source_node = 5;
        ctx.preserved_loss(LossCause::DrawnExtentOnly, "retried object");
        ctx.warnings = warnings;
        ctx.restore_losses(0, first);
        let evidence = ctx.take_losses(0);
        let LossLocation::Body { span, .. } = &evidence[0].location else { panic!() };
        assert_eq!(&original[span.clone()], "<rect/>");
        assert_eq!(span.start, original.find("<rect/>").unwrap());
        assert_eq!(evidence.len(), 1);
        assert_eq!(evidence[0].warning, 0);
    }
}

#[cfg(test)]
mod image_reference_tests {
    use super::DecodeCtx;

    // 이것을 실패시키는 것: image_key 의 빈 참조 거르기 삭제.
    #[test]
    fn empty_references_are_not_reported() {
        let mut ctx = DecodeCtx::new(0);
        assert_eq!(ctx.image_key(""), "BinData/");
        assert!(ctx.image_references.is_empty());
    }
}
