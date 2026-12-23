//! Locomotor power: the flag, the edges that drive it, and its one effect.
//!
//! ## The native shape
//!
//! Power is a plain byte on the locomotor instance (`+0xC` of the
//! interface). The base `Power_On` (`0x0055A8F0`) writes 1, the base
//! `Power_Off` (`0x0055A910`) writes 0 and `Is_Powered` (`0x0055A930`) reads
//! it back; both setters then re-dispatch ILoco+60, returning the new flag.
//! The base setters stop nothing and keep the destination. Every family
//! keeps the base Power_On; Hover and Fly override Power_Off
//! ([`locomotor_power_off`]):
//! a powered Hover (its byte, or any height) spins down and a moving one
//! stops; a moving Fly spins and stops.
//!
//! The flag itself lives on [`LocomotorState`]; this module owns the
//! documentation of *when* it moves and what reads it, because that is the part
//! worth keeping in one place.
//!
//! ## The edges, and where they are wired
//!
//! Every one of these was read off a callsite whose receiver is the locomotor
//! interface on the host, not some other object's vtable:
//!
//! | edge | direction | wired in |
//! |---|---|---|
//! //! | bunker sell/death release4593A0 | on | `docking::bunker_link::release_sell_destroy` |
//! | bunker normal release4595C0 | on | `docking::bunker_link::release_normal` |
//! | Unit destination tail742F48, on a repair/bunker building's ground cell | on | `track_path::unit_destination_power_on` |
//! | depot MissionRepair44B780 pending admission / servicing / state1 release | on / off / on | `docking::building_dock::mission_repair` |
//! | Unit PerCell dock arrival73A52B | off | `movement::per_cell::unit_dock_now` |
//! | Deactivate70FD0B / Reactivate70FC15 (Robot Tanks) | off / on | `sim::powered_unit` |
//!
//! Both bunker calls dispatch ILoco+58 (Power_On55A8F0), before Force_Track
//! and the caller's separate speed write. The building+2E4 link gates them;
//! its only non-null producer is bunker installation. The old harvester label
//! on4595C0 does not make it a refinery release path.
//!
//! Ordinary Unit741970 orders on cells without a repair/bunker building keep
//! the byte (tools/spatial_oracle/track_order_path power rows). Its shared
//! tail powers on before Foot4D94B0 when Object5F6960's raw current cell has
//! a UnitRepair/Bunker building and lacks high-bridge flag0x100. Same-Nav,
//! deployment refusal and the accepted depot handshake return before that
//! tail. Executable controls: building_repair.depot_service.{json,md}.
//! Repair state0 admission failure restores power at44C808; state1's
//! NEED_MOVE failure restores an unpowered contact at44C61B. The same corpus
//! compares both fallbacks and their distance/moving/powered controls.
//! Infantry51AA40 has no PowerOn. A deploy-powered-off unit is powered on by
//! its undeploy, and a bunkered one by its release.
//!
//! ## The observable effects
//!
//! **Hover.** An unpowered hover locomotor stops producing lift and sinks to the
//! ground. **Fly.** An unpowered Fly falls and takes no further Process step
//! (`0x004CD6B1`, `0x004CCBC4`), and turns while it spins (`0x004CE5A0`).
//! Every other family ignores the flag. That asymmetry is native, not a
//! shortcut.
//!
//! ## Frequency
//!
//! A Robot Tank (stock ROBO, a Hover) is unpowered for as long as it is
//! offline (`sim::powered_unit`): every Robot Tank of a house whose Robot
//! Control Center loses power or is lost settles and spins down. EMP-driven
//! power is not modelled here. Deployment and ordinary depot servicing
//! produce the other flag changes; depot departure reaches the shared Unit
//! setter's current-cell power-on gate.
//!
//! ## Explicitly out of scope
//!
//! EMP-drives-power; anything reading ion
//! sensitivity, ion storms or the special-flags ion path; any lightning-storm to
//! locomotor-power coupling.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sibling movement state only.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::fly_power_off;
use crate::sim::world::gated::LifecycleTestEvents;

/// ILocomotion+0x5C, `Power_Off`, on `id`'s active locomotor: Hover's
/// override (`0x00516BF0`, [`Self::hover_power_off`]), Fly's
/// (`0x004CFD20`, [`crate::sim::world::fly_orders::fly_power_off`], then the base flag write) or
/// the base (`0x0055A910`). Fly's spins only a moving Fly: stock play
/// reaches it only for a mod's Fly Unit at its dock arrival (the depot
/// powers off only a still one), and that owner spins without the stop
/// (`fly_stop_order`'s residual); Ares EMP's Deactivate reaches it for
/// an aircraft at height 0. A Fly whose stop left the world a follow-up
/// leaves the flag write behind it.
pub(crate) fn locomotor_power_off(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    lifecycle_test_events: &mut LifecycleTestEvents,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) {
    if crate::sim::world::Simulation::hover_power_off(
        &mut *rng,
        &mut *substrate,
        resolved_terrain,
        id,
    ) {
        return;
    }
    if fly_power_off(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &mut substrate.entities,
        &substrate.spawn_managers,
        &mut substrate.call_follow_ups,
        &substrate.voxel_anims,
        interner,
        terrain_objects,
        session,
        rng,
        lifecycle_test_events,
        teams,
        houses,
        zone_grid,
        path_grid,
        resolved_terrain.as_ref(),
        overlays,
        id,
        rules,
    ) {
        return;
    }
    if let Some(locomotor) = substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
    {
        locomotor.power_off();
    }
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::movement::locomotor::LocomotorState;

    /// The base Power_Off is not a stop: it touches the flag and nothing
    /// else, so a destination already installed survives.
    #[test]
    fn powering_off_does_not_disturb_the_rest_of_the_locomotor() {
        let mut state = LocomotorState::for_test_kind(LocomotorKind::Drive);
        let before = state.clone();
        state.power_off();

        assert_eq!(state.active_kind(), before.active_kind());
        assert_eq!(state.layer(), before.layer());
        assert_eq!(state.piggyback(), before.piggyback());
    }
}
