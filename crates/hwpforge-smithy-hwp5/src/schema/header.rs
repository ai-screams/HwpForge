//! HWP5 `FileHeader` and `DocInfo` schema types.
//!
//! Defines typed Rust structs for the fixed-layout `FileHeader` binary
//! block (signature, version, flags) and the variable-length `DocInfo`
//! records (font list, char properties, para properties, named styles).
//!
//! Currently a stub; full implementation is in Tasks 4 and 6.

use byteorder::{ByteOrder, LittleEndian, ReadBytesExt};
use std::fmt;
use std::io::{Cursor, Read};
use std::str::FromStr;

use hwpforge_foundation::{
    Alignment, BreakType, EmphasisType, HeadingType, LineSpacingType, NumberFormatType,
    OutlineType, ShadowType, StrikeoutShape, UnderlineType, WordBreakType,
};

use crate::error::{Hwp5Error, Hwp5Result};

/// Expected HWP5 file signature (first 17 bytes of the 32-byte signature field).
const HWP5_SIGNATURE: &[u8] = b"HWP Document File";

/// Minimum required size of the `FileHeader` stream.
const FILE_HEADER_SIZE: usize = 256;

/// Version of the HWP5 file format.
///
/// Packed in the file as a single `u32` little-endian:
/// `(major << 24) | (minor << 16) | (build << 8) | revision`
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HwpVersion {
    /// Major version (e.g. 5).
    pub major: u8,
    /// Minor version (e.g. 0).
    pub minor: u8,
    /// Build version (e.g. 2).
    pub build: u8,
    /// Revision version (e.g. 5).
    pub revision: u8,
}

impl HwpVersion {
    /// Minimum supported version — anything older is rejected.
    pub const MIN_SUPPORTED: Self = Self::new(5, 0, 0, 0);

    /// Create a new [`HwpVersion`].
    pub const fn new(major: u8, minor: u8, build: u8, revision: u8) -> Self {
        Self { major, minor, build, revision }
    }

    /// Parse from the packed `u32` representation stored in the file.
    fn from_u32(v: u32) -> Self {
        Self {
            major: ((v >> 24) & 0xFF) as u8,
            minor: ((v >> 16) & 0xFF) as u8,
            build: ((v >> 8) & 0xFF) as u8,
            revision: (v & 0xFF) as u8,
        }
    }
}

impl fmt::Display for HwpVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}.{}", self.major, self.minor, self.build, self.revision)
    }
}

/// Bitfield flags from bytes 36–39 of the `FileHeader` stream.
#[derive(Debug, Clone, Copy, Default)]
pub struct FileFlags {
    /// Bit 0: body text is zlib-compressed.
    pub compressed: bool,
    /// Bit 1: document is password-protected.
    pub encrypted: bool,
    /// Bit 2: distribution document.
    pub distributed: bool,
    /// Bit 3: document contains a script.
    pub script: bool,
    /// Bit 4: DRM-protected document.
    pub drm: bool,
    /// Bit 5: XML template document.
    pub xml_template: bool,
    /// Bit 6: document has a history stream.
    pub history: bool,
    /// Bit 7: document carries a digital signature.
    pub signed: bool,
    /// Bit 8: certificate-based encryption.
    pub certificate_encrypt: bool,
    /// Bit 9: signature spare field.
    pub signature_spare: bool,
    /// Bit 10: certificate-based DRM.
    pub certificate_drm: bool,
    /// Bit 11: CCL document.
    pub ccl: bool,
}

impl FileFlags {
    /// Parse from the packed `u32` representation stored in the file.
    fn from_u32(v: u32) -> Self {
        Self {
            compressed: v & 1 == 1,
            encrypted: (v >> 1) & 1 == 1,
            distributed: (v >> 2) & 1 == 1,
            script: (v >> 3) & 1 == 1,
            drm: (v >> 4) & 1 == 1,
            xml_template: (v >> 5) & 1 == 1,
            history: (v >> 6) & 1 == 1,
            signed: (v >> 7) & 1 == 1,
            certificate_encrypt: (v >> 8) & 1 == 1,
            signature_spare: (v >> 9) & 1 == 1,
            certificate_drm: (v >> 10) & 1 == 1,
            ccl: (v >> 11) & 1 == 1,
        }
    }
}

/// Parsed representation of the 256-byte `/FileHeader` stream.
///
/// The stream layout is:
/// - Bytes 0–31: Signature (NUL-padded UTF-8, must start with `"HWP Document File"`)
/// - Bytes 32–35: Version (u32 LE)
/// - Bytes 36–39: Flags (u32 LE)
/// - Bytes 40–255: Reserved (ignored)
#[derive(Debug, Clone, Copy)]
pub struct FileHeader {
    /// Format version extracted from the header.
    pub version: HwpVersion,
    /// Feature flags extracted from the header.
    pub flags: FileFlags,
}

impl FileHeader {
    /// Parse a [`FileHeader`] from raw bytes.
    ///
    /// # Errors
    ///
    /// Returns [`Hwp5Error::NotHwp5`] if the data is too short or the
    /// signature does not match. Returns [`Hwp5Error::UnsupportedVersion`]
    /// if the version predates [`HwpVersion::MIN_SUPPORTED`].
    /// Returns [`Hwp5Error::PasswordProtected`] if the encrypted flag is set.
    pub fn parse(data: &[u8]) -> Hwp5Result<Self> {
        // 1. Length check
        if data.len() < FILE_HEADER_SIZE {
            return Err(Hwp5Error::NotHwp5 {
                detail: format!(
                    "FileHeader stream too short: {} bytes (expected {})",
                    data.len(),
                    FILE_HEADER_SIZE
                ),
            });
        }

        // 2. Signature check
        if &data[..HWP5_SIGNATURE.len()] != HWP5_SIGNATURE {
            return Err(Hwp5Error::NotHwp5 { detail: "missing or invalid HWP5 signature".into() });
        }

        // 3. Version
        let version_raw = LittleEndian::read_u32(&data[32..36]);
        let version = HwpVersion::from_u32(version_raw);

        // 4. Version gate
        if version < HwpVersion::MIN_SUPPORTED {
            return Err(Hwp5Error::UnsupportedVersion {
                major: version.major,
                minor: version.minor,
                micro: version.build,
                build: version.revision,
            });
        }

        // 5. Flags
        let flags_raw = LittleEndian::read_u32(&data[36..40]);
        let flags = FileFlags::from_u32(flags_raw);

        // 6. Encrypted gate
        if flags.encrypted {
            return Err(Hwp5Error::PasswordProtected);
        }

        Ok(Self { version, flags })
    }
}

// ---------------------------------------------------------------------------
// DocInfo stream record types
// ---------------------------------------------------------------------------

/// Parsed from the `IdMappings` record (TagId 0x11).
///
/// Tells the decoder how many of each style type to expect in the DocInfo stream.
#[derive(Debug, Clone)]
pub struct Hwp5RawIdMappings {
    /// Number of binary data entries.
    pub bin_data_count: i32,
    /// Number of Hangul font faces.
    pub hangul_font_count: i32,
    /// Number of English font faces.
    pub english_font_count: i32,
    /// Number of Hanja font faces.
    pub hanja_font_count: i32,
    /// Number of Japanese font faces.
    pub japanese_font_count: i32,
    /// Number of other-language font faces.
    pub other_font_count: i32,
    /// Number of symbol font faces.
    pub symbol_font_count: i32,
    /// Number of user-defined font faces.
    pub user_font_count: i32,
    /// Number of border/fill definitions.
    pub border_fill_count: i32,
    /// Number of character shape definitions.
    pub char_shape_count: i32,
    /// Number of tab-stop definitions.
    pub tab_def_count: i32,
    /// Number of numbering definitions.
    pub numbering_def_count: i32,
    /// Number of bullet definitions.
    pub bullet_def_count: i32,
    /// Number of paragraph shape definitions.
    pub para_shape_count: i32,
    /// Number of named styles.
    pub style_count: i32,
    /// Memo shape count — present only in v5.0.2.1+.
    pub memo_shape_count: Option<i32>,
    /// Track-change content count — present only in v5.0.3.2+.
    pub change_tracking_count: Option<i32>,
    /// Track-change author count — present only in v5.0.3.2+.
    pub change_tracking_author_count: Option<i32>,
}

impl Hwp5RawIdMappings {
    /// Parse an `IdMappings` record from its raw payload bytes.
    ///
    /// # Errors
    ///
    /// Returns [`Hwp5Error::RecordParse`] if the data is shorter than the
    /// minimum required 60 bytes.
    pub fn parse(data: &[u8]) -> Hwp5Result<Self> {
        const MIN_SIZE: usize = 60; // 15 × i32
        if data.len() < MIN_SIZE || (data.len() < 72 && !data.len().is_multiple_of(4)) {
            return Err(Hwp5Error::RecordParse {
                offset: 0,
                detail: format!(
                    "IdMappings invalid length: {} bytes (expected >= {}, complete count words)",
                    data.len(),
                    MIN_SIZE
                ),
            });
        }
        let mut cur = Cursor::new(data);
        Ok(Self {
            bin_data_count: cur.read_i32::<LittleEndian>()?,
            hangul_font_count: cur.read_i32::<LittleEndian>()?,
            english_font_count: cur.read_i32::<LittleEndian>()?,
            hanja_font_count: cur.read_i32::<LittleEndian>()?,
            japanese_font_count: cur.read_i32::<LittleEndian>()?,
            other_font_count: cur.read_i32::<LittleEndian>()?,
            symbol_font_count: cur.read_i32::<LittleEndian>()?,
            user_font_count: cur.read_i32::<LittleEndian>()?,
            border_fill_count: cur.read_i32::<LittleEndian>()?,
            char_shape_count: cur.read_i32::<LittleEndian>()?,
            tab_def_count: cur.read_i32::<LittleEndian>()?,
            numbering_def_count: cur.read_i32::<LittleEndian>()?,
            bullet_def_count: cur.read_i32::<LittleEndian>()?,
            para_shape_count: cur.read_i32::<LittleEndian>()?,
            style_count: cur.read_i32::<LittleEndian>()?,
            memo_shape_count: if data.len() >= 64 {
                Some(cur.read_i32::<LittleEndian>()?)
            } else {
                None
            },
            change_tracking_count: if data.len() >= 68 {
                Some(cur.read_i32::<LittleEndian>()?)
            } else {
                None
            },
            change_tracking_author_count: if data.len() >= 72 {
                Some(cur.read_i32::<LittleEndian>()?)
            } else {
                None
            },
        })
    }
}

// ---------------------------------------------------------------------------

/// Parsed from a `NumberingDef` record (TagId 0x17).
///
/// HWP5 stores the semantic list identity here: a shared numbering ID with up
/// to 10 paragraph heads. Only the fields needed to preserve ordered-list
/// semantics and paragraph-head layout are retained for the destination style store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hwp5RawNumberingParaHead {
    /// Paragraph-head attribute word (alignment, instance width, indent and offset unit).
    pub attributes: u32,
    /// Signed number/bullet width adjustment in HWPUNIT.
    pub width_adjust: i16,
    /// Signed distance from the number/bullet to its text, in the attribute-selected unit.
    pub text_offset: i16,

    /// Original character definition ID; u32::MAX means inherit.
    pub char_shape_id: u32,
    /// Start number for this level.
    pub start_number: u32,
    /// Zero-based list level within the numbering definition.
    pub level: u8,
    /// Number format string normalized to HWPX-style terms.
    pub num_format: String,
    /// Display template text as stored in the HWP5 numbering definition.
    pub text: String,
    /// Checkable flag.
    pub checkable: bool,
}

/// Parsed numbering definition from DocInfo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hwp5RawNumberingDef {
    /// Numbering start offset.
    pub start: u16,
    /// Paragraph-head definitions in record order.
    pub paragraph_heads: Vec<Hwp5RawNumberingParaHead>,
}

impl Hwp5RawNumberingDef {
    /// Parse a `NumberingDef` record from its raw payload bytes.
    ///
    /// # Errors
    ///
    /// Returns [`Hwp5Error::RecordParse`] when the record is truncated or has
    /// unsupported version-dependent layout.
    pub fn parse(data: &[u8], version: &HwpVersion) -> Hwp5Result<Self> {
        let mut cur = Cursor::new(data);
        let mut paragraph_heads = Vec::with_capacity(10);

        for level in 0..7u8 {
            paragraph_heads.push(parse_numbering_para_head(&mut cur, level, true)?);
        }

        let start = cur.read_u16::<LittleEndian>()?;

        if *version >= HwpVersion::new(5, 0, 2, 5) {
            for head in paragraph_heads.iter_mut().take(7) {
                head.start_number = cur.read_u32::<LittleEndian>()?;
            }
        }

        if *version >= HwpVersion::new(5, 1, 0, 0) && cur.position() < data.len() as u64 {
            for level in 7..10u8 {
                paragraph_heads.push(parse_numbering_para_head(&mut cur, level, true)?);
            }

            for head in paragraph_heads.iter_mut().skip(7).take(3) {
                head.start_number = cur.read_u32::<LittleEndian>()?;
            }
        }

        // Trailing bytes are tolerated (not a hard error). Future HWP 5.x
        // sub-versions may append version-gated fields after the layout we
        // decode; rejecting the whole record on any leftover bytes would fail
        // otherwise-valid government corpus files. Sibling parsers
        // (`Hwp5RawCharShape::parse` / `Hwp5RawParaShape::parse`) already only
        // require a minimum size and silently ignore trailing bytes — match
        // that contract here. (This `parse` signature has no warning sink, so
        // surfacing a warning is deferred to a follow-up; for now we ignore.)

        Ok(Self { start, paragraph_heads })
    }

    /// Convert to the shared Core numbering definition.
    pub fn to_core_numbering_def(&self, id: u32) -> hwpforge_core::NumberingDef {
        let levels = self
            .paragraph_heads
            .iter()
            .map(|head| hwpforge_core::ParaHead {
                start: head.start_number,
                level: u32::from(head.level) + 1,
                num_format: NumberFormatType::from_str(&head.num_format).unwrap_or_default(),
                text: head.text.clone(),
                checkable: head.checkable,
            })
            .collect();
        hwpforge_core::NumberingDef { id, start: u32::from(self.start), levels }
    }
}

/// Parsed bullet definition from DocInfo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hwp5RawBulletDef {
    /// Bullet paragraph-head metadata.
    pub paragraph_head: Hwp5RawNumberingParaHead,
    /// Bullet glyph string.
    pub bullet_char: String,
    /// Whether this bullet uses an image marker.
    pub use_image: bool,
    /// Image bullet id when `use_image` is set.
    pub image_id: Option<u32>,
    /// Check-mark glyph, when present.
    pub check_bullet_char: Option<String>,
}

impl Hwp5RawBulletDef {
    /// Parse a bullet record from its raw payload bytes.
    ///
    /// # Record layout (verified against real Hancom `HWPTAG_BULLET` records)
    ///
    /// The published KS X 6101 / HWP5 spec (table 42) is incomplete here. Real
    /// HWP 5.0.1.7 records have a 14-byte glyph base. Extended records have
    /// a 9-byte image extension and an optional 2-byte check glyph:
    ///
    /// | offset | bytes | field                                            |
    /// |--------|-------|--------------------------------------------------|
    /// | 0..12  | 12    | paragraph-head info (attribute u32 + i16 + i16 + char-shape u32) |
    /// | 12..14 | 2     | bullet glyph (WCHAR)                              |
    /// | 14..18 | 4     | image-bullet flag (INT32; 0 = glyph bullet)       |
    /// | 18..23 | 5     | image-bullet block (bright/contrast/effect u8 + bin-item u16) — present with extension |
    /// | 23..25 | 2     | optional check-bullet glyph (WCHAR)               |
    ///
    /// In extended records the image block is 5 bytes regardless of the flag,
    /// so `check_bullet_char` always sits at offset 23, not at a flag-dependent
    /// offset. The previous code read the block as 4 bytes and only when the
    /// flag was set, which silently dropped `checkedChar` for glyph bullets.
    pub fn parse(data: &[u8]) -> Hwp5Result<Self> {
        const IMAGE_BLOCK_LEN: usize = 5;
        // 12 (para head) + 2 (bullet char) + 4 (image flag) + 5 (image block)
        // Optional check glyph starts at offset 23; a partial WCHAR is invalid.
        // 이것을 실패시키는 것: 구형 14바이트 거부 또는 잘린 확장 허용.
        if !matches!(data.len(), 14 | 23 | 25..) {
            return Err(Hwp5Error::RecordParse {
                offset: 0,
                detail: format!(
                    "Bullet incomplete: {} bytes (expected 14, 23 or >= 25)",
                    data.len()
                ),
            });
        }

        let mut cur = Cursor::new(data);
        let paragraph_head = parse_numbering_para_head(&mut cur, 0, false)?;
        let bullet_char = decode_utf16_code_unit(cur.read_u16::<LittleEndian>()?);
        if data.len() == 14 {
            return Ok(Self {
                paragraph_head,
                bullet_char,
                use_image: false,
                image_id: None,
                check_bullet_char: None,
            });
        }
        let image_bullet_flag = cur.read_i32::<LittleEndian>()?;
        let use_image = image_bullet_flag != 0;
        let image_id = use_image.then_some(image_bullet_flag as u32);

        // The 5-byte image-bullet block is always present; skip it regardless
        // of `use_image` so the check glyph offset stays correct.
        let mut _image_block = [0u8; IMAGE_BLOCK_LEN];
        cur.read_exact(&mut _image_block)?;

        let check_bullet_char = if data.len() >= 25 {
            let code_unit = cur.read_u16::<LittleEndian>()?;
            (code_unit != 0).then(|| decode_utf16_code_unit(code_unit))
        } else {
            None
        };

        Ok(Self { paragraph_head, bullet_char, use_image, image_id, check_bullet_char })
    }

    /// Convert to the shared Core bullet definition.
    pub fn to_core_bullet_def(&self, id: u32) -> hwpforge_core::BulletDef {
        hwpforge_core::BulletDef {
            id,
            bullet_char: self.bullet_char.clone(),
            checked_char: self.check_bullet_char.clone(),
            use_image: self.use_image,
            para_head: hwpforge_core::ParaHead {
                start: 0,
                level: u32::from(self.paragraph_head.level) + 1,
                num_format: if self.paragraph_head.num_format.is_empty() {
                    NumberFormatType::Digit
                } else {
                    NumberFormatType::from_str(&self.paragraph_head.num_format)
                        .unwrap_or(NumberFormatType::Digit)
                },
                text: self.paragraph_head.text.clone(),
                checkable: self.paragraph_head.checkable,
            },
        }
    }
}

// ---------------------------------------------------------------------------

/// Binary data storage type from a `BinData` record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hwp5BinDataType {
    /// External linked resource.
    Link,
    /// Embedded binary blob stored under `/BinData/*`.
    Embedding,
    /// Storage-backed binary payload.
    Storage,
    /// Unrecognized type value.
    Unknown(u8),
}

impl Hwp5BinDataType {
    fn from_bits(bits: u8) -> Self {
        match bits {
            0 => Self::Link,
            1 => Self::Embedding,
            2 => Self::Storage,
            other => Self::Unknown(other),
        }
    }

    /// Returns `true` when this type is expected to resolve to a `/BinData/*` stream.
    pub fn has_embedded_stream(self) -> bool {
        matches!(self, Self::Embedding | Self::Storage)
    }
}

/// Per-entry compression mode from a `BinData` record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hwp5BinDataCompression {
    /// Follow the document-wide `FileHeader.flags.compressed` setting.
    Default,
    /// Always raw-DEFLATE compressed.
    Compress,
    /// Never compressed.
    NotCompress,
    /// Unrecognized compression value.
    Unknown(u8),
}

impl Hwp5BinDataCompression {
    fn from_bits(bits: u8) -> Self {
        match bits {
            0 => Self::Default,
            1 => Self::Compress,
            2 => Self::NotCompress,
            other => Self::Unknown(other),
        }
    }

    /// Returns `true` when the payload bytes must be DEFLATE-decoded.
    pub fn should_decompress(self, file_is_compressed: bool) -> bool {
        match self {
            Self::Default => file_is_compressed,
            Self::Compress => true,
            Self::NotCompress | Self::Unknown(_) => false,
        }
    }
}

/// Parsed from a `BinData` record (TagId 0x12).
#[derive(Debug, Clone)]
pub struct Hwp5RawBinData {
    /// Raw property bitfield.
    pub property: u16,
    /// Storage kind.
    pub data_type: Hwp5BinDataType,
    /// Per-entry compression mode.
    pub compression: Hwp5BinDataCompression,
    /// Status bits from the property field.
    pub status: u8,
    /// The id stored in the record, naming its `/BinData/BIN{id:04X}` stream
    /// (`0` for an external link). Picture, border-fill and OLE references
    /// do not use it: they count `BIN_DATA` records in `DocInfo` order.
    pub binary_data_id: u16,
    /// File extension used in `/BinData/BINXXXX.ext`.
    pub extension: String,
}

impl Hwp5RawBinData {
    /// Parse a `BinData` record from its raw payload bytes.
    pub fn parse(data: &[u8]) -> Hwp5Result<Self> {
        if data.len() < 4 {
            return Err(Hwp5Error::RecordParse {
                offset: 0,
                detail: format!("BinData too short: {} bytes (expected >= 4)", data.len()),
            });
        }

        let mut cur = Cursor::new(data);
        let property = cur.read_u16::<LittleEndian>()?;
        let data_type = Hwp5BinDataType::from_bits((property & 0x000F) as u8);
        let compression = Hwp5BinDataCompression::from_bits(((property >> 4) & 0x0003) as u8);
        let status = ((property >> 8) & 0x0003) as u8;
        // An external link stores two paths instead of an id and an
        // extension (HWP 5.0 표 17); it has no `/BinData` stream.
        if data_type == Hwp5BinDataType::Link {
            return Ok(Self {
                property,
                data_type,
                compression,
                status,
                binary_data_id: 0,
                extension: String::new(),
            });
        }
        let binary_data_id = cur.read_u16::<LittleEndian>()?;
        let extension = read_utf16le_string(&mut cur)?;

        Ok(Self { property, data_type, compression, status, binary_data_id, extension })
    }

    /// Returns the expected `/BinData/*` filename for this entry, or an empty
    /// string for an external link (which has no stream).
    pub fn storage_name(&self) -> String {
        if self.data_type == Hwp5BinDataType::Link {
            String::new()
        } else if self.extension.is_empty() {
            format!("BIN{:04X}", self.binary_data_id)
        } else {
            format!("BIN{:04X}.{}", self.binary_data_id, self.extension)
        }
    }
}

// ---------------------------------------------------------------------------

/// Parsed from a `FaceName` record (TagId 0x13).
///
/// Contains the font property flags and the decoded UTF-16LE face name.
#[derive(Debug, Clone, Default)]
pub struct Hwp5RawFaceName {
    /// Font property flags byte.
    pub property: u8,
    /// Font face name decoded from UTF-16LE.
    pub face_name: String,
    /// Alternate font type — present when `property & 0x80 != 0`.
    pub alternate_font_type: Option<u8>,
    /// Alternate font name — present when `property & 0x80 != 0`.
    pub alternate_font_name: Option<String>,
    /// PANOSE classification — present when `property & 0x40 != 0`.
    pub panose1: Option<[u8; 10]>,
    /// Default font name — present when `property & 0x20 != 0`.
    pub default_font_name: Option<String>,
}

impl Hwp5RawFaceName {
    /// Parse a `FaceName` record from its raw payload bytes.
    ///
    /// # Errors
    ///
    /// Returns [`Hwp5Error::RecordParse`] if the data is empty or the name
    /// cannot be decoded as UTF-16LE.
    pub fn parse(data: &[u8]) -> Hwp5Result<Self> {
        if data.is_empty() {
            return Err(Hwp5Error::RecordParse {
                offset: 0,
                detail: "FaceName record is empty".into(),
            });
        }
        let mut cur = Cursor::new(data);
        let property = cur.read_u8().map_err(|e| Hwp5Error::RecordParse {
            offset: 0,
            detail: format!("failed to read FaceName property byte: {e}"),
        })?;
        let face_name = read_utf16le_string(&mut cur)?;

        let (alternate_font_type, alternate_font_name) = if property & 0x80 != 0 {
            let start = cur.position() as usize;
            let font_type = cur.read_u8().map_err(|e| Hwp5Error::RecordParse {
                offset: start,
                detail: format!("failed to read alternate font type: {e}"),
            })?;
            let font_name = read_utf16le_string(&mut cur)?;
            (Some(font_type), Some(font_name))
        } else {
            (None, None)
        };

        let panose1 = if property & 0x40 != 0 {
            let start = cur.position() as usize;
            let end = start + 10;
            if data.len() < end {
                return Err(Hwp5Error::RecordParse {
                    offset: start,
                    detail: "FaceName PANOSE block is truncated".into(),
                });
            }
            let mut bytes = [0u8; 10];
            bytes.copy_from_slice(&data[start..end]);
            cur.set_position(end as u64);
            Some(bytes)
        } else {
            None
        };

        let default_font_name =
            if property & 0x20 != 0 { Some(read_utf16le_string(&mut cur)?) } else { None };

        Ok(Self {
            property,
            face_name,
            alternate_font_type,
            alternate_font_name,
            panose1,
            default_font_name,
        })
    }
}

// ---------------------------------------------------------------------------

/// Parsed from a `CharShape` record (TagId 0x15).
///
/// Minimum size is 68 bytes; optional fields appear in later format versions.
#[derive(Debug, Clone, Default)]
pub struct Hwp5RawCharShape {
    /// Font IDs for 7 language groups (hangul, english, hanja, japanese,
    /// other, symbol, user).
    pub font_ids: [u16; 7],
    /// Font width ratios (%) per language group.
    pub font_ratios: [u8; 7],
    /// Font character spacings per language group.
    pub font_spacings: [i8; 7],
    /// Font relative sizes (%) per language group.
    pub font_rel_sizes: [u8; 7],
    /// Font vertical offsets (%) per language group.
    pub font_offsets: [i8; 7],
    /// Character height in HwpUnit.
    pub height: i32,
    /// Property bitfield (italic = bit 0, bold = bit 1, underline kind = bits
    /// 2-3, etc.).
    pub property: u32,
    /// Shadow gap X.
    pub shadow_gap_x: i8,
    /// Shadow gap Y.
    pub shadow_gap_y: i8,
    /// Text color (COLORREF, BGR byte order).
    pub text_color: u32,
    /// Underline color.
    pub underline_color: u32,
    /// Shade color.
    pub shade_color: u32,
    /// Shadow color.
    pub shadow_color: u32,
    /// Border/fill ID — present only in v5.0.2.1+ (data ≥ 70 bytes).
    pub border_fill_id: Option<u16>,
    /// Strikethrough color — present only in v5.0.3.0+ (data ≥ 74 bytes).
    pub strike_color: Option<u32>,
}

impl Hwp5RawCharShape {
    /// Parse a `CharShape` record from its raw payload bytes.
    ///
    /// # Errors
    ///
    /// Returns [`Hwp5Error::RecordParse`] if the data is shorter than the
    /// minimum 68 bytes.
    pub fn parse(data: &[u8]) -> Hwp5Result<Self> {
        const MIN_SIZE: usize = 68;
        if data.len() < MIN_SIZE {
            return Err(Hwp5Error::RecordParse {
                offset: 0,
                detail: format!(
                    "CharShape too short: {} bytes (expected >= {})",
                    data.len(),
                    MIN_SIZE
                ),
            });
        }
        let mut cur = Cursor::new(data);

        let mut font_ids = [0u16; 7];
        for id in &mut font_ids {
            *id = cur.read_u16::<LittleEndian>()?;
        }
        let mut font_ratios = [0u8; 7];
        for r in &mut font_ratios {
            *r = cur.read_u8()?;
        }
        let mut font_spacings = [0i8; 7];
        for s in &mut font_spacings {
            *s = cur.read_i8()?;
        }
        let mut font_rel_sizes = [0u8; 7];
        for r in &mut font_rel_sizes {
            *r = cur.read_u8()?;
        }
        let mut font_offsets = [0i8; 7];
        for o in &mut font_offsets {
            *o = cur.read_i8()?;
        }
        // Offset now at 42
        let height = cur.read_i32::<LittleEndian>()?;
        let property = cur.read_u32::<LittleEndian>()?;
        let shadow_gap_x = cur.read_i8()?;
        let shadow_gap_y = cur.read_i8()?;
        let text_color = cur.read_u32::<LittleEndian>()?;
        let underline_color = cur.read_u32::<LittleEndian>()?;
        let shade_color = cur.read_u32::<LittleEndian>()?;
        let shadow_color = cur.read_u32::<LittleEndian>()?;
        // Offset now at 68

        let border_fill_id =
            if data.len() >= 70 { Some(cur.read_u16::<LittleEndian>()?) } else { None };
        let strike_color =
            if data.len() >= 74 { Some(cur.read_u32::<LittleEndian>()?) } else { None };

        Ok(Self {
            font_ids,
            font_ratios,
            font_spacings,
            font_rel_sizes,
            font_offsets,
            height,
            property,
            shadow_gap_x,
            shadow_gap_y,
            text_color,
            underline_color,
            shade_color,
            shadow_color,
            border_fill_id,
            strike_color,
        })
    }

    /// Returns `true` if the bold flag (bit 1) is set in `property`.
    pub fn is_bold(&self) -> bool {
        self.property & (1 << 1) != 0
    }

    /// Returns `true` if the italic flag (bit 0) is set in `property`.
    pub fn is_italic(&self) -> bool {
        self.property & (1 << 0) != 0
    }

    /// Returns the underline position encoded in bits 2-3.
    pub fn underline_type(&self) -> UnderlineType {
        match (self.property >> 2) & 0b11 {
            1 => UnderlineType::Bottom,
            3 => UnderlineType::Top,
            _ => UnderlineType::None,
        }
    }

    /// Returns the raw underline line-family value encoded in bits 4-7.
    pub fn underline_shape_raw(&self) -> u32 {
        (self.property >> 4) & 0b1111
    }

    /// Returns the raw outline-kind value encoded in bits 8-10.
    pub fn outline_kind_raw(&self) -> u32 {
        (self.property >> 8) & 0b111
    }

    /// Returns the outline effect encoded in bits 8-10.
    ///
    /// The shared IR only distinguishes `None` vs `Solid`, so all non-zero
    /// HWP5 outline kinds collapse to `Solid`.
    pub fn outline_type(&self) -> OutlineType {
        if self.outline_kind_raw() == 0 {
            OutlineType::None
        } else {
            OutlineType::Solid
        }
    }

    /// Returns the raw shadow-kind value encoded in bits 11-12.
    pub fn shadow_kind_raw(&self) -> u32 {
        (self.property >> 11) & 0b11
    }

    /// Returns the shadow kind encoded in bits 11-12: 0 none, 1 discrete
    /// (비연속, `Drop`), 2 continuous (연속). 3 is outside the spec and reads
    /// as none; the projection reports it.
    pub fn shadow_type(&self) -> ShadowType {
        match self.shadow_kind_raw() {
            1 => ShadowType::Drop,
            2 => ShadowType::Continuous,
            _ => ShadowType::None,
        }
    }

    /// Returns the emphasis mark encoded in bits 21-24.
    pub fn emphasis(&self) -> EmphasisType {
        match (self.property >> 21) & 0b1111 {
            1 => EmphasisType::DotAbove,
            2 => EmphasisType::RingAbove,
            3 => EmphasisType::Caron,
            4 => EmphasisType::Tilde,
            5 => EmphasisType::Side,
            6 => EmphasisType::Colon,
            _ => EmphasisType::None,
        }
    }

    /// Returns the strikethrough shape encoded in bits 26-29.
    ///
    /// Raw values 0..=11 carry directly into the shared strike-shape
    /// vocabulary. Raw 15 reads as [`StrikeoutShape::None`] even when the
    /// presence bits (18-20) are set: Hancom writes presence 1 with shape 15
    /// on plain text that it does not strike through, and saves the same
    /// character shape to HWPX as `<hh:strikeout shape="3D">`, which the HWPX
    /// decoder also reads as no strikeout.
    ///
    /// Raw 12..=14 have no confirmed Hancom-saved example, so no mapping is
    /// guessed for them; they stay `Solid` so that a set presence field still
    /// reads as struck through.
    pub fn strikeout_shape(&self) -> StrikeoutShape {
        if !self.has_strikeout() {
            return StrikeoutShape::None;
        }

        match self.strike_shape_raw() {
            0 => StrikeoutShape::Solid,
            1 => StrikeoutShape::Dash,
            2 => StrikeoutShape::Dot,
            3 => StrikeoutShape::DashDot,
            4 => StrikeoutShape::DashDotDot,
            5 => StrikeoutShape::LongDash,
            6 => StrikeoutShape::Circle,
            7 => StrikeoutShape::DoubleSlim,
            8 => StrikeoutShape::SlimThick,
            9 => StrikeoutShape::ThickSlim,
            10 => StrikeoutShape::ThickSlimThick,
            11 => StrikeoutShape::Wave,
            15 => StrikeoutShape::None,
            _ => StrikeoutShape::Solid,
        }
    }

    /// Returns `true` if the strikethrough presence field (bits 18-20) is
    /// non-zero. This is the raw field only: [`Self::strikeout_shape`] decides
    /// whether a strike line is drawn and reads shape 15 as no strikeout.
    pub fn has_strikeout(&self) -> bool {
        ((self.property >> 18) & 0b111) != 0
    }

    /// Returns the raw strikethrough line-family value encoded in bits 26-29.
    pub fn strike_shape_raw(&self) -> u32 {
        (self.property >> 26) & 0b1111
    }

    /// Returns `true` if emboss (bit 13) is enabled.
    pub fn emboss(&self) -> bool {
        self.property & (1 << 13) != 0
    }

    /// Returns `true` if engrave (bit 14) is enabled.
    pub fn engrave(&self) -> bool {
        self.property & (1 << 14) != 0
    }

    /// Returns `true` if superscript (bit 15) is enabled.
    pub fn superscript(&self) -> bool {
        self.property & (1 << 15) != 0
    }

    /// Returns `true` if subscript (bit 16) is enabled.
    pub fn subscript(&self) -> bool {
        self.property & (1 << 16) != 0
    }

    /// Returns `true` if the font-space flag (bit 25) is set.
    pub fn use_font_space(&self) -> bool {
        self.property & (1 << 25) != 0
    }

    /// Returns `true` if the kerning flag (bit 30) is set.
    pub fn use_kerning(&self) -> bool {
        self.property & (1 << 30) != 0
    }

    /// Returns the primary width ratio used by the current shared IR.
    ///
    /// HWP5 stores ratios per script group; the shared style IR is still
    /// scalar here, so we currently follow the same hangul-slot collapse used
    /// by the HWPX decoder.
    pub fn primary_ratio(&self) -> i32 {
        i32::from(self.font_ratios[0])
    }

    /// Returns the primary inter-character spacing used by the shared IR.
    pub fn primary_spacing(&self) -> i32 {
        i32::from(self.font_spacings[0])
    }

    /// Returns the primary relative size used by the shared IR.
    pub fn primary_rel_size(&self) -> i32 {
        i32::from(self.font_rel_sizes[0])
    }

    /// Returns the primary vertical offset used by the shared IR.
    pub fn primary_offset(&self) -> i32 {
        i32::from(self.font_offsets[0])
    }

    /// Returns `true` if width ratio values differ across script buckets.
    pub fn ratio_is_uniform(&self) -> bool {
        self.font_ratios.iter().all(|value| *value == self.font_ratios[0])
    }

    /// Returns `true` if spacing values differ across script buckets.
    pub fn spacing_is_uniform(&self) -> bool {
        self.font_spacings.iter().all(|value| *value == self.font_spacings[0])
    }

    /// Returns `true` if relative size values differ across script buckets.
    pub fn rel_size_is_uniform(&self) -> bool {
        self.font_rel_sizes.iter().all(|value| *value == self.font_rel_sizes[0])
    }

    /// Returns `true` if vertical offset values differ across script buckets.
    pub fn offset_is_uniform(&self) -> bool {
        self.font_offsets.iter().all(|value| *value == self.font_offsets[0])
    }
}

// ---------------------------------------------------------------------------

/// Parsed from a `ParaShape` record (TagId 0x19).
///
/// Base size is 42 bytes; optional fields appear in later format versions.
#[derive(Debug, Clone, Default)]
pub struct Hwp5RawParaShape {
    /// Property bitfield 1 (alignment in bits 2–4, etc.).
    pub property1: u32,
    /// Left margin in HwpUnit.
    pub left_margin: i32,
    /// Right margin in HwpUnit.
    pub right_margin: i32,
    /// First-line indent in HwpUnit.
    pub indent: i32,
    /// Space before paragraph in HwpUnit.
    pub space_before: i32,
    /// Space after paragraph in HwpUnit.
    pub space_after: i32,
    /// Line spacing value.
    pub line_spacing: i32,
    /// Tab definition ID.
    pub tab_def_id: u16,
    /// Numbering/bullet definition ID.
    pub numbering_bullet_id: u16,
    /// Border/fill definition ID.
    pub border_fill_id: u16,
    /// Left border offset.
    pub border_offset_left: i16,
    /// Right border offset.
    pub border_offset_right: i16,
    /// Top border offset.
    pub border_offset_top: i16,
    /// Bottom border offset.
    pub border_offset_bottom: i16,
    // Total base: 42 bytes
    /// Property bitfield 2 — present in v5.0.1.7+ (data ≥ 46 bytes).
    pub property2: Option<u32>,
    /// Property bitfield 3 — present in v5.0.2.5+ (data ≥ 50 bytes).
    pub property3: Option<u32>,
    /// Additional line spacing field — present in v5.0.2.5+ (data ≥ 54 bytes).
    pub line_spacing2: Option<u32>,
}

impl Hwp5RawParaShape {
    /// Returns the horizontal alignment encoded in `property1` bits 2-4.
    pub fn alignment(&self) -> Alignment {
        match (self.property1 >> 2) & 0b111 {
            0 => Alignment::Justify,
            1 => Alignment::Left,
            2 => Alignment::Right,
            3 => Alignment::Center,
            4 => Alignment::Distribute,
            5 => Alignment::DistributeFlush,
            _ => Alignment::Left,
        }
    }

    /// Returns the list family encoded in `property1` bits 23-24.
    ///
    /// This is the authoritative source of paragraph list semantics; the raw
    /// `numbering_bullet_id` is only the referenced definition slot.
    pub fn heading_kind(&self) -> HeadingType {
        match (self.property1 >> 23) & 0b11 {
            1 => HeadingType::Outline,
            2 => HeadingType::Number,
            3 => HeadingType::Bullet,
            _ => HeadingType::None,
        }
    }

    /// Returns the paragraph list level encoded in `property1` bits 25-27.
    ///
    /// HWP5 stores a 3-bit ordinal (`0..=7`) and the HWPX `<hh:heading level>`
    /// attribute is zero-based (`level=0` = 첫 outline, `level=1` = 둘째, …).
    /// Both ends are zero-based, so this helper returns the wire value
    /// verbatim.
    ///
    /// Task #121: an earlier implementation applied
    /// `.saturating_sub(1)` under the (incorrect) assumption that the wire
    /// was 1-based, which produced an off-by-1 emit (level 1~6 became 0~5).
    /// Verified against the Hancom HWP5 PDF spec
    /// (bit 23-24 = list family, bit 25-27 = level, bit 28 = border-connect)
    /// and a user-authored Hancom document with nine outline levels.
    pub fn heading_level(&self) -> u8 {
        ((self.property1 >> 25) & 0b111) as u8
    }

    /// Returns the raw HWP5 list-definition slot index.
    pub fn list_ref_id(&self) -> u32 {
        u32::from(self.numbering_bullet_id)
    }

    /// Returns the normalized line-spacing type represented by this raw
    /// paragraph shape.
    pub fn line_spacing_type(&self) -> LineSpacingType {
        match self.line_spacing_kind_raw() {
            1 => LineSpacingType::Fixed,
            2 => LineSpacingType::BetweenLines,
            3 => LineSpacingType::AtLeast,
            _ => LineSpacingType::Percentage,
        }
    }

    /// Returns the line-spacing value corresponding to [`Self::line_spacing_type`].
    pub fn line_spacing_value(&self) -> i32 {
        if matches!(self.line_spacing_kind_raw(), 0..=3) {
            self.line_spacing2
                .and_then(|value| i32::try_from(value).ok())
                .filter(|value| *value > 0)
                .unwrap_or(self.line_spacing)
        } else {
            self.line_spacing
        }
    }

    /// Returns the Latin word-break policy encoded in `property1` bits 5-6.
    ///
    /// HWP5 bits 5-6 encode the Latin line-break unit per the openhwp / HWP5
    /// spec (see `EnglishLineBreakUnit` in `docs/office/LAYOUT.md`):
    ///
    /// - `0` = Word (KEEP_WORD)
    /// - `1` = Hyphenate (HYPHENATION)
    /// - `2` = Character (BREAK_WORD)
    /// - `3` = unknown / fallback to KEEP_WORD (covered by
    ///   `warn_on_para_break_latin_word`)
    pub fn break_latin_word(&self) -> WordBreakType {
        match self.break_latin_word_raw() {
            1 => WordBreakType::Hyphenation,
            2 => WordBreakType::BreakWord,
            _ => WordBreakType::KeepWord,
        }
    }

    /// Returns the raw Latin word-break mode encoded in `property1` bits 5-6.
    pub fn break_latin_word_raw(&self) -> u32 {
        (self.property1 >> 5) & 0b11
    }

    /// Returns the non-Latin word-break policy encoded in `property1` bit 7.
    pub fn break_non_latin_word(&self) -> WordBreakType {
        if self.property1 & (1 << 7) != 0 {
            WordBreakType::BreakWord
        } else {
            WordBreakType::KeepWord
        }
    }

    /// Returns the condense percentage encoded in `property1` bits 9-15.
    pub fn condense(&self) -> u32 {
        (self.property1 >> 9) & 0x7F
    }

    /// Returns `true` if snapping to the document grid (bit 8) is enabled.
    pub fn snap_to_grid(&self) -> bool {
        self.property1 & (1 << 8) != 0
    }

    /// Returns the paragraph vertical-alignment mode encoded in `property1`
    /// bits 20-21.
    pub fn vertical_align_raw(&self) -> u32 {
        (self.property1 >> 20) & 0b11
    }

    /// Returns `true` if font-based line height calculation (bit 22) is enabled.
    pub fn font_line_height(&self) -> bool {
        self.property1 & (1 << 22) != 0
    }

    /// Returns `true` if widow/orphan protection (bit 16) is enabled.
    pub fn widow_orphan(&self) -> bool {
        self.property1 & (1 << 16) != 0
    }

    /// Returns `true` if keep-with-next (bit 17) is enabled.
    pub fn keep_with_next(&self) -> bool {
        self.property1 & (1 << 17) != 0
    }

    /// Returns `true` if keep-lines-together (bit 18) is enabled.
    pub fn keep_lines_together(&self) -> bool {
        self.property1 & (1 << 18) != 0
    }

    /// Returns the paragraph break behavior encoded in `property1` bit 19.
    pub fn break_type(&self) -> BreakType {
        if self.property1 & (1 << 19) != 0 {
            BreakType::Page
        } else {
            BreakType::None
        }
    }

    /// Returns `true` if paragraph borders connect across adjacent paragraphs
    /// (bit 28).
    pub fn border_connect(&self) -> bool {
        self.property1 & (1 << 28) != 0
    }

    /// Returns `true` if paragraph border drawing ignores margins (bit 29).
    pub fn border_ignore_margin(&self) -> bool {
        self.property1 & (1 << 29) != 0
    }

    /// Returns `true` if Korean/English auto-spacing is enabled
    /// (`property2` bit 4).
    pub fn auto_spacing_kr_eng(&self) -> bool {
        self.property2.is_some_and(|property2| property2 & (1 << 4) != 0)
    }

    /// Returns `true` if Korean/number auto-spacing is enabled
    /// (`property2` bit 5).
    pub fn auto_spacing_kr_num(&self) -> bool {
        self.property2.is_some_and(|property2| property2 & (1 << 5) != 0)
    }

    /// Returns the raw "한 줄로 입력" (single-line input) mode in `property2`
    /// bits 0-1.
    ///
    /// Hancom twins map `0` to `lineWrap="BREAK"` and `1` to `"SQUEEZE"`;
    /// `2` and `3` do not occur in the corpus. A record without `property2`
    /// (older than v5.0.1.7) has no such field and reads as `0`.
    pub fn line_wrap_raw(&self) -> u32 {
        self.property2.map_or(0, |property2| property2 & 0b11)
    }

    /// Returns the paragraph-level checked-item state (`property2` bit 7).
    ///
    /// User fixtures show checkable bullet items toggling this bit while
    /// sharing the same bullet definition and heading metadata.
    pub fn checked(&self) -> bool {
        self.property2.is_some_and(|property2| property2 & (1 << 7) != 0)
    }

    /// Returns the raw line-spacing kind code.
    ///
    /// Reads the 5-bit field from `property3` when present, otherwise the
    /// legacy 2-bit field from `property1`. Output-format mappers use this to
    /// detect line-spacing kinds the shared IR cannot represent.
    pub fn line_spacing_kind_raw(&self) -> u32 {
        self.property3.map_or(self.property1 & 0b11, |property3| property3 & 0x1F)
    }

    /// Parse a `ParaShape` record from its raw payload bytes.
    ///
    /// # Errors
    ///
    /// Returns [`Hwp5Error::RecordParse`] if the data is shorter than the
    /// minimum 42 bytes.
    pub fn parse(data: &[u8]) -> Hwp5Result<Self> {
        const MIN_SIZE: usize = 42;
        if data.len() < MIN_SIZE {
            return Err(Hwp5Error::RecordParse {
                offset: 0,
                detail: format!(
                    "ParaShape too short: {} bytes (expected >= {})",
                    data.len(),
                    MIN_SIZE
                ),
            });
        }
        let mut cur = Cursor::new(data);
        let property1 = cur.read_u32::<LittleEndian>()?;
        let left_margin = cur.read_i32::<LittleEndian>()?;
        let right_margin = cur.read_i32::<LittleEndian>()?;
        let indent = cur.read_i32::<LittleEndian>()?;
        let space_before = cur.read_i32::<LittleEndian>()?;
        let space_after = cur.read_i32::<LittleEndian>()?;
        let line_spacing = cur.read_i32::<LittleEndian>()?;
        let tab_def_id = cur.read_u16::<LittleEndian>()?;
        let numbering_bullet_id = cur.read_u16::<LittleEndian>()?;
        let border_fill_id = cur.read_u16::<LittleEndian>()?;
        let border_offset_left = cur.read_i16::<LittleEndian>()?;
        let border_offset_right = cur.read_i16::<LittleEndian>()?;
        let border_offset_top = cur.read_i16::<LittleEndian>()?;
        let border_offset_bottom = cur.read_i16::<LittleEndian>()?;
        // Offset now at 42
        let property2 = if data.len() >= 46 { Some(cur.read_u32::<LittleEndian>()?) } else { None };
        let property3 = if data.len() >= 50 { Some(cur.read_u32::<LittleEndian>()?) } else { None };
        let line_spacing2 =
            if data.len() >= 54 { Some(cur.read_u32::<LittleEndian>()?) } else { None };

        Ok(Self {
            property1,
            left_margin,
            right_margin,
            indent,
            space_before,
            space_after,
            line_spacing,
            tab_def_id,
            numbering_bullet_id,
            border_fill_id,
            border_offset_left,
            border_offset_right,
            border_offset_top,
            border_offset_bottom,
            property2,
            property3,
            line_spacing2,
        })
    }
}

// ---------------------------------------------------------------------------

fn parse_numbering_para_head(
    cur: &mut Cursor<&[u8]>,
    level: u8,
    numbering: bool,
) -> Hwp5Result<Hwp5RawNumberingParaHead> {
    let attribute = cur.read_u32::<LittleEndian>()?;
    // Bit 5 of the paragraph-head attribute is the checkable (checkbox bullet)
    // flag. It is only meaningful for BULLET records — NUMBERING records leave
    // it clear — so reading it unconditionally is safe: numbering and
    // non-checkable bullets simply yield `false`. Verified against real Hancom
    // BULLET records (`sample-checkable-bullet-*.hwp` carry attribute 0x28 with
    // bit 5 set; a plain bullet carries 0x08 with bit 5 clear).
    let checkable = (attribute >> 5) & 1 != 0;
    let width_adjust = cur.read_i16::<LittleEndian>()?;
    let text_offset = cur.read_i16::<LittleEndian>()?;
    let char_shape_id = cur.read_u32::<LittleEndian>()?;
    let (num_format, text) = if numbering {
        (numbering_attr_num_format(attribute).to_string(), read_utf16le_string(cur)?)
    } else {
        (String::new(), String::new())
    };

    // 이것을 실패시키는 것: signed 폭·간격과 공통 속성을 읽은 뒤 버리기.
    Ok(Hwp5RawNumberingParaHead {
        attributes: attribute,
        width_adjust,
        text_offset,
        char_shape_id,
        start_number: 1,
        level,
        num_format,
        text,
        checkable,
    })
}

fn numbering_attr_num_format(attribute: u32) -> &'static str {
    // Paragraph numbering format. The 5-bit code's ordinals match the
    // KS X 6101 OWPML `NumberType1` enum 1:1 — verified against native HWPX
    // numbering for codes 0/1/3/4/5/7/8/9/10, so the full
    // enum order is trusted for the remaining codes. Codes 6/12/13/14 were
    // previously missing (silently → DIGIT) and code 11 was wrongly emitted
    // as the invalid string "HANJA_DIGIT" (real 11 = 원 ㄱ,ㄴ,ㄷ =
    // CIRCLED_HANGUL_JAMO; 한자 숫자 = IDEOGRAPH @ code 13).
    match (attribute >> 5) & 0x1F {
        0 => "DIGIT",
        1 => "CIRCLED_DIGIT",
        2 => "ROMAN_CAPITAL",
        3 => "ROMAN_SMALL",
        4 => "LATIN_CAPITAL",
        5 => "LATIN_SMALL",
        6 => "CIRCLED_LATIN_CAPTION",
        7 => "CIRCLED_LATIN_SMALL",
        8 => "HANGUL_SYLLABLE",
        9 => "CIRCLED_HANGUL_SYLLABLE",
        10 => "HANGUL_JAMO",
        11 => "CIRCLED_HANGUL_JAMO",
        12 => "HANGUL_PHONETIC",
        13 => "IDEOGRAPH",
        14 => "CIRCLED_IDEOGRAPH",
        _ => "DIGIT",
    }
}

fn decode_utf16_code_unit(code_unit: u16) -> String {
    char::from_u32(u32::from(code_unit)).unwrap_or('\u{25CF}').to_string()
}

/// A single explicit HWP5 tab stop inside a `TabDef` record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hwp5RawTabStop {
    /// Stop position in HWPUNIT.
    pub position: u32,
    /// Alignment code (0=left, 1=right, 2=center, 3=decimal).
    pub tab_type: u8,
    /// Leader/fill code.
    pub fill_type: u8,
}

/// Parsed from a `TabDef` record (TagId 0x16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hwp5RawTabDef {
    /// Raw property bitfield.
    pub property: u32,
    /// Explicit tab stops in record order.
    pub tab_stops: Vec<Hwp5RawTabStop>,
}

impl Hwp5RawTabDef {
    /// Parse a `TabDef` record from its raw payload bytes.
    ///
    /// Layout:
    /// - `u32 property`
    /// - `i32 tab_count`
    /// - repeated tab entries: `u32 position`, `u8 tab_type`, `u8 fill_type`, `u16 reserved`
    pub fn parse(data: &[u8]) -> Hwp5Result<Self> {
        const HEADER_SIZE: usize = 8;
        const TAB_STOP_SIZE: usize = 8;

        if data.len() < HEADER_SIZE {
            return Err(Hwp5Error::RecordParse {
                offset: 0,
                detail: format!(
                    "TabDef too short: {} bytes (expected >= {HEADER_SIZE})",
                    data.len()
                ),
            });
        }

        let mut cur = Cursor::new(data);
        let property = cur.read_u32::<LittleEndian>()?;
        let tab_count = cur.read_i32::<LittleEndian>()?;
        if tab_count < 0 {
            return Err(Hwp5Error::RecordParse {
                offset: 4,
                detail: format!("TabDef has negative tab_count: {tab_count}"),
            });
        }

        let tab_count = tab_count as usize;
        let expected_len = HEADER_SIZE + (tab_count * TAB_STOP_SIZE);
        if data.len() < expected_len {
            return Err(Hwp5Error::RecordParse {
                offset: HEADER_SIZE,
                detail: format!(
                    "TabDef truncated: {} bytes (need {expected_len} for {tab_count} tab stops)",
                    data.len()
                ),
            });
        }

        let mut tab_stops = Vec::with_capacity(tab_count);
        for _ in 0..tab_count {
            let position = cur.read_u32::<LittleEndian>()?;
            let tab_type = cur.read_u8()?;
            let fill_type = cur.read_u8()?;
            let _reserved = cur.read_u16::<LittleEndian>()?;
            tab_stops.push(Hwp5RawTabStop { position, tab_type, fill_type });
        }

        if data.len() != expected_len {
            return Err(Hwp5Error::RecordParse {
                offset: expected_len,
                detail: format!(
                    "TabDef has {} unexpected trailing bytes after {tab_count} tab stops",
                    data.len() - expected_len
                ),
            });
        }

        Ok(Self { property, tab_stops })
    }

    /// Whether this definition enables auto tab at paragraph left end.
    pub fn auto_tab_left(&self) -> bool {
        (self.property & 0b1) != 0
    }

    /// Whether this definition enables auto tab at paragraph right end.
    pub fn auto_tab_right(&self) -> bool {
        (self.property & 0b10) != 0
    }
}

/// A `TabDef` slot preserved from DocInfo record order.
///
/// `raw_id` matches the original HWP5 tab definition id used by paragraph
/// shapes. `tab_def = None` means the slot existed in DocInfo but could not be
/// parsed, so callers must preserve the index without trusting the payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hwp5TabDefSlot {
    /// Raw 0-based tab definition id from DocInfo order.
    pub raw_id: u32,
    /// Parsed definition payload, if decoding succeeded.
    pub tab_def: Option<Hwp5RawTabDef>,
}

impl Hwp5TabDefSlot {
    /// Construct a successfully parsed tab definition slot.
    pub fn parsed(raw_id: u32, tab_def: Hwp5RawTabDef) -> Self {
        Self { raw_id, tab_def: Some(tab_def) }
    }

    /// Construct a placeholder slot for a tab definition that failed to parse.
    pub fn invalid(raw_id: u32) -> Self {
        Self { raw_id, tab_def: None }
    }
}

// ---------------------------------------------------------------------------

/// Maximum length (in UTF-16 code units) accepted for a single length-prefixed
/// string. Every caller (font face/extension names, style names, numbering
/// text) holds a short human-readable label, so 4096 code units (8 KiB) is far
/// more than any legitimate value while bounding the per-call allocation a
/// hostile `u16` length field (up to 65535 → 128 KiB) could otherwise force.
const MAX_UTF16LE_STRING_UNITS: usize = 4096;

/// Reads a length-prefixed UTF-16LE string from a `Cursor<&[u8]>`.
///
/// Format: `u16` length (in UTF-16 code units) followed by that many u16 LE
/// values.
fn read_utf16le_string(cur: &mut Cursor<&[u8]>) -> Hwp5Result<String> {
    let start = cur.position() as usize;
    if cur.get_ref().len() < start + 2 {
        return Err(Hwp5Error::RecordParse {
            offset: start,
            detail: "missing UTF-16 string length prefix".into(),
        });
    }

    let len = LittleEndian::read_u16(&cur.get_ref()[start..start + 2]) as usize;
    if len > MAX_UTF16LE_STRING_UNITS {
        return Err(Hwp5Error::RecordParse {
            offset: start,
            detail: format!(
                "UTF-16 string length {len} exceeds cap of {MAX_UTF16LE_STRING_UNITS} code units"
            ),
        });
    }
    let data_start = start + 2;
    let data_end = data_start + len.saturating_mul(2);
    if cur.get_ref().len() < data_end {
        return Err(Hwp5Error::RecordParse {
            offset: start,
            detail: format!("truncated UTF-16 string payload: need {} bytes", len * 2),
        });
    }

    let u16s: Vec<u16> = cur.get_ref()[data_start..data_end]
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    cur.set_position(data_end as u64);
    String::from_utf16(&u16s).map_err(|_| Hwp5Error::RecordParse {
        offset: cur.position() as usize,
        detail: "invalid UTF-16LE string in record".into(),
    })
}

/// Parsed from a `Style` record (TagId 0x1A).
#[derive(Debug, Clone, Default)]
pub struct Hwp5RawStyle {
    /// Style name in Korean (UTF-16LE).
    pub name: String,
    /// Style name in English (UTF-16LE).
    pub english_name: String,
    /// Style kind: 0 = paragraph style, 1 = character style.
    pub kind: u8,
    /// ID of the next (following) style.
    pub next_style_id: u8,
    /// Language ID (e.g. 0x0412 = Korean).
    pub lang_id: i16,
    /// Paragraph shape definition ID.
    pub para_shape_id: u16,
    /// Character shape definition ID.
    pub char_shape_id: u16,
    /// Whether the style is form-locked.
    pub lock_form: u16,
}

impl Hwp5RawStyle {
    /// Parse a `Style` record from its raw payload bytes.
    ///
    /// # Errors
    ///
    /// Returns [`Hwp5Error::RecordParse`] on truncated or invalid data.
    pub fn parse(data: &[u8]) -> Hwp5Result<Self> {
        let mut cur = Cursor::new(data);
        let name = read_utf16le_string(&mut cur)?;
        let english_name = read_utf16le_string(&mut cur)?;
        let kind = cur.read_u8()?;
        let next_style_id = cur.read_u8()?;
        let lang_id = cur.read_i16::<LittleEndian>()?;
        let para_shape_id = cur.read_u16::<LittleEndian>()?;
        let char_shape_id = cur.read_u16::<LittleEndian>()?;
        let lock_form = cur.read_u16::<LittleEndian>()?;
        Ok(Self {
            name,
            english_name,
            kind,
            next_style_id,
            lang_id,
            para_shape_id,
            char_shape_id,
            lock_form,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_utf16le_string_rejects_oversized_length_prefix() {
        // len-field advertises 5000 code units but the cap is 4096; the call
        // must reject the length BEFORE allocating or reading the payload.
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&5000u16.to_le_bytes());
        // Deliberately provide no payload: a correct implementation rejects on
        // the length cap, not on truncation.
        let mut cur = Cursor::new(bytes.as_slice());
        let err = read_utf16le_string(&mut cur).expect_err("oversized length must be rejected");
        assert!(matches!(err, Hwp5Error::RecordParse { .. }), "got: {err:?}");
    }

    #[test]
    fn read_utf16le_string_accepts_boundary_length() {
        // len-field exactly at the cap (4096) with a full payload → Ok.
        let len = MAX_UTF16LE_STRING_UNITS as u16;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&len.to_le_bytes());
        // 'A' (U+0041) as UTF-16LE: low byte 0x41, high byte 0x00.
        for _ in 0..len {
            bytes.extend_from_slice(&0x0041u16.to_le_bytes());
        }
        let mut cur = Cursor::new(bytes.as_slice());
        let s = read_utf16le_string(&mut cur).expect("boundary length must parse");
        assert_eq!(s.chars().count(), len as usize);
    }

    #[test]
    fn read_utf16le_string_accepts_normal_short_string() {
        let text: Vec<u16> = "바탕".encode_utf16().collect();
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(text.len() as u16).to_le_bytes());
        for unit in &text {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let mut cur = Cursor::new(bytes.as_slice());
        let s = read_utf16le_string(&mut cur).expect("short string must parse");
        assert_eq!(s, "바탕");
    }

    /// Build a 25-byte `HWPTAG_BULLET` payload matching the real Hancom layout:
    /// 12-byte paragraph head + bullet glyph (2) + image flag (4) + fixed
    /// 5-byte image block + check glyph (2).
    fn make_bullet_def_bytes_full(use_image: bool, checked_char: u16, attribute: u32) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(&attribute.to_le_bytes()); // paragraph head properties
        data.extend_from_slice(&0i16.to_le_bytes()); // width adjust
        data.extend_from_slice(&0i16.to_le_bytes()); // text offset
        data.extend_from_slice(&0u32.to_le_bytes()); // char shape id
        data.extend_from_slice(&(0x25CFu16).to_le_bytes()); // bullet char: ●
        data.extend_from_slice(&(if use_image { 1i32 } else { 0i32 }).to_le_bytes());
        data.extend_from_slice(&[0u8; 5]); // image block: always 5 bytes
        data.extend_from_slice(&checked_char.to_le_bytes());
        data
    }

    fn make_bullet_def_bytes_with_checked_char(use_image: bool, checked_char: u16) -> Vec<u8> {
        make_bullet_def_bytes_full(use_image, checked_char, 0)
    }

    fn make_file_header_bytes(version: u32, flags: u32) -> Vec<u8> {
        let mut buf = vec![0u8; 256];
        let sig = b"HWP Document File";
        buf[..sig.len()].copy_from_slice(sig);
        buf[32..36].copy_from_slice(&version.to_le_bytes());
        buf[36..40].copy_from_slice(&flags.to_le_bytes());
        buf
    }

    fn make_version(major: u8, minor: u8, build: u8, rev: u8) -> u32 {
        (major as u32) << 24 | (minor as u32) << 16 | (build as u32) << 8 | rev as u32
    }

    #[test]
    fn parse_valid_header() {
        let buf = make_file_header_bytes(make_version(5, 0, 2, 5), 0x01);
        let header = FileHeader::parse(&buf).unwrap();
        assert_eq!(header.version, HwpVersion::new(5, 0, 2, 5));
        assert!(header.flags.compressed);
        assert!(!header.flags.encrypted);
    }

    #[test]
    fn parse_uncompressed_header() {
        let buf = make_file_header_bytes(make_version(5, 0, 3, 0), 0x00);
        let header = FileHeader::parse(&buf).unwrap();
        assert!(!header.flags.compressed);
    }

    #[test]
    fn reject_invalid_signature() {
        let buf = vec![0u8; 256];
        let err = FileHeader::parse(&buf).unwrap_err();
        assert!(matches!(err, Hwp5Error::NotHwp5 { .. }));
    }

    #[test]
    fn reject_too_short() {
        let buf = vec![0u8; 100];
        let err = FileHeader::parse(&buf).unwrap_err();
        assert!(matches!(err, Hwp5Error::NotHwp5 { .. }));
    }

    #[test]
    fn reject_encrypted_document() {
        let buf = make_file_header_bytes(make_version(5, 0, 2, 5), 0x02);
        let err = FileHeader::parse(&buf).unwrap_err();
        assert!(matches!(err, Hwp5Error::PasswordProtected));
    }

    #[test]
    fn reject_unsupported_version() {
        let buf = make_file_header_bytes(make_version(4, 0, 0, 0), 0x01);
        let err = FileHeader::parse(&buf).unwrap_err();
        assert!(matches!(err, Hwp5Error::UnsupportedVersion { .. }));
    }

    #[test]
    fn version_ordering() {
        let v1 = HwpVersion::new(5, 0, 2, 5);
        let v2 = HwpVersion::new(5, 0, 3, 0);
        let v3 = HwpVersion::new(5, 1, 0, 0);
        assert!(v1 < v2);
        assert!(v2 < v3);
        assert_eq!(v1, HwpVersion::new(5, 0, 2, 5));
    }

    #[test]
    fn version_display() {
        let v = HwpVersion::new(5, 0, 2, 5);
        assert_eq!(v.to_string(), "5.0.2.5");
    }

    #[test]
    fn flags_all_bits() {
        let buf = make_file_header_bytes(make_version(5, 0, 2, 5), 0xFFF & !0x02);
        let header = FileHeader::parse(&buf).unwrap();
        assert!(header.flags.compressed);
        assert!(!header.flags.encrypted); // we cleared bit 1
        assert!(header.flags.distributed);
        assert!(header.flags.script);
        assert!(header.flags.drm);
        assert!(header.flags.xml_template);
        assert!(header.flags.history);
        assert!(header.flags.signed);
    }

    #[test]
    fn min_supported_version() {
        assert_eq!(HwpVersion::MIN_SUPPORTED, HwpVersion::new(5, 0, 0, 0));
    }

    // -----------------------------------------------------------------------
    // DocInfo record type tests
    // -----------------------------------------------------------------------

    #[test]
    fn parse_id_mappings_basic() {
        // 60 bytes = 15 × i32
        let mut data = vec![0u8; 60];
        // hangul_font_count at offset 4
        data[4..8].copy_from_slice(&3i32.to_le_bytes());
        // char_shape_count at offset 36
        data[36..40].copy_from_slice(&5i32.to_le_bytes());
        // para_shape_count at offset 52
        data[52..56].copy_from_slice(&2i32.to_le_bytes());
        let mappings = Hwp5RawIdMappings::parse(&data).unwrap();
        assert_eq!(mappings.hangul_font_count, 3);
        assert_eq!(mappings.char_shape_count, 5);
        assert_eq!(mappings.para_shape_count, 2);
        assert!(mappings.memo_shape_count.is_none());
        assert!(mappings.change_tracking_count.is_none());
    }

    #[test]
    fn parse_id_mappings_with_memo() {
        // 72 bytes = 18 × i32 (includes memo + track-change counts)
        let mut data = vec![0u8; 72];
        data[60..64].copy_from_slice(&7i32.to_le_bytes());
        data[64..68].copy_from_slice(&8i32.to_le_bytes());
        data[68..72].copy_from_slice(&9i32.to_le_bytes());
        let mappings = Hwp5RawIdMappings::parse(&data).unwrap();
        assert_eq!(mappings.memo_shape_count, Some(7));
        assert_eq!(mappings.change_tracking_count, Some(8));
        assert_eq!(mappings.change_tracking_author_count, Some(9));
    }

    #[test]
    fn parse_id_mappings_too_short() {
        let data = vec![0u8; 10];
        assert!(matches!(
            Hwp5RawIdMappings::parse(&data).unwrap_err(),
            Hwp5Error::RecordParse { .. }
        ));
    }

    #[test]
    fn parse_face_name() {
        // property=0, then length-prefixed "바탕" in UTF-16LE.
        let mut data = vec![0u8; 1]; // property byte
        let name_utf16: Vec<u16> = "바탕".encode_utf16().collect();
        data.extend_from_slice(&(name_utf16.len() as u16).to_le_bytes());
        for &ch in &name_utf16 {
            data.extend_from_slice(&ch.to_le_bytes());
        }
        let face = Hwp5RawFaceName::parse(&data).unwrap();
        assert_eq!(face.face_name, "바탕");
        assert_eq!(face.property, 0);
        assert!(face.alternate_font_name.is_none());
    }

    #[test]
    fn parse_face_name_with_optional_tails() {
        let mut data = vec![0xE0u8]; // alternate + panose + default
        let base_utf16: Vec<u16> = "돋움체".encode_utf16().collect();
        data.extend_from_slice(&(base_utf16.len() as u16).to_le_bytes());
        for &ch in &base_utf16 {
            data.extend_from_slice(&ch.to_le_bytes());
        }

        data.push(1); // alternate font type
        let alt_utf16: Vec<u16> = "DotumChe".encode_utf16().collect();
        data.extend_from_slice(&(alt_utf16.len() as u16).to_le_bytes());
        for &ch in &alt_utf16 {
            data.extend_from_slice(&ch.to_le_bytes());
        }

        data.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]); // panose

        let default_utf16: Vec<u16> = "돋움".encode_utf16().collect();
        data.extend_from_slice(&(default_utf16.len() as u16).to_le_bytes());
        for &ch in &default_utf16 {
            data.extend_from_slice(&ch.to_le_bytes());
        }

        let face = Hwp5RawFaceName::parse(&data).unwrap();
        assert_eq!(face.face_name, "돋움체");
        assert_eq!(face.alternate_font_type, Some(1));
        assert_eq!(face.alternate_font_name.as_deref(), Some("DotumChe"));
        assert_eq!(face.panose1, Some([1, 2, 3, 4, 5, 6, 7, 8, 9, 10]));
        assert_eq!(face.default_font_name.as_deref(), Some("돋움"));
    }

    #[test]
    fn parse_face_name_empty_data() {
        assert!(matches!(Hwp5RawFaceName::parse(&[]).unwrap_err(), Hwp5Error::RecordParse { .. }));
    }

    #[test]
    fn parse_bin_data_embedding_record() {
        let mut data = Vec::new();
        let property = 0x0011u16; // embedding + compress
        data.extend_from_slice(&property.to_le_bytes());
        data.extend_from_slice(&5u16.to_le_bytes());
        data.extend_from_slice(&3u16.to_le_bytes());
        for ch in "png".encode_utf16() {
            data.extend_from_slice(&ch.to_le_bytes());
        }

        let bin = Hwp5RawBinData::parse(&data).unwrap();
        assert_eq!(bin.data_type, Hwp5BinDataType::Embedding);
        assert_eq!(bin.compression, Hwp5BinDataCompression::Compress);
        assert_eq!(bin.binary_data_id, 5);
        assert_eq!(bin.extension, "png");
        assert_eq!(bin.storage_name(), "BIN0005.png");
    }

    #[test]
    fn parse_bin_data_default_compression_record() {
        let mut data = Vec::new();
        let property = 0x0101u16; // embedding + default compression + status 1
        data.extend_from_slice(&property.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&3u16.to_le_bytes());
        for ch in "jpg".encode_utf16() {
            data.extend_from_slice(&ch.to_le_bytes());
        }

        let bin = Hwp5RawBinData::parse(&data).unwrap();
        assert_eq!(bin.compression, Hwp5BinDataCompression::Default);
        assert_eq!(bin.status, 1);
        assert!(bin.data_type.has_embedded_stream());
        assert!(bin.compression.should_decompress(true));
        assert!(!bin.compression.should_decompress(false));
    }

    #[test]
    fn parse_char_shape_base() {
        // 68 bytes minimum
        let mut data = vec![0u8; 68];
        // height at offset 42 = 1200 (12pt)
        data[42..46].copy_from_slice(&1200i32.to_le_bytes());
        // property at offset 46: bold (bit 1)
        data[46..50].copy_from_slice(&(1u32 << 1).to_le_bytes());
        // text_color at offset 50 = 0x000000 (black)
        data[50..54].copy_from_slice(&0x000000u32.to_le_bytes());
        let cs = Hwp5RawCharShape::parse(&data).unwrap();
        assert_eq!(cs.height, 1200);
        assert!(cs.is_bold());
        assert!(!cs.is_italic());
        assert!(cs.border_fill_id.is_none());
        assert!(cs.strike_color.is_none());
    }

    #[test]
    fn parse_char_shape_with_extensions() {
        // 74 bytes (full)
        let mut data = vec![0u8; 74];
        data[42..46].copy_from_slice(&1000i32.to_le_bytes());
        // border_fill_id at byte 68
        data[68..70].copy_from_slice(&5u16.to_le_bytes());
        // strike_color at byte 70
        data[70..74].copy_from_slice(&0xFF_0000u32.to_le_bytes());
        let cs = Hwp5RawCharShape::parse(&data).unwrap();
        assert_eq!(cs.border_fill_id, Some(5));
        assert_eq!(cs.strike_color, Some(0xFF_0000));
    }

    #[test]
    fn parse_char_shape_too_short() {
        let data = vec![0u8; 40];
        assert!(matches!(
            Hwp5RawCharShape::parse(&data).unwrap_err(),
            Hwp5Error::RecordParse { .. }
        ));
    }

    fn char_shape_with_property(property: u32) -> Hwp5RawCharShape {
        let mut data = vec![0u8; 68];
        data[46..50].copy_from_slice(&property.to_le_bytes());
        Hwp5RawCharShape::parse(&data).unwrap()
    }

    // Shape 15 denotes no visible strike even when the raw presence field is set.
    // 이것을 실패시키는 것: `15 => None` 갈래 삭제 · 모양 15에서 has_strikeout을 거짓으로 변경.
    // presence 1..=7 각각 무시 · 모양 마스크에 kerning 비트 또는 bit 31 포함.
    #[test]
    fn strikeout_shape_3d_reads_as_none_with_presence_set() {
        for presence in 1..=7 {
            let raw = char_shape_with_property((presence << 18) | (15 << 26));
            assert_eq!(raw.strikeout_shape(), StrikeoutShape::None, "presence {presence}");
            assert!(raw.has_strikeout(), "presence {presence}");
            assert_eq!(raw.strike_shape_raw(), 15, "presence {presence}");
        }
        let raw = char_shape_with_property((1 << 18) | (15 << 26) | (1 << 30));
        assert_eq!(raw.strikeout_shape(), StrikeoutShape::None);
        let raw = char_shape_with_property((1 << 18) | (15 << 26) | (1 << 31));
        assert_eq!(raw.strikeout_shape(), StrikeoutShape::None);
        let raw = char_shape_with_property((1 << 18) | (15 << 26) | (1 << 30) | (1 << 31));
        assert_eq!(raw.strikeout_shape(), StrikeoutShape::None);
    }

    // Keep the other line families, the unconfirmed fallback, and the presence gate.
    // 이것을 실패시키는 것: fallback을 None으로 변경 · `15`를 `12..=15`로 확대 ·
    // raw가 0이 아니면 모두 None으로 변경 · `15 => None`을 `7 => None`으로 변경.
    // raw 0..=11 각 갈래를 None으로 변경 · presence 검사 삭제 · 모양 마스크에 kerning 비트 또는 bit 31 포함.
    #[test]
    fn strikeout_shape_keeps_every_other_raw_value() {
        for (raw, expected) in [
            (0, StrikeoutShape::Solid),
            (1, StrikeoutShape::Dash),
            (2, StrikeoutShape::Dot),
            (3, StrikeoutShape::DashDot),
            (4, StrikeoutShape::DashDotDot),
            (5, StrikeoutShape::LongDash),
            (6, StrikeoutShape::Circle),
            (7, StrikeoutShape::DoubleSlim),
            (8, StrikeoutShape::SlimThick),
            (9, StrikeoutShape::ThickSlim),
            (10, StrikeoutShape::ThickSlimThick),
            (11, StrikeoutShape::Wave),
            (12, StrikeoutShape::Solid),
            (13, StrikeoutShape::Solid),
            (14, StrikeoutShape::Solid),
        ] {
            let shape = char_shape_with_property((1 << 18) | (raw << 26));
            assert_eq!(shape.strikeout_shape(), expected, "raw {raw}");
        }
        for raw in [0, 7, 15] {
            let shape = char_shape_with_property(raw << 26);
            assert_eq!(shape.strikeout_shape(), StrikeoutShape::None, "no presence, raw {raw}");
        }
        let raw = char_shape_with_property((1 << 18) | (7 << 26) | (1 << 30));
        assert_eq!(raw.strikeout_shape(), StrikeoutShape::DoubleSlim);
        let raw = char_shape_with_property((1 << 18) | (7 << 26) | (1 << 31));
        assert_eq!(raw.strikeout_shape(), StrikeoutShape::DoubleSlim);
        let raw = char_shape_with_property((1 << 18) | (7 << 26) | (1 << 30) | (1 << 31));
        assert_eq!(raw.strikeout_shape(), StrikeoutShape::DoubleSlim);
    }

    #[test]
    fn parse_para_shape_base() {
        let mut data = vec![0u8; 42];
        // property1: alignment=center (1 << 2)
        data[0..4].copy_from_slice(&(1u32 << 2).to_le_bytes());
        // left_margin = 500
        data[4..8].copy_from_slice(&500i32.to_le_bytes());
        let ps = Hwp5RawParaShape::parse(&data).unwrap();
        assert_eq!(ps.property1 >> 2 & 0x7, 1); // center
        assert_eq!(ps.left_margin, 500);
        assert!(ps.property2.is_none());
    }

    /// `property2` bits 0-1 only; bits 2-3 (reserved) and above are not part
    /// of the value, and a record without `property2` reads as 0.
    ///
    /// 이것을 실패시키는 것: `>> 2` 로 읽기(`0x8` → 2) · `& 1` 로 읽기
    /// (`0x3` → 1) · 비트 무시(`0x1` → 0) · `property2` 없음에서 패닉.
    #[test]
    fn line_wrap_raw_reads_property2_bits_0_and_1() {
        let mut data = vec![0u8; 46];
        for (property2, expected) in [(0x1u32, 1), (0x0, 0), (0x8, 0), (0x3, 3), (0x31, 1)] {
            data[42..46].copy_from_slice(&property2.to_le_bytes());
            let ps = Hwp5RawParaShape::parse(&data).unwrap();
            assert_eq!(ps.line_wrap_raw(), expected, "property2 {property2:#x}");
        }
        let old = Hwp5RawParaShape::parse(&[0u8; 42]).unwrap();
        assert_eq!(old.line_wrap_raw(), 0);
    }

    #[test]
    fn parse_para_shape_extended() {
        let mut data = vec![0u8; 54];
        // property2 at byte 42
        data[42..46].copy_from_slice(&0xABu32.to_le_bytes());
        // property3 at byte 46
        data[46..50].copy_from_slice(&0xCDu32.to_le_bytes());
        // line_spacing2 at byte 50
        data[50..54].copy_from_slice(&160u32.to_le_bytes());
        let ps = Hwp5RawParaShape::parse(&data).unwrap();
        assert_eq!(ps.property2, Some(0xAB));
        assert_eq!(ps.property3, Some(0xCD));
        assert_eq!(ps.line_spacing2, Some(160));
    }

    #[test]
    fn parse_para_shape_too_short() {
        let data = vec![0u8; 20];
        assert!(matches!(
            Hwp5RawParaShape::parse(&data).unwrap_err(),
            Hwp5Error::RecordParse { .. }
        ));
    }

    #[test]
    fn parse_tab_def_with_two_stops() {
        let mut data = Vec::new();
        data.extend_from_slice(&0b11u32.to_le_bytes());
        data.extend_from_slice(&2i32.to_le_bytes());
        data.extend_from_slice(&4000u32.to_le_bytes());
        data.push(0);
        data.push(3);
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&8000u32.to_le_bytes());
        data.push(3);
        data.push(0);
        data.extend_from_slice(&0u16.to_le_bytes());

        let tab_def = Hwp5RawTabDef::parse(&data).unwrap();
        assert!(tab_def.auto_tab_left());
        assert!(tab_def.auto_tab_right());
        assert_eq!(tab_def.tab_stops.len(), 2);
        assert_eq!(tab_def.tab_stops[0].position, 4000);
        assert_eq!(tab_def.tab_stops[0].tab_type, 0);
        assert_eq!(tab_def.tab_stops[0].fill_type, 3);
        assert_eq!(tab_def.tab_stops[1].position, 8000);
        assert_eq!(tab_def.tab_stops[1].tab_type, 3);
        assert_eq!(tab_def.tab_stops[1].fill_type, 0);
    }

    #[test]
    fn reject_tab_def_with_negative_count() {
        let mut data = Vec::new();
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&(-1i32).to_le_bytes());

        let err = Hwp5RawTabDef::parse(&data).unwrap_err();
        assert!(matches!(err, Hwp5Error::RecordParse { .. }));
    }

    #[test]
    fn reject_tab_def_with_trailing_bytes() {
        let mut data = Vec::new();
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&1i32.to_le_bytes());
        data.extend_from_slice(&4000u32.to_le_bytes());
        data.push(0);
        data.push(3);
        data.extend_from_slice(&0u16.to_le_bytes());
        data.push(0xAA);

        let err = Hwp5RawTabDef::parse(&data).unwrap_err();
        assert!(matches!(err, Hwp5Error::RecordParse { .. }));
    }

    #[test]
    fn parse_style() {
        let mut data = Vec::new();
        let name = "본문";
        let name_u16: Vec<u16> = name.encode_utf16().collect();
        data.extend_from_slice(&(name_u16.len() as u16).to_le_bytes());
        for &ch in &name_u16 {
            data.extend_from_slice(&ch.to_le_bytes());
        }
        let eng = "Body";
        let eng_u16: Vec<u16> = eng.encode_utf16().collect();
        data.extend_from_slice(&(eng_u16.len() as u16).to_le_bytes());
        for &ch in &eng_u16 {
            data.extend_from_slice(&ch.to_le_bytes());
        }
        data.push(0); // kind = paragraph
        data.push(1); // next_style_id
        data.extend_from_slice(&0x0412i16.to_le_bytes()); // lang_id (Korean)
        data.extend_from_slice(&0u16.to_le_bytes()); // para_shape_id
        data.extend_from_slice(&0u16.to_le_bytes()); // char_shape_id
        data.extend_from_slice(&1u16.to_le_bytes()); // lock_form
        let style = Hwp5RawStyle::parse(&data).unwrap();
        assert_eq!(style.name, "본문");
        assert_eq!(style.english_name, "Body");
        assert_eq!(style.kind, 0);
        assert_eq!(style.next_style_id, 1);
        assert_eq!(style.lang_id, 0x0412);
        assert_eq!(style.para_shape_id, 0);
        assert_eq!(style.char_shape_id, 0);
        assert_eq!(style.lock_form, 1);
    }

    #[test]
    fn bullet_base_and_optional_wchar_lengths() {
        let full = make_bullet_def_bytes_full(false, 0x2611, 0x08);
        // 이것을 실패시키는 것: 23바이트 기본형 거부 또는 체크 글리프 합성.
        let base = Hwp5RawBulletDef::parse(&full[..23]).unwrap();
        assert_eq!(base.bullet_char, "●");
        assert_eq!(base.check_bullet_char, None);
        assert!(!base.paragraph_head.checkable);
        // 이것을 실패시키는 것: 24바이트 잘린 WCHAR 허용 또는 기본형보다 짧은 입력 허용.
        for len in (0..23).filter(|len| *len != 14).chain([24]) {
            assert!(Hwp5RawBulletDef::parse(&full[..len]).is_err(), "length {len}");
        }
        // 이것을 실패시키는 것: 체크 WCHAR offset 변경 또는 25바이트 초과 입력 거부.
        for extra in [vec![], vec![0x12, 0x34, 0x56]] {
            let mut bytes = full.clone();
            bytes.extend(extra);
            let bullet = Hwp5RawBulletDef::parse(&bytes).unwrap();
            assert_eq!(bullet.check_bullet_char.as_deref(), Some("☑"));
        }
    }

    #[test]
    fn parse_bullet_def_zero_checked_char_becomes_none() {
        let bullet = Hwp5RawBulletDef::parse(&make_bullet_def_bytes_with_checked_char(false, 0))
            .expect("bullet parse should succeed");
        assert_eq!(bullet.bullet_char, "●");
        assert_eq!(bullet.check_bullet_char, None);
        assert!(!bullet.paragraph_head.checkable);
    }

    #[test]
    fn parse_bullet_def_nonzero_checked_char_is_preserved() {
        let bullet =
            Hwp5RawBulletDef::parse(&make_bullet_def_bytes_with_checked_char(false, 0x2611))
                .expect("bullet parse should succeed");
        assert_eq!(bullet.check_bullet_char.as_deref(), Some("☑"));
    }

    #[test]
    fn parse_bullet_def_checked_char_preserved_when_image_flag_set() {
        // Regression: the image-bullet block is a fixed 5 bytes regardless of
        // the image flag, so the check glyph must still be read at offset 23.
        let bullet =
            Hwp5RawBulletDef::parse(&make_bullet_def_bytes_with_checked_char(true, 0x2611))
                .expect("bullet parse should succeed");
        assert!(bullet.use_image);
        assert_eq!(bullet.check_bullet_char.as_deref(), Some("☑"));
    }

    #[test]
    fn parse_bullet_def_checkable_bit_is_decoded() {
        // Bit 5 of the paragraph-head attribute is the checkable flag.
        // Attribute 0x28 = bit 3 (auto-indent) + bit 5 (checkable), matching
        // real `sample-checkable-bullet-*.hwp` records.
        let checkable = Hwp5RawBulletDef::parse(&make_bullet_def_bytes_full(false, 0x2611, 0x28))
            .expect("bullet parse should succeed");
        assert!(checkable.paragraph_head.checkable);
        assert_eq!(checkable.check_bullet_char.as_deref(), Some("☑"));

        // Attribute 0x08 = bit 3 only (auto-indent), bit 5 clear → not
        // checkable, matching the plain-bullet wire layout.
        let plain = Hwp5RawBulletDef::parse(&make_bullet_def_bytes_full(false, 0x20, 0x08))
            .expect("bullet parse should succeed");
        assert!(!plain.paragraph_head.checkable);
    }

    #[test]
    fn parse_bullet_def_rejects_record_shorter_than_base() {
        // A 20-byte record does not contain the complete image block.
        let mut short = make_bullet_def_bytes_with_checked_char(false, 0x2611);
        short.truncate(20);
        assert!(Hwp5RawBulletDef::parse(&short).is_err());
    }

    #[test]
    fn numbering_num_format_covers_full_ks_x_6101_enum() {
        // The 5-bit numbering code lives in bits 5-9 of the attribute word.
        let attr = |code: u32| code << 5;
        // Codes 0-10 are verified 1:1 against native HWPX
        // (Hancom-saved numbering). Codes 6/11/12/13/14 are the fix:
        // 6 was missing, 11 was the invalid string "HANJA_DIGIT", and
        // 12/13/14 were silently collapsing to DIGIT.
        assert_eq!(numbering_attr_num_format(attr(0)), "DIGIT");
        assert_eq!(numbering_attr_num_format(attr(1)), "CIRCLED_DIGIT");
        assert_eq!(numbering_attr_num_format(attr(2)), "ROMAN_CAPITAL");
        assert_eq!(numbering_attr_num_format(attr(3)), "ROMAN_SMALL");
        assert_eq!(numbering_attr_num_format(attr(4)), "LATIN_CAPITAL");
        assert_eq!(numbering_attr_num_format(attr(5)), "LATIN_SMALL");
        assert_eq!(numbering_attr_num_format(attr(6)), "CIRCLED_LATIN_CAPTION");
        assert_eq!(numbering_attr_num_format(attr(7)), "CIRCLED_LATIN_SMALL");
        assert_eq!(numbering_attr_num_format(attr(8)), "HANGUL_SYLLABLE");
        assert_eq!(numbering_attr_num_format(attr(9)), "CIRCLED_HANGUL_SYLLABLE");
        assert_eq!(numbering_attr_num_format(attr(10)), "HANGUL_JAMO");
        assert_eq!(numbering_attr_num_format(attr(11)), "CIRCLED_HANGUL_JAMO");
        assert_eq!(numbering_attr_num_format(attr(12)), "HANGUL_PHONETIC");
        assert_eq!(numbering_attr_num_format(attr(13)), "IDEOGRAPH");
        assert_eq!(numbering_attr_num_format(attr(14)), "CIRCLED_IDEOGRAPH");
        // 11 must no longer emit the invalid OWPML string "HANJA_DIGIT".
        assert_ne!(numbering_attr_num_format(attr(11)), "HANJA_DIGIT");
        // Out-of-range codes still fall back to DIGIT.
        assert_eq!(numbering_attr_num_format(attr(15)), "DIGIT");
    }
}
