//! Rust regression tests for the C4 plant: Infantry Mission_Attack's C4 arm
//! (`0x0051F3E3..0x0051F455`), Mission_Hunt's (`0x004D53F9..0x004D5467`),
//! the Sabotage dispatch to Mission_Capture and `InfantryClass::
//! Per_Cell_Process`'s C4 arm (`0x0051A4BF..0x0051A664`) and cell arm
//! (`0x0051A667..0x0051A7F2`). Expected values
//! come from instruction reading. On a Walk arrival the arm draws GetROF's
//! mid-burst `RandomRanged(3, 5)` only; a second planter, whose null
//! destination stops the Walk, also draws its Scatter's `RandomRanged(0, 4)`.

use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::{FrameEffects, ObjectAiCtx, Simulation};

/// Retail's demolition flags and weapons: Tanya's `Secondary=Sapper`, a
/// `CanC4=no` building, and `[CombatDamage] C4Delay=.03`.
const RULES: &str = "\
[InfantryTypes]
0=TANY
1=GHOST
2=E1
[BuildingTypes]
0=GAPILE
1=CAMISC01
[Attack]
Rate=.016
[Hunt]
Rate=.016
[Sabotage]
Rate=.016
[CombatDamage]
C4Warhead=SA
C4Delay=.03
[TANY]
Strength=125
Speed=4
C4=yes
Primary=Pistols
Secondary=Sapper
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}
[GHOST]
Strength=125
Speed=4
C4=yes
Primary=Pistols
Secondary=Sapper
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}
[E1]
Strength=125
Speed=4
Primary=Pistols
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}
[GAPILE]
Strength=500
Armor=wood
[CAMISC01]
Strength=600
CanC4=no
[Pistols]
Damage=10
ROF=20
Range=5
Warhead=SA
[Sapper]
Damage=2500
ROF=100
Range=1.5
Warhead=SA
[SA]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
InfDeath=1
";

const ART: &str = "\
[GAPILE]
Foundation=2x2
[CAMISC01]
Foundation=1x1
";

const SABOTAGE: MissionId = MissionId::from_known(MissionType::Sabotage);

fn rules() -> RuleSet {
    let art = IniFile::from_str(ART);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES),
        &art,
    )
    .expect("C4 plant rules");
    rules.install_art_data(ArtRegistry::from_ini(&art));
    rules
}

/// The flat arena with the computer `Russians` and the human `Americans`,
/// on a frame that is no multiple of 16 (`TechnoClass::AI_Update` lets go
/// of an unreachable target on those before the mission runs).
fn arena(rules: &RuleSet) -> (Simulation, PathGrid) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x51A4BF);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    sim.set_input_delay_ticks(0);
    sim.session.set_binary_frame_for_test(1);
    let grid = path_grid_snapshot(&sim.map.path_grid)
        .map(|grid| (*grid).clone())
        .unwrap();
    (sim, grid)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn step(sim: &mut Simulation, rules: &RuleSet, grid: &PathGrid) {
    let commands = sim.take_due_commands();
    sim.advance_tick(&commands, Some(rules), Some(grid), None, 33);
}

fn order_plant(sim: &mut Simulation, owner: &str, attacker_id: u64, target_building_id: u64) {
    let owner = sim.interner.intern(owner);
    let tick = sim.session.tick() + 1;
    sim.queue_command(CommandEnvelope::new(
        owner,
        tick,
        Command::PlantC4 {
            attacker_id,
            target_building_id,
        },
    ));
}

/// Stands `id` on the building's anchor cell on Sabotage, heading for the
/// building, as a Walk arrival leaves it for Per_Cell_Process: the Walk
/// still holds that cell as its destination (`0x0075BE3C` runs before
/// `0x0075BEF0..0x0075BF38` lets it go).
fn stand_in(sim: &mut Simulation, id: u64, building: u64) {
    let anchor = sim
        .substrate
        .entities
        .get(building)
        .map(|building| (building.position.rx(), building.position.ry()))
        .unwrap();
    let now = sim.session.binary_frame();
    sim.substrate
        .mission_assign_exact(id, SABOTAGE, now)
        .unwrap();
    let planter = sim.substrate.entities.get_mut(id).unwrap();
    {
        let (rx, ry) = anchor;
        planter.position.set_rx_for_test(rx);
        planter.position.set_ry_for_test(ry);
    }
    planter
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::object(building)));
    planter
        .locomotor
        .as_mut()
        .unwrap()
        .set_walk_destination(Some(DriveCoord::cell(anchor.0, anchor.1, 0)));
}

/// The arm's draws, in its order: GetROF's `RandomRanged(3, 5)`, then, when
/// the Scatter goes through, its `RandomRanged(0, 4)`. Answers the rearm and
/// the stream after them.
fn expected_draws(sim: &Simulation, scatters: bool) -> (i32, crate::sim::rng::SimRngLogicalState) {
    let mut rng = sim.scenario_rng.clone();
    let rof = rng.next_range_u32_inclusive(3, 5) as i32;
    if scatters {
        rng.next_range_u32_inclusive(0, 4);
    }
    (rof, rng.logical_state())
}

#[test]
fn mission_attacks_c4_arm_sends_a_demolition_man_to_sabotage() {
    let rules = rules();
    for (owner, enemy, kind, building, takes) in [
        ("Russians", "Americans", "TANY", "GAPILE", true),
        ("Americans", "Russians", "GHOST", "GAPILE", true),
        ("Russians", "Americans", "TANY", "CAMISC01", false),
        ("Russians", "Americans", "E1", "GAPILE", false),
    ] {
        let (mut sim, _) = arena(&rules);
        let target = spawn(&mut sim, &rules, building, enemy, 16, 10);
        let actor = spawn(&mut sim, &rules, kind, owner, 10, 10);
        sim.substrate
            .entities
            .attack_target_mut_for_test(actor)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(target)));
        let now = sim.session.binary_frame();
        sim.substrate
            .mission_assign_exact(actor, MissionId::from_known(MissionType::Attack), now)
            .unwrap();

        sim.object_ai_visit_one(actor, Some(&rules), &mut ObjectAiCtx::default());

        let (entity, hot) = sim.substrate.entities.get_with_hot(actor).unwrap();
        let mission = hot.mission();
        let case = format!("{owner} {kind} on {building}");
        if takes {
            assert_eq!(
                entity.navigation.nav_com(),
                Some(NavTargetRef::object(target)),
                "{case}"
            );
            assert_eq!(mission.queued(), SABOTAGE, "{case}");
            assert_eq!(mission.dispatch_timer().delay(), 1, "{case}");
        } else {
            assert_ne!(mission.queued(), SABOTAGE, "{case}");
        }
    }
}

/// Mission_Hunt's C4 arm: a hunting `C4=` infantryman whose scan holds a
/// building heads for it on Sabotage.
#[test]
fn a_hunting_demolition_man_whose_scan_finds_a_building_sabotages_it() {
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    let target = spawn(&mut sim, &rules, "GAPILE", "Americans", 26, 26);
    let actor = spawn(&mut sim, &rules, "TANY", "Russians", 4, 4);
    let now = sim.session.binary_frame();
    sim.substrate
        .mission_assign_exact(actor, MissionId::from_known(MissionType::Hunt), now)
        .unwrap();

    sim.object_ai_visit_one(actor, Some(&rules), &mut ObjectAiCtx::default());

    let entity = sim.substrate.entities.get(actor).unwrap();
    assert!(
        matches!(
            sim.substrate.entities.attack_target_of(actor),
            Some(crate::sim::combat::TargetKind::Entity(id)) if id == target
        ),
        "the scan holds the building"
    );
    assert!(
        matches!(
            entity.navigation.nav_com(),
            Some(NavTargetRef::Object { id }) if id == target
        ),
        "{:?}",
        entity.navigation.nav_com()
    );
    let mission = sim.substrate.entities.mission(entity.stable_id()).unwrap();
    assert!(
        mission.current() == SABOTAGE || mission.queued() == SABOTAGE,
        "{:?}",
        mission
    );
}

/// Two identical worlds plant and set the charge off frame for frame alike.
#[test]
fn a_plant_replays_identically() {
    let run = || {
        let rules = rules();
        let (mut sim, grid) = arena(&rules);
        let building = spawn(&mut sim, &rules, "GAPILE", "Russians", 16, 10);
        let tanya = spawn(&mut sim, &rules, "TANY", "Americans", 10, 10);
        order_plant(&mut sim, "Americans", tanya, building);
        (0..160)
            .map(|_| {
                step(&mut sim, &rules, &grid);
                sim.state_hash()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(run(), run());
}

/// Tanya walks up to a building and plants. Her weapons then wait 3 to 5
/// frames; with Phobos they do not wait.
#[test]
fn phobos_a_planter_can_fire_again_at_once() {
    let wait = |phobos| {
        let mut rules = rules();
        rules.set_phobos_for_test(phobos);
        let (mut sim, grid) = arena(&rules);
        let building = spawn(&mut sim, &rules, "GAPILE", "Russians", 16, 10);
        let tanya = spawn(&mut sim, &rules, "TANY", "Americans", 13, 10);
        order_plant(&mut sim, "Americans", tanya, building);
        for _ in 0..300 {
            step(&mut sim, &rules, &grid);
            let target = sim.substrate.entities.get(building).unwrap();
            if target.building.pending_c4_detonation.pending().is_some() {
                let rearm = sim.substrate.entities.rearm_timer(tanya).unwrap();
                assert!(sim.session.binary_frame() as i32 - rearm.start_frame() <= 1);
                return rearm.duration();
            }
        }
        panic!("no charge planted");
    };
    assert!((3..=5).contains(&wait(false)));
    assert_eq!(wait(true), 0);
}

/// A second planter reaching a building that already holds a charge
/// (`+0x6DF`) leaves it as it is: it drops its destination, which stops its
/// Walk, then rearms and scatters (`0x0051A550..0x0051A5A4`), drawing for
/// both.
#[test]
fn a_second_planter_leaves_the_first_charge_alone() {
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    let building = spawn(&mut sim, &rules, "GAPILE", "Russians", 16, 10);
    let first = spawn(&mut sim, &rules, "TANY", "Americans", 15, 10);
    let second = spawn(&mut sim, &rules, "GHOST", "Americans", 15, 11);
    stand_in(&mut sim, first, building);
    assert!(
        sim.infantry_per_cell_c4(first, &rules, None, &mut FrameEffects::default())
            .unwrap()
            .returns
    );
    let charge = sim
        .substrate
        .entities
        .get(building)
        .unwrap()
        .building
        .pending_c4_detonation;
    let session = &mut sim.session;
    session.set_binary_frame_for_test(session.binary_frame() + 5);
    sim.substrate
        .entities
        .flashing_mut_for_test(building)
        .unwrap()
        .start(0);
    stand_in(&mut sim, second, building);
    let (rof, after) = expected_draws(&sim, true);

    assert!(
        sim.infantry_per_cell_c4(second, &rules, None, &mut FrameEffects::default())
            .unwrap()
            .returns
    );

    let target = sim.substrate.entities.get(building).unwrap();
    assert_eq!(target.building.pending_c4_detonation, charge);
    assert_eq!(
        sim.substrate.entities.flashing(building).unwrap().frames(),
        0,
        "no second flash"
    );
    let planter = sim.substrate.entities.get(second).unwrap();
    let rearm = sim.substrate.entities.rearm_timer(second).unwrap();
    assert_eq!(
        (rearm.start_frame(), rearm.duration()),
        (sim.session.binary_frame() as i32, rof)
    );
    assert_ne!(
        planter.navigation.nav_com(),
        Some(NavTargetRef::object(building))
    );
    assert_eq!(sim.scenario_rng.logical_state(), after);
}

/// A building being sold, or Iron Curtained, takes no charge; the planter
/// still stops and rearms, and its Scatter refuses it (`0x0051A52B`,
/// `0x0051A540`).
#[test]
fn a_sold_or_curtained_building_takes_no_charge() {
    let rules = rules();
    for curtained in [false, true] {
        let (mut sim, _) = arena(&rules);
        let building = spawn(&mut sim, &rules, "GAPILE", "Russians", 16, 10);
        let tanya = spawn(&mut sim, &rules, "TANY", "Americans", 15, 10);
        let now = sim.session.binary_frame();
        if curtained {
            crate::sim::superweapon::invulnerability::apply_invulnerability(
                sim.substrate.entities.get_mut(building).unwrap(),
                now,
                40,
                crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
            );
        } else {
            sim.substrate
                .mission_assign_exact(building, MissionId::from_known(MissionType::Selling), now)
                .unwrap();
        }
        stand_in(&mut sim, tanya, building);
        let (rof, after) = expected_draws(&sim, false);

        assert!(
            sim.infantry_per_cell_c4(tanya, &rules, None, &mut FrameEffects::default())
                .unwrap()
                .returns
        );

        let target = sim.substrate.entities.get(building).unwrap();
        assert!(
            target.building.pending_c4_detonation.pending().is_none(),
            "curtained {curtained}"
        );
        assert_eq!(
            sim.substrate.entities.flashing(building).unwrap().frames(),
            0,
            "curtained {curtained}"
        );
        assert_eq!(sim.substrate.entities.rearm_timer(tanya).unwrap().duration(), rof);
        assert_eq!(sim.scenario_rng.logical_state(), after);
    }
}

/// The arm asks for Sabotage, a `C4=` type and a cell whose first ground
/// building is the NavCom; the cell arm, a NavCom that is the cell it
/// stands in. Anything else falls through to the Foot body untouched.
#[test]
fn the_arm_plants_only_from_a_sabotage_c4_arrival_at_its_navcom() {
    let rules = rules();
    for case in ["not sabotage", "no c4", "other navcom", "other cell"] {
        let (mut sim, _) = arena(&rules);
        let building = spawn(&mut sim, &rules, "GAPILE", "Russians", 16, 10);
        let other = spawn(&mut sim, &rules, "GAPILE", "Russians", 20, 20);
        let kind = if case == "no c4" { "E1" } else { "TANY" };
        let actor = spawn(&mut sim, &rules, kind, "Americans", 15, 10);
        stand_in(&mut sim, actor, building);
        match case {
            "not sabotage" => {
                let now = sim.session.binary_frame();
                sim.substrate
                    .mission_assign_exact(actor, MissionId::from_known(MissionType::Capture), now)
                    .unwrap();
            }
            "other navcom" => {
                sim.substrate
                    .entities
                    .get_mut(actor)
                    .unwrap()
                    .navigation
                    .set_nav_com_for_test(Some(NavTargetRef::object(other)));
            }
            "other cell" => {
                sim.substrate
                    .entities
                    .get_mut(actor)
                    .unwrap()
                    .navigation
                    .set_nav_com_for_test(Some(NavTargetRef::cell(15, 10)));
            }
            _ => {}
        }
        let before = sim.scenario_rng.logical_state();

        assert!(
            !sim.infantry_per_cell_c4(actor, &rules, None, &mut FrameEffects::default())
                .unwrap()
                .returns,
            "{case}"
        );

        assert!(
            sim.substrate
                .entities
                .get(building)
                .unwrap()
                .building
                .pending_c4_detonation
                .pending()
                .is_none(),
            "{case}"
        );
        assert_eq!(sim.scenario_rng.logical_state(), before, "{case}");
    }
}

/// The area damage visits of a run: (frame, coord, damage, warhead, source),
/// the source `None` for a sourceless call. Every call names no house.
fn area_visits<T>(run: impl FnOnce() -> T) -> (T, Vec<(u64, [i64; 3], i64, String, Option<u64>)>) {
    let (result, visits) = crate::sim::combat::receiver_fixture::trace_area_visits(run);
    let visits = visits
        .iter()
        .map(|visit| {
            assert_eq!(visit["no_source_house"], true);
            let coord = &visit["coord"];
            (
                visit["frame"].as_u64().unwrap(),
                [0, 1, 2].map(|axis| coord[axis].as_i64().unwrap()),
                visit["damage"].as_i64().unwrap(),
                visit["warhead"].as_str().unwrap().to_owned(),
                (visit["no_source"] != true).then(|| visit["source_id"].as_u64().unwrap()),
            )
        })
        .collect();
    (result, visits)
}

/// An infantryman already standing in its cell when the cell arm runs is in
/// its cell's list: the first blast spares it as the source, and the two
/// sourceless ones (`0x0051A79E`, `0x0051A7D3`) kill it. The C4 warhead's
/// `InfDeath=1` leaves a Die1 corpse, whose IsAlive (`+0x90`) holds until its
/// UnInit, so the `0x0051A7D8` test still passes and Per_Cell_Process goes on
/// at `0x0051A7F8`.
#[test]
fn the_sourceless_blasts_kill_a_c4_infantryman_standing_in_its_cell() {
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    let tanya = spawn(&mut sim, &rules, "TANY", "Americans", 12, 10);
    let now = sim.session.binary_frame();
    sim.substrate
        .mission_assign_exact(tanya, SABOTAGE, now)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(tanya)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(12, 10)));

    let (arrival, visits) = area_visits(|| {
        sim.infantry_per_cell_c4(tanya, &rules, None, &mut FrameEffects::default())
            .unwrap()
    });

    assert!(!arrival.returns);
    assert_eq!(
        visits.iter().map(|visit| visit.4).collect::<Vec<_>>(),
        [Some(tanya), None, None]
    );
    assert!(
        visits
            .iter()
            .all(|visit| visit.2 == 1000 && visit.3 == "SA")
    );
    let (_, tanya_core) = sim.substrate.entities.get_with_core(tanya).unwrap();
    assert_eq!(tanya_core.health().current(), 0);
    assert!(tanya_core.status().is_object_alive());
}

/// NPatch (NPExt item 30, #2973): a demolition infantryman does not plant a
/// fresh charge on a building its own house now owns.
fn npatch_a_friendly_c4_plant_is_refused_with(npatch: bool, fix: bool) {
    let art = IniFile::from_str(ART);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES),
        &art,
    )
    .unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    rules.set_npatch_for_test(npatch);
    rules.general.fix_original_bugs = fix;
    let (mut sim, _) = arena(&rules);
    let building = spawn(&mut sim, &rules, "GAPILE", "Americans", 16, 10);
    let actor = spawn(&mut sim, &rules, "TANY", "Americans", 15, 10);
    stand_in(&mut sim, actor, building);
    sim.infantry_per_cell_c4(actor, &rules, None, &mut FrameEffects::default())
        .unwrap();
    assert!(
        sim.substrate
            .entities
            .get(building)
            .unwrap()
            .building
            .pending_c4_detonation
            .pending()
            .is_none()
    );
}

#[test]
fn npatch_a_friendly_c4_plant_is_refused() {
    npatch_a_friendly_c4_plant_is_refused_with(true, false);
}

/// Fix Original Gameplay Bugs plays the same fix without NPatch.
#[test]
fn fix_original_bugs_a_friendly_c4_plant_is_refused() {
    npatch_a_friendly_c4_plant_is_refused_with(false, true);
}

/// Ares 10025730 (hook 0x51A4D2): a veteran whose rank holds the C4 ability
/// plants on a Sabotage arrival though its type is not `C4=`; a rookie of
/// the same type does not.
#[test]
fn ares_a_veteran_c4_ability_plants_the_charge() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let art = IniFile::from_str(ART);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&RULES.replace(
            "[E1]\nStrength=125\n",
            "[E1]\nStrength=125\nVeteranAbilities=C4\n",
        )),
        &art,
    )
    .unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    for (rank, planted) in [(0, false), (100, true)] {
        let (mut sim, _) = arena(&rules);
        let building = spawn(&mut sim, &rules, "GAPILE", "Russians", 16, 10);
        let actor = spawn(&mut sim, &rules, "E1", "Americans", 15, 10);
        sim.substrate
            .entities
            .get_mut(actor)
            .unwrap()
            .veterancy
            .set_rank_for_test(rank);
        stand_in(&mut sim, actor, building);
        let arrival = sim
            .infantry_per_cell_c4(actor, &rules, None, &mut FrameEffects::default())
            .unwrap();
        assert_eq!(arrival.returns, planted, "rank {rank}");
        let charge = sim
            .substrate
            .entities
            .get(building)
            .unwrap()
            .building
            .pending_c4_detonation
            .pending();
        assert_eq!(charge.is_some(), planted, "rank {rank}");
    }
}

#[test]
fn c4_plant_and_expiry_emit_exact_own_seat_errand_events() {
    use crate::sim::ext_modules::SimExtModulesExt;
    use crate::sim::ext_state::ModuleSource;
    use crate::skirmish_launch::BotSeatPolicy;
    use vera20k_wasm_ext::triggers::{
        ACTION_MODULE, ActionDef, ActionTarget, EventDef, Repeat,
        EVENT_C4_EXPLODED, EVENT_C4_PLANTED,
    };
    use vera20k_wasm_ext::{ActionParams, Status, TriggerDef};
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    let building = spawn(&mut sim, &rules, "GAPILE", "Americans", 16, 10);
    let tanya = spawn(&mut sim, &rules, "TANY", "Russians", 15, 10);
    let russians = sim.interner.get("Russians").expect("Russians");
    for (x, y) in [(16, 10), (17, 10), (16, 11), (17, 11)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let source = ModuleSource::Bot(0);
    sim.install_ext_module(&rules, source, &wat::parse_str("(module)").unwrap())
        .expect("guest installs");
    let recording = |kind, key| TriggerDef {
        house: crate::sim::ext_state::house_ref(0),
        repeat: Repeat::Repeating,
        difficulty: 7,
        flags: 0,
        decide_key: -1,
        events: vec![EventDef {
            kind,
            op: 0,
            interval: 0,
            id: 0,
            value: 0,
            clauses: Vec::new(),
        }],
        actions: vec![ActionDef {
            kind: ACTION_MODULE,
            target: ActionTarget::Subject,
            params: ActionParams { id: key, ..ActionParams::default() },
            text: String::new(),
        }],
    };
    sim.with_module_host(&rules, source, |host| {
        for (kind, key) in [(EVENT_C4_PLANTED, 981), (EVENT_C4_EXPLODED, 982)] {
            assert_eq!(host.trigger_create(&recording(kind, key)).unwrap().1, Status::Ok);
        }
    });
    stand_in(&mut sim, tanya, building);
    let arrival = sim
        .infantry_per_cell_c4(tanya, &rules, None, &mut FrameEffects::default())
        .unwrap();
    assert!(arrival.returns);
    let count = sim.module_triggers_mut().prepare_delivery(source);
    let records = sim.module_triggers_mut().take(source, count);
    let planted = records
        .iter()
        .find(|r| r.kind == EVENT_C4_PLANTED)
        .expect("C4Planted record");
    assert_eq!(
        (planted.subject, planted.other, planted.house, planted.cell, planted.value, planted.value2),
        (tanya as i64, building as i64, crate::sim::ext_state::house_ref(0), crate::sim::ext_modules::cell_ref(16, 10), 0, 0)
    );
    assert!(planted.id >= 0);
    let delay = rules.c4_delay_frames();
    let frame = sim.session.binary_frame();
    sim.session.set_binary_frame_for_test(frame.wrapping_add(delay as u32 + 1));
    let mut effects = FrameEffects::empty();
    sim.tick_pending_building_detonation(building, &rules, None, &mut effects);
    let count = sim.module_triggers_mut().prepare_delivery(source);
    let records = sim.module_triggers_mut().take(source, count);
    let exploded = records
        .iter()
        .find(|r| r.kind == EVENT_C4_EXPLODED)
        .expect("C4Exploded record");
    assert_eq!(
        (exploded.subject, exploded.other, exploded.house, exploded.cell, exploded.value, exploded.value2),
        (tanya as i64, building as i64, crate::sim::ext_state::house_ref(0), crate::sim::ext_modules::cell_ref(16, 10), 0, 0)
    );
    assert_eq!(exploded.id, planted.id);
}
