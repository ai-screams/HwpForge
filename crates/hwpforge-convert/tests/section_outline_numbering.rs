//! Section outline selections carried from HWP5 numbering record positions.
use hwpforge_convert::ops::{convert_hwp5, ConvertHwp5Options, ConvertOpsWarning};
use hwpforge_convert::{hwp5_style_store_to_hwpx, ConvertWarning};
use hwpforge_smithy_hwp5::{decode_hwp5_to_core, Hwp5Decoder, Hwp5Warning};
use hwpforge_smithy_hwpx::{HwpxEncoder, PackageReader};

#[path = "../../hwpforge-smithy-hwpx/tests/support/xml.rs"]
mod xml;

#[allow(dead_code)]
mod wire {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/support/hwp5.rs"));
}

/// One NUMBERING record in the 5.0.2.5 layout: seven heads, start, seven start numbers.
fn numbering_record(text: &str, start: u16) -> Vec<u8> {
    let mut data = Vec::new();
    for level in 0..7 {
        data.extend(0x0Cu32.to_le_bytes()); // DIGIT, instance width, auto indent
        data.extend(0i16.to_le_bytes());
        data.extend(50i16.to_le_bytes());
        data.extend(u32::MAX.to_le_bytes()); // inherit the character shape
        let units: Vec<u16> = if level == 0 { text.encode_utf16().collect() } else { Vec::new() };
        data.extend((units.len() as u16).to_le_bytes());
        data.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
    }
    data.extend(start.to_le_bytes());
    for _ in 0..7 {
        data.extend(1u32.to_le_bytes());
    }
    wire::make_record(23, 0, &data)
}

fn doc_info(numberings: &[Vec<u8>]) -> Vec<u8> {
    let mut info = wire::make_record(21, 0, &[0; 68]);
    for numbering in numberings {
        info.extend(numbering);
    }
    info.extend(wire::make_record(25, 0, &[0; 42]));
    info.extend(wire::make_record(26, 0, &[0; 14]));
    info
}

fn section_stream(id: u16) -> Vec<u8> {
    let mut header = vec![0; 22];
    header[..4].copy_from_slice(&1u32.to_le_bytes());
    let mut secd = vec![0; 47];
    secd[..4].copy_from_slice(&u32::from_be_bytes(*b"secd").to_le_bytes());
    secd[18..20].copy_from_slice(&id.to_le_bytes());
    [
        wire::make_record(66, 0, &header),
        wire::make_record(67, 1, &u16::from(b'A').to_le_bytes()),
        wire::make_record(71, 1, &secd),
    ]
    .concat()
}

#[test]
fn multiple_sections_keep_distinct_outline_selections_and_none() {
    // 이것을 실패시키는 것: 첫 구역 값만 반영, 진입점 칸 수 누락 또는 0을 첫 정의로 선택.
    let info = doc_info(&[
        numbering_record("A^1", 7),
        numbering_record("B^1", 9),
        numbering_record("C^1", 11),
    ]);
    let sections: Vec<Vec<u8>> = [1u16, 3, 0].into_iter().map(section_stream).collect();
    let bytes = wire::make_test_cfb_sections(
        &info,
        &sections.iter().map(Vec::as_slice).collect::<Vec<_>>(),
    );
    let result = convert_hwp5(&bytes, &ConvertHwp5Options::default());
    assert!(result.is_ok(), "{result:?}");
    let out = result.unwrap();
    assert_eq!(xml::outline_selection_values(&out.bytes), ["1", "3", "0"]);
    let mut package = PackageReader::new(&out.bytes).unwrap();
    let header = xml::Element::parse(&package.read_header_xml().unwrap());
    assert_eq!(header.descendants("hh:numbering")[2].descendants("hh:paraHead")[0].text, "C^1");
    assert!(!out.warnings.iter().any(|w| matches!(
        w,
        ConvertOpsWarning::Convert(ConvertWarning::Hwp5(Hwp5Warning::ParserFallback {
            subject: "section.outlineShapeIDRef",
            ..
        }))
    )));
}

#[test]
fn selection_after_a_failed_slot_matches_in_public_composition_and_conversion() {
    // 이것을 실패시키는 것: 실패 칸 압축 후 변환 내부에서만 재결합 또는 디코더 칸 수 누락.
    let info = doc_info(&[
        wire::make_record(23, 0, &[0; 4]),
        numbering_record("A^1", 7),
        numbering_record("B^1", 9),
    ]);
    let sections: Vec<Vec<u8>> = [2u16].into_iter().map(section_stream).collect();
    let bytes = wire::make_test_cfb_sections(
        &info,
        &sections.iter().map(Vec::as_slice).collect::<Vec<_>>(),
    );
    let decoded = Hwp5Decoder::decode(&bytes).unwrap();
    let core = decode_hwp5_to_core(&bytes).unwrap();
    let (store, _) = hwp5_style_store_to_hwpx(&core.style_store).unwrap();
    let composed =
        HwpxEncoder::encode(&decoded.document.validate().unwrap(), &store, &decoded.image_store)
            .unwrap();
    let result = convert_hwp5(&bytes, &ConvertHwp5Options::default());
    assert!(result.is_ok(), "{result:?}");
    let out = result.unwrap();
    for output in [&composed, &out.bytes] {
        assert_eq!(xml::outline_selection_values(output), ["2"]);
        let mut package = PackageReader::new(output).unwrap();
        let header = xml::Element::parse(&package.read_header_xml().unwrap());
        let definitions = header.descendants("hh:numbering");
        assert_eq!(definitions.len(), 3);
        assert_eq!(definitions[1].attr("start"), Some("7"));
        assert_eq!(definitions[1].descendants("hh:paraHead")[0].text, "A^1");
    }
}

#[test]
fn selecting_a_failed_slot_uses_its_default_without_an_outline_warning() {
    // 이것을 실패시키는 것: 실패 칸 선택 거부, 추가 경고 또는 원본 칸 수에서 실패 칸 제외.
    for count in [2, 1] {
        let mut numberings = vec![wire::make_record(23, 0, &[0; 4])];
        if count == 2 {
            numberings.push(numbering_record("A^1", 7));
        }
        let info = doc_info(&numberings);
        let sections: Vec<Vec<u8>> = [1u16].into_iter().map(section_stream).collect();
        let bytes = wire::make_test_cfb_sections(
            &info,
            &sections.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        );
        let result = convert_hwp5(&bytes, &ConvertHwp5Options::default());
        assert!(result.is_ok(), "{result:?}");
        let out = result.unwrap();
        assert_eq!(xml::outline_selection_values(&out.bytes), ["1"]);
        assert_eq!(
            out.warnings
                .iter()
                .filter(|w| matches!(
                    w,
                    ConvertOpsWarning::Convert(ConvertWarning::Hwp5(Hwp5Warning::ParserFallback {
                        subject: "numbering.slot",
                        ..
                    }))
                ))
                .count(),
            1
        );
        assert!(!out.warnings.iter().any(|w| matches!(
            w,
            ConvertOpsWarning::Convert(ConvertWarning::Hwp5(Hwp5Warning::ParserFallback {
                subject: "section.outlineShapeIDRef",
                ..
            }))
        )));
        let mut package = PackageReader::new(&out.bytes).unwrap();
        let header = xml::Element::parse(&package.read_header_xml().unwrap());
        let definitions = header.descendants("hh:numbering");
        assert_eq!(definitions.len(), count);
        assert_eq!(definitions[0].descendants("hh:paraHead")[0].text, "^1.");
        if count == 2 {
            assert_eq!(definitions[1].descendants("hh:paraHead")[0].text, "A^1");
        } else {
            assert_eq!(header.find("hh:numberings").attr("itemCnt"), Some("1"));
        }
    }
}

#[test]
fn absent_source_numbering_selection_falls_back_with_one_outline_warning() {
    // 이것을 실패시키는 것: 범위 밖 값 유지, 범위 경고 삭제 또는 빈 원본에 출력 기본 정의를 상한으로 사용.
    for (count, id) in [(1, 2u16), (0, 1u16)] {
        let numberings = if count == 1 { vec![numbering_record("A^1", 7)] } else { vec![] };
        let info = doc_info(&numberings);
        let sections: Vec<Vec<u8>> = [id].into_iter().map(section_stream).collect();
        let bytes = wire::make_test_cfb_sections(
            &info,
            &sections.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        );
        let result = convert_hwp5(&bytes, &ConvertHwp5Options::default());
        assert!(result.is_ok(), "{result:?}");
        let out = result.unwrap();
        assert_eq!(xml::outline_selection_values(&out.bytes), ["1"]);
        assert_eq!(
            out.warnings
                .iter()
                .filter(|w| matches!(
                    w,
                    ConvertOpsWarning::Convert(ConvertWarning::Hwp5(Hwp5Warning::ParserFallback {
                        subject: "section.outlineShapeIDRef",
                        ..
                    }))
                ))
                .count(),
            1
        );
    }
}
