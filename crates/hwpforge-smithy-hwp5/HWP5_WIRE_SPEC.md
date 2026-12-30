# HWP5 Wire Spec (HwpForge-internal)

> Code-grounded snapshot: 2026-06-11
>
> Scope: only what HwpForge's HWP5 decoder/projection currently reads and writes.
> Not a substitute for the official KS X 6101 / Hancom HWP 5.0 reference —
> this document records the **deltas, gotchas, and field-layout discoveries**
> found through hex-inspection of native 한컴 fixtures.

---

## Purpose

The published HWP 5.0 binary spec is incomplete in several places that matter
for round-trip fidelity:

- ParaHeader `[18..22]` carries an `instance_id` that the spec omits.
- CtrlHeader payload offset for instance ID is **family-dependent** (fn/en at 16,
  gso/tbl/eqed at 36) — undocumented.
- Outline heading level bits cap at 3-bit ordinal (0..=6); levels 7~9 live in
  `Style` record name "개요 N".
- ParaShape `property1` outline bits 25-27 are **zero-based**.
- Auto-field SUMMERY `editable` attribute is per-FieldType, not universally `1`.
- HWPTAG_BEGIN offset (+16) for BodyText tags is in the spec but the most common
  parser-side mistake.

This file captures those discoveries with their **source file + line** so future
contributors can verify rather than rediscover.

---

## 1. Container — OLE2 CFB + DEFLATE

- `.hwp` files are OLE2 Compound File Binary (Microsoft CFB).
- Streams of interest:
  - `FileHeader` (256 bytes, never compressed)
  - `DocInfo`, `BodyText/Section{N}`, `Scripts/...`, `DocOptions/...`,
    `BinData/...`, `\x05HwpSummaryInformation` (PropertySet, not record stream)
- Stream compression: **DEFLATE**, no zlib header (raw deflate). Fall back
  to zlib if raw deflate fails (Hancom occasionally emits zlib-wrapped streams).
- Security defaults applied at unpack time: 500MB output cap, 100× max
  compression ratio (decompression bomb guard).

Implementation: `decoder/package.rs`.

---

## 2. Record Encoding (TLV)

All record streams except `FileHeader` and `\x05HwpSummaryInformation` are a
sequence of records:

```
+-- 4-byte packed word (LE) -------------------+--- optional 4-byte size --+
| tag_id (10 bits) | level (10) | size (12)    |  size_ext (if size==0xFFF) |
+----------------------------------------------+----------------------------+
| data (size bytes)                                                         |
+----------------------------------------------+----------------------------+
```

- `tag_id`: 10 bits → max 0x3FF (1023)
- `level`: 10 bits → nesting depth, 0 = top-level
- `size`: 12 bits → if `0xFFF`, the next 4 bytes are the actual size (extended)

Implementation: `schema/record.rs::RecordHeader::parse`.

---

## 3. Tag ID +16 Offset

The KS X 6101 spec documents BodyText tags as `HWPTAG_BEGIN + offset`, where
`HWPTAG_BEGIN = 0x10` (16 decimal). For example:

| Spec name            | Documented value    | Actual byte value |
| -------------------- | ------------------- | ----------------- |
| `HWPTAG_PARA_HEADER` | `HWPTAG_BEGIN + 50` | `0x42` (66)       |
| `HWPTAG_PARA_TEXT`   | `HWPTAG_BEGIN + 51` | `0x43` (67)       |
| `HWPTAG_CTRL_HEADER` | `HWPTAG_BEGIN + 55` | `0x47` (71)       |
| `HWPTAG_MEMO_LIST`   | `HWPTAG_BEGIN + 77` | `0x5D` (93)       |

Our `TagId` enum stores **actual byte values**, not the spec offsets.
This is the most common parser bug — checking `tag_id == 50` instead of
`tag_id == 0x42` silently misses every paragraph in the file.

Implementation: `schema/record.rs::TagId` (comment in source preserves the
`+16 from documented offsets` note).

---

## 4. Tag ID Ranges

| Range        | Stream   | Notes                                      |
| ------------ | -------- | ------------------------------------------ |
| `0x10..0x3F` | DocInfo  | `is_doc_info()`                            |
| `0x42..0x73` | BodyText | `is_body_text()` (note gap at `0x40,0x41`) |

DocInfo and BodyText tags **share the same 10-bit namespace** but never
collide because their value ranges are disjoint.

---

## 5. ParaHeader (`0x42`) — 22-byte Base + 2-byte Optional

```
[0..4]   char_count       u32 LE   # UTF-16 code units
[4..8]   control_mask     u32 LE
[8..10]  para_shape_id    u16 LE
[10]     style_id         u8
[11]     page_break /
         divide_sort      u8
[12..14] char_shape_count u16 LE
[14..16] range_tag_count  u16 LE
[16..18] line_seg_count   u16 LE
[18..22] instance_id      u32 LE   # ← omitted by the spec
[22..24] is_merged_by_track u16 LE # v5.0.3.2+ only (optional)
```

### `instance_id` at `[18..22]`

The spec docs treat `[18..22]` as reserved. **Native 한컴 fixtures carry
a unique per-paragraph `instance_id` here** — used by HWPX cross-ref
`Command` of the form `?#<id>` to look up an Outline-target paragraph.

Pattern observed in native files: `instance_id = (0x42_xx << 16) | counter`,
where the high-16 byte is a session prefix and the low-16 is a monotonic
counter. HwpForge preserves the raw u32 value rather than trying to
reconstruct the prefix scheme.

Source: `schema/section.rs::Hwp5ParaHeader::parse`.

---

## 6. CtrlHeader (`0x47`) — Family-Aware Payload

The first 4 bytes of every CtrlHeader payload are the `ctrl_id` (LE u32 in
the stream, but conventionally read as BE-ASCII so e.g. `0x7462_6C20` reads
as `"tbl "`).

After the `ctrl_id`, the payload layout **depends on the family**:

### 6.1 Family-aware `instance_id` offset

| `ctrl_id`              | Family                | `instance_id` offset |
| ---------------------- | --------------------- | -------------------- |
| `0x666E_2020` (`fn`)   | Footnote              | `data[16..20]`       |
| `0x656E_2020` (`en`)   | Endnote               | `data[16..20]`       |
| `0x6773_6F20` (`gso`)  | Drawing shape         | `data[36..40]`       |
| `0x7462_6C20` (`tbl`)  | Table                 | `data[36..40]`       |
| `0x6571_6564` (`eqed`) | Equation              | `data[36..40]`       |
| (others)               | head/foot/secd/cold/… | absent (use `0`)     |

Source: `decoder/section.rs::extract_ctrl_header_instance_id`.

**The spec does not document this** — it was found by hex-searching
BodyText for HWPX `target_id` values and dumping `±32` bytes around
each match.

### 6.2 Practical implication

HWPX `<hp:footNote instId="...">` / `<hp:pic id="...">` etc. round-trip
correctly only if you read the instance_id from the family-correct
offset. Reading offset 36 for a footnote returns garbage.

### 6.3 `cold` (column definition / 다단)

The `cold` ctrl (`CTRL_ID_COLUMN_DEF`, `0x636F_6C64`) defines a section's
multi-column (다단) layout. Payload after the 4-byte ctrl_id:

```
[4..6]  u16 property
          bits 0-1  : column type (0 = 일반다단/NEWSPAPER)
          bits 2-9  : column count
          bits 10-11: direction
          bit 12    : same_width (1 = equal widths, no per-column list)
[6..8]  u16 column gap (HWPUNIT)
        count×u16 per-column widths — only when same_width == 0
[+2]    u16 reserved (spec-undefined)
[+0]    Border (구분선, 6 bytes):
          [0]    u8  line kind (Hwp5BorderLineKind code; 0=없음, 1=실선,
                                 2=점선, 8=이중선)
          [1]    u8  width index (한글 16-step table; 9 = 0.7 mm)
          [2..6] u32 color (COLORREF 0x00BBGGRR)
```

Single-column sections still emit a `cold` ctrl with count 1; HwpForge
only carries `col_count >= 2` into `Section.column_settings`
(`ColumnSettings::equal_columns`). The encoder's `build_col_pr_xml`
emits `<hp:colPr colCount=N sameSz="1" sameGap=...>`. Verified
byte-identical to a native 2-column fixture (`colCount="2"
sameGap="2268"`).

The Border block carries the **column separator line** (`<hp:colLine>`).
Projection maps `kind → BorderLineType`, `width index → mm`, and
`COLORREF → Color` into `ColumnSettings.col_line` (a `ColumnLine`).
Verified byte-identical against the native column-separator document saved by Hancom: cold
bytes `… 08 09 CA 56 A7 00` → `<hp:colLine type="DOUBLE_SLIM"
width="0.7 mm" color="#CA56A7"/>`. Source: `decoder/section/mod.rs`
(`Hwp5ColumnDef` + `Hwp5ColumnBorder`) + `projection/mod.rs` section loop
(`hwp5_col_border_kind_to_line_type` / `hwp5_border_width_mm` /
`colorref_to_color`).

---

## 7. ParaShape `property1` Bit Layout

HWP5 packs paragraph properties into a single u32. The bits HwpForge
currently reads:

| Bits  | Meaning                                            | Notes                                |
| ----- | -------------------------------------------------- | ------------------------------------ |
| 2-4   | alignment (LEFT/CENTER/RIGHT/JUSTIFY/…)            | 3-bit enum                           |
| 23-24 | list family (`numbered`/`bullet`/`outline`/`none`) | 2-bit                                |
| 25-27 | outline level                                      | **3-bit ZERO-BASED ordinal (cap 6)** |

### Outline level off-by-1

`Hwp5RawParaShape::heading_level()` originally applied `saturating_sub(1)`,
treating bits 25-27 as 1-based. **Native fixtures prove bits 25-27 are
zero-based**: an Outline level-1 paragraph stores `0b000`, level-7 stores
`0b110`. The correct extraction is:

```rust
pub fn heading_level(&self) -> u8 {
    ((self.property1 >> 25) & 0b111) as u8  // 0..=6
}
```

### Outline levels 7~9 via Style "개요 N"

3 bits can only express ordinals 0..=6 — so HWP5 cannot store levels 7,
8, or 9 in `property1` directly. **Native 한컴 represents level 7~9 in
the `Style` record's Korean name "개요 N" (or English "Outline N")**,
where `N-1` is the HWPX level.

Implementation: `style_store.rs::apply_outline_style_level_overrides` runs
silently after the base ParaShape conversion. Pattern match against
`"개요 N"` / `"Outline N"` style names; if `heading_type == Outline`,
override the paraPr's `heading_level` to `N - 1`. paraPr id 자체에 의존하지 않고
`heading_type == Outline` 인 paraPr 만 override.

HWPX-side: no `hp10` namespace switch wrapping needed — 한컴 reads
levels 7/8/9 directly without `hp10` (visually verified on a native
fixture with 10 levels).

---

## 8. Inline Control Characters in `ParaText`

`ParaText` (`0x43`) is a flat UTF-16LE stream. Code points `0x00..0x1F`
are control markers — most carry **14 bytes (7 u16) of inline `extra`
metadata** immediately following the marker code point.

| Marker       | Meaning                            | `extra` |
| ------------ | ---------------------------------- | ------- |
| `0x02`       | Section/column definition boundary | 14 B    |
| `0x03`       | Field begin                        | 14 B    |
| `0x04`       | Field end                          | 14 B    |
| `0x09`       | Tab (carries width/leader/type)    | 14 B    |
| `0x0A`       | Soft line break                    | none    |
| `0x0B`       | Object/control ref (most common)   | 14 B    |
| `0x0C`       | Extended control ref               | 14 B    |
| `0x0D`       | Paragraph break                    | none    |
| `0x0E..0x15` | Various extended control markers   | 14 B    |
| `0x16`       | IndexMark inline marker            | 14 B    |
| `0x18`       | (other)                            | varies  |

The `extra[0..4]` slot inside a 14-byte block usually carries an LE-stored
ctrl_id. Read it as **BE-ASCII** to identify the marker family:

```rust
fn ctrl_id_from_inline_extra_bytes(extra: &[u8; 14]) -> u32 {
    u32::from_be_bytes([extra[3], extra[2], extra[1], extra[0]])
}
```

Source: `schema/section.rs::ctrl_id_from_inline_extra_bytes`.

---

## 9. CTRL_ID Magic Constants

`ctrl_id` is a BE-ASCII 4-byte tag — a **type discriminator**, not an
instance ID. The schema crate stores them as `u32` (BE-ASCII numeric value).

| Constant                  | Hex           | ASCII  |
| ------------------------- | ------------- | ------ |
| `CTRL_ID_TABLE`           | `0x7462_6C20` | `tbl`  |
| `CTRL_ID_HEADER`          | `0x6865_6164` | `head` |
| `CTRL_ID_FOOTER`          | `0x666F_6F74` | `foot` |
| `CTRL_ID_SECD`            | `0x7365_6364` | `secd` |
| `CTRL_ID_FOOTNOTE`        | `0x666E_2020` | `fn`   |
| `CTRL_ID_ENDNOTE`         | `0x656E_2020` | `en`   |
| `CTRL_ID_GSO`             | `0x6773_6F20` | `gso`  |
| `CTRL_ID_EQED`            | `0x6571_6564` | `eqed` |
| `CTRL_ID_MEMO`            | `0x2575_6E6B` | `%unk` |
| `CTRL_ID_DUTMAL`          | `0x7464_7574` | `tdut` |
| `CTRL_ID_COMPOSE`         | `0x7463_7073` | `tcps` |
| `CTRL_ID_INDEXMARK`       | `0x6964_786D` | `idxm` |
| `CTRL_ID_CLICK_HERE`      | `0x2563_6C6B` | `%clk` |
| `CTRL_ID_FIELD_SUMMERY`   | `0x2573_6D72` | `%smr` |
| `CTRL_ID_FIELD_DATE_CODE` | `0x2564_7465` | `%dte` |
| `CTRL_ID_FIELD_PATH`      | `0x2570_6174` | `%pat` |
| `CTRL_ID_FIELD_CROSSREF`  | `0x2578_7266` | `%xrf` |
| `CTRL_ID_ATNO`            | `0x6174_6E6F` | `atno` |
| `CTRL_ID_HYPERLINK`       | `0x2568_6C6B` | `%hlk` |
| `CTRL_ID_BOOKMARK_SPAN`   | `0x2562_6D6B` | `%bmk` |
| `CTRL_ID_BOOKMARK_POINT`  | `0x626F_6B6D` | `bokm` |
| `CTRL_ID_COLUMN_DEF`      | `0x636F_6C64` | `cold` |
| `CTRL_ID_PAGE_NUMBER`     | `0x7067_6E70` | `pgnp` |
| `CTRL_ID_MEMO_INLINE`     | `0x2525_6D65` | `%%me` |

**Note**: these constants live in `crate::ctrl_ids` (single source of
truth). Names are canonicalised to wire-name-first
(`SECD`, `ATNO`) or `FIELD_*` family for `%`-class auto fields; the
backward-compat aliases (`SECTION_DEF`, `CROSSREF`,
`FIELD_INLINE_PAGE`, `INDEXMARK_INLINE`, `INLINE_AUTONUM`) were
later removed.

Naming conventions observed:

- `%xxx` (`0x25...`): "field" / "command" family (date, path, summary, click-here,
  crossref, hyperlink, bookmark-span, memo)
- 4-letter all-ASCII (`tbl`, `head`, `gso`, `eqed`, …): structural object
- `t` prefix (`tdut`, `tcps`): typography family
- `%unk` (`0x2575_6E6B`): Memo with a sentinel-looking name, **not** unknown.

---

## 10. GSO (`gso`) Shape Sub-records

A `gso` CtrlHeader is followed by **nested sub-records** at deeper `level`s.
The schema parses these by family:

| Sub-tag | Hex                                | Family                                                                              |
| ------- | ---------------------------------- | ----------------------------------------------------------------------------------- |
| `0x4C`  | SHAPE_COMPONENT → `ShapeComponent` | Shape component header                                                              |
| `0x4E`  | `ShapeComponentLine`               | line / connect-line discriminated by leading 4-byte type tag (`$col` = ConnectLine) |
| `0x4F`  | `ShapeComponentRect`               | rectangle                                                                           |
| `0x50`  | `ShapeComponentEllipse`            | ellipse + arc (arc inferred via `hasArcPr=1`)                                       |
| `0x51`  | `ShapeComponentArc`                | (rarely emitted directly; usually inferred from `0x50`)                             |
| `0x52`  | `ShapeComponentPolygon`            | polygon (close with first vertex repeated)                                          |
| `0x53`  | `ShapeComponentCurve`              | curve / spline                                                                      |
| `0x54`  | `ShapeComponentOle`                | OLE container (chart, or a general embedded object, §30)                            |
| `0x55`  | `ShapePicture`                     | picture / image                                                                     |
| `0x56`  | `ShapeContainer`                   | group container                                                                     |
| `0x5A`  | `ShapeTextArt`                     | TextArt (글맵시) — see §10.1                                                        |

ConnectLine vs Line (both `0x4E`): differentiated by the leading 4-byte
type tag on the parent `ShapeComponent` (`0x4C`) — `"$col"` discriminator
for ConnectLine.

> **`0x56 ShapeContainer` is a dead `TagId` entry** — 한컴 encodes a group as a
> `ShapeComponent` (`0x4C`) with the `"$con"` type tag, NOT `0x56`.
> **`0x5A ShapeTextArt` IS used** (TextArt), nested under a `ShapeComponent`
> (`0x4C`) carrying the `"$tat"` type tag — see §10.1.

### 10.1 TextArt (`<hp:textart>`, comp_type `"$tat"` + `0x5A`)

TextArt (글맵시 — warped decorative text, like WordArt) is a `gso` shape whose
`ShapeComponent` (`0x4C`) carries comp_type `"$tat"` (raw bytes
`74 61 74 24`) wrapping a `ShapeTextArt` (`0x5A`) sub-record:

```
gso CtrlHeader (0x47 'gso ')               ← offset / size geometry
  └─ ShapeComponent (0x4C, comp_type "$tat")  ← shape-common block
       └─ ShapeTextArt (0x5A)                  ← textart payload
```

**`0x5A` payload layout** (little-endian; parsed by `Hwp5ShapeTextArt::parse`):

| bytes     | field                                                  |
| --------- | ------------------------------------------------------ |
| `[0..32]` | `pt0..pt3` — four `(i32 x, i32 y)` corner points       |
| BSTR      | `text` (u16 unit-count prefix + UTF-16LE body)         |
| BSTR      | `font_name`                                            |
| BSTR      | `font_style` (e.g. `"보통"`)                           |
| `u32`     | `font_type` (`1` = TTF)                                |
| `u32`     | `text_shape` (`0..=54` enum — see table below)         |
| `u32`     | `line_spacing` (percent)                               |
| `u32`     | `char_spacing` (percent)                               |
| `u32`     | `align` (`0` = LEFT)                                   |
| `[+20]`   | shadow (type / offsetX / offsetY) + reserved (ignored) |

The HWPX `<hp:textartPr scaMatrix>` (the visual squish) is **not** read from
the wire — it is computed as `curSz / orgSz` (`width/14173`, `height/14173`),
matching native byte-for-byte.

**`text_shape` enum** (HWP5 integer = grid reading-order position; HWPX string
read from native `.hwpx`): `0` PARALLELOGRAM, `1` INVERTED_PARALLELOGRAM,
`2` INVERTED_UPWARD_CASCADE, `3` INVERTED_DOWNWARD_CASCADE, `4` UPWARD_CASCADE,
`5` DOWNWARD_CASCADE, `6` REDUCE_RIGHT, `7` REDUCE_LEFT, `8` ISOSCELES_TRAPEZOID,
`9` INVERTED_ISOSCELES_TRAPEZOID, `10` TOP_RIBBON_RECTANGLE,
`11` BOTTOM_RIBBON_RECTANGLE, `12` CHEVRON_DOWN, `13` CHEVRON, `14` BOW_TIE,
`15` HEXAGON, `16` WAVE1, `17` WAVE2, `18` WAVE3, `19` WAVE4,
`20` LEFT_TILT_CYLINDER, `21` RIGHT_TILT_CYLINDER, `22` BOTTOM_WIDE_CYLINDER,
`23` TOP_WIDE_CYLINDER, `24` THIN_CURVE_UP1, `25` THIN_CURVE_UP2,
`26` THIN_CURVE_DOWN1, `27` THIN_CURVE_DOWN2, `28` INVERSED_FINGERNAIL,
`29` FINGERNAIL, `30` GINKO_LEAF1, `31` GINKO_LEAF2, `32` INFLATE_RIGHT,
`33` INFLATE_LEFT, `34` INFLATE_UP_CONVEX, `35` INFLATE_BOTTOM_CONVEX,
`36` DEFLATE_TOP, `37` DEFLATE_BOTTOM, `38` DEFLATE, `39` INFLATE,
`40` INFLATE_TOP, `41` INFLATE_BOTTOM, `42` RECTANGLE, `43` LEFT_CYLINDER,
`44` CYLINDER, `45` RIGHT_CYLINDER, `46` CIRCLE, `47` CURVE_DOWN, `48` ARCH_UP,
`49` ARCH_DOWN, `50` SINGLE_LINE_CIRCLE1, `51` SINGLE_LINE_CIRCLE2,
`52` TRIPLE_LINE_CIRCLE1, `53` TRIPLE_LINE_CIRCLE2, `54` DOUBLE_LINE_CIRCLE.
(Source: `TEXTART_SHAPE_NAMES` in `schema/section.rs`, derived by pairing a
native 56-textart fixture's wire integers with the 한컴-emitted HWPX strings.)

### Group / 묶음 객체 (`<hp:container>`, flat and nested)

A group is NOT a distinct tag. It is a `ShapeComponent` (`0x4C`) whose
4-byte comp_type discriminator is `"$con"` (same mechanism as `"$col"` /
`"$rec"` / `"$ell"`). Its **child shapes are deeper-level `ShapeComponent`
records**, each carrying its own shape sub-record (`0x4F`/`0x50`/…) + optional
`LIST_HEADER` + `PARA_HEADER` drawText. Children may themselves be `"$con"`
(nested group, `$con`-in-`$con`) — the decoder recurses these to arbitrary
depth (up to `GSO_GROUP_MAX_DEPTH`, beyond which a nested group degrades to
`Unknown` with a warning).

The decoder routes this with a scope stack (`GsoGroupBuilder` /
`GsoChildBuilder`, modeled on `table_stack`), because the gso scope was a
flat single-shape state machine (`classify_gso_control` requires
`payload_count == 1`). The live child is a `GsoActiveChild` enum:
`Leaf(GsoChildBuilder)` for a flat shape, or `Nested(Box<GsoGroupBuilder>)`
for a nested `$con` (boxed to break the `GsoGroupBuilder → GsoActiveChild →
GsoGroupBuilder` type cycle). A nested child's records recurse into its own
builder; the parent's depth-based close rule is identical for both arms.

Recursion threads through all four layers: projection
(`projection/group.rs`: `project_child` → `project_nested_group`, each child
folded by the Core geometry definition),
layout-hint collection (`collect_group_child_layout_hints` recurses so the
inner group's drawText `<hp:p>` get hints — otherwise the section patcher
underflows), HWPX encoder (`encode_group_child_xml` early-returns into
`encode_group_to_xml`, with `groupLevel` incremented +1 per nesting), and
HWPX decoder (`HxContainer.containers: Vec<HxContainer>` +
`decode_container` recursion under a `MAX_NESTING_DEPTH` = 32 guard).

**Child geometry layout** (group-relative, from the child's own
`ShapeComponent` common header — NOT the gso CtrlHeader, which children lack):

| bytes      | field                  |
| ---------- | ---------------------- |
| `[0..4]`   | comp_type (`$rec`/…)   |
| `[4..8]`   | x offset (i32 LE)      |
| `[8..12]`  | y offset (i32 LE)      |
| `[12..16]` | grouping/version flags |
| `[16..20]` | width (u32, orgSz)     |
| `[20..24]` | height (u32, orgSz)    |

Source: `Hwp5ShapeComponentGeometry::parse_from_shape_component`. Derived by
correlating a native grouped-shape fixture's child bytes with the 한컴-emitted
`<hp:offset>`/`<hp:orgSz>` in the `.hwpx` pair.

**Rendering block and matrix chain** (`Hwp5ShapeRender::parse`). The same
header goes on: `[12..14]` group level (u16), `[14..16]` version, `[16..24]`
initial size (= HWPX `orgSz`), `[24..32]` current size (`curSz`), `[32..36]`
flags, `[36..38]` angle (i16), `[38..46]` rotation centre, `[46..48]` pair
count (u16), then `transMatrix` and `(scaMatrix, rotMatrix)` × pair count,
each 6 × f64 — the same chain as HWPX `<hp:renderingInfo>`. Every group child
in the HWP5 documents examined has pair count = group level + 1. The
component right under a top-level `gso` CtrlHeader writes its type tag twice
(`[0..4]` = `[4..8]`), shifting every field by four bytes; children write it
once. A local point lands in the outermost group's space at
`T · R1 · S1 · … · Rn · Sn · p` (last pair = the shape's own, first pair =
the outermost group's); the outermost space's origin is the group's page
position, not the minimum of the group's own transformed frame (F9: frame
from (−1680, −3359), shapes from (−1679, 0), Hancom's ungroup at pos + chain).
Drawing shapes follow the chain with line information (13 bytes) and a fill
kind u32 (bit 0 = colour + hatch, pattern kind i32 at +12 with `-1` = none;
bit 1 = picture; bit 2 = gradient — the `DocInfo` border-fill layout).

**Groups outside body paragraphs.** A `gso` in a table cell paragraph or in
another object's text (a text box, a header or footer) is collected by the
single-shape `InlineGsoContext`; when its first `ShapeComponent` right under
the control header is `$con` (type tag written twice), the same
`GsoGroupBuilder` as in body paragraphs takes every deeper record. Before,
the single-shape path folded such a group into one shape the size of the
group (when one payload kind appeared) or dropped it as `Unknown` (such
groups occur in table cells of Hancom-saved documents). A group in a text
box that itself sits in a cell or header is still not reached (the inline
context keeps no paragraphs), nor one on a master page.

**Child record levels.** A child's own shape sub-records and `LIST_HEADER` /
`PARA_HEADER` sit one level below its `ShapeComponent`; its paragraphs'
`PARA_TEXT` / `PARA_CHAR_SHAPE` / `PARA_LINE_SEG` and inline `CtrlHeader`s two
levels below. Deeper records belong to an object inside the child's text (a
table and its cells, a picture's own `ShapeComponent` / `ShapePicture`) and
must not be read as the child's (F2: a picture in a grouped text box made the
text box classify as two payloads and drop).

**HWPX positioning gotcha**: 한컴 places a `<hp:container>` child by its
`<hc:transMatrix>` **translation** (`e3` = x, `e6` = y), NOT by `<hp:offset>`
(native carries both with the same value; an identity matrix renders every
child at the group origin → overlap). Container children also omit the
top-level `<hp:sz>`/`<hp:pos>` and emit `<hp:curSz>` `0×0` (size from
`<hp:orgSz>`). The container itself owns the single `<hp:sz>`/`<hp:pos>`.

---

## 11. Equation (`eqed`) + `EQEDIT` (`0x58`)

`eqed` CtrlHeader emits the equation's shape metadata. The script (LaTeX-like
HWP equation syntax) lives in a **separate** `HWPTAG_EQEDIT` (`0x58`) record
that follows the eqed CtrlHeader at the same level.

Pairing logic: the decoder buffers a `pending_eqed` state when `eqed` is
seen, then attaches the next `EQEDIT` record's script payload. The same
pattern is used for `%unk` MEMO (paired with `MEMO_LIST` 0x5D)
and `%clk` ClickHere (paired with `CtrlData` 0x57 at `lvl=2`).

---

## 12. Memo Cluster (`%unk` + `HWPTAG_MEMO_LIST` 0x5D)

The Memo control uses ctrl_id `0x2575_6E6B` (`%unk`) — **literally the
ASCII string "unk"** with `%` prefix. Despite the name, this is the
canonical Memo discriminator, not a fallback for unknown ctrls.

Anchor positioning: inline marker is `CTRL_ID_MEMO_INLINE`
(`0x2525_6D65`, "%%me"), distinct from the CtrlHeader id. The inline
marker positions the memo anchor; the CtrlHeader+MemoList carry the
content.

7 parameters carried as `<hp:parameters>`:
`editable`, `dirty`, `zorder`, `field_id`, `begin_id_ref`, `name`,
`meta_tag`.

---

## 13. BSTR (Length-Prefixed UTF-16) Field Commands

ClickHere/Auto fields encode their command + name as **back-to-back
length-prefixed UTF-16LE strings** sometimes called "split-leader BSTR":

```
[len_u16:2][utf16_units:2*len][len_u16:2][utf16_units:2*len]
```

- First BSTR = `command` (e.g. `Clickhere:set:N:`, `Format=`, …)
- Second BSTR = `name` (display label / hint)

ClickHere (`%clk`) additionally pairs with a sub-record
`0x57` (`CtrlData`) at `lvl=2` for trailing metadata. The same BSTR
encoding is used by Compose (`tcps`), Dutmal (`tdut`), and IndexMark
(`idxm`) through a shared split-leader BSTR helper.

### Dutmal (`tdut`) tail words

After the split-leader `main_text` + length-prefixed `sub_text`, the
`tdut` payload carries five u32 LE tail words. Offsets pinned by the
one-knob-per-paragraph phonetic-guide document saved by Hancom
(payload differences against a baseline):

| tail offset | field      | values observed                                             |
| ----------- | ---------- | ----------------------------------------------------------- |
| `[0..4]`    | `pos_type` | 0=TOP, 1=BOTTOM (2/3 = RIGHT/LEFT per projection mapping)   |
| `[4..8]`    | `sz_ratio` | percent; 0=auto (한컴 renders auto ≈50%)                    |
| `[8..12]`   | `option`   | mirrored verbatim (semantics unpinned)                      |
| `[12..16]`  | reserved   | constant 0 (styleIDRef candidate — unattributed)            |
| `[16..20]`  | `align`    | **1=LEFT, 2=RIGHT, 3=CENTER** — note CENTER is `3`, not `0` |

Unknown align codes project to CENTER with a `ProjectionFallback`
warning. Source: `schema/section.rs::Hwp5DutmalControl`.

### Compose (`tcps`) layouts + decoration glyph

The full 14-circleType × 2-composeType matrix
(overlapping-character shapes saved by Hancom) observed
two layouts with two-character inputs:

- `0x0003` (unpacked) — text fully in body; `properties.high` holds a
  decoration glyph that is a pure 1:1 function of the body-trailer
  `circleType`: CHAR→U+3000, ◯●□■△▲☼◇◆▢♲♺♻ for the 13 shape kinds
  in OWPML enum order. No independent information → decoder ignores it.
- `0x0002` (packed) — `composeText[0]` in `properties.high`; observed
  on exactly one matrix cell (`CHAR + OVERLAP`).

The purpose-made document with overlapping characters and links
also has unpacked `efg`: `properties.low=4`, `properties.high=0x25C6`
(◆), followed by three UTF-16 units and the fixed 44-byte trailer.
Its Hancom HWPX twin has `composeText="efg"` and
`circleType="SHAPE_REVERSAL_RHOMBUS"`. For values above 3, the decoder
requires `properties.low == body_text_utf16_units + 1` (the decoration
glyph contributes one unit). Existing 2/3 behavior is preserved;
inconsistent longer lengths still fall back to Unknown.
Source: `schema/section.rs::Hwp5ComposeControl`.

### IndexMark (`idxm`) surrogate split + trailer

The split-leader packing **does split surrogate pairs**: an
emoji-leading primary stores the high surrogate alone in
`properties.high` and the low surrogate as the first body unit
(index-mark document with surrogate characters:
`emoji-first` → header `U+D83D`, body starts `00 DE`).
`parse_split_leader_utf16` collects all units before UTF-16
validation, so the pair reassembles correctly — verified end-to-end
(all five variants round-trip with emoji intact, zero warnings).

The trailing 4 bytes remain constant sentinels on every observation
(`0x00000000` on HWPX→HWP5 round-trip saves, `0xFFFFFFFF` on
hand-authored native) — no varied information, no HWPX carrier
element, and no HWP5 re-encoder to feed; raw carry stays deferred
until a re-encoder exists (YAGNI, now backed by observation).

### Allocation caps (defensive)

Length prefixes are `u16` (0..65535). Without a cap, a malicious file
could trigger 128KB allocations per BSTR. HwpForge enforces:

| Constant                      | Cap (u16 units) | Effective bytes |
| ----------------------------- | --------------- | --------------- |
| `MAX_CLICKHERE_COMMAND_UNITS` | 32 * 1024       | 64 KB           |
| `MAX_CLICKHERE_NAME_UNITS`    | 2 * 1024        | 4 KB            |
| `MAX_SUMMERY_COMMAND_UNITS`   | 1024            | 2 KB            |
| `MAX_DATECODE_COMMAND_UNITS`  | 1024            | 2 KB            |
| `MAX_DUTMAL_TEXT_UNITS`       | 1024            | 2 KB            |
| `MAX_INDEXMARK_KEY_UNITS`     | 1024            | 2 KB            |

Checks run **before** `Vec::with_capacity` to prevent OOM-by-allocation,
not just OOM-by-fill. See `schema/section.rs` for each cap site.

---

## 14. Cross-Reference Command Wire (`%xrf`)

CrossRef Command is an 8-parameter Hancom-canonical format, **not** the
5-parameter form sometimes shown in spec excerpts. Layout:

```
?<target>;N1;N2;N3;N4;<Fiexde>;<Prop>;<Command>;
```

- `target` — semantic object key (e.g. `pageNum`, `figureNum`, bookmark name)
- `N1..N4` — Hancom internal counters / target IDs
- `Fiexde`, `Prop`, `Command` — Hancom-specific control fields

CrossRef is carried as a typed
`Hwp5CrossRefControl`, not a lossy surrogate.

### RefContentType semantic note

`ContentType` is **interpreted relative to `RefType`**:

| `RefType` | `ContentType=Contents` means |
| --------- | ---------------------------- |
| Bookmark  | bookmark **name** (display)  |
| Figure    | caption **body text**        |
| Table     | caption **body text**        |
| Footnote  | footnote **body text**       |

Do **not** invent a flat `BookmarkName` enum or treat `Contents` as a
universal "body" semantic — it's overloaded by `RefType`.

---

## 15. Style Record (`0x1A`) — Outline Name Encoding

The Style record carries a UTF-16LE name (and English/Korean variants).
Hancom encodes outline-level intent in the **Korean** name:

| Style name pattern    | HWPX level | Notes                   |
| --------------------- | ---------- | ----------------------- |
| `개요 1`              | 0          | "Outline 1"             |
| `개요 2`              | 1          |                         |
| ...                   | ...        |                         |
| `개요 9`              | 8          |                         |
| `개요 10`             | 9          | (10 levels total)       |
| `Outline 1` (English) | 0          | English fallback (rare) |

Levels 1~7 are also expressible via ParaShape bits 25-27 (zero-based);
levels 8~10 are **only** expressible via Style name. Hancom is consistent
about this — never mixes the two for the same paragraph.

---

## 16. SummaryInformation (`\x05HwpSummaryInformation`)

Standard Microsoft Office **PropertySet** stream — not the HWP5 TLV
record format. Layout:

```
[BOM_LE: 2 bytes 0xFFFE]
[version: 2 bytes]
[os_marker: 4 bytes]
[clsid: 16 bytes]
[section_count: 4 bytes]   # HwpForge accepts only 1 (cap)
[section entries...]
[property table + values]
```

VT types HwpForge handles:

| VT            | Hex      | Meaning                                   |
| ------------- | -------- | ----------------------------------------- |
| `VT_LPSTR`    | `0x001E` | length-prefixed ASCII                     |
| `VT_LPWSTR`   | `0x001F` | length-prefixed UTF-16LE                  |
| `VT_FILETIME` | `0x0040` | Windows FILETIME (100ns since 1601-01-01) |

### Hancom custom PIDs

Standard PropertySet PIDs (Title=2, Author=4, Keywords=5, Comments=6,
LastSavedBy=8, CreatedTime=12, LastSavedTime=13) are joined by Hancom
custom PIDs:

| PID    | Meaning               |
| ------ | --------------------- |
| `0x14` | Hancom custom field 1 |
| `0x15` | Hancom custom field 2 |

FILETIME → ISO 8601 conversion is hand-rolled (no `chrono` dependency
in foundation).

### Defenses

- Section count cap (>1 rejected) — defeats classic PropertySet payload-cycle DoS
- Property offset monotonicity check — defeats cyclic-reference DoS
- UTF-16LE BOM strip (Hancom emits BOM in `VT_LPWSTR` payloads sometimes)
- `sec_start + 8` bounds check uses `checked_add` (32-bit/wasm panic guard)

Source: `schema/summary_info.rs`.

---

## 17. SUMMERY Field `editable`

The HWPX `<hp:fieldBegin>` element has an `editable` attribute. Earlier
HwpForge emitted `"1"` universally; **native 한컴 emits per-FieldType**:

| FieldType      | `editable` |
| -------------- | ---------- |
| `Author`       | `"0"`      |
| `Title`        | `"0"`      |
| `LastSavedBy`  | `"1"`      |
| `CreatedTime`  | `"1"`      |
| `ModifiedTime` | `"1"`      |
| `ClickHere`    | `"1"`      |

Implementation: `foundation/enums.rs::FieldType::hwpx_editable()`.

Note: SUMMERY (a typo in the original spec — meant "SUMMARY") is the
HWPX `type=` attribute for these document-metadata fields. We preserve
the misspelling for byte-identical compatibility.

### Field body cached value

SUMMERY/PATH fields carry their **resolved value** in the body between
`<hp:fieldBegin>` and `<hp:fieldEnd>` (e.g. `<hp:t>SoeBuri</hp:t>`, the
locale-formatted date, the absolute path). An **empty** body triggers
한컴's "낮은 보안 수준 복구" warning on open + leaves a blank placeholder
until the user saves.

The value is present in the HWP5 source `BodyText/Section0` ParaText, in
the FieldBegin..FieldEnd span. Projection accumulates it into
`ActiveField::{SummaryField,DateCodeField,PathField}.display_text`
(capped at `MAX_FIELD_DISPLAY_TEXT_UNITS = 4096` — body text bypasses the
BSTR command caps), carries it on the matching `Control` variant, and the
HWPX encoder emits it as the body `<hp:t>`.

> **Supersedes the earlier empty-body emit.** That version emitted an _empty_ body
> after observing a _synthesized_ ISO date (`2026-06-06`) — locale-
> mismatched against 한컴's `2026년 6월 …` — get rejected as corrupted
> content. But an empty body **also** triggers the warning (the warning
> remained). Byte-diff + 한컴 실측 (2026-06-13) proved native 한컴 carries the
> verbatim locale value and opens cleanly; carrying the HWP5 source's own
> cached render (NOT a synthesized value) reproduces that. A trailing
> `<hp:t/>` _after_ `fieldEnd` is a separate, still-required element.

한컴 recomputes editable fields (`editable="1"`: LastSavedBy/CreatedTime/
ModifiedTime/PATH) on save, so the carried value is the cached render at
HWP5 save time — exactly what native 한컴 HWPX itself stores.

---

## 18. `linesegarray` Synthesis

HWPX expects every paragraph to have a `<hp:linesegarray>` element.
HWP5 paragraphs that lack a `ParaLineSeg` (`0x45`) sub-record (common
for empty / page-break paragraphs) must still emit a default lineseg
or 한컴 raises "낮은 보안 수준 복구" warning at open time.

HwpForge fills missing linesegs with a synthetic default:

```
vertsize    = 1000
textheight  = 1000
baseline    = 850
spacing     = 600
horzsize    = 42520
flags       = 393216    (0x6_0000)
```

These values match what 한컴 itself emits for empty paragraphs.

Source: `layout_hint_patch.rs::write_linesegarray`.

---

## 19. Reference Map (where the wire knowledge lives)

| Topic                            | File / Symbol                                                        |
| -------------------------------- | -------------------------------------------------------------------- |
| Record header / TagId            | `schema/record.rs`                                                   |
| ParaHeader + `instance_id`       | `schema/section.rs::Hwp5ParaHeader`                                  |
| CtrlHeader family-aware offsets  | `decoder/section.rs::extract_ctrl_header_instance_id`                |
| Inline `0x02..0x16` markers      | `schema/section.rs::Hwp5ParaText::parse`                             |
| CTRL_ID constants                | `decoder/section.rs`, `projection.rs`, `schema/section.rs`           |
| GSO sub-record parsing           | `decoder/section.rs::NestedSubtreeContext`                           |
| Eqed/EqEdit pairing              | `decoder/section.rs` (`pending_eqed` state)                          |
| Memo cluster                     | `decoder/section.rs` (`Hwp5MemoControl`) + `projection.rs`           |
| ClickHere BSTR + allocation caps | `schema/section.rs::Hwp5ClickHereControl`                            |
| SUMMERY auto fields              | `schema/section.rs::Hwp5FieldSummeryControl` + `Hwp5DateCodeControl` |
| Dutmal / Compose / IndexMark     | `schema/section.rs` (split-leader BSTR)                              |
| CrossRef structured              | `schema/section.rs::Hwp5CrossRefControl`                             |
| Style outline name override      | `style_store.rs::apply_outline_style_level_overrides`                |
| SummaryInformation PropertySet   | `schema/summary_info.rs`                                             |
| Linesegarray synthesis           | `layout_hint_patch.rs::write_linesegarray`                           |

---

## 20. What This Document Is Not

- Not a complete HWP5 spec — many records (Bullet detail, Numbering inner
  layout, TabDef, BinData inner format other than OLE (§30.1), …) are read by HwpForge but not
  recorded here. Add when new work produces a wire-level discovery.
- Not a substitute for reading the source. When in doubt, the
  `parse()` methods are the truth.
- Not a roadmap. New discoveries land in `CHANGELOG.md` first.

---

## 21. Discovery Provenance

| Discovery                                                                                                         |
| ----------------------------------------------------------------------------------------------------------------- |
| GSO Ellipse/Arc/Curve sub-records (0x50/0x53)                                                                     |
| ConnectLine `$col` discriminator on `ShapeComponentLine`                                                          |
| `eqed` + `EQEDIT` (0x58) script pairing                                                                           |
| Memo `%unk` + `HWPTAG_MEMO_LIST` (0x5D) cluster joining                                                           |
| Memo inline marker `%%me` (0x2525_6D65) vs CtrlHeader `%unk`                                                      |
| Memo 7-parameter `<hp:parameters>` carry                                                                          |
| Dutmal `tdut` split-leader BSTR + `option_raw`                                                                    |
| Dutmal tail words pinned — `sz_ratio` tail[4..8], `align` tail[16..20] (CENTER=3)                                 |
| Compose full-matrix probe — glyph = f(circleType) 1:1, packed layout only on CHAR+OVERLAP, no third variant       |
| IndexMark split-leader splits surrogate pairs (high in header, low leads body); trailer stays a constant sentinel |
| Compose `tcps` packed variant + `char_pr_ids` fidelity                                                            |
| IndexMark `idxm` `0x16` inline marker + sub-record `0x57` pairing                                                 |
| ClickHere `%clk` BSTR + `0x57 lvl=2` (`CtrlData`) sub-record pairing                                              |
| CrossRef `%xrf` 8-parameter Hancom-canonical wire                                                                 |
| Auto fields `%smr`/`%dte`/`%pat`/`atno` discriminated by ctrl_id                                                  |
| SummaryInformation OLE2 PropertySet (BOM, VT types, Hancom PIDs)                                                  |
| ParaHeader `[18..22]` instance_id + family-aware CtrlHeader offsets                                               |
| ParaShape bits 25-27 are zero-based ordinal                                                                       |
| Default `linesegarray` synthesis for paragraphs lacking 0x45                                                      |
| SUMMERY `editable` per-FieldType                                                                                  |
| Style "개요 N" override for outline levels 7~9                                                                    |
| BORDER_FILL alpha-less color trailer, shared parser, contextual diagnostics (§22.6)                               |
| 옵션별 enum 정렬: 번호 형식 / 쪽번호 형식 / 이미지 채우기 / 대각선 (§22)                                          |
| `secd` start numbers, line-number tail and show flag (§28)                                                        |
| `form` + `FORM_OBJECT` (0x5B) property-string layout, read from saved documents only (§29)                        |
| General OLE: `0x54` display word and instid, length-prefixed CFB storage shared with HWPX (§30)                   |

---

## 22. Enum Value Tables — 옵션 단위 carry

옵션 단위 enum 매핑 표. **규칙**: 코드가 enum 의 일부 값만 처리한다는 것만으로는
나머지 값이 누락이라고 볼 수 없다. unhandled enum value 는 공식 스펙 또는
한컴이 저장한 문서에 **그 값이 실재할 때만** 진짜 갭이다. 실재하면 버그이고,
실재하지 않으면 `_ => default` 가 옳은 동작이다. 값을 매핑하기 전에 실재 여부를
먼저 확인한다.

### 22.1 문단 번호 형식 (`numbering_attr_num_format`, schema/header.rs)

Wire = `(attribute >> 5) & 0x1F`. OWPML `NumberType1` enum 과 ordinal 1:1.
**진짜 버그였음** — code 0~10 은 native 일치 확인, code 11 은 무효 문자열
`"HANJA_DIGIT"` 였고, 6/12/13/14 는 무음 DIGIT 붕괴였음. 정정:

| code | numFormat                 | code | numFormat                                      |
| ---- | ------------------------- | ---- | ---------------------------------------------- |
| 0    | DIGIT                     | 8    | HANGUL_SYLLABLE (가,나,다)                     |
| 1    | CIRCLED_DIGIT             | 9    | CIRCLED_HANGUL_SYLLABLE                        |
| 2    | ROMAN_CAPITAL             | 10   | HANGUL_JAMO (ㄱ,ㄴ,ㄷ)                         |
| 3    | ROMAN_SMALL               | 11   | CIRCLED_HANGUL_JAMO _(was wrong: HANJA_DIGIT)_ |
| 4    | LATIN_CAPITAL             | 12   | HANGUL_PHONETIC (일,이,삼)                     |
| 5    | LATIN_SMALL               | 13   | IDEOGRAPH (한자 一二三)                        |
| 6    | CIRCLED_LATIN_CAPTION (Ⓐ) | 14   | CIRCLED_IDEOGRAPH                              |
| 7    | CIRCLED_LATIN_SMALL       | —    | —                                              |

`CIRCLED_LATIN_CAPTION` 은 스펙 오타(CAPITAL 아님), `CIRCLED_LATIN_SMALL` 과
짝. 가/나/다 는 원래 정상(code 8)이며 아라비아 숫자로 나가지 않는다.

### 22.2 쪽 번호 형식 (`parse_page_number_control`, projection.rs)

`pgnp` CtrlHeader property u32(`header_data[4..8]`) bit 분할:

- **bits 0-7 = `header_data[4]` = 번호 모양** (`HWPNumberShape`, NumberFormatType 와 1:1: 0=Digit, 2=RomanCapital, …)
- bits 8-11 = `header_data[5]` = 위치 (기존부터 읽고 있던 값)

**진짜 버그였음** — 형식 바이트를 안 읽어 항상 `Digit` 였음. native
한컴이 저장한 로마자 쪽번호 (로마자 대문자 → ROMAN_CAPITAL) byte-identical 확인.

### 22.3 이미지 채우기 모드 (`hwp5_image_fill_mode_to_hwpx`, style_store_border_fill.rs)

Wire raw u8 0-15. OWPML `ImageBrushMode` enum 과 ordinal 1:1.
**진짜 버그였음** — 4개(0/5/6/15)만 매핑, 나머지 12개 무음 투명 드롭. 정정:

| raw | mode                  | raw | mode                            |
| --- | --------------------- | --- | ------------------------------- |
| 0   | TILE                  | 8   | CENTER_BOTTOM                   |
| 1   | TILE_HORZ_TOP         | 9   | LEFT_CENTER _(HWP5 LeftMiddle)_ |
| 2   | TILE_HORZ_BOTTOM      | 10  | LEFT_TOP                        |
| 3   | TILE_VERT_LEFT        | 11  | LEFT_BOTTOM                     |
| 4   | TILE_VERT_RIGHT       | 12  | RIGHT_CENTER _(RightMiddle)_    |
| 5   | TOTAL _(HWP5 Resize)_ | 13  | RIGHT_TOP                       |
| 6   | CENTER                | 14  | RIGHT_BOTTOM                    |
| 7   | CENTER_TOP            | 15  | ZOOM                            |

native fixture (raw 1/7/10/14) 일치 확인. `*Middle→*_CENTER`,
`Resize→TOTAL` 명칭 주의.

### 22.4 대각선 모양 (`hwp5_diagonal_shape_to_hwpx`, style_store_border_fill.rs) — **갭 아님**

HWP5 `HWPSlashDiagonalShape`/`HWPBackSlashDiagonalShape` 는 bit 패턴이라
**유효 값이 `{0,2,3,6,7}` 뿐** (000/010/011/110/111). 우리 매핑이 이 5개를
모두 처리(NONE/CENTER/CENTER_BELOW/CENTER_ABOVE/ALL). **1/4/5 는 양쪽 포맷
모두에 존재하지 않는 값** → `_ => "NONE"` 이 옳음. 1/4/5 미매핑은 누락이 아니다.
HWP5·HWPX 둘 다 동일 5종, 기능 갭 없음. native fixture 로
value 2(CENTER) byte-identical 확인.

### 22.5 공통 개체 속성 DWORD (표 70) — bit0 이후 배치 — **byte-verified**

`gso`/`tbl` CtrlHeader payload `[4..8]` 의 공통 개체 속성 DWORD 은
`object_placement_from_ctrl_properties`(projection/mod.rs)가 Core
`ObjectPlacement` 로 디코드한다. 처음엔 bit0(글자처럼 취급)만 byte-ground
였고, **이후 나머지 축 필드도 실비트로 승격**(이전엔 projection-context
관례 Flow=Paper/InFrontOfText·TextBox=Para/Square 로 채웠음). 비트 배치는
아래 native fixture 바이트로 검증:

| bits  | 필드 (표 70)                 | HWP5 값 → Core `ObjectPlacement`                                                                                                                                                        |
| ----- | ---------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0     | 글자처럼 취급 (treatAsChar)  | `treat_as_char` 에 그대로 싣는다. 글자처럼 취급이어도 아래 기준·정렬·오프셋·플래그를 읽는다                                                                                             |
| 2     | affectLSpacing (줄간격 영향) | treatAsChar=1 일 때만 유의 — **Core 미carry**                                                                                                                                           |
| 3-4   | vertRelTo                    | `vert_rel_to`: `0`=Paper `1`=Page `2`=Para (`3` 미정의 → Paper)                                                                                                                         |
| 5-7   | vertAlign (세로 배열)        | `vert_align`: `0`=Top `1`=Center `2`=Bottom(한컴 짝으로 확인), `3`=Inside `4`=Outside 는 스펙 순서로 읽고 경고, `5`–`7` 경고 + Top                                                      |
| 8-9   | horzRelTo                    | `horz_rel_to`: `0`=Paper `1`=Page `2`=Column `3`=Para                                                                                                                                   |
| 10-12 | horzAlign (가로 배열)        | `horz_align`: `0`=Left `1`=Center `2`=Right `3`=Inside `4`=Outside(한컴 짝으로 확인), `5`–`7` 경고 + Left                                                                               |
| 13    | flowWithText                 | `flow_with_text`: 기준·글자처럼 취급과 무관하게 bit 13 그대로                                                                                                                           |
| 14    | allowOverlap                 | `allow_overlap`: flowWithText·기준·글자처럼 취급과 무관하게 bit 14 그대로                                                                                                               |
| 15-17 | widthRelTo                   | **Core 미carry**                                                                                                                                                                        |
| 18-19 | heightRelTo                  | **Core 미carry**                                                                                                                                                                        |
| 20    | protect (크기 보호)          | vertRelTo=Para 일 때만 — **Core 미carry**                                                                                                                                               |
| 21-23 | textWrap                     | `text_wrap`: `0`=Square `1`=TopAndBottom `2`=BehindText `3`=InFrontOfText — 한컴 4값 (스펙 6값 아님, 아래). `4`–`7` → 경고 + Square. 글자처럼 취급이면 비트 무시·경고 없이 TopAndBottom |
| 24-25 | textFlow                     | `text_flow`: `0`=BothSides `1`=LeftOnly `2`=RightOnly `3`=LargestOnly (wrap=Square·Tight·Through 일 때만, 글자처럼 취급은 BothSides)                                                    |
| 26-28 | numbering (번호 범주, mod 4) | Figure/Table/Equation — **Core 미carry**                                                                                                                                                |

- **오프셋** (속성 DWORD 직후 `[8..12]` vertOffset · `[12..16]` horzOffset)
  은 이미 `read_i32` (signed) — 실제 문서에 음수 실재(문단 위 돌출), u32 로
  읽지 말 것 (기존 디코드 정상, 정정 불요).
- **쌓임 순서** (`[24..28]`, i32) 는 HWPX `zOrder` 와 같은 값이다. 큰 값이
  위에 그려지고 같은 값은 파일 순서를 따른다. `parse_from_ctrl_header`
  (schema/section.rs)가 헤더가 28바이트 이상일 때 읽어 Core
  `ObjectPlacement.z_order` 에 싣고, 24바이트 헤더는 0 으로 둔다. 묶음
  자식의 기하는 구성 요소 레코드에서 오므로 이 값을 읽지 않고 0 으로 둔다.
  근거: 한컴에서 겹친 사각형 셋 가운데 하나를 맨 앞으로, 하나를 맨 뒤로
  보내 저장한 `.hwp` 의 세 `gso` 헤더 `[24..28]` 이 2·1·0 으로 HWPX 짝의
  `zOrder` 와 같았고, 개체의 파일 순서는 바뀌지 않았다.
- **textWrap 은 한컴 4값이다**: 공식 스펙 rev1.3 표 70 은
  6값(Square·Tight·Through·TopAndBottom·
  BehindText·InFrontOfText) 순서로 읽지만, 한컴 저장본은 `0` 어울림·`1`
  자리 차지·`2` 글 뒤로·`3` 글 앞으로를 쓴다. 근거: 한컴이 저장한
  배치 방식별 도형(사각형 4 개 속성 word
  `0x040a4000`·`0x042a4000`·`0x046a4000`·`0x044a4000`, bit 21–23 = 0·1·3·2,
  HWPX 짝 `SQUARE`·`TOP_AND_BOTTOM`·`IN_FRONT_OF_TEXT`·`BEHIND_TEXT`)과
  확인한 한컴 `.hwp`/`.hwpx` 짝의 떠 있는 개체는 모두 이 4값만 쓴다. 살펴본
  한컴 저장 문서의 떠 있는 개체 값도 0–3 뿐이다.
- **미정의 값 폴백 (typed 경고 + 보수 기본값)**: `vertRelTo`=3 은 정의되지
  **않은 값**,
  `textWrap`∈{4..7} 은 한컴이 쓰지 않는 값 — 유효 HWP5 에는 나타나지
  않으므로, 실제 출현은 손상/미문서 파일 신호다. `Hwp5Warning::ProjectionFallback`
  typed 경고 + 보수 기본값(Paper/Square) 폴백으로 처리한다 (§13 Dutmal
  의 unknown align → CENTER + `ProjectionFallback` 관례와 동일). 추측
  **매핑**을 발명하지 않는 것이 house rule 의 요지이고 (§22.4 대각선
  1/4/5 = 실재하지 않는 값이라 미매핑 arm 이 갭이 아닌 사례), 런타임
  불가능값 출현의 무음 정규화는 warning-first / no-fake-support
  ("unknown semantic 을 조용히 임의 기본값으로 정규화 금지") 위반이다.
- `width/heightRelTo`(15-19)·`protect`(20)·
  `numbering`(26-28) 은 Core `ObjectPlacement` 가 carry 하지 않으므로 무시한다.

도형은 모든 필드가 `legacy_inline_defaults` 와 같을 때만 `None` 으로 접고,
그림은 늘 배치를 싣는다. 한컴은 글자처럼 취급 개체도 기준·오프셋·bit 13·14 를
그대로 쓰며, 감싸기만 `TOP_AND_BOTTOM` 으로 쓴다.

**바이트 검증 (native `.hwp` 속성 word ↔ 한컴 `.hwpx` 쌍 `<hp:pos>`/`textWrap`)**:

| fixture               | attr word    | 디코드 (실측 일치)                                                                           |
| --------------------- | ------------ | -------------------------------------------------------------------------------------------- |
| 떠 있는 글상자 (rect) | `0x040a4110` | treatAsChar=0·vertRelTo=PARA·horzRelTo=PAGE·wrap=SQUARE·overlap=1·flow=0·vOff=2834·hOff=8503 |
| 원점에 배치한 그림    | `0x040a2310` | treatAsChar=0·vertRelTo=PARA·horzRelTo=PARA·wrap=SQUARE·flow=1·overlap=0(bit 14=0)·off (0,0) |

두 fixture 모두 native `.hwp` 디코드 == companion `.hwpx` 디코드 (전-축
parity, `crates/hwpforge-convert/src/tests.rs`).

---

### 22.6 DocInfo BORDER_FILL trailer variants (2026-10-19)

`schema/border_fill.rs::{Hwp5RawBorderFill::parse, parse_fill_payload}` is the
shared parser for DocInfo and shape fills. The fixed DocInfo prefix is property
u16 `[0..2]`, five line slots (kind u8, width u8, COLORREF u32) `[2..32]`, then
fill flags u32 `[32..36]`. Bits 0/1/2 mean color/image/gradation; they are flags,
not mutually exclusive enum ordinals (§19.5). All numbers below are payload
lengths, excluding the TLV header.

The table lists the `(flags, payload length)` pairs observed in the BORDER_FILL
records of the Hancom-saved HWP5 documents examined.

| Flags | Payload bytes | Wire payload after flags                                                                 |
| ----- | ------------- | ---------------------------------------------------------------------------------------- |
| 0     | 40            | zero u32 extra length                                                                    |
| 1     | 52            | background u32, pattern color u32, hatch i32, **four zero bytes; no alpha byte**         |
| 1     | 53            | same 12 color bytes, five zero trailer bytes                                             |
| 2     | 47            | mode u8, brightness i8, contrast i8, effect u8, BinData ID u16, five zero trailer bytes  |
| 3     | 60            | 12 color bytes + 6 image bytes + six zero trailer bytes                                  |
| 4     | 70            | type u8, angle u32, center x/y i32, blur u32, count u32=2, two COLORREFs, u32=1, byte=50 |
| 4     | 71            | same gradation fields, variable blur-center byte, then zero byte                         |

The observed 71-byte gradations have blur-center values 15, 20, 47, 48, 49,
50, 51, 80, 85, 90, 99 or 100; the existing parser carries this byte. All
observed gradients have two colors. The observed alpha-less color records all
have the exact zero trailer and version 5.0.1.7; only a subset of them was
reconverted and compared before and after the parser change.

This exhausts the observed `(flags, payload length)` pairs, not every possible
HWP5 file. Flags 5/6/7 and unknown high bits were not observed. The combination
3 remains `Unknown { kind, raw_data }`: its borders are preserved, its fill is
omitted, and `decoder/header.rs::parse_doc_info` emits `ParserFallback` with
1-based definition ID, flags, full payload length and unparsed byte count.

The 52-byte color form is recognized **only** by flags=1 and exactly four
remaining zero bytes after the colors/hatch. The zero word is consumed as extra
length; missing alpha means opaque (`alpha=0`, the existing shape-fill contract).
Every observed 52-byte definition has this exact trailer (version 5.0.1.7); version
is not used to select a layout. The former shape-only rescue path is removed:
both callers use `parse_fill_payload` directly.

For the longer color form, preserve the existing parser contract: alpha u8,
extra length u32, declared extra bytes. The all-zero observed trailers cannot
independently establish alpha/length ordering for nonzero extensions; do not
infer a new ordering from them. Synthetic tests preserve nonzero alpha and
extra-data behavior. A 52-byte prefix of an opaque 53-byte record is identical
to the valid short form and cannot be distinguished using wire bytes alone.
Other truncations/nonzero short trailers still fail; no catch-all EOF fallback.

Image's six-byte base block and remaining `extra_data`, and gradation's named
fields, colors, optional `shape` u32 / `blur_center` u8 and `extra_data`, retain
their existing parser contract. The final zero byte is optional (a two-color
gradient with shape and blur-center fields is 70 bytes). No nonzero transparency or multi-stop (>2) gradient
was observed here; these observations do not establish new semantics for opaque
extensions. This patch does not change image/gradation projection or public types.

In-memory synthetic BORDER_FILL records cover all raw colors/five line slots,
52/53-byte color boundaries, nonzero alpha, declared extra lengths, image/gradient fixed-length boundaries,
and diagnostic context. Parse failures preserve the original placeholder/ID
policy but use `ParserFallback` rather than `UnsupportedTag { offset: 0 }`.

### 22.7 Strikeout fields of the CHAR_SHAPE property word (`Hwp5RawCharShape::strikeout_shape`, schema/header.rs)

| Bits  | Field    | Values                                                                                                                                                                                                      |
| ----- | -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 18–20 | Presence | 0 = no strikeout; non-zero = strikeout field set                                                                                                                                                            |
| 26–29 | Shape    | 0 SOLID, 1 DOT (Core `Dash`), 2 DASH (Core `Dot`), 3 DASH_DOT, 4 DASH_DOT_DOT, 5 LONG_DASH, 6 CIRCLE, 7 DOUBLE_SLIM, 8 SLIM_THICK, 9 THICK_SLIM, 10 SLIM_THICK_SLIM (Core `ThickSlimThick`), 11 WAVE, 15 3D |

The Shape column gives the spelling Hancom writes to HWPX. Hancom draws value 1
(`DOT`) as long dashes and value 2 (`DASH`) as short dots, so Core names them
`Dash` and `Dot`, and the HWPX encoder and decoder translate between the two.

Presence alone does not mean a visible strike line. Hancom writes presence 1
with shape 15 on plain text that is not struck through, and saves the same
character shape to HWPX as `<hh:strikeout shape="3D">`. Both readers therefore
map shape 15 / `3D` to no strikeout. Strikes applied in Hancom are saved as
presence 1 with shape 0 (single line) or 7 (double line).

Shapes 12–14 have no confirmed Hancom-saved example, so no mapping is guessed
for them: they keep the `Solid` fallback (§22 rule: verify that a value exists
before mapping it).

### 22.8 Underline fields of the CHAR_SHAPE property word (`Hwp5RawCharShape::underline_type`, `underline_shape_raw`, schema/header.rs; mapped in `hwp5_char_shape_to_hwpx`, hwpforge-convert style_store_convert.rs)

| Bits | Field    | Values                                                                                                                                                                                                                                  |
| ---- | -------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 2–3  | Position | 1 BOTTOM, 3 TOP; any other value reads as no underline                                                                                                                                                                                  |
| 4–7  | Shape    | 0 SOLID, 1 DOT (Core `Dash`), 2 DASH (Core `Dot`), 3 DASH_DOT, 4 DASH_DOT_DOT, 5 LONG_DASH, 6 CIRCLE, 7 DOUBLE_SLIM, 8 SLIM_THICK, 9 THICK_SLIM, 10 SLIM_THICK_SLIM (Core `ThickSlimThick`), 11 WAVE, 12 DOUBLEWAVE (Core `DoubleWave`) |

The Shape column gives the spelling Hancom writes to `hh:underline`. The shape
is read only when the position is BOTTOM or TOP; otherwise it reads as `Solid`.
Shapes 13–15 have no confirmed Hancom-saved example, so no mapping is guessed
for them: they keep the `Solid` fallback. The strikeout shape field (§22.7) is
numbered separately: strikeout raw 11 is WAVE, and raw 12–14 have no confirmed
Hancom-saved example, so they keep the `Solid` fallback. No strikeout double
wave has been observed.

---

## 23. Update Protocol

When new work discovers wire-level behavior:

1. Land the fix with code + tests.
2. Add a row to the relevant section here, **with the source file/symbol path**.
3. Update the Discovery Provenance table (§21).
4. Mention this file in the CHANGELOG entry: `(see HWP5_WIRE_SPEC.md §N)`.

The goal is that future me / future contributors can grep this file before
re-running probes.

## 24. Master-Page Lists (section-owned `LIST_HEADER`)

Source: `src/decoder/section/master.rs` (`intercept_master_record`,
`dispatch_master_record`, `Hwp5MasterPage::core_metadata`). Confirmed against
Hancom-saved HWP5 documents with Hancom HWPX companions.

A section's master pages are `LIST_HEADER` lists owned by the section, not
paragraphs of the body. Before 0.17.0 the parser read them as body content:
master text overwrote the first body paragraph and master shapes were drawn
in the body.

**Where the lists are.**

| Kind                                | Position                                                                       | Count                         |
| ----------------------------------- | ------------------------------------------------------------------------------ | ----------------------------- |
| Ordinary (both / even / odd)        | `LIST_HEADER` one level below the section-owned `secd` `CtrlHeader`            | from the `secd` scope bits    |
| Extended (last page, optional page) | `LIST_HEADER` at section level + 1, after the body, outside tables and objects | `secd` payload u16 at byte 30 |

Only a `secd` directly under the section owns master lists; a `secd` inside a
cell or shape is left to its nested parser. A list ends at the first record
whose level is lower than the `LIST_HEADER`, or equal to it and not a
`PARA_HEADER`. Memo lists at the end of the section are not master lists.

**`LIST_HEADER` payload (34 bytes or more).**

| Offset       | Field                                                                                                |
| ------------ | ---------------------------------------------------------------------------------------------------- |
| u32 @4       | bits 5–6 vertical alignment (0 top, 1 centre, 2 bottom)                                              |
| u32 @8 / @12 | text width / height (HwpUnit)                                                                        |
| u32 @18      | selector: 0 for ordinary lists; extended 3 = last page, 5 / 6 = optional page 2 / 3 (`selector - 3`) |
| u32 @22      | bit 0 = `pageDuplicate` (overlap the previous master), bit 1 = `pageFront` (print on top)            |

**Ordinary scope.** `secd` property bits 29–31 = 1 with one list → BOTH;
= 2 with one list → EVEN only; = 4 with one list → ODD only; = 6 with two
lists → EVEN (first list) then ODD (second). Hancom stores the two lists of
scope 6 even-first whichever side was created first. Other combinations
(3, 5, 7, other optional page numbers, unknown selectors) are not confirmed
against Hancom output yet: the master page is dropped with a
`DroppedControl` (`master_page`) warning and never widened to BOTH. A `secd` that declares lists
but whose lists are missing is reported with the declaration's record index
and raw payload.

**Notes inside master pages.** Hancom for macOS greys out footnote and
endnote insertion in master-page editing. A footnote, endnote or
footnote/endnote `NewNumber` found in a master list (directly or through a
memo whose content is attached later) is kept and reported as
`master_page.note_numbering`, because the HWPX note planner numbers master
pages after the body.

## 25. Rotation and Flip of Shapes Outside Groups

Writer invariant for the nine standalone shape kinds: `offset` equals the
translation actually written in `transMatrix` (e3, e6); zero translation
keeps existing bytes. TextArt and group emission retain their existing paths.

Source: Core `fold_standalone` / `fold_standalone_picture`
(`hwpforge-core/src/control/geometry.rs`), HWP5 `projection/standalone.rs`,
HWPX `decoder/shapes.rs` and `encoder/standalone.rs`. Confirmed against
Hancom-saved HWP5/HWPX pairs.

HWP5 `SHAPE_COMPONENT` and HWPX `hp:renderingInfo` hold the same values:
original size (`orgSz`), current size, flip bits, angle, rotation centre and
the matrix chain (translation, then scale/rotation pairs). The `gso`
`CtrlHeader` width and height are HWPX `hp:sz`. HWPX writes a current-size
axis that equals the original as 0.

| Rule            | Fact                                                                                                                                                                                         |
| --------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Drawing         | Hancom draws with the composed matrix `T · R1 · S1 · …` (scale first). Mapping the original box `[0, orgSz]` through it fills `[0, sz]`                                                      |
| Local box       | D = original size × the scale; the current size is a copy of it. A text box grown by its content carries the grown height in the scale                                                       |
| Bounding box    | `sz` is the bounding box of D rotated (and flipped) about its centre. Pictures add their inner margin (`inMargin`) outside the rotation                                                      |
| Source of truth | The angle and flip fields and the `offset` attribute are not geometry. Older documents store the same flip with a different matrix combination, and source `offset` is not read for geometry |
| Text            | Text in a rotated text box is not rotated; it wraps to the bounding-box width minus the left and right margins                                                                               |

A shape whose matrix has no rotation or flip takes the existing path even if
its angle or flip fields say otherwise (the fields are dropped with a
warning). A matrix that does not map the original box onto `sz` within 2.5
HWPUNIT is recomputed from D with a warning; Hancom produces such a shape when
the width of a rotated line is edited and the shape is rotated again.

## 26. Shape outline property word

The 13-byte line information is COLORREF (u32), thickness (i32 HWPUNIT),
properties (u32), outline (u8), after the shape matrix chain. Standalone
shapes and group children use the same parser and projection function.
Group children also use the standalone fill and corner-ratio projection.
Gradient, pattern and picture values are carried unchanged; their
drawn direction under group transforms is not yet checked against Hancom's
PDF output. Unsupported fill details and missing picture assets retain the existing warnings.

| Bits          | Meaning                                                      |
| ------------- | ------------------------------------------------------------ |
| 0–5           | Line type: 0 NONE, 1 SOLID, 2 DOT, 3 DASH (confirmed values) |
| 6–9           | End cap (unchanged by this implementation)                   |
| 10–15 / 16–21 | Head / tail arrow shape                                      |
| 22–25 / 26–29 | Head / tail arrow size                                       |
| 30 / 31       | Head / tail filled                                           |

`ShapePicture` (`0x55`) starts with the same colour/thickness/properties
triple at payload offsets 0/4/8. In Hancom's
A Hancom-saved document containing grouped tables, Section0 record 148 (zero-based,
inflated stream offset 5917), these 12 bytes are
`00 00 00 00 21 00 00 00 40 00 00 D1`: black, thickness 33,
properties `0xD1000040`. Its type (`properties & 0x3F`) is NONE;
the paired Hancom HWPX picture has no `lineShape`. Neither the stored
thickness nor the other property bits imply a visible border. Group picture
loss detection shares the line-type accessor with standalone shape projection.
Standalone **pictures** currently do not project or report borders; this is
distinct from the standalone shape rule. Repository picture fixtures have no
non-NONE border, so positive picture cases are covered by synthetic records,
not claimed as Hancom-confirmed picture rendering.

| HWP5 shape | Core ArrowType | HWPX          |
| ---------- | -------------- | ------------- |
| 0          | None           | NORMAL        |
| 1          | Normal         | ARROW         |
| 2          | Arrow          | SPEAR         |
| 3          | Concave        | CONCAVE_ARROW |
| 4          | Diamond        | EMPTY_DIAMOND |
| 5          | Oval           | EMPTY_CIRCLE  |
| 6          | Open           | EMPTY_BOX     |

The HWP 5.0 specification PDF's shape-name table is wrong starting at value 2.
These mappings come from the Hancom-saved line-arrow documents
pair. Filled/empty is independent of shape, including EMPTY_* names.

| HWP5 size | Core ArrowSize (stable discriminant) | HWPX          |
| --------- | ------------------------------------ | ------------- |
| 0         | Small (0)                            | SMALL_SMALL   |
| 1         | SmallMedium (3)                      | SMALL_MEDIUM  |
| 2         | SmallLarge (4)                       | SMALL_LARGE   |
| 3         | MediumSmall (5)                      | MEDIUM_SMALL  |
| 4         | Medium (1)                           | MEDIUM_MEDIUM |
| 5         | MediumLarge (6)                      | MEDIUM_LARGE  |
| 6         | LargeSmall (7)                       | LARGE_SMALL   |
| 7         | LargeMedium (8)                      | LARGE_MEDIUM  |
| 8         | Large (2)                            | LARGE_LARGE   |

Shape >=7 or size >=9 emits a concrete ProjectionFallback and omits that
endpoint, including shape 0 with an unknown size. Shape 0 is
omitted only with Medium size and filled=true; nondefault size/fill is kept
as `Some(ArrowStyle { arrow_type: None, .. })` for subsequent editing.
HWPX unknown endpoint strings use UnknownEnumValue and likewise
omit that endpoint, rather than silently replacing its size or shape.

The native `ShapeComponentArc` (0x51) is always read, both standalone and
inside groups. Its byte type 0/1/2 maps to Normal/Pie/Chord through the same
projection; other values are diagnosed and omitted. It defines an
`AxisEndpoints` arc (center and two axes). Ellipse-derived arcs retain
`EllipseSweep` (seven defining points). HWPX emission follows this definition,
independent of rotation, reflection or parent.

## 27. Native arc layout and group fills

A Hancom-saved arc document confirms the same `ShapeComponentArc` (0x51) layout for standalone
and grouped arcs: byte 0 is the closure type; bytes 1–8, 9–16 and 17–24 are
the center, first axis endpoint and second axis endpoint, each an `(x, y)`
pair of little-endian i32 HWPUNIT values. The three Hancom arc-border buttons
0 / 1 / 2 map to HWPX NORMAL / PIE / CHORD respectively.

Hancom-saved shape-fill documents add the following evidence:

- No fill has two HWP5 forms: the existing fill kind 0, and, in these documents,
  kind 1 (solid) with face COLORREF `0xFFFFFFFF` and pattern −1.
  Both mean Core `Fill::None`.
  Hancom writes `winBrush faceColor="none"`; our existing writer omits
  `fillBrush`. The spelling stays unchanged pending Hancom editing-UI checks.
- Pattern value 2 means HWPX `SLASH` (Hancom UI `\`). These documents did not
  show other pattern values, so they are not confirmed.
- The first byte of `ShapeComponentRect` is the corner ratio in percent
  (`20` in the rounded rectangle, both groups).
- Group B stores horizontal flip 1 and rotation 30 on the group, plus
  rotation 180 and no flip on every child, in both Hancom formats.
  Our existing fold transfers the group transform to the children; fill
  values are preserved independently of that placement representation.

## 28. Section Definition (`secd`): Start Numbers and Line Numbers

Confirmed against documents saved by Hancom Office 2024 for Windows and
Hancom Office for macOS with their HWPX companions. Capture lives in
`src/decoder/section/mod.rs`; interpretation lives in the section loop and
`hwp5_section_properties_to_visibility` in `src/projection/mod.rs`.
Offsets are into the `CTRL_HEADER` record data and include the 4-byte ctrl id.
All multi-byte values below are little-endian.

| Offset     | Width | Field                                                                 | Status                                    |
| ---------- | ----- | --------------------------------------------------------------------- | ----------------------------------------- |
| `[4..8]`   | u32   | property word (bits below)                                            | confirmed                                 |
| `[18..20]` | u16   | outline numbering id                                                  | confirmed; carried                        |
| `[20..22]` | u16   | page start number                                                     | confirmed                                 |
| `[22..24]` | u16   | picture start number                                                  | confirmed                                 |
| `[24..26]` | u16   | table start number                                                    | confirmed                                 |
| `[26..28]` | u16   | equation start number                                                 | position confirmed; values ≥ 2 unverified |
| `[30..32]` | u16   | extended master-page list count (§24)                                 | confirmed                                 |
| `[34..36]` | u16   | unknown (0 and 1 observed)                                            | unverified, not read                      |
| `[38]`     | u8    | line-number restart type: 1 = per page, 2 = per section, 3 = continue | confirmed                                 |
| `[39..41]` | u16   | line-number count-by                                                  | confirmed for 1                           |
| `[41..45]` | u32   | line-number distance (HwpUnit)                                        | confirmed for 1417                        |
| `[45..47]` | u16   | line-number start number                                              | confirmed for 1                           |

Property bits 0, 1, 2, 5 and 19 are carried into the corresponding
`<hp:visibility>` fields (see the mapping table on
`hwp5_section_properties_to_visibility`). Bit 24 is the confirmed show-line-numbers
flag and maps to `<hp:visibility showLineNumber>`. Other known visibility
attributes, including bits 3, 4, 8 and 9, are not currently carried;
`border` and `fill` retain `ShowAll`. Bits 29–31 select master-page scope (§24).
Bits 16–18 describe text direction but are not carried. The meaning of bits
20–21 remains unverified; they are not mapped to `pageStartsOn`.

Observed record lengths include 36 bytes (files saved as HWP 5.0.1.7), 38
bytes (5.0.2.2–5.0.3.4), and 47 bytes (5.0.4.0 and later versions seen so far). The decoder checks
length rather than version and reads line numbers only when `[38..47]` is
complete. Shorter variants lack these fields; their length alone is not
corruption. The first `secd` owns all captured settings, even when it lacks a
tail and a later record has one.

The outline numbering id is the one-based position of a numbering record in
DocInfo; 0 selects none. Projection carries 0 as no selection and an id up to the
number of numbering records (records that failed to parse included) as that
definition. A larger id selects the first definition with a
`section.outlineShapeIDRef` warning. An owning first `secd` of 8–19 bytes keeps the
default selection, the first definition. The HWPX conversion writes a numbering
record that failed to parse as the default outline definition, so positions in the
output equal positions in the source.

`Section.line_number_shape` is populated only when bit 24 is set or at least
one of the four tail values is nonzero. `restartType` stays unchanged,
including values outside 0–3. Distance must pass checked u32-to-i32 conversion
and the HwpUnit range check (±100,000,000). An invalid distance discards the
whole shape with a `section.line_number_shape` warning containing all raw
values. A missing tail warns under the same subject only when bit 24 is set.
The visibility flag is preserved independently of either warning.

For start numbers with bits 20–21 equal to zero, 0 means continue. In the
first section, page, picture and table starts ≥ 2 are carried into
`<hp:startNum>`; raw 1 becomes 0 (continue). The document starts at 1 and the
encoder writes header `<hh:beginNum>` values as 1. Equation starts ≥ 2 and
nonzero starts in later sections have no confirmed Hancom companions, so
numbering continues with a `section.begin_num` warning including all four
raw starts. Nonzero bits 20–21 retain the existing fallback warning and take
precedence over these two warnings. A truncated `[20..28]` payload retains
its own warning, including alongside a nonzero-bits warning. An all-zero
projected start tuple leaves `begin_num` absent; otherwise page, picture,
table and equation are explicit, with equation 0, footnote/endnote 1 and
`page_starts_on = Both`. Note starts are absent from `secd`; they belong to
DocInfo `DOCUMENT_PROPERTIES`, which is not read here.

## 29. Form Objects (`form`)

Confirmed against documents saved by Hancom Office 2024 for Windows with
their HWPX companions. Nothing here is decoded: the tag constant is
`TagId::FormObject` in `src/schema/record.rs`, the ctrl id has no typed
variant, and the control is dropped in `src/projection/mod.rs` (last
paragraph). Offsets are into the record data. All multi-byte values are
little-endian.

A form object is a `CTRL_HEADER` (`0x47`) with a 48-byte payload and exactly
one direct child, `FORM_OBJECT` (`0x5B`), one level deeper. No
`SHAPE_COMPONENT` (`0x4C`) sits between them. In `ParaText` each form
occupies one `0x0B` extended control slot (§8) whose ctrl id is `form`:
`0B 00 6D 72 6F 66 00 00 00 00 00 00 00 00 0B 00`. Only forms placed as
characters (HWPX `treatAsChar="1"`) were observed.

`CTRL_HEADER` payload:

| Offset     | Width   | Field                                                                                                             | Status                                                                     |
| ---------- | ------- | ----------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------- |
| `[0..4]`   | u32     | ctrl id `form` (bytes `6D 72 6F 66`)                                                                              | confirmed                                                                  |
| `[4..8]`   | u32     | property word in the common object layout (§22.5); `0x002A6211` and `0x002A6311` observed                         | bits 8–9 confirmed; other fields one value each                            |
| `[8..16]`  | 2 × u32 | 0 observed                                                                                                        | unverified, not read                                                       |
| `[16..20]` | u32     | width (HwpUnit), equal to HWPX `<hp:sz width>`                                                                    | confirmed                                                                  |
| `[20..24]` | u32     | height (HwpUnit), equal to HWPX `<hp:sz height>`                                                                  | confirmed for one observed height                                          |
| `[24..28]` | i32     | stacking-order slot of the common object header (§22.5); small integers observed (0–5); not the tab order (below) | not read (forms are not decoded); not compared with the HWPX form `zOrder` |
| `[28..36]` | 8 bytes | 0 observed                                                                                                        | unverified, not read                                                       |
| `[36..40]` | u32     | differs per form; observed consecutive within a document                                                          | unverified, not read                                                       |
| `[40..48]` | 8 bytes | 0 observed                                                                                                        | unverified, not read                                                       |

The two observed property words differ in bit 8 only. The word follows the
common object property layout of §22.5: bits 8–9 are `horzRelTo`, 2
(`COLUMN`) in `0x002A6211` and 3 (`PARA`) in `0x002A6311`, matching
`<hp:pos horzRelTo>` of each HWPX companion. The other fields read
treatAsChar 1, vertRelTo 2 (`PARA`), vertAlign and horzAlign 0 (`TOP`,
`LEFT`), flowWithText 1, allowOverlap 1, widthRelTo 4 and heightRelTo 2
(both `ABSOLUTE`). These agree with the companions, but each was observed
with one value only. Bits 21–23 read 1 (`TopAndBottom` in §22.5); HWPX form
elements carry no `textWrap`, so that field has no companion value.

`[24..28]` sits where the common object header keeps the stacking order
(§22.5); it is not the tab order. In one document it reads 0, 1, 2, 3, 4, 5
in record order while the companion's `tabOrder` values are 2, 3, 4, 5, 6,
1; in another it is 0 for six forms whose `tabOrder` values are 1, 1, 2, 2,
3, 4.

`FORM_OBJECT` payload, with `len == 14 + 2N` in every record:

| Offset        | Width    | Field                                                 | Status                                          |
| ------------- | -------- | ----------------------------------------------------- | ----------------------------------------------- |
| `[0..4]`      | u32      | kind id (table below)                                 | confirmed                                       |
| `[4..8]`      | u32      | the same kind id again                                | confirmed                                       |
| `[8..12]`     | u32      | N, length of the property string in UTF-16 code units | confirmed; equal to `[12..14]` in every record  |
| `[12..14]`    | u16      | N again                                               | confirmed; role apart from `[8..12]` unverified |
| `[14..14+2N]` | UTF-16LE | property string, no NUL terminator                    | confirmed                                       |

The property strings seen so far contain BMP characters only, so whether N
counts code units or characters for non-BMP text is unverified.

Kind ids are written like ctrl ids (§9), so the bytes on disk are reversed:

| Kind id | Bytes         | HWPX element    | Kind-specific set |
| ------- | ------------- | --------------- | ----------------- |
| `+pbt`  | `74 62 70 2B` | `<hp:btn>`      | `ButtonSet`       |
| `+cbt`  | `74 62 63 2B` | `<hp:checkBtn>` | `ButtonSet`       |
| `+rbt`  | `74 62 72 2B` | `<hp:radioBtn>` | `ButtonSet`       |
| `+cob`  | `62 6F 63 2B` | `<hp:comboBox>` | `ComboBoxSet`     |
| `+edt`  | `74 64 65 2B` | `<hp:edit>`     | `EditSet`         |

`<hp:listBox>` and `<hp:scrollBar>` have no confirmed HWP5 counterpart.

The property string is a list of items, each followed by one space. The top
level holds three `set` items in this order: `CommonSet`, `CharShapeSet` and
the kind-specific set.

| Item              | Value                                                                            | Status                 |
| ----------------- | -------------------------------------------------------------------------------- | ---------------------- |
| `Key:int:V`       | decimal integer, ends at the next space                                          | confirmed              |
| `Key:bool:V`      | `0` or `1`, ends at the next space                                               | confirmed              |
| `Key:wstring:L:V` | exactly L code units; V may contain spaces; empty is `wstring:0:`                | confirmed for BMP text |
| `Key:set:L:V`     | nested item list of exactly L code units, counting the space after its last item | confirmed              |

Because a `set` length counts the space after its last item and the `set`
item itself is followed by a space, a string ends with two spaces. Splitting
on spaces is wrong (`Caption:wstring:6:` can be followed by a caption
containing a space); a reader must follow the lengths. No escape syntax was
observed, and a colon inside a `wstring` value is unverified.

Value correspondences with the HWPX companion:

| Set         | Key                      | HWPX attribute                                                   | Status                                            |
| ----------- | ------------------------ | ---------------------------------------------------------------- | ------------------------------------------------- |
| `ButtonSet` | `Value:int`              | `value`: 0 = `UNCHECKED`, 1 = `CHECKED`, 2 = `INDETERMINATE`     | observed values only                              |
| `EditSet`   | `Number:bool`            | `numOnly`: 0 and 1                                               | observed values only                              |
| `EditSet`   | `PasswordChar:wstring`   | `passwordChar`: empty and `*`                                    | observed values only                              |
| `CommonSet` | `BorderType:int`         | `borderTypeIDRef`, same number: 0, 1, 3, 4, 5                    | observed values only; on-screen names unverified  |
| `CommonSet` | `GroupName:wstring`      | `groupName`                                                      | confirmed as a key separate from `RadioGroupName` |
| `ButtonSet` | `RadioGroupName:wstring` | `radioGroupName`; only the empty string observed, only in `+rbt` | observed values only                              |

Keys that are present but were seen with one value only, so their value
mapping is unverified: `CommonSet` `TabStop`, `Command`, `Editable`,
`ForeColor`, `Enabled`, `DrawFrame`, `Printable`; every `CharShapeSet` key
(`CharShapeID`, `FollowContext`, `AutoSize`, `WordWrap`); `ButtonSet`
`BackStyle`; `ComboBoxSet` `ListBoxRows`, `ListBoxWidth`, `EditEnable`;
`EditSet` `MultiLine`, `MaxLength`, `ScrollBars`, `TabKeyBehavior`,
`ReadOnly`, `AlignText`. `ButtonSet` of `+pbt` holds `Caption` only, while
HWPX `<hp:btn>` also writes `radioGroupName` and `triState`. `ForeColor` and
`BackColor` are decimal integers; every observed colour has equal red, green
and blue, so the channel order is unverified.

Current behaviour: the section decoder keeps the control as
`Hwp5Control::Unknown` and does not read the `FORM_OBJECT` child.
The projection in `src/projection/mod.rs` drops it and counts the drop per
ctrl id (`dropped_unknown`), and `project_to_core_internal` turns the counts into one
`Hwp5Warning::DroppedControl { control: "unknown_control", .. }` per ctrl id
whose reason names `form` and the number of drops. At most 16 distinct ctrl
ids get their own warning; further ids are summarized in one more warning. Core carries no form
content, so captions, values and edit text are absent from the output.

## 30. General OLE Objects (`$ole` components that are not charts)

Confirmed against documents saved by Hancom Office 2024 for Windows with
their HWPX companions, each holding one embedded spreadsheet shown either as
content or as an icon. The component prefix is parsed by
`Hwp5ShapeComponentOle` in `src/schema/section.rs`; the chart test lives in
`src/decoder/chart_ole.rs` and the drop in `src/projection/mod.rs` (last
paragraph). Offsets are into the record data and all multi-byte values are
little-endian.

The control is a three-level chain: `CTRL_HEADER` (`0x47`, ctrl id `gso`) →
`SHAPE_COMPONENT` (`0x4C`, one level deeper) → `SHAPE_COMPONENT_OLE` (`0x54`,
one level deeper again). In `ParaText` it occupies one `0x0B` extended
control slot (§8) whose ctrl id is `gso`. The observed record lengths are 160,
196 and 30 bytes.

`CTRL_HEADER` payload, only the fields compared with the HWPX companion:

| Offset        | Width    | Field                                                                                      | Status                                                          |
| ------------- | -------- | ------------------------------------------------------------------------------------------ | --------------------------------------------------------------- |
| `[4..8]`      | u32      | common object property word; `0x040A2210` observed                                         | observed values only                                            |
| `[16..24]`    | 2 × u32  | shown width and height, equal to HWPX `<hp:sz>`                                            | confirmed                                                       |
| `[24..28]`    | i32      | stacking order, the common object header field (§22.5); equal to HWPX `zOrder`, 1 observed | not carried: these objects are dropped (a chart OLE carries it) |
| `[36..40]`    | u32      | instance id (§6.1), equal to HWPX `<hp:ole id>`                                            | confirmed                                                       |
| `[44..46]`    | u16      | L, length of the object description in UTF-16 code units                                   | confirmed; one length observed                                  |
| `[46..46+2L]` | UTF-16LE | object description, equal to HWPX `<hp:shapeComment>`, CRLF included                       | confirmed; one string observed                                  |

`SHAPE_COMPONENT` (`0x4C`) payload. The type tag is written twice:

| Offset       | Width   | Field                                                                                       | Status               |
| ------------ | ------- | ------------------------------------------------------------------------------------------- | -------------------- |
| `[0..8]`     | 2 × u32 | component type `$ole`, written twice (bytes `65 6C 6F 24`); the fixed tag of this component | confirmed            |
| `[20..28]`   | 2 × u32 | original width and height, equal to HWPX `<hp:orgSz>`                                       | confirmed            |
| `[28..36]`   | 2 × u32 | current width and height; see the content/icon table                                        | confirmed            |
| `[42..50]`   | 2 × i32 | rotation centre, equal to HWPX `centerX`/`centerY`                                          | confirmed            |
| `[52..100]`  | 6 × f64 | translation matrix; identity observed                                                       | observed values only |
| `[100..148]` | 6 × f64 | scale matrix, equal to HWPX `<hc:scaMatrix>` rounded to six decimals                        | confirmed            |
| `[148..196]` | 6 × f64 | rotation matrix; identity observed                                                          | observed values only |

`SHAPE_COMPONENT_OLE` (`0x54`) payload, 30 bytes:

| Offset     | Width    | Field                                                                                                                                                                                                            | Status                                      |
| ---------- | -------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------- |
| `[0..4]`   | u32      | property word: `0x00010001` = shown as content, `0x00010004` = shown as icon                                                                                                                                     | observed values only; other bits unverified |
| `[4..8]`   | i32      | extent width, equal to HWPX `<hc:extent x>`                                                                                                                                                                      | confirmed                                   |
| `[8..12]`  | i32      | extent height, equal to HWPX `<hc:extent y>`                                                                                                                                                                     | confirmed                                   |
| `[12..14]` | u16      | BinData reference; 1 observed. Whether it counts DocInfo `BIN_DATA` records by position or names the stored id is not told apart here; the decoder reads it by position and warns when the two readings disagree | observed values only                        |
| `[14..26]` | 12 bytes | 0 observed                                                                                                                                                                                                       | unverified, not read                        |
| `[26..30]` | u32      | equal to HWPX `<hp:ole instid>`                                                                                                                                                                                  | confirmed; not read                         |

HWPX `<hp:ole>` therefore takes `id` from the `CTRL_HEADER` and `instid`
from the end of the `0x54` record; the two numbers differ. Only
`objectType="EMBEDDED"` and `hasMoniker="0"` were observed, so which bits of
the property word carry them is unverified, as is every display value other
than the two above.

How the two display modes differ:

| Value                                    | Shown as content                        | Shown as icon                         |
| ---------------------------------------- | --------------------------------------- | ------------------------------------- |
| `0x54` `[0..4]`                          | `0x00010001`                            | `0x00010004`                          |
| HWPX `drawAspect`                        | `CONTENT`                               | `ICON`                                |
| `0x4C` `[20..28]` and HWPX `orgSz`       | larger than the shown size              | equal to the shown size               |
| `0x4C` `[28..36]`                        | shown size                              | shown size                            |
| HWPX `curSz`                             | shown size                              | `0` × `0`                             |
| `0x4C` `[100..148]` and HWPX `scaMatrix` | shown size ÷ original size on both axes | identity                              |
| presentation streams in the stored CFB   | `\x02OlePres000`                        | `\x02OlePres000` and `\x02OlePres001` |

### 30.1 Storage

DocInfo `BIN_DATA` (`0x12`) for the object is 12 bytes:
`02 00 01 00 03 00 4F 00 4C 00 45 00`: property word `0x0002` (type 2,
`Hwp5BinDataType::Storage`), id 1, then the extension as a u16 length and
UTF-16LE text, `OLE`. The bytes live in the CFB stream
`BinData/BIN0001.OLE`, stored as raw DEFLATE like the record streams (§1) in
a file whose `FileHeader` compression flag is set.

Inflated, the stream is a u32 length followed by that many bytes, and those
bytes are a complete CFB file (`D0 CF 11 E0 A1 B1 1A E1`). The HWPX
companion keeps the same framing, 4-byte length included, in
`BinData/ole1.ole`, compressed with DEFLATE inside the ZIP. Inflated HWP5 bytes and the HWPX
part have the same length and differ only inside the modification-time field
of the inner CFB root directory entry; every stream of the inner CFB is
byte-identical between the two formats.

The inner CFB of the observed spreadsheet object holds `\x01Ole`,
`\x01CompObj`, `Workbook`, `\x05SummaryInformation`,
`\x05DocumentSummaryInformation` and the presentation streams. `Workbook`
is identical in both display modes. `\x02OlePres000` is present in both
modes and `\x02OlePres001` only when the object is shown as an icon; the
layout of these streams is unverified. No `/OOXMLChartContents` stream is
present, which is what separates this object from a chart.

### 30.2 HWPX companion

`<hp:ole>` is a direct child of `<hp:run>`, with no `<hp:switch>`,
`<hp:ctrl>` or `<hp:pic>` around it. `binaryItemIDRef="ole1"` names the
`content.hpf` item
`<opf:item id="ole1" href="BinData/ole1.ole" media-type="application/ole" isEmbeded="0"/>`
(the attribute is spelled `isEmbeded`); `META-INF/manifest.xml` has no entry
for it. Child order is `offset`, `orgSz`, `curSz`, `flip`, `rotationInfo`,
`renderingInfo` (`transMatrix`, `scaMatrix`, `rotMatrix`), `extent`,
`lineShape`, `sz`, `pos`, `outMargin`, `shapeComment`. Attributes seen with
one value only: `numberingType="PICTURE"`, `textWrap="SQUARE"`,
`textFlow="BOTH_SIDES"`, `lock="0"`, `dropcapstyle="None"`, `href=""`,
`groupLevel="0"`, `objectType="EMBEDDED"`, `hasMoniker="0"`,
`eqBaseLine="0"`, and `<hp:pos treatAsChar="0">`.

### 30.3 Current behaviour

`Hwp5ShapeComponentOle::parse` reads `[0..14]` of the `0x54` record;
`[14..30]` is not read and the property word is not carried further.
`project_ole_object_run` in `src/projection/mod.rs` hands the inflated
BinData bytes to `extract_chart_payload_from_inflated` in
`src/decoder/chart_ole.rs`, which strips the 4-byte length, opens the inner
CFB and looks for `/OOXMLChartContents`. With that stream the object becomes
a chart; without it the result is `ChartOleError::NotChart` and the object is
dropped with `Hwp5Warning::DroppedControl { control: "ole_object", .. }`
whose reason is `ole_payload_not_chart binary_data_id=N`. The HWPX decoder
does not open the payload: charts arrive as `<hp:switch>`/`<hp:case>`/`<hp:chart>`,
and an `<hp:ole>` run child is discarded while parsing and reported as lost
content of kind `ole` (`group_nested_unknown` when it sits inside a group
child).
