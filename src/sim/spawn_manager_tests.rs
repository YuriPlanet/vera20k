//! Unit tests for the `Spawns=` pool (GSI-05.08 gap 1).
//!
//! Coverage is scoped to the mechanism this slice landed: pool construction,
//! the update-timer gate (negative half only), the `Spawner=yes` fire
//! hand-off, the missile launch path (stationary gate, kamikaze window, flight
//! speed), the impact damage, Ares' own Detach_All leaving the docked missile,
//! and the aircraft dock (`ComingHome` → `Reloading` → `ReadyDocked`). No test
//! here runs `Kill_All_Spawns`.
//!
//! The manager's own bodies are compared step by step with the original in
//! `spawn_manager::oracle_tests`; these tests reach them through production.

#![cfg(test)]

use std::collections::BTreeMap;

use crate::map::resolved_terrain::ResolvedTerrainCell;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::spawn_manager::{
    SpawnManagerMode, SpawnSlotState, phobos_powered_kill_spawns, spawn_manager_ai,
};
use crate::sim::terrain_object::TerrainObjectState;
use crate::sim::timer::CdTimer;
use crate::sim::world::map_cell_in_bounds;
use crate::sim::world::{FrameEffects, ObjectAiCtx, Simulation};
use crate::util::fixed_math::SimFixed;

/// A V3 Launcher (missile pool of 1), a Dreadnought (missile pool of 2), an
/// Aircraft Carrier (aircraft pool of 3), and stationary/mobile targets.
///
/// Values mirror the stock `rulesmd.ini` sections named in the survey:
/// `[V3]` L7740, `[DRED]` L8125, `[CARRIER]` L7255.
fn make_spawner_rules() -> RuleSet {
    make_spawner_rules_with_hornet_strength(75)
}

fn make_spawner_rules_with_hornet_strength(strength: i32) -> RuleSet {
    let text = spawner_rules_text().replace(
        "[HORNET]\nName=Hornet\nStrength=75",
        &format!("[HORNET]\nName=Hornet\nStrength={strength}"),
    );
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&text))
        .expect("spawner rules should parse")
}

pub(super) fn spawner_rules_text() -> &'static str {
    "\
[General]
BuildSpeed=0.75
MultipleFactory=0.7
LowPowerPenaltyModifier=1.25
MinLowPowerProductionSpeed=0.4
MaxLowPowerProductionSpeed=0.85
V3RocketPauseFrames=0
V3RocketTiltFrames=60
V3RocketPitchInitial=0.21
V3RocketPitchFinal=0.5
V3RocketTurnRate=0.05
V3RocketRaiseRate=1
V3RocketAcceleration=0.4
V3RocketAltitude=768
V3RocketDamage=200
V3RocketEliteDamage=400
V3RocketBodyLength=256
V3RocketLazyCurve=yes
V3RocketType=V3ROCKET
DMislPauseFrames=20
DMislTiltFrames=60
DMislPitchInitial=0
DMislPitchFinal=0.5
DMislTurnRate=0.08
DMislRaiseRate=1
DMislAcceleration=0.8
DMislAltitude=768
DMislDamage=300
DMislEliteDamage=600
DMislBodyLength=128
DMislLazyCurve=no
DMislType=DMISL
CMislType=CMISL

[CombatDamage]
V3Warhead=V3WH
V3EliteWarhead=V3EWH
DMislWarhead=DMISLWH
DMislEliteWarhead=DMISLEWH
CMislWarhead=CMISLWH
CMislEliteWarhead=CMISLEWH

[InfantryTypes]

[VehicleTypes]
0=V3
1=DRED
2=CARRIER
3=MOBILE

[AircraftTypes]
0=V3ROCKET
1=DMISL
2=HORNET

[BuildingTypes]
0=TARGET
1=FRAGILE

[Warheads]
0=Special
1=V3WH
2=V3EWH
3=DMISLWH
4=DMISLEWH
5=CMISLWH
6=CMISLEWH

[V3]
Name=V3 Launcher
Cost=800
Strength=150
Armor=light
Speed=4
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
Sight=20
Primary=V3Launcher
Spawns=V3ROCKET
SpawnsNumber=1
SpawnRegenRate=400
SpawnReloadRate=0
NoSpawnAlt=yes

[DRED]
Name=Dreadnought
Cost=2000
Strength=800
Armor=heavy
Speed=5
Sight=20
Primary=DredLauncher
Spawns=DMISL
SpawnsNumber=2
SpawnRegenRate=80
SpawnReloadRate=0

[CARRIER]
Name=Aircraft Carrier
Cost=2000
Strength=800
Armor=heavy
Speed=5
Sight=20
Primary=HornetLauncher
Spawns=HORNET
SpawnsNumber=3
SpawnRegenRate=600
SpawnReloadRate=150

[MOBILE]
Name=Mobile Target
Strength=500
Armor=heavy
Speed=5

[V3ROCKET]
Name=V3 Rocket
Strength=50
Armor=special_2
Speed=15
Locomotor={B7B49766-E576-11d3-9BD9-00104B972FE8}
MovementZone=Fly
Spawned=yes
MissileSpawn=yes
Ammo=1

[DMISL]
Name=Dread Missile
Strength=50
Armor=special_2
Speed=18
Locomotor={B7B49766-E576-11d3-9BD9-00104B972FE8}
MovementZone=Fly
Spawned=yes
MissileSpawn=yes
Ammo=1

[HORNET]
Name=Hornet
Strength=75
Armor=light
Speed=12
Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}
MovementZone=Fly
Spawned=yes
Primary=HornetBomb
Ammo=1

[TARGET]
Name=Target
Strength=1000
Armor=heavy
Foundation=1x1

[FRAGILE]
Name=Fragile Target
Strength=50
Armor=heavy
Foundation=1x1

[V3Launcher]
Damage=1
ROF=150
Range=18
MinimumRange=5
Spawner=yes
Projectile=InvisibleHigh
Speed=10
Warhead=Special

[DredLauncher]
Damage=50
ROF=50
Range=25
Spawner=yes
Projectile=InvisibleHigh
Speed=15
Warhead=Special

[HornetLauncher]
Damage=1
ROF=150
Range=25
Spawner=yes
Projectile=Invisible
Speed=10
Warhead=Special

[HornetBomb]
Damage=60
ROF=50
Range=4
Projectile=Invisible
Speed=20
Warhead=Special

[Special]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%

[V3WH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
CellSpread=1.5

[V3EWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
CellSpread=1.5

[DMISLWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
CellSpread=1.5

[DMISLEWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
CellSpread=1.5

[CMISLWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%

[CMISLEWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
"
}

/// The stock fixture stays Phobos-off so the other spawner tests keep their
/// baseline. Phobos tests opt in explicitly instead of one fixture key
/// switching the whole module on.
fn phobos_spawner_rules_text() -> String {
    spawner_rules_text().replace("[General]\n", "[General]\nPhobos=yes\n")
}

fn phobos_spawner_rules() -> RuleSet {
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        &phobos_spawner_rules_text(),
    ))
    .expect("Phobos spawner rules should parse")
}

fn powered_kill_spawns_rules_text() -> String {
    phobos_spawner_rules_text()
        .replace(
            "[BuildingTypes]\n0=TARGET\n1=FRAGILE\n",
            "[BuildingTypes]\n0=TARGET\n1=FRAGILE\n2=PAD\n",
        )
        .replace(
            "[V3ROCKET]\n",
            "[PAD]\nName=Powered Pad\nStrength=1000\nArmor=heavy\nFoundation=2x2\n\
             Power=-100\nPowered=yes\nPowered.KillSpawns=yes\nSpawns=HORNET\n\
             SpawnsNumber=2\nSpawnRegenRate=600\nSpawnReloadRate=150\n\n[V3ROCKET]\n",
        )
}

fn powered_kill_spawns_rules() -> RuleSet {
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        &powered_kill_spawns_rules_text(),
    ))
    .expect("powered kill spawns rules should parse")
}

fn flat_terrain_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
        base_speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
        ..crate::map::resolved_terrain::test_tiberium_cell(rx, ry)
    }
}

fn flat_sim() -> Simulation {
    const WIDTH: u16 = 40;
    const HEIGHT: u16 = 32;
    let mut sim = Simulation::new();
    sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
        base: 0,
        off_fc: -40,
        off_100: -1,
        off_104: 80,
        off_108: 41,
    }));
    sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_grid(
        WIDTH,
        HEIGHT,
        flat_terrain_cell,
    ));
    sim.set_playfield_size_height_for_test(Some(HEIGHT.into()));
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim
}

/// [`flat_sim`] with a map `Size=` whose `In_Bounds` diamond (`0x00568300`)
/// holds the V3 tests' cells, as a missile's flight steps require.
fn missile_sim() -> Simulation {
    let mut sim = flat_sim();
    sim.playfield_bounds_mut_for_test().as_mut().unwrap().base = 15;
    sim.set_playfield_size_height_for_test(Some(15));
    sim
}

fn move_target_to_x_distance(sim: &mut Simulation, target_id: u64, distance_leptons: i32) {
    const OWNER_WORLD_X: i32 = 10 * 256 + 128;
    let world_x = OWNER_WORLD_X + distance_leptons;
    let target = sim
        .substrate
        .entities
        .get_mut(target_id)
        .expect("target remains live before manager update");
    target
        .position
        .set_rx_for_test(world_x.div_euclid(256) as u16);
    target.position.set_ry_for_test(10);
    target
        .position
        .set_sub_x_for_test(SimFixed::from_num(world_x.rem_euclid(256)));
    target.position.set_sub_y_for_test(SimFixed::from_num(128));
}

#[test]
fn hornet_launcher_maximum_matches_native_distance_ties() {
    let rules = make_spawner_rules();
    // SpawnManager6B7B43 -> Unit+3AC/6F7780 -> CanFireAt6F77B0 ->
    // InRange6F7220. Its approximate distance accepts 6401 at Range6400;
    // the three original numeric controls bound this shared caller check.
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fv_cell_attack/range_ties.json",
    ))
    .unwrap();
    let rows: Vec<_> = native["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["input"]["range"] == 6400)
        .collect();
    assert_eq!(rows.len(), 3);
    for row in rows {
        let distance = (row["input"]["target_xyz"][0].as_i64().unwrap()
            - row["input"]["source_xyz"][0].as_i64().unwrap()) as i32;
        let accepted = row["result"] == 1;
        let expected_mode = if accepted {
            SpawnManagerMode::Launching
        } else {
            SpawnManagerMode::Idle
        };
        let mut sim = flat_sim();
        let carrier = sim
            .spawn_object("CARRIER", "Americans", 10, 10, 0, &rules)
            .expect("spawn carrier");
        let target = sim
            .spawn_object("MOBILE", "Yuri", 20, 10, 0, &rules)
            .expect("spawn initially legal mobile target");
        sim.substrate
            .update_spawn_manager(carrier, |manager| {
                manager.set_target(Some(TargetKind::Entity(target)));
                manager.set_update_timer_for_test(CdTimer::default());
            })
            .expect("carrier manager");

        move_target_to_x_distance(&mut sim, target, distance);
        spawn_manager_ai(
            &mut sim,
            &rules,
            carrier,
            &mut crate::sim::world::FrameEffects::default(),
        );

        let manager = sim
            .substrate
            .spawn_manager(carrier)
            .expect("carrier manager after update");
        assert_eq!(manager.mode(), expected_mode, "distance {distance}");
        let expected_target = accepted.then_some(TargetKind::Entity(target));
        assert_eq!(
            manager.current_target(),
            expected_target,
            "distance {distance}"
        );
        assert_eq!(manager.queued_target(), None, "distance {distance}");
    }
}

/// The launch is the child's Unlimbo (`0x006B7505`) with no `0x00A8E7AC`
/// raised, so Object's class query (`0x005F4F1B`) asks the missile's
/// AircraftClass::Can_Enter_Cell (`0x004196B0`) at its launch Cell. In game
/// mode 0 the current house's aircraft is refused a Cell its house has not
/// mapped; the mission-only latch that would admit it (`+0x3D4`) is set only
/// by a placed Unlimbo, so a first launch is asked. The original ignores the
/// answer: a refused missile stays in limbo where it was, and later passes
/// leave it there.
#[test]
fn a_launch_asks_the_missiles_aircraft_entry_query() {
    use crate::sim::movement::ground_pose::position_world_coord;
    let rules = make_spawner_rules();
    // The Russians have mapped the Cells `mapped` names. Returns whether the
    // missile is in limbo, whether it kept its old Location, and its Cell.
    let launch = |mapped: &dyn Fn((u16, u16)) -> bool| {
        let mut sim = flat_sim();
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false),
        );
        let v3 = sim
            .spawn_object("V3", "Russians", 10, 10, 0, &rules)
            .expect("spawn V3");
        let target = sim
            .spawn_object("TARGET", "Yuri", 20, 20, 0, &rules)
            .expect("spawn TARGET");
        let child_id = sim
            .substrate
            .spawn_manager(v3)
            .and_then(|m| m.slots()[0].spawn())
            .expect("child");
        // The fog takes its size after the spawns. The Russians' plane is
        // replaced by one that has mapped exactly the named Cells.
        sim.fog.set_width_for_test(40);
        sim.fog.set_height_for_test(32);
        let owner = sim.interner.get("Russians").unwrap();
        let mut view = crate::sim::vision::OwnerVisibility::new(40, 32);
        for (x, y) in (0..32u16).flat_map(|y| (0..40u16).map(move |x| (x, y))) {
            if mapped((x, y)) {
                view.mark_visible(x, y);
            }
        }
        sim.fog.by_owner_mut_for_test().insert(owner, view);
        let child = sim.substrate.entities.get_mut(child_id).unwrap();
        child
            .seldom
            .discovery
            .set_owned_by_current_house_for_test(true);
        assert!(!child.is_mission_only());
        let before = position_world_coord(&child.position);
        sim.substrate.update_spawn_manager(v3, |manager| {
            manager.set_target(Some(TargetKind::Entity(target)));
        });
        // Idle -> Launching, the slot's launch, then two passes with the
        // missile where the launch left it.
        for _ in 0..4 {
            sim.substrate.update_spawn_manager(v3, |manager| {
                manager.set_update_timer_for_test(CdTimer::default());
            });
            spawn_manager_ai(
                &mut sim,
                &rules,
                v3,
                &mut crate::sim::world::FrameEffects::default(),
            );
        }
        let (child, child_status) = sim
            .substrate
            .entities
            .get_with_status(child_id)
            .expect("child alive");
        (
            child_status.in_limbo(),
            position_world_coord(&child.position) == before,
            (child.position.rx(), child.position.ry()),
        )
    };
    // Mapped everywhere, the missile leaves at its launch Cell.
    let (in_limbo, kept, launch_cell) = launch(&|_| true);
    assert_eq!(
        (in_limbo, kept),
        (false, false),
        "admitted: out at its launch point"
    );
    // The query reads that Cell: mapped alone, it admits the missile there...
    assert_eq!(
        launch(&|cell| cell == launch_cell),
        (false, false, launch_cell)
    );
    // ...and unmapped alone, it refuses it.
    let (in_limbo, kept, _) = launch(&|cell| cell != launch_cell);
    assert_eq!(
        (in_limbo, kept),
        (true, true),
        "refused: in limbo where it was"
    );
}

#[test]
fn spawn_manager_state_contributes_to_the_state_hash() {
    // The hash folds the pool only when present, so prove the presence and the
    // slot machine both move the hash — otherwise slot/timer divergence would
    // go uncaught in lockstep.
    let rules = make_spawner_rules();

    let mut a = Simulation::new();
    let v3_a = a
        .spawn_object("V3", "Soviet", 10, 10, 0, &rules)
        .expect("spawn V3");
    let mut b = Simulation::new();
    let v3_b = b
        .spawn_object("V3", "Soviet", 10, 10, 0, &rules)
        .expect("spawn V3");
    assert_eq!(
        a.state_hash(),
        b.state_hash(),
        "identical worlds must hash identically"
    );

    b.substrate.update_spawn_manager(v3_b, |manager| {
        manager.slots_mut_for_test()[0].set_state_for_test(SpawnSlotState::InFlight);
    });
    assert_ne!(
        a.state_hash(),
        b.state_hash(),
        "a slot-state divergence must show up in the state hash"
    );

    a.substrate.remove_spawn_manager(v3_a);
    b.substrate.remove_spawn_manager(v3_b);
    assert_eq!(
        a.state_hash(),
        b.state_hash(),
        "removing the pool from both sides converges again"
    );
}

/// The climb accelerates CurrentSpeed up to the type's `Speed=` in leptons a
/// frame (`0x0066291F..0x00662954`): V3ROCKET Speed=15 caps at 15*256/100.
#[test]
fn missile_flight_speed_uses_the_ra2_conversion() {
    let rules = make_spawner_rules();
    let mut sim = flat_sim();
    let v3 = sim
        .spawn_object("V3", "Russians", 10, 10, 0, &rules)
        .expect("spawn V3");
    let target = sim
        .spawn_object("TARGET", "Yuri", 20, 20, 0, &rules)
        .expect("spawn TARGET");
    let child_id = sim
        .substrate
        .spawn_manager(v3)
        .and_then(|m| m.slots()[0].spawn())
        .expect("child");

    for _ in 0..2 {
        sim.substrate.update_spawn_manager(v3, |manager| {
            manager.set_target(Some(TargetKind::Entity(target)));
            manager.set_update_timer_for_test(CdTimer::default());
        });
        spawn_manager_ai(
            &mut sim,
            &rules,
            v3,
            &mut crate::sim::world::FrameEffects::default(),
        );
    }

    let speed = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(child_id)
            .and_then(|c| c.locomotor.as_ref())
            .and_then(|locomotor| locomotor.rocket_runtime())
            .map(|rocket| rocket.current_speed_for_test())
            .expect("rocket")
    };
    let mut fastest: f64 = 0.0;
    for _ in 0..240 {
        let session = &mut sim.session;
        session.set_binary_frame_for_test(session.binary_frame() + 1);
        sim.process_rocket(
            child_id,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        fastest = fastest.max(speed(&sim));
    }
    assert_eq!(
        fastest,
        f64::from(crate::util::fixed_math::ra2_speed_to_leptons_per_frame(15))
    );
    assert_eq!(fastest, 38.0);
}

#[test]
fn reload_due_restores_actual_and_estimated_health_from_child_type() {
    for strength in [75, 100_000, -7, 0, i32::MAX, i32::MIN] {
        let rules = make_spawner_rules_with_hornet_strength(strength);
        let mut sim = flat_sim();
        let carrier = sim
            .spawn_object("CARRIER", "Americans", 10, 10, 0, &rules)
            .expect("spawn carrier and docked wing");
        let child = sim
            .substrate
            .update_spawn_manager(carrier, |manager| {
                let child = manager.slots()[0].spawn().unwrap();
                manager.slots_mut_for_test()[0].set_state_for_test(SpawnSlotState::Reloading);
                manager.slots_mut_for_test()[0].set_timer_for_test(CdTimer::default());
                manager.set_update_timer_for_test(CdTimer::default());
                child
            })
            .unwrap();
        sim.substrate
            .entities
            .health_mut_for_test(child)
            .unwrap()
            .set_for_test(1);
        *sim.substrate
            .entities
            .estimated_health_mut_for_test(child)
            .unwrap() = crate::sim::estimated_health::EstimatedHealth::from_raw(-123);
        let strength = rules.object("HORNET").unwrap().strength;

        spawn_manager_ai(
            &mut sim,
            &rules,
            carrier,
            &mut crate::sim::world::FrameEffects::default(),
        );

        assert_eq!(
            sim.substrate.entities.health(child).unwrap().current(),
            strength
        );
        assert_eq!(
            sim.substrate
                .entities
                .estimated_health(child)
                .unwrap()
                .get(),
            strength
        );
        let manager = sim.substrate.spawn_manager(carrier).unwrap();
        assert_eq!(manager.slots()[0].state(), SpawnSlotState::ReadyDocked);
    }
}

/// Every Hornet's `HornetBomb` frames from a 600-frame Carrier sortie
/// through `advance_tick`, and the wing.
struct StrafingSortie {
    sim: Simulation,
    wing: Vec<u64>,
    bombs: BTreeMap<u64, Vec<u32>>,
}

/// A Carrier at (20, 20) on open ground and a building it can reach at
/// (34, 20), on a map its aircraft can fly over.
fn carrier_scene(text: &str) -> (Simulation, RuleSet, u64, u64) {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(text))
        .expect("carrier rules");
    let mut sim = Simulation::new();
    // The sortie needs a real Size diamond as well as its LocalSize. The
    // shared flat fixture's Size width0 admits no cell at native568300 once
    // a height is supplied; mission-only cruising Hornets can then leave.
    sim.session.set_map_width_for_test(65);
    sim.session.set_map_height_for_test(65);
    sim.install_resolved_terrain_for_new_map(crate::map::resolved_terrain::test_flat_ground_grid(
        65,
    ));
    sim.install_playfield_from_map_header(&crate::map::map_file::MapHeader {
        theater: "TEMPERATE".into(),
        fill: "Clear".into(),
        level: 0,
        width: 32,
        height: 32,
        local_left: 2,
        local_top: 2,
        local_width: 28,
        local_height: 24,
    });
    assert!(sim.rebuild_dynamic_navigation(&rules));
    for cell in [(20, 20), (34, 20)] {
        assert!(
            map_cell_in_bounds(sim.playfield_bounds(), sim.playfield_size_height(), cell),
            "sortie start {cell:?}"
        );
        assert!(crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(cell.0), i32::from(cell.1)),
            sim.playfield_bounds(),
            sim.map.resolved_terrain.as_ref(),
        ));
    }
    let carrier = sim
        .spawn_object("CARRIER", "Americans", 20, 20, 0, &rules)
        .expect("spawn CARRIER");
    let target = sim
        .spawn_object("TARGET", "Yuri", 34, 20, 0, &rules)
        .expect("spawn TARGET");
    (sim, rules, carrier, target)
}

/// The sortie with strafing Hornets: `HornetBomb` fires a `NormalBomb` (ROT 1,
/// not Inviso), ROF 3. `hornet_keys` extends the fixture's HORNET section. The
/// wing's target is handed to the manager as the Carrier's spawner shot does
/// (`SpawnManagerClass::SetTarget`).
fn strafing_carrier_sortie(hornet_keys: &str) -> StrafingSortie {
    let text = spawner_rules_text()
        .replace(
            "[HORNET]
Name=Hornet
",
            &format!(
                "[HORNET]
Name=Hornet
{hornet_keys}"
            ),
        )
        .replace(
            "[HornetBomb]
Damage=60
ROF=50
Range=4
Projectile=Invisible",
            "[HornetBomb]
Damage=60
ROF=3
Range=5
Projectile=NormalBomb",
        )
        .replace(
            "[Special]",
            "[NormalBomb]
ROT=1
AG=yes

[Special]",
        )
        .replace(
            "[General]
",
            "[General]
CurleyShuffle=yes
",
        );
    let (mut sim, rules, carrier, target) = carrier_scene(&text);
    let wing: Vec<u64> = sim
        .substrate
        .spawn_manager(carrier)
        .map(|m| m.slots().iter().filter_map(|s| s.spawn()).collect())
        .expect("manager");
    assert_eq!(wing.len(), 3);
    let hornet_bomb = sim.interner.intern("HornetBomb");
    let mut bombs: BTreeMap<u64, Vec<u32>> = BTreeMap::new();
    for _ in 0..600 {
        sim.substrate.update_spawn_manager(carrier, |manager| {
            manager.set_target(Some(TargetKind::Entity(target)));
        });
        sim.fire_events.clear_for_test();
        sim.advance_tick(&[], Some(&rules), None, None, 67);
        let frame = sim.session.binary_frame();
        for event in sim
            .fire_events
            .iter()
            .filter(|e| e.weapon_id == hornet_bomb)
        {
            bombs.entry(event.attacker_id).or_default().push(frame);
        }
    }
    StrafingSortie { sim, wing, bombs }
}

/// Every Hornet of a Carrier wing flies a whole strafe pass: five bombs a
/// weapon ROF apart (Mission_Attack states 4 and 6..9), then its one ammo is
/// paid. The first Hornets up hold over the deck until the whole wing is
/// launched. The fixture Hornet (no `Landable=`) cruises over its hold, and as
/// an armed strafer `0x004D0180` never lets it slow: it circles the hold at
/// full speed. VERA's legacy Fly instead stalled it short of the hold with a
/// zero target speed that no later destination raised again, so only the
/// Hornet launched on the send-out pass ever reached the target. A
/// retail-shaped Hornet (`Landable=`, ROT 3) does not cruise over its hold and
/// slows by distance for it. Either way Fly Process's target speed (`0x004CE145`,
/// `air_movement::write_fly_target_speed`) takes the Hornet to full speed for
/// its run. Before the manager queued Attack in the child's mission owner,
/// `AircraftClass::AI` paid a pass's ammo the frame after its first bomb
/// (`0x0041505E`).
#[test]
#[ignore = "slow; run when changing what it covers"]
fn every_hornet_of_a_carrier_wing_flies_a_whole_strafe_pass() {
    for (shape, hornet_keys) in [("cruising", ""), ("Landable", "Landable=yes\nROT=3\n")] {
        let sortie = strafing_carrier_sortie(hornet_keys);
        for hornet in &sortie.wing {
            let frames = sortie.bombs.get(hornet).map_or(&[][..], Vec::as_slice);
            assert_eq!(
                frames.len(),
                5,
                "{shape} Hornet {hornet}: one pass, five bombs: {:?}",
                sortie.bombs
            );
            for pair in frames.windows(2) {
                assert!(pair[1] - pair[0] >= 3, "a weapon ROF apart: {frames:?}");
            }
            assert_eq!(
                sortie
                    .sim
                    .substrate
                    .entities
                    .get(*hornet)
                    .and_then(|h| h.ammo())
                    .map(|a| a.current()),
                Some(0),
                "{shape} Hornet {hornet}: the pass paid its one ammo"
            );
        }
    }
}

/// One retail launch, read when the slot's AI pass returned: the child's
/// Location, exact Z and GetHeight, and the owner's Location, body heading,
/// its rounded direction (the one the child's Unlimbo takes) and burst index.
struct RetailLaunch {
    missile: crate::sim::components::DriveCoord,
    missile_exact_z: Option<i32>,
    missile_height: i32,
    owner: crate::sim::components::DriveCoord,
    owner_facing: u16,
    owner_dir: u8,
    owner_burst: i32,
}

/// A retail `owner_type` on flat level-4 ground, its body at DirType 0x20 and
/// its burst index at 1 (a burst in progress), launches every slot at a cell,
/// one manager pass per slot. This is the pose the original's case-0 rows
/// were run on (tools/projectile_oracle/ifv_fire_coord.json `spawn_launch`).
fn retail_launches(
    rules: &RuleSet,
    owner_type: &str,
) -> (Simulation, u64, Vec<(u64, RetailLaunch)>) {
    use crate::sim::movement::ground_pose::position_world_coord;

    let mut sim = Simulation::new();
    let house = sim.interner.intern("Russians");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            house, 0, None, true, 0, 10,
        ));
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    for y in 0..32 {
        for x in 0..32 {
            terrain.cell_mut_for_test(x, y).unwrap().level = 4;
        }
    }
    // MarkSucceeded seats a ship on this dry fixture ground.
    let owner = sim
        .construct_object_limbo_at_height(
            owner_type,
            "Russians",
            10,
            10,
            0x20,
            4,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("construct owner");
    assert!(
        sim.reveal_constructed_object_at_height(
            owner,
            10,
            10,
            0x20,
            4,
            crate::sim::world::PlacementEvidence::MarkSucceeded,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .is_some()
    );
    {
        let entity = sim.substrate.entities.get_mut(owner).unwrap();
        entity.seldom.weapon_burst.complete_shot(2);
        assert_eq!(entity.seldom.weapon_burst.index(), 1);
    }
    let slots = sim
        .substrate
        .update_spawn_manager(owner, |manager| {
            manager.set_current_target_for_test(Some(TargetKind::Cell(20, 10)));
            manager.set_mode_for_test(SpawnManagerMode::Launching);
            manager.slots().len()
        })
        .expect("missile pool");

    let mut launches = Vec::new();
    for slot in 0..slots {
        sim.substrate
            .update_spawn_manager(owner, |manager| {
                manager.set_update_timer_for_test(CdTimer::default());
                manager.set_spawn_timer_for_test(CdTimer::default());
            })
            .unwrap();
        spawn_manager_ai(
            &mut sim,
            rules,
            owner,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let frame = sim.session.binary_frame();
        let owner_entity = sim.substrate.entities.get(owner).unwrap();
        let child = sim.substrate.spawn_manager(owner).unwrap().slots()[slot]
            .spawn()
            .expect("the slot keeps its missile");
        let (missile, missile_status) = sim.substrate.entities.get_with_status(child).unwrap();
        assert!(!missile_status.in_limbo(), "slot {slot} launched");
        launches.push((
            child,
            RetailLaunch {
                missile: position_world_coord(&missile.position),
                missile_exact_z: missile.position.exact_z_leptons(),
                missile_height: crate::sim::movement::air_movement::current_fly_height(
                    missile,
                    missile_status.on_bridge(),
                    sim.map.resolved_terrain.as_ref(),
                ),
                owner: position_world_coord(&owner_entity.position),
                owner_facing: sim
                    .substrate
                    .entities
                    .body_facing_current(owner, frame)
                    .unwrap(),
                owner_dir: sim
                    .substrate
                    .entities
                    .body_facing_dir(owner, frame)
                    .unwrap(),
                owner_burst: owner_entity.seldom.weapon_burst.index(),
            },
        ));
    }
    (sim, owner, launches)
}

/// `SpawnManagerClass::AI` case 0 (`0x006B73C4..0x006B7585`) against the
/// original's runs (tools/projectile_oracle/ifv_fire_coord.json
/// `spawn_launch.launches`), through the production readers on retail
/// RULESMD/ARTMD: each missile unlimbos at the coordinate and direction the
/// original hands its Unlimbo, Reveal keeps that coordinate as its Location
/// and exact Z, and the owner's burst index ends as the original's. The rows
/// cover V3 (weapon 0, Burst=1, odd owner index), both DRED slots (Burst=2
/// parity) and both BSUB slots (weapon 1, `SecondSpawnOffset=` on the odd
/// slot, `CMislType=`).
#[test]
fn retail_missiles_keep_their_launch_coordinate_from_unlimbo() {
    use crate::rules::flh::Flh;
    use crate::sim::components::DriveCoord;

    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/projectile_oracle/ifv_fire_coord.json",
    ))
    .unwrap();
    let native = &native["spawn_launch"];
    let int = |value: &serde_json::Value| value.as_i64().unwrap() as i32;
    let coord = |value: &serde_json::Value| DriveCoord {
        x: int(&value[0]),
        y: int(&value[1]),
        z: int(&value[2]),
    };
    let flh =
        |value: &serde_json::Value| Flh::from([int(&value[0]), int(&value[1]), int(&value[2])]);
    // The production readers agree with the original's reads of the inputs.
    for (name, row) in native["types"].as_object().unwrap() {
        let art = rules.art().get(name).unwrap();
        assert_eq!(
            rules.object(name).unwrap().weapon_flh(0, false),
            flh(&row["weapon_flh"][0]),
            "{name}"
        );
        assert_eq!(
            rules.object(name).unwrap().weapon_flh(1, false),
            flh(&row["weapon_flh"][1]),
            "{name}"
        );
        assert_eq!(
            art.second_spawn_offset,
            flh(&row["second_spawn_offset"]),
            "{name}"
        );
    }
    for (name, row) in native["weapons"].as_object().unwrap() {
        let weapon = rules.weapon(name).unwrap();
        assert_eq!(weapon.burst, int(&row["burst"]), "{name}");
        assert_eq!(weapon.spawner, row["spawner"].as_bool().unwrap(), "{name}");
    }
    assert_eq!(rules.missile_spawn.cmisl.type_name, "CMISL");
    let origin = coord(&native["supplied"]["origin"]);
    let heading = native["supplied"]["primary_and_secondary_heading"]
        .as_u64()
        .unwrap() as u16;

    for owner_type in ["V3", "DRED", "BSUB"] {
        let (sim, _, launches) = retail_launches(&rules, owner_type);
        let rows: Vec<_> = native["launches"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["owner"] == owner_type)
            .collect();
        assert_eq!(launches.len(), rows.len(), "{owner_type}");
        for ((_, launch), row) in launches.iter().zip(&rows) {
            assert_eq!(int(&row["burst_before"]), 1, "the fixture's burst index");
            assert_eq!((launch.owner, launch.owner_facing), (origin, heading));
            let expected = coord(&row["unlimbo_coordinate"]);
            assert_eq!(launch.missile, expected, "{row}");
            assert_eq!(launch.missile_exact_z, Some(expected.z), "{row}");
            assert_eq!(
                launch.missile_height,
                expected.z - origin.z,
                "{row}: the owner stands on the floor"
            );
            // The rocket's flight turns the child afterwards; the direction
            // its Unlimbo took is the owner's, rounded.
            assert_eq!(i32::from(launch.owner_dir), int(&row["unlimbo_direction"]));
            assert_eq!(launch.owner_burst, int(&row["burst_after"]), "{row}");
        }
        for (missile, _) in &launches {
            let rocket = sim
                .substrate
                .entities
                .get(*missile)
                .and_then(|m| m.locomotor.as_ref())
                .and_then(|locomotor| locomotor.rocket_runtime())
                .expect("the missile flies on its Rocket locomotor");
            assert!(rocket.is_moving(), "{owner_type}: Move_To took the target");
        }
    }
}

/// Ares AircraftClass_Put_SpawnHigh (hook `0x414338`): a carrier's aircraft
/// unlimbos at the height of the firing point. Without Ares it takes the
/// floor, as any other aircraft inside the playfield does with either.
#[test]
fn retail_carrier_aircraft_keep_their_launch_height_with_ares() {
    let Some(mut rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
    else {
        return;
    };
    for ares in [false, true] {
        rules.set_ares_for_test(ares);
        for owner in ["CARRIER", "DEST"] {
            let (mut sim, _, launches) = retail_launches(&rules, owner);
            assert!(!launches.is_empty());
            for (_, launch) in &launches {
                assert_eq!(
                    launch.missile_height,
                    if ares { 10 } else { 0 },
                    "{owner} Ares={ares}"
                );
            }
            let plane = sim
                .spawn_object_at_height("ORCA", "Russians", 14, 14, 0, 6, &rules)
                .unwrap();
            let (plane, status) = sim.substrate.entities.get_with_status(plane).unwrap();
            let height = crate::sim::movement::air_movement::current_fly_height(
                plane,
                status.on_bridge(),
                sim.map.resolved_terrain.as_ref(),
            );
            assert_eq!(height, 0, "an aircraft no carrier launched, Ares={ares}");
        }
    }
}

/// The fixture's rules with the CARRIER's firing point 120 leptons up.
fn high_muzzle_rules() -> RuleSet {
    let art = crate::rules::ini_parser::IniFile::from_str(
        "[CARRIER]\nVoxel=yes\nPrimaryFireFLH=280,0,120\n",
    );
    let ini = crate::sim::arena_fixture::clear_ground_ini(spawner_rules_text());
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::retail_ini_fixture::art_registry(&art));
    rules
}

/// The same with rules of its own: the firing point's height and the spawn
/// manager's 10 (`0x006B74B2`).
#[test]
fn a_spawned_aircraft_keeps_its_launch_height_with_ares() {
    let mut rules = high_muzzle_rules();
    for (ares, height) in [(false, 0), (true, 130)] {
        rules.set_ares_for_test(ares);
        let (_, _, launches) = retail_launches(&rules, "CARRIER");
        assert!(!launches.is_empty());
        for (_, launch) in &launches {
            assert_eq!(launch.missile_height, height, "Ares={ares}");
            assert_eq!(launch.missile_exact_z, Some(launch.owner.z + height));
        }
    }
}

/// In a running game that aircraft is first seen in the air with Ares; without,
/// it starts from the ground.
#[test]
fn a_spawned_aircraft_flies_off_from_its_launch_height_with_ares() {
    let mut rules = high_muzzle_rules();
    for ares in [false, true] {
        rules.set_ares_for_test(ares);
        let mut sim = Simulation::new();
        // A launch needs a real map size and playfield.
        sim.session.set_map_width_for_test(65);
        sim.session.set_map_height_for_test(65);
        sim.install_resolved_terrain_for_new_map(
            crate::map::resolved_terrain::test_flat_ground_grid(65),
        );
        sim.install_playfield_from_map_header(&crate::map::map_file::MapHeader {
            theater: "TEMPERATE".into(),
            fill: "Clear".into(),
            level: 0,
            width: 32,
            height: 32,
            local_left: 2,
            local_top: 2,
            local_width: 28,
            local_height: 24,
        });
        assert!(sim.rebuild_dynamic_navigation(&rules));
        let carrier = sim
            .spawn_object("CARRIER", "Americans", 20, 20, 0, &rules)
            .unwrap();
        let target = sim
            .spawn_object("TARGET", "Yuri", 34, 20, 0, &rules)
            .unwrap();
        sim.substrate.update_spawn_manager(carrier, |manager| {
            manager.set_target(Some(TargetKind::Entity(target)));
        });
        let first = (0..200).find_map(|_| {
            sim.advance_tick(&[], Some(&rules), None, None, 67);
            let child = sim.substrate.spawn_manager(carrier).unwrap().slots()[0].spawn()?;
            let (plane, status) = sim.substrate.entities.get_with_status(child)?;
            (!status.in_limbo()).then(|| {
                crate::sim::movement::air_movement::current_fly_height(
                    plane,
                    status.on_bridge(),
                    sim.map.resolved_terrain.as_ref(),
                )
            })
        });
        let first = first.expect("the carrier launches an aircraft");
        assert_eq!(first >= 90, ares, "Ares={ares}: first seen at {first}");
    }
}

/// Ares 3.0 TechnoClass_PointerGotInvalid_SpawnCloakOwner (1004A910, hook
/// 0x707B19): a live V3's own Detach_All no longer reaches its manager, so
/// the docked missile stays.
#[test]
fn ares_own_detach_all_keeps_the_docked_missile() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = make_spawner_rules();
    let mut sim = missile_sim();
    let v3 = sim
        .spawn_object("V3", "Russians", 10, 10, 0, &rules)
        .expect("spawn V3");
    let docked =
        |sim: &Simulation| sim.substrate.spawn_manager(v3).cloned().unwrap().slots()[0].spawn();
    let missile = docked(&sim).expect("a docked missile");
    sim.detach_all_pointer_expired(v3, &rules, &mut crate::sim::world::FrameEffects::default());
    assert_eq!(docked(&sim), Some(missile));
    assert!(sim.substrate.entities.is_object_alive(missile));
}

/// With Phobos on, a Hornet comes down on the deck facing the way its Carrier
/// does (`AircraftExt::GetLandingDir`); without it, facing `PoseDir=`.
#[test]
fn a_returning_hornet_lands_facing_as_its_carrier_does_with_phobos() {
    const CARRIER_FACING: u16 = 0xA000;
    for (phobos, landing_dir) in [(false, ""), (true, ""), (true, "LandingDir=32\n")] {
        let text = spawner_rules_text()
            .replace(
                "[General]\n",
                &format!("[AudioVisual]\nPoseDir=2\n\n[General]\nPhobos={phobos}\n"),
            )
            .replace(
                "Name=Hornet\n",
                &format!("Name=Hornet\nLandable=yes\nROT=3\n{landing_dir}"),
            );
        let (mut sim, rules, carrier, target) = carrier_scene(&text);
        assert_eq!(rules.phobos(), phobos);
        sim.substrate
            .entities
            .body_facing_mut_for_test(carrier)
            .unwrap()
            .snap(CARRIER_FACING, 0);
        sim.substrate.update_spawn_manager(carrier, |manager| {
            manager.set_target(Some(TargetKind::Entity(target)));
        });
        // The nose (Secondary) of the first Hornet home, the frame before the
        // deck takes it.
        let mut nose = None;
        let landed = (0..1500).find_map(|_| {
            sim.advance_tick(&[], Some(&rules), None, None, 67);
            let slot = sim.substrate.spawn_manager(carrier).unwrap().slots()[0];
            if slot.state() == SpawnSlotState::ComingHome {
                let frame = sim.session.binary_frame();
                let hornet = sim.substrate.entities.get(slot.spawn().unwrap()).unwrap();
                nose = hornet
                    .barrel_facing
                    .as_ref()
                    .map(|facing| facing.current(frame));
            }
            (slot.state() == SpawnSlotState::Reloading).then_some(nose)
        });
        assert_eq!(
            landed.expect("a Hornet lands back on its Carrier"),
            Some(if phobos { CARRIER_FACING } else { 0x4000 }),
            "Phobos={phobos} {landing_dir}"
        );
    }
}

#[test]
fn an_airborne_carrier_recovers_and_relaunches_its_single_aircraft() {
    let text = spawner_rules_text()
        .replace("SpawnsNumber=3", "SpawnsNumber=1")
        .replace("SpawnReloadRate=150", "SpawnReloadRate=50")
        .replace(
            "Name=Hornet\n",
            "Name=Hornet\nLandable=yes\nFlightLevel=825\nROT=15\n",
        );
    let (mut sim, mut rules, carrier, target) = carrier_scene(&text);
    rules.set_ares_for_test(true);
    let mut launched = false;
    let mut returned = false;
    let mut rearmed = false;
    for _ in 0..1500 {
        // Hold the parent above a flat cell without relying on a particular
        // flight controller, attack command or set of carrier art.
        sim.substrate
            .entities
            .get_mut(carrier)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(750));
        sim.substrate.update_spawn_manager(carrier, |manager| {
            manager.set_target(Some(TargetKind::Entity(target)));
        });
        sim.advance_tick(&[], Some(&rules), None, None, 67);
        let slot = sim.substrate.spawn_manager(carrier).unwrap().slots()[0];
        match slot.state() {
            SpawnSlotState::Attacking if rearmed => return,
            SpawnSlotState::Attacking => launched = true,
            SpawnSlotState::Reloading if launched => returned = true,
            SpawnSlotState::ReadyDocked if returned => rearmed = true,
            _ => {}
        }
    }
    panic!("no second attack: launched={launched} returned={returned} rearmed={rearmed}");
}

/// A carrier's aircraft deleted with Health left frees its slot when it leaves
/// storage. The slot used to keep the missing id: the next recall steered it
/// and stopped the game, the wing never left Returning, and a save naming it
/// could not be loaded. Under Ares a cloak keeps the slots while the aircraft
/// forget their carrier.
#[test]
fn a_hornet_removed_at_full_health_frees_its_slot_and_the_wing_recovers() {
    for ares_cloak in [false, true] {
        let _ares = ares_cloak.then(|| crate::rules::ares_switch::read_ares_way(true));
        let rules = make_spawner_rules();
        let mut sim = flat_sim();
        let carrier = sim
            .spawn_object("CARRIER", "Americans", 10, 10, 0, &rules)
            .expect("spawn CARRIER");
        if ares_cloak {
            sim.detach_all_pointer_expired(carrier, &rules, &mut FrameEffects::default());
        }
        let hornet = sim
            .substrate
            .update_spawn_manager(carrier, |manager| {
                manager.set_mode_for_test(SpawnManagerMode::Returning);
                manager.slots_mut_for_test()[0].set_state_for_test(SpawnSlotState::Attacking);
                manager.slots()[0].spawn().expect("a docked Hornet")
            })
            .expect("carrier manager");
        assert_eq!(
            sim.substrate
                .entities
                .get(hornet)
                .and_then(|entity| entity.seldom.spawn_owner_id.owner()),
            (!ares_cloak).then_some(carrier)
        );
        let slot = |sim: &Simulation| sim.substrate.spawn_manager(carrier).unwrap().slots()[0];
        let others = |sim: &Simulation| {
            sim.substrate.spawn_manager(carrier).unwrap().slots()[1..]
                .iter()
                .map(|slot| slot.spawn())
                .collect::<Vec<_>>()
        };
        let wing = others(&sim);

        sim.uninit(hornet);
        assert_eq!(
            slot(&sim).spawn(),
            Some(hornet),
            "the expiry alone keeps a healthy aircraft's slot"
        );
        sim.process_pending_delete();

        assert!(!sim.substrate.entities.contains(hornet));
        assert_eq!(slot(&sim).spawn(), None);
        assert_eq!(slot(&sim).state(), SpawnSlotState::Regenerating);
        let regen = sim.substrate.spawn_manager(carrier).unwrap().regen_rate();
        assert_eq!(
            slot(&sim).timer(),
            CdTimer::started(sim.session.binary_frame() as i32, regen as i32)
        );
        assert_eq!(others(&sim), wing, "the rest of the wing is untouched");

        for _ in 0..40 {
            spawn_manager_ai(&mut sim, &rules, carrier, &mut FrameEffects::default());
            let frame = sim.session.binary_frame();
            sim.session.set_binary_frame_for_test(frame + 1);
        }
        assert_eq!(
            sim.substrate.spawn_manager(carrier).unwrap().mode(),
            SpawnManagerMode::Idle,
            "the carrier can launch again (Ares cloak: {ares_cloak})"
        );
    }
}

/// Phobos `BuildingExt::ApplyPoweredKillSpawns` (hook `0x0043FBEF`): a
/// `Powered.KillSpawns=yes` spawner that is offline clears both targets and
/// kills only its `Attacking` and `ComingHome` aircraft. The kill is the
/// Phobos C4 self-damage (`ignore_defenses`, no passenger escape).
#[test]
fn powered_kill_spawns_destroys_out_aircraft_after_blackout() {
    let rules = powered_kill_spawns_rules();
    let mut sim = flat_sim();
    let pad = sim
        .spawn_object("PAD", "Americans", 10, 10, 0, &rules)
        .expect("spawn powered pad");
    let target = sim
        .spawn_object("TARGET", "Yuri", 20, 20, 0, &rules)
        .expect("spawn target");
    let (attacking, coming_home) = sim
        .substrate
        .update_spawn_manager(pad, |manager| {
            manager.set_current_target_for_test(Some(TargetKind::Entity(target)));
            manager.set_queued_target_for_test(Some(TargetKind::Entity(target)));
            manager.set_mode_for_test(SpawnManagerMode::Launching);
            manager.slots_mut_for_test()[0].set_state_for_test(SpawnSlotState::Attacking);
            manager.slots_mut_for_test()[1].set_state_for_test(SpawnSlotState::ComingHome);
            (
                manager.slots()[0].spawn().unwrap(),
                manager.slots()[1].spawn().unwrap(),
            )
        })
        .expect("pad manager");
    sim.power_states
        .map_mut_for_test()
        .entry(sim.interner.get("Americans").unwrap())
        .or_default()
        .set_total_output_for_test(0);
    sim.power_states
        .map_mut_for_test()
        .get_mut(&sim.interner.get("Americans").unwrap())
        .unwrap()
        .set_total_drain_for_test(100);

    phobos_powered_kill_spawns(&mut sim, &rules, pad, &mut FrameEffects::default());

    let manager = sim
        .substrate
        .spawn_manager(pad)
        .expect("pad manager after the reset");
    assert_eq!(manager.mode(), SpawnManagerMode::Idle);
    assert_eq!(manager.current_target(), None);
    assert_eq!(manager.queued_target(), None);
    for child in [attacking, coming_home] {
        assert!(
            !sim.substrate.entities.is_object_alive(child),
            "the out child {child} is killed"
        );
    }
}

/// `IsPowerOnline` is the native shared state (`0x004555D0`), so a building
/// switched off by its owner counts as offline even while the house has
/// full power.
#[test]
fn powered_kill_spawns_counts_a_toggled_off_building() {
    let rules = powered_kill_spawns_rules();
    let mut sim = flat_sim();
    let pad = sim
        .spawn_object("PAD", "Americans", 10, 10, 0, &rules)
        .expect("spawn powered pad");
    let target = sim
        .spawn_object("TARGET", "Yuri", 20, 20, 0, &rules)
        .expect("spawn target");
    let (attacking, coming_home) = sim
        .substrate
        .update_spawn_manager(pad, |manager| {
            manager.set_current_target_for_test(Some(TargetKind::Entity(target)));
            manager.slots_mut_for_test()[0].set_state_for_test(SpawnSlotState::Attacking);
            manager.slots_mut_for_test()[1].set_state_for_test(SpawnSlotState::ComingHome);
            (
                manager.slots()[0].spawn().unwrap(),
                manager.slots()[1].spawn().unwrap(),
            )
        })
        .expect("pad manager");
    let owner = sim.interner.get("Americans").unwrap();
    let state = sim
        .power_states
        .map_mut_for_test()
        .entry(owner)
        .or_default();
    state.set_total_output_for_test(100);
    state.set_total_drain_for_test(0);
    sim.substrate
        .entities
        .get_mut(pad)
        .unwrap()
        .set_building_online_for_test(false);

    phobos_powered_kill_spawns(&mut sim, &rules, pad, &mut FrameEffects::default());

    assert_eq!(
        sim.substrate
            .spawn_manager(pad)
            .and_then(|manager| manager.current_target()),
        None
    );
    for child in [attacking, coming_home] {
        assert!(
            !sim.substrate.entities.is_object_alive(child),
            "the out child {child} is killed"
        );
    }
}

/// The same blackout runs through `BuildingClass::Update`'s production
/// dispatch (`techno_ai_shell` Structure branch), not only through a direct
/// call to the ported body. Hook `0x0043FBEF` sits before the building's
/// damage fire.
#[test]
fn powered_kill_spawns_runs_through_the_building_ai_shell() {
    let rules = powered_kill_spawns_rules();
    let mut sim = flat_sim();
    let pad = sim
        .spawn_object("PAD", "Americans", 10, 10, 0, &rules)
        .expect("spawn powered pad");
    let target = sim
        .spawn_object("TARGET", "Yuri", 20, 20, 0, &rules)
        .expect("spawn target");
    let (attacking, coming_home) = sim
        .substrate
        .update_spawn_manager(pad, |manager| {
            manager.set_current_target_for_test(Some(TargetKind::Entity(target)));
            manager.set_queued_target_for_test(Some(TargetKind::Entity(target)));
            manager.slots_mut_for_test()[0].set_state_for_test(SpawnSlotState::Attacking);
            manager.slots_mut_for_test()[1].set_state_for_test(SpawnSlotState::ComingHome);
            (
                manager.slots()[0].spawn().unwrap(),
                manager.slots()[1].spawn().unwrap(),
            )
        })
        .expect("pad manager");
    let owner = sim.interner.get("Americans").unwrap();
    let state = sim
        .power_states
        .map_mut_for_test()
        .entry(owner)
        .or_default();
    state.set_total_output_for_test(0);
    state.set_total_drain_for_test(100);

    assert!(
        sim.object_ai_visit_one(pad, Some(&rules), &mut ObjectAiCtx::default()),
        "the pad takes its building AI turn"
    );

    let manager = sim
        .substrate
        .spawn_manager(pad)
        .expect("pad manager after the building AI");
    assert_eq!(manager.mode(), SpawnManagerMode::Idle);
    assert_eq!(manager.current_target(), None);
    assert_eq!(manager.queued_target(), None);
    for child in [attacking, coming_home] {
        assert!(
            !sim.substrate.entities.is_object_alive(child),
            "the building AI hook kills out child {child}"
        );
    }
}

/// The same hook leaves the wing alone while the building has power, while
/// the type key is off, and while Phobos is not switched on.
#[test]
fn powered_kill_spawns_is_inert_without_power_off_key_or_phobos() {
    let powered = powered_kill_spawns_rules_text();
    let key_off = powered.replace("Powered.KillSpawns=yes\n", "");
    let phobos_off = key_off.replace("Phobos=yes\n", "");
    for (name, text, low_power) in [
        ("online", powered, false),
        ("key off", key_off, true),
        ("Phobos off", phobos_off, true),
    ] {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&text))
            .expect("powered pad rules");
        let mut sim = flat_sim();
        let pad = sim
            .spawn_object("PAD", "Americans", 10, 10, 0, &rules)
            .expect("spawn powered pad");
        let target = sim
            .spawn_object("TARGET", "Yuri", 20, 20, 0, &rules)
            .expect("spawn target");
        let (attacking, coming_home) = sim
            .substrate
            .update_spawn_manager(pad, |manager| {
                manager.set_current_target_for_test(Some(TargetKind::Entity(target)));
                manager.set_queued_target_for_test(Some(TargetKind::Entity(target)));
                manager.slots_mut_for_test()[0].set_state_for_test(SpawnSlotState::Attacking);
                manager.slots_mut_for_test()[1].set_state_for_test(SpawnSlotState::ComingHome);
                (
                    manager.slots()[0].spawn().unwrap(),
                    manager.slots()[1].spawn().unwrap(),
                )
            })
            .expect("pad manager");
        let owner = sim.interner.get("Americans").unwrap();
        let state = sim
            .power_states
            .map_mut_for_test()
            .entry(owner)
            .or_default();
        state.set_total_output_for_test(if low_power { 0 } else { 100 });
        state.set_total_drain_for_test(if low_power { 100 } else { 0 });

        phobos_powered_kill_spawns(&mut sim, &rules, pad, &mut FrameEffects::default());

        for child in [attacking, coming_home] {
            assert!(
                sim.substrate.entities.is_object_alive(child),
                "{name}: child {child} survives"
            );
        }
        assert_eq!(
            sim.substrate
                .spawn_manager(pad)
                .and_then(|manager| manager.current_target()),
            Some(TargetKind::Entity(target)),
            "{name}: the target stays"
        );
    }
}

/// The first Hornet up waits for the rest of the wing: the original sends it
/// to the cell south of its carrier (`0x006B76BE`), Phobos back to the one
/// north of it, where the launch sent it.
#[test]
fn a_waiting_aircraft_holds_north_of_its_carrier_with_phobos() {
    for (rules, held) in [(make_spawner_rules(), 11), (phobos_spawner_rules(), 9)] {
        let mut sim = flat_sim();
        let carrier = sim
            .spawn_object("CARRIER", "Americans", 10, 10, 0, &rules)
            .expect("spawn CARRIER");
        let target = sim
            .spawn_object("TARGET", "Yuri", 20, 10, 0, &rules)
            .expect("spawn TARGET");
        let mut destinations = Vec::new();
        for _ in 0..5 {
            sim.substrate.update_spawn_manager(carrier, |manager| {
                manager.set_target(Some(TargetKind::Entity(target)));
                manager.set_update_timer_for_test(CdTimer::default());
            });
            spawn_manager_ai(&mut sim, &rules, carrier, &mut FrameEffects::default());
            let manager = sim.substrate.spawn_manager(carrier).unwrap();
            let hornet = manager.slots()[0].spawn().unwrap();
            if manager.slots()[0].state() == SpawnSlotState::InFlight {
                let hornet = sim.substrate.entities.get(hornet).unwrap();
                destinations.push(hornet.navigation.nav_com());
            }
        }
        let cell = |ry| Some(NavTargetRef::Cell { rx: 10, ry });
        assert_eq!(destinations.first(), Some(&cell(9)), "the launch");
        assert!(destinations.len() > 1);
        assert_eq!(destinations.last(), Some(&cell(held)), "the wait");
    }
}

/// Phobos `SpawnManagerClass_AI_SetDestinationForMissiles` (hook
/// `0x006B75AC`): a launched missile aims at its target's centre cell instead
/// of the object, so its impact follows the cell. A Building target keeps the
/// object write.
fn launched_missile_destination(rules: &RuleSet, target_type: &str) -> (NavTargetRef, u64) {
    let mut sim = flat_sim();
    let v3 = sim
        .spawn_object("V3", "Russians", 10, 10, 0, rules)
        .expect("spawn V3");
    let target = sim
        .spawn_object(target_type, "Yuri", 20, 10, 0, rules)
        .expect("spawn target");
    for _ in 0..4 {
        sim.substrate.update_spawn_manager(v3, |manager| {
            manager.set_target(Some(TargetKind::Entity(target)));
            manager.set_update_timer_for_test(CdTimer::default());
        });
        spawn_manager_ai(&mut sim, rules, v3, &mut FrameEffects::default());
    }
    let child = sim
        .substrate
        .spawn_manager(v3)
        .and_then(|manager| manager.slots()[0].spawn())
        .expect("launched missile");
    let missile = sim.substrate.entities.get(child).expect("missile alive");
    assert!(
        !sim.substrate.entities.in_limbo(child),
        "the missile left its launcher"
    );
    (
        missile
            .navigation
            .nav_com()
            .expect("the launch set a destination"),
        target,
    )
}

#[test]
fn missile_spawn_attack_cell_is_on_by_default_and_keeps_buildings() {
    let rules = phobos_spawner_rules();
    let (destination, _) = launched_missile_destination(&rules, "MOBILE");
    assert_eq!(
        destination,
        NavTargetRef::cell(20, 10),
        "the default aims at the target's cell"
    );
    let (destination, target) = launched_missile_destination(&rules, "TARGET");
    assert_eq!(
        destination,
        NavTargetRef::Object { id: target },
        "a Building target stays the object"
    );
}

#[test]
fn missile_spawn_attack_cell_aims_at_a_terrain_targets_cell() {
    let rules = phobos_spawner_rules();
    let mut sim = flat_sim();
    let v3 = sim
        .spawn_object("V3", "Russians", 10, 10, 0, &rules)
        .expect("spawn V3");
    let terrain_target = 9001;
    let terrain_type = sim.interner.intern("TIBTRE01");
    sim.terrain_objects.insert_constructed(
        TerrainObjectState::for_test(terrain_target, terrain_type, 20, 10),
        false,
    );
    for _ in 0..4 {
        sim.substrate.update_spawn_manager(v3, |manager| {
            manager.set_target(Some(TargetKind::Entity(terrain_target)));
            manager.set_update_timer_for_test(CdTimer::default());
        });
        spawn_manager_ai(&mut sim, &rules, v3, &mut FrameEffects::default());
    }
    let child = sim
        .substrate
        .spawn_manager(v3)
        .and_then(|manager| manager.slots()[0].spawn())
        .expect("launched missile");
    let destination = sim
        .substrate
        .entities
        .get(child)
        .and_then(|missile| missile.navigation.nav_com())
        .expect("the launch set a destination");
    assert_eq!(
        destination,
        NavTargetRef::cell(20, 10),
        "a Terrain target also becomes its cell"
    );
}

#[test]
fn missile_spawn_attack_cell_can_restore_the_object_destination() {
    let key_off = phobos_spawner_rules_text().replace(
        "[CombatDamage]\n",
        "[CombatDamage]\nMissileSpawnAttackCell=no\n",
    );
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&key_off))
        .expect("missile destination rules");
    let (destination, target) = launched_missile_destination(&rules, "MOBILE");
    assert_eq!(
        destination,
        NavTargetRef::Object { id: target },
        "the key off restores the original object destination"
    );

    let phobos_off = spawner_rules_text();
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(phobos_off))
        .expect("stock missile destination rules");
    let (destination, target) = launched_missile_destination(&rules, "MOBILE");
    assert_eq!(
        destination,
        NavTargetRef::Object { id: target },
        "Phobos off keeps the original object destination"
    );
}

#[test]
fn moving_spawn_targets_use_the_launch_cell_for_aircraft_and_keep_buildings() {
    let mut rules = make_spawner_rules();
    rules.general.fix_original_bugs = true;
    let (destination, _) = launched_missile_destination(&rules, "HORNET");
    assert_eq!(destination, NavTargetRef::cell(20, 10));
    let (destination, target) = launched_missile_destination(&rules, "TARGET");
    assert_eq!(destination, NavTargetRef::Object { id: target });
}

#[test]
fn moving_spawn_targets_must_stay_in_the_carriers_range() {
    let mut rules = make_spawner_rules();
    rules.general.fix_original_bugs = true;
    for (distance, retained) in [(6401, true), (6656, false)] {
        let mut sim = flat_sim();
        let ship = sim
            .spawn_object("CARRIER", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let tank = sim
            .spawn_object("MOBILE", "Yuri", 20, 10, 0, &rules)
            .unwrap();
        let target = TargetKind::Entity(tank);
        sim.substrate.update_spawn_manager(ship, |manager| {
            manager.set_target(Some(target));
            manager.set_update_timer_for_test(CdTimer::default());
        });
        spawn_manager_ai(&mut sim, &rules, ship, &mut FrameEffects::default());
        assert_eq!(
            sim.substrate.spawn_manager(ship).unwrap().current_target(),
            Some(target)
        );
        move_target_to_x_distance(&mut sim, tank, distance);
        sim.substrate.update_spawn_manager(ship, |manager| {
            manager.set_update_timer_for_test(CdTimer::default());
        });
        spawn_manager_ai(&mut sim, &rules, ship, &mut FrameEffects::default());
        assert_eq!(
            sim.substrate.spawn_manager(ship).unwrap().current_target(),
            retained.then_some(target)
        );
    }
}

/// The spawner fixture with Phobos on or off.
fn spawner_rules_text_with(phobos: bool) -> String {
    if phobos {
        phobos_spawner_rules_text()
    } else {
        spawner_rules_text().to_string()
    }
}

/// Lays high bridge deck over the cells of `columns` and `rows`.
fn lay_deck(
    sim: &mut Simulation,
    columns: std::ops::RangeInclusive<u16>,
    rows: std::ops::RangeInclusive<u16>,
) {
    let mut terrain = sim.map.resolved_terrain.take().unwrap();
    for (x, y) in columns.flat_map(|x| rows.clone().map(move |y| (x, y))) {
        if let Some(cell) = terrain.cell_mut_for_test(x, y) {
            cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                | crate::map::bridge_facts::BRIDGE_FLAG_DIRECTION_ZERO;
        }
    }
    sim.install_resolved_terrain_for_new_map(terrain);
}

/// Phobos puts any target of a carrier beside a bridge out of its range. That
/// does not call back a wing that is already out: only the distance does, and
/// only with the original's bugs fixed.
#[test]
fn a_carrier_that_stops_beside_a_bridge_keeps_its_wing_out() {
    for (phobos, fixed) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            &spawner_rules_text_with(phobos),
        ))
        .unwrap();
        rules.general.fix_original_bugs = fixed;
        for (distance, in_range) in [(6401, true), (6656, false)] {
            let mut sim = flat_sim();
            let ship = sim
                .spawn_object("CARRIER", "Americans", 10, 10, 0, &rules)
                .unwrap();
            let tank = sim
                .spawn_object("MOBILE", "Yuri", 20, 10, 0, &rules)
                .unwrap();
            let target = TargetKind::Entity(tank);
            sim.substrate.update_spawn_manager(ship, |manager| {
                manager.set_target(Some(target));
            });
            // Clear of the bridge when the wing is sent out, beside it later.
            for beside in [false, true] {
                if beside {
                    lay_deck(&mut sim, 8..=12, 9..=9);
                    move_target_to_x_distance(&mut sim, tank, distance);
                }
                sim.substrate.update_spawn_manager(ship, |manager| {
                    manager.set_update_timer_for_test(CdTimer::default());
                });
                spawn_manager_ai(&mut sim, &rules, ship, &mut FrameEffects::default());
                let manager = sim.substrate.spawn_manager(ship).unwrap();
                assert!(beside || manager.mode() != SpawnManagerMode::Idle);
                assert_eq!(
                    manager.current_target(),
                    (!beside || in_range || !fixed).then_some(target),
                    "Phobos {phobos}, fixed {fixed}, beside {beside}, {distance}"
                );
            }
        }
    }
}

/// The same range check decides whether a carrier's aircraft set out at all:
/// with Phobos not from beside a bridge.
#[test]
fn a_carrier_beside_a_bridge_does_not_send_its_wing_out_with_phobos() {
    for phobos in [false, true] {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            &spawner_rules_text_with(phobos),
        ))
        .unwrap();
        let mut sim = flat_sim();
        lay_deck(&mut sim, 8..=12, 9..=9);
        let ship = sim
            .spawn_object("CARRIER", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let tank = sim
            .spawn_object("MOBILE", "Yuri", 20, 10, 0, &rules)
            .unwrap();
        sim.substrate.update_spawn_manager(ship, |manager| {
            manager.set_target(Some(TargetKind::Entity(tank)));
            manager.set_update_timer_for_test(CdTimer::default());
        });
        spawn_manager_ai(&mut sim, &rules, ship, &mut FrameEffects::default());
        let manager = sim.substrate.spawn_manager(ship).unwrap();
        assert_eq!(manager.mode() == SpawnManagerMode::Idle, phobos);
    }
}

/// A V3 at (6, 10) with a high bridge's deck along row 9 and its target
/// fourteen cells east. The retail V3 has `Range=18`.
fn v3_beside_a_bridge(phobos: bool, range: &str) -> (Simulation, RuleSet, u64, u64) {
    let text = spawner_rules_text_with(phobos).replace(
        "[V3Launcher]\nDamage=1\nROF=150\nRange=18\n",
        &format!("[V3Launcher]\nDamage=1\nROF=150\nRange={range}\n"),
    );
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&text)).unwrap();
    assert_eq!(rules.phobos(), phobos);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x6F7647);
    lay_deck(&mut sim, 4..=8, 9..=9);
    let v3 = sim
        .spawn_object_at_height("V3", "Americans", 6, 10, 64, 0, &rules)
        .expect("V3");
    let target = sim
        .spawn_object_at_height("TARGET", "Russians", 20, 10, 0, 0, &rules)
        .expect("target");
    crate::sim::arena_fixture::discover(&mut sim, target);
    (sim, rules, v3, target)
}

/// Ordered to attack from beside a high bridge, the original's V3 stays there
/// and never fires. With Phobos it leaves the bridge and launches.
#[test]
fn a_v3_beside_a_bridge_moves_away_and_launches_with_phobos() {
    for (phobos, range, moves) in [
        (false, "18", false),
        (true, "18", true),
        // A Destroyer's anti-submarine aircraft: always in range, so nothing
        // moves the ship, and still refused beside the bridge.
        (false, "-2", false),
        (true, "-2", false),
    ] {
        let (mut sim, rules, v3, target) = v3_beside_a_bridge(phobos, range);
        let missile = sim.substrate.spawn_manager(v3).unwrap().slots()[0]
            .spawn()
            .expect("a missile on the rack");
        assert!(sim.apply_command(
            "Americans",
            &crate::sim::command::Command::Attack {
                attacker_id: v3,
                target_id: target,
            },
            Some(&rules),
        ));
        let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
        let mut launched = None;
        for _ in 0..600 {
            let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
            if !sim.substrate.entities.in_limbo(missile) {
                let position = &sim.substrate.entities.get(v3).unwrap().position;
                launched = Some((position.rx(), position.ry()));
                break;
            }
        }
        let position = &sim.substrate.entities.get(v3).unwrap().position;
        let at = (position.rx(), position.ry());
        if moves {
            let (x, y) = launched.expect("the V3 launches");
            assert!(
                !((4..=8).contains(&x) && (8..=10).contains(&y)),
                "from a cell away from the bridge: {x}, {y}"
            );
        } else {
            assert_eq!((launched, at), (None, (6, 10)));
        }
    }
}

/// With no cell in range that is clear of a bridge, the V3 gives up its order
/// and stays. It does not drive back and forth.
#[test]
fn a_v3_with_bridges_all_around_gives_up_its_order_with_phobos() {
    let (mut sim, rules, v3, target) = v3_beside_a_bridge(true, "18");
    lay_deck(&mut sim, 0..=39, 0..=39);
    assert!(sim.apply_command(
        "Americans",
        &crate::sim::command::Command::Attack {
            attacker_id: v3,
            target_id: target,
        },
        Some(&rules),
    ));
    let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
    for _ in 0..300 {
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
        let unit = sim.substrate.entities.get(v3).unwrap();
        assert_eq!((unit.position.rx(), unit.position.ry()), (6, 10));
    }
    assert_eq!(sim.substrate.entities.attack_target_of(v3), None);
}

/// `0x006F7647` asks about the firing point, not the unit's own cell, and only
/// for a ground unit that carries aircraft or missiles.
#[test]
fn only_a_grounded_spawners_firing_point_must_be_clear_of_bridges() {
    use crate::sim::combat::in_range::compute_in_range;
    use crate::sim::combat::line_of_fire::LineOfFireInputs;

    for phobos in [false, true] {
        let (mut sim, rules, v3, target) = v3_beside_a_bridge(phobos, "18");
        let other = sim
            .spawn_object_at_height("MOBILE", "Americans", 7, 12, 0, 0, &rules)
            .expect("a unit without missiles");
        let in_range = |sim: &Simulation, firer: u64, at: (i64, i64)| {
            compute_in_range(
                sim.substrate.entities.get(firer).unwrap(),
                (at.0 * 256 + 128, at.1 * 256 + 128, 0),
                &TargetKind::Entity(target),
                rules.weapon("V3Launcher").unwrap(),
                &rules,
                &sim.interner,
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref().unwrap(),
                &LineOfFireInputs::default(),
            )
        };
        // Beside the deck, under it, and two cells off.
        assert_eq!(in_range(&sim, v3, (6, 10)), !phobos);
        assert_eq!(in_range(&sim, v3, (6, 9)), !phobos);
        assert!(in_range(&sim, v3, (6, 11)));
        assert!(in_range(&sim, other, (6, 10)));

        sim.substrate
            .entities
            .status_mut_for_test(v3)
            .unwrap()
            .set_on_bridge_for_test(true);
        assert!(in_range(&sim, v3, (6, 10)), "standing on the deck");
        sim.substrate
            .entities
            .status_mut_for_test(v3)
            .unwrap()
            .set_on_bridge_for_test(false);
        let position = &mut sim.substrate.entities.get_mut(v3).unwrap().position;
        position.set_exact_z_leptons_for_test(Some(1000));
        assert!(in_range(&sim, v3, (6, 10)), "in the air");
    }
}

/// The rocket deals the damage. An armed AI building hit by a missile
/// turns its turret using one scenario draw. If the launcher caused the hit,
/// the building would try to target it and make no draw at this distance.
#[test]
fn v3_missile_hit_turns_armed_ai_building_and_draws_one_scenario_direction() {
    let text = spawner_rules_text()
        .replace(
            "[BuildingTypes]\n0=TARGET\n1=FRAGILE\n",
            "[BuildingTypes]\n0=TARGET\n1=FRAGILE\n2=DEF\n",
        )
        .replace(
            "[MOBILE]\n",
            "[DEF]\nStrength=1000\nArmor=heavy\nFoundation=1x1\nPrimary=Gun\nTurret=yes\nROT=10\n\n\
             [Gun]\nDamage=10\nROF=20\nRange=6\nProjectile=Shell\nWarhead=Special\n\n\
             [Shell]\nAG=yes\n\n[MOBILE]\n",
        );
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&text))
        .expect("armed building rules");
    let mut sim = missile_sim();
    for house in ["Americans", "Russians"] {
        let id = sim.interner.intern(house);
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                id,
                0,
                Some(id),
                false,
                5000,
                10,
            ));
    }
    // The launcher is 10 cells from a Range=6 building, so the launcher
    // itself is outside the building's weapon range.
    let building = sim
        .spawn_object("DEF", "Americans", 20, 10, 0, &rules)
        .expect("spawn armed building");
    let v3 = sim
        .spawn_object("V3", "Russians", 10, 10, 0, &rules)
        .expect("spawn V3");
    sim.resolve_type_handles(&rules);
    let missile = sim
        .substrate
        .spawn_manager(v3)
        .and_then(|m| m.slots()[0].spawn())
        .expect("missile child");
    sim.session.set_binary_frame_for_test(1);
    sim.scenario_rng = crate::sim::rng::SimRng::new(1);
    for _ in 0..4 {
        sim.substrate.update_spawn_manager(v3, |manager| {
            manager.set_target(Some(TargetKind::Entity(building)));
            manager.set_update_timer_for_test(CdTimer::default());
        });
        spawn_manager_ai(&mut sim, &rules, v3, &mut FrameEffects::default());
    }
    let _ = sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
    assert!(
        !sim.substrate.entities.in_limbo(missile),
        "missile launched"
    );
    assert_eq!(
        sim.substrate.entities.health(building).map(|h| h.current()),
        Some(1000)
    );
    let facing_before = sim
        .substrate
        .entities
        .body_facing(building)
        .expect("building facing")
        .destination();
    let rng_before = sim.scenario_rng.clone();
    let mut expected_rng = rng_before.clone();
    let draw = expected_rng.next_u32();
    let expected_direction = ((draw & 0xFF) as u16) << 8;
    let mut detonated = None;
    for frame in 0..512u32 {
        sim.session.set_binary_frame_for_test(100 + frame);
        let mut fx = FrameEffects::default();
        sim.process_rocket(missile, &rules, &mut fx);
        let _ = sim.apply_call_follow_ups(&rules, &mut fx);
        if !sim.substrate.entities.is_object_alive(missile) {
            detonated = Some(frame);
            break;
        }
    }
    assert!(detonated.is_some(), "the missile detonated");
    assert_eq!(
        sim.substrate.entities.health(building).map(|h| h.current()),
        Some(800),
        "the rocket damaged the building without destroying it"
    );
    assert!(
        sim.substrate.entities.is_object_alive(building),
        "the building survives to run its hit response"
    );
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected_rng.logical_state(),
        "the hit drew exactly one Scenario direction"
    );
    assert_eq!(
        sim.substrate
            .entities
            .body_facing(building)
            .expect("building facing")
            .destination(),
        expected_direction,
        "the missile's Aircraft source turned the turret to the drawn direction \
         (before: {facing_before:#06x}, draw: {draw:#010x})"
    );
}

/// The spawner types of the conversion tests: a V3 with three rockets that
/// regrow after 5 frames, and the stock fixture's V3 (one rocket), CARRIER
/// (three Hornets) and MOBILE (no `Spawns=`).
fn conversion_rules_text() -> String {
    phobos_spawner_rules_text()
        .replace("3=MOBILE\n", "3=MOBILE\n4=V3X\n")
        .replace(
            "[V3ROCKET]\n",
            "[V3X]\nName=Triple V3\nStrength=150\nArmor=light\nSpeed=4\nSight=20\n\
             Primary=V3Launcher\nSpawns=V3ROCKET\nSpawnsNumber=3\nSpawnRegenRate=5\n\
             SpawnReloadRate=0\n\n[V3ROCKET]\n",
        )
}

fn conversion_scene(text: &str, from: &str) -> (Simulation, RuleSet, u64) {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(text))
        .expect("conversion rules should parse");
    let mut sim = flat_sim();
    let unit = sim
        .spawn_object(from, "Americans", 10, 10, 0, &rules)
        .expect("spawn the spawner");
    (sim, rules, unit)
}

fn convert(sim: &mut Simulation, rules: &RuleSet, unit: u64, to: &str) {
    let target = crate::rules::superweapon_type::DeliveryType {
        category: crate::rules::object_type::ObjectCategory::Vehicle,
        id: to.to_owned(),
    };
    assert!(sim.convert_techno_type(unit, &target, rules, &mut FrameEffects::default()));
}

fn pool(sim: &Simulation, unit: u64) -> Vec<(Option<u64>, SpawnSlotState)> {
    sim.substrate
        .spawn_manager(unit)
        .expect("the unit keeps a manager")
        .slots()
        .iter()
        .map(|slot| (slot.spawn(), slot.state()))
        .collect()
}

/// Phobos `FootExt::UpdateTypeData`: a V3 with one rocket converted into one
/// with three keeps its rocket, and the two added slots get theirs after the
/// new type's `SpawnRegenRate`.
#[test]
fn a_conversion_with_more_spawns_adds_slots_that_fill() {
    let (mut sim, rules, unit) = conversion_scene(&conversion_rules_text(), "V3");
    let rocket = pool(&sim, unit)[0].0;
    convert(&mut sim, &rules, unit, "V3X");
    assert_eq!(
        pool(&sim, unit),
        [
            (rocket, SpawnSlotState::ReadyDocked),
            (None, SpawnSlotState::Regenerating),
            (None, SpawnSlotState::Regenerating),
        ]
    );

    let start = sim.session.binary_frame();
    let filled_at = |sim: &mut Simulation, frame: u32| {
        sim.session.set_binary_frame_for_test(start + frame);
        sim.substrate.update_spawn_manager(unit, |manager| {
            manager.set_update_timer_for_test(CdTimer::default());
        });
        spawn_manager_ai(sim, &rules, unit, &mut FrameEffects::default());
        sim.substrate
            .spawn_manager(unit)
            .unwrap()
            .count_docked_spawns()
    };
    assert_eq!(filled_at(&mut sim, 4), 1, "the regeneration is not over");
    assert_eq!(filled_at(&mut sim, 5), 3, "every added slot holds a rocket");
    let manager = sim.substrate.spawn_manager(unit).unwrap();
    assert!(manager.slots().iter().all(|slot| slot.is_missile_spawn()));
}

/// Fewer spawns: the excess slots leave from the end with their children.
#[test]
fn a_conversion_with_fewer_spawns_removes_the_last_slots() {
    let (mut sim, rules, unit) = conversion_scene(&conversion_rules_text(), "V3X");
    let before = pool(&sim, unit);
    assert_eq!(before.len(), 3);
    convert(&mut sim, &rules, unit, "V3");
    assert_eq!(pool(&sim, unit), before[..1]);
    for (child, _) in &before[1..] {
        assert!(
            !sim.substrate.entities.is_object_alive(child.unwrap()),
            "a docked child leaves with its slot"
        );
    }
}

/// Another `Spawns=` type: the old pool dies and a full one replaces it.
/// A type that had none gets the constructor's pool as well.
#[test]
fn a_conversion_to_another_spawn_type_builds_a_full_pool() {
    for from in ["V3", "MOBILE"] {
        let (mut sim, rules, unit) = conversion_scene(&conversion_rules_text(), from);
        let old = sim
            .substrate
            .spawn_manager(unit)
            .and_then(|manager| manager.slots()[0].spawn());
        convert(&mut sim, &rules, unit, "CARRIER");
        let slots = pool(&sim, unit);
        assert_eq!(slots.len(), 3, "{from}");
        for (child, state) in slots {
            assert_eq!(state, SpawnSlotState::ReadyDocked, "{from}");
            let child = sim.substrate.entities.get(child.unwrap()).unwrap();
            assert_eq!(sim.interner.resolve(child.type_ref()), "HORNET");
            assert_eq!(child.seldom.spawn_owner_id.owner(), Some(unit));
        }
        if let Some(old) = old {
            assert!(!sim.substrate.entities.is_object_alive(old), "{from}");
        }
    }
}

/// A type without `Spawns=`: the docked children stay, the ones that are
/// out are lost, and the target is dropped.
#[test]
fn a_conversion_without_spawns_loses_only_the_launched_children() {
    let (mut sim, rules, unit) = conversion_scene(&conversion_rules_text(), "V3X");
    let before = pool(&sim, unit);
    let target = sim
        .spawn_object("TARGET", "Yuri", 20, 20, 0, &rules)
        .expect("spawn target");
    sim.substrate.update_spawn_manager(unit, |manager| {
        manager.set_current_target_for_test(Some(TargetKind::Entity(target)));
        manager.slots_mut_for_test()[1].set_state_for_test(SpawnSlotState::KamikazeWait);
    });
    convert(&mut sim, &rules, unit, "MOBILE");
    assert_eq!(
        pool(&sim, unit),
        [before[0], (None, SpawnSlotState::Regenerating), before[2],]
    );
    let launched = before[1].0.unwrap();
    assert!(!sim.substrate.entities.is_object_alive(launched));
    let manager = sim.substrate.spawn_manager(unit).unwrap();
    assert_eq!(manager.current_target(), None);
}

/// Ares alone converts the type and leaves the pool.
#[test]
fn a_conversion_without_phobos_keeps_the_old_pool() {
    let text = conversion_rules_text().replace("Phobos=yes\n", "");
    let (mut sim, rules, unit) = conversion_scene(&text, "V3");
    assert!(!rules.phobos());
    let before = pool(&sim, unit);
    convert(&mut sim, &rules, unit, "V3X");
    assert_eq!(pool(&sim, unit), before);
}

#[test]
fn phobos_spawner_rules_read_scalars_queue_and_initial_count() {
    let text = conversion_rules_text()
        .replace("SpawnsNumber=3\nSpawnRegenRate=600", "SpawnsNumber=3\nSpawnRegenRate=600\nInitialSpawnsNumber=2\nSpawner.LimitRange=yes\nSpawner.ExtraLimitRange=2\nSpawner.DelayFrames=7\nSpawner.AttackImmediately=yes\nSpawner.UseTurretFacing=yes\nSpawner.RecycleRange=1.5\nSpawner.RecycleCoord=1,2,3\nSpawner.RecycleOnTurret=yes\nPromote.IncludeSpawns=yes\nSpawns.Queue=HORNET,BOGUS,V3ROCKET")
        .replace(
            "Spawns=HORNET\nSpawnsNumber=3\nSpawnRegenRate=600",
            "Spawns=HORNET\nSpawnsNumber=3\nSpawnRegenRate=600",
        );
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&text))
        .expect("Phobos spawner rules should parse");
    let object = rules
        .object_in_category(
            crate::rules::object_type::ObjectCategory::Vehicle,
            "CARRIER",
        )
        .expect("CARRIER");
    let spawner = &object.phobos_spawner;
    assert!(spawner.limit_range);
    assert_eq!(spawner.extra_limit_range, 2);
    assert_eq!(spawner.delay_frames, Some(7));
    assert_eq!(spawner.attack_immediately, Some(true));
    assert_eq!(spawner.use_turret_facing, Some(true));
    assert_eq!(spawner.recycle_range, Some(384));
    assert_eq!(spawner.recycle_coord, [1, 2, 3]);
    assert_eq!(spawner.recycle_on_turret, Some(true));
    assert_eq!(spawner.promote_include_spawns, Some(true));
    assert_eq!(spawner.initial_spawns_number, Some(2));
    assert_eq!(spawner.spawns_queue, ["HORNET", "V3ROCKET"]);
}

#[test]
fn phobos_spawns_queue_filter_initial_and_refill_order() {
    use crate::sim::spawn_manager::{
        intern_spawn_queue_names, queue_initial_type_names, queue_refill_type_names,
    };
    let rules = phobos_spawner_rules();
    let stock = make_spawner_rules();
    let mut interner = crate::sim::intern::StringInterner::new();
    let names = vec![
        "HORNET".to_owned(),
        "BOGUS".to_owned(),
        "V3ROCKET".to_owned(),
    ];
    let queue = intern_spawn_queue_names(&names, &rules, &mut interner);
    assert_eq!(
        queue
            .iter()
            .map(|id| interner.resolve(*id))
            .collect::<Vec<_>>(),
        ["HORNET", "V3ROCKET"]
    );
    let default = interner.intern("HORNET");
    let mut expect_initial = |rules: &RuleSet, index: usize, want: &str| {
        let id = queue_initial_type_names(&names, rules, &mut interner, index, default);
        assert_eq!(interner.resolve(id), want);
    };
    expect_initial(&rules, 0, "HORNET");
    expect_initial(&rules, 1, "V3ROCKET");
    expect_initial(&rules, 2, "HORNET");
    expect_initial(&stock, 0, "HORNET");

    let hornet = interner.intern("HORNET");
    let rocket = interner.intern("V3ROCKET");
    let invalid_first = vec!["BOGUS".to_owned(), "V3ROCKET".to_owned()];
    assert_eq!(
        queue_refill_type_names(&invalid_first, &rules, &mut interner, &[], default),
        rocket,
        "invalid names are skipped when the queue refills"
    );
    assert_eq!(
        queue_refill_type_names(
            &names,
            &rules,
            &mut interner,
            &[Some(rocket), Some(hornet)],
            default
        ),
        hornet,
        "every queued type is already out, so Spawns= supplies the default"
    );
    assert_eq!(
        queue_refill_type_names(&names, &rules, &mut interner, &[Some(rocket)], default),
        hornet
    );
    assert_eq!(
        queue_refill_type_names(&names, &rules, &mut interner, &[Some(hornet)], default),
        rocket
    );
    assert_eq!(
        queue_refill_type_names(&invalid_first, &stock, &mut interner, &[], default),
        default,
        "Phobos off ignores the queue when refilling"
    );
}

#[test]
fn phobos_initial_spawns_number_and_queue_shape_the_constructed_pool() {
    let text = conversion_rules_text()
        .replace("2=HORNET\n", "2=HORNET\n4=HORNET2\n")
        .replace(
            "[HORNET]\nName=Hornet\n",
            "[HORNET2]\nName=Hornet Two\nStrength=75\nArmor=light\nSpeed=12\n\
             Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Fly\n\
             Spawned=yes\nPrimary=HornetBomb\nAmmo=1\n\n[HORNET]\nName=Hornet\n",
        )
        .replace(
            "Spawns=HORNET\nSpawnsNumber=3",
            "Spawns=HORNET\nSpawnsNumber=3\nInitialSpawnsNumber=2\n\
             Spawns.Queue=HORNET2,BOGUS,HORNET",
        );
    let (sim, _rules, unit) = conversion_scene(&text, "CARRIER");
    let slots = pool(&sim, unit);
    assert_eq!(slots.len(), 3);
    assert_eq!(slots[0].1, SpawnSlotState::ReadyDocked);
    assert_eq!(slots[1].1, SpawnSlotState::ReadyDocked);
    assert_eq!(slots[2], (None, SpawnSlotState::Regenerating));
    let child_type = |id: u64| {
        sim.interner
            .resolve(sim.substrate.entities.get(id).unwrap().type_ref())
    };
    assert_eq!(child_type(slots[0].0.unwrap()), "HORNET2");
    assert_eq!(child_type(slots[1].0.unwrap()), "HORNET");
}

#[test]
fn phobos_attack_immediately_keeps_the_launch_cell_and_commences_attack() {
    use crate::sim::mission::{MissionId, MissionType};
    for (flag, attack_now) in [("", false), ("Spawner.AttackImmediately=yes\n", true)] {
        let text = phobos_spawner_rules_text().replace(
            "SpawnReloadRate=150",
            &format!("SpawnReloadRate=150\n{flag}"),
        );
        let (mut sim, rules, carrier, target) = carrier_scene(&text);
        sim.substrate.update_spawn_manager(carrier, |manager| {
            manager.set_current_target_for_test(Some(TargetKind::Entity(target)));
            manager.set_mode_for_test(SpawnManagerMode::Launching);
            manager.set_update_timer_for_test(CdTimer::default());
            manager.set_spawn_timer_for_test(CdTimer::default());
        });
        spawn_manager_ai(&mut sim, &rules, carrier, &mut FrameEffects::default());
        let manager = sim.substrate.spawn_manager(carrier).unwrap();
        assert_eq!(manager.slots()[0].state(), SpawnSlotState::InFlight);
        let child = manager.slots()[0].spawn().expect("launched Hornet");
        let entity = sim.substrate.entities.get(child).unwrap();
        let destination = entity
            .navigation
            .nav_com()
            .expect("the launch assigns a destination");
        assert!(
            matches!(destination, NavTargetRef::Cell { .. }),
            "the launch-cell destination is kept with AttackImmediately={attack_now}"
        );
        let mission = sim.substrate.entities.mission(child).unwrap();
        assert_eq!(
            entity.mission_leaf.aircraft_returning_from_attack_run(),
            !attack_now,
            "AttackImmediately's hook 0x6B7600 clears the launch's +0x6D5 byte"
        );
        if attack_now {
            assert_eq!(
                mission.current(),
                MissionId::from_known(MissionType::Attack)
            );
        } else {
            assert_eq!(mission.queued(), MissionId::from_known(MissionType::Move));
            assert_ne!(
                mission.current(),
                MissionId::from_known(MissionType::Attack)
            );
        }
    }
}

#[test]
fn phobos_spawner_delay_frames_overrides_only_the_parents_launch_delay() {
    for (flag, expected, expected_state) in [
        ("", 20, SpawnSlotState::InFlight),
        ("Spawner.DelayFrames=7\n", 7, SpawnSlotState::InFlight),
        // A negative delay is already expired on the same frame, so the
        // Launching pass fires every docked slot before manager_status.
        ("Spawner.DelayFrames=-5\n", -5, SpawnSlotState::Attacking),
    ] {
        let text = phobos_spawner_rules_text().replace(
            "SpawnReloadRate=150",
            &format!("SpawnReloadRate=150\n{flag}"),
        );
        let (mut sim, rules, carrier, target) = carrier_scene(&text);
        sim.substrate.update_spawn_manager(carrier, |manager| {
            manager.set_current_target_for_test(Some(TargetKind::Entity(target)));
            manager.set_mode_for_test(SpawnManagerMode::Launching);
            manager.set_update_timer_for_test(CdTimer::default());
            manager.set_spawn_timer_for_test(CdTimer::default());
        });
        spawn_manager_ai(&mut sim, &rules, carrier, &mut FrameEffects::default());
        let frame = sim.session.binary_frame() as i32;
        let manager = sim.substrate.spawn_manager(carrier).unwrap();
        assert_eq!(manager.slots()[0].state(), expected_state);
        assert_eq!(manager.spawn_timer(), CdTimer::started(frame, expected));
        assert_eq!(
            manager.update_timer(),
            CdTimer::started(frame, expected.min(10))
        );
    }
}

#[test]
fn phobos_spawner_limit_range_drops_a_target_beyond_the_weapon_range() {
    // Carrier at (20,20) and target at (34,20): 14 cells apart. The fixture's
    // HornetLauncher is shortened to 5 cells, so ExtraLimitRange decides
    // whether the target at 14 cells is inside the configured range.
    let base_text = phobos_spawner_rules_text().replace(
        "[HornetLauncher]\nDamage=1\nROF=150\nRange=25",
        "[HornetLauncher]\nDamage=1\nROF=150\nRange=5",
    );
    for (flag, target_kept) in [
        ("", true),
        ("Spawner.LimitRange=yes\n", false),
        ("Spawner.LimitRange=yes\nSpawner.ExtraLimitRange=10\n", true),
    ] {
        let text = base_text.replace(
            "SpawnReloadRate=150",
            &format!("SpawnReloadRate=150\n{flag}"),
        );
        let (mut sim, rules, carrier, target) = carrier_scene(&text);
        sim.substrate.update_spawn_manager(carrier, |manager| {
            manager.set_current_target_for_test(Some(TargetKind::Entity(target)));
            manager.set_mode_for_test(SpawnManagerMode::Launching);
            manager.set_update_timer_for_test(CdTimer::default());
            manager.set_spawn_timer_for_test(CdTimer::default());
        });
        spawn_manager_ai(&mut sim, &rules, carrier, &mut FrameEffects::default());
        let manager = sim.substrate.spawn_manager(carrier).unwrap();
        if target_kept {
            assert_eq!(
                manager.current_target(),
                Some(TargetKind::Entity(target)),
                "target stays in range with {flag:?}"
            );
        } else {
            assert_eq!(
                manager.current_target(),
                None,
                "far target dropped with {flag:?}"
            );
            assert_eq!(manager.queued_target(), None);
            assert_eq!(manager.mode(), SpawnManagerMode::Idle);
        }
    }
}

#[test]
fn phobos_spawner_use_turret_facing_launches_on_the_barrel_facing() {
    for (flag, turret, expected_dir) in [
        ("", true, 32u8),
        ("Spawner.UseTurretFacing=yes\n", true, 128u8),
        ("Spawner.UseTurretFacing=yes\n", false, 32u8),
    ] {
        let text = phobos_spawner_rules_text()
            .replace(
                "Primary=HornetLauncher",
                if turret {
                    "Primary=HornetLauncher\nTurret=yes"
                } else {
                    "Primary=HornetLauncher"
                },
            )
            .replace(
                "SpawnReloadRate=150",
                &format!("SpawnReloadRate=150\n{flag}"),
            );
        let (mut sim, rules, carrier, target) = carrier_scene(&text);
        sim.substrate
            .entities
            .body_facing_mut_for_test(carrier)
            .unwrap()
            .snap(0x2000, 0);
        sim.substrate
            .entities
            .get_mut(carrier)
            .unwrap()
            .barrel_facing = Some(crate::sim::movement::FacingClass::new(0x8000, 0));
        sim.substrate.update_spawn_manager(carrier, |manager| {
            manager.set_current_target_for_test(Some(TargetKind::Entity(target)));
            manager.set_mode_for_test(SpawnManagerMode::Launching);
            manager.set_update_timer_for_test(CdTimer::default());
            manager.set_spawn_timer_for_test(CdTimer::default());
        });
        spawn_manager_ai(&mut sim, &rules, carrier, &mut FrameEffects::default());
        let child = sim.substrate.spawn_manager(carrier).unwrap().slots()[0]
            .spawn()
            .expect("launched Hornet");
        let frame = sim.session.binary_frame();
        let facing = sim
            .substrate
            .entities
            .body_facing_dir(child, frame)
            .expect("launched Hornet facing");
        assert_eq!(
            facing, expected_dir,
            "launch facing with {flag:?}, Turret={turret}"
        );
    }
}

#[test]
fn phobos_promote_include_spawns_adds_the_rank_gap_to_every_child() {
    use crate::util::native_x87::NativeF32Bits;
    for (flag, expected) in [
        ("", [0.25f32, 2.0f32, 1.0f32]),
        ("Promote.IncludeSpawns=yes\n", [1.25f32, 2.0f32, 1.25f32]),
    ] {
        let text = phobos_spawner_rules_text().replace(
            "SpawnReloadRate=150",
            &format!("SpawnReloadRate=150\n{flag}"),
        );
        let (mut sim, rules, carrier, _target) = carrier_scene(&text);
        let children: Vec<u64> = sim
            .substrate
            .spawn_manager(carrier)
            .unwrap()
            .slots()
            .iter()
            .filter_map(|slot| slot.spawn())
            .collect();
        assert_eq!(children.len(), 3);
        sim.substrate
            .entities
            .get_mut(carrier)
            .unwrap()
            .veterancy
            .set_raw_for_test(NativeF32Bits::from_bits(1.25f32.to_bits()));
        for (child, value) in children.iter().zip([0.25f32, 2.0f32, 1.0f32]) {
            sim.substrate
                .entities
                .get_mut(*child)
                .unwrap()
                .veterancy
                .set_raw_for_test(NativeF32Bits::from_bits(value.to_bits()));
        }
        sim.substrate.update_spawn_manager(carrier, |manager| {
            manager.set_update_timer_for_test(CdTimer::default());
        });
        spawn_manager_ai(&mut sim, &rules, carrier, &mut FrameEffects::default());
        for (child, value) in children.iter().zip(expected) {
            let raw = sim.substrate.entities.get(*child).unwrap().veterancy.raw();
            assert_eq!(raw.bits(), value.to_bits(), "child veterancy with {flag:?}");
        }
    }
}

#[test]
fn phobos_promote_include_spawns_clamps_to_veteran_cap_and_skips_higher_children() {
    use crate::util::native_x87::NativeF32Bits;
    let text = phobos_spawner_rules_text()
        .replace(
            "[General]\nPhobos=yes\n",
            "[General]\nPhobos=yes\nVeteranCap=1.0\n",
        )
        .replace(
            "SpawnReloadRate=150",
            "SpawnReloadRate=150\nPromote.IncludeSpawns=yes\n",
        );
    let (mut sim, rules, carrier, _target) = carrier_scene(&text);
    let children: Vec<u64> = sim
        .substrate
        .spawn_manager(carrier)
        .unwrap()
        .slots()
        .iter()
        .filter_map(|slot| slot.spawn())
        .collect();
    assert_eq!(children.len(), 3);
    sim.substrate
        .entities
        .get_mut(carrier)
        .unwrap()
        .veterancy
        .set_raw_for_test(NativeF32Bits::from_bits(1.25f32.to_bits()));
    for (child, value) in children.iter().zip([0.1f32, 0.7f32, 1.5f32]) {
        sim.substrate
            .entities
            .get_mut(*child)
            .unwrap()
            .veterancy
            .set_raw_for_test(NativeF32Bits::from_bits(value.to_bits()));
    }
    sim.substrate.update_spawn_manager(carrier, |manager| {
        manager.set_update_timer_for_test(CdTimer::default());
    });
    spawn_manager_ai(&mut sim, &rules, carrier, &mut FrameEffects::default());
    let values: Vec<f32> = children
        .iter()
        .map(|child| {
            sim.substrate
                .entities
                .get(*child)
                .unwrap()
                .veterancy
                .raw()
                .bits()
        })
        .map(f32::from_bits)
        .collect();
    assert_eq!(values, [1.0, 1.0, 1.5]);
}

#[test]
fn phobos_spawner_recycle_range_decides_whether_a_returning_hornet_docks() {
    use crate::sim::movement::ground_pose::position_world_coord;
    for (flag, should_recycle) in [
        ("", false),
        ("Spawner.RecycleRange=2.5\n", false),
        ("Spawner.RecycleRange=4\n", true),
    ] {
        let text = phobos_spawner_rules_text().replace(
            "SpawnReloadRate=150",
            &format!("SpawnReloadRate=150\n{flag}"),
        );
        let (mut sim, rules, carrier, _target) = carrier_scene(&text);
        let child = sim.substrate.spawn_manager(carrier).unwrap().slots()[0]
            .spawn()
            .expect("docked Hornet");
        {
            let child_entity = sim.substrate.entities.get_mut(child).unwrap();
            child_entity.position.set_rx_for_test(23);
            child_entity.position.set_ry_for_test(20);
            child_entity
                .position
                .set_sub_x_for_test(SimFixed::from_num(128));
            child_entity
                .position
                .set_sub_y_for_test(SimFixed::from_num(128));
        }
        let owner_before = {
            let owner = sim.substrate.entities.get(carrier).unwrap();
            position_world_coord(&owner.position)
        };
        sim.substrate.update_spawn_manager(carrier, |manager| {
            manager.set_update_timer_for_test(CdTimer::default());
            manager.slots_mut_for_test()[0].set_state_for_test(SpawnSlotState::ComingHome);
        });
        spawn_manager_ai(&mut sim, &rules, carrier, &mut FrameEffects::default());
        let state = sim.substrate.spawn_manager(carrier).unwrap().slots()[0].state();
        let child_position = {
            let child_entity = sim.substrate.entities.get(child).unwrap();
            position_world_coord(&child_entity.position)
        };
        if should_recycle {
            assert_eq!(state, SpawnSlotState::Reloading, "docks with {flag:?}");
            assert_eq!(
                child_position, owner_before,
                "the recycled Hornet moves onto its carrier with {flag:?}"
            );
            assert!(sim.substrate.entities.in_limbo(child));
        } else {
            assert_eq!(state, SpawnSlotState::ComingHome, "stays out with {flag:?}");
            assert_eq!(child_position.x, 23 * 256 + 128);
            assert_eq!(child_position.y, 20 * 256 + 128);
        }
    }
}

#[test]
fn phobos_spawner_recycle_coord_and_anim_apply_on_docking() {
    let text = format!(
        "{}[Animations]\n0=RECYCLE_A\n1=RECYCLE_B\n",
        phobos_spawner_rules_text()
    )
    .replace(
        "SpawnReloadRate=150",
        "SpawnReloadRate=150\nSpawner.RecycleRange=2.5\n\
         Spawner.RecycleCoord=256,0,0\nSpawner.RecycleAnim=RECYCLE_A,RECYCLE_B\n",
    );
    let (mut sim, mut rules, carrier, _target) = carrier_scene(&text);
    {
        use crate::rules::art_data::ArtRegistry;
        use crate::rules::ini_parser::IniFile;
        let art_ini = IniFile::from_str(
            "[RECYCLE_A]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n\
             [RECYCLE_B]\nStart=0\nRate=900\nEnd=1\nLoopCount=1\n",
        );
        let mut art = ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("RECYCLE_A", 2);
        art.bind_anim_frame_count_for_test("RECYCLE_B", 2);
        rules.install_art_fixture(art);
    }
    // Face east so RecycleCoord's 256-lepton (one cell) Forward offset lands
    // at (21, 20), two cells from the Hornet at (23, 20); without the offset
    // the carrier centre is three cells away and the 2.5-cell range refuses
    // docking.
    sim.substrate
        .entities
        .body_facing_mut_for_test(carrier)
        .unwrap()
        .snap(0x4000, 0);
    let child = sim.substrate.spawn_manager(carrier).unwrap().slots()[0]
        .spawn()
        .expect("docked Hornet");
    {
        let child_entity = sim.substrate.entities.get_mut(child).unwrap();
        child_entity.position.set_rx_for_test(23);
        child_entity.position.set_ry_for_test(20);
        child_entity
            .position
            .set_sub_x_for_test(SimFixed::from_num(128));
        child_entity
            .position
            .set_sub_y_for_test(SimFixed::from_num(128));
    }
    let anims_before: Vec<crate::sim::anim_class::AnimId> =
        sim.anims().map(|(&id, _)| id).collect();
    sim.substrate.update_spawn_manager(carrier, |manager| {
        manager.set_update_timer_for_test(CdTimer::default());
        manager.slots_mut_for_test()[0].set_state_for_test(SpawnSlotState::ComingHome);
    });
    spawn_manager_ai(&mut sim, &rules, carrier, &mut FrameEffects::default());
    assert_eq!(
        sim.substrate.spawn_manager(carrier).unwrap().slots()[0].state(),
        SpawnSlotState::Reloading,
        "RecycleCoord moves the dock point one forward cell (256 leptons), within 2.5 cells of the Hornet"
    );
    let spawned: Vec<String> = sim
        .anims()
        .filter(|(id, _)| !anims_before.contains(id))
        .map(|(_, anim)| sim.interner.resolve(anim.type_id).to_owned())
        .collect();
    assert_eq!(spawned.len(), 1, "RecycleAnim spawns one animation");
    assert!(
        spawned[0] == "RECYCLE_A" || spawned[0] == "RECYCLE_B",
        "RecycleAnim picks a registered list entry, got {:?}",
        spawned
    );
}

#[test]
fn phobos_recycle_coord_applies_to_ares_high_flying_carrier_recall() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let text = phobos_spawner_rules_text().replace(
        "SpawnReloadRate=150",
        "SpawnReloadRate=150\nSpawner.RecycleCoord=256,0,0\nSpawner.RecycleRange=2.5\n",
    );
    let (mut sim, rules, carrier, target) = carrier_scene(&text);
    sim.substrate
        .entities
        .get_mut(carrier)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(800));
    sim.substrate
        .entities
        .body_facing_mut_for_test(carrier)
        .unwrap()
        .snap(0x4000, 0);
    sim.substrate.update_spawn_manager(carrier, |manager| {
        manager.set_current_target_for_test(Some(TargetKind::Entity(target)));
        manager.set_mode_for_test(SpawnManagerMode::Launching);
        manager.set_update_timer_for_test(CdTimer::default());
        manager.set_spawn_timer_for_test(CdTimer::default());
    });
    spawn_manager_ai(&mut sim, &rules, carrier, &mut FrameEffects::default());
    let child = sim.substrate.spawn_manager(carrier).unwrap().slots()[0]
        .spawn()
        .expect("launched Hornet");
    sim.substrate.update_spawn_manager(carrier, |manager| {
        manager.set_current_target_for_test(None);
        manager.set_queued_target_for_test(None);
        manager.set_mode_for_test(SpawnManagerMode::Returning);
        manager.set_update_timer_for_test(CdTimer::default());
        manager.set_spawn_timer_for_test(CdTimer::default());
        manager.slots_mut_for_test()[0].set_state_for_test(SpawnSlotState::InFlight);
    });
    spawn_manager_ai(&mut sim, &rules, carrier, &mut FrameEffects::default());
    let carrier_pos = crate::sim::movement::ground_pose::position_world_coord(
        &sim.substrate.entities.get(carrier).unwrap().position,
    );
    let entity = sim.substrate.entities.get(child).unwrap();
    let destination = entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.fly_runtime())
        .expect("Hornet Fly locomotor")
        .destination();
    assert_eq!(
        (destination.x, destination.y),
        (carrier_pos.x + 256, carrier_pos.y),
        "RecycleCoord's forward offset applies to the Ares high-flying carrier recall while SpawnOwner remains the destination object"
    );
}
