use hwpforge::md::MdWarning;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Attribution {
    pub direction: &'static str,
    pub location: Option<(usize, String)>,
    pub range: Option<(usize, usize)>,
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
    let mut result = Vec::new();
    for warning in warnings {
        match warning {
            MdWarning::ListSemanticsLost { section, path, list, reason } => {
                result.push(Attribution {
                    direction: "write",
                    location: Some((*section, path.clone())),
                    range: None,
                    kind: format!("{list:?}"),
                    reason: (*reason).into(),
                })
            }
            MdWarning::RepresentationLost { kind, reason, paths, range } => {
                assert_ne!(
                    paths.is_empty(),
                    range.is_none(),
                    "loss warning must have exactly one location direction"
                );
                for path in paths {
                    result.push(Attribution {
                        direction: "write",
                        location: Some((path.section(), path.relative().into())),
                        range: None,
                        kind: (*kind).into(),
                        reason: (*reason).into(),
                    });
                }
                if let Some(range) = range {
                    result.push(Attribution {
                        direction: "read",
                        location: None,
                        range: Some((range.start, range.end)),
                        kind: (*kind).into(),
                        reason: (*reason).into(),
                    });
                }
            }
            MdWarning::PlacementIncompatible { construct, path, range } => {
                assert_ne!(
                    path.is_some(),
                    range.is_some(),
                    "placement warning must have exactly one location direction"
                );
                result.push(Attribution {
                    direction: if path.is_some() { "write" } else { "read" },
                    location: path.as_ref().map(|p| (p.section(), p.relative().into())),
                    range: range.as_ref().map(|r| (r.start, r.end)),
                    kind: (*construct).into(),
                    reason: "placement_incompatible".into(),
                });
            }
            _ => {}
        }
    }
    result
}
