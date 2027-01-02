//! Reproducible source documents for measured paragraph and number alignment boundaries.
#[path = "../tests/support/docx.rs"]
mod docx;

fn paragraph(
    font: &str,
    body: u32,
    mark: u32,
    line: u32,
    number: Option<u32>,
    text: &str,
) -> String {
    let number = number
        .map(|id| format!("<w:numPr><w:ilvl w:val='0'/><w:numId w:val='{id}'/></w:numPr>"))
        .unwrap_or_default();
    format!("<w:p><w:pPr>{number}<w:spacing w:before='0' w:after='0' w:line='{line}' w:lineRule='auto'/><w:rPr><w:rFonts w:ascii='{font}' w:hAnsi='{font}' w:eastAsia='{font}'/><w:sz w:val='{mark}'/></w:rPr></w:pPr><w:r><w:rPr><w:rFonts w:ascii='{font}' w:hAnsi='{font}' w:eastAsia='{font}'/><w:sz w:val='{body}'/></w:rPr><w:t>{text}</w:t></w:r></w:p>")
}
fn definition(id: u32, start: u32) -> String {
    format!("<w:num w:numId='{id}'><w:abstractNumId w:val='0'/><w:lvlOverride w:ilvl='0'><w:startOverride w:val='{start}'/></w:lvlOverride></w:num>")
}
pub(crate) fn body() -> String {
    let mut body = String::new();
    for font in ["Cambria", "Calibri"] {
        body += &paragraph(font, 22, 22, 259, None, "Word 259 over 240");
        body += &paragraph(
            font,
            22,
            22,
            259,
            Some(if font == "Cambria" { 1 } else { 2 }),
            "Body-size number",
        );
    }
    body += &paragraph("Calibri", 22, 32, 360, Some(3), "Box number");
    body += &paragraph("Calibri", 22, 22, 360, Some(3), "Body-size number after box");
    body += &paragraph("Cambria", 22, 32, 240, Some(4), "Compressed marker");
    for _ in 0..3 {
        body += &paragraph("Cambria", 22, 32, 240, Some(5), "Conservative digit upper bound");
    }
    body += &paragraph("Cambria", 22, 32, 240, Some(6), "Two-digit source comparison");
    body += &paragraph("Calibri", 40, 40, 240, None, "Original single spacing");
    body += &paragraph("Cambria", 4, 4, 360, None, "Small residual");
    body += &paragraph("Cambria", 22, 24, 259, Some(7), "Marker between body and natural height");
    body += &paragraph("Cambria", 22, 2, 259, Some(8), "Unrepresentable marker offset");
    for text in ["Leading break", "Consecutive breaks", "Trailing break", "Whitespace line"] {
        let content = match text {
            "Leading break" => "<w:br/><w:t>A</w:t>",
            "Consecutive breaks" => "<w:t>A</w:t><w:br/><w:br/><w:t>B</w:t>",
            "Trailing break" => "<w:t>A</w:t><w:br/>",
            _ => "<w:t>A</w:t><w:br/><w:t xml:space='preserve'> </w:t><w:br/><w:t>B</w:t>",
        };
        body += &paragraph("Cambria", 22, 22, 360, None, text)
            .replace(&format!("<w:t>{text}</w:t>"), content);
    }
    for (id, count) in [(9, 6), (11, 1)] {
        for _ in 0..count {
            body += &paragraph("Cambria", 22, 32, 240, Some(id), "Continue and restart");
        }
    }
    body += &paragraph("Cambria", 22, 22, 360, None, "Selected ASCII");
    body += &paragraph("Cambria", 22, 22, 360, None, "Refé");
    body += &paragraph("Cambria", 22, 22, 360, None, "ÀÖØöøÿ");
    body += "<w:sectPr><w:pgSz w:w='11906' w:h='16838'/><w:pgMar w:top='1701' w:right='1440' w:bottom='1440' w:left='1440' w:header='851' w:footer='992' w:gutter='0'/></w:sectPr>";
    body
}
pub(crate) fn numbering() -> String {
    // Marker size inherits each paragraph mark, including adjacent items of different sizes.
    let mut definitions = "<w:abstractNum w:abstractNumId='0'><w:multiLevelType w:val='singleLevel'/><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/><w:lvlJc w:val='left'/><w:pPr><w:ind w:left='720' w:hanging='360'/></w:pPr></w:lvl></w:abstractNum>".to_owned();
    for (id, start) in
        [(1, 1), (2, 1), (3, 1), (4, 1), (5, 8), (6, 10), (7, 1), (8, 1), (9, 1), (11, 1)]
    {
        definitions += &definition(id, start);
    }
    definitions
}
pub(crate) fn document() -> Vec<u8> {
    docx::package_with_numbering_and_settings(&body(), &numbering(), Some("720"))
}
// 이것을 실패시키는 것: 무인자 실행에서도 출력 경로를 필수로 요구.
#[allow(dead_code)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let output =
        std::env::args_os().nth(1).unwrap_or_else(|| "word-alignment-controls.docx".into());
    std::fs::write(output, document())?;
    Ok(())
}
