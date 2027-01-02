//! Per-entity world position component (`Position`) and pure coordinate math.

use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::sim::pathfinding::PathGrid;
use crate::sim::sim_geo::{DriveCoord, corrected_deck_z, query_ground_height, z_at_height};
use crate::util::fixed_math::SimFixed;
use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEPTONS, ground_height_leptons};

/// World position in isometric cell coordinates plus sub-cell lepton offset.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct Position {
    rx: u16,
    ry: u16,
    z: u8,
    #[serde(default)]
    exact_z_leptons: Option<i32>,
    sub_x: SimFixed,
    sub_y: SimFixed,
}

impl Position {
    pub const fn new(
        rx: u16,
        ry: u16,
        z: u8,
        exact_z_leptons: Option<i32>,
        sub_x: SimFixed,
        sub_y: SimFixed,
    ) -> Self {
        Self {
            rx,
            ry,
            z,
            exact_z_leptons,
            sub_x,
            sub_y,
        }
    }

    pub const fn rx(&self) -> u16 {
        self.rx
    }

    pub const fn ry(&self) -> u16 {
        self.ry
    }

    pub const fn z(&self) -> u8 {
        self.z
    }

    pub const fn exact_z_leptons(&self) -> Option<i32> {
        self.exact_z_leptons
    }

    pub const fn sub_x(&self) -> SimFixed {
        self.sub_x
    }

    pub const fn sub_y(&self) -> SimFixed {
        self.sub_y
    }

    pub fn put_location(&mut self, coord: DriveCoord) {
        self.put_world_xy([coord.x, coord.y]);
        self.put_z(coord.z);
    }

    pub fn put_world_xy(&mut self, xy: [i32; 2]) {
        let [x, y] = xy;
        let cell_x = crate::util::lepton::lepton_to_cell(x).clamp(0, i32::from(u16::MAX));
        let cell_y = crate::util::lepton::lepton_to_cell(y).clamp(0, i32::from(u16::MAX));
        self.rx = cell_x as u16;
        self.ry = cell_y as u16;
        self.sub_x = SimFixed::from_num(x.wrapping_sub(cell_x * 256));
        self.sub_y = SimFixed::from_num(y.wrapping_sub(cell_y * 256));
    }

    pub fn put_cell_offset(&mut self, sub_x: SimFixed, sub_y: SimFixed) {
        self.sub_x = sub_x;
        self.sub_y = sub_y;
    }

    pub fn put_z(&mut self, z: i32) {
        self.exact_z_leptons = Some(z);
    }

    pub fn set_height(
        &mut self,
        on_bridge: bool,
        height: i32,
        terrain: Option<&ResolvedTerrainGrid>,
        path_grid: Option<&PathGrid>,
    ) {
        let world_xy = position_world_xy(self);
        if on_bridge
            && let Some(spans) = terrain.and_then(|t| t.bridge_spans())
            && let Some(deck) = spans.at_level((self.rx, self.ry), i16::from(self.z))
        {
            self.put_z(
                (i32::from(deck.level) * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS)
                    .wrapping_add(height),
            );
            return;
        }
        if on_bridge && let Some(deck) = corrected_deck_z_at_xy(world_xy, terrain) {
            self.put_z(deck.wrapping_add(height));
            return;
        }
        let ground = ground_at(world_xy, terrain, path_grid).unwrap_or(Ok(0));
        if let Some(ground) = supported_ground(ground, world_xy) {
            self.put_z(z_at_height(ground, height, on_bridge));
        }
    }

    pub fn store_cell_level(&mut self, cell_level: u8, on_bridge: bool) {
        self.z = super::movement_bridge::stored_level(cell_level, on_bridge);
    }

    pub fn store_cell_level_on_deck(
        &mut self,
        cell_level: u8,
        on_bridge: bool,
        deck: Option<i16>,
    ) {
        match deck.filter(|_| on_bridge) {
            Some(deck) => self.store_cell_level(deck as u8, false),
            None => self.store_cell_level(cell_level, on_bridge),
        }
    }

    pub fn put_location_with_level(&mut self, coord: DriveCoord) {
        self.put_location(coord);
        self.z = (coord.z / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS) as u8;
    }

    pub fn at_location_with_level(mut self, coord: DriveCoord) -> Self {
        self.put_location_with_level(coord);
        self
    }

    pub fn copy_level_from(&mut self, owner: &Position) {
        self.z = owner.z;
    }

    pub fn copy_from(&mut self, other: Position) {
        *self = other;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_rx_for_test(&mut self, rx: u16) {
        self.rx = rx;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ry_for_test(&mut self, ry: u16) {
        self.ry = ry;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_z_for_test(&mut self, z: u8) {
        self.z = z;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_exact_z_leptons_for_test(&mut self, exact_z_leptons: Option<i32>) {
        self.exact_z_leptons = exact_z_leptons;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_sub_x_for_test(&mut self, sub_x: SimFixed) {
        self.sub_x = sub_x;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_sub_y_for_test(&mut self, sub_y: SimFixed) {
        self.sub_y = sub_y;
    }
}

/// World XY of a position in leptons.
pub fn position_world_xy(position: &Position) -> [i32; 2] {
    [
        i32::from(position.rx())
            .wrapping_mul(256)
            .wrapping_add(position.sub_x().to_num::<i32>()),
        i32::from(position.ry())
            .wrapping_mul(256)
            .wrapping_add(position.sub_y().to_num::<i32>()),
    ]
}

/// Retained world coordinate of a position, falling back to coarse elevation
/// level when no exact Z is stored.
pub fn position_world_coord(position: &Position) -> DriveCoord {
    let [x, y] = position_world_xy(position);
    DriveCoord {
        x,
        y,
        z: position.exact_z_leptons().unwrap_or_else(|| {
            i32::from(position.z() as i8) * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS
        }),
    }
}

pub fn ground_at(
    world_xy: [i32; 2],
    terrain: Option<&ResolvedTerrainGrid>,
    path_grid: Option<&PathGrid>,
) -> Option<Result<i32, String>> {
    if let Some(terrain) = terrain {
        let point = DriveCoord {
            x: world_xy[0],
            y: world_xy[1],
            z: 0,
        };
        return Some(query_ground_height(
            &NativeCellQuery::canonical(terrain),
            point,
        ));
    }
    let rx = (world_xy[0] / 256) as i16;
    let ry = (world_xy[1] / 256) as i16;
    let cell = path_grid?.cell(rx as u16, ry as u16)?;
    Some(
        ground_height_leptons(cell.ground_level, cell.slope_type, world_xy[0], world_xy[1])
            .map_err(|error| format!("{error:?}")),
    )
}

pub fn supported_ground(ground: Result<i32, String>, world_xy: [i32; 2]) -> Option<i32> {
    ground
        .inspect_err(|error| log::warn!("ground pose at {world_xy:?}: {error}; retaining raw Z"))
        .ok()
}

pub fn ground_surface_z_at(
    world_xy: [i32; 2],
    on_bridge: bool,
    terrain: Option<&ResolvedTerrainGrid>,
    path_grid: Option<&PathGrid>,
) -> Option<i32> {
    if on_bridge && let Some(deck) = corrected_deck_z_at_xy(world_xy, terrain) {
        return Some(deck);
    }
    let ground = supported_ground(ground_at(world_xy, terrain, path_grid)?, world_xy)?;
    Some(z_at_height(ground, 0, on_bridge))
}

pub fn corrected_deck_z_at_xy(
    world_xy: [i32; 2],
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<i32> {
    let [x, y] = world_xy;
    let packed = crate::util::lepton::lepton_to_cell_packed;
    let terrain = terrain?;
    let index = terrain.native_fixed_cell_index(packed(x), packed(y))?;
    corrected_deck_z(terrain, NativeCellIdentity::Real(index))
}

/// Height above ground (and bridge deck when `on_bridge`).
pub fn height_at_z(z: i32, ground: i32, on_bridge: bool) -> i32 {
    z.wrapping_sub(ground).wrapping_sub(if on_bridge {
        BRIDGE_DECK_HEIGHT_LEPTONS
    } else {
        0
    })
}
