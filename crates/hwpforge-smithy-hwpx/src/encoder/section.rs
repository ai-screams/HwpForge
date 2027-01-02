//! Encodes a Core [`Section`] into HWPX section XML.
//!
//! This is the reverse of [`crate::decoder::section`]: it converts Core types
//! (`Section`, `Paragraph`, `Run`, `Table`, `Image`) into schema types
//! (`HxSection`, `HxParagraph`, `HxRun`, etc.), serializes them with
//! `quick_xml::se::to_string`, and wraps the result in an xmlns-qualified
//! `<hs:sec>` root element.
//!
//! # SecPr Injection
//!
//! HWPX encodes page settings (`<hp:secPr>`) inside the **first run** of
//! the **first paragraph**, not at the section level. This module reproduces
//! that quirk so the output is compatible with the Hancom HWP editor.
//!
//! # Module Layout
//!
//! This file holds the encode pipeline (`encode_section` → `build_section`
//! → `build_paragraph` → `build_runs`), shared utilities
//! (`next_marker`, `generate_instid`, `build_hx_caption`,
//! `encode_paragraphs_to_sublist`), and the root tests module. Per-family
//! run/control builders live in submodules (`mod X;` + `use super::*;` +
//! `pub(super) fn` — re-imported below so call sites and tests stay
//! unchanged):
//!
//! | module          | family                                            |
//! |-----------------|---------------------------------------------------|
//! | `table`         | `<hp:tbl>` grid/cell builders                     |
//! | `field`         | hyperlink / bookmark / ClickHere / SUMMERY / path / autonum / cross-ref |
//! | `section_pr`    | `<hp:secPr>` / `<hp:colPr>` build + enrichment    |
//! | `header_footer` | header/footer, masterpage refs, page-number inject|
//! | `memo`          | memo run/sublist builders                         |
//! | `picture`       | paragraph-inline `<hp:pic>`                       |
//! | `chart`         | run-level embedded-chart `<hp:switch>`            |
//! | `typography`    | dutmal (덧말) / compose (글자겹침)                |
//! | `equation`      | `<hp:equation>`                                   |
//!
//! Adding a new control family = new file + `mod` line + re-import. Keep
//! cross-family code paths routed through this root (no family→family
//! imports) so the dependency direction stays one-way.

mod chart;
pub(crate) use chart::chart_placement_is_what_the_writer_stores;
mod equation;
mod field;
pub(crate) use field::{
    build_clickhere_payload_xml, ref_content_type_wire_code, ref_type_wire_code,
};
mod header_footer;
mod memo;
mod picture;
mod section_pr;
mod table;
pub(crate) mod traversal;
mod typography;

use hwpforge_core::caption::{Caption, CaptionSide};
use hwpforge_core::column::{ColumnLayoutMode, ColumnSettings, ColumnType};
use hwpforge_core::control::{Control, DutmalAlign, DutmalPosition, NewNumberKind};
use hwpforge_core::image::Image;
use hwpforge_core::paragraph::Paragraph;
use hwpforge_core::placement::ObjectPlacement;
use hwpforge_core::run::{Run, RunContent};
use hwpforge_core::section::Section;
use hwpforge_core::table::{
    Table, TableCell, TableMargin, TablePageBreak, TableRow, TableVerticalAlign,
};
use hwpforge_core::PageSettings;

use crate::encoder::package::XMLNS_DECLS;
use crate::error::{HwpxError, HwpxResult};
use crate::inline_text::{
    build_inline_text_element_xml, build_text_element_xml, requires_inline_text_markup,
};
use hwpforge_foundation::{BookmarkType, DropCapStyle, HwpUnit, TextDirection};

use crate::schema::section::{
    HxAutoNum, HxAutoNumFormat, HxBookmark, HxCaption, HxCellAddr, HxCellSpan, HxCellSz,
    HxCellZone, HxCellZoneList, HxChart, HxCompose, HxComposeCharPr, HxCtrl, HxDutmal, HxEquation,
    HxFlip, HxFootNote, HxImg, HxImgClip, HxImgDim, HxImgRect, HxIndexMark, HxLineSeg,
    HxLineSegArray, HxMatrix, HxNewNum, HxOffset, HxPageHiding, HxPageMargin, HxPagePr,
    HxParagraph, HxPic, HxPoint, HxRenderingInfo, HxRotationInfo, HxRun, HxRunCase, HxRunSwitch,
    HxScript, HxSecPr, HxSection, HxShapeComment, HxSizeAttr, HxSubList, HxTable, HxTableCell,
    HxTableMargin, HxTablePos, HxTableRow, HxTableSz, HxText, HxTitleMark,
};

use super::EncodeOptions;

use self::chart::{build_embedded_chart_run_xml, encode_chart_switch};
use self::equation::encode_equation_to_hx;
#[cfg(test)]
use self::field::clickhere_command_string;
use self::field::{
    build_auto_number_run_xml, build_autonum_run_xml, build_bookmark_span_end_run_xml,
    build_bookmark_span_start_run_xml, build_crossref_run_xml, build_field_boundary_xml,
    build_field_run_xml, build_hyperlink_run_xml, build_path_field_run_xml_raw,
    build_summary_run_xml_raw, unix_to_ymdhms,
};
#[cfg(test)]
use self::header_footer::find_ctrl_injection_point;
use self::header_footer::{
    build_masterpage_entries, build_masterpage_refs, inject_header_footer_pagenum,
};
use self::memo::{build_memo_anchor_xml, build_memo_run_xml, encode_memo_sublist};
pub(crate) use self::picture::build_picture;
#[cfg(test)]
use self::section_pr::show_mode_to_hwpx;
use self::section_pr::{build_sec_pr, enrich_sec_pr};
use self::table::build_table;
pub(crate) use self::table::table_default_placement;
use self::typography::{encode_compose_to_hx, encode_dutmal_to_hx};
use super::chart::generate_chart_xml;
use super::escape_xml;

/// Shared nonce counter for all marker-based placeholder runs.
///
/// Using a single module-level counter prevents duplicate marker strings
/// even when multiple Control variants are encoded in the same document.
static MARKER_NONCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Per-process random token carried by every marker from [`next_marker`].
///
/// The counter alone is predictable (`__HWPTXT_1_4__` in a fresh process), so
/// user text could spell a marker the encoder is about to issue and receive
/// its replacement. A random 64-bit salt makes that collision impractical and
/// gives [`apply_run_xml_replacements`] one token to search for when it checks
/// that no marker survived. Markers never reach the output, so the salt does
/// not make encoding nondeterministic.
fn marker_salt() -> &'static str {
    static SALT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SALT.get_or_init(|| {
        use std::hash::BuildHasher as _;
        let n = std::collections::hash_map::RandomState::new().hash_one(std::process::id());
        format!("{n:016x}")
    })
}

/// Returns a unique marker string for placeholder run injection.
fn next_marker(prefix: &str, field_id: usize) -> String {
    let nonce = MARKER_NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("__{prefix}_{salt}x{nonce}_{field_id}__", salt = marker_salt())
}

fn encode_table_page_break(value: TablePageBreak) -> &'static str {
    match value {
        TablePageBreak::Cell => "CELL",
        TablePageBreak::Table => "TABLE",
        TablePageBreak::None => "NONE",
    }
}

fn encode_table_vertical_align(value: TableVerticalAlign) -> &'static str {
    match value {
        TableVerticalAlign::Top => "TOP",
        TableVerticalAlign::Center => "CENTER",
        TableVerticalAlign::Bottom => "BOTTOM",
    }
}

fn encode_table_margin(value: TableMargin) -> HxTableMargin {
    HxTableMargin {
        left: value.left.as_i32(),
        right: value.right.as_i32(),
        top: value.top.as_i32(),
        bottom: value.bottom.as_i32(),
    }
}

/// Result of encoding a section, including chart and masterpage entries for ZIP packaging.
#[derive(Debug)]
pub(crate) struct SectionEncodeResult {
    /// The section XML string.
    pub xml: String,
    /// 인코드 경고 (캐시 드롭 등).
    #[cfg(test)]
    pub warnings: Vec<super::EncodeWarning>,
    /// With [`super::EncodeOptions::mark_dropped_caches`]: the warning of
    /// each marked cache, by the marker's ordinal.
    pub dropped_caches: Vec<super::EncodeWarning>,
    /// Chart entries: (ZIP path, OOXML chart XML content).
    #[cfg(test)]
    pub charts: Vec<(String, String)>,
    /// Master page entries: (ZIP path, masterpage XML content).
    pub master_pages: Vec<(String, String)>,
    /// Embedded-chart OLE blob entries: (item id, raw OLE2 bytes).
    ///
    /// Each entry produces a `BinData/{item_id}.ole` file in the ZIP and a
    /// matching `<opf:item id="{item_id}" href="BinData/{item_id}.ole"
    /// media-type="application/ole" isEmbeded="0"/>` line in `content.hpf`.
    /// Populated by [`Control::EmbeddedChart`] (HWP5 chart carry).
    #[cfg(test)]
    pub embedded_oles: Vec<(String, Vec<u8>)>,
}

/// Encodes a Core [`Section`] into a complete HWPX section XML string.
///
/// The returned string is a well-formed XML document with `<?xml ...?>`
/// declaration and an `<hs:sec>` root element carrying all required
/// namespace declarations.
///
/// `_section_index` is reserved for future use (e.g. error messages) but
/// currently unused.
///
/// # Errors
///
/// Returns [`HwpxError::XmlSerialize`] if quick-xml serialization fails.
/// Core validation enforces the semantic nesting limit before encoding.
/// 인코드 경고 sink + 현재 문단 경로 (디코더 `DecodeCtx` 대칭).
/// One context per document, shared by every body and nested encoder.
/// Part/path scopes change; asset collections and allocators never reset.
pub(crate) struct DocumentEncodeContext<'a> {
    _store_lifetime: std::marker::PhantomData<&'a crate::HwpxStyleStore>,
    pub(super) font_projection: Option<crate::font_placement::Projection>,
    pub(super) paragraph_mark_projection: Option<crate::word_paragraph_mark::Projection>,
    projection_path: Vec<crate::PathSeg>,
    pub(super) table_projection: Option<crate::word_table_border_space::Projection>,
    pub(super) table_spacing_changed: bool,
    pub(super) spacing_changed: bool,
    pub(super) suppress_spacing_cache: bool,
    pub(super) list_ledger: Option<super::list_numbering::ListLedger>,
    pub(crate) references: Option<crate::header_references::HeaderReferences>,
    pub(crate) charts: Vec<(String, String)>,
    pub(crate) embedded_oles: Vec<(String, Vec<u8>)>,
    pub(crate) images: Vec<(String, Vec<u8>)>,
    object_ids: Option<super::object_ids::IdScope>,
    note_numbers: std::collections::HashMap<usize, u32>,
    field_sequence: usize,
    bookmark_span_ids: std::collections::HashMap<String, usize>,
    binary_ids: std::collections::HashSet<String>,
    chart_sequence: usize,
    ole_sequence: usize,
    pub(crate) masterpage_sequence: usize,
    pub(crate) warnings: Vec<super::EncodeWarning>,
    /// The warnings of the caches marked so far in this part (see
    /// [`super::EncodeOptions::mark_dropped_caches`]), by marker ordinal.
    pub(crate) dropped_caches: Vec<super::EncodeWarning>,
    path: Vec<crate::decoder::PathSeg>,
    /// 지금 쓰는 패키지 part 의 실제 이름 — 이 sink 의 모든 part 경고가 쓴다.
    part: String,
    /// 바탕쪽 part 를 쓰는 중인지 — 바탕쪽이 담지 못하는 차트를 경고로 뺀다.
    in_master_page: bool,
}

impl DocumentEncodeContext<'_> {
    pub(super) fn with_list_scope<T>(
        &mut self,
        scope: super::list_numbering::ListScope,
        f: impl FnOnce(&mut Self) -> HwpxResult<T>,
    ) -> HwpxResult<T> {
        if let Some(ledger) = &mut self.list_ledger {
            ledger.push_scope(scope);
        }
        let result = f(self);
        if let Some(ledger) = &mut self.list_ledger {
            ledger.pop_scope();
        }
        result
    }
    fn next_list_table(&mut self) -> usize {
        self.list_ledger.as_mut().map_or(0, |l| l.next_table())
    }
    fn output_id(&self, kind: &str, index: usize) -> HwpxResult<u32> {
        self.references.as_ref().map_or_else(|| Ok(index as u32), |r| r.output_ids(kind, index))
    }

    pub(crate) fn new(section_index: usize) -> Self {
        Self {
            references: None,
            projection_path: vec![crate::PathSeg::Section(section_index)],
            _store_lifetime: std::marker::PhantomData,
            spacing_changed: false,
            paragraph_mark_projection: None,
            font_projection: None,
            table_projection: None,
            table_spacing_changed: false,
            suppress_spacing_cache: false,
            list_ledger: None,
            charts: Vec::new(),
            embedded_oles: Vec::new(),
            images: Vec::new(),
            object_ids: None,
            note_numbers: Default::default(),
            field_sequence: 0,
            bookmark_span_ids: Default::default(),
            binary_ids: Default::default(),
            chart_sequence: 0,
            ole_sequence: 0,
            masterpage_sequence: 0,
            warnings: Vec::new(),
            dropped_caches: Vec::new(),
            path: vec![crate::decoder::PathSeg::Section(section_index)],
            part: super::package::section_part_name(section_index),
            in_master_page: false,
        }
    }

    fn finish_bookmark_scope(&mut self) {
        let mut names: Vec<_> = self.bookmark_span_ids.drain().map(|(name, _)| name).collect();
        names.sort();
        for name in names {
            self.content_lost("bookmark_span", format!("unclosed bookmark span: {name}"));
        }
    }

    fn next_field_id(&mut self) -> usize {
        let id = self.field_sequence;
        self.field_sequence += 1;
        id
    }

    pub(crate) fn for_document(
        document: &hwpforge_core::Document<hwpforge_core::Validated>,
        images: &hwpforge_core::ImageStore,
    ) -> Self {
        let mut context = Self::new(0);
        context.object_ids = Some(super::object_ids::IdScope::enter(
            super::object_ids::core_object_ids(document).iter().map(|&(_, id)| id).collect(),
        ));
        // Reserve field boundaries in the same scope used by every nested host.
        // Opening another scope here would hide the Core and field reservations.
        super::object_ids::reserve_field_ids(document);
        context.images =
            images.iter().map(|(key, data)| (key.to_string(), data.to_vec())).collect();
        context.binary_ids = super::package::manifest_items(
            document.sections().len(),
            &context.images.iter().map(|(path, _)| path.clone()).collect::<Vec<_>>(),
            &[],
            &[],
        )
        .into_iter()
        .map(|item| item.id)
        .collect();
        context
    }

    pub(crate) fn begin_section(&mut self, section_index: usize) {
        self.path = vec![crate::decoder::PathSeg::Section(section_index)];
        self.projection_path = self.path.clone();
        self.part = super::package::section_part_name(section_index);
        self.in_master_page = false;
    }

    fn add_chart(&mut self, xml: String) -> String {
        self.chart_sequence += 1;
        let path = format!("Chart/chart{}.xml", self.chart_sequence);
        self.charts.push((path.clone(), xml));
        path
    }

    fn add_ole(&mut self, bytes: Vec<u8>) -> String {
        let id = loop {
            self.ole_sequence += 1;
            let candidate = format!("ole{}", self.ole_sequence);
            if self.binary_ids.insert(candidate.clone()) {
                break candidate;
            }
        };
        self.embedded_oles.push((id.clone(), bytes));
        id
    }

    /// 지금 쓰는 패키지 part 이름.
    pub(crate) fn part(&self) -> &str {
        &self.part
    }

    /// 산출물에서 뺀 내용을 현재 part·경로에 [`super::EncodeWarning::ContentLost`]
    /// 로 기록한다.
    pub(crate) fn content_lost(&mut self, kind: &str, reason: String) {
        self.warnings.push(super::EncodeWarning::ContentLost {
            part: self.part.clone(),
            path: crate::decoder::ParagraphPath(self.path.clone()),
            kind: kind.to_string(),
            reason,
        });
    }

    pub(crate) fn enter(&mut self, seg: crate::decoder::PathSeg) {
        self.projection_path.push(seg);
        self.path.push(seg);
    }

    pub(crate) fn leave(&mut self) {
        self.projection_path.pop();
        self.path.pop();
    }

    fn cache_dropped(&mut self, reason: String) {
        self.warnings.push(super::EncodeWarning::LayoutCacheDropped {
            path: crate::decoder::ParagraphPath(self.path.clone()),
            reason,
        });
    }

    // Preserve established line-spacing diagnostic paths. New table-only cache
    // drops use the canonical paragraph path without changing other warnings.
    fn projected_cache_dropped(&mut self, reason: String) {
        let path = if self.spacing_changed { &self.path } else { &self.projection_path };
        self.warnings.push(super::EncodeWarning::LayoutCacheDropped {
            path: crate::decoder::ParagraphPath(path.clone()),
            reason,
        });
    }

    fn title_mark_skipped(&mut self, reason: String) {
        self.warnings.push(super::EncodeWarning::TitleMarkSkipped {
            path: crate::decoder::ParagraphPath(self.path.clone()),
            reason,
        });
    }

    fn note_restart_ignored(&mut self, reason: String) {
        self.warnings.push(super::EncodeWarning::NoteRestartIgnored {
            path: crate::decoder::ParagraphPath(self.path.clone()),
            reason,
        });
    }
}

/// 방출-통합 wire ledger — `build_runs` 가 각 방출
/// 사이트에서 span 을 기여한다. 모든 스킵/재배치/placeholder-미상 방출은
/// [`mark_cache_inadmissible`] 단일 choke 를 지나며, `false→true` 복구는
/// 불가능하다 (monotonic AND).
///
/// [`mark_cache_inadmissible`]: EncoderLedger::mark_cache_inadmissible
pub(crate) struct EncoderLedger {
    builder: crate::wire_text_map::WireMapBuilder,
    /// the zero-length tokens, with their kinds, in wire order.
    tokens: crate::wire_text_map::TokenLedger,
    /// Tokens the encoder injects into this paragraph after serialization
    /// (column definition, headers, footers, page number), in the order they
    /// are written. In a section's first paragraph they follow the section
    /// definition; elsewhere they lead the paragraph.
    injected: Vec<hwpforge_core::layout::WireTokenKind>,
    inadmissible: Option<String>,
}

impl EncoderLedger {
    fn new(injected: Vec<hwpforge_core::layout::WireTokenKind>, after_sec_pr: bool) -> Self {
        let mut ledger = Self {
            builder: crate::wire_text_map::WireMapBuilder::new(),
            tokens: crate::wire_text_map::TokenLedger::default(),
            injected,
            inadmissible: None,
        };
        if !after_sec_pr {
            ledger.flush_injected();
        }
        ledger
    }

    /// Writes the injected tokens at the current position — their wire
    /// order. Each is an (8,0) unit, as before.
    fn flush_injected(&mut self) {
        for kind in std::mem::take(&mut self.injected) {
            self.zero(8, kind);
        }
    }

    /// One zero-length token of `kind` and wire length `wire`.
    fn zero(&mut self, wire: u32, kind: hwpforge_core::layout::WireTokenKind) {
        let (wire_start, core) = self.builder.cursors();
        self.tokens.push(crate::wire_text_map::ZeroToken {
            core,
            wire_start,
            wire_len: wire,
            kind,
        });
        self.builder.push_span(wire, 0);
    }

    /// An (8,0) control token of `kind`. A token before the section
    /// definition (which should not happen) still writes the injected
    /// tokens first, as the ledger did before.
    fn token(&mut self, kind: hwpforge_core::layout::WireTokenKind) {
        self.flush_injected();
        self.zero(8, kind);
    }

    /// The section definition, then the tokens injected after it.
    fn sec_pr(&mut self) {
        self.zero(8, hwpforge_core::layout::WireTokenKind::SectionDef);
        self.flush_injected();
    }

    fn identity(&mut self, units: u32) {
        self.flush_injected();
        self.builder.advance_identity(units);
    }

    fn span(&mut self, wire: u32, core: u32) {
        self.flush_injected();
        self.builder.push_span(wire, core);
    }

    /// 접힘 필드(begin 8 + 본문 + end 8) 의 (n, 0) span.
    ///
    /// 본문 tab 은 wire 8유닛이다 (디코더 in_field
    /// Tab=(8,0) 과 대칭) — utf16 1:1 로 세면 필드가 tab 당 7유닛
    /// 좁아져 이후 lineseg 가 무음 표류한다.
    fn folded_field(&mut self, bodies: impl IntoIterator<Item = impl AsRef<str>>) {
        use hwpforge_core::layout::WireTokenKind;
        self.flush_injected();
        let mut body_wire: u32 = 0;
        // Memo anchors are emitted per run. Never join their boundaries when
        // checking whether the shared body rule changes coordinate lengths.
        for body in bodies {
            let body = body.as_ref();
            if crate::wire_xml::body_text_line_breaks_change_utf16_len(body) {
                self.mark_cache_inadmissible("body CRLF contraction changes wire coordinates");
            }
            for u in body.encode_utf16() {
                body_wire += if u == u16::from(b'\t') { 8 } else { 1 };
            }
        }
        // the kinds are begin, body, end; the coordinate map keeps the
        // whole field as one contraction (a line cannot start inside it).
        let (start, core) = self.builder.cursors();
        let mut at = start;
        for (len, kind) in [
            (8, WireTokenKind::FieldBegin),
            (body_wire, WireTokenKind::Text),
            (8, WireTokenKind::FieldEnd),
        ] {
            if len > 0 {
                self.tokens.push(crate::wire_text_map::ZeroToken {
                    core,
                    wire_start: at,
                    wire_len: len,
                    kind,
                });
            }
            at += len;
        }
        self.builder.push_span(16 + body_wire, 0);
    }

    /// 혼합 텍스트(탭/줄바꿈 sentinel 포함)의 문자 단위 재생.
    fn mixed_text(&mut self, s: &str) {
        // Two source UTF-16 units become one wire unit. Reuse the
        // existing fail-closed cache path instead of inventing inverse positions.
        if crate::wire_xml::body_text_line_breaks_change_utf16_len(s) {
            self.mark_cache_inadmissible("body CRLF contraction changes wire coordinates");
        }
        for u in s.encode_utf16().collect::<Vec<u16>>() {
            if u == u16::from(b'\t') {
                self.span(8, 1);
            } else {
                self.identity(1);
            }
        }
    }

    /// cache-inadmissible 방출 표시 — 단일 choke, 첫 사유 보존.
    fn mark_cache_inadmissible(&mut self, reason: &str) {
        if self.inadmissible.is_none() {
            self.inadmissible = Some(reason.to_string());
        }
    }

    /// The coordinate map and the zero-length tokens, with the paragraph
    /// end (`End`, wire 1, core 0 — not written as bytes) last.
    fn finish(
        mut self,
    ) -> Result<(crate::wire_text_map::WireTextMap, crate::wire_text_map::TokenLedger), String>
    {
        if let Some(reason) = self.inadmissible {
            return Err(reason);
        }
        self.flush_injected();
        let map = self.builder.finish().map_err(|e| e.to_string())?;
        let (wire_end, core_end) = (map.wire_end(), map.core_end());
        self.tokens.push(crate::wire_text_map::ZeroToken {
            core: core_end,
            wire_start: wire_end,
            wire_len: 1,
            kind: hwpforge_core::layout::WireTokenKind::End,
        });
        Ok((map, self.tokens))
    }
}

#[cfg(test)]
pub(crate) fn encode_section(
    section: &Section,
    section_index: usize,
    chart_offset: usize,
    masterpage_offset: usize,
    embedded_ole_offset: usize,
    options: EncodeOptions,
) -> HwpxResult<SectionEncodeResult> {
    // 단독 호출(테스트 등)은 섹션-지역 번호 상태 — 문서 전역 연속은
    // [`encode_section_with_note_counters`] (인코더 본 경로) 소유.
    let mut local_numbering = NoteNumbering::new();
    let _ids = super::object_ids::IdScope::enter(Default::default());
    let mut context = DocumentEncodeContext::new(section_index);
    context.chart_sequence = chart_offset;
    context.ole_sequence = embedded_ole_offset;
    context.masterpage_sequence = masterpage_offset;
    let mut result = encode_section_with_note_counters(
        section,
        section_index,
        options,
        &mut local_numbering,
        &mut context,
    )?;
    result.warnings = context.warnings;
    result.charts = context.charts;
    result.embedded_oles = context.embedded_oles;
    Ok(result)
}

/// [`encode_section`] + 문서 전역 각주/미주 autoNum 카운터 관통.
pub(crate) fn encode_section_with_note_counters(
    section: &Section,
    section_index: usize,
    options: EncodeOptions,
    numbering: &mut NoteNumbering,
    sink: &mut DocumentEncodeContext,
) -> HwpxResult<SectionEncodeResult> {
    // 주의 — 섹션 단위로 `begin_num.footnote/endnote` 를 재시작에 쓰지 말 것
    // (회귀 실사고): `<hp:startNum>` wire 에는 각주/미주 속성이 없어
    // 디코더가 후속 섹션에 `1` 을 **합성**한다. 이를 재시작 신호로 읽으면
    // 공개 encode→decode→encode 왕복에서 섹션마다 카운터가 1 로 리셋된다
    // (1,2,3 → 1,2,1). 첫 섹션의 실값(header `<hh:beginNum>` 병합)은 문서
    // 레벨 `NoteNumbering::from_document_begin` 이 1회 반영하고, 여기서는
    // 본문 `NewNumber` 재시작만 처리한다. 후속 섹션에 **비기본 실값**이
    // 들어온 경우는 무음으로 버리지 않고 경고한다 (`ON_SECTION` typed
    // 지원은 Core 승격이 필요한 후속).
    // Replacement list for run-level XML fragments that serde cannot express
    // directly, such as interleaved hyperlink controls and mixed-content `<hp:t>`.
    let mut run_xml_replacements: Vec<(String, String)> = Vec::new();
    sink.begin_section(section_index);
    let masterpage_offset = sink.masterpage_sequence;
    // 후속 섹션의 명시적 비기본 시작번호는 현재 반영 불가 — 무음 무시 금지.
    if section_index > 0 {
        if let Some(b) = section.begin_num.as_ref() {
            if b.footnote != 1 || b.endnote != 1 {
                sink.note_restart_ignored(format!(
                    "section {} begin_num (footnote={}, endnote={}) ignored: per-section \
                     note restart needs the ON_SECTION numbering policy (not yet carried)",
                    section_index, b.footnote, b.endnote
                ));
            }
        }
    }
    traversal::plan_section_notes(section, numbering, sink)?;
    let mut anchor_runs: Vec<AnchorRun> = Vec::new();
    let hx_section =
        build_section(section, &mut run_xml_replacements, options, &mut anchor_runs, sink)?;
    #[allow(clippy::disallowed_methods)] // normalized on the next line
    let inner_xml = quick_xml::se::to_string(&hx_section)
        .map_err(|e| HwpxError::XmlSerialize { detail: e.to_string() })?;
    let inner_xml = crate::wire_xml::normalize_attr_control_whitespace(&inner_xml);

    // quick_xml produces `<sec>...</sec>` (from the serde rename).
    // We need `<hs:sec xmlns:...>...</hs:sec>`, so strip the outer
    // element and wrap with our template.
    let inner_content = strip_root_element(&inner_xml);

    // Enrich <hp:secPr> with sub-elements required by 한글 (grid,
    // startNum, visibility, footnote/endnote, pageBorderFill, masterPage refs).
    let mut enriched = enrich_sec_pr(inner_content, section, masterpage_offset);

    // Inject header/footer/page number controls after colPr
    inject_header_footer_pagenum(
        &mut enriched,
        section,
        &anchor_runs,
        &mut run_xml_replacements,
        options,
        sink,
    )?;

    // Replace hyperlink placeholder runs with real interleaved XML.
    // Serde cannot express the ctrl-text-ctrl interleaving required by
    // HWPX fieldBegin/fieldEnd, so we serialize a marker and swap it here.
    enriched = apply_run_xml_replacements(enriched, &run_xml_replacements)?;

    // Master pages enter a part/path scope in the same document context.
    // Their XML replacements and forbidden-character scan are part-local.
    let master_pages =
        build_masterpage_entries(section, section_index, masterpage_offset, options, sink)?;

    // #198: serde writes XML-forbidden characters as they are; scan the
    // assembled part so memo, header/footer and shape fragments are covered.
    let xml = wrap_section_xml(&enriched);
    let (clean, sites) = crate::wire_xml::strip_xml_forbidden_chars(&xml);
    let xml = match clean {
        std::borrow::Cow::Owned(clean) => clean,
        std::borrow::Cow::Borrowed(_) => xml,
    };
    let part = sink.part().to_string();
    sink.warnings.extend(super::forbidden_char_warnings(&part, sites));

    sink.masterpage_sequence += master_pages.len();
    Ok(SectionEncodeResult {
        xml,
        #[cfg(test)]
        warnings: Vec::new(),
        dropped_caches: std::mem::take(&mut sink.dropped_caches),
        #[cfg(test)]
        charts: Vec::new(),
        master_pages,
        #[cfg(test)]
        embedded_oles: Vec::new(),
    })
}

/// Replaces every marker with its real XML, including markers nested inside
/// another marker's replacement, and fails if any marker is left over.
///
/// A `real_xml` payload may embed other markers: a memo body or a group's
/// text box is serialized to a string while its own runs (tab, line break,
/// hyperlink, field …) are still markers. Those child markers only appear in
/// the section after the parent is spliced in, so one pass over the original
/// string cannot see them (#195 — a memo body with a tab came out as
/// `<hp:t>__HWPTXT_1_4__</hp:t>`).
///
/// The loop repeats [`splice_pending_markers`] over the markers not yet
/// spliced until a pass splices nothing. Each productive pass retires at
/// least one marker, so the loop always ends; markers at the same nesting
/// level resolve in the same pass, so it runs at most nesting depth + 2
/// passes. A document without nesting finishes in one productive pass plus
/// one pass over the (usually empty) remainder.
///
/// Resolution happens here, at the end, rather than inside each sublist
/// encoder: group children go through first-match rewrites
/// (`set_group_child_offset`, `set_group_child_translate` in `shapes.rs`)
/// while their nested content is still markers. Resolving early
/// would expose nested memo or text-box content to those rewrites.
///
/// # Errors
///
/// [`HwpxError::InvalidStructure`] when the result still contains the marker
/// salt — a marker that no registered replacement resolved. Writing it would
/// silently replace user content with an internal string. This is an encoder
/// bug, not a property of the input; the detail names the leftover count and
/// marker prefixes (never the salt).
fn apply_run_xml_replacements(
    mut xml: String,
    replacements: &[(String, String)],
) -> HwpxResult<String> {
    let mut done = vec![false; replacements.len()];
    loop {
        let (next, spliced) = splice_pending_markers(xml, replacements, &mut done);
        xml = next;
        // 이것을 실패시키는 것: 이 조기 종료를 지우기 — 그러면 어떤 입력에서도
        // 루프가 끝나지 않는다. 신호는 RED 가 아니라 hang 이다: 이 레포의
        // `.config/nextest.toml` 에는 slow-timeout/terminate-after 가 없어
        // 테스트(`apply_run_xml_replacements_empty_and_missing` 등)가 멈춘 채로
        // 남는다.
        if spliced == 0 {
            break;
        }
    }
    // 이것을 실패시키는 것: 이 검사를 지우기
    // (`apply_run_xml_replacements_rejects_leftover_marker`).
    let salt = marker_salt();
    if xml.contains(salt) {
        return Err(HwpxError::InvalidStructure { detail: leftover_marker_detail(&xml, salt) });
    }
    Ok(xml)
}

/// Error detail for markers left after splicing: count and prefixes only.
///
/// Markers look like `__{prefix}_{salt}x{nonce}_{id}__`; the prefix is the
/// text between the `__` that opens the marker and the `_` before the salt.
/// The salt itself is never included.
fn leftover_marker_detail(xml: &str, salt: &str) -> String {
    let mut prefixes: Vec<&str> = Vec::new();
    let mut count = 0usize;
    for (pos, _) in xml.match_indices(salt) {
        count += 1;
        let head = &xml[..pos];
        let prefix = head
            .strip_suffix('_')
            .and_then(|h| h.rfind("__").map(|start| &h[start + 2..]))
            .filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_uppercase()))
            .unwrap_or("?");
        if !prefixes.contains(&prefix) {
            prefixes.push(prefix);
        }
    }
    format!(
        "encoder bug: {count} internal replacement marker(s) left in section XML \
         (prefix: {}); a nested control's content was not resolved — please report",
        prefixes.join(", ")
    )
}

/// The salt offset and nonce digits of each marker spelled in `text`, in order.
fn marker_nonces(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.match_indices(marker_salt()).filter_map(|(at, salt)| {
        crate::work::tick();
        let nonce = text[at + salt.len()..].strip_prefix('x')?;
        let digits = nonce.bytes().take_while(u8::is_ascii_digit).count();
        (digits > 0).then(|| (at, &nonce[..digits]))
    })
}

/// One splice pass over the markers whose `done` flag is still `false`.
///
/// Each marker is a unique nonce token that occurs at most once, so locating
/// every pending marker up front and splicing in offset order equals calling
/// `String::replacen(marker, real, 1)` for each, while allocating the output
/// once. Spliced markers get `done = true`; the return value counts them.
fn splice_pending_markers(
    xml: String,
    replacements: &[(String, String)],
    done: &mut [bool],
) -> (String, usize) {
    // Locate each pending marker's byte offset. A missing marker is a no-op,
    // matching `replacen`; it may appear in a later pass once its parent is in.
    // Every issued marker carries the salt and its own nonce, so one walk over
    // the salts finds them all without searching the XML once per marker.
    let mut hits: Vec<(usize, usize, usize)> = Vec::new();
    let mut by_nonce: std::collections::HashMap<&str, Vec<(usize, usize)>> =
        std::collections::HashMap::new();
    for (idx, (marker, _)) in replacements.iter().enumerate() {
        if done[idx] {
            continue;
        }
        match marker_nonces(marker).next() {
            Some((at, nonce)) => by_nonce.entry(nonce).or_default().push((idx, at)),
            None => {
                crate::work::tick_n(xml.len());
                hits.extend(xml.find(marker.as_str()).map(|pos| (pos, marker.len(), idx)));
            }
        }
    }
    for (at, nonce) in marker_nonces(&xml) {
        for &(idx, offset) in by_nonce.get(nonce).into_iter().flatten() {
            let marker = replacements[idx].0.as_str();
            let Some(pos) = at.checked_sub(offset) else { continue };
            if xml.as_bytes()[pos..].starts_with(marker.as_bytes()) {
                hits.push((pos, marker.len(), idx));
            }
        }
    }
    if hits.is_empty() {
        return (xml, 0);
    }
    hits.sort_unstable_by_key(|&(pos, _, _)| pos);

    let extra: usize =
        hits.iter().map(|&(_, len, idx)| replacements[idx].1.len().saturating_sub(len)).sum();
    let mut out = String::with_capacity(xml.len() + extra);
    let mut cursor = 0usize;
    let mut spliced = 0usize;
    for (pos, len, idx) in hits {
        // Skip any hit overlapping an already-applied region, and any repeat of
        // a marker already spliced (defensive: markers occur at most once).
        if pos < cursor || done[idx] {
            continue;
        }
        out.push_str(&xml[cursor..pos]);
        out.push_str(&replacements[idx].1);
        cursor = pos + len;
        done[idx] = true;
        spliced += 1;
    }
    out.push_str(&xml[cursor..]);
    (out, spliced)
}

/// Wraps inner XML content in an `<hs:sec>` element with all xmlns declarations.
fn wrap_section_xml(inner_xml: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes" ?><hs:sec{xmlns}>{inner_xml}</hs:sec>"#,
        xmlns = XMLNS_DECLS,
    )
}

/// Strips the outermost element from a serialized XML string, keeping inner content.
///
/// Input: `<sec><hp:p ...>...</hp:p></sec>` produces `<hp:p ...>...</hp:p>`.
/// Input: `<sec/>` (self-closing, empty) produces `""`.
fn strip_root_element(xml: &str) -> &str {
    // Self-closing element: <sec/> or <sec />
    if xml.ends_with("/>") {
        return "";
    }
    // Find first '>' after opening tag
    let start = match xml.find('>') {
        Some(i) => i + 1,
        None => return xml,
    };
    // Find last '</'
    let end = xml.rfind("</").unwrap_or(xml.len());
    &xml[start..end]
}

/// A placeholder run put in front of body paragraph `paragraph` for the
/// headers/footers anchored there (`HeaderFooter::anchor_paragraph` > 0).
/// `key` is the serialized placeholder run; `inject_header_footer_pagenum`
/// registers its replacement with the `<hp:ctrl>` blocks.
#[derive(Debug)]
pub(crate) struct AnchorRun {
    pub(crate) paragraph: usize,
    pub(crate) char_pr_id_ref: u32,
    pub(crate) key: String,
}

/// The body paragraph a header/footer is written into (`None` = 0).
pub(crate) fn header_footer_anchor(hf: &hwpforge_core::section::HeaderFooter) -> usize {
    hf.anchor_paragraph.unwrap_or(0)
}

/// Builds an `HxSection` from a Core `Section`.
#[allow(clippy::too_many_arguments)]
fn build_section(
    section: &Section,
    hyperlink_entries: &mut Vec<(String, String)>,
    options: EncodeOptions,
    anchor_runs: &mut Vec<AnchorRun>,
    sink: &mut DocumentEncodeContext,
) -> HwpxResult<HxSection> {
    // 문단마다 그 문단에 앵커된 머리말/꼬리말 수.
    let mut anchored = vec![0usize; section.paragraphs.len()];
    for hf in section.headers.iter().chain(section.footers.iter()) {
        if let Some(slot) = anchored.get_mut(header_footer_anchor(hf)) {
            *slot += 1;
        } else {
            // validate() 가 막는 범위 밖 앵커 — 검증 안 된 입력에서 무음으로
            // 첫 문단에 쓰지 않는다.
            return Err(HwpxError::InvalidStructure {
                detail: format!(
                    "header/footer anchored to paragraph {} but the section has {} paragraph(s)",
                    header_footer_anchor(hf),
                    section.paragraphs.len()
                ),
            });
        }
    }
    // 첫 문단에 직렬화 후 문자열 주입되는 선행 ctrl 수 — colPr(1,
    // enrich 가 항상 추가) + 첫 문단에 앵커된 머리말/꼬리말 + 쪽번호 (각 1,
    // inject_header_footer_pagenum). secPr 는 typed 트리에 있어 ledger 가
    // 직접 본다. 전부 영-core (8,0) 이라 상호 순서는 map 에 무관. 뒤 문단에
    // 앵커된 것은 그 문단의 선행 run 으로 들어가 그 문단의 선행 ctrl 이다.
    // the kinds of those tokens, in the order they are written — the
    // column definition, then headers and footers (headers first, each in
    // section order), then the page number. A later paragraph's anchored
    // headers and footers lead it.
    let mut anchored_kinds: Vec<Vec<hwpforge_core::layout::WireTokenKind>> =
        vec![Vec::new(); section.paragraphs.len()];
    for (hf, kind) in
        section.headers.iter().map(|h| (h, hwpforge_core::layout::WireTokenKind::Header)).chain(
            section.footers.iter().map(|f| (f, hwpforge_core::layout::WireTokenKind::Footer)),
        )
    {
        if let Some(slot) = anchored_kinds.get_mut(header_footer_anchor(hf)) {
            slot.push(kind);
        }
    }
    let mut first_kinds = vec![hwpforge_core::layout::WireTokenKind::ColumnDef];
    first_kinds.extend(anchored_kinds.first().cloned().unwrap_or_default());
    if section.needs_page_number_injection() {
        first_kinds.push(hwpforge_core::layout::WireTokenKind::PageNumber);
    }
    debug_assert_eq!(
        first_kinds.len(),
        1 + anchored.first().copied().unwrap_or(0)
            + usize::from(section.needs_page_number_injection())
    );
    let mut paragraphs = Vec::with_capacity(section.paragraphs.len());
    for (idx, para) in section.paragraphs.iter().enumerate() {
        let inject_sec_pr = idx == 0;
        let page_settings = if inject_sec_pr { Some(&section.page_settings) } else { None };
        // 이것을 실패시키는 것: 뒤 문단에 0 을 넘기기.
        let leading = if inject_sec_pr { first_kinds.clone() } else { anchored_kinds[idx].clone() };
        sink.enter(crate::decoder::PathSeg::BodyParagraph(idx));
        let built = build_paragraph(
            para,
            inject_sec_pr,
            page_settings,
            section.text_direction,
            idx,
            hyperlink_entries,
            options,
            leading,
            sink,
        );
        sink.leave();
        let mut built = built?;
        if idx > 0 && anchored[idx] > 0 {
            // titleMark 처리(build_paragraph 안) 뒤에 넣는다 — 앞에 있으면
            // titleMark 가 이 자리표시 run 에 붙어 치환 키가 깨진다.
            let char_pr_id_ref = built
                .runs
                .first()
                .map_or_else(|| sink.output_id("charPr", 0), |r| Ok(r.char_pr_id_ref))?;
            let marker = next_marker("HWPHF", idx);
            let mut run = note_head_run(char_pr_id_ref, HxCtrl::default());
            run.ctrls.clear();
            run.texts = vec![HxText::new(marker.clone())];
            built.runs.insert(0, run);
            anchor_runs.push(AnchorRun {
                paragraph: idx,
                char_pr_id_ref,
                key: super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker),
            });
        }
        paragraphs.push(built);
    }

    sink.finish_bookmark_scope();
    Ok(HxSection { paragraphs, has_stray_content: false })
}

/// Builds an `HxParagraph` from a Core `Paragraph`.
///
/// When `inject_sec_pr` is true (first paragraph of the section), page
/// settings are embedded in the first run's `<hp:secPr>`.
/// Core validation enforces the semantic nesting limit before encoding.
#[allow(clippy::too_many_arguments)]
fn build_paragraph(
    para: &Paragraph,
    inject_sec_pr: bool,
    page_settings: Option<&PageSettings>,
    text_direction: TextDirection,
    para_idx: usize,
    hyperlink_entries: &mut Vec<(String, String)>,
    options: EncodeOptions,
    injected: Vec<hwpforge_core::layout::WireTokenKind>,
    sink: &mut DocumentEncodeContext,
) -> HwpxResult<HxParagraph> {
    // Record before descendants so the first affected location follows builder entry order.
    let (output_end, final_position) = if let Some(projection) = &mut sink.paragraph_mark_projection
    {
        projection.output(para, &sink.projection_path)?
    } else {
        (para.end_char_shape, para.para_shape_id)
    };
    let mut ledger = EncoderLedger::new(injected, inject_sec_pr && page_settings.is_some());
    let mut runs = build_runs(
        &para.runs,
        inject_sec_pr,
        page_settings,
        text_direction,
        hyperlink_entries,
        options,
        &mut ledger,
        sink,
    )?;

    // Inject <hp:titleMark ignore="false"/> into the first run when the
    // paragraph has a heading level, enabling 한글 auto-TOC generation.
    if para.heading_level.is_some() {
        if let Some(first_run) = runs.first_mut() {
            // 전체-run 치환 placeholder run 은 **run 직렬화 문자열 전체**가
            // 치환 키다 — titleMark 를 후주입하면 키가 어긋나 치환이 실행되지
            // 않고 내부 마커가 최종 XML 에 유출된다 (2문단
            // heading+hyperlink-first 로 재현). 판정은 prefix 목록이
            // 아니라 **등록된 치환 키와의 정확 일치**로 한다: 13개 전체-run
            // 생성처(HWPHL/HWPFD/HWPBM/HWPECH/HWPXR/HWPME/HWPGRP/HWPTAT …)가
            // 전부 동일한 `<hp:run charPrIDRef="N"><hp:t>{marker}</hp:t>
            // </hp:run>` 키를 등록하므로, 이 run 이 재구성한 키와 **동일한
            // 키가 등록돼 있을 때만** 보류한다. substring `contains` 는 정상
            // heading 텍스트 `"0"`·`"hp"` 가 키 XML 과 부분 일치해 titleMark
            // 를 오삭제했다 (정확 일치로 오탐 원천 차단;
            // `<hp:t>` 단위 키 HWPTXT 는 형식이 달라 자연 제외). 형식 변경
            // 시 이 재구성과 함께 갱신할 것 — typed replacement registry
            // 승격은 백로그.
            let first_text = first_run.texts.first().map(HxText::text).unwrap_or_default();
            let is_replacement_marker_run = !first_text.is_empty() && {
                let this_run_key =
                    super::wire_rules::placeholder_run_key(first_run.char_pr_id_ref, &first_text);
                hyperlink_entries.iter().any(|(key, _)| *key == this_run_key)
            };
            if is_replacement_marker_run {
                sink.title_mark_skipped(
                    "titleMark omitted: heading paragraph starts with a full-run \
                     replacement placeholder (hyperlink/field) — attaching would break \
                     the replacement key and leak internal markers"
                        .to_string(),
                );
            } else {
                first_run.title_mark = Some(HxTitleMark { ignore: false });
                // titleMark 는 run 트리 후주입이라 wire 위치가 map 에 반영되지
                // 않는다 — heading+캐시 조합은 드롭 (한계, 백로그).
                ledger.mark_cache_inadmissible("titleMark injection position not cache-mapped");
            }
        }
    }

    // Omit linesegarray so 한글 recalculates from scratch on open.
    // Previously we emitted a 1-seg placeholder, but justify alignment
    // relied on accurate per-line data — causing character overlap for
    // multi-line paragraphs. Omitting it forces 한글 to compute properly.
    //
    // Exception (opt-in — HWP5 변환 기본 carry·PDF 재생 파이프라인이 켬):
    // emit_layout_cache 가 켜지면 Core 로 승격된 캐시를 되돌려 방출한다.
    // wire 의 textpos 계약은
    // **한컴 스트림 좌표**(선행 확장 컨트롤 8유닛 포함)이므로, Core 의
    // 보이는-텍스트 좌표에 `cache_stream_offset`(이 문단에 인코더가 주입할
    // secPr/colPr/header/footer/pageNum ctrl 유닛 — build_section 이 계산)을
    // 되더해 방출한다. 디코더 정규화와 정확히 왕복 대칭.
    // 편집 표면은 절대 켜지 않는다 — EncodeOptions::emit_layout_cache 문서 참조.
    // Core 가시 좌표 → wire 좌표 역변환은 **방출-통합 ledger** 가
    // 소유한다 (별도 match 복제 금지). to_wire(0)=0
    // canonicalization 으로 첫 lineseg 는 native 불변식(항상 0)을 따른다.
    // 실패(축약점 모호·inadmissible 방출 등) = 캐시 미방출 + 경고.
    let drops_before = sink.warnings.len();
    let linesegarray = if !options.emit_layout_cache && sink.suppress_spacing_cache {
        if para.layout_cache.as_ref().is_some_and(|cache| !cache.lines.is_empty()) {
            sink.projected_cache_dropped(if sink.table_spacing_changed {
                "Layout cache omitted because imported table border space was projected".into()
            } else if sink.spacing_changed {
                "Layout cache omitted because imported line spacing was projected".into()
            } else {
                "Layout cache omitted because imported paragraph-end formatting was replaced".into()
            });
        }
        None
    } else if options.emit_layout_cache {
        match &para.layout_cache {
            None => None,
            Some(cache) => match ledger.finish() {
                Err(reason) => {
                    sink.cache_dropped(reason);
                    None
                }
                Ok((map, tokens)) => {
                    // 자가검증 (디코더·HWP5 choke 와
                    // 3중 대칭): ledger 의 Core 총길이 == 접힌 필드 밖 텍스트.
                    // 누락된 zero-core span(미계측 방출 사이트)을 방어한다.
                    // Memo anchor도 folded_field의 core 0 계약을 따른다.
                    let expected_core: u32 = para
                        .runs
                        .iter()
                        .filter_map(|r| r.content.plain_text())
                        .map(|t| t.encode_utf16().count() as u32)
                        .sum();
                    let mut items = Vec::with_capacity(cache.lines.len());
                    let mut dropped = map.core_end() != expected_core;
                    if dropped {
                        sink.cache_dropped(format!(
                            "ledger/emission core length mismatch (map {} vs paragraph {expected_core})",
                            map.core_end()
                        ));
                    }
                    for l in cache.lines.iter().take_while(|_| !dropped) {
                        // a line with a boundary starts before the token
                        // it names; one without starts where it did before.
                        let wire = match &l.boundary {
                            Some(b) => tokens.place(&map, l.textpos, b),
                            None => map.to_wire(l.textpos).map_err(|e| e.to_string()),
                        };
                        // never write a line start inside a field.
                        // 이것을 실패시키는 것: 이 검사 삭제(`line_inside_a_field_drops_the_cache`).
                        let wire = wire.and_then(|w| {
                            if tokens.inside_field(w) {
                                Err(format!("wire {w} is inside a field"))
                            } else {
                                Ok(w)
                            }
                        });
                        match wire {
                            Ok(textpos) => items.push(HxLineSeg {
                                textpos,
                                vertpos: l.vertpos,
                                vertsize: l.vertsize,
                                textheight: l.textheight,
                                baseline: l.baseline,
                                spacing: l.spacing,
                                horzpos: l.horzpos,
                                horzsize: l.horzsize,
                                flags: l.flags,
                            }),
                            Err(e) => {
                                sink.cache_dropped(format!("core textpos {}: {e}", l.textpos));
                                dropped = true;
                                break;
                            }
                        }
                    }
                    // line starts must increase. Lines that still
                    // fall on one place — no boundary to tell them apart, or a
                    // boundary that did not restore them — leave the paragraph
                    // without a cache rather than with a collapsed one.
                    // 이것을 실패시키는 것: 이 검사 삭제(`collapsed_lines_are_dropped`).
                    if !dropped && items.windows(2).any(|w| w[1].textpos <= w[0].textpos) {
                        sink.cache_dropped(format!(
                            "line starts do not increase: {:?}",
                            items.iter().map(|l| l.textpos).collect::<Vec<_>>()
                        ));
                        dropped = true;
                    }
                    if dropped {
                        None
                    } else {
                        Some(HxLineSegArray { items })
                    }
                }
            },
        }
    } else {
        None
    };
    // The carry's cache source marks a dropped cache with an ordinal, and
    // keeps the warning that says why beside the output under that ordinal
    // (`EncodeOptions::mark_dropped_caches`) — the wire holds no diagnostic.
    // 이것을 실패시키는 것: 표지 삭제(`an_untouched_cache_the_encoder_cannot_place_is_reported`).
    let linesegarray = match linesegarray {
        None if !sink.suppress_spacing_cache
            && options.mark_dropped_caches
            && para.layout_cache.is_some()
            && sink.warnings.len() > drops_before =>
        {
            Some(HxLineSegArray {
                items: vec![HxLineSeg {
                    textpos: super::DROPPED_CACHE_MARK,
                    vertpos: {
                        let warning = sink.warnings.last().cloned().expect("a drop was warned");
                        sink.dropped_caches.push(warning);
                        i32::try_from(sink.dropped_caches.len() - 1).unwrap_or(i32::MAX)
                    },
                    vertsize: 0,
                    textheight: 0,
                    baseline: 0,
                    spacing: 0,
                    horzpos: 0,
                    horzsize: 0,
                    flags: 0,
                }],
            })
        }
        other => other,
    };

    // The paragraph-end mark's char shape is an empty last
    // run, as Hancom writes it. 이것을 실패시키는 것: 이 run 을 쓰지 않기
    // (`end_mark_run_round_trips`).
    if let Some(end) = output_end {
        let mut end_run = note_head_run(sink.output_id("charPr", end.get())?, HxCtrl::default());
        end_run.ctrls.clear();
        runs.push(end_run);
    }

    // Resolve against original definitions before consulting generated IDs.
    let original_para_id = sink.output_id("paraPr", para.para_shape_id.get())?;
    let para_pr_id_ref = if final_position == para.para_shape_id {
        original_para_id
    } else {
        u32::try_from(final_position.get()).map_err(|_| HwpxError::InvalidStructure {
            detail: "Paragraph position overflow".into(),
        })?
    };
    Ok(HxParagraph {
        list_marker: if let Some(ledger) = &mut sink.list_ledger {
            ledger.record(
                para,
                final_position,
                &sink.path,
                sink.paragraph_mark_projection
                    .as_ref()
                    .and_then(|projection| projection.marker(&sink.projection_path)),
            )?
        } else {
            None
        },
        origin: super::origins::record(&sink.path),
        source_origin: 0,
        id: format!("{para_idx}"),
        para_pr_id_ref,
        style_id_ref: if let Some(style) = para.style_ref {
            sink.output_id("style", style.get())?
        } else {
            if let Some(refs) = &sink.references {
                // An empty table emits the existing generated style 0.
                if refs.styles != 0 {
                    refs.style_index(0)?;
                }
            }
            0
        },
        page_break: u32::from(para.page_break),
        column_break: u32::from(para.column_break),
        merged: 0,
        runs,
        linesegarray,
        has_stray_content: false,
    })
}

/// Builds `Vec<HxRun>` from Core runs.
///
/// Each Core `Run` maps to exactly one `HxRun`. Control runs produce
/// `HxCtrl` (footnote/endnote) or `HxRect` (textbox) elements.
/// Hyperlinks emit a placeholder text marker that is replaced with real
/// interleaved XML after serialization (see [`build_hyperlink_run_xml`]).
/// A control or run content the encoder has no HWPX form for (an unknown
/// control, a new number of unknown kind, a future variant) is left out and
/// reported as [`super::EncodeWarning::ContentLost`].
///
/// If `inject_sec_pr` is true and `page_settings` is `Some`, the first
/// run gets `<hp:secPr>` attached.
#[allow(clippy::too_many_arguments)]
fn build_runs(
    runs: &[Run],
    inject_sec_pr: bool,
    page_settings: Option<&PageSettings>,
    text_direction: TextDirection,
    hyperlink_entries: &mut Vec<(String, String)>,
    options: EncodeOptions,
    ledger: &mut EncoderLedger,
    sink: &mut DocumentEncodeContext,
) -> HwpxResult<Vec<HxRun>> {
    let mut result = Vec::new();
    let mut sec_pr_injected = false;

    let paragraph_projection_path = sink.projection_path.clone();
    for (run_index, run) in runs.iter().enumerate() {
        sink.projection_path = paragraph_projection_path.clone();
        // 첫 문단이 control run(NewNumber/PageHiding 등)
        // 으로 시작하면 secPr 가 둘째 run 으로 밀려 한컴 계약(secPr = 첫
        // 문단의 첫 run)을 깬다 — 전용 carrier run 을 index 0 에 먼저
        // 삽입한다 (뒤의 "no non-control runs" 합성 run 과 동일 형태;
        // colPr 는 secPr 직후 문자열 후처리로 따라붙는다).
        if inject_sec_pr && !sec_pr_injected && run.content.is_control() {
            if let Some(ps) = page_settings {
                sec_pr_injected = true;
                ledger.sec_pr();
                result.push(HxRun {
                    origin: 0,
                    // 이것을 실패시키는 것: secPr carrier에 글자 모양 0을 새로 지정하기.
                    char_pr_id_ref: sink.output_id(
                        "charPr",
                        runs.first().map_or(0, |first| first.char_shape_id.get()),
                    )?,
                    sec_pr: Some(build_sec_pr(ps, text_direction)),
                    texts: Vec::new(),
                    tables: Vec::new(),
                    pictures: Vec::new(),
                    ctrls: Vec::new(),
                    rects: Vec::new(),
                    lines: Vec::new(),
                    ellipses: Vec::new(),
                    polygons: Vec::new(),
                    equations: Vec::new(),
                    switches: Vec::new(),
                    title_mark: None,
                    dutmals: Vec::new(),
                    composes: Vec::new(),
                    curves: Vec::new(),
                    connect_lines: Vec::new(),
                    containers: Vec::new(),
                    textarts: Vec::new(),
                    child_order: Vec::new(),
                });
            }
        }
        let sec_pr = if inject_sec_pr && !sec_pr_injected && !run.content.is_control() {
            sec_pr_injected = true;
            page_settings.map(|ps| build_sec_pr(ps, text_direction))
        } else {
            None
        };
        if sec_pr.is_some() {
            ledger.sec_pr();
        }

        let fragment_key =
            crate::word_table_border_space::table_key(&sink.projection_path, run_index);
        let fragments = sink
            .font_projection
            .as_mut()
            .map(|projection| projection.take(&fragment_key))
            .transpose()?
            .flatten()
            .map(|fragments| fragments.iter().map(|f| (f.start, f.end, f.id)).collect::<Vec<_>>());
        let char_pr_id_ref = sink
            .output_id("charPr", fragments.as_ref().map_or(run.char_shape_id, |f| f[0].2).get())?;

        let mut texts = Vec::new();
        let mut tables = Vec::new();
        let mut pictures = Vec::new();
        let mut ctrls = Vec::new();
        let mut rects = Vec::new();
        let mut lines = Vec::new();
        let mut ellipses = Vec::new();
        let mut polygons = Vec::new();
        let mut curves = Vec::new();
        let mut connect_lines = Vec::new();
        let mut equations = Vec::new();
        let mut switches: Vec<HxRunSwitch> = Vec::new();
        let mut dutmals: Vec<HxDutmal> = Vec::new();
        let mut composes: Vec<HxCompose> = Vec::new();

        let run_path = crate::word_table_border_space::table_key(&sink.projection_path, run_index);
        let saved_projection_path = std::mem::replace(&mut sink.projection_path, run_path);
        match &run.content {
            RunContent::Text(s) => {
                ledger.mixed_text(s);
                let s = fragments.as_ref().map_or(s.as_str(), |f| &s[f[0].0..f[0].1]);
                if requires_inline_text_markup(s) {
                    let marker = next_marker("HWPTXT", char_pr_id_ref as usize);
                    let marker_xml = format!(r#"<hp:t>{marker}</hp:t>"#);
                    let real_xml = build_text_element_xml(s);
                    hyperlink_entries.push((marker_xml, real_xml));
                    texts.push(HxText::new(marker));
                } else {
                    texts.push(HxText::new(s.to_string()));
                }
            }
            RunContent::InlineText(it) => {
                for seg in &it.segments {
                    match seg {
                        hwpforge_core::inline::InlineSegment::Plain(s) => ledger.mixed_text(s),
                        hwpforge_core::inline::InlineSegment::Tab(_) => ledger.span(8, 1),
                        // 미래 inline 종류 — 소비량 미상 (fail-closed).
                        _ => ledger.mark_cache_inadmissible("unknown inline segment kind"),
                    }
                }
                // Always route through the marker-substitution path
                // because InlineText carries `<hp:tab>` mixed content
                // that the plain-string serializer cannot represent.
                let marker = next_marker("HWPTXT", char_pr_id_ref as usize);
                let marker_xml = format!(r#"<hp:t>{marker}</hp:t>"#);
                let real_xml = build_inline_text_element_xml(it);
                hyperlink_entries.push((marker_xml, real_xml));
                texts.push(HxText::new(marker));
            }
            RunContent::Table(t) => {
                ledger.token(hwpforge_core::layout::WireTokenKind::Table);
                // Line-spacing diagnostics keep their established run scopes.
                // Border-space keys and new cache paths are independent of this scope.
                let diagnostic_run = sink.spacing_changed && sink.suppress_spacing_cache;
                if diagnostic_run {
                    sink.path.push(crate::decoder::PathSeg::Run(run_index));
                }
                let table = build_table(t, hyperlink_entries, options, sink);
                if diagnostic_run {
                    sink.path.pop();
                }
                tables.push(table?);
            }
            RunContent::Image(img) => {
                ledger.token(hwpforge_core::layout::WireTokenKind::Picture);
                pictures.push(build_picture(img, false, hyperlink_entries, options, sink)?);
            }
            RunContent::Control(ctrl) => {
                match ctrl.as_ref() {
                    Control::Footnote { .. } | Control::Endnote { .. } => {
                        if let Some(hx_ctrl) =
                            encode_control_to_ctrl(ctrl, hyperlink_entries, options, sink)?
                        {
                            ledger.token(if matches!(ctrl.as_ref(), Control::Footnote { .. }) {
                                hwpforge_core::layout::WireTokenKind::Footnote
                            } else {
                                hwpforge_core::layout::WireTokenKind::Endnote
                            });
                            ctrls.push(hx_ctrl);
                        } else {
                            ledger.mark_cache_inadmissible("unencodable note control skipped");
                        }
                    }
                    Control::TextBox { .. } => {
                        ledger.token(hwpforge_core::layout::WireTokenKind::Shape);
                        rects.push(encode_textbox_to_rect(
                            ctrl,
                            false,
                            hyperlink_entries,
                            options,
                            sink,
                        )?);
                    }
                    Control::Rect { .. } => {
                        ledger.token(hwpforge_core::layout::WireTokenKind::Shape);
                        rects.push(encode_rect_to_hx(
                            ctrl,
                            false,
                            hyperlink_entries,
                            options,
                            sink,
                        )?);
                    }
                    Control::Line { .. } => {
                        ledger.token(hwpforge_core::layout::WireTokenKind::Shape);
                        lines.push(encode_line_to_hx(
                            ctrl,
                            false,
                            hyperlink_entries,
                            options,
                            sink,
                        )?);
                    }
                    Control::Ellipse { .. } => {
                        ledger.token(hwpforge_core::layout::WireTokenKind::Shape);
                        ellipses.push(encode_ellipse_to_hx(
                            ctrl,
                            false,
                            hyperlink_entries,
                            options,
                            sink,
                        )?);
                    }
                    Control::Polygon { .. } => {
                        ledger.token(hwpforge_core::layout::WireTokenKind::Shape);
                        polygons.push(encode_polygon_to_hx(
                            ctrl,
                            false,
                            hyperlink_entries,
                            options,
                            sink,
                        )?);
                    }
                    Control::Arc { .. } => {
                        ledger.token(hwpforge_core::layout::WireTokenKind::Shape);
                        let hx = encode_arc_to_hx(ctrl, false, hyperlink_entries, options, sink)?;
                        if hx.axis_endpoints {
                            let from = super::shapes::serialize_with_root(&hx, "hp:ellipse")?;
                            let to = super::shapes::serialize_arc(&hx)?;
                            hyperlink_entries.push((from, to));
                        }
                        ellipses.push(hx);
                    }
                    Control::Curve { .. } => {
                        ledger.token(hwpforge_core::layout::WireTokenKind::Shape);
                        curves.push(encode_curve_to_hx(
                            ctrl,
                            false,
                            hyperlink_entries,
                            options,
                            sink,
                        )?);
                    }
                    Control::ConnectLine { .. } => {
                        ledger.token(hwpforge_core::layout::WireTokenKind::Shape);
                        connect_lines.push(encode_connect_line_to_hx(
                            ctrl,
                            false,
                            hyperlink_entries,
                            options,
                            sink,
                        )?);
                    }
                    Control::Equation { .. } => {
                        ledger.token(hwpforge_core::layout::WireTokenKind::Equation);
                        equations.push(encode_equation_to_hx(ctrl)?);
                    }
                    Control::Chart { .. } | Control::EmbeddedChart { .. }
                        if sink.in_master_page =>
                    {
                        // 바탕쪽 part 의 차트 부품을 패키지에 올리는 경로가 없다
                        // (sublist 의 차트 목록은 버려지고, 번호도 본문 차트와
                        // 겹친다). 참조를 쓰지 않고 손실로 보고한다.
                        // 이것을 실패시키는 것: 이 갈래를 지우기
                        // (`master_page_chart_is_reported_not_referenced`).
                        sink.content_lost(
                            ctrl.kind_name(),
                            "a chart inside a master page cannot be written; left out of the \
                             output"
                                .to_string(),
                        );
                        ledger.mark_cache_inadmissible("unencodable control skipped");
                        continue;
                    }
                    Control::Chart { .. } => {
                        // 디코더가 chart 를 문단 꼬리로 재배치 (문서화)
                        // — raw 위치 손실을 cache equality 로 세탁하지 않는다.
                        ledger.mark_cache_inadmissible("chart emission reorders content");
                        let chart_ref = sink.add_chart(generate_chart_xml(ctrl)?);
                        switches.push(encode_chart_switch(ctrl, &chart_ref));
                    }
                    Control::EmbeddedChart { chart_xml, ole_bytes, width, height, placement } => {
                        // The OOXML chart `<hp:pos>` template is fixed-floating;
                        // only the anchor offsets are sourced from placement.
                        let (chart_horz_offset, chart_vert_offset) = placement
                            .as_ref()
                            .map(|p| (p.horz_offset.as_i32(), p.vert_offset.as_i32()))
                            .unwrap_or((0, 0));
                        ledger.mark_cache_inadmissible("chart emission reorders content");
                        let chart_ref = sink.add_chart(chart_xml.clone());
                        let ole_item_id = sink.add_ole(ole_bytes.clone());

                        // Serde cannot express the `<hp:switch><hp:case>…
                        // </hp:case><hp:default>…</hp:default></hp:switch>`
                        // shape (HxRunSwitch only models the `<hp:case>`
                        // arm). Emit the full switch as a marker-replaced
                        // run XML, mirroring the Hyperlink pattern.
                        let field_id = sink.next_field_id();
                        let marker = next_marker("HWPECH", field_id);
                        let real_xml = build_embedded_chart_run_xml(
                            char_pr_id_ref,
                            &chart_ref,
                            &ole_item_id,
                            width.as_i32(),
                            height.as_i32(),
                            chart_horz_offset,
                            chart_vert_offset,
                            super::shapes::placement_z_order(placement.as_ref()),
                        );
                        let marker_run_xml =
                            super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                        hyperlink_entries.push((marker_run_xml, real_xml));
                        texts.push(HxText::new(marker));
                    }
                    Control::Hyperlink { text, url } => {
                        // Hyperlinks require interleaved ctrl-text-ctrl inside a
                        // single <hp:run> (fieldBegin → text → fieldEnd). Serde
                        // cannot express this ordering, so we emit a placeholder
                        // run with a unique marker and replace it after
                        // serialization in `encode_section`.
                        // Normalize the URL scheme before encoding. Schemeless
                        // bare domains (e.g. `www.go.kr`) are promoted to
                        // `http://`; only explicitly unsafe schemes
                        // (`javascript:`, `data:`, `file:`, …) are rejected.
                        let Some(safe_url) = super::normalize_hyperlink_url(url) else {
                            return Err(crate::error::HwpxError::InvalidStructure {
                                detail: format!(
                                    "Unsafe URL scheme in hyperlink: '{url}'. Only http://, https://, and mailto: are allowed."
                                ),
                            });
                        };
                        ledger.folded_field([text]);
                        let field_id = sink.next_field_id();
                        let marker = next_marker("HWPHL", field_id);
                        let real_xml =
                            build_hyperlink_run_xml(text, &safe_url, char_pr_id_ref, field_id);
                        // The marker run will serialize to something like
                        // <hp:run charPrIDRef="N"><hp:t>__HWPFORGE_HYPERLINK_0__</hp:t></hp:run>
                        // We record the full serialized marker run pattern so the
                        // replacement in encode_section is exact.
                        let marker_run_xml =
                            super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                        hyperlink_entries.push((marker_run_xml, real_xml));
                        texts.push(HxText::new(marker));
                    }
                    Control::Dutmal {
                        main_text,
                        sub_text,
                        position,
                        sz_ratio,
                        align,
                        metadata,
                    } => {
                        ledger.token(hwpforge_core::layout::WireTokenKind::Other);
                        dutmals.push(encode_dutmal_to_hx(
                            main_text,
                            sub_text,
                            *position,
                            *sz_ratio,
                            *align,
                            metadata.option,
                        ));
                    }
                    Control::Compose {
                        compose_text,
                        circle_type,
                        char_sz,
                        compose_type,
                        char_pr_ids,
                    } => {
                        ledger.token(hwpforge_core::layout::WireTokenKind::Other);
                        if let Some(refs) = &sink.references {
                            for id in char_pr_ids
                                .iter()
                                .take(super::wire_rules::COMPOSE_CHAR_PR_LIMIT)
                                .filter(|id| **id != u32::MAX)
                            {
                                refs.char_index(*id)?;
                            }
                        }
                        composes.push(encode_compose_to_hx(
                            compose_text,
                            circle_type,
                            *char_sz,
                            compose_type,
                            char_pr_ids,
                        ));
                    }
                    Control::IndexMark { .. }
                    | Control::NewNumber { .. }
                    | Control::PageHiding { .. }
                    | Control::Bookmark { bookmark_type: BookmarkType::Point, .. } => {
                        if let Some(hx_ctrl) =
                            encode_control_to_ctrl(ctrl, hyperlink_entries, options, sink)?
                        {
                            ledger.token(match ctrl.as_ref() {
                                Control::NewNumber { .. } => {
                                    hwpforge_core::layout::WireTokenKind::NewNumber
                                }
                                Control::PageHiding { .. } => {
                                    hwpforge_core::layout::WireTokenKind::PageHiding
                                }
                                Control::Bookmark { .. } => {
                                    hwpforge_core::layout::WireTokenKind::Bookmark
                                }
                                _ => hwpforge_core::layout::WireTokenKind::Other,
                            });
                            ctrls.push(hx_ctrl);
                        } else {
                            // NewNumberKind::Unknown 등 — 방출 스킵 = 내용 손실
                            // + 기하 stale.
                            sink.content_lost(
                                ctrl.kind_name(),
                                "no HWPX form for this control (e.g. a new number of unknown \
                                 kind); left out of the output"
                                    .to_string(),
                            );
                            ledger.mark_cache_inadmissible("unencodable control skipped");
                        }
                    }
                    Control::Bookmark { name, bookmark_type }
                        if *bookmark_type == BookmarkType::SpanStart =>
                    {
                        ledger.token(hwpforge_core::layout::WireTokenKind::FieldBegin);
                        let field_id = sink.next_field_id();
                        sink.bookmark_span_ids.insert(name.clone(), field_id);
                        let marker = next_marker("HWPBM", field_id);
                        let real_xml =
                            build_bookmark_span_start_run_xml(name, char_pr_id_ref, field_id);
                        let marker_run_xml =
                            super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                        hyperlink_entries.push((marker_run_xml, real_xml));
                        texts.push(HxText::new(marker));
                    }
                    Control::Bookmark { name, bookmark_type }
                        if *bookmark_type == BookmarkType::SpanEnd =>
                    {
                        if let Some(field_id) = sink.bookmark_span_ids.remove(name) {
                            ledger.token(hwpforge_core::layout::WireTokenKind::FieldEnd);
                            let marker = next_marker("HWPBE", field_id);
                            let real_xml =
                                build_bookmark_span_end_run_xml(char_pr_id_ref, field_id);
                            let marker_run_xml =
                                super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                            hyperlink_entries.push((marker_run_xml, real_xml));
                            texts.push(HxText::new(marker));
                        } else {
                            // 무짝 SpanEnd 방출 스킵 — choke 경유 (v5 변경 4).
                            sink.content_lost(
                                "bookmark_span",
                                format!("unmatched bookmark span end: {name}"),
                            );
                            ledger.mark_cache_inadmissible("unmatched bookmark span end");
                        }
                    }
                    Control::FieldBoundary { boundary } => {
                        use hwpforge_core::control::FieldBoundary;
                        if !field_boundary_is_encodable(boundary) {
                            sink.content_lost(
                                "field_boundary",
                                "unsupported field boundary parameter".into(),
                            );
                            ledger.mark_cache_inadmissible("unsupported field boundary");
                            continue;
                        }
                        let annotation_xml = match boundary {
                            FieldBoundary::Start(start) => start
                                .annotation
                                .as_ref()
                                .map(|paragraphs| {
                                    encode_memo_sublist(
                                        paragraphs,
                                        hyperlink_entries,
                                        options,
                                        sink,
                                    )
                                })
                                .transpose()?
                                .unwrap_or_default(),
                            _ => String::new(),
                        };
                        let Some(real_xml) =
                            build_field_boundary_xml(boundary, &annotation_xml, char_pr_id_ref)
                        else {
                            // The same builder accepted this boundary before annotation encoding.
                            return Err(HwpxError::InvalidStructure {
                                detail: "Accepted field boundary failed XML construction".into(),
                            });
                        };
                        ledger.token(match boundary {
                            FieldBoundary::Start(_) => {
                                hwpforge_core::layout::WireTokenKind::FieldBegin
                            }
                            FieldBoundary::End { .. } => {
                                hwpforge_core::layout::WireTokenKind::FieldEnd
                            }
                            _ => unreachable!("builder rejected unknown boundary"),
                        });
                        let field_id = hyperlink_entries.len();
                        let marker = next_marker("HWPFB", field_id);
                        let marker_run_xml =
                            super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                        hyperlink_entries.push((marker_run_xml, real_xml));
                        texts.push(HxText::new(marker));
                    }
                    Control::Field { field_type, hint_text, help_text, name, display_text } => {
                        let field_id = sink.next_field_id();
                        let marker = next_marker("HWPFD", field_id);
                        let hint = hint_text.as_deref().unwrap_or("");
                        // 본문 = 미채움이면 힌트.
                        ledger.folded_field([if display_text.is_empty() {
                            hint
                        } else {
                            display_text
                        }]);
                        let real_xml = build_field_run_xml(
                            field_type,
                            hint,
                            help_text.as_deref().unwrap_or(""),
                            name.as_deref().unwrap_or(""),
                            display_text,
                            char_pr_id_ref,
                            field_id,
                        );
                        let marker_run_xml =
                            super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                        hyperlink_entries.push((marker_run_xml, real_xml));
                        texts.push(HxText::new(marker));
                    }
                    // LOSSY: The DateCodeField and
                    // UnknownSummary arms below emit SUMMERY-shaped XML as a
                    // *best-effort* HWPX surrogate. HWPX has no native counterpart
                    // for `%smr` unknown tokens or `%dte` format patterns.
                    // Round-tripping through HWPX → Core decoder normalises these
                    // back as `Field(ModifiedTime/CreatedTime)` (for
                    // DateCodeField) or `UnknownSummary` (for UnknownSummary), so
                    // the original Core variant is NOT preserved.
                    //
                    // PathField is NO LONGER LOSSY — see the
                    // arm further below which emits Hancom-native
                    // `type="PATH"` with `Format=` param and a distinct fieldid.
                    Control::UnknownSummary { token, display_text } => {
                        ledger.folded_field([display_text]);
                        let field_id = sink.next_field_id();
                        let marker = next_marker("HWPFD", field_id);
                        // unknown token — assume Hancom
                        // recomputes (editable="1"). Matches pre-fix behavior.
                        // Carry the cached resolved value in the
                        // body (empty body → 한컴 recovery warning).
                        let real_xml = build_summary_run_xml_raw(
                            token,
                            display_text,
                            "",
                            char_pr_id_ref,
                            1_000_000_000_u64 + field_id as u64,
                            true,
                        );
                        let marker_run_xml =
                            super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                        hyperlink_entries.push((marker_run_xml, real_xml));
                        texts.push(HxText::new(marker));
                    }
                    Control::DateCodeField { is_time_mode, display_text, .. } => {
                        ledger.folded_field([display_text]);
                        // LOSSY: %dte → SUMMERY mapping; raw_trailer is discarded.
                        // Round-trip through HWPX comes back as `Field(ModifiedTime)`
                        // or `Field(CreatedTime)` — proven by
                        // `lossy_roundtrip_datecodefield_{date,time}_becomes_*` tests.
                        let field_id = sink.next_field_id();
                        let marker = next_marker("HWPFD", field_id);
                        let token: &str =
                            if *is_time_mode { "$createtime" } else { "$modifiedtime" };
                        // Emit the cached resolved date/time as the
                        // body (the raw format pattern was never a valid display
                        // value — an empty/garbage body triggers the 한컴
                        // recovery warning).
                        // both $createtime / $modifiedtime
                        // are recomputed by Hancom (editable="1").
                        let real_xml = build_summary_run_xml_raw(
                            token,
                            display_text,
                            "",
                            char_pr_id_ref,
                            1_000_000_000_u64 + field_id as u64,
                            true,
                        );
                        let marker_run_xml =
                            super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                        hyperlink_entries.push((marker_run_xml, real_xml));
                        texts.push(HxText::new(marker));
                    }
                    Control::PathField { command, display_text } => {
                        ledger.folded_field([display_text]);
                        // LOSSLESS emit. The prior SUMMERY
                        // surrogate (mapped %pat → type="SUMMERY") triggered the
                        // Hancom "low security level — content recovered"
                        // warning because native files emit
                        // type="PATH" with `Format=` param, `fieldid=628121972`,
                        // and `editable="0"`. We now emit the wire shape
                        // directly. The cached resolved path is
                        // carried in the body (an empty body still triggers the
                        // recovery warning); 한컴 recomputes `$P$F` on save.
                        let field_id = sink.next_field_id();
                        let marker = next_marker("HWPFD", field_id);
                        let real_xml = build_path_field_run_xml_raw(
                            command.wire_command(),
                            display_text,
                            char_pr_id_ref,
                            1_000_000_000_u64 + field_id as u64,
                        );
                        let marker_run_xml =
                            super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                        hyperlink_entries.push((marker_run_xml, real_xml));
                        texts.push(HxText::new(marker));
                    }
                    Control::PageNumber { number } => {
                        ledger.token(hwpforge_core::layout::WireTokenKind::PageNumber);
                        let marker = next_marker("HWPPN", hyperlink_entries.len());
                        let real_xml = format!(
                            r#"<hp:run charPrIDRef="{char_pr_id_ref}">{}<hp:t/></hp:run>"#,
                            header_footer::build_page_number_xml(number),
                        );
                        let marker_xml =
                            super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                        hyperlink_entries.push((marker_xml, real_xml));
                        texts.push(HxText::new(marker));
                    }
                    Control::InlinePageNumber { kind, .. } => {
                        // atno inline page number renders as <hp:autoNum
                        // numType="PAGE"|"TOTAL_PAGE">. Unknown flag values are
                        // skipped to avoid fabricating semantics (TotalPages/Unknown must not
                        // collapse to CurrentPage).
                        let Some(real_xml) = build_autonum_run_xml(char_pr_id_ref, *kind) else {
                            ledger.mark_cache_inadmissible("unencodable control skipped");
                            continue;
                        };
                        ledger.token(hwpforge_core::layout::WireTokenKind::AutoNumber);
                        let field_id = sink.next_field_id();
                        let marker = next_marker("HWPFD", field_id);
                        let marker_run_xml =
                            super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                        hyperlink_entries.push((marker_run_xml, real_xml));
                        texts.push(HxText::new(marker));
                    }
                    Control::AutoNumber { kind, num, format } => {
                        // A caption number, written as Hancom
                        // writes it (`<hp:autoNum>` in its own run).
                        let Some(real_xml) =
                            build_auto_number_run_xml(char_pr_id_ref, *kind, *num, format)
                        else {
                            ledger.mark_cache_inadmissible("unencodable control skipped");
                            continue;
                        };
                        ledger.token(hwpforge_core::layout::WireTokenKind::AutoNumber);
                        let field_id = sink.next_field_id();
                        let marker = next_marker("HWPFD", field_id);
                        let marker_run_xml =
                            super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                        hyperlink_entries.push((marker_run_xml, real_xml));
                        texts.push(HxText::new(marker));
                    }
                    Control::CrossRef {
                        target,
                        ref_type,
                        content_type,
                        as_hyperlink,
                        display_text,
                    } => {
                        // display_text 는 caller 가
                        // 채워야 하는 visible body. 비어 있으면 target 의
                        // as_display() 로 fallback 하여 사용자가 직접 build 한
                        // CrossRef (no body) 도 한컴이 인식할 최소 text 를 갖
                        // 도록 한다.
                        let fallback_text = target.as_display();
                        let visible_text = if display_text.is_empty() {
                            fallback_text.as_str()
                        } else {
                            display_text.as_str()
                        };
                        ledger.folded_field([visible_text]);
                        let field_id = sink.next_field_id();
                        let marker = next_marker("HWPXR", field_id);
                        let real_xml = build_crossref_run_xml(
                            target,
                            visible_text,
                            ref_type,
                            content_type,
                            *as_hyperlink,
                            char_pr_id_ref,
                            field_id,
                        );
                        let marker_run_xml =
                            super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                        hyperlink_entries.push((marker_run_xml, real_xml));
                        texts.push(HxText::new(marker));
                    }
                    Control::Memo { content, anchor_runs, metadata } => {
                        if anchor_runs.iter().any(|r| r.content.plain_text().is_none()) {
                            // 비텍스트 anchor run 은 방출에서 버려짐
                            // (memo.rs) — 기하 stale.
                            sink.content_lost(
                                "memo_anchor",
                                "non-text memo anchor runs have no supported HWPX form; omitted"
                                    .to_string(),
                            );
                            ledger.mark_cache_inadmissible("memo anchor drops non-text runs");
                        }
                        ledger.folded_field(
                            anchor_runs.iter().filter_map(|r| r.content.plain_text()),
                        );
                        let field_id = sink.next_field_id();
                        let marker = next_marker("HWPME", field_id);
                        let sublist_xml =
                            encode_memo_sublist(content, hyperlink_entries, options, sink)?;
                        let anchor_xml = build_memo_anchor_xml(anchor_runs, sink)?;
                        let real_xml = build_memo_run_xml(
                            &sublist_xml,
                            &anchor_xml,
                            metadata,
                            char_pr_id_ref,
                            field_id,
                            options.memo_create_time,
                        );
                        let marker_run_xml =
                            super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                        hyperlink_entries.push((marker_run_xml, real_xml));
                        texts.push(HxText::new(marker));
                    }
                    Control::Group { .. } => {
                        ledger.token(hwpforge_core::layout::WireTokenKind::Shape);
                        // Group (묶음 객체) → <hp:container>. Serde cannot
                        // express the heterogeneous child shapes, in stored order,
                        // inside the container, so we build the full fragment
                        // and inject it via the marker-substitution path
                        // (mirroring hyperlink/memo/chart).
                        let container_xml = super::shapes::encode_group_to_xml(
                            ctrl,
                            0,
                            hyperlink_entries,
                            options,
                            sink,
                        )?;
                        let field_id = sink.next_field_id();
                        let marker = next_marker("HWPGRP", field_id);
                        let real_xml = format!(
                            r#"<hp:run charPrIDRef="{char_pr_id_ref}">{container_xml}</hp:run>"#,
                        );
                        let marker_run_xml =
                            super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                        hyperlink_entries.push((marker_run_xml, real_xml));
                        texts.push(HxText::new(marker));
                    }
                    Control::TextArt { .. } => {
                        ledger.token(hwpforge_core::layout::WireTokenKind::Shape);
                        // TextArt (글맵시) → <hp:textart>. Serde cannot express
                        // the fixed corner-point block + <hp:textartPr> shape
                        // and the scaMatrix entries are derived, so we build the
                        // full fragment and inject it via the marker-substitution
                        // path (mirroring group/chart/hyperlink).
                        let textart_xml = super::shapes::encode_text_art_to_xml(ctrl, false)?;
                        let field_id = sink.next_field_id();
                        let marker = next_marker("HWPTAT", field_id);
                        let real_xml = format!(
                            r#"<hp:run charPrIDRef="{char_pr_id_ref}">{textart_xml}</hp:run>"#,
                        );
                        let marker_run_xml =
                            super::wire_rules::placeholder_run_key(char_pr_id_ref, &marker);
                        hyperlink_entries.push((marker_run_xml, real_xml));
                        texts.push(HxText::new(marker));
                    }
                    Control::Unknown { tag, .. } => {
                        // 방출할 wire 형태가 없다 — 내용 손실로 보고하고 기하
                        // stale (skipped emission 은 캐시 무효).
                        sink.content_lost(
                            ctrl.kind_name(),
                            format!(
                                "unrecognized control {tag:?} has no HWPX form; left out of \
                                 the output"
                            ),
                        );
                        ledger.mark_cache_inadmissible("unencodable control skipped");
                        continue;
                    }
                    _ => {
                        // 이 버전이 모르는 미래 Control 변형 — 동일.
                        sink.content_lost(
                            ctrl.kind_name(),
                            "control kind unknown to this encoder; left out of the output"
                                .to_string(),
                        );
                        ledger.mark_cache_inadmissible("unencodable control skipped");
                        continue;
                    }
                }
            }
            _ => {
                // 이 버전이 모르는 미래 RunContent 변형 (non_exhaustive enum)
                // — 내용 손실로 보고하고 기하 stale (Control `_` arm 과 대칭).
                sink.content_lost(
                    "run_content",
                    "run content kind unknown to this encoder; left out of the output".to_string(),
                );
                ledger.mark_cache_inadmissible("unencodable run content skipped");
                continue;
            }
        }

        sink.projection_path = saved_projection_path;
        result.push(HxRun {
            origin: 0,
            char_pr_id_ref,
            sec_pr,
            texts,
            tables,
            pictures,
            ctrls,
            rects,
            lines,
            ellipses,
            polygons,
            curves,
            connect_lines,
            equations,
            switches,
            title_mark: None,
            dutmals,
            composes,
            containers: Vec::new(),
            textarts: Vec::new(),
            child_order: Vec::new(),
        });
        if let (RunContent::Text(text), Some(fragments)) = (&run.content, fragments) {
            for (start, end, id) in fragments.into_iter().skip(1) {
                let mut output = result.last().unwrap().clone();
                output.sec_pr = None;
                output.char_pr_id_ref = sink.output_id("charPr", id.get())?;
                let text = &text[start..end];
                output.texts = if requires_inline_text_markup(text) {
                    let marker = next_marker("HWPTXT", id.get());
                    hyperlink_entries
                        .push((format!(r#"<hp:t>{marker}</hp:t>"#), build_text_element_xml(text)));
                    vec![HxText::new(marker)]
                } else {
                    vec![HxText::new(text.to_string())]
                };
                result.push(output);
            }
        }
    }

    // Every run was left out (a control with no HWPX form, a master page
    // chart …): keep one empty run in the first run's character shape, so
    // the paragraph is not written without a run (XSD requires one).
    // 이것을 실패시키는 것: 이 블록을 지우기
    // (`master_page_chart_only_paragraph_keeps_an_empty_run`).
    if result.is_empty() {
        if let Some(first) = runs.first() {
            result.push(HxRun {
                origin: 0,
                char_pr_id_ref: sink.output_id("charPr", first.char_shape_id.get())?,
                sec_pr: None,
                texts: Vec::new(),
                tables: Vec::new(),
                pictures: Vec::new(),
                ctrls: Vec::new(),
                rects: Vec::new(),
                lines: Vec::new(),
                ellipses: Vec::new(),
                polygons: Vec::new(),
                equations: Vec::new(),
                switches: Vec::new(),
                title_mark: None,
                dutmals: Vec::new(),
                composes: Vec::new(),
                curves: Vec::new(),
                connect_lines: Vec::new(),
                containers: Vec::new(),
                textarts: Vec::new(),
                child_order: Vec::new(),
            });
        }
    }

    // If we need to inject secPr but there were no non-control runs,
    // create a synthetic empty run to carry it.
    if inject_sec_pr && !sec_pr_injected {
        if let Some(ps) = page_settings {
            result.insert(
                0,
                HxRun {
                    origin: 0,
                    // 이것을 실패시키는 것: secPr carrier에 글자 모양 0을 새로 지정하기.
                    char_pr_id_ref: sink.output_id(
                        "charPr",
                        runs.first().map_or(0, |first| first.char_shape_id.get()),
                    )?,
                    sec_pr: Some(build_sec_pr(ps, text_direction)),
                    texts: Vec::new(),
                    tables: Vec::new(),
                    pictures: Vec::new(),
                    ctrls: Vec::new(),
                    rects: Vec::new(),
                    lines: Vec::new(),
                    ellipses: Vec::new(),
                    polygons: Vec::new(),
                    equations: Vec::new(),
                    switches: Vec::new(),
                    title_mark: None,
                    dutmals: Vec::new(),
                    composes: Vec::new(),
                    curves: Vec::new(),
                    connect_lines: Vec::new(),
                    containers: Vec::new(),
                    textarts: Vec::new(),
                    child_order: Vec::new(),
                },
            );
        }
    }

    sink.projection_path = paragraph_projection_path;
    Ok(result)
}

fn note_payload(
    inst_id: Option<hwpforge_core::ObjectId>,
    number: u32,
    sub_list: HxSubList,
) -> HxFootNote {
    HxFootNote {
        number: Some(number),
        suffix_char: Some("41".to_string()),
        inst_id: inst_id.map(hwpforge_core::ObjectId::value),
        sub_list,
    }
}

/// Converts a Core Control (Footnote/Endnote) to `HxCtrl`.
///
/// Returns `None` for non-ctrl controls (TextBox, Unknown).
fn encode_control_to_ctrl(
    ctrl: &Control,
    hyperlink_entries: &mut Vec<(String, String)>,
    options: EncodeOptions,
    sink: &mut DocumentEncodeContext,
) -> HwpxResult<Option<HxCtrl>> {
    match ctrl {
        Control::Footnote { inst_id, paragraphs } => {
            if let Some(id) = inst_id {
                super::object_ids::record("footnote", id.value());
            }
            let num =
                *sink.note_numbers.get(&(std::ptr::from_ref(ctrl) as usize)).ok_or_else(|| {
                    HwpxError::InvalidStructure {
                        detail: "footnote missing from pre-serialization traversal".to_string(),
                    }
                })?;
            sink.enter(crate::decoder::PathSeg::Footnote);
            let sub_list_result =
                encode_paragraphs_to_sublist(paragraphs, hyperlink_entries, options, sink);
            let result = sub_list_result.map(|mut sub_list| {
                report_note_head(
                    inject_note_autonum_head(&mut sub_list, "FOOTNOTE", num),
                    "footnote",
                    sink,
                );
                HxCtrl {
                    foot_note: Some(note_payload(*inst_id, num, sub_list)),
                    ..Default::default()
                }
            });
            sink.leave();
            result.map(Some)
        }
        Control::Endnote { inst_id, paragraphs } => {
            if let Some(id) = inst_id {
                super::object_ids::record("endnote", id.value());
            }
            let num =
                *sink.note_numbers.get(&(std::ptr::from_ref(ctrl) as usize)).ok_or_else(|| {
                    HwpxError::InvalidStructure {
                        detail: "endnote missing from pre-serialization traversal".to_string(),
                    }
                })?;
            sink.enter(crate::decoder::PathSeg::Endnote);
            let sub_list_result =
                encode_paragraphs_to_sublist(paragraphs, hyperlink_entries, options, sink);
            let result = sub_list_result.map(|mut sub_list| {
                report_note_head(
                    inject_note_autonum_head(&mut sub_list, "ENDNOTE", num),
                    "endnote",
                    sink,
                );
                HxCtrl {
                    end_note: Some(note_payload(*inst_id, num, sub_list)),
                    ..Default::default()
                }
            });
            sink.leave();
            result.map(Some)
        }
        Control::Bookmark { name, bookmark_type: BookmarkType::Point } => Ok(Some(HxCtrl {
            bookmark: Some(HxBookmark { name: name.clone() }),
            ..Default::default()
        })),
        Control::IndexMark { primary, secondary } => Ok(Some(HxCtrl {
            indexmark: Some(HxIndexMark {
                first_key: primary.clone(),
                second_key: secondary.clone(),
            }),
            ..Default::default()
        })),
        // 새 번호 지정 → `<hp:newNum num numType/>` (한컴 실측 형태).
        // kind Unknown 은 인코딩하지 않는다 — 미지 wire 값에 타입을 지어내는
        // 것이 fake support (atno Unknown 스킵과 동일 원칙).
        Control::NewNumber { kind, number } => {
            let num_type = match kind {
                NewNumberKind::Page => "PAGE",
                NewNumberKind::Footnote => "FOOTNOTE",
                NewNumberKind::Endnote => "ENDNOTE",
                NewNumberKind::Picture => "PICTURE",
                NewNumberKind::Table => "TABLE",
                NewNumberKind::Equation => "EQUATION",
                _ => return Ok(None),
            };
            Ok(Some(HxCtrl {
                new_num: Some(HxNewNum { num: *number, num_type: num_type.to_string() }),
                ..Default::default()
            }))
        }
        // 감추기 → `<hp:pageHiding 6속성/>` (한컴 실측 형태 — 전 속성 병기).
        Control::PageHiding {
            hide_header,
            hide_footer,
            hide_master_page,
            hide_border,
            hide_fill,
            hide_page_num,
        } => Ok(Some(HxCtrl {
            page_hiding: Some(HxPageHiding {
                hide_header: u8::from(*hide_header),
                hide_footer: u8::from(*hide_footer),
                hide_master_page: u8::from(*hide_master_page),
                hide_border: u8::from(*hide_border),
                hide_fill: u8::from(*hide_fill),
                hide_page_num: u8::from(*hide_page_num),
            }),
            ..Default::default()
        })),
        _ => Ok(None),
    }
}

/// 주입 결과 — 공통 note builder가 경고로 표면화한다.
pub(crate) enum NoteHeadInjection {
    /// 주입 완료. `cache_dropped` = 어긋나게 될 lineseg 캐시를 드롭했는지.
    Injected {
        /// fail-closed 드롭 발생 여부.
        cache_dropped: bool,
    },
    /// autoNum 머리가 이미 있어(native fused run 등) 주입 불필요.
    AlreadyPresent,
}

/// 각주/미주 본문 첫 문단에 별도 autoNum 머리와 공백 run을 선두 주입한다.
/// 제목 표식이 있는 본문 run도 값과 순서를 유지한다. 저장 순서는 한컴과 다를 수 있다.
///
/// 한컴 native 는 본문 첫 run 안에 `<hp:ctrl><hp:autoNum …>` 를 두지만,
/// `HxRun` 직렬화는 texts 가 ctrls 보다 앞이라 같은 run 에 넣으면 순서가
/// 뒤집힌다 — **별도 선행 run** 으로 주입한다 (run 순서는 Vec 보존).
///
/// **본문 run 은 절대 수정하지 않는다**: 본문 첫 텍스트는
/// 인라인 치환 마커(`__HWPTXT_…__` 등)일 수 있어, 문자 하나만 붙여도 치환
/// 키가 깨져 최종 XML 에 내부 마커가 유출된다. 한컴형 번호-본문 간격은
/// 공백 하나를 담은 **별도 텍스트 run** 으로 방출한다 (공백 전용 run 은
/// ws-only 보존 수정(`prepare_body_text_for_serde`)으로 왕복에서도 안전).
fn inject_note_autonum_head(
    sub_list: &mut HxSubList,
    num_type: &str,
    num: u32,
) -> NoteHeadInjection {
    let Some(first_para) = sub_list.paragraphs.first_mut() else {
        return NoteHeadInjection::AlreadyPresent;
    };
    // 이미 autoNum 머리가 있으면(native fused run 등) 중복 주입하지 않는다.
    let already = first_para.runs.iter().any(|r| r.ctrls.iter().any(|c| c.auto_num.is_some()));
    if already {
        return NoteHeadInjection::AlreadyPresent;
    }
    let char_pr_id_ref = first_para.runs.first().map(|r| r.char_pr_id_ref).unwrap_or_default();
    let head = note_head_run(
        char_pr_id_ref,
        HxCtrl {
            auto_num: Some(HxAutoNum {
                num,
                num_type: num_type.to_string(),
                auto_num_format: Some(HxAutoNumFormat {
                    format_type: "DIGIT".to_string(),
                    user_char: String::new(),
                    prefix_char: String::new(),
                    suffix_char: ")".to_string(),
                    supscript: "0".to_string(),
                }),
            }),
            ..Default::default()
        },
    );
    let spacer = note_spacer_run(char_pr_id_ref);
    first_para.runs.insert(0, spacer);
    first_para.runs.insert(0, head);
    // fail-closed: 주입된 head(8 유닛)+spacer(1 유닛)는 이 문단의
    // 기존 lineseg 캐시(textpos)와 어긋난다 — 어긋난 캐시를 무음 방출하는
    // 대신 드롭한다. 앞선 제목 빌드에서 이미 제거했으면 중복 보고하지 않는다.
    // 직접 받은 fused autoNum은 `already` 검사에서 반환한다.
    NoteHeadInjection::Injected { cache_dropped: first_para.linesegarray.take().is_some() }
}

/// [`inject_note_autonum_head`] 결과를 typed 경고로 표면화한다.
fn report_note_head(outcome: NoteHeadInjection, kind: &str, sink: &mut DocumentEncodeContext) {
    match outcome {
        NoteHeadInjection::Injected { cache_dropped: true } => {
            sink.cache_dropped(format!(
                "{kind} body lineseg cache dropped: injected autoNum head shifts textpos"
            ));
        }
        NoteHeadInjection::Injected { cache_dropped: false }
        | NoteHeadInjection::AlreadyPresent => {}
    }
}

/// autoNum 컨트롤만 담는 선행 run.
fn note_head_run(char_pr_id_ref: u32, ctrl: HxCtrl) -> HxRun {
    HxRun {
        origin: 0,
        char_pr_id_ref,
        sec_pr: None,
        texts: Vec::new(),
        tables: Vec::new(),
        pictures: Vec::new(),
        ctrls: vec![ctrl],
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

/// 번호-본문 간격용 공백 한 글자 run (본문 불변 원칙의 짝).
fn note_spacer_run(char_pr_id_ref: u32) -> HxRun {
    let mut run = note_head_run(char_pr_id_ref, HxCtrl::default());
    run.ctrls.clear();
    run.texts = vec![HxText::new(" ")];
    run
}

/// 단일 종류(각주 또는 미주)의 번호 카운터.
///
/// `take()` 가 현재 번호를 부여하고 나서 증가를 시도한다 — 증가 overflow 는
/// **고갈 표시**로만 남기고, 다음 `take()` 에서 오류를 낸다. `u32::MAX` 번호
/// 자체는 wire-유효(u32)하므로 부여할 수 있어야 한다 (off-by-one:
/// 부여 전 `checked_add` 는 첫 MAX note 부터 거부했다).
pub(crate) struct NoteCounter {
    next: u32,
    exhausted: bool,
}

impl NoteCounter {
    fn new(start: u32) -> Self {
        Self { next: start, exhausted: false }
    }

    /// 현재 번호를 부여하고 카운터를 전진시킨다.
    fn take(&mut self, kind: &str) -> HwpxResult<u32> {
        if self.exhausted {
            return Err(HwpxError::InvalidStructure {
                detail: format!("{kind} counter overflow (u32::MAX exhausted)"),
            });
        }
        let num = self.next;
        match num.checked_add(1) {
            Some(n) => self.next = n,
            None => self.exhausted = true,
        }
        Ok(num)
    }

    /// `NewNumber` 재시작 — wire 값 그대로 수용한다 (`hp:newNum@num` 은
    /// XSD 상 `xs:integer` — `0` 도 유효 wire 라 걸러내면 wire 와 재생성
    /// 캐시의 의미가 갈라진다. 값 검증은 Core validate 소관).
    fn restart(&mut self, n: u32) {
        self.next = n;
        self.exhausted = false;
    }
}

/// 각주/미주 번호 상태 — "다음에 부여할 번호" 모델.
///
/// - 문서 시작: **첫 섹션** `begin_num` 의 footnote/endnote 를 딱 한 번
///   반영한다 — header.xml `<hh:beginNum>` 실값이 첫 섹션에만 병합되는
///   디코더 계약의 대칭. 후속 섹션의 `begin_num` 은 무시된다 (`<hp:startNum>`
///   존재로 합성된 `1` 이 대부분이라 재시작으로 읽으면 왕복마다 리셋 —
///   비기본 실값이 무시될 때는 [`EncodeWarning::NoteRestartIgnored`] 로
///   표면화).
/// - `Control::NewNumber`(FOOTNOTE/ENDNOTE) 를 문서 순서에서 만나면 그 값으로
///   재시작 (다음 note 가 그 번호)
pub(crate) struct NoteNumbering {
    /// 각주 카운터.
    pub footnote: NoteCounter,
    /// 미주 카운터.
    pub endnote: NoteCounter,
}

impl NoteNumbering {
    /// 문서 시작 상태 (1 부터).
    pub(crate) fn new() -> Self {
        Self { footnote: NoteCounter::new(1), endnote: NoteCounter::new(1) }
    }

    /// 문서 시작 상태 — 첫 섹션 `begin_num`(= header `<hh:beginNum>` 병합
    /// 결과)의 명시적 시작 번호를 1회 반영한다. 값은 그대로 쓴다 — `0` 등
    /// 비정상 입력의 거부는 Core validate 소관 (wire 와 캐시가 갈라지는
    /// 무음 보정 금지).
    pub(crate) fn from_document_begin(begin: Option<&hwpforge_core::section::BeginNum>) -> Self {
        match begin {
            Some(b) => Self {
                footnote: NoteCounter::new(b.footnote),
                endnote: NoteCounter::new(b.endnote),
            },
            None => Self::new(),
        }
    }
}

/// Encodes a `Vec<Paragraph>` into `HxSubList` with standard defaults
/// (vertical alignment `TOP`).
pub(crate) fn encode_paragraphs_to_sublist(
    paragraphs: &[Paragraph],
    hyperlink_entries: &mut Vec<(String, String)>,
    options: EncodeOptions,
    sink: &mut DocumentEncodeContext,
) -> HwpxResult<HxSubList> {
    build_sublist(paragraphs, "TOP", hyperlink_entries, options, sink)
}

/// Encodes a `Vec<Paragraph>` into `HxSubList` with an explicit vertical
/// alignment token (`TOP`/`CENTER`/`BOTTOM`). Used by shape `drawText`
/// encoders that carry a Core `VerticalAlign` field.
pub(crate) fn encode_paragraphs_to_sublist_with_align(
    paragraphs: &[Paragraph],
    vert_align: &str,
    hyperlink_entries: &mut Vec<(String, String)>,
    options: EncodeOptions,
    sink: &mut DocumentEncodeContext,
) -> HwpxResult<HxSubList> {
    build_sublist(paragraphs, vert_align, hyperlink_entries, options, sink)
}

fn build_sublist(
    paragraphs: &[Paragraph],
    vert_align: &str,
    hyperlink_entries: &mut Vec<(String, String)>,
    options: EncodeOptions,
    sink: &mut DocumentEncodeContext,
) -> HwpxResult<HxSubList> {
    let parent_bookmarks = std::mem::take(&mut sink.bookmark_span_ids);
    let hx_paragraphs = paragraphs
        .iter()
        .enumerate()
        .map(|(idx, para)| {
            sink.enter(crate::decoder::PathSeg::NestedParagraph(idx));
            let result = build_paragraph(
                para,
                false,
                None,
                TextDirection::Horizontal,
                idx,
                hyperlink_entries,
                options,
                Vec::new(), // 서브리스트 문단(셀·머리말 등)엔 인코더 주입 컨트롤이 없다
                sink,
            );
            sink.leave();
            result
        })
        .collect::<HwpxResult<Vec<_>>>()?;

    sink.finish_bookmark_scope();
    sink.bookmark_span_ids = parent_bookmarks;
    Ok(HxSubList {
        id: String::new(),
        text_direction: "HORIZONTAL".to_string(),
        line_wrap: "BREAK".to_string(),
        vert_align: vert_align.to_string(),
        link_list_id_ref: 0,
        link_list_next_id_ref: 0,
        text_width: 0,
        text_height: 0,
        has_text_ref: 0,
        has_num_ref: 0,
        paragraphs: hx_paragraphs,
        has_stray_content: false,
    })
}

// Shape encoding functions are defined in `super::shapes`.
use super::shapes::{
    encode_arc_to_hx, encode_connect_line_to_hx, encode_curve_to_hx, encode_ellipse_to_hx,
    encode_line_to_hx, encode_polygon_to_hx, encode_rect_to_hx, encode_textbox_to_rect,
};

/// The memo `CreateDateTime` written when the memo has none: the time the
/// caller gave ([`super::EncodeOptions::with_memo_create_time`], seconds
/// since the Unix epoch), else the epoch itself. The encoder never reads
/// the clock: the same document always encodes to the same bytes.
/// Format `"YYYY-MM-DDTHH:MM:SSZ"`, as Hancom writes it.
fn memo_default_datetime(unix_secs: Option<u64>) -> String {
    let (y, mo, d, h, mi, s) = unix_to_ymdhms(unix_secs.unwrap_or(0));
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// Converts a Core `Caption` into an `HxCaption`.
///
/// `parent_width` is used for `lastWidth` (= parent object sz.width in HWPUNIT).
pub(crate) fn build_hx_caption(
    caption: &Caption,
    parent_width: i32,
    hyperlink_entries: &mut Vec<(String, String)>,
    options: EncodeOptions,
    sink: &mut DocumentEncodeContext,
) -> HwpxResult<HxCaption> {
    let side = match caption.side {
        CaptionSide::Left => "LEFT",
        CaptionSide::Right => "RIGHT",
        CaptionSide::Top => "TOP",
        CaptionSide::Bottom => "BOTTOM",
    }
    .to_string();

    let width = caption.width.map(|w| w.as_i32()).unwrap_or(parent_width);
    let gap = caption.gap.as_i32();
    sink.enter(crate::decoder::PathSeg::Caption);
    let sub_list_result =
        encode_paragraphs_to_sublist(&caption.paragraphs, hyperlink_entries, options, sink);
    sink.leave();
    let sub_list = sub_list_result?;

    // parent_width comes from HwpUnit::as_i32(), guaranteed non-negative
    // D: `fullSz` and a saved `lastWidth` other than the object width.
    // 이것을 실패시키는 것: 상수 0·부모 폭 복귀(`caption_full_size_and_last_width_round_trip`).
    let last_width = caption.last_width.map_or(parent_width, HwpUnit::as_i32).max(0) as u32;
    Ok(HxCaption { side, full_sz: u32::from(caption.full_size), width, gap, last_width, sub_list })
}

/// Generates a unique object-instance ID string for authored shapes that
/// carry no imported id.
///
/// # Id-space layout
///
/// HWPX `id`/`instid`/`fieldid`/`beginIDRef` integers are all read by Hancom
/// as **signed 32-bit**, so every emitted value must stay below `i32::MAX`
/// (locked by the `all_field_builders_emit_signed_i32_safe_begin_id` test).
/// The encoder partitions the positive `i32` range into disjoint bands:
///
/// | band base       | purpose                                   |
/// | --------------- | ----------------------------------------- |
/// | `1` (this fn)   | authored object `id`/`instid` (sequential)|
/// | `1_000_000_000` | summary / auto-num field `beginID`        |
/// | `1_100_000_000` | click-here field `beginID`                |
/// | `1_200_000_000` | bookmark span `beginID`                   |
/// | `1_300_000_000` | cross-reference field `beginID`           |
/// | `1_400_000_000` | path field `beginID`                      |
/// | `1_500_000_000` | memo field `beginID`                      |
/// | `1_6xx`–`2_028…` | per-builder `fieldid` UIDs               |
///
/// Cross-reference **targets** preserve their imported
/// [`ObjectId`](hwpforge_core::ObjectId) verbatim (see `picture`/`table`/
/// `equation`/group/text-art encoders) so the referencer's
/// `RefTarget::Object` resolves to the same `id`. Objects with no imported
/// id draw from the encode call's own allocator (
/// [`super::object_ids`]): it counts from 1 and skips every Core id in the
/// document, so the same document always gets the same ids, and the small
/// sequential values stay disjoint from every field band above.
pub(crate) fn generate_instid() -> String {
    super::object_ids::next_id().to_string()
}

/// Default inner cell margin (left/right: 510 ≈ 1.8mm, top/bottom: 141 ≈ 0.5mm).
pub(crate) const DEFAULT_CELL_MARGIN: HxTableMargin =
    HxTableMargin { left: 510, right: 510, top: 141, bottom: 141 };

/// Default outer table margin (283 ≈ 1mm on all sides).
const DEFAULT_OUT_MARGIN: HxTableMargin =
    HxTableMargin { left: 283, right: 283, top: 283, bottom: 283 };

/// `borderFillIDRef` for table cells (matches header.xml borderFill id=3).
pub(crate) const TABLE_BORDER_FILL_ID: u32 = 3;

// ── Linesegarray placeholder ─────────────────────────────────────

/// Default horizontal size for A4 with 30mm margins (59528 - 8504 - 8504).
const DEFAULT_HORZ_SIZE: i32 = 42520;

// NOTE: linesegarray is intentionally omitted from paragraph output.
// Previously we emitted a 1-seg placeholder, but 한글 uses lineseg data
// for justify alignment layout. Inaccurate values (1 seg for multi-line
// paragraphs) caused character overlap. Omitting it lets 한글 compute
// accurate linesegs from scratch on open.

// ── 한글 compatibility: secPr enrichment ────────────────────────

// ── Header/Footer/PageNumber injection ──────────────────────────

// Use the writer's acceptance rule before visiting children that would be discarded.
pub(crate) fn field_boundary_is_encodable(
    boundary: &hwpforge_core::control::FieldBoundary,
) -> bool {
    build_field_boundary_xml(boundary, "", 0).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hwpforge_core::image::ImageFormat;
    use hwpforge_core::placement::{
        ObjectPlacement, ObjectRelativeTo, ObjectTextFlow, ObjectTextWrap,
    };
    use hwpforge_core::table::{Table, TableCell, TableRow};
    use hwpforge_foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};

    /// Helper: build a simple text paragraph.
    fn text_paragraph(text: &str, para_shape: usize, char_shape: usize) -> Paragraph {
        Paragraph::with_runs(
            vec![Run::text(text, CharShapeIndex::new(char_shape))],
            ParaShapeIndex::new(para_shape),
        )
    }

    /// Helper: build a section with one text paragraph.
    fn simple_section(text: &str) -> Section {
        Section::with_paragraphs(vec![text_paragraph(text, 0, 0)], PageSettings::a4())
    }

    // ── Test 1: Single text paragraph ────────────────────────────

    #[test]
    fn encode_single_text_paragraph() {
        let section = simple_section("텍스트");
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        assert!(xml.contains("<?xml version="), "missing XML declaration");
        assert!(xml.contains("<hs:sec"), "missing <hs:sec> root");
        assert!(xml.contains("</hs:sec>"), "missing </hs:sec> close");
        assert!(xml.contains("<hp:p "), "missing <hp:p>");

        // Verify Gap 6: colPr is injected after </hp:secPr>
        assert!(xml.contains("<hp:ctrl>"), "missing <hp:ctrl>");
        assert!(
            xml.contains("<hp:colPr id=\"\" type=\"NEWSPAPER\" layout=\"LEFT\" colCount=\"1\""),
            "missing colPr with correct attributes"
        );
        assert!(xml.contains("sameSz=\"1\" sameGap=\"0\""), "colPr missing sameSz/sameGap");

        // Verify colPr appears AFTER </hp:secPr> and BEFORE <hp:t>
        let sec_pr_end = xml.find("</hp:secPr>").expect("secPr must be present");
        let col_pr_pos = xml.find("<hp:colPr").expect("colPr must be present");
        assert!(col_pr_pos > sec_pr_end, "colPr must come after </hp:secPr>");
        assert!(xml.contains("<hp:run "), "missing <hp:run>");
        assert!(xml.contains("<hp:t>텍스트</hp:t>"), "missing text content");
        assert!(xml.contains(r#"xmlns:hp="#), "missing xmlns:hp namespace");
    }

    #[test]
    fn encode_text_paragraph_with_tab_emits_hp_tab_and_roundtrips() {
        let section = simple_section("LEFT\tRIGHT");
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        assert!(
            xml.contains("<hp:t>LEFT<hp:tab/>RIGHT</hp:t>"),
            "tab text must be emitted as mixed-content hp:tab"
        );

        let decoded =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        assert_eq!(decoded.paragraphs[0].runs[0].content.as_text(), Some("LEFT\tRIGHT"));
    }

    // ── Test 2: Section roundtrip via decoder ────────────────────

    #[test]
    fn encode_section_roundtrip() {
        let section = simple_section("안녕하세요 round-trip test");
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        // Parse back with the decoder
        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        assert_eq!(result.paragraphs.len(), 1);
        assert_eq!(
            result.paragraphs[0].runs[0].content.as_text(),
            Some("안녕하세요 round-trip test"),
        );
        assert_eq!(result.paragraphs[0].para_shape_id.get(), 0);
    }

    // ── Test 3: SecPr injection ──────────────────────────────────

    #[test]
    fn sec_pr_injection() {
        let ps = PageSettings {
            width: HwpUnit::new(59528).unwrap(),
            height: HwpUnit::new(84188).unwrap(),
            margin_left: HwpUnit::new(8504).unwrap(),
            margin_right: HwpUnit::new(8504).unwrap(),
            margin_top: HwpUnit::new(5668).unwrap(),
            margin_bottom: HwpUnit::new(4252).unwrap(),
            header_margin: HwpUnit::new(4252).unwrap(),
            footer_margin: HwpUnit::new(4252).unwrap(),
            ..PageSettings::a4()
        };
        let section = Section::with_paragraphs(vec![text_paragraph("Content", 0, 0)], ps);
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        assert!(xml.contains("<hp:secPr"), "missing secPr");
        assert!(xml.contains(r#"textDirection="HORIZONTAL""#), "missing textDirection");
        assert!(xml.contains(r#"width="59528""#), "missing width");
        assert!(xml.contains(r#"height="84188""#), "missing height");
        assert!(xml.contains(r#"left="8504""#), "missing left margin");

        // Roundtrip the page settings through the decoder
        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        let decoded_ps = result.page_settings.unwrap();
        assert_eq!(decoded_ps.width.as_i32(), 59528);
        assert_eq!(decoded_ps.height.as_i32(), 84188);
        assert_eq!(decoded_ps.margin_left.as_i32(), 8504);
        assert_eq!(decoded_ps.margin_right.as_i32(), 8504);
        assert_eq!(decoded_ps.margin_top.as_i32(), 5668);
        assert_eq!(decoded_ps.margin_bottom.as_i32(), 4252);
        assert_eq!(decoded_ps.header_margin.as_i32(), 4252);
        assert_eq!(decoded_ps.footer_margin.as_i32(), 4252);
    }

    // ── Test 4: Table encoding ───────────────────────────────────

    #[test]
    fn table_encoding() {
        let cell1 =
            TableCell::new(vec![text_paragraph("Cell1", 0, 0)], HwpUnit::new(5000).unwrap());
        let cell2 =
            TableCell::new(vec![text_paragraph("Cell2", 0, 0)], HwpUnit::new(5000).unwrap());
        let row = TableRow::new(vec![cell1, cell2]);
        let table = Table::new(vec![row]);

        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::table(table, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        assert!(xml.contains(r#"rowCnt="1""#), "missing rowCnt");
        assert!(xml.contains(r#"colCnt="2""#), "missing colCnt");
        assert!(xml.contains("<hp:t>Cell1</hp:t>"), "missing Cell1 text");
        assert!(xml.contains("<hp:t>Cell2</hp:t>"), "missing Cell2 text");
    }

    #[test]
    fn table_encoding_preserves_presentation_fields() {
        let first = TableCell::new(vec![text_paragraph("A", 0, 0)], HwpUnit::new(10000).unwrap())
            .with_height(HwpUnit::new(282).unwrap())
            .with_border_fill_id(4)
            .with_margin(TableMargin {
                left: HwpUnit::new(4251).unwrap(),
                right: HwpUnit::new(5669).unwrap(),
                top: HwpUnit::new(2834).unwrap(),
                bottom: HwpUnit::new(1417).unwrap(),
            })
            .with_vertical_align(TableVerticalAlign::Top);

        let second = TableCell::new(vec![text_paragraph("B", 0, 0)], HwpUnit::new(10000).unwrap())
            .with_height(HwpUnit::new(1281).unwrap())
            .with_border_fill_id(7)
            .with_vertical_align(TableVerticalAlign::Bottom);

        let table = Table::new(vec![TableRow::new(vec![first, second]).with_header(true)])
            .with_width(HwpUnit::new(20000).unwrap())
            .with_page_break(TablePageBreak::Cell)
            .with_cell_spacing(HwpUnit::new(120).unwrap())
            .with_border_fill_id(9);

        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::table(table, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        assert!(xml.contains(r#"cellSpacing="120""#), "missing cellSpacing");
        assert!(xml.contains(r#"borderFillIDRef="9""#), "missing table borderFillIDRef");
        assert!(xml.contains(r#"borderFillIDRef="4""#), "missing first cell borderFillIDRef");
        assert!(xml.contains(r#"borderFillIDRef="7""#), "missing second cell borderFillIDRef");
        assert!(xml.contains(r#"vertAlign="TOP""#), "missing TOP vertical align");
        assert!(xml.contains(r#"vertAlign="BOTTOM""#), "missing BOTTOM vertical align");
        assert!(xml.contains(r#"cellMargin left="4251" right="5669" top="2834" bottom="1417""#));
        assert!(xml.contains(r#"cellSz width="10000" height="282""#), "missing first cell height");
        assert!(
            xml.contains(r#"cellSz width="10000" height="1281""#),
            "missing second cell height"
        );
    }

    #[test]
    fn table_encoding_does_not_spread_row_height_into_zero_height_cells() {
        let first = TableCell::new(vec![text_paragraph("A", 0, 0)], HwpUnit::new(7777).unwrap())
            .with_height(HwpUnit::new(1226).unwrap());

        let second = TableCell::new(vec![text_paragraph("B", 0, 0)], HwpUnit::new(8888).unwrap());

        let table = Table::new(vec![TableRow::with_height(
            vec![first, second],
            HwpUnit::new(1226).unwrap(),
        )])
        .with_width(HwpUnit::new(16665).unwrap())
        .with_page_break(TablePageBreak::Cell)
        .with_repeat_header(false);

        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::table(table, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        assert!(
            xml.contains(r#"cellSz width="7777" height="1226""#),
            "explicit-height cell should preserve its own height"
        );
        assert!(
            xml.contains(r#"cellSz width="8888" height="0""#),
            "mixed row should keep zero-height cell at 0 instead of inheriting row height"
        );
    }

    // ── Test 5: Image encoding ───────────────────────────────────

    #[test]
    fn image_encoding() {
        let img = Image::new(
            "BinData/logo.png",
            HwpUnit::new(10000).unwrap(),
            HwpUnit::new(5000).unwrap(),
            ImageFormat::Png,
        );
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::image(img, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        assert!(
            xml.contains(r#"binaryItemIDRef="logo""#),
            "missing binaryItemIDRef (should strip BinData/ prefix and extension)"
        );
        assert!(xml.contains(r#"width="10000""#), "missing image width");
        assert!(xml.contains(r#"height="5000""#), "missing image height");
    }

    // ── Test 6: Multiple paragraphs ──────────────────────────────

    #[test]
    fn multi_paragraph() {
        let section = Section::with_paragraphs(
            vec![
                text_paragraph("First", 0, 0),
                text_paragraph("Second", 1, 0),
                text_paragraph("Third", 2, 0),
            ],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        assert!(xml.contains("<hp:t>First</hp:t>"), "missing First");
        assert!(xml.contains("<hp:t>Second</hp:t>"), "missing Second");
        assert!(xml.contains("<hp:t>Third</hp:t>"), "missing Third");

        // secPr should only appear once (in the first paragraph)
        let sec_pr_count = xml.matches("<hp:secPr").count();
        assert_eq!(sec_pr_count, 1, "secPr should appear exactly once, in first paragraph");
    }

    // ── Test 7: Nested table ─────────────────────────────────────

    #[test]
    fn nested_table() {
        // Inner table
        let inner_cell =
            TableCell::new(vec![text_paragraph("Deep", 0, 0)], HwpUnit::new(3000).unwrap());
        let inner_table = Table::new(vec![TableRow::new(vec![inner_cell])]);

        // Outer table: cell contains a paragraph with the inner table
        let outer_cell = TableCell::new(
            vec![Paragraph::with_runs(
                vec![Run::table(inner_table, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            HwpUnit::new(8000).unwrap(),
        );
        let outer_table = Table::new(vec![TableRow::new(vec![outer_cell])]);

        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::table(outer_table, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );

        // Should succeed within nesting limit
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains("<hp:t>Deep</hp:t>"), "missing nested text");
    }

    // ── Test 8: Hyperlink encoding ─────────────────────────────

    #[test]
    fn hyperlink_encoding() {
        use hwpforge_core::control::Control;

        let ctrl =
            Control::Hyperlink { text: "link".to_string(), url: "https://example.com".to_string() };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![
                    Run::text("before", CharShapeIndex::new(0)),
                    Run::control(ctrl, CharShapeIndex::new(0)),
                    Run::text("after", CharShapeIndex::new(0)),
                ],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        assert!(xml.contains("<hp:t>before</hp:t>"), "missing 'before' text");
        assert!(xml.contains("<hp:t>after</hp:t>"), "missing 'after' text");

        // Hyperlink must produce fieldBegin/fieldEnd pair
        assert!(xml.contains(r#"type="HYPERLINK"#), "missing HYPERLINK fieldBegin type");
        assert!(xml.contains("https://example.com"), "missing hyperlink URL in parameters");
        assert!(xml.contains("<hp:t>link</hp:t>"), "missing hyperlink display text");
        assert!(xml.contains("<hp:fieldEnd"), "missing fieldEnd closing element");

        // fieldBegin must have unique id and a non-zero fieldid
        assert!(xml.contains(r#"fieldid="1628000000""#), "fieldBegin must have non-zero fieldid");
        assert!(!xml.contains(r#"fieldid="0""#), "fieldid must never be 0 (invalid in Hancom)");
        assert!(xml.contains(r#"id="1100000000""#), "fieldBegin must have unique id");
        // fieldEnd.beginIDRef must reference fieldBegin.id (NOT fieldid)
        assert!(
            xml.contains(r#"beginIDRef="1100000000""#),
            "fieldEnd must reference fieldBegin id via beginIDRef"
        );

        // No leftover placeholder marker
        assert!(
            !xml.contains("__HWPFORGE_HYPERLINK_"),
            "hyperlink placeholder marker was not replaced"
        );
    }

    // ── Test 8b: Unknown control is skipped ──────────────────────

    #[test]
    fn unknown_control_skipped() {
        use hwpforge_core::control::Control;

        let ctrl = Control::Unknown { tag: "test".to_string(), data: None };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![
                    Run::text("before", CharShapeIndex::new(0)),
                    Run::control(ctrl, CharShapeIndex::new(0)),
                    Run::text("after", CharShapeIndex::new(0)),
                ],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        assert!(xml.contains("<hp:t>before</hp:t>"), "missing 'before' text");
        assert!(xml.contains("<hp:t>after</hp:t>"), "missing 'after' text");
        assert!(!xml.contains("test"), "unknown control content should not appear in XML");
    }

    // ── a skipped control is reported, not silent ──────────

    fn content_lost(warnings: &[crate::encoder::EncodeWarning]) -> Vec<(String, String, String)> {
        warnings
            .iter()
            .filter_map(|w| match w {
                crate::encoder::EncodeWarning::ContentLost { part, path, kind, .. } => {
                    Some((part.clone(), path.to_string(), kind.clone()))
                }
                _ => None,
            })
            .collect()
    }

    fn one_paragraph(runs: Vec<Run>) -> Section {
        Section::with_paragraphs(
            vec![Paragraph::with_runs(runs, ParaShapeIndex::new(0))],
            PageSettings::a4(),
        )
    }

    /// 기본 옵션(캐시 방출 없음)에서도 경고가 난다 — 종전 신호
    /// `mark_cache_inadmissible` 은 `emit_layout_cache` 일 때만 경고였다.
    ///
    /// 이것을 실패시키는 것: `build_runs` 의 `Control::Unknown` 갈래에서
    /// `sink.content_lost` 호출을 지우는 것.
    #[test]
    fn unknown_control_is_reported_as_content_lost() {
        use hwpforge_core::control::Control;
        let section = one_paragraph(vec![
            Run::text("before", CharShapeIndex::new(0)),
            Run::control(
                Control::Unknown { tag: "zzq".into(), data: None },
                CharShapeIndex::new(0),
            ),
            Run::text("after", CharShapeIndex::new(0)),
        ]);
        let result = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap();

        assert_eq!(
            content_lost(&result.warnings),
            [("Contents/section0.xml".into(), "section[0].para[0]".into(), "unknown".into())]
        );
        let crate::encoder::EncodeWarning::ContentLost { reason, .. } = &result.warnings[0] else {
            panic!("{:?}", result.warnings);
        };
        assert!(reason.contains("zzq"), "the tag names what was lost: {reason}");
        assert!(result.warnings[0].is_semantic_loss());
    }

    /// 이것을 실패시키는 것: `build_runs` 의 `encode_control_to_ctrl` 이 `None`
    /// 을 준 갈래에서 `sink.content_lost` 호출을 지우는 것.
    #[test]
    fn new_number_of_unknown_kind_is_reported_as_content_lost() {
        use hwpforge_core::control::{Control, NewNumberKind};
        let section = one_paragraph(vec![Run::control(
            Control::NewNumber { kind: NewNumberKind::Unknown, number: 3 },
            CharShapeIndex::new(0),
        )]);
        let result = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap();

        assert!(!result.xml.contains("<hp:newNum"), "still not fabricated");
        assert_eq!(
            content_lost(&result.warnings),
            [("Contents/section0.xml".into(), "section[0].para[0]".into(), "new_number".into())]
        );
    }

    /// A known `NewNumber` kind is written and reports nothing.
    ///
    /// 이것을 실패시키는 것: `content_lost` 호출을 `encode_control_to_ctrl`
    /// 결과와 무관하게 하는 것.
    #[test]
    fn new_number_of_known_kind_is_not_reported() {
        use hwpforge_core::control::{Control, NewNumberKind};
        let section = one_paragraph(vec![Run::control(
            Control::NewNumber { kind: NewNumberKind::Page, number: 3 },
            CharShapeIndex::new(0),
        )]);
        let result = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap();

        assert!(result.xml.contains("<hp:newNum"));
        assert!(content_lost(&result.warnings).is_empty(), "{:?}", result.warnings);
    }

    /// 이것을 실패시키는 것: `content_lost` 가 sink 의 현재 경로 대신
    /// 구역 경로만(고정값) 기록하는 것.
    #[test]
    fn unknown_control_in_a_table_cell_names_the_cell() {
        use hwpforge_core::control::Control;
        let cell = TableCell::new(
            vec![Paragraph::with_runs(
                vec![Run::control(
                    Control::Unknown { tag: "zzq".into(), data: None },
                    CharShapeIndex::new(0),
                )],
                ParaShapeIndex::new(0),
            )],
            HwpUnit::new(5000).unwrap(),
        );
        let table = Table::new(vec![TableRow::new(vec![cell])]);
        let section = one_paragraph(vec![Run::table(table, CharShapeIndex::new(0))]);
        let result = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap();

        assert_eq!(
            content_lost(&result.warnings),
            [(
                "Contents/section0.xml".into(),
                "section[0].para[0].cell[0][0].npara[0]".into(),
                "unknown".into()
            )]
        );
    }

    /// 이것을 실패시키는 것: `DocumentEncodeContext::new` 가 part 이름을
    /// `Contents/section0.xml` 상수로 두는 것.
    #[test]
    fn unknown_control_in_the_second_section_names_its_part() {
        use hwpforge_core::control::Control;
        let section = one_paragraph(vec![Run::control(
            Control::Unknown { tag: "zzq".into(), data: None },
            CharShapeIndex::new(0),
        )]);
        let result = encode_section(&section, 1, 0, 0, 0, EncodeOptions::default()).unwrap();

        assert_eq!(
            content_lost(&result.warnings),
            [("Contents/section1.xml".into(), "section[1].para[0]".into(), "unknown".into())]
        );
    }

    // ── Test 9: Empty text produces valid XML ────────────────────

    #[test]
    fn empty_text_produces_valid_xml() {
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::text("", CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        // Should parse without error
        assert!(xml.contains("<hs:sec"), "missing root element");
        assert!(xml.contains("</hs:sec>"), "missing close tag");
    }

    // ── Test 10: Korean text preservation ────────────────────────

    #[test]
    fn korean_text_preservation() {
        let korean = "우리는 수학을 공부한다.";
        let section = simple_section(korean);
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        // Roundtrip through decoder
        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        assert_eq!(result.paragraphs[0].runs[0].content.as_text(), Some(korean),);
    }

    // ── Additional edge cases ────────────────────────────────────

    #[test]
    fn empty_section_produces_valid_xml() {
        let section = Section::new(PageSettings::a4());
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        assert!(xml.contains("<hs:sec"), "missing root element");
        assert!(xml.contains("</hs:sec>"), "missing close tag");
    }

    #[test]
    fn strip_root_element_basic() {
        let xml = "<sec><hp:p>inner</hp:p></sec>";
        assert_eq!(strip_root_element(xml), "<hp:p>inner</hp:p>");
    }

    #[test]
    fn strip_root_element_self_closing() {
        assert_eq!(strip_root_element("<sec/>"), "");
    }

    #[test]
    fn strip_root_element_with_attributes() {
        let xml = r#"<sec attr="val"><hp:p>x</hp:p></sec>"#;
        assert_eq!(strip_root_element(xml), "<hp:p>x</hp:p>");
    }

    #[test]
    fn pathological_span_table_rejected_before_placement() {
        // Covered area 1025×1024 = 1_049_600 > MAX_GRID_POSITIONS
        // (1_048_576): the encoder must fail fast instead of feeding the
        // lenient placement scan per-position state.
        let cell = TableCell::with_span(
            vec![text_paragraph("x", 0, 0)],
            HwpUnit::new(3000).unwrap(),
            1025,
            1024,
        );
        let table = Table::new(vec![TableRow::new(vec![cell])]);
        let err = build_table(
            &table,
            &mut Vec::new(),
            EncodeOptions::default(),
            &mut DocumentEncodeContext::new(0),
        )
        .unwrap_err();
        match &err {
            HwpxError::InvalidStructure { detail } => {
                assert!(detail.contains("covered area"), "unexpected detail: {detail}");
            }
            _ => panic!("expected InvalidStructure, got: {err:?}"),
        }
    }

    #[test]
    fn image_without_bindata_prefix() {
        let img = Image::new(
            "image.jpg",
            HwpUnit::new(1000).unwrap(),
            HwpUnit::new(500).unwrap(),
            ImageFormat::Jpeg,
        );
        let hx = build_picture(
            &img,
            false,
            &mut Vec::new(),
            EncodeOptions::default(),
            &mut DocumentEncodeContext::new(0),
        )
        .unwrap();
        assert_eq!(
            hx.img.unwrap().binary_item_id_ref,
            "image",
            "path without BinData/ prefix should strip extension only"
        );
    }

    /// A picture link is written as Hancom writes it (`<url>;1;0;0;`); a
    /// schemeless one gets `http://`; an unsafe one is left out and
    /// reported as lost.
    /// 이것을 실패시키는 것: `href` 를 빈 값으로 되돌리기 / 접미사 누락 /
    /// 안전 검사 삭제(각각 따로).
    #[test]
    fn picture_hyperlink_is_written_as_hancom_href() {
        for (url, href, lost) in [
            ("http://www.korea.kr", "http://www.korea.kr;1;0;0;", false),
            ("www.korea.kr", "http://www.korea.kr;1;0;0;", false),
            ("javascript:alert(1)", "", true),
        ] {
            let mut img = Image::new(
                "BinData/image1.png",
                HwpUnit::new(1000).unwrap(),
                HwpUnit::new(500).unwrap(),
                ImageFormat::Png,
            );
            img.hyperlink = Some(url.to_string());
            let mut sink = DocumentEncodeContext::new(0);
            let hx =
                build_picture(&img, false, &mut Vec::new(), EncodeOptions::default(), &mut sink)
                    .unwrap();
            assert_eq!(hx.href, href, "{url}");
            assert_eq!(content_lost(&sink.warnings).len(), usize::from(lost), "{url}");
        }
    }

    #[test]
    fn image_with_explicit_placement_uses_override_values() {
        let img = Image::new(
            "BinData/image1.png",
            HwpUnit::new(10000).unwrap(),
            HwpUnit::new(5000).unwrap(),
            ImageFormat::Png,
        )
        .with_placement(
            ObjectPlacement::new(
                ObjectTextWrap::Square,
                ObjectRelativeTo::Paper,
                ObjectRelativeTo::Page,
            )
            .with_text_flow(ObjectTextFlow::RightOnly)
            .with_flow_with_text(true)
            .with_allow_overlap(true)
            .with_vert_offset(HwpUnit::new(1200).unwrap())
            .with_horz_offset(HwpUnit::new(3400).unwrap()),
        );

        let hx = build_picture(
            &img,
            false,
            &mut Vec::new(),
            EncodeOptions::default(),
            &mut DocumentEncodeContext::new(0),
        )
        .unwrap();
        assert_eq!(hx.text_wrap, "SQUARE");
        assert_eq!(hx.text_flow, "RIGHT_ONLY");
        let pos = hx.pos.expect("position should be present");
        assert_eq!(pos.treat_as_char, 0);
        assert_eq!(pos.flow_with_text, 1);
        assert_eq!(pos.allow_overlap, 1);
        assert_eq!(pos.vert_rel_to, "PAPER");
        assert_eq!(pos.horz_rel_to, "PAGE");
        assert_eq!(pos.vert_offset, 1200);
        assert_eq!(pos.horz_offset, 3400);
    }

    #[test]
    fn image_without_placement_keeps_legacy_defaults() {
        let img = Image::new(
            "BinData/photo.png",
            HwpUnit::new(10000).unwrap(),
            HwpUnit::new(5000).unwrap(),
            ImageFormat::Png,
        );
        let hx = build_picture(
            &img,
            false,
            &mut Vec::new(),
            EncodeOptions::default(),
            &mut DocumentEncodeContext::new(0),
        )
        .unwrap();
        let pos = hx.pos.expect("picture position should exist");

        assert_eq!(hx.text_wrap, "TOP_AND_BOTTOM");
        assert_eq!(hx.text_flow, "BOTH_SIDES");
        assert_eq!(pos.treat_as_char, 1);
        assert_eq!(pos.flow_with_text, 0);
        assert_eq!(pos.allow_overlap, 0);
        assert_eq!(pos.vert_rel_to, "PARA");
        assert_eq!(pos.horz_rel_to, "PARA");
        assert_eq!(pos.vert_offset, 0);
        assert_eq!(pos.horz_offset, 0);
    }

    #[test]
    fn paragraph_shape_id_preserved_in_roundtrip() {
        let section = Section::with_paragraphs(
            vec![text_paragraph("p0", 3, 5), text_paragraph("p1", 7, 2)],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();

        assert_eq!(result.paragraphs[0].para_shape_id.get(), 3);
        assert_eq!(result.paragraphs[0].runs[0].char_shape_id.get(), 5);
        assert_eq!(result.paragraphs[1].para_shape_id.get(), 7);
        assert_eq!(result.paragraphs[1].runs[0].char_shape_id.get(), 2);
    }

    #[test]
    fn table_roundtrip_via_decoder() {
        let cell = TableCell::new(vec![text_paragraph("Hello", 0, 0)], HwpUnit::new(5000).unwrap());
        let table = Table::new(vec![TableRow::new(vec![cell])]);

        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::table(table, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();

        let decoded_table = result.paragraphs[0].runs[0].content.as_table().unwrap();
        assert_eq!(decoded_table.rows.len(), 1);
        assert_eq!(decoded_table.rows[0].cells.len(), 1);
        assert_eq!(
            decoded_table.rows[0].cells[0].paragraphs[0].runs[0].content.as_text(),
            Some("Hello"),
        );
        assert_eq!(decoded_table.rows[0].cells[0].width.as_i32(), 5000);
    }

    #[test]
    fn table_page_break_and_repeat_header_roundtrip() {
        let cell = TableCell::new(vec![text_paragraph("Hello", 0, 0)], HwpUnit::new(5000).unwrap());
        let table = Table::new(vec![TableRow::new(vec![cell]).with_header(true)])
            .with_page_break(hwpforge_core::table::TablePageBreak::Table)
            .with_repeat_header(false);

        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::table(table, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"pageBreak="TABLE""#), "missing table pageBreak override");
        assert!(xml.contains(r#"repeatHeader="0""#), "missing repeatHeader override");
        assert!(xml.contains(r#"header="1""#), "missing header row marker");

        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        let decoded_table = result.paragraphs[0].runs[0].content.as_table().unwrap();
        assert_eq!(decoded_table.page_break, hwpforge_core::table::TablePageBreak::Table);
        assert!(!decoded_table.repeat_header);
        assert!(decoded_table.rows[0].is_header);
    }

    #[test]
    fn image_roundtrip_via_decoder() {
        let img = Image::new(
            "BinData/photo.png",
            HwpUnit::new(10000).unwrap(),
            HwpUnit::new(5000).unwrap(),
            ImageFormat::Png,
        );
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::image(img, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();

        let decoded_img = result.paragraphs[0].runs[0].content.as_image().unwrap();
        // binaryItemIDRef is "photo" (extension stripped by encoder),
        // so decoder reconstructs path as "BinData/photo"
        assert_eq!(decoded_img.path, "BinData/photo");
        assert_eq!(decoded_img.width.as_i32(), 10000);
        assert_eq!(decoded_img.height.as_i32(), 5000);
        let placement = decoded_img.placement.as_ref().expect("placement should roundtrip");
        assert!(placement.treat_as_char);
        assert_eq!(placement.text_wrap.as_hwpx_str().as_ref(), "TOP_AND_BOTTOM");
    }

    #[test]
    fn image_roundtrip_preserves_explicit_placement() {
        let img = Image::new(
            "BinData/photo.png",
            HwpUnit::new(10000).unwrap(),
            HwpUnit::new(5000).unwrap(),
            ImageFormat::Png,
        )
        .with_placement(
            ObjectPlacement::new(
                ObjectTextWrap::Square,
                ObjectRelativeTo::Paper,
                ObjectRelativeTo::Page,
            )
            .with_text_flow(ObjectTextFlow::RightOnly)
            .with_flow_with_text(true)
            .with_allow_overlap(true)
            .with_vert_offset(HwpUnit::new(1200).unwrap())
            .with_horz_offset(HwpUnit::new(3400).unwrap()),
        );
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::image(img, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();

        let decoded_img = result.paragraphs[0].runs[0].content.as_image().unwrap();
        let placement = decoded_img.placement.as_ref().expect("placement should survive roundtrip");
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

    // ── Header / Footer / PageNum encoder roundtrip ─────────────

    #[test]
    fn header_roundtrip_via_decoder() {
        use hwpforge_core::section::HeaderFooter;
        use hwpforge_foundation::ApplyPageType;

        let mut section = simple_section("Body text");
        section.headers.push(HeaderFooter::new(
            vec![text_paragraph("Header Content", 0, 0)],
            ApplyPageType::Both,
        ));

        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains("<hp:header"), "XML should contain header element");
        assert!(xml.contains("Header Content"), "XML should contain header text");

        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        let [header] = result.headers.as_slice() else {
            panic!("decoded section should have exactly one header");
        };
        assert_eq!(header.apply_page_type, ApplyPageType::Both);
        assert_eq!(header.paragraphs.len(), 1);
        assert_eq!(header.paragraphs[0].runs[0].content.as_text(), Some("Header Content"));
    }

    #[test]
    fn footer_roundtrip_via_decoder() {
        use hwpforge_core::section::HeaderFooter;
        use hwpforge_foundation::ApplyPageType;

        let mut section = simple_section("Body text");
        section.footers.push(HeaderFooter::new(
            vec![text_paragraph("Footer Content", 0, 0)],
            ApplyPageType::Even,
        ));

        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains("<hp:footer"), "XML should contain footer element");

        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        let [footer] = result.footers.as_slice() else {
            panic!("decoded section should have exactly one footer");
        };
        assert_eq!(footer.apply_page_type, ApplyPageType::Even);
        assert_eq!(footer.paragraphs.len(), 1);
        assert_eq!(footer.paragraphs[0].runs[0].content.as_text(), Some("Footer Content"));
    }

    #[test]
    fn page_number_roundtrip_via_decoder() {
        use hwpforge_core::section::PageNumber;
        use hwpforge_foundation::{NumberFormatType, PageNumberPosition};

        let mut section = simple_section("Body text");
        section.page_number = Some(PageNumber::with_decoration(
            PageNumberPosition::BottomCenter,
            NumberFormatType::Digit,
            "- ".to_string(),
        ));

        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains("<hp:pageNum"), "XML should contain pageNum element");
        assert!(xml.contains(r#"pos="BOTTOM_CENTER""#), "XML should contain pos attribute");
        assert!(xml.contains(r#"formatType="DIGIT""#), "XML should contain formatType");
        assert!(xml.contains("sideChar=\"- \""), "XML should contain side char");

        // Full roundtrip: encoder outputs <hp:pageNum> which decoder parses back
        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        let pn = result.page_number.expect("decoded section should have page number");
        assert_eq!(pn.position, PageNumberPosition::BottomCenter);
        assert_eq!(pn.number_format, NumberFormatType::Digit);
        assert_eq!(pn.decoration, "- ");
    }

    #[test]
    fn find_ctrl_injection_point_handles_self_closing_colpr() {
        let xml = concat!(
            r#"<hs:sec><hp:p><hp:run><hp:secPr></hp:secPr>"#,
            r#"<hp:ctrl><hp:colPr id="" type="NEWSPAPER" layout="LEFT" colCount="1" sameSz="1" sameGap="0"/></hp:ctrl>"#,
            r#"<hp:t>body</hp:t></hp:run></hp:p></hs:sec>"#,
        );

        let pos = find_ctrl_injection_point(xml);
        let expected =
            xml.find("</hp:ctrl>").expect("colPr ctrl close must be present") + "</hp:ctrl>".len();
        assert_eq!(pos, expected, "insertion point must be after colPr ctrl");
    }

    #[test]
    fn page_number_ctrl_is_injected_after_colpr_ctrl() {
        use hwpforge_core::section::PageNumber;
        use hwpforge_foundation::{NumberFormatType, PageNumberPosition};

        let mut section = simple_section("Body text");
        section.page_number = Some(PageNumber::with_decoration(
            PageNumberPosition::BottomCenter,
            NumberFormatType::Digit,
            "".to_string(),
        ));

        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        let sec_pr_end = xml.find("</hp:secPr>").expect("secPr must be present");
        let col_pr_pos = xml.find("<hp:colPr").expect("colPr must be present");
        let page_num_pos = xml.find("<hp:pageNum").expect("pageNum must be present");

        assert!(col_pr_pos > sec_pr_end, "colPr must come after </hp:secPr>");
        assert!(page_num_pos > col_pr_pos, "pageNum must come after colPr");

        let after_col_pr = &xml[col_pr_pos..];
        assert!(
            after_col_pr.contains("</hp:ctrl><hp:ctrl><hp:pageNum"),
            "pageNum ctrl must be injected after colPr ctrl",
        );
    }

    #[test]
    fn header_and_footer_together_roundtrip() {
        use hwpforge_core::section::HeaderFooter;
        use hwpforge_foundation::ApplyPageType;

        let mut section = simple_section("Main body");
        section
            .headers
            .push(HeaderFooter::new(vec![text_paragraph("My Header", 0, 0)], ApplyPageType::Both));
        section
            .footers
            .push(HeaderFooter::new(vec![text_paragraph("My Footer", 0, 0)], ApplyPageType::Odd));

        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        let [header] = result.headers.as_slice() else {
            panic!("should have exactly one header");
        };
        let [footer] = result.footers.as_slice() else {
            panic!("should have exactly one footer");
        };

        assert_eq!(header.paragraphs[0].runs[0].content.as_text(), Some("My Header"));
        assert_eq!(header.apply_page_type, ApplyPageType::Both);
        assert_eq!(footer.paragraphs[0].runs[0].content.as_text(), Some("My Footer"));
        assert_eq!(footer.apply_page_type, ApplyPageType::Odd);
    }

    // ── Footnote / Endnote / TextBox encoder tests ────────────

    #[test]
    fn footnote_encoding() {
        use hwpforge_core::control::Control;

        let footnote_para = text_paragraph("Note body", 0, 0);
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![
                    Run::text("Main text", CharShapeIndex::new(0)),
                    Run::control(
                        Control::Footnote {
                            inst_id: Some(hwpforge_core::ObjectId::new(42)),
                            paragraphs: vec![footnote_para],
                        },
                        CharShapeIndex::new(0),
                    ),
                ],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        assert!(xml.contains("<hp:ctrl>"), "missing ctrl wrapper");
        assert!(xml.contains("<hp:footNote"), "missing footNote element");
        // autoNum 번호 머리 계약 (한컴 정합): 별도 선행 run + spacer run.
        // 본문 텍스트는 불변 (치환 마커 봉인 유지).
        assert!(xml.contains(r#"numType="FOOTNOTE""#), "missing autoNum head");
        assert!(xml.contains("<hp:t>Note body</hp:t>"), "body text must stay unmodified");
        assert!(xml.contains(r#"instId="42""#), "missing instId attribute");
    }

    #[test]
    fn endnote_encoding() {
        use hwpforge_core::control::Control;

        let endnote_para = text_paragraph("End note", 0, 0);
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(
                    Control::Endnote { inst_id: None, paragraphs: vec![endnote_para] },
                    CharShapeIndex::new(0),
                )],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        assert!(xml.contains("<hp:endNote"), "missing endNote element");
        assert!(xml.contains(r#"numType="ENDNOTE""#), "missing autoNum head");
        assert!(xml.contains("<hp:t>End note</hp:t>"), "body text must stay unmodified");
    }

    #[test]
    fn textbox_encoding() {
        use hwpforge_core::control::Control;

        let tb_para = text_paragraph("Box text", 0, 0);
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(
                    Control::TextBox {
                        frame: hwpforge_core::ObjectFrame::new(),
                        text_margin: None,
                        paragraphs: vec![tb_para],
                        width: HwpUnit::new(14000).unwrap(),
                        height: HwpUnit::new(8000).unwrap(),
                        placement: None,
                        caption: None,
                        style: None,
                        text_vertical_align: hwpforge_foundation::VerticalAlign::Top,
                    },
                    CharShapeIndex::new(0),
                )],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        assert!(xml.contains("<hp:rect"), "missing rect element");
        assert!(xml.contains("<hp:drawText"), "missing drawText element");
        assert!(xml.contains("<hp:t>Box text</hp:t>"), "missing textbox text");
        assert!(xml.contains(r#"width="14000""#), "missing width");
        assert!(xml.contains(r#"height="8000""#), "missing height");
        assert!(xml.contains(r#"treatAsChar="1""#), "inline textbox should have treatAsChar=1");
    }

    #[test]
    fn footnote_roundtrip_via_decoder() {
        use hwpforge_core::control::Control;

        let footnote_para = text_paragraph("Roundtrip note", 0, 0);
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![
                    Run::text("Before", CharShapeIndex::new(0)),
                    Run::control(
                        Control::Footnote {
                            inst_id: Some(hwpforge_core::ObjectId::new(7)),
                            paragraphs: vec![footnote_para],
                        },
                        CharShapeIndex::new(1),
                    ),
                ],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );

        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();

        // Find the footnote run in decoded output
        let all_runs = &result.paragraphs[0].runs;
        let footnote_run = all_runs
            .iter()
            .find(|r| r.content.is_control())
            .expect("no control run in decoded output");

        match &footnote_run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                Control::Footnote { inst_id, paragraphs } => {
                    assert_eq!(*inst_id, Some(hwpforge_core::ObjectId::new(7)));
                    assert_eq!(paragraphs.len(), 1);
                    // Core 고정점: 주입된 [head, spacer] 쌍은 디코더가 대칭
                    // 드롭 — 본문이 원형 그대로 돌아와야 한다 (
                    // NotRoundTripSafe 게이트가 이 계약을 집행).
                    assert_eq!(paragraphs[0].runs.len(), 1);
                    assert_eq!(paragraphs[0].runs[0].content.as_text(), Some("Roundtrip note"));
                }
                other => panic!("expected Footnote, got {other:?}"),
            },
            _ => panic!("expected Control"),
        }
    }

    #[test]
    fn endnote_roundtrip_via_decoder() {
        use hwpforge_core::control::Control;

        let endnote_para = text_paragraph("Endnote roundtrip", 0, 0);
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(
                    Control::Endnote { inst_id: None, paragraphs: vec![endnote_para] },
                    CharShapeIndex::new(0),
                )],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );

        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();

        let ctrl_run = result.paragraphs[0]
            .runs
            .iter()
            .find(|r| r.content.is_control())
            .expect("no control run");

        match &ctrl_run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                Control::Endnote { paragraphs, .. } => {
                    // Core 고정점: 주입 [head, spacer] 쌍은 디코더가 대칭 드롭.
                    assert_eq!(paragraphs[0].runs.len(), 1);
                    assert_eq!(paragraphs[0].runs[0].content.as_text(), Some("Endnote roundtrip"));
                }
                other => panic!("expected Endnote, got {other:?}"),
            },
            _ => panic!("expected Control"),
        }
    }

    /// **섹션 인코더 단위**에서 `begin_num.footnote` 는 카운터를
    /// 재시작하면 안 된다 — 후속 섹션의 값은 `<hp:startNum>` 존재로 합성된
    /// `1` 이라 (wire 에 각주 속성 없음) 읽으면 공개 왕복에서 1,2,3→1,2,1.
    /// header `<hh:beginNum>` 유래의 **첫 섹션** 실값은 문서 레벨
    /// (`NoteNumbering::from_document_begin`)이 1회 반영한다 — 공개 게이트
    /// `note_numbering_roundtrip.rs` 참조.
    #[test]
    fn note_numbering_ignores_synthesized_begin_num() {
        use hwpforge_core::control::Control;
        use hwpforge_core::section::BeginNum;

        let mut section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![
                    Run::control(
                        Control::footnote(vec![text_paragraph("하나", 0, 0)]),
                        CharShapeIndex::new(0),
                    ),
                    Run::control(
                        Control::footnote(vec![text_paragraph("둘", 0, 0)]),
                        CharShapeIndex::new(0),
                    ),
                ],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        section.begin_num = Some(BeginNum { footnote: 7, ..Default::default() });

        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert_eq!(
            footnote_autonum_sequence(&xml),
            vec![1, 2],
            "begin_num(합성값)이 카운터를 재시작하면 안 됨: {xml}"
        );
    }

    /// Core 문단 하나를 담은 `HxSubList` (주입 단위 테스트용).
    fn test_sublist(para: Paragraph) -> crate::schema::section::HxSubList {
        let mut sink = DocumentEncodeContext::new(0);
        encode_paragraphs_to_sublist(&[para], &mut Vec::new(), EncodeOptions::default(), &mut sink)
            .unwrap()
    }

    /// XML 에서 FOOTNOTE autoNum 의 `num` 시퀀스를 문서 순서로 추출한다.
    fn footnote_autonum_sequence(xml: &str) -> Vec<u32> {
        xml.split(r#"<hp:autoNum num=""#)
            .skip(1)
            .filter_map(|rest| {
                let (num, tail) = rest.split_once('"')?;
                tail.starts_with(r#" numType="FOOTNOTE""#).then(|| num.parse().ok())?
            })
            .collect()
    }

    /// 본문 `NewNumber(FOOTNOTE, 5)` 컨트롤 이후 각주가
    /// 5 부터 재시작하는지 (NewNumber 재시작 의미론).
    #[test]
    fn note_numbering_restarts_at_new_number_control() {
        use hwpforge_core::control::{Control, NewNumberKind};

        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![
                    Run::control(
                        Control::footnote(vec![text_paragraph("일", 0, 0)]),
                        CharShapeIndex::new(0),
                    ),
                    Run::control(
                        Control::NewNumber { kind: NewNumberKind::Footnote, number: 5 },
                        CharShapeIndex::new(0),
                    ),
                    Run::control(
                        Control::footnote(vec![text_paragraph("오", 0, 0)]),
                        CharShapeIndex::new(0),
                    ),
                ],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );

        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        // 문서 순서 시퀀스 비교 — 존재 여부만 보면 1/5 가 뒤바뀌어도 통과한다.
        assert_eq!(footnote_autonum_sequence(&xml), vec![1, 5], "재시작 순서 불일치: {xml}");
    }

    /// `hp:newNum@num` 은 XSD 상 `xs:integer` — `0` 도 유효
    /// wire 다. 방출되는 `<hp:newNum num="0">` 과 재생성 캐시가 갈라지지
    /// 않도록 재시작 신호로 **수용**한다 (걸러내면 wire-캐시 의미 불일치;
    /// 값 검증은 Core validate 소관).
    #[test]
    fn note_numbering_applies_new_number_zero_verbatim() {
        use hwpforge_core::control::{Control, NewNumberKind};

        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![
                    Run::control(
                        Control::NewNumber { kind: NewNumberKind::Footnote, number: 0 },
                        CharShapeIndex::new(0),
                    ),
                    Run::control(
                        Control::footnote(vec![text_paragraph("영", 0, 0)]),
                        CharShapeIndex::new(0),
                    ),
                ],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );

        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert_eq!(
            footnote_autonum_sequence(&xml),
            vec![0],
            "NewNumber(0) 은 wire 그대로 캐시에 반영 (지어내기 금지): {xml}"
        );
        assert!(xml.contains(r#"<hp:newNum num="0""#), "컨트롤 자체도 원형 방출: {xml}");
    }

    // 이것을 실패시키는 것: 제목 run 가드 복원, 번호 값·종류·접미사·supscript 변경, 제목 표식 제거,
    // 번호 머리 offset 1 주입, 공백 run과 번호 run 순서 뒤바꾸기.
    #[test]
    fn heading_note_keeps_number_head() {
        use hwpforge_core::control::Control;
        for end in [false, true] {
            let mut heading = text_paragraph("제목", 0, 0);
            heading.heading_level = Some(1);
            let note = if end {
                Control::endnote(vec![heading])
            } else {
                Control::footnote(vec![heading])
            };
            let section = Section::with_paragraphs(
                vec![Paragraph::with_runs(
                    vec![Run::control(note, CharShapeIndex::new(0))],
                    ParaShapeIndex::new(0),
                )],
                PageSettings::a4(),
            );
            let out = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap();
            assert!(out.warnings.is_empty(), "{:?}", out.warnings);
            let root = crate::test_support::xml::Element::parse(&out.xml);
            let note = root.find(if end { "hp:endNote" } else { "hp:footNote" });
            let runs: Vec<_> =
                note.find("hp:p").children.iter().filter(|child| child.name == "hp:run").collect();
            assert_eq!(runs.len(), 3, "번호 → 공백 → 제목 run: {}", out.xml);
            assert_eq!(runs[0].child_names(), ["hp:ctrl"], "첫 XML run은 번호 머리");
            let ctrl = runs[0].child("hp:ctrl");
            assert_eq!(ctrl.child_names(), ["hp:autoNum"]);
            let num = ctrl.child("hp:autoNum");
            assert_eq!(num.attr("num"), Some("1"));
            assert_eq!(num.attr("numType"), Some(if end { "ENDNOTE" } else { "FOOTNOTE" }));
            let format = num.child("hp:autoNumFormat");
            assert_eq!(format.attr("type"), Some("DIGIT"));
            assert_eq!(format.attr("userChar"), Some(""));
            assert_eq!(format.attr("prefixChar"), Some(""));
            assert_eq!(format.attr("suffixChar"), Some(")"));
            assert_eq!(format.attr("supscript"), Some("0"));
            assert_eq!(runs[1].child_names(), ["hp:t"], "둘째 XML run은 공백");
            assert_eq!(runs[1].child("hp:t").text, " ");
            assert_eq!(runs[2].child_names(), ["hp:t", "hp:titleMark"], "셋째 XML run은 제목");
            assert_eq!(runs[2].child("hp:t").text, "제목");
            assert_eq!(runs[2].child("hp:titleMark").attr("ignore"), Some("false"));
            assert_eq!(note.descendants("hp:autoNum").len(), 1);
            assert_eq!(note.descendants("hp:titleMark").len(), 1);
        }
    }

    /// `u32::MAX` 번호 자체는 wire-유효라 **첫
    /// MAX 각주는 성공**해야 하고 (num=MAX 방출), 그 **다음** 각주에서
    /// 카운터 고갈 오류가 나야 한다 (포화식 중복 번호 금지).
    #[test]
    fn note_numbering_errors_after_max_number_assigned() {
        use hwpforge_core::control::{Control, NewNumberKind};

        let restart_max = || {
            Run::control(
                Control::NewNumber { kind: NewNumberKind::Footnote, number: u32::MAX },
                CharShapeIndex::new(0),
            )
        };
        let note = |t: &str| {
            Run::control(Control::footnote(vec![text_paragraph(t, 0, 0)]), CharShapeIndex::new(0))
        };
        let section_of = |runs| {
            Section::with_paragraphs(
                vec![Paragraph::with_runs(runs, ParaShapeIndex::new(0))],
                PageSettings::a4(),
            )
        };

        // MAX 각주 1개 = 성공 + num=MAX 방출.
        let one = section_of(vec![restart_max(), note("맥스")]);
        let xml = encode_section(&one, 0, 0, 0, 0, EncodeOptions::default())
            .expect("첫 MAX 각주는 성공해야 함 (off-by-one 금지)")
            .xml;
        assert_eq!(footnote_autonum_sequence(&xml), vec![u32::MAX]);

        // MAX 다음 각주 = 고갈 오류 (중복 MAX 방출 금지).
        let two = section_of(vec![restart_max(), note("맥스"), note("한 번 더")]);
        let err = encode_section(&two, 0, 0, 0, 0, EncodeOptions::default())
            .expect_err("MAX 다음 각주는 카운터 고갈 오류여야 함");
        assert!(format!("{err:?}").contains("footnote counter overflow"), "다른 오류: {err:?}");
    }

    // 이것을 실패시키는 것: 제목 run 가드 복원, offset 1 주입, spacer 본문 병합,
    // head 또는 spacer 글자 모양을 기본값으로 바꾸기.
    #[test]
    fn note_head_precedes_unchanged_heading_run() {
        use crate::schema::section::HxTitleMark;
        for kind in ["FOOTNOTE", "ENDNOTE"] {
            let mut sub = test_sublist(text_paragraph("제목 본문", 0, 7));
            sub.paragraphs[0].runs[0].title_mark = Some(HxTitleMark { ignore: false });
            let original = sub.paragraphs[0].runs[0].clone();
            let out = inject_note_autonum_head(&mut sub, kind, 3);
            assert!(matches!(out, NoteHeadInjection::Injected { cache_dropped: false }));
            let runs = &sub.paragraphs[0].runs;
            assert_eq!(runs.len(), 3);
            assert_eq!(runs[2], original);
            assert_eq!(runs[0].char_pr_id_ref, 7);
            assert_eq!(runs[1].char_pr_id_ref, 7);
            let num = runs[0].ctrls[0].auto_num.as_ref().unwrap();
            assert_eq!(num.num_type, kind);
            assert_eq!(num.num, 3);
            assert_eq!(runs[1].texts, vec![crate::schema::section::HxText::new(" ")]);
        }
    }

    // 이것을 실패시키는 것: 기존 autoNum 검사 제거.
    #[test]
    fn existing_fused_note_number_keeps_runs_and_cache() {
        use crate::schema::section::{HxLineSegArray, HxTitleMark};
        for heading in [false, true] {
            let mut sub = test_sublist(text_paragraph("본문", 0, 0));
            let head = note_head_run(
                0,
                HxCtrl {
                    auto_num: Some(HxAutoNum {
                        num: 8,
                        num_type: "FOOTNOTE".into(),
                        auto_num_format: None,
                    }),
                    ..Default::default()
                },
            );
            sub.paragraphs[0].runs[0].ctrls = head.ctrls;
            sub.paragraphs[0].runs[0].title_mark = heading.then_some(HxTitleMark { ignore: false });
            sub.paragraphs[0].linesegarray = Some(HxLineSegArray { items: vec![] });
            let before = sub.clone();
            assert!(matches!(
                inject_note_autonum_head(&mut sub, "FOOTNOTE", 1),
                NoteHeadInjection::AlreadyPresent
            ));
            assert_eq!(sub, before);
        }
    }

    // 이것을 실패시키는 것: titleMark의 mark_cache_inadmissible 호출 제거.
    #[test]
    fn heading_note_cache_is_dropped_once_for_title_position() {
        use hwpforge_core::{
            layout::{LayoutCache, LineSeg},
            Control,
        };
        let mut heading = text_paragraph("제목", 0, 0);
        heading.heading_level = Some(1);
        heading.layout_cache = Some(LayoutCache::new(vec![LineSeg::default()]));
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(Control::footnote(vec![heading]), CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let options = EncodeOptions::default().with_emit_layout_cache(true);
        let out = encode_section(&section, 0, 0, 0, 0, options).unwrap();
        assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
        assert!(
            matches!(&out.warnings[0], crate::EncodeWarning::LayoutCacheDropped { reason, .. } if reason.contains("titleMark injection position"))
        );
        let root = crate::test_support::xml::Element::parse(&out.xml);
        assert!(root.find("hp:footNote").descendants("hp:linesegarray").is_empty());
    }

    /// head/spacer 주입은 해당 문단의 lineseg 캐시(textpos)와
    /// 어긋나므로 fail-closed 로 드롭하고 드롭 사실을 반환해야 한다.
    #[test]
    fn note_head_injection_drops_stale_lineseg_cache() {
        // 이것을 실패시키는 것: linesegarray.take()를 조회로 바꿔 캐시를 남기기.
        use crate::schema::section::HxLineSegArray;

        let mut sub_list = test_sublist(text_paragraph("본문", 0, 0));
        sub_list.paragraphs[0].linesegarray = Some(HxLineSegArray { items: Vec::new() });

        let outcome = inject_note_autonum_head(&mut sub_list, "FOOTNOTE", 1);
        assert!(
            matches!(outcome, NoteHeadInjection::Injected { cache_dropped: true }),
            "캐시 드롭 사실을 알려야 경고를 낼 수 있다"
        );
        assert!(
            sub_list.paragraphs[0].linesegarray.is_none(),
            "주입 후 어긋난 캐시가 남으면 무음 좌표 오류"
        );
    }

    /// begin_num 없는 후속 섹션은 문서 전역 카운터를
    /// 이어서 센다 (2-섹션 연속성 — `NoteNumbering` 관통 계약).
    #[test]
    fn note_numbering_continues_across_sections() {
        use hwpforge_core::control::Control;

        let make = |bodies: &[&str]| {
            Section::with_paragraphs(
                vec![Paragraph::with_runs(
                    bodies
                        .iter()
                        .map(|b| {
                            Run::control(
                                Control::footnote(vec![text_paragraph(b, 0, 0)]),
                                CharShapeIndex::new(0),
                            )
                        })
                        .collect(),
                    ParaShapeIndex::new(0),
                )],
                PageSettings::a4(),
            )
        };
        let s1 = make(&["하나", "둘"]);
        let s2 = make(&["셋"]);

        let mut numbering = NoteNumbering::new();
        let _ids = super::super::object_ids::IdScope::enter(Default::default());
        let mut context = DocumentEncodeContext::new(0);
        let x1 = encode_section_with_note_counters(
            &s1,
            0,
            EncodeOptions::default(),
            &mut numbering,
            &mut context,
        )
        .unwrap()
        .xml;
        let x2 = encode_section_with_note_counters(
            &s2,
            1,
            EncodeOptions::default(),
            &mut numbering,
            &mut context,
        )
        .unwrap()
        .xml;

        assert!(x1.contains(r#"<hp:autoNum num="1" numType="FOOTNOTE""#), "s1 첫 각주=1");
        assert!(x1.contains(r#"<hp:autoNum num="2" numType="FOOTNOTE""#), "s1 둘째 각주=2");
        assert!(
            x2.contains(r#"<hp:autoNum num="3" numType="FOOTNOTE""#),
            "begin_num 없는 s2 는 3 으로 이어야 함: {x2}"
        );
    }

    #[test]
    fn textbox_roundtrip_via_decoder() {
        use hwpforge_core::control::Control;

        let tb_para = text_paragraph("Textbox roundtrip", 0, 0);
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(
                    Control::TextBox {
                        frame: hwpforge_core::ObjectFrame::new(),
                        text_margin: None,
                        paragraphs: vec![tb_para],
                        width: HwpUnit::new(14000).unwrap(),
                        height: HwpUnit::new(8000).unwrap(),
                        placement: None,
                        caption: None,
                        style: None,
                        text_vertical_align: hwpforge_foundation::VerticalAlign::Top,
                    },
                    CharShapeIndex::new(0),
                )],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );

        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();

        let ctrl_run = result.paragraphs[0]
            .runs
            .iter()
            .find(|r| r.content.is_control())
            .expect("no control run");

        match &ctrl_run.content {
            RunContent::Control(ctrl) => match ctrl.as_ref() {
                Control::TextBox { paragraphs, width, height, placement, .. } => {
                    assert_eq!(paragraphs[0].runs[0].content.as_text(), Some("Textbox roundtrip"));
                    assert_eq!(width.as_i32(), 14000);
                    assert_eq!(height.as_i32(), 8000);
                    assert!(placement.is_none());
                }
                other => panic!("expected TextBox, got {other:?}"),
            },
            _ => panic!("expected Control"),
        }
    }

    #[test]
    fn xml_special_chars_escaped_in_header() {
        use hwpforge_core::section::HeaderFooter;
        use hwpforge_foundation::ApplyPageType;

        let mut section = simple_section("Body");
        section.headers.push(HeaderFooter::new(
            vec![text_paragraph("A & B < C > D", 0, 0)],
            ApplyPageType::Both,
        ));

        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains("A &amp; B &lt; C &gt; D"), "special chars must be escaped");

        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        let [header] = result.headers.as_slice() else {
            panic!("should have exactly one header");
        };
        assert_eq!(header.paragraphs[0].runs[0].content.as_text(), Some("A & B < C > D"),);
    }

    // ── Hyperlink helper unit tests ──────────────────────────────

    #[test]
    fn build_hyperlink_run_xml_basic() {
        let xml = build_hyperlink_run_xml("Click here", "https://example.com", 0, 0);
        assert!(xml.starts_with(r#"<hp:run charPrIDRef="0">"#));
        assert!(xml.contains(r#"type="HYPERLINK""#));
        assert!(xml.contains(r#"id="1100000000""#), "must have unique id");
        assert!(xml.contains(r#"fieldid="1628000000""#), "fieldid must be non-zero");
        assert!(!xml.contains(r#"fieldid="0""#), "fieldid must never be 0");
        assert!(xml.contains(r#"editable="0""#), "editable must be numeric");
        assert!(xml.contains(r#"dirty="0""#), "dirty must be numeric");
        assert!(xml.contains(r#"metaTag="""#));
        assert!(xml.contains(r#"<hp:stringParam name="Path">https://example.com</hp:stringParam>"#));
        assert!(xml.contains("<hp:t>Click here</hp:t>"));
        assert!(xml.contains(r#"<hp:fieldEnd beginIDRef="1100000000" fieldid="1628000000"/>"#));
        assert!(xml.ends_with("</hp:run>"));
    }

    #[test]
    fn build_hyperlink_run_xml_escapes_special_chars() {
        let xml = build_hyperlink_run_xml("A & B < C", "https://example.com?a=1&b=2", 2, 5);
        assert!(xml.contains(r#"charPrIDRef="2""#));
        assert!(xml.contains(r#"id="1100000005""#), "unique id for field_id=5");
        assert!(xml.contains(r#"fieldid="1628000005""#), "non-zero fieldid for field_id=5");
        assert!(xml.contains("https://example.com?a=1&amp;b=2"), "URL ampersand must be escaped");
        assert!(
            xml.contains("<hp:t>A &amp; B &lt; C</hp:t>"),
            "display text special chars must be escaped"
        );
    }

    #[test]
    fn multiple_hyperlinks_get_unique_field_ids() {
        use hwpforge_core::control::Control;

        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![
                    Run::control(
                        Control::hyperlink("Link 1", "https://one.com"),
                        CharShapeIndex::new(0),
                    ),
                    Run::control(
                        Control::hyperlink("Link 2", "https://two.com"),
                        CharShapeIndex::new(0),
                    ),
                ],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        // First hyperlink: id=1100000000, fieldid=1628000000
        assert!(xml.contains(r#"<hp:fieldEnd beginIDRef="1100000000" fieldid="1628000000"/>"#));
        // Second hyperlink: id=1100000001, fieldid=1628000001
        assert!(xml.contains(r#"<hp:fieldEnd beginIDRef="1100000001" fieldid="1628000001"/>"#));
        // Both URLs present
        assert!(xml.contains("https://one.com"));
        assert!(xml.contains("https://two.com"));
        // Both display texts present
        assert!(xml.contains("<hp:t>Link 1</hp:t>"));
        assert!(xml.contains("<hp:t>Link 2</hp:t>"));
        // No leftover markers
        assert!(!xml.contains("__HWPFORGE_HYPERLINK_"));
    }

    // ── style_ref encoding tests ──────────────────────────────────

    #[test]
    fn style_id_none_encodes_as_zero() {
        let section = simple_section("body text");
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"styleIDRef="0""#), "None style_ref should encode as styleIDRef=0");
    }

    #[test]
    fn style_id_some_encodes_correctly() {
        use hwpforge_foundation::StyleRef;
        let para = Paragraph::with_runs(
            vec![Run::text("heading", CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )
        .with_style(StyleRef::new(2));
        let section = Section::with_paragraphs(vec![para], PageSettings::a4());
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(
            xml.contains(r#"styleIDRef="2""#),
            "style_ref=Some(2) should encode as styleIDRef=2"
        );
    }

    #[test]
    fn decoder_nonzero_style_id_ref_roundtrips() {
        use hwpforge_foundation::StyleRef;
        let para = Paragraph::with_runs(
            vec![Run::text("outline", CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )
        .with_style(StyleRef::new(3));
        let section = Section::with_paragraphs(vec![para], PageSettings::a4());
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        assert_eq!(result.paragraphs[0].style_ref, Some(StyleRef::new(3)));
    }

    #[test]
    fn decoder_zero_style_id_ref_preserves_entry() {
        let section = simple_section("normal");
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        assert_eq!(result.paragraphs[0].style_ref, Some(hwpforge_foundation::StyleRef::new(0)));
    }

    // ── TextDirection tests ──────────────────────────────────────

    #[test]
    fn text_direction_horizontal_is_default() {
        let section = simple_section("가로쓰기");
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(
            xml.contains(r#"textDirection="HORIZONTAL""#),
            "default section should use HORIZONTAL"
        );
        assert!(
            xml.contains(r#"textVerticalWidthHead="0""#),
            "horizontal should have textVerticalWidthHead=0"
        );
    }

    #[test]
    fn text_direction_vertical_encodes_correctly() {
        let section =
            Section::with_paragraphs(vec![text_paragraph("세로쓰기", 0, 0)], PageSettings::a4())
                .with_text_direction(TextDirection::Vertical);
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(
            xml.contains(r#"textDirection="VERTICAL""#),
            "vertical section should use VERTICAL"
        );
        assert!(
            xml.contains(r#"textVerticalWidthHead="1""#),
            "vertical should have textVerticalWidthHead=1"
        );
    }

    #[test]
    fn text_direction_vertical_all_encodes_correctly() {
        let section = Section::with_paragraphs(
            vec![text_paragraph("세로쓰기 영문 세움", 0, 0)],
            PageSettings::a4(),
        )
        .with_text_direction(TextDirection::VerticalAll);
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(
            xml.contains(r#"textDirection="VERTICALALL""#),
            "verticalall section should use VERTICALALL"
        );
        assert!(
            xml.contains(r#"textVerticalWidthHead="1""#),
            "verticalall should have textVerticalWidthHead=1"
        );
    }

    #[test]
    fn text_direction_vertical_roundtrips() {
        let section = Section::with_paragraphs(
            vec![text_paragraph("세로쓰기 roundtrip", 0, 0)],
            PageSettings::a4(),
        )
        .with_text_direction(TextDirection::Vertical);
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        assert_eq!(result.text_direction, TextDirection::Vertical);
    }

    // ── Landscape / Gutter encoding ──────────────────────────────

    #[test]
    fn landscape_encodes_as_narrowly() {
        let ps = PageSettings { landscape: true, ..PageSettings::a4() };
        let section = Section::with_paragraphs(vec![text_paragraph("landscape", 0, 0)], ps);
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"landscape="NARROWLY""#), "landscape=true must encode as NARROWLY");
    }

    #[test]
    fn portrait_encodes_as_widely() {
        let ps = PageSettings { landscape: false, ..PageSettings::a4() };
        let section = Section::with_paragraphs(vec![text_paragraph("portrait", 0, 0)], ps);
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"landscape="WIDELY""#), "landscape=false must encode as WIDELY");
    }

    #[test]
    fn landscape_roundtrips() {
        let ps = PageSettings { landscape: true, ..PageSettings::a4() };
        let section = Section::with_paragraphs(vec![text_paragraph("land", 0, 0)], ps);
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        assert!(result.page_settings.unwrap().landscape, "landscape must roundtrip");
    }

    #[test]
    fn gutter_type_left_right_encodes() {
        use hwpforge_foundation::GutterType;
        let ps = PageSettings { gutter_type: GutterType::LeftRight, ..PageSettings::a4() };
        let section = Section::with_paragraphs(vec![text_paragraph("gutter", 0, 0)], ps);
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"gutterType="LEFT_RIGHT""#));
    }

    #[test]
    fn gutter_type_top_only_encodes() {
        use hwpforge_foundation::GutterType;
        let ps = PageSettings { gutter_type: GutterType::TopOnly, ..PageSettings::a4() };
        let section = Section::with_paragraphs(vec![text_paragraph("gutter", 0, 0)], ps);
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"gutterType="TOP_ONLY""#));
    }

    // ── Visibility encoding ──────────────────────────────────────

    #[test]
    fn visibility_defaults_encode() {
        let section = simple_section("text");
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        // Default visibility: all zeros, SHOW_ALL
        assert!(xml.contains(r#"hideFirstHeader="0""#));
        assert!(xml.contains(r#"hideFirstFooter="0""#));
        assert!(xml.contains(r#"showLineNumber="0""#));
        assert!(xml.contains(r#"border="SHOW_ALL""#));
        assert!(xml.contains(r#"fill="SHOW_ALL""#));
    }

    #[test]
    fn visibility_custom_encodes() {
        use hwpforge_core::section::Visibility;
        use hwpforge_foundation::ShowMode;
        let mut section = simple_section("text");
        section.visibility = Some(Visibility {
            hide_first_header: true,
            hide_first_footer: true,
            hide_first_master_page: false,
            hide_first_page_num: true,
            hide_first_empty_line: false,
            show_line_number: true,
            border: ShowMode::HideAll,
            fill: ShowMode::ShowOdd,
        });
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"hideFirstHeader="1""#));
        assert!(xml.contains(r#"hideFirstFooter="1""#));
        assert!(xml.contains(r#"hideFirstMasterPage="0""#));
        assert!(xml.contains(r#"hideFirstPageNum="1""#));
        assert!(xml.contains(r#"showLineNumber="1""#));
        assert!(xml.contains(r#"border="HIDE_ALL""#));
        assert!(xml.contains(r#"fill="SHOW_ODD""#));
    }

    #[test]
    fn show_mode_to_hwpx_covers_all_variants() {
        use hwpforge_foundation::ShowMode;
        assert_eq!(show_mode_to_hwpx(ShowMode::ShowAll), "SHOW_ALL");
        assert_eq!(show_mode_to_hwpx(ShowMode::HideAll), "HIDE_ALL");
        assert_eq!(show_mode_to_hwpx(ShowMode::ShowOdd), "SHOW_ODD");
        assert_eq!(show_mode_to_hwpx(ShowMode::ShowEven), "SHOW_EVEN");
    }

    // ── LineNumberShape encoding ─────────────────────────────────

    #[test]
    fn line_number_shape_encodes() {
        use hwpforge_core::section::LineNumberShape;
        let mut section = simple_section("text");
        section.line_number_shape = Some(LineNumberShape {
            restart_type: 1,
            count_by: 5,
            distance: HwpUnit::new(1000).unwrap(),
            start_number: 3,
        });
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"restartType="1""#));
        assert!(xml.contains(r#"countBy="5""#));
        assert!(xml.contains(r#"distance="1000""#));
        assert!(xml.contains(r#"startNumber="3""#));
    }

    #[test]
    fn line_number_shape_defaults_encode() {
        // Section with no line_number_shape uses all-zero defaults
        let section = simple_section("text");
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"restartType="0""#));
        assert!(xml.contains(r#"countBy="0""#));
        assert!(xml.contains(r#"startNumber="0""#));
    }

    // ── PageBorderFillEntry encoding ─────────────────────────────

    #[test]
    fn page_border_fill_defaults_encode_three_entries() {
        let section = simple_section("text");
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        // Default: BOTH, EVEN, ODD entries
        assert!(xml.contains(r#"type="BOTH""#));
        assert!(xml.contains(r#"type="EVEN""#));
        assert!(xml.contains(r#"type="ODD""#));
        assert!(xml.contains("<hp:pageBorderFill"));
    }

    #[test]
    fn page_border_fill_custom_encodes() {
        use hwpforge_core::section::PageBorderFillEntry;
        let mut section = simple_section("text");
        section.page_border_fills = Some(vec![PageBorderFillEntry {
            apply_type: "BOTH".to_string(),
            border_fill_id: 5,
            text_border: "PAGE".to_string(),
            header_inside: true,
            footer_inside: false,
            fill_area: "PAGE".to_string(),
            offset: [
                HwpUnit::new(500).unwrap(),
                HwpUnit::new(600).unwrap(),
                HwpUnit::new(700).unwrap(),
                HwpUnit::new(800).unwrap(),
            ],
        }]);
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"borderFillIDRef="5""#));
        assert!(xml.contains(r#"textBorder="PAGE""#));
        assert!(xml.contains(r#"headerInside="1""#));
        assert!(xml.contains(r#"footerInside="0""#));
        assert!(xml.contains(r#"fillArea="PAGE""#));
        assert!(xml.contains(r#"left="500""#));
        assert!(xml.contains(r#"right="600""#));
    }

    // ── BeginNum encoding ────────────────────────────────────────

    #[test]
    fn begin_num_encodes_in_startnum() {
        use hwpforge_core::section::BeginNum;
        let mut section = simple_section("text");
        section.begin_num = Some(BeginNum {
            page: 3,
            footnote: 2,
            endnote: 1,
            pic: 4,
            tbl: 5,
            equation: 6,
            ..BeginNum::default()
        });
        // 기본(Both) 은 wire "BOTH" 로 방출된다.
        {
            let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
            assert!(xml.contains(r#"pageStartsOn="BOTH""#));
        }
        // 홀짝 강제 시작은 실값 왕복 ("BOTH" 고정 회귀 방지).
        section.begin_num.as_mut().unwrap().page_starts_on =
            hwpforge_core::section::PageStartsOn::Even;
        {
            let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
            assert!(xml.contains(r#"pageStartsOn="EVEN""#), "pageStartsOn 실값 방출");
            let parsed =
                crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                    .unwrap();
            assert_eq!(
                parsed.begin_num.expect("begin_num").page_starts_on,
                hwpforge_core::section::PageStartsOn::Even,
                "왕복 보존"
            );
        }
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"page="3""#));
        assert!(xml.contains(r#"pic="4""#));
        assert!(xml.contains(r#"tbl="5""#));
        assert!(xml.contains(r#"equation="6""#));
        // footnote/endnote appear in footNotePr/endNotePr
        assert!(xml.contains(r#"newNum="2""#)); // footnote
        assert!(xml.contains(r#"newNum="1""#)); // endnote
    }

    #[test]
    fn begin_num_none_defaults_to_zero_in_startnum() {
        let section = simple_section("text");
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        // When begin_num is None, startNum defaults page/pic/tbl/equation to 0
        assert!(xml.contains(r#"<hp:startNum pageStartsOn="BOTH" page="0""#));
    }

    // ── MasterPage encoding ──────────────────────────────────────

    #[test]
    fn master_page_encoding_produces_xml_file() {
        use hwpforge_core::section::MasterPage;
        use hwpforge_foundation::ApplyPageType;
        let mut section = simple_section("body");
        section.master_pages =
            Some(vec![MasterPage::new(ApplyPageType::Both, vec![text_paragraph("bg text", 0, 0)])]);
        let result = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap();
        assert_eq!(result.master_pages.len(), 1);
        let (path, xml) = &result.master_pages[0];
        assert_eq!(path, "Contents/masterpage0.xml");
        assert!(xml.contains("<masterPage"), "masterPage root element required");
        assert!(xml.contains(r#"type="BOTH""#));
        assert!(xml.contains("<hp:subList"), "subList required");
        assert!(xml.contains("<hp:t>bg text</hp:t>"), "master page text content");
    }

    #[test]
    fn master_page_offset_applies_to_index() {
        use hwpforge_core::section::MasterPage;
        use hwpforge_foundation::ApplyPageType;
        let mut section = simple_section("body");
        section.master_pages =
            Some(vec![MasterPage::new(ApplyPageType::Even, vec![text_paragraph("mp", 0, 0)])]);
        // offset=5 → masterpage5
        let result = encode_section(&section, 0, 0, 5, 0, EncodeOptions::default()).unwrap();
        let (path, xml) = &result.master_pages[0];
        assert_eq!(path, "Contents/masterpage5.xml");
        assert!(xml.contains(r#"id="masterpage5""#));
        assert!(xml.contains(r#"type="EVEN""#));
    }

    // ── Master pages go through the paragraph encoder ─────

    fn master_section(mp: hwpforge_core::section::MasterPage) -> Section {
        let mut section = simple_section("body");
        section.master_pages = Some(vec![mp]);
        section
    }

    fn master_part(section: &Section) -> (String, String, Vec<crate::EncodeWarning>) {
        let result = encode_section(section, 0, 0, 0, 0, EncodeOptions::default()).unwrap();
        let (path, xml) = result.master_pages[0].clone();
        (path, xml, result.warnings)
    }

    fn sample_chart() -> Control {
        use hwpforge_core::chart::{ChartData, ChartGrouping, ChartType, LegendPosition};
        Control::Chart {
            chart_type: ChartType::Bar,
            data: ChartData::category(&["A", "B"], &[("Series1", [1.0, 2.0].as_slice())]),
            width: HwpUnit::new(10000).unwrap(),
            height: HwpUnit::new(8000).unwrap(),
            title: None,
            legend: LegendPosition::default(),
            grouping: ChartGrouping::Clustered,
            bar_shape: None,
            explosion: None,
            of_pie_type: None,
            radar_style: None,
            wireframe: None,
            bubble_3d: None,
            scatter_style: None,
            show_markers: None,
            stock_variant: None,
        }
    }

    // 이것을 실패시키는 것: 바탕쪽 part 의 `apply_run_xml_replacements` 를
    // 건너뛰기 (`HWPTXT` 마커가 남고 `<hp:tab` 이 없음).
    #[test]
    fn master_page_text_gets_tab_and_line_break_elements() {
        use hwpforge_core::section::MasterPage;
        use hwpforge_foundation::ApplyPageType;
        let mp = MasterPage::new(ApplyPageType::Both, vec![text_paragraph("L\tR\n2 A&B", 0, 0)]);
        let (_, xml, _) = master_part(&master_section(mp));
        assert!(xml.contains("<hp:tab"), "{xml}");
        assert!(xml.contains("<hp:lineBreak/>"), "{xml}");
        assert!(xml.contains("A&amp;B"), "escaped once: {xml}");
        assert!(!xml.contains("&amp;amp;"), "{xml}");
        assert!(!xml.contains("HWPTXT"), "marker left in the part: {xml}");
        assert!(!xml.contains(marker_salt()), "{xml}");
    }

    // 이것을 실패시키는 것: 바탕쪽 문단에서 글자 아닌 run 을 빼고 인코드하기
    // (종전 `_ => {}`).
    #[test]
    fn master_page_keeps_shape_runs() {
        use hwpforge_core::section::MasterPage;
        use hwpforge_foundation::ApplyPageType;
        let rect = Control::rect(HwpUnit::new(5000).unwrap(), HwpUnit::new(3000).unwrap()).unwrap();
        let para = Paragraph::with_runs(
            vec![
                Run::control(rect, CharShapeIndex::new(0)),
                Run::text("뒤", CharShapeIndex::new(0)),
            ],
            ParaShapeIndex::new(0),
        );
        let (_, xml, warnings) =
            master_part(&master_section(MasterPage::new(ApplyPageType::Both, vec![para])));
        assert_eq!(xml.matches("<hp:rect").count(), 1, "{xml}");
        assert!(xml.contains("<hp:t>뒤</hp:t>"), "{xml}");
        assert!(warnings.iter().all(|w| w.code() != "CONTENT_LOST"), "{warnings:?}");
    }

    // 이것을 실패시키는 것: 빈 글자 run 을 생략해 run 0개 문단을 쓰기.
    #[test]
    fn master_page_empty_paragraph_keeps_a_run() {
        use hwpforge_core::section::MasterPage;
        use hwpforge_foundation::ApplyPageType;
        let para = Paragraph::with_runs(
            vec![Run::text("", CharShapeIndex::new(3))],
            ParaShapeIndex::new(0),
        );
        let (_, xml, _) =
            master_part(&master_section(MasterPage::new(ApplyPageType::Both, vec![para])));
        assert!(xml.contains(r#"<hp:run charPrIDRef="3""#), "{xml}");
    }

    // 이것을 실패시키는 것: 바탕쪽 루트·subList 값을 하드코딩하기 —
    // 범위 표 하나(LAST_PAGE·OPTIONAL_PAGE·EVEN), `pageNumber`·`pageDuplicate`·
    // `pageFront`·`vertAlign` 고정, `textWidth`/`textHeight` 고정, 0 일 때의
    // 기본값 제거.
    #[test]
    fn master_page_root_and_area_attributes_round_out() {
        use hwpforge_core::section::{MasterPage, MasterPageSpecial};
        use hwpforge_foundation::{ApplyPageType, VerticalAlign};
        let mut mp = MasterPage::new(ApplyPageType::Both, vec![text_paragraph("x", 0, 0)]);
        mp.special = Some(MasterPageSpecial::OptionalPage { page_number: 3 });
        mp.page_duplicate = true;
        mp.page_front = true;
        mp.vert_align = VerticalAlign::Bottom;
        mp.text_width = HwpUnit::new(49892).unwrap();
        mp.text_height = HwpUnit::new(67181).unwrap();
        let (_, xml, _) = master_part(&master_section(mp));
        assert!(
            xml.contains(r#"type="OPTIONAL_PAGE" pageNumber="3" pageDuplicate="1" pageFront="1">"#),
            "{xml}"
        );
        assert!(xml.contains(r#"vertAlign="BOTTOM""#), "{xml}");
        assert!(xml.contains(r#"textWidth="49892" textHeight="67181""#), "{xml}");

        let mut last = MasterPage::new(ApplyPageType::Both, vec![text_paragraph("x", 0, 0)]);
        last.special = Some(MasterPageSpecial::LastPage);
        let (_, xml, _) = master_part(&master_section(last));
        assert!(
            xml.contains(r#"type="LAST_PAGE" pageNumber="0" pageDuplicate="0" pageFront="0">"#),
            "{xml}"
        );
        // 크기를 모르면 종전 출력 그대로.
        assert!(xml.contains(r#"textWidth="42520" textHeight="65762""#), "{xml}");

        let even = MasterPage::new(ApplyPageType::Even, vec![text_paragraph("x", 0, 0)]);
        let (_, xml, _) = master_part(&master_section(even));
        assert!(xml.contains(r#"type="EVEN" pageNumber="0""#), "{xml}");
    }

    // 이것을 실패시키는 것: 바탕쪽 part 의 금지 문자 제거를 건너뛰기, 또는
    // 경고 part 를 구역 part 이름으로 쓰기.
    #[test]
    fn master_page_forbidden_chars_are_removed_and_reported_on_its_part() {
        use hwpforge_core::section::MasterPage;
        use hwpforge_foundation::ApplyPageType;
        let mp = MasterPage::new(ApplyPageType::Both, vec![text_paragraph("a\u{1}b", 0, 0)]);
        let (_, xml, warnings) = master_part(&master_section(mp));
        assert!(!xml.contains('\u{1}'), "{xml}");
        assert!(
            warnings.iter().any(|w| matches!(
                w,
                crate::EncodeWarning::XmlForbiddenCharsRemoved { part, .. }
                    if part == "Contents/masterpage0.xml"
            )),
            "{warnings:?}"
        );
    }

    // 이것을 실패시키는 것: 바탕쪽 sink 의 part 를 구역 part 로 두기, 또는 전역
    // 번호 대신 구역 안 순번을 쓰기.
    #[test]
    fn master_page_losses_name_the_real_master_page_part() {
        use hwpforge_core::section::MasterPage;
        use hwpforge_foundation::ApplyPageType;
        let lost = Paragraph::with_runs(
            vec![Run::control(
                Control::Unknown { tag: "zzq".into(), data: None },
                CharShapeIndex::new(0),
            )],
            ParaShapeIndex::new(0),
        );
        let mut s1 = simple_section("second");
        s1.master_pages = Some(vec![MasterPage::new(ApplyPageType::Both, vec![lost])]);
        // 구역 0 이 바탕쪽 하나를 앞에서 차지했다 → 이 바탕쪽은 masterpage1.
        let result = encode_section(&s1, 1, 0, 1, 0, EncodeOptions::default()).unwrap();
        assert_eq!(result.master_pages[0].0, "Contents/masterpage1.xml");
        let lost: Vec<_> = result
            .warnings
            .iter()
            .filter_map(|w| match w {
                crate::EncodeWarning::ContentLost { part, path, kind, .. } => {
                    Some((part.as_str(), path.to_string(), kind.as_str()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            lost,
            [(
                "Contents/masterpage1.xml",
                "section[1].masterpage[1].npara[0]".to_string(),
                "unknown"
            )]
        );
    }

    // 이것을 실패시키는 것: 바탕쪽 차트 갈래를 지우기 — 바탕쪽 part 가 본문
    // 첫 차트와 같은 `Chart/chart1.xml` 을 가리키고 경고가 없다.
    #[test]
    fn master_page_chart_is_reported_not_referenced() {
        use hwpforge_core::section::MasterPage;
        use hwpforge_foundation::ApplyPageType;
        let chart_para = |c: Control| {
            Paragraph::with_runs(
                vec![Run::control(c, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )
        };
        let embedded = Control::EmbeddedChart {
            chart_xml: "<?xml version=\"1.0\"?><c:chartSpace/>".to_string(),
            ole_bytes: vec![1, 2, 3],
            width: HwpUnit::new(10000).unwrap(),
            height: HwpUnit::new(8000).unwrap(),
            placement: None,
        };
        let mut section =
            Section::with_paragraphs(vec![chart_para(sample_chart())], PageSettings::a4());
        section.master_pages = Some(vec![MasterPage::new(
            ApplyPageType::Both,
            vec![chart_para(sample_chart()), chart_para(embedded)],
        )]);
        let result = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap();
        assert_eq!(result.charts.len(), 1, "only the body chart is packaged");
        assert!(result.embedded_oles.is_empty());
        let (_, mp_xml) = &result.master_pages[0];
        assert!(!mp_xml.contains("chartIDRef"), "{mp_xml}");
        assert!(!mp_xml.contains("binaryItemIDRef=\"ole"), "{mp_xml}");
        let kinds: Vec<_> = result
            .warnings
            .iter()
            .filter_map(|w| match w {
                crate::EncodeWarning::ContentLost { part, kind, .. } => {
                    Some((part.as_str(), kind.as_str()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            kinds,
            [("Contents/masterpage0.xml", "chart"), ("Contents/masterpage0.xml", "embedded_chart")]
        );
    }

    #[test]
    fn master_page_chart_only_paragraph_keeps_an_empty_run() {
        use hwpforge_core::section::MasterPage;
        use hwpforge_foundation::ApplyPageType;
        let para = Paragraph::with_runs(
            vec![Run::control(sample_chart(), CharShapeIndex::new(4))],
            ParaShapeIndex::new(0),
        );
        let (_, xml, warnings) =
            master_part(&master_section(MasterPage::new(ApplyPageType::Both, vec![para])));
        assert!(xml.contains(r#"<hp:run charPrIDRef="4""#), "{xml}");
        assert!(!xml.contains("chartIDRef"), "{xml}");
        assert!(warnings.iter().any(|w| w.code() == "CONTENT_LOST"), "{warnings:?}");
    }

    #[test]
    fn masterpage_refs_in_secpr() {
        use hwpforge_core::section::MasterPage;
        use hwpforge_foundation::ApplyPageType;
        let mut section = simple_section("body");
        section.master_pages =
            Some(vec![MasterPage::new(ApplyPageType::Both, vec![text_paragraph("mp", 0, 0)])]);
        let result = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap();
        assert!(
            result.xml.contains(r#"<hp:masterPage idRef="masterpage0"/>"#),
            "secPr must reference the master page"
        );
    }

    // ── page_break / column_break encoding ───────────────────────

    #[test]
    fn page_break_encodes_as_one() {
        let mut para = text_paragraph("break here", 0, 0);
        para.page_break = true;
        let section =
            Section::with_paragraphs(vec![text_paragraph("first", 0, 0), para], PageSettings::a4());
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"pageBreak="1""#), "page_break=true must encode as pageBreak=1");
    }

    #[test]
    fn column_break_encodes_as_one() {
        let mut para = text_paragraph("col break", 0, 0);
        para.column_break = true;
        let section =
            Section::with_paragraphs(vec![text_paragraph("first", 0, 0), para], PageSettings::a4());
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"columnBreak="1""#));
    }

    #[test]
    fn page_break_roundtrips() {
        let mut para = text_paragraph("break", 0, 0);
        para.page_break = true;
        let section =
            Section::with_paragraphs(vec![text_paragraph("first", 0, 0), para], PageSettings::a4());
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        assert!(!result.paragraphs[0].page_break, "first para must NOT have page_break");
        assert!(result.paragraphs[1].page_break, "second para must have page_break");
    }

    // ── Bookmark (Point) encoding ────────────────────────────────

    #[test]
    fn bookmark_point_encoding() {
        use hwpforge_core::control::Control;
        use hwpforge_foundation::BookmarkType;
        let ctrl =
            Control::Bookmark { name: "mymark".to_string(), bookmark_type: BookmarkType::Point };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains("<hp:bookmark"), "must emit bookmark element");
        assert!(xml.contains(r#"name="mymark""#));
    }

    // ── Bookmark SpanStart/SpanEnd encoding ──────────────────────

    #[test]
    fn bookmark_span_encoding() {
        use hwpforge_core::control::Control;
        use hwpforge_foundation::BookmarkType;
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![
                    Run::control(
                        Control::Bookmark {
                            name: "span1".to_string(),
                            bookmark_type: BookmarkType::SpanStart,
                        },
                        CharShapeIndex::new(0),
                    ),
                    Run::text("covered text", CharShapeIndex::new(0)),
                    Run::control(
                        Control::Bookmark {
                            name: "span1".to_string(),
                            bookmark_type: BookmarkType::SpanEnd,
                        },
                        CharShapeIndex::new(0),
                    ),
                ],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        // SpanStart produces fieldBegin type="BOOKMARK"
        assert!(xml.contains(r#"type="BOOKMARK""#), "BOOKMARK fieldBegin required");
        assert!(xml.contains(r#"name="span1""#));
        // SpanEnd produces fieldEnd
        assert!(xml.contains("<hp:fieldEnd"), "fieldEnd required for SpanEnd");
        assert!(!xml.contains("__HWPBM_"), "no leftover SpanStart marker");
        assert!(!xml.contains("__HWPBE_"), "no leftover SpanEnd marker");
    }

    #[test]
    fn bookmark_span_end_without_start_is_skipped() {
        use hwpforge_core::control::Control;
        use hwpforge_foundation::BookmarkType;
        // SpanEnd without matching SpanStart should be silently skipped
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![
                    Run::text("text", CharShapeIndex::new(0)),
                    Run::control(
                        Control::Bookmark {
                            name: "orphan".to_string(),
                            bookmark_type: BookmarkType::SpanEnd,
                        },
                        CharShapeIndex::new(0),
                    ),
                ],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        // Should not panic or error
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains("<hp:t>text</hp:t>"), "text must still be present");
    }

    // ── IndexMark encoding ────────────────────────────────────────

    #[test]
    fn indexmark_encoding() {
        use hwpforge_core::control::Control;
        let ctrl = Control::IndexMark {
            primary: "색인항목".to_string(),
            secondary: Some("부항목".to_string()),
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains("<hp:indexmark"), "indexmark element required");
        assert!(xml.contains("색인항목"), "primary key must be present");
        assert!(xml.contains("부항목"), "secondary key must be present");
    }

    // ── Field encoding ────────────────────────────────────────────

    #[test]
    fn leading_control_run_gets_secpr_carrier_at_index_zero() {
        // 첫 문단이 [NewNumber, Text]면 secPr 가 둘째
        // run 으로 밀려 한컴 계약(secPr = 첫 run)을 깬다 — 전용 carrier
        // run 이 index 0 에 삽입돼야 한다.
        use hwpforge_core::control::{Control, NewNumberKind};
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![
                    Run::control(
                        Control::NewNumber { kind: NewNumberKind::Page, number: 7 },
                        CharShapeIndex::new(0),
                    ),
                    Run::text("본문", CharShapeIndex::new(0)),
                ],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        let first_run = xml.find("<hp:run").expect("first run");
        let sec_pr = xml.find("<hp:secPr").expect("secPr present");
        let new_num = xml.find("<hp:newNum").expect("newNum present");
        assert!(
            sec_pr > first_run && sec_pr < new_num,
            "secPr 는 첫 run(carrier)에, newNum 은 그 뒤에: secPr@{sec_pr} newNum@{new_num}"
        );
    }

    // 이것을 실패시키는 것: control-only 첫 문단의 secPr carrier를 글자 모양 0으로 쓰기.
    #[test]
    fn secpr_carrier_inherits_first_control_character_shape() {
        use hwpforge_core::control::{Control, NewNumberKind};
        for with_text in [false, true] {
            let mut runs = vec![Run::control(
                Control::NewNumber { kind: NewNumberKind::Page, number: 1 },
                CharShapeIndex::new(8),
            )];
            if with_text {
                runs.push(Run::text("본문", CharShapeIndex::new(3)));
            }
            let section = Section::with_paragraphs(
                vec![Paragraph::with_runs(runs, ParaShapeIndex::new(0))],
                PageSettings::a4(),
            );
            let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
            let start = xml.find("<hp:run").unwrap();
            let end = start + xml[start..].find('>').unwrap();
            assert_eq!(&xml[start..=end], r#"<hp:run charPrIDRef="8">"#);
            assert!(
                xml[start..].find("<hp:secPr").unwrap() < xml[start..].find("<hp:newNum").unwrap()
            );
        }
    }

    #[test]
    fn new_number_encodes_as_hancom_shaped_newnum() {
        // 한컴 실측 형태: `<hp:newNum num="7" numType="PAGE"/>` (자기닫힘).
        use hwpforge_core::control::{Control, NewNumberKind};
        let ctrl = Control::NewNumber { kind: NewNumberKind::Page, number: 7 };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(
            xml.contains(r#"<hp:newNum num="7" numType="PAGE"/>"#),
            "한컴 실측 형태와 일치해야 함: {xml}"
        );
    }

    #[test]
    fn new_number_unknown_kind_is_skipped_not_fabricated() {
        // 미지 wire kind 에 numType 을 지어내는 것은 fake support — 스킵.
        use hwpforge_core::control::{Control, NewNumberKind};
        let ctrl = Control::NewNumber { kind: NewNumberKind::Unknown, number: 3 };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        // 주의: `<hp:numbering ... newNum="1">` (각주/미주 속성)과 구분하기
        // 위해 요소 시작 태그로 매칭한다.
        assert!(!xml.contains("<hp:newNum"), "Unknown kind 는 인코딩 금지");
    }

    #[test]
    fn page_hiding_encodes_as_hancom_shaped_pagehiding() {
        // 한컴 실측 형태: 6속성 전부 병기, 배경만 = hideFill="1".
        use hwpforge_core::control::Control;
        let ctrl = Control::PageHiding {
            hide_header: false,
            hide_footer: false,
            hide_master_page: false,
            hide_border: false,
            hide_fill: true,
            hide_page_num: false,
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(
            xml.contains(
                r#"<hp:pageHiding hideHeader="0" hideFooter="0" hideMasterPage="0" hideBorder="0" hideFill="1" hidePageNum="0"/>"#
            ),
            "한컴 실측 형태와 일치해야 함: {xml}"
        );
    }

    #[test]
    fn field_pagenum_produces_autonum() {
        // PageNum moved from FieldType::PageNum to Control::InlinePageNumber.
        use hwpforge_core::control::{Control, InlinePageKind};
        let ctrl = Control::InlinePageNumber { kind: InlinePageKind::CurrentPage };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(
            xml.contains(r#"<hp:autoNum num="1" numType="PAGE">"#),
            "autoNum for InlinePageNumber"
        );
        assert!(xml.contains("<hp:autoNumFormat"), "autoNumFormat required");
    }

    #[test]
    fn field_date_produces_summary_type() {
        use hwpforge_core::control::Control;
        use hwpforge_foundation::FieldType;
        let ctrl = Control::Field {
            field_type: FieldType::ModifiedTime,
            hint_text: None,
            help_text: None,
            name: None,
            display_text: String::new(),
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        // Date uses SUMMERY type (한글 typo)
        assert!(xml.contains(r#"type="SUMMERY""#), "Date field must use SUMMERY type");
        assert!(xml.contains(r#"fieldid="628321650""#), "Date field must use fieldid 628321650");
        assert!(xml.contains("$modifiedtime"), "Date field Command must be $modifiedtime");
    }

    #[test]
    fn field_time_produces_summary_createtime() {
        use hwpforge_core::control::Control;
        use hwpforge_foundation::FieldType;
        let ctrl = Control::Field {
            field_type: FieldType::CreatedTime,
            hint_text: None,
            help_text: None,
            name: None,
            display_text: String::new(),
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"type="SUMMERY""#));
        assert!(xml.contains("$createtime"));
    }

    #[test]
    fn field_docsummary_produces_summary_author() {
        use hwpforge_core::control::Control;
        use hwpforge_foundation::FieldType;
        let ctrl = Control::Field {
            field_type: FieldType::Author,
            hint_text: None,
            help_text: None,
            name: None,
            display_text: String::new(),
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"type="SUMMERY""#));
        assert!(xml.contains("$author"));
    }

    /// A SUMMERY field with a cached value must emit it in the
    /// body between fieldBegin/fieldEnd (an empty `<hp:t/>` body triggers
    /// 한컴's "낮은 보안 수준 복구" warning), and the value must survive a
    /// Core → HWPX → Core round-trip.
    #[test]
    fn summary_cached_value_emitted_in_body_and_roundtrips() {
        use hwpforge_core::control::Control;
        use hwpforge_foundation::FieldType;
        let ctrl = Control::Field {
            field_type: FieldType::Author,
            hint_text: None,
            help_text: None,
            name: None,
            display_text: "SoeBuri".to_string(),
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        // Body carries the cached value, NOT an empty `<hp:t/>`.
        assert!(xml.contains("<hp:t>SoeBuri</hp:t>"), "cached value missing from body: {xml}");
        // Round-trip: decode the field back and confirm display_text survives.
        let decoded = lossy_roundtrip_decode_first_control(Control::Field {
            field_type: FieldType::Author,
            hint_text: None,
            help_text: None,
            name: None,
            display_text: "SoeBuri".to_string(),
        });
        match decoded {
            Control::Field { ref display_text, .. } => {
                assert_eq!(display_text, "SoeBuri", "display_text lost on round-trip");
            }
            other => panic!("expected Control::Field, got {other:?}"),
        }
    }

    /// A PATH field also carries its cached resolved path in the
    /// body (was hardcoded empty before the fix).
    #[test]
    fn path_field_cached_value_emitted_in_body() {
        use hwpforge_core::control::{Control, PathFieldCommand};
        let ctrl = Control::PathField {
            command: PathFieldCommand::PathAndFileName,
            display_text: "/tmp/doc.hwpx".to_string(),
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"type="PATH""#));
        assert!(xml.contains("<hp:t>/tmp/doc.hwpx</hp:t>"), "PATH cached value missing: {xml}");
    }

    #[test]
    fn field_userinfo_produces_summary_lastsaveby() {
        use hwpforge_core::control::Control;
        use hwpforge_foundation::FieldType;
        let ctrl = Control::Field {
            field_type: FieldType::LastSavedBy,
            hint_text: None,
            help_text: None,
            name: None,
            display_text: String::new(),
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"type="SUMMERY""#));
        assert!(xml.contains("$lastsaveby"));
    }

    #[test]
    fn field_clickhere_produces_correct_format() {
        use hwpforge_core::control::Control;
        use hwpforge_foundation::FieldType;
        let ctrl = Control::Field {
            field_type: FieldType::ClickHere,
            hint_text: Some("클릭하세요".to_string()),
            help_text: Some("도움말".to_string()),
            name: None,
            display_text: String::new(),
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"type="CLICK_HERE""#), "ClickHere field type");
        assert!(xml.contains(r#"fieldid="627272811""#), "ClickHere fieldid");
        assert!(xml.contains("클릭하세요"), "hint text must appear");
    }

    // ── LOSSY-policy round-trip tests ──────────────────────
    //
    // These tests pin the *intentional* lossy mapping documented in the
    // encoder arms for DateCodeField / PathField / UnknownSummary. They
    // exist so a future encoder change that silently fixes round-trip
    // (e.g. switching to a different HWPX representation) is caught and
    // the lossy-policy comments can be updated rather than left stale.

    #[test]
    fn lossy_datecodefield_emits_summary_token() {
        // %dte time-mode → $createtime SUMMERY (lossy; raw_command kept as display).
        use hwpforge_core::control::Control;
        let ctrl = Control::DateCodeField { is_time_mode: true, display_text: String::new() };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"type="SUMMERY""#), "DateCodeField surrogates SUMMERY");
        assert!(xml.contains("$createtime"), "time-mode → $createtime token");
    }

    #[test]
    fn pathfield_emits_native_path_wire() {
        // PathField now emits Hancom-native
        // `type="PATH"` with `Format=` param, distinct `fieldid`, and
        // `editable="0"`. Replaces the prior LOSSY SUMMERY surrogate.
        use hwpforge_core::control::{Control, PathFieldCommand};
        let ctrl = Control::PathField {
            command: PathFieldCommand::PathAndFileName,
            display_text: String::new(),
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"type="PATH""#), "PathField must emit type=\"PATH\"");
        assert!(
            xml.contains(r#"fieldid="628121972""#),
            "PathField must use PATH fieldid 628121972 (not SUMMERY's 628321650)",
        );
        assert!(xml.contains(r#"editable="0""#), "PathField must be editable=\"0\"");
        assert!(
            xml.contains(r#"<hp:stringParam name="Format">$P$F</hp:stringParam>"#),
            "PathField must carry the command in the Format param (not Property)",
        );
        assert!(
            xml.contains(r#"<hp:stringParam name="Command">$P$F</hp:stringParam>"#),
            "PathField must also surface Command",
        );
        assert!(
            !xml.contains(r#"<hp:stringParam name="Property">$P$F</hp:stringParam>"#),
            "PathField must NOT emit the SUMMERY-style Property param",
        );
    }

    #[test]
    fn lossy_unknown_summary_carries_raw_token() {
        use hwpforge_core::control::Control;
        let ctrl =
            Control::UnknownSummary { token: "$company".to_string(), display_text: String::new() };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"type="SUMMERY""#));
        assert!(xml.contains("$company"), "unknown raw token must surface in SUMMERY");
    }

    // ── actual encoder→decoder round-trip
    // assertions for the lossy policy. The three `lossy_*` tests above
    // only inspect the emission XML; these tests close the loop by
    // decoding the emitted XML and asserting what the encoder comments
    // claim the round-trip yields. If any of these flip, the lossy
    // comments need to be updated.

    /// Helper: encode a single-control section, decode it back, return
    /// the first decoded `Control`. Panics if shape changed.
    fn lossy_roundtrip_decode_first_control(
        ctrl: hwpforge_core::control::Control,
    ) -> hwpforge_core::control::Control {
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        let parsed =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .expect("decoder must accept its own encoder output");
        for para in &parsed.paragraphs {
            for run in &para.runs {
                if let RunContent::Control(c) = &run.content {
                    return (**c).clone();
                }
            }
        }
        panic!("no decoded Control in round-trip output");
    }

    #[test]
    fn lossy_roundtrip_datecodefield_time_becomes_createdtime() {
        use hwpforge_core::control::Control;
        let ctrl = Control::DateCodeField { is_time_mode: true, display_text: String::new() };
        let decoded = lossy_roundtrip_decode_first_control(ctrl);
        match decoded {
            Control::Field { field_type, .. } => {
                assert_eq!(
                    field_type,
                    hwpforge_foundation::FieldType::CreatedTime,
                    "%dte time-mode lossy round-trip must decode as CreatedTime",
                );
            }
            other => panic!("expected Field(CreatedTime), got {other:?}"),
        }
    }

    #[test]
    fn lossy_roundtrip_datecodefield_date_becomes_modifiedtime() {
        use hwpforge_core::control::Control;
        let ctrl = Control::DateCodeField { is_time_mode: false, display_text: String::new() };
        let decoded = lossy_roundtrip_decode_first_control(ctrl);
        match decoded {
            Control::Field { field_type, .. } => {
                assert_eq!(
                    field_type,
                    hwpforge_foundation::FieldType::ModifiedTime,
                    "%dte date-mode lossy round-trip must decode as ModifiedTime",
                );
            }
            other => panic!("expected Field(ModifiedTime), got {other:?}"),
        }
    }

    #[test]
    fn pathfield_roundtrip_preserves_command_lossless() {
        // replaces the prior LOSSY round-trip. With
        // the new `type="PATH"` builder + decoder arm, all three typed
        // PathFieldCommand variants round-trip without value loss.
        use hwpforge_core::control::{Control, PathFieldCommand};
        for cmd in
            [PathFieldCommand::PathAndFileName, PathFieldCommand::Path, PathFieldCommand::FileName]
        {
            let decoded = lossy_roundtrip_decode_first_control(Control::PathField {
                command: cmd.clone(),
                display_text: String::new(),
            });
            match decoded {
                Control::PathField { ref command, .. } => {
                    assert_eq!(*command, cmd, "PathField command must round-trip lossless");
                }
                other => {
                    panic!("expected Control::PathField({cmd:?}), got {other:?}");
                }
            }
        }
    }

    #[test]
    fn pathfield_unknown_command_roundtrips_as_unknown() {
        // A non-canonical `$X` Command should round-trip as
        // `PathFieldCommand::Unknown("$X")` (no silent collapse to
        // `UnknownSummary` like the prior LOSSY policy).
        use hwpforge_core::control::{Control, PathFieldCommand};
        let ctrl = Control::PathField {
            command: PathFieldCommand::Unknown("$X".to_string()),
            display_text: String::new(),
        };
        let decoded = lossy_roundtrip_decode_first_control(ctrl);
        match decoded {
            Control::PathField { ref command, .. } => match command {
                PathFieldCommand::Unknown(s) => assert_eq!(s, "$X"),
                other => panic!("expected PathFieldCommand::Unknown(\"$X\"), got {other:?}"),
            },
            other => panic!("expected Control::PathField, got {other:?}"),
        }
    }

    #[test]
    fn lossy_roundtrip_unknown_summary_preserves_token() {
        use hwpforge_core::control::Control;
        let ctrl =
            Control::UnknownSummary { token: "$company".to_string(), display_text: String::new() };
        let decoded = lossy_roundtrip_decode_first_control(ctrl);
        match decoded {
            Control::UnknownSummary { ref token, .. } => {
                assert_eq!(token, "$company", "unknown $token must round-trip verbatim");
            }
            other => panic!("expected UnknownSummary($company), got {other:?}"),
        }
    }

    // ── LOSSLESS round-trip gates ────────
    //
    // These pin the lossless-by-design path for the 5 SUMMERY tokens
    // and the 2 inline page-number kinds. They force the encoder
    // emission and the decoder parse to agree on the wire format —
    // if either side desyncs (e.g. encoder emits a new SUMMERY token
    // the decoder does not recognize, or decoder maps autoNum
    // numType="TOTAL_PAGE" to the wrong kind), one of these flips
    // before the encoder/decoder ship as a pair.
    //
    // The kind ↔ numType mapping (CurrentPage → PAGE, TotalPages →
    // TOTAL_PAGE) is symmetric across encoder/decoder, so a known kind
    // round-trips losslessly (the wire flag is no longer part of the
    // core IR).

    #[test]
    fn roundtrip_summary_author_lossless() {
        use hwpforge_core::control::Control;
        use hwpforge_foundation::FieldType;
        let ctrl = Control::Field {
            field_type: FieldType::Author,
            hint_text: None,
            help_text: None,
            name: None,
            display_text: String::new(),
        };
        let decoded = lossy_roundtrip_decode_first_control(ctrl.clone());
        assert_eq!(decoded, ctrl, "SUMMERY $author must round-trip lossless");
    }

    #[test]
    fn roundtrip_summary_lastsavedby_lossless() {
        use hwpforge_core::control::Control;
        use hwpforge_foundation::FieldType;
        let ctrl = Control::Field {
            field_type: FieldType::LastSavedBy,
            hint_text: None,
            help_text: None,
            name: None,
            display_text: String::new(),
        };
        let decoded = lossy_roundtrip_decode_first_control(ctrl.clone());
        assert_eq!(decoded, ctrl, "SUMMERY $lastsaveby must round-trip lossless");
    }

    #[test]
    fn roundtrip_summary_createdtime_lossless() {
        use hwpforge_core::control::Control;
        use hwpforge_foundation::FieldType;
        let ctrl = Control::Field {
            field_type: FieldType::CreatedTime,
            hint_text: None,
            help_text: None,
            name: None,
            display_text: String::new(),
        };
        let decoded = lossy_roundtrip_decode_first_control(ctrl.clone());
        assert_eq!(decoded, ctrl, "SUMMERY $createtime must round-trip lossless");
    }

    #[test]
    fn roundtrip_summary_modifiedtime_lossless() {
        use hwpforge_core::control::Control;
        use hwpforge_foundation::FieldType;
        let ctrl = Control::Field {
            field_type: FieldType::ModifiedTime,
            hint_text: None,
            help_text: None,
            name: None,
            display_text: String::new(),
        };
        let decoded = lossy_roundtrip_decode_first_control(ctrl.clone());
        assert_eq!(decoded, ctrl, "SUMMERY $modifiedtime must round-trip lossless");
    }

    #[test]
    fn roundtrip_summary_title_lossless() {
        // Title is a typed FieldType variant.
        // No emission-only or parse-only test covers it; this is the
        // sole gate ensuring encoder ↔ decoder agree on `$title`.
        use hwpforge_core::control::Control;
        use hwpforge_foundation::FieldType;
        let ctrl = Control::Field {
            field_type: FieldType::Title,
            hint_text: None,
            help_text: None,
            name: None,
            display_text: String::new(),
        };
        let decoded = lossy_roundtrip_decode_first_control(ctrl.clone());
        assert_eq!(decoded, ctrl, "SUMMERY $title must round-trip lossless");
    }

    #[test]
    fn roundtrip_inline_pagenumber_currentpage_lossless() {
        use hwpforge_core::control::{Control, InlinePageKind};
        let ctrl = Control::InlinePageNumber { kind: InlinePageKind::CurrentPage };
        let decoded = lossy_roundtrip_decode_first_control(ctrl.clone());
        assert_eq!(decoded, ctrl, "autoNum PAGE must round-trip lossless");
    }

    #[test]
    fn roundtrip_inline_pagenumber_totalpages_lossless() {
        // TotalPages must not
        // collapse to CurrentPage in either direction. Encoder emits
        // numType="TOTAL_PAGE"; decoder maps it back to TotalPages
        // (kind preserved through the autoNum numType attribute).
        use hwpforge_core::control::{Control, InlinePageKind};
        let ctrl = Control::InlinePageNumber { kind: InlinePageKind::TotalPages };
        let decoded = lossy_roundtrip_decode_first_control(ctrl.clone());
        assert_eq!(decoded, ctrl, "autoNum TOTAL_PAGE must round-trip lossless");
    }

    #[test]
    fn roundtrip_inline_pagenumber_unknown_emits_no_autonum() {
        // Encoder skip path: InlinePageNumber{Unknown} must not
        // fabricate an autoNum. Decoder therefore sees no control.
        // If anyone collapses Unknown → CurrentPage, this flips.
        use hwpforge_core::control::{Control, InlinePageKind};
        let ctrl = Control::InlinePageNumber { kind: InlinePageKind::Unknown };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        // Note: `<hp:autoNumFormat>` is emitted unconditionally inside
        // `<hp:footNotePr>` / `<hp:endNotePr>` and is unrelated to
        // inline page numbers. Match the exact inline element form
        // `<hp:autoNum num=…>` instead.
        assert!(
            !xml.contains("<hp:autoNum num="),
            "InlinePageNumber{{Unknown}} must NOT emit <hp:autoNum num=...> (no fabrication)",
        );
    }

    /// Pins the `Clickhere:set:N:` self-referential N formula against
    /// the seven press-field instances observed across native
    /// fixtures. If the formula or the `rest` template ever drifts,
    /// this test catches it before HWPX→한컴 round-trip breaks
    /// silently.
    ///
    /// N is the UTF-16 length after `Clickhere:set:N:` minus one trailing space.
    #[test]
    fn clickhere_command_string_matches_hancom_fixture_n() {
        // (hint, help, hint_len, help_len, expected_N)
        let cases: &[(&str, &str, usize, usize, usize)] = &[
            // basic: hint-only, 23 한글 chars
            ("이곳을 마우스로 누르고 내용을 입력하세요.", "", 23, 0, 66),
            // with-help
            ("이메일 주소를 입력하세요", "예: user@example.com - 회사 이메일로 입력", 13, 32, 89),
            // empty-hint
            ("", "", 0, 0, 42),
            // multi #1
            ("이름 입력", "", 5, 0, 47),
            // multi #3 (with help)
            ("email@company.com", "회사 이메일을 입력하세요", 17, 13, 74),
            // named
            ("회사 이메일을 입력하세요", "user@company.com", 13, 16, 73),
        ];
        for (hint, help, hint_len, help_len, expected_n) in cases {
            let cmd = clickhere_command_string(hint, help, *hint_len, *help_len);
            assert!(
                cmd.starts_with(&format!("Clickhere:set:{expected_n}:")),
                "expected N={expected_n} for hint={hint:?} help={help:?}, got: {cmd:?}",
            );
            // Sanity: re-parse the embedded N to catch leading-zero or
            // off-by-one regressions in `saturating_sub`.
            let n_str = cmd.strip_prefix("Clickhere:set:").unwrap().split(':').next().unwrap();
            let n: usize = n_str.parse().expect("N must be a decimal integer");
            assert_eq!(n, *expected_n, "embedded N digits must match expected");
        }
    }

    // ── CrossRef encoding ─────────────────────────────────────────

    #[test]
    fn crossref_encoding() {
        use hwpforge_core::control::{Control, RefTarget};
        use hwpforge_foundation::{RefContentType, RefType};
        let ctrl = Control::CrossRef {
            target: RefTarget::Name("bookmark1".to_string()),
            ref_type: RefType::default(),
            content_type: RefContentType::default(),
            as_hyperlink: true,
            display_text: String::new(),
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"type="CROSSREF""#), "CROSSREF fieldBegin type");
        assert!(xml.contains("bookmark1"), "target name must appear");
        assert!(xml.contains("RefHyperLink"), "RefHyperLink param required");
        assert!(!xml.contains("__HWPXR_"), "no leftover CrossRef marker");
    }

    #[test]
    fn crossref_builders_emit_nonzero_matching_fieldid() {
        use hwpforge_foundation::{RefContentType, RefType};

        // 이것을 실패시키는 것: CROSSREF_FIELD_ID의 %xrf를 변경.
        let core_xml = build_crossref_run_xml(
            &hwpforge_core::control::RefTarget::Name("bookmark1".to_string()),
            "see bookmark1",
            &RefType::default(),
            &RefContentType::default(),
            true,
            0,
            0,
        );
        // fixup: fieldid is now the Hancom
        // `%xrf` ASCII magic constant (0x25787266 = 628650598), shared
        // across every CROSSREF instance in the document. Per-instance
        // identity is carried by `id` (begin_id) instead. Verified
        // against 11 native Hancom-authored .hwpx samples.
        assert!(!core_xml.contains(r#"fieldid="0""#), "Core CROSSREF must never emit fieldid=0");
        assert!(
            core_xml.contains(r#"fieldid="628650598""#),
            "Core CROSSREF fieldid must be the `%xrf` magic constant"
        );
        assert_eq!(
            core_xml.matches(r#"fieldid="628650598""#).count(),
            2,
            "fieldBegin and fieldEnd must share the `%xrf` magic fieldid"
        );
        assert!(
            core_xml.contains(r#"<hp:fieldEnd beginIDRef="1300000000" fieldid="628650598"/>"#),
            "fieldEnd beginIDRef must reference id, not fieldid"
        );
    }

    // ── Memo encoding ─────────────────────────────────────────────

    #[test]
    fn memo_encoding() {
        use hwpforge_core::control::Control;
        let ctrl = Control::Memo {
            content: vec![text_paragraph("Memo note", 0, 0)],
            anchor_runs: vec![Run::text("anchor", CharShapeIndex::new(0))],
            metadata: hwpforge_core::MemoMetadata::default(),
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"type="MEMO""#), "MEMO fieldBegin type");
        assert!(xml.contains("MemoShapeID"), "MemoShapeID param required");
        assert!(!xml.contains("__HWPME_"), "no leftover Memo marker");
    }

    // 이것을 실패시키는 것: placeholder_run_key의 hp:t를 hp:x로 변경.
    #[test]
    fn placeholder_key_connects_to_replacement() {
        let marker = next_marker("HWPTXT", 0);
        let xml = format!(r#"<hp:run charPrIDRef="7"><hp:t>{marker}</hp:t></hp:run>"#);
        let key = super::super::wire_rules::placeholder_run_key(7, &marker);
        assert_eq!(
            apply_run_xml_replacements(xml, &[(key, "RESOLVED".into())]).unwrap(),
            "RESOLVED"
        );
    }

    /// A child marker embedded in its parent's `real_xml` is resolved once the
    /// parent is spliced in, whichever order the pairs were registered in
    /// (#195). The encoder registers the child first (a memo body's tab run is
    /// encoded before the memo itself); the reversed order is checked too.
    // 이것을 실패시키는 것: `apply_run_xml_replacements` 를 한 pass 로 되돌리기
    // (루프 대신 `splice_pending_markers` 한 번) — 자식 마커가 남아 Err.
    #[test]
    fn apply_run_xml_replacements_resolves_nested_child_marker() {
        let child_marker = next_marker("HWPHL", 0);
        let parent_marker = next_marker("HWPME", 1);
        // Parent payload embeds the child marker (memo sublist containing a field).
        let parent_real = format!("<hp:fieldBegin/><hp:subList>{child_marker}</hp:subList>");
        // Only the parent marker is present in the base string; the child marker
        // appears only AFTER the parent is spliced in.
        let xml = format!("<p>before</p>{parent_marker}<p>after</p>");
        let child = (child_marker, "<hp:run>RESOLVED-CHILD</hp:run>".to_string());
        let parent = (parent_marker, parent_real);
        let expected = "<p>before</p><hp:fieldBegin/><hp:subList><hp:run>RESOLVED-CHILD</hp:run>\
                        </hp:subList><p>after</p>";
        for repls in [vec![child.clone(), parent.clone()], vec![parent, child]] {
            let out = apply_run_xml_replacements(xml.clone(), &repls).unwrap();
            assert_eq!(out, expected);
            assert_eq!(out, replacen_reference_fixpoint(xml.clone(), &repls));
        }
    }

    /// A marker that no replacement resolves fails the encode instead of being
    /// written (#195 safety net).
    // 이것을 실패시키는 것: `apply_run_xml_replacements` 의 `marker_salt()` 잔류
    // 검사를 지우기.
    #[test]
    fn apply_run_xml_replacements_rejects_leftover_marker() {
        let orphan = next_marker("HWPTXT", 0);
        let xml = super::super::wire_rules::placeholder_run_key(0, &orphan);
        for repls in [vec![], vec![(next_marker("HWPTXT", 0), "X".to_string())]] {
            let err = apply_run_xml_replacements(xml.clone(), &repls).unwrap_err();
            let HwpxError::InvalidStructure { detail } = err else { panic!("{err:?}") };
            // 이것을 실패시키는 것: detail 을 고정 문구로 되돌리기, 또는 marker 를
            // 통째로 넣기 (salt 노출).
            assert!(detail.contains("encoder bug"), "{detail}");
            assert!(detail.contains("1 internal replacement marker"), "{detail}");
            assert!(detail.contains("prefix: HWPTXT"), "{detail}");
            assert!(!detail.contains(marker_salt()), "salt must not leak: {detail}");
        }
    }

    /// User text that merely looks like a marker (no salt) is left alone and
    /// does not trip the safety net.
    // 이것을 실패시키는 것: 잔류 검사를 `marker_salt()` 대신 `"__HWP"` 접두로 하기.
    #[test]
    fn apply_run_xml_replacements_accepts_marker_lookalike_user_text() {
        let xml = "<hp:t>__HWPTXT_1_4__</hp:t>".to_string();
        assert_eq!(apply_run_xml_replacements(xml.clone(), &[]).unwrap(), xml);
    }

    // ── Dutmal encoding ────────────────────────────────────────────

    #[test]
    fn dutmal_encoding() {
        use hwpforge_core::control::Control;
        use hwpforge_core::control::{DutmalAlign, DutmalPosition};
        use hwpforge_foundation::{CharShapeIndex as CSI, ParaShapeIndex as PSI};
        let ctrl = Control::Dutmal {
            main_text: "漢".to_string(),
            sub_text: "한".to_string(),
            position: DutmalPosition::Top,
            sz_ratio: 50,
            align: DutmalAlign::Center,
            metadata: hwpforge_core::DutmalMetadata::default(),
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(vec![Run::control(ctrl, CSI::new(0))], PSI::new(0))],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains("<hp:dutmal"), "dutmal element required");
        assert!(xml.contains("漢"), "main text required");
        assert!(xml.contains("한"), "sub text required");
        assert!(xml.contains(r#"szRatio="50""#), "szRatio attribute required");
        assert!(xml.contains(r#"posType="TOP""#), "posType attribute required");
        assert!(xml.contains(r#"align="CENTER""#), "align attribute required");
    }

    #[test]
    fn dutmal_position_bottom_and_align_right() {
        use hwpforge_core::control::Control;
        use hwpforge_core::control::{DutmalAlign, DutmalPosition};
        let ctrl = Control::Dutmal {
            main_text: "A".to_string(),
            sub_text: "a".to_string(),
            position: DutmalPosition::Bottom,
            sz_ratio: 75,
            align: DutmalAlign::Right,
            metadata: hwpforge_core::DutmalMetadata::default(),
        };
        let xml_result =
            encode_dutmal_to_hx("A", "a", DutmalPosition::Bottom, 75, DutmalAlign::Right, 0);
        assert_eq!(xml_result.pos_type, "BOTTOM");
        assert_eq!(xml_result.align, "RIGHT");
        assert_eq!(xml_result.sz_ratio, 75);
        let _ = ctrl; // suppress unused warning
    }

    #[test]
    fn dutmal_position_left_encodes() {
        use hwpforge_core::control::{DutmalAlign, DutmalPosition};
        let hx = encode_dutmal_to_hx("X", "x", DutmalPosition::Left, 60, DutmalAlign::Left, 0);
        assert_eq!(hx.pos_type, "LEFT");
        assert_eq!(hx.align, "LEFT");
    }

    #[test]
    fn dutmal_position_right_encodes() {
        use hwpforge_core::control::{DutmalAlign, DutmalPosition};
        let hx = encode_dutmal_to_hx("X", "x", DutmalPosition::Right, 60, DutmalAlign::Center, 0);
        assert_eq!(hx.pos_type, "RIGHT");
    }

    // ── Compose encoding ───────────────────────────────────────────

    #[test]
    fn compose_encoding() {
        use hwpforge_core::control::Control;
        let ctrl = Control::Compose {
            compose_text: "AB".to_string(),
            circle_type: "CIRCLE".to_string(),
            char_sz: 100,
            compose_type: "COMPOSE".to_string(),
            char_pr_ids: vec![u32::MAX; 10],
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains("<hp:compose"), "compose element required");
        assert!(xml.contains(r#"charPrCnt="10""#), "10 charPr entries required");
        assert!(xml.contains("AB"), "compose text required");
    }

    #[test]
    fn encode_compose_has_ten_charpr_entries() {
        let hx = encode_compose_to_hx("AB", "CIRCLE", 100, "COMPOSE", &[u32::MAX; 10]);
        assert_eq!(hx.char_prs.len(), 10, "always 10 charPr entries");
        // All must have pr_id_ref = u32::MAX (HWPX sentinel)
        for cp in &hx.char_prs {
            assert_eq!(cp.pr_id_ref, u32::MAX);
        }
    }

    // ── Equation encoding ──────────────────────────────────────────

    #[test]
    fn equation_encoding() {
        use hwpforge_core::control::Control;
        use hwpforge_foundation::Color;
        let ctrl = Control::Equation {
            script: "{a} over {b}".to_string(),
            width: HwpUnit::new(10000).unwrap(),
            height: HwpUnit::new(5000).unwrap(),
            base_line: 80,
            text_color: Color::BLACK,
            font: "HCR Batang".to_string(),
            inst_id: None,
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains("<hp:equation"), "equation element required");
        assert!(xml.contains("{a} over {b}"), "equation script required");
        assert!(xml.contains(r#"width="10000""#));
        assert!(xml.contains(r#"height="5000""#));
        assert!(xml.contains(r#"baseLine="80""#));
        assert!(xml.contains(r#"textWrap="TOP_AND_BOTTOM""#));
        assert!(xml.contains(r#"flowWithText="1""#));
        assert!(xml.contains(r#"outMargin"#));
        assert!(xml.contains("수식입니다."), "equation shapeComment required");
    }

    // ── Multi-column encoding roundtrip ──────────────────────────

    #[test]
    fn two_column_equal_roundtrip() {
        use hwpforge_core::column::{ColumnDef, ColumnLayoutMode, ColumnSettings, ColumnType};
        let mut section = simple_section("two columns");
        section.column_settings = Some(ColumnSettings {
            column_type: ColumnType::Newspaper,
            layout_mode: ColumnLayoutMode::Left,
            columns: vec![
                ColumnDef { width: HwpUnit::ZERO, gap: HwpUnit::new(1134).unwrap() },
                ColumnDef { width: HwpUnit::ZERO, gap: HwpUnit::ZERO },
            ],
            col_line: None,
        });
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"colCount="2""#));
        assert!(xml.contains(r#"sameSz="1""#));
        assert!(xml.contains(r#"sameGap="1134""#));

        let result =
            crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
                .unwrap();
        let cs = result.column_settings.expect("should have column_settings");
        assert_eq!(cs.columns.len(), 2);
    }

    #[test]
    fn three_column_variable_encodes() {
        use hwpforge_core::column::{ColumnDef, ColumnLayoutMode, ColumnSettings, ColumnType};
        let mut section = simple_section("three columns");
        section.column_settings = Some(ColumnSettings {
            column_type: ColumnType::Newspaper,
            layout_mode: ColumnLayoutMode::Right,
            columns: vec![
                ColumnDef { width: HwpUnit::new(10000).unwrap(), gap: HwpUnit::new(500).unwrap() },
                ColumnDef { width: HwpUnit::new(15000).unwrap(), gap: HwpUnit::new(500).unwrap() },
                ColumnDef { width: HwpUnit::new(10000).unwrap(), gap: HwpUnit::ZERO },
            ],
            col_line: None,
        });
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains(r#"colCount="3""#));
        assert!(xml.contains(r#"sameSz="0""#), "variable width must use sameSz=0");
        // Explicit hp:col children required
        assert!(xml.contains(r#"<hp:col"#));
    }

    #[test]
    fn two_column_with_separator_byte_matches_hancom_native_and_roundtrips() {
        use hwpforge_core::column::{ColumnLine, ColumnSettings};
        use hwpforge_foundation::{BorderLineType, Color, HwpUnit};

        // Reproduces the Hancom-native wire captured in
        // Observed column separators saved by Hancom:
        //   <hp:colPr ... sameGap="2268">
        //     <hp:colLine type="DOUBLE_SLIM" width="0.7 mm" color="#CA56A7"/>
        //   </hp:colPr>
        let mut section = simple_section("with separator");
        section.column_settings = Some(
            ColumnSettings::equal_columns(2, HwpUnit::new(2268).unwrap()).unwrap().with_separator(
                ColumnLine {
                    line_type: BorderLineType::DoubleSlim,
                    width: HwpUnit::from_mm(0.7).unwrap(),
                    color: Color::from_rgb(0xCA, 0x56, 0xA7),
                },
            ),
        );
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;

        // Byte-exact match against the Hancom-native colPr+colLine wire.
        assert!(
            xml.contains(
                r##"<hp:colPr id="" type="NEWSPAPER" layout="LEFT" colCount="2" sameSz="1" sameGap="2268"><hp:colLine type="DOUBLE_SLIM" width="0.7 mm" color="#CA56A7"/></hp:colPr>"##
            ),
            "must byte-match Hancom native colPr+colLine: {xml}"
        );

        // Round-trips back to a ColumnLine.
        let cs = crate::decoder::section::parse_section(&xml, 0, &std::collections::HashMap::new())
            .unwrap()
            .column_settings
            .expect("column settings");
        let cl = cs.col_line.expect("separator must survive round-trip");
        assert_eq!(cl.line_type, BorderLineType::DoubleSlim);
        assert_eq!(cl.color, Color::from_rgb(0xCA, 0x56, 0xA7));
        // 0.7 mm round-trips through HwpUnit within format precision.
        assert!((cl.width.to_mm() - 0.7).abs() < 0.01, "width drift: {}", cl.width.to_mm());
    }

    // ── build_autonum_run_xml ─────────────────────────────────────

    #[test]
    fn build_autonum_run_xml_current_page() {
        let xml = build_autonum_run_xml(3, hwpforge_core::control::InlinePageKind::CurrentPage)
            .expect("CurrentPage must encode");
        assert!(xml.contains(r#"charPrIDRef="3""#));
        assert!(xml.contains(r#"<hp:autoNum num="1" numType="PAGE">"#));
        assert!(xml.contains("<hp:autoNumFormat"));
        assert!(xml.contains(r#"type="DIGIT""#));
        assert!(xml.ends_with("</hp:run>"));
    }

    #[test]
    fn build_autonum_run_xml_total_pages() {
        // TotalPages must NOT collapse to PAGE.
        let xml = build_autonum_run_xml(3, hwpforge_core::control::InlinePageKind::TotalPages)
            .expect("TotalPages must encode");
        assert!(
            xml.contains(r#"numType="TOTAL_PAGE""#),
            "TotalPages must emit numType=TOTAL_PAGE, not PAGE"
        );
    }

    #[test]
    fn build_autonum_run_xml_unknown_skipped() {
        // Unknown flag values must not fabricate a numType.
        assert!(
            build_autonum_run_xml(3, hwpforge_core::control::InlinePageKind::Unknown).is_none(),
            "Unknown InlinePageKind must return None (caller skips)"
        );
    }

    // ── Hyperlink unsafe URL rejection ───────────────────────────

    #[test]
    fn unsafe_url_rejected() {
        use hwpforge_core::control::Control;
        let ctrl =
            Control::Hyperlink { text: "evil".to_string(), url: "javascript:alert(1)".to_string() };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let result = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default());
        assert!(result.is_err(), "javascript: URL must be rejected");
        match result.unwrap_err() {
            crate::error::HwpxError::InvalidStructure { detail } => {
                assert!(detail.contains("Unsafe URL"), "error must mention Unsafe URL");
            }
            other => panic!("expected InvalidStructure, got {other:?}"),
        }
    }

    #[test]
    fn mailto_url_is_safe() {
        use hwpforge_core::control::Control;
        let ctrl = Control::Hyperlink {
            text: "email".to_string(),
            url: "mailto:test@example.com".to_string(),
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let result = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default());
        assert!(result.is_ok(), "mailto: URL must be accepted");
    }

    #[test]
    fn schemeless_url_is_normalized_to_http() {
        use hwpforge_core::control::Control;
        // Real-world corpus case: 한글 stores schemeless government domains.
        // The encoder must not abort the whole document; it promotes the URL
        // to an http:// link instead.
        let ctrl = Control::Hyperlink {
            text: "산업부".to_string(),
            url: "www.motie.go.kr".to_string(),
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let result = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default())
            .expect("schemeless URL must be accepted");
        assert!(
            result.xml.contains("http://www.motie.go.kr"),
            "schemeless URL must be promoted to http://, got: {}",
            result.xml
        );
    }

    // ── Chart encoding ────────────────────────────────────────────

    #[test]
    fn chart_encoding_produces_chart_entry() {
        use hwpforge_core::chart::{ChartData, ChartGrouping, ChartType, LegendPosition};
        use hwpforge_core::control::Control;
        let ctrl = Control::Chart {
            chart_type: ChartType::Bar,
            data: ChartData::category(&["A", "B"], &[("Series1", [1.0, 2.0].as_slice())]),
            width: HwpUnit::new(10000).unwrap(),
            height: HwpUnit::new(8000).unwrap(),
            title: None,
            legend: LegendPosition::default(),
            grouping: ChartGrouping::Clustered,
            bar_shape: None,
            explosion: None,
            of_pie_type: None,
            radar_style: None,
            wireframe: None,
            bubble_3d: None,
            scatter_style: None,
            show_markers: None,
            stock_variant: None,
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        let result = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap();
        assert_eq!(result.charts.len(), 1, "one chart entry expected");
        let (path, xml) = &result.charts[0];
        assert!(path.starts_with("Chart/chart"), "chart path format");
        assert!(path.ends_with(".xml"), "chart path extension");
        assert!(!xml.is_empty(), "chart XML must not be empty");
    }

    #[test]
    fn chart_offset_applied_to_chart_path() {
        use hwpforge_core::chart::{ChartData, ChartGrouping, ChartType, LegendPosition};
        use hwpforge_core::control::Control;
        let ctrl = Control::Chart {
            chart_type: ChartType::Line,
            data: ChartData::category(&["X"], &[("S", [1.0].as_slice())]),
            width: HwpUnit::new(5000).unwrap(),
            height: HwpUnit::new(4000).unwrap(),
            title: None,
            legend: LegendPosition::default(),
            grouping: ChartGrouping::Clustered,
            bar_shape: None,
            explosion: None,
            of_pie_type: None,
            radar_style: None,
            wireframe: None,
            bubble_3d: None,
            scatter_style: None,
            show_markers: None,
            stock_variant: None,
        };
        let section = Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(ctrl, CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        );
        // chart_offset=5 → chart1 index becomes 5+1=6 → chart6.xml
        let result = encode_section(&section, 0, 5, 0, 0, EncodeOptions::default()).unwrap();
        assert_eq!(result.charts.len(), 1);
        assert_eq!(result.charts[0].0, "Chart/chart6.xml");
    }

    // ── build_bookmark_span_start/end run xml helpers ─────────────

    #[test]
    fn bookmark_span_start_run_xml_structure() {
        let xml = build_bookmark_span_start_run_xml("mymark", 2, 7);
        assert!(xml.contains(r#"charPrIDRef="2""#));
        assert!(xml.contains(r#"type="BOOKMARK""#));
        assert!(xml.contains(r#"name="mymark""#));
        assert!(xml.contains(r#"fieldid="1728000007""#), "non-zero fieldid for field_id=7");
        assert!(xml.ends_with("</hp:run>"));
    }

    #[test]
    fn bookmark_span_end_run_xml_structure() {
        let xml = build_bookmark_span_end_run_xml(1, 3);
        assert!(xml.contains(r#"charPrIDRef="1""#));
        assert!(xml.contains("<hp:fieldEnd"));
        // beginIDRef references the unique id (1_200_000_000 + field_id)
        assert!(xml.contains(r#"beginIDRef="1200000003""#));
        assert!(xml.contains(r#"fieldid="1728000003""#), "non-zero fieldid for field_id=3");
        assert!(xml.ends_with("</hp:run>"));
    }

    /// Hancom reads `<hp:fieldBegin id="...">` as a signed 32-bit integer.
    /// Every field builder's `id` (and the paired `beginIDRef`) must stay below
    /// `i32::MAX + 1` (2_147_483_648); a larger value wraps negative and the
    /// field is no longer recognized as a valid instance.
    #[test]
    fn all_field_builders_emit_signed_i32_safe_begin_id() {
        use hwpforge_foundation::{FieldType, RefContentType, RefType};

        const I32_LIMIT: u64 = 2_147_483_648; // i32::MAX + 1

        // Parse every `id="..."` / `beginIDRef="..."` integer in `xml` and
        // assert each fits in a positive signed 32-bit range.
        fn assert_ids_under_limit(xml: &str, builder: &str) {
            for attr in ["id=\"", "beginIDRef=\""] {
                let mut rest = xml;
                while let Some(start) = rest.find(attr) {
                    let after = &rest[start + attr.len()..];
                    let end = after.find('"').expect("unterminated id attribute");
                    let value: u64 = after[..end].parse().unwrap_or_else(|_| {
                        panic!("{builder}: non-numeric id `{}`", &after[..end])
                    });
                    assert!(value < I32_LIMIT, "{builder}: {attr}{value} exceeds signed i32 range");
                    rest = &after[end..];
                }
            }
        }

        // Exercise a large field_id so base + counter is checked, not just base.
        let big = 1_000_000_usize;

        assert_ids_under_limit(
            &build_field_run_xml(&FieldType::ClickHere, "", "", "", "", 0, big),
            "field_run/CLICK_HERE",
        );
        assert_ids_under_limit(
            &build_field_run_xml(&FieldType::ModifiedTime, "", "", "", "", 0, big),
            "field_run/SUMMERY",
        );
        assert_ids_under_limit(
            &build_hyperlink_run_xml("text", "https://example.com", 0, big),
            "hyperlink",
        );
        assert_ids_under_limit(
            &build_bookmark_span_start_run_xml("mark", 0, big),
            "bookmark_span_start",
        );
        assert_ids_under_limit(&build_bookmark_span_end_run_xml(0, big), "bookmark_span_end");
        assert_ids_under_limit(
            &build_crossref_run_xml(
                &hwpforge_core::control::RefTarget::Name("bookmark1".to_string()),
                "see bookmark1",
                &RefType::default(),
                &RefContentType::default(),
                true,
                0,
                big,
            ),
            "crossref",
        );
        assert_ids_under_limit(
            &build_memo_run_xml(
                "",
                "<hp:t>x</hp:t>",
                &hwpforge_core::MemoMetadata::default(),
                0,
                big,
                None,
            ),
            "memo",
        );
    }

    // ── Heading level (titleMark) encoding ───────────────────────

    #[test]
    fn heading_level_injects_title_mark() {
        let mut para = text_paragraph("Heading", 0, 0);
        para.heading_level = Some(1);
        let section = Section::with_paragraphs(vec![para], PageSettings::a4());
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(xml.contains("<hp:titleMark"), "titleMark required for headings");
        assert!(xml.contains(r#"ignore="false""#));
    }

    #[test]
    fn no_heading_level_no_title_mark() {
        let section = simple_section("Normal paragraph");
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        assert!(!xml.contains("<hp:titleMark"), "non-heading must NOT have titleMark");
    }

    /// Reference implementation: the original sequential `replacen` loop.
    fn replacen_reference(mut xml: String, replacements: &[(String, String)]) -> String {
        for (marker, real) in replacements {
            xml = xml.replacen(marker, real, 1);
        }
        xml
    }

    /// Reference for nested markers: repeat the `replacen` loop until stable.
    fn replacen_reference_fixpoint(mut xml: String, replacements: &[(String, String)]) -> String {
        loop {
            let next = replacen_reference(xml.clone(), replacements);
            if next == xml {
                return xml;
            }
            xml = next;
        }
    }

    #[test]
    fn apply_run_xml_replacements_matches_replacen() {
        // Markers are unique nonce tokens; payloads never contain markers.
        let xml = "<p>A</p>__clk_0_1__mid__clk_1_2__tail__clk_2_3__end".to_string();
        let repls = vec![
            ("__clk_0_1__".to_string(), "<hp:fieldBegin/>X<hp:fieldEnd/>".to_string()),
            ("__clk_1_2__".to_string(), "<hp:ctrl>Y</hp:ctrl>".to_string()),
            ("__clk_2_3__".to_string(), "Z".to_string()),
        ];
        let single = apply_run_xml_replacements(xml.clone(), &repls).unwrap();
        let reference = replacen_reference(xml, &repls);
        assert_eq!(single, reference);
    }

    // 이것을 실패시키는 것: 표식마다 XML 을 처음부터 찾기(횟수), 표식이 키 안에서
    // 시작하는 위치를 무시하기, 이미 쓴 표식을 다시 쓰기(치환 결과).
    #[test]
    fn splice_walks_the_xml_once_for_all_markers() {
        for count in [8, 64] {
            let markers: Vec<_> = (0..count).map(|i| next_marker("HWPHL", i)).collect();
            let keys: Vec<_> = markers.iter().map(|m| format!("<hp:t>{m}</hp:t>")).collect();
            let xml = keys.concat();
            // The replacement list need not follow the order of the XML.
            let repls: Vec<_> =
                keys.iter().enumerate().rev().map(|(i, k)| (k.clone(), format!("[{i}]"))).collect();
            crate::work::WORK.set(0);
            let mut done = vec![false; count];
            let (out, spliced) = splice_pending_markers(xml.clone(), &repls, &mut done);
            assert_eq!(out, (0..count).map(|i| format!("[{i}]")).collect::<String>());
            assert_eq!(spliced, count);
            // One salt read per key and one per marker in the XML.
            assert_eq!(crate::work::WORK.get(), 2 * count);
            assert_eq!(out, replacen_reference(xml, &repls));
        }
        let marker = next_marker("HWPHL", 0);
        let repls = [(marker.clone(), "X".to_string())];
        let (out, spliced) =
            splice_pending_markers(format!("{marker}{marker}"), &repls, &mut [false]);
        assert_eq!((out, spliced), (format!("X{marker}"), 1));
    }

    #[test]
    fn apply_run_xml_replacements_order_independent() {
        // Out-of-order replacement list must still produce position-ordered output.
        let xml = "head__m_2_0____m_0_1____m_1_2__".to_string();
        let repls = vec![
            ("__m_0_1__".to_string(), "B".to_string()),
            ("__m_2_0__".to_string(), "A".to_string()),
            ("__m_1_2__".to_string(), "C".to_string()),
        ];
        let single = apply_run_xml_replacements(xml.clone(), &repls).unwrap();
        let reference = replacen_reference(xml, &repls);
        assert_eq!(single, reference);
        assert_eq!(single, "headABC");
    }

    #[test]
    fn apply_run_xml_replacements_empty_and_missing() {
        // Empty list: identity.
        let xml = "<p>no markers</p>".to_string();
        assert_eq!(apply_run_xml_replacements(xml.clone(), &[]).unwrap(), xml);
        // Missing marker: silent no-op (matches replacen).
        let repls = vec![("__absent_9_9__".to_string(), "X".to_string())];
        let single = apply_run_xml_replacements(xml.clone(), &repls).unwrap();
        assert_eq!(single, replacen_reference(xml, &repls));
    }

    /// 사용자 텍스트가 인코더가 곧 발급할 마커와 글자까지 같아도 치환이 그
    /// 텍스트로 새지 않아야 한다 (#195). 예측은 `MARKER_NONCE` 의 현재 값에
    /// 기대므로 테스트당 프로세스 하나인 nextest 에서 결정적이다.
    // 이것을 실패시키는 것: `next_marker` 에서 프로세스 salt 를 빼고
    // `__{prefix}_{nonce}_{field_id}__` 로 되돌리기.
    #[test]
    fn user_text_equal_to_a_predictable_marker_is_not_replaced() {
        let nonce = MARKER_NONCE.load(std::sync::atomic::Ordering::Relaxed);
        let forged = format!("__HWPTXT_{nonce}_0__");
        let para = Paragraph::with_runs(
            vec![
                Run::text(forged.clone(), CharShapeIndex::new(0)),
                Run::text("A\tB", CharShapeIndex::new(0)),
            ],
            ParaShapeIndex::new(0),
        );
        let section = Section::with_paragraphs(vec![para], PageSettings::a4());
        let xml = encode_section(&section, 0, 0, 0, 0, EncodeOptions::default()).unwrap().xml;
        // 충돌하면 사용자 run 자리에 탭 조각이 들어가고, 뒤 run 에는 마커가
        // (사용자 텍스트와 같은 글자로) 남는다 — 순서로 가른다.
        let user_at = xml.find(&format!("<hp:t>{forged}</hp:t>")).expect("user text must survive");
        let tab_at = xml.find("<hp:t>A<hp:tab").expect("real tab run must be emitted");
        assert!(user_at < tab_at, "user text must stay in the first run: {xml}");
    }
}
