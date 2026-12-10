use hwpforge_blueprint::{
    builtins::{builtin_default, builtin_gov_proposal},
    inheritance::{resolve_template, TemplateProvider},
    markdown::{apply_markdown_heading_levels, resolve_markdown_style_names},
    registry::StyleRegistry,
    template::Template,
};
use hwpforge_core::{image::ImageStore, ParagraphListRef, StyleLookup};
use hwpforge_smithy_hwpx::{
    HancomStyleSet, HwpxDecoder, HwpxEncoder, HwpxRegistryBridge, HwpxStyleLookup,
};
use hwpforge_smithy_md::{MdDecoder, MdEncoder};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
};
#[path = "../../hwpforge-smithy-hwpx/tests/support/xml.rs"]
mod xml;
use xml::Element;

fn wire(md: &str, template: &Template, set: HancomStyleSet) -> Vec<u8> {
    let decoded = MdDecoder::decode(md, template).unwrap();
    let bridge = HwpxRegistryBridge::from_registry_with(&decoded.style_registry, set).unwrap();
    let doc = bridge.rebind_draft_document(decoded.document).unwrap().validate().unwrap();
    HwpxEncoder::encode(&doc, bridge.style_store(), &ImageStore::new()).unwrap()
}
fn part(bytes: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive.by_name(name).unwrap().read_to_string(&mut text).unwrap();
    text
}
fn nodes<'a>(node: &'a Element, name: &str) -> Vec<&'a Element> {
    let mut result = Vec::new();
    if node.name == name {
        result.push(node);
    }
    for child in &node.children {
        result.extend(nodes(child, name));
    }
    result
}

#[test]
fn selected_entries_join_wire_definitions_in_every_default_set() {
    // 이것을 실패시키는 것: decoder가 기본 개요 참조를 덧씌우거나 body 참조를 생략.
    for set in [HancomStyleSet::Classic, HancomStyleSet::Modern, HancomStyleSet::Latest] {
        let bytes = wire("# First\n\nBody\n\n## Second\n\nBody", &builtin_default().unwrap(), set);
        let header = Element::parse(&part(&bytes, "Contents/header.xml"));
        let section = Element::parse(&part(&bytes, "Contents/section0.xml"));
        let styles = nodes(&header, "hh:style");
        let shapes = nodes(&header, "hh:paraPr");
        let paragraphs = nodes(&section, "hp:p");
        assert_eq!(paragraphs.len(), 4);
        assert_eq!(nodes(&section, "hp:titleMark").len(), 2);
        for (i, (name, kind, level)) in [
            ("heading1", "OUTLINE", "0"),
            ("body", "NONE", "0"),
            ("heading2", "OUTLINE", "1"),
            ("body", "NONE", "0"),
        ]
        .into_iter()
        .enumerate()
        {
            let p = paragraphs[i];
            let style = styles[p.attr("styleIDRef").unwrap().parse::<usize>().unwrap()];
            assert_eq!(style.attr("name"), Some(name));
            assert_eq!(p.attr("paraPrIDRef"), style.attr("paraPrIDRef"));
            assert_eq!(p.find("hp:run").attr("charPrIDRef"), style.attr("charPrIDRef"));
            let shape = shapes[p.attr("paraPrIDRef").unwrap().parse::<usize>().unwrap()];
            assert_eq!(shape.find("hh:heading").attr("type"), Some(kind));
            assert_eq!(shape.find("hh:heading").attr("level"), Some(level));
        }
    }
}

#[test]
fn builtin_headings_keep_appearance_and_roundtrip_semantics() {
    // 이것을 실패시키는 것: 개요 적용 생략 또는 gov H4–H6 외형 override 제거.
    let md = "# One\n\n## Two\n\n### Three\n\n#### Four\n\n##### Five\n\n###### Six\n\nBody\n\n- [ ] task\n  - [x] nested";
    for (template, sizes) in [
        (builtin_default().unwrap(), [1600, 1400, 1200, 1200, 1200, 1200]),
        (builtin_gov_proposal().unwrap(), [1800, 1500, 1300, 1300, 1300, 1300]),
    ] {
        let decoded = MdDecoder::decode(md, &template).unwrap();
        for (i, p) in decoded.document.sections()[0].paragraphs.iter().take(6).enumerate() {
            let entry = decoded.style_registry.get_style(&format!("heading{}", i + 1)).unwrap();
            assert_eq!(p.style_ref, Some(entry.style_ref()));
            assert_eq!(p.para_shape_id, entry.para_shape_id);
            assert_eq!(
                decoded.style_registry.para_shape(p.para_shape_id).unwrap().list,
                Some(ParagraphListRef::Outline { level: i as u8 })
            );
            assert_eq!(
                decoded.style_registry.char_shape(entry.char_shape_id).unwrap().size.as_i32(),
                sizes[i]
            );
        }
        let lossy = MdEncoder::encode(&decoded.document.validate().unwrap(), &template).unwrap();
        assert_eq!(lossy.lines().find(|line| line.starts_with("######")), Some("###### Six"));
        assert_eq!(lossy.lines().find(|line| line.contains("nested")), Some("  - [x] nested"));
        let bytes = wire(md, &template, HancomStyleSet::Modern);
        let decoded = HwpxDecoder::decode(&bytes).unwrap();
        let lookup = HwpxStyleLookup::new(&decoded.style_store, &decoded.image_store);
        // The heading styles are bold: their runs stay bold in the HWPX,
        // and styled Markdown writes no emphasis the style already gives.
        for p in decoded.document.sections()[0].paragraphs.iter().take(6) {
            assert!(p.runs.iter().all(|r| lookup.char_bold(r.char_shape_id) == Some(true)));
        }
        let styled = MdEncoder::encode_styled(&decoded.document.validate().unwrap(), &lookup);
        let headings = ["# One", "## Two", "### Three", "#### Four", "##### Five", "###### Six"];
        assert_eq!(
            styled.markdown.lines().filter(|line| line.starts_with('#')).collect::<Vec<_>>(),
            headings
        );
        assert_eq!(
            styled.markdown.lines().find(|line| line.contains("nested")),
            Some("  - [x] nested")
        );
        let again = wire(&styled.markdown, &template, HancomStyleSet::Modern);
        let decoded = HwpxDecoder::decode(&again).unwrap();
        let lookup = HwpxStyleLookup::new(&decoded.style_store, &decoded.image_store);
        assert_eq!(
            MdEncoder::encode_styled(&decoded.document.validate().unwrap(), &lookup)
                .markdown
                .lines()
                .filter(|line| line.starts_with('#'))
                .collect::<Vec<_>>(),
            headings
        );
    }
}

struct Provider(HashMap<String, Template>);
impl TemplateProvider for Provider {
    fn get_template(&self, name: &str) -> Option<&Template> {
        self.0.get(name)
    }
    fn is_builtin_template(&self, name: &str) -> bool {
        matches!(name, "default" | "gov_proposal")
    }
}

#[test]
fn inheritance_shared_roles_and_legacy_matrix() {
    // 이것을 실패시키는 것: 공유 entry 갱신, legacy 목록 덮어쓰기, 내장 호환 후보 제한 제거.
    for inheritance in 0..4 {
        for role in 0..5 {
            for legacy in [false, true] {
                let extends = [
                    "",
                    "  extends: default\n",
                    "  extends: gov_proposal\n",
                    "  extends: parent\n",
                ][inheritance];
                let declaration = if legacy {
                    "      heading_type: Outline\n"
                } else {
                    "      alignment: Left\n"
                };
                let mapping = [
                    "",
                    "  body: heading3\n",
                    "  list_item: heading3\n",
                    "  heading4: heading3\n  heading5: heading3\n  heading6: heading3\n",
                    "",
                ][role];
                let yaml = format!("meta:\n  name: leaf\n  version: 1.0.0\n{extends}styles:\n  body:\n    char_shape: {{font: Test, size: 10pt}}\n    para_shape: {{alignment: Left}}\n  heading3:\n    char_shape:\n      font: Test\n      size: 19pt\n    para_shape:\n{declaration}  alias:\n    char_shape: {{font: Test, size: 19pt}}\n    para_shape:\n{declaration}markdown_mapping:\n  heading3: heading3\n{mapping}");
                let mut template = Template::from_yaml(&yaml).unwrap();
                if role != 3 {
                    let mut separate = template.styles["heading3"].clone();
                    separate.para_shape.as_mut().unwrap().heading_type = None;
                    for name in ["heading4", "heading5", "heading6"] {
                        template.styles.insert(name.into(), separate.clone());
                    }
                }
                let parent = Template::from_yaml("meta:\n  name: parent\n  version: 1.0.0\n  extends: default\nstyles:\n  heading3:\n    char_shape:\n      size: 17pt\n").unwrap();
                let provider = Provider(HashMap::from([
                    ("default".into(), builtin_default().unwrap()),
                    ("gov_proposal".into(), builtin_gov_proposal().unwrap()),
                    ("parent".into(), parent),
                ]));
                let resolved = resolve_template(&template, &provider).unwrap();
                assert_eq!(
                    resolved.markdown_mapping.as_ref().unwrap().heading6.as_deref(),
                    Some(if role == 3 { "heading3" } else { "heading6" })
                );
                // The list item role shared with a heading has no bullet list,
                // so the per-level bullets the default template gives are
                // rejected (#296).
                if role == 2 && inheritance > 0 {
                    assert!(MdDecoder::decode("### Three", &resolved).is_err());
                    continue;
                }
                let decoded =
                    MdDecoder::decode("### Three\n\n###### Six\n\nBody", &resolved).unwrap();
                let registry = &decoded.style_registry;
                let entry = registry.get_style("heading3").unwrap();
                for (i, level) in [2, 5].into_iter().enumerate() {
                    let p = &decoded.document.sections()[0].paragraphs[i];
                    assert_eq!(
                        p.style_ref,
                        Some(if i == 1 && role != 3 {
                            registry.get_style("heading6").unwrap().style_ref()
                        } else {
                            entry.style_ref()
                        })
                    );
                    assert_eq!(
                        registry.para_shape(p.para_shape_id).unwrap().list,
                        Some(ParagraphListRef::Outline { level })
                    );
                }
                assert_eq!(
                    registry.para_shape(entry.para_shape_id).unwrap().list,
                    if legacy {
                        Some(ParagraphListRef::Outline { level: 0 })
                    } else if role == 0 || role == 4 {
                        Some(ParagraphListRef::Outline { level: 2 })
                    } else {
                        None
                    }
                );
                let bytes = wire("### Three\n\n###### Six", &resolved, HancomStyleSet::Modern);
                let back = HwpxDecoder::decode(&bytes).unwrap();
                let lookup = HwpxStyleLookup::new(&back.style_store, &back.image_store);
                assert!(MdEncoder::encode_styled(&back.document.validate().unwrap(), &lookup)
                    .markdown
                    .replace("**", "")
                    .contains("###### Six"));
            }
        }
    }
}

#[test]
fn shared_paragraph_position_does_not_mutate_alias() {
    // 이것을 실패시키는 것: 원본 P 제자리 수정.
    let template = builtin_default().unwrap();
    let names = resolve_markdown_style_names(&template).unwrap();
    let mut registry = StyleRegistry::from_template(&template).unwrap();
    let heading = *registry.get_style("heading3").unwrap();
    registry
        .register_style(
            "alias".into(),
            heading.char_shape_id,
            heading.para_shape_id,
            heading.font_id,
        )
        .unwrap();
    let alias = *registry.get_style("alias").unwrap();
    assert_eq!(heading.para_shape_id, alias.para_shape_id);
    assert_ne!(heading.style_ref(), alias.style_ref());
    apply_markdown_heading_levels(&mut registry, &names).unwrap();
    assert_eq!(registry.get_style("alias").unwrap().para_shape_id, alias.para_shape_id);
    assert_eq!(registry.para_shape(alias.para_shape_id).unwrap().list, None);
    assert_ne!(registry.get_style("heading3").unwrap().para_shape_id, alias.para_shape_id);
}

#[test]
fn nearest_declarations_and_first_entry_reach_public_decoder() {
    // 이것을 실패시키는 것: 상속 fold 방향 역전 또는 첫 entry 대신 임의 body 참조 선택.
    for field in [false, true] {
        for mapping in [false, true] {
            let mut root = builtin_default().unwrap();
            root.meta.name = "root".into();
            root.markdown_mapping = None;
            let original = root.styles["body"].clone();
            root.styles.clear();
            root.styles.insert("root_only".into(), original.clone());
            let mut grand = root.clone();
            grand.meta.name = "grand".into();
            grand.meta.extends = Some("root".into());
            grand.styles.clear();
            grand.styles.insert("parent_only".into(), original);
            let mut parent = grand.clone();
            parent.meta.name = "parent".into();
            parent.meta.extends = Some("grand".into());
            parent.styles.clear();
            if field {
                let mut style = root.styles["root_only"].clone();
                style.char_shape.as_mut().unwrap().size =
                    Some(hwpforge_foundation::HwpUnit::new(2300).unwrap());
                parent.styles.insert("root_only".into(), style);
            }
            if mapping {
                let md = {
                    let mut mapping = hwpforge_blueprint::template::MarkdownMapping::default();
                    mapping.body = Some("parent_only".into());
                    mapping
                };
                parent.markdown_mapping = Some(md);
            }
            let mut leaf = parent.clone();
            leaf.meta.name = "leaf".into();
            leaf.meta.extends = Some("parent".into());
            leaf.styles.clear();
            leaf.markdown_mapping = None;
            let provider = HashMap::from([
                ("root".into(), root),
                ("grand".into(), grand),
                ("parent".into(), parent),
            ]);
            let resolved = resolve_template(&leaf, &provider).unwrap();
            let decoded = MdDecoder::decode("Body\n\n###### Six", &resolved).unwrap();
            let name = if mapping { "parent_only" } else { "root_only" };
            let entry = decoded.style_registry.get_style(name).unwrap();
            assert_eq!(
                decoded.document.sections()[0].paragraphs[0].style_ref,
                Some(entry.style_ref())
            );
            assert_eq!(
                decoded.document.sections()[0].paragraphs[1].style_ref,
                Some(entry.style_ref())
            );
            let root_entry = decoded.style_registry.get_style("root_only").unwrap();
            assert_eq!(
                decoded.style_registry.char_shape(root_entry.char_shape_id).unwrap().size.as_i32(),
                if field { 2300 } else { 1000 }
            );
            assert_eq!(resolved.styles.keys().next().unwrap(), "root_only");
            let again = resolve_template(&resolved, &provider).unwrap();
            assert_eq!(again.markdown_mapping, resolved.markdown_mapping);
        }
    }
}

#[test]
fn list_notes_tables_and_inline_runs_keep_selected_identity() {
    // 이것을 실패시키는 것: builder/table/note 참조 누락 또는 task/continuation 참조 혼동.
    let md = "Body **bold**[^1] and[^e1]\n\n1. [ ] task\n   - [x] nested\n\n     continuation\n\n| A | B |\n| - | - |\n| C | D |\n\n[^1]: note\n\n[^e1]: end";
    let decoded = MdDecoder::decode(md, &builtin_default().unwrap()).unwrap();
    decoded.document.for_each_paragraph(|p| {
        assert!(p.style_ref.is_some(), "{}", p.text_content());
        for (text, name) in [("note", "footnote"), ("end", "endnote")] {
            if p.text_content().ends_with(text) {
                assert_eq!(
                    p.style_ref,
                    Some(decoded.style_registry.get_style(name).unwrap().style_ref())
                );
            }
        }
    });
    let body = &decoded.document.sections()[0].paragraphs[0];
    let entry = decoded.style_registry.get_style("body").unwrap();
    assert_eq!(body.style_ref, Some(entry.style_ref()));
    assert!(body.runs.iter().any(|r| r.char_shape_id != entry.char_shape_id));
    let list = decoded.style_registry.get_style("check_item").unwrap();
    for p in &decoded.document.sections()[0].paragraphs[1..3] {
        assert_eq!(p.style_ref, Some(list.style_ref()));
    }
    let continuation = decoded.document.sections()[0]
        .paragraphs
        .iter()
        .find(|p| p.text_content() == "continuation")
        .unwrap();
    let shape = decoded.style_registry.para_shape(continuation.para_shape_id).unwrap();
    assert_eq!(shape.list, None);
    assert_eq!(shape.indent_first_line.as_i32(), 0);
    assert!(shape.indent_left.as_i32() > 0);
}

#[test]
fn invalid_names_and_mapping_still_fail() {
    // 이것을 실패시키는 것: 이름 검증 생략 또는 없는 명시 mapping을 폴백으로 은폐.
    for name in ["한국어", "with space"] {
        let mut template = builtin_default().unwrap();
        template.styles.insert(name.into(), template.styles["body"].clone());
        assert!(MdDecoder::decode("Body", &template).is_err());
    }
    let mut template = builtin_default().unwrap();
    template.markdown_mapping.as_mut().unwrap().heading4 = Some("missing".into());
    assert!(MdDecoder::decode("#### Four", &template).is_err());
    let mut template = builtin_default().unwrap();
    let p = template.styles.get_mut("heading3").unwrap().para_shape.as_mut().unwrap();
    p.heading_type = Some(hwpforge_foundation::HeadingType::Outline);
    p.list = Some(serde_yaml::from_str("kind: outline\nlevel: 2").unwrap());
    assert!(MdDecoder::decode("### Three", &template).is_err());
}

#[test]
fn explicit_lists_preserve_entry_and_isolate_heading_paragraph() {
    // 이것을 실패시키는 것: 명시 목록 충돌을 entry 갱신으로 처리.
    use hwpforge_blueprint::style::PartialParagraphListRef;
    for inheritance in 0..4 {
        for role in 0..5 {
            for list in [
                PartialParagraphListRef::Outline { level: 2 },
                PartialParagraphListRef::Outline { level: 0 },
                PartialParagraphListRef::Number { numbering_id: 1, level: 0 },
                PartialParagraphListRef::Bullet { bullet_id: 1, level: 0 },
            ] {
                // The default template declares numbering 1 and bullet 1.
                let mut template = builtin_default().unwrap();
                template.styles.get_mut("heading3").unwrap().para_shape.as_mut().unwrap().list =
                    Some(list);
                let md = template.markdown_mapping.as_mut().unwrap();
                match role {
                    1 => md.body = Some("heading3".into()),
                    2 => md.list_item = Some("heading3".into()),
                    3 => md.heading4 = Some("heading3".into()),
                    _ => {}
                }
                if role == 4 {
                    template.styles.insert("alias".into(), template.styles["heading3"].clone());
                }
                template.meta.name = "leaf".into();
                template.meta.extends = [
                    None,
                    Some("default".into()),
                    Some("gov_proposal".into()),
                    Some("parent".into()),
                ][inheritance]
                    .clone();
                let mut parent = builtin_default().unwrap();
                parent.meta.name = "parent".into();
                parent.meta.extends = Some("default".into());
                let provider = Provider(HashMap::from([
                    ("default".into(), builtin_default().unwrap()),
                    ("gov_proposal".into(), builtin_gov_proposal().unwrap()),
                    ("parent".into(), parent),
                ]));
                let template = resolve_template(&template, &provider).unwrap();
                // The default template's per-level bullets need a bullet list
                // on the list item role (#296).
                if role == 2 && !matches!(list, PartialParagraphListRef::Bullet { .. }) {
                    assert!(MdDecoder::decode("### Three", &template).is_err());
                    continue;
                }
                let before = StyleRegistry::from_template(&template).unwrap();
                let original = before
                    .para_shape(before.get_style("heading3").unwrap().para_shape_id)
                    .unwrap()
                    .list;
                let decoded = MdDecoder::decode("### Three", &template).unwrap();
                let entry = decoded.style_registry.get_style("heading3").unwrap();
                assert_eq!(
                    decoded.style_registry.para_shape(entry.para_shape_id).unwrap().list,
                    original
                );
                let p = &decoded.document.sections()[0].paragraphs[0];
                assert_eq!(p.style_ref, Some(entry.style_ref()));
                assert_eq!(
                    decoded.style_registry.para_shape(p.para_shape_id).unwrap().list,
                    Some(ParagraphListRef::Outline { level: 2 })
                );
            }
        }
    }
}

#[test]
fn builtin_candidates_respect_provider_and_user_declarations() {
    // 이것을 실패시키는 것: provider 표식을 무시하거나 중간 부모에서 mapping을 조기 구체화.
    let leaf = Template::from_yaml("meta:\n  name: leaf\n  version: 1.0.0\n  extends: default\nstyles:\n  heading3:\n    char_shape:\n      size: 19pt\n").unwrap();
    let decoded = MdDecoder::decode("###### Six", &leaf).unwrap();
    assert_eq!(
        decoded.document.sections()[0].paragraphs[0].style_ref,
        Some(decoded.style_registry.get_style("heading3").unwrap().style_ref())
    );
    let provider = HashMap::from([("default".into(), builtin_default().unwrap())]);
    assert!(!provider.is_builtin_template("default"));
    let resolved = resolve_template(&leaf, &provider).unwrap();
    assert_eq!(resolved.markdown_mapping.unwrap().heading6.as_deref(), Some("heading6"));
    let mut parent = leaf.clone();
    parent.meta.name = "parent".into();
    let mut child = leaf.clone();
    child.meta.extends = Some("parent".into());
    child.styles.clear();
    child.styles.insert("heading4".into(), parent.styles["heading3"].clone());
    let provider = Provider(HashMap::from([
        ("default".into(), builtin_default().unwrap()),
        ("parent".into(), parent),
    ]));
    let resolved = resolve_template(&child, &provider).unwrap();
    let decoded = MdDecoder::decode("###### Six", &resolved).unwrap();
    assert_eq!(
        decoded.document.sections()[0].paragraphs[0].style_ref,
        Some(decoded.style_registry.get_style("heading4").unwrap().style_ref())
    );
    child.markdown_mapping = Some({
        let mut mapping = hwpforge_blueprint::template::MarkdownMapping::default();
        mapping.heading6 = Some("heading6".into());
        mapping
    });
    let resolved = resolve_template(&child, &provider).unwrap();
    assert_eq!(resolved.markdown_mapping.unwrap().heading6.as_deref(), Some("heading6"));
}

#[test]
fn explicit_alias_mapping_survives_registration_order() {
    // 이것을 실패시키는 것: 선택 entry 대신 P/C 동등 entry 또는 등록 위치로 참조 결정.
    for reverse in [false, true] {
        let mut template = builtin_default().unwrap();
        let mut md = template.markdown_mapping.take().unwrap();
        md.body = Some("prose".into());
        md.heading1 = Some("title".into());
        md.list_item = Some("items".into());
        template.styles.insert("prose".into(), template.styles["body"].clone());
        template.styles.insert("title".into(), template.styles["heading1"].clone());
        template.styles.insert("items".into(), template.styles["list_item"].clone());
        if reverse {
            template.styles.reverse();
        }
        template.markdown_mapping = Some(md);
        let decoded = MdDecoder::decode("# Title\n\nBody\n\n- item", &template).unwrap();
        for (p, name) in
            decoded.document.sections()[0].paragraphs.iter().zip(["title", "prose", "items"])
        {
            assert_eq!(
                p.style_ref,
                Some(decoded.style_registry.get_style(name).unwrap().style_ref())
            );
        }
    }
}

#[test]
fn same_field_and_mapping_overrides_reach_selected_reference() {
    // 이것을 실패시키는 것: 가까운 부모/leaf의 같은 필드 또는 mapping 덮어쓰기를 역전.
    for field in [false, true] {
        for mapping in [false, true] {
            let mut root = builtin_default().unwrap();
            root.meta.name = "root".into();
            for alias in ["root_alias", "parent_alias", "leaf_alias"] {
                root.styles.insert(alias.into(), root.styles["heading3"].clone());
            }
            root.markdown_mapping.as_mut().unwrap().heading3 = Some("root_alias".into());
            let mut parent = root.clone();
            parent.meta.name = "parent".into();
            parent.meta.extends = Some("root".into());
            parent.styles.clear();
            let mut partial = root.styles["heading3"].clone();
            partial.char_shape.as_mut().unwrap().size =
                Some(hwpforge_foundation::HwpUnit::new(2000).unwrap());
            parent.styles.insert("heading3".into(), partial.clone());
            parent.markdown_mapping.as_mut().unwrap().heading3 = Some("parent_alias".into());
            let mut leaf = parent.clone();
            leaf.meta.name = "leaf".into();
            leaf.meta.extends = Some("parent".into());
            leaf.styles.clear();
            leaf.markdown_mapping = None;
            if field {
                partial.char_shape.as_mut().unwrap().size =
                    Some(hwpforge_foundation::HwpUnit::new(2400).unwrap());
                leaf.styles.insert("heading3".into(), partial);
            }
            if mapping {
                leaf.markdown_mapping = Some({
                    let mut mapping = hwpforge_blueprint::template::MarkdownMapping::default();
                    mapping.heading3 = Some("leaf_alias".into());
                    mapping
                });
            }
            let resolved = resolve_template(&leaf, &vec![root, parent]).unwrap();
            let decoded = MdDecoder::decode("### Three", &resolved).unwrap();
            let entry = decoded
                .style_registry
                .get_style(if mapping { "leaf_alias" } else { "parent_alias" })
                .unwrap();
            assert_eq!(
                decoded.document.sections()[0].paragraphs[0].style_ref,
                Some(entry.style_ref())
            );
            let heading = decoded.style_registry.get_style("heading3").unwrap();
            assert_eq!(
                decoded.style_registry.char_shape(heading.char_shape_id).unwrap().size.as_i32(),
                if field { 2400 } else { 2000 }
            );
        }
    }
}

#[test]
fn checked_depth_and_ordered_task_roundtrip() {
    // 이것을 실패시키는 것: task checked/level 값을 고정하거나 선택 목록 ref를 생략.
    for ordered in [false, true] {
        for checked in [false, true] {
            let mark = if checked { "x" } else { " " };
            let prefix = if ordered { "1." } else { "-" };
            let indent = if ordered { "   " } else { "  " };
            let md = format!("{prefix} [{mark}] outer\n{indent}- [{mark}] inner");
            let template = builtin_default().unwrap();
            let decoded = MdDecoder::decode(&md, &template).unwrap();
            for (i, p) in decoded.document.sections()[0].paragraphs.iter().enumerate() {
                assert_eq!(
                    p.style_ref,
                    Some(decoded.style_registry.get_style("check_item").unwrap().style_ref())
                );
                assert!(
                    matches!(decoded.style_registry.para_shape(p.para_shape_id).unwrap().list, Some(ParagraphListRef::CheckBullet { level, checked: state, .. }) if usize::from(level) == i && state == checked)
                );
            }
            let bytes = wire(&md, &template, HancomStyleSet::Modern);
            let back = HwpxDecoder::decode(&bytes).unwrap();
            let lookup = HwpxStyleLookup::new(&back.style_store, &back.image_store);
            let styled = MdEncoder::encode_styled(&back.document.validate().unwrap(), &lookup);
            assert_eq!(
                styled.markdown.lines().find(|line| line.contains("outer")),
                Some(format!("- [{mark}] outer").as_str())
            );
            assert_eq!(
                styled.markdown.lines().find(|line| line.contains("inner")),
                Some(format!("  - [{mark}] inner").as_str())
            );
        }
    }
    let decoded = MdDecoder::decode("", &builtin_default().unwrap()).unwrap();
    assert_eq!(
        decoded.document.sections()[0].paragraphs[0].style_ref,
        Some(decoded.style_registry.get_style("body").unwrap().style_ref())
    );
}

#[test]
fn heading_conflicts_are_returned_as_decoder_warnings() {
    // 이것을 실패시키는 것: 충돌 수집 또는 decoder 경고 전달 삭제.
    let mut template = builtin_default().unwrap();
    template.styles.get_mut("heading1").unwrap().para_shape.as_mut().unwrap().heading_type =
        Some(hwpforge_foundation::HeadingType::Outline);
    template.markdown_mapping.get_or_insert_with(Default::default).heading3 =
        Some("heading1".into());
    let decoded = MdDecoder::decode("# Title", &template).unwrap();
    assert!(decoded.warnings.iter().any(|warning| matches!(warning,
        hwpforge_smithy_md::MdWarning::HeadingListConflict { level: 3, style_name }
        if style_name == "heading1")));
}

#[test]
fn unused_original_heading_shapes_have_no_wire_references() {
    // 이것을 실패시키는 것: 개요 적용 전 P로 스타일 또는 문단 참조를 되돌리기.
    let template = builtin_default().unwrap();
    let before = StyleRegistry::from_template(&template).unwrap();
    let decoded = MdDecoder::decode("# One", &template).unwrap();
    let bridge =
        HwpxRegistryBridge::from_registry_with(&decoded.style_registry, HancomStyleSet::Modern)
            .unwrap();
    let original = before.get_style("heading1").unwrap().para_shape_id;
    let old_shape = decoded.style_registry.para_shape(original).unwrap();
    assert_eq!(old_shape.list, None);
    let bytes = wire("# One", &template, HancomStyleSet::Modern);
    let header = Element::parse(&part(&bytes, "Contents/header.xml"));
    let section = Element::parse(&part(&bytes, "Contents/section0.xml"));
    let mut probe = decoded.document;
    probe.sections_mut()[0].paragraphs[0].para_shape_id = original;
    let old_position = bridge.rebind_draft_document(probe).unwrap().sections()[0].paragraphs[0]
        .para_shape_id
        .get()
        .to_string();
    assert_eq!(
        nodes(&header, "hh:paraPr")[old_position.parse::<usize>().unwrap()]
            .find("hh:heading")
            .attr("type"),
        Some("NONE")
    );
    assert_eq!(
        nodes(&header, "hh:style")
            .iter()
            .filter(|s| s.attr("paraPrIDRef") == Some(old_position.as_str()))
            .count(),
        0
    );
    assert_eq!(
        nodes(&section, "hp:p")
            .iter()
            .filter(|p| p.attr("paraPrIDRef") == Some(old_position.as_str()))
            .count(),
        0
    );
}

/// Each Markdown list item as the parser reads it: its text (before any
/// nested block), its depth, whether its list is numbered, its task state.
fn parsed_items(markdown: &str) -> Vec<(String, usize, bool, Option<bool>)> {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_TASKLISTS);
    let mut lists: Vec<bool> = Vec::new();
    let mut open: Vec<(usize, bool)> = Vec::new();
    let mut out: Vec<(String, usize, bool, Option<bool>)> = Vec::new();
    let mut code = 0;
    for event in Parser::new_ext(markdown, options) {
        match event {
            Event::Start(Tag::List(start)) => {
                if let Some(top) = open.last_mut() {
                    top.1 = true;
                }
                lists.push(start.is_some());
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                out.push((String::new(), lists.len(), *lists.last().unwrap(), None));
                open.push((out.len() - 1, false));
            }
            Event::End(TagEnd::Item) => {
                open.pop();
            }
            Event::Start(Tag::CodeBlock(_)) => code += 1,
            Event::End(TagEnd::CodeBlock) => code -= 1,
            Event::TaskListMarker(checked) => {
                let at = open.last().unwrap().0;
                out[at].3 = Some(checked);
            }
            Event::Text(text) if code == 0 => {
                if let Some(&(at, false)) = open.last() {
                    out[at].0.push_str(&text);
                }
            }
            _ => {}
        }
    }
    out
}

/// Each code block's text and how many list items hold it, and each
/// table's depth, as the parser reads the Markdown.
fn parsed_blocks(markdown: &str) -> (Vec<(String, usize)>, Vec<usize>) {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_TASKLISTS);
    let (mut depth, mut code, mut tables) = (0, Vec::new(), Vec::new());
    let mut text: Option<String> = None;
    for event in Parser::new_ext(markdown, options) {
        match event {
            Event::Start(Tag::Item) => depth += 1,
            Event::End(TagEnd::Item) => depth -= 1,
            Event::Start(Tag::Table(_)) => tables.push(depth),
            Event::Html(html) | Event::InlineHtml(html) if html.starts_with("<table") => {
                tables.push(depth)
            }
            Event::Start(Tag::CodeBlock(_)) => text = Some(String::new()),
            Event::End(TagEnd::CodeBlock) => code.push((text.take().unwrap(), depth)),
            Event::Text(t) => {
                if let Some(text) = text.as_mut() {
                    text.push_str(&t);
                }
            }
            _ => {}
        }
    }
    (code, tables)
}

/// The views of a Markdown document converted to HWPX: styled and lossy
/// with the HWPX styles, and lossy with the template when the document
/// needs nothing the template does not have (a numbered list after the
/// first adds a numbering group the template, read again, does not know).
fn views(markdown: &str) -> Vec<(&'static str, String)> {
    let template = builtin_default().unwrap();
    let bytes = wire(markdown, &template, HancomStyleSet::Modern);
    let back = HwpxDecoder::decode(&bytes).unwrap();
    let lookup = HwpxStyleLookup::new(&back.style_store, &back.image_store);
    let document = back.document.validate().unwrap();
    let styled = MdEncoder::encode_styled(&document, &lookup).markdown;
    let lossy = MdEncoder::encode_lossy_with_styles(&document, &lookup).unwrap().0;
    let mut out = vec![("styled", styled), ("lossy", lossy)];
    let decoded = MdDecoder::decode(markdown, &template).unwrap();
    let plain = MdDecoder::decode("", &template).unwrap();
    if decoded.style_registry.numbering_count() == plain.style_registry.numbering_count() {
        let template_lossy =
            MdEncoder::encode(&decoded.document.validate().unwrap(), &template).unwrap();
        let body = template_lossy.splitn(2, "\n---\n").last().unwrap().trim_start().to_string();
        out.push(("template", body));
    }
    out
}

/// Markdown lists become Hancom list paragraphs: each item's paraPr holds
/// its kind, level and definition (its 1-based position), checked state on
/// the paraPr, the bullet's glyph and checkbox on its definition; the text
/// holds no marker.
/// 이것을 실패시키는 것: 수준별 기호 선택 삭제 · 체크 상태를 정의로 · 표지를 글로.
#[test]
fn markdown_lists_are_hancom_list_paragraphs() {
    let md =
        "- a\n  - a1\n    - a2\n\n1. b\n   1. b1\n      1. b2\n\n- [ ] c\n  - [x] d\n    - [ ] e";
    let bytes = wire(md, &builtin_default().unwrap(), HancomStyleSet::Modern);
    let header = Element::parse(&part(&bytes, "Contents/header.xml"));
    let section = Element::parse(&part(&bytes, "Contents/section0.xml"));
    let shapes = nodes(&header, "hh:paraPr");
    let bullets = nodes(&header, "hh:bullet");
    let numberings = nodes(&header, "hh:numbering");
    let expected = [
        ("a", "BULLET", "1", "0", "0"),
        ("a1", "BULLET", "2", "1", "0"),
        ("a2", "BULLET", "3", "2", "0"),
        // Each numbered list is a numbering group: the first takes the
        // template's (2), the nested ones copies after it (3, 4).
        ("b", "NUMBER", "2", "0", "0"),
        ("b1", "NUMBER", "3", "1", "0"),
        ("b2", "NUMBER", "4", "2", "0"),
        ("c", "BULLET", "11", "0", "0"),
        ("d", "BULLET", "11", "1", "1"),
        ("e", "BULLET", "11", "2", "0"),
    ];
    let paragraphs = nodes(&section, "hp:p");
    assert_eq!(paragraphs.len(), expected.len());
    for (p, (text, kind, id, level, checked)) in paragraphs.iter().zip(expected) {
        let texts: String = nodes(p, "hp:t").iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, text);
        let shape = shapes[p.attr("paraPrIDRef").unwrap().parse::<usize>().unwrap()];
        let heading = shape.find("hh:heading");
        assert_eq!(
            (heading.attr("type"), heading.attr("idRef"), heading.attr("level")),
            (Some(kind), Some(id), Some(level)),
            "{text}"
        );
        assert_eq!(shape.attr("checked"), Some(checked), "{text}");
    }
    let glyph = |id: &str| bullets.iter().find(|b| b.attr("id") == Some(id)).unwrap();
    assert_eq!(glyph("1").attr("char"), Some("•"));
    assert_eq!(glyph("2").attr("char"), Some("◦"));
    assert_eq!(glyph("3").attr("char"), Some("▪"));
    let check = glyph("11");
    assert_eq!((check.attr("char"), check.attr("checkedChar")), (Some("☐"), Some("☑")));
    assert_eq!(check.find("hh:paraHead").attr("checkable"), Some("1"));
    let numbered = numberings.iter().find(|n| n.attr("id") == Some("2")).unwrap();
    assert_eq!(wire_heads(numbered), NUMBERED_HEADS);
}

/// The default numbered items' wire format and text, level 1 to 10.
const NUMBERED_HEADS: [(&str, &str); 10] = [
    ("DIGIT", "^1."),
    ("HANGUL_SYLLABLE", "^2."),
    ("DIGIT", "^3)"),
    ("HANGUL_SYLLABLE", "^4)"),
    ("DIGIT", "(^5)"),
    ("HANGUL_SYLLABLE", "(^6)"),
    ("CIRCLED_DIGIT", "^7"),
    ("CIRCLED_HANGUL_SYLLABLE", "^8"),
    ("DIGIT", "^9."),
    ("DIGIT", "^:."),
];

fn wire_heads(numbering: &Element) -> Vec<(&str, &str)> {
    nodes(numbering, "hh:paraHead")
        .iter()
        .map(|h| (h.attr("numFormat").unwrap(), h.text.as_str()))
        .collect()
}

/// Every numbering group a document makes shows the template's level formats:
/// the template's own and each restarted copy, a nested list and a later one.
/// 이것을 실패시키는 것: 복제본의 수준 형식을 십진수로 고정 · `default.yaml` 번호 정의의
/// 수준 하나를 되돌리기.
#[test]
fn numbering_groups_keep_the_level_formats() {
    let md = "1. a\n   1. b\n\ntext\n\n1. c";
    let bytes = wire(md, &builtin_default().unwrap(), HancomStyleSet::Modern);
    let header = Element::parse(&part(&bytes, "Contents/header.xml"));
    let numberings = nodes(&header, "hh:numbering");
    let groups: Vec<_> =
        numberings.iter().filter(|n| n.attr("id").is_some_and(|id| id != "1")).collect();
    assert_eq!(groups.iter().map(|n| n.attr("id").unwrap()).collect::<Vec<_>>(), ["2", "3", "4"]);
    for group in groups {
        assert_eq!(wire_heads(group), NUMBERED_HEADS, "{:?}", group.attr("id"));
    }
}

/// Number formats are the document's look, not its Markdown: all ten levels
/// read back as the same numbered items with plain `1.` markers, whatever
/// the level shows in Hancom, and nothing is reported lost.
/// 이것을 실패시키는 것: 번호 표지를 `1) ` 로 고정 · `default.yaml` 수준 글을 상위 수준 참조
/// (`^1.^2`) 로.
#[test]
fn numbered_level_formats_leave_markdown_unchanged() {
    let md: String = (0..10).map(|l| format!("{}1. l{l}\n", " ".repeat(3 * l))).collect();
    let decoded = MdDecoder::decode(&md, &builtin_default().unwrap()).unwrap();
    assert_eq!(decoded.warnings, []);
    for (view, out) in views(&md) {
        assert_eq!(parsed_items(&out), parsed_items(&md), "{view}: {out:?}");
        assert_eq!(parsed_lists(&out), parsed_lists(&md), "{view}: {out:?}");
        for line in out.lines().filter(|l| !l.trim().is_empty()) {
            assert!(line.trim_start().starts_with("1. "), "{view}: {line:?}");
        }
    }
}

/// Lists written to HWPX and read back in each view are the same lists:
/// item text, order, depth, numbered or not, task state.
/// 이것을 실패시키는 것: 읽기의 수준 반전 · 체크 상태 고정 · 번호를 글머리표로.
#[test]
fn lists_roundtrip_through_hwpx() {
    for md in [
        "- a\n  - b\n    - c",
        "1. a\n   1. b\n      1. c",
        "- [ ] a\n  - [x] b\n    - [ ] c",
        "- a\n  1. b\n     - [x] c\n- d",
    ] {
        let expected = parsed_items(md);
        for (view, out) in views(md) {
            assert_eq!(parsed_items(&out), expected, "{view}: {md:?} -> {out:?}");
        }
    }
}

/// An empty item's first block (a nested item, a table, code) follows its
/// marker on the next line, inside the item, in every view; code keeps its
/// text byte for byte; what follows a nested list returns to its parent.
/// 이것을 실패시키는 것: 빈 머리 뒤 빈 줄 · 코드에 일반 continuation 배치 · 끝 줄바꿈 빼기 ·
/// 부모 대신 자식 열에 배치.
#[test]
fn item_blocks_roundtrip_in_their_item() {
    let code = |body: &str| format!("```\n{body}```");
    let indent = |text: &str, n: usize| {
        text.lines()
            .map(|l| if l.is_empty() { String::new() } else { format!("{}{l}", " ".repeat(n)) })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let bodies = ["if ready:\n    run()\n", "if ready:\n\trun()  \n\n", ""];
    let mut cases = vec![
        ("-\n  - child".to_string(), 0, 0),
        ("1.\n   - child".to_string(), 0, 0),
        ("-\n  | a |\n  | - |\n  | b |".to_string(), 0, 1),
    ];
    for body in bodies {
        cases.push((format!("-\n{}", indent(&code(body), 2)), 1, 0));
        cases.push((format!("1.\n{}", indent(&code(body), 3)), 1, 0));
        cases.push((format!("- parent\n  - child\n\n{}", indent(&code(body), 2)), 1, 0));
    }
    cases.push(("- parent\n  - child\n\n  | a |\n  | - |\n  | b |".into(), 0, 1));
    for (md, codes, tables) in cases {
        let (code_in, table_in) = parsed_blocks(&md);
        assert_eq!((code_in.len(), table_in.len()), (codes, tables), "{md:?}");
        for (view, out) in views(&md) {
            assert_eq!(parsed_items(&out), parsed_items(&md), "{view}: {md:?} -> {out:?}");
            assert_eq!(parsed_blocks(&out), (code_in.clone(), table_in.clone()), "{view}: {out:?}");
            // An empty item's first block is on the next line, not after a
            // blank one.
            if md.starts_with("-\n") || md.starts_with("1.\n") {
                let first = out.lines().position(|l| l == "-" || l == "1.").unwrap();
                assert!(!out.lines().nth(first + 1).unwrap().is_empty(), "{view}: {out:?}");
            }
        }
    } // Code the document ended before its closing fence gets the line
      // ending a closed fence needs, and nothing else.
    for (view, out) in views("-\n  ```\n  x") {
        assert_eq!(parsed_blocks(&out).0, [("x\n".to_string(), 1)], "{view}: {out:?}");
    }
    // A paragraph is one line at least, so one blank line and no line at all
    // are the same code paragraph.
    for (view, out) in views("-\n  ```\n\n  ```") {
        assert_eq!(parsed_blocks(&out).0, [(String::new(), 1)], "{view}: {out:?}");
    }
}

/// Code-font text a list holds stays in its item in the styled view: a
/// continuation in the list item's code font is a fence at its item's
/// content column, a numbered item in a code font is its marker holding the
/// fence; neither is reported lost, and what follows still joins the item.
/// 이것을 실패시키는 것: 코드 글꼴 판정을 소유 항목 판정보다 먼저.
#[test]
fn code_font_list_text_stays_in_its_item() {
    let code_font = |styles: &str| {
        Template::from_yaml(&format!(
            "meta:\n  name: mono\n  version: 1.0.0\n  extends: default\nstyles:\n{styles}"
        ))
        .unwrap()
    };
    let font = "    char_shape:\n      font: D2Coding\n";
    for (template, md, code, items) in [
        (
            code_font(&format!("  list_item:\n{font}")),
            "1. parent\n\n   tail\n\n   more",
            vec![("tail\n".to_string(), 1), ("more\n".to_string(), 1)],
            vec![("parent".to_string(), 1, true, None)],
        ),
        (
            code_font(&format!("  numbered_item:\n{font}")),
            "1. x\n2. y",
            vec![("x\n".to_string(), 1), ("y\n".to_string(), 1)],
            vec![(String::new(), 1, true, None), (String::new(), 1, true, None)],
        ),
    ] {
        let bytes = wire(md, &template, HancomStyleSet::Modern);
        let back = HwpxDecoder::decode(&bytes).unwrap();
        let lookup = HwpxStyleLookup::new(&back.style_store, &back.image_store);
        let out = MdEncoder::encode_styled(&back.document.validate().unwrap(), &lookup);
        assert_eq!(parsed_blocks(&out.markdown).0, code, "{:?}", out.markdown);
        assert_eq!(parsed_items(&out.markdown), items, "{:?}", out.markdown);
        assert!(
            !out.warnings
                .iter()
                .any(|w| matches!(w, hwpforge_smithy_md::MdWarning::ListSemanticsLost { .. })),
            "{:?}",
            out.warnings
        );
    }
}

/// The template-mapped lossy view reads an item's code shape by the
/// template: given a table, that paragraph is an ordinary continuation with
/// all it holds, and the item stays open for what follows.
/// 이것을 실패시키는 것: 템플릿 경로의 코드 continuation 을 fence 로 · 일반 continuation
/// 으로 돌리지 않기.
#[test]
fn template_mapped_code_paragraph_keeps_its_table() {
    use hwpforge_core::{Paragraph, Run, Table, TableCell, TableRow};
    let template = builtin_default().unwrap();
    let mut md =
        MdDecoder::decode("- item\n\n  ```\n  codeline\n  ```\n\n- after", &template).unwrap();
    let paragraph = md.document.sections_mut()[0]
        .paragraphs
        .iter_mut()
        .find(|p| {
            p.runs.iter().any(|r| r.content.plain_text().is_some_and(|t| t.contains("codeline")))
        })
        .unwrap();
    let (shape, para) = (paragraph.runs[0].char_shape_id, paragraph.para_shape_id);
    let cell = TableCell::new(
        vec![Paragraph::with_runs(vec![Run::text("kept", shape)], para)],
        hwpforge_foundation::HwpUnit::from_mm(40.0).unwrap(),
    );
    paragraph.runs.push(Run::table(Table::new(vec![TableRow::new(vec![cell])]), shape));
    let out = MdEncoder::encode(&md.document.validate().unwrap(), &template).unwrap();
    assert!(out.contains("kept") && !out.contains("```"), "{out}");
    let line = out.lines().find(|l| l.contains("codeline")).expect("code text");
    assert!(line.starts_with("  "), "{out}");
    assert_eq!(parsed_items(&out).len(), 2, "{out}");
}

/// Each Markdown list as the parser reads it: how many items hold it and,
/// numbered, its start.
fn parsed_lists(markdown: &str) -> Vec<(usize, Option<u64>)> {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TASKLISTS);
    let mut depth = 0;
    let mut out = Vec::new();
    for event in Parser::new_ext(markdown, options) {
        match event {
            Event::Start(Tag::List(start)) => out.push((depth, start)),
            Event::Start(Tag::Item) => depth += 1,
            Event::End(TagEnd::Item) => depth -= 1,
            _ => {}
        }
    }
    out
}

/// Two numbered lists side by side (no block between them, or under one
/// parent) stay two lists through HWPX and back: the second takes the
/// other delimiter, and each starts at 1; one list with a continuation in
/// it stays one.
/// 이것을 실패시키는 것: 다른 번호에도 같은 구분자 · 같은 번호에 바꾼 구분자 · 다른 부모의
/// 닫힌 항목과 비교.
#[test]
fn adjacent_numbering_groups_alternate_delimiters() {
    for (md, lists) in [
        ("1. a\n1) b", vec![(0, Some(1)), (0, Some(1))]),
        ("1. a\n1) b\n1. c", vec![(0, Some(1)), (0, Some(1)), (0, Some(1))]),
        (
            "1. parent\n   1. a\n   2. a2\n\n   1) b\n   2) b2\n2. next\n   1. c",
            vec![(0, Some(1)), (1, Some(1)), (1, Some(1)), (1, Some(1))],
        ),
        ("1. a\n\n   tail\n2. b", vec![(0, Some(1))]),
    ] {
        assert_eq!(parsed_lists(md), lists, "{md:?}");
        for (view, out) in views(md) {
            assert_eq!(parsed_lists(&out), lists, "{view}: {md:?} -> {out:?}");
            assert_eq!(parsed_items(&out), parsed_items(md), "{view}: {out:?}");
        }
    }
}

/// In a heading whose style is bold, an explicit `**` adds nothing the
/// HWPX shows: styled writes the heading plain, and an added emphasis the
/// style does not give (italic) stays; the second round trip is the same.
/// The heading runs stay bold in the HWPX.
/// 이것을 실패시키는 것: 제목 스타일 기준 무시 · 기울임까지 지우기.
#[test]
fn explicit_heading_emphasis_follows_the_style() {
    for template in [builtin_default().unwrap(), builtin_gov_proposal().unwrap()] {
        let mut md = "# **One**\n\n## *Two*\n\nBody **bold**".to_string();
        let expected = ["# One", "## *Two*", "Body **bold**"];
        for _ in 0..2 {
            let bytes = wire(&md, &template, HancomStyleSet::Modern);
            let decoded = HwpxDecoder::decode(&bytes).unwrap();
            let lookup = HwpxStyleLookup::new(&decoded.style_store, &decoded.image_store);
            for p in decoded.document.sections()[0].paragraphs.iter().take(2) {
                assert!(p.runs.iter().all(|r| lookup.char_bold(r.char_shape_id) == Some(true)));
            }
            md = MdEncoder::encode_styled(&decoded.document.validate().unwrap(), &lookup).markdown;
            assert_eq!(md.split("\n\n").collect::<Vec<_>>(), expected, "{md}");
        }
    }
}

/// A list item's and its continuation's text is compared with their own
/// styles too: with a bold list style, bold item and continuation text is
/// written plain, an added italic stays, and body text keeps its bold.
/// 이것을 실패시키는 것: 목록·continuation 문단에 기준을 쓰지 않기.
#[test]
fn list_text_emphasis_follows_its_style() {
    let template = Template::from_yaml(
        "meta:\n  name: bold_lists\n  version: 1.0.0\n  extends: default\nstyles:\n  list_item:\n    char_shape:\n      bold: true\n",
    )
    .unwrap();
    let md = "- **a** *i*\n\n  **b**\n\n**c**";
    let bytes = wire(md, &template, HancomStyleSet::Modern);
    let back = HwpxDecoder::decode(&bytes).unwrap();
    let lookup = HwpxStyleLookup::new(&back.style_store, &back.image_store);
    let styled = MdEncoder::encode_styled(&back.document.validate().unwrap(), &lookup).markdown;
    assert_eq!(styled, "- a *i*\n\n  b\n\n**c**");
}

// 이것을 실패시키는 것: 개요 번호나 한컴 문서 머리까지 고정 폭으로 바꾸기 · 복제한 번호 정의를
// 빠뜨리기 · 글머리표 값 변경 · 이어지는 문단 폭과 표지 폭을 따로 고치기.
#[test]
fn an_item_and_its_continuation_start_at_the_same_place() {
    let md = "1. 하나\n\n   이어짐\n\n글\n\n1. 둘\n\n- 점\n\n  이어짐\n";
    let bytes = wire(md, &builtin_default().unwrap(), HancomStyleSet::Modern);
    let header = Element::parse(&part(&bytes, "Contents/header.xml"));
    let section = Element::parse(&part(&bytes, "Contents/section0.xml"));

    let head = |node: &Element, level: &str| -> (String, String) {
        let found = nodes(node, "hh:paraHead");
        let head = found.iter().find(|h| h.attr("level") == Some(level)).unwrap();
        (head.attr("useInstWidth").unwrap().into(), head.attr("textOffset").unwrap().into())
    };
    let numberings = nodes(&header, "hh:numbering");
    assert!(numberings.len() >= 3, "the outline, the template's, a restart");
    assert_eq!(head(numberings[0], "1"), ("1".to_string(), "50".to_string()));
    for numbering in &numberings[1..] {
        assert_eq!(head(numbering, "1"), ("0".to_string(), "100".to_string()));
        assert_eq!(head(numbering, "2"), ("0".to_string(), "50".to_string()));
        assert_eq!(head(numbering, "6"), ("0".to_string(), "0".to_string()));
    }
    for bullet in nodes(&header, "hh:bullet") {
        assert_eq!(head(bullet, "0"), ("0".to_string(), "100".to_string()));
    }

    let left = |text: &str| -> i32 {
        let paragraph = nodes(&section, "hp:p")
            .into_iter()
            .find(|p| nodes(p, "hp:t").iter().any(|t| t.text == text))
            .unwrap();
        let id = paragraph.attr("paraPrIDRef").unwrap();
        let shapes = nodes(&header, "hh:paraPr");
        let shape = shapes.iter().find(|s| s.attr("id") == Some(id)).unwrap();
        shape.find("hc:left").attr("value").unwrap().parse().unwrap()
    };
    let char_height: i32 = {
        let paragraph = nodes(&section, "hp:p")
            .into_iter()
            .find(|p| nodes(p, "hp:t").iter().any(|t| t.text == "하나"))
            .unwrap();
        let id = paragraph.child("hp:run").attr("charPrIDRef").unwrap();
        let shapes = nodes(&header, "hh:charPr");
        let shape = shapes.iter().find(|s| s.attr("id") == Some(id)).unwrap();
        shape.attr("height").unwrap().parse().unwrap()
    };
    assert_eq!(left("이어짐") - left("하나"), 2 * char_height);
}

// 이것을 실패시키는 것: 미지정 다음 스타일을 0으로 출력.
#[test]
fn markdown_output_styles_name_their_next_style() {
    let md = "# 제목\n\n본문[^1]\n\n- 항목\n\n1. 번호\n\n> 인용\n\n[^1]: 각주\n";
    for (set, count, body, next) in [
        (
            HancomStyleSet::Classic,
            53,
            "18",
            ["22", "23", "24", "28", "29", "30", "49", "50", "51", "52"],
        ),
        (
            HancomStyleSet::Modern,
            57,
            "22",
            ["26", "27", "28", "32", "33", "34", "53", "54", "55", "56"],
        ),
        (
            HancomStyleSet::Latest,
            58,
            "23",
            ["27", "28", "29", "33", "34", "35", "54", "55", "56", "57"],
        ),
    ] {
        let bytes = wire(md, &builtin_default().unwrap(), set);
        let header = Element::parse(&part(&bytes, "Contents/header.xml"));
        let styles = nodes(&header, "hh:style");
        assert_eq!(styles.len(), count);
        let find = |name: &str| *styles.iter().find(|s| s.attr("name") == Some(name)).unwrap();
        assert_eq!(find("body").attr("nextStyleIDRef"), Some(body));
        for name in ["heading1", "heading2", "heading3", "heading4", "heading5", "heading6"] {
            assert_eq!(find(name).attr("nextStyleIDRef"), Some(body), "{name}");
        }
        for (name, next) in [
            "code",
            "blockquote",
            "list_item",
            "numbered_item",
            "check_item",
            "__hwpforge_md_list_continuation_level_0",
            "__hwpforge_md_code_continuation_level_9",
            "__hwpforge_md_list_plain",
            "footnote",
            "endnote",
        ]
        .into_iter()
        .zip(next)
        {
            assert_eq!(find(name).attr("nextStyleIDRef"), Some(next), "{name}");
        }
    }
    let bytes = wire("본문\n", &builtin_default().unwrap(), HancomStyleSet::Modern);
    let header = Element::parse(&part(&bytes, "Contents/header.xml"));
    let styles = nodes(&header, "hh:style");
    assert_eq!(styles.len(), 57);
    for (name, next) in [("footnote", "55"), ("endnote", "56")] {
        let style = styles.iter().find(|s| s.attr("name") == Some(name)).unwrap();
        // 이것을 실패시키는 것: 주석 스타일 등록 순서 교환.
        assert_eq!(style.attr("id"), Some(next));
        assert_eq!(style.attr("nextStyleIDRef"), Some(next));
    }
}

// 이것을 실패시키는 것: 바탕 칸을 글꼴 수로 결정해 코드 글꼴로 되돌리기.
#[test]
fn builtin_text_styles_follow_the_template_body_font() {
    for template in [builtin_default().unwrap(), builtin_gov_proposal().unwrap()] {
        for set in [HancomStyleSet::Classic, HancomStyleSet::Modern, HancomStyleSet::Latest] {
            let bytes = wire("본문\n\n```\ncode\n```\n", &template, set);
            let header = Element::parse(&part(&bytes, "Contents/header.xml"));
            let shapes = nodes(&header, "hh:charPr");
            for index in [0, 3] {
                assert_eq!(shapes[index].child("hh:fontRef").attr("hangul"), Some("0"));
            }
            let groups = nodes(&header, "hh:fontface");
            let group = groups.iter().find(|g| g.attr("lang") == Some("HANGUL")).unwrap();
            for (id, face) in [("0", "한컴바탕"), ("1", "D2Coding")] {
                assert_eq!(
                    group.children.iter().find(|f| f.attr("id") == Some(id)).unwrap().attr("face"),
                    Some(face)
                );
            }
        }
    }
}

// 이것을 실패시키는 것: 바탕 칸을 글꼴 수로 결정해 추가 문단을 코드 울타리에 합치기.
#[test]
fn a_paragraph_added_in_the_builtin_normal_style_reads_back_as_text() {
    use hwpforge_core::{Paragraph, Run};
    use hwpforge_foundation::{CharShapeIndex, ParaShapeIndex};
    let bytes =
        wire("본문\n\n```\ncode\n```\n", &builtin_default().unwrap(), HancomStyleSet::Modern);
    let mut decoded = HwpxDecoder::decode(&bytes).unwrap();
    for (text, shape) in [("새 문단", 0), ("작은 글 문단", 3)] {
        decoded.document.sections_mut()[0].paragraphs.push(Paragraph::with_runs(
            vec![Run::text(text, CharShapeIndex::new(shape))],
            ParaShapeIndex::new(0),
        ));
    }
    let lookup = HwpxStyleLookup::new(&decoded.style_store, &decoded.image_store);
    let styled = MdEncoder::encode_styled(&decoded.document.validate().unwrap(), &lookup);
    let mut inside = false;
    let mut fences = 0;
    let mut found = [false; 3];
    for line in styled.markdown.lines() {
        if line.starts_with("```") {
            inside = !inside;
            fences += 1;
        }
        for (index, text) in ["새 문단", "작은 글 문단", "code"].into_iter().enumerate() {
            if line.contains(text) {
                found[index] = true;
                assert_eq!(inside, index == 2, "{text}: {line}");
            }
        }
    }
    assert_eq!(found, [true; 3]);
    assert_eq!(fences, 2);
}

// 이것을 실패시키는 것: 각주·미주 예약 이름의 Blueprint 사본 또는 Markdown 생산자 이름 변경.
#[test]
fn template_note_styles_shared_with_headings_name_themselves_as_next() {
    let template = Template::from_yaml("meta:\n  name: shared_notes\nstyles:\n  body:\n    char_shape: { font: 한컴바탕, size: 10pt }\n  __hwpforge_md_footnote:\n    char_shape: { font: 한컴바탕, size: 9pt }\n  __hwpforge_md_endnote:\n    char_shape: { font: 한컴바탕, size: 9pt }\nmarkdown_mapping:\n  heading1: __hwpforge_md_footnote\n  heading2: __hwpforge_md_endnote\n").unwrap();
    let bytes = wire(
        "# 제목\n\n본문[^1][^e1]\n\n[^1]: 각주\n\n[^e1]: 미주\n",
        &template,
        HancomStyleSet::Modern,
    );
    let header = Element::parse(&part(&bytes, "Contents/header.xml"));
    let styles = nodes(&header, "hh:style");
    assert_eq!(styles.len(), 46);
    assert_eq!(styles[22].attr("name"), Some("body"));
    for (position, name, next) in
        [(23, "__hwpforge_md_footnote", "23"), (24, "__hwpforge_md_endnote", "24")]
    {
        assert_eq!(styles[position].attr("name"), Some(name));
        assert_eq!(styles[position].attr("nextStyleIDRef"), Some(next));
    }
    let section = Element::parse(&part(&bytes, "Contents/section0.xml"));
    assert_eq!(section.find("hp:footNote").find("hp:p").attr("styleIDRef"), Some("23"));
    assert_eq!(section.find("hp:endNote").find("hp:p").attr("styleIDRef"), Some("24"));
}

fn body_priority_template(mapping: &str, include_body: bool) -> Template {
    let body =
        if include_body { "  body:\n    char_shape: {font: Body, size: 10pt}\n" } else { "" };
    let yaml = format!("meta:\n  name: body_selection\nstyles:\n  alpha:\n    char_shape: {{font: Alpha, size: 11pt, bold: true}}\n{body}  chosen:\n    char_shape: {{font: Chosen, size: 12pt}}\n{mapping}");
    Template::from_yaml(&yaml).unwrap()
}

// 이것을 실패시키는 것: 명시 body mapping을 다른 유효 스타일로 바꾸기.
#[test]
fn body_style_selection_keeps_its_priority() {
    for (template, name, font, size) in [
        (
            body_priority_template("markdown_mapping:\n  body: chosen", true),
            "chosen",
            "Chosen",
            1200,
        ),
        (body_priority_template("", true), "body", "Body", 1000),
        (body_priority_template("", false), "alpha", "Alpha", 1100),
    ] {
        assert_eq!(resolve_markdown_style_names(&template).unwrap().body.as_deref(), Some(name));
        let decoded = MdDecoder::decode("BODY", &template).unwrap();
        let entry = decoded.style_registry.get_style(name).unwrap();
        assert_eq!(decoded.style_registry.body_style(), Some(entry.style_ref()));
        let p = &decoded.document.sections()[0].paragraphs[0];
        assert_eq!(p.style_ref, Some(entry.style_ref()));
        let shape = decoded.style_registry.char_shape(p.runs[0].char_shape_id).unwrap();
        assert_eq!(shape.font, font);
        assert_eq!(shape.size.as_i32(), size);
    }
}

// 이것을 실패시키는 것: 공유 템플릿의 body mapping을 서식이 다른 alpha로 바꾸기.
#[test]
fn notes_do_not_replace_document_body_style() {
    use hwpforge_core::{classify_paragraph, ParaKind};
    let template = body_priority_template("markdown_mapping:\n  body: chosen", true);
    for markdown in ["BEFORE\n\nAFTER", "BEFORE[^a][^e1]\n\nAFTER\n\n[^a]: FOOT\n\n[^e1]: END\n"] {
        let decoded = MdDecoder::decode(markdown, &template).unwrap();
        let body = decoded.style_registry.get_style("chosen").unwrap();
        assert_eq!(decoded.style_registry.body_style(), Some(body.style_ref()));
        let bridge =
            HwpxRegistryBridge::from_registry_with(&decoded.style_registry, HancomStyleSet::Modern)
                .unwrap();
        let original = bridge.rebind_draft_document(decoded.document).unwrap();
        let images = ImageStore::new();
        let source_lookup = HwpxStyleLookup::new(bridge.style_store(), &images);
        let paragraph_semantics = |p: &hwpforge_core::Paragraph, lookup: &dyn StyleLookup| {
            (
                p.text_content(),
                p.page_break,
                p.column_break,
                classify_paragraph(p, lookup),
                p.runs
                    .iter()
                    .map(|run| {
                        (
                            std::mem::discriminant(&run.content),
                            lookup.char_font_name(run.char_shape_id).map(str::to_owned),
                            lookup.char_font_size(run.char_shape_id),
                            lookup.char_bold(run.char_shape_id),
                            lookup.char_italic(run.char_shape_id),
                            lookup.char_underline(run.char_shape_id),
                        )
                    })
                    .collect::<Vec<_>>(),
            )
        };
        let mut source_paragraphs = Vec::new();
        original.for_each_paragraph(|p| {
            source_paragraphs.push(paragraph_semantics(p, &source_lookup));
        });
        for p in &original.sections()[0].paragraphs {
            assert_eq!(classify_paragraph(p, &source_lookup), ParaKind::Body);
            assert_eq!(source_lookup.char_font_name(p.runs[0].char_shape_id), Some("Chosen"));
            assert_eq!(
                source_lookup.char_font_size(p.runs[0].char_shape_id).unwrap().as_i32(),
                1200
            );
            assert_eq!(source_lookup.char_bold(p.runs[0].char_shape_id), Some(false));
        }
        let bytes = HwpxEncoder::encode(
            &original.validate().unwrap(),
            bridge.style_store(),
            &ImageStore::new(),
        )
        .unwrap();
        let reread = HwpxDecoder::decode(&bytes).unwrap();
        assert!(reread.warnings.is_empty());
        let lookup = HwpxStyleLookup::new(&reread.style_store, &reread.image_store);
        let mut reread_paragraphs = Vec::new();
        reread.document.for_each_paragraph(|p| {
            reread_paragraphs.push(paragraph_semantics(p, &lookup));
        });
        assert_eq!(reread_paragraphs, source_paragraphs);
        assert_eq!(
            reread.document.sections()[0]
                .paragraphs
                .iter()
                .map(|p| p.text_content())
                .collect::<Vec<_>>(),
            ["BEFORE", "AFTER"]
        );
        let header = Element::parse(&part(&bytes, "Contents/header.xml"));
        let section = Element::parse(&part(&bytes, "Contents/section0.xml"));
        let styles = nodes(&header, "hh:style");
        let shapes = nodes(&header, "hh:charPr");
        let chosen = styles.iter().find(|s| s.attr("name") == Some("chosen")).unwrap();
        let char_id = chosen.attr("charPrIDRef").unwrap().parse::<usize>().unwrap();
        assert_eq!(shapes[char_id].attr("height"), Some("1200"));
        for p in section.children.iter().filter(|e| e.name == "hp:p") {
            assert_eq!(p.attr("styleIDRef"), chosen.attr("id"));
        }
    }
}

#[test]
fn user_style_links_resolve_after_builtin_template_extension() {
    // 이것을 실패시키는 것: `extends` 병합 뒤와 registry 생성의 스타일 연결 해석을 모두 건너뛰기.
    let template = Template::from_yaml(
        r#"
meta: {name: custom, extends: default}
styles:
  child:
    based_on: parent
    char_shape: {font: Arial}
  parent:
    char_shape: {font: Arial, size: 17pt, italic: true}
"#,
    )
    .unwrap();
    let decoded = MdDecoder::decode("본문", &template).unwrap();
    let entry = decoded.style_registry.get_style("child").unwrap();
    let chars = decoded.style_registry.char_shape(entry.char_shape_id).unwrap();
    assert_eq!(chars.size.as_i32(), 1700);
    assert!(chars.italic);
}

// 이것을 실패시키는 것: 명시→공개→예약→자동 우선순위 교환, 사용자 기본값 강제 또는 별칭 등록.
#[test]
fn selected_note_styles_reach_note_paragraphs_without_public_aliases() {
    for (extra, mapping, expected, absent) in [
        ("", "", [("footnote", 900), ("endnote", 900)], false),
        (
            concat!(
                "  __hwpforge_md_footnote: {char_shape: {font: Arial, size: 19pt}}\n",
                "  __hwpforge_md_endnote: {char_shape: {font: Arial, size: 20pt}}\n",
            ),
            "",
            [("__hwpforge_md_footnote", 1900), ("__hwpforge_md_endnote", 2000)],
            true,
        ),
        (
            concat!(
                "  footnote: {char_shape: {font: Arial, size: 17pt}}\n",
                "  endnote: {char_shape: {font: Arial, size: 18pt}}\n",
                "  __hwpforge_md_footnote: {char_shape: {font: Arial, size: 19pt}}\n",
                "  __hwpforge_md_endnote: {char_shape: {font: Arial, size: 20pt}}\n",
            ),
            "",
            [("footnote", 1700), ("endnote", 1800)],
            false,
        ),
        (
            concat!(
                "  footnote: {char_shape: {font: Arial, size: 17pt}}\n",
                "  endnote: {char_shape: {font: Arial, size: 18pt}}\n",
                "  note_text: {char_shape: {font: Arial, size: 11pt}}\n",
                "  end_text: {char_shape: {font: Arial, size: 12pt}}\n",
            ),
            "markdown_mapping: {footnote: note_text, endnote: end_text}\n",
            [("note_text", 1100), ("end_text", 1200)],
            false,
        ),
    ] {
        let input = Template::from_yaml(&format!(
            concat!(
                "meta: {{name: notes}}\n",
                "styles:\n",
                "  body: {{char_shape: {{font: Arial, size: 10pt}}}}\n",
                "{extra}{mapping}",
            ),
            extra = extra,
            mapping = mapping
        ))
        .unwrap();
        let decoded =
            MdDecoder::decode("body[^1] and[^e1]\n\n[^1]: note text\n\n[^e1]: end text\n", &input)
                .unwrap();
        let mut actual = Vec::new();
        decoded.document.for_each_paragraph(|paragraph| {
            if ["note text", "end text"].contains(&paragraph.text_content().as_str()) {
                let name = decoded
                    .style_registry
                    .style_entries()
                    .iter()
                    .find(|(_, e)| Some(e.style_ref()) == paragraph.style_ref)
                    .unwrap()
                    .0
                    .as_str();
                let size = decoded
                    .style_registry
                    .char_shape(paragraph.runs[0].char_shape_id)
                    .unwrap()
                    .size
                    .as_i32();
                actual.push((name, size));
            }
        });
        assert_eq!(actual, expected);
        if !mapping.is_empty() {
            for (name, size) in [("footnote", 1700), ("endnote", 1800)] {
                let entry = decoded.style_registry.get_style(name).unwrap();
                assert_eq!(
                    decoded.style_registry.char_shape(entry.char_shape_id).unwrap().size.as_i32(),
                    size
                );
            }
        }
        if absent {
            assert_eq!(decoded.style_registry.get_style("footnote"), None);
            assert_eq!(decoded.style_registry.get_style("endnote"), None);
        }
    }
}

// 이것을 실패시키는 것: 명시 주석 매핑보다 공개 이름을 먼저 선택.
// 안내서의 완결된 YAML 예시를 복사하며, 문서 파일은 읽지 않는다.
#[test]
fn documented_note_mapping_selects_the_named_user_shapes() {
    let yaml = r#"
meta:
  name: note_styles
styles:
  body:
    char_shape: {font: Arial, size: 10pt}
  footnote:
    char_shape: {font: Arial, size: 17pt}
  endnote:
    char_shape: {font: Arial, size: 18pt}
  note_text:
    based_on: body
    char_shape: {size: 11pt}
  end_text:
    based_on: body
    char_shape: {size: 12pt}
markdown_mapping:
  footnote: note_text
  endnote: end_text
"#;
    let input = Template::from_yaml(yaml).unwrap();
    let decoded =
        MdDecoder::decode("body[^1] and[^e1]\n\n[^1]: note text\n\n[^e1]: end text\n", &input)
            .unwrap();
    let mut actual = Vec::new();
    decoded.document.for_each_paragraph(|paragraph| {
        if ["note text", "end text"].contains(&paragraph.text_content().as_str()) {
            let name = decoded
                .style_registry
                .style_entries()
                .iter()
                .find(|(_, entry)| Some(entry.style_ref()) == paragraph.style_ref)
                .unwrap()
                .0
                .as_str();
            let height = decoded
                .style_registry
                .char_shape(paragraph.runs[0].char_shape_id)
                .unwrap()
                .size
                .as_i32();
            actual.push((name, height));
        }
    });
    assert_eq!(actual, [("note_text", 1100), ("end_text", 1200)]);
}
