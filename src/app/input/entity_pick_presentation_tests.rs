// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Presentation integration test for `app::input::entity_pick`: verifies that
//! locked tactical hover never repicks health bars against `PresentationFrame`
//! and `presentation::ui_overlays`.

use crate::app::input::entity_pick::{hover_object_at_point, tactical_hover_object_at_point};
use crate::app::presentation::frame::PresentationFrame;
use crate::app::presentation::ui_overlays::{health_bar_drawable, health_hover_target};
use crate::render::locomotor_visual::{HighTerrainLift, screen_position};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;

#[test]
fn locked_tactical_hover_cannot_repick_health_bars() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=VISIBLE\n[VISIBLE]\nStrength=100\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    sim.resolve_type_handles(&rules);
    let first = sim
        .spawn_object("VISIBLE", "Player", 10, 10, 0, &rules)
        .unwrap();
    let second = sim
        .spawn_object("VISIBLE", "Player", 20, 20, 0, &rules)
        .unwrap();
    // The frame's records answer for its local player.
    let player = sim.interner().get("Player");
    sim.session_mut_for_test()
        .set_current_house_for_test(player);
    let frame = |sim: &Simulation| PresentationFrame::of_test(sim, &rules);
    let point = |sim: &Simulation, id| {
        screen_position(sim.entities().get(id).unwrap(), HighTerrainLift::Native)
    };
    let pick = |sim: &Simulation, id| {
        let (x, y) = point(sim, id);
        let f = frame(sim);
        tactical_hover_object_at_point(
            sim,
            Some(f.display_members(sim).pick_spans()),
            x,
            y,
            "Player",
            true,
            sim.session().input_locked(),
        )
    };
    assert_eq!(health_hover_target(pick(&sim, first)), Some(first));
    sim.session_mut_for_test().set_input_locked_for_test(true);
    assert_eq!(pick(&sim, first), None);
    assert_eq!(
        pick(&sim, second),
        None,
        "hidden pointer cannot acquire another object"
    );
    assert!(!health_bar_drawable(
        &sim,
        frame(&sim).object(second).unwrap(),
        health_hover_target(pick(&sim, second)),
        Some("Player"),
        rules.ares(),
    ));
    sim.entity_mut_for_test(first)
        .unwrap()
        .seldom
        .selection
        .set_selected_for_test(true);
    assert!(
        health_bar_drawable(
            &sim,
            frame(&sim).object(first).unwrap(),
            health_hover_target(pick(&sim, first)),
            Some("Player"),
            rules.ares(),
        ),
        "the lock removes hover, not selected health bars"
    );
    let (x, y) = point(&sim, second);
    assert_eq!(
        health_hover_target(hover_object_at_point(&sim, x, y, "Player", true)),
        Some(second),
        "non-input geometric picking remains available",
    );
    sim.session_mut_for_test().set_input_locked_for_test(false);
    assert_eq!(
        health_hover_target(pick(&sim, second)),
        Some(second),
        "unlock uses the current point"
    );
}
