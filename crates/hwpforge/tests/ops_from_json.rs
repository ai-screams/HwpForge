//! `ops::from_json` — building a package from an exported JSON document.
#![cfg(feature = "ops-hwpx")]

#[path = "support/document.rs"]
mod document;
#[path = "support/fixtures.rs"]
mod fixtures;
#[path = "support/json.rs"]
mod json;
#[path = "support/style_references.rs"]
mod style_references;
#[path = "../../hwpforge-smithy-hwpx/tests/support/xml.rs"]
mod xml_tree;

use fixtures::hwpx_fixture as fixture;
use hwpforge::foundation::diagnostics::OpsCode;
use hwpforge::ops::exchange::{from_json, to_json, FromJsonOptions, ToJsonOptions};
use json::{corrupt_first_address, key_set as keys};

/// Exports `name` and returns the annotated JSON text, which is what a
/// caller of `to_json` would have written to a file.
fn exported_text(name: &str) -> String {
    let out = to_json(&fixture(name), &ToJsonOptions::default()).expect("to_json");
    serde_json::to_string(&out.document).expect("serialise")
}

#[test]
fn an_export_round_trips_back_into_a_decodable_package() {
    let json = exported_text("SimpleTable.hwpx");

    let out = from_json(&json, &FromJsonOptions::default()).expect("from_json");

    assert!(!out.bytes.is_empty());
    assert_eq!(out.sections, 1, "the fixture has one section");
    let reread = to_json(&out.bytes, &ToJsonOptions::default()).expect("re-export");
    assert_eq!(
        reread.exported.document.sections().len(),
        1,
        "the generated package decodes to the same section count"
    );
}

/// The annotated export carries `addr` fields. They must survive the trip in
/// as recognised, verified input rather than as an unknown field that breaks
/// deserialisation.
#[test]
fn the_grid_addresses_in_an_export_are_accepted_and_verified() {
    let json = exported_text("SimpleTable.hwpx");
    assert!(json.contains("\"addr\""), "the fixture's export must carry addresses");

    from_json(&json, &FromJsonOptions::default()).expect("annotated input is valid input");
}

/// A stale address means the caller edited against an older export. The
/// document is refused rather than written with the caller's assumption.
#[test]
fn a_mismatched_grid_address_is_refused() {
    let mut value: serde_json::Value =
        serde_json::from_str(&exported_text("SimpleTable.hwpx")).expect("parse");
    let mut patched = 0usize;
    corrupt_first_address(&mut value, &mut patched);
    assert_eq!(patched, 1, "the fixture must have an address to corrupt");

    let err = from_json(&value.to_string(), &FromJsonOptions::default()).expect_err("must reject");

    assert_eq!(err.code(), OpsCode::GridAddrInvalid, "{err}");
    assert_eq!(err.code().as_str(), "GRID_ADDR_INVALID");
}

/// When the JSON carries no `styles` block, the fallback must be the full
/// `"default"` preset registry, not just a font list — a paragraph can
/// reference a char/para shape index, and a fonts-only store has none to
/// resolve it against.
///
/// Before this change, the fallback was
/// `HwpxStyleStore::with_default_fonts`, which builds seven font entries and
/// **zero** char shapes and **zero** para shapes (measured directly: see the
/// module doc rationale in `ops::exchange`). A rebuilt document's
/// `charPrIDRef`/`paraPrIDRef` attributes would then point at style headers
/// that do not exist in the output package — a dangling reference the
/// encoder never checks because it writes the index literally, not by
/// looking the shape up in the store. This test decodes the rebuilt package
/// and pins its style store to the shape counts the `"default"` preset
/// itself reports, which a fonts-only store could never produce.
#[test]
fn a_document_exported_without_styles_falls_back_to_the_full_default_preset() {
    let out = to_json(&fixture("SimpleTable.hwpx"), &ToJsonOptions::default().with_styles(false))
        .expect("to_json");

    assert!(from_json(&out.document.to_string(), &FromJsonOptions::default()).is_err());
    let mut value = out.document;

    style_references::transform(&mut value, &|map| {
        if let Some(r) = map.get_mut("style_ref") {
            *r = serde_json::Value::Null;
        }
    });
    let built = from_json(&value.to_string(), &FromJsonOptions::default())
        .expect("unassigned paragraphs can use the default preset");
    assert!(!built.bytes.is_empty());

    let decoded =
        hwpforge::hwpx::HwpxDecoder::decode(&built.bytes).expect("decode rebuilt package");
    let preset = hwpforge::hwpx::style_store_for_preset("default").expect("default preset");
    assert_eq!(
        decoded.style_store.char_shape_count(),
        preset.char_shape_count(),
        "the rebuilt package's char shapes must match the default preset, not a fonts-only store"
    );
    assert_eq!(
        decoded.style_store.para_shape_count(),
        preset.para_shape_count(),
        "the rebuilt package's para shapes must match the default preset, not a fonts-only store"
    );
    assert!(decoded.style_store.char_shape_count() > 0, "a fonts-only fallback would report 0");
    assert!(decoded.style_store.para_shape_count() > 0, "a fonts-only fallback would report 0");
}

/// JSON carries image references, never image bytes, so a picture document
/// needs its original package to keep the pictures.
#[test]
// 이것을 실패시키는 것: 생성 입력 경로를 없는 파일로 바꾸기.
fn a_base_package_supplies_the_images_the_json_only_references() {
    let bytes = fixture("green_swatch.hwpx");
    let json = exported_text("green_swatch.hwpx");

    let without = from_json(&json, &FromJsonOptions::default()).expect("no base");
    let with = from_json(&json, &FromJsonOptions::default().with_base(bytes)).expect("with base");

    assert!(
        with.bytes.len() > without.bytes.len(),
        "the inherited image store makes the package larger: {} vs {}",
        with.bytes.len(),
        without.bytes.len()
    );
}

/// Without the base package the picture's reference names nothing in the
/// output, and `from_json` says so (a warning, the bytes still come back);
/// with it, nothing is reported.
///
/// 이것을 실패시키는 것: 인코더의 참조 검사 호출을 빼는 것, 또는
/// `from_json` 이 인코드 경고를 버리는 것.
#[test]
// 이것을 실패시키는 것: 생성 입력 경로를 없는 파일로 바꾸기.
fn a_picture_without_its_base_package_is_reported_unresolved() {
    let bytes = fixture("green_swatch.hwpx");
    let json = exported_text("green_swatch.hwpx");

    let without = from_json(&json, &FromJsonOptions::default()).expect("no base").meta().warnings;
    let with = from_json(&json, &FromJsonOptions::default().with_base(bytes))
        .expect("with base")
        .meta()
        .warnings;

    let unresolved: Vec<&str> = without
        .iter()
        .filter(|w| w.code == "IMAGE_REFERENCE_UNRESOLVED")
        .map(|w| w.message.as_str())
        .collect();
    assert_eq!(unresolved.len(), 1, "{without:?}");
    assert!(unresolved[0].contains("Contents/section0.xml"), "{unresolved:?}");
    assert!(!with.iter().any(|w| w.code == "IMAGE_REFERENCE_UNRESOLVED"), "{with:?}");
}

#[test]
fn an_undecodable_base_is_a_decode_failure() {
    let json = exported_text("SimpleTable.hwpx");

    let err = from_json(&json, &FromJsonOptions::default().with_base(b"not a zip".to_vec()))
        .expect_err("must reject");

    assert_eq!(err.code(), OpsCode::DecodeFailed, "{err}");
}

#[test]
fn text_that_is_not_json_is_a_parse_failure() {
    let err = from_json("{ not json", &FromJsonOptions::default()).expect_err("must reject");

    assert_eq!(err.code(), OpsCode::JsonParseFailed, "{err}");
    assert_eq!(err.code().as_str(), "JSON_PARSE_FAILED");
}

#[test]
fn json_that_is_not_an_exported_document_is_a_parse_failure() {
    let err =
        from_json(r#"{"unexpected": true}"#, &FromJsonOptions::default()).expect_err("must reject");

    assert_eq!(err.code(), OpsCode::JsonParseFailed, "{err}");
}

#[test]
fn meta_carries_paragraphs_beside_the_warnings() {
    let out =
        from_json(&exported_text("SimpleTable.hwpx"), &FromJsonOptions::default()).expect("ok");

    let value = serde_json::to_value(out.meta()).expect("serialise meta");

    assert_eq!(
        keys(&value),
        ["paragraphs", "warnings"].map(String::from).into_iter().collect(),
        "{value}"
    );
    assert!(value["warnings"].is_array());
    assert_eq!(value["paragraphs"], out.paragraphs);
}

/// The count is the whole generated document's paragraphs across every
/// section, taken before the encode consumes the typed tree — not a count of
/// what changed or what the JSON's top-level array happened to list.
#[test]
fn paragraphs_counts_every_paragraph_in_every_section() {
    let json = exported_text("SimpleTable.hwpx");
    let expected: usize = serde_json::from_str::<serde_json::Value>(&json)
        .expect("parse")
        .pointer("/document/sections")
        .and_then(serde_json::Value::as_array)
        .expect("sections array")
        .iter()
        .map(|section| {
            section
                .pointer("/paragraphs")
                .and_then(serde_json::Value::as_array)
                .expect("paragraphs")
                .len()
        })
        .sum();
    assert!(expected > 0, "the fixture must have at least one paragraph");

    let out = from_json(&json, &FromJsonOptions::default()).expect("from_json");

    assert_eq!(out.paragraphs, expected);
}

/// Generation is **not** fail-closed. The same encode warning that makes a
/// regenerating edit refuse its bytes (`restyle`, `stamp`, `set_cell` all end
/// in `ENCODE_SEMANTIC_LOSS`) comes back here beside the bytes, because a
/// generated document has no original meaning to lose.
///
/// A hyperlink heading cannot receive its title mark without breaking the
/// full-run replacement key; generation returns that semantic warning with bytes.
#[test]
fn a_semantic_loss_warning_comes_back_with_the_bytes_instead_of_replacing_them() {
    // 이것을 실패시키는 것: TitleMarkSkipped 의미 손상 경고 전달 제거.
    let mut payload: serde_json::Value =
        serde_json::from_str(&document_with_a_heading_footnote()).unwrap();
    payload["document"]["sections"][0]["paragraphs"][0]["runs"][1]["content"]["Control"]
        ["Footnote"]["paragraphs"][0]["runs"][0]["content"] = serde_json::json!({"Control": {"Hyperlink": {"text": "링크", "url": "https://example.invalid/"}}});
    let out = from_json(&serde_json::to_string(&payload).unwrap(), &FromJsonOptions::default())
        .expect("generation must not fail closed");

    let codes: Vec<String> = out.meta().warnings.into_iter().map(|w| w.code).collect();
    assert!(codes.iter().any(|c| c == "TITLE_MARK_SKIPPED"), "expected a semantic loss: {codes:?}");
    assert!(!out.bytes.is_empty(), "the bytes are produced anyway");
    assert_eq!(out.sections, 1);
}

/// `to_json` promotes each paragraph's wire `linesegarray` into
/// `Paragraph::layout_cache`, but `from_json` always encodes with
/// `EncodeOptions::default`, whose `emit_layout_cache` stays off — a cache an
/// edited document no longer matches would be worse than none. Without a
/// warning that drop is silent: the round trip decodes fine, but `hwpforge`'s
/// own PDF path needs the cache and would fail later with no link back here.
///
/// `SimpleTable.hwpx` is confirmed (by the guard assertion below) to carry a
/// non-empty cache on at least one paragraph, so this is not a vacuous test.
#[test]
fn from_json_warns_when_the_input_carries_a_layout_cache_it_does_not_re_emit() {
    let out = to_json(&fixture("SimpleTable.hwpx"), &ToJsonOptions::default()).expect("to_json");
    assert_eq!(out.exported.document.sections().len(), 1, "fixture has one section");
    let mut cached_paragraphs = 0usize;
    out.exported.document.sections()[0].for_each_paragraph(|p| {
        if p.layout_cache.as_ref().is_some_and(|c| !c.is_empty()) {
            cached_paragraphs += 1;
        }
    });
    assert!(cached_paragraphs > 0, "guard: the fixture must carry a promoted layout cache");

    let json = serde_json::to_string(&out.document).expect("serialise");
    let from = from_json(&json, &FromJsonOptions::default()).expect("from_json");

    let codes: Vec<String> = from.meta().warnings.iter().map(|w| w.code.clone()).collect();
    assert_eq!(
        codes.iter().filter(|c| *c == "LAYOUT_CACHE_DROPPED").count(),
        1,
        "one warning per cached section, not per paragraph: {codes:?}"
    );
    let warning = from
        .meta()
        .warnings
        .into_iter()
        .find(|w| w.code == "LAYOUT_CACHE_DROPPED")
        .expect("warning present");
    // The path names the actual cached paragraph, not just the section —
    // `SimpleTable.hwpx`'s cache sits on the section's first body paragraph.
    assert!(warning.message.contains("section[0].para[0]"), "{}", warning.message);
    assert!(warning.message.contains("not re-emitted"), "{}", warning.message);

    // The drop is real, not just unreported: the rebuilt package carries no
    // promoted cache once re-decoded.
    let redecoded = hwpforge::hwpx::HwpxDecoder::decode(&from.bytes).expect("decode rebuilt");
    let mut redecoded_cached = 0usize;
    redecoded.document.sections()[0].for_each_paragraph(|p| {
        if p.layout_cache.as_ref().is_some_and(|c| !c.is_empty()) {
            redecoded_cached += 1;
        }
    });
    assert_eq!(redecoded_cached, 0, "emit_layout_cache stays off — the cache must not survive");
}

/// A document with no layout cache to drop must not carry the warning.
#[test]
fn from_json_reports_no_layout_cache_warning_when_there_is_none_to_drop() {
    use hwpforge::core::{Document, PageSettings, Paragraph, Run, Section};
    use hwpforge::foundation::{CharShapeIndex, ParaShapeIndex};
    use hwpforge::hwpx::ExportedDocument;

    let body = Paragraph::with_runs(
        vec![Run::text("본문", CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    assert!(body.layout_cache.is_none(), "hand-built paragraphs carry no cache by construction");

    let mut document = Document::new();
    document.add_section(Section::with_paragraphs(vec![body], PageSettings::a4()));
    let styles = hwpforge::hwpx::style_store_for_preset("default").expect("preset");
    let exported = ExportedDocument {
        format_version: hwpforge_smithy_hwpx::exchange::FORMAT_VERSION,
        document,
        styles: Some(styles),
    };
    let json = serde_json::to_string(&exported).expect("serialise");

    let out = from_json(&json, &FromJsonOptions::default()).expect("from_json");

    let codes: Vec<String> = out.meta().warnings.into_iter().map(|w| w.code).collect();
    assert!(!codes.contains(&"LAYOUT_CACHE_DROPPED".to_string()), "{codes:?}");
}

/// The section's only cached paragraph lives inside an image's caption —
/// `Section::for_each_paragraph` deliberately does not visit those (a
/// documented gap on `Document::for_each_paragraph_mut`), so this exercises
/// `from_json`'s own local traversal rather than that Core walker. The
/// encoder drops that cache too, so the warning must still fire exactly
/// once, with a path that reaches into the caption rather than stopping at
/// the section.
#[test]
fn from_json_warns_when_only_an_image_caption_paragraph_carries_a_layout_cache() {
    use hwpforge::core::layout::{LayoutCache, LineSeg};
    use hwpforge::core::{
        Caption, CaptionSide, Document, Image, ImageFormat, PageSettings, Paragraph, Run, Section,
    };
    use hwpforge::foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};
    use hwpforge::hwpx::ExportedDocument;

    let line = {
        let mut lineseg = LineSeg::default();
        lineseg.textpos = 0;
        lineseg.vertpos = 0;
        lineseg.vertsize = 1000;
        lineseg.textheight = 1000;
        lineseg.baseline = 850;
        lineseg.spacing = 600;
        lineseg.horzpos = 0;
        lineseg.horzsize = 48188;
        lineseg.flags = 0;
        lineseg
    };
    let mut caption_para = Paragraph::with_runs(
        vec![Run::text("caption", CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    caption_para.layout_cache = Some(LayoutCache::new(vec![line]));

    let mut image = Image::new(
        "BinData/image1.png",
        HwpUnit::from_pt(10.0).unwrap(),
        HwpUnit::from_pt(10.0).unwrap(),
        ImageFormat::Png,
    );
    image.caption = Some(Caption::new(vec![caption_para], CaptionSide::Bottom));

    let host = Paragraph::with_runs(
        vec![Run::text("본문", CharShapeIndex::new(0)), Run::image(image, CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    assert!(host.layout_cache.is_none(), "the cache sits only on the caption paragraph");

    let mut document = Document::new();
    document.add_section(Section::with_paragraphs(vec![host], PageSettings::a4()));
    let styles = hwpforge::hwpx::style_store_for_preset("default").expect("preset");
    let exported = ExportedDocument {
        format_version: hwpforge_smithy_hwpx::exchange::FORMAT_VERSION,
        document,
        styles: Some(styles),
    };
    let json = serde_json::to_string(&exported).expect("serialise");

    let out = from_json(&json, &FromJsonOptions::default()).expect("from_json");

    let codes: Vec<String> = out.meta().warnings.iter().map(|w| w.code.clone()).collect();
    assert_eq!(
        codes.iter().filter(|c| *c == "LAYOUT_CACHE_DROPPED").count(),
        1,
        "exactly one warning even though the cache is nested in an image caption: {codes:?}"
    );
    let warning = out
        .meta()
        .warnings
        .into_iter()
        .find(|w| w.code == "LAYOUT_CACHE_DROPPED")
        .expect("warning present");
    assert!(
        warning.message.contains("section[0].para[0].caption.npara[0]"),
        "path must reach into the image caption, not stop at the section: {}",
        warning.message
    );
}

/// A memo's `anchor_runs` can carry a non-text run — a table, in this
/// case — that validation permits there. The encoder flattens the anchor
/// into a single inline `<hp:t>`, keeping only `RunContent::plain_text`
/// (`build_memo_anchor_xml`), so the table and every paragraph inside it,
/// cache included, is dropped whole rather than walked. The drop is real
/// even though the encoder never reaches that far, so the warning must
/// still fire — with a path that stops at the memo, the nearest container
/// the encoder's own recursion ever reaches.
#[test]
fn from_json_warns_when_only_a_memo_anchor_table_carries_a_layout_cache() {
    use hwpforge::core::control::Control;
    use hwpforge::core::layout::{LayoutCache, LineSeg};
    use hwpforge::core::{
        Document, PageSettings, Paragraph, Run, Section, Table, TableCell, TableRow,
    };
    use hwpforge::foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};
    use hwpforge::hwpx::ExportedDocument;

    let line = {
        let mut lineseg = LineSeg::default();
        lineseg.textpos = 0;
        lineseg.vertpos = 0;
        lineseg.vertsize = 1000;
        lineseg.textheight = 1000;
        lineseg.baseline = 850;
        lineseg.spacing = 600;
        lineseg.horzpos = 0;
        lineseg.horzsize = 48188;
        lineseg.flags = 0;
        lineseg
    };
    let mut cell_para = Paragraph::with_runs(
        vec![Run::text("anchor cell", CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    cell_para.layout_cache = Some(LayoutCache::new(vec![line]));

    let width = HwpUnit::from_mm(20.0).expect("width");
    let table = Table::new(vec![TableRow::new(vec![TableCell::new(vec![cell_para], width)])]);

    let memo_body = Paragraph::with_runs(
        vec![Run::text("memo body", CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    let anchor_runs = vec![Run::table(table, CharShapeIndex::new(0))];
    let memo = Control::memo_with_anchor(vec![memo_body], anchor_runs);

    let host = Paragraph::with_runs(
        vec![Run::text("본문", CharShapeIndex::new(0)), Run::control(memo, CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    assert!(host.layout_cache.is_none(), "the cache sits only inside the anchor table's cell");

    let mut document = Document::new();
    document.add_section(Section::with_paragraphs(vec![host], PageSettings::a4()));
    let styles = hwpforge::hwpx::style_store_for_preset("default").expect("preset");
    let exported = ExportedDocument {
        format_version: hwpforge_smithy_hwpx::exchange::FORMAT_VERSION,
        document,
        styles: Some(styles),
    };
    let json = serde_json::to_string(&exported).expect("serialise");

    let out = from_json(&json, &FromJsonOptions::default()).expect("from_json");

    let codes: Vec<String> = out.meta().warnings.iter().map(|w| w.code.clone()).collect();
    assert_eq!(
        codes.iter().filter(|c| *c == "LAYOUT_CACHE_DROPPED").count(),
        1,
        "exactly one warning even though the cache sits inside a dropped anchor run: {codes:?}"
    );
    let warning = out
        .meta()
        .warnings
        .into_iter()
        .find(|w| w.code == "LAYOUT_CACHE_DROPPED")
        .expect("warning present");
    assert!(
        warning.message.contains("section[0].para[0].memo"),
        "path should stop at the memo — the encoder never recurses into a dropped anchor run: {}",
        warning.message
    );
}

/// A group whose first child (`Equation`) the encoder never emits as a
/// container child (see `encode_group_child_xml`) sits before a text box
/// that does carry a layout cache. The encoder's own `emitted_idx` counter
/// only advances for a child it actually serializes, so the real encoder
/// would number the text box `group[0]`, not the source list's `group[1]` —
/// `from_json`'s warning must report the same number.
#[test]
fn from_json_group_child_path_uses_the_encoders_emitted_index_not_the_source_index() {
    use hwpforge::core::control::Control;
    use hwpforge::core::layout::{LayoutCache, LineSeg};
    use hwpforge::core::{Document, PageSettings, Paragraph, Run, Section};
    use hwpforge::foundation::{CharShapeIndex, Color, HwpUnit, ParaShapeIndex};
    use hwpforge::hwpx::ExportedDocument;

    let line = {
        let mut lineseg = LineSeg::default();
        lineseg.textpos = 0;
        lineseg.vertpos = 0;
        lineseg.vertsize = 1000;
        lineseg.textheight = 1000;
        lineseg.baseline = 850;
        lineseg.spacing = 600;
        lineseg.horzpos = 0;
        lineseg.horzsize = 48188;
        lineseg.flags = 0;
        lineseg
    };
    let mut boxed_para = Paragraph::with_runs(
        vec![Run::text("boxed", CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    boxed_para.layout_cache = Some(LayoutCache::new(vec![line]));

    let equation = Control::Equation {
        script: "a over b".to_string(),
        width: HwpUnit::new(1000).unwrap(),
        height: HwpUnit::new(1000).unwrap(),
        base_line: 60,
        text_color: Color::from_rgb(0, 0, 0),
        font: "HancomEQN".to_string(),
        inst_id: None,
    };
    let text_box = Control::TextBox {
        frame: hwpforge_core::ObjectFrame::new(),
        text_margin: None,
        paragraphs: vec![boxed_para],
        width: HwpUnit::new(2000).unwrap(),
        height: HwpUnit::new(2000).unwrap(),
        placement: None,
        caption: None,
        style: None,
        text_vertical_align: Default::default(),
    };
    let group = Control::Group {
        frame: hwpforge_core::ObjectFrame::new(),
        // Source order: the dropped Equation comes first, then the cached
        // text box — the whole point of this test is that the encoder's
        // emitted-index counter does not shift with it.
        children: vec![
            hwpforge::core::control::GroupChild::Shape(equation),
            hwpforge::core::control::GroupChild::Shape(text_box),
        ],
        width: HwpUnit::new(3000).unwrap(),
        height: HwpUnit::new(2000).unwrap(),
        placement: None,
        inst_id: None,
    };

    let host = Paragraph::with_runs(
        vec![Run::control(group, CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );

    let mut document = Document::new();
    document.add_section(Section::with_paragraphs(vec![host], PageSettings::a4()));
    let styles = hwpforge::hwpx::style_store_for_preset("default").expect("preset");
    let exported = ExportedDocument {
        format_version: hwpforge_smithy_hwpx::exchange::FORMAT_VERSION,
        document,
        styles: Some(styles),
    };
    let json = serde_json::to_string(&exported).expect("serialise");

    let out = from_json(&json, &FromJsonOptions::default()).expect("from_json");

    let warning = out
        .meta()
        .warnings
        .into_iter()
        .find(|w| w.code == "LAYOUT_CACHE_DROPPED")
        .expect("warning present");
    assert!(
        warning.message.contains("section[0].para[0].group[0]"),
        "the dropped Equation must not consume a GroupChild index — the encoder numbers the \
         text box group[0], not the source list's group[1]: {}",
        warning.message
    );
}

/// A group picture is written as a group child, so the text box after it is
/// `group[1]` in the encoder's numbering and in `from_json`'s warning.
///
/// 이것을 실패시키는 것: `group_child_is_emitted` 의 Picture 갈래를 `false` 로.
#[test]
fn from_json_group_child_path_counts_a_group_picture() {
    use hwpforge::core::control::{Control, GroupChild};
    use hwpforge::core::image::{Image, ImageFormat};
    use hwpforge::core::layout::{LayoutCache, LineSeg};
    use hwpforge::core::{Document, PageSettings, Paragraph, Run, Section};
    use hwpforge::foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};
    use hwpforge::hwpx::ExportedDocument;

    let line = {
        let mut lineseg = LineSeg::default();
        lineseg.textpos = 0;
        lineseg.vertpos = 0;
        lineseg.vertsize = 1000;
        lineseg.textheight = 1000;
        lineseg.baseline = 850;
        lineseg.spacing = 600;
        lineseg.horzpos = 0;
        lineseg.horzsize = 48188;
        lineseg.flags = 0;
        lineseg
    };
    let mut boxed_para = Paragraph::with_runs(
        vec![Run::text("boxed", CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    boxed_para.layout_cache = Some(LayoutCache::new(vec![line]));
    let w = HwpUnit::new(2000).unwrap();
    let group = Control::Group {
        frame: hwpforge_core::ObjectFrame::new(),
        children: vec![
            GroupChild::Picture(Image::new("BinData/image1.png", w, w, ImageFormat::Png)),
            GroupChild::Shape(Control::text_box(vec![boxed_para], w, w)),
        ],
        width: HwpUnit::new(3000).unwrap(),
        height: w,
        placement: None,
        inst_id: None,
    };
    let host = Paragraph::with_runs(
        vec![Run::control(group, CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    let mut document = Document::new();
    document.add_section(Section::with_paragraphs(vec![host], PageSettings::a4()));
    let styles = hwpforge::hwpx::style_store_for_preset("default").expect("preset");
    let exported = ExportedDocument {
        format_version: hwpforge_smithy_hwpx::exchange::FORMAT_VERSION,
        document,
        styles: Some(styles),
    };
    let json = serde_json::to_string(&exported).expect("serialise");

    let out = from_json(&json, &FromJsonOptions::default()).expect("from_json");
    let warning = out
        .meta()
        .warnings
        .into_iter()
        .find(|w| w.code == "LAYOUT_CACHE_DROPPED")
        .expect("warning present");
    assert!(warning.message.contains("section[0].para[0].group[1]"), "{}", warning.message);
}

/// A cached paragraph in a group picture's caption is found, and reported
/// at that caption's place.
///
/// 이것을 실패시키는 것: 묶음 경로 탐색의 Picture 갈래에서 캡션을 보지 않는 것.
#[test]
fn from_json_finds_a_cache_in_a_group_picture_caption() {
    use hwpforge::core::caption::{Caption, CaptionSide};
    use hwpforge::core::control::{Control, GroupChild};
    use hwpforge::core::image::{Image, ImageFormat};
    use hwpforge::core::layout::{LayoutCache, LineSeg};
    use hwpforge::core::{Document, PageSettings, Paragraph, Run, Section};
    use hwpforge::foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};
    use hwpforge::hwpx::ExportedDocument;

    let line = {
        let mut lineseg = LineSeg::default();
        lineseg.textpos = 0;
        lineseg.vertpos = 0;
        lineseg.vertsize = 1000;
        lineseg.textheight = 1000;
        lineseg.baseline = 850;
        lineseg.spacing = 600;
        lineseg.horzpos = 0;
        lineseg.horzsize = 48188;
        lineseg.flags = 0;
        lineseg
    };
    let mut cached = Paragraph::with_runs(
        vec![Run::text("caption", CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    cached.layout_cache = Some(LayoutCache::new(vec![line]));
    let w = HwpUnit::new(2000).unwrap();
    let picture = Image::new("BinData/image1.png", w, w, ImageFormat::Png)
        .with_caption(Caption::new(vec![cached], CaptionSide::Bottom));
    let group = Control::Group {
        frame: hwpforge_core::ObjectFrame::new(),
        children: vec![GroupChild::Picture(picture)],
        width: w,
        height: w,
        placement: None,
        inst_id: None,
    };
    let host = Paragraph::with_runs(
        vec![Run::control(group, CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    );
    let mut document = Document::new();
    document.add_section(Section::with_paragraphs(vec![host], PageSettings::a4()));
    let styles = hwpforge::hwpx::style_store_for_preset("default").expect("preset");
    let exported = ExportedDocument {
        format_version: hwpforge_smithy_hwpx::exchange::FORMAT_VERSION,
        document,
        styles: Some(styles),
    };
    let json = serde_json::to_string(&exported).expect("serialise");

    let out = from_json(&json, &FromJsonOptions::default()).expect("from_json");
    let warning = out
        .meta()
        .warnings
        .into_iter()
        .find(|w| w.code == "LAYOUT_CACHE_DROPPED")
        .expect("warning present");
    assert!(warning.message.contains("group[0].caption"), "{}", warning.message);
}

/// A JSON `Unknown` control has no HWPX form. `from_json` still writes
/// the document (generation is not fail-closed) but says what it left out,
/// under its own code, where it was.
///
/// 이것을 실패시키는 것: ops `encode_warning_code` 의 위임 갈래를
/// `UNCLASSIFIED` 로 되돌리는 것 (`OTHER`), 또는 인코더의 `Control::Unknown`
/// 갈래에서 경고를 지우는 것.
#[test]
fn an_unknown_control_comes_back_as_content_lost_with_the_bytes() {
    use hwpforge::core::control::Control;
    use hwpforge::core::{Document, PageSettings, Paragraph, Run, Section};
    use hwpforge::foundation::{CharShapeIndex, ParaShapeIndex};
    use hwpforge::hwpx::ExportedDocument;

    let shape = CharShapeIndex::new(0);
    let body = Paragraph::with_runs(
        vec![
            Run::text("앞", shape),
            Run::control(Control::Unknown { tag: "zzq".into(), data: None }, shape),
            Run::text("뒤", shape),
        ],
        ParaShapeIndex::new(0),
    );
    let mut document = Document::new();
    document.add_section(Section::with_paragraphs(vec![body], PageSettings::a4()));
    let styles = hwpforge::hwpx::style_store_for_preset("default").expect("preset");
    let json = serde_json::to_string(&ExportedDocument {
        format_version: hwpforge_smithy_hwpx::exchange::FORMAT_VERSION,
        document,
        styles: Some(styles),
    })
    .expect("json");

    let out = from_json(&json, &FromJsonOptions::default()).expect("generation does not fail");

    assert!(!out.bytes.is_empty());
    let lost: Vec<_> =
        out.meta().warnings.into_iter().filter(|w| w.code == "CONTENT_LOST").collect();
    assert_eq!(lost.len(), 1, "{lost:?}");
    assert!(
        lost[0].message.contains("Contents/section0.xml:section[0].para[0]"),
        "{}",
        lost[0].message
    );
    assert!(lost[0].message.contains("zzq"), "{}", lost[0].message);
}

/// An exported document whose only paragraph carries a footnote whose first
/// paragraph is a heading, for checking number and title preservation.
fn document_with_a_heading_footnote() -> String {
    use hwpforge::core::control::Control;
    use hwpforge::core::{Document, PageSettings, Paragraph, Run, Section};
    use hwpforge::foundation::{CharShapeIndex, ParaShapeIndex};
    use hwpforge::hwpx::ExportedDocument;

    let shape = CharShapeIndex::new(0);
    let mut note_body =
        Paragraph::with_runs(vec![Run::text("제목 각주", shape)], ParaShapeIndex::new(0));
    note_body.heading_level = Some(1);

    let body = Paragraph::with_runs(
        vec![Run::text("본문", shape), Run::control(Control::footnote(vec![note_body]), shape)],
        ParaShapeIndex::new(0),
    );

    let mut document = Document::new();
    document.add_section(Section::with_paragraphs(vec![body], PageSettings::a4()));

    let styles = hwpforge::hwpx::style_store_for_preset("default").expect("preset");
    let exported = ExportedDocument {
        format_version: hwpforge_smithy_hwpx::exchange::FORMAT_VERSION,
        document,
        styles: Some(styles),
    };
    serde_json::to_string(&exported).expect("serialise")
}

/// A style name with control whitespace comes back as spaces (CRLF as one),
/// and generation reports no warning it did not report before: the value is
/// the one a standard XML parser read from 0.41 output, so nothing is lost.
// 이것을 실패시키는 것: `encoder/header.rs` 의 정규화 호출을 빼는 것 — 다시 읽은 이름이
// `A\r\nB` 로 돌아온다(0.42 가 쓴 문자 참조를 decode 가 제어 문자로 되살림).
#[test]
fn control_whitespace_in_a_style_name_is_written_as_spaces_without_a_warning() {
    let json = exported_text("SimpleTable.hwpx");
    let baseline = from_json(&json, &FromJsonOptions::default()).expect("baseline");

    let mut value: serde_json::Value = serde_json::from_str(&json).expect("parse");
    let style = &mut value["styles"]["styles"][0];
    style["name"] = "A\r\nB".into();
    style["eng_name"] = "C\tD\nE\rF".into();
    let out = from_json(&value.to_string(), &FromJsonOptions::default()).expect("from_json");

    let codes = |w: &[hwpforge::ops::OpsWarning]| {
        w.iter().map(|w| format!("{:?}", w.info())).collect::<Vec<_>>()
    };
    assert_eq!(codes(&out.warnings), codes(&baseline.warnings), "no new warning");
    let reread = to_json(&out.bytes, &ToJsonOptions::default()).expect("re-export");
    let reread = serde_json::to_value(&reread.document).expect("serialise");
    let style = &reread["styles"]["styles"][0];
    assert_eq!(style["name"], "A B");
    assert_eq!(style["eng_name"], "C D E F");
}

/// A cache inside a master page is reported at the master page's real path —
/// `masterpage[N]` numbered across the package, as the encoder names the part
/// — not at the bare section.
///
/// 이것을 실패시키는 것: 바탕쪽 번호에 앞 구역의 바탕쪽 수를 더하지 않기
/// (`masterpage[0]`), 또는 바탕쪽 안 문단 경로를 빼고 바탕쪽에서 멈추기.
#[test]
fn from_json_names_the_master_page_whose_layout_cache_it_drops() {
    use hwpforge::core::layout::{LayoutCache, LineSeg};
    use hwpforge::core::section::MasterPage;
    use hwpforge::core::{Document, PageSettings, Paragraph, Run, Section};
    use hwpforge::foundation::{ApplyPageType, CharShapeIndex, ParaShapeIndex};
    use hwpforge::hwpx::ExportedDocument;

    let para = |text: &str| {
        Paragraph::with_runs(vec![Run::text(text, CharShapeIndex::new(0))], ParaShapeIndex::new(0))
    };
    let mut cached = para("master");
    cached.layout_cache = Some(LayoutCache::new(vec![{
        let mut lineseg = LineSeg::default();
        lineseg.textpos = 0;
        lineseg.vertpos = 0;
        lineseg.vertsize = 1000;
        lineseg.textheight = 1000;
        lineseg.baseline = 850;
        lineseg.spacing = 600;
        lineseg.horzpos = 0;
        lineseg.horzsize = 48188;
        lineseg.flags = 0;
        lineseg
    }]));

    let mut first = Section::with_paragraphs(vec![para("one")], PageSettings::a4());
    first.master_pages = Some(vec![MasterPage::new(ApplyPageType::Both, vec![para("plain")])]);
    let mut second = Section::with_paragraphs(vec![para("two")], PageSettings::a4());
    second.master_pages = Some(vec![MasterPage::new(ApplyPageType::Both, vec![cached])]);
    let mut document = Document::new();
    document.add_section(first);
    document.add_section(second);
    let styles = hwpforge::hwpx::style_store_for_preset("default").expect("preset");
    let exported = ExportedDocument {
        format_version: hwpforge_smithy_hwpx::exchange::FORMAT_VERSION,
        document,
        styles: Some(styles),
    };
    let json = serde_json::to_string(&exported).expect("serialise");

    let out = from_json(&json, &FromJsonOptions::default()).expect("from_json");

    let dropped: Vec<String> = out
        .meta()
        .warnings
        .into_iter()
        .filter(|w| w.code == "LAYOUT_CACHE_DROPPED")
        .map(|w| w.message)
        .collect();
    assert_eq!(dropped.len(), 1, "{dropped:?}");
    assert!(dropped[0].contains("section[1].masterpage[1].npara[0]"), "{}", dropped[0]);
}

/// `from-json` authors documents, so a memo whose JSON has no time gets
/// the current time (the encoder alone would write the epoch); a memo with
/// a time keeps it.
/// 이것을 실패시키는 것: `from_json` 의 현재 시각 주입 삭제(epoch 가 나온다).
#[test]
fn a_memo_without_a_time_gets_the_current_time() {
    use hwpforge::core::{Control, Document, PageSettings, Paragraph, Run, Section};
    use hwpforge::foundation::{CharShapeIndex, ParaShapeIndex};
    let mut doc = Document::new();
    let content = vec![Paragraph::with_runs(
        vec![Run::text("memo", CharShapeIndex::new(0))],
        ParaShapeIndex::new(0),
    )];
    doc.add_section(Section::with_paragraphs(
        vec![Paragraph::with_runs(
            vec![Run::control(Control::memo(content), CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )],
        PageSettings::a4(),
    ));
    let mut value = serde_json::json!({"document": doc});
    let mut blanked = 0;
    blank_memo_times(&mut value, &mut blanked);
    assert!(blanked > 0, "the fixture has a memo");
    let out = from_json(&value.to_string(), &FromJsonOptions::default()).expect("from_json");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(out.bytes)).unwrap();
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("Contents/section0.xml").unwrap(), &mut xml)
        .unwrap();
    let tag = r#"<hp:stringParam name="CreateDateTime">"#;
    let at = xml.find(tag).expect("CreateDateTime") + tag.len();
    let year: u32 = xml[at..at + 4].parse().unwrap();
    assert!(year >= 2026, "not the current time: {}", &xml[at..at + 20]);
}

fn blank_memo_times(value: &mut serde_json::Value, blanked: &mut usize) {
    match value {
        serde_json::Value::Object(map) => {
            if let Some(serde_json::Value::String(t)) = map.get_mut("create_datetime") {
                t.clear();
                *blanked += 1;
            }
            for v in map.values_mut() {
                blank_memo_times(v, blanked);
            }
        }
        serde_json::Value::Array(items) => {
            for v in items {
                blank_memo_times(v, blanked);
            }
        }
        _ => {}
    }
}

// 이것을 실패시키는 것: 제목 note 주입 가드 복원.
#[test]
fn normal_heading_note_generation_preserves_number_and_title() {
    let out = from_json(&document_with_a_heading_footnote(), &FromJsonOptions::default()).unwrap();
    assert!(!out.bytes.is_empty());
    assert!(out.meta().warnings.is_empty());
    let root = xml_tree::Element::parse(&note_package::section_xml(&out.bytes));
    assert_eq!(root.find("hp:footNote").find("hp:p").descendants("hp:autoNum").len(), 1);
    let read = hwpforge::hwpx::HwpxDecoder::decode(&out.bytes).unwrap();
    let note = read.document.sections()[0].paragraphs[0]
        .runs
        .iter()
        .find_map(|r| r.content.as_control())
        .unwrap();
    let hwpforge::core::Control::Footnote { paragraphs, .. } = note else { panic!("note") };
    assert_eq!(paragraphs[0].heading_level, Some(1));
    assert_eq!(paragraphs[0].text_content(), "제목 각주");
}
#[path = "../../hwpforge-smithy-hwpx/tests/support/package.rs"]
mod note_package;

// 이것을 실패시키는 것: 구역 선택 직렬화 생략, 인코더가 선택을 버림, base에서 빠진 선택을 물려받음.
#[test]
fn section_outline_selection_survives_json_and_missing_key_uses_first() {
    let bytes = document::outline_selections();
    let exported = to_json(&bytes, &ToJsonOptions::default()).unwrap();
    let value = exported.document;
    assert_eq!(value["document"]["sections"][0]["outline_numbering"], 1);
    assert_eq!(
        value["document"]["sections"][1].get("outline_numbering"),
        Some(&serde_json::Value::Null)
    );
    assert!(value["document"]["sections"][2].get("outline_numbering").is_none());
    let out = from_json(&value.to_string(), &FromJsonOptions::default()).unwrap();
    assert_eq!(xml_tree::outline_selection_values(&out.bytes), ["2", "0", "1"]);
    let mut absent = value;
    absent["document"]["sections"][0].as_object_mut().unwrap().remove("outline_numbering");
    for options in [FromJsonOptions::default(), FromJsonOptions::default().with_base(bytes)] {
        let out = from_json(&absent.to_string(), &options).unwrap();
        assert_eq!(xml_tree::outline_selection_values(&out.bytes)[0], "1");
    }
}

// 이것을 실패시키는 것: base 디코드 경고 필터에 빠진 그림 참조도 통과시키기.
#[test]
fn from_json_with_a_base_shows_only_the_write_side_warning() {
    let base = fixtures::repo_fixture("images/f6-dangling-image.hwpx");
    let mut value = to_json(&base, &ToJsonOptions::default()).unwrap().document;
    let plain =
        from_json(&value.to_string(), &FromJsonOptions::default().with_base(base.clone())).unwrap();
    assert_eq!(plain.bytes, base);
    assert_eq!(
        plain.meta().warnings.iter().filter(|w| w.code == "IMAGE_REFERENCE_UNRESOLVED").count(),
        0
    );
    assert_eq!(
        value["document"]["sections"][0]["paragraphs"][2]["runs"][0]["content"]["Text"],
        "끝 문단"
    );
    value["document"]["sections"][0]["paragraphs"][2]["runs"][0]["content"]["Text"] =
        "바뀐 끝 문단".into();
    let changed =
        from_json(&value.to_string(), &FromJsonOptions::default().with_base(base)).unwrap();
    assert_eq!(
        changed.meta().warnings.iter().filter(|w| w.code == "IMAGE_REFERENCE_UNRESOLVED").count(),
        1
    );
    assert_eq!(document::texts(&changed.bytes)[2], "바뀐 끝 문단");
}
