#![cfg(feature = "docx")]
use std::io::{Cursor, Write};

// 이것을 실패시키는 것: facade의 DOCX 진입점 변경 또는 미해결 서식·쪽 기본값 경고 누락.
#[test]
fn facade_decodes_text_without_other_codec_features() {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, xml) in [
        ("[Content_Types].xml", "<Types xmlns='http://schemas.openxmlformats.org/package/2006/content-types'><Default Extension='rels' ContentType='application/vnd.openxmlformats-package.relationships+xml'/><Default Extension='xml' ContentType='application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml'/></Types>"),
        ("_rels/.rels", "<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'><Relationship Id='main' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument' Target='body.xml'/></Relationships>"),
        ("body.xml", "<w:document xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><w:body><w:p><w:r><w:t>A</w:t></w:r></w:p></w:body></w:document>"),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(xml.as_bytes()).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    let decoded: hwpforge::docx::DocxDecoded = hwpforge::docx::decode_docx(&bytes).unwrap();
    assert_eq!(decoded.document.sections()[0].paragraphs[0].text_content(), "A");
    assert_eq!(
        decoded
            .warnings
            .iter()
            .map(|w| (w.code(), w.loss(), w.action(), w.count()))
            .collect::<Vec<_>>(),
        [
            ("DOCX_FORMAT_DEFAULTED", "line_spacing", "use_fallback", 1),
            ("DOCX_FORMAT_DEFAULTED", "paragraph_spacing", "use_fallback", 1),
            ("DOCX_FORMAT_DEFAULTED", "indentation", "use_fallback", 1),
            ("DOCX_FORMAT_DEFAULTED", "font_size", "use_fallback", 1),
            ("DOCX_FORMAT_DEFAULTED", "font_family", "use_fallback", 1),
            ("DOCX_FORMAT_DEFAULTED", "text_color", "use_fallback", 1),
            ("DOCX_PAGE_LAYOUT_APPROXIMATED", "page_size", "use_defaults", 1),
            ("DOCX_PAGE_LAYOUT_APPROXIMATED", "page_margins", "use_defaults", 1),
        ]
    );
}

// 이것을 실패시키는 것: facade 오류 재노출 변경, variant 필드 매칭에서 `..` 제거.
// 각 variant의 non_exhaustive 제거는 원본 타입의 compile_fail 계약을 실패시킨다.
#[test]
fn facade_error_variants_allow_forward_compatible_matching() {
    use hwpforge::docx::DocxError;
    fn classify(error: &DocxError) -> &str {
        match error {
            DocxError::MissingPart { part, .. } => part,
            DocxError::AmbiguousPart { part, .. } => part,
            DocxError::OpaquePart { part, .. } => part,
            DocxError::MissingContentType { part, .. } => part,
            DocxError::ContentTypeMismatch { actual, .. } => actual,
            DocxError::UnsupportedEncoding { encoding, .. } => encoding,
            DocxError::Invalid { detail, .. } => detail,
            DocxError::Limit { resource, .. } => resource,
            DocxError::Package { part, .. } => part,
            DocxError::TrackedChange { element, .. } => element,
            _ => "future",
        }
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("unrelated", zip::write::SimpleFileOptions::default()).unwrap();
    zip.write_all(b"x").unwrap();
    let error = hwpforge::docx::decode_docx(&zip.finish().unwrap().into_inner()).unwrap_err();
    assert_eq!(classify(&error), "[Content_Types].xml");
}

#[path = "support/docx.rs"]
mod docx;
#[cfg(feature = "ops-docx")]
#[path = "../../hwpforge-smithy-hwpx/tests/support/xml.rs"]
mod xml;

// 이것을 실패시키는 것: 영문 칸 충돌을 공백에서 분리하지 않고 hAnsi 글꼴로 유지.
#[cfg(feature = "ops-docx")]
#[test]
fn ascii_and_high_ansi_fonts_split_at_spaces() {
    use std::io::Read;
    let bytes = docx::package_with_defaults(
        "<w:p><w:r><w:rPr><w:rFonts w:ascii='Arial' w:hAnsi='Cambria' w:eastAsia='맑은 고딕'/></w:rPr><w:t>Abc é 한</w:t></w:r></w:p>",
        "",
    );
    let output = hwpforge::ops::convert_docx(&bytes).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(&output.bytes)).unwrap();
    let mut header = String::new();
    zip.by_name("Contents/header.xml").unwrap().read_to_string(&mut header).unwrap();
    let header = xml::Element::parse(&header);
    let mut section = String::new();
    zip.by_name("Contents/section0.xml").unwrap().read_to_string(&mut section).unwrap();
    let section = xml::Element::parse(&section);
    let family = |shape: &xml::Element, language: &str, slot: &str| {
        let id = shape.child("hh:fontRef").attr(slot).unwrap();
        header
            .descendants("hh:fontface")
            .into_iter()
            .find(|face| face.attr("lang") == Some(language))
            .unwrap()
            .children
            .iter()
            .find(|font| font.attr("id") == Some(id))
            .unwrap()
            .attr("face")
            .unwrap()
            .to_owned()
    };
    let mut actual = Vec::new();
    for run in section.descendants("hp:run") {
        for text in run.descendants("hp:t") {
            let shape = header
                .descendants("hh:charPr")
                .into_iter()
                .find(|shape| shape.attr("id") == run.attr("charPrIDRef"))
                .unwrap();
            actual.push((
                text.text.clone(),
                family(shape, "LATIN", "latin"),
                family(shape, "HANGUL", "hangul"),
            ));
        }
    }
    assert_eq!(
        actual
            .iter()
            .map(|(text, latin, hangul)| (text.as_str(), latin.as_str(), hangul.as_str()))
            .collect::<Vec<_>>(),
        [
            ("Abc ", "Arial", "맑은 고딕"),
            ("é", "Cambria", "맑은 고딕"),
            (" 한", "Arial", "맑은 고딕")
        ]
    );
    assert!(!output.warnings.iter().any(|warning| matches!(
        warning,
        hwpforge::ops::OpsWarning::Encode(hwpforge::hwpx::EncodeWarning::ContentLost { .. })
    )));
}

// 이것을 실패시키는 것: facade의 그림/store 전달 누락, BinData 접두 중복, 크기·인라인 배치 변경.
#[cfg(feature = "ops-docx")]
#[test]
fn embedded_inline_picture_reaches_hwpx_with_matching_binary_reference() {
    use std::io::Read;
    let png = b"\x89PNG\r\n\x1a\n";
    let drawing = docx::inline_picture("picture", "914400", "457200");
    let bytes = docx::package_with_images(&format!("<w:p><w:r><w:t>A</w:t>{drawing}<w:t>B</w:t></w:r></w:p>"), "<Relationship Id='picture' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/image' Target='photo.png'/>", &[("photo.png", Some("image/png"), png)]);
    let output = hwpforge::ops::convert_docx(&bytes).unwrap();
    assert_eq!((output.sections, output.paragraphs), (1, 1));
    let mut zip = zip::ZipArchive::new(Cursor::new(&output.bytes)).unwrap();
    let mut binary = Vec::new();
    zip.by_name("BinData/image1.png").unwrap().read_to_end(&mut binary).unwrap();
    assert_eq!(binary, png);
    let mut section = String::new();
    zip.by_name("Contents/section0.xml").unwrap().read_to_string(&mut section).unwrap();
    let section = xml::Element::parse(&section);
    let pictures = section.descendants("hp:pic");
    assert_eq!(pictures.len(), 1);
    let pic = pictures[0];
    assert_eq!(pic.child("hp:sz").attr("width"), Some("7200"));
    assert_eq!(pic.child("hp:sz").attr("height"), Some("3600"));
    assert_eq!(pic.child("hp:pos").attr("treatAsChar"), Some("1"));
    let reference = pic.child("hc:img").attr("binaryItemIDRef").unwrap();
    let mut content = String::new();
    zip.by_name("Contents/content.hpf").unwrap().read_to_string(&mut content).unwrap();
    let content = xml::Element::parse(&content);
    let items = content.descendants("opf:item");
    assert!(items.iter().any(|item| item.attr("id") == Some(reference)
        && item.attr("href") == Some("BinData/image1.png")));
    let decoded = hwpforge::docx::decode_docx(&bytes).unwrap();
    let before_document = serde_json::to_value(&decoded.document).unwrap();
    let before_images = decoded.image_store.clone();
    let _again = hwpforge::ops::convert_docx(&bytes).unwrap();
    assert_eq!(serde_json::to_value(&decoded.document).unwrap(), before_document);
    assert_eq!(decoded.image_store, before_images);
}

// 이것을 실패시키는 것: 그림을 빈 text로 바꿔 텍스트 전용 줄 간격·끝 표시 보정에 포함.
#[cfg(feature = "ops-docx")]
#[test]
fn inline_picture_retains_source_spacing_and_end_mark_in_body_and_cells() {
    use std::io::Read;
    let drawing = docx::inline_picture("picture", "914400", "457200");
    let font = "<w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='Cambria'/>";
    let paragraph = |image: &str| {
        format!("<w:p><w:pPr><w:spacing w:line='240' w:lineRule='auto'/><w:rPr>{font}<w:sz w:val='40'/></w:rPr></w:pPr><w:r><w:rPr>{font}<w:sz w:val='22'/></w:rPr><w:t>ASCII</w:t>{image}</w:r></w:p>")
    };
    let image = paragraph(&drawing);
    let text = paragraph("");
    let numbered = image
        .replace("<w:pPr>", "<w:pPr><w:numPr><w:ilvl w:val='0'/><w:numId w:val='7'/></w:numPr>");
    let body = format!(
        "{text}{image}{numbered}<w:tbl><w:tr><w:tc>{text}{image}{numbered}</w:tc></w:tr></w:tbl>"
    );
    let numbering = format!("<w:numbering xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><w:abstractNum w:abstractNumId='0'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/><w:rPr>{font}<w:sz w:val='22'/></w:rPr></w:lvl></w:abstractNum><w:num w:numId='7'><w:abstractNumId w:val='0'/></w:num></w:numbering>");
    let bytes = docx::package_with_images(&body, "<Relationship Id='picture' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/image' Target='photo.png'/><Relationship Id='numbering' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering' Target='numbering.xml'/>", &[("photo.png", Some("image/png"), b"\x89PNG\r\n\x1a\n"), ("numbering.xml", Some("application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"), numbering.as_bytes())]);
    let output = hwpforge::ops::convert_docx(&bytes).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(&output.bytes)).unwrap();
    let mut header = String::new();
    zip.by_name("Contents/header.xml").unwrap().read_to_string(&mut header).unwrap();
    let header = xml::Element::parse(&header);
    let mut section = String::new();
    zip.by_name("Contents/section0.xml").unwrap().read_to_string(&mut section).unwrap();
    let section = xml::Element::parse(&section);
    let relevant: Vec<_> = section
        .descendants("hp:p")
        .into_iter()
        .filter(|p| {
            p.children
                .iter()
                .any(|run| run.children.iter().any(|t| t.name == "hp:t" && t.text == "ASCII"))
        })
        .collect();
    assert_eq!(relevant.len(), 6);
    for (p, expected_spacing, expected_end) in [
        (relevant[0], "87", "1100"),
        (relevant[1], "100", "2000"),
        (relevant[2], "100", "2000"),
        (relevant[3], "87", "1100"),
        (relevant[4], "100", "2000"),
        (relevant[5], "100", "2000"),
    ] {
        let para = header
            .descendants("hh:paraPr")
            .into_iter()
            .find(|pr| pr.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        assert_eq!(
            para.child("hp:switch").child("hp:case").child("hh:lineSpacing").attr("value"),
            Some(expected_spacing)
        );
        let end = header
            .descendants("hh:charPr")
            .into_iter()
            .find(|pr| {
                pr.attr("id")
                    == p.children
                        .iter()
                        .rev()
                        .find(|run| run.name == "hp:run")
                        .unwrap()
                        .attr("charPrIDRef")
            })
            .unwrap();
        assert_eq!(end.attr("height"), Some(expected_end));
    }
    assert_eq!(section.descendants("hp:pic").len(), 4);
}

// 이것을 실패시키는 것: 부속 bridge/encoder 연결 누락, PAGE 캐시 숫자 출력, 빈 해제 누락,
// 부속 문단에 본문 영문 줄 간격/세로 정렬 보정 적용, 원본 registry의 파생 누적.
#[cfg(feature = "ops-docx")]
#[test]
fn default_ancillary_text_page_fields_and_clearing_reach_hwpx_without_body_corrections() {
    use hwpforge::core::{
        control::{Control, InlinePageKind},
        RunContent,
    };
    use std::io::Read;
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let p = "<w:p><w:pPr><w:spacing w:line='276' w:lineRule='auto'/><w:autoSpaceDE w:val='0'/><w:autoSpaceDN w:val='1'/></w:pPr><w:r><w:rPr><w:rFonts w:ascii='Calibri' w:hAnsi='Calibri'/></w:rPr><w:t xml:space='preserve'> A </w:t></w:r><w:fldSimple w:instr='PAGE'><w:r><w:rPr><w:b/><w:sz w:val='28'/></w:rPr><w:t>7</w:t></w:r></w:fldSimple><w:r><w:t xml:space='preserve'> B </w:t></w:r></w:p>";
    let body = format!("<w:p><w:pPr><w:sectPr xmlns:r='{r}'><w:headerReference w:type='default' r:id='h'/><w:footerReference w:type='default' r:id='f'/></w:sectPr></w:pPr><w:r><w:t>본문</w:t></w:r></w:p><w:sectPr xmlns:r='{r}'><w:footerReference w:type='default' r:id='empty'/></w:sectPr>");
    let bytes = docx::package_with_ancillary(
        &body,
        &[
            ("h", "header", "head.xml", &format!("<w:hdr xmlns:w='{w}'>{p}</w:hdr>")),
            ("f", "footer", "foot.xml", &format!("<w:ftr xmlns:w='{w}'>{p}</w:ftr>")),
            ("empty", "footer", "empty.xml", &format!("<w:ftr xmlns:w='{w}'/>")),
        ],
    );
    let d = hwpforge::docx::decode_docx(&bytes).unwrap();
    let bridge = hwpforge::hwpx::HwpxRegistryBridge::from_registry_for_import(
        &d.registry,
        hwpforge::hwpx::HancomStyleSet::default(),
    )
    .unwrap();
    let validated =
        bridge.value.rebind_draft_document(d.document.clone()).unwrap().validate().unwrap();
    let original = validated.clone();
    let original_store = bridge.value.style_store().clone();
    let encoded = hwpforge::hwpx::HwpxEncoder::encode_with_diagnostics(
        &validated,
        bridge.value.style_store(),
        &d.image_store,
        hwpforge::hwpx::EncodeOptions::default(),
    )
    .unwrap();
    let repeated = hwpforge::hwpx::HwpxEncoder::encode_with_diagnostics(
        &validated,
        bridge.value.style_store(),
        &d.image_store,
        hwpforge::hwpx::EncodeOptions::default(),
    )
    .unwrap();
    assert_eq!(encoded.warnings, repeated.warnings);
    assert_eq!(validated, original);
    assert_eq!(bridge.value.style_store(), &original_store);
    let mut first_zip = zip::ZipArchive::new(Cursor::new(&encoded.bytes)).unwrap();
    let mut repeat_zip = zip::ZipArchive::new(Cursor::new(&repeated.bytes)).unwrap();
    for name in ["Contents/header.xml", "Contents/section0.xml", "Contents/section1.xml"] {
        let mut first = String::new();
        let mut second = String::new();
        first_zip.by_name(name).unwrap().read_to_string(&mut first).unwrap();
        repeat_zip.by_name(name).unwrap().read_to_string(&mut second).unwrap();
        let first = xml::Element::parse(&first);
        let second = xml::Element::parse(&second);
        if name == "Contents/header.xml" {
            assert_eq!(first, second);
        } else {
            assert_eq!(first.descendants("hp:header"), second.descendants("hp:header"));
            assert_eq!(first.descendants("hp:footer"), second.descendants("hp:footer"));
        }
    }
    let registry = d.registry.clone();
    let a = hwpforge::ops::convert_docx(&bytes).unwrap();
    let b = hwpforge::ops::convert_docx(&bytes).unwrap();
    assert_eq!((a.sections, a.paragraphs), (2, 2));
    assert_eq!(a.warnings, b.warnings);
    assert_eq!(d.registry, registry);
    let mut za = zip::ZipArchive::new(Cursor::new(&a.bytes)).unwrap();
    let mut zb = zip::ZipArchive::new(Cursor::new(&b.bytes)).unwrap();
    let mut header = String::new();
    za.by_name("Contents/header.xml").unwrap().read_to_string(&mut header).unwrap();
    let header = xml::Element::parse(&header);
    for index in 0..2 {
        let name = format!("Contents/section{index}.xml");
        let mut text = String::new();
        let mut other = String::new();
        za.by_name(&name).unwrap().read_to_string(&mut text).unwrap();
        zb.by_name(&name).unwrap().read_to_string(&mut other).unwrap();
        let section = xml::Element::parse(&text);
        let other = xml::Element::parse(&other);
        assert_eq!(section.descendants("hp:header"), other.descendants("hp:header"));
        assert_eq!(section.descendants("hp:footer"), other.descendants("hp:footer"));
        assert_eq!(section.descendants("hp:startNum")[0].attr("page"), Some("0"));
        for tag in ["hp:header", "hp:footer"] {
            let h = section.descendants(tag);
            assert_eq!(h.len(), 1);
            assert_eq!(h[0].attr("applyPageType"), Some("BOTH"));
            let list = h[0].child("hp:subList");
            assert_eq!(
                list.attr("vertAlign"),
                Some(if tag == "hp:header" { "TOP" } else { "BOTTOM" })
            );
            assert_eq!(list.attr("textHeight"), Some("0"));
            let nums = list.descendants("hp:autoNum");
            if index == 1 && tag == "hp:footer" {
                assert!(nums.is_empty());
                assert_eq!(list.descendants("hp:p").len(), 1);
                continue;
            }
            assert_eq!(nums.len(), 1);
            assert_eq!(nums[0].attr("num"), Some("1"));
            assert_eq!(nums[0].attr("numType"), Some("PAGE"));
            let format = nums[0].child("hp:autoNumFormat");
            for (key, value) in
                [("type", "DIGIT"), ("prefixChar", ""), ("suffixChar", ""), ("userChar", "")]
            {
                assert_eq!(format.attr(key), Some(value));
            }
            let para = list.child("hp:p");
            let ref_id = para.attr("paraPrIDRef").unwrap();
            let shape = header
                .descendants("hh:paraPr")
                .into_iter()
                .find(|p| p.attr("id") == Some(ref_id))
                .unwrap();
            assert_eq!(shape.descendants("hh:lineSpacing")[0].attr("value"), Some("115"));
            assert_eq!(shape.child("hh:autoSpacing").attr("eAsianEng"), Some("0"));
            assert_eq!(shape.child("hh:autoSpacing").attr("eAsianNum"), Some("1"));
            assert_eq!(shape.child("hh:align").attr("vertical"), Some("BASELINE"));
            let control_run =
                para.children.iter().find(|n| !n.descendants("hp:autoNum").is_empty()).unwrap();
            let id = control_run.attr("charPrIDRef").unwrap();
            let cs = header
                .descendants("hh:charPr")
                .into_iter()
                .find(|c| c.attr("id") == Some(id))
                .unwrap();
            assert_eq!(cs.attr("height"), Some("1400"));
            assert_eq!(cs.descendants("hh:bold").len(), 1);
            assert_eq!(
                list.descendants("hp:t").iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
                [" A ", " B "]
            );
        }
    }
    let decoded = hwpforge::hwpx::HwpxDecoder::decode(&a.bytes).unwrap();
    for hf in
        decoded.document.sections()[0].headers.iter().chain(&decoded.document.sections()[0].footers)
    {
        assert_eq!(hf.paragraphs[0].text_content(), " A  B ");
        assert_eq!(hf.paragraphs[0].runs.iter().filter(|r| matches!(&r.content, RunContent::Control(c) if matches!(c.as_ref(), Control::InlinePageNumber { kind: InlinePageKind::CurrentPage }))).count(), 1);
    }
}

// 이것을 실패시키는 것: 부속에서 본문 영문 줄 간격 보정 적용, 일반 끝 표시 치환 누락,
// 부속 문단의 끝 모양/autoSpace 참조를 확정 경로에서 제외.
#[cfg(feature = "ops-docx")]
#[test]
fn latin_spacing_and_end_marks_follow_each_paragraph_container_scope() {
    use hwpforge::core::RunContent;
    use std::io::Read;
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let font = "<w:rFonts w:ascii='Cambria' w:hAnsi='Cambria' w:eastAsia='Cambria'/>";
    for mark in ["", "<w:sz w:val='40'/>"] {
        let end =
            if mark.is_empty() { String::new() } else { format!("<w:rPr>{font}{mark}</w:rPr>") };
        let p = format!("<w:p><w:pPr><w:spacing w:line='240' w:lineRule='auto'/><w:autoSpaceDE w:val='0'/><w:autoSpaceDN w:val='1'/>{end}</w:pPr><w:r><w:rPr>{font}<w:sz w:val='20'/></w:rPr><w:t>Latin</w:t></w:r></w:p>");
        let body = format!("{p}<w:tbl><w:tr><w:tc>{p}</w:tc></w:tr></w:tbl><w:sectPr xmlns:r='{r}'><w:headerReference w:type='default' r:id='h'/><w:footerReference w:type='default' r:id='f'/></w:sectPr>");
        let bytes = docx::package_with_ancillary(
            &body,
            &[
                ("h", "header", "h.xml", &format!("<w:hdr xmlns:w='{w}'>{p}</w:hdr>")),
                ("f", "footer", "f.xml", &format!("<w:ftr xmlns:w='{w}'>{p}</w:ftr>")),
            ],
        );
        let source = hwpforge::docx::decode_docx(&bytes).unwrap();
        let section = &source.document.sections()[0];
        let table = section
            .paragraphs
            .iter()
            .flat_map(|p| &p.runs)
            .find_map(|r| if let RunContent::Table(t) = &r.content { Some(t) } else { None })
            .unwrap();
        for p in [
            &section.paragraphs[0],
            &table.rows[0].cells[0].paragraphs[0],
            &section.headers[0].paragraphs[0],
            &section.footers[0].paragraphs[0],
        ] {
            assert_eq!(p.text_content(), "Latin");
            if mark.is_empty() {
                assert!(p.end_char_shape.is_none());
            } else {
                assert_eq!(
                    source.registry.char_shapes[p.end_char_shape.unwrap().get()].size.as_i32(),
                    2000
                );
            }
        }
        let output = hwpforge::ops::convert_docx(&bytes).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(&output.bytes)).unwrap();
        let mut text = String::new();
        let mut head = String::new();
        zip.by_name("Contents/section0.xml").unwrap().read_to_string(&mut text).unwrap();
        zip.by_name("Contents/header.xml").unwrap().read_to_string(&mut head).unwrap();
        let text = xml::Element::parse(&text);
        let head = xml::Element::parse(&head);
        let body_p = text
            .children
            .iter()
            .find(|p| {
                p.name == "hp:p"
                    && p.children
                        .iter()
                        .filter(|c| c.name == "hp:run")
                        .flat_map(|r| &r.children)
                        .any(|t| t.name == "hp:t" && t.text == "Latin")
            })
            .unwrap();
        let cell_p = text.descendants("hp:tc")[0].child("hp:subList").child("hp:p");
        let header_p = text.descendants("hp:header")[0].child("hp:subList").child("hp:p");
        let footer_p = text.descendants("hp:footer")[0].child("hp:subList").child("hp:p");
        for (p, spacing) in
            [body_p, cell_p, header_p, footer_p].into_iter().zip(["87", "87", "100", "100"])
        {
            let id = p.attr("paraPrIDRef").unwrap();
            let shape = head
                .descendants("hh:paraPr")
                .into_iter()
                .find(|s| s.attr("id") == Some(id))
                .unwrap();
            assert_eq!(shape.descendants("hh:lineSpacing")[0].attr("value"), Some(spacing));
            assert_eq!(shape.child("hh:autoSpacing").attr("eAsianEng"), Some("0"));
            assert_eq!(shape.child("hh:autoSpacing").attr("eAsianNum"), Some("1"));
        }
    }
}

// 이것을 실패시키는 것: 지원 밖 구역 설정을 Core 시작 번호로 연결, decimal 지정도 PAGE를 보류.
#[cfg(feature = "ops-docx")]
#[test]
fn ancillary_section_number_settings_keep_wire_start_zero_and_cached_fallbacks() {
    use std::io::Read;
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let footer = format!("<w:ftr xmlns:w='{w}'><w:p><w:fldSimple w:instr='PAGE'><w:r><w:t>7</w:t></w:r></w:fldSimple></w:p></w:ftr>");
    for (attributes, numbers) in [
        ("", 1),
        ("w:fmt='decimal'", 1),
        ("w:start='7'", 0),
        ("w:fmt='lowerRoman'", 0),
        ("w:chapSep='hyphen'", 0),
    ] {
        let body = format!("<w:sectPr xmlns:r='{r}'><w:footerReference w:type='default' r:id='f'/><w:pgNumType {attributes}/></w:sectPr>");
        let bytes = docx::package_with_ancillary(&body, &[("f", "footer", "f.xml", &footer)]);
        let output = hwpforge::ops::convert_docx(&bytes).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(&output.bytes)).unwrap();
        let mut s = String::new();
        zip.by_name("Contents/section0.xml").unwrap().read_to_string(&mut s).unwrap();
        let s = xml::Element::parse(&s);
        assert_eq!(s.descendants("hp:startNum")[0].attr("page"), Some("0"));
        let footer = s.descendants("hp:footer");
        assert_eq!(footer[0].descendants("hp:autoNum").len(), numbers);
        let saved: String = footer[0].descendants("hp:t").iter().map(|e| e.text.as_str()).collect();
        assert_eq!(saved, if numbers == 0 { "7" } else { "" });
        let losses: Vec<_> = output
            .warnings
            .iter()
            .filter_map(|w| {
                if let hwpforge::ops::OpsWarning::Docx(w) = w {
                    Some((w.loss(), w.count()))
                } else {
                    None
                }
            })
            .collect();
        assert!(losses.contains(&("page_property", 1)));
        assert_eq!(
            losses
                .iter()
                .find(|(loss, _)| *loss == "field_function")
                .map(|(_, count)| *count)
                .unwrap_or(0),
            u64::from(numbers == 0)
        );
    }
}

// 이것을 실패시키는 것: 폭 값을 출력 글자 모양에서 누락, 서로 다른 폭 모양 합치기, 지원 속성 손실 경고 유지 또는 잔여 경고 삭제, 커닝의 k > 0 가드 제거.
#[cfg(feature = "ops-docx")]
#[test]
fn character_width_formatting_reaches_hwpx_and_reduces_only_supported_losses() {
    use std::io::Read;
    let bytes = docx::package_with_defaults(
        "<w:p><w:r><w:rPr><w:w w:val='50'/><w:spacing w:val='20'/><w:kern w:val='20'/><w:caps/></w:rPr><w:t>WIDTH-NARROW AV To</w:t></w:r><w:r><w:rPr><w:sz w:val='22'/><w:w w:val='150'/><w:spacing w:val='-10'/><w:kern w:val='24'/><w:smallCaps/></w:rPr><w:t>WIDTH-WIDE AV To</w:t></w:r><w:r><w:rPr><w:sz w:val='40'/><w:spacing w:val='-10'/><w:kern w:val='0'/></w:rPr><w:t>WIDTH-ROUND AV To</w:t></w:r></w:p>",
        "",
    );
    let output = hwpforge::ops::convert_docx(&bytes).unwrap();
    let source = hwpforge::docx::decode_docx(&bytes).unwrap();
    assert_eq!(
        source
            .warnings
            .iter()
            .map(|w| (w.code(), w.loss(), w.action(), w.count()))
            .collect::<Vec<_>>(),
        [
            ("DOCX_UNSUPPORTED_ATTRIBUTE", "character_effect", "ignore", 2),
            ("DOCX_PAGE_LAYOUT_APPROXIMATED", "page_size", "use_defaults", 1),
            ("DOCX_PAGE_LAYOUT_APPROXIMATED", "page_margins", "use_defaults", 1)
        ]
    );
    let mut zip = zip::ZipArchive::new(Cursor::new(&output.bytes)).unwrap();
    let mut header = String::new();
    zip.by_name("Contents/header.xml").unwrap().read_to_string(&mut header).unwrap();
    let header = xml::Element::parse(&header);
    let mut section = String::new();
    zip.by_name("Contents/section0.xml").unwrap().read_to_string(&mut section).unwrap();
    let section = xml::Element::parse(&section);
    let runs: Vec<_> = section
        .descendants("hp:run")
        .into_iter()
        .filter(|r| r.children.iter().any(|c| c.name == "hp:t"))
        .collect();
    assert_eq!(runs.len(), 3);
    for (run, (text, height, ratio, spacing, kern)) in runs.iter().zip([
        ("WIDTH-NARROW AV To", "1000", "50", "10", "1"),
        ("WIDTH-WIDE AV To", "1100", "150", "-5", "0"),
        ("WIDTH-ROUND AV To", "2000", "100", "-3", "0"),
    ]) {
        assert_eq!(run.child("hp:t").text, text);
        let id = run.attr("charPrIDRef").unwrap();
        let shape =
            header.descendants("hh:charPr").into_iter().find(|s| s.attr("id") == Some(id)).unwrap();
        assert_eq!(shape.attr("height"), Some(height));
        assert_eq!(shape.attr("useKerning"), Some(kern));
        for language in ["hangul", "latin", "hanja", "japanese", "other", "symbol", "user"] {
            assert_eq!(shape.child("hh:ratio").attr(language), Some(ratio));
            assert_eq!(shape.child("hh:spacing").attr(language), Some(spacing));
        }
    }
}

// 이것을 실패시키는 것: DOCX metadata 연결 누락, HWPX 투영 시 제목·작성자 누락, XML 이스케이프 손상.
#[cfg(feature = "ops-docx")]
#[test]
fn document_properties_reach_content_hpf() {
    use std::io::Read;
    for (title, author, expected_title, expected_author) in [
        (" A&amp;B<![CDATA[ <C>]]>&#xAC00; ", " Name&#32;X ", Some("A&B <C>가"), Some("Name X")),
        (" &#32;<![CDATA[ ]]>", "  ", None, None),
    ] {
        let source = format!("<c:coreProperties xmlns:c='http://schemas.openxmlformats.org/package/2006/metadata/core-properties' xmlns:other='http://purl.org/dc/elements/1.1/'><other:title>{title}</other:title><other:creator>{author}</other:creator></c:coreProperties>");
        let bytes = docx::package_with_properties(&source);
        let decoded = hwpforge::docx::decode_docx(&bytes).unwrap();
        assert_eq!(decoded.document.metadata().title.as_deref(), expected_title);
        assert_eq!(decoded.document.metadata().author.as_deref(), expected_author);
        let output = hwpforge::ops::convert_docx(&bytes).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(&output.bytes)).unwrap();
        let mut wire = String::new();
        archive.by_name("Contents/content.hpf").unwrap().read_to_string(&mut wire).unwrap();
        let tree = xml::Element::parse(&wire);
        assert_eq!(tree.descendants("opf:title")[0].text, expected_title.unwrap_or(""));
        let creator = tree
            .descendants("opf:meta")
            .into_iter()
            .find(|e| e.attr("name") == Some("creator"))
            .unwrap();
        assert_eq!(creator.text, expected_author.unwrap_or(""));
        let restored = hwpforge::hwpx::HwpxDecoder::decode(&output.bytes).unwrap();
        assert_eq!(restored.document.metadata(), decoded.document.metadata());
    }
}
