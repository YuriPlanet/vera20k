use super::{
    GameEntity, MovementLayer, NativeCellIdentity, NativeCellQuery, ScanContext, ScanState,
    current_weapon, lepton_to_cell, object_get_coords, square_ring_cells,
    square_rings_covering_rect,
};

/// For a weapon with Supress enabled, halve the score for each allied
/// building cell on the square rings within FireSupress. Count each
/// foundation cell separately and truncate the result toward zero.
pub(super) fn threat_avoidance(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    candidate: &GameEntity,
    candidate_on_bridge: bool,
    score: i32,
) -> i32 {
    // The usual ring count lets us skip a weapon lookup per candidate.
    let rings = ctx.rules.combat_damage.fire_supress / 256;
    if rings <= 1
        || !current_weapon(
            ctx.scanner,
            ctx.attacker_obj,
            ctx.entities,
            ctx.rules,
            ctx.interner,
        )
        .is_some_and(|weapon| weapon.supress)
    {
        return score;
    }
    let Some([left, top, width, height]) = ctx.fire_world.and_then(|world| world.map_rect()) else {
        return score;
    };
    let coords = object_get_coords(candidate, candidate_on_bridge, ctx.terrain);
    let (cx, cy) = (lepton_to_cell(coords.x), lepton_to_cell(coords.y));
    // The fallback cell has an empty ground list.
    let cells = ctx.terrain.map(NativeCellQuery::canonical);
    let mut allied_building = |x: i32, y: i32| {
        let (x, y) = (x as i16, y as i16);
        let (x, y) = match &cells {
            Some(cells) => match cells.lookup((x, y)) {
                NativeCellIdentity::Dummy => return false,
                cell => cells.coord(cell),
            },
            None => (x, y),
        };
        ctx.cells
            .first_building_on_layer(x as u16, y as u16, MovementLayer::Ground)
            .and_then(|id| ctx.entities.get(id))
            .is_some_and(|building| ctx.is_ally_owner(state, building.owner()))
    };
    // A row cell needs X inside MapRect and only its own side's Y bound; a
    // column cell the reverse.
    let inside = |(x, y): (i32, i32), ring: i32| {
        let (columns, rows) = (left..left + width, top..top + height);
        if (y - cy).abs() == ring {
            columns.contains(&x) && if y < cy { y >= top } else { y < rows.end }
        } else {
            rows.contains(&y) && if x < cx { x >= left } else { x < columns.end }
        }
    };
    // Beyond MapRect none of the side tests above admits a cell.
    let rings = rings.min(square_rings_covering_rect(
        (cx, cy),
        [left, top, width, height],
    ));
    let halvings = (1..rings)
        .flat_map(|ring| square_ring_cells((cx, cy), ring).map(move |cell| (cell, ring)))
        .filter(|&(cell, ring)| inside(cell, ring) && allied_building(cell.0, cell.1))
        .count();
    (i64::from(score) / (1i64 << halvings.min(40))) as i32
}
