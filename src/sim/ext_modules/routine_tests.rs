//! Integration tests for engine-side micro routines (`AttachRoutine` 1043,
//! `DetachRoutine` 1044; RFC 0001 §6i, §6j).

use super::{ATTACH_ROUTINE, DETACH_ROUTINE};
use crate::rules::ruleset::RuleSet;
use crate::sim::cloak_disguise::CloakRuntime;
use crate::sim::combat::TargetKind;
use crate::sim::ext_modules::{Host, ModuleSource, cell_ref};
use crate::sim::ext_state::routines::{
    HeldRoutine, MAX_ROUTINES_PER_ORIGIN, RoutineKind, RoutineParams, RoutinePhase, RoutineStage,
};
use crate::sim::mission::MissionType;
use crate::sim::rng::SimRng;
use crate::sim::world::{FrameEffects, Simulation, intern_rule_type_ids};
use vera20k_wasm_ext::{
    ActionParams, SimHost, Status, TABLE_ACTION, action_kind_id, action_kind_name, routine_kind,
};

fn test_rules() -> RuleSet {
    let drive = "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let foot = "Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Infantry\n";
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n2=Neutral\n\
         [Neutral]\nMultiplayPassive=yes\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Weapons]\n0=Cannon\n1=ArtyGun\n2=DogBite\n\
         [Cannon]\nDamage=50\nROF=30\nRange=5\nWarhead=AP\nProjectile=Shell\n\
         [ArtyGun]\nDamage=60\nROF=30\nRange=7\nMinimumRange=3\nWarhead=AP\nProjectile=Shell\n\
         [DogBite]\nDamage=100\nROF=15\nRange=5\nWarhead=AP\nProjectile=Shell\n\
         [Projectiles]\n0=Shell\n[Shell]\nInviso=yes\nAG=yes\nAA=no\n\
         [VehicleTypes]\n0=MTNK\n1=ARTY\n2=MIRAGE\n\
         [MTNK]\nStrength=300\nSpeed=4\nPrimary=Cannon\n{drive}\
         [ARTY]\nStrength=200\nSpeed=3\nPrimary=ArtyGun\n{drive}\
         [MIRAGE]\nStrength=200\nSpeed=4\nPrimary=Cannon\nDisguiseWhenStill=yes\n{drive}\
         [AircraftTypes]\n0=ORCA\n\
         [ORCA]\nStrength=150\nSpeed=14\nAmmo=2\nPrimary=Cannon\n\
         Locomotor={{4A582746-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Fly\n\
         [InfantryTypes]\n0=SPY\n1=ENGI\n2=E1\n3=DOG\n\
         [SPY]\nStrength=100\nSpeed=4\nInfiltrate=yes\nAgent=yes\n{foot}\
         [ENGI]\nStrength=100\nSpeed=4\nEngineer=yes\n{foot}\
         [E1]\nStrength=125\nSpeed=4\nPrimary=Cannon\n{foot}\
         [DOG]\nStrength=100\nSpeed=6\nPrimary=DogBite\nDetectDisguise=yes\n{foot}\
         [BuildingTypes]\n0=GAPOWR\n1=CAOIL\n2=WALLB\n\
         [GAPOWR]\nStrength=500\nFoundation=2x2\nSpyable=yes\nCapturable=yes\n\
         [CAOIL]\nStrength=600\nFoundation=2x2\nCapturable=yes\nRepairable=yes\n\
         [WALLB]\nStrength=400\nFoundation=1x1\nSpyable=no\nCapturable=no\n"
    ));
    RuleSet::from_ini(&ini).expect("routine test rules")
}

struct RoutineArena {
    sim: Simulation,
    ru_tank: u64,
    ru_arty: u64,
    ru_dog: u64,
    ru_jet: u64,
    ru_jet2: u64,
    ru_spy: u64,
    ru_engi: u64,
    ru_gi: u64,
    us_tank: u64,
    us_tank2: u64,
    us_powr: u64,
    us_wall: u64,
    neutral_oil: u64,
}

fn build_arena(rules: &RuleSet) -> RoutineArena {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 0x43, 64);
    let neutral_id = sim.interner_mut_for_test().intern("Neutral");
    let mut neutral = crate::sim::house_state::HouseState::new(neutral_id, 0, None, false, 0, 10);
    neutral.set_multiplay_passive_for_test(true);
    sim.houses_mut_for_test().register(neutral);
    intern_rule_type_ids(sim.interner_mut_for_test(), rules);
    sim.resolve_type_handles(rules);
    let mut spawn = |kind: &str, house: &str, x: u16, y: u16| {
        sim.spawn_object(kind, house, x, y, 0, rules)
            .unwrap_or_else(|| panic!("{kind} for {house} at ({x}, {y})"))
    };
    let ru_tank = spawn("MTNK", "Russians", 8, 8);
    let ru_arty = spawn("ARTY", "Russians", 22, 8);
    let ru_dog = spawn("DOG", "Russians", 8, 12);
    let ru_jet = spawn("ORCA", "Russians", 6, 6);
    let ru_jet2 = spawn("ORCA", "Russians", 6, 7);
    let ru_spy = spawn("SPY", "Russians", 10, 18);
    let ru_engi = spawn("ENGI", "Russians", 18, 18);
    let ru_gi = spawn("E1", "Russians", 10, 16);
    let us_tank = spawn("MTNK", "Americans", 12, 8);
    let us_tank2 = spawn("MTNK", "Americans", 12, 10);
    let us_powr = spawn("GAPOWR", "Americans", 16, 18);
    let us_wall = spawn("WALLB", "Americans", 14, 18);
    let neutral_oil = spawn("CAOIL", "Neutral", 22, 18);
    sim.resolve_type_handles(rules);
    RoutineArena {
        sim,
        ru_tank,
        ru_arty,
        ru_dog,
        ru_jet,
        ru_jet2,
        ru_spy,
        ru_engi,
        ru_gi,
        us_tank,
        us_tank2,
        us_powr,
        us_wall,
        neutral_oil,
    }
}

fn call_action(
    sim: &mut Simulation,
    rules: &RuleSet,
    source: ModuleSource,
    kind: i32,
    target: i64,
    params: &ActionParams,
) -> Result<(i64, Status), vera20k_wasm_ext::Invalid> {
    let mut frame_effects = FrameEffects::default();
    let mut rng = SimRng::new(7);
    let mut orders = Vec::new();
    let mut host = Host {
        sim,
        rules,
        overlay_registry: None,
        frame_effects: &mut frame_effects,
        rng: &mut rng,
        source,
        name: None,
        orders: &mut orders,
        rules_ini: None,
        read_batch: None,
    };
    host.action(kind, target, params, "")
}

fn mission_of(sim: &Simulation, id: u64) -> Option<MissionType> {
    sim.entities()
        .mission(id)
        .and_then(|m| m.queued().known().or_else(|| m.current().known()))
}

fn step_routines(sim: &mut Simulation, rules: &RuleSet, frames: usize) {
    let mut frame_effects = FrameEffects::default();
    for _ in 0..frames {
        sim.step_ext_module_routines(rules, None, &mut frame_effects);
    }
}

#[test]
fn has_kind_and_name_lookup_expose_attach_and_detach_routine() {
    let rules = test_rules();
    let mut arena = build_arena(&rules);
    let mut frame_effects = FrameEffects::default();
    let mut rng = SimRng::new(1);
    let mut orders = Vec::new();
    let mut host = Host {
        sim: &mut arena.sim,
        rules: &rules,
        overlay_registry: None,
        frame_effects: &mut frame_effects,
        rng: &mut rng,
        source: ModuleSource::Mod,
        name: None,
        orders: &mut orders,
        rules_ini: None,
        read_batch: None,
    };
    assert!(host.has_kind(TABLE_ACTION, ATTACH_ROUTINE));
    assert!(host.has_kind(TABLE_ACTION, DETACH_ROUTINE));
    assert_eq!(action_kind_id("AttachRoutine"), Some(ATTACH_ROUTINE));
    assert_eq!(action_kind_id("DetachRoutine"), Some(DETACH_ROUTINE));
    assert_eq!(
        action_kind_name(ATTACH_ROUTINE),
        Some(Some("AttachRoutine"))
    );
    assert_eq!(
        action_kind_name(DETACH_ROUTINE),
        Some(Some("DetachRoutine"))
    );
}

#[test]
fn attach_routine_steps_kite_respects_min_range_skips_air_and_detaches_cleanly() {
    let rules = test_rules();
    let mut arena = build_arena(&rules);

    // Attach Kite with hold_frames = 1 (immediate step, exact 1-frame cadence).
    let (val, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Mod,
        ATTACH_ROUTINE,
        arena.ru_tank as i64,
        &ActionParams {
            id: routine_kind::KITE,
            arg: 250,
            arg2: 3,
            value: 10,
            value2: 1,
            ..Default::default()
        },
    )
    .expect("valid AttachRoutine");
    assert_eq!((val, status), (0, Status::Ok));
    assert_eq!(
        arena
            .sim
            .ext_modules()
            .held()
            .routines()
            .get(&arena.ru_tank)
            .map(|r| r.kind),
        Some(RoutineKind::Kite)
    );

    // Step routines: tank at (8, 8) sees enemy tank at (12, 8) (4 cells <= Range 5)
    // and issues Attack on us_tank.
    step_routines(&mut arena.sim, &rules, 1);
    assert_eq!(
        arena.sim.entities().attack_target_of(arena.ru_tank),
        Some(TargetKind::Entity(arena.us_tank))
    );

    // Artillery at (22, 8) with MinimumRange=3 facing a hostile tank spawned at
    // (23, 8) (1 cell away) must step back (Withdraw / Move), not Attack.
    let close_enemy = arena
        .sim
        .spawn_object("MTNK", "Americans", 23, 8, 0, &rules)
        .expect("close enemy");
    arena.sim.resolve_type_handles(&rules);
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Mod,
        ATTACH_ROUTINE,
        arena.ru_arty as i64,
        &ActionParams {
            id: routine_kind::KITE,
            arg2: 3,
            value: 10,
            value2: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(status, Status::Ok);
    step_routines(&mut arena.sim, &rules, 1);
    assert_eq!(
        arena
            .sim
            .ext_modules()
            .held()
            .routines()
            .get(&arena.ru_arty)
            .map(|r| r.phase.stage),
        Some(RoutineStage::Withdraw)
    );
    assert_eq!(
        mission_of(&arena.sim, arena.ru_arty),
        Some(MissionType::Move)
    );
    let _ = close_enemy;

    // Ground-only tank (AG=yes, AA=no) ignores an airborne enemy aircraft overhead.
    let solo_tank = arena
        .sim
        .spawn_object("MTNK", "Russians", 45, 45, 0, &rules)
        .expect("solo tank");
    let enemy_air = arena
        .sim
        .spawn_object("ORCA", "Americans", 47, 45, 0, &rules)
        .expect("enemy air");
    arena.sim.resolve_type_handles(&rules);
    if let Some(air) = arena.sim.entity_mut_for_test(enemy_air) {
        air.position.set_exact_z_leptons_for_test(Some(500));
    }
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Mod,
        ATTACH_ROUTINE,
        solo_tank as i64,
        &ActionParams {
            id: routine_kind::KITE,
            value: 6,
            value2: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(status, Status::Ok);
    step_routines(&mut arena.sim, &rules, 1);
    assert!(
        !arena
            .sim
            .ext_modules()
            .held()
            .routines()
            .contains_key(&solo_tank),
        "ground-only tank must not target an airborne aircraft and should fall back"
    );

    // Mismatched DetachRoutine kind keeps ru_tank's Kite routine attached.
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Mod,
        DETACH_ROUTINE,
        arena.ru_tank as i64,
        &ActionParams {
            id: routine_kind::RETREAT,
            ..Default::default()
        },
    )
    .expect("mismatched DetachRoutine");
    assert_eq!(status, Status::Ok);
    assert!(
        arena
            .sim
            .ext_modules()
            .held()
            .routines()
            .contains_key(&arena.ru_tank)
    );

    // DetachRoutine with -1 removes any kind owned by this origin, and a repeat
    // detach is idempotent (Ok).
    for _ in 0..2 {
        let (_, status) = call_action(
            &mut arena.sim,
            &rules,
            ModuleSource::Mod,
            DETACH_ROUTINE,
            arena.ru_tank as i64,
            &ActionParams {
                id: -1,
                ..Default::default()
            },
        )
        .expect("wildcard DetachRoutine");
        assert_eq!(status, Status::Ok);
    }
    assert!(
        !arena
            .sim
            .ext_modules()
            .held()
            .routines()
            .contains_key(&arena.ru_tank)
    );
}

#[test]
fn attach_routine_enforces_house_eligibility_bot_isolation_cross_origin_and_quota() {
    let rules = test_rules();
    let mut arena = build_arena(&rules);
    let ru_owner = arena.sim.entities().get(arena.ru_tank).unwrap().owner();
    let us_owner = arena.sim.entities().get(arena.us_tank).unwrap().owner();
    let ru_house = arena.sim.houses().index_of(ru_owner).unwrap();
    let us_house = arena.sim.houses().index_of(us_owner).unwrap();

    // Americans starts as the human seat in `rival_arena` -> refused.
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Mod,
        ATTACH_ROUTINE,
        arena.us_tank as i64,
        &ActionParams {
            id: routine_kind::KITE,
            ..Default::default()
        },
    )
    .expect("human house attach");
    assert_eq!(status, Status::Refused);

    // Make Americans computer (clearing both is_human and player_control) so we
    // can test cross-origin, quota, and live human-switch detachment.
    let us_state = arena
        .sim
        .houses_mut_for_test()
        .get_mut(&us_owner)
        .expect("Americans");
    us_state.set_is_human_for_test(false);
    us_state.set_player_control_for_test(false);

    // Mod attaches to us_tank -> Map cannot overwrite or detach Mod's routine (L5).
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Mod,
        ATTACH_ROUTINE,
        arena.us_tank as i64,
        &ActionParams {
            id: routine_kind::KITE,
            value2: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(status, Status::Ok);
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Map,
        ATTACH_ROUTINE,
        arena.us_tank as i64,
        &ActionParams {
            id: routine_kind::RETREAT,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(status, Status::Refused);

    // Switching house to human mid-match auto-detaches its running routine (L3).
    arena
        .sim
        .houses_mut_for_test()
        .get_mut(&us_owner)
        .expect("Americans")
        .set_is_human_for_test(true);
    step_routines(&mut arena.sim, &rules, 1);
    assert!(
        !arena
            .sim
            .ext_modules()
            .held()
            .routines()
            .contains_key(&arena.us_tank)
    );
    arena
        .sim
        .houses_mut_for_test()
        .get_mut(&us_owner)
        .expect("Americans")
        .set_is_human_for_test(false);

    // Seat Bot(0) on Russians.
    assert!(
        arena
            .sim
            .ext_modules_mut()
            .claims_mut_for_test()
            .seat_bot_for_test(ru_house as u32, 0)
    );

    // Non-bot module cannot attach to a bot seat's unit.
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Mod,
        ATTACH_ROUTINE,
        arena.ru_tank as i64,
        &ActionParams {
            id: routine_kind::KITE,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(status, Status::Refused);

    // Bot(0) can attach to its own unit, but not to Americans' unit.
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Bot(0),
        ATTACH_ROUTINE,
        arena.ru_tank as i64,
        &ActionParams {
            id: routine_kind::KITE,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(status, Status::Ok);
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Bot(0),
        ATTACH_ROUTINE,
        arena.us_tank as i64,
        &ActionParams {
            id: routine_kind::KITE,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(status, Status::Refused);

    // Per-origin quota isolation (M2): filling Mod to MAX_ROUTINES_PER_ORIGIN
    // refuses Mod's 513th slot while Bot(0) and Map can still attach freely.
    for fake_id in 100_000..(100_000 + MAX_ROUTINES_PER_ORIGIN as u64) {
        assert!(arena.sim.ext_modules_mut().attach_routine(
            fake_id,
            HeldRoutine::new(
                RoutineKind::Kite,
                ModuleSource::Mod,
                us_house as u32,
                RoutineParams::default(),
                RoutinePhase::default(),
            ),
        ));
    }
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Mod,
        ATTACH_ROUTINE,
        arena.us_tank as i64,
        &ActionParams {
            id: routine_kind::KITE,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(status, Status::Refused);
    // Map has its own independent 512 quota -> succeeds!
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Map,
        ATTACH_ROUTINE,
        arena.us_tank as i64,
        &ActionParams {
            id: routine_kind::KITE,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(status, Status::Ok);

    // Retiring Bot(0) removes Bot(0)'s routine without touching Map's routine.
    let mut triggers = crate::sim::trigger_runtime::TriggerRuntime::default();
    let mut trigger_effects = crate::sim::world::FrameChannel::default();
    arena.sim.ext_modules_mut().retire_source(
        &mut triggers,
        &mut trigger_effects,
        ModuleSource::Bot(0),
        "test retire".to_owned(),
    );
    assert!(
        !arena
            .sim
            .ext_modules()
            .held()
            .routines()
            .contains_key(&arena.ru_tank)
    );
    assert!(
        arena
            .sim
            .ext_modules()
            .held()
            .routines()
            .contains_key(&arena.us_tank)
    );

    // Defeated computer house is refused.
    arena
        .sim
        .houses_mut_for_test()
        .get_mut(&ru_owner)
        .expect("Russians")
        .set_is_defeated_for_test(true);
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Bot(0),
        ATTACH_ROUTINE,
        arena.ru_tank as i64,
        &ActionParams {
            id: routine_kind::KITE,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(status, Status::Refused);
}

#[test]
fn attach_routine_validates_kind_category_target_and_bounds() {
    let rules = test_rules();
    let mut arena = build_arena(&rules);

    // Invalid kind and out-of-range parameters return Invalid.
    assert!(
        call_action(
            &mut arena.sim,
            &rules,
            ModuleSource::Mod,
            ATTACH_ROUTINE,
            arena.ru_tank as i64,
            &ActionParams {
                id: 99,
                ..Default::default()
            },
        )
        .is_err()
    );
    assert!(
        call_action(
            &mut arena.sim,
            &rules,
            ModuleSource::Mod,
            ATTACH_ROUTINE,
            arena.ru_tank as i64,
            &ActionParams {
                id: routine_kind::KITE,
                arg: 1001,
                ..Default::default()
            },
        )
        .is_err()
    );
    assert!(
        call_action(
            &mut arena.sim,
            &rules,
            ModuleSource::Mod,
            ATTACH_ROUTINE,
            arena.ru_tank as i64,
            &ActionParams {
                id: routine_kind::KITE,
                value: 65,
                ..Default::default()
            },
        )
        .is_err()
    );

    // Structure refused; AirSplit requires Aircraft; Kite refuses Aircraft (L6).
    assert_eq!(
        call_action(
            &mut arena.sim,
            &rules,
            ModuleSource::Mod,
            ATTACH_ROUTINE,
            arena.us_powr as i64,
            &ActionParams {
                id: routine_kind::RETREAT,
                ..Default::default()
            },
        )
        .unwrap()
        .1,
        Status::Refused
    );
    assert_eq!(
        call_action(
            &mut arena.sim,
            &rules,
            ModuleSource::Mod,
            ATTACH_ROUTINE,
            arena.ru_tank as i64,
            &ActionParams {
                id: routine_kind::AIR_SPLIT,
                ..Default::default()
            },
        )
        .unwrap()
        .1,
        Status::Refused
    );
    assert_eq!(
        call_action(
            &mut arena.sim,
            &rules,
            ModuleSource::Mod,
            ATTACH_ROUTINE,
            arena.ru_jet as i64,
            &ActionParams {
                id: routine_kind::KITE,
                ..Default::default()
            },
        )
        .unwrap()
        .1,
        Status::Refused
    );
    assert_eq!(
        call_action(
            &mut arena.sim,
            &rules,
            ModuleSource::Mod,
            ATTACH_ROUTINE,
            arena.ru_jet as i64,
            &ActionParams {
                id: routine_kind::AIR_SPLIT,
                ..Default::default()
            },
        )
        .unwrap()
        .1,
        Status::Ok
    );

    // SpyApproach requires legal infiltrate/capture eligibility (H2 + M5):
    // - GI refused even against capturable/spyable building;
    // - Spy refused against non-Spyable building or non-structure;
    // - Spy accepted against Spyable enemy building;
    // - Engineer accepted against neutral Capturable Oil Derrick!
    for (actor, target) in [
        (arena.ru_gi, arena.us_powr),
        (arena.ru_tank, arena.us_powr),
        (arena.ru_spy, arena.us_tank),
        (arena.ru_spy, arena.us_wall),
        (arena.ru_engi, arena.us_wall),
    ] {
        assert_eq!(
            call_action(
                &mut arena.sim,
                &rules,
                ModuleSource::Mod,
                ATTACH_ROUTINE,
                actor as i64,
                &ActionParams {
                    id: routine_kind::SPY_APPROACH,
                    other: target as i64,
                    ..Default::default()
                },
            )
            .unwrap()
            .1,
            Status::Refused,
            "expected Refused for actor {actor} targeting {target}"
        );
    }
    assert_eq!(
        call_action(
            &mut arena.sim,
            &rules,
            ModuleSource::Mod,
            ATTACH_ROUTINE,
            arena.ru_spy as i64,
            &ActionParams {
                id: routine_kind::SPY_APPROACH,
                other: arena.us_powr as i64,
                ..Default::default()
            },
        )
        .unwrap()
        .1,
        Status::Ok
    );
    assert_eq!(
        call_action(
            &mut arena.sim,
            &rules,
            ModuleSource::Mod,
            ATTACH_ROUTINE,
            arena.ru_engi as i64,
            &ActionParams {
                id: routine_kind::SPY_APPROACH,
                other: arena.neutral_oil as i64,
                ..Default::default()
            },
        )
        .unwrap()
        .1,
        Status::Ok
    );
}

#[test]
fn attached_routine_respects_cloak_disguise_and_state_hash_neutrality() {
    let rules = test_rules();
    let mut arena = build_arena(&rules);

    // Populate unrelated ActionHeld state (`AllowType`) first so we prove
    // ActionHeld's Hash stays strictly identical when `routines` is empty.
    let ru_owner = arena.sim.entities().get(arena.ru_tank).unwrap().owner();
    let ru_house = arena.sim.houses().index_of(ru_owner).unwrap() as u32;
    arena.sim.set_module_type_allowed(ru_house, 1, false);
    let hash_ext = |sim: &Simulation| {
        use std::hash::Hasher;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        sim.ext_modules().hash_state(&mut h);
        h.finish()
    };
    let baseline_hash = hash_ext(&arena.sim);
    let baseline_digests: Vec<u32> = arena.sim.ext_modules().checksum_digests().collect();

    // Cloak us_tank and us_tank2 -> Kite on ru_tank must not see them and falls back.
    for id in [arena.us_tank, arena.us_tank2] {
        let mut cloak = CloakRuntime::new(0);
        cloak.set_state_for_test(2);
        if let Some(ent) = arena.sim.entity_mut_for_test(id) {
            ent.install_cloak(Some(Box::new(cloak)));
        }
    }

    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Mod,
        ATTACH_ROUTINE,
        arena.ru_tank as i64,
        &ActionParams {
            id: routine_kind::KITE,
            value: 6,
            value2: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(status, Status::Ok);
    assert_ne!(hash_ext(&arena.sim), baseline_hash);
    assert_ne!(
        arena
            .sim
            .ext_modules()
            .checksum_digests()
            .collect::<Vec<_>>(),
        baseline_digests
    );

    step_routines(&mut arena.sim, &rules, 1);
    assert!(
        !arena
            .sim
            .ext_modules()
            .held()
            .routines()
            .contains_key(&arena.ru_tank)
    );
    assert_eq!(hash_ext(&arena.sim), baseline_hash);
    assert_eq!(
        arena
            .sim
            .ext_modules()
            .checksum_digests()
            .collect::<Vec<_>>(),
        baseline_digests
    );

    // Disguise check (H1): spawn a disguised Mirage Tank right next to ru_tank
    // and ru_dog. Non-detector ru_tank must ignore it; DetectDisguise=yes ru_dog
    // must detect and engage it!
    let mirage = arena
        .sim
        .spawn_object("MIRAGE", "Americans", 9, 10, 0, &rules)
        .expect("mirage");
    arena.sim.resolve_type_handles(&rules);
    if let Some(ent) = arena.sim.entity_mut_for_test(mirage) {
        let mut disguise = crate::sim::cloak_disguise::DisguiseRuntime::new(0);
        disguise.acquire(0, None, Some(ru_owner));
        *ent.disguise_mut_for_test() = disguise;
    }
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Mod,
        ATTACH_ROUTINE,
        arena.ru_tank as i64,
        &ActionParams {
            id: routine_kind::KITE,
            value: 6,
            value2: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(status, Status::Ok);
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Mod,
        ATTACH_ROUTINE,
        arena.ru_dog as i64,
        &ActionParams {
            id: routine_kind::KITE,
            value: 6,
            value2: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(status, Status::Ok);

    step_routines(&mut arena.sim, &rules, 1);
    assert!(
        !arena
            .sim
            .ext_modules()
            .held()
            .routines()
            .contains_key(&arena.ru_tank),
        "non-detector must not see through disguise"
    );
    assert_eq!(
        arena.sim.entities().attack_target_of(arena.ru_dog),
        Some(TargetKind::Entity(mirage)),
        "DetectDisguise=yes unit must detect disguised target"
    );
}

#[test]
fn spy_approach_neutral_capture_air_split_and_retreat_end_to_end() {
    let rules = test_rules();
    let mut arena = build_arena(&rules);

    // 1. SpyApproach on neutral Oil Derrick issues Capture when no armed guard
    //    is within standoff (H2).
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Mod,
        ATTACH_ROUTINE,
        arena.ru_engi as i64,
        &ActionParams {
            id: routine_kind::SPY_APPROACH,
            arg2: 3,
            value2: 1,
            other: arena.neutral_oil as i64,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(status, Status::Ok);
    step_routines(&mut arena.sim, &rules, 1);
    assert_eq!(
        mission_of(&arena.sim, arena.ru_engi),
        Some(MissionType::Capture)
    );

    // 2. Spawning an armed enemy tank within standoff forces Avoid -> Move away (H3).
    let _patrol = arena
        .sim
        .spawn_object("MTNK", "Americans", 19, 18, 0, &rules)
        .expect("patrol");
    arena.sim.resolve_type_handles(&rules);
    step_routines(&mut arena.sim, &rules, 1);
    assert_eq!(
        arena
            .sim
            .ext_modules()
            .held()
            .routines()
            .get(&arena.ru_engi)
            .map(|r| r.phase.stage),
        Some(RoutineStage::Avoid)
    );
    assert_eq!(
        mission_of(&arena.sim, arena.ru_engi),
        Some(MissionType::Move)
    );

    // 3. AirSplit on two jets splits fire across two distinct enemy tanks (M6).
    for jet in [arena.ru_jet, arena.ru_jet2] {
        let (_, status) = call_action(
            &mut arena.sim,
            &rules,
            ModuleSource::Mod,
            ATTACH_ROUTINE,
            jet as i64,
            &ActionParams {
                id: routine_kind::AIR_SPLIT,
                value: 12,
                value2: 1,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(status, Status::Ok);
    }
    step_routines(&mut arena.sim, &rules, 1);
    let t1 = arena.sim.entities().attack_target_of(arena.ru_jet);
    let t2 = arena.sim.entities().attack_target_of(arena.ru_jet2);
    assert!(t1.is_some() && t2.is_some());
    assert_ne!(
        t1, t2,
        "AirSplit must spread two aircraft across distinct targets"
    );

    // 4. Unconditional Retreat (arg = -1) pulls a healthy unit to its rally post (L4).
    let (_, status) = call_action(
        &mut arena.sim,
        &rules,
        ModuleSource::Mod,
        ATTACH_ROUTINE,
        arena.ru_tank as i64,
        &ActionParams {
            id: routine_kind::RETREAT,
            arg: -1,
            value2: 1,
            cell: cell_ref(4, 4),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(status, Status::Ok);
    step_routines(&mut arena.sim, &rules, 1);
    assert_eq!(
        mission_of(&arena.sim, arena.ru_tank),
        Some(MissionType::Move)
    );
}
