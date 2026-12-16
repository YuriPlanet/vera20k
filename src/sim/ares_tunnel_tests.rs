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
            &sim.substrate.capture_managers,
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
