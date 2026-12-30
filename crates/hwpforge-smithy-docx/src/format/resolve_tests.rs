use super::*;

// 이것을 실패시키는 것: anchor 범위 검사를 빼거나 넘친 합을 포화시켜 정상 좌표로 반환.
#[test]
fn marker_anchor_rejects_out_of_range_coordinates() {
    assert_eq!(marker_anchor(-50_000_000, -50_000_000).unwrap(), -100_000_000);
    assert_eq!(marker_anchor(50_000_000, 50_000_000).unwrap(), 100_000_000);
    assert!(marker_anchor(-100_000_000, -1).is_err());
    assert!(marker_anchor(100_000_000, 1).is_err());
    assert!(marker_anchor(i32::MAX, i32::MAX).is_err());
}

// 이것을 실패시키는 것: 중간 반올림·절삭, 음수 반올림 방향 반전, 비유한 값 허용.
#[test]
fn rational_units_and_float_canonicalization() {
    for (text, want) in [
        ("0.005pt", 1),
        ("-0.005pt", -1),
        ("1in", 7200),
        ("914400EMU", 7200),
        ("1pc", 1200),
        ("25.4mm", 7200),
        ("2.54cm", 7200),
        ("-0pt", 0),
    ] {
        assert_eq!(units::length(text, 1, -100_000_000).unwrap(), want);
    }
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 2147483648.0] {
        assert!(units::canonical_float(value).is_err());
    }
    assert_eq!(units::canonical_float(-0.0).unwrap().to_bits(), 0);
    assert!(units::length("1000000.001pt", 1, -100_000_000).is_err());
    assert!(units::length("9999999999999999999999999999999999999999999", 1, -100_000_000).is_err());
}

fn definitions(styles: &str) -> Definitions {
    let mut d = Definitions::default();
    let xml = format!("<w:styles xmlns:w='{}'>{styles}</w:styles>", crate::xml::W_NS.1);
    d.read(
        xml.as_bytes(),
        "styles.xml",
        "styles",
        &mut crate::xml::TextBudget::default(),
        &mut vec![],
    )
    .unwrap();
    d
}

// 이것을 실패시키는 것: 표 단계 생략, 직접 번호의 스타일 들여쓰기 재덮기, 종류 사이 false 뒤집기, 직접 false 덮어쓰기 생략.
#[test]
fn table_context_precedes_numbering_paragraph_character_and_direct() {
    let mut d=definitions("<w:docDefaults><w:rPrDefault><w:rPr><w:b w:val='0'/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type='table' w:styleId='t'><w:rPr><w:b/></w:rPr><w:pPr><w:ind w:left='1440'/></w:pPr></w:style><w:style w:type='paragraph' w:styleId='p'><w:rPr><w:b/></w:rPr><w:pPr><w:ind w:left='360'/></w:pPr></w:style>");
    let mut level = Delta::default();
    level.para.left = Some(3600);
    d.abstracts.insert(
        1,
        std::collections::BTreeMap::from([(
            0,
            super::super::lists::Level { delta: level, defined: true, ..Default::default() },
        )]),
    );
    d.numbers.insert(
        7,
        super::super::definitions::Number { abstract_id: Some(1), ..Default::default() },
    );
    let mut warnings = vec![];
    let mut r = Resolver::new(d, false, &mut warnings).unwrap();
    let mut direct = Delta::default();
    direct.para.num_id = Some(7);
    let v = r
        .context(
            Some(r.definitions.style_key("t", "test", "style").unwrap()),
            Some(r.definitions.style_key("p", "test", "style").unwrap()),
            &direct,
            "body",
            &mut warnings,
        )
        .unwrap();
    assert_eq!(v.para.left, Some(3600));
    assert_eq!(v.char.toggles[0], Some(false));
    let v = r
        .context(
            Some(r.definitions.style_key("t", "test", "style").unwrap()),
            None,
            &direct,
            "body",
            &mut warnings,
        )
        .unwrap();
    assert_eq!(v.para.left, Some(3600));
    assert_eq!(v.char.toggles[0], Some(true));
    r.definitions.defaults.char.toggles[0] = Some(true);
    let from_true = r
        .context(
            Some(r.definitions.style_key("t", "test", "style").unwrap()),
            None,
            &direct,
            "body",
            &mut warnings,
        )
        .unwrap();
    assert_eq!(from_true.char.toggles[0], Some(false));
    direct.char.toggles[0] = Some(false);
    direct.para.left = Some(900);
    let v = r
        .context(
            Some(r.definitions.style_key("t", "test", "style").unwrap()),
            None,
            &direct,
            "body",
            &mut warnings,
        )
        .unwrap();
    assert_eq!(v.para.left, Some(900));
    assert_eq!(v.char.toggles[0], Some(false));
}

// 이것을 실패시키는 것: 해시 일치만으로 다른 모양 합치기, 모양·delta 한도 검사 제거.
#[test]
fn intern_collision_verification_and_admission() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let plain = Delta::default();
    let a = r.char_shape(&plain, "test", &mut vec![]).unwrap().id;
    // Place the wrong candidate into the real hash bucket before its correct candidate.
    let mut bold = plain.clone();
    bold.char.toggles[0] = Some(true);
    let b = r.char_shape(&bold, "test", &mut vec![]).unwrap().id;
    let wrong = r.chars.values().flatten().find(|(_, id)| *id == b).copied().unwrap();
    for bucket in r.chars.values_mut() {
        bucket.insert(0, wrong);
    }
    assert_eq!(r.char_shape(&plain, "test", &mut vec![]).unwrap().id, a);
    let p = r.para_shape(&plain).unwrap();
    let mut ind = plain.clone();
    ind.para.left = Some(100);
    let q = r.para_shape(&ind).unwrap();
    for bucket in r.paras.values_mut() {
        bucket.insert(0, q);
    }
    assert_eq!(r.para_shape(&plain).unwrap(), p);
    let shape = r.registry.para_shapes[0].clone();
    r.registry.para_shapes.resize(262_142, shape);
    assert!(r.admit_shape().is_err());
    r.inputs.resize(262_144, RunInput::default());
    assert!(r.run_input(bold, None).is_err());
}

// 이것을 실패시키는 것: 음수 0과 양수 0을 다른 key로 등록, None/false 같은 최종값 분리.
#[test]
fn canonical_effective_values_share_shapes() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let a = Delta::default();
    let mut b = a.clone();
    b.char.toggles = [Some(false); 5];
    b.char.size = Some(1000);
    b.char.color = Some(0);
    b.para.line = Some(240);
    b.para.before = Some(0);
    assert_eq!(
        r.char_shape(&a, "test", &mut vec![]).unwrap().id,
        r.char_shape(&b, "test", &mut vec![]).unwrap().id
    );
    b.char.fonts[1] = Some(r.fallback_font);
    assert_ne!(
        r.char_shape(&a, "test", &mut vec![]).unwrap().id,
        r.char_shape(&b, "test", &mut vec![]).unwrap().id
    );
    assert_eq!(r.para_shape(&a).unwrap(), r.para_shape(&b).unwrap());
}

// 이것을 실패시키는 것: 유효 조합 캐시를 매 run마다 다시 계산, 글꼴 문자열 확장 예산 누락.
#[test]
fn combination_cache_counts_and_font_storage_are_bounded() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let id = r.run_input(Delta::default(), None).unwrap();
    let mut p = Paragraph::new(ParaShapeIndex::new(0));
    for _ in 0..100 {
        p.add_run(hwpforge_core::Run::text("A", id));
    }
    r.finish((&mut p, &[], None, &[], &[]), None, &Delta::default(), None, "body", &mut vec![])
        .unwrap();
    assert_eq!(r.combinations_built, 1);
    r.owned_font_bytes = 64 * 1024 * 1024;
    let font = r.definitions.fonts.intern("another font", "test", "font").unwrap();
    assert!(r.font(font).is_err());
}

// 이것을 실패시키는 것: 여덟 theme 참조 중 하나를 다른 슬롯으로 연결, 조건부 표 bold 적용.
#[test]
fn theme_reference_table_and_whole_table_properties() {
    let theme = Theme {
        fonts: [
            [Some(FontKey(0)), Some(FontKey(1)), Some(FontKey(2))],
            [Some(FontKey(3)), Some(FontKey(4)), Some(FontKey(5))],
        ],
        ..Default::default()
    };
    for (name, expected) in [
        ("majorAscii", FontKey(0)),
        ("majorHAnsi", FontKey(0)),
        ("majorEastAsia", FontKey(1)),
        ("majorBidi", FontKey(2)),
        ("minorAscii", FontKey(3)),
        ("minorHAnsi", FontKey(3)),
        ("minorEastAsia", FontKey(4)),
        ("minorBidi", FontKey(5)),
    ] {
        assert_eq!(theme.font(name), Some(expected));
    }
    assert!(theme.font("unknown").is_none());
    let d=definitions("<w:style w:type='table' w:styleId='t'><w:tblStylePr w:type='firstRow'><w:rPr><w:b/></w:rPr></w:tblStylePr><w:tblStylePr w:type='wholeTable'><w:rPr><w:i/></w:rPr></w:tblStylePr></w:style>");
    let r = Resolver::new(d, false, &mut vec![]).unwrap();
    let v = r
        .context(
            Some(r.definitions.style_key("t", "test", "style").unwrap()),
            None,
            &Delta::default(),
            "body",
            &mut vec![],
        )
        .unwrap();
    assert_eq!(v.char.toggles[0], None);
    assert_eq!(v.char.toggles[1], Some(true));
}

// 이것을 실패시키는 것: 출력되지 않는 cs 이름을 정의 한도에서 제외, 공유 이름을 매번 새 정의로 계수.
#[test]
fn source_fonts_and_definition_level_duplicates_are_bounded() {
    let mut d = Definitions::default();
    for i in 0..16_384 {
        d.fonts.intern(&format!("f{i}"), "part", "font").unwrap();
    }
    d.fonts.intern("f0", "part", "font").unwrap();
    assert!(matches!(
        d.fonts.intern("overflow", "part", "font"),
        Err(DocxError::Limit {
            resource: "source font definitions",
            observed: 16385,
            limit: 16384,
            ..
        })
    ));
    let xml=format!("<w:numbering xmlns:w='{}'><w:num w:numId='1'><w:lvlOverride w:ilvl='0'><w:lvl w:ilvl='0'/><w:lvl w:ilvl='0'/></w:lvlOverride></w:num></w:numbering>",crate::xml::W_NS.1);
    assert!(Definitions::default()
        .read(
            xml.as_bytes(),
            "part",
            "numbering",
            &mut crate::xml::TextBudget::default(),
            &mut vec![]
        )
        .is_err());
}

fn key_bytes(value: &impl std::hash::Hash) -> usize {
    struct Bytes(usize);
    impl std::hash::Hasher for Bytes {
        fn finish(&self) -> u64 {
            0
        }
        fn write(&mut self, bytes: &[u8]) {
            self.0 += bytes.len();
        }
    }
    let mut bytes = Bytes(0);
    value.hash(&mut bytes);
    bytes.0
}

// 이것을 실패시키는 것: 정수 글꼴/스타일 키를 공유 문자열 해시로 복원, 문맥·표식 캐시 제거, 폭 속성 세 필드를 Hash에서 누락.
#[test]
fn shared_identifiers_do_not_scale_with_references() {
    for length in [1024, 4096] {
        let font = "F".repeat(length);
        let style = "S".repeat(length);
        let mut d = definitions(&format!("<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:hAnsi='{font}'/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type='paragraph' w:styleId='{style}' w:default='1'/>") );
        let font_key = d.defaults.char.fonts[1].unwrap();
        d.theme.fonts[1][0] = Some(font_key);
        let mut r = Resolver::new(d, false, &mut vec![]).unwrap();
        let mut delta = Delta::default();
        let e = Element {
            namespace: Rc::from(crate::xml::W_NS.1),
            namespace_id: crate::xml::W_NS.0,
            name: "rFonts".into(),
            attributes: vec![(crate::xml::W_NS.0, "hAnsiTheme".into(), "minorHAnsi".into())],
        };
        let initial = (
            r.definitions.fonts.hash_bytes,
            r.definitions.fonts.comparison_bytes,
            r.definitions.fonts.copied_bytes,
            r.definitions.style_lookup_bytes.get(),
            r.copied_font_bytes,
            r.definitions.style_comparison_bytes.get(),
            r.definitions.style_copied_bytes,
        );
        for _ in 0..128 {
            r.property(&mut delta, &e, true, "body", "rFonts", &mut vec![]).unwrap();
            let input = r.run_input(delta.clone(), None).unwrap();
            let mut p = Paragraph::new(ParaShapeIndex::new(0));
            p.add_run(hwpforge_core::Run::text("A", input));
            r.finish(
                (&mut p, &[], None, &[], &[]),
                None,
                &Delta::default(),
                Some((&delta, None)),
                "body",
                &mut vec![],
            )
            .unwrap();
            assert_eq!(p.end_char_shape, Some(CharShapeIndex::new(0)));
        }
        assert_eq!(
            (
                r.definitions.fonts.hash_bytes - initial.0,
                r.definitions.fonts.comparison_bytes - initial.1,
                r.definitions.fonts.copied_bytes - initial.2,
                r.definitions.style_lookup_bytes.get() - initial.3,
                r.copied_font_bytes - initial.4,
                r.definitions.style_comparison_bytes.get() - initial.5,
                r.definitions.style_copied_bytes - initial.6
            ),
            (0, 0, 0, 0, 0, 0, 0)
        );
        assert_eq!(
            (r.contexts.len(), r.combinations.len(), r.marks.len(), r.char_shape_calls),
            (1, 1, 1, 3)
        );
        assert_eq!(key_bytes(&font_key), 8);
        assert_eq!(key_bytes(&r.default_paragraph.unwrap()), 8);
        // Width fields add three 8-byte Option<i32> None discriminants: a fixed
        // 24 bytes independent of reference count for marker/layout keys.
        assert_eq!(key_bytes(&delta), 468);
        for i in 0..16 {
            let input = r.run_input(delta.clone(), None).unwrap();
            let mut p = Paragraph::new(ParaShapeIndex::new(0));
            p.add_run(hwpforge_core::Run::text("A", input));
            let mut direct = Delta::default();
            direct.para.left = Some(i);
            r.finish(
                (&mut p, &[], None, &[], &[]),
                None,
                &direct,
                Some((&delta, None)),
                "body",
                &mut vec![],
            )
            .unwrap();
        }
        assert_eq!(r.copied_font_bytes - initial.4, 0);
        assert_eq!(r.registry.char_shape_count(), 1);
    }
}

// 이것을 실패시키는 것: 정의의 자식마다 현재 ID 재조회, 스타일마다 part 문자열 재할당.
#[test]
fn definition_children_and_shared_part_have_linear_byte_work() {
    for length in [1024, 4096] {
        let id = "s".repeat(length);
        let part = "p".repeat(60 * 1024);
        let children = "<w:name w:val='label'/><w:rPr><w:b/></w:rPr>".repeat(128);
        let styles = format!("<w:styles xmlns:w='{}'><w:style w:type='character' w:styleId='{id}'>{children}</w:style>{}</w:styles>", crate::xml::W_NS.1, (0..128).map(|i| format!("<w:style w:type='character' w:styleId='x{i}'/>")).collect::<String>());
        let mut d = Definitions::default();
        d.read(
            styles.as_bytes(),
            &part,
            "styles",
            &mut crate::xml::TextBudget::default(),
            &mut vec![],
        )
        .unwrap();
        assert_eq!(d.part_copied_bytes, 61440);
        assert_eq!(d.style_lookup_bytes.get() - length, 402);
        let parts: Vec<_> = d.styles.iter().flatten().map(|s| &s.part).collect();
        assert!(parts.iter().all(|p| Rc::ptr_eq(parts[0], p)));
    }
}

// 이것을 실패시키는 것: 문맥·최종 조합·문단 표식 개수 한도 삭제 또는 캐시 적중에 한도 적용.
#[test]
fn context_and_combination_limits_precede_allocation() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let run = r.run_input(Delta::default(), None).unwrap();
    let make = || {
        let mut p = Paragraph::new(ParaShapeIndex::new(0));
        p.add_run(hwpforge_core::Run::text("A", run));
        p
    };
    for i in 0..262_144 {
        let mut d = Delta::default();
        d.para.left = Some(i);
        r.contexts.insert((d, CharDelta::default()), i as usize);
    }
    assert!(matches!(
        r.finish(
            (&mut make(), &[], None, &[], &[]),
            None,
            &Delta::default(),
            None,
            "body",
            &mut vec![]
        ),
        Err(DocxError::Limit { resource: "format contexts", observed: 262145, limit: 262144, .. })
    ));
    r.contexts.clear();
    let c = r.char_shape(&Delta::default(), "test", &mut vec![]).unwrap();
    for i in 0..262_144 {
        r.combinations.insert((i + 1, 0), c.clone());
    }
    assert!(matches!(
        r.finish(
            (&mut make(), &[], None, &[], &[]),
            None,
            &Delta::default(),
            None,
            "body",
            &mut vec![]
        ),
        Err(DocxError::Limit {
            resource: "format combinations",
            observed: 262145,
            limit: 262144,
            ..
        })
    ));
    r.combinations.clear();
    for i in 0..262_144 {
        r.marks.insert((i + 1, 0), c.clone());
    }
    assert!(matches!(
        r.finish(
            (&mut make(), &[], None, &[], &[]),
            None,
            &Delta::default(),
            Some((&Delta::default(), None)),
            "body",
            &mut vec![]
        ),
        Err(DocxError::Limit {
            resource: "paragraph mark combinations",
            observed: 262145,
            limit: 262144,
            ..
        })
    ));
    r.marks.insert((0, 0), c);
    assert!(r
        .finish(
            (&mut make(), &[], None, &[], &[]),
            None,
            &Delta::default(),
            Some((&Delta::default(), None)),
            "body",
            &mut vec![]
        )
        .is_ok());
}

// 이것을 실패시키는 것: 공통 진단의 전달 위치/분류/동작 변경, missing이 없는 출력에도 경고 합성.
#[test]
fn diagnostic_projection_uses_only_supplied_bits_and_location() {
    let mut warnings = vec![];
    format_warnings(0, false, "part", "definition", &mut warnings).unwrap();
    assert_eq!(warnings.len(), 0);
    format_warnings(8, true, "part", "definition", &mut warnings).unwrap();
    assert_eq!(
        warnings
            .iter()
            .map(|w| (w.code(), w.loss(), w.action(), w.count(), w.part(), w.location()))
            .collect::<Vec<_>>(),
        [
            (
                "DOCX_FORMAT_DEFAULTED",
                "east_asian_font",
                "use_general_font",
                1,
                Some("part"),
                Some("definition")
            ),
            (
                "DOCX_SCRIPT_FORMAT_COLLAPSED",
                "script_format",
                "select_supported_slots",
                1,
                Some("part"),
                Some("definition")
            ),
        ]
    );
}

// 이것을 실패시키는 것: 부호를 잃은 절댓값 최솟값 비교, 반올림된 값 비교, 경계의 등호 거부.
#[test]
fn rational_minima_keep_signed_values_and_exact_boundaries() {
    for (value, minimum, expected) in [
        ("-0.004pt", 0, Err("length below minimum")),
        ("-0.004pt", -100_000_000, Ok(0)),
        ("-0.000pt", 0, Ok(0)),
        ("0.009pt", 1, Err("length below minimum")),
        ("0.01pt", 1, Ok(1)),
        ("-0.015pt", -1, Err("length below minimum")),
        ("-0.01pt", -1, Ok(-1)),
        ("1000000pt", 0, Ok(100_000_000)),
        ("-1000000pt", -100_000_000, Ok(-100_000_000)),
    ] {
        assert_eq!(units::length(value, 5, minimum), expected, "{value}");
    }
}

// 이것을 실패시키는 것: 표식 캐시 적중 무시, 캐시 입력에서 문자 스타일 제거, 직접 pPr를 문자 스타일 앞에만 적용.
#[test]
fn styled_marks_cache_character_resolution_and_keep_direct_precedence() {
    let mut r = Resolver::new(definitions("<w:style w:type='character' w:styleId='c'><w:rPr><w:b/><w:sz w:val='30'/></w:rPr></w:style>"), false, &mut vec![]).unwrap();
    let style = r.definitions.style_key("c", "body", "rStyle").unwrap();
    let mut direct = Delta::default();
    direct.char.toggles[0] = Some(false);
    let mark = Delta::default();
    let input = r.run_input(mark.clone(), Some(style)).unwrap();
    for _ in 0..3 {
        let mut p = Paragraph::new(ParaShapeIndex::new(0));
        p.add_run(hwpforge_core::Run::text("A", input));
        r.finish(
            (&mut p, &[], None, &[], &[]),
            None,
            &direct,
            Some((&mark, Some(style))),
            "body",
            &mut vec![],
        )
        .unwrap();
        for id in [p.runs[0].char_shape_id, p.end_char_shape.unwrap()] {
            let c = &r.registry.char_shapes[id.get()];
            assert_eq!((c.size.as_i32(), c.bold), (1500, false));
        }
    }
    assert_eq!(
        (r.contexts.len(), r.combinations.len(), r.marks.len(), r.char_shape_calls),
        (1, 1, 1, 2)
    );
}

// 이것을 실패시키는 것: 같은 base를 가진 문맥에서 직접 문자 delta를 캐시 키에서 제외.
#[test]
fn character_cache_context_keeps_direct_delta_for_runs_and_marks() {
    let mut d =
        definitions("<w:style w:type='character' w:styleId='c'><w:rPr><w:b/></w:rPr></w:style>");
    d.defaults.char.toggles[0] = Some(false);
    let mut r = Resolver::new(d, false, &mut vec![]).unwrap();
    let style = r.definitions.style_key("c", "body", "rStyle").unwrap();
    let empty = Delta::default();
    let input = r.run_input(empty.clone(), Some(style)).unwrap();
    let mut direct = Delta::default();
    direct.char.toggles[0] = Some(false);
    for (delta, expected) in [(&empty, true), (&direct, false), (&empty, true), (&direct, false)] {
        let mut p = Paragraph::new(ParaShapeIndex::new(0));
        p.add_run(hwpforge_core::Run::text("A", input));
        r.finish(
            (&mut p, &[], None, &[], &[]),
            None,
            delta,
            Some((&empty, Some(style))),
            "body",
            &mut vec![],
        )
        .unwrap();
        assert_eq!(r.registry.char_shapes[p.runs[0].char_shape_id.get()].bold, expected);
        assert_eq!(r.registry.char_shapes[p.end_char_shape.unwrap().get()].bold, expected);
    }
    assert_eq!(
        (r.contexts.len(), r.combinations.len(), r.marks.len(), r.char_shape_calls),
        (2, 2, 2, 4)
    );
}

// 이것을 실패시키는 것: 출력 글꼴 예산 누락·경계 거부 또는 캐시 적중에 예산 적용.
#[test]
fn output_font_storage_has_an_independent_budget() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    for i in 10..262_153 {
        r.fonts.insert(FontKey(i), FontIndex::new(0));
    }
    assert_eq!(r.font(r.fallback_font).unwrap().get(), 0);
    assert_eq!(r.fonts.len(), 262_144);
    assert_eq!(r.font(r.fallback_font).unwrap().get(), 0);
    let overflow = r.definitions.fonts.intern("overflow", "part", "font").unwrap();
    assert!(matches!(
        r.font(overflow),
        Err(DocxError::Limit { resource: "output fonts", observed: 262145, limit: 262144, .. })
    ));
}

// 이것을 실패시키는 것: 수동 해시에서 목록 배치 제외.
#[test]
fn paragraph_interning_includes_marker_layout() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let mut s = ParaShape::default();
    let start = ListTextStart::FromAnchor(unit(1800).unwrap());
    for m in [
        ListMarkerLayout::new(ListMarkerAlign::Left, start).unwrap(),
        ListMarkerLayout::new(ListMarkerAlign::Right, start).unwrap(),
        ListMarkerLayout::new(
            ListMarkerAlign::Left,
            ListTextStart::AfterMarker(unit(1800).unwrap()),
        )
        .unwrap(),
        ListMarkerLayout::new(ListMarkerAlign::Left, ListTextStart::FromAnchor(unit(0).unwrap()))
            .unwrap(),
    ] {
        s.list_marker = Some(m);
        let id = r.intern_para(s.clone()).unwrap();
        assert_eq!(r.intern_para(s.clone()).unwrap(), id);
    }
    let mut m = s.list_marker.unwrap();
    m.char_shape = Some(CharShapeIndex::new(1));
    s.list_marker = Some(m);
    r.intern_para(s).unwrap();
    assert_eq!(r.paras.len(), 5);
    assert_eq!(r.para_comparisons.get(), 4);
    assert!(r.paras.values().all(|b| b.len() == 1));
}
// 이것을 실패시키는 것: 분할 후속 문단에서 목록만 제거하고 배치 유지.
#[test]
fn word_split_clears_marker_layout() {
    let mut d = Delta::default();
    d.para.projected_list = Some(lists::ListRef::Number(0, 0));
    d.para.projected_marker = Some(
        ListMarkerLayout::new(
            ListMarkerAlign::Left,
            ListTextStart::FromAnchor(unit(1800).unwrap()),
        )
        .unwrap(),
    );
    assert!(Resolver::fragment_shape(&d, true, false).para.projected_marker.is_some());
    let next = Resolver::fragment_shape(&d, false, true);
    assert!(next.para.projected_list.is_none());
    assert!(next.para.projected_marker.is_none());
}

// 이것을 실패시키는 것: 숫자/점 동일 폭, 문자별 선반올림, unchecked 곱셈.
#[test]
fn word_marker_width_uses_measured_ratios() {
    for (size, ratio, want) in
        [(1100, 848, 848), (1100, 1454, 1454), (1100, 508, 508), (1400, 848, 1079), (1, 1454, 1)]
    {
        assert_eq!(measured_marker_width(size, ratio).unwrap(), want);
    }
    let mut h = hwpforge_core::ParaHead {
        level: 1,
        start: 1,
        num_format: hwpforge_foundation::NumberFormatType::Digit,
        text: "^1.".into(),
        checkable: false,
    };
    assert_eq!(
        measured_template_ratio(&h.text, 0, |i| (i == 0
            && h.num_format == hwpforge_foundation::NumberFormatType::Digit)
            .then_some(1))
        .unwrap(),
        Some(848)
    );
    assert_eq!(
        measured_template_ratio(&h.text, 0, |i| (i == 0
            && h.num_format == hwpforge_foundation::NumberFormatType::Digit)
            .then_some(10))
        .unwrap(),
        Some(1454)
    );
    h.text = "10.^1.2".into();
    assert_eq!(
        measured_template_ratio(&h.text, 0, |i| (i == 0
            && h.num_format == hwpforge_foundation::NumberFormatType::Digit)
            .then_some(10))
        .unwrap(),
        Some(3514)
    );
    h.text = "^1.^1".into();
    assert_eq!(
        measured_template_ratio(&h.text, 0, |i| (i == 0
            && h.num_format == hwpforge_foundation::NumberFormatType::Digit)
            .then_some(10))
        .unwrap(),
        None
    );
    assert!(measured_marker_width(i32::MAX, u64::MAX).is_err());
    assert!(measured_marker_width(2, 1_u64 << 63).is_err());
}
// 이것을 실패시키는 것: signed ceiling 대신 truncation 또는 목표 범위 검사 누락.
#[test]
fn word_default_tab_arithmetic_is_checked() {
    assert_eq!(default_tab_gap(3000, 0, 3600, ListMarkerAlign::Left).unwrap(), (0, true));
    assert_eq!(default_tab_gap(-4500, 848, 3600, ListMarkerAlign::Left).unwrap(), (900, true));
    assert_eq!(default_tab_gap(3300, 849, 4000, ListMarkerAlign::Center).unwrap(), (700, false));
    assert_eq!(default_tab_gap(2752, 848, 3600, ListMarkerAlign::Left).unwrap(), (848, true));
    for (a, w, t) in [(100_000_000, 848, 3600), (-99_999_999, 100_000_000, 100_000_000), (0, 1, 0)]
    {
        assert!(default_tab_gap(a, w, t, ListMarkerAlign::Left).is_err());
    }
}

// 이것을 실패시키는 것: 자동 간격의 해시 또는 동등성에서 새 설정을 누락.
#[test]
fn auto_spacing_participates_in_paragraph_interning() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let mut ids = vec![];
    for spacing in [
        None,
        Some(EastAsianAutoSpacing::new(false, false)),
        Some(EastAsianAutoSpacing::new(false, true)),
        Some(EastAsianAutoSpacing::new(true, false)),
        Some(EastAsianAutoSpacing::new(true, true)),
    ] {
        let mut delta = Delta::default();
        if let Some(s) = spacing {
            delta.para.auto_space_de = Some(s.latin);
            delta.para.auto_space_dn = Some(s.digit);
        }
        let id = r.para_shape(&delta).unwrap();
        assert_eq!(r.registry.para_shapes[id.get()].east_asian_auto_spacing, spacing);
        assert_eq!(r.para_shape(&delta).unwrap(), id);
        assert!(!ids.contains(&id));
        ids.push(id);
    }
    // Distinct settings should occupy distinct hash buckets, rather than a linear scan.
    assert_eq!(r.para_comparisons.get(), 5);
}

// 이것을 실패시키는 것: 번호 값을 문단 스타일 뒤에 재적용하거나 미사용 스타일을 전역 기본으로 선택.
#[test]
fn docx_auto_spacing_uses_existing_cascade_order() {
    for stop in 0..6 {
        let props = |i| {
            if i <= stop {
                format!(
                    "<w:autoSpaceDE w:val='{}'/><w:autoSpaceDN w:val='{}'/>",
                    i % 2,
                    (i + 1) % 2
                )
            } else {
                String::new()
            }
        };
        let mut d = definitions(&format!("<w:docDefaults><w:pPrDefault><w:pPr>{}</w:pPr></w:pPrDefault></w:docDefaults><w:style w:type='table' w:styleId='t'><w:pPr>{}</w:pPr></w:style><w:style w:type='paragraph' w:styleId='base'><w:pPr>{}</w:pPr></w:style><w:style w:type='paragraph' w:styleId='p'><w:basedOn w:val='base'/></w:style><w:style w:type='paragraph' w:styleId='unused'><w:pPr><w:autoSpaceDE w:val='0'/><w:autoSpaceDN w:val='0'/></w:pPr></w:style>",props(0),props(1),props(4)));
        let delta = |i| {
            let mut v = Delta::default();
            if i <= stop {
                v.para.auto_space_de = Some(i % 2 == 1);
                v.para.auto_space_dn = Some(i % 2 == 0);
            }
            v
        };
        d.abstracts.insert(
            1,
            std::collections::BTreeMap::from([(
                0,
                super::super::lists::Level { delta: delta(2), defined: true, ..Default::default() },
            )]),
        );
        d.numbers.insert(
            7,
            super::super::definitions::Number {
                abstract_id: Some(1),
                levels: std::collections::BTreeMap::from([(
                    0,
                    super::super::lists::Level {
                        delta: delta(3),
                        defined: true,
                        ..Default::default()
                    },
                )]),
            },
        );
        let mut r = Resolver::new(d, false, &mut vec![]).unwrap();
        let mut direct = delta(5);
        direct.para.num_id = Some(7);
        let v = r
            .context(
                Some(r.definitions.style_key("t", "test", "style").unwrap()),
                Some(r.definitions.style_key("p", "test", "style").unwrap()),
                &direct,
                "body",
                &mut vec![],
            )
            .unwrap();
        let id = r.para_shape(&v).unwrap();
        // A replacement level hides the base level, so the base alone changes nothing.
        let source = if stop == 2 { 1 } else { stop };
        assert_eq!(
            r.registry.para_shapes[id.get()].east_asian_auto_spacing,
            Some(EastAsianAutoSpacing::new(source % 2 == 1, source % 2 == 0)),
            "stage {stop}"
        );
    }
}

// 이것을 실패시키는 것: 오차 띠의 경계 비교를 바꾸거나 δ를 0으로 설정.
#[test]
fn measured_tab_decision_respects_the_error_band() {
    use MeasuredTabDecision::{Advance, Keep, Uncertain};
    let decisions = [853, 852, 848, 844, 843]
        .map(|slot| hanging_tab_decision(1800, slot, 1100, Some(848), 3600, 1100).unwrap());
    assert_eq!(decisions, [Keep, Uncertain, Uncertain, Uncertain, Advance(1800)]);
    assert_eq!(
        hanging_tab_decision(1800, 1800, 1100, Some(2060), 3600, 1100).unwrap(),
        Advance(5400)
    );
    assert_eq!(hanging_tab_decision(1800, 900, 1100, Some(848), 3600, 1100).unwrap(), Keep);
    assert_eq!(hanging_tab_decision(1800, 1800, 1100, None, 3600, 1100).unwrap(), Uncertain);
    // 이것을 실패시키는 것: δ=0, 다음 격자를 한 칸으로 고정, 다음 탭 위험 띠 무시.
    for width in [1800, 1801, 5400, 5399] {
        assert_eq!(
            hanging_tab_decision(1800, 1800, 1100, Some(width), 3600, 1100).unwrap(),
            Uncertain
        );
    }
    assert_eq!(
        hanging_tab_decision(1800, 1800, 1100, Some(6000), 3600, 1100).unwrap(),
        // 기존 탭 산술을 고정한 값이며 Word에서 관찰한 값은 아니다.
        Advance(9000)
    );
    assert_eq!(
        hanging_tab_decision(1800, 1800, 1100, Some(5300), 3600, 1100).unwrap(),
        Advance(5400)
    );
    // A marker near the next grid line is still uncertain even when it clearly overflows its old slot.
    assert_eq!(hanging_tab_decision(2752, 500, 1100, Some(848), 3600, 1100).unwrap(), Uncertain);
}
// 이것을 실패시키는 것: 크기를 1100으로 고정하거나 measured_marker_width의 checked 산술을 우회.
#[test]
fn hanging_measurement_scales_and_checks_arithmetic() {
    assert_eq!(measured_marker_width(1600, 2060).unwrap(), 2996);
    assert_eq!(
        hanging_tab_decision(1800, 1800, 1600, Some(2060), 3600, 1100).unwrap(),
        MeasuredTabDecision::Advance(5400)
    );
    assert_eq!(
        hanging_tab_decision(1800, 2400, 1600, Some(2060), 3600, 1100).unwrap(),
        MeasuredTabDecision::Advance(5400)
    );
    use MeasuredTabDecision::{Advance, Keep, Uncertain};
    assert_eq!(
        [3004, 3003, 2989, 2988].map(|gap| hanging_tab_decision(
            1800,
            gap,
            1600,
            Some(2060),
            3600,
            1100
        )
        .unwrap()),
        [Keep, Uncertain, Uncertain, Advance(5400)]
    );
    assert!(hanging_tab_decision(1800, 1800, i32::MAX, Some(u64::MAX), 3600, 1100).is_err());
}

// 이것을 실패시키는 것: 미해결 또는 0인 크기를 측정 가능한 보통체 문맥으로 인정.
#[test]
fn measured_decimal_style_requires_a_resolved_positive_size() {
    let d = definitions("<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii='Malgun Gothic' w:hAnsi='Malgun Gothic'/><w:sz w:val='22'/></w:rPr></w:rPrDefault></w:docDefaults>");
    let r = Resolver::new(d, false, &mut vec![]).unwrap();
    let mut effective = r.definitions.defaults.clone();
    assert!(r.measured_decimal_style(&effective, false).is_some());
    for size in [None, Some(0)] {
        effective.char.size = size;
        assert!(r.measured_decimal_style(&effective, false).is_none());
    }
}

// 이것을 실패시키는 것: ^1이 ^10에 접두 일치하거나 숫자 리터럴 접미를 거부.
#[test]
fn measured_decimal_ratio_matches_whole_level_tokens() {
    assert_eq!(measured_template_ratio("^10.", 0, |i| (i == 0).then_some(99)).unwrap(), None);
    assert_eq!(measured_template_ratio("^10.", 9, |i| (i == 9).then_some(99)).unwrap(), Some(1454));
    assert_eq!(measured_template_ratio("^19.", 0, |i| (i == 0).then_some(99)).unwrap(), Some(2060));
}

// 이것을 실패시키는 것: 상위 참조 반복을 거부하거나 실제 참조 값의 자릿수를 한 번만 합산.
#[test]
fn measured_compound_ratio_counts_each_ancestor_reference() {
    assert_eq!(
        measured_template_ratio("^1.^1.^2", 1, |i| [Some(1234), Some(2)]
            .get(usize::from(i))
            .copied()
            .flatten())
        .unwrap(),
        Some(5938),
    );
}

// 이것을 실패시키는 것: 명목 경로에서 참조 자릿수를 1로 고정하거나 문장부호를 누락.
#[test]
fn nominal_compound_counts_share_source_digits_with_measured_ratios() {
    let widths = decimal_template_widths("^1.^1.^2", 1, line_height::CALIBRATED_DECIMAL, |i| {
        [Some(1234), Some(2)].get(usize::from(i)).copied().flatten()
    })
    .unwrap();
    assert_eq!(widths.count, Some(11));
    assert_eq!(widths.ratio, Some(5938));
    assert!(widths.compound);
    let widths =
        decimal_template_widths("(^1)", 0, line_height::CALIBRATED_DECIMAL, |_| Some(99)).unwrap();
    assert_eq!(widths.count, Some(4));
    assert_eq!(widths.ratio, None);
}

// 이것을 실패시키는 것: 대응 불가능한 생략 위치를 무시하거나 바이트 경계를 확인하지 않음.
#[test]
fn omitted_content_positions_must_address_retained_run_boundaries() {
    for position in [(1, 0), (0, 5), (0, 1)] {
        let mut resolver = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
        let input = resolver.run_input(Delta::default(), None).unwrap();
        let mut p = Paragraph::new(ParaShapeIndex::new(0));
        p.add_run(hwpforge_core::Run::text("가\n", input));
        let result = resolver.finish(
            (&mut p, &[], None, &[], &[position]),
            None,
            &Delta::default(),
            None,
            "body",
            &mut vec![],
        );
        assert!(matches!(result, Err(DocxError::Invalid { .. })), "{position:?}");
    }
    for (offset, expected) in [(0, true), (1, false)] {
        let mut resolver = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
        let input = resolver.run_input(Delta::default(), None).unwrap();
        let mut p = Paragraph::new(ParaShapeIndex::new(0));
        p.add_run(hwpforge_core::Run::table(hwpforge_core::Table::new(vec![]), input));
        let result = resolver.finish(
            (&mut p, &[], None, &[], &[(0, offset)]),
            None,
            &Delta::default(),
            None,
            "body",
            &mut vec![],
        );
        assert_eq!(result.is_ok(), expected, "object offset {offset}");
    }
}

// 이것을 실패시키는 것: 알려진 줄의 A/D를 잃거나 미등록 기여가 있는 줄의 부분 극값을 완전한 메트릭으로 노출.
#[test]
fn logical_line_results_keep_components_and_unknown_status() {
    let mut line = LogicalLine::default();
    line.height.add_body(1100, line_height::metrics("Cambria"), None);
    let mut output = CellLines::default();
    line.finish(&ParaDelta::default(), Some(&mut output), "body").unwrap();
    assert_eq!(output.metrics[0], (1045.21484375, 244.384765625, true, 1290));
    line.height.add_body(2000, line_height::metrics("맑은 고딕"), None);
    line.height.add_body(1100, None, None);
    line.finish(&ParaDelta::default(), Some(&mut output), "body").unwrap();
    assert_eq!(output.metrics[1], (0.0, 0.0, false, 2000));
}

// 이것을 실패시키는 것: 높이 합 한도 검사를 모든 줄의 결과 저장 뒤로 미루거나 실패한 줄을 먼저 저장.
#[test]
fn logical_line_rejects_overflow_before_recording_the_second_result() {
    let para = ParaDelta { line: Some(12_000_000), line_rule: Some(1), ..Default::default() };
    let mut line = LogicalLine::default();
    let mut output = CellLines::default();
    line.finish(&para, Some(&mut output), "body").unwrap();
    assert_eq!(output.metrics, vec![(0.0, 0.0, false, 60_000_000)]);
    assert_eq!(output.height, 60_000_000);
    let result = line.finish(&para, Some(&mut output), "body");
    assert!(matches!(result, Err(DocxError::Invalid { .. })));
    assert_eq!(output.metrics, vec![(0.0, 0.0, false, 60_000_000)]);
    assert_eq!(output.height, 60_000_000);
}

// 이것을 실패시키는 것: 미등록 글꼴 진단이 출력 최소 간격을 바꿨다고 서술.
#[test]
fn unknown_metrics_warning_describes_line_height_measurement() {
    let mut resolver = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let font = resolver.definitions.fonts.intern("Unknown", "body", "font").unwrap();
    let mut warnings = Vec::new();
    let mut height = line_height::Height::default();
    resolver
        .add_font_height(&mut height, 1100, [Some(font), None], false, "body", &mut warnings)
        .unwrap();
    let DocxWarning::ValueApproximated { reason, .. } = &warnings[0] else {
        panic!("expected font metric approximation");
    };
    assert_eq!(
        reason,
        "Unknown natural line metrics for 'Unknown'; line-height measurement uses fallback metrics"
    );
}

// 이것을 실패시키는 것: 숫자·점 advance나 분모 변경, 문자마다 반올림한 뒤 합산.
#[test]
fn regular_decimal_advances_round_the_sum_once() {
    for (font, size, value, expected) in [
        ("Cambria", 1600, 8, 1214),
        ("Cambria", 1600, 10, 2100),
        ("Calibri", 1600, 10, 2026),
        ("Malgun Gothic", 1100, 100, 2060),
        ("Cambria", 1300, 10, 1706),
        // The larger size detects a one-unit change to the dot advance.
        ("Cambria", 5500, 10, 7219),
    ] {
        let profile = line_height::metrics(font).unwrap().decimal.unwrap();
        let ratio =
            decimal_template_widths("^1.", 0, profile, |_| Some(value)).unwrap().ratio.unwrap();
        assert_eq!(
            scaled_marker_width(size, ratio, profile.denominator).unwrap(),
            expected,
            "{font}/{size}/{value}"
        );
    }
}

// 이것을 실패시키는 것: 새 글꼴의 굵은 번호를 하한으로 승인하거나 기울임·수직 위치·축약을 허용.
#[test]
fn decimal_profiles_preserve_formatting_admission() {
    for (font, bold_allowed) in
        [("Cambria", false), ("Calibri", false), ("맑은 고딕", true), ("Malgun Gothic", true)]
    {
        let d = definitions(&format!("<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii='{font}' w:hAnsi='{font}'/><w:sz w:val='32'/></w:rPr></w:rPrDefault></w:docDefaults>"));
        let r = Resolver::new(d, false, &mut vec![]).unwrap();
        let effective = r.definitions.defaults.clone();
        assert!(r.measured_decimal_style(&effective, false).is_some());
        let mut bold = effective.clone();
        bold.char.toggles[0] = Some(true);
        assert_eq!(r.measured_decimal_style(&bold, false).is_some(), bold_allowed);
        let mut italic = effective.clone();
        italic.char.toggles[1] = Some(true);
        assert!(r.measured_decimal_style(&italic, false).is_none());
        let mut raised = effective.clone();
        raised.char.vertical = Some(1);
        assert!(r.measured_decimal_style(&raised, false).is_none());
        assert!(r.measured_decimal_style(&effective, true).is_none());
    }
}

// 이것을 실패시키는 것: 선택 캐시 적중을 무시하거나 표 ID를 글자 모양 키에서 제외하기.
#[test]
fn selection_cache_reuses_values_and_distinguishes_range_tables() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let mut d = Delta::default();
    let a = r.definitions.fonts.intern("Ascii", "test", "font").unwrap();
    let b = r.definitions.fonts.intern("Ansi", "test", "font").unwrap();
    let e = r.definitions.fonts.intern("East", "test", "font").unwrap();
    d.char.fonts = [Some(a), Some(b), Some(e), None];
    let first = r.char_shape(&d, "test", &mut vec![]).unwrap().id;
    let bytes = r.owned_font_bytes;
    let patterns = r.selections.len();
    assert_eq!(r.char_shape(&d, "test", &mut vec![]).unwrap().id, first);
    assert_eq!(r.owned_font_bytes, bytes);
    assert_eq!(r.selections.len(), patterns);
    d.char.hint = Some(font_selection::Hint::EastAsia);
    let second = r.char_shape(&d, "test", &mut vec![]).unwrap().id;
    assert_ne!(first, second);
    let left = &r.registry.char_shapes[first.get()];
    let right = &r.registry.char_shapes[second.get()];
    assert_ne!(left.font_ranges, right.font_ranges);
    assert_eq!(
        (&left.font, &left.font_latin, &left.font_east_asian),
        (&right.font, &right.font_latin, &right.font_east_asian)
    );
    // Different patterns with the same confirmed table share a value identity.
    d.char.languages[0] = Some(Rc::from("unused"));
    assert_eq!(r.char_shape(&d, "test", &mut vec![]).unwrap().id, second);
    let wrong = r.chars.values().flatten().find(|(_, id)| *id == second).copied().unwrap();
    for bucket in r.chars.values_mut() {
        bucket.insert(0, wrong);
    }
    d.char.hint = None;
    d.char.languages[0] = None;
    assert_eq!(r.char_shape(&d, "test", &mut vec![]).unwrap().id, first);
}

// 이것을 실패시키는 것: 경계·행·복사할 가족 문자열의 메모리 예산 중 하나를 생략하기.
#[test]
fn selection_allocations_admit_boundaries_rows_and_family_copies() {
    for remaining in [0, font_selection::BOUNDARY_LIMIT * std::mem::size_of::<u32>()] {
        let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
        let mut d = Delta::default();
        d.char.languages[0] = Some(Rc::from("fresh"));
        r.owned_font_bytes = 64 * 1024 * 1024 - remaining;
        let patterns = r.selections.len();
        assert!(matches!(
            r.char_shape(&d, "test", &mut vec![]),
            Err(DocxError::Limit { resource: "materialized font bytes", .. })
        ));
        assert_eq!(r.selections.len(), patterns);
    }
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let key = r.definitions.fonts.intern("Selected only", "test", "font").unwrap();
    let mut d = Delta::default();
    d.char.fonts[3] = Some(key);
    d.char.cs = Some(true);
    r.char_shape(&d, "test", &mut vec![]).unwrap();
    d.char.size = Some(1200);
    let base_bytes =
        r.char_key(&d).0 .0.iter().map(|&k| r.definitions.fonts.name(k).len()).sum::<usize>();
    r.owned_font_bytes = 64 * 1024 * 1024 - base_bytes;
    let count = r.registry.char_shapes.len();
    assert!(matches!(
        r.char_shape(&d, "test", &mut vec![]),
        Err(DocxError::Limit { resource: "materialized font bytes", .. })
    ));
    assert_eq!(r.registry.char_shapes.len(), count);
}

// 이것을 실패시키는 것: 선택 패턴 수 검사를 빼거나 캐시 적중에도 새 패턴 예산을 요구하기.
#[test]
fn selection_pattern_limit_precedes_translation_but_allows_hits() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let d = Delta::default();
    let id = r.char_shape(&d, "test", &mut vec![]).unwrap().id;
    let (pattern, selection) =
        r.selections.iter().next().map(|(p, s)| (p.clone(), Rc::clone(s))).unwrap();
    for i in 0..MAX_SHAPES - r.selections.len() {
        let mut p = pattern.clone();
        p.languages[0] = Some(Rc::from(format!("language-{i}")));
        r.selections.insert(p, Rc::clone(&selection));
    }
    assert_eq!(r.char_shape(&d, "test", &mut vec![]).unwrap().id, id);
    let mut fresh = d;
    fresh.char.languages[0] = Some(Rc::from("fresh"));
    assert!(matches!(
        r.char_shape(&fresh, "test", &mut vec![]),
        Err(DocxError::Limit { resource: "font selection patterns", .. })
    ));
}

// 이것을 실패시키는 것: hint/cs/rtl의 직접 해제나 바인딩·언어 덮어쓰기를 누락하기.
#[test]
fn character_style_font_selection_respects_explicit_resets() {
    let d = definitions("<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii='Ascii' w:hAnsi='Ansi' w:eastAsia='East' w:cs='Complex'/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type='character' w:styleId='forced'><w:rPr><w:rFonts w:hint='eastAsia'/><w:cs/><w:rtl/><w:lang w:eastAsia='zh-CN'/></w:rPr></w:style>");
    let reset = definitions("<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:hint='default'/><w:cs w:val='0'/><w:rtl w:val='0'/><w:lang w:eastAsia='ko-KR'/></w:rPr></w:rPrDefault></w:docDefaults>").defaults;
    let style = d.style_key("forced", "test", "style").unwrap();
    let base = d.defaults.clone();
    let mut r = Resolver::new(d, false, &mut vec![]).unwrap();
    let input = RunInput { style: Some(style), ..Default::default() };
    let inherited = r.character(&base, &Delta::default(), &input, "body", &mut vec![]).unwrap().id;
    let cleared = r.character(&base, &reset, &input, "body", &mut vec![]).unwrap().id;
    let at = |id: CharShapeIndex, scalar| {
        r.registry.char_shapes[id.get()]
            .font_ranges
            .iter()
            .find(|range| range.start() <= scalar && scalar <= range.end())
            .unwrap()
            .family()
    };
    assert_eq!(at(inherited, 65), "Complex");
    assert_eq!(at(cleared, 65), "Ascii");
    assert_eq!(at(cleared, 0x2013), "Ansi");
    assert_eq!(at(cleared, 0x300c), "East");
    let mut language_reset = reset;
    language_reset.char.hint = Some(font_selection::Hint::EastAsia);
    language_reset.char.languages[1] = Some(Rc::from("zh-cn"));
    let changed = r.character(&base, &language_reset, &input, "body", &mut vec![]).unwrap().id;
    let selected = r.registry.char_shapes[changed.get()]
        .font_ranges
        .iter()
        .find(|range| range.start() <= 0xe0 && 0xe0 <= range.end())
        .unwrap()
        .family();
    assert_eq!(selected, "East");
}

// 이것을 실패시키는 것: 범위 가족을 기존 기본·영문·동아시아 가족보다 먼저 등록하거나 font를 선택 가족으로 덮기.
#[test]
fn font_registration_preserves_projection_order_before_range_families() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let before = r.registry.fonts.len();
    let mut d = Delta::default();
    for (i, name) in ["Ascii", "Ansi", "East", "Complex"].into_iter().enumerate() {
        d.char.fonts[i] = Some(r.definitions.fonts.intern(name, "test", "font").unwrap());
    }
    let id = r.char_shape(&d, "test", &mut vec![]).unwrap().id;
    let names: Vec<_> = r.registry.fonts[before..].iter().map(|font| font.as_str()).collect();
    assert_eq!(names, ["East", "Ansi", "Ascii"]);
    assert_eq!(r.registry.char_shapes[id.get()].font, "East");
    assert!(r.registry.char_shapes[id.get()]
        .font_ranges
        .iter()
        .any(|range| range.family() == "Ascii"));
}

// 이것을 실패시키는 것: hint·언어 축을 바꾸거나 cs/rtl의 명시 false를 true로 해석하기.
#[test]
fn script_forcing_properties_keep_explicit_boolean_values() {
    for (hint, expected) in
        [("default", "Ansi"), ("eastAsia", "East"), ("cs", "Ansi"), ("invalid", "Ansi")]
    {
        let d = definitions(&format!("<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii='Ascii' w:hAnsi='Ansi' w:eastAsia='East' w:hint='{hint}'/><w:lang w:val='EN-US' w:eastAsia='JA-JP' w:bidi='AR-SA'/></w:rPr></w:rPrDefault></w:docDefaults>"));
        assert_eq!(
            d.defaults.char.languages.iter().map(|value| value.as_deref()).collect::<Vec<_>>(),
            [Some("en-us"), Some("ja-jp"), Some("ar-sa")]
        );
        let delta = d.defaults.clone();
        let mut r = Resolver::new(d, false, &mut vec![]).unwrap();
        let id = r.char_shape(&delta, "test", &mut vec![]).unwrap().id;
        let family = r.registry.char_shapes[id.get()]
            .font_ranges
            .iter()
            .find(|range| range.start() <= 0x2013 && 0x2013 <= range.end())
            .unwrap()
            .family();
        assert_eq!(family, expected);
    }

    for property in ["cs", "rtl"] {
        for (value, forced) in [
            ("true", true),
            ("1", true),
            ("on", true),
            ("false", false),
            ("0", false),
            ("off", false),
            ("invalid", false),
        ] {
            let d = definitions(&format!("<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii='Ascii' w:hAnsi='Ansi' w:eastAsia='East' w:cs='Complex'/><w:{property} w:val='{value}'/></w:rPr></w:rPrDefault></w:docDefaults>"));
            let delta = d.defaults.clone();
            let mut r = Resolver::new(d, false, &mut vec![]).unwrap();
            let id = r.char_shape(&delta, "test", &mut vec![]).unwrap().id;
            let family = r.registry.char_shapes[id.get()]
                .font_ranges
                .iter()
                .find(|range| range.start() <= 65 && 65 <= range.end())
                .unwrap()
                .family();
            assert_eq!(family, if forced { "Complex" } else { "Ascii" });
        }
    }
}

// 이것을 실패시키는 것: 없는 복합 문자 크기를 문서 기본 sz로 채우거나 두 크기의 상속을 합치기.
#[test]
fn absent_complex_size_uses_application_default_after_inheritance() {
    for (default, size, size_cs, known) in [
        ("<w:sz w:val='24'/>", Some(1200), None, false),
        ("<w:sz w:val='24'/>", Some(1400), None, false),
        ("<w:sz w:val='24'/><w:szCs w:val='24'/>", None, None, true),
        ("", None, None, true),
        ("", Some(1000), None, true),
        ("", Some(1200), None, false),
        ("<w:sz w:val='24'/><w:szCs w:val='28'/>", Some(1400), None, true),
        ("<w:sz w:val='28'/><w:szCs w:val='24'/>", None, Some(1400), true),
    ] {
        for rtl in [false, true] {
            let d = definitions(&format!("<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:cs='Complex'/>{default}</w:rPr></w:rPrDefault></w:docDefaults>"));
            let mut r = Resolver::new(d, false, &mut vec![]).unwrap();
            let base = r.context(None, None, &Delta::default(), "body", &mut vec![]).unwrap();
            let mut direct = Delta::default();
            direct.char.size = size;
            direct.char.size_cs = size_cs;
            direct.char.cs = Some(!rtl);
            direct.char.rtl = Some(rtl);
            let id =
                r.character(&base, &direct, &RunInput::default(), "body", &mut vec![]).unwrap().id;
            let ranges = &r.registry.char_shapes[id.get()].font_ranges;
            assert_eq!(!ranges.is_empty(), known, "{default} {size:?} {size_cs:?} {rtl}");
            if known {
                assert!(ranges.iter().all(|range| range.family() == "Complex"));
            }
        }
    }
}

// 이것을 실패시키는 것: 확정 행 대신 이전 두 슬롯으로 높이를 선택하거나 EA 확대를 가족 선택에 결합.
#[test]
fn natural_height_reads_the_selected_family_without_changing_line_script() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let east = r.definitions.fonts.intern("맑은 고딕", "test", "font").unwrap();
    let latin = r.definitions.fonts.intern("Cambria", "test", "font").unwrap();
    let mut delta = Delta::default();
    delta.char.fonts = [Some(east), Some(latin), Some(east), None];
    delta.char.size = Some(1000);
    let result = r.char_shape(&delta, "test", &mut vec![]).unwrap();
    let cached = r.char_shape(&delta, "test", &mut vec![]).unwrap();
    assert!(Rc::ptr_eq(&result.selection, &cached.selection));
    let mut line = LogicalLine::default();
    r.add_scalar_height(&mut line, &cached, 'A', false, "body", &mut vec![]).unwrap();
    let (ascent, descent, known) = line.height.components(false);
    assert_eq!(ascent, 1287.890625);
    assert!((descent - 441.2109375).abs() < 1e-9 && known);
    assert!(!line.east);
    let mut line = LogicalLine::default();
    r.add_scalar_height(&mut line, &cached, '漢', true, "body", &mut vec![]).unwrap();
    let (ascent, descent, known) = line.height.components(true);
    assert_eq!(ascent, 1287.890625);
    assert!((descent - 441.2109375).abs() < 1e-9 && known);
}

// 이것을 실패시키는 것: 이름만으로 새 기호 지표를 승인하거나 미확인 face를 regular로 측정.
#[test]
fn selected_height_requires_measured_coverage_and_regular_face() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let old = r.definitions.fonts.intern("맑은 고딕", "test", "font").unwrap();
    for (family, scalar, bold, italic, vertical) in [
        ("Cambria", '漢', false, false, 0),
        ("Calibri", '–', false, false, 0),
        ("Unknown", '–', false, false, 0),
        ("Cambria", '–', true, false, 0),
        ("Cambria", '–', false, true, 0),
        ("Cambria", '–', false, false, 1),
    ] {
        let chosen = r.definitions.fonts.intern(family, "test", "font").unwrap();
        let mut delta = Delta::default();
        delta.char.fonts = [Some(old), Some(chosen), Some(old), None];
        delta.char.toggles[0] = Some(bold);
        delta.char.toggles[1] = Some(italic);
        delta.char.vertical = Some(vertical);
        let mut result = r.char_shape(&delta, "test", &mut vec![]).unwrap();
        result.line_fonts = [Some(old), Some(old)];
        result.selection = Rc::new(Selection {
            rows: vec![SelectedRange {
                start: scalar as u32,
                end: scalar as u32,
                family: Family::Known(chosen),
            }],
            table: 0,
        });
        let mut line = LogicalLine::default();
        r.add_scalar_height(&mut line, &result, scalar, false, "body", &mut vec![]).unwrap();
        assert_eq!(
            line.height.components(false),
            (0.0, 0.0, false),
            "{family}/{scalar}/{bold}/{italic}"
        );
    }
}

// 이것을 실패시키는 것: 확정 표 번호로 Unknown 이유를 복원하거나 갭을 새 가족으로 채움.
#[test]
fn unresolved_selection_keeps_the_existing_height_supplier() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let font = r.definitions.fonts.intern("Cambria", "test", "font").unwrap();
    let mut delta = Delta::default();
    delta.char.fonts = [Some(font); 4];
    let mut result = r.char_shape(&delta, "test", &mut vec![]).unwrap();
    for rows in [
        vec![],
        vec![SelectedRange {
            start: 0,
            end: 0x10ffff,
            family: Family::Unknown(font_selection::Unknown::Effects),
        }],
    ] {
        result.selection = Rc::new(Selection { rows, table: 0 });
        let mut line = LogicalLine::default();
        r.add_scalar_height(&mut line, &result, 'A', false, "body", &mut vec![]).unwrap();
        assert_eq!(line.height.components(false), (950.1953125, 222.16796875, true));
    }
}

// 이것을 실패시키는 것: 선택 행의 끝을 반열린 범위로 읽거나 시작 전 갭에 다음 가족을 적용.
#[test]
fn selected_family_lookup_preserves_inclusive_bounds_and_unknown_gaps() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let font = r.definitions.fonts.intern("Cambria", "test", "font").unwrap();
    let rows = [
        SelectedRange { start: 65, end: 66, family: Family::Known(font) },
        SelectedRange {
            start: 68,
            end: 69,
            family: Family::Unknown(font_selection::Unknown::Effects),
        },
    ];
    for scalar in ['A', 'B'] {
        assert_eq!(font_selection::selected_family(&rows, scalar), Some(font));
    }
    for scalar in ['@', 'C', 'D', 'E', 'F'] {
        assert_eq!(font_selection::selected_family(&rows, scalar), None);
    }
}

// 이것을 실패시키는 것: 새 cmap 글자의 선택 지표를 유보하거나 없는 글자의 지표를 승인.
#[test]
fn selected_glyph_height_follows_regular_cmap_coverage() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let old = r.definitions.fonts.intern("맑은 고딕", "test", "font").unwrap();
    let chosen = r.definitions.fonts.intern("Cambria", "test", "font").unwrap();
    let mut delta = Delta::default();
    delta.char.fonts = [Some(old), Some(chosen), Some(old), None];
    delta.char.size = Some(1000);
    let mut result = r.char_shape(&delta, "test", &mut vec![]).unwrap();
    result.line_fonts = [Some(old), Some(old)];
    for (scalar, expected) in [
        ('‒', (950.1953125, 222.16796875, true)),
        ('γ', (950.1953125, 222.16796875, true)),
        ('‣', (0.0, 0.0, false)),
    ] {
        result.selection = Rc::new(Selection {
            rows: vec![SelectedRange {
                start: scalar as u32,
                end: scalar as u32,
                family: Family::Known(chosen),
            }],
            table: 0,
        });
        let mut line = LogicalLine::default();
        r.add_scalar_height(&mut line, &result, scalar, false, "body", &mut vec![]).unwrap();
        assert_eq!(line.height.components(false), expected, "{scalar}");
    }
}

// 이것을 실패시키는 것: coverage 교집합에서 HANJA 칸 제외를 제거.
#[test]
fn forced_complex_font_keeps_hanja_height_unqualified() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let old = r.definitions.fonts.intern("Cambria", "test", "font").unwrap();
    let chosen = r.definitions.fonts.intern("맑은 고딕", "test", "font").unwrap();
    let mut delta = Delta::default();
    delta.char.fonts = [Some(old), Some(old), Some(old), Some(chosen)];
    delta.char.size = Some(1000);
    delta.char.size_cs = Some(1000);
    delta.char.cs = Some(true);
    let result = r.char_shape(&delta, "test", &mut vec![]).unwrap();
    assert_eq!(font_selection::selected_family(&result.selection.rows, '漢'), Some(chosen));
    assert_eq!(result.line_fonts, [Some(old), Some(old)]);
    let mut line = LogicalLine::default();
    r.add_scalar_height(&mut line, &result, '漢', true, "body", &mut vec![]).unwrap();
    assert_eq!(line.height.components(true), (0.0, 0.0, false));
}

// 이것을 실패시키는 것: 폭 속성 overlay 생략, 크기 결정 전 자간/커닝 환산, 직접 문턱 override 생략.
#[test]
fn character_width_inherits_raw_values_until_final_size() {
    let d = definitions("<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val='20'/><w:w w:val='50'/><w:spacing w:val='20'/><w:kern w:val='22'/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type='table' w:styleId='t'><w:rPr><w:w w:val='150'/><w:spacing w:val='-10'/><w:kern w:val='20'/></w:rPr></w:style><w:style w:type='paragraph' w:styleId='parent'><w:rPr><w:w w:val='120'/><w:spacing w:val='20'/><w:kern w:val='24'/></w:rPr></w:style><w:style w:type='paragraph' w:styleId='p'><w:basedOn w:val='parent'/><w:rPr><w:sz w:val='22'/></w:rPr></w:style><w:style w:type='character' w:styleId='c'><w:rPr><w:w w:val='80'/><w:spacing w:val='-10'/><w:kern w:val='22'/></w:rPr></w:style>");
    let mut w = vec![];
    let mut r = Resolver::new(d, false, &mut w).unwrap();
    let t = r.definitions.style_key("t", "test", "style").unwrap();
    let p = r.definitions.style_key("p", "test", "style").unwrap();
    let c = r.definitions.style_key("c", "test", "style").unwrap();
    let direct = definitions("<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val='40'/><w:w w:val='100'/><w:spacing w:val='0'/><w:kern w:val='42'/></w:rPr></w:rPrDefault></w:docDefaults>").defaults;
    for (table, paragraph, character, delta, expected) in [
        (None, None, None, Delta::default(), (50, 10, false)),
        (Some(t), None, None, Delta::default(), (150, -5, true)),
        (Some(t), Some(p), None, Delta::default(), (120, 9, false)),
        (Some(t), Some(p), Some(c), Delta::default(), (80, -5, true)),
        (Some(t), Some(p), Some(c), direct.clone(), (100, 0, false)),
    ] {
        let base = r.context(table, paragraph, &Delta::default(), "test", &mut w).unwrap();
        let result = r
            .character(
                &base,
                &Delta::default(),
                &RunInput { style: character, delta },
                "test",
                &mut w,
            )
            .unwrap();
        let shape = &r.registry.char_shapes[result.id.get()];
        assert_eq!((shape.ratio, shape.spacing, shape.use_kerning), expected);
    }
    let mut size_only = Delta::default();
    size_only.char.size = Some(2000);
    let base = r.context(Some(t), Some(p), &Delta::default(), "test", &mut w).unwrap();
    let result = r.character(&base, &size_only, &RunInput::default(), "test", &mut w).unwrap();
    let shape = &r.registry.char_shapes[result.id.get()];
    assert_eq!((shape.ratio, shape.spacing, shape.use_kerning), (120, 5, true));
}

// 이것을 실패시키는 것: 자간 절삭/음수 반올림 반전, 문턱의 >=를 >로 변경, kern=0 켬, 폭 최종값을 intern key에서 누락.
#[test]
fn character_width_rounding_thresholds_and_canonical_defaults() {
    let mut r = Resolver::new(Definitions::default(), false, &mut vec![]).unwrap();
    let plain = r
        .character(&Delta::default(), &Delta::default(), &RunInput::default(), "test", &mut vec![])
        .unwrap()
        .id;
    for (size, spacing, kern, ratio, expected) in [
        ("20", "20", "22", "50", (50, 10, false)),
        ("22", "20", "22", "150", (150, 9, true)),
        ("40", "20", "22", "200", (200, 5, true)),
        ("20", "-10", "0", "100", (100, -5, false)),
        ("22", "-10", "24", "100", (100, -5, false)),
        ("40", "-10", "42", "100", (100, -3, false)),
        ("20", "1", "21", "100", (100, 1, false)),
        ("20", "-1", "21", "100", (100, -1, false)),
        ("22", "1", "23", "100", (100, 0, false)),
        ("22", "-1", "23", "100", (100, 0, false)),
        ("20", "100", "21", "100", (100, 50, false)),
        ("20", "-100", "21", "100", (100, -50, false)),
        ("20", "0", "21", "100", (100, 0, false)),
    ] {
        let d = definitions(&format!("<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val='{size}'/><w:w w:val='{ratio}'/><w:spacing w:val='{spacing}'/><w:kern w:val='{kern}'/></w:rPr></w:rPrDefault></w:docDefaults>")).defaults;
        let result =
            r.character(&d, &Delta::default(), &RunInput::default(), "test", &mut vec![]).unwrap();
        let shape = &r.registry.char_shapes[result.id.get()];
        assert_eq!(
            (shape.ratio, shape.spacing, shape.use_kerning),
            expected,
            "{size}/{spacing}/{kern}/{ratio}"
        );
        let wrong = r.chars.values().flatten().find(|(_, id)| *id == plain).copied().unwrap();
        for bucket in r.chars.values_mut() {
            bucket.insert(0, wrong);
        }
        let cached =
            r.character(&d, &Delta::default(), &RunInput::default(), "test", &mut vec![]).unwrap();
        assert_eq!(cached.id, result.id);
    }
    let explicit = definitions("<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val='20'/><w:w w:val='100'/><w:spacing w:val='0'/><w:kern w:val='21'/></w:rPr></w:rPrDefault></w:docDefaults>").defaults;
    let result = r
        .character(&explicit, &Delta::default(), &RunInput::default(), "test", &mut vec![])
        .unwrap();
    assert_eq!(result.id, plain);
}

// 이것을 실패시키는 것: 범위 밖 값 clamp/무경고 수용, 잘못된 숫자 기본값 수용, 잘못된 속성 이름/namespace 수용.
#[test]
fn character_width_invalid_values_keep_loss_warnings() {
    for properties in [
        "<w:w w:val='49'/><w:w w:val='201'/><w:w/><w:w w:val='oops'/>",
        "<w:spacing w:val='101'/><w:kern w:val='-1'/><w:kern w:val='bad'/><w:spacing w:val='2147483648'/>",
        "<w:spacing w:val='-101'/><w:kern/><w:spacing/><w:w w:val='100.5'/>",
        "<w:w w:val='2147483647'/><w:spacing w:val='-2147483648'/><w:kern w:val='2147483648'/><w:w w:val='-2147483648'/>",
    ] {
        let mut d = Definitions::default();
        let mut w = vec![];
        let xml = format!("<w:styles xmlns:w='{}'><w:docDefaults><w:rPrDefault><w:rPr>{properties}</w:rPr></w:rPrDefault></w:docDefaults></w:styles>", W_NS.1);
        d.read(xml.as_bytes(), "styles.xml", "styles", &mut crate::xml::TextBudget::default(), &mut w).unwrap();
        let base = d.defaults.clone();
        let mut r = Resolver::new(d, false, &mut w).unwrap();
        let result = r.character(&base, &Delta::default(), &RunInput::default(), "styles.xml", &mut w).unwrap();
        let shape = &r.registry.char_shapes[result.id.get()];
        assert_eq!((shape.ratio, shape.spacing, shape.use_kerning), (100, 0, false));
        assert_eq!(w.iter().map(|w| (w.code(), w.loss(), w.action(), w.count())).collect::<Vec<_>>(), [("DOCX_UNSUPPORTED_ATTRIBUTE", "character_effect", "ignore", 4)]);
    }
    let d = definitions("<w:docDefaults><w:rPrDefault><w:rPr><w:W w:val='150'/><w:Spacing w:val='20'/><w:Kern w:val='0'/><x:w xmlns:x='urn:other' w:val='150'/></w:rPr></w:rPrDefault></w:docDefaults>");
    let base = d.defaults.clone();
    let mut r = Resolver::new(d, false, &mut vec![]).unwrap();
    let result =
        r.character(&base, &Delta::default(), &RunInput::default(), "test", &mut vec![]).unwrap();
    let shape = &r.registry.char_shapes[result.id.get()];
    assert_eq!((shape.ratio, shape.spacing, shape.use_kerning), (100, 0, false));
}

// 이것을 실패시키는 것: k > 0 가드 제거, run의 0을 지정 안 함으로 취급.
#[test]
fn character_width_zero_kerning_overrides_enabled_defaults() {
    let d = definitions("<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val='20'/><w:kern w:val='2'/></w:rPr></w:rPrDefault></w:docDefaults>");
    let base = d.defaults.clone();
    let mut r = Resolver::new(d, false, &mut vec![]).unwrap();
    let enabled =
        r.character(&base, &Delta::default(), &RunInput::default(), "body", &mut vec![]).unwrap();
    assert!(r.registry.char_shapes[enabled.id.get()].use_kerning);
    let direct = definitions("<w:docDefaults><w:rPrDefault><w:rPr><w:kern w:val='0'/></w:rPr></w:rPrDefault></w:docDefaults>").defaults;
    let disabled = r
        .character(
            &base,
            &Delta::default(),
            &RunInput { delta: direct, style: None },
            "body",
            &mut vec![],
        )
        .unwrap();
    assert!(!r.registry.char_shapes[disabled.id.get()].use_kerning);
}

// 이것을 실패시키는 것: % 접미사 미처리/반복 제거, 소수/공백 정규화, 다른 정수 속성까지 % 허용.
#[test]
fn character_width_percent_suffix_preserves_integer_validation_and_inheritance() {
    for (value, expected, count) in [
        ("90", 90, 0),
        ("90%", 90, 0),
        ("90%%", 150, 1),
        ("90.0%", 150, 1),
        (" 90%", 150, 1),
        ("90 %", 150, 1),
        ("90% ", 150, 1),
        ("90.0", 150, 1),
        ("90%\t", 150, 1),
    ] {
        let mut d = Definitions::default();
        let mut warnings = vec![];
        let xml = format!("<w:styles xmlns:w='{}'><w:docDefaults><w:rPrDefault><w:rPr><w:w w:val='150'/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type='character' w:styleId='width'><w:rPr><w:w w:val='{value}'/></w:rPr></w:style></w:styles>", W_NS.1);
        d.read(
            xml.as_bytes(),
            "styles.xml",
            "styles",
            &mut crate::xml::TextBudget::default(),
            &mut warnings,
        )
        .unwrap();
        assert_eq!(warnings.iter().map(|w| w.count()).sum::<u64>(), count, "{value}");
        let style = d.style_key("width", "test", "style").unwrap();
        let base = d.defaults.clone();
        let mut r = Resolver::new(d, false, &mut warnings).unwrap();
        let result = r
            .character(
                &base,
                &Delta::default(),
                &RunInput { delta: Delta::default(), style: Some(style) },
                "body",
                &mut warnings,
            )
            .unwrap();
        assert_eq!(r.registry.char_shapes[result.id.get()].ratio, expected, "{value}");
    }
    for property in ["spacing", "kern"] {
        let mut d = Definitions::default();
        let mut warnings = vec![];
        let xml = format!("<w:styles xmlns:w='{}'><w:docDefaults><w:rPrDefault><w:rPr><w:{property} w:val='20%'/></w:rPr></w:rPrDefault></w:docDefaults></w:styles>", W_NS.1);
        d.read(
            xml.as_bytes(),
            "styles.xml",
            "styles",
            &mut crate::xml::TextBudget::default(),
            &mut warnings,
        )
        .unwrap();
        assert_eq!(warnings.iter().map(|w| w.count()).sum::<u64>(), 1);
        assert_eq!((d.defaults.char.spacing, d.defaults.char.kern), (None, None));
    }
}

// 이것을 실패시키는 것: intern 적중 전 경고, 범위 밖 자간을 유효한 0과 같은 키로 취급.
#[test]
fn character_width_spacing_loss_is_once_per_interned_shape_with_numbered_runs() {
    let mut d = definitions("<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val='20'/></w:rPr></w:rPrDefault></w:docDefaults>");
    let xml = format!("<w:numbering xmlns:w='{}'><w:abstractNum w:abstractNumId='1'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/><w:suff w:val='space'/></w:lvl></w:abstractNum><w:num w:numId='7'><w:abstractNumId w:val='1'/></w:num></w:numbering>", W_NS.1);
    d.read(
        xml.as_bytes(),
        "numbering.xml",
        "numbering",
        &mut crate::xml::TextBudget::default(),
        &mut vec![],
    )
    .unwrap();
    let mut warnings = vec![];
    let mut r = Resolver::new(d, false, &mut warnings).unwrap();
    // A valid default encountered first must not hide a later spacing loss.
    r.char_shape(&Delta::default(), "body", &mut warnings).unwrap();
    let mut direct = Delta::default();
    direct.char.spacing = Some(101);
    direct.para.num_id = Some(7);
    direct.para.level = Some(0);
    for _ in 0..3 {
        let mut paragraph = Paragraph::new(ParaShapeIndex::new(0));
        for _ in 0..4 {
            let input = r.run_input(direct.clone(), None).unwrap();
            paragraph.add_run(hwpforge_core::Run::text("AV To", input));
        }
        let (resolved, _, number) = r
            .finish(
                (&mut paragraph, &[], None, &[], &[]),
                None,
                &direct,
                Some((&direct, None)),
                "body",
                &mut warnings,
            )
            .unwrap();
        assert!(number.is_some());
        assert!(resolved.para.projected_marker.unwrap().char_shape.is_some());
        assert_eq!(
            warnings
                .iter()
                .filter(|w| w.loss() == "character_effect")
                .map(|w| w.count())
                .sum::<u64>(),
            1
        );
    }
}
