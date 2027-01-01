"""Successful operation reports match the stub; failures match the error contract.

The Rust extension and its Python wrappers share these observable contracts.
"""

from __future__ import annotations

import ast
import base64
import io
import json
import zipfile
from collections.abc import Mapping
from typing import TYPE_CHECKING

import _stub
import pytest
from _ffi_names import (
    BYTES_AND_REPORT,
    FFI_FUNCTIONS,
    REPORT_ONLY,
    REPORTS,
    SHAPES,
    TEXT_AND_REPORT,
)
from conftest import FONT_UNRESOLVED, REPO, all_paragraphs

import hwpforge
from hwpforge import Document, HwpForgeError, _hwpforge

if TYPE_CHECKING:
    from hwpforge._hwpforge import StampAction, StampCandidate, StampRequestV2, StampSpec


def _always_reports_warnings(name: str) -> bool:
    report = REPORTS[name]
    return report is not None and "warnings" in _stub.typed_dict_keys(report)[0]


# 이것을 실패시키는 것: 유효한 입력이 없는 성공 호출을 호출표에 포함하기.
WARNING_FUNCTIONS = tuple(
    name for name in FFI_FUNCTIONS if name != "convert_hwp5" and _always_reports_warnings(name)
)
"""Every function whose report always carries a `warnings` list."""


def _report_of(name: str, returned: object) -> dict:
    """Unwrap the report from what `name` returned, checking the shape on the way."""
    shape = SHAPES[name]
    if shape is REPORT_ONLY:
        assert isinstance(returned, dict), f"{name} must return a dict, got {type(returned)}"
        return returned

    assert isinstance(returned, tuple), f"{name} must return a tuple, got {type(returned)}"
    assert len(returned) == 2, f"{name} must return two values, got {len(returned)}"
    output, report = returned
    if shape is BYTES_AND_REPORT:
        assert isinstance(output, bytes), f"{name} must produce bytes, got {type(output)}"
        assert output, f"{name} produced empty bytes"
    else:
        assert shape is TEXT_AND_REPORT
        assert isinstance(output, str), f"{name} must produce str, got {type(output)}"
    assert isinstance(report, dict), f"{name} must report a dict, got {type(report)}"
    return report


def _call(name: str, ffi_calls: dict) -> dict:
    """Call `name` with its smallest valid arguments and return its report."""
    # 이것을 실패시키는 것: DOCX 변환에 다른 report를 연결하면 실제 반환 키와 스텁이 달라진다.
    if name == "convert_docx":
        from test_convert_docx import package

        args, kwargs = (package("<w:p/>"),), {}
    else:
        args, kwargs = ffi_calls[name]
    return _report_of(name, getattr(_hwpforge, name)(*args, **kwargs))


# 이것을 실패시키는 것: 유효한 입력이 없는 성공 호출을 매개변수 집합에 포함하기.
@pytest.mark.parametrize("name", tuple(name for name in FFI_FUNCTIONS if name != "convert_hwp5"))
def test_ffi_contract(name: str, ffi_calls: dict) -> None:
    report = _call(name, ffi_calls)

    stub_name = REPORTS[name]
    if stub_name is None:
        assert report, f"{name} returned an empty schema"
        return
    required, optional = _stub.typed_dict_keys(stub_name)
    observed = set(report)
    assert required <= observed, f"{name} is missing {sorted(required - observed)}"
    extra = sorted(observed - required - optional)
    assert not extra, f"{name} reports keys the stub does not declare: {extra}"


@pytest.mark.parametrize("name", WARNING_FUNCTIONS)
def test_warnings_are_data_not_python_warnings(name: str, ffi_calls: dict) -> None:
    """A warning is always a list of `{code, message}` objects in the report."""
    report = _call(name, ffi_calls)

    assert isinstance(report["warnings"], list)
    for warning in report["warnings"]:
        # 이것을 실패시키는 것: 모든 함수에 context를 허용하면 기존 FFI 경고 키 확장을 놓친다.
        allowed = {"code", "message", "hint"}
        if name == "convert_docx":
            allowed.add("context")
        assert set(warning) <= allowed
        assert isinstance(warning["code"], str)
        assert warning["code"]
        assert isinstance(warning["message"], str)


# 이것을 실패시키는 것: context를 무조건 허용하면 기존 함수의 예기치 않은 키를 놓친다.
@pytest.mark.parametrize(
    "name", tuple(name for name in WARNING_FUNCTIONS if name != "convert_docx")
)
def test_other_ffi_warning_keys_reject_import_context(
    name: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    report = {"warnings": [{"code": "TEST", "message": "warning", "context": {}}]}
    monkeypatch.setitem(globals(), "_call", lambda *_: report)
    with pytest.raises(AssertionError):
        test_warnings_are_data_not_python_warnings(name, {})


def test_to_md_carries_the_images_as_bytes(picture_bytes: bytes) -> None:
    """`images` must be a map of `bytes`, not of lists of integers."""
    _text, report = _hwpforge.to_md(picture_bytes, mode="styled")

    assert report["images"], "the picture fixture must export at least one image"
    for key, value in report["images"].items():
        assert isinstance(key, str)
        assert isinstance(value, bytes), f"{key} came back as {type(value)}"


def test_lossy_markdown_reports_what_it_dropped(table_bytes: bytes) -> None:
    """Markdown cannot express a merged cell, and the export says so rather than lying."""
    _text, report = _hwpforge.to_md(table_bytes, mode="lossy")

    assert report["mode"] == "lossy"
    assert "TABLE_MERGE_FLATTENED" in [warning["code"] for warning in report["warnings"]]


def test_to_pdf_renders_with_the_committed_test_fonts(
    synthetic_face_bytes: bytes, pdf_font_dir: str
) -> None:
    """The strict path: default fatal mode, every face resolved, nothing lost."""
    data, report = _hwpforge.to_pdf(synthetic_face_bytes, font_dirs=[pdf_font_dir])

    assert data.startswith(b"%PDF")
    assert report["pages"] >= 1
    assert set(report) == {"pages", "warnings"}
    assert report["warnings"] == [], "a document whose faces all resolve loses nothing"


def test_an_unresolved_face_is_refused_rather_than_drawn_as_blanks(pdf_bytes: bytes) -> None:
    """No font substitution, ever: a face the renderer cannot find is an error."""
    with pytest.raises(HwpForgeError) as caught:
        _hwpforge.to_pdf(pdf_bytes)

    assert caught.value.code == "PDF_RENDER_FAILED"
    assert caught.value.cause == FONT_UNRESOLVED
    # 이것을 실패시키는 것: 입력의 폰트 이름과 다른 이름을 기대하기.
    assert "HwpForge Missing Test Face" in caught.value.message


def test_a_document_without_a_layout_cache_says_which_section(pdf_font_dir: str) -> None:
    """The second classification carries `location` when the renderer knows one."""
    generated, _report = _hwpforge.convert_md("# 제목\n\n본문입니다.\n")

    with pytest.raises(HwpForgeError) as caught:
        _hwpforge.to_pdf(generated, font_dirs=[pdf_font_dir])

    assert caught.value.cause == {
        "stage": "render",
        "code": "NO_RENDERABLE_CACHE",
        "location": "s0",
    }


def test_a_failure_outside_the_renderer_classifies_once() -> None:
    """`cause` is `None`, not an empty dict, for everything that is not a render."""
    with pytest.raises(HwpForgeError) as caught:
        _hwpforge.outline(b"not an hwpx package at all")

    assert caught.value.cause is None


@pytest.mark.parametrize(
    ("call", "code"),
    [
        # ty: ignore[invalid-argument-type] - the value outside the set is the point
        (lambda data: _hwpforge.to_md(data, mode="nope"), "INVALID_INPUT"),
        # ty: ignore[invalid-argument-type] - the value outside the set is the point
        (lambda data: _hwpforge.to_pdf(data, discovery="nope"), "INVALID_DISCOVERY"),
        # ty: ignore[invalid-argument-type] - a JSON string is exactly what is refused
        (lambda data: _hwpforge.stamp(data, request="{}"), "INVALID_STAMP_MAP"),
    ],
)
def test_a_value_outside_the_allowed_set_is_an_operation_error(call, code, table_bytes) -> None:
    """A wrong enum value is refused by the operation, not by PyO3's converter."""
    with pytest.raises(HwpForgeError) as caught:
        call(table_bytes)

    assert caught.value.code == code
    assert caught.value.cause is None


def test_an_unknown_schema_kind_is_an_operation_error() -> None:
    with pytest.raises(HwpForgeError) as caught:
        _hwpforge.schema(kind="nope")  # ty: ignore[invalid-argument-type] - refused on purpose

    assert caught.value.code == "INVALID_INPUT"


def test_a_malformed_spec_is_a_python_value_error(table_bytes: bytes) -> None:
    """Structural argument failures stay as what the converter raised."""
    with pytest.raises(ValueError, match="specs") as caught:
        # ty: ignore[invalid-argument-type,missing-typed-dict-key] - malformed on purpose
        _hwpforge.set_cell(table_bytes, specs=[{"text": "x"}])

    assert not isinstance(caught.value, HwpForgeError)


def test_the_assets_list_is_tagged_by_kind() -> None:
    """`convert_md` reports each image as one of three tagged shapes."""
    _data, report = _hwpforge.convert_md("# 제목\n\n![a](missing.png)\n")

    assets = report["assets"]
    assert [asset["kind"] for asset in assets] == ["dropped"]
    dropped = assets[0]
    assert dropped["kind"] == "dropped"
    assert set(dropped) == {"kind", "occurrence", "reason"}
    assert set(dropped["occurrence"]) == {"paragraph", "run"}
    assert dropped["reason"] == "no_base_dir"


def test_an_empty_image_target_is_reported_and_left_out() -> None:
    """`![x]()` (shared fixture) gives one `IMAGE_EMBED_SKIPPED` and no picture."""
    markdown = (REPO / "tests" / "fixtures" / "markdown" / "empty-image-target.md").read_text(
        encoding="utf-8"
    )

    data, report = _hwpforge.convert_md(markdown)

    assert [w["code"] for w in report["warnings"]] == ["IMAGE_EMBED_SKIPPED"]
    assert report["assets"] == []
    with zipfile.ZipFile(io.BytesIO(data)) as package:
        assert b"<hp:pic " not in package.read("Contents/section0.xml")


def test_an_embedded_asset_names_its_key_and_format(tmp_path) -> None:
    """A resolvable image is embedded, and its format keeps Core's own spelling."""
    png = base64.b64decode(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="
    )
    (tmp_path / "a.png").write_bytes(png)

    _data, report = _hwpforge.convert_md("# 제목\n\n![a](a.png)\n", base_dir=tmp_path)

    embedded = report["assets"][0]
    assert embedded["kind"] == "embedded"
    assert set(embedded) == {"kind", "occurrence", "key", "format"}
    assert embedded["format"] == "Png", "Core's ImageFormat is not renamed"
    assert embedded["key"].endswith(".png")


def test_a_failure_raises_hwpforge_error_with_a_code() -> None:
    with pytest.raises(HwpForgeError) as caught:
        _hwpforge.outline(b"not an hwpx package at all")

    assert caught.value.code == "DECODE_FAILED"
    assert caught.value.message
    assert str(caught.value).startswith("DECODE_FAILED: ")


def test_an_unknown_preset_is_refused(table_bytes: bytes) -> None:
    with pytest.raises(HwpForgeError) as caught:
        _hwpforge.restyle(table_bytes, preset="no-such-preset")

    assert caught.value.code == "PRESET_NOT_FOUND"


def test_a_bad_argument_type_is_a_python_error(table_bytes: bytes) -> None:
    """PyO3's own conversion errors are not wrapped."""
    with pytest.raises(TypeError):
        # ty: ignore[invalid-argument-type] - the wrong type is the point of the test
        _hwpforge.inspect(table_bytes, styles="yes")


def test_read_without_a_target_is_refused(table_bytes: bytes) -> None:
    with pytest.raises(HwpForgeError) as caught:
        _hwpforge.read(table_bytes)

    assert caught.value.code == "READ_TARGET_REQUIRED"


def _keys_match_stub(value: Mapping[str, object], stub_name: str) -> None:
    """Assert one object's keys against the stub's TypedDict for it."""
    required, optional = _stub.typed_dict_keys(stub_name)
    observed = set(value)
    assert required <= observed, f"{stub_name} is missing {sorted(required - observed)}"
    extra = sorted(observed - required - optional)
    assert not extra, f"{stub_name} has keys the stub does not declare: {extra}"


# 이것을 실패시키는 것: context/중첩 필드 삭제·필수성 변경, stage Literal 또는 count 타입 변경,
# 클래스 전체를 total=False 로 바꿔 필수 키를 선택으로 만드는 것.
def test_warning_context_stub_matches_nested_payload() -> None:
    # Runtime transport is exercised in the Rust results tests; these payloads
    # pin the stub even before an operation starts producing contextual warnings.
    minimal = {"format": "docx", "stage": "decode", "loss": "color", "action": "omit"}
    positioned = {
        **minimal,
        "part": "word/document.xml",
        "location": "paragraph[2]/run[3]",
        "count": 20_000,
    }
    for context in [minimal, positioned]:
        _keys_match_stub({"code": "TEST", "message": "message", "context": context}, "WarningInfo")
        _keys_match_stub(context, "WarningContext")
    assert _stub.typed_dict_keys("WarningInfo") == (
        frozenset({"code", "message"}),
        frozenset({"hint", "context"}),
    )
    assert _stub.typed_dict_keys("WarningContext") == (
        frozenset({"format", "stage", "loss", "action"}),
        frozenset({"part", "location", "count"}),
    )

    module = ast.parse(_stub.STUB_PATH.read_text(encoding="utf-8"))
    annotations = {
        node.name: {
            field.target.id: ast.unparse(field.annotation)
            for field in node.body
            if isinstance(field, ast.AnnAssign) and isinstance(field.target, ast.Name)
        }
        for node in module.body
        if isinstance(node, ast.ClassDef)
    }
    assert annotations["WarningInfo"]["context"] == "NotRequired[WarningContext]"
    assert annotations["WarningContext"] == {
        "format": "str",
        "stage": "Literal['decode', 'project', 'encode']",
        "part": "NotRequired[str]",
        "location": "NotRequired[str]",
        "loss": "str",
        "action": "str",
        "count": "NotRequired[int]",
    }


def test_a_body_paragraph_carries_no_variant_keys(table_bytes: bytes) -> None:
    body = [para for para in all_paragraphs(table_bytes) if para["kind"] == "body"]

    assert body, "the fixture must have at least one plain paragraph"
    for paragraph in body:
        _keys_match_stub(paragraph, "BodyParagraph")


def test_a_heading_paragraph_carries_its_level(heading_and_numbered_bytes: bytes) -> None:
    headings = [
        para for para in all_paragraphs(heading_and_numbered_bytes) if para["kind"] == "heading"
    ]

    assert headings, "the fixture must have at least one heading"
    for paragraph in headings:
        _keys_match_stub(paragraph, "HeadingParagraph")
        assert 1 <= paragraph["level"] <= 6


def test_a_list_paragraph_carries_its_family_depth_and_checkbox(
    checkable_list_bytes: bytes, heading_and_numbered_bytes: bytes
) -> None:
    """`checked` is present on every list item and `None` when it is not checkable."""
    checkable = [para for para in all_paragraphs(checkable_list_bytes) if para["kind"] == "list"]
    numbered = [
        para
        for para in all_paragraphs(heading_and_numbered_bytes)
        if para["kind"] == "list" and para["numbered"]
    ]

    assert checkable, "the fixture must have checkable list items"
    assert numbered, "the fixture must have a numbered list item"
    for paragraph in checkable + numbered:
        _keys_match_stub(paragraph, "ListParagraph")
        assert isinstance(paragraph["numbered"], bool)
        assert isinstance(paragraph["level"], int)
    assert {para["checked"] for para in checkable} == {True, False}
    assert all(para["checked"] is None for para in numbered)


def test_inspect_includes_the_style_summary_only_when_asked(table_bytes: bytes) -> None:
    """`styles` is absent, not `None`, when it was not requested."""
    without = _hwpforge.inspect(table_bytes, styles=False)
    with_styles = _hwpforge.inspect(table_bytes, styles=True)

    assert "styles" not in without
    assert "styles" in with_styles
    assert set(with_styles["styles"]) == {"fonts", "char_shapes", "para_shapes"}


def test_stamp_includes_the_manifest_only_when_asked(
    generated_bytes: bytes, stamp_request: StampRequestV2
) -> None:
    """`manifest` is the only key that comes and goes; the apply-phase outcome
    (`stamped`, `stamped_cells`, `ignored`, `skipped_guarded`) is always there,
    manifest or not."""
    _bytes, without = _hwpforge.stamp(generated_bytes, request=stamp_request, manifest=False)
    _again, with_manifest = _hwpforge.stamp(generated_bytes, request=stamp_request, manifest=True)

    apply_phase = {"stamped", "stamped_cells", "ignored", "skipped_guarded", "warnings"}
    assert set(without) == apply_phase
    assert set(with_manifest) == apply_phase | {"manifest"}
    _keys_match_stub(with_manifest["manifest"], "StampManifest")


def test_a_warning_is_absent_or_a_string_never_none(stale_line_cache_bytes: bytes) -> None:
    """The optional `hint` follows the same absent-not-null rule as every other key."""
    report = _hwpforge.outline(stale_line_cache_bytes)

    assert report["warnings"], "the fixture must produce at least one warning"
    for warning in report["warnings"]:
        _keys_match_stub(warning, "WarningInfo")
        if "hint" in warning:
            assert isinstance(warning["hint"], str)
            assert warning["hint"]


def _delete_with_a_string(data: bytes) -> object:
    return _hwpforge.delete_para(data, section=0, indexes="01")  # ty: ignore[invalid-argument-type]


def _set_cell_with_a_string(data: bytes) -> object:
    return _hwpforge.set_cell(data, specs="x")  # ty: ignore[invalid-argument-type]


def _render_with_a_string(data: bytes) -> object:
    # ty cannot flag this one: a `str` genuinely satisfies `Sequence[str]`, so
    # the runtime refusal is the only thing standing between a caller and four
    # one-character font directories.
    return _hwpforge.to_pdf(data, font_dirs="/tmp")


@pytest.mark.parametrize(
    "call",
    [
        pytest.param(_delete_with_a_string, id="indexes"),
        pytest.param(_set_cell_with_a_string, id="specs"),
        pytest.param(_render_with_a_string, id="font_dirs"),
    ],
)
def test_a_string_is_never_taken_as_a_sequence_of_characters(call, generated_bytes) -> None:
    """Every sequence parameter refuses a bare string rather than iterating it.

    A `str` satisfies `Sequence[str]`, so a caller who passes one where a list
    belongs gets no help from the type checker. Each of these would otherwise
    mean something absurd but well-formed: two paragraph indexes from `"01"`,
    four one-character font directories from a path.
    """
    with pytest.raises(TypeError):
        call(generated_bytes)


ACCEPTED_TEXT = [
    pytest.param(lambda: "가", 1, id="str"),
    pytest.param(lambda: ["가", "나"], 2, id="list"),
    pytest.param(lambda: ("가", "나"), 2, id="tuple"),
]

REFUSED_TEXT = [
    pytest.param(lambda: {"a": 1}, id="dict"),
    pytest.param(lambda: {"가"}, id="set"),
    pytest.param(lambda: (character for character in "가나"), id="generator"),
    pytest.param(lambda: bytearray(), id="bytearray"),
    pytest.param(lambda: b"x", id="bytes"),
    pytest.param(lambda: memoryview(b"x"), id="memoryview"),
    pytest.param(lambda: 3, id="int"),
    pytest.param(lambda: None, id="none"),
]


@pytest.mark.parametrize(("make", "expected"), ACCEPTED_TEXT)
def test_insert_para_accepts_a_string_or_a_real_sequence(
    make, expected: int, generated_bytes: bytes
) -> None:
    """One paragraph for a string, one per element for a list or a tuple."""
    _data, report = _hwpforge.insert_para(generated_bytes, section=0, anchor=0, text=make())

    assert report["inserted"] == expected


@pytest.mark.parametrize("make", REFUSED_TEXT)
def test_insert_para_refuses_anything_else_iterable(make, generated_bytes: bytes) -> None:
    """Being iterable is not enough to be a list of paragraphs.

    A mapping would insert its keys, a set would insert in an order nobody
    chose, a generator would be consumed by the call and leave the caller with
    an empty one, and the buffer types iterate into integers. Each is a
    mistake worth a `TypeError` rather than a document the caller did not ask
    for.
    """
    with pytest.raises(TypeError):
        _hwpforge.insert_para(generated_bytes, section=0, anchor=0, text=make())


def test_insert_para_names_the_element_that_was_not_a_string(generated_bytes: bytes) -> None:
    """The message points at the offending index, not just at the argument."""
    with pytest.raises(TypeError, match=r"text\[1\]"):
        # ty: ignore[invalid-argument-type] - the wrong element type is the point
        _hwpforge.insert_para(generated_bytes, section=0, anchor=0, text=["가", 1])


def test_insert_para_names_the_type_it_would_not_take(generated_bytes: bytes) -> None:
    with pytest.raises(TypeError, match="got generator"):
        # ty: ignore[invalid-argument-type] - a generator is not a sequence, which is the point
        _hwpforge.insert_para(
            generated_bytes, section=0, anchor=0, text=(character for character in "가나")
        )


def test_insert_para_with_an_empty_sequence_is_an_operation_error(generated_bytes: bytes) -> None:
    """Empty is well-typed but meaningless, so the operation refuses it, not the converter."""
    with pytest.raises(HwpForgeError) as caught:
        _hwpforge.insert_para(generated_bytes, section=0, anchor=0, text=[])

    assert caught.value.code == "INSERT_TEXT_REQUIRED"


# ── inspect: shallow vs. deep counts ───────────────────────────


def test_inspect_reports_shallow_and_deep_table_counts_separately(
    nested_table_bytes: bytes,
) -> None:
    """A table nested inside another table's cell is deep-only for the outer count."""
    report = _hwpforge.inspect(nested_table_bytes)

    section = report["section_details"][0]
    assert section["top_level_tables"] == 1, "only the outer table is a top-level run"
    assert section["tables"] == 2, "the nested table is counted deeply"
    assert section["top_level_tables"] != section["tables"]
    assert section["top_level_images"] == 0
    assert section["top_level_charts"] == 0


def test_inspect_section_matches_its_stub(table_bytes: bytes) -> None:
    """`InspectSection` carries nine `all_`/`deep_`/`top_level_non_empty_`
    counts beside the top-level ones — the runtime dict's key set must match
    the stub exactly, so a rename on the Rust side cannot land without the
    stub following it."""
    sections = _hwpforge.inspect(table_bytes)["section_details"]

    assert sections, "the fixture must have at least one section"
    for section in sections:
        _keys_match_stub(section, "InspectSection")


# ── from_json ───────────────────────────────────────────────────


def test_from_json_reports_the_generated_paragraph_count(table_bytes: bytes) -> None:
    """`paragraphs` counts top-level (body-flow) paragraphs only, the same
    definition `InspectSection.top_level_paragraphs` uses — not the deep count
    that also walks into table cells."""
    exported = _hwpforge.to_json(table_bytes)
    section_details = _hwpforge.inspect(table_bytes)["section_details"]
    expected = sum(section["top_level_paragraphs"] for section in section_details)

    _data, report = _hwpforge.from_json(json.dumps(exported["document"]))

    assert report["paragraphs"] == expected


def test_from_json_without_styles_rejects_document_references(table_bytes: bytes) -> None:
    # 이것을 실패시키는 것: styles 없는 v3 참조를 default 위치로 추측.
    exported = _hwpforge.to_json(table_bytes, styles=False)["document"]
    assert exported["format_version"] == 3
    assert "styles" not in exported
    with pytest.raises(Exception, match="style_ref"):
        _hwpforge.from_json(json.dumps(exported))


# ── stamp: apply-phase counters ────────────────────────────────


def test_stamp_reports_the_apply_phase_outcome(stamp_placeholder_bytes: bytes) -> None:
    """One candidate named, one explicitly ignored, one left because it is guarded."""
    plan = _hwpforge.stamp_plan(stamp_placeholder_bytes)
    unguarded = [c for c in plan["text"] if c["guard"] is None]
    assert len(unguarded) >= 2, "the fixture must offer at least two unguarded candidates"

    def spec(candidate: StampCandidate, action: StampAction) -> StampSpec:
        return {
            "section": candidate["section"],
            "path": candidate["path"],
            "span": candidate["span"],
            "marker": candidate["marker"],
            "action": action,
        }

    text: list[StampSpec] = [
        spec(unguarded[0], {"field": {"name": "게이트필드1", "hint": None}}),
        spec(unguarded[1], "ignore"),
    ]
    request: StampRequestV2 = {
        "schema_version": plan["schema_version"],
        "source_sha256": plan["source_sha256"],
        "text": text,
        "cells": [],
    }

    _data, report = _hwpforge.stamp(stamp_placeholder_bytes, request=request, manifest=True)

    assert len(report["stamped"]) == 1
    assert report["stamped"][0]["name"] == "게이트필드1"
    assert report["stamped_cells"] == []
    assert report["ignored"] == 1
    assert report["skipped_guarded"] >= 1, "the ※ instruction-context checkbox is guarded"
    for field in report["stamped"]:
        _keys_match_stub(field, "StampedField")


# ── convert_md: every built-in preset ──────────────────────────


def test_convert_md_accepts_every_builtin_preset() -> None:
    presets = [p["name"] for p in _hwpforge.templates()["presets"]]
    assert presets, "the preset table must not be empty"

    for name in presets:
        data, report = _hwpforge.convert_md("# 제목\n\n본문입니다.\n", preset=name)
        assert data, f"preset {name!r} produced no bytes"
        assert report["sections"] == 1


def test_convert_md_rejects_an_unknown_preset() -> None:
    with pytest.raises(HwpForgeError) as caught:
        _hwpforge.convert_md("# 제목\n\n본문입니다.\n", preset="no-such-preset")

    assert caught.value.code == "PRESET_NOT_FOUND"


def test_io_hierarchy_and_restoration(tmp_path, monkeypatch, table_bytes):
    # 이것을 실패시키는 것: OSError 포장/복원 제거, DECODE_FAILED를 INVALID_INPUT으로 치환.
    # 이것을 실패시키는 것: convert ops 의 decoder Core 갈래를 HWP5_CONVERT_FAILED 로 되돌리기.
    # 이것을 실패시키는 것: set_cell의 실제 bytes를 손상 입력으로 교체.
    # PY2 unreachable 건너뛰기 제거.
    import copy
    import errno
    import pickle
    from functools import partial
    from pathlib import Path

    from hwpforge import Document, HwpForgeFileNotFoundError, HwpForgeIOError, convert_hwp5

    data = Path(__file__).resolve().parents[2] / "hwpforge/tests/data"
    manifest = json.loads((data / "error_contract_018.json").read_text())
    stamp_input = _stamp_admission_input()
    calls = {
        "decode.input": partial(
            Document(
                (
                    Path(__file__).resolve().parents[2] / "hwpforge/tests/data/corrupt-input.hwpx"
                ).read_bytes()
            ).read,
            section=0,
        ),
        "io.missing": partial(Document.open, tmp_path / "missing.hwpx"),
        "io.read": partial(Document.open, tmp_path / "unreadable.hwpx"),
        "io.write": partial(Document(b"x").save, tmp_path / "unwritable.hwpx"),
        "read.section": partial(Document(table_bytes).read, section=999),
        "read.table": partial(Document(table_bytes).read, table=999),
        "read.field": partial(Document(table_bytes).read, field="missing"),
        "patch.input_decode": partial(
            Document((data / "patch-inner-decode.hwpx").read_bytes()).patch,
            section=0,
            patch=(data / "patch-inner-decode.section.json").read_text(encoding="utf-8"),
        ),
        "patch.missing_metadata_first": partial(
            Document((data / "patch-inner-decode.hwpx").read_bytes()).patch,
            section=0,
            patch=(data / "patch-no-metadata.section.json").read_text(encoding="utf-8"),
        ),
        "fill.input_decode": partial(
            Document((data / "corrupt-input.hwpx").read_bytes()).fill, {"a": "b"}
        ),
        # a decoder Core error (broken table borderFill reference) is a decode failure.
        "hwp5.decode_core": partial(
            convert_hwp5, (data / "hwp5-dangling-table-border-fill.hwp").read_bytes()
        ),
        # `to_pdf` detects the container by content, so HWP5 bytes take the HWP5 leg.
        "hwp5.to_pdf.decode_core": Document(
            (data / "hwp5-dangling-table-border-fill.hwp").read_bytes()
        ).to_pdf,
    }
    for fixture, suffix in [
        ("corrupt-input.hwpx", "input_decode"),
        ("edit-empty-section.hwpx", "admission"),
    ]:
        doc = Document((data / fixture).read_bytes())
        calls.update(
            {
                f"cell.{suffix}": partial(
                    (
                        Document(_cell_admission_input(table_bytes))
                        if suffix == "admission"
                        else doc
                    ).set_cell,
                    table=0,
                    at="0,0",
                    text="text",
                ),
                f"structural.{suffix}": partial(doc.insert_para, section=0, anchor=0, text="text"),
                f"structural_delete.{suffix}": partial(doc.delete_para, section=0, indexes=[0]),
                f"stamp.{suffix}": (
                    partial(
                        Document(stamp_input).stamp, _stamp_admission_request(stamp_input)["text"]
                    )
                    if suffix == "admission"
                    else partial(doc.stamp, [])
                ),
            }
        )
    # 이것을 실패시키는 것: stamp admission의 입력 손실 거부 삭제.
    calls["stamp.v2_admission"] = partial(
        Document(stamp_input).stamp,
        _stamp_admission_request(stamp_input),
    )
    calls["stamp_plan.input_decode"] = Document(
        (data / "corrupt-input.hwpx").read_bytes()
    ).stamp_plan
    for name in ["depth-table-42", "depth-table-33", "depth-group-32", "depth-xml-broken"]:
        calls[f"cell.{name}"] = partial(
            Document((data / f"{name}.hwpx").read_bytes()).set_cell, table=0, at="0,0", text="text"
        )
    # 이것을 실패시키는 것: read.section 소비 누락, 미검토 unreachable ID 또는 빈 이유.
    expected_ids = {case["id"] for case in manifest["cases"] if "python" in case["surfaces"]}
    consumed = set()
    for case in manifest["cases"]:
        if "python" not in case["surfaces"]:
            continue
        if case["surfaces"]["python"]["mode"] == "unreachable":
            assert case["id"] == "cell.draft_depth"
            assert case["surfaces"]["python"]["reason"]
            consumed.add(case["id"])
            continue
        operation = case["surfaces"]["python"]["operation"]
        source = OSError(errno.EACCES, "denied", "first", None, "second")
        source.winerror = 5  # ty: ignore[missing-attribute]  # Synthetic Windows field.
        with monkeypatch.context() as patch:
            if operation in ("io.read", "io.write"):

                def fail(*args, error=source, **kwargs):
                    raise error

                patch.setattr("builtins.open", fail)
            with pytest.raises(HwpForgeError) as caught:
                calls[operation]()
        error = caught.value
        assert error.code == case["expected_code"]
        consumed.add(case["id"])
        if operation.startswith("cell.depth-"):
            # 이것을 실패시키는 것: 깊이 fixture의 decode 오류에 bug 힌트 추가.
            assert "Report this as a bug." not in (error.hint or "")
        if operation.startswith("io."):
            assert isinstance(error, HwpForgeIOError)
            assert isinstance(error, OSError)
            if operation == "io.missing":
                assert isinstance(error, HwpForgeFileNotFoundError)
                assert isinstance(error, FileNotFoundError)
                source = error.__cause__
            assert error.__cause__ is source
            assert isinstance(source, OSError)
            for name in ("errno", "strerror", "filename", "filename2", "winerror"):
                assert getattr(error, name, None) == getattr(source, name, None)
            constructed = type(error)(
                case["expected_code"], "detail", "hint", {"stage": "io"}, {"x": 1}, source
            )
            for original in [error, constructed]:
                for restored in [
                    copy.copy(original),
                    copy.deepcopy(original),
                    pickle.loads(pickle.dumps(original)),
                ]:
                    assert type(restored) is type(original)
                    for name in (
                        "code",
                        "message",
                        "hint",
                        "cause",
                        "details",
                        "errno",
                        "strerror",
                        "filename",
                        "filename2",
                        "winerror",
                    ):
                        assert getattr(restored, name, None) == getattr(original, name, None)

    assert consumed == expected_ids, f"unconsumed Python case IDs: {expected_ids - consumed}"


def test_io_repr_preserves_subclass_and_os_fields():
    # 이것을 실패시키는 것: repr 클래스 이름 고정 또는 OS 필드 분기 제거.
    from hwpforge import HwpForgeFileNotFoundError, HwpForgeIOError

    source = OSError(13, "denied", "first", None, "second")
    source.winerror = 5  # ty: ignore[missing-attribute]
    for cls in (HwpForgeIOError, HwpForgeFileNotFoundError):
        error = cls("FILE_READ_FAILED", "failed", os_error=source)
        rendered = repr(error)
        assert rendered.startswith(f"{cls.__name__}(")
        for name in ("errno", "strerror", "filename", "filename2", "winerror"):
            assert f"{name}={getattr(source, name)!r}" in rendered


# 이것을 실패시키는 것: 공유 ImportMeta fixture의 미해석 관계·기본 쪽 경고 분류/위치 변경.
def test_import_report_matches_rust_serialization() -> None:
    import json
    from pathlib import Path

    # ops_import compares this fixture to actual convert_docx().meta() serialization.
    payload = json.loads(
        (Path(__file__).parent / "data" / "import-report.json").read_text(encoding="utf-8")
    )
    # 이것을 실패시키는 것: 실제 변환의 문단 수를 늘리면 공유 ImportReport JSON과 달라진다.
    from test_convert_docx import package

    _, actual = _hwpforge.convert_docx(
        package(
            "<w:p><w:r><w:t>가</w:t></w:r></w:p>",
            "<Relationship Id='opaque0' Type='urn:test:opaque' Target='opaque.xml'/>",
        )
    )
    assert actual == payload
    _keys_match_stub(actual, "ImportReport")
    assert payload["sections"] == 1
    assert payload["paragraphs"] == 1
    expected = [
        (
            "DOCX_OPTIONAL_PART_OMITTED",
            "opaque.xml",
            "relationship:opaque0",
            "uninterpreted_part",
            "omit",
        ),
        ("DOCX_PAGE_LAYOUT_APPROXIMATED", "body.xml", "body#0", "page_size", "use_defaults"),
        ("DOCX_PAGE_LAYOUT_APPROXIMATED", "body.xml", "body#0", "page_margins", "use_defaults"),
    ]
    # zip(strict=True) needs Python 3.10; the package supports 3.9, so check the length first.
    assert len(payload["warnings"]) == len(expected)
    for warning, (code, part, location, loss, action) in zip(payload["warnings"], expected):
        _keys_match_stub(warning, "WarningInfo")
        _keys_match_stub(warning["context"], "WarningContext")
        assert warning["code"] == code
        assert warning["context"] == {
            "format": "docx",
            "stage": "decode",
            "part": part,
            "location": location,
            "loss": loss,
            "action": action,
        }


def _cell_admission_input(data: bytes) -> bytes:
    # 이것을 실패시키는 것: 여러 run 칸의 기존 입력 손실 거부 제거.
    with zipfile.ZipFile(io.BytesIO(data)) as source:
        parts = {name: source.read(name) for name in source.namelist()}
    header = parts["Contents/header.xml"].decode()
    start = header.index("<hh:charPr ")
    end = header.index("</hh:charPr>", start) + len("</hh:charPr>")
    shape_id = header.count("<hh:charPr ")
    original_id = header[start:end].split(' id="', 1)[1].split('"', 1)[0]
    shape = (
        header[start:end]
        .replace(f'id="{original_id}"', f'id="{shape_id}"', 1)
        .replace("</hh:charPr>", "<hh:bold/></hh:charPr>")
    )
    parts["Contents/header.xml"] = header.replace(
        "</hh:charProperties>", shape + "</hh:charProperties>"
    ).encode()
    section = parts["Contents/section0.xml"].decode()
    start = section.index("<hp:t>", section.index("<hp:tc "))
    end = section.index("</hp:t>", start) + len("</hp:t>")
    section = (
        section[:start]
        + f'<hp:t>A</hp:t></hp:run><hp:run charPrIDRef="{shape_id}"><hp:t>B</hp:t>'
        + section[end:]
    )
    section = section.replace("</hp:t>", "</hp:t><hp:imaginary/>", 1)
    parts["Contents/section0.xml"] = section.encode()
    output = io.BytesIO()
    with zipfile.ZipFile(output, "w") as target:
        for name, payload in parts.items():
            target.writestr(name, payload)
    return output.getvalue()


# 이것을 실패시키는 것: 공통 경고 context의 위치/횟수 또는 import 보고서 필드 계약 제거.
def test_table_border_space_warning_uses_existing_report_shape() -> None:
    context = {
        "format": "hwpx",
        "stage": "encode",
        "location": "section[0].para[2].run[1]",
        "loss": "table_border_space",
        "action": "retain_margins",
        "count": 2,
    }
    warning = {
        "code": "TABLE_BORDER_SPACE_APPROXIMATED",
        "message": "Table margins retained",
        "context": context,
    }
    _keys_match_stub({"sections": 1, "paragraphs": 1, "warnings": [warning]}, "ImportReport")
    _keys_match_stub(warning, "WarningInfo")
    _keys_match_stub(context, "WarningContext")
    assert isinstance(context["count"], int)


# 이것을 실패시키는 것: Python에서 규칙 코드를 admission으로 덮음 또는 삭제 안내 누락.
@pytest.mark.parametrize(
    ("kind", "code"),
    [
        ("break", "HARD_BREAK_LOSS"),
        ("source", "INPUT_ENTRIES_NOT_CARRIED"),
        ("field", "PROTECTED_FIELD_RANGE"),
    ],
)
def test_preserving_delete_refusal_attributes(
    generated_bytes: bytes, fields_bytes: bytes, kind: str, code: str
) -> None:
    # The field row deletes the encoder's click-here paragraph as it is; the other rows
    # edit the second generated paragraph. Every row adds only Preview, so the ZIP carry
    # check fails and deletion takes the source-preserving path.
    base = fields_bytes if kind == "field" else generated_bytes
    index = 0 if kind == "field" else 1
    with zipfile.ZipFile(io.BytesIO(base)) as source:
        parts = {name: source.read(name) for name in source.namelist()}
    if kind != "field":
        section = parts["Contents/section0.xml"].decode()
        start = section.index("<hp:p ", section.index("</hp:p>") + len("</hp:p>"))
        end = section.index(">", start)
        opening = section[start:end]
        if kind == "break":
            replacement = opening.replace('pageBreak="0"', 'pageBreak="1"')
        else:
            replacement = opening + " mystery='1'"
        parts["Contents/section0.xml"] = (section[:start] + replacement + section[end:]).encode()
    parts["Preview/PrvText.txt"] = b"preview"
    output = io.BytesIO()
    with zipfile.ZipFile(output, "w") as target:
        for name, payload in parts.items():
            target.writestr(name, payload)
    document = Document.from_bytes(output.getvalue())
    with pytest.raises(HwpForgeError) as caught:
        document.delete_para(section=0, indexes=[index])
    error = caught.value
    assert type(error) is HwpForgeError
    assert error.code == code
    assert error.cause is None
    assert error.details is None
    if kind == "source":
        assert error.message.count("; source-preserving deletion: ") == 1
        assert error.hint == (
            "원문 보존 삭제가 거부됐습니다. 메시지 끝의 사유가 문서·구역 단위라면 "
            "대상 문단만 바꿔서는 해결되지 않습니다. 글자만 지우려면 "
            "`patch`로 문단 텍스트를 비우세요."
        )


# 이것을 실패시키는 것: 삽입 전용 안내를 삭제 안내로 변경.
def test_preserving_insert_keeps_source_and_reports_refusals(generated_bytes: bytes) -> None:
    def source_with_preview(inline_loss: bool) -> bytes:
        with zipfile.ZipFile(io.BytesIO(generated_bytes)) as source:
            parts = {name: source.read(name) for name in source.namelist()}
        section = parts["Contents/section0.xml"].decode()
        # Keep an ordinary paragraph as the anchor, independent of Markdown headings.
        start = section.index("<hp:p ", section.index("</hp:p>") + len("</hp:p>"))
        if inline_loss:
            at = section.index("<hp:t>", start)
            section = section[:at] + section[at:].replace("<hp:t>", "<hp:t charStyleIDRef='0'>", 1)
        parts["Contents/section0.xml"] = section.encode()
        parts["Preview/PrvText.txt"] = b"derived"
        output = io.BytesIO()
        with zipfile.ZipFile(output, "w") as target:
            for name, payload in parts.items():
                target.writestr(name, payload)
        return output.getvalue()

    original = source_with_preview(False)
    document = Document.from_bytes(original)
    edited = document.insert_para(section=0, anchor=1, text=["추가"])
    assert [w["code"] for w in edited.report["warnings"]] == ["PREVIEW_REMOVED"]
    with (
        zipfile.ZipFile(io.BytesIO(original)) as before,
        zipfile.ZipFile(io.BytesIO(edited.document.to_bytes())) as after,
    ):
        section = before.read("Contents/section0.xml")
        changed = after.read("Contents/section0.xml")
        anchor = section.index(b"<hp:p ", section.index(b"</hp:p>") + len(b"</hp:p>"))
        at = section.index(b"</hp:p>", anchor) + len(b"</hp:p>")
        added = len(changed) - len(section)
        assert added > 0
        assert changed[:at] + changed[at + added :] == section
        assert "추가".encode() in changed[at : at + added]
        assert b"linesegarray" not in changed[at : at + added]
        for name in before.namelist():
            if name not in ("Contents/section0.xml", "Preview/PrvText.txt"):
                assert after.read(name) == before.read(name)
        assert "Preview/PrvText.txt" not in after.namelist()
    bad = Document.from_bytes(source_with_preview(True))
    with pytest.raises(HwpForgeError) as caught:
        bad.insert_para(section=0, anchor=1, text=["추가"])
    error = caught.value
    assert error.code == "INPUT_ENTRIES_NOT_CARRIED"
    assert error.message.count("; source-preserving insertion: ") == 1
    assert error.hint == (
        "원문 보존 삽입이 거부됐습니다. 메시지 끝의 사유가 문서·구역 단위라면 "
        "기준 문단을 바꿔도 해결되지 않습니다. 기준 문단에 관한 사유라면 "
        "다른 문단을 기준으로 삼으세요."
    )
    with pytest.raises(HwpForgeError) as caught:
        document.insert_para(section=0, anchor=0, before=True, text=["추가"])
    assert caught.value.code == "INSERT_BEFORE_SECTION_PROPERTIES"


def _stamp_admission_input() -> bytes:
    original = hwpforge.convert_md("( )").document.to_bytes()
    with zipfile.ZipFile(io.BytesIO(original)) as source:
        parts = {name: source.read(name) for name in source.namelist()}
    parts["Contents/section0.xml"] = parts["Contents/section0.xml"].replace(
        b"<hp:t>( )</hp:t>", b"<hp:t><![CDATA[( )]]></hp:t><hp:imaginary/>"
    )
    output = io.BytesIO()
    with zipfile.ZipFile(output, "w") as target:
        for name, payload in parts.items():
            target.writestr(name, payload)
    return output.getvalue()


def _stamp_admission_request(data: bytes) -> StampRequestV2:
    plan = Document(data).stamp_plan()
    return {
        "schema_version": 2,
        "source_sha256": plan["source_sha256"],
        "text": [
            {
                "section": c["section"],
                "path": c["path"],
                "span": c["span"],
                "marker": c["marker"],
                "action": {"field": {"name": "target", "hint": None}},
            }
            for c in plan["text"]
        ],
        "cells": [],
    }
