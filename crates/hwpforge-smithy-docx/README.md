# hwpforge-smithy-docx

Bounded Transitional Word DOCX decoding into HwpForge Core structure and effective Blueprint styles. This is an input decoder for body editing, with explicit loss diagnostics; it does not write DOCX or promise matching pagination.

## Choose an entry point

Most applications that need HWPX output should use the facade with `ops-docx`:

```toml
[dependencies]
hwpforge = { version = "0.20", features = ["ops-docx"] }
```

```rust,no_run
let source = std::fs::read("report.docx")?;
let imported = hwpforge::ops::convert_docx(&source)?;
for warning in &imported.warnings {
    eprintln!("{warning:?}");
}
std::fs::write("report.hwpx", &imported.bytes)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

`full` alone does not enable DOCX import. For direct access to decoded Core data, use this crate:

```rust,no_run
use hwpforge_smithy_docx::decode_docx;

let source = std::fs::read("report.docx")?;
let decoded = decode_docx(&source)?;
for warning in &decoded.warnings {
    eprintln!("{}: {}", warning.code(), warning.message());
}
// decoded.document: Document<Draft>, before output validation
// decoded.registry: effective styles referenced by the document
// decoded.image_store: imported internal inline PNG/JPEG bytes
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Input and losses

- Imports document titles and authors; author names remain in the output file. Other nonempty properties and custom properties report `document_properties` once per document. Administrative timestamps, the last editor, revision/version, extended properties and thumbnails are omitted without warnings. Invalid optional core properties, including DTD and resource-limit failures, report `DOCX_OPTIONAL_PART_OMITTED` while retaining the body.
- Imports supported paragraphs, effective character/paragraph styles, lists, tables, page settings, internal inline PNG/JPEG images and default header/footer text.
- Imports character width scaling (50–200%), character spacing rounded to an integer percentage of the final font size (ties away from zero), and kerning enabled at or above Word's half-point size threshold; zero disables kerning, overriding inherited settings. Invalid values and spacing outside −50–50% retain loss warnings. Resizing the HWPX text does not reapply Word's fixed spacing in points or kerning threshold, and pair widths can differ by application and font.
  Hancom adds this spacing percentage of each character's own advance after that character. Characters whose advance equals the font size, such as full-width Hangul, match Word's spacing within rounding error. Narrow Latin letters and digits expand or contract less than in Word, in the same direction. Lines with many Latin letters or digits can therefore differ from Word in length and wrapping.
- Records Word's per-character font choices in `CharShape.font_ranges`. HWPX output applies them to language slots and splits text at safe boundaries when one slot needs different fonts. Unsafe splits retain the original fonts with `CONTENT_LOST` (`font_split_unsafe`); unverified output slots retain their original values with `CONTENT_LOST` (`font_slot_unverified`) when correction is needed. Hyperlink fonts change only when the entire display text fits one character style.
- For forced complex-script runs (`cs`/`rtl`), sizes or effects that differ from ordinary text retain the existing projection with `DOCX_SCRIPT_FORMAT_COLLAPSED`. Right-to-left writing order is unsupported. Missing-glyph fallback fonts can differ between Word and Hancom.
- Preserves simple body/table-cell external http/https/mailto hyperlinks with one effective text style, including an http/https address and separately stored `#location`. Mixed-style, internal bookmark and relative targets retain text with target-loss warnings; header/footer hyperlinks retain text only.
- Bookmarks are omitted while the text they mark is retained. User-defined bookmarks are reported as `DOCX_CONTENT_OMITTED` with `bookmark`/`omit`; names starting with `_`, which Word creates itself, are not.
- Outline headings retain their level and omit overlapping list numbers with `DOCX_HEADING_NUMBER_LOST`.
- First-page and even/odd header/footer distinctions use the default content with layout warnings. Ancillary tables, pictures and list markers are omitted. Eligible simple PAGE fields become current-page numbers; other fields retain saved results and warnings.
- Picture descriptions and titles are omitted with `image_description` once per preserved picture when nonempty; values are excluded from diagnostics.
- Floating/external/unsupported pictures are omitted. Unsupported picture effects use the original image box with warnings. Unsupported table borders are approximated and table/cell backgrounds are omitted.
- Content controls retain displayed content without lock, binding or checkbox behavior. Alternate content selects the first Fallback branch with a warning.
- Rejects tracked changes, Strict DOCX, encrypted or malformed packages, unsafe XML, ambiguous field boundaries and exceeded resource limits. Accept tracked changes in Word before retrying.

Word's setting to keep a row together (`cantSplit`) is not preserved in HWPX, so rows can split across pages. `DOCX_UNSUPPORTED_ATTRIBUTE` with `row_cant_split`/`omit` reports this loss; the occurrence count is the number of output rows whose effective setting is enabled after table style inheritance and direct overrides. Conditional table styles are not applied and retain their separate existing warnings.

Warnings preserve first-occurrence order and aggregate by code, loss and action. Each decoder warning exposes its first part/location when known and total occurrence count. Inspect warnings before saving or editing output. No external relationships are fetched. ODT import is not supported.

See the [Word import guide](https://ai-scream.ai/HwpForge/guide/docx-import.html) for interface examples, font placement limits and layout differences.

The decoder preserves Word's original auto line-spacing multiplier and run sizes. HWPX output can approximate eligible unnumbered mixed text with measured fonts, default character width effects and bounded output widths. Explicit line fragments must require the same ratio. Omitted source width or layout effects can leave different line counts; the correction does not restore them. Height changes across fragments add together, and baseline or pagination differences can remain. Editing text, fonts or cell widths can invalidate these conditions; see the [Word import guide](https://ai-scream.ai/HwpForge/guide/docx-import.html#자동-줄-간격) for the supported conditions and limits.

The decoder preserves Word's original minimum line-spacing rule and value.

## Public API

`decode_docx(&[u8]) -> DocxResult<DocxDecoded>` returns `document`, `registry`, `image_store` and `warnings`. `DocxDecoded`, `DocxError`, `DocxWarning`, and error/warning variants are non-exhaustive; downstream matches must allow additional variants and fields. The crate defines no optional features. The facade re-exports the decoder as `hwpforge::docx` under `docx`.

## License

MIT OR Apache-2.0.
