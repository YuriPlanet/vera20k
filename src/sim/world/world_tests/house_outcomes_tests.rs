//! House outcome tests: short-game defeat counting, flag-to-die, defeat and victory
//! with passive houses and one-way alliances, building captures and the EVA events
//! they raise.

use super::*;
use crate::sim::world::sim_map_services::ready_outcome_for_owner;
use crate::sim::world::sim_map_services::termination_frame_requested;

fn short_game_defeat_test_rules() -> RuleSet {
    let ini = IniFile::from_str(
        "[General]\nBaseUnit=AMCV,SMCV,PCV\n\n\
         [InfantryTypes]\n0=E1\n\n\
         [VehicleTypes]\n0=MTNK\n1=AMCV\n2=SMCV\n3=PCV\n\n\
         [AircraftTypes]\n\n\
         [BuildingTypes]\n0=GACNST\n1=CAGAS01\n\n\
         [CAGAS01]\nStrength=400\nArmor=wood\nInsignificant=yes\nCanBeOccupied=yes\n\n\
         [E1]\nStrength=125\nArmor=flak\nSpeed=4\n\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\n\n\
         [AMCV]\nStrength=450\nArmor=heavy\nSpeed=5\nDeploysInto=GACNST\n\n\
         [SMCV]\nStrength=450\nArmor=heavy\nSpeed=5\nDeploysInto=GACNST\n\n\
         [PCV]\nStrength=450\nArmor=heavy\nSpeed=5\nDeploysInto=GACNST\n\n\
         [GACNST]\nStrength=1000\nArmor=wood\nConstructionYard=yes\nUndeploysInto=AMCV\n\n\
         [CombatDamage]\nC4Warhead=Super\n\n\
         [Warheads]\n0=Super\n\n\
         [Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &IniFile::from_str("[GACNST]\nFoundation=4x3\n"),
    )
    .expect("short game defeat test rules should parse")
}

/// HouseClass::Update's gate calls Blowup_All (`0x004F8F7B`) before
/// MPlayer_Defeated: the straggler dies to its own Health in C4 damage, with
/// no attacker, so no house is credited.
#[test]
fn defeated_house_is_flagged_has_lost_and_its_stragglers_die() {
    for local_loser in [false, true] {
        let rules = short_game_defeat_test_rules();
        let mut sim = Simulation::new();
        sim.session.game_options_mut_for_test().short_game = true;
        let defeated = insert_house_with_counts(&mut sim, "Americans", 0, 1);
        let survivor = insert_house_with_counts(&mut sim, "Russians", 1, 0);
        sim.session
            .set_current_house_for_test(Some(if local_loser { defeated } else { survivor }));
        // A straggler vehicle owned by the losing house.
        insert_test_entity_for_owner(&mut sim, 1, defeated, "MTNK", EntityCategory::Unit);

        check_defeat_now(&mut sim, Some(&rules));

        // Original4FC5AA..4FC6B7 flags only PlayerPtr's result. Defeated
        // membership is shared, while each process owns its local result timer.
        assert!(sim.houses[&defeated].is_defeated());
        assert_eq!(sim.houses[&defeated].has_lost(), local_loser);
        assert!(!sim.houses[&survivor].has_lost());
        assert_eq!(sim.houses[&survivor].has_won(), !local_loser);
        let remote = if local_loser { survivor } else { defeated };
        assert!(sim.houses[&remote].outcome().is_none());
        let (straggler, straggler_hot) = sim
            .entities()
            .get_with_hot(1)
            .expect("dead objects wait for the drain");
        assert_eq!(
            straggler_hot.health().current(),
            0,
            "Blowup_All killed the straggler"
        );
        assert!(
            straggler.seldom.kill_record.killer().is_none(),
            "no house is credited"
        );
        assert_eq!(sim.houses[&survivor].stats().units_killed(), 0);
    }
}

/// Insert a `MultiplayPassive=true` house — the stock `Neutral` (Civilian) and
/// `Special` (JP) shape, which every skirmish creates and which owns civilian
/// map objects for the whole match.
fn insert_passive_house_with_counts(
    sim: &mut Simulation,
    name: &str,
    buildings: i32,
    units: i32,
) -> crate::sim::intern::InternedId {
    let owner = insert_house_with_counts(sim, name, buildings, units);
    let house = sim.houses.get_mut(&owner).expect("house just inserted");
    house.set_multiplay_passive_for_test(true);
    // Stock Civilian/JP are never player-controlled.
    house.set_is_human_for_test(false);
    owner
}

/// Build an alliance graph with exactly the edges given — no symmetrization, so
/// a single `(a, b)` pair models a one-way alliance.
fn directed_alliances(edges: &[(&str, &str)]) -> HouseAllianceMap {
    let mut map = HouseAllianceMap::new();
    for (from, to) in edges {
        map.entry(from.to_ascii_uppercase())
            .or_default()
            .insert(to.to_ascii_uppercase());
        map.entry(to.to_ascii_uppercase()).or_default();
    }
    map
}

#[test]
fn passive_house_owning_buildings_does_not_block_last_player_victory() {
    // The player-visible bug: Neutral/Special own civilian structures on most
    // stock maps, so before the passive filter the alive set never reached 1 and
    // the victory screen never appeared after the last opponent died.
    let rules = short_game_defeat_test_rules();
    let mut sim = Simulation::new();
    sim.session.game_options_mut_for_test().short_game = false;
    let survivor = insert_house_with_counts(&mut sim, "Americans", 3, 4);
    let loser = insert_house_with_counts(&mut sim, "Russians", 0, 0);
    sim.session.set_current_house_for_test(Some(survivor));
    insert_passive_house_with_counts(&mut sim, "Neutral", 7, 0);

    check_defeat_now(&mut sim, Some(&rules));

    assert!(sim.houses[&loser].is_defeated());
    assert!(
        sim.houses[&survivor].has_won(),
        "last non-passive house standing must win despite the Civilian house owning buildings"
    );
}

#[test]
fn explicit_solo_outcomes_advance_and_reach_the_shared_ready_query() {
    use crate::sim::house_state::HouseOutcomeKind;
    for kind in [HouseOutcomeKind::Victory, HouseOutcomeKind::Defeat] {
        let mut sim = Simulation::new();
        let player = insert_house_with_counts(&mut sim, "Americans", 1, 1);
        insert_passive_house_with_counts(&mut sim, "Neutral", 4, 0);
        insert_passive_house_with_counts(&mut sim, "Special", 2, 0);
        sim.session.set_current_house_for_test(Some(player));
        let house = sim.houses.get_mut(&player).unwrap();
        assert!(match kind {
            HouseOutcomeKind::Victory => house.accept_win_result(0, 3, false),
            HouseOutcomeKind::Defeat => house.accept_lose_result(0, 3, false),
        });
        // Accepted outcomes carry no automatic/explicit origin discriminator.
        // Their timer and app-visible readiness must not depend on opponents.
        for tick in 0..=3 {
            sim.session.set_tick_for_test(tick);
            sim.session.set_binary_frame_for_test(tick as u32);
            check_defeat_now(&mut sim, None);
            assert_eq!(
                termination_frame_requested(&sim.session, sim.quit_requested, sim.connection_lost),
                tick == 3
            );
            assert_eq!(
                ready_outcome_for_owner(
                    &sim.session,
                    &sim.houses,
                    sim.frame_continuation.as_ref(),
                    player
                )
                .is_some(),
                tick == 3
            );
        }
        assert_eq!(
            ready_outcome_for_owner(
                &sim.session,
                &sim.houses,
                sim.frame_continuation.as_ref(),
                player
            )
            .unwrap()
            .kind,
            kind
        );
        assert!(
            sim.sound_events.is_empty(),
            "timer advancement must not replay EVA"
        );
    }
}

#[test]
fn one_way_alliance_does_not_end_the_game() {
    // Original4FC3DE..4FC591 scans at a defeat, not every House rung;
    //4FC6AC flags only this process's PlayerPtr after mutual-alliance checks.
    let rules = short_game_defeat_test_rules();
    for mutual in [false, true] {
        let mut sim = Simulation::new();
        sim.session.game_options_mut_for_test().short_game = false;
        let a = insert_house_with_counts(&mut sim, "Americans", 1, 1);
        let b = insert_house_with_counts(&mut sim, "Russians", 1, 1);
        let opponent = insert_house_with_counts(&mut sim, "YuriCountry", 1, 0);
        sim.session.set_current_house_for_test(Some(a));
        *sim.house_alliances_mut_for_test() = if mutual {
            directed_alliances(&[("Americans", "Russians"), ("Russians", "Americans")])
        } else {
            directed_alliances(&[("Americans", "Russians")])
        };
        check_defeat_now(&mut sim, Some(&rules));
        assert!(
            !sim.houses[&a].has_won(),
            "no defeat has triggered completion"
        );
        sim.houses
            .get_mut(&opponent)
            .unwrap()
            .tracking_mut_for_test()
            .set_buildings_for_test(0);
        check_defeat_now(&mut sim, Some(&rules));
        assert!(sim.houses[&opponent].is_defeated());
        assert_eq!(
            sim.houses[&a].has_won(),
            mutual,
            "only mutual allies qualify after opponent defeat"
        );
        assert!(
            !sim.houses[&b].has_won(),
            "remote ally has no local result flag"
        );
        assert!(sim.houses[&b].outcome().is_none());
        assert!(sim.houses[&opponent].outcome().is_none());
    }
}

fn capture_eva_rules() -> RuleSet {
    capture_eva_rules_with("", "", "")
}

fn capture_eva_rules_with(general: &str, gapowr_extra: &str, caolid_extra: &str) -> RuleSet {
    let general = if general.is_empty() {
        String::new()
    } else {
        format!("[General]\n{general}")
    };
    let ini = IniFile::from_str(&format!(
        "{general}[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
         [BuildingTypes]\n0=GAPOWR\n1=CAOILD\n\n\
         [GAPOWR]\nStrength=100\nArmor=wood\nCapturable=yes\n{gapowr_extra}\n\
         [CAOILD]\nStrength=1000\nArmor=wood\nCapturable=yes\nNeedsEngineer=yes\n\
         CaptureEvaEvent=EVA_OilRefineryCaptured\n{caolid_extra}"
    ));
    RuleSet::from_ini(&ini).expect("capture eva rules should parse")
}

fn captured_events(
    sim: &Simulation,
) -> Vec<(InternedId, InternedId, bool, bool, Option<InternedId>)> {
    sim.sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::BuildingCaptured {
                old_owner,
                new_owner,
                tech_building,
                radar,
                capture_eva_event,
                ..
            } => Some((
                *old_owner,
                *new_owner,
                *tech_building,
                radar.is_some_and(|request| {
                    request.event_type == crate::sim::radar::RadarEventType::BuildingCaptured
                }),
                *capture_eva_event,
            )),
            _ => None,
        })
        .collect()
}

/// `BuildingClass::ChangeOwner 0x004483FB..0x0044848F`: an ordinary building
/// goes through `CreateRadarEvent(10, cell)` and announces only when the
/// client's radar array accepted the event, so the world publishes the type-10
/// request with every such capture (the fourth tuple field). Row 10 of the
/// `0x007F0998` type table is not unique; `render::radar::events` pins that a
/// second capture next to a live event is accepted too.
#[test]
fn engineer_capture_of_an_ordinary_building_requests_the_radar_event() {
    let rules = capture_eva_rules();
    let mut sim = Simulation::new();
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let player = insert_house_with_counts(&mut sim, "Americans", 0, 0);
    let enemy = insert_house_with_counts(&mut sim, "Russians", 2, 0);
    sim.houses
        .get_mut(&enemy)
        .expect("enemy")
        .set_is_human_for_test(false);
    insert_test_entity_for_owner(&mut sim, 1, enemy, "GAPOWR", EntityCategory::Structure);
    insert_test_entity_for_owner(&mut sim, 2, enemy, "GAPOWR", EntityCategory::Structure);
    sim.substrate
        .entities
        .get_mut(2)
        .expect("second plant")
        .position
        .set_rx_for_test(11);

    announce_building_capture(
        &sim.substrate.entities,
        &mut sim.interner,
        &sim.session,
        &mut sim.sound_events,
        &sim.houses,
        1,
        player,
        &rules,
    );
    assert_eq!(
        captured_events(&sim),
        vec![(enemy, player, false, true, None)]
    );

    // A second capture one cell away publishes its own request as well.
    sim.sound_events.clear_for_test();
    announce_building_capture(
        &sim.substrate.entities,
        &mut sim.interner,
        &sim.session,
        &mut sim.sound_events,
        &sim.houses,
        2,
        player,
        &rules,
    );
    assert_eq!(
        captured_events(&sim),
        vec![(enemy, player, false, true, None)]
    );
}

/// A Phobos building authored as `ConsideredVehicle=yes` makes the native
/// `IsVehicle`/`IsStrange` virtual true even without a 1x1 foundation or
/// `UndeploysInto`; the Phobos ChangeOwner wrapper then clears the announce
/// argument, so no radar request or capture EVA is published.
#[test]
fn considered_vehicle_capture_skips_the_capture_announcement() {
    let rules = capture_eva_rules_with("Phobos=yes\n", "ConsideredVehicle=yes\n", "");
    assert_eq!(
        rules.object("GAPOWR").unwrap().phobos_considered_vehicle(),
        Some(true)
    );
    let mut sim = Simulation::new();
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let player = insert_house_with_counts(&mut sim, "Americans", 0, 0);
    let enemy = insert_house_with_counts(&mut sim, "Russians", 1, 0);
    sim.houses
        .get_mut(&enemy)
        .expect("enemy")
        .set_is_human_for_test(false);
    insert_test_entity_for_owner(&mut sim, 1, enemy, "GAPOWR", EntityCategory::Structure);

    announce_building_capture(
        &sim.substrate.entities,
        &mut sim.interner,
        &sim.session,
        &mut sim.sound_events,
        &sim.houses,
        1,
        player,
        &rules,
    );
    assert!(captured_events(&sim).is_empty());
}

/// `0x00448401 MOV CL,[Type+0x1552]` (`NeedsEngineer=`): no radar event; the
/// old owner's `EVA_TechBuildingLost` and the new owner's `CaptureEvaEvent=`
/// are the app's to route.
#[test]
fn engineer_capture_of_a_tech_building_carries_its_capture_eva_event() {
    let rules = capture_eva_rules();
    let mut sim = Simulation::new();
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let player = insert_house_with_counts(&mut sim, "Americans", 0, 0);
    let civilian = insert_passive_house_with_counts(&mut sim, "Neutral", 1, 0);
    insert_test_entity_for_owner(&mut sim, 1, civilian, "CAOILD", EntityCategory::Structure);

    announce_building_capture(
        &sim.substrate.entities,
        &mut sim.interner,
        &sim.session,
        &mut sim.sound_events,
        &sim.houses,
        1,
        player,
        &rules,
    );
    let line = sim.interner.get("EVA_OilRefineryCaptured");
    assert!(
        line.is_some(),
        "the CaptureEvaEvent name is interned for the app"
    );
    assert_eq!(
        captured_events(&sim),
        vec![(civilian, player, true, false, line)],
        "NeedsEngineer skips CreateRadarEvent"
    );
}

/// `0x004483C6/0x004483D1`: a human house on one side is required, and
/// `0x004483E1`: a `MultiplayPassive` new owner never announces.
#[test]
fn engineer_capture_is_silent_without_a_human_side_or_into_a_passive_house() {
    let rules = capture_eva_rules();
    let mut sim = Simulation::new();
    // Skirmish: `IsControlledByHuman` is the human flag alone (`0x0050B730`).
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let ai_a = insert_house_with_counts(&mut sim, "Russians", 1, 0);
    let ai_b = insert_house_with_counts(&mut sim, "Cubans", 0, 0);
    let civilian = insert_passive_house_with_counts(&mut sim, "Neutral", 0, 0);
    let player = insert_house_with_counts(&mut sim, "Americans", 1, 0);
    for ai in [ai_a, ai_b] {
        let house = sim.houses.get_mut(&ai).expect("ai house");
        house.set_is_human_for_test(false);
        house.set_player_control_for_test(false);
    }
    insert_test_entity_for_owner(&mut sim, 1, ai_a, "GAPOWR", EntityCategory::Structure);
    insert_test_entity_for_owner(&mut sim, 2, player, "GAPOWR", EntityCategory::Structure);

    announce_building_capture(
        &sim.substrate.entities,
        &mut sim.interner,
        &sim.session,
        &mut sim.sound_events,
        &sim.houses,
        1,
        ai_b,
        &rules,
    );
    assert!(
        captured_events(&sim).is_empty(),
        "AI-vs-AI capture: nobody listens"
    );
    announce_building_capture(
        &sim.substrate.entities,
        &mut sim.interner,
        &sim.session,
        &mut sim.sound_events,
        &sim.houses,
        2,
        civilian,
        &rules,
    );
    assert!(
        captured_events(&sim).is_empty(),
        "passive new owner is silent"
    );
}

/// `HouseClass::MPlayer_Defeated 0x004FC30F..0x004FC3BC`: every non-passive
/// defeat is announced; the app splits local from other.
#[test]
fn defeat_of_a_non_passive_house_emits_player_defeated() {
    let rules = short_game_defeat_test_rules();
    let mut sim = Simulation::new();
    let player = insert_house_with_counts(&mut sim, "Americans", 1, 0);
    let enemy = insert_house_with_counts(&mut sim, "Russians", 0, 0);
    let civilian = insert_passive_house_with_counts(&mut sim, "Neutral", 0, 0);

    check_defeat_now(&mut sim, Some(&rules));

    let defeated: Vec<InternedId> = sim
        .sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::PlayerDefeated { house } => Some(*house),
            _ => None,
        })
        .collect();
    assert_eq!(defeated, vec![enemy]);
    assert!(!sim.houses[&player].is_defeated());
    assert!(
        !sim.houses[&civilian].is_defeated(),
        "passive houses are never evaluated"
    );

    // A house already flagged defeated is not announced again.
    sim.sound_events.clear_for_test();
    check_defeat_now(&mut sim, Some(&rules));
    assert!(
        sim.sound_events
            .iter()
            .all(|event| !matches!(event, SimSoundEvent::PlayerDefeated { .. }))
    );
}
