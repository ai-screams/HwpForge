//! `ops::convert::{decode_md, convert_md}` — Markdown in, HWPX out, and
//! the asset contract in between.
//!
//! `convert_md` is the only operation allowed to reach the filesystem, and
//! only by handing `base_dir` to `ops::fs`. These tests exercise all four
//! ways an image reference can end: embedded from a file, embedded from an
//! inline `data:` URI, dropped because the file is missing, and dropped
//! because there was no base directory to resolve against.
#![cfg(feature = "ops-md")]

use std::path::{Path, PathBuf};

use hwpforge::foundation::diagnostics::OpsCode;
use hwpforge::hwpx::HwpxDecoder;
use hwpforge::md::AssetOutcome;
use hwpforge::ops::convert::{convert_md, decode_md, ConvertMdOptions};

/// The smallest valid PNG: a 1×1 opaque pixel.
const ONE_PIXEL_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00,
    0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
    0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// A private directory under cargo's per-target scratch space.
///
/// `CARGO_TARGET_TMPDIR` is cargo's own answer to "where may an integration
/// test write?", so the crate needs no temp-directory dependency.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("create {}: {e}", dir.display()));
    dir
}

fn codes(warnings: &[hwpforge::ops::OpsWarning]) -> Vec<String> {
    warnings.iter().map(|w| w.info().code).collect()
}

// ── decode_md ───────────────────────────────────────────────────

#[test]
fn plain_markdown_decodes_with_an_empty_asset_plan() {
    let decoded =
        decode_md("# 제목\n\n본문입니다.\n", &ConvertMdOptions::default()).expect("decode");

    assert!(!decoded.document.sections().is_empty());
    assert!(decoded.plan.is_empty(), "no images referenced: {:?}", decoded.plan);
    assert!(decoded.warnings.is_empty());
}

/// The Markdown decoder's list warnings reach the operation with their
/// own codes: a numbered list starting at 3, a list nested past level 9.
/// 이것을 실패시키는 것: 목록 경고 코드 매핑 삭제(`md_warning_code`).
#[test]
fn list_warnings_reach_the_operation_with_their_codes() {
    let mut markdown = "3. x\n\ntext\n\n".to_string();
    for depth in 0..11 {
        markdown.push_str(&format!("{}- {depth}\n", "  ".repeat(depth)));
    }
    let decoded = decode_md(&markdown, &ConvertMdOptions::default()).expect("decode");
    assert_eq!(codes(&decoded.warnings), ["LIST_START_NORMALIZED", "LIST_LEVEL_CLAMPED"]);
    let converted = convert_md(&markdown, None, &ConvertMdOptions::default()).expect("convert");
    assert_eq!(
        codes(&converted.warnings)
            .into_iter()
            .filter(|c| c.starts_with("LIST_"))
            .collect::<Vec<_>>(),
        ["LIST_START_NORMALIZED", "LIST_LEVEL_CLAMPED"]
    );
}

#[test]
fn the_asset_plan_lists_one_entry_per_image_run_in_document_order() {
    let markdown = "![first](a.png)\n\n본문\n\n![second](b.png)\n";

    let decoded = decode_md(markdown, &ConvertMdOptions::default()).expect("decode");

    assert_eq!(decoded.plan.len(), 2, "{:?}", decoded.plan);
    let first = decoded.plan[0].occurrence;
    let second = decoded.plan[1].occurrence;
    assert!(
        (first.paragraph, first.run) < (second.paragraph, second.run),
        "the plan must be in document order: {first:?} then {second:?}"
    );
}

#[test]
fn decode_rejects_an_unknown_preset_before_parsing_anything() {
    // `modern` used to be the canonical "not-default" example, but it is
    // now a real, accepted preset (see `a_non_default_preset_swaps_the_base_font_and_nothing_structural`
    // below) — `gov_proposal` names a real *template*, not a *preset*,
    // which makes it the most likely typo a caller now makes.
    let err = decode_md("# 제목", &ConvertMdOptions::default().with_preset("gov_proposal"))
        .expect_err("must reject");

    assert_eq!(err.code(), OpsCode::PresetNotFound, "{err}");
}

#[test]
fn unclosed_frontmatter_is_a_markdown_decode_failure() {
    let err =
        decode_md("---\ntitle: 제목\n", &ConvertMdOptions::default()).expect_err("must reject");

    assert_eq!(err.code(), OpsCode::MdDecodeFailed, "{err}");
}

// ── convert_md ──────────────────────────────────────────────────

#[test]
fn markdown_without_images_converts_to_a_decodable_package() {
    let out =
        convert_md("# 제목\n\n본문입니다.\n", None, &ConvertMdOptions::default()).expect("convert");

    let decoded = HwpxDecoder::decode(&out.bytes).expect("the output must decode");
    assert_eq!(decoded.document.sections().len(), 1);
    assert!(out.assets.is_empty());
}

#[test]
fn a_relative_image_next_to_the_base_dir_is_embedded() {
    let dir = scratch("convert_md_embeds");
    std::fs::write(dir.join("logo.png"), ONE_PIXEL_PNG).expect("write image");

    let out = convert_md("![로고](logo.png)\n", Some(&dir), &ConvertMdOptions::default())
        .expect("convert");

    assert_eq!(out.assets.len(), 1, "{:?}", out.assets);
    let AssetOutcome::Embedded { key, .. } = &out.assets[0] else {
        panic!("the image should have embedded: {:?}", out.assets);
    };
    assert!(key.ends_with(".png"), "the synthetic key keeps the sniffed format: {key}");
    assert!(
        !codes(&out.warnings).iter().any(|c| c == "IMAGE_EMBED_SKIPPED"),
        "a successful embed is not a warning: {:?}",
        codes(&out.warnings)
    );
    HwpxDecoder::decode(&out.bytes).expect("the output must decode");
}

#[test]
fn a_missing_image_is_dropped_and_reported_exactly_once() {
    let dir = scratch("convert_md_missing");

    let out = convert_md("![없음](missing.png)\n", Some(&dir), &ConvertMdOptions::default())
        .expect("convert");

    assert!(matches!(out.assets.as_slice(), [AssetOutcome::Dropped { .. }]), "{:?}", out.assets);
    let skipped: Vec<String> =
        codes(&out.warnings).into_iter().filter(|c| c == "IMAGE_EMBED_SKIPPED").collect();
    assert_eq!(skipped.len(), 1, "one exclusion, one warning: {:?}", codes(&out.warnings));
    HwpxDecoder::decode(&out.bytes).expect("a dropped image must not leave a dangling reference");
}

/// `![x]()` names no image: the decoder leaves it out and reports it as the
/// same `IMAGE_EMBED_SKIPPED` an unreadable image gives, with or without a
/// base directory (shared fixture `tests/fixtures/markdown/empty-image-target.md`).
/// 이것을 실패시키는 것: `ops::decode_md` 가 디코더 경고를 버리기, 또는 디코더의
/// 빈 대상 갈래 삭제.
#[test]
fn an_empty_image_target_is_dropped_and_reported() {
    let markdown = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/markdown/empty-image-target.md"
    ))
    .unwrap();
    let dir = scratch("convert_md_empty_target");
    for base_dir in [Some(dir.as_path()), None] {
        let out = convert_md(&markdown, base_dir, &ConvertMdOptions::default()).expect("convert");
        assert_eq!(codes(&out.warnings), ["IMAGE_EMBED_SKIPPED"], "{base_dir:?}");
        assert!(out.assets.is_empty(), "nothing is requested: {:?}", out.assets);
        let decoded = HwpxDecoder::decode(&out.bytes).expect("the output must decode");
        let mut pictures = 0;
        decoded.document.for_each_paragraph(|para| {
            pictures += para
                .runs
                .iter()
                .filter(|run| matches!(run.content, hwpforge::core::RunContent::Image(_)))
                .count();
        });
        assert_eq!(pictures, 0, "{base_dir:?}: no empty frame may remain");
    }
}

#[test]
fn an_inline_data_uri_embeds_without_any_base_dir() {
    use base64_shim::encode;
    let markdown = format!("![픽셀](data:image/png;base64,{})\n", encode(ONE_PIXEL_PNG));

    let out = convert_md(&markdown, None, &ConvertMdOptions::default()).expect("convert");

    assert!(
        matches!(out.assets.as_slice(), [AssetOutcome::Embedded { .. }]),
        "the bytes are already in the document: {:?}",
        out.assets
    );
    HwpxDecoder::decode(&out.bytes).expect("the output must decode");
}

#[test]
fn without_a_base_dir_a_relative_reference_is_excluded_not_guessed() {
    // Resolving it against the process's working directory would read a
    // file the caller never named.
    let out =
        convert_md("![로고](logo.png)\n", None, &ConvertMdOptions::default()).expect("convert");

    assert!(matches!(out.assets.as_slice(), [AssetOutcome::Dropped { .. }]), "{:?}", out.assets);
}

#[test]
fn a_remote_url_is_never_fetched() {
    let out = convert_md(
        "![원격](https://example.invalid/logo.png)\n",
        None,
        &ConvertMdOptions::default(),
    )
    .expect("convert");

    assert!(matches!(out.assets.as_slice(), [AssetOutcome::Remote { .. }]), "{:?}", out.assets);
}

#[test]
fn an_unknown_preset_is_refused() {
    let err = convert_md("# 제목", None, &ConvertMdOptions::default().with_preset("gov_proposal"))
        .expect_err("must reject");

    assert_eq!(err.code(), OpsCode::PresetNotFound, "{err}");
    assert!(err.to_string().contains("gov_proposal"), "{err}");
    assert!(err.hint().is_some(), "the CLI hint points at `templates`");
}

#[test]
fn every_builtin_preset_produces_the_font_it_declares() {
    // `builtin_presets()` is the contract `templates()` advertises to every
    // frontend, so `convert_md` must honour it for *every* preset name,
    // `"default"` included — even where the template
    // `decode_with_default` resolves has a different base font of its own.
    // One loop, `preset.font` only: no name is special-cased here.
    //
    // Read the actual body run's character shape to check the preset swap.
    // Built-in text character shapes also follow the resolved body font;
    // their sizes and other formatting still come from the default style set.
    use hwpforge::core::StyleLookup;

    for preset in hwpforge::hwpx::builtin_presets() {
        let out = convert_md(
            "본문입니다.\n",
            None,
            &ConvertMdOptions::default().with_preset(preset.name.clone()),
        )
        .unwrap_or_else(|e| panic!("[{}] {e} ({})", preset.name, e.code().as_str()));
        let decoded = HwpxDecoder::decode(&out.bytes)
            .unwrap_or_else(|e| panic!("[{}] output must decode: {e}", preset.name));

        assert!(
            decoded.style_store.iter_fonts().any(|f| f.face_name == preset.font),
            "[{}] the base font table must carry the preset's declared font",
            preset.name
        );
        let run = &decoded.document.sections()[0].paragraphs[0].runs[0];
        assert_eq!(
            decoded.style_store.char_font_name(run.char_shape_id),
            Some(preset.font.as_str()),
            "[{}] the body text's own char shape must resolve to the preset's font",
            preset.name
        );
    }
}

#[test]
fn a_non_default_preset_swaps_the_base_font_and_nothing_structural() {
    let markdown = "# 제목\n\n## 부제\n\n본문입니다.\n\n- 첫째\n- 둘째\n";
    let default_out =
        convert_md(markdown, None, &ConvertMdOptions::default()).expect("default convert");
    let modern_out = convert_md(markdown, None, &ConvertMdOptions::default().with_preset("modern"))
        .expect("modern convert");

    let default_decoded = HwpxDecoder::decode(&default_out.bytes).expect("decode default");
    let modern_decoded = HwpxDecoder::decode(&modern_out.bytes).expect("decode modern");

    assert!(
        modern_decoded.style_store.iter_fonts().any(|f| f.face_name == "맑은 고딕"),
        "the modern preset's font must reach the font table"
    );
    assert!(
        !modern_decoded.style_store.iter_fonts().any(|f| f.face_name == "한컴바탕"),
        "the default base font must not remain alongside the preset's"
    );

    // Structure (paragraph count, text, shape counts) is untouched by a
    // face-name-only swap.
    assert_eq!(default_decoded.document.sections().len(), modern_decoded.document.sections().len());
    let paras = |doc: &hwpforge::core::Document| -> usize {
        doc.sections().iter().map(|s| s.paragraphs.len()).sum()
    };
    assert_eq!(paras(&default_decoded.document), paras(&modern_decoded.document));
    assert_eq!(
        default_decoded.style_store.char_shape_count(),
        modern_decoded.style_store.char_shape_count()
    );
    assert_eq!(
        default_decoded.style_store.para_shape_count(),
        modern_decoded.style_store.para_shape_count()
    );
}

#[test]
fn every_builtin_preset_converts_a_small_document_without_error() {
    // The font-truthfulness check itself lives in
    // `every_builtin_preset_produces_the_font_it_declares`; this loop only
    // pins that every preset name reaches a decodable package.
    for preset in hwpforge::hwpx::builtin_presets() {
        let out = convert_md(
            "# 제목\n\n본문입니다.\n",
            None,
            &ConvertMdOptions::default().with_preset(preset.name.clone()),
        )
        .unwrap_or_else(|e| panic!("[{}] {e} ({})", preset.name, e.code().as_str()));

        HwpxDecoder::decode(&out.bytes)
            .unwrap_or_else(|e| panic!("[{}] output must decode: {e}", preset.name));
    }
}

#[test]
fn no_markdown_can_reach_the_two_style_stages_as_a_failure() {
    // `STYLE_STORE_FAILED` and `STYLE_REBIND_FAILED` are wired, but neither
    // is reachable *from this operation*: the store is built from the same
    // registry `decode_md` resolved (only its fonts' face names change for
    // a non-default preset — indices and counts never do), and the
    // document's shape indices come from that same decode, so the two can
    // never disagree.
    //
    // Constructs chosen to allocate as many distinct char/para shapes as the
    // decoder will: headings push para shapes, code blocks and blockquotes
    // push both, and inline emphasis pushes char shapes.
    let documents = [
        "# 제목\n\n## 부제\n\n### 소제목\n\n본문.\n",
        "- 하나\n- 둘\n  - 중첩\n\n1. 첫째\n2. 둘째\n",
        "```rust\nfn main() {}\n```\n\n> 인용문\n\n본문 **굵게** *기울임* ~~취소~~.\n",
        "| 머리 | 글 |\n| -- | -- |\n| 값 | 값 |\n\n본문.\n",
        "각주[^1] 와 미주[^e1].\n\n[^1]: 각주 본문\n\n[^e1]: 미주 본문\n",
        "---\ntitle: 제목\nauthor: 글쓴이\n---\n\n본문.\n",
    ];

    for markdown in documents {
        let out = convert_md(markdown, None, &ConvertMdOptions::default())
            .unwrap_or_else(|e| panic!("[{}] {e}", e.code().as_str()));
        HwpxDecoder::decode(&out.bytes)
            .expect("every style rebind must produce a readable package");
    }
}

#[test]
fn meta_carries_exactly_the_documented_keys() {
    let dir = scratch("convert_md_meta");
    std::fs::write(dir.join("logo.png"), ONE_PIXEL_PNG).expect("write image");
    let out = convert_md("![로고](logo.png)\n", Some(&dir), &ConvertMdOptions::default())
        .expect("convert");

    let value = serde_json::to_value(out.meta()).expect("serialise");
    let mut fields: Vec<&str> =
        value.as_object().expect("object").keys().map(String::as_str).collect();
    fields.sort_unstable();
    // Actual: {"sections":1,"paragraphs":1,"assets":[{"kind":"embedded",
    // "occurrence":{"paragraph":0,"run":0},"key":"image1.png","format":"Png"}],
    // "warnings":[]}
    assert_eq!(fields, ["assets", "paragraphs", "sections", "warnings"]);
    assert_eq!(value["assets"].as_array().expect("array").len(), 1);
}

#[test]
fn meta_deserializes_json_written_before_sections_and_paragraphs_existed() {
    // The exact key set hwpforge 0.16.5's `ConvertMeta` wrote — pinned by
    // `meta_carries_exactly_the_assets_and_warnings_keys` at main@350851f,
    // see that main commit (PR #176): `git show 350851f:crates/hwpforge/tests/ops_convert_md.rs`.
    let old_json = r#"{"assets":[],"warnings":[]}"#;

    let meta: hwpforge::ops::ConvertMeta =
        serde_json::from_str(old_json).expect("older-writer JSON must still deserialize");

    assert!(meta.assets.is_empty());
    assert_eq!(meta.sections, 0, "no `sections` key in older JSON — must default, not fail");
    assert_eq!(meta.paragraphs, 0, "no `paragraphs` key in older JSON — must default, not fail");
}

#[test]
fn sections_and_paragraphs_match_an_inspect_of_the_output_without_a_second_decode() {
    // `convert_md` measures its own counts on the document it already
    // built, before encoding — this pins that measurement against an
    // independent `inspect` of the bytes it produced, so the two can never
    // silently drift.
    use hwpforge::ops::{inspect, InspectOptions};

    let out = convert_md(
        "# 제목\n\n## 부제\n\n본문입니다.\n\n- 첫째\n- 둘째\n",
        None,
        &ConvertMdOptions::default(),
    )
    .expect("convert");

    let inspected = inspect(&out.bytes, &InspectOptions::default()).expect("inspect the output");
    let top_level_paragraphs: usize =
        inspected.report.section_details.iter().map(|s| s.top_level_paragraphs).sum();

    assert_eq!(out.sections, inspected.report.sections);
    assert_eq!(out.paragraphs, top_level_paragraphs);
}

/// base64 without a dependency — the test needs exactly one encode.
mod base64_shim {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn encode(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            for i in 0..4 {
                if i <= chunk.len() {
                    let index = (n >> (18 - 6 * i)) & 0x3F;
                    out.push(char::from(ALPHABET[index as usize]));
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    #[test]
    fn matches_the_known_encodings() {
        assert_eq!(encode(b""), "");
        assert_eq!(encode(b"f"), "Zg==");
        assert_eq!(encode(b"fo"), "Zm8=");
        assert_eq!(encode(b"foo"), "Zm9v");
        assert_eq!(encode(b"foob"), "Zm9vYg==");
        assert_eq!(encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(encode(b"foobar"), "Zm9vYmFy");
    }
}

#[test]
fn notes_lists_and_continuation_use_physical_measures() {
    let markdown =
        "본문[^n]\n\n- [ ] 첫 항목\n\n  계속 문단\n\n  - [x] 안쪽 항목\n\n[^n]: 각주 본문\n";
    let out = convert_md(markdown, None, &ConvertMdOptions::default()).unwrap();
    let decoded = HwpxDecoder::decode(&out.bytes).unwrap();
    let mut note_found = false;
    decoded.document.for_each_paragraph(|p| {
        let shape = decoded.style_store.para_shape(p.para_shape_id).unwrap();
        assert!(shape.margin_left.as_hwp_unit().is_some());
        assert!(shape.indent.as_hwp_unit().is_some());
        if p.text_content().contains("각주 본문") {
            note_found = true;
            assert_eq!(shape.indent.as_hwp_unit().unwrap().as_i32(), -655);
        }
    });
    assert!(note_found);
    let md = hwpforge::ops::to_md(&out.bytes, &hwpforge::ops::MdExportOptions::default()).unwrap();
    assert!(md.markdown.contains("\n\n  계속 문단"), "{}", md.markdown);
    assert!(md.markdown.contains("  - [x] 안쪽 항목"), "{}", md.markdown);
    assert!(md.warnings.iter().any(|w| w.info().code == "PARAGRAPH_MEASURE_LOST"));
}

// ── HTML tables ─────────────────────────────────────────────────

/// An HTML table as styled writes it, rows given by `rows`.
fn html_table(rows: &str) -> String {
    format!("<table>\n<tbody>\n{rows}\n</tbody>\n</table>\n")
}

/// Rows and spans are kept as written and Core judges the table: an empty
/// row a rowspan covers and rows of different widths convert; an empty row
/// nothing covers fails Core's validation (the decoder adds no cell).
/// 이것을 실패시키는 것: 빈 행에 칸 보충 · 짧은 행 채우기(GFM 규칙을 HTML 표에).
#[test]
fn html_tables_are_judged_by_core() {
    let opts = ConvertMdOptions::default();
    for rows in [
        "<tr>\n  <td rowspan=\"2\">A</td>\n</tr>\n<tr>\n</tr>",
        "<tr>\n  <td colspan=\"2\">A</td>\n</tr>\n<tr>\n  <td>B</td>\n</tr>",
    ] {
        let out = convert_md(&html_table(rows), None, &opts);
        assert!(out.is_ok(), "{rows}: {:?}", out.err());
    }
    let err = convert_md(&html_table("<tr>\n  <td>A</td>\n</tr>\n<tr>\n</tr>"), None, &opts)
        .expect_err("an empty row nothing covers");
    assert_eq!(err.code(), OpsCode::ValidationFailed, "{err}");
}

/// Lossy writes a line break in a cell's text as `<br>` in its GFM cell;
/// that Markdown converts, the `<br>` ending a cell paragraph (Markdown
/// cannot tell a line break in a cell from a paragraph end).
/// 이것을 실패시키는 것: GFM 칸 `<br>` 거부.
#[test]
fn lossy_cell_line_breaks_convert() {
    use hwpforge::core::{
        Document, PageSettings, Paragraph, Run, Section, Table, TableCell, TableRow,
    };
    use hwpforge::foundation::{CharShapeIndex, HwpUnit, ParaShapeIndex};
    let para = |t: &str| {
        Paragraph::with_runs(vec![Run::text(t, CharShapeIndex::new(0))], ParaShapeIndex::new(0))
    };
    let cell = TableCell::new(vec![para("a\nb")], HwpUnit::new(1000).unwrap());
    let table = Table::new(vec![TableRow::new(vec![cell])]);
    let mut doc = Document::new();
    doc.add_section(Section::with_paragraphs(
        vec![Paragraph::with_runs(
            vec![Run::table(table, CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        )],
        PageSettings::a4(),
    ));
    let markdown = hwpforge::md::MdEncoder::encode_lossy(&doc.validate().unwrap()).unwrap();
    assert!(markdown.contains("a<br>b"), "{markdown}");
    let out = convert_md(&markdown, None, &ConvertMdOptions::default()).expect(&markdown);
    let read = HwpxDecoder::decode(&out.bytes).expect("hwpx");
    let texts: Vec<String> = read.document.sections()[0]
        .paragraphs
        .iter()
        .flat_map(|p| &p.runs)
        .find_map(|r| match &r.content {
            hwpforge::core::RunContent::Table(t) => {
                Some(t.rows[0].cells[0].paragraphs.iter().map(|p| p.text_content()).collect())
            }
            _ => None,
        })
        .expect("a table");
    assert_eq!(texts, ["a", "b"]);
}

// ── what the Markdown says, at both ends ────────────────────────

/// The Markdown the styled view writes for a small document of two
/// sections: every format, a link, a picture, a footnote, a chart and a
/// memo comment, and an HTML table with a merged cell of two paragraphs.
const MEANING_MD: &str = "**b** *i* ~~s~~ <u>u</u> <sup>p</sup> <sub>q</sub> \
[L](https://e.invalid/) ![g](p.png)[^1]

<!-- chart -->

<!-- hwpforge:section -->

<table>
<tbody>
<tr>
  <td colspan=\"2\">A<br>B</td>
</tr>
<tr>
  <td>C</td>
  <td><strong>D</strong> <!-- memo: m --></td>
</tr>
</tbody>
</table>

[^1]: note
";

/// Bold, italic, strikeout, underline, superscript, subscript.
type Fmt = [bool; 6];

/// What a paragraph says: its text by format, links, pictures, notes and
/// tables (cell spans and cell paragraphs), styles and positions aside.
#[derive(Debug, PartialEq)]
enum Item {
    Text(String, Fmt),
    Link(String, String),
    Picture,
    Note(Vec<Vec<Item>>),
    Table(Vec<Vec<(u16, u16, Vec<Vec<Item>>)>>),
}

fn meaning(
    paragraphs: &[hwpforge::core::Paragraph],
    fmt: &dyn Fn(hwpforge::foundation::CharShapeIndex) -> Fmt,
) -> Vec<Vec<Item>> {
    use hwpforge::core::{Control, RunContent};
    paragraphs
        .iter()
        .map(|p| {
            let mut out: Vec<Item> = Vec::new();
            for run in &p.runs {
                let item = match &run.content {
                    RunContent::Text(t) if t.is_empty() => continue,
                    RunContent::Text(t) => Item::Text(t.clone(), fmt(run.char_shape_id)),
                    RunContent::Image(_) => Item::Picture,
                    RunContent::Table(t) => Item::Table(
                        t.rows
                            .iter()
                            .map(|r| {
                                r.cells
                                    .iter()
                                    .map(|c| (c.col_span, c.row_span, meaning(&c.paragraphs, fmt)))
                                    .collect()
                            })
                            .collect(),
                    ),
                    RunContent::Control(c) => match c.as_ref() {
                        Control::Hyperlink { text, url } => Item::Link(text.clone(), url.clone()),
                        Control::Footnote { paragraphs, .. } => {
                            Item::Note(meaning(paragraphs, fmt))
                        }
                        other => panic!("{other:?}"),
                    },
                    other => panic!("{other:?}"),
                };
                // Runs split anywhere in the same format say the same.
                match (out.last_mut(), &item) {
                    (Some(Item::Text(a, fa)), Item::Text(b, fb)) if fa == fb => a.push_str(b),
                    _ => out.push(item),
                }
            }
            out
        })
        .collect()
}

/// The meaning of [`MEANING_MD`], written out by hand: its two sections.
fn expected_meaning() -> Vec<Vec<Vec<Item>>> {
    let t = |s: &str, f: Fmt| Item::Text(s.to_string(), f);
    let plain = [false; 6];
    let only = |i: usize| {
        let mut f = plain;
        f[i] = true;
        f
    };
    let para = |s: &str| vec![t(s, plain)];
    vec![
        vec![vec![
            t("b", only(0)),
            t(" ", plain),
            t("i", only(1)),
            t(" ", plain),
            t("s", only(2)),
            t(" ", plain),
            t("u", only(3)),
            t(" ", plain),
            t("p", only(4)),
            t(" ", plain),
            t("q", only(5)),
            t(" ", plain),
            Item::Link("L".into(), "https://e.invalid/".into()),
            t(" ", plain),
            Item::Picture,
            Item::Note(vec![para("note")]),
        ]],
        vec![vec![Item::Table(vec![
            vec![(2, 1, vec![para("A"), para("B")])],
            // A cell's text is as written: the space before the memo stays.
            vec![(1, 1, vec![para("C")]), (1, 1, vec![vec![t("D", only(0)), t(" ", plain)]])],
        ])]],
    ]
}

/// The meaning [`MEANING_MD`] states, section by section, holds right
/// after the Markdown is decoded and again after it is converted to HWPX
/// and that is decoded, its picture the file's bytes there:
/// each end is compared with the hand-written expectation, not with the
/// other, so a fault the reader and a writer share is still seen.
/// 이것을 실패시키는 것: 디코더와 styled 인코더가 함께 칸 순서를 뒤집기 · 구역 표지
/// 무시 · 자산 저장소에 다른 유효한 1픽셀 PNG 넣기(`image_data` 단언).
#[test]
fn markdown_meaning_survives_decode_and_hwpx() {
    let dir = scratch("meaning");
    std::fs::write(dir.join("p.png"), ONE_PIXEL_PNG).expect("write image");
    let opts = ConvertMdOptions::default();

    let decoded = decode_md(MEANING_MD, &opts).expect("decode");
    assert_eq!(codes(&decoded.warnings), ["CONTENT_LOST", "CONTENT_LOST"]);
    let registry = &decoded.style_registry;
    let md_fmt = |id| {
        let c = registry.char_shape(id).expect("char shape");
        [
            c.bold,
            c.italic,
            c.strikeout_shape != hwpforge::foundation::StrikeoutShape::None,
            c.underline_type != hwpforge::foundation::UnderlineType::None,
            c.vertical_position == hwpforge::foundation::VerticalPosition::Superscript,
            c.vertical_position == hwpforge::foundation::VerticalPosition::Subscript,
        ]
    };
    let sections = |doc: &[hwpforge::core::Section], fmt: &dyn Fn(_) -> Fmt| {
        doc.iter().map(|s| meaning(&s.paragraphs, fmt)).collect::<Vec<_>>()
    };
    assert_eq!(sections(decoded.document.sections(), &md_fmt), expected_meaning());
    // The picture is the file the Markdown names.
    assert_eq!(pictures(&decoded.document.sections()[0].paragraphs), ["p.png"]);

    let out = convert_md(MEANING_MD, Some(&dir), &opts).expect("convert");
    let read = HwpxDecoder::decode(&out.bytes).expect("hwpx");
    let store = &read.style_store;
    let hwpx_fmt = |id| {
        let c = store.char_shape(id).expect("char shape");
        [
            c.bold,
            c.italic,
            c.strikeout_shape != hwpforge::foundation::StrikeoutShape::None,
            c.underline_type != hwpforge::foundation::UnderlineType::None,
            c.vertical_position == hwpforge::foundation::VerticalPosition::Superscript,
            c.vertical_position == hwpforge::foundation::VerticalPosition::Subscript,
        ]
    };
    assert_eq!(sections(read.document.sections(), &hwpx_fmt), expected_meaning());
    // The picture in the package is the file's bytes.
    let keys = pictures(&read.document.sections()[0].paragraphs);
    assert_eq!(keys.len(), 1);
    let lookup = hwpforge::hwpx::HwpxStyleLookup::new(&read.style_store, &read.image_store);
    let bytes = hwpforge::core::StyleLookup::image_data(&lookup, &keys[0]);
    assert_eq!(bytes, Some(ONE_PIXEL_PNG), "{keys:?}");
}

/// The paths of the pictures in `paragraphs`, in order.
fn pictures(paragraphs: &[hwpforge::core::Paragraph]) -> Vec<String> {
    paragraphs
        .iter()
        .flat_map(|p| &p.runs)
        .filter_map(|r| match &r.content {
            hwpforge::core::RunContent::Image(image) => Some(image.path.clone()),
            _ => None,
        })
        .collect()
}

// 이것을 실패시키는 것: Markdown 호출의 목록 정책을 PreserveEffective로 변경.
#[test]
fn markdown_retains_the_template_outline_head() {
    let out = convert_md("# 제목\n\n본문입니다.\n", None, &ConvertMdOptions::default()).unwrap();
    let decoded = hwpforge::hwpx::HwpxDecoder::decode(&out.bytes).unwrap();
    assert_eq!(decoded.style_store.iter_numberings().next().unwrap().levels[0].text, "^1.");
}

// 이것을 실패시키는 것: 바탕 칸을 글꼴 수로 결정해 코드 글꼴로 되돌리기.
#[test]
fn builtin_text_styles_take_each_presets_font() {
    use hwpforge::core::StyleLookup;
    use hwpforge::foundation::CharShapeIndex;
    for (preset, font) in [
        ("default", "함초롬돋움"),
        ("modern", "맑은 고딕"),
        ("classic", "바탕"),
        ("latest", "함초롬바탕"),
    ] {
        let out = convert_md(
            "본문\n\n```\ncode\n```\n",
            None,
            &ConvertMdOptions::default().with_preset(preset),
        )
        .unwrap();
        let decoded = HwpxDecoder::decode(&out.bytes).unwrap();
        for index in [0, 3] {
            assert_eq!(
                decoded.style_store.char_font_name(CharShapeIndex::new(index)),
                Some(font),
                "{preset} char shape {index}"
            );
        }
    }
}

// 이것을 실패시키는 것: 최종 convert report에서 decode 경고를 빼기.
#[test]
fn rejected_link_ranges_reach_the_final_convert_report() {
    let output = convert_md("[A](#x)", None, &ConvertMdOptions::default()).unwrap();
    assert_eq!(codes(&output.warnings), vec!["REPRESENTATION_LOST"]);
    assert_eq!(output.warnings[0].info().message,"Markdown read representation lost: kind=hyperlink, reason=url_not_allowed, locations=[bytes 0..7]");
}

// 이것을 실패시키는 것: 일반 주석 경고를 최종 변환 report에서 빼기.
#[test]
fn discarded_comments_reach_the_final_convert_report() {
    let output = convert_md("A<!-- ordinary -->B", None, &ConvertMdOptions::default()).unwrap();
    assert_eq!(codes(&output.warnings), vec!["REPRESENTATION_LOST"]);
    assert_eq!(output.warnings[0].info().message,"Markdown read representation lost: kind=html_comment, reason=comment_discarded, locations=[bytes 1..18]");
}
