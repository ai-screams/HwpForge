//! Section start numbers and line numbers carried from synthetic HWP5 wire data.
use hwpforge_convert::hwp5_to_hwpx_bytes;
use hwpforge_smithy_hwp5::Hwp5Warning;
use hwpforge_smithy_hwpx::PackageReader;

#[path = "../../hwpforge-smithy-hwpx/tests/support/xml.rs"]
mod xml;

mod wire {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/support/hwp5.rs"));
}
use wire::{make_record, make_test_cfb};

fn synthetic_hwp(with_numbers: bool) -> Vec<u8> {
    let mut info = make_record(21, 0, &[0; 68]);
    info.extend(make_record(25, 0, &[0; 42]));
    info.extend(make_record(26, 0, &[0; 14]));
    let mut secd = vec![0; 47];
    secd[..4].copy_from_slice(&u32::from_be_bytes(*b"secd").to_le_bytes());
    if with_numbers {
        secd[4..8].copy_from_slice(&0x0100_0000u32.to_le_bytes());
        secd[20..22].copy_from_slice(&5u16.to_le_bytes());
        secd[22..24].copy_from_slice(&3u16.to_le_bytes());
        secd[24..26].copy_from_slice(&7u16.to_le_bytes());
        secd[38] = 2;
        secd[39..41].copy_from_slice(&1u16.to_le_bytes());
        secd[41..45].copy_from_slice(&1417u32.to_le_bytes());
        secd[45..47].copy_from_slice(&1u16.to_le_bytes());
    }
    let mut header = vec![0; 22];
    header[..4].copy_from_slice(&1u32.to_le_bytes());
    let section = [
        make_record(66, 0, &header),
        make_record(67, 1, &u16::from(b'A').to_le_bytes()),
        make_record(71, 1, &secd),
    ]
    .concat();
    make_test_cfb(&info, &section)
}

#[test]
fn section_numbering_values_reach_section_xml_and_keep_header_defaults() {
    // 이것을 실패시키는 것: 꼬리 캡처, bit 24 전달 또는 첫 구역 begin_num 구성 삭제.
    let (bytes, warnings) = hwp5_to_hwpx_bytes(&synthetic_hwp(true)).unwrap();
    let mut package = PackageReader::new(&bytes).unwrap();
    let section = xml::Element::parse(&package.read_section_xml(0).unwrap());
    let starts = section.find("hp:startNum");
    for (key, value) in
        [("pageStartsOn", "BOTH"), ("page", "5"), ("pic", "3"), ("tbl", "7"), ("equation", "0")]
    {
        assert_eq!(starts.attr(key), Some(value), "{key}");
    }
    assert_eq!(section.find("hp:visibility").attr("showLineNumber"), Some("1"));
    let lines = section.find("hp:lineNumberShape");
    for (key, value) in
        [("restartType", "2"), ("countBy", "1"), ("distance", "1417"), ("startNumber", "1")]
    {
        assert_eq!(lines.attr(key), Some(value), "{key}");
    }
    let header = xml::Element::parse(&package.read_header_xml().unwrap());
    let begin = header.find("hh:beginNum");
    for key in ["page", "footnote", "endnote", "pic", "tbl", "equation"] {
        assert_eq!(begin.attr(key), Some("1"), "{key}");
    }
    assert!(
        !warnings.iter().filter_map(|w| w.as_hwp5()).any(|w| matches!(
            w,
            Hwp5Warning::ProjectionFallback {
                subject: "section.begin_num" | "section.line_number_shape",
                ..
            }
        )),
        "{warnings:?}"
    );
}

#[test]
fn section_numbering_zero_settings_continue_without_line_numbers() {
    // 이것을 실패시키는 것: 구역 기본 시작 번호를 1로 만들거나 줄 번호 표시를 항상 켜기.
    let (bytes, warnings) = hwp5_to_hwpx_bytes(&synthetic_hwp(false)).unwrap();
    let mut package = PackageReader::new(&bytes).unwrap();
    let section = xml::Element::parse(&package.read_section_xml(0).unwrap());
    let starts = section.find("hp:startNum");
    for key in ["page", "pic", "tbl", "equation"] {
        assert_eq!(starts.attr(key), Some("0"), "{key}");
    }
    assert_eq!(section.find("hp:visibility").attr("showLineNumber"), Some("0"));
    let lines = section.find("hp:lineNumberShape");
    for key in ["restartType", "countBy", "distance", "startNumber"] {
        assert_eq!(lines.attr(key), Some("0"), "{key}");
    }
    assert!(
        !warnings.iter().filter_map(|w| w.as_hwp5()).any(|w| matches!(
            w,
            Hwp5Warning::ProjectionFallback {
                subject: "section.begin_num" | "section.line_number_shape",
                ..
            }
        )),
        "{warnings:?}"
    );
}
