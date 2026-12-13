//! Adapted ra2-mono UnitDelivery scenarios, through VERA's production owners.
//! Contributed under VERA's GPLv3, from the author's earlier ra2-mono work.
//! These are synthetic Rust regressions, not native executable comparisons.
use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::sim::command::Command;
use crate::sim::house_state::HouseState;
use crate::sim::superweapon::{construct_house_supers, trigger_grant_super};
use crate::sim::world::intern_rule_type_ids;

const RULES: &str = "[Countries]\n0=Americans\n1=Russians\n2=Neutral\n3=Special\n4=CIVONE\n5=CIVTWO\n\
 [Sides]\nAllied=Americans\nSoviet=Russians\nCivilian=CIVONE,CIVTWO\n\
 [InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MTNK\n[AircraftTypes]\n0=ORCA\n\
 [BuildingTypes]\n0=GAPOWR\n\
 [E1]\nStrength=100\nSpeed=4\nSpeedType=Foot\n\
 Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
 [MTNK]\nStrength=300\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\n\
 Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
 [ORCA]\nStrength=150\nSpeed=8\nSpeedType=Winged\nMovementZone=Fly\n\
 Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n\
 [GAPOWR]\nStrength=1000\nPower=200\nBaseNormal=yes\nAdjacent=1\n\
 [SuperWeaponTypes]\n0=Delivery\n[Delivery]\nType=UnitDelivery\nRechargeTime=1\n\
 IsPowered=no\nAction=Custom\nDeliver.Types=MTNK\n";
const ART: &str = "[GAPOWR]\nFoundation=1x1\n";

fn rules(extra: &str) -> RuleSet {
    rules_with_art(extra, ART)
}

fn rules_with_art(extra: &str, art: &str) -> RuleSet {
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(RULES);
    ini.merge(&IniFile::from_str(extra));
    let processed = RulesLayerStack::new(ini)
        .process_with_fixed_art(&IniFile::from_str(art))
        .unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    let sounds = crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=DeliveryCue\n[DeliveryCue]\nSounds=delivery\n",
    ));
    rules.bind_type_sound_references(processed.ini(), &sounds);
    rules
}

fn world(rules: &RuleSet) -> Simulation {
    let mut sim = Simulation::with_seed(0);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    for (name, human) in [
        ("Americans", true),
        ("Russians", false),
        ("Neutral", false),
        ("Special", false),
        ("CIVONE", false),
        ("CIVTWO", false),
    ] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, 0, Some(id), human, 2000, 10));
        construct_house_supers(
            &mut sim.interner,
            &mut sim.native_unique_ids,
            &mut sim.super_weapons,
            sim.session.binary_frame(),
            rules,
            id,
            false,
        );
    }
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session.game_options_mut_for_test().super_weapons = true;
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    sim
}

fn charge(sim: &mut Simulation, rules: &RuleSet, owner: &str) -> (InternedId, InternedId) {
    let owner = sim.interner.get(owner).unwrap();
    let sw = sim.interner.get("Delivery").unwrap();
    assert!(trigger_grant_super(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &sim.houses,
        &mut sim.super_weapons,
        rules,
        owner,
        sw,
        false
    ));
    let instance = sim
        .super_weapons
        .map_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .get_mut(&sw)
        .unwrap();
    instance.is_ready = true;
    instance.charge_start_tick = sim.session.binary_frame() as i32;
    instance.charge_duration = 1;
    (owner, sw)
}

fn fire(sim: &mut Simulation, rules: &RuleSet, owner: &str, cell: (u16, u16)) {
    let (_, sw) = charge(sim, rules, owner);
    let _ = sim.apply_command_with_overlays(
        crate::sim::command::CommandSender::Player(None),
        owner,
        &Command::LaunchSuperWeapon {
            sw_type_id: sw,
            target_rx: cell.0,
            target_ry: cell.1,
        },
        rules,
        None,
        &mut FrameEffects::default(),
    );
}

fn payloads(sim: &Simulation, name: &str) -> Vec<u64> {
    sim.substrate
        .entities
        .values()
        .filter(|entity| {
            sim.interner
                .resolve(entity.type_ref())
                .eq_ignore_ascii_case(name)
        })
        .map(|entity| entity.stable_id())
        .collect()
}

#[test]
fn unit_delivery_rules_layer_omissions_and_clear_survive_binary_record_roundtrip() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut layers = RulesLayerStack::new(IniFile::from_str(RULES));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str(
            "[Delivery]\nSW.Deferment=7\nDeliver.Types=mtNk,MTNK\nDeliver.Owner=neutral\n",
        ),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[Delivery]\nRechargeTime=2\n"),
    );
    let processed = layers
        .process_with_fixed_art(&IniFile::from_str(ART))
        .unwrap();
    let saved = crate::util::save_codec::serialize(&processed).unwrap();
    let restored = crate::util::save_codec::deserialize(&saved).unwrap();
    let rules = RuleSet::from_processed_rules(&restored).unwrap();
    let config = rules
        .super_weapon("Delivery")
        .unwrap()
        .unit_delivery
        .as_ref()
        .unwrap();
    assert_eq!(
        rules
            .super_weapon_metadata("Delivery")
            .unwrap()
            .launch()
            .deferment(),
        Some(7)
    );
    assert_eq!(config.types.len(), 2);
    assert_eq!(config.owner, DeliveryOwner::Neutral);
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[Delivery]\nDeliver.Types=none\n"),
    );
    let rules = RuleSet::from_processed_rules(
        &layers
            .process_with_fixed_art(&IniFile::from_str(ART))
            .unwrap(),
    )
    .unwrap();
    assert!(
        rules
            .super_weapon("Delivery")
            .unwrap()
            .unit_delivery
            .as_ref()
            .unwrap()
            .types
            .is_empty()
    );
}

#[test]
fn unit_delivery_pending_save_restores_deadline_payload_and_one_shot_completion() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules("[Delivery]\nDeliver.Types=MTNK,MTNK\nSW.ActivationSound=DeliveryCue\n");
    let mut original = world(&rules);
    fire(&mut original, &rules, "Americans", (12, 10));
    original.session.set_binary_frame_for_test(7);
    let hash = original.state_hash();
    original.unit_deliveries.pending[0].due_frame += 1;
    assert_ne!(
        original.state_hash(),
        hash,
        "deadline participates in lockstep hash"
    );
    original.unit_deliveries.pending[0].due_frame -= 1;
    let bytes = crate::sim::snapshot::GameSnapshot::save(
        &original,
        0,
        rules.simulation_config_hash(),
        "delivery",
        0,
    );
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    // The synthetic snapshot omits resident map resources. Reinstall the same
    // empty arena before resuming its saved pending delivery.
    crate::sim::arena_fixture::flat_ground(&mut restored, &rules);
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(restored.unit_deliveries, original.unit_deliveries);
    restored.sound_events.clear_for_test();
    original.sound_events.clear_for_test();
    for frame in [19, 20, 21] {
        for sim in [&mut original, &mut restored] {
            sim.session.set_binary_frame_for_test(frame);
            tick(sim, &rules, None, &mut FrameEffects::default());
            assert_eq!(payloads(sim, "MTNK").len(), if frame < 20 { 0 } else { 2 });
        }
    }
    let records = |sim: &Simulation| {
        payloads(sim, "MTNK")
            .into_iter()
            .map(|id| {
                let (entity, hot) = sim.substrate.entities.get_with_hot(id).unwrap();
                (
                    id,
                    entity.owner(),
                    entity.position.rx(),
                    entity.position.ry(),
                    hot.mission().effective(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(records(&restored), records(&original));
    assert_eq!(restored.sound_events.iter().filter(|event| matches!(event, SimSoundEvent::VocAt { sound_id, .. } if sound_id.name_in(&rules) == "DeliveryCue")).count(), 1);
}

#[test]
fn unit_delivery_base_override_survives_save_and_capture_without_affecting_ordinary_buildings() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules("[Delivery]\nSW.Deferment=0\nDeliver.Types=GAPOWR\nDeliver.BaseNormal=no\n");
    let mut sim = world(&rules);
    fire(&mut sim, &rules, "Americans", (12, 10));
    let id = payloads(&sim, "GAPOWR")[0];
    let ordinary = sim
        .spawn_object("GAPOWR", "Americans", 20, 20, 0, &rules)
        .unwrap();
    assert!(
        sim.substrate
            .entities
            .get(ordinary)
            .unwrap()
            .unit_delivery_provides_base_space()
    );
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "delivered-building", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored.map.resolved_terrain = sim.map.resolved_terrain.clone();
    restored.restore_after_snapshot_load().unwrap();
    assert!(
        !restored
            .substrate
            .entities
            .get(id)
            .unwrap()
            .unit_delivery_provides_base_space()
    );
    assert!(
        restored
            .substrate
            .entities
            .get(ordinary)
            .unwrap()
            .unit_delivery_provides_base_space()
    );
    let other = restored.interner.get("Russians").unwrap();
    restored.change_owner_with_rules(id, other, &rules, None, &mut FrameEffects::default());
    assert!(!crate::sim::production::is_within_build_area(
        &restored.substrate.occupancy,
        &restored.substrate.entities,
        &restored.interner,
        &restored.session,
        &restored.debug_tools,
        &restored.house_alliances,
        &restored.houses,
        &rules,
        "Russians",
        rules.object("GAPOWR").unwrap(),
        13,
        10
    ));
}

#[test]
fn unit_delivery_frame_wrap_and_snapshot_owner_validation() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules("[Delivery]\nSW.Deferment=4\n");
    let mut sim = world(&rules);
    sim.session.set_binary_frame_for_test(u32::MAX - 2);
    fire(&mut sim, &rules, "Americans", (12, 10));
    for frame in [u32::MAX - 1, u32::MAX, 0] {
        sim.session.set_binary_frame_for_test(frame);
        tick(&mut sim, &rules, None, &mut FrameEffects::default());
        assert!(payloads(&sim, "MTNK").is_empty());
    }
    let ghost = sim.interner.intern("MissingHouse");
    let mut bad = sim.unit_deliveries.clone();
    bad.pending[0].owner = ghost;
    assert!(bad.validate(&sim.interner, &sim.houses).is_err());
    let mut bad = sim.unit_deliveries.clone();
    bad.pending[0].due_frame = bad.pending[0].issued_frame.wrapping_sub(1);
    assert!(bad.validate(&sim.interner, &sim.houses).is_err());
    sim.session.set_binary_frame_for_test(1);
    tick(&mut sim, &rules, None, &mut FrameEffects::default());
    assert_eq!(payloads(&sim, "MTNK").len(), 1);
}

#[test]
fn superweapon_money_delivery_settles_once_at_enqueue_and_survives_save_and_provider_loss() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for amount in [-2000, 2000] {
        let rules = rules(&format!(
            "[Delivery]\nMoney.Amount={amount}\nSW.Deferment=2\nSW.AuxBuildings=GAPOWR\n[GAPOWR]\nSuperWeapon=Delivery\n"
        ));
        let mut sim = world(&rules);
        let (owner, sw) = charge(&mut sim, &rules, "Americans");
        let provider = sim
            .spawn_object("GAPOWR", "Americans", 8, 8, 0, &rules)
            .unwrap();
        if amount < 0 {
            crate::sim::credit_income::spend_money(&mut sim.houses, owner, 1);
            let before = sim.state_hash();
            assert!(!sim.fire_super_weapon(
                &rules,
                owner,
                sw,
                (12, 10),
                None,
                &mut FrameEffects::default(),
                false
            ));
            assert_eq!(sim.state_hash(), before);
            assert!(sim.unit_deliveries.pending.is_empty());
            crate::sim::credit_income::add_credits(&mut sim.houses, owner, 1);
        }
        assert!(sim.fire_super_weapon(
            &rules,
            owner,
            sw,
            (12, 10),
            None,
            &mut FrameEffects::default(),
            false
        ));
        let settled = 2000 + amount;
        assert_eq!(sim.houses[&owner].economy().credits(), settled);
        assert_eq!(sim.unit_deliveries.pending.len(), 1);
        assert!(!sim.fire_super_weapon(
            &rules,
            owner,
            sw,
            (12, 10),
            None,
            &mut FrameEffects::default(),
            false
        ));
        assert_eq!(sim.houses[&owner].economy().credits(), settled);
        sim.uninit_with_rules(provider, &rules);
        crate::sim::credit_income::add_credits(&mut sim.houses, owner, -1);
        let bytes = crate::sim::snapshot::GameSnapshot::save(
            &sim,
            0,
            rules.simulation_config_hash(),
            "paid delivery",
            0,
        );
        let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .unwrap()
            .sim;
        crate::sim::arena_fixture::flat_ground(&mut restored, &rules);
        restored.restore_after_snapshot_load().unwrap();
        for state in [&mut sim, &mut restored] {
            assert_eq!(state.houses[&owner].economy().credits(), settled - 1);
            state.session.set_binary_frame_for_test(2);
            tick(state, &rules, None, &mut FrameEffects::default());
            assert_eq!(payloads(state, "MTNK").len(), 1);
            assert!(state.unit_deliveries.pending.is_empty());
            tick(state, &rules, None, &mut FrameEffects::default());
            assert_eq!(payloads(state, "MTNK").len(), 1);
            assert_eq!(state.houses[&owner].economy().credits(), settled - 1);
        }
    }
}
