//! Ares unit sale on a depot: FootClass::CanBeSold (0x004D9E70) with
//! FootClass_CanBeSold_SellUnit (10048FD0, hook 0x4D9EBD) and
//! FootClass_CanBeSold_Dock (1005CA30, hook 0x4D9EE1), and the SELL event's
//! unit arm (0x004C6F5A..0x004C6F96) into On_Sold (0x004D9F70).

use super::foot_can_be_sold;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;

/// A 1x1 depot at (14, 10) and a tank in radio contact with it, standing
/// `dx` leptons east of the depot's dock coordinate for it.
fn scene(depot: &str, tank: &str, general: &str, dx: i32) -> (Simulation, RuleSet, u64) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nRefundPercent=50%\n{general}\
         [VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=DEPOT\n\
         [TANK]\nStrength=300\nCost=600\nSpeed=6\nSpeedType=Track\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n{tank}\n\
         [DEPOT]\nStrength=800\n{depot}\n"
    ));
    let art = IniFile::from_str("[DEPOT]\nFoundation=1x1\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let depot = sim
        .spawn_object_at_height("DEPOT", "Americans", 14, 10, 0, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object_at_height("TANK", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .mark_live_contact_with(depot);
    let mut at = crate::sim::movement::building_dock_coordinate(
        &sim.substrate.entities,
        depot,
        Some(tank),
        sim.map.resolved_terrain.as_ref(),
        &rules,
        &sim.interner,
    )
    .unwrap();
    at.x += dx;
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .position
        .put_location(at);
    (sim, rules, tank)
}

/// The distance is measured to the dock coordinate and must stay below 0x80.
#[test]
fn a_unit_on_a_depot_can_be_sold_within_0x80_leptons_of_its_dock() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for (dx, sellable) in [(0x7F, true), (0x80, false)] {
        let (sim, rules, tank) = scene("UnitRepair=yes", "", "", dx);
        assert_eq!(
            foot_can_be_sold(
                &sim.substrate.entities,
                &sim.interner,
                sim.map.resolved_terrain.as_ref(),
                &rules,
                tank
            ),
            sellable,
            "dx {dx}"
        );
    }
}

/// A SELL order for a tank that stands on the depot but no longer at its dock,
/// or that the depot let go: the original sells it. With the 9.5.4 client the
/// order asks the tank again.
#[test]
fn a_recorded_sell_order_asks_the_unit_again_with_the_new_client() {
    use crate::rules::cncnet_client::CncnetClient::{V9_5_3, V9_5_4};
    use crate::rules::recording_rules::RecordingRules;
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for client in [None, Some(V9_5_3), Some(V9_5_4)] {
        for (dx, contact) in [(-0x7F, true), (-0x80, true), (0, false)] {
            let (mut sim, mut rules, tank) = scene("UnitRepair=yes", "", "", dx);
            rules.set_recording_for_test(client.map(RecordingRules::new));
            if !contact {
                let depot = sim.substrate.entities.get(tank).unwrap();
                let depot = depot.seldom.radio_contacts.slot(0).unwrap();
                let unit = sim.substrate.entities.get_mut(tank).unwrap();
                unit.seldom.radio_contacts.remove(depot);
            }
            let sell = crate::sim::command::Command::SellBuilding { entity_id: tank };
            let sold = sim.apply_command("Americans", &sell, Some(&rules));
            let at_dock = contact && dx > -0x80;
            assert_eq!(
                sold,
                at_dock || client != Some(V9_5_4),
                "{client:?} {dx} {contact}"
            );
        }
    }
}

/// The type tests of the order: the original and the 9.5.3 client ask only for
/// a building in the tank's cell. VERA and the 9.5.4 client ask whether the
/// building sells units and whether the tank may be sold.
#[test]
fn a_recorded_sell_order_asks_no_type_with_the_old_client() {
    use crate::rules::cncnet_client::CncnetClient::{V9_5_3, V9_5_4};
    use crate::rules::recording_rules::RecordingRules;
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for client in [None, Some(V9_5_3), Some(V9_5_4)] {
        for (depot, tank, general, sellable) in [
            ("UnitRepair=yes", "", "", true),
            ("UnitRepair=yes", "", "UnitsUnsellable=yes\n", false),
            ("UnitRepair=yes", "Unsellable=yes", "", false),
            ("UnitRepair=yes\nUnitSell=no", "", "", false),
            ("", "", "", false),
        ] {
            let (mut sim, mut rules, id) = scene(depot, tank, general, 0);
            rules.set_recording_for_test(client.map(RecordingRules::new));
            let sell = crate::sim::command::Command::SellBuilding { entity_id: id };
            let case = format!("{client:?} {depot} {tank} {general}");
            let sold = sim.apply_command("Americans", &sell, Some(&rules));
            assert_eq!(sold, sellable || client == Some(V9_5_3), "{case}");
            assert_eq!(sim.substrate.entities.in_limbo(id), sold, "{case}");
        }
        // Off the depot no match sells it.
        let (mut sim, mut rules, id) = scene("UnitRepair=yes", "", "", 512);
        rules.set_recording_for_test(client.map(RecordingRules::new));
        let sell = crate::sim::command::Command::SellBuilding { entity_id: id };
        assert!(!sim.apply_command("Americans", &sell, Some(&rules)));
    }
}
