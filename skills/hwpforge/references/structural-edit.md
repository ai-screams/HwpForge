# Grid and Paragraph Edits (`set-cell`, `insert-para`, `delete-para`)

For DOCX input, explicitly import with `convert-docx` / `convert_docx` / `hwpforge_convert_docx`, review conversion warnings, then apply this workflow to the output HWPX. Each edit still enforces its admission checks.

These surfaces edit cells and top-level paragraphs without a JSON round-trip while keeping unrelated content. Admission-approved paragraph edits splice XML and invalidate affected layout caches; supported single-paragraph, single-Text-run direct body-table cell edits preserve source; other cell batches re-encode. `insert-para` and set-cell outside its preserving subset require round-trip-safe inputs and can refuse Hancom-saved documents (`INPUT_NOT_ROUNDTRIP_SAFE` or `INPUT_ENTRIES_NOT_CARRIED`, exit 1). Delete can also remove verified plain or empty top-level body paragraphs from Hancom-saved HWPX. Indexes refer to positions in the input. The source-preserving path accepts one paragraph per request and removes only that paragraph, preserving surviving line caches, table heights, IDs and unrelated part payloads. It removes Preview and its connections with PREVIEW_REMOVED. Documents whose line widths may depend on position retain their original admission error. Saving again in Hancom rebuilds the preview. Unverifiable inputs retain their original admission error and produce no output. For other text changes use `fill` or `to-json --section N` → `patch` ([editing-workflow.md](editing-workflow.md)). They accept documents HwpForge produced and `convert-hwp5` output; set-cell outside its preserving subset refuses one whose reading loses content (`INPUT_NOT_ROUNDTRIP_SAFE`, `CONTENT_LOST field_body` — text inside a bookmark span or a memo field), and `patch` edits it instead. Write to a new file and run the verify loop in SKILL.md after each.

These surfaces edit cells and top-level paragraphs without a JSON round-trip while keeping unrelated content. Admission-approved paragraph edits splice XML and invalidate affected layout caches; supported single-paragraph, single-Text-run direct body-table cell edits preserve source; other cell batches re-encode. Set-cell outside its preserving subset requires round-trip-safe inputs and can refuse Hancom-saved documents (`INPUT_NOT_ROUNDTRIP_SAFE` or `INPUT_ENTRIES_NOT_CARRIED`, exit 1). Delete can also remove verified plain or empty top-level body paragraphs from Hancom-saved HWPX. Indexes refer to positions in the input. The source-preserving path accepts one paragraph per request and removes only that paragraph, preserving surviving line caches, table heights, IDs and unrelated part payloads. It removes Preview and its connections with PREVIEW_REMOVED. Source-preserving deletion refuses documents whose surviving line layout caches cannot be proven safe under position-dependent line widths. Saving again in Hancom rebuilds the preview. After the no-change round-trip comparison or ZIP carry check fails, a refused source-preserving deletion returns the reached paragraph/request rule code (section or paragraph out of range, duplicate target, reference, protected field, page/column break, empty section, or section-properties paragraph). Other refusals keep the admission code (INPUT_NOT_ROUNDTRIP_SAFE, INPUT_ENTRIES_NOT_CARRIED, or its codec code) and append '; source-preserving deletion: <reason>' to the message. Document or section limits can be found first, so even a page-break paragraph can yield either a rule code or an admission code depending on the document. Other paragraphs are not guaranteed to fail for the same reason. Failure produces no output; CLI exit is 2 for protected fields and 1 for other deletion refusals. Refusals with an appended reason use one deletion-specific hint without the preview suffix. For other text changes use `fill` or `to-json --section N` → `patch` ([editing-workflow.md](editing-workflow.md)). They accept documents HwpForge produced and `convert-hwp5` output; set-cell outside its preserving subset refuses one whose reading loses content (`INPUT_NOT_ROUNDTRIP_SAFE`, `CONTENT_LOST field_body` — text inside a bookmark span or a memo field), and `patch` edits it instead. Write to a new file and run the verify loop in SKILL.md after each.

CONTENT_LOST reports information not represented by the input decode. Source-preserving delete succeeds only after separately proving that information survives in the output and does not affect the deletion decision; the original decode warnings remain. This applies only to some losses whose information remains in the source XML (such as per-language character values); this does not generally permit CONTENT_LOST inputs, and unverifiable preservation is refused under the deletion contract above. Input-loss refusals for whole-document re-encoding edits remain in force.

## `set-cell` — table cells by grid address

When every requested cell is in a direct body table with one paragraph and one Text run (including an empty run), and its source location and header can be preserved, set-cell changes only its text slot. Paragraph and table properties and unmodeled source outside the slot survive. Changed values remove existing Preview and its connections with PREVIEW_REMOVED; unchanged values return the original bytes. Input diagnostics appear once and do not imply header repair. If any cell is outside this subset or the text splice is unsupported, the whole file uses the existing round-trip and package-preservation checks and re-encoding. Address errors and verification failures return errors.

A cell containing one paragraph on one line can keep its line-layout cache after a short replacement. Character effects (such as bold, italic or shadow), kerning, emphasis marks and font-space settings exclude a cell from cache preservation. Character width, spacing, relative size and position settings must be present and match across all script groups; missing source evidence or unproven text width also drops the cache.

```bash
hwpforge read form.hwpx --table 0                                          # grid: [r,c] text, merged cells once at their anchor
hwpforge set-cell form.hwpx --table 0 --at "1,2" --text "홍길동" -o out.hwpx
hwpforge set-cell form.hwpx --table 0 --right-of "성명" --text "홍길동" -o out.hwpx
hwpforge set-cell form.hwpx --table 0 --below "비고" --text "" -o out.hwpx   # "" clears
hwpforge set-cell form.hwpx --map cells.json -o out.hwpx                   # batch, all-or-nothing
```

`cells.json` is an array of `{"table":0,"at":{"row":1,"col":2},"text":"…"}`. `--table` is the ordinal from `outline` (document order, 0-based).

| Behaviour          | Detail                                                                                                                        |
| ------------------ | ----------------------------------------------------------------------------------------------------------------------------- |
| Covered coordinate | resolves to its merge anchor; the result reports `requested`, `anchor`, `resolution: "covered_to_anchor"`                     |
| Labels             | NFC + whitespace-normalized exact match; more than one match → `CELL_LABEL_AMBIGUOUS` (use `--at`)                            |
| Refused cells      | a cell holding a table, image or control → `CELL_HAS_NON_TEXT_CONTENT`; outside the grid → `CELL_NOT_FOUND`                   |
| Diff               | `cells` entries; preserved edits change section XML and existing Preview connections; regeneration can also change header XML |

## `insert-para` — add top-level paragraphs

```bash
hwpforge insert-para doc.hwpx --section 0 --anchor 3 --text "추가 문단" -o out.hwpx
hwpforge insert-para doc.hwpx --section 0 --anchor 3 --before --text "앞에 추가" -o out.hwpx
hwpforge insert-para doc.hwpx --section 0 --anchor 3 --text "하나" --text "둘" -o out.hwpx   # contiguous block
```

- New paragraphs inherit the anchor's paragraph and character shape — no style is invented. `--text` is one line of plain text.
- Inserting before the section's first paragraph (it carries the section properties) → `INSERT_BEFORE_SECTION_PROPERTIES`.
- On admission-approved input the inserted paragraphs and those after them have no layout cache. On the source-preserving path only the inserted paragraphs lack it. `to-pdf` skips paragraphs without a cache (`PARAGRAPH_SKIPPED`) until Hancom re-saves the file.

When only the no-change round-trip comparison or ZIP carry check fails, insertion splices only the new paragraphs into the original section XML. Existing paragraphs (line caches, table heights and IDs), the header and unrelated part payloads stay byte-for-byte. New paragraphs have no line layout cache. Preview and its connections are removed with `PREVIEW_REMOVED`.

The source-preserving path refuses numbered, bulleted or outline anchors, unread inline character styles in the anchor's first run, and documents whose existing line caches cannot be proven safe under position-dependent line widths. An out-of-range section or paragraph, an insertion inside a field range, or insertion before the section-properties paragraph returns its rule code when that check is reached. Document or section limits can be found first, so the same request can also return the admission code. Other refusals keep the admission code (`INPUT_NOT_ROUNDTRIP_SAFE`, `INPUT_ENTRIES_NOT_CARRIED`, or its codec code) and append `; source-preserving insertion: <reason>`. Failure produces no output. Refusals with an appended reason use one insertion-specific hint without the preview suffix.

## `delete-para` — remove top-level paragraphs

```bash
hwpforge delete-para doc.hwpx --section 0 --index 5 -o out.hwpx
hwpforge delete-para doc.hwpx --section 0 --index 5 --index 7 -o out.hwpx   # batch
```

Fail-closed refusals (exit 1):

| Code                           | Paragraph                                                               |
| ------------------------------ | ----------------------------------------------------------------------- |
| `REFERENCE_STRANDED`           | carries a bookmark, cross-reference, footnote or other reference target |
| `HARD_BREAK_LOSS`              | carries a hard page/column break                                        |
| `SECTION_PROPERTIES_PARAGRAPH` | is the section's first paragraph                                        |
| `EMPTY_SECTION`                | the deletion would leave the section empty                              |

On a round-trip-safe input, deleting a paragraph that holds an index mark succeeds with an advisory in `warnings` (JSON array; stderr without `--json`). The source-preserving Hancom subset is limited to plain or empty paragraphs.

## Reading the diff of a paragraph edit

Source-preserving deletion retains surviving caches, so `diff` can match the unchanged suffix and report only the removed paragraph. With hwpforge 0.20.2 or later, a header that differs only by older Hancom direct paragraph-measure or tab definitions does not block this path; the header stays byte-for-byte, and decoding may still report `PARAGRAPH_MEASURE_NORMALIZED`.

`diff` first strips the paragraphs that are identical at the start and at the end of the section, then compares the remaining middle by position. Paragraphs compare equal only when their layout cache is equal too. Cache preservation determines how the unchanged suffix matches:

| Input                                      | `insert-para` shows                                                                                                  | `delete-para` shows                                                   |
| ------------------------------------------ | -------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| no layout cache                            | one `added` at the new index                                                                                         | one `removed` at the deleted index                                    |
| with layout cache, admission-approved edit | the paragraphs after the edit point as `changed` (their neighbour's text in their slot), then one `added` at the end | the later paragraphs as `changed`, then one `removed` at the end      |
| with layout cache, source-preserving edit  | one `added` at the insertion index; later paragraphs remain unchanged                                                | one `removed` at the deleted index; later paragraphs remain unchanged |

Both carry a `structure` entry such as `section 0 paragraphs 5 → 6`. In the admission-approved cached case the edit strips the caches after the edit point, so the tail no longer matches. Check that the `changed` texts are the old ones shifted by the number inserted or deleted. For batch edits at several places, do not expect a particular shape; check the `structure` count and that every inserted text appears and every deleted text is gone.

Table rows cannot be added or removed with these commands; that needs `to-json` → edit → `from-json --base` (delete the edited table's cell `addr` fields first).
