//! Run font classification from ECMA-376 Part 1, 17.3.2.26 and MS-OI29500 2.1.88.
// ECMA source SHA-256: 8853aa49293857c04efe9163a0c6682c183114e4eea571c390bd90e8735fc9ce
// MS source SHA-256: 45bd1d6de650e1b1b635e437ddebfbd25ead477c033c29f215718624b25ec7fe
use Choice::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Ascii,
    East,
    Hint,
    ChineseHint,
    CharsetHint,
    LatinOne,
    Presentation,
    Surrogate,
    Ansi,
}
#[derive(Clone, Copy)]
pub(super) struct Rule {
    pub(super) start: u32,
    pub(super) end: u32,
    pub(super) choice: Choice,
    pub(super) word: bool,
}
pub(super) const RULES: &[Rule] = &[
    // Basic Latin; ECMA line 95; MS line 51.
    Rule { start: 0x0000, end: 0x007f, choice: Ascii, word: true },
    // Latin-1 Supplement; ECMA line 107; MS line 57.
    Rule { start: 0x00a0, end: 0x00ff, choice: LatinOne, word: true },
    // Latin Extended-A; ECMA line 120; MS line 71.
    Rule { start: 0x0100, end: 0x017f, choice: CharsetHint, word: true },
    // Latin Extended-B; ECMA line 128; MS line 83.
    Rule { start: 0x0180, end: 0x024f, choice: CharsetHint, word: true },
    // IPA Extensions; ECMA line 136; MS line 95.
    Rule { start: 0x0250, end: 0x02af, choice: CharsetHint, word: true },
    // Spacing Modifier Letters; ECMA line 145; MS line 107.
    Rule { start: 0x02b0, end: 0x02ff, choice: Hint, word: true },
    // Combining Diacritical Marks; ECMA line 150; MS line 114.
    Rule { start: 0x0300, end: 0x036f, choice: Hint, word: true },
    // Greek; ECMA line 154; MS line 121.
    Rule { start: 0x0370, end: 0x03cf, choice: Hint, word: true },
    // Cyrillic; ECMA line 158; MS line 128.
    Rule { start: 0x0400, end: 0x04ff, choice: Hint, word: true },
    // Hebrew; ECMA line 162; MS line 135.
    Rule { start: 0x0590, end: 0x05ff, choice: Ascii, word: true },
    // Arabic; ECMA line 165; MS line 141.
    Rule { start: 0x0600, end: 0x06ff, choice: Ascii, word: true },
    // Syriac; ECMA line 168; MS line 147.
    Rule { start: 0x0700, end: 0x074f, choice: Ascii, word: true },
    // Arabic Supplement; ECMA line 171; MS line 153.
    Rule { start: 0x0750, end: 0x077f, choice: Ascii, word: true },
    // Thaana; ECMA line 174; MS line 159.
    Rule { start: 0x0780, end: 0x07bf, choice: Ascii, word: true },
    // Hangul Jamo; ECMA line 186; MS line 165.
    Rule { start: 0x1100, end: 0x11ff, choice: East, word: true },
    // Latin Extended Additional; ECMA line 190; MS line 171.
    Rule { start: 0x1e00, end: 0x1eff, choice: ChineseHint, word: true },
    // Greek Extended; ECMA line 196; MS unlisted.
    Rule { start: 0x1f00, end: 0x1fff, choice: Ansi, word: false },
    // General Punctuation; ECMA line 199; MS line 181.
    Rule { start: 0x2000, end: 0x206f, choice: Hint, word: true },
    // Superscripts and Subscripts; ECMA line 204; MS line 188.
    Rule { start: 0x2070, end: 0x209f, choice: Hint, word: true },
    // Currency Symbols; ECMA line 208; MS line 195.
    Rule { start: 0x20a0, end: 0x20cf, choice: Hint, word: true },
    // Combining Diacritical Marks for Symbols; ECMA line 213; MS line 202.
    Rule { start: 0x20d0, end: 0x20ff, choice: Hint, word: true },
    // Letter-like Symbols; ECMA line 217; MS line 209.
    Rule { start: 0x2100, end: 0x214f, choice: Hint, word: true },
    // Number Forms; ECMA line 221; MS line 216.
    Rule { start: 0x2150, end: 0x218f, choice: Hint, word: true },
    // Arrows; ECMA line 225; MS line 223.
    Rule { start: 0x2190, end: 0x21ff, choice: Hint, word: true },
    // Mathematical Operators; ECMA line 230; MS line 230.
    Rule { start: 0x2200, end: 0x22ff, choice: Hint, word: true },
    // Miscellaneous Technical; ECMA line 235; MS line 237.
    Rule { start: 0x2300, end: 0x23ff, choice: Hint, word: true },
    // Control Pictures; ECMA line 239; MS line 244.
    Rule { start: 0x2400, end: 0x243f, choice: Hint, word: true },
    // Optical Character Recognition; ECMA line 244; MS line 251.
    Rule { start: 0x2440, end: 0x245f, choice: Hint, word: true },
    // Enclosed Alphanumerics; ECMA line 249; MS line 258.
    Rule { start: 0x2460, end: 0x24ff, choice: Hint, word: true },
    // Box Drawing; ECMA line 253; MS line 265.
    Rule { start: 0x2500, end: 0x257f, choice: Hint, word: true },
    // Block Elements; ECMA line 257; MS line 272.
    Rule { start: 0x2580, end: 0x259f, choice: Hint, word: true },
    // Geometric Shapes; ECMA line 261; MS line 279.
    Rule { start: 0x25a0, end: 0x25ff, choice: Hint, word: true },
    // Miscellaneous Symbols; ECMA line 265; MS line 286.
    Rule { start: 0x2600, end: 0x26ff, choice: Hint, word: true },
    // Dingbats; ECMA line 278; MS line 293.
    Rule { start: 0x2700, end: 0x27bf, choice: Hint, word: true },
    // CJK Radicals Supplement; ECMA line 283; MS line 300.
    Rule { start: 0x2e80, end: 0x2eff, choice: Hint, word: true },
    // Kangxi Radicals; ECMA line 286; MS line 307.
    Rule { start: 0x2f00, end: 0x2fdf, choice: East, word: true },
    // Ideographic Description Characters; ECMA line 290; MS line 313.
    Rule { start: 0x2ff0, end: 0x2fff, choice: East, word: true },
    // CJK Symbols and Punctuation; ECMA line 294; MS line 319.
    Rule { start: 0x3000, end: 0x303f, choice: East, word: true },
    // Hiragana; ECMA line 297; MS line 325.
    Rule { start: 0x3040, end: 0x309f, choice: East, word: true },
    // Katakana; ECMA line 300; MS line 331.
    Rule { start: 0x30a0, end: 0x30ff, choice: East, word: true },
    // Bopomofo; ECMA line 303; MS line 337.
    Rule { start: 0x3100, end: 0x312f, choice: East, word: true },
    // Hangul Compatibility Jamo; ECMA line 307; MS line 343.
    Rule { start: 0x3130, end: 0x318f, choice: East, word: true },
    // Kanbun; ECMA line 310; MS line 349.
    Rule { start: 0x3190, end: 0x319f, choice: East, word: true },
    // Enclosed CJK Letters and Months; ECMA line 314; MS line 355.
    Rule { start: 0x3200, end: 0x32ff, choice: East, word: true },
    // CJK Compatibility; ECMA line 317; MS line 361.
    Rule { start: 0x3300, end: 0x33ff, choice: East, word: true },
    // CJK Unified Ideographs Extension A; ECMA line 321; MS line 367.
    Rule { start: 0x3400, end: 0x4dbf, choice: East, word: true },
    // CJK Unified Ideographs; ECMA line 324; MS line 373.
    Rule { start: 0x4e00, end: 0x9faf, choice: East, word: true },
    // Yi Syllables; ECMA line 327; MS line 379.
    Rule { start: 0xa000, end: 0xa48f, choice: East, word: true },
    // Yi Radicals; ECMA line 330; MS line 385.
    Rule { start: 0xa490, end: 0xa4cf, choice: East, word: true },
    // Hangul Syllables; ECMA line 333; MS line 391.
    Rule { start: 0xac00, end: 0xd7af, choice: East, word: true },
    // High Surrogates; ECMA line 336; MS line 397.
    Rule { start: 0xd800, end: 0xdb7f, choice: Surrogate, word: true },
    // High Private Use Surrogates; ECMA line 340; MS line 403.
    Rule { start: 0xdb80, end: 0xdbff, choice: Surrogate, word: true },
    // Low Surrogates; ECMA line 343; MS line 409.
    Rule { start: 0xdc00, end: 0xdfff, choice: Surrogate, word: true },
    // Private Use Area; ECMA line 346; MS line 415.
    Rule { start: 0xe000, end: 0xf8ff, choice: Hint, word: true },
    // CJK Compatibility Ideographs; ECMA line 351; MS line 422.
    Rule { start: 0xf900, end: 0xfaff, choice: East, word: true },
    // Alphabetic Presentation Forms; ECMA line 355; MS line 428.
    Rule { start: 0xfb00, end: 0xfb4f, choice: Presentation, word: true },
    // Arabic Presentation Forms-A; ECMA line 361; MS line 440.
    Rule { start: 0xfb50, end: 0xfdff, choice: Ascii, word: true },
    // CJK Compatibility Forms; ECMA line 374; MS line 446.
    Rule { start: 0xfe30, end: 0xfe4f, choice: East, word: true },
    // Small Form Variants; ECMA line 377; MS line 452.
    Rule { start: 0xfe50, end: 0xfe6f, choice: East, word: true },
    // Arabic Presentation Forms-B; ECMA line 381; MS line 458.
    Rule { start: 0xfe70, end: 0xfefe, choice: Ascii, word: true },
    // Halfwidth and Fullwidth Forms; ECMA line 385; MS line 464.
    Rule { start: 0xff00, end: 0xffef, choice: East, word: true },
];
