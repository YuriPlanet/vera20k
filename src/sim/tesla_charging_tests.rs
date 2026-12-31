//! Retail charging through the shared Bullet receiver and live state owners.

use super::*;
use crate::sim::combat::{combat_weapon, world_receiver};
use crate::sim::power_system::PowerState;
use crate::sim::projectile::{
    ProjectileCoord, ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload,
    ProjectileTarget,
};
use crate::sim::snapshot::{GameSnapshot, SnapshotRestoreError};
use crate::sim::vision_fixtures::FogStateFixtures;
use crate::sim::world::ObjectAiCtx;
use crate::sim::world::building_operational_state;

struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    coil: u64,
    troopers: [u64; 3],
}

impl Fixture {
    fn new() -> Option<Self> {
        let rules = crate::rules::retail_ini_fixture::retail_battle_rules()?.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x7E51A);
        let coil = sim
            .spawn_object("TESLA", "Americans", 12, 12, 0, &rules)
            .unwrap();
        // The arena's GameMode 0 makes human Americans a controlled campaign
        // House, whose power scan admits only discovered buildings (508CC7).
        // Supply that discovered coil; the admission is tested separately.
        sim.substrate
            .entities
            .get_mut(coil)
            .unwrap()
            .seldom
            .discovery
            .set_discovered_by_current_house_for_test(true);
        let troopers = std::array::from_fn(|i| {
            sim.spawn_object("SHK", "Americans", 11, 12 + i as u16, 0, &rules)
                .unwrap()
        });
        let owner = sim.interner.intern("Americans");
        sim.power_states
            .map_mut_for_test()
            .insert(owner, PowerState::default());
        Some(Self {
            sim,
            rules,
            coil,
            troopers,
        })
    }

    fn assign(&mut self, source: u64, target: Option<u64>) {
        self.sim
            .assign_target_represented(
                source,
                target.map(TargetKind::Entity),
                &self.rules,
                &mut FrameEffects::default(),
            )
            .unwrap();
    }

    /// The adjacency scan as its Guard and AreaGuard callers run it: the
    /// scan, then the notes it left.
    fn acquire(&mut self, id: u64) -> bool {
        let sim = &mut self.sim;
        let found = acquire_adjacent_tesla_coil(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            sim.map.overlay_grid.as_ref(),
            id,
            &self.rules,
        );
        sim.apply_call_follow_ups_for_test(&self.rules);
        found
    }

    fn hit(&mut self, source: u64, target: u64) {
        let assault = self.rules.weapon("AssaultBolt").unwrap();
        assert!(
            self.rules
                .warhead(assault.warhead.as_deref().unwrap())
                .unwrap()
                .electric_assault
        );
        let (target_entity, target_status) =
            self.sim.substrate.entities.get_with_status(target).unwrap();
        let at = ground_pose::object_get_coords(
            target_entity,
            target_status.on_bridge(),
            self.sim.map.resolved_terrain.as_ref(),
        );
        let payload = ProjectilePayload::new(
            assault.damage,
            self.sim
                .interner
                .intern(assault.warhead.as_deref().unwrap()),
            assault
                .projectile
                .as_deref()
                .map(|name| self.sim.interner.intern(name)),
            assault.bright,
        )
        .with_installed_weapon(Some(self.sim.interner.intern("AssaultBolt")));
        world_receiver::commit_projectiles(
            &mut self.sim,
            &mut world_receiver::ReceiverRun::default(),
            &[ProjectileDetonation {
                projectile_id: 999,
                source_id: source,
                target: ProjectileTarget::Entity(target),
                impact: ProjectileCoord::new(at.x, at.y, at.z),
                payload,
                reason: ProjectileDetonationReason::ReachedTarget,
            }],
            &self.rules,
            None,
        );
    }

    fn charge(&self) -> &BuildingCharge {
        &self
            .sim
            .substrate
            .entities
            .get(self.coil)
            .unwrap()
            .building
            .tesla_charge
    }

    fn set_power(&mut self, output: i32, drain: i32) {
        let owner = self.sim.substrate.entities.get(self.coil).unwrap().owner();
        let power = self.sim.power_states.get_mut(&owner).unwrap();
        power.set_total_output_for_test(output);
        power.set_total_drain_for_test(drain);
    }

    fn dispatch(&mut self, source: u64, mission: MissionType) {
        let now = self.sim.session.binary_frame();
        self.sim
            .substrate
            .entities
            .mission_mut_for_test(source)
            .unwrap()
            .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
                current: MissionId::from_known(mission),
                suspended: MissionId::NONE,
                queued: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: now,
                ai_counter: 0,
                dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(now),
            });
        crate::sim::world::dispatch_foot_mission(
            &mut self.sim,
            source,
            &self.rules,
            &mut ObjectAiCtx::default(),
        )
        .unwrap();
    }
}

#[test]
fn retail_electric_assault_enables_the_coils_overpowered_weapon() {
    let Some(mut f) = Fixture::new() else { return };
    let target = f
        .sim
        .spawn_object("MTNK", "Russians", 20, 12, 0, &f.rules)
        .unwrap();
    f.assign(f.troopers[0], Some(f.coil));
    let health = f.sim.substrate.entities.health(f.coil).unwrap().current();
    f.hit(f.troopers[0], f.coil);
    assert_eq!(
        f.sim.substrate.entities.health(f.coil).unwrap().current(),
        health
    );
    assert!(
        f.sim
            .object_ai_visit_one(f.coil, Some(&f.rules), &mut ObjectAiCtx::default())
    );
    let (coil, coil_hot) = f.sim.substrate.entities.get_with_hot(f.coil).unwrap();
    let object = f.rules.object("TESLA").unwrap();
    let selected = combat_weapon::select_weapon_against(
        &f.rules,
        coil,
        object,
        &combat_weapon::attacker_facts_with_gattling_stage(
            &f.sim.substrate.entities, coil, coil_hot.mission(), object,
            f.sim.substrate.entities.gattling(f.coil).stage(),
        ),
        Some(&TargetKind::Entity(target)),
        &f.sim.substrate.entities,
        &f.sim.terrain_objects,
        f.sim.map.overlay_grid.as_ref(),
        f.sim.session.binary_frame(),
        &f.sim.interner,
        f.sim.map.resolved_terrain.as_ref(),
        Some(&f.sim.house_alliances),
    )
    .unwrap();
    assert_eq!(
        selected.0, 1,
        "one retained charger at full power sets Building+661"
    );
    assert_eq!(selected.1.unwrap().weapon_id, "OPCoilBolt");
}

#[test]
fn impact_refreshes_order_without_damage_or_rearm_and_class_refusals_claim_it() {
    let Some(mut f) = Fixture::new() else { return };
    let [a, b, c] = f.troopers;
    let health = f.sim.substrate.entities.health(f.coil).unwrap().current();
    let rearm = f.sim.substrate.entities.rearm_timer(a).unwrap();
    for source in [a, b, c, a] {
        f.hit(source, f.coil);
    }
    assert_eq!(f.charge().chargers(), &[b, c, a]);
    assert!(
        !f.charge().is_overpowered(),
        "impact does not sample the AI latch"
    );
    assert_eq!(
        f.sim.substrate.entities.health(f.coil).unwrap().current(),
        health
    );
    // The complete detonation still runs its existing animation tail. Only
    // ElectricAssault's list refresh itself must leave RNG untouched.
    let rng = f.sim.scenario_rng.logical_state();
    f.sim
        .substrate
        .electric_assault_detonation(a, Some(f.coil), f.rules.ares());
    assert_eq!(f.sim.scenario_rng.logical_state(), rng);
    assert_eq!(f.sim.substrate.entities.rearm_timer(a).unwrap(), rearm);

    let tank = f
        .sim
        .spawn_object("MTNK", "Americans", 20, 12, 0, &f.rules)
        .unwrap();
    let tank_health = f.sim.substrate.entities.health(tank).unwrap().current();
    f.hit(tank, f.coil); // wrong firer class
    f.hit(a, tank); // wrong target class, still no ordinary area damage
    // Ares BulletClass_Fire_Overpower (1005C650, hook 0x4693B0) admits a
    // Unit firer too.
    if f.rules.ares() {
        assert_eq!(f.charge().chargers(), &[b, c, a, tank]);
    } else {
        assert_eq!(f.charge().chargers(), &[b, c, a]);
    }
    assert_eq!(
        f.sim.substrate.entities.health(tank).unwrap().current(),
        tank_health
    );
    // Impact has no Overpowerable or alliance gate: these belong to targeting.
    let hostile_plant = f
        .sim
        .spawn_object("GAPOWR", "Russians", 24, 24, 0, &f.rules)
        .unwrap();
    f.hit(a, hostile_plant);
    assert_eq!(
        f.sim
            .substrate
            .entities
            .get(hostile_plant)
            .unwrap()
            .building
            .tesla_charge
            .chargers(),
        &[a]
    );
}

#[test]
fn operational_power_and_overpowered_weapon_use_different_thresholds() {
    let Some(mut f) = Fixture::new() else { return };
    for source in f.troopers {
        f.assign(source, Some(f.coil));
    }
    for (count, output, drain, operational, overpowered) in [
        (0, 0, 0, true, false),
        (1, 0, 100, false, false),
        (2, 0, 100, true, false),
        (3, 0, 100, true, true),
        (1, 100, 100, true, true),
        (1, 200, 100, true, true),
        // has_full_power is true for negative drain, but native ratio is2.
        (1, -2, -1, true, false),
    ] {
        f.sim
            .substrate
            .entities
            .get_mut(f.coil)
            .unwrap()
            .building
            .tesla_charge = BuildingCharge::default();
        f.set_power(output, drain);
        for i in 0..count {
            f.hit(f.troopers[i], f.coil);
        }
        assert_eq!(
            building_operational_state(
                &f.sim.substrate.entities,
                &f.sim.interner,
                &f.sim.power_states,
                f.sim.session.binary_frame(),
                f.coil,
                &f.rules
            ),
            Some(operational)
        );
        crate::sim::world::Simulation::update_tesla_charge(
            &f.sim.interner,
            &mut f.sim.substrate,
            &f.sim.power_states,
            f.coil,
            &f.rules,
        );
        assert_eq!(
            f.charge().is_overpowered(),
            overpowered,
            "{count}/{output}/{drain}"
        );
        let owner = f.sim.substrate.entities.get(f.coil).unwrap().owner();
        let power = &f.sim.power_states[&owner];
        assert_eq!((power.total_output(), power.total_drain()), (output, drain));
    }
}

#[test]
fn two_retained_chargers_bypass_the_buildings_offline_latch() {
    let Some(mut f) = Fixture::new() else { return };
    let (coil, coil_status) = f
        .sim
        .substrate
        .entities
        .get_mut_with_status_for_test(f.coil)
        .unwrap();
    coil.set_temporal_for_test(
        coil_status,
        crate::sim::temporal::TemporalState::warped_by_for_test(f.troopers[2]),
    );
    assert!(
        !f.sim
            .substrate
            .entities
            .get(f.coil)
            .unwrap()
            .building_online()
    );
    f.hit(f.troopers[0], f.coil);
    assert_eq!(
        building_operational_state(
            &f.sim.substrate.entities,
            &f.sim.interner,
            &f.sim.power_states,
            f.sim.session.binary_frame(),
            f.coil,
            &f.rules
        ),
        Some(false)
    );
    f.hit(f.troopers[1], f.coil);
    assert_eq!(
        building_operational_state(
            &f.sim.substrate.entities,
            &f.sim.interner,
            &f.sim.power_states,
            f.sim.session.binary_frame(),
            f.coil,
            &f.rules
        ),
        Some(true)
    );
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn retarget_waits_for_building_turn_and_both_expiry_controls_remove_indexed_chargers() {
    for uninit in [false, true] {
        let Some(mut f) = Fixture::new() else { return };
        let a = f.troopers[0];
        f.assign(a, Some(f.coil));
        f.hit(a, f.coil);
        crate::sim::world::Simulation::update_tesla_charge(
            &f.sim.interner,
            &mut f.sim.substrate,
            &f.sim.power_states,
            f.coil,
            &f.rules,
        );
        assert!(f.charge().is_overpowered());
        // No other Building reference names a: the derived expiry index must
        // discover this listener from the new charger list alone.
        if uninit {
            f.sim.uninit_with_rules(a, &f.rules);
        } else {
            f.sim
                .detach_all_pointer_expired(a, &f.rules, &mut FrameEffects::default());
        }
        assert!(f.charge().chargers().is_empty());
        assert!(f.charge().is_overpowered(), "expiry does not write +661");
        crate::sim::world::Simulation::update_tesla_charge(
            &f.sim.interner,
            &mut f.sim.substrate,
            &f.sim.power_states,
            f.coil,
            &f.rules,
        );
        assert!(!f.charge().is_overpowered());
    }
    let Some(mut f) = Fixture::new() else { return };
    for source in f.troopers {
        f.assign(source, Some(f.coil));
        f.hit(source, f.coil);
    }
    f.set_power(0, 100);
    crate::sim::world::Simulation::update_tesla_charge(
        &f.sim.interner,
        &mut f.sim.substrate,
        &f.sim.power_states,
        f.coil,
        &f.rules,
    );
    f.assign(f.troopers[1], None);
    assert_eq!(f.charge().chargers(), &f.troopers);
    assert!(f.charge().is_overpowered());
    crate::sim::world::Simulation::update_tesla_charge(
        &f.sim.interner,
        &mut f.sim.substrate,
        &f.sim.power_states,
        f.coil,
        &f.rules,
    );
    assert_eq!(f.charge().chargers(), &[f.troopers[0], f.troopers[2]]);
    assert!(!f.charge().is_overpowered());
}

#[test]
fn snapshot_preserves_order_intent_and_stale_latch_then_rejects_invalid_references() {
    let Some(mut f) = Fixture::new() else { return };
    for source in f.troopers {
        f.assign(source, Some(f.coil));
        f.hit(source, f.coil);
    }
    f.hit(f.troopers[0], f.coil);
    crate::sim::world::Simulation::update_tesla_charge(
        &f.sim.interner,
        &mut f.sim.substrate,
        &f.sim.power_states,
        f.coil,
        &f.rules,
    );
    for source in f.troopers {
        f.assign(source, None);
    }
    f.sim
        .substrate
        .entities
        .get_mut(f.troopers[0])
        .unwrap()
        .seldom
        .tesla_charger
        .activate_for_test();
    let bytes = GameSnapshot::save(&f.sim, 0, 0, "Tesla", 0);
    let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
    loaded.restore_after_snapshot_load().unwrap();
    assert_eq!(
        loaded
            .substrate
            .entities
            .get(f.coil)
            .unwrap()
            .building
            .tesla_charge,
        *f.charge()
    );
    assert!(
        loaded
            .substrate
            .entities
            .get(f.troopers[0])
            .unwrap()
            .seldom
            .tesla_charger
            .is_active()
    );
    crate::sim::world::Simulation::update_tesla_charge(
        &loaded.interner,
        &mut loaded.substrate,
        &loaded.power_states,
        f.coil,
        &f.rules,
    );
    assert!(
        loaded
            .substrate
            .entities
            .get(f.coil)
            .unwrap()
            .building
            .tesla_charge
            .is_default()
    );

    for invalid in [
        vec![u64::MAX],
        vec![f.coil],
        vec![f.troopers[0], f.troopers[0]],
    ] {
        f.sim
            .substrate
            .entities
            .get_mut(f.coil)
            .unwrap()
            .building
            .tesla_charge
            .set_chargers_for_test(invalid);
        let bytes = GameSnapshot::save(&f.sim, 0, 0, "Tesla-invalid", 0);
        let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
        assert!(matches!(
            loaded.restore_after_snapshot_load(),
            Err(SnapshotRestoreError::UnresolvedObjectReference { .. }
                | SnapshotRestoreError::InvalidTeslaChargingState { .. })
        ));
    }
}

#[test]
fn hash_distinguishes_charger_order_weapon_latch_and_foot_intent() {
    let Some(mut f) = Fixture::new() else { return };
    let initial = f.sim.state_hash();
    f.sim
        .substrate
        .entities
        .get_mut(f.coil)
        .unwrap()
        .building
        .tesla_charge
        .set_chargers_for_test(f.troopers.to_vec());
    let list = f.sim.state_hash();
    assert_ne!(initial, list);
    f.sim
        .substrate
        .entities
        .get_mut(f.coil)
        .unwrap()
        .building
        .tesla_charge
        .set_chargers_for_test(f.troopers.iter().rev().copied().collect());
    let order = f.sim.state_hash();
    assert_ne!(list, order);
    f.sim
        .substrate
        .entities
        .get_mut(f.coil)
        .unwrap()
        .building
        .tesla_charge
        .overpower();
    let latch = f.sim.state_hash();
    assert_ne!(order, latch);
    f.sim
        .substrate
        .entities
        .get_mut(f.troopers[0])
        .unwrap()
        .seldom
        .tesla_charger
        .activate_for_test();
    assert_ne!(latch, f.sim.state_hash());
}

#[test]
fn adjacency_uses_native_direction_order_and_same_owner_not_alliance() {
    let Some(mut f) = Fixture::new() else { return };
    let (_, height) = f.rules.object("TESLA").unwrap().foundation.dimensions();
    let north = f
        .sim
        .spawn_object("TESLA", "Russians", 20, 20 - u16::from(height), 0, &f.rules)
        .unwrap();
    let east = f
        .sim
        .spawn_object("TESLA", "Americans", 21, 20, 0, &f.rules)
        .unwrap();
    let foot = f
        .sim
        .spawn_object("SHK", "Americans", 20, 20, 0, &f.rules)
        .unwrap();
    f.sim
        .house_alliances_mut_for_test()
        .entry("Americans".into())
        .or_default()
        .insert("Russians".into());
    assert!(f.acquire(foot));
    assert_eq!(
        f.sim.substrate.entities.attack_target_of(foot),
        Some(TargetKind::Entity(east))
    );
    assert!(
        f.sim
            .substrate
            .entities
            .get(foot)
            .unwrap()
            .seldom
            .tesla_charger
            .is_active()
    );
    // Reverse the ownership assignment by using a fresh same-owner northern
    // coil in a separate scene; N must beat E.
    f.sim.uninit_with_rules(north, &f.rules);
    f.sim.process_pending_delete();
    let north = f
        .sim
        .spawn_object(
            "TESLA",
            "Americans",
            20,
            20 - u16::from(height),
            0,
            &f.rules,
        )
        .unwrap();
    f.assign(foot, None);
    assert!(f.acquire(foot));
    assert_eq!(
        f.sim.substrate.entities.attack_target_of(foot),
        Some(TargetKind::Entity(north))
    );
}

#[test]
fn infantry_same_target_clears_intent_but_deployment_refusal_preserves_it() {
    let Some(mut f) = Fixture::new() else { return };
    let a = f.troopers[0];
    assert!(f.acquire(a));
    f.assign(a, Some(f.coil));
    assert!(
        !f.sim
            .substrate
            .entities
            .get(a)
            .unwrap()
            .seldom
            .tesla_charger
            .is_active()
    );
    f.sim
        .substrate
        .entities
        .get_mut(a)
        .unwrap()
        .seldom
        .tesla_charger
        .activate_for_test();
    f.sim
        .substrate
        .entities
        .get_mut(a)
        .unwrap()
        .mission_leaf
        .set_infantry_doing_verified(27)
        .unwrap();
    f.assign(a, Some(f.coil));
    assert!(
        f.sim
            .substrate
            .entities
            .get(a)
            .unwrap()
            .seldom
            .tesla_charger
            .is_active()
    );
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn guard_and_area_guard_queue_charging_before_their_normal_cadence() {
    for mission in [MissionType::Guard, MissionType::AreaGuard] {
        let Some(mut f) = Fixture::new() else { return };
        let source = f.troopers[0];
        let now = f.sim.session.binary_frame();
        f.sim
            .substrate
            .entities
            .rearm_timer_mut_for_test(source)
            .unwrap()
            .start(now as i32, 7);
        let rng = f.sim.scenario_rng.logical_state();
        f.dispatch(source, mission);
        let (actor, actor_hot) = f.sim.substrate.entities.get_with_hot(source).unwrap();
        assert_eq!(
            actor_hot.attack_target().target(),
            Some(TargetKind::Entity(f.coil))
        );
        assert!(actor.seldom.tesla_charger.is_active());
        assert_eq!(
            actor_hot.mission().queued(),
            MissionId::from_known(MissionType::Attack)
        );
        let delay = actor_hot
            .mission()
            .dispatch_timer()
            .remaining_if_pending(now)
            .unwrap();
        if mission == MissionType::Guard {
            assert_eq!(delay, 7, "Guard keeps the running rearm delay");
            assert_eq!(
                f.sim.scenario_rng.logical_state(),
                rng,
                "found charging target skips idle and jitter"
            );
        } else {
            assert!(
                delay > 1,
                "AreaGuard charging does not take the enemy-scan return1"
            );
        }
    }
}

#[test]
fn charging_attack_keeps_its_coil_until_a_direct_enemy_scan_succeeds() {
    let Some(mut f) = Fixture::new() else { return };
    let source = f.troopers[0];
    assert!(f.acquire(source));
    let passive = f.sim.substrate.entities.passive_scan(source).unwrap();
    f.dispatch(source, MissionType::Attack);
    assert_eq!(
        f.sim.substrate.entities.attack_target_of(source),
        Some(TargetKind::Entity(f.coil))
    );
    assert!(
        f.sim
            .substrate
            .entities
            .get(source)
            .unwrap()
            .seldom
            .tesla_charger
            .is_active()
    );
    assert_eq!(
        f.sim.substrate.entities.passive_scan(source).unwrap(),
        passive
    );

    let enemy = f
        .sim
        .spawn_object("MTNK", "Russians", 10, 11, 0, &f.rules)
        .unwrap();
    // The player has seen the enemy: the campaign scan gate needs +0x41B.
    crate::sim::arena_fixture::discover(&mut f.sim, enemy);
    let owner = f.sim.substrate.entities.get(source).unwrap().owner();
    f.sim.fog.reveal_all_for_owner(owner);
    f.dispatch(source, MissionType::Attack);
    let source_entity = f.sim.substrate.entities.get(source).unwrap();
    assert_eq!(
        f.sim.substrate.entities.attack_target_of(source),
        Some(TargetKind::Entity(enemy))
    );
    assert!(!source_entity.seldom.tesla_charger.is_active());
    assert_eq!(
        f.sim
            .substrate
            .entities
            .passive_scan(source_entity.stable_id())
            .unwrap()
            .timer(),
        passive.timer(),
        "direct scan never rearms the passive timer"
    );
}

#[test]
fn freezing_a_retail_charger_clears_its_intent_before_release() {
    let Some(mut f) = Fixture::new() else { return };
    let source = f.troopers[0];
    let cleg = f
        .sim
        .spawn_object("CLEG", "Russians", 10, 11, 0, &f.rules)
        .unwrap();
    let owner = f.sim.substrate.entities.get(source).unwrap().owner();
    f.sim.fog.reveal_all_for_owner(owner);
    assert!(f.acquire(source));
    f.hit(source, f.coil);
    crate::sim::world::Simulation::update_tesla_charge(
        &f.sim.interner,
        &mut f.sim.substrate,
        &f.sim.power_states,
        f.coil,
        &f.rules,
    );
    assert!(f.charge().is_overpowered());
    f.assign(cleg, Some(source));
    f.sim.temporal_initiate_warp(
        cleg,
        Some(source),
        &f.rules,
        None,
        &mut FrameEffects::default(),
    );
    assert!(
        f.sim
            .temporal_ai_prologue(source, &f.rules, &mut ObjectAiCtx::default(), &mut false,)
    );
    let actor = f.sim.substrate.entities.get(source).unwrap();
    assert!(f.sim.substrate.entities.attack_target_of(source).is_none());
    // Infantry51BBEF calls its concrete +3C8 setter, whose reached tail
    // clears +68E at51B33F before the frozen object returns from AI.
    assert!(!actor.seldom.tesla_charger.is_active());
    crate::sim::world::Simulation::update_tesla_charge(
        &f.sim.interner,
        &mut f.sim.substrate,
        &f.sim.power_states,
        f.coil,
        &f.rules,
    );
    assert!(f.charge().chargers().is_empty());
    assert!(!f.charge().is_overpowered());

    crate::sim::world::Simulation::temporal_let_go(
        &mut f.sim.substrate,
        &mut f.sim.houses,
        &mut f.sim.power_states,
        cleg,
        f.rules.ares_form(),
    );
    let (source_entity, source_status) = f.sim.substrate.entities.get_with_status(source).unwrap();
    assert!(!source_entity.ai_frozen(source_status));
    f.dispatch(source, MissionType::Attack);
    assert!(
        f.sim.substrate.entities.attack_target_of(source).is_none(),
        "released Attack takes the ordinary no-target idle path, not the charger scan",
    );
}

#[test]
fn retail_fireat_charges_low_power_coil_and_pruning_disables_it_again() {
    use crate::sim::combat::world_fire::FireVisit;
    let Some(mut f) = Fixture::new() else { return };
    f.set_power(0, 100);
    for source in [f.troopers[0], f.troopers[1]] {
        f.assign(source, Some(f.coil));
        f.sim.commit_fire_visit(
            FireVisit::Direct {
                id: source,
                target: TargetKind::Entity(f.coil),
                weapon_index: 1,
            },
            &f.rules,
            None,
            &mut FrameEffects::default(),
        );
    }
    assert_eq!(
        f.sim.projectiles.len(),
        2,
        "FireAt admits the two real Inviso bullets"
    );
    // Even Inviso detonates through its Bullet AI visit. Keep the unused
    // third trooper asleep while the production frame visits those bullets.
    f.dispatch(f.troopers[2], MissionType::Sleep);
    f.sim.advance_tick(&[], Some(&f.rules), None, None, 66);
    assert_eq!(
        f.charge().chargers(),
        &f.troopers[..2],
        "real SHK FireAt routes Inviso into ElectricAssault"
    );
    assert_eq!(
        building_operational_state(
            &f.sim.substrate.entities,
            &f.sim.interner,
            &f.sim.power_states,
            f.sim.session.binary_frame(),
            f.coil,
            &f.rules
        ),
        Some(true)
    );
    crate::sim::world::Simulation::update_tesla_charge(
        &f.sim.interner,
        &mut f.sim.substrate,
        &f.sim.power_states,
        f.coil,
        &f.rules,
    );
    assert!(
        !f.charge().is_overpowered(),
        "two at low power supply normal firing only"
    );
    f.assign(f.troopers[0], None);
    assert_eq!(
        building_operational_state(
            &f.sim.substrate.entities,
            &f.sim.interner,
            &f.sim.power_states,
            f.sim.session.binary_frame(),
            f.coil,
            &f.rules
        ),
        Some(true),
        "retained list is sampled before its later prune"
    );
    crate::sim::world::Simulation::update_tesla_charge(
        &f.sim.interner,
        &mut f.sim.substrate,
        &f.sim.power_states,
        f.coil,
        &f.rules,
    );
    assert_eq!(
        building_operational_state(
            &f.sim.substrate.entities,
            &f.sim.interner,
            &f.sim.power_states,
            f.sim.session.binary_frame(),
            f.coil,
            &f.rules
        ),
        Some(false)
    );
}

fn update_charge(f: &mut Fixture) {
    crate::sim::world::Simulation::update_tesla_charge(
        &f.sim.interner,
        &mut f.sim.substrate,
        &f.sim.power_states,
        f.coil,
        &f.rules,
    );
}

fn operational(f: &Fixture) -> Option<bool> {
    building_operational_state(
        &f.sim.substrate.entities,
        &f.sim.interner,
        &f.sim.power_states,
        f.sim.session.binary_frame(),
        f.coil,
        &f.rules,
    )
}

fn set_custom_overpower(f: &mut Fixture, keep_online: i32, charge_weapon: i32, level: i32) {
    f.rules.set_phobos_for_test(true);
    let tesla = f.rules.object_mut_for_test("TESLA").unwrap();
    tesla.overpower_keep_online = keep_online;
    tesla.overpower_charge_weapon = charge_weapon;
    let warhead = f
        .rules
        .weapon("AssaultBolt")
        .unwrap()
        .warhead
        .clone()
        .unwrap();
    f.rules
        .warhead_mut(&warhead)
        .unwrap()
        .electric_assault_level = level;
}

/// Phobos `Overpower.ChargeWeapon` compares the summed
/// `ElectricAssaultLevel`s with `KeepOnline + ChargeWeapon`, not with a
/// charger count. One level-2 charger therefore keeps the building online
/// (`KeepOnline=2`) but does not switch its weapon under low power
/// (`ChargeWeapon=2`); the second charger supplies four layers and does.
#[test]
fn phobos_charge_levels_use_summed_levels_and_custom_charge_thresholds() {
    let Some(mut f) = Fixture::new() else { return };
    set_custom_overpower(&mut f, 2, 2, 2);
    f.set_power(0, 100);
    f.assign(f.troopers[0], Some(f.coil));
    f.hit(f.troopers[0], f.coil);
    update_charge(&mut f);
    assert_eq!(
        operational(&f),
        Some(true),
        "two levels keep the coil online"
    );
    assert!(!f.charge().is_overpowered(), "two levels do not switch");

    f.assign(f.troopers[1], Some(f.coil));
    f.hit(f.troopers[1], f.coil);
    update_charge(&mut f);
    assert_eq!(operational(&f), Some(true));
    assert!(f.charge().is_overpowered(), "four levels switch");
}

/// `ChargeWeapon < 0` never switches the secondary weapon, while
/// `KeepOnline < 0` never bypasses the missing-power gate. The second case
/// still follows Phobos' threshold arithmetic (`KeepOnline + ChargeWeapon`),
/// which can mark a building overpowered even when the power gate refuses it.
#[test]
fn phobos_negative_charge_weapon_never_switches_the_secondary() {
    let Some(mut f) = Fixture::new() else { return };
    set_custom_overpower(&mut f, 1, -1, 1);
    f.set_power(0, 100);
    f.assign(f.troopers[0], Some(f.coil));
    f.hit(f.troopers[0], f.coil);
    update_charge(&mut f);
    assert_eq!(operational(&f), Some(true));
    assert!(!f.charge().is_overpowered());
}

#[test]
fn phobos_negative_keep_online_never_keeps_a_building_online() {
    let Some(mut f) = Fixture::new() else { return };
    set_custom_overpower(&mut f, -1, 1, 1);
    f.set_power(0, 100);
    f.assign(f.troopers[0], Some(f.coil));
    f.hit(f.troopers[0], f.coil);
    update_charge(&mut f);
    assert_eq!(operational(&f), Some(false));
    assert!(
        f.charge().is_overpowered(),
        "the AI latch still evaluates KeepOnline + ChargeWeapon"
    );
}

/// The Phobos hook reads each charger's current secondary warhead. A charger
/// whose secondary has lost `ElectricAssault` is removed from the list before
/// levels are summed, exactly like a changed target.
#[test]
fn phobos_prunes_a_charger_whose_secondary_no_longer_electric_assaults() {
    let Some(mut f) = Fixture::new() else { return };
    set_custom_overpower(&mut f, 2, 1, 1);
    let source = f.troopers[0];
    f.assign(source, Some(f.coil));
    f.hit(source, f.coil);
    assert_eq!(f.charge().chargers(), &[source]);
    let warhead = f
        .rules
        .weapon("AssaultBolt")
        .unwrap()
        .warhead
        .clone()
        .unwrap();
    f.rules.warhead_mut(&warhead).unwrap().electric_assault = false;
    update_charge(&mut f);
    assert!(f.charge().chargers().is_empty());
    assert!(!f.charge().is_overpowered());
}

/// Phobos keys are retained from the rules read even with the switch off, but
/// the stock path ignores both their thresholds and their levels.
#[test]
fn phobos_off_ignores_custom_thresholds_and_levels() {
    let Some(mut f) = Fixture::new() else { return };
    f.rules.set_phobos_for_test(false);
    let tesla = f.rules.object_mut_for_test("TESLA").unwrap();
    tesla.overpower_keep_online = 1;
    tesla.overpower_charge_weapon = 1;
    let warhead = f
        .rules
        .weapon("AssaultBolt")
        .unwrap()
        .warhead
        .clone()
        .unwrap();
    f.rules
        .warhead_mut(&warhead)
        .unwrap()
        .electric_assault_level = 2;
    f.set_power(0, 100);
    f.assign(f.troopers[0], Some(f.coil));
    f.hit(f.troopers[0], f.coil);
    assert_eq!(operational(&f), Some(false), "stock requires two chargers");
    update_charge(&mut f);
    assert!(!f.charge().is_overpowered());
}

/// With Phobos on but no custom values, the summed level defaults and the
/// custom thresholds reproduce the stock count behavior exactly.
#[test]
fn phobos_default_thresholds_match_the_stock_charger_counts() {
    let Some(mut f) = Fixture::new() else { return };
    f.rules.set_phobos_for_test(true);
    for (count, output, drain, is_operational, overpowered) in [
        (0, 0, 0, true, false),
        (1, 0, 100, false, false),
        (2, 0, 100, true, false),
        (3, 0, 100, true, true),
        (1, 100, 100, true, true),
    ] {
        f.sim
            .substrate
            .entities
            .get_mut(f.coil)
            .unwrap()
            .building
            .tesla_charge = BuildingCharge::default();
        f.set_power(output, drain);
        for i in 0..count {
            f.assign(f.troopers[i], Some(f.coil));
            f.hit(f.troopers[i], f.coil);
        }
        assert_eq!(operational(&f), Some(is_operational), "{count}");
        update_charge(&mut f);
        assert_eq!(f.charge().is_overpowered(), overpowered, "{count}");
    }
}

/// Phobos' AI latch requires `ElectricAssault=yes` on the charger's secondary
/// and removes it otherwise, but its power gate only reads
/// `ElectricAssaultLevel` from any secondary warhead. The two passes must
/// therefore disagree between the AI update and the following power query.
#[test]
fn phobos_power_gate_reads_a_plain_secondary_but_the_ai_latch_removes_it() {
    let Some(mut f) = Fixture::new() else { return };
    set_custom_overpower(&mut f, 1, -1, 1);
    f.set_power(0, 100);
    let source = f.troopers[0];
    f.assign(source, Some(f.coil));
    f.hit(source, f.coil);
    assert_eq!(
        operational(&f),
        Some(true),
        "the power gate reads the retained entry"
    );
    let warhead = f
        .rules
        .weapon("AssaultBolt")
        .unwrap()
        .warhead
        .clone()
        .unwrap();
    f.rules.warhead_mut(&warhead).unwrap().electric_assault = false;
    assert_eq!(
        operational(&f),
        Some(true),
        "the power gate only needs a weapon and a warhead"
    );
    update_charge(&mut f);
    assert_eq!(
        operational(&f),
        Some(false),
        "the AI latch removed the non-ElectricAssault charger"
    );
}
#[test]
fn phobos_overpower_keys_are_read_even_when_the_switch_is_off() {
    let rules = |general: &str| {
        RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
            "[Countries]\n0=Americans\n1=Russians\n\
             [AudioVisual]\nConditionYellow=0.5\nConditionRed=0.25\n\
             [General]\n{general}\
             [BuildingTypes]\n0=TEST\n\
             [TEST]\nPower=0\nOverpower.KeepOnline=3\nOverpower.ChargeWeapon=2\n\
             [Warheads]\n0=WH\n\
             [WH]\nElectricAssault=yes\nElectricAssaultLevel=4"
        )))
        .expect("overpower fixture rules")
    };
    let off = rules("Phobos=no\n");
    assert!(!off.phobos());
    let building = off.object("TEST").unwrap();
    assert_eq!(building.overpower_keep_online, 3);
    assert_eq!(building.overpower_charge_weapon, 2);
    assert_eq!(off.warhead("WH").unwrap().electric_assault_level, 4);

    let on = rules("Phobos=yes\n");
    assert!(on.phobos());
    assert_eq!(on.object("TEST").unwrap().overpower_keep_online, 3);
    assert_eq!(on.warhead("WH").unwrap().electric_assault_level, 4);
}
