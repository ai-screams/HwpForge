//! Inline pictures use their owning drawing's geometry and source-part relationships.
use super::{attribute, Location};
use crate::{
    error::Result,
    format::{structural_length, StructuralDimension},
    package::{image_mime_matches, DocxPackage, Relationship, SelectionFailure, Target},
    warning::{record, Kind},
    xml::{Element, NamespaceId, A_NS, PIC_NS, R_NS, WP_NS},
    DocxError, DocxWarning,
};
use hwpforge_core::image::{Image, ImageFormat, ImageStore};
use hwpforge_foundation::HwpUnit;
use std::collections::HashMap;

pub(super) type Loader<'a> =
    dyn FnMut(&Drawing, &str, &mut Vec<DocxWarning>) -> Result<Option<Image>> + 'a;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Drawing,
    Inline,
    Graphic,
    Data,
    Picture,
    Fill,
    Blip,
    Transform,
    Shape,
    Other,
    NonVisual,
    Extensions,
    Extension,
    ExtensionValue,
    Metadata,
}

pub(super) struct Drawing {
    pub(super) location: Location,
    stack: Vec<Role>,
    counts: [usize; 6],
    unsupported: bool,
    dimensions: Option<(Option<HwpUnit>, Option<HwpUnit>)>,
    raw_dimensions: (Option<i128>, Option<i128>),
    embed: Option<String>,
    effects: bool,
    hyperlink: bool,
    description: bool,
}
impl Drawing {
    pub(super) fn new(location: Location) -> Self {
        Self {
            location,
            stack: vec![Role::Drawing],
            counts: [0; 6],
            unsupported: false,
            dimensions: None,
            raw_dimensions: (None, None),
            embed: None,
            effects: false,
            hyperlink: false,
            description: false,
        }
    }
    pub(super) fn start(&mut self, e: &Element, part: &str) -> Result<()> {
        use Role::*;
        let parent = *self.stack.last().unwrap();
        let mut role = match (parent, e.namespace_id, e.name.as_str()) {
            (Drawing, ns, "inline") if ns == WP_NS.0 => {
                self.counts[0] += 1;
                Inline
            }
            (Inline, ns, "extent") if ns == WP_NS.0 => {
                self.counts[1] += 1;
                let (raw_width, width) = dimension(e.attribute("cx"), part, &self.location)?;
                let (raw_height, height) = dimension(e.attribute("cy"), part, &self.location)?;
                self.dimensions = Some((width, height));
                self.raw_dimensions = (raw_width, raw_height);
                Other
            }
            (Inline, ns, "graphic") if ns == A_NS.0 => {
                self.counts[2] += 1;
                Graphic
            }
            (Graphic, ns, "graphicData") if ns == A_NS.0 => {
                self.counts[3] += 1;
                self.unsupported |= e.attribute("uri") != Some(PIC_NS.1);
                Data
            }
            (Data, ns, "pic") if ns == PIC_NS.0 => {
                self.counts[4] += 1;
                Picture
            }
            (Picture, ns, "blipFill") if ns == PIC_NS.0 => Fill,
            (Fill, ns, "blip") if ns == A_NS.0 => {
                self.counts[5] += 1;
                self.embed = attribute(e, R_NS.0, "embed").map(str::to_owned);
                self.unsupported |= attribute(e, R_NS.0, "link").is_some();
                Blip
            }
            (Picture, ns, "spPr") if ns == PIC_NS.0 => Shape,
            (Shape, ns, "xfrm") if ns == A_NS.0 => Transform,
            _ => {
                if parent == Drawing {
                    self.unsupported = true;
                }
                Other
            }
        };
        if (e.namespace_id == WP_NS.0 && e.name == "docPr")
            || (e.namespace_id == PIC_NS.0 && e.name == "cNvPr")
        {
            self.description |= ["descr", "title"]
                .iter()
                .any(|name| e.attribute(name).is_some_and(|value| !value.trim().is_empty()));
        }
        self.effects |= !self.neutral(e, &mut role, parent);
        self.hyperlink |= role != Metadata
            && e.namespace_id == A_NS.0
            && matches!(e.name.as_str(), "hlinkClick" | "hlinkHover");
        self.stack.push(role);
        Ok(())
    }
    fn neutral(&self, e: &Element, role: &mut Role, parent: Role) -> bool {
        // Extension semantics depend on their owner; rendering payloads are not metadata.
        use Role::*;
        match (parent, e.namespace_id, e.name.as_str()) {
            (Metadata, _, _) => {
                *role = Metadata;
                return true;
            }
            (Extensions, ns, "ext") if ns == A_NS.0 => {
                *role = Extension;
                return e.attribute("uri") == Some("{28A0092B-C50C-407E-A947-70E740481C1C}")
                    && e.attributes.len() == 1;
            }
            (Extension, _, "useLocalDpi")
                if e.namespace.as_ref()
                    == "http://schemas.microsoft.com/office/drawing/2010/main" =>
            {
                *role = ExtensionValue;
                return e
                    .attributes
                    .iter()
                    .all(|(ns, name, _)| *ns == NamespaceId::NONE && name == "val");
            }
            (Extensions | Extension | ExtensionValue, _, _) => return false,
            (_, ns, "graphicFrameLocks" | "picLocks") if ns == A_NS.0 => {
                *role = Metadata;
                return true;
            }
            (Inline, ns, "docPr" | "cNvGraphicFramePr") if ns == WP_NS.0 => {
                *role = NonVisual;
            }
            (_, ns, "cNvPr" | "cNvPicPr") if ns == PIC_NS.0 => {
                *role = NonVisual;
            }
            (NonVisual, ns, "extLst") if ns == A_NS.0 => {
                *role = Metadata;
                return true;
            }
            (Blip | Fill | Shape, ns, "extLst") if ns == A_NS.0 => {
                *role = Extensions;
                return e.attributes.is_empty();
            }
            _ => {}
        }
        let known = match e.namespace_id {
            ns if ns == WP_NS.0 => matches!(
                e.name.as_str(),
                "inline" | "extent" | "docPr" | "cNvGraphicFramePr" | "effectExtent"
            ),
            ns if ns == PIC_NS.0 => matches!(
                e.name.as_str(),
                "pic" | "nvPicPr" | "cNvPr" | "cNvPicPr" | "blipFill" | "spPr"
            ),
            ns if ns == A_NS.0 => matches!(
                e.name.as_str(),
                "graphic"
                    | "graphicData"
                    | "blip"
                    | "stretch"
                    | "fillRect"
                    | "xfrm"
                    | "off"
                    | "ext"
                    | "prstGeom"
                    | "avLst"
                    | "srcRect"
            ),
            _ => false,
        };
        known
            && e.attributes.iter().all(|(ns, name, value)| {
                if *ns == R_NS.0 {
                    return *role == Role::Blip && matches!(name.as_str(), "embed" | "link");
                }
                if *ns != NamespaceId::NONE {
                    return ![NamespaceId::XML, WP_NS.0, A_NS.0, PIC_NS.0].contains(ns)
                        && (name == "id" || name.ends_with("Id"));
                }
                match (e.name.as_str(), name.as_str()) {
                    ("docPr" | "cNvPr", "id" | "name" | "descr" | "title")
                    | ("graphicData", "uri") => true,
                    ("extent", "cx" | "cy") => true,
                    ("ext", "cx") if parent == Role::Transform => {
                        integer(Some(value)) == self.raw_dimensions.0
                    }
                    ("ext", "cy") if parent == Role::Transform => {
                        integer(Some(value)) == self.raw_dimensions.1
                    }
                    ("prstGeom", "prst") => value == "rect",
                    ("xfrm", "flipH" | "flipV") => {
                        matches!(value.as_str(), "0" | "false" | "off")
                    }
                    ("inline", "distT" | "distB" | "distL" | "distR")
                    | ("effectExtent" | "srcRect" | "fillRect", "l" | "t" | "r" | "b")
                    | ("xfrm", "rot")
                    | ("off", "x" | "y") => integer(Some(value)) == Some(0),
                    _ => false,
                }
            })
    }
    pub(super) fn end(&mut self) {
        self.stack.pop();
    }
}
fn integer(value: Option<&str>) -> Option<i128> {
    crate::format::units::integer(value?).ok()
}
fn dimension(
    value: Option<&str>,
    part: &str,
    at: &Location,
) -> Result<(Option<i128>, Option<HwpUnit>)> {
    let Some(value) = value else { return Ok((None, None)) };
    let value = crate::format::units::numeric(value);
    let digits = value.strip_prefix('+').unwrap_or(value);
    if !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && integer(Some(value)).is_none()
    {
        return Err(DocxError::invalid(part, at, "image dimension exceeds numeric range"));
    }
    let Some(number) = integer(Some(value)).filter(|n| *n > 0) else {
        return Ok((None, None));
    };
    let converted = structural_length(&format!("{number}EMU"), StructuralDimension::Margin)
        .map_err(|reason| DocxError::invalid(part, at, reason))?;
    Ok((
        Some(number),
        (converted > 0).then(|| HwpUnit::new(converted).expect("validated structural length")),
    ))
}
#[derive(Clone)]
enum Asset {
    Stored(String, ImageFormat, bool),
    Omitted(Kind, &'static str),
}
#[derive(Default)]
pub(super) struct Images {
    cache: HashMap<usize, Asset>,
    pub(super) store: ImageStore,
}
impl Images {
    pub(super) fn load(
        &mut self,
        drawing: &Drawing,
        source: &str,
        relationships: &HashMap<String, Relationship>,
        package: &mut DocxPackage<'_>,
        warnings: &mut Vec<DocxWarning>,
    ) -> Result<Option<Image>> {
        let warn = |warnings: &mut Vec<DocxWarning>, kind, loss, action| {
            record(warnings, kind, loss, action, || {
                (
                    Some(source),
                    Some(drawing.location.to_string()),
                    "Inline picture could not preserve all source semantics",
                )
            })
        };
        if drawing.unsupported || !matches!(drawing.counts, [1, 0..=1, 1, 1, 1, 1]) {
            warn(warnings, Kind::ContentOmitted, "image_shape", "omit")?;
            return Ok(None);
        }
        let Some((Some(width), Some(height))) = drawing.dimensions else {
            warn(warnings, Kind::ContentLost, "image_size", "omit")?;
            return Ok(None);
        };
        let relation = drawing.embed.as_ref().and_then(|id| relationships.get(id));
        let Some(relation) = relation else {
            warn(warnings, Kind::ContentLost, "image_reference", "omit")?;
            return Ok(None);
        };
        let Target::Internal(part) = &relation.target else {
            warn(warnings, Kind::ContentOmitted, "image_shape", "omit")?;
            return Ok(None);
        };
        // The caller supplies the actual XML owner; IDs never cross part scopes.
        if source != package.main.name.as_ref() {
            return Err(DocxError::invalid(
                source,
                &drawing.location,
                "image relationship scope differs from source part",
            ));
        }
        let asset = if let Some(asset) = self.cache.get(&part.id) {
            asset.clone()
        } else {
            let asset = self.read(relation, package)?;
            self.cache.insert(part.id, asset.clone());
            asset
        };
        let Asset::Stored(path, format, extension) = asset else {
            let Asset::Omitted(kind, loss) = asset else { unreachable!() };
            warn(warnings, kind, loss, "omit")?;
            return Ok(None);
        };
        if extension {
            warn(warnings, Kind::ValueApproximated, "image_extension", "use_signature")?;
        }
        if drawing.effects {
            warn(warnings, Kind::ValueApproximated, "image_effects", "use_original_box")?;
        }
        if drawing.hyperlink {
            warn(warnings, Kind::LinkTargetOmitted, "hyperlink_target", "keep_text")?;
        }
        if drawing.description {
            warn(warnings, Kind::ContentOmitted, "image_description", "omit")?;
        }
        Ok(Some(Image::new(path, width, height, format)))
    }
    fn read(&mut self, relation: &Relationship, package: &mut DocxPackage<'_>) -> Result<Asset> {
        let Target::Internal(part) = &relation.target else { unreachable!() };
        match package.relationship_index(relation) {
            Ok(Some(_)) => {}
            Err(SelectionFailure::Missing) => {
                return Ok(Asset::Omitted(Kind::ContentLost, "image_reference"))
            }
            Err(SelectionFailure::MissingType | SelectionFailure::Mismatch(_)) => {
                return Ok(Asset::Omitted(Kind::ContentLost, "image_media_type"))
            }
            Err(error) => return Err(error.error(part)),
            Ok(None) => unreachable!(),
        }
        let bytes = package.read_relationship(relation)?;
        let format = ImageFormat::sniff(&bytes);
        let mime = match format {
            Some(ImageFormat::Png) => "image/png",
            Some(ImageFormat::Jpeg) => "image/jpeg",
            _ => return Ok(Asset::Omitted(Kind::ContentOmitted, "image_format")),
        };
        let format = format.unwrap();
        let declared = ImageFormat::from_extension(&part.name);
        let unknown = matches!(declared, ImageFormat::Unknown(_));
        if !image_mime_matches(part.content_type.as_deref().unwrap(), mime)
            || (!unknown && declared != format)
        {
            return Ok(Asset::Omitted(Kind::ContentLost, "image_signature_mismatch"));
        }
        let path =
            format!("image{}.{}", self.store.len() + 1, format.canonical_extension().unwrap());
        self.store.insert(path.clone(), bytes);
        Ok(Asset::Stored(path, format, unknown))
    }
}
