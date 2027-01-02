"""DOCX bytes produce an immutable document and the shared import report."""

from __future__ import annotations

import inspect
import io
import json
import xml.etree.ElementTree as ET
from pathlib import Path
from zipfile import ZipFile

import pytest

import hwpforge
from hwpforge import HwpForgeError, _hwpforge


def package(body: str, relationships: str = "") -> bytes:
    """Build a small Word package with explicit source formatting defaults."""
    stream = io.BytesIO()
    with ZipFile(stream, "w") as archive:
        archive.writestr(
            "[Content_Types].xml",
            "<Types xmlns='http://schemas.openxmlformats.org/package/2006/content-types'>"
            "<Default Extension='rels' ContentType='application/vnd.openxmlformats-package."
            "relationships+xml'/><Default Extension='xml' ContentType='application/vnd."
            "openxmlformats-officedocument.wordprocessingml.document.main+xml'/>"
            "<Override PartName='/styles.xml' ContentType='application/vnd.openxmlformats-"
            "officedocument.wordprocessingml.styles+xml'/></Types>",
        )
        archive.writestr(
            "_rels/.rels",
            "<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'>"
            "<Relationship Id='main' Type='http://schemas.openxmlformats.org/officeDocument/"
            "2006/relationships/officeDocument' Target='body.xml'/></Relationships>",
        )
        archive.writestr(
            "body.xml",
            "<w:document xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'>"
            f"<w:body>{body}</w:body></w:document>",
        )
        archive.writestr(
            "_rels/body.xml.rels",
            "<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'>"
            "<Relationship Id='styles' Type='http://schemas.openxmlformats.org/officeDocument/"
            f"2006/relationships/styles' Target='styles.xml'/>{relationships}</Relationships>",
        )
        archive.writestr(
            "styles.xml",
            "<w:styles xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'>"
            "<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii='함초롬바탕' "
            "w:hAnsi='함초롬바탕' w:eastAsia='함초롬바탕'/><w:sz w:val='20'/>"
            "<w:color w:val='000000'/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr>"
            "<w:spacing w:before='0' w:after='0' w:line='240' w:lineRule='auto'/>"
            "<w:ind w:left='0' w:right='0' w:firstLine='0'/></w:pPr></w:pPrDefault>"
            "</w:docDefaults></w:styles>",
        )
    return stream.getvalue()


def linked_source() -> bytes:
    """Use the same link and repeated target loss as the Rust frontend tests."""
    relation = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    return package(
        f"<w:p><w:hyperlink xmlns:r='{relation}' r:id='a'><w:r><w:t>visible</w:t>"
        "</w:r></w:hyperlink><w:hyperlink w:anchor='local'><w:r><w:t>saved</w:t>"
        "</w:r></w:hyperlink></w:p><w:p><w:hyperlink w:anchor='local'><w:r>"
        "<w:t>again</w:t></w:r></w:hyperlink></w:p>",
        f"<Relationship Id='a' Type='{relation}/hyperlink' "
        "Target='https://example.org/a#part' TargetMode='External'/>",
    )


# 이것을 실패시키는 것: 공개 목록·확장 모듈에서 DOCX 변환을 빼거나 반환 report 타입을 바꾼다.
def test_public_and_private_signatures_reuse_import_report() -> None:
    assert "convert_docx" in hwpforge.__all__
    assert not hasattr(hwpforge, "ImportReport")
    assert list(inspect.signature(hwpforge.convert_docx).parameters) == ["data"]
    signature = inspect.signature(hwpforge.convert_docx)
    assert signature.return_annotation == "DocumentResult[ImportReport]"
    assert str(inspect.signature(_hwpforge.convert_docx)) == "(data, /)"
    with pytest.raises(TypeError):
        # ty: ignore[positional-only-parameter-as-kwarg] - the keyword is the point of the test
        _hwpforge.convert_docx(data=package("<w:p/>"))


# 이것을 실패시키는 것: 다른 변환 함수를 호출하거나 반환 bytes를 자르면 저장 문서가 달라진다.
def test_bytes_create_a_document_that_can_be_saved(tmp_path: Path) -> None:
    source = linked_source()
    raw, report = _hwpforge.convert_docx(source)
    result = hwpforge.convert_docx(data=source)
    assert isinstance(raw, bytes)
    assert isinstance(result, hwpforge.DocumentResult)
    assert isinstance(result.document, hwpforge.Document)
    assert result.document.to_bytes() == raw
    assert result.report == report
    assert result.report["sections"] == 1
    assert result.report["paragraphs"] == 2
    output = tmp_path / "imported.hwpx"
    result.document.save(output)
    assert output.read_bytes() == raw
    assert hwpforge.Document.open(output).inspect()["paragraphs"] == 2


# 이것을 실패시키는 것: bytes 대신 문자열을 받으면 타입 거부 계약이 깨진다.
@pytest.mark.parametrize("value", ["file.docx", None, 42, [], Path("file.docx")])
def test_non_bytes_are_rejected(value: object) -> None:
    for convert in (hwpforge.convert_docx, _hwpforge.convert_docx):
        with pytest.raises(TypeError):
            convert(value)  # ty: ignore[invalid-argument-type] - the wrong type is the point


# 이것을 실패시키는 것: DOCX 거부 코드를 일반 디코드 코드로 바꾸거나 복구 hint를 지운다.
@pytest.mark.parametrize(
    ("source", "hint"),
    [
        (b"PK broken ZIP", "Check that the input is a valid DOCX document"),
        (
            package("<w:p><w:ins/></w:p>"),
            "Accept all changes in Word or LibreOffice and retry",
        ),
        (
            package("<w:smartTag>" * 130 + "<w:p/>" + "</w:smartTag>" * 130),
            "Reduce the document resource named in the error and retry",
        ),
    ],
)
def test_refusals_preserve_code_and_recovery_hint(source: bytes, hint: str) -> None:
    for convert in (hwpforge.convert_docx, _hwpforge.convert_docx):
        with pytest.raises(HwpForgeError) as caught:
            convert(source)
        assert caught.value.code == "DOCX_DECODE_FAILED"
        assert caught.value.hint == hint
        assert caught.value.message
        assert caught.value.cause is None
        assert caught.value.details is None


# 이것을 실패시키는 것: 빈 warnings 키를 지우면 필수 빈 목록 계약이 깨진다.
def test_clean_import_keeps_a_required_empty_warning_list() -> None:
    source = package(
        "<w:p><w:r><w:t>본문</w:t></w:r></w:p><w:sectPr>"
        "<w:pgSz w:w='11906' w:h='16838'/><w:pgMar w:top='0' w:right='0' "
        "w:bottom='0' w:left='0' w:header='0' w:footer='0' w:gutter='0'/></w:sectPr>"
    )
    assert hwpforge.convert_docx(source).report == {"sections": 1, "paragraphs": 1, "warnings": []}


# 이것을 실패시키는 것: context를 버리거나 count를 1로 되돌리면 최초 위치·발생 횟수가 사라진다.
# 경고 순서를 뒤집거나 원문 메시지를 바꾸면 원본 payload와 달라진다.
def test_losses_keep_first_source_count_order_and_raw_payload() -> None:
    result = hwpforge.convert_docx(linked_source())
    warnings = result.report["warnings"]
    losses = [warning for warning in warnings if warning["code"] == "DOCX_LINK_TARGET_OMITTED"]
    assert len(losses) == 1
    assert losses[0]["context"] == {
        "format": "docx",
        "stage": "decode",
        "part": "body.xml",
        "location": "hyperlink#7",
        "loss": "hyperlink_target",
        "action": "keep_text",
        "count": 2,
    }
    assert all("hint" not in warning for warning in warnings)
    assert all("count" not in warning["context"] for warning in warnings if warning not in losses)
    assert [warning["code"] for warning in warnings] == [
        "DOCX_LINK_TARGET_OMITTED",
        "DOCX_PAGE_LAYOUT_APPROXIMATED",
        "DOCX_PAGE_LAYOUT_APPROXIMATED",
    ]
    assert losses[0]["message"] == (
        "Hyperlink target discarded; run text retained "
        "(total 2 occurrences; first example only; subsequent locations omitted)"
    )
    shared = json.loads((Path(__file__).parent / "data/import-report.json").read_text())
    assert result.report == {
        "sections": 1,
        "paragraphs": 2,
        "warnings": [losses[0], *shared["warnings"][1:]],
    }
    with ZipFile(io.BytesIO(result.document.to_bytes())) as archive:
        section = ET.fromstring(archive.read("Contents/section0.xml"))
    ns = {"hp": "http://www.hancom.co.kr/hwpml/2011/paragraph"}
    begin = section.findall(".//hp:fieldBegin", ns)
    end = section.findall(".//hp:fieldEnd", ns)
    assert len(begin) == len(end) == 1
    assert begin[0].get("type") == "HYPERLINK"
    assert end[0].get("beginIDRef") == begin[0].get("id")
    paths = section.findall(".//hp:stringParam[@name='Path']", ns)
    assert [node.text for node in paths] == ["https://example.org/a#part"]
    text = "".join(node.text or "" for node in section.findall(".//hp:t", ns))
    assert text == "visiblesavedagain"
