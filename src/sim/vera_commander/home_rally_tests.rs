//! `HomeRally=` in a whole think of the commander over a game: where its
//! army waits for the next attack.

use super::{CommanderState, Dice, model, think};
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::{AiProfile, BrainTuning};
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
use crate::sim::house_state::HouseDifficulty;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

/// A yard, a war factory, a refinery and a power plant; a Rhino and
/// riflemen.
const RULES: &str = "[AI]\nBuildConst=NACNST\nBuildRefinery=NAREFN\nBuildWeapons=NAWEAP\n\
     [Countries]\n0=Americans\n1=Russians\n\
     [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
     [Warheads]\n0=AP\n\
     [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
     [Cannon]\nDamage=60\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
     [Pistol]\nDamage=15\nROF=20\nRange=4\nWarhead=AP\nProjectile=SHELL\n\
     [SHELL]\nAG=yes\n\
     [InfantryTypes]\n0=E1\n\
     [E1]\nStrength=125\nCost=100\nSpeed=4\nSight=5\nPrimary=Pistol\n\
     Owner=Americans,Russians\nTechLevel=1\n\
     Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
     [VehicleTypes]\n0=HTNK\n\
     [HTNK]\nStrength=400\nArmor=heavy\nCost=900\nSpeed=5\nSight=6\nCrusher=yes\nTurret=yes\n\
     Primary=Cannon\nOwner=Americans,Russians\nPrerequisite=NAWEAP\nTechLevel=1\n\
     Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
     [BuildingTypes]\n0=NACNST\n1=NAREFN\n2=NAWEAP\n3=NAPOWR\n\
     [NACNST]\nStrength=1000\nCost=2500\nOwner=Americans,Russians\nConstructionYard=yes\n\
     Factory=BuildingType\nTechLevel=1\n\
     [NAREFN]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\n\
     Refinery=yes\nTechLevel=1\n\
     [NAWEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\n\
     Factory=UnitType\nTechLevel=1\n\
     [NAPOWR]\nStrength=750\nCost=800\nOwner=Americans,Russians\nTechLevel=1\n";

fn rules() -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &clear_ground_ini(RULES),
        &crate::rules::ini_parser::IniFile::from_str(
            "[NACNST]\nFoundation=3x3\n[NAREFN]\nFoundation=3x3\n[NAWEAP]\nFoundation=3x3\n\
             [NAPOWR]\nFoundation=2x2\n",
        ),
    )
    .unwrap()
}

/// The middle of the Russians' base.
const HOME: (u16, u16) = (14, 20);

/// The arena: the Russians, a Hard computer with 10,000 credits, base round
/// [`HOME`]; the Americans' base 50 cells east, with riflemen in it.
fn arena(rules: &RuleSet) -> (Simulation, InternedId) {
    let mut sim = rival_arena_with_size(rules, 23, 80);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.set_input_delay_ticks(0);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    let americans = sim.interner().get("Americans");
    sim.session_mut_for_test()
        .set_current_house_for_test(americans);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
        house.set_base_center_for_test(Some(HOME));
        house.economy_mut_for_test().set_credits_for_test(10_000);
        crate::sim::commander_bridge::fixtures::forbid_naval(house);
    }
    for (name, x, y) in [
        ("NACNST", 13, 19),
        ("NAWEAP", 8, 24),
        ("NAREFN", 8, 14),
        ("NAPOWR", 18, 18),
    ] {
        sim.spawn_object(name, "Russians", x, y, 0, rules).unwrap();
    }
    for (name, x, y) in [("NACNST", 63, 19), ("NAPOWR", 60, 24)] {
        sim.spawn_object(name, "Americans", x, y, 0, rules).unwrap();
    }
    for i in 0..12 {
        sim.spawn_object("E1", "Americans", 58 + i % 4, 14 + i / 4, 0, rules)
            .unwrap();
    }
    (sim, owner)
}

/// Plain values with nothing that sends units away (no scouts, no hunts),
/// and `HomeRally=` as given.
fn tuning(home_rally: bool) -> BrainTuning {
    BrainTuning {
        keep_scouting: false,
        search_map: false,
        hunt_exposed: false,
        home_rally,
        ..BrainTuning::default()
    }
}

/// One think with `tuning` from `state`.
fn think_into(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    tuning: &BrainTuning,
    state: &mut CommanderState,
) {
    let profiles = model::Profiles::new(sim.interner(), rules);
    think(
        sim,
        rules,
        &profiles,
        tuning,
        owner,
        state,
        Dice::new(1),
        true,
    );
}

/// The army waits at the edge of its base (`HomeRally=`): three cells past
/// its front building, the power plant 4 cells out toward the enemy;
/// without the key six past it.
#[test]
fn the_army_waits_at_the_edge_of_its_base() {
    let rules = rules();
    for (on, distance) in [(true, 6..=8), (false, 9..=11)] {
        let (mut sim, owner) = arena(&rules);
        for i in 0..3 {
            sim.spawn_object("E1", "Russians", 16 + i, 24, 0, &rules)
                .unwrap();
        }
        let mut state = CommanderState::default();
        let tuning = BrainTuning {
            rally_distance: 4,
            ..tuning(on)
        };
        think_into(&sim, &rules, owner, &tuning, &mut state);
        let away = model::isqrt(model::distance_sq(state.army.rally, HOME));
        assert!(
            distance.contains(&away),
            "on: {on}, rally {:?} {away} cells out",
            state.army.rally
        );
    }
}
