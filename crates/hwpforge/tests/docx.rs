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
