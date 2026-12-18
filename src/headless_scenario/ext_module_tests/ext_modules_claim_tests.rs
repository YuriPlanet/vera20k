//! House domain claims (RFC 0001 6i) on the retail Battle against one
//! computer house: a `Production` claim stops the native AI building, a
//! human house refuses claims, a stopped module releases its claims, a save
//! keeps them, a "mod AI" seat starts with every domain claimed, and a
//! `Forces` claim keeps the base defense response off the house's ordered
//! units.

use vera20k_wasm_ext::{DOMAIN_ALL, DOMAIN_PRODUCTION, Status};

use super::tests::spawn_for_computer;
use super::tests::{
    ext_hash, install, mem_i32, prop, saved_and_loaded, scenario_with_computer,
    session_with_computer,
};
use super::{ModuleSource, cell_ref, house_ref};
use crate::headless_scenario::HeadlessScenario;
use crate::map::entities::EntityCategory;
use crate::sim::world::terrain_cell_level;

/// (the computer house's index, the player's house index).
fn houses(scene: &HeadlessScenario) -> (usize, usize) {
    let sim = scene.sim();
    let computer = sim
        .interner()
        .get("Computer1")
        .and_then(|id| sim.houses().index_of(id))
        .expect("the battle has a computer house");
    let human = sim
        .houses()
        .order()
        .iter()
        .position(|id| sim.houses()[id].is_human())
        .expect("the battle has a player");
    (computer, human)
}

/// Live structures house `index` owns.
fn structures(scene: &HeadlessScenario, index: usize) -> usize {
    let sim = scene.sim();
    let owner = sim.houses().order()[index];
    sim.entities()
        .iter_sorted()
        .filter(|&(id, e)| {
            e.owner() == owner
                && e.category() == EntityCategory::Structure
                && sim.entities().is_object_alive(id)
        })
        .count()
}

/// Claims `domains` of `computer` and of `human` in `on_scenario_start`
/// (statuses at 0 and 4, the computer's `ControlDomains` read back at 8);
/// with `stop_after`, its `on_frame` traps on that call.
fn claiming_module(computer: usize, human: usize, domains: i64, stop_after: i32) -> Vec<u8> {
    let (computer, human) = (house_ref(computer), house_ref(human));
    let control = prop("ControlDomains");
    wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "set" (func $set (param i64 i32 i64) (result i32)))
  (import "vera:sim@1.0" "get" (func $get (param i64 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "on_scenario_start")
    (i32.store (i32.const 0) (call $set (i64.const {computer}) (i32.const {control}) (i64.const {domains})))
    (i32.store (i32.const 4) (call $set (i64.const {human}) (i32.const {control}) (i64.const {domains})))
    (drop (call $get (i64.const {computer}) (i32.const {control}) (i32.const 8))))
  (func (export "on_frame")
    (i32.store (i32.const 16) (i32.add (i32.load (i32.const 16)) (i32.const 1)))
    (if (i32.eq (i32.load (i32.const 16)) (i32.const {stop_after})) (then unreachable))))"#
    ))
    .expect("test module parses")
}

/// A module claims the computer's `Production`: while the native AI of an
/// unclaimed run deploys its MCV and builds, the claimed house builds
/// nothing and starts no factory. The player's house refuses the claim.
#[test]
#[ignore = "slow; CI runs it"]
fn a_production_claim_stops_the_computer_building() {
    let Some(mut plain) = scenario_with_computer() else {
        return;
    };
    let mut claimed = scenario_with_computer().expect("second load");
    let (computer, human) = houses(&claimed);
    install(
        &mut claimed,
        ModuleSource::Map,
        &claiming_module(computer, human, DOMAIN_PRODUCTION, -1),
    );
    let start = structures(&plain, computer);
    let mut frames = 0;
    while structures(&plain, computer) < start + 2 && frames < 2400 {
        plain.tick();
        claimed.tick();
        frames += 1;
    }
    assert_eq!(mem_i32(&claimed, 0, 0), Status::Ok as i32);
    assert_eq!(mem_i32(&claimed, 0, 4), Status::Refused as i32);
    assert_eq!(mem_i32(&claimed, 0, 8), DOMAIN_PRODUCTION as i32);
    assert_eq!(
        claimed.sim().ext_modules().claimed_seats(ModuleSource::Map),
        1
    );
    assert!(
        structures(&plain, computer) >= start + 2,
        "the native AI builds within {frames} frames"
    );
    // The MCV's own deploy may stand as a yard; nothing else is built.
    assert!(structures(&claimed, computer) <= start + 1);
    let sim = claimed.sim();
    let owner = sim.houses().order()[computer];
    assert!(
        sim.entities()
            .iter_sorted()
            .filter(|(_, e)| e.owner() == owner)
            .all(|(id, _)| sim.production().factories().building_factory(id).is_none())
    );
}

/// A module that stops releases its claims; a save keeps them.
#[test]
#[ignore = "slow; CI runs it"]
fn a_stopped_module_releases_and_a_save_keeps_its_claims() {
    let Some(mut scene) = scenario_with_computer() else {
        return;
    };
    let (computer, human) = houses(&scene);
    let owner = scene.sim().houses().order()[computer];
    install(
        &mut scene,
        ModuleSource::Map,
        &claiming_module(computer, human, DOMAIN_PRODUCTION, 3),
    );
    scene.tick();
    assert!(scene.sim().module_claims(owner, DOMAIN_PRODUCTION));
    let loaded = saved_and_loaded(&scene);
    assert_eq!(
        loaded.sim().ext_modules().claimed_seats(ModuleSource::Map),
        1
    );
    assert!(loaded.sim().module_claims(owner, DOMAIN_PRODUCTION));
    assert_eq!(ext_hash(&loaded), ext_hash(&scene));
    for _ in 0..3 {
        scene.tick();
    }
    assert!(scene.sim().ext_modules().status()[0].1.is_some());
    assert_eq!(
        scene.sim().ext_modules().claimed_seats(ModuleSource::Map),
        0
    );
    assert!(!scene.sim().module_claims(owner, DOMAIN_PRODUCTION));
    // The house stays a seat: its sight map goes on (RFC 6i "Seat sight").
    assert_eq!(scene.sim().houses().module_seats(), [owner]);
}

/// A "mod AI" seat's house starts with every domain claimed by the mod
/// module when the mod is a controller; otherwise the native AI keeps it.
#[test]
#[ignore = "slow; CI runs it"]
fn a_mod_ai_seat_starts_claimed_only_under_a_controller() {
    let mut session = session_with_computer();
    session.mod_ai_slots = vec![session.opponents[0].raw_slot_index];
    let seats = session.mod_ai_house_names();
    assert_eq!(seats, ["Computer1"]);
    let Some(mut scene) = scenario_with_computer() else {
        return;
    };
    let (computer, _) = houses(&scene);
    let module =
        wat::parse_str(r#"(module (memory (export "memory") 1))"#).expect("test module parses");
    install(&mut scene, ModuleSource::Mod, &module);
    let sim = &mut scene.runtime.simulation;
    sim.seat_mod_ai_houses_for_test(&seats);
    assert_eq!(sim.ext_modules().claimed_seats(ModuleSource::Mod), 0);
    sim.ext_modules_mut().set_controller_for_test(true);
    sim.seat_mod_ai_houses_for_test(&seats);
    assert_eq!(sim.ext_modules().claimed_seats(ModuleSource::Mod), 1);
    assert_eq!(sim.ext_modules().claims().mask(computer), DOMAIN_ALL);
}

/// The cells `min..=max` cells (the larger axis) from `near` on which a
/// `size`-square object stands on flat, walkable, empty ground, nearest
/// rows first.
fn free_ground(
    scene: &HeadlessScenario,
    near: (u16, u16),
    min: u16,
    max: u16,
    size: u16,
) -> Vec<(u16, u16)> {
    let sim = scene.sim();
    let mut found = Vec::new();
    let span = i32::from(max) * 2 + 1;
    for n in 0..span * span {
        let (Ok(x), Ok(y)) = (
            u16::try_from(i32::from(near.0) + n % span - i32::from(max)),
            u16::try_from(i32::from(near.1) + n / span - i32::from(max)),
        ) else {
            continue;
        };
        if x.abs_diff(near.0).max(y.abs_diff(near.1)) < min {
            continue;
        }
        let level = terrain_cell_level(sim.resolved_terrain(), x, y);
        let clear = (x..x + size).all(|cx| {
            (y..y + size).all(|cy| {
                terrain_cell_level(sim.resolved_terrain(), cx, cy) == level
                    && sim
                        .path_grid()
                        .is_some_and(|grid| grid.is_walkable_for_infantry(cx, cy))
                    && sim.occupancy().get(cx, cy).is_none_or(|cell| {
                        cell.is_empty_on(crate::sim::movement::locomotor::MovementLayer::Ground)
                    })
            })
        });
        if clear {
            found.push((x, y));
        }
    }
    assert!(
        !found.is_empty(),
        "no free ground {min}..={max} cells from {near:?}"
    );
    found
}

/// A map module that, in `on_scenario_start`, orders `units` of `house` to
/// Move (order kind 0) to `goal`, its status at 256.
fn moving_module(house: i64, units: &[u64], goal: (u16, u16)) -> Vec<u8> {
    let mut order = 0i32.to_le_bytes().to_vec();
    order.extend((units.len() as i32).to_le_bytes());
    order.extend(cell_ref(goal.0, goal.1).to_le_bytes());
    order.extend(0i64.to_le_bytes());
    for &unit in units {
        order.extend(unit.to_le_bytes());
    }
    let bytes = order
        .iter()
        .map(|b| format!("\\{b:02x}"))
        .collect::<String>();
    wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "order" (func $order (param i64 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 4096) "{bytes}")
  (func (export "on_scenario_start")
    (i32.store (i32.const 256) (call $order (i64.const {house}) (i32.const 4096) (i32.const {len})))))"#,
        len = order.len(),
    ))
    .expect("test module parses")
}

/// What became of the defenders while the player's tank shelled the
/// computer's power plant: the defenders sent to Rescue or at the tank;
/// the most health the plant lost, since the house repairs it; and
/// whether the defenders stayed on their module's Move or idle at its goal.
fn base_defense_run(claim: bool) -> Option<(Vec<u64>, i32, bool)> {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::mission::{MissionId, MissionType};

    let mut scene = scenario_with_computer()?;
    let (house, first, at) = spawn_for_computer(&mut scene, "HTNK");
    let defenders: Vec<u64> = std::iter::once(first)
        .chain((0..2).map(|_| spawn_for_computer(&mut scene, "HTNK").1))
        .collect();
    let computer = scene.sim().houses().order()[house];
    let computer_name = scene.sim().interner().resolve(computer).to_owned();
    let player = scene
        .sim()
        .houses()
        .order()
        .iter()
        .copied()
        .find(|id| scene.sim().houses()[id].is_human())
        .expect("the battle has a player");
    let player_name = scene.sim().interner().resolve(player).to_owned();
    let sites = free_ground(&scene, at, 6, 12, 4);
    // The goal lies on the far side, out of sight of the plant's attacker.
    let goal = free_ground(&scene, at, 14, 18, 1)
        .into_iter()
        .max_by_key(|&(x, y)| x.abs_diff(sites[0].0).max(y.abs_diff(sites[0].1)))
        .expect("a goal");
    let (plant, tank) = {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut scene.runtime;
        let rules = &resources.rules;
        let (plant, site) = sites
            .iter()
            .filter(|&&(x, y)| x.abs_diff(goal.0).max(y.abs_diff(goal.1)) >= 20)
            .find_map(|&(x, y)| {
                sim.spawn_object("GAPOWR", &computer_name, x + 1, y + 1, 0, rules)
                    .map(|plant| (plant, (x, y)))
            })
            .expect("the plant stands");
        let tank = sim
            .spawn_object("MTNK", &player_name, site.0 + 3, site.1 + 3, 0, rules)
            .or_else(|| sim.spawn_object("MTNK", &player_name, site.0, site.1 + 3, 0, rules))
            .expect("the tank stands");
        if claim {
            assert_eq!(
                sim.claim_for_test(&computer_name, DOMAIN_ALL as u8, rules),
                Status::Ok
            );
        }
        sim.resolve_type_handles(rules);
        (plant, tank)
    };
    install(
        &mut scene,
        ModuleSource::Map,
        &moving_module(house_ref(house), &defenders, goal),
    );
    assert_eq!(
        mem_i32(&scene, 0, 256),
        Status::Ok as i32,
        "the Move queues"
    );
    let strength = scene
        .sim()
        .entities()
        .health(plant)
        .map(|health| health.current())
        .expect("the plant");
    let mut orders = vec![CommandEnvelope::new(
        player,
        scene.sim().session().tick() + 1,
        Command::clicked_mission(
            tank,
            MissionType::Attack,
            crate::sim::combat::TargetKind::Entity(plant),
        ),
    )];
    let rescue = MissionId::from_known(MissionType::Rescue);
    let mut retasked = Vec::new();
    let mut lowest = strength;
    for _ in 0..300 {
        scene
            .runtime
            .advance_frame(
                &std::mem::take(&mut orders),
                crate::headless_scenario::SIM_TICK_MS,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("frame advances");
        let sim = scene.sim();
        lowest = lowest.min(
            sim.entities()
                .health(plant)
                .map_or(0, |health| health.current()),
        );
        for &id in &defenders {
            let Some(mission) = sim.entities().mission(id) else {
                continue;
            };
            // The response queues Rescue or Area Guard and targets the
            // attacker; a tank that reaches the goal idles into Area Guard
            // with no target.
            if (mission.current() == rescue
                || mission.queued() == rescue
                || sim.entities().attack_target_of(id)
                    == Some(crate::sim::combat::TargetKind::Entity(tank)))
                && !retasked.contains(&id)
            {
                retasked.push(id);
            }
        }
    }
    let sim = scene.sim();
    let lost = strength - lowest;
    // Still walking the module's Move, or idle where it ended.
    let moving = MissionId::from_known(MissionType::Move);
    let on_orders = defenders.iter().all(|&id| {
        sim.entities().get(id).is_some_and(|unit| {
            let at = (unit.position.rx(), unit.position.ry());
            let current = sim.entities().mission(id).map(|mission| mission.current());
            current == Some(moving)
                || (at.0.abs_diff(goal.0).max(at.1.abs_diff(goal.1)) <= 4
                    && sim.entities().attack_target_of(id).is_none())
        })
    });
    Some((retasked, lost, on_orders))
}

/// A computer house a module drives, every domain claimed as a bot seat's
/// are, keeps its tanks on the module's Move while the player's tank shells
/// its power plant: the native base defense response
/// (`TechnoClass::RespondToBaseAttack @ 0x00708080`) would send up to six
/// of them to Rescue or Area Guard at the attacker, as it does for the
/// unclaimed house.
#[test]
#[ignore = "slow; CI runs it"]
fn a_driven_house_keeps_its_ordered_units_when_its_base_is_attacked() {
    let Some((native, native_lost, _)) = base_defense_run(false) else {
        return;
    };
    assert!(native_lost > 0, "the player's tank shells the plant");
    assert!(!native.is_empty(), "the native AI's house responds");
    let (driven, driven_lost, on_orders) = base_defense_run(true).expect("retail data");
    assert!(driven_lost > 0, "the player's tank shells the plant");
    assert!(driven.is_empty(), "retasked: {driven:?}");
    assert!(on_orders, "the tanks keep the module's Move");
}

/// The computer's (index, its name) after `claim` of every domain, if any.
fn computer_claimed(scene: &mut HeadlessScenario, claim: bool) -> (usize, String) {
    let (computer, _) = houses(scene);
    let owner = scene.sim().houses().order()[computer];
    let name = scene.sim().interner().resolve(owner).to_owned();
    if claim {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut scene.runtime;
        assert_eq!(
            sim.claim_for_test(&name, DOMAIN_ALL as u8, &resources.rules),
            Status::Ok
        );
    }
    (computer, name)
}

/// Whether `id` holds or queues Hunt.
fn hunting(scene: &HeadlessScenario, id: u64) -> bool {
    use crate::sim::mission::{MissionId, MissionType};
    let hunt = MissionId::from_known(MissionType::Hunt);
    scene
        .sim()
        .entities()
        .mission(id)
        .is_some_and(|mission| mission.current() == hunt || mission.queued() == hunt)
}

/// The computer's Flak Track dies with three conscripts aboard: (the
/// conscripts that escaped, those sent hunting within 60 frames).
fn passenger_escape_run(claim: bool) -> Option<(usize, usize)> {
    use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
    use crate::sim::passenger::{BoardingArm, board_passenger};
    use crate::sim::world::FrameEffects;

    let mut scene = scenario_with_computer()?;
    let (_, transport, _) = spawn_for_computer(&mut scene, "HTK");
    let riders: Vec<u64> = (0..3)
        .map(|_| spawn_for_computer(&mut scene, "E2").1)
        .collect();
    let _ = computer_claimed(&mut scene, claim);
    let runtime = &mut scene.runtime;
    let rules = &runtime.resources.rules;
    for &rider in &riders {
        assert!(board_passenger(
            &mut runtime.simulation,
            rules,
            rider,
            transport,
            BoardingArm::InfantryTransport,
            Some(rules.overlay_registry()),
            &mut FrameEffects::default(),
        ));
    }
    let warhead = runtime.simulation.interner_mut_for_test().intern("Super");
    let event = EntityDamageEvent::direct_receiver(
        transport,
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
    runtime.simulation.commit_direct_damage_receiver(
        rules,
        Some(rules.overlay_registry()),
        event,
        &mut FrameEffects::default(),
    );
    let escaped: Vec<u64> = riders
        .iter()
        .copied()
        .filter(|&id| {
            scene.sim().entities().is_object_alive(id) && !scene.sim().entities().in_limbo(id)
        })
        .collect();
    let mut hunted = Vec::new();
    for _ in 0..60 {
        for &id in &escaped {
            if hunting(&scene, id) && !hunted.contains(&id) {
                hunted.push(id);
            }
        }
        scene.tick();
    }
    Some((escaped.len(), hunted.len()))
}

/// A computer house a module drives, every domain claimed as a bot seat's
/// are, keeps the conscripts that escape its destroyed Flak Track for its
/// own orders, as a player's escape: `UnitClass::ReceiveDamage`'s passenger
/// block (`0x00738143..0x0073816E`) sends the native AI's escapees hunting.
#[test]
#[ignore = "slow; CI runs it"]
fn a_driven_house_s_escaped_passengers_do_not_hunt() {
    let Some((native_escaped, native_hunted)) = passenger_escape_run(false) else {
        return;
    };
    assert_eq!(native_escaped, 3, "the conscripts escape");
    assert_eq!(native_hunted, 3, "the native AI's escapees hunt");
    let (escaped, hunted) = passenger_escape_run(true).expect("retail data");
    assert_eq!(escaped, 3, "the conscripts escape");
    assert_eq!(hunted, 0, "the driven house's escapees wait for orders");
}

/// A computer tank of a house a module drives, every domain claimed, calms
/// down from berserk (`TechnoClass::AI_Update` `0x006F9F0D..0x006F9F6E`)
/// into Guard, as a player's does; the native AI's tank hunts.
#[test]
#[ignore = "slow; CI runs it"]
fn a_driven_house_s_calmed_tank_guards() {
    use crate::sim::mission::{MissionId, MissionType};
    for (claim, calm) in [(false, MissionType::Hunt), (true, MissionType::Guard)] {
        let Some(mut scene) = scenario_with_computer() else {
            return;
        };
        let (_, tank, _) = spawn_for_computer(&mut scene, "HTNK");
        let _ = computer_claimed(&mut scene, claim);
        let berserk = scene
            .runtime
            .simulation
            .entities_mut_for_test()
            .get_mut(tank)
            .expect("the tank")
            .berserk_mut();
        berserk.set_active_for_test(true);
        berserk.set_timer_for_test(30);
        let mut frames = 0;
        while scene
            .sim()
            .entities()
            .get(tank)
            .is_some_and(|tank| tank.berserk().is_active())
            && frames < 120
        {
            scene.tick();
            frames += 1;
        }
        let mission = scene.sim().entities().mission(tank).expect("the tank");
        let given = [mission.current(), mission.queued()];
        assert!(
            given.contains(&MissionId::from_known(calm)) && (claim != hunting(&scene, tank)),
            "claim {claim}: {given:?} after {frames} frames"
        );
    }
}
