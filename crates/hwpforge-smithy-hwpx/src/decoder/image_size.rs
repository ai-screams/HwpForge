//! Pixel size of an embedded image, read from its header.
//!
//! A group picture whose `<hp:imgDim>` is missing or zero is judged for
//! cropping against its image's own size (pixels × 75 HWPUNIT, 96 dpi);
//! this reads that size from PNG, JPEG, GIF and BMP headers. Any other
//! format, or a header that does not parse, gives `None`.

use hwpforge_core::image::{ImageFormat, ImageStore};
use std::collections::HashMap;

/// 시험용 그림 크기 표 래퍼.
#[cfg(test)]
pub(crate) fn pixel_sizes_by_reference(store: &ImageStore) -> HashMap<String, (u32, u32)> {
    ImageIndex::new(store).pixel_sizes()
}

/// Index of package image names and extensionless names to one stored name,
/// using the crate's one image rule
/// ([`resolve_image_key`](crate::style_lookup_bridge::resolve_image_key)):
/// an exact name first, else a unique stem. Ambiguous stems have no mapping.
///
/// Building the name/stem index takes expected linear work in the number of
/// stored images. Each `resolve` call removes at most one `BinData/` prefix
/// and performs one hash lookup, with expected constant lookup cost.
///
/// `pixel_sizes` additionally reads each resolved image's header once and
/// retrieves its bytes from the tree-backed store: O(N log N) store work,
/// plus header parsing. The work counter detects repeated full-store scans;
/// it does not count tree comparisons or header bytes.
/// 이것을 실패시키는 것: 참조마다 저장소 훑기(`sizes_stay_linear`), 해석 규칙
/// 어긋남(`references_resolve_by_the_image_rule`).
pub(crate) struct ImageIndex<'s> {
    store: &'s ImageStore,
    references: HashMap<&'s str, Option<&'s str>>,
}

impl<'s> ImageIndex<'s> {
    pub(crate) fn new(store: &'s ImageStore) -> Self {
        let mut references = HashMap::new();
        for (key, _) in store.iter() {
            crate::work::tick();
            if let Some((stem, _)) = key.rsplit_once('.') {
                references.entry(stem).and_modify(|only| *only = None).or_insert(Some(key));
            }
        }
        // 정확 이름은 다른 이미지의 줄기와 같아도 우선한다.
        for (key, _) in store.iter() {
            references.insert(key, Some(key));
        }
        Self { store, references }
    }

    pub(crate) fn resolve(&self, key: &str) -> Option<&'s str> {
        crate::work::tick();
        let stripped = key.strip_prefix("BinData/").unwrap_or(key);
        self.references.get(stripped).copied().flatten()
    }

    /// Pixel sizes of the package's images, keyed by every reference that
    /// resolves to one: each stored name (`logo.png`) and each name without its
    /// extension (`image1`, Hancom's form), resolved by the crate's one image
    /// rule ([`resolve_image_key`](crate::style_lookup_bridge::resolve_image_key):
    /// an exact name first, else a stem only one image has). A reference is
    /// given the size of the image it resolves to and no other; when that
    /// image's header cannot be read, or the reference resolves to none, it
    /// gets no size.
    pub(crate) fn pixel_sizes(&self) -> HashMap<String, (u32, u32)> {
        let mut sizes: HashMap<&str, Option<(u32, u32)>> = HashMap::new();
        let mut out = HashMap::new();
        for (key, _) in self.store.iter() {
            let stem = key.rsplit_once('.').map(|(stem, _)| stem);
            for reference in std::iter::once(key).chain(stem) {
                let Some(resolved) = self.resolve(reference) else { continue };
                let size = *sizes
                    .entry(resolved)
                    .or_insert_with(|| self.store.get(resolved).and_then(pixel_size));
                if let Some(size) = size {
                    out.insert(reference.to_string(), size);
                }
            }
        }
        out
    }
}

/// Core 가 사용하는 그림 키.
pub(crate) fn image_core_key(reference: &str) -> String {
    format!("BinData/{reference}")
}

/// `(width, height)` in pixels, or `None` when the header cannot be read.
pub(crate) fn pixel_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let be32 =
        |at: usize| bytes.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let le16 =
        |at: usize| bytes.get(at..at + 2).map(|b| u32::from(u16::from_le_bytes([b[0], b[1]])));
    let le32 =
        |at: usize| bytes.get(at..at + 4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let size = match ImageFormat::sniff(bytes)? {
        // IHDR is always the first chunk: width and height at 16 and 20.
        ImageFormat::Png => (be32(16)?, be32(20)?),
        ImageFormat::Gif => (le16(6)?, le16(8)?),
        ImageFormat::Bmp => match le32(14)? {
            // BITMAPCOREHEADER: 16-bit width and height.
            12 => (le16(18)?, le16(20)?),
            // BITMAPINFOHEADER and later: 32-bit, height negative = top-down.
            _ => (u32::try_from(le32(18)?).ok()?, le32(22)?.unsigned_abs()),
        },
        ImageFormat::Jpeg => jpeg_size(bytes)?,
        _ => return None,
    };
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// The frame size from the first start-of-frame marker of a JPEG.
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        // Markers may be padded with any number of 0xFF bytes.
        while *bytes.get(at)? == 0xFF && *bytes.get(at + 1)? == 0xFF {
            at += 1;
        }
        if *bytes.get(at)? != 0xFF {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        let len = usize::from(u16::from_be_bytes([*bytes.get(at + 2)?, *bytes.get(at + 3)?]));
        // SOF0–SOF15 except DHT (C4), JPG (C8) and DAC (CC).
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let h = u16::from_be_bytes([*bytes.get(at + 5)?, *bytes.get(at + 6)?]);
            let w = u16::from_be_bytes([*bytes.get(at + 7)?, *bytes.get(at + 8)?]);
            return Some((u32::from(w), u32::from(h)));
        }
        if len < 2 {
            return None;
        }
        at += 2 + len;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(64) })]

        // 이것을 실패시키는 것: 모호한 줄기의 첫 이름 반환, 접두사 두 번 제거, 정확 이름 우선 제거.
        #[test]
        fn index_answers_as_the_crate_image_resolver(
            names in prop::collection::vec("[ab]{1,3}(\\.[ab]{1,2})?", 0..32),
        ) {
            let mut store = ImageStore::new();
            for name in names.iter().map(String::as_str).chain(["a", "a.png", "b.png", "b.jpg"]) {
                store.insert(name, png(1, 1));
            }
            let index = ImageIndex::new(&store);
            for name in store.iter().map(|(key, _)| key).chain(["missing", "BinData/a"]) {
                for name in std::iter::once(name).chain(name.rsplit_once('.').map(|(stem, _)| stem)) {
                    for prefix in ["", "BinData/", "BinData/BinData/"] {
                        let key = format!("{prefix}{name}");
                        prop_assert_eq!(index.resolve(&key), crate::style_lookup_bridge::resolve_image_key(&store, &key));
                    }
                }
            }
            prop_assert_eq!(image_core_key("a"), "BinData/a");
        }
    }

    // 이것을 실패시키는 것: 조회마다 resolve_image_key 로 저장소를 훑기.
    #[test]
    fn index_lookups_stay_linear() {
        for n in [1000, 2000] {
            let mut store = ImageStore::new();
            for i in 0..n {
                store.insert(format!("image{i}.png"), png(1, 1));
            }
            crate::work::WORK.with(|w| w.set(0));
            let index = ImageIndex::new(&store);
            for i in 0..n {
                assert_eq!(index.resolve(&format!("missing{i}")), None);
            }
            let work = crate::work::WORK.with(std::cell::Cell::get);
            assert!(work <= 2 * n, "{work} work units for {n} images and lookups");
        }
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&w.to_be_bytes());
        b.extend_from_slice(&h.to_be_bytes());
        b
    }

    /// The index gives each reference what `resolve_image_key` gives it:
    /// the exact name, a unique stem, nothing for a shared stem.
    #[test]
    fn references_resolve_by_the_image_rule() {
        let mut store = hwpforge_core::image::ImageStore::new();
        store.insert("a.png", png(1, 2));
        store.insert("a.jpg", png(3, 4));
        store.insert("b.png", png(5, 6));
        store.insert("c", png(7, 8));
        store.insert("c.png", png(9, 10));
        let sizes = pixel_sizes_by_reference(&store);
        let mut keys: Vec<&String> = sizes.keys().collect();
        keys.sort();
        assert_eq!(keys, ["a.jpg", "a.png", "b", "b.png", "c", "c.png"]);
        for key in keys {
            let resolved = crate::style_lookup_bridge::resolve_image_key(&store, key).unwrap();
            assert_eq!(sizes[key], pixel_size(store.get(resolved).unwrap()).unwrap(), "{key}");
        }
    }

    /// Constant work per image.
    #[test]
    fn sizes_stay_linear() {
        const N: usize = 2000;
        let mut store = hwpforge_core::image::ImageStore::new();
        for i in 0..N {
            store.insert(format!("image{i}.png"), png(1, 1));
        }
        crate::work::WORK.with(|w| w.set(0));
        assert_eq!(pixel_sizes_by_reference(&store).len(), 2 * N);
        let work = crate::work::WORK.with(std::cell::Cell::get);
        assert!(work <= 3 * N, "{work} work units for {N} images");
    }

    /// 이것을 실패시키는 것: 각 형식의 너비·높이 위치를 바꾸는 변이(형식마다 따로).
    #[test]
    fn reads_png_gif_bmp_and_jpeg_sizes() {
        assert_eq!(pixel_size(&png(94, 33)), Some((94, 33)));
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&[0x5e, 0x00, 0x21, 0x00]);
        assert_eq!(pixel_size(&gif), Some((94, 33)));
        // BITMAPINFOHEADER, top-down (negative height).
        let mut bmp = b"BM".to_vec();
        bmp.extend_from_slice(&[0u8; 8]);
        bmp.extend_from_slice(&54u32.to_le_bytes());
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&94i32.to_le_bytes());
        bmp.extend_from_slice(&(-33i32).to_le_bytes());
        bmp.resize(54, 0);
        assert_eq!(pixel_size(&bmp), Some((94, 33)));
        // SOI, an APP0 segment, then SOF0 (padded marker).
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xFF, 0xC0];
        jpg.extend_from_slice(&[0x00, 0x11, 0x08, 0x00, 0x21, 0x00, 0x5e]);
        assert_eq!(pixel_size(&jpg), Some((94, 33)));
    }

    /// 이것을 실패시키는 것: 0 크기 거르기 삭제 / 잘린 헤더에서 패닉.
    #[test]
    fn unreadable_headers_give_none() {
        assert_eq!(pixel_size(&png(0, 33)), None);
        assert_eq!(pixel_size(&png(94, 33)[..20]), None);
        assert_eq!(pixel_size(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00]), None);
        assert_eq!(pixel_size(&[0xD7, 0xCD, 0xC6, 0x9A, 0, 0]), None);
        assert_eq!(pixel_size(b"not an image"), None);
    }

    /// A reference with its extension (`logo.png`) and Hancom's form without
    /// it (`image1`) both find their image; a stem two images share finds
    /// neither.
    ///
    /// 이것을 실패시키는 것: 전체 이름 등록 삭제(`logo.png` 못 찾음) / 줄기 등록 삭제
    /// (`image1` 못 찾음) / 줄기 중복 검사 삭제(`dup` 이 한쪽 크기를 얻음).
    #[test]
    fn sizes_are_found_by_either_reference_form() {
        let mut store = hwpforge_core::image::ImageStore::new();
        store.insert("logo.png", png(94, 33));
        store.insert("image1.png", png(300, 200));
        store.insert("dup.png", png(1, 1));
        store.insert("dup.gif", {
            let mut g = b"GIF89a".to_vec();
            g.extend_from_slice(&[2, 0, 2, 0]);
            g
        });
        let map = pixel_sizes_by_reference(&store);
        assert_eq!(map.get("logo.png"), Some(&(94, 33)));
        assert_eq!(map.get("image1"), Some(&(300, 200)));
        assert_eq!(map.get("dup"), None);
        assert_eq!(map.get("dup.gif"), Some(&(2, 2)));
    }

    /// A reference gets the size of the image the crate's resolver picks and
    /// no other: a stem shared with an image whose header cannot be read
    /// (`dup.png` + `dup.wmf`) is ambiguous as the resolver says, and an
    /// exact name whose own header cannot be read (`logo.wmf`) does not take
    /// the size of another image whose stem it is (`logo.wmf.png`).
    ///
    /// 이것을 실패시키는 것: 크기를 못 읽는 자산을 후보에서 미리 빼는 것(`dup` 이 PNG
    /// 크기를 얻는다) / 해석된 자산 대신 후보 이름이 가리키는 아무 자산의 크기를 쓰는 것
    /// (`logo.wmf` 가 `logo.wmf.png` 크기를 얻는다).
    #[test]
    fn sizes_follow_the_crate_image_resolver() {
        let wmf = vec![0xD7, 0xCD, 0xC6, 0x9A, 0, 0];
        let mut store = hwpforge_core::image::ImageStore::new();
        store.insert("dup.png", png(10, 10));
        store.insert("dup.wmf", wmf.clone());
        store.insert("logo.wmf", wmf);
        store.insert("logo.wmf.png", png(20, 20));
        let map = pixel_sizes_by_reference(&store);
        assert_eq!(map.get("dup"), None);
        assert_eq!(map.get("logo.wmf"), None);
        assert_eq!(map.get("dup.png"), Some(&(10, 10)));
        assert_eq!(map.get("logo.wmf.png"), Some(&(20, 20)));
    }
}
