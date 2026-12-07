//! Selection, canonical decoding and bounded copies of ancillary text.
use super::*;
use hwpforge_core::HeaderFooter;
use hwpforge_foundation::VerticalAlign;
use layout::RelationKey;

pub(super) struct PartContent {
    pub(super) bytes: Vec<u8>,
    pub(super) content: bool,
}
pub(super) struct Selected {
    key: Option<RelationKey>,
    saved_page: bool,
    pub(super) section: Section,
}

pub(super) fn select(
    sections: &[DecodedSection],
    relations: &Relations,
    parts: &HashMap<usize, PartContent>,
    even: bool,
    main: &str,
    warnings: &mut Vec<DocxWarning>,
) -> Result<Vec<Selected>> {
    let mut selected: Vec<Selected> = Vec::new();
    let mut index = HashMap::new();
    let mut raw = [[None; 3]; 2];
    let mut locations = [[0; 3]; 2];
    let mut present = [false; 2];
    let mut excluded = HashSet::new();
    let mut missing = HashSet::new();
    for section in sections {
        let refs = section.references;
        for (footer, current) in [refs.headers, refs.footers].into_iter().enumerate() {
            for slot in 0..3 {
                if current[slot].is_some() {
                    raw[footer][slot] = current[slot];
                    if refs.locations[footer][slot] != 0 {
                        locations[footer][slot] = refs.locations[footer][slot];
                    }
                }
            }
        }
        for (slot, active, loss) in
            [(1, refs.title_page, "header_footer_first_page"), (2, even, "header_footer_even_odd")]
        {
            if active
                && raw.iter().any(|slots| slots[slot].is_some() || slots[0].flatten().is_some())
            {
                record(
                    warnings,
                    Kind::PageLayoutApproximated,
                    loss,
                    "use_default_all_pages",
                    || {
                        (
                            Some(main),
                            Some(&section.location),
                            "Default header/footer applies to all pages",
                        )
                    },
                )?;
            }
        }
        for (footer, slots) in raw.iter().enumerate() {
            for slot in 0..3 {
                if slot != 0 && ![true, refs.title_page, even][slot] {
                    continue;
                }
                let key = slots[slot];
                if key == Some(None) && missing.insert((footer, slot, locations[footer][slot])) {
                    let at = Location {
                        name: Rc::from(if footer == 0 {
                            "headerReference"
                        } else {
                            "footerReference"
                        }),
                        ordinal: locations[footer][slot],
                    };
                    record(warnings, Kind::ContentLost, "header_footer_reference", "omit", || {
                        (Some(main), Some(at), "Unresolved header/footer reference excluded")
                    })?;
                }
                if slot == 0 {
                    let chosen = match key {
                        Some(Some(key)) => {
                            present[footer] = true;
                            Some(Some(key))
                        }
                        Some(None) if present[footer] => Some(None),
                        _ => None,
                    };
                    if let Some(chosen) = chosen {
                        let id = chosen.map(|key| key.part(relations).id);
                        let position = *index.entry(id).or_insert_with(|| {
                            let position = selected.len();
                            selected.push(Selected {
                                key: chosen,
                                saved_page: false,
                                section: Section::new(hwpforge_core::PageSettings::default()),
                            });
                            position
                        });
                        selected[position].saved_page |= refs.page_number_saved;
                    }
                } else if let Some(Some(key)) = key {
                    let id = key.part(relations).id;
                    let default = raw[footer][0].flatten().map(|k| k.part(relations).id);
                    if Some(id) != default
                        && parts[&id].content
                        && excluded.insert((footer, slot, id))
                    {
                        let loss = match (footer, slot) {
                            (0, 1) => "header_first",
                            (0, _) => "header_even",
                            (1, 1) => "footer_first",
                            _ => "footer_even",
                        };
                        record(warnings, Kind::ContentOmitted, loss, "omit", || {
                            (
                                Some(key.part(relations).name.as_ref()),
                                Some("#root"),
                                "Separate header/footer content excluded",
                            )
                        })?;
                    }
                }
            }
        }
    }
    Ok(selected)
}

pub(super) fn parse(
    selected: &mut [Selected],
    parts: &HashMap<usize, PartContent>,
    relations: &Relations,
    resolver: &mut Resolver,
    warnings: &mut Vec<DocxWarning>,
) -> Result<()> {
    resolver.ancillary = true;
    resolver.table_style = None;
    for selected in selected {
        let (bytes, name, root) = if let Some(key) = selected.key {
            let part = key.part(relations);
            let root = if key.footer(relations) { "ftr" } else { "hdr" };
            (parts[&part.id].bytes.as_slice(), part.name.as_ref(), root)
        } else {
            (
                b"<w:hdr xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'/>"
                    .as_slice(),
                "#empty-header-footer",
                "hdr",
            )
        };
        selected.section = scan_inner(
            bytes,
            name,
            root,
            false,
            &mut TextBudget::default(),
            warnings,
            Some((
                resolver,
                Resources {
                    relations,
                    image_loader: None,
                    drawing: None,
                    page_fields: !selected.saved_page,
                },
                None,
            )),
        )?
        .0
        .remove(0)
        .core;
    }
    resolver.ancillary = false;
    Ok(())
}

#[derive(Default)]
pub(super) struct OutputBudget {
    pub(super) paragraphs: usize,
    pub(super) runs: usize,
    pub(super) text: TextBudget,
}
impl OutputBudget {
    pub(super) fn add(&mut self, paragraphs: &[Paragraph], part: &str) -> Result<()> {
        let mut result = Ok(());
        for paragraph in paragraphs {
            paragraph.for_each_paragraph(|p| {
                if result.is_err() {
                    return;
                }
                result = (|| {
                    self.paragraphs = admit_count(
                        part,
                        &"header/footer copy",
                        "paragraphs",
                        self.paragraphs,
                        MAX_PARAGRAPHS,
                    )?;
                    let observed = self.runs.saturating_add(p.runs.len());
                    if observed > MAX_RUNS {
                        return Err(DocxError::Limit {
                            part: quote(part),
                            element: "header/footer copy".into(),
                            resource: "runs",
                            observed,
                            limit: MAX_RUNS,
                        });
                    }
                    self.runs = observed;
                    for run in &p.runs {
                        if let RunContent::Text(text) = &run.content {
                            self.text.add(part, "header/footer copy", text.len())?;
                        }
                    }
                    Ok(())
                })();
            });
        }
        result
    }
}

pub(super) fn attach(
    sections: &mut [DecodedSection],
    selected: &[Selected],
    relations: &Relations,
    main: &str,
) -> Result<()> {
    let index: HashMap<_, _> = selected
        .iter()
        .enumerate()
        .map(|(i, s)| (s.key.map(|k| k.part(relations).id), i))
        .collect();
    let mut budget = OutputBudget::default();
    for section in sections.iter() {
        budget.add(&section.core.paragraphs, main)?;
    }
    let mut present = [false; 2];
    for section in sections {
        for (footer, reference) in
            [section.references.headers[0], section.references.footers[0]].into_iter().enumerate()
        {
            let key = match reference {
                Some(Some(key)) => {
                    present[footer] = true;
                    Some(key)
                }
                Some(None) if present[footer] => None,
                _ => continue,
            };
            let id = key.map(|k| k.part(relations).id);
            let source = &selected[index[&id]].section.paragraphs;
            let name = key.map_or(main, |k| k.part(relations).name.as_ref());
            budget.add(source, name)?;
            let mut hf = HeaderFooter::all_pages(source.clone());
            hf.text_width = section.content_width;
            hf.vert_align = if footer == 0 { VerticalAlign::Top } else { VerticalAlign::Bottom };
            if footer == 0 {
                section.core.headers.push(hf);
            } else {
                section.core.footers.push(hf);
            }
        }
    }
    Ok(())
}
