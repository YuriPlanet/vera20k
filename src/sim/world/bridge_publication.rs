//! Live structural-body publication (576BA0/571490, setters 47E040/47E470). Authorities stay in Simulation
//! through synchronous fallout, including recursive DeathWeapon damage.
//!
//! Rims 576770/576200 and 571050/570AE0 run against live scalar cells and uses this same publisher.
//! Literal middle-tile replacement uses resident56EB80/47D2B0 inputs. Repair
//! constructors share this publisher; full engineer/zone/render delivery is
//! separately required before the bridge mechanism can close.

use super::*;
pub use crate::map::cell_index::NativeCellIdentity as Cell;
use crate::sim::bridge_state::Phase;
use crate::sim::bridge_state::publication::{self, BridgePublicationHost, CellCoord};
use crate::sim::bridge_state::ramp_repair::Family;
use crate::sim::world::FrameEffects;

#[path = "bridge_rim_publication.rs"]
mod rim_publication;

#[path = "bridge_tile_publication.rs"]
mod tile_publication;

#[path = "bridge_constructor_publication.rs"]
mod constructor_publication;

#[path = "bridge_pavement_publication.rs"]
mod pavement_publication;

#[path = "bridge_zone_publication.rs"]
mod zone_publication;

#[path = "bridge_occupants.rs"]
mod occupants;

#[path = "bridge_ordinary_publication.rs"]
mod ordinary_publication;

pub use ordinary_publication::{LiveOrdinary, repair_from_engineer};

use crate::sim::world::cell_content::cell_overlay;
#[cfg(test)]
pub(in crate::sim::world) use ordinary_publication::tests::{
    ready_engineer, ready_repair_fixture, repair_frame,
};

#[cfg(test)] // shared by test groups
#[path = "bridge_publication_tests.rs"]
mod tests;

pub struct BodyResult {
    pub returned: bool,
    pub collapsed: bool,
}

impl BodyResult {
    fn no_change() -> Self {
        Self {
            returned: false,
            collapsed: false,
        }
    }
}

impl BridgeDamageDrivers<'_> {
    /// Each damage step reports the collapse it caused, borrowing the driver's
    /// live effects for just that step.
    pub fn publication(&mut self) -> LivePublication<'_> {
        LivePublication {
            sim: self.sim,
            rules: self.rules,
            collapsed: false,
            frame_effects: self.frame_effects.reborrow(),
        }
    }
}

impl LivePublication<'_> {
    /// ProcessBridgeDamageStateMachine_High 0x00576BA0 or _Low 0x00571490. A
    /// structural cell runs the anchor switch (0x005776D6, 0x00571FEB); any other
    /// cell runs the middle-tile bridgehead branch. Both use the family's
    /// instruction-identical helpers.
    pub(super) fn run_state_machine(mut self, input: CellCoord, family: Family) -> BodyResult {
        let terrain = self
            .sim
            .map
            .resolved_terrain
            .as_ref()
            .expect("bridge damage terrain");
        let selected = terrain.native_cell_identity(input);
        if terrain.native_cell_flags(selected) & BRIDGE_FLAG_STRUCTURAL == 0 {
            let returned = publication::advance_bridgehead(&mut self, input, family);
            return BodyResult {
                returned,
                collapsed: self.collapsed,
            };
        }
        let anchor = if terrain.native_cell_flags(selected) & BRIDGE_FLAG_ANCHOR_SELF != 0 {
            selected
        } else {
            match terrain.native_cell_anchor(selected) {
                Some(anchor) => anchor,
                None => return BodyResult::no_change(),
            }
        };
        let overlay = cell_overlay(
            self.sim.map.resolved_terrain.as_ref(),
            self.sim.map.overlay_grid.as_ref(),
            anchor,
        )
        .overlay_id;
        // Residual: ApplyDamageToCell 0x00587180 also admits a state machine by
        // a middle tile, and neither driver tests the anchor overlay before its
        // +11E switch. This gate keeps the pre-existing concrete behavior for
        // both families; its no-change result for a structural cell whose anchor
        // lacks these overlays is unproven against native.
        let anchor_overlays = match family {
            Family::High => [0x18, 0x19],
            Family::Low => [0xed, 0xee],
        };
        if !overlay.is_some_and(|overlay| anchor_overlays.contains(&overlay)) {
            return BodyResult::no_change();
        }
        let returned = publication::advance_body_at_anchor(&mut self, input, anchor, family);
        BodyResult {
            returned,
            collapsed: self.collapsed,
        }
    }

    /// The CABHUT fallback refreshes the rim at 5745B4/5751D0. Its 5745CC
    /// base connectivity flood also preserves the existing hierarchy.
    pub(super) fn finish_hut_fallback(mut self, extra: HutFallbackExecution) -> bool {
        if let Some(ramp) = extra.rim_cell {
            rim_publication::update(&mut self, ramp, Family::High);
        }
        if extra.zones_dirty
            && let Err(error) = self.update_bridge_connectivity(true)
        {
            log::error!("bridge hut connectivity failed: {error}");
        }
        extra.zones_dirty || self.collapsed
    }
}

pub struct LivePublication<'a> {
    pub sim: &'a mut Simulation,
    pub rules: &'a RuleSet,
    pub collapsed: bool,
    pub frame_effects: FrameEffects<'a>,
}

impl LivePublication<'_> {
    pub fn terrain(&self) -> &ResolvedTerrainGrid {
        self.sim
            .map
            .resolved_terrain
            .as_ref()
            .expect("live bridge terrain")
    }

    fn real_coord(&self, cell: Cell) -> Option<(u16, u16)> {
        match cell {
            Cell::Real(index) => {
                let cell = &self.terrain().cells()[index];
                Some((cell.rx, cell.ry))
            }
            Cell::Dummy => None,
        }
    }

    fn publish_current_bridge_path(&mut self, cell: Cell) -> Result<(), String> {
        let Cell::Real(index) = cell else {
            return Ok(());
        };
        let map = &mut self.sim.map;
        let terrain = map.resolved_terrain.as_ref().expect("live bridge terrain");
        let resolved = &terrain.cells()[index];
        let blocked = map
            .structure_navigation_cells
            .contains((resolved.rx, resolved.ry));
        crate::sim::world::navigation::publish_current_path_cell(
            &mut map.path_grid,
            terrain,
            map.overlay_grid.as_ref(),
            resolved,
            blocked,
        )
    }

    /// The next mover or recursive bridge callback can read these writes immediately.
    fn retain_bridge_path_write(&mut self, cell: Cell) {
        self.retain_real_write(cell);
        if let Err(error) = self.publish_current_bridge_path(cell) {
            log::error!("bridge path cell {cell:?} could not be published: {error}");
        }
    }

    /// Capture current values after this scalar store, never an outer-frame
    /// snapshot that could overwrite a later recursive receiver's writes.
    fn retain_real_write(&mut self, cell: Cell) {
        let Cell::Real(index) = cell else { return };
        let terrain = self
            .sim
            .map
            .resolved_terrain
            .as_ref()
            .expect("live terrain");
        if !terrain.bridge_flag_authority_matches_shape(&self.sim.map.real_cell_bridge_flags_0x1180)
        {
            self.sim.map.real_cell_bridge_flags_0x1180 =
                terrain.capture_real_cell_bridge_flags_0x1180();
        }
        let resolved = &terrain.cells()[index];
        self.sim
            .map
            .real_cell_bridge_flags_0x1180
            .set_allocated_cell(index, resolved.bridge_facts.raw_flags);
        self.sim.map.dynamic_terrain_cells.record(resolved);
    }
}

impl BridgePublicationHost for LivePublication<'_> {
    type Cell = Cell;

    fn lookup(&mut self, coord: CellCoord) -> Cell {
        self.terrain().native_cell_identity(coord)
    }
    fn coord(&self, cell: Cell) -> CellCoord {
        self.terrain().native_cell_coord(cell)
    }
    fn flags(&self, cell: Cell) -> u32 {
        self.terrain().native_cell_flags(cell)
    }
    fn state(&self, cell: Cell) -> u8 {
        cell_overlay(
            self.sim.map.resolved_terrain.as_ref(),
            self.sim.map.overlay_grid.as_ref(),
            cell,
        )
        .overlay_data
    }
    fn write_flags(&mut self, cell: Cell, flags: u32) {
        self.sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .write_native_cell_flags(cell, flags);
        self.retain_bridge_path_write(cell);
    }
    fn write_state(&mut self, cell: Cell, state: u8) {
        match self.real_coord(cell) {
            Some((x, y)) => {
                if let Some(grid) = self.sim.map.overlay_grid.as_mut() {
                    grid.write_literal_bridge_state(x, y, state);
                }
            }
            None => self
                .terrain()
                .shared_cell_dummy()
                .write_overlay_state(state),
        }
        self.retain_bridge_path_write(cell);
    }
    fn write_anchor(&mut self, cell: Cell, anchor: Option<Cell>) {
        self.sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .write_native_cell_anchor(cell, anchor);
        self.retain_real_write(cell);
    }
    fn clear_overlay(&mut self, cell: Cell) {
        match self.real_coord(cell) {
            Some((x, y)) => {
                if let Some(grid) = self.sim.map.overlay_grid.as_mut() {
                    grid.clear_literal_overlay_identity(x, y);
                }
            }
            None => self
                .terrain()
                .shared_cell_dummy()
                .write_overlay_identity(-1),
        }
        self.retain_bridge_path_write(cell);
    }
    fn corrected_deck_at(&self, (x, y): CellCoord) -> Option<i16> {
        let terrain = self.terrain();
        let index = terrain.native_fixed_cell_index(x, y)?;
        terrain.corrected_high_bridge_deck_at(Cell::Real(index))
    }
    fn fallout(&mut self, cell: Cell, corrected_deck_level: Option<i16>) {
        self.collapsed = true;
        let point = self.coord(cell);
        // The ground receivers complete before the deck pass and debris RNG.
        kill_ground_occupants_at(
            self.sim,
            self.rules,
            point.0 as u16,
            point.1 as u16,
            Some(self.rules.overlay_registry()),
            &mut self.frame_effects,
        );
        publish_bridge_cell_fallout(
            self.sim.playfield_bounds(),
            &mut self.sim.substrate,
            &mut self.sim.interner,
            &mut self.sim.terrain_objects,
            &self.sim.ore_growth_config,
            &mut self.sim.ore_growth_state,
            &self.sim.session,
            &self.sim.object_placement_scope,
            &mut self.sim.scenario_rng,
            &mut self.sim.native_unique_ids,
            &self.sim.fog,
            &mut self.sim.lifecycle_test_events,
            &mut self.sim.sound_events,
            &mut self.sim.projectiles,
            &mut self.sim.houses,
            &mut self.sim.map,
            &self.sim.bridge_explosions,
            &self.sim.metallic_debris,
            &mut self.sim.dirty_cells,
            &mut self.sim.power_states,
            &mut self.sim.alpha_shapes,
            &self.sim.trigger_runtime,
            self.rules,
            PendingBridgeCell {
                point,
                corrected_deck_level,
            },
            &mut self.frame_effects,
        );
    }
    fn bridge_damage_written(&mut self, cell: Cell, removed: bool) {
        if self.rules.bridge_damage_updates_zones()
            && let Err(error) = self.refresh_damaged_bridge_cell(cell, removed)
        {
            log::error!("bridge damage at {cell:?} could not update navigation: {error}");
        }
    }
    fn radar(&mut self, cell: Cell) {
        let (x, y) = self.coord(cell);
        self.sim.dirty_cells.mark_radar([(x as u16, y as u16)]);
    }
    fn perpendicular(
        &mut self,
        input: CellCoord,
        axis: Axis,
        phase: Phase,
        direction: u8,
        family: Family,
    ) {
        let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[usize::from(direction & 7)];
        // Native helpers retain this requested coordinate on their stack;
        // it is distinct from the retained allocation's current +24.
        let target_coord = (
            input.0.wrapping_add(dx as i16),
            input.1.wrapping_add(dy as i16),
        );
        let target = self.lookup(target_coord);
        if self.flags(target) & BRIDGE_FLAG_ANCHOR_SELF != 0
            && let Some(next) =
                crate::sim::bridge_specs::apply_ramp_transition(self.state(target), axis, phase)
        {
            if next == 0 {
                self.perpendicular(target_coord, axis, phase, direction, family);
                publication::set_bridge_direction(
                    self,
                    target,
                    if axis == Axis::NS { 0 } else { 6 },
                    false,
                );
            }
            self.write_state(target, next);
            if next == 0 {
                self.clear_overlay(target);
                self.bridge_damage_written(target, true);
                self.radar(target);
            } else if axis == Axis::EW && matches!(phase, Phase::DamageA | Phase::DamageB) {
                // 56F712..56F82B and 572C02..572D1B; the NS stores have no hook.
                self.bridge_damage_written(target, false);
            }
        }
        if let Err(error) =
            self.perpendicular_tile_tail(target_coord, target, axis, phase, direction, family)
        {
            // An unavailable/unadmitted input is not a successful native
            // sparse fallback. Preserve completed writes and report the gap.
            log::error!("bridge tile update at {target_coord:?} failed: {error}");
        }
    }
    fn rim(&mut self, coord: CellCoord, family: Family) {
        rim_publication::update(self, coord, family);
    }
    fn zones(&mut self, query: CellCoord) {
        if let Err(error) = self.invalidate_bridge_zones(query) {
            log::error!("bridge collapse at {query:?} could not update navigation: {error}");
        }
    }
    fn tile(&self, cell: Cell) -> i32 {
        LivePublication::tile(self, cell)
    }
    fn subtile(&self, cell: Cell) -> u8 {
        LivePublication::subtile(self, cell)
    }
    fn level(&self, cell: Cell) -> i8 {
        LivePublication::level(self, cell)
    }
    fn flood(&mut self, coord: CellCoord, tile: i32, level: i32) {
        if let Err(error) = self.replace_tiles(coord, tile, level) {
            log::error!("bridge flood at {coord:?} failed: {error}");
        }
    }
    fn recalc_zones(&mut self, cells: &[CellCoord]) {
        if let Err(error) = self.recalculate_bridge_zones(cells) {
            log::error!("bridge zone batch at {:?} failed: {error}", cells.first());
        }
    }
    fn middles(&self, family: Family) -> Option<(i32, [i32; 2])> {
        super::family_rim_tiles(self.terrain(), family).map(|keys| (keys.base, keys.middle))
    }
}
