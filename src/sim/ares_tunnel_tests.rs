//! Ares building tunnels through their production owners
//! (`docs/en/ares-building-hooks.md`): the `[TunnelTypes]` read, entry by
//! CAN_LOAD and the Unit arrival arm, the exit through another entrance's
//! Unload, and the last entrance's death and sale.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::radio::RadioResponse;
use crate::sim::world::intern_rule_type_ids;

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object(kind, "Americans", rx, ry, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

/// `Passengers.Allowed`/`.Disallowed` (IsPassengerAllowed `1003DD60`) gate
/// every carrier's CAN_LOAD by the sender's type: a tunnel entrance's
/// (`100174E0`, hook `0x43C326`) and a Unit transport's (`1004C270`, hook
/// `0x73769E`), which answer NEGATORY where the stock receiver says ROGER.
#[test]
fn passenger_lists_gate_building_and_transport_can_load() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    const LISTS: &str = "[Countries]\n0=Americans\n1=Russians\n\
         [TunnelTypes]\n0=Net\n\
         [Net]\nPassengers=4\n\
         [BuildingTypes]\n0=TUNA\n\
         [TUNA]\nStrength=500\nTunnel=Net\nSizeLimit=15\nSight=0\n\
         Passengers.Disallowed=E2\n\
         [InfantryTypes]\n0=E1\n1=E2\n\
         [E1]\nStrength=125\nSight=0\nSpeed=4\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
         [E2]\nStrength=125\nSight=0\nSpeed=4\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
         [VehicleTypes]\n0=APC\n\
         [APC]\nStrength=300\nSight=0\nSpeed=6\nPassengers=4\nSizeLimit=2\n\
         Passengers.Allowed=E2\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n";
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(LISTS),
        &IniFile::from_str("[TUNA]\nFoundation=1x1\n"),
    )
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x1003DD60);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let tunnel = spawn(&mut sim, &rules, "TUNA", 10, 10);
    let apc = spawn(&mut sim, &rules, "APC", 20, 10);
    let e1 = spawn(&mut sim, &rules, "E1", 15, 12);
    let e2 = spawn(&mut sim, &rules, "E2", 15, 14);
    let can_load = |carrier, from| {
        crate::sim::radio::receive::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            carrier,
            from,
            &rules,
        )
    };

    assert_eq!(can_load(tunnel, e1), RadioResponse::Roger);
    assert_eq!(can_load(tunnel, e2), RadioResponse::Negatory);
    assert_eq!(can_load(apc, e2), RadioResponse::Roger);
    assert_eq!(can_load(apc, e1), RadioResponse::Negatory);
}

/// Phobos' NoQueueUpToEnter cursor override (0x740375) must not turn a Unit's
/// click on an Ares tunnel into the Grind action: Ares tunnels are excluded
/// from the feature. The Unit's cursor stays at the Ares tunnel's Enter.
#[test]
fn no_queue_unit_click_on_ares_tunnel_keeps_enter() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    const LISTS: &str = "[Countries]\n0=Americans\n1=Russians\n\
         [TunnelTypes]\n0=Net\n\
         [Net]\nPassengers=4\n\
         [BuildingTypes]\n0=TUNA\n\
         [TUNA]\nStrength=500\nTunnel=Net\nPassengers=4\nNoQueueUpToEnter=yes\nSizeLimit=15\nSight=0\n\
         [VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=300\nSight=0\nSpeed=6\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [General]\nPhobos=yes\nNoQueueUpToEnter=yes\n";
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(LISTS),
        &IniFile::from_str("[TUNA]\nFoundation=1x1\n"),
    )
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x740375);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let tunnel = spawn(&mut sim, &rules, "TUNA", 10, 10);
    let tank = spawn(&mut sim, &rules, "TANK", 20, 10);
    let action = crate::sim::world::entry_click_action(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.interner,
        &sim.session,
        &sim.house_alliances,
        &*sim.team_script_vm,
        &sim.houses,
        &sim.ares_tunnels,
        tank,
        tunnel,
        crate::sim::world::EntryBaseAction::Select,
        &rules,
    );
    assert_eq!(
        action,
        Some(crate::sim::world::EntryClickAction::Enter),
        "NoQueueUpToEnter must not turn a Unit's Ares-tunnel click into Grind"
    );
}

/// Phobos FindGrinder (0x4DFB28) and FindBioReactor (0x4DFC39) both skip a
/// NoQueueUpToEnter building that is an Ares tunnel even when the ordinary
/// Passengers and Grinding checks would not.
#[test]
fn no_queue_ares_tunnel_is_skipped_by_find_grinder_and_find_bio_reactor() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    const LISTS: &str = "[Countries]\n0=Americans\n1=Russians\n\
         [TunnelTypes]\n0=Net\n\
         [Net]\nPassengers=4\n\
         [BuildingTypes]\n0=TUNA\n1=TUNB\n\
         [TUNA]\nStrength=500\nTunnel=Net\nGrinding=yes\nNoQueueUpToEnter=yes\nSizeLimit=15\nSight=0\n\
         [TUNB]\nStrength=500\nTunnel=Net\nInfantryAbsorb=yes\nPassengers=4\n\
         NoQueueUpToEnter=yes\nSizeLimit=15\nSight=0\n\
         [InfantryTypes]\n0=E1\n\
         [E1]\nStrength=125\nSight=0\nSpeed=4\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
         [General]\nPhobos=yes\nNoQueueUpToEnter=yes\n";
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(LISTS),
        &IniFile::from_str("[TUNA]\nFoundation=1x1\n[TUNB]\nFoundation=1x1\n"),
    )
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4DFB28);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let _grinder = spawn(&mut sim, &rules, "TUNA", 10, 10);
    let _absorber = spawn(&mut sim, &rules, "TUNB", 30, 30);
    let grinder_foot = spawn(&mut sim, &rules, "E1", 15, 15);
    let absorber_foot = spawn(&mut sim, &rules, "E1", 25, 25);
    assert!(
        !sim.foot_enter_grinder(grinder_foot, &rules),
        "Phobos 0x4DFB28 skips a NoQueueUpToEnter Ares tunnel grinder"
    );
    assert!(
        !sim.foot_enter_bio_reactor(absorber_foot, &rules),
        "Phobos 0x4DFC39 skips a NoQueueUpToEnter Ares tunnel bio absorber"
    );
}
