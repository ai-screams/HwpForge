//! HwpForge CLI — AI-first document generation and editing.

const PREVIEW_EDIT_NOTICE: &str = "기존 한컴 미리보기가 있던 문서에서 patch·fill로 내용을 실제로 바꾸면 미리보기(Preview)를 지우고 PREVIEW_REMOVED 경고를 냅니다. 한컴에서 다시 저장하면 미리보기가 다시 만들어집니다. 머리글 정규화 등 문서 재인코드가 필요한 경우는 이 보장 밖입니다.";

mod analysis;
mod commands;
mod compat;
mod error;
mod input;

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

/// Markdown conversion mode.
#[derive(Clone, Debug, ValueEnum)]
pub enum MdMode {
    /// Style-aware conversion with images (default).
    Styled,
    /// Readable markdown without style information.
    Lossy,
    /// Machine-oriented view for checking what the preservation scope keeps;
    /// `convert` refuses it, round-trip edits go through to-json/from-json.
    Lossless,
}

/// AI-first CLI for Korean HWP/HWPX document generation.
#[derive(Parser)]
#[command(
    name = "hwpforge",
    version,
    about,
    after_help = "본 제품은 한컴의 HWP 문서 파일(.hwp) 공개 문서를 참고하여 개발하였습니다."
)]
struct Cli {
    /// Output in JSON format (machine-readable).
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Audit structural/semantic parity between HWP5 source and converted HWPX output.
    #[command(
        long_about = "Audit structural and semantic parity between an HWP5 source and a converted HWPX result.\n\nThis command compares parser-backed semantic metrics and recursive package analysis. It does not guarantee pixel-perfect visual or pagination parity; use the checklist in the report for follow-up visual verification."
    )]
    AuditHwp5 {
        /// Original HWP5 (`.hwp`) file.
        source: PathBuf,

        /// Converted HWPX (`.hwpx`) result to compare against.
        result: PathBuf,
    },

    /// Build a raw fixture census for an HWP5 file and optional HWPX companion.
    CensusHwp5 {
        /// Input HWP5 (`.hwp`) file.
        input: PathBuf,

        /// Optional HWPX companion fixture for nested XML/path census.
        #[arg(long)]
        companion: Option<PathBuf>,

        /// Optional JSON output path for saving the census dataset.
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Convert an HWP5 file to HWPX.
    ConvertHwp5 {
        /// Input HWP5 file.
        input: PathBuf,

        /// Output HWPX file path.
        #[arg(short, long)]
        output: PathBuf,

        /// Leave the HWP5 line layout cache (PARA_LINE_SEG) out of the
        /// output. By default it is carried into HWPX `<hp:linesegarray>`,
        /// so the package holds the source's line breaks for `to-pdf` to
        /// replay.
        /// Paragraphs whose line starts cannot be placed exactly (charts,
        /// unknown controls, line starts no boundary can tell apart) lose
        /// their cache with a LAYOUT_CACHE_DROPPED warning instead.
        #[arg(long, conflicts_with = "carry_layout_cache")]
        no_layout_cache: bool,

        /// Carry the layout cache — the default; accepted for scripts that
        /// still pass it.
        #[arg(long, hide = true)]
        carry_layout_cache: bool,
    },

    /// Render a document (HWPX or HWP5) to PDF via layout-cache replay.
    ToPdf {
        /// Input document — format is detected by content, not extension.
        input: PathBuf,

        /// Output PDF path (default: input path with .pdf extension).
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// Font directory to search (repeatable).
        #[arg(long = "font-dir")]
        font_dirs: Vec<PathBuf>,

        /// Font auto-discovery: explicit (deterministic, default) | hancom | platform.
        #[arg(long, default_value = "explicit")]
        discovery: String,

        /// Degrade render failures with warnings instead of erroring:
        /// missing style/axis fonts render regular; unrenderable images
        /// (missing/corrupt/unsupported) are skipped.
        #[arg(long)]
        degraded: bool,

        /// Reject documents with any cache-missing paragraph (default: warn and skip).
        #[arg(long = "partial-cache-reject")]
        partial_cache_reject: bool,
    },

    /// Convert a DOCX package to HWPX (identified by content).
    #[command(
        long_about = "Import a Word DOCX package into HWPX for body editing. Input is identified by content. Save to a different path and inspect warnings in --json output. If tracked changes remain, accept them in Word and retry. Support and losses: https://ai-scream.ai/HwpForge/guide/docx-import.html"
    )]
    ConvertDocx {
        /// Input DOCX file.
        input: PathBuf,
        /// Output HWPX file path.
        #[arg(short, long)]
        output: PathBuf,
    },

    /// Convert Markdown to HWPX.
    Convert {
        /// Input markdown file (use '-' for stdin).
        input: String,

        /// Output HWPX file path.
        #[arg(short, long)]
        output: PathBuf,

        /// Style preset name.
        #[arg(long, default_value = "default")]
        preset: String,
    },

    /// Inspect HWPX or HWP document structure.
    #[command(
        long_about = "Inspect decoded HWPX or HWP document structure.\n\nHWP input is converted to HWPX in memory. Conversion warnings are reported separately."
    )]
    Inspect {
        /// HWPX or HWP file to inspect.
        file: PathBuf,

        /// Include style details (char/para shapes).
        #[arg(long)]
        styles: bool,
    },

    /// Export HWPX or HWP to editable JSON.
    ToJson {
        /// HWPX or HWP file to export.
        file: PathBuf,

        /// Output JSON file path.
        #[arg(short, long)]
        output: PathBuf,

        /// Extract only a specific section (0-based index).
        #[arg(long)]
        section: Option<usize>,

        /// Exclude style information from output.
        #[arg(long)]
        no_styles: bool,
    },

    /// Convert JSON back to HWPX.
    FromJson {
        /// Input JSON file.
        input: PathBuf,

        /// Output HWPX file path.
        #[arg(short, long)]
        output: PathBuf,

        /// Original HWPX supplying images and trusted unchanged line caches.
        /// Edited paragraphs and their flow tails lose caches; JSON caches are not trusted.
        #[arg(long)]
        base: Option<PathBuf>,
    },

    /// List named click-here fields (누름틀) and whether each is fillable.
    Fields {
        /// HWPX or HWP file to inspect.
        file: PathBuf,
    },

    /// Show the document navigation map: headings, tables, fields, bookmarks.
    #[command(
        long_about = "Show the document navigation map — headings (shared outline classification), tables (ordinal + logical grid dims), named click-here fields, and bookmarks.\n\nName anchors (heading text, table ordinal, field/bookmark name) are the primary keys; {section, para} locators are secondary and go stale after structural edits. Fetch this once before targeted reads or edits."
    )]
    Outline {
        /// HWPX or HWP file to inspect.
        file: PathBuf,
    },

    /// Diff two HWPX or HWP files: verify what an edit actually changed.
    #[command(
        long_about = "Compare two HWPX or HWP files in two channels. HWP inputs are converted to HWPX before comparison.\n\nsemantic = decoded Core structure, classified into field values, table-cell text {table, row, col}, paragraph text {section, para}, structure counts, and a capped unclassified remainder. package = ZIP entries compared by bytes (added/removed/changed).\n\nWire content inside a changed entry (e.g. the hp:linesegarray layout cache) is not itemized — the report says so explicitly. Run after fill/set-cell/stamp/patch to confirm only the intended delta landed."
    )]
    Diff {
        /// Base HWPX or HWP file.
        base: PathBuf,

        /// Revised HWPX or HWP file to compare against the base.
        revised: PathBuf,

        /// Also write the full pretty-printed JSON report here.
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Delete top-level paragraphs (structural edit).
    #[command(
        long_about = "Delete top-level body paragraphs by index, all-or-nothing, keeping unrelated content. Admission-approved deletion updates affected layout caches.\n\nFail-closed: refuses to delete a paragraph that carries a reference (bookmark/cross-ref/footnote/…), a hard page/column break, the section properties (secPr, the first paragraph), or that would empty the section. Delete can also remove verified plain or empty top-level body paragraphs from Hancom-saved HWPX. Indexes refer to positions in the input. The source-preserving path accepts one paragraph per request and removes only that paragraph, preserving surviving line caches, table heights, IDs and unrelated part payloads. It removes Preview and its connections with PREVIEW_REMOVED. Source-preserving deletion refuses documents whose surviving line layout caches cannot be proven safe under position-dependent line widths. A header that differs only by older Hancom direct paragraph-measure or tab definitions does not block this path; the header stays byte-for-byte, and decoding may still report PARAGRAPH_MEASURE_NORMALIZED. Saving again in Hancom rebuilds the preview. After the no-change round-trip comparison or ZIP carry check fails, a refused source-preserving deletion returns the reached paragraph/request rule code (section or paragraph out of range, duplicate target, reference, protected field, page/column break, empty section, or section-properties paragraph). Other refusals keep the admission code (INPUT_NOT_ROUNDTRIP_SAFE, INPUT_ENTRIES_NOT_CARRIED, or its codec code) and append '; source-preserving deletion: <reason>' to the message. Document or section limits can be found first, so even a page-break paragraph can yield either a rule code or an admission code depending on the document. Other paragraphs are not guaranteed to fail for the same reason. Failure produces no output; CLI exit is 2 for protected fields and 1 for other deletion refusals. Refusals with an appended reason use one deletion-specific hint without the preview suffix. Verify with `diff base out`."
    )]
    DeletePara {
        /// Allow semantic loss from HWP5 conversion; editing admission still applies.
        /// Document output is .hwpx; .hwp output is unsupported. Paths must remain stable during execution.
        #[arg(long)]
        accept_conversion_loss: bool,

        /// HWPX or HWP file to edit.
        file: PathBuf,

        /// Section index.
        #[arg(long)]
        section: usize,

        /// Top-level paragraph index to delete (repeatable for a batch).
        #[arg(long = "index", num_args = 1..)]
        indices: Vec<usize>,

        /// Output HWPX file path.
        #[arg(short, long)]
        output: PathBuf,
    },

    /// Insert a new paragraph relative to an anchor (structural edit).
    #[command(
        long_about = "Insert new top-level paragraph(s) before or after an anchor paragraph, keeping unrelated content and updating affected layout caches on admission-approved input.\n\nEach new paragraph uniformly inherits the anchor's paragraph and character shape (no style is invented); --text is a single line of plain text (the encoder escapes it) and may be repeated to insert a contiguous block in one verified edit. Insert-before the section's first paragraph (secPr carrier) is refused. When only the no-change round-trip comparison or the ZIP carry check fails, insertion splices only the new paragraphs into the original section XML. Existing paragraphs (line caches, table heights, IDs), the header and unrelated part payloads stay byte-for-byte, and the new paragraphs carry no line layout cache, so to-pdf skips them (PARAGRAPH_SKIPPED) until the file is saved again in Hancom. Preview and its connections are removed with PREVIEW_REMOVED. The path refuses numbered, bulleted or outline anchors, an anchor whose first run holds an inline character style the reader could not carry, and documents whose existing line caches cannot be proven safe under position-dependent line widths. Out-of-range sections or paragraphs, insertion inside a field range and insertion before the section-properties paragraph return their rule codes unless a document or section limit is found first. Other refusals keep the admission code and append '; source-preserving insertion: <reason>'. Failure produces no output; refusals with an appended reason use one insertion-specific hint without the preview suffix. Verify with `diff base out`."
    )]
    InsertPara {
        /// Allow semantic loss from HWP5 conversion; editing admission still applies.
        /// Document output is .hwpx; .hwp output is unsupported. Paths must remain stable during execution.
        #[arg(long)]
        accept_conversion_loss: bool,

        /// HWPX or HWP file to edit.
        file: PathBuf,

        /// Section index.
        #[arg(long)]
        section: usize,

        /// Anchor paragraph index (shape is inherited from it).
        #[arg(long)]
        anchor: usize,

        /// Insert before the anchor instead of after.
        #[arg(long)]
        before: bool,

        /// Plain text of a new paragraph (single line). Repeat the flag to
        /// insert a contiguous block of paragraphs in one verified edit.
        #[arg(long = "text", required = true)]
        texts: Vec<String>,

        /// Output HWPX file path.
        #[arg(short, long)]
        output: PathBuf,
    },

    /// Read a targeted text projection: paragraph range, table grid, or field.
    #[command(
        long_about = "Read a targeted text projection without exporting the whole document.\n\nExactly one target: --section N (optionally --paras A..B, inclusive) for paragraph text with outline/list kinds; --table N for the logical grid text matrix (merged regions appear once, at their anchor, with spans); --field NAME for a named click-here field.\n\nEmbedded tables, images and controls surface as explicit markers. Content the document model does not carry is left out of the text; form objects, for example, are dropped with a warning. Read-only: to change what you read, use fill / set-cell / patch."
    )]
    Read {
        /// HWPX or HWP file to read.
        file: PathBuf,

        /// Section index to read paragraphs from.
        #[arg(long)]
        section: Option<usize>,

        /// Inclusive paragraph range "A..B" or a single "N" (requires --section).
        #[arg(long)]
        paras: Option<String>,

        /// Table ordinal to read as a grid text matrix.
        #[arg(long)]
        table: Option<usize>,

        /// Field name to read.
        #[arg(long)]
        field: Option<String>,
    },

    /// Fill named click-here fields (누름틀); changed text removes the Hancom preview.
    #[command(
        long_about = format!("Fill named click-here fields (누름틀). {} 원문 보존 patch·fill과 원문 보존 경로로 처리되는 set-cell은, header가 옛 한컴의 직접 문단 치수·탭 정의 꼴로만 다르면 문서 전체를 다시 쓰지 않고 header를 바이트 그대로 둡니다. 이때도 입력을 읽으며 PARAGRAPH_MEASURE_NORMALIZED·CONTENT_LOST 경고가 날 수 있지만 출력에서 그 내용이 빠진다는 뜻은 아닙니다. 정의 번호를 다시 매겨야 하거나 그 밖의 header 차이가 있어 문서 전체를 다시 써야 하는 patch·fill은, 다시 쓰면 읽지 못한 내용을 잃게 되면 결과를 만들지 않고 `ENCODE_SEMANTIC_LOSS`로 거부합니다. 텍스트를 바꾸지 않은 patch도 이 경우 거부됩니다.\n\nAll values are validated before writing. Use `fields` to discover names.", crate::PREVIEW_EDIT_NOTICE)
    )]
    Fill {
        /// Allow semantic loss from HWP5 conversion; editing admission still applies.
        /// Document output is .hwpx; .hwp output is unsupported. Paths must remain stable during execution.
        #[arg(long)]
        accept_conversion_loss: bool,

        /// HWPX or HWP file to fill.
        file: PathBuf,

        /// name=value pair to fill (repeatable).
        #[arg(long = "set", value_name = "NAME=VALUE")]
        sets: Vec<String>,

        /// Output HWPX file path.
        #[arg(short, long)]
        output: PathBuf,
    },

    /// Edit table cells by logical grid address.
    #[command(
        name = "set-cell",
        long_about = "Edit table cells by logical grid address, all-or-nothing. If every requested cell is in a direct body table with one paragraph and one Text run (including an empty run), and its source location and header can be preserved, only its text slot is changed; paragraph/table properties and source outside the slot are preserved. Source-preserving patch and fill, and set-cell when it takes the source-preserving path, keep a header that differs only by older Hancom direct paragraph-measure or tab definitions byte-for-byte instead of rewriting the whole document; decoding may still report PARAGRAPH_MEASURE_NORMALIZED and CONTENT_LOST without the output losing that content. Changed values remove existing Preview and its connections with PREVIEW_REMOVED; unchanged values return the original bytes. If any cell is outside this subset or its text cannot be spliced, the whole batch uses re-encoding with the existing round-trip and package-preservation admission checks, which can refuse Hancom-saved documents. Address errors and verification failures return errors.\n\nAddress a cell with --table N (to-json export order) plus one of --at \"r,c\" (covered positions resolve to their merge anchor), --right-of LABEL, or --below LABEL (normalized exact match). --text \"\" clears the cell. Batch edits go through --map (JSON array of CellSpec)."
    )]
    SetCell {
        /// Allow semantic loss from HWP5 conversion; editing admission still applies.
        /// Document output is .hwpx; .hwp output is unsupported. Paths must remain stable during execution.
        #[arg(long)]
        accept_conversion_loss: bool,

        /// HWPX or HWP file to edit.
        file: PathBuf,

        /// Output HWPX file path.
        #[arg(short, long)]
        output: PathBuf,

        /// Table ordinal (document order, 0-based).
        #[arg(long)]
        table: Option<usize>,

        /// Grid coordinate "row,col" (covered positions resolve to anchor).
        #[arg(long, value_name = "R,C")]
        at: Option<String>,

        /// Target the cell right of this uniquely labeled cell.
        #[arg(long, value_name = "LABEL")]
        right_of: Option<String>,

        /// Target the cell below this uniquely labeled cell.
        #[arg(long, value_name = "LABEL")]
        below: Option<String>,

        /// Replacement text (empty string clears the cell).
        #[arg(long)]
        text: Option<String>,

        /// Batch spec map (JSON array of CellSpec); exclusive with the flags above.
        #[arg(long, value_name = "MAP_JSON")]
        map: Option<PathBuf>,
    },

    /// Discover prose placeholder candidates for stamping (plan).
    #[command(
        name = "stamp-plan",
        long_about = "Discover class-A placeholder candidates (checkbox/paren-blank/date-blank/standalone-@/seal tokens) for template stamping.\n\nAuthor a spec map from the output: every unguarded candidate must get an action — {\"field\":{\"name\":\"…\"}} or \"ignore\" — then run `stamp --map`.\n\nCandidate discovery does not guarantee stamping will succeed. Markers inside grouped objects, memos, field annotations and master pages are excluded."
    )]
    StampPlan {
        /// HWPX or HWP file to inspect.
        file: PathBuf,
    },

    /// Promote placeholders to named click-here fields (apply).
    #[command(
        long_about = "Apply a stamp spec map all-or-nothing, then write the stamped HWPX and a manifest. Hancom-saved documents can be stamped when their source can be edited safely: body bytes outside the edits and the header stay unchanged. Line layout records for changed and affected following paragraphs, and existing Preview, are removed (PREVIEW_REMOVED). If source editing is unsafe, the existing admission checks and whole-document re-encoding are used; if those also fail, both reasons are reported. Unproven preservation of unread content, stored page numbers or formula values that could become stale, and markers inside highlights can cause refusal. If every candidate is ignore, the original bytes are returned.\n\nThe map is a JSON array of StampSpec (from `stamp-plan --json` candidates plus an action per candidate). Omitted prose hints default to the field name; the original marker stays as content. Hint CR/LF runs and adjacent ASCII spaces become one space. Cell hints are required; suggested_hint uses the normalized label. The stamped output is immediately usable with `fields`/`fill`."
    )]
    Stamp {
        /// Allow semantic loss from HWP5 conversion; editing admission still applies.
        /// Document output is .hwpx; .hwp output is unsupported. Paths must remain stable during execution.
        #[arg(long)]
        accept_conversion_loss: bool,

        /// HWPX or HWP file to stamp.
        file: PathBuf,

        /// JSON spec map (array of StampSpec with actions).
        #[arg(long, value_name = "MAP_JSON")]
        map: PathBuf,

        /// Output HWPX file path.
        #[arg(short, long)]
        output: PathBuf,

        /// Manifest JSON path (default: <output>.manifest.json).
        #[arg(long)]
        manifest: Option<PathBuf>,
    },

    /// Patch a section in an existing HWPX file.
    #[command(
        long_about = "Patch text in a section exported with to-json --section. Source-preserving patch and fill, and set-cell when it takes the source-preserving path, keep a header that differs only by older Hancom direct paragraph-measure or tab definitions byte-for-byte instead of rewriting the whole document; decoding may still report PARAGRAPH_MEASURE_NORMALIZED and CONTENT_LOST without the output losing that content. When definition renumbering or another header difference forces a whole-document rewrite that would lose unread content, patch and fill refuse with ENCODE_SEMANTIC_LOSS and produce no output. A patch that leaves the text unchanged is refused in this case too. A patch from older JSON without format_version rewrites the whole document; if the input holds content the reader could not carry (such as CONTENT_LOST), it is refused with ENCODE_SEMANTIC_LOSS and produces no output. Re-export the section and patch again."
    )]
    Patch {
        /// Base HWPX file.
        base: PathBuf,

        /// Section index to replace (0-based).
        #[arg(long)]
        section: usize,

        /// JSON file containing the replacement section.
        section_json: PathBuf,

        /// Output HWPX file path.
        #[arg(short, long)]
        output: PathBuf,
    },

    /// Manage style presets.
    Templates {
        #[command(subcommand)]
        action: TemplateAction,
    },

    /// Output JSON Schema for document/style types.
    Schema {
        /// Type to output schema for: document, exported-document, exported-section.
        #[arg(default_value = "document")]
        type_name: String,
    },

    /// Convert an HWPX or HWP file to Markdown.
    ToMd {
        /// Path to the input HWPX or HWP file.
        input: PathBuf,

        /// Output directory (defaults to same directory as input).
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// Conversion mode: styled (default), lossy, or lossless (a view for
        /// checking the preservation scope, not a `convert` input; edit with
        /// to-json/from-json).
        #[arg(long, value_enum, default_value_t = MdMode::Styled)]
        mode: MdMode,
    },

    /// Check that an HWPX or HWP document satisfies Core's structural invariants.
    #[command(
        long_about = "Check that an HWPX or HWP document decodes and satisfies Core's structural invariants (Document::validate), without editing it.\n\nExit 0 when the document is valid; 1 on a file error (missing/unreadable/oversized input); 2 on a command-line argument error or when decoding or HWP-to-HWPX conversion fails; 3 when it decodes but fails validation (a verdict, not an error — see `errors` in --json output)."
    )]
    Validate {
        /// HWPX or HWP file to validate.
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum TemplateAction {
    /// List available presets.
    List,
    /// Show preset details.
    Show {
        /// Preset name.
        name: String,
    },
}

fn main() {
    // Exit cleanly on broken pipe (e.g., `hwpforge schema document | head`).
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = info.to_string();
        if msg.contains("Broken pipe") {
            std::process::exit(0);
        }
        default_hook(info);
    }));

    let cli = Cli::parse();

    match cli.command {
        Commands::AuditHwp5 { source, result } => {
            commands::audit_hwp5::run(&source, &result, cli.json);
        }
        Commands::CensusHwp5 { input, companion, output } => {
            commands::census_hwp5::run(&input, &companion, &output, cli.json);
        }
        Commands::ConvertHwp5 { input, output, no_layout_cache, carry_layout_cache: _ } => {
            commands::convert_hwp5::run(&input, &output, !no_layout_cache, cli.json);
        }
        Commands::ToPdf { input, output, font_dirs, discovery, degraded, partial_cache_reject } => {
            commands::to_pdf::run(
                &input,
                output.as_deref(),
                &font_dirs,
                &discovery,
                degraded,
                partial_cache_reject,
                cli.json,
            );
        }
        Commands::ConvertDocx { input, output } => {
            commands::convert_docx::run(&input, &output, cli.json);
        }
        Commands::Convert { input, output, preset } => {
            commands::convert::run(&input, &output, &preset, cli.json);
        }
        Commands::Inspect { file, styles } => {
            commands::inspect::run(&file, styles, cli.json);
        }
        Commands::ToJson { file, output, section, no_styles } => {
            commands::to_json::run(&file, &output, section, no_styles, cli.json);
        }
        Commands::FromJson { input, output, base } => {
            commands::from_json::run(&input, &output, &base, cli.json);
        }
        Commands::Outline { file } => {
            commands::outline::run(&file, cli.json);
        }
        Commands::Diff { base, revised, output } => {
            commands::diff::run(&base, &revised, output.as_ref(), cli.json);
        }
        Commands::DeletePara { file, section, indices, output, accept_conversion_loss } => {
            commands::structural::run_delete(
                &file,
                section,
                &indices,
                &output,
                cli.json,
                accept_conversion_loss,
            );
        }
        Commands::InsertPara {
            file,
            section,
            anchor,
            before,
            texts,
            output,
            accept_conversion_loss,
        } => {
            commands::structural::run_insert(
                &file,
                section,
                anchor,
                before,
                &texts,
                &output,
                cli.json,
                accept_conversion_loss,
            );
        }
        Commands::Read { file, section, paras, table, field } => {
            commands::read::run(
                &file,
                section,
                paras.as_deref(),
                table,
                field.as_deref(),
                cli.json,
            );
        }
        Commands::Fields { file } => {
            commands::fields::run(&file, cli.json);
        }
        Commands::Fill { file, sets, output, accept_conversion_loss } => {
            commands::fill::run(&file, &sets, &output, cli.json, accept_conversion_loss);
        }
        Commands::SetCell {
            file,
            output,
            table,
            at,
            right_of,
            below,
            text,
            map,
            accept_conversion_loss,
        } => {
            commands::set_cell::run(
                &file,
                &output,
                commands::set_cell::SingleTarget {
                    table,
                    at: at.as_deref(),
                    right_of: right_of.as_deref(),
                    below: below.as_deref(),
                    text: text.as_deref(),
                },
                map.as_ref(),
                cli.json,
                accept_conversion_loss,
            );
        }
        Commands::StampPlan { file } => {
            commands::stamp::run_plan(&file, cli.json);
        }
        Commands::Stamp { file, map, output, manifest, accept_conversion_loss } => {
            commands::stamp::run(
                &file,
                &map,
                &output,
                manifest.as_deref(),
                cli.json,
                accept_conversion_loss,
            );
        }
        Commands::Patch { base, section, section_json, output } => {
            commands::patch::run(&base, section, &section_json, &output, cli.json);
        }
        Commands::Templates { action } => match action {
            TemplateAction::List => commands::templates::run_list(cli.json),
            TemplateAction::Show { name } => commands::templates::run_show(&name, cli.json),
        },
        Commands::Schema { type_name } => {
            commands::schema::run(&type_name, cli.json);
        }
        Commands::ToMd { input, output, mode } => {
            commands::to_md::run(&input, &output, &mode, cli.json);
        }
        Commands::Validate { file } => {
            commands::validate::run(&file, cli.json);
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::Cli;

    #[test]
    fn verify_cli() {
        Cli::command().debug_assert();
    }
}
