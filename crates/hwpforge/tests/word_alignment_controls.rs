#[path = "../examples/word_alignment_controls.rs"]
mod controls;
#[path = "../../hwpforge-smithy-hwpx/tests/support/xml.rs"]
mod xml;

// 이것을 실패시키는 것: 최초 override 삭제, 계속 문단을 별도 num으로 분리,
// start8을1로 변경, lvl에 크기 추가, sectPr 삭제 또는 왼쪽 여백 변경.
#[test]
fn alignment_controls_define_number_instances_and_page_geometry() {
    let numbering =
        xml::Element::parse(&format!("<w:numbering>{}</w:numbering>", controls::numbering()));
    let abstract_nums = numbering.descendants("w:abstractNum");
    assert_eq!(abstract_nums.len(), 1);
    let a = abstract_nums[0];
    assert_eq!(a.attr("w:abstractNumId"), Some("0"));
    assert_eq!(a.child("w:multiLevelType").attr("w:val"), Some("singleLevel"));
    let level = a.child("w:lvl");
    assert_eq!(level.attr("w:ilvl"), Some("0"));
    for (name, value) in
        [("w:start", "1"), ("w:numFmt", "decimal"), ("w:lvlText", "%1."), ("w:lvlJc", "left")]
    {
        assert_eq!(level.child(name).attr("w:val"), Some(value));
    }
    assert!(level.descendants("w:rPr").is_empty());
    assert_eq!(level.child("w:pPr").child("w:ind").attr("w:left"), Some("720"));
    assert_eq!(level.child("w:pPr").child("w:ind").attr("w:hanging"), Some("360"));
    let nums = numbering.descendants("w:num");
    assert_eq!(nums.len(), 10);
    for (n, (id, start)) in nums.iter().zip([
        ("1", "1"),
        ("2", "1"),
        ("3", "1"),
        ("4", "1"),
        ("5", "8"),
        ("6", "10"),
        ("7", "1"),
        ("8", "1"),
        ("9", "1"),
        ("11", "1"),
    ]) {
        assert_eq!(n.attr("w:numId"), Some(id));
        assert_eq!(n.child("w:abstractNumId").attr("w:val"), Some("0"));
        let o = n.child("w:lvlOverride");
        assert_eq!(o.attr("w:ilvl"), Some("0"));
        assert_eq!(o.child("w:startOverride").attr("w:val"), Some(start));
    }
    let body = xml::Element::parse(&format!("<w:body>{}</w:body>", controls::body()));
    let paragraphs = body.descendants("w:p");
    assert_eq!(paragraphs.len(), 29);
    let ids: Vec<_> = paragraphs
        .iter()
        .map(|p| p.descendants("w:numId").first().and_then(|id| id.attr("w:val")))
        .collect();
    assert_eq!(
        ids,
        [
            None,
            Some("1"),
            None,
            Some("2"),
            Some("3"),
            Some("3"),
            Some("4"),
            Some("5"),
            Some("5"),
            Some("5"),
            Some("6"),
            None,
            None,
            Some("7"),
            Some("8"),
            None,
            None,
            None,
            None,
            Some("9"),
            Some("9"),
            Some("9"),
            Some("9"),
            Some("9"),
            Some("9"),
            Some("11"),
            None,
            None,
            None
        ]
    );
    assert_eq!(paragraphs[27].child("w:r").child("w:t").text, "Refé");
    assert_eq!(paragraphs[28].child("w:r").child("w:t").text, "ÀÖØöøÿ");
    for p in &paragraphs[27..] {
        for props in [p.child("w:pPr").child("w:rPr"), p.child("w:r").child("w:rPr")] {
            assert_eq!(props.child("w:sz").attr("w:val"), Some("22"));
            assert_eq!(props.child("w:rFonts").attr("w:ascii"), Some("Cambria"));
            assert_eq!(props.child("w:rFonts").attr("w:hAnsi"), Some("Cambria"));
        }
        assert_eq!(p.child("w:pPr").child("w:spacing").attr("w:line"), Some("360"));
    }
    assert_eq!(body.descendants("w:sectPr").len(), 1);
    assert_eq!(body.children.last().unwrap().name, "w:sectPr");
    let section = body.child("w:sectPr");
    assert_eq!(section.child_names(), ["w:pgSz", "w:pgMar"]);
    for (attr, value) in [("w:w", "11906"), ("w:h", "16838")] {
        assert_eq!(section.child("w:pgSz").attr(attr), Some(value));
    }
    for (attr, value) in [
        ("w:top", "1701"),
        ("w:right", "1440"),
        ("w:bottom", "1440"),
        ("w:left", "1440"),
        ("w:header", "851"),
        ("w:footer", "992"),
        ("w:gutter", "0"),
    ] {
        assert_eq!(section.child("w:pgMar").attr(attr), Some(value));
    }
}
