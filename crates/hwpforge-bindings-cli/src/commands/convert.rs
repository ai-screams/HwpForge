//! Convert Markdown to HWPX.
use crate::error::CliCode;
use hwpforge_foundation::diagnostics::OpsCode;

use std::path::PathBuf;

use serde::Serialize;

use hwpforge::md::MdWarning;
use hwpforge::ops::{convert_md, ConvertMdOptions, OpsError, OpsWarning};
use hwpforge_smithy_hwpx::{builtin_presets, EncodeWarning};

use crate::compat::{self, Command};
use crate::error::{check_file_size, read_bounded_string, CliError, MAX_STDIN_SIZE};

#[derive(Serialize)]
struct ConvertResult {
    status: &'static str,
    output: String,
    sections: usize,
    paragraphs: usize,
    size_bytes: usize,
    /// 이미지 임베드에서 제외된 참조들 (typed 경고의 표시 문자열).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<String>,
}

/// Run the convert command: MD → HWPX.
///
/// # Migration note (preset behaviour change)
///
/// The old hand-rolled `if preset != "default"` guard is gone — every
/// [`hwpforge::ops::convert_md`] call now names a preset from
/// `hwpforge_smithy_hwpx::builtin_presets()` (`default`, `modern`, `classic`,
/// `latest`), all of which succeed, `default` included. Before this
/// migration only `"default"` was accepted and every other catalogued preset
/// name (`modern`/`classic`/`latest`) returned `UNKNOWN_PRESET` — that was a
/// CLI limitation, not a real gap in the preset table. `PRESET_NOT_FOUND`
/// now fires, with its legacy hint, for a name no built-in preset has at
/// all (`compat::TABLE`'s `(Convert, PresetNotFound)` row).
///
/// `convert_md` also swaps `"default"`'s own font to `builtin_presets()`'s
/// declared value (함초롬돋움) for every preset, `"default"` included —
/// the Markdown decoder's own `default`
/// template used 한컴바탕, which no longer matches what `templates show
/// default`/`ops::convert_md` advertise, so this makes `convert`'s output
/// agree with the preset table it already publishes.
pub fn run(input: &str, output: &PathBuf, preset: &str, json_mode: bool) {
    // Legacy validated `--preset` before any input I/O (5ff81af `run`'s
    // `if preset != "default"` guard ran first thing) — a bad preset name
    // must fail the same way whether the input file is missing or stdin is
    // still open, not surface as `FILE_READ_FAILED`/a stdin block.
    // `convert_md`'s own `check_preset` validates
    // against this same `builtin_presets()` table (`ops/convert.rs`), so
    // this preflight and the one inside `convert_md` can never disagree.
    if !builtin_presets().iter().any(|p| p.name == preset) {
        compat::exit_ops_error(
            Command::Convert,
            OpsError::PresetNotFound { name: preset.into() },
            json_mode,
        );
    }

    // Read input (file or stdin)
    let markdown = if input == "-" {
        crate::error::read_capped_string(std::io::stdin(), MAX_STDIN_SIZE as u64).unwrap_or_else(
            |err| {
                CliError::new(CliCode::Ops(err.code()), format!("Failed to read stdin: {err}"))
                    .exit(json_mode, Command::Convert)
            },
        )
    } else {
        check_file_size(std::path::Path::new(input), json_mode, Command::Convert);
        match read_bounded_string(input) {
            Ok(s) => s,
            Err(e) => {
                let hint = if e.code() == OpsCode::InputTooLarge {
                    "Use an input smaller than the 100 MB limit"
                } else {
                    "Check that the file exists and is valid UTF-8"
                };
                CliError::new(CliCode::Ops(e.code()), format!("Cannot read '{input}': {e}"))
                    .with_hint(hint)
                    .exit(json_mode, Command::Convert);
            }
        }
    };

    // 이미지 참조 해석 base_dir (stdin 입력은 base_dir 없음:
    // 상대 경로는 typed 경고로 제외되고 data: URI 만 임베드된다).
    // bare 파일명(`convert a.md`)의 parent() 는 None 이 아니라 빈 경로
    // `Some("")` — canonicalize 불가라 base 를 통째로 잃는다. 빈 경로 = 현재 디렉터리로 정규화.
    let base_dir = if input == "-" {
        None
    } else {
        match std::path::Path::new(input).parent() {
            Some(p) if p.as_os_str().is_empty() => Some(std::path::Path::new(".")),
            other => other,
        }
    };

    let opts = ConvertMdOptions::default().with_preset(preset);
    let output_result = convert_md(&markdown, base_dir, &opts)
        .unwrap_or_else(|err| compat::exit_ops_error(Command::Convert, err, json_mode));

    // 경고 순서는 ops 가 이미 보장: asset(embed) 경고 → projection 경고 → encode 경고
    // (`hwpforge::ops::convert::convert_md`). 사람이 읽는 줄과 JSON 배열 둘
    // 다 이 순서를 그대로 쓴다.
    //
    // `--json` 의 `warnings` 배열과 stderr 줄은 레거시 CLI 에서
    // 기계 파싱 가능했다 — encode 경고는 `LAYOUT_CACHE_DROPPED at …`
    // 처럼 코드 접두 형태였다(`encode_warning_line`). `OpsWarning::info()`
    // 의 자연어 Display 로 바꾸면 그 접두가 사라지므로, 여기서는 변형별로
    // 레거시 줄을 재구성한다: `Encode` 는 `encode_warning_line`(레거시
    // 그대로), `Md` 는 레거시와 동일하게 `Display` 그대로(코드 접두 없음
    // — 임베드 제외 경고가 원래 코드 없이 나갔다). `OpsWarning` 은
    // `#[non_exhaustive]` 이고 새 Projection 경고와 그 밖의 새
    // variant(Decode/Structural/GridAddr/SectionWorkflow/Asset 등)가
    // 나오면 `"{code} {message}"` 로 폴백한다 — `convert_md` 가 실제로
    // 낸 적 없는 신규-전용 형태.
    let all_warnings: Vec<String> = output_result
        .warnings
        .iter()
        .map(|w| {
            let line = warning_line(w);
            eprintln!("[convert] {line}");
            line
        })
        .collect();

    // Write output
    if let Err(e) = std::fs::write(output, &output_result.bytes) {
        CliError::new(
            CliCode::Ops(OpsCode::FileWriteFailed),
            format!("Cannot write '{}': {e}", output.display()),
        )
        .exit(json_mode, Command::Convert);
    }

    // Report
    let result = ConvertResult {
        status: "ok",
        output: output.display().to_string(),
        sections: output_result.sections,
        paragraphs: output_result.paragraphs,
        size_bytes: output_result.bytes.len(),
        warnings: all_warnings,
    };

    if json_mode {
        println!("{}", serde_json::to_string(&result).unwrap());
    } else {
        println!(
            "Generated {} ({} sections, {} paragraphs, {} bytes)",
            result.output, result.sections, result.paragraphs, result.size_bytes
        );
    }
}

/// [`EncodeWarning`] 을 레거시 CLI 의 한 줄 진단 문자열로 만든다 —
/// 마이그레이션 전 `commands/convert.rs`(pre-`ops`)의 `encode_warning_line`
/// 을 바이트 동일하게 복원한 것. 그 밖의(새) variant 는 인코더 접근자로
/// `CODE at 자리: 문구` 를 만든다 — 폴백 없이 자기 코드로 보고된다.
fn encode_warning_line(w: &EncodeWarning) -> String {
    match w {
        EncodeWarning::LayoutCacheDropped { path, reason } => {
            format!("LAYOUT_CACHE_DROPPED at {path}: {reason}")
        }
        EncodeWarning::NoteHeadSkipped { path, reason } => {
            format!("NOTE_HEAD_SKIPPED at {path}: {reason}")
        }
        EncodeWarning::NoteRestartIgnored { path, reason } => {
            format!("NOTE_RESTART_IGNORED at {path}: {reason}")
        }
        EncodeWarning::TitleMarkSkipped { path, reason } => {
            format!("TITLE_MARK_SKIPPED at {path}: {reason}")
        }
        EncodeWarning::XmlForbiddenCharsRemoved { part, location, count } => {
            format!(
                "XML_FORBIDDEN_CHARS_REMOVED at {part} {location}: {count} character(s) removed"
            )
        }
        other => match other.location() {
            Some(location) => format!("{} at {location}: {}", other.code(), other.message()),
            None => format!("{}: {}", other.code(), other.message()),
        },
    }
}

fn warning_line(warning: &OpsWarning) -> String {
    match warning {
        OpsWarning::Encode(inner) => encode_warning_line(inner),
        OpsWarning::Md(inner)
            if !matches!(
                inner,
                MdWarning::ContentLost { .. }
                    | MdWarning::RepresentationLost { .. }
                    | MdWarning::PlacementIncompatible { .. }
            ) =>
        {
            inner.to_string()
        }
        other => {
            let info = other.info();
            format!("{} {}", info.code, info.message)
        }
    }
}

#[cfg(test)]
mod tests {
    // 이것을 실패시키는 것: 경고의 안정 코드·문구·위치 전달을 OTHER 또는 빈 값으로 변경.
    #[test]
    fn list_split_warning_keeps_code_and_message() {
        let line = encode_warning_line(&EncodeWarning::ListNumberingSplit {
            kind: hwpforge_foundation::HeadingType::Number,
            definition_id: 1,
            additional_definitions: 1,
        });
        assert_eq!(line, "LIST_NUMBERING_SPLIT at Contents/header.xml numbering[1]: list definition split: 1 additional definition(s); later edits do not propagate across segments");
    }

    use super::*;
    use hwpforge_smithy_hwpx::{ParagraphPath, PathSeg};

    // 이것을 실패시키는 것: 새 경고를 코드 없는 Markdown 갈래로 보내기.
    #[test]
    fn located_markdown_warning_lines_keep_codes() {
        assert_eq!(warning_line(&OpsWarning::Md(MdWarning::RepresentationLost {
            kind: "hyperlink", reason: "url_not_allowed", paths: vec![], range: Some(0..7),
        })), "REPRESENTATION_LOST Markdown read representation lost: kind=hyperlink, reason=url_not_allowed, locations=[bytes 0..7]");
        assert_eq!(warning_line(&OpsWarning::Md(MdWarning::PlacementIncompatible {
            construct: "nested_note", path: None, range: Some(4..8),
        })), "PLACEMENT_INCOMPATIBLE Hancom placement incompatible: construct=nested_note, location=bytes 4..8; content retained");
    }

    /// Legacy fidelity lock: the pre-`ops` CLI's
    /// `[convert]` stderr lines and `--json` `warnings` array entries for an
    /// encode warning were machine-parsable code-prefixed strings
    /// (`LAYOUT_CACHE_DROPPED at …: …`), not `OpsWarning::info()`'s
    /// natural-language `Display` (`layout cache dropped at …: …`). This
    /// locks the byte-identical legacy shape for the `OpsWarning::Encode`
    /// arm in `run`.
    #[test]
    fn encode_warning_line_matches_the_legacy_format() {
        let path = ParagraphPath(vec![PathSeg::Section(0), PathSeg::BodyParagraph(1)]);
        let warning = OpsWarning::Encode(EncodeWarning::LayoutCacheDropped {
            path: path.clone(),
            reason: "x".into(),
        });

        let line = match &warning {
            OpsWarning::Encode(inner) => encode_warning_line(inner),
            _ => unreachable!("constructed as Encode above"),
        };

        assert_eq!(line, format!("LAYOUT_CACHE_DROPPED at {path}: x"));
        // `ParagraphPath`'s own `Display` (`decoder::mod.rs`) renders
        // segments as `section[N].para[N]`, not a `sN/pN` shorthand.
        assert_eq!(line, "LAYOUT_CACHE_DROPPED at section[0].para[1]: x");
    }

    /// Every encode warning sample from the encoder: the variants the legacy
    /// CLI printed keep their exact line, every newer one is printed as
    /// `CODE at 자리: 문구` from the encoder's accessors, never as Debug text.
    ///
    /// 이것을 실패시키는 것: `encode_warning_line` 의 마지막 갈래를 Debug
    /// 폴백(`ENCODE_WARNING {other:?}`)으로 되돌리는 것.
    #[test]
    fn encode_warning_samples_keep_old_lines_and_never_fall_back() {
        use hwpforge_smithy_hwpx::decoder::warning_samples;

        for warning in warning_samples::encode() {
            let line = encode_warning_line(&warning);
            let expected = match &warning {
                EncodeWarning::PreviewRemoved { .. } => {
                    "PREVIEW_REMOVED: removed preview parts after editing: Preview/PrvText.txt"
                        .to_string()
                }
                EncodeWarning::LayoutCacheDropped { .. } => {
                    "LAYOUT_CACHE_DROPPED at section[0].para[0]: sample".to_string()
                }
                EncodeWarning::NoteHeadSkipped { .. } => {
                    "NOTE_HEAD_SKIPPED at section[0].para[0]: sample".to_string()
                }
                EncodeWarning::TitleMarkSkipped { .. } => {
                    "TITLE_MARK_SKIPPED at section[0].para[0]: sample".to_string()
                }
                EncodeWarning::NoteRestartIgnored { .. } => {
                    "NOTE_RESTART_IGNORED at section[0].para[0]: sample".to_string()
                }
                EncodeWarning::XmlForbiddenCharsRemoved { .. } => {
                    "XML_FORBIDDEN_CHARS_REMOVED at Contents/section0.xml hp:t: 1 character(s) \
                     removed"
                        .to_string()
                }
                other => format!(
                    "{} at {}: {}",
                    other.code(),
                    other.location().expect("new variants carry a place"),
                    other.message()
                ),
            };
            assert_eq!(line, expected, "{warning:?}");
            assert!(!line.starts_with("ENCODE_WARNING"), "Debug fallback: {line}");
        }
    }

    #[test]
    fn encode_warning_line_names_the_place_of_lost_content() {
        // 이것을 실패시키는 것: `encode_warning_line` 의 접근자 갈래를 Debug 폴백
        // (`ENCODE_WARNING …`)으로 되돌리는 것.
        let warning = EncodeWarning::ContentLost {
            part: "Contents/section0.xml".into(),
            path: ParagraphPath(vec![PathSeg::Section(0), PathSeg::BodyParagraph(2)]),
            kind: "shape_emission".into(),
            reason: "off by 35.08".into(),
        };

        assert_eq!(
            encode_warning_line(&warning),
            "CONTENT_LOST at Contents/section0.xml:section[0].para[2]: shape_emission lost: off by \
             35.08"
        );
    }

    #[test]
    fn encode_warning_line_names_the_part_and_location_of_removed_characters() {
        // 이것을 실패시키는 것: `encode_warning_line` 의 `XmlForbiddenCharsRemoved` 갈래를 빼는 것
        // (접근자 갈래가 받아 문구가 `removed 3 XML-forbidden character(s)` 로 바뀐다).
        let warning = EncodeWarning::XmlForbiddenCharsRemoved {
            part: "Contents/section0.xml".into(),
            location: "hp:t".into(),
            count: 3,
        };

        assert_eq!(
            encode_warning_line(&warning),
            "XML_FORBIDDEN_CHARS_REMOVED at Contents/section0.xml hp:t: 3 character(s) removed"
        );
    }
}
