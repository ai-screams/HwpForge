use super::{font_selection::*, *};

fn translate(pattern: &WordFontPattern) -> Vec<SelectedRange> {
    let mut rows = Vec::new();
    super::font_selection::translate(pattern, |row| {
        rows.push(row);
        Ok(())
    })
    .unwrap();
    rows
}

fn pattern() -> WordFontPattern {
    WordFontPattern {
        families: [
            Family::Known(FontKey(0)),
            Family::Known(FontKey(1)),
            Family::Known(FontKey(2)),
            Family::Known(FontKey(3)),
        ],
        ..Default::default()
    }
}
fn family(pattern: &WordFontPattern, scalar: u32) -> Family {
    translate(pattern).into_iter().find(|r| r.start <= scalar && scalar <= r.end).unwrap().family
}

// 이것을 실패시키는 것: 규격 경계를 현대 블록 끝으로 확장하거나 표 미기재 글자에 다른 칸 적용.
#[test]
fn normative_boundaries_and_unlisted_scalars_keep_their_choices() {
    let mut p = pattern();
    p.hint = Hint::EastAsia;
    for (scalar, expected) in [
        (0x7f, 0),
        (0x80, 1),
        (0x9f, 1),
        (0xa0, 1),
        (0xa1, 2),
        (0x2af, 1),
        (0x2b0, 2),
        (0x3cf, 2),
        (0x3d0, 1),
        (0x3ff, 1),
        (0x1eff, 1),
        (0x1f00, 1),
        (0x1fff, 1),
        (0x2000, 2),
        (0x2e7f, 1),
        (0x2e80, 2),
        (0x9faf, 2),
        (0x9fb0, 1),
        (0x9fff, 1),
        (0xd7af, 2),
        (0xd7b0, 1),
        (0xe000, 2),
        (0xfb1c, 2),
        (0xfb1d, 0),
        (0xfb4f, 0),
        (0xfb50, 0),
        (0xfefe, 0),
        (0xfeff, 1),
        (0xffef, 2),
        (0xfff0, 1),
        (0x10ffff, 1),
    ] {
        let expected = if scalar == 0x2af {
            Family::Unknown(Unknown::Charset)
        } else {
            Family::Known(FontKey(expected))
        };
        assert_eq!(family(&p, scalar), expected, "{scalar:X}");
    }
    for hint in [Hint::Default, Hint::EastAsia, Hint::Cs] {
        p.hint = hint;
        let rows = translate(&p);
        assert_eq!(rows.first().unwrap().start, 0);
        assert_eq!(rows.last().unwrap().end, 0x10ffff);
        assert_eq!(
            rows.iter().map(|r| u64::from(r.end - r.start + 1)).sum::<u64>(),
            0x110000 - 0x800
        );
        assert!(rows.iter().all(|r| r.end < 0xd800 || r.start > 0xdfff));
        for pair in rows.windows(2) {
            assert!(pair[0].end < pair[1].start);
            assert!(
                pair[0].end + 1 == pair[1].start
                    || (pair[0].end == 0xd7ff && pair[1].start == 0xe000)
            );
            assert!(pair[0].family != pair[1].family || pair[0].end + 1 != pair[1].start);
        }
    }
}

// 이것을 실패시키는 것: hint=cs를 강제로 해석, cs/rtl보다 TNR 예외 우선, 미해석 가족까지 같다고 계산.
#[test]
fn forcing_and_times_new_roman_precede_scalar_rules() {
    for hint in [Hint::Default, Hint::EastAsia, Hint::Cs] {
        for cs in [false, true] {
            for rtl in [false, true] {
                for override_ascii in [false, true] {
                    let p = WordFontPattern { hint, cs, rtl, override_ascii, ..pattern() };
                    for scalar in [0x41, 0x2013, 0x300c, 0x10000] {
                        let expected = if cs || rtl {
                            3
                        } else if override_ascii || scalar == 0x41 {
                            0
                        } else if scalar == 0x300c || (scalar == 0x2013 && hint == Hint::EastAsia) {
                            2
                        } else {
                            1
                        };
                        assert_eq!(family(&p, scalar), Family::Known(FontKey(expected)));
                    }
                }
            }
        }
    }
    let mut fonts = Fonts::default();
    let a = fonts.intern("Ascii", "test", "font").unwrap();
    let tnr = fonts.intern("Times New Roman", "test", "font").unwrap();
    let mut c = CharDelta { fonts: [Some(a), Some(a), Some(tnr), None], ..Default::default() };
    assert!(WordFontPattern::bind(&c, &Theme::default(), &fonts).override_ascii);
    c.fonts[1] = Some(tnr);
    assert!(!WordFontPattern::bind(&c, &Theme::default(), &fonts).override_ascii);
    c.fonts[0] = None;
    c.fonts[1] = None;
    assert!(!WordFontPattern::bind(&c, &Theme::default(), &fonts).override_ascii);
    let lowercase = fonts.intern("times new roman", "test", "font").unwrap();
    c.fonts = [Some(a), Some(a), Some(lowercase), None];
    assert!(!WordFontPattern::bind(&c, &Theme::default(), &fonts).override_ascii);
}

// 이것을 실패시키는 것: zhfoo를 중국어로 인정, 중국어 예외/charset 미확인 제거, 떨어진 범위를 합침.
#[test]
fn chinese_language_and_charset_uncertainty_remain_distinct() {
    for (language, chinese) in [
        ("ko-KR", false),
        ("ja-JP", false),
        ("zh-CN", true),
        ("ZH-tW", true),
        ("zhfoo", false),
        ("zh-!", false),
        ("zh-", false),
        ("zh-123456789", false),
    ] {
        let mut p = pattern();
        p.hint = Hint::EastAsia;
        p.languages[1] = Some(normalize_language(language));
        for charset in [None, Some(false), Some(true)] {
            p.chinese_charset = charset;
            assert_eq!(family(&p, 0xe0), Family::Known(FontKey(if chinese { 2 } else { 1 })));
            assert_eq!(family(&p, 0x1e00), Family::Known(FontKey(if chinese { 2 } else { 1 })));
            let expected = if chinese || charset == Some(true) {
                Family::Known(FontKey(2))
            } else if charset == Some(false) {
                Family::Known(FontKey(1))
            } else {
                Family::Unknown(Unknown::Charset)
            };
            assert_eq!(family(&p, 0x100), expected);
            assert_eq!(family(&p, 0x250), expected);
            for scalar in [
                0xa1, 0xa4, 0xa7, 0xa8, 0xaa, 0xad, 0xaf, 0xb0, 0xb4, 0xb6, 0xba, 0xbc, 0xbf, 0xd7,
                0xf7,
            ] {
                assert_eq!(family(&p, scalar), Family::Known(FontKey(2)));
            }
            for scalar in [
                0xa0, 0xa2, 0xa3, 0xa5, 0xa6, 0xa9, 0xab, 0xae, 0xb5, 0xbb, 0xc0, 0xd6, 0xd8, 0xf6,
                0xf8,
            ] {
                assert_eq!(family(&p, scalar), Family::Known(FontKey(1)));
            }
        }
    }
    let mut p = pattern();
    p.chinese_charset = Some(true);
    assert_eq!(family(&p, 0x100), Family::Unknown(Unknown::Charset));
    p.hint = Hint::Cs;
    assert_eq!(family(&p, 0x100), Family::Unknown(Unknown::Charset));
}

// 이것을 실패시키는 것: ECMA의 Greek Extended를 MS 명시 행으로 포함, 원문 surrogate 행 제거.
#[test]
fn source_rows_keep_the_ecma_and_word_difference() {
    use super::font_rules::{Choice, RULES};
    assert_eq!(RULES.len(), 61);
    assert_eq!(RULES.iter().filter(|r| r.word).count(), 60);
    assert_eq!(
        RULES
            .iter()
            .filter(|r| r.choice == Choice::Surrogate)
            .map(|r| (r.start, r.end))
            .collect::<Vec<_>>(),
        [(0xd800, 0xdb7f), (0xdb80, 0xdbff), (0xdc00, 0xdfff)]
    );
    let omitted = RULES.iter().filter(|r| !r.word).map(|r| (r.start, r.end)).collect::<Vec<_>>();
    assert_eq!(omitted, [(0x1f00, 0x1fff)]);
    for pair in RULES.windows(2) {
        assert!(pair[0].end < pair[1].start);
    }
}

// 이것을 실패시키는 것: 테마보다 직접 글꼴을 우선하거나 빈 동아시아 테마를 무조건 한글 가족으로 확정하기.
#[test]
fn theme_bindings_use_language_scripts_and_preserve_unknowns() {
    let mut fonts = Fonts::default();
    let direct = fonts.intern("Direct", "test", "font").unwrap();
    let latin = fonts.intern("Latin", "test", "font").unwrap();
    let hang = fonts.intern("Hang", "test", "font").unwrap();
    let hans = fonts.intern("Hans", "test", "font").unwrap();
    let mut theme = Theme::default();
    theme.fonts[1] = [Some(latin), Some(hang), None];
    theme.fallback_east[1] = true;
    theme.script_fonts[1].insert("Hang".into(), hang);
    theme.script_fonts[1].insert("Hans".into(), hans);
    let mut c = CharDelta {
        fonts: [Some(direct); 4],
        bindings: [
            Some(FontBinding::Theme(ThemeRef::parse("minorAscii"))),
            None,
            Some(FontBinding::Theme(ThemeRef::parse("minorEastAsia"))),
            Some(FontBinding::Theme(None)),
        ],
        ..Default::default()
    };
    for (lang, expected) in [
        ("ko-kr", Family::Known(hang)),
        ("zh-cn", Family::Known(hans)),
        ("en-us", Family::Unknown(Unknown::Theme)),
    ] {
        c.languages[1] = Some(Rc::from(lang));
        let bound = WordFontPattern::bind(&c, &theme, &fonts);
        assert_eq!(
            bound.families,
            [
                Family::Known(latin),
                Family::Known(direct),
                expected,
                Family::Unknown(Unknown::Theme)
            ]
        );
    }
    theme.fallback_east[1] = false;
    assert_eq!(WordFontPattern::bind(&c, &theme, &fonts).families[2], Family::Known(hang));
    theme.fonts[1][1] = None;
    assert_eq!(
        WordFontPattern::bind(&c, &theme, &fonts).families[2],
        Family::Unknown(Unknown::Theme)
    );
    c.languages[1] = Some(Rc::from("ko-kr"));
    assert_eq!(WordFontPattern::bind(&c, &theme, &fonts).families[2], Family::Known(hang));
    c.bindings = [None; 4];
    assert_eq!(WordFontPattern::bind(&c, &theme, &fonts).families, [Family::Known(direct); 4]);
}

// 이것을 실패시키는 것: 서로 다른 복합 문자 크기·굵기·기울기를 확정 가족으로 방출하기.
#[test]
fn forced_complex_effect_mismatches_remain_unknown() {
    let mut fonts = Fonts::default();
    let face = fonts.intern("Complex", "test", "font").unwrap();
    for mismatch in 0..3 {
        let mut c = CharDelta { fonts: [Some(face); 4], cs: Some(true), ..Default::default() };
        match mismatch {
            0 => c.size_cs = Some(1200),
            1 => c.toggles[3] = Some(true),
            _ => c.toggles[4] = Some(true),
        }
        let p = WordFontPattern::bind(&c, &Theme::default(), &fonts);
        assert_eq!(family(&p, 65), Family::Unknown(Unknown::Effects));
        c.cs = Some(false);
        assert_eq!(
            family(&WordFontPattern::bind(&c, &Theme::default(), &fonts), 65),
            Family::Known(face)
        );
    }
}

// 이것을 실패시키는 것: 언어별 script 연결을 바꾸거나 복합 문자 언어 대신 동아시아 언어를 사용하기.
#[test]
fn theme_script_selection_uses_the_matching_language_axis() {
    let mut fonts = Fonts::default();
    let mut theme = Theme::default();
    for (i, name) in ["Hang", "Jpan", "Hans", "Hant", "Arab", "Hebr"].into_iter().enumerate() {
        let key = fonts.intern(name, "test", "font").unwrap();
        assert_eq!(key, FontKey(i));
        theme.script_fonts[0].insert(name.into(), key);
    }
    for (lang, expected) in
        [("ko-kr", 0), ("ja-jp", 1), ("zh-hans", 2), ("zh-tw", 3), ("ar-sa", 4), ("he-il", 5)]
    {
        let c = CharDelta {
            bindings: [
                Some(FontBinding::Theme(ThemeRef::parse("majorAscii"))),
                None,
                Some(FontBinding::Theme(ThemeRef::parse("majorEastAsia"))),
                Some(FontBinding::Theme(ThemeRef::parse("majorBidi"))),
            ],
            languages: [None, Some(Rc::from(lang)), Some(Rc::from("he-il"))],
            ..Default::default()
        };
        let p = WordFontPattern::bind(&c, &theme, &fonts);
        assert_eq!(
            p.families,
            [
                Family::Unknown(Unknown::Theme),
                Family::Unknown(Unknown::Missing),
                Family::Known(FontKey(expected)),
                Family::Known(FontKey(5))
            ]
        );
    }
}

// 이것을 실패시키는 것: 조각 방출 오류를 무시하여 예산 거부 뒤에도 번역을 계속하기.
#[test]
fn translation_stops_at_the_first_rejected_piece() {
    let p = pattern();
    let count = translate(&p).len();
    for rejected in [1, count] {
        let mut emitted = 0;
        let result = super::font_selection::translate(&p, |_| {
            emitted += 1;
            if emitted == rejected {
                Err(DocxError::invalid("test", "font", "rejected piece"))
            } else {
                Ok(())
            }
        });
        assert!(result.is_err());
        assert_eq!(emitted, rejected);
    }
}

// 이것을 실패시키는 것: 복합 문자 굵기·기울기가 없을 때 일반 문자 쪽 켜짐을 무시하기.
#[test]
fn absent_complex_toggles_compare_as_off() {
    let mut fonts = Fonts::default();
    let face = fonts.intern("Complex", "test", "font").unwrap();
    for rtl in [false, true] {
        for toggle in [0, 1] {
            let mut c = CharDelta {
                fonts: [Some(face); 4],
                cs: Some(!rtl),
                rtl: Some(rtl),
                ..Default::default()
            };
            c.toggles[toggle] = Some(true);
            let bound = WordFontPattern::bind(&c, &Theme::default(), &fonts);
            assert_eq!(family(&bound, 65), Family::Unknown(Unknown::Effects));
        }
    }
}

// 이것을 실패시키는 것: 같은 양쪽 효과 값이나 생략된 기본값을 불일치로 처리하기.
#[test]
fn matching_complex_effects_keep_the_family() {
    let mut fonts = Fonts::default();
    let face = fonts.intern("Complex", "test", "font").unwrap();
    for explicit in [false, true] {
        for rtl in [false, true] {
            let c = CharDelta {
                fonts: [Some(face); 4],
                cs: Some(!rtl),
                rtl: Some(rtl),
                size: explicit.then_some(1200),
                size_cs: explicit.then_some(1200),
                toggles: [Some(explicit); 5],
                ..Default::default()
            };
            let bound = WordFontPattern::bind(&c, &Theme::default(), &fonts);
            assert_eq!(family(&bound, 65), Family::Known(face));
        }
    }
}

// 이것을 실패시키는 것: 빈 Latin 테마를 동아시아 언어의 문자 체계 가족으로 채우기.
#[test]
fn empty_latin_theme_stays_unknown_with_east_asian_language() {
    let mut fonts = Fonts::default();
    let face = fonts.intern("East", "test", "font").unwrap();
    let mut theme = Theme::default();
    for (language, script) in [("ko-kr", "Hang"), ("ja-jp", "Jpan")] {
        theme.script_fonts[0].insert(script.into(), face);
        let c = CharDelta {
            bindings: [
                Some(FontBinding::Theme(ThemeRef::parse("majorAscii"))),
                Some(FontBinding::Theme(ThemeRef::parse("majorHAnsi"))),
                Some(FontBinding::Theme(ThemeRef::parse("majorEastAsia"))),
                None,
            ],
            languages: [None, Some(Rc::from(language)), None],
            ..Default::default()
        };
        let bound = WordFontPattern::bind(&c, &theme, &fonts);
        assert_eq!(bound.families[0..2], [Family::Unknown(Unknown::Theme); 2]);
        assert_eq!(bound.families[2], Family::Known(face));
        assert_eq!(family(&bound, 65), Family::Unknown(Unknown::Theme));
        assert_eq!(family(&bound, 0x300c), Family::Known(face));
    }
}
