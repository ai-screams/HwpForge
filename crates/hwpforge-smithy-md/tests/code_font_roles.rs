//! Code blocks distinguish a Markdown role and direct font formatting from
//! the font a paragraph style gives by default, across the HWPX byte path.

use hwpforge_core::{image::ImageStore, Control, Document, Run, RunContent, StyleLookup};
use hwpforge_foundation::{CharShapeIndex, StyleRef};
use hwpforge_smithy_hwpx::{
    HwpxDecoder, HwpxDocument, HwpxEncoder, HwpxRegistryBridge, HwpxStyle, HwpxStyleLookup,
    HwpxStyleStore,
};
use hwpforge_smithy_md::{MdDecoder, MdEncoder};

fn from_markdown(markdown: &str) -> (Document, HwpxStyleStore) {
    let md = MdDecoder::decode_with_default(markdown).unwrap();
    let bridge = HwpxRegistryBridge::from_registry(&md.style_registry).unwrap();
    (bridge.rebind_draft_document(md.document).unwrap(), bridge.style_store().clone())
}

fn wire(document: Document, styles: &HwpxStyleStore) -> HwpxDocument {
    let bytes =
        HwpxEncoder::encode(&document.validate().unwrap(), styles, &ImageStore::new()).unwrap();
    HwpxDecoder::decode(&bytes).unwrap()
}

fn styled(back: HwpxDocument) -> String {
    let lookup = HwpxStyleLookup::new(&back.style_store, &back.image_store);
    let document = back.document.validate().unwrap();
    // This view has no font-based code inference.
    assert!(!MdEncoder::encode_lossy_with_styles(&document, &lookup).unwrap().0.contains("```"));
    MdEncoder::encode_styled(&document, &lookup).markdown
}

fn synthetic(name: &str, base_code: bool, run_code: &[bool]) -> (Document, HwpxStyleStore) {
    let (mut document, mut styles) = from_markdown("글\n\n```\nseed\n```");
    let ps = &mut document.sections_mut()[0].paragraphs;
    let body = ps[0].runs[0].char_shape_id;
    let code = ps[1].runs[0].char_shape_id;
    assert_eq!(styles.char_font_name(code), Some("D2Coding"));
    assert_eq!(styles.char_font_name(body), Some("한컴바탕"));
    // Same font under a different shape number: compare fonts, not ids.
    let copy = styles.push_char_shape(styles.char_shape(code).unwrap().clone());
    let style_ref = StyleRef::new(styles.style_count());
    styles.push_style(HwpxStyle::new(
        style_ref.get() as u32,
        "PARA",
        name,
        name,
        ps[0].para_shape_id.get() as u32,
        if base_code { code } else { body }.get() as u32,
        0,
        1042,
        0,
    ));
    ps.truncate(1);
    ps[0].style_ref = Some(style_ref);
    ps[0].runs = run_code
        .iter()
        .map(|&is_code| Run::text("글", if is_code { copy } else { body }))
        .collect();
    (document, styles)
}

fn wrap_note(mut document: Document, end: bool) -> Document {
    let ps = &mut document.sections_mut()[0].paragraphs;
    let note = if end { Control::endnote(ps.clone()) } else { Control::footnote(ps.clone()) };
    let (mut host, _) = from_markdown("참조");
    host.sections_mut()[0].paragraphs[0].runs.push(Run::control(note, CharShapeIndex::new(0)));
    host
}

// 이것을 실패시키는 것: 스타일 글꼴 비교 삭제(글꼴만 보는 동작).
#[test]
fn footnote_style_code_font_is_plain_text() {
    let (doc, styles) = synthetic("각주", true, &[true]);
    let out = styled(wire(wrap_note(doc, false), &styles));
    assert_eq!(out, "참조[^1]\n\n[^1]: 글");
}

// 이것을 실패시키는 것: 스타일 글꼴 비교 삭제(글꼴만 보는 동작).
#[test]
fn endnote_style_code_font_is_plain_text() {
    let (doc, styles) = synthetic("미주", true, &[true]);
    let out = styled(wire(wrap_note(doc, true), &styles));
    assert_eq!(out, "참조[^e1]\n\n[^e1]: 글");
}

// 이것을 실패시키는 것: 스타일 글꼴 비교 삭제 또는 글꼴 대신 글자 모양 번호 비교.
#[test]
fn body_style_code_font_is_plain_text() {
    let (doc, styles) = synthetic("본문", true, &[true]);
    assert_eq!(styled(wire(doc, &styles)), "글");
}

// 이것을 실패시키는 것: 정확한 code 역할 분기 삭제.
#[test]
fn markdown_body_code_role_survives_hwpx() {
    let (doc, styles) = from_markdown("```\nlet x = 1;\n```");
    let back = wire(doc, &styles);
    let p = &back.document.sections()[0].paragraphs[0];
    assert_eq!(back.style_store.style_name(p.style_ref.unwrap()), Some("code"));
    assert_eq!(
        back.style_store
            .char_font_name(back.style_store.style_char_shape(p.style_ref.unwrap()).unwrap()),
        Some("D2Coding")
    );
    assert_eq!(styled(back), "```\nlet x = 1;\n```");
}

// 이것을 실패시키는 것: 직접 서식의 글꼴 차이 비교를 같음으로 뒤집기.
#[test]
fn markdown_note_direct_code_font_survives_hwpx() {
    for label in ["1", "e1"] {
        let markdown = format!("참조[^{label}]\n\n[^{label}]:\n    ```\n    let x = 1;\n    ```");
        let (doc, styles) = from_markdown(&markdown);
        let back = wire(doc, &styles);
        let note = back.document.sections()[0].paragraphs[0]
            .runs
            .iter()
            .find_map(|run| match &run.content {
                RunContent::Control(c) => match c.as_ref() {
                    Control::Footnote { paragraphs, .. } | Control::Endnote { paragraphs, .. } => {
                        Some(&paragraphs[0])
                    }
                    _ => None,
                },
                _ => None,
            })
            .unwrap();
        let lookup = &back.style_store;
        assert_ne!(lookup.style_name(note.style_ref.unwrap()), Some("code"));
        assert_eq!(lookup.char_font_name(note.runs[0].char_shape_id), Some("D2Coding"));
        assert_eq!(
            lookup.char_font_name(lookup.style_char_shape(note.style_ref.unwrap()).unwrap()),
            Some("한컴바탕")
        );
        let out = styled(back);
        assert_eq!(out, format!("참조[^{label}]\n\n[^{label}]: ```\n    let x = 1;\n    ```"));
    }
}

// 이것을 실패시키는 것: 직접 서식의 글꼴 차이 비교를 같음으로 뒤집기.
#[test]
fn body_direct_code_font_is_a_block() {
    let (doc, styles) = synthetic("본문", false, &[true, true]);
    assert_eq!(styled(wire(doc, &styles)), "```\n글글\n```");
}

// 이것을 실패시키는 것: 역할 이름 비교를 대소문자 무시로 바꾸기.
#[test]
fn capitalized_code_name_is_not_the_role() {
    let (doc, styles) = synthetic("Code", true, &[true]);
    assert_eq!(styled(wire(doc, &styles)), "글");
}

// 이것을 실패시키는 것: 역할 이름 비교를 부분 일치로 바꾸기.
#[test]
fn code_block_name_is_not_the_role() {
    let (doc, styles) = synthetic("code block", true, &[true]);
    assert_eq!(styled(wire(doc, &styles)), "글");
}

// A template that maps the Markdown code role to another style name, or a
// user style whose own font is a code font, writes plain text: only the
// exact `code` name or direct code-font formatting marks a code block.
// 이것을 실패시키는 것: 스타일 글꼴 비교 삭제(글꼴만 보는 동작).
#[test]
fn renamed_code_role_comes_back_as_plain_text() {
    let (doc, styles) = synthetic("source", true, &[true]);
    assert_eq!(styled(wire(doc, &styles)), "글");
}

// 이것을 실패시키는 것: code 역할이면 코드 글꼴 검사 없이 블록으로 쓰기.
#[test]
fn code_role_still_requires_every_text_run_to_use_code_font() {
    for fonts in [&[false][..], &[true, false][..]] {
        let (doc, styles) = synthetic("code", true, fonts);
        assert_eq!(styled(wire(doc, &styles)), "글".repeat(fonts.len()));
    }
}

// 이것을 실패시키는 것: 스타일 글꼴과 다른 run 하나만 있어도 블록으로 쓰기.
#[test]
fn every_code_run_must_differ_from_the_style_font() {
    let (mut doc, mut styles) = synthetic("본문", true, &[true, true]);
    let mut shape =
        styles.char_shape(doc.sections()[0].paragraphs[0].runs[0].char_shape_id).unwrap().clone();
    // Another recognized code font: only this run differs from the style.
    styles.replace_font("한컴바탕", "Consolas");
    shape.font_ref = styles.char_shape(CharShapeIndex::new(0)).unwrap().font_ref;
    doc.sections_mut()[0].paragraphs[0].runs[0].char_shape_id = styles.push_char_shape(shape);
    assert_eq!(styled(wire(doc, &styles)), "글글");
}
