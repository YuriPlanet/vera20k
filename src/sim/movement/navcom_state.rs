//! Navigation coordinates that need only the cell query.

use crate::sim::components::DriveCoord;

/// `CellClass::GetCoords` (`0x00486840`) of the cell `MapClass::Get_CellClass`
/// (`0x005657A0`) gives for `(rx, ry)` through `cells`, which stamps the
/// query's fallback CellClass on a miss. Z 0 for an unsupported slope
/// ([`CellRef::get_coords`]).
///
/// [`CellRef::get_coords`]: crate::sim::sim_geo::CellRef::get_coords
pub fn target_cell_coord(
    rx: u16,
    ry: u16,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> DriveCoord {
    if let Some(cells) = cells {
        let id = cells.lookup((rx as i16, ry as i16));
        if let crate::map::cell_index::NativeCellIdentity::Real(_) = id {
            let (x, y) = cells.coord(id);
            let (level, slope) = cells.ground_fields(id);
            return crate::sim::sim_geo::cell_coords_or_flat(
                i32::from(x),
                i32::from(y),
                level,
                slope,
            );
        }
        return crate::sim::sim_geo::native_cell_ref(cells, id).get_coords();
    }
    // Map-less fixtures take the centre at Z 0. Every gameplay world (app,
    // headless, replay, sim-bench) comes from a map load.
    let point = crate::sim::sim_geo::cell_center(
        crate::sim::sim_geo::CellCoordinate {
            x: i32::from(rx as i16),
            y: i32::from(ry as i16),
        },
        0,
    );
    DriveCoord {
        x: point.x,
        y: point.y,
        z: point.z,
    }
}
