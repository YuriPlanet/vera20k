//! Local Alt+wheel targeting of authored high bridges. Resolve only on a
//! wheel notch, then retain the exact cell and height until the release.
//! A collapse must never turn that release into an order on another deck.
use crate::app::input::camera::screen_point_to_world;
use crate::app::input::cursor::CursorTargets;
use crate::app::input::entity_pick::HoverObject;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_tick::{tactical_cells, world_point_to_cell};
use crate::app::match_runtime::tactical_queries::{
    CellVisibilityState, cell_visibility_for_local_owner,
};
use crate::app::types::{HoverTargetKind, OrderMode};
use crate::map::bridge_spans::{BridgeSpans, Point};
use crate::map::terrain::{tactical_cell_at_level, tactical_deck_hit};
use crate::rules::ruleset::RuleSet;
use crate::sim::world::{CellActionQuery, MoveAction, Simulation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BridgeTarget {
    pub cell: Point,
    pub level: i16,
}

#[derive(Clone, Copy)]
pub(in crate::app::input) struct BridgePicker {
    anchor: BridgeTarget,
    choice: Option<BridgeTarget>,
    remainder: f32,
}

impl BridgePicker {
    fn contains(self, point: (f32, f32)) -> bool {
        tactical_cell_at_level(point, self.anchor.level) == Some(self.anchor.cell)
            && self.choice.is_none_or(|target| {
                target.cell == self.anchor.cell
                    || tactical_cell_at_level(point, target.level) == Some(target.cell)
            })
    }
}

/// A vehicle can obscure another deck. Buildings (including repair huts),
/// radar contacts and terrain objects always keep their own click.
pub(super) fn allows_hover(hover: Option<HoverObject>) -> bool {
    match hover {
        None => true,
        Some(HoverObject::Techno(t)) => matches!(
            t.kind,
            HoverTargetKind::FriendlyUnit | HoverTargetKind::EnemyUnit
        ),
        _ => false,
    }
}

fn visible(sim: &Simulation, full: bool, cell: Point) -> bool {
    sim.clamped_click_cell(cell) == cell
        && cell_visibility_for_local_owner(
            sim.session().current_house(),
            Some(sim.fog()),
            cell.0,
            cell.1,
            full,
            sim.resolved_terrain(),
        ) == CellVisibilityState::Visible
}

impl BridgeTarget {
    pub(in crate::app::input) fn direct(
        sim: &Simulation,
        cell: Point,
        point: (f32, f32),
    ) -> Option<Self> {
        let spans = sim.resolved_terrain()?.bridge_spans()?;
        let (deck, _) = tactical_deck_hit(spans, cell, point)?;
        Some(Self {
            cell,
            level: deck.level,
        })
    }

    pub(in crate::app::input) fn move_level(
        self,
        sim: &Simulation,
        rules: &RuleSet,
        id: u64,
        mode: OrderMode,
    ) -> Option<i16> {
        (!super::click_command::promotes_move(sim, rules, mode, id)
            && sim.accepts_deck_move(id, self.cell, self.level))
        .then_some(self.level)
    }

    pub(super) fn available(self, sim: &Simulation, full: bool) -> bool {
        visible(sim, full, self.cell)
            && sim
                .resolved_terrain()
                .and_then(|t| t.bridge_spans())
                .and_then(|spans| spans.walkable_deck(self.cell, self.level))
                .is_some()
    }
}

/// The column and the ray through the mouse can contain different cells.
/// Scan the bounded authored height range, never the map or all spans.
fn choices(
    spans: &BridgeSpans,
    anchor: BridgeTarget,
    point: (f32, f32),
    revealed: impl Fn(Point) -> bool,
) -> Vec<BridgeTarget> {
    let mut out = Vec::new();
    for level in crate::map::bridge_spans::DECK_LEVELS {
        if let Some(cell) = tactical_cell_at_level(point, level)
            && cell != anchor.cell
            && spans.walkable_deck(cell, level).is_some()
            && revealed(cell)
        {
            out.push(BridgeTarget { cell, level });
        }
        // Scrolling down from the upper deck visits the lower deck in
        // this exact column first when two candidates share a height.
        if spans.walkable_deck(anchor.cell, level).is_some() {
            out.push(BridgeTarget {
                cell: anchor.cell,
                level,
            });
        }
    }
    out
}

impl MatchInputState {
    pub fn bridge_chord(&self) -> bool {
        self.hotkey_modifiers() == winit::keyboard::ModifiersState::ALT
            && !self.force_fire_armed()
            && self.queued_order_mode() == OrderMode::Move
            && self.targeting_mode().is_none()
            && !self.minimap_press_active()
            && self.skirmish_spawn().is_none()
            && !self.guard_zone().armed()
            && !self.ferry().armed()
            && !self.formation_line().key_held()
            && !self.selection_state().is_band_box_active()
    }

    fn bridge_pointer(&self) -> (f32, f32) {
        screen_point_to_world(self, self.cursor_x(), self.cursor_y())
    }

    pub(in crate::app::input) fn check_bridge_pointer(&mut self) {
        if let Some(picker) = self.bridge_picker()
            && (!self.bridge_chord() || !picker.contains(self.bridge_pointer()))
        {
            self.set_bridge_picker(None);
        }
    }

    pub fn cycle_bridge(
        &mut self,
        sim: &Simulation,
        full: bool,
        targets: &CursorTargets,
        notches: f32,
    ) -> bool {
        if !self.bridge_chord()
            || !notches.is_finite()
            || notches == 0.0
            || targets.selected.is_empty()
            || !allows_hover(targets.hover)
            || self.tactical_mouse().left_held()
            || self.tactical_mouse().right_held()
        {
            return false;
        }
        let Some(spans) = sim.resolved_terrain().and_then(|t| t.bridge_spans()) else {
            return false;
        };
        let point = self.bridge_pointer();
        let cell = world_point_to_cell(point.0, point.1, tactical_cells(sim));
        let Some((deck, _)) = tactical_deck_hit(spans, cell, point) else {
            return false;
        };
        if !visible(sim, full, cell) {
            return false;
        }
        let anchor = BridgeTarget {
            cell,
            level: deck.level,
        };
        let options = choices(spans, anchor, point, |p| visible(sim, full, p));
        if options.len() < 2
            || !targets
                .selected
                .iter()
                .any(|&id| sim.accepts_deck_move(id, options[0].cell, options[0].level))
        {
            return false;
        }

        let mut picker = self
            .bridge_picker()
            .filter(|p| p.anchor == anchor && p.contains(point))
            .unwrap_or(BridgePicker {
                anchor,
                choice: None,
                remainder: 0.0,
            });
        // Pixel wheels send a stream of fractions. Accelerated line events
        // still advance one choice so a burst cannot skip a two-deck crossing.
        picker.remainder += notches.clamp(-1.0, 1.0);
        if picker.remainder.abs() >= 1.0 {
            let current = picker.choice.unwrap_or(anchor);
            let index = options.iter().position(|&p| p == current);
            let next = if picker.remainder > 0.0 {
                picker.remainder -= 1.0;
                index.map_or(0, |i| (i + 1) % options.len())
            } else {
                picker.remainder += 1.0;
                (index.unwrap_or(0) + options.len() - 1) % options.len()
            };
            picker.choice = Some(options[next]);
        }
        self.set_bridge_picker(Some(picker));
        true
    }

    pub(in crate::app::input) fn bridge_choice_active(&self) -> bool {
        self.bridge_picker().is_some() && self.bridge_target_at(self.bridge_pointer()).is_some()
    }

    pub(super) fn bridge_target_at(&self, point: (f32, f32)) -> Option<BridgeTarget> {
        let picker = self.bridge_picker()?;
        picker
            .choice
            .filter(|_| self.bridge_chord() && picker.contains(point))
    }

    /// Keep a refused target red until release. Re-picking another deck on
    /// collapse or loss of sight would send the unit to the wrong height.
    pub fn bridge_preview(
        &self,
        sim: &Simulation,
        rules: &RuleSet,
        full: bool,
        targets: &CursorTargets,
    ) -> Option<(BridgeTarget, bool)> {
        self.bridge_picker()?;
        let target = self.bridge_target_at(self.bridge_pointer())?;
        let available = allows_hover(targets.hover)
            && target.available(sim, full)
            && sim.session().current_house().is_some_and(|owner| {
                let control = sim.control_projection();
                targets.selected.iter().any(|&id| {
                    sim.cell_move_action_at_level_with(
                        &control,
                        owner,
                        id,
                        target.cell,
                        Some(target.level),
                        CellActionQuery {
                            mouse_over: true,
                            shift: false,
                        },
                        rules,
                    ) == Ok(MoveAction::Move)
                })
            });
        Some((target, available))
    }
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;
    use crate::app::input::entity_pick::HoverTargetKindWithId;
    use crate::rules::ini_parser::IniFile;
    use winit::keyboard::KeyCode;

    #[test]
    fn bridge_picker_includes_the_occluded_cell_and_skips_missing_and_edge_lanes() {
        let ini = IniFile::from_str(
            "[Map]\nSize=0,0,16,16\n[VERABridgeSpans]\n1=Concrete,X,13,18,19,18,4\n2=Wood,Y,16,14,16,21,8\n3=Wood,X,13,20,20,20,12",
        );
        let mut spans =
            BridgeSpans::parse(&ini, &crate::map::map_file::parse_header(&ini).unwrap())
                .unwrap()
                .unwrap();
        let anchor = BridgeTarget {
            cell: (18, 20),
            level: 12,
        };
        let point = (-59.75, 420.75);
        let behind = BridgeTarget {
            cell: (16, 18),
            level: 8,
        };
        assert_eq!(choices(&spans, anchor, point, |_| true), [behind, anchor]);
        assert_eq!(choices(&spans, anchor, point, |_| false), [anchor]);
        let section = spans.at_level(behind.cell, 8).unwrap().section;
        assert!(spans.damage(section, true));
        assert_eq!(choices(&spans, anchor, point, |_| true), [anchor]);
        assert!(spans.walkable_deck((16, 18), 12).is_none());
    }

    #[test]
    fn bridge_picker_accumulates_and_cycles_three_levels_without_leaking_to_other_modes() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::crossing_fixture();
        let owner = sim.intern("Americans");
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let id = sim
            .spawn_object("MTNK", "Americans", 12, 18, 0, &rules)
            .unwrap();
        let ini = IniFile::from_str(
            "[Map]\nSize=0,0,16,16\n[VERABridgeSpans]\n1=Concrete,X,13,18,19,18,4\n2=Wood,Y,16,14,16,21,8\n3=Wood,X,13,18,19,18,12",
        );
        let spans = BridgeSpans::parse(&ini, &crate::map::map_file::parse_header(&ini).unwrap())
            .unwrap()
            .unwrap();
        sim.resolved_terrain_mut_for_test()
            .as_mut()
            .unwrap()
            .install_bridge_spans(spans);
        let mut input = MatchInputState::new(Default::default());
        let mut keys = Default::default();
        let mut targets = CursorTargets {
            selected: vec![id],
            hover: None,
        };
        input.set_cursor_position(-60.0, 360.0);
        assert!(!input.cycle_bridge(&sim, true, &targets, -1.0));
        input.record_modifier_key(&mut keys, KeyCode::AltLeft, None, true, false);
        assert!(!input.cycle_bridge(&sim, true, &CursorTargets::default(), -1.0));
        targets.hover = Some(HoverObject::Techno(HoverTargetKindWithId {
            stable_id: 44,
            kind: HoverTargetKind::FriendlyStructure,
        }));
        assert!(!input.cycle_bridge(&sim, true, &targets, -1.0));
        targets.hover = None;
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(33, 33);
        assert!(!input.cycle_bridge(&sim, false, &targets, -1.0));
        assert!(input.cycle_bridge(&sim, true, &targets, -0.25));
        assert!(!input.bridge_choice_active());
        for (notches, level) in [(-0.75, 8), (-1.0, 4), (-1.0, 12), (1.0, 4), (3.0, 8)] {
            assert!(input.cycle_bridge(&sim, true, &targets, notches));
            assert_eq!(
                input.bridge_preview(&sim, &rules, true, &targets),
                Some((
                    BridgeTarget {
                        cell: (16, 18),
                        level
                    },
                    true
                ))
            );
        }
        input.set_cursor_position(-57.0, 363.0);
        assert!(input.bridge_choice_active());
        input.set_cursor_position(50.0, 360.0);
        input.set_cursor_position(-60.0, 360.0);
        assert!(!input.bridge_choice_active());
        for cancel in [
            MatchInputState::reset_order_latches,
            MatchInputState::reset_targeting_for_new_world,
            MatchInputState::reset_window_cursor_motion,
            MatchInputState::clear_selection_order,
        ] {
            assert!(input.cycle_bridge(&sim, true, &targets, -1.0));
            cancel(&mut input);
            assert!(!input.bridge_choice_active());
        }
        assert!(input.cycle_bridge(&sim, true, &targets, -1.0));
        input.record_modifier_key(&mut keys, KeyCode::AltLeft, None, false, false);
        input.record_modifier_key(&mut keys, KeyCode::AltLeft, None, true, false);
        assert!(!input.bridge_choice_active());
        input.toggle_attack_move_mode();
        assert!(!input.cycle_bridge(&sim, true, &targets, -1.0));
        input.toggle_attack_move_mode();
        input.arm_super_weapon("TEST");
        assert!(!input.cycle_bridge(&sim, true, &targets, -1.0));
    }
}
