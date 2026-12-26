//! Replay of every row of `tools/ai_strategy_oracle.json` against the
//! Strategy owner, then unit tests of the anger nodes.
//!
//! The AI_TryFireSW call is compared (its body has its own replay,
//! `superweapon/ai_fire_tests.rs`). The oracle stubs Check_Build_Need with
//! each row's answer and Manage_Build_Queue; the replay gives the house the
//! economy that answers the same (`sim::ai_build_need`, whose bodies have
//! their own tests) and compares the Manage_Build_Queue calls. These legacy
//! rows record All_To_Hunt's team/garrison calls as leaves. Additional
//! Action6 and garrison controls live in trigger_runtime_all_to_hunt_tests
//! and passenger::garrison_eject::tests. The money queries read the credits;
//! every cell the search looks up is compared as the house's base origin.

use super::*;
use std::collections::BTreeSet;

use crate::map::houses::HouseAllianceMap;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioGameMode;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::append_house_base_building_for_test;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_next_stable_object_id_for_test;
use serde_json::Value;

fn oracle() -> &'static Value {
    crate::test_fixture::json("tools/ai_strategy_oracle.json")
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

fn cell(value: &Value) -> (u16, u16) {
    (int(&value[0]) as u16, int(&value[1]) as u16)
}

fn events<'a>(row: &'a Value, kind: &str) -> Vec<&'a Value> {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event[0] == kind)
        .collect()
}

/// A factory (`Factory=`), a plain building and one Foot type of each kind;
/// both buildings sell (a Buildup control).
fn rules() -> RuleSet {
    rules_with_general("")
}

/// [`rules`] with extra `[General]` lines; a Phobos key turns Phobos on.
fn rules_with_general(general: &str) -> RuleSet {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\n{general}\n\
         [InfantryTypes]\n0=FOOT\n[VehicleTypes]\n0=WHEELS\n[AircraftTypes]\n0=WINGS\n\
         [BuildingTypes]\n0=FACTORY\n1=PLAIN\n\
         [FACTORY]\nFactory=UnitType\n[PLAIN]\n[FOOT]\n[WHEELS]\n[WINGS]\n"
    )))
    .unwrap();
    for building in ["FACTORY", "PLAIN"] {
        rules.set_buildup_control_for_test(building, [0, 17, 3]);
    }
    rules
}

/// Computer houses `H0..` in HouseClass::Array order.
fn houses(game_mode_nonzero: bool, count: usize) -> (Simulation, Vec<InternedId>) {
    let mut sim = Simulation::new();
    sim.session.set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(game_mode_nonzero),
    );
    let names: Vec<InternedId> = (0..count)
        .map(|index| sim.interner.intern(&format!("H{index}")))
        .collect();
    for &name in &names {
        sim.houses
            .register(HouseState::new(name, 0, None, false, 0, 10));
    }
    sim.houses.reorder_for_test(&names);
    (sim, names)
}

/// An object on the map, out of limbo, after every earlier one.
fn spawn(
    sim: &mut Simulation,
    owner: InternedId,
    type_id: &str,
    category: EntityCategory,
    health: i32,
) -> u64 {
    let id = sim.next_stable_object_id();
    let type_ref = sim.interner.intern(type_id);
    let entity = GameEntity::new_at_frame_zero_for_test(
        id,
        10,
        10,
        0,
        0,
        owner,
        Health::new(health),
        type_ref,
        category,
        0,
        5,
        false,
    );
    sim.substrate.entities.insert_pair(entity);
    let status = sim.substrate.entities.status_mut_for_test(id).unwrap();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status.lifecycle_mut_for_test().set_cell_marked_for_test(true);
    set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, id + 1);
    id
}

/// A building in `owner`'s list (House+0x68).
fn spawn_building(
    sim: &mut Simulation,
    owner: InternedId,
    type_id: &str,
    health: i32,
    limbo: bool,
) -> u64 {
    let id = spawn(sim, owner, type_id, EntityCategory::Structure, health);
    sim.substrate
        .entities
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(limbo);
    append_house_base_building_for_test(&sim.substrate, &mut sim.houses, id);
    id
}

fn selling(sim: &Simulation, id: u64) -> bool {
    let (entity, hot) = sim.substrate.entities.get_with_hot(id).unwrap();
    entity.building_down(hot.mission())
}

/// A computer house past the attack-suppression window, with one live
/// `PLAIN` building and one `WHEELS`, its base block armed.
fn last_legs_fixture(general: &str) -> (Simulation, RuleSet, InternedId, u64) {
    let rules = rules_with_general(general);
    let (mut sim, names) = houses(true, 1);
    let owner = names[0];
    let building = spawn_building(&mut sim, owner, "PLAIN", 1000, false);
    spawn(&mut sim, owner, "WHEELS", EntityCategory::Unit, 400);
    let house = sim.houses.get_mut(&owner).unwrap();
    house.strategy_emergency_mut().set_mode_for_test(0);
    house.strategy_emergency_mut().note_building_attack(0);
    // Fire_Sale returns early for a house that tracks no building.
    house.tracking_mut_for_test().set_buildings_for_test(1);
    house.tracking_mut_for_test().set_economy_for_test(1, 1, 0);
    (sim, rules, owner, building)
}

/// Phobos `[General] AIFireSale=` and `AIAllToHunt=` (`src/Ext/House/Hooks.cpp`)
/// gate the two calls of `0x004FD8FB..0x004FD904` one each: the sale can stop
/// while the hunt still runs, and the hunt can stop while buildings still sell.
#[test]
fn last_legs_keys_gate_their_own_call() {
    for (general, sells, hunts) in [
        ("", true, true),
        ("AIFireSale=no", false, true),
        ("AIAllToHunt=no", true, false),
        ("AIFireSale=no\nAIAllToHunt=no", false, false),
    ] {
        let (mut sim, rules, owner, building) = last_legs_fixture(general);
        assert_eq!(rules.phobos(), !general.is_empty(), "{general}");
        sim.session.set_binary_frame_for_test(1000);
        building_strategy(
            &mut sim,
            &rules,
            owner,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(selling(&sim, building), sells, "{general}: Fire_Sale");
        assert_eq!(
            sim.houses[&owner].strategy_emergency().all_to_hunt_bias(),
            hunts,
            "{general}: All_To_Hunt"
        );
    }
}

/// Phobos `[General] AIFireSaleDelay=30` arms the per-house timer on the first
/// last-legs tick and sells one the frame it runs out; `All_To_Hunt` keeps
/// running while the sale waits.
#[test]
fn ai_fire_sale_delay_arms_the_timer_before_it_sells() {
    let (mut sim, rules, owner, building) = last_legs_fixture("AIFireSaleDelay=30");
    assert!(rules.phobos());
    for (frame, sells) in [(1000, false), (1029, false), (1030, true)] {
        sim.session.set_binary_frame_for_test(frame);
        building_strategy(
            &mut sim,
            &rules,
            owner,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(selling(&sim, building), sells, "frame {frame}: Fire_Sale");
        assert!(
            sim.houses[&owner].strategy_emergency().all_to_hunt_bias(),
            "frame {frame}: All_To_Hunt still runs"
        );
    }
}

#[test]
fn post_map_ai_hate_delays_defer_enemy_selection_across_save_load() {
    let ini = IniFile::from_str("[General]\nAIHateDelays=30,50,70\n");
    let rules = RuleSet::from_ini(&ini).unwrap();
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, None);
    let finalize = |sim: &mut Simulation, owner| {
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_base_center_for_test(Some((10, 10)));
        sim.session.set_binary_frame_for_test(100);
        sim.finalize_scenario_post_map(crate::sim::scenario_post_map::ScenarioPostMapInput {
            map_width: 32,
            map_height: 32,
            fill_silos: false,
            rules: &rules,
            construction_rules: crate::rules::rule_policy::RulePolicy::stock_campaign(),
            overlay_registry: &overlays,
            house_roster: &crate::map::houses::HouseRoster::default(),
            skirmish_session: None,
            campaign_map: None,
            stage_home_global: None,
        })
        .unwrap();
    };

    let (mut campaign, campaign_houses) = houses(false, 2);
    let campaign_owner = campaign_houses[0];
    finalize(&mut campaign, campaign_owner);
    assert_eq!(
        campaign.houses[&campaign_owner]
            .enemy_search_timer()
            .duration(),
        0
    );

    let (mut custom, custom_houses) = houses(false, 2);
    let custom_owner = custom_houses[0];
    let policy = RulePolicy::stock_campaign().with_runs_ai_strategy(true);
    custom
        .session
        .install_admission(ScenarioGameMode::Campaign, None, policy);
    finalize(&mut custom, custom_owner);
    assert_eq!(
        custom.houses[&custom_owner].enemy_search_timer().duration(),
        50
    );
    custom.session.set_binary_frame_for_test(150);
    pick_enemy(
        &custom.interner,
        &custom.session,
        &custom.house_alliances,
        &mut custom.houses,
        custom_owner,
        rules.ares_form(),
        None,
        false,
        None,
    );
    assert_eq!(
        custom.houses[&custom_owner].enemy_house(),
        Some(custom_houses[1])
    );

    let (mut sim, names) = houses(true, 2);
    let owner = names[0];
    finalize(&mut sim, owner);
    sim.session.set_binary_frame_for_test(149);
    pick_enemy(
        &sim.interner,
        &sim.session,
        &sim.house_alliances,
        &mut sim.houses,
        owner,
        rules.ares_form(),
        None,
        false,
        None,
    );
    assert_eq!(sim.houses[&owner].enemy_house(), None);

    // Native scenario restore reseeds this stream; keep the hash comparison
    // focused on retained state rather than that independent load effect.
    sim.scenario_rng = SimRng::new(0);
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "hate-delay", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    assert_eq!(restored.state_hash(), sim.state_hash());
    restored.session.set_binary_frame_for_test(150);
    pick_enemy(
        &restored.interner,
        &restored.session,
        &restored.house_alliances,
        &mut restored.houses,
        owner,
        rules.ares_form(),
        None,
        false,
        None,
    );
    assert_eq!(restored.houses[&owner].enemy_house(), Some(names[1]));
}

#[test]
fn the_strategy_matches_native() {
    let mut rules = rules();
    let rows = oracle()["strategy"].as_array().unwrap().clone();
    for row in &rows {
        let label = &row["label"];
        rules.general.iq_super_weapons = int(&row["iq_superweapons"]);
        let peers = row["peers"].as_array().unwrap();
        let (mut sim, names) = houses(int(&row["game_mode"]) != 0, peers.len() + 1);
        let owner = names[int(&row["self_index"]) as usize];
        let others: Vec<InternedId> = names
            .iter()
            .copied()
            .filter(|&name| name != owner)
            .collect();
        let mut allies = BTreeSet::new();
        for (&name, peer) in others.iter().zip(peers) {
            let house = sim.houses.get_mut(&name).unwrap();
            house.set_multiplay_passive_for_test(flag(&peer["passive"]));
            house.set_is_defeated_for_test(flag(&peer["defeated"]));
            if flag(&peer["ally"]) {
                allies.insert(sim.interner.resolve(name).to_string());
            }
            let anger = int(&peer["anger"]);
            if anger != 0 {
                let owner_house = sim.houses.get_mut(&owner).unwrap();
                owner_house.grudge_scores_mut_for_test().insert(name, anger);
            }
        }
        let owner_name = sim.interner.resolve(owner).to_string();
        sim.house_alliances_mut_for_test()
            .insert(owner_name, allies);
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_multiplay_passive_for_test(flag(&row["self_passive"]));
        house.set_enemy_house_for_test(
            usize::try_from(int(&row["enemy"]))
                .ok()
                .map(|index| names[index]),
        );
        house.set_base_center_for_test(Some(cell(&row["centre"])));
        house.set_alternate_base_center_for_test(cell(&row["alternate"]));
        house
            .strategy_emergency_mut()
            .set_mode_for_test(int(&row["mode"]));
        house
            .strategy_emergency_mut()
            .note_building_attack(int(&row["attack_frame"]));
        house.economy_mut().set_credits_for_test(int(&row["money"]));
        house.set_current_iq_for_test(int(&row["iq"]));
        // VERA's list holds no null item; a native null is skipped by both
        // walks.
        let mut sellable = Vec::new();
        let mut counted = 0;
        for building in row["buildings"].as_array().unwrap() {
            if building.is_null() {
                continue;
            }
            let (alive, limbo) = (flag(&building["alive"]), flag(&building["limbo"]));
            let type_id = if flag(&building["factory"]) {
                "FACTORY"
            } else {
                "PLAIN"
            };
            let id = spawn_building(
                &mut sim,
                owner,
                type_id,
                if alive { 1000 } else { 0 },
                limbo,
            );
            counted += 1;
            if alive && !limbo {
                sellable.push(id);
            }
        }
        let house = sim.houses.get_mut(&owner).unwrap();
        house
            .tracking_mut_for_test()
            .set_buildings_for_test(counted);
        // The rows answer Check_Build_Need with `need`. A refinery and a
        // gatherer make VERA's answer 0, as for -1, which the urgency loop
        // never matches; without them it is 1, and Manage_Build_Queue,
        // whose rows only record the call, finds no economy type in these
        // rules to rebuild.
        if !(1..=4).contains(&int(&row["need"])) {
            house.tracking_mut_for_test().set_economy_for_test(1, 1, 0);
        }
        sim.session
            .set_binary_frame_for_test(int(&row["frame"]) as u32);
        let draws = events(row, "draw");
        assert_eq!(draws.len(), 1, "{label}");
        assert_eq!(
            [int(&draws[0][1]), int(&draws[0][2]), int(&draws[0][3])],
            [0x218, 1, 7],
            "{label}"
        );
        sim.scenario_rng = SimRng::answering(1, 7, int(&draws[0][4]));
        let mut expected = sim.scenario_rng.clone();
        expected.next_range_i32_inclusive(1, 7);

        use crate::sim::ai_build_need::MANAGE_CALLS;
        use crate::sim::superweapon::ai_fire::{AI_FIRE_LOG, AiFireEvent};
        AI_FIRE_LOG.set(Some(Vec::new()));
        MANAGE_CALLS.set(Some(0));
        let delay = building_strategy(
            &mut sim,
            &rules,
            owner,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let tried = AI_FIRE_LOG
            .take()
            .unwrap()
            .into_iter()
            .filter(|event| *event == AiFireEvent::TryFire)
            .count();
        assert_eq!(
            tried,
            events(row, "try_fire_sw").len(),
            "{label}: AI_TryFireSW"
        );
        assert_eq!(
            MANAGE_CALLS.take().unwrap() as usize,
            events(row, "manage").len(),
            "{label}: Manage_Build_Queue"
        );

        let house = &sim.houses[&owner];
        assert_eq!(delay, int(&row["delay"]), "{label}");
        assert_eq!(
            house.strategy_emergency().mode(),
            int(&row["mode_after"]),
            "{label}"
        );
        assert_eq!(
            house.enemy_house(),
            usize::try_from(int(&row["enemy_after"]))
                .ok()
                .map(|index| names[index]),
            "{label}"
        );
        let anger: Vec<i32> = others
            .iter()
            .map(|name| house.grudge_scores().get(name).copied().unwrap_or(0))
            .collect();
        let native_anger: Vec<i32> = row["anger_after"]
            .as_array()
            .unwrap()
            .iter()
            .map(int)
            .collect();
        assert_eq!(anger, native_anger, "{label}");
        for event in events(row, "cell") {
            assert_eq!(
                house.base_origin(),
                (int(&event[1]) as u16, int(&event[2]) as u16),
                "{label}"
            );
        }
        assert_eq!(
            house.strategy_emergency().all_to_hunt_bias(),
            !events(row, "all_to_hunt").is_empty(),
            "{label}"
        );
        let sold = !events(row, "fire_sale").is_empty();
        for &id in &sellable {
            assert_eq!(selling(&sim, id), sold, "{label}");
        }
        assert_eq!(
            sim.scenario_rng.logical_state(),
            expected.logical_state(),
            "{label}"
        );
    }
    assert_eq!(rows.len(), 188);
}

/// game.exe `0x004E8C53..0x004E8CD4`: original RA2's no-factory block sells
/// off and hunts only for a house with a tracked building (`+0x230`);
/// gamemd's (`0x004FD879`) asks for none.
#[test]
fn ra2_no_factory_block_needs_a_tracked_building() {
    for (ra2, buildings, hunts) in [(false, 0, true), (true, 0, false), (true, 1, true)] {
        let mut rules = rules();
        rules.set_ra2_for_test(ra2);
        let (mut sim, names) = houses(true, 2);
        let owner = names[0];
        let tracking = sim.houses.get_mut(&owner).unwrap().tracking_mut_for_test();
        tracking.set_buildings_for_test(buildings);
        tracking.set_economy_for_test(1, 1, 0);
        // Past the 900 frames that hold a house attacked at frame 0 in state 3.
        sim.session.set_binary_frame_for_test(1000);
        sim.scenario_rng = SimRng::answering(1, 7, 1);
        building_strategy(
            &mut sim,
            &rules,
            owner,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            sim.houses[&owner].strategy_emergency().all_to_hunt_bias(),
            hunts,
            "ra2 {ra2}, {buildings} buildings"
        );
    }
}

fn house(name: InternedId, side: i32) -> HouseState {
    HouseState::new(name, side, None, false, 0, 10)
}

#[test]
fn gsi_04_05_update_anger_nodes_wraps_and_selects_first_positive_eligible_peer() {
    let mut interner = StringInterner::new();
    let owner = interner.intern("OWNER");
    let allied = interner.intern("ALLIED");
    let defeated = interner.intern("DEFEATED");
    let missing = interner.intern("MISSING");
    let second = interner.intern("SECOND");
    let first = interner.intern("FIRST");
    let unregistered = interner.intern("UNREGISTERED");
    assert!(
        second < first,
        "fixture intern order must oppose the equal-score House order"
    );
    let mut defeated_house = house(defeated, 2);
    defeated_house.set_is_defeated_for_test(true);
    let mut houses = [
        house(owner, 0),
        house(allied, 1),
        defeated_house,
        house(first, 3),
        house(second, 4),
    ]
    .into_iter()
    .collect::<crate::sim::houses::Houses>();
    let alliances = HouseAlliances::new(HouseAllianceMap::from([(
        "OWNER".to_string(),
        BTreeSet::from(["ALLIED".to_string()]),
    )]));
    {
        let anger = houses.get_mut(&owner).unwrap().grudge_scores_mut_for_test();
        anger.insert(allied, 99);
        anger.insert(defeated, 98);
        anger.insert(missing, 97);
        anger.insert(first, 7);
        anger.insert(second, 7);
    }

    update_anger_nodes(
        &mut houses,
        &alliances,
        &interner,
        owner,
        first,
        0,
        RulePolicy::stock_multiplayer(),
        false,
        None,
    );
    assert_eq!(houses[&owner].enemy_house(), Some(first));

    houses
        .get_mut(&owner)
        .unwrap()
        .set_enemy_house_for_test(None);
    let missing_score = houses[&owner].grudge_scores()[&missing];
    update_anger_nodes(
        &mut houses,
        &alliances,
        &interner,
        owner,
        missing,
        5,
        RulePolicy::stock_multiplayer(),
        false,
        None,
    );
    assert_eq!(houses[&owner].grudge_scores()[&missing], missing_score);
    assert_eq!(
        houses[&owner].enemy_house(),
        Some(first),
        "a rejected in-order null peer still triggers the full ordered rescan"
    );

    houses
        .get_mut(&owner)
        .unwrap()
        .grudge_scores_mut_for_test()
        .insert(first, i32::MAX);
    houses
        .get_mut(&owner)
        .unwrap()
        .grudge_scores_mut_for_test()
        .insert(second, 1);
    update_anger_nodes(
        &mut houses,
        &alliances,
        &interner,
        owner,
        first,
        1,
        RulePolicy::stock_multiplayer(),
        false,
        None,
    );
    assert_eq!(houses[&owner].grudge_scores()[&first], i32::MIN);
    assert_eq!(houses[&owner].enemy_house(), Some(second));

    update_anger_nodes(
        &mut houses,
        &alliances,
        &interner,
        owner,
        unregistered,
        5,
        RulePolicy::stock_multiplayer(),
        false,
        None,
    );
    assert!(!houses[&owner].grudge_scores().contains_key(&unregistered));
    assert_eq!(houses[&owner].enemy_house(), Some(second));
    houses
        .get_mut(&owner)
        .unwrap()
        .grudge_scores_mut_for_test()
        .insert(second, 0);
    update_anger_nodes(
        &mut houses,
        &alliances,
        &interner,
        owner,
        owner,
        5,
        RulePolicy::stock_multiplayer(),
        false,
        None,
    );
    assert!(!houses[&owner].grudge_scores().contains_key(&owner));
    assert_eq!(houses[&owner].enemy_house(), None);
}

#[test]
fn gsi_04_05_sparse_zero_updates_preserve_representation_and_rescan() {
    let mut interner = StringInterner::new();
    let owner = interner.intern("OWNER");
    let first = interner.intern("FIRST");
    let second = interner.intern("SECOND");
    let mut houses = [house(owner, 0), house(first, 1), house(second, 2)]
        .into_iter()
        .collect::<crate::sim::houses::Houses>();
    houses
        .get_mut(&owner)
        .unwrap()
        .grudge_scores_mut_for_test()
        .insert(second, 5);
    houses
        .get_mut(&owner)
        .unwrap()
        .set_enemy_house_for_test(Some(first));

    update_anger_nodes(
        &mut houses,
        &HouseAlliances::default(),
        &interner,
        owner,
        first,
        0,
        RulePolicy::stock_multiplayer(),
        false,
        None,
    );
    assert!(!houses[&owner].grudge_scores().contains_key(&first));
    assert_eq!(houses[&owner].enemy_house(), Some(second));

    houses
        .get_mut(&owner)
        .unwrap()
        .grudge_scores_mut_for_test()
        .insert(first, 5);
    houses
        .get_mut(&owner)
        .unwrap()
        .set_enemy_house_for_test(None);
    update_anger_nodes(
        &mut houses,
        &HouseAlliances::default(),
        &interner,
        owner,
        first,
        -5,
        RulePolicy::stock_multiplayer(),
        false,
        None,
    );
    assert_eq!(houses[&owner].grudge_scores().get(&first), Some(&0));
    assert_eq!(houses[&owner].enemy_house(), Some(second));
}

#[test]
fn gsi_04_05_anger_decay_uses_signed_frame_boundaries_and_strict_score_gate() {
    let mut interner = StringInterner::new();
    let owner = interner.intern("OWNER");
    let minimum = interner.intern("MINIMUM");
    let zero = interner.intern("ZERO");
    let one = interner.intern("ONE");
    let two = interner.intern("TWO");
    let house_order = [owner, minimum, zero, one, two];
    let mut base = house(owner, 0);
    base.grudge_scores_mut_for_test().insert(minimum, i32::MIN);
    base.grudge_scores_mut_for_test().insert(zero, 0);
    base.grudge_scores_mut_for_test().insert(one, 1);
    base.grudge_scores_mut_for_test().insert(two, 2);

    for frame in [99, 101] {
        let mut unchanged = base.clone();
        unchanged.decay_anger_scores(&house_order, frame);
        assert_eq!(unchanged.grudge_scores(), base.grudge_scores());
    }
    for frame in [100, -100, 0] {
        let mut decayed = base.clone();
        decayed.decay_anger_scores(&house_order, frame);
        assert_eq!(decayed.grudge_scores()[&minimum], i32::MIN);
        assert_eq!(decayed.grudge_scores()[&zero], 0);
        assert_eq!(decayed.grudge_scores()[&one], 1);
        assert_eq!(decayed.grudge_scores()[&two], 1);
    }
}

#[test]
fn gsi_04_05_anger_decay_does_not_reselect_enemy() {
    let mut interner = StringInterner::new();
    let owner = interner.intern("OWNER");
    let selected = interner.intern("SELECTED");
    let stronger = interner.intern("STRONGER");
    let house_order = [owner, selected, stronger];
    let mut owner_house = house(owner, 0);
    owner_house.grudge_scores_mut_for_test().insert(selected, 2);
    owner_house.grudge_scores_mut_for_test().insert(stronger, 5);
    owner_house.set_enemy_house_for_test(Some(selected));

    owner_house.decay_anger_scores(&house_order, 100);

    assert_eq!(owner_house.grudge_scores()[&selected], 1);
    assert_eq!(owner_house.grudge_scores()[&stronger], 4);
    assert_eq!(owner_house.enemy_house(), Some(selected));
}

#[test]
fn all_to_hunt_override_is_persistent_and_follows_designated_enemy() {
    let owner = InternedId::from_index(1);
    let first_enemy = InternedId::from_index(2);
    let second_enemy = InternedId::from_index(3);
    let bystander = InternedId::from_index(4);
    let mut house = HouseState::new(owner, 0, None, false, 0, 10);

    house.set_enemy_house_for_test(Some(first_enemy));
    assert_eq!(all_to_hunt_score_override(&house, bystander), None);

    house.strategy_emergency_mut().set_all_to_hunt_bias();
    assert_eq!(all_to_hunt_score_override(&house, first_enemy), None);
    assert_eq!(all_to_hunt_score_override(&house, bystander), Some(1));

    house.set_enemy_house_for_test(Some(second_enemy));
    assert_eq!(all_to_hunt_score_override(&house, first_enemy), Some(1));
    assert_eq!(all_to_hunt_score_override(&house, second_enemy), None);

    house.set_enemy_house_for_test(None);
    assert_eq!(all_to_hunt_score_override(&house, bystander), None);
    assert!(house.strategy_emergency().all_to_hunt_bias());
}

fn ra2_enemy_oracle() -> &'static [Value] {
    crate::test_fixture::json("tools/ra2_ai_oracle/enemy_search.json")["cases"]
        .as_array()
        .unwrap()
}

fn lepton_coord(value: &Value) -> [i32; 3] {
    if value.is_null() {
        return [0; 3];
    }
    [int(&value[0]), int(&value[1]), int(&value[2])]
}

/// game.exe's enemy search distances (`0x004E8A6E..0x004E8ACA`, executed
/// from `0x004E8990`): every candidate's against the searching house's
/// centre, the empty coordinate for a house without one.
#[test]
fn ra2_center_distances_match_native_execution() {
    for row in ra2_enemy_oracle() {
        let houses = row["houses"].as_array().unwrap();
        let origin = lepton_coord(&houses[int(&row["own"]) as usize][0]);
        for entry in row["distances"].as_array().unwrap() {
            let peer = lepton_coord(&houses[int(&entry[0]) as usize][0]);
            assert_eq!(
                ra2_center_distance(origin, peer),
                int(&entry[1]),
                "{}: peer {}",
                row["name"],
                entry[0]
            );
        }
    }
}

/// game.exe's enemy search (`0x004E8990..0x004E8AFC`) on houses whose
/// centres are cell centres or none: the house that takes the anger point.
#[test]
fn ra2_enemy_search_matches_native_execution() {
    let mut replayed = 0;
    for row in ra2_enemy_oracle() {
        let rows = row["houses"].as_array().unwrap();
        let cells: Option<Vec<Option<(u16, u16)>>> = rows
            .iter()
            .map(|house| {
                let coord = &house[0];
                if coord.is_null() {
                    return Some(None);
                }
                let [x, y, z] = lepton_coord(coord);
                (x & 0xFF == 0x80 && y & 0xFF == 0x80 && z == 0)
                    .then(|| Some(((x >> 8) as u16, (y >> 8) as u16)))
            })
            .collect();
        let Some(cells) = cells else {
            continue;
        };
        let (mut sim, names) = houses(true, cells.len());
        for ((&name, house), cell) in names.iter().zip(rows).zip(&cells) {
            let state = sim.houses.get_mut(&name).unwrap();
            state.set_base_center_for_test(*cell);
            state.set_multiplay_passive_for_test(flag(&house[1]));
            state.set_is_defeated_for_test(flag(&house[2]));
        }
        let owner = names[int(&row["own"]) as usize];
        pick_enemy(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &mut sim.houses,
            owner,
            false,
            None,
            true,
            None,
        );
        let native = row["enemy"].as_i64().map(|index| names[index as usize]);
        assert_eq!(sim.houses[&owner].enemy_house(), native, "{}", row["name"]);
        // `AINearestEnemy=` in RA2 mode measures the same distances; these
        // houses have no allies to leave out.
        let mut option = sim.houses.clone();
        for &name in &names {
            option.get_mut(&name).unwrap().forget_enemy();
            option
                .get_mut(&name)
                .unwrap()
                .grudge_scores_mut_for_test()
                .clear();
        }
        pick_enemy(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &mut option,
            owner,
            false,
            Some(RA2_NEAREST),
            true,
            None,
        );
        assert_eq!(
            option[&owner].enemy_house(),
            native,
            "{}: option",
            row["name"]
        );
        replayed += 1;
    }
    assert_eq!(replayed, 9, "every cell-centre case");
}

/// VERA's RA2 Mode lobby teams (game.exe's lobby has none): with a
/// computer slot on a team, Computer_Paranoid stays off and game.exe's
/// search passes the house's allies, so a computer next to its teammate
/// still finds an enemy. Without teams, as in game.exe, the nearest house
/// takes the anger point, ally or not.
#[test]
fn ra2_enemy_search_passes_allies_with_lobby_teams() {
    for teams in [false, true] {
        let (mut sim, names) = houses(true, 3);
        for (&name, centre) in names.iter().zip([(10, 10), (10, 12), (20, 20)]) {
            sim.houses
                .get_mut(&name)
                .unwrap()
                .set_base_center_for_test(Some(centre));
        }
        let [owner, teammate, other] = names[..] else {
            panic!("three houses");
        };
        let key = |id| sim.interner.resolve(id).to_string();
        let (owner_key, teammate_key) = (key(owner), key(teammate));
        sim.house_alliances_mut_for_test()
            .insert(owner_key.clone(), BTreeSet::from([teammate_key.clone()]));
        sim.house_alliances_mut_for_test()
            .insert(teammate_key, BTreeSet::from([owner_key]));
        if teams {
            sim.session.set_computer_slot_has_team();
        }
        pick_enemy(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &mut sim.houses,
            owner,
            false,
            None,
            true,
            None,
        );
        let house = &sim.houses[&owner];
        if teams {
            assert_eq!(house.enemy_house(), Some(other));
        } else {
            assert_eq!(house.grudge_scores().get(&teammate), Some(&1));
            assert_eq!(house.enemy_house(), None);
        }
    }
}

#[test]
fn ra2_nearest_enemy_falls_back_to_the_modes_search_when_all_are_allies() {
    for teams in [false, true] {
        let (mut sim, names) = houses(true, 3);
        let [owner, far, near] = names[..] else {
            panic!("three houses")
        };
        for (&id, centre) in names.iter().zip([(10, 10), (40, 40), (10, 12)]) {
            sim.houses
                .get_mut(&id)
                .unwrap()
                .set_base_center_for_test(Some(centre));
        }
        let owner_name = sim.interner.resolve(owner).to_owned();
        let allies = [far, near].map(|id| sim.interner.resolve(id).to_owned());
        sim.house_alliances_mut_for_test()
            .insert(owner_name, BTreeSet::from(allies));
        if teams {
            sim.session.set_computer_slot_has_team();
        }
        pick_enemy(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &mut sim.houses,
            owner,
            false,
            Some(RA2_NEAREST),
            true,
            None,
        );
        let house = &sim.houses[&owner];
        assert_eq!(house.enemy_house(), None);
        assert_eq!(house.grudge_scores().get(&far), None);
        assert_eq!(house.grudge_scores().get(&near), (!teams).then_some(&1));
    }
}

fn nearest_oracle() -> &'static Value {
    crate::test_fixture::json("tools/ai_nearest_enemy_oracle.json")
}

fn optional_cell(value: &Value) -> Option<(u16, u16)> {
    (!value.is_null()).then(|| cell(value))
}

/// A flat map large enough for the oracle's cells, with `ground`'s
/// `[x, y, level, slope]` rows.
fn nearest_grid(ground: &[Value]) -> crate::map::resolved_terrain::ResolvedTerrainGrid {
    let mut grid = crate::map::resolved_terrain::test_flat_ground_grid(213);
    for row in ground {
        let cell = grid
            .cell_mut_for_test(int(&row[0]) as u16, int(&row[1]) as u16)
            .unwrap();
        cell.level = int(&row[2]) as u8;
        cell.slope_type = int(&row[3]) as u8;
    }
    grid
}

/// gamemd's enemy search with each candidate's own centre read
/// (`0x004FD500..0x004FD723`, the three reads at `0x004FD63A`, `0x004FD649`
/// and `0x004FD651` taken from the candidate), the distance VERA's
/// `AINearestEnemy=` compares: every candidate's distance, the house the
/// search angers, and the same house winning a tie of equal anger.
#[test]
fn ai_nearest_enemy_distances_match_the_intended_native_search() {
    let oracle = nearest_oracle();
    for row in &oracle["cell_10_10_heights"].as_array().unwrap()[..] {
        let grid = nearest_grid(&[serde_json::json!([10, 10, row[0], row[1]])]);
        let nearest = NearestEnemy {
            terrain: Some(&grid),
            ra2: false,
        };
        let (mut sim, names) = houses(true, 1);
        let house = sim.houses.get_mut(&names[0]).unwrap();
        house.set_base_center_for_test(Some((10, 10)));
        assert_eq!(nearest.centre(house), [2688, 2688, int(&row[2])], "{row}");
    }
    for row in oracle["cases"].as_array().unwrap() {
        let name = &row["name"];
        let entries = row["houses"].as_array().unwrap();
        let grid = nearest_grid(row["ground"].as_array().unwrap());
        let nearest = NearestEnemy {
            terrain: Some(&grid),
            ra2: false,
        };
        let (mut sim, names) = houses(true, entries.len());
        for (&id, entry) in names.iter().zip(entries) {
            let house = sim.houses.get_mut(&id).unwrap();
            house.set_base_center_for_test(optional_cell(&entry[0]));
            house.set_alternate_base_center_for_test(optional_cell(&entry[1]).unwrap_or((0, 0)));
            house.set_multiplay_passive_for_test(flag(&entry[2]));
            house.set_is_defeated_for_test(flag(&entry[3]));
        }
        let owner = names[int(&row["own"]) as usize];
        let origin = nearest.centre(&sim.houses[&owner]);
        for entry in row["distances"].as_array().unwrap() {
            let peer = &sim.houses[&names[int(&entry[0]) as usize]];
            assert_eq!(
                nearest.distance(origin, peer),
                int(&entry[1]),
                "{name}: peer {}",
                entry[0]
            );
        }

        let native = row["enemy"].as_i64().map(|index| names[index as usize]);
        let mut searched = sim.houses.clone();
        pick_enemy(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &mut searched,
            owner,
            false,
            Some(nearest),
            false,
            None,
        );
        assert_eq!(searched[&owner].enemy_house(), native, "{name}: search");

        // Equal anger against every house; the rescan skips no passive one.
        let passive = entries.iter().any(|entry| flag(&entry[2]));
        if let Some(native) = native.filter(|_| !passive) {
            let mut tied = sim.houses.clone();
            for &peer in &names {
                if peer != owner {
                    tied.get_mut(&owner)
                        .unwrap()
                        .grudge_scores_mut_for_test()
                        .insert(peer, 5);
                }
            }
            update_anger_nodes(
                &mut tied,
                &sim.house_alliances,
                &sim.interner,
                owner,
                owner,
                0,
                RulePolicy::stock_multiplayer(),
                false,
                Some(nearest),
            );
            assert_eq!(
                tied[&owner].enemy_house(),
                Some(native),
                "{name}: equal anger"
            );
        }
    }
}

const RA2_NEAREST: NearestEnemy<'static> = NearestEnemy {
    terrain: None,
    ra2: true,
};

/// VERA `[General] AINearestEnemy=` in RA2 mode: game.exe's centres
/// ([`HouseState::ra2_center_coord`], no alternate centre) and distances, with the
/// option's own rules: allies are left out, and equal anger goes to the
/// nearer house.
#[test]
fn ra2_ai_nearest_enemy_measures_game_exe_centres() {
    let (mut sim, names) = houses(true, 4);
    for (index, (centre, alternate)) in [
        ((10, 10), (0, 0)),
        // Nearest by its alternate centre, which RA2 has not.
        ((40, 40), (11, 11)),
        ((20, 20), (0, 0)),
        // Nearest, and an ally.
        ((10, 12), (0, 0)),
    ]
    .into_iter()
    .enumerate()
    {
        let house = sim.houses.get_mut(&names[index]).unwrap();
        house.set_base_center_for_test(Some(centre));
        house.set_alternate_base_center_for_test(alternate);
    }
    let owner = names[0];
    let owner_name = sim.interner.resolve(owner).to_string();
    let ally = sim.interner.resolve(names[3]).to_string();
    sim.house_alliances_mut_for_test()
        .insert(owner_name, BTreeSet::from([ally]));
    let origin = RA2_NEAREST.centre(&sim.houses[&owner]);
    assert_eq!(
        RA2_NEAREST.distance(origin, &sim.houses[&names[1]]),
        ra2_center_distance(origin, sim.houses[&names[1]].ra2_center_coord())
    );

    let mut searched = sim.houses.clone();
    pick_enemy(
        &sim.interner,
        &sim.session,
        &sim.house_alliances,
        &mut searched,
        owner,
        false,
        Some(RA2_NEAREST),
        true,
        None,
    );
    assert_eq!(searched[&owner].enemy_house(), Some(names[2]), "search");

    let mut tied = sim.houses.clone();
    for &peer in &names[1..] {
        tied.get_mut(&owner)
            .unwrap()
            .grudge_scores_mut_for_test()
            .insert(peer, 5);
    }
    update_anger_nodes(
        &mut tied,
        &sim.house_alliances,
        &sim.interner,
        owner,
        owner,
        0,
        RulePolicy::stock_multiplayer(),
        false,
        Some(RA2_NEAREST),
    );
    assert_eq!(tied[&owner].enemy_house(), Some(names[2]), "equal anger");

    // Without a base centre of its own (an alternate one only) the house
    // does not search.
    let mut alone = sim.houses.clone();
    let house = alone.get_mut(&owner).unwrap();
    house.set_base_center_for_test(None);
    house.set_alternate_base_center_for_test((10, 10));
    pick_enemy(
        &sim.interner,
        &sim.session,
        &sim.house_alliances,
        &mut alone,
        owner,
        false,
        Some(RA2_NEAREST),
        true,
        None,
    );
    assert_eq!(alone[&owner].enemy_house(), None, "no centre");
}

/// The enemy the rescan picked when it looked every peer up and measured
/// it before reading its anger: what [`update_anger_nodes`] must still pick.
fn enemy_by_full_rescan(
    sim: &Simulation,
    owner: InternedId,
    nearest_enemy: Option<NearestEnemy<'_>>,
) -> Option<InternedId> {
    let house = &sim.houses[&owner];
    let origin = nearest_enemy
        .filter(|nearest| nearest.has_centre(house))
        .map(|nearest| (nearest, nearest.centre(house)));
    let mut best_score = 0;
    let mut best_distance = i32::MAX;
    let mut best_house = None;
    for &candidate_id in sim.houses.order() {
        if candidate_id == owner {
            continue;
        }
        let Some(candidate) = sim.houses.get(&candidate_id) else {
            continue;
        };
        let score = house
            .grudge_scores()
            .get(&candidate_id)
            .copied()
            .unwrap_or(0);
        let distance = origin.map_or(0, |(nearest, origin)| nearest.distance(origin, candidate));
        let nearer_tie = nearest_enemy.is_some()
            && best_house.is_some()
            && score == best_score
            && distance < best_distance;
        if (score > best_score || nearer_tie)
            && !candidate.is_defeated()
            && !sim
                .house_alliances
                .is_allied(&sim.interner, owner, candidate_id)
        {
            best_score = score;
            best_distance = distance;
            best_house = Some(candidate_id);
        }
    }
    best_house
}

/// The rescan reads a peer's anger first and passes one that cannot win
/// before its lookup or before its distance's root: it picks the enemy the
/// full rescan picks, ties included, and its peers' centres stamp the
/// shared Dummy as they did, centres off the map included.
#[test]
fn anger_rescan_reading_anger_first_picks_as_the_full_rescan() {
    let grid = crate::map::resolved_terrain::test_flat_ground_grid(213);
    let dummy = grid.shared_cell_dummy();
    let yr_nearest = NearestEnemy {
        terrain: Some(&grid),
        ra2: false,
    };
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |bound: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % bound
    };
    for case in 0..120 {
        let (mut sim, names) = houses(true, 8);
        let owner = names[0];
        let owner_name = sim.interner.resolve(owner).to_string();
        for (index, &id) in names.iter().enumerate() {
            // A centre on the map, none, or one off it (a Dummy lookup).
            let centre = match next(4) {
                0 => None,
                1 => Some((250 + next(9) as u16, 240)),
                _ => Some((1 + next(200) as u16, 1 + next(200) as u16)),
            };
            let house = sim.houses.get_mut(&id).unwrap();
            house.set_base_center_for_test(centre);
            if index == 0 {
                continue;
            }
            house.set_is_defeated_for_test(next(5) == 0);
            // Few scores, so equal anger is common; a zero may be stored.
            let score = [-3, 0, 0, 1, 2, 5, 5, 7][next(8) as usize];
            if score != 0 || next(2) == 0 {
                sim.houses
                    .get_mut(&owner)
                    .unwrap()
                    .grudge_scores_mut_for_test()
                    .insert(id, score);
            }
            if next(4) == 0 {
                let ally = sim.interner.resolve(id).to_string();
                sim.house_alliances_mut_for_test()
                    .entry(owner_name.clone())
                    .or_default()
                    .insert(ally);
            }
        }
        for nearest in [None, Some(yr_nearest), Some(RA2_NEAREST)] {
            dummy.stamp_coord(-7, -7);
            let expected = enemy_by_full_rescan(&sim, owner, nearest);
            let stamped = dummy.snapshot();
            dummy.stamp_coord(-7, -7);
            let mut rescanned = sim.houses.clone();
            update_anger_nodes(
                &mut rescanned,
                &sim.house_alliances,
                &sim.interner,
                owner,
                owner,
                0,
                RulePolicy::stock_multiplayer(),
                false,
                nearest,
            );
            assert_eq!(
                rescanned[&owner].enemy_house(),
                expected,
                "case {case}, nearest {}",
                nearest.is_some()
            );
            assert_eq!(dummy.snapshot(), stamped, "case {case}: the Dummy's stamps");
        }
    }
}

/// Phobos `AIBiasSpawnCell` (`0x4FD538`): the nearest pick repeats native's
/// `Health > 0` filter, so a zero-health yard nearer the spawn does not take
/// the centre from the living yard. `ConYards` holds buildings, so a unit whose
/// type carries `ConstructionYard=` is neither counted nor picked.
#[test]
fn the_spawn_bias_skips_a_zero_health_yard() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[General]\n[AI]\nAIBiasSpawnCell=yes\n[InfantryTypes]\n[VehicleTypes]\n0=YARDU\n\
             [AircraftTypes]\n[BuildingTypes]\n0=YARDA\n1=YARDB\n\
             [YARDA]\nConstructionYard=yes\n[YARDB]\nConstructionYard=yes\n\
             [YARDU]\nConstructionYard=yes\n",
        ),
        &IniFile::from_str("[YARDA]\nFoundation=4x4\n[YARDB]\nFoundation=4x4\n[YARDU]\n"),
    )
    .unwrap();
    assert!(rules.general.ai_bias_spawn_cell);
    let mut sim = Simulation::new();
    sim.session.set_game_mode(ScenarioGameMode::Skirmish);
    let owner = sim.interner.intern("AIHouse");
    let house = HouseState::new(owner, 0, None, false, 0, 10);
    sim.houses.register(house);
    // `HouseClass::GetSpawnPosition` reads the start-slot table the launch
    // recorded; it is part of session state, so a load keeps it.
    sim.session
        .start_slot_houses_mut_for_test()
        .insert(0, owner);
    let waypoint = crate::map::waypoints::Waypoint {
        index: 0,
        rx: 5,
        ry: 5,
    };
    sim.session
        .install_waypoints(&[(0u32, waypoint)].into_iter().collect());
    for (id, name, rx, ry, health) in [(1u64, "YARDB", 6u16, 6u16, 0i32), (2, "YARDA", 22, 22, 500)]
    {
        let kind = sim.interner.intern(name);
        sim.substrate
            .entities
            .insert_pair(GameEntity::new_at_frame_zero_for_test(
                id,
                rx,
                ry,
                0,
                0,
                owner,
                Health::new(health),
                kind,
                EntityCategory::Structure,
                0,
                5,
                false,
            ));
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
    }

    // A unit on the spawn cell whose type carries the flag: native's
    // `ConYards` holds no units, so this must not count or become the centre.
    sim.substrate
        .entities
        .insert_pair(GameEntity::new_at_frame_zero_for_test(
            3,
            5,
            5,
            0,
            0,
            owner,
            Health::new(500),
            sim.interner.intern("YARDU"),
            EntityCategory::Unit,
            0,
            5,
            false,
        ));
    sim.substrate
        .entities
        .status_mut_for_test(3)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);

    sim.substrate.entities.reset_live_row_visits_for_test();
    bias_base_center_to_spawn(&mut sim, &rules, owner);
    assert_eq!(
        sim.substrate.entities.live_row_visits_for_test(),
        0,
        "the spawn bias must use the owner's structure index"
    );

    assert_eq!(
        sim.houses[&owner].base_center(),
        Some((22, 22)),
        "the living yard takes the centre, not the nearer zero-health yard or unit"
    );
}

/// The commander's live-MCV check reads the owner's unit index rather than
/// walking the whole entity store.
#[test]
fn commander_mcv_check_uses_the_owned_unit_index() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::house_state::HouseDifficulty;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[AI]\nBuildConst=NACNST\n\
         [Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=NACNST\n[VehicleTypes]\n0=SMCV\n\
         [NACNST]\nStrength=1000\nCost=2500\nOwner=Americans,Russians\nConstructionYard=yes\n\
         Factory=BuildingType\nTechLevel=1\n\
         [SMCV]\nStrength=1000\nCost=3000\nSpeed=4\nOwner=Americans,Russians\n\
         DeploysInto=NACNST\nTechLevel=1\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 6);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
    }
    let _mcv = sim
        .spawn_object("SMCV", "Russians", 6, 6, 0, &rules)
        .unwrap();
    // Another house's unit is in the store but not in this owner's index.
    let _other = sim
        .spawn_object("SMCV", "Americans", 8, 8, 0, &rules)
        .unwrap();

    sim.substrate.entities.reset_live_row_visits_for_test();
    assert!(commander_has_live_mcv(
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        &rules,
        owner
    ));
    assert_eq!(
        sim.substrate.entities.live_row_visits_for_test(),
        0,
        "the commander's MCV check must use the owner's unit index"
    );
}

#[test]
fn next_gen_holds_off_the_native_fire_sale_while_assessing_a_setback() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::house_state::HouseDifficulty;

    let (mut sim, rules, owner, building) = last_legs_fixture("VeraAI=yes");
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    assert!(house.plays_commander());
    sim.session.set_binary_frame_for_test(4000);
    building_strategy(
        &mut sim,
        &rules,
        owner,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(!selling(&sim, building));
    assert!(!sim.houses[&owner].strategy_emergency().all_to_hunt_bias());
}

/// gamemd's enemy search on the native oracle's houses, with and without
/// Fix Original Gameplay Bugs' measure. Without it the search keeps the
/// shipped reads (`0x004FD63A`, `0x004FD649`, `0x004FD651`), which take the
/// searching house's own centre: every distance is zero, so the first house
/// that is not the house, not passive and not defeated takes the point.
/// With it the search angers the house the oracle's search, run with those
/// reads taking the candidate, angers.
#[test]
fn the_fixed_enemy_search_angers_the_house_the_intended_native_search_angers() {
    let mut differ = 0;
    for row in nearest_oracle()["cases"].as_array().unwrap() {
        let name = &row["name"];
        let entries = row["houses"].as_array().unwrap();
        let grid = nearest_grid(row["ground"].as_array().unwrap());
        let own = int(&row["own"]) as usize;
        let centred = |entry: &Value| !entry[0].is_null() || !entry[1].is_null();
        let shipped = centred(&entries[own])
            .then(|| {
                (0..entries.len()).find(|&index| {
                    index != own && !flag(&entries[index][2]) && !flag(&entries[index][3])
                })
            })
            .flatten();
        let fixed = row["enemy"].as_i64().map(|index| index as usize);
        differ += usize::from(shipped != fixed);
        for (measure, expected) in [
            (None, shipped),
            (
                Some(NearestEnemy {
                    terrain: Some(&grid),
                    ra2: false,
                }),
                fixed,
            ),
        ] {
            let (mut sim, names) = houses(true, entries.len());
            for (&id, entry) in names.iter().zip(entries) {
                let house = sim.houses.get_mut(&id).unwrap();
                house.set_base_center_for_test(optional_cell(&entry[0]));
                house
                    .set_alternate_base_center_for_test(optional_cell(&entry[1]).unwrap_or((0, 0)));
                house.set_multiplay_passive_for_test(flag(&entry[2]));
                house.set_is_defeated_for_test(flag(&entry[3]));
            }
            let owner = names[own];
            pick_enemy(
                &sim.interner,
                &sim.session,
                &sim.house_alliances,
                &mut sim.houses,
                owner,
                false,
                None,
                false,
                measure,
            );
            assert_eq!(
                sim.houses[&owner].enemy_house(),
                expected.map(|index| names[index]),
                "{name}: fixed {}",
                measure.is_some()
            );
        }
    }
    assert_eq!(differ, 7, "cases where the fix changes the choice");
}

/// Fix Original Gameplay Bugs' search exists only with the switch on; in RA2
/// mode it measures game.exe's centres, as RA2's search (`0x004E8990`)
/// already reads each candidate's.
#[test]
fn the_fixed_enemy_search_follows_fix_original_bugs() {
    for (fix, ra2) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut rules = rules();
        rules.general.fix_original_bugs = fix;
        rules.set_ra2_for_test(ra2);
        let search = NearestEnemy::fixed_search(&rules, None);
        assert_eq!(search.is_some(), fix, "fix {fix}, ra2 {ra2}");
        assert!(
            search.is_none_or(|search| search.ra2 == ra2),
            "fix {fix}, ra2 {ra2}"
        );
    }
}

/// Houses `H0..` with these base centres, `owner`'s allies on its side
/// alone (the rescan reads the owner's view).
fn allied_houses(
    centres: &[(u16, u16)],
    owner: usize,
    allies: &[usize],
) -> (Simulation, Vec<InternedId>) {
    let (mut sim, names) = houses(true, centres.len());
    for (&id, &centre) in names.iter().zip(centres) {
        sim.houses
            .get_mut(&id)
            .unwrap()
            .set_base_center_for_test(Some(centre));
    }
    let key = |index: usize| sim.interner.resolve(names[index]).to_owned();
    let owner_key = key(owner);
    let ally_keys: BTreeSet<String> = allies.iter().map(|&index| key(index)).collect();
    sim.house_alliances_mut_for_test()
        .insert(owner_key, ally_keys);
    (sim, names)
}

/// The fixed search passes a nearest ally, in both modes: the anger rescan
/// never takes an ally as the enemy, so the point goes to the nearest house
/// that is no ally, which becomes the enemy.
#[test]
fn the_fixed_enemy_search_passes_a_nearest_ally() {
    for ra2 in [false, true] {
        let (mut sim, names) = allied_houses(&[(10, 10), (40, 40), (10, 12)], 0, &[2]);
        let [owner, far, near] = names[..] else {
            panic!("three houses")
        };
        pick_enemy(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &mut sim.houses,
            owner,
            false,
            None,
            ra2,
            Some(NearestEnemy { terrain: None, ra2 }),
        );
        let house = &sim.houses[&owner];
        assert_eq!(house.grudge_scores().get(&near), None, "ra2 {ra2}");
        assert_eq!(house.grudge_scores().get(&far), Some(&1), "ra2 {ra2}");
        assert_eq!(house.enemy_house(), Some(far), "ra2 {ra2}");
    }
}

/// When every candidate is an ally, the fixed search finds none and the
/// original's choice stands: gamemd's first house, not the nearest ally;
/// game.exe's nearest house, or, with VERA's RA2 Mode lobby teams, none.
/// The house has no enemy either way, as without the fix.
#[test]
fn the_fixed_enemy_search_keeps_the_original_choice_when_every_candidate_is_an_ally() {
    for (ra2, teams) in [(false, false), (true, false), (true, true)] {
        let (mut sim, names) = allied_houses(&[(10, 10), (40, 40), (10, 12)], 0, &[1, 2]);
        let [owner, far, near] = names[..] else {
            panic!("three houses")
        };
        if teams {
            sim.session.set_computer_slot_has_team();
        }
        pick_enemy(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &mut sim.houses,
            owner,
            false,
            None,
            ra2,
            Some(NearestEnemy { terrain: None, ra2 }),
        );
        let angered = if teams {
            None
        } else if ra2 {
            Some(near)
        } else {
            Some(far)
        };
        let house = &sim.houses[&owner];
        for peer in [far, near] {
            assert_eq!(
                house.grudge_scores().get(&peer),
                (Some(peer) == angered).then_some(&1),
                "ra2 {ra2}, teams {teams}"
            );
        }
        assert_eq!(house.enemy_house(), None, "ra2 {ra2}, teams {teams}");
    }
}

/// `AINearestEnemy=` keeps its own package under the fixed search too: when
/// every candidate is an ally its fallback gives the anger point to the
/// first house, not to the nearest.
#[test]
fn ai_nearest_enemy_falls_back_to_the_first_house_under_the_fixed_search() {
    let measure = NearestEnemy {
        terrain: None,
        ra2: false,
    };
    let (mut sim, names) = houses(true, 3);
    let [owner, far, near] = names[..] else {
        panic!("three houses")
    };
    for (&id, centre) in names.iter().zip([(10, 10), (40, 40), (10, 12)]) {
        sim.houses
            .get_mut(&id)
            .unwrap()
            .set_base_center_for_test(Some(centre));
    }
    let owner_name = sim.interner.resolve(owner).to_owned();
    let allies = [far, near].map(|id| sim.interner.resolve(id).to_owned());
    sim.house_alliances_mut_for_test()
        .insert(owner_name, BTreeSet::from(allies));
    pick_enemy(
        &sim.interner,
        &sim.session,
        &sim.house_alliances,
        &mut sim.houses,
        owner,
        false,
        Some(measure),
        false,
        Some(measure),
    );
    let house = &sim.houses[&owner];
    assert_eq!(house.grudge_scores().get(&far), Some(&1));
    assert_eq!(house.grudge_scores().get(&near), None);
    assert_eq!(house.enemy_house(), None);
}

/// The strategy tick of a computer house on each AI, with and without Fix
/// Original Gameplay Bugs: the house's own base lies by the third house's,
/// far from the second's. The original's search angers the second house
/// (the first after its own); the fixed one the nearest, the third, for
/// Original AI, VERA AI and the adaptive commander alike.
#[test]
fn every_computer_takes_the_fixed_enemy_search_only_with_fix_original_bugs() {
    use crate::rules::vera_ai::AiProfile;
    for fix in [false, true] {
        for profile in [AiProfile::Original, AiProfile::Vera, AiProfile::Adaptive] {
            let mut rules = rules();
            rules.general.fix_original_bugs = fix;
            let (mut sim, names) = houses(true, 3);
            let [owner, far, near] = names[..] else {
                panic!("three houses")
            };
            for (&id, centre) in names.iter().zip([(10, 10), (40, 40), (10, 12)]) {
                sim.houses
                    .get_mut(&id)
                    .unwrap()
                    .set_base_center_for_test(Some(centre));
            }
            sim.houses
                .get_mut(&owner)
                .unwrap()
                .play_ai_profile(profile, &rules, 0, 0);
            update_strategy(&mut sim, &rules, owner, None, &mut FrameEffects::default());
            assert_eq!(
                sim.houses[&owner].enemy_house(),
                Some(if fix { near } else { far }),
                "fix {fix}, {profile:?}"
            );
        }
    }
}

/// A computer's strategy tick in a team game whose nearest house is its
/// teammate (`H2`), with the first house (`H0`) far away and the nearest
/// opponent (`H3`) between. Without Fix Original Gameplay Bugs the original
/// stands: gamemd angers the first house; game.exe the teammate, leaving the
/// computer without an enemy, unless VERA's RA2 Mode lobby teams pass it.
/// With the fix the computer takes the nearest opponent in every case.
#[test]
fn a_computer_whose_nearest_house_is_a_teammate_takes_the_nearest_opponent_with_fix_original_bugs()
{
    for (ra2, teams) in [(false, true), (false, false), (true, true), (true, false)] {
        for fix in [false, true] {
            let mut rules = rules();
            rules.general.fix_original_bugs = fix;
            rules.set_ra2_for_test(ra2);
            let (mut sim, names) =
                allied_houses(&[(60, 60), (10, 10), (10, 12), (20, 20)], 1, &[2]);
            let [first, owner, mate, foe] = names[..] else {
                panic!("four houses")
            };
            // The teammate's side of the alliance, as the lobby makes it.
            let (owner_key, mate_key) = (
                sim.interner.resolve(owner).to_owned(),
                sim.interner.resolve(mate).to_owned(),
            );
            sim.house_alliances_mut_for_test()
                .insert(mate_key, BTreeSet::from([owner_key]));
            if teams {
                sim.session.set_computer_slot_has_team();
            }
            update_strategy(&mut sim, &rules, owner, None, &mut FrameEffects::default());
            let expected = match (fix, ra2, teams) {
                (true, ..) | (false, true, true) => Some(foe),
                (false, false, _) => Some(first),
                (false, true, false) => None,
            };
            let house = &sim.houses[&owner];
            let case = format!("ra2 {ra2}, teams {teams}, fix {fix}");
            assert_eq!(house.enemy_house(), expected, "{case}");
            assert_eq!(
                house.grudge_scores().get(&mate),
                (!fix && ra2 && !teams).then_some(&1),
                "{case}"
            );
        }
    }
}
