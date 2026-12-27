//! UnitClass Mission_Harvest73E5E0, selected by the common Foot/Unit
//! mission dispatcher on committed Harvest10. MissionCom owns the FSM cursor;
//! this body commits its effects and returns the delay to the dispatcher's
//! single MissionClass5B3060 timer epilogue.
//!
//! Native executable rows: tools/spatial_oracle/harvest_field.json and
//! refinery_dock.json. Productive states return one frame; other search/return
//! exits use the existing Rate + Scenario RandomRanged(0,2) owner. A scan miss
//! returns 105 without drawing. The slave-master prologue73E5E9 runs returned
//! slaves before its Rate tail; a non-harvester returns450 at73E62F.
//!
//! The state step ([`process_miner`]) takes the owners it uses. What it
//! cannot do itself it asks of [`harvest_mission_step`], the first caller
//! holding the world ([`MinerAsk`]): applying the notes its last call left,
//! such as a class setter's, or a Wasm module's word on a Scan_For_Tiberium
//! answer. The step then goes on where it asked, with the same snapshot, so
//! the order is gamemd's.

use crate::rules::overlay_types::{OverlayTypeRegistry, TiberiumImageError};
use crate::rules::ruleset::RuleSet;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

// Read only by the debug-build cursor assertion below.
#[cfg(debug_assertions)]
use super::MinerState;
use super::miner_system::{
    HarvestCellThen, MinerAsk, MinerAt, MinerSnapshot, build_miner_snapshot, commit_miner_snapshot,
    process_miner,
};

/// One Unit Mission_Harvest73E5E0 call. Timer admission and its epilogue
/// belong to the common dispatcher, not this handler.
pub fn mission_harvest(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    id: u64,
    frame_effects: &mut FrameEffects<'_>,
) -> Result<Option<i32>, TiberiumImageError> {
    let Some((entity, status)) = sim.substrate.entities.get_with_status(id) else {
        return Ok(None);
    };
    if status.is_dying() {
        return Ok(None);
    }
    // The slave-master arm precedes the real-harvester gate in original
    //73E5E9..73E62F. A Slave Miner component is only an order marker.
    let slave_master = sim.substrate.slave_managers.get(id).is_some()
        && sim
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.resource_destination && object.resource_gatherer);
    if slave_master {
        sim.handle_returned_slaves(id, rules, frame_effects);
        return Ok(Some(Simulation::mission_rate_epilogue_for(
            &mut sim.scenario_rng,
            &sim.substrate,
            rules,
            id,
            crate::sim::mission::MissionType::Harvest,
        )));
    }
    if !entity.is_harvester(sim.miner(id)) {
        return Ok(Some(450));
    }
    let Some(mut snap) = build_miner_snapshot(&sim.substrate.entities, &sim.substrate.miners, id)
    else {
        return Ok(None);
    };
    let result = harvest_mission_step(sim, rules, overlay_registry, &mut snap, frame_effects);
    // Snapshot fields written before a failing resource read remain native
    // state; do not roll them back or run the mission timer epilogue.
    let delay = snap.dispatch_delay;
    commit_miner_snapshot(&mut sim.substrate, snap);
    result?;
    Ok(Some(delay))
}

/// The state step from dispatch entry to its end, answering what it asks of
/// the world on the way ([`MinerAsk`]) and stepping again where it asked.
fn harvest_mission_step(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    snap: &mut MinerSnapshot,
    frame_effects: &mut FrameEffects<'_>,
) -> Result<(), TiberiumImageError> {
    // Cursor sanity (debug-only, never hashed): the working cursor must have
    // decoded from the entity's handler state — pins the cursor round-trip the
    // substate-authority flip relies on.
    #[cfg(debug_assertions)]
    if let Some(mission) = sim.substrate.entities.mission(snap.entity_id) {
        debug_assert_eq!(
            MinerState::from_cursor(mission.handler_state())
                .unwrap_or(MinerState::SearchOre),
            snap.state,
            "Harvest dispatch entry: entity {} working cursor must equal the \
             decoded MissionCom.handler_state",
            snap.entity_id,
        );
    }

    let state_before = snap.state;
    let mut at = MinerAt::Enter;
    loop {
        at = match process_miner(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.production,
            &sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &sim.debug_tools,
            &sim.object_placement_scope,
            &mut sim.scenario_rng,
            &sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &*sim.team_script_vm,
            &mut sim.houses,
            &mut sim.map,
            &mut sim.dirty_cells,
            &sim.ares_firestorm,
            &sim.ares_tunnels,
            &sim.trigger_runtime,
            rules,
            overlay_registry,
            snap,
            at,
        )? {
            MinerAsk::Done => break,
            // What the step's last call left, applied right after it.
            MinerAsk::Drain(next) => {
                sim.apply_call_follow_ups(rules, frame_effects);
                next
            }
            // Wasm module `HarvestCell` on the scan's answer
            // (`ext_modules::control`), asked right after the scan.
            MinerAsk::HarvestCell { native, then } => {
                let answer = crate::sim::ext_modules::harvest_cell_ask(
                    &sim.trigger_runtime,
                    snap.entity_id,
                    native,
                )
                .and_then(|ask| sim.decide(rules, ask).answer);
                // An unrelated trigger may exist. Only an actual decision
                // overrides the retry, including an explicit refusal.
                let native = if answer.is_none()
                    && native.is_none()
                    && matches!(then, HarvestCellThen::Looking)
                {
                    super::no_ore_rescan::OreReach::new(
                        sim.playfield_bounds(),
                        sim.playfield_size_height(),
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.substrate.occupancy,
                        &sim.terrain_objects,
                        &sim.map,
                        rules,
                        overlay_registry,
                    )
                    .refinery_ore_after_miss(
                        &sim.houses,
                        sim.session.rule_policy(),
                        &*sim.team_script_vm,
                        &sim.ext_modules,
                        snap.entity_id,
                    )
                } else {
                    native
                };
                then.resume(crate::sim::ext_modules::harvest_cell_answer(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    native,
                    answer,
                ))
            }
        };
    }
    if state_before != snap.state {
        log::debug!(
            "MINER {} state: {:?} → {:?} pos=({},{}) cargo={} stage={}",
            snap.entity_id,
            state_before,
            snap.state,
            snap.rx,
            snap.ry,
            snap.miner.cargo().len(),
            sim.substrate
                .entities
                .stage(snap.entity_id)
                .map_or(0, |stage| stage.value()),
        );
    }
    Ok(())
}
