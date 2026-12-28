//! `hwpforge_restyle` — Apply a different style preset to an existing HWPX document.

use serde::Serialize;

use hwpforge::ops::{restyle as ops_restyle, OpsError, RestyleOptions};
use hwpforge_smithy_hwpx::presets::builtin_presets;

use crate::compat::{self, Tool};
use crate::output::{read_file_bytes, write_output_file, ToolErrorInfo, ToolWarningInfo};

/// Output data from a successful restyle operation.
#[derive(Debug, Serialize)]
pub struct RestyleData {
    /// Path to the generated HWPX file.
    pub output_path: String,
    /// Applied preset name.
    pub applied_preset: String,
    /// Size of the output file in bytes.
    pub size_bytes: u64,
    /// Number of sections.
    pub sections: usize,
    /// 디코드·인코드 경고 (무음 폐기 금지). Omitted when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<ToolWarningInfo>,
}

/// Apply a style preset to an existing HWPX document.
pub fn run_restyle(
    file_path: &str,
    preset: &str,
    output_path: &str,
) -> Result<RestyleData, ToolErrorInfo> {
    // 1. Validate output extension (MCP-local — stays outside `ops`).
    if !output_path.ends_with(".hwpx") {
        return Err(ToolErrorInfo::new(
            hwpforge_foundation::diagnostics::OpsCode::InvalidExtension,
            format!("Output path must end with .hwpx: {output_path}"),
            "Use a .hwpx extension for the output file.",
        ));
    }

    // 2. Preset existence, checked before touching the filesystem: this
    //    preserves the legacy ordering (`restyle_unknown_preset` must not
    //    depend on `file_path` existing). `ops::restyle` checks the same
    //    thing again, authoritatively, once it has bytes to work with.
    if !builtin_presets().iter().any(|p| p.name == preset) {
        return Err(compat::tool_error(
            Tool::Restyle,
            OpsError::PresetNotFound { name: preset.to_string() },
        ));
    }

    // 3. Read source HWPX bytes.
    let bytes = read_file_bytes(file_path)?;

    // 4. Delegate decode → font swap → validate → encode → semantic-loss
    //    fail-closed to `ops::restyle`.
    let out = ops_restyle(&bytes, &RestyleOptions::default().with_preset(preset))
        .map_err(|e| compat::tool_error(Tool::Restyle, e))?;

    // 비-의미 경고(줄 조판 캐시 드롭 등)는 지금까지처럼 결과에 실어 보낸다.
    // (의미 손상 경고는 `ops::restyle` 이 이미 fail-closed 로 거부했다.)
    let warnings: Vec<ToolWarningInfo> = out.warnings.iter().map(compat::warning).collect();

    // 5. Write output.
    write_output_file(output_path, &out.bytes)?;

    let size_bytes = out.bytes.len() as u64;

    Ok(RestyleData {
        output_path: output_path.to_string(),
        applied_preset: preset.to_string(),
        size_bytes,
        sections: out.sections,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restyle_invalid_extension() {
        let err = run_restyle("/tmp/doc.hwpx", "default", "/tmp/out.txt").unwrap_err();
        assert_eq!(err.code, "INVALID_EXTENSION");
    }

    #[test]
    fn restyle_unknown_preset() {
        let err = run_restyle("/tmp/doc.hwpx", "unknown", "/tmp/out.hwpx").unwrap_err();
        assert_eq!(err.code, "PRESET_NOT_FOUND");
    }

    #[test]
    fn restyle_missing_file() {
        let err = run_restyle("/nonexistent/file.hwpx", "modern", "/tmp/out.hwpx").unwrap_err();
        assert_eq!(err.code, "FILE_NOT_FOUND");
    }

    // 이것을 실패시키는 것: ops restyle 읽기를 HwpxDecoder::decode로 되돌리기.
    #[test]
    fn restyle_refuses_signature_markers() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.hwpx");
        let output = dir.path().join("restyled.hwpx");
        crate::tools::convert::run_convert("본문", false, source.to_str().unwrap(), "default")
            .unwrap();
        let mut zip =
            zip::ZipWriter::new_append(std::io::Cursor::new(std::fs::read(&source).unwrap()))
                .unwrap();
        zip.start_file("META-INF/signatures.xml", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::fs::write(&source, zip.finish().unwrap().into_inner()).unwrap();
        let err =
            run_restyle(source.to_str().unwrap(), "modern", output.to_str().unwrap()).unwrap_err();
        assert_eq!(err.code, "DECODE_FAILED");
        assert!(err.message.contains("package integrity"), "{err:?}");
        assert!(!output.exists());
    }

    #[test]
    fn restyle_happy_path() {
        // 1. Create a valid HWPX via convert (default preset = 함초롬돋움)
        let dir = tempfile::tempdir().unwrap();
        let hwpx_path = dir.path().join("source.hwpx");
        crate::tools::convert::run_convert(
            "# Test\n\nSome content.",
            false,
            hwpx_path.to_str().unwrap(),
            "default",
        )
        .unwrap();

        // 2. Restyle with "modern" preset (맑은 고딕)
        let out_path = dir.path().join("restyled.hwpx");
        let data =
            run_restyle(hwpx_path.to_str().unwrap(), "modern", out_path.to_str().unwrap()).unwrap();

        assert!(out_path.exists());
        assert_eq!(data.applied_preset, "modern");
        assert!(data.size_bytes > 0);
        assert!(data.sections >= 1);
    }

    /// A hyperlink heading loses its run-level title mark on regeneration.
    /// No output file may be written after that final encode refuses it.
    // 이것을 실패시키는 것: TitleMarkSkipped 의미 손상 분류를 false로 변경.
    #[test]
    fn restyle_fails_closed_on_title_mark_skip() {
        use hwpforge_core::control::Control;
        use hwpforge_core::image::ImageStore;
        use hwpforge_core::page::PageSettings;
        use hwpforge_core::run::Run;
        use hwpforge_core::section::Section;
        use hwpforge_core::{Document, Paragraph};
        use hwpforge_foundation::{CharShapeIndex, ParaShapeIndex};
        use hwpforge_smithy_hwpx::style_store::{
            HwpxCharShape, HwpxFont, HwpxParaShape, HwpxStyleStore,
        };
        use hwpforge_smithy_hwpx::HwpxEncoder;

        let mut store = HwpxStyleStore::new();
        for &lang in &["HANGUL", "LATIN", "HANJA", "JAPANESE", "OTHER", "SYMBOL", "USER"] {
            store.push_font(HwpxFont::new(0, "함초롬돋움", lang));
        }
        store.push_char_shape(HwpxCharShape::default());
        store.push_para_shape(HwpxParaShape::default());

        let mut heading_body = Paragraph::with_runs(
            vec![Run::control(
                Control::Hyperlink {
                    text: "링크".into(), url: "https://example.invalid/".into()
                },
                CharShapeIndex::new(0),
            )],
            ParaShapeIndex::new(0),
        );
        heading_body.heading_level = Some(1);
        let mut doc = Document::new();
        doc.add_section(Section::with_paragraphs(
            vec![Paragraph::with_runs(
                vec![Run::control(Control::footnote(vec![heading_body]), CharShapeIndex::new(0))],
                ParaShapeIndex::new(0),
            )],
            PageSettings::a4(),
        ));
        let validated = doc.validate().expect("validate");
        let base = HwpxEncoder::encode(&validated, &store, &ImageStore::new()).expect("encode");

        let mut xml = crate::compat::cell_package::section_xml(&base);
        let start = xml.find("<hp:footNote ").unwrap();
        let end = start + xml[start..].find("</hp:footNote>").unwrap();
        let field_end = start + xml[start..end].find("<hp:fieldEnd ").unwrap();
        let close = field_end + xml[field_end..end].find("</hp:run>").unwrap();
        xml.insert_str(close, "<hp:titleMark ignore=\"false\"/>");
        let base = crate::compat::cell_package::with_section(&base, &xml);
        let read = hwpforge_smithy_hwpx::HwpxDecoder::decode(&base).unwrap();
        let Control::Footnote { paragraphs, .. } =
            read.document.sections()[0].paragraphs[0].runs[0].content.as_control().unwrap()
        else {
            panic!("note")
        };
        assert_eq!(paragraphs[0].heading_level, Some(1));
        assert!(matches!(
            paragraphs[0].runs[0].content.as_control(),
            Some(Control::Hyperlink { .. })
        ));

        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("hyperlink-heading.hwpx");
        std::fs::write(&src, &base).unwrap();
        let out = dir.path().join("restyled.hwpx");

        let err = run_restyle(src.to_str().unwrap(), "modern", out.to_str().unwrap())
            .expect_err("의미 손상(제목 표식 생략)을 무음 통과시키면 안 된다");

        assert_eq!(err.code, "ENCODE_SEMANTIC_LOSS", "{err:?}");
        assert!(
            err.message.contains("titleMark skipped"),
            "메시지에 경고 Display 가 실려야 한다: {}",
            err.message
        );
        assert!(!out.exists(), "fail-closed 인데 산출 파일이 생성됐다");
    }

    /// A package whose decode raises `LAYOUT_CACHE_DROPPED` and which is
    /// still admissible — the same fixture the ops-layer and `structural.rs`
    /// decode-warning tests use, so the surfaces cannot disagree about what
    /// "a document that warns" means.
    // 이것을 실패시키는 것: `RestyleData::warnings` 를 `Vec<String>`(message 만)으로 되돌리는 것.
    #[test]
    fn restyle_surfaces_the_decode_warning_from_a_stale_layout_cache() {
        let src = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/layout/stale-line-cache.hwpx"
        );
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("restyled.hwpx");

        let data = run_restyle(src, "modern", out.to_str().unwrap()).unwrap();

        let value = serde_json::to_value(&data).unwrap();
        let warnings = value["warnings"].as_array().expect("warnings array");
        assert_eq!(warnings.len(), 1, "{value}");
        assert_eq!(warnings[0]["code"], "LAYOUT_CACHE_DROPPED", "{value}");
        let message = warnings[0]["message"].as_str().expect("warning message is a string");
        assert!(message.contains("layout cache dropped"), "{message}");
    }

    /// A clean fixture must not gain a warning from this fix, and the
    /// `skip_serializing_if` on `warnings` means the key is absent entirely
    /// rather than an empty array.
    #[test]
    fn restyle_on_a_clean_fixture_has_no_warnings_key() {
        let dir = tempfile::tempdir().unwrap();
        let hwpx_path = dir.path().join("source.hwpx");
        crate::tools::convert::run_convert(
            "# Test\n\nSome content.",
            false,
            hwpx_path.to_str().unwrap(),
            "default",
        )
        .unwrap();
        let out_path = dir.path().join("restyled.hwpx");

        let data =
            run_restyle(hwpx_path.to_str().unwrap(), "modern", out_path.to_str().unwrap()).unwrap();

        let value = serde_json::to_value(&data).unwrap();
        assert!(value.get("warnings").is_none(), "{value}");
    }

    #[test]
    fn restyle_preserves_all_shape_indices_with_complex_doc() {
        // Regression test: documents with code blocks reference higher char/para
        // shape indices (7+/20+). The old implementation created a preset store
        // with only 7+20 default shapes, causing index mismatch on encode.
        let dir = tempfile::tempdir().unwrap();
        let hwpx_path = dir.path().join("complex.hwpx");
        let md = "# Heading\n\nBody text.\n\n```rust\nfn main() {}\n```\n\n> Blockquote\n";
        crate::tools::convert::run_convert(md, false, hwpx_path.to_str().unwrap(), "default")
            .unwrap();

        // Restyle must not panic or produce corrupt output
        let out_path = dir.path().join("restyled.hwpx");
        let data = run_restyle(hwpx_path.to_str().unwrap(), "classic", out_path.to_str().unwrap())
            .unwrap();

        assert!(out_path.exists());
        assert_eq!(data.applied_preset, "classic");
        assert!(data.size_bytes > 0);

        // Verify the restyled file can be decoded back (not corrupted)
        use hwpforge_smithy_hwpx::HwpxDecoder;
        let restyled_bytes = std::fs::read(&out_path).unwrap();
        let restyled_doc = HwpxDecoder::decode(&restyled_bytes).unwrap();
        assert!(!restyled_doc.document.sections().is_empty());
    }
}
