use crate::{DocxDecoded, DocxWarning};
use hwpforge_core::{
    image::{Image, ImageFormat},
    RunContent,
};
#[path = "../../../hwpforge/tests/support/docx.rs"]
pub(super) mod docx;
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

fn table_cell(content: &str, properties: &str) -> String {
    format!("<w:tc><w:tcPr><w:tcMar><w:top w:w='0'/><w:bottom w:w='0'/><w:left w:w='0'/><w:right w:w='0'/></w:tcMar>{properties}</w:tcPr>{content}</w:tc>")
}
fn table(rows: &str) -> String {
    format!("<w:tbl><w:tblPr><w:tblW w:w='2000' w:type='dxa'/></w:tblPr><w:tblGrid><w:gridCol w:w='1000'/><w:gridCol w:w='1000'/></w:tblGrid>{rows}</w:tbl>")
}
fn decode_table(body: &str) -> DocxDecoded {
    crate::decode_docx(&docx::package_with_images(
        body,
        &(relation("picture", "photo.png") + &relation("portrait", "photo.jpg")),
        &[("photo.png", Some("image/png"), PNG), ("photo.jpg", Some("image/jpeg"), JPEG)],
    ))
    .unwrap()
}
fn tables(d: &DocxDecoded) -> Vec<hwpforge_core::Table> {
    let mut tables = Vec::new();
    d.document.for_each_table(|t| tables.push(t.clone()));
    tables
}
// 이것을 실패시키는 것: 그림 높이 합산, 줄바꿈 때 그림 하한 초기화/합산 누락, atLeast를 fixed로 취급.
#[test]
fn inline_picture_cell_minimum_uses_max_per_line_and_sum_between_lines() {
    let tall = docx::inline_picture("portrait", "822960", "1097280");
    let short = docx::inline_picture("picture", "914400", "457200");
    for (spacing, separate, expected) in [
        ("<w:spacing w:before='0' w:after='0' w:line='240' w:lineRule='auto'/>", "", 8640),
        ("<w:spacing w:before='0' w:after='0' w:line='240' w:lineRule='atLeast'/>", "", 8640),
        ("<w:spacing w:before='0' w:after='0' w:line='240' w:lineRule='auto'/>", "<w:br/>", 12240),
        (
            "<w:spacing w:before='20' w:after='40' w:line='240' w:lineRule='auto'/>",
            "<w:br/>",
            12540,
        ),
    ] {
        let paragraph = format!("<w:p><w:pPr>{spacing}</w:pPr><w:r><w:t>A</w:t>{tall}{separate}{short}<w:t>B</w:t></w:r></w:p>");
        let d = decode_table(&table(&format!("<w:tr>{}</w:tr>", table_cell(&paragraph, ""))));
        let t = tables(&d).remove(0);
        assert_eq!(t.rows[0].height.unwrap().as_i32(), expected);
        assert_eq!(losses(&d), []);
        assert!(!t.frame.size_protect);
    }
    // A larger source text line remains a lower bound above a small image.
    let tiny = docx::inline_picture("picture", "64", "64");
    let paragraph = format!("<w:p><w:r><w:t>A</w:t>{tiny}</w:r></w:p>");
    let d = decode_table(&table(&format!("<w:tr>{}</w:tr>", table_cell(&paragraph, ""))));
    assert_eq!(tables(&d)[0].rows[0].height.unwrap().as_i32(), 1300);
}
// 이것을 실패시키는 것: 공유 exact 판정을 꺼서 그림 높이에 확장, <를 <=로 변경, 두 부족 조건의 경고 중복.
#[test]
fn inline_picture_exact_spacing_and_rows_warn_only_when_smaller() {
    let drawing = docx::inline_picture("picture", "914400", "457200");
    for rule in ["auto", "atLeast", "exact"] {
        for line in ["240", "720", "800"] {
            for row in [None, Some("600"), Some("720"), Some("800")] {
                let spacing = format!(
                    "<w:spacing w:before='0' w:after='0' w:line='{line}' w:lineRule='{rule}'/>"
                );
                let paragraph =
                    format!("<w:p><w:pPr>{spacing}</w:pPr><w:r>{drawing}{drawing}</w:r></w:p>");
                let row_pr = row
                    .map(|h| format!("<w:trPr><w:trHeight w:val='{h}' w:hRule='exact'/></w:trPr>"))
                    .unwrap_or_default();
                let d = decode_table(&table(&format!(
                    "<w:tr>{row_pr}{}</w:tr>",
                    table_cell(&paragraph, "")
                )));
                let expected = u64::from((rule == "exact" && line == "240") || row == Some("600"));
                let warnings: Vec<_> =
                    d.warnings.iter().filter(|w| w.loss() == "image_line_height").collect();
                assert_eq!(
                    warnings.iter().map(|w| w.count()).sum::<u64>(),
                    expected,
                    "{rule} {line} {row:?}"
                );
                if expected == 1 {
                    assert_eq!(warnings[0].action(), "retain_spacing");
                    assert_eq!(warnings[0].code(), "DOCX_VALUE_APPROXIMATED");
                    assert!(warnings[0].location().unwrap().starts_with("p#"));
                }
                let t = tables(&d).remove(0);
                assert_eq!(t.frame.size_protect, row.is_some());
                if let Some(row) = row {
                    assert_eq!(t.rows[0].height.unwrap().as_i32(), row.parse::<i32>().unwrap() * 5);
                } else if rule == "exact" {
                    assert_eq!(
                        t.rows[0].height.unwrap().as_i32(),
                        line.parse::<i32>().unwrap() * 5
                    );
                }
            }
        }
    }
    for rule in ["auto", "atLeast"] {
        let paragraph = format!("<w:p><w:r>{drawing}</w:r></w:p>");
        let body = table(&format!(
            "<w:tr><w:trPr><w:trHeight w:val='240' w:hRule='{rule}'/></w:trPr>{}</w:tr>",
            table_cell(&paragraph, "")
        ));
        let d = decode_table(&body);
        assert_eq!(losses(&d), []);
        let t = tables(&d).remove(0);
        assert!(!t.frame.size_protect);
        assert_eq!(t.rows[0].height.unwrap().as_i32(), 3600);
    }
    let tall = docx::inline_picture("portrait", "822960", "1097280");
    let d = decode_table(&format!("<w:p><w:pPr><w:spacing w:line='720' w:lineRule='exact'/></w:pPr><w:r>{drawing}{tall}</w:r></w:p>"));
    assert_eq!(losses(&d), [("image_line_height", 1)]);
    let d = decode_table("<w:p><w:pPr><w:spacing w:line='240' w:lineRule='exact'/></w:pPr><w:r><w:t>A</w:t></w:r></w:p>");
    assert_eq!(losses(&d), []);
    // The same warning rule applies outside tables.
    let d = decode_table(&format!("<w:p><w:pPr><w:spacing w:line='240' w:lineRule='exact'/></w:pPr><w:r>{drawing}</w:r></w:p>"));
    assert_eq!(losses(&d), [("image_line_height", 1)]);
}
// 이것을 실패시키는 것: 마지막 조각 그림만 높이 비교에 포함, 원본 문단의 간격 진단 반환값 무시.
#[test]
fn inline_picture_before_page_break_warns_once_for_source_spacing() {
    let drawing = docx::inline_picture("picture", "914400", "457200");
    for tail in ["<w:t>B</w:t>".to_owned(), drawing.clone(), String::new()] {
        let paragraph = format!("<w:p><w:pPr><w:spacing w:line='240' w:lineRule='exact'/></w:pPr><w:r>{drawing}<w:br w:type='page'/>{tail}</w:r></w:p>");
        for body in
            [paragraph.clone(), table(&format!("<w:tr>{}</w:tr>", table_cell(&paragraph, "")))]
        {
            let d = decode_table(&format!("{body}<w:p><w:pPr><w:spacing w:line='240' w:lineRule='exact'/></w:pPr><w:r><w:t>C</w:t></w:r></w:p>"));
            assert_eq!(losses(&d), [("image_line_height", 1)], "{body}");
            assert_eq!(loss(&d, "image_line_height").code(), "DOCX_VALUE_APPROXIMATED");
        }
    }
}
// 이것을 실패시키는 것: 세로 병합 anchor의 그림 하한 누락, 같은 시작 행의 다른 셀 높이 누락.
#[test]
fn inline_picture_vertical_merge_reaches_anchor_and_retains_neighbor_height() {
    let drawing = docx::inline_picture("portrait", "822960", "1097280");
    let anchor =
        table_cell(&format!("<w:p><w:r>{drawing}</w:r></w:p>"), "<w:vMerge w:val='restart'/>");
    let neighbor = table_cell("<w:p><w:r><w:t>A</w:t></w:r></w:p>", "");
    let continuation = table_cell("<w:p/>", "<w:vMerge/>");
    let body = table(&format!("<w:tr>{anchor}{neighbor}</w:tr><w:tr>{continuation}{neighbor}</w:tr><w:tr>{continuation}{neighbor}</w:tr><w:tr>{continuation}{neighbor}</w:tr>"));
    let d = decode_table(&body);
    let t = tables(&d).remove(0);
    let cell = &t.rows[0].cells[0];
    assert_eq!(cell.row_span, 4);
    assert_eq!(cell.height.unwrap().as_i32(), 8640);
    assert_eq!(t.rows[0].cells[1].height.unwrap().as_i32(), 1300);
    assert!(
        matches!(&cell.paragraphs[0].runs[0].content, RunContent::Image(image) if image.format == ImageFormat::Jpeg && image.height.as_i32() == 8640)
    );
    assert_eq!(d.image_store.len(), 1);
}
// 이것을 실패시키는 것: continuation에서 그림 적재, orphan continuation의 그림 제외, 그림을 셀 폭에 축소.
#[test]
fn inline_picture_continuation_orphan_and_narrow_cell_keep_existing_boundaries() {
    let drawing = docx::inline_picture("picture", "914400", "457200");
    let paragraph = format!("<w:p><w:r>{drawing}</w:r></w:p>");
    for orphan in [false, true] {
        let start = if orphan {
            String::new()
        } else {
            format!("<w:tr>{}</w:tr>", table_cell("<w:p/>", "<w:vMerge w:val='restart'/>"))
        };
        let body = table(&format!("{start}<w:tr>{}</w:tr>", table_cell(&paragraph, "<w:vMerge/>")));
        let d = decode_table(&body);
        assert_eq!(d.image_store.len(), usize::from(orphan));
        if orphan {
            let t = tables(&d).remove(0);
            let RunContent::Image(image) = &t.rows[0].cells[0].paragraphs[0].runs[0].content else {
                panic!("image")
            };
            assert_eq!(image.width.as_i32(), 7200);
            assert_eq!(t.rows[0].cells[0].width.as_i32(), 5000);
        } else {
            assert!(d.warnings.iter().any(|w| w.loss() == "image_shape" && w.count() == 1));
        }
    }
    let nested = table(&format!("<w:tr>{}</w:tr>", table_cell(&paragraph, "")));
    let outer = table(&format!("<w:tr>{}</w:tr>", table_cell(&format!("{nested}{paragraph}"), "")));
    let d = decode_table(&format!("{outer}{paragraph}"));
    let ts = tables(&d);
    assert_eq!(ts.len(), 2);
    let inner = &ts[1].rows[0].cells[0].paragraphs[0];
    assert!(
        matches!(&inner.runs[0].content, RunContent::Image(image) if image.width.as_i32() == 7200)
    );
    let after = &d.document.sections()[0].paragraphs[0];
    assert!(matches!(after.runs[0].content, RunContent::Table(_)));
    assert!(matches!(after.runs.last().unwrap().content, RunContent::Image(_)));
    assert_eq!(d.image_store.len(), 1);
}

// 이것을 실패시키는 것: 이미지 때문에 번호 배정을 한 번 더 진행, before/after 중복, 이미지 run의 모양 재연결 누락.
#[test]
fn inline_picture_numbered_cell_keeps_list_and_source_spacing_once() {
    let drawing = docx::inline_picture("portrait", "822960", "1097280");
    let numbering = b"<w:numbering xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><w:abstractNum w:abstractNumId='0'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/><w:lvlJc w:val='left'/></w:lvl></w:abstractNum><w:num w:numId='7'><w:abstractNumId w:val='0'/></w:num></w:numbering>";
    let paragraph = format!("<w:p><w:pPr><w:numPr><w:ilvl w:val='0'/><w:numId w:val='7'/></w:numPr><w:spacing w:before='20' w:after='40' w:line='240' w:lineRule='auto'/></w:pPr><w:r><w:t>A</w:t>{drawing}</w:r></w:p>");
    let body = table(&format!("<w:tr>{}</w:tr>", table_cell(&paragraph, "")));
    let relations = relation("portrait", "photo.jpg") + "<Relationship Id='numbering' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering' Target='numbering.xml'/>";
    let d = crate::decode_docx(&docx::package_with_images(
        &body,
        &relations,
        &[
            ("photo.jpg", Some("image/jpeg"), JPEG),
            (
                "numbering.xml",
                Some(
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml",
                ),
                numbering,
            ),
        ],
    ))
    .unwrap();
    let t = tables(&d).remove(0);
    assert_eq!(t.rows[0].height.unwrap().as_i32(), 8940);
    let p = &t.rows[0].cells[0].paragraphs[0];
    assert!(d.registry.para_shapes[p.para_shape_id.get()].list.is_some());
    assert_eq!(p.runs.len(), 2);
    assert_eq!(p.runs[0].char_shape_id, p.runs[1].char_shape_id);
    assert!(p.runs[1].char_shape_id.get() < d.registry.char_shapes.len());
    let numbering = std::str::from_utf8(numbering)
        .unwrap()
        .replace("</w:lvl>", "<w:rPr><w:sz w:val='40'/></w:rPr></w:lvl>");
    let d = crate::decode_docx(&docx::package_with_images(
        &body,
        &relations,
        &[
            ("photo.jpg", Some("image/jpeg"), JPEG),
            (
                "numbering.xml",
                Some(
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml",
                ),
                numbering.as_bytes(),
            ),
        ],
    ))
    .unwrap();
    // 8640 image + 100 before + 200 after + 1300 original marker growth.
    assert_eq!(tables(&d)[0].rows[0].height.unwrap().as_i32(), 10240);
}

// 이것을 실패시키는 것: descr/title 또는 cNvPr 누락, 그림 하나의 중복 경고, 빈 설명 경고, 제외 그림 설명 경고.
#[test]
fn image_description_is_reported_only_for_preserved_pictures() {
    let normal = docx::inline_picture("picture", "914400", "457200");
    for (doc_attrs, pic_attrs, expected) in [
        ("descr='PRIVATE'", "", 1),
        ("title='PRIVATE'", "", 1),
        ("", "descr='PRIVATE'", 1),
        ("", "title='PRIVATE'", 1),
        ("descr='PRIVATE' title='PRIVATE'", "descr='PRIVATE' title='PRIVATE'", 1),
        ("descr=' &#32; ' title='  '", "descr=' ' title=' '", 0),
    ] {
        let drawing = normal
            .replace("<wp:docPr ", &format!("<wp:docPr {doc_attrs} "))
            .replace("<pic:cNvPr ", &format!("<pic:cNvPr {pic_attrs} "));
        let d = decode(&drawing, Some("image/png"), "photo.png", PNG);
        assert_eq!(picture(&d).format, ImageFormat::Png);
        let warnings: Vec<_> =
            d.warnings.iter().filter(|w| w.loss() == "image_description").collect();
        assert_eq!(warnings.len(), expected);
        if let Some(w) = warnings.first() {
            assert_eq!((w.code(), w.action(), w.count()), ("DOCX_CONTENT_OMITTED", "omit", 1));
            assert!(!w.message().contains("PRIVATE"));
        }
        let omitted = decode(&drawing, Some("image/png"), "photo.png", b"unsupported");
        assert!(!omitted.warnings.iter().any(|w| w.loss() == "image_description"));
        assert!(omitted.warnings.iter().any(|w| w.loss() == "image_format"));
    }
    let repeated = normal.replace("<wp:docPr ", "<wp:docPr descr='PRIVATE' ").repeat(2);
    let d = decode(&repeated, Some("image/png"), "photo.png", PNG);
    assert_eq!(loss(&d, "image_description").count(), 2);
}
