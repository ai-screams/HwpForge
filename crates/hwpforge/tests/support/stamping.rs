#![allow(dead_code)]

use hwpforge::hwpx::stamp::{StampAction, StampMap, StampSpec};
use hwpforge::ops::stamp::{stamp, stamp_plan, StampOptions};

pub(crate) fn stamp_all(
    bytes: &[u8],
) -> Result<hwpforge::ops::stamp::StampOutput, hwpforge::ops::OpsError> {
    let specs: Vec<StampSpec> = stamp_plan(bytes)
        .expect("plan")
        .plan
        .text
        .into_iter()
        .map(|candidate| StampSpec {
            section: candidate.section,
            path: candidate.path,
            span: candidate.span,
            marker: candidate.marker.clone(),
            action: StampAction::Field { name: "소속".into(), hint: None },
        })
        .collect();
    assert!(!specs.is_empty(), "the paren blank is a stamp candidate");
    stamp(bytes, &StampMap::Legacy(specs), &StampOptions::default())
}

/// A real text request that reaches admission encoding after source eligibility fails.
pub(crate) fn admission_input(base: &[u8], splice: fn(&[u8], &str, &str) -> Vec<u8>) -> Vec<u8> {
    let base = splice(base, "<hp:t>소속: (   )</hp:t>", "<hp:t><![CDATA[소속: (   )]]></hp:t>");
    splice(&base, "</hp:t>", "</hp:t><hp:imaginary/>")
}
pub(crate) fn approved_text(bytes: &[u8]) -> Vec<StampSpec> {
    stamp_plan(bytes)
        .unwrap()
        .plan
        .text
        .into_iter()
        .enumerate()
        .map(|(i, c)| StampSpec {
            section: c.section,
            path: c.path,
            span: c.span,
            marker: c.marker,
            action: StampAction::Field { name: format!("target{i}"), hint: None },
        })
        .collect()
}
pub(crate) fn admission_request(bytes: &[u8]) -> hwpforge::hwpx::stamp::StampRequestV2 {
    let plan = stamp_plan(bytes).unwrap().plan;
    hwpforge::hwpx::stamp::StampRequestV2 {
        schema_version: 2,
        source_sha256: plan.source_sha256,
        text: approved_text(bytes),
        cells: plan
            .cells
            .into_iter()
            .map(|c| hwpforge::hwpx::stamp::CellStampSpec {
                table: c.table,
                at: c.at,
                label: None,
                action: hwpforge::hwpx::stamp::CellStampAction::Ignore,
            })
            .collect(),
    }
}
