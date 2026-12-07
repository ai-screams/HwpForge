use hwpforge::md::MdWarning;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Attribution {
    pub direction: &'static str,
    pub location: Option<(usize, String)>,
    pub kind: String,
    pub reason: String,
}

pub fn multiset(items: &[Attribution]) -> BTreeMap<Attribution, usize> {
    let mut result = BTreeMap::new();
    for item in items {
        *result.entry(item.clone()).or_default() += 1;
    }
    result
}

pub fn list_attributions(warnings: &[MdWarning]) -> Vec<Attribution> {
    warnings
        .iter()
        .filter_map(|warning| match warning {
            MdWarning::ListSemanticsLost { section, path, list, reason } => Some(Attribution {
                direction: "write",
                location: Some((*section, path.clone())),
                kind: format!("{list:?}"),
                reason: (*reason).into(),
            }),
            _ => None,
        })
        .collect()
}
