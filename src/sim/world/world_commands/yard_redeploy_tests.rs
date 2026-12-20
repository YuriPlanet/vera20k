//! A Wasm module's pack-up order on a Construction Yard of a computer house
//! whose `Production` a module claims (RFC 0001 6i, 6j): the receiver admits
//! it as the house's player's (`command_delegates_yard_redeploy`), so the
//! yard converts into its `UndeploysInto=` unit as a human's does, under the
//! same `MCVRedeploy` option. VERA AI's commander's orders and a module's
//! order for an unclaimed computer house keep the computer's refusal.

use super::admission::command_delegates_yard_redeploy;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandRefusal, CommandSender};
use crate::sim::house_state::HouseState;
use crate::sim::world::sim_construction::{intern_rule_type_ids, resolve_type_handles};
use crate::sim::world::{FrameEffects, Simulation};
use vera20k_wasm_ext_abi::{DOMAIN_ALL, DOMAIN_PRODUCTION};

const PLAYER: &str = "player";
const COMPUTER: &str = "computer";

fn rules() -> RuleSet {
    let ini = IniFile::from_str(
        "[Countries]\n0=Country0\n[Country0]\n[Sides]\nSide0=Country0\n\
         [General]\nBaseUnit=MCV\n\
         [VehicleTypes]\n0=MCV\n\
         [BuildingTypes]\n0=YARD\n1=PLANT\n\
         [MCV]\nStrength=1000\nSpeedType=Track\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [YARD]\nStrength=1000\nCost=1500\nUndeploysInto=MCV\n\
         ConstructionYard=yes\nPlaceAnywhere=yes\n\
         [PLANT]\nStrength=1000\nCost=800\nUndeploysInto=MCV\nPlaceAnywhere=yes\n",
    );
    let art = IniFile::from_str("[YARD]\nFoundation=4x4\n[PLANT]\nFoundation=2x2\n");
    let mut rules =
        RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("yard redeploy rules");
    // The conversion runs through the Selling mission, which needs the
    // pack-up control a real yard carries.
    rules.set_buildup_control_for_test("YARD", [0, 2, 2]);
    rules.set_buildup_control_for_test("PLANT", [0, 2, 2]);
    rules
}

/// A skirmish on an open 32x32 arena with `MCVRedeploy` as `redeploy`: a
/// human house and a computer house, each holding a `building` (the
/// player's at (4, 4), the computer's at (18, 18)). Returns the sim, the
/// player's and the computer's building.
fn scene(rules: &RuleSet, building: &str, redeploy: bool) -> (Simulation, u64, u64) {
    scene_with_policy(rules, building, redeploy, true)
}

/// [`scene`] under a stock multiplayer rule policy whose
/// `AllowsConstructionYardRedeploy` is `policy`.
fn scene_with_policy(
    rules: &RuleSet,
    building: &str,
    redeploy: bool,
    policy: bool,
) -> (Simulation, u64, u64) {
    use crate::sim::scenario_session::ScenarioGameMode;
    let mut sim = Simulation::with_seed(0x6c0d);
    sim.session.set_binary_frame_for_test(100);
    let mode = ScenarioGameMode::from_legacy_nonzero(true);
    sim.install_session_admission(
        mode,
        None,
        mode.stock_rule_policy(None)
            .with_allows_construction_yard_redeploy(policy),
    );
    assert_eq!(
        sim.session
            .rule_policy()
            .allows_construction_yard_redeploy(),
        policy
    );
    sim.session.game_options_mut_for_test().mcv_redeploy = redeploy;
    let country = sim.interner.intern("Country0");
    for (index, name, human) in [(0, PLAYER, true), (1, COMPUTER, false)] {
        let owner = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(owner, index, Some(country), human, 0, 10));
    }
    let player = sim.interner.get(PLAYER).expect("the player");
    sim.session.set_current_house_for_test(Some(player));
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    let mut spawn = |owner: &str, at: u16| {
        sim.spawn_object_at_height(building, owner, at, at, 0, 0, rules)
            .expect("the PlaceAnywhere building stands on its clear origin")
    };
    let own = spawn(PLAYER, 4);
    let computers = spawn(COMPUTER, 18);
    (sim, own, computers)
}

fn order(
    sim: &mut Simulation,
    rules: &RuleSet,
    sender: CommandSender,
    owner: &str,
    yard: u64,
) -> Result<(), CommandRefusal> {
    sim.apply_command_with_overlays(
        sender,
        owner,
        &Command::UndeployBuilding { entity_id: yard },
        rules,
        None,
        &mut FrameEffects::default(),
    )
}

fn selling(sim: &Simulation, id: u64) -> bool {
    sim.substrate
        .entities
        .get_with_hot(id)
        .is_some_and(|(entity, hot)| entity.building_down(hot.mission()))
}

/// MCVs `owner` holds on the map.
fn mcvs(sim: &Simulation, owner: &str) -> usize {
    let owner = sim.interner.get(owner).expect("the house");
    sim.substrate
        .entities
        .values()
        .filter(|entity| {
            entity.owner() == owner
                && sim.interner.resolve(entity.type_ref()) == "MCV"
                && sim
                    .entities()
                    .status(entity.stable_id())
                    .is_some_and(|status| !status.in_limbo())
        })
        .count()
}

fn money(sim: &Simulation, owner: &str) -> i32 {
    let owner = sim.interner.get(owner).expect("the house");
    sim.houses[&owner].economy().available_money()
}

/// Runs the Selling mission until `yard` leaves the map; whether it did.
fn run_pack_up(sim: &mut Simulation, rules: &RuleSet, yard: u64) -> bool {
    let [_, frames, rate] = rules.buildup_control("YARD");
    for _ in 0..(frames * rate * 4 + 240) {
        sim.advance_tick(&[], Some(rules), None, None, 67);
        if sim.entities().get(yard).is_none() {
            return true;
        }
    }
    false
}

/// The receiver's pack-up admission for the computer's Construction Yard,
/// by sender, claim and `MCVRedeploy`: only a module's order under a
/// `Production` claim, with the option on, packs it up, and the yard then
/// converts into the computer's MCV as a player's yard does.
#[test]
fn a_module_order_packs_up_a_claimed_computer_yard_as_its_player() {
    use CommandSender::{HouseOrder, ModuleOrder};
    let rules = rules();
    let others = DOMAIN_ALL as u8 & !(DOMAIN_PRODUCTION as u8);
    for (sender, claim, redeploy, policy, packs) in [
        (ModuleOrder, DOMAIN_PRODUCTION as u8, true, true, true),
        (ModuleOrder, DOMAIN_ALL as u8, true, true, true),
        // No claim: a mod or map module ordering a native computer house.
        (ModuleOrder, 0, true, true, false),
        (ModuleOrder, others, true, true, false),
        // VERA AI's commander's own order stays the computer's.
        (HouseOrder, DOMAIN_ALL as u8, true, true, false),
        // The match's `MCVRedeploy` binds the module as it binds a player.
        (ModuleOrder, DOMAIN_ALL as u8, false, true, false),
        // So does a rule policy that admits no yard pack-up.
        (ModuleOrder, DOMAIN_ALL as u8, true, false, false),
    ] {
        let case = format!("{sender:?}, claim {claim:#x}, MCVRedeploy={redeploy}, policy={policy}");
        let (mut sim, _, yard) = scene_with_policy(&rules, "YARD", redeploy, policy);
        if claim != 0 {
            assert_eq!(
                sim.claim_for_test(COMPUTER, claim, &rules),
                vera20k_wasm_ext_abi::Status::Ok,
                "{case}"
            );
        }
        let applied = order(&mut sim, &rules, sender, COMPUTER, yard);
        assert_eq!(applied.is_ok(), packs, "{case}: {applied:?}");
        assert_eq!(selling(&sim, yard), packs, "{case}");
        if packs {
            assert!(
                sim.substrate.entities.get_with_hot(yard).is_some_and(
                    |(entity, hot)| entity.sale_admitted_delegated_redeploy(hot.mission())
                ),
                "{case}: the sale keeps its admission"
            );
            assert!(run_pack_up(&mut sim, &rules, yard), "{case}");
            assert_eq!(mcvs(&sim, COMPUTER), 1, "{case}: the yard became its MCV");
            assert_eq!(money(&sim, COMPUTER), 0, "{case}: with no refund");
        } else {
            for _ in 0..60 {
                sim.advance_tick(&[], Some(&rules), None, None, 67);
            }
            assert!(
                sim.entities().get(yard).is_some(),
                "{case}: the yard stands"
            );
            assert!(!selling(&sim, yard), "{case}");
            assert_eq!(mcvs(&sim, COMPUTER), 0, "{case}");
        }
    }
}

#[test]
fn a_module_cannot_pack_up_a_yard_awaiting_placement() {
    let rules = rules();
    let (mut sim, _, yard) = scene(&rules, "YARD", true);
    assert_eq!(
        sim.claim_for_test(COMPUTER, DOMAIN_PRODUCTION as u8, &rules),
        vera20k_wasm_ext_abi::Status::Ok
    );
    sim.substrate
        .entities
        .status_mut_for_test(yard)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    assert!(sim.entities().is_object_alive(yard));
    assert_eq!(
        order(&mut sim, &rules, CommandSender::ModuleOrder, COMPUTER, yard),
        Err(CommandRefusal::Other)
    );
    assert!(!selling(&sim, yard));
}

/// The cell-click undeploy (an ARCHIVE cell, then SELL: native events
/// 1E/16) from a module on the computer's Construction Yard: under a
/// `Production` claim the SELL takes the player's sale, which packs the
/// archived yard up into its MCV with no refund while `MCVRedeploy` is on;
/// with no claim it stays the computer's sale and the yard is sold. A bare
/// SELL with no ARCHIVE cell is the player's sell cursor even under the
/// claim: the yard is sold for credits, as a human's is.
#[test]
fn a_modules_cell_click_undeploy_packs_up_a_claimed_yard() {
    let rules = rules();
    for (claim, archive) in [
        (DOMAIN_PRODUCTION as u8, true),
        (0, true),
        (DOMAIN_PRODUCTION as u8, false),
    ] {
        let case = format!("claim {claim:#x}, ARCHIVE cell={archive}");
        let (mut sim, _, yard) = scene(&rules, "YARD", true);
        if claim != 0 {
            assert_eq!(
                sim.claim_for_test(COMPUTER, claim, &rules),
                vera20k_wasm_ext_abi::Status::Ok
            );
        }
        let archive_cell = Command::SetRally {
            rx: 24,
            ry: 24,
            producer_ids: vec![yard],
        };
        let sell = Command::SellBuilding { entity_id: yard };
        let commands = if archive {
            vec![archive_cell, sell]
        } else {
            vec![sell]
        };
        for command in commands {
            let applied = sim.apply_command_with_overlays(
                CommandSender::ModuleOrder,
                COMPUTER,
                &command,
                &rules,
                None,
                &mut FrameEffects::default(),
            );
            assert_eq!(applied, Ok(()), "{case}: {command:?}");
        }
        let delegated = claim != 0;
        assert_eq!(
            sim.substrate
                .entities
                .get_with_hot(yard)
                .is_some_and(|(entity, hot)| entity.sale_admitted_delegated_redeploy(hot.mission())),
            delegated,
            "{case}"
        );
        let converts = delegated && archive;
        assert!(run_pack_up(&mut sim, &rules, yard), "{case}");
        assert_eq!(
            mcvs(&sim, COMPUTER),
            usize::from(converts),
            "{case}: the yard became its MCV only on the player's archived sale"
        );
        assert_eq!(
            money(&sim, COMPUTER) > 0,
            !converts,
            "{case}: every sale but the pack-up refunds"
        );
    }
}

/// The player's own yard packs up on the player's order and refuses with
/// `MCVRedeploy` off: unchanged.
#[test]
fn a_players_yard_keeps_the_players_admission() {
    let rules = rules();
    for redeploy in [true, false] {
        let (mut sim, own, _) = scene(&rules, "YARD", redeploy);
        let applied = order(&mut sim, &rules, CommandSender::Player(None), PLAYER, own);
        assert_eq!(applied.is_ok(), redeploy, "MCVRedeploy={redeploy}");
        if redeploy {
            assert!(run_pack_up(&mut sim, &rules, own));
            assert_eq!(mcvs(&sim, PLAYER), 1);
            assert_eq!(money(&sim, PLAYER), 0);
        } else {
            assert_eq!(mcvs(&sim, PLAYER), 0);
        }
    }
}

/// A sale the receiver admitted as the module's player's order keeps its
/// admission across the Selling visits: a bot that stops (its claim
/// released) during the pack-up still gets its MCV, not a sale.
#[test]
fn an_admitted_pack_up_converts_after_the_claim_is_released() {
    let rules = rules();
    let (mut sim, _, yard) = scene(&rules, "YARD", true);
    assert_eq!(
        sim.claim_for_test(COMPUTER, DOMAIN_ALL as u8, &rules),
        vera20k_wasm_ext_abi::Status::Ok
    );
    assert_eq!(
        order(&mut sim, &rules, CommandSender::ModuleOrder, COMPUTER, yard),
        Ok(())
    );
    assert_eq!(
        sim.claim_for_test(COMPUTER, 0, &rules),
        vera20k_wasm_ext_abi::Status::Ok
    );
    assert!(run_pack_up(&mut sim, &rules, yard));
    assert_eq!(mcvs(&sim, COMPUTER), 1, "the yard became its MCV");
    assert_eq!(money(&sim, COMPUTER), 0, "and was not sold");
}

/// `command_delegates_yard_redeploy`'s module branch: a module's order on
/// a computer house's Construction Yard under a `Production` claim, and no
/// other building, owner or sender.
#[test]
fn the_module_branch_admits_only_a_claimed_computer_yard() {
    let rules = rules();
    let delegates = |sim: &Simulation, id: u64, module_order: bool| {
        command_delegates_yard_redeploy(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &sim.ext_modules,
            None,
            module_order,
            id,
            &rules,
        )
    };
    let (mut sim, own, yard) = scene(&rules, "YARD", true);
    assert!(!delegates(&sim, yard, true), "no claim");
    sim.claim_for_test(COMPUTER, DOMAIN_PRODUCTION as u8, &rules);
    assert!(
        delegates(&sim, yard, true),
        "a module's order, Production claimed"
    );
    assert!(!delegates(&sim, yard, false), "the commander's order");
    assert!(
        !delegates(&sim, own, true),
        "the human's yard takes the human's path"
    );
    sim.claim_for_test(
        COMPUTER,
        DOMAIN_ALL as u8 & !(DOMAIN_PRODUCTION as u8),
        &rules,
    );
    assert!(!delegates(&sim, yard, true), "Production left to native AI");

    // An `UndeploysInto=` building that is no Construction Yard undeploys
    // without the yard's gates, so it needs no delegation.
    let (mut sim, _, plant) = scene(&rules, "PLANT", true);
    sim.claim_for_test(COMPUTER, DOMAIN_ALL as u8, &rules);
    assert!(!delegates(&sim, plant, true));
}
