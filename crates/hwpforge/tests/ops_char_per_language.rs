//! A `charPr` whose ratio differs between languages is lost content:
//! the package decode reports it, and the editors that
//! re-encode their input refuse it rather than
//! write the hangul ratio for every language. The input is a package this
//! codec wrote (all three editors accept it), its header edited.
#![cfg(feature = "ops-hwpx")]
#[path = "../../hwpforge-smithy-hwpx/tests/support/encoding.rs"]
mod cell_encoding;

#[path = "support/document.rs"]
mod document;
use document::editable;
#[path = "support/stamping.rs"]
mod stamping;
use stamping::stamp_all;
use std::io::{Cursor, Read, Write};

use hwpforge::foundation::diagnostics::OpsCode;
use hwpforge::hwpx::HwpxDecoder;
use hwpforge::ops::edit::{set_cell, SetCellOptions};
use hwpforge::ops::style::{restyle, RestyleOptions};

/// `bytes` with the first `charPr`'s latin ratio set to 90.
fn with_latin_ratio_90(bytes: &[u8]) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).expect("entry");
        let name = entry.name().expect("ZIP entry name").to_string();
        let options =
            zip::write::SimpleFileOptions::default().compression_method(entry.compression());
        let mut data = Vec::new();
        entry.read_to_end(&mut data).expect("read");
        if name == "Contents/header.xml" {
            let header = String::from_utf8(data).expect("utf-8");
            let at = header.find("<hh:ratio ").expect("ratio");
            let latin = at + header[at..].find("latin=\"").expect("latin") + "latin=\"".len();
            let end = latin + header[latin..].find('"').expect("end");
            data = format!("{}90{}", &header[..latin], &header[end..]).into_bytes();
        }
        out.start_file(name.as_str(), options).expect("start");
        out.write_all(&data).expect("write");
    }
    out.finish().expect("finish").into_inner()
}

/// 이것을 실패시키는 것: 패키지 디코드가 header 경고를 합치지 않는 것(편집 셋이
/// 모두 통과) / 언어별 비교를 지우는 것.
#[test]
fn per_language_ratio_is_reported_and_refused_by_the_editors() {
    // 이것을 실패시키는 것: 원본 대신 admission 재인코드 패키지를 보존 적용에 사용.
    let source = editable();
    let cell = |b: &[u8]| {
        set_cell(b, &SetCellOptions::default().with_table(0).with_at("0,1").with_text("류한율"))
    };
    let opts = RestyleOptions::default().with_preset("modern");
    restyle(&source, &opts).expect("plain restyle");
    cell(&source).expect("plain set-cell");
    stamp_all(&source).expect("plain stamp");

    let lost = with_latin_ratio_90(&source);
    let decoded = HwpxDecoder::decode(&lost).expect("decode");
    assert!(
        decoded
            .warnings
            .iter()
            .any(|w| w.is_content_loss() && format!("{w:?}").contains("char_shape_per_language")),
        "{:?}",
        decoded.warnings
    );
    // 이것을 실패시키는 것: 보존 가능한 칸에 재인코드 admission을 적용하기.
    let output = cell(&lost).unwrap();
    cell_encoding::assert_cell_patch(&lost, &output.bytes, 0, 1, "류한율");
    assert!(output.warnings.iter().any(|w| w.info().code == "CONTENT_LOST"));
    let mut original_zip = zip::ZipArchive::new(Cursor::new(&lost)).unwrap();
    let mut output_zip = zip::ZipArchive::new(Cursor::new(&output.bytes)).unwrap();
    let preserved_part = "Contents/header.xml";
    let mut original = String::new();
    let mut final_xml = String::new();
    original_zip.by_name(preserved_part).unwrap().read_to_string(&mut original).unwrap();
    output_zip.by_name(preserved_part).unwrap().read_to_string(&mut final_xml).unwrap();
    assert_eq!(final_xml, original);
    let stamped = stamp_all(&lost).unwrap();
    assert_eq!(
        cell_package::part(&stamped.bytes, "Contents/header.xml"),
        cell_package::part(&lost, "Contents/header.xml")
    );
    assert_eq!(stamped.warnings.iter().filter(|w| w.info().code == "CONTENT_LOST").count(), 1);
    let err = restyle(&lost, &opts).unwrap_err();
    assert_eq!(err.code(), OpsCode::InputNotRoundtripSafe, "restyle: {err}");
    assert!(err.to_string().contains("char_shape_per_language"), "restyle: {err}");
}

#[path = "../../hwpforge-smithy-hwpx/tests/support/package.rs"]
mod cell_package;
// 이것을 실패시키는 것: 범위 밖 여러 run 칸에서도 입력 손실을 허용하기.
#[test]
fn per_language_loss_is_still_refused_for_multiple_run_cells() {
    let bytes = cell_package::two_text_runs(&with_latin_ratio_90(&editable()), "<hp:t/>");
    let error =
        set_cell(&bytes, &SetCellOptions::default().with_table(0).with_at("0,1").with_text("값"))
            .unwrap_err();
    assert_eq!(error.code(), OpsCode::InputNotRoundtripSafe);
}
