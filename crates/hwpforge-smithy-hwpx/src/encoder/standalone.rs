//! The single HWPX integer emission calculation for standalone drawings.
use crate::schema::section::{
    HxFlip, HxMatrix, HxOffset, HxRenderingInfo, HxRotationInfo, HxSizeAttr,
};
use hwpforge_core::control::geometry::{FramePlan, ShapeTransform};
use hwpforge_foundation::Flip;

pub(crate) struct StandalonePlan {
    pub size: (i32, i32),
    pub offset: HxOffset,
    pub cur: HxSizeAttr,
    pub flip: HxFlip,
    pub rotation: HxRotationInfo,
    pub rendering: HxRenderingInfo,
    pub map: ShapeTransform,
}

pub(crate) fn transformed(rotation: Option<f32>, flip: Option<Flip>) -> bool {
    rotation.is_some_and(|v| v.rem_euclid(360.0) != 0.0)
        || matches!(flip, Some(Flip::Horizontal | Flip::Vertical | Flip::Both))
}

pub(crate) fn plan(
    size: (i32, i32),
    rotation: Option<f32>,
    flip: Option<Flip>,
    frame: &FramePlan,
) -> StandalonePlan {
    let (w, h) = size;
    let angle = super::wire_rules::rotation_angle(rotation);
    let horizontal = matches!(flip, Some(Flip::Horizontal | Flip::Both));
    let vertical = matches!(flip, Some(Flip::Vertical | Flip::Both));
    let q = |v: f64| {
        super::wire_rules::decimal_coefficient(v).parse::<f64>().expect("finite coefficient")
    };
    let (r, layout, (tx, ty)) =
        hwpforge_core::control::geometry::standalone_layout(size, rotation, flip);
    let [a, b, c, d, e, f] = r.matrix();
    let mut trans = HxMatrix::identity();
    trans.e3 = (tx).to_string();
    trans.e6 = (ty).to_string();
    let rot =
        HxMatrix::from_coefficients([a, b, c, d, e, f].map(super::wire_rules::decimal_coefficient));
    let (sx, sy) = frame.scale();
    let stored = ShapeTransform::from_matrix([1.0, 0.0, f64::from(tx), 0.0, 1.0, f64::from(ty)])
        .then(r)
        .then(ShapeTransform::from_matrix([q(sx), 0.0, 0.0, 0.0, q(sy), 0.0]));
    let original = frame.original_size();
    StandalonePlan {
        size: layout,
        // Offset mirrors the translation actually emitted, never source metadata.
        offset: HxOffset { x: tx, y: ty },
        cur: HxSizeAttr {
            width: super::wire_rules::current_size_axis(w, original.0),
            height: super::wire_rules::current_size_axis(h, original.1),
        },
        flip: HxFlip { horizontal: u32::from(horizontal), vertical: u32::from(vertical) },
        rotation: HxRotationInfo {
            angle,
            center_x: w / 2 + tx,
            center_y: h / 2 + ty,
            rotate_image: 1,
        },
        rendering: HxRenderingInfo {
            trans_matrix: trans,
            sca_matrix: super::shapes::scale_matrix(frame.scale()),
            rot_matrix: rot,
            extra_pairs: Vec::new(),
        },
        map: stored,
    }
}

/// Compare exact Core points with the actual serialized T*R*S, including
/// the integer centre and the separately rounded placement translation.
pub(crate) fn residual(frame: &FramePlan, exact: &FramePlan, emitted: &StandalonePlan) -> f64 {
    let (ow, oh) = frame.original_size();
    let points =
        [(0., 0.), (f64::from(ow), 0.), (f64::from(ow), f64::from(oh)), (0., f64::from(oh))]
            .into_iter()
            .chain(frame.points().iter().map(|p| (f64::from(p.x), f64::from(p.y))));
    let minimum = exact.stored_positions()[..4]
        .iter()
        .fold((f64::INFINITY, f64::INFINITY), |m, p| (m.0.min(p.0), m.1.min(p.1)));
    exact
        .stored_positions()
        .iter()
        .zip(points)
        .map(|(p, q)| {
            let q = emitted.map.apply(q);
            (p.0 - minimum.0 - q.0).hypot(p.1 - minimum.1 - q.1)
        })
        .fold(0.0, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    // 이것을 실패시키는 것: standalone metadata의 비유한값을 1로 저장.
    #[test]
    fn nonfinite_standalone_rotation_metadata_stays_zero() {
        let ctrl = hwpforge_core::Control::rect(
            hwpforge_foundation::HwpUnit::new(100).unwrap(),
            hwpforge_foundation::HwpUnit::new(50).unwrap(),
        )
        .unwrap();
        let frame =
            hwpforge_core::control::geometry::frame_plan(&ctrl, &super::super::shapes::HWPX_POLICY)
                .unwrap();
        for rotation in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(plan((100, 50), Some(rotation), None, &frame).rotation.angle, 0);
        }
    }
}
