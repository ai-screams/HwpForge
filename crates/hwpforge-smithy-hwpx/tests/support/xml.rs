#![allow(dead_code)]

pub(crate) fn attr<'a>(tag: &'a str, name: &str) -> &'a str {
    let needle = format!(" {name}=\"");
    let at = tag.find(&needle).unwrap_or_else(|| panic!("{name} in {tag}")) + needle.len();
    &tag[at..at + tag[at..].find('"').unwrap()]
}

/// Mixed content in source order; element indices address `Element::children`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Content {
    Text(String),
    Child(usize),
}

/// Small parsed tree for wire assertions: exact qualified names, decoded
/// attribute values (absence stays None), ordered children, and text.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Element {
    pub name: String,
    pub attributes: std::collections::BTreeMap<String, String>,
    pub children: Vec<Element>,
    pub text: String,
    pub content: Vec<Content>,
}

impl Element {
    pub fn parse(xml: &str) -> Self {
        use quick_xml::{events::Event, Reader};
        let mut reader = Reader::from_str(xml);
        let mut stack = vec![Self::default()];
        loop {
            let event = reader.read_event().expect("valid XML");
            let empty = matches!(event, Event::Empty(_));
            match event {
                Event::Start(e) | Event::Empty(e) => {
                    let node = Self {
                        name: e.name().as_ref().to_string(),
                        attributes: e
                            .attributes()
                            .map(|a| {
                                let a = a.expect("attribute");
                                (
                                    a.key.as_ref().to_string(),
                                    a.normalized_value(quick_xml::XmlVersion::Explicit1_0)
                                        .unwrap()
                                        .into_owned(),
                                )
                            })
                            .collect(),
                        ..Self::default()
                    };
                    if empty {
                        stack.last_mut().unwrap().push_child(node);
                    } else {
                        stack.push(node);
                    }
                }
                Event::End(_) => {
                    let node = stack.pop().unwrap();
                    stack.last_mut().unwrap().push_child(node);
                }
                Event::Text(e) => stack.last_mut().unwrap().push_text(&e.xml10_content()),
                Event::CData(e) => stack.last_mut().unwrap().push_text(&e.xml10_content()),
                // quick-xml reports `&amp;` and `&#xAC00;` apart from the text
                // around them; dropping them would cut the value.
                Event::GeneralRef(e) => {
                    let wire = format!("&{};", &*e);
                    let text = quick_xml::escape::unescape(&wire).expect("known reference");
                    stack.last_mut().unwrap().push_text(&text);
                }
                Event::Eof => break,
                _ => {}
            }
        }
        assert_eq!(stack.len(), 1);
        let mut document = stack.pop().unwrap();
        assert_eq!(document.children.len(), 1);
        document.children.pop().unwrap()
    }

    fn push_child(&mut self, node: Self) {
        self.content.push(Content::Child(self.children.len()));
        self.children.push(node);
    }

    fn push_text(&mut self, text: &str) {
        self.text.push_str(text);
        if let Some(Content::Text(previous)) = self.content.last_mut() {
            previous.push_str(text);
        } else {
            self.content.push(Content::Text(text.to_owned()));
        }
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(String::as_str)
    }

    pub fn child_names(&self) -> Vec<&str> {
        self.children.iter().map(|c| c.name.as_str()).collect()
    }

    pub fn child(&self, name: &str) -> &Self {
        let nodes: Vec<_> = self.children.iter().filter(|c| c.name == name).collect();
        assert_eq!(nodes.len(), 1, "unique child {name} in {}", self.name);
        nodes[0]
    }

    /// Matching elements in depth-first source order, including this element.
    pub fn descendants(&self, name: &str) -> Vec<&Self> {
        let mut nodes = Vec::new();
        if self.name == name {
            nodes.push(self);
        }
        for child in &self.children {
            nodes.extend(child.descendants(name));
        }
        nodes
    }

    pub fn find(&self, name: &str) -> &Self {
        if self.name == name {
            return self;
        }
        self.children
            .iter()
            .find_map(|c| c.find_optional(name))
            .unwrap_or_else(|| panic!("missing {name}"))
    }

    fn find_optional(&self, name: &str) -> Option<&Self> {
        if self.name == name {
            Some(self)
        } else {
            self.children.iter().find_map(|c| c.find_optional(name))
        }
    }
}

/// The raw `hp:secPr@outlineShapeIDRef` value of every `Contents/section<N>.xml`
/// part, ordered by the number `N` instead of the archive order.
///
/// Panics when a section part has no `hp:secPr` or no selection attribute, or
/// when two parts carry the same section number.
pub(crate) fn outline_selection_values(bytes: &[u8]) -> Vec<String> {
    use std::io::{Cursor, Read};
    let mut package = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    let mut selections = std::collections::BTreeMap::new();
    for index in 0..package.len() {
        let mut entry = package.by_index(index).expect("entry");
        let section = entry
            .name()
            .expect("entry name")
            .strip_prefix("Contents/section")
            .and_then(|name| name.strip_suffix(".xml"))
            .and_then(|index| index.parse::<usize>().ok());
        if let Some(section) = section {
            let mut xml = String::new();
            entry.read_to_string(&mut xml).expect("section XML");
            let tree = Element::parse(&xml);
            let selection = tree
                .find("hp:secPr")
                .attr("outlineShapeIDRef")
                .expect("outline selection")
                .to_owned();
            assert!(selections.insert(section, selection).is_none());
        }
    }
    selections.into_values().collect()
}
