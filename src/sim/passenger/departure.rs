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
use crate::sim::passenger::remove_gunner;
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
    // FUN_004DE710's empty-hold weapon reset occurs before placement for these
    // callers. Paradrop does not call RemoveGunner.
    let emptied = matches!(
        route,
        DepartureRoute::Vehicle | DepartureRoute::LandedAircraft | DepartureRoute::DeathEscape
    ) && cargo.is_empty();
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
    let link = CarrierLink {
        transport_id,
        open_topped: prior.is_some_and(|link| link.open_topped),
    };
    let result = attempt(sim, passenger_id, effects);
    // Wasm module `TransportExited` and `PassengerRemoved` (RFC 0001
    // appendix 4.3), once the route placed the passenger.
    if result.is_ok() {
        for event in ModuleEvent::passenger_removed(transport_id, passenger_id, passenger_size) {
            sim.raise_module_event(rules, effects, event);
        }
    }
    if let Err(failure) = result.as_ref()
        && route != DepartureRoute::Hospital
    {
        restore_departure(
            sim,
            rules,
            link,
            passenger_id,
            passenger_size,
            route,
            *failure,
            effects,
        );
    }
    result
}

fn restore_departure(
    sim: &mut Simulation,
    rules: &RuleSet,
    link: CarrierLink,
    passenger_id: u64,
    passenger_size: f64,
    route: DepartureRoute,
    failure: DepartureFailure,
    effects: &mut FrameEffects<'_>,
) {
    let reveal_outcome = match failure {
        DepartureFailure::GroundReveal(outcome) | DepartureFailure::ParachuteReveal(outcome) => {
            Some(outcome)
        }
        _ => None,
    };
    if reveal_outcome == Some(RevealOutcome::AlreadyRevealed) {
        // Defensive legacy repair of an already-broken cargo/limbo invariant.
        let _ = sim.techno_limbo_with_context(
            passenger_id,
            UninitContext::new(rules).with_effects(effects),
        );
    }
    match route {
        DepartureRoute::Paradrop => match failure {
            DepartureFailure::MissingPassenger => {
                sim.substrate.clear_radio_contacts_for(passenger_id)
            }
            DepartureFailure::NotReady | DepartureFailure::Placement => {}
            DepartureFailure::ParachuteAttach | DepartureFailure::ParachuteReveal(_) => {
                sim.substrate.clear_radio_contacts_for(passenger_id);
                if let Some(passenger) = sim.substrate.entities.get_mut(passenger_id) {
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
            if let Some(passenger) = sim.substrate.entities.get_mut(passenger_id) {
                passenger.passenger_role_mut().set_carrier_link(link);
            }
        }
    }
    let transport_id = link.transport_id;
    let _ = sim.add_cargo_passenger_chain(
        transport_id,
        &[(passenger_id, passenger_size)],
        UninitContext::new(rules).with_effects(effects),
    );
    if route == DepartureRoute::Absorber {
        // Mission_Unload's failed Unlimbo path first re-adds the passenger,
        // then dispatches infantry vtable+0x11C (`TechnoClass::
        // ClearDiscoveryOnConceal @ 0x006F4A40`), which preserves the
        // discovery latch for human-controlled owners and clears it for AI.
        Simulation::techno_clear_discovery_on_conceal(
            &sim.session,
            &mut sim.substrate,
            &sim.houses,
            passenger_id,
        );
    }
    // Vehicle failures always re-adopt the current passenger's IFVMode. The
    // landed-aircraft compatibility path did so only before Reveal; retain that
    // distinction instead of restoring a saved override or unifying failure tails.
    if route == DepartureRoute::Vehicle
        || (route == DepartureRoute::LandedAircraft
            && !matches!(failure, DepartureFailure::GroundReveal(_)))
    {
        super::receive_gunner(
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.substrate,
            &sim.houses,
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

/// Reveal a cargo passenger at `position` under the caller's Unlimbo
/// evidence. A caller that raises A8E7AC around the Unlimbo (Mission_Unload
/// `0x0073DA48..0x0073DB79`, the absorber `0x0044DA40..0x0044DB9D`) skips
/// Object's class +1AC query (`0x005F4F1B..0x005F4F22`) and passes
/// `MarkSucceeded`. The landed aircraft raises none and passes the class
/// admission ([`Simulation::unlimbo_class_entry`]). The passenger's role is
/// cleared here. The shared admitted Unlimbo owns barrel elevation,
/// Techno6F6ED2 spatial threat publication and Foot4D72F4's type coefficient
/// copy before departure queues its Move. Original reader/kernel and
/// coefficient-copy execution: tools/spatial_oracle/astar_threat_inputs.json
/// and astar_mtnk_inputs.json.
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
    if let Some(passenger) = sim.substrate.entities.get_mut(passenger_id) {
        debug_assert_eq!(
            passenger.passenger_role().inside_transport_id(),
            Some(transport_id)
        );
        passenger.passenger_role_mut().clear_carrier_relation();
    }
    let outcome = sim.try_reveal_entity_with_context(
        passenger_id,
        RevealRequest {
            position,
            placement,
            logic_eligible: true,
        },
        UninitContext::new(rules)
            .with_effects(effects)
            .with_unlimbo_facing(unlimbo_facing),
    );
    match outcome {
        RevealOutcome::Revealed { .. } => Ok(()),
        other => Err(DepartureFailure::GroundReveal(other)),
    }
}
