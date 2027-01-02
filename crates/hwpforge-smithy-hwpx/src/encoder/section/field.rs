//! Field run builders — hyperlink, bookmark span, ClickHere (누름틀),
//! SUMMERY auto-fields, date-code, path, autonum, and cross-reference
//! (split from `encoder/section.rs`; carry
//! series). Includes the date helpers the SUMMERY builders evaluate
//! and the cross-ref wire-code mappers (8-param Hancom-canonical
//! Command — see HWP5_WIRE_SPEC.md §14).

use super::*;

/// Builds a complete `<hp:run>` XML string for a hyperlink.
///
/// HWPX hyperlinks use a `fieldBegin`/`fieldEnd` pair inside `<hp:ctrl>`
/// elements, interleaved with text content within a single `<hp:run>`:
///
/// ```xml
/// <hp:run charPrIDRef="N">
///   <hp:ctrl>
///     <hp:fieldBegin type="HYPERLINK" ... fieldid="F" ...>
///       <hp:parameters cnt="4" name="">
///         <hp:stringParam name="Path">URL</hp:stringParam>
///         ...
///       </hp:parameters>
///     </hp:fieldBegin>
///   </hp:ctrl>
///   <hp:t>display text</hp:t>
///   <hp:ctrl>
///     <hp:fieldEnd beginIDRef="F" fieldid="F"/>
///   </hp:ctrl>
/// </hp:run>
/// ```
///
/// This interleaved ordering (ctrl → text → ctrl) cannot be expressed by
/// serde's field-order-based serialization, hence the manual XML generation.
pub(super) fn build_hyperlink_run_xml(
    text: &str,
    url: &str,
    char_pr_id_ref: u32,
    field_id: usize,
) -> String {
    let escaped_url = escape_field_value(url);
    let text_xml = build_text_element_xml(text);
    // Unique begin_id per field instance (matches build_field_run_xml pattern).
    // beginIDRef must reference this id, NOT the fieldid.
    // Hancom reads `fieldBegin id` as a signed 32-bit int; this base + field_id
    // must stay well below i32::MAX (2_147_483_647). Distinct per builder.
    let begin_id = super::super::object_ids::field_id(1_100_000_000_u64 + field_id as u64);
    // `fieldid` is a Hancom field instance id and must be a non-zero 32-bit
    // value; `fieldid="0"` is treated as an invalid instance. Distinct base
    // keeps it unique vs other field types and stays under 2^31.
    let field_uid = 1_628_000_000_u64 + field_id as u64;
    // KS X 6101: mailto: → HWPHYPERLINK_TYPE_EMAIL, others → HWPHYPERLINK_TYPE_URL.
    // URL schemes are case-insensitive, and Word can store `MAILTO:`.
    let is_mailto = url.split_once(':').is_some_and(|(s, _)| s.eq_ignore_ascii_case("mailto"));
    let category = if is_mailto { "HWPHYPERLINK_TYPE_EMAIL" } else { "HWPHYPERLINK_TYPE_URL" };
    format!(
        concat!(
            r#"<hp:run charPrIDRef="{cpr}">"#,
            r#"<hp:ctrl>"#,
            r#"<hp:fieldBegin id="{bid}" type="HYPERLINK" name="" editable="0" dirty="0" "#,
            r#"zorder="-1" fieldid="{fid}" metaTag="">"#,
            r#"<hp:parameters cnt="4" name="">"#,
            r#"<hp:stringParam name="Path">{url}</hp:stringParam>"#,
            r#"<hp:stringParam name="Category">{cat}</hp:stringParam>"#,
            r#"<hp:stringParam name="TargetType">HWPHYPERLINK_TARGET_DOCUMENT_DONTCARE</hp:stringParam>"#,
            r#"<hp:stringParam name="DocOpenType">HWPHYPERLINK_JUMP_NEWTAB</hp:stringParam>"#,
            r#"</hp:parameters>"#,
            r#"</hp:fieldBegin>"#,
            r#"</hp:ctrl>"#,
            r#"{txt}"#,
            r#"<hp:ctrl>"#,
            r#"<hp:fieldEnd beginIDRef="{bid}" fieldid="{fid}"/>"#,
            r#"</hp:ctrl>"#,
            r#"</hp:run>"#,
        ),
        cpr = char_pr_id_ref,
        bid = begin_id,
        fid = field_uid,
        url = escaped_url,
        cat = category,
        txt = text_xml,
    )
}

/// Builds a `<hp:run>` XML string for a span bookmark (fieldBegin/fieldEnd).
/// Builds a `<hp:run>` containing only `<hp:fieldBegin>` for bookmark span start.
///
/// The matching `<hp:fieldEnd>` is emitted by [`build_bookmark_span_end_run_xml`].
/// Text between them (in separate runs) is covered by the bookmark span.
pub(super) fn build_bookmark_span_start_run_xml(
    name: &str,
    char_pr_id_ref: u32,
    field_id: usize,
) -> String {
    let escaped_name = escape_field_value(name);
    // Signed-32-bit-safe base; MUST match `build_bookmark_span_end_run_xml`
    // so the paired fieldEnd `beginIDRef` references this `id`.
    let begin_id = super::super::object_ids::field_id(1_200_000_000_u64 + field_id as u64);
    // Non-zero 32-bit field instance id; must match the paired fieldEnd.
    let field_uid = 1_728_000_000_u64 + field_id as u64;
    format!(
        concat!(
            r#"<hp:run charPrIDRef="{cpr}">"#,
            r#"<hp:ctrl>"#,
            r#"<hp:fieldBegin id="{bid}" type="BOOKMARK" name="{name}" editable="0" dirty="0" "#,
            r#"zorder="-1" fieldid="{fid}" metaTag=""/>"#,
            r#"</hp:ctrl>"#,
            r#"</hp:run>"#,
        ),
        cpr = char_pr_id_ref,
        bid = begin_id,
        fid = field_uid,
        name = escaped_name,
    )
}

/// Builds a `<hp:run>` containing only `<hp:fieldEnd>` for bookmark span end.
pub(super) fn build_bookmark_span_end_run_xml(char_pr_id_ref: u32, field_id: usize) -> String {
    // Signed-32-bit-safe base; MUST match `build_bookmark_span_start_run_xml`.
    let begin_id = super::super::object_ids::field_id(1_200_000_000_u64 + field_id as u64);
    // Non-zero 32-bit field instance id; must match the paired fieldBegin.
    let field_uid = 1_728_000_000_u64 + field_id as u64;
    format!(
        concat!(
            r#"<hp:run charPrIDRef="{cpr}">"#,
            r#"<hp:ctrl>"#,
            r#"<hp:fieldEnd beginIDRef="{bid}" fieldid="{fid}"/>"#,
            r#"</hp:ctrl>"#,
            r#"</hp:run>"#,
        ),
        cpr = char_pr_id_ref,
        bid = begin_id,
        fid = field_uid,
    )
}

/// Dispatches a `Control::Field` to the right HWPX `<hp:run>` builder
/// based on the field family.
///
/// # Field families
///
/// - **CLICK_HERE** (`build_clickhere_field_xml`): editable press-field
///   (누름틀). `type="CLICK_HERE"`, `fieldid=627272811`,
///   `Command=Clickhere:set:N:...`.
/// - **SUMMERY** (`build_summary_field_xml`): `$author`, `$lastsaveby`,
///   `$createtime`, `$modifiedtime`, `$title`. `type="SUMMERY"` (한글 typo),
///   `fieldid=628321650`.
pub(super) fn build_field_run_xml(
    field_type: &hwpforge_foundation::FieldType,
    hint: &str,
    help: &str,
    name: &str,
    display_text: &str,
    char_pr_id_ref: u32,
    field_id: usize,
) -> String {
    use hwpforge_foundation::FieldType;
    let begin_id = 1_000_000_000_u64 + field_id as u64;
    match field_type {
        FieldType::ClickHere => {
            build_clickhere_field_xml(hint, help, name, char_pr_id_ref, begin_id, display_text)
        }
        FieldType::Author
        | FieldType::LastSavedBy
        | FieldType::CreatedTime
        | FieldType::ModifiedTime
        | FieldType::Title => {
            build_summary_field_xml(field_type, hint, name, display_text, char_pr_id_ref, begin_id)
        }
        // `FieldType` is `#[non_exhaustive]`. We intentionally do NOT collapse
        // future variants into ClickHere: silently
        // mis-encoding a future SUMMERY/auto-field token as CLICK_HERE would
        // create a stealth corruption path. New variants must explicitly extend
        // this match.
        _ => unreachable!(
            "FieldType variant added without an HWPX encoder branch — extend build_field_run_xml first"
        ),
    }
}

/// Builds the CLICK_HERE (누름틀) `<hp:run>` XML.
///
/// Wire convention: `hint_len`/`help_len` are UTF-16 code unit counts of the
/// *decoded* strings. `Command N` is computed by `clickhere_command_string`
/// from the empirically-derived formula (see that function's doc comment).
///
/// `body` is the filled field value rendered between `fieldBegin` and
/// `fieldEnd`. Empty `body` = unfilled → the hint placeholder is emitted as
/// the body (한컴 native convention; byte-neutral for HWP5→HWPX carry where
/// the ClickHere span is always empty).
pub(super) fn build_clickhere_field_xml(
    hint: &str,
    help: &str,
    name: &str,
    char_pr_id_ref: u32,
    begin_id: u64,
    body: &str,
) -> String {
    let begin_id = super::super::object_ids::field_id(begin_id);
    let display = build_text_element_xml(if body.is_empty() { hint } else { body });
    let payload = build_clickhere_payload_xml(hint, help, name, begin_id, &display, "hp");
    format!(r#"<hp:run charPrIDRef="{char_pr_id_ref}">{payload}</hp:run>"#)
}

/// Emits a field inside an existing run, using an already assigned instance ID.
/// `display_xml` contains validated text elements; `prefix` is an NCName or empty.
pub(crate) fn build_clickhere_payload_xml(
    hint: &str,
    help: &str,
    name: &str,
    begin_id: u64,
    display_xml: &str,
    prefix: &str,
) -> String {
    let escaped_hint = escape_field_value(hint);
    let escaped_name = escape_field_value(name);
    let hint_len = hint.encode_utf16().count();
    let help_len = help.encode_utf16().count();
    let command = clickhere_command_string(hint, help, hint_len, help_len);
    format!(
        concat!(
            r#"<{ns}ctrl>"#,
            r#"<{ns}fieldBegin id="{bid}" type="CLICK_HERE" name="{name}" editable="1" dirty="0" "#,
            r#"zorder="-1" fieldid="{fid}" metaTag="">"#,
            r#"<{ns}parameters cnt="3" name="">"#,
            r#"<{ns}integerParam name="Prop">9</{ns}integerParam>"#,
            r#"<{ns}stringParam name="Command" xml:space="preserve">{cmd}</{ns}stringParam>"#,
            r#"<{ns}stringParam name="Direction">{hint}</{ns}stringParam>"#,
            r#"</{ns}parameters>"#,
            r#"</{ns}fieldBegin>"#,
            r#"</{ns}ctrl>"#,
            r#"{display}"#,
            r#"<{ns}ctrl>"#,
            r#"<{ns}fieldEnd beginIDRef="{bid}" fieldid="{fid}"/>"#,
            r#"</{ns}ctrl>"#,
        ),
        fid = crate::encoder::wire_rules::CLICK_HERE_FIELD_ID,
        ns = if prefix.is_empty() { String::new() } else { format!("{prefix}:") },
        bid = begin_id,
        name = escaped_name,
        cmd = escape_field_value(&command),
        hint = escaped_hint,
        display = display_xml,
    )
}

/// Builds a SUMMERY (Author/LastSavedBy/CreatedTime/ModifiedTime/Title) `<hp:run>` XML.
///
/// The HWP5 ctrl_id `%smr`
/// is shared by all SUMMERY auto-fields; discrimination is via the `Command`
/// `$token`. Token mapping follows the observed 한컴 command syntax.
pub(super) fn build_summary_field_xml(
    field_type: &hwpforge_foundation::FieldType,
    hint: &str,
    name: &str,
    cached_value: &str,
    char_pr_id_ref: u32,
    begin_id: u64,
) -> String {
    use hwpforge_foundation::FieldType;
    let command = field_type.summary_token().expect("caller guards SUMMERY variants");
    // Carry the cached resolved
    // value in the body.
    //
    // History: the earlier implementation emitted an EMPTY body after observing that a
    // *synthesized* ISO date (`2026-06-06`) — locale-mismatched against
    // 한컴's `2026년 6월 …` — was treated as corrupted content and
    // triggered the "낮은 보안 수준 복구" warning. But an empty body ALSO
    // triggers it (the warning remained). Byte-diff + 한컴 실측 (2026-06-13)
    // proved native 한컴 carries the verbatim locale value in the body and
    // opens cleanly; carrying the HWP5 source's own cached render (NOT a
    // synthesized value) reproduces that and closes the warning.
    //
    // Precedence: prefer the carried `cached_value` (from the HWP5
    // FieldBegin..FieldEnd span). Fall back to the caller-provided `hint`
    // for Author/LastSavedBy/Title built via the native HwpForge API, which
    // has no source span. Empty = none (Hancom recomputes editable fields).
    let display_text = if !cached_value.is_empty() {
        cached_value.to_string()
    } else {
        match field_type {
            FieldType::Author | FieldType::LastSavedBy | FieldType::Title if !hint.is_empty() => {
                hint.to_string()
            }
            FieldType::ClickHere => unreachable!("caller already routed ClickHere elsewhere"),
            _ => String::new(),
        }
    };
    // editable depends on whether Hancom recomputes
    // the field value (Author/Title → "0" lock to authored value;
    // LastSavedBy/CreatedTime/ModifiedTime → "1" Hancom recomputes).
    build_summary_run_xml_raw(
        command,
        &display_text,
        name,
        char_pr_id_ref,
        begin_id,
        field_type.hwpx_editable(),
    )
}

/// Lowest-level SUMMERY `<hp:run>` builder — emits a `type="SUMMERY"`
/// `fieldBegin`/`fieldEnd` pair with the caller-supplied `command` token
/// and `display` text. Used by [`build_summary_field_xml`] for typed
/// [`hwpforge_foundation::FieldType`] variants and by
/// `UnknownSummary` / `DateCodeField` fallback paths.
///
/// `Control::PathField` no longer uses this builder.
/// See [`build_path_field_run_xml_raw`] for the native PATH wire shape.
pub(super) fn build_summary_run_xml_raw(
    command: &str,
    display: &str,
    name: &str,
    char_pr_id_ref: u32,
    begin_id: u64,
    editable: bool,
) -> String {
    let begin_id = super::super::object_ids::field_id(begin_id);
    let escaped_name = escape_field_value(name);
    let escaped_cmd = escape_field_value(command);
    let editable_bit = u8::from(editable);
    format!(
        concat!(
            r#"<hp:run charPrIDRef="{cpr}">"#,
            r#"<hp:ctrl>"#,
            r#"<hp:fieldBegin id="{bid}" type="SUMMERY" name="{name}" editable="{ed}" dirty="0" "#,
            r#"zorder="-1" fieldid="{fid}" metaTag="">"#,
            r#"<hp:parameters cnt="3" name="">"#,
            r#"<hp:integerParam name="Prop">8</hp:integerParam>"#,
            r#"<hp:stringParam name="Command">{cmd}</hp:stringParam>"#,
            r#"<hp:stringParam name="Property">{cmd}</hp:stringParam>"#,
            r#"</hp:parameters>"#,
            r#"</hp:fieldBegin>"#,
            r#"</hp:ctrl>"#,
            r#"{display}"#,
            r#"<hp:ctrl>"#,
            r#"<hp:fieldEnd beginIDRef="{bid}" fieldid="{fid}"/>"#,
            r#"</hp:ctrl>"#,
            // trailing `<hp:t/>` matches Hancom native
            // wire shape — its absence triggers the "low-security recovery"
            // warning on open (verified against Hancom-saved document-summary fields
            // wire diff). Same structural requirement as PATH runs.
            r#"<hp:t/>"#,
            r#"</hp:run>"#,
        ),
        fid = crate::encoder::wire_rules::SUMMARY_FIELD_ID,
        cpr = char_pr_id_ref,
        bid = begin_id,
        name = escaped_name,
        cmd = escaped_cmd,
        ed = editable_bit,
        display = build_text_element_xml(display),
    )
}

/// Lowest-level PATH `<hp:run>` builder — emits a `type="PATH"`
/// `fieldBegin`/`fieldEnd` pair carrying a `$P`/`$F`/`$P$F` format code
/// in the `Format` parameter. This replaces the prior
/// SUMMERY surrogate for `Control::PathField`.
///
/// Native PATH field wire shape:
///
/// - `type="PATH"` (not SUMMERY — different field semantics)
/// - `fieldid="628121972"` (distinct from the SUMMERY `628321650`)
/// - `editable="0"` (PATH fields are read-only — Hancom recomputes)
/// - `<hp:parameters cnt="3">` with `Prop` / `Command` / **`Format`**
///   (NOT the SUMMERY `Property`)
/// - cached body value (`cached_value`): the absolute path/file name 한컴
///   last evaluated. An empty body was observed to trigger the recovery
///   warning; carrying the verbatim source value closes it. 한컴 still
///   recomputes `$P$F` against the file's on-disk path on save.
pub(super) fn build_path_field_run_xml_raw(
    command: &str,
    cached_value: &str,
    char_pr_id_ref: u32,
    begin_id: u64,
) -> String {
    let begin_id = super::super::object_ids::field_id(begin_id);
    let escaped_cmd = escape_field_value(command);
    // The body between fieldBegin/fieldEnd carries
    // the cached resolved path (was a bare `<hp:t/>`; an empty body triggers
    // the "낮은 보안 수준 복구" warning — verified against
    // native field wire observations).
    // A trailing `<hp:t/>` after fieldEnd is also required (its absence is a
    // separate trigger).
    format!(
        concat!(
            r#"<hp:run charPrIDRef="{cpr}">"#,
            r#"<hp:ctrl>"#,
            r#"<hp:fieldBegin id="{bid}" type="PATH" name="" editable="0" dirty="0" "#,
            r#"zorder="-1" fieldid="{fid}" metaTag="">"#,
            r#"<hp:parameters cnt="3" name="">"#,
            r#"<hp:integerParam name="Prop">8</hp:integerParam>"#,
            r#"<hp:stringParam name="Command">{cmd}</hp:stringParam>"#,
            r#"<hp:stringParam name="Format">{cmd}</hp:stringParam>"#,
            r#"</hp:parameters>"#,
            r#"</hp:fieldBegin>"#,
            r#"</hp:ctrl>"#,
            r#"{display}"#,
            r#"<hp:ctrl>"#,
            r#"<hp:fieldEnd beginIDRef="{bid}" fieldid="{fid}"/>"#,
            r#"</hp:ctrl>"#,
            r#"<hp:t/>"#,
            r#"</hp:run>"#,
        ),
        fid = crate::encoder::wire_rules::PATH_FIELD_ID,
        cpr = char_pr_id_ref,
        bid = begin_id,
        cmd = escaped_cmd,
        display = build_text_element_xml(cached_value),
    )
}

/// Builds the `Clickhere:set:N:...` command string.
///
/// `N` is **not** the total UTF-16 length of the command — empirically (verified
/// against five 한컴-authored documents covering plain, help-bearing,
/// empty-hint, multiple and named fields) it equals the UTF-16 length of the
/// substring after `"Clickhere:set:N:"` minus one (one of the two trailing
/// spaces is excluded from `N`). The encoder can compute this directly
/// without iteration because the formula does not depend on `digits(N)`.
///
pub(super) fn clickhere_command_string(
    hint: &str,
    help: &str,
    hint_len: usize,
    help_len: usize,
) -> String {
    let rest =
        format!("Direction:wstring:{hint_len}:{hint} HelpState:wstring:{help_len}:{help}  ",);
    let n = rest.encode_utf16().count().saturating_sub(1);
    format!("Clickhere:set:{n}:{rest}")
}

/// Builds a `<hp:run>` XML string for an inline page number (`<hp:autoNum>`).
///
/// Page numbers within body text use `<hp:autoNum numType="PAGE">` (current
/// page) or `numType="TOTAL_PAGE"` (total pages) — NOT fieldBegin/fieldEnd.
/// HWPX 스펙: `paralist.xsd` (`numType` enumeration includes
/// `PAGE`/`TOTAL_PAGE`/`FOOTNOTE`/...).
///
/// Returns `None` for [`hwpforge_core::control::InlinePageKind::Unknown`] —
/// the caller is expected to skip and emit a warning rather than fabricate
/// a `numType`. Do not collapse
/// `TotalPages`/`Unknown` to `CurrentPage`.
pub(super) fn build_autonum_run_xml(
    char_pr_id_ref: u32,
    kind: hwpforge_core::control::InlinePageKind,
) -> Option<String> {
    let num_type = match kind {
        hwpforge_core::control::InlinePageKind::CurrentPage => "PAGE",
        hwpforge_core::control::InlinePageKind::TotalPages => "TOTAL_PAGE",
        hwpforge_core::control::InlinePageKind::Unknown => return None,
        // `InlinePageKind` is `#[non_exhaustive]`. Skip future kinds instead of
        // fabricating a numType — match the Unknown policy.
        _ => return None,
    };
    Some(format!(
        concat!(
            r#"<hp:run charPrIDRef="{cpr}">"#,
            r#"<hp:ctrl>"#,
            r#"<hp:autoNum num="1" numType="{nt}">"#,
            r#"<hp:autoNumFormat type="DIGIT" userChar="" prefixChar="" suffixChar="" supscript="0"/>"#,
            r#"</hp:autoNum>"#,
            r#"</hp:ctrl>"#,
            r#"</hp:run>"#,
        ),
        cpr = char_pr_id_ref,
        nt = num_type,
    ))
}

/// A caption number run: `<hp:autoNum num numType="PICTURE|TABLE|EQUATION">`
/// with its `<hp:autoNumFormat>` (a `None` character is an empty
/// attribute, as Hancom writes it). `None` for a kind this writer does not
/// know — skipped rather than given another kind.
pub(super) fn build_auto_number_run_xml(
    char_pr_id_ref: u32,
    kind: hwpforge_core::control::AutoNumberKind,
    num: u32,
    format: &hwpforge_core::control::AutoNumberFormat,
) -> Option<String> {
    use hwpforge_core::control::AutoNumberKind;
    let num_type = match kind {
        AutoNumberKind::Picture => "PICTURE",
        AutoNumberKind::Table => "TABLE",
        AutoNumberKind::Equation => "EQUATION",
        _ => return None,
    };
    let ch = |c: Option<char>| c.map(|c| escape_field_value(&c.to_string())).unwrap_or_default();
    Some(format!(
        concat!(
            r#"<hp:run charPrIDRef="{cpr}">"#,
            r#"<hp:ctrl>"#,
            r#"<hp:autoNum num="{num}" numType="{nt}">"#,
            r#"<hp:autoNumFormat type="{ty}" userChar="{user}" prefixChar="{prefix}" suffixChar="{suffix}" supscript="{sup}"/>"#,
            r#"</hp:autoNum>"#,
            r#"</hp:ctrl>"#,
            r#"</hp:run>"#,
        ),
        cpr = char_pr_id_ref,
        num = num,
        nt = num_type,
        ty = crate::encoder::header::number_format_to_hwpx(format.number_type),
        user = ch(format.user_char),
        prefix = ch(format.prefix),
        suffix = ch(format.suffix),
        sup = u8::from(format.superscript),
    ))
}

/// boundary: typed [`RefType`] → HWP5 `%xrf`
/// N1 wire code. Returns the canonical code for known variants and
/// `Unknown(code)` preserves the original byte.
pub(crate) fn ref_type_wire_code(ref_type: &hwpforge_foundation::RefType) -> u8 {
    use hwpforge_foundation::RefType::*;
    match ref_type {
        Table => 0,
        Figure => 1,
        Equation => 2,
        Footnote => 3,
        Endnote => 4,
        Outline => 5,
        Bookmark => 6,
        Unknown(other) => *other,
        // Foundation RefType is `#[non_exhaustive]`; future variants
        // default to the Table wire code (the most common non-Bookmark
        // case) so Hancom still sees a parsable Command.
        _ => 0,
    }
}

/// boundary: typed [`RefContentType`] → HWP5
/// `%xrf` N2 wire code, RefType-relative.
pub(crate) fn ref_content_type_wire_code(
    ref_type: &hwpforge_foundation::RefType,
    content: &hwpforge_foundation::RefContentType,
) -> u8 {
    use hwpforge_foundation::RefContentType::*;
    let _ = ref_type;
    match content {
        Page => 0,
        UpDownPos => 3,
        Number => 1,
        // `Contents` → N2 wire code 2. Figure/Table/Eq/Outline 의 "캡션
        // 내용" 과 Bookmark 의 "책갈피 이름" 둘 다 N2=2 로 emit — 의미
        // 구분은 동반 RefType 가 carry.
        // `BookmarkName` variant 를 `Contents` 로 흡수. (Bookmark+N2=1 =
        // 책갈피 본문/번호 는 위 `Number => 1` arm 이 처리.)
        Contents => 2,
        Unknown(other) => *other,
        // Foundation RefContentType is `#[non_exhaustive]`; future
        // variants default to Page (slot 0).
        _ => 0,
    }
}

/// Builds the `?<target>;` form used by Hancom for both `Command` and
/// `RefPath` parameters. Bookmark refs use the raw name; non-Bookmark
/// refs prepend `#` to a SystemId. `RefTarget::Raw` is passed through.
pub(super) fn crossref_target_for_command(
    target: &hwpforge_core::control::RefTarget,
    ref_type: &hwpforge_foundation::RefType,
) -> String {
    use hwpforge_core::control::RefTarget;
    match target {
        RefTarget::Name(name) => name.clone(),
        RefTarget::Object(id) => format!("#{id}"),
        RefTarget::Raw(raw) => {
            // Heuristic: Bookmark refs treat raw as a name; others treat
            // it as a pre-formatted `#<id>` style token. Preserves the
            // input verbatim.
            let _ = ref_type;
            raw.clone()
        }
        // Core `RefTarget` is `#[non_exhaustive]`; future variants
        // fall back to empty (caller can warn separately).
        _ => String::new(),
    }
}

/// Builds a `<hp:run>` XML string for a cross-reference (상호참조).
///
/// unified Hancom-canonical 8-parameter form
/// (`Fiexde`/`Prop`/`Command`/`RefPath`/`RefType`/`RefContentType`/
/// `RefHyperLink`/`RefOpenType=HWPHYPERLINK_JUMP_CURRENTTAB`). The
/// pre-Step-4 5-param form did not round-trip through 한컴; the 8-param
/// form matches what 한컴 itself emits when authoring CROSSREF.
pub(super) fn build_crossref_run_xml(
    target: &hwpforge_core::control::RefTarget,
    display_text: &str,
    ref_type: &hwpforge_foundation::RefType,
    content_type: &hwpforge_foundation::RefContentType,
    as_hyperlink: bool,
    char_pr_id_ref: u32,
    field_id: usize,
) -> String {
    let target_token = escape_field_value(&crossref_target_for_command(target, ref_type));
    let ref_type_str = ref_type.to_string();
    let content_type_str = content_type.to_string();
    let n1 = ref_type_wire_code(ref_type);
    let n2 = ref_content_type_wire_code(ref_type, content_type);
    let n3: u8 = if as_hyperlink { 1 } else { 0 };
    let hyperlink_val = if as_hyperlink { "true" } else { "false" };
    // Signed-32-bit-safe begin_id base; distinct from other field builders.
    // Hancom reads `fieldBegin id` as i32; a base >= 2^31 wraps negative
    // and the field is no longer recognized.
    let begin_id = super::super::object_ids::field_id(1_300_000_000_u64 + field_id as u64);
    // fixup: `fieldid` is a Hancom **type tag**,
    // not an instance id. Native Hancom HWPX emits the ctrl_id's ASCII
    // big-endian u32 — same convention as ClickHere (`%clk`=0x25636C6B),
    // SummaryField (`%smr`=0x25736D72), PathField (`%pat`=0x25706174).
    // For CROSSREF the constant is `%xrf` = 0x25787266 = 628_650_598.
    // All CROSSREF fields in a document share this fieldid; per-instance
    // identity is carried by `id` (begin_id) above. Verified against
    // n=11 native Hancom-authored .hwpx samples.
    let field_uid = crate::encoder::wire_rules::CROSSREF_FIELD_ID;
    let _ = field_id; // kept in signature for symmetry; not used for fieldid.
    let display_text_xml = build_text_element_xml(display_text);
    format!(
        concat!(
            r#"<hp:run charPrIDRef="{cpr}">"#,
            r#"<hp:ctrl>"#,
            r#"<hp:fieldBegin id="{bid}" type="CROSSREF" name="" editable="0" dirty="0" "#,
            r#"zorder="-1" fieldid="{fid}" metaTag="">"#,
            r#"<hp:parameters cnt="8" name="">"#,
            r#"<hp:booleanParam name="Fiexde">1</hp:booleanParam>"#,
            r#"<hp:integerParam name="Prop">0</hp:integerParam>"#,
            r#"<hp:stringParam name="Command">?{target};{n1};{n2};{n3};0;</hp:stringParam>"#,
            r#"<hp:stringParam name="RefPath">?{target};</hp:stringParam>"#,
            r#"<hp:stringParam name="RefType">{ref_type}</hp:stringParam>"#,
            r#"<hp:stringParam name="RefContentType">{content_type}</hp:stringParam>"#,
            r#"<hp:booleanParam name="RefHyperLink">{hyperlink}</hp:booleanParam>"#,
            r#"<hp:stringParam name="RefOpenType">HWPHYPERLINK_JUMP_CURRENTTAB</hp:stringParam>"#,
            r#"</hp:parameters>"#,
            r#"</hp:fieldBegin>"#,
            r#"</hp:ctrl>"#,
            r#"{display_text_xml}"#,
            r#"<hp:ctrl>"#,
            r#"<hp:fieldEnd beginIDRef="{bid}" fieldid="{fid}"/>"#,
            r#"</hp:ctrl>"#,
            r#"</hp:run>"#,
        ),
        cpr = char_pr_id_ref,
        bid = begin_id,
        fid = field_uid,
        target = target_token,
        n1 = n1,
        n2 = n2,
        n3 = n3,
        ref_type = ref_type_str,
        content_type = content_type_str,
        hyperlink = hyperlink_val,
        display_text_xml = display_text_xml,
    )
}

pub(super) fn unix_to_ymdhms(secs: u64) -> (i64, u32, u32, u32, u32, u32) {
    let total_days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let hour = (tod / 3_600) as u32;
    let minute = ((tod % 3_600) / 60) as u32;
    let second = (tod % 60) as u32;
    // 1970-01-01 → days since 0000-03-01 (era anchor) = 719468.
    let z = total_days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146097)
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 400)
    let y0 = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 366)
    let mp = (5 * doy + 2) / 153; // [0, 12)
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month_civil = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year_civil = if month_civil <= 2 { y0 + 1 } else { y0 };
    (year_civil, month_civil, day, hour, minute, second)
}

#[cfg(test)]
mod clickhere_body_tests {
    use super::*;

    /// 채워진 누름틀은 `display_text` 를 본문 `<hp:t>` 로 방출한다.
    /// `Direction` 힌트 파라미터는 값과 별개 축이므로 그대로 남는다
    /// (native fixture: fieldBegin 파라미터에 힌트, 본문에 값).
    #[test]
    fn clickhere_body_prefers_display_text_when_filled() {
        let xml = build_clickhere_field_xml(
            "회사 이메일을 입력하세요",
            "",
            "user_email",
            0,
            1_000_000_000,
            "soeburi@example.com",
        );
        assert!(
            xml.contains("<hp:t>soeburi@example.com</hp:t>"),
            "본문은 채워진 값이어야 한다: {xml}"
        );
        assert!(
            xml.contains(
                r#"<hp:stringParam name="Direction">회사 이메일을 입력하세요</hp:stringParam>"#
            ),
            "Direction 힌트는 그대로 남아야 한다: {xml}"
        );
    }

    /// 미채움(`display_text` 빈 문자열)은 기존과 동일하게 힌트를 본문으로
    /// 방출한다 — HWP5→HWPX 변환 산출물 byte-중립 게이트
    /// (HWP5 wire 의 ClickHere span 은 항상 비어 있음, projection/mod.rs).
    #[test]
    fn clickhere_body_falls_back_to_hint_when_unfilled() {
        let xml = build_clickhere_field_xml(
            "회사 이메일을 입력하세요",
            "",
            "user_email",
            0,
            1_000_000_000,
            "",
        );
        assert!(
            xml.contains("<hp:t>회사 이메일을 입력하세요</hp:t>"),
            "미채움은 힌트로 폴백해야 한다: {xml}"
        );
    }
}

#[cfg(test)]
mod bookmarkname_collapse_tests {
    use super::*;
    use hwpforge_foundation::{RefContentType, RefType};

    /// byte-불변 게이트: `BookmarkName` 흡수 후에도 Bookmark
    /// 의 "책갈피 이름"(`Contents`) 은 N2 wire code `2` 로 emit — 이전
    /// 분리됐던 variant 와 동일. 교차 참조 문서 대조 시험은 content-type
    /// 출력을 단언하지 않으므로 이 직접 단언이 진짜 byte-중립 게이트다.
    #[test]
    fn bookmark_contents_emits_n2_wire_code_2() {
        assert_eq!(
            ref_content_type_wire_code(&RefType::Bookmark, &RefContentType::Contents),
            2,
            "Bookmark Contents (책갈피 이름) must emit N2=2"
        );
        // caption-content (Figure/Table/Eq/Outline) 도 동일 N2=2 — 의미
        // 구분은 RefType 가 carry, wire 는 동일.
        assert_eq!(
            ref_content_type_wire_code(&RefType::Figure, &RefContentType::Contents),
            2,
            "Figure caption Contents must also emit N2=2"
        );
        // Display 불변도 함께 잠금.
        assert_eq!(RefContentType::Contents.to_string(), "OBJECT_TYPE_CONTENTS");
    }
}

/// 범위 본문은 인접한 일반 run 이 쓴다. 이 함수는 원문 경계만 쓴다.
/// 이것을 실패시키는 것: 끝을 시작 바로 뒤에 합성하거나 파라미터 값을 버리기.
pub(super) fn build_field_boundary_xml(
    boundary: &hwpforge_core::control::FieldBoundary,
    annotation_xml: &str,
    char_pr_id_ref: u32,
) -> Option<String> {
    use hwpforge_core::control::{FieldBoundary, FieldParameter};
    let inner = match boundary {
        FieldBoundary::Start(start) => {
            let mut parameters = String::new();
            for parameter in &start.parameters {
                let (tag, name, value, space) = match parameter {
                    FieldParameter::String { name, value, xml_space } => {
                        ("stringParam", name, value, xml_space.as_str())
                    }
                    FieldParameter::Integer { name, value } => ("integerParam", name, value, ""),
                    FieldParameter::Boolean { name, value } => ("booleanParam", name, value, ""),
                    _ => return None,
                };
                let space = if space.is_empty() {
                    String::new()
                } else {
                    format!(r#" xml:space="{}""#, escape_field_value(space))
                };
                parameters.push_str(&format!(
                    r#"<hp:{tag} name="{}"{space}>{}</hp:{tag}>"#,
                    escape_field_value(name),
                    escape_field_value(value),
                ));
            }
            if let Some(name) = &start.parameter_name {
                parameters = format!(
                    r#"<hp:parameters cnt="{}" name="{}">{parameters}</hp:parameters>"#,
                    start.parameters.len(),
                    escape_field_value(name)
                );
            } else if !parameters.is_empty() {
                return None;
            }
            format!(
                r#"<hp:fieldBegin id="{}" type="{}" name="{}" editable="{}" dirty="{}" zorder="{}" fieldid="{}" metaTag="{}">{parameters}{annotation_xml}</hp:fieldBegin>"#,
                escape_field_value(&super::super::object_ids::boundary_id(&start.id)),
                escape_field_value(&start.kind),
                escape_field_value(&start.name),
                escape_field_value(&start.editable),
                escape_field_value(&start.dirty),
                escape_field_value(&start.z_order),
                escape_field_value(&start.field_id),
                escape_field_value(&start.meta_tag)
            )
        }
        FieldBoundary::End { begin_id, field_id } => format!(
            r#"<hp:fieldEnd beginIDRef="{}" fieldid="{}"/>"#,
            escape_field_value(&super::super::object_ids::boundary_id(begin_id)),
            escape_field_value(field_id),
        ),
        _ => return None,
    };
    Some(format!(r#"<hp:run charPrIDRef="{char_pr_id_ref}"><hp:ctrl>{inner}</hp:ctrl></hp:run>"#))
}

/// XML normalizes literal control whitespace; references preserve its value.
pub(super) fn escape_field_value(value: &str) -> String {
    // 이것을 실패시키는 것: CR·TAB·LF 를 문자 참조 대신 그대로 출력하기.
    super::escape_xml(value).replace('\r', "&#13;").replace('\t', "&#9;").replace('\n', "&#10;")
}

#[cfg(test)]
mod clickhere_payload_tests {
    use super::*;
    use crate::test_support::xml::Element;

    // 이것을 실패시키는 것: wrapper의 charPrIDRef를 0으로 방출.
    #[test]
    fn clickhere_wrapper_keeps_wire_bytes() {
        let xml = build_clickhere_field_xml("이름", "", "성명", 7, 41, "( )");
        assert_eq!(
            xml,
            r#"<hp:run charPrIDRef="7"><hp:ctrl><hp:fieldBegin id="41" type="CLICK_HERE" name="성명" editable="1" dirty="0" zorder="-1" fieldid="627272811" metaTag=""><hp:parameters cnt="3" name=""><hp:integerParam name="Prop">9</hp:integerParam><hp:stringParam name="Command" xml:space="preserve">Clickhere:set:44:Direction:wstring:2:이름 HelpState:wstring:0:  </hp:stringParam><hp:stringParam name="Direction">이름</hp:stringParam></hp:parameters></hp:fieldBegin></hp:ctrl><hp:t>( )</hp:t><hp:ctrl><hp:fieldEnd beginIDRef="41" fieldid="627272811"/></hp:ctrl></hp:run>"#
        );
        let tree = Element::parse(&xml);
        assert_eq!(tree.child_names(), ["hp:ctrl", "hp:t", "hp:ctrl"]);
        assert_eq!(tree.attr("charPrIDRef"), Some("7"));
        assert_eq!(tree.find("hp:fieldBegin").attr("id"), Some("41"));
        assert_eq!(tree.find("hp:fieldEnd").attr("beginIDRef"), Some("41"));
        assert_eq!(tree.find("hp:fieldEnd").attr("fieldid"), Some("627272811"));
    }

    // 이것을 실패시키는 것: payload에서 field_id를 다시 호출.
    #[test]
    fn clickhere_payload_uses_assigned_id() {
        let _scope = crate::encoder::object_ids::IdScope::enter([41].into());
        let xml = build_clickhere_payload_xml("이름", "", "성명", 41, "<hp:t/>", "hp");
        let tree = Element::parse(&format!("<root>{xml}</root>"));
        assert_eq!(tree.child_names(), ["hp:ctrl", "hp:t", "hp:ctrl"]);
        assert_eq!(tree.descendants("hp:run").len(), 0);
        assert_eq!(tree.find("hp:fieldBegin").attr("id"), Some("41"));
        assert_eq!(tree.find("hp:fieldEnd").attr("beginIDRef"), Some("41"));
    }

    // 이것을 실패시키는 것: hint 길이를 chars().count()로 계산.
    #[test]
    fn clickhere_command_counts_utf16() {
        let tree = Element::parse(&build_clickhere_field_xml("가😀", "", "성명", 7, 41, ""));
        let params = &tree.find("hp:parameters").children;
        assert_eq!(
            params[1].text,
            "Clickhere:set:45:Direction:wstring:3:가😀 HelpState:wstring:0:  "
        );
        assert_eq!(params[2].text, "가😀");
        assert_eq!(tree.child("hp:t").text, "가😀");
    }

    // 이것을 실패시키는 것: 생성한 문자열 전체에서 hp:를 접두어로 치환.
    #[test]
    fn clickhere_prefix_does_not_rewrite_user_text() {
        for (prefix, ctrl, text, begin) in
            [("p", "p:ctrl", "p:t", "p:fieldBegin"), ("", "ctrl", "t", "fieldBegin")]
        {
            let display = crate::inline_text::build_text_element_xml_with_prefix("가", prefix);
            let xml = build_clickhere_payload_xml("hp:값", "", "hp:성명", 41, &display, prefix);
            let tree = Element::parse(&format!("<root>{xml}</root>"));
            assert_eq!(tree.child_names(), [ctrl, text, ctrl]);
            assert_eq!(tree.find(begin).attr("name"), Some("hp:성명"));
            assert_eq!(tree.children[0].children[0].children[0].children[2].text, "hp:값");
            assert_eq!(tree.child(text).text, "가");
        }
    }
}
