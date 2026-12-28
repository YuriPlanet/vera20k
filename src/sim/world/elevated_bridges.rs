//! Publish explicit spans independently of ground overlays. Resolve occupants
//! and incoming reservations against the lost deck's height.
use super::{FrameEffects, Simulation, UninitContext};
use crate::map::bridge_spans::{Point, Section, SpanId};
use crate::rules::ruleset::RuleSet;
use crate::sim::bridge_state::BridgeDamageEvent;
use crate::sim::combat::TargetKind;
use crate::sim::movement::locomotor::MovementLayer;
use crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;

enum Change {
    Hit(Section, bool),
    Cut(bool),
    Restore,
}

fn apply(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: SpanId,
    change: Change,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(terrain) = sim.map.resolved_terrain.as_mut() else {
        return false;
    };
    let Some(spans) = terrain.bridge_spans() else {
        return false;
    };
    let Some(span) = spans.span(id) else {
        return false;
    };
    let rows: Vec<_> = match change {
        Change::Hit(s, _) if spans.frame(s).is_some() => vec![s],
        Change::Hit(..) => return false,
        Change::Cut(far) => (0..=span.last().min(3))
            .map(|i| Section {
                span: id,
                ordinal: if far { span.last() - i } else { i },
            })
            .filter(|&s| spans.standing(s))
            .collect(),
        Change::Restore => spans
            .changes()
            .keys()
            .filter(|s| s.span == id)
            .copied()
            .collect(),
    };
    if rows.is_empty() {
        return false;
    }
    let points: Vec<_> = rows
        .iter()
        .flat_map(|row| span.lanes(row.ordinal).map(|(_, point)| point))
        .collect();
    // Cell targets aim at the highest standing deck. A hit or a hut charge
    // can remove several lanes, some still covered by an upper span.
    let mut aimed_cells = Vec::new();
    if !matches!(change, Change::Restore) {
        aimed_cells.extend(points.iter().copied().filter(|&p| {
            spans
                .decks(p)
                .next_back()
                .is_some_and(|d| d.section.span == id)
        }));
    }
    let collapsed = match change {
        Change::Hit(s, force) => terrain.damage_span_section(s, force),
        Change::Cut(_) => {
            for section in rows {
                terrain.damage_span_section(section, true);
            }
            true
        }
        Change::Restore => {
            terrain.repair_span(id);
            false
        }
    };
    let connectivity = collapsed || matches!(change, Change::Restore);
    if let Some(bridges) = sim.map.bridge_state.as_mut() {
        bridges.publish_spans(terrain);
    }
    sim.dirty_cells.mark_radar(points.iter().copied());
    for &p in &points {
        sim.dirty_cells.mark_tactical(p);
    }
    if !connectivity {
        return false;
    }
    sim.map.real_cell_bridge_flags_0x1180 = terrain.capture_real_cell_bridge_flags_0x1180();
    sim.navigation_requests.bridge_changed();
    let _ = sim.rebuild_dynamic_navigation(rules);
    // Repairs publish connectivity too, but never raise BridgeDestroyed.
    if !collapsed {
        return true;
    }
    for &(x, y) in &points {
        // A single native content list may contain units at several heights.
        // Capture IDs before DropAsBomb re-links their cells.
        let victims: Vec<_> = sim
            .substrate
            .occupancy
            .get(x, y)
            .into_iter()
            .flat_map(|c| c.iter_layer(MovementLayer::Bridge))
            .map(|o| o.entity_id)
            .filter(|&id| {
                sim.substrate.entities.get(id).is_some_and(|e| {
                    e.position.z() == span.level as u8
                        && (e.position.rx(), e.position.ry()) == (x, y)
                })
            })
            .collect();
        for victim in victims {
            sim.drop_as_bomb(victim, UninitContext::new(rules).with_effects(effects));
        }
        if let Some(t) = sim.map.resolved_terrain.as_ref() {
            let cell = t.native_cell_identity((x as i16, y as i16));
            sim.dispatch_bridge_cell_tag_event(
                cell,
                rules,
                Some(rules.overlay_registry()),
                effects,
            );
        }
    }
    // A hut can remove several rows together. Finish relinking centered
    // occupants before checking heads that enter from neighboring cells.
    for point in points {
        super::bridge_orchestrator::moving_collapse::apply_elevated(
            sim, rules, point, span.level, effects,
        );
    }
    for (x, y) in aimed_cells {
        sim.stop_all_targeting_target(TargetKind::Cell(x, y), rules, effects);
    }
    true
}

/// Some(false) is terminal: even a completely intact or missing bound
/// bridge must not accidentally select its neighbour through a 5x5 scan.
pub(super) fn hut(
    sim: &mut Simulation,
    rules: &RuleSet,
    point: Point,
    repair: bool,
    effects: &mut FrameEffects<'_>,
) -> Option<bool> {
    let binding = sim
        .map
        .resolved_terrain
        .as_ref()?
        .bridge_spans()?
        .hut(point)?;
    Some(apply(
        sim,
        rules,
        binding.span,
        if repair {
            Change::Restore
        } else {
            Change::Cut(binding.far)
        },
        effects,
    ))
}

pub(super) fn hit(
    sim: &mut Simulation,
    rules: &RuleSet,
    point: Point,
    event: Option<(&BridgeDamageEvent, i32)>,
    effects: &mut FrameEffects<'_>,
) -> Option<bool> {
    let spans = sim.map.resolved_terrain.as_ref()?.bridge_spans()?;
    if spans.column(point).is_empty() {
        return None;
    }
    let deck = spans.decks(point).rev().find(|deck| {
        event.is_none_or(|(e, _)| {
            let z = i32::from(deck.level) * GROUND_LEVEL_HEIGHT_LEPTONS;
            e.impact_z_leptons > z - 208 && e.impact_z_leptons <= z + 104
        })
    });
    let Some(deck) = deck else { return Some(false) };
    let mut force = false;
    if let Some((e, strength)) = event {
        force = e.is_ion_cannon;
        if !force && sim.scenario_rng.next_range_i32_inclusive(1, strength) >= e.damage {
            return Some(false);
        }
    }
    Some(apply(
        sim,
        rules,
        deck.section.span,
        Change::Hit(deck.section, force),
        effects,
    ))
}
