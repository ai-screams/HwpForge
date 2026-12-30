//! Section geometry and bounded, package-local header/footer references.
use super::{attribute, Location};
use crate::{
    error::{quote, Result},
    format::{attr, PropertyState},
    package::{Part, Relationship, RelationshipKind, Target},
    warning::{record, Kind},
    xml::{Element, R_NS, W_NS},
    DocxError, DocxWarning,
};
use hwpforge_core::{PageSettings, Section};
use hwpforge_foundation::HwpUnit;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RelationKey(usize);
impl RelationKey {
    pub(super) fn footer(self, relations: &Relations) -> bool {
        relations.targets[self.0].0
    }
    pub(super) fn part(self, relations: &Relations) -> &Part {
        &relations.targets[self.0].1
    }
}
#[derive(Default)]
pub(super) struct Relations {
    names: HashMap<String, RelationKey>,
    // Integer keys select shared Part handles; no target path is copied per reference.
    targets: Vec<(bool, Part)>,
}
impl Relations {
    pub(super) fn admit(&mut self, relation: &Relationship, part: &str) -> Result<()> {
        let footer = match relation.kind {
            RelationshipKind::Header => false,
            RelationshipKind::Footer => true,
            _ => return Ok(()),
        };
        let Target::Internal(target) = &relation.target else { return Ok(()) };
        crate::identifier::check(&relation.id, part, "relationship")?;
        let key = RelationKey(self.targets.len());
        self.targets.push((footer, target.clone()));
        self.names.insert(relation.id.clone(), key);
        Ok(())
    }
    fn resolve(&self, id: &str, footer: bool, part: &str, at: &str) -> Result<Option<RelationKey>> {
        crate::identifier::check(id, part, at)?;
        Ok(self.names.get(id).copied().filter(|key| self.targets[key.0].0 == footer))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct References {
    pub(super) title_page: bool,
    pub(super) page_number_saved: bool,
    pub(super) locations: [[usize; 3]; 2],
    // Slots: default, first, even. Outer None is omitted; Some(None) is an
    // explicit unresolved reference and must not inherit an earlier default.
    pub(super) headers: [Option<Option<RelationKey>>; 3],
    pub(super) footers: [Option<Option<RelationKey>>; 3],
}
impl References {
    pub(super) fn inherit_defaults(&mut self, previous: Self) {
        self.headers[0] = self.headers[0].or(previous.headers[0]);
        self.footers[0] = self.footers[0].or(previous.footers[0]);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Break {
    Page,
    Column,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Origin {
    pub(super) anchor_boundary: bool,
    pub(super) paragraph: usize,
    // One source paragraph currently owns one potential list item. Splitting
    // never creates another item; only fragment zero can carry its marker.
    pub(super) list_item: usize,
    pub(super) fragment: usize,
    pub(super) cause: Option<Break>,
}
pub(super) struct DecodedSection {
    pub(super) location: Location,
    pub(super) core: Section,
    pub(super) origins: Vec<Origin>,
    pub(super) references: References,
    // Physical content extents, after orientation; consumers must not use
    // portrait-ordered PageSettings.width as the landscape container width.
    pub(super) content_width: HwpUnit,
    pub(super) content_height: HwpUnit,
}

#[derive(Default)]
pub(super) struct Layout {
    page: PageSettings,
    size_present: [bool; 2],
    margins_present: [bool; 7],
    columns_approximated: bool,
    negative_margins: bool,
    orient: Option<bool>,
    pub(super) continuous: bool,
    pub(super) references: References,
}
impl Layout {
    pub(super) fn read(
        &mut self,
        e: &Element,
        part: &str,
        at: &Location,
        relations: Option<&Relations>,
        warnings: &mut Vec<DocxWarning>,
    ) -> Result<PropertyState> {
        if e.namespace_id != W_NS.0 {
            return exclude(part, at, warnings);
        }
        let known: &[&str] = match e.name.as_str() {
            "pgSz" => {
                for ((key, target), present) in
                    [("w", &mut self.page.width), ("h", &mut self.page.height)]
                        .into_iter()
                        .zip(&mut self.size_present)
                {
                    if let Some(value) = attr(e, key) {
                        *target = dimension(
                            value,
                            crate::format::StructuralDimension::PageSize,
                            part,
                            at,
                            key,
                        )?;
                        *present = true;
                    }
                }
                self.orient = match attr(e, "orient") {
                    Some("landscape") => Some(true),
                    Some("portrait") => Some(false),
                    None => None,
                    Some(_) => {
                        warn(
                            warnings,
                            part,
                            at,
                            "page_orientation",
                            "approximate",
                            "Unsupported orientation; physical dimensions determine orientation",
                        )?;
                        // The normalization still reports one orientation loss, not two.
                        Some(self.page.width > self.page.height)
                    }
                };
                &["w", "h", "orient", "code"]
            }
            "pgMar" => {
                for ((key, target), present) in [
                    ("top", &mut self.page.margin_top),
                    ("right", &mut self.page.margin_right),
                    ("bottom", &mut self.page.margin_bottom),
                    ("left", &mut self.page.margin_left),
                    ("header", &mut self.page.header_margin),
                    ("footer", &mut self.page.footer_margin),
                    ("gutter", &mut self.page.gutter),
                ]
                .into_iter()
                .zip(&mut self.margins_present)
                {
                    if let Some(value) = attr(e, key) {
                        self.negative_margins |= matches!(key, "top" | "bottom")
                            && crate::format::units::numeric(value).starts_with('-')
                            && value.bytes().any(|b| (b'1'..=b'9').contains(&b));
                        *target = dimension(
                            value,
                            crate::format::StructuralDimension::Margin,
                            part,
                            at,
                            key,
                        )?;
                        *present = true;
                    }
                }
                &["top", "right", "bottom", "left", "header", "footer", "gutter"]
            }
            "type" => {
                self.continuous = attr(e, "val") == Some("continuous");
                if !matches!(attr(e, "val"), None | Some("nextPage")) {
                    warn(
                        warnings,
                        part,
                        at,
                        "section_start",
                        "new_page",
                        "Section start is approximated by a new page",
                    )?;
                }
                &["val"]
            }
            "cols" => {
                if let Some(value) = attr(e, "num") {
                    let num = crate::format::units::integer::<u32>(value)
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(|| {
                        DocxError::invalid(
                            part,
                            at,
                            format!("cols num observed '{}', allowed 1..4294967295", quote(value)),
                        )
                    })?;
                    if num > 1 {
                        self.approximate_columns(part, at, warnings)?;
                    }
                }
                if matches!(attr(e, "equalWidth"), Some("0" | "false" | "off")) {
                    self.approximate_columns(part, at, warnings)?;
                }
                &["num", "space", "equalWidth", "sep"]
            }
            "titlePg" => {
                self.references.title_page =
                    crate::format::boolean(e, "val", Some(true), part, &at.to_string(), warnings)?
                        .unwrap_or(false);
                &["val"]
            }
            "pgNumType" => {
                self.references.page_number_saved |= e
                    .attributes
                    .iter()
                    .any(|(ns, key, value)| !(*ns == W_NS.0 && key == "fmt" && value == "decimal"));
                return exclude(part, at, warnings);
            }
            "headerReference" | "footerReference" => {
                let footer = e.name == "footerReference";
                let slot = match attr(e, "type") {
                    Some("default") => 0,
                    Some("first") => 1,
                    Some("even") => 2,
                    _ => {
                        warn(
                            warnings,
                            part,
                            at,
                            "header_footer_reference",
                            "omit",
                            "Missing or unsupported header/footer type",
                        )?;
                        return Ok(PropertyState::Excluded);
                    }
                };
                let id = attribute(e, R_NS.0, "id");
                let key = if let Some(id) = id {
                    crate::identifier::check(id, part, &at.to_string())?;
                    relations
                        .map(|r| r.resolve(id, footer, part, &at.to_string()))
                        .transpose()?
                        .flatten()
                } else {
                    None
                };
                let refs = if footer {
                    &mut self.references.footers
                } else {
                    &mut self.references.headers
                };
                if refs[slot].is_some() {
                    return Err(DocxError::invalid(
                        part,
                        at,
                        "duplicate header/footer reference type",
                    ));
                }
                refs[slot] = Some(key);
                self.references.locations[usize::from(footer)][slot] = at.ordinal;
                &["type"]
            }
            _ => return exclude(part, at, warnings),
        };
        for (ns, key, _) in &e.attributes {
            if !(*ns == W_NS.0 && known.contains(&key.as_str())
                || *ns == R_NS.0
                    && key == "id"
                    && matches!(e.name.as_str(), "headerReference" | "footerReference"))
            {
                warn(
                    warnings,
                    part,
                    at,
                    "page_attribute",
                    "omit",
                    "Unsupported section attribute excluded",
                )?;
            }
        }
        Ok(PropertyState::Leaf)
    }
    pub(super) fn approximate_columns(
        &mut self,
        part: &str,
        at: &Location,
        warnings: &mut Vec<DocxWarning>,
    ) -> Result<()> {
        if !self.columns_approximated {
            warn(
                warnings,
                part,
                at,
                "columns",
                "single_column",
                "Multiple or unequal columns use one content column",
            )?;
            self.columns_approximated = true;
        }
        Ok(())
    }
    pub(super) fn finish(
        mut self,
        part: &str,
        at: &Location,
        warnings: &mut Vec<DocxWarning>,
    ) -> Result<(PageSettings, References, HwpUnit, HwpUnit)> {
        // Missing attributes use the Word equivalents of Core defaults, so a
        // fully absent pgMar keeps Core geometry rather than reinterpreting it.
        let defaults = PageSettings::default();
        let extent = |size: HwpUnit, margins: [HwpUnit; 3]| {
            margins.iter().fold(i64::from(size.as_i32()), |left, m| left - i64::from(m.as_i32()))
        };
        let distance = |present: bool, own: HwpUnit, default: HwpUnit| {
            if present {
                own
            } else {
                default
            }
        };
        let vertical = [
            distance(
                self.margins_present[0],
                self.page.margin_top,
                defaults.margin_top + defaults.header_margin,
            ),
            distance(
                self.margins_present[2],
                self.page.margin_bottom,
                defaults.margin_bottom + defaults.footer_margin,
            ),
            HwpUnit::ZERO,
        ];
        let horizontal = [self.page.margin_left, self.page.margin_right, self.page.gutter];
        let mut content_width = extent(self.page.width, horizontal);
        let mut content_height = extent(self.page.height, vertical);
        let no_body = content_width <= 0 || content_height <= 0;
        const MISSING: &str = "Missing section page setting uses Core defaults";
        for (reason, loss) in [
            ((!self.size_present.iter().all(|p| *p)).then_some(MISSING), "page_size"),
            (
                if no_body {
                    Some("Margins leave no body extent; paper size retained with zero margins")
                } else {
                    match (self.margins_present.iter().all(|p| *p), self.negative_margins) {
                        (true, false) => None,
                        (false, false) => Some(MISSING),
                        (true, true) => Some(
                            "Negative top or bottom margin uses its magnitude; a taller header or footer can move the body",
                        ),
                        (false, true) => Some(
                            "Missing section page setting uses Core defaults; negative top or bottom margin uses its magnitude",
                        ),
                    }
                },
                "page_margins",
            ),
        ] {
            if let Some(reason) = reason {
                warn(warnings, part, at, loss, "use_defaults", reason)?;
            }
        }
        for (outer, area, outer_present, area_present, default_outer, default_area, loss) in [
            (
                &mut self.page.margin_top,
                &mut self.page.header_margin,
                self.margins_present[0],
                self.margins_present[4],
                defaults.margin_top,
                defaults.header_margin,
                "header_distance",
            ),
            (
                &mut self.page.margin_bottom,
                &mut self.page.footer_margin,
                self.margins_present[2],
                self.margins_present[5],
                defaults.margin_bottom,
                defaults.footer_margin,
                "footer_distance",
            ),
        ] {
            let body_distance = if outer_present { *outer } else { default_outer + default_area };
            let region_distance =
                if area_present { *area } else { default_outer.min(body_distance) };
            if region_distance > body_distance {
                *outer = body_distance;
                *area = HwpUnit::ZERO;
                // Without a body every margin becomes zero below; this distance is not kept.
                if no_body {
                    continue;
                }
                warn(
                    warnings,
                    part,
                    at,
                    loss,
                    "approximate",
                    "Header/footer distance exceeds body margin; body extent preserved",
                )?;
            } else {
                *outer = region_distance;
                *area = body_distance - region_distance;
            }
        }
        let width = self.page.width;
        let height = self.page.height;
        let actual = if width == height { self.orient.unwrap_or(false) } else { width > height };
        // Absent orient defaults to portrait, including square pages.
        if self.orient.map_or(actual, |orient| orient != actual) {
            warn(
                warnings,
                part,
                at,
                "page_orientation",
                "approximate",
                if self.orient.is_none() {
                    "Orientation inferred from page dimensions"
                } else {
                    "Orientation contradicts page dimensions; physical dimensions take precedence"
                },
            )?;
        }
        self.page.landscape = actual;
        self.page.width = width.min(height);
        self.page.height = width.max(height);
        if no_body {
            for margin in [
                &mut self.page.margin_top,
                &mut self.page.margin_bottom,
                &mut self.page.margin_left,
                &mut self.page.margin_right,
                &mut self.page.header_margin,
                &mut self.page.footer_margin,
                &mut self.page.gutter,
            ] {
                *margin = HwpUnit::ZERO;
            }
            content_width = i64::from(width.as_i32());
            content_height = i64::from(height.as_i32());
        }
        Ok((
            self.page,
            self.references,
            HwpUnit::new(content_width as i32)
                .map_err(|e| DocxError::invalid(part, at, quote(e)))?,
            HwpUnit::new(content_height as i32)
                .map_err(|e| DocxError::invalid(part, at, quote(e)))?,
        ))
    }
}
pub(super) fn exclude(
    part: &str,
    at: &Location,
    warnings: &mut Vec<DocxWarning>,
) -> Result<PropertyState> {
    warn(
        warnings,
        part,
        at,
        "page_property",
        "omit",
        "Unsupported section property subtree excluded",
    )?;
    Ok(PropertyState::Excluded)
}
fn dimension(
    value: &str,
    kind: crate::format::StructuralDimension,
    part: &str,
    at: &Location,
    key: &str,
) -> Result<HwpUnit> {
    let minimum = kind.minimum();
    let n = crate::format::units::page_length(value, kind, key).map_err(|reason| {
        DocxError::invalid(
            part,
            at,
            format!(
                "{key} observed '{}' twip; allowed {minimum}..100000000 HwpUnit: {reason}",
                quote(value)
            ),
        )
    })?;
    HwpUnit::new(n).map_err(|e| DocxError::invalid(part, at, quote(e)))
}
pub(super) fn warn(
    w: &mut Vec<DocxWarning>,
    part: &str,
    at: &Location,
    loss: &'static str,
    action: &'static str,
    reason: &'static str,
) -> Result<()> {
    record(w, Kind::PageLayoutApproximated, loss, action, || (Some(part), Some(at), reason))
}
