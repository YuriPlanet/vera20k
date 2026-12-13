//! Fix Original Gameplay Bugs: a Night Hawk that lifts off outside the
//! playfield ([`RuleSet::jumpjet_flight_enters_playfield`]), through the real
//! Battle load and production frames (skipped without a retail install).
//!
//! On XMP03T4 the high ground at (79,153) is outside the playfield, so the
//! Night Hawk's Unlimbo stores `+0x3D5` clear (`0x006F6CFE`). It flies north
//! to (80,128) past a Flak Cannon; with the switch off it is never a
//! candidate until it lands (`0x006F7DF1`), as in gamemd. No native execution
//! backs the shot counts; they check the switch's effect.
//!
//! [`RuleSet::jumpjet_flight_enters_playfield`]: crate::rules::ruleset::RuleSet::jumpjet_flight_enters_playfield

use crate::headless_scenario::{SIM_TICK_MS, battle_session, load_with_launch};
use crate::rules::personal_rules::PersonalRules;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::scenario_bootstrap::MatchLaunchDescriptor;
use crate::sim::world::{FrameEffects, TickLane};
use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

const MAP: &str = "XMP03T4.MAP";
const LIFT_OFF: (u16, u16) = (79, 153);
const GOAL: (u16, u16) = (80, 128);

/// What one flight saw: the Flak Cannon's shots while the Night Hawk was in
/// the air, and whether its `+0x3D5` was set before it landed.
struct Flight {
    shots_in_flight: usize,
    member_in_flight: bool,
    landed: bool,
}

fn fly_past_flak(fix: bool) -> Option<Flight> {
    let (root, _) = crate::rules::retail_ini_fixture::retail_assets()?;
    let mut launch = MatchLaunchDescriptor::from_resolved(battle_session(
        MAP,
        &[(LaunchCountry::Russia, AiDifficulty::Hard)],
    ))
    .unwrap();
    if fix {
        let mut rules = PersonalRules::default();
        rules.set_fix_original_bugs(true);
        launch.set_personal_rules(rules);
    }
    let mut scenario = load_with_launch(&root, MAP, 7, launch).unwrap();
    assert_eq!(
        scenario
            .runtime
            .resources
            .rules
            .jumpjet_flight_enters_playfield(),
        fix
    );
    let step = |scenario: &mut crate::headless_scenario::HeadlessScenario,
                commands: &[CommandEnvelope]| {
        scenario
            .runtime
            .advance_frame(
                commands,
                SIM_TICK_MS,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap()
    };
    for _ in 0..150 {
        step(&mut scenario, &[]);
    }
    let rules = scenario.runtime.resources.rules.clone();
    let sim = &mut scenario.runtime.simulation;
    // A Flak Cannon on the plateau the flight crosses, with power.
    let mut flak = None;
    'flak: for radius in 0..4i32 {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                flak = sim.spawn_object_with_map_overlays(
                    "NAFLAK",
                    "Computer1",
                    (79 + dx) as u16,
                    (128 + dy) as u16,
                    0,
                    &rules,
                );
                if flak.is_some() {
                    break 'flak;
                }
            }
        }
    }
    let flak = flak.expect("a Flak Cannon by (79,128)");
    let mut plants = 0;
    'power: for y in (100..170u16).step_by(3) {
        for x in (40..120u16).step_by(3) {
            if sim
                .spawn_object("NAPOWR", "Computer1", x, y, 0, &rules)
                .is_some()
            {
                plants += 1;
                if plants == 3 {
                    break 'power;
                }
            }
        }
    }
    assert_eq!(plants, 3);
    let hawk = sim
        .spawn_object_at_height("SHAD", "Player", LIFT_OFF.0, LIFT_OFF.1, 0, 0, &rules)
        .expect("a Night Hawk on the high ground");
    sim.resolve_type_handles(&rules);
    let outside = !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
        (i32::from(LIFT_OFF.0), i32::from(LIFT_OFF.1)),
        sim.playfield_bounds(),
        sim.test_parts().map.resolved_terrain.as_ref(),
    );
    assert!(outside, "the lift-off cell lies outside the playfield");
    assert!(
        !sim.test_parts()
            .substrate
            .entities
            .hot_of(hawk)
            .unwrap()
            .status()
            .in_playfield(),
        "Unlimbo stores the cell's membership (0x006F6CFE)"
    );
    let player = sim.test_parts_mut().interner.intern("Player");
    let order = [CommandEnvelope::new(
        player,
        sim.test_parts().session.tick() + 1,
        Command::Move {
            entity_id: hawk,
            target_rx: GOAL.0,
            target_ry: GOAL.1,
        },
    )];
    let mut flight = Flight {
        shots_in_flight: 0,
        member_in_flight: false,
        landed: false,
    };
    let mut airborne = false;
    for frame in 0..600 {
        let output = step(&mut scenario, if frame == 0 { &order } else { &[] });
        let shots = output
            .fire_events
            .iter()
            .filter(|shot| shot.attacker_id == flak)
            .count();
        let sim = scenario.runtime.simulation.test_parts();
        let Some((entity, hot)) = sim
            .substrate
            .entities
            .get_with_hot(hawk)
            .filter(|(_, hot)| hot.is_alive())
        else {
            // Shot down: it was in the air.
            flight.shots_in_flight += shots;
            break;
        };
        let height = crate::sim::movement::air_movement::current_fly_height(
            entity,
            hot.status().on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        );
        if height > 0 {
            airborne = true;
            flight.shots_in_flight += shots;
            flight.member_in_flight |= hot.status().in_playfield();
        } else if airborne {
            flight.landed = true;
            break;
        }
    }
    eprintln!(
        "fix={fix} shots_in_flight={} member_in_flight={} landed={}",
        flight.shots_in_flight, flight.member_in_flight, flight.landed
    );
    Some(flight)
}

#[test]
fn a_night_hawk_lifting_off_outside_the_playfield_is_untargetable_until_it_lands() {
    let Some(flight) = fly_past_flak(false) else {
        return;
    };
    assert!(flight.landed, "the Night Hawk landed at its goal");
    assert!(!flight.member_in_flight);
    assert_eq!(
        flight.shots_in_flight, 0,
        "with the switch off the Flak Cannon never fires at it in flight"
    );
}

#[test]
fn fix_original_bugs_targets_a_night_hawk_that_flew_into_the_playfield() {
    let Some(flight) = fly_past_flak(true) else {
        return;
    };
    assert!(
        flight.member_in_flight,
        "its flight into the playfield sets +0x3D5"
    );
    assert!(
        flight.shots_in_flight > 0,
        "with the switch on the Flak Cannon fires at it in flight"
    );
}
