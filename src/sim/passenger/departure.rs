//! Cargo-head departure owns admission-time size and the complete retry transition.
//!
//! Geometry and mission cadence remain with each production caller. No removed
//! retryable departure escapes this operation: an unsuccessful attempt restores
//! the same head and recorded size before returning. Hospital and DeathEscape
//! explicitly never reattach a removed head. Serialized CargoClass state is unchanged.
//! Native removal: CargoClass::RemoveFirstPassenger @ 0x00473430; retry:
//! AddPassenger @ 0x004733A0. Route-specific compatibility policies below preserve
//! the existing Rust branches; they do not claim uniform native retry semantics.

use super::CarrierLink;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::passenger::remove_gunner;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::{
    FrameEffects, PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, Simulation,
    UninitContext,
};
use crate::util::lepton;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepartureRoute {
    Vehicle,
    LandedAircraft,
    Paradrop,
    /// A building absorber's native Unload path: pop one, try the ordered
    /// eight-cell scan, and prepend the same passenger if placement fails.
    Absorber,
    /// Hospital44B9A8/44B9E0 removes Cargo's head and ignores ExitObject's
    /// return. It neither retries nor reattaches a refused exit.
    Hospital,
    /// A Carryall's drop (`AircraftClass::Carryall_Unload @ 0x00416AF0`):
    /// CargoClass's own removal, so no gunner reset, and a refused Unlimbo
    /// puts the cargo back at the head (`0x00416C4E`).
    Carryall,
    /// A dying Unit's passenger (`UnitClass::ReceiveDamage` `0x00737FD4`,
    /// `FootClass::RemoveFirstPassenger @ 0x004DE710`). Its attempt never
    /// fails: a refused passenger dies instead of re-boarding.
    DeathEscape,
}

/// Phobos `Passengers.SyncOwner.RevertOnExit` effective for a foot transport.
fn transport_sync_owner_revert(sim: &Simulation, rules: &RuleSet, transport_id: u64) -> bool {
    rules.phobos()
        && sim
            .substrate
            .entities
            .get(transport_id)
            .is_some_and(|transport| {
                transport.category() != crate::map::entities::EntityCategory::Structure
                    && sim
                        .object_type(transport.type_ref(), rules)
                        .is_some_and(|object| {
                            object.passengers_sync_owner(rules)
                                && object.passengers_sync_owner_revert_on_exit(rules)
                        })
            })
}

/// Return one passenger to `FootExt::OriginalPassengerOwner`
/// (`Hooks.Transport.cpp:111-118` and `:125-145`). `exit_latch` is set only
/// around the transport-exit call (`:115-117`).
fn revert_passenger_to_original_owner(
    sim: &mut Simulation,
    rules: &RuleSet,
    passenger_id: u64,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
    exit_latch: bool,
) {
    let Some(original) = sim
        .substrate
        .entities
        .get(passenger_id)
        .and_then(|passenger| passenger.seldom.phobos_original_passenger_owner)
    else {
        return;
    };
    let current = sim
        .substrate
        .entities
        .get(passenger_id)
        .map(|passenger| passenger.owner());
    if current == Some(original) {
        return;
    }
    if exit_latch && let Some(passenger) = sim.substrate.entities.get_mut(passenger_id) {
        passenger
            .seldom
            .phobos_revert_on_exit_latch
            .record_owner_change(true);
    }
    sim.change_owner_with_rules(passenger_id, original, rules, registry, effects);
    if exit_latch && let Some(passenger) = sim.substrate.entities.get_mut(passenger_id) {
        passenger
            .seldom
            .phobos_revert_on_exit_latch
            .record_owner_change(false);
    }
}

/// `UnitClass_ReceiveDamage_Cargo_SyncOwner` (`0x737F80`,
/// `Hooks.Transport.cpp:125-145`): return every passenger with a recorded
/// owner before the dying transport releases or kills its cargo.
pub(crate) fn revert_dying_transport_passenger_owners(
    sim: &mut Simulation,
    rules: &RuleSet,
    transport_id: u64,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    if !transport_sync_owner_revert(sim, rules, transport_id) {
        return;
    }
    let passengers: Vec<u64> = sim
        .substrate
        .entities
        .get(transport_id)
        .and_then(|transport| transport.passenger_role().cargo())
        .map(|cargo| cargo.passengers().to_vec())
        .unwrap_or_default();
    for passenger in passengers {
        revert_passenger_to_original_owner(sim, rules, passenger, registry, effects, false);
    }
}

/// The phase which refused departure, rather than a caller-owned rollback plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepartureFailure {
    NoCargo,
    MissingPassenger,
    NotReady,
    Placement,
    GroundReveal(RevealOutcome),
    ParachuteAttach,
    ParachuteReveal(RevealOutcome),
}

/// Run one complete cargo-head attempt. Only the passenger ID is exposed to the
/// placement operation; admission-time size and head restoration stay here.
pub fn depart_cargo_head(
    sim: &mut Simulation,
    rules: &RuleSet,
    transport_id: u64,
    route: DepartureRoute,
    attempt: impl FnOnce(&mut Simulation, u64, &mut FrameEffects<'_>) -> Result<(), DepartureFailure>,
    effects: &mut FrameEffects<'_>,
) -> Result<(), DepartureFailure> {
    let (removed, emptied) = {
        let transport = sim
            .substrate
            .entities
            .get_mut(transport_id)
            .ok_or(DepartureFailure::NoCargo)?;
        let cargo = transport
            .passenger_role_mut()
            .cargo_mut()
            .ok_or(DepartureFailure::NoCargo)?;
        let removed = cargo.unload_first();
        // FUN_004DE710's empty-hold weapon reset occurs before placement for
        // these callers. Paradrop does not call RemoveGunner.
        let emptied = matches!(
            route,
            DepartureRoute::Vehicle | DepartureRoute::LandedAircraft | DepartureRoute::DeathEscape
        ) && cargo.is_empty();
        (removed, emptied)
    };
    // Phobos `FootClass_LeaveTransport` (`0x4DE722`,
    // `Ext/Techno/Hooks.Transport.cpp:91-122`) runs after
    // `CargoClass::RemoveFirstPassenger` (`0x4DE71D -> 0x473430`) and before
    // the native Gunner check / `RemoveGunner` call (`0x4DE724..0x4DE742`).
    if let Some((passenger_id, _)) = removed
        && matches!(
            route,
            DepartureRoute::Vehicle
                | DepartureRoute::LandedAircraft
                | DepartureRoute::Paradrop
                | DepartureRoute::DeathEscape
        )
        && transport_sync_owner_revert(sim, rules, transport_id)
    {
        revert_passenger_to_original_owner(sim, rules, passenger_id, None, effects, true);
    }
    if emptied {
        // Foot4DE710 also calls the empty-hold reset when RemoveFirst returns
        // null. Keep that lifecycle effect before reporting NoCargo.
        remove_gunner(
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.houses,
            &mut sim.power_states,
            rules,
            transport_id,
            removed.map(|(id, _)| id),
        );
    }
    let (passenger_id, passenger_size) = removed.ok_or(DepartureFailure::NoCargo)?;
    if route == DepartureRoute::Hospital
        && let Some(passenger) = sim.substrate.entities.get_mut(passenger_id)
    {
        passenger.passenger_role_mut().clear_carrier_relation();
    }
    // A failed Unlimbo re-attaches the passenger with `+0x82` untouched
    // (CargoClass::AddPassenger 0x004733A0 does not write it); only a
    // successful unload clears it (`0x0073DB98`). Departure never touches
    // Transporter (`+0x11C`, `PassengerRole::transporter`).
    let prior = sim
        .substrate
        .entities
        .get(passenger_id)
        .and_then(|passenger| passenger.passenger_role().carrier_link());
    let link = CarrierLink::new(transport_id, prior.is_some_and(|link| link.open_topped()));
    let result = attempt(sim, passenger_id, effects);
    // Wasm module `TransportExited` and `PassengerRemoved` (RFC 0001
    // appendix 4.3), once the route placed the passenger.
    if result.is_ok() {
        for event in ModuleEvent::passenger_removed(transport_id, passenger_id, passenger_size) {
            sim.raise_module_event(rules, effects, event);
        }
    }
    // The retry: the passenger's link (`restore_departure_link`), then
    // AddPassenger (`0x004733A0`) with its Limbo of the passenger, and what
    // follows it (`restore_departure_hold`).
    if let Err(&failure) = result.as_ref()
        && route != DepartureRoute::Hospital
    {
        if failure.already_revealed() {
            // Defensive legacy repair of an already-broken cargo/limbo invariant.
            let _ = sim.techno_limbo_with_context(
                passenger_id,
                UninitContext::new(rules).with_effects(effects),
            );
        }
        restore_departure_link(&mut sim.substrate, link, passenger_id, route, failure);
        let _ = sim.techno_limbo_with_context(
            passenger_id,
            UninitContext::new(rules).with_effects(effects),
        );
        restore_departure_hold(
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.substrate,
            &sim.houses,
            rules,
            link.transport_id(),
            passenger_id,
            passenger_size,
            route,
            failure,
        );
    }
    result
}

impl DepartureFailure {
    /// A reveal that found the passenger already revealed: before its retry,
    /// [`depart_cargo_head`] Limbos the passenger once more.
    fn already_revealed(self) -> bool {
        matches!(
            self,
            Self::GroundReveal(RevealOutcome::AlreadyRevealed)
                | Self::ParachuteReveal(RevealOutcome::AlreadyRevealed)
        )
    }

    /// A ground departure's answer from the Reveal its caller made with
    /// [`release_unloading_passenger`]'s request: `Ok` once the passenger is
    /// revealed, else [`Self::GroundReveal`] with the outcome.
    pub(crate) fn from_ground_reveal(outcome: RevealOutcome) -> Result<(), Self> {
        match outcome {
            RevealOutcome::Revealed { .. } => Ok(()),
            other => Err(Self::GroundReveal(other)),
        }
    }
}

/// A refused departure's passenger before the retry's Limbo and AddPassenger,
/// which [`depart_cargo_head`] makes after this: by route and failure phase,
/// its radio contacts cleared, its parachute fall finished and its carrier
/// link put back.
fn restore_departure_link(
    substrate: &mut ObjectSubstrate,
    link: CarrierLink,
    passenger_id: u64,
    route: DepartureRoute,
    failure: DepartureFailure,
) {
    match route {
        DepartureRoute::Paradrop => match failure {
            DepartureFailure::MissingPassenger => substrate.clear_radio_contacts_for(passenger_id),
            DepartureFailure::NotReady | DepartureFailure::Placement => {}
            DepartureFailure::ParachuteAttach | DepartureFailure::ParachuteReveal(_) => {
                substrate.clear_radio_contacts_for(passenger_id);
                if let Some(passenger) = substrate.entities.get_mut(passenger_id) {
                    if matches!(failure, DepartureFailure::ParachuteReveal(_)) {
                        passenger.finish_fall();
                    }
                    passenger.passenger_role_mut().set_carrier_link(link);
                }
            }
            DepartureFailure::NoCargo | DepartureFailure::GroundReveal(_) => {
                unreachable!("invalid paradrop departure phase")
            }
        },
        DepartureRoute::DeathEscape | DepartureRoute::Hospital => {
            unreachable!("this departure route never reattaches its passenger")
        }
        DepartureRoute::Vehicle
        | DepartureRoute::LandedAircraft
        | DepartureRoute::Absorber
        | DepartureRoute::Carryall => {
            assert!(
                matches!(
                    failure,
                    DepartureFailure::MissingPassenger
                        | DepartureFailure::Placement
                        | DepartureFailure::GroundReveal(_)
                ),
                "invalid ground departure phase"
            );
            if let Some(passenger) = substrate.entities.get_mut(passenger_id) {
                passenger.passenger_role_mut().set_carrier_link(link);
            }
        }
    }
}

/// The retry's AddPassenger (`0x004733A0`) after its Limbo of the passenger,
/// which [`depart_cargo_head`] makes first: the passenger goes back to the
/// head of `transport_id`'s hold with its recorded size. Then an absorber
/// forgets the passenger's discovery, and a vehicle, or a landed aircraft
/// refused before Reveal, takes it as its gunner (Scenario RNG).
fn restore_departure_hold(
    interner: &StringInterner,
    session: &ScenarioSession,
    scenario_rng: &mut SimRng,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    rules: &RuleSet,
    transport_id: u64,
    passenger_id: u64,
    passenger_size: f64,
    route: DepartureRoute,
    failure: DepartureFailure,
) {
    let _ = super::add_cargo_passenger_chain(
        &mut substrate.entities,
        transport_id,
        &[(passenger_id, passenger_size)],
    );
    if route == DepartureRoute::Absorber {
        // Mission_Unload's failed Unlimbo path first re-adds the passenger,
        // then dispatches infantry vtable+0x11C (`TechnoClass::
        // ClearDiscoveryOnConceal @ 0x006F4A40`), which preserves the
        // discovery latch for human-controlled owners and clears it for AI.
        Simulation::techno_clear_discovery_on_conceal(session, substrate, houses, passenger_id);
    }
    // Vehicle failures always re-adopt the current passenger's IFVMode. The
    // landed-aircraft compatibility path did so only before Reveal; retain that
    // distinction instead of restoring a saved override or unifying failure tails.
    if route == DepartureRoute::Vehicle
        || (route == DepartureRoute::LandedAircraft
            && !matches!(failure, DepartureFailure::GroundReveal(_)))
    {
        super::receive_gunner(
            interner,
            session,
            scenario_rng,
            substrate,
            houses,
            rules,
            transport_id,
            passenger_id,
        );
    }
}

/// The spot a caller already placed the passenger in at an exit cell: the
/// passenger's `sub_cell` offset inside `(rx, ry)` at level `z`.
pub fn exit_cell_position(
    entities: &EntityStore,
    passenger_id: u64,
    rx: u16,
    ry: u16,
    z: u8,
) -> RevealPosition {
    let sub_cell = entities
        .get(passenger_id)
        .and_then(|passenger| passenger.sub_cell());
    let (sub_x, sub_y) = lepton::subcell_lepton_offset(sub_cell);
    RevealPosition::new(rx, ry, z, None, sub_x, sub_y)
}

/// [`depart_cargo_head`] for a test outside the simulation: the head leaves
/// at exit cell `(rx, ry)` and level `z` ([`exit_cell_position`]), revealed
/// as a caller that raised A8E7AC reveals it ([`reveal_unloaded_passenger`]).
#[cfg(any(test, feature = "test-support"))]
pub fn depart_cargo_head_at_for_test(
    sim: &mut Simulation,
    rules: &RuleSet,
    transport_id: u64,
    route: DepartureRoute,
    rx: u16,
    ry: u16,
    z: u8,
) -> Result<(), DepartureFailure> {
    depart_cargo_head(
        sim,
        rules,
        transport_id,
        route,
        |sim, passenger, _| {
            let position = exit_cell_position(&sim.substrate.entities, passenger, rx, ry, z);
            reveal_unloaded_passenger(
                sim,
                rules,
                transport_id,
                passenger,
                position,
                PlacementEvidence::MarkSucceeded,
                None,
                &mut FrameEffects::default(),
            )
        },
        &mut FrameEffects::default(),
    )
}

/// A cargo passenger's release for its Reveal at `position` under the
/// caller's Unlimbo evidence: the passenger's role is cleared here, and the
/// answer is the request the caller then makes that Reveal with
/// ([`Simulation::try_reveal_entity_with_context`], whose outcome
/// [`DepartureFailure::from_ground_reveal`] reads). A caller that raises
/// A8E7AC around the Unlimbo (Mission_Unload `0x0073DA48..0x0073DB79`, the
/// absorber `0x0044DA40..0x0044DB9D`) skips Object's class +1AC query
/// (`0x005F4F1B..0x005F4F22`) and passes `MarkSucceeded`. The landed aircraft
/// raises none and passes the class admission
/// ([`crate::sim::world::unlimbo_class_entry`]). The shared admitted Unlimbo
/// owns barrel elevation, Techno6F6ED2 spatial threat publication and
/// Foot4D72F4's type coefficient copy before departure queues its Move.
/// Original reader/kernel and coefficient-copy execution:
/// tools/spatial_oracle/astar_threat_inputs.json and astar_mtnk_inputs.json.
#[must_use = "try_reveal_entity_with_context the passenger with it, then from_ground_reveal"]
pub(crate) fn release_unloading_passenger(
    entities: &mut EntityStore,
    transport_id: u64,
    passenger_id: u64,
    position: RevealPosition,
    placement: PlacementEvidence,
) -> RevealRequest {
    if let Some(passenger) = entities.get_mut(passenger_id) {
        debug_assert_eq!(
            passenger.passenger_role().inside_transport_id(),
            Some(transport_id)
        );
        passenger.passenger_role_mut().clear_carrier_relation();
    }
    RevealRequest {
        position,
        placement,
        logic_eligible: true,
    }
}

/// For tests: [`release_unloading_passenger`], its Reveal and
/// [`DepartureFailure::from_ground_reveal`], as the production unloads make
/// them in their departure attempts: `transport_unload`'s
/// `eject_head_passenger`, `building_mission_unload_absorber` and
/// `eject_from_aircraft`, and [`Simulation::carryall_unload`].
#[cfg(any(test, feature = "test-support"))]
pub fn reveal_unloaded_passenger(
    sim: &mut Simulation,
    rules: &RuleSet,
    transport_id: u64,
    passenger_id: u64,
    position: RevealPosition,
    placement: PlacementEvidence,
    unlimbo_facing: Option<u8>,
    effects: &mut FrameEffects<'_>,
) -> Result<(), DepartureFailure> {
    let request = release_unloading_passenger(
        &mut sim.substrate.entities,
        transport_id,
        passenger_id,
        position,
        placement,
    );
    let outcome = sim.try_reveal_entity_with_context(
        passenger_id,
        request,
        UninitContext::new(rules)
            .with_effects(effects)
            .with_unlimbo_facing(unlimbo_facing),
    );
    DepartureFailure::from_ground_reveal(outcome)
}
