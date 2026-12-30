//! Shared helpers that lib tests use, included once: one file compiled as two
//! modules of this crate is a duplicate module. Integration tests include them
//! on their own.

#[path = "../tests/support/xml.rs"]
pub(crate) mod xml;

pub(crate) fn edit_header(
    base: &[u8],
    edit: impl FnOnce(&mut crate::schema::header::HxHead),
) -> Vec<u8> {
    let mut package = crate::patch::RawPackage::read(base).unwrap();
    let source = package.read_text_entry("Contents/header.xml").unwrap();
    let mut head = crate::decoder::xml_from_str(&source).unwrap();
    edit(&mut head);
    #[allow(clippy::disallowed_methods)] // Attribute whitespace is normalized below.
    let source = quick_xml::se::to_string(&head).unwrap();
    // The schema serializer omits namespace declarations; retain a bound root.
    let source = source
        .replacen("<head ", &format!("<hh:head{} ", crate::encoder::package::XMLNS_DECLS), 1)
        .replace("</head>", "</hh:head>");
    package.replace_text_entry(
        "Contents/header.xml",
        crate::wire_xml::normalize_attr_control_whitespace(&source).into_owned(),
    );
    package.write().unwrap()
}
pub(crate) fn direct_header(head: &mut crate::schema::header::HxHead) {
    let refs = head.ref_list.as_mut().unwrap();
    for para in &mut refs.para_properties.as_mut().unwrap().items {
        let default = para.switches[0].default.take().unwrap();
        para.margin = default.margin;
        para.line_spacing = default.line_spacing;
        para.switches.clear();
    }
    for tab in &mut refs.tab_properties.as_mut().unwrap().items {
        if let Some(sw) = tab.switches.first_mut() {
            tab.items = sw.default.take().unwrap().items;
            tab.switches.clear();
        }
    }
}
