//! Game Options' Dropships box on a stock map that asks for no loadout,
//! through the real Battle load and production frames (skipped without a
//! retail install): the player's ten units land beside their base, and with
//! the box off the match starts at once.

use crate::headless_scenario::{HeadlessScenario, SIM_TICK_MS, battle_session, load_with_launch};
use crate::rules::object_type::ObjectCategory;
use crate::rules::personal_rules::PersonalRules;
use crate::sim::dropship_loadout::LoadoutType;
use crate::sim::intern::InternedId;
use crate::sim::scenario_bootstrap::MatchLaunchDescriptor;
use crate::sim::world::{FrameEffects, TickLane};
use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

const MAP: &str = "XMP03T4.MAP";
/// Two dropships of five.
const UNITS: usize = 10;

fn start(dropships: bool) -> Option<HeadlessScenario> {
    let (root, _) = crate::rules::retail_ini_fixture::retail_assets()?;
    let mut launch = MatchLaunchDescriptor::from_resolved(battle_session(
        MAP,
        &[(LaunchCountry::Russia, AiDifficulty::Hard)],
    ))
    .unwrap();
    let mut rules = PersonalRules::default();
    rules.set_dropship_loadout(dropships);
    launch.set_personal_rules(rules);
    Some(load_with_launch(&root, MAP, 7, launch).unwrap())
}

fn step(scenario: &mut HeadlessScenario) {
    scenario
        .runtime
        .advance_frame(
            &[],
            SIM_TICK_MS,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
}

/// The cells of `owner`'s GIs on the map, not those still aboard a dropship.
fn gis(scenario: &HeadlessScenario, owner: InternedId) -> Vec<(u16, u16)> {
    let sim = scenario.runtime.simulation.test_parts();
    sim.substrate
        .entities
        .values()
        .filter(|entity| {
            entity.owner() == owner
                && sim.interner.resolve(entity.type_ref()) == "E1"
                && !sim.substrate.entities.in_limbo(entity.stable_id())
        })
        .map(|entity| (entity.position.rx(), entity.position.ry()))
        .collect()
}

#[test]
fn the_dropships_box_lands_ten_bought_units_beside_the_base() {
    let Some(mut scenario) = start(true) else {
        return;
    };
    let rules = scenario.runtime.resources.rules.clone();
    let player = scenario
        .runtime
        .simulation
        .test_parts_mut()
        .interner
        .intern("Player");
    assert!(
        scenario
            .runtime
            .simulation
            .dropship_phase_pending_or_active()
    );
    step(&mut scenario);
    let sim = &mut scenario.runtime.simulation;
    assert!(sim.dropship_phase_active());
    assert_eq!(
        sim.dropship_players(),
        [player],
        "the computer buys no units"
    );
    let gi = LoadoutType {
        category: ObjectCategory::Infantry,
        id: "E1".to_owned(),
    };
    assert!(sim.dropship_candidates(&rules, player).contains(&gi));
    let money = |sim: &crate::sim::world::Simulation| {
        crate::sim::credit_income::available_money(sim.test_parts().houses, player)
    };
    let before = money(sim);
    sim.commit_dropship_loadout(player, &vec![gi.clone(); UNITS], &rules);
    assert_eq!(
        before - money(sim),
        gi.cost(&rules) * UNITS as i32,
        "the player pays for their own units"
    );
    let own = gis(&scenario, player).len();
    let base = scenario
        .runtime
        .simulation
        .test_parts()
        .houses
        .get(&player)
        .unwrap()
        .base_center()
        .expect("the player's base");
    for _ in 0..3000 {
        step(&mut scenario);
        if gis(&scenario, player).len() >= own + UNITS {
            break;
        }
    }
    assert!(
        !scenario
            .runtime
            .simulation
            .dropship_phase_pending_or_active()
    );
    let landed = gis(&scenario, player);
    assert_eq!(landed.len(), own + UNITS, "every unit bought arrived");
    for (x, y) in landed {
        let away = (i32::from(x) - i32::from(base.0))
            .abs()
            .max((i32::from(y) - i32::from(base.1)).abs());
        assert!(
            away <= 20,
            "({x},{y}) is {away} cells from the base {base:?}"
        );
    }
}

#[test]
fn without_the_dropships_box_a_stock_map_starts_at_once() {
    let Some(mut scenario) = start(false) else {
        return;
    };
    assert!(
        !scenario
            .runtime
            .simulation
            .dropship_phase_pending_or_active()
    );
    step(&mut scenario);
    assert!(!scenario.runtime.simulation.dropship_phase_active());
}
