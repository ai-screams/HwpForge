"""The immutable document value object and the operations that run on one."""

from __future__ import annotations

import json
import os
import warnings
from collections.abc import Mapping, Sequence
from typing import TYPE_CHECKING, Any

from . import _hwpforge
from .errors import HwpForgeError, HwpForgeFileNotFoundError, HwpForgeIOError
from .results import BytesResult, DocumentResult, TextResult

if TYPE_CHECKING:
    from typing import Literal

    from ._hwpforge import (
        CellSpec,
        DiffReport,
        ExportSectionReport,
        FieldsReport,
        FillReport,
        InspectReport,
        OutlineReport,
        PatchReport,
        ReadReport,
        RestyleReport,
        SetCellReport,
        StampPlanReport,
        StampReport,
        StampRequest,
        StructuralReport,
        ToJsonReport,
        ToMdReport,
        ToPdfReport,
        ValidateReport,
    )

__all__ = ["Document"]


class Document:
    """An HWPX or HWP5 document held in memory.

    A document is an immutable value: two documents are equal when their bytes
    are equal, and every editing method returns a new document rather than
    changing this one.

    HWP5 (.hwp) input is converted by supported operations; edits produce HWPX.
    Conversion warnings are in the report under ``conversion``. Semantic loss
    requires ``accept_conversion_loss=True`` for edits and saving raw HWP5.
    ``patch``, ``restyle`` and ``from_json(base=...)`` still require HWPX.

    Example:
        >>> doc = Document.open("proposal.hwpx")  # doctest: +SKIP
        >>> doc = doc.fill({"applicant": "홍길동"}).document  # doctest: +SKIP
        >>> doc.save("filled.hwpx")  # doctest: +SKIP
    """

    __slots__ = ("_data", "_hwp5_source", "_source_identity")

    def __init__(self, data: bytes) -> None:
        """Wrap HWPX or HWP5 bytes without decoding.

        Prefer [`Document.open`][hwpforge.Document.open] or
        [`Document.from_bytes`][hwpforge.Document.from_bytes], which say where
        the bytes came from.

        Args:
            data: HWPX package or HWP5 (.hwp) bytes.

        Raises:
            TypeError: If `data` is not `bytes`.
        """
        if not isinstance(data, bytes):
            raise TypeError(f"Document takes bytes, not {type(data).__name__}")
        object.__setattr__(self, "_data", data)
        object.__setattr__(self, "_source_identity", None)
        object.__setattr__(self, "_hwp5_source", False)

    # ── constructors ────────────────────────────────────────────

    @classmethod
    def open(cls, path: str | os.PathLike[str]) -> Document:
        """Read an HWPX or HWP5 (.hwp) document from a file.

        Bounded by the same input size limit the CLI and the MCP server
        enforce on their own file reads (`_hwpforge.MAX_FILE_SIZE`, 100 MB).
        The cap is on the read itself, not on the file's reported size, so a
        FIFO or process substitution (whose `stat()` size is `0`) cannot slip
        an oversized input through either. To go past it deliberately, read
        the bytes yourself and pass them to
        [`from_bytes`][hwpforge.Document.from_bytes], which has no cap.

        Decoding happens later, in the operation that needs it, on the thread
        that calls that operation. A package whose `header.xml` or
        `section*.xml` nests deeper than 224 XML levels (provisional: it may
        change in a minor release; tables and text boxes nested 32 deep still
        decode) or has more than 128
        namespace bindings in scope is rejected with ``DECODE_FAILED``.
        Deeply nested input needs stack. Measured with an optimized build of
        this package on macOS arm64, a `threading.Thread` of 1 MiB decoded
        every test input and one of 512 KiB crashed the interpreter; the
        same 1 MiB figure is checked for the Rust decoder on Linux x86_64 in
        CI, and other platforms are not measured. The need varies between
        builds, so give a decoding thread 2 MiB: on macOS and on Linux with
        glibc the main thread and the `threading.Thread` default already
        have more; elsewhere, or after lowering it, call
        `threading.stack_size(2 * 1024 * 1024)` before starting the thread.

        Args:
            path: The file to read.

        Returns:
            The document the file holds. Nothing is decoded until an operation
            asks for it.

        Raises:
            HwpForgeIOError: If the file cannot be read (also an ``OSError``).
            HwpForgeError: If the file exceeds the shared size limit
                (``INPUT_TOO_LARGE``).
        """
        max_size = _hwpforge.MAX_FILE_SIZE
        try:
            with open(path, "rb") as handle:
                data = handle.read(max_size + 1)
                # 이것을 실패시키는 것: 읽은 핸들 대신 원본 경로의 정체성 조회.
                source = os.fstat(handle.fileno())
        except FileNotFoundError as exc:
            raise HwpForgeFileNotFoundError(
                _hwpforge.FILE_NOT_FOUND, str(exc), os_error=exc
            ) from exc
        except OSError as exc:
            raise HwpForgeIOError(_hwpforge.FILE_READ_FAILED, str(exc), os_error=exc) from exc
        if len(data) > max_size:
            raise HwpForgeError(
                _hwpforge.INPUT_TOO_LARGE,
                f"File '{os.fspath(path)}' exceeds {max_size // (1024 * 1024)} MB limit",
                "Use a smaller file or split the document into sections.",
            )
        document = cls(data)
        object.__setattr__(document, "_source_identity", (source.st_dev, source.st_ino))
        return document

    @classmethod
    def from_bytes(cls, data: bytes) -> Document:
        """Take HWPX or HWP5 bytes already in memory, without a source path.

        Unlike [`open`][hwpforge.Document.open], this has no size limit: the
        caller already holds the bytes, so there is no read left to bound.

        Args:
            data: HWPX package or HWP5 (.hwp) bytes.

        Returns:
            The document those bytes hold.
        """
        return cls(data)

    # ── the bytes back out ──────────────────────────────────────

    def to_bytes(self) -> bytes:
        """Return the original bytes, or HWPX bytes after an edit.

        Returns:
            The original HWP5/HWPX input, or the HWPX edit result, without conversion.
        """
        return self._data

    def save(self, path: str | os.PathLike[str], *, accept_conversion_loss: bool = False) -> None:
        """Write the document to a file, always as an HWPX package.

        HWP5 input is converted before writing. Use a `.hwpx` name: `.hwp`
        (case insensitive) raises ``INVALID_EXTENSION``. The identity of the file
        read by ``open`` is retained through edits. Aliases of that HWP5 file
        raise ``INVALID_OUTPUT_PATH`` even after its original path is deleted
        or replaced; the file currently at that path is not the protected source.
        Files are identified by device and inode, so a new file that received
        the deleted source's inode is refused too.
        Bytes-only constructors and conversion results have no file identity
        to protect. Output identity lookup failures raise ``FILE_WRITE_FAILED``;
        absent outputs are allowed. Output paths must stay stable during saving.
        Refusal order is extension, conversion/loss, identity; the CLI checks identity before loss.
        After a successful write, a save that converts raw HWP5 reports its
        conversion warnings, including accepted loss and non-loss warnings.

        Args:
            path: The file to write. An existing file is replaced.
            accept_conversion_loss: Allow semantic loss when saving raw HWP5.

        Raises:
            HwpForgeIOError: If the file cannot be written (also an ``OSError``).

        Warns:
            UserWarning: One per conversion warning, with its code and any known
                location. Python's warning filters apply: the default filter shows
                repeats once, and an ``error`` filter raises after the file is
                written. For the full list, use the ``conversion`` report of a
                read or edit, or ``warnings.catch_warnings(record=True)`` with
                ``warnings.simplefilter("always")`` inside it.
        """
        # 이것을 실패시키는 것: 확장자 검사 제거 또는 대소문자 정규화 제거.
        if os.path.splitext(os.fsdecode(path))[1].lower() == ".hwp":
            raise HwpForgeError(
                "INVALID_EXTENSION", "Save the HWPX result as .hwpx; .hwp output is unsupported."
            )
        data, conversion = _hwpforge._prepare_save(
            self._data, accept_conversion_loss=accept_conversion_loss
        )
        try:
            # 이것을 실패시키는 것: 변환 출처/상속/정체성 조건 제거 또는 HWPX도 보호.
            if (conversion is not None or self._hwp5_source) and self._source_identity is not None:
                try:
                    target = os.stat(path)
                except FileNotFoundError:
                    target = None
                # 이것을 실패시키는 것: 원본 경로 재조회 또는 장치·inode 중 하나만 비교.
                # 크기·수정 시각은 비교하지 않는다. 바뀐 원본까지 덮어쓰게 된다.
                if target is not None and self._source_identity == (target.st_dev, target.st_ino):
                    raise HwpForgeError(
                        "INVALID_OUTPUT_PATH", "Output would overwrite the HWP5 input."
                    )
            with open(path, "wb") as handle:
                handle.write(self._data if data is None else data)
        except OSError as exc:
            raise HwpForgeIOError(_hwpforge.FILE_WRITE_FAILED, str(exc), os_error=exc) from exc
        # 이것을 실패시키는 것: 경고 누락, 위치/코드 제거, 호출자 위치 변경 또는 쓰기 전 경고.
        if conversion is not None:
            for warning in conversion["warnings"]:
                location = warning.get("location")
                # 이것을 실패시키는 것: 위치를 모르는 경고에 지어낸 위치 표시.
                where = f"{location}: " if location else ""
                warnings.warn(
                    f"[{warning['code']}] {where}{warning['message']}",
                    UserWarning,
                    stacklevel=2,
                )

    def _edited(self, data: bytes, report: Mapping[str, Any]) -> Document:
        """Carry the opened file identity through immutable edits for save protection."""
        document = Document(data)
        object.__setattr__(document, "_source_identity", self._source_identity)
        object.__setattr__(document, "_hwp5_source", self._hwp5_source or "conversion" in report)
        return document

    # ── value semantics ─────────────────────────────────────────

    def __bytes__(self) -> bytes:
        """Return the document's bytes."""
        return self._data

    def __len__(self) -> int:
        """Return the size of the document in bytes."""
        return len(self._data)

    def __eq__(self, other: object) -> bool:
        """Compare two documents by their bytes."""
        if not isinstance(other, Document):
            return NotImplemented
        return self._data == other._data

    def __hash__(self) -> int:
        """Hash the document by its bytes."""
        return hash(self._data)

    def __repr__(self) -> str:
        """Render as ``Document(<n> bytes)``."""
        return f"Document({len(self._data)} bytes)"

    def __setattr__(self, name: str, value: object) -> None:
        """Refuse every attribute assignment: a document is immutable."""
        raise AttributeError(f"Document is immutable; cannot set {name!r}")

    def __delattr__(self, name: str) -> None:
        """Refuse every attribute deletion: a document is immutable."""
        raise AttributeError(f"Document is immutable; cannot delete {name!r}")

    # ── queries ─────────────────────────────────────────────────

    def inspect(self, *, styles: bool = False) -> InspectReport:
        """Count what the document contains.

        Args:
            styles: Also summarise the fonts and the character and paragraph
                shapes the document defines.

        Returns:
            The counts, the metadata, a summary per section and any warnings
            reading the document produced.
        """
        return _hwpforge.inspect(self._data, styles=styles)

    def outline(self) -> OutlineReport:
        """List the document's headings, tables, fields and bookmarks.

        Returns:
            The outline and any warnings reading the document produced.
        """
        return _hwpforge.outline(self._data)

    def fields(self) -> FieldsReport:
        """List the fillable fields the document defines.

        Returns:
            One entry per field, with its current text.
        """
        return _hwpforge.fields(self._data)

    def validate(self) -> ValidateReport:
        """Check that the document decodes into a valid model.

        A document that fails validation reports ``ok: False`` rather than
        raising; only a document that cannot be decoded at all is an error.
        HWP5 input is converted and diagnostics are reported under ``conversion``.
        A document whose nesting exceeds the depth limit (32) cannot be
        decoded, so it raises ``HwpForgeError`` (code ``DECODE_FAILED``)
        instead of returning ``ok: False``.

        Returns:
            Whether the document is valid, its section and paragraph counts,
            the validation errors and any warnings.
        """
        return _hwpforge.validate(self._data)

    def read(
        self,
        *,
        section: int | None = None,
        paras: str | None = None,
        table: int | None = None,
        field: str | None = None,
    ) -> ReadReport:
        """Read one part of the document.

        Exactly one target must be given: a paragraph range (`section` with
        `paras`), a table (`table`) or a field (`field`).

        Args:
            section: The section the paragraph range belongs to.
            paras: The paragraph range, for example ``"0..3"``.
            table: The ordinal of the table to read.
            field: The name of the field to read. Every field with that name
                comes back.

        Returns:
            The paragraphs, the table or the fields that were asked for. The
            three keys are always present and the ones not asked for are
            ``None``.

        Raises:
            HwpForgeError: If no target or more than one target was given, or
                if the target does not exist.
        """
        return _hwpforge.read(self._data, section=section, paras=paras, table=table, field=field)

    def diff(self, revised: Document) -> DiffReport:
        """Compare this document against a revised one.

        Args:
            revised: The document to compare against.

        Returns:
            Whether the two are identical, what changed semantically and which
            package entries differ.
        """
        return _hwpforge.diff(self._data, revised=revised._data)

    def stamp_plan(self) -> StampPlanReport:
        """Find the places a template could be stamped.

        Candidate discovery does not guarantee stamping will succeed. Markers
        inside grouped objects, memos, field annotations and master pages are
        excluded.

        Returns:
            The text and cell candidates, the tables that had to be skipped and
            the hash of the document the plan was built from.
        """
        return _hwpforge.stamp_plan(self._data)

    # ── exports ─────────────────────────────────────────────────

    def to_json(self, *, styles: bool = True) -> TextResult[ToJsonReport]:
        """Export the whole document as JSON.

        The export carries grid addresses for table cells, and
        [`from_json`][hwpforge.from_json] reads it back.

        Args:
            styles: Include the style store. Without it the JSON describes
                structure only.

        Returns:
            The JSON text, and a report holding the same document as a `dict`.
        """
        report: ToJsonReport = _hwpforge.to_json(self._data, styles=styles)
        return TextResult(_dumps(report["document"]), report)

    def export_section(
        self, *, section: int, styles: bool = True
    ) -> TextResult[ExportSectionReport]:
        """Export one section as JSON for editing.

        Args:
            section: The index of the section to export.
            styles: Include the style store.

        Returns:
            The JSON text of that section, and a report holding the same
            section as a `dict`.

        Raises:
            HwpForgeError: If the section does not exist.
        """
        report: ExportSectionReport = _hwpforge.export_section(
            self._data, section=section, styles=styles
        )
        return TextResult(_dumps(report["section"]), report)

    def to_md(
        self, *, mode: Literal["styled", "lossy", "lossless"] = "styled"
    ) -> TextResult[ToMdReport]:
        """Export the document as Markdown.

        Args:
            mode: How much to carry across. ``"styled"`` keeps the style
                frontmatter, ``"lossy"`` drops what Markdown cannot express and
                warns about it, ``"lossless"`` keeps what its preservation
                scope lists, raises for an object the scope lists as refused,
                and may leave out anything else, such as paragraph styles or
                headers, without an error (the scope is the "Lossless 보존
                범위" section of the Markdown bridge guide). The lossless text
                is a machine-oriented view for checking that scope:
                ``convert_md`` refuses it, and round-trip edits go through
                ``to_json``/``from_json``.

        Returns:
            The Markdown text, and a report holding the mode, the images the
            document referenced and any warnings.
        """
        text, report = _hwpforge.to_md(self._data, mode=mode)
        return TextResult(text, report)

    def to_pdf(
        self,
        *,
        font_dirs: Sequence[str | os.PathLike[str]] = (),
        discovery: Literal["explicit", "hancom", "platform"] = "explicit",
        degraded: bool = False,
        partial_cache_reject: bool = False,
    ) -> BytesResult[ToPdfReport]:
        """Render the document to PDF.

        Rendering replays a layout stored in the document, so the document has
        to carry one. An HWPX Hancom saved does, and so does one converted from
        HWP5 by [`convert_hwp5`][hwpforge.convert_hwp5], which carries the
        layout across by default. A document generated from Markdown
        or JSON carries no layout and is refused with ``PDF_RENDER_FAILED``.

        Args:
            font_dirs: Directories to load fonts from. A bare string is
                refused rather than read as one directory per character.
            discovery: Where else to look for fonts. ``"explicit"`` looks only
                in `font_dirs`, which is the only deterministic choice.
            degraded: Substitute a fallback face instead of failing when a font
                the document names cannot be resolved.
            partial_cache_reject: Refuse to render when the document's layout
                cache is only partly present, rather than laying it out again.

        Returns:
            The PDF bytes, and a report holding the page count and any warnings
            from converting, decoding and rendering.

        Raises:
            HwpForgeError: If a font cannot be resolved, or if rendering fails.
        """
        data, report = _hwpforge.to_pdf(
            self._data,
            font_dirs=font_dirs,
            discovery=discovery,
            degraded=degraded,
            partial_cache_reject=partial_cache_reject,
        )
        return BytesResult(data, report)

    # ── edits ───────────────────────────────────────────────────

    def fill(
        self, values: Mapping[str, str], *, accept_conversion_loss: bool = False
    ) -> DocumentResult[FillReport]:
        """Return a new document with the named fields filled; the receiver is unchanged.

        HWP5 (.hwp) input is converted first; results are HWPX.
        Semantic conversion loss raises ``HWP5_CONVERSION_LOSS`` unless accepted.

        Source-preserving patch and fill, and set-cell when it takes the source-preserving path,
        keep a header that differs only by older Hancom direct paragraph-measure or tab
        definitions byte-for-byte instead of rewriting the whole document; decoding may still
        report PARAGRAPH_MEASURE_NORMALIZED and CONTENT_LOST without the output losing that
        content. When definition renumbering or another header difference forces a
        whole-document rewrite that would lose unread content, patch and fill refuse with
        ENCODE_SEMANTIC_LOSS and produce no output. A patch that leaves the text unchanged is
        refused in this case too.

        Args:
            values: The text to put in each field, by field name.
            accept_conversion_loss: Explicitly accept semantic conversion loss.

        Returns:
            The filled document, and a report listing what each field held
            before.

        Raises:
            HwpForgeError: If re-encoding would lose meaning (ENCODE_SEMANTIC_LOSS).
            HwpForgeError: If a named field does not exist or cannot be filled.
        """
        data, report = _hwpforge.fill(
            self._data, values=dict(values), accept_conversion_loss=accept_conversion_loss
        )
        return DocumentResult(self._edited(data, report), report)

    def set_cell(
        self,
        *,
        table: int | None = None,
        at: str | None = None,
        right_of: str | None = None,
        below: str | None = None,
        text: str | None = None,
        specs: Sequence[CellSpec] | None = None,
        accept_conversion_loss: bool = False,
    ) -> DocumentResult[SetCellReport]:
        """Return a new document with table cells rewritten; the receiver is unchanged.

        Either name a single cell with `table` and one of `at`, `right_of` or
        `below`, or pass `specs` for several. The two forms are mutually
        exclusive.

        If every requested cell is in a direct body table with one paragraph
        and one Text run (including an empty run), and its source location and
        header can be preserved, only its text slot is changed. Paragraph/table
        properties and source outside the slot are preserved. Changed values
        remove existing Preview and its connections with ``PREVIEW_REMOVED``;
        unchanged values return the original bytes.

        If any cell is outside this subset or its text cannot be spliced, the
        whole batch uses re-encoding with the existing round-trip and package
        preservation admission checks. These can refuse Hancom-saved documents
        carrying `Preview/*` or `META-INF/container.rdf`. Use
        [`patch`][hwpforge.Document.patch] for other cell text edits.
        Address errors and verification failures return errors.

        HWP5 (.hwp) input is converted first; results are HWPX.
        Semantic conversion loss raises ``HWP5_CONVERSION_LOSS`` unless accepted.

        Source-preserving patch and fill, and set-cell when it takes the source-preserving path,
        keep a header that differs only by older Hancom direct paragraph-measure or tab
        definitions byte-for-byte instead of rewriting the whole document; decoding may still
        report PARAGRAPH_MEASURE_NORMALIZED and CONTENT_LOST without the output losing that
        content.

        Args:
            table: The ordinal of the table to edit.
            at: The cell to write, as zero-based ``"row,col"``, for example
                ``"1,2"``.
            right_of: Write the cell to the right of the one holding this label.
            below: Write the cell below the one holding this label.
            text: The text to write into the named cell.
            specs: Several cells to write at once.
            accept_conversion_loss: Explicitly accept semantic conversion loss.

        Returns:
            The edited document, and a report saying which cell each write
            resolved to.

        Raises:
            HwpForgeError: If the target is missing, ambiguous, or names a cell
                that does not exist, if verification fails, or if the whole
                batch requires re-encoding and fails admission
                (``INPUT_ENTRIES_NOT_CARRIED``, ``INPUT_NOT_ROUNDTRIP_SAFE``).
        """
        data, report = _hwpforge.set_cell(
            self._data,
            table=table,
            at=at,
            right_of=right_of,
            below=below,
            text=text,
            specs=specs,
            accept_conversion_loss=accept_conversion_loss,
        )
        return DocumentResult(self._edited(data, report), report)

    def patch(self, *, section: int, patch: str) -> DocumentResult[PatchReport]:
        """Return a new document with one section replaced; the receiver is unchanged.

        Source-preserving patch and fill, and set-cell when it takes the source-preserving path,
        keep a header that differs only by older Hancom direct paragraph-measure or tab
        definitions byte-for-byte instead of rewriting the whole document; decoding may still
        report PARAGRAPH_MEASURE_NORMALIZED and CONTENT_LOST without the output losing that
        content. When definition renumbering or another header difference forces a
        whole-document rewrite that would lose unread content, patch and fill refuse with
        ENCODE_SEMANTIC_LOSS and produce no output. A patch that leaves the text unchanged is
        refused in this case too.
        A patch from older JSON without format_version rewrites the whole document; if the input
        holds content the reader could not carry (such as CONTENT_LOST), it is refused with
        ENCODE_SEMANTIC_LOSS and produces no output. Re-export the section and patch again.

        Args:
            section: The index of the section to replace.
            patch: The JSON of the replacement section, as
                [`export_section`][hwpforge.Document.export_section] produced it.

        Returns:
            The patched document, and a report naming the section that changed.

        Raises:
            HwpForgeError: If re-encoding would lose meaning (ENCODE_SEMANTIC_LOSS).
            HwpForgeError: If the JSON is not a valid section, or if it carries
                a grid address that no longer matches.
        """
        data, report = _hwpforge.patch(self._data, section=section, patch=patch)
        return DocumentResult(self._edited(data, report), report)

    def delete_para(
        self, *, section: int, indexes: Sequence[int], accept_conversion_loss: bool = False
    ) -> DocumentResult[StructuralReport]:
        """Return a new document with paragraphs removed; the receiver is unchanged.

        Verified plain or empty top-level body paragraphs can also be deleted
        from Hancom-saved HWPX. Indexes address positions in the input. The
        source-preserving path accepts one paragraph per request and removes
        only that paragraph; surviving line caches, table heights, paragraph IDs
        and unrelated payloads are retained. Preview and its connections are
        removed with ``PREVIEW_REMOVED``; saving again in Hancom rebuilds it.
        Position-dependent line widths can prevent proving surviving layout caches safe.
        After the no-change round-trip comparison or ZIP carry check fails, a refused
        source-preserving deletion returns the reached paragraph/request rule code (section or
        paragraph out of range, duplicate target, reference, protected field, page/column break,
        empty section, or section-properties paragraph). Other refusals keep the admission code
        (INPUT_NOT_ROUNDTRIP_SAFE, INPUT_ENTRIES_NOT_CARRIED, or its codec code) and append ';
        source-preserving deletion: <reason>' to the message. Document or section limits can be
        found first, so even a page-break paragraph can yield either a rule code or an admission
        code depending on the document. Other paragraphs are not guaranteed to fail for the same
        reason. Failure produces no output; CLI exit is 2 for protected fields and 1 for other
        deletion refusals. Refusals with an appended reason use one deletion-specific hint without
        the preview suffix.
        A header that differs only by older Hancom direct paragraph-measure or
        tab definitions does not block deletion; the header stays byte-for-byte,
        and decoding may still report PARAGRAPH_MEASURE_NORMALIZED.

        HWP5 (.hwp) input is converted first; results are HWPX.
        Semantic conversion loss raises ``HWP5_CONVERSION_LOSS`` unless accepted.

        Args:
            section: The index of the section to edit.
            indexes: The paragraphs to delete, by index within the section.
            accept_conversion_loss: Explicitly accept semantic conversion loss.

        Returns:
            The edited document, and a report counting what was deleted.

        Raises:
            HwpForgeError: On a paragraph/request rule refusal, or an admission
                failure with a source-preserving deletion reason as described above.
                Inspect ``code``, ``message`` and ``hint``; admission codec codes
                are also possible. No edited document is returned on failure.
        """
        data, report = _hwpforge.delete_para(
            self._data,
            section=section,
            indexes=indexes,
            accept_conversion_loss=accept_conversion_loss,
        )
        return DocumentResult(self._edited(data, report), report)

    def insert_para(
        self,
        *,
        section: int,
        anchor: int,
        text: str | Sequence[str],
        before: bool = False,
        accept_conversion_loss: bool = False,
    ) -> DocumentResult[StructuralReport]:
        """Return a new document with paragraphs inserted; the receiver is unchanged.

        When only the no-change round-trip comparison or ZIP carry check fails,
        insertion splices new paragraphs into the original section XML. Existing
        paragraphs, the header and unrelated payloads stay byte-for-byte; new
        paragraphs have no line layout cache. Anchor limits and Preview removal:
        https://ai-scream.ai/HwpForge/reference/cli.html#insert-para

        HWP5 (.hwp) input is converted first; results are HWPX.
        Semantic conversion loss raises ``HWP5_CONVERSION_LOSS`` unless accepted.

        Args:
            section: The index of the section to edit.
            anchor: The paragraph to insert next to, by index.
            text: One paragraph as a string, or one string per paragraph. A
                string is a single paragraph, never one paragraph per
                character.
            before: Insert above the anchor instead of below it.
            accept_conversion_loss: Explicitly accept semantic conversion loss.

        Returns:
            The edited document, and a report counting what was inserted.

        Raises:
            HwpForgeError: A source-preserving refusal returns the rule code for
                an out-of-range section or paragraph, insertion inside a field
                range, or insertion before the section-properties paragraph,
                unless a document or section limit is found first.
                Other source-preserving refusals keep the admission code and
                append ``; source-preserving insertion: <reason>``.
        """
        data, report = _hwpforge.insert_para(
            self._data,
            section=section,
            anchor=anchor,
            text=text,
            before=before,
            accept_conversion_loss=accept_conversion_loss,
        )
        return DocumentResult(self._edited(data, report), report)

    def stamp(
        self, request: StampRequest, *, manifest: bool = True, accept_conversion_loss: bool = False
    ) -> DocumentResult[StampReport]:
        """Return a new document with the template stamped; the receiver is unchanged.

        Omitted prose hints default to the field name; the original marker stays as content.
        Hint CR/LF runs and adjacent ASCII spaces become one space. Cell hints are required;
        suggested_hint uses the normalized label.

        Hancom-saved documents can be stamped when their source can be edited
        safely. Body bytes outside the edits and the header stay unchanged.
        Line layout records for changed and affected following paragraphs,
        and existing Preview, are removed (``PREVIEW_REMOVED``).
        If source editing is unsafe, the existing admission checks and
        whole-document re-encoding are used. If those also fail, both reasons
        are reported. Unproven preservation of unread content, stored page
        numbers or formula values that could become stale, and markers inside
        highlights can cause refusal. If every candidate is ``ignore``, the
        original bytes are returned.

        HWP5 (.hwp) input is converted first; results are HWPX.
        Semantic conversion loss raises ``HWP5_CONVERSION_LOSS`` unless accepted.

        Args:
            request: What to stamp where, either as a list of stamps or as the
                versioned request object [`stamp_plan`][hwpforge.Document.stamp_plan]
                describes.
            manifest: Include the manifest of what was stamped in the report.
            accept_conversion_loss: Explicitly accept semantic conversion loss.

        Returns:
            The stamped document, and a report holding the manifest (unless
            `manifest` is false), the fields it named, the count it explicitly
            ignored, the count it left untouched because they were guarded and
            unapproved, and any warnings.

        Raises:
            HwpForgeError: If the request does not match the document, if both
                source editing and admission fail (the admission code and
                ``; source-preserving stamping: <reason>`` are retained), or
                if output verification or re-encoding fails. No edited
                document is returned on failure.
        """
        data, report = _hwpforge.stamp(
            self._data,
            request=request,
            manifest=manifest,
            accept_conversion_loss=accept_conversion_loss,
        )
        return DocumentResult(self._edited(data, report), report)

    def restyle(self, *, preset: str) -> DocumentResult[RestyleReport]:
        """Return a new document in a different house style; the receiver is unchanged.

        This operation re-encodes the whole document, so it refuses to produce
        bytes at all if encoding would lose meaning, and raises
        ``ENCODE_SEMANTIC_LOSS`` instead.

        Args:
            preset: The style preset to apply. [`templates`][hwpforge.templates]
                lists them.

        Returns:
            The restyled document, and a report naming the preset, the section
            and paragraph counts of the re-encoded document, and any warnings.

        Raises:
            HwpForgeError: If the preset does not exist, or if encoding would
                lose meaning.
        """
        data, report = _hwpforge.restyle(self._data, preset=preset)
        return DocumentResult(self._edited(data, report), report)


def _dumps(value: Any) -> str:
    """Render an exported document or section as JSON text.

    Args:
        value: The `dict` the extension module returned.

    Returns:
        Compact JSON, with Korean text left as it is rather than escaped.
    """
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))
