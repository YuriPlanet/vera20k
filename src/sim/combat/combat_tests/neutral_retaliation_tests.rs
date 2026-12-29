use super::*;
use crate::map::rmg::{emit, phases::urban_areas::UrbanObject};
use crate::rules::retail_ini_fixture::{
    retail_battle_rules, retail_battle_rules_for_map_with_patch,
};
use crate::sim::command::Command;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::vision_fixtures::FogStateFixtures;
use crate::sim::world::{FrameEffects, SimFrameOutput, Simulation, TickLane};

fn skirmish(rules: &RuleSet) -> Simulation {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 5621);
    let player = sim.intern("Americans");
    let neutral = sim.intern("Neutral");
    let mut civilians = HouseState::new(neutral, 2, Some(neutral), false, 0, 10);
    civilians.resolve_multiplay_passive(rules, Some("Neutral"));
    assert!(civilians.multiplay_passive());
    sim.register_house(civilians);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(player));
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Skirmish);
    *sim.fog_mut_for_test() = FogState::new(32, 32);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.batch_path_searches();
    sim.batch_target_scans();
    sim.sleep_idle_objects_in_match();
    // Keep both players in the match while their units fight.
    sim.spawn_object("GAPOWR", "Americans", 8, 8, 0, rules)
        .unwrap();
    sim.spawn_object("NAPOWR", "Russians", 26, 26, 0, rules)
        .unwrap();
    sim.fog_mut_for_test().reveal_all_for_owner(player);
    sim
}

fn step(sim: &mut Simulation, rules: &RuleSet) -> SimFrameOutput {
    let frame = sim
        .advance_app_frame(
            &[],
            rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    assert!(frame.tick.frame_committed);
    frame
}

fn health(sim: &Simulation, id: u64) -> i32 {
    sim.entities().health(id).map_or(0, Health::current)
}

#[test]
fn a_neutral_map_guard_draws_return_fire_on_guard_and_attack_move() {
    neutral_map_guard_fight(false);
}

/// `0x007089E8..0x00708A26`: attack-move is no order that answers a hit.
#[test]
fn a_recorded_attack_move_does_not_answer_a_neutral_map_guard() {
    neutral_map_guard_fight(true);
}

fn neutral_map_guard_fight(recorded: bool) {
    let Some(mut battle) = retail_battle_rules() else {
        return;
    };
    if recorded {
        battle.rules.set_recording_for_test(Some(
            crate::rules::recording_rules::RecordingRules::new(
                crate::rules::cncnet_client::CncnetClient::V9_5_3,
            ),
        ));
    }
    let rules = &battle.rules;
    let destination = (16, 29);
    for order in [
        MissionType::Guard,
        MissionType::AttackMove,
        MissionType::Move,
    ] {
        let answers = order == MissionType::Guard || order == MissionType::AttackMove && !recorded;
        let mut sim = skirmish(rules);
        let defender = sim
            .spawn_object("MTNK", "Americans", 16, 16, 0, rules)
            .unwrap();
        let mut map = emit::empty_map_file(&Default::default(), 32, 32);
        emit::populate_urban(
            &mut map,
            &[UrbanObject {
                name: "HTNK".into(),
                category: EntityCategory::Unit,
                cell: (19, 16),
                facing: 128,
                derelict: false,
            }],
        );
        // A wounded Rhino lets the Grizzly finish the engagement and resume its order.
        map.entities[0].health = 64;
        assert_eq!(sim.spawn_from_map(&map.entities, Some(rules)), 1);
        let neutral = sim.intern("Neutral");
        let guard = sim
            .entities()
            .values()
            .find(|unit| unit.owner() == neutral)
            .unwrap()
            .stable_id();
        set_mission(
            sim.substrate.entities.mission_mut_for_test(guard).unwrap(),
            MissionType::Sleep,
            MissionId::NONE,
        );
        let start = health(&sim, guard);
        for _ in 0..120 {
            assert!(
                !step(&mut sim, rules)
                    .fire_events
                    .iter()
                    .any(|shot| shot.attacker_id == defender)
            );
        }
        assert_eq!(health(&sim, guard), start, "peaceful neutral within range");
        let route = match order {
            MissionType::AttackMove => Some(Command::AttackMove {
                entity_id: defender,
                target: None,
                destination: Some(TargetKind::Cell(destination.0, destination.1)),
            }),
            MissionType::Move => Some(Command::Move {
                entity_id: defender,
                target_rx: destination.0,
                target_ry: destination.1,
            }),
            _ => None,
        };
        if let Some(route) = route {
            assert!(sim.apply_command("Americans", &route, Some(rules)));
        }
        let defender_start = health(&sim, defender);
        let neutral_order = if order == MissionType::Guard {
            // Guard the post. The Rhino must select the player's tank itself.
            Command::Guard {
                entity_id: guard,
                target: Some(TargetKind::Cell(19, 16)),
            }
        } else {
            // Time the hit to the moving tank before it reaches its destination.
            Command::Attack {
                attacker_id: guard,
                target_id: defender,
            }
        };
        assert!(sim.apply_command("Neutral", &neutral_order, Some(rules)));
        let mut fired_back = false;
        let mut arrived = false;
        for _ in 0..600 {
            let frame = step(&mut sim, rules);
            if frame.fire_events.iter().any(|shot| {
                shot.attacker_id == defender && shot.target == TargetKind::Entity(guard)
            }) {
                assert!(
                    health(&sim, defender) < defender_start,
                    "a neutral must hit first"
                );
                fired_back = true;
            }
            arrived = sim
                .entities()
                .get(defender)
                .is_some_and(|unit| (unit.position.rx(), unit.position.ry()) == destination);
            if arrived || (order == MissionType::Guard && fired_back && health(&sim, guard) < start)
            {
                break;
            }
        }
        assert!(
            health(&sim, defender) < defender_start,
            "the Rhino must land a shot on {order:?}"
        );
        assert_eq!(fired_back, answers, "{order:?}");
        assert_eq!(
            health(&sim, guard) < start,
            fired_back,
            "return damage on {order:?}"
        );
        if order != MissionType::Guard {
            assert!(arrived, "the Grizzly must finish its {order:?} order");
        }
    }
}

#[test]
fn infantry_returns_fire_on_a_slave_freed_to_neutral() {
    // One slave keeps the return shot and its damage attributable to the same attacker.
    let patch = IniFile::from_str("[YAREFN]\nSlavesNumber=1\n");
    let Some(battle) = retail_battle_rules_for_map_with_patch("Hills.mmx", &patch) else {
        return;
    };
    let rules = &battle.rules;
    let mut sim = skirmish(rules);
    let miner = sim
        .spawn_object("YAREFN", "Russians", 16, 16, 0, rules)
        .unwrap();
    sim.deploy_slaves(
        miner,
        rules,
        Some(rules.overlay_registry()),
        &mut FrameEffects::default(),
    );
    let slave = sim
        .entities()
        .values_with_status()
        .find(|(unit, status)| unit.seldom.slave.owner() == Some(miner) && !status.in_limbo())
        .expect("a slave outside its miner")
        .0
        .stable_id();
    // Superweapon damage carries a house but has no attacking unit for the slave to join.
    let blast = EntityDamageEvent::direct_receiver(
        miner,
        100_000,
        0,
        RAD_NO_ATTACKER,
        sim.session().current_house(),
        sim.intern("NUKE"),
        ReceiverCallFlags {
            ignore_defenses: true,
            arg6: false,
        },
    );
    sim.commit_noncombat_aoe_hits(
        rules,
        Some(rules.overlay_registry()),
        &[blast],
        &mut FrameEffects::default(),
    );
    let freed = sim.entities().get(slave).unwrap();
    assert_eq!(sim.interner().resolve(freed.owner()), "Neutral");
    assert_eq!(freed.seldom.slave.owner(), None);
    let (x, y) = (freed.position.rx(), freed.position.ry());
    let defender = [(x + 1, y), (x, y + 1), (x - 1, y), (x, y - 1)]
        .into_iter()
        .find_map(|(x, y)| sim.spawn_object("E2", "Americans", x, y, 0, rules))
        .expect("a Conscript within shovel range");
    let slave_start = health(&sim, slave);
    let defender_start = health(&sim, defender);
    let mut fired_back = false;
    for _ in 0..240 {
        let frame = step(&mut sim, rules);
        if frame
            .fire_events
            .iter()
            .any(|shot| shot.attacker_id == defender && shot.target == TargetKind::Entity(slave))
        {
            assert!(
                health(&sim, defender) < defender_start,
                "the freed slave must hit before the Conscript fires"
            );
            fired_back = true;
        }
        if fired_back && health(&sim, slave) < slave_start {
            break;
        }
    }
    assert!(
        health(&sim, defender) < defender_start,
        "the freed slave must land a shovel hit"
    );
    assert!(
        fired_back && health(&sim, slave) < slave_start,
        "the Conscript must damage the freed slave"
    );
}

fn slave_miner_return_fire_rules() -> RuleSet {
    let ini = IniFile::from_str(
        "[Sides]\n\
         GDI=Americans\n\
         Nod=Russians\n\
         Civilian=Neutral\n\
         [Countries]\n\
         0=Americans\n\
         1=Russians\n\
         2=Neutral\n\
         [Americans]\n\
         Side=GDI\n\
         [Russians]\n\
         Side=Nod\n\
         [Neutral]\n\
         Side=Civilian\n\
         MultiplayPassive=yes\n\
         [CombatDamage]\n\
         PlayerReturnFire=no\n\
         [Clear]\n\
         Buildable=yes\n\
         Foot=100%\n\
         Track=100%\n\
         Wheel=100%\n\
         [Warheads]\n\
         0=SA\n\
         [BuildingTypes]\n\
         0=GAPOWR\n\
         1=NAPOWR\n\
         2=YAREFN\n\
         [VehicleTypes]\n\
         0=SMIN\n\
         [InfantryTypes]\n\
         0=SLAV\n\
         1=SNIP\n\
         [GAPOWR]\n\
         Strength=750\n\
         Armor=wood\n\
         Power=200\n\
         Owner=Americans\n\
         [NAPOWR]\n\
         Strength=750\n\
         Armor=wood\n\
         Power=200\n\
         Owner=Russians\n\
         [YAREFN]\n\
         Strength=2000\n\
         Armor=medium\n\
         Primary=20mmRapid\n\
         Turret=yes\n\
         Sight=6\n\
         ROT=10\n\
         Owner=Americans,Russians\n\
         Enslaves=SLAV\n\
         SlavesNumber=1\n\
         SlaveRegenRate=500\n\
         SlaveReloadRate=25\n\
         UndeploysInto=SMIN\n\
         ResourceGatherer=yes\n\
         ResourceDestination=yes\n\
         [SMIN]\n\
         Strength=2000\n\
         Armor=medium\n\
         Primary=20mmRapid\n\
         Turret=yes\n\
         OpportunityFire=yes\n\
         Sight=4\n\
         Speed=4\n\
         ROT=10\n\
         Owner=Americans,Russians\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         MovementZone=Normal\n\
         Enslaves=SLAV\n\
         SlavesNumber=1\n\
         SlaveRegenRate=500\n\
         SlaveReloadRate=25\n\
         DeploysInto=YAREFN\n\
         ResourceGatherer=yes\n\
         ResourceDestination=yes\n\
         [SLAV]\n\
         Strength=125\n\
         Armor=none\n\
         Primary=SHOVEL\n\
         Slaved=yes\n\
         Sight=5\n\
         Speed=3\n\
         ROT=10\n\
         Owner=Americans,Russians,Neutral\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         MovementZone=Infantry\n\
         [SNIP]\n\
         Strength=125\n\
         Armor=none\n\
         Primary=LongRifle\n\
         Sight=10\n\
         Speed=3\n\
         ROT=10\n\
         Owner=Neutral\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         MovementZone=Infantry\n\
         [20mmRapid]\n\
         Damage=25\n\
         ROF=15\n\
         Range=5\n\
         Speed=100\n\
         Projectile=InvisibleLow\n\
         Warhead=SA\n\
         [SHOVEL]\n\
         Damage=10\n\
         ROF=25\n\
         Range=1.8\n\
         Speed=100\n\
         Projectile=InvisibleLow\n\
         Warhead=SA\n\
         [LongRifle]\n\
         Damage=15\n\
         ROF=25\n\
         Range=10\n\
         Speed=100\n\
         Projectile=InvisibleLow\n\
         Warhead=SA\n\
         [InvisibleLow]\n\
         Inviso=yes\n\
         Image=none\n\
         [SA]\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Guard]\n\
         Rate=.016\n\
         AARate=.016\n\
         Retaliate=yes\n\
         [Attack]\n\
         Rate=.016\n\
         AARate=.016\n\
         Retaliate=yes\n\
         [Move]\n\
         Rate=.016\n\
         AARate=.016\n\
         Retaliate=no\n",
    );
    let art = IniFile::from_str(
        "[GAPOWR]\nFoundation=1x1\n\
         [NAPOWR]\nFoundation=1x1\n\
         [YAREFN]\nFoundation=2x2\n",
    );
    RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("slave miner return-fire rules")
}

#[test]
fn deployed_slave_miner_returns_fire_on_neutral_freed_slave_without_stopping_work() {
    use crate::sim::slave_manager::ManagerState;

    let rules = slave_miner_return_fire_rules();
    let mut sim = skirmish(&rules);
    let yarefn = sim
        .spawn_object("YAREFN", "Americans", 16, 16, 0, &rules)
        .expect("deployed slave miner");
    let slave = sim
        .spawn_object("SLAV", "Neutral", 18, 16, 0, &rules)
        .expect("neutral freed slave");
    // Let YAREFN's SlaveManager advance from Ready -> Working before combat.
    for _ in 0..12 {
        step(&mut sim, &rules);
    }
    assert_eq!(
        sim.substrate
            .slave_managers
            .get(yarefn)
            .map(crate::sim::slave_manager::SlaveManager::state),
        Some(ManagerState::Working),
        "deployed YAREFN must enter ManagerState::Working"
    );
    let order = Command::Attack {
        attacker_id: slave,
        target_id: yarefn,
    };
    assert!(sim.apply_command("Neutral", &order, Some(&rules)));

    let yarefn_start = health(&sim, yarefn);
    let slave_start = health(&sim, slave);
    let mut fired_back = false;
    for _ in 0..160 {
        let frame = step(&mut sim, &rules);
        if frame
            .fire_events
            .iter()
            .any(|shot| shot.attacker_id == yarefn && shot.target == TargetKind::Entity(slave))
        {
            assert!(
                health(&sim, yarefn) < yarefn_start,
                "YAREFN must only fire back after the neutral slave hits it"
            );
            fired_back = true;
        }
        if fired_back && health(&sim, slave) < slave_start {
            break;
        }
    }
    assert!(
        health(&sim, yarefn) < yarefn_start,
        "neutral freed slave must land a hit on YAREFN"
    );
    assert!(
        fired_back && health(&sim, slave) < slave_start,
        "deployed YAREFN must return fire and damage the neutral freed slave"
    );
    assert_eq!(
        sim.substrate
            .slave_managers
            .get(yarefn)
            .map(crate::sim::slave_manager::SlaveManager::state),
        Some(ManagerState::Working),
        "YAREFN must remain in ManagerState::Working while returning fire"
    );
}

#[test]
fn mobile_slave_miner_returns_fire_on_neutral_slave_without_stopping_move() {
    use crate::sim::components::NavTargetRef;

    let rules = slave_miner_return_fire_rules();
    let mut sim = skirmish(&rules);
    let smin = sim
        .spawn_object("SMIN", "Americans", 14, 16, 0, &rules)
        .expect("mobile slave miner");
    let slave = sim
        .spawn_object("SLAV", "Neutral", 15, 16, 0, &rules)
        .expect("neutral freed slave");
    // Give the neutral slave enough HP to survive the drive-by so we can also
    // verify SMIN drops the passively-acquired return-fire target once out of
    // weapon range at the destination.
    sim.substrate
        .entities
        .health_mut_for_test(slave)
        .unwrap()
        .set_for_test(1000);
    let move_order = Command::Move {
        entity_id: smin,
        target_rx: 24,
        target_ry: 16,
    };
    assert!(sim.apply_command("Americans", &move_order, Some(&rules)));
    let attack_order = Command::Attack {
        attacker_id: slave,
        target_id: smin,
    };
    assert!(sim.apply_command("Neutral", &attack_order, Some(&rules)));

    let smin_start = health(&sim, smin);
    let slave_start = health(&sim, slave);
    let mut fired_back = false;
    let mut nav_preserved_on_hit = false;
    let mut arrived = false;
    let mut dropped_out_of_range_target = false;
    for _ in 0..320 {
        let frame = step(&mut sim, &rules);
        if !nav_preserved_on_hit && health(&sim, smin) < smin_start {
            let entity = sim.entities().get(smin).unwrap();
            assert_eq!(
                sim.entities().mission(smin).unwrap().current().known(),
                Some(MissionType::Move),
                "SMIN must stay on Move mission when returning fire"
            );
            assert_eq!(
                entity.navigation.nav_com(),
                Some(NavTargetRef::cell(24, 16)),
                "SMIN must keep its NavCom destination intact"
            );
            assert!(
                sim.substrate
                    .entities
                    .passive_scan(smin)
                    .is_some_and(crate::sim::world::PassiveScan::acquired),
                "SMIN return-fire target must be marked passively acquired"
            );
            // Hold the slave in place at (15, 16) after its first hit so SMIN
            // drives well outside 20mmRapid's 5-cell range.
            let stop_slave = Command::Guard {
                entity_id: slave,
                target: None,
            };
            assert!(sim.apply_command("Neutral", &stop_slave, Some(&rules)));
            nav_preserved_on_hit = true;
        }
        if frame
            .fire_events
            .iter()
            .any(|shot| shot.attacker_id == smin && shot.target == TargetKind::Entity(slave))
        {
            fired_back = true;
        }
        let smin_entity = sim.entities().get(smin).unwrap();
        if (smin_entity.position.rx(), smin_entity.position.ry()) == (24, 16) {
            arrived = true;
            if sim.entities().attack_target_of(smin).is_none() {
                dropped_out_of_range_target = true;
                break;
            }
        }
    }
    assert!(
        nav_preserved_on_hit,
        "neutral freed slave must hit moving SMIN without clearing its Move NavCom"
    );
    assert!(
        fired_back && health(&sim, slave) < slave_start,
        "moving SMIN must fire back on the move and damage the neutral freed slave"
    );
    assert!(
        arrived,
        "moving SMIN must finish its Move order and arrive at (24, 16)"
    );
    assert!(
        health(&sim, slave) > 0,
        "test setup must keep the neutral slave alive to exercise out-of-range drop"
    );
    assert!(
        dropped_out_of_range_target,
        "SMIN must drop its return-fire target once the attacker is out of weapon range"
    );
}

#[test]
fn slave_miner_returns_fire_on_no_harvester_auto_attack_slave_and_ignores_out_of_range() {
    let rules = slave_miner_return_fire_rules();

    // Part A: Enemy-owned freed slave spared by No Harvester Auto-Attack.
    let mut sim = skirmish(&rules);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .no_harvester_auto_attack = true;
    let yarefn = sim
        .spawn_object("YAREFN", "Americans", 16, 16, 0, &rules)
        .expect("deployed slave miner");
    let enemy_slave = sim
        .spawn_object("SLAV", "Russians", 18, 16, 0, &rules)
        .expect("enemy freed slave");
    // Before attacking, No Harvester Auto-Attack keeps YAREFN from auto-acquiring SLAV.
    for _ in 0..12 {
        step(&mut sim, &rules);
    }
    assert_eq!(
        sim.entities().attack_target_of(yarefn),
        None,
        "No Harvester Auto-Attack must still spare peaceful enemy SLAV from passive scans"
    );
    let order = Command::Attack {
        attacker_id: enemy_slave,
        target_id: yarefn,
    };
    assert!(sim.apply_command("Russians", &order, Some(&rules)));
    let slave_start = health(&sim, enemy_slave);
    let mut fired_back = false;
    for _ in 0..160 {
        let frame = step(&mut sim, &rules);
        if frame.fire_events.iter().any(|shot| {
            shot.attacker_id == yarefn && shot.target == TargetKind::Entity(enemy_slave)
        }) {
            fired_back = true;
        }
        if fired_back && health(&sim, enemy_slave) < slave_start {
            break;
        }
    }
    assert!(
        fired_back && health(&sim, enemy_slave) < slave_start,
        "YAREFN must return fire when an enemy freed slave hits it under No Harvester Auto-Attack"
    );

    // Part B: Out-of-range neutral sniper (8 cells away vs 20mmRapid range 5)
    // must NOT be targeted by SMIN.
    let mut far_sim = skirmish(&rules);
    let smin = far_sim
        .spawn_object("SMIN", "Americans", 14, 16, 0, &rules)
        .expect("mobile slave miner");
    let sniper = far_sim
        .spawn_object("SNIP", "Neutral", 22, 16, 0, &rules)
        .expect("out-of-range neutral sniper");
    let snipe_order = Command::Attack {
        attacker_id: sniper,
        target_id: smin,
    };
    assert!(far_sim.apply_command("Neutral", &snipe_order, Some(&rules)));
    let smin_start = health(&far_sim, smin);
    for _ in 0..80 {
        step(&mut far_sim, &rules);
        if health(&far_sim, smin) < smin_start {
            break;
        }
    }
    assert!(
        health(&far_sim, smin) < smin_start,
        "neutral sniper must land a hit from out of SMIN range"
    );
    assert_eq!(
        far_sim.entities().attack_target_of(smin),
        None,
        "SMIN must not lock onto an out-of-range attacker"
    );
}

#[test]
fn slave_miner_return_fire_skips_packing_refinery_and_unloading_miner() {
    let rules = slave_miner_return_fire_rules();

    // Part A: YAREFN with Selling queued (not yet commenced) must not acquire
    // TarCom when hit, otherwise Mission_Guard would overwrite queued Selling
    // with Attack.
    let mut sim = skirmish(&rules);
    let yarefn = sim
        .spawn_object("YAREFN", "Americans", 16, 16, 0, &rules)
        .expect("deployed slave miner");
    let slave = sim
        .spawn_object("SLAV", "Neutral", 18, 16, 0, &rules)
        .expect("neutral freed slave");
    let now = sim.session.binary_frame();
    let _ = crate::sim::mission::authority::mission_queue_exact(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.substrate.miners,
        &sim.interner,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        now,
        yarefn,
        MissionId::from_known(MissionType::Selling),
        0,
        now,
        &crate::sim::mission::authority::LiveReadyInputProvider { rules: &rules },
    );
    assert_eq!(
        sim.entities().mission(yarefn).unwrap().queued().known(),
        Some(MissionType::Selling),
        "test setup must leave Selling queued (not yet commenced)"
    );
    assert!(!combat_targeting::slave_miner_should_return_fire(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.substrate.slave_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        &rules,
        yarefn,
        slave,
    ));

    // Only mobile missions that can release a passive target may acquire one.
    let smin = sim
        .spawn_object("SMIN", "Americans", 12, 16, 0, &rules)
        .expect("mobile slave miner");
    let slave2 = sim
        .spawn_object("SLAV", "Neutral", 13, 16, 0, &rules)
        .expect("adjacent neutral freed slave");
    let now = sim.session.binary_frame();
    for blocked_mission in [
        MissionType::Sticky,
        MissionType::Unload,
        MissionType::AreaGuard,
        MissionType::Stop,
    ] {
        sim.substrate
            .mission_assign_exact(smin, MissionId::from_known(blocked_mission), now)
            .unwrap();
        assert!(
            !combat_targeting::slave_miner_should_return_fire(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.substrate.spawn_managers,
                &sim.substrate.slave_managers,
                &sim.bombs,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.fog,
                &sim.house_alliances,
                &sim.active_wave_links,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.power_states,
                &rules,
                smin,
                slave2,
            ),
            "SMIN on {blocked_mission:?} must not trigger target-only return fire"
        );
    }
}

#[test]
fn slave_miner_custom_return_fire_obeys_mind_control_threat_delay() {
    use crate::sim::capture_manager::CaptureManagerState;

    let Some(mut battle) = retail_battle_rules() else {
        return;
    };
    battle.rules.set_phobos_for_test(true);
    let rules = battle.rules;
    let mut sim = skirmish(&rules);
    sim.session_mut_for_test().set_binary_frame_for_test(100);
    let smin = sim
        .spawn_object("SMIN", "Americans", 12, 16, 0, &rules)
        .expect("mobile slave miner");
    let controlled = sim
        .spawn_object("MTNK", "Americans", 13, 16, 0, &rules)
        .expect("future mind-controlled attacker");
    let controller = sim
        .spawn_object("MTNK", "Neutral", 14, 16, 0, &rules)
        .expect("neutral controller");
    let now = sim.session.binary_frame();
    sim.substrate
        .entities
        .mission_mut_for_test(smin)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Guard), now);
    sim.substrate
        .entities
        .get_mut(controller)
        .unwrap()
        .set_capture_manager_for_test(Box::new(CaptureManagerState::with_victims_for_test(
            1,
            false,
            &[],
        )));
    assert!(sim.capture_unit_with_ring(
        controller,
        controlled,
        None,
        120,
        &rules,
        None,
        &mut FrameEffects::default(),
    ));
    assert_eq!(
        sim.substrate.entities.get(controlled).unwrap().owner(),
        sim.interner.intern("Neutral"),
        "capture transfers the attacker to the neutral controller"
    );
    let should_fire = combat_targeting::slave_miner_should_return_fire(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.substrate.slave_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        &rules,
        smin,
        controlled,
    );
    assert!(
        should_fire,
        "the Slave Miner return-fire branch admits the hit"
    );
    let queued = |sim: &mut Simulation| {
        combat_targeting::maybe_queue_slave_miner_return_fire(
            &mut sim.substrate,
            &sim.bombs,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &sim.houses,
            &sim.map,
            &sim.power_states,
            &rules,
            smin,
            controlled,
        )
    };
    assert!(
        !queued(&mut sim),
        "during ThreatDelay the custom Slave Miner return fire stays blocked"
    );
    sim.session_mut_for_test().set_binary_frame_for_test(220);
    assert!(
        queued(&mut sim),
        "once the threat frame arrives the custom return fire queues the attacker"
    );
}
