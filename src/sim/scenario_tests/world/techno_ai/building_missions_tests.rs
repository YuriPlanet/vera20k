//! Native evidence for [`super`]: `tools/spatial_oracle/building_guard_attack.json`
//! replayed through the Rust handlers and, for its cadence rows, through the
//! production frame; the retail inputs that keep the module's dormant arms
//! dormant; and retail Dustbowl runs of a Pillbox and a Sentry Gun through
//! the production frame (ignored: they need the retail install).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::*;
use crate::sim::combat::combat_weapon;
use crate::sim::combat::receiver_fixture::with_building_fire_stub;
use crate::sim::combat::BuildingShot;
use crate::sim::world::techno_ai::building_missions::*;
use crate::map::resolved_terrain::test_flat_ground_grid;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::rules::ini_parser::IniFile;
use crate::sim::game_entity::GameEntity;
use crate::sim::combat::burst::WeaponBurst;
use crate::sim::mission::MissionDispatchTimer;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::rng::SimRng;
use crate::sim::world::world_spawn::building_enter_idle_mode;
#[cfg(any(test, feature = "test-support"))]

#[path = "building_wall_target_tests.rs"]
mod wall_targets;

/// The oracle fixture's frame.
pub(super) const FRAME: u32 = 200;

/// GetFireError's codes by number, as the oracle's rows name them.
pub(super) const CODES: [FireError; 12] = [
    FireError::Ok,
    FireError::Ammo,
    FireError::Facing,
    FireError::Rearm,
    FireError::Rotating,
    FireError::Illegal,
    FireError::Cant,
    FireError::Moving,
    FireError::Range,
    FireError::Cloaked,
    FireError::Busy,
    FireError::MustDeploy,
];

fn golden() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/building_guard_attack.json")
}

fn rows<'a>(golden: &'a Value, set: &str) -> &'a [Value] {
    golden[set].as_array().unwrap()
}

/// The oracle's MissionControl rates (Guard `.030` and the row's AARate,
/// Sticky and Attack `.016`) and a building for each handler arm. `DEF`
/// cannot passive-acquire, so a cadence row's target comes only from its
/// events, as in the oracle; `SHED` is the unarmed enemy they aim at.
fn rules(guard_aa_rate: &str, rof: u32) -> RuleSet {
    rules_with_turret(guard_aa_rate, rof, false)
}

fn rules_with_turret(guard_aa_rate: &str, rof: u32, has_turret: bool) -> RuleSet {
    rules_with_turret_phobos(guard_aa_rate, rof, has_turret, false)
}

fn deploy_fire_rules() -> RuleSet {
    rules_with_turret_phobos(".016", 20, false, true)
}

fn rules_with_turret_phobos(
    guard_aa_rate: &str,
    rof: u32,
    has_turret: bool,
    phobos: bool,
) -> RuleSet {
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nPhobos={}\n\
         [Guard]\nRate=.030\nAARate={guard_aa_rate}\n\
         [Sticky]\nRate=.016\nAARate=.016\n\
         [Attack]\nRate=.016\nAARate=.016\n\
         [InfantryTypes]\n0=PAX\n\
         [VehicleTypes]\n0=YTNK\n\
         [BuildingTypes]\n0=DEF\n1=TDEF\n2=EMPDEF\n3=AADEF\n4=PDEF\n5=HUT\n6=DEPOT\n\
         7=FACTORY\n8=SHED\n9=DFIRE\n10=DFIRE_ONCE\n11=DFIRE_ILL\n\
         12=DFIRE_LOADED\n13=DFIRE_ABSORB\n14=DFIRE_SELECT\n15=DFIRE_2X2\n\
         16=DFIRE_UNIT_ABSORB\n\
         [DEF]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=Gun\n\
         CanPassiveAquire=no\nTurret={has_turret}\n\
         [PAX]\nStrength=100\nSpeed=4\nLocomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\n\
         [YTNK]\nStrength=1000\nSpeed=6\nLocomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n\
         [DFIRE]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=SlowGun\n\
         CanPassiveAquire=no\nDeployFire=yes\nDeployFireWeapon=0\nDeployFireDelay=3\n\
         [DFIRE_ONCE]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=OnceGun\n\
         CanPassiveAquire=no\nDeployFire=yes\nDeployFireWeapon=0\nDeployFireDelay=3\n\
         [DFIRE_ILL]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=SlowGun\n\
         CanPassiveAquire=no\nCanBeOccupied=yes\nDeployFire=yes\nDeployFireWeapon=0\nDeployFireDelay=3\n\
         [DFIRE_LOADED]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=SlowGun\n\
         CanPassiveAquire=no\nPassengers=2\nDeployFire=yes\nDeployFireWeapon=0\nDeployFireDelay=3\n\
         [DFIRE_ABSORB]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=SlowGun\n\
         CanPassiveAquire=no\nPassengers=2\nSizeLimit=15\nInfantryAbsorb=yes\n\
         DeployFire=yes\nDeployFireWeapon=0\nDeployFireDelay=3\n\
         [DFIRE_SELECT]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=SlowGun\nSecondary=Gun\n\
         LandTargeting=2\nCanPassiveAquire=no\nDeployFire=yes\nDeployFireWeapon=-1\nDeployFireDelay=3\n\
         [DFIRE_2X2]\nStrength=1000\nArmor=concrete\nFoundation=2x2\nPrimary=SlowGun\n\
         CanPassiveAquire=no\nDeployFire=yes\nDeployFireWeapon=0\nDeployFireDelay=3\n\
         [DFIRE_UNIT_ABSORB]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=SlowGun\n\
         CanPassiveAquire=no\nPassengers=2\nSizeLimit=15\nUnitAbsorb=yes\n\
         DeployFire=yes\nDeployFireWeapon=0\nDeployFireDelay=3\n\
         [TDEF]\nImage=TDEFART\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=Gun\n\
         Turret=yes\nROT=5\n\
         [EMPDEF]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=Gun\nEMPulseCannon=yes\n\
         [AADEF]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=Flak\n\
         [PDEF]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=Gun\nPowered=yes\n\
         Power=-50\n\
         [HUT]\nStrength=1000\nArmor=wood\nFoundation=2x2\nHasStupidGuardMode=no\n\
         [DEPOT]\nStrength=1000\nArmor=wood\nFoundation=2x2\nUnitRepair=yes\n\
         HasStupidGuardMode=no\n\
         [FACTORY]\nStrength=1000\nArmor=wood\nFoundation=2x2\nWeaponsFactory=yes\n\
         HasStupidGuardMode=no\n\
         [SHED]\nStrength=1000\nArmor=wood\nFoundation=1x1\n\
         [SlowGun]\nDamage=10\nROF=200\nRange=6\nProjectile=Shell\nWarhead=AP\n\
         [OnceGun]\nDamage=10\nROF=200\nRange=6\nProjectile=Shell\nWarhead=AP\nFireOnce=yes\n\
         [Gun]\nDamage=10\nROF={rof}\nRange=6\nProjectile=Shell\nWarhead=AP\n\
         [Flak]\nDamage=10\nROF={rof}\nRange=6\nProjectile=FlakShell\nWarhead=AP\n\
         [Shell]\nAG=yes\n\
         [FlakShell]\nAA=yes\nAG=no\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        phobos
    )))
    .unwrap()
}

/// A building of `kind` at (5, 5) and an enemy `SHED` at `target_cell`, on a
/// flat map, at the oracle's frame.
pub(super) fn fixture(
    rules: &RuleSet,
    kind: &str,
    target_cell: (u16, u16),
) -> (Simulation, u64, u64) {
    let mut sim = Simulation::new();
    sim.install_resolved_terrain_for_new_map(test_flat_ground_grid(16),
    );
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let building = sim.spawn_object(kind, "Americans", 5, 5, 0, rules).unwrap();
    let target = sim
        .spawn_object("SHED", "Russians", target_cell.0, target_cell.1, 0, rules)
        .unwrap();
    sim.test_parts_mut().session.set_binary_frame_for_test(FRAME);
    (sim, building, target)
}

pub(super) fn mission_of(name: &str) -> MissionId {
    match name {
        "none" => MissionId::NONE,
        "attack" => MissionId::from_known(MissionType::Attack),
        "guard" => MissionId::from_known(MissionType::Guard),
        "sticky" => MissionId::from_known(MissionType::Sticky),
        "selling" => MissionId::from_known(MissionType::Selling),
        "area_guard" => MissionId::from_known(MissionType::AreaGuard),
        "construction" => MissionId::from_known(MissionType::Construction),
        "wait" => MissionId::from_known(MissionType::Deliberate),
        other => panic!("unexpected mission {other}"),
    }
}

/// The row's mission (+0xAC) and status (+0xBC), with the oracle's start
/// frame, timer and a clear `+0x6DD`.
fn set_mission(sim: &mut Simulation, id: u64, mission: MissionId, status: u32) {
    let (entity, mut hot) = sim
        .test_parts_mut()
        .substrate
        .entities
        .hot_slot_mut_for_test(id)
        .unwrap();
    hot.mission_mut().apply_test_fixture(MissionTestFixture {
        current: mission,
        suspended: MissionId::NONE,
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: status,
        mission_start_frame: FRAME,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::from_raw(FRAME as i32, 0),
    });
    entity.mission_leaf.set_building_ready_latch(0);
}

pub(super) fn aim_at(sim: &mut Simulation, id: u64, target: u64) {
    sim.test_parts_mut()
        .substrate
        .entities
        .attack_target_mut_for_test(id)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(target)));
}

fn ready_latch(sim: &Simulation, id: u64) -> u8 {
    sim.test_parts().substrate
        .entities
        .get(id)
        .unwrap()
        .mission_leaf
        .as_building()
        .unwrap()
        .ready_latch()
}

/// Every `set_target` row through the production setter
/// (`Simulation::assign_target_represented`): BuildingClass::SetTarget keeps a
/// target in range, one its slot-0 weapon cannot aim (none, or an AA
/// projectile) and NULL, and takes none while Selling or not operational.
/// RESIDUAL (module doc): the `artillery_out_of_range` row's undeploy, dormant
/// with retail data ([`retail_building_mission_inputs`]).
#[test]
fn set_target_matches_the_original() {
    let golden = golden();
    let set_target = rows(&golden, "set_target");
    assert_eq!(set_target.len(), 10);
    let rules = rules(".016", 20);
    for row in set_target {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let flag = |key: &str| input[key].as_bool().unwrap_or(false);
        let kind = if !input["armed"].as_bool().unwrap_or(true) {
            "HUT"
        } else if flag("anti_air") {
            "AADEF"
        } else if input["operational"] == false {
            "PDEF"
        } else {
            "DEF"
        };
        let cell = if flag("in_range") { (8, 5) } else { (15, 5) };
        let (mut sim, building, target) = fixture(&rules, kind, cell);
        set_mission(
            &mut sim,
            building,
            mission_of(input["mission"].as_str().unwrap()),
            0,
        );
        if kind == "PDEF" {
            let owner = sim.test_parts_mut().interner.intern("Americans");
            let mut power_state = crate::sim::power_system::PowerState::default();
            power_state.set_total_drain_for_test(100);
            power_state.set_is_low_power_for_test(true);
            sim.test_parts_mut().power_states
                .map_mut_for_test()
                .insert(owner, power_state);
        }
        let requested = (input["args"][0] != 0).then_some(TargetKind::Entity(target));
        sim.assign_target_represented(
            building,
            requested,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        assert_eq!(
            sim.test_parts().substrate.entities.attack_target_of(building),
            row["target"].as_str().map(|_| TargetKind::Entity(target)),
            "{name}"
        );
        assert_eq!(
            building_admits_target(
                &sim.test_parts().substrate.occupancy,
                &sim.test_parts().substrate.entities,
                &sim.test_parts().substrate.spawn_managers,
                &sim.test_parts().bombs,
                &sim.test_parts().substrate.voxel_anims,
                &sim.test_parts().interner,
                &sim.test_parts().terrain_objects,
                &sim.test_parts().session,
                &sim.test_parts().fog,
                &sim.test_parts().house_alliances,
                &sim.test_parts().active_wave_links,
                &sim.test_parts().houses,
                sim.test_parts().map.resolved_terrain.as_ref(),
                sim.test_parts().map.overlay_grid.as_ref(),
                &sim.test_parts().power_states,
                building,
                requested,
                &rules
            ),
            row["target"].is_string() || requested.is_none(),
            "{name} admission"
        );
    }
}

/// The `unlimbo` rows through the port: `Enter_Idle_Mode` (`0x0044D6A0`) on a
/// fresh building with the row's arguments, Scenario-init scope and
/// `0xA8ED6B`. An initial call outside both begins the Construction body and
/// queues Construction; any other begins the Idle body and queues Guard.
/// Neither commences or touches the ready byte, the handler status or the
/// mission timer. A building a convenience spawn places then has its ready
/// byte (Grand_Opening's `+0x6DD`, `0x004467C9`) commence Guard on its first
/// Update, and that Update's Mission_Guard runs at once.
#[test]
fn enter_idle_mode_matches_the_unlimbo_rows() {
    let golden = golden();
    let unlimbo = rows(&golden, "unlimbo");
    assert_eq!(unlimbo.len(), 12);
    let rules = rules(".016", 20);
    for row in unlimbo {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let (mut sim, _, _) = fixture(&rules, "DEF", (15, 5));
        let building = sim.spawn_object_limbo_at_height("DEF", "Americans", 7, 7, 0, 0, &rules)
        .unwrap();
        let before = sim.test_parts().substrate.entities.mission(building).unwrap();
        assert_eq!(before.current(), MissionId::NONE, "{name}");
        assert_eq!(before.queued(), MissionId::NONE, "{name}");
        let initial = input["args"][0] != 0;
        let bypass = input["flag_ed6b"] == 1;
        let enter = |sim: &mut Simulation| {
            if bypass {
                sim.with_buildup_bypass(|sim| {
                    let buildup_bypass = sim.buildup_bypass_for_test();
                    { let __tp = sim.test_parts_mut(); building_enter_idle_mode(
                        &*__tp.substrate.occupancy,
                        __tp.substrate.entities,
            &*__tp.substrate.miners,
                        &*__tp.interner,
                        __tp.object_placement_scope.depth(),
                        buildup_bypass,
                        &*__tp.houses,
                        __tp.map.resolved_terrain.as_ref(),
                        __tp.session.binary_frame(),
                        building,
                        initial,
                        &rules,
                    ) }
                })
            } else {
                let buildup_bypass = sim.buildup_bypass_for_test();
                { let __tp = sim.test_parts_mut(); building_enter_idle_mode(
                    &*__tp.substrate.occupancy,
                    __tp.substrate.entities,
            &*__tp.substrate.miners,
                    &*__tp.interner,
                    __tp.object_placement_scope.depth(),
                    buildup_bypass,
                    &*__tp.houses,
                    __tp.map.resolved_terrain.as_ref(),
                    __tp.session.binary_frame(),
                    building,
                    initial,
                    &rules,
                ) }
            }
        };
        let returned = if input["scenario_init"] == 1 {
            sim.with_object_placement_scope(enter)
        } else {
            enter(&mut sim)
        };
        assert!(!returned, "{name}");
        let int = |key: &str| i32::try_from(row[key].as_i64().unwrap()).unwrap();
        let (entity, hot) = sim.test_parts().substrate.entities.get_with_hot(building).unwrap();
        let mission = hot.mission();
        assert_eq!(entity.building_body_state(), Some(int("bstate")), "{name}");
        assert_eq!(
            entity.queued_building_body_state(),
            Some(int("queued_bstate")),
            "{name}"
        );
        assert_eq!(
            mission.current(),
            mission_of(row["mission"].as_str().unwrap()),
            "{name}"
        );
        let queued = row["queued"]
            .as_str()
            .map_or_else(|| MissionId::from_raw(int("queued")), mission_of);
        assert_eq!(mission.queued(), queued, "{name}");
        assert_eq!(
            i32::from(ready_latch(&sim, building)),
            int("ready"),
            "{name}"
        );
        assert_eq!(
            mission.handler_state(),
            before.handler_state(),
            "{name}"
        );
        assert_eq!(
            mission.dispatch_timer(),
            before.dispatch_timer(),
            "{name}"
        );
    }

    let (mut sim, building, _) = fixture(&rules, "DEF", (15, 5));
    let (entity, hot) = sim.test_parts().substrate.entities.get_with_hot(building).unwrap();
    assert_eq!(hot.mission().current(), MissionId::NONE);
    assert_eq!(hot.mission().queued(), mission_of("guard"));
    assert_eq!(entity.building_body_state(), Some(1));
    assert_eq!(ready_latch(&sim, building), 1);
    let session = &mut sim.test_parts_mut().session;
    session.set_binary_frame_for_test(session.binary_frame() + 1);
    object_ai_visit(&mut sim, building, &rules);
    let mission = sim.test_parts().substrate.entities.mission(building).unwrap();
    assert_eq!(mission.current(), mission_of("guard"));
    assert_eq!(mission.queued(), MissionId::NONE);
    let timer = mission.dispatch_timer();
    assert_eq!(timer.start_frame(), sim.test_parts().session.binary_frame() as i32);
    assert!((14..=16).contains(&timer.delay()), "Guard's AARate delay");
}

/// Phobos `BuildingTypeExt::GuardRetryDelay` (`Ext/BuildingType/Body.cpp:258`)
/// through the hooked armed Guard return (`Ext/Building/Hooks.cpp:1284..1293`,
/// hook `0x4496FB`): a set type key answers the retry frames directly, a range
/// drawing its own jitter and a single value drawing nothing;
/// `[General] BuildingGuardRetryDelay` answers for a type that leaves the key
/// unset. Both replace the stock `AARate` delay and its `Random(0, 2)` draw.
/// A `Phobos=no` game leaves the keys dormant and keeps the stock path.
#[test]
fn guard_retry_delay_replaces_the_aarate_delay() {
    let retry_rules = |type_key: &str, general_key: &str| {
        RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
            "[General]\n{general_key}\
             [Guard]\nRate=.030\nAARate=.016\n\
             [BuildingTypes]\n0=DEF\n1=SHED\n\
             [DEF]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=Gun\n\
             CanPassiveAquire=no\n{type_key}\
             [SHED]\nStrength=1000\nArmor=wood\nFoundation=1x1\n\
             [Gun]\nDamage=10\nROF=20\nRange=6\nProjectile=Shell\nWarhead=AP\n\
             [Shell]\nAG=yes\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )))
        .unwrap()
    };
    let run = |rules: &RuleSet| {
        let (mut sim, building, _) = fixture(rules, "DEF", (15, 5));
        set_mission(&mut sim, building, mission_of("guard"), 0);
        *sim.test_parts_mut().scenario_rng = SimRng::new(4);
        let mut ctx = crate::sim::world::ObjectAiCtx::default();
        let (visit, draws) = crate::sim::rng::trace_draws(|| {
            let __tp = sim.test_parts_owners_mut();
            mission_guard(
                __tp.substrate,
                &*__tp.interner,
                &*__tp.terrain_objects,
                &*__tp.session,
                __tp.scenario_rng,
                __tp.main_rng,
                &*__tp.fog,
                &*__tp.house_alliances,
                __tp.lifecycle_test_events,
                __tp.sound_events,
                &*__tp.houses,
                &*__tp.map,
                &*__tp.super_weapons,
                &*__tp.ares_tunnels,
                building,
                rules,
                &mut ctx,
            )
        });
        sim.apply_call_follow_ups(rules, &mut ctx.effects);
        let delay = match visit {
            GuardVisit::Done(delay) => delay,
            GuardVisit::RateTail => panic!("armed Guard must return its retry delay"),
        };
        (delay, draws.len())
    };

    let ranged_rules = retry_rules("GuardRetryDelay=10,12\n", "");
    assert!(ranged_rules.phobos(), "the type key opens Phobos");
    assert_eq!(
        ranged_rules
            .object("DEF")
            .unwrap()
            .guard_retry_delay()
            .map(|delay| (delay.low, delay.high, delay.values)),
        Some((10, 12, 2))
    );
    let (ranged, drew) = run(&ranged_rules);
    assert!(
        (10..=12).contains(&ranged),
        "a ranged type key draws its own frames: {ranged}"
    );
    assert!(
        drew > 0,
        "a ranged type key draws the Scenario RNG (delay {ranged})"
    );
    let (single, no_draw) = run(&retry_rules("GuardRetryDelay=7\n", ""));
    assert_eq!(single, 7, "a single type value answers directly");
    assert_eq!(no_draw, 0, "the stock `Random(0, 2)` draw is skipped");
    let (fallback, no_draw) = run(&retry_rules("", "BuildingGuardRetryDelay=5\n"));
    assert_eq!(
        fallback, 5,
        "[General] answers for a type that leaves the key unset"
    );
    assert_eq!(no_draw, 0, "the fallback also skips the stock draw");
    let (type_wins, _) = run(&retry_rules(
        "GuardRetryDelay=7\n",
        "BuildingGuardRetryDelay=5\n",
    ));
    assert_eq!(type_wins, 7, "the BuildingType key wins over [General]");

    let (stock, drew) = run(&retry_rules(
        "GuardRetryDelay=7\n",
        "Phobos=no\nBuildingGuardRetryDelay=5\n",
    ));
    assert!(
        (14..=16).contains(&stock),
        "Phobos=no keeps the AARate delay: {stock}"
    );
    assert!(drew > 0, "Phobos=no keeps the stock Scenario draw");
}

fn object_ai_visit(sim: &mut Simulation, id: u64, rules: &RuleSet) {
    sim.object_ai_visit_one(id, Some(rules), &mut ObjectAiCtx::default());
}

/// End of Update: a target out of range of SelectWeapon's weapon is dropped;
/// an aircraft only while it is low.
#[test]
fn the_update_tail_drops_a_target_out_of_range() {
    let rules = rules(".016", 20);
    let (mut sim, building, target) = fixture(&rules, "DEF", (15, 5));
    aim_at(&mut sim, building, target);
    {
    let __tp = sim.test_parts_mut();
    range_drop(
        &*__tp.substrate.occupancy,
        &*__tp.substrate.entities,
        &*__tp.substrate.spawn_managers,
        &*__tp.bombs,
        __tp.substrate.call_follow_ups,
        &*__tp.substrate.voxel_anims,
        &*__tp.interner,
        &*__tp.terrain_objects,
        &*__tp.session,
        &*__tp.fog,
        &*__tp.house_alliances,
        &*__tp.active_wave_links,
        &*__tp.houses,
        __tp.map.resolved_terrain.as_ref(),
        __tp.map.overlay_grid.as_ref(),
        &*__tp.power_states,
        building,
        &rules,
    )
    };
    sim.apply_call_follow_ups_for_test(&rules);
    assert!(
        sim.test_parts()
            .substrate
            .entities
            .attack_target_of(building)
            .is_none()
    );

    let (mut sim, building, target) = fixture(&rules, "DEF", (8, 5));
    aim_at(&mut sim, building, target);
    {
    let __tp = sim.test_parts_mut();
    range_drop(
        &*__tp.substrate.occupancy,
        &*__tp.substrate.entities,
        &*__tp.substrate.spawn_managers,
        &*__tp.bombs,
        __tp.substrate.call_follow_ups,
        &*__tp.substrate.voxel_anims,
        &*__tp.interner,
        &*__tp.terrain_objects,
        &*__tp.session,
        &*__tp.fog,
        &*__tp.house_alliances,
        &*__tp.active_wave_links,
        &*__tp.houses,
        __tp.map.resolved_terrain.as_ref(),
        __tp.map.overlay_grid.as_ref(),
        &*__tp.power_states,
        building,
        &rules,
    )
    };
    sim.apply_call_follow_ups_for_test(&rules);
    assert!(
        sim.test_parts()
            .substrate
            .entities
            .attack_target_of(building)
            .is_some()
    );
}

/// One cadence row's event, applied between frames `k - 1` and `k`: the
/// passive scan's or a detach's TarCom write, or a player's Attack order
/// (Queue_Mission(Attack) with the target).
enum Event {
    Acquire,
    Lose,
    Order,
}

/// Every `cadence` row through the production frame (`advance_tick`): per
/// frame the building's mission, TarCom, `+0x6DD`, dispatch timer and shot.
/// Native: a rearm R shoots every R + 1 frames when even and every R when
/// odd, since Mission_Attack returns 1 after a shot and 2 while it rearms;
/// R = 1 shoots every frame. The oracle answers FireAt with a rearm of exactly
/// the row's ROF, so the replay overwrites the one each shot wrote: GetROF's
/// own `RandomRanged(0, 2)` (`0x006FD09E`) is `combat::rof`'s, pinned by
/// `tools/spatial_oracle/rearm_timer.py`. The first Guard draw is pinned by
/// seeding the Scenario stream with 1 (its first draw is 1, as the oracle
/// fixture's is); a later Guard draw is not, so a row is compared up to the
/// dispatch its delay schedules, and that delay is checked against AARate's
/// 14 plus 0..=2.
#[test]
fn building_dispatch_cadence_matches_the_original() {
    let golden = golden();
    let cadence = rows(&golden, "cadence");
    assert_eq!(cadence.len(), 5);
    let mut shots_compared = 0;
    for row in cadence {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        assert_eq!(input["start"], "map");
        let rules = rules(".016", input["rof"].as_u64().unwrap() as u32);
        let mut sim = Simulation::new();
        sim.install_resolved_terrain_for_new_map(test_flat_ground_grid(16),
        );
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let building = sim
            .spawn_object("DEF", "Americans", 5, 5, 0, &rules)
            .unwrap();
        let target = sim
            .spawn_object("SHED", "Russians", 8, 5, 0, &rules)
            .unwrap();
        let owner = sim.test_parts_mut().interner.intern("Americans");
        let events: BTreeMap<u64, Event> = input["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| {
                let kind = match event[1].as_str().unwrap() {
                    "acquire" => Event::Acquire,
                    "lose" => Event::Lose,
                    "order" => Event::Order,
                    other => panic!("event {other}"),
                };
                (event[0].as_u64().unwrap(), kind)
            })
            .collect();
        *sim.test_parts_mut().scenario_rng = SimRng::new(1);
        // The object pass of the frame `advance_tick` commits as `start + k`
        // runs at `base + k`, the frame its timers record.
        let start = sim.test_parts().session.binary_frame();
        let base = i64::from(start) - 1;
        let mut guard_draws = 0;
        // A timer an unpinned Guard delay wrote: its start, and the frame it
        // schedules the next dispatch for.
        let mut unpinned: Option<(i64, i64)> = None;
        for frame in row["frames"].as_array().unwrap() {
            let k = frame["frame"].as_u64().unwrap();
            let oracle_timer = (
                frame["timer"][0].as_i64().unwrap() - i64::from(FRAME),
                frame["timer"][1].as_i64().unwrap(),
            );
            if let Some((unpinned_start, until)) = unpinned {
                if oracle_timer.0 == until {
                    break;
                }
                if oracle_timer.0 != unpinned_start {
                    // Rewritten by a Commence the delay did not schedule.
                    unpinned = None;
                }
            }
            let mut commands = Vec::new();
            match events.get(&k) {
                Some(Event::Acquire) => {
                    sim.assign_target_represented(
                        building,
                        Some(TargetKind::Entity(target)),
                        &rules,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .unwrap();
                }
                Some(Event::Lose) => {
                    sim.assign_target_represented(
                        building,
                        None,
                        &rules,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .unwrap();
                }
                Some(Event::Order) | None => {}
            }
            // A command reaches the frame's tail, before the next frame's
            // ready check: the oracle's frame-start order.
            if matches!(events.get(&(k + 1)), Some(Event::Order)) {
                commands.push(CommandEnvelope::new(
                    owner,
                    sim.test_parts().session.tick() + 1,
                    Command::Attack {
                        attacker_id: building,
                        target_id: target,
                    },
                ));
            }
            sim.test_parts_mut().fire_events.clear_for_test();
            sim.advance_tick(&commands, Some(&rules), None, None, 67);
            assert_eq!(u64::from(sim.test_parts().session.binary_frame() - start), k, "{name}");

            let at = format!("{name} frame {k}");
            let (_, hot) = sim.test_parts().substrate.entities.get_with_hot(building).unwrap();
            let mission = hot.mission();
            assert_eq!(
                mission.current(),
                mission_of(frame["mission"].as_str().unwrap()),
                "{at} mission"
            );
            // An order the frame's tail executed is the next frame's start in
            // the oracle, which records this frame before it.
            if !matches!(events.get(&(k + 1)), Some(Event::Order)) {
                assert_eq!(mission.queued(), MissionId::NONE, "{at} queue");
                assert_eq!(
                    hot.attack_target().target().is_some(),
                    frame["target"].is_string(),
                    "{at} target"
                );
            }
            assert_eq!(
                u64::from(ready_latch(&sim, building)),
                frame["ready"].as_u64().unwrap(),
                "{at} +0x6DD"
            );
            let timer = mission.dispatch_timer();
            let rust_timer = (
                i64::from(timer.start_frame()) - base,
                i64::from(timer.delay()),
            );
            let events = frame["events"].as_array().unwrap();
            let drew = events.iter().any(|event| event[0] == "random_ranged");
            if drew {
                guard_draws += 1;
            }
            if drew && guard_draws > 1 {
                assert_eq!(rust_timer.0, oracle_timer.0, "{at} timer start");
                assert!((14..=16).contains(&rust_timer.1), "{at} Guard delay");
                unpinned = Some((oracle_timer.0, oracle_timer.0 + oracle_timer.1));
            } else if unpinned.is_none() {
                assert_eq!(rust_timer, oracle_timer, "{at} timer");
            }
            let shot = sim
                .test_parts().fire_events
                .iter()
                .any(|event| event.attacker_id == building);
            if shot {
                let rof = input["rof"].as_i64().unwrap() as i32;
                sim.test_parts_mut()
                    .substrate
                    .entities
                    .rearm_timer_mut_for_test(building)
                    .unwrap()
                    .start((base + k as i64) as i32, rof);
            }
            let native_shot = events.iter().any(|event| event[0] == "fire_at");
            assert_eq!(shot, native_shot, "{at} shot");
            if native_shot {
                shots_compared += 1;
            }
        }
    }
    // Three shots each at ROF 20 and 21, eight at ROF 1, one before the
    // target is lost and one on the player's order.
    assert_eq!(shots_compared, 3 + 3 + 8 + 1 + 1);
}

/// Phobos `IsAnimDelayedBurst=false` (`BuildingClass::Mission_Attack_AnimDelayedFire`
/// hook `0x0044B630`): a later shot of a burst skips the SpecialAnim charge
/// and reaches `FireAt` (`0x0044B6C4`) in the same frame. With the stock
/// default true the same frame only arms the charge, so no shot is produced.
#[test]
fn anim_delayed_burst_skips_the_charge_after_the_first_shot() {
    let rules_for = |instant: bool, phobos: bool| {
        let rules_ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
            "[General]\nPhobos={}\n[BuildingTypes]\n0=DEF\n1=SHED\n\
             [DEF]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=Gun\n\
             Image=DEFART\nCanPassiveAquire=no\n\
             [SHED]\nStrength=1000\nArmor=wood\nFoundation=1x1\n\
             [Gun]\nDamage=10\nROF=20\nRange=6\nBurst=2\nProjectile=Shell\nWarhead=AP\n\
             [Shell]\nAG=yes\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            if phobos { "yes" } else { "no" }
        ));
        let art = IniFile::from_str(&format!(
            "[DEFART]\nIsAnimDelayedFire=yes\nDelayedFireDelay=1\n\
             IsAnimDelayedBurst={}\n",
            if instant { "no" } else { "yes" }
        ));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &rules_ini,
            &IniFile::empty(),
        )
        .unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        rules
    };
    for (instant, phobos, expected_shots) in
        [(true, true, 1), (false, true, 0), (false, false, 0)]
    {
        let rules = rules_for(instant, phobos);
        assert_eq!(rules.phobos(), phobos);
        let object = rules.object("DEF").unwrap();
        let art = rules
            .art()
            .resolve_metadata_entry(&object.id, &object.image)
            .expect("DEFART resolves");
        assert!(art.is_anim_delayed_fire, "DEFART charges");
        assert_eq!(art.is_anim_delayed_burst, !instant);
        let (mut sim, building, target) = fixture(&rules, "DEF", (8, 5));
        aim_at(&mut sim, building, target);
        set_mission(&mut sim, building, mission_of("attack"), 0);
        sim.test_parts_mut()
            .substrate
            .entities
            .get_mut_for_test(building)
            .unwrap()
            .set_weapon_burst_for_test(WeaponBurst::from_raw_for_test(1, 0));
        let (_, calls) = with_building_fire_stub(None, || {
            sim.advance_tick(&[], Some(&rules), None, None, 67);
        });
        let shots = calls
            .iter()
            .filter(|(id, shot, _)| {
                *id == building && matches!(shot, BuildingShot::Mission { .. })
            })
            .count();
        assert_eq!(
            shots, expected_shots,
            "IsAnimDelayedBurst={} with Phobos={} on a later burst shot",
            if instant { "no" } else { "yes" },
            if phobos { "yes" } else { "no" }
        );
    }
}

/// The retail inputs the handlers read, through the production reader:
/// HasStupidGuardMode is cleared on these fourteen types; the unarmed ones
/// among them are the depots, the airfields, the Tank Bunker and the missile
/// silo, which take the unarmed status arm and have no turret, and none is a
/// WeaponsFactory (ClearBibArea dormant). No building sets `TickTank=`,
/// `Artillary=` or `SAM=`, and no armed one `SuperWeapon=`, so those arms are
/// dormant.
#[test]
fn retail_building_mission_inputs() {
    let Some((rules_ini, _)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let rules = RuleSet::from_ini(&rules_ini).unwrap();
    let buildings: Vec<&crate::rules::object_type::ObjectType> = rules
        .building_ids
        .iter()
        .filter_map(|id| rules.object(id))
        .collect();
    let entities = crate::sim::entity_store::EntityStore::new();
    let interner = crate::sim::intern::test_interner();
    let armed = |obj: &crate::rules::object_type::ObjectType| {
        let entity = GameEntity::test_default_of_category(
            1,
            &obj.id,
            "Americans",
            1,
            1,
            EntityCategory::Structure,
        );
        combat_weapon::is_armed(&entity, obj, &entities, &rules, &interner)
    };
    let cleared: BTreeSet<&str> = buildings
        .iter()
        .filter(|obj| !obj.has_stupid_guard_mode)
        .map(|obj| obj.id.as_str())
        .collect();
    assert_eq!(
        cleared,
        BTreeSet::from([
            "AMRADR", "ATESLA", "GAAIRC", "GADEPT", "GAPILL", "NADEPT", "NAFLAK", "NALASR",
            "NAMISL", "NASAM", "NATBNK", "TESLA", "YADEPT", "YAGGUN",
        ])
    );
    let unarmed: BTreeSet<&str> = buildings
        .iter()
        .filter(|obj| !obj.has_stupid_guard_mode && !armed(obj))
        .map(|obj| obj.id.as_str())
        .collect();
    assert_eq!(
        unarmed,
        BTreeSet::from([
            "AMRADR", "GAAIRC", "GADEPT", "NADEPT", "NAMISL", "NATBNK", "YADEPT"
        ])
    );
    // None has a turret, so UpdateAnimation's turret gate (`0x00451145..
    // 0x0045116F`) never withholds the ready byte from their idle body.
    for id in &unarmed {
        assert!(!rules.object(id).unwrap().has_turret, "{id}");
    }
    // A garrison's Unload (`0x0044D880`) ends in its plain Guard tail: no
    // retail `CanBeOccupied=` type takes the absorber, factory or gap arm.
    let garrisons: Vec<_> = buildings.iter().filter(|obj| obj.can_be_occupied).collect();
    assert!(!garrisons.is_empty());
    for obj in garrisons {
        assert!(
            !(obj.absorbs_passengers() || obj.weapons_factory || obj.gap_generator),
            "{}",
            obj.id
        );
    }
    for obj in &buildings {
        let id = obj.id.as_str();
        assert!(!(obj.weapons_factory && !obj.has_stupid_guard_mode), "{id}");
        assert!(!obj.tick_tank && !obj.artillary, "{id}");
        assert!(!(armed(obj) && obj.super_weapon.is_some()), "{id}");
        let sam = rules_ini.section_or_empty(id).read_bool("SAM", false);
        assert!(!sam, "{id}");
    }
}

/// Retail Dustbowl with a `kind` base defence of `owner` at the returned cell
/// and an `enemy` `mcv` five cells east of it, on open level ground from
/// `west` cells west to twenty cells east and one cell north and south, and a
/// power plant for each house twenty-four or more cells away. The MCV is
/// placed first, so the spot is one a vehicle's Unlimbo admits. Americans and
/// Russians are both human (no AI orders) and allied with the map's own
/// `Player` house, as in `combat::open_topped_fire_tests`.
/// Retail Dustbowl with the `Player`-allied human houses the fight fixtures
/// use (see `combat::open_topped_fire_tests`), each registered the way the
/// native House array holds one: a name FromName50C170 can read plus array
/// membership, so the snapshot401 admission (d11222e2c) accepts this state on
/// restore.
fn retail_dustbowl_scenario() -> crate::headless_scenario::HeadlessScenario {
    let dir = std::env::var("RA2_DIR")
        .ok()
        .filter(|path| !path.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            crate::test_fixture::game_config()
                .expect("set RA2_DIR or provide VERA.INI for this ignored test")
                .paths
                .ra2_dir
        });
    let mut scenario =
        crate::headless_scenario::load(&dir, "Dustbowl.mmx", 0x00C0_FFEE).expect("Dustbowl loads");
    let crate::sim::runtime::SimRuntime {
        simulation: sim, ..
    } = &mut scenario.runtime;
    for (name, side) in [("Americans", 0), ("Russians", 1)] {
        let house = sim.test_parts_mut().interner.intern(name);
        sim.test_parts_mut().houses.get_or_register_for_test(house, || {
            let mut state =
                crate::sim::house_state::HouseState::new(house, side, None, true, 10_000, 10);
            state.initialize_scenario_name(name);
            state
        });
    }
    scenario
}

pub(super) fn retail_dustbowl_defence(
    kind: &str,
    owner: &str,
    enemy: &str,
    mcv: &str,
    west: u16,
) -> (
    crate::headless_scenario::HeadlessScenario,
    u64,
    u64,
    (u16, u16),
) {
    let mut scenario = retail_dustbowl_scenario();
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scenario.runtime;
    let rules = &resources.rules;
    let (defence, truck, x, y) = (40..100_u16)
        .flat_map(|y| (40..100_u16).map(move |x| (x, y)))
        .find_map(|(x, y)| {
            let grid = sim.path_grid()?;
            let terrain = sim.test_parts().map.resolved_terrain.as_ref()?;
            let level = terrain.cell(x, y)?.level;
            let open = (x - west..=x + 20).all(|cx| {
                (y - 1..=y + 1).all(|cy| {
                    // Dustbowl's ore fields sit on this open ground. A
                    // building's Unlimbo admission (Is_Clear_To_Build
                    // `0x0047C620`, through overlay_admits) refuses every
                    // overlay cell a wall tower or laser fence does not own,
                    // and a Foot receiver's +1AC needs the live overlay table
                    // for any overlay cell at all. The arena keeps to ground
                    // no overlay occupies so the defence, its supporters and
                    // the enemy MCV all stand on their requested cells.
                    terrain.cell(cx, cy).is_some_and(|cell| cell.level == level)
                        && grid.cell(cx, cy).is_some_and(|cell| cell.ground_walkable)
                        && sim
                            .test_parts().map
                            .overlay_grid
                            .as_ref()
                            .is_some_and(|grid| grid.cell(cx, cy).overlay_id.is_none())
                })
            });
            if !open {
                return None;
            }
            let truck = sim.spawn_object_with_overlay_registry(
                mcv,
                enemy,
                x + 5,
                y,
                0,
                rules,
                resources.rules.overlay_registry(),
            )?;
            let defence = sim
                .spawn_object_with_overlay_registry(
                    kind,
                    owner,
                    x,
                    y,
                    0,
                    rules,
                    resources.rules.overlay_registry(),
                )
                .expect("the defence stands where the MCV does");
            Some((defence, truck, x, y))
        })
        .expect("open level ground for the fight");
    for (plant, house) in [("GAPOWR", "Americans"), ("NAPOWR", "Russians")] {
        (20..120_u16)
            .flat_map(|py| (20..120_u16).map(move |px| (px, py)))
            .filter(|&(px, py)| px.abs_diff(x).max(py.abs_diff(y)) >= 24)
            .find_map(|(px, py)| {
                sim.spawn_object_with_overlay_registry(
                    plant,
                    house,
                    px,
                    py,
                    0,
                    rules,
                    resources.rules.overlay_registry(),
                )
            })
            .unwrap_or_else(|| panic!("room for {plant}"));
    }
    for (house, ally) in [
        ("AMERICANS", "PLAYER"),
        ("PLAYER", "AMERICANS"),
        ("RUSSIANS", "PLAYER"),
        ("PLAYER", "RUSSIANS"),
    ] {
        sim.house_alliances_mut_for_test()
            .entry(house.to_string())
            .or_default()
            .insert(ally.to_string());
    }
    sim.resolve_type_handles(rules);
    (scenario, defence, truck, (x, y))
}

pub(super) fn retail_frame(
    scenario: &mut crate::headless_scenario::HeadlessScenario,
    orders: Vec<CommandEnvelope>,
) -> crate::sim::world::SimFrameOutput {
    scenario
        .runtime
        .advance_frame(
            &orders,
            crate::headless_scenario::SIM_TICK_MS,
            crate::sim::world::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("retail frame")
}

/// The 3-D lepton distance between two objects' coordinates.
pub(super) fn retail_distance(
    scenario: &crate::headless_scenario::HeadlessScenario,
    a: u64,
    b: u64,
) -> i32 {
    let entities = &scenario.sim().test_parts().substrate.entities;
    let [a, b] = [a, b].map(|id| {
        let coord = crate::sim::movement::ground_pose::position_world_coord(
            &entities.get(id).expect("object lives").position,
        );
        [coord.x, coord.y, coord.z]
    });
    crate::util::native_x87::distance_3d_leptons(a, b)
}

/// A retail Tesla Coil (`[TESLA]`, art `[NATSLA]`: `IsAnimDelayedFire=yes`,
/// `DelayedFireDelay=28`)
/// through the production frame. Each OK of its Mission_Attack arms the
/// delayed shot and swaps the anims (`0x0044B630..0x0044B6C2`): the Active
/// anim's slot 3 empties and `SpecialAnim=NATSLA_B` plays in slot 10.
/// ProcessDelayedFire (`0x004503F0`) counts the 28 down from that same Update
/// and fires 27 frames after the arming.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn retail_dustbowl_tesla_coil_charges_before_each_shot() {
    let (mut scenario, coil, truck, _) =
        retail_dustbowl_defence("TESLA", "Russians", "Americans", "AMCV", 2);
    let slots = |scenario: &crate::headless_scenario::HeadlessScenario| {
        let sim = scenario.sim();
        let entity = sim.test_parts().substrate.entities.get(coil).unwrap();
        let name = |slot: usize| {
            entity.building_art.anim_slots()[slot].map(|anim| {
                sim.test_parts().interner
                    .resolve(sim.anim(anim).unwrap().type_id())
                    .to_string()
            })
        };
        (name(3), name(10))
    };
    let armed = |scenario: &crate::headless_scenario::HeadlessScenario| {
        let entity = scenario.sim().test_parts().substrate.entities.get(coil).unwrap();
        entity.building.pending_building_fire.pending().is_some()
    };
    // The coil's drain reaches its House at Added_To_Game (`0x00502B48` ->
    // `0x0044E880` -> `0x005018C0`), the plant's output only at the House's
    // assessment (`0x004F844B`), which follows the frame's objects. The
    // coil's first Update is unpowered; the second one's operational edge
    // (`0x0043FB20`) restores the Active anim that Grand_Opening paused.
    retail_frame(&mut scenario, Vec::new());
    assert_eq!(
        slots(&scenario),
        (None, None),
        "unpowered on its first Update"
    );
    retail_frame(&mut scenario, Vec::new());
    assert_eq!(
        slots(&scenario),
        (Some("NATSLA_A".to_string()), None),
        "the idle anim plays before the first shot"
    );

    let (mut arms, mut shots) = (Vec::new(), Vec::new());
    for frame in 0..400_u32 {
        let was_armed = armed(&scenario);
        let output = retail_frame(&mut scenario, Vec::new());
        if !was_armed && armed(&scenario) {
            assert_eq!(
                slots(&scenario),
                (None, Some("NATSLA_B".to_string())),
                "the charge replaces the idle anim"
            );
            arms.push(frame);
        }
        for event in output
            .fire_events
            .iter()
            .filter(|event| event.attacker_id == coil)
        {
            assert_eq!(event.target, TargetKind::Entity(truck));
            shots.push(frame);
        }
        if shots.len() == 3 {
            break;
        }
    }
    println!("TESLA: armed at {arms:?}, shots at {shots:?}");
    assert_eq!(shots.len(), 3, "the coil acquires the MCV and fires");
    assert_eq!(arms.len(), 3);
    assert!(
        arms.iter().zip(&shots).all(|(arm, shot)| shot - arm == 27),
        "each shot 27 frames after its arming"
    );
}

/// The ore-field spawn admission gates the Dustbowl fixtures stand on, at the
/// exact cells issue #1114's trace pinned: (69,40) and (69,41) are
/// Tiberium-land tiles (`Foot=90%`, `Track=70%` retail) carrying an ore
/// overlay, while the open Rough ground east of the field at (76,40) carries
/// none.
///
/// - A building's Unlimbo refuses the ore cell even with the live overlay
///   table: `Is_Clear_To_Build @ 0x0047C620` (through `overlay_admits`)
///   admits an overlay cell only to a wall tower on its own wall or a laser
///   fence on ore. A defence standing on ore is refused natively too, which
///   is why the fight arena keeps to overlay-free ground.
/// - A Foot receiver's `+1AC` needs the live overlay table to resolve any
///   overlay cell at all, so the registry-less convenience boundary refuses
///   the ore cell (the documented boundary the bridge lifecycle evidence
///   spawns its Engineer around); through the live table the ore is no wall
///   or crate and the Tiberium land row admits infantry and vehicles.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn retail_dustbowl_ore_cell_spawn_admission_matches_native_gates() {
    let mut scenario = retail_dustbowl_scenario();
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scenario.runtime;
    let rules = &resources.rules;
    let ore = sim
        .test_parts().map
        .overlay_grid
        .as_ref()
        .expect("retail load resolves overlays");
    for (x, y) in [(69u16, 40u16), (69, 41)] {
        assert!(
            ore.cell(x, y).overlay_id.is_some(),
            "({x},{y}) carries the ore overlay the trace pinned"
        );
    }
    assert!(
        ore.cell(76, 40).overlay_id.is_none(),
        "the open ground east of the field carries no overlay"
    );

    // A defence refuses the ore cell through the live overlay table.
    assert!(
        sim.spawn_object_with_map_overlays("GAPILL", "Americans", 69, 40, 0, rules)
            .is_none(),
        "Is_Clear_To_Build refuses a building on an ore overlay"
    );

    // Through the live table the ore cell admits infantry and vehicles, and
    // the infantryman stands on his requested cell.
    let engineer = sim
        .spawn_object_with_map_overlays("E2", "Americans", 69, 40, 0, rules)
        .expect("ore admits infantry through the live overlay table");
    let placed = sim.test_parts().substrate.entities.get(engineer).unwrap();
    assert_eq!((placed.position.rx(), placed.position.ry()), (69, 40));
    assert!(
        sim.spawn_object_with_map_overlays("SMCV", "Russians", 69, 41, 0, rules)
            .is_some(),
        "ore admits vehicles through the live overlay table"
    );

    // On the overlay-free ground both classes stand.
    assert!(
        sim.spawn_object_with_map_overlays("GAPILL", "Americans", 76, 40, 0, rules)
            .is_some(),
        "overlay-free Rough ground admits a building"
    );
}

/// Grand_Opening `0x00446662..0x004466CB` builds the rules `TurretAnim` in
/// slot 9 and aims it; UpdateAnimation's tail (`0x00451234..0x0045128C`) aims
/// it again every frame. The aim writes the `0x007F4890` frame of the heading
/// and a zero frame step.
#[test]
fn turret_building_opens_slot_9_and_holds_the_frame_of_its_heading() {
    let (mut sim, rules, id) =
        crate::sim::building_art::slot_test_fixture_with("Turret=yes\nTurretAnim=N\n");
    sim.grand_opening(id, false, true, &rules, None, &mut Default::default());
    let turret = sim.entities().get(id).unwrap().building_art.anim_slots()[9].unwrap();
    let held = |sim: &Simulation| {
        let runtime = sim.anim(turret).unwrap().runtime();
        (runtime.current_frame, runtime.frame_step)
    };
    // North is bucket 0, east bucket 8: table entries 28 and 20.
    assert_eq!(held(&sim), (28, 0));
    let frame = sim.test_parts().session.binary_frame();
    sim.test_parts_mut()
        .substrate
        .entities
        .body_facing_mut_for_test(id)
        .unwrap()
        .snap(0x4000, frame);
    { let __h_0_object_placement_scope_depth = sim.object_placement_scope_depth(); let __tp = sim.test_parts_owners_mut(); update_animation(
        __h_0_object_placement_scope_depth,
        __tp.substrate,
        __tp.interner,
        &*__tp.building_upgrade_art_names,
        __tp.terrain_objects,
        &*__tp.ore_growth_config,
        __tp.ore_growth_state,
        &*__tp.session,
        __tp.scenario_rng,
        __tp.native_unique_ids,
        __tp.fog,
        __tp.lifecycle_test_events,
        __tp.sound_events,
        __tp.projectiles,
        __tp.waves,
        &*__tp.houses,
        __tp.expiry_listeners,
        __tp.map,
        __tp.dirty_cells,
        &*__tp.power_states,
        &*__tp.super_weapons,
        __tp.alpha_shapes,
        id,
        &rules,
    ) };
    assert_eq!(held(&sim), (20, 0));
}

/// Building `DeployFire` through the production frame: Mission_Unload picks
/// the building's own cell, fires `DeployFireWeapon`, and stays in Unload with
/// the explicit `DeployFireDelay` (3 here) as the next dispatch delay, instead
/// of stock's Queue_Mission(Guard).
#[test]
fn building_deploy_fire_shoots_its_cell_and_stays_in_unload() {
    let rules = deploy_fire_rules();
    assert!(
        rules.object("DFIRE").unwrap().deploy_fire,
        "DFIRE DeployFire read"
    );
    let (mut sim, building, _target) = fixture(&rules, "DFIRE", (8, 5));
    set_mission(
        &mut sim,
        building,
        MissionId::from_known(MissionType::Unload),
        0,
    );
    sim.test_parts_mut().fire_events.clear_for_test();
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert!(
        sim.test_parts()
            .fire_events
            .iter()
            .any(|event| event.attacker_id == building),
        "DeployFire fires its weapon"
    );
    let (_, hot) = sim
        .test_parts()
        .substrate
        .entities
        .get_with_hot(building)
        .unwrap();
    let mission = hot.mission();
    assert_eq!(
        mission.current(),
        MissionId::from_known(MissionType::Unload),
        "a normal shot stays in Unload and retries"
    );
    assert_eq!(
        mission.queued(),
        MissionId::NONE,
        "the hook skips stock's Guard queue"
    );
    assert_eq!(
        mission.dispatch_timer().delay(),
        3,
        "DeployFireDelay is used"
    );
}

#[test]
fn building_deploy_fire_retries_after_the_delay() {
    let rules = deploy_fire_rules();
    let (mut sim, building, _target) = fixture(&rules, "DFIRE", (8, 5));
    set_mission(
        &mut sim,
        building,
        MissionId::from_known(MissionType::Unload),
        0,
    );
    sim.advance_tick(&[], Some(&rules), None, None, 67);

    // The returned 3 schedules the next dispatch; a cooling weapon fires
    // nothing and returns the same delay, still in Unload.
    sim.test_parts_mut().fire_events.clear_for_test();
    sim.advance_tick(&[], Some(&rules), None, None, 68);
    sim.advance_tick(&[], Some(&rules), None, None, 69);
    sim.advance_tick(&[], Some(&rules), None, None, 70);
    assert!(
        sim.test_parts()
            .fire_events
            .iter()
            .all(|event| event.attacker_id != building),
        "a cooling weapon does not fire again"
    );
    let (_, hot) = sim
        .test_parts()
        .substrate
        .entities
        .get_with_hot(building)
        .unwrap();
    let mission = hot.mission();
    assert_eq!(
        mission.current(),
        MissionId::from_known(MissionType::Unload),
        "a retry stays in Unload"
    );
    assert_eq!(
        mission.queued(),
        MissionId::NONE,
        "the retry does not queue Guard"
    );
    assert_eq!(
        mission.dispatch_timer().delay(),
        3,
        "DeployFireDelay is used"
    );
}

#[test]
fn building_deploy_fire_command_enters_unload() {
    let rules = deploy_fire_rules();
    let (mut sim, building, _target) = fixture(&rules, "DFIRE", (8, 5));
    sim.test_parts_mut()
        .substrate
        .entities
        .get_mut(building)
        .unwrap()
        .set_building_online_for_test(true);
    let owner = sim.entities().get(building).unwrap().owner();
    let command = CommandEnvelope::new(
        owner,
        sim.test_parts().session.tick() + 1,
        Command::DeployMcv {
            entity_id: building,
        },
    );
    sim.advance_tick(&[command], Some(&rules), None, None, 66);
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    let mission = sim
        .test_parts()
        .substrate
        .entities
        .mission(building)
        .unwrap();
    assert_eq!(
        mission.current(),
        MissionId::from_known(MissionType::Unload),
        "the Deploy command enters Unload"
    );
}

#[test]
fn building_deploy_fire_once_forces_guard() {
    let rules = deploy_fire_rules();
    let (mut sim, building, _target) = fixture(&rules, "DFIRE_ONCE", (8, 5));
    set_mission(
        &mut sim,
        building,
        MissionId::from_known(MissionType::Unload),
        0,
    );
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    let mission = sim
        .test_parts()
        .substrate
        .entities
        .mission(building)
        .unwrap();
    assert_eq!(
        mission.current(),
        MissionId::from_known(MissionType::Guard),
        "a successful FireOnce shot forces Guard"
    );
}

#[test]
fn building_deploy_fire_illegal_forces_guard() {
    let rules = deploy_fire_rules();
    let (mut sim, building, _target) = fixture(&rules, "DFIRE_ILL", (8, 5));
    set_mission(
        &mut sim,
        building,
        MissionId::from_known(MissionType::Unload),
        0,
    );
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    let mission = sim
        .test_parts()
        .substrate
        .entities
        .mission(building)
        .unwrap();
    assert_eq!(
        mission.current(),
        MissionId::from_known(MissionType::Guard),
        "an ILLEGAL weapon index forces Guard"
    );
}

#[test]
fn building_deploy_fire_stays_off_without_phobos() {
    let rules = rules_with_turret_phobos(".016", 20, false, false);
    assert!(!rules.phobos(), "explicit Phobos=no");
    let (mut sim, building, _target) = fixture(&rules, "DFIRE", (8, 5));
    set_mission(
        &mut sim,
        building,
        MissionId::from_known(MissionType::Unload),
        0,
    );
    sim.test_parts_mut().fire_events.clear_for_test();
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert!(
        !sim.test_parts()
            .fire_events
            .iter()
            .any(|event| event.attacker_id == building),
        "the stock unload arm leaves the weapon silent"
    );
}

fn board_passenger(sim: &mut Simulation, rules: &RuleSet, building: u64, kind: &str) -> u64 {
    let passenger = sim
        .construct_object_limbo_at_height(
            kind,
            "Americans",
            1,
            1,
            0,
            0,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("passenger");
    sim.test_parts_mut()
        .substrate
        .entities
        .get_mut(passenger)
        .unwrap()
        .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::inside_for_test(
            building, false,
        ));
    sim.test_parts_mut()
        .substrate
        .entities
        .get_mut(building)
        .unwrap()
        .passenger_role_mut_for_test()
        .cargo_mut()
        .unwrap()
        .board_forced_chain(&[(passenger, 1.0)]);
    passenger
}

#[test]
fn building_deploy_fire_runs_with_loaded_non_absorber_passengers() {
    let rules = deploy_fire_rules();
    let (mut sim, building, _target) = fixture(&rules, "DFIRE_LOADED", (8, 5));
    let passenger = board_passenger(&mut sim, &rules, building, "PAX");
    set_mission(
        &mut sim,
        building,
        MissionId::from_known(MissionType::Unload),
        0,
    );
    sim.test_parts_mut().fire_events.clear_for_test();
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert!(
        sim.test_parts()
            .fire_events
            .iter()
            .any(|event| event.attacker_id == building),
        "a loaded building without absorb falls through to DeployFire"
    );
    let mission = sim
        .test_parts()
        .substrate
        .entities
        .mission(building)
        .unwrap();
    assert_eq!(mission.current(), MissionId::from_known(MissionType::Unload));
    assert_eq!(mission.dispatch_timer().delay(), 3);
    assert_eq!(
        sim.test_parts()
            .substrate
            .entities
            .get(passenger)
            .unwrap()
            .passenger_role()
            .inside_transport_id(),
        Some(building),
        "DeployFire leaves the cargo untouched"
    );
}

#[test]
fn building_deploy_fire_defers_to_loaded_infantry_absorber() {
    let rules = deploy_fire_rules();
    let (mut sim, building, _target) = fixture(&rules, "DFIRE_ABSORB", (8, 5));
    let passenger = board_passenger(&mut sim, &rules, building, "PAX");
    set_mission(
        &mut sim,
        building,
        MissionId::from_known(MissionType::Unload),
        0,
    );
    sim.test_parts_mut().fire_events.clear_for_test();
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert!(
        sim.test_parts()
            .fire_events
            .iter()
            .all(|event| event.attacker_id != building),
        "the stock InfantryAbsorb arm owns a loaded unload"
    );
    assert!(
        sim.test_parts()
            .substrate
            .entities
            .get(building)
            .unwrap()
            .passenger_role()
            .cargo()
            .unwrap()
            .is_empty(),
        "the absorber scan unloads the passenger"
    );
    assert!(!sim.test_parts().substrate.entities.in_limbo(passenger));
    let mission = sim
        .test_parts()
        .substrate
        .entities
        .mission(building)
        .unwrap();
    assert_eq!(mission.current(), MissionId::from_known(MissionType::Unload));
    assert!(mission.dispatch_timer().delay() >= 14);
}

#[test]
fn building_deploy_fire_defers_to_loaded_unit_absorber() {
    let rules = deploy_fire_rules();
    let (mut sim, building, _target) = fixture(&rules, "DFIRE_UNIT_ABSORB", (8, 5));
    let passenger = board_passenger(&mut sim, &rules, building, "YTNK");
    set_mission(
        &mut sim,
        building,
        MissionId::from_known(MissionType::Unload),
        0,
    );
    sim.test_parts_mut().fire_events.clear_for_test();
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert!(
        sim.test_parts()
            .fire_events
            .iter()
            .all(|event| event.attacker_id != building),
        "the stock UnitAbsorb arm owns a loaded unload"
    );
    assert!(
        sim.test_parts()
            .substrate
            .entities
            .get(building)
            .unwrap()
            .passenger_role()
            .cargo()
            .unwrap()
            .is_empty(),
        "the absorber scan unloads the vehicle"
    );
    assert!(!sim.test_parts().substrate.entities.in_limbo(passenger));
    let mission = sim
        .test_parts()
        .substrate
        .entities
        .mission(building)
        .unwrap();
    assert_eq!(mission.current(), MissionId::from_known(MissionType::Unload));
    assert!(mission.dispatch_timer().delay() >= 14);
}

#[test]
fn building_deploy_fire_weapon_minus_one_selects_the_secondary_slot() {
    let rules = deploy_fire_rules();
    let select_obj = rules.object("DFIRE_SELECT").unwrap();
    assert_eq!(select_obj.deploy_fire_weapon, -1);
    assert_eq!(select_obj.land_targeting, 2);
    assert_eq!(select_obj.turret_count, 0);
    assert_eq!(
        combat_weapon::weapon_for_index(select_obj, 0, 0).and_then(|record| record.weapon_id),
        Some("SlowGun")
    );
    assert_eq!(
        combat_weapon::weapon_for_index(select_obj, 0, 1).and_then(|record| record.weapon_id),
        Some("Gun")
    );
    let (mut sim, building, _target) = fixture(&rules, "DFIRE_SELECT", (8, 5));
    // The flat test grid's default WaterSet base makes tile 0 a water tile;
    // clear that so the own cell is land for SelectWeapon's LandTargeting arm.
    sim.test_parts_mut()
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .set_projectile_water_set_base(200);
    set_mission(
        &mut sim,
        building,
        MissionId::from_known(MissionType::Unload),
        0,
    );
    sim.test_parts_mut().fire_events.clear_for_test();
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    let shot = sim
        .test_parts()
        .fire_events
        .iter()
        .find(|event| event.attacker_id == building)
        .expect("DeployFire fires the selected weapon");
    assert_eq!(
        shot.weapon_slot,
        combat_weapon::WeaponSlot::Secondary,
        "SelectWeapon(own cell) uses LandTargeting=2 to choose the secondary"
    );
    let mission = sim
        .test_parts()
        .substrate
        .entities
        .mission(building)
        .unwrap();
    assert_eq!(mission.current(), MissionId::from_known(MissionType::Unload));
    assert_eq!(mission.dispatch_timer().delay(), 3);
}

#[test]
fn building_deploy_fire_two_by_two_building_targets_its_location_cell() {
    let rules = deploy_fire_rules();
    let (mut sim, building, _target) = fixture(&rules, "DFIRE_2X2", (8, 5));
    set_mission(
        &mut sim,
        building,
        MissionId::from_known(MissionType::Unload),
        0,
    );
    sim.test_parts_mut().fire_events.clear_for_test();
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(
        sim.test_parts().substrate.entities.attack_target_of(building),
        Some(TargetKind::Cell(5, 5)),
        "BuildingClass::GetCell is the Location cell, not a foundation offset"
    );
    assert!(
        sim.test_parts()
            .fire_events
            .iter()
            .any(|event| event.attacker_id == building)
    );
}
