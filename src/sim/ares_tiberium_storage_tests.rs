//! Ares refinery storage through its production owners: the refinery
//! payment (DepositTiberium 10044230 into GiveTiberium 10024290), the
//! wallet's Spend_Money drain (0x004F9790) and Available_Money (0x004F6990),
//! and the store's removal at Limbo, sale, death (10023DA0) and capture.

use super::*;
use crate::rules::ini_parser::IniFile;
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
        None,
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
