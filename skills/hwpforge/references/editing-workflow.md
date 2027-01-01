# JSON Round-Trip Editing

For DOCX input, explicitly import with `convert-docx` / `convert_docx` / `hwpforge_convert_docx`, review conversion warnings, then apply this workflow to the output HWPX. Each edit still enforces its admission checks.

Edit an existing HWPX by exporting it to JSON, changing the JSON, and writing it back. Use this (not Markdown conversion) when images, styles, tables and layout must survive. For 누름틀 use `fill`, and for grid edits, paragraph insertion or verified plain/empty paragraph deletion see [structural-edit.md](structural-edit.md). Every edit ends with the verify loop in SKILL.md ("Verify every edit").

## Which surface a 한컴-saved document accepts

When every requested cell is in a direct body table with one paragraph and one Text run (including an empty run), and its source location and header can be preserved, set-cell changes only its text slot. Paragraph and table properties and unmodeled source outside the slot survive. Changed values remove existing Preview and its connections with PREVIEW_REMOVED; unchanged values return the original bytes. Input diagnostics appear once and do not imply header repair. If any cell is outside this subset or the text splice is unsupported, the whole file uses the existing round-trip and package-preservation checks and re-encoding. Address errors and verification failures return errors.

A document 한컴 has saved carries package entries HwpForge's encoder does not reproduce — `Preview/PrvText.txt`, `Preview/PrvImage.png`, `META-INF/container.rdf`. Nearly every `.hwpx` a person opened and saved in 한컴 has them. `stamp` can edit such inputs when source editing is safe; set-cell outside its preserving subset refuses them at its admission checks; `from-json --base` and `restyle` rebuild them with the losses described below.

| Surface                 | 한컴-saved document                                           | CLI result                                                                                                                                                                                                    |
| ----------------------- | ------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `fill`                  | works                                                         | writes named 누름틀; removes an existing Preview on text changes (except document re-encoding); refuses document re-encoding that would lose unread content with `ENCODE_SEMANTIC_LOSS`                       |
| `patch`                 | works                                                         | text inside existing paragraphs and cells; removes an existing Preview on text changes (except document re-encoding); refuses document re-encoding that would lose unread content with `ENCODE_SEMANTIC_LOSS` |
| `set-cell`              | supported subset                                              | preserves direct body-table cells with one paragraph and one Text run; other batches keep existing checks                                                                                                     |
| `insert-para`           | anchors that are not numbered, bulleted or outline paragraphs | success, rule code or admission code with an insertion reason; protected fields exit 2, other refusals exit 1                                                                                                 |
| `delete-para`           | verified plain/empty body subset                              | success, paragraph/request rule code or admission code with a deletion reason; protected fields exit 2, other refusals exit 1                                                                                 |
| `stamp`                 | safe source editing                                           | preserves source; otherwise checks admission and re-encodes, reporting both reasons if refused                                                                                                                |
| `from-json --base`      | lossy                                                         | succeeds; inherits images and trusted unchanged caches, drops the entries above once anything changed                                                                                                         |
| `restyle` (MCP, Python) | lossy                                                         | succeeds; re-encodes like `from-json` — see [templates.md](templates.md)                                                                                                                                      |

Source-preserving patch and fill, and set-cell when it takes the source-preserving path, keep a header that differs only by older Hancom direct paragraph-measure or tab definitions byte-for-byte instead of rewriting the whole document; decoding may still report PARAGRAPH_MEASURE_NORMALIZED and CONTENT_LOST without the output losing that content. When definition renumbering or another header difference forces a whole-document rewrite that would lose unread content, patch and fill refuse with ENCODE_SEMANTIC_LOSS and produce no output. A patch that leaves the text unchanged is refused in this case too. A patch from older JSON without format_version rewrites the whole document; if the input holds content the reader could not carry (such as CONTENT_LOST), it is refused with ENCODE_SEMANTIC_LOSS and produces no output. Re-export the section and patch again.

`insert-para` can use source preservation when only the no-change round-trip comparison or ZIP carry check fails. It keeps existing paragraph bytes and inserts new paragraphs without line caches. Read the anchor limits, Preview changes and four rule-error exceptions in [structural-edit.md](structural-edit.md#insert-para--add-top-level-paragraphs).

CLI, MCP and Python return the same `code` for a refusal; only the way each reports it differs. See [errors.md](errors.md).

Delete can also remove verified plain or empty top-level body paragraphs from Hancom-saved HWPX. Indexes refer to positions in the input. The source-preserving path accepts one paragraph per request and removes only that paragraph, preserving surviving line caches, table heights, IDs and unrelated part payloads. It removes Preview and its connections with PREVIEW_REMOVED. Source-preserving deletion refuses documents whose surviving line layout caches cannot be proven safe under position-dependent line widths. With hwpforge 0.20.2 or later, a header that differs only by older Hancom direct paragraph-measure or tab definitions does not block this path; the header stays byte-for-byte, and decoding may still report PARAGRAPH_MEASURE_NORMALIZED. Saving again in Hancom rebuilds the preview. After the no-change round-trip comparison or ZIP carry check fails, a refused source-preserving deletion returns the reached paragraph/request rule code (section or paragraph out of range, duplicate target, reference, protected field, page/column break, empty section, or section-properties paragraph). Other refusals keep the admission code (INPUT_NOT_ROUNDTRIP_SAFE, INPUT_ENTRIES_NOT_CARRIED, or its codec code) and append '; source-preserving deletion: <reason>' to the message. Document or section limits can be found first, so even a page-break paragraph can yield either a rule code or an admission code depending on the document. Other paragraphs are not guaranteed to fail for the same reason. Failure produces no output; CLI exit is 2 for protected fields and 1 for other deletion refusals. Refusals with an appended reason use one deletion-specific hint without the preview suffix.

CONTENT_LOST reports information not represented by the input decode. Source-preserving delete succeeds only after separately proving that information survives in the output and does not affect the deletion decision; the original decode warnings remain. This applies only to some losses whose information remains in the source XML (such as per-language character values); this does not generally permit CONTENT_LOST inputs, and unverifiable preservation is refused under the deletion contract above. Input-loss refusals for whole-document re-encoding edits remain in force.

**The route that works on a form 한컴 wrote:** create named 누름틀 with `stamp` when source editing is safe ([stamp.md](stamp.md)), fill named 누름틀 with `fill`, use `set-cell` for cells that meet the preservation conditions above, or change other text (including table cells) with `to-json --section N` → edit `content.Text` → `patch`. `from-json --base` is **never** a way around a refusal from `set-cell`, `insert-para`, `delete-para` or `stamp`. Use it only when the user explicitly asks for a structural change to that file **and** accepts that the result is a new file that loses the 한컴 package entries and the layout caches around each change, and that they must check it in 한컴.

When an edit changes text in a document with an existing Hancom preview (Preview), it removes the preview and reports PREVIEW_REMOVED. Saving again in Hancom rebuilds the preview. If the input passes the edit checks and the text is unchanged, the original file is returned. Document re-encoding, such as definition renumbering or style rewriting, and older whole-document JSON are outside this guarantee.

A `.hwpx` produced by `convert-hwp5` or by HwpForge itself carries no 한컴 entries, so every surface accepts it — unless reading it loses content: text inside a field whose kind does not keep it (a bookmark span, a memo field) is dropped on reading (`CONTENT_LOST field_body`), and `restyle` and set-cell outside its preserving subset then refuse with `INPUT_NOT_ROUNDTRIP_SAFE`; `patch` still edits such a file. When unsure, run the surface on the file: a refusal is immediate and writes nothing.

Hancom-saved documents can be stamped when their source can be edited safely. Body bytes outside the edits and the header stay unchanged. Line layout records for changed and affected following paragraphs, and existing Preview, are removed (`PREVIEW_REMOVED`).

If source editing is unsafe, the existing admission checks and whole-document re-encoding are used. If those also fail, both the admission error and the source-preservation reason are reported. Unproven preservation of unread content, stored page numbers or formula values that could become stale, and markers inside highlights can cause refusal.

The `stamp-plan` candidate list does not guarantee stamping will succeed. Markers inside grouped objects, memos, field annotations and master pages are excluded. If every candidate is `ignore`, the original bytes are returned.

## Two write-back modes

| Mode      | Command            | Can do                                                                                                                                                 | Cannot do                                                                                                                                  |
| --------- | ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------ |
| Text-only | `patch`            | change text in existing paragraphs **and table cells**; preserves other parts except Preview and its connections, and caches the change does not reach | add/remove paragraphs (`PATCH_FAILED … structural change detected`)                                                                        |
| Rebuild   | `from-json --base` | add/remove paragraphs, any structural change; `--base` inherits images                                                                                 | keep 한컴 package entries, every layout cache, or elements HwpForge does not model (form controls, master pages, some advanced formatting) |

## Layout caches after `fill` and `patch`

An edited body paragraph or a direct cell paragraph of a top-level body table keeps its original line-layout cache when the whole paragraph is proven to fit on one line before and after editing. This covers supported Hangul, digits, selected punctuation and spaces with one character style, matching size and spacing across script groups, no character effects (such as bold, italic or shadow), kerning, emphasis marks or font-space settings. Editable 누름틀 and surrounding text count toward the width together. Paragraphs containing fields other than editable click-here fields (including bookmarks and uneditable 누름틀) lose their own cache. If the position of such a field cannot be determined, every edited paragraph in that section loses its own cache. A 누름틀 with several text runs or spanning paragraphs is also uneditable. Content whose full visible text cannot be accounted for, overflow, tabs, forced breaks, objects, empty 누름틀 and missing source evidence still drop the cache for 한컴 to lay out again. A direct cell must explicitly use horizontal text and ordinary line wrapping (BREAK); each paragraph is checked, including later paragraphs in the cell. A cell of a table nested one level inside a body table gets the same preservation when it passes the same checks. Deeper nesting, tables inside text boxes, notes, headers or footers, and table captions do not. Proven one-line edits do not cause other caches to be dropped. Without another removal cause, the cell tail, the table host and the body tail retain their original caches. The same holds for a proven body edit followed by a table or field. The nested-edit, section and later-paragraph rules below still override a successful one-line check. After an edit in body text, a later paragraph that holds only text and 누름틀 keeps its cache byte for byte: its line breaks do not move, and 한컴 restacks only the vertical positions. Later caches are dropped too in these cases:

- After an edit that fails the one-line check, a later paragraph holds an object (table, picture, shape), any part of a field other than a 누름틀 (cross-reference, date, formula, hyperlink, ...; a field can run over several paragraphs, even one that starts in the edited paragraph) or a page number: from the first such paragraph to the end of its flow, because its width or shown text can change when pages move.
- The section holds, anywhere (table cells, headers and footers included), an object not placed as a character that text wraps around (the "어울림" style and the like): every later paragraph of the edited flow (and of the flows that hold it); paragraphs inside later table cells and text boxes keep theirs, because the object stays put while the text under it moves.
- The section uses vertical text or columns of different widths: every later paragraph of the edited flow (and of the flows that hold it); paragraphs inside later table cells and text boxes keep theirs.
- A field anywhere in the section (headers and footers included) cannot be tied to its place in the document, because its start and end do not match (such as a field with no end) or its position is not known (such as a field on a master page kept in a separate file): if the unlocated field is a bookmark or an uneditable click-here field, edited body paragraphs in that section lose only their own caches, while later plain-text paragraphs keep theirs. Other unlocated fields, or field errors and warnings such as mismatched starts and ends, still drop the caches of later paragraphs in the edited flow and in the flows that hold it. Other paragraphs of the section keep their caches.
- A direct or one-level nested cell edit fails the one-line check, or the edit is inside a deeper nested table, text box, footnote or endnote: the later paragraphs of that flow, and the paragraph holding the table, box or note with the ones after it.
- The edit is inside a header or footer: only the later paragraphs of that header or footer; the body keeps its caches.
- `patch` has to rewrite the style definitions and so rebuilds the file: the rules above do not apply. The rebuild's own rules decide, and they can drop more caches, up to the whole section or document (for example with page numbers or floating objects); see [4b. Write back with a rebuild](#4b-write-back-with-a-rebuild).

Each dropped cache shows as a `raw` `$.layout_cache` entry in `diff`. Keeping a cache does not check it: a cache that was already stale in the input stays stale.

## Steps

### 1. Locate the target

```bash
hwpforge outline document.hwpx --json          # headings, tables (ordinal + at {section, para}), fields
hwpforge read document.hwpx --section 0 --paras 0..5
```

### 2. Export

```bash
hwpforge to-json document.hwpx --section 0 -o section0.json   # one section (for patch)
hwpforge to-json document.hwpx -o full.json                   # whole document (for from-json)
hwpforge to-json document.hwpx --section 0 --no-styles -o section0.json   # smaller, for patch only: from-json refuses it
```

`-o` is required — there is no stdout export. A section export has the top-level keys `section_index`, `section`, `styles` (omitted with `--no-styles`) and `preservation`; paragraphs carry `layout_cache`, table cells carry `addr`. A full export is `{"document": {"sections": [...]}, "styles": {...}}`. `hwpforge schema exported-section` / `exported-document` print the JSON Schemas.

### 3. Edit the JSON

Edit the exported file in place and write it back whole — `patch` replaces the entire section, so the file must keep every existing paragraph.

| Safe to edit                                                                      | Do not                                                                              |
| --------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| `…runs[].content.Text`                                                            | remove or hand-edit `preservation` (`PATCH_FAILED … missing preservation metadata`) |
| table cell text: `…content.Table.rows[].cells[].paragraphs[].runs[].content.Text` | change `section_index` (`SECTION_INDEX_MISMATCH`)                                   |
| `char_shape_id` / `para_shape_id`, but only to IDs already in this document       | invent style IDs, or edit the `styles` registry (use `--preset` for new documents)  |
|                                                                                   | touch `layout_cache` or cell `addr` — leave them as exported                        |

Re-export with the same hwpforge version you patch with. `style_ref` and `heading_level` are optional per paragraph — copy them only if the source paragraph has them.

### 4a. Write back text-only

```bash
hwpforge patch document.hwpx --section 0 section0.json -o document.edited.hwpx --json
```

The first positional argument supplies the original content. With an existing Preview and no document re-encoding, changed text removes `Preview/PrvText.txt`, `Preview/PrvImage.png`, and an empty `Preview/` directory if present (`package.removed`). Preview rootfile lines in `META-INF/container.xml` and matching manifest/spine connections in `Contents/content.hpf` are removed (`package.changed`); affected section XML and layout caches may also change. These are normal deltas for `fill`, `patch` and preserving `set-cell`; stop on other entry removals or unrelated descriptor changes. Definition renumbering and other unsupported header differences can require document re-encoding and separate inspection.

### 4b. Write back with a rebuild

Only under SKILL.md rule 5: the user explicitly asked for this structural change and accepted a new, lossy output that they will check in 한컴. Never as a way around a refusal.

```bash
hwpforge from-json full.json -o document.edited.hwpx --base document.hwpx --json
```

`warnings` is always present in `from-json` output. Each cache a rebuild loses is listed as `"layout cache dropped at section[0].para[0] …"`. Without `--base` no cache is written. With `--base`, trusted unchanged caches are kept and the rest are dropped. If the base passes the edit checks and the JSON is identical to it, the original bytes are returned. Existing decode warnings may still be reported. A document missing caches may fail `to-pdf` until 한컴 re-saves it. If you changed a table's shape (rows, columns, merges), delete the `addr` fields of that table's cells first — a stale `addr` is refused with `GRID_ADDR_INVALID` (a missing `addr` is not checked).

### 5. Verify

Run the loop in SKILL.md: `validate`, then `diff document.hwpx document.edited.hwpx --json` against the expected-delta table.

## Code patterns

Replace text in a paragraph (for `patch`):

```python
import json
d = json.load(open("section0.json"))
for para in d["section"]["paragraphs"]:
    for run in para.get("runs", []):
        c = run.get("content", {})
        if "Text" in c and "기존 텍스트" in c["Text"]:
            c["Text"] = c["Text"].replace("기존 텍스트", "새 텍스트")
json.dump(d, open("section0.json", "w"), ensure_ascii=False)
```

Fill table cells by logical grid address (for `patch`, or use `set-cell` for its supported single-Text-run subset): the tested all-or-nothing script, which selects cells by `addr`, refuses multi-run or multi-paragraph cells and writes nothing unless every requested value lands exactly once, is Recipe B in [template-fill.md](template-fill.md).

Add a paragraph (full-document JSON, for `from-json --base`; `insert-para` is the byte-preserving alternative):

```python
paras = data["document"]["sections"][0]["paragraphs"]
ref = paras[-1]  # copy a neighbouring paragraph's style references
new_para = {
    "runs": [{"content": {"Text": "추가할 내용입니다."},
              "char_shape_id": ref["runs"][0]["char_shape_id"]}],
    "para_shape_id": ref["para_shape_id"],
    "column_break": False,
    "page_break": False,
}
if "style_ref" in ref:        # optional — copy only if present
    new_para["style_ref"] = ref["style_ref"]
paras.append(new_para)
```

## Large documents

Instead of exporting everything, use `outline` + `read --section N --paras A..B` to read and `to-json --section N` to edit one section at a time. MCP `hwpforge_to_json` returns JSON inline only while the response stays under 1 MB (in practice about 750–800 KB of document JSON); beyond that it fails `OUTPUT_TOO_LARGE` — pass `output_path`. Input limits per interface (file 100 MB, stdin/inline 50 MB, Python `from_bytes` none): [errors.md](errors.md).
