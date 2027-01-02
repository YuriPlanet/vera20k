//! Production bridge-drop/ObjectAI/C4/Unit/passenger regressions. Expected
//! flow is instruction-derived (5F4160, 5F3F11..405B, 737F80..7381BC);
//! these tests establish Rust integration, not rendered gamemd parity.

use super::{FrameEffects, LifecycleTestEvent, Simulation};
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet, terrain_rules::LandType};
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::infantry_action::DO_TREAD;
use crate::sim::world::bridge_orchestrator::blow_up_bridge_cell_fallout;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::clear_lifecycle_test_events_for_test;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::sim_state_access::rng_state;
use crate::sim::{
    command::Command,
    components::DriveCoord,
    house_state::HouseState,
    movement::{PerCellReason, ground_pose, locomotor::MovementLayer},
};
use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;

const CELL: (u16, u16) = (15, 15);
const EXTRA: &str = "[General]\nWake=DROPWAKE\nAlliedCrew=ENGINEER\nAlliedSurvivorDivisor=1\n\
    [VehicleTypes]\n0=TRANSPORT\n\
    [TRANSPORT]\nStrength=200\nSpeed=6\nPassengers=5\nSizeLimit=2\nCrewed=yes\n\
    Cost=1000\nExplosion=DROPBOOM\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
    [CombatDamage]\nC4Warhead=FORCEDC4\nSplashList=DROPSMALL,DROPLARGE\n\
    [Animations]\n0=DROPSMALL\n1=DROPLARGE\n\
    [Warheads]\n2=FORCEDC4\n\
    [FORCEDC4]\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\nInfDeath=3\n";
const ART: &str = "[DROPWAKE]\nEnd=40\n[DROPSMALL]\nEnd=40\n\
    [DROPLARGE]\nEnd=40\n[DROPBOOM]\nEnd=40\n";
const HOVER_DROWN_EXTRA: &str = "[General]\nPhobos=yes\nWake=DROPWAKE\n\
    AlliedCrew=ENGINEER\nAlliedSurvivorDivisor=1\n\
    [VehicleTypes]\n0=HOVERBOMB\n1=SPEEDHOVER\n\
    [HOVERBOMB]\nStrength=200\nSpeed=6\nSpeedType=Wheel\nMovementZone=Amphibious\n\
    HoverDrownable=no\n\
    Locomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n\
    [SPEEDHOVER]\nStrength=200\nSpeed=6\nSpeedType=Hover\nMovementZone=Amphibious\n\
    HoverDrownable=no\n\
    Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
    [CombatDamage]\nC4Warhead=FORCEDC4\nSplashList=DROPSMALL,DROPLARGE\n\
    FallingDownDamage=100%\n\
    [Animations]\n0=DROPSMALL\n1=DROPLARGE\n\
    [Warheads]\n2=FORCEDC4\n\
    [FORCEDC4]\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\nInfDeath=3\n";
const CUSTOM_EXTRA: &str = "[General]\nWake=DROPWAKE\nAlliedCrew=ENGINEER\nAlliedSurvivorDivisor=1\n\
    [VehicleTypes]\n0=TRANSPORT\n1=TESTCAR\n\
    [TESTCAR]\nStrength=200\nSpeed=6\nSize=2\nCost=1000\n\
    Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
    [TRANSPORT]\nStrength=200\nSpeed=6\nPassengers=5\nSizeLimit=2\nCrewed=yes\n\
    Cost=1000\nExplosion=DROPBOOM\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
    FallingDownDamage.AllowEMP=no\n\
    FallingDownDamage.Water=-25%\n\
    [CombatDamage]\nC4Warhead=FORCEDC4\nSplashList=DROPSMALL,DROPLARGE\n\
    FallingDownDamage=10%\nFallingDownDamage.Water=-70%\n\
    [Animations]\n0=DROPSMALL\n1=DROPLARGE\n\
    [Warheads]\n2=FORCEDC4\n\
    [FORCEDC4]\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\nInfDeath=3\n";

fn houses(sim: &mut Simulation) {
    for (name, side) in [("Americans", 0), ("Russians", 1)] {
        let owner = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(owner, side, None, true, 0, 10));
    }
}

/// Board through the shared command/mission/arrival operation; no independent
/// cargo mutation or escape implementation is introduced by this fixture.
fn boarded_transport(sim: &mut Simulation, rules: &RuleSet, kind: &str) -> (u64, u64) {
    houses(sim);
    let carrier = sim
        .spawn_object(kind, "Americans", CELL.0, CELL.1, 0, rules)
        .unwrap();
    let passenger = sim
        .spawn_object("ENGINEER", "Americans", CELL.0 - 1, CELL.1, 0, rules)
        .unwrap();
    assert!(
        sim.apply_command(
            "Americans",
            &Command::clicked_mission(
                passenger,
                crate::sim::mission::MissionType::Enter,
                crate::sim::combat::TargetKind::Entity(carrier)
            ),
            Some(rules),
        ),
        "board failed: passenger={:?} transport={:?} admitted={}",
        sim.substrate.entities.get_with_status(passenger).map(|(e, s)| (
            e.is_deployed(),
            e.position.rx(),
            e.position.ry(),
            s.in_limbo()
        )),
        sim.substrate.entities.get_with_status(carrier).map(|(e, s)| (
            e.position.rx(),
            e.position.ry(),
            s.in_limbo()
        )),
        crate::sim::passenger::can_enter_transport(
            sim.playfield_bounds(),
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.ares_tunnels,
            rules,
            passenger,
            carrier
        )
    );
    let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
    for _ in 0..240 {
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 33);
        if sim
            .substrate
            .entities
            .get(passenger)
            .unwrap()
            .passenger_role()
            .is_inside_transport()
        {
            break;
        }
    }
    assert_eq!(
        sim.substrate
            .entities
            .get(passenger)
            .unwrap()
            .passenger_role()
            .inside_transport_id(),
        Some(carrier)
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(carrier)
            .unwrap()
            .passenger_role()
            .cargo()
            .unwrap()
            .passengers(),
        [passenger],
    );
    assert!(sim.substrate.entities.in_limbo(passenger));
    (carrier, passenger)
}

/// Supplied intact-deck scene; the ordinary Mark owner relayers the transport
/// around its initial Location. Collapse below will use the real producer.
fn put_on_deck(sim: &mut Simulation, rules: &RuleSet, id: u64, water: bool) {
    sim.foot_mark_remove_for_test(id, rules, None);
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    if water {
        // A Water tile under the deck: the Recalc(-1) the landing's
        // Place_Down runs reads the cell's land back from it.
        crate::map::resolved_terrain::install_water_repair_test_catalog(terrain);
    }
    let cell = terrain.cell_mut_for_test(CELL.0, CELL.1).unwrap();
    cell.bridge_facts.raw_flags |= crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    cell.has_bridge_deck = true;
    cell.bridge_walkable = true;
    cell.bridge_deck_level = cell.level + 4;
    if water {
        cell.final_tile_index = 1;
        cell.final_sub_tile = 0;
        cell.land_type = LandType::Water.as_index();
        cell.base_land_type = cell.land_type;
    }
    let (entity, status) = sim
        .substrate
        .entities
        .get_mut_with_status_for_test(id)
        .unwrap();
    let at = ground_pose::position_world_coord(&entity.position);
    status.set_on_bridge_for_test(true);
    entity.position.set_z_for_test(4);
    entity.position.put_location(DriveCoord {
        z: BRIDGE_DECK_HEIGHT_LEPTONS,
        ..at
    });
    assert!(foot_mark_put(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        id,
        rules,
        None
    ));
    assert_eq!(
        sim.substrate.occupancy.listed_layer(CELL.0, CELL.1, id),
        Some(MovementLayer::Bridge)
    );
}

fn remove_deck(sim: &mut Simulation) {
    let cell = sim
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(CELL.0, CELL.1)
        .unwrap();
    cell.bridge_facts.raw_flags &= !crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    cell.has_bridge_deck = false;
    cell.bridge_walkable = false;
}

/// FootAI4DAB3C..4DABB1 observes DropAsBomb before the ordinary sinking and
/// crash sound edges. The new voice runs once through the production turn.
#[test]
fn a_bridge_drop_plays_voice_falling_once_through_foot_ai() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut rules = battle.rules;
    let sounds = crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=FallingVoice\n",
    ));
    rules.bind_type_sound_references(
        &IniFile::from_str("[MTNK]\nVoiceFalling=FallingVoice\n"),
        &sounds,
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
    let tank = sim
        .spawn_object("MTNK", "Americans", CELL.0, CELL.1, 0, &rules)
        .unwrap();
    put_on_deck(&mut sim, &rules, tank, false);
    remove_deck(&mut sim);
    blow_up_bridge_cell_fallout(
        &mut sim,
        &rules,
        CELL.0,
        CELL.1,
        None,
        &mut FrameEffects::default(),
    );
    for expected in [1, 0] {
        // The app consumes this retained channel between frames; observe
        // only the new turn's emissions here.
        sim.sound_events.clear_for_test();
        let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
        assert!(
            sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33)
                .frame_committed
        );
        assert_eq!(sim.sound_events.iter().filter(|event| matches!(
            event, super::SimSoundEvent::VocAt { sound_id, .. } if sound_id.name_in(&rules) == "FallingVoice"
        )).count(), expected);
        assert!(sim.substrate.entities.get(tank).unwrap().is_falling_down());
    }
}

/// `TechnoClass::AI_Update` keeps going after the landing kills a bridge
/// faller: MissionClass::AI skips the handler (`0x005B306C`), but the passive
/// scan (`0x006FA65A..0x006FA6EE`) still runs before the IsAlive test at
/// `0x006FA735`.
#[test]
fn a_tank_killed_by_its_bridge_fall_still_scans_on_that_visit() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = battle.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
    let tank = sim
        .spawn_object("MTNK", "Americans", CELL.0, CELL.1, 0, &rules)
        .unwrap();
    put_on_deck(&mut sim, &rules, tank, false);
    sim.object_custom_sounds
        .insert(tank, "TestAmbient".to_owned().into());
    remove_deck(&mut sim);
    blow_up_bridge_cell_fallout(
        &mut sim,
        &rules,
        CELL.0,
        CELL.1,
        None,
        &mut FrameEffects::default(),
    );
    for _ in 0..100 {
        let frame = sim.session.binary_frame() + 1;
        sim.session.set_binary_frame_for_test(frame);
        sim.sound_events.clear_for_test();
        sim.substrate
            .entities
            .passive_scan_mut_for_test(tank)
            .unwrap()
            .arm_timer(frame, 0);
        sim.advance_live_object_turn(tank, &rules, &mut super::techno_ai::ObjectAiCtx::default())
            .unwrap();
        if !sim.substrate.entities.is_object_alive(tank) {
            assert_eq!(
                sim.substrate
                    .entities
                    .passive_scan(tank)
                    .unwrap()
                    .last_scan_frame(),
                frame,
                "the dead faller's visit still runs the passive scan"
            );
            let owner = super::object_sound::custom_sound_owner(tank);
            assert!(
                sim.sound_events.as_slice().iter().any(|event| matches!(
                    event,
                    super::SimSoundEvent::AnimationStarted { anim_id, .. } if *anim_id == owner
                )),
                "its sound plays before the fall kills it"
            );
            return;
        }
    }
    panic!("the tank never landed");
}

fn run_drop(sim: &mut Simulation, rules: &RuleSet, carrier: u64, passenger: u64, water: bool) {
    run_drop_case(sim, rules, carrier, passenger, water, None, None, false);
}

fn run_drop_case(
    sim: &mut Simulation,
    rules: &RuleSet,
    carrier: u64,
    passenger: u64,
    water: bool,
    expected_health: Option<i32>,
    emp_remaining: Option<i32>,
    on_parachuted: bool,
) {
    let explosion_anims = rules
        .object(
            sim.interner
                .resolve(sim.substrate.entities.get(carrier).unwrap().type_ref()),
        )
        .unwrap()
        .explosion_anims
        .clone();
    put_on_deck(sim, rules, carrier, water);
    sim.substrate
        .entities
        .health_mut_for_test(carrier)
        .unwrap()
        .set_for_test(37);
    if let Some(remaining) = emp_remaining {
        sim.substrate
            .entities
            .get_mut(carrier)
            .unwrap()
            .set_emp_remaining_for_test(remaining);
    }
    let owner = sim.substrate.entities.get(carrier).unwrap().owner();
    let landing_xy =
        ground_pose::position_world_xy(&sim.substrate.entities.get(carrier).unwrap().position);
    let losses = sim.houses[&owner].stats().units_lost();
    let existing = sim.substrate.entities.keys_sorted();
    clear_lifecycle_test_events_for_test(&mut sim.lifecycle_test_events);
    remove_deck(sim);
    blow_up_bridge_cell_fallout(
        sim,
        rules,
        CELL.0,
        CELL.1,
        None,
        &mut FrameEffects::default(),
    );
    let (transport, transport_core) = sim.substrate.entities.get_with_core(carrier).unwrap();
    assert!(transport.is_falling_down() && transport.was_dropped_as_bomb());
    assert!(!transport_core.status().on_bridge());
    assert_eq!(
        transport_core.health().current(),
        37,
        "bridge callback arms fall without early damage"
    );
    assert_eq!(
        ground_pose::position_world_coord(&transport.position).z,
        BRIDGE_DECK_HEIGHT_LEPTONS
    );
    assert_eq!(
        sim.substrate
            .occupancy
            .listed_layer(CELL.0, CELL.1, carrier),
        Some(MovementLayer::Ground)
    );
    if on_parachuted {
        sim.substrate
            .entities
            .get_mut(carrier)
            .unwrap()
            .mark_on_parachuted();
    }

    let mut saw_descent = false;
    let mut anims_before_landing = Vec::new();
    for _ in 0..100 {
        let before_z = sim
            .substrate
            .entities
            .get(carrier)
            .map(|e| ground_pose::position_world_coord(&e.position).z);
        let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
        let before_anims = sim
            .substrate
            .anims
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        let tick = sim.advance_tick(&[], Some(rules), Some(&grid), None, 33);
        assert!(tick.frame_committed);
        let Some((entity, core)) = sim.substrate.entities.get_with_core(carrier) else {
            anims_before_landing = before_anims;
            break;
        };
        let z = ground_pose::position_world_coord(&entity.position).z;
        saw_descent |= before_z.is_some_and(|old| z < old);
        if !entity.is_falling_down()
            && let Some(expected) = expected_health
        {
            assert!(saw_descent, "normal ObjectAI advances the bridge fall");
            assert_eq!(core.health().current(), expected);
            assert!(
                !entity.was_dropped_as_bomb(),
                "a surviving landing clears IsABomb"
            );
            assert!(
                !entity.on_parachuted(),
                "the landing hook consumes OnParachuted"
            );
            assert!(sim.substrate.entities.in_limbo(passenger));
            return;
        }
        assert!(entity.is_falling_down());
        assert_eq!(core.health().current(), 37, "damage waits for grounding");
        assert!(sim.substrate.entities.in_limbo(passenger));
    }
    assert!(saw_descent, "normal ObjectAI advances the bridge fall");
    assert!(
        !sim.substrate.entities.contains(carrier),
        "landing's synchronous forced C4 kills carrier"
    );
    assert!(
        !sim.substrate.entities.contains(passenger),
        "bomb cargo dies without escape"
    );
    assert_eq!(sim.houses[&owner].stats().units_lost(), losses + 2);
    if !rules.phobos() {
        assert!(
            sim.substrate
                .entities
                .keys_sorted()
                .iter()
                .all(|id| existing.contains(id)),
            "arg6 suppresses vehicle crew"
        );
    }
    assert!(
        !sim.substrate
            .occupancy
            .contains_entity(CELL.0, CELL.1, carrier)
    );
    let retired = sim
        .lifecycle_test_events_for_test()
        .iter()
        .filter_map(|event| match event {
            LifecycleTestEvent::UninitAliveCleared { stable_id } => Some(*stable_id),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        retired,
        [passenger, carrier],
        "cargo UnInit precedes carrier UnInit"
    );
    let played = sim
        .substrate
        .anims
        .iter()
        .filter(|(id, _)| !anims_before_landing.contains(id))
        .map(|(_, anim)| {
            (
                sim.interner.resolve(anim.type_id()).to_owned(),
                anim.world_coord(),
                anim.draw_flags(),
                anim.z_adjust(),
            )
        })
        .collect::<Vec<_>>();
    if water {
        let expected = [
            &rules.general.wake.name,
            rules.combat_damage.splash_list.last().unwrap(),
        ];
        let splash = played
            .iter()
            .filter(|anim| {
                expected.iter().any(|name| **name == anim.0) && [anim.1.x, anim.1.y] == landing_xy
            })
            .collect::<Vec<_>>();
        assert_eq!(splash.len(), 2, "Wake and last SplashList: {played:?}");
        assert_eq!(&splash[0].0, expected[0]);
        assert_eq!(&splash[1].0, expected[1]);
        assert_eq!(splash[0].1.z, 0);
        assert_eq!(splash[1].1.z, 5);
        for anim in splash {
            assert_eq!((anim.2, anim.3), (0x600, 0));
        }
    } else {
        assert!(!played.iter().any(|anim| anim.0 == rules.general.wake.name));
        assert!(played.iter().any(|anim| explosion_anims.contains(&anim.0)));
    }
}

#[test]
fn bridge_transport_falls_then_forced_c4_kills_cargo_on_land_and_water() {
    for water in [false, true] {
        let (mut sim, mut rules, _) = super::entry_test_fixture::fixture_with_rules_and_fixed_art(
            EXTRA,
            &IniFile::from_str(ART),
        );
        for name in ["DROPWAKE", "DROPSMALL", "DROPLARGE", "DROPBOOM"] {
            rules.bind_anim_frame_count_for_test(name, 40);
        }
        let (carrier, passenger) = boarded_transport(&mut sim, &rules, "TRANSPORT");
        run_drop(&mut sim, &rules, carrier, passenger, water);
    }
}

#[test]
fn vanished_structural_deck_per_cell_arms_the_same_object_fall() {
    let (mut sim, rules, _) = super::entry_test_fixture::fixture_with_rules(EXTRA);
    houses(&mut sim);
    let id = sim
        .spawn_object("TRANSPORT", "Americans", CELL.0, CELL.1, 0, &rules)
        .unwrap();
    put_on_deck(&mut sim, &rules, id, false);
    let before = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    remove_deck(&mut sim);
    sim.per_cell_process(
        id,
        PerCellReason::Arrival,
        &rules,
        None,
        &mut FrameEffects::default(),
    )
    .unwrap();
    let (entity, core) = sim.substrate.entities.get_with_core(id).unwrap();
    let status = core.status();
    assert!(
        entity.is_falling_down() && entity.was_dropped_as_bomb(),
        "percell state: on_bridge={} marked={} z={:?} layer={:?}",
        status.on_bridge(),
        status.cell_marked(),
        entity.position.exact_z_leptons(),
        entity.locomotor.as_ref().map(|l| l.layer())
    );
    assert!(!status.on_bridge());
    assert_eq!(
        ground_pose::position_world_coord(&entity.position).z,
        BRIDGE_DECK_HEIGHT_LEPTONS
    );
    assert_eq!(core.health().current(), 200);
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        before
    );
    assert_eq!(
        sim.substrate.occupancy.listed_layer(CELL.0, CELL.1, id),
        Some(MovementLayer::Ground)
    );
}

/// The bomb byte kills cargo independently of the killing hit's force
/// flags (Unit737F80): being shot while still falling must never escape a
/// passenger merely because this ordinary hit did not use ignoreDefenses.
// The +8F passenger kill (7380AF) is in the stock Unit tail Ares replaces.
#[test]
fn a_transport_shot_mid_fall_kills_its_passenger_without_the_landing_force_flags() {
    use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
    let (mut sim, rules, _) = super::entry_test_fixture::fixture_with_rules(EXTRA);
    let (carrier, passenger) = boarded_transport(&mut sim, &rules, "TRANSPORT");
    let health_before = sim
        .substrate
        .entities
        .health(passenger)
        .unwrap()
        .current();
    put_on_deck(&mut sim, &rules, carrier, false);
    remove_deck(&mut sim);
    blow_up_bridge_cell_fallout(
        &mut sim,
        &rules,
        CELL.0,
        CELL.1,
        None,
        &mut FrameEffects::default(),
    );
    assert!(
        sim.substrate
            .entities
            .get(carrier)
            .unwrap()
            .is_falling_down()
    );
    clear_lifecycle_test_events_for_test(&mut sim.lifecycle_test_events);
    // Fixture SA has full Verses: this is a normal hit, unlike the zero-
    // Verses FORCEDC4 landing control. The byte itself selects KillPassengers.
    let warhead = sim.interner.intern("SA");
    sim.commit_direct_damage_receiver(
        &rules,
        None,
        EntityDamageEvent::direct_receiver(
            carrier,
            1000,
            0,
            RAD_NO_ATTACKER,
            None,
            warhead,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        ),
        &mut FrameEffects::default(),
    );
    let passenger_core = sim.substrate.entities.core_of(passenger).unwrap();
    let passenger_status = passenger_core.status();
    assert!(!passenger_status.is_object_alive());
    assert!(passenger_status.in_limbo(), "never Unlimboed to escape");
    assert_eq!(
        passenger_core.health().current(),
        health_before,
        "RecordKill and UnInit store no Health"
    );
    assert!(
        sim.substrate
            .entities
            .get(carrier)
            .unwrap()
            .passenger_role()
            .cargo()
            .unwrap()
            .passengers()
            .is_empty()
    );
}

#[test]
fn retail_ifv_bridge_fall_uses_retail_c4_and_water_splash_rules() {
    let Some(mut retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let wake = retail.rules.general.wake.name.clone();
    let splash = retail
        .rules
        .combat_damage
        .splash_list
        .last()
        .unwrap()
        .clone();
    retail.rules.bind_anim_frame_count_for_test(&wake, 100);
    retail.rules.bind_anim_frame_count_for_test(&splash, 100);
    let (mut sim, _, _) = super::entry_test_fixture::fixture();
    intern_rule_type_ids(&mut sim.interner, &retail.rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &retail.rules);
    let (carrier, passenger) = boarded_transport(&mut sim, &retail.rules, "FV");
    run_drop(&mut sim, &retail.rules, carrier, passenger, true);
}

/// AnimClass::SetOwnerObject424B50 / UnInit4255B0 release Object+84 when
/// the last attached Anim ends. DropAsBomb5F4160 retains that byte, which
/// ObjectAI5F3FB2 uses to choose parachute or free-fall acceleration.
#[test]
fn attached_animation_retirement_releases_a_landed_paratrooper() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut rules = battle.rules;
    // Retail ra2.mix/conquer.mix/PARACH.SHP has 140 raw frames.
    rules.bind_anim_frame_count_for_test("PARACH", 140);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
    let infantry = sim
        .spawn_object("E1", "Americans", CELL.0, CELL.1, 0, &rules)
        .unwrap();
    let landing = DriveCoord {
        z: 600,
        ..ground_pose::position_world_coord(&sim.substrate.entities.get(infantry).unwrap().position)
    };
    sim.techno_limbo_with_rules(infantry, &rules);
    crate::sim::aircraft::drop_payload::spawn_parachuted(
        &mut sim,
        &rules,
        infantry,
        landing,
        0,
        &mut FrameEffects::default(),
    )
    .unwrap();
    let canopy = sim
        .substrate
        .entities
        .get(infantry)
        .unwrap()
        .parachute_animation()
        .expect("retail canopy is bound");
    for _ in 0..512 {
        let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
        assert!(
            sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33)
                .frame_committed
        );
        if !sim
            .substrate
            .entities
            .get(infantry)
            .unwrap()
            .is_falling_down()
            && sim.anim(canopy).is_none()
        {
            break;
        }
    }
    let entity = sim.substrate.entities.get(infantry).unwrap();
    assert!(!entity.is_falling_down(), "paratrooper landed");
    assert!(sim.anim(canopy).is_none(), "canopy finished naturally");
    assert!(
        !entity.is_parachuted(),
        "last attached Anim released Object+84"
    );
    let landing_rate = entity.fall_rate();

    put_on_deck(&mut sim, &rules, infantry, false);
    remove_deck(&mut sim);
    blow_up_bridge_cell_fallout(
        &mut sim,
        &rules,
        CELL.0,
        CELL.1,
        None,
        &mut FrameEffects::default(),
    );
    let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
    sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
    let entity = sim.substrate.entities.get(infantry).unwrap();
    assert!(entity.is_falling_down());
    assert!(
        entity.fall_rate() < landing_rate,
        "bridge fall is no longer canopy-capped"
    );
}

#[test]
fn in_air_type_conversion_starts_a_phobos_free_fall() {
    let (mut sim, mut rules, _) = super::entry_test_fixture::fixture_with_rules_and_fixed_art(
        CUSTOM_EXTRA,
        &IniFile::from_str(ART),
    );
    for name in ["DROPWAKE", "DROPSMALL", "DROPLARGE", "DROPBOOM"] {
        rules.bind_anim_frame_count_for_test(name, 40);
    }
    houses(&mut sim);
    let transport = sim
        .spawn_object("TRANSPORT", "Americans", CELL.0, CELL.1, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(transport)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(100));
    let target = crate::rules::superweapon_type::DeliveryType {
        category: crate::rules::object_type::ObjectCategory::Vehicle,
        id: "TESTCAR".to_owned(),
    };
    assert!(sim.convert_techno_type(transport, &target, &rules, &mut FrameEffects::default()));
    let (entity, status) = sim.substrate.entities.get_with_status(transport).unwrap();
    assert!(entity.is_falling_down(), "Foot/Body.cpp:770");
    assert!(
        entity.on_parachuted(),
        "Foot/Body.cpp:783-784 suppresses the custom landing hit"
    );
    assert!(!status.on_bridge(), "landing cell has no deck");
}

/// Phobos tests the live locomotor, which the conversion has already bound
/// to the destination type: an airborne jumpjet turned into a ground type
/// falls, and a ground type turned into a jumpjet in the air does not.
#[test]
fn in_air_type_conversion_tests_the_destination_locomotor() {
    let extra = format!(
        "{}[TESTJET]\nStrength=200\nSpeed=6\nSize=2\nCost=1000\nJumpJet=yes\n\
         JumpjetHeight=500\nSpeedType=Hover\nMovementZone=Fly\n\
         Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n",
        CUSTOM_EXTRA.replace("1=TESTCAR\n", "1=TESTCAR\n2=TESTJET\n")
    );
    for (from, to, falls) in [
        ("TESTJET", "TESTCAR", true),
        ("TRANSPORT", "TESTJET", false),
    ] {
        let (mut sim, rules, _) = super::entry_test_fixture::fixture_with_rules_and_fixed_art(
            &extra,
            &IniFile::from_str(ART),
        );
        assert!(rules.phobos());
        houses(&mut sim);
        let unit = sim
            .spawn_object(from, "Americans", CELL.0, CELL.1, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .get_mut(unit)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(100));
        let target = crate::rules::superweapon_type::DeliveryType {
            category: crate::rules::object_type::ObjectCategory::Vehicle,
            id: to.to_owned(),
        };
        assert!(sim.convert_techno_type(unit, &target, &rules, &mut FrameEffects::default()));
        let entity = sim.substrate.entities.get(unit).unwrap();
        assert_eq!(entity.is_falling_down(), falls, "{from} -> {to}");
        assert_eq!(entity.on_parachuted(), falls, "{from} -> {to}");
    }
}

/// The landing hook is Phobos': with `Phobos=no` the custom ratios are not
/// played and the bomb dies to its whole current Health, as in gamemd.
#[test]
fn custom_falling_damage_keys_are_not_played_with_phobos_off() {
    let extra = CUSTOM_EXTRA.replacen("[General]\n", "[General]\nPhobos=no\n", 1);
    for water in [false, true] {
        let (mut sim, mut rules, _) = super::entry_test_fixture::fixture_with_rules_and_fixed_art(
            &extra,
            &IniFile::from_str(ART),
        );
        for name in ["DROPWAKE", "DROPSMALL", "DROPLARGE", "DROPBOOM"] {
            rules.bind_anim_frame_count_for_test(name, 40);
        }
        assert!(!rules.phobos(), "the switch is forced off");
        let (carrier, passenger) = boarded_transport(&mut sim, &rules, "TRANSPORT");
        run_drop(&mut sim, &rules, carrier, passenger, water);
    }
}

#[test]
fn in_air_type_conversion_to_an_impassable_cell_arms_a_bomb() {
    let (mut sim, mut rules, _) = super::entry_test_fixture::fixture_with_rules_and_fixed_art(
        CUSTOM_EXTRA,
        &IniFile::from_str(ART),
    );
    for name in ["DROPWAKE", "DROPSMALL", "DROPLARGE", "DROPBOOM"] {
        rules.bind_anim_frame_count_for_test(name, 40);
    }
    houses(&mut sim);
    let transport = sim
        .spawn_object("TRANSPORT", "Americans", CELL.0, CELL.1, 0, &rules)
        .unwrap();
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(CELL.0, CELL.1)
        .unwrap()
        .speed_costs = crate::rules::terrain_rules::SpeedCostProfile::ZERO;
    {
        let entity = sim.substrate.entities.get_mut(transport).unwrap();
        entity.position.set_exact_z_leptons_for_test(Some(100));
    }
    let target = crate::rules::superweapon_type::DeliveryType {
        category: crate::rules::object_type::ObjectCategory::Vehicle,
        id: "TESTCAR".to_owned(),
    };
    let destination = rules.object("TESTCAR").unwrap();
    assert!(
        crate::sim::movement::parachute_descent::falling_landing_cell_state(
            &sim.map,
            &sim.substrate.raw_cell_occupation,
            CELL.0,
            CELL.1,
            destination.speed_type,
            destination.movement_zone,
        )
        .blocked,
        "the zero-speed cell is impassable"
    );
    assert!(sim.convert_techno_type(transport, &target, &rules, &mut FrameEffects::default()));
    let entity = sim.substrate.entities.get(transport).unwrap();
    assert!(
        entity.is_falling_down(),
        "landing fall started; bomb={} parachuted={}",
        entity.was_dropped_as_bomb(),
        entity.on_parachuted()
    );
    assert!(
        entity.was_dropped_as_bomb(),
        "Foot/Body.cpp:774-779 grants the crash death"
    );
    assert!(
        !entity.on_parachuted(),
        "a blocked landing is a bomb, not a parachuted fall"
    );
}

/// Over a high bridge an object that turns into a ground type in the air glides
/// down onto the deck, except above the lane units cannot drive onto: there it
/// crashes, as on any impassable cell.
#[test]
fn in_air_type_conversion_over_a_bridges_outer_lane_arms_a_bomb() {
    for (flags, refuses, crashes) in [
        (0x300, true, false),
        (0x100, true, true),
        (0x100, false, false),
    ] {
        let (mut sim, mut rules, _) = super::entry_test_fixture::fixture_with_rules_and_fixed_art(
            CUSTOM_EXTRA,
            &IniFile::from_str(ART),
        );
        for name in ["DROPWAKE", "DROPSMALL", "DROPLARGE", "DROPBOOM"] {
            rules.bind_anim_frame_count_for_test(name, 40);
        }
        houses(&mut sim);
        let transport = sim
            .spawn_object("TRANSPORT", "Americans", CELL.0, CELL.1, 0, &rules)
            .unwrap();
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        terrain.bind_deck_edge_rule(refuses);
        let cell = terrain.cell_mut_for_test(CELL.0, CELL.1).unwrap();
        cell.bridge_facts.raw_flags = flags;
        cell.has_bridge_deck = true;
        cell.bridge_walkable = true;
        cell.bridge_deck_level = cell.level + 4;
        let entity = sim.substrate.entities.get_mut(transport).unwrap();
        entity.position.set_exact_z_leptons_for_test(Some(900));
        let target = crate::rules::superweapon_type::DeliveryType {
            category: crate::rules::object_type::ObjectCategory::Vehicle,
            id: "TESTCAR".to_owned(),
        };
        assert!(sim.convert_techno_type(transport, &target, &rules, &mut FrameEffects::default()));
        let entity = sim.substrate.entities.get(transport).unwrap();
        assert!(entity.is_falling_down(), "{flags:#x} {refuses}");
        let fall = (entity.was_dropped_as_bomb(), entity.on_parachuted());
        assert_eq!(fall, (crashes, !crashes), "{flags:#x} {refuses}");
        // A frame binds the rule from the Phobos switch again.
        if !refuses {
            continue;
        }
        for _ in 0..200 {
            let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
            let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
        }
        let landed = sim.substrate.entities.get(transport);
        assert_eq!(landed.is_none(), crashes, "{flags:#x}");
        assert!(landed.is_none_or(|entity| !entity.is_falling_down()));
    }
}

/// Phobos `HoverShutdown` is set only by the Hover locomotor's shutdown
/// (`0x514C07`), and `HoverDrownable` tests that flag rather than a matching
/// `SpeedType`. A Hover locomotor with `SpeedType=Wheel` still takes the
/// custom branch and survives `HoverDrownable=no`; a Drive unit configured
/// with `SpeedType=Hover` keeps the ordinary falling-damage landing.
#[test]
fn hover_drownable_follows_the_hover_locomotor_not_speed_type() {
    for (kind, survives) in [("HOVERBOMB", true), ("SPEEDHOVER", false)] {
        let (mut sim, mut rules, registry) =
            super::entry_test_fixture::fixture_with_rules_and_fixed_art(
                HOVER_DROWN_EXTRA,
                &IniFile::from_str(ART),
            );
        for name in ["DROPWAKE", "DROPSMALL", "DROPLARGE", "DROPBOOM"] {
            rules.bind_anim_frame_count_for_test(name, 40);
        }
        houses(&mut sim);
        crate::map::resolved_terrain::install_water_repair_test_catalog(
            sim.map.resolved_terrain.as_mut().unwrap(),
        );
        let id = sim
            .spawn_object(kind, "Americans", CELL.0, CELL.1, 0, &rules)
            .unwrap();
        let cell = sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(CELL.0, CELL.1)
            .unwrap();
        cell.final_tile_index = 1;
        cell.final_sub_tile = 0;
        cell.land_type = LandType::Water.as_index();
        cell.base_land_type = cell.land_type;
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .set_powered_for_test(false);
        assert!(!rules.hover_drownable_for(rules.object(kind).unwrap()));
        let expected_kind = if kind == "HOVERBOMB" {
            crate::rules::locomotor_type::LocomotorKind::Hover
        } else {
            crate::rules::locomotor_type::LocomotorKind::Drive
        };
        assert_eq!(entity.locomotor.as_ref().unwrap().active_kind(), expected_kind);
        entity.position.set_exact_z_leptons_for_test(Some(0));
        entity.set_fall_rate_for_test(0);
        entity.begin_bomb_fall();
        sim.object_ai_fall(id, &rules, Some(&registry), &mut FrameEffects::default())
            .unwrap();
        if survives {
            let (entity, core) = sim
                .substrate
                .entities
                .get_with_core(id)
                .expect("Hover locomotor with HoverDrownable=no survives shutdown");
            assert_eq!(core.health().current(), 200);
            assert!(!entity.was_dropped_as_bomb());
        } else {
            let dead = sim
                .substrate
                .entities
                .get_with_core(id)
                .is_none_or(|(_, core)| core.health().current() == 0);
            assert!(
                dead,
                "a non-Hover locomotor with SpeedType=Hover takes falling damage"
            );
        }
    }
}

#[test]
fn custom_falling_damage_uses_strength_on_land_and_the_water_ratio() {
    for (water, expected_health) in [(false, 18), (true, 28)] {
        let (mut sim, mut rules, _) = super::entry_test_fixture::fixture_with_rules_and_fixed_art(
            CUSTOM_EXTRA,
            &IniFile::from_str(ART),
        );
        for name in ["DROPWAKE", "DROPSMALL", "DROPLARGE", "DROPBOOM"] {
            rules.bind_anim_frame_count_for_test(name, 40);
        }
        assert!(rules.phobos(), "the custom keys open the Phobos switch");
        assert_eq!(rules.object("TRANSPORT").unwrap().strength, 200);
        let (carrier, passenger) = boarded_transport(&mut sim, &rules, "TRANSPORT");
        run_drop_case(
            &mut sim,
            &rules,
            carrier,
            passenger,
            water,
            Some(expected_health),
            None,
            false,
        );
    }
}

#[test]
fn surviving_infantry_landing_clears_should_deploy() {
    let (mut sim, mut rules, _) = super::entry_test_fixture::fixture_with_rules_and_fixed_art(
        CUSTOM_EXTRA,
        &IniFile::from_str(ART),
    );
    for name in ["DROPWAKE", "DROPSMALL", "DROPLARGE", "DROPBOOM"] {
        rules.bind_anim_frame_count_for_test(name, 40);
    }
    houses(&mut sim);
    let infantry = sim
        .spawn_object("ENGINEER", "Americans", CELL.0, CELL.1, 0, &rules)
        .unwrap();
    put_on_deck(&mut sim, &rules, infantry, false);
    {
        let (entity, health) = sim.substrate.entities.get_mut_with_health(infantry).unwrap();
        health.set_for_test(37);
        entity.mission_leaf.set_infantry_pending_deploy(42);
        entity
            .mission_leaf
            .set_infantry_doing_verified(DO_TREAD)
            .unwrap();
    }
    remove_deck(&mut sim);
    blow_up_bridge_cell_fallout(
        &mut sim,
        &rules,
        CELL.0,
        CELL.1,
        None,
        &mut FrameEffects::default(),
    );
    assert!(
        sim.substrate
            .entities
            .get(infantry)
            .unwrap()
            .is_falling_down()
    );
    for _ in 0..100 {
        let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
        assert!(
            sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33)
                .frame_committed
        );
        let (entity, core) = sim.substrate.entities.get_with_core(infantry).unwrap();
        if !entity.is_falling_down() {
            assert_eq!(core.health().current(), 30);
            assert!(!entity.was_dropped_as_bomb());
            assert!(!entity.on_parachuted());
            assert_eq!(
                entity.mission_leaf.as_infantry().unwrap().pending_deploy(),
                0,
                "Phobos clears ShouldDeploy before playing Ready"
            );
            return;
        }
    }
    panic!("the infantry never landed");
}

#[test]
fn custom_falling_damage_skips_the_hit_for_an_on_parachuted_landing() {
    let (mut sim, mut rules, _) = super::entry_test_fixture::fixture_with_rules_and_fixed_art(
        CUSTOM_EXTRA,
        &IniFile::from_str(ART),
    );
    for name in ["DROPWAKE", "DROPSMALL", "DROPLARGE", "DROPBOOM"] {
        rules.bind_anim_frame_count_for_test(name, 40);
    }
    let (carrier, passenger) = boarded_transport(&mut sim, &rules, "TRANSPORT");
    run_drop_case(
        &mut sim,
        &rules,
        carrier,
        passenger,
        false,
        Some(37),
        None,
        true,
    );
}

#[test]
fn custom_falling_damage_zero_ratio_survives_without_a_hit() {
    let zero = CUSTOM_EXTRA
        .replace("FallingDownDamage=10%", "FallingDownDamage=0")
        .replace("FallingDownDamage.Water=-70%", "FallingDownDamage.Water=0")
        .replace("FallingDownDamage.AllowEMP=no", "")
        .replace("FallingDownDamage.Water=-25%", "");
    let (mut sim, mut rules, _) =
        super::entry_test_fixture::fixture_with_rules_and_fixed_art(&zero, &IniFile::from_str(ART));
    for name in ["DROPWAKE", "DROPSMALL", "DROPLARGE", "DROPBOOM"] {
        rules.bind_anim_frame_count_for_test(name, 40);
    }
    let (carrier, passenger) = boarded_transport(&mut sim, &rules, "TRANSPORT");
    for water in [false, true] {
        run_drop_case(
            &mut sim,
            &rules,
            carrier,
            passenger,
            water,
            Some(37),
            None,
            false,
        );
    }
}

#[test]
fn custom_falling_damage_type_land_ratio_overrides_the_global_one() {
    let type_land = CUSTOM_EXTRA
        .replace("FallingDownDamage.AllowEMP=no", "FallingDownDamage=-50%")
        .replace("FallingDownDamage.Water=-70%", "")
        .replace("FallingDownDamage.Water=-25%", "");
    let (mut sim, mut rules, _) = super::entry_test_fixture::fixture_with_rules_and_fixed_art(
        &type_land,
        &IniFile::from_str(ART),
    );
    for name in ["DROPWAKE", "DROPSMALL", "DROPLARGE", "DROPBOOM"] {
        rules.bind_anim_frame_count_for_test(name, 40);
    }
    let (carrier, passenger) = boarded_transport(&mut sim, &rules, "TRANSPORT");
    for water in [false, true] {
        // Type Land=-50% overrides the global Land=10% on land and in water
        // because the global Water key is absent and the type Water key is
        // absent; both arms fall back to the type Land ratio.
        run_drop_case(
            &mut sim,
            &rules,
            carrier,
            passenger,
            water,
            Some(19),
            None,
            false,
        );
    }
}

#[test]
fn custom_falling_damage_absolute_ratio_kills_the_fall() {
    let absolute = CUSTOM_EXTRA
        .replace("FallingDownDamage=10%", "FallingDownDamage=250")
        .replace("FallingDownDamage.Water=-70%", "")
        .replace("FallingDownDamage.AllowEMP=no", "")
        .replace("FallingDownDamage.Water=-25%", "");
    let (mut sim, mut rules, _) = super::entry_test_fixture::fixture_with_rules_and_fixed_art(
        &absolute,
        &IniFile::from_str(ART),
    );
    for name in ["DROPWAKE", "DROPSMALL", "DROPLARGE", "DROPBOOM"] {
        rules.bind_anim_frame_count_for_test(name, 40);
    }
    let (carrier, passenger) = boarded_transport(&mut sim, &rules, "TRANSPORT");
    run_drop_case(
        &mut sim, &rules, carrier, passenger, false, None, None, false,
    );
}

#[test]
fn custom_falling_damage_allow_emp_no_keeps_the_stock_death() {
    let (mut sim, mut rules, _) = super::entry_test_fixture::fixture_with_rules_and_fixed_art(
        CUSTOM_EXTRA,
        &IniFile::from_str(ART),
    );
    for name in ["DROPWAKE", "DROPSMALL", "DROPLARGE", "DROPBOOM"] {
        rules.bind_anim_frame_count_for_test(name, 40);
    }
    let (carrier, passenger) = boarded_transport(&mut sim, &rules, "TRANSPORT");
    run_drop_case(
        &mut sim,
        &rules,
        carrier,
        passenger,
        false,
        None,
        Some(1000),
        false,
    );
}
