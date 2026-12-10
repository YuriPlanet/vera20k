use super::*;

/// Where a deploying unit's building lands, given the cell the unit is standing on.
///
/// gamemd takes a single step north-west, gated on the foundation being larger
/// than 2 in either axis — the dimensions are read separately but only feed one
/// OR, so a 3x3, a 4x4 and a 6x4 all get the same one-cell step and nothing is
/// ever halved. The unit's cell is therefore NOT the footprint's centre for an
/// even-sized building: a 4x4 Construction Yard puts it at local index (1,1),
/// the north-west one of the four middle cells, leaving one cell of yard to the
/// north-west and two to the south-east. That lopsidedness is authentic — it is
/// what a 4x4 with a one-cell step has to look like.
///
/// Verified against gamemd 2026-08-05. See [`undeploy_unit_cell`] for the
/// mirror; the two must stay inverses. Deploy adds the `(-1, -1)` step in
/// wrapping 16-bit words (`0x00739460..0x007394BA`), so a unit on row or
/// column 0 tests an origin off the map.
pub(crate) fn deploy_origin_from_unit_cell(
    unit_rx: u16,
    unit_ry: u16,
    foundation: &crate::rules::foundation::Foundation,
) -> (i16, i16) {
    let (width, height) = foundation.dimensions();
    let (x, y) = (unit_rx as i16, unit_ry as i16);
    if width > 2 || height > 2 {
        (x.wrapping_sub(1), y.wrapping_sub(1))
    } else {
        (x, y)
    }
}

/// Where the unit reappears when a building undeploys, given the building's
/// north-west footprint cell.
///
/// The exact mirror of [`deploy_origin_from_unit_cell`]: gamemd steps one cell
/// south-east behind the same `> 2` foundation gate, so deploy-then-undeploy
/// returns the vehicle to the cell it started on, for every foundation size.
///
/// This used to add `width / 2`, which is `+2` on the 4x4 Construction Yard
/// against gamemd's `+1`. The two halves were not inverses, so every
/// deploy/undeploy cycle walked the MCV one cell east and one cell south, and
/// the error compounded across cycles until a redeploy could fail on terrain
/// gamemd would never have put the vehicle on. The old name asserted the
/// footprint had a centre cell; a 4x4 does not, and believing it did is what
/// produced the wrong inverse.
///
/// Verified against gamemd 2026-08-05.
pub(super) fn undeploy_unit_cell(
    origin_rx: u16,
    origin_ry: u16,
    foundation: &crate::rules::foundation::Foundation,
) -> (u16, u16) {
    let (width, height) = foundation.dimensions();
    if width > 2 || height > 2 {
        (origin_rx.saturating_add(1), origin_ry.saturating_add(1))
    } else {
        (origin_rx, origin_ry)
    }
}
