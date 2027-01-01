//! Scenarios adapted from the author's ra2-mono paid-superweapon/preflight
//! tests and contributed under VERA's GPLv3; these use VERA's actual commands.

use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::superweapon;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};
use crate::util::save_codec;

const SOURCE: &str = "[Countries]\n0=Americans\n1=Russians\n\
    [InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
    [SuperWeaponTypes]\n0=Reveal\n1=Storm\n2=Dom\n3=Sphere\n4=Warp\n\
    [Reveal]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\nAction=PsychicReveal\n\
    [Storm]\nType=LightningStorm\nRechargeTime=1\nIsPowered=no\n\
    [Dom]\nType=PsychicDominator\nRechargeTime=1\nIsPowered=no\n\
    [Sphere]\nType=ChronoSphere\nRechargeTime=1\nPreClick=yes\nIsPowered=no\n\
    [Warp]\nType=ChronoWarp\nPostClick=yes\nPreDependent=ChronoSphere\nIsPowered=no\n";

fn rules(extra: &str) -> RuleSet {
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(SOURCE);
    ini.merge(&IniFile::from_str(extra));
    let processed = RulesLayerStack::new(ini)
        .process_with_fixed_art(&IniFile::empty())
        .unwrap();
    bound_rules(&processed)
}

fn bound_rules(processed: &ProcessedRulesLayers) -> RuleSet {
    let mut rules = RuleSet::from_processed_rules(processed).unwrap();
    let eva = crate::rules::sound_ini::EvaRegistry::from_ini(&IniFile::from_str(
        "[DialogList]\n0=EVA_InsufficientFunds\n1=CustomFunds\n",
    ));
    rules.bind_type_eva_references(processed.ini(), &eva);
    rules
}

fn world(rules: &RuleSet, credits: i32, human: bool) -> (Simulation, InternedId) {
    let mut sim = Simulation::with_seed(0x4D4F_4E45);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    sim.session.set_binary_frame_for_test(100);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, human, credits, 10));
    sim.session.set_current_house_for_test(Some(owner));
    sim.session.game_options_mut_for_test().super_weapons = true;
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    superweapon::construct_house_supers(
        &mut sim.interner,
        &mut sim.native_unique_ids,
        &mut sim.super_weapons,
        sim.session.binary_frame(),
        rules,
        owner,
        false,
    );
    (sim, owner)
}

fn ready(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    name: &str,
    once: bool,
) -> InternedId {
    let id = sim.interner.get(name).unwrap();
    assert!(superweapon::trigger_grant_super(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &sim.houses,
        &mut sim.super_weapons,
        rules,
        owner,
        id,
        once
    ));
    sim.super_weapons
        .map_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .get_mut(&id)
        .unwrap()
        .set_charged(
            rules.super_weapon(name).unwrap(),
            sim.session.binary_frame(),
        );
    sim.sound_events.clear_for_test();
    id
}

fn fire(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    id: InternedId,
    cell: (u16, u16),
) -> bool {
    let owner = sim.interner.resolve(owner).to_owned();
    (sim.apply_command_with_overlays(
        crate::sim::command::CommandSender::Player(None),
        &owner,
        &Command::LaunchSuperWeapon {
            sw_type_id: id,
            target_rx: cell.0,
            target_ry: cell.1,
        },
        rules,
        None,
        &mut FrameEffects::default(),
    ))
    .is_ok()
}

#[test]
fn superweapon_money_ordered_layers_and_saved_rules_keep_the_effective_value() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut base = IniFile::from_str(SOURCE);
    base.merge(&IniFile::from_str(
        "[Reveal]\nMoney.Amount=-500\nEVA.InsufficientFunds=CustomFunds\n",
    ));
    let mut layers = RulesLayerStack::new(base);
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[Reveal]\nRechargeTime=2\n"),
    );
    let processed = layers.process_with_fixed_art(&IniFile::empty()).unwrap();
    let bytes = save_codec::serialize(&processed).unwrap();
    let restored: ProcessedRulesLayers = save_codec::deserialize(&bytes).unwrap();
    let before = bound_rules(&processed);
    let after = bound_rules(&restored);
    assert_eq!(after.super_weapon("Reveal").unwrap().money_amount, -500);
    assert_eq!(
        after
            .super_weapon("Reveal")
            .unwrap()
            .insufficient_funds_eva
            .as_deref(),
        Some("CustomFunds")
    );
    assert_eq!(
        before.simulation_config_hash(),
        after.simulation_config_hash()
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[Reveal]\nMoney.Amount=0\nEVA.InsufficientFunds=none\n"),
    );
    let cleared = bound_rules(&layers.process_with_fixed_art(&IniFile::empty()).unwrap());
    assert_eq!(cleared.super_weapon("Reveal").unwrap().money_amount, 0);
    assert_eq!(
        cleared
            .super_weapon("Reveal")
            .unwrap()
            .insufficient_funds_eva,
        None
    );
}

#[test]
fn superweapon_money_insufficient_funds_preserve_charge_wallet_hash_and_effects() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules("[Reveal]\nMoney.Amount=-500\n");
    let (mut sim, owner) = world(&rules, 499, true);
    let id = ready(&mut sim, &rules, owner, "Reveal", false);
    let before = sim.state_hash();
    assert!(!fire(&mut sim, &rules, owner, id, (10, 10)));
    assert_eq!(sim.state_hash(), before);
    assert!(sim.super_weapons[&owner][&id].is_ready);
    assert!(
        matches!(sim.sound_events.as_slice(), [SimSoundEvent::SuperWeaponInsufficientFunds { owner: actual_owner, sw_type }] if *actual_owner == owner && *sw_type == id)
    );
}

#[test]
fn superweapon_money_positive_grant_preserves_host_wrapping_add_credits() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules("[Reveal]\nMoney.Amount=1\n");
    let (mut sim, owner) = world(&rules, i32::MAX, true);
    let id = ready(&mut sim, &rules, owner, "Reveal", false);
    assert!(fire(&mut sim, &rules, owner, id, (10, 10)));
    assert_eq!(sim.houses[&owner].economy().credits(), i32::MIN);
}

#[test]
fn superweapon_money_minimum_signed_cost_cannot_overflow_into_a_reward() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules("[Reveal]\nMoney.Amount=-2147483648\n");
    let (mut sim, owner) = world(&rules, i32::MAX, true);
    let id = ready(&mut sim, &rules, owner, "Reveal", false);
    let before = sim.state_hash();
    assert!(!fire(&mut sim, &rules, owner, id, (10, 10)));
    assert_eq!(sim.state_hash(), before);
}

#[test]
fn superweapon_money_resolved_amount_participates_in_configuration_hash() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut rules = rules("");
    let baseline = rules.simulation_config_hash();
    rules.super_weapons.get_mut("Reveal").unwrap().money_amount = -500;
    assert_ne!(rules.simulation_config_hash(), baseline);
    rules.super_weapons.get_mut("Reveal").unwrap().money_amount = 0;
    assert_eq!(rules.simulation_config_hash(), baseline);
}

#[test]
fn superweapon_money_saved_wallet_and_charge_do_not_repeat_settlement() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    use crate::sim::snapshot::GameSnapshot;
    let rules = rules("[Reveal]\nMoney.Amount=-500\n");
    let (mut sim, owner) = world(&rules, 1000, true);
    let id = ready(&mut sim, &rules, owner, "Reveal", true);
    assert!(fire(&mut sim, &rules, owner, id, (10, 10)));
    let bytes = GameSnapshot::save_validated(&sim, 0, rules.simulation_config_hash(), "paid", 0);
    let saved: GameSnapshot = save_codec::deserialize(&bytes).unwrap();
    let mut restored = saved.sim;
    // Headless synthetic fixture: restore the same map/rules resources through
    // their normal owners before rebuilding the skipped simulation indexes.
    crate::sim::arena_fixture::flat_ground(&mut restored, &rules);
    restored.resolve_type_handles(&rules);
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(restored.houses[&owner].economy().credits(), 500);
    assert_eq!(restored.houses[&owner].economy().spent_credits(), 500);
    assert!(!fire(&mut restored, &rules, owner, id, (10, 10)));
    assert_eq!(restored.houses[&owner].economy().credits(), 500);
}

#[path = "money_two_stage_tests.rs"]
mod two_stage_tests;

#[test]
fn paid_battery_checks_funds_and_charges_once_per_activation() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules(
        "[SuperWeaponTypes]\n5=Boost\n[Boost]\nType=Battery\nRechargeTime=1\n\
         IsPowered=no\nMoney.Amount=-800\nSW.Unstoppable=yes\nSW.ChargeToDrainRatio=.2\n",
    );
    for credits in [799, 800, 2000] {
        let (mut sim, owner) = world(&rules, credits, true);
        let id = ready(&mut sim, &rules, owner, "Boost", false);
        let launched = credits >= 800;
        assert_eq!(fire(&mut sim, &rules, owner, id, (0, 0)), launched);
        assert!(!fire(&mut sim, &rules, owner, id, (0, 0)));
        let instance = &sim.super_weapons[&owner][&id];
        assert_eq!(instance.charge_drain_state(), if launched { 2 } else { 1 });
        assert_eq!(instance.ares_launch_count, i32::from(launched));
        assert_eq!(
            sim.houses[&owner].economy().credits(),
            credits - 800 * i32::from(launched)
        );
    }
}

#[test]
fn a_paid_battery_can_be_stopped_without_another_fee_or_reward() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for amount in [-100, 100] {
        let rules = rules(&format!(
            "[BuildingTypes]\n0=TOWER\n[TOWER]\nStrength=500\n\
             [SuperWeaponTypes]\n5=Boost\n[Boost]\nType=Battery\nRechargeTime=1\n\
             IsPowered=no\nMoney.Amount={amount}\nSW.Unstoppable=no\nBattery.Overpower=TOWER\n"
        ));
        let (mut sim, owner) = world(&rules, 100, true);
        let id = ready(&mut sim, &rules, owner, "Boost", false);
        assert!(fire(&mut sim, &rules, owner, id, (0, 0)));
        assert!(sim.power_states.get(&owner).unwrap().overpowers("TOWER"));
        let views = superweapon::superweapon_views_for_owner(&sim, &rules, &owner);
        let view = views.iter().find(|view| view.type_id == id).unwrap();
        assert!(view.can_fire && view.can_afford && view.ares_refusal.is_none());
        assert!(fire(&mut sim, &rules, owner, id, (0, 0)));
        assert!(!sim.power_states.get(&owner).unwrap().overpowers("TOWER"));
        assert_eq!(sim.super_weapons[&owner][&id].charge_drain_state(), 1);
        assert_eq!(sim.super_weapons[&owner][&id].ares_launch_count, 1);
        assert_eq!(sim.houses[&owner].economy().credits(), 100 + amount);
    }
}

fn paid_boost(extra: &str) -> RuleSet {
    rules(&format!(
        "[SuperWeaponTypes]\n5=Boost\n[Boost]\nType=Battery\nRechargeTime=1\n\
         IsPowered=no\nMoney.Amount=-100\nSW.Unstoppable=no\nSW.ChargeToDrainRatio=.5\n{extra}"
    ))
}

#[test]
fn paid_battery_reset_keeps_the_charge_drain_click_and_converts_elapsed_time() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = paid_boost("");
    let (mut sim, owner) = world(&rules, 100, true);
    let id = ready(&mut sim, &rules, owner, "Boost", false);
    superweapon::reset_super(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &mut sim.sound_events,
        &mut sim.super_weapons,
        &rules,
        owner,
        "Boost",
    );
    sim.session.set_binary_frame_for_test(140);
    let instance = &sim.super_weapons[&owner][&id];
    assert!(!instance.is_ready());
    assert_eq!(instance.charge_drain_state(), 1);
    let views = superweapon::superweapon_views_for_owner(&sim, &rules, &owner);
    let view = views.iter().find(|view| view.type_id == id).unwrap();
    assert!(view.can_fire && view.ares_refusal.is_none());
    assert!(fire(&mut sim, &rules, owner, id, (0, 0)));
    let instance = &sim.super_weapons[&owner][&id];
    assert_eq!(instance.charge_drain_state(), 2);
    assert_eq!(instance.charge_remaining(140), 20);
    assert_eq!(sim.houses[&owner].economy().credits(), 0);
}

#[test]
fn paid_battery_stop_is_shared_by_direct_and_selected_fire() {
    use superweapon::SuperWeaponTargetSource::{Automatic, Manual, SelectedAutomatic};
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = paid_boost("");
    for source in [None, Some(Manual), Some(Automatic), Some(SelectedAutomatic)] {
        let (mut sim, owner) = world(&rules, 100, false);
        let id = ready(&mut sim, &rules, owner, "Boost", false);
        let effects = &mut FrameEffects::default();
        assert!(sim.fire_super_weapon(&rules, owner, id, (0, 0), None, effects, false));
        let stopped = match source {
            None => sim.fire_super_weapon(&rules, owner, id, (0, 0), None, effects, false),
            Some(Automatic) => superweapon::ai_fire::fire_extension_automatic(
                &mut sim, &rules, owner, id, None, None, effects, false,
            ),
            Some(source) => sim.fire_super_weapon_selected(
                &rules,
                owner,
                id,
                None,
                (0, 0),
                None,
                effects,
                source,
                None,
            ),
        };
        assert!(stopped);
        let instance = &sim.super_weapons[&owner][&id];
        assert_eq!(instance.charge_drain_state(), 1);
        assert_eq!(instance.ares_launch_count, 1);
        assert_eq!(sim.houses[&owner].economy().credits(), 0);
    }
}

#[test]
fn paid_battery_manual_stop_obeys_the_same_policy_as_the_cameo() {
    use superweapon::AresCameoRefusal::{CannotFire, ManualFireDisabled};
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for (policy, refusal) in [
        (
            "SW.AutoFire=yes\nSW.ManualFire=no\n",
            Some(ManualFireDisabled),
        ),
        (
            "SW.UseAITargeting=yes\nSW.AITargeting=Offensive\n",
            Some(CannotFire),
        ),
        ("SW.UseAITargeting=yes\nSW.AITargeting=NoTarget\n", None),
    ] {
        let rules = paid_boost(policy);
        let (mut sim, owner) = world(&rules, 100, true);
        let id = ready(&mut sim, &rules, owner, "Boost", false);
        let effects = &mut FrameEffects::default();
        assert!(sim.fire_super_weapon(&rules, owner, id, (0, 0), None, effects, false));
        let views = superweapon::superweapon_views_for_owner(&sim, &rules, &owner);
        let view = views.iter().find(|view| view.type_id == id).unwrap();
        assert!(view.can_fire && view.can_afford);
        assert_eq!(view.constraints_blocked, refusal == Some(CannotFire));
        assert_eq!(view.ares_refusal, refusal);
        assert_eq!(fire(&mut sim, &rules, owner, id, (0, 0)), refusal.is_none());
        if refusal.is_some() {
            assert_eq!(sim.super_weapons[&owner][&id].charge_drain_state(), 2);
            // A script can still issue an explicit stop without a new target.
            assert!(sim.fire_super_weapon(&rules, owner, id, (0, 0), None, effects, false));
        }
        assert_eq!(sim.super_weapons[&owner][&id].charge_drain_state(), 1);
        assert_eq!(sim.houses[&owner].economy().credits(), 0);
    }
}

#[test]
fn paid_battery_settles_before_synchronous_launch_listeners() {
    use crate::sim::ext_modules::{ExtDriverVTable, ModuleOffer, ModuleSource};
    use crate::sim::trigger_runtime::{ModuleTrigger, TriggerScope};
    use vera20k_wasm_ext_abi::triggers::{
        EVENT_SUPER_WEAPON_LAUNCHED, EventDef, Repeat, TriggerDef,
    };

    // Model an immediate AddMoney(-1) action at the module boundary. If
    // the listener runs first, the second affordability check loses the fee.
    static DRIVER: ExtDriverVTable = ExtDriverVTable {
        run_phase: |_, _, _, _| {},
        decide: |_, _, _| Default::default(),
        raise_event: |_, _, _, _| {},
        apply_offer: |sim, _, _, _, _, offer| {
            if let ModuleOffer::SuperWeaponLaunched { house: Some(h), .. } = offer {
                sim.add_credits(sim.houses.order()[h as usize], -1);
            }
        },
        take_due_orders: |_, _, _, _, _, _, _, _| Vec::new(),
        raise_command_outcome: |_, _, _, _, _, _| {},
        receive_message: |_, _, _, _, _, _| Ok(()),
        restore: |_, _, _, _, _| Ok(()),
    };
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules(
        "[SuperWeaponTypes]\n5=Boost\n[Boost]\nType=Battery\nRechargeTime=1\n\
         IsPowered=no\nMoney.Amount=-100\n",
    );
    let (mut sim, owner) = world(&rules, 100, true);
    let id = ready(&mut sim, &rules, owner, "Boost", false);
    let def = TriggerDef {
        house: -1,
        repeat: Repeat::Repeating,
        difficulty: 0b111,
        flags: 0,
        decide_key: -1,
        events: vec![EventDef {
            kind: EVENT_SUPER_WEAPON_LAUNCHED,
            op: 0,
            id: 0,
            value: 0,
            interval: 0,
            clauses: Vec::new(),
        }],
        actions: Vec::new(),
    };
    let listener = ModuleTrigger::new(
        ModuleSource::Map,
        &def,
        None,
        TriggerScope::Global,
        vec![],
        0,
    );
    sim.trigger_runtime
        .module_triggers_mut()
        .create(1, listener);
    sim.attach_ext_driver(&DRIVER);
    assert!(fire(&mut sim, &rules, owner, id, (0, 0)));
    assert_eq!(sim.houses[&owner].economy().credits(), -1);
}
