//! Phobos `DropCrate=`: a techno that leaves a fixed crate on the cell it is
//! destroyed on.
//!
//! ```ini
//! DropCrate=          ; Nullable<Powerup>, unset   Ext/TechnoType/Body.cpp:1446
//! ```
//!
//! `TechnoExt::GetDropCrateIndex` (`Ext/Techno/Body.Internal.cpp:275-299`)
//! answers the type's `[Powerups]` slot. The two destruction hooks,
//! `TechnoClass::RegisterDestruction` (`0x702E4E`) and the Chronoshift path
//! (`0x70337D`), then call `TechnoExt::TryToCreateCrate` (`Ext/Techno/Hooks.cpp:667-703`):
//!
//! ```cpp
//! const int nSelectedPowerup = TechnoExt::GetDropCrateIndex(pVictim);
//! if (nSelectedPowerup >= 0)
//!     TechnoExt::TryToCreateCrate(pVictim->Location, static_cast<Powerup>(...));
//! ```
//!
//! `TryToCreateCrate` (`Ext/Techno/Body.cpp:579-656`) converts the location to
//! its cell and scans outward in rings of `currentRange = 0..10` — the upper
//! line `y - r` left to right, the lower line `y + r`, then the left and right
//! columns between them — calling `MapClass::PlacePowerupCrate` at each cell
//! until one accepts. VERA's [`crate::sim::crates::place_crate`] is that
//! 0x0056BEC0 callee, so the scan is the only new body here.

use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::ore_growth::{OreGrowthConfig, OreGrowthState};
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::gated::{DebugTools, LifecycleTestEvents};
use crate::sim::world::{
    AlphaShapes, FrameChannel, LoadObjectLifecycle, ObjectPlacementScope, ObjectSubstrate,
    SimSoundEvent, Simulation, WorldMap,
};

/// `TechnoExt::TryToCreateCrate`'s ring limit (`Ext/Techno/Body.cpp:579`).
const DROP_CRATE_CELL_RANGE: i16 = 10;

impl Simulation {
    /// `TechnoExt::GetDropCrateIndex` plus `TryToCreateCrate`, run from the
    /// destruction transaction (`TechnoClass::RegisterDestruction`, hook
    /// `0x702E4E`, `Ext/Techno/Hooks.cpp:667-686`).
    pub(crate) fn drop_crate_on_destruction(
        &mut self,
        victim_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) {
        drop_crate_on_destruction(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &self.debug_tools,
            &mut self.object_placement_scope,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.load_objects,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.lighting_sources,
            &mut self.projectiles,
            &self.houses,
            &mut self.map,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            registry,
            victim_id,
        );
    }

    /// `TActionExt::SetDropCrate` (`Ext/TAction/Body.cpp:690-720`), action
    /// 600: every techno carrying a tag whose trigger chain lists a trigger
    /// typed `trigger_type_id` takes `DropCrate = value`; a value of `1` also
    /// stores the action's `Param3` as `DropCrateType`.
    pub(crate) fn phobos_set_drop_crate(
        &mut self,
        trigger_type_id: &str,
        value: i32,
        crate_type: i32,
    ) {
        phobos_set_drop_crate(
            &mut self.substrate.entities,
            &self.trigger_runtime,
            trigger_type_id,
            value,
            crate_type,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn drop_crate_on_destruction(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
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
    native_unique_ids: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    victim_id: u64,
) {
    if !rules.phobos() {
        return;
    }
    let Some(registry) = registry else {
        return;
    };
    let Some((type_ref, cell, instance, instance_type)) =
        substrate.entities.get(victim_id).map(|victim| {
            let location =
                crate::sim::movement::ground_pose::position_world_coord(&victim.position);
            (
                victim.type_ref(),
                (
                    crate::util::lepton::lepton_to_cell_packed(location.x),
                    crate::util::lepton::lepton_to_cell_packed(location.y),
                ),
                victim.phobos_drop_crate(),
                victim.phobos_drop_crate_type(),
            )
        })
    else {
        return;
    };
    let type_slot = interner
        .object_type(type_ref, rules)
        .and_then(|object| object.phobos_techno_extras.drop_crate)
        .map(|slot| slot as i32);
    let Some(powerup) = drop_crate_index(instance, instance_type, type_slot) else {
        return;
    };
    for range in 0..DROP_CRATE_CELL_RANGE {
        let mut place = |x: i16, y: i16| -> bool {
            match crate::sim::crates::place_crate(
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
                houses,
                map,
                dirty_cells,
                alpha_shapes,
                rules,
                registry,
                (x, y),
                Some(powerup as u8),
            ) {
                Ok(placed) => placed,
                Err(error) => {
                    log::error!("DropCrate placement failed: {error}");
                    false
                }
            }
        };
        for offset in -range..=range {
            if place(cell.0.wrapping_add(offset), cell.1.wrapping_sub(range)) {
                return;
            }
        }
        for offset in -range..=range {
            if place(cell.0.wrapping_add(offset), cell.1.wrapping_add(range)) {
                return;
            }
        }
        for offset in (-range + 1)..range {
            if place(cell.0.wrapping_sub(range), cell.1.wrapping_add(offset)) {
                return;
            }
        }
        for offset in (-range + 1)..range {
            if place(cell.0.wrapping_add(range), cell.1.wrapping_add(offset)) {
                return;
            }
        }
    }
}

fn phobos_set_drop_crate(
    entities: &mut EntityStore,
    trigger_runtime: &TriggerRuntime,
    trigger_type_id: &str,
    value: i32,
    crate_type: i32,
) {
    let mut ordinal = 0;
    while ordinal < entities.techno_registry_len() {
        let Some(id) = entities.techno_registry_at(ordinal) else {
            ordinal += 1;
            continue;
        };
        ordinal += 1;
        // `pTechno->AttachedTag` then the tag's `FirstTrigger` chain.
        let Some(tag) = trigger_runtime.object_tag(id) else {
            continue;
        };
        if !trigger_runtime.tag_carries_trigger_type(tag, trigger_type_id) {
            continue;
        }
        if let Some(entity) = entities.get_mut(id) {
            entity.set_phobos_drop_crate(value, crate_type);
        }
    }
}

/// `TechnoExt::GetDropCrateIndex` (`Ext/Techno/Body.Internal.cpp:275-299`):
/// an instance override wins whenever it is set (`>= 0`); only `1` answers the
/// stored slot, anything else answers "none". Without an override the type
/// key's slot is the answer.
fn drop_crate_index(instance: i32, instance_type: i32, type_slot: Option<i32>) -> Option<i32> {
    if instance >= 0 {
        if instance == 1 && instance_type >= 0 {
            return Some(instance_type);
        }
        return None;
    }
    type_slot
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "phobos_drop_crate_tests.rs"]
mod tests;
