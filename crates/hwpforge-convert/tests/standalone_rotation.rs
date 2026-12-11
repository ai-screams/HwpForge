#[path = "support/standalone_rotation.rs"]
mod shared;
use shared::*;

use hwpforge_smithy_hwpx::HwpxDecoder;
use std::collections::BTreeMap;
fn fixture(dir: &str, name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../../tests/fixtures/{dir}/{name}", env!("CARGO_MANIFEST_DIR")))
        .unwrap()
}

/// 원래 크기와 같은 curSz 축 및 그림의 img·effects 순서만 기대값에 반영한다.
/// 이것을 실패시키는 것: 이동량 0인 9종의 offset 외 속성·행렬·패키지 변경.
/// 이것을 실패시키는 것: 공통 도형 curSz 에 표시 크기를 그대로 쓰기 / 그림 effects 직렬화를 끄기.
#[test]
fn zero_translation_nine_kinds_match_6a0e7d6f_bytes() {
    use std::io::Read;
    let head = fixture("standalone-rotation", "head-6a0-zero-nine.hwpx");
    let objects = wire(&head);
    assert_eq!(objects.len(), 9);
    // 이것을 실패시키는 것: B' 기본 NORMAL을 Some으로 강제하거나 EllipseSweep 출력 변경.
    let decoded = HwpxDecoder::decode(&head).unwrap();
    let mut ellipse_arcs = 0;
    decoded.document.for_each_paragraph(|p| {
        for r in &p.runs {
            if let hwpforge_core::RunContent::Control(c) = &r.content {
                if let hwpforge_core::Control::Arc { definition, .. } = c.as_ref() {
                    assert_eq!(*definition, hwpforge_core::control::ArcDefinition::EllipseSweep);
                    ellipse_arcs += 1;
                }
            }
        }
    });
    assert_eq!(ellipse_arcs, 1);
    for o in objects {
        if let Some(line) = o.fields.get("lineShape") {
            for side in ["head", "tail"] {
                assert_eq!(line[&format!("{side}Style")], "NORMAL");
                assert_eq!(line[&format!("{side}Sz")], "MEDIUM_MEDIUM");
                assert_eq!(line[&format!("{side}fill")], "1");
            }
        }
        assert_eq!((o.v("offset", "x"), o.v("offset", "y")), (0, 0));
        assert_eq!((o.matrices[0][2], o.matrices[0][5]), (0., 0.));
    }
    let parts = |bytes: &[u8]| {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut parts = BTreeMap::new();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).unwrap();
            let mut data = Vec::new();
            entry.read_to_end(&mut data).unwrap();
            parts.insert(entry.name().unwrap().into_owned(), data);
        }
        parts
    };
    let mut actual = parts(&reencode(&head));
    let mut expected = parts(&head);
    assert_eq!(actual.keys().collect::<Vec<_>>(), expected.keys().collect::<Vec<_>>());
    let actual_section =
        String::from_utf8(actual.remove("Contents/section0.xml").unwrap()).unwrap();
    let expected_section = String::from_utf8(expected.remove("Contents/section0.xml").unwrap())
        .unwrap()
        // 이 사각형은 표시 크기와 원래 크기가 두 축 모두 같다.
        .replace(r#"<hp:curSz width="9630" height="5212"/>"#, r#"<hp:curSz width="0" height="0"/>"#);
    // 이 스냅샷의 그림 참조를 renderingInfo 뒤로 옮기고 그 옛 자리에 빈 effects 를 둔다.
    // 그 밖의 XML 바이트와 ZIP part 는 예전 출력과 정확히 같아야 한다.
    let image =
        r#"<hc:img binaryItemIDRef="image1" bright="0" contrast="0" effect="REAL_PIC" alpha="0"/>"#;
    let expected_section = expected_section.replace(image, "<hp:effects/>").replace(
        "</hp:renderingInfo><hp:imgRect>",
        &format!("</hp:renderingInfo>{image}<hp:imgRect>"),
    );
    assert_eq!(
        actual_section, expected_section,
        "section bytes differ after unchanged curSz axes are zeroed"
    );
    assert_eq!(actual, expected, "other ZIP parts stay byte-identical");
}
