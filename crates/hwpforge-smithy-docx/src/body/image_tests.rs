use crate::{DocxDecoded, DocxWarning};
use hwpforge_core::{
    image::{Image, ImageFormat},
    RunContent,
};
#[path = "../../../hwpforge/tests/support/docx.rs"]
mod docx;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG: &[u8] = b"\xff\xd8\xff\xd9";
fn relation(id: &str, target: &str) -> String {
    format!("<Relationship Id='{id}' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/image' Target='{target}'/>")
}
fn package(drawing: &str, mime: Option<&str>, name: &str, bytes: &[u8]) -> Vec<u8> {
    docx::package_with_images(
        &format!("<w:p><w:r><w:t>A</w:t>{drawing}<w:t>B</w:t></w:r></w:p>"),
        &relation("picture", name),
        &[(name, mime, bytes)],
    )
}
fn decode(drawing: &str, mime: Option<&str>, name: &str, bytes: &[u8]) -> DocxDecoded {
    crate::decode_docx(&package(drawing, mime, name, bytes)).unwrap()
}
fn picture(d: &DocxDecoded) -> &Image {
    match &d.document.sections()[0].paragraphs[0].runs[1].content {
        RunContent::Image(image) => image,
        other => panic!("{other:?}"),
    }
}
fn losses(d: &DocxDecoded) -> Vec<(&str, u64)> {
    d.warnings
        .iter()
        .filter(|w| w.loss().starts_with("image_"))
        .map(|w| {
            let expected = match w.loss() {
                "image_signature_mismatch"
                | "image_size"
                | "image_reference"
                | "image_media_type" => ("DOCX_CONTENT_LOST", "omit"),
                "image_shape" | "image_format" => ("DOCX_CONTENT_OMITTED", "omit"),
                "image_extension" => ("DOCX_VALUE_APPROXIMATED", "use_signature"),
                "image_effects" => ("DOCX_VALUE_APPROXIMATED", "use_original_box"),
                "image_line_height" => ("DOCX_VALUE_APPROXIMATED", "retain_spacing"),
                other => panic!("unclassified image loss: {other}"),
            };
            assert_eq!((w.code(), w.action()), expected);
            (w.loss(), w.count())
        })
        .collect()
}
fn loss<'a>(d: &'a DocxDecoded, name: &str) -> &'a DocxWarning {
    d.warnings.iter().find(|w| w.loss() == name).unwrap()
}
// 이것을 실패시키는 것: 그림 run 생략, 잘못된 EMU 비율, rPr 초기화, URI 대신 prefix 비교.
#[test]
fn inline_picture_preserves_order_dimensions_format_and_source_style() {
    let drawing = docx::inline_picture("picture", "914400", "457200");
    let d = decode(&drawing, Some("image/png"), "media/photo.PNG", PNG);
    let p = &d.document.sections()[0].paragraphs[0];
    assert_eq!(p.runs.len(), 3);
    assert_eq!(p.runs[0].content.as_text(), Some("A"));
    assert_eq!(p.runs[2].content.as_text(), Some("B"));
    let image = picture(&d);
    assert_eq!((image.width.as_i32(), image.height.as_i32()), (7200, 3600));
    assert_eq!(image.format, ImageFormat::Png);
    assert_eq!(image.path, "image1.png");
    assert_eq!(d.image_store.get(&image.path), Some(PNG));
    assert_eq!(d.image_store.len(), 1);
    assert_eq!(losses(&d), []);
    let renamed = drawing
        .replace("wp:", "drawing:")
        .replace("xmlns:wp", "xmlns:drawing")
        .replace("pic:", "p:")
        .replace("xmlns:pic", "xmlns:p");
    let d = decode(&renamed, Some("image/png"), "media/photo.png", PNG);
    assert_eq!(picture(&d).width.as_i32(), 7200);
    let default_ns = drawing.replace("xmlns:a=", "xmlns=").replace("a:", "");
    assert_eq!(
        picture(&decode(&default_ns, Some("image/png"), "photo.png", PNG)).width.as_i32(),
        7200
    );
    let body = format!("<w:p><w:r><w:rPr><w:b/></w:rPr><w:t xml:space='preserve'> A </w:t>{drawing}<w:t xml:space='preserve'> B </w:t></w:r></w:p>");
    let d = crate::decode_docx(&docx::package_with_images(
        &body,
        &relation("picture", "photo.png"),
        &[("photo.png", Some("image/png"), PNG)],
    ))
    .unwrap();
    let runs = &d.document.sections()[0].paragraphs[0].runs;
    assert_eq!(runs[0].content.as_text(), Some(" A "));
    assert_eq!(runs[2].content.as_text(), Some(" B "));
    assert_eq!(runs[0].char_shape_id, runs[1].char_shape_id);
    assert_eq!(runs[1].char_shape_id, runs[2].char_shape_id);
}
// 이것을 실패시키는 것: PNG 전용 허용, 최종 확장자 모순 조건 제거, 미지 확장자를 제외하거나 무음 처리, MIME·서명 검사 제거.
#[test]
fn inline_picture_signature_media_and_extension_matrix() {
    let drawing = docx::inline_picture("picture", "822960", "1097280");
    for (name, mime, bytes, expected) in [
        ("photo.jpeg", Some("image/jpeg"), JPEG, None),
        ("photo.jpg", Some("IMAGE/JPEG"), JPEG, None),
        ("photo.odd", Some("image/jpeg"), JPEG, Some("image_extension")),
        ("photo", Some("image/jpeg"), JPEG, Some("image_extension")),
        ("photo.png", Some("image/png"), JPEG, Some("image_signature_mismatch")),
        ("photo.jpg", Some("image/png"), PNG, Some("image_signature_mismatch")),
        ("photo.png", Some("image/jpeg"), PNG, Some("image_signature_mismatch")),
        ("photo.jpeg", Some("image/jpg"), JPEG, Some("image_signature_mismatch")),
        ("photo.png", None, PNG, Some("image_media_type")),
        ("photo.png", Some("text/plain"), PNG, Some("image_media_type")),
        ("photo.gif", Some("image/gif"), b"GIF89a", Some("image_format")),
        ("photo.png", Some("image/png"), b"\x89PNG", Some("image_format")),
        ("photo.png", Some("image/png"), b"", Some("image_format")),
    ] {
        let d = decode(&drawing, mime, name, bytes);
        let kept = matches!(expected, None | Some("image_extension"));
        assert_eq!(d.image_store.len(), usize::from(kept), "{name} {mime:?} {expected:?}");
        if kept {
            assert_eq!(picture(&d).format, ImageFormat::Jpeg);
            assert_eq!((picture(&d).width.as_i32(), picture(&d).height.as_i32()), (6480, 8640));
            assert_eq!(d.image_store.get(&picture(&d).path), Some(bytes));
        } else {
            assert_eq!(d.document.sections()[0].paragraphs[0].text_content(), "AB");
        }
        assert_eq!(losses(&d), expected.map(|e| vec![(e, 1)]).unwrap_or_default());
    }
}
// 이것을 실패시키는 것: 크기 누락·양수 미소 크기를 문서 오류로 변경, 너비 제외 시 높이 검증 생략, 0으로 clamp, 최대 원본값 검사 제거.
#[test]
fn inline_picture_dimensions_validate_both_axes_before_local_omission() {
    for value in [
        "0",
        "-1",
        "1.5",
        "1e3",
        "12800000000",
        "12700000001",
        "9999999999999999999999999999999999999999999999999",
    ] {
        for (width, height) in [(value, "63"), ("63", value)] {
            let bytes = package(
                &docx::inline_picture("picture", width, height),
                Some("image/png"),
                "photo.png",
                PNG,
            );
            assert!(crate::decode_docx(&bytes).is_err(), "{width} {height}");
        }
    }
    for value in ["1", "63"] {
        for (width, height) in [(value, "914400"), ("914400", value)] {
            let d = decode(
                &docx::inline_picture("picture", width, height),
                Some("image/png"),
                "photo.png",
                PNG,
            );
            assert_eq!(d.image_store.len(), 0);
            assert_eq!(losses(&d), [("image_size", 1)]);
        }
    }
    for (value, expected) in [("64", 1), ("126", 1), ("12700000000", 100_000_000)] {
        let d = decode(
            &docx::inline_picture("picture", value, value),
            Some("image/png"),
            "photo.png",
            PNG,
        );
        assert_eq!((picture(&d).width.as_i32(), picture(&d).height.as_i32()), (expected, expected));
    }
    let drawing = docx::inline_picture("picture", "914400", "457200");
    for attribute in [" cx='914400'", " cy='457200'"] {
        let d = decode(&drawing.replace(attribute, ""), Some("image/png"), "photo.png", PNG);
        assert_eq!(losses(&d), [("image_size", 1)]);
        assert_eq!(d.image_store.len(), 0);
    }
}
// 이것을 실패시키는 것: 관계별 중복 읽기, 원본 basename 키, 바이트 혼선·크기 재사용, 실패 캐시에서 경고 생략.
#[test]
fn inline_picture_shared_parts_and_failed_parts_are_cached_by_part() {
    let other_png = b"\x89PNG\r\n\x1a\nother".as_slice();
    let a = docx::inline_picture("picture", "914400", "457200");
    let b = docx::inline_picture("alias", "822960", "1097280");
    let body = format!("<w:p><w:r><w:t>A</w:t>{a}{b}</w:r></w:p>");
    for (target, expected) in [("media/../photo.png", 1), ("other/photo.png", 2)] {
        let relations = relation("picture", "photo.png") + &relation("alias", target);
        let entries = if expected == 1 {
            vec![("photo.png", Some("image/png"), PNG)]
        } else {
            vec![
                ("photo.png", Some("image/png"), PNG),
                ("other/photo.png", Some("image/png"), other_png),
            ]
        };
        crate::package::take_image_reads();
        let d =
            crate::decode_docx(&docx::package_with_images(&body, &relations, &entries)).unwrap();
        assert_eq!(crate::package::take_image_reads(), expected);
        assert_eq!(d.image_store.len(), expected);
        assert_eq!(d.document.sections()[0].paragraphs[0].runs.len(), 3);
        let pictures: Vec<_> = d.document.sections()[0].paragraphs[0]
            .runs
            .iter()
            .filter_map(|r| match &r.content {
                RunContent::Image(image) => Some(image),
                _ => None,
            })
            .collect();
        assert_eq!(
            pictures
                .iter()
                .map(|image| (image.width.as_i32(), image.height.as_i32()))
                .collect::<Vec<_>>(),
            [(7200, 3600), (6480, 8640)]
        );
        assert_eq!(pictures[0].path, "image1.png");
        assert_eq!(pictures[1].path, if expected == 1 { "image1.png" } else { "image2.png" });
        assert_eq!(d.image_store.get(&pictures[0].path), Some(PNG));
        assert_eq!(
            d.image_store.get(&pictures[1].path),
            Some(if expected == 1 { PNG } else { other_png })
        );
    }
    crate::package::take_image_reads();
    let d = crate::decode_docx(&docx::package_with_images(
        &body,
        &(relation("picture", "photo.png") + &relation("alias", "./photo.png")),
        &[("photo.png", Some("image/png"), JPEG)],
    ))
    .unwrap();
    assert_eq!(crate::package::take_image_reads(), 1);
    assert_eq!(losses(&d), [("image_signature_mismatch", 2)]);
    assert_eq!(loss(&d, "image_signature_mismatch").part(), Some("body.xml"));
    assert_eq!(loss(&d, "image_signature_mismatch").location(), Some("drawing#6"));
}

// 이것을 실패시키는 것: 잘못된 picture 경로의 blip 채택, anchor/link 적재, 그림 관계 색인에 다른 종류 허용, 참조 실패 fallback.
#[test]
fn inline_picture_shape_and_relationship_rejections_are_local() {
    let normal = docx::inline_picture("picture", "914400", "457200");
    for drawing in [
        normal.replace("wp:inline", "wp:anchor"),
        normal.replace("r:embed", "r:link"),
        normal.replace("r:embed='picture'", ""),
        normal.replace("picture'>", "chart'>"),
        normal.replace("pic:blipFill", "pic:unknown"),
        normal.replace(
            "<a:blip r:embed='picture'/>",
            "<a:blip r:embed='picture'/><a:blip r:embed='picture'/>",
        ),
        normal.replace("<wp:extent", "<wp:extent cx='914400' cy='457200'/><wp:extent"),
        normal.replace("</w:drawing>", "<wp:anchor/></w:drawing>"),
        "<w:pict/>".to_owned(),
    ] {
        let d = decode(&drawing, Some("image/png"), "photo.png", PNG);
        assert_eq!(d.image_store.len(), 0, "{drawing}");
        assert_eq!(d.document.sections()[0].paragraphs[0].text_content(), "AB");
        assert_eq!(losses(&d).len(), 1);
    }
    for relationships in [
        "".to_owned(),
        relation("other", "photo.png"),
        relation("picture", "photo.png").replace("relationships/image", "relationships/custom"),
        relation("picture", "missing.png"),
    ] {
        let d = crate::decode_docx(&docx::package_with_images(
            &format!("<w:p><w:r>{normal}</w:r></w:p>"),
            &relationships,
            &[("photo.png", Some("image/png"), PNG)],
        ))
        .unwrap();
        assert_eq!(d.image_store.len(), 0);
        assert_eq!(losses(&d), [("image_reference", 1)]);
    }
    let linked = decode(&normal.replace("r:embed", "r:link"), Some("image/png"), "photo.png", PNG);
    assert_eq!(losses(&linked), [("image_shape", 1)]);
    crate::package::take_image_reads();
    let external = relation("picture", "https://example.invalid/photo.png")
        .replace("/>", " TargetMode='External'/>");
    let d = crate::decode_docx(&docx::package_with_images(
        &format!("<w:p><w:r>{normal}</w:r></w:p>"),
        &external,
        &[],
    ))
    .unwrap();
    assert_eq!(losses(&d), [("image_shape", 1)]);
    assert_eq!(crate::package::take_image_reads(), 0);
}
// 이것을 실패시키는 것: 효과를 Core 변형으로 전달, extent 대신 xfrm 치수 사용, 값 1인 편집 잠금 경고.
#[test]
fn inline_picture_effects_keep_original_box_and_warn_once() {
    let normal = docx::inline_picture("picture", "914400", "457200");
    for drawing in [
        normal.replace("<a:xfrm>", "<a:xfrm rot='60000' flipH='1'>"),
        normal.replace("<a:stretch>", "<a:srcRect l='1000'/><a:stretch>"),
        normal.replace("<a:blip r:embed='picture'/>", "<a:blip r:embed='picture'><a:alphaModFix amt='50000'/></a:blip>"),
        normal.replace("<a:ext cx='914400'", "<a:ext cx='457200'"),
        normal.replace("distT='0'", "distT='100'"),
        normal.replace("<a:off x='0'", "<a:off x='1'"),
        normal.replace("prst='rect'", "prst='ellipse'"),
        normal.replace("<a:xfrm>", "<a:xfrm xmlns:q='urn:effects' q:rot='0'>"),
        normal.replace("<a:xfrm>", "<a:xfrm a:anchorId='42'>"),
        normal.replace("<wp:cNvGraphicFramePr/>", "<wp:cNvGraphicFramePr><q:picLocks xmlns:q='urn:effects' noChangeAspect='1'/></wp:cNvGraphicFramePr>"),
        normal.replace("</pic:spPr>", "<a:effectLst><a:outerShdw blurRad='1000'/></a:effectLst></pic:spPr>"),
        normal.replace("name='picture'", "name='picture' r:embed='unused'"),
        normal.replace("<a:ext cx='914400' cy='457200'/>", "<a:ext cx='914400' cy='457200' unknown='1'/>"),
    ] {
        let d = decode(&drawing, Some("image/png"), "photo.png", PNG);
        assert_eq!(losses(&d), [("image_effects", 1)]);
        let image = picture(&d);
        assert_eq!((image.width.as_i32(), image.height.as_i32()), (7200, 3600));
        assert!(image.crop.is_none() && image.rotation.is_none() && image.flip.is_none());
    }
    let neutral = normal.replace("<a:xfrm>", "<a:xfrm rot='0' flipH='false' flipV='0'>").replace("<a:stretch>", "<a:srcRect l='0' r='0' t='0' b='0'/><a:stretch>").replace("<wp:cNvGraphicFramePr/>", "<wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect='1'/></wp:cNvGraphicFramePr>").replace("<wp:docPr", "<wp:effectExtent l='0' t='0' r='0' b='0'/><wp:docPr");
    assert_eq!(losses(&decode(&neutral, Some("image/png"), "photo.png", PNG)), []);
    let linked = normal.replace(
        "<pic:cNvPr id='0' name='image'/>",
        "<pic:cNvPr id='0' name='image'><a:hlinkClick r:id='url'/></pic:cNvPr>",
    );
    let d = decode(&linked, Some("image/png"), "photo.png", PNG);
    assert_eq!(loss(&d, "hyperlink_target").code(), "DOCX_LINK_TARGET_OMITTED");
    assert!(picture(&d).hyperlink.is_none());
}
// 이것을 실패시키는 것: 편집 잠금을 효과로 분류, 확장 ID 진단, 알려진 useLocalDpi 확장을 효과로 분류.
#[test]
fn inline_picture_editing_metadata_has_no_losses() {
    let normal = docx::inline_picture("picture", "914400", "457200");
    for value in ["0", "1", "false", "true", "off", "on", "custom"] {
        let drawing = normal
            .replace("<wp:inline ", "<wp:inline xmlns:wp14='http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing' wp14:anchorId='12345678' wp14:editId='87654321' wp14:id='42' ")
            .replace("<wp:cNvGraphicFramePr/>", &format!("<wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect='{value}' noMove='{value}'/></wp:cNvGraphicFramePr>"))
            .replace("<pic:cNvPicPr/>", &format!("<pic:cNvPicPr><a:picLocks noChangeAspect='{value}' noCrop='{value}'/></pic:cNvPicPr>"))
            .replace("<a:blip r:embed='picture'/>", "<a:blip r:embed='picture'><a:extLst><a:ext uri='{28A0092B-C50C-407E-A947-70E740481C1C}'><a14:useLocalDpi xmlns:a14='http://schemas.microsoft.com/office/drawing/2010/main' val='0'/></a:ext></a:extLst></a:blip>");
        let body = format!("<w:p><w:r><w:t>A</w:t>{drawing}<w:t>B</w:t></w:r></w:p><w:sectPr><w:pgSz w:w='11906' w:h='16838'/><w:pgMar w:top='1440' w:bottom='1440' w:left='1440' w:right='1440' w:header='720' w:footer='720' w:gutter='0'/></w:sectPr>");
        let d = crate::decode_docx(&docx::package_with_images(
            &body,
            &relation("picture", "photo.png"),
            &[("photo.png", Some("image/png"), PNG)],
        ))
        .unwrap();
        assert_eq!(losses(&d), [], "{value}");
        assert_eq!(d.warnings.len(), 0, "{value}: {:?}", d.warnings);
        assert_eq!((picture(&d).width.as_i32(), picture(&d).height.as_i32()), (7200, 3600));
        assert_eq!(d.image_store.get(&picture(&d).path), Some(PNG));
    }
}
// 이것을 실패시키는 것: 네 비표시 속성의 확장을 효과로 분류하거나 메타데이터 하위 경계를 끊음.
#[test]
fn inline_picture_nonvisual_extensions_have_no_losses() {
    let normal = docx::inline_picture("picture", "914400", "457200");
    let extension = "<a:extLst><a:ext uri='metadata'><a16:creationId xmlns:a16='http://schemas.microsoft.com/office/drawing/2014/main' id='{1234}'/><adec:decorative xmlns:adec='http://schemas.microsoft.com/office/drawing/2017/decorative' val='1'/><a:hlinkClick r:id='extension-data'/></a:ext></a:extLst>";
    for (empty, start, end) in [
        ("<wp:docPr id='1' name='picture'/>", "<wp:docPr id='1' name='picture'>", "</wp:docPr>"),
        ("<pic:cNvPr id='0' name='image'/>", "<pic:cNvPr id='0' name='image'>", "</pic:cNvPr>"),
        ("<pic:cNvPicPr/>", "<pic:cNvPicPr>", "</pic:cNvPicPr>"),
        ("<wp:cNvGraphicFramePr/>", "<wp:cNvGraphicFramePr>", "</wp:cNvGraphicFramePr>"),
    ] {
        let drawing = normal.replace(empty, &format!("{start}{extension}{end}"));
        let body = format!("<w:p><w:r><w:t>A</w:t>{drawing}<w:t>B</w:t></w:r></w:p><w:sectPr><w:pgSz w:w='11906' w:h='16838'/><w:pgMar w:top='1440' w:bottom='1440' w:left='1440' w:right='1440' w:header='720' w:footer='720' w:gutter='0'/></w:sectPr>");
        let d = crate::decode_docx(&docx::package_with_images(
            &body,
            &relation("picture", "photo.png"),
            &[("photo.png", Some("image/png"), PNG)],
        ))
        .unwrap();
        assert!(d.warnings.is_empty(), "{empty}: {:?}", d.warnings);
        assert_eq!((picture(&d).width.as_i32(), picture(&d).height.as_i32()), (7200, 3600));
        assert_eq!(d.image_store.get(&picture(&d).path), Some(PNG));
    }
}
// 이것을 실패시키는 것: 그림 경로 확장 전체 중립화, imgEffect·미지 확장 무음 처리,
// useLocalDpi의 namespace·이름·속성 검사 제거, 확장 컨테이너 속성 무시, 허용 payload 하위 중립화.
// 이것을 실패시키는 것: 확장 안 일반 DrawingML 이름·편집 잠금을 중립으로 오인.
#[test]
fn inline_picture_rendering_extensions_warn_except_local_dpi() {
    let normal = docx::inline_picture("picture", "914400", "457200")
        .replace("<a:blip r:embed='picture'/>", "<a:blip r:embed='picture'></a:blip>");
    let dpi = "<a:extLst><a:ext uri='{28A0092B-C50C-407E-A947-70E740481C1C}'><a14:useLocalDpi xmlns:a14='http://schemas.microsoft.com/office/drawing/2010/main' val='0'/></a:ext></a:extLst>";
    let effect = "<a:extLst><a:ext uri='{BEBA8EAE-BF5A-486C-A8C5-ECC9F3942E4B}'><a14:imgProps xmlns:a14='http://schemas.microsoft.com/office/drawing/2010/main'><a14:imgLayer r:embed='layer'><a14:imgEffect><a14:saturation sat='0'/></a14:imgEffect></a14:imgLayer></a14:imgProps></a:ext></a:extLst>";
    for end in ["</a:blip>", "</pic:blipFill>", "</pic:spPr>"] {
        for (extension, effects) in [
            (dpi.to_owned(), false),
            (effect.to_owned(), true),
            (
                effect.replace(
                    "{BEBA8EAE-BF5A-486C-A8C5-ECC9F3942E4B}",
                    "{28A0092B-C50C-407E-A947-70E740481C1C}",
                ),
                true,
            ),
            ("<a:extLst><a:ext uri='unknown'/></a:extLst>".to_owned(), true),
            (
                dpi.replace("<a:extLst>", "<q:extLst xmlns:q='urn:effects'>")
                    .replace("</a:extLst>", "</q:extLst>"),
                true,
            ),
            (
                dpi.replace("<a:ext uri=", "<q:ext xmlns:q='urn:effects' uri=")
                    .replace("</a:ext>", "</q:ext>"),
                true,
            ),
            (dpi.replace("/2010/main", "/unknown/main"), true),
            (dpi.replace("useLocalDpi", "unknown"), true),
            (dpi.replace("val='0'", "val='0' unknown='1'"), true),
            (dpi.replace("val='0'", "a14:val='0'"), true),
            (dpi.replace("val='0'/>", "val='0'><a14:imgEffect/></a14:useLocalDpi>"), true),
            (dpi.replace("<a:extLst>", "<a:extLst unknown='1'>"), true),
            (dpi.replace("<a:ext uri=", "<a:ext unknown='1' uri="), true),
            (dpi.replace("</a:ext>", "<q:unknown xmlns:q='urn:effects'/></a:ext>"), true),
            (dpi.replace("<a:extLst>", "<a:extLst><a:stretch/>"), true),
            (dpi.replace("</a:ext>", "<a:stretch/></a:ext>"), true),
            (dpi.replace("</a:ext>", "<a:picLocks/></a:ext>"), true),
            (dpi.replace("val='0'/>", "val='0'><a:stretch/></a14:useLocalDpi>"), true),
        ] {
            let drawing = normal.replace(end, &format!("{extension}{end}"));
            let d = decode(&drawing, Some("image/png"), "photo.png", PNG);
            assert_eq!(
                losses(&d),
                if effects { vec![("image_effects", 1)] } else { vec![] },
                "{end}: {extension}"
            );
            assert_eq!((picture(&d).width.as_i32(), picture(&d).height.as_i32()), (7200, 3600));
            assert_eq!(d.image_store.get(&picture(&d).path), Some(PNG));
            assert!(
                picture(&d).crop.is_none()
                    && picture(&d).rotation.is_none()
                    && picture(&d).flip.is_none()
            );
        }
    }
}
// 이것을 실패시키는 것: extent 누락을 구조 손실로 분류하거나 누락 크기를 보충해 그림 적재.
#[test]
fn inline_picture_missing_extent_is_a_local_size_loss() {
    let drawing = docx::inline_picture("picture", "914400", "457200")
        .replace("<wp:extent cx='914400' cy='457200'/>", "");
    let d = decode(&drawing, Some("image/png"), "photo.png", PNG);
    assert_eq!(losses(&d), [("image_size", 1)]);
    assert_eq!(d.image_store.len(), 0);
    assert_eq!(d.document.sections()[0].paragraphs[0].text_content(), "AB");
}
// 이것을 실패시키는 것: 필드 명령·미선택 갈래 적재, 그림 결과를 빈 결과로 진단, 그림을 빈 tail로 제거.
#[test]
fn inline_picture_field_visibility_fallback_and_split_boundaries() {
    let drawing = docx::inline_picture("picture", "914400", "457200");
    for (body, count) in [
        (format!("<w:p><w:r>{drawing}</w:r></w:p>"), 1),
        (format!("<w:p><w:r>{drawing}<w:br w:type='page'/>{drawing}</w:r></w:p>"), 1),
        (format!("<w:p><w:r><w:fldChar w:fldCharType='begin'/>{drawing}<w:fldChar w:fldCharType='separate'/><w:t>result</w:t><w:fldChar w:fldCharType='end'/></w:r></w:p>"), 0),
        (format!("<w:p><w:fldSimple w:instr='INCLUDEPICTURE'><w:r>{drawing}</w:r></w:fldSimple></w:p>"), 1),
        (format!("<w:p xmlns:mc='http://schemas.openxmlformats.org/markup-compatibility/2006'><mc:AlternateContent><mc:Choice Requires='a'><w:r>{drawing}</w:r></mc:Choice><mc:Fallback><w:r><w:t>fallback</w:t></w:r></mc:Fallback></mc:AlternateContent></w:p>"), 0),
    ] {
        let d = crate::decode_docx(&docx::package_with_images(&body, &relation("picture", "photo.png"), &[("photo.png", Some("image/png"), PNG)])).unwrap();
        assert_eq!(d.image_store.len(), count, "{body}");
        for p in &d.document.sections()[0].paragraphs { assert_eq!(p.runs.len(), 1); }
        assert!(!d.warnings.iter().any(|w| w.loss() == "field_result"));
        if body.contains("w:type='page'") {
            assert_eq!(d.document.sections()[0].paragraphs.len(), 2);
            for p in &d.document.sections()[0].paragraphs { assert!(matches!(p.runs[0].content, RunContent::Image(_))); }
        }
    }
}
// 이것을 실패시키는 것: 이미지 안전 오류를 국소 제외로 삼킴, 생략 객체의 revision/DTD 검사 우회.
#[test]
fn inline_picture_safety_errors_remain_fatal() {
    let drawing = docx::inline_picture("picture", "914400", "457200");
    for (target, name) in [("../escape.png", "photo.png"), ("bad//photo.png", "bad//photo.png")] {
        let bytes = docx::package_with_images(
            &format!("<w:p><w:r>{drawing}</w:r></w:p>"),
            &relation("picture", target),
            &[(name, Some("image/png"), PNG)],
        );
        assert!(crate::decode_docx(&bytes).is_err());
    }
    for drawing in [
        drawing.replace("<a:blip", "<w:ins/><a:blip"),
        drawing.replace("<a:blip", "<!DOCTYPE x><a:blip"),
        drawing.replace(
            "http://schemas.openxmlformats.org/drawingml/2006/main",
            "http://purl.oclc.org/ooxml/drawingml/main",
        ),
    ] {
        assert!(
            crate::decode_docx(&package(&drawing, Some("image/png"), "photo.png", PNG)).is_err()
        );
    }
    let opaque = docx::package_with_images(
        &format!("<w:p><w:r>{drawing}</w:r></w:p>"),
        &relation("picture", "photo.png"),
        &[("photo.png", Some("image/png"), PNG), ("photo.png/", None, b"")],
    );
    assert!(matches!(crate::decode_docx(&opaque), Err(crate::DocxError::OpaquePart { .. })));
    let ambiguous = docx::package_with_images(
        &format!("<w:p><w:r>{drawing}</w:r></w:p>"),
        &relation("picture", "mimetype"),
        &[("mimetype", Some("image/png"), PNG), ("MIMETYPE", None, PNG)],
    );
    assert!(matches!(crate::decode_docx(&ambiguous), Err(crate::DocxError::AmbiguousPart { .. })));
    // Corrupt the stored image payload without updating its CRC.
    let mut bytes = package(&drawing, Some("image/png"), "photo.png", PNG);
    let index = bytes.windows(PNG.len()).position(|b| b == PNG).unwrap();
    bytes[index] ^= 1;
    assert!(crate::decode_docx(&bytes).is_err());
    let oversized = vec![0; 50 * 1024 * 1024 + 1];
    let bytes = package(&drawing, Some("image/png"), "photo.png", &oversized);
    assert!(crate::decode_docx(&bytes).is_err());
}

// 이것을 실패시키는 것: 원본 part 확인을 없애고 다른 part의 rId를 main 관계로 해석.
#[test]
fn inline_picture_relationship_scope_must_match_source_part() {
    use super::{images, Location};
    use crate::xml::{self, TextBudget, XmlEvent};
    let drawing = docx::inline_picture("picture", "914400", "457200");
    let bytes = package(&drawing, Some("image/png"), "photo.png", PNG);
    let mut package = crate::package::DocxPackage::open(&bytes).unwrap();
    let relations = package.relationships.iter().cloned().map(|r| (r.id.clone(), r)).collect();
    let mut state = images::Drawing::new(Location { name: "drawing".into(), ordinal: 5 });
    let mut depth = 0;
    xml::walk(drawing.replace("<w:drawing ", "<w:drawing xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main' ").as_bytes(), "body.xml", &mut TextBudget::default(), |event| {
        match event {
            XmlEvent::Start(e) => { if depth > 0 { state.start(&e, "body.xml")?; } depth += 1; },
            XmlEvent::End => { depth -= 1; if depth > 0 { state.end(); } },
            XmlEvent::Text(_) => {},
        }
        Ok(())
    }).unwrap();
    let mut images = images::Images::default();
    assert!(images.load(&state, "header.xml", &relations, &mut package, &mut Vec::new()).is_err());
    assert_eq!(images.store.len(), 0);
}
