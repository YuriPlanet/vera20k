//! Rust regression tests for the crew survival owner. Expected draws are
//! replayed on a clone of the Scenario stream in the native order recorded on
//! each producer; they are not native goldens. Mapless fixtures stop Scatter
//! at its FNPC search, after its one `RandomRanged(0, 4)` draw.

use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;

use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::house_state::HouseState;
use crate::sim::passenger::PassengerRole;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::trigger_runtime::attach_object_trigger_tag;
use crate::sim::trigger_runtime::classify_map_triggers;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::world::flag_house_to_die;
use crate::sim::world::intern_rule_type_ids;

const RULES: &str = "\
[General]
AlliedCrew=E1
SovietCrew=E2
ThirdCrew=INIT
Technician=CTECH
Engineer=ENGINEER
AlliedSurvivorDivisor=500
SovietSurvivorDivisor=250
ThirdSurvivorDivisor=750
CrewEscape=50%
RefundPercent=50%
[InfantryTypes]
0=E1
1=E2
2=INIT
3=CTECH
4=ENGINEER
[VehicleTypes]
0=AMCV
1=IFV
2=APC
3=BOOMV
4=GUNV
[AircraftTypes]
[BuildingTypes]
0=GAPOWR
1=GACNST
2=YAPOWR
3=GAREFN
4=GASAND
5=REDLAMP
[Warheads]
0=KILLWH
1=BLASTWH
[E1]
Strength=125
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[E2]
Strength=125
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[INIT]
Strength=100
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[CTECH]
Strength=50
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[ENGINEER]
Strength=75
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[AMCV]
Strength=1000
Cost=3000
Crewed=yes
[IFV]
Strength=200
Cost=600
Crewed=yes
Passengers=1
[APC]
Strength=200
Cost=900
Passengers=5
[BOOMV]
Strength=200
Cost=900
Passengers=2
Explodes=yes
[GUNV]
Strength=200
Cost=600
Passengers=1
Gunner=yes
TurretCount=8
WeaponCount=8
Weapon1=GUNGUN
Weapon3=GUNGUN
Weapon8=SUICIDEBLAST
DeathWeapon=SUICIDEBLAST
[GUNGUN]
Damage=10
Warhead=KILLWH
[SUICIDEBLAST]
Damage=50
Warhead=BLASTWH
Suicide=yes
[BLASTWH]
CellSpread=2
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[GAPOWR]
Strength=750
Cost=800
Crewed=yes
[GACNST]
Strength=1000
Cost=3000
Crewed=yes
Factory=BuildingType
[YAPOWR]
Strength=750
Cost=600
Crewed=yes
InfantryAbsorb=yes
Passengers=5
[GAREFN]
Strength=900
Cost=2000
Soylent=300
Crewed=yes
[GASAND]
Strength=100
Cost=100
[REDLAMP]
Strength=100
Cost=0
Crewed=yes
[KILLWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

const ART: &str = "[GAPOWR]\nFoundation=2x2\n[GACNST]\nFoundation=3x3\n\
    [YAPOWR]\nFoundation=2x2\n[GAREFN]\nFoundation=4x3\n\
    [GASAND]\nFoundation=1x1\n[REDLAMP]\nFoundation=1x1\n";

fn rules() -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(RULES), &IniFile::from_str(ART))
        .expect("crew survival rules")
}

/// Allied, Soviet and Yuri houses, computer and human, plus a Neutral one.
fn sim_with_houses(seed: u64) -> Simulation {
    let mut sim = Simulation::with_seed(seed);
    for (name, side, human) in [
        ("Americans", 0, false),
        ("AlliedHuman", 0, true),
        ("Russians", 1, false),
        ("SovietHuman", 1, true),
        ("YuriCountry", 2, false),
        ("YuriHuman", 2, true),
        ("Neutral", 3, false),
    ] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    sim
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn new_ids(sim: &Simulation, before: &[u64]) -> Vec<u64> {
    sim.substrate
        .entities
        .keys_sorted()
        .into_iter()
        .filter(|id| !before.contains(id))
        .collect()
}

#[test]
fn nominal_type_does_not_mark_ordinary_infantry_and_marker_changes_hash() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    assert!(
        rules.object("CTECH").unwrap().nominal(),
        "physical retail Nominal input"
    );
    let mut sim = sim_with_houses(31);
    let house = sim.interner.intern("Americans");
    let id = spawn(&mut sim, &rules, "CTECH", "Americans", 10, 10);
    assert!(
        !sim.substrate
            .entities
            .get(id)
            .unwrap()
            .is_nominal_survivor()
    );
    let counts = {
        let tracking = sim.houses[&house].tracking();
        (tracking.active_for_test(), tracking.infantry())
    };
    let before = sim.state_hash();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .mark_nominal_survivor();
    assert_ne!(
        sim.state_hash(),
        before,
        "retained marker affects future admission/name"
    );
    let tracking = sim.houses[&house].tracking();
    assert_eq!(
        (tracking.active_for_test(), tracking.infantry()),
        counts,
        "marking does not retroactively change either counter family"
    );
}

/// Real producer timing and active-count goldens, not a replay of Rust's
/// crew selection/placement algorithm. Failed placement has separate controls.
#[test]
fn nominal_building_crew_matches_executed_first_admission() {
    let corpus = crate::test_fixture::json("tools/spatial_oracle/nominal_building_survivor.json");
    for row in corpus["producer_rows"].as_array().unwrap() {
        let input = &row["input"];
        if input["unlimbo_admitted"] != true {
            continue;
        }
        let text = RULES.replace("AlliedCrew=E1", "AlliedCrew=CTECH").replace(
            "[CTECH]\n",
            &format!("[CTECH]\nNominal={}\n", input["type_nominal"]),
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(&text),
            &IniFile::from_str(ART),
        )
        .unwrap();
        if input["buildup"] == true {
            rules.set_buildup_control_for_test("GAPOWR", [0, 4, 1]);
        }
        let mut sim = sim_with_houses(31);
        let house = sim.interner.intern("Americans");
        let building = spawn(&mut sim, &rules, "GAPOWR", "Americans", 10, 10);
        let before = sim.substrate.entities.keys_sorted();
        let admitted = match input["route"].as_str().unwrap() {
            "death" => sim.spawn_building_survivor(
                &rules,
                None,
                "CTECH",
                building,
                (10, 10),
                None,
                &mut Default::default(),
            ),
            "sale" => sim.spawn_sale_crew(
                &rules,
                None,
                building,
                1,
                &[(10, 10)],
                &mut Default::default(),
            ),
            route => panic!("unknown native producer {route}"),
        };
        assert!(admitted, "{input}");
        let ids = new_ids(&sim, &before);
        assert_eq!(ids.len(), 1, "{input}");
        let survivor = sim.substrate.entities.get(ids[0]).unwrap();
        assert_eq!(
            survivor.is_nominal_survivor(),
            row["after"]["nominal"].as_u64().unwrap() != 0,
            "{input}"
        );
        let tracking = sim.houses[&house].tracking();
        assert_eq!(
            i64::from(tracking.active_count(EntityCategory::Infantry, survivor.type_ref())),
            row["after"]["houses"]["old"]["slot"].as_i64().unwrap(),
            "{input}"
        );
        assert_eq!(
            tracking.infantry(),
            1,
            "constructor tracking remains independent"
        );
    }
}

#[test]
fn nominal_survivor_capture_and_snapshot_retain_counter_drift() {
    use crate::sim::snapshot::GameSnapshot;
    let text = RULES.replace("[CTECH]\n", "[CTECH]\nNominal=yes\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&text),
        &IniFile::from_str(ART),
    )
    .unwrap();
    rules.set_buildup_control_for_test("GAPOWR", [0, 4, 1]);
    let mut sim = sim_with_houses(31);
    let first = sim.interner.intern("Americans");
    let second = sim.interner.intern("Russians");
    let building = spawn(&mut sim, &rules, "GAPOWR", "Americans", 10, 10);
    let before = sim.substrate.entities.keys_sorted();
    assert!(sim.spawn_building_survivor(
        &rules,
        None,
        "CTECH",
        building,
        (10, 10),
        None,
        &mut Default::default()
    ));
    let id = new_ids(&sim, &before)[0];
    sim.change_owner(id, second);
    assert_eq!(sim.houses[&first].tracking().active_for_test().1, -1);
    assert_eq!(sim.houses[&second].tracking().active_for_test().1, 0);
    assert_eq!(sim.houses[&first].tracking().infantry(), 0);
    assert_eq!(sim.houses[&second].tracking().infantry(), 1);

    // The existing decoder resets Scenario RNG; compare the same prior.
    sim.scenario_rng = SimRng::new(0);
    let expected = sim.state_hash();
    let bytes = GameSnapshot::save(&sim, 0, 0, "nominal-survivor", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(restored.state_hash(), expected);
    for candidate in [&mut sim, &mut restored] {
        assert!(
            candidate
                .substrate
                .entities
                .get(id)
                .unwrap()
                .is_nominal_survivor()
        );
        candidate.uninit_with_rules(id, &rules);
        assert_eq!(candidate.houses[&second].tracking().active_for_test().1, -1);
        candidate.flush_pending_delete();
        assert_eq!(candidate.houses[&second].tracking().infantry(), 0);
    }
    assert_eq!(sim.state_hash(), restored.state_hash());
}

/// The saved original control executes the building caller's481180 before
/// priority Infantry51DFF0. Migration must retain the first row draw and avoid
/// a second one, while using the shared class placement owner.
#[test]
fn building_crew_keeps_distinct_native_caller_placement_and_rng() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "src/sim/world/world_spawn/fixtures/infantry_unlimbo_placement_native.json",
    ))
    .unwrap();
    let row = corpus["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["input"]["name"].as_str() == Some("building_caller_place_then_priority_class")
        })
        .unwrap();
    let rules = rules();
    let mut sim = sim_with_houses(31);
    let owner = sim.interner.intern("Americans");
    let id = sim
        .construct_object_limbo_at_height(
            "E1",
            owner,
            15,
            15,
            0,
            0,
            &rules,
            &mut Default::default(),
        )
        .unwrap();
    sim.scenario_rng = SimRng::from_native_state_hex_for_test(row["rng_before"].as_str().unwrap());
    let unlimbo = CrewUnlimbo::Place {
        cell: (15, 15),
        z: 0,
        raw_z: Some(0),
        request: (SimFixed::from_num(128), SimFixed::from_num(164)),
        caller_places_first: true,
    };
    assert!(sim.with_object_placement_scope(|sim| sim.unlimbo_crew(
        &rules,
        id,
        unlimbo,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )));
    let entity = sim.substrate.entities.get(id).unwrap();
    let foot = row["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event[0].as_str() == Some("foot_unlimbo"))
        .unwrap();
    assert_eq!(
        serde_json::json!([
            i32::from(entity.position.rx()) * 256 + entity.position.sub_x().to_num::<i32>(),
            i32::from(entity.position.ry()) * 256 + entity.position.sub_y().to_num::<i32>(),
            0,
        ]),
        foot[2]
    );
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        row["rng_after"].as_str().unwrap()
    );
    assert!(!sim.object_placement_scope_active());
    assert_eq!(entity.sub_cell(), Some(4));
}

fn type_name(sim: &Simulation, id: u64) -> String {
    let entity = sim.substrate.entities.get(id).expect("entity");
    sim.interner.resolve(entity.type_ref()).to_string()
}

/// Original44307A..443080 suppresses each survivor roll while House1F6
/// is pending, but the443292 suffix still visits every foundation cell.
#[test]
fn pending_house_death_skips_crew_rolls_but_retains_every_cell_mark() {
    let rules = rules();
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/pending_house_death.json",
    ))
    .unwrap();
    for row in corpus["crew"].as_array().unwrap() {
        let pending = row["pending"].as_bool().unwrap();
        let mut sim = sim_with_houses(5);
        let yard = spawn(&mut sim, &rules, "GACNST", "Americans", 10, 10);
        let owner = sim.interner.get("Americans").unwrap();
        let before_ids = sim.substrate.entities.keys_sorted();
        if pending {
            assert!(flag_house_to_die(
                &mut sim.houses,
                sim.session.binary_frame(),
                owner
            ));
        }
        sim.scenario_rng =
            SimRng::from_native_state_hex_for_test(row["rng_before"].as_str().unwrap());
        let expected = SimRng::from_native_state_hex_for_test(row["rng_after"].as_str().unwrap())
            .logical_state();
        let mut marks = Vec::new();
        sim.spawn_building_survivors(
            &rules,
            None,
            yard,
            |world, cell| {
                if pending || marks.is_empty() {
                    // The native unflagged first roll is2, so it reaches the mark
                    // without a crew constructor; the pending case skips every roll.
                    assert_eq!(world.scenario_rng.logical_state(), expected);
                }
                marks.push(cell);
            },
            &mut FrameEffects::default(),
        );
        assert_eq!(
            marks,
            foundation_cells(10, 10, &"3x3".into()).collect::<Vec<_>>()
        );
        if pending {
            assert_eq!(sim.substrate.entities.keys_sorted(), before_ids);
            assert_eq!(sim.scenario_rng.logical_state(), expected);
            assert!(
                sim.houses[&owner].is_to_die(),
                "crew reader does not consume House latch"
            );
        } else {
            assert_ne!(row["rng_before"], row["rng_after"]);
        }
    }
}

/// No survivor owed means no Phase B at all: no roll and no per-cell mark.
#[test]
fn a_building_owing_no_survivor_draws_and_marks_nothing() {
    let rules = rules();
    let mut sim = sim_with_houses(5);
    let neutral = spawn(&mut sim, &rules, "GAPOWR", "Neutral", 10, 10);
    let uncrewed = spawn(&mut sim, &rules, "GASAND", "Americans", 20, 10);
    let allied = spawn(&mut sim, &rules, "GAPOWR", "Americans", 30, 10);
    for (id, no_survivor) in [(neutral, false), (uncrewed, false), (allied, true)] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .building
            .no_survivor
            .set_for_test(no_survivor);
        let before = sim.scenario_rng.state();
        sim.spawn_building_survivors(
            &rules,
            None,
            id,
            |_, cell| panic!("no mark expected at {cell:?}"),
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(sim.scenario_rng.state(), before);
    }
}

/// [`rules`] on ground a building can stand on.
fn buildable_rules() -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES),
        &IniFile::from_str(ART),
    )
    .expect("buildable crew survival rules")
}

/// A YuriHuman Bio Reactor at (10, 10) with `count` Initiates inside.
fn manned_reactor(sim: &mut Simulation, rules: &RuleSet, count: usize) -> u64 {
    let reactor = spawn(sim, rules, "YAPOWR", "YuriHuman", 10, 10);
    for _ in 0..count {
        let id = sim
            .construct_object_limbo_at_height(
                "INIT",
                "YuriHuman",
                1,
                1,
                0,
                0,
                rules,
                &mut FrameEffects::default(),
            )
            .expect("absorbed infantry");
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::inside_for_test(reactor, false));
        sim.substrate
            .entities
            .get_mut(reactor)
            .unwrap()
            .passenger_role_mut_for_test()
            .cargo_mut()
            .expect("reactor cargo")
            .board_forced_chain(&[(id, 1.0)]);
    }
    reactor
}

/// The cells Phase B visits, by absorbed passengers. The fifth steps the
/// cursor over the 2x2 list's terminator, so the walk reads the rest of that
/// table row, 25 zero pairs, and then the 2x3 row to its terminator
/// (`0x00442E38`, `0x00443021`).
#[test]
fn a_full_bio_reactors_survivor_cells_run_into_the_next_foundation_row() {
    let rules = buildable_rules();
    for passengers in 0..=5 {
        let mut sim = sim_on_arena(5, &rules);
        let reactor = manned_reactor(&mut sim, &rules, passengers);
        let mut visited = Vec::new();
        sim.spawn_building_survivors(
            &rules,
            None,
            reactor,
            |_, cell| visited.push(cell),
            &mut FrameEffects::default(),
        );
        let expected = if passengers == 5 {
            let mut cells = vec![(10, 10); 25];
            cells.extend([(10, 10), (11, 10), (10, 11), (11, 11), (10, 12), (11, 12)]);
            cells
        } else {
            [(10, 10), (11, 10), (10, 11), (11, 11)][passengers..].to_vec()
        };
        assert_eq!(visited, expected, "{passengers} passengers");
    }
}

/// What the player sees when a Bio Reactor is destroyed: four Initiates
/// inside take all four cells and no crewman follows them; behind five, the
/// one crewman the building owes comes out as a sixth.
#[test]
fn a_destroyed_full_bio_reactor_also_releases_its_crewman() {
    let rules = buildable_rules();
    for (passengers, crew) in [(4, 0), (5, 1)] {
        for seed in 1..=8 {
            let mut sim = sim_on_arena(seed, &rules);
            let reactor = manned_reactor(&mut sim, &rules, passengers);
            let before = sim.substrate.entities.keys_sorted();
            kill(&mut sim, &rules, reactor, ORDINARY);
            let inside: Vec<_> = before.iter().copied().filter(|&id| id != reactor).collect();
            assert_eq!(inside.len(), passengers);
            let crewmen = new_ids(&sim, &before);
            assert_eq!(crewmen.len(), crew, "{passengers} inside, seed {seed}");
            for id in inside.into_iter().chain(crewmen) {
                assert!(
                    sim.entities().is_object_alive(id) && !sim.entities().in_limbo(id),
                    "{passengers} inside, seed {seed}: {id} is on the map"
                );
                assert_eq!(type_name(&sim, id), "INIT");
            }
        }
    }
}

fn kill(sim: &mut Simulation, rules: &RuleSet, id: u64, flags: ReceiverCallFlags) {
    kill_with(sim, rules, None, id, "KILLWH", flags);
}

fn kill_with(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    id: u64,
    warhead: &str,
    flags: ReceiverCallFlags,
) {
    let warhead = sim.interner.intern(warhead);
    let hit =
        EntityDamageEvent::direct_receiver(id, 100_000, 0, RAD_NO_ATTACKER, None, warhead, flags);
    sim.commit_noncombat_aoe_hits(
        rules,
        registry,
        &[hit],
        &mut crate::sim::world::FrameEffects::default(),
    );
}

const ORDINARY: ReceiverCallFlags = ReceiverCallFlags {
    ignore_defenses: false,
    arg6: false,
};

/// The production rules reader and death receiver must use each side's
/// `*Crew=` name, rather than the stock E1/E2/INIT assignment. Reusing the
/// fixture's registered infantry types keeps this test about the binding.
// Ares GetCrew1004C780 reads HouseType SideIndex (+BC), which this fixture's
// undeclared countries leave at -1, and returns the Technician.
#[test]
fn renamed_general_crew_types_spawn_through_the_building_death_receiver() {
    let renamed = RULES
        .replace("AlliedCrew=E1", "AlliedCrew=E2")
        .replace("SovietCrew=E2", "SovietCrew=INIT")
        .replace("ThirdCrew=INIT", "ThirdCrew=E1");
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&renamed),
        &IniFile::from_str(ART),
    )
    .expect("renamed crew rules");

    for (owner, expected) in [
        ("Americans", "E2"),
        ("Russians", "INIT"),
        ("YuriCountry", "E1"),
    ] {
        let mut spawned = 0;
        for seed in 1..=8 {
            let mut sim = sim_with_houses(seed);
            let plant = spawn(&mut sim, &rules, "GAPOWR", owner, 10, 10);
            let before = sim.substrate.entities.keys_sorted();
            kill(&mut sim, &rules, plant, ORDINARY);
            for id in new_ids(&sim, &before) {
                let crewman = sim.substrate.entities.get(id).unwrap();
                assert_eq!(crewman.category(), EntityCategory::Infantry);
                assert_eq!(type_name(&sim, id), expected, "owner {owner}, seed {seed}");
                spawned += 1;
            }
        }
        assert!(spawned > 0, "no {owner} crew reached the receiver");
    }
}

/// A dying unit's passenger must be able to enter its cell, so these
/// fixtures stand on the flat arena map.
fn sim_on_arena(seed: u64, rules: &RuleSet) -> Simulation {
    let mut sim = sim_with_houses(seed);
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    sim
}

/// `InfantryClass::ReceiveDamage`'s result-4 arm
/// (`0x00518093..0x005180E2`): a dying rider whose Transporter (`+0x11C`)
/// is a Unit whose type has `Gunner=yes` (`GetType()->+0x805`) calls that
/// Unit's RemoveGunner (vtable `+0x4D8`, `0x007464E0`), which hands the
/// Temporal back and selects gunner mode 0. The test installs the `+0x11C`
/// relation directly: retail reaches it only in an `OpenTopped=` `Gunner=`
/// Unit, and its only `OpenTopped=` Unit, BFRT, has no `Gunner=`.
#[test]
fn a_dying_gunner_rider_resets_its_transports_weapon_mode() {
    let rules = rules();
    let mut sim = sim_on_arena(0x3838, &rules);
    let transport = spawn(&mut sim, &rules, "GUNV", "Americans", 10, 10);
    let rider = spawn(&mut sim, &rules, "E1", "Americans", 11, 10);
    sim.substrate
        .entities
        .get_mut(transport)
        .unwrap()
        .set_gunner_selection_for_test(3, -1);
    sim.substrate
        .entities
        .get_mut(rider)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::boarded_for_test(transport, false));
    assert_eq!(
        sim.substrate
            .entities
            .get(transport)
            .unwrap()
            .current_weapon_number(),
        3
    );
    kill(&mut sim, &rules, rider, ORDINARY);
    assert_eq!(
        sim.substrate
            .entities
            .get(transport)
            .unwrap()
            .current_weapon_number(),
        0,
        "the dying gunner's transport returns to mode 0"
    );
}

/// `TechnoClass::Select @ 0x006FBFA0`: the object's Tag hears event 33
/// (`0x006FBFE4`) before VoiceSelect (`0x006FC018`), so a Selected-by-player
/// Trigger's EVA speech (TAction 21) is asked for before the voice. Select
/// leaves both for its caller ([`crate::sim::world::CallFollowUp::SelectTail`]).
#[test]
fn select_raises_its_tag_event_before_its_voice() {
    let mut ini = IniFile::from_str(RULES);
    ini.merge(&IniFile::from_str("[E1]\nVoiceSelect=CrewReady\n"));
    let rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
        &ini,
        &IniFile::from_str(ART),
        &["CrewReady"],
    )
    .unwrap();
    let mut sim = sim_on_arena(1, &rules);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("AlliedHuman");
    sim.session.set_current_house_for_test(Some(owner));
    let actor = spawn(&mut sim, &rules, "E1", "AlliedHuman", 20, 10);
    let map = crate::map::map_file::MapFile::from_bytes(
        b"[Map]\nSize=0,0,32,32\nLocalSize=0,0,32,32\n\
          [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
          [Triggers]\nSPEAK=AlliedHuman,<none>,Speak,0,1,1,1,0\n\
          [Events]\nSPEAK=1,33,0,0\n\
          [Actions]\nSPEAK=1,21,0,3,0,0,0,0,A\n\
          [Tags]\nSPEAK_TAG=0,Speak,SPEAK\n",
    )
    .unwrap();
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &crate::rules::team_ai_ini::TeamAiIniRegistry::default(),
        None,
        None,
        None,
    );
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        &rules,
    );
    attach_object_trigger_tag(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.trigger_runtime,
        actor,
        Some("SPEAK_TAG"),
    );
    sim.sound_events.clear_for_test();

    let mut effects = crate::sim::world::FrameEffects::default();
    assert!(sim.techno_select(
        actor,
        crate::sim::world::UninitContext::new(&rules).with_effects(&mut effects),
    ));
    sim.apply_call_follow_ups(&rules, &mut effects);
    let heard: Vec<&str> = sim
        .sound_events
        .iter()
        .filter_map(|event| match event {
            crate::sim::world::SimSoundEvent::TriggerEva { index: 3 } => Some("speech"),
            crate::sim::world::SimSoundEvent::UnitVoiceRequested { owner, .. }
                if *owner == actor =>
            {
                Some("voice")
            }
            _ => None,
        })
        .collect();
    assert_eq!(heard, ["speech", "voice"]);
}

/// SpawnSurvivors' Unlimbo direction (`0x00442F3C..0x00442F63`, which the
/// survivor spawn above reads through `body_facing_dir`): the building's
/// `+0x388` Current() rounded to a DirType, wrapping 0xFF80.. to 0. Rows are
/// the original instructions' outputs (`tools/spatial_oracle/survivor_facing.py`).
#[test]
fn survivor_direction_matches_the_original() {
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/survivor_facing.json",
    ))
    .unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 42);
    for row in rows {
        let input = &row["input"];
        let number = |key: &str| input[key].as_i64().unwrap();
        let initial = number("initial") as u16;
        let mut facing = crate::sim::movement::FacingClass::new(initial, number("rot") as i32);
        facing.snap(initial, number("start") as u32);
        if let Some(target) = input["target"].as_u64() {
            facing.set(target as u16, number("set_frame") as u32);
        }
        let building =
            crate::sim::game_entity::GameEntity::test_default(1, "GAPILE", "Americans", 5, 5);
        let mut store = crate::sim::entity_store::EntityStore::new();
        store.insert(building);
        *store.body_facing_mut_for_test(1).unwrap() = facing;
        let frame = number("sample_frame") as u32;
        assert_eq!(
            u64::from(store.body_facing_current(1, frame).unwrap()),
            row["current"].as_u64().unwrap(),
            "{input}"
        );
        assert_eq!(
            u64::from(store.body_facing_dir(1, frame).unwrap()),
            row["direction"].as_u64().unwrap(),
            "{input}"
        );
    }
}

#[test]
fn signed_country_crew_type_and_rng_match_original() {
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/crew_type.json",
    ))
    .unwrap();
    let rules = RuleSet::from_ini(&IniFile::from_str(RULES)).unwrap();
    for row in rows.as_array().unwrap() {
        let mut sim = Simulation::with_seed(1);
        sim.scenario_rng =
            SimRng::from_native_state_hex_for_test(row["rng_before"].as_str().unwrap());
        assert_eq!(
            techno_crew_type(
                &mut sim.scenario_rng,
                &rules,
                row["country_side"].as_i64().unwrap() as i32,
                row["country_side"].as_i64().unwrap() as i32,
                row["armed"].as_bool().unwrap()
            )
            .as_deref(),
            row["result"].as_str()
        );
        assert_eq!(
            sim.scenario_rng.native_state_hex(),
            row["rng_after"].as_str().unwrap()
        );
    }
}

/// Installed Ares100464C0 orders captor, pilots, then existing passengers;
/// the death hook's final argument is IgnoreDefenses, not PreventCrewEscape.
#[test]
fn ares_fatal_vehicle_returns_saved_captor_pilot_and_existing_passenger() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    use crate::sim::passenger::{BoardingArm, board_passenger};
    use crate::util::native_x87::NativeF32Bits;
    let (mut sim, rules, overlays) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Sides]\nGDI=Americans\nNod=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [General]\nAlliedCrew=CREW\nTechnician=TECH\n\
         [InfantryTypes]\n2=THIEF\n3=CREW\n4=TECH\n\
         [VehicleTypes]\n0=HULL\n\
         [THIEF]\nStrength=80\nVehicleThief=yes\nVehicleThief.KillPilots=1\n\
         SpeedType=Foot\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [CREW]\nStrength=100\nSpeedType=Foot\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [TECH]\nStrength=60\n\
         [HULL]\nStrength=300\nCrewed=yes\nPassengers=2\n\
         Survivor.Pilots=2\nSurvivor.PilotChance=0\nSurvivor.ElitePilotChance=100\n\
         Survivor.PassengerChance=0\nSurvivor.ElitePassengerChance=100\n\
         [Warheads]\n0=ESCAPEWH\n[ESCAPEWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    for (name, side) in [("Americans", 0), ("Russians", 1)] {
        let owner = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(owner, side, None, false, 0, 10));
    }
    let hull = spawn(&mut sim, &rules, "HULL", "Russians", 16, 15);
    let thief = spawn(&mut sim, &rules, "THIEF", "Americans", 15, 15);
    let experience = NativeF32Bits::from_bits(1.5_f32.to_bits());
    let (actor, health) = sim.substrate.entities.get_mut_with_health(thief).unwrap();
    health.set(60);
    actor.veterancy.set_raw_for_test(experience);
    let captured = sim
        .ares_capture_vehicle(
            thief,
            hull,
            &rules,
            Some(&overlays),
            &mut Default::default(),
        )
        .unwrap();
    assert!(captured.consumed);
    sim.uninit_with_context(thief, UninitContext::new(&rules));
    let passenger = spawn(&mut sim, &rules, "ENGINEER", "Americans", 17, 15);
    assert!(board_passenger(
        &mut sim,
        &rules,
        passenger,
        hull,
        BoardingArm::InfantryTransport,
        Some(&overlays),
        &mut Default::default()
    ));
    sim.substrate
        .entities
        .get_mut(hull)
        .unwrap()
        .veterancy
        .set_raw_for_test(NativeF32Bits::from_bits(2_f32.to_bits()));
    let mut passenger_latches = sim.substrate.entities.building_entry(passenger);
    passenger_latches.set_nearest_occupiable_seek(true);
    sim.substrate
        .entities
        .set_building_entry_for_test(passenger, passenger_latches);
    let before = sim.substrate.entities.keys_sorted();
    let warhead = sim.interner.intern("ESCAPEWH");
    let hit = EntityDamageEvent::direct_receiver(
        hull,
        100_000,
        0,
        RAD_NO_ATTACKER,
        None,
        warhead,
        ReceiverCallFlags {
            ignore_defenses: false,
            arg6: true,
        },
    );
    sim.commit_noncombat_aoe_hits(&rules, Some(&overlays), &[hit], &mut Default::default());
    let escaped = new_ids(&sim, &before);
    let types: Vec<_> = escaped
        .iter()
        .map(|id| {
            sim.interner
                .resolve(sim.entities().get(*id).unwrap().type_ref())
        })
        .collect();
    assert_eq!(
        types,
        ["THIEF", "CREW"],
        "KillPilots=1 removes one of two ordinary pilots"
    );
    let (captor, captor_core) = sim.entities().get_with_core(escaped[0]).unwrap();
    assert_eq!(captor_core.health().current(), 30);
    assert_eq!(
        captor.veterancy.raw(),
        experience,
        "the captor keeps its saved experience"
    );
    let (pilot, pilot_core) = sim.entities().get_with_core(escaped[1]).unwrap();
    assert_eq!(pilot_core.health().current(), 50);
    assert_eq!(pilot.veterancy.raw().bits(), 2_f32.to_bits());
    for id in escaped.into_iter().chain([passenger]) {
        let (entity, status) = sim.entities().get_with_status(id).unwrap();
        assert!(status.is_object_alive() && !status.in_limbo());
        assert!(entity.passenger_role().inside_transport().is_none());
        assert!(!sim
            .substrate
            .entities
            .building_entry(id)
            .should_enter_nearest_occupiable());
    }
}

/// What `id` holds and queues: (current, queued).
fn missions(sim: &Simulation, id: u64) -> (MissionId, MissionId) {
    let mission = sim.entities().mission(id).expect("a live object");
    (mission.current(), mission.queued())
}

/// Whether `id` was given `mission`: it queues it, or already holds it with
/// nothing queued (queueing the current mission changes nothing), and it
/// neither holds nor queues Hunt unless that was given.
fn given(sim: &Simulation, id: u64, mission: MissionType) -> bool {
    let (current, queued) = missions(sim, id);
    let mission = MissionId::from_known(mission);
    let hunt = MissionId::from_known(MissionType::Hunt);
    (queued == mission || (current == mission && queued == MissionId::NONE))
        && (mission == hunt || (current != hunt && queued != hunt))
}

/// A computer house whose `Forces` a Wasm module claims (RFC 0001 6i), as a
/// bot seat's are, places its units by order, so its survivors take a human
/// house's arm instead of the computer's Hunt: a building's survivor Moves
/// (`0x00443141..0x00443288`), a vehicle's crewman Guards
/// (`0x007381BC..0x0073838A`), and a dying transport's passenger
/// (`0x00738143..0x0073816E`) and a destroyed Bio Reactor's
/// (`0x00442EDE..0x00442FFC`) get nothing. The native AI's house, and one
/// whose module claims only the other domains, still send them hunting.
#[test]
fn a_module_driven_houses_survivors_take_the_human_arm() {
    use crate::sim::passenger::{BoardingArm, board_passenger};
    use vera20k_wasm_ext_abi::{DOMAIN_ALL, DOMAIN_FORCES, Status};

    const HUNT: MissionId = MissionId::from_known(MissionType::Hunt);
    let rules = rules();
    for (claim, forces) in [
        (0, false),
        (DOMAIN_ALL & !DOMAIN_FORCES, false),
        (DOMAIN_FORCES, true),
        (DOMAIN_ALL, true),
    ] {
        // A dying unit's passenger needs the arena's cells; buildings stand
        // on the mapless fixture.
        let world = |seed: u64, arena: bool| {
            let mut sim = if arena {
                sim_on_arena(seed, &rules)
            } else {
                sim_with_houses(seed)
            };
            if claim != 0 {
                assert_eq!(
                    sim.claim_for_test("Russians", claim as u8, &rules),
                    Status::Ok
                );
            }
            sim
        };
        let mut seen = [0; 2];
        for seed in 1..=16 {
            for (kind, at, human) in [
                ("GAPOWR", 0, MissionType::Move),
                ("AMCV", 1, MissionType::Guard),
            ] {
                let mut sim = world(seed, false);
                let dying = spawn(&mut sim, &rules, kind, "Russians", 10, 10);
                let before = sim.substrate.entities.keys_sorted();
                kill(&mut sim, &rules, dying, ORDINARY);
                for id in new_ids(&sim, &before) {
                    let expected = if forces { human } else { MissionType::Hunt };
                    assert!(
                        given(&sim, id, expected),
                        "claim {claim:#b}: {kind}: {:?}",
                        missions(&sim, id)
                    );
                    seen[at] += 1;
                }
            }
        }
        assert!(seen.iter().all(|&n| n > 0), "claim {claim:#b}: {seen:?}");

        for (carrier, arena, arm, name) in [
            ("APC", true, BoardingArm::InfantryTransport, "transport"),
            ("YAPOWR", false, BoardingArm::InfantryBuilding, "reactor"),
        ] {
            let mut sim = world(5, arena);
            let carrier = spawn(&mut sim, &rules, carrier, "Russians", 10, 10);
            let id = spawn(&mut sim, &rules, "E2", "Russians", 13, 10);
            assert!(board_passenger(
                &mut sim,
                &rules,
                id,
                carrier,
                arm,
                None,
                &mut FrameEffects::default()
            ));
            kill(&mut sim, &rules, carrier, ORDINARY);
            assert!(
                sim.entities().is_object_alive(id) && !sim.entities().in_limbo(id),
                "claim {claim:#b}: the {name} passenger escapes"
            );
            let (current, queued) = missions(&sim, id);
            assert!(
                if forces {
                    queued == MissionId::NONE && current != HUNT
                } else {
                    queued == HUNT
                },
                "claim {claim:#b}: the {name} passenger: {:?}",
                (current, queued)
            );
        }
    }
}

/// Installed Ares survivors (`100464C0`): a module-driven house's pilot
/// Guards, as a human house's does, instead of the computer's Hunt; the
/// native AI's house, and one whose module claims only the other domains,
/// still send it hunting.
#[test]
fn a_module_driven_houses_ares_pilot_guards() {
    use vera20k_wasm_ext_abi::{DOMAIN_ALL, DOMAIN_FORCES, Status};

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for (claim, mission) in [
        (0, MissionType::Hunt),
        (DOMAIN_ALL & !DOMAIN_FORCES, MissionType::Hunt),
        (DOMAIN_FORCES, MissionType::Guard),
        (DOMAIN_ALL, MissionType::Guard),
    ] {
        let (mut sim, rules, overlays) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[Countries]\n0=Americans\n1=Russians\n\
             [Sides]\nGDI=Americans\nNod=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [General]\nAlliedCrew=CREW\nSovietCrew=CREW\nTechnician=TECH\n\
             [InfantryTypes]\n3=CREW\n4=TECH\n\
             [VehicleTypes]\n0=HULL\n\
             [CREW]\nStrength=100\nSpeedType=Foot\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [TECH]\nStrength=60\n\
             [HULL]\nStrength=300\nCrewed=yes\n\
             Survivor.Pilots=1\nSurvivor.PilotChance=100\nSurvivor.ElitePilotChance=100\n\
             [Warheads]\n0=ESCAPEWH\n[ESCAPEWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        for (name, side) in [("Americans", 0), ("Russians", 1)] {
            let owner = sim.interner.intern(name);
            sim.houses
                .register(HouseState::new(owner, side, None, false, 0, 10));
        }
        if claim != 0 {
            assert_eq!(
                sim.claim_for_test("Russians", claim as u8, &rules),
                Status::Ok
            );
        }
        let hull = spawn(&mut sim, &rules, "HULL", "Russians", 16, 15);
        let before = sim.substrate.entities.keys_sorted();
        let warhead = sim.interner.intern("ESCAPEWH");
        let hit = EntityDamageEvent::direct_receiver(
            hull,
            100_000,
            0,
            RAD_NO_ATTACKER,
            None,
            warhead,
            ORDINARY,
        );
        sim.commit_noncombat_aoe_hits(&rules, Some(&overlays), &[hit], &mut Default::default());
        let escaped = new_ids(&sim, &before);
        assert_eq!(escaped.len(), 1, "claim {claim:#b}: one pilot");
        assert!(
            given(&sim, escaped[0], mission),
            "claim {claim:#b}: {:?}",
            missions(&sim, escaped[0])
        );
    }
}

/// Every crewed vehicle without passengers leaves a crewman.
fn certain_crew_rules() -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&RULES.replace("CrewEscape=50%", "CrewEscape=100%")),
        &IniFile::from_str(ART),
    )
    .expect("certain crew escape rules")
}

/// A selected `kind` of `owner` dies through the damage receiver on the arena
/// in `mode`, with `local` as the local player's House and Americans holding
/// `PlayerControl=yes`; `before_kill` runs just before the kill. Returns the
/// world and the one escapee on the map: the APC's passenger or the AMCV's
/// crewman.
fn kill_selected_unit(
    rules: &RuleSet,
    mode: crate::sim::scenario_session::ScenarioGameMode,
    local: Option<&str>,
    owner: &str,
    kind: &str,
    before_kill: impl FnOnce(&mut Simulation),
) -> (Simulation, u64) {
    use crate::sim::passenger::{BoardingArm, board_passenger};

    let context = format!("{mode:?}, local {local:?}: the {kind} of {owner}");
    let mut sim = sim_on_arena(9, rules);
    sim.session.set_game_mode(mode);
    let local = local.map(|name| sim.interner.intern(name));
    sim.session.set_current_house_for_test(local);
    let player_control = sim.interner.intern("Americans");
    sim.houses
        .get_mut(&player_control)
        .unwrap()
        .set_player_control_for_test(true);
    let unit = spawn(&mut sim, rules, kind, owner, 10, 10);
    let rider = (kind == "APC").then(|| {
        let rider = spawn(&mut sim, rules, "E1", owner, 13, 10);
        assert!(board_passenger(
            &mut sim,
            rules,
            rider,
            unit,
            BoardingArm::InfantryTransport,
            None,
            &mut FrameEffects::default()
        ));
        rider
    });
    sim.substrate.entities.set_selected_for_test(unit, true);
    before_kill(&mut sim);
    let before = sim.substrate.entities.keys_sorted();
    kill(&mut sim, rules, unit, ORDINARY);
    let escapees = rider.map_or_else(|| new_ids(&sim, &before), |rider| vec![rider]);
    assert_eq!(escapees.len(), 1, "{context}: one escapee");
    let escapee = escapees[0];
    assert!(
        sim.entities().is_object_alive(escapee) && !sim.entities().in_limbo(escapee),
        "{context}: the escapee is on the map"
    );
    (sim, escapee)
}

/// `UnitClass::ReceiveDamage` remembers a selected unit on entry when its
/// owner passes `HouseClass::IsHumanPlayer @ 0x0050B6F0`
/// (`0x00737C98..0x00737CB6`), then selects each passenger that steps out
/// (`0x00738174..0x00738180`) and its crewman (`0x00738352..0x0073835E`). In
/// a campaign IsHumanPlayer reads only the House's IsHuman and
/// `PlayerControl=yes` flags, with or without a local House; in skirmish and
/// network games only the local player's own House passes.
#[test]
fn campaign_player_control_unit_hands_its_selection_to_escapees_and_crew() {
    use crate::sim::scenario_session::ScenarioGameMode;

    let rules = certain_crew_rules();
    for mode in [
        ScenarioGameMode::Campaign,
        ScenarioGameMode::Skirmish,
        ScenarioGameMode::Wol,
    ] {
        for local in [Some("AlliedHuman"), None] {
            // The local player's own House (IsHuman); a PlayerControl House;
            // another IsHuman House, which IsControlledByHuman (`0x0050B730`)
            // would admit in every mode; and a plain computer House.
            for (owner, flagged) in [
                ("AlliedHuman", true),
                ("Americans", true),
                ("SovietHuman", true),
                ("Russians", false),
            ] {
                let expected = if mode == ScenarioGameMode::Campaign {
                    flagged
                } else {
                    local == Some(owner)
                };
                for kind in ["APC", "AMCV"] {
                    let (sim, escapee) =
                        kill_selected_unit(&rules, mode, local, owner, kind, |_| {});
                    assert_eq!(
                        sim.entities().is_selected(escapee),
                        expected,
                        "{mode:?}, local {local:?}: the {kind} of {owner}: the escapee's selection"
                    );
                }
            }
        }
    }
}

/// The escapee's Select is `ObjectClass::Select @ 0x005F4520`, which runs
/// Unselect_All first unless both the selection's first object and the new
/// one are the human player's (`0x005F45AF..0x005F45F8`,
/// `select_unselects_all`). In a campaign a PlayerControl House's escapee
/// therefore joins the player's own selection.
#[test]
fn campaign_player_control_escapee_joins_the_players_selection() {
    use crate::sim::scenario_session::ScenarioGameMode;

    let rules = certain_crew_rules();
    for kind in ["APC", "AMCV"] {
        let mut own = None;
        let (sim, escapee) = kill_selected_unit(
            &rules,
            ScenarioGameMode::Campaign,
            Some("AlliedHuman"),
            "Americans",
            kind,
            |sim| {
                let id = spawn(sim, &rules, "E1", "AlliedHuman", 20, 10);
                sim.substrate.entities.set_selected_for_test(id, true);
                own = Some(id);
            },
        );
        let own = own.expect("the player's own unit");
        assert!(
            sim.entities().is_selected(own),
            "{kind}: the player's own unit stays selected"
        );
        assert!(
            sim.entities().is_selected(escapee),
            "{kind}: the escapee joins the selection"
        );
    }
}

/// Infantry `51B203..51B24F` runs inside `Assign_Target`, which the dying
/// open-topped transport calls for a foreign escapee (`738104..73812A`): only
/// a changed target (`51B201`) on a living passenger clears the fire latch
/// (`51B211`) and requests Deployed/Prone/Ready through `Do_Action`. Retail
/// E1 has the Ready sequence, so the request is admitted rather than refused
/// before it can write Doing.
#[test]
fn foreign_open_topped_escapee_clears_fire_latch_and_doing() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let mut sim = sim_on_arena(3, &rules);
    let transport = spawn(&mut sim, &rules, "BFRT", "Americans", 10, 10);
    let target = spawn(&mut sim, &rules, "MTNK", "Americans", 14, 10);
    let passenger = sim
        .construct_object_limbo_at_height(
            "E1",
            "Russians",
            10,
            10,
            0,
            0,
            &rules,
            &mut FrameEffects::default(),
        )
        .expect("passenger");
    sim.substrate
        .entities
        .get_mut(passenger)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::inside_for_test(transport, true));
    sim.substrate
        .entities
        .get_mut(transport)
        .unwrap()
        .passenger_role_mut()
        .cargo_mut()
        .expect("BFRT cargo")
        .board_forced_chain(&[(passenger, rules.object("E1").unwrap().size)]);
    sim.assign_target_represented(
        passenger,
        Some(crate::sim::combat::TargetKind::Entity(target)),
        &rules,
        &mut FrameEffects::default(),
    )
    .unwrap();
    {
        let actor = sim.substrate.entities.get_mut(passenger).unwrap();
        actor.mission_leaf.set_infantry_doing_verified(8).unwrap();
        actor.mission_leaf.set_foot_firing_sequence(1);
    }
    kill_with(&mut sim, &rules, None, transport, "Super", ORDINARY);
    assert!(sim.entities().is_object_alive(passenger) && !sim.entities().in_limbo(passenger));
    assert_eq!(sim.substrate.entities.attack_target_of(passenger), None);
    let actor = sim.substrate.entities.get(passenger).unwrap();
    assert_eq!(actor.mission_leaf.foot_firing_sequence_latch(), 0);
    assert_eq!(
        actor.mission_leaf.as_infantry().unwrap().doing(),
        crate::sim::movement::infantry_action::DO_READY
    );
}

/// Water, which no soldier walks on, at the cell.
fn flood(sim: &mut Simulation, rx: u16, ry: u16) {
    let water = crate::rules::terrain_rules::LandType::Water.as_index();
    let costs = crate::rules::terrain_rules::SpeedCostProfile::ZERO;
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    let cell = terrain.cell_mut_for_test(rx, ry).unwrap();
    cell.land_type = water;
    cell.base_land_type = water;
    cell.speed_costs = costs;
    cell.base_speed_costs = costs;
}

/// `ObjectClass::Unlimbo` (`0x005F4F3C`) refuses a vehicle's crewman any cell
/// he cannot enter, on the floor or off it, where `InfantryClass::Unlimbo`
/// picks no spot (`0x0051E021`). The refused crewman is deleted
/// (`0x00738381`) and counts as no loss.
#[test]
fn a_destroyed_vehicles_crewman_needs_a_cell_he_can_enter() {
    let rules = certain_crew_rules();
    for lift in [0, 2] {
        // The soldiers under the MCV, by owner, and what the cell is. A
        // building's cell answers 7, as for an MCV on a Service Depot.
        for (soldiers, ground, escapes) in [
            (&[][..], "clear", true),
            (&["AlliedHuman"][..], "clear", true),
            (&["AlliedHuman"; 3][..], "clear", false),
            (&["Russians"][..], "clear", false),
            (&[][..], "building", false),
            (&[][..], "water", false),
        ] {
            let context = format!("lift {lift}, over {soldiers:?}, {ground}");
            let mut sim = sim_on_arena(9, &rules);
            for owner in soldiers {
                spawn(&mut sim, &rules, "E1", owner, 10, 10);
            }
            let mcv = sim.with_object_placement_scope(|sim| {
                if ground == "building" {
                    spawn(sim, &rules, "GAPOWR", "AlliedHuman", 10, 10);
                }
                spawn(sim, &rules, "AMCV", "AlliedHuman", 10, 10)
            });
            if ground == "water" {
                flood(&mut sim, 10, 10);
            }
            let position = &mut sim.substrate.entities.get_mut(mcv).unwrap().position;
            let mut at = crate::sim::movement::ground_pose::position_world_coord(position);
            at.z += lift;
            position.put_location(at);
            let before = sim.substrate.entities.keys_sorted();
            kill(&mut sim, &rules, mcv, ORDINARY);

            let crew = new_ids(&sim, &before);
            assert_eq!(crew.len(), usize::from(escapes), "{context}");
            for id in crew {
                let crewman = sim.substrate.entities.get(id).unwrap();
                assert!(!sim.entities().in_limbo(id), "{context}");
                assert_eq!(
                    (crewman.position.rx(), crewman.position.ry()),
                    (10, 10),
                    "{context}"
                );
            }
            let owner = sim.interner.intern("AlliedHuman");
            let statistics = sim.houses.get(&owner).unwrap().stats();
            assert_eq!(statistics.units_lost(), 1, "{context}: only the vehicle");
        }
    }
}

/// The crewman's Can_Enter_Cell alone: at level -1 a bridge cell answers for
/// its deck, even to a crewman under it (`0x004D9E3E..0x004D9E5C`,
/// `0x0051C0FB..0x0051C136`), it is skipped while `[0x00A8E7AC]` is raised
/// (`0x005F4F1B`), and a refusal keeps only the constructor's draw.
#[test]
fn an_off_floor_crewman_is_refused_by_a_vehicle_on_the_plane_he_would_enter() {
    const VEHICLE: u8 = crate::sim::cell_kernel::INFANTRY_OCCUPATION_VEHICLE_BIT;
    let rules = rules();
    for (bridge, on_bridge, ground_bits, deck_bits, scoped, admitted) in [
        (false, false, 0, 0, false, true),
        (false, false, VEHICLE, 0, false, false),
        (false, false, 0, VEHICLE, false, true),
        (false, false, VEHICLE, 0, true, true),
        (true, true, 0, 0, false, true),
        (true, true, VEHICLE, 0, false, true),
        (true, true, 0, VEHICLE, false, false),
        (true, true, 0, VEHICLE, true, true),
        (true, false, 0, VEHICLE, false, false),
    ] {
        let context = format!(
            "bridge {bridge}, on it {on_bridge}, {ground_bits:#x}/{deck_bits:#x}, scoped {scoped}"
        );
        let mut sim = sim_on_arena(31, &rules);
        if bridge {
            // A deck over water: the land under it does not matter.
            flood(&mut sim, 15, 15);
            let terrain = sim.map.resolved_terrain.as_mut().unwrap();
            let cell = terrain.cell_mut_for_test(15, 15).unwrap();
            cell.bridge_facts.raw_flags |= crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
            cell.has_bridge_deck = true;
            cell.bridge_walkable = true;
            cell.bridge_deck_level = cell.level + 4;
        }
        sim.substrate
            .raw_cell_occupation
            .mark_ground(15, 15, ground_bits);
        sim.substrate
            .raw_cell_occupation
            .mark_deck(15, 15, deck_bits);
        let owner = sim.interner.intern("Americans");
        let exact = CrewUnlimbo::Exact {
            rx: 15,
            ry: 15,
            z: if on_bridge { 4 } else { 0 },
            raw_z: Some(if on_bridge { 416 } else { 2 }),
            sub_x: SimFixed::from_num(94),
            sub_y: SimFixed::from_num(147),
            on_bridge,
        };
        let mut constructor_only = sim.scenario_rng.clone();
        constructor_only.next_u32();
        let construct = |sim: &mut Simulation| {
            sim.construct_crew(&rules, "E1", owner, exact, &mut FrameEffects::default())
        };
        let id = if scoped {
            sim.with_object_placement_scope(construct)
        } else {
            construct(&mut sim)
        };
        assert_eq!(id.is_some(), admitted, "{context}");
        assert_eq!(new_ids(&sim, &[]).len(), usize::from(admitted), "{context}");
        assert_eq!(
            sim.scenario_rng.state(),
            constructor_only.state(),
            "{context}"
        );
    }
}

/// Neutral, Special and Other of one Country side, that side third or, with
/// `Yuri` before it, fourth as in retail.
fn special_houses(ares: bool, fourth: bool, mode: ScenarioGameMode) -> (Simulation, RuleSet) {
    let _ares = crate::rules::ares_switch::read_ares_way(ares);
    let ini = format!(
        "{}\n[Countries]\n0=Americans\n1=Russians\n2=Neutral\n3=Special\n4=Other\n\
         [Sides]\nAllied=Americans\nSoviet=Russians\n{}Civilian=Neutral,Special,Other\n",
        RULES.replace("CrewEscape=50%", "CrewEscape=100%"),
        if fourth { "Yuri=Nobody\n" } else { "" }
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&ini),
        &IniFile::from_str(ART),
    )
    .unwrap();
    let mut sim = Simulation::with_seed(31);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.session.set_game_mode(mode);
    crate::sim::scenario_bootstrap::populate_special_houses(&mut sim, &Default::default(), &rules);
    let other = sim.interner.intern("Other");
    let side = if fourth { 3 } else { 2 };
    sim.houses
        .register(HouseState::new(other, side, Some(other), false, 0, 10));
    for owner in ["Neutral", "Special", "Other"] {
        let id = sim.interner.get(owner).unwrap();
        assert_eq!(
            sim.houses[&id].side_index(),
            side,
            "{owner}'s Country side is kept for its other readers"
        );
    }
    (sim, rules)
}

/// A skirmish's Neutral and Special keep the House constructor's side
/// (`0x004F6455..0x004F648A`): none when their Country's is past the third, as
/// in retail, and none at all with Ares (hook 0x4F645F). Without one, their
/// vehicles carry a Technician and their buildings nobody. Any other House of
/// that Country's side, and a campaign's two, keep the side's own crew.
#[test]
fn neutral_houses_have_no_side_crew() {
    use ScenarioGameMode::{Campaign, Skirmish};
    for (ares, fourth, mode, special_side) in [
        (false, false, Skirmish, true),
        (true, false, Skirmish, false),
        (false, true, Skirmish, false),
        (true, true, Skirmish, false),
        (true, false, Campaign, true),
    ] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares);
        for (owner, has_side) in [
            ("Neutral", special_side),
            ("Special", special_side),
            ("Other", true),
        ] {
            let context = format!("{owner}, fourth side {fourth}, Ares {ares}, {mode:?}");
            let (mut sim, rules) = special_houses(ares, fourth, mode);
            let yard = spawn(&mut sim, &rules, "GACNST", owner, 10, 10);
            let survivors = sim.building_survivor_count(&rules, yard);
            assert_eq!(survivors > 0, has_side, "building: {context}");
            let (mut sim, rules) = special_houses(ares, fourth, mode);
            crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
            let unit = spawn(&mut sim, &rules, "AMCV", owner, 10, 10);
            let before = sim.substrate.entities.keys_sorted();
            kill(&mut sim, &rules, unit, ORDINARY);
            let crew: Vec<_> = new_ids(&sim, &before)
                .into_iter()
                .map(|id| type_name(&sim, id))
                .collect();
            let expected = match (has_side, fourth) {
                (false, _) => "CTECH",
                (true, false) => "INIT",
                (true, true) => "E1",
            };
            assert_eq!(crew, [expected], "vehicle: {context}");
        }
    }
}

/// `0x00707D81..0x00707D8B` asks the Country's side, not the House's: Neutral's
/// armed object still takes the 15% draw every armed object of a Country with
/// a side takes, though either answer is a Technician.
#[test]
fn a_neutral_armed_object_still_draws_the_technician_roll() {
    let (sim, rules) = special_houses(false, true, ScenarioGameMode::Skirmish);
    for (owner, side) in [("Neutral", -1), ("Special", -1), ("Other", 3)] {
        let house = &sim.houses[&sim.interner.get(owner).unwrap()];
        assert_eq!(crew_side(&sim.session, &sim.interner, &rules, house), side);
        for armed in [false, true] {
            let mut rng = SimRng::new(31);
            let before = rng.native_state_hex();
            let crew = techno_crew_type(
                &mut rng,
                &rules,
                side,
                country_side(&sim.interner, &rules, house),
                armed,
            );
            if side == -1 {
                assert_eq!(crew.as_deref(), Some("CTECH"));
            }
            assert_eq!(rng.native_state_hex() != before, armed, "{owner}");
        }
    }
}

#[test]
fn phobos_passengers_sync_owner_follows_transport_and_reverts_on_exit() {
    use crate::sim::passenger::{
        BoardingArm, DepartureFailure, DepartureRoute, board_passenger, depart_cargo_head,
    };

    let (mut sim, rules, overlays) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Sides]\nGDI=Americans\nNod=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [General]\nPhobos=yes\nPassengers.SyncOwner=yes\n\
         [InfantryTypes]\n0=PAX\n[PAX]\nStrength=125\nSpeed=4\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [VehicleTypes]\n0=HULL\n[HULL]\nStrength=300\nPassengers=2\n",
    );
    assert!(rules.phobos());
    for (name, side) in [("Americans", 0), ("Russians", 1)] {
        let owner = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(owner, side, None, false, 0, 10));
    }
    let american = sim.interner.intern("Americans");
    let russian = sim.interner.intern("Russians");
    let hull = spawn(&mut sim, &rules, "HULL", "Americans", 16, 15);
    let pax = spawn(&mut sim, &rules, "PAX", "Americans", 17, 15);
    assert!(board_passenger(
        &mut sim,
        &rules,
        pax,
        hull,
        BoardingArm::InfantryTransport,
        Some(&overlays),
        &mut Default::default(),
    ));
    sim.change_owner_with_rules(
        hull,
        russian,
        &rules,
        Some(&overlays),
        &mut Default::default(),
    );
    assert_eq!(sim.entities().get(pax).unwrap().owner(), russian);
    let result = depart_cargo_head(
        &mut sim,
        &rules,
        hull,
        DepartureRoute::Vehicle,
        |sim, passenger, _| {
            assert_eq!(
                sim.substrate.entities.get(passenger).unwrap().owner(),
                american,
                "the departing passenger reverts before placement"
            );
            Err(DepartureFailure::Placement)
        },
        &mut Default::default(),
    );
    assert_eq!(result, Err(DepartureFailure::Placement));
    assert_eq!(sim.entities().get(pax).unwrap().owner(), american);
}

/// Phobos' dying-unit cargo owner restore (`0x737F80`) runs before Ares'
/// survivor hook. The restore must not hold the exit-revert latch, so an
/// `AutoDeath.OnOwnerChange.IgnoreRevertOnExit` passenger sees the restore as
/// an ordinary owner change and remains marked for death.
#[test]
fn phobos_ares_dying_transport_restores_owner_before_survivors() {
    use crate::sim::passenger::{BoardingArm, board_passenger};

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, overlays) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Sides]\nGDI=Americans\nNod=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [General]\nPhobos=yes\nPassengers.SyncOwner=yes\n\
         [InfantryTypes]\n0=PAX\n[PAX]\nStrength=125\nSpeed=4\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         AutoDeath.Behavior=kill\nAutoDeath.OnOwnerChange=yes\n\
         AutoDeath.OnOwnerChange.IgnoreRevertOnExit=yes\nAutoDeath.AllowLimboed=yes\n\
         [VehicleTypes]\n0=HULL\n[HULL]\nStrength=300\nPassengers=2\n\
         Crewed=no\nSurvivor.Pilots=0\nSurvivor.PassengerChance=100\n\
         Survivor.ElitePassengerChance=100\n\
         [Warheads]\n0=KILLWH\n\
         [KILLWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    assert!(rules.ares() && rules.phobos());
    for (name, side) in [("Americans", 0), ("Russians", 1)] {
        let owner = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(owner, side, None, false, 0, 10));
    }
    let american = sim.interner.intern("Americans");
    let russian = sim.interner.intern("Russians");
    let hull = spawn(&mut sim, &rules, "HULL", "Americans", 16, 15);
    let pax = spawn(&mut sim, &rules, "PAX", "Americans", 17, 15);
    assert!(board_passenger(
        &mut sim,
        &rules,
        pax,
        hull,
        BoardingArm::InfantryTransport,
        Some(&overlays),
        &mut Default::default(),
    ));
    sim.change_owner_with_rules(
        hull,
        russian,
        &rules,
        Some(&overlays),
        &mut Default::default(),
    );
    assert_eq!(sim.entities().get(pax).unwrap().owner(), russian);
    assert!(
        sim.entities()
            .get(pax)
            .unwrap()
            .seldom
            .should_be_dead
            .is_set(),
        "the transport owner sync marked the passenger for AutoDeath"
    );

    let warhead = sim.interner.intern("KILLWH");
    let hit = EntityDamageEvent::direct_receiver(
        hull,
        100_000,
        0,
        RAD_NO_ATTACKER,
        None,
        warhead,
        ReceiverCallFlags {
            ignore_defenses: false,
            arg6: false,
        },
    );
    sim.commit_noncombat_aoe_hits(&rules, Some(&overlays), &[hit], &mut Default::default());

    let passenger = sim.entities().get(pax).expect("the passenger survived");
    assert_eq!(
        passenger.owner(),
        american,
        "the dying unit restores the passenger's recorded owner"
    );
    assert!(
        passenger.seldom.should_be_dead.is_set(),
        "the pre-Ares restore is not the exit-revert latch, so AutoDeath still fires"
    );
}

/// Phobos' LeaveTransport hook (`0x4DE722`) runs after `RemoveFirstPassenger`
/// and before the native gunner check/RemoveGunner (`0x4DE724..0x4DE742`).
/// A temporal gunner's transfer back to the departing passenger samples the
/// house ROF bias inside `RemoveGunner`, so the restored owner must already
/// be visible there.
#[test]
fn phobos_departure_reverts_passenger_before_gunner_remove() {
    use crate::rules::rule_policy::RulePolicy;
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::passenger::{BoardingArm, DepartureRoute, board_passenger, depart_cargo_head};

    let (mut sim, mut rules, overlays) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[Countries]\n0=Americans\n1=Russians\n\
             [Sides]\nGDI=Americans\nNod=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [General]\nPhobos=yes\nPassengers.SyncOwner=yes\n\
             [InfantryTypes]\n0=PAX\n[PAX]\nStrength=125\nSpeed=4\n\
             Primary=TEMPGUN\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [VehicleTypes]\n0=HULL\n1=DUMMY\n\
             [HULL]\nStrength=300\nPassengers=2\nGunner=yes\n\
             [DUMMY]\nStrength=1000\nSpeed=0\n\
             [Weapons]\n0=TEMPGUN\n\
             [TEMPGUN]\nDamage=1\nROF=200\nRange=5\n\
             Projectile=InvisibleLow\nWarhead=TEMPWH\n\
             [Projectiles]\n0=InvisibleLow\n\
             [InvisibleLow]\nInviso=yes\n\
             [Warheads]\n0=TEMPWH\n\
             [TEMPWH]\nTemporal=yes\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    rules.general.difficulty_rows[HouseDifficulty::Hard.table_index()].rof = 1.5;
    assert!(rules.phobos());
    let american = sim.interner.intern("Americans");
    let russian = sim.interner.intern("Russians");
    sim.houses
        .register(HouseState::new(american, 0, None, false, 0, 10));
    let mut russian_house = HouseState::new(russian, 1, None, false, 0, 10);
    russian_house.set_difficulty_from_rules_for_test(
        HouseDifficulty::Hard,
        &rules.general,
        Default::default(),
        RulePolicy::default(),
        1,
        0,
    );
    assert_eq!(russian_house.rof_bias().bits(), 1.5_f64.to_bits());
    sim.houses.register(russian_house);

    let hull = spawn(&mut sim, &rules, "HULL", "Americans", 16, 15);
    let pax = spawn(&mut sim, &rules, "PAX", "Americans", 17, 15);
    let dummy = spawn(&mut sim, &rules, "DUMMY", "Americans", 18, 15);
    sim.temporal_initiate_warp(
        pax,
        Some(dummy),
        &rules,
        Some(&overlays),
        &mut Default::default(),
    );
    assert!(board_passenger(
        &mut sim,
        &rules,
        pax,
        hull,
        BoardingArm::InfantryTransport,
        Some(&overlays),
        &mut Default::default(),
    ));
    assert!(
        sim.substrate
            .entities
            .get(hull)
            .and_then(|entity| entity.temporal().link())
            .is_some(),
        "boarding moved the temporal link to the gunner transport"
    );
    sim.change_owner_with_rules(
        hull,
        russian,
        &rules,
        Some(&overlays),
        &mut Default::default(),
    );
    assert_eq!(sim.entities().get(pax).unwrap().owner(), russian);
    let frame = sim.session.binary_frame() as i32;
    sim.substrate
        .entities
        .rearm_timer_mut(hull)
        .unwrap()
        .start(frame, 100);
    assert!(
        sim.substrate
            .entities
            .rearm_timer(hull)
            .unwrap()
            .remaining(frame)
            != 0
    );

    let result = depart_cargo_head(
        &mut sim,
        &rules,
        hull,
        DepartureRoute::Vehicle,
        |_, _, _| Ok(()),
        &mut Default::default(),
    );
    assert_eq!(result, Ok(()));
    assert_eq!(sim.entities().get(pax).unwrap().owner(), american);
    let duration = sim.substrate.entities.rearm_timer(pax).unwrap().duration();
    assert!(
        (200..=202).contains(&duration),
        "RemoveGunner must sample the restored American ROF bias (200..202), got {duration}"
    );
}
