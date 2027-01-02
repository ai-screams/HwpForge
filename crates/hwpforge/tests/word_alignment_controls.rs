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

#[path = "../../hwpforge-smithy-hwpx/tests/support/package.rs"]
mod package;

// 이것을 실패시키는 것: 예제 settings 생략 또는 기본 탭을 1000으로 변경.
#[test]
fn alignment_controls_package_declares_its_default_tab() {
    let bytes = controls::document();
    let settings = xml::Element::parse(&package::part(&bytes, "options.xml"));
    assert_eq!(settings.child("w:defaultTabStop").attr("w:val"), Some("720"));
    let rels = xml::Element::parse(&package::part(&bytes, "_rels/body.xml.rels"));
    let rel = rels.children.iter().find(|r| r.attr("Id") == Some("options")).unwrap();
    assert_eq!(rel.attr("Target"), Some("options.xml"));
    assert_eq!(
        rel.attr("Type"),
        Some("http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings")
    );
    let types = xml::Element::parse(&package::part(&bytes, "[Content_Types].xml"));
    let part = types.children.iter().find(|r| r.attr("PartName") == Some("/options.xml")).unwrap();
    assert_eq!(
        part.attr("ContentType"),
        Some("application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml")
    );
}

// 이것을 실패시키는 것: 넘침 측정 제외, 정의 전체의 칸 확대, 구간 시작값 복사,
// autoIndent·intent 투영을 원래 칸으로 고정하거나 예제의 원본 번호 크기를 변경.
#[cfg(feature = "ops-docx")]
#[test]
fn alignment_controls_overflow_keeps_neighbors_and_vertical_metrics() {
    use std::collections::BTreeMap;
    let out = hwpforge::ops::convert_docx(&controls::document()).unwrap();
    let h = xml::Element::parse(&package::part(&out.bytes, "Contents/header.xml"));
    let s = xml::Element::parse(&package::section_xml(&out.bytes));
    let ps = s.descendants("hp:p");
    assert_eq!(ps.len(), 29);
    let definitions = h.descendants("hh:numbering");
    assert_eq!(definitions.len(), 13);
    let mut values = Vec::new();
    let mut counts = BTreeMap::new();
    for (index, p) in ps.iter().enumerate() {
        let shape = h
            .descendants("hh:paraPr")
            .into_iter()
            .find(|n| n.attr("id") == p.attr("paraPrIDRef"))
            .unwrap();
        let heading = shape.child("hh:heading");
        if heading.attr("type") != Some("NUMBER") {
            continue;
        }
        let definition =
            definitions.iter().find(|n| n.attr("id") == heading.attr("idRef")).unwrap();
        let head = definition.descendants("hh:paraHead")[0];
        let value = counts
            .entry(heading.attr("idRef").unwrap())
            .or_insert_with(|| head.attr("start").unwrap().parse::<u32>().unwrap());
        values.push(*value);
        *value += 1;
        if !(7..=10).contains(&index) {
            continue;
        }
        let overflow = index >= 9;
        assert_eq!(
            heading.attr("idRef"),
            Some(match index {
                9 => "13",
                10 => "7",
                _ => "6",
            })
        );
        assert_eq!(head.attr("start"), Some(if overflow { "10" } else { "8" }));
        assert_eq!(definition.attr("start"), Some(if overflow { "10" } else { "8" }));
        for (attr, value) in [
            ("align", "LEFT"),
            ("useInstWidth", "0"),
            ("textOffsetType", "PERCENT"),
            ("textOffset", "0"),
            ("widthAdjust", if overflow { "3800" } else { "200" }),
            ("autoIndent", if overflow { "0" } else { "1" }),
        ] {
            assert_eq!(head.attr(attr), Some(value), "p[{index}]/{attr}");
        }
        let character = h
            .descendants("hh:charPr")
            .into_iter()
            .find(|c| c.attr("id") == head.attr("charPrIDRef"))
            .unwrap();
        assert_eq!(character.attr("height"), Some("1600"));
        assert_eq!(character.child("hh:relSz").attr("latin"), Some("100"));
        assert_eq!(character.child("hh:offset").attr("latin"), Some("0"));
        assert_eq!(shape.child("hh:align").attr("vertical"), Some("BASELINE"));
        for (branch, left, intent, prev) in [
            ("hp:case", "1800", if overflow { "-1800" } else { "0" }, "370"),
            ("hp:default", "3600", if overflow { "-3600" } else { "0" }, "740"),
        ] {
            let b = shape.child("hp:switch").child(branch);
            assert_eq!(b.child("hh:lineSpacing").attr("value"), Some("87"));
            let margin = b.child("hh:margin");
            for (name, value) in [("hc:left", left), ("hc:intent", intent), ("hc:prev", prev)] {
                assert_eq!(
                    margin.child(name).attr("value"),
                    Some(value),
                    "p[{index}]/{branch}/{name}"
                );
            }
        }
    }
    assert_eq!(values, [1, 1, 1, 2, 1, 8, 9, 10, 10, 1, 1, 1, 2, 3, 4, 5, 6, 1]);
    assert!(!out.warnings.iter().any(
        |w| matches!(w, hwpforge::ops::OpsWarning::Docx(w) if w.loss() == "list_marker_overflow")
    ));
}
