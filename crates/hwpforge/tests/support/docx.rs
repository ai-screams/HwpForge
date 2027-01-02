//! Small synthetic DOCX packages shared by import contract tests.
use std::io::{Cursor, Write};

pub fn package(body: &str) -> Vec<u8> {
    build_package(body, "", false)
}

/// Adds complete source defaults so only the requested content losses are reported.
#[allow(dead_code)] // The diagnostic inventory also includes this helper but uses raw packages.
pub fn package_with_defaults(body: &str, relationships: &str) -> Vec<u8> {
    build_package(body, relationships, true)
}

fn build_package(body: &str, relationships: &str, defaults: bool) -> Vec<u8> {
    // Explicit source defaults isolate transport diagnostics from formatting fallbacks.
    let content_types = if defaults {
        "<Override PartName='/styles.xml' ContentType='application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml'/>"
    } else {
        ""
    };
    let styles_relation = if defaults {
        "<Relationship Id='styles' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles' Target='styles.xml'/>"
    } else {
        ""
    };
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let document = format!("<w:document xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><w:body>{body}</w:body></w:document>");
    for (name, xml) in [
        ("[Content_Types].xml", "<Types xmlns='http://schemas.openxmlformats.org/package/2006/content-types'><Default Extension='rels' ContentType='application/vnd.openxmlformats-package.relationships+xml'/><Default Extension='xml' ContentType='application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml'/></Types>"),
        ("_rels/.rels", "<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'><Relationship Id='main' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument' Target='body.xml'/></Relationships>"),
        ("body.xml", document.as_str()),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        let xml = if name == "[Content_Types].xml" {
            xml.replace("</Types>", &format!("{content_types}</Types>"))
        } else {
            xml.to_owned()
        };
        zip.write_all(xml.as_bytes()).unwrap();
    }
    if defaults || !relationships.is_empty() {
        zip.start_file("_rels/body.xml.rels", zip::write::SimpleFileOptions::default()).unwrap();
        write!(zip, "<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'>{styles_relation}{relationships}</Relationships>").unwrap();
    }
    if defaults {
        zip.start_file("styles.xml", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all("<w:styles xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii='함초롬바탕' w:hAnsi='함초롬바탕' w:eastAsia='함초롬바탕'/><w:sz w:val='20'/><w:color w:val='000000'/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:before='0' w:after='0' w:line='240' w:lineRule='auto'/><w:ind w:left='0' w:right='0' w:firstLine='0'/></w:pPr></w:pPrDefault></w:docDefaults></w:styles>".as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Adds numbering definitions through a real relationship and content type.
#[allow(dead_code)]
pub fn package_with_numbering(body: &str, numbering: &str) -> Vec<u8> {
    package_with_numbering_and_settings(body, numbering, None)
}

#[allow(dead_code)]
pub fn package_with_numbering_and_settings(
    body: &str,
    numbering: &str,
    settings: Option<&str>,
) -> Vec<u8> {
    use std::io::Read;
    let base = package(body);
    let mut input = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..input.len() {
        let mut file = input.by_index(i).unwrap();
        let mut xml = String::new();
        file.read_to_string(&mut xml).unwrap();
        if file.name().unwrap() == "[Content_Types].xml" {
            xml = xml.replace("</Types>", "<Override PartName='/numbering.xml' ContentType='application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml'/></Types>");
            if settings.is_some() {
                xml = xml.replace("</Types>", "<Override PartName='/options.xml' ContentType='application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml'/></Types>");
            }
        }
        output.start_file(file.name().unwrap(), zip::write::SimpleFileOptions::default()).unwrap();
        output.write_all(xml.as_bytes()).unwrap();
    }
    output.start_file("_rels/body.xml.rels", zip::write::SimpleFileOptions::default()).unwrap();
    let settings_relation = if settings.is_some() {
        "<Relationship Id='options' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings' Target='options.xml'/>"
    } else {
        ""
    };
    write!(output,"<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'><Relationship Id='numbering' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering' Target='numbering.xml'/>{settings_relation}</Relationships>").unwrap();
    if let Some(value) = settings {
        output.start_file("options.xml", zip::write::SimpleFileOptions::default()).unwrap();
        write!(output,"<w:settings xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><w:defaultTabStop w:val='{value}'/></w:settings>").unwrap();
    }
    output.start_file("numbering.xml", zip::write::SimpleFileOptions::default()).unwrap();
    write!(output,"<w:numbering xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'>{numbering}</w:numbering>").unwrap();
    output.finish().unwrap().into_inner()
}

/// A single source-bordered cell with ordinary Word margins.
#[allow(dead_code)]
pub fn border_space_table(size: u32, exact: bool) -> String {
    let borders = ["left", "right", "top", "bottom", "insideH", "insideV"]
        .map(|side| format!("<w:{side} w:val='single' w:sz='{size}'/>"))
        .join("");
    let row = if exact { "<w:trPr><w:trHeight w:val='600' w:hRule='exact'/></w:trPr>" } else { "" };
    format!("<w:tbl><w:tblPr><w:tblBorders>{borders}</w:tblBorders><w:tblCellMar><w:left w:w='108'/><w:right w:w='108'/><w:top w:w='0'/><w:bottom w:w='0'/></w:tblCellMar></w:tblPr><w:tblGrid><w:gridCol w:w='2000'/></w:tblGrid><w:tr>{row}<w:tc><w:p><w:r><w:t>ASCII</w:t></w:r></w:p></w:tc></w:tr></w:tbl>")
}

/// A complete inline picture; dimensions belong to the Wordprocessing drawing.
#[allow(dead_code)]
pub fn inline_picture(id: &str, width: &str, height: &str) -> String {
    format!("<w:drawing xmlns:wp='http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing' xmlns:a='http://schemas.openxmlformats.org/drawingml/2006/main' xmlns:pic='http://schemas.openxmlformats.org/drawingml/2006/picture' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'><wp:inline distT='0' distB='0' distL='0' distR='0'><wp:extent cx='{width}' cy='{height}'/><wp:docPr id='1' name='picture'/><wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri='http://schemas.openxmlformats.org/drawingml/2006/picture'><pic:pic><pic:nvPicPr><pic:cNvPr id='0' name='image'/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed='{id}'/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x='0' y='0'/><a:ext cx='{width}' cy='{height}'/></a:xfrm><a:prstGeom prst='rect'><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing>")
}

/// Rebuilds a generated text package with arbitrary binary image parts.
#[allow(dead_code)]
pub fn package_with_images(
    body: &str,
    relationships: &str,
    images: &[(&str, Option<&str>, &[u8])],
) -> Vec<u8> {
    use std::io::Read;
    let base = package_with_defaults(body, relationships);
    let mut input = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..input.len() {
        let mut file = input.by_index(index).unwrap();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        if file.name().unwrap() == "[Content_Types].xml" {
            let extra: String = images
                .iter()
                .filter_map(|(name, mime, _)| {
                    mime.map(|mime| format!("<Override PartName='/{name}' ContentType='{mime}'/>"))
                })
                .collect();
            bytes = String::from_utf8(bytes)
                .unwrap()
                .replace("</Types>", &format!("{extra}</Types>"))
                .into_bytes();
        }
        output.start_file(file.name().unwrap(), zip::write::SimpleFileOptions::default()).unwrap();
        output.write_all(&bytes).unwrap();
    }
    for (name, _, bytes) in images {
        output
            .start_file(
                *name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
        output.write_all(bytes).unwrap();
    }
    output.finish().unwrap().into_inner()
}

/// Complete ancillary parts with main-document relationship identities.
#[allow(dead_code)]
pub fn package_with_ancillary(body: &str, parts: &[(&str, &str, &str, &str)]) -> Vec<u8> {
    let relations: String = parts.iter().map(|(id, kind, name, _)| format!("<Relationship Id='{id}' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}' Target='{name}'/>")).collect();
    let types: Vec<_> = parts
        .iter()
        .map(|(_, kind, _, _)| {
            format!("application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml")
        })
        .collect();
    let entries: Vec<_> = parts
        .iter()
        .zip(&types)
        .map(|((_, _, name, content), mime)| (*name, Some(mime.as_str()), content.as_bytes()))
        .collect();
    package_with_images(body, &relations, &entries)
}

/// Adds package-root core properties to the same defaulted document fixture.
#[allow(dead_code)]
pub fn package_with_properties(properties: &str) -> Vec<u8> {
    use std::io::Read;
    let base = package_with_defaults("<w:p><w:r><w:t>Body</w:t></w:r></w:p>", "");
    let mut input = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..input.len() {
        let mut file = input.by_index(index).unwrap();
        let mut value = String::new();
        file.read_to_string(&mut value).unwrap();
        match file.name().unwrap().as_ref() {
            "[Content_Types].xml" => value = value.replace("</Types>", "<Override PartName='/docProps/core.xml' ContentType='application/vnd.openxmlformats-package.core-properties+xml'/></Types>"),
            "_rels/.rels" => value = value.replace("</Relationships>", "<Relationship Id='properties' Type='http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties' Target='docProps/core.xml'/></Relationships>"),
            _ => {}
        }
        output.start_file(file.name().unwrap(), zip::write::SimpleFileOptions::default()).unwrap();
        output.write_all(value.as_bytes()).unwrap();
    }
    output.start_file("docProps/core.xml", zip::write::SimpleFileOptions::default()).unwrap();
    output.write_all(properties.as_bytes()).unwrap();
    output.finish().unwrap().into_inner()
}
