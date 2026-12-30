//! Structural edits additionally check the formatting inherited from the first run.
use crate::decoder::preserved_loss::{LossCause, LossLocation};
pub(super) use crate::preserved_loss::{check_candidates, check_locations};
use crate::{HwpxDocument, HwpxError, HwpxResult};

fn invalid(detail: &str) -> HwpxError {
    HwpxError::InvalidStructure { detail: detail.into() }
}
fn require(proven: bool) -> HwpxResult<()> {
    if proven {
        Ok(())
    } else {
        Err(invalid("unproven input decode loss"))
    }
}

// Only exact contributing ranges belong to the first run; descendants of a
// table/control range do not describe the formatting the new text inherits.
pub(super) fn check_first_run(
    decoded: &HwpxDocument,
    section: usize,
    index: usize,
    part: &str,
) -> HwpxResult<()> {
    use hwpforge_core::node_path::{CorePath, NodeKind};
    let basis = decoded.source_basis.as_ref().ok_or_else(|| invalid("missing input source"))?;
    let spans: Vec<_> = basis
        .losses
        .iter()
        .filter_map(|loss| match (&loss.cause, &loss.location) {
            (LossCause::InlineStyle, LossLocation::Body { part: p, span, .. }) if p == part => {
                Some(span)
            }
            _ => None,
        })
        .collect();
    if spans.is_empty() {
        return Ok(());
    }
    let map = decoded.source_maps.get(section).ok_or_else(|| invalid("missing input source"))?;
    let path = format!("paragraphs[{index}].runs[0]");
    if map.synthetic_empty_texts.contains(&format!("{path}.text")) {
        return Ok(());
    }
    let node = map
        .node(&CorePath::new(section, &path))
        .ok_or_else(|| invalid("unproven first run source"))?;
    // Kind and part defend the source-map invariants at this lookup.
    require(node.kind() == NodeKind::Run && node.part() == part && !node.ranges().is_empty())?;
    require(!spans.iter().any(|span| node.ranges().iter().any(|range| range == *span)))
}
