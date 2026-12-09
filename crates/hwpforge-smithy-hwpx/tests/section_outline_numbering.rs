#[path = "support/encoding.rs"]
mod encoding;
#[path = "support/package.rs"]
mod package;
#[path = "support/xml.rs"]
mod xml;

use hwpforge_core::{
    Document, Draft, ImageStore, NumberingDef, PageSettings, Paragraph, Run, Section,
};
use hwpforge_foundation::{CharShapeIndex, NumberingIndex, ParaShapeIndex};
use hwpforge_smithy_hwpx::{HwpxEncoder, HwpxError, HwpxStyleStore};

fn input(
    selections: &[Option<NumberingIndex>],
    definitions: usize,
) -> (Document<Draft>, HwpxStyleStore) {
    let mut store = encoding::minimal_store();
    for _ in 0..definitions {
        store.push_numbering(NumberingDef::default_outline());
    }
    let mut document = Document::new();
    for &selection in selections {
        let mut section = Section::with_paragraphs(
            ["start", "delete", "survive"]
                .map(|text| {
                    Paragraph::with_runs(
                        vec![Run::text(text, CharShapeIndex::new(0))],
                        ParaShapeIndex::new(0),
                    )
                })
                .to_vec(),
            PageSettings::a4(),
        );
        section.outline_numbering = selection;
        document.add_section(section);
    }
    (document, store)
}
fn encode(selections: &[Option<NumberingIndex>], definitions: usize) -> Result<Vec<u8>, HwpxError> {
    let (document, store) = input(selections, definitions);
    HwpxEncoder::encode(&document.validate().unwrap(), &store, &ImageStore::new())
}
fn selection(bytes: &[u8], section: usize) -> String {
    let tree =
        xml::Element::parse(&package::part(bytes, &format!("Contents/section{section}.xml")));
    tree.find("hp:secPr").attr("outlineShapeIDRef").unwrap().to_owned()
}

// 이것을 실패시키는 것: 구역 선택 대신 1 출력, 위치에 1 더하기 누락, None을 첫 정의로 출력.
#[test]
fn section_outline_selection_emits_each_selection() {
    let bytes =
        encode(&[Some(NumberingIndex::new(1)), None, Some(NumberingIndex::new(0))], 2).unwrap();
    for (index, expected) in ["2", "0", "1"].into_iter().enumerate() {
        assert_eq!(selection(&bytes, index), expected);
    }
}

// 이것을 실패시키는 것: 범위 검사 삭제, 빈 저장소의 내보내는 정의 수를 0 또는 2로 판단.
#[test]
fn section_outline_selection_checks_emitted_numbering_count() {
    assert!(matches!(
        encode(&[Some(NumberingIndex::new(5))], 2),
        Err(HwpxError::IndexOutOfBounds { kind: "numbering definition", index: 5, max: 2 })
    ));
    for (value, expected) in [(None, "0"), (Some(NumberingIndex::new(0)), "1")] {
        let bytes = encode(&[value], 0).unwrap();
        assert_eq!(selection(&bytes, 0), expected);
        let header = xml::Element::parse(&package::part(&bytes, "Contents/header.xml"));
        assert_eq!(header.descendants("hh:numbering").len(), 1);
    }
    assert!(matches!(
        encode(&[Some(NumberingIndex::new(1))], 0),
        Err(HwpxError::IndexOutOfBounds { kind: "numbering definition", index: 1, max: 1 })
    ));
}

// 이것을 실패시키는 것: 위치 변환 누락, 0 선택 버림, 범위 밖 선택 수용, 원본의 빈 정의에 기본 정의 합성.
#[test]
fn section_outline_selection_reads_original_definition_bounds() {
    use hwpforge_smithy_hwpx::{DecodeWarning, HwpxDecoder};
    let bytes = encode(&[Some(NumberingIndex::new(0)), Some(NumberingIndex::new(0))], 2).unwrap();
    for (wire, expected, warnings) in [
        ("0", None, 0),
        ("1", Some(NumberingIndex::new(0)), 0),
        ("2", Some(NumberingIndex::new(1)), 0),
        ("3", Some(NumberingIndex::new(0)), 1),
    ] {
        let input = package::splice_part(
            &bytes,
            "Contents/section1.xml",
            "outlineShapeIDRef=\"1\"",
            &format!("outlineShapeIDRef=\"{wire}\""),
        );
        let decoded = HwpxDecoder::decode(&input).unwrap();
        assert_eq!(decoded.document.sections()[1].outline_numbering, expected, "{wire}");
        assert_eq!(decoded.warnings.iter().filter(|w| matches!(w, DecodeWarning::ContentLost { kind, .. } if kind == "secPr.outlineShapeIDRef")).count(), warnings, "{wire}");
        if warnings == 0 {
            let output = HwpxEncoder::encode(
                &decoded.document.validate().unwrap(),
                &decoded.style_store,
                &decoded.image_store,
            )
            .unwrap();
            assert_eq!(selection(&output, 1), wire);
        }
    }
    for wire in ["invalid", "4294967296"] {
        let input = package::splice_part(
            &bytes,
            "Contents/section1.xml",
            "outlineShapeIDRef=\"1\"",
            &format!("outlineShapeIDRef=\"{wire}\""),
        );
        assert!(HwpxDecoder::decode(&input).is_err());
    }
    let header = package::part(&bytes, "Contents/header.xml");
    let start = header.find("<hh:numberings ").unwrap();
    let end = header.find("</hh:numberings>").unwrap() + "</hh:numberings>".len();
    let input = package::splice_part(
        &bytes,
        "Contents/header.xml",
        &header[start..end],
        "<hh:numberings itemCnt='0'/>",
    );
    let decoded = HwpxDecoder::decode(&input).unwrap();
    assert_eq!(decoded.warnings.iter().filter(|w| matches!(w, DecodeWarning::ContentLost { kind, .. } if kind == "secPr.outlineShapeIDRef")).count(), 2);
    assert!(decoded
        .document
        .sections()
        .iter()
        .all(|s| s.outline_numbering == Some(NumberingIndex::new(0))));
}

// 이것을 실패시키는 것: 여럿 중 첫 secPr을 소유로 채택, 첫 문단 조건 생략.
// 바탕쪽 선택을 본문에 반영하는 변이는 outline_masterpage_and_header_have_no_evidence가 맡는다.
#[test]
fn section_outline_selection_requires_own_first_paragraph_property() {
    use hwpforge_core::{
        section::MasterPage,
        table::{Table, TableCell, TableRow},
    };
    use hwpforge_foundation::{ApplyPageType, HwpUnit};
    use hwpforge_smithy_hwpx::{DecodeWarning, HwpxDecoder};
    for case in [
        "same-run-first",
        "same-run-last",
        "other-run-first",
        "other-run-last",
        "cell",
        "second-paragraph",
        "master",
    ] {
        let (mut document, store) = input(&[Some(NumberingIndex::new(0))], 2);
        let cell = Paragraph::with_runs(
            vec![Run::text("cell", CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        );
        if case == "cell" {
            document.sections_mut()[0].paragraphs.push(Paragraph::with_runs(
                vec![Run::table(
                    Table::new(vec![TableRow::new(vec![TableCell::new(
                        vec![cell],
                        HwpUnit::new(8000).unwrap(),
                    )])]),
                    CharShapeIndex::new(0),
                )],
                ParaShapeIndex::new(0),
            ));
        } else if case == "master" {
            document.sections_mut()[0].master_pages =
                Some(vec![MasterPage::new(ApplyPageType::Both, vec![cell])]);
        }
        let bytes =
            HwpxEncoder::encode(&document.validate().unwrap(), &store, &ImageStore::new()).unwrap();
        let source = package::part(&bytes, "Contents/section0.xml");
        let start = source.find("<hp:secPr ").unwrap();
        let end = source.find("</hp:secPr>").unwrap() + "</hp:secPr>".len();
        let property = &source[start..end];
        let selected = property.replace("outlineShapeIDRef=\"1\"", "outlineShapeIDRef=\"2\"");
        let bytes = match case {
            "same-run-first" => package::splice(&bytes, property, &format!("{selected}{property}")),
            "same-run-last" => package::splice(&bytes, property, &format!("{property}{selected}")),
            "other-run-first" => package::splice(
                &bytes,
                property,
                &format!("{selected}</hp:run><hp:run charPrIDRef='0'>{property}"),
            ),
            "other-run-last" => package::splice(
                &bytes,
                property,
                &format!("{property}</hp:run><hp:run charPrIDRef='0'>{selected}"),
            ),
            "cell" => package::splice(
                &bytes,
                "<hp:t>cell</hp:t>",
                &format!("{selected}<hp:t>cell</hp:t>"),
            ),
            "master" => package::splice_part(
                &bytes,
                "Contents/masterpage0.xml",
                "<hp:t>cell</hp:t>",
                &format!("{selected}<hp:t>cell</hp:t>"),
            ),
            "second-paragraph" => {
                let bytes = package::splice(&bytes, property, "");
                package::splice(
                    &bytes,
                    "<hp:t>delete</hp:t>",
                    &format!("{selected}<hp:t>delete</hp:t>"),
                )
            }
            _ => unreachable!(),
        };
        let decoded = HwpxDecoder::decode(&bytes).unwrap();
        assert_eq!(
            decoded.document.sections()[0].outline_numbering,
            Some(NumberingIndex::new(0)),
            "{case}"
        );
        assert_eq!(decoded.warnings.iter().filter(|w| matches!(w, DecodeWarning::ContentLost { kind, .. } if kind == "secPr.outlineShapeIDRef")).count(), 1, "{case}");
    }
}

// 이것을 실패시키는 것: 소유가 아닌 요소의 양수 원본 범위 검사 생략.
#[test]
fn section_outline_selection_validates_nonowner_before_ownership() {
    use hwpforge_core::{
        section::MasterPage,
        table::{Table, TableCell, TableRow},
    };
    use hwpforge_foundation::{ApplyPageType, HwpUnit};
    use hwpforge_smithy_hwpx::{
        DecodeWarning, HwpxDecoder, HwpxStructuralEditor, ParagraphLocator,
    };
    for master in [false, true] {
        let (mut document, store) = input(&[None], 0);
        let cell = Paragraph::with_runs(
            vec![Run::text("cell", CharShapeIndex::new(0))],
            ParaShapeIndex::new(0),
        );
        if master {
            document.sections_mut()[0].master_pages =
                Some(vec![MasterPage::new(ApplyPageType::Both, vec![cell])]);
        } else {
            document.sections_mut()[0].paragraphs.push(Paragraph::with_runs(
                vec![Run::table(
                    Table::new(vec![TableRow::new(vec![TableCell::new(
                        vec![cell],
                        HwpUnit::new(8000).unwrap(),
                    )])]),
                    CharShapeIndex::new(0),
                )],
                ParaShapeIndex::new(0),
            ));
        }
        let bytes =
            HwpxEncoder::encode(&document.validate().unwrap(), &store, &ImageStore::new()).unwrap();
        let header = package::part(&bytes, "Contents/header.xml");
        let start = header.find("<hh:numberings ").unwrap();
        let end = header.find("</hh:numberings>").unwrap() + "</hh:numberings>".len();
        let bytes = package::splice_part(
            &bytes,
            "Contents/header.xml",
            &header[start..end],
            "<hh:numberings itemCnt='0'/>",
        );
        let bytes = package::splice_part(
            &bytes,
            if master { "Contents/masterpage0.xml" } else { "Contents/section0.xml" },
            "<hp:t>cell</hp:t>",
            "<hp:secPr outlineShapeIDRef='1'/><hp:t>cell</hp:t>",
        );
        let decoded = HwpxDecoder::decode(&bytes).unwrap();
        assert_eq!(
            decoded.document.sections()[0].outline_numbering,
            if master { None } else { Some(NumberingIndex::new(0)) }
        );
        assert_eq!(decoded.warnings.iter().filter(|w| matches!(w, DecodeWarning::ContentLost { kind, .. } if kind == "secPr.outlineShapeIDRef")).count(), if master { 1 } else { 2 });
        assert!(HwpxStructuralEditor::delete_paragraphs(
            &bytes,
            &[ParagraphLocator { section: 0, index: 1 }]
        )
        .is_err());
    }
}

// 이것을 실패시키는 것: 비소유 선택 0의 손실 경고 생략, 비소유 선택 1까지 손실로 경고.
#[test]
fn section_outline_nonowner_zero_warns_and_one_stays_unchanged() {
    use hwpforge_smithy_hwpx::{DecodeWarning, HwpxDecoder};
    for wire in ["0", "1"] {
        let bytes = encode(&[None], 2).unwrap();
        let bytes = package::splice(
            &bytes,
            "outlineShapeIDRef=\"0\"",
            &format!("outlineShapeIDRef=\"{wire}\""),
        );
        let owned = HwpxDecoder::decode(&bytes).unwrap();
        assert_eq!(
            owned.document.sections()[0].outline_numbering,
            if wire == "0" { None } else { Some(NumberingIndex::new(0)) }
        );
        assert!(!owned.warnings.iter().any(|w| matches!(w, DecodeWarning::ContentLost { kind, .. } if kind == "secPr.outlineShapeIDRef")));
        let source = package::section_xml(&bytes);
        let start = source.find("<hp:secPr ").unwrap();
        let end = source.find("</hp:secPr>").unwrap() + "</hp:secPr>".len();
        let property = &source[start..end];
        for input in [
            package::splice(&bytes, property, &format!("{property}{property}")),
            package::splice(
                &bytes,
                "http://www.hancom.co.kr/hwpml/2011/section",
                "urn:foreign:section",
            ),
        ] {
            let decoded = HwpxDecoder::decode(&input).unwrap();
            assert_eq!(
                decoded.document.sections()[0].outline_numbering,
                Some(NumberingIndex::new(0))
            );
            let warnings: Vec<_> = decoded
                .warnings
                .iter()
                .filter_map(|w| match w {
                    DecodeWarning::ContentLost { kind, reason, .. }
                        if kind == "secPr.outlineShapeIDRef" =>
                    {
                        Some(reason)
                    }
                    _ => None,
                })
                .collect();
            if wire == "0" {
                assert!(!warnings.is_empty());
                assert!(warnings
                    .iter()
                    .all(|reason| reason.starts_with("selection 0;")
                        && reason.ends_with("not carried")));
            } else {
                assert!(warnings.is_empty());
            }
        }
    }
}
