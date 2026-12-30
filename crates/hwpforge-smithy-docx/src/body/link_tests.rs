use super::{image_tests::docx, tests::rewrite};
use crate::{decode_docx, DocxDecoded};
use hwpforge_core::{Control, RunContent};
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
fn relationship(id: &str, target: &str) -> String {
    format!(
        "<Relationship Id='{id}' Type='{R}/hyperlink' Target='{target}' TargetMode='External'/>"
    )
}
fn link(id: &str, content: &str) -> String {
    format!("<w:hyperlink xmlns:r='{R}' r:id='{id}'>{content}</w:hyperlink>")
}
fn run(text: &str) -> String {
    format!("<w:r><w:t>{text}</w:t></w:r>")
}
fn decode(content: &str, relationships: &str) -> DocxDecoded {
    decode_docx(&docx::package_with_defaults(content, relationships)).unwrap()
}
fn hyperlink(run: &hwpforge_core::Run) -> (&str, &str) {
    match &run.content {
        RunContent::Control(c) => match c.as_ref() {
            Control::Hyperlink { url, text } => (url, text),
            c => panic!("unexpected control: {c:?}"),
        },
        c => panic!("expected hyperlink: {c:?}"),
    }
}
fn target_losses(d: &DocxDecoded) -> u64 {
    d.warnings.iter().filter(|w| w.loss() == "hyperlink_target").map(|w| w.count()).sum()
}
fn anchored_link(target: Option<&str>, anchor: &str) -> DocxDecoded {
    let id = if target.is_some() { "r:id='a'" } else { "" };
    decode(
        &format!(
            "<w:p><w:hyperlink xmlns:r='{R}' {id} w:anchor='{anchor}'>{}</w:hyperlink></w:p><w:sectPr><w:pgSz w:w='11906' w:h='16838'/><w:pgMar w:top='1440' w:bottom='1440' w:left='1440' w:right='1440' w:header='720' w:footer='720' w:gutter='0'/></w:sectPr>",
            run("saved")
        ),
        &target.map_or_else(String::new, |url| relationship("a", url)),
    )
}
// 이것을 실패시키는 것: https의 anchor를 거부하거나 합치지 않고, 주소의 대소문자·경로·이스케이프를 정규화한다.
#[test]
fn https_hyperlinks_join_external_anchors_literally() {
    for url in ["https://example.org/page", "HTTPS://Example.org/한글/../page?q=%2G&amp;x=%20"] {
        let d = anchored_link(Some(url), "part");
        let expected = format!("{}#part", url.replace("&amp;", "&"));
        assert_eq!(
            hyperlink(&d.document.sections()[0].paragraphs[0].runs[0]),
            (expected.as_str(), "saved")
        );
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    }
}
// 이것을 실패시키는 것: anchor 결합을 https에만 허용하여 http 주소의 위치를 버린다.
#[test]
fn http_hyperlinks_join_external_anchors() {
    let d = anchored_link(Some("http://example.org/page"), "part");
    assert_eq!(
        hyperlink(&d.document.sections()[0].paragraphs[0].runs[0]),
        ("http://example.org/page#part", "saved")
    );
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
}
// 이것을 실패시키는 것: 대상에 fragment가 있어도 anchor를 덧붙이거나 기존 fragment를 덮어쓴다.
#[test]
fn external_anchors_with_existing_fragments_keep_text_and_warn() {
    let d = anchored_link(Some("https://example.org/page#x"), "part");
    assert_eq!(d.document.sections()[0].paragraphs[0].runs[0].content.as_text(), Some("saved"));
    assert_eq!(target_losses(&d), 1);
}
// 이것을 실패시키는 것: anchor의 공백·제어 문자·역슬래시를 검사하지 않거나 #을 그대로 합친다.
#[test]
fn invalid_external_anchors_keep_text_and_warn() {
    for anchor in ["my part", r"a\b", "x#y", "a&#9;b", "a&#127;b", "a&#160;b"] {
        let d = anchored_link(Some("https://example.org/page"), anchor);
        let p = &d.document.sections()[0].paragraphs[0];
        assert_eq!(p.runs.len(), 1, "{anchor}");
        assert_eq!(p.runs[0].content.as_text(), Some("saved"), "{anchor}");
        assert_eq!(target_losses(&d), 1, "{anchor}");
    }
}
// 이것을 실패시키는 것: http/https 이외의 mailto 대상에도 anchor를 합치거나 원래 링크를 보존한다.
#[test]
fn mailto_hyperlinks_with_anchors_keep_text_and_warn() {
    let d = anchored_link(Some("mailto:a@example.org"), "part");
    assert_eq!(d.document.sections()[0].paragraphs[0].runs[0].content.as_text(), Some("saved"));
    assert_eq!(target_losses(&d), 1);
}
// 이것을 실패시키는 것: 관계 없는 anchor에서 문서 안 책갈피 링크를 합성한다.
#[test]
fn anchor_only_hyperlinks_keep_text_and_warn() {
    let d = anchored_link(None, "part");
    assert_eq!(d.document.sections()[0].paragraphs[0].runs[0].content.as_text(), Some("saved"));
    assert_eq!(target_losses(&d), 1);
}
// 이것을 실패시키는 것: 빈 anchor의 존재만으로 대상을 버리거나 주소 끝에 빈 fragment를 붙인다.
#[test]
fn empty_anchors_preserve_external_targets_unchanged() {
    for url in ["https://example.org/page", "https://example.org/page#x"] {
        let d = anchored_link(Some(url), "");
        assert_eq!(hyperlink(&d.document.sections()[0].paragraphs[0].runs[0]), (url, "saved"));
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    }
}
// 이것을 실패시키는 것: 링크 판정이나 본문 처리가 공용 중립 판정을 쓰지 않아 표식을 복잡성/손실로 취급.
#[test]
fn neutral_markers_preserve_simple_hyperlinks() {
    let plain = decode(
        &format!("<w:p>{}</w:p>", link("a", &run("saved"))),
        &relationship("a", "https://example.org"),
    );
    let warnings = |d: &DocxDecoded| {
        d.warnings
            .iter()
            .map(|w| (w.code(), w.loss().to_owned(), w.action().to_owned(), w.count()))
            .collect::<Vec<_>>()
    };
    for (name, content) in [
        (
            "proofErr",
            format!(
                "<w:proofErr w:type='spellStart'/>{}<w:proofErr w:type='spellEnd'/>",
                run("saved")
            ),
        ),
        (
            "bookmarks",
            format!(
                "<w:bookmarkStart w:id='1' w:name='_GoBack'/>{}<w:bookmarkEnd w:id='1'/>",
                run("saved")
            ),
        ),
        (
            "lastRenderedPageBreak",
            "<w:r><w:lastRenderedPageBreak/><w:t>saved</w:t></w:r>".to_owned(),
        ),
        (
            "permissions",
            format!(
                "<w:permStart w:id='1' w:edGrp='everyone'/>{}<w:permEnd w:id='1'/>",
                run("saved")
            ),
        ),
    ] {
        let d = decode(
            &format!("<w:p>{}</w:p>", link("a", &content)),
            &relationship("a", "https://example.org"),
        );
        let p = &d.document.sections()[0].paragraphs[0];
        assert_eq!(p.runs.len(), 1, "{name}");
        assert_eq!(hyperlink(&p.runs[0]), ("https://example.org", "saved"), "{name}");
        assert_eq!(target_losses(&d), 0, "{name}");
        assert_eq!(warnings(&d), warnings(&plain), "{name}");
    }
}
// 이것을 실패시키는 것: 링크 안 사용자 책갈피의 손실 경고 생략 또는 링크 대상까지 제거.
#[test]
fn user_bookmarks_inside_links_warn_and_keep_the_target() {
    let content = format!(
        "<w:bookmarkStart w:id='1' w:name='mark'/>{}<w:bookmarkEnd w:id='1'/>",
        run("saved")
    );
    let d = decode(
        &format!("<w:p>{}</w:p>", link("a", &content)),
        &relationship("a", "https://example.org"),
    );
    let p = &d.document.sections()[0].paragraphs[0];
    assert_eq!(p.runs.len(), 1);
    assert_eq!(hyperlink(&p.runs[0]), ("https://example.org", "saved"));
    assert_eq!(target_losses(&d), 0);
    let bookmarks: Vec<_> = d.warnings.iter().filter(|w| w.loss() == "bookmark").collect();
    assert_eq!(bookmarks.len(), 1);
    assert_eq!(bookmarks[0].count(), 1);
}
// 이것을 실패시키는 것: 링크 미보존, 주소 정규화, 표시 텍스트 변경, 정상 관계의 미해석 경고.
#[test]
fn external_hyperlinks_preserve_literal_addresses_and_display_text() {
    for url in [
        "http://example.org",
        "https://example.org/p#part",
        "mailto:a@example.org",
        "HTTP://example.org/100%",
        "MAILTO:a@example.org",
        "https://한글.example/경로?q=%2G&amp;x=%20",
    ] {
        let content = "<w:r><w:t xml:space='preserve'> A &amp; B &lt; C 한글 &#x1F600; </w:t><w:tab/><w:t><![CDATA[X]]></w:t><w:br/><w:t>Z</w:t></w:r>";
        let d = decode(&format!("<w:p>{}</w:p>", link("a", content)), &relationship("a", url));
        let p = &d.document.sections()[0].paragraphs[0];
        assert_eq!(p.runs.len(), 1);
        assert_eq!(
            hyperlink(&p.runs[0]),
            (url.replace("&amp;", "&").as_str(), " A & B < C 한글 😀 \tX\nZ")
        );
        assert_eq!(target_losses(&d), 0, "{url}");
        assert!(!d.warnings.iter().any(|w| w.loss() == "uninterpreted_part"));
    }
}
// 이것을 실패시키는 것: 상대/금지 주소 허용, authority와 수신자 검사 제거, 내부 관계 또는 anchor 합성.
#[test]
fn unsupported_hyperlink_targets_keep_runs_and_warn() {
    for url in [
        "relative",
        "example.org",
        "http://",
        "https:///path",
        "https://?q=x",
        "mailto:",
        "mailto:?subject=x",
        "mailto:#fragment",
        "ftp://example.org",
        "javascript:alert(1)",
        "https://a/a b",
        "https://a/&#9;b",
        "https://a/&#127;b",
        "https://a/&#160;b",
        "https://a/\\b",
    ] {
        let d =
            decode(&format!("<w:p>{}</w:p>", link("a", &run("saved"))), &relationship("a", url));
        assert_eq!(
            d.document.sections()[0].paragraphs[0].runs[0].content.as_text(),
            Some("saved"),
            "{url}"
        );
        assert_eq!(target_losses(&d), 1, "{url}");
    }
}
fn text(p: &hwpforge_core::Paragraph) -> String {
    p.runs
        .iter()
        .filter_map(|r| match &r.content {
            RunContent::Text(t) => Some(t.as_str()),
            RunContent::Control(c) => match c.as_ref() {
                Control::Hyperlink { text, .. } => Some(text.as_str()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}
// 이것을 실패시키는 것: 원본 입력 ID로 모양 비교, 직접 override 또는 상속 무시, 실제 혼합 모양 병합.
#[test]
fn hyperlink_eligibility_uses_effective_character_shapes() {
    let base = run("A");
    let variants = [
        ("<w:r><w:rPr><w:b w:val='0'/></w:rPr><w:t>B</w:t></w:r>", true),
        ("<w:r><w:rPr><w:rStyle w:val='child'/></w:rPr><w:t>B</w:t></w:r>", true),
        ("<w:r><w:rPr><w:rStyle w:val='bold'/><w:b w:val='0'/></w:rPr><w:t>B</w:t></w:r>", true),
        ("<w:r><w:rPr><w:b/></w:rPr><w:t>B</w:t></w:r>", false),
        ("<w:r><w:rPr><w:sz w:val='22'/></w:rPr><w:t>B</w:t></w:r>", false),
    ];
    for (other, keep) in variants {
        let source = docx::package_with_defaults(
            &format!("<w:p>{}</w:p>", link("a", &(base.clone() + other))),
            &relationship("a", "https://example.org"),
        );
        let source = rewrite(&source, "styles.xml", |s| {
            s.replace("</w:styles>", "<w:style w:type='character' w:styleId='plain'><w:rPr><w:b w:val='0'/></w:rPr></w:style><w:style w:type='character' w:styleId='child'><w:basedOn w:val='plain'/></w:style><w:style w:type='character' w:styleId='bold'><w:rPr><w:b/></w:rPr></w:style></w:styles>")
        });
        let d = decode_docx(&source).unwrap();
        let p = &d.document.sections()[0].paragraphs[0];
        assert_eq!(text(p), "AB");
        assert_eq!(target_losses(&d), u64::from(!keep), "{other}");
        if keep {
            assert_eq!(hyperlink(&p.runs[0]), ("https://example.org", "AB"));
            assert_eq!(p.runs.len(), 1);
        } else {
            assert_eq!(p.runs.len(), 2);
            assert_ne!(p.runs[0].char_shape_id, p.runs[1].char_shape_id);
        }
    }
    let d = decode(
        &format!(
            "<w:p>{}{}{}</w:p>",
            run("before"),
            link("a", "<w:r><w:rPr><w:b/><w:sz w:val='28'/></w:rPr><w:t>styled</w:t></w:r>"),
            run("after")
        ),
        &relationship("a", "https://example.org"),
    );
    let p = &d.document.sections()[0].paragraphs[0];
    assert_eq!(p.runs.len(), 3);
    assert_eq!(hyperlink(&p.runs[1]).1, "styled");
    assert_ne!(p.runs[0].char_shape_id, p.runs[1].char_shape_id);
    let shape = &d.registry.char_shapes[p.runs[1].char_shape_id.get()];
    assert!(shape.bold);
    assert_eq!(shape.size.as_i32(), 1400);
}
fn table(content: &str) -> String {
    format!("<w:tbl><w:tblGrid><w:gridCol w:w='2400'/></w:tblGrid><w:tr><w:tc>{content}</w:tc></w:tr></w:tbl>")
}
// 이것을 실패시키는 것: 표/중첩 칸 경로 누락, 링크 치환을 최종 모양·높이 측정보다 앞에 수행, 번호 상태 변경.
#[test]
fn hyperlinks_share_body_cell_and_numbered_paragraph_paths() {
    let defs = "<w:abstractNum w:abstractNumId='1'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/><w:rPr><w:rFonts w:ascii='Cambria' w:hAnsi='Cambria'/><w:sz w:val='32'/></w:rPr></w:lvl></w:abstractNum><w:num w:numId='1'><w:abstractNumId w:val='1'/></w:num>";
    let ppr = "<w:pPr><w:numPr><w:ilvl w:val='0'/><w:numId w:val='1'/></w:numPr><w:spacing w:line='240' w:lineRule='auto'/><w:rPr><w:rFonts w:ascii='Cambria' w:hAnsi='Cambria'/><w:sz w:val='28'/></w:rPr></w:pPr>";
    for numbered in [false, true] {
        for url in ["https://example.org", "mailto:a@example.org", "relative"] {
            for depth in 0..3 {
                let content = run("before") + &link("a", &(run("A") + &run("B"))) + &run("after");
                let plain = run("before") + &run("A") + &run("B") + &run("after");
                let make = |content: &str| {
                    let mut body =
                        format!("<w:p>{}{content}</w:p>", if numbered { ppr } else { "" });
                    for _ in 0..depth {
                        body = table(&body);
                    }
                    let source = docx::package_with_numbering(&body, defs);
                    let source = rewrite(&source, "body.xml", |s| {
                        s.replace("<w:r>", "<w:r><w:rPr><w:rFonts w:ascii='Cambria' w:hAnsi='Cambria'/><w:sz w:val='22'/></w:rPr>")
                    });
                    rewrite(&source, "_rels/body.xml.rels", |s| {
                        s.replace(
                            "</Relationships>",
                            &(relationship("a", url) + "</Relationships>"),
                        )
                    })
                };
                let d = decode_docx(&make(&content)).unwrap();
                let baseline = decode_docx(&make(&plain)).unwrap();
                let mut found = false;
                for p in &d.document.sections()[0].paragraphs {
                    p.for_each_paragraph(|p| {
                        if text(p) == "beforeABafter" {
                            assert!(!found);
                            found = true;
                            assert_eq!(
                                d.registry.para_shapes[p.para_shape_id.get()].list.is_some(),
                                numbered
                            );
                            if url != "relative" {
                                assert_eq!(hyperlink(&p.runs[1]), (url, "AB"));
                                assert_eq!(p.runs.len(), 3);
                            } else {
                                assert_eq!(p.runs.len(), 4);
                            }
                        }
                    });
                }
                assert!(found);
                assert_eq!(target_losses(&d), u64::from(url == "relative"));
                assert_eq!(d.registry.para_shapes, baseline.registry.para_shapes);
                assert_eq!(d.registry.numberings, baseline.registry.numberings);
                // Cell minima and marker compensation are measured from the same source runs.
                let heights = |d: &DocxDecoded| {
                    d.document.sections()[0]
                        .paragraphs
                        .iter()
                        .flat_map(|p| &p.runs)
                        .filter_map(|r| match &r.content {
                            RunContent::Table(t) => Some(t.rows.clone()),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                };
                // Compare the outer row geometry separately from intentional text/control differences.
                for (a, b) in heights(&d).iter().zip(heights(&baseline)) {
                    assert_eq!(
                        a.iter().map(|r| r.height).collect::<Vec<_>>(),
                        b.iter().map(|r| r.height).collect::<Vec<_>>()
                    );
                }
            }
        }
    }
}
// 이것을 실패시키는 것: 관계 ID/종류/외부 조건 생략, anchor/docLocation 합성, 패키지 안전 오류를 경고로 낮춤.
#[test]
fn hyperlink_relationship_and_anchor_boundaries() {
    let content = format!("<w:p>{}</w:p>", link("a", &run("saved")));
    for rels in [
        String::new(),
        relationship("other", "https://example.org"),
        relationship("a", "https://example.org").replace("/hyperlink'", "/unknown'"),
        format!("<Relationship Id='a' Type='{R}/hyperlink' Target='inside.xml'/>"),
        // The target is never read, so leaving the package is only a lost link.
        format!("<Relationship Id='a' Type='{R}/hyperlink' Target='../../outside.xml'/>"),
    ] {
        let d = decode(&content, &rels);
        assert_eq!(target_losses(&d), 1);
        assert_eq!(d.document.sections()[0].paragraphs[0].runs[0].content.as_text(), Some("saved"));
    }
    for attributes in [
        "w:anchor='part'",
        "w:docLocation='part'",
        "w:anchor=''",
        "w:anchor='part' r:id='a'",
        "w:docLocation='part' r:id='a'",
    ] {
        let d = decode(
            &format!(
                "<w:p><w:hyperlink xmlns:r='{R}' {attributes}>{}</w:hyperlink></w:p>",
                run("saved")
            ),
            &relationship("a", "https://example.org/path#part"),
        );
        assert_eq!(target_losses(&d), 1);
    }
    for rels in [
        relationship("a", ""),
        relationship("a", "https://example.org") + &relationship("a", "https://other.org"),
    ] {
        assert!(decode_docx(&docx::package_with_defaults(&content, &rels)).is_err());
    }
    let d = decode(
        &link("a", &format!("<w:p>{}</w:p>", run("saved"))),
        &relationship("a", "https://example.org"),
    );
    assert_eq!(target_losses(&d), 1);
    assert_eq!(d.document.sections()[0].paragraphs[0].runs[0].content.as_text(), Some("saved"));
    let d = decode("<w:p/>", &relationship("unused", "https://example.org"));
    assert!(!d.warnings.iter().any(|w| w.loss() == "uninterpreted_part"));
}
// 이것을 실패시키는 것: 그림/필드/제외 객체/중첩/나누기의 복잡성 흔적 삭제, 비선택 Choice 누출.
#[test]
fn complex_hyperlinks_keep_saved_content_without_partial_linking() {
    let cases = [
        (format!("{}<w:r><w:drawing/></w:r>{}", run("A"), run("B")), "AB", 1),
        (format!("{}<w:r><w:object/></w:r>{}", run("A"), run("B")), "AB", 1),
        (
            format!(
                "{}<w:fldSimple w:instr='DATE'>{}</w:fldSimple>{}",
                run("A"),
                run("7"),
                run("B")
            ),
            "A7B",
            1,
        ),
        (format!("{}{}{}", run("A"), link("a", &run("N")), run("B")), "ANB", 2),
    ];
    for (content, expected, count) in cases {
        let d = decode(
            &format!("<w:p>{}</w:p>", link("a", &content)),
            &relationship("a", "https://example.org"),
        );
        assert_eq!(target_losses(&d), count);
        assert_eq!(text(&d.document.sections()[0].paragraphs[0]), expected);
        assert!(d.document.sections()[0].paragraphs[0]
            .runs
            .iter()
            .all(|r| !matches!(r.content, RunContent::Control(_))));
    }
    for kind in ["page", "column"] {
        let content = run("A") + &format!("<w:r><w:br w:type='{kind}'/></w:r>") + &run("B");
        let d = decode(
            &format!("<w:p>{}</w:p>", link("a", &content)),
            &relationship("a", "https://example.org"),
        );
        assert_eq!(
            d.document.sections()[0].paragraphs.iter().map(text).collect::<Vec<_>>(),
            ["A", "B"]
        );
        assert_eq!(target_losses(&d), 1);
    }
    let field = format!(
        "<w:p><w:fldSimple w:instr='HYPERLINK ignored'>{}</w:fldSimple></w:p>",
        link("a", &run("saved"))
    );
    let d = decode(&field, &relationship("a", "https://example.org"));
    assert_eq!(
        hyperlink(&d.document.sections()[0].paragraphs[0].runs[0]),
        ("https://example.org", "saved")
    );
    assert_eq!(target_losses(&d), 0);
    assert!(d.warnings.iter().any(|w| w.loss() == "field_function"));
    let command = format!("<w:p><w:r><w:fldChar w:fldCharType='begin'/><w:instrText>REF</w:instrText></w:r>{}<w:r><w:fldChar w:fldCharType='separate'/><w:t>saved</w:t><w:fldChar w:fldCharType='end'/></w:r></w:p>", link("a", &run("hidden")));
    let d = decode(&command, &relationship("a", "https://example.org"));
    assert_eq!(target_losses(&d), 1);
    assert_eq!(text(&d.document.sections()[0].paragraphs[0]), "saved");
    let choice = format!("<mc:AlternateContent xmlns:mc='http://schemas.openxmlformats.org/markup-compatibility/2006'><mc:Choice><w:p>{}</w:p></mc:Choice><mc:Fallback><w:p>{}</w:p></mc:Fallback></mc:AlternateContent>", link("a", &run("hidden")), run("saved"));
    let d = decode(&choice, &relationship("a", "https://example.org"));
    assert_eq!(target_losses(&d), 0);
    assert_eq!(d.document.sections()[0].paragraphs.iter().map(text).collect::<Vec<_>>(), ["saved"]);
}
// 이것을 실패시키는 것: 치환을 앞에서 수행, 성공 위치를 첫 실패 위치로 사용, 지연 경고 순서/반복 count 손실.
#[test]
fn repeated_links_preserve_ranges_first_failure_and_warning_order() {
    let good = link("a", &(run("A") + &run("B")));
    let bad = link("missing", "<w:r w:unknown='1'><w:t>lost</w:t></w:r>");
    let body = format!(
        "<w:p>{good}{bad}{good}{}{good}</w:p><w:p>{bad}</w:p>",
        link("missing", &run("lost"))
    );
    let d = decode(&body, &relationship("a", "https://example.org"));
    let p = &d.document.sections()[0].paragraphs[0];
    assert_eq!(p.runs.len(), 5);
    for i in [0, 2, 4] {
        assert_eq!(hyperlink(&p.runs[i]), ("https://example.org", "AB"));
    }
    let w = d.warnings.iter().find(|w| w.loss() == "hyperlink_target").unwrap();
    assert_eq!(
        (w.code(), w.action(), w.count(), w.part(), w.location()),
        ("DOCX_LINK_TARGET_OMITTED", "keep_text", 3, Some("body.xml"), Some("hyperlink#9"))
    );
    let losses: Vec<_> = d
        .warnings
        .iter()
        .filter(|w| ["hyperlink_target", "unsupported_attribute"].contains(&w.loss()))
        .map(|w| w.loss())
        .collect();
    assert_eq!(losses, ["hyperlink_target", "unsupported_attribute"]);
}
// 이것을 실패시키는 것: tooltip/tgtFrame을 무경고 손실, 빈 속성이나 중립 history에 경고.
#[test]
fn preserved_hyperlinks_report_only_present_auxiliary_behaviour() {
    for (attributes, count) in [
        ("", 0),
        ("w:tooltip='' w:tgtFrame=''", 0),
        ("w:tooltip='tip'", 1),
        ("w:tgtFrame='_blank'", 1),
        ("w:history=''", 0),
        ("w:history='0'", 0),
        ("w:history='1'", 0),
        ("w:tooltip='tip' w:tgtFrame='_blank' w:history='1'", 2),
    ] {
        let content =
            link("a", &run("saved")).replace(" r:id='a'", &format!(" r:id='a' {attributes}"));
        let d = decode(&format!("<w:p>{content}</w:p>"), &relationship("a", "https://example.org"));
        assert_eq!(target_losses(&d), 0);
        let p = &d.document.sections()[0].paragraphs[0];
        assert_eq!(p.runs.len(), 1);
        assert_eq!(hyperlink(&p.runs[0]), ("https://example.org", "saved"));
        let warnings: Vec<_> =
            d.warnings.iter().filter(|w| w.loss() == "unsupported_attribute").collect();
        if count == 0 {
            assert!(warnings.is_empty());
        } else {
            assert_eq!(warnings.len(), 1);
            assert_eq!(
                (warnings[0].code(), warnings[0].action(), warnings[0].count()),
                ("DOCX_ATTRIBUTE_OMITTED", "ignore", count)
            );
        }
    }
}
// 이것을 실패시키는 것: 본문 관계를 머리말/꼬리말에 재사용, 부속 링크 확대, 그림 원본 발생의 중복 경고.
#[test]
fn ancillary_links_and_picture_actions_keep_separate_source_losses() {
    let selected = link("same", &run("ancillary"));
    let h = format!("<w:hdr xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><w:p>{selected}</w:p></w:hdr>");
    let f = h.replace("w:hdr", "w:ftr");
    let body = format!("<w:p>{}</w:p><w:sectPr><w:headerReference xmlns:r='{R}' w:type='default' r:id='header'/><w:footerReference xmlns:r='{R}' w:type='default' r:id='footer'/></w:sectPr>", link("same", &run("body")));
    let rels = relationship("same", "https://example.org")+&format!("<Relationship Id='header' Type='{R}/header' Target='h.xml'/><Relationship Id='footer' Type='{R}/footer' Target='f.xml'/>");
    let d = decode_docx(&docx::package_with_images(
        &body,
        &rels,
        &[
            (
                "h.xml",
                Some("application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"),
                h.as_bytes(),
            ),
            (
                "f.xml",
                Some("application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"),
                f.as_bytes(),
            ),
        ],
    ))
    .unwrap();
    assert_eq!(
        hyperlink(&d.document.sections()[0].paragraphs[0].runs[0]),
        ("https://example.org", "body")
    );
    assert_eq!(
        d.document.sections()[0].headers[0].paragraphs[0].runs[0].content.as_text(),
        Some("ancillary")
    );
    assert_eq!(
        d.document.sections()[0].footers[0].paragraphs[0].runs[0].content.as_text(),
        Some("ancillary")
    );
    assert_eq!(target_losses(&d), 2);
    let drawing = docx::inline_picture("pic", "914400", "457200");
    for action in [false, true] {
        let drawing = if action {
            drawing.replace(
                "<pic:cNvPr id='0' name='image'/>",
                "<pic:cNvPr id='0' name='image'><a:hlinkClick r:id='same'/></pic:cNvPr>",
            )
        } else {
            drawing.clone()
        };
        let body = format!("<w:p>{}</w:p>", link("same", &format!("<w:r>{drawing}</w:r>")));
        let rels = relationship("same", "https://example.org")
            + &format!("<Relationship Id='pic' Type='{R}/image' Target='p.png'/>");
        let d = decode_docx(&docx::package_with_images(
            &body,
            &rels,
            &[("p.png", Some("image/png"), b"\x89PNG\r\n\x1a\n")],
        ))
        .unwrap();
        assert_eq!(d.image_store.len(), 1);
        assert_eq!(target_losses(&d), 1 + u64::from(action));
        assert!(matches!(
            d.document.sections()[0].paragraphs[0].runs[0].content,
            RunContent::Image(_)
        ));
    }
}
// 이것을 실패시키는 것: 빈 링크 합성, 경계 빈 run까지 삭제, 값 한도 초과를 허용하거나 원문을 trim.
#[test]
fn hyperlink_empty_runs_and_value_limits_keep_existing_boundaries() {
    for content in [String::new(), run(""), run("") + &run("")] {
        let d = decode(
            &format!("<w:p>{}</w:p>", link("a", &content)),
            &relationship("a", "https://example.org"),
        );
        let p = &d.document.sections()[0].paragraphs[0];
        assert_eq!(target_losses(&d), 1);
        assert_eq!(p.runs.len(), 1);
        assert_eq!(p.runs[0].content.as_text(), Some(""));
    }
    let d = decode(
        &format!(
            "<w:p>{}{}{}</w:p>",
            run(""),
            link("a", &(run("") + &run("A") + &run(""))),
            run("")
        ),
        &relationship("a", "https://example.org"),
    );
    let runs = &d.document.sections()[0].paragraphs[0].runs;
    assert_eq!(runs.len(), 3);
    assert_eq!(hyperlink(&runs[1]).1, "A");
    let limit = super::xml::MAX_VALUE_BYTES;
    for len in [limit - 1, limit + 1] {
        let bytes = docx::package_with_defaults(
            &format!("<w:p>{}</w:p>", link("a", &run(&"A".repeat(len)))),
            &relationship("a", "https://example.org"),
        );
        let result = decode_docx(&bytes);
        if len < limit {
            let d = result.unwrap();
            assert_eq!(hyperlink(&d.document.sections()[0].paragraphs[0].runs[0]).1.len(), len);
        } else {
            assert!(matches!(result, Err(crate::DocxError::Limit { .. })));
        }
    }
}
// 이것을 실패시키는 것: 반복 관계의 URL 복제량을 제한하지 않거나 문단마다 복제 예산 초기화.
#[test]
fn repeated_hyperlink_targets_share_candidates_and_bound_materialized_bytes() {
    let url = "https://example.org/".to_owned() + &"a".repeat(super::xml::MAX_VALUE_BYTES - 20);
    let rel = relationship("a", &url);
    for count in [64, 65] {
        let body = format!("<w:p>{}</w:p>", link("a", &run("A"))).repeat(count);
        let result = decode_docx(&docx::package_with_defaults(&body, &rel));
        if count == 64 {
            let d = result.unwrap();
            assert_eq!(d.document.sections()[0].paragraphs.len(), count);
            assert_eq!(hyperlink(&d.document.sections()[0].paragraphs[count - 1].runs[0]).0, url);
        } else {
            assert!(matches!(
                result,
                Err(crate::DocxError::Limit { resource: "expanded hyperlink target bytes", .. })
            ));
        }
    }
}

// 이것을 실패시키는 것: 문단 조각/나누기 검색 경계 오류, 뒤 링크 좌표 이동, 앞뒤 run 순서 변경.
#[test]
fn repeated_links_between_breaks_keep_each_fragment_range() {
    let mut content = String::new();
    for i in 0..64 {
        if i % 2 == 0 {
            content.push_str(&run("start"));
            content.push_str(&run("&gt;"));
        }
        content.push_str(&link("a", &(run("A") + &run("B"))));
        content.push_str(&link("a", &(run("C") + &run("D"))));
        if i % 2 == 0 {
            content.push_str(&run("&lt;"));
            content.push_str(&run("end"));
        }
        if i != 63 {
            content.push_str("<w:r><w:br w:type='page'/></w:r>");
        }
    }
    let d = decode(&format!("<w:p>{content}</w:p>"), &relationship("a", "https://example.org"));
    assert_eq!(d.document.sections()[0].paragraphs.len(), 64);
    assert_eq!(target_losses(&d), 0);
    for (index, p) in d.document.sections()[0].paragraphs.iter().enumerate() {
        assert_eq!(text(p), if index % 2 == 0 { "start>ABCD<end" } else { "ABCD" });
        let links:Vec<_>=p.runs.iter().filter(|r|matches!(&r.content,RunContent::Control(c) if matches!(c.as_ref(),Control::Hyperlink {..}))).collect();
        assert_eq!(links.len(), 2);
        assert_eq!(hyperlink(links[0]).1, "AB");
        assert_eq!(hyperlink(links[1]).1, "CD");
    }
}

// 이것을 실패시키는 것: anchor 길이를 보존 예산에서 빼거나 결합하지 않는다.
#[test]
fn retained_anchors_count_the_joined_target_before_materialization() {
    let url = "https://example.org/".to_owned() + &"a".repeat(super::xml::MAX_VALUE_BYTES - 22);
    let rel = relationship("a", &url);
    let link =
        format!("<w:hyperlink xmlns:r='{R}' r:id='a' w:anchor='xyz'>{}</w:hyperlink>", run("A"));
    for count in [63, 64] {
        let body = format!("<w:p>{link}</w:p>").repeat(count);
        let result = decode_docx(&docx::package_with_defaults(&body, &rel));
        if count == 63 {
            let d = result.unwrap();
            assert_eq!(
                hyperlink(&d.document.sections()[0].paragraphs[0].runs[0]).0,
                format!("{url}#xyz")
            );
        } else {
            assert!(matches!(
                result,
                Err(crate::DocxError::Limit { resource: "expanded hyperlink target bytes", .. })
            ));
        }
    }
}
