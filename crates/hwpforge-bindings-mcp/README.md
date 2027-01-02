# hwpforge-mcp

MCP (Model Context Protocol) server for HwpForge — enables AI agents to create and edit Korean HWPX documents.

> 본 제품은 한컴의 HWP 문서 파일(.hwp) 공개 문서를 참고하여 개발하였습니다.
> (Developed with reference to Hancom's public HWP file format documents: <https://www.hancom.com/etc/hwpDownload.do>.)

Documentation: <https://ai-scream.ai/HwpForge/>

## Installation

```bash
cargo install hwpforge-bindings-mcp
```

Or build from source:

```bash
cargo build --release -p hwpforge-bindings-mcp
# Binary: target/release/hwpforge-mcp
```

## Platform Setup

### Claude Desktop

Add to `~/Library/Application Support/Claude/claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "hwpforge": {
      "command": "hwpforge-mcp"
    }
  }
}
```

### Cursor

Add to `.cursor/mcp.json`:

```json
{
  "mcpServers": {
    "hwpforge": {
      "command": "hwpforge-mcp"
    }
  }
}
```

### VS Code Copilot

Add to `.vscode/mcp.json`:

```json
{
  "servers": {
    "hwpforge": {
      "type": "stdio",
      "command": "hwpforge-mcp"
    }
  }
}
```

### Claude Code

Register the server with the CLI (`.claude/settings.json` is not read for MCP servers):

```bash
claude mcp add hwpforge -- hwpforge-mcp
```

Or, to share it with a project, put the same JSON shape in `.mcp.json` at the project root:

```json
{
  "mcpServers": {
    "hwpforge": {
      "command": "hwpforge-mcp"
    }
  }
}
```

## Tools

| Tool                   | Description                                            |
| ---------------------- | ------------------------------------------------------ |
| `hwpforge_convert`     | Markdown → HWPX document generation                    |
| `hwpforge_inspect`     | HWPX document structure analysis                       |
| `hwpforge_to_json`     | HWPX → JSON export (full or section)                   |
| `hwpforge_from_json`   | Build an HWPX document directly from JSON              |
| `hwpforge_patch`       | Replace a section's paragraph text with edited JSON    |
| `hwpforge_outline`     | Navigation map: headings, tables, fields, bookmarks    |
| `hwpforge_diff`        | Compare two HWPX files (semantic + package channels)   |
| `hwpforge_delete_para` | Delete top-level paragraphs by index                   |
| `hwpforge_insert_para` | Insert a paragraph relative to an anchor               |
| `hwpforge_read`        | Read a targeted paragraph range, table, or field       |
| `hwpforge_fields`      | List named click-here fields (누름틀)                  |
| `hwpforge_fill`        | Fill named click-here fields by name → value           |
| `hwpforge_stamp_plan`  | Discover prose placeholder candidates for stamping     |
| `hwpforge_stamp`       | Promote placeholders to named click-here fields        |
| `hwpforge_set_cell`    | Edit table cells by logical grid address               |
| `hwpforge_validate`    | Validate HWPX structure and integrity                  |
| `hwpforge_restyle`     | Apply a different style preset to an existing document |
| `hwpforge_templates`   | List available style presets                           |
| `hwpforge_to_md`       | HWPX → Markdown conversion                             |

### hwpforge_to_md

This tool writes styled Markdown and reports losses of object kind, container membership, and omitted content as `REPRESENTATION_LOST` in `data.warnings`, with messages containing the original Core locations. Originally empty footnotes and endnotes, including parents containing only recursively empty notes, are omitted without references or definitions and do not consume numbers. See [Markdown write loss warnings](../../docs/guide/markdown-bridge.md#markdown-쓰기-손실-경고) for kinds, reasons, and conditions.

### hwpforge_convert

`hwpforge_convert` also reports rejected link destinations in Markdown input as `REPRESENTATION_LOST`, with their UTF-8 byte ranges in the complete input, a BOM and front matter included.

Ordinary HTML comments in body text, note definitions and HTML table cells are dropped with a `REPRESENTATION_LOST` warning (`html_comment` / `comment_discarded`) that carries their source byte range. Comments between the cells of an HTML table are errors.

Note definitions accept headings, lists, quotes, code, rules, GFM/supported HTML tables (with `<tbody>`), and Markdown/HTML links and images under the body policies. Finite nested and repeated references expand at each occurrence. References inside definitions emit `PLACEMENT_INCOMPATIBLE` in `data.warnings` as `{code,message,hint?}` objects, preserving the existing warning order, once per original source occurrence, with UTF-8 byte ranges in the complete input including a BOM and front matter; copying definitions does not multiply these warnings. Cycles and reference chains beyond 32 notes including the outermost note (Rust `E6003`), or the document-wide 8 MiB expansion budget counting text, structure and copied strings (`E6016`), fail as `MD_DECODE_FAILED`. Core structure validation applies separately. Styled writing preserves actual note lists and continuations, headings, code, tables, and images inside definitions. Nested notes outside memo bodies use separate references and definitions. Originally empty notes are omitted; nested notes that are not originally empty but render an empty body (for example, only LF, CR, non-breaking spaces, or a bookmark) use the inline `(주: …)` projection and emit `REPRESENTATION_LOST` with reason `container_flattened`. Each preserved nested occurrence emits `PLACEMENT_INCOMPATIBLE` at its original Core run path (`path: Some(…)`, `range: None` in Rust); read warnings instead use source UTF-8 byte ranges. Notes inside memo bodies retain the inline `(주: …)` projection.

Styled writing does not reconstruct equation kinds or quote structure, match shared numbering on screen, or preserve LF-only notes and leading LF characters. New note block and nested reference output may be rejected by older decoders. List loss warnings remain for projected content, including table cells, captions, and text boxes.

## Workflow Examples

### Create a document

```
hwpforge_convert(markdown: "report.md", output_path: "report.hwpx")
```

### Edit an existing document

```
# 1. Inspect structure
hwpforge_inspect(file_path: "report.hwpx")

# 2. Export section to JSON
hwpforge_to_json(file_path: "report.hwpx", section: 0, output_path: "section0.json")

# 3. Edit the paragraph text (keep the paragraph count and structure), then patch back
hwpforge_patch(base_path: "report.hwpx", section: 0, section_json_path: "section0.json", output_path: "report_edited.hwpx")
```

`hwpforge_patch` is text-only: it refuses a replacement whose semantic text slots differ in count or path. Add or remove paragraphs with `hwpforge_insert_para` / `hwpforge_delete_para`, change table cells with `hwpforge_set_cell`, and rebuild a restructured document with `hwpforge_from_json`.

## Transport

stdio (JSON-RPC 2.0). All logging goes to stderr.

## License

MIT OR Apache-2.0

### 0.18 canonical errors

Tool errors use `OpsCode` strings directly: `DECODE_FAILED`, `ENCODE_FAILED`, `VALIDATION_FAILED`, and precise domain codes. Input I/O uses `FILE_NOT_FOUND`, `FILE_READ_FAILED` and `INPUT_TOO_LARGE`; output I/O uses `FILE_WRITE_FAILED`, while rejected output paths use `INVALID_OUTPUT_PATH`. Error messages/hints and protocol-level errors keep their own contracts. The committed `tests/data/codes-0.18.txt` links every baseline row to the shared error manifest.

### 0.18 warnings

Every tool but `hwpforge_templates` reports non-fatal warnings in `data.warnings` as `{code, message, hint?}` objects, in the order the operation produced them; the key is omitted when there are none. `hint` is omitted when absent. Migrating from 0.17: read `message` where you read the string; `hwpforge_insert_para`/`hwpforge_delete_para` no longer prefix the code (for example `"LAYOUT_CACHE_DROPPED: "`) to decode and encode messages, so read it from `code` (see the `[Unreleased]` entry in [CHANGELOG.md](CHANGELOG.md)).

## Word DOCX import

DOCX import (`convert-docx`, Python `convert_docx`, MCP `hwpforge_convert_docx`) is available in releases that include this feature; if a command, function or tool is missing, check `hwpforge --version` and upgrade to a release that includes it.

The server exposes 20 tools, 4 resources and 3 prompts. Use `hwpforge_convert_docx` with required `file_path` and `output_path` arguments to import Word DOCX into a different `.hwpx` file. Markdown conversion remains `hwpforge_convert`.

```json
{ "file_path": "report.docx", "output_path": "report.hwpx" }
```

The `data` payload contains `output_path`, `size_bytes`, `sections`, `paragraphs`, and nonempty `warnings`. Paragraphs count top-level body paragraphs across sections. Decoder warnings preserve source context and occurrence counts; read warnings before editing the output. `summary` includes warning information and `next` suggests inspection tools. Invalid DOCX, including tracked changes, returns `DOCX_DECODE_FAILED` with recovery guidance.

See [Word import support and losses](https://ai-scream.ai/HwpForge/guide/docx-import.html).

Word's per-character fonts are applied to HWPX language slots, splitting text at safe boundaries when needed. Font-placement `CONTENT_LOST` warnings are recorded per location without `context`. A `message` starting with `font_split_unsafe lost at …` means fonts were retained at an unsafe boundary; `font_slot_unverified lost at …` means unverified slots were retained when correction was needed. `DOCX_SCRIPT_FORMAT_COLLAPSED` reports distinct script fonts, sizes or effects collapsed into available slots; later font placement can still correct supported characters. Right-to-left writing order and matching missing-glyph fallback fonts are unsupported.

`CONTENT_LOST` / `atleast_minimum` / `replace_with_percentage`: replacing minimum line spacing with a percentage loses the original minimum height; see the [minimum line-spacing guide](https://ai-scream.ai/HwpForge/guide/docx-import.html#최소-줄-간격).
