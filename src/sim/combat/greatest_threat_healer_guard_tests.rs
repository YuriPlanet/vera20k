//! The healer-on-Guard radius (`0x006F9024..0x006F903E`): a scanner whose
//! `GetWeaponDamageValue(-1)` (`0x006F3970`) is negative scans a hard 0x200
//! leptons while its mission is Guard, through the production scan owner on
//! retail rules. Retail's healer is the IFV (`[FV]`) carrying an Engineer:
//! the Engineer's `IFVMode=` selects `Weapon2=RepairBullet` (`Damage=-50`,
//! `Range=1.8`).

use super::*;
use crate::rules::cncnet_client::CncnetClient::V9_5_4;
use crate::rules::recording_rules::RecordingRules;
use crate::sim::combat::threat_range::ScanMission;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::Simulation;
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
        grizzly.seldom.shield = Some(Box::new(crate::sim::shield::ShieldState::new(
            "TestShield".to_owned(),
            hp,
            100,
        )));
    }
    let frame = sim.session.binary_frame();
    sim.substrate
        .mission_assign_exact(ifv, MissionId::from_known(mission), frame)
        .unwrap();
    let pick = scan(&mut sim, rules, ifv);
    (pick, tank)
}

/// What `ifv`'s Guard-mask scan picks.
fn scan(sim: &mut Simulation, rules: &RuleSet, ifv: u64) -> Option<u64> {
    greatest_threat_represented(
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
    .and_then(crate::sim::combat::TargetKind::object_id)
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

/// What a repair vehicle at (16, 16) on `mission` picks of the damaged allies
/// `kinds` at `cells`, each `sub` leptons into its cell both ways: the index of
/// the one taken.
fn repair_pick_at(
    recorded: bool,
    mission: MissionType,
    kinds: &[&str],
    cells: &[(u16, u16)],
    sub: i32,
) -> Option<usize> {
    let (mut sim, rules, medic, allies) = repair_scene(recorded, mission, kinds, cells, sub);
    let pick = scan(&mut sim, &rules, medic)?;
    Some(allies.iter().position(|&id| id == pick).expect("an ally"))
}

/// The scene of [`repair_pick_at`]: the repair vehicle and the allies, for a
/// repair weapon that works on every armour, with Ares and `recorded` or not.
fn repair_scene(
    recorded: bool,
    mission: MissionType,
    kinds: &[&str],
    cells: &[(u16, u16)],
    sub: i32,
) -> (Simulation, RuleSet, u64, Vec<u64>) {
    let verses = ["100%"; 11].join(",");
    repair_scene_with(recorded, "MEDV", mission, kinds, cells, sub, &verses)
}

fn repair_scene_with(
    recorded: bool,
    healer: &str,
    mission: MissionType,
    kinds: &[&str],
    cells: &[(u16, u16)],
    sub: i32,
    verses: &str,
) -> (Simulation, RuleSet, u64, Vec<u64>) {
    let ini = "[General]\nTargetSpecialThreatCoefficientDefault=200\n\
         [InfantryTypes]\n0=GI\n1=MEDIC\n2=HERO\n[VehicleTypes]\n0=MEDV\n1=CALM\n2=THREAT\n\
         [AircraftTypes]\n0=BIRD\n[BuildingTypes]\n0=DEPOT\n\
         [DEPOT]\nStrength=600\nArmor=steel\nPower=0\n\
         [MEDV]\nStrength=200\nArmor=light\nSpeed=8\nROT=5\nSight=6\nPrimary=Heal\n\
         Turret=yes\nMovementZone=Normal\nSpeedType=Track\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [MEDIC]\nStrength=125\nArmor=none\nSpeed=4\nSight=6\nPrimary=Heal\n\
         [CALM]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nSpecialThreatValue=1\n\
         [THREAT]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nSpecialThreatValue=5\n\
         [HERO]\nStrength=125\nArmor=none\nSpeed=4\nSpecialThreatValue=5\n\
         [GI]\nStrength=125\nArmor=none\nSpeed=4\n\
         [BIRD]\nStrength=150\nArmor=light\nSpeed=14\nLandable=yes\n\
         Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n\
         [Heal]\nDamage=-50\nROF=80\nRange=1.8\nProjectile=Invisible\nWarhead=Mechanical\n\
         [Invisible]\nInviso=yes\nAG=yes\n\
         [Mechanical]\nVerses=";
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "{ini}{verses}\n"
    )))
    .unwrap();
    rules.set_ares_for_test(true);
    rules.set_recording_for_test(recorded.then(|| RecordingRules::new(V9_5_4)));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let medic = sim
        .spawn_object(healer, "Americans", 16, 16, 64, &rules)
        .expect("repair vehicle");
    let (_, health) = sim.substrate.entities.get_mut_with_health(medic).unwrap();
    health.set_for_test(health.current() / 2);
    let allies: Vec<u64> = kinds
        .iter()
        .zip(cells)
        .map(|(kind, &(rx, ry))| {
            let id = sim
                .spawn_object(kind, "Americans", rx, ry, 64, &rules)
                .expect("ally");
            crate::sim::arena_fixture::own(&mut sim, id);
            let (ally, health) = sim.substrate.entities.get_mut_with_health(id).unwrap();
            ally.position.set_sub_x_for_test(SimFixed::from_num(sub));
            ally.position.set_sub_y_for_test(SimFixed::from_num(sub));
            health.set_for_test(health.current() / 2);
            id
        })
        .collect();
    let frame = sim.session.binary_frame();
    sim.substrate
        .mission_assign_exact(medic, MissionId::from_known(mission), frame)
        .unwrap();
    (sim, rules, medic, allies)
}

fn repair_pick(recorded: bool, kinds: &[&str], cells: &[(u16, u16)]) -> Option<usize> {
    repair_pick_at(recorded, MissionType::Guard, kinds, cells, 128)
}

/// The stock game scores the damaged vehicles beside a repair vehicle and
/// takes the best one wherever it stands. Ares' hook at 0x6F7FC5 ends
/// Evaluate_Candidate there with no score, so the scan keeps the first ally it
/// meets, infantry included, and never the vehicle itself (`0x006F8A17`).
#[test]
fn a_recordings_repair_vehicle_takes_the_first_damaged_ally_it_meets() {
    let mut firsts = Vec::new();
    for cells in [
        [(15, 15), (17, 17)],
        [(15, 16), (17, 16)],
        [(16, 15), (16, 17)],
    ] {
        assert_eq!(repair_pick(false, &["CALM", "THREAT"], &cells), Some(1));
        assert_eq!(repair_pick(false, &["THREAT", "CALM"], &cells), Some(0));
        let first = repair_pick(true, &["CALM", "THREAT"], &cells);
        assert_eq!(repair_pick(true, &["THREAT", "CALM"], &cells), first);
        assert_eq!(repair_pick(true, &["GI", "THREAT"], &cells), first);
        firsts.push(first);
    }
    assert_eq!(firsts, [Some(0); 3], "the ring walk starts north-west");
    for recorded in [false, true] {
        assert_eq!(repair_pick(recorded, &["GI"], &[(15, 15)]), Some(0));
    }
    assert_eq!(repair_pick(true, &[], &[]), None);
}

/// The range test is one of the steps left out: an ally in the next cell but
/// 489 leptons away, past the weapon's 1.8 cells, is taken off Guard too. A
/// landed aircraft leaves the ally arm by its own way (`0x006F7F85`) and still
/// has to be in range.
#[test]
fn a_recordings_repair_vehicle_takes_a_neighbour_just_out_of_range() {
    for recorded in [false, true] {
        let far = [(17, 17)];
        assert_eq!(
            repair_pick_at(recorded, MissionType::Move, &["CALM"], &far, 218),
            recorded.then_some(0)
        );
        assert_eq!(
            repair_pick_at(recorded, MissionType::Move, &["CALM"], &far, 128),
            Some(0)
        );
        for (sub, taken) in [(218, None), (128, Some(0))] {
            assert_eq!(
                repair_pick_at(recorded, MissionType::Move, &["BIRD"], &far, sub),
                taken,
                "aircraft {sub}, recorded {recorded}"
            );
        }
    }
}

/// [`repair_scene`] played for 600 frames: the allies' health and the repair
/// vehicle's cell.
fn repair_play(
    recorded: bool,
    mission: MissionType,
    kinds: &[&str],
    cells: &[(u16, u16)],
    sub: i32,
) -> (Vec<i32>, (u16, u16)) {
    let (mut sim, rules, medic, allies) = repair_scene(recorded, mission, kinds, cells, sub);
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid)
        .map(|grid| (*grid).clone())
        .unwrap();
    for _ in 0..600 {
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
    }
    let entities = &sim.substrate.entities;
    let health = |&id: &u64| entities.core_of(id).unwrap().health().current();
    let medic = entities.get(medic).unwrap();
    (
        allies.iter().map(health).collect(),
        (medic.position.rx(), medic.position.ry()),
    )
}

/// What the pick is for, over 600 frames. On Area Guard the vehicle drives up
/// to a friend just out of range and heals him; on Guard it stays where it is,
/// in a recording or not. Only in one does it take a building in the next cell
/// that its weapon, whose range is measured to the middle, does not reach.
#[test]
fn a_recordings_repair_vehicle_heals_soldiers_and_buildings_beside_it() {
    use MissionType::{AreaGuard, Guard};
    let (home, far) = ((16, 16), [(17, 17)]);
    for recorded in [false, true] {
        assert_eq!(
            repair_play(recorded, AreaGuard, &["CALM"], &far, 218),
            (vec![300], (17, 16))
        );
        assert_eq!(
            repair_play(recorded, Guard, &["CALM"], &far, 218),
            (vec![150], home)
        );
        assert_eq!(
            repair_play(recorded, AreaGuard, &["GI"], &far, 218),
            (vec![125], (17, 16))
        );
        assert_eq!(
            repair_play(recorded, Guard, &["DEPOT"], &far, 128),
            (vec![if recorded { 600 } else { 300 }], home)
        );
    }
}

/// On Guard it keeps the friend it took, so in a recording a tank just out of
/// range, met first, keeps it from a tank it could heal. Elsewhere the
/// better score decides.
#[test]
fn a_recordings_guarding_repair_vehicle_can_wait_on_a_friend_out_of_range() {
    let cells = [(15, 15), (17, 17)];
    let kinds = ["CALM", "THREAT"];
    for recorded in [false, true] {
        let (health, _) = repair_play(recorded, MissionType::Guard, &kinds, &cells, 38);
        assert_eq!(
            health,
            [150, if recorded { 150 } else { 300 }],
            "recorded {recorded}"
        );
        let (health, _) = repair_play(recorded, MissionType::AreaGuard, &kinds, &cells, 38);
        assert_eq!(health, [300, 300], "recorded {recorded}");
    }
}

/// Retail's repair warhead does nothing to soldiers and buildings, and the
/// verses gate (`0x006F7D19`) comes before the ally arm, so a recording's IFV passes
/// them over for the tank behind them.
#[test]
fn a_recordings_stock_repair_weapon_takes_neither_soldiers_nor_buildings() {
    let verses = "0%,0%,0%,100%,100%,100%,0%,0%,0%,100%,100%";
    let cells = [(15, 15), (16, 15), (17, 17)];
    for recorded in [false, true] {
        let (mut sim, rules, medic, allies) = repair_scene_with(
            recorded,
            "MEDV",
            MissionType::Guard,
            &["GI", "DEPOT", "CALM"],
            &cells,
            128,
            verses,
        );
        assert_eq!(
            scan(&mut sim, &rules, medic),
            Some(allies[2]),
            "recorded {recorded}"
        );
    }
}

/// A healing soldier, whom Ares' hook leaves alone, scores the friends beside
/// him in a recording too.
#[test]
fn a_recordings_medic_takes_the_best_scored_friend() {
    let verses = ["100%"; 11].join(",");
    let cells = [(15, 15), (17, 17)];
    let picks = [false, true].map(|recorded| {
        [["GI", "HERO"], ["HERO", "GI"]].map(|kinds| {
            let guard = MissionType::Guard;
            let (mut sim, rules, medic, allies) =
                repair_scene_with(recorded, "MEDIC", guard, &kinds, &cells, 128, &verses);
            let pick = scan(&mut sim, &rules, medic);
            allies.iter().position(|&id| Some(id) == pick)
        })
    });
    assert_eq!(picks, [[Some(1), Some(0)]; 2]);
}
