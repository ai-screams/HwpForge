# Filling a Korean Template (e.g. 국가과제 제안서)

For DOCX input, explicitly import with `convert-docx` / `convert_docx` / `hwpforge_convert_docx`, review conversion warnings, then apply this workflow to the output HWPX. Each edit still enforces its admission checks.

A template is an existing `.hwpx` (or `.hwp`) with fixed sections, headings, tables and placeholders (`(작성)`, `(여기에 … 작성하시오)`, `○○○`, 누름틀). The goal is to put the user's content in **while preserving unrelated content** — government submissions are checked for format. Every recipe writes to a new file and ends with the verify loop in SKILL.md.

## Pick the route

```bash
hwpforge outline template.hwpx --json     # headings, tables, fields
hwpforge fields template.hwpx --json      # any fillable 누름틀?
```

| The template has…                        | Route                                                   | Works on a 한컴-saved file?             |
| ---------------------------------------- | ------------------------------------------------------- | --------------------------------------- |
| fillable 누름틀                          | `fill --set name=value` (Recipe A)                      | yes                                     |
| text or table-cell placeholders          | `to-json --section N` → edit → `patch` (Recipe B)       | yes                                     |
| placeholders you want as reusable 누름틀 | `stamp` once, then `fill` ([stamp.md](stamp.md))        | yes when source editing is safe         |
| empty cells you address by grid position | `set-cell` ([structural-edit.md](structural-edit.md))   | yes for supported single-Text-run cells |
| a heading that needs new body paragraphs | `from-json --base` (Recipe C), only on explicit request | lossy — drops 한컴 package entries      |

For existing placeholders use Recipes A and B; to create reusable 누름틀, use `stamp` when source editing is safe. The full surface table is in [editing-workflow.md](editing-workflow.md).

Supported CLI/Python reads and the five editors accept a legacy `.hwp` template directly and produce `.hwpx`; there is no `.hwp` writer. Semantic conversion loss is refused unless explicitly accepted after reviewing warnings ([conversion policy](errors.md#hwp5-input-conversion)). MCP, `patch` and `from-json --base` still need explicit conversion. Converted HWPX has no 한컴 package entries, but editing admission checks still apply:

```bash
hwpforge convert-hwp5 template.hwp -o template.hwpx
```

## Recipe A — fill 누름틀

```bash
hwpforge fill template.hwpx --set 과제명="AI 문서 자동화" --set 기관명="AiScream" -o 제안서_제출본.hwpx --json
hwpforge diff template.hwpx 제안서_제출본.hwpx --json
```

All-or-nothing: an unknown, duplicate or empty value fails the whole call and writes nothing. In the diff, `field_values` shows one `value_changed` per name, and `raw` entries at `$.layout_cache` show the paragraphs whose caches were dropped: filled paragraphs that fail the conservative one-line check or are invalidated by the layout, and in some layouts later ones ([which ones](editing-workflow.md#layout-caches-after-fill-and-patch)) — expected. If the template had a Preview, `package.removed` also lists `Preview/PrvText.txt`, `Preview/PrvImage.png`, and an empty `Preview/` directory if present. `package.changed` includes `META-INF/container.xml` when Preview rootfile lines are removed and `Contents/content.hpf` when Preview manifest/spine connections are removed. These are normal for both Recipes A and B; stop on unrelated removals or descriptor changes. Definition renumbering and other unsupported header differences can still require document re-encoding. Source-preserving patch and fill, and set-cell when it takes the source-preserving path, keep a header that differs only by older Hancom direct paragraph-measure or tab definitions byte-for-byte instead of rewriting the whole document; decoding may still report PARAGRAPH_MEASURE_NORMALIZED and CONTENT_LOST without the output losing that content. When definition renumbering or another header difference forces a whole-document rewrite that would lose unread content, patch and fill refuse with ENCODE_SEMANTIC_LOSS and produce no output. A patch that leaves the text unchanged is refused in this case too.

## Recipe B — replace placeholder text (body and table cells)

```bash
hwpforge to-json template.hwpx --section 0 -o sec.json
#   edit Text values in sec.json (script below); keep every paragraph, keep `preservation`
hwpforge patch template.hwpx --section 0 sec.json -o 제안서_제출본.hwpx --json
hwpforge validate 제안서_제출본.hwpx --json
hwpforge diff template.hwpx 제안서_제출본.hwpx --json      # intended text/cache changes and the Preview delta above
```

Body placeholders are usually unique, so a text → value map works. **Table placeholders repeat** (`(작성)` in every budget cell), so fill tables by **logical grid address**: find the row whose label sits in logical column 0, then set logical columns 1, 2, … from each cell's `addr` (array position differs from the grid when cells are merged). The script is all-or-nothing: every requested value must land exactly once, otherwise it writes nothing and lists why.

```python
import json
import sys

d = json.load(open("sec.json"))

BODY = {  # placeholder paragraph text → replacement
    "(연구개발 목표를 작성하시오)": "본 과제는 …를 목표로 한다.",
}
BUDGET = {  # 연구비 표: row label (logical column 0) → values for logical columns 1, 2, …
    "인건비": ["120,000", "130,000"],
    "재료비": ["30,000", "20,000"],
}

def cell_text(cell):  # all text of a cell
    return "\n".join("".join(r["content"].get("Text", "") for r in p["runs"]) for p in cell["paragraphs"])

def set_text(cell, value):
    # Only a cell with ONE paragraph holding ONE Text run is replaced; anything
    # richer (bold + plain runs, several lines, a control) would keep old text.
    paras = cell["paragraphs"]
    if len(paras) != 1 or len(paras[0]["runs"]) != 1 or "Text" not in paras[0]["runs"][0]["content"]:
        raise ValueError(f"cell {cell['addr']} is not a single plain run: {cell_text(cell)!r}")
    paras[0]["runs"][0]["content"]["Text"] = value

errors = []
body_hits = {k: 0 for k in BODY}
tables = []
for p in d["section"]["paragraphs"]:
    for r in p.get("runs", []):
        c = r.get("content", {})
        if c.get("Text") in BODY:
            body_hits[c["Text"]] += 1
            c["Text"] = BODY[c["Text"]]
        if "Table" in c:
            tables.append(c["Table"])
for key, n in body_hits.items():
    if n != 1:
        errors.append(f"body placeholder {key!r} found {n} times (need exactly 1)")

label_hits = {k: [] for k in BUDGET}
for ti, t in enumerate(tables):
    cells = [cell for row in t["rows"] for cell in row["cells"]]
    if any("addr" not in cell for cell in cells):
        errors.append(f"table {ti} has cells without addr — re-export with to-json")
        continue
    grid = {(cell["addr"]["row"], cell["addr"]["col"]): cell for cell in cells}  # logical grid, merged cells at their anchor
    for (row, col), cell in grid.items():
        if col == 0 and cell_text(cell) in BUDGET:
            label_hits[cell_text(cell)].append((ti, row, grid))
for label, hits in label_hits.items():
    if len(hits) != 1:
        errors.append(f"row label {label!r} found {len(hits)} times (need exactly 1)")
        continue
    ti, row, grid = hits[0]
    for col, value in enumerate(BUDGET[label], start=1):
        cell = grid.get((row, col))
        if cell is None:
            errors.append(f"{label!r}: table {ti} has no cell at logical row {row}, col {col}")
            continue
        try:
            set_text(cell, value)
        except ValueError as e:
            errors.append(f"{label!r} col {col}: {e}")

if errors:  # nothing is written — sec.json stays as exported
    sys.exit("not applied:\n  " + "\n  ".join(errors))
json.dump(d, open("sec.json", "w"), ensure_ascii=False)
print(f"applied {len(BODY)} body placeholder(s) and {sum(len(v) for v in BUDGET.values())} cell(s)")
```

Measured on 0.16.6 (tables converted from Markdown, then `to-json --section 0`):

| Input                                                           | Output                                                                                                                        | `sec.json`            |
| --------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- | --------------------- |
| body placeholder + 인건비/재료비 rows with plain `(작성)` cells | `applied 1 body placeholder(s) and 4 cell(s)`; after `patch`, `diff` shows paragraph 1 and cells (1,1) (1,2) (2,1) (2,2) only | rewritten             |
| same, but 재료비 1년차 is `**(작성)** 원` (two runs)            | `not applied:` / `'재료비' col 1: cell {'row': 2, 'col': 1} is not a single plain run: '(작성) 원'`, exit 1                   | unchanged (same hash) |

On a merged table (label `비고` spanning rows 1–2), row 2 of the export holds a single cell whose `addr` is (2,1) at array index 0 — selecting by `addr` put the value in (1,1) as intended. An empty cell exports as one `Text` run with `""`, so it passes the check.

`patch` accepts a section replacement with text-only changes, so change only `Text` values here — adding or removing a paragraph fails with `structural change detected`.

## Recipe C — add paragraphs under a heading (rebuild, only on explicit request)

Only when the user explicitly asks for new paragraphs in this file and accepts the loss below, a new output file, and checking it in 한컴 (SKILL.md rule 5). Never as a way around a `set-cell`/`insert-para`/`stamp` refusal.

```bash
hwpforge to-json template.hwpx -o full.json
#   insert paragraph objects into document.sections[N].paragraphs after the heading,
#   copying para_shape_id / char_shape_id from a neighbouring body paragraph (never invent IDs)
hwpforge from-json full.json -o 제안서_제출본.hwpx --base template.hwpx --json
hwpforge diff template.hwpx 제안서_제출본.hwpx --json
```

On a 한컴-saved template the rebuild drops `Preview/*` and `META-INF/container.rdf` (the diff lists them under `package.removed`) and the line-layout caches around each change (`warnings: ["layout cache dropped …"]`), and elements HwpForge does not model — form controls, master pages, some advanced formatting — can disappear. Tell the user, and have them open the result in 한컴 before submitting. `insert-para` can add paragraphs without a rebuild, including on Hancom-saved input when its source-preserving checks pass. See [structural-edit.md](structural-edit.md) for anchor limits and refusal rules. Paragraph-insert code: [editing-workflow.md](editing-workflow.md).

## Checklist before handing it over

- [ ] Output is a new file; the template is untouched
- [ ] `warnings` read and reported
- [ ] `validate` exits 0
- [ ] `diff` shows only the intended fields/paragraphs/cells (plus the expected entries in SKILL.md's table)
- [ ] (rebuild, or anything going to a government office) opened in 한컴 and checked
