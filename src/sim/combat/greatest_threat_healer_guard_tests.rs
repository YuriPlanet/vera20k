//! The healer-on-Guard radius (`0x006F9024..0x006F903E`): a scanner whose
//! `GetWeaponDamageValue(-1)` (`0x006F3970`) is negative scans a hard 0x200
//! leptons while its mission is Guard, through the production scan owner on
//! retail rules. Retail's healer is the IFV (`[FV]`) carrying an Engineer:
//! the Engineer's `IFVMode=` selects `Weapon2=RepairBullet` (`Damage=-50`,
//! `Range=1.8`).

use super::*;
use crate::sim::combat::threat_range::ScanMission;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::greatest_threat_represented;
use crate::sim::world::intern_rule_type_ids;
use crate::util::fixed_math::SimFixed;

/// A repair IFV at (16, 16) on `mission` and a damaged allied Grizzly
/// `offset` leptons (east, south) from it. Answers what the IFV's Guard-mask
/// scan picks and the Grizzly.
fn repair_scan(rules: &RuleSet, offset: (i32, i32), mission: MissionType) -> (Option<u64>, u64) {
    repair_scan_with_target(rules, offset, mission, true, None)
}

fn repair_scan_with_target(
    rules: &RuleSet,
    offset: (i32, i32),
    mission: MissionType,
    damage_hull: bool,
    shield_hp: Option<i32>,
) -> (Option<u64>, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 1);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let ifv = sim
        .spawn_object("FV", "Americans", 16, 16, 64, rules)
        .expect("IFV");
    let (east, south) = (128 + offset.0, 128 + offset.1);
    let tank = sim
        .spawn_object(
            "MTNK",
            "Americans",
            16 + (east / 256) as u16,
            16 + (south / 256) as u16,
            64,
            rules,
        )
        .expect("Grizzly");
    // The player's own Grizzly: the campaign scan gate needs +0x41A.
    crate::sim::arena_fixture::own(&mut sim, tank);
    let mode = rules.object("ENGINEER").expect("ENGINEER").ifv_mode;
    let ifv_type = rules.object("FV").expect("FV");
    sim.substrate
        .entities
        .get_mut(ifv)
        .unwrap()
        .set_gunner_weapon(mode, ifv_type, rules.ares());
    let (grizzly, grizzly_health) = sim.substrate.entities.get_mut_with_health(tank).unwrap();
    grizzly
        .position
        .set_sub_x_for_test(SimFixed::from_num(east % 256));
    grizzly
        .position
        .set_sub_y_for_test(SimFixed::from_num(south % 256));
    if damage_hull {
        grizzly_health.set_for_test(grizzly_health.current() / 2);
    }
    if let Some(hp) = shield_hp {
        sim.substrate.entities.set_shield_for_test(
            tank,
            Some(Box::new(crate::sim::shield::ShieldState::new(
                "TestShield".to_owned(),
                hp,
                100,
            ))),
        );
    }
    let frame = sim.session.binary_frame();
    sim.substrate
        .mission_assign_exact(ifv, MissionId::from_known(mission), frame)
        .unwrap();
    let pick = greatest_threat_represented(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.bombs,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        rules,
        None,
        ifv,
        ScanMission::Guard,
        None,
    )
    .and_then(crate::sim::combat::TargetKind::object_id);
    (pick, tank)
}

/// 0x200 leptons truncate to a two-cell walk bound, and the ring walk stops
/// before the bound (`INC EDI; CMP EDI,ECX; JGE` at `0x006F9B37..0x006F9B3E`):
/// on Guard the IFV sees only rings 0 and 1. A Grizzly 384 leptons east
/// stands in ring 2, inside RepairBullet's 1.8 cells, and is not taken. One
/// in the diagonal ring-1 cell 489 leptons away, past RepairBullet's range
/// but inside 0x200, is: a positive radius skips InRange (`JNZ 0x006F81BE`
/// at `0x006F8178`). Off Guard (Move, whose AI scan pushes the same mask 1)
/// the walk bound is RepairBullet's cell, AirRangeBonus and one more, and
/// InRange decides.
#[test]
fn a_guarding_repair_ifv_walks_only_the_adjacent_cells() {
    guarding_repair_ifv_walk(false);
}

/// [`a_guarding_repair_ifv_walks_only_the_adjacent_cells`] in a game read the
/// Ares way.
#[test]
fn ares_guarding_repair_ifv_walks_only_the_adjacent_cells() {
    guarding_repair_ifv_walk(true);
}

fn guarding_repair_ifv_walk(ares_way: bool) {
    let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (pick, tank) = repair_scan(rules, (256, 0), MissionType::Guard);
    assert_eq!(pick, Some(tank), "Guard: ring 1");
    let (pick, _) = repair_scan(rules, (384, 0), MissionType::Guard);
    assert_eq!(pick, None, "Guard: ring 2 is past the walk");
    let (pick, tank) = repair_scan(rules, (346, 346), MissionType::Guard);
    assert_eq!(pick, Some(tank), "Guard: the cutoff, not InRange");
    let (pick, _) = repair_scan(rules, (346, 346), MissionType::Move);
    assert_eq!(pick, None, "Move: InRange");
    let (pick, tank) = repair_scan(rules, (384, 0), MissionType::Move);
    assert_eq!(pick, Some(tank), "Move: inside RepairBullet's range");
    let (pick, _) = repair_scan(rules, (480, 0), MissionType::Move);
    assert_eq!(pick, None, "Move: past RepairBullet's range");
}

/// `HealthRatio_Wrapper`: a full-health allied target with a damaged,
/// unpenetrated shield counts as repairable to a healer scan, while a full or
/// broken shield leaves it full.
#[test]
fn a_guarding_repair_ifv_takes_a_full_health_ally_with_a_damaged_shield() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(
        &crate::rules::ini_parser::IniFile::from_str(
            "[General]\nPhobos=yes\n[ShieldTypes]\n0=TestShield\n\
             [TestShield]\nStrength=100\nInitialStrength=100\nArmor=heavy\n",
        ),
    ) else {
        return;
    };
    let rules = &retail.rules;
    assert!(
        rules.shield_type("TestShield").is_some(),
        "the map patch registers the shield type while Phobos is on"
    );
    let (pick, _) = repair_scan_with_target(rules, (256, 0), MissionType::Guard, false, Some(100));
    assert_eq!(pick, None, "a full shield leaves the ally full");
    let (pick, tank) =
        repair_scan_with_target(rules, (256, 0), MissionType::Guard, false, Some(50));
    assert_eq!(
        pick,
        Some(tank),
        "a damaged unpenetrated shield makes the ally repairable"
    );
    let (pick, _) = repair_scan_with_target(rules, (256, 0), MissionType::Guard, false, Some(0));
    assert_eq!(pick, None, "a broken shield is not an active repair target");
}
