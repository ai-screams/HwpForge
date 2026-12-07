//! Binds effective run declarations and translates them without consulting document text.
use super::{
    font_rules::{Choice, RULES},
    *,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Hint {
    #[default]
    Default,
    EastAsia,
    Cs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ThemeRef {
    family: usize,
    slot: usize,
}
impl ThemeRef {
    pub(super) fn parse(name: &str) -> Option<Self> {
        let (family, slot) = match name {
            "majorAscii" | "majorHAnsi" => (0, 0),
            "majorEastAsia" => (0, 1),
            "majorBidi" => (0, 2),
            "minorAscii" | "minorHAnsi" => (1, 0),
            "minorEastAsia" => (1, 1),
            "minorBidi" => (1, 2),
            _ => return None,
        };
        Some(Self { family, slot })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum FontBinding {
    Direct(FontKey),
    Theme(Option<ThemeRef>),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Unknown {
    Missing,
    Theme,
    Charset,
    Effects,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Family {
    Known(FontKey),
    Unknown(Unknown),
}
impl Default for Family {
    fn default() -> Self {
        Self::Unknown(Unknown::Missing)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct WordFontPattern {
    pub(super) families: [Family; 4],
    pub(super) hint: Hint,
    pub(super) languages: [Option<Rc<str>>; 3],
    pub(super) cs: bool,
    pub(super) rtl: bool,
    // None is unverified. A declaration in fontTable is not installed-font evidence.
    pub(super) chinese_charset: Option<bool>,
    pub(super) override_ascii: bool,
    pub(super) incompatible_effects: bool,
}

pub(super) fn normalize_language(value: &str) -> Rc<str> {
    Rc::from(value.to_ascii_lowercase())
}
fn chinese(language: Option<&str>) -> bool {
    let Some(language) = language else { return false };
    let mut parts = language.split('-');
    parts.next() == Some("zh")
        && parts
            .all(|p| !p.is_empty() && p.len() <= 8 && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}
// DrawingML theme script names follow ISO 15924.
// Tags outside this explicit language map remain unknown.
fn script(language: Option<&str>) -> Option<&'static str> {
    match language? {
        "ko" | "ko-kr" => Some("Hang"),
        "ja" | "ja-jp" => Some("Jpan"),
        "zh" | "zh-cn" | "zh-sg" | "zh-hans" | "zh-hans-cn" => Some("Hans"),
        "zh-tw" | "zh-hk" | "zh-mo" | "zh-hant" | "zh-hant-tw" => Some("Hant"),
        "ar" | "ar-sa" => Some("Arab"),
        "he" | "he-il" => Some("Hebr"),
        _ => None,
    }
}
impl WordFontPattern {
    pub(super) fn bind(c: &CharDelta, theme: &Theme, fonts: &Fonts) -> Self {
        let families = std::array::from_fn(|i| {
            let binding = c.bindings[i].or(c.fonts[i].map(FontBinding::Direct));
            match binding {
                None => Family::Unknown(Unknown::Missing),
                Some(FontBinding::Direct(key)) => Family::Known(key),
                Some(FontBinding::Theme(reference)) => {
                    let font = reference.and_then(|r| {
                        let explicit = theme.fonts[r.family][r.slot];
                        if r.slot == 1 && theme.fallback_east[r.family] {
                            let script = script(c.languages[1].as_deref())?;
                            theme.script_fonts[r.family].get(script).copied()
                        } else {
                            explicit.or_else(|| {
                                if r.slot == 0 {
                                    return None;
                                }
                                theme.script_fonts[r.family]
                                    .get(script(c.languages[r.slot].as_deref())?)
                                    .copied()
                            })
                        }
                    });
                    font.map(Family::Known).unwrap_or(Family::Unknown(Unknown::Theme))
                }
            }
        });
        let override_ascii = match families {
            [Family::Known(a), Family::Known(b), Family::Known(e), _] => {
                a == b && fonts.name(e) == "Times New Roman"
            }
            _ => false,
        };
        Self {
            families,
            override_ascii,
            hint: c.hint.unwrap_or_default(),
            languages: c.languages.clone(),
            cs: c.cs.unwrap_or(false),
            rtl: c.rtl.unwrap_or(false),
            chinese_charset: None,
            incompatible_effects: c.size_cs.unwrap_or(DEFAULT_FONT_SIZE)
                != c.size.unwrap_or(DEFAULT_FONT_SIZE)
                || c.toggles[3].unwrap_or(false) != c.toggles[0].unwrap_or(false)
                || c.toggles[4].unwrap_or(false) != c.toggles[1].unwrap_or(false),
        }
    }
    fn choose(&self, scalar: u32) -> Family {
        if self.cs || self.rtl {
            return if self.incompatible_effects {
                Family::Unknown(Unknown::Effects)
            } else {
                self.families[3]
            };
        }
        if self.override_ascii {
            return self.families[0];
        }
        let choice = RULES
            .iter()
            .find(|r| r.word && r.start <= scalar && scalar <= r.end)
            .map_or(Choice::Ansi, |r| r.choice);
        let east_hint = self.hint == Hint::EastAsia;
        let zh = chinese(self.languages[1].as_deref());
        let slot = match choice {
            Choice::Ascii => 0,
            Choice::East => 2,
            Choice::Hint if east_hint => 2,
            Choice::ChineseHint if east_hint && zh => 2,
            Choice::CharsetHint => {
                if east_hint && (zh || self.chinese_charset == Some(true)) {
                    2
                } else if (east_hint && self.chinese_charset.is_none())
                    || (!east_hint && self.chinese_charset == Some(true))
                {
                    return Family::Unknown(Unknown::Charset);
                } else {
                    1
                }
            }
            Choice::LatinOne
                if east_hint
                    && (LATIN_EXCEPTIONS.iter().any(|&(a, b)| a <= scalar && scalar <= b)
                        || (zh
                            && CHINESE_EXCEPTIONS
                                .iter()
                                .any(|&(a, b)| a <= scalar && scalar <= b))) =>
            {
                2
            }
            Choice::Presentation if scalar >= 0xfb1d => 0,
            Choice::Presentation if east_hint => 2,
            _ => 1,
        };
        self.families[slot]
    }
}

const LATIN_EXCEPTIONS: &[(u32, u32)] = &[
    (0xa1, 0xa1),
    (0xa4, 0xa4),
    (0xa7, 0xa8),
    (0xaa, 0xaa),
    (0xad, 0xad),
    (0xaf, 0xb4),
    (0xb6, 0xba),
    (0xbc, 0xbf),
    (0xd7, 0xd7),
    (0xf7, 0xf7),
];
const CHINESE_EXCEPTIONS: &[(u32, u32)] =
    &[(0xe0, 0xe1), (0xe8, 0xea), (0xec, 0xed), (0xf2, 0xf3), (0xf9, 0xfa), (0xfc, 0xfc)];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct SelectedRange {
    pub(super) start: u32,
    pub(super) end: u32,
    pub(super) family: Family,
}

pub(super) const BOUNDARY_LIMIT: usize =
    5 + RULES.len() * 2 + (LATIN_EXCEPTIONS.len() + CHINESE_EXCEPTIONS.len()) * 2;
fn boundaries() -> Vec<u32> {
    let mut values = vec![0, 0xd800, 0xe000, 0x110000, 0xfb1d];
    for r in RULES {
        values.extend([r.start, r.end + 1]);
    }
    for &(a, b) in LATIN_EXCEPTIONS.iter().chain(CHINESE_EXCEPTIONS) {
        values.extend([a, b + 1]);
    }
    values.sort_unstable();
    values.dedup();
    values
}
pub(super) fn translate(
    pattern: &WordFontPattern,
    mut emit: impl FnMut(SelectedRange) -> Result<()>,
) -> Result<()> {
    let boundaries = boundaries();
    let mut pending: Option<SelectedRange> = None;
    for pair in boundaries.windows(2) {
        let (start, end) = (pair[0], pair[1] - 1);
        if (0xd800..=0xdfff).contains(&start) {
            continue;
        }
        let family = pattern.choose(start);
        if let Some(last) = pending.as_mut() {
            if last.end + 1 == start && last.family == family {
                last.end = end;
                continue;
            }
        }
        if let Some(last) = pending.replace(SelectedRange { start, end, family }) {
            emit(last)?;
        }
    }
    if let Some(last) = pending {
        emit(last)?;
    }
    Ok(())
}

// Read the translated rows; gaps and unresolved declarations retain the prior supplier.
pub(super) fn selected_family(rows: &[SelectedRange], scalar: char) -> Option<FontKey> {
    let scalar = scalar as u32;
    let index = rows.partition_point(|row| row.end < scalar);
    match rows.get(index).filter(|row| row.start <= scalar)?.family {
        Family::Known(key) => Some(key),
        Family::Unknown(_) => None,
    }
}
