//! VERA AI at a match's launch (docs/en/vera-ai.md): which computer houses play
//! it, and the values they then hold in place of retail's.

use super::{HouseDifficulty, NormalizedSkirmishSlot, populate_launch_houses};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::AiProfile;
use crate::sim::house_state::HouseState;
use crate::sim::world::Simulation;
use crate::skirmish_launch::{LaunchCountry, LaunchStartPosition, LaunchTeam};

/// A Russian launch seat; a computer plays at Hard (Brutal).
fn seat(rules: &RuleSet, name: &str, human: bool, original_ai: bool) -> NormalizedSkirmishSlot {
    let russians = rules
        .country_index("Russians")
        .expect("rules declare Russians");
    NormalizedSkirmishSlot {
        owner_name: name.to_owned(),
        country: LaunchCountry::from_country_index(u32::from(russians.0)),
        color_index: 0,
        start_position: LaunchStartPosition::Auto,
        team: LaunchTeam::None,
        is_human: human,
        observer: false,
        controllers: Vec::new(),
        handle: None,
        difficulty: if human {
            HouseDifficulty::Normal
        } else {
            HouseDifficulty::Hard
        },
        commander: None,
        ai_profile: if human || original_ai {
            AiProfile::Original
        } else {
            AiProfile::Vera
        },
        previous_vera: false,
        bot_seat: false,
        starting_credits: 10_000,
    }
}

/// The skirmish houses `seats` launch, in that array order.
fn launched(rules: &RuleSet, seats: &[NormalizedSkirmishSlot]) -> Simulation {
    let mut sim = Simulation::with_seed(9);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    populate_launch_houses(&mut sim, seats, rules);
    sim
}

fn house<'s>(sim: &'s Simulation, name: &str) -> &'s HouseState {
    &sim.houses[&sim.interner.get(name).expect("launched house")]
}

/// A computer seat plays VERA AI and holds VERA's Brutal team delay (900) and
/// RepairDelay (.01); a seat the launch keeps on Original AI holds what
/// SetDifficulty (0x4F6EC0) stores at Hard from retail rules: TeamDelays 2000
/// and the [Easy] row's RepairDelay .02. Each team delay adds the house's
/// 175-frame phase per array index (0x004F7102..0x004F712D).
#[test]
fn legacy_vera_and_original_profiles_keep_their_team_and_repair_delays() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    let sim = launched(
        &rules,
        &[
            seat(&rules, "Player", true, false),
            seat(&rules, "Computer1", false, false),
            seat(&rules, "Computer2", false, true),
        ],
    );
    assert_eq!(house(&sim, "Player").ai_profile(), AiProfile::Original);
    let vera = house(&sim, "Computer1");
    assert_eq!(vera.ai_profile(), AiProfile::Vera);
    assert_eq!(vera.team_creation().timer().duration(), 900 + 175);
    assert_eq!(vera.repair_delay(), f64::from(0.01f32));
    let original = house(&sim, "Computer2");
    assert_eq!(original.ai_profile(), AiProfile::Original);
    assert_eq!(original.team_creation().timer().duration(), 2000 + 2 * 175);
    assert_eq!(original.repair_delay(), f64::from(0.02f32));
}

/// Older launches could assign the VERA team profile before reading mod rules.
#[test]
fn historical_vera_seats_still_respect_the_recorded_rules() {
    for (general, profile) in [
        ("", AiProfile::Vera),
        ("[General]\nVeraAI=no\n", AiProfile::Original),
    ] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[Countries]\n0=Russians\n[Russians]\nSide=Nod\n{general}"
        )))
        .expect("rules");
        let sim = launched(&rules, &[seat(&rules, "Computer1", false, false)]);
        assert_eq!(
            house(&sim, "Computer1").ai_profile(),
            profile,
            "{general:?}"
        );
    }
}

#[test]
fn legacy_vera_uses_the_commander_only_on_hard() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Russians\n[Russians]\nSide=Nod\n",
    ))
    .unwrap();
    let mut medium = seat(&rules, "Medium", false, false);
    medium.difficulty = HouseDifficulty::Normal;
    let mut easy = seat(&rules, "Easy", false, false);
    easy.difficulty = HouseDifficulty::Easy;
    let sim = launched(
        &rules,
        &[
            seat(&rules, "Human", true, false),
            seat(&rules, "Brutal", false, false),
            seat(&rules, "Original", false, true),
            medium,
            easy,
        ],
    );
    assert!(house(&sim, "Brutal").plays_commander());
    for name in ["Human", "Original", "Medium", "Easy"] {
        assert!(!house(&sim, name).plays_commander(), "{name}");
    }
}

/// Each Brutal commander first thinks its house's index of frames into the
/// match, with the player's house first in the launch's order.
#[test]
fn each_brutal_commander_first_thinks_its_house_index_of_frames_in() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Russians\n[Russians]\nSide=Nod\n",
    ))
    .unwrap();
    let sim = launched(
        &rules,
        &[
            seat(&rules, "Human", true, false),
            seat(&rules, "Brutal1", false, false),
            seat(&rules, "Original", false, true),
            seat(&rules, "Brutal2", false, false),
        ],
    );
    let first_think = |name| {
        house(&sim, name)
            .vera_commander()
            .map(|commander| commander.next_think_for_test())
    };
    assert_eq!(
        ["Human", "Brutal1", "Original", "Brutal2"].map(first_think),
        [None, Some(1), None, Some(3)]
    );
}

#[test]
fn westwood_brutal_and_vera_receive_their_own_cash_refunds_combat_and_harvest_rules() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nMultiplayerAICM=400,0,0\nAIVirtualPurifiers=4,2,0\nPurifierBonus=.25\nRefundPercent=50%\n\
         [Countries]\n0=Russians\n[Russians]\nSide=Nod\n\
         [Easy]\nArmor=1.2\nROF=.8\nBuildTime=.8\n[Normal]\nArmor=1.0\nROF=1.0\nBuildTime=1.0\n\
         [BuildingTypes]\n0=REF\n1=PUR\n[REF]\nStrength=500\nCost=1000\n\
         [PUR]\nStrength=500\nOrePurifier=yes\n[Tiberiums]\n0=Riparius\n[Riparius]\nValue=20\n[Clear]\nBuildable=yes\n",
    )).unwrap();
    use crate::skirmish_launch::{AiDifficulty, battle_session};
    let country = LaunchCountry::from_country_index(0);
    let mut session = battle_session(
        "test.map",
        &[
            (country, AiDifficulty::Hard),
            (country, AiDifficulty::Vera),
            (country, AiDifficulty::Normal),
            (country, AiDifficulty::Easy),
            (country, AiDifficulty::Hard),
            (country, AiDifficulty::Hard),
        ],
    );
    session.previous_vera_slots.push(5);
    session.legacy_commander_slots.push(6);
    let mut slots = super::normalized_launch_slots(&session);
    for (slot, name) in slots.iter_mut().zip([
        "Human", "Brutal", "Adaptive", "Medium", "Easy", "Previous", "Legacy",
    ]) {
        slot.owner_name = name.to_owned();
    }
    let mut sim = launched(&rules, &slots);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let start = house(&sim, "Human").economy().available_money();
    assert!(start > 0);
    let human_biases = house(&sim, "Human").scalar_difficulty_biases();
    assert_eq!(
        &house(&sim, "Adaptive").scalar_difficulty_biases()[..7],
        &human_biases[..7]
    );
    assert_ne!(
        house(&sim, "Brutal").rof_bias(),
        house(&sim, "Human").rof_bias()
    );
    assert_eq!(house(&sim, "Brutal").difficulty(), HouseDifficulty::Hard);
    let policy = sim.session.rule_policy();
    super::apply_skirmish_ai_opening_credits(&mut sim.houses, &rules, policy);
    // A base deposit of 160 gains 40 per virtual purifier. Adding a real
    // purifier should still increase each of these amounts by another 40.
    for (name, x, cash, ore, refund) in [
        ("Human", 4, start, 160, 500),
        ("Brutal", 8, start * 5, 320, 1000),
        ("Adaptive", 12, start, 160, 500),
        ("Medium", 16, start, 240, 1000),
        ("Easy", 20, start, 160, 1000),
        ("Previous", 24, start * 5, 320, 1000),
        ("Legacy", 28, start, 160, 500),
    ] {
        let refinery = sim
            .spawn_object("REF", name, x, 8, 0, &rules)
            .unwrap_or_else(|| panic!("could not place {name}'s refinery at ({x}, 8)"));
        assert_eq!(
            house(&sim, name).economy().available_money(),
            cash,
            "{name}"
        );
        assert_eq!(
            crate::sim::production::techno_refund(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                &rules,
                refinery,
            ),
            Some(refund),
            "{name}"
        );
        for bonus in [0, 40] {
            if bonus != 0 {
                sim.spawn_object("PUR", name, x, 12, 0, &rules).unwrap();
            }
            let before = house(&sim, name).economy().available_money();
            crate::sim::miner::pay_refinery_owner(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.debug_tools,
                &mut sim.houses,
                &rules,
                refinery,
                crate::rules::tiberium_type::TiberiumTypeId(0),
                8,
                None,
            );
            assert_eq!(
                house(&sim, name).economy().available_money() - before,
                ore + bonus,
                "{name}"
            );
        }
    }
}

/// The houses `seats` launch, under the stock skirmish rules or, with
/// `legacy`, those of a launch recorded before bot seats played the
/// player's economy.
fn launched_under(rules: &RuleSet, seats: &[NormalizedSkirmishSlot], legacy: bool) -> Simulation {
    let mut sim = Simulation::with_seed(9);
    let mode = crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true);
    let policy = mode.stock_rule_policy(None);
    sim.install_session_admission(mode, None, policy.with_bot_seat_player_economy(!legacy));
    populate_launch_houses(&mut sim, seats, rules);
    sim
}

/// A bot seat's house (RFC 0001 6j) plays the player's economy: no
/// `CompEasyBonus=` step, no `MultiplayerAICM=` grant, no
/// `AIVirtualPurifiers=`, the player's `RefundPercent=` and the player's
/// `[Normal]` row, its RepairDelay included, whatever difficulty its seat
/// has. A Brutal, a Normal and a VERA AI computer in the same match keep
/// their own rules (the Normal one steps up for the second human). A launch
/// recorded before the rule plays its bots as the computers they are.
#[test]
fn bot_seats_take_the_players_cash_refunds_harvest_and_combat_row() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nMultiplayerAICM=400,0,0\nAIVirtualPurifiers=4,2,0\nPurifierBonus=.25\nRefundPercent=50%\n\
         [Countries]\n0=Russians\n[Russians]\nSide=Nod\n\
         [Easy]\nArmor=1.2\nROF=.8\nBuildTime=.8\nRepairDelay=.01\n\
         [Normal]\nArmor=1.0\nROF=1.0\nBuildTime=1.0\nRepairDelay=.02\n\
         [BuildingTypes]\n0=REF\n1=PUR\n[REF]\nStrength=500\nCost=1000\n\
         [PUR]\nStrength=500\nOrePurifier=yes\n[Tiberiums]\n0=Riparius\n[Riparius]\nValue=20\n[Clear]\nBuildable=yes\n",
    ))
    .unwrap();
    assert!(rules.general.comp_easy_bonus);
    use crate::skirmish_launch::{AiDifficulty, BotSeat, battle_session};
    let country = LaunchCountry::from_country_index(0);
    let mut session = battle_session(
        "test.map",
        &[
            (country, AiDifficulty::Hard),
            (country, AiDifficulty::Normal),
            (country, AiDifficulty::Vera),
            (country, AiDifficulty::Normal),
            (country, AiDifficulty::Hard),
        ],
    );
    let bot = |raw_slot_index| BotSeat {
        raw_slot_index,
        file: "bot.wasm".to_owned(),
        sha256: "0".repeat(64),
        policy: Default::default(),
    };
    session.set_bot_seats(vec![bot(4), bot(5)]).unwrap();
    // In the older recording, the multiplayer bonus promoted this
    // Medium bot to Hard and seated the historical VERA commander.
    let mut recorded = session.clone();
    recorded.legacy_commander_slots.push(4);
    for (legacy, launch) in [(false, &session), (true, &recorded)] {
        let mut slots = super::normalized_launch_slots(launch);
        let names = ["Human", "Brutal", "Medium", "Adaptive", "Bot", "BrutalBot"];
        for (slot, name) in slots.iter_mut().zip(names) {
            slot.owner_name = name.to_owned();
        }
        assert_eq!(
            slots.iter().map(|slot| slot.bot_seat).collect::<Vec<_>>(),
            [false, false, false, false, true, true]
        );
        // The multiplayer difficulty bonus must not change the controller.
        assert_eq!(slots[2].ai_profile, AiProfile::Original);
        // A second human (here an observer) turns `CompEasyBonus=` on.
        let mut observer = slots[0].clone();
        observer.owner_name = "Observer".to_owned();
        observer.observer = true;
        slots.push(observer);

        let mut sim = launched_under(&rules, &slots, legacy);
        assert_eq!(house(&sim, "Bot").plays_commander(), legacy);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let start = house(&sim, "Human").economy().available_money();
        assert!(start > 0);
        let human = house(&sim, "Human").scalar_difficulty_biases();
        let policy = sim.session.rule_policy();
        super::apply_skirmish_ai_opening_credits(&mut sim.houses, &rules, policy);
        use HouseDifficulty::{Hard, Normal};
        // (name, difficulty, cash, ore for 8 bales, refund, human row)
        let computer = (Hard, start * 5, 320, 1000, false);
        let player = (Normal, start, 160, 500, true);
        let brutal_vera = (Hard, start, 160, 500, false);
        let expected = [
            ("Human", player),
            ("Brutal", computer),
            ("Medium", computer),
            ("Adaptive", brutal_vera),
            // Before, the step made the Normal VERA AI bot seat a Brutal
            // one, with the commander's own rules.
            ("Bot", if legacy { brutal_vera } else { player }),
            (
                "BrutalBot",
                if legacy {
                    computer
                } else {
                    (Hard, start, 160, 500, true)
                },
            ),
        ];
        for (index, (name, (difficulty, cash, ore, refund, human_row))) in
            expected.into_iter().enumerate()
        {
            let x = 4 + 4 * index as u16;
            let label = format!("{name} legacy={legacy}");
            assert_eq!(
                house(&sim, name).bot_seat(),
                name.ends_with("Bot"),
                "{label}"
            );
            assert_eq!(house(&sim, name).difficulty(), difficulty, "{label}");
            assert_eq!(
                house(&sim, name).scalar_difficulty_biases() == human,
                human_row,
                "{label}"
            );
            let refinery = sim
                .spawn_object("REF", name, x, 8, 0, &rules)
                .unwrap_or_else(|| panic!("could not place {name}'s refinery at ({x}, 8)"));
            assert_eq!(
                house(&sim, name).economy().available_money(),
                cash,
                "{label}"
            );
            assert_eq!(
                crate::sim::production::techno_refund(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.session,
                    &sim.houses,
                    &rules,
                    refinery,
                ),
                Some(refund),
                "{label}"
            );
            // A real purifier adds its 40 for every house.
            for bonus in [0, 40] {
                if bonus != 0 {
                    sim.spawn_object("PUR", name, x, 12, 0, &rules).unwrap();
                }
                let before = house(&sim, name).economy().available_money();
                sim.pay_refinery_owner_for_test(&rules, refinery, 0, 8);
                assert_eq!(
                    house(&sim, name).economy().available_money() - before,
                    ore + bonus,
                    "{label}"
                );
            }
        }
        assert_eq!(
            house(&sim, "BrutalBot").repair_delay() == house(&sim, "Human").repair_delay(),
            !legacy
        );
        // The trainer's `/ai easy` changes the AI tables a bot seat's house
        // indexes, but not the row it plays with.
        let bot = sim.interner.get("Bot").unwrap();
        let human_row = house(&sim, "Human").scalar_difficulty_biases();
        let policy = sim.session.rule_policy();
        let house = sim.houses.get_mut(&bot).unwrap();
        let country = Default::default();
        house.set_difficulty_live(HouseDifficulty::Easy, &rules, country, policy);
        assert_eq!(house.difficulty(), HouseDifficulty::Easy);
        assert_eq!(house.scalar_difficulty_biases() == human_row, !legacy);
    }
}

/// A VERA AI difficulty bot seat gets player harvest income,
/// the player's `[Normal]` combat/repair row, and no Brutal-VERA civilian ban;
/// bot seats of any difficulty share player capture-keep, Ares `TechLevel=-1` /
/// `AllowBypassBuildLimit`, and negative `BuildLimit=` checks without regressing
/// `sync_module_seats`.
#[test]
fn bot_seats_share_player_capture_build_limit_and_vera_seat_rules() {
    use crate::sim::ext_state::claims::{DomainClaims, sync_module_seats};
    use crate::sim::production::{CanBuild, buildable_by_player, can_build};
    use crate::sim::world::FrameEffects;
    use crate::skirmish_launch::{AiDifficulty, BotSeat, battle_session};

    // 1. AiDifficulty::Vera bot seat keeps 0 virtual purifiers and [Normal] repair delay.
    let vera_rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nAIVirtualPurifiers=4,2,0\nPurifierBonus=.25\n\
         [Countries]\n0=Russians\n[Russians]\nSide=Nod\n\
         [Easy]\nRepairDelay=.01\n[Normal]\nRepairDelay=.02\n\
         [BuildingTypes]\n0=REF\n[REF]\nStrength=500\nCost=1000\nRefinery=yes\n\
         [Tiberiums]\n0=Riparius\n[Riparius]\nValue=25\n[Clear]\nBuildable=yes\n",
    ))
    .unwrap();
    let country = LaunchCountry::from_country_index(0);
    let mut session = battle_session(
        "test.map",
        &[(country, AiDifficulty::Vera), (country, AiDifficulty::Vera)],
    );
    session
        .set_bot_seats(vec![BotSeat {
            raw_slot_index: 1,
            file: "bot.wasm".to_owned(),
            sha256: "0".repeat(64),
            policy: Default::default(),
        }])
        .unwrap();
    let mut slots = super::normalized_launch_slots(&session);
    for (slot, name) in slots.iter_mut().zip(["Human", "VeraBot", "VeraAi"]) {
        slot.owner_name = name.to_owned();
    }
    let mut sim = launched_under(&vera_rules, &slots, false);
    crate::sim::arena_fixture::flat_ground(&mut sim, &vera_rules);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, &vera_rules);
    sim.resolve_type_handles(&vera_rules);
    let vera_bot_id = sim.interner.get("VeraBot").unwrap();
    let vera_ai_id = sim.interner.get("VeraAi").unwrap();
    assert_eq!(
        crate::sim::miner::miner_system::effective_purifier_count(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &vera_rules,
            vera_bot_id,
        ),
        0,
        "VERA-difficulty bot seat uses player harvest income"
    );
    assert_eq!(
        crate::sim::miner::miner_system::effective_purifier_count(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &vera_rules,
            vera_ai_id,
        ),
        0
    );
    assert_eq!(
        house(&sim, "VeraBot").repair_delay(),
        house(&sim, "Human").repair_delay()
    );

    // 2. sync_module_seats and mark_bot_seats steady state do not bump Houses::writes when unchanged,
    // and clearing stale bot seats through sync_module_seats when claims are empty works.
    let empty_claims = DomainClaims::default();
    let mut empty_sim = launched_under(&vera_rules, &[seat(&vera_rules, "Human", true, false)], false);
    let writes_before = empty_sim.houses.writes();
    assert!(sync_module_seats(&mut empty_sim.houses, &empty_claims).is_empty());
    assert_eq!(empty_sim.houses.writes(), writes_before);

    let bot_index = sim.houses.index_of(vera_bot_id).unwrap();
    let steady_writes = sim.houses.writes();
    sim.houses.mark_bot_seats(std::iter::once(bot_index));
    assert_eq!(sim.houses.writes(), steady_writes);
    assert_eq!(sim.houses.bot_seats(), &[vera_bot_id]);
    assert!(sync_module_seats(&mut sim.houses, &empty_claims).is_empty());
    assert!(sim.houses.bot_seats().is_empty());
    assert!(!house(&sim, "VeraBot").bot_seat());
    sim.houses.mark_bot_seats(std::iter::once(bot_index));
    assert_eq!(sim.houses.bot_seats(), &[vera_bot_id]);
    assert!(house(&sim, "VeraBot").bot_seat());

    // 3. Normal & Hard bot seats keep Engineer-captured buildings instead of auto-selling.
    let mut capture_rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Russians\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=POWR\n\
         [POWR]\nStrength=500\nCost=600\nCapturable=yes\n\
         [Clear]\nBuildable=yes\n",
    ))
    .unwrap();
    capture_rules.set_buildup_control_for_test("POWR", [0, 4, 1]);
    let mut bot_norm = seat(&capture_rules, "BotNorm", false, true);
    bot_norm.difficulty = HouseDifficulty::Normal;
    bot_norm.bot_seat = true;
    let mut bot_hard = seat(&capture_rules, "BotHard", false, true);
    bot_hard.difficulty = HouseDifficulty::Hard;
    bot_hard.bot_seat = true;
    let mut comp = seat(&capture_rules, "CompNorm", false, true);
    comp.difficulty = HouseDifficulty::Normal;
    let victim = seat(&capture_rules, "Victim", true, false);
    for legacy in [false, true] {
        let mut cap_sim = launched_under(
            &capture_rules,
            &[victim.clone(), bot_norm.clone(), bot_hard.clone(), comp.clone()],
            legacy,
        );
        crate::sim::arena_fixture::flat_ground(&mut cap_sim, &capture_rules);
        let mut effects = FrameEffects::default();
        for (index, (captor, should_sell)) in [
            ("BotNorm", legacy),
            ("BotHard", legacy),
            ("CompNorm", true),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 6 + 6 * index as u16;
            let bld = cap_sim
                .spawn_object("POWR", "Victim", x, 8, 0, &capture_rules)
                .unwrap();
            let captor_id = cap_sim.interner.get(captor).unwrap();
            cap_sim.change_owner_with_rules(bld, captor_id, &capture_rules, None, &mut effects);
            let selling = cap_sim
                .entities()
                .mission(bld)
                .is_some_and(|m| m.effective().known() == Some(crate::sim::mission::MissionType::Selling));
            assert_eq!(selling, should_sell, "{captor} legacy={legacy}");
        }
    }

    // 4. Ares TechLevel=-1 rejection and AllowBypassBuildLimit=yes suppression for bot seats.
    {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let ares_rules = RuleSet::from_ini(&IniFile::from_str(
            "[GlobalControls]\nAllowBypassBuildLimit=yes,yes,yes\n\
             [Countries]\n0=Russians\n[Russians]\nSide=Nod\n\
             [BuildingTypes]\n0=YARD\n1=CAPPED\n2=HIDDEN\n\
             [YARD]\nStrength=500\nFactory=BuildingType\nOwner=Russians\nTechLevel=1\n\
             [CAPPED]\nStrength=500\nCost=100\nOwner=Russians\nPrerequisite=YARD\nTechLevel=1\nBuildLimit=1\n\
             [HIDDEN]\nStrength=500\nCost=100\nOwner=Russians\nPrerequisite=YARD\nTechLevel=-1\n\
             [Clear]\nBuildable=yes\n",
        ))
        .unwrap();
        let mut bot = seat(&ares_rules, "Bot", false, true);
        bot.difficulty = HouseDifficulty::Hard;
        bot.bot_seat = true;
        let mut comp = seat(&ares_rules, "Comp", false, true);
        comp.difficulty = HouseDifficulty::Hard;
        let mut ares_sim = launched_under(&ares_rules, &[bot, comp], false);
        crate::sim::arena_fixture::flat_ground(&mut ares_sim, &ares_rules);
        crate::sim::world::intern_rule_type_ids(&mut ares_sim.interner, &ares_rules);
        ares_sim.resolve_type_handles(&ares_rules);
        for (name, x) in [("Bot", 6), ("Comp", 16)] {
            ares_sim.spawn_object("YARD", name, x, 8, 0, &ares_rules).unwrap();
            ares_sim.spawn_object("CAPPED", name, x + 4, 8, 0, &ares_rules).unwrap();
        }
        let capped = ares_rules.object("CAPPED").unwrap();
        let hidden = ares_rules.object("HIDDEN").unwrap();
        let bot_id = ares_sim.interner.get("Bot").unwrap();
        let comp_id = ares_sim.interner.get("Comp").unwrap();
        let check = |owner, obj| {
            can_build(
                &ares_sim.substrate.entities,
                &ares_sim.interner,
                &ares_sim.type_tech_levels,
                &ares_sim.production,
                &ares_sim.session,
                &ares_sim.debug_tools,
                &ares_sim.houses,
                &ares_sim.trigger_runtime,
                &ares_sim.ext_modules,
                &ares_rules,
                owner,
                obj,
                false,
                false,
            )
        };
        assert_eq!(check(bot_id, capped), CanBuild::AtLimit, "bot obeys BuildLimit=1 under Ares");
        assert_eq!(check(comp_id, capped), CanBuild::Yes, "normal AI still bypasses BuildLimit under Ares");
        assert_eq!(check(bot_id, hidden), CanBuild::No, "bot rejects TechLevel=-1 under Ares");
        assert_eq!(check(comp_id, hidden), CanBuild::Yes, "normal AI can build TechLevel=-1 under Ares");
        assert!(!buildable_by_player(
            &ares_sim.substrate.entities,
            &ares_sim.interner,
            &ares_sim.type_tech_levels,
            &ares_sim.production,
            &ares_sim.session,
            &ares_sim.debug_tools,
            &ares_sim.houses,
            &ares_sim.trigger_runtime,
            &ares_sim.ext_modules,
            &ares_rules,
            bot_id,
            hidden,
        ));
    }

    // 5. Non-Ares negative BuildLimit=-1 in buildable_by_player and no Brutal-VERA civilian ban on Vera bot seats.
    let civ_rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Russians\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=BARR\n\
         [BARR]\nStrength=500\nFactory=InfantryType\nOwner=Russians\nTechLevel=1\n\
         [InfantryTypes]\n0=CIVB\n1=ONCE\n\
         [CIVB]\nStrength=100\nCost=100\nOwner=Russians\nPrerequisite=BARR\nTechLevel=1\nCivilian=yes\n\
         [ONCE]\nStrength=100\nCost=100\nOwner=Russians\nPrerequisite=BARR\nTechLevel=1\nBuildLimit=-1\n\
         [Clear]\nBuildable=yes\n",
    ))
    .unwrap();
    let mut vera_bot_slot = seat(&civ_rules, "VeraBot", false, false);
    vera_bot_slot.bot_seat = true;
    let vera_ai_slot = seat(&civ_rules, "VeraAi", false, false);
    let mut civ_sim = launched_under(&civ_rules, &[vera_bot_slot, vera_ai_slot], false);
    crate::sim::arena_fixture::flat_ground(&mut civ_sim, &civ_rules);
    crate::sim::world::intern_rule_type_ids(&mut civ_sim.interner, &civ_rules);
    civ_sim.resolve_type_handles(&civ_rules);
    civ_sim.spawn_object("BARR", "VeraBot", 6, 8, 0, &civ_rules).unwrap();
    civ_sim.spawn_object("BARR", "VeraAi", 16, 8, 0, &civ_rules).unwrap();
    let civ_bot_id = civ_sim.interner.get("VeraBot").unwrap();
    let civ_ai_id = civ_sim.interner.get("VeraAi").unwrap();
    let civb = civ_rules.object("CIVB").unwrap();
    let once = civ_rules.object("ONCE").unwrap();
    assert!(buildable_by_player(
        &civ_sim.substrate.entities,
        &civ_sim.interner,
        &civ_sim.type_tech_levels,
        &civ_sim.production,
        &civ_sim.session,
        &civ_sim.debug_tools,
        &civ_sim.houses,
        &civ_sim.trigger_runtime,
        &civ_sim.ext_modules,
        &civ_rules,
        civ_bot_id,
        civb,
    ), "VERA-seat bot must not hit Brutal VERA's civilian ban");
    assert!(!buildable_by_player(
        &civ_sim.substrate.entities,
        &civ_sim.interner,
        &civ_sim.type_tech_levels,
        &civ_sim.production,
        &civ_sim.session,
        &civ_sim.debug_tools,
        &civ_sim.houses,
        &civ_sim.trigger_runtime,
        &civ_sim.ext_modules,
        &civ_rules,
        civ_ai_id,
        civb,
    ));
    let once_idx = civ_rules
        .type_array_index(once.category, &once.id)
        .unwrap();
    civ_sim
        .houses
        .get_mut(&civ_bot_id)
        .unwrap()
        .set_produced_count_for_test(once.category, once_idx, 1);
    assert!(!buildable_by_player(
        &civ_sim.substrate.entities,
        &civ_sim.interner,
        &civ_sim.type_tech_levels,
        &civ_sim.production,
        &civ_sim.session,
        &civ_sim.debug_tools,
        &civ_sim.houses,
        &civ_sim.trigger_runtime,
        &civ_sim.ext_modules,
        &civ_rules,
        civ_bot_id,
        once,
    ), "non-Ares BuildLimit=-1 reflected in buildable_by_player for bot seats");
}

/// Bot seats' houses on an Ares map deposit into storage as a player's do,
/// and the trainer's computer-income percent leaves their deposits alone.
#[test]
fn bot_seats_keep_the_players_ares_storage_and_trainer_income() {
    use crate::rules::tiberium_type::TiberiumTypeId;
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nAIVirtualPurifiers=0,0,0\n[Countries]\n0=Russians\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=AREFN\n\
         [AREFN]\nStrength=500\nRefinery=yes\nStorage=30\nRefinery.UseStorage=yes\n\
         [Tiberiums]\n0=Riparius\n[Riparius]\nValue=25\n[Clear]\nBuildable=yes\n",
    ))
    .unwrap();
    let mut bot = seat(&rules, "Bot", false, true);
    bot.difficulty = HouseDifficulty::Normal;
    bot.bot_seat = true;
    let mut computer = seat(&rules, "Computer", false, true);
    computer.difficulty = HouseDifficulty::Normal;
    for legacy in [false, true] {
        let mut sim = launched_under(&rules, &[bot.clone(), computer.clone()], legacy);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        for (name, x) in [("Bot", 6), ("Computer", 14)] {
            let refinery = sim.spawn_object("AREFN", name, x, 8, 0, &rules).unwrap();
            let cash = house(&sim, name).economy().credits();
            let available = house(&sim, name).economy().available_money();
            crate::sim::miner::pay_refinery_owner(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.debug_tools,
                &mut sim.houses,
                &rules,
                refinery,
                TiberiumTypeId(0),
                20,
                None,
            );
            // A computer's Ares deposit is cash; a player's goes to storage.
            let to_cash = name == "Computer" || legacy;
            assert_eq!(
                house(&sim, name).economy().credits() - cash,
                if to_cash { 500 } else { 0 },
                "{name} legacy={legacy}"
            );
            assert_eq!(
                house(&sim, name).economy().available_money() - available,
                500,
                "{name} legacy={legacy}"
            );
        }
        sim.set_debug_session_context(crate::sim::cheats::DebugSessionContext::Offline);
        sim.debug_tools
            .set_cheat_flags_for_test(crate::sim::cheats::CheatFlags {
                ai_income_pct: Some(150),
                ..Default::default()
            });
        for (name, scaled) in [("Bot", if legacy { 15 } else { 10 }), ("Computer", 15)] {
            let owner = sim.interner.get(name).unwrap();
            assert_eq!(
                crate::sim::cheats::scaled_ai_deposit_bales(
                    10,
                    owner,
                    &sim.debug_tools,
                    &sim.session,
                    &sim.houses,
                ),
                scaled,
                "{name} legacy={legacy}"
            );
        }
    }
}

/// A match without bot seats plays and hashes the same with or without the
/// rule, so the stock session needs no new identity.
#[test]
fn the_bot_seat_rule_leaves_a_match_without_bots_unchanged() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nMultiplayerAICM=400,0,0\n[Countries]\n0=Russians\n[Russians]\nSide=Nod\n",
    ))
    .unwrap();
    let seats = [
        seat(&rules, "Human", true, false),
        seat(&rules, "Brutal", false, true),
        seat(&rules, "Vera", false, false),
    ];
    let [current, legacy] = [false, true].map(|legacy| {
        let mut sim = launched_under(&rules, &seats, legacy);
        assert!(sim.session.has_stock_rule_policy(), "legacy={legacy}");
        let policy = sim.session.rule_policy();
        super::apply_skirmish_ai_opening_credits(&mut sim.houses, &rules, policy);
        sim
    });
    assert_ne!(current.session.rule_policy(), legacy.session.rule_policy());
    assert_eq!(current.state_hash(), legacy.state_hash());
}

#[test]
fn vera_pays_player_rates_for_ore_gems_slaves_and_storage() {
    use crate::rules::tiberium_type::TiberiumTypeId;
    use crate::sim::house_state::BenchHandicap;
    use crate::sim::miner::{CargoBale, ResourceType};
    use crate::sim::scenario_session::ScenarioGameMode;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nAIVirtualPurifiers=4,2,0\nPurifierBonus=.25\n\
         [Countries]\n0=Russians\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=REF\n1=PUR\n2=SMIN\n3=AREFN\n\
         [InfantryTypes]\n0=SLAV\n\
         [REF]\nStrength=500\nRefinery=yes\n\
         [PUR]\nStrength=500\nOrePurifier=yes\n\
         [SMIN]\nStrength=500\nRefinery=yes\n\
         [AREFN]\nStrength=500\nRefinery=yes\nStorage=30\nRefinery.UseStorage=yes\n\
         [SLAV]\nStrength=100\nStorage=4\n\
         [Tiberiums]\n0=Riparius\n1=Cruentus\n\
         [Riparius]\nValue=25\n\
         [Cruentus]\nValue=50\n\
         [Clear]\nBuildable=yes\n",
    ))
    .unwrap();
    let mut sim = launched(
        &rules,
        &[
            seat(&rules, "Human", true, false),
            seat(&rules, "Brutal", false, false),
        ],
    );
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);

    let human_ref = sim.spawn_object("REF", "Human", 6, 8, 0, &rules).unwrap();
    let brutal_ref = sim.spawn_object("REF", "Brutal", 12, 8, 0, &rules).unwrap();
    let human_smin = sim.spawn_object("SMIN", "Human", 6, 14, 0, &rules).unwrap();
    let brutal_smin = sim
        .spawn_object("SMIN", "Brutal", 12, 14, 0, &rules)
        .unwrap();
    let human_slave = sim
        .spawn_object("SLAV", "Human", 7, 15, 0, &rules)
        .unwrap();
    let brutal_slave = sim
        .spawn_object("SLAV", "Brutal", 13, 15, 0, &rules)
        .unwrap();

    // Retail Ore (slot 0, Value=25) and Gems (slot 1, Value=50) on refineries:
    // Chrono Miner (20 bales) and War Miner (40 bales).
    for (name, refinery, slot, bales, expected) in [
        ("Human", human_ref, 0, 20, 500),
        ("Brutal", brutal_ref, 0, 20, 500),
        ("Human", human_ref, 1, 20, 1000),
        ("Brutal", brutal_ref, 1, 20, 1000),
        ("Brutal", brutal_ref, 0, 40, 1000),
        ("Brutal", brutal_ref, 1, 40, 2000),
    ] {
        let before = house(&sim, name).economy().available_money();
        crate::sim::miner::pay_refinery_owner(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.debug_tools,
            &mut sim.houses,
            &rules,
            refinery,
            TiberiumTypeId(slot),
            bales,
            None,
        );
        assert_eq!(
            house(&sim, name).economy().available_money() - before,
            expected,
            "{name} slot={slot} bales={bales}"
        );
    }

    // Four bales of ore pay 100 and four bales of gems pay 200.
    for (name, slave, master, slot, resource, value, expected) in [
        ("Human", human_slave, human_smin, 0, ResourceType::Ore, 25, 100),
        ("Brutal", brutal_slave, brutal_smin, 0, ResourceType::Ore, 25, 100),
        ("Human", human_slave, human_smin, 1, ResourceType::Gem, 50, 200),
        ("Brutal", brutal_slave, brutal_smin, 1, ResourceType::Gem, 50, 200),
    ] {
        sim.substrate
            .entities
            .get_mut(slave)
            .unwrap()
            .set_slave_for_test(crate::sim::slave_manager::SlaveLink::for_test(
                Some(master),
                vec![
                    CargoBale {
                        tiberium_type: TiberiumTypeId(slot),
                        resource_type: resource,
                        value,
                    };
                    4
                ],
            ));
        let before = house(&sim, name).economy().available_money();
        crate::sim::slave_manager::slave_deposit(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            slave,
            master,
            &rules,
        );
        assert_eq!(
            house(&sim, name).economy().available_money() - before,
            expected,
            "slave {name} slot={slot}"
        );
    }

    // A real Ore Purifier adds 25% to the deposit.
    sim.spawn_object("PUR", "Brutal", 12, 20, 0, &rules).unwrap();
    let brutal_id = sim.interner.get("Brutal").unwrap();
    assert_eq!(
        crate::sim::miner::miner_system::effective_purifier_count(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &rules,
            brutal_id,
        ),
        1
    );
    let before = house(&sim, "Brutal").economy().available_money();
    crate::sim::miner::pay_refinery_owner(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.debug_tools,
        &mut sim.houses,
        &rules,
        brutal_ref,
        TiberiumTypeId(1),
        20,
        None,
    );
    assert_eq!(house(&sim, "Brutal").economy().available_money() - before, 1250);

    // Campaign disables AI virtual purifiers (only the 1 real PUR remains).
    let campaign = ScenarioGameMode::from_game_mode(0);
    let skirmish_policy = sim.session.rule_policy();
    sim.install_session_admission(campaign, None, campaign.stock_rule_policy(None));
    assert_eq!(
        crate::sim::miner::miner_system::effective_purifier_count(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &rules,
            brutal_id,
        ),
        1
    );

    // Recorded commander games between the two economy changes paid
    // for one virtual purifier in addition to the real one.
    sim.install_session_admission(
        ScenarioGameMode::Skirmish,
        None,
        skirmish_policy.with_vera_player_harvest(false),
    );
    assert!(sim.session.has_stock_rule_policy());
    assert_eq!(
        crate::sim::miner::miner_system::effective_purifier_count(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &rules,
            brutal_id,
        ),
        2
    );

    // Legacy replays (without vera_commander_player_rules) keep retail AIVirtualPurifiers (4 + 1 real = 5).
    sim.install_session_admission(
        ScenarioGameMode::from_game_mode(5),
        None,
        skirmish_policy
            .with_vera_player_harvest(false)
            .with_vera_commander_player_rules(false),
    );
    assert_eq!(
        crate::sim::miner::miner_system::effective_purifier_count(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &rules,
            brutal_id,
        ),
        5
    );

    // Restore current skirmish policy and verify Ares Refinery.UseStorage + BenchHandicap::income_cut.
    sim.install_session_admission(ScenarioGameMode::from_game_mode(5), None, skirmish_policy);
    {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let ares_rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nAIVirtualPurifiers=4,2,0\nPurifierBonus=.25\n\
             [Countries]\n0=Russians\n[Russians]\nSide=Nod\n\
             [BuildingTypes]\n0=AREFN\n\
             [AREFN]\nStrength=500\nRefinery=yes\nStorage=30\nRefinery.UseStorage=yes\n\
             [Tiberiums]\n0=Riparius\n[Riparius]\nValue=25\n[Clear]\nBuildable=yes\n",
        ))
        .unwrap();
        let mut ares_sim = launched(
            &ares_rules,
            &[
                seat(&ares_rules, "Human", true, false),
                seat(&ares_rules, "Brutal", false, false),
            ],
        );
        crate::sim::arena_fixture::flat_ground(&mut ares_sim, &ares_rules);
        let human_arefn = ares_sim
            .spawn_object("AREFN", "Human", 6, 8, 0, &ares_rules)
            .unwrap();
        let brutal_arefn = ares_sim
            .spawn_object("AREFN", "Brutal", 14, 8, 0, &ares_rules)
            .unwrap();
        for (name, refinery, expected_cash, expected_avail) in [
            ("Human", human_arefn, 0, 500),
            ("Brutal", brutal_arefn, 0, 500),
        ] {
            let cash_before = house(&ares_sim, name).economy().credits();
            let avail_before = house(&ares_sim, name).economy().available_money();
            crate::sim::miner::pay_refinery_owner(
                &ares_sim.substrate.entities,
                &ares_sim.interner,
                &ares_sim.session,
                &ares_sim.debug_tools,
                &mut ares_sim.houses,
                &ares_rules,
                refinery,
                TiberiumTypeId(0),
                20,
                None,
            );
            assert_eq!(
                house(&ares_sim, name).economy().credits() - cash_before,
                expected_cash,
                "ares {name} cash"
            );
            assert_eq!(
                house(&ares_sim, name).economy().available_money() - avail_before,
                expected_avail,
                "ares {name} available"
            );
        }
    }

    // The benchmark income cut still applies to the base deposit.
    let mut cut_sim = launched(&rules, &[seat(&rules, "Brutal", false, false)]);
    crate::sim::arena_fixture::flat_ground(&mut cut_sim, &rules);
    let cut_owner = cut_sim.interner.get("Brutal").unwrap();
    cut_sim.houses.get_mut(&cut_owner).unwrap().set_bench_handicap(
        BenchHandicap {
            income_cut: 10,
            ..Default::default()
        },
        &rules,
        0,
        0,
    );
    let cut_ref = cut_sim
        .spawn_object("REF", "Brutal", 8, 8, 0, &rules)
        .unwrap();
    let before = house(&cut_sim, "Brutal").economy().available_money();
    crate::sim::miner::pay_refinery_owner(
        &cut_sim.substrate.entities,
        &cut_sim.interner,
        &cut_sim.session,
        &cut_sim.debug_tools,
        &mut cut_sim.houses,
        &rules,
        cut_ref,
        TiberiumTypeId(0),
        20,
        None,
    );
    // The native x87 calculation truncates the discounted 500 to 449.
    assert_eq!(
        house(&cut_sim, "Brutal").economy().available_money() - before,
        449
    );

    // RA2 uses the same player income.
    let mut ra2_rules = rules.clone();
    ra2_rules.set_ra2_for_test(true);
    let mut ra2_sim = launched(&ra2_rules, &[seat(&ra2_rules, "Brutal", false, false)]);
    crate::sim::arena_fixture::flat_ground(&mut ra2_sim, &ra2_rules);
    let ra2_ref = ra2_sim
        .spawn_object("REF", "Brutal", 8, 8, 0, &ra2_rules)
        .unwrap();
    let before = house(&ra2_sim, "Brutal").economy().available_money();
    crate::sim::miner::pay_refinery_owner(
        &ra2_sim.substrate.entities,
        &ra2_sim.interner,
        &ra2_sim.session,
        &ra2_sim.debug_tools,
        &mut ra2_sim.houses,
        &ra2_rules,
        ra2_ref,
        TiberiumTypeId(0),
        20,
        None,
    );
    assert_eq!(
        house(&ra2_sim, "Brutal").economy().available_money() - before,
        500
    );

    // A historical VERA seat under VeraAI=no gets the original four virtual purifiers.
    let no_vera_rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nVeraAI=no\nAIVirtualPurifiers=4,2,0\nPurifierBonus=.25\n\
         [Countries]\n0=Russians\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=REF\n[REF]\nStrength=500\nRefinery=yes\n\
         [Tiberiums]\n0=Riparius\n[Riparius]\nValue=25\n[Clear]\nBuildable=yes\n",
    ))
    .unwrap();
    let mut no_vera_sim = launched(
        &no_vera_rules,
        &[seat(&no_vera_rules, "Brutal", false, false)],
    );
    crate::sim::arena_fixture::flat_ground(&mut no_vera_sim, &no_vera_rules);
    let no_vera_ref = no_vera_sim
        .spawn_object("REF", "Brutal", 8, 8, 0, &no_vera_rules)
        .unwrap();
    let before = house(&no_vera_sim, "Brutal").economy().available_money();
    crate::sim::miner::pay_refinery_owner(
        &no_vera_sim.substrate.entities,
        &no_vera_sim.interner,
        &no_vera_sim.session,
        &no_vera_sim.debug_tools,
        &mut no_vera_sim.houses,
        &no_vera_rules,
        no_vera_ref,
        TiberiumTypeId(0),
        20,
        None,
    );
    assert_eq!(
        house(&no_vera_sim, "Brutal").economy().available_money() - before,
        1000
    );
}

#[test]
fn skirmish_opponents_use_the_selected_controller_even_with_legacy_rules() {
    for enabled in ["yes", "no"] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[Countries]\n0=Russians\n[Russians]\nSide=Nod\n[General]\nVeraAI={enabled}\n"
        )))
        .unwrap();
        use crate::skirmish_launch::{AiDifficulty, battle_session};
        let country = LaunchCountry::from_country_index(0);
        let mut session = battle_session(
            "test.map",
            &[
                (country, AiDifficulty::Hard),
                (country, AiDifficulty::Vera),
                (country, AiDifficulty::Normal),
                (country, AiDifficulty::Easy),
            ],
        );
        let sim = launched(&rules, &super::normalized_launch_slots(&session));
        let brutal = house(&sim, "Computer1");
        let adaptive = house(&sim, "Computer2");
        session.opponents[1].difficulty = AiDifficulty::Hard;
        let classic = launched(&rules, &super::normalized_launch_slots(&session));
        assert_ne!(sim.state_hash(), classic.state_hash());
        for (opponent, difficulty) in [
            (brutal, HouseDifficulty::Hard),
            (house(&sim, "Computer3"), HouseDifficulty::Normal),
            (house(&sim, "Computer4"), HouseDifficulty::Easy),
        ] {
            assert_eq!(opponent.difficulty(), difficulty);
            assert_eq!(opponent.ai_profile(), AiProfile::Original);
            assert!(!opponent.plays_commander());
        }
        assert_eq!(adaptive.difficulty(), HouseDifficulty::Hard);
        assert_eq!(adaptive.ai_profile(), AiProfile::Adaptive);
        assert!(adaptive.plays_commander());
        let tuning = adaptive.ai_rules(&rules).vera_brain_tuning().unwrap();
        assert!(tuning.next_gen);
        assert_eq!(tuning.rally_distance, 10);
    }
}
