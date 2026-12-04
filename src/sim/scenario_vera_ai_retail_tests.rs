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
        original_ai,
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
fn computer_seats_play_vera_ai_unless_seated_as_original() {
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

/// `[General] VeraAI=no`, which the Original AI switch writes, keeps every
/// computer house on Original AI; without the key it plays VERA AI.
#[test]
fn vera_ai_no_keeps_every_computer_on_original_ai() {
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
fn only_brutal_vera_computer_seats_play_the_commander() {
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
