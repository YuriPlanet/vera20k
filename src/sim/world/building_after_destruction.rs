//! `BuildingClass::AfterDestruction @ 0x00441F60`: the rubble a destroyed
//! `LeaveRubble=yes` building leaves on its foundation, and the crate a
//! `CrateBeneath=yes` building leaves behind.
//!
//! Native callers run it right after the dying building's UnInit (`vt+0xF8`):
//! `BuildingClass::ReceiveDamage` (`0x004426A2`) when DestructionEffects
//! armed a running death timer, and `BuildingClass::Update` (`0x004400E5`)
//! when that timer expires (an `Explodes=` type or a building dying while
//! Selling, whose timer is zero). Both run it from the fatal lifecycle's
//! AfterDeathEffects stage, after `uninit_with_context`.
//!
//! Rubble: when the type's rubble art answers
//! ([`crate::rules::building_rubble`], `0x0045F160`), each foundation cell in
//! `vt+0x108(0)` order is redrawn (`CellClass::MarkForRedraw @ 0x00486E70`:
//! tactical rect and radar cell), takes overlay 0xEF with a null rubble type,
//! runs `RecalcAttributes(-1)` (`0x0047D2B0`), `AssignOrphanedCellZone`
//! (`0x0056D460`) and the local graph update (`0x00584550`), then the
//! cell-target detach sweep (`0x0070D4A0`). The origin cell (`vt+0xAC`,
//! Location minus 0x80, the north-west cell) then records the type for the
//! overlay draws.
//!
//! Crate (`0x004421A4..0x0044222D`), whether or not the rubble gate passed:
//! for `CrateBeneath=` (`+0x1767`) the origin cell (`vt+0xAC` again) goes to
//! [`crate::sim::crates::place_crate`] (`MapClass::Place_Crate @ 0x0056BEC0`)
//! with powerup 0 (Money) for `CrateBeneathIsMoney=` (`+0x1769`), else `0x14`
//! (random at pickup). The lobby Crates option is not consulted. Every
//! retail `CrateBeneath=` type also sets `LeaveRubble=`; when its rubble art
//! binds, the origin cell already holds the passable rubble overlay. Where the
//! origin is a direct candidate of the placer's nearby-cell search (it projects
//! back to itself, as on flat ground or a level plateau) the search lands
//! there and the crate commit's no-overlay check refuses it, so no crate
//! appears; where higher ground hides the origin, the search may pick a
//! neighbour instead. That outcome composes the ported owners and has not
//! been compared against native execution.
//!
//! Evidence: instruction reading of `0x00441F60..0x0044222D` and its callees
//! named above. The crate tail's draws are the placer's: one Scenario
//! `RandomRanged(0, 0x7FFFFFFE)` for the slot timer when the cell is
//! accepted. No other RNG draws, timer writes or detach calls besides the
//! cell sweep.
//!
//! RESIDUAL: the screen rect AfterDestruction dirties for the origin cell
//! (`0x00442085..0x0044219F`) is presentation; VERA's overlay upsert redraws
//! it.

use crate::rules::foundation::Foundation;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use std::collections::BTreeSet;

use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::light_sources::LightingSources;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::{OreGrowthConfig, OreGrowthState};
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;

use super::gated::{DebugTools, LifecycleTestEvents};
use super::{
    AlphaShapes, FrameChannel, FrameEffects, LoadObjectLifecycle, ObjectPlacementScope,
    ObjectSubstrate, SimSoundEvent, Simulation, WorldMap,
};
use crate::sim::world::sim_navigation_rebuild::publish_cell_and_assign_orphaned_zone;

/// What `BuildingClass::AfterDestruction @ 0x00441F60` reads before its two
/// arms, which [`Simulation::building_after_destruction`] answers.
pub(crate) struct AfterDestruction<'r> {
    pub(super) registry: &'r OverlayTypeRegistry,
    /// The type's foundation when its rubble art answers: the rubble arm
    /// ([`Simulation::leave_building_rubble`]) runs over it.
    pub(super) rubble: Option<&'r Foundation>,
    /// The destroyed type, whose `CrateBeneath=` the crate tail
    /// ([`place_crate_beneath`]) reads.
    object: &'r ObjectType,
}

impl Simulation {
    /// `BuildingClass::AfterDestruction @ 0x00441F60` for a building of
    /// `type_id`: the overlay table and the type it reads, or `None` (neither
    /// arm runs) without them. Its caller then runs the rubble arm
    /// ([`Self::leave_building_rubble`]) over the answered foundation at the
    /// building's north-west cell, and then the crate tail
    /// ([`place_crate_beneath`]).
    #[must_use = "run leave_building_rubble for a rubble foundation, then place_crate_beneath"]
    pub(crate) fn building_after_destruction<'r>(
        &self,
        rules: &'r RuleSet,
        registry: Option<&'r OverlayTypeRegistry>,
        type_id: InternedId,
    ) -> Option<AfterDestruction<'r>> {
        let registry = registry?;
        let object = self.interner.object_type(type_id, rules)?;
        Some(AfterDestruction {
            registry,
            rubble: rules
                .building_rubble_art(&object.id)
                .is_some()
                .then_some(&object.foundation),
            object,
        })
    }

    /// The rubble arm (`0x00441F8A..0x004421A4`).
    pub(super) fn leave_building_rubble(
        &mut self,
        rules: &RuleSet,
        registry: &OverlayTypeRegistry,
        type_id: InternedId,
        foundation: &Foundation,
        origin: (u16, u16),
        effects: &mut FrameEffects<'_>,
    ) {
        let cells: Vec<_> =
            crate::sim::crew_survival::foundation_cells(origin.0, origin.1, foundation).collect();
        // The building is already unmarked, so presence cannot change between
        // cells. Before the first navigation build there is nothing to publish
        // or repair ([`Simulation::publish_recalculated_cells`]).
        let navigation_installed = self.map.path_grid.is_some() || self.map.zone_grid.is_some();
        let blocked = if navigation_installed {
            super::navigation::structure_blocked_among(
                &self.substrate.entities,
                &self.interner,
                rules,
                self.map.resolved_terrain.as_ref(),
                &cells,
            )
        } else {
            BTreeSet::new()
        };
        for cell in cells {
            self.dirty_cells.mark_radar([cell]);
            self.dirty_cells.mark_tactical(cell);
            let (Some(grid), Some(terrain)) = (
                self.map.overlay_grid.as_mut(),
                self.map.resolved_terrain.as_mut(),
            ) else {
                break;
            };
            if !grid.write_rubble_fields(terrain, registry, cell.0, cell.1) {
                continue;
            }
            grid.recalculate_runtime_cell(terrain, registry, cell);
            if navigation_installed {
                publish_cell_and_assign_orphaned_zone(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    &self.interner,
                    &mut self.map.zone_grid,
                    &mut self.map.path_grid,
                    &mut self.map.structure_navigation_cells,
                    self.map.resolved_terrain.as_ref(),
                    self.map.bridge_state.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    rules,
                    cell,
                    Some(&blocked),
                );
            }
            self.stop_all_targeting_cell(cell.0, cell.1, rules, effects);
        }
        if let Some(grid) = self.map.overlay_grid.as_mut() {
            grid.set_rubble_building_type(origin.0, origin.1, type_id);
        }
    }
}

/// The crate tail (`0x004421A4..0x0044222D`), after the rubble arm whether or
/// not it ran: a `CrateBeneath=` type's crate on the origin cell `origin`.
pub(super) fn place_crate_beneath(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &mut ObjectPlacementScope,
    scenario_rng: &mut SimRng,
    native_unique_ids: &mut Option<NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    after: &AfterDestruction<'_>,
    origin: (u16, u16),
) {
    let object = after.object;
    if object.crate_beneath {
        let powerup = object
            .crate_beneath_is_money
            .then_some(crate::rules::powerups::POWERUP_MONEY as u8);
        if let Err(error) = crate::sim::crates::place_crate(
            playfield_bounds,
            playfield_size_height,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            debug_tools,
            object_placement_scope,
            scenario_rng,
            native_unique_ids,
            load_objects,
            lifecycle_test_events,
            sound_events,
            lighting_sources,
            projectiles,
            waves,
            houses,
            map,
            dirty_cells,
            alpha_shapes,
            rules,
            after.registry,
            (origin.0 as i16, origin.1 as i16),
            powerup,
        ) {
            log::error!("CrateBeneath placement failed: {error}");
        }
    }
}
