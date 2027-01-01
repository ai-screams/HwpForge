"""An edit that re-encodes the document refuses to lose meaning.

When `stamp`, `restyle` or a regenerating `set_cell` rebuilds the package, an encode
warning that means something visible disappeared is an error rather than a note
in the report: they return no bytes at all and raise `ENCODE_SEMANTIC_LOSS`.
Generating a document is not fail-closed, because a generated document has no
original meaning to lose, so the same warning comes back beside the bytes.

A synthetic picture references an absent package asset. Generation returns
bytes and IMAGE_REFERENCE_UNRESOLVED; restyle and stamp refuse the final encode.
"""

from __future__ import annotations

import io
import json
import zipfile
from typing import TYPE_CHECKING

import pytest

import hwpforge
from hwpforge import Document, HwpForgeError

if TYPE_CHECKING:
    from hwpforge._hwpforge import StampRequestV2


@pytest.fixture(scope="module")
def unresolved_image_document() -> Document:
    """An absent image asset survives admission and reaches final encoding."""
    built = hwpforge.convert_md("본문입니다.\n")
    payload = json.loads(built.document.to_json().text)

    paragraph = payload["document"]["sections"][0]["paragraphs"][0]
    char_shape = paragraph["runs"][0]["char_shape_id"]
    paragraph["runs"].append(
        {
            "content": {
                "Image": {
                    "path": "BinData/missing.png",
                    "width": 1000,
                    "height": 1000,
                    "format": "Png",
                    "caption": None,
                }
            },
            "char_shape_id": char_shape,
        }
    )

    generated = hwpforge.from_json(json.dumps(payload, ensure_ascii=False))
    codes = [warning["code"] for warning in generated.report["warnings"]]
    assert "IMAGE_REFERENCE_UNRESOLVED" in codes, (
        f"the input must report a missing image, got {codes}"
    )
    return generated.document


# 이것을 실패시키는 것: ImageReferenceUnresolved 경고 전달 제거.
def test_generation_is_not_fail_closed(unresolved_image_document: Document) -> None:
    """Building the document succeeded even though the warning was raised."""
    assert unresolved_image_document.to_bytes()


# 이것을 실패시키는 것: ImageReferenceUnresolved 의미 손상 분류를 false로 변경.
def test_regenerating_edit_fails_closed(unresolved_image_document: Document) -> None:
    with pytest.raises(HwpForgeError) as caught:
        unresolved_image_document.restyle(preset="modern")

    assert caught.value.code == "ENCODE_SEMANTIC_LOSS"
    assert caught.value.message


# 이것을 실패시키는 것: ops restyle 읽기를 HwpxDecoder::decode로 되돌리기.
def test_restyle_refuses_signature_markers() -> None:
    package = io.BytesIO(hwpforge.convert_md("본문").document.to_bytes())
    with zipfile.ZipFile(package, "a") as archive:
        archive.writestr("META-INF/signatures.xml", b"")

    with pytest.raises(HwpForgeError) as caught:
        Document.from_bytes(package.getvalue()).restyle(preset="modern")

    assert caught.value.code == "DECODE_FAILED"
    assert "package integrity" in caught.value.message


# 이것을 실패시키는 것: Python 오류의 details 전달 제거.
def test_the_refusal_carries_the_warnings_that_caused_it(
    unresolved_image_document: Document,
) -> None:
    """The refusal is not a bare code: it hands back what it refused over.

    `warnings` holds the semantic losses that made the encode fail closed, and
    `others` keeps the non-semantic warnings from the same encode rather than
    discarding them, so a caller can tell the two apart without re-running
    anything.
    """
    with pytest.raises(HwpForgeError) as caught:
        unresolved_image_document.restyle(preset="modern")
    details = caught.value.details

    assert details is not None, "a semantic-loss refusal must say what was lost"
    assert set(details) == {"warnings", "others"}
    assert details["warnings"], "the losses that caused the refusal must be listed"
    assert "IMAGE_REFERENCE_UNRESOLVED" in [warning["code"] for warning in details["warnings"]]
    assert isinstance(details["others"], list)
    for warning in details["warnings"] + details["others"]:
        assert set(warning) <= {"code", "message", "hint"}


def test_a_failure_that_lost_nothing_carries_no_details() -> None:
    """`details` is `None`, not an empty pair of lists, for every other failure."""
    with pytest.raises(HwpForgeError) as caught:
        Document.from_bytes(b"not a package").outline()

    assert caught.value.details is None


# 이것을 실패시키는 것: ImageReferenceUnresolved 의미 손상 분류를 false로 변경.
def test_stamping_fails_closed_on_the_same_document(unresolved_image_document: Document) -> None:
    original = unresolved_image_document.to_bytes()
    with zipfile.ZipFile(io.BytesIO(original)) as source:
        parts = {name: source.read(name) for name in source.namelist()}
    section = parts["Contents/section0.xml"].decode()
    start = section.index("<hp:t>")
    end = section.index("</hp:t>", start) + len("</hp:t>")
    parts["Contents/section0.xml"] = (
        section[:start] + "<hp:t><![CDATA[( )]]></hp:t>" + section[end:]
    ).encode()
    output = io.BytesIO()
    with zipfile.ZipFile(output, "w") as target:
        for name, data in parts.items():
            target.writestr(name, data)
    document = Document(output.getvalue())
    plan = document.stamp_plan()
    request: StampRequestV2 = {
        "schema_version": plan["schema_version"],
        "source_sha256": plan["source_sha256"],
        "text": [
            {
                "section": candidate["section"],
                "path": candidate["path"],
                "span": candidate["span"],
                "marker": candidate["marker"],
                "action": {"field": {"name": "target", "hint": None}},
            }
            for candidate in plan["text"]
        ],
        "cells": [
            {"table": candidate["table"], "at": candidate["at"], "action": "ignore"}
            for candidate in plan["cells"]
        ],
    }

    with pytest.raises(HwpForgeError) as caught:
        document.stamp(request)

    assert caught.value.code == "ENCODE_SEMANTIC_LOSS"

    assert caught.value.details is not None
    assert "IMAGE_REFERENCE_UNRESOLVED" in [w["code"] for w in caught.value.details["warnings"]]

    assert unresolved_image_document.to_bytes() == original
    assert document.to_bytes() == output.getvalue()
    for candidate in request["text"]:
        candidate["action"] = "ignore"
    ignored = document.stamp(request)
    assert ignored.document.to_bytes() == document.to_bytes()
