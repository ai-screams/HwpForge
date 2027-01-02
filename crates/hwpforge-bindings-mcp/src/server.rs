//! MCP server definition and handler implementation.

use hwpforge::ops;
use rmcp::handler::server::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::*;
use rmcp::service::RequestContext;
use rmcp::{tool, tool_handler, tool_router, ErrorData as McpError, RoleServer, ServerHandler};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::output::{ToolErrorInfo, ToolOutput};
use crate::tools::{
    convert, convert_docx, diff, fields, fill, from_json, inspect, outline, patch, read, restyle,
    set_cell, stamp, structural, templates, to_json, to_md, validate,
};
use crate::{prompts, resources};

/// Keep field errors inside the tool-result boundary instead of letting rmcp
/// turn a failed `Parameters<T>` extraction into unstructured text.
struct CheckedParams<T>(Result<T, ToolErrorInfo>);

impl<'de, T: serde::de::DeserializeOwned> Deserialize<'de> for CheckedParams<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Buffer the full value so any deserializer is consumed before we retain a request error.
        let value = serde_json::Value::deserialize(deserializer)?;
        let request = serde_path_to_error::deserialize(value).map_err(|error| {
            let path = if error.path().iter().next().is_none() {
                "$".to_owned()
            } else {
                // Display leaves dots in map keys unescaped: `values.a.b` can be ambiguous.
                error.path().to_string()
            };
            ToolErrorInfo::new(
                hwpforge_foundation::diagnostics::OpsCode::InvalidParams,
                format!("{path}: {}", error.inner()),
                "Check the tool arguments against its input schema.",
            )
        });
        Ok(Self(request))
    }
}

// A wrapper must share the request's identity and reference policy as well as
// its schema, or `$defs` can silently acquire a second, incompatible type.
impl<T: JsonSchema> JsonSchema for CheckedParams<T> {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        T::schema_name()
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        T::schema_id()
    }

    fn inline_schema() -> bool {
        T::inline_schema()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        T::json_schema(generator)
    }
}

// ── MCP Request Types ────────────────────────────────────────────────────────

/// Request parameters for `hwpforge_convert`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ConvertRequest {
    /// Markdown file path or inline content.
    pub markdown: String,
    /// Whether `markdown` is a file path (true) or inline content (false). Default: true.
    #[serde(default = "default_true")]
    pub is_file: bool,
    /// Output HWPX file path. Must end with `.hwpx`.
    pub output_path: String,
    /// Style preset name. Default: "default".
    #[serde(default = "default_preset")]
    pub preset: String,
}

/// Request parameters for explicit DOCX conversion.
#[derive(Debug, Deserialize, JsonSchema)]
struct ConvertDocxRequest {
    /// Path to the DOCX file to import.
    file_path: String,
    /// Output HWPX file path. Must end with `.hwpx`.
    output_path: String,
}

/// Request parameters for `hwpforge_inspect`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct InspectRequest {
    /// Path to the HWPX file to inspect.
    pub file_path: String,
    /// Reserved for future use. When true, will include style details. Currently ignored.
    #[serde(default)]
    pub styles: bool,
}

/// Request parameters for `hwpforge_to_json`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ToJsonRequest {
    /// Path to the HWPX file to export.
    pub file_path: String,
    /// Extract only a specific section (0-based index). Omit for full document.
    #[serde(default)]
    pub section: Option<usize>,
    /// Output JSON file path. If omitted, returns JSON inline.
    #[serde(default)]
    pub output_path: Option<String>,
}

/// Request parameters for `hwpforge_from_json`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct FromJsonRequest {
    /// JSON string matching the ExportedDocument schema.
    /// Use hwpforge_to_json output as a reference for the structure.
    pub structure: String,
    /// Output HWPX file path. Must end with `.hwpx`.
    pub output_path: String,
}

/// Request parameters for `hwpforge_patch`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct PatchRequest {
    /// Path to the base HWPX file.
    pub base_path: String,
    /// Section index to replace (0-based).
    pub section: usize,
    /// Path to the JSON file containing the replacement section.
    pub section_json_path: String,
    /// Output HWPX file path.
    pub output_path: String,
}

/// Request parameters for `hwpforge_fields`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct FieldsRequest {
    /// Path to the HWPX file to inspect.
    pub file_path: String,
}

/// Request parameters for `hwpforge_outline`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct OutlineRequest {
    /// Path to the HWPX file to map.
    pub file_path: String,
}

/// Request parameters for `hwpforge_delete_para`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeleteParaRequest {
    /// Path to the HWPX file to edit.
    pub file_path: String,
    /// Section index.
    pub section: usize,
    /// Top-level paragraph indices to delete (all-or-nothing).
    pub indices: Vec<usize>,
    /// Output HWPX file path.
    pub output_path: String,
}

/// Request parameters for `hwpforge_insert_para`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct InsertParaRequest {
    /// Path to the HWPX file to edit.
    pub file_path: String,
    /// Section index.
    pub section: usize,
    /// Anchor paragraph index (the new paragraph inherits its shape).
    pub anchor: usize,
    /// Insert before the anchor instead of after.
    #[serde(default)]
    pub before: bool,
    /// Plain text of the new paragraph (single line). Provide exactly one of
    /// `text` or `texts`.
    #[serde(default)]
    pub text: Option<String>,
    /// Plain texts of a contiguous block of new paragraphs (one single-line
    /// entry per paragraph, inserted in order in one verified edit). Provide
    /// exactly one of `text` or `texts`.
    #[serde(default)]
    pub texts: Option<Vec<String>>,
    /// Output HWPX file path.
    pub output_path: String,
}

/// Request parameters for `hwpforge_diff`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct DiffRequest {
    /// Path to the base HWPX file.
    pub base_path: String,
    /// Path to the revised HWPX file.
    pub revised_path: String,
    /// Optional path for the full pretty-printed JSON report. Required when
    /// the report exceeds the 1 MB inline ceiling.
    #[serde(default)]
    pub output_path: Option<String>,
}

/// Request parameters for `hwpforge_read`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReadRequest {
    /// Path to the HWPX file to read.
    pub file_path: String,
    /// Section index to read paragraphs from (exactly one of
    /// section/table/field).
    #[serde(default)]
    pub section: Option<usize>,
    /// Inclusive paragraph range "A..B" or a single "N" (requires section).
    #[serde(default)]
    pub paras: Option<String>,
    /// Table ordinal to read as a grid text matrix.
    #[serde(default)]
    pub table: Option<usize>,
    /// Field name to read.
    #[serde(default)]
    pub field: Option<String>,
}

/// Request parameters for `hwpforge_fill`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct FillRequest {
    /// Path to the HWPX file to fill.
    pub file_path: String,
    /// Field name → value map. All values are validated before anything is
    /// written (all-or-nothing). Use hwpforge_fields to discover names.
    pub values: std::collections::BTreeMap<String, String>,
    /// Output HWPX file path. Must end with `.hwpx`.
    pub output_path: String,
}

/// Request parameters for `hwpforge_stamp_plan`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct StampPlanRequest {
    /// Path to the HWPX file to inspect for placeholder candidates.
    pub file_path: String,
}

/// Request parameters for `hwpforge_stamp`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct StampRequest {
    /// Path to the HWPX file to stamp.
    pub file_path: String,
    /// Approved text specs: one per candidate from hwpforge_stamp_plan.
    /// Copy the candidate object unchanged — `section`, `path`, `span` and
    /// `marker` are its identity and are re-verified against the document —
    /// and add `action` ({"field":{"name":"…"}} or "ignore"). Every
    /// unguarded candidate must be covered (all-or-nothing).
    /// Omitted text hints default to the field name; the original marker stays
    /// as content. Hint CR/LF runs and adjacent ASCII spaces become one space.
    #[serde(default)]
    pub specs: Vec<ops::StampSpec>,
    /// Approved cell specs (class-B, from hwpforge_stamp_plan `cells`).
    /// Build each one from the candidate's `table` and `at` plus `action`;
    /// optionally add `label` {at, text} to re-claim one of the candidate's
    /// labels. No other candidate field is accepted here. Field actions
    /// REQUIRE a non-blank hint; presence of any cell spec requires
    /// `source_sha256`.
    #[serde(default)]
    pub cells: Vec<ops::CellStampSpec>,
    /// SHA-256 of the input from hwpforge_stamp_plan — mandatory with
    /// `cells` (drift pinning); selects the v2 pipeline when present.
    pub source_sha256: Option<String>,
    /// Output HWPX file path. Must end with `.hwpx`.
    pub output_path: String,
    /// Manifest JSON path (default: `<output>.manifest.json`).
    pub manifest_path: Option<String>,
}

/// Request parameters for `hwpforge_set_cell`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetCellRequest {
    /// Path to the HWPX file to edit.
    pub file_path: String,
    /// Cell edits: each spec addresses a table by ordinal (to-json export
    /// order) plus one of `at` {row,col} (covered positions resolve to their
    /// merge anchor), `right_of` LABEL, or `below` LABEL (normalized exact
    /// match). `text` "" clears the cell. All-or-nothing.
    pub specs: Vec<ops::CellSpec>,
    /// Output HWPX file path. Must end with `.hwpx`.
    pub output_path: String,
}

/// Request parameters for `hwpforge_validate`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ValidateRequest {
    /// Path to the HWPX file to validate.
    pub file_path: String,
}

/// Request parameters for `hwpforge_restyle`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RestyleRequest {
    /// Path to the source HWPX file.
    pub file_path: String,
    /// Style preset name to apply. Use hwpforge_templates to see available presets.
    pub preset: String,
    /// Output HWPX file path. Must end with `.hwpx`.
    pub output_path: String,
}

/// Request parameters for `hwpforge_templates`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct TemplatesRequest {
    /// Filter by preset name. Omit to list all presets.
    #[serde(default)]
    pub name: Option<String>,
}

/// Request parameters for `hwpforge_to_md`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ToMdRequest {
    /// Path to the HWPX file to convert.
    pub file_path: String,
    /// Output directory for the generated Markdown and image files.
    /// Defaults to the same directory as the input file.
    #[serde(default)]
    pub output_dir: Option<String>,
}

fn default_true() -> bool {
    true
}

fn default_preset() -> String {
    "default".to_string()
}

// ── Helper ───────────────────────────────────────────────────────────────────

/// Convert a `ToolErrorInfo` into an MCP error response (non-fatal, returns content).
fn tool_error_response(err: ToolErrorInfo) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(err.to_json_string())])
}

/// The `next` steps for a successful `hwpforge_to_json` export.
///
/// The two exports have different follow-ups: `hwpforge_patch` consumes one
/// section's `ExportedSection` and replaces that section in the base package
/// (so it keeps the base's images; changed text removes Preview and warns), while a
/// whole-document export is an `ExportedDocument` that only
/// `hwpforge_from_json` accepts — and that rebuild starts from JSON alone,
/// so image binaries do not survive it. Pointing a full export at
/// `hwpforge_patch` costs the caller a round trip on a schema mismatch, so
/// the branch is on `section_only`.
fn to_json_next(data: &to_json::ToJsonData) -> Vec<String> {
    let mut next = if data.section_only {
        vec![
            "Edit the JSON and use hwpforge_patch to apply changes".to_string(),
            "Use hwpforge_inspect to understand structure first".to_string(),
        ]
    } else {
        vec![
            "Edit the JSON and use hwpforge_from_json to rebuild the whole document".to_string(),
            "hwpforge_patch takes one section's JSON, not this full export — re-export with the \
             section parameter to patch instead of rebuild"
                .to_string(),
            "Rebuilding from JSON alone drops image binaries; the section + hwpforge_patch route \
             keeps them. Rebuilding does not inherit the original package's signature or encryption state"
                .to_string(),
        ]
    };
    if let Some(warning) = data.warnings.first() {
        next.insert(0, format!("Warning: {}", warning.message));
    }
    next
}

// ── Server ───────────────────────────────────────────────────────────────────

/// HwpForge MCP server.
///
/// Exposes document lifecycle tools: Create, Read, Update, Verify, Discover.
/// Also provides style template resources and workflow prompts.
/// All tools use the 3-layer output format: `{ data, summary, next }`.
#[derive(Clone)]
pub struct HwpForgeServer {
    #[allow(dead_code)] // Read by rmcp macro-generated code
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl HwpForgeServer {
    /// Create a new HwpForge MCP server with all tools registered.
    pub fn new() -> Self {
        Self { tool_router: Self::tool_router() }
    }

    /// Imports DOCX into a new HWPX file and reports conversion losses.
    #[tool(
        name = "hwpforge_convert_docx",
        description = "Import a DOCX file as HWPX for body editing. Provide file_path and a different output_path ending in .hwpx. Inspect warnings for omitted or approximated content; accept tracked changes before retrying a rejected document."
    )]
    async fn hwpforge_convert_docx(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<ConvertDocxRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || {
            convert_docx::run_convert_docx(&req.file_path, &req.output_path)
        })
        .await
        .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;
        match result {
            Ok(data) => {
                let mut summary = format!(
                    "Imported {} ({} bytes, {} sections, {} paragraphs)",
                    data.output_path, data.size_bytes, data.sections, data.paragraphs
                );
                if let Some(first) = data.warnings.first() {
                    summary.push_str(&format!(" — {} warning record(s): {}. Each context.count is the occurrence count (default 1).",
                        data.warnings.len(), first.message));
                }
                let output = ToolOutput::new(
                    &data,
                    summary,
                    vec![
                        "Review conversion warnings before editing",
                        "Use hwpforge_inspect to verify the output",
                        "Use hwpforge_to_json + hwpforge_patch to edit",
                    ],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(error) => Ok(tool_error_response(error)),
        }
    }

    /// Convert Markdown to a Korean HWPX document (KS X 6101 standard).
    /// Use when the user wants to create a .hwpx file from markdown content.
    /// Supports GFM tables, images, headings, and Korean typography.
    #[tool(
        name = "hwpforge_convert",
        description = "Convert Markdown to a Korean HWPX document (KS X 6101 standard). Supports GFM tables, images, headings, and Korean typography. Returns the output file path and document summary. The original package's signature or encryption state is not inherited when rebuilding from Markdown."
    )]
    async fn hwpforge_convert(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<ConvertRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || {
            convert::run_convert(&req.markdown, req.is_file, &req.output_path, &req.preset)
        })
        .await
        .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                // 임베드 제외 경고는 summary 에도 실어야 한다 — 에이전트가
                // summary 만 읽고 이미지 누락을 성공으로 오독하지 않도록
                let mut summary = format!(
                    "Generated {} ({} bytes, {} sections, {} paragraphs)",
                    data.output_path, data.size_bytes, data.sections, data.paragraphs,
                );
                if !data.warnings.is_empty() {
                    // warnings 채널은 이제 이미지 임베드 제외 + 인코드 경고
                    // (제목 표식 생략 등)가 섞인다 — 종류를 단정하는
                    // 문구는 note 경고를 이미지 문제로 오독시킨다.
                    summary.push_str(&format!(
                        " — {} warning(s): {}",
                        data.warnings.len(),
                        data.warnings
                            .iter()
                            .map(|w| w.message.as_str())
                            .collect::<Vec<_>>()
                            .join(" · "),
                    ));
                }
                let output = ToolOutput::new(
                    &data,
                    summary,
                    vec![
                        "Use hwpforge_inspect to verify the output",
                        "Use hwpforge_to_json + hwpforge_patch to edit",
                    ],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Inspect an HWPX document and return its structure summary.
    /// Use to understand document layout before editing.
    #[tool(
        name = "hwpforge_inspect",
        description = "Inspect an HWPX document structure. Returns section count, paragraph counts, tables, images, charts, headers, footers, page numbers per section, and any decode warnings. A count's prefix names its scope: unprefixed keys are top-level only, `all_*` counts objects anywhere in the section including captions but not master pages, and `deep_*` counts paragraphs recursing into table cells, text boxes, notes and memos. The scopes can disagree on documents with nested content."
    )]
    async fn hwpforge_inspect(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<InspectRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result =
            tokio::task::spawn_blocking(move || inspect::run_inspect(&req.file_path, req.styles))
                .await
                .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let output = ToolOutput::new(
                    &data,
                    format!(
                        "{} sections, {} paragraphs, {} tables, {} images, {} charts",
                        data.sections,
                        data.total_paragraphs,
                        data.total_tables,
                        data.total_images,
                        data.total_charts,
                    ),
                    vec![
                        "Use hwpforge_outline for the navigation map (headings/tables/fields/bookmarks)",
                        "Use hwpforge_to_json to export for editing",
                        "Use hwpforge_convert to create new documents",
                    ],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Export an HWPX document to JSON for AI-driven editing.
    /// Use `section` parameter to extract a single section (token-efficient).
    #[tool(
        name = "hwpforge_to_json",
        description = "Export HWPX to JSON for editing. Use section parameter (0-based) to extract a single section for token efficiency. Returns JSON inline while the serialized response stays under 1 MB — the document JSON is escaped into a string field, so the effective document-JSON limit is content-dependent and below 1 MB (typically ~750-800 KB); larger exports are rejected with OUTPUT_TOO_LARGE — or writes to file with output_path."
    )]
    async fn hwpforge_to_json(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<ToJsonRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || {
            to_json::run_to_json(&req.file_path, req.section, req.output_path.as_deref())
        })
        .await
        .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let summary = if let Some(ref path) = data.output_path {
                    format!(
                        "Exported to {} ({} bytes{})",
                        path,
                        data.size_bytes,
                        if data.section_only { ", section only" } else { "" }
                    )
                } else {
                    format!(
                        "Exported JSON ({} bytes{})",
                        data.size_bytes,
                        if data.section_only { ", section only" } else { "" }
                    )
                };
                let summary = if data.warnings.is_empty() {
                    summary
                } else {
                    format!("{summary}, {} warning(s)", data.warnings.len())
                };
                let output = ToolOutput { data: &data, summary, next: to_json_next(&data) };
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Create an HWPX document directly from a JSON structure.
    /// Use when building documents programmatically without Markdown.
    #[tool(
        name = "hwpforge_from_json",
        description = "Create an HWPX document directly from a JSON structure (ExportedDocument schema). The original package's signature or encryption state is not inherited. Use when building documents programmatically without Markdown. Get the schema from hwpforge_to_json output. For large documents, prefer hwpforge_to_json + hwpforge_patch workflow with file paths instead of inline JSON."
    )]
    async fn hwpforge_from_json(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<FromJsonRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || {
            from_json::run_from_json(&req.structure, &req.output_path)
        })
        .await
        .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let output = ToolOutput::new(
                    &data,
                    format!(
                        "Created {} ({} bytes, {} sections, {} paragraphs)",
                        data.output_path, data.size_bytes, data.sections, data.paragraphs,
                    ),
                    vec![
                        "Use hwpforge_inspect to verify the output",
                        "Use hwpforge_to_json + hwpforge_patch to edit",
                        "Note: images are NOT preserved in JSON round-trip; use hwpforge_patch with base_path to keep images. Rebuilding does not inherit the original package's signature or encryption state",
                    ],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Replace a section in an existing HWPX file with edited JSON.
    /// Preserves images, styles, and binary content from the base file.
    #[tool(
        name = "hwpforge_patch",
        description = "Replace a section in an existing HWPX file with edited JSON data. Preserves images and styles from the base file. Use after hwpforge_to_json for surgical edits. Text-only: the edited JSON must keep the section's paragraph structure — a replacement whose semantic text slots differ in count or path is refused. Source-preserving patch and fill, and set-cell when it takes the source-preserving path, keep a header that differs only by older Hancom direct paragraph-measure or tab definitions byte-for-byte instead of rewriting the whole document; decoding may still report PARAGRAPH_MEASURE_NORMALIZED and CONTENT_LOST without the output losing that content. When definition renumbering or another header difference forces a whole-document rewrite that would lose unread content, patch and fill refuse with ENCODE_SEMANTIC_LOSS and produce no output. A patch that leaves the text unchanged is refused in this case too. A patch from older JSON without format_version rewrites the whole document; if the input holds content the reader could not carry (such as CONTENT_LOST), it is refused with ENCODE_SEMANTIC_LOSS and produces no output. Re-export the section and patch again. Add or remove paragraphs with hwpforge_insert_para / hwpforge_delete_para, change table cells with hwpforge_set_cell, and rebuild a restructured document with hwpforge_from_json."
    )]
    async fn hwpforge_patch(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<PatchRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || {
            patch::run_patch(&req.base_path, req.section, &req.section_json_path, &req.output_path)
        })
        .await
        .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let output = ToolOutput::new(
                    &data,
                    format!(
                        "Patched section {} → {} ({} bytes, {} sections)",
                        data.patched_section, data.output_path, data.size_bytes, data.sections,
                    ),
                    vec!["Use hwpforge_diff (base vs output) to verify only the intended text changed"],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Document navigation map: headings, tables, fields, bookmarks.
    #[tool(
        name = "hwpforge_outline",
        description = "Show the document navigation map for an HWPX file: headings (level + text), tables (ordinal + logical grid dims + addressable), named click-here fields, and bookmarks. Name anchors are the primary keys; {section, para} locators are secondary and go stale after structural edits. Fetch this once before targeted reads or edits."
    )]
    async fn hwpforge_outline(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<OutlineRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || outline::run_outline(&req.file_path))
            .await
            .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let output = ToolOutput::new(
                    &data,
                    format!(
                        "{} heading(s), {} table(s), {} field(s), {} bookmark(s)",
                        data.outline.headings.len(),
                        data.outline.tables.len(),
                        data.outline.fields.len(),
                        data.outline.bookmarks.len(),
                    ),
                    vec![
                        "Use hwpforge_fields + hwpforge_fill for named fields",
                        "Use hwpforge_set_cell with a table ordinal + addr to fill cells",
                        "Use hwpforge_to_json to export for structural editing",
                    ],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Diff two HWPX files: verify what an edit actually changed.
    #[tool(
        name = "hwpforge_diff",
        description = "Compare two HWPX files. semantic channel = decoded Core structure classified into field values, table-cell text {table,row,col}, paragraph text {section,para}, structure counts, and a capped unclassified remainder; package channel = ZIP entries compared by bytes. Run after hwpforge_fill / hwpforge_set_cell / hwpforge_stamp / hwpforge_patch to confirm only the intended delta landed. Wire content inside a changed entry (e.g. layout caches) is not itemized — the report states its comparison levels explicitly."
    )]
    async fn hwpforge_diff(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<DiffRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || {
            diff::run_diff(&req.base_path, &req.revised_path, req.output_path.as_deref())
        })
        .await
        .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let summary = data.summary.clone();
                let output = ToolOutput::new(
                    &data,
                    summary,
                    vec![
                        "If unexpected changes appear, re-apply the edit from the pristine base",
                        "Use hwpforge_read to inspect a reported location in detail",
                    ],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Delete top-level paragraphs (structural edit).
    #[tool(
        name = "hwpforge_delete_para",
        description = "Delete top-level body paragraphs by index, all-or-nothing, keeping unrelated content. Admission-approved deletion updates affected layout caches. Fail-closed: refuses a paragraph carrying a reference (bookmark/cross-ref/footnote/…), a hard page/column break, the section properties (the first paragraph), or that would empty the section. Delete can also remove verified plain or empty top-level body paragraphs from Hancom-saved HWPX. Indexes refer to positions in the input. The source-preserving path accepts one paragraph per request and removes only that paragraph, preserving surviving line caches, table heights, IDs and unrelated part payloads. It removes Preview and its connections with PREVIEW_REMOVED. Source-preserving deletion refuses documents whose surviving line layout caches cannot be proven safe under position-dependent line widths. A header that differs only by older Hancom direct paragraph-measure or tab definitions does not block this path; the header stays byte-for-byte, and decoding may still report PARAGRAPH_MEASURE_NORMALIZED. Saving again in Hancom rebuilds the preview. After the no-change round-trip comparison or ZIP carry check fails, a refused source-preserving deletion returns the reached paragraph/request rule code (section or paragraph out of range, duplicate target, reference, protected field, page/column break, empty section, or section-properties paragraph). Other refusals keep the admission code (INPUT_NOT_ROUNDTRIP_SAFE, INPUT_ENTRIES_NOT_CARRIED, or its codec code) and append '; source-preserving deletion: <reason>' to the message. Document or section limits can be found first, so even a page-break paragraph can yield either a rule code or an admission code depending on the document. Other paragraphs are not guaranteed to fail for the same reason. Failure produces no output; CLI exit is 2 for protected fields and 1 for other deletion refusals. Refusals with an appended reason use one deletion-specific hint without the preview suffix. CONTENT_LOST reports information not represented by the input decode. Source-preserving delete succeeds only after separately proving that information survives in the output and does not affect the deletion decision; the original decode warnings remain. This applies only to some losses whose information remains in the source XML (such as per-language character values); this does not generally permit CONTENT_LOST inputs, and unverifiable preservation is refused under the deletion contract above. Input-loss refusals for whole-document re-encoding edits remain in force. Verify the result with hwpforge_diff."
    )]
    async fn hwpforge_delete_para(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<DeleteParaRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || {
            structural::run_delete_para(&req.file_path, req.section, &req.indices, &req.output_path)
        })
        .await
        .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let output = ToolOutput::new(
                    &data,
                    data.change.clone(),
                    vec!["Verify with hwpforge_diff (base vs output) — expect only the removed paragraphs"],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Insert a new paragraph relative to an anchor (structural edit).
    #[tool(
        name = "hwpforge_insert_para",
        description = "Insert new top-level paragraphs before or after an anchor paragraph, keeping unrelated content and updating affected layout caches on admission-approved input: text for one paragraph, or texts for a contiguous block inserted in order in one verified edit. Each new paragraph inherits the anchor's paragraph and character shape (no style is invented); every entry is a single line of plain text. Insert-before the section's first paragraph is refused. When only the no-change round-trip comparison or the ZIP carry check fails, insertion splices only the new paragraphs into the original section XML. Existing paragraphs (line caches, table heights, IDs), the header and unrelated part payloads stay byte-for-byte, and the new paragraphs carry no line layout cache, so to-pdf skips them (PARAGRAPH_SKIPPED) until the file is saved again in Hancom. Preview and its connections are removed with PREVIEW_REMOVED. The path refuses numbered, bulleted or outline anchors, an anchor whose first run holds an inline character style the reader could not carry, and documents whose existing line caches cannot be proven safe under position-dependent line widths. Out-of-range sections or paragraphs, insertion inside a field range and insertion before the section-properties paragraph return their rule codes unless a document or section limit is found first. Other refusals keep the admission code and append '; source-preserving insertion: <reason>'. Failure produces no output; refusals with an appended reason use one insertion-specific hint without the preview suffix. Verify with hwpforge_diff."
    )]
    async fn hwpforge_insert_para(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<InsertParaRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || {
            structural::run_insert_para(
                &req.file_path,
                req.section,
                req.anchor,
                req.before,
                req.text.as_deref(),
                req.texts.as_deref(),
                &req.output_path,
            )
        })
        .await
        .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let output = ToolOutput::new(
                    &data,
                    data.change.clone(),
                    vec!["Verify with hwpforge_diff (base vs output) — expect only the added paragraph"],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Targeted text read: paragraph range, table grid, or field by name.
    #[tool(
        name = "hwpforge_read",
        description = "Read a targeted text projection without exporting the whole document. Exactly one target: section (paragraph range via optional paras \"A..B\") for text with outline/list kinds; table (ordinal) for the logical grid text matrix (merged regions appear once at their anchor with spans); field (name) for a named click-here field. Embedded tables, images and controls surface as explicit markers; content the document model does not carry is left out, and dropped form objects, for example, are listed in warnings. Read-only: to change what you read, use hwpforge_fill / hwpforge_set_cell / hwpforge_patch."
    )]
    async fn hwpforge_read(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<ReadRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || {
            read::run_read(
                &req.file_path,
                req.section,
                req.paras.as_deref(),
                req.table,
                req.field.as_deref(),
            )
        })
        .await
        .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let summary = data.summary();
                let output = ToolOutput::new(
                    &data,
                    summary,
                    vec![
                        "Use hwpforge_fill to fill named fields",
                        "Use hwpforge_set_cell to fill table cells by addr",
                        "Use hwpforge_to_json + hwpforge_patch for text edits beyond fields/cells",
                    ],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// List named click-here fields (누름틀) for fill discoverability.
    #[tool(
        name = "hwpforge_fields",
        description = "List named click-here fields (누름틀) in an HWPX document: name, hint, current value, and whether each is fillable. Use before hwpforge_fill to discover field names."
    )]
    async fn hwpforge_fields(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<FieldsRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || fields::run_fields(&req.file_path))
            .await
            .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let output = ToolOutput::new(
                    &data,
                    format!("{} field(s), {} fillable", data.fields.len(), data.fillable_count),
                    vec!["Use hwpforge_fill with values {name: value} to fill fields"],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Fill named click-here fields (누름틀) with values — delta edit that
    /// Fill named click-here fields. See the shared preview guidance in the tool description.
    #[tool(
        name = "hwpforge_fill",
        description = format!("Fill named click-here fields by name→value map. {} Source-preserving patch and fill, and set-cell when it takes the source-preserving path, keep a header that differs only by older Hancom direct paragraph-measure or tab definitions byte-for-byte instead of rewriting the whole document; decoding may still report PARAGRAPH_MEASURE_NORMALIZED and CONTENT_LOST without the output losing that content. When definition renumbering or another header difference forces a whole-document rewrite that would lose unread content, patch and fill refuse with ENCODE_SEMANTIC_LOSS and produce no output. A patch that leaves the text unchanged is refused in this case too. All values are validated before writing. Use hwpforge_fields to discover names.", crate::PREVIEW_EDIT_NOTICE)
    )]
    async fn hwpforge_fill(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<FillRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || {
            fill::run_fill(&req.file_path, &req.values, &req.output_path)
        })
        .await
        .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let output = ToolOutput::new(
                    &data,
                    format!(
                        "Filled {} field(s) → {} ({} bytes)",
                        data.filled.len(),
                        data.output_path,
                        data.size_bytes,
                    ),
                    vec!["Use hwpforge_diff (base vs output) to verify only the intended fields changed"],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Discover prose placeholder candidates for template stamping.
    #[tool(
        name = "hwpforge_stamp_plan",
        description = "Discover class-A placeholder candidates (checkbox/paren-blank/date-blank/standalone-@/seal tokens) in an HWPX for template stamping. Author one spec per candidate (field name or ignore) and pass them to hwpforge_stamp. Guarded candidates (instruction context) are never auto-applied. Candidate discovery does not guarantee stamping will succeed. Markers inside grouped objects, memos, field annotations and master pages are excluded."
    )]
    async fn hwpforge_stamp_plan(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<StampPlanRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || stamp::run_stamp_plan(&req.file_path))
            .await
            .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let output = ToolOutput::new(
                    &data,
                    format!(
                        "{} text + {} cell stamp candidate(s) found",
                        data.candidates.len(),
                        data.cells.len()
                    ),
                    vec![
                        "Author one text spec per candidate: copy the candidate object unchanged (section, path, span, marker) and add action: {\"field\":{\"name\":\"…\"}} or \"ignore\"",
                        "Author one cell spec per cells entry: take its table and at, add action ({\"field\":{\"name\":\"…\",\"hint\":\"…\"}} with a non-blank hint, or \"ignore\"), and pass the plan's source_sha256 — a cell spec rejects any other candidate field",
                        "Then call hwpforge_stamp with the full spec list (all-or-nothing)",
                    ],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Promote placeholders to named click-here fields (stamping).
    #[tool(
        name = "hwpforge_stamp",
        description = "Promote prose placeholders to named click-here fields (누름틀) using the approved spec list from hwpforge_stamp_plan. All-or-nothing; writes the stamped HWPX and a manifest. Hancom-saved documents can be stamped when their source can be edited safely: body bytes outside the edits and the header stay unchanged. Line layout records for changed and affected following paragraphs, and existing Preview, are removed (PREVIEW_REMOVED). If source editing is unsafe, the existing admission checks and whole-document re-encoding are used; if those also fail, both reasons are reported. Unproven preservation of unread content, stored page numbers or formula values that could become stale, and markers inside highlights can cause refusal. If every candidate is ignore, the original bytes are returned. Omitted prose hints default to the field name; the original marker stays as content. Hint CR/LF runs and adjacent ASCII spaces become one space. Cell hints are required; suggested_hint uses the normalized label. The output is immediately usable with hwpforge_fields/hwpforge_fill."
    )]
    async fn hwpforge_stamp(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<StampRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || {
            stamp::run_stamp(
                &req.file_path,
                &req.specs,
                &req.cells,
                req.source_sha256.as_deref(),
                &req.output_path,
                req.manifest_path.as_deref(),
            )
        })
        .await
        .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let output = ToolOutput::new(
                    &data,
                    format!(
                        "Stamped {} text + {} cell field(s) (ignored {}, guarded-skipped {}) → {}",
                        data.stamped.len(),
                        data.stamped_cells.len(),
                        data.ignored,
                        data.skipped_guarded,
                        data.output_path,
                    ),
                    vec![
                        "Use hwpforge_fields to list the stamped fields",
                        "Fill them with hwpforge_fill (name→value map)",
                        "Verify with hwpforge_diff (base vs output): expect added fields + marker text changes only",
                    ],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Edit table cells by logical grid address.
    #[tool(
        name = "hwpforge_set_cell",
        description = "Edit table cells by logical grid address in an HWPX file. Address a cell with a table ordinal (to-json export order) plus at {row,col} (covered positions resolve to their merge anchor), right_of LABEL, or below LABEL (normalized exact match). Empty text clears the cell. All-or-nothing. If every requested cell is in a direct body table with one paragraph and one Text run (including an empty run), and its source location and header can be preserved, only its text slot is changed; paragraph/table properties and source outside the slot are preserved. Source-preserving patch and fill, and set-cell when it takes the source-preserving path, keep a header that differs only by older Hancom direct paragraph-measure or tab definitions byte-for-byte instead of rewriting the whole document; decoding may still report PARAGRAPH_MEASURE_NORMALIZED and CONTENT_LOST without the output losing that content. Changed values remove existing Preview and its connections with PREVIEW_REMOVED; unchanged values return the original bytes. If any cell is outside this subset or its text cannot be spliced, the whole batch uses re-encoding with the existing round-trip and package-preservation admission checks, which can refuse Hancom-saved documents carrying Preview/* or META-INF/container.rdf. Cells containing tables/images/controls are rejected. Address errors and verification failures return errors. For other text edits, use hwpforge_to_json + hwpforge_patch; for click-here fields, use hwpforge_fill."
    )]
    async fn hwpforge_set_cell(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<SetCellRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || {
            set_cell::run_set_cell(&req.file_path, &req.specs, &req.output_path)
        })
        .await
        .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let covered = data
                    .cells
                    .iter()
                    .filter(|c| {
                        c.resolution == hwpforge_smithy_hwpx::CellResolution::CoveredToAnchor
                    })
                    .count();
                let output = ToolOutput::new(
                    &data,
                    format!(
                        "Set {} cell(s) ({} resolved to merge anchors) → {}",
                        data.cells.len(),
                        covered,
                        data.output_path,
                    ),
                    vec![
                        "Each result reports requested/anchor/resolution — covered coordinates were redirected to their merge anchor",
                        "Verify with hwpforge_diff (base vs output) — cell changes are reported by {table,row,col}",
                    ],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Validate an HWPX file structure and integrity.
    /// Returns validation status and any issues found.
    #[tool(
        name = "hwpforge_validate",
        description = "Validate an HWPX file structure and integrity. Returns validation status, section/paragraph counts, any issues found, and any decode warnings (present whether or not the document validated). A file that cannot even be decoded (wrong format, corrupt package — for example a .hwp file) is reported as a DECODE_FAILED error, not as an invalid document. Use to verify files before editing or after generation."
    )]
    async fn hwpforge_validate(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<ValidateRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || validate::run_validate(&req.file_path))
            .await
            .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let summary = if data.valid {
                    format!(
                        "Valid HWPX: {} sections, {} paragraphs",
                        data.sections, data.paragraphs
                    )
                } else {
                    format!("Invalid HWPX: {} issues found", data.issues.len())
                };
                let next = if data.valid {
                    vec!["Use hwpforge_to_json to export for editing"]
                } else {
                    vec![
                        "Fix the issues and re-validate",
                        "Use hwpforge_convert to create a new valid document",
                    ]
                };
                let output = ToolOutput::new(&data, summary, next);
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Apply a different style template (preset) to an existing HWPX document.
    /// Replaces fonts and styles while preserving document content.
    #[tool(
        name = "hwpforge_restyle",
        description = "Apply a different style template (preset) to an existing HWPX document. Replaces fonts and paragraph styles while preserving document content and structure. Use hwpforge_templates to discover available presets."
    )]
    async fn hwpforge_restyle(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<RestyleRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || {
            restyle::run_restyle(&req.file_path, &req.preset, &req.output_path)
        })
        .await
        .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let output = ToolOutput::new(
                    &data,
                    format!(
                        "Restyled with '{}' → {} ({} bytes, {} sections)",
                        data.applied_preset, data.output_path, data.size_bytes, data.sections,
                    ),
                    vec![
                        "Use hwpforge_inspect to verify the output",
                        "Use hwpforge_validate to check integrity",
                    ],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// List available style presets for document generation.
    /// Call this before hwpforge_convert to discover formatting options.
    #[tool(
        name = "hwpforge_templates",
        description = "List available style presets (templates) for HWPX document generation. Returns preset names, descriptions, fonts, and page sizes. Call before hwpforge_convert to choose a preset."
    )]
    async fn hwpforge_templates(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<TemplatesRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result =
            tokio::task::spawn_blocking(move || templates::run_templates(req.name.as_deref()))
                .await
                .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let names: Vec<&str> = data.templates.iter().map(|t| t.name.as_str()).collect();
                let output = ToolOutput::new(
                    &data,
                    format!("Available presets: {}", names.join(", ")),
                    vec![
                        "Set preset parameter in hwpforge_convert",
                        "Use hwpforge_restyle to change existing document styles",
                    ],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }

    /// Convert an HWPX document to Markdown with extracted images.
    /// Use to read or review HWPX content, or to convert for further editing.
    #[tool(
        name = "hwpforge_to_md",
        description = "Convert an HWPX document to Markdown. Extracts text, headings, tables, and images from the HWPX file. Returns the path to the generated Markdown file and any extracted image files."
    )]
    async fn hwpforge_to_md(
        &self,
        Parameters(CheckedParams(req)): Parameters<CheckedParams<ToMdRequest>>,
    ) -> Result<CallToolResult, McpError> {
        let req = match req {
            Ok(req) => req,
            Err(error) => return Ok(tool_error_response(error)),
        };
        let result = tokio::task::spawn_blocking(move || {
            to_md::run_to_md(&req.file_path, req.output_dir.as_deref())
        })
        .await
        .map_err(|e| McpError::internal_error(format!("Task join error: {e}"), None))?;

        match result {
            Ok(data) => {
                let summary = if data.image_count > 0 {
                    format!(
                        "Converted to {} ({} bytes, {} images extracted)",
                        data.markdown_path, data.size_bytes, data.image_count,
                    )
                } else {
                    format!("Converted to {} ({} bytes)", data.markdown_path, data.size_bytes,)
                };
                let output = ToolOutput::new(
                    &data,
                    summary,
                    vec![
                        "Edit the Markdown and use hwpforge_convert to create a new HWPX",
                        "Use hwpforge_inspect to review the original document structure",
                    ],
                );
                Ok(CallToolResult::success(vec![ContentBlock::text(output.to_json_string())]))
            }
            Err(err) => Ok(tool_error_response(err)),
        }
    }
}

/// The title the server reports in `initialize`. It carries the same forge
/// name ("Vise") as the crate description and the npm README, so a client
/// shows the server under the name the docs use (`branding/BRANDING.md`).
const SERVER_TITLE: &str = "Vise — HwpForge MCP Server";

#[tool_handler]
impl ServerHandler for HwpForgeServer {
    fn get_info(&self) -> InitializeResult {
        InitializeResult::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_prompts()
                .build(),
        )
        .with_protocol_version(ProtocolVersion::LATEST)
        .with_server_info(
            Implementation::new("hwpforge-mcp", env!("CARGO_PKG_VERSION"))
                .with_title(SERVER_TITLE)
                .with_description(
                    "AI-first Korean HWPX document generation and editing tools. \
                     본 제품은 한컴의 HWP 문서 파일(.hwp) 공개 문서를 참고하여 개발하였습니다.",
                )
                .with_website_url("https://github.com/ai-screams/HwpForge"),
        )
        .with_instructions(
            "HwpForge MCP server for Korean HWPX document generation and editing. \
             Converts Markdown to HWPX, inspects document structure, and supports \
             JSON round-trip editing. Use hwpforge_templates to discover available \
             style templates before creating documents. Resources provide style template \
             details. Prompts guide document creation workflows.",
        )
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        resources::list_resources()
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        // rmcp 3.x MRTR(SEP-2322): 핸들러는 outcome enum 을 반환한다 —
        // 우리는 항상 완결 응답이므로 Complete 로 승격 (From impl).
        resources::read_resource(&request.uri).map(Into::into)
    }

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, McpError> {
        prompts::list_prompts()
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, McpError> {
        // rmcp 3.x MRTR(SEP-2322): 항상 완결 응답 — Complete 로 승격.
        prompts::get_prompt(&request.name, request.arguments.as_ref()).map(Into::into)
    }
}

#[cfg(test)]
mod server_info_tests {
    use super::*;

    /// The reported title and the published crate description name the
    /// server the same way. 이것을 실패시키는 것: 제목을 옛 "HwpForge MCP Server"
    /// 로 되돌리거나, Cargo.toml description 의 이름만 바꾸는 것.
    #[test]
    fn the_reported_title_uses_the_crate_description_name() {
        let alias = env!("CARGO_PKG_DESCRIPTION")
            .split(" — ")
            .next()
            .expect("description starts with the forge name");
        let info = HwpForgeServer::new().get_info();
        let title = info.server_info.title.expect("server reports a title");
        assert_eq!(alias, "Vise");
        assert!(title.starts_with(&format!("{alias} — ")), "{title}");
    }
}

#[cfg(test)]
mod next_step_tests {
    //! [`to_json_next`] is the one `next` list that branches on the data it
    //! describes, so it is built here rather than inline in the handler and
    //! checked directly.

    use super::*;
    use crate::output::ToolWarningInfo;

    fn data(section_only: bool, warnings: Vec<ToolWarningInfo>) -> to_json::ToJsonData {
        to_json::ToJsonData {
            output_path: None,
            size_bytes: 10,
            section_only,
            json_content: None,
            warnings,
        }
    }

    #[test]
    fn a_section_export_is_sent_to_patch() {
        let next = to_json_next(&data(true, vec![]));
        assert!(next.iter().any(|s| s.contains("hwpforge_patch")), "{next:?}");
        assert!(!next.iter().any(|s| s.contains("hwpforge_from_json")), "{next:?}");
    }

    #[test]
    fn a_full_document_export_is_sent_to_from_json() {
        let next = to_json_next(&data(false, vec![]));
        assert!(next.iter().any(|s| s.contains("hwpforge_from_json")), "{next:?}");
        // patch is still named — as the route that keeps images, reached by
        // re-exporting one section, not as the next step for this JSON.
        assert!(
            next.iter().any(|s| s.contains("section parameter") && s.contains("hwpforge_patch")),
            "{next:?}"
        );
        assert!(next.iter().any(|s| s.contains("image")), "{next:?}");
    }

    #[test]
    fn the_first_warning_stays_at_the_head_of_both_branches() {
        for section_only in [true, false] {
            let warning = ToolWarningInfo::new("LAYOUT_CACHE_DROPPED", "layout cache");
            let next = to_json_next(&data(section_only, vec![warning]));
            assert_eq!(next[0], "Warning: layout cache", "section_only={section_only}");
        }
    }
}

#[cfg(test)]
mod request_schema_tests {
    //! `StampRequest.{specs,cells}` and
    //! `SetCellRequest.specs` are `hwpforge::ops` re-exports of
    //! `smithy-hwpx`'s own serde types (see `ops::stamp` / `ops::edit` doc
    //! comments for why a re-export and not a mirror struct), so the
    //! published MCP tool input schema is still that crate's wire shape by
    //! a different name. These tests pin the JSON Schema *structurally*
    //! (`serde_json::Value` equality — key order is not part of what a JSON
    //! Schema consumer reads, and a byte comparison would couple the test to
    //! serde_json/schemars serialization order instead) so an upstream rename
    //! or reshape fails loudly here instead of silently changing the wire
    //! contract.
    //!
    //! These tests used to compare against
    //! `schemars::schema_for!(StampRequest)` directly — the schemars type's
    //! own raw output, complete with a top-level `title`/`description` for
    //! the wrapper type. But that is not what the server actually sends: the
    //! `#[tool(...)]` macro derives each tool's `inputSchema` via
    //! `rmcp::handler::server::common::schema_for_input`, which strips
    //! top-level `title`/`description` before caching it (see that
    //! function's doc in the `rmcp` crate — "the wrapper type name and doc,
    //! which are noise to the LLM"). The fixtures below were frozen from the
    //! `schema_for!` shape and never had those two keys removed, so the
    //! baseline this test locked was never the wire contract the client
    //! actually receives over `tools/list`. [`server_input_schema`] fixes
    //! that by asking the same [`ToolRouter`] the running server uses for its
    //! tool list — `HwpForgeServer::tool_router()` — for the tool's
    //! [`Tool::input_schema`] directly, so a mismatch here means the wire
    //! contract itself changed, not merely that `schema_for!`'s raw output
    //! did.

    use super::*;

    /// The `inputSchema` the server would actually publish for `tool_name`
    /// over `tools/list` — built the same way `HwpForgeServer::new` builds
    /// its own router, so this reads the live wire shape rather than
    /// reconstructing it by hand.
    fn server_input_schema(tool_name: &str) -> serde_json::Value {
        let tools = HwpForgeServer::tool_router().list_all();
        let tool = tools
            .into_iter()
            .find(|t| t.name.as_ref() == tool_name)
            .unwrap_or_else(|| panic!("tool `{tool_name}` not found in the router's tool list"));
        serde_json::Value::Object((*tool.input_schema).clone())
    }

    fn baseline(rel: &str) -> serde_json::Value {
        let text = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(rel),
        )
        .unwrap_or_else(|e| panic!("reading tests/data/{rel}: {e}"));
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("parsing tests/data/{rel}: {e}"))
    }

    // 이것을 실패시키는 것: StampAction golden 설명을 정리 전 문구로 되돌리기.
    #[test]
    fn stamp_request_schema_matches_baseline() {
        let actual = server_input_schema("hwpforge_stamp");
        assert_eq!(
            actual,
            baseline("stamp_request_schema.json"),
            "hwpforge_stamp's published input schema changed — if this is an \
             intentional, additive wire change, update \
             tests/data/stamp_request_schema.json; if it came from an \
             upstream smithy-hwpx rename, fix it in ops::stamp instead"
        );
    }

    #[test]
    fn set_cell_request_schema_matches_baseline() {
        let actual = server_input_schema("hwpforge_set_cell");
        assert_eq!(
            actual,
            baseline("set_cell_request_schema.json"),
            "hwpforge_set_cell's published input schema changed — if this is \
             an intentional, additive wire change, update \
             tests/data/set_cell_request_schema.json; if it came from an \
             upstream smithy-hwpx rename, fix it in ops::edit instead"
        );
    }
}

#[cfg(test)]
#[path = "param_tests.rs"]
pub(crate) mod param_tests;

#[cfg(test)]
#[path = "warning_tests.rs"]
mod warning_tests;
