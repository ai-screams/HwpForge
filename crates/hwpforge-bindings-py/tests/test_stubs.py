"""`_hwpforge.pyi` must describe the module that is actually loaded."""

from __future__ import annotations

import ast
import inspect

import _stub
import pytest
from _ffi_names import FFI_FUNCTIONS, REPORTS

from hwpforge import _hwpforge


def test_pyi_matches_ffi() -> None:
    """The stub, the shared name list and the loaded module declare the same functions."""
    # 이것을 실패시키는 것: 내부 저장 함수를 스텁에서 제거하거나 Protocol 변수로 선언.
    internal = {"_prepare_save"}
    exported = {
        name
        for name, value in vars(_hwpforge).items()
        if not name.startswith("_") and inspect.isroutine(value)
    }

    assert set(_stub.function_names()) == set(FFI_FUNCTIONS) | internal
    assert exported == set(FFI_FUNCTIONS)
    assert all(inspect.isroutine(getattr(_hwpforge, name)) for name in internal)
    # 이것을 실패시키는 것: 저장 준비 스텁의 ConversionMeta | None을 bool로 되돌림.
    prepare = next(
        node
        for node in _stub._module().body
        if isinstance(node, ast.FunctionDef) and node.name == "_prepare_save"
    )
    assert prepare.returns is not None
    assert ast.unparse(prepare.returns) == "tuple[bytes | None, ConversionMeta | None]"


# 이것을 실패시키는 것: 함수 목록에서 DOCX 변환을 빼면 확장 모듈과 목록이 달라진다.
def test_the_name_list_has_no_duplicates() -> None:
    assert len(set(FFI_FUNCTIONS)) == len(FFI_FUNCTIONS) == 24


@pytest.mark.parametrize("name", FFI_FUNCTIONS)
def test_every_report_type_is_declared(name: str) -> None:
    """Each function's report has a `TypedDict` in the stub, or is exempt on purpose."""
    stub_name = REPORTS[name]
    if stub_name is None:
        assert name == "schema", "only the JSON Schema report may go untyped"
        return

    required, optional = _stub.typed_dict_keys(stub_name)

    assert required or optional, f"{stub_name} declares no keys"


def test_the_public_surface_is_what_init_advertises() -> None:
    # 이것을 실패시키는 것: __all__에서 DOCX 변환을 빼면 공개 함수 목록이 달라진다.
    # 이것을 실패시키는 것: __all__에서 HwpForgeIOError 제거 (exports).
    import hwpforge

    assert set(hwpforge.__all__) == {
        "BytesResult",
        "Document",
        "DocumentResult",
        "HwpForgeError",
        "HwpForgeIOError",
        "HwpForgeFileNotFoundError",
        "TextResult",
        "__version__",
        "convert_docx",
        "convert_hwp5",
        "convert_md",
        "from_json",
        "schema",
        "templates",
    }
    for name in hwpforge.__all__:
        assert hasattr(hwpforge, name), f"__all__ names {name}, which does not exist"


def test_every_document_method_has_a_matching_ffi_function() -> None:
    """A `Document` method is named after the operation it calls."""
    import hwpforge

    methods = {
        name
        for name, value in vars(hwpforge.Document).items()
        if not name.startswith("_") and (callable(value) or isinstance(value, classmethod))
    }
    loaders = {"open", "from_bytes", "to_bytes", "save"}

    assert methods - loaders <= set(FFI_FUNCTIONS)


def test_the_error_and_its_cause_are_declared() -> None:
    """The exception the extension raises is typed, and so is its second classification."""
    import inspect as inspect_module

    from hwpforge import HwpForgeError

    required, optional = _stub.typed_dict_keys("PdfCause")
    assert required == {"stage", "code"}
    assert optional == {"kind", "location"}

    loss_required, loss_optional = _stub.typed_dict_keys("SemanticLossDetails")
    assert loss_required == {"warnings", "others"}
    assert loss_optional == set()

    parameters = inspect_module.signature(HwpForgeError.__init__).parameters
    assert list(parameters) == ["self", "code", "message", "hint", "cause", "details"]
    for optional_name in ("hint", "cause", "details"):
        assert parameters[optional_name].default is None, optional_name


def test_the_package_is_marked_as_typed() -> None:
    from pathlib import Path

    import hwpforge

    package = Path(next(iter(hwpforge.__path__)))

    assert (package / "py.typed").is_file()
    assert (package / "_hwpforge.pyi").is_file()


# 이것을 실패시키는 것: ImportReport의 키/필수성/주석 타입 변경.
def test_import_report_declares_the_import_wire_shape() -> None:
    assert _stub.typed_dict_keys("ImportReport") == (
        frozenset({"sections", "paragraphs", "warnings"}),
        frozenset(),
    )
    node = next(
        node
        for node in _stub._module().body
        if isinstance(node, ast.ClassDef) and node.name == "ImportReport"
    )
    fields = {
        field.target.id: ast.unparse(field.annotation)
        for field in node.body
        if isinstance(field, ast.AnnAssign) and isinstance(field.target, ast.Name)
    }
    assert fields == {"sections": "int", "paragraphs": "int", "warnings": "list[WarningInfo]"}


# 이것을 실패시키는 것: DOCX 스텁 반환형을 다른 report로 바꾸면 ImportReport 계약이 깨진다.
def test_docx_stub_uses_positional_bytes_and_import_report() -> None:
    node = next(
        node
        for node in _stub._module().body
        if isinstance(node, ast.FunctionDef) and node.name == "convert_docx"
    )
    assert len(node.args.posonlyargs) == 1
    argument = node.args.posonlyargs[0]
    assert argument.arg == "data"
    assert argument.annotation is not None
    assert ast.unparse(argument.annotation) == "bytes"
    assert not node.args.args
    assert not node.args.kwonlyargs
    assert node.returns is not None
    assert ast.unparse(node.returns) == "tuple[bytes, ImportReport]"
