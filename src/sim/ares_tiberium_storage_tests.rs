//! Ares refinery storage through its production owners: the refinery
//! payment (DepositTiberium 10044230 into GiveTiberium 10024290), the
//! wallet's Spend_Money drain (0x004F9790) and Available_Money (0x004F6990),
//! and the store's removal at Limbo, sale, death (10023DA0) and capture.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::sim::house_state::HouseState;

/// Riparius worth 25; a 10-unit `UseStorage` refinery, a 10-unit cash
/// refinery and a 20-unit silo.
fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[Tiberiums]\n0=Riparius\n[Riparius]\nValue=25\n\
         [BuildingTypes]\n0=REFN\n1=SILO\n2=CASHREFN\n\
         [REFN]\nStrength=900\nRefinery=yes\nStorage=10\nRefinery.UseStorage=yes\n\
         [SILO]\nStrength=300\nStorage=20\n\
         [CASHREFN]\nStrength=900\nRefinery=yes\nStorage=10\n",
    ))
    .unwrap()
}

/// Riparius worth 25 and Cruentus worth 50; a `UseStorage` refinery whose
/// `[General] Storage.TiberiumIndex=` names `index`.
fn storage_index_ini(index: i32, master: &str) -> String {
    format!(
        "[General]\n{master}Storage.TiberiumIndex={index}\nWeedCapacity=100\n\
         [Tiberiums]\n0=Riparius\n1=Cruentus\n\
         [Riparius]\nValue=25\n[Cruentus]\nValue=50\n\
         [BuildingTypes]\n0=REFN\n1=SILO\n\
         [VehicleTypes]\n0=HARV\n1=WEEDER\n\
         [REFN]\nStrength=900\nRefinery=yes\nStorage=10\nRefinery.UseStorage=yes\n\
         [SILO]\nStrength=300\nStorage=20\n\
         [HARV]\nStrength=600\nHarvester=yes\nOwner=Americans\n\
         [WEEDER]\nStrength=100\nWeeder=yes\nStorage=200\nOwner=Americans\n"
    )
}

fn storage_index_rules(index: i32) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&storage_index_ini(index, ""))).unwrap()
}

fn storage_index_rules_with_phobos_off(index: i32) -> RuleSet {
    let ini = IniFile::from_str(&storage_index_ini(index, "Phobos=no\n"));
    RuleSet::from_processed_rules(&RulesLayerStack::new(ini).process().unwrap()).unwrap()
}

/// A human House holding `credits` with a storage refinery, then a silo.
fn scene(rules: &RuleSet, credits: i32) -> (Simulation, InternedId, u64, u64) {
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(owner), true, credits, 10));
    let refinery = sim
        .spawn_object("REFN", "Americans", 4, 4, 0, rules)
        .unwrap();
    let silo = sim
        .spawn_object("SILO", "Americans", 10, 10, 0, rules)
        .unwrap();
    (sim, owner, refinery, silo)
}

fn deposit(sim: &mut Simulation, rules: &RuleSet, refinery: u64, bales: i32) {
    deposit_from(sim, rules, refinery, bales, None);
}

fn deposit_from(
    sim: &mut Simulation,
    rules: &RuleSet,
    refinery: u64,
    bales: i32,
    unloader: Option<u64>,
) {
    crate::sim::miner::pay_refinery_owner(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.debug_tools,
        &mut sim.houses,
        rules,
        refinery,
        TiberiumTypeId(0),
        bales,
        unloader,
    );
}

fn stored(sim: &Simulation, id: u64) -> i32 {
    ares_ledger_store(&sim.substrate.entities, &sim.houses, id)
        .map_or(0, |store| store.total_amount())
}

fn house_stored(sim: &Simulation, owner: InternedId) -> i32 {
    sim.houses[&owner]
        .economy()
        .ares_storage()
        .house_store()
        .total_amount()
}

/// Raw ore into a `Refinery.UseStorage` refinery fills the House's Storage
/// buildings in order (refinery first, then the silo), scores 5 a unit and
/// pays nothing; Available_Money counts its value. Past the capacity the
/// rest is lost. A refinery without the key pays cash and no score.
/// The trainer's AI income percent reaches the real payment owner: a computer
/// refinery pays twice the bales, the human refinery beside it keeps retail.
#[test]
fn trainer_ai_income_scales_a_computer_refinery_payment() {
    use crate::sim::cheats::{CheatFlags, DebugSessionContext};
    let rules = rules();
    let mut sim = Simulation::new();
    let player = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(player, 0, Some(player), true, 0, 10));
    sim.session.set_current_house_for_test(Some(player));
    let computer = sim.interner.intern("Soviets");
    sim.houses
        .register(HouseState::new(computer, 1, Some(computer), false, 0, 10));
    let computer_refinery = sim
        .spawn_object("CASHREFN", "Soviets", 6, 6, 0, &rules)
        .unwrap();
    let player_refinery = sim
        .spawn_object("CASHREFN", "Americans", 10, 10, 0, &rules)
        .unwrap();
    sim.set_debug_session_context(DebugSessionContext::Offline);
    sim.set_cheat_flags(CheatFlags {
        ai_income_pct: Some(200),
        ..Default::default()
    })
    .unwrap();
    deposit(&mut sim, &rules, computer_refinery, 10);
    deposit(&mut sim, &rules, player_refinery, 10);
    assert_eq!(sim.houses[&computer].economy().credits(), 500);
    assert_eq!(sim.houses[&player].economy().credits(), 250);
}

#[test]
fn use_storage_refinery_fills_its_house_storage_in_order() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules();
    let (mut sim, owner, refinery, silo) = scene(&rules, 0);
    deposit(&mut sim, &rules, refinery, 15);
    assert_eq!((stored(&sim, refinery), stored(&sim, silo)), (10, 5));
    assert_eq!(house_stored(&sim, owner), 15);
    let economy = sim.houses[&owner].economy();
    assert_eq!((economy.credits(), economy.score()), (0, 75));
    assert_eq!(economy.available_money(), 15 * 25);

    deposit(&mut sim, &rules, refinery, 20);
    assert_eq!((stored(&sim, refinery), stored(&sim, silo)), (10, 20));
    assert_eq!(house_stored(&sim, owner), 30);
    assert_eq!(sim.houses[&owner].economy().credits(), 0);

    let cash = sim
        .spawn_object("CASHREFN", "Americans", 14, 4, 0, &rules)
        .unwrap();
    let score = sim.houses[&owner].economy().score();
    deposit(&mut sim, &rules, cash, 4);
    let economy = sim.houses[&owner].economy();
    assert_eq!((economy.credits(), economy.score()), (100, score));
    assert_eq!(stored(&sim, cash), 0);
}

#[test]
fn storage_tiberium_index_converts_a_units_raw_unload_into_the_configured_slot() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = storage_index_rules(1);
    assert_eq!(rules.general.phobos_storage_tiberium_index, 1);
    let (mut sim, owner, refinery, _silo) = scene(&rules, 0);
    let harvester = sim
        .spawn_object("HARV", "Americans", 6, 4, 0, &rules)
        .unwrap();

    // 10 Riparius bales (25 each) are 250 value; Cruentus is 50, so the
    // configured slot receives 5. The raw load pays no cash and scores 5 a
    // stored unit.
    deposit_from(&mut sim, &rules, refinery, 10, Some(harvester));

    let store = sim.houses[&owner].economy().ares_storage().house_store();
    let amounts = store.amounts();
    assert_eq!(f32::from_bits(amounts[0].bits()), 0.0);
    assert_eq!(f32::from_bits(amounts[1].bits()), 5.0);
    assert_eq!(house_stored(&sim, owner), 5);
    let economy = sim.houses[&owner].economy();
    assert_eq!((economy.credits(), economy.score()), (0, 25));
    assert_eq!(economy.available_money(), 5 * 50);
}

#[test]
fn storage_tiberium_index_outside_the_store_keeps_the_harvested_slot() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = storage_index_rules(9);
    let (mut sim, owner, refinery, _silo) = scene(&rules, 0);
    let harvester = sim
        .spawn_object("HARV", "Americans", 6, 4, 0, &rules)
        .unwrap();

    deposit_from(&mut sim, &rules, refinery, 10, Some(harvester));

    let store = sim.houses[&owner].economy().ares_storage().house_store();
    let amounts = store.amounts();
    assert_eq!(f32::from_bits(amounts[0].bits()), 10.0);
    assert_eq!(f32::from_bits(amounts[1].bits()), 0.0);
    assert_eq!(sim.houses[&owner].economy().credits(), 0);
}

#[test]
fn storage_tiberium_index_is_inert_when_phobos_is_disabled() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = storage_index_rules_with_phobos_off(1);
    assert!(!rules.phobos(), "the data master switch stays off");
    assert_eq!(
        rules.general.phobos_storage_tiberium_index, 1,
        "the key is still parsed, so the switch has to gate its effect"
    );
    let (mut sim, owner, refinery, _silo) = scene(&rules, 0);
    let harvester = sim
        .spawn_object("HARV", "Americans", 6, 4, 0, &rules)
        .unwrap();

    deposit_from(&mut sim, &rules, refinery, 10, Some(harvester));

    let store = sim.houses[&owner].economy().ares_storage().house_store();
    let amounts = store.amounts();
    assert_eq!(f32::from_bits(amounts[0].bits()), 10.0);
    assert_eq!(f32::from_bits(amounts[1].bits()), 0.0);
    assert_eq!(sim.houses[&owner].economy().credits(), 0);
}

#[test]
fn storage_tiberium_index_redirects_a_weeder_unload_too() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = storage_index_rules(1);
    assert!(
        rules.object("WEEDER").unwrap().weeder,
        "the fixture must take the Weeder arm"
    );
    let (mut sim, owner, refinery, _silo) = scene(&rules, 0);
    let weeder = sim
        .spawn_object("WEEDER", "Americans", 8, 4, 0, &rules)
        .unwrap();

    // Phobos' hook runs at the Weeder arm's branch (`0x0073E474`), before
    // `GiveWeed`; redirecting the load leaves the arm a zero amount.
    deposit_from(&mut sim, &rules, refinery, 10, Some(weeder));

    let store = sim.houses[&owner].economy().ares_storage().house_store();
    let amounts = store.amounts();
    assert_eq!(f32::from_bits(amounts[0].bits()), 0.0);
    assert_eq!(f32::from_bits(amounts[1].bits()), 5.0);
    assert_eq!(sim.houses[&owner].economy().weed_storage_total(), 0);
}

#[test]
fn a_weeder_unload_keeps_its_weed_arm_when_storage_index_is_refused() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = storage_index_rules(9);
    assert!(
        rules.object("WEEDER").unwrap().weeder,
        "the fixture must take the Weeder arm"
    );
    let (mut sim, owner, refinery, _silo) = scene(&rules, 0);
    let weeder = sim
        .spawn_object("WEEDER", "Americans", 8, 4, 0, &rules)
        .unwrap();

    // An invalid configured slot leaves the redirect off. The ordinary path
    // would store the load in the harvested slot; the Weeder arm must instead
    // keep its weed and return before that payment.
    deposit_from(&mut sim, &rules, refinery, 10, Some(weeder));

    let store = sim.houses[&owner].economy().ares_storage().house_store();
    let amounts = store.amounts();
    assert_eq!(f32::from_bits(amounts[0].bits()), 0.0);
    assert_eq!(f32::from_bits(amounts[1].bits()), 0.0);
    assert_eq!(sim.houses[&owner].economy().weed_storage_total(), 10);
}

#[test]
fn storage_tiberium_index_does_not_redirect_a_slave_deposit() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = storage_index_rules(1);
    let (mut sim, owner, refinery, _silo) = scene(&rules, 0);

    // Phobos hooks the Unit unload, not the slave's RefineTiberium path.
    deposit(&mut sim, &rules, refinery, 10);

    let store = sim.houses[&owner].economy().ares_storage().house_store();
    let amounts = store.amounts();
    assert_eq!(f32::from_bits(amounts[0].bits()), 10.0);
    assert_eq!(f32::from_bits(amounts[1].bits()), 0.0);
}
