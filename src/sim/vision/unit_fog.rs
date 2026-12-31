// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Current sight over explored terrain in skirmish and multiplayer. This view is
//! rebuilt from admitted sources after the tick. It never writes exploration,
//! discovery, the source counters or the retained sight radius.

use super::{FLAG_GAP_COVERED, FLAG_REVEALED, FogState, InternedId, SatellitePass};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::foundation::Foundation;
use crate::sim::entity_store::EntityStore;
use crate::sim::movement::ground_pose_state;
use crate::util::lepton::{CELL_CENTER_LEPTON_I32 as HALF, LEPTONS_PER_CELL_I32 as CELL};

// Look up the stock height check by offset. The smooth disc visits cells
// in row order, while the reveal walk stores them in rings.
const LIMIT: i32 = super::MAX_SIGHT_RANGE as i32;
const SIDE: usize = (2 * LIMIT + 1) as usize;
const OBSTRUCTION_STEPS: [[Option<(i8, i8)>; SIDE]; SIDE] = {
    let mut steps = [[None; SIDE]; SIDE];
    let mut i = 0;
    while i < super::REVEAL_MIRROR.len() {
        let (x, y) = super::REVEAL_SPIRAL[i];
        steps[(y as i32 + LIMIT) as usize][(x as i32 + LIMIT) as usize] =
            Some(super::REVEAL_MIRROR[i]);
        i += 1;
    }
    steps
};

fn obstruction_step(dx: i32, dy: i32, ares: bool) -> (i32, i32) {
    if !ares
        && dx.abs() <= LIMIT
        && dy.abs() <= LIMIT
        && let Some((x, y)) = OBSTRUCTION_STEPS[(dy + LIMIT) as usize][(dx + LIMIT) as usize]
    {
        return (i32::from(x), i32::from(y));
    }
    // Ares and the additional fringe beyond the stock walk step one
    // cell toward the viewer on each nonzero axis.
    (-dx.signum(), -dy.signum())
}

/// Only a match's current vision is extended. Keep fractional cells exact,
/// leaving discovery, sensors, weapon ranges and ordinary sight untouched.
fn mobile_radius(
    sight: u16,
    category: EntityCategory,
    kind: InternedId,
    types: &crate::sim::intern::StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
) -> i32 {
    let base = i32::from(sight) * CELL;
    match category {
        EntityCategory::Aircraft => base * 7 / 4,
        EntityCategory::Infantry => {
            // The two stock dogs omit Doggie, which mods can set on other types.
            let dog = types
                .object_type_in_category(kind, category.into(), rules)
                .is_some_and(|unit| {
                    unit.doggie
                        || unit.id.eq_ignore_ascii_case("ADOG")
                        || unit.id.eq_ignore_ascii_case("DOG")
                });
            if dog { base } else { base * 3 / 2 }
        }
        EntityCategory::Unit
            if types
                .try_resolve(kind)
                .is_some_and(|id| id.eq_ignore_ascii_case("DRON")) =>
        {
            base
        }
        EntityCategory::Unit => base * 3 / 2,
        EntityCategory::Structure => base,
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct UnitFog {
    pub(super) viewer: Option<InternedId>,
    satellite: Option<SatellitePass>,
    strength: Vec<u8>,
    /// Allied and civilian owners visible on explored terrain.
    map_owners: Vec<InternedId>,
    require_sight: bool,
    /// Live buildings and attached animations that replace frozen pictures.
    live: Vec<u64>,
}

impl UnitFog {
    pub(super) fn copy_view(&mut self, source: &Self, viewer: Option<InternedId>) {
        self.viewer = source.viewer.filter(|&id| Some(id) == viewer);
        self.satellite = source.satellite.filter(|_| self.viewer.is_some());
        if self.viewer.is_some() {
            self.strength.clone_from(&source.strength);
            self.map_owners.clone_from(&source.map_owners);
            self.require_sight = source.require_sight;
            self.live.clone_from(&source.live);
        }
    }

    pub(super) fn shows_live(&self, viewer: InternedId, id: u64) -> bool {
        self.viewer == Some(viewer) && self.live.binary_search(&id).is_ok()
    }

    pub(super) fn at(&self, viewer: InternedId, index: usize, flags: u8) -> u8 {
        if self.viewer == Some(viewer)
            && flags & (FLAG_REVEALED | FLAG_GAP_COVERED) == FLAG_REVEALED
        {
            self.strength.get(index).copied().unwrap_or_default()
        } else {
            0
        }
    }

    fn add(
        &mut self,
        [width, height]: [u16; 2],
        [x, y]: [i32; 2],
        z: i32,
        radius: i32,
        levels: Option<super::CellLevels<'_>>,
        ares: bool,
    ) {
        // The falloff around the exact sight boundary is for shading only.
        if radius == 0 {
            return;
        }
        let radius2 = i64::from(radius).pow(2);
        let feather = 2 * i64::from(radius) * i64::from(CELL);
        let lift = super::iso_height_shift_cells(z);
        let [cx, cy] = [x, y].map(|v| v.saturating_sub(lift.saturating_mul(CELL)));
        let bounds = |center: i32, extent: u16| {
            let r = radius + CELL;
            (center.saturating_sub(r) / CELL).max(0)
                ..=(center.saturating_add(r) / CELL).min(i32::from(extent) - 1)
        };
        let columns = bounds(cx, width);
        let viewer_level = z / super::LEPTONS_PER_HEIGHT_LEVEL;
        for ry in bounds(cy, height) {
            let dy = ry * CELL + HALF - cy;
            let row = ry as usize * usize::from(width);
            let available = radius2 - i64::from(dy).pow(2);
            for rx in columns.clone() {
                let dst = &mut self.strength[row + rx as usize];
                if *dst == 255 {
                    continue;
                }
                let dx = rx * CELL + HALF - cx;
                let spare = available - i64::from(dx).pow(2);
                if spare <= -feather {
                    continue;
                }
                // Use the same obstruction gate as the sight walk, aligned
                // to the source's ground position on the flat fog lattice.
                if let Some(levels) = levels {
                    let (mx, my) = obstruction_step(rx - cx / CELL, ry - cy / CELL, ares);
                    let ox = rx + lift + 2 + mx;
                    let oy = ry + lift + 2 + my;
                    if levels.blocks_sight([ox, oy], [width, height], viewer_level) {
                        continue;
                    }
                }
                // 128 is the exact sight boundary. Floor division keeps a
                // cell even one lepton outside from passing the sight test.
                let light = if spare >= feather {
                    255
                } else {
                    (128 + (spare * 128).div_euclid(feather)).min(255) as u8
                };
                *dst = (*dst).max(light);
            }
        }
    }
}

impl super::ObjectSight<'_> {
    pub fn is_match_view(self) -> bool {
        self.units
            .is_some_and(|view| view.viewer == Some(self.viewer))
    }

    /// The prepared local match shows friendly and civilian objects on
    /// explored ground. Other views retain their usual sight rules.
    pub fn match_requires_sight(self, owner: InternedId) -> Option<bool> {
        let view = self.units.filter(|view| view.viewer == Some(self.viewer))?;
        Some(view.require_sight && owner != self.viewer && !view.map_owners.contains(&owner))
    }

    /// Sprites, shadows and baked minimap colours use the same overlay sight.
    /// Scenery walls have no owner. A crate always needs current vision in fog.
    pub fn shows_wall_or_crate(
        self,
        cell: (u16, u16),
        crate_type: bool,
        wall_owner: Option<InternedId>,
        fog_of_war: bool,
        terrain: Option<&ResolvedTerrainGrid>,
    ) -> bool {
        let current = fog_of_war
            && (crate_type
                || self
                    .match_requires_sight(wall_owner.unwrap_or(self.viewer))
                    .unwrap_or(true));
        self.shows_objects_at(cell.0, cell.1, current, terrain)
    }

    /// A building is a single contact, even if the visible tile is far
    /// from its anchor. The same footprint controls its attached animations.
    pub fn shows_building(
        self,
        building: &crate::sim::game_entity_state::GameEntity,
        current: bool,
        terrain: Option<&ResolvedTerrainGrid>,
    ) -> bool {
        let pos = building.position;
        self.shows_foundation(
            (pos.rx(), pos.ry()),
            building.seldom.type_facts.foundation(),
            current,
            terrain,
        )
    }

    /// Revisit a remembered site without asking whether a live object
    /// still exists there. The same corner that reveals it can clear it.
    pub fn shows_foundation(
        self,
        (rx, ry): (u16, u16),
        foundation: &Foundation,
        current: bool,
        terrain: Option<&ResolvedTerrainGrid>,
    ) -> bool {
        let mut cells = foundation
            .cell_offsets()
            .filter_map(|(dx, dy)| Some((rx.checked_add_signed(dx)?, ry.checked_add_signed(dy)?)))
            .peekable();
        if cells.peek().is_none() {
            return self.shows_objects_at(rx, ry, current, terrain);
        }
        cells.any(|(x, y)| self.shows_objects_at(x, y, current, terrain))
    }
}

impl FogState {
    /// The same footprint that supplied this viewer's current sight.
    pub fn satellite_pass(&self, viewer: InternedId) -> Option<SatellitePass> {
        self.unit_fog
            .satellite
            .filter(|_| self.unit_fog.viewer == Some(viewer))
    }

    pub fn prepare_unit_fog(
        &mut self,
        viewer: InternedId,
        map_owners: impl Iterator<Item = InternedId>,
        require_sight: bool,
        entities: &EntityStore,
        types: &crate::sim::intern::StringInterner,
        terrain: Option<&ResolvedTerrainGrid>,
        rules: &crate::rules::ruleset::RuleSet,
        satellite: Option<SatellitePass>,
    ) {
        let fog = &mut self.unit_fog;
        let Some(plane) = self.by_owner.get(&viewer) else {
            fog.viewer = None;
            return;
        };
        let size = [plane.width, plane.height];
        let len = usize::from(size[0]) * usize::from(size[1]);
        if plane.cells.len() != len {
            fog.viewer = None;
            return;
        }
        fog.viewer = Some(viewer);
        fog.map_owners.clear();
        fog.map_owners.extend(map_owners);
        fog.require_sight = require_sight;
        fog.satellite = satellite;
        fog.strength.resize(len, 0);
        fog.strength.fill(0);
        if let Some(pass) = satellite {
            pass.illuminate(size, &mut fog.strength);
        }
        let levels = terrain
            .filter(|_| rules.general.reveal_by_height)
            .map(super::CellLevels::Terrain);
        for (&(id, seat), source) in &self.sight_admissions {
            if seat != viewer || !source.latched || source.cells.is_empty() {
                continue;
            }
            let Some((entity, status)) = entities.get_with_status(id) else {
                continue;
            };
            if !entity.category().is_foot()
                || status.in_limbo()
                || status.is_dying()
                || !status.is_object_alive()
                || entities.passenger_role(id).is_inside_transport()
            {
                continue;
            }
            let xy = ground_pose_state::object_center_xy(entity);
            let z = ground_pose_state::object_world_z_leptons(entity, status.on_bridge(), terrain);
            let sight = super::sight_radius(source.radius, rules.ares());
            fog.add(
                size,
                xy,
                z,
                mobile_radius(sight, entity.category(), entity.type_ref(), types, rules),
                levels,
                rules.ares(),
            );
        }

        // Keep the saved records intact. The client can see friendly and
        // civilian buildings and all parts of an enemy building in sight.
        let mut live = std::mem::take(&mut fog.live);
        live.clear();
        let sight = self.client_sight(viewer);
        for &(seat, id) in &self.fogged_live_objects {
            if seat != viewer {
                continue;
            }
            let Some(building) = entities.get(id) else {
                continue;
            };
            if !building.category().is_structure() {
                continue;
            }
            if let Some(current) = sight.match_requires_sight(building.owner())
                && sight.shows_building(building, current, terrain)
            {
                live.push(id);
                live.extend(building.building_art.anim_slots().iter().flatten().copied());
            }
        }
        live.sort_unstable();
        self.unit_fog.live = live;
    }

    /// A footprint is measured on the ground. A raised cell can land on
    /// either of two samples of the projected fog plane.
    pub fn unit_sees_cell(
        &self,
        viewer: InternedId,
        cell: (u16, u16),
        terrain: Option<&ResolvedTerrainGrid>,
    ) -> bool {
        self.unit_fog.viewer == Some(viewer)
            && super::on_shroud_lattice(
                terrain,
                cell,
                |x, y| self.unit_fog_light(viewer, x, y) >= 128,
                || false,
            )
    }

    /// Strength on the projected lattice. Unexplored cells and gaps always
    /// receive zero, including when a gap appears after the view was built.
    pub fn unit_fog_light(&self, viewer: InternedId, rx: u16, ry: u16) -> u8 {
        if self.unit_fog.viewer != Some(viewer) {
            return 0;
        }
        let Some(view) = self.by_owner.get(&viewer) else {
            return 0;
        };
        view.index(rx, ry)
            .map_or(0, |i| self.unit_fog.at(viewer, i, view.cells[i]))
    }
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;
    use crate::sim::intern::test_intern;

    fn field() -> UnitFog {
        UnitFog {
            viewer: Some(test_intern("Player")),
            strength: vec![0; 32 * 32],
            ..Default::default()
        }
    }

    #[test]
    fn match_vision_uses_the_units_role_without_rounding_to_whole_cells() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use EntityCategory::{Aircraft, Infantry, Unit};
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=DOG\n1=ADOG\n2=HOUND\n3=GI\n[HOUND]\nDoggie=yes\n\
             [GI]\nStrength=50\n[DOG]\nStrength=50\n[ADOG]\nStrength=50\n",
        ))
        .unwrap();
        let mut types = crate::sim::intern::StringInterner::new();
        for (kind, category, quarters) in [
            ("DOG", Infantry, 4),
            ("ADOG", Infantry, 4),
            ("HOUND", Infantry, 4),
            ("DRON", Unit, 4),
            ("GI", Infantry, 6),
            ("HTNK", Unit, 6),
            ("ROBO", Unit, 6),
            ("JET", Aircraft, 7),
        ] {
            let id = types.intern(kind);
            assert_eq!(
                mobile_radius(5, category, id, &types, &rules),
                5 * CELL * quarters / 4,
                "{kind}"
            );
            assert_eq!(mobile_radius(0, category, id, &types, &rules), 0);
        }
    }

    #[test]
    fn the_sight_boundary_is_exact_to_a_lepton_and_the_edge_glides() {
        let mut light = Vec::new();
        for offset in -HALF..=HALF {
            let mut fog = field();
            // The target at 20.5 is exactly 7.5 cells away at offset 0.
            fog.add(
                [32; 2],
                [13 * CELL + offset, 16 * CELL + HALF],
                0,
                15 * HALF,
                None,
                false,
            );
            let value = fog.strength[16 * 32 + 20];
            assert_eq!(value >= 128, offset >= 0);
            light.push(value);
        }
        assert_eq!(light[HALF as usize], 128);
        assert!(light.windows(2).all(|v| v[1] >= v[0] && v[1] - v[0] <= 1));
        assert!(light.last().unwrap() - light[0] > 100);
    }

    #[test]
    fn height_blocks_the_extension_and_another_source_can_cover_it() {
        let mut fog = field();
        let mut levels = vec![0; 32 * 32];
        levels[18 * 32 + 23] = 4;
        let grid = Some(super::super::CellLevels::Plane(&levels));
        let at = [13 * CELL + HALF, 16 * CELL + HALF];
        fog.add([32; 2], at, 0, 10 * CELL, grid, false);
        assert_eq!(fog.strength[16 * 32 + 22], 0);
        assert!(fog.strength[16 * 32 + 23] >= 128);
        // Four levels shift the sight footprint two cells up both axes.
        fog.add(
            [32; 2],
            at.map(|v| v + 2 * CELL),
            416,
            10 * CELL,
            grid,
            false,
        );
        assert!(fog.strength[16 * 32 + 22] >= 128);
        let combined = fog.strength.clone();
        fog.add([32; 2], at, 0, 10 * CELL, grid, false);
        assert_eq!(fog.strength, combined);
    }

    #[test]
    fn off_axis_cliffs_follow_the_same_obstruction_as_the_reveal_walk() {
        let at = [20 * CELL + HALF; 2];
        for (blocker_x, ares) in [(23, false), (22, true)] {
            let mut levels = vec![0; 32 * 32];
            levels[15 * 32 + blocker_x] = 4;
            let grid = Some(super::super::CellLevels::Plane(&levels));
            let mut fog = field();
            fog.add([32; 2], at, 0, 10 * CELL, grid, ares);
            assert_eq!(fog.strength[12 * 32 + 21], 0);
            fog.add([32; 2], at, 0, 10 * CELL, grid, !ares);
            assert!(fog.strength[12 * 32 + 21] >= 128);
        }
        assert_eq!(obstruction_step(12, -1, false), (-1, 1));
    }

    #[test]
    fn extended_sight_is_viewer_local_never_explores_and_never_enters_a_save() {
        let viewer = test_intern("Player");
        let other = test_intern("Other");
        let mut fog = FogState::new(32, 32);
        for owner in [viewer, other] {
            fog.set_ground_bits_for_test(owner, 13, 16, 0x08);
        }
        let before = crate::util::save_codec::serialize(&fog).unwrap();
        fog.unit_fog = field();
        fog.unit_fog.strength.fill(255);
        assert!(fog.shows_objects_to(viewer, 13, 16, true, None));
        assert!(!fog.shows_objects_to(other, 13, 16, true, None));
        assert!(!fog.is_cell_revealed(viewer, 14, 16));
        assert!(!fog.is_cell_visible(viewer, 14, 16));
        assert_eq!(fog.unit_fog_light(viewer, 14, 16), 0);
        assert_eq!(
            fog.unit_fog.at(viewer, 0, FLAG_GAP_COVERED | FLAG_REVEALED),
            0
        );
        let after = crate::util::save_codec::serialize(&fog).unwrap();
        assert_eq!(after, before);
        let loaded: FogState = crate::util::save_codec::deserialize(&after).unwrap();
        assert!(!loaded.is_cell_visible(viewer, 13, 16));
        let copy = fog.presentation_copy(Some(viewer), FogState::default());
        assert!(copy.is_cell_visible(viewer, 13, 16));
        let switched = fog.presentation_copy(Some(other), copy);
        assert!(!switched.is_cell_visible(other, 13, 16));
        fog.bump_view_generation();
        assert!(!fog.is_cell_visible(viewer, 13, 16));
    }
}
