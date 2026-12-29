//! Selling's upgrade branch through the live building visit. Native control
//! flow: Steam44AAB5..44AB59, ordinary status write44ABAC, Queue5B35F7.
//! Refund arithmetic remains covered by building_sale_oracle_tests.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::power_system::PowerState;
use crate::sim::world::clone_scenario_rng;
use crate::sim::world::intern_rule_type_ids;

fn sale_world() -> (Simulation, RuleSet, InternedId) {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nRefundPercent=50%\n[Countries]\n0=C0\n\
         [BuildingTypes]\n0=HOST\n1=UP_A\n2=UP_B\n\
         [HOST]\nStrength=1000\nCost=800\nUpgrades=3\n\
         [UP_A]\nStrength=100\nCost=200\nPowersUpBuilding=HOST\n\
         [UP_B]\nStrength=100\nCost=400\nPowersUpBuilding=HOST\n",
    ))
    .unwrap();
    rules.set_buildup_control_for_test("HOST", [0, 4, 1]);
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let owner = sim.interner.intern("H0");
    let country = sim.interner.intern("C0");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), true, 1000, 10));
    crate::sim::production::tests::spawn_structure(&mut sim, &rules, 1, "H0", "HOST", 10, 10);
    // A supplied damage-fire ownership slot isolates stage zero's cleanup:
    // upgrade visits retain it; the ordinary host-sale tail clears it.
    sim.substrate
        .entities
        .damage_fires_mut(1)
        .unwrap()
        .set_slot_for_test(0, Some(99));
    *sim.power_states.house_mut(owner) = PowerState::settled_for_test();
    (sim, rules, owner)
}

#[test]
fn selling_visits_refund_one_upgrade_each_before_the_host_sale_tail() {
    let (mut sim, rules, owner) = sale_world();
    let a = sim.interner.get("UP_A").unwrap();
    let b = sim.interner.get("UP_B").unwrap();
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_building_upgrades_for_test(2, [Some(a), Some(b), None]);
    begin_selling(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.sound_events,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &rules,
        1,
        crate::sim::building_construction::BuildingDown::commenced(0, false),
    );
    let next_id = sim.next_stable_object_id();
    let native_id = native_identity_cursor(sim.native_unique_ids.as_ref()).unwrap();
    let mut constructor_rng = clone_scenario_rng(&sim.scenario_rng);
    for (frame, count, credits, types) in
        [(1, 1, 1200, [Some(a), None, None]), (2, 0, 1300, [None; 3])]
    {
        constructor_rng.next_u32();
        sim.session.set_binary_frame_for_test(frame);
        sim.visit_building_down(1, &rules, None, &mut FrameEffects::default());
        let (host, host_hot) = sim.entities().get_with_hot(1).unwrap();
        let host_status = host_hot.status();
        let host_mission = host_hot.mission();
        assert_eq!(host.building_upgrades().count(), count);
        assert_eq!(*host.building_upgrades().types(), types);
        assert_eq!(host_hot.health().current(), 1000);
        assert!(host_status.is_object_alive() && !host_status.in_limbo());
        assert_eq!(host_mission.current().known(), Some(MissionType::Selling));
        assert_eq!(host_mission.queued(), MissionId::NONE);
        assert_eq!(host_mission.handler_state(), 0, "Guard Queue is refused");
        assert_eq!(sim.entities().damage_fires(1).anim_ids()[0], Some(99));
        assert_eq!(sim.houses[&owner].economy().credits(), credits);
        assert_eq!(
            sim.sound_events
                .iter()
                .filter(|event| matches!(event, SimSoundEvent::StructureSold { owner: speaker, .. } if *speaker == owner))
                .count(),
            frame as usize
        );
        assert_eq!(sim.next_stable_object_id(), next_id + u64::from(frame));
        assert_eq!(
            native_identity_cursor(sim.native_unique_ids.as_ref()),
            Some(native_id + frame)
        );
        assert_eq!(
            sim.scenario_rng().logical_state(),
            constructor_rng.logical_state()
        );
        assert!(!sim.entities().contains(next_id + u64::from(frame) - 1));
    }
    let house = &sim.houses[&owner];
    assert_eq!(house.base_projection().buildings(), [1]);
    assert_eq!(house.stats().buildings_lost(), 0);
    for upgrade in [a, b] {
        assert_eq!(
            house
                .tracking()
                .owned_count(EntityCategory::Structure, upgrade),
            0
        );
        assert_eq!(
            house
                .tracking()
                .active_count(EntityCategory::Structure, upgrade),
            0
        );
    }
    assert!(sim.substrate.pending_delete.object_ids().is_empty());
    assert!(sim.power_states[&owner].power_recheck_for_test());
    assert!(sim.power_states[&owner].radar_recheck_for_test());

    *sim.power_states.house_mut(owner) = PowerState::settled_for_test();
    sim.session.set_binary_frame_for_test(3);
    sim.visit_building_down(1, &rules, None, &mut FrameEffects::default());
    let (_, host_hot) = sim.entities().get_with_hot(1).unwrap();
    assert_eq!(
        host_hot.mission().handler_state(),
        1,
        "empty stack reaches the ordinary tail"
    );
    assert_eq!(sim.entities().damage_fires(1).anim_ids()[0], None);
    assert_eq!(sim.houses[&owner].economy().credits(), 1300);
    assert_eq!(sim.next_stable_object_id(), next_id + 2);
    assert!(!sim.power_states[&owner].power_recheck_for_test());
    assert!(!sim.power_states[&owner].radar_recheck_for_test());
}

#[test]
fn selling_a_sparse_top_slot_stays_safe_without_compacting_or_refunding() {
    let (mut sim, rules, owner) = sale_world();
    let a = sim.interner.get("UP_A").unwrap();
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_building_upgrades_for_test(3, [Some(a), None, None]);
    begin_selling(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.sound_events,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &rules,
        1,
        crate::sim::building_construction::BuildingDown::commenced(0, false),
    );
    let next_id = sim.next_stable_object_id();
    let native_id = native_identity_cursor(sim.native_unique_ids.as_ref());
    let rng = sim.scenario_rng().logical_state();
    for frame in [1, 2] {
        sim.session.set_binary_frame_for_test(frame);
        sim.visit_building_down(1, &rules, None, &mut FrameEffects::default());
    }
    let (host, host_hot) = sim.entities().get_with_hot(1).unwrap();
    assert_eq!(host.building_upgrades().count(), 3);
    assert_eq!(*host.building_upgrades().types(), [Some(a), None, None]);
    assert_eq!(host_hot.mission().handler_state(), 0);
    assert_eq!(sim.entities().damage_fires(1).anim_ids()[0], Some(99));
    assert_eq!(sim.houses[&owner].economy().credits(), 1000);
    assert_eq!(sim.next_stable_object_id(), next_id);
    assert_eq!(
        native_identity_cursor(sim.native_unique_ids.as_ref()),
        native_id
    );
    assert_eq!(sim.scenario_rng().logical_state(), rng);
    assert!(!sim.power_states[&owner].power_recheck_for_test());
    assert!(!sim.power_states[&owner].radar_recheck_for_test());
}

/// Ares 3.0 `SellTime` (`100144E0`, hook `0x447A63`): stage 1's
/// `Begin_Mode(0)` runs under the Selling mission at the sale rate bound
/// when the sale started, not the build-up's rate 1.
#[test]
fn ares_pack_up_starts_at_the_bound_sale_rate() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, mut rules, _) = sale_world();
    rules.set_buildup_sell_rate_for_test("HOST", 3);
    begin_selling(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.sound_events,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &rules,
        1,
        crate::sim::building_construction::BuildingDown::commenced(0, false),
    );
    for frame in [1, 2] {
        sim.session.set_binary_frame_for_test(frame);
        sim.visit_building_down(1, &rules, None, &mut FrameEffects::default());
    }
    let (host, host_hot) = sim.entities().get_with_hot(1).unwrap();
    assert_eq!(host_hot.mission().handler_state(), 2);
    assert_eq!(host.building_body_state(), Some(0));
    assert_eq!(host_hot.stage().rate(), 3);
}

/// A building sold while it goes up still queues its idle mode at the end of
/// the build-up, and starts it in its own turn (`0x0043FFB4..0x00440042`), when
/// its mission is already Selling. With Ares that mode has the sale's rate, 3,
/// and in a recording its own, 0.
#[test]
fn a_recorded_sale_starts_a_queued_mode_at_its_own_rate() {
    use crate::rules::cncnet_client::CncnetClient::{V9_5_3, V9_5_4};
    use crate::rules::recording_rules::RecordingRules;
    use crate::sim::building_construction::BuildingBodyMode::{Construction, Idle};
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let sold = |client: Option<_>, selling: bool| {
        let (mut sim, mut rules, _) = sale_world();
        rules.set_ares_for_test(true);
        rules.set_buildup_sell_rate_for_test("HOST", 3);
        rules.set_recording_for_test(client.map(RecordingRules::new));
        if selling {
            assert!(sim.apply_command(
                "H0",
                &crate::sim::command::Command::SellBuilding { entity_id: 1 },
                Some(&rules),
            ));
        }
        let now = sim.session.binary_frame() as i32;
        let entities = &mut sim.substrate.entities;
        entities.begin_building_body(1, Construction, now);
        entities.begin_building_body(1, Idle, now);
        sim.advance_tick(&[], Some(&rules), None, None, 33);
        let (host, hot) = sim.entities().get_with_hot(1).unwrap();
        assert_eq!(host.building_body_state(), Some(1));
        let rate = hot.stage().rate();
        let frames = (0..100).take_while(|_| {
            sim.advance_tick(&[], Some(&rules), None, None, 33);
            sim.entities().get(1).is_some()
        });
        (rate, frames.count())
    };
    // SpeedNormalize makes 4 of the 3.
    assert_eq!(sold(None, true), (4, 9));
    assert_eq!(sold(None, false), (0, 100));
    for client in [V9_5_3, V9_5_4] {
        assert_eq!(sold(Some(client), true), (0, 9), "{client:?}");
        assert_eq!(sold(Some(client), false), (0, 100), "{client:?}");
    }
}

/// Building451690's turret arm terminates the counted stack. Use two actual
/// ReadScenarioBuildings -> Unlimbo installations, rather than seeding slots.
#[test]
#[ignore = "slow; CI runs it"]
fn selling_installed_turret_upgrade_drops_the_counted_stack_after_one_refund() {
    let map = IniFile::from_str(
        "[GAPILL]\nPowersUpBuilding=GAPOWR\nTurret=yes\n[Structures]\n\
         0=Americans,GAPOWR,256,10,12,0,None,1,0,1,2,0,GAPILL,GAPILL,None,0,1\n",
    );
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&map)
    else {
        return;
    };
    let mut rules = retail.rules;
    // Supplied bound-buildup prior for Sell_Back admission; this test does not
    // compare Buildup SHP loading or playback duration.
    rules.set_buildup_control_for_test("GAPOWR", [0, 4, 1]);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4516_90);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    let owner = sim.interner.get("Americans").unwrap();
    sim.session.set_current_house_for_test(Some(owner));
    let placements = crate::map::entities::parse_map_entities(&map, 4);
    assert_eq!(sim.spawn_from_map(&placements, Some(&rules)), 3);
    let turret = sim.interner.get("GAPILL").unwrap();
    let host = sim.entities().get(1).unwrap();
    assert_eq!(host.building_upgrades().count(), 2);
    assert_eq!(
        *host.building_upgrades().types(),
        [Some(turret), Some(turret), None]
    );
    assert!(!sim.entities().is_object_alive(2));
    assert!(!sim.entities().is_object_alive(3));

    sim.apply_command(
        "Americans",
        &crate::sim::command::Command::SellBuilding { entity_id: 1 },
        Some(&rules),
    );
    assert_eq!(
        sim.entities().mission(1).unwrap().current().known(),
        Some(MissionType::Selling)
    );
    sim.session.set_binary_frame_for_test(1);
    sim.visit_building_down(1, &rules, None, &mut FrameEffects::default());
    let host = sim.entities().get(1).unwrap();
    assert_eq!(
        host.building_upgrades().count(),
        0,
        "turret removal clears the count, not every retained pointer"
    );
    assert_eq!(
        *host.building_upgrades().types(),
        [Some(turret), None, None]
    );
    let credited = sim.houses[&owner].economy().credits();
    let next_id = sim.next_stable_object_id();
    sim.session.set_binary_frame_for_test(2);
    sim.visit_building_down(1, &rules, None, &mut FrameEffects::default());
    assert_eq!(
        sim.entities().mission(1).unwrap().handler_state(),
        1,
        "the next visit starts the host sale instead of refunding another upgrade"
    );
    assert_eq!(sim.houses[&owner].economy().credits(), credited);
    assert_eq!(sim.next_stable_object_id(), next_id);
}

#[test]
fn phobos_restricted_plant_multiplies_the_refund_factory_factor() {
    use crate::rules::ruleset::HouseCostFactors;
    use crate::util::native_x87::NativeF32Bits;

    let (sim, rules, owner) = sale_world();
    let object = rules.object("HOST").unwrap();
    let factors = HouseCostFactors {
        country: [NativeF32Bits::ONE; 5],
        factory_plant: [NativeF32Bits::from_bits(0.5_f32.to_bits()); 5],
        // A restricted plant that halves this target's cost.
        restricted_factory_plant: NativeF32Bits::from_bits(0.5_f32.to_bits()),
    };
    let refund = super::type_refund(
        &rules,
        object,
        &sim.houses[&owner],
        &factors,
        sim.session.rule_policy(),
        true,
    );
    assert_eq!(refund, 200, "800 cost * 0.5 plant * 0.5 restricted plant");
}
